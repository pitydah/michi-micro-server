/* ================================================================
   Michi Control UI — Truthful Functional Conformance WebUI
   ================================================================ */

function generateUUID() {
  if (typeof crypto !== 'undefined') {
    if (typeof crypto.randomUUID === 'function') {
      return crypto.randomUUID();
    }
    if (typeof crypto.getRandomValues === 'function') {
      return ([1e7] + -1e3 + -4e3 + -8e3 + -1e11).replace(/[018]/g, function (c) {
        return (c ^ (crypto.getRandomValues(new Uint8Array(1))[0] & (15 >> (c / 4)))).toString(16);
      });
    }
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, function (c) {
    var r = (Math.random() * 16) | 0;
    var v = c === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}
window.generateUUID = generateUUID;

// ── API client ──────────────────────────────────────────────────
const MichiAPI = {
  base: '',

  async request(path, opts = {}) {
    const timeout = opts.timeout || 12000;
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeout);
    const method = (opts.method || 'GET').toUpperCase();
    const headers = new Headers(opts.headers || {});
    let body = opts.body;

    if (['POST', 'PUT', 'PATCH'].includes(method) && !(body instanceof FormData)) {
      if (!headers.has('Content-Type')) {
        headers.set('Content-Type', 'application/json');
      }
      if (body === undefined || body === null) {
        body = '{}';
      } else if (typeof body !== 'string') {
        body = JSON.stringify(body);
      }
    }

    try {
      const res = await fetch(this.base + path, {
        ...opts,
        method,
        headers,
        body,
        credentials: 'same-origin',
        signal: controller.signal,
      });
      clearTimeout(timer);

      if (res.status === 401 && !path.startsWith('/api/auth/')) {
        AuthSession.setUnauthenticated();
        teardownProtected();
      }

      if (!res.ok) {
        const errBody = await res.json().catch(() => ({}));
        let rawMsg = errBody?.error?.message || errBody?.message || errBody?.error?.code;
        let msg = rawMsg;
        const errCode = errBody?.error?.code || null;
        if (res.status === 401) {
          if (path === '/api/auth/login' && rawMsg) {
            msg = rawMsg;
          } else {
            msg = 'Sign in to continue.';
          }
        } else if (res.status === 403) {
          if (errCode === 'TLS_REQUIRED' && rawMsg) {
            msg = rawMsg;
          } else {
            msg = 'You do not have permission to perform this action.';
          }
        } else if (!msg) {
          msg = `HTTP ${res.status}`;
        }
        const err = new Error(msg);
        err.status = res.status;
        err.code = errCode;
        err.details = errBody?.error?.details || errBody;
        throw err;
      }
      const ct = res.headers.get('content-type') || '';
      return ct.includes('json') ? res.json() : res;
    } catch (e) {
      clearTimeout(timer);
      if (e.name === 'AbortError') {
        const timeoutErr = new Error('Connection timeout');
        timeoutErr.name = 'TimeoutError';
        throw timeoutErr;
      }
      throw e;
    }
  },

  // Auth
  authCheck() { return this.request('/api/auth/check'); },
  login(username, password) {
    return this.request('/api/auth/login', {
      method: 'POST',
      body: { username, password }
    });
  },
  register(username, password) {
    return this.request('/api/auth/register', {
      method: 'POST',
      body: { username, password }
    });
  },
  logout() { return this.request('/api/auth/logout', { method: 'POST' }); },

  // System & Status
  status() { return this.request('/api/v1/status'); },
  serverInfo() { return this.request('/api/v1/server/info'); },
  capabilities() { return this.request('/api/v1/capabilities'); },
  libraryStats() { return this.request('/api/v1/library/stats'); },
  dashboard() { return this.request('/api/v1/home/dashboard'); },

  // Library & Tracks
  tracks(opts = {}) {
    let url = '/api/v1/tracks';
    const params = [];
    if (opts.limit) params.push('limit=' + opts.limit);
    if (opts.offset) params.push('offset=' + (opts.offset || 0));
    if (params.length) url += '?' + params.join('&');
    return this.request(url);
  },
  track(id) { return this.request('/api/v1/tracks/' + id); },
  rateTrack(id, rating) {
    return this.request('/api/v1/rate/' + id, {
      method: 'POST',
      body: { rating: Number(rating) }
    });
  },
  starTrack(id, starred) {
    return this.request('/api/v1/star/' + id, {
      method: 'POST',
      body: { starred: !!starred }
    });
  },
  starredTracks() { return this.request('/api/v1/starred'); },
  bookmarks(opts = {}) {
    let url = '/api/v1/bookmarks';
    const params = [];
    if (opts.limit) params.push('limit=' + opts.limit);
    if (opts.offset) params.push('offset=' + (opts.offset || 0));
    if (params.length) url += '?' + params.join('&');
    return this.request(url);
  },
  addBookmark(track_id, position_ms, duration_ms, finished, device_id) {
    return this.request('/api/v1/bookmarks', {
      method: 'POST',
      body: { track_id, position_ms, duration_ms: duration_ms || 0, finished: !!finished, device_id }
    });
  },
  deleteBookmark(track_id) { return this.request('/api/v1/bookmarks/' + track_id, { method: 'DELETE' }); },
  duplicates() { return this.request('/api/v1/library/duplicates'); },
  artistInsights(name) { return this.request('/api/v1/artists/' + encodeURIComponent(name) + '/insights'); },
  albumHealth(name) { return this.request('/api/v1/albums/' + encodeURIComponent(name) + '/health'); },
  search(q) { return this.request('/api/v1/search?q=' + encodeURIComponent(q)); },
  searchAdvanced(q) { return this.request('/api/v1/search/advanced?q=' + encodeURIComponent(q)); },
  scan() { return this.request('/api/v1/library/scan', { method: 'POST' }); },
  artworkUrl(id) { return this.base + '/api/v1/artwork/' + id; },
  streamUrl(id) { return this.base + '/api/v1/stream/' + id; },
  downloadUrl(id) { return this.base + '/api/v1/download/' + id; },
  downloadTrack(id) { return this.request('/api/v1/download/' + id); },

  // Playlists
  playlists() { return this.request('/api/v1/playlists'); },
  playlist(id) { return this.request('/api/v1/playlists/' + id); },
  playlistTracks(id) { return this.request('/api/v1/playlists/' + id + '/tracks'); },
  createPlaylist(name, description) {
    return this.request('/api/v1/playlists', {
      method: 'POST',
      body: { name, description }
    });
  },
  updatePlaylist(id, name, description) {
    return this.request('/api/v1/playlists/' + id, {
      method: 'PUT',
      body: { name, description }
    });
  },
  deletePlaylist(id) { return this.request('/api/v1/playlists/' + id, { method: 'DELETE' }); },
  addPlaylistTrack(playlist_id, track_id) {
    return this.request('/api/v1/playlists/' + playlist_id + '/tracks/' + track_id, { method: 'POST' });
  },
  removePlaylistTrack(playlist_id, track_id) {
    return this.request('/api/v1/playlists/' + playlist_id + '/tracks/' + track_id, { method: 'DELETE' });
  },
  reorderPlaylist(id, track_ids) {
    return this.request('/api/v1/playlists/' + id + '/reorder', {
      method: 'PUT',
      body: { track_ids }
    });
  },
  smartPlaylist(name, rule, params) {
    return this.request('/api/v1/playlists/smart', {
      method: 'POST',
      body: { name, rule, params }
    });
  },

  // Playback & Queue
  playbackState() { return this.request('/api/v1/playback/state'); },
  playbackOutput() { return this.request('/api/v1/playback/output'); },
  setPlaybackOutput(body) { return this.request('/api/v1/playback/output', { method: 'PUT', body }); },
  getPlaybackOutput() { return this.playbackOutput(); },
  handoff(body) { return this.request('/api/v1/playback/handoff', { method: 'POST', body }); },
  seekPlayback(position_ms) { return this.request('/api/v1/playback/seek', { method: 'POST', body: { position_ms } }); },
  playbackControl(body) {
    return this.request('/api/v1/playback/control', {
      method: 'POST',
      body
    });
  },
  queue() { return this.request('/api/v1/queue'); },
  addQueueItems(track_ids, name) {
    return this.request('/api/v1/queue/items', {
      method: 'POST',
      body: { track_ids, name }
    });
  },
  jumpQueue(index, queue_id) {
    return this.request('/api/v1/queue/jump', {
      method: 'POST',
      body: { index, queue_id }
    });
  },
  reorderQueue(item_ids, queue_id) {
    return this.request('/api/v1/queue/reorder', {
      method: 'PUT',
      body: { item_ids, queue_id }
    });
  },
  deleteQueue(queue_id) { return this.request('/api/v1/queue/' + queue_id, { method: 'DELETE' }); },
  transferQueue(track_ids, current_index, position_ms, source) {
    return this.request('/api/v1/queue/transfer', {
      method: 'POST',
      body: { track_ids, current_index, position_ms, source: source || 'webui' }
    });
  },
  saveQueue(name, track_ids) {
    return this.request('/api/v1/queue/save', {
      method: 'POST',
      body: { name, track_ids }
    });
  },
  savedQueues() { return this.request('/api/v1/queue/saved'); },

  // History
  history(opts = {}) {
    let url = '/api/v1/history';
    const params = [];
    if (opts.limit) params.push('limit=' + opts.limit);
    if (opts.offset) params.push('offset=' + (opts.offset || 0));
    if (params.length) url += '?' + params.join('&');
    return this.request(url);
  },
  historyStats() { return this.request('/api/v1/history/stats'); },
  exportHistory() { return this.request('/api/v1/history/export', { timeout: 20000 }); },
  clearHistory() { return this.request('/api/v1/history', { method: 'DELETE' }); },
  recordPlay(track_id, duration_ms, client_event_id) {
    const body = { track_id, duration_ms: duration_ms || 0 };
    if (client_event_id) body.client_event_id = client_event_id;
    return this.request('/api/v1/playback/record', {
      method: 'POST',
      body: body
    });
  },
  getScrobbleStatus() { return this.request('/api/v1/integrations/scrobbling'); },
  setListenBrainz(token) {
    return this.request('/api/v1/integrations/listenbrainz', {
      method: 'POST',
      body: { token }
    });
  },
  disconnectListenBrainz() {
    return this.request('/api/v1/integrations/listenbrainz', {
      method: 'DELETE'
    });
  },
  testListenBrainz() {
    return this.request('/api/v1/integrations/listenbrainz/test', {
      method: 'POST'
    });
  },
  setLastFm(token) {
    return this.request('/api/v1/integrations/lastfm', {
      method: 'POST',
      body: { token }
    });
  },
  disconnectLastFm() {
    return this.request('/api/v1/integrations/lastfm', {
      method: 'DELETE'
    });
  },
  testLastFm() {
    return this.request('/api/v1/integrations/lastfm/test', {
      method: 'POST'
    });
  },

  // Ecosystem & Link
  linkDevices() { return this.request('/api/v1/link/devices'); },
  linkSelfTest() { return this.request('/api/v1/link/self-test', { timeout: 30000 }); },
  revokeLinkDevice(device_id) {
    return this.request('/api/v1/devices/revoke', {
      method: 'POST',
      body: { device_id }
    });
  },
  qrPair(server_url) {
    return this.request('/api/v1/pair/qr', {
      method: 'POST',
      body: { server_url }
    });
  },
  qrStatus(code) { return this.request('/api/v1/pair/qr/' + code + '/status'); },
  receivers() { return this.request('/api/v1/receivers'); },
  getReceivers() { return this.receivers(); },
  discoverDevices() { return this.request('/api/v1/devices/discover', { method: 'POST', timeout: 10000 }); },
  startReceiverPair(body) { return this.request('/api/v1/receivers/pair/start', { method: 'POST', body }); },
  confirmReceiverPair(body) { return this.request('/api/v1/receivers/pair/confirm', { method: 'POST', body }); },
  authReceiver(id) { return this.request('/api/v1/receivers/' + encodeURIComponent(id) + '/auth', { method: 'POST' }); },
  homeInfo() { return this.request('/api/v1/home/info'); },
  homeRoster() { return this.request('/api/v1/home/roster'); },
  homeRevocations() { return this.request('/api/v1/home/revocations'); },
  homeRevoke(device_michi_id, reason) {
    return this.request('/api/v1/home/revoke', {
      method: 'POST',
      body: { device_michi_id, reason }
    });
  },
  aircatStatus() { return this.request('/api/v1/aircat/status', { cache: 'no-store' }); },
  aircatEnrollmentQr() { return this.request('/api/v1/aircat/enrollment-qr', { cache: 'no-store' }); },
  aircatEnrollmentQrSvg(payload) {
    return this.request('/api/v1/aircat/enrollment-qr/svg', {
      method: 'POST',
      body: payload,
      cache: 'no-store'
    }).then(function (res) {
      if (res && typeof res.text === 'function') {
        return res.text();
      }
      throw new Error('Unexpected SVG QR response');
    });
  },
  pairingSessions() { return this.request('/api/v1/pair/sessions', { cache: 'no-store' }); },
  cancelPairingSession(sessionId) {
    return this.request('/api/v1/pair/sessions/' + encodeURIComponent(sessionId) + '/cancel', {
      method: 'POST',
      body: {},
      cache: 'no-store'
    });
  },
  homePendingEnrollments() { return this.request('/api/v1/home/enrollment/pending', { cache: 'no-store' }); },
  approveHomeEnrollment(requestId) {
    return this.request('/api/v1/home/enrollment/' + encodeURIComponent(requestId) + '/approve', {
      method: 'POST',
      body: {}
    });
  },
  rejectHomeEnrollment(requestId) {
    return this.request('/api/v1/home/enrollment/' + encodeURIComponent(requestId) + '/reject', {
      method: 'POST',
      body: {}
    });
  },
  homeOutbox() { return this.request('/api/v1/home/outbox'); },
  homeRetryOutbox(revocation_id) {
    return this.request('/api/v1/home/outbox/retry', {
      method: 'POST',
      body: { revocation_id }
    });
  },

  // Rooms & Chains
  roomGroups() { return this.request('/api/v1/rooms/groups'); },
  getRoomGroups() { return this.roomGroups(); },
  createRoomGroup(body) { return this.request('/api/v1/rooms/groups', { method: 'POST', body }); },
  activateRoomGroup(id) { return this.request('/api/v1/rooms/groups/' + id + '/activate', { method: 'POST' }); },
  deactivateRoomGroup(id) { return this.request('/api/v1/rooms/groups/' + id + '/deactivate', { method: 'POST' }); },
  deleteRoomGroup(id) { return this.request('/api/v1/rooms/groups/' + id, { method: 'DELETE' }); },
  playRoom(id, track_id) { return this.request('/api/v1/rooms/' + id + '/play', { method: 'POST', body: { track_id } }); },
  chains() { return this.request('/api/v1/chains'); },
  getChains() { return this.chains(); },
  chain(id) { return this.request('/api/v1/chains/' + id); },
  createChain(name) { return this.request('/api/v1/chains', { method: 'POST', body: { name } }); },
  addChainLink(chainId, body) { return this.request('/api/v1/chains/' + chainId + '/links', { method: 'POST', body }); },
  removeChainLink(chainId, linkId) { return this.request('/api/v1/chains/' + chainId + '/links/' + linkId, { method: 'DELETE' }); },
  reorderChainLinks(chainId, link_ids) { return this.request('/api/v1/chains/' + chainId + '/links/reorder', { method: 'POST', body: { link_ids } }); },
  updateChainLink(chainId, linkId, body) { return this.request('/api/v1/chains/' + chainId + '/links/' + linkId, { method: 'PUT', body }); },
  playChain(chainId) { return this.request('/api/v1/chains/' + chainId + '/play', { method: 'POST' }); },
  stopChain(chainId) { return this.request('/api/v1/chains/' + chainId + '/stop', { method: 'POST' }); },
  setChainVolume(chainId, volume) { return this.request('/api/v1/chains/' + chainId + '/volume', { method: 'POST', body: { volume } }); },

  // Sources (Broadcast & Radio)
  sources() { return this.request('/api/v1/sources'); },
  addSource(url) { return this.request('/api/v1/sources', { method: 'POST', body: { url }, timeout: 15000 }); },
  deleteSource(id) { return this.request('/api/v1/sources/' + id, { method: 'DELETE' }); },
  sourceEpisodes(id) { return this.request('/api/v1/sources/' + id + '/episodes'); },
  updateEpisode(id, position_ms, played) {
    return this.request('/api/v1/sources/episodes/' + id, {
      method: 'PUT',
      body: { position_ms: position_ms || 0, played: !!played }
    });
  },

  // Sync API
  syncUploadInit(body) {
    return this.request('/api/v1/sync/upload/init', {
      method: 'POST',
      body
    });
  },
  syncUploadChunk(id, body) {
    return this.request('/api/v1/sync/upload/' + id + '/chunk', {
      method: 'POST',
      body
    });
  },
  syncUploadStatus(id) { return this.request('/api/v1/sync/upload/' + id + '/status'); },
  syncPlaylist(name, track_ids) {
    return this.request('/api/v1/playlists', {
      method: 'POST',
      body: { name, description: 'Synced playlist', track_ids }
    });
  },

  // Settings & Webhooks
  settings() { return this.request('/api/v1/settings'); },
  updateSettings(body) { return this.request('/api/v1/settings', { method: 'PUT', body }); },
  updateStatus(channel) {
    var url = '/api/v1/update/status';
    if (channel) url += '?channel=' + encodeURIComponent(channel);
    return this.request(url);
  },
  updateCheck(body) {
    return this.request('/api/v1/update/check', { method: 'POST', body: body || {} });
  },
  setWebhook(url) { return this.request('/api/v1/webhook', { method: 'POST', body: { url } }); },
  testWebhook() { return this.request('/api/v1/webhook/test', { method: 'POST', timeout: 10000 }); },
  deleteWebhook() { return this.request('/api/v1/webhook', { method: 'DELETE' }); },

  // Backup & Storage
  backupSnapshot() { return this.request('/api/v1/backup/snapshot', { method: 'POST' }); },
  backupVerify() { return this.request('/api/v1/backup/verify', { timeout: 30000 }); },
  downloadBackup() { return this.request('/api/v1/backup/download', { timeout: 30000 }); },
  restoreBackup(body) { return this.request('/api/v1/backup/restore', { method: 'POST', body, timeout: 60000 }); },

  // Diagnostics & Health
  health() { return this.request('/health'); },
  serverCapabilities() { return this.request('/api/v1/server/capabilities'); },
  diagnostics() { return this.request('/api/v1/diagnostics'); },
  selfTest() { return this.request('/api/v1/health/self-test', { timeout: 30000 }); },
  mountHealth() { return this.request('/api/v1/health/mounts'); },
  storageHealth() { return this.request('/api/v1/health/storage'); },
  configValidate() { return this.request('/api/v1/config/validate'); },
  jobs() { return this.request('/api/v1/jobs'); },
  job(id) { return this.request('/api/v1/jobs/' + id); },
  cancelJob(id) { return this.request('/api/v1/jobs/' + id + '/cancel', { method: 'POST' }); },
  modules() { return this.request('/api/v1/modules'); },
  toggleModule(name, enabled) { return this.request('/api/v1/modules/' + name, { method: 'POST', body: { name, enabled: !!enabled } }); },
  auditLog() { return this.request('/api/v1/audit/log'); },
  changeJournal() { return this.request('/api/v1/changes'); },

  // Import Workflow
  importPreflight(tracks) { return this.request('/api/v1/import/preflight', { method: 'POST', body: { tracks } }); },
  createImportSession(total_tracks, total_playlists) {
    return this.request('/api/v1/import/session', {
      method: 'POST',
      body: { total_tracks: total_tracks || 0, total_playlists: total_playlists || 0 }
    });
  },
  importSessionStatus(sessionId) { return this.request('/api/v1/import/session/' + sessionId + '/status'); },
  importUpload(sessionId, filename, dataBase64, hash) {
    return this.request('/api/v1/import/session/' + sessionId + '/upload', {
      method: 'POST',
      body: {
        filename,
        data: dataBase64,
        hash
      },
      timeout: 60000
    });
  },
  commitImportSession(sessionId) { return this.request('/api/v1/import/commit/' + sessionId, { method: 'POST' }); },
  rollbackImportSession(sessionId) { return this.request('/api/v1/import/rollback/' + sessionId, { method: 'POST' }); },
};

// ── Connection Status State Machine ──────────────────────────────
const ConnectionStatus = {
  state: 'checking', // 'checking' | 'online' | 'degraded' | 'offline'

  update(statusData) {
    if (!statusData) {
      this.state = 'offline';
    } else if (statusData.status === 'ok') {
      if (statusData.database === 'connected') {
        this.state = 'online';
      } else {
        this.state = 'degraded';
      }
    } else {
      this.state = 'degraded';
    }
    this.render();
  },

  setOffline() {
    this.state = 'offline';
    this.render();
  },

  render() {
    const dot = $('#server-status-dot');
    const lbl = $('#server-status-label');
    const pill = $('#status-pill');
    const pillText = $('#status-pill-text');

    const labels = {
      checking: 'Checking...',
      online: 'Online',
      degraded: 'Degraded',
      offline: 'Offline',
    };

    const cssClass = {
      checking: 'checking',
      online: 'online',
      degraded: 'degraded',
      offline: 'offline',
    }[this.state] || 'offline';

    const text = labels[this.state] || 'Offline';

    if (dot) dot.className = 'server-status-dot ' + cssClass;
    if (lbl) lbl.textContent = text;
    if (pill) pill.className = 'status-pill ' + cssClass;
    if (pillText) pillText.textContent = text;
  }
};

// ── Auth Session State Machine ──────────────────────────────────
const AuthSession = {
  state: 'checking', // 'checking' | 'anonymous' | 'authenticated' | 'disabled'
  user: null,
  registrationAllowed: false,

  async check() {
    try {
      const resp = await MichiAPI.authCheck();
      this.registrationAllowed = !!resp.registration_allowed;
      if (resp.enabled === false) {
        this.state = 'disabled';
        this.user = null;
      } else if (resp.authenticated === true) {
        this.state = 'authenticated';
        this.user = {
          id: resp.id,
          username: resp.username || 'User',
          is_admin: !!resp.is_admin
        };
      } else {
        this.state = 'anonymous';
        this.user = null;
      }
    } catch (e) {
      this.state = 'anonymous';
      this.user = null;
    }
    this.render();
    return this.state;
  },

  setUnauthenticated() {
    this.state = 'anonymous';
    this.user = null;
    this.render();
  },

  render() {
    const btn = $('#auth-user-btn');
    const label = $('#auth-btn-label');
    const formContainer = $('#auth-form-container');
    const sessionContainer = $('#auth-session-container');
    const currentUserEl = $('#auth-current-username');
    const regTab = $('#auth-tab-register');

    if (regTab) {
      regTab.style.display = this.registrationAllowed ? 'inline-block' : 'none';
    }

    if (this.state === 'authenticated') {
      if (label) label.textContent = this.user?.username || 'Account';
      if (formContainer) formContainer.style.display = 'none';
      if (sessionContainer) sessionContainer.style.display = 'block';
      if (currentUserEl) currentUserEl.textContent = this.user?.username || 'User';
    } else if (this.state === 'disabled') {
      if (label) label.textContent = 'Auth Disabled';
      if (formContainer) formContainer.style.display = 'none';
      if (sessionContainer) sessionContainer.style.display = 'block';
      if (currentUserEl) currentUserEl.textContent = 'Auth Disabled (Public View - Protected API Blocked)';
    } else {
      if (label) label.textContent = 'Sign In';
      if (formContainer) formContainer.style.display = 'block';
      if (sessionContainer) sessionContainer.style.display = 'none';
    }
  }
};

// ── i18n ────────────────────────────────────────────────────────
var _i18n = {};
var _currentLang = localStorage.getItem('michi_lang') || navigator.language.split('-')[0] || 'en';

function t(key, vars) {
  var val = _i18n[key];
  if (val === undefined || val === null) return key;
  if (vars) {
    for (var k in vars) {
      val = val.replace('{' + k + '}', vars[k]);
    }
  }
  return val;
}

async function loadI18n(lang) {
  _currentLang = lang || _currentLang;
  localStorage.setItem('michi_lang', _currentLang);
  document.documentElement.lang = _currentLang;
  try {
    var resp = await fetch('/static/i18n/' + _currentLang);
    if (resp.ok) {
      _i18n = await resp.json();
    } else {
      var fallback = await fetch('/static/i18n/en.json');
      _i18n = await fallback.json();
    }
  } catch (e) {
    _i18n = {};
  }
  applyI18n();
}

function applyI18n() {
  document.querySelectorAll('[data-i18n]').forEach(function (el) {
    var key = el.getAttribute('data-i18n');
    var text = t(key);
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
      el.placeholder = text;
    } else {
      el.textContent = text;
    }
  });
  var searchInput = $('#search-input');
  if (searchInput) searchInput.placeholder = t('search_placeholder');
}

function setLanguage(lang) {
  localStorage.setItem('michi_lang_manual', 'true');
  loadI18n(lang).then(function () {
    var sel = $('#lang-select');
    if (sel) sel.value = lang;
    showToast(t('toast.language_set', {lang: lang.toUpperCase()}));
    if (AuthSession.state === 'authenticated') {
      saveSetting('language', lang);
    }
  });
}

// ── State ───────────────────────────────────────────────────────
const State = {
  status: null,
  serverInfo: null,
  stats: null,
  dashboard: null,
  tracks: [],
  allTracks: [],
  currentTrack: null,
  queue: [],
  polling: null,
  audio: null,
  eventWs: null,
};
window.State = State;

// ── Helpers ─────────────────────────────────────────────────────
function $(sel, ctx) { return (ctx || document).querySelector(sel); }
function $$(sel, ctx) { return (ctx || document).querySelectorAll(sel); }

function esc(s) {
  if (s === null || s === undefined) return '';
  const d = document.createElement('div');
  d.textContent = String(s);
  return d.innerHTML;
}

function fmtDur(ms) {
  if (!ms && ms !== 0) return '--:--';
  const t = Math.floor(ms / 1000);
  const m = Math.floor(t / 60);
  const sec = t % 60;
  return m + ':' + String(sec).padStart(2, '0');
}

function fmtBytes(bytes) {
  if (bytes === null || bytes === undefined) return '--';
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
}

function fmtDate(iso) {
  if (!iso) return '';
  const d = new Date(iso);
  return d.toLocaleDateString() + ' ' + d.toLocaleTimeString();
}

function renderLoading(container, lines) {
  if (!container) return;
  container.innerHTML = Array.from({ length: lines || 3 }, () =>
    '<div class="skeleton" style="height:32px;margin-bottom:6px">&nbsp;</div>'
  ).join('');
}

function renderEmpty(container, icon, title, msg) {
  if (!container) return;
  container.innerHTML =
    '<div class="empty-state mascot">' +
    '<div class="icon">' + (icon || '📭') + '</div>' +
    '<p><strong>' + esc(title || 'Nothing here') + '</strong></p>' +
    '<p style="font-size:.78rem;margin-top:4px">' + esc(msg || '') + '</p>' +
    '</div>';
}

function renderError(container, message, retryFn) {
  if (!container) return;
  container.innerHTML =
    '<div class="empty-state">' +
    '<div class="icon">⚠️</div>' +
    '<p style="color:var(--error)">' + esc(message || 'An error occurred') + '</p>' +
    (retryFn ? '<button class="btn btn-sm btn-ghost" style="margin-top:8px" onclick="(' + retryFn + ')()">Retry</button>' : '') +
    '</div>';
}

function renderTruthfulBadge(val, trueLabel, falseLabel, unknownLabel) {
  if (val === true) {
    return '<span class="badge stable">' + esc(trueLabel || 'Enabled') + '</span>';
  }
  if (val === false) {
    return '<span class="badge disabled">' + esc(falseLabel || 'Disabled') + '</span>';
  }
  return '<span class="badge disabled">' + esc(unknownLabel || 'Unavailable') + '</span>';
}
window.renderTruthfulBadge = renderTruthfulBadge;

function renderTruthfulNumber(val, suffix, fallback) {
  if (typeof val === 'number' && !isNaN(val)) {
    return val + (suffix ? ' ' + suffix : '');
  }
  return fallback || 'Unavailable';
}
window.renderTruthfulNumber = renderTruthfulNumber;

function renderTruthfulText(val, fallback) {
  if (val !== null && val !== undefined && String(val).trim() !== '') {
    return esc(String(val));
  }
  return esc(fallback || '--');
}
window.renderTruthfulText = renderTruthfulText;

function setTruthfulBooleanSelect(el, val) {
  if (!el) return;
  var unavailOpt = el.querySelector('option[value=""]');
  if (!unavailOpt) {
    unavailOpt = document.createElement('option');
    unavailOpt.value = '';
    unavailOpt.textContent = 'Unavailable';
    el.insertBefore(unavailOpt, el.firstChild);
  }
  if (typeof val === 'boolean') {
    el.value = val ? 'true' : 'false';
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    el.title = 'Unavailable';
  }
}
window.setTruthfulBooleanSelect = setTruthfulBooleanSelect;

function setTruthfulSelect(el, val) {
  if (!el) return;
  var unavailOpt = el.querySelector('option[value=""]');
  if (!unavailOpt) {
    unavailOpt = document.createElement('option');
    unavailOpt.value = '';
    unavailOpt.textContent = 'Unavailable';
    el.insertBefore(unavailOpt, el.firstChild);
  }
  if (val !== null && val !== undefined && val !== '') {
    el.value = String(val);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    el.title = 'Unavailable';
  }
}
window.setTruthfulSelect = setTruthfulSelect;

function setTruthfulNumberInput(el, val) {
  if (!el) return;
  if (typeof val === 'number' && !isNaN(val)) {
    el.value = val;
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    el.placeholder = 'Unavailable';
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    el.title = 'Unavailable';
  }
}
window.setTruthfulNumberInput = setTruthfulNumberInput;

function setTruthfulTextInput(el, val) {
  if (!el) return;
  if (val !== null && val !== undefined && String(val).trim() !== '') {
    el.value = String(val);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    el.placeholder = 'Unavailable';
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    el.title = 'Unavailable';
  }
}
window.setTruthfulTextInput = setTruthfulTextInput;

function showToast(msg, isErr) {
  const el = $('#toast');
  if (!el) return;
  el.textContent = msg;
  el.className = 'toast ' + (isErr ? 'toast-error' : 'toast-success');
  el.style.display = 'block';
  setTimeout(() => {
    el.classList.add('toast-hiding');
    setTimeout(() => { el.style.display = 'none'; el.classList.remove('toast-hiding'); }, 200);
  }, 3000);
}

// ── Modals ───────────────────────────────────────────────────────
var _modalCallback = null;
var _modalPreviousFocus = null;

function showModal(title, message, confirmText, callback) {
  var overlay = $('#modal-overlay');
  var titleEl = $('#modal-title');
  var msgEl = $('#modal-message');
  var btn = $('#modal-confirm-btn');
  if (!overlay) return;
  titleEl.textContent = title;
  msgEl.textContent = message;
  btn.textContent = confirmText || t('common.confirm');
  _modalCallback = callback;
  _modalPreviousFocus = document.activeElement;
  btn.onclick = function () {
    var fn = _modalCallback;
    closeModal();
    if (typeof fn === 'function') fn();
  };
  overlay.classList.remove('hidden');
  requestAnimationFrame(function () { btn.focus(); });
}

function closeModal() {
  var overlay = $('#modal-overlay');
  if (overlay) overlay.classList.add('hidden');
  _modalCallback = null;
  if (_modalPreviousFocus && typeof _modalPreviousFocus.focus === 'function') {
    _modalPreviousFocus.focus();
  }
  _modalPreviousFocus = null;
}

function canPerformProtectedAction() {
  if (AuthSession.state === 'authenticated') {
    return true;
  }
  if (AuthSession.state === 'disabled') {
    showToast(t('auth.disabled_notice') || 'Administrative actions are unavailable because authentication is disabled for this deployment.', true);
    return false;
  }
  showToast(t('auth.signin_required') || 'Sign in required to perform this action.', true);
  openAuthModal();
  return false;
}
window.canPerformProtectedAction = canPerformProtectedAction;

function withAuthenticatedAction(fn, actionName) {
  return async function(...args) {
    if (!canPerformProtectedAction()) {
      return;
    }
    return await fn.apply(this, args);
  };
}
window.withAuthenticatedAction = withAuthenticatedAction;

function openAuthModal() {
  var overlay = $('#auth-overlay');
  if (overlay) overlay.classList.remove('hidden');
  AuthSession.render();
}

function closeAuthModal() {
  var overlay = $('#auth-overlay');
  if (overlay) overlay.classList.add('hidden');
  var errEl = $('#auth-error-msg');
  if (errEl) errEl.style.display = 'none';
}

var _authMode = 'login';
function switchAuthTab(mode) {
  _authMode = mode;
  var logTab = $('#auth-tab-login');
  var regTab = $('#auth-tab-register');
  var submitBtn = $('#auth-submit-btn');
  if (logTab) logTab.classList.toggle('active', mode === 'login');
  if (regTab) regTab.classList.toggle('active', mode === 'register');
  if (submitBtn) submitBtn.textContent = mode === 'login' ? 'Sign In' : 'Register';
}

async function submitAuth() {
  var username = $('#auth-username')?.value.trim();
  var password = $('#auth-password')?.value;
  var errEl = $('#auth-error-msg');
  if (errEl) errEl.style.display = 'none';

  if (!username || !password) {
    if (errEl) { errEl.textContent = 'Username and password required'; errEl.style.display = 'block'; }
    return;
  }

  try {
    if (_authMode === 'login') {
      await MichiAPI.login(username, password);
      showToast('Signed in successfully');
    } else {
      await MichiAPI.register(username, password);
      showToast('Registered and signed in');
    }
    closeAuthModal();
    _authEpoch += 1;
    if (typeof _liveRefreshCoordinator !== 'undefined' && _liveRefreshCoordinator) {
      _liveRefreshCoordinator.reset();
    }
    await AuthSession.check();
    await bootstrapPublic();
    await bootstrapProtected();
  } catch (err) {
    if (errEl) {
      errEl.textContent = err.message || 'Authentication failed';
      errEl.style.display = 'block';
    }
  }
}

async function handleLogout() {
  try {
    await MichiAPI.logout();
    showToast('Signed out');
    closeAuthModal();
    AuthSession.setUnauthenticated();
    teardownProtected();
    await bootstrapPublic();
  } catch (e) {
    showToast(e.message, true);
  }
}

function openTrackDetailModal(idx) {
  var t = State.tracks[idx];
  if (!t) return;
  var overlay = $('#track-detail-modal');
  var body = $('#td-modal-body');
  if (!overlay || !body) return;

  body.innerHTML =
    '<div style="display:flex;gap:16px;align-items:flex-start;margin-bottom:12px">' +
    (t.artwork_id ? '<img class="michi-artwork" src="/api/v1/artwork/' + t.artwork_id + '" alt="" style="width:80px;height:80px;border-radius:6px;object-fit:cover">' : '<div style="width:80px;height:80px;background:var(--bg-card);border-radius:6px;display:flex;align-items:center;justify-content:center;font-size:2rem">🎵</div>') +
    '<div><h3 style="margin:0 0 4px 0">' + esc(t.title || 'Unknown Title') + '</h3>' +
    '<p style="color:var(--text-2);margin:0">' + esc(t.artist || 'Unknown Artist') + '</p>' +
    '<p style="color:var(--text-3);font-size:.78rem;margin:2px 0 0 0">' + esc(t.album || 'Unknown Album') + '</p>' +
    '</div></div>' +
    '<div class="panel" style="margin-top:12px">' +
    '<div class="panel-row"><span class="panel-label">ID</span><span class="panel-mono">' + esc(t.id) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Format</span><span>' + esc(t.format || 'Unknown') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Duration</span><span>' + fmtDur(t.duration_ms) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Sample Rate</span><span>' + (t.sample_rate ? t.sample_rate + ' Hz' : 'N/D') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Bit Depth</span><span>' + (t.bit_depth ? t.bit_depth + '-bit' : 'N/D') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Channels</span><span>' + (t.channels ? t.channels + ' ch' : 'N/D') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Rating</span><span>' +
      [1, 2, 3, 4, 5].map(function(star) {
        var active = t.rating && t.rating >= star;
        return '<button type="button" class="icon-btn star-btn" style="color:' + (active ? 'var(--gold, #f59e0b)' : 'var(--text-dim)') + ';cursor:pointer;background:none;border:none;padding:0 2px" onclick="rateTrack(\'' + esc(t.id) + '\', ' + star + ')">★</button>';
      }).join('') +
      '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Starred</span><span>' + (t.starred ? '⭐ Starred' : 'No') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">File Size</span><span>' + fmtBytes(t.file_size) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label">Content Hash</span><span class="panel-mono">' + esc(t.content_hash || 'N/D') + '</span></div>' +
    '</div>';

  overlay.classList.remove('hidden');
}

async function rateTrack(id, rating) {
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    await MichiAPI.rateTrack(id, rating);
    showToast('Rating saved: ' + rating + ' ★');
    var tr = await MichiAPI.track(id);
    if (tr && tr.track) {
      showTrackDetailModal(tr.track);
    }
  } catch (e) {
    showToast('Failed to save rating: ' + e.message, true);
  }
}

function closeTrackDetailModal() {
  var overlay = $('#track-detail-modal');
  if (overlay) overlay.classList.add('hidden');
}

document.addEventListener('keydown', function (e) {
  if (e.key === 'Escape') {
    closeModal();
    closeAuthModal();
    closeTrackDetailModal();
    closeReceiverDiagnosticsModal();
  }
});

// ── Theme / Shell ───────────────────────────────────────────────
function resolvedTheme(theme) {
  if (theme === 'system') {
    return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  }
  return theme === 'light' ? 'light' : 'dark';
}

function setTheme(theme, persist) {
  var selected = ['dark', 'light', 'system'].includes(theme) ? theme : 'dark';
  document.documentElement.dataset.theme = resolvedTheme(selected);
  document.documentElement.dataset.themePreference = selected;
  document.querySelector('meta[name="theme-color"]')?.setAttribute(
    'content',
    resolvedTheme(selected) === 'light' ? '#EFF2F4' : '#090B10'
  );
  $$('.theme-options [data-theme-option]').forEach(function (button) {
    button.classList.toggle('active', button.dataset.themeOption === selected);
  });
  localStorage.setItem('michi_theme', selected);
  if (persist) {
    localStorage.setItem('michi_theme_manual', 'true');
    saveSetting('theme', selected);
  }
}

function toggleTheme() {
  var current = document.documentElement.dataset.theme;
  setTheme(current === 'light' ? 'dark' : 'light', true);
}

function toggleNavigation(force) {
  var open = typeof force === 'boolean' ? force : !document.body.classList.contains('nav-open');
  document.body.classList.toggle('nav-open', open);
  var button = $('#mobile-menu-btn');
  if (button) button.setAttribute('aria-expanded', String(open));
}

// ── Navigation & Section Policy ─────────────────────────────────
const SECTION_POLICY = {
  dashboard: 'public',
  status: 'public',
  library: 'protected',
  playlists: 'protected',
  broadcast: 'protected',
  scan: 'protected',
  michilink: 'protected',
  settings: 'protected',
  history: 'protected',
  chains: 'protected',
};

var currentSection = 'dashboard';

function reevaluateCurrentSectionAccess() {
  var section = currentSection || 'dashboard';
  var page = $('#page-' + section);
  if (!page) return;

  var policy = SECTION_POLICY[section] || 'protected';
  var existingAuthGate = page.querySelector('.auth-required-gate');
  var isAuthRequired = policy === 'protected' && AuthSession.state !== 'authenticated';

  if (isAuthRequired) {
    var isDisabled = AuthSession.state === 'disabled';
    var gateHtml = isDisabled
      ? '<div class="empty-state mascot" style="padding:48px 16px;text-align:center">' +
        '<div class="icon" style="font-size:2.5rem;margin-bottom:12px">🔒</div>' +
        '<p><strong style="font-size:1.1rem">' + (t('auth.disabled_title') || 'Administrative access unavailable') + '</strong></p>' +
        '<p style="color:var(--text-3);font-size:.85rem;margin:6px 0 16px 0">' + (t('auth.disabled_explanation') || 'Administrative access is unavailable because authentication is disabled for this deployment.') + '</p>' +
        '</div>'
      : '<div class="empty-state mascot" style="padding:48px 16px;text-align:center">' +
        '<div class="icon" style="font-size:2.5rem;margin-bottom:12px">🔒</div>' +
        '<p><strong style="font-size:1.1rem">' + (t('auth.signin_required_title') || 'Sign in required') + '</strong></p>' +
        '<p style="color:var(--text-3);font-size:.85rem;margin:6px 0 16px 0">' + (t('auth.signin_required_desc') || 'Authentication is enabled on this server. Please sign in to view and manage this section.') + '</p>' +
        '<button class="btn btn-primary" onclick="openAuthModal()">' + (t('auth.signin_action') || 'Sign in to Michi') + '</button>' +
        '</div>';

    if (!existingAuthGate) {
      existingAuthGate = document.createElement('div');
      existingAuthGate.className = 'auth-required-gate';
      page.prepend(existingAuthGate);
    }
    existingAuthGate.innerHTML = gateHtml;
    existingAuthGate.style.display = '';
    Array.from(page.children).forEach(function(child) {
      if (child !== existingAuthGate) {
        child.dataset.authHidden = 'true';
        child.style.display = 'none';
      }
    });
    // Safely move focus away from hidden protected controls to the auth gate button
    var gateBtn = existingAuthGate.querySelector('button');
    if (gateBtn && document.activeElement && page.contains(document.activeElement)) {
      gateBtn.focus();
    }
  } else {
    if (existingAuthGate) existingAuthGate.remove();
    Array.from(page.children).forEach(function(child) {
      if (child.dataset.authHidden === 'true') {
        delete child.dataset.authHidden;
        child.style.display = '';
      }
    });
  }
}

function showSection(section) {
  currentSection = section || 'dashboard';
  $$('.nav-item').forEach(n => {
    n.classList.remove('active');
    n.removeAttribute('aria-current');
  });
  const nav = $('.nav-item[data-section="' + section + '"]');
  if (nav) {
    nav.classList.add('active');
    nav.setAttribute('aria-current', 'page');
    var title = $('#current-section-title');
    var label = nav.querySelector('span');
    if (title && label) title.textContent = label.textContent;
  }
  $$('.section-page').forEach(p => {
    p.classList.add('hidden');
    p.classList.remove('fade-in');
  });
  const page = $('#page-' + section);
  if (page) {
    page.classList.remove('hidden');
    void page.offsetHeight;
    page.classList.add('fade-in');
  }
  toggleNavigation(false);

  // Check and apply access policy for section
  reevaluateCurrentSectionAccess();

  if (section !== 'settings') {
    stopDevicePolling();
  }

  var policy = SECTION_POLICY[section] || 'protected';
  if (policy === 'protected' && AuthSession.state !== 'authenticated') {
    return;
  }

  // Lazy loaders for sections
  if (section === 'playlists') loadPlaylists();
  if (section === 'settings') { loadSettings(); setTimeout(loadRoomGroups, 100); }
  if (section === 'michilink') {
    setTimeout(function () {
      loadEcosystemDevices();
      refreshHomeEnrollmentRequests();
      refreshHomeRoster();
      loadPairingSessions();
    }, 150);
  }
  if (section === 'history') { _historyOffset = 0; loadHistory(); }
  if (section === 'chains') { _currentChainId = null; loadChains(); }
  if (section === 'broadcast') loadSources();
}

// ── Bootstrap Authority ──────────────────────────────────────────
async function bootstrapPublic() {
  await Promise.allSettled([loadStatus(), loadServerInfo()]);
}

async function bootstrapProtected() {
  if (AuthSession.state !== 'authenticated') {
    teardownProtected();
    return;
  }
  await Promise.allSettled([
    loadDashboard(),
    loadTracks(),
    loadCanonicalPlaybackState(),
    loadCanonicalQueue(),
    loadSettings()
  ]);

  if (!State.polling) {
    State.polling = setInterval(function () {
      if (!document.hidden && AuthSession.state === 'authenticated') {
        loadStatus();
        loadDashboard();
      }
    }, 30000);
  }

  if (!ServerPlayback.pollTimer) {
    ServerPlayback.pollTimer = setInterval(function () {
      if (!document.hidden && AuthSession.state === 'authenticated' && ServerPlayback.outputTarget === 'server') {
        loadCanonicalPlaybackState();
      }
    }, 3000);
  }

  setupLiveEvents();
}

function teardownProtected() {
  _authEpoch += 1;
  _pairingSessionsReqSeq += 1;
  _homeEnrollmentsReqSeq += 1;
  if (typeof _liveRefreshCoordinator !== 'undefined' && _liveRefreshCoordinator) {
    _liveRefreshCoordinator.reset();
  }
  if (State.polling) { clearInterval(State.polling); State.polling = null; }
  if (ServerPlayback.pollTimer) { clearInterval(ServerPlayback.pollTimer); ServerPlayback.pollTimer = null; }
  if (State.eventWs) {
    try { State.eventWs.close(); } catch (e) {}
    State.eventWs = null;
  }
  State.dashboard = null;
  State.tracks = [];
  State.allTracks = [];
  State.currentTrack = null;
  State.queue = [];
  renderDashboard();
  renderTracks([], 'tracks-table');
  renderTracks([], 'library-table');
  renderQueue([], 0);
  if (typeof closeHomeEnrollmentQr === 'function') {
    closeHomeEnrollmentQr();
  }
  var pinListEl = $('#pin-sessions-list');
  if (pinListEl) {
    pinListEl.textContent = 'Inicia sesión como administrador en HTTPS para ver solicitudes de PIN.';
  }
  var pendingListEl = $('#home-pending-enrollments-list');
  if (pendingListEl) {
    pendingListEl.textContent = 'Inicia sesión como administrador en HTTPS para gestionar solicitudes Home.';
  }
  reevaluateCurrentSectionAccess();
}

async function init() {
  setTheme(localStorage.getItem('michi_theme') || 'dark', false);
  await loadI18n();
  updateServerUrlDisplay();
  showSection('dashboard');

  await bootstrapPublic();
  const authState = await AuthSession.check();
  if (authState === 'authenticated') {
    await bootstrapProtected();
  } else {
    teardownProtected();
  }

  if ('serviceWorker' in navigator) {
    navigator.serviceWorker.register('/sw.js').catch(function () {});
  }
}

document.addEventListener('DOMContentLoaded', init);

// ── Live Events (WebSocket / SSE) ────────────────────────────────
var _authEpoch = 0;
function createLiveRefreshCoordinator(handlers, options) {
  var opts = options || {};
  var delayMs = typeof opts.delayMs === 'number' ? opts.delayMs : 150;
  var maxWaitMs = typeof opts.maxWaitMs === 'number' ? opts.maxWaitMs : 1000;
  var nowFn = typeof opts.now === 'function' ? opts.now : function () { return Date.now(); };
  var canRun = typeof opts.canRun === 'function' ? opts.canRun : function () { return true; };
  var scheduleTimer = typeof opts.setTimeout === 'function' ? opts.setTimeout : setTimeout;
  var cancelTimer = typeof opts.clearTimeout === 'function' ? opts.clearTimeout : clearTimeout;
  var onError = typeof opts.onError === 'function'
    ? opts.onError
    : function (cat, err) {
        console.warn('live refresh failed [' + cat + ']:', err && err.message ? err.message : err);
      };

  var categories = Object.keys(handlers || {});
  var pending = {};
  var inFlight = {};
  var dirty = {};
  var timerId = null;
  var firstScheduledAt = null;

  function addCategory(cat) {
    if (cat === 'all') {
      categories.forEach(function (c) { pending[c] = true; });
    } else if (Object.prototype.hasOwnProperty.call(handlers, cat)) {
      pending[cat] = true;
    }
  }

  function runCategory(cat) {
    if (!canRun()) {
      dirty[cat] = false;
      return;
    }
    if (inFlight[cat]) {
      dirty[cat] = true;
      return;
    }
    inFlight[cat] = true;
    dirty[cat] = false;
    Promise.resolve()
      .then(function () { return handlers[cat](); })
      .catch(function (err) { onError(cat, err); })
      .finally(function () {
        inFlight[cat] = false;
        if (dirty[cat]) {
          dirty[cat] = false;
          if (canRun()) {
            schedule(cat);
          }
        }
      });
  }

  function flush() {
    timerId = null;
    firstScheduledAt = null;
    if (!canRun()) {
      categories.forEach(function (c) { pending[c] = false; });
      return;
    }
    var toRun = [];
    categories.forEach(function (c) {
      if (pending[c]) {
        pending[c] = false;
        toRun.push(c);
      }
    });
    toRun.forEach(runCategory);
  }

  function schedule(kind) {
    addCategory(kind);
    var now = nowFn();
    if (firstScheduledAt === null) {
      firstScheduledAt = now;
    }
    var nextDelay = delayMs;
    if (maxWaitMs > 0) {
      var remainingMax = maxWaitMs - (now - firstScheduledAt);
      if (remainingMax <= 0) {
        if (timerId !== null) {
          cancelTimer(timerId);
          timerId = null;
        }
        flush();
        return;
      }
      if (remainingMax < nextDelay) {
        nextDelay = remainingMax;
      }
    }
    if (timerId !== null) {
      cancelTimer(timerId);
    }
    timerId = scheduleTimer(flush, nextDelay);
  }

  function reset() {
    if (timerId !== null) {
      cancelTimer(timerId);
      timerId = null;
    }
    firstScheduledAt = null;
    categories.forEach(function (c) {
      pending[c] = false;
      dirty[c] = false;
    });
  }

  return {
    schedule: schedule,
    flushNow: function () {
      if (timerId !== null) {
        cancelTimer(timerId);
        timerId = null;
      }
      flush();
    },
    reset: reset,
    isInFlight: function (cat) { return !!inFlight[cat]; }
  };
}
if (typeof window !== 'undefined') {
  window.__MichiCreateLiveRefreshCoordinator = createLiveRefreshCoordinator;
}

var _liveRefreshCoordinator = createLiveRefreshCoordinator({
  pairing: function () {
    var tasks = [];
    if (typeof loadPairingSessions === 'function') tasks.push(loadPairingSessions());
    if (typeof loadEcosystemDevices === 'function') tasks.push(loadEcosystemDevices());
    return Promise.allSettled(tasks);
  },
  home_enrollment: function () {
    var tasks = [];
    if (typeof refreshHomeEnrollmentRequests === 'function') tasks.push(refreshHomeEnrollmentRequests());
    if (typeof refreshHomeRoster === 'function') tasks.push(refreshHomeRoster());
    if (typeof loadHomeTrustInfo === 'function') tasks.push(loadHomeTrustInfo());
    return Promise.allSettled(tasks);
  }
}, {
  delayMs: 150,
  canRun: function () { return canPerformProtectedAction(); }
});

function scheduleLivePairingRefresh(kind) {
  _liveRefreshCoordinator.schedule(kind);
}

function setupLiveEvents() {
  if (State.eventWs) return;
  try {
    const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const wsUrl = protocol + '//' + window.location.host + '/api/v1/events';
    State.eventWs = new WebSocket(wsUrl);

    State.eventWs.onopen = function () {
      if (State.eventWsEverDisconnected && canPerformProtectedAction()) {
        scheduleLivePairingRefresh('all');
      }
    };

    State.eventWs.onmessage = function (ev) {
      try {
        const data = JSON.parse(ev.data);
        if (data.type === 'playback_state_changed' || data.event === 'playback') {
          loadCanonicalPlaybackState();
        } else if (data.type === 'queue_changed' || data.event === 'queue') {
          loadCanonicalQueue();
        } else if (data.type === 'playlist_updated' || data.event === 'playlist') {
          loadPlaylists();
        } else if (data.type === 'scan_completed' || data.event === 'library') {
          loadDashboard();
          loadTracks();
        } else if (data.type === 'pairing_sessions_updated' || data.event === 'pairing' || data.type === 'device_paired') {
          scheduleLivePairingRefresh('pairing');
        } else if (data.type === 'home_enrollments_updated' || data.event === 'home_enrollment') {
          scheduleLivePairingRefresh('home_enrollment');
        } else if (data.type === 'events_lagged') {
          scheduleLivePairingRefresh('all');
        }
      } catch (e) {
        console.warn('live event parse failed:', e && e.message ? e.message : e);
      }
    };

    State.eventWs.onclose = function () {
      State.eventWs = null;
      State.eventWsEverDisconnected = true;
      if (AuthSession.state !== 'anonymous') {
        setTimeout(setupLiveEvents, 5000);
      }
    };
  } catch (e) {
    console.warn('live event websocket setup failed:', e && e.message ? e.message : e);
  }
}

// ── Status & Connection State Machine ────────────────────────────
async function loadStatus() {
  try {
    State.status = await MichiAPI.status();
    ConnectionStatus.update(State.status);
    renderStatus();
    renderStatusPage();
  } catch (e) {
    ConnectionStatus.setOffline();
    renderOfflineStatus();
  }
}

function renderStatus() {
  const s = State.status;
  if (!s) { renderOfflineStatus(); return; }

  const sid = $('#sidebar-server-id');
  if (sid && s.server_id) sid.textContent = s.server_id.slice(0, 8) + '..';

  const suptime = $('#sidebar-uptime');
  if (suptime) {
    const h = Math.floor((s.uptime_seconds || 0) / 3600);
    const m = Math.floor(((s.uptime_seconds || 0) % 3600) / 60);
    suptime.textContent = (h || m) ? h + 'h ' + m + 'm' : '<1m';
  }

  const db = $('#sidebar-db-status');
  if (db) db.textContent = s.database === 'connected' ? 'OK' : 'ERR';
}

function renderOfflineStatus() {
  const db = $('#sidebar-db-status');
  if (db) db.textContent = 'ERR';
}

function renderStatusPage() {
  const container = $('#status-content');
  if (!container) return;
  const s = State.status;
  if (!s) {
    container.innerHTML = '<div class="empty-state"><p style="color:var(--error)">' + t('error.could_not_load_status') + '</p></div>';
    return;
  }
  container.innerHTML =
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="var(--online)" stroke-width="1.5"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg></div><div class="info"><div class="label">Status</div><div class="value"><span class="badge ' + (s.status === 'ok' ? 'stable' : 'disabled') + '">' + esc(s.status) + '</span></div></div></div>' +
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M22 12h-4l-3 9L9 3l-3 9H2"/></svg></div><div class="info"><div class="label">Service</div><div class="value">' + esc(s.name || 'Michi Micro Server') + '</div></div></div>' +
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/></svg></div><div class="info"><div class="label">Uptime</div><div class="value">' + fmtDur((s.uptime_seconds || 0) * 1000) + '</div></div></div>' +
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8"/><path d="M12 17v4"/></svg></div><div class="info"><div class="label">Version</div><div class="value">' + esc(State.serverInfo?.version || '--') + '</div></div></div>' +
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2" y="2" width="20" height="8" rx="2"/><rect x="2" y="14" width="20" height="8" rx="2"/></svg></div><div class="info"><div class="label">Database</div><div class="value"><span class="badge ' + (s.database === 'connected' ? 'stable' : 'disabled') + '">' + esc(s.database || 'No disponible') + '</span></div></div></div>' +
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg></div><div class="info"><div class="label">Server ID</div><div class="value" style="font-family:var(--font-mono);font-size:.75rem">' + esc(s.server_id || 'No disponible') + '</div></div></div>' +
    '<div class="status-item"><div class="icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg></div><div class="info"><div class="label">Music Paths</div><div class="value">' + esc((s.music_paths || []).join(', ') || 'No disponible') + '</div></div></div>';
}

// ── Server Info & Michi Link ────────────────────────────────────
async function loadServerInfo() {
  try {
    State.serverInfo = await MichiAPI.serverInfo();
    renderServerInfo();
    renderStatusPage();
    if (State.dashboard) {
      renderDashboard();
    }
  } catch (e) { console.warn('server info failed:', e.message); }
}

const FEATURE_LABELS = {
  library:     { label: 'Library',     stable: true },
  search:      { label: 'Search',      stable: true },
  streaming:   { label: 'Streaming',   stable: true },
  download:    { label: 'Download',    stable: true },
  artwork:     { label: 'Artwork',     stable: true },
  playlists:   { label: 'Playlists',   stable: true },
  sync_manifest: { label: 'Sync',      stable: true },
  import:      { label: 'Import',      stable: true },
  playback:    { label: 'Playback',    stable: true },
  queue:       { label: 'Queue',       stable: true },
  receivers:   { label: 'Receivers',   beta: true },
  rooms:       { label: 'Rooms',       future: true },
  events:      { label: 'Events',      beta: true },
  transcoding: { label: 'Transcoding', future: true },
  token_refresh: { label: 'Token Refresh', stable: true },
  aircat_original_v1: { label: 'AirCat Original v1', beta: true },
  home_tls_spki_pinned: { label: 'Home TLS SPKI Pin', beta: true },
};

function hasServerFeature(featureName) {
  var info = State.serverInfo;
  if (!info || !info.features) return null;
  var feats = info.features;
  if (typeof feats === 'object' && !Array.isArray(feats)) {
    if (feats[featureName] === undefined) return null;
    return feats[featureName] === true;
  }
  if (Array.isArray(feats)) {
    return feats.some(function (f) {
      return f === featureName || (f && f.name === featureName && f.enabled !== false);
    });
  }
  return null;
}

function featureBadge(enabled, meta) {
  if (enabled === null || enabled === undefined) {
    return { cls: 'disabled', text: 'UNKNOWN' };
  }
  if (meta?.future && !enabled) return { cls: 'experimental', text: 'EXP' };
  if (meta?.beta && enabled) return { cls: 'beta', text: 'BETA' };
  if (enabled) return { cls: 'stable', text: 'ON' };
  return { cls: 'disabled', text: 'OFF' };
}
window.featureBadge = featureBadge;

function renderServerInfo() {
  const info = State.serverInfo;
  if (!info) return;

  const ver = $('#sidebar-ver');
  if (ver) ver.textContent = info.version || '--';

  const sid = $('#server-info-id');
  if (sid) sid.textContent = info.server_id || '--';

  const grid = $('#features-grid');
  if (!grid) return;
  grid.innerHTML = '';

  Object.keys(FEATURE_LABELS).forEach(key => {
    const meta = FEATURE_LABELS[key];
    const val = info.features && info.features[key];
    const fb = featureBadge(val, meta);
    const dotCls = val === true ? 'on' : (val === false ? 'off' : 'unknown');
    const item = document.createElement('div');
    item.className = 'feature-item';
    item.innerHTML =
      '<span class="feature-dot ' + dotCls + '"></span>' +
      esc(meta.label) +
      ' <span class="badge ' + fb.cls + '" style="margin-left:auto">' + fb.text + '</span>';
    grid.appendChild(item);
  });
}

// ── Dashboard ───────────────────────────────────────────────────
async function loadDashboard() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    State.dashboard = await MichiAPI.dashboard();
    renderDashboard();
  } catch (e) { console.warn('dashboard failed:', e.message); }
}

function renderDashboard() {
  const d = State.dashboard;
  const cd = $('#dashboard-cards');
  if (!cd) return;

  if (!d) {
    cd.innerHTML = '<div class="empty-state"><div class="icon">📊</div><p><strong>' + (AuthSession.state !== 'authenticated' ? 'Sign in to access dashboard' : t('error.could_not_load_dashboard')) + '</strong></p></div>';
    return;
  }

  const lib = d.library || {};
  const health = d.health || {};
  const play = d.playback || {};

  const nowTitle = $('#dashboard-now-title');
  const nowDetail = $('#dashboard-now-detail');
  const nowState = $('#dashboard-now-state');
  if (nowTitle) nowTitle.textContent = play.has_current ? (play.title || 'Playing') : 'No track selected';
  if (nowDetail) nowDetail.textContent = play.has_current ? (play.artist || play.album || '') : 'Choose a track from your library to begin.';
  if (nowState) nowState.textContent = play.has_current ? (play.state || 'Playing') : 'Ready to listen';

  function fmtHours(ms) {
    if (!ms && ms !== 0) return '—';
    const h = Math.floor(ms / 3600000);
    return h + 'h';
  }

  function val(v) { return v !== null && v !== undefined ? v : '—'; }

  cd.innerHTML =
    '<div class="card" style="animation-delay:0ms"><div class="card-icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg></div><div class="card-value">' + val(lib.tracks) + '</div><div class="card-label">Tracks</div></div>' +
    '<div class="card" style="animation-delay:40ms"><div class="card-icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 4h18"/><rect x="3" y="8" width="18" height="12" rx="2"/></svg></div><div class="card-value">' + val(lib.albums) + '</div><div class="card-label">Albums</div></div>' +
    '<div class="card" style="animation-delay:80ms"><div class="card-icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg></div><div class="card-value">' + val(lib.artists) + '</div><div class="card-label">Artists</div></div>' +
    '<div class="card" style="animation-delay:120ms"><div class="card-icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M22 12h-4l-3 9L9 3l-3 9H2"/></svg></div><div class="card-value">' + fmtHours(lib.total_duration_ms) + '</div><div class="card-label">Duration</div></div>' +
    '<div class="card" style="animation-delay:160ms"><div class="card-icon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg></div><div class="card-value">' + val(health.missing_files) + '</div><div class="card-label">Missing files ' + (health.missing_files !== undefined ? (health.missing_files === 0 ? '<span class="badge stable">Healthy</span>' : '<span class="badge error">Needs attention</span>') : '') + '</div></div>';

  var meta = $('#dashboard-meta');
  if (meta) {
    var statusText = {
      online: '● Online',
      degraded: '▲ Degraded',
      checking: '◌ Checking...',
      offline: '● Offline',
    }[ConnectionStatus.state] || '● Offline';
    meta.textContent = 'Server ' + statusText +
      ' · v' + (State.serverInfo?.version || '--') +
      (lib.tracks !== undefined ? ' · ' + lib.tracks + ' tracks' : '');
  }
}

// ── Tracks & Library ────────────────────────────────────────────
async function loadTracks() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    const raw = await MichiAPI.tracks({ limit: 100 });
    State.tracks = raw.tracks || [];
    State.allTracks = State.tracks;
    updateTracksCount();
    renderTracks(State.tracks, 'tracks-table');
    renderTracks(State.tracks, 'library-table');
  } catch (e) { console.warn('tracks failed:', e.message); }
}

function updateTracksCount() {
  const el1 = $('#tracks-count');
  const el2 = $('#library-meta');
  const total = State.dashboard?.library?.tracks ?? State.allTracks.length;
  const text = 'Showing ' + Math.min(State.tracks.length, 100) + ' of ' + total + ' tracks';
  if (el1) el1.textContent = text;
  if (el2) el2.textContent = total + ' tracks · ' + (State.dashboard?.library?.albums || '?') + ' albums · ' + (State.dashboard?.library?.artists || '?') + ' artists';
}

function renderTracks(tracks, tableId) {
  const container = $('#' + (tableId || 'tracks-table'));
  if (!container) return;

  if (!tracks || tracks.length === 0) {
    renderEmpty(container, '🎵', AuthSession.state !== 'authenticated' ? 'Authentication Required' : 'Library empty', AuthSession.state !== 'authenticated' ? 'Please sign in to view library.' : 'Scan or import music files to populate library.');
    return;
  }

  let html = '<table><thead><tr>' +
    '<th>#</th><th>Cover</th><th>Title</th><th>Artist</th><th>Album</th><th>Format</th><th>Rating</th><th>Duration</th><th></th>' +
    '</tr></thead><tbody>';

  tracks.slice(0, 100).forEach((t, i) => {
    const realIdx = State.tracks.indexOf(t);
    const coverHtml = t.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + t.artwork_id + '" alt="" style="width:32px;height:32px;border-radius:4px;object-fit:cover">'
      : '<span style="font-size:1rem">🎵</span>';

    const starIcon = t.starred ? '⭐' : '☆';
    const starsHtml = '<span class="star-rating" style="cursor:pointer" onclick="event.stopPropagation();toggleStar(' + realIdx + ')" title="Toggle Star">' + starIcon + '</span>';

    html += '<tr onclick="openTrackDetailModal(' + realIdx + ')" style="cursor:pointer">' +
      '<td style="color:var(--text-dim)">' + (i + 1) + '</td>' +
      '<td>' + coverHtml + '</td>' +
      '<td class="track-title">' + esc(t.title || 'Unknown') + '</td>' +
      '<td class="track-artist">' + esc(t.artist || '—') + '</td>' +
      '<td class="track-artist">' + esc(t.album || '—') + '</td>' +
      '<td><span class="badge format" data-format="' + esc(t.format || '').toLowerCase() + '">' + esc(t.format || '?') + '</span></td>' +
      '<td>' + starsHtml + '</td>' +
      '<td style="color:var(--text-dim)">' + fmtDur(t.duration_ms) + '</td>' +
      '<td style="white-space:nowrap">' +
      '<button class="btn btn-sm btn-ghost" onclick="event.stopPropagation();playTrack(' + realIdx + ')">Play</button>' +
      '<button class="btn btn-sm btn-ghost" onclick="event.stopPropagation();addToQueue(' + realIdx + ')" style="margin-left:4px" aria-label="Add to queue">+Q</button>' +
      '</td>' +
      '</tr>';
  });

  html += '</tbody></table>';
  container.innerHTML = html;
}

async function toggleStar(idx) {
  if (!canPerformProtectedAction()) {
    return;
  }
  const t = State.tracks[idx];
  if (!t) return;
  const next = !t.starred;
  try {
    await MichiAPI.starTrack(t.id, next);
    t.starred = next;
    renderTracks(State.tracks, 'tracks-table');
    renderTracks(State.tracks, 'library-table');
    showToast(next ? 'Starred' : 'Unstarred');
  } catch (e) {
    showToast(e.message, true);
  }
}

// ── Search ──────────────────────────────────────────────────────
function isAdvancedQuery(q) {
  return /(artist|album|genre|format|year|rating):/.test(q);
}

async function handleSearch() {
  if (!canPerformProtectedAction()) {
    return;
  }
  const q = $('#search-input')?.value.trim();
  if (!q) {
    State.tracks = State.allTracks;
    renderTracks(State.tracks, 'tracks-table');
    renderTracks(State.tracks, 'library-table');
    updateTracksCount();
    return;
  }
  try {
    const raw = isAdvancedQuery(q)
      ? await MichiAPI.searchAdvanced(q)
      : await MichiAPI.search(q);
    State.tracks = raw.tracks || [];
    renderTracks(State.tracks, 'tracks-table');
    renderTracks(State.tracks, 'library-table');
    updateTracksCount();
    $('#tracks-count').textContent = State.tracks.length + ' results';
    showSection('library');
    showToast(t('toast.found_results', {n: State.tracks.length}));
  } catch (e) { showToast(e.message, true); }
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.id === 'search-input') handleSearch();
});

// ── Scan ────────────────────────────────────────────────────────
async function handleScan() {
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    const r = await MichiAPI.scan();
    showToast(t('toast.scanned', {n: r.scanned, s: r.saved}));
    await Promise.all([loadDashboard(), loadTracks()]);
  } catch (e) { showToast(e.message, true); }
}

// ── Canonical Playback & Up Next Queue ───────────────────────────
var ServerPlayback = {
  state: 'paused',
  track_id: null,
  current_track: null,
  position_ms: 0,
  duration_ms: 0,
  volume: 80,
  shuffle: false,
  repeat: 'off',
  playing: false,
  outputTarget: 'browser', // 'browser' | 'server'
  remoteTargetName: null,  // Room or Chain name if selected
  pollTimer: null,
};

function toggleOutputTarget() {
  if (!canPerformProtectedAction()) {
    return;
  }
  showOutputSelectorModal();
}

function updateOutputRoutingBadge() {
  var badge = $('#np-target-badge');
  if (!badge) return;
  if (ServerPlayback.outputTarget === 'browser') {
    badge.textContent = 'Output: This Browser';
    badge.className = 'badge format';
  } else if (ServerPlayback.remoteTargetName) {
    badge.textContent = 'Output: ' + ServerPlayback.remoteTargetName;
    badge.className = 'badge stable';
  } else {
    badge.textContent = 'Server: No output selected';
    badge.className = 'badge beta';
  }
}

async function showOutputSelectorModal() {
  if (!canPerformProtectedAction()) {
    return;
  }
  closeOutputSelectorModal();
  try {
    var [recResp, groupResp, chainResp, curOut] = await Promise.all([
      MichiAPI.getReceivers(),
      MichiAPI.getRoomGroups(),
      MichiAPI.getChains(),
      MichiAPI.getPlaybackOutput(),
    ]);

    var receivers = recResp.receivers || [];
    var groups = groupResp.groups || [];
    var chains = chainResp.chains || [];
    var activeSel = curOut.output;

    var modal = document.createElement('div');
    modal.className = 'modal-backdrop';
    modal.id = 'output-selector-modal';
    modal.style.display = 'flex';
    modal.innerHTML = '<div class="modal-card" style="max-width:440px">' +
      '<div class="modal-header"><h3>Select Playback Output</h3><button class="modal-close" onclick="closeOutputSelectorModal()">&times;</button></div>' +
      '<div class="modal-body" style="display:flex;flex-direction:column;gap:12px;max-height:60vh;overflow-y:auto">' +
        '<div style="font-weight:600;font-size:0.85rem;color:var(--text-2);margin-top:4px">Local Output</div>' +
        '<label style="display:flex;align-items:center;gap:8px;padding:8px;border-radius:6px;cursor:pointer;background:' + (ServerPlayback.outputTarget === 'browser' ? 'var(--bg-card-hover)' : 'transparent') + '">' +
          '<input type="radio" name="output-target" value="browser" ' + (ServerPlayback.outputTarget === 'browser' ? 'checked' : '') + ' onchange="selectLocalBrowserOutput()">' +
          '<div><div style="font-weight:500">This Browser (Web Audio)</div><div style="font-size:0.75rem;color:var(--text-3)">Play audio locally in this browser</div></div>' +
        '</label>' +
        '<div style="font-weight:600;font-size:0.85rem;color:var(--text-2);margin-top:8px">Receivers</div>' +
        (receivers.length === 0 ? '<div style="font-size:0.8rem;color:var(--text-3);padding:4px 8px">No paired receivers found</div>' : receivers.map(function(r) {
          var isSel = ServerPlayback.outputTarget === 'server' && activeSel && activeSel.kind === 'receiver' && activeSel.id === r.id;
          return '<label style="display:flex;align-items:center;gap:8px;padding:8px;border-radius:6px;cursor:pointer;background:' + (isSel ? 'var(--bg-card-hover)' : 'transparent') + '">' +
            '<input type="radio" name="output-target" value="receiver:' + r.id + '" ' + (isSel ? 'checked' : '') + ' onchange="selectServerOutputTarget(\'receiver\', \'' + r.id + '\', \'' + esc(r.name) + '\')">' +
            '<div><div style="font-weight:500">' + esc(r.name) + '</div><div style="font-size:0.75rem;color:var(--text-3)">' + esc(r.device_type || 'Receiver') + ' &bull; ' + (r.online ? 'Online' : 'Offline') + '</div></div>' +
          '</label>';
        }).join('')) +
        '<div style="font-weight:600;font-size:0.85rem;color:var(--text-2);margin-top:8px">Room Groups</div>' +
        (groups.length === 0 ? '<div style="font-size:0.8rem;color:var(--text-3);padding:4px 8px">No room groups defined</div>' : groups.map(function(g) {
          var isSel = ServerPlayback.outputTarget === 'server' && activeSel && activeSel.kind === 'room_group' && activeSel.id === g.id;
          return '<label style="display:flex;align-items:center;gap:8px;padding:8px;border-radius:6px;cursor:pointer;background:' + (isSel ? 'var(--bg-card-hover)' : 'transparent') + '">' +
            '<input type="radio" name="output-target" value="room_group:' + g.id + '" ' + (isSel ? 'checked' : '') + ' onchange="selectServerOutputTarget(\'room_group\', \'' + g.id + '\', \'' + esc(g.name) + '\')">' +
            '<div><div style="font-weight:500">' + esc(g.name) + '</div><div style="font-size:0.75rem;color:var(--text-3)">' + (g.receivers ? g.receivers.length : 0) + ' speakers</div></div>' +
          '</label>';
        }).join('')) +
        '<div style="font-weight:600;font-size:0.85rem;color:var(--text-2);margin-top:8px">Chains</div>' +
        (chains.length === 0 ? '<div style="font-size:0.8rem;color:var(--text-3);padding:4px 8px">No audio chains defined</div>' : chains.map(function(c) {
          var isSel = ServerPlayback.outputTarget === 'server' && activeSel && activeSel.kind === 'chain' && activeSel.id === c.id;
          return '<label style="display:flex;align-items:center;gap:8px;padding:8px;border-radius:6px;cursor:pointer;background:' + (isSel ? 'var(--bg-card-hover)' : 'transparent') + '">' +
            '<input type="radio" name="output-target" value="chain:' + c.id + '" ' + (isSel ? 'checked' : '') + ' onchange="selectServerOutputTarget(\'chain\', \'' + c.id + '\', \'' + esc(c.name) + '\')">' +
            '<div><div style="font-weight:500">' + esc(c.name) + '</div><div style="font-size:0.75rem;color:var(--text-3)">' + (c.receivers ? c.receivers.length : 0) + ' nodes</div></div>' +
          '</label>';
        }).join('')) +
      '</div>' +
      '<div class="modal-footer"><button class="btn btn-secondary" onclick="closeOutputSelectorModal()">Close</button></div>' +
    '</div>';

    document.body.appendChild(modal);
  } catch (e) {
    showToast('Failed to load output targets: ' + e.message, true);
  }
}

function closeOutputSelectorModal() {
  var el = $('#output-selector-modal');
  if (el) el.remove();
}

function selectLocalBrowserOutput() {
  ServerPlayback.outputTarget = 'browser';
  ServerPlayback.remoteTargetName = null;
  updateOutputRoutingBadge();
  closeOutputSelectorModal();
  updatePlaybackControlsUI();
  BrowserPlayback.renderQueue();
  showToast('Output: This Browser');
}

async function selectServerOutputTarget(kind, id, name) {
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    await MichiAPI.setPlaybackOutput({ kind: kind, id: id });
    ServerPlayback.outputTarget = 'server';
    ServerPlayback.remoteTargetName = name;
    updateOutputRoutingBadge();
    closeOutputSelectorModal();
    updatePlaybackControlsUI();
    await loadCanonicalPlaybackState();
    await loadCanonicalQueue();
    showToast('Output: ' + name);
  } catch (e) {
    showToast('Failed to select output: ' + e.message, true);
  }
}

function getAudio() {
  if (!State.audio) {
    State.audio = document.getElementById('audio-player');
    if (!State.audio) {
      State.audio = document.createElement('audio');
      State.audio.id = 'audio-player';
      document.body.appendChild(State.audio);
    }
    State.audio.ontimeupdate = updatePlaybackProgress;
    State.audio.onended = onTrackEnd;
    State.audio.onerror = function () {
      showToast(t('error.playback_error', {msg: State.audio?.error?.message || 'unknown'}), true);
    };
  }
  return State.audio;
}

// ── Browser Playback Authority State & Controller ──────────────
const BrowserPlayback = {
  queue: [],
  currentIndex: -1,
  originalQueue: [], // For un-shuffle restoration
  shuffle: false,
  repeat: 'off', // 'off' | 'all' | 'one'
  currentTrack: null,
  listenAccumulatorMs: 0,
  scrobbledForCurrentTrack: false,
  scrobbleInFlight: false,
  currentEventId: null,

  resetScrobbleState() {
    this.listenAccumulatorMs = 0;
    this.lastPositionMs = 0;
    this.scrobbledForCurrentTrack = false;
    this.scrobbleInFlight = false;
    this.currentEventId = generateUUID();
  },

  onTimeUpdate(currentMs) {
    if (!this.currentTrack) return;
    if (this.lastPositionMs > 0 && currentMs > this.lastPositionMs) {
      const delta = currentMs - this.lastPositionMs;
      if (delta < 5000) {
        this.listenAccumulatorMs += delta;
      }
    }
    this.lastPositionMs = currentMs;

    if (!this.scrobbledForCurrentTrack && !this.scrobbleInFlight && this.currentTrack.duration_ms) {
      const qualifyingThreshold = Math.min(Math.floor(this.currentTrack.duration_ms / 2), 240000);
      if (this.listenAccumulatorMs >= qualifyingThreshold) {
        this.scrobbleInFlight = true;
        const trackId = this.currentTrack.id;
        const duration = Math.floor(this.listenAccumulatorMs);
        const eventId = this.currentEventId;
        const self = this;
        MichiAPI.recordPlay(trackId, duration, eventId).then(function(res) {
          self.scrobbleInFlight = false;
          if (res && res.status !== 'threshold_not_reached') {
            self.scrobbledForCurrentTrack = true;
          }
        }).catch(function(err) {
          self.scrobbleInFlight = false;
          console.warn('Failed to record qualifying play:', err);
        });
      }
    }
  },

  addToQueue(track) {
    this.queue.push(track);
    this.originalQueue.push(track);
    this.renderQueue();
  },

  jumpToIndex(idx) {
    if (idx < 0 || idx >= this.queue.length) return;
    this.currentIndex = idx;
    this.playTrack(this.queue[idx]);
    this.renderQueue();
  },

  playTrack(track) {
    this.currentTrack = track;
    this.resetScrobbleState();
    State.currentTrack = track;
    updateNowPlaying(track);
    updateMiniPlayer(track);

    const audio = getAudio();
    audio.src = MichiAPI.streamUrl(track.id);
    audio.play().catch(function (err) {
      showToast(t('error.could_not_play', {msg: err.message}), true);
    });
    updatePlayButtons();
    this.renderQueue();
  },

  toggleShuffle() {
    this.shuffle = !this.shuffle;
    if (this.shuffle) {
      // Fisher-Yates shuffle preserving currently playing item at head if present
      const curItem = this.currentIndex >= 0 ? this.queue[this.currentIndex] : null;
      const remaining = this.queue.filter((_, i) => i !== this.currentIndex);
      for (let i = remaining.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        const temp = remaining[i];
        remaining[i] = remaining[j];
        remaining[j] = temp;
      }
      this.queue = curItem ? [curItem, ...remaining] : remaining;
      this.currentIndex = curItem ? 0 : -1;
    } else {
      // Restore original queue order
      const curItem = this.currentIndex >= 0 ? this.queue[this.currentIndex] : null;
      this.queue = [...this.originalQueue];
      this.currentIndex = curItem ? this.queue.findIndex(t => t.id === curItem.id) : -1;
    }
    updatePlaybackControlsUI();
    this.renderQueue();
    showToast('Browser Shuffle ' + (this.shuffle ? 'ON' : 'OFF'));
  },

  toggleRepeat() {
    if (this.repeat === 'off') this.repeat = 'all';
    else if (this.repeat === 'all') this.repeat = 'one';
    else this.repeat = 'off';
    updatePlaybackControlsUI();
    showToast('Browser Repeat: ' + this.repeat.toUpperCase());
  },

  onTrackEnded() {
    if (this.currentTrack && !this.scrobbledForCurrentTrack && !this.scrobbleInFlight && this.currentTrack.duration_ms) {
      const qualifyingThreshold = Math.min(Math.floor(this.currentTrack.duration_ms / 2), 240000);
      if (this.listenAccumulatorMs >= qualifyingThreshold) {
        this.scrobbleInFlight = true;
        const trackId = this.currentTrack.id;
        const duration = Math.floor(this.listenAccumulatorMs);
        const eventId = this.currentEventId;
        const self = this;
        MichiAPI.recordPlay(trackId, duration, eventId).then(function(res) {
          self.scrobbleInFlight = false;
          if (res && res.status !== 'threshold_not_reached') {
            self.scrobbledForCurrentTrack = true;
          }
        }).catch(function(err) {
          self.scrobbleInFlight = false;
          console.warn('Failed to record play on track end:', err);
        });
      }
    }

    if (this.repeat === 'one') {
      const audio = getAudio();
      audio.currentTime = 0;
      audio.play().catch(function(err) {
        console.warn('Audio replay failed:', err);
      });
      return;
    }

    if (this.queue.length > 0 && this.currentIndex + 1 < this.queue.length) {
      this.jumpToIndex(this.currentIndex + 1);
    } else if (this.repeat === 'all' && this.queue.length > 0) {
      this.jumpToIndex(0);
    } else {
      showToast(t('toast.track_ended'));
      updatePlayButtons();
    }
  },

  renderQueue() {
    const authorityLabel = $('#queue-authority-label');
    if (authorityLabel) authorityLabel.textContent = 'Browser Queue (' + this.queue.length + ')';
    renderQueue(this.queue, this.currentIndex);
  }
};

window.BrowserPlayback = BrowserPlayback;

async function playTrack(idx) {
  const tracks = State.tracks;
  if (!tracks || idx < 0 || idx >= tracks.length) return;
  const t = tracks[idx];

  if (ServerPlayback.outputTarget === 'browser') {
    if (BrowserPlayback.queue.length === 0 || !BrowserPlayback.queue.some(item => item.id === t.id)) {
      BrowserPlayback.queue = [...tracks];
      BrowserPlayback.originalQueue = [...tracks];
    }
    BrowserPlayback.jumpToIndex(BrowserPlayback.queue.findIndex(item => item.id === t.id));
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  // Canonical server playback
  try {
    await MichiAPI.playbackControl({
      command: 'play',
      track_id: t.id,
      position_ms: 0
    });
    await loadCanonicalPlaybackState();
    await loadCanonicalQueue();
  } catch (err) {
    showToast('Server playback failed: ' + err.message, true);
    if (err.message && err.message.includes('NO_OUTPUT_SELECTED')) {
      showOutputSelectorModal();
    }
  }
}

async function playPause() {
  if (ServerPlayback.outputTarget === 'browser') {
    const audio = getAudio();
    if (audio.paused) {
      if (!audio.src && State.currentTrack) {
        const idx = State.tracks ? State.tracks.indexOf(State.currentTrack) : -1;
        if (idx >= 0) {
          playTrack(idx);
          return;
        }
      }
      audio.play().catch(function (err) {
        console.warn('Browser audio resume failed:', err);
      });
    } else {
      audio.pause();
    }
    updatePlayButtons();
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  // Canonical server toggle
  try {
    await MichiAPI.playbackControl({ command: 'toggle' });
    await loadCanonicalPlaybackState();
  } catch (err) {
    showToast('Server playback control failed: ' + err.message, true);
    if (err.message && err.message.includes('NO_OUTPUT_SELECTED')) {
      showOutputSelectorModal();
    }
  }
}

async function toggleShuffle() {
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.toggleShuffle();
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    var nextVal = !ServerPlayback.shuffle;
    var resp = await MichiAPI.playbackControl({ command: 'shuffle', value: nextVal });
    ServerPlayback.shuffle = !!resp.shuffle;
    updatePlaybackControlsUI();
    showToast('Shuffle ' + (ServerPlayback.shuffle ? 'ON' : 'OFF'));
  } catch (e) {
    showToast('Failed to toggle shuffle: ' + e.message, true);
  }
}

async function toggleRepeat() {
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.toggleRepeat();
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    var nextMode = 'off';
    if (ServerPlayback.repeat === 'off') nextMode = 'all';
    else if (ServerPlayback.repeat === 'all') nextMode = 'one';
    else nextMode = 'off';

    var resp = await MichiAPI.playbackControl({ command: 'repeat', value: nextMode });
    ServerPlayback.repeat = resp.repeat || nextMode;
    updatePlaybackControlsUI();
    showToast('Repeat mode: ' + ServerPlayback.repeat.toUpperCase());
  } catch (e) {
    showToast('Failed to toggle repeat: ' + e.message, true);
  }
}

function updatePlaybackControlsUI() {
  var shuffleBtn = $('#btn-shuffle');
  var repeatBtn = $('#btn-repeat');
  var isBrowser = ServerPlayback.outputTarget === 'browser';

  var isShuffle = isBrowser ? BrowserPlayback.shuffle : ServerPlayback.shuffle;
  var repeatVal = isBrowser ? BrowserPlayback.repeat : ServerPlayback.repeat;

  if (shuffleBtn) {
    shuffleBtn.style.color = isShuffle ? 'var(--primary)' : 'var(--text-3)';
  }
  if (repeatBtn) {
    repeatBtn.style.color = (repeatVal && repeatVal !== 'off') ? 'var(--primary)' : 'var(--text-3)';
  }
  updateOutputRoutingBadge();
}

async function addToQueue(idx) {
  const tracks = State.tracks;
  if (!tracks || idx < 0 || idx >= tracks.length) return;
  const t = tracks[idx];

  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.addToQueue(t);
    showToast('Added to Browser Up Next');
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  try {
    await MichiAPI.addQueueItems([t.id]);
    await loadCanonicalQueue();
    showToast('Added to Up Next');
  } catch (e) {
    showToast('Failed to add to queue: ' + e.message, true);
  }
}

async function loadCanonicalQueue() {
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.renderQueue();
    return;
  }
  if (AuthSession.state !== 'authenticated') return;
  try {
    const raw = await MichiAPI.queue();
    const items = raw.items || [];
    State.queue = items;
    const authorityLabel = $('#queue-authority-label');
    if (authorityLabel) authorityLabel.textContent = 'Server Queue (' + items.length + ')';
    renderQueue(items, raw.current_index || 0);
  } catch (e) {}
}

function renderQueue(items, currentIndex) {
  const container = $('#queue-content');
  if (!container) return;
  if (!items || items.length === 0) {
    container.innerHTML = '<p class="queue-empty" data-i18n="queue_empty">Queue empty</p>';
    return;
  }

  container.innerHTML = items.map((item, idx) => {
    const isCurrent = idx === currentIndex;
    return '<div class="queue-item ' + (isCurrent ? 'active' : '') + '" style="display:flex;align-items:center;justify-content:space-between;padding:6px 0;border-bottom:1px solid var(--border-subtle);font-size:.78rem">' +
      '<div style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">' +
      (isCurrent ? '<strong style="color:var(--primary)">▶ ' : '') +
      esc(item.title || item.track_id) +
      (isCurrent ? '</strong>' : '') +
      '</div>' +
      '<button class="btn btn-sm btn-ghost" onclick="jumpToQueueItem(' + idx + ')" style="padding:2px 6px">Jump</button>' +
      '</div>';
  }).join('');
}

async function jumpToQueueItem(pos) {
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.jumpToIndex(pos);
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    await MichiAPI.jumpQueue(pos);
    await loadCanonicalQueue();
    await loadCanonicalPlaybackState();
  } catch (e) {
    showToast(e.message, true);
  }
}

async function loadCanonicalPlaybackState() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    const st = await MichiAPI.playbackState();
    ServerPlayback.state = st.state;
    ServerPlayback.playing = st.playing;
    ServerPlayback.track_id = st.track_id;
    ServerPlayback.current_track = st.current_track;
    ServerPlayback.position_ms = st.position_ms || 0;
    ServerPlayback.duration_ms = st.duration_ms || 0;
    ServerPlayback.volume = st.volume || 80;
    ServerPlayback.shuffle = !!st.shuffle;
    ServerPlayback.repeat = st.repeat || 'off';

    if (ServerPlayback.outputTarget === 'server' && st.current_track) {
      State.currentTrack = st.current_track;
      updateNowPlaying(st.current_track);
      updateMiniPlayer(st.current_track);
    }
    updatePlaybackControlsUI();
    updatePlayButtons();
    updatePlaybackProgress();
  } catch (e) {}
}

function onTrackEnd() {
  if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
    var epId = State.currentPodcastEpisode.id;
    var audio = getAudio();
    var posMs = audio ? Math.floor(audio.currentTime * 1000) : 0;
    MichiAPI.updateEpisode(epId, posMs, true).catch(function(err) {
      console.warn('Failed to update podcast episode progress on track end:', err);
    });
    State.currentPodcastEpisode = null;
    showToast(t('toast.track_ended'));
    return;
  }

  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.onTrackEnded();
    return;
  }

  showToast(t('toast.track_ended'));
}

var _podcastProgressDebounce = null;
function updatePlaybackProgress() {
  if (ServerPlayback.outputTarget === 'server') {
    if (!ServerPlayback.duration_ms) return;
    const pct = (ServerPlayback.position_ms / ServerPlayback.duration_ms) * 100;
    const fill1 = $('#np-progress-fill');
    const fill2 = $('#mini-progress-fill');
    if (fill1) fill1.style.width = pct + '%';
    if (fill2) fill2.style.width = pct + '%';

    const cur = $('#np-current');
    if (cur) cur.textContent = fmtDur(ServerPlayback.position_ms);
    return;
  }

  const audio = getAudio();
  if (!audio || !audio.duration) return;

  const currentMs = Math.floor(audio.currentTime * 1000);
  BrowserPlayback.onTimeUpdate(currentMs);

  const pct = (audio.currentTime / audio.duration) * 100;
  const fill1 = $('#np-progress-fill');
  const fill2 = $('#mini-progress-fill');
  if (fill1) fill1.style.width = pct + '%';
  if (fill2) fill2.style.width = pct + '%';

  const cur = $('#np-current');
  if (cur) cur.textContent = fmtDur(audio.currentTime * 1000);

  if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
    if (!_podcastProgressDebounce) {
      _podcastProgressDebounce = setTimeout(function() {
        _podcastProgressDebounce = null;
        if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
          MichiAPI.updateEpisode(
            State.currentPodcastEpisode.id,
            Math.floor(audio.currentTime * 1000),
            false
          ).catch(function(err) {
            console.warn('Failed to persist periodic podcast episode progress:', err);
          });
        }
      }, 5000);
    }
  }
}

function updatePlayButtons() {
  const isPlaying = ServerPlayback.outputTarget === 'server'
    ? ServerPlayback.playing
    : !getAudio().paused;

  const playBtns = $$('[data-play-icon]');
  playBtns.forEach(btn => {
    btn.innerHTML = isPlaying
      ? '<svg viewBox="0 0 24 24" fill="currentColor" stroke="none"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>'
      : '<svg viewBox="0 0 24 24" fill="currentColor" stroke="none"><polygon points="5 3 19 12 5 21 5 3"/></svg>';
  });
}

function updateNowPlaying(t) {
  if (!t) return;
  const cover = $('#np-cover');
  if (cover) {
    cover.innerHTML = t.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + t.artwork_id + '" alt="">'
      : '🎵';
  }
  const title = $('#np-title');
  const artist = $('#np-artist');
  if (title) title.textContent = t.title || 'Unknown';
  if (artist) artist.textContent = (t.artist || 'Unknown') + (t.album ? ' — ' + t.album : '');
  const fmt = $('#np-format-badge');
  if (fmt) {
    if (t.format) {
      fmt.style.display = 'inline-block';
      fmt.className = 'badge format';
      fmt.setAttribute('data-format', (t.format || '').toLowerCase());
      fmt.textContent = t.format;
    } else {
      fmt.style.display = 'none';
    }
  }
  const src = $('#np-source-badge');
  if (src) {
    src.style.display = 'inline-block';
    src.className = 'badge stable';
    src.textContent = t.album ? 'Album' : 'Track';
  }
  const dur = $('#np-duration');
  if (dur) dur.textContent = fmtDur(t.duration_ms);
}

function updateMiniPlayer(t) {
  const mp = $('#mini-player');
  if (!mp) return;
  mp.classList.remove('hidden');
  const cover = $('#minibar-cover');
  if (cover) {
    cover.innerHTML = t.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + t.artwork_id + '" alt="">'
      : '🎵';
  }
  const title = $('#minibar-title');
  const artist = $('#minibar-artist');
  if (title) title.textContent = t.title || 'Unknown';
  if (artist) artist.textContent = t.artist || '—';
}

// ── Michi Link & Ecosystem ──────────────────────────────────────
async function testMichiLink() {
  if (!canPerformProtectedAction()) {
    return;
  }
  const btn = $('#page-michilink button[onclick="testMichiLink()"]');
  if (btn) { btn.disabled = true; btn.textContent = 'Testing...'; }
  try {
    const [infoRes, capsRes, selfTestRes] = await Promise.allSettled([
      MichiAPI.serverInfo(),
      MichiAPI.capabilities(),
      MichiAPI.linkSelfTest(),
    ]);

    const resultsEl = $('#michilink-self-test-results');
    const infoOk = infoRes.status === 'fulfilled' && infoRes.value && !infoRes.value.error;
    const capsOk = capsRes.status === 'fulfilled' && capsRes.value && !capsRes.value.error;
    const selfTestVal = selfTestRes.status === 'fulfilled' ? selfTestRes.value : null;
    const selfTestOk = selfTestVal && selfTestVal.status !== 'failed';

    if (resultsEl && selfTestVal && Array.isArray(selfTestVal.checks)) {
      resultsEl.innerHTML = '<div style="font-size:0.8rem;padding:6px 0;display:flex;flex-direction:column;gap:4px">' +
        selfTestVal.checks.map(function(c) {
          const pass = c.status === 'passed';
          const icon = pass ? '✓' : '⚠';
          const color = pass ? 'var(--online)' : 'var(--amber)';
          return '<div style="display:flex;justify-content:space-between;padding:2px 0">' +
            '<span>' + icon + ' ' + esc(c.name) + '</span>' +
            '<span style="color:' + color + '">' + esc(c.status) + (c.info ? ' (' + esc(c.info) + ')' : '') + '</span>' +
            '</div>';
        }).join('') +
        '</div>';
    }

    if (infoOk && capsOk && selfTestOk) {
      showToast('Michi Link verified: CONNECTED / HEALTHY');
      await Promise.allSettled([loadStatus(), loadServerInfo(), loadEcosystemDevices()]);
    } else {
      showToast('Michi Link status degraded', true);
    }
  } catch (err) {
    showToast('Michi Link test failed: ' + (err.message || 'Error'), true);
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = 'Run Michi Link Self-Test'; }
  }
}

// ── Michi Home Administrative Enrollment QR & Pending Approvals (R1.7.3 S3 / S5 / S6) ──
var _homeQrPayload = null;
var _homeQrBlobUrl = null;
var _homeQrTimer = null;
var _homeQrCopyTimer = null;
var _homeQrLastCopyMsg = '';
var _homeQrControlsBound = false;

function bindMichiHomeQrControls() {
  if (_homeQrControlsBound) return;
  _homeQrControlsBound = true;
  var regenBtn = $('#btn-home-qr-regenerate');
  if (regenBtn) {
    regenBtn.addEventListener('click', function () {
      generateHomeEnrollmentQr();
    });
  }
  var closeBtn = $('#btn-home-qr-close');
  if (closeBtn) {
    closeBtn.addEventListener('click', function () {
      closeHomeEnrollmentQr();
    });
  }
  var copyBtn = $('#btn-home-qr-copy');
  if (copyBtn) {
    copyBtn.addEventListener('click', function () {
      copyHomeEnrollmentQrJson();
    });
  }
}

function setHomePairingDiagnostic(kind, text, httpsLinkUrl) {
  var el = $('#home-pairing-diagnostic');
  if (!el) return;
  el.textContent = '';
  if (!text) {
    el.className = 'pairing-banner hidden';
    return;
  }
  el.className = 'pairing-banner pairing-banner--' + (kind || 'warn');
  var span = document.createElement('span');
  span.textContent = text;
  el.appendChild(span);
  if (httpsLinkUrl && /^https:\/\//i.test(httpsLinkUrl)) {
    el.appendChild(document.createTextNode(' '));
    var link = document.createElement('a');
    link.href = httpsLinkUrl;
    link.textContent = 'Abrir WebUI HTTPS (' + httpsLinkUrl + ')';
    link.style.color = 'inherit';
    link.style.textDecoration = 'underline';
    link.style.fontWeight = '600';
    el.appendChild(link);
  }
}

function setHomeEnrollmentFeedback(kind, text) {
  var el = $('#home-enrollment-feedback');
  if (!el) return;
  if (!text) {
    el.textContent = '';
    el.className = 'pairing-banner hidden';
    return;
  }
  el.className = 'pairing-banner pairing-banner--' + (kind || 'ok');
  el.textContent = text;
}

function revokeHomeQrBlobUrl() {
  if (_homeQrBlobUrl) {
    try {
      URL.revokeObjectURL(_homeQrBlobUrl);
    } catch (err) {
      console.warn('revokeObjectURL failed:', err);
    }
    _homeQrBlobUrl = null;
  }
}

function closeHomeEnrollmentQr() {
  _homeQrPayload = null;
  if (_homeQrTimer) {
    clearInterval(_homeQrTimer);
    _homeQrTimer = null;
  }
  revokeHomeQrBlobUrl();
  var container = $('#home-qr-container');
  var img = $('#home-qr-img');
  var regenBtn = $('#btn-home-qr-regenerate');
  var closeBtn = $('#btn-home-qr-close');
  var copyBtn = $('#btn-home-qr-copy');
  var genBtn = $('#btn-home-qr-generate');
  var countdown = $('#home-qr-countdown');
  if (img) img.removeAttribute('src');
  if (container) container.classList.add('hidden');
  if (regenBtn) regenBtn.classList.add('hidden');
  if (closeBtn) closeBtn.classList.add('hidden');
  if (copyBtn) copyBtn.classList.add('hidden');
  if (genBtn) genBtn.classList.remove('hidden');
  if (countdown) countdown.textContent = '--';
}
window.closeHomeEnrollmentQr = closeHomeEnrollmentQr;

function updateHomeQrCountdown() {
  var countdown = $('#home-qr-countdown');
  if (!countdown || !_homeQrPayload) return;
  var remainingSec = Math.max(0, Math.floor((Number(_homeQrPayload.expiresAtMillis || 0) - Date.now()) / 1000));
  if (remainingSec <= 0) {
    if (_homeQrTimer) {
      clearInterval(_homeQrTimer);
      _homeQrTimer = null;
    }
    _homeQrPayload = null;
    revokeHomeQrBlobUrl();
    var img = $('#home-qr-img');
    if (img) img.removeAttribute('src');
    countdown.textContent = 'QR expirado — regenera un nuevo QR Home';
    setHomePairingDiagnostic('warn', 'El QR administrativo Home expiró (vigencia máxima 10 minutos). Pulsa «Regenerar QR Home» para emitir un nuevo nonce.');
    return;
  }
  var m = Math.floor(remainingSec / 60);
  var s = remainingSec % 60;
  countdown.textContent = 'Expira en ' + m + 'm ' + (s < 10 ? '0' : '') + s + 's';
}

async function copyHomeEnrollmentQrJson() {
  var statusEl = $('#home-qr-copy-status');
  if (!_homeQrPayload) {
    if (statusEl) statusEl.textContent = 'No hay QR activo para copiar.';
    return;
  }
  var text = JSON.stringify(_homeQrPayload);
  var copied = false;
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(text);
      copied = true;
    }
  } catch (clipErr) {
    console.warn('Async clipboard failed, trying fallback:', clipErr);
  }
  if (!copied) {
    var prevFocus = document.activeElement;
    var ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.cssText = 'position:fixed;inset-block-start:0;opacity:0';
    document.body.appendChild(ta);
    ta.select();
    try {
      copied = document.execCommand('copy');
    } catch (execErr) {
      console.warn('Fallback copy failed:', execErr);
      copied = false;
    } finally {
      ta.remove();
      if (prevFocus && typeof prevFocus.focus === 'function') {
        prevFocus.focus({ preventScroll: true });
      }
    }
  }
  if (statusEl) {
    clearTimeout(_homeQrCopyTimer);
    var msg = copied ? 'JSON Home copiado' : 'No se pudo copiar';
    if (msg === _homeQrLastCopyMsg) msg += '\u00A0';
    _homeQrLastCopyMsg = msg;
    statusEl.textContent = '';
    requestAnimationFrame(function () {
      statusEl.textContent = msg;
    });
    _homeQrCopyTimer = setTimeout(function () {
      statusEl.textContent = '';
    }, 2500);
  }
}

async function generateHomeEnrollmentQr() {
  bindMichiHomeQrControls();
  if (!canPerformProtectedAction()) {
    setHomePairingDiagnostic('warn', 'Inicia sesión como administrador para generar el QR administrativo Michi Home.');
    return;
  }
  var genBtn = $('#btn-home-qr-generate');
  var regenBtn = $('#btn-home-qr-regenerate');
  if (genBtn) genBtn.disabled = true;
  if (regenBtn) regenBtn.disabled = true;
  setHomeEnrollmentFeedback(null, '');

  try {
    var st = await MichiAPI.aircatStatus();
    if (!st || !st.tls_listener_ready) {
      closeHomeEnrollmentQr();
      setHomePairingDiagnostic('error', 'HTTPS/TLS no está configurado en este servidor. Configura /config/tls/fullchain.pem y /config/tls/server.key (o proxy HTTPS autorizado) antes de generar un QR Michi Home.');
      showToast('HTTPS/TLS requerido para QR Michi Home', true);
      return;
    }

    var payload = await MichiAPI.aircatEnrollmentQr();
    if (!payload || payload.type !== 'michi.aircat.home.enrollment.v1') {
      throw new Error('Payload de QR Home incompatible con michi.aircat.home.enrollment.v1');
    }

    var svgText = await MichiAPI.aircatEnrollmentQrSvg(payload);
    revokeHomeQrBlobUrl();
    var svgBlob = new Blob([svgText], { type: 'image/svg+xml;charset=utf-8' });
    _homeQrBlobUrl = URL.createObjectURL(svgBlob);
    _homeQrPayload = payload;

    var img = $('#home-qr-img');
    var container = $('#home-qr-container');
    var closeBtn = $('#btn-home-qr-close');
    var copyBtn = $('#btn-home-qr-copy');

    if (img) {
      img.src = _homeQrBlobUrl;
      img.alt = 'Código QR administrativo Michi Home para ' + String(payload.pinnedBaseUrl || '');
    }
    var typeEl = $('#home-qr-type');
    var homeIdEl = $('#home-qr-home-id');
    var sourceIdEl = $('#home-qr-source-id');
    var pinnedUrlEl = $('#home-qr-pinned-url');
    var spkiEl = $('#home-qr-spki');
    if (typeEl) typeEl.textContent = payload.type || 'michi.aircat.home.enrollment.v1';
    if (homeIdEl) homeIdEl.textContent = payload.homeId || '--';
    if (sourceIdEl) sourceIdEl.textContent = payload.sourceMichiId || '--';
    if (pinnedUrlEl) pinnedUrlEl.textContent = payload.pinnedBaseUrl || '--';
    if (spkiEl) spkiEl.textContent = payload.tlsSpkiSha256 || '--';

    if (container) container.classList.remove('hidden');
    if (genBtn) genBtn.classList.add('hidden');
    if (regenBtn) regenBtn.classList.remove('hidden');
    if (closeBtn) closeBtn.classList.remove('hidden');
    if (copyBtn) copyBtn.classList.remove('hidden');

    if (_homeQrTimer) clearInterval(_homeQrTimer);
    updateHomeQrCountdown();
    _homeQrTimer = setInterval(updateHomeQrCountdown, 1000);

    var profile = st.certificate_profile || 'unknown';
    if (profile === 'self_signed_verified' || profile === 'self_issued_unverified' || profile === 'incomplete_chain') {
      setHomePairingDiagnostic('warn', 'QR Home generado. Aviso TLS Android: el certificado actual es autofirmado o incompleto; Android requiere una CA instalada o build debug con CA de laboratorio para confiar en el endpoint HTTPS.');
    } else if (st.android_trust_verification_status !== 'verified_with_explicit_trust_roots') {
      setHomePairingDiagnostic('ok', 'QR administrativo Home activo sobre HTTPS (' + String(payload.pinnedBaseUrl || '') + '). Si usas una CA privada LAN, asegúrate de que Android confíe en esa CA.');
    } else {
      setHomePairingDiagnostic('ok', 'QR administrativo Home activo sobre HTTPS (' + String(payload.pinnedBaseUrl || '') + ').');
    }
    showToast('QR Michi Home generado');
  } catch (err) {
    closeHomeEnrollmentQr();
    var pinnedHint = (State.serverInfo && State.serverInfo.tls_ready && State.serverInfo.tls_port)
      ? ('https://' + window.location.hostname + ':' + State.serverInfo.tls_port + '/')
      : null;
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      setHomePairingDiagnostic('error', 'No se permite generar el QR Home por HTTP sin cifrar. Abre la WebUI mediante HTTPS autenticado.', pinnedHint);
    } else if (err.code === 'TLS_NOT_CONFIGURED' || err.status === 503) {
      setHomePairingDiagnostic('error', 'HTTPS/TLS no está configurado en el servidor. Configura certificados TLS antes de generar el QR Home.');
    } else if (err.status === 401 || err.status === 403) {
      setHomePairingDiagnostic('error', 'Se requiere sesión de administrador autenticada para generar el QR Home.');
    } else {
      setHomePairingDiagnostic('error', 'Error al generar QR Home: ' + String(err.message || err));
    }
    showToast('No se pudo generar el QR Home: ' + (err.message || 'Error'), true);
  } finally {
    if (genBtn) genBtn.disabled = false;
    if (regenBtn) regenBtn.disabled = false;
  }
}
window.generateHomeEnrollmentQr = generateHomeEnrollmentQr;

var _homeEnrollmentsReqSeq = 0;
async function refreshHomeEnrollmentRequests() {
  bindMichiHomeQrControls();
  var reqSeq = ++_homeEnrollmentsReqSeq;
  var authEpoch = _authEpoch;
  var listEl = $('#home-pending-enrollments-list');
  if (!canPerformProtectedAction()) {
    if (listEl) listEl.textContent = 'Inicia sesión como administrador para consultar solicitudes Home pendientes.';
    return;
  }
  if (listEl && !listEl.querySelector('.chain-item')) {
    listEl.textContent = 'Consultando solicitudes Home pendientes...';
  }

  try {
    var st = await MichiAPI.aircatStatus();
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || !canPerformProtectedAction()) return;
    if (!st || !st.tls_listener_ready) {
      setHomePairingDiagnostic('warn', 'HTTPS/TLS no está configurado. El descubrimiento LAN funciona, pero Michi Home (QR y solicitudes) requiere configurar certificados TLS.');
      if (listEl) listEl.textContent = 'HTTPS/TLS no configurado. Las solicitudes Home solo operan sobre HTTPS.';
      return;
    }

    var pendRes = await MichiAPI.homePendingEnrollments();
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || !canPerformProtectedAction()) return;
    var requests = (pendRes && Array.isArray(pendRes.requests)) ? pendRes.requests : [];
    if (!_homeQrPayload) {
      var profile = st.certificate_profile || 'unknown';
      if (profile === 'self_signed_verified' || profile === 'incomplete_chain') {
        setHomePairingDiagnostic('warn', 'HTTPS activo (' + String(st.pinned_base_url || '') + '), pero el certificado puede no ser confiable por defecto en Android sin instalar la CA.');
      } else {
        setHomePairingDiagnostic('ok', 'HTTPS activo (' + String(st.pinned_base_url || '') + '). Pulsa «Generar QR Home» para mostrar el código administrativo.');
      }
    }

    if (!listEl) return;
    listEl.textContent = '';
    if (requests.length === 0) {
      var emptyP = document.createElement('p');
      emptyP.style.cssText = 'color:var(--text-dim);font-size:.78rem';
      emptyP.textContent = 'No hay solicitudes Home pendientes. Escanea el QR Home desde Michi Music Mobile para recibir una solicitud aquí.';
      listEl.appendChild(emptyP);
      return;
    }

    requests.forEach(function (req) {
      var card = document.createElement('div');
      card.className = 'chain-item';
      card.style.cssText = 'cursor:default;padding:10px 12px;display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap;margin-bottom:8px';

      var info = document.createElement('div');
      info.className = 'info';

      var titleRow = document.createElement('div');
      titleRow.className = 'name';
      titleRow.textContent = (req.device_name || 'Dispositivo') + ' ';
      var typeBadge = document.createElement('span');
      typeBadge.className = 'badge beta';
      typeBadge.textContent = req.device_type || 'unknown';
      var pendingBadge = document.createElement('span');
      pendingBadge.className = 'badge';
      pendingBadge.style.marginLeft = '6px';
      pendingBadge.textContent = 'PENDIENTE';
      titleRow.appendChild(typeBadge);
      titleRow.appendChild(pendingBadge);

      var meta = document.createElement('div');
      meta.className = 'meta';
      var rolesText = Array.isArray(req.requested_roles) && req.requested_roles.length
        ? req.requested_roles.join(', ')
        : 'sin roles declarados';
      var expiresText = req.expires_at ? (' · Expira: ' + req.expires_at) : '';
      meta.textContent = 'Michi ID: ' + (req.client_michi_id || '--') + ' · Roles solicitados: ' + rolesText + expiresText;

      info.appendChild(titleRow);
      info.appendChild(meta);

      var actions = document.createElement('div');
      actions.style.cssText = 'display:flex;gap:6px';

      var approveBtn = document.createElement('button');
      approveBtn.type = 'button';
      approveBtn.className = 'btn btn-sm btn-primary';
      approveBtn.textContent = 'Aprobar';
      approveBtn.setAttribute('data-home-enroll-approve', String(req.request_id || ''));
      approveBtn.addEventListener('click', function () {
        approveHomeEnrollmentRequest(String(req.request_id || ''), req.device_name || req.client_michi_id || '');
      });

      var rejectBtn = document.createElement('button');
      rejectBtn.type = 'button';
      rejectBtn.className = 'btn btn-sm btn-ghost';
      rejectBtn.textContent = 'Rechazar';
      rejectBtn.setAttribute('data-home-enroll-reject', String(req.request_id || ''));
      rejectBtn.addEventListener('click', function () {
        rejectHomeEnrollmentRequest(String(req.request_id || ''), req.device_name || req.client_michi_id || '');
      });

      actions.appendChild(approveBtn);
      actions.appendChild(rejectBtn);
      card.appendChild(info);
      card.appendChild(actions);
      listEl.appendChild(card);
    });
  } catch (err) {
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || !canPerformProtectedAction()) return;
    var pinnedHint = (State.serverInfo && State.serverInfo.tls_ready && State.serverInfo.tls_port)
      ? ('https://' + window.location.hostname + ':' + State.serverInfo.tls_port + '/')
      : null;
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      setHomePairingDiagnostic('warn', 'Las solicitudes Home y el QR administrativo solo están disponibles desde la WebUI HTTPS.', pinnedHint);
      if (listEl) listEl.textContent = 'Abre la WebUI por HTTPS para ver y aprobar solicitudes Home pendientes.';
    } else {
      if (listEl) listEl.textContent = 'Error al consultar solicitudes Home: ' + String(err.message || err);
    }
  }
}
window.refreshHomeEnrollmentRequests = refreshHomeEnrollmentRequests;

async function approveHomeEnrollmentRequest(requestId, deviceLabel) {
  if (!canPerformProtectedAction() || !requestId) {
    return;
  }
  try {
    await MichiAPI.approveHomeEnrollment(requestId);
    setHomeEnrollmentFeedback('ok', 'Solicitud aprobada explícitamente' + (deviceLabel ? (' para ' + deviceLabel) : '') + '. El dispositivo ya es Miembro Home autorizado y puede completar la autenticación mutua.');
    showToast('Home enrollment approved');
    await refreshHomeEnrollmentRequests();
    if (typeof refreshHomeRoster === 'function') {
      await refreshHomeRoster();
    }
  } catch (err) {
    setHomeEnrollmentFeedback('error', 'No se pudo aprobar la solicitud: ' + String(err.message || 'Error'));
    showToast('Failed to approve enrollment: ' + (err.message || 'Error'), true);
  }
}

async function rejectHomeEnrollmentRequest(requestId, deviceLabel) {
  if (!canPerformProtectedAction() || !requestId) {
    return;
  }
  try {
    await MichiAPI.rejectHomeEnrollment(requestId);
    setHomeEnrollmentFeedback('warn', 'Solicitud rechazada' + (deviceLabel ? (' para ' + deviceLabel) : '') + '. No se emitió ninguna membresía.');
    showToast('Home enrollment rejected');
    await refreshHomeEnrollmentRequests();
  } catch (err) {
    setHomeEnrollmentFeedback('error', 'No se pudo rechazar la solicitud: ' + String(err.message || 'Error'));
    showToast('Failed to reject enrollment: ' + (err.message || 'Error'), true);
  }
}

// ── SERVER_CODE Numeric PIN Sessions (HTTPS Admin Only — R1.7.3 S2) ──
var _pairingSessionsReqSeq = 0;
async function loadPairingSessions() {
  var reqSeq = ++_pairingSessionsReqSeq;
  var authEpoch = _authEpoch;
  var listEl = $('#pin-sessions-list');
  if (!canPerformProtectedAction()) {
    if (listEl) listEl.textContent = 'Inicia sesión como administrador en HTTPS para gestionar sesiones de PIN.';
    return;
  }
  if (listEl && !listEl.querySelector('.pin-session-card')) {
    listEl.textContent = 'Consultando sesiones activas de pairing por PIN...';
  }

  try {
    var data = await MichiAPI.pairingSessions();
    if (reqSeq !== _pairingSessionsReqSeq || authEpoch !== _authEpoch || !canPerformProtectedAction()) return;
    var sessions = (data && Array.isArray(data.sessions)) ? data.sessions : [];
    if (!listEl) return;
    listEl.textContent = '';

    if (sessions.length === 0) {
      var empty = document.createElement('p');
      empty.style.cssText = 'color:var(--text-dim);font-size:.78rem';
      empty.textContent = 'No hay solicitudes de pairing por PIN activas. Cuando un cliente llame a POST /api/v1/pair/start aparecerá aquí el PIN de 6 dígitos asociado a su sesión.';
      listEl.appendChild(empty);
      return;
    }

    sessions.forEach(function (sess) {
      var card = document.createElement('div');
      card.className = 'pin-session-card';

      var info = document.createElement('div');
      info.style.cssText = 'flex:1;min-width:220px';

      var title = document.createElement('div');
      title.style.cssText = 'font-weight:600;margin-bottom:4px';
      title.textContent = (sess.device_name || 'Dispositivo') + ' ';

      var stBadge = document.createElement('span');
      var status = String(sess.status || 'unknown');
      stBadge.className = 'badge ' + (status === 'pending' ? 'beta' : (status === 'confirmed' ? 'stable' : 'disabled'));
      stBadge.textContent = status.toUpperCase();
      title.appendChild(stBadge);

      var meta1 = document.createElement('div');
      meta1.className = 'panel-mono';
      meta1.style.cssText = 'font-size:.74rem;color:var(--text-3);word-break:break-all';
      meta1.textContent = 'Sesión: ' + (sess.session_id || '--') + ' · Michi ID: ' + (sess.client_michi_id || '--');

      var meta2 = document.createElement('div');
      meta2.style.cssText = 'font-size:.75rem;color:var(--text-3);margin-top:3px';
      var rem = typeof sess.expires_in_seconds === 'number' ? sess.expires_in_seconds : 0;
      var remLabel = status === 'pending'
        ? ('Caduca en ' + Math.floor(rem / 60) + 'm ' + (rem % 60 < 10 ? '0' : '') + (rem % 60) + 's · Intentos restantes: ' + (sess.attempts_remaining ?? 0))
        : ('Estado final: ' + status);
      meta2.textContent = 'Tipo: ' + (sess.device_type || 'unknown') + ' · IP: ' + (sess.source_ip || '--') + ' · ' + remLabel;

      info.appendChild(title);
      info.appendChild(meta1);
      info.appendChild(meta2);
      card.appendChild(info);

      var right = document.createElement('div');
      right.style.cssText = 'display:flex;align-items:center;gap:10px;flex-wrap:wrap';

      if (status === 'pending' && sess.pin) {
        var pinBox = document.createElement('div');
        pinBox.className = 'pin-code-display';
        pinBox.setAttribute('aria-label', 'PIN numérico de pairing');
        pinBox.textContent = String(sess.pin);
        right.appendChild(pinBox);

        var cancelBtn = document.createElement('button');
        cancelBtn.type = 'button';
        cancelBtn.className = 'btn btn-sm btn-ghost';
        cancelBtn.textContent = 'Cancelar sesión';
        cancelBtn.setAttribute('data-pin-cancel-session', String(sess.session_id || ''));
        cancelBtn.addEventListener('click', function () {
          cancelPairingSession(String(sess.session_id || ''));
        });
        right.appendChild(cancelBtn);
      } else {
        var cleared = document.createElement('span');
        cleared.style.cssText = 'font-size:.75rem;color:var(--text-dim)';
        cleared.textContent = 'PIN eliminado de memoria';
        right.appendChild(cleared);
      }

      card.appendChild(right);
      listEl.appendChild(card);
    });
  } catch (err) {
    if (reqSeq !== _pairingSessionsReqSeq || authEpoch !== _authEpoch || !canPerformProtectedAction()) return;
    if (!listEl) return;
    listEl.textContent = '';
    var banner = document.createElement('div');
    banner.className = 'pairing-banner pairing-banner--warn';
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      banner.textContent = 'Por seguridad del contrato Michi Link, los PINs numéricos SERVER_CODE solo se muestran desde una sesión administrativa HTTPS (no por HTTP sin cifrar).';
    } else if (err.code === 'TLS_NOT_CONFIGURED' || err.status === 503) {
      banner.textContent = 'HTTPS/TLS no está configurado. Configura certificados TLS para visualizar PINs SERVER_CODE desde la WebUI administrativa.';
    } else {
      banner.className = 'pairing-banner pairing-banner--error';
      banner.textContent = 'Error al cargar sesiones PIN: ' + String(err.message || err);
    }
    listEl.appendChild(banner);
  }
}
window.loadPairingSessions = loadPairingSessions;

async function cancelPairingSession(sessionId) {
  if (!canPerformProtectedAction() || !sessionId) return;
  try {
    await MichiAPI.cancelPairingSession(sessionId);
    showToast('Sesión de pairing cancelada');
    await loadPairingSessions();
  } catch (err) {
    showToast('No se pudo cancelar la sesión: ' + (err.message || 'Error'), true);
  }
}
window.cancelPairingSession = cancelPairingSession;

async function loadDiscoveryDiagnostics() {
  var out = $('#discovery-status-panel');
  if (out) out.innerHTML = '<p style="color:var(--text-dim);font-size:.78rem">Inspecting Whisker, mDNS, and LAN interfaces...</p>';
  try {
    var resp = await fetch('/api/v1/discovery/status');
    if (!resp.ok) throw new Error('HTTP ' + resp.status);
    var d = await resp.json();
    if (!out) return;
    var w = d.whisker || {};
    var m = d.mdns || {};
    var addrs = Array.isArray(d.advertised_addresses) && d.advertised_addresses.length
      ? d.advertised_addresses.join(', ')
      : 'none';
    var warns = Array.isArray(d.warnings) && d.warnings.length
      ? '<div style="margin-top:8px;padding:8px;border-radius:6px;background:rgba(245,158,11,.12);color:#f59e0b;font-size:.76rem">' +
        d.warnings.map(function (msg) { return '<div>⚠ ' + escapeHtml(String(msg)) + '</div>'; }).join('') +
        '</div>'
      : '';
    out.innerHTML =
      '<div style="font-size:.8rem;line-height:1.55">' +
      '<div><strong>Readiness:</strong> ' + (d.ready ? 'READY' : 'STARTING') + ' · <strong>HTTP Port:</strong> ' + escapeHtml(String(d.http_port || '')) + ' · <strong>TLS:</strong> ' + (d.tls_ready ? ('ACTIVE (:' + escapeHtml(String(d.tls_port || '')) + ')') : 'NOT CONFIGURED (Discovery still active)') + '</div>' +
      '<div><strong>Whisker UDP:</strong> ' + (w.announcing ? 'ANNOUNCING' : (w.enabled ? 'ENABLED' : 'IDLE')) + ' (' + escapeHtml(String(w.multicast_group || '224.0.0.167')) + ':' + escapeHtml(String(w.multicast_port || 53318)) + ', sent=' + escapeHtml(String(w.announces_sent || 0)) + ')</div>' +
      '<div><strong>mDNS Publisher:</strong> ' + (m.publishing ? 'PUBLISHING' : (m.enabled ? 'ERROR/IDLE' : 'IDLE')) + ' (' + escapeHtml(String(m.service_type || '_michi-link._tcp.local.')) + (m.hostname ? (' · ' + escapeHtml(String(m.hostname))) : '') + ')</div>' +
      '<div><strong>Advertised LAN IPs:</strong> <code>' + escapeHtml(addrs) + '</code></div>' +
      (w.last_error ? ('<div style="color:#ef4444"><strong>Whisker Error:</strong> ' + escapeHtml(String(w.last_error)) + '</div>') : '') +
      (m.last_error ? ('<div style="color:#ef4444"><strong>mDNS Error:</strong> ' + escapeHtml(String(m.last_error)) + '</div>') : '') +
      warns +
      '</div>';
  } catch (err) {
    if (out) out.innerHTML = '<p style="color:#ef4444;font-size:.78rem">Failed to load discovery status: ' + escapeHtml(String(err.message || err)) + '</p>';
  }
}

async function loadAirCatStatus() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var out = $('#aircat-status-panel');
  if (out) out.innerHTML = '<p style="color:var(--text-dim);font-size:.78rem">Inspecting AirCat producer &amp; TLS SPKI readiness...</p>';
  try {
    var st = await MichiAPI.aircatStatus();
    if (out && st) {
      var stats = st.stats || {};
      var profile = st.certificate_profile || 'unknown';
      var androidStatus = st.android_trust_verification_status || 'not_verified';
      var trustLabel = 'NOT CONFIGURED';
      var trustBadge = 'disabled';
      if (st.tls_configured) {
        if (profile === 'ca_issued_chain_present') {
          trustLabel = 'CA CHAIN PRESENT — ANDROID TRUST NOT VERIFIED';
          trustBadge = 'warning';
        } else if (profile === 'incomplete_chain') {
          trustLabel = 'INCOMPLETE / UNVERIFIED CHAIN';
          trustBadge = 'warning';
        } else if (profile === 'self_signed_verified') {
          trustLabel = 'SELF-SIGNED — REJECTED BY ANDROID DEFAULT';
          trustBadge = 'warning';
        } else if (profile === 'self_issued_unverified') {
          trustLabel = 'SELF-ISSUED (UNVERIFIED SIGNATURE)';
          trustBadge = 'disabled';
        } else {
          trustLabel = 'UNKNOWN CERTIFICATE PROFILE';
          trustBadge = 'disabled';
        }
      }
      var androidTrustLabel = androidStatus === 'verified_with_explicit_trust_roots'
        ? 'VERIFIED WITH EXPLICIT ROOTS (NOT ANDROID DEFAULT)'
        : (androidStatus === 'verification_failed' ? 'VERIFICATION FAILED' : 'NOT VERIFIED');
      var androidTrustBadge = androidStatus === 'verification_failed' ? 'disabled' : 'warning';

      out.innerHTML =
        '<div class="panel-row"><span class="panel-label">Protocol</span><span class="panel-mono">' + esc(st.protocol || 'michi.aircat.original.v1') + '</span></div>' +
        '<div class="panel-row"><span class="panel-label">TLS Ready</span><span class="badge ' + (st.tls_listener_ready ? 'stable' : 'disabled') + '">' + (st.tls_listener_ready ? 'HTTPS ACTIVE' : 'TLS NOT CONFIGURED') + '</span></div>' +
        '<div class="panel-row"><span class="panel-label">X.509 Profile</span><span class="badge ' + trustBadge + '">' + esc(trustLabel) + '</span></div>' +
        '<div class="panel-row"><span class="panel-label">Android Trust</span><span class="badge ' + androidTrustBadge + '">' + esc(androidTrustLabel) + '</span></div>' +
        '<div class="panel-row"><span class="panel-label">Chain Signature</span><span class="panel-mono">' + (st.chain_cryptographically_verified ? 'VERIFIED (' + (st.cert_chain_len || 0) + ' certs)' : 'NOT VERIFIED (' + (st.cert_chain_len || 0) + ' certs)') + '</span></div>' +
        '<div class="panel-row"><span class="panel-label">Pinned URL</span><span class="panel-mono">' + esc(st.pinned_base_url || 'N/A (configure tls.crt / tls.key)') + '</span></div>' +
        '<div class="panel-row"><span class="panel-label">TLS SPKI Fingerprint</span><span class="panel-mono">' + esc(st.tls_spki_sha256 || 'N/A') + '</span></div>' +
        (st.cert_not_after ? '<div class="panel-row"><span class="panel-label">Cert Valid Until</span><span class="panel-mono">' + esc(st.cert_not_after) + '</span></div>' : '') +
        '<div class="panel-row"><span class="panel-label">Snapshots / Cache</span><span class="panel-mono">' + (stats.active_snapshots || 0) + ' active · ' + (stats.cached_digests || 0) + ' cached (' + (stats.digest_cache_hits || 0) + ' hits)</span></div>' +
        '<div class="panel-row"><span class="panel-label">Transfers / Pending</span><span class="panel-mono">' + (stats.downloads_started || 0) + ' downloads · ' + (stats.bytes_served || 0) + ' B · ' + (stats.midstream_revocations || 0) + ' aborts · ' + (st.pending_enrollments || 0) + ' pending</span></div>' +
        '<div class="panel-row"><span class="panel-label">Home Pairing QR</span><span style="color:var(--text-3);font-size:.78rem">Usa el panel superior <strong>Michi Home — Vincular dispositivo</strong> para generar el QR escaneable y aprobar solicitudes.</span></div>';
    }
  } catch (err) {
    if (out) {
      out.innerHTML = '<p style="color:var(--danger);font-size:.78rem">Error: ' + esc(err.message || 'Request failed') + '</p>';
    }
    showToast('AirCat status failed: ' + (err.message || 'Error'), true);
  }
}
window.loadAirCatStatus = loadAirCatStatus;

async function loadEcosystemDevices() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    var raw = await MichiAPI.linkDevices();
    var devices = raw.devices || [];
    var container = $('#ecosystem-devices');
    if (!container) return;
    if (devices.length === 0) {
      container.innerHTML = '<p style="color:var(--text-dim);font-size:.78rem;padding:8px 0">' + t('empty.no_devices') + '.</p>';
      return;
    }
    var typeIcons = { mobile: '📱', desktop: '💻', player: '🎵', receiver: '📡', server: '🖥️', default: '📱' };
    container.innerHTML = devices.map(function (d) {
      var icon = typeIcons[d.device_type] || typeIcons.default;
      var devId = d.device_id || '';
      var status = d.online
        ? '<span class="badge stable" style="font-size:.6rem">ONLINE</span>'
        : '<span class="badge disabled" style="font-size:.6rem">OFFLINE</span>';
      return '<div class="chain-item" style="cursor:default;padding:10px 14px">' +
        '<div style="font-size:1.1rem">' + icon + '</div>' +
        '<div class="info"><div class="name">' + esc(d.alias || 'Unknown') + ' ' + status + '</div>' +
        '<div class="meta">' + esc(d.device_type) + (d.device_model ? ' · ' + esc(d.device_model) : '') + '</div></div>' +
        '<button class="btn btn-sm btn-ghost" onclick="revokeDevice(\'' + esc(devId) + '\')">Revoke</button>' +
        '</div>';
    }).join('');
  } catch (e) { console.warn('ecosystem:', e.message); }
}

async function revokeDevice(deviceId) {
  if (!canPerformProtectedAction()) return;
  if (!deviceId || deviceId === 'undefined') {
    showToast('Invalid device ID', true);
    return;
  }
  showModal('Revoke Device', 'Revoke access for this device? It will need to be re-paired.', 'Revoke', async function () {
    try {
      await MichiAPI.revokeLinkDevice(deviceId);
      showToast('Device revoked');
      loadEcosystemDevices();
    } catch (e) {
      showToast('Failed to revoke device: ' + e.message, true);
    }
  });
}

// ── QR Pairing ───────────────────────────────────────────────────
var _qrCode = null;
var _qrExpiresAt = null;
var _qrTimer = null;
var _qrState = 'IDLE';

async function generateQR() {
  if (!canPerformProtectedAction()) return;
  _qrState = 'GENERATING';
  try {
    var originUrl = window.location.origin;
    var resp = await MichiAPI.qrPair(originUrl);
    _qrCode = resp.qr_code;
    _qrExpiresAt = new Date(resp.expires_at);
    _qrState = 'WAITING_FOR_SCAN';
    renderQR(resp);
    pollQRStatus();
  } catch (e) {
    _qrState = 'ERROR';
    showToast(e.message, true);
  }
}

function renderQR(resp) {
  var container = $('#qr-code-container');
  var empty = $('#qr-empty');
  var svgEl = $('#qr-svg');
  var connected = $('#qr-connected');
  if (container) container.classList.remove('hidden');
  if (empty) empty.classList.add('hidden');
  if (connected) connected.classList.add('hidden');

  if (svgEl) {
    svgEl.innerHTML = '<img src="' + resp.svg_url + '" alt="QR Code" style="width:100%;height:100%">';
  }
  updateQRCountdown();
}

function updateQRCountdown() {
  var el = $('#qr-countdown');
  if (!el || !_qrExpiresAt) return;
  var now = new Date();
  var diff = Math.max(0, Math.floor((_qrExpiresAt - now) / 1000));
  if (diff <= 0) {
    el.textContent = 'Expired';
    return;
  }
  var m = Math.floor(diff / 60);
  var s = diff % 60;
  el.textContent = 'Expires in ' + m + 'm ' + s + 's';
}

function pollQRStatus() {
  if (_qrTimer) clearInterval(_qrTimer);
  _qrTimer = setInterval(async function () {
    if (!_qrCode || _qrState !== 'WAITING_FOR_SCAN') { clearInterval(_qrTimer); return; }
    updateQRCountdown();
    if (_qrExpiresAt && new Date() > _qrExpiresAt) {
      clearInterval(_qrTimer);
      _qrState = 'EXPIRED';
      var el = $('#qr-countdown');
      if (el) el.textContent = 'Expired';
      showToast(t('error.qr_expired'), true);
      return;
    }

    try {
      var st = await MichiAPI.qrStatus(_qrCode);
      if (st.status === 'claimed' || st.claimed === true) {
        clearInterval(_qrTimer);
        _qrState = 'CLAIMED';
        var connected = $('#qr-connected');
        var svgEl = $('#qr-svg');
        var countdown = $('#qr-countdown');
        if (svgEl) svgEl.innerHTML = '';
        if (countdown) countdown.textContent = 'Paired successfully';
        if (connected) connected.classList.remove('hidden');
        showToast('Device paired successfully');
        loadEcosystemDevices();
      }
    } catch (e) {}
  }, 1500);
}

function resetQR() {
  _qrCode = null;
  _qrExpiresAt = null;
  _qrState = 'IDLE';
  if (_qrTimer) { clearInterval(_qrTimer); _qrTimer = null; }
  var container = $('#qr-code-container');
  var empty = $('#qr-empty');
  var connected = $('#qr-connected');
  if (container) container.classList.add('hidden');
  if (empty) empty.classList.remove('hidden');
  if (connected) connected.classList.add('hidden');
}

function updateServerUrlDisplay() {
  const inp = $('#server-url-input');
  if (!inp) return;
  inp.value = window.location.origin;
}

function copyServerUrl() {
  const inp = $('#server-url-input');
  if (!inp) return;
  if (!inp.value) updateServerUrlDisplay();
  navigator.clipboard.writeText(inp.value).then(() => {
    showToast(t('toast.copied'));
  }).catch(() => {
    inp.select();
    document.execCommand('copy');
    showToast(t('toast.copied'));
  });
}

// ── Playlists ────────────────────────────────────────────────────
async function loadPlaylists() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    const raw = await MichiAPI.playlists();
    const playlists = raw.playlists || [];
    renderPlaylists(playlists);
    const el = $('#playlist-count');
    if (el) el.textContent = playlists.length + ' playlist(s)';

    const smartList = $('#smart-playlists-list');
    if (smartList) {
      const smartOnes = playlists.filter(function (p) { return p.description && p.description.indexOf('Smart playlist') === 0; });
      renderSmartList(smartOnes);
    }
  } catch (e) { console.warn('playlists failed:', e.message); }
}

function renderPlaylists(playlists) {
  const container = $('#playlists-list');
  if (!container) return;
  if (!playlists || playlists.length === 0) {
    renderEmpty(container, '📋', t('empty.no_playlists'), '');
    return;
  }
  container.innerHTML = playlists.map(function (p) {
    return '<div class="playlist-item" onclick="openPlaylistTracks(\'' + p.id + '\',\'' + esc(p.name) + '\')">' +
      '<div class="info"><div class="name">' + esc(p.name) + '</div>' +
      (p.description ? '<div class="desc">' + esc(p.description) + '</div>' : '') +
      '</div>' +
      '<div class="meta" style="display:flex;gap:6px;align-items:center">' +
      '<span>' + (p.track_count || 0) + ' tracks</span>' +
      '<button class="btn btn-sm btn-ghost" onclick="event.stopPropagation();exportPlaylistM3U(\'' + p.id + '\')">M3U</button>' +
      '<button class="btn btn-sm btn-ghost" onclick="event.stopPropagation();confirmDeletePlaylist(\'' + p.id + '\',\'' + esc(p.name) + '\')">✕</button>' +
      '</div>' +
      '</div>';
  }).join('');
}

async function openPlaylistTracks(id, name) {
  try {
    const raw = await MichiAPI.playlistTracks(id);
    const tracks = raw.tracks || [];
    State.tracks = tracks;
    renderTracks(tracks, 'library-table');
    showSection('library');
    showToast('Viewing playlist: ' + name + ' (' + tracks.length + ' tracks)');
  } catch (e) {
    showToast('Failed to load playlist: ' + e.message, true);
  }
}

function exportPlaylistM3U(id) {
  if (!canPerformProtectedAction()) return;
  window.open('/api/v1/playlists/' + id + '/export/m3u', '_blank');
}

function confirmDeletePlaylist(id, name) {
  if (!canPerformProtectedAction()) return;
  showModal('Delete Playlist', 'Are you sure you want to delete playlist "' + name + '"?', 'Delete', async function () {
    try {
      await MichiAPI.deletePlaylist(id);
      showToast('Playlist deleted');
      loadPlaylists();
    } catch (e) {
      showToast('Failed to delete playlist: ' + e.message, true);
    }
  });
}

function renderSmartList(playlists) {
  const container = $('#smart-playlists-list');
  if (!container) return;
  if (!playlists || playlists.length === 0) {
    container.innerHTML = '<p style="color:var(--text-dim);font-size:.82rem;padding:12px 0">' + t('empty.no_playlists') + '</p>';
    return;
  }
  container.innerHTML = playlists.map(function (p) {
    return '<div class="playlist-item" onclick="openPlaylistTracks(\'' + p.id + '\',\'' + esc(p.name) + '\')">' +
      '<div class="info"><div class="name">' + esc(p.name) + '</div>' +
      '<div class="desc">' + esc(p.description || '') + '</div></div>' +
      '<div class="meta">' + (p.track_count || 0) + ' tracks</div>' +
      '</div>';
  }).join('');
}

function switchPlaylistTab(tab) {
  $$('.tab[data-tab]').forEach(function (b) { b.classList.remove('active'); });
  var btn = $('.tab[data-tab="' + tab + '"]');
  if (btn) btn.classList.add('active');
  $$('[id^="playlist-tab-"]').forEach(function (t) { t.classList.add('hidden'); });
  var pane = $('#playlist-tab-' + tab);
  if (pane) pane.classList.remove('hidden');

  if (tab === 'browse') loadPlaylists();
}

document.addEventListener('DOMContentLoaded', function () {
  var ruleSelect = $('#smart-rule');
  if (ruleSelect) {
    ruleSelect.addEventListener('change', function () {
      var row = $('#smart-param-row');
      var label = $('#smart-param-label');
      var input = $('#smart-param');
      if (!row || !label || !input) return;
      var val = ruleSelect.value;
      if (val === 'by_genre') {
        row.style.display = 'flex';
        label.textContent = 'Genre';
        input.placeholder = 'e.g. Jazz';
      } else if (val === 'by_year') {
        row.style.display = 'flex';
        label.textContent = 'Year';
        input.placeholder = 'e.g. 2024';
      } else {
        row.style.display = 'none';
      }
    });
  }
});

async function createPlaylist(name, description) {
  if (!canPerformProtectedAction()) return;
  try {
    var res = await MichiAPI.createPlaylist(name, description);
    showToast('Playlist created');
    loadPlaylists();
    return res;
  } catch (e) {
    showToast('Failed to create playlist: ' + e.message, true);
  }
}
window.createPlaylist = createPlaylist;

async function updatePlaylist(id, body) {
  if (!canPerformProtectedAction()) return;
  try {
    var res = await MichiAPI.updatePlaylist(id, body);
    showToast('Playlist updated');
    loadPlaylists();
    return res;
  } catch (e) {
    showToast('Failed to update playlist: ' + e.message, true);
  }
}
window.updatePlaylist = updatePlaylist;

async function createSmartPlaylist() {
  if (!canPerformProtectedAction()) return;
  var name = $('#smart-name')?.value.trim();
  var rule = $('#smart-rule')?.value;
  var limit = parseInt($('#smart-limit')?.value || '50');
  if (!name) { showToast(t('error.please_enter_name'), true); return; }

  var params = {};
  if (rule === 'by_genre' || rule === 'by_year') {
    var pval = $('#smart-param')?.value.trim();
    if (!pval) { showToast(t('error.please_enter_value'), true); return; }
    params[rule === 'by_genre' ? 'genre' : 'year'] = rule === 'by_year' ? parseInt(pval) || 2024 : pval;
  }
  params.limit = limit;

  try {
    await MichiAPI.smartPlaylist(name, rule, params);
    showToast(t('toast.created'));
    $('#smart-name').value = '';
    loadPlaylists();
    switchPlaylistTab('browse');
  } catch (e) { showToast(e.message, true); }
}

// ── History ──────────────────────────────────────────────────────
let _historyOffset = 0;
const _historyLimit = 50;

async function loadHistory() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    const [list, stats] = await Promise.all([
      MichiAPI.history({ limit: _historyLimit, offset: _historyOffset }),
      MichiAPI.historyStats(),
    ]);
    renderHistory(list);
    renderHistoryStats(stats);
  } catch (e) { console.warn('history failed:', e.message); }
}

function renderHistoryStats(stats) {
  const el = $('#history-stats');
  if (!el) return;
  el.innerHTML =
    '<div class="history-stat"><div class="stat-value">' + (stats?.total || 0) + '</div><div class="stat-label">Total Plays</div></div>' +
    '<div class="history-stat"><div class="stat-value">' + (stats?.unique_tracks || 0) + '</div><div class="stat-label">Unique Tracks</div></div>' +
    '<div class="history-stat"><div class="stat-value">' + (stats?.today || 0) + '</div><div class="stat-label">Today</div></div>' +
    '<div class="history-stat"><div class="stat-value">' + (stats?.this_week || 0) + '</div><div class="stat-label">This Week</div></div>' +
    '<div class="history-stat"><div class="stat-value">' + (stats?.this_month || 0) + '</div><div class="stat-label">This Month</div></div>';
}

function renderHistory(list) {
  const container = $('#history-table');
  if (!container) return;
  const entries = list?.history || [];
  if (entries.length === 0) {
    renderEmpty(container, '🕐', t('empty.no_history'), '');
    return;
  }
  let html = '<table><thead><tr><th>#</th><th>Title</th><th>Artist</th><th>Album</th><th>Played At</th></tr></thead><tbody>';
  entries.forEach(function (e, i) {
    html += '<tr>' +
      '<td style="color:var(--text-dim)">' + (_historyOffset + i + 1) + '</td>' +
      '<td class="track-title">' + esc(e.title) + '</td>' +
      '<td class="track-artist">' + esc(e.artist || '—') + '</td>' +
      '<td class="track-artist">' + esc(e.album || '—') + '</td>' +
      '<td style="color:var(--text-dim);font-size:.75rem">' + fmtDate(e.played_at) + '</td>' +
      '</tr>';
  });
  html += '</tbody></table>';
  container.innerHTML = html;

  const total = list?.total || 0;
  const pages = Math.ceil(total / _historyLimit);
  const pag = $('#history-pagination');
  if (pag) {
    let ph = '';
    if (_historyOffset > 0) {
      ph += '<button class="btn btn-sm btn-ghost" onclick="historyPage(' + Math.max(0, _historyOffset - _historyLimit) + ')">Prev</button>';
    }
    ph += '<span style="color:var(--text-dim);font-size:.75rem;padding:0 8px">Page ' + (Math.floor(_historyOffset / _historyLimit) + 1) + ' of ' + (pages || 1) + '</span>';
    if (_historyOffset + _historyLimit < total) {
      ph += '<button class="btn btn-sm btn-ghost" onclick="historyPage(' + (_historyOffset + _historyLimit) + ')">Next</button>';
    }
    pag.innerHTML = ph;
  }
}

function historyPage(offset) {
  _historyOffset = offset;
  loadHistory();
}

async function exportHistory() {
  if (!canPerformProtectedAction()) return;
  try {
    const data = await MichiAPI.exportHistory();
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'michi-history-' + new Date().toISOString().slice(0, 10) + '.json';
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
    showToast(t('toast.saved'));
  } catch (e) { showToast(e.message, true); }
}

async function clearHistory() {
  if (!canPerformProtectedAction()) return;
  showModal('Clear History', 'Clear all play history? This cannot be undone.', 'Clear', async function () {
    try {
      await MichiAPI.clearHistory();
      _historyOffset = 0;
      loadHistory();
      showToast(t('toast.deleted'));
    } catch (e) { showToast(e.message, true); }
  });
}

// ── Room Groups ──────────────────────────────────────────────────
async function loadRoomGroups() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    var raw = await MichiAPI.roomGroups();
    var groups = raw.groups || [];
    var container = $('#room-groups-list');
    if (!container) return;
    if (groups.length === 0) {
      container.innerHTML = '<div class="empty-state"><p><strong>' + t('empty.no_groups') + '</strong></p></div>';
      return;
    }
    container.innerHTML = groups.map(function (g) {
      var modeIcons = { party: '🔥', relax: '🌙', custom: '⚙' };
      var icon = modeIcons[g.mode] || '📡';
      var status = g.active
        ? '<span class="badge stable">Active</span>'
        : '<span class="badge disabled">Inactive</span>';
      return '<div class="chain-item" style="cursor:default">' +
        '<div style="font-size:1.2rem">' + icon + '</div>' +
        '<div class="info"><div class="name">' + esc(g.name) + ' ' + status + '</div>' +
        '<div class="meta">' + g.receiver_ids.length + ' receivers · Mode: ' + g.mode + '</div></div>' +
        '<div style="display:flex;gap:4px">' +
        (g.active
          ? '<button class="btn btn-sm btn-ghost" onclick="deactivateRoomGroup(\'' + g.id + '\')">Stop</button>'
          : '<button class="btn btn-sm btn-primary" onclick="activateRoomGroup(\'' + g.id + '\')">Play</button>') +
        '<button class="btn btn-sm btn-ghost" onclick="deleteRoomGroup(\'' + g.id + '\')">✕</button>' +
        '</div></div>';
    }).join('');
  } catch (e) { console.warn('room groups:', e.message); }
}

async function createRoomGroup() {
  if (!canPerformProtectedAction()) return;
  var name = $('#rg-name')?.value.trim();
  var mode = $('#rg-mode')?.value;
  var recvs = $('#rg-receivers')?.value.trim();
  if (!name) { showToast(t('error.please_enter_name'), true); return; }
  var ids = recvs ? recvs.split(',').map(function (s) { return s.trim(); }).filter(Boolean) : [];
  try {
    await MichiAPI.createRoomGroup({ name, mode, receiver_ids: ids });
    $('#rg-name').value = '';
    $('#rg-receivers').value = '';
    loadRoomGroups();
    showToast(t('toast.created'));
  } catch (e) { showToast(e.message, true); }
}

async function activateRoomGroup(id) {
  if (!canPerformProtectedAction()) return;
  try {
    var resp = await MichiAPI.activateRoomGroup(id);
    loadRoomGroups();
    if (resp.status === 'already_active') {
      showToast('Room group is already active');
    } else if (resp.status === 'active') {
      showToast('Room group active (' + resp.successful_receivers + '/' + resp.total_receivers + ' receivers)');
    } else if (resp.status === 'partial') {
      showToast('Room group partially active (' + resp.successful_receivers + '/' + resp.total_receivers + ' receivers)', true);
    } else {
      showToast('Failed to activate receivers in room group', true);
    }
  } catch (e) {
    showToast('Failed to activate room group: ' + e.message, true);
    loadRoomGroups();
  }
}

async function deactivateRoomGroup(id) {
  if (!canPerformProtectedAction()) return;
  try {
    await MichiAPI.deactivateRoomGroup(id);
    loadRoomGroups();
    showToast(t('toast.deactivated'));
  } catch (e) { showToast(e.message, true); }
}

async function deleteRoomGroup(id) {
  if (!canPerformProtectedAction()) return;
  try {
    await MichiAPI.deleteRoomGroup(id);
    loadRoomGroups();
    showToast(t('toast.deleted'));
  } catch (e) { showToast(e.message, true); }
}

// ── Broadcast & Sources ──────────────────────────────────────────
async function loadSources() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    var raw = await MichiAPI.sources();
    var sources = raw.sources || [];
    var container = $('#sources-list');
    var count = $('#sources-count');
    if (count) count.textContent = sources.length + ' source(s)';
    if (!container) return;
    if (sources.length === 0) {
      container.innerHTML = '<div class="empty-state"><p><strong>' + t('empty.no_sources') + '</strong></p></div>';
      return;
    }
    container.innerHTML = sources.map(function (s) {
      var typeIcons = { radio: '📻', podcast: '🎙️', directfile: '🎵', unknown: '❓' };
      var icon = typeIcons[s.stream_type] || '📡';
      var statusDot = s.enabled ? '<span class="feature-dot on"></span>' : '<span class="feature-dot off"></span>';
      var playUrl = (s.stream_type === 'podcast')
        ? '<button class="btn btn-sm btn-ghost" onclick="showEpisodes(\'' + s.id + '\',\'' + esc(s.name || s.url) + '\')">Episodes</button>'
        : '<button class="btn btn-sm btn-ghost" onclick="playSource(\'' + s.id + '\')">▶ Play</button>';
      return '<div class="chain-item" style="cursor:default">' +
        '<div style="font-size:1.3rem">' + icon + '</div>' +
        '<div class="info"><div class="name">' + statusDot + ' ' + esc(s.name || s.url) + '</div>' +
        '<div class="meta">' + s.stream_type + (s.codec ? ' · ' + s.codec : '') + (s.genre ? ' · ' + s.genre : '') + '</div></div>' +
        '<div style="display:flex;gap:4px">' +
        playUrl +
        '<button class="btn btn-sm btn-ghost" onclick="deleteSource(\'' + s.id + '\')">✕</button>' +
        '</div></div>';
    }).join('');
  } catch (e) { console.warn('sources:', e.message); }
}

async function addSource() {
  if (!canPerformProtectedAction()) return;
  var url = $('#source-url-input')?.value.trim();
  if (!url) { showToast(t('error.please_enter_url'), true); return; }
  try {
    var resp = await MichiAPI.addSource(url);
    $('#source-url-input').value = '';
    var el = $('#source-add-result');
    var msg = '✓ Added: ' + esc(resp.source?.name || resp.source?.stream_type || 'source');
    if (resp.feed_status === 'fetch_failed') {
      msg += ' (Feed fetch failed or unreachable)';
    } else if (resp.episodes_imported !== undefined) {
      msg += ' (' + resp.episodes_imported + ' episodes imported' + (resp.episodes_failed > 0 ? ', ' + resp.episodes_failed + ' failed' : '') + ')';
    }
    if (el) el.innerHTML = '<span style="color:var(--green)">' + msg + '</span>';
    loadSources();
    showToast(t('toast.created'));
  } catch (e) { showToast(e.message, true); }
}

async function deleteSource(id) {
  if (!canPerformProtectedAction()) return;
  try {
    await MichiAPI.deleteSource(id);
    loadSources();
    showToast(t('toast.deleted'));
  } catch (e) { showToast(e.message, true); }
}

async function updateEpisode(id, position_ms, played) {
  if (!canPerformProtectedAction()) return;
  try {
    return await MichiAPI.updateEpisode(id, position_ms, played);
  } catch (e) {
    showToast('Failed to update episode: ' + e.message, true);
  }
}
window.updateEpisode = updateEpisode;
function playSource(id) {
  var audio = getAudio();
  audio.src = '/api/v1/stream/proxy/' + id;
  audio.play().then(function() {
    State.currentPodcastEpisode = null;
    State.currentTrack = { title: 'Radio Stream (This Browser)', artist: 'Broadcast', id: id, duration_ms: 0 };
    updateNowPlaying(State.currentTrack);
    updateMiniPlayer(State.currentTrack);
    updatePlayButtons();
  }).catch(function (err) {
    showToast(t('error.could_not_play', {msg: err.message}), true);
  });
}

async function showEpisodes(sourceId, sourceName) {
  var view = $('#episode-view');
  var nameEl = $('#episode-source-name');
  if (view) view.classList.remove('hidden');
  if (nameEl) nameEl.textContent = 'Episodes: ' + sourceName;
  try {
    var raw = await MichiAPI.sourceEpisodes(sourceId);
    var eps = raw.episodes || [];
    var container = $('#episodes-list');
    if (!container) return;
    if (eps.length === 0) {
      container.innerHTML = '<p style="color:var(--text-dim);font-size:.82rem;padding:12px 0">' + t('empty.no_episodes') + '</p>';
      return;
    }
    container.innerHTML = eps.map(function (ep) {
      var dur = ep.duration_secs ? Math.floor(ep.duration_secs / 60) + 'm' : '--';
      var pos = ep.position_ms > 0 ? ' · ' + Math.floor(ep.position_ms / 1000) + 's' : '';
      return '<div class="chain-item" style="cursor:default">' +
        '<div style="font-size:1rem">🎙️</div>' +
        '<div class="info"><div class="name">' + esc(ep.title) + '</div>' +
        '<div class="meta">' + dur + pos + (ep.played ? ' · Played' : '') + '</div></div>' +
        '<button class="btn btn-sm btn-ghost" title="Play in Browser" onclick="playEpisode(\'' + ep.id + '\', ' + (ep.position_ms || 0) + ')">▶ Browser</button>' +
        '</div>';
    }).join('');
  } catch (e) { showToast(e.message, true); }
}

var _episodeProgressTimeout = null;
function playEpisode(episodeId, resumePositionMs) {
  var audio = getAudio();
  audio.src = '/api/v1/stream/proxy/episode/' + episodeId;
  return audio.play().then(function() {
    State.currentPodcastEpisode = { id: episodeId };
    State.currentTrack = { title: 'Podcast Episode (This Browser)', artist: 'Podcast', id: episodeId, duration_ms: 0 };
    if (resumePositionMs && resumePositionMs > 0) {
      audio.currentTime = resumePositionMs / 1000;
    }
    updateNowPlaying(State.currentTrack);
    updateMiniPlayer(State.currentTrack);
    updatePlayButtons();
  }).catch(function (err) {
    showToast(t('error.could_not_play', {msg: err.message}), true);
    throw err;
  });
}

// ── Pure JS SHA-256 (Constant Memory & Insecure HTTP / LAN Safe) ─
function computeBytesSha256(bytes) {
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ];
  var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  var W = new Int32Array(64);
  var buffer = new Uint8Array(64);
  var bufLen = 0;
  var totalBytes = bytes.length;

  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }

  function processBlock(block, offset) {
    for (var i = 0; i < 16; i++) {
      var idx = offset + i * 4;
      W[i] = (block[idx] << 24) | (block[idx + 1] << 16) | (block[idx + 2] << 8) | block[idx + 3];
    }
    for (var i = 16; i < 64; i++) {
      var s0 = rotr(W[i - 15], 7) ^ rotr(W[i - 15], 18) ^ (W[i - 15] >>> 3);
      var s1 = rotr(W[i - 2], 17) ^ rotr(W[i - 2], 19) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
    for (var i = 0; i < 64; i++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ ((~e) & g);
      var temp1 = (h + S1 + ch + K[i] + W[i]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0; d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }

  var offset = 0;
  while (offset < bytes.length) {
    if (bufLen > 0) {
      var needed = 64 - bufLen;
      var toCopy = Math.min(needed, bytes.length - offset);
      buffer.set(bytes.subarray(offset, offset + toCopy), bufLen);
      bufLen += toCopy;
      offset += toCopy;
      if (bufLen === 64) {
        processBlock(buffer, 0);
        bufLen = 0;
      }
    } else if (bytes.length - offset >= 64) {
      processBlock(bytes, offset);
      offset += 64;
    } else {
      var rem = bytes.length - offset;
      buffer.set(bytes.subarray(offset, offset + rem), 0);
      bufLen = rem;
      offset += rem;
    }
  }

  buffer[bufLen++] = 0x80;
  if (bufLen > 56) {
    buffer.fill(0, bufLen, 64);
    processBlock(buffer, 0);
    bufLen = 0;
  }
  buffer.fill(0, bufLen, 56);
  var totalBits = totalBytes * 8;
  var highBits = Math.floor(totalBytes / 0x20000000);
  buffer[56] = (highBits >>> 24) & 0xff;
  buffer[57] = (highBits >>> 16) & 0xff;
  buffer[58] = (highBits >>> 8) & 0xff;
  buffer[59] = highBits & 0xff;
  buffer[60] = (totalBits >>> 24) & 0xff;
  buffer[61] = (totalBits >>> 16) & 0xff;
  buffer[62] = (totalBits >>> 8) & 0xff;
  buffer[63] = totalBits & 0xff;
  processBlock(buffer, 0);

  return H.map(function(w) { return (w >>> 0).toString(16).padStart(8, '0'); }).join('');
}

async function computeFileSha256Streaming(file, onProgress) {
  var chunkSize = 1024 * 1024;
  var totalChunks = Math.ceil(file.size / chunkSize) || 1;
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ];
  var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  var W = new Int32Array(64);
  var buffer = new Uint8Array(64);
  var bufLen = 0;
  var totalBytes = 0;

  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }

  function processBlock(block, offset) {
    for (var i = 0; i < 16; i++) {
      var idx = offset + i * 4;
      W[i] = (block[idx] << 24) | (block[idx + 1] << 16) | (block[idx + 2] << 8) | block[idx + 3];
    }
    for (var i = 16; i < 64; i++) {
      var s0 = rotr(W[i - 15], 7) ^ rotr(W[i - 15], 18) ^ (W[i - 15] >>> 3);
      var s1 = rotr(W[i - 2], 17) ^ rotr(W[i - 2], 19) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
    for (var i = 0; i < 64; i++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ ((~e) & g);
      var temp1 = (h + S1 + ch + K[i] + W[i]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0; d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }

  for (var ci = 0; ci < totalChunks; ci++) {
    var s = ci * chunkSize;
    var e = Math.min(file.size, s + chunkSize);
    var slice = await file.slice(s, e).arrayBuffer();
    var bytes = new Uint8Array(slice);
    totalBytes += bytes.length;

    var offset = 0;
    while (offset < bytes.length) {
      if (bufLen > 0) {
        var needed = 64 - bufLen;
        var toCopy = Math.min(needed, bytes.length - offset);
        buffer.set(bytes.subarray(offset, offset + toCopy), bufLen);
        bufLen += toCopy;
        offset += toCopy;
        if (bufLen === 64) {
          processBlock(buffer, 0);
          bufLen = 0;
        }
      } else if (bytes.length - offset >= 64) {
        processBlock(bytes, offset);
        offset += 64;
      } else {
        var rem = bytes.length - offset;
        buffer.set(bytes.subarray(offset, offset + rem), 0);
        bufLen = rem;
        offset += rem;
      }
    }
    if (onProgress) onProgress(ci + 1, totalChunks);
  }

  buffer[bufLen++] = 0x80;
  if (bufLen > 56) {
    buffer.fill(0, bufLen, 64);
    processBlock(buffer, 0);
    bufLen = 0;
  }
  buffer.fill(0, bufLen, 56);
  var totalBits = totalBytes * 8;
  var highBits = Math.floor(totalBytes / 0x20000000);
  buffer[56] = (highBits >>> 24) & 0xff;
  buffer[57] = (highBits >>> 16) & 0xff;
  buffer[58] = (highBits >>> 8) & 0xff;
  buffer[59] = highBits & 0xff;
  buffer[60] = (totalBits >>> 24) & 0xff;
  buffer[61] = (totalBits >>> 16) & 0xff;
  buffer[62] = (totalBits >>> 8) & 0xff;
  buffer[63] = totalBits & 0xff;
  processBlock(buffer, 0);

  return H.map(function(w) { return (w >>> 0).toString(16).padStart(8, '0'); }).join('');
}

// ── Sync & Handoff Handlers ─────────────────────────────────────
async function uploadFile() {
  if (!canPerformProtectedAction()) return;
  var fileInput = $('#settings-file-input');
  var progressWrap = $('#upload-progress-wrap');
  var progressFill = $('#upload-progress-fill');
  var progressText = $('#upload-progress-text');

  if (!fileInput || !fileInput.files || fileInput.files.length === 0) {
    showToast('Please select a file to upload', true);
    return;
  }
  var file = fileInput.files[0];
  if (progressWrap) progressWrap.classList.remove('hidden');
  if (progressFill) progressFill.style.width = '0%';
  if (progressText) progressText.textContent = 'Verifying checksum for: ' + file.name;

  var sessionKey = null;

  try {
    // 1. Calculate file SHA-256 incrementally (constant memory streaming, LAN safe)
    var expectedHash = await computeFileSha256Streaming(file, function(cur, tot) {
      if (progressText) progressText.textContent = 'Hashing ' + file.name + ' (' + Math.round((cur / tot) * 100) + '%)...';
    });

    sessionKey = 'michi_upload_session_' + expectedHash;
    var fileId = null;
    var startChunk = 0;
    var chunkSize = 1024 * 1024; // 1 MiB standard chunk size matching backend
    var totalChunks = Math.ceil(file.size / chunkSize) || 1;

    // Check for cached resumable session
    try {
      var savedRaw = localStorage.getItem(sessionKey);
      if (savedRaw) {
        var savedSession = JSON.parse(savedRaw);
        if (savedSession && savedSession.fileId) {
          var checkStatus = await MichiAPI.syncUploadStatus(savedSession.fileId);
          var currentSt = checkStatus.status || checkStatus.progress?.status;
          if (currentSt === 'completed') {
            if (progressFill) progressFill.style.width = '100%';
            if (progressText) progressText.textContent = '✓ File already synchronized: ' + file.name;
            showToast('File already synchronized: ' + file.name);
            fileInput.value = '';
            try { localStorage.removeItem(sessionKey); } catch (_) {}
            return;
          } else if (currentSt === 'finalizing') {
            fileId = savedSession.fileId;
            startChunk = totalChunks; // all chunks uploaded, jump straight to finalization polling
            if (progressFill) progressFill.style.width = '100%';
            if (progressText) progressText.textContent = 'Reconnected to finalizing session...';
          } else if (currentSt === 'uploading' && checkStatus.progress) {
            fileId = savedSession.fileId;
            startChunk = checkStatus.progress.uploaded_chunks || 0;
            if (progressText) progressText.textContent = 'Resuming upload from chunk ' + (startChunk + 1) + '/' + totalChunks + '...';
          } else {
            // failed, cancelled, or unknown: clean up stale cache
            try { localStorage.removeItem(sessionKey); } catch (_) {}
          }
        }
      }
    } catch (_) {}

    if (!fileId) {
      if (progressText) progressText.textContent = 'Initializing upload session (' + file.size + ' bytes)...';

      var initResp = await MichiAPI.syncUploadInit({
        filename: file.name,
        original_path: file.name,
        file_size: file.size,
        expected_hash: expectedHash,
        uploaded_by: 'web-ui',
      });

      if (initResp.status === 'exists') {
        if (progressFill) progressFill.style.width = '100%';
        if (progressText) progressText.textContent = '✓ File already exists on server: ' + file.name;
        showToast('File already synchronized: ' + file.name);
        fileInput.value = '';
        try { localStorage.removeItem(sessionKey); } catch (_) {}
        return;
      }

      fileId = initResp.file_id;
      try {
        localStorage.setItem(sessionKey, JSON.stringify({ fileId: fileId, expectedHash: expectedHash, totalChunks: totalChunks, filename: file.name }));
      } catch (_) {}
    }

    for (var chunkIndex = startChunk; chunkIndex < totalChunks; chunkIndex++) {
      var start = chunkIndex * chunkSize;
      var end = Math.min(file.size, start + chunkSize);
      var sliceBlob = file.slice(start, end);
      var sliceBuf = await sliceBlob.arrayBuffer();
      var sliceBytes = new Uint8Array(sliceBuf);

      // Compute slice hash in pure JS (LAN & Insecure Context Invariant)
      var chunkHash = computeBytesSha256(sliceBytes);

      await MichiAPI.syncUploadChunk(fileId, {
        file_id: fileId,
        chunk_index: chunkIndex,
        total_chunks: totalChunks,
        data: Array.from(sliceBytes),
        chunk_hash: chunkHash,
      });

      var pct = Math.round(((chunkIndex + 1) / totalChunks) * 100);
      if (progressFill) progressFill.style.width = pct + '%';
      if (progressText) progressText.textContent = 'Uploading chunk ' + (chunkIndex + 1) + '/' + totalChunks + ' (' + pct + '%)...';
    }

    // 2. Poll server for verified durable completion (never treat finalizing as completed)
    if (progressText) progressText.textContent = 'Server finalizing track...';
    var maxPolls = 30;
    var statusResp = null;
    var isDone = false;

    while (maxPolls-- > 0) {
      statusResp = await MichiAPI.syncUploadStatus(fileId);
      var st = statusResp.status || statusResp.progress?.status;
      if (st === 'completed') {
        isDone = true;
        break;
      }
      if (st === 'failed' || st === 'cancelled') {
        throw new Error('Upload ' + st + ': ' + (statusResp.error || statusResp.progress?.error || 'unknown'));
      }
      if (progressText) progressText.textContent = 'Server finalizing track (' + (st || 'processing') + ')...';
      await new Promise(function(resolve) { setTimeout(resolve, 500); });
    }

    if (!isDone) {
      throw new Error('Upload finalization timed out waiting for server completion');
    }

    if (progressFill) progressFill.style.width = '100%';
    if (progressText) progressText.textContent = '✓ Upload completed and verified: ' + file.name;
    showToast('File uploaded successfully: ' + file.name);
    fileInput.value = '';
    try { localStorage.removeItem(sessionKey); } catch (_) {}
  } catch (e) {
    if (progressText) progressText.textContent = '✗ Upload failed: ' + e.message;
    showToast('Upload failed: ' + e.message, true);
  }
}

async function syncPlaylist() {
  if (!canPerformProtectedAction()) return;
  var nameInput = $('#sync-playlist-name');
  var tracksInput = $('#sync-playlist-tracks');
  var resEl = $('#sync-playlist-result');

  var name = nameInput ? nameInput.value.trim() : '';
  var tracksText = tracksInput ? tracksInput.value.trim() : '';

  if (!name) {
    showToast('Please enter a playlist name', true);
    return;
  }

  var trackIds = tracksText
    ? tracksText.split('\n').map(function(s) { return s.trim(); }).filter(function(s) { return s.length > 0; })
    : [];

  if (resEl) resEl.innerHTML = '<span style="color:var(--text-3)">Syncing playlist ' + esc(name) + ' (' + trackIds.length + ' tracks)...</span>';

  try {
    var resp = await MichiAPI.createPlaylist(name, 'Synced playlist');
    var plId = resp.id || resp.playlist?.id;
    var added = 0;
    var failures = [];

    for (var i = 0; i < trackIds.length; i++) {
      try {
        await MichiAPI.addPlaylistTrack(plId, trackIds[i]);
        added++;
      } catch (err) {
        failures.push({ track_id: trackIds[i], error: err.message });
      }
    }

    if (failures.length === 0) {
      if (resEl) resEl.innerHTML = '<span style="color:var(--green)">✓ Playlist synced completely: ' + esc(name) + ' (' + added + ' tracks added)</span>';
      showToast('Playlist synced: ' + name);
    } else if (added > 0) {
      var failList = failures.map(function(f) { return '<li>' + esc(f.track_id) + ': ' + esc(f.error) + '</li>'; }).join('');
      if (resEl) resEl.innerHTML = '<div style="color:var(--amber)"><strong>⚠ Playlist synchronized partially</strong>: ' + added + ' added, ' + failures.length + ' failed.<ul style="margin:4px 0 0 16px;font-size:0.85em;">' + failList + '</ul></div>';
      showToast('Playlist synchronized partially (' + failures.length + ' failed)', true);
    } else {
      var failListAll = failures.map(function(f) { return '<li>' + esc(f.track_id) + ': ' + esc(f.error) + '</li>'; }).join('');
      if (resEl) resEl.innerHTML = '<div style="color:var(--error)"><strong>✗ Playlist sync failed completely</strong> (' + failures.length + ' tracks rejected):<ul style="margin:4px 0 0 16px;font-size:0.85em;">' + failListAll + '</ul></div>';
      showToast('Playlist sync failed completely', true);
    }

    if (nameInput && failures.length === 0) nameInput.value = '';
    if (tracksInput && failures.length === 0) tracksInput.value = '';
    loadPlaylists();
  } catch (e) {
    if (resEl) resEl.innerHTML = '<span style="color:var(--error)">✗ Sync failed: ' + esc(e.message) + '</span>';
    showToast('Playlist sync failed: ' + e.message, true);
  }
}

async function transferHandoff() {
  if (!canPerformProtectedAction()) return;
  var trackInput = $('#handoff-track-id');
  var posInput = $('#handoff-position');
  var playingInput = $('#handoff-playing');
  var resEl = $('#handoff-result');
  var curStateEl = $('#handoff-current-state');

  var trackId = trackInput ? trackInput.value.trim() : '';
  var posMs = posInput ? parseInt(posInput.value, 10) || 0 : 0;
  var playing = playingInput ? playingInput.checked : false;

  if (!trackId) {
    showToast('Please enter a track ID for handoff', true);
    return;
  }

  if (resEl) resEl.innerHTML = '<span style="color:var(--text-3)">Transferring playback state to server...</span>';

  var startTime = Date.now();
  try {
    await MichiAPI.handoff({
      track_id: trackId,
      position_ms: posMs,
      playing: playing,
    });

    var readback = null;
    var trackConverged = false;
    var stateConverged = false;
    var fullConverged = false;
    var observedPos = 0;

    for (var attempt = 0; attempt < 5; attempt++) {
      readback = await MichiAPI.playbackState();
      var curId = readback.track_id || readback.track?.id;
      var curPlaying = !!(readback.playing || readback.is_playing);
      observedPos = readback.position_ms || 0;

      if (curId === trackId) {
        trackConverged = true;
        if (curPlaying === playing) {
          stateConverged = true;
          var expectedPos = playing ? (posMs + (Date.now() - startTime)) : posMs;
          var posTolerance = playing ? 2500 : 1000;
          if (Math.abs(observedPos - expectedPos) <= posTolerance) {
            fullConverged = true;
            break;
          }
        }
      }
      await new Promise(function(r) { setTimeout(r, 200); });
    }

    if (curStateEl) {
      curStateEl.textContent = JSON.stringify(readback, null, 2);
    }
    if (resEl) {
      if (fullConverged) {
        resEl.innerHTML = '<span style="color:var(--green)">✓ Playback state transferred and verified converged (track, state, position)</span>';
        showToast('Playback handoff state verified');
      } else if (stateConverged) {
        resEl.innerHTML = '<span style="color:var(--green)">✓ Track and play state verified (position syncing: ' + observedPos + 'ms vs requested ' + posMs + 'ms)</span>';
        showToast('Track handoff verified');
      } else if (trackConverged) {
        resEl.innerHTML = '<span style="color:var(--green)">✓ Track handoff verified (state synchronizing)</span>';
        showToast('Track handoff verified');
      } else {
        resEl.innerHTML = '<span style="color:var(--amber)">⚠ Handoff command dispatched (server state: ' + esc(readback?.track_id || 'idle') + ')</span>';
        showToast('Playback handoff dispatched (pending server convergence)');
      }
    }
  } catch (e) {
    if (resEl) resEl.innerHTML = '<span style="color:var(--error)">✗ Handoff failed: ' + esc(e.message) + '</span>';
    showToast('Handoff failed: ' + e.message, true);
  }
}

var devicePollingInterval = null;

function startDevicePolling() {
  if (devicePollingInterval) return;
  devicePollingInterval = setInterval(function () {
    var pane = $('#stab-devices');
    if (pane && !pane.classList.contains('hidden') && currentSection === 'settings') {
      discoverDevices(true);
    } else {
      stopDevicePolling();
    }
  }, 5000);
}

function stopDevicePolling() {
  if (devicePollingInterval) {
    clearInterval(devicePollingInterval);
    devicePollingInterval = null;
  }
}
window.startDevicePolling = startDevicePolling;
window.stopDevicePolling = stopDevicePolling;


function formatRelativeTime(isoString) {
  if (!isoString) return '';
  var dt = new Date(isoString);
  var diffSec = Math.floor((Date.now() - dt.getTime()) / 1000);
  if (isNaN(diffSec) || diffSec < 0) return '';
  if (diffSec < 60) return 'Last seen just now';
  var mins = Math.floor(diffSec / 60);
  if (mins === 1) return 'Last seen 1 min ago';
  if (mins < 60) return 'Last seen ' + mins + ' min ago';
  var hours = Math.floor(mins / 60);
  if (hours === 1) return 'Last seen 1 hour ago';
  if (hours < 24) return 'Last seen ' + hours + ' hours ago';
  var days = Math.floor(hours / 24);
  if (days === 1) return 'Last seen 1 day ago';
  return 'Last seen ' + days + ' days ago';
}
window.formatRelativeTime = formatRelativeTime;


async function discoverDevices(silent) {
  if (!canPerformProtectedAction()) return;
  var resEl = $('#discover-result');
  if (resEl && !silent && !resEl.querySelector('.device-card')) {
    resEl.innerHTML = '<div style="margin-bottom:0.5rem;color:var(--text-3);font-size:0.85rem">Refreshing Michi devices...</div>' +
      '<div class="devices-skeleton-container">' +
      '<div class="device-card device-card--skeleton"><div style="flex:1"><div class="skeleton-line skeleton-line--title"></div><div class="skeleton-line skeleton-line--meta"></div></div><div class="skeleton-line skeleton-line--action"></div></div>' +
      '<div class="device-card device-card--skeleton"><div style="flex:1"><div class="skeleton-line skeleton-line--title"></div><div class="skeleton-line skeleton-line--meta"></div></div><div class="skeleton-line skeleton-line--action"></div></div>' +
    '</div>';
  }
  try {
    var res = await MichiAPI.discoverDevices();
    if (!res || !Array.isArray(res.receivers)) {
      throw new Error("API contract violation: 'receivers' array field required in discovery response");
    }
    var devs = res.receivers;

    var badgeEl = $('#discovery-status-badge');
    var badgeTextEl = $('#discovery-status-text');
    if (badgeEl && badgeTextEl) {
      if (res.discovery) {
        if (res.discovery.active && res.discovery.interfaces_joined > 0) {
          badgeEl.className = 'discovery-status-badge discovery-status-badge--active';
          badgeTextEl.textContent = 'Discovery active';
        } else if (res.discovery.degraded || res.discovery.interfaces_joined === 0) {
          badgeEl.className = 'discovery-status-badge discovery-status-badge--degraded';
          badgeTextEl.textContent = 'Discovery degraded';
        } else {
          badgeEl.className = 'discovery-status-badge discovery-status-badge--unavailable';
          badgeTextEl.textContent = 'Discovery unavailable';
        }
      } else {
        badgeEl.className = 'discovery-status-badge discovery-status-badge--unavailable';
        badgeTextEl.textContent = 'Discovery unavailable';
      }
    }

    var updatedEl = $('#devices-last-updated');
    if (updatedEl) {
      var now = new Date();
      var hh = String(now.getHours()).padStart(2, '0');
      var mm = String(now.getMinutes()).padStart(2, '0');
      var ss = String(now.getSeconds()).padStart(2, '0');
      updatedEl.textContent = 'Updated at ' + hh + ':' + mm + ':' + ss;
    }

    loadHomeTrustInfo();
    refreshHomeRoster();

    if (resEl) {
      if (devs.length === 0) {
        resEl.dataset.cardsFingerprint = '';
        resEl.innerHTML = '<div class="empty-state devices-empty-state">' +
          '<svg class="device-empty-icon" width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
            '<rect x="4" y="2" width="16" height="20" rx="2" ry="2"/>' +
            '<circle cx="12" cy="14" r="4"/>' +
            '<line x1="12" y1="6" x2="12.01" y2="6"/>' +
          '</svg>' +
          '<h4 class="empty-state-title">No Michi Stream devices found</h4>' +
          '<p class="empty-state-desc">Michi devices appear automatically when they are connected to the same network.</p>' +
          '<button class="btn btn-primary btn-sm action-refresh-devices" onclick="discoverDevices()">Refresh Devices</button>' +
        '</div>';
      } else {
        // Ensure event delegation listener is attached once
        if (!resEl.dataset.delegationBound) {
          resEl.dataset.delegationBound = 'true';
          resEl.addEventListener('click', function (ev) {
            var authBtn = ev.target.closest ? ev.target.closest('.action-auth-device') : null;
            if (authBtn && !authBtn.disabled) {
              var id = authBtn.getAttribute('data-receiver-id');
              authenticateReceiver(id);
              return;
            }
            var revokeBtn = ev.target.closest ? ev.target.closest('.action-revoke-device') : null;
            if (revokeBtn && !revokeBtn.disabled) {
              var mid = revokeBtn.getAttribute('data-michi-id');
              revokeDevicePrompt(mid);
              return;
            }
            var diagBtn = ev.target.closest ? ev.target.closest('.action-diagnostics') : null;
            if (diagBtn && !diagBtn.disabled) {
              var id = diagBtn.getAttribute('data-receiver-id');
              openReceiverDiagnostics(id);
              return;
            }
            var outputBtn = ev.target.closest ? ev.target.closest('.action-use-output') : null;
            if (outputBtn && !outputBtn.disabled) {
              var id = outputBtn.getAttribute('data-receiver-id');
              selectOutputTarget('receiver', id);
              return;
            }
            var unpairBtn = ev.target.closest ? (ev.target.closest('.action-forget') || ev.target.closest('.action-unpair')) : null;
            if (unpairBtn && !unpairBtn.disabled) {
              var id = unpairBtn.getAttribute('data-receiver-id');
              unpairReceiver(id);
              return;
            }
          });
        }

        var streamIconSvg = '<svg class="device-icon" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="2" width="16" height="20" rx="2" ry="2"/><circle cx="12" cy="14" r="4"/><line x1="12" y1="6" x2="12.01" y2="6"/></svg>';

        var builtCards = devs.map(function (d) {
          var name = d.name || d.device_name || 'Michi Music Stream';
          var endpoint = d.base_url || d.host || (d.addresses && d.addresses[0]) || 'Endpoint unavailable';
          var presence = typeof d.presence === 'string' ? d.presence : 'offline';
          var isOnline = presence === 'verified_online';
          var isPaired = d.paired === true;
          var receiverId = d.receiver_id || d.michi_id || d.id || '';
          var stableId = d.michi_id || d.receiver_id || d.id || '';
          var typeLabel = d.device_type === 'hifi' ? 'Hi-Fi' : 'Standard';
          var qualification = d.qualification || 'unqualified';
          var isIdentityMismatch = qualification === 'identity_mismatch';

          var presenceBadgeClass = 'device-badge--offline';
          var presenceText = 'Offline';
          var statusDetailHtml = '';
          var relativeSeen = '';

          if (isIdentityMismatch) {
            presenceBadgeClass = 'device-badge--danger';
            presenceText = 'Identity Conflict';
            statusDetailHtml = '<div class="device-card__warning-text">Device identity could not be verified. Authentication and playback are disabled.</div>';
          } else if (presence === 'verified_online') {
            presenceBadgeClass = 'device-badge--verified';
            presenceText = 'Verified Online';
            if (qualification === 'qualified') {
              statusDetailHtml = '<div class="device-card__qualified-text">Michi Link · Qualified</div>';
            }
          } else if (presence === 'provisional_mdns') {
            presenceBadgeClass = 'device-badge--provisional';
            presenceText = 'Discovered · mDNS';
            statusDetailHtml = '<div class="device-card__provisional-text">Identity endpoint verified. Waiting for signed Michi Link presence.</div>';
          } else if (presence === 'degraded') {
            presenceBadgeClass = 'device-badge--warning';
            presenceText = 'Degraded';
          } else {
            presenceBadgeClass = 'device-badge--offline';
            presenceText = 'Offline';
            relativeSeen = formatRelativeTime(d.last_seen);
          }

          var relativeSeenHtml = relativeSeen ? ' · ' + esc(relativeSeen) : '';

          var isRevoked = d.revoked === true;
          var isAuthenticated = d.authenticated !== undefined ? d.authenticated === true : isPaired;
          var actionsHtml = '';

          if (isRevoked) {
            presenceBadgeClass = 'device-badge--danger';
            presenceText = 'Revoked in Home';
            actionsHtml = '<div class="device-card__actions">' +
              '<span class="device-badge device-badge--danger">Revoked</span>' +
              '<button class="btn btn-sm btn-ghost action-diagnostics" data-receiver-id="' + esc(receiverId) + '">Diagnostics</button>' +
              '<button class="btn btn-sm btn-ghost action-forget action-unpair" data-receiver-id="' + esc(receiverId) + '">Forget</button>' +
              '</div>';
          } else if (isAuthenticated) {
            if (isIdentityMismatch) {
              actionsHtml = '<div class="device-card__actions">' +
                '<span class="device-badge device-badge--danger">Identity Conflict</span>' +
                '<button class="btn btn-sm btn-primary action-use-output" data-receiver-id="' + esc(receiverId) + '" disabled title="Output blocked due to identity conflict">Use as Output</button>' +
                '<button class="btn btn-sm btn-ghost action-diagnostics" data-receiver-id="' + esc(receiverId) + '">Diagnostics</button>' +
                '<button class="btn btn-sm btn-ghost action-forget action-unpair" data-receiver-id="' + esc(receiverId) + '">Forget</button>' +
                '</div>';
            } else {
              var canUseOutput = (presence === 'verified_online') && (qualification === 'qualified');
              var badgeLabel = d.authenticated ? 'Home Member' : 'Authenticated';
              actionsHtml = '<div class="device-card__actions">' +
                '<span class="device-badge device-badge--verified">' + badgeLabel + '</span>' +
                '<button class="btn btn-sm btn-primary action-use-output" data-receiver-id="' + esc(receiverId) + '"' +
                  (canUseOutput ? '' : ' disabled title="Device must be verified online and qualified to use as output"') +
                '>Use as Output</button>' +
                '<button class="btn btn-sm btn-ghost action-diagnostics" data-receiver-id="' + esc(receiverId) + '">Diagnostics</button>' +
                (d.michi_id ? '<button class="btn btn-sm btn-ghost action-revoke-device" data-michi-id="' + esc(d.michi_id) + '">Revoke</button>' : '') +
                '<button class="btn btn-sm btn-ghost action-forget action-unpair" data-receiver-id="' + esc(receiverId) + '">Forget</button>' +
                '</div>';
            }
          } else {
            if (isIdentityMismatch) {
              actionsHtml = '<div class="device-card__actions">' +
                '<span class="device-badge device-badge--offline">Unauthenticated</span>' +
                '<button class="btn btn-sm btn-primary action-auth-device" data-receiver-id="' + esc(receiverId) + '" disabled title="Authentication blocked due to identity conflict">Authenticate</button>' +
                '<button class="btn btn-sm btn-ghost action-diagnostics" data-receiver-id="' + esc(receiverId) + '">Diagnostics</button>' +
                '<button class="btn btn-sm btn-ghost action-forget action-unpair" data-receiver-id="' + esc(receiverId) + '">Forget</button>' +
                '</div>';
            } else {
              actionsHtml = '<div class="device-card__actions">' +
                '<span class="device-badge device-badge--offline">Unauthenticated</span>' +
                '<button class="btn btn-sm btn-primary action-auth-device" data-receiver-id="' + esc(receiverId) + '" data-name="' + esc(name) + '"' +
                  (isOnline ? '' : ' disabled title="Device must be online to authenticate"') +
                '>Authenticate</button>' +
                '<button class="btn btn-sm btn-ghost action-diagnostics" data-receiver-id="' + esc(receiverId) + '">Diagnostics</button>' +
                '<button class="btn btn-sm btn-ghost action-forget action-unpair" data-receiver-id="' + esc(receiverId) + '">Forget</button>' +
                '</div>';
            }
          }

          var fingerprint = [stableId, name, endpoint, presence, qualification, isAuthenticated, d.authenticated, d.revoked, relativeSeen].join(';;');

          var html = '<div class="device-card chain-item" id="device-card-' + esc(stableId) + '" data-stable-id="' + esc(stableId) + '" data-fingerprint="' + esc(fingerprint) + '">' +
            '<div>' +
            '<div class="device-card__header">' +
            streamIconSvg +
            '<span class="device-card__title">' + esc(name) + '</span> ' +
            '<span class="device-badge ' + presenceBadgeClass + '">' + esc(presenceText) + '</span>' +
            '</div>' +
            '<div class="device-card__meta">' + esc(typeLabel) + ' · ' + esc(endpoint) + relativeSeenHtml + '</div>' +
            statusDetailHtml +
            '</div>' +
            actionsHtml +
            '</div>';

          return {
            stableId: stableId,
            fingerprint: fingerprint,
            html: html
          };
        });

        var currentFingerprints = builtCards.map(function (c) { return c.fingerprint; }).join('|||');

        // Only update DOM if card state actually changed, preventing loss of active element / focus
        if (resEl.dataset.cardsFingerprint !== currentFingerprints || !resEl.querySelector('.device-card')) {
          resEl.dataset.cardsFingerprint = currentFingerprints;

          var activeEl = document.activeElement;
          var activeId = activeEl && activeEl.getAttribute ? activeEl.getAttribute('data-receiver-id') : null;
          var isAuthActive = activeEl && activeEl.classList && activeEl.classList.contains('action-auth-device');
          var isOutputActive = activeEl && activeEl.classList && activeEl.classList.contains('action-use-output');
          var isUnpairActive = activeEl && activeEl.classList && activeEl.classList.contains('action-unpair');

          var cardsHtml = builtCards.map(function (c) { return c.html; }).join('');
          resEl.innerHTML = '<div id="devices-container" style="display:flex;flex-direction:column;gap:0.75rem">' + cardsHtml + '</div>';

          if (activeId) {
            var selector = isAuthActive ? '.action-auth-device[data-receiver-id="' + activeId + '"]' :
                           isOutputActive ? '.action-use-output[data-receiver-id="' + activeId + '"]' :
                           isUnpairActive ? '.action-unpair[data-receiver-id="' + activeId + '"]' : null;
            if (selector) {
              var btn = resEl.querySelector ? resEl.querySelector(selector) : null;
              if (btn && typeof btn.focus === 'function' && !btn.disabled) {
                try { btn.focus(); } catch (_) {}
              }
            }
          }
        }
      }
    }
    if (!silent) {
      showToast('Discovery complete');
    }
  } catch (e) {
    var badgeEl = $('#discovery-status-badge');
    var badgeTextEl = $('#discovery-status-text');
    if (badgeEl && badgeTextEl) {
      badgeEl.className = 'discovery-status-badge discovery-status-badge--unavailable';
      badgeTextEl.textContent = 'Discovery unavailable';
    }
    if (resEl) {
      resEl.dataset.cardsFingerprint = '';
      resEl.innerHTML = '<span style="color:var(--error)">✗ Discovery failed: ' + esc(e.message) + '</span>';
    }
    if (!silent) {
      showToast('Discovery failed: ' + e.message, true);
    }
  }
}
window.discoverDevices = discoverDevices;

async function unpairReceiver(receiverId) {
  if (!canPerformProtectedAction()) return;
  if (!confirm('Are you sure you want to forget this receiver from the local list?')) return;
  try {
    await MichiAPI.request('/api/v1/receivers/' + encodeURIComponent(receiverId), { method: 'DELETE' });
    showToast('Receiver removed');
    discoverDevices();
  } catch (e) {
    showToast('Failed to forget receiver: ' + e.message, true);
  }
}
window.unpairReceiver = unpairReceiver;
window.forgetReceiver = unpairReceiver;

async function selectOutputTarget(type, id) {
  try {
    await MichiAPI.request('/api/v1/playback/output', {
      method: 'PUT',
      body: { target: type, id: id }
    });
    showToast('Output selected');
  } catch (e) {
    showToast('Failed to select output: ' + e.message, true);
  }
}
window.selectOutputTarget = selectOutputTarget;

async function authenticateReceiver(id) {
  if (!canPerformProtectedAction()) return;
  try {
    showToast('Authenticating with Home Root Authority...', false);
    var res = await MichiAPI.authReceiver(id);
    showToast('Device successfully authenticated into Home!', false);
    await discoverDevices(true);
    await refreshHomeRoster();
  } catch (err) {
    showToast('Authentication failed: ' + (err.message || err), true);
  }
}
window.authenticateReceiver = authenticateReceiver;

async function revokeDevicePrompt(michiId) {
  if (!canPerformProtectedAction()) return;
  if (!confirm('Are you sure you want to revoke device ' + michiId + ' from this Home? Active sessions will be terminated.')) {
    return;
  }
  try {
    await MichiAPI.homeRevoke(michiId, 'Revoked by user via Web UI');
    showToast('Device revoked from Home', false);
    await discoverDevices(true);
    await refreshHomeRoster();
  } catch (err) {
    showToast('Revocation failed: ' + (err.message || err), true);
  }
}
window.revokeDevicePrompt = revokeDevicePrompt;

async function openReceiverDiagnostics(receiverId) {
  var overlay = $('#receiver-diagnostics-modal');
  var body = $('#rd-modal-body');
  if (!overlay || !body) return;
  body.innerHTML = '<div style="text-align:center;padding:24px 0;color:var(--text-dim)">Loading receiver telemetry & diagnostics...</div>';
  overlay.classList.remove('hidden');

  if (!body.__michi_diag_bound) {
    body.__michi_diag_bound = true;
    body.addEventListener('click', async function(ev) {
      var authBtn = ev.target.closest ? ev.target.closest('.action-diag-auth') : null;
      if (authBtn && !authBtn.disabled) {
        var rid = authBtn.getAttribute('data-receiver-id');
        if (rid) {
          authenticateReceiver(rid);
          closeReceiverDiagnosticsModal();
        }
        return;
      }
      var retryBtn = ev.target.closest ? ev.target.closest('.action-diag-retry') : null;
      if (retryBtn && !retryBtn.disabled) {
        try {
          retryBtn.disabled = true;
          var revId = retryBtn.getAttribute('data-revocation-id') || null;
          await MichiAPI.homeRetryOutbox(revId);
          showToast('Retry triggered');
          closeReceiverDiagnosticsModal();
        } catch (e) {
          showToast('Retry failed: ' + (e.message || e), true);
        } finally {
          retryBtn.disabled = false;
        }
      }
    });
  }

  try {
    var data = await MichiAPI.request('/api/v1/receivers/' + encodeURIComponent(receiverId));
    var outboxRes = null;
    var outboxError = null;
    try {
      outboxRes = await MichiAPI.homeOutbox();
    } catch (e) {
      outboxError = e.message || String(e);
    }

    var rec = data && (data.receiver || data);
    var mid = rec.michi_id || rec.device_michi_id || '';
    var outboxEntries = (outboxRes && outboxRes.outbox) ? outboxRes.outbox.filter(function(o) {
      return o.receiver_id === receiverId || (mid && o.receiver_michi_id === mid);
    }) : [];

    var renderSection = function(title, pairs) {
      var s = '<div style="margin-bottom:14px"><strong style="display:block;margin-bottom:6px;font-size:0.85rem;color:var(--text-1)">' + esc(title) + '</strong>';
      s += '<div class="panel" style="padding:4px 8px">';
      pairs.forEach(function(p) {
        s += '<div class="panel-row" style="padding:4px 0;display:flex;justify-content:space-between;border-bottom:1px solid var(--border-subtle)">' +
          '<span class="panel-label" style="color:var(--text-dim);font-size:0.8rem">' + esc(p[0]) + '</span>' +
          '<span class="panel-mono" style="word-break:break-all;font-size:0.8rem;text-align:right">' + esc(String(p[1])) + '</span></div>';
      });
      s += '</div></div>';
      return s;
    };

    var html = '';

    // Section 1: Overview
    html += renderSection('Overview', [
      ['Receiver ID', rec.receiver_id || rec.id || receiverId],
      ['Michi ID', mid || 'None'],
      ['Name', rec.name || 'Unknown'],
      ['Device Type', rec.device_type || 'Standard'],
      ['Presence State', rec.presence || (rec.online ? 'Online' : 'Offline')],
      ['Last Seen', rec.last_seen ? formatRelativeTime(rec.last_seen) : '--']
    ]);

    // Section 2: Identity & Home Trust
    html += renderSection('Identity & Home Trust', [
      ['Home ID', rec.michi_home_id || '--'],
      ['Authority Supported', rec.authority_supported ? 'Yes (v1)' : 'No'],
      ['Home Trust State', rec.revoked ? 'Revoked' : (rec.authenticated ? 'Authenticated Member' : 'Unauthenticated')],
      ['Auth Strategy', rec.authority_supported ? 'HOME_MEMBERSHIP (Michi Link V1/V2)' : 'Legacy Pair (Deprecated)']
    ]);

    // Section 3: Audio & Sessions
    html += renderSection('Audio & Sessions', [
      ['Qualification', rec.qualification || '--'],
      ['Max Sample Rate', rec.max_sample_rate ? (rec.max_sample_rate + ' Hz') : '--'],
      ['Max Bit Depth', rec.max_bit_depth ? (rec.max_bit_depth + '-bit') : '--'],
      ['Codecs', Array.isArray(rec.supported_codecs) ? rec.supported_codecs.join(', ') : '--'],
      ['Active Session', rec.active_session_id || (rec.session_active ? 'Active' : 'None')]
    ]);

    // Section 4: Revocation & Outbox
    var outboxPairs = [];
    if (outboxError) {
      outboxPairs.push(['Outbox Status', 'Error querying outbox API']);
      outboxPairs.push(['Error Detail', outboxError]);
    } else if (outboxEntries.length > 0) {
      var latest = outboxEntries[0];
      outboxPairs.push(['Outbox Status', latest.status]);
      outboxPairs.push(['Attempt Count', String(latest.attempt_count)]);
      outboxPairs.push(['Last Attempt', latest.last_attempt_at ? formatRelativeTime(latest.last_attempt_at) : '--']);
      if (latest.acknowledged_at) outboxPairs.push(['Acknowledged At', formatRelativeTime(latest.acknowledged_at)]);
      if (latest.last_error) outboxPairs.push(['Last Error', latest.last_error]);
    } else {
      outboxPairs.push(['Outbox Status', rec.revoked ? 'Local Only' : 'Clean (No pending tasks)']);
    }
    html += renderSection('Revocation Outbox', outboxPairs);

    // Section 5: Diagnostic Actions
    html += '<div style="margin-top:12px;display:flex;gap:8px;justify-content:flex-end">';
    if (!rec.revoked && !rec.authenticated) {
      html += '<button type="button" class="btn btn-sm btn-primary action-diag-auth" data-receiver-id="' + esc(receiverId) + '">Authenticate Now</button>';
    }
    var failedEntry = outboxEntries.find(function(o) { return o.status === 'failed'; });
    if (failedEntry) {
      var revIdAttr = failedEntry.revocation_id ? ' data-revocation-id="' + esc(failedEntry.revocation_id) + '"' : '';
      html += '<button type="button" class="btn btn-sm btn-ghost action-diag-retry"' + revIdAttr + '>Retry Sync</button>';
    }
    html += '</div>';

    body.innerHTML = html;
  } catch (err) {
    body.innerHTML = '<div class="alert alert-danger" style="margin-top:8px">Failed to load diagnostics: ' + esc(err.message || String(err)) + '</div>';
  }
}
window.openReceiverDiagnostics = openReceiverDiagnostics;

function closeReceiverDiagnosticsModal() {
  var overlay = $('#receiver-diagnostics-modal');
  if (overlay) overlay.classList.add('hidden');
}
window.closeReceiverDiagnosticsModal = closeReceiverDiagnosticsModal;

async function loadHomeTrustInfo() {
  var badgeEl = $('#home-trust-badge');
  try {
    var info = await MichiAPI.homeInfo();
    var hidEl = $('#home-id-val');
    var hpkEl = $('#home-root-pk-val');
    var hroleEl = $('#home-server-role-val');
    if (hidEl) hidEl.textContent = info.home_id || '--';
    if (hpkEl) hpkEl.textContent = info.root_authority_public_key || '--';
    if (hroleEl) {
      var roles = (info.server_membership && info.server_membership.roles) ? info.server_membership.roles.join(', ') : 'Server';
      hroleEl.textContent = roles;
    }
    if (badgeEl) {
      if (info && info.trust_state === 'recovery_required') {
        badgeEl.className = 'badge badge-danger';
        badgeEl.textContent = 'Trust Recovery Required';
      } else if (info && info.trust_state === 'degraded') {
        badgeEl.className = 'badge badge-warning';
        badgeEl.textContent = 'Trust Degraded';
      } else if (info && info.home_id && info.root_authority_public_key) {
        badgeEl.className = 'badge badge-success';
        badgeEl.textContent = 'Root Authority Active';
      } else if (info && (info.home_id || info.root_authority_public_key)) {
        badgeEl.className = 'badge badge-warning';
        badgeEl.textContent = 'Authority Misconfigured';
      } else {
        badgeEl.className = 'badge badge-warning';
        badgeEl.textContent = 'Authority Initializing';
      }
    }
  } catch (err) {
    console.warn('Failed to load Home Trust info:', err);
    if (badgeEl) {
      badgeEl.className = 'badge badge-danger';
      badgeEl.textContent = 'Authority Unavailable';
    }
  }
}
window.loadHomeTrustInfo = loadHomeTrustInfo;

async function refreshHomeRoster() {
  var targets = [$('#home-roster-list'), $('#michilink-home-roster-list')].filter(Boolean);
  if (targets.length === 0) return;
  targets.forEach(function (listEl) {
    if (!listEl.__michi_revoke_bound) {
      listEl.__michi_revoke_bound = true;
      listEl.addEventListener('click', async function (ev) {
        var revokeBtn = ev.target.closest ? ev.target.closest('.action-revoke-device') : null;
        if (revokeBtn && !revokeBtn.disabled) {
          var mid = revokeBtn.getAttribute('data-michi-id');
          if (mid) {
            revokeDevicePrompt(mid);
          }
          return;
        }
        var retryBtn = ev.target.closest ? ev.target.closest('.action-retry-outbox') : null;
        if (retryBtn && !retryBtn.disabled) {
          try {
            retryBtn.disabled = true;
            var specificRevId = retryBtn.getAttribute('data-revocation-id') || null;
            await MichiAPI.homeRetryOutbox(specificRevId);
            showToast('Revocation sync retried');
            await refreshHomeRoster();
          } catch (e) {
            showToast('Retry failed: ' + (e.message || e), true);
          } finally {
            retryBtn.disabled = false;
          }
        }
      });
    }
  });
  var setAllTargetsHtml = function (htmlStr) {
    targets.forEach(function (el) { el.innerHTML = htmlStr; });
  };
  try {
    var rosterRes = await MichiAPI.homeRoster();
    var revocationsRes = await MichiAPI.homeRevocations();
    var outboxRes = null;
    var outboxError = null;
    try {
      outboxRes = await MichiAPI.homeOutbox();
    } catch (e) {
      outboxError = e.message || String(e);
    }
    var devices = rosterRes.devices || [];
    var revocations = revocationsRes.revocations || [];
    var outbox = (outboxRes && outboxRes.outbox) || [];
    var revokedIds = new Set(revocations.map(function (r) { return r.revoked_device_michi_id; }));

    if (devices.length === 0) {
      setAllTargetsHtml('<div style="color:var(--text-3);font-size:0.85rem">No devices currently registered in this home roster.</div>');
      return;
    }

    var hasFailedOutbox = outbox.some(function (o) { return o.status === 'failed'; });
    var retryHeaderBtn = hasFailedOutbox
      ? '<button type="button" class="btn btn-sm btn-ghost action-retry-outbox" style="margin-left:8px;font-size:0.75rem">Retry Pending Delivery</button>'
      : '';

    var html = (retryHeaderBtn ? '<div style="text-align:right;margin-bottom:8px">' + retryHeaderBtn + '</div>' : '') +
      '<table class="table" style="width:100%;font-size:0.85rem">' +
      '<thead><tr><th scope="col">Device</th><th scope="col">Michi ID</th><th scope="col">Status</th><th scope="col">Outbox Delivery</th><th scope="col">Action</th></tr></thead><tbody>';
    devices.forEach(function (d) {
      var mid = d.device_michi_id || d.michi_id || d.receiver_id || '';
      var isRev = d.revoked || (mid && revokedIds.has(mid));
      var presenceState = d.presence_state || (isRev ? 'revoked' : (d.online ? 'online' : 'offline'));
      var statusBadge = '';
      if (isRev) {
        statusBadge = '<span class="device-badge device-badge--danger">Revoked</span>';
      } else {
        var presenceBadge = presenceState === 'online'
          ? '<span class="device-badge device-badge--verified">Online</span>'
          : '<span class="device-badge device-badge--muted">Offline</span>';
        var authBadge = d.authenticated
          ? '<span class="device-badge device-badge--verified">Authenticated</span>'
          : '<span class="device-badge device-badge--warning">Authorized (Enrolled)</span>';
        statusBadge = presenceBadge + ' ' + authBadge;
      }

      var outboxBadge = '<span style="color:var(--text-3)">--</span>';
      if (d.outbox_status) {
        if (d.outbox_status === 'acknowledged') {
          outboxBadge = '<span class="device-badge device-badge--verified" title="Delivered at ' + esc(d.last_revocation_ack || '') + '">Synchronized</span>';
        } else if (d.outbox_status === 'failed') {
          outboxBadge = '<span class="device-badge device-badge--danger" title="' + esc(d.last_revocation_error || 'Delivery failed') + '">Distribution Failed</span>';
        } else {
          outboxBadge = '<span class="device-badge device-badge--warning">Distribution Pending</span>';
        }
      }

      var actionBtn = '';
      if (isRev) {
        if (d.outbox_status === 'failed') {
          var matchedOutbox = outbox.find(function (o) { return o.receiver_michi_id === mid || o.receiver_id === (d.receiver_id || mid); });
          var revIdAttr = (matchedOutbox && matchedOutbox.revocation_id) ? ' data-revocation-id="' + esc(matchedOutbox.revocation_id) + '"' : '';
          actionBtn = '<button type="button" class="btn btn-sm btn-ghost action-retry-outbox"' + revIdAttr + ' style="font-size:0.75rem">Retry Sync</button>';
        } else {
          actionBtn = '<span style="color:var(--text-3)">Revoked</span>';
        }
      } else {
        actionBtn = '<button type="button" class="btn btn-sm btn-ghost action-revoke-device" data-michi-id="' + esc(mid) + '">Revoke</button>';
      }

      html += '<tr>' +
        '<td><strong>' + esc(d.name || d.receiver_id || 'Unknown') + '</strong></td>' +
        '<td class="panel-mono text-sm">' + esc(mid) + '</td>' +
        '<td>' + statusBadge + '</td>' +
        '<td>' + outboxBadge + '</td>' +
        '<td>' + actionBtn + '</td>' +
        '</tr>';
    });
    html += '</tbody></table>';
    setAllTargetsHtml(html);
  } catch (err) {
    setAllTargetsHtml('<div style="color:var(--danger);font-size:0.85rem">Error loading roster: ' + esc(err.message || err) + '</div>');
  }
}
window.refreshHomeRoster = refreshHomeRoster;


// ── Settings ─────────────────────────────────────────────────────
const SETTINGS_TAB_ALIASES = {
  overview: 'overview',
  general: 'general',
  library: 'library',
  streaming: 'streaming',
  devices: 'devices',
  integrations: 'integrations',
  maintenance: 'maintenance',
  advanced: 'advanced',
  // Legacy aliases
  diagnostics: 'advanced',
  jobs: 'advanced',
  network: 'advanced',
  sync: 'library',
  audio: 'integrations',
  webhook: 'integrations',
  receivers: 'devices',
  handoff: 'streaming',
  backup: 'maintenance',
  updates: 'maintenance'
};

function switchSettingsTab(tab) {
  var target = SETTINGS_TAB_ALIASES[tab] || tab || 'overview';

  // 1. Update rail navigation items (both legacy .tab[data-stab] and .settings-rail-item)
  $$('.tab[data-stab], .settings-rail-item[data-stab]').forEach(function (b) {
    var isTarget = b.getAttribute('data-stab') === target;
    b.classList.toggle('active', isTarget);
    b.setAttribute('aria-selected', isTarget ? 'true' : 'false');
    b.setAttribute('tabindex', isTarget ? '0' : '-1');
  });

  // 2. Sync mobile select dropdown if present
  var mobSel = $('#settings-rail-mobile');
  if (mobSel && mobSel.value !== target) {
    mobSel.value = target;
  }

  // 3. Toggle content panels
  $$('[id^="stab-"]').forEach(function (t) {
    t.classList.add('hidden');
    t.setAttribute('aria-hidden', 'true');
  });
  var pane = $('#stab-' + target);
  if (pane) {
    pane.classList.remove('hidden');
    pane.setAttribute('aria-hidden', 'false');
  }

  // 4. Trigger target-specific loaders
  if (target === 'advanced') {
    loadDiagnostics();
    loadJobs();
    stopDevicePolling();
  } else if (target === 'integrations') {
    loadIntegrations();
    stopDevicePolling();
  } else if (target === 'devices') {
    loadRoomGroups();
    discoverDevices();
    startDevicePolling();
  } else {
    stopDevicePolling();
    if (target === 'maintenance') {
      checkUpdateStatus();
    }
  }
}

async function getCanonicalServerVersion() {
  if (State.serverInfo && State.serverInfo.version) {
    return State.serverInfo.version;
  }
  try {
    var info = await MichiAPI.serverInfo();
    State.serverInfo = info;
    return (info && info.version) ? info.version : 'Unavailable';
  } catch (e) {
    return 'Unavailable';
  }
}
window.getCanonicalServerVersion = getCanonicalServerVersion;

async function loadSettings() {
  if (AuthSession.state !== 'authenticated') return;
  try {
    var s = await MichiAPI.settings();
    if (!$('#settings-port')) return;
    $('#settings-port').textContent = s.port;
    var canonicalVersion = await getCanonicalServerVersion();
    if ($('#settings-version')) $('#settings-version').textContent = canonicalVersion;
    if ($('#settings-commit')) $('#settings-commit').textContent = s.commit ? s.commit.slice(0, 10) : 'unknown';
    if ($('#settings-platform')) $('#settings-platform').textContent = s.deployment_platform || 'generic';
    if ($('#update-current-version')) $('#update-current-version').textContent = canonicalVersion;
    if ($('#settings-ffmpeg')) $('#settings-ffmpeg').innerHTML = renderTruthfulBadge(s.ffmpeg_available, 'Available', 'Not found', 'Unavailable');
    if ($('#settings-ffmpeg-avail')) $('#settings-ffmpeg-avail').innerHTML = renderTruthfulBadge(s.ffmpeg_available, 'Available', 'Not found', 'Unavailable');
    setTruthfulSelect($('#settings-resource-profile'), s.resource_profile);
    setTruthfulSelect($('#settings-stream-profile'), s.stream_profile);
    setTruthfulSelect($('#settings-format-policy'), s.format_policy);
    setTruthfulNumberInput($('#settings-job-max-concurrent'), s.job_max_concurrent);
    setTruthfulSelect($('#settings-max-remote-bitrate'), s.max_remote_bitrate);
    setTruthfulBooleanSelect($('#settings-scrobble-toggle'), s.scrobble_enabled);
    setTruthfulTextInput($('#settings-sync-name-input'), s.sync_name);
    setTruthfulBooleanSelect($('#settings-remote-sync'), s.remote_sync);
    setTruthfulBooleanSelect($('#settings-auto-backup'), s.auto_backup_enabled);
    setTruthfulNumberInput($('#settings-backup-max-keep'), s.backup_max_keep);
    setTruthfulNumberInput($('#settings-reconnect-delay-max'), s.reconnect_delay_max);
    setTruthfulBooleanSelect($('#settings-dev-mode-select'), s.dev_mode);
    setTruthfulBooleanSelect($('#settings-cover-art'), s.cover_art_enabled);
    setTruthfulBooleanSelect($('#settings-sidebar-collapsed'), s.sidebar_collapsed);

    // Apply real consumer effect for cover art and sidebar only if boolean provided
    if (typeof s.cover_art_enabled === 'boolean') {
      applyCoverArtPreference(s.cover_art_enabled);
    }
    if (typeof s.sidebar_collapsed === 'boolean') {
      applySidebarPreference(s.sidebar_collapsed);
    }

    // Apply server canonical theme and language if not overridden manually in this browser
    if (s.theme && !localStorage.getItem('michi_theme_manual')) {
      setTheme(s.theme, false);
    }
    if (s.language && !localStorage.getItem('michi_lang_manual')) {
      loadI18n(s.language);
      if ($('#lang-select')) $('#lang-select').value = s.language;
    }

    // Dynamic Watcher Status with honest fail-closed fallback
    var watcherEl = $('#settings-watcher-status');
    if (watcherEl) {
      try {
        var modRes = await MichiAPI.modules();
        var scanMod = (modRes.modules || []).find(function(m) { return m.name === 'scan'; });
        if (!scanMod) {
          watcherEl.className = 'badge disabled';
          watcherEl.textContent = '⚠ Status Unavailable';
        } else if (!scanMod.enabled) {
          watcherEl.className = 'badge disabled';
          watcherEl.textContent = '○ Paused';
        } else {
          watcherEl.className = 'badge stable';
          watcherEl.textContent = '● Active';
        }
      } catch (e) {
        watcherEl.className = 'badge disabled';
        watcherEl.textContent = '⚠ Status Unavailable';
      }
    }

    renderSyncPeers(s.sync_peers || []);

    if ($('#settings-music-paths')) $('#settings-music-paths').textContent = (s.music_paths || []).join('\n') || 'No paths configured';
    if ($('#settings-sync-name')) $('#settings-sync-name').textContent = renderTruthfulText(s.sync_name, '--');
    if ($('#settings-cors')) $('#settings-cors').textContent = renderTruthfulText(s.cors_origin, 'Restrictive (default)');
    if ($('#settings-auth')) $('#settings-auth').innerHTML = renderTruthfulBadge(s.auth_enabled, 'Enabled', 'Disabled', 'Unavailable');
    if ($('#settings-dev-mode')) $('#settings-dev-mode').innerHTML = renderTruthfulBadge(s.dev_mode, 'On', 'Off', 'Unavailable');
    if ($('#settings-scrobble')) $('#settings-scrobble').innerHTML = renderTruthfulBadge(s.scrobble_enabled, 'Enabled', 'Disabled', 'Unavailable');
    updateScrobbleStatusUI();

    var scanWorkers = renderTruthfulNumber(s.effective_scan_workers, 'worker(s)', 'Unavailable');
    var maxTc = renderTruthfulNumber(s.effective_transcode_workers, 'simultaneous', 'Unavailable');
    var dbPool = renderTruthfulNumber(s.effective_db_pool, 'connections', 'Unavailable');
    if ($('#settings-scan-concurrency')) $('#settings-scan-concurrency').textContent = scanWorkers;
    if ($('#settings-max-transcodes')) $('#settings-max-transcodes').textContent = maxTc;
    if ($('#settings-db-pool')) $('#settings-db-pool').textContent = dbPool;

    // Show environment overrides indicators and lock inputs if overridden
    var src = s.effective_sources || {};
    var controlMap = {
      'resource_profile': '#settings-resource-profile',
      'stream_profile': '#settings-stream-profile',
      'format_policy': '#settings-format-policy',
      'job_max_concurrent': '#settings-job-max-concurrent',
      'max_remote_bitrate': '#settings-max-remote-bitrate',
      'remote_sync': '#settings-remote-sync',
      'auto_backup_enabled': '#settings-auto-backup',
      'backup_max_keep': '#settings-backup-max-keep',
      'reconnect_delay_max': '#settings-reconnect-delay-max',
      'dev_mode': '#settings-dev-mode-select',
      'scrobble_enabled': '#settings-scrobble-toggle',
      'sync_name': '#settings-sync-name-input',
      'cover_art_enabled': '#settings-cover-art',
      'sidebar_collapsed': '#settings-sidebar-collapsed'
    };

    Object.keys(controlMap).forEach(function(field) {
      var el = $(controlMap[field]);
      if (el) {
        if (el.dataset.truthState === 'unknown') {
          el.disabled = true;
          el.style.opacity = '0.65';
          el.style.cursor = 'not-allowed';
          el.title = src[field] === 'environment'
            ? '🔒 Controlled by environment variable (MICHI_' + field.toUpperCase() + ') — Value unavailable'
            : 'Unavailable';
        } else if (src[field] === 'environment') {
          el.disabled = true;
          el.title = '🔒 Controlled by environment variable (MICHI_' + field.toUpperCase() + ')';
          el.style.opacity = '0.65';
          el.style.cursor = 'not-allowed';
        } else {
          el.disabled = false;
          el.title = '';
          el.style.opacity = '1.0';
          el.style.cursor = 'default';
        }
      }
    });

    if (s.restart_required) {
      var pendingList = s.pending_restart_fields && s.pending_restart_fields.length > 0
        ? ' (' + s.pending_restart_fields.join(', ') + ')'
        : '';
      renderRestartBanner(pendingList);
    } else {
      var banner = $('#settings-restart-banner');
      if (banner) banner.remove();
      localStorage.removeItem('michi_restart_required');
    }
  } catch (e) {
    console.warn('settings:', e.message);
    showToast(t('settings.unable_load') || 'Unable to load settings from server', true);
  }
}

function applyCoverArtPreference(enabled) {
  if (document.documentElement) document.documentElement.setAttribute('data-cover-art', enabled ? 'true' : 'false');
  if (document.body) {
    if (!enabled) {
      document.body.classList.add('hide-cover-art');
    } else {
      document.body.classList.remove('hide-cover-art');
    }
  }
}

function applySidebarPreference(collapsed) {
  if (document.documentElement) document.documentElement.setAttribute('data-sidebar-collapsed', collapsed ? 'true' : 'false');
  var sidebar = $('#sidebar') || $('.sidebar');
  if (sidebar) {
    if (collapsed) {
      sidebar.classList.add('collapsed');
    } else {
      sidebar.classList.remove('collapsed');
    }
  }
  if (document.body) document.body.classList.toggle('sidebar-collapsed', !!collapsed);
}

window.applyCoverArtPreference = applyCoverArtPreference;
window.applySidebarPreference = applySidebarPreference;

async function updateScrobbleStatusUI() {
  try {
    var status = await MichiAPI.getScrobbleStatus();
    var lbEl = $('#settings-lb-status');
    var lbDiscBtn = $('#settings-lb-disconnect');
    if (lbEl) {
      if (status.listenbrainz_managed_by === 'environment') {
        lbEl.className = 'badge info';
        lbEl.textContent = status.listenbrainz_ready ? 'Ready (Managed by environment)' : 'Configured via environment';
        if (lbDiscBtn) lbDiscBtn.disabled = true;
      } else if (status.listenbrainz_ready) {
        lbEl.className = 'badge stable';
        lbEl.textContent = 'Ready';
        if (lbDiscBtn) lbDiscBtn.disabled = !status.listenbrainz_configured;
      } else if (status.listenbrainz_configured) {
        lbEl.className = 'badge warning';
        lbEl.textContent = 'Configured (Scrobbling Disabled)';
        if (lbDiscBtn) lbDiscBtn.disabled = false;
      } else {
        lbEl.className = 'badge disabled';
        lbEl.textContent = 'Not Configured';
        if (lbDiscBtn) lbDiscBtn.disabled = true;
      }
    }
    var lfmEl = $('#settings-lfm-status');
    var lfmDiscBtn = $('#settings-lfm-disconnect');
    if (lfmEl) {
      if (status.lastfm_managed_by === 'environment') {
        lfmEl.className = 'badge info';
        lfmEl.textContent = status.lastfm_ready ? 'Ready (Beta, Managed by environment)' : 'Configured via environment';
        if (lfmDiscBtn) lfmDiscBtn.disabled = true;
      } else if (status.lastfm_ready) {
        lfmEl.className = 'badge stable';
        lfmEl.textContent = 'Ready (Beta)';
        if (lfmDiscBtn) lfmDiscBtn.disabled = !status.lastfm_configured;
      } else if (status.lastfm_configured) {
        lfmEl.className = 'badge warning';
        lfmEl.textContent = 'Configured (Missing Server Secret or Scrobbling Disabled)';
        if (lfmDiscBtn) lfmDiscBtn.disabled = false;
      } else {
        lfmEl.className = 'badge disabled';
        lfmEl.textContent = 'Not Configured';
        if (lfmDiscBtn) lfmDiscBtn.disabled = true;
      }
    }
  } catch (err) {
    console.warn('Failed to load scrobble status:', err);
  }
}

async function saveListenBrainzToken() {
  if (!canPerformProtectedAction()) return;
  var input = $('#settings-lb-token');
  var resultEl = $('#settings-lb-result');
  if (!input || !resultEl) return;
  var token = input.value.trim();
  if (!token) {
    showToast('Please enter a ListenBrainz token', true);
    return;
  }
  resultEl.textContent = 'Validating token with ListenBrainz...';
  try {
    await MichiAPI.setListenBrainz(token);
    input.value = '';
    resultEl.textContent = 'Token saved and validated successfully!';
    showToast('ListenBrainz configured successfully', false);
    updateScrobbleStatusUI();
  } catch (err) {
    resultEl.textContent = 'Validation error: ' + (err.message || err);
    showToast('ListenBrainz validation failed: ' + (err.message || err), true);
  }
}

async function saveLastFmToken() {
  if (!canPerformProtectedAction()) return;
  var input = $('#settings-lfm-token');
  var resultEl = $('#settings-lfm-result');
  if (!input || !resultEl) return;
  var token = input.value.trim();
  if (!token) {
    showToast('Please enter a Last.fm session key', true);
    return;
  }
  resultEl.textContent = 'Saving session key...';
  try {
    await MichiAPI.setLastFm(token);
    input.value = '';
    resultEl.textContent = 'Last.fm session key saved successfully!';
    showToast('Last.fm configured (Beta)', false);
    updateScrobbleStatusUI();
  } catch (err) {
    resultEl.textContent = 'Error: ' + (err.message || err);
    showToast('Failed to save Last.fm key: ' + (err.message || err), true);
  }
}

async function disconnectListenBrainz() {
  if (!canPerformProtectedAction()) return;
  var resultEl = $('#settings-lb-result');
  if (resultEl) resultEl.textContent = 'Disconnecting ListenBrainz...';
  try {
    await MichiAPI.disconnectListenBrainz();
    var input = $('#settings-lb-token');
    if (input) input.value = '';
    if (resultEl) resultEl.textContent = 'ListenBrainz disconnected.';
    showToast('ListenBrainz disconnected', false);
    updateScrobbleStatusUI();
  } catch (err) {
    if (resultEl) resultEl.textContent = 'Error: ' + (err.message || err);
    showToast('Failed to disconnect ListenBrainz: ' + (err.message || err), true);
  }
}

async function testListenBrainz() {
  if (!canPerformProtectedAction()) return;
  var resultEl = $('#settings-lb-result');
  if (resultEl) resultEl.textContent = 'Testing ListenBrainz connection...';
  try {
    await MichiAPI.testListenBrainz();
    if (resultEl) resultEl.textContent = 'ListenBrainz connection test successful!';
    showToast('ListenBrainz connection OK', false);
    updateScrobbleStatusUI();
  } catch (err) {
    if (resultEl) resultEl.textContent = 'Test failed: ' + (err.message || err);
    showToast('ListenBrainz test failed: ' + (err.message || err), true);
  }
}

async function disconnectLastFm() {
  if (!canPerformProtectedAction()) return;
  var resultEl = $('#settings-lfm-result');
  if (resultEl) resultEl.textContent = 'Disconnecting Last.fm...';
  try {
    await MichiAPI.disconnectLastFm();
    var input = $('#settings-lfm-token');
    if (input) input.value = '';
    if (resultEl) resultEl.textContent = 'Last.fm disconnected.';
    showToast('Last.fm disconnected', false);
    updateScrobbleStatusUI();
  } catch (err) {
    if (resultEl) resultEl.textContent = 'Error: ' + (err.message || err);
    showToast('Failed to disconnect Last.fm: ' + (err.message || err), true);
  }
}

async function testLastFm() {
  if (!canPerformProtectedAction()) return;
  var resultEl = $('#settings-lfm-result');
  if (resultEl) resultEl.textContent = 'Testing Last.fm connection...';
  try {
    await MichiAPI.testLastFm();
    if (resultEl) resultEl.textContent = 'Last.fm connection test successful!';
    showToast('Last.fm connection OK', false);
    updateScrobbleStatusUI();
  } catch (err) {
    if (resultEl) resultEl.textContent = 'Test failed: ' + (err.message || err);
    showToast('Last.fm test failed: ' + (err.message || err), true);
  }
}

window.updateScrobbleStatusUI = updateScrobbleStatusUI;
window.saveListenBrainzToken = saveListenBrainzToken;
window.disconnectListenBrainz = disconnectListenBrainz;
window.testListenBrainz = testListenBrainz;
window.saveLastFmToken = saveLastFmToken;
window.disconnectLastFm = disconnectLastFm;
window.testLastFm = testLastFm;

function renderRestartBanner(fieldsStr) {
  var banner = $('#settings-restart-banner');
  if (!banner) {
    var target = $('#page-settings .hero') || $('#page-settings');
    if (target) {
      var div = document.createElement('div');
      div.id = 'settings-restart-banner';
      div.className = 'panel';
      div.style.backgroundColor = 'rgba(234, 179, 8, 0.15)';
      div.style.borderColor = 'rgba(234, 179, 8, 0.4)';
      div.style.color = '#fef08a';
      div.style.padding = '12px 16px';
      div.style.margin = '12px 0';
      div.style.borderRadius = '8px';
      div.style.fontWeight = '500';
      div.innerHTML = '⚠ <strong>Restart Required:</strong> Settings have been saved to disk, but require a server restart to take effect' + (fieldsStr || '') + '.';
      target.appendChild(div);
    }
  }
}

async function saveSetting(key, value) {
  if (!canPerformProtectedAction()) {
    return;
  }
  var body = {};
  body[key] = value;
  try {
    var res = await MichiAPI.updateSettings(body);
    if (key === 'cover_art_enabled') {
      applyCoverArtPreference(value);
    } else if (key === 'sidebar_collapsed') {
      applySidebarPreference(value);
    }
    if (res && res.restart_required) {
      var pStr = res.pending_restart_fields && res.pending_restart_fields.length > 0
        ? ' (' + res.pending_restart_fields.join(', ') + ')'
        : '';
      renderRestartBanner(pStr);
      showToast('Settings saved. ⚠ Server restart required.');
    } else {
      showToast(t('toast.updated'));
    }
    loadSettings();
  } catch (e) { showToast(e.message, true); }
}

var _currentPeers = [];
function renderSyncPeers(peers) {
  _currentPeers = peers || [];
  var list = $('#settings-peers-list');
  if (!list) return;
  if (_currentPeers.length === 0) {
    list.innerHTML = '<span style="color:var(--text-dim);font-size:.78rem">No sync peers configured</span>';
    return;
  }
  list.innerHTML = _currentPeers.map(function(peer, idx) {
    return '<div style="display:flex;align-items:center;justify-content:space-between;background:var(--bg-3);padding:4px 8px;border-radius:4px;font-family:var(--font-mono);font-size:.75rem">' +
      '<span>' + esc(peer) + '</span>' +
      '<button class="btn btn-ghost btn-sm" type="button" onclick="removeSyncPeer(' + idx + ')" style="color:var(--error);padding:2px 6px">Remove</button>' +
      '</div>';
  }).join('');
}

async function addSyncPeer() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var input = $('#settings-new-peer');
  var val = input ? input.value.trim() : '';
  if (!val) return;
  if (_currentPeers.includes(val)) {
    showToast('Peer already configured', true);
    return;
  }
  var updated = _currentPeers.concat([val]);
  if (input) input.value = '';
  await saveSetting('sync_peers', updated);
}

async function removeSyncPeer(idx) {
  if (!canPerformProtectedAction()) {
    return;
  }
  if (idx < 0 || idx >= _currentPeers.length) return;
  var updated = _currentPeers.filter(function(_, i) { return i !== idx; });
  await saveSetting('sync_peers', updated);
}

// ── Webhooks ─────────────────────────────────────────────────────
async function setWebhook() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var url = $('#webhook-url')?.value.trim();
  if (!url) { showToast(t('error.please_enter_url'), true); return; }
  try {
    await MichiAPI.setWebhook(url);
    var el = $('#webhook-status');
    if (el) el.innerHTML = '<span style="color:var(--online)">✓ Webhook set</span>';
    showToast(t('toast.webhook_configured'));
  } catch (e) { showToast(e.message, true); }
}

async function testWebhook() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var el = $('#webhook-status');
  if (el) el.innerHTML = '<span style="color:var(--text-dim)">Testing webhook...</span>';
  try {
    var resp = await MichiAPI.testWebhook();
    if (resp && (resp.status === 'success' || (resp.status_code >= 200 && resp.status_code < 300))) {
      var code = resp.status_code || 200;
      var elapsed = resp.elapsed_ms !== undefined ? ' (' + resp.elapsed_ms + 'ms)' : '';
      var msg = '✓ HTTP ' + code + elapsed;
      if (el) el.innerHTML = '<span style="color:var(--online)">' + msg + '</span>';
      showToast('Webhook test passed: HTTP ' + code);
    } else {
      if (el) el.innerHTML = '<span style="color:var(--error)">✗ Webhook returned non-success response</span>';
      showToast('Webhook test returned unexpected response', true);
    }
  } catch (e) {
    if (el) el.innerHTML = '<span style="color:var(--error)">✗ ' + esc(e.message) + '</span>';
    showToast('Webhook test failed: ' + e.message, true);
  }
}

async function deleteWebhook() {
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    await MichiAPI.deleteWebhook();
    var el = $('#webhook-status');
    if (el) el.innerHTML = '<span style="color:var(--text-dim)">Webhook cleared</span>';
    $('#webhook-url').value = '';
    showToast(t('toast.webhook_removed'));
  } catch (e) { showToast(e.message, true); }
}

// ── Backup, Diagnostics, Jobs, Integrations ───────────────────────
async function createSnapshot() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var el = $('#snapshot-result');
  if (el) el.innerHTML = '<span style="color:var(--text-dim)">Creating library statistics snapshot...</span>';
  try {
    var resp = await MichiAPI.backupSnapshot();
    if (el) {
      var s = resp.snapshot || {};
      var st = s.stats || {};
      el.innerHTML = '<span style="color:var(--online)">✓ Snapshot recorded: ' +
        (st.tracks || 0) + ' tracks, ' +
        (st.albums || 0) + ' albums, ' +
        (st.artists || 0) + ' artists</span>';
    }
    showToast(t('toast.snapshot_created'));
  } catch (e) {
    if (el) el.innerHTML = '<span style="color:var(--error)">Failed: ' + esc(e.message) + '</span>';
    showToast(e.message, true);
  }
}

function downloadBackup() {
  if (!canPerformProtectedAction()) {
    return;
  }
  window.open('/api/v1/backup/download', '_blank');
}

async function restoreBackup() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var fileInput = $('#backup-restore-file');
  var resEl = $('#backup-restore-result');

  if (!fileInput || !fileInput.files || fileInput.files.length === 0) {
    showToast('Please select a backup JSON file to restore', true);
    return;
  }
  var file = fileInput.files[0];
  if (resEl) resEl.innerHTML = '<span style="color:var(--text-dim)">Reading backup file ' + esc(file.name) + '...</span>';

  try {
    var text = await file.text();
    var payload = JSON.parse(text);

    if (!payload || typeof payload !== 'object') {
      throw new Error('Invalid JSON structure in backup file');
    }

    var tracksCount = (payload.tracks || []).length;
    var playlistsCount = (payload.playlists || []).length;
    var starredCount = (payload.starred_tracks || []).length;
    var historyCount = (payload.play_history || []).length;

    var confirmed = window.confirm(
      'Restore Database Backup Preflight:\n\n' +
      '• Playlists: ' + playlistsCount + '\n' +
      '• Starred Favorites: ' + starredCount + '\n' +
      '• Play History: ' + historyCount + '\n' +
      '• Track References: ' + tracksCount + '\n\n' +
      'WARNING: Restoring will overwrite existing playlists and metadata on server.\n' +
      'Do you wish to proceed with force restore?'
    );

    if (!confirmed) {
      if (resEl) resEl.innerHTML = '<span style="color:var(--text-dim)">Restore cancelled by user</span>';
      return;
    }

    // Explicitly send force=true so server does not reject with 409 RESTORE_REQUIRES_FORCE
    payload.force = true;

    if (resEl) resEl.innerHTML = '<span style="color:var(--text-dim)">Applying restore payload (force=true)...</span>';
    var resp = await MichiAPI.restoreBackup(payload);

    if (resEl) {
      resEl.innerHTML = '<div style="color:var(--online)"><strong>✓ Restore completed successfully!</strong><br>' +
        'Restored: ' + (resp.playlists || 0) + ' playlists, ' +
        (resp.starred || 0) + ' favorites, ' +
        (resp.history || 0) + ' history entries.</div>';
    }
    showToast('Backup restored successfully');
    fileInput.value = '';
    loadPlaylists();
  } catch (e) {
    if (resEl) resEl.innerHTML = '<span style="color:var(--error)">✗ Restore failed: ' + esc(e.message) + '</span>';
    showToast('Restore failed: ' + e.message, true);
  }
}

async function loadDiagnostics() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var statusEl = $('#diag-status');
  var ffmpegEl = $('#diag-ffmpeg');
  var transEl = $('#diag-transcodes');
  var poolEl = $('#diag-db-pool');
  var capsEl = $('#diag-caps-list');

  try {
    var diag = await MichiAPI.diagnostics();
    var settings = await MichiAPI.settings();

    if (statusEl) {
      var isOk = diag.healthy && !diag.degraded;
      statusEl.textContent = isOk ? 'Healthy' : (diag.degraded ? 'Degraded' : 'Unhealthy');
      statusEl.className = isOk ? 'badge stable' : 'badge disabled';
    }
    if (ffmpegEl) {
      if (typeof settings.ffmpeg_available !== 'boolean') {
        ffmpegEl.textContent = 'Status Unavailable';
      } else {
        ffmpegEl.textContent = settings.ffmpeg_available ? 'Available (Transcoding ready)' : 'Unavailable (Direct play only)';
      }
    }
    if (transEl) transEl.textContent = (settings.effective_transcode_workers !== undefined && settings.effective_transcode_workers !== null)
      ? 'Capacity: ' + settings.effective_transcode_workers + ' worker slots'
      : 'Capacity: Unavailable';
    if (poolEl) {
      var poolVal = (settings.effective_db_pool !== undefined && settings.effective_db_pool !== null)
        ? settings.effective_db_pool + ' connections'
        : 'Unavailable';
      var trackCount = (diag.db && diag.db.total_tracks !== undefined && diag.db.total_tracks !== null)
        ? diag.db.total_tracks
        : 'Unavailable';
      poolEl.textContent = poolVal + ' (Tracks: ' + trackCount + ')';
    }

    if (capsEl && diag.player_compatibility) {
      var pc = diag.player_compatibility;
      capsEl.innerHTML = '<div>Contract Status: <strong>' + esc(pc.contract_status) + '</strong></div>' +
        '<div>Queue Transfer: <strong>' + (pc.supports_queue_transfer ? 'Yes' : 'No') + '</strong></div>' +
        '<div>Import Preflight: <strong>' + (pc.supports_import_preflight ? 'Yes' : 'No') + '</strong></div>' +
        '<div>Receiver E2E Ready: <strong>' + (pc.receiver_e2e_ready ? 'Yes' : 'No') + '</strong></div>';
    }
  } catch (e) {
    console.warn('diagnostics failed:', e.message);
  }
}

async function loadJobs() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var maxEl = $('#jobs-max-concurrent');
  var listEl = $('#jobs-list');

  try {
    var settings = await MichiAPI.settings();
    var jobsData = await MichiAPI.jobs();

    if (maxEl) maxEl.textContent = (settings.job_max_concurrent !== undefined && settings.job_max_concurrent !== null)
      ? settings.job_max_concurrent + ' concurrent workers'
      : 'Unavailable';
    if (listEl) {
      var jobs = jobsData.jobs || [];
      if (jobs.length === 0) {
        listEl.innerHTML = '<div class="empty-state" style="padding:16px"><p>No active or recent background jobs</p></div>';
      } else {
        listEl.innerHTML = jobs.map(function(j) {
          var statusBadge = j.status === 'running'
            ? '<span class="badge stable">Running</span>'
            : (j.status === 'succeeded' ? '<span class="badge format">Completed</span>' : '<span class="badge disabled">' + esc(j.status) + '</span>');
          var cancelBtn = (j.status === 'running' || j.status === 'pending')
            ? '<button class="btn btn-ghost btn-sm" style="color:var(--error);margin-left:8px;" onclick="cancelJobAction(\'' + esc(j.id) + '\')">Cancel</button>'
            : '';
          var errDetail = j.error || j.last_error ? '<div style="color:var(--error);font-size:0.75rem;margin-top:2px;">' + esc(j.error || j.last_error) + '</div>' : '';
          return '<div class="panel-row" style="border-bottom:1px solid var(--border);padding:8px 0;flex-direction:column;align-items:flex-start;">' +
            '<div style="display:flex;width:100%;align-items:center;justify-content:space-between;">' +
              '<span class="panel-label">' + esc(j.kind || j.type || 'Job') + ' <span class="panel-mono" style="font-size:0.75rem">(' + esc(j.id ? j.id.slice(0, 8) : '') + ')</span></span>' +
              '<div>' + statusBadge + cancelBtn + '</div>' +
            '</div>' +
            errDetail +
            '<span class="panel-mono" style="font-size:0.75rem;color:var(--text-dim);margin-top:2px;">' + esc(j.created_at || '') + '</span>' +
            '</div>';
        }).join('');
      }
    }
  } catch (e) {
    console.warn('jobs failed:', e.message);
  }
}

async function cancelJobAction(id) {
  if (!canPerformProtectedAction()) {
    return;
  }
  if (!confirm('Are you sure you want to cancel job ' + id + '?')) return;
  try {
    await MichiAPI.cancelJob(id);
    showToast('Job cancelled');
    loadJobs();
  } catch (e) {
    showToast('Failed to cancel job: ' + e.message, true);
  }
}

async function loadIntegrations() {
  var peersEl = $('#integ-sync-peers');
  var delayEl = $('#integ-reconnect-max');
  var haStatusEl = $('#ha-discovery-status');

  try {
    var settings = await MichiAPI.settings();
    var diag = await MichiAPI.diagnostics();
    var ha = diag.homeassistant || {};

    if (haStatusEl) {
      if (!diag.homeassistant || typeof ha.configured !== 'boolean') {
        haStatusEl.textContent = 'Status Unavailable';
        haStatusEl.className = 'badge disabled';
      } else if (ha.enabled === false) {
        haStatusEl.textContent = 'Disabled (Module deactivated)';
        haStatusEl.className = 'badge disabled';
      } else if (!ha.configured) {
        haStatusEl.textContent = 'Not Configured (MICHI_MQTT_HOST unset)';
        haStatusEl.className = 'badge format';
      } else if (!ha.connected) {
        haStatusEl.textContent = 'Disconnected (' + (ha.broker || 'broker') + ')';
        haStatusEl.className = 'badge disabled';
      } else if (ha.discovery_published) {
        haStatusEl.textContent = 'Connected (' + (ha.broker || '') + ') — Discovery Active';
        haStatusEl.className = 'badge stable';
      } else {
        haStatusEl.textContent = 'Connected (' + (ha.broker || '') + ') — Discovery Pending';
        haStatusEl.className = 'badge stable';
      }
    }

    if (peersEl) peersEl.textContent = (settings.sync_peers || []).join(', ') || 'No mesh peers configured';
    if (delayEl) delayEl.textContent = (settings.reconnect_delay_max !== undefined && settings.reconnect_delay_max !== null)
      ? settings.reconnect_delay_max + ' seconds backoff cap'
      : 'Unavailable';
  } catch (e) {
    console.warn('integrations failed:', e.message);
  }
}

async function verifyIntegrity() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var el = $('#integrity-result');
  if (el) el.innerHTML = '<span style="color:var(--text-dim)">Checking file availability...</span>';
  try {
    var resp = await MichiAPI.backupVerify();
    if (el) {
      var ok = resp.status === 'ok' || resp.missing === 0;
      el.innerHTML = '<span style="color:' + (ok ? 'var(--online)' : 'var(--error)') + '">' +
        (ok ? '✓ Files verified' : '⚠ Missing files') + ' — ' +
        resp.available + ' available, ' + resp.missing + ' missing (Total: ' + resp.total + ')</span>';
    }
  } catch (e) {
    if (el) el.innerHTML = '<span style="color:var(--error)">Check failed: ' + esc(e.message) + '</span>';
    showToast(e.message, true);
  }
}

// ── Chains ───────────────────────────────────────────────────────
var _currentChainId = null;

async function loadChains() {
  if (AuthSession.state !== 'authenticated') return;
  var container = $('#chains-list');
  if (!container) return;
  if (!hasServerFeature('receivers')) {
    container.innerHTML = '<div class="empty-state"><div class="icon">📡</div><p><strong>Receivers & Chains are disabled in Micro Server profile</strong></p><p style="font-size:.78rem;margin-top:4px">This deployment runs standalone audio output. Multi-room receiver playback is unsupported.</p></div>';
    return;
  }
  try {
    var raw = await MichiAPI.chains();
    var chains = raw.chains || [];
    if (chains.length === 0) {
      container.innerHTML = '<div class="empty-state"><p><strong>' + t('empty.no_chains') + '</strong></p></div>';
      return;
    }
    container.innerHTML = chains.map(function (c) {
      var playing = c.playing ? '▶' : '⏹';
      var trackInfo = c.track_id ? c.track_id.slice(0, 8) + '..' : 'no track';
      return '<div class="chain-item" onclick="openChain(\'' + c.id + '\')">' +
        '<div class="info"><div class="name">' + esc(c.name) + '</div>' +
        '<div class="meta">' + trackInfo + ' — ' + c.position_ms + 'ms</div></div>' +
        '<div class="status">' + playing + '</div></div>';
    }).join('');
  } catch (e) { console.warn('chains failed:', e.message); }
}

function showCreateChain() {
  var el = $('#chain-create-form');
  if (el) el.classList.remove('hidden');
}

function hideCreateChain() {
  var el = $('#chain-create-form');
  if (el) el.classList.add('hidden');
}

async function createChain() {
  if (!canPerformProtectedAction()) {
    return;
  }
  var name = $('#new-chain-name')?.value.trim();
  if (!name) { showToast(t('error.please_enter_name'), true); return; }
  try {
    await MichiAPI.createChain(name);
    $('#new-chain-name').value = '';
    hideCreateChain();
    loadChains();
    showToast(t('toast.created'));
  } catch (e) { showToast(e.message, true); }
}

async function openChain(id) {
  if (!canPerformProtectedAction()) {
    return;
  }
  _currentChainId = id;
  try {
    var raw = await MichiAPI.chain(id);
    var chain = raw.chain || {};
    var links = raw.links || [];

    $('#chain-detail').classList.remove('hidden');
    $('#chain-detail-name').textContent = chain.name;
    $('#chain-track-id').value = chain.track_id || '';
    $('#chain-master-vol').value = 80;
    $('#chain-master-vol-label').textContent = '80';

    renderChainLinks(links);

    var recvResp = await MichiAPI.receivers();
    var recvs = recvResp.receivers || [];
    var sel = $('#chain-add-receiver');
    if (sel) {
      sel.innerHTML = '<option value="">-- select --</option>' +
        recvs.map(function (r) {
          return '<option value="' + esc(r.id) + '">' + esc(r.name || r.id) + '</option>';
        }).join('');
    }
  } catch (e) { showToast(e.message, true); }
}

function closeChainDetail() {
  _currentChainId = null;
  $('#chain-detail').classList.add('hidden');
  loadChains();
}

function renderChainLinks(links) {
  var container = $('#chain-links');
  if (!container) return;
  if (links.length === 0) {
    container.innerHTML = '<p style="color:var(--text-dim);font-size:.82rem;padding:12px 0">' + t('empty.no_links') + '</p>';
    return;
  }
  container.innerHTML = links.map(function (l, i) {
    var arrow = i > 0 ? '<div class="chain-arrow">↓</div>' : '';
    return arrow +
      '<div class="chain-link-card" data-link-id="' + l.id + '">' +
      '<div class="link-info">' +
      '<div class="name">' + esc(l.receiver_name || l.receiver_id) + '</div>' +
      '<div class="detail">Delay: ' + l.delay_ms + 'ms</div></div>' +
      '<div class="link-volume">' +
      '<input type="range" min="0" max="100" value="' + l.volume + '" ' +
      'onchange="saveLinkVolume(\'' + l.id + '\', \'' + l.chain_id + '\', this.value)">' +
      '<span>' + l.volume + '</span></div>' +
      '<button class="link-remove" onclick="removeLink(\'' + l.id + '\', \'' + l.chain_id + '\')">✕</button>' +
      '</div>';
  }).join('');
}

async function addLink() {
  if (!canPerformProtectedAction()) {
    return;
  }
  if (!_currentChainId) return;
  var sel = $('#chain-add-receiver');
  var recvId = sel?.value;
  if (!recvId) { showToast(t('error.please_select_receiver'), true); return; }
  try {
    await MichiAPI.addChainLink(_currentChainId, { receiver_id: recvId });
    openChain(_currentChainId);
    showToast(t('toast.created'));
  } catch (e) { showToast(e.message, true); }
}

async function removeLink(linkId, chainId) {
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    await MichiAPI.removeChainLink(chainId, linkId);
    openChain(_currentChainId);
    showToast(t('toast.deleted'));
  } catch (e) { showToast(e.message, true); }
}

async function saveLinkVolume(linkId, chainId, val) {
  if (!canPerformProtectedAction()) {
    return;
  }
  try {
    await MichiAPI.updateChainLink(chainId, linkId, { volume: parseInt(val) });
  } catch (e) { showToast(e.message, true); }
}

async function setChainTrack() {
  if (!canPerformProtectedAction()) {
    return;
  }
  if (!_currentChainId) return;
  var trackId = $('#chain-track-id')?.value.trim();
  try {
    await MichiAPI.request('/api/v1/chains/' + _currentChainId, {
      method: 'PUT',
      body: { track_id: trackId },
    });
    showToast(t('toast.updated'));
  } catch (e) { showToast(e.message, true); }
}

async function playChain() {
  if (!canPerformProtectedAction()) {
    return;
  }
  if (!_currentChainId) return;
  try {
    var resp = await MichiAPI.playChain(_currentChainId);
    if (resp && resp.active_links > 0) {
      ServerPlayback.remoteTargetName = 'Chain: ' + ($('#chain-detail-name')?.textContent || _currentChainId);
      updateOutputRoutingBadge();
      showToast('Chain playing on ' + resp.active_links + ' active receiver(s)');
    } else {
      showToast('Chain started without active receiver links', true);
    }
    loadChains();
  } catch (e) {
    showToast(t('error.could_not_play', {msg: e.message}), true);
    loadChains();
  }
}

async function stopChain() {
  if (!canPerformProtectedAction()) {
    return;
  }
  if (!_currentChainId) return;
  try {
    await MichiAPI.stopChain(_currentChainId);
    ServerPlayback.remoteTargetName = null;
    updateOutputRoutingBadge();
    showToast(t('toast.deactivated'));
    loadChains();
  } catch (e) { showToast(e.message, true); }
}

var _chainVolTimeout = null;
function setChainVolume(val) {
  var label = $('#chain-master-vol-label');
  if (label) label.textContent = val;
  if (!_currentChainId) return;

  if (_chainVolTimeout) clearTimeout(_chainVolTimeout);
  _chainVolTimeout = setTimeout(async function () {
    if (!canPerformProtectedAction()) {
      return;
    }
    try {
      await MichiAPI.setChainVolume(_currentChainId, parseInt(val));
    } catch (e) {
      showToast('Failed to set chain volume: ' + e.message, true);
    }
  }, 200);
}

// ── Keyboard shortcuts ─────────────────────────────────────────
document.addEventListener('keydown', function (e) {
  if (e.ctrlKey && e.key === 'k') {
    e.preventDefault();
    var si = $('#search-input');
    if (si) { si.focus(); si.select(); }
  }
  if (e.key === ' ' && !e.target.closest('input, textarea, select, button, a, [role="button"], [contenteditable="true"]')) {
    e.preventDefault();
    playPause();
  }
});

// ── Update Subsystem ───────────────────────────────────────────
function renderUpdateStatus(info) {
  if (!info) return;

  var currentVerEl = $('#update-current-version');
  if (currentVerEl && info.current_version) {
    currentVerEl.textContent = info.current_version;
  }

  var sel = $('#update-channel-select');
  if (sel && info.channel && !sel.dataset.userChanged) {
    sel.value = info.channel;
  }

  var badgeEl = $('#update-status-badge');
  if (badgeEl) {
    if (info.status === 'check_failed') {
      badgeEl.className = 'badge disabled';
      badgeEl.textContent = '✕ ' + (t('update.check_failed') || 'Check failed: upstream unavailable');
    } else if (info.status === 'stale_cache') {
      badgeEl.className = 'badge warning';
      badgeEl.textContent = '▲ ' + (t('update.stale_cache') || 'Stale cache (upstream unreachable)');
    } else if (info.update_available || info.status === 'update_available') {
      badgeEl.className = 'badge warning';
      badgeEl.textContent = '● ' + (t('update.available') || 'Update Available') + ': ' + (info.latest_version || 'New version');
    } else {
      badgeEl.className = 'badge stable';
      badgeEl.textContent = '✓ ' + (t('update.up_to_date') || 'Up to date');
    }
  }

  var detailsEl = $('#update-details');
  var latestVerEl = $('#update-latest-version');
  var publishedEl = $('#update-published-date');
  var linkEl = $('#update-release-link');

  if (detailsEl && latestVerEl) {
    if (info.latest_version && info.status !== 'check_failed') {
      detailsEl.style.display = 'flex';
      var suffix = info.status === 'stale_cache' ? ' (cached)' : (info.channel === 'preview' ? ' (Preview)' : '');
      latestVerEl.textContent = (info.release_name || info.latest_version) + suffix;
      if (publishedEl) {
        var dateStr = info.published_at ? new Date(info.published_at).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' }) : '';
        publishedEl.textContent = dateStr ? 'Published: ' + dateStr : '';
      }
    } else {
      detailsEl.style.display = 'none';
    }
  }

  if (linkEl) {
    if (info.release_url && info.status !== 'check_failed') {
      linkEl.href = info.release_url;
      linkEl.style.display = 'inline-flex';
    } else {
      linkEl.style.display = 'none';
    }
  }

  var guidanceRow = $('#update-guidance-row');
  var guidanceEl = $('#update-guidance');
  if (guidanceRow && guidanceEl) {
    if (info.instructions) {
      guidanceRow.style.display = 'flex';
      guidanceEl.textContent = info.instructions;
    } else {
      guidanceRow.style.display = 'none';
    }
  }
}

async function checkUpdateStatus(channel) {
  var sel = $('#update-channel-select');
  var btn = $('#update-check-btn');
  if (channel && sel) {
    sel.dataset.userChanged = 'true';
  }
  var ch = channel || (sel && sel.dataset.userChanged ? sel.value : undefined);
  var badgeEl = $('#update-status-badge');
  if (badgeEl) {
    badgeEl.className = 'badge';
    badgeEl.textContent = 'Checking...';
  }

  try {
    var res = await MichiAPI.updateStatus(ch);
    if (sel) {
      sel.disabled = false;
      var loadingOpt = sel.querySelector('option[value=""]');
      if (loadingOpt) loadingOpt.remove();
      if (res.channel && !sel.dataset.userChanged) {
        sel.value = res.channel;
      }
    }
    if (btn) btn.disabled = false;
    renderUpdateStatus(res);
  } catch (e) {
    if (sel) sel.disabled = false;
    if (btn) btn.disabled = false;
    if (badgeEl) {
      badgeEl.className = 'badge disabled';
      badgeEl.textContent = 'Check failed: ' + (e.message || 'Error');
    }
  }
}

async function checkForUpdates() {
  var sel = $('#update-channel-select');
  var ch = sel ? sel.value : 'stable';
  var btn = $('#update-check-btn');
  var badgeEl = $('#update-status-badge');

  if (btn) {
    btn.disabled = true;
    btn.textContent = 'Checking...';
  }
  if (badgeEl) {
    badgeEl.className = 'badge';
    badgeEl.textContent = t('update.checking') || 'Checking for updates...';
  }

  try {
    var res = await MichiAPI.updateCheck({ channel: ch });
    renderUpdateStatus(res);
    if (res.status === 'update_available' || res.update_available) {
      showToast(t('update.toast_available', { ver: res.latest_version || 'New version' }));
    } else if (res.status === 'stale_cache') {
      showToast(t('update.toast_stale_cache') || 'Could not contact the update service. Showing last known update information.');
    } else if (res.status === 'check_failed') {
      showToast(t('update.toast_check_failed') || 'Could not check for updates.', true);
    } else {
      showToast(t('update.toast_up_to_date') || 'Michi Micro Server is up to date.');
    }
  } catch (e) {
    if (badgeEl) {
      badgeEl.className = 'badge disabled';
      badgeEl.textContent = 'Check failed: ' + (e.message || 'Error');
    }
    showToast('Failed to check for updates: ' + e.message, true);
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.textContent = t('settings.check_updates') || 'Check for Updates';
    }
  }
}

// Window exports for HTML event handlers and testing
window.MichiAPI = MichiAPI;
window.AuthSession = AuthSession;
window.ConnectionStatus = ConnectionStatus;
window.loadSettings = loadSettings;
window.switchSettingsTab = switchSettingsTab;
window.checkUpdateStatus = checkUpdateStatus;
window.checkForUpdates = checkForUpdates;
window.renderUpdateStatus = renderUpdateStatus;
window.showOutputSelectorModal = showOutputSelectorModal;
window.toggleOutputTarget = toggleOutputTarget;
window.closeOutputSelectorModal = closeOutputSelectorModal;
window.rateTrack = rateTrack;
