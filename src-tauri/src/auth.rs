use crate::api::{exchange_pkce_code, normalize_server_url};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

fn random_base64url(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub struct PendingLoopbackAuth {
    pub authorize_url: String,
    pub listener: TcpListener,
    pub server_url: String,
    pub state: String,
    pub verifier: String,
}

pub async fn prepare_loopback_pkce(server_url: &str) -> Result<PendingLoopbackAuth, String> {
    let origin = normalize_server_url(server_url)?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Could not start local sign-in listener: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Could not read local port: {e}"))?
        .port();

    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let verifier = random_base64url(48);
    let challenge = pkce_challenge(&verifier);
    let state = random_base64url(24);

    let mut auth_url = Url::parse(&format!("{origin}/auth/mobile"))
        .map_err(|_| "Invalid server URL.".to_string())?;
    auth_url
        .query_pairs_mut()
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("redirect_uri", &redirect_uri);

    Ok(PendingLoopbackAuth {
        authorize_url: auth_url.to_string(),
        listener,
        server_url: origin,
        state,
        verifier,
    })
}

pub async fn complete_loopback_pkce(
    client: &Client,
    pending: PendingLoopbackAuth,
) -> Result<(String, String), String> {
    let accept_res = tokio::time::timeout(Duration::from_secs(180), pending.listener.accept())
        .await
        .map_err(|_| "Sign-in timed out after 3 minutes.".to_string())?
        .map_err(|e| format!("Callback listener error: {e}"))?;

    let (mut stream, _) = accept_res;
    let mut buf = [0u8; 4096];
    let n = stream
        .read(&mut buf)
        .await
        .map_err(|e| format!("Failed reading callback request: {e}"))?;
    let req_text = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_text.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");

    let parsed = Url::parse(&format!("http://127.0.0.1{path}"))
        .map_err(|_| "Malformed callback URL.".to_string())?;
    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();

    let returned_state = params.get("state").map(String::as_str).unwrap_or("");
    let code = params.get("code").map(String::as_str).unwrap_or("");

    let (status_line, html_body, result) = if returned_state != pending.state || code.is_empty() {
        (
            "HTTP/1.1 400 Bad Request",
            "<!doctype html><meta charset=utf-8><title>FediScrobble</title><body style='font-family:system-ui;background:#0b0e13;color:#eef2f7;display:grid;place-items:center;min-height:100vh'><div><h1>Sign-in failed</h1><p>Invalid or mismatched authorization response. Please try again in FediScrobble Desktop.</p></div></body>",
            Err("Authorization state mismatch or missing code.".to_string()),
        )
    } else {
        let device_name = format!("FediScrobble Desktop ({})", std::env::consts::OS);
        match exchange_pkce_code(
            client,
            &pending.server_url,
            code,
            &pending.verifier,
            &device_name,
        )
        .await
        {
            Ok((token, username)) => (
                "HTTP/1.1 200 OK",
                "<!doctype html><meta charset=utf-8><title>FediScrobble Connected</title><body style='font-family:system-ui;background:#0b0e13;color:#eef2f7;display:grid;place-items:center;min-height:100vh'><div style='text-align:center'><h1 style='color:#2ee5b5'>Connected to FediScrobble</h1><p>You can close this browser tab and return to FediScrobble Desktop.</p></div></body>",
                Ok((token, username)),
            ),
            Err(err) => (
                "HTTP/1.1 500 Internal Server Error",
                "<!doctype html><meta charset=utf-8><title>FediScrobble</title><body style='font-family:system-ui;background:#0b0e13;color:#eef2f7;display:grid;place-items:center;min-height:100vh'><div><h1>Could not finish sign-in</h1><p>Please return to FediScrobble Desktop and try again.</p></div></body>",
                Err(err),
            ),
        }
    };

    let response = format!(
        "{status_line}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html_body}",
        html_body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;

    result
}
