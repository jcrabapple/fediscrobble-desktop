use crate::models::{ActiveSession, AppConfig, TrackSnapshot};

pub fn clean_artist(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_topic = trimmed
        .strip_suffix(" - Topic")
        .or_else(|| trimmed.strip_suffix(" - topic"))
        .unwrap_or(trimmed);
    let without_vevo = without_topic.strip_suffix("VEVO").unwrap_or(without_topic);
    without_vevo
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn clean_track(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn build_track_key(artist: &str, track: &str) -> String {
    format!(
        "{}::{}",
        artist.trim().to_lowercase(),
        track.trim().to_lowercase()
    )
}

/// Standard scrobble threshold:
/// - Tracks shorter than `min_duration_sec` (default 30s) are not scrobbled.
/// - Otherwise min(duration * percent, 240s), at least 30s.
/// - Unknown duration (streams/radio) defaults to 45s.
pub fn compute_threshold_ms(duration_sec: Option<f64>, config: &AppConfig) -> Option<i64> {
    let min_dur = config.min_duration_sec.max(15) as f64;
    if let Some(dur) = duration_sec {
        if dur.is_finite() && dur > 0.0 {
            if dur < min_dur {
                return None;
            }
            let pct = (config.scrobble_percent.clamp(25, 90) as f64) / 100.0;
            let target = (dur * pct).round().clamp(30.0, 240.0) as i64;
            return Some(target * 1000);
        }
    }
    Some(45_000)
}

#[derive(Debug, Clone)]
pub struct Transition {
    pub session: Option<ActiveSession>,
    pub send_now_playing: bool,
    pub should_scrobble: bool,
}

pub fn apply_snapshot(
    prev: Option<ActiveSession>,
    snapshot: Option<&TrackSnapshot>,
    now_ms: i64,
    config: &AppConfig,
) -> Transition {
    let Some(snap) = snapshot else {
        let next = prev.map(|mut s| {
            s.playing = false;
            s.last_updated_at_ms = now_ms;
            s
        });
        return Transition {
            session: next,
            send_now_playing: false,
            should_scrobble: false,
        };
    };

    let artist = clean_artist(&snap.artist);
    let track = clean_track(&snap.track);
    if artist.is_empty() || track.is_empty() {
        return Transition {
            session: prev,
            send_now_playing: false,
            should_scrobble: false,
        };
    }

    let key = build_track_key(&artist, &track);
    let threshold_ms = compute_threshold_ms(snap.duration_sec, config);

    match prev {
        Some(prev_session) if prev_session.key == key => {
            let raw_delta = (now_ms - prev_session.last_updated_at_ms).max(0);
            // Cap delta at 15s so sleep/suspend jumps never trigger false scrobbles
            let delta_ms = if prev_session.playing && snap.playing {
                raw_delta.min(15_000)
            } else {
                0
            };
            let accumulated = prev_session.accumulated_play_ms + delta_ms;
            let effective_threshold = threshold_ms.unwrap_or(prev_session.threshold_ms);

            let can_scrobble = !prev_session.scrobbled
                && !prev_session.skipped
                && threshold_ms.is_some()
                && effective_threshold > 0
                && accumulated >= effective_threshold;

            let send_now_playing = snap.playing && !prev_session.now_playing_sent;

            let next = ActiveSession {
                album: snap.album.clone().or(prev_session.album),
                duration_sec: snap.duration_sec.or(prev_session.duration_sec),
                artwork_url: snap.artwork_url.clone().or(prev_session.artwork_url),
                player_id: snap.player_id.clone(),
                player_name: snap.player_name.clone(),
                playing: snap.playing,
                last_updated_at_ms: now_ms,
                accumulated_play_ms: accumulated,
                threshold_ms: effective_threshold,
                scrobbled: prev_session.scrobbled || can_scrobble || threshold_ms.is_none(),
                now_playing_sent: prev_session.now_playing_sent || send_now_playing,
                ..prev_session
            };

            Transition {
                session: Some(next),
                send_now_playing,
                should_scrobble: can_scrobble,
            }
        }
        _ => {
            let send_now_playing = snap.playing;
            let next = ActiveSession {
                key,
                track,
                artist,
                album: snap.album.clone(),
                duration_sec: snap.duration_sec,
                artwork_url: snap.artwork_url.clone(),
                player_id: snap.player_id.clone(),
                player_name: snap.player_name.clone(),
                playing: snap.playing,
                started_at_ms: now_ms,
                last_updated_at_ms: now_ms,
                accumulated_play_ms: 0,
                threshold_ms: threshold_ms.unwrap_or(0),
                scrobbled: threshold_ms.is_none(),
                skipped: false,
                loved: false,
                now_playing_sent: send_now_playing,
            };
            Transition {
                session: Some(next),
                send_now_playing,
                should_scrobble: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snap(playing: bool, duration_sec: Option<f64>) -> TrackSnapshot {
        TrackSnapshot {
            track: "Digital Bath".to_string(),
            artist: "Deftones - Topic".to_string(),
            album: Some("White Pony".to_string()),
            duration_sec,
            position_sec: Some(0.0),
            artwork_url: None,
            playing,
            player_id: "spotify".to_string(),
            player_name: "Spotify".to_string(),
        }
    }

    #[test]
    fn threshold_follows_standard_rules() {
        let cfg = AppConfig::default();
        assert_eq!(compute_threshold_ms(Some(20.0), &cfg), None);
        assert_eq!(compute_threshold_ms(Some(40.0), &cfg), Some(30_000));
        assert_eq!(compute_threshold_ms(Some(240.0), &cfg), Some(120_000));
        assert_eq!(compute_threshold_ms(Some(900.0), &cfg), Some(240_000));
        assert_eq!(compute_threshold_ms(None, &cfg), Some(45_000));
    }

    #[test]
    fn scrobbles_once_after_threshold_and_ignores_paused_time() {
        let cfg = AppConfig::default();
        let t0 = 1_700_000_000_000i64;
        let playing = sample_snap(true, Some(100.0)); // threshold = 50s
        let paused = sample_snap(false, Some(100.0));

        let r1 = apply_snapshot(None, Some(&playing), t0, &cfg);
        assert!(r1.send_now_playing);
        assert!(!r1.should_scrobble);
        assert_eq!(r1.session.as_ref().unwrap().artist, "Deftones");

        let r2 = apply_snapshot(r1.session, Some(&playing), t0 + 10_000, &cfg);
        assert_eq!(r2.session.as_ref().unwrap().accumulated_play_ms, 10_000);

        // Paused for 60s should not advance accumulated time
        let r3 = apply_snapshot(r2.session, Some(&paused), t0 + 70_000, &cfg);
        assert_eq!(r3.session.as_ref().unwrap().accumulated_play_ms, 10_000);

        // Resume and tick 5 x 10s
        let mut cur = apply_snapshot(r3.session, Some(&playing), t0 + 72_000, &cfg).session;
        let mut scrobbled = 0;
        for step in 1..=5 {
            let next = apply_snapshot(cur, Some(&playing), t0 + 72_000 + step * 10_000, &cfg);
            if next.should_scrobble {
                scrobbled += 1;
            }
            cur = next.session;
        }
        assert_eq!(scrobbled, 1);
        assert!(cur.unwrap().scrobbled);
    }

    #[test]
    fn caps_sleep_jump_to_prevent_false_scrobble() {
        let cfg = AppConfig::default();
        let t0 = 1_700_000_000_000i64;
        let playing = sample_snap(true, Some(100.0));

        let r1 = apply_snapshot(None, Some(&playing), t0, &cfg);
        let r2 = apply_snapshot(r1.session, Some(&playing), t0 + 300_000, &cfg);
        assert_eq!(r2.session.as_ref().unwrap().accumulated_play_ms, 15_000);
        assert!(!r2.should_scrobble);
    }
}
