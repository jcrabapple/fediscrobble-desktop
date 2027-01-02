use crate::models::{QueuedScrobble, ShareSpinResult};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt;
use std::time::Duration;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    Unauthorized(String),
    Message(String),
}

impl ApiError {
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized(_))
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Unauthorized(m) | Self::Message(m) => m,
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl From<ApiError> for String {
    fn from(err: ApiError) -> Self {
        err.message().to_string()
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    let clean = host.trim().to_ascii_lowercase();
    matches!(clean.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Enter a FediScrobble server URL.".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "Enter a valid https:// URL.".to_string())?;
    let host_ok = parsed.host_str().map(is_loopback_host).unwrap_or(false);
    if parsed.scheme() == "https" || (parsed.scheme() == "http" && host_ok) {
        return Ok(parsed.origin().ascii_serialization());
    }
    Err(
        "Server URL must use https:// (http:// is only allowed for localhost, 127.0.0.1, or [::1])."
            .to_string(),
    )
}

pub fn fallback_recording_msid(artist: &str, track: &str) -> String {
    let normalize = |s: &str| {
        s.trim()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let input = format!("fediscrobble:msid:{}::{}", normalize(artist), normalize(track));
    let digest = Sha256::digest(input.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-5{}-8{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..32]
    )
}

pub fn build_http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("FediScrobble-Desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| Client::new())
}

#[derive(Debug, Deserialize)]
struct ValidateTokenResponse {
    valid: Option<bool>,
    user_name: Option<String>,
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SubmitListensResponse {
    recording_msid: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ErrorResponse {
    error: Option<String>,
}

pub async fn validate_token(
    client: &Client,
    server_url: &str,
    token: &str,
) -> Result<String, String> {
    let origin = normalize_server_url(server_url)?;
    let clean_token = token.trim();
    if clean_token.is_empty() {
        return Err("Enter your personal scrobble token.".to_string());
    }

    let res = client
        .get(format!("{origin}/1/validate-token"))
        .header("Authorization", format!("Token {clean_token}"))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("Server returned HTTP {}", res.status().as_u16()));
    }

    let body: ValidateTokenResponse = res
        .json()
        .await
        .map_err(|e| format!("Invalid server response: {e}"))?;

    if body.valid == Some(true) {
        if let Some(username) = body.user_name {
            return Ok(username);
        }
    }

    Err(body
        .message
        .unwrap_or_else(|| "Token was rejected by the server.".to_string()))
}

#[derive(Debug, Deserialize)]
struct MobileTokenActor {
    username: String,
}

#[derive(Debug, Deserialize)]
struct MobileTokenResponse {
    token: String,
    actor: MobileTokenActor,
}

pub async fn exchange_pkce_code(
    client: &Client,
    server_url: &str,
    code: &str,
    code_verifier: &str,
    device_name: &str,
) -> Result<(String, String), String> {
    let origin = normalize_server_url(server_url)?;
    let res = client
        .post(format!("{origin}/api/v1/mobile/token"))
        .json(&json!({
            "code": code,
            "code_verifier": code_verifier,
            "device_name": device_name,
        }))
        .send()
        .await
        .map_err(|e| format!("Token exchange failed: {e}"))?;

    if !res.status().is_success() {
        return Err(format!(
            "Token exchange returned HTTP {}",
            res.status().as_u16()
        ));
    }

    let body: MobileTokenResponse = res
        .json()
        .await
        .map_err(|e| format!("Invalid token exchange response: {e}"))?;

    Ok((body.token, body.actor.username))
}

#[allow(clippy::too_many_arguments)]
pub fn build_now_playing_payload(
    artist: &str,
    track: &str,
    album: Option<&str>,
    album_artist: Option<&str>,
    duration_sec: Option<f64>,
    visibility: Option<&str>,
    player_name: &str,
) -> serde_json::Value {
    let clean_album_artist = album_artist.map(str::trim).filter(|s| !s.is_empty());
    let mut additional_info = json!({
        "submission_client": "FediScrobble Desktop",
        "submission_client_version": env!("CARGO_PKG_VERSION"),
        "media_player": player_name,
    });
    if let Some(dur) = duration_sec {
        if dur > 0.0 && dur.is_finite() {
            additional_info["duration"] = json!(dur.round() as i64);
        }
    }
    if let Some(aa) = clean_album_artist {
        additional_info["album_artist"] = json!(aa);
    }
    if let Some(vis) = visibility.filter(|v| *v == "followers") {
        additional_info["fediscrobble_visibility"] = json!(vis);
    }

    let mut metadata = json!({
        "artist_name": artist,
        "track_name": track,
        "additional_info": additional_info,
    });
    if let Some(rel) = album.filter(|a| !a.trim().is_empty()) {
        metadata["release_name"] = json!(rel);
    }
    if let Some(aa) = clean_album_artist {
        metadata["album_artist"] = json!(aa);
    }

    json!({
        "listen_type": "playing_now",
        "payload": [{ "track_metadata": metadata }]
    })
}

pub fn build_scrobble_batch_payload(items: &[QueuedScrobble]) -> serde_json::Value {
    let payload: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            let clean_album_artist = item
                .album_artist
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let mut additional_info = json!({
                "submission_client": "FediScrobble Desktop",
                "submission_client_version": env!("CARGO_PKG_VERSION"),
                "media_player": item.player_name,
            });
            if let Some(dur) = item.duration_sec {
                if dur > 0.0 && dur.is_finite() {
                    additional_info["duration"] = json!(dur.round() as i64);
                }
            }
            if let Some(aa) = clean_album_artist {
                additional_info["album_artist"] = json!(aa);
            }
            if let Some(vis) = item.visibility.as_deref().filter(|v| *v == "followers") {
                additional_info["fediscrobble_visibility"] = json!(vis);
            }
            let mut metadata = json!({
                "artist_name": item.artist,
                "track_name": item.track,
                "additional_info": additional_info,
            });
            if let Some(rel) = item.album.as_deref().filter(|a| !a.trim().is_empty()) {
                metadata["release_name"] = json!(rel);
            }
            if let Some(aa) = clean_album_artist {
                metadata["album_artist"] = json!(aa);
            }
            json!({
                "listened_at": item.listened_at_sec,
                "track_metadata": metadata,
            })
        })
        .collect();

    let listen_type = if items.len() == 1 { "single" } else { "import" };
    json!({
        "listen_type": listen_type,
        "payload": payload,
    })
}

pub fn build_love_payload(
    recording_msid: Option<&str>,
    artist: &str,
    track: &str,
    album: Option<&str>,
    duration_sec: Option<f64>,
    visibility: Option<&str>,
    loved: bool,
) -> serde_json::Value {
    let msid = recording_msid
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback_recording_msid(artist, track));

    let mut additional_info = serde_json::Map::new();
    if let Some(dur) = duration_sec {
        if dur > 0.0 && dur.is_finite() {
            additional_info.insert("duration_ms".to_string(), json!((dur * 1000.0).round() as i64));
        }
    }
    if let Some(vis) = visibility.filter(|v| *v == "followers") {
        additional_info.insert("fediscrobble_visibility".to_string(), json!(vis));
    }

    let mut metadata = serde_json::Map::new();
    metadata.insert("artist_name".to_string(), json!(artist));
    metadata.insert("track_name".to_string(), json!(track));
    if let Some(rel) = album.map(str::trim).filter(|a| !a.is_empty()) {
        metadata.insert("release_name".to_string(), json!(rel));
    }
    if !additional_info.is_empty() {
        metadata.insert(
            "additional_info".to_string(),
            serde_json::Value::Object(additional_info),
        );
    }

    json!({
        "recording_msid": msid,
        "score": if loved { 1 } else { 0 },
        "track_metadata": serde_json::Value::Object(metadata),
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn submit_now_playing(
    client: &Client,
    server_url: &str,
    token: &str,
    artist: &str,
    track: &str,
    album: Option<&str>,
    album_artist: Option<&str>,
    duration_sec: Option<f64>,
    visibility: Option<&str>,
    player_name: &str,
) -> Result<Option<String>, ApiError> {
    let origin = normalize_server_url(server_url).map_err(ApiError::Message)?;
    let body = build_now_playing_payload(
        artist,
        track,
        album,
        album_artist,
        duration_sec,
        visibility,
        player_name,
    );

    let res = client
        .post(format!("{origin}/1/submit-listens"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&body)
        .send()
        .await
        .map_err(|e| ApiError::Message(format!("Network error: {e}")))?;

    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(ApiError::Unauthorized(
            "Session expired or token revoked. Sign in again to sync.".to_string(),
        ));
    }
    if !res.status().is_success() {
        return Err(ApiError::Message(format!("HTTP {}", res.status().as_u16())));
    }
    let parsed = res.json::<SubmitListensResponse>().await.ok();
    let msid = parsed
        .and_then(|p| p.recording_msid)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Ok(msid)
}

pub async fn submit_scrobble_batch(
    client: &Client,
    server_url: &str,
    token: &str,
    items: &[QueuedScrobble],
) -> Result<Option<String>, ApiError> {
    if items.is_empty() {
        return Ok(None);
    }
    let origin = normalize_server_url(server_url).map_err(ApiError::Message)?;
    let body = build_scrobble_batch_payload(items);

    let res = client
        .post(format!("{origin}/1/submit-listens"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&body)
        .send()
        .await
        .map_err(|e| ApiError::Message(format!("Network error: {e}")))?;

    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(ApiError::Unauthorized(
            "Session expired or token revoked. Sign in again to sync.".to_string(),
        ));
    }
    if !res.status().is_success() {
        return Err(ApiError::Message(format!("HTTP {}", res.status().as_u16())));
    }
    let parsed = res.json::<SubmitListensResponse>().await.ok();
    let msid = parsed
        .and_then(|p| p.recording_msid)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Ok(msid)
}

#[allow(clippy::too_many_arguments)]
pub async fn submit_love(
    client: &Client,
    server_url: &str,
    token: &str,
    recording_msid: Option<&str>,
    artist: &str,
    track: &str,
    album: Option<&str>,
    duration_sec: Option<f64>,
    visibility: Option<&str>,
    loved: bool,
) -> Result<(), ApiError> {
    let origin = normalize_server_url(server_url).map_err(ApiError::Message)?;
    let body = build_love_payload(
        recording_msid,
        artist,
        track,
        album,
        duration_sec,
        visibility,
        loved,
    );

    let res = client
        .post(format!("{origin}/1/feedback/recording-feedback"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&body)
        .send()
        .await
        .map_err(|e| ApiError::Message(format!("Network error: {e}")))?;

    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(ApiError::Unauthorized(
            "Session expired or token revoked. Sign in again to continue.".to_string(),
        ));
    }
    if !res.status().is_success() {
        let status = res.status().as_u16();
        let detail = res
            .json::<ErrorResponse>()
            .await
            .ok()
            .and_then(|e| e.error)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(ApiError::Message(detail));
    }
    Ok(())
}

pub async fn share_spin(
    client: &Client,
    server_url: &str,
    token: &str,
    scrobble_id: Option<&str>,
    comment: Option<&str>,
    post_to_mastodon: bool,
    mastodon_mode: &str,
) -> Result<ShareSpinResult, ApiError> {
    let origin = normalize_server_url(server_url).map_err(ApiError::Message)?;
    let mode = if mastodon_mode == "native" {
        "native"
    } else {
        "boost"
    };

    let mut body = serde_json::Map::new();
    if let Some(id) = scrobble_id.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert("scrobble_id".to_string(), json!(id));
    } else {
        body.insert("use_now_playing".to_string(), json!(true));
    }
    if let Some(note) = comment.map(str::trim).filter(|s| !s.is_empty()) {
        let clipped: String = note.chars().take(280).collect();
        body.insert("comment".to_string(), json!(clipped));
    }
    body.insert("post_to_mastodon".to_string(), json!(post_to_mastodon));
    body.insert("mastodon_mode".to_string(), json!(mode));

    let res = client
        .post(format!("{origin}/api/v1/mobile/share-spin"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&serde_json::Value::Object(body))
        .send()
        .await
        .map_err(|e| ApiError::Message(format!("Network error: {e}")))?;

    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(ApiError::Unauthorized(
            "Session expired or token revoked. Sign in again to share.".to_string(),
        ));
    }
    if !res.status().is_success() {
        let status = res.status().as_u16();
        let detail = res
            .json::<ErrorResponse>()
            .await
            .ok()
            .and_then(|e| e.error)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(ApiError::Message(detail));
    }

    res.json::<ShareSpinResult>()
        .await
        .map_err(|e| ApiError::Message(format!("Invalid share response: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_https_and_loopback_only() {
        assert_eq!(
            normalize_server_url("https://fediscrobble.app/").unwrap(),
            "https://fediscrobble.app"
        );
        assert_eq!(
            normalize_server_url("http://localhost:5173/api").unwrap(),
            "http://localhost:5173"
        );
        assert_eq!(
            normalize_server_url("http://127.0.0.1:3042").unwrap(),
            "http://127.0.0.1:3042"
        );
        assert_eq!(
            normalize_server_url("http://[::1]:3042").unwrap(),
            "http://[::1]:3042"
        );
        assert!(normalize_server_url("http://fediscrobble.app").is_err());
        assert!(normalize_server_url("http://example.com:3042").is_err());
        assert!(normalize_server_url("ftp://fediscrobble.app").is_err());
    }

    #[test]
    fn builds_deterministic_fallback_msid_uuid_format() {
        let m1 = fallback_recording_msid("STARSET", "My Demons");
        let m2 = fallback_recording_msid("  starset ", "MY   demons");
        assert_eq!(m1, m2);
        let parts: Vec<&str> = m1.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[1].len(), 4);
        assert!(parts[2].starts_with('5') && parts[2].len() == 4);
        assert!(parts[3].starts_with('8') && parts[3].len() == 4);
        assert_eq!(parts[4].len(), 12);
    }

    #[test]
    fn builds_love_payload_with_msid_and_track_metadata() {
        let payload = build_love_payload(
            Some("msid-abc"),
            "Deftones",
            "Digital Bath",
            Some("White Pony"),
            Some(255.2),
            Some("followers"),
            true,
        );
        assert_eq!(payload["recording_msid"], "msid-abc");
        assert_eq!(payload["score"], 1);
        assert_eq!(payload["track_metadata"]["artist_name"], "Deftones");
        assert_eq!(payload["track_metadata"]["track_name"], "Digital Bath");
        assert_eq!(payload["track_metadata"]["release_name"], "White Pony");
        assert_eq!(
            payload["track_metadata"]["additional_info"]["duration_ms"],
            255200
        );
        assert_eq!(
            payload["track_metadata"]["additional_info"]["fediscrobble_visibility"],
            "followers"
        );
    }

    #[test]
    fn includes_album_artist_and_visibility_in_scrobble_batch() {
        let batch = build_scrobble_batch_payload(&[QueuedScrobble {
            id: "1".to_string(),
            track: "Instant Crush".to_string(),
            artist: "Daft Punk feat. Julian Casablancas".to_string(),
            album: Some("Random Access Memories".to_string()),
            album_artist: Some("Daft Punk".to_string()),
            visibility: Some("followers".to_string()),
            duration_sec: Some(337.0),
            listened_at_sec: 1_700_000_000,
            player_name: "Apple Music".to_string(),
            attempts: 0,
            next_retry_at_ms: 0,
            last_error: None,
        }]);
        assert_eq!(batch["listen_type"], "single");
        let meta = &batch["payload"][0]["track_metadata"];
        assert_eq!(meta["album_artist"], "Daft Punk");
        assert_eq!(meta["additional_info"]["album_artist"], "Daft Punk");
        assert_eq!(
            meta["additional_info"]["fediscrobble_visibility"],
            "followers"
        );
    }
}
