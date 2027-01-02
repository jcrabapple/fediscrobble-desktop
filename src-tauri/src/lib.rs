mod api;
mod auth;
mod media;
mod models;
mod scrobbler;
mod storage;

use crate::api::{
    build_http_client, normalize_server_url, share_spin, submit_love, submit_now_playing,
    submit_scrobble_batch, validate_token,
};
use crate::auth::{complete_loopback_pkce, prepare_loopback_pkce};
use crate::media::poll_media_players;
use crate::models::{
    ActiveSession, AppStateSnapshot, DetectedPlayer, PersistedData, QueuedScrobble,
    RecentScrobble, ShareSpinResult,
};
use crate::scrobbler::apply_snapshot;
use crate::storage::{load_persisted, save_persisted};
use chrono::Utc;
use reqwest::Client;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex;

const MAX_RECENT: usize = 25;
const MAX_QUEUE: usize = 500;
const AUTH_EXPIRED_MESSAGE: &str =
    "Session expired or token revoked. Sign in again to sync queued scrobbles.";
static ALLOW_EXIT: AtomicBool = AtomicBool::new(false);

struct RuntimeState {
    persisted: PersistedData,
    active_session: Option<ActiveSession>,
    detected_players: Vec<DetectedPlayer>,
    last_sync_error: Option<String>,
    auth_expired: bool,
}

struct AppContext {
    http: Client,
    state: Mutex<RuntimeState>,
}

impl AppContext {
    fn new() -> Self {
        Self {
            http: build_http_client(),
            state: Mutex::new(RuntimeState {
                persisted: load_persisted(),
                active_session: None,
                detected_players: Vec::new(),
                last_sync_error: None,
                auth_expired: false,
            }),
        }
    }

    async fn snapshot(&self) -> AppStateSnapshot {
        let guard = self.state.lock().await;
        let cfg = &guard.persisted.config;
        AppStateSnapshot {
            connected: !cfg.token.is_empty() && !cfg.username.is_empty(),
            server_url: cfg.server_url.clone(),
            username: cfg.username.clone(),
            paused: cfg.paused,
            private_mode: cfg.private_mode,
            auth_expired: guard.auth_expired,
            platform: std::env::consts::OS.to_string(),
            active_session: guard.active_session.clone(),
            detected_players: guard.detected_players.clone(),
            queue_count: guard.persisted.queue.len(),
            recent_scrobbles: guard.persisted.recent.clone(),
            last_sync_error: guard.last_sync_error.clone(),
        }
    }
}

async fn emit_state(app: &AppHandle, ctx: &AppContext) {
    let snap = ctx.snapshot().await;
    let _ = app.emit("state-updated", &snap);
}

async fn flush_queue_internal(ctx: &AppContext, force: bool) {
    let (server_url, token, batch) = {
        let guard = ctx.state.lock().await;
        let cfg = &guard.persisted.config;
        if cfg.token.is_empty() || guard.persisted.queue.is_empty() {
            return;
        }
        if guard.auth_expired && !force {
            return;
        }
        let now_ms = Utc::now().timestamp_millis();
        let due: Vec<QueuedScrobble> = guard
            .persisted
            .queue
            .iter()
            .filter(|q| force || q.next_retry_at_ms <= now_ms)
            .take(50)
            .cloned()
            .collect();
        if due.is_empty() {
            return;
        }
        (cfg.server_url.clone(), cfg.token.clone(), due)
    };

    let res = submit_scrobble_batch(&ctx.http, &server_url, &token, &batch).await;
    let now_ms = Utc::now().timestamp_millis();
    let mut guard = ctx.state.lock().await;
    match res {
        Ok(_) => {
            let sent_ids: std::collections::HashSet<String> =
                batch.into_iter().map(|b| b.id).collect();
            guard.persisted.queue.retain(|q| !sent_ids.contains(&q.id));
            guard.auth_expired = false;
            guard.last_sync_error = None;
            save_persisted(&guard.persisted);
        }
        Err(err) if err.is_unauthorized() => {
            guard.auth_expired = true;
            guard.last_sync_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
            save_persisted(&guard.persisted);
        }
        Err(err) => {
            let msg = err.message().to_string();
            let batch_ids: std::collections::HashSet<String> =
                batch.into_iter().map(|b| b.id).collect();
            for item in &mut guard.persisted.queue {
                if batch_ids.contains(&item.id) {
                    item.attempts = item.attempts.saturating_add(1);
                    let backoff = (30_000i64 * (1i64 << item.attempts.min(6))).min(30 * 60_000);
                    item.next_retry_at_ms = now_ms + backoff;
                    item.last_error = Some(msg.clone());
                }
            }
            guard.last_sync_error = Some(msg);
            save_persisted(&guard.persisted);
        }
    }
}

async fn run_poll_tick(app: &AppHandle, ctx: &AppContext, resource_dir: Option<&PathBuf>) {
    let disabled_players = {
        let guard = ctx.state.lock().await;
        guard.persisted.config.disabled_players.clone()
    };

    let poll = poll_media_players(&disabled_players, resource_dir.map(|p| p.as_path())).await;
    let now_ms = Utc::now().timestamp_millis();

    let (send_np, scrobble_item, server_url, token, active_art, active_loved, visibility, auth_expired) = {
        let mut guard = ctx.state.lock().await;
        guard.detected_players = poll.players;
        let cfg = guard.persisted.config.clone();
        let prev = guard.active_session.clone();
        let transition = apply_snapshot(prev, poll.active.as_ref(), now_ms, &cfg);
        guard.active_session = transition.session.clone();

        let vis = cfg.private_mode.then(|| "followers".to_string());
        let can_send = !cfg.token.is_empty() && !cfg.paused;
        let np_target = if can_send && !guard.auth_expired && transition.send_now_playing {
            transition.session.clone().filter(|s| !s.skipped)
        } else {
            None
        };
        let scrobble_target = if can_send && transition.should_scrobble {
            transition
                .session
                .as_ref()
                .filter(|s| !s.skipped)
                .map(|s| QueuedScrobble {
                    id: format!("{}::{}", s.key, s.started_at_ms / 1000),
                    track: s.track.clone(),
                    artist: s.artist.clone(),
                    album: s.album.clone(),
                    album_artist: s.album_artist.clone(),
                    visibility: vis.clone(),
                    duration_sec: s.duration_sec,
                    listened_at_sec: s.started_at_ms / 1000,
                    player_name: s.player_name.clone(),
                    attempts: 0,
                    next_retry_at_ms: now_ms,
                    last_error: None,
                })
        } else {
            None
        };

        let art = transition
            .session
            .as_ref()
            .and_then(|s| s.artwork_url.clone());
        let loved = transition
            .session
            .as_ref()
            .map(|s| s.loved)
            .unwrap_or(false);

        (
            np_target,
            scrobble_target,
            cfg.server_url,
            cfg.token,
            art,
            loved,
            vis,
            guard.auth_expired,
        )
    };

    if let Some(np) = send_np {
        let res = submit_now_playing(
            &ctx.http,
            &server_url,
            &token,
            &np.artist,
            &np.track,
            np.album.as_deref(),
            np.album_artist.as_deref(),
            np.duration_sec,
            visibility.as_deref(),
            &np.player_name,
        )
        .await;
        let mut guard = ctx.state.lock().await;
        match res {
            Ok(msid) => {
                guard.last_sync_error = None;
                if let Some(m) = msid {
                    if let Some(session) = guard.active_session.as_mut() {
                        if session.key == np.key {
                            session.recording_msid = Some(m);
                        }
                    }
                }
            }
            Err(err) if err.is_unauthorized() => {
                guard.auth_expired = true;
                guard.last_sync_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
            }
            Err(err) => {
                guard.last_sync_error = Some(err.message().to_string());
            }
        }
    }

    if let Some(item) = scrobble_item {
        if auth_expired {
            let mut guard = ctx.state.lock().await;
            let mut queued = item;
            queued.last_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
            guard.persisted.queue.push(queued);
            if guard.persisted.queue.len() > MAX_QUEUE {
                let excess = guard.persisted.queue.len() - MAX_QUEUE;
                guard.persisted.queue.drain(0..excess);
            }
            guard.last_sync_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
            save_persisted(&guard.persisted);
        } else {
            let expected_key = item.id.split("::").take(2).collect::<Vec<_>>().join("::");
            let res = submit_scrobble_batch(&ctx.http, &server_url, &token, &[item.clone()]).await;
            let mut guard = ctx.state.lock().await;
            match res {
                Ok(msid) => {
                    guard.last_sync_error = None;
                    if let Some(m) = msid {
                        if let Some(session) = guard.active_session.as_mut() {
                            if session.key == expected_key {
                                session.scrobble_id = Some(m.clone());
                                session.recording_msid = Some(m);
                            }
                        }
                    }
                    guard.persisted.recent.retain(|r| r.id != item.id);
                    guard.persisted.recent.insert(
                        0,
                        RecentScrobble {
                            id: item.id,
                            track: item.track,
                            artist: item.artist,
                            album: item.album,
                            artwork_url: active_art,
                            listened_at_sec: item.listened_at_sec,
                            player_name: item.player_name,
                            loved: active_loved,
                        },
                    );
                    guard.persisted.recent.truncate(MAX_RECENT);
                    save_persisted(&guard.persisted);
                }
                Err(err) if err.is_unauthorized() => {
                    let mut queued = item;
                    queued.last_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
                    guard.persisted.queue.push(queued);
                    if guard.persisted.queue.len() > MAX_QUEUE {
                        let excess = guard.persisted.queue.len() - MAX_QUEUE;
                        guard.persisted.queue.drain(0..excess);
                    }
                    guard.auth_expired = true;
                    guard.last_sync_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
                    save_persisted(&guard.persisted);
                }
                Err(err) => {
                    let msg = err.message().to_string();
                    let mut queued = item;
                    queued.attempts = 1;
                    queued.next_retry_at_ms = now_ms + 60_000;
                    queued.last_error = Some(msg.clone());
                    guard.persisted.queue.push(queued);
                    if guard.persisted.queue.len() > MAX_QUEUE {
                        let excess = guard.persisted.queue.len() - MAX_QUEUE;
                        guard.persisted.queue.drain(0..excess);
                    }
                    guard.last_sync_error = Some(msg);
                    save_persisted(&guard.persisted);
                }
            }
        }
    }

    emit_state(app, ctx).await;
}

#[tauri::command]
async fn get_state(ctx: State<'_, Arc<AppContext>>) -> Result<AppStateSnapshot, String> {
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn sign_in_with_token(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
    server_url: String,
    token: String,
) -> Result<AppStateSnapshot, String> {
    let normalized = normalize_server_url(&server_url)?;
    let username = validate_token(&ctx.http, &normalized, &token).await?;
    {
        let mut guard = ctx.state.lock().await;
        guard.persisted.config.server_url = normalized;
        guard.persisted.config.token = token.trim().to_string();
        guard.persisted.config.username = username;
        guard.auth_expired = false;
        guard.last_sync_error = None;
        save_persisted(&guard.persisted);
    }
    flush_queue_internal(&ctx, true).await;
    emit_state(&app, &ctx).await;
    show_main_window(&app);
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn sign_in_with_browser(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
    server_url: String,
) -> Result<AppStateSnapshot, String> {
    let pending = prepare_loopback_pkce(&server_url).await?;
    let auth_url = pending.authorize_url.clone();
    app.opener()
        .open_url(&auth_url, None::<&str>)
        .map_err(|e| format!("Could not open browser: {e}"))?;

    let normalized_server = pending.server_url.clone();
    let (token, username) = complete_loopback_pkce(&ctx.http, pending).await?;
    {
        let mut guard = ctx.state.lock().await;
        guard.persisted.config.server_url = normalized_server;
        guard.persisted.config.token = token;
        guard.persisted.config.username = username;
        guard.auth_expired = false;
        guard.last_sync_error = None;
        save_persisted(&guard.persisted);
    }
    flush_queue_internal(&ctx, true).await;
    emit_state(&app, &ctx).await;
    show_main_window(&app);
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn disconnect(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
) -> Result<AppStateSnapshot, String> {
    {
        let mut guard = ctx.state.lock().await;
        guard.persisted.config.token.clear();
        guard.persisted.config.username.clear();
        guard.auth_expired = false;
        guard.last_sync_error = None;
        save_persisted(&guard.persisted);
    }
    emit_state(&app, &ctx).await;
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn set_paused(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
    paused: bool,
) -> Result<AppStateSnapshot, String> {
    {
        let mut guard = ctx.state.lock().await;
        guard.persisted.config.paused = paused;
        save_persisted(&guard.persisted);
    }
    emit_state(&app, &ctx).await;
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn set_private_mode(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
    private_mode: bool,
) -> Result<AppStateSnapshot, String> {
    {
        let mut guard = ctx.state.lock().await;
        guard.persisted.config.private_mode = private_mode;
        save_persisted(&guard.persisted);
    }
    emit_state(&app, &ctx).await;
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn skip_current(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
) -> Result<AppStateSnapshot, String> {
    {
        let mut guard = ctx.state.lock().await;
        if let Some(session) = guard.active_session.as_mut() {
            session.skipped = true;
        }
    }
    emit_state(&app, &ctx).await;
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn love_current(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
) -> Result<AppStateSnapshot, String> {
    let (server_url, token, msid, artist, track, album, duration_sec, visibility, next_loved) = {
        let guard = ctx.state.lock().await;
        let cfg = &guard.persisted.config;
        let session = guard
            .active_session
            .as_ref()
            .ok_or_else(|| "No active track.".to_string())?;
        if cfg.token.is_empty() {
            return Err("Not signed in.".to_string());
        }
        (
            cfg.server_url.clone(),
            cfg.token.clone(),
            session
                .recording_msid
                .clone()
                .or_else(|| session.scrobble_id.clone()),
            session.artist.clone(),
            session.track.clone(),
            session.album.clone(),
            session.duration_sec,
            cfg.private_mode.then(|| "followers".to_string()),
            !session.loved,
        )
    };

    if let Err(err) = submit_love(
        &ctx.http,
        &server_url,
        &token,
        msid.as_deref(),
        &artist,
        &track,
        album.as_deref(),
        duration_sec,
        visibility.as_deref(),
        next_loved,
    )
    .await
    {
        if err.is_unauthorized() {
            let mut guard = ctx.state.lock().await;
            guard.auth_expired = true;
            guard.last_sync_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
            drop(guard);
            emit_state(&app, &ctx).await;
            return Err(AUTH_EXPIRED_MESSAGE.to_string());
        }
        return Err(err.message().to_string());
    }

    {
        let mut guard = ctx.state.lock().await;
        if let Some(session) = guard.active_session.as_mut() {
            session.loved = next_loved;
        }
    }
    emit_state(&app, &ctx).await;
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn share_current_spin(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
    comment: Option<String>,
    post_to_mastodon: bool,
    mastodon_mode: String,
) -> Result<ShareSpinResult, String> {
    let (server_url, token, scrobble_id) = {
        let guard = ctx.state.lock().await;
        let cfg = &guard.persisted.config;
        let session = guard
            .active_session
            .as_ref()
            .ok_or_else(|| "No active track to share.".to_string())?;
        if cfg.token.is_empty() {
            return Err("Not signed in.".to_string());
        }
        let sid = if session.scrobbled {
            session.scrobble_id.clone()
        } else {
            None
        };
        (cfg.server_url.clone(), cfg.token.clone(), sid)
    };

    match share_spin(
        &ctx.http,
        &server_url,
        &token,
        scrobble_id.as_deref(),
        comment.as_deref(),
        post_to_mastodon,
        &mastodon_mode,
    )
    .await
    {
        Ok(res) => Ok(res),
        Err(err) if err.is_unauthorized() => {
            let mut guard = ctx.state.lock().await;
            guard.auth_expired = true;
            guard.last_sync_error = Some(AUTH_EXPIRED_MESSAGE.to_string());
            drop(guard);
            emit_state(&app, &ctx).await;
            Err(AUTH_EXPIRED_MESSAGE.to_string())
        }
        Err(err) => Err(err.message().to_string()),
    }
}

#[tauri::command]
async fn toggle_player(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
    player_id: String,
    enabled: bool,
) -> Result<AppStateSnapshot, String> {
    {
        let mut guard = ctx.state.lock().await;
        if enabled {
            guard.persisted.config.disabled_players.remove(&player_id);
        } else {
            guard
                .persisted
                .config
                .disabled_players
                .insert(player_id, true);
        }
        save_persisted(&guard.persisted);
    }
    emit_state(&app, &ctx).await;
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn flush_queue(
    app: AppHandle,
    ctx: State<'_, Arc<AppContext>>,
) -> Result<AppStateSnapshot, String> {
    flush_queue_internal(&ctx, true).await;
    emit_state(&app, &ctx).await;
    show_main_window(&app);
    Ok(ctx.snapshot().await)
}

#[tauri::command]
async fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let parsed = url::Url::parse(url.trim()).map_err(|_| "Invalid URL.".to_string())?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("Only http(s) URLs can be opened.".to_string());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| format!("Could not open URL: {e}"))
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn hide_main_window_to_tray(window: &tauri::Window) {
    let _ = window.hide();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let ctx = Arc::new(AppContext::new());
    let bg_ctx = Arc::clone(&ctx);

    #[allow(unused_mut)]
    let mut app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(ctx)
        .invoke_handler(tauri::generate_handler![
            get_state,
            sign_in_with_token,
            sign_in_with_browser,
            disconnect,
            set_paused,
            set_private_mode,
            skip_current,
            love_current,
            share_current_spin,
            toggle_player,
            flush_queue,
            open_external_url,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                hide_main_window_to_tray(window);
            }
        })
        .setup(move |app| {
            let show_item =
                MenuItem::with_id(app, "show", "Open FediScrobble", true, None::<&str>)?;
            let pause_item =
                MenuItem::with_id(app, "toggle_pause", "Pause / Resume", true, None::<&str>)?;
            let private_item = MenuItem::with_id(
                app,
                "toggle_private",
                "Toggle Private Mode",
                true,
                None::<&str>,
            )?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &pause_item, &private_item, &quit_item])?;

            let tray_ctx = Arc::clone(&bg_ctx);
            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .menu(&menu)
                .tooltip("FediScrobble Desktop")
                .show_menu_on_left_click(cfg!(target_os = "macos"))
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "toggle_pause" => {
                        let app_handle = app.clone();
                        let ctx_clone = Arc::clone(&tray_ctx);
                        tauri::async_runtime::spawn(async move {
                            {
                                let mut guard = ctx_clone.state.lock().await;
                                guard.persisted.config.paused = !guard.persisted.config.paused;
                                save_persisted(&guard.persisted);
                            }
                            emit_state(&app_handle, &ctx_clone).await;
                        });
                    }
                    "toggle_private" => {
                        let app_handle = app.clone();
                        let ctx_clone = Arc::clone(&tray_ctx);
                        tauri::async_runtime::spawn(async move {
                            {
                                let mut guard = ctx_clone.state.lock().await;
                                guard.persisted.config.private_mode =
                                    !guard.persisted.config.private_mode;
                                save_persisted(&guard.persisted);
                            }
                            emit_state(&app_handle, &ctx_clone).await;
                        });
                    }
                    "quit" => {
                        ALLOW_EXIT.store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                });

            #[cfg(not(target_os = "macos"))]
            {
                tray_builder = tray_builder.on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });
            }

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let tray = tray_builder.build(app)?;
            app.manage(tray);

            let resource_dir = app.path().resource_dir().ok();

            // Background media polling (2s) + offline queue retry (60s)
            let poller_handle = app.handle().clone();
            let poller_ctx = Arc::clone(&bg_ctx);
            tauri::async_runtime::spawn(async move {
                let mut tick_count: u64 = 0;
                loop {
                    run_poll_tick(&poller_handle, &poller_ctx, resource_dir.as_ref()).await;
                    tick_count = tick_count.wrapping_add(1);
                    if tick_count % 30 == 0 {
                        flush_queue_internal(&poller_ctx, false).await;
                        emit_state(&poller_handle, &poller_ctx).await;
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building FediScrobble Desktop");

    // Run as a true macOS menu-bar utility (matches LSUIElement=true in Info.plist)
    // before NSApplication finishes launching so it never registers as a Dock app
    // or gets auto-quit by macOS "quit on last window close" utilities.
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    app.run(|app_handle, event| {
        let _ = app_handle;
        match event {
            RunEvent::ExitRequested { api, .. } => {
                if !ALLOW_EXIT.load(Ordering::SeqCst) {
                    api.prevent_exit();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => {
                show_main_window(app_handle);
            }
            _ => {}
        }
    });
}
