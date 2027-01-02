# FediScrobble Desktop

Lightweight cross-platform tray scrobbler for **macOS, Linux, and Windows**, built with **Rust + Tauri v2**.

## Platform Media Support

- **Linux**: Native D-Bus **MPRIS2** (`zbus`) — automatically detects Spotify, Strawberry, Rhythmbox, VLC, Cider, Tidal, MPD, and browsers, including `xesam:albumArtist`.
- **Windows**: Native **SMTC** (`GlobalSystemMediaTransportControls`) — automatically detects Spotify, Apple Music, Tidal, MusicBee, foobar2000, and browsers, including `AlbumArtist`.
- **macOS**: Native **Apple Music (`Music.app`)**, **Spotify**, **Swinsian**, and **VOX** via JXA (`osascript`) plus bundled **MediaRemote** adapter (Deezer, Tidal, Qobuz, browsers), including `albumArtist`. Runs as an `LSUIElement` menu-bar accessory utility.

## Features

- **1-click Fediverse sign-in** via RFC 8252 loopback PKCE (`http://127.0.0.1:<port>/callback`) against [fediscrobble.app](https://fediscrobble.app) or any HTTPS self-hosted FediScrobble server (`http://` allowed only for loopback hosts), plus manual scrobble token login.
- **Repeat-One loop tracking**: Detects loop-back on already-scrobbled tracks and records each full play.
- **Love & Share spin**: Sends `recording_msid` (with deterministic fallback) and nested `track_metadata` for loves, includes inline **Share** with optional Mastodon cross-posting (**Boost from FediScrobble** vs **Native Mastodon post**), and surfaces errors/warnings visibly.
- **Private mode**: Toggle followers-only scrobbles and loves from the window header or tray menu.
- **System tray / menu bar**: Lives quietly in the tray; closing the window hides it instead of stopping scrobbling.
- **Per-player toggles**: Enable or disable any detected media player (for instance, disable browsers if you use the FediScrobble browser extension).
- **Offline queue & re-auth safety**: Persists `state.json` with `0600` permissions (dir `0700`) on Unix, retries failed scrobbles with exponential backoff, and pauses retries on HTTP `401` while keeping the queue intact for re-sign-in.

## Development

```bash
pnpm install
pnpm icons
pnpm typecheck
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
pnpm tauri build
```
