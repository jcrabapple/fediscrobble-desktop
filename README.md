# FediScrobble Desktop

Lightweight cross-platform tray scrobbler for **macOS, Linux, and Windows**, built with **Rust + Tauri v2**.

## Platform Media Support

- **Linux**: Native D-Bus **MPRIS2** (`zbus`) — automatically detects Spotify, Strawberry, Rhythmbox, VLC, Cider, Tidal, MPD, and browsers.
- **Windows**: Native **SMTC** (`GlobalSystemMediaTransportControls`) — automatically detects Spotify, Apple Music, Tidal, MusicBee, foobar2000, and browsers.
- **macOS**: Native **Apple Music (`Music.app`)**, **Spotify**, **Swinsian**, and **VOX** via JXA (`osascript`).

## Features

- **1-click Fediverse sign-in** via RFC 8252 loopback PKCE (`http://127.0.0.1:<port>/callback`) against [fediscrobble.app](https://fediscrobble.app) or any self-hosted FediScrobble server (plus manual scrobble token login).
- **System tray / menu bar**: Lives quietly in the tray; closing the window hides it instead of stopping scrobbling.
- **Per-player toggles**: Enable or disable any detected media player (for instance, disable browsers if you use the FediScrobble browser extension).
- **Offline queue**: Persists failed scrobbles locally and retries automatically with exponential backoff.
- **Love & Skip**: Love tracks directly to FediScrobble or skip the current spin.

## Development

```bash
pnpm install
pnpm icons
pnpm typecheck
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
pnpm tauri build
```
