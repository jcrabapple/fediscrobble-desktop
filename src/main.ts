import './styles.css';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

interface ActiveSession {
  key: string;
  track: string;
  artist: string;
  album: string | null;
  albumArtist?: string | null;
  durationSec: number | null;
  artworkUrl: string | null;
  playerId: string;
  playerName: string;
  playing: boolean;
  accumulatedPlayMs: number;
  thresholdMs: number;
  scrobbled: boolean;
  skipped: boolean;
  loved: boolean;
}

interface DetectedPlayer {
  id: string;
  name: string;
  playing: boolean;
  enabled: boolean;
}

interface RecentScrobble {
  id: string;
  track: string;
  artist: string;
  listenedAtSec: number;
  playerName: string;
}

interface AppStateSnapshot {
  connected: boolean;
  serverUrl: string;
  username: string;
  paused: boolean;
  privateMode: boolean;
  authExpired: boolean;
  platform: string;
  activeSession: ActiveSession | null;
  detectedPlayers: DetectedPlayer[];
  queueCount: number;
  recentScrobbles: RecentScrobble[];
  lastSyncError: string | null;
}

interface ShareSpinResult {
  noteUri: string;
  mastodonUrl: string | null;
  mastodonWarning: string | null;
}

function el<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing #${id}`);
  return node as T;
}

function formatAgo(unixSec: number): string {
  const delta = Math.max(0, Math.floor(Date.now() / 1000) - unixSec);
  if (delta < 60) return 'now';
  if (delta < 3600) return `${Math.floor(delta / 60)}m`;
  if (delta < 86400) return `${Math.floor(delta / 3600)}h`;
  return `${Math.floor(delta / 86400)}d`;
}

let state: AppStateSnapshot | null = null;
let showingReauth = false;

function clearActionFeedback(): void {
  const errEl = el<HTMLElement>('action-error');
  const statusEl = el<HTMLElement>('action-status');
  errEl.hidden = true;
  errEl.textContent = '';
  statusEl.hidden = true;
  statusEl.textContent = '';
}

function showActionError(message: string): void {
  const errEl = el<HTMLElement>('action-error');
  const statusEl = el<HTMLElement>('action-status');
  statusEl.hidden = true;
  statusEl.textContent = '';
  errEl.textContent = message;
  errEl.hidden = false;
}

function showActionStatus(message: string): void {
  const errEl = el<HTMLElement>('action-error');
  const statusEl = el<HTMLElement>('action-status');
  errEl.hidden = true;
  errEl.textContent = '';
  statusEl.textContent = message;
  statusEl.hidden = false;
}

function setSharePanelOpen(open: boolean): void {
  const panel = el<HTMLFormElement>('share-panel');
  const btn = el<HTMLButtonElement>('btn-share');
  panel.hidden = !open;
  btn.setAttribute('aria-expanded', String(open));
}

function render(next: AppStateSnapshot): void {
  state = next;
  const showSetup = !next.connected || showingReauth;

  el<HTMLElement>('setup-view').hidden = !showSetup;
  el<HTMLElement>('connected-view').hidden = showSetup;
  el<HTMLButtonElement>('btn-private').hidden = !next.connected || showingReauth;
  el<HTMLButtonElement>('btn-pause').hidden = !next.connected || showingReauth;
  el<HTMLButtonElement>('btn-profile').hidden = !next.connected || showingReauth;
  el<HTMLButtonElement>('btn-cancel-reauth').hidden = !(next.connected && showingReauth);

  if (showSetup) {
    const serverInput = el<HTMLInputElement>('input-server');
    if ((!serverInput.value || showingReauth) && next.serverUrl) {
      serverInput.value = next.serverUrl;
    }
    return;
  }

  const privateBtn = el<HTMLButtonElement>('btn-private');
  privateBtn.setAttribute('aria-pressed', String(next.privateMode));
  privateBtn.textContent = next.privateMode ? 'Private: On' : 'Private';
  el<HTMLElement>('private-badge').hidden = !next.privateMode;

  const pauseBtn = el<HTMLButtonElement>('btn-pause');
  pauseBtn.textContent = next.paused ? 'Resume' : 'Pause';
  pauseBtn.setAttribute('aria-pressed', String(next.paused));

  el<HTMLElement>('account-badge').textContent = `@${next.username}`;
  el<HTMLElement>('platform-badge').textContent = next.platform;
  el<HTMLElement>('server-label').textContent = next.serverUrl.replace(/^https?:\/\//, '');

  const banner = el<HTMLElement>('sync-banner');
  const reauthBtn = el<HTMLButtonElement>('btn-reauth');
  const flushBtn = el<HTMLButtonElement>('btn-flush');

  if (next.authExpired) {
    banner.hidden = false;
    banner.classList.add('banner-error');
    el<HTMLElement>('sync-banner-text').textContent =
      next.queueCount > 0
        ? `Session expired (${next.queueCount} queued scrobble${next.queueCount === 1 ? '' : 's'} preserved).`
        : 'Session expired or token revoked. Sign in again to continue scrobbling.';
    reauthBtn.hidden = false;
    flushBtn.hidden = true;
  } else if (next.queueCount > 0 || next.lastSyncError) {
    banner.hidden = false;
    banner.classList.remove('banner-error');
    el<HTMLElement>('sync-banner-text').textContent =
      next.queueCount > 0
        ? `${next.queueCount} queued scrobble${next.queueCount === 1 ? '' : 's'} waiting to sync`
        : next.lastSyncError || '';
    reauthBtn.hidden = true;
    flushBtn.hidden = false;
  } else {
    banner.hidden = true;
    banner.classList.remove('banner-error');
  }

  const session = next.activeSession;
  const nowBody = el<HTMLElement>('now-body');
  const nowEmpty = el<HTMLElement>('now-empty');
  const progressWrap = el<HTMLElement>('progress-wrap');

  if (session) {
    nowBody.hidden = false;
    nowEmpty.hidden = true;
    progressWrap.hidden = false;

    el<HTMLElement>('now-status').textContent = next.paused
      ? 'Paused'
      : session.skipped
        ? 'Skipped'
        : session.scrobbled
          ? 'Scrobbled ✓'
          : session.playing
            ? 'Now playing'
            : 'Paused in player';
    el<HTMLElement>('now-player').textContent = session.playerName;
    el<HTMLElement>('now-track').textContent = session.track;
    el<HTMLElement>('now-artist').textContent = session.artist;
    el<HTMLElement>('now-album').textContent = session.album || '';

    const art = el<HTMLImageElement>('now-art');
    const fallback = el<HTMLElement>('now-art-fallback');
    if (session.artworkUrl) {
      art.src = session.artworkUrl;
      art.hidden = false;
      fallback.hidden = true;
      art.onerror = () => {
        art.hidden = true;
        fallback.hidden = false;
      };
    } else {
      art.hidden = true;
      fallback.hidden = false;
    }

    const pct = session.scrobbled
      ? 100
      : session.thresholdMs > 0
        ? Math.min(100, Math.round((session.accumulatedPlayMs / session.thresholdMs) * 100))
        : 0;
    el<HTMLElement>('progress-bar').style.width = `${pct}%`;
    el<HTMLElement>('progress-text').textContent = session.skipped
      ? 'Will not scrobble'
      : session.scrobbled
        ? 'Saved to FediScrobble'
        : `${pct}% to scrobble`;

    const loveBtn = el<HTMLButtonElement>('btn-love');
    loveBtn.setAttribute('aria-pressed', String(session.loved));
    loveBtn.textContent = session.loved ? '♥ Loved' : '♥ Love';
    el<HTMLButtonElement>('btn-skip').disabled = session.skipped || session.scrobbled;
  } else {
    el<HTMLElement>('now-status').textContent = next.paused ? 'Paused' : 'Idle';
    el<HTMLElement>('now-player').textContent = '';
    nowBody.hidden = true;
    nowEmpty.hidden = false;
    progressWrap.hidden = true;
    setSharePanelOpen(false);
  }

  const playersList = el<HTMLUListElement>('players-list');
  const playersEmpty = el<HTMLElement>('players-empty');
  playersList.replaceChildren();
  playersEmpty.hidden = next.detectedPlayers.length > 0;
  for (const player of next.detectedPlayers) {
    const li = document.createElement('li');
    li.className = 'list-item';

    const label = document.createElement('label');
    label.className = 'player-toggle';
    const cb = document.createElement('input');
    cb.type = 'checkbox';
    cb.checked = player.enabled;
    cb.addEventListener('change', () => {
      void invoke<AppStateSnapshot>('toggle_player', {
        playerId: player.id,
        enabled: cb.checked,
      })
        .then(render)
        .catch((err) => showActionError(String(err)));
    });
    const name = document.createElement('span');
    name.textContent = player.name;
    label.append(cb, name);

    const status = document.createElement('span');
    status.className = 'muted small';
    status.textContent = player.playing ? 'Playing' : 'Paused';

    li.append(label, status);
    playersList.append(li);
  }

  const recentList = el<HTMLUListElement>('recent-list');
  const recentEmpty = el<HTMLElement>('recent-empty');
  recentList.replaceChildren();
  recentEmpty.hidden = next.recentScrobbles.length > 0;
  for (const item of next.recentScrobbles.slice(0, 10)) {
    const li = document.createElement('li');
    li.className = 'list-item';
    const text = document.createElement('span');
    text.className = 'truncate';
    text.textContent = `${item.artist} — ${item.track}`;
    text.title = `${item.artist} — ${item.track} (${item.playerName})`;
    const ago = document.createElement('span');
    ago.className = 'muted small';
    ago.textContent = formatAgo(item.listenedAtSec);
    li.append(text, ago);
    recentList.append(li);
  }
}

async function init(): Promise<void> {
  const initial = await invoke<AppStateSnapshot>('get_state');
  render(initial);

  await listen<AppStateSnapshot>('state-updated', (event) => {
    render(event.payload);
  });

  el<HTMLButtonElement>('btn-browser-signin').addEventListener('click', () => {
    void (async () => {
      const btn = el<HTMLButtonElement>('btn-browser-signin');
      const statusEl = el<HTMLElement>('setup-status');
      const errorEl = el<HTMLElement>('setup-error');
      const serverUrl = el<HTMLInputElement>('input-server').value.trim();

      btn.disabled = true;
      errorEl.hidden = true;
      statusEl.hidden = false;
      statusEl.textContent = 'Finish authorizing FediScrobble in your browser…';
      try {
        const next = await invoke<AppStateSnapshot>('sign_in_with_browser', { serverUrl });
        statusEl.hidden = true;
        showingReauth = false;
        clearActionFeedback();
        render(next);
      } catch (err) {
        statusEl.hidden = true;
        errorEl.hidden = false;
        errorEl.textContent = String(err);
      } finally {
        btn.disabled = false;
      }
    })();
  });

  el<HTMLFormElement>('token-form').addEventListener('submit', (e) => {
    e.preventDefault();
    void (async () => {
      const btn = el<HTMLButtonElement>('btn-token-signin');
      const errorEl = el<HTMLElement>('setup-error');
      const serverUrl = el<HTMLInputElement>('input-server').value.trim();
      const token = el<HTMLInputElement>('input-token').value.trim();
      btn.disabled = true;
      errorEl.hidden = true;
      try {
        const next = await invoke<AppStateSnapshot>('sign_in_with_token', { serverUrl, token });
        el<HTMLInputElement>('input-token').value = '';
        showingReauth = false;
        clearActionFeedback();
        render(next);
      } catch (err) {
        errorEl.hidden = false;
        errorEl.textContent = String(err);
      } finally {
        btn.disabled = false;
      }
    })();
  });

  el<HTMLButtonElement>('btn-reauth').addEventListener('click', () => {
    if (!state) return;
    showingReauth = true;
    el<HTMLElement>('setup-error').hidden = true;
    render(state);
  });

  el<HTMLButtonElement>('btn-cancel-reauth').addEventListener('click', () => {
    if (!state) return;
    showingReauth = false;
    el<HTMLElement>('setup-error').hidden = true;
    render(state);
  });

  el<HTMLButtonElement>('btn-private').addEventListener('click', () => {
    if (!state) return;
    clearActionFeedback();
    void invoke<AppStateSnapshot>('set_private_mode', { privateMode: !state.privateMode })
      .then(render)
      .catch((err) => showActionError(String(err)));
  });

  el<HTMLButtonElement>('btn-pause').addEventListener('click', () => {
    if (!state) return;
    void invoke<AppStateSnapshot>('set_paused', { paused: !state.paused })
      .then(render)
      .catch((err) => showActionError(String(err)));
  });

  el<HTMLButtonElement>('btn-profile').addEventListener('click', () => {
    if (!state) return;
    const url = `${state.serverUrl.replace(/\/+$/, '')}/users/${encodeURIComponent(state.username)}`;
    void invoke('open_external_url', { url }).catch((err) => showActionError(String(err)));
  });

  el<HTMLButtonElement>('btn-love').addEventListener('click', () => {
    const btn = el<HTMLButtonElement>('btn-love');
    btn.disabled = true;
    clearActionFeedback();
    void invoke<AppStateSnapshot>('love_current')
      .then(render)
      .catch((err) => showActionError(String(err)))
      .finally(() => {
        btn.disabled = false;
      });
  });

  el<HTMLButtonElement>('btn-share').addEventListener('click', () => {
    const panel = el<HTMLFormElement>('share-panel');
    clearActionFeedback();
    setSharePanelOpen(panel.hidden);
  });

  el<HTMLButtonElement>('btn-share-cancel').addEventListener('click', () => {
    setSharePanelOpen(false);
  });

  el<HTMLInputElement>('share-mastodon').addEventListener('change', (e) => {
    const checked = (e.currentTarget as HTMLInputElement).checked;
    el<HTMLElement>('share-mastodon-mode-wrap').hidden = !checked;
  });

  el<HTMLFormElement>('share-panel').addEventListener('submit', (e) => {
    e.preventDefault();
    void (async () => {
      const submitBtn = el<HTMLButtonElement>('btn-share-submit');
      const comment = el<HTMLTextAreaElement>('share-comment').value.trim();
      const postToMastodon = el<HTMLInputElement>('share-mastodon').checked;
      const checkedMode = document.querySelector<HTMLInputElement>(
        'input[name="share-mastodon-mode"]:checked',
      );
      const mastodonMode = checkedMode?.value === 'native' ? 'native' : 'boost';

      submitBtn.disabled = true;
      submitBtn.textContent = 'Posting…';
      clearActionFeedback();
      try {
        const res = await invoke<ShareSpinResult>('share_current_spin', {
          comment: comment || null,
          postToMastodon,
          mastodonMode,
        });
        el<HTMLTextAreaElement>('share-comment').value = '';
        setSharePanelOpen(false);
        if (res.mastodonWarning) {
          showActionStatus(`Shared on FediScrobble. Mastodon note: ${res.mastodonWarning}`);
        } else if (res.mastodonUrl) {
          showActionStatus('Shared on FediScrobble and Mastodon.');
        } else {
          showActionStatus('Shared spin to FediScrobble.');
        }
      } catch (err) {
        showActionError(String(err));
      } finally {
        submitBtn.disabled = false;
        submitBtn.textContent = 'Post spin';
      }
    })();
  });

  el<HTMLButtonElement>('btn-skip').addEventListener('click', () => {
    clearActionFeedback();
    void invoke<AppStateSnapshot>('skip_current')
      .then(render)
      .catch((err) => showActionError(String(err)));
  });

  el<HTMLButtonElement>('btn-flush').addEventListener('click', () => {
    clearActionFeedback();
    void invoke<AppStateSnapshot>('flush_queue')
      .then(render)
      .catch((err) => showActionError(String(err)));
  });

  el<HTMLButtonElement>('btn-disconnect').addEventListener('click', () => {
    clearActionFeedback();
    showingReauth = false;
    void invoke<AppStateSnapshot>('disconnect')
      .then(render)
      .catch((err) => showActionError(String(err)));
  });
}

void init();
