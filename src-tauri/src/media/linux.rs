use crate::models::TrackSnapshot;
use std::collections::HashMap;
use zbus::zvariant::OwnedValue;
use zbus::{Connection, Proxy};

fn extract_string(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let val = map.get(key)?;
    if let Ok(s) = <&str>::try_from(val) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_string_list(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let val = map.get(key)?;
    if let Ok(list) = Vec::<String>::try_from(val.clone()) {
        let joined = list
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    extract_string(map, key)
}

fn extract_duration_sec(map: &HashMap<String, OwnedValue>) -> Option<f64> {
    let val = map.get("mpris:length")?;
    if let Ok(us) = i64::try_from(val) {
        if us > 0 {
            return Some((us as f64) / 1_000_000.0);
        }
    }
    if let Ok(us) = u64::try_from(val) {
        if us > 0 {
            return Some((us as f64) / 1_000_000.0);
        }
    }
    None
}

fn friendly_player_id(bus_name: &str) -> String {
    let stripped = bus_name
        .strip_prefix("org.mpris.MediaPlayer2.")
        .unwrap_or(bus_name);
    stripped
        .split(".instance")
        .next()
        .unwrap_or(stripped)
        .to_lowercase()
}

pub async fn poll_mpris() -> Vec<TrackSnapshot> {
    let Ok(conn) = Connection::session().await else {
        return Vec::new();
    };

    let Ok(dbus_proxy) = Proxy::new(
        &conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    else {
        return Vec::new();
    };

    let Ok(names) = dbus_proxy.call::<_, _, Vec<String>>("ListNames", &()).await else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for bus_name in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        let Ok(player_proxy) = Proxy::new(
            &conn,
            bus_name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await
        else {
            continue;
        };

        let status: String = player_proxy
            .get_property("PlaybackStatus")
            .await
            .unwrap_or_default();
        if status.eq_ignore_ascii_case("Stopped") || status.is_empty() {
            continue;
        }
        let playing = status.eq_ignore_ascii_case("Playing");

        let Ok(metadata) = player_proxy
            .get_property::<HashMap<String, OwnedValue>>("Metadata")
            .await
        else {
            continue;
        };

        let Some(track) = extract_string(&metadata, "xesam:title") else {
            continue;
        };
        let Some(artist) = extract_string_list(&metadata, "xesam:artist") else {
            continue;
        };
        let album = extract_string(&metadata, "xesam:album");
        let album_artist = extract_string_list(&metadata, "xesam:albumArtist");
        let duration_sec = extract_duration_sec(&metadata);
        let artwork_url = extract_string(&metadata, "mpris:artUrl")
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"));

        let position_sec = player_proxy
            .get_property::<i64>("Position")
            .await
            .ok()
            .filter(|&p| p >= 0)
            .map(|p| (p as f64) / 1_000_000.0);

        let root_identity = Proxy::new(
            &conn,
            bus_name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2",
        )
        .await
        .ok();
        let player_name = if let Some(root) = root_identity {
            root.get_property::<String>("Identity")
                .await
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| friendly_player_id(&bus_name))
        } else {
            friendly_player_id(&bus_name)
        };

        out.push(TrackSnapshot {
            track,
            artist,
            album,
            album_artist,
            duration_sec,
            position_sec,
            artwork_url,
            playing,
            player_id: friendly_player_id(&bus_name),
            player_name,
        });
    }

    out
}
