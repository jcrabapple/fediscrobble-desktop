use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSnapshot {
    pub track: String,
    pub artist: String,
    pub album: Option<String>,
    #[serde(default)]
    pub album_artist: Option<String>,
    pub duration_sec: Option<f64>,
    pub position_sec: Option<f64>,
    pub artwork_url: Option<String>,
    pub playing: bool,
    pub player_id: String,
    pub player_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedPlayer {
    pub id: String,
    pub name: String,
    pub playing: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSession {
    pub key: String,
    pub track: String,
    pub artist: String,
    pub album: Option<String>,
    #[serde(default)]
    pub album_artist: Option<String>,
    pub duration_sec: Option<f64>,
    #[serde(default)]
    pub last_position_sec: Option<f64>,
    pub artwork_url: Option<String>,
    pub player_id: String,
    pub player_name: String,
    pub playing: bool,
    pub started_at_ms: i64,
    pub last_updated_at_ms: i64,
    pub accumulated_play_ms: i64,
    pub threshold_ms: i64,
    pub scrobbled: bool,
    pub skipped: bool,
    pub loved: bool,
    pub now_playing_sent: bool,
    #[serde(default)]
    pub recording_msid: Option<String>,
    #[serde(default)]
    pub scrobble_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedScrobble {
    pub id: String,
    pub track: String,
    pub artist: String,
    pub album: Option<String>,
    #[serde(default)]
    pub album_artist: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    pub duration_sec: Option<f64>,
    pub listened_at_sec: i64,
    pub player_name: String,
    pub attempts: u32,
    pub next_retry_at_ms: i64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentScrobble {
    pub id: String,
    pub track: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork_url: Option<String>,
    pub listened_at_sec: i64,
    pub player_name: String,
    pub loved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub server_url: String,
    pub token: String,
    pub username: String,
    pub paused: bool,
    #[serde(default)]
    pub private_mode: bool,
    pub scrobble_percent: u32,
    pub min_duration_sec: u32,
    #[serde(default)]
    pub disabled_players: HashMap<String, bool>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server_url: "https://fediscrobble.app".to_string(),
            token: String::new(),
            username: String::new(),
            paused: false,
            private_mode: false,
            scrobble_percent: 50,
            min_duration_sec: 30,
            disabled_players: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PersistedData {
    pub config: AppConfig,
    #[serde(default)]
    pub queue: Vec<QueuedScrobble>,
    #[serde(default)]
    pub recent: Vec<RecentScrobble>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateSnapshot {
    pub connected: bool,
    pub server_url: String,
    pub username: String,
    pub paused: bool,
    pub private_mode: bool,
    pub auth_expired: bool,
    pub platform: String,
    pub active_session: Option<ActiveSession>,
    pub detected_players: Vec<DetectedPlayer>,
    pub queue_count: usize,
    pub recent_scrobbles: Vec<RecentScrobble>,
    pub last_sync_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareSpinResult {
    pub note_uri: String,
    #[serde(default)]
    pub mastodon_url: Option<String>,
    #[serde(default)]
    pub mastodon_warning: Option<String>,
}
