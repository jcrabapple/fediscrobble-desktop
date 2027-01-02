use crate::media::mediaremote_parse::parse_mediaremote_json;
use crate::models::TrackSnapshot;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

const MACOS_JXA_SCRIPT: &str = r#"
function safeApp(name, id, label, reader) {
  try {
    var se = Application("System Events");
    var procs = se.processes.whose({ name: name });
    if (procs.length === 0) return null;
    var app = Application(name);
    var res = reader(app);
    if (!res || !res.track || !res.artist) return null;
    res.playerId = id;
    res.playerName = label;
    return res;
  } catch (e) {
    return null;
  }
}

function safeAlbumArtist(t) {
  try {
    return String(t.albumArtist() || "") || null;
  } catch (e) {
    return null;
  }
}

var results = [];

var spotify = safeApp("Spotify", "spotify", "Spotify", function(app) {
  var state = app.playerState();
  if (state !== "playing" && state !== "paused") return null;
  var t = app.currentTrack();
  return {
    track: String(t.name() || ""),
    artist: String(t.artist() || ""),
    album: String(t.album() || "") || null,
    albumArtist: safeAlbumArtist(t),
    durationSec: (Number(t.duration()) || 0) / 1000.0,
    positionSec: Number(app.playerPosition()) || 0,
    artworkUrl: String(t.artworkUrl() || "") || null,
    playing: state === "playing"
  };
});
if (spotify) results.push(spotify);

var music = safeApp("Music", "apple-music", "Apple Music", function(app) {
  var state = app.playerState();
  if (state !== "playing" && state !== "paused") return null;
  var t = app.currentTrack();
  return {
    track: String(t.name() || ""),
    artist: String(t.artist() || ""),
    album: String(t.album() || "") || null,
    albumArtist: safeAlbumArtist(t),
    durationSec: Number(t.duration()) || null,
    positionSec: Number(app.playerPosition()) || 0,
    artworkUrl: null,
    playing: state === "playing"
  };
});
if (music) results.push(music);

var swinsian = safeApp("Swinsian", "swinsian", "Swinsian", function(app) {
  var state = app.playerState();
  if (state !== "playing" && state !== "paused") return null;
  var t = app.currentTrack();
  return {
    track: String(t.name() || ""),
    artist: String(t.artist() || ""),
    album: String(t.album() || "") || null,
    albumArtist: safeAlbumArtist(t),
    durationSec: Number(t.duration()) || null,
    positionSec: Number(app.playerPosition()) || 0,
    artworkUrl: null,
    playing: state === "playing"
  };
});
if (swinsian) results.push(swinsian);

var vox = safeApp("VOX", "vox", "VOX", function(app) {
  var state = app.playerState();
  if (state !== 1 && state !== 0) return null;
  return {
    track: String(app.track() || ""),
    artist: String(app.artist() || ""),
    album: String(app.album() || "") || null,
    albumArtist: null,
    durationSec: Number(app.totalTime()) || null,
    positionSec: Number(app.currentTime()) || 0,
    artworkUrl: null,
    playing: state === 1
  };
});
if (vox) results.push(vox);

JSON.stringify(results);
"#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MacTrackRaw {
    track: String,
    artist: String,
    album: Option<String>,
    album_artist: Option<String>,
    duration_sec: Option<f64>,
    position_sec: Option<f64>,
    artwork_url: Option<String>,
    playing: bool,
    player_id: String,
    player_name: String,
}

fn find_mediaremote_paths(resource_dir: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let dir = resource_dir?;
    let candidates = [
        (
            dir.join("mediaremote/mediaremote-adapter.pl"),
            dir.join("mediaremote/MediaRemoteAdapter.framework"),
        ),
        (
            dir.join("resources/mediaremote/mediaremote-adapter.pl"),
            dir.join("resources/mediaremote/MediaRemoteAdapter.framework"),
        ),
    ];

    for (script, framework) in candidates {
        if script.is_file() && framework.is_dir() {
            return Some((script, framework));
        }
    }
    None
}

async fn poll_mediaremote(resource_dir: Option<&Path>) -> Option<TrackSnapshot> {
    let (script, framework) = find_mediaremote_paths(resource_dir)?;
    let fut = Command::new("/usr/bin/perl")
        .arg(&script)
        .arg(&framework)
        .args(["get", "--now", "--no-artwork"])
        .output();

    let out = tokio::time::timeout(Duration::from_millis(2500), fut)
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_mediaremote_json(&stdout)
}

async fn poll_jxa() -> Vec<TrackSnapshot> {
    let fut = Command::new("osascript")
        .args(["-l", "JavaScript", "-e", MACOS_JXA_SCRIPT])
        .output();

    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_millis(2500), fut).await else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    let raw_str = String::from_utf8_lossy(&out.stdout);
    let parsed: Vec<MacTrackRaw> = serde_json::from_str(raw_str.trim()).unwrap_or_default();

    parsed
        .into_iter()
        .map(|item| TrackSnapshot {
            track: item.track,
            artist: item.artist,
            album: item.album,
            album_artist: item
                .album_artist
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty()),
            duration_sec: item.duration_sec.filter(|&d| d > 0.0),
            position_sec: item.position_sec,
            artwork_url: item
                .artwork_url
                .filter(|u| u.starts_with("https://") || u.starts_with("http://")),
            playing: item.playing,
            player_id: item.player_id,
            player_name: item.player_name,
        })
        .collect()
}

pub async fn poll_macos(resource_dir: Option<&Path>) -> Vec<TrackSnapshot> {
    let (mr_snap, jxa_snaps) = tokio::join!(poll_mediaremote(resource_dir), poll_jxa());

    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    if let Some(snap) = mr_snap {
        seen_ids.insert(snap.player_id.clone());
        out.push(snap);
    }

    for snap in jxa_snaps {
        if !seen_ids.contains(&snap.player_id) {
            seen_ids.insert(snap.player_id.clone());
            out.push(snap);
        }
    }

    out
}
