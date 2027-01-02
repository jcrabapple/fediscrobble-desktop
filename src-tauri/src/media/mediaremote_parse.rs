use crate::models::TrackSnapshot;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MediaRemoteRaw {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    duration: Option<f64>,
    elapsed_time_now: Option<f64>,
    elapsed_time: Option<f64>,
    playing: Option<bool>,
    is_advertisement: Option<bool>,
    bundle_identifier: Option<String>,
    parent_application_bundle_identifier: Option<String>,
}

pub fn friendly_macos_bundle_name(bundle_id: &str) -> (String, String) {
    let clean = bundle_id.trim();
    let lower = clean.to_lowercase();

    if lower.contains("deezer") {
        return ("deezer".to_string(), "Deezer".to_string());
    }
    if lower.contains("spotify") {
        return ("spotify".to_string(), "Spotify".to_string());
    }
    if lower == "com.apple.music" || lower.contains("apple.music") || lower.contains("itunes") {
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
    if lower.contains("swinsian") {
        return ("swinsian".to_string(), "Swinsian".to_string());
    }
    if lower.contains("coppertino.vox") || lower.ends_with(".vox") {
        return ("vox".to_string(), "VOX".to_string());
    }
    if lower.contains("videolan.vlc") || lower.ends_with(".vlc") {
        return ("vlc".to_string(), "VLC".to_string());
    }
    if lower.contains("iina") {
        return ("iina".to_string(), "IINA".to_string());
    }
    if lower.contains("google.chrome") {
        return ("chrome".to_string(), "Google Chrome".to_string());
    }
    if lower.contains("brave.browser") {
        return ("brave".to_string(), "Brave".to_string());
    }
    if lower.contains("apple.safari") {
        return ("safari".to_string(), "Safari".to_string());
    }
    if lower.contains("mozilla.firefox") {
        return ("firefox".to_string(), "Firefox".to_string());
    }
    if lower.contains("zen-browser") {
        return ("zen".to_string(), "Zen Browser".to_string());
    }
    if lower.contains("edgemac") {
        return ("edge".to_string(), "Microsoft Edge".to_string());
    }
    if lower.contains("thebrowser.browser") || lower.contains("arc") {
        return ("arc".to_string(), "Arc".to_string());
    }
    if lower.contains("youtube") {
        return ("youtube-music".to_string(), "YouTube Music".to_string());
    }

    let segment = clean
        .split('.')
        .next_back()
        .unwrap_or(clean)
        .trim_end_matches("-desktop")
        .trim_end_matches(".helper")
        .trim();

    if segment.is_empty() {
        return ("macos-media".to_string(), "Media Player".to_string());
    }

    let id = segment.to_lowercase().replace(' ', "-");
    let mut chars = segment.chars();
    let display = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Media Player".to_string(),
    };
    (id, display)
}

pub fn parse_mediaremote_json(raw_json: &str) -> Option<TrackSnapshot> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return None;
    }

    let item: MediaRemoteRaw = serde_json::from_str(trimmed).ok()?;
    if item.is_advertisement == Some(true) {
        return None;
    }

    let track = item.title?.trim().to_string();
    let artist = item.artist?.trim().to_string();
    if track.is_empty() || artist.is_empty() {
        return None;
    }

    let album = item
        .album
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty());
    let album_artist = item
        .album_artist
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty());

    let bundle_id = item
        .parent_application_bundle_identifier
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            item.bundle_identifier
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("macos-media");

    let (player_id, player_name) = friendly_macos_bundle_name(bundle_id);

    let duration_sec = item.duration.filter(|d| d.is_finite() && *d > 0.0);
    let position_sec = item
        .elapsed_time_now
        .or(item.elapsed_time)
        .filter(|p| p.is_finite() && *p >= 0.0);

    Some(TrackSnapshot {
        track,
        artist,
        album,
        album_artist,
        duration_sec,
        position_sec,
        artwork_url: None,
        playing: item.playing.unwrap_or(false),
        player_id,
        player_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_deezer_electron_payload() {
        let json = r#"{
            "title": "Instant Crush",
            "artist": "Daft Punk",
            "album": "Random Access Memories",
            "albumArtist": "Daft Punk",
            "duration": 337.5,
            "elapsedTimeNow": 42.1,
            "playing": true,
            "bundleIdentifier": "com.deezer.deezer-desktop.helper",
            "parentApplicationBundleIdentifier": "com.deezer.deezer-desktop"
        }"#;

        let snap = parse_mediaremote_json(json).expect("expected deezer snapshot");
        assert_eq!(snap.track, "Instant Crush");
        assert_eq!(snap.artist, "Daft Punk");
        assert_eq!(snap.album.as_deref(), Some("Random Access Memories"));
        assert_eq!(snap.album_artist.as_deref(), Some("Daft Punk"));
        assert_eq!(snap.player_id, "deezer");
        assert_eq!(snap.player_name, "Deezer");
        assert!(snap.playing);
        assert_eq!(snap.duration_sec, Some(337.5));
        assert_eq!(snap.position_sec, Some(42.1));
    }

    #[test]
    fn skips_ads_and_null_payloads() {
        assert!(parse_mediaremote_json("null").is_none());
        let ad = r#"{
            "title": "Ad",
            "artist": "Sponsor",
            "playing": true,
            "isAdvertisement": true,
            "bundleIdentifier": "com.spotify.client"
        }"#;
        assert!(parse_mediaremote_json(ad).is_none());
    }

    #[test]
    fn maps_common_macos_bundles() {
        assert_eq!(
            friendly_macos_bundle_name("com.deezer.deezer-desktop"),
            ("deezer".into(), "Deezer".into())
        );
        assert_eq!(
            friendly_macos_bundle_name("com.tidal.desktop"),
            ("tidal".into(), "Tidal".into())
        );
        assert_eq!(
            friendly_macos_bundle_name("com.qobuz.Qobuz"),
            ("qobuz".into(), "Qobuz".into())
        );
        assert_eq!(
            friendly_macos_bundle_name("com.apple.Music"),
            ("apple-music".into(), "Apple Music".into())
        );
    }
}
