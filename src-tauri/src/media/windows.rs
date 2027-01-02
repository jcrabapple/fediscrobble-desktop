use crate::models::TrackSnapshot;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};

fn friendly_windows_name(aumid: &str) -> (String, String) {
    let clean = aumid.trim();
    let lower = clean.to_lowercase();
    if lower.contains("deezer") {
        return ("deezer".to_string(), "Deezer".to_string());
    }
    if lower.contains("spotify") {
        return ("spotify".to_string(), "Spotify".to_string());
    }
    if lower.contains("applemusic") || lower.contains("itunes") {
        return ("apple-music".to_string(), "Apple Music".to_string());
    }
    if lower.contains("tidal") {
        return ("tidal".to_string(), "Tidal".to_string());
    }
    if lower.contains("qobuz") {
        return ("qobuz".to_string(), "Qobuz".to_string());
    }
    if lower.contains("cider") {
        return ("cider".to_string(), "Cider".to_string());
    }
    if lower.contains("plexamp") {
        return ("plexamp".to_string(), "Plexamp".to_string());
    }
    if lower.contains("vlc") {
        return ("vlc".to_string(), "VLC".to_string());
    }
    if lower.contains("musicbee") {
        return ("musicbee".to_string(), "MusicBee".to_string());
    }
    if lower.contains("foobar2000") {
        return ("foobar2000".to_string(), "foobar2000".to_string());
    }
    if lower.contains("brave") {
        return ("brave".to_string(), "Brave".to_string());
    }
    if lower.contains("chrome") {
        return ("chrome".to_string(), "Google Chrome".to_string());
    }
    if lower.contains("msedge") {
        return ("edge".to_string(), "Microsoft Edge".to_string());
    }
    if lower.contains("firefox") {
        return ("firefox".to_string(), "Firefox".to_string());
    }
    let short = clean
        .split('!')
        .next()
        .unwrap_or(clean)
        .split('.')
        .last()
        .unwrap_or(clean);
    let id = short.to_lowercase();
    let name = if short.is_empty() {
        "Media Player".to_string()
    } else {
        short.to_string()
    };
    (id, name)
}

fn poll_smtc_sync() -> Vec<TrackSnapshot> {
    let Ok(manager_op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return Vec::new();
    };
    let Ok(manager) = manager_op.get() else {
        return Vec::new();
    };
    let Ok(sessions) = manager.GetSessions() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let count = sessions.Size().unwrap_or(0);
    for idx in 0..count {
        let Ok(session) = sessions.GetAt(idx) else {
            continue;
        };
        let Ok(playback_info) = session.GetPlaybackInfo() else {
            continue;
        };
        let Ok(status) = playback_info.PlaybackStatus() else {
            continue;
        };
        let playing =
            status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        let paused =
            status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused;
        if !playing && !paused {
            continue;
        }

        let Ok(props_op) = session.TryGetMediaPropertiesAsync() else {
            continue;
        };
        let Ok(props) = props_op.get() else {
            continue;
        };
        let track = props.Title().map(|s| s.to_string()).unwrap_or_default();
        let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
        if track.trim().is_empty() || artist.trim().is_empty() {
            continue;
        }
        let album = props
            .AlbumTitle()
            .ok()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty());
        let album_artist = props
            .AlbumArtist()
            .ok()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty());

        let timeline = session.GetTimelineProperties().ok();
        let start_ticks = timeline
            .as_ref()
            .and_then(|t| t.StartTime().ok())
            .map(|ts| ts.Duration)
            .unwrap_or(0);
        let duration_sec = timeline
            .as_ref()
            .and_then(|t| t.EndTime().ok())
            .map(|ts| ((ts.Duration - start_ticks) as f64) / 10_000_000.0)
            .filter(|&d| d > 0.0);
        let position_sec = timeline
            .as_ref()
            .and_then(|t| t.Position().ok())
            .map(|ts| ((ts.Duration - start_ticks) as f64) / 10_000_000.0)
            .filter(|&p| p >= 0.0);

        let aumid = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let (player_id, player_name) = friendly_windows_name(&aumid);

        out.push(TrackSnapshot {
            track,
            artist,
            album,
            album_artist,
            duration_sec,
            position_sec,
            artwork_url: None,
            playing,
            player_id,
            player_name,
        });
    }

    out
}

pub async fn poll_smtc() -> Vec<TrackSnapshot> {
    tokio::task::spawn_blocking(poll_smtc_sync)
        .await
        .unwrap_or_default()
}
