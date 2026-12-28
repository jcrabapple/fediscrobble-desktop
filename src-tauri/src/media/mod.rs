use crate::models::{DetectedPlayer, TrackSnapshot};
use std::collections::HashMap;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub struct MediaPollResult {
    pub active: Option<TrackSnapshot>,
    pub players: Vec<DetectedPlayer>,
}

pub async fn poll_media_players(disabled_players: &HashMap<String, bool>) -> MediaPollResult {
    #[cfg(target_os = "linux")]
    let raw = linux::poll_mpris().await;

    #[cfg(target_os = "macos")]
    let raw = macos::poll_macos().await;

    #[cfg(target_os = "windows")]
    let raw = windows::poll_smtc().await;

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let raw: Vec<TrackSnapshot> = Vec::new();

    let mut players: Vec<DetectedPlayer> = Vec::new();
    let mut selected_playing: Option<TrackSnapshot> = None;
    let mut selected_paused: Option<TrackSnapshot> = None;

    for snap in raw {
        let enabled = !disabled_players.get(&snap.player_id).copied().unwrap_or(false);
        players.push(DetectedPlayer {
            id: snap.player_id.clone(),
            name: snap.player_name.clone(),
            playing: snap.playing,
            enabled,
        });

        if !enabled {
            continue;
        }
        if snap.playing && selected_playing.is_none() {
            selected_playing = Some(snap);
        } else if !snap.playing && selected_paused.is_none() {
            selected_paused = Some(snap);
        }
    }

    MediaPollResult {
        active: selected_playing.or(selected_paused),
        players,
    }
}
