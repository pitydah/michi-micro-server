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
// Request lifetime is owned here, not by mutable public API state. Each lease
// releases its own timer; revocation clears all leases before abort callbacks run.
function qhCreateRequestScope({makeController=()=>new AbortController(),schedule=setTimeout,cancel=clearTimeout}={}) {
  const active=new Map();
  const keyed=new Map();
  function begin(timeout, cancelKey) {
    if (cancelKey && keyed.has(cancelKey)) {
      const prev = keyed.get(cancelKey);
      keyed.delete(cancelKey);
      prev.release();
      prev.controller.abort();
    }
    const controller=makeController();
    const timer=schedule(()=>{if(active.has(controller)){release();controller.abort();}},timeout);
    function release() {
      if(!active.has(controller))return;
      active.delete(controller);cancel(timer);
      if(cancelKey && keyed.get(cancelKey)?.controller===controller)keyed.delete(cancelKey);
    }
    active.set(controller,release);
    if (cancelKey) keyed.set(cancelKey, {controller, release});
    return Object.freeze({signal:controller.signal,release});
  }
  function abortAll() {
    keyed.clear();
    const leases=[...active];
    for(const [,release] of leases)release();
    for(const [controller] of leases)controller.abort();
  }
  return Object.freeze({begin,abortAll,pending:()=>active.size});
}
const qhRequestScope=qhCreateRequestScope();
const MichiAPI = {
  base: '',
  abortInflight() { qhRequestScope.abortAll(); },

  async request(path, opts = {}) {
    const generation = AuthSession.generation;
    const current = () => generation === AuthSession.generation;
    const timeout = opts.timeout || 12000;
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

    // Build and validate the request before allocating a timer or controller.
    const lease=qhRequestScope.begin(timeout, opts.cancelKey);
    try {
      const res = await fetch(this.base + path, {
        ...opts,
        method,
        headers,
        body,
        credentials: 'same-origin',
        signal: lease.signal,
      });
      if (!current()) throw Error('Obsolete session response');
      if (lease.signal.aborted) throw new DOMException('Request aborted','AbortError');

      if (!res.ok) {
        const errBody = await res.json().catch(() => ({}));
        if(!current())throw Error('Obsolete session response');
        if(lease.signal.aborted)throw new DOMException('Request aborted','AbortError');
        // A rejected upstream provider credential is not an expired WebUI session.
        const providerRejection=method==='POST'&&['/api/v1/integrations/listenbrainz','/api/v1/integrations/listenbrainz/test','/api/v1/integrations/lastfm/test'].includes(path)&&errBody?.error?.code==='INVALID_TOKEN';
        if(res.status===401&&!path.startsWith('/api/auth/')&&!providerRejection){AuthSession.setUnauthenticated();teardownProtected();}
        let rawMsg = errBody?.error?.message || errBody?.message || errBody?.error?.code;
        let msg = rawMsg;
        const errCode = errBody?.error?.code || null;
        if (res.status === 401 && !providerRejection) {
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
      if(opts.responseType==='text'&&ct.includes('json'))throw Error('Unexpected text response');
      const result = opts.responseType==='text' ? await res.text() : ct.includes('json') ? await res.json() : res;
      if (!current()) throw Error('Obsolete session response');
      if (lease.signal.aborted) throw new DOMException('Request aborted','AbortError');
      return result;
    } catch (e) {
      if (e.name === 'AbortError' && !current()) throw Error('Obsolete session response');
      if (e.name === 'AbortError') {
        const timeoutErr = new Error('Connection timeout');
        timeoutErr.name = 'TimeoutError';
        throw timeoutErr;
      }
      throw e;
    } finally { lease.release(); }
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
    if (opts.cursor) {
      params.push('cursor=' + encodeURIComponent(opts.cursor));
    } else if (opts.offset) {
      params.push('offset=' + (opts.offset || 0));
    }
    if (params.length) url += '?' + params.join('&');
    return this.request(url);
  },
  albums(opts = {}) {
    let url = '/api/v1/albums';
    const params = [];
    if (opts.limit) params.push('limit=' + opts.limit);
    if (opts.cursor) params.push('cursor=' + encodeURIComponent(opts.cursor));
    if (opts.q) params.push('q=' + encodeURIComponent(opts.q));
    if (params.length) url += '?' + params.join('&');
    return this.request(url, { cancelKey: opts.cancelKey });
  },
  album(id) { return this.request('/api/v1/albums/' + encodeURIComponent(id)); },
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
  search(q) { return this.request('/api/v1/search?q=' + encodeURIComponent(q), { cancelKey: 'library-search' }); },
  searchAdvanced(q) { return this.request('/api/v1/search/advanced?q=' + encodeURIComponent(q), { cancelKey: 'library-search' }); },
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
  addQueueItems(track_ids, name, preconditions) {
    return this.request('/api/v1/queue/items', {
      method: 'POST',
      body: { track_ids, name, ...preconditions }
    });
  },
  jumpQueue(index, queue_id, preconditions) {
    return this.request('/api/v1/queue/jump', {
      method: 'POST',
      body: preconditions ? { queue_id, ...preconditions } : { index, queue_id }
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
  adminAircatRoots() { return this.request('/api/v1/admin/aircat/roots', { cache: 'no-store' }); },
  adminAircatPushSessions(params = {}) {
    const q = new URLSearchParams();
    if (params.status) q.set('status', String(params.status));
    if (params.principal_id) q.set('principal_id', String(params.principal_id));
    if (Number.isInteger(params.limit)) q.set('limit', String(params.limit));
    if (Number.isInteger(params.offset)) q.set('offset', String(params.offset));
    const qs = q.toString();
    return this.request('/api/v1/admin/aircat/push/sessions' + (qs ? '?' + qs : ''), { cache: 'no-store' });
  },
  activityMy() { return this.request('/api/v1/activity/my', { cache: 'no-store' }); },
  aircatPushStatus(sessionId) { return this.request('/api/v1/aircat/push/' + encodeURIComponent(sessionId), { cache: 'no-store' }); },
  aircatPushRetry(sessionId, body) {
    return this.request('/api/v1/aircat/push/' + encodeURIComponent(sessionId) + '/retry', {
      method: 'POST',
      body: body || {},
      cache: 'no-store'
    });
  },
  aircatPushCancel(sessionId) {
    return this.request('/api/v1/aircat/push/' + encodeURIComponent(sessionId) + '/cancel', {
      method: 'POST',
      body: {},
      cache: 'no-store'
    });
  },
  aircatEnrollmentQr() { return this.request('/api/v1/aircat/enrollment-qr', { cache: 'no-store' }); },
  aircatEnrollmentQrSvg(payload) {
    return this.request('/api/v1/aircat/enrollment-qr/svg', {
      method: 'POST',
      body: payload,
      cache: 'no-store',
      responseType: 'text'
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

  // MSH02 Granular Access Grants, Requests & Global Policies (R3-B01..B03)
  accessMe() { return this.request('/api/v1/access/me'); },
  listAccessGrants() { return this.request('/api/v1/admin/access/grants'); },
  updateAccessGrant(principalId, payload) {
    return this.request('/api/v1/admin/access/grants/' + encodeURIComponent(principalId), { method: 'PUT', body: payload });
  },
  revokeAccessGrant(principalId, expectedRevision) {
    const headers = Number.isInteger(expectedRevision) ? { 'If-Match': '"' + String(expectedRevision) + '"' } : undefined;
    return this.request('/api/v1/admin/access/grants/' + encodeURIComponent(principalId), { method: 'DELETE', headers });
  },
  listAccessRequests() { return this.request('/api/v1/admin/access/requests'); },
  approveAccessRequest(requestId, payload) {
    return this.request('/api/v1/admin/access/requests/' + encodeURIComponent(requestId) + '/approve', { method: 'POST', body: payload || {} });
  },
  rejectAccessRequest(requestId) {
    return this.request('/api/v1/admin/access/requests/' + encodeURIComponent(requestId) + '/reject', { method: 'POST', body: {} });
  },
  getAccessPolicies() { return this.request('/api/v1/admin/access/policies'); },
  updateAccessPolicies(payload) {
    return this.request('/api/v1/admin/access/policies', { method: 'PUT', body: payload });
  },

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
