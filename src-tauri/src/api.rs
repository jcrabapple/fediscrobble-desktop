use crate::models::QueuedScrobble;
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;
use url::Url;

pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Enter a FediScrobble server URL.".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "Enter a valid http(s) URL.".to_string())?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("Server URL must start with https:// or http://.".to_string());
    }
    Ok(parsed.origin().ascii_serialization())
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

pub async fn submit_now_playing(
    client: &Client,
    server_url: &str,
    token: &str,
    artist: &str,
    track: &str,
    album: Option<&str>,
    duration_sec: Option<f64>,
    player_name: &str,
) -> Result<(), String> {
    let origin = normalize_server_url(server_url)?;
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

    let mut metadata = json!({
        "artist_name": artist,
        "track_name": track,
        "additional_info": additional_info,
    });
    if let Some(rel) = album.filter(|a| !a.trim().is_empty()) {
        metadata["release_name"] = json!(rel);
    }

    let res = client
        .post(format!("{origin}/1/submit-listens"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&json!({
            "listen_type": "playing_now",
            "payload": [{ "track_metadata": metadata }]
        }))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status().as_u16()));
    }
    Ok(())
}

pub async fn submit_scrobble_batch(
    client: &Client,
    server_url: &str,
    token: &str,
    items: &[QueuedScrobble],
) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    let origin = normalize_server_url(server_url)?;
    let payload: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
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
            let mut metadata = json!({
                "artist_name": item.artist,
                "track_name": item.track,
                "additional_info": additional_info,
            });
            if let Some(rel) = item.album.as_deref().filter(|a| !a.trim().is_empty()) {
                metadata["release_name"] = json!(rel);
            }
            json!({
                "listened_at": item.listened_at_sec,
                "track_metadata": metadata,
            })
        })
        .collect();

    let listen_type = if items.len() == 1 { "single" } else { "import" };
    let res = client
        .post(format!("{origin}/1/submit-listens"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&json!({
            "listen_type": listen_type,
            "payload": payload,
        }))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status().as_u16()));
    }
    Ok(())
}

pub async fn submit_love(
    client: &Client,
    server_url: &str,
    token: &str,
    artist: &str,
    track: &str,
    loved: bool,
) -> Result<(), String> {
    let origin = normalize_server_url(server_url)?;
    let res = client
        .post(format!("{origin}/1/feedback/recording-feedback"))
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&json!({
            "score": if loved { 1 } else { 0 },
            "artist_name": artist,
            "track_name": track,
        }))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status().as_u16()));
    }
    Ok(())
}
