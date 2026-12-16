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
  createPlaylist(name, description, trackIds) {
    const body = { name, description };
    if (Array.isArray(trackIds) && trackIds.length > 0) {
      body.track_ids = trackIds;
    }
    return this.request('/api/v1/playlists', {
      method: 'POST',
      body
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

// ── Connection Status State Machine ──────────────────────────────
const ConnectionStatus = {
  state: 'checking', // checking | online | degraded | offline | unknown

  update(statusData) {
    const status=statusData?.status,database=statusData?.database;
    if(status==='ok'&&database==='connected')this.state='online';
    else if(['degraded','error','unhealthy'].includes(status)||(status==='ok'&&['disconnected','error'].includes(database)))this.state='degraded';
    else this.state='unknown';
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
      checking: 'qh.legacy.checking',
      unknown: 'qh.maint.health_unknown',
      online: 'qh.legacy.online',
      degraded: 'qh.maint.health_degraded',
      offline: 'qh.legacy.offline',
    };

    const cssClass = {
      checking: 'checking',
      unknown: 'checking',
      online: 'online',
      degraded: 'degraded',
      offline: 'offline',
    }[this.state] || 'offline';

    const text = t(labels[this.state] || 'qh.legacy.offline');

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
  generation: 0,
  checkRead: 0,

  async check() {
    const generation=this.generation, read=++this.checkRead;
    const current=()=>generation===this.generation&&read===this.checkRead;
    try {
      const resp = await MichiAPI.authCheck();
      if(!current())return this.state;
      const next=resp.enabled===false?'disabled':resp.authenticated===true?'authenticated':'anonymous';
      const user=next==='authenticated'?{id:resp.id,username:resp.username||'User',is_admin:!!resp.is_admin}:null;
      this.transition(next,user,!!resp.registration_allowed);
    } catch (e) {
      if(!current())return this.state;
      this.transition('anonymous',null,false);
    }
    this.render();
    return this.state;
  },

  transition(next,user,registrationAllowed) {
    const changed=this.state!==next||this.user?.id!==user?.id||this.user?.username!==user?.username||this.user?.is_admin!==user?.is_admin;
    if(changed){
      const wasProtected=this.state==='authenticated';
      this.state='anonymous';this.user=null;
      if(wasProtected)teardownProtected();
      else{++this.generation;++this.checkRead;MichiAPI.abortInflight();qhCancelLocaleRead();}
    }
    this.state=next;this.user=user;this.registrationAllowed=registrationAllowed;
  },

  invalidateRequests() {
    ++this.generation; ++this.checkRead;MichiAPI.abortInflight();
  },

  setUnauthenticated() {
    this.invalidateRequests();qhCancelLocaleRead();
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
      if (label) label.textContent = this.user?.username || t('qh.ui.account');
      if (formContainer) formContainer.style.display = 'none';
      if (sessionContainer) sessionContainer.style.display = 'block';
      if (currentUserEl) currentUserEl.textContent = this.user?.username || t('qh.ui.account');
    } else if (this.state === 'disabled') {
      if (label) label.textContent = t('auth.disabled_title');
      if (formContainer) formContainer.style.display = 'none';
      if (sessionContainer) sessionContainer.style.display = 'block';
      if (currentUserEl) currentUserEl.textContent = t('auth.disabled_explanation');
    } else if (this.state === 'checking') {
      if (label) label.textContent = t('common.loading');
      if (formContainer) formContainer.style.display = 'block';
      if (sessionContainer) sessionContainer.style.display = 'none';
      if (currentUserEl) currentUserEl.textContent = '';
    } else {
      if (label) label.textContent = t('qh.ui.sign_in');
      if (formContainer) formContainer.style.display = 'block';
      if (sessionContainer) sessionContainer.style.display = 'none';
      if (currentUserEl) currentUserEl.textContent = '';
    }
    const prefix=$('#auth-signed-in-prefix'),logout=$('#auth-logout-btn');
    if(prefix)prefix.hidden=this.state!=='authenticated';
    if(logout){logout.hidden=this.state!=='authenticated';logout.style.display=logout.hidden?'none':'';}
    if(!this.registrationAllowed&&_authMode==='register')switchAuthTab('login');
    qhAuthControls();qhUploadControls();
    if (btn && label) btn.setAttribute('aria-label', label.textContent);
    qhRenderShell(); qhRenderScan(); qhFindRender();
    for(const id of ['#btn-home-qr-generate','#btn-home-qr-regenerate','#btn-home-pending-refresh','#btn-michilink-roster-refresh','#btn-pin-sessions-refresh']){const el=$(id);if(el)el.disabled=!qhHomeAdmin()||((id==='#btn-home-qr-generate'||id==='#btn-home-qr-regenerate')&&!!_homeQrBusy);}
    const qrButton=$('#qh-qr-generate');if(qrButton)qrButton.disabled=this.state!=='authenticated'||['GENERATING','WAITING_FOR_SCAN'].includes(_qrState);
  }
};

// ── i18n ────────────────────────────────────────────────────────
var _i18n = {};
var _currentLang = localStorage.getItem('michi_lang') || navigator.language.split('-')[0] || 'en';

function t(key, vars) {
  const val=Object.hasOwn(_i18n,key)?_i18n[key]:null;
  if(typeof val!=='string')return key;
  return vars?val.replace(/\{(\w+)\}/g,(token,k)=>Object.hasOwn(vars,k)?String(vars[k]):token):val;
}

const QH_LOCALES = new Set(['en','es','pt','de','fr','it','ru','zh','ja']);
// Locale reads are independent of authenticated JSON requests, but still have
// a single owner and bounded lifetime. Cancellation settles the caller even
// when a transport adapter ignores AbortSignal.
const qhLocaleReads=(()=>{
  let active=null;
  function cancel(){if(active)active.cancel();}
  function begin(){
    cancel();const controller=new AbortController();let settle,released=false;
    const cancelled=new Promise(resolve=>{settle=resolve;});
    const token={signal:controller.signal,current:()=>active===token&&!controller.signal.aborted,
      race:async job=>{const result=await Promise.race([job,cancelled]);if(!token.current())throw Error('Obsolete locale read');return result;},
      release:()=>{if(released)return;released=true;clearTimeout(timer);if(active===token)active=null;},
      cancel:()=>{token.release();controller.abort();settle();}};
    const timer=setTimeout(()=>{if(active===token)token.cancel();},12000);
    active=token;return Object.freeze(token);
  }
  return Object.freeze({begin,cancel,pending:()=>active!==null});
})();
function qhCancelLocaleRead(){qhLocaleReads.cancel();}
// Generated from the canonical English catalog schema; inventory gate verifies all locales.
const QH_LOCALE_SCHEMA_SHA256='8c97366c510f93f3b8eaeb31fd0fb2561e188749888f1ea2a86d0009cfcd9bf0';
function qhValidLocaleCatalog(data){
  if(!data||typeof data!=='object'||Array.isArray(data)||Object.values(data).some(v=>typeof v!=='string'||!v.trim()))return false;
  const schema=Object.keys(data).sort().map(k=>[k,(data[k].match(/\{\w+\}/g)||[]).sort()]);
  return computeBytesSha256(new TextEncoder().encode(JSON.stringify(schema)))===QH_LOCALE_SCHEMA_SHA256;
}
// Commit locale and translations together; a late request must not change the page.
async function loadI18n(lang, allowed = () => true) {
  const selected = QH_LOCALES.has(lang || _currentLang) ? (lang || _currentLang) : 'en';
  const lease=qhLocaleReads.begin();
  const current = () => lease.current() && allowed();
  const load = async locale => {
    const resp = await fetch('/static/i18n/' + locale,{signal:lease.signal});
    if(!current())throw Error('Obsolete locale read');
    if (!resp.ok) throw Error('Locale unavailable');
    const data = await resp.json();
    if(!current())throw Error('Obsolete locale read');
    if (!qhValidLocaleCatalog(data)) throw Error('Invalid locale');
    return data;
  };
  let locale = selected, data;
  try {
    try { data = await lease.race(load(locale)); }
    catch (_) {
      if (!current() || Object.keys(_i18n).length || locale === 'en') return false;
      try { locale = 'en'; data = await lease.race(load(locale)); } catch (_) { return false; }
    }
    if (!current()) return false;
    _i18n = data; _currentLang = locale;
    localStorage.setItem('michi_lang', locale); document.documentElement.lang = locale;
    applyI18n();
    return locale === selected;
  } finally {lease.release();}
}

// Localized dynamic content with explicit provenance; no lookup by display text.
const qhLocaleBindings=new WeakMap();
function qhLocaleBind(el,property,render){
  if(!el)return;
  let props=qhLocaleBindings.get(el);if(!props){props=new Map();qhLocaleBindings.set(el,props);}
  const last=String(render());props.set(property,{render,last});if(el.dataset)el.dataset.qhLocale='true';qhLocaleWrite(el,property,last);
}
function qhLocaleOwns(el,property){
  const binding=qhLocaleBindings.get(el)?.get(property);
  return !!binding&&(property==='textContent'?el.textContent:el.getAttribute(property))===binding.last;
}
function qhLocaleWrite(el,property,value){if(property==='textContent')el.textContent=value;else el.setAttribute(property,value);}
function qhLocaleText(el,key,vars){qhLocaleBind(el,'textContent',()=>t(key,vars));}
function qhLocaleLabel(el,key,suffix=''){for(const attr of ['aria-label','title'])qhLocaleBind(el,attr,()=>t(key)+suffix);}
function qhLocaleRefresh(){
  for(const el of $$('[data-qh-locale]')){const props=qhLocaleBindings.get(el);if(!props)continue;
    for(const [property,binding] of props){const current=property==='textContent'?el.textContent:el.getAttribute(property);
      // A reset, replacement, or newly rendered literal supersedes a previous localized value.
      if(current!==binding.last||(property==='textContent'&&el.children?.length)){props.delete(property);continue;}
      const next=String(binding.render());if(next!==current)qhLocaleWrite(el,property,next);binding.last=next;
    }
    if(!props.size)delete el.dataset.qhLocale;
  }
}
function qhLocaleValue(el,value){if(typeof value==='function')qhLocaleBind(el,'textContent',value);else if(el){qhLocaleBindings.get(el)?.delete('textContent');el.textContent=value==null?'—':String(value);}return el;}
function qhLocaleNode(tag,cls,key,vars){const el=document.createElement(tag);if(cls)el.className=cls;qhLocaleText(el,key,vars);return el;}
function qhLocaleKey(key,vars){return ()=>t(key,vars);}
function qhResultMarkup(el,icon,color,key,vars,details){
  if(!el)return;
  // Only internal keys and fixed semantic icon/color values reach markup. User data remains escaped text.
  el.innerHTML='<div class="qh-result-tone qh-result-tone--'+(['green','amber','error'].includes(color)?color:'neutral')+'">'+fluentIcon(icon)+' <span data-qh-result-message>'+esc(t(key,vars))+'</span>'+(details?'<p data-qh-result-counts>'+esc(t('qh.legacy.playlist_counts',details.counts))+'</p><ul>'+details.ids.map(id=>'<li>'+esc(id)+': <span data-i18n="qh.service.unknown">'+esc(t('qh.service.unknown'))+'</span></li>').join('')+'</ul>':'')+'</div>';
  qhLocaleText(el.querySelector?.('[data-qh-result-message]'),key,vars);
  if(details)qhLocaleText(el.querySelector?.('[data-qh-result-counts]'),'qh.legacy.playlist_counts',details.counts);
}
function qhEnumKey(value,map){return Object.hasOwn(map,value)?map[value]:'qh.service.unknown';}

function applyI18n() {
  document.querySelectorAll('[data-i18n]').forEach(function (el) {
    if(el.id==='modal-confirm-btn'&&!$('#modal-overlay')?.classList.contains('hidden'))return;
    var key = el.getAttribute('data-i18n');
    var text = t(key);
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
      if(!qhLocaleOwns(el,'placeholder'))el.placeholder = text;
    } else {
      if(!qhLocaleOwns(el,'textContent'))el.textContent = text;
    }
  });
  document.querySelectorAll('[data-i18n-label]').forEach(el=>{if(!qhLocaleOwns(el,'aria-label'))el.setAttribute('aria-label',t(el.dataset.i18nLabel));});
  document.querySelectorAll('[data-i18n-title]').forEach(el=>{if(!qhLocaleOwns(el,'title'))el.setAttribute('title',t(el.dataset.i18nTitle));});
  var searchInput = $('#search-input');
  if (searchInput) searchInput.placeholder = t('search_placeholder');
  $$('.nav-item').forEach(btn => { const label=btn.querySelector('[data-i18n]'); if(label) {btn.setAttribute('aria-label',label.textContent);btn.title=label.textContent;} });
  const sectionLabel=$('.nav-item.active [data-i18n]'),sectionTitle=$('#current-section-title');if(sectionLabel&&sectionTitle)sectionTitle.textContent=sectionLabel.textContent;
  if (!State.currentTrack) for (const id of ['#np-title','#minibar-title']) { const el=$(id); if(el) el.textContent=t(ServerPlayback.outputTarget==='server'&&ServerPlayback.state==='unknown'?'qh.service.unknown':'qh.player.empty'); }
  AuthSession.render?.(); if(typeof switchAuthTab==="function")switchAuthTab(_authMode);
  if(typeof qhRelabelQueue==='function')qhRelabelQueue();
  renderIntegrityResult();
  qhRenderSettings();
  qhFindInit(); qhFindDecorate(); qhRenderScan();
  qhRenderLibrary(); renderDashboard();
  if(typeof qhRelabelPublicStatus==='function')qhRelabelPublicStatus();
  if(typeof qhRenderServices==='function')qhRenderServices();
  if(typeof qhRenderWebhook==='function')qhRenderWebhook();
  if(_qrState==='WAITING_FOR_SCAN')updateQRCountdown();else qhLinkMessage($('#qr-countdown'),'qh.link.qr.'+_qrState.toLowerCase());
  if(typeof qhRenderSmartRule==='function')qhRenderSmartRule();
  qhLocaleRefresh();
}

async function setLanguage(lang) {
  if (!QH_LOCALES.has(lang)) { qhRenderSettings(); return false; }
  if (AuthSession.state === 'authenticated') return saveSetting('language',lang);
  const generation=AuthSession.generation;
  const current=()=>generation===AuthSession.generation&&AuthSession.state!=='authenticated';
  const applied = await loadI18n(lang,current);
  if(!current())return false;
  if (applied) localStorage.setItem('michi_lang_manual','true');
  qhRenderSettings(); return applied;
}

// Verified local Fluent UI icon subset (MIT). Names are allowlisted to avoid path injection.
const MICHI_FLUENT_ICONS = new Set(["overview", "general", "library", "streaming", "devices", "integrations", "maintenance", "advanced", "empty", "warning", "lock", "star", "history", "phone", "desktop", "server", "play", "stop", "shuffle", "repeat", "list", "mic", "question", "moon", "community", "check", "open", "cast", "add", "album", "arrow-down", "back", "clock", "delete", "dismiss", "error", "flow", "folder", "info", "link", "menu", "pause", "person", "pulse", "refresh", "scan", "search", "star-filled", "sun"]);
function fluentIcon(name) {
  if (!MICHI_FLUENT_ICONS.has(name)) name = 'question';
  return '<span class="ui-icon fluent-' + name + '" aria-hidden="true"></span>';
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
  const d = new Date(iso);if(!Number.isFinite(d.getTime()))return '—';
  return d.toLocaleDateString(QH_LOCALES.has(_currentLang)?_currentLang:'en') + ' ' + d.toLocaleTimeString(QH_LOCALES.has(_currentLang)?_currentLang:'en');
}

function renderLoading(container, lines) {
  if (!container) return;
  container.innerHTML = Array.from({ length: lines || 3 }, () =>
    '<div class="skeleton qh-skeleton-line">&nbsp;</div>'
  ).join('');
}

function renderEmpty(container, icon, title, msg, localeKey, messageKey) {
  if (!container) return;
  container.innerHTML =
    '<div class="empty-state mascot">' +
    '<div class="icon">' + (icon || fluentIcon('empty')) + '</div>' +
    '<p><strong>' + esc(title || t('common.empty')) + '</strong></p>' +
    '<p class="qh-empty-description">' + esc(msg || '') + '</p>' +
    '</div>';
  const heading=container.querySelector('strong'),description=container.querySelector('.empty-state p:last-child');
  if(heading&&(localeKey||!title))heading.dataset.i18n=localeKey||'common.empty';
  if(description&&messageKey)description.dataset.i18n=messageKey;
}

function renderError(container, message, retryFn) {
  if(!container)return;
  renderEmpty(container,fluentIcon('warning'),message||t('common.error'),'',message?null:'common.error');
  if(typeof retryFn==='function'){const button=document.createElement('button');button.type='button';button.className='btn btn-sm btn-ghost';button.dataset.i18n='common.retry';button.textContent=t('common.retry');button.addEventListener('click',retryFn);container.append(button);}
}

function qhRenderLocalizedBadge(el,value,yes,no,unknown){
  if(!el)return;const span=document.createElement('span');span.className='badge '+(value===true?'stable':'disabled');qhLocaleText(span,value===true?yes:value===false?no:unknown);el.replaceChildren(span);
}
function renderTruthfulBadge(val, trueLabel, falseLabel, unknownLabel) {
  if (val === true) {
    return '<span class="badge stable">' + esc(trueLabel || t('qh.ui.enabled')) + '</span>';
  }
  if (val === false) {
    return '<span class="badge disabled">' + esc(falseLabel || t('qh.ui.disabled')) + '</span>';
  }
  return '<span class="badge disabled">' + esc(unknownLabel || t('qh.legacy.unavailable')) + '</span>';
}
window.renderTruthfulBadge = renderTruthfulBadge;

function renderTruthfulNumber(val, suffix, fallback) {
  if (Number.isFinite(val)) {
    return val + (suffix ? ' ' + suffix : '');
  }
  return fallback || t('qh.legacy.unavailable');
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
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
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
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulBooleanSelect = setTruthfulBooleanSelect;

function setTruthfulSelect(el, val) {
  if (!el) return;
  var unavailOpt = el.querySelector('option[value=""]');
  if (!unavailOpt) {
    unavailOpt = document.createElement('option');
    unavailOpt.value = '';
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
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
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulSelect = setTruthfulSelect;

const qhTruthfulPlaceholders=new WeakMap();
function qhUnavailablePlaceholder(el){
  if(!qhTruthfulPlaceholders.has(el))qhTruthfulPlaceholders.set(el,el.getAttribute('placeholder'));
  qhLocaleTextAttribute(el,'placeholder','qh.legacy.unavailable');
}
function qhLocaleTextAttribute(el,attr,key){qhLocaleBind(el,attr,()=>t(key));}
function qhRestoreTruthfulPlaceholder(el){
  if(!qhTruthfulPlaceholders.has(el))return;
  const previous=qhTruthfulPlaceholders.get(el);qhTruthfulPlaceholders.delete(el);
  qhLocaleBindings.get(el)?.delete('placeholder');
  if(el.dataset.i18n)el.placeholder=t(el.dataset.i18n);
  else if(previous===null)el.removeAttribute('placeholder');else el.setAttribute('placeholder',previous);
}
function setTruthfulNumberInput(el, val) {
  if (!el) return;
  if (Number.isFinite(val)) {
    el.value = val;
    qhRestoreTruthfulPlaceholder(el);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    qhUnavailablePlaceholder(el);
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulNumberInput = setTruthfulNumberInput;

function setTruthfulTextInput(el, val) {
  if (!el) return;
  if (val !== null && val !== undefined && String(val).trim() !== '') {
    el.value = String(val);
    qhRestoreTruthfulPlaceholder(el);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    qhUnavailablePlaceholder(el);
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulTextInput = setTruthfulTextInput;

let qhToastTimer=null,qhToastHideTimer=null;
function showToast(msg, isErr, key, vars) {
  const el=$('#toast');if(!el)return;
  clearTimeout(qhToastTimer);clearTimeout(qhToastHideTimer);
  el.className='toast '+(isErr?'toast-error':'toast-success');
  el.setAttribute('role',isErr?'alert':'status');el.setAttribute('aria-live',isErr?'assertive':'polite');el.setAttribute('aria-atomic','true');
  el.style.display='block';
  if(key){qhLocaleBind(el,'textContent',()=>Array.isArray(key)?key.map(k=>t(k)).join(': '):t(key,vars));}
  else{if(typeof qhLocaleBindings!=='undefined')qhLocaleBindings.get(el)?.delete('textContent');el.textContent=String(msg??'');}
  qhToastTimer=setTimeout(()=>{el.classList.add('toast-hiding');qhToastHideTimer=setTimeout(()=>{el.style.display='none';el.classList.remove('toast-hiding');if(typeof qhLocaleBindings!=='undefined')qhLocaleBindings.get(el)?.delete('textContent');el.textContent='';},200);},isErr?6000:3000);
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
  qhLocaleValue(titleEl,title);
  qhLocaleValue(msgEl,message);
  qhLocaleValue(btn,confirmText || (()=>t('common.confirm')));
  _modalCallback = callback;
  _modalPreviousFocus = document.activeElement;
  btn.onclick = function () {
    var fn = _modalCallback;
    closeModal();
    if (typeof fn === 'function') fn();
  };
  overlay.classList.remove('hidden');
  requestAnimationFrame(function () { if(!overlay.classList.contains('hidden')) (overlay.querySelector('[data-i18n="common.cancel"]')||btn).focus(); });
}

function closeModal() {
  var overlay = $('#modal-overlay');
  if (overlay) overlay.classList.add('hidden');
  _modalCallback = null;
  for(const id of ['#modal-title','#modal-message','#modal-confirm-btn']){const el=$(id);if(el)qhLocaleBindings.get(el)?.delete('textContent');}
  if (_modalPreviousFocus && typeof _modalPreviousFocus.focus === 'function') {
    _modalPreviousFocus.focus();
  }
  _modalPreviousFocus = null;
}

// QH modal coordinator: one active custom overlay, nested confirmation before its parent.
let qhModalStack=[], qhModalReturn=new WeakMap(), qhModalOwnedInert=new Set(), qhModalLastFocus=null, qhModalSyncing=false;
function qhModalVisible(el){return !!el?.isConnected&&!el.hidden&&!el.classList.contains('hidden')&&(el.tagName==='DIALOG'?el.open:el.getClientRects().length>0);}
function qhModalTabStops(root){
  return Array.from(root.querySelectorAll('button, a[href], input:not([type="hidden"]), select, textarea, summary, [tabindex], [contenteditable="true"]')).filter(el=>!el.matches(':disabled')&&el.tabIndex>=0&&!el.closest('[hidden], [inert]')&&el.getClientRects().length&&getComputedStyle(el).visibility==='visible');
}
function qhModalFocus(root, preferred){
  if(preferred?.isConnected&&root.contains(preferred)&&qhModalTabStops(root).includes(preferred)){preferred.focus();return;}
  const first=qhModalTabStops(root)[0];if(first)first.focus();else{const target=root.querySelector('[role="dialog"]')||root;target.setAttribute('tabindex','-1');target.focus();}
}
function qhModalSync(){
  if(qhModalSyncing||!document.body)return qhModalStack.at(-1)||null;
  qhModalSyncing=true;
  try{
    const before=qhModalStack.at(-1), visible=Array.from(document.querySelectorAll('.modal-overlay, dialog[open]')).filter(qhModalVisible);
    // The mobile navigation overlay shares the modal isolation owner; nested
    // dialogs take precedence and closing them resumes navigation, not the page.
    const drawer=$('#sidebar'), backdrop=$('#nav-backdrop');
    const drawerOpen=document.body.classList.contains('nav-open')&&drawer?.getClientRects().length&&getComputedStyle(drawer).visibility==='visible';
    if(drawerOpen)visible.unshift(drawer);
    const previous=before?qhModalReturn.get(before):null;
    // Static overlays are long-lived keys; their return targets must not keep
    // removed rows (and associated listener closures) alive after closing.
    for(const el of qhModalStack)if(!visible.includes(el))qhModalReturn.delete(el);
    qhModalStack=qhModalStack.filter(el=>visible.includes(el));
    if(!qhModalLastFocus?.isConnected)qhModalLastFocus=document.activeElement;
    for(const el of qhModalStack)if(!qhModalReturn.get(el)?.isConnected)qhModalReturn.delete(el);
    for(const el of visible)if(!qhModalStack.includes(el)){qhModalReturn.set(el,qhModalLastFocus);qhModalStack.push(el);}
    const native=visible.filter(el=>el.tagName==='DIALOG').at(-1);const top=native||qhModalStack.filter(el=>el!==drawer).at(-1)||(drawerOpen?drawer:null);
    const allowed=el=>el===top||el.contains(top)||(top===drawer&&el===backdrop);
    for(const el of qhModalOwnedInert)if(!top||allowed(el)||!el.isConnected){el.inert=false;qhModalOwnedInert.delete(el);}
    for(const el of visible){if(el===top)el.dataset.qhModalTop='true';else delete el.dataset.qhModalTop;}
    if(before&&before!==top)delete before.dataset.qhModalTop;
    if(top)for(const el of document.body.children){if(allowed(el)||el.inert||['SCRIPT','STYLE','LINK'].includes(el.tagName))continue;el.inert=true;qhModalOwnedInert.add(el);}
    if(top&&top.tagName!=='DIALOG'&&!top.contains(document.activeElement))qhModalFocus(top,before&&!qhModalVisible(before)?previous:top.id==='auth-overlay'?top.querySelector('#auth-username'):null);
    if(!top&&before){
      // A refreshed list may have removed or disabled the invoking control.
      // Never retain its detached node or steal focus from a valid new target.
      const eligible=el=>!!el?.isConnected&&el!==document.body&&el!==document.documentElement&&!el.matches(':disabled')&&!el.closest('[hidden], [inert], .hidden')&&el.getClientRects().length>0&&getComputedStyle(el).visibility==='visible';
      if(eligible(previous))previous.focus();
      if(!eligible(document.activeElement)){const main=$('#main-content');if(eligible(main))main.focus({preventScroll:true});}
    }
    qhModalLastFocus=document.activeElement;
    return top;
  }finally{qhModalSyncing=false;}
}
function qhModalKey(e){
  const top=qhModalSync();if(!top)return;
  // Native dialog retains browser Tab and Escape behavior; suppress document shortcuts.
  if(top.tagName==='DIALOG'){e.stopImmediatePropagation();return;}
  if(e.key==='Escape'){
    e.preventDefault();e.stopImmediatePropagation();
    const close={ 'sidebar':()=>toggleNavigation(false), 'modal-overlay':()=>closeModal(), 'auth-overlay':()=>closeAuthModal(), 'track-detail-modal':()=>closeTrackDetailModal(), 'receiver-diagnostics-modal':()=>closeReceiverDiagnosticsModal(), 'output-selector-modal':()=>{if(!qhOutputBusy)closeOutputSelectorModal();} }[top.id];
    if(close)close();qhModalSync();return;
  }
  if(e.key==='Tab'){
    e.preventDefault();e.stopImmediatePropagation();const items=qhModalTabStops(top),idx=items.indexOf(document.activeElement);
    if(!items.length){qhModalFocus(top);return;}items[idx<0?(e.shiftKey?items.length-1:0):(idx+(e.shiftKey?-1:1)+items.length)%items.length].focus();return;
  }
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();e.stopImmediatePropagation();}
  else if(e.key===' '){e.stopImmediatePropagation();} // Keep native input/activation default, never dispatch global playback.
}
let qhModalInitialized=false;
function qhModalInit(){
  if(qhModalInitialized)return;
  qhModalInitialized=true;
  qhModalLastFocus=document.activeElement;
  document.addEventListener('keydown',qhModalKey,true);
  document.addEventListener('focusin',e=>{if(qhModalSyncing)return;const top=qhModalSync();if(!top||top.contains(e.target))qhModalLastFocus=e.target;},true);
  new MutationObserver(records=>{if(!qhModalLastFocus?.isConnected||qhModalStack.some(el=>qhModalReturn.has(el)&&!qhModalReturn.get(el)?.isConnected)||records.some(r=>r.target===document.body||r.target.matches?.('.modal-overlay, dialog')))qhModalSync();}).observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:['class','hidden','open']});
  qhModalSync();
}
document.addEventListener('DOMContentLoaded',qhModalInit);

document.addEventListener('keydown',e=>{
  const modal=$('#modal-overlay');if(e.key!=='Tab'||!modal||modal.classList.contains('hidden'))return;
  const items=Array.from(modal.querySelectorAll('button:not([disabled])')).filter(x=>x.getClientRects().length);
  if(!items.length)return;const first=items[0],last=items[items.length-1],active=document.activeElement;
  if(!items.includes(active)||(e.shiftKey&&active===first)||(!e.shiftKey&&active===last)){e.preventDefault();(e.shiftKey?last:first).focus();}
});
function canPerformProtectedAction() {
  if (AuthSession.state === 'authenticated') {
    return true;
  }
  if (AuthSession.state === 'disabled') {
    showToast(t('auth.disabled_notice'),true,'auth.disabled_notice');
    return false;
  }
  showToast(t('auth.signin_required'),true,'auth.signin_required');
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
  if(overlay) {const input=overlay.querySelector('#auth-username');if(input?.getClientRects().length)input.focus();else overlay.querySelector('#auth-session-container button')?.focus();}
}

function closeAuthModal(force=false) {
  if(qhAuthBusy&&!force)return;
  var overlay = $('#auth-overlay');
  if (overlay) overlay.classList.add('hidden');
  var errEl = $('#auth-error-msg');
  if (errEl) errEl.style.display = 'none';
  const password=$('#auth-password');if(password)password.value='';
}

var _authMode = 'login';
let qhAuthBusy=null;
function qhAuthControls(){
  for(const id of ['#auth-username','#auth-password','#auth-tab-login','#auth-tab-register','#auth-submit-btn','#auth-cancel-btn','#auth-close-btn','#auth-logout-btn']){const el=$(id);if(el)el.disabled=!!qhAuthBusy;}
}
function switchAuthTab(mode) {
  if(qhAuthBusy&&mode!==_authMode)return;
  if(mode==='register'&&AuthSession.registrationAllowed===false)mode='login';
  _authMode = mode;
  var logTab = $('#auth-tab-login');
  var regTab = $('#auth-tab-register');
  var submitBtn = $('#auth-submit-btn');
  if (logTab) {logTab.classList.toggle('active', mode === 'login');logTab.setAttribute('aria-pressed',String(mode==='login'));}
  if (regTab) {regTab.classList.toggle('active', mode === 'register');regTab.setAttribute('aria-pressed',String(mode==='register'));}
  if (submitBtn) submitBtn.textContent = t(mode === 'login' ? 'qh.ui.sign_in' : 'qh.ui.register');
}

async function submitAuth() {
  if(qhAuthBusy||(AuthSession.state!=='anonymous'&&AuthSession.state!=='checking'))return;
  var username = $('#auth-username')?.value.trim();
  var password = $('#auth-password')?.value;
  var errEl = $('#auth-error-msg');
  if (errEl) errEl.style.display = 'none';

  if (!username || !password) {
    if (errEl) { qhLocaleText(errEl,'qh.ui.credentials_required'); errEl.style.display = 'block'; }
    return;
  }

  const operation={};qhAuthBusy=operation;qhAuthControls();
  let generation=AuthSession.generation;const mode=_authMode;
  try {
    if(AuthSession.state==='checking'){
      await AuthSession.check();
      if(AuthSession.state==='authenticated'){
        closeAuthModal(true);
        const confirmed=AuthSession.generation;
        await bootstrapPublic();
        if(confirmed===AuthSession.generation&&AuthSession.state==='authenticated')await bootstrapProtected();
        return;
      }
      if(AuthSession.state!=='anonymous')return;
      generation=AuthSession.generation;
    }
    if(mode==='register'&&AuthSession.registrationAllowed===false)throw Error('Registration unavailable');
    await (mode==='login'?MichiAPI.login(username,password):MichiAPI.register(username,password));
    if(generation!==AuthSession.generation)return;
    await AuthSession.check();
    if(AuthSession.state!=="authenticated")throw Error("Unconfirmed authentication");
    closeAuthModal(true);
    const confirmed=AuthSession.generation;
    await bootstrapPublic();
    if(confirmed===AuthSession.generation&&AuthSession.state==='authenticated')await bootstrapProtected();
  } catch (err) {
    if (errEl&&generation===AuthSession.generation&&AuthSession.state==='anonymous') {
      qhLocaleText(errEl,'qh.ui.sign_in_error');
      errEl.style.display = 'block';
    }
  } finally {if(qhAuthBusy===operation){qhAuthBusy=null;qhAuthControls();}const field=$('#auth-password');if(field&&generation===AuthSession.generation)field.value='';}
}

async function handleLogout() {
  if(qhAuthBusy||AuthSession.state!=='authenticated')return;
  const operation={};qhAuthBusy=operation;qhAuthControls();
  const generation=AuthSession.generation;
  try {
    await MichiAPI.logout();
    if(generation!==AuthSession.generation)return;
    closeAuthModal(true);
    AuthSession.setUnauthenticated();
    teardownProtected();
    showToast(t('qh.ui.sign_out'),false,'qh.ui.sign_out');
    await bootstrapPublic();
  } catch (e) {
    if(generation===AuthSession.generation)showToast(t('common.error'),true,'common.error');
  } finally {if(qhAuthBusy===operation){qhAuthBusy=null;qhAuthControls();}}
}

let qhDetailTrackId=null, qhDetailGeneration=0, qhDetailPreviousFocus=null;
const qhTrackMutations=new Map();
function qhValidTrackId(id){return typeof id==='string'&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id);}
function openTrackDetailModal(idx) { return qhOpenTrackDetail(State.tracks[idx]); }
function qhTrackFallback(key,vars){return t(key,vars);}
function qhOpenTrackDetail(t) {
  if (AuthSession.state!=='authenticated'||!qhValidTrackId(t?.id)) return;
  var overlay = $('#track-detail-modal');
  var body = $('#td-modal-body');
  if (!overlay || !body) return;

  if(overlay.classList.contains("hidden"))qhDetailPreviousFocus=document.activeElement;
  qhDetailTrackId=t.id; ++qhDetailGeneration;
  body.innerHTML =
    '<div class="qh-detail-heading">' +
    (typeof t.artwork_id==='string'&&t.artwork_id ? '<img class="michi-artwork qh-detail-art" src="/api/v1/artwork/' + encodeURIComponent(t.artwork_id) + '" alt="">' : '<div class="qh-detail-art qh-detail-art-placeholder">' + fluentIcon('streaming') + '</div>') +
    '<div><h3 class="qh-detail-title">' + esc(t.title || qhTrackFallback('qh.ui.unknown_title')) + '</h3>' +
    '<p class="qh-detail-artist">' + esc(t.artist || qhTrackFallback('qh.ui.unknown_artist')) + '</p>' +
    '<p class="qh-detail-album">' + esc(t.album || qhTrackFallback('qh.ui.unknown_album')) + '</p>' +
    '</div></div>' +
    '<div class="panel qh-detail-panel">' +
    '<div class="panel-row"><span class="panel-label">ID</span><span class="panel-mono">' + esc(t.id) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.format">' + esc(qhTrackFallback('qh.ui.format')) + '</span><span>' + esc(t.format || '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.music.duration">' + esc(qhTrackFallback('qh.music.duration')) + '</span><span>' + fmtDur(t.duration_ms) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.sample_rate">' + esc(qhTrackFallback('qh.ui.sample_rate')) + '</span><span>' + (Number.isFinite(t.sample_rate) ? t.sample_rate + ' Hz' : '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.bit_depth">' + esc(qhTrackFallback('qh.ui.bit_depth')) + '</span><span>' + (Number.isFinite(t.bit_depth) ? t.bit_depth + '-bit' : '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.channels">' + esc(qhTrackFallback('qh.ui.channels')) + '</span><span>' + (Number.isFinite(t.channels) ? t.channels + ' ch' : '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.rating">' + esc(qhTrackFallback('qh.ui.rating')) + '</span><span>' +
      [1, 2, 3, 4, 5].map(function(star) {
        var active = t.rating && t.rating >= star;
        return '<button type="button" class="icon-btn star-btn" aria-label="' + esc(qhTrackFallback('qh.ui.rate',{n:star})) + '" aria-pressed="' + (active ? 'true' : 'false') + '" title="' + esc(qhTrackFallback('qh.ui.rate',{n:star})) + '">' + fluentIcon(active ? 'star-filled' : 'star') + '</button>';
      }).join('') +
      '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.music.favorite">' + esc(qhTrackFallback('qh.music.favorite')) + '</span><span>' + (t.starred ? fluentIcon('star') + ' <span data-i18n="common.yes">' + esc(qhTrackFallback('common.yes'))+'</span>' : '<span data-i18n="common.no">'+esc(qhTrackFallback('common.no'))+'</span>') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.file_size">' + esc(qhTrackFallback('qh.ui.file_size')) + '</span><span>' + fmtBytes(t.file_size) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.content_hash">' + esc(qhTrackFallback('qh.ui.content_hash')) + '</span><span class="panel-mono">' + esc(t.content_hash || '—') + '</span></div>' +
    '</div>';

  const fields=body.querySelectorAll('h3, p');
  for(const [i,key,value] of [[0,'qh.ui.unknown_title',t.title],[1,'qh.ui.unknown_artist',t.artist],[2,'qh.ui.unknown_album',t.album]])if(!value&&fields[i])qhLocaleText(fields[i],key);
  const detailTrackId=t.id,detailGeneration=qhDetailGeneration;
  body.querySelectorAll('.star-btn').forEach((button,i)=>{button.addEventListener('click',()=>{if(button.isConnected&&qhDetailTrackId===detailTrackId&&qhDetailGeneration===detailGeneration)rateTrack(detailTrackId,i+1);});for(const attr of ['aria-label','title'])qhLocaleBind(button,attr,()=>qhTrackFallback('qh.ui.rate',{n:i+1}));});
  overlay.classList.remove('hidden');
  overlay.querySelector('.modal-actions button')?.focus();
}

async function rateTrack(id, rating) {
  if (!canPerformProtectedAction()||!qhValidTrackId(id)||!Number.isInteger(rating)||rating<1||rating>5||qhTrackMutations.has(id)) return;
  const epoch=qhLibraryEpoch,detail=qhDetailGeneration,token={};qhTrackMutations.set(id,token);
  const current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated'&&qhTrackMutations.get(id)===token;
  try {
    await MichiAPI.rateTrack(id,rating);
    if(!current())return;
    const track=await MichiAPI.track(id);if(!current())return;
    if(track?.id!==id||track.rating!==rating)throw Error('Unconfirmed rating');
    qhMergeTrack(track);
    if(qhDetailTrackId===id&&detail===qhDetailGeneration)qhOpenTrackDetail(track);
    showToast(t('toast.saved'),false,'toast.saved');
  }catch(_){if(current())showToast(t('common.error'),true,'common.error');}
  finally{if(qhTrackMutations.get(id)===token)qhTrackMutations.delete(id);}
}

function closeTrackDetailModal() {
  qhDetailTrackId=null; ++qhDetailGeneration;
  var overlay = $('#track-detail-modal');
  if (overlay) overlay.classList.add('hidden');
  const body=$('#td-modal-body');if(body)body.textContent='';
  if(qhDetailPreviousFocus?.isConnected)qhDetailPreviousFocus.focus();qhDetailPreviousFocus=null;
}

document.addEventListener('keydown', e=>{const overlay=$('#track-detail-modal');if(e.key!=='Tab'||!overlay||overlay.classList.contains('hidden'))return;const items=Array.from(overlay.querySelectorAll('button:not([disabled])')).filter(b=>b.getClientRects().length);if(!items.length)return;const first=items[0],last=items.at(-1);if(!items.includes(document.activeElement)||(e.shiftKey&&document.activeElement===first)||(!e.shiftKey&&document.activeElement===last)){e.preventDefault();(e.shiftKey?last:first).focus();}});
document.addEventListener('keydown', function (e) {
  if (e.key === 'Escape' && document.querySelector('.modal-overlay:not(.hidden)')) {
    e.preventDefault();
    closeModal();
    closeAuthModal();
    closeTrackDetailModal();
    closeReceiverDiagnosticsModal();
  }
});

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetToast(){
  clearTimeout(qhToastTimer);clearTimeout(qhToastHideTimer);qhToastTimer=null;qhToastHideTimer=null;
  const toast=$('#toast');if(toast){qhLocaleValue(toast,'');toast.style.display='none';toast.classList.remove('toast-hiding');}
}

// ── Theme / Shell ───────────────────────────────────────────────
function qhMatchMedia(query) {
  const mql = typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(query)
    : null;
  if (!mql) return { matches: false, addEventListener() {}, removeEventListener() {} };
  if (typeof mql.addEventListener === 'function') return mql;
  return {
    get matches() { return !!mql.matches; },
    addEventListener(type, fn) { if (type === 'change' && typeof mql.addListener === 'function') mql.addListener(fn); },
    removeEventListener(type, fn) { if (type === 'change' && typeof mql.removeListener === 'function') mql.removeListener(fn); },
  };
}

function resolvedTheme(theme) {
  if (theme === 'system') {
    return qhMatchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  }
  return theme === 'light' ? 'light' : 'dark';
}

function setTheme(theme, persist) {
  var selected = ['dark', 'light', 'system'].includes(theme) ? theme : 'dark';
  if (persist && AuthSession.state === 'authenticated') return saveSetting('theme',selected);
  document.documentElement.dataset.theme = resolvedTheme(selected);
  document.documentElement.dataset.themePreference = selected;
  document.querySelector('meta[name="theme-color"]')?.setAttribute(
    'content',
    resolvedTheme(selected) === 'light' ? '#F2F5F7' : '#0D1117'
  );
  $$('.theme-options [data-theme-option]').forEach(function (button) {
    button.classList.toggle('active', button.dataset.themeOption === selected);
    button.setAttribute('aria-pressed',String(button.dataset.themeOption===selected));
  });
  localStorage.setItem('michi_theme', selected);
  if (persist) {
    localStorage.setItem('michi_theme_manual', 'true');
    qhRenderSettings();
  }
}

function toggleTheme() {
  var current = document.documentElement.dataset.theme;
  setTheme(current === 'light' ? 'dark' : 'light', true);
}

// Presentation only: one transport controller, two mutually exclusive presentations.
let qhPlayerChoice = null;
const QH_MUSICAL_SECTIONS = new Set(['dashboard','library','playlists','broadcast','history']);
const QH_ADMIN_SECTIONS = new Set(['settings','status','devices','scan','sync','chains']);
function qhPlayerMode(section, wide, hasTrack, choice) {
  const expand = choice === null ? wide && hasTrack && QH_MUSICAL_SECTIONS.has(section) : choice;
  return expand ? (wide ? 'expanded' : 'detail') : 'compact';
}
function qhRenderShell() {
  const wide = qhMatchMedia('(min-width: 1280px)').matches;
  const mode = qhPlayerMode(currentSection, wide, !!State.currentTrack, qhPlayerChoice);
  const active = document.activeElement;
  const oldMode = document.body.dataset.qhPlayer;
  // Track updates must not hide the control that the user is operating.
  if (qhPlayerChoice === null && oldMode === 'compact' && mode === 'expanded' && active?.closest('#mini-player')) qhPlayerChoice = false;
  const next = qhPlayerMode(currentSection, wide, !!State.currentTrack, qhPlayerChoice);
  document.body.dataset.qhSection = currentSection;
  document.body.dataset.qhPlayer = next;
  document.body.dataset.qhHasTrack = State.currentTrack ? 'true' : 'false';
  document.body.dataset.qhMiniCompact = (!State.currentTrack && next === 'compact' && QH_ADMIN_SECTIONS.has(currentSection)) ? 'slim' : 'normal';
  const mpEl = $('#mini-player'); if (mpEl) mpEl.classList.toggle('is-active', !!State.currentTrack);
  const canPlay = typeof qhCanTogglePlayback === 'function'
    ? qhCanTogglePlayback()
    : (AuthSession.state === 'authenticated' && (typeof ServerPlayback === 'undefined' || ServerPlayback.outputTarget !== 'server' || ServerPlayback.playing !== null) && !!State.currentTrack);
  $$('#mini-player [data-play-icon], #qh-now-playing [data-play-icon], #page-dashboard [data-qh-click="play-pause"]').forEach(btn => { btn.disabled = !canPlay; });
  const expand = $('#qh-player-expand');
  if (expand) expand.setAttribute('aria-expanded', String(next !== 'compact'));
  if (oldMode !== next && next === 'compact' && active?.closest('#qh-now-playing')) expand?.focus();
  if(typeof qhTransportInit==='function')qhTransportInit();
}
function qhTogglePlayer(expand) {
  qhPlayerChoice = !!expand;
  qhRenderShell();
  $(expand ? '#qh-player-collapse' : '#qh-player-expand')?.focus();
}
function qhResetShellPlayer() {
  qhPlayerChoice = null;
  for (const id of ['#np-title','#minibar-title']) { const el=$(id); if(el) el.textContent=t('qh.player.empty'); }
  for (const id of ['#np-artist','#minibar-artist']) { const el=$(id); if(el) el.textContent='—'; }
  const npCov=$('#np-cover'); if(npCov) npCov.innerHTML='<div class="np-cover-placeholder"><span class="ui-icon fluent-streaming cover-icon" aria-hidden="true"></span></div>';
  const miniCov=$('#minibar-cover'); if(miniCov) miniCov.innerHTML=fluentIcon('streaming');
  const sigSum=$('#qh-sig-summary'); if(sigSum) sigSum.textContent='';
  if(typeof qhSyncPlayingRowHighlight==='function')qhSyncPlayingRowHighlight();
  for (const id of ['#np-format-badge','#np-source-badge']) { const el=$(id); if(el) el.style.display='none'; }
  for (const id of ['#np-progress-fill','#mini-progress-fill']) { const el=$(id); if(el) el.style.width='0%'; }
  const current=$('#np-current'),duration=$('#np-duration');if(current)current.textContent='0:00';if(duration)duration.textContent='--:--';
  qhRenderShell();
}
qhMatchMedia('(min-width: 1280px)').addEventListener('change', qhRenderShell);
qhMatchMedia('(min-width: 768px)').addEventListener('change', e => { if(e.matches) toggleNavigation(false); });
document.addEventListener('keydown', e => {
  if(e.defaultPrevented || document.querySelector('.modal-overlay:not(.hidden)')) return;
  if(document.body.classList.contains('nav-open')) {
    if(e.key === 'Escape') { e.preventDefault(); toggleNavigation(false); return; }
    if(e.key === 'Tab') {
      const items = Array.from($$('#sidebar button:not([disabled])')).filter(el => el.getClientRects().length);
      const first=items[0], last=items[items.length-1], active=document.activeElement;
      if(first && (!items.includes(active) || (e.shiftKey && active===first) || (!e.shiftKey && active===last))) {
        e.preventDefault(); (e.shiftKey ? last : first).focus();
      }
    }
    return;
  }
  if(e.key === 'Escape' && document.body.dataset.qhPlayer === 'detail') { e.preventDefault(); qhTogglePlayer(false); }
});

function toggleNavigation(force) {
  var open = !qhMatchMedia('(min-width: 768px)').matches && (typeof force === 'boolean' ? force : !document.body.classList.contains('nav-open'));
  const wasOpen = document.body.classList.contains('nav-open');
  document.body.classList.toggle('nav-open', open);
  var button = $('#mobile-menu-btn');
  if (button) button.setAttribute('aria-expanded', String(open));
  if(open!==wasOpen)qhModalSync();
  if(open && !wasOpen) $('#sidebar .nav-item.active')?.focus();
  if(!open && wasOpen && button?.getClientRects().length) button.focus();
}

function toggleSidebarCollapse(force) {
  const next = typeof force === 'boolean' ? force : !document.body.classList.contains('sidebar-collapsed');
  document.body.classList.toggle('sidebar-collapsed', next);
  document.documentElement.dataset.sidebarCollapsed = next ? 'true' : 'false';
  const btn = $('#sidebar-collapse-btn');
  if (btn) btn.setAttribute('aria-expanded', String(!next));
  try { localStorage.setItem('michi_sidebar_collapsed', next ? 'true' : 'false'); } catch (_) {}
  const sel = $('#settings-sidebar-collapsed');
  if (sel && !sel.disabled) sel.value = next ? 'true' : 'false';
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
  const active=document.activeElement, hadFocus=typeof page.contains==='function'&&page.contains(active);
  var isAuthRequired = policy === 'protected' && AuthSession.state !== 'authenticated';

  if (isAuthRequired) {
    var isChecking = AuthSession.state === 'checking';
    var isDisabled = AuthSession.state === 'disabled';
    var gateHtml = isChecking
      ? '<div class="empty-state mascot qh-auth-gate-copy" aria-busy="true">' +
        '<div class="icon qh-auth-gate-icon">' + fluentIcon('clock') + '</div>' +
        '<p><strong class="qh-auth-gate-title" data-i18n="common.loading">' + (t('common.loading')) + '</strong></p>' +
        '</div>'
      : isDisabled
      ? '<div class="empty-state mascot qh-auth-gate-copy">' +
        '<div class="icon qh-auth-gate-icon">' + fluentIcon('lock') + '</div>' +
        '<p><strong class="qh-auth-gate-title" data-i18n="auth.disabled_title">' + (t('auth.disabled_title')) + '</strong></p>' +
        '<p class="qh-auth-gate-description" data-i18n="auth.disabled_explanation">' + (t('auth.disabled_explanation')) + '</p>' +
        '</div>'
      : '<div class="empty-state mascot qh-auth-gate-copy">' +
        '<div class="icon qh-auth-gate-icon">' + fluentIcon('lock') + '</div>' +
        '<p><strong class="qh-auth-gate-title" data-i18n="auth.signin_required_title">' + (t('auth.signin_required_title')) + '</strong></p>' +
        '<p class="qh-auth-gate-description" data-i18n="auth.signin_required_desc">' + (t('auth.signin_required_desc')) + '</p>' +
        '<button class="btn btn-primary" data-i18n="auth.signin_action">' + (t('auth.signin_action')) + '</button>' +
        '</div>';

    if (!existingAuthGate) {
      existingAuthGate = document.createElement('div');
      existingAuthGate.className = 'auth-required-gate';
      page.prepend(existingAuthGate);
    }
    const gateState=isChecking?'checking':isDisabled?'disabled':'signin';
    if(existingAuthGate.dataset.qhAccess!==gateState){
      existingAuthGate.innerHTML=gateHtml;
      existingAuthGate.dataset.qhAccess=gateState;
      const heading=existingAuthGate.querySelector('.qh-auth-gate-title');if(heading)heading.tabIndex=-1;
      existingAuthGate.querySelector('button')?.addEventListener('click',()=>openAuthModal());
    }
    existingAuthGate.style.display = '';
    Array.from(page.children).forEach(function(child) {
      if (child !== existingAuthGate) {
        child.dataset.authHidden = 'true';
        child.style.display = 'none';
      }
    });
    // Safely move focus away from hidden protected controls to the auth gate button
    if(hadFocus&&!existingAuthGate.contains(active)){
      (existingAuthGate.querySelector('button')||existingAuthGate.querySelector('.qh-auth-gate-title'))?.focus({preventScroll:true});
    }
  } else {
    const restoreFocus=existingAuthGate?.contains(active);
    if (existingAuthGate) existingAuthGate.remove();
    Array.from(page.children).forEach(function(child) {
      if (child.dataset.authHidden === 'true') {
        delete child.dataset.authHidden;
        child.style.display = '';
      }
    });
    if(restoreFocus)$('#main-content')?.focus({preventScroll:true});
  }
}

function showSection(section) {
  cancelChainVolume();
  const previousSection = currentSection;
  clearTimeout(qhSectionTimer);qhSectionTimer=null;
  currentSection = section || 'dashboard';
  if(previousSection==='chains'&&currentSection!=='chains')qhLeaveChains();
  if(previousSection==='playlists'&&currentSection!=='playlists')qhResetPlaylistEditor();
  if(previousSection!==currentSection)qhLeaveLibraryView();
  if(previousSection !== currentSection || document.body.dataset.qhPlayer === 'detail') { qhPlayerChoice = null; $('#main-content')?.scrollTo(0,0); }
  qhRenderShell();
  $$('.nav-item').forEach(n => {
    n.classList.remove('active');
    n.removeAttribute('aria-current');
  });
  const nav = $('.nav-item[data-section="' + section + '"]');
  if (nav) {
    nav.classList.add('active');
    nav.setAttribute('aria-current', 'page');
    var title = $('#current-section-title');
    var label = nav.querySelector('[data-i18n]');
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
  qhLoadProtectedSection(section);
}

function qhLoadProtectedSection(section, fromBootstrap) {
  if (AuthSession.state !== 'authenticated') return;
  if (section === 'playlists') loadPlaylists();
  if (section === 'settings') { qhFindInit(); qhFindDecorate(); if (!fromBootstrap) loadSettings(); qhScheduleSectionRead('settings',loadRoomGroups,100); }
  if (section === 'michilink') qhScheduleSectionRead('michilink',()=>{loadEcosystemDevices();scheduleLivePairingRefresh('all');},200);
  if (section === 'history') { qhResetHistoryOffset(); loadHistory(); }
  if (section === 'chains') { qhEnterChains(); }
  if (section === 'broadcast') loadSources();
}

// Delayed reads belong to the section and the session that scheduled them.
let qhSectionTimer=null;
function qhScheduleSectionRead(section,read,delay){clearTimeout(qhSectionTimer);const generation=AuthSession.generation;const timer=setTimeout(()=>{if(qhSectionTimer!==timer)return;qhSectionTimer=null;if(generation===AuthSession.generation&&AuthSession.state==='authenticated'&&currentSection===section)read();},delay);qhSectionTimer=timer;}
// ── Bootstrap Authority ──────────────────────────────────────────
async function bootstrapPublic() {
  await Promise.allSettled([loadStatus(), loadServerInfo()]);
}

// Session-owned periodic reads. No overlapping tick per job and no stale
// callback may start work after its owner has been stopped or replaced.
function qhCreateSessionPolls({schedule=setInterval,cancel=clearInterval,onError=()=>console.warn('Periodic read failed')}={}) {
  const jobs=new Map();
  function stop(name) {
    const job=jobs.get(name);if(!job)return;
    jobs.delete(name);cancel(job.timer);
  }
  function start(name,delay,current,read) {
    if(jobs.has(name))return;
    const job={busy:false,timer:null};
    const active=()=>jobs.get(name)===job;
    job.timer=schedule(async()=>{
      if(!active()||!current()||job.busy)return;
      job.busy=true;
      try{await read();}catch(_){if(active()&&current())onError(name);}
      finally{job.busy=false;}
    },delay);
    jobs.set(name,job);
  }
  function stopAll(){for(const name of [...jobs.keys()])stop(name);}
  return Object.freeze({start,stop,stopAll,pending:()=>jobs.size});
}
const qhSessionPolls=qhCreateSessionPolls();
// Coalesce overlapping bootstrap calls in the same session; an old completion
// cannot clear a new flight. After settlement explicit bootstrap can reread.
const qhProtectedBootstrap=(()=>{
  let flight=null;
  function run(generation,read){
    if(flight?.generation===generation)return flight.promise;
    const token={generation,promise:null};
    token.promise=Promise.resolve().then(read).finally(()=>{if(flight===token)flight=null;});
    flight=token;return token.promise;
  }
  return Object.freeze({run,reset:()=>{flight=null;},pending:()=>flight!==null});
})();
async function bootstrapProtected() {
  if (AuthSession.state !== 'authenticated') {
    teardownProtected();
    return;
  }
  const generation=AuthSession.generation;
  const current=()=>generation===AuthSession.generation&&AuthSession.state==='authenticated';
  return qhProtectedBootstrap.run(generation,async()=>{
    if(!current())return;
    await Promise.allSettled([
      loadDashboard(),loadTracks(),loadCanonicalPlaybackState(),loadCanonicalQueue(),loadSettings()
    ]);
    if(!current())return;
    const visible=()=>current()&&!document.hidden;
    qhSessionPolls.start('dashboard',30000,visible,()=>Promise.allSettled([loadStatus(),loadDashboard()]));
    qhSessionPolls.start('playback',3000,visible,()=>{
      if(ServerPlayback.outputTarget==='server')return loadCanonicalPlaybackState();
      if(qhHandoffOutput)return qhRefreshOutputObservation();
    });
    setupLiveEvents();
    reevaluateCurrentSectionAccess();
    qhLoadProtectedSection(currentSection, true);
  });
}

function teardownProtected(options = {}) {
  qhProtectedBootstrap.reset();qhSessionPolls.stopAll();
  qhInvalidateLiveAuth();
  qhInvalidateLinkReads();
  qhResetLiveRefresh();
  qhResetToast();
  AuthSession.invalidateRequests();
  clearTimeout(qhSectionTimer);qhSectionTimer=null;
  qhResetDiscoverySession();
  qhResetPlaybackSession();
  qhDisconnectLiveSocket();
  if (typeof resetQR === 'function') resetQR();
  qhResetChains();
  qhResetLinkReads();
  qhResetRoomReads();
  qhResetHandoffSession();
  qhResetRoomPresentation();
  qhResetLinkPresentation();
  resetIntegrityResult();
  resetQhSettings();
  qhFindReset();
  qhResetScan();
  qhResetLibrarySession();
  qhResetHistoryReads();qhResetSourceReads();qhResetSmartPresentation();qhResetSourceEpisodes();qhResetHistoryPresentation();qhResetSourcePresentation();
  qhResetLibraryPresentation();
  closeModal();
  const authFields = options?.preserveAuthDraft && !$('#auth-overlay')?.classList.contains('hidden')
    ? ['#modal-title','#modal-message']
    : ['#modal-title','#modal-message','#auth-error-msg','#auth-username','#auth-password'];
  for(const id of authFields){const el=$(id);if(el){if('value' in el)el.value='';else qhLocaleValue(el,'');}}
  qhResetHistoryOffset();
  qhResetServices(); qhResetMaintenance(); qhResetUpdate();
  resetLocalPlaylistCreation();
  qhResetChainSession();
  qhResetCatalogData();
  qhClearPlaybackProjection();
  qhResetShellPlayer();updatePlaybackControlsUI();updatePlayButtons();
  if(typeof qhResetQueue==='function')qhResetQueue();
  renderDashboard();
  renderTracks([], 'tracks-table');
  renderTracks([], 'library-table');
  qhRenderLibraryPagination();
  renderQueue([], 0);
  qhResetHomePresentation();
  try { localStorage.removeItem('michi_ui_cards_hint'); } catch (_) {}
  reevaluateCurrentSectionAccess();
}

let qhInitFlight = null;
function init() {
  if (qhInitFlight) return qhInitFlight;
  const flight = (async () => {
    try {
      setTheme(localStorage.getItem('michi_theme') || 'dark', false);
      if (localStorage.getItem('michi_sidebar_collapsed') === 'true') {
        document.body.classList.add('sidebar-collapsed');
        document.documentElement.dataset.sidebarCollapsed = 'true';
        const cbtn = $('#sidebar-collapse-btn');
        if (cbtn) cbtn.setAttribute('aria-expanded', 'false');
      }
      if (localStorage.getItem('michi_ui_cards_hint') === '1' && typeof qhRenderDashboardSkeleton === 'function') {
        qhRenderDashboardSkeleton($('#dashboard-cards'));
      }
      await loadI18n();
      updateServerUrlDisplay();
      showSection('dashboard');

      await bootstrapPublic();
      if (!qhAuthBusy) {
        const authState = await AuthSession.check();
        if (authState === 'authenticated') {
          await bootstrapProtected();
        } else if (!qhAuthBusy && AuthSession.state !== 'authenticated') {
          teardownProtected({ preserveAuthDraft: authState === 'anonymous' });
        }
      }

      if ('serviceWorker' in navigator) {
        navigator.serviceWorker.register('/sw.js').catch(function () {});
      }
    } catch (err) {
      if (qhInitFlight === flight) qhInitFlight = null;
      throw err;
    }
  })();
  qhInitFlight = flight;
  return flight;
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
  var generation = 0;
  var timerGeneration = 0;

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
    var runGeneration = generation;
    Promise.resolve()
      .then(function () { if(runGeneration===generation&&canRun())return handlers[cat](); })
      .catch(function (err) { if(runGeneration===generation)onError(cat, err); })
      .finally(function () {
        if(runGeneration!==generation)return;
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
        ++timerGeneration;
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
    var scheduledGeneration=++timerGeneration;
    timerId = scheduleTimer(function(){if(scheduledGeneration===timerGeneration)flush();}, nextDelay);
  }

  function reset() {
    ++generation;++timerGeneration;
    if (timerId !== null) {
      cancelTimer(timerId);
      timerId = null;
    }
    firstScheduledAt = null;
    categories.forEach(function (c) {
      pending[c] = false;
      dirty[c] = false;
      inFlight[c] = false;
    });
  }

  return {
    schedule: schedule,
    flushNow: function () {
      ++timerGeneration;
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
  canRun: function () { return AuthSession.state==='authenticated'; }
});

function scheduleLivePairingRefresh(kind) {
  _liveRefreshCoordinator.schedule(kind);
}

let qhEventReconnect=null;
function setupLiveEvents() {
  if (AuthSession.state !== 'authenticated' || State.eventWs) return;
  clearTimeout(qhEventReconnect);qhEventReconnect=null;
  const generation=AuthSession.generation;
  const active=()=>AuthSession.state==='authenticated'&&AuthSession.generation===generation;
  try {
    const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const wsUrl = protocol + '//' + window.location.host + '/api/v1/events';
    const socket=new WebSocket(wsUrl);State.eventWs=socket;
    const current=()=>active()&&State.eventWs===socket;
    socket.onopen=()=>{
      if(!current())return;
      if(State.eventWsEverDisconnected){
        loadStatus();
        loadCanonicalPlaybackState();
        loadCanonicalQueue();
      }
      const linkPage=$('#page-michilink');
      if(State.eventWsEverDisconnected||(linkPage&&!linkPage.classList.contains('hidden')))scheduleLivePairingRefresh('all');
    };
    socket.onmessage = function (ev) {
      if(!current())return;
      try {
        const data = JSON.parse(ev.data);
        if (data.type === 'playback_state_changed' || data.event === 'playback') {
          loadCanonicalPlaybackState();
        } else if (data.type === 'queue_changed' || data.event === 'queue') {
          loadCanonicalQueue();
        } else if (data.type === 'playlist_updated' || data.event === 'playlist') {
          loadPlaylists();
        } else if (data.type === 'scan_completed' || data.event === 'library') {
          qhRefreshCatalog();
        } else if (data.type === 'pairing_sessions_updated' || data.event === 'pairing' || data.type === 'device_paired') {
          scheduleLivePairingRefresh('pairing');
        } else if (data.type === 'home_enrollments_updated' || data.event === 'home_enrollment') {
          scheduleLivePairingRefresh('home_enrollment');
        } else if (data.type === 'events_lagged' || data.type === 'resync_required') {
          loadStatus();
          loadCanonicalPlaybackState();
          loadCanonicalQueue();
          qhRefreshCatalog();
          scheduleLivePairingRefresh('all');
        }
      } catch (e) {
        console.warn('live event parse failed:', e && e.message ? e.message : e);
      }
    };

    socket.onclose = function () {
      if(!current())return;
      State.eventWs=null;State.eventWsEverDisconnected=true;socket.onopen=null;socket.onmessage=null;socket.onclose=null;socket.onerror=null;
      const timer=setTimeout(()=>{
        if(qhEventReconnect!==timer)return;
        qhEventReconnect=null;if(active())setupLiveEvents();
      },10000);
      qhEventReconnect=timer;
    };
  } catch (e) {
    console.warn('live event websocket setup failed:', e && e.message ? e.message : e);
  }
}

// ── Status & Connection State Machine ────────────────────────────
let qhStatusRead=0,qhStatusAt=null;
function qhStatusSummary(s){
  return {status:['ok','degraded','error','unhealthy'].includes(s?.status)?s.status:'—',database:['connected','disconnected','error'].includes(s?.database)?s.database:'—',uptime_seconds:Number.isSafeInteger(s?.uptime_seconds)&&s.uptime_seconds>=0?s.uptime_seconds:null};
}
async function loadStatus(){
  const read=++qhStatusRead,generation=AuthSession.generation,current=()=>read===qhStatusRead&&generation===AuthSession.generation;
  try{const value=await MichiAPI.status();if(!current())return;if(!value||typeof value!=='object'||Array.isArray(value))throw Error('Unconfirmed status');State.status=value;qhStatusAt=new Date();ConnectionStatus.update(value);renderStatus();renderStatusPage();}
  catch(_){if(current()){State.status=null;qhStatusAt=null;ConnectionStatus.setOffline();renderOfflineStatus();renderStatusPage();}}
}
function qhCompactServerId(id){
  if(typeof id!=='string')return '—';
  const trimmed=id.trim();
  if(!trimmed)return '—';
  return trimmed.length<=14?trimmed:trimmed.slice(0,8)+'…'+trimmed.slice(-4);
}
function renderStatus(){
  const s=State.status;if(!s){renderOfflineStatus();return;}
  const v=qhStatusSummary(s),sid=$('#sidebar-server-id'),uptime=$('#sidebar-uptime'),db=$('#sidebar-db-status'),paths=$('#scan-paths');
  if(sid){
    const fullId=typeof s.server_id==='string'&&s.server_id.trim()?s.server_id.trim():'';
    sid.textContent=fullId?qhCompactServerId(fullId):'—';
    if(fullId){sid.dataset.fullId=fullId;sid.title=fullId;sid.setAttribute('aria-label','ID: '+fullId);}
    else{delete sid.dataset.fullId;sid.removeAttribute('title');sid.removeAttribute('aria-label');}
  }
  if(uptime)uptime.textContent=v.uptime_seconds===null?'—':Math.floor(v.uptime_seconds/3600)+'h '+Math.floor(v.uptime_seconds%3600/60)+'m';
  if(db)db.textContent=v.database==='connected'?'OK':v.database==='—'?'—':'ERR';
  if(paths)paths.textContent=Array.isArray(s.music_paths)&&s.music_paths.every(x=>typeof x==='string')?(s.music_paths.length?s.music_paths.join(' · '):t('qh.scan.no_paths')):'—';
}
function renderOfflineStatus(){
  for(const id of ['#sidebar-server-id','#sidebar-uptime','#sidebar-db-status','#scan-paths']){const el=$(id);if(el)el.textContent='—';}
  const sid=$('#sidebar-server-id');if(sid){delete sid.dataset.fullId;sid.removeAttribute('title');sid.removeAttribute('aria-label');}
}
function qhStatusCopy(s){const v=qhStatusSummary(s);return JSON.stringify({status:v.status,database:v.database,uptime_seconds:v.uptime_seconds});}
function qhRelabelPublicStatus(){
  ConnectionStatus.render();renderStatus();renderStatusPage();renderServerInfo();updatePlaybackControlsUI();updatePlayButtons();
  if(State.currentTrack){updateNowPlaying(State.currentTrack);updateMiniPlayer(State.currentTrack);if(ServerPlayback.outputTarget==='server')updatePlaybackProgress();}
}
// Keep confirmed Status nodes stable across polling and locale changes. The weak
// registry owns no detached container; actions resolve the current observation.
const qhStatusViews=new WeakMap();
function qhStatusSetText(node,value){if(node.textContent!==value)node.textContent=value;}
function qhStatusBuild(container,ready,expanded){
  const view={ready,cards:[],nodes:[]};
  const toolbar=document.createElement('div');toolbar.className='qh-status-toolbar';
  const observed=document.createElement('span');toolbar.append(observed);
  const refresh=document.createElement('button');refresh.type='button';refresh.dataset.qhStatusFocus='refresh';refresh.className='btn btn-ghost';
  const current=()=>container.isConnected&&qhStatusViews.get(container)===view;
  refresh.addEventListener('click',()=>{if(current()&&refresh.isConnected)loadStatus();});toolbar.append(refresh);
  view.observed=observed;view.refresh=refresh;view.nodes.push(toolbar);
  if(!ready){const error=document.createElement('p');error.setAttribute('role','status');view.error=error;view.nodes.push(error);}
  else{
    for(const icon of ['info','library','clock','server','desktop']){
      const el=document.createElement('div');el.className='status-item';const symbol=document.createElement('div');symbol.className='icon';symbol.innerHTML=fluentIcon(icon);
      const info=document.createElement('div');info.className='info';const title=document.createElement('div');title.className='label';const data=document.createElement('div');data.className='value';info.append(title,data);el.append(symbol,info);view.cards.push({title,data});view.nodes.push(el);
    }
    const details=document.createElement('details');details.className='qh-status-details';details.open=expanded;const title=document.createElement('summary');title.dataset.qhStatusFocus='details';const identity=document.createElement('p'),paths=document.createElement('p');details.append(title,identity,paths);view.nodes.push(details);Object.assign(view,{details,title,identity,paths});
    const copy=document.createElement('button');copy.type='button';copy.dataset.qhStatusFocus='copy';copy.className='btn btn-ghost';
    copy.addEventListener('click',async()=>{if(!current()||!copy.isConnected||!State.status)return;const generation=AuthSession.generation;const data=qhStatusCopy(State.status);try{await navigator.clipboard.writeText(data);if(current()&&generation===AuthSession.generation)showToast(t('qh.maint.copied'),false,'qh.maint.copied');}catch(_){if(current()&&generation===AuthSession.generation)showToast(t('common.error'),true,'common.error');}});toolbar.append(copy);view.copy=copy;
  }
  container.replaceChildren(...view.nodes);qhStatusViews.set(container,view);return view;
}
function renderStatusPage(){
  const container=$('#status-content');if(!container)return;const s=State.status,v=qhStatusSummary(s),ready=!!s;
  let view=qhStatusViews.get(container);const valid=view&&view.ready===ready&&container.children.length===view.nodes.length&&view.nodes.every((node,i)=>container.children[i]===node);
  if(!valid){const active=document.activeElement,focusKey=container.contains(active)?active?.dataset?.qhStatusFocus:null,expanded=!!container.querySelector('.qh-status-details')?.open;view=qhStatusBuild(container,ready,expanded);if(focusKey&&['refresh','details','copy'].includes(focusKey))(ready?container.querySelector('[data-qh-status-focus="'+focusKey+'"]')||view.refresh:view.refresh).focus();}
  qhStatusSetText(view.observed,qhStatusAt?t('qh.maint.last_checked')+': '+fmtDate(qhStatusAt):t('qh.service.unknown'));qhStatusSetText(view.refresh,t('common.retry'));
  if(!ready){qhStatusSetText(view.error,t('error.could_not_load_status'));return;}
  const values=[['qh.ui.status',t(({ok:'common.ok',degraded:'qh.maint.health_degraded',error:'common.error',unhealthy:'qh.maint.health_unhealthy'})[v.status]||'qh.service.unknown')],['qh.ui.database',t(({connected:'qh.legacy.connected',disconnected:'qh.legacy.disconnected',error:'common.error'})[v.database]||'qh.service.unknown')],['qh.ui.uptime',v.uptime_seconds===null?'—':fmtDur(v.uptime_seconds*1000)],['qh.ui.service',typeof s.name==='string'?s.name:'—'],['qh.ui.version',typeof State.serverInfo?.version==='string'?State.serverInfo.version:'—']];
  values.forEach(([label,value],i)=>{qhStatusSetText(view.cards[i].title,t(label));qhStatusSetText(view.cards[i].data,value);});
  qhStatusSetText(view.title,t('qh.maint.details'));qhStatusSetText(view.identity,t('qh.ui.server_id')+': '+(typeof s.server_id==='string'?s.server_id:'—'));qhStatusSetText(view.paths,t('qh.ui.music_paths')+': '+(Array.isArray(s.music_paths)&&s.music_paths.every(x=>typeof x==='string')?s.music_paths.join(' · ')||t('qh.scan.no_paths'):'—'));qhStatusSetText(view.copy,t('qh.maint.copy_summary'));
}

// ── Server Info & Michi Link ────────────────────────────────────
let qhServerInfoRead=0;
async function loadServerInfo() {
  const read=++qhServerInfoRead,generation=AuthSession.generation;const current=()=>read===qhServerInfoRead&&generation===AuthSession.generation;
  try {
    const info=await MichiAPI.serverInfo();if(!current())return;if(!info||typeof info!=='object'||Array.isArray(info))throw Error('Unconfirmed server info');State.serverInfo=info;
    renderServerInfo();
    renderStatusPage();
    if (State.dashboard) {
      renderDashboard();
    }
  } catch (_) {if(current()){State.serverInfo=null;renderServerInfo();renderStatusPage();renderDashboard();}}
}

const FEATURE_LABELS = {
  library:     { label: 'nav.library',     stable: true },
  search:      { label: 'qh.feature.search',      stable: true },
  streaming:   { label: 'settings.streaming',   stable: true },
  download:    { label: 'qh.feature.download',    stable: true },
  artwork:     { label: 'settings.cover_art',     stable: true },
  playlists:   { label: 'nav.playlists',   stable: true },
  sync_manifest: { label: 'settings.sync',      stable: true },
  import:      { label: 'qh.operation.import',      stable: true },
  playback:    { label: 'qh.feature.playback',    stable: true },
  queue:       { label: 'qh.ui.up_next',       stable: true },
  receivers:   { label: 'settings.receivers',   beta: true },
  rooms:       { label: 'qh.operation.rooms',       future: true },
  events:      { label: 'qh.feature.events',      beta: true },
  transcoding: { label: 'qh.feature.transcoding', future: true },
  token_refresh: { label: 'qh.feature.token_refresh', stable: true },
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
  if (typeof enabled !== 'boolean') {
    return { cls: 'disabled', text: t('qh.link.device.unknown') };
  }
  if (meta?.future && !enabled) return { cls: 'experimental', text: t('qh.feature.planned') };
  if (meta?.beta && enabled) return { cls: 'beta', text: t('qh.feature.beta') };
  if (enabled) return { cls: 'stable', text: t('qh.settings.on') };
  return { cls: 'disabled', text: t('qh.settings.off') };
}
window.featureBadge = featureBadge;

function qhEvaluatePinCapability(info) {
  if (!info || typeof info !== 'object') return 'unknown';
  var svc = typeof info.service === 'string' ? info.service.toLowerCase() : '';
  var strategy = typeof info.auth?.strategy === 'string' ? info.auth.strategy.toUpperCase() : '';
  var isServerCodeStrategy = strategy === 'SERVER_CODE' || strategy === 'CODE' || strategy === 'PIN';
  if (svc !== 'michi-micro-server' || !isServerCodeStrategy) return 'unsupported';
  if (info.features !== undefined && info.features !== null && (typeof info.features !== 'object' || Array.isArray(info.features))) {
    return 'contract_mismatch';
  }
  var hasKey = info.features && typeof info.features === 'object' && Object.prototype.hasOwnProperty.call(info.features, 'pair_start_v1');
  var decl = 'absent';
  if (hasKey) {
    var raw = info.features.pair_start_v1;
    // MS-PH10.4 / R3-B05 strict boolean truth parity with Mobile ServerInfoDto.kt:
    // ONLY JSON booleans (true/false) are valid; strings ("true"/"false"), numbers, null, objects, arrays are invalid -> contract_mismatch.
    if (raw === true) decl = 'enabled';
    else if (raw === false) decl = 'disabled';
    else decl = 'invalid';
  }
  if (decl === 'disabled') return 'unsupported';
  if (decl === 'invalid') return 'contract_mismatch';
  var apiVer = typeof info.api_version === 'string' ? info.api_version.toLowerCase() : '';
  if (apiVer !== 'v1') return 'contract_mismatch';
  return decl === 'enabled' ? 'supported' : 'unknown';
}

function renderServerInfo() {
  const info = State.serverInfo;
  const pinCapEl = $('#qh-pin-capability-note');
  if (pinCapEl) {
    const capState = qhEvaluatePinCapability(info);
    pinCapEl.setAttribute('data-qh-pin-capability', capState);
    const capKey = ({
      supported: 'qh.compat.pin_cap_supported',
      unsupported: 'qh.compat.pin_cap_unsupported',
      unknown: 'qh.compat.pin_cap_unknown',
      contract_mismatch: 'qh.compat.pin_cap_mismatch',
    })[capState] || 'qh.compat.pin_cap_unknown';
    qhLocaleText(pinCapEl, capKey);
  }
  if(!info){for(const id of ['#sidebar-ver','#server-info-id']){const el=$(id);if(el)el.textContent='—';}const grid=$('#features-grid');if(grid)grid.replaceChildren();return;}

  const ver = $('#sidebar-ver');
  if (ver) ver.textContent = info.version || '--';

  const sid = $('#server-info-id');
  if (sid) sid.textContent = info.server_id || '--';

  const grid = $('#features-grid');
  if (!grid) return;
  grid.innerHTML = '';

  Object.keys(FEATURE_LABELS).forEach(key => {
    const meta = FEATURE_LABELS[key];
    const val = Array.isArray(info.features)?hasServerFeature(key):info.features?.[key];
    const fb = featureBadge(val, meta);
    const dotCls = val === true ? 'on' : (val === false ? 'off' : 'unknown');
    const item = document.createElement('div');
    item.className = 'feature-item';
    item.innerHTML =
      '<span class="feature-dot ' + dotCls + '"></span>' +
      esc(Object.hasOwn(_i18n,meta.label)?t(meta.label):meta.label) +
      ' <span class="badge qh-feature-badge ' + fb.cls + '">' + esc(fb.text) + '</span>';
    grid.appendChild(item);
  });
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLiveRefresh(){
  if (typeof _liveRefreshCoordinator !== 'undefined' && _liveRefreshCoordinator) {
    _liveRefreshCoordinator.reset();
  }
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhDisconnectLiveSocket(){
  clearTimeout(qhEventReconnect); qhEventReconnect=null;
  const oldSocket=State.eventWs;State.eventWs=null;
  if(oldSocket){oldSocket.onopen=null;oldSocket.onmessage=null;oldSocket.onclose=null;oldSocket.onerror=null;try{oldSocket.close();}catch(_){}}
}

function qhHandleNetworkOffline() {
  State.status = null;
  qhStatusAt = null;
  ConnectionStatus.setOffline();
  renderOfflineStatus();
  renderStatusPage();
}
function qhHandleNetworkOnline() {
  loadStatus();
  loadServerInfo();
  if (AuthSession.state === 'authenticated') {
    if (!State.eventWs) setupLiveEvents();
    loadCanonicalPlaybackState();
    loadCanonicalQueue();
    scheduleLivePairingRefresh('all');
  }
}

function qhInvalidateLiveAuth(){++_authEpoch;}

// ── Dashboard ───────────────────────────────────────────────────
let qhLibraryEpoch=0, qhLibraryRead=0, qhDashboardRead=0, qhDashboardState="idle",qhDashboardPending=false;
function qhFmtInt(v) {
  if (!Number.isFinite(v)) return '—';
  if (Math.abs(v) < 10000) return String(Math.trunc(v));
  try {
    const lang = typeof _currentLang === 'string' && _currentLang ? _currentLang : undefined;
    return new Intl.NumberFormat(lang).format(v);
  } catch (_) {
    return String(v);
  }
}
function qhRenderDashboardSkeleton(cd) {
  if (!cd) return;
  if (cd.dataset.qhSkeleton === 'true' && cd.children.length === 5) return;
  cd.dataset.qhSkeleton = 'true';
  cd.innerHTML = Array.from({ length: 5 }, () =>
    '<div class="card qh-card-skeleton" aria-hidden="true"><span class="qh-skel-bar qh-skel-bar--val"></span><span class="qh-skel-bar qh-skel-bar--lbl"></span></div>'
  ).join('');
}
function qhSyncPlayingRowHighlight() {
  const activeId = State.currentTrack?.id ? String(State.currentTrack.id) : null;
  for (const tid of ['#tracks-table', '#library-table']) {
    const root = $(tid);
    if (!root) continue;
    root.querySelectorAll('tr[data-track-id]').forEach(tr => {
      const playing = !!activeId && tr.dataset.trackId === activeId;
      tr.classList.toggle('qh-track-playing', playing);
      if (playing) tr.setAttribute('aria-current', 'true');
      else tr.removeAttribute('aria-current');
    });
  }
}
async function loadDashboard() {
  if (AuthSession.state !== 'authenticated') return;
  const epoch=qhLibraryEpoch,read=++qhDashboardRead;
  qhDashboardPending=true;
  // Keep the last confirmed view while a read is in flight; errors still fail closed.
  if(qhDashboardState!=="ready"||!State.dashboard){qhDashboardState="loading";State.dashboard=null;}
  renderDashboard();
  try {
    const dashboard=await MichiAPI.dashboard();
    if(epoch!==qhLibraryEpoch||read!==qhDashboardRead||AuthSession.state!=='authenticated')return;
    if(!dashboard||typeof dashboard.library!=='object'||dashboard.library===null)throw Error('Unconfirmed dashboard');
    State.dashboard=dashboard;qhDashboardState='ready';qhDashboardPending=false;renderDashboard();updateTracksCount();
  } catch (_) {if(epoch===qhLibraryEpoch&&read===qhDashboardRead&&AuthSession.state==='authenticated'){State.dashboard=null;qhDashboardState='error';qhDashboardPending=false;renderDashboard();updateTracksCount();}}
}

// Pure contextual Hero state machine (R3-D01): deterministic state selection across
// offline, checking, anonymous, loading, error, scanning, playing, paused, stopped, empty_library, ready_idle.
function qhSelectHeroState(ctx) {
  const conn = ctx?.connState || 'online';
  const auth = ctx?.authState || 'anonymous';
  const dashState = ctx?.dashState || 'idle';
  const d = ctx?.dashboard || null;
  if (conn === 'offline' && !d) return { state: 'offline', stateKey: 'qh.legacy.offline', titleKey: 'qh.legacy.offline', detailKey: 'qh.ui.choose_song', ctaKey: 'common.retry', ctaMode: 'retry' };
  if (auth !== 'authenticated') {
    if (conn === 'checking') return { state: 'checking', stateKey: 'qh.legacy.checking', titleKey: 'common.loading', detailKey: 'auth.signin_required_desc', ctaKey: 'qh.ui.sign_in', ctaMode: 'signin' };
    return { state: 'anonymous', stateKey: 'qh.ui.auth_title', titleKey: 'auth.signin_required_title', detailKey: 'auth.signin_required_desc', ctaKey: 'qh.ui.sign_in', ctaMode: 'signin' };
  }
  if (!d) {
    if (dashState === 'error') return { state: 'error', stateKey: 'common.error', titleKey: 'error.could_not_load_dashboard', detailKey: 'qh.ui.choose_song', ctaKey: 'common.retry', ctaMode: 'retry' };
    if (dashState === 'loading') return { state: 'loading', stateKey: 'common.loading', titleKey: 'common.loading', detailKey: 'qh.ui.choose_song', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
    return { state: 'unverified', stateKey: 'qh.service.unknown', titleKey: 'qh.service.unknown', detailKey: 'qh.ui.choose_song', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
  }
  const lib = d.library || {};
  const play = d.playback || {};
  if (play.has_current) {
    const pState = play.state === 'playing' ? 'playing' : (play.state === 'paused' ? 'paused' : 'stopped');
    const stateKey = qhEnumKey(play.state, { playing: 'qh.chain.reported_playing', paused: 'qh.job.paused', stopped: 'qh.chain.reported_idle', idle: 'qh.chain.reported_idle' });
    return { state: pState, stateKey, titleText: play.title || t('qh.ui.unknown_title'), detailText: play.artist || play.album || '', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
  }
  if (ctx?.browserTrack) {
    const bt = ctx.browserTrack;
    const playing = ctx.browserPlaying === true;
    return {
      state: playing ? 'playing' : 'paused',
      stateKey: playing ? 'now_playing' : 'qh.job.paused',
      titleText: bt.title || t('qh.ui.unknown_title'),
      detailText: [bt.artist, bt.album].filter(Boolean).join(' · ') || t('qh.output.browser'),
      ctaKey: 'qh.legacy.browse_library',
      ctaMode: ''
    };
  }
  if (dashState === 'ready' && lib.tracks === 0) {
    return { state: 'empty_library', stateKey: 'qh.player.empty', titleKey: 'empty.library', detailKey: 'hero.scan_sub', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
  }
  return { state: 'ready_idle', stateKey: 'qh.player.empty', titleKey: 'qh.player.empty', detailKey: 'qh.ui.choose_song', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
}

function renderDashboard() {
  const d = State.dashboard;
  const cd = $('#dashboard-cards');
  if (!cd) return;
  document.body.dataset.qhAuth = AuthSession.state;
  if (AuthSession.state === 'authenticated') { try { localStorage.setItem('michi_ui_cards_hint', '1'); } catch (_) {} }
  else if (AuthSession.state === 'anonymous' || AuthSession.state === 'disabled') { try { localStorage.removeItem('michi_ui_cards_hint'); } catch (_) {} }
  cd.setAttribute("aria-busy",String(AuthSession.state==='authenticated'&&qhDashboardPending));
  const guide=$('#qh-dashboard-setup');if(guide)guide.hidden=!(AuthSession.state==='authenticated'&&qhDashboardState==='ready'&&d?.library?.tracks===0);
  qhRenderScan();

  const heroRoot = document.querySelector('.hero-dashboard');
  const isBrowserOut = typeof ServerPlayback === 'undefined' || ServerPlayback.outputTarget === 'browser';
  const heroModel = qhSelectHeroState({
    connState: typeof ConnectionStatus !== 'undefined' ? ConnectionStatus.state : 'online',
    authState: AuthSession.state,
    dashState: qhDashboardState,
    dashboard: d,
    browserTrack: isBrowserOut && State.currentTrack ? State.currentTrack : null,
    browserPlaying: isBrowserOut && State.audio?.paused === false,
  });
  if (heroRoot) heroRoot.dataset.qhHeroState = heroModel.state;

  const heroCta = $('#hero-primary-cta');
  if (!d) {
    const allowed=AuthSession.state==='authenticated';
    const stateEl=$('#dashboard-now-state'), titleEl=$('#dashboard-now-title'), detail=$('#dashboard-now-detail'), meta=$('#dashboard-meta');
    if (!allowed) {
      if (stateEl) stateEl.textContent = t(heroModel.stateKey);
      if (titleEl) titleEl.textContent = t(heroModel.titleKey);
      if (detail) detail.textContent = t(heroModel.detailKey);
      if (meta) meta.textContent = '';
      if (heroCta) { heroCta.textContent = t(heroModel.ctaKey); heroCta.dataset.qhHeroMode = heroModel.ctaMode || 'signin'; }
      delete cd.dataset.qhSkeleton;
      cd.replaceChildren();
    } else {
      if (stateEl) stateEl.textContent = t(heroModel.stateKey);
      if (titleEl) titleEl.textContent = t(heroModel.titleKey);
      if (detail) detail.textContent = t(heroModel.detailKey);
      if (meta) meta.textContent = '';
      if (heroCta) { heroCta.textContent = t('qh.legacy.browse_library'); delete heroCta.dataset.qhHeroMode; }
      if (qhDashboardState === 'error') {
        delete cd.dataset.qhSkeleton;
        renderEmpty(cd,fluentIcon('warning'),t('error.could_not_load_dashboard'),'');
        const retry=document.createElement('button');retry.type='button';retry.className='btn btn-ghost';retry.dataset.i18n='common.retry';retry.textContent=t('common.retry');retry.addEventListener('click',loadDashboard);cd.append(retry);
      } else {
        qhRenderDashboardSkeleton(cd);
      }
    }
    return;
  }
  delete cd.dataset.qhSkeleton;
  if (heroCta) { heroCta.textContent = t(heroModel.ctaKey); delete heroCta.dataset.qhHeroMode; }

  const lib = d.library || {};
  const health = d.health || {};

  const nowTitle = $('#dashboard-now-title');
  const nowDetail = $('#dashboard-now-detail');
  const nowState = $('#dashboard-now-state');
  if (nowTitle) nowTitle.textContent = heroModel.titleText !== undefined ? heroModel.titleText : t(heroModel.titleKey);
  if (nowDetail) nowDetail.textContent = heroModel.detailText !== undefined ? heroModel.detailText : t(heroModel.detailKey);
  if (nowState) nowState.textContent = t(heroModel.stateKey);

  function fmtHours(ms) {
    if (!ms && ms !== 0) return '—';
    const h = Math.floor(ms / 3600000);
    return qhFmtInt(h) + 'h';
  }

  function val(v) { return Number.isFinite(v) && v>=0 ? esc(qhFmtInt(v)) : '—'; }

  const markup =
    '<div class="card"><div class="card-icon">' + fluentIcon('streaming') + '</div><div class="card-value">' + val(lib.tracks) + '</div><div class="card-label">' + esc(t('qh.ui.tracks')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('album') + '</div><div class="card-value">' + val(lib.albums) + '</div><div class="card-label">' + esc(t('qh.ui.albums')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('person') + '</div><div class="card-value">' + val(lib.artists) + '</div><div class="card-label">' + esc(t('qh.ui.artists')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('clock') + '</div><div class="card-value">' + fmtHours(lib.total_duration_ms) + '</div><div class="card-label">' + esc(t('qh.music.duration')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('folder') + '</div><div class="card-value">' + val(health.missing_files) + '</div><div class="card-label">' + esc(t('qh.ui.missing_files')) + ' ' + (Number.isSafeInteger(health.missing_files)&&health.missing_files>=0 ? (health.missing_files === 0 ? '<span class="badge stable">' + esc(t('qh.ui.healthy')) + '</span>' : '<span class="badge error">' + esc(t('qh.ui.attention')) + '</span>') : '') + '</div></div>';

  if(cd.innerHTML!==markup)cd.innerHTML=markup;
  var meta = $('#dashboard-meta');
  if (meta) {
    var statusText = {
      online: 'qh.legacy.online',
      degraded: 'qh.maint.health_degraded',
      checking: 'qh.legacy.checking',
      offline: 'qh.legacy.offline',
    }[ConnectionStatus.state] || 'qh.legacy.offline';
    meta.textContent = t(statusText) + ' · v' + (State.serverInfo?.version || '--') +
      (Number.isSafeInteger(lib.tracks) ? ' · ' + t('qh.ui.tracks') + ': ' + qhFmtInt(lib.tracks) : '') +
      (qhDashboardPending ? ' · ' + t('common.loading') : '');
  }
}

// ── Tracks & Library ────────────────────────────────────────────
let qhViewRead=0;
let qhCatalogState='idle',qhLibraryView={kind:'catalog',state:'idle'};
const QH_LIBRARY_PAGE=100;
let qhCatalogOffset=0,qhCatalogPage=null,qhCatalogHasNext=false,qhCatalogPending=false,qhCatalogPageError=false,qhViewOffset=0;
let qhCatalogCursors=[null],qhCatalogNextCursor=null,qhCatalogStaleCursor=false;
let qhLibraryMode='songs',qhAlbumsList=[],qhAlbumsState='idle',qhAlbumsRead=0;
// Playlist mutations may request a projection update, but never replace view state directly.
function qhRenameLibraryPlaylist(id,name){
  if(qhLibraryView.kind!=='playlist'||qhLibraryView.id!==id)return false;
  qhLibraryView={...qhLibraryView,name};qhRenderLibrary(false);return true;
}
function qhRemoveLibraryPlaylist(id){
  if(qhLibraryView.kind!=='playlist'||qhLibraryView.id!==id)return false;
  qhReturnCatalog();return true;
}
function qhLibraryRows(){return qhLibraryView.kind==='catalog'?State.tracks:State.tracks.slice(qhViewOffset,qhViewOffset+QH_LIBRARY_PAGE);}
let qhCatalogRefreshOwner=null,qhCatalogRefreshStale=false,qhCatalogRevision=0;
function qhCancelCatalogRefresh(){const owner=qhCatalogRefreshOwner;qhCatalogRefreshOwner=null;if(owner)owner.resolve(false);qhCatalogRefreshStale=false;++qhCatalogRevision;}
function qhResetCatalogPagination(){qhCancelCatalogRefresh();qhCatalogOffset=0;qhCatalogPage=null;qhCatalogHasNext=false;qhCatalogPending=false;qhCatalogPageError=false;qhViewOffset=0;qhCatalogCursors=[null];qhCatalogNextCursor=null;qhCatalogStaleCursor=false;const banner=$('#qh-library-stale-banner');if(banner)banner.hidden=true;}
function qhReloadStaleCatalog(){qhCatalogStaleCursor=false;const banner=$('#qh-library-stale-banner');if(banner)banner.hidden=true;return loadTracks(0,false);}
function qhRenderStaleBanner(){const banner=$('#qh-library-stale-banner');if(banner)banner.hidden=!qhCatalogStaleCursor;}
function qhSwitchLibraryMode(mode){
  const next=mode==='albums'?'albums':'songs';
  qhLibraryMode=next;
  const songsTab=$('#qh-lib-tab-songs'),albumsTab=$('#qh-lib-tab-albums');
  if(songsTab){songsTab.classList.toggle('active',next==='songs');songsTab.setAttribute('aria-selected',String(next==='songs'));songsTab.tabIndex=next==='songs'?0:-1;}
  if(albumsTab){albumsTab.classList.toggle('active',next==='albums');albumsTab.setAttribute('aria-selected',String(next==='albums'));albumsTab.tabIndex=next==='albums'?0:-1;}
  const grid=$('#qh-albums-grid'),table=$('#library-table');
  if(next==='albums'){
    qhActiveAlbumMeta=null;qhRenderAlbumDetailHeader();
    if(grid)grid.hidden=false;if(table)table.hidden=true;
    for(const suffix of ['','-top']){const bar=$('#qh-library-pagination'+suffix);if(bar)bar.hidden=true;}
    const ctx=$('#qh-library-context');if(ctx)ctx.textContent=t('qh.music.tab_albums');
    const back=$('#qh-library-back');if(back)back.hidden=true;
    if(qhAlbumsState==='ready'&&qhAlbumsList.length){qhRenderAlbumsGrid();}else{void qhLoadAlbums();}
  }else{
    qhActiveAlbumMeta=null;qhRenderAlbumDetailHeader();
    if(grid)grid.hidden=true;if(table)table.hidden=false;
    qhRenderLibrary(false);
  }
}
async function qhLoadAlbums(){
  if(!canPerformProtectedAction())return;
  const grid=$('#qh-albums-grid');if(!grid)return;
  const epoch=qhLibraryEpoch,read=++qhAlbumsRead;
  const current=()=>epoch===qhLibraryEpoch&&read===qhAlbumsRead&&AuthSession.state==='authenticated';
  qhAlbumsState='loading';
  renderEmpty(grid,fluentIcon('clock'),t('common.loading'),'','common.loading');
  try{
    const resp=await MichiAPI.albums({limit:100,cancelKey:'library-albums'});
    if(!current())return;
    const albums=Array.isArray(resp?.albums)?resp.albums:[];
    qhAlbumsList=albums;qhAlbumsState='ready';
    qhRenderAlbumsGrid();
  }catch(_){
    if(!current())return;
    qhAlbumsState='error';
    renderEmpty(grid,fluentIcon('warning'),t('common.error'),'','common.error');
  }
}
function qhRenderAlbumsGrid(){
  const grid=$('#qh-albums-grid');if(!grid)return;
  grid.replaceChildren();
  if(!qhAlbumsList.length){renderEmpty(grid,fluentIcon('album'),t('empty.library'),'');return;}
  for(const alb of qhAlbumsList){
    const card=document.createElement('button');card.type='button';card.className='qh-album-card';
    card.dataset.albumId=String(alb.id||'');
    const art=document.createElement('div');art.className='qh-album-art';
    if(typeof alb.artwork_id==='string'&&alb.artwork_id){
      const img=document.createElement('img');img.className='michi-artwork';img.alt='';img.loading='lazy';img.decoding='async';
      img.setAttribute('src','/api/v1/artwork/'+encodeURIComponent(alb.artwork_id));
      art.append(img);
    }else{
      art.innerHTML=fluentIcon('album');
    }
    const info=document.createElement('div');info.className='qh-album-copy';
    const title=document.createElement('strong');title.textContent=alb.title||alb.name||'—';
    const yearTxt=Number.isSafeInteger(alb.year)&&alb.year>0?String(alb.year):'';
    const sub=document.createElement('span');sub.textContent=[alb.artist,yearTxt,Number.isFinite(alb.track_count)?t('qh.music.tracks_count',{n:qhFmtInt(alb.track_count)}):''].filter(Boolean).join(' · ')||'—';
    info.append(title,sub);card.append(art,info);
    card.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&card.isConnected)void qhOpenAlbumDetail(alb);});
    grid.append(card);
  }
}
let qhActiveAlbumMeta=null;
function qhRenderAlbumDetailHeader(){
  const hdr=$('#qh-album-detail-header');if(!hdr)return;
  if(AuthSession.state!=='authenticated'||qhLibraryMode!=='songs'||qhLibraryView.kind!=='album'||!qhActiveAlbumMeta){
    hdr.hidden=true;hdr.replaceChildren();return;
  }
  const alb=qhActiveAlbumMeta;
  hdr.hidden=false;hdr.replaceChildren();
  const art=document.createElement('div');art.className='qh-album-detail-art';
  if(typeof alb.artwork_id==='string'&&alb.artwork_id){
    const img=document.createElement('img');img.className='michi-artwork';img.alt='';img.loading='lazy';img.decoding='async';
    img.setAttribute('src','/api/v1/artwork/'+encodeURIComponent(alb.artwork_id));
    art.append(img);
  }else{
    art.innerHTML=fluentIcon('album');
  }
  const copy=document.createElement('div');copy.className='qh-album-detail-copy';
  const title=document.createElement('h3');title.className='qh-album-detail-title';title.textContent=alb.title||alb.name||'—';
  const yearTxt=Number.isSafeInteger(alb.year)&&alb.year>0?String(alb.year):'';
  const countVal=qhLibraryView.state==='ready'?State.tracks.length:(Number.isFinite(alb.track_count)?alb.track_count:null);
  const sub=document.createElement('p');sub.className='qh-album-detail-meta';
  sub.textContent=[alb.artist,yearTxt,countVal!==null?t('qh.music.tracks_count',{n:qhFmtInt(countVal)}):''].filter(Boolean).join(' · ')||'—';
  const actions=document.createElement('div');actions.className='qh-album-detail-actions';
  const playBtn=document.createElement('button');playBtn.type='button';playBtn.className='btn btn-primary btn-sm';playBtn.id='qh-album-play-btn';
  playBtn.innerHTML=fluentIcon('play')+'<span>'+esc(t('common.play'))+'</span>';
  playBtn.disabled=qhLibraryView.state!=='ready'||!State.tracks.length;
  playBtn.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&State.tracks.length&&typeof playTrack==='function')void playTrack(0);});
  const backBtn=document.createElement('button');backBtn.type='button';backBtn.className='btn btn-ghost btn-sm';backBtn.id='qh-album-back-btn';
  backBtn.innerHTML=fluentIcon('back')+'<span>'+esc(t('qh.music.tab_albums'))+'</span>';
  const retId=String(alb.id||'');
  backBtn.addEventListener('click',()=>{
    qhActiveAlbumMeta=null;hdr.hidden=true;hdr.replaceChildren();
    qhSwitchLibraryMode('albums');
    document.querySelector('#qh-albums-grid .qh-album-card[data-album-id="'+CSS.escape(retId)+'"]')?.focus();
  });
  actions.append(playBtn,backBtn);
  copy.append(title,sub,actions);
  hdr.append(art,copy);
}
async function qhOpenAlbumDetail(alb){
  if(!canPerformProtectedAction()||!alb?.id)return;
  qhActiveAlbumMeta={id:alb.id,title:alb.title||alb.name||'',artist:alb.artist||'',year:alb.year,artwork_id:alb.artwork_id||null,track_count:alb.track_count};
  qhLibraryMode='songs';
  const grid=$('#qh-albums-grid'),table=$('#library-table');
  if(grid)grid.hidden=true;if(table)table.hidden=false;
  const songsTab=$('#qh-lib-tab-songs'),albumsTab=$('#qh-lib-tab-albums');
  if(songsTab){songsTab.classList.remove('active');songsTab.setAttribute('aria-selected','false');}
  if(albumsTab){albumsTab.classList.add('active');albumsTab.setAttribute('aria-selected','true');}
  return qhOpenLibraryView('album',{id:alb.id,name:alb.title||alb.name||''},async()=>{
    const detail=await MichiAPI.album(alb.id);
    return {tracks:Array.isArray(detail?.tracks)?detail.tracks:[]};
  });
}
function qhCatalogRows(){return qhCatalogPage??State.allTracks;}
function qhRenderLibraryPagination(){
  const catalog=qhLibraryView.kind==='catalog',offset=catalog?qhCatalogOffset:qhViewOffset,hasNext=catalog?qhCatalogHasNext:offset+QH_LIBRARY_PAGE<State.tracks.length;
  const ready=AuthSession.state==='authenticated'&&qhLibraryView.state==='ready',busy=catalog&&qhCatalogPending,error=catalog&&(qhCatalogPageError||qhCatalogRefreshStale);
  for(const suffix of ['', '-top']){
    const bar=$('#qh-library-pagination'+suffix),prev=$('#qh-library-prev'+suffix),next=$('#qh-library-next'+suffix),status=$('#qh-library-page-status'+suffix);if(!bar||!prev||!next||!status)continue;
    bar.hidden=!ready||(!offset&&!hasNext&&!busy&&!error);prev.disabled=!ready||offset===0||busy;next.disabled=!ready||!hasNext||busy;
    status.textContent=!ready?'':busy?t('common.loading'):error?t('common.error'):t('qh.music.page_range',{start:offset+1,end:offset+qhLibraryRows().length});
  }
}
async function qhPageLibrary(step){
  if(![1,-1].includes(step)||AuthSession.state!=='authenticated'||!canPerformProtectedAction()||qhLibraryView.state!=='ready'||(qhLibraryView.kind==='catalog'&&qhCatalogPending))return;
  const before=document.activeElement,epoch=qhLibraryEpoch,viewRead=qhViewRead,kind=qhLibraryView.kind;
  const catalog=kind==='catalog',previous=catalog?qhCatalogOffset:qhViewOffset;
  if(catalog){
    if((step===-1&&previous===0)||(step===1&&!qhCatalogHasNext))return;
    await loadTracks(previous+step*QH_LIBRARY_PAGE,true);
  }else{
    const offset=previous+step*QH_LIBRARY_PAGE;if(offset<0||offset>=State.tracks.length)return;
    qhViewOffset=offset;qhRenderLibrary(false);
  }
  // Keep the user in the controls after an asynchronous read, but never steal focus from another view.
  const newOffset=catalog?qhCatalogOffset:qhViewOffset;
  if(epoch!==qhLibraryEpoch||viewRead!==qhViewRead||kind!==qhLibraryView.kind||currentSection!=='library'||!before?.closest('.qh-page-nav')||!(document.activeElement===document.body||document.activeElement?.closest('.qh-page-nav')))return;
  const suffix=newOffset!==previous?'-top':before.id.endsWith('-top')?'-top':'';
  const target=$(step>0?'#qh-library-next'+suffix:'#qh-library-prev'+suffix),fallback=$(step>0?'#qh-library-prev'+suffix:'#qh-library-next'+suffix);
  if(target&&!target.disabled)target.focus();else if(fallback&&!fallback.disabled)fallback.focus();else $('#library-table .qh-song-details')?.focus();
}
function qhBindPagination(){for(const suffix of ['', '-top'])for(const [direction,step] of [['prev',-1],['next',1]]){const el=$('#qh-library-'+direction+suffix);if(el&&!el.dataset.qhBound){el.dataset.qhBound='true';el.addEventListener('click',()=>qhPageLibrary(step));}}}

function qhTracksValid(raw){return Array.isArray(raw?.tracks)&&raw.tracks.every(item=>qhValidTrackId(item?.id));}
function qhMergeTrack(track){
  if(!qhValidTrackId(track?.id))return;
  for(const list of [State.allTracks,State.tracks,qhCatalogRows()])for(const item of list)if(item.id===track.id){item.starred=track.starred;item.rating=track.rating;}
  ++qhCatalogRevision;qhRenderLibrary();
}
function qhRenderLibrary(refreshDashboard=true){
  updateTracksCount();
  // Dashboard owns the first catalog page; view-only navigation must not replace its DOM.
  if(refreshDashboard)renderTracks(State.allTracks,'tracks-table', {kind:'catalog',state:qhCatalogState});
  if(qhLibraryMode==='albums'){qhRenderAlbumDetailHeader();qhRenderStaleBanner();return;}
  qhRenderAlbumDetailHeader();
  renderTracks(qhLibraryRows(),'library-table',qhLibraryView,State.tracks);qhBindPagination();qhRenderLibraryPagination();qhRenderStaleBanner();
  const context=$('#qh-library-context');if(context)context.textContent=qhLibraryView.kind==='search'?t('qh.music.showing',{n:qhLibraryRows().length,total:State.tracks.length}):(qhLibraryView.kind==='playlist'||qhLibraryView.kind==='album')?qhLibraryView.name||'':t('qh.music.catalog');
  if(context&&qhLibraryView.state!=='ready')context.textContent=qhLibraryView.state==='loading'?t('common.loading'):qhLibraryView.state==='error'?t('common.error'):'';
  const back=$('#qh-library-back');if(back)back.hidden=qhLibraryView.kind==='catalog';
  const chip=$('#qh-library-search-chip');
  if(chip){
    if(qhLibraryView.kind==='search'&&qhLibraryView.query){
      chip.hidden=false;chip.textContent='';
      const qSpan=document.createElement('span');qSpan.textContent='"'+String(qhLibraryView.query)+'"';
      const clr=document.createElement('button');clr.type='button';clr.className='qh-search-chip-clear';clr.innerHTML=fluentIcon('dismiss');
      qhLocaleLabel(clr,'common.close');
      clr.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&clr.isConnected)qhReturnCatalog(true);});
      chip.append(qSpan,clr);
    }else{
      chip.hidden=true;chip.textContent='';
    }
  }
}
async function qhReadCatalogPage(offset,cursorToken){
  const params=cursorToken?{limit:QH_LIBRARY_PAGE,cursor:cursorToken}:{limit:QH_LIBRARY_PAGE+1,offset};
  const raw=await MichiAPI.tracks(params);
  if(!qhTracksValid(raw)||raw.tracks.length>QH_LIBRARY_PAGE+1||new Set(raw.tracks.map(x=>x.id)).size!==raw.tracks.length)throw Error('Unconfirmed catalog');
  const nextCursor=typeof raw.next_cursor_token==='string'&&raw.next_cursor_token?raw.next_cursor_token:null;
  const hasNext=nextCursor!==null||raw.tracks.length>QH_LIBRARY_PAGE||raw.has_more===true;
  return {rows:raw.tracks.slice(0,QH_LIBRARY_PAGE),hasNext,nextCursor};
}
function qhSameCatalogRows(a,b){return JSON.stringify(a)===JSON.stringify(b);}
// Initial load/page turns retain their own authority. Live/scan invalidations
// use one session-owned drain, with at most one pending trailing refresh.
function qhRefreshCatalog(){
  if(AuthSession.state!=='authenticated')return Promise.resolve(false);
  if(!qhCatalogRefreshOwner){
    let resolve;const promise=new Promise(r=>resolve=r);
    qhCatalogRefreshOwner={epoch:qhLibraryEpoch,dirty:true,running:false,promise,resolve,result:false};
  }
  const owner=qhCatalogRefreshOwner;owner.dirty=true;qhDrainCatalogRefresh();return owner.promise;
}
async function qhDrainCatalogRefresh(){
  const owner=qhCatalogRefreshOwner;
  const active=()=>owner&&qhCatalogRefreshOwner===owner&&owner.epoch===qhLibraryEpoch&&AuthSession.state==='authenticated';
  if(!active()||owner.running||qhCatalogPending)return;
  owner.running=true;
  try{
    while(active()&&owner.dirty&&!qhCatalogPending){
      owner.dirty=false;
      if(qhCatalogState!=='ready'){await Promise.allSettled([loadDashboard(),loadTracks()]);if(active())owner.result=qhCatalogState==='ready';continue;}
      const read=qhLibraryRead,revision=qhCatalogRevision,offset=qhCatalogOffset;
      // Do not supersede an intentional page turn or overwrite a confirmed mutation.
      const current=()=>active()&&read===qhLibraryRead&&revision===qhCatalogRevision&&offset===qhCatalogOffset&&!qhCatalogPending;
      const results=(await Promise.allSettled([qhReadCatalogPage(0),...(offset?[qhReadCatalogPage(offset)]:[]),loadDashboard()])).slice(0,offset?2:1);
      if(!active())return;
      if(!current()){owner.dirty=true;continue;}
      try{
        if(results.some(r=>r.status!=='fulfilled'))throw Error('Catalog refresh failed');
        const first=results[0].value,visible=offset?results[1].value:first;
        // Offset API has no snapshot token. Reject an obvious inconsistent pair.
        if(offset&&visible.rows.length&&(!first.hasNext||visible.rows.some(t=>first.rows.some(f=>f.id===t.id))))throw Error('Inconsistent catalog pages');
        // Empty former page: return to the verified first page, not an invented last offset.
        const fallback=offset>0&&!visible.rows.length,selected=fallback?first:visible;
        const dashboardChanged=!qhSameCatalogRows(State.allTracks,first.rows);
        const pageChanged=fallback||!qhSameCatalogRows(qhCatalogRows(),selected.rows);
        if(dashboardChanged)State.allTracks=first.rows;
        if(pageChanged)qhCatalogPage=selected.rows;
        if(fallback)qhCatalogOffset=0;
        qhCatalogHasNext=selected.hasNext;qhCatalogRefreshStale=false;qhCatalogPageError=false;owner.result=true;
        if(qhLibraryView.kind==='catalog'){
          if(pageChanged)State.tracks=qhCatalogRows();
          if(pageChanged){qhRenderLibrary(dashboardChanged);continue;}
        }
        if(dashboardChanged)renderTracks(State.allTracks,'tracks-table',{kind:'catalog',state:qhCatalogState});
        updateTracksCount();qhRenderLibraryPagination();
      }catch(_){if(current()){qhCatalogRefreshStale=true;owner.result=false;updateTracksCount();qhRenderLibraryPagination();}}
    }
  }finally{
    owner.running=false;
    if(active()&&!owner.dirty){qhCatalogRefreshOwner=null;owner.resolve(owner.result);}
  }
}
async function loadTracks(offset=0,turnPage=false) {
  if(AuthSession.state!=='authenticated'||!Number.isSafeInteger(offset)||offset<0)return;
  const epoch=qhLibraryEpoch,read=++qhLibraryRead,viewRead=qhViewRead;
  const current=()=>epoch===qhLibraryEpoch&&read===qhLibraryRead&&AuthSession.state==='authenticated';
  qhCatalogPending=true;qhCatalogPageError=false;let dashboardChanged=!turnPage,committed=false;
  if(!turnPage){qhCatalogRefreshStale=false;qhCatalogStaleCursor=false;qhCatalogCursors=[null];qhCatalogNextCursor=null;qhCatalogState='loading';if(qhLibraryView.kind==='catalog'){qhLibraryView={kind:'catalog',state:'loading'};State.tracks=[];} State.allTracks=[];qhCatalogPage=null;qhCatalogOffset=0;qhCatalogHasNext=false;qhRenderLibrary();}else qhRenderLibraryPagination();
  try{
    const pageIdx=Math.floor(offset/QH_LIBRARY_PAGE);
    const cursorToken=turnPage?(qhCatalogCursors[pageIdx]||(offset>qhCatalogOffset?qhCatalogNextCursor:null)):null;
    const result=await qhReadCatalogPage(offset,cursorToken);if(!current())return;
    if(turnPage&&(qhLibraryView.kind!=='catalog'||qhViewRead!==viewRead))return;
    if(turnPage&&offset>0&&!result.rows.length)throw Error('Catalog changed');
    const page=result.rows;
    if(offset===0){State.allTracks=page;dashboardChanged=true;qhCatalogCursors=[null];}
    else if(cursorToken){qhCatalogCursors[pageIdx]=cursorToken;}
    qhCatalogNextCursor=result.nextCursor||null;
    if(qhCatalogNextCursor)qhCatalogCursors[pageIdx+1]=qhCatalogNextCursor;
    qhCatalogStaleCursor=false;
    committed=true;
    qhCatalogPage=page;qhCatalogOffset=offset;qhCatalogHasNext=result.hasNext;qhCatalogState='ready';
    if(qhLibraryView.kind==='catalog'){State.tracks=page;qhLibraryView={kind:'catalog',state:'ready'};}
  }catch(err){if(current()){if(err?.status===409||err?.code==='STALE_CURSOR'){qhCatalogStaleCursor=true;}if(turnPage){if(qhLibraryView.kind==='catalog'&&qhViewRead===viewRead)qhCatalogPageError=true;}else{qhCatalogState='error';if(qhLibraryView.kind==='catalog')qhLibraryView={kind:'catalog',state:'error'};}}}
  finally{if(current()){qhCatalogPending=false;if(turnPage&&!committed){qhRenderLibraryPagination();qhRenderStaleBanner();}else qhRenderLibrary(dashboardChanged);qhDrainCatalogRefresh();}}
}
function qhReturnCatalog(clearInput=true){
  ++qhViewRead;const input=$('#search-input');if(input&&clearInput)input.value='';
  qhLibraryMode='songs';
  const grid=$('#qh-albums-grid'),table=$('#library-table');if(grid)grid.hidden=true;if(table)table.hidden=false;
  const songsTab=$('#qh-lib-tab-songs'),albumsTab=$('#qh-lib-tab-albums');
  if(songsTab){songsTab.classList.add('active');songsTab.setAttribute('aria-selected','true');songsTab.tabIndex=0;}
  if(albumsTab){albumsTab.classList.remove('active');albumsTab.setAttribute('aria-selected','false');albumsTab.tabIndex=-1;}
  qhLibraryView={kind:'catalog',state:qhCatalogState};State.tracks=qhCatalogRows();qhViewOffset=0;qhRenderLibrary(false);
  if(qhCatalogState==='error'||qhCatalogState==='idle')return loadTracks();
}
function updateTracksCount(){
  const el1=$('#tracks-count'),el2=$('#library-meta');const lib=State.dashboard?.library;
  if(el1)el1.textContent=qhCatalogState==='ready'?t('qh.music.showing',{n:qhFmtInt(Math.min(State.allTracks.length,100)),total:Number.isFinite(lib?.tracks)?qhFmtInt(lib.tracks):'—'})+(qhCatalogRefreshStale?' · '+t('common.error'):''):'—';
  if(el2)el2.textContent=qhLibraryView.kind==='catalog'&&qhCatalogState==='ready'?t('qh.music.page_range',{start:State.tracks.length?qhFmtInt(qhCatalogOffset+1):0,end:qhFmtInt(qhCatalogOffset+State.tracks.length)})+(qhCatalogRefreshStale?' · '+t('common.error'):''):'';
}
function renderTracks(tracks,tableId,view={kind:'catalog',state:'idle'},queueTracks=tracks){
  const container=$('#'+(tableId||'tracks-table'));if(!container)return;
  if(AuthSession.state!=='authenticated'){renderEmpty(container,fluentIcon('lock'),t('auth.signin_required_title'),t('auth.signin_required_desc'),'auth.signin_required_title','auth.signin_required_desc');return;}
  if(view.state==='loading'||view.state==='idle'){renderEmpty(container,fluentIcon('clock'),t('common.loading'),'','common.loading');return;}
  if(view.state==='error'){renderEmpty(container,fluentIcon('warning'),t('common.error'),'','common.error');const b=document.createElement('button');b.type='button';b.className='btn btn-primary';b.textContent=t('common.retry');b.addEventListener('click',()=>view.kind==='search'?handleSearch(view.query):view.kind==='playlist'?openPlaylistTracks(view.id,view.name):loadTracks());container.append(b);return;}
  if(!tracks?.length){
    const isLib=container.id==='library-table',dashSetupVisible=container.id==='tracks-table'&&$('#qh-dashboard-setup')&&!$('#qh-dashboard-setup').hidden;
    if(view.kind==='catalog'&&dashSetupVisible){
      renderEmpty(container,fluentIcon('history'),t('empty.no_history'),t('qh.ui.choose_song'),'empty.no_history','qh.ui.choose_song');
      return;
    }
    renderEmpty(container,fluentIcon(view.kind==='catalog'?'library':'search'),view.kind==='catalog'?t('empty.library'):t('qh.music.no_results'),'');if(view.kind==='catalog'){
    const items=dashSetupVisible?[]:isLib?[['qh.operation.import',()=>{showSection('settings');qhFindNavigate('library','#settings-file-input');}]]:[['qh.operation.scan',()=>{showSection('scan');handleScan();}],['qh.operation.import',()=>{showSection('settings');qhFindNavigate('library','#settings-file-input');}]];
    if(items.length){const actions=document.createElement('div');actions.className='qh-empty-actions';for(const [key,fn] of items){const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';b.textContent=t(key);b.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&b.isConnected)fn();});actions.append(b);}container.append(actions);}
  }return;}
  const focused=document.activeElement,focusedRow=focused?.closest?.('tr[data-track-id]');
  const focusId=focusedRow&&container.contains(focusedRow)?focusedRow.dataset.trackId:null;
  const focusAction=focusId?focused.dataset.qhTrackAction:null;
  const expandedIds=new Set(Array.from(container.querySelectorAll('tr[data-track-id] .qh-song-actions[data-expanded="true"]')).map(el=>el.closest('tr').dataset.trackId));
  // Capture this render's identities and ordering. Never reinterpret an index against State.tracks.
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,snapshot=tracks.slice(0,100).map(track=>({...track})),queue=queueTracks.slice();
  const table=document.createElement('table');table.className='qh-music-table';
  const head=document.createElement('thead');head.innerHTML='<tr><th scope="col">'+esc(t('qh.music.song'))+'</th><th scope="col">'+esc(t('qh.music.duration'))+'</th><th scope="col">'+esc(t('qh.music.actions'))+'</th></tr>';table.append(head);
  const body=document.createElement('tbody');
  // Parse only static, allowlisted markup once per render. Track metadata is
  // assigned as text/encoded URL on clones, never interpolated into HTML.
  const template=document.createElement('template');
  template.innerHTML='<tr><td class="qh-song"><button type="button" class="qh-song-details" data-qh-track-action="details"><span class="qh-song-art">'+fluentIcon('streaming')+'</span><span class="qh-song-copy"><strong></strong><span></span><span class="qh-song-compact-duration"></span></span></button></td><td class="qh-song-duration"></td><td class="qh-song-actions"><div class="qh-track-actions">'+
    '<button type="button" class="btn btn-ghost qh-track-action" data-qh-track-action="play">'+fluentIcon('play')+'</button>'+
    '<button type="button" class="btn btn-ghost qh-track-action qh-track-more" data-qh-track-action="more">'+fluentIcon('menu')+'</button>'+
    '<button type="button" class="btn btn-ghost qh-track-action qh-track-secondary" data-qh-track-action="favorite">'+fluentIcon('star')+'</button>'+
    '<button type="button" class="btn btn-ghost qh-track-action qh-track-secondary" data-qh-track-action="queue">'+fluentIcon('add')+'</button></div></td></tr>';
  const rowTracks=new WeakMap();
  const setExpanded=(actions,more,open)=>{actions.dataset.expanded=String(open);more.setAttribute('aria-expanded',String(open));};
  const currentRow=row=>epoch===qhLibraryEpoch&&generation===AuthSession.generation&&AuthSession.state==='authenticated'&&table.isConnected&&table.parentElement===container&&body.parentElement===table&&row?.parentElement===body&&rowTracks.has(row);
  for(const track of snapshot){
    const tr=template.content.firstElementChild.cloneNode(true);tr.dataset.trackId=track.id;
    const [song,duration,actions]=tr.children,details=song.firstElementChild,copy=details.lastElementChild;
    if(typeof track.artwork_id==='string'&&track.artwork_id){const img=document.createElement('img');img.className='michi-artwork qh-song-art';img.alt='';img.loading='lazy';img.decoding='async';img.setAttribute('src','/api/v1/artwork/'+encodeURIComponent(track.artwork_id));details.firstElementChild.replaceWith(img);}
    copy.children[0].textContent=track.title||'—';copy.children[1].textContent=[track.artist,track.album,track.format].filter(Boolean).join(' · ')||'—';
    duration.textContent=Number.isFinite(track.duration_ms)?fmtDur(track.duration_ms):'—';copy.children[2].textContent=duration.textContent;
    rowTracks.set(tr,track);
    const [play,more,favorite,add]=actions.firstElementChild.children;
    setExpanded(actions,more,expandedIds.has(track.id));
    if(track.starred)favorite.firstElementChild.className='ui-icon fluent-star-filled';
    favorite.setAttribute('aria-pressed',String(!!track.starred));
    qhLocaleLabel(play,'common.play');qhLocaleLabel(more,'qh.music.actions');
    qhLocaleLabel(favorite,'qh.music.favorite');qhLocaleLabel(add,'qh.music.queue');
    body.append(tr);
  }
  // One delegated pair per table; identity is tied to the actual row, not a
  // mutable index or dataset. Removed rows and obsolete tables cannot dispatch.
  body.addEventListener('click',event=>{
    const button=event.target?.closest?.('button[data-qh-track-action]'),row=button?.closest('tr');
    if(!currentRow(row)||button.disabled)return;const track=rowTracks.get(row);
    switch(button.dataset.qhTrackAction){
      case 'details':qhOpenTrackDetail(track);break;
      case 'play':qhPlayTrack(track,queue);break;
      case 'favorite':qhToggleStar(track);break;
      case 'queue':qhAddToQueue(track);break;
      case 'more':{const actions=button.closest('.qh-song-actions');if(actions)setExpanded(actions,button,actions.dataset.expanded!=='true');break;}
    }
  });
  body.addEventListener('keydown',event=>{
    if(event.key!=='Escape')return;const actions=event.target?.closest?.('.qh-song-actions'),row=actions?.closest('tr');
    if(!currentRow(row)||actions.dataset.expanded!=='true')return;const more=actions.querySelector('[data-qh-track-action="more"]');
    if(more?.getClientRects().length){event.preventDefault();event.stopPropagation();setExpanded(actions,more,false);more.focus();}
  });
  table.append(body);container.replaceChildren(table);
  qhSyncPlayingRowHighlight();
  if(focusId&&focusAction){const rows=Array.from(body.querySelectorAll('tr')).filter(row=>row.dataset.trackId===focusId);if(rows.length===1){const next=Array.from(rows[0].querySelectorAll('button')).find(button=>button.dataset.qhTrackAction===focusAction);if(next?.getClientRects().length)next.focus();else rows[0].querySelector('.qh-song-details')?.focus();}}
}
async function toggleStar(idx){return qhToggleStar(State.tracks[idx]);}
async function qhToggleStar(track){
  if(!canPerformProtectedAction()||!qhValidTrackId(track?.id)||qhTrackMutations.has(track.id))return;
  const id=track.id,next=!track.starred,epoch=qhLibraryEpoch,token={};qhTrackMutations.set(id,token);
  const current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated'&&qhTrackMutations.get(id)===token;
  try{await MichiAPI.starTrack(id,next);if(!current())return;const confirmed=await MichiAPI.track(id);if(!current())return;if(confirmed?.id!==id||confirmed.starred!==next)throw Error('Unconfirmed favorite');qhMergeTrack(confirmed);showToast(t('toast.saved'),false,'toast.saved');}
  catch(_){if(current())showToast(t('common.error'),true,'common.error');}finally{if(qhTrackMutations.get(id)===token)qhTrackMutations.delete(id);}
}
// ── Search ──────────────────────────────────────────────────────
function isAdvancedQuery(q){return /(artist|album|genre|format|year|rating):/.test(q);}
async function qhOpenLibraryView(kind,meta,request,retryRequest){
  if(!canPerformProtectedAction())return;
  if(currentSection!=='library')showSection('library');
  if(kind!=='album')qhActiveAlbumMeta=null;
  const epoch=qhLibraryEpoch,read=++qhViewRead;
  const current=()=>epoch===qhLibraryEpoch&&read===qhViewRead&&AuthSession.state==='authenticated';
  qhLibraryView={kind,...meta,state:'loading'};qhViewOffset=0;State.tracks=[];qhRenderLibrary(false);
  try{
    let raw;
    try{raw=await request();}
    catch(err){
      // SD03/SD05: On 409 STALE_CURSOR (e.g. search_v1 -> search_v2 upgrade), preserve query & focus
      // and perform strictly ONE bounded page-1 retry; never mask 400/403 security errors.
      if(retryRequest&&current()&&(err?.status===409||err?.code==='STALE_CURSOR')){
        raw=await retryRequest();
      }else{throw err;}
    }
    if(!current())return;
    if(!qhTracksValid(raw)||(kind==='playlist'&&raw.playlist?.id!==meta.id))throw Error('Unconfirmed results');
    State.tracks=raw.tracks;qhLibraryView={kind,...meta,state:'ready'};qhRenderLibrary(false);
  }
  catch(_){if(current()){qhLibraryView={kind,...meta,state:'error'};qhRenderLibrary(false);}}
}
async function handleSearch(explicit){
  if(!canPerformProtectedAction())return;
  const q=typeof explicit==='string'?explicit:$('#search-input')?.value.trim();
  if(!q)return qhReturnCatalog();
  const input=$('#search-input');if(input)input.value=q;
  const exec=()=>isAdvancedQuery(q)?MichiAPI.searchAdvanced(q):MichiAPI.search(q);
  return qhOpenLibraryView('search',{query:q},exec,exec);
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.id === 'search-input') handleSearch();
});
document.addEventListener('input',e=>{if(e.target.id==='search-input'&&qhLibraryView.kind==='search'&&qhLibraryView.state==='loading'&&e.target.value.trim()!==qhLibraryView.query)qhReturnCatalog(false);});

// ── Scan ────────────────────────────────────────────────────────
let qhScanEpoch=0, qhScanBusy=false, qhScanResult=null;
function qhClassifyScan(r) {
  return r?.status==='ok' && Number.isSafeInteger(r.scanned) && r.scanned>=0 && Number.isSafeInteger(r.saved) && r.saved>=0
    ? {state:'reported',scanned:r.scanned,saved:r.saved} : {state:'unknown'};
}
function qhRenderScan() {
  const allowed=AuthSession.state==='authenticated';
  $$('.qh-scan-action').forEach(button=>{button.disabled=qhScanBusy||!allowed;});
  const scanPathsText=(typeof $==='function'?$('#scan-paths'):$$('#scan-paths')[0])?.textContent?.trim()||'';
  $$('.qh-scan-result').forEach(el=>{
    const result=allowed?qhScanResult:null;
    let text=result?t('qh.scan.'+result.state,{scanned:result.scanned,saved:result.saved}):'';
    if(result?.state==='reported'&&result.scanned===0&&result.saved===0&&scanPathsText&&scanPathsText!=='--'&&scanPathsText!=='—'){
      text+=' · '+t('qh.ui.music_paths')+': '+scanPathsText+' · '+t('settings.supported_formats')+': FLAC, WAV, MP3, AAC, OGG, OPUS, M4A';
    }
    el.textContent=text;
    el.dataset.state=result?.state||'idle';
  });
}
function qhResetScan(){++qhScanEpoch;qhScanBusy=false;qhScanResult=null;qhRenderScan();}
async function handleScan() {
  if (!canPerformProtectedAction()||qhScanBusy)return;
  const epoch=++qhScanEpoch;qhScanBusy=true;qhScanResult={state:'running'};qhRenderScan();
  const current=()=>epoch===qhScanEpoch&&AuthSession.state==='authenticated';
  try {
    const r=await MichiAPI.scan();if(!current())return;
    qhScanResult=qhClassifyScan(r);qhRenderScan();
    if(qhScanResult.state==='reported')await qhRefreshCatalog();
  }catch(_){if(current()){qhScanResult={state:'error'};qhRenderScan();}}
  finally{if(current()){qhScanBusy=false;qhRenderScan();}}
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLibrarySession(){
  ++qhLibraryEpoch; ++qhLibraryRead; ++qhDashboardRead; ++qhViewRead; ++qhAlbumsRead; qhResetPlaylistSession();
  qhLibraryMode='songs'; qhAlbumsList=[]; qhAlbumsState='idle'; qhActiveAlbumMeta=null;
  const hdr=$('#qh-album-detail-header');if(hdr){hdr.hidden=true;hdr.replaceChildren();}
  const grid=$('#qh-albums-grid'),table=$('#library-table');if(grid){grid.hidden=true;grid.replaceChildren();}if(table)table.hidden=false;
  qhLibraryView={kind:"catalog",state:"idle"}; qhCatalogState="idle";qhResetCatalogPagination(); qhTrackMutations.clear(); closeTrackDetailModal();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLibraryPresentation(){
  for(const id of ["#playlists-list","#smart-playlists-list","#qh-library-context","#playlist-count"]){const el=$(id);if(el)qhLocaleValue(el,'');}
  const search=$("#search-input");if(search)search.value="";
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetCatalogData(){
  State.dashboard = null; qhDashboardState="idle";qhDashboardPending=false;
  State.tracks = [];
  State.allTracks = [];
}

function qhLeaveLibraryView(){++qhViewRead;if(qhLibraryView.state==='loading'&&qhLibraryView.kind!=='catalog'){qhLibraryView={kind:'catalog',state:qhCatalogState};State.tracks=qhCatalogRows();qhViewOffset=0;qhRenderLibrary(false);}}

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
};

function toggleOutputTarget() {
  if (!canPerformProtectedAction()) {
    return;
  }
  showOutputSelectorModal();
}

function updateOutputRoutingBadge() {
  const badge=$('#np-target-badge');if(!badge)return;
  const local=ServerPlayback.outputTarget==='browser';
  const observed=qhOutputObservation;
  badge.className='badge '+(local?'format':'beta');
  badge.textContent=local?t('qh.output.browser'):observed.state==='selected'?t('qh.output.server')+': '+qhOutputLabel(observed.output):t(observed.state==='none'?'qh.output.unselected':'qh.output.unknown');
  badge.setAttribute('title',t(local?'qh.output.browser':'qh.output.selection_only')+(!local&&observed.state==='selected'?' '+observed.output.id:''));
  badge.setAttribute('aria-label',t('qh.output.title')+': '+badge.textContent);
}

let qhOutputRead=0,qhOutputBusy=false,qhOutputPreviousFocus=null,qhHandoffOutput=null;
function qhOutputMatches(value,kind,id){return !!value&&value.kind===kind&&value.id===id;}
// Server output selection is global; it is not a playback or acoustic-health signal.
let qhOutputObservation={state:'unknown',output:null},qhOutputObserveRead=0,qhOutputObserveFlight=null,qhOutputNamed=null;
function qhOutputValue(raw){
  if(!raw||!Object.hasOwn(raw,'output'))throw Error('Missing output');
  const value=raw.output;if(value===null)return null;
  if(!value||!['receiver','room_group','chain'].includes(value.kind)||typeof value.id!=='string'||!value.id.trim()||value.id.trim()!==value.id||value.id.length>512||value.id==='.'||value.id==='..'||/[\u0000-\u001f\u007f]/.test(value.id)||(value.kind!=='receiver'&&!qhValidTrackId(value.id)))throw Error('Invalid output');
  return {kind:value.kind,id:value.id};
}
function qhOutputLabel(value){
  if(qhOutputNamed&&qhOutputMatches(value,qhOutputNamed.kind,qhOutputNamed.id))return qhOutputNamed.name || qhOutputFallback(value);
  return qhOutputFallback(value);
}
function qhOutputFallback(value){
  return t(value.kind==='receiver'?'qh.output.receiver':value.kind==='room_group'?'qh.output.room':'qh.output.chain')+' · '+(value.id.length<=24?value.id:value.id.slice(0,12)+'…'+value.id.slice(-6));
}
function qhPublishOutput(value,known=true){
  qhOutputObservation={state:!known?'unknown':value===null?'none':'selected',output:known?value:null};
  if(!known||!value||!qhOutputMatches(value,qhOutputNamed?.kind,qhOutputNamed?.id))qhOutputNamed=null;
  ServerPlayback.remoteTargetName=ServerPlayback.outputTarget==='server'&&known&&value?qhOutputLabel(value):null;
  if(qhHandoffOutput&&(!known||!qhOutputMatches(value,qhHandoffOutput.kind,qhHandoffOutput.id))){qhHandoffOutput=null;const el=$('#qh-handoff-output');if(el){el.textContent=t('qh.output.required');if(typeof qhLocaleText==='function')qhLocaleText(el,'qh.output.required');}}
  updateOutputRoutingBadge();
}
function qhResetOutputObservation(){++qhOutputObserveRead;qhOutputObserveFlight=null;qhOutputNamed=null;qhHandoffOutput=null;qhPublishOutput(null,false);}
async function qhRefreshOutputObservation(){
  if(AuthSession.state!=='authenticated'||qhOutputBusy)return;
  const epoch=qhLibraryEpoch;if(qhOutputObserveFlight?.epoch===epoch)return qhOutputObserveFlight.promise;
  const read=++qhOutputObserveRead,flight={epoch};qhOutputObserveFlight=flight;
  const current=()=>qhLinkCurrent(epoch)&&read===qhOutputObserveRead&&!qhOutputBusy;
  flight.promise=(async()=>{try{const raw=await MichiAPI.getPlaybackOutput();if(current())qhPublishOutput(qhOutputValue(raw));}catch(_){if(current())qhPublishOutput(null,false);}finally{if(qhOutputObserveFlight===flight)qhOutputObserveFlight=null;}})();
  return flight.promise;
}
async function showOutputSelectorModal(forHandoff=false){
  if(!canPerformProtectedAction()||qhOutputBusy||qhHandoffBusy)return;
  closeOutputSelectorModal();const epoch=qhLibraryEpoch,read=++qhOutputRead,current=()=>qhLinkCurrent(epoch)&&read===qhOutputRead;
  qhOutputPreviousFocus=document.activeElement;
  const modal=document.createElement('div');modal.className='modal-overlay';modal.id='output-selector-modal';modal.setAttribute('role','dialog');modal.setAttribute('aria-modal','true');modal.setAttribute('aria-labelledby','qh-output-title');
  const card=document.createElement('div');card.className='modal qh-output-card';const title=document.createElement('h3');title.id='qh-output-title';qhLocaleText(title,'qh.output.title');const list=document.createElement('div');list.className='qh-output-list';qhLocaleText(list,'common.loading');list.setAttribute('aria-live','polite');
  const close=document.createElement('button');close.type='button';close.className='btn btn-ghost';qhLocaleText(close,'common.cancel');close.addEventListener('click',closeOutputSelectorModal);card.append(title,list,close);modal.append(card);document.body.append(modal);close.focus();
  try{
    const [rec,group,chain,out]=await Promise.all([MichiAPI.getReceivers(),MichiAPI.getRoomGroups(),MichiAPI.getChains(),MichiAPI.getPlaybackOutput()]);if(!current())return;
    if(!Array.isArray(rec?.receivers)||!Array.isArray(group?.groups)||!Array.isArray(chain?.chains)||!out||!Object.hasOwn(out,'output'))throw Error('Unconfirmed outputs');
    list.replaceChildren();
    const append=(label,meta,fn,selected)=>{const btn=document.createElement('button');btn.type='button';btn.className='qh-output-option';const copy=document.createElement('span'),name=document.createElement('strong'),sub=document.createElement('span');qhLocaleValue(name,label);qhLocaleValue(sub,meta);copy.append(name,sub);btn.append(copy);if(selected){btn.classList.add('selected');btn.setAttribute('aria-current','true');}btn.addEventListener('click',()=>{if(current()&&btn.isConnected&&!qhOutputBusy)fn();});list.append(btn);};
    if(!forHandoff)append(()=>t('qh.output.browser'),'',selectLocalBrowserOutput,ServerPlayback.outputTarget==='browser');
    const items=[...rec.receivers.filter(r=>qhRoomEligible(r)&&rec.receivers.filter(x=>x?.receiver_id===r.receiver_id).length===1).map(r=>({kind:'receiver',id:r.receiver_id,name:r.name,meta:()=>t(r.presence==='verified_online'?'qh.room.present':'qh.room.unverified')})),...group.groups.filter(g=>qhValidTrackId(g?.id)&&Array.isArray(g.receiver_ids)&&g.receiver_ids.length>0).map(g=>({kind:'room_group',id:g.id,name:g.name,meta:()=>t('qh.output.room')})),...chain.chains.filter(c=>qhValidTrackId(c?.id)).map(c=>({kind:'chain',id:c.id,name:c.name,meta:()=>t('qh.output.chain')}))];
    const keys=items.map(x=>x.kind+':'+x.id);for(const x of items){if(keys.filter(k=>k===x.kind+':'+x.id).length!==1)continue;append(x.name||x.id,x.meta,()=>selectServerOutputTarget(x.kind,x.id,x.name||x.id,forHandoff),(forHandoff||ServerPlayback.outputTarget==='server')&&qhOutputMatches(out.output,x.kind,x.id));}
    if(!list.children.length)qhLocaleText(list,'qh.output.none');
  }catch(_){if(current())qhLocaleText(list,'common.error');}
}
function closeOutputSelectorModal(){++qhOutputRead;const el=$('#output-selector-modal');if(el)el.remove();if(qhOutputPreviousFocus?.isConnected)qhOutputPreviousFocus.focus();qhOutputPreviousFocus=null;}
document.addEventListener('keydown',e=>{const modal=$('#output-selector-modal');if(!modal)return;if(e.key==='Escape'){e.preventDefault();if(!qhOutputBusy)closeOutputSelectorModal();return;}if(e.key!=='Tab')return;const buttons=Array.from(modal.querySelectorAll('button:not([disabled])'));if(!buttons.length)return;const first=buttons[0],last=buttons.at(-1),active=document.activeElement;if(!buttons.includes(active)||(e.shiftKey&&active===first)||(!e.shiftKey&&active===last)){e.preventDefault();(e.shiftKey?last:first).focus();}});
function selectLocalBrowserOutput(){if(!canPerformProtectedAction()||qhOutputBusy||qhHandoffBusy)return;if(ServerPlayback.outputTarget!=='browser'){if(typeof qhStopBrowserAudio==='function')qhStopBrowserAudio(false);State.currentTrack=null;if(typeof qhResetShellPlayer==='function')qhResetShellPlayer();}ServerPlayback.outputTarget='browser';if(typeof qhResetQueue==='function')qhResetQueue();ServerPlayback.remoteTargetName=null;updateOutputRoutingBadge();closeOutputSelectorModal();updatePlaybackControlsUI();updatePlayButtons();BrowserPlayback.renderQueue();showToast(t('qh.output.browser'),false,'qh.output.browser');}
async function selectServerOutputTarget(kind,id,name,forHandoff=false){
  if(!canPerformProtectedAction()||qhOutputBusy||qhHandoffBusy)return;try{qhOutputValue({output:{kind,id}});}catch(_){showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');return;}
  const epoch=qhLibraryEpoch,read=qhOutputRead,current=()=>qhLinkCurrent(epoch)&&read===qhOutputRead;qhOutputBusy=true;++qhOutputObserveRead;qhOutputObserveFlight=null;
  const buttons=Array.from($('#output-selector-modal')?.querySelectorAll('button')||[]);buttons.forEach(b=>b.disabled=true);
  try{
    const receipt=await MichiAPI.setPlaybackOutput({kind,id});if(!current())return;
    if(receipt?.status!=='output_selected'||!qhOutputMatches(receipt.output,kind,id))throw Error('Unconfirmed output');
    const confirmed=await MichiAPI.getPlaybackOutput();if(!current())return;const value=qhOutputValue(confirmed);if(!qhOutputMatches(value,kind,id))throw Error('Output changed');
    qhOutputNamed={kind,id,name:typeof name==='string'&&name.trim()?name:null};
    if(forHandoff){qhHandoffOutput={kind,id};const el=$('#qh-handoff-output');if(el){if(typeof qhLocaleValue==='function')qhLocaleValue(el,typeof name==='string'&&name.trim()?name:()=>qhOutputFallback(value));else el.textContent=name||qhOutputFallback(value);}}
    else{if(typeof qhStopBrowserAudio==='function')qhStopBrowserAudio(false);qhHandoffOutput=null;const handoffOutput=$('#qh-handoff-output');if(handoffOutput)qhLocaleValue(handoffOutput,'');ServerPlayback.outputTarget='server';if(typeof qhResetQueue==='function')qhResetQueue();updatePlaybackControlsUI();}
    qhPublishOutput(value);
    closeOutputSelectorModal();if(!forHandoff){await loadCanonicalPlaybackState();if(qhLinkCurrent(epoch))await loadCanonicalQueue();}if(qhLinkCurrent(epoch))showToast(t('toast.saved'),false,'toast.saved');
  }catch(_){if(current()){qhPublishOutput(null,false);showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}}
  finally{if(qhLinkCurrent(epoch)){qhOutputBusy=false;buttons.forEach(b=>b.disabled=false);if(ServerPlayback.outputTarget==='server'||qhHandoffOutput)void qhRefreshOutputObservation();}}
}

const QH_AUDIO_EVENTS=Object.freeze(['timeupdate','loadedmetadata','durationchange','progress','volumechange','ended','error']);
function getAudio() {
  if (!State.audio) {
    State.audio = document.getElementById('audio-player');
    if (!State.audio) {
      State.audio = document.createElement('audio');
      State.audio.id = 'audio-player';
      document.body.appendChild(State.audio);
    }
    const audio=State.audio,generation=AuthSession.generation;
    const current=()=>AuthSession.state==='authenticated'&&generation===AuthSession.generation&&State.audio===audio&&ServerPlayback.outputTarget==='browser';
    audio.ontimeupdate=()=>{if(current())updatePlaybackProgress();};
    for(const event of ['loadedmetadata','durationchange','progress','volumechange'])audio['on'+event]=()=>{if(current()&&typeof qhTransportRefresh==='function')qhTransportRefresh();};
    audio.onended=()=>{if(current())onTrackEnd();};
    audio.onerror=()=>{if(current()&&audio.getAttribute('src'))showToast(t('common.error'),true,'common.error');};
  }
  return State.audio;
}

// A play promise belongs to its audio element, session, source and latest intent.
const qhBrowserPlayAttempts=new WeakMap();
async function qhRequestBrowserPlay(audio,report){
  const generation=AuthSession.generation,source=audio.src,token={};
  qhBrowserPlayAttempts.set(audio,token);
  const current=()=>qhBrowserPlayAttempts.get(audio)===token&&State.audio===audio&&AuthSession.state==='authenticated'&&AuthSession.generation===generation&&ServerPlayback.outputTarget==='browser'&&audio.src===source;
  try{await audio.play();}
  catch(error){if(current()&&error?.name!=='AbortError')report(error);}
  finally{if(qhBrowserPlayAttempts.get(audio)===token)qhBrowserPlayAttempts.delete(audio);}
}

function qhStopBrowserAudio(clearQueue=false) {
  qhInvalidateBroadcastPlayback();clearTimeout(_podcastProgressDebounce);_podcastProgressDebounce=null;
  State.currentPodcastEpisode=null;BrowserPlayback.currentTrack=null;BrowserPlayback.resetScrobbleState();
  if(clearQueue){BrowserPlayback.queue=[];BrowserPlayback.originalQueue=[];BrowserPlayback.currentIndex=-1;BrowserPlayback.shuffle=false;BrowserPlayback.repeat='off';}
  const audio=State.audio;
  if(audio){State.audio=null;for(const event of QH_AUDIO_EVENTS)audio['on'+event]=null;audio.pause();audio.removeAttribute('src');audio.load();if(audio.isConnected){const fresh=audio.cloneNode(false);fresh.volume=audio.volume;fresh.muted=audio.muted;audio.replaceWith(fresh);}}
}
function qhStartBrowserSource(){
  qhStopBrowserAudio(true);ServerPlayback.outputTarget='browser';qhResetQueue();
  State.currentTrack=null;qhResetShellPlayer();updatePlaybackControlsUI();BrowserPlayback.renderQueue();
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
  setSeekPosition(ms) {
    this.lastPositionMs = ms;
  },

  onTimeUpdate(currentMs) {
    if (AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||!this.currentTrack) return;
    if (this.lastPositionMs > 0 && currentMs > this.lastPositionMs) {
      const delta = currentMs - this.lastPositionMs;
      if (delta < 5000) {
        this.listenAccumulatorMs += delta;
      }
    }
    this.lastPositionMs = currentMs;

    this.recordQualifyingPlay();
  },

  recordQualifyingPlay() {
    if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||!this.currentTrack||this.scrobbledForCurrentTrack||this.scrobbleInFlight||!this.currentTrack.duration_ms)return;
    const threshold=Math.min(Math.floor(this.currentTrack.duration_ms/2),240000);
    if(this.listenAccumulatorMs<threshold)return;
    const trackId=this.currentTrack.id,eventId=this.currentEventId,generation=AuthSession.generation;
    const current=()=>AuthSession.state==='authenticated'&&generation===AuthSession.generation&&this.currentTrack?.id===trackId&&this.currentEventId===eventId;
    this.scrobbleInFlight=true;
    MichiAPI.recordPlay(trackId,Math.floor(this.listenAccumulatorMs),eventId).then(res=>{
      if(current()&&['ok','duplicate_skipped'].includes(res?.status)&&qhValidTrackId(res.id))this.scrobbledForCurrentTrack=true;
    }).catch(()=>{if(current())console.warn("Michi: play history submission unconfirmed");}).finally(()=>{if(current())this.scrobbleInFlight=false;});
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
    if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser')return;
    qhStopBrowserAudio(false);
    this.currentTrack = track;
    this.resetScrobbleState();
    State.currentTrack = track;
    updateNowPlaying(track);
    updateMiniPlayer(track);

    const audio = getAudio();
    audio.src = MichiAPI.streamUrl(track.id);
    void qhRequestBrowserPlay(audio,()=>showToast(t('common.error'),true,'common.error'));
    updatePlaybackControlsUI();updatePlayButtons();
    this.renderQueue();
    if (State.dashboard && typeof renderDashboard === 'function') renderDashboard();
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
    showToast(t('qh.ui.shuffle')+': '+t(this.shuffle?'qh.settings.on':'qh.settings.off'),false,['qh.ui.shuffle',this.shuffle?'qh.settings.on':'qh.settings.off']);
  },

  toggleRepeat() {
    if (this.repeat === 'off') this.repeat = 'all';
    else if (this.repeat === 'all') this.repeat = 'one';
    else this.repeat = 'off';
    updatePlaybackControlsUI();
    showToast(t('qh.ui.repeat')+': '+t(({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[this.repeat]||'qh.service.unknown'),false,['qh.ui.repeat',({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[this.repeat]||'qh.service.unknown']);
  },

  onTrackEnded() {
    if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||!this.currentTrack)return;
    this.recordQualifyingPlay();

    if (this.repeat === 'one') {
      const audio = getAudio();
      audio.currentTime = 0;
      void qhRequestBrowserPlay(audio,err=>console.warn('Audio replay failed:',err));
      return;
    }

    if (this.queue.length > 0 && this.currentIndex + 1 < this.queue.length) {
      this.jumpToIndex(this.currentIndex + 1);
    } else if (this.repeat === 'all' && this.queue.length > 0) {
      this.jumpToIndex(0);
    } else {
      showToast(t('toast.track_ended'),false,'toast.track_ended');
      updatePlayButtons();
    }
  },

  renderQueue() {
    const authorityLabel = $('#queue-authority-label');
    if (authorityLabel) authorityLabel.textContent = t('qh.ui.browser_queue')+' ('+this.queue.length+')';
    renderQueue(this.queue, this.currentIndex);
  }
};

window.BrowserPlayback = BrowserPlayback;

async function playTrack(idx) { return qhPlayTrack(State.tracks[idx],State.tracks); }
async function qhPlayTrack(t,tracks) {
  if(!canPerformProtectedAction()||!qhValidTrackId(t?.id)||!Array.isArray(tracks)||!tracks.some(item=>item.id===t.id))return;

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
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  qhSetPlaybackActionStatus('requested');
  try {
    await MichiAPI.playbackControl({
      command: 'play',
      track_id: t.id,
      position_ms: 0
    });
    if(!current())return;
    await loadCanonicalPlaybackState();
    if(current())await loadCanonicalQueue();
    if(current())qhSetPlaybackActionStatus('applied');
  } catch (err) {
    if(!current())return;
    qhSetPlaybackActionStatus('rejected');
    showToast(t('common.error'),true,'common.error');
    if (err.message && err.message.includes('NO_OUTPUT_SELECTED')) {
      showOutputSelectorModal();
    }
  }
}

async function playPause() {
  if(!canPerformProtectedAction())return;
  if (ServerPlayback.outputTarget === 'browser') {
    if (!qhCanTogglePlayback()) return;
    const audio = getAudio();
    if (audio.paused) {
      if (!audio.src && State.currentTrack) {
        const track=State.currentTrack;
        const queue=BrowserPlayback.queue.some(item=>item.id===track.id)?BrowserPlayback.queue:[track];
        if(qhValidTrackId(track.id)){qhPlayTrack(track,queue);return;}
      }
      if (!audio.src && !State.currentTrack && Array.isArray(BrowserPlayback.queue) && BrowserPlayback.queue.length) {
        const idx = BrowserPlayback.currentIndex >= 0 && qhValidTrackId(BrowserPlayback.queue[BrowserPlayback.currentIndex]?.id)
          ? BrowserPlayback.currentIndex
          : BrowserPlayback.queue.findIndex(item => qhValidTrackId(item?.id));
        if (idx >= 0) { BrowserPlayback.jumpToIndex(idx); return; }
      }
      void qhRequestBrowserPlay(audio,err=>console.warn('Browser audio resume failed:',err));
    } else {
      qhBrowserPlayAttempts.delete(audio);audio.pause();
    }
    updatePlayButtons();
    if (State.dashboard && typeof renderDashboard === 'function') renderDashboard();
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  // Canonical server toggle
  if(ServerPlayback.playing===null){showToast(t('qh.service.unknown'),true,'qh.service.unknown');return;}
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  qhSetPlaybackActionStatus('requested');
  try {
    await MichiAPI.playbackControl({ command: 'toggle' });
    if(current())await loadCanonicalPlaybackState();
    if(current())qhSetPlaybackActionStatus('applied');
  } catch (err) {
    if(!current())return;
    qhSetPlaybackActionStatus('rejected');
    showToast(t('common.error'),true,'common.error');
    if (err.message && err.message.includes('NO_OUTPUT_SELECTED')) {
      showOutputSelectorModal();
    }
  }
}

let qhRemoteModeWrite=null;
async function toggleShuffle() {
  if(!canPerformProtectedAction())return;
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.toggleShuffle();
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  if(qhRemoteModeWrite)return;
  const operation={};qhRemoteModeWrite=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhRemoteModeWrite===operation&&qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  try {
    if(typeof ServerPlayback.shuffle!=='boolean')throw Error('Unconfirmed shuffle');
    var nextVal = !ServerPlayback.shuffle;
    var resp = await MichiAPI.playbackControl({ command: 'shuffle', value: nextVal });
    if(!current())return;
    if(typeof resp?.shuffle!=='boolean')throw Error('Unconfirmed shuffle');
    ++qhPlaybackStateRead;
    ServerPlayback.shuffle = resp.shuffle;
    updatePlaybackControlsUI();
    showToast(t('qh.ui.shuffle')+': '+t(ServerPlayback.shuffle?'qh.settings.on':'qh.settings.off'),false,['qh.ui.shuffle',ServerPlayback.shuffle?'qh.settings.on':'qh.settings.off']);
  } catch (e) {
    if(current())showToast(t('common.error'),true,'common.error');
  } finally {if(qhRemoteModeWrite===operation)qhRemoteModeWrite=null;}
}

async function toggleRepeat() {
  if(!canPerformProtectedAction())return;
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.toggleRepeat();
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  if(qhRemoteModeWrite)return;
  const operation={};qhRemoteModeWrite=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhRemoteModeWrite===operation&&qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  try {
    if(!['off','all','one'].includes(ServerPlayback.repeat))throw Error('Unconfirmed repeat');
    var nextMode = 'off';
    if (ServerPlayback.repeat === 'off') nextMode = 'all';
    else if (ServerPlayback.repeat === 'all') nextMode = 'one';
    else nextMode = 'off';

    var resp = await MichiAPI.playbackControl({ command: 'repeat', value: nextMode });
    if(!current())return;
    if(!['off','all','one'].includes(resp?.repeat))throw Error('Unconfirmed repeat');
    ++qhPlaybackStateRead;
    ServerPlayback.repeat = resp.repeat;
    updatePlaybackControlsUI();
    showToast(t('qh.ui.repeat')+': '+t(({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[ServerPlayback.repeat]||'qh.service.unknown'),false,['qh.ui.repeat',({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[ServerPlayback.repeat]||'qh.service.unknown']);
  } catch (e) {
    if(current())showToast(t('common.error'),true,'common.error');
  } finally {if(qhRemoteModeWrite===operation)qhRemoteModeWrite=null;}
}

function updatePlaybackControlsUI() {
  var shuffleBtn = $('#btn-shuffle');
  var repeatBtn = $('#btn-repeat');
  var isBrowser = ServerPlayback.outputTarget === 'browser';

  var sourceOnly=isBrowser&&!!State.currentTrack&&qhSyntheticTracks.has(State.currentTrack);
  var isShuffle = isBrowser ? BrowserPlayback.shuffle : ServerPlayback.shuffle;
  var repeatVal = isBrowser ? BrowserPlayback.repeat : ServerPlayback.repeat;

  if (shuffleBtn) {
    shuffleBtn.disabled=sourceOnly||AuthSession.state!=='authenticated'||(!isBrowser&&typeof isShuffle!=='boolean');
    shuffleBtn.style.color = isShuffle ? 'var(--primary)' : 'var(--text-3)';
    shuffleBtn.setAttribute('aria-pressed',String(isShuffle===true));
  }
  if (repeatBtn) {
    repeatBtn.disabled=sourceOnly||AuthSession.state!=='authenticated'||(!isBrowser&&!['off','one','all'].includes(repeatVal));
    repeatBtn.style.color = (repeatVal && repeatVal !== 'off') ? 'var(--primary)' : 'var(--text-3)';
    repeatBtn.setAttribute('aria-pressed',String(repeatVal==='one'||repeatVal==='all'));
    const label=t('qh.ui.repeat')+': '+t(repeatVal==='one'?'qh.queue.repeat_one':repeatVal==='all'?'qh.queue.repeat_all':repeatVal==='off'?'qh.ui.disabled':'qh.service.unknown');
    repeatBtn.setAttribute('aria-label',label);repeatBtn.title=label;
  }
  updateOutputRoutingBadge();
  if(typeof qhTransportRefresh==='function')qhTransportRefresh();
}

async function addToQueue(idx){return qhAddToQueue(State.tracks[idx]);}
async function qhAddToQueue(t) {
  if(!canPerformProtectedAction()||!qhValidTrackId(t?.id))return;

  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.addToQueue(t);
    showToast(qhTrackFallback('qh.queue.added'),false,'qh.queue.added');
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  if(qhQueueBusy)return;
  const operation={};qhQueueBusy=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority,current=()=>epoch===qhLibraryEpoch&&authority===qhQueueAuthority&&qhQueueBusy===operation&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget==='server';
  try {
    const observed=qhQueueDecode(await MichiAPI.queue());if(!current())return;
    const pre=observed.version!==undefined?{queue_id:observed.id,expected_queue_version:observed.version,server_boot_id:observed.boot}:undefined;
    const receipt=pre?await MichiAPI.addQueueItems([t.id],undefined,pre):await MichiAPI.addQueueItems([t.id]);if(!current())return;
    if(receipt?.status!=='ok'||receipt.added!==1||receipt.queue_id!==observed.id)throw Error('Unconfirmed queue addition');
    const confirmed=await loadCanonicalQueue();if(!current())return;
    const revisioned=!!pre||qhQueueSnapshot?.version!==undefined||['server_boot_id','queue_version','added_item_ids'].some(k=>Object.hasOwn(receipt,k));
    const itemId=Array.isArray(receipt.added_item_ids)&&receipt.added_item_ids.length===1?receipt.added_item_ids[0]:null;
    const exact=!revisioned||(!!pre&&receipt.server_boot_id===pre.server_boot_id&&qhQueueSnapshot?.boot===receipt.server_boot_id&&Number.isSafeInteger(receipt.queue_version)&&receipt.queue_version>pre.expected_queue_version&&qhQueueSnapshot.version>=receipt.queue_version&&qhValidTrackId(itemId));
    const added=confirmed&&exact&&qhQueueSnapshot?.id===observed.id&&qhQueueSnapshot.items.some(item=>item.track_id===t.id&&!observed.items.some(old=>old.id===item.id)&&(!revisioned||item.id===itemId));
    showToast(qhTrackFallback(added?'qh.queue.added':'qh.queue.unavailable'),!added,added?'qh.queue.added':'qh.queue.unavailable');
  } catch (e) {
    if(current()){await loadCanonicalQueue();if(current())showToast(qhTrackFallback('common.error'),true,'common.error');}
  }finally{if(qhQueueBusy===operation)qhQueueBusy=null;}
}

// Queue observation is scoped to a session, output authority and exact read generation.
let qhQueueRead=0,qhQueueSnapshot=null,qhQueueBusy=null,qhQueueRender=0,qhQueueAuthority=0;
function qhQueueDecode(raw){
  if(!qhValidTrackId(raw?.queue_id)||!Array.isArray(raw.items)||raw.items_count!==raw.items.length||raw.items.some(x=>!qhValidTrackId(x?.id)||!qhValidTrackId(x?.track_id)||!Number.isSafeInteger(x.position)||x.position<0)||new Set(raw.items.map(x=>x.id)).size!==raw.items.length||raw.items.some((x,i)=>i>0&&x.position<=raw.items[i-1].position))throw Error('Invalid queue');
  const index=raw.current_index;
  if(index!==null&&(!Number.isSafeInteger(index)||index<0||index>=raw.items.length||raw.items[index].track_id!==raw.current_track_id))throw Error('Invalid current index');
  const revisionFields=['queue_version','server_boot_id','queue_degraded','current_item_id'];
  const versioned=revisionFields.some(k=>Object.hasOwn(raw,k));
  if(versioned&&(!Number.isSafeInteger(raw.queue_version)||raw.queue_version<0||!qhValidTrackId(raw.server_boot_id)||raw.queue_degraded!==false||raw.current_item_id!==(index===null?null:raw.items[index].id)))throw Error('Invalid or degraded versioned queue');
  return {id:raw.queue_id,items:raw.items.map(x=>({id:x.id,track_id:x.track_id,position:x.position})),index,...(versioned?{version:raw.queue_version,boot:raw.server_boot_id}:{})};
}
function qhQueueSame(a,b){return !!a&&!!b&&a.id===b.id&&a.version===b.version&&a.boot===b.boot&&a.items.length===b.items.length&&a.items.every((x,i)=>x.id===b.items[i].id&&x.track_id===b.items[i].track_id&&x.position===b.items[i].position);}
function qhQueueMessage(key,retry=false){
  ++qhQueueRender;const c=$('#queue-content');if(!c)return;if(typeof qhTransportRefresh==='function')qhTransportRefresh();c.replaceChildren();const p=document.createElement('p');p.className='queue-empty';p.setAttribute('role','status');p.textContent=key?t(key):'';if(key)p.dataset.i18n=key;c.append(p);
  if(retry){const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';b.dataset.i18n='common.retry';b.textContent=t('common.retry');b.addEventListener('click',loadCanonicalQueue);c.append(b);}
}
function qhResetQueue(){if(typeof qhRemoteModeWrite!=='undefined')qhRemoteModeWrite=null;++qhQueueAuthority;++qhQueueRead;qhQueueBusy=null;qhQueueSnapshot=null;State.queue=[];const label=$('#queue-authority-label');if(label)label.textContent='—';qhQueueMessage(AuthSession.state==='authenticated'?'common.loading':null);}
async function loadCanonicalQueue(){
  const read=++qhQueueRead,epoch=qhLibraryEpoch;
  if(AuthSession.state!=='authenticated'){qhResetQueue();return false;}
  if(ServerPlayback.outputTarget==='browser'){qhQueueSnapshot=null;BrowserPlayback.renderQueue();return true;}
  const current=()=>epoch===qhLibraryEpoch&&read===qhQueueRead&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget==='server';
  try{const snapshot=qhQueueDecode(await MichiAPI.queue());if(!current())return false;qhQueueSnapshot=snapshot;State.queue=snapshot.items;const label=$('#queue-authority-label');if(label)label.textContent=t('qh.queue.server')+' ('+snapshot.items.length+')';renderQueue(snapshot.items,snapshot.index);return true;}
  catch(_){if(current()){qhQueueSnapshot=null;State.queue=[];const label=$('#queue-authority-label');if(label)qhLocaleBind(label,'textContent',()=>t('qh.queue.server')+' (—)');qhQueueMessage('qh.queue.unavailable',true);}return false;}
}
function qhQueueTrackName(item,mode){const id=mode==='browser'?item.id:item.track_id;const track=mode==='browser'?item:(State.tracks?.find(x=>x.id===id)||State.allTracks?.find(x=>x.id===id));return typeof track?.title==='string'&&track.title.trim()?track.title:id||'—';}
async function qhMoveQueueItem(idx,delta){
  if(!canPerformProtectedAction()||qhQueueBusy||![-1,1].includes(delta))return false;
  const targetIdx=idx+delta;
  if(ServerPlayback.outputTarget==='browser'){
    if(idx<0||targetIdx<0||idx>=BrowserPlayback.queue.length||targetIdx>=BrowserPlayback.queue.length)return false;
    const arr=BrowserPlayback.queue;
    const [moved]=arr.splice(idx,1);arr.splice(targetIdx,0,moved);
    if(BrowserPlayback.currentIndex===idx)BrowserPlayback.currentIndex=targetIdx;
    else if(BrowserPlayback.currentIndex===targetIdx)BrowserPlayback.currentIndex=idx;
    if(!BrowserPlayback.shuffle)BrowserPlayback.originalQueue=[...arr];
    BrowserPlayback.renderQueue();
    return true;
  }
  const snap=qhQueueSnapshot;
  if(!snap||idx<0||targetIdx<0||idx>=snap.items.length||targetIdx>=snap.items.length)return false;
  const order=snap.items.map(x=>x.id);
  const [moved]=order.splice(idx,1);order.splice(targetIdx,0,moved);
  const operation={};qhQueueBusy=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>epoch===qhLibraryEpoch&&authority===qhQueueAuthority&&qhQueueBusy===operation&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget==='server';
  qhSetPlaybackActionStatus('requested');
  try{
    await MichiAPI.reorderQueue(order,snap.id);
    if(!current())return false;
    await loadCanonicalQueue();
    if(current())qhSetPlaybackActionStatus('applied');
    return true;
  }catch(err){
    if(current()){
      qhSetPlaybackActionStatus('rejected');
      await loadCanonicalQueue();
      showToast(t(err?.status===409?'qh.queue.changed':'common.error'),true,err?.status===409?'qh.queue.changed':'common.error');
    }
    return false;
  }finally{if(qhQueueBusy===operation)qhQueueBusy=null;}
}
function qhClearQueue(){
  if(!canPerformProtectedAction()||qhQueueBusy)return;
  const mode=ServerPlayback.outputTarget;
  const hasItems=mode==='browser'?BrowserPlayback.queue.length>0:(qhQueueSnapshot?.items?.length>0);
  if(!hasItems)return;
  showModal(t('qh.queue.clear'),t('qh.queue.clear_confirm'),async()=>{
    if(!canPerformProtectedAction())return;
    if(ServerPlayback.outputTarget==='browser'){
      qhStopBrowserAudio(true);State.currentTrack=null;qhResetShellPlayer();BrowserPlayback.renderQueue();updatePlaybackControlsUI();updatePlayButtons();
      if(State.dashboard&&typeof renderDashboard==='function')renderDashboard();
      return;
    }
    const snap=qhQueueSnapshot;if(!snap?.id)return;
    qhSetPlaybackActionStatus('requested');
    try{
      await MichiAPI.deleteQueue(snap.id);
      await loadCanonicalQueue();
      await loadCanonicalPlaybackState();
      qhSetPlaybackActionStatus('applied');
    }catch(_){
      qhSetPlaybackActionStatus('rejected');
      showToast(t('common.error'),true,'common.error');
    }
  });
}
function renderQueue(items,currentIndex){
  const c=$('#queue-content');if(!c)return;if(typeof qhTransportRefresh==='function')qhTransportRefresh();const render=++qhQueueRender,epoch=qhLibraryEpoch,mode=ServerPlayback.outputTarget,snapshot=qhQueueSnapshot;
  const clearBtn=$('#qh-queue-clear-btn');if(clearBtn)clearBtn.hidden=!Array.isArray(items)||!items.length||AuthSession.state!=='authenticated';
  const focused=c.contains(document.activeElement)?document.activeElement?.dataset?.qhQueueKey:null;
  c.replaceChildren();if(!Array.isArray(items)||!items.length){qhQueueMessage('queue_empty');return;}
  items.forEach((item,idx)=>{const id=mode==='browser'?item.id:item.track_id, key=(mode==='browser'?idx+':'+id:item.id);const isUpNext=Number.isSafeInteger(currentIndex)&&currentIndex>=0&&idx===currentIndex+1;const row=document.createElement('div');row.className='queue-item qh-queue-row'+(idx===currentIndex?' active':'')+(isUpNext?' qh-queue-next':'');
    const num=document.createElement('span');num.className='qh-queue-index';num.setAttribute('aria-hidden','true');num.textContent=String(idx+1).padStart(2,'0');
    const info=document.createElement('div');info.className='qh-queue-info';
    const name=document.createElement('span');name.className='qh-queue-name';name.textContent=qhQueueTrackName(item,mode);info.append(name);
    if(idx===currentIndex){row.setAttribute('aria-current','true');const state=document.createElement('small');state.textContent=t('qh.queue.current');state.className='qh-queue-current';info.append(state);}
    else if(isUpNext){const nextPill=document.createElement('small');nextPill.textContent=t('qh.history.next');nextPill.className='qh-queue-next-pill';info.append(nextPill);}
    row.append(num,info);
    const hasIcon=typeof fluentIcon==='function';
    const ctrls=document.createElement('div');ctrls.className='qh-queue-actions';
    const up=document.createElement('button');up.type='button';up.className='btn btn-ghost qh-queue-move';up.disabled=idx===0;if(hasIcon){up.innerHTML=fluentIcon('arrow-down');up.firstElementChild?.classList.add('qh-icon-flip-y');}else up.textContent='^';up.setAttribute('aria-label',t('qh.queue.move_up')+': '+name.textContent);up.title=t('qh.queue.move_up');
    up.addEventListener('click',()=>{if(up.isConnected&&render===qhQueueRender&&epoch===qhLibraryEpoch&&mode===ServerPlayback.outputTarget)void qhMoveQueueItem(idx,-1);});
    const dn=document.createElement('button');dn.type='button';dn.className='btn btn-ghost qh-queue-move';dn.disabled=idx===items.length-1;if(hasIcon)dn.innerHTML=fluentIcon('arrow-down');else dn.textContent='v';dn.setAttribute('aria-label',t('qh.queue.move_down')+': '+name.textContent);dn.title=t('qh.queue.move_down');
    dn.addEventListener('click',()=>{if(dn.isConnected&&render===qhQueueRender&&epoch===qhLibraryEpoch&&mode===ServerPlayback.outputTarget)void qhMoveQueueItem(idx,1);});
    const b=document.createElement('button');b.type='button';b.className='btn btn-ghost qh-queue-jump';if(hasIcon)b.innerHTML=fluentIcon('play');else b.textContent=t('qh.queue.jump');b.setAttribute('aria-label',t('qh.queue.jump')+': '+name.textContent);b.title=t('qh.queue.jump');b.dataset.qhQueueKey=key;
    b.addEventListener('click',()=>{if(!b.isConnected||render!==qhQueueRender||epoch!==qhLibraryEpoch||mode!==ServerPlayback.outputTarget||!qhValidTrackId(id))return;void jumpToQueueItem(idx,mode==='browser'?id:snapshot);});
    b.addEventListener('keydown',e=>{if(e.altKey&&e.key==='ArrowUp'){e.preventDefault();void qhMoveQueueItem(idx,-1);}else if(e.altKey&&e.key==='ArrowDown'){e.preventDefault();void qhMoveQueueItem(idx,1);}});
    ctrls.append(up,dn,b);row.append(ctrls);c.append(row);if(focused===key)b.focus();});
}
function qhRelabelQueue(){if(AuthSession.state!=='authenticated')return;if(ServerPlayback.outputTarget==='browser')BrowserPlayback.renderQueue();else if(qhQueueSnapshot){const label=$('#queue-authority-label');if(label)label.textContent=t('qh.queue.server')+' ('+qhQueueSnapshot.items.length+')';renderQueue(qhQueueSnapshot.items,qhQueueSnapshot.index);}}
async function jumpToQueueItem(pos,expected,expectedIndex){
  if(!canPerformProtectedAction()||qhQueueBusy||!Number.isSafeInteger(pos)||pos<0)return false;
  const mode=ServerPlayback.outputTarget,epoch=qhLibraryEpoch,authority=qhQueueAuthority,current=()=>epoch===qhLibraryEpoch&&authority===qhQueueAuthority&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget===mode;
  if(mode==='browser'){const item=BrowserPlayback.queue[pos];if(!qhValidTrackId(item?.id)||(expected!==undefined&&item.id!==expected))return false;BrowserPlayback.jumpToIndex(pos);return true;}
  const observed=expected||qhQueueSnapshot;if(!observed?.items[pos])return false;
  const operation={};qhQueueBusy=operation;
  try{const fresh=qhQueueDecode(await MichiAPI.queue());if(!current())return false;if(!qhQueueSame(observed,fresh)||(expectedIndex!==undefined&&fresh.index!==expectedIndex)){await loadCanonicalQueue();if(current())showToast(t('qh.queue.changed'),true,'qh.queue.changed');return false;}
    const versioned=fresh.version!==undefined;
    const receipt=versioned?await MichiAPI.jumpQueue(pos,fresh.id,{queue_item_id:fresh.items[pos].id,expected_queue_version:fresh.version,server_boot_id:fresh.boot}):await MichiAPI.jumpQueue(pos);
    if(!current())return false;
    if(versioned&&(receipt?.status!=='ok'||receipt.queue_id!==fresh.id||receipt.queue_item_id!==fresh.items[pos].id||receipt.track_id!==fresh.items[pos].track_id||receipt.server_boot_id!==fresh.boot||!Number.isSafeInteger(receipt.queue_version)||receipt.queue_version<=fresh.version))throw Error('Unconfirmed queue jump');const confirmed=await loadCanonicalQueue();if(!current()||!confirmed)return false;if(versioned&&(qhQueueSnapshot?.id!==fresh.id||qhQueueSnapshot.boot!==fresh.boot||qhQueueSnapshot.version<receipt.queue_version||qhQueueSnapshot.items[qhQueueSnapshot.index]?.id!==fresh.items[pos].id)){showToast(t('qh.queue.changed'),true,'qh.queue.changed');return false;}await loadCanonicalPlaybackState();return current();
  }catch(_){if(current())showToast(t('common.error'),true,'common.error');return false;}finally{if(qhQueueBusy===operation)qhQueueBusy=null;}
}

let qhPlaybackStateRead=0;
function qhPlaybackObservation(st){
  if(!st||!['playing','paused','stopped'].includes(st.state)||typeof st.playing!=='boolean'||st.playing!==(st.state==='playing'))return false;
  if(!Number.isSafeInteger(st.position_ms)||st.position_ms<0||!(st.duration_ms===null||Number.isSafeInteger(st.duration_ms)&&st.duration_ms>=0))return false;
  if(st.track_id===null)return st.current_track===null&&st.playing===false;
  return qhValidTrackId(st.track_id)&&st.current_track?.id===st.track_id;
}
function qhPlaybackUnknown(){
  Object.assign(ServerPlayback,{state:'unknown',playing:null,track_id:null,current_track:null,position_ms:0,duration_ms:0,volume:null,shuffle:null,repeat:null});
  if(ServerPlayback.outputTarget==='server'){
    State.currentTrack=null;if(typeof qhResetShellPlayer==='function')qhResetShellPlayer();
    for(const id of ['#np-title','#minibar-title']){const el=$(id);if(el)el.textContent=t('qh.service.unknown');}
  }
  updatePlaybackControlsUI();updatePlayButtons();
}
async function loadCanonicalPlaybackState() {
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhPlaybackStateRead,mode=ServerPlayback.outputTarget;
  const authority=typeof qhQueueAuthority==='number'?qhQueueAuthority:null;
  const current=()=>qhLinkCurrent(epoch)&&read===qhPlaybackStateRead&&ServerPlayback.outputTarget===mode&&(authority===null||authority===qhQueueAuthority);
  if(mode==='server'||qhHandoffOutput)void qhRefreshOutputObservation();
  try{
    const st=await MichiAPI.playbackState();if(!current())return;
    if(!qhPlaybackObservation(st)){qhPlaybackUnknown();return;}
    Object.assign(ServerPlayback,{state:st.state,playing:st.playing,track_id:st.track_id,current_track:st.current_track,position_ms:st.position_ms,duration_ms:st.duration_ms,volume:Number.isFinite(st.volume)&&st.volume>=0&&st.volume<=100?st.volume:null,shuffle:typeof st.shuffle==='boolean'?st.shuffle:null,repeat:['off','one','all'].includes(st.repeat)?st.repeat:null});
    if(mode==='server'){
      if(st.current_track){State.currentTrack=st.current_track;updateNowPlaying(st.current_track);updateMiniPlayer(st.current_track);}
      else{State.currentTrack=null;ServerPlayback.position_ms=0;ServerPlayback.duration_ms=0;if(typeof qhResetShellPlayer==='function')qhResetShellPlayer();}
    }
    updatePlaybackControlsUI();updatePlayButtons();updatePlaybackProgress();
  }catch(_){if(current())qhPlaybackUnknown();}
}

function onTrackEnd() {
  if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser')return;
  clearTimeout(_podcastProgressDebounce);_podcastProgressDebounce=null;
  if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
    var epId = State.currentPodcastEpisode.id;
    var audio = getAudio();
    var posMs = audio ? Math.floor(audio.currentTime * 1000) : 0;
    MichiAPI.updateEpisode(epId, posMs, true).catch(function(err) {
      console.warn('Failed to update podcast episode progress on track end:', err);
    });
    State.currentPodcastEpisode = null;
    showToast(t('toast.track_ended'),false,'toast.track_ended');
    return;
  }

  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.onTrackEnded();
    return;
  }

  showToast(t('toast.track_ended'),false,'toast.track_ended');
}

var _podcastProgressDebounce = null;
function updatePlaybackProgress() {
  if(AuthSession.state!=='authenticated')return;
  if (ServerPlayback.outputTarget === 'server') {
    const pct = ServerPlayback.duration_ms>0?Math.max(0,Math.min(100,ServerPlayback.position_ms/ServerPlayback.duration_ms*100)):0;
    const fill1 = $('#np-progress-fill');
    const fill2 = $('#mini-progress-fill');
    if (fill1) fill1.style.width = pct + '%';
    if (fill2) fill2.style.width = pct + '%';

    const cur = $('#np-current');
    if (cur) cur.textContent = fmtDur(ServerPlayback.position_ms);
    const duration=$('#np-duration');if(duration)duration.textContent=ServerPlayback.track_id===null?'--:--':fmtDur(ServerPlayback.duration_ms);
    if(typeof qhTransportRefresh==='function')qhTransportRefresh();
    return;
  }

  const audio = getAudio();
  if (!audio || !Number.isFinite(audio.duration)||audio.duration<=0){if(typeof qhTransportRefresh==='function')qhTransportRefresh();return;}

  const currentMs = Math.floor(audio.currentTime * 1000);
  BrowserPlayback.onTimeUpdate(currentMs);

  const pct = Math.max(0,Math.min(100,(audio.currentTime / audio.duration) * 100));
  const fill1 = $('#np-progress-fill');
  const fill2 = $('#mini-progress-fill');
  if (fill1) fill1.style.width = pct + '%';
  if (fill2) fill2.style.width = pct + '%';

  const cur = $('#np-current');
  if (cur) cur.textContent = fmtDur(audio.currentTime * 1000);
  if(typeof qhTransportRefresh==='function')qhTransportRefresh();

  if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
    if (!_podcastProgressDebounce) {
      const episode=State.currentPodcastEpisode,generation=AuthSession.generation;
      _podcastProgressDebounce = setTimeout(function() {
        _podcastProgressDebounce = null;
        if (AuthSession.state==='authenticated'&&generation===AuthSession.generation&&ServerPlayback.outputTarget==='browser'&&State.currentPodcastEpisode===episode&&State.audio===audio) {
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

function qhCanTogglePlayback() {
  if (AuthSession.state !== 'authenticated') return false;
  if (ServerPlayback.outputTarget === 'server') {
    if (ServerPlayback.playing === null) return false;
    if (ServerPlayback.playing) return true;
    if (ServerPlayback.track_id || ServerPlayback.current_track) return true;
    if (qhQueueSnapshot && Array.isArray(qhQueueSnapshot.items)) return qhQueueSnapshot.items.length > 0;
    return true;
  }
  const a = State.audio;
  if (a && a.paused === false) return true;
  if (a && (a.getAttribute?.('src') || a.src)) return true;
  if (State.currentTrack && (qhValidTrackId(State.currentTrack.id) || qhSyntheticTracks.has(State.currentTrack))) return true;
  if (Array.isArray(BrowserPlayback.queue) && BrowserPlayback.queue.some(item => qhValidTrackId(item?.id))) return true;
  return false;
}

function updatePlayButtons() {
  const isPlaying = ServerPlayback.outputTarget === 'server'
    ? ServerPlayback.playing
    : State.audio?.paused===false;
  const canToggle = qhCanTogglePlayback();

  const playBtns = $$('[data-play-icon]');
  playBtns.forEach(btn => {
    btn.innerHTML = isPlaying===null?fluentIcon('question'):isPlaying?fluentIcon('pause'):fluentIcon('play');
    const key=isPlaying===null?'qh.service.unknown':isPlaying?'qh.player.pause':'common.play';
    const label=t(key);btn.setAttribute('aria-label',label);btn.dataset.i18nLabel=key;btn.title=label;
    btn.disabled=!canToggle;
  });
  $$('#page-dashboard [data-qh-click="play-pause"]').forEach(btn => {
    btn.disabled = !canToggle;
  });
}

const qhSyntheticTracks=new WeakMap();
function qhSetBroadcastTrack(kind,id){
  State.currentPodcastEpisode=kind==='podcast'?{id}:null;
  State.currentTrack=kind==='podcast'?{title:'Podcast Episode (This Browser)',artist:'Podcast',id,duration_ms:0}:{title:'Radio Stream (This Browser)',artist:'Broadcast',id,duration_ms:0};
  qhSyntheticTracks.set(State.currentTrack,kind);
}
function qhTrackTitle(track){const kind=qhSyntheticTracks.get(track);return kind?t('qh.source.'+kind+'_title'):track.title||t('qh.ui.unknown_title');}
function qhTrackArtist(track){const kind=qhSyntheticTracks.get(track);return kind?t('qh.source.'+kind+'_artist'):track.artist||t('qh.ui.unknown_artist');}
function updateNowPlaying(track) {
  if (!track) return;
  const cover = $('#np-cover');
  if (cover) {
    cover.innerHTML = track.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + encodeURIComponent(track.artwork_id) + '" alt="">'
      : '<div class="np-cover-placeholder"><span class="ui-icon fluent-streaming cover-icon" aria-hidden="true"></span></div>';
  }
  const title = $('#np-title');
  const artist = $('#np-artist');
  if (title) title.textContent = qhTrackTitle(track);
  if (artist) artist.textContent = qhTrackArtist(track) + (track.album ? ' — ' + track.album : '');
  const fmt = $('#np-format-badge');
  if (fmt) {
    if (track.format) {
      fmt.style.display = 'inline-block';
      fmt.className = 'badge format';
      fmt.setAttribute('data-format', (track.format || '').toLowerCase());
      fmt.textContent = track.format;
    } else {
      fmt.style.display = 'none';
    }
  }
  const src = $('#np-source-badge');
  if (src) {
    src.style.display = 'inline-block';
    src.className = 'badge stable';
    src.textContent = track.album ? t('qh.legacy.album') : t('qh.music.song');
  }
  const dur = $('#np-duration');
  if (dur) dur.textContent = fmtDur(track.duration_ms);
  qhRenderSignalTruth(track);
  if (typeof qhSyncPlayingRowHighlight === 'function') qhSyncPlayingRowHighlight();
}

function updateMiniPlayer(track) {
  const mp = $('#mini-player');
  if (!mp) return;
  mp.classList.remove('hidden');
  const cover = $('#minibar-cover');
  if (cover) {
    cover.innerHTML = track.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + encodeURIComponent(track.artwork_id) + '" alt="">'
      : fluentIcon('streaming');
  }
  const title = $('#minibar-title');
  const artist = $('#minibar-artist');
  if (title) title.textContent = qhTrackTitle(track);
  if (artist) artist.textContent = qhTrackArtist(track);
  qhRenderShell();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhClearPlaybackProjection(){State.currentTrack=null;State.queue=[];}
function qhResetPlaybackSession(){
  qhStopBrowserAudio(true);
  qhSetPlaybackActionStatus(null);
  qhRenderSignalTruth(null);
  Object.assign(ServerPlayback,{state:'unknown',playing:false,track_id:null,current_track:null,position_ms:0,duration_ms:0,shuffle:false,repeat:'off',outputTarget:'browser',remoteTargetName:null});
  ++qhPlaybackStateRead;
}

function qhResetOutputSession(){closeOutputSelectorModal();qhOutputBusy=false;qhResetOutputObservation();}

// ── Signal Truth, Playback Status & Transport Controls (R4-D04 / R4-D10) ──
function qhSetPlaybackActionStatus(state){
  const el=$('#qh-playback-action-status');if(!el)return;
  if(!state){el.style.display='none';el.textContent='';el.className='badge disabled qh-initial-hidden';return;}
  const map={requested:{cls:'warning',key:'qh.playback.requested'},applied:{cls:'stable',key:'qh.playback.applied'},rejected:{cls:'error',key:'qh.playback.rejected'}};
  const spec=map[state];if(!spec){el.style.display='none';return;}
  el.style.display='inline-block';el.className='badge '+spec.cls;el.textContent=t(spec.key);
}
function qhRenderSignalTruth(track){
  const src=$('#qh-sig-source'),fmt=$('#qh-sig-format'),proc=$('#qh-sig-processing'),out=$('#qh-sig-output'),ver=$('#qh-sig-verification'),sum=$('#qh-sig-summary');
  if(!src||!fmt||!proc||!out||!ver)return;
  const isBrowser=ServerPlayback.outputTarget==='browser';
  if(!track){
    src.textContent='—';fmt.textContent='—';proc.textContent='—';
    out.textContent=isBrowser?t('qh.output.browser'):(qhOutputObservation.state==='selected'?qhOutputLabel(qhOutputObservation.output):t('qh.output.unknown'));
    ver.textContent=t('qh.signal.unverified');
    if(sum)sum.textContent='';
    return;
  }
  const bits=[track.format?String(track.format).toUpperCase():null,Number.isFinite(track.sample_rate)&&track.sample_rate>0?(track.sample_rate/1000).toFixed(1)+' kHz':null,Number.isFinite(track.bit_depth)&&track.bit_depth>0?track.bit_depth+'-bit':null,Number.isFinite(track.bitrate)&&track.bitrate>0?Math.round(track.bitrate/1000)+' kbps':null].filter(Boolean);
  src.textContent=qhSyntheticTracks.has(track)?t('qh.source.'+qhSyntheticTracks.get(track)+'_artist'):t('nav.library');
  fmt.textContent=bits.length?bits.join(' · '):t('qh.service.unknown');
  proc.textContent=isBrowser?t('qh.signal.browser_decode'):t('qh.signal.direct_reported');
  out.textContent=isBrowser?t('qh.output.browser'):(qhOutputObservation.state==='selected'?qhOutputLabel(qhOutputObservation.output):t('qh.output.unknown'));
  ver.textContent=t('qh.signal.unverified');
  if(sum){
    const shortFmt=track.format?String(track.format).toUpperCase():t('qh.service.unknown');
    sum.textContent=shortFmt+' · '+t('qh.signal.unverified');
  }
}

// K18 transport: relative navigation is a UI projection of the confirmed queue.
// Browser seek/volume are local media controls, never a remote write or handoff.
const qhTransportIntents=new WeakMap();
const qhTransportEditing=new WeakSet();
function qhTransportTarget(delta){
  if(AuthSession.state!=='authenticated'||![-1,1].includes(delta)||qhQueueBusy||qhHandoffBusy||qhOutputBusy)return null;
  if(ServerPlayback.outputTarget==='browser'){
    const index=BrowserPlayback.currentIndex,items=BrowserPlayback.queue,track=BrowserPlayback.currentTrack;
    if(!Number.isSafeInteger(index)||index<0||!track||items[index]?.id!==track.id||State.currentTrack?.id!==track.id)return null;
    const pos=index+delta,item=items[pos];return qhValidTrackId(item?.id)?{pos,expected:item.id}:null;
  }
  const q=qhQueueSnapshot;
  if(!q||q.version===undefined||ServerPlayback.playing===null||!Number.isSafeInteger(q.index)||q.items[q.index]?.track_id!==ServerPlayback.track_id)return null;
  const pos=q.index+delta;return q.items[pos]?{pos,expected:q,index:q.index}:null;
}
function qhTransportAudio(){
  const a=State.audio,track=State.currentTrack;
  if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||qhHandoffBusy||qhOutputBusy||!a||!track||!a.getAttribute?.('src'))return null;
  return {audio:a,track,generation:AuthSession.generation,epoch:qhLibraryEpoch,src:a.getAttribute('src')};
}
function qhTransportSame(a,b){return !!a&&!!b&&a.audio===b.audio&&a.track===b.track&&a.generation===b.generation&&a.epoch===b.epoch&&a.src===b.src;}
function qhTransportSeekable(a){
  try{if(!a||!Number.isFinite(a.duration)||a.duration<=0||a.seekable?.length!==1)return null;
    const min=a.seekable.start(0),max=Math.min(a.duration,a.seekable.end(0));return Number.isFinite(min)&&Number.isFinite(max)&&min>=0&&max>min?{min,max}:null;
  }catch(_){return null;}
}
function qhTransportRefresh(){
  // No API reads and no media creation; update only from observed state.
  $$('[data-qh-step]').forEach(b=>{b.disabled=!qhTransportTarget(Number(b.dataset.qhStep));});
  const context=qhTransportAudio(),a=context?.audio,seek=$('#qh-player-seek'),volume=$('#qh-player-volume'),panel=$('#qh-browser-volume'),display=$('#qh-player-progress'),range=qhTransportSeekable(a);
  if(!seek||!volume||!panel||!display)return;
  // Retain an invalid intent until the gesture ends. Deleting it here would let
  // a later input event from the same drag acquire a different track/source.
  for(const el of [seek,volume])if(qhTransportIntents.has(el)&&!qhTransportSame(qhTransportIntents.get(el),context)){qhTransportIntents.set(el,null);qhTransportEditing.delete(el);}
  seek.hidden=seek.disabled=!range;display.hidden=!!range;
  if(range){seek.min=String(range.min);seek.max=String(range.max);if(!qhTransportEditing.has(seek))seek.value=String(Math.max(range.min,Math.min(range.max,a.currentTime)));seek.setAttribute('aria-valuetext',fmtDur(Number(seek.value)*1000));}
  else{seek.value='0';seek.removeAttribute('aria-valuetext');}
  const valid=!!a&&Number.isFinite(a.volume)&&a.volume>=0&&a.volume<=1;panel.hidden=volume.disabled=!valid;
  if(valid&&!qhTransportEditing.has(volume))volume.value=String(Math.round(a.volume*100));
  const label=$('#qh-player-volume-value');if(label)label.textContent=valid?volume.value+'%':'—';
}
async function qhTransportStep(delta){
  const target=qhTransportTarget(delta);if(!target||!canPerformProtectedAction())return;
  try{const result=jumpToQueueItem(target.pos,target.expected,target.index);qhTransportRefresh();await result;}
  finally{qhTransportRefresh();}
}
function qhCommitTransportValue(el){
  if(!el||!['qh-player-seek','qh-player-volume'].includes(el.id)||el!==document.getElementById(el.id))return;
  const intent=qhTransportIntents.get(el),context=qhTransportAudio(),value=Number(el.value);qhTransportIntents.delete(el);qhTransportEditing.delete(el);if(!el.disabled&&context&&canPerformProtectedAction()&&qhTransportSame(intent,context)&&Number.isFinite(value)){
      try{if(el.id.endsWith('seek')){const range=qhTransportSeekable(context.audio);if(range&&value>=range.min&&value<=range.max){BrowserPlayback.setSeekPosition(Math.floor(value*1000));context.audio.currentTime=value;}}else if(value>=0&&value<=100)context.audio.volume=value/100;}catch(_){showToast(t('common.error'),true,'common.error');}
    }qhTransportRefresh();
}
function qhTransportInit(){
  for(const b of $$('[data-qh-step]')){if(b.dataset.qhTransportBound)continue;b.dataset.qhTransportBound='true';b.addEventListener('click',()=>qhTransportStep(Number(b.dataset.qhStep)));}
  for(const id of ['#qh-player-seek','#qh-player-volume']){const el=$(id);if(!el||el.dataset.qhTransportBound)continue;el.dataset.qhTransportBound='true';
    const begin=()=>{qhTransportEditing.delete(el);qhTransportIntents.set(el,el.disabled?null:qhTransportAudio());};
    el.addEventListener('pointerdown',begin);
    // A press/release without an input must not suspend normal progress updates.
    el.addEventListener('pointerup',()=>{if(!qhTransportEditing.has(el)&&qhTransportSame(qhTransportIntents.get(el),qhTransportAudio()))qhTransportIntents.delete(el);});
    el.addEventListener('keydown',event=>{if(['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','PageUp','PageDown'].includes(event.key))begin();});
    el.addEventListener('input',()=>{const context=qhTransportAudio();if(el.disabled||!context)return;if(!qhTransportIntents.has(el))qhTransportIntents.set(el,context);if(!qhTransportSame(qhTransportIntents.get(el),context)){qhTransportIntents.set(el,null);qhTransportEditing.delete(el);qhTransportRefresh();return;}qhTransportEditing.add(el);if(id.endsWith('seek'))el.setAttribute('aria-valuetext',fmtDur(Number(el.value)*1000));else $('#qh-player-volume-value').textContent=el.value+'%';});
    el.addEventListener('change',()=>qhCommitTransportValue(el));
    for(const event of ['blur','pointercancel'])el.addEventListener(event,()=>{if(qhTransportIntents.has(el))qhTransportIntents.set(el,null);qhTransportEditing.delete(el);qhTransportRefresh();});
  }
  qhTransportRefresh();
}


// ── Michi Link & Ecosystem ──────────────────────────────────────
let qhLinkTestRead=0,qhLinkDevicesRead=0;
const qhLinkRevocations=new Set();
function qhBumpLinkTestRead(){return ++qhLinkTestRead;}
function qhBumpLinkDevicesRead(){return ++qhLinkDevicesRead;}
function qhResetLinkTestCounters(){++qhLinkTestRead;++qhLinkDevicesRead;qhLinkRevocations.clear();}
function qhLinkCurrent(epoch){return epoch===qhLibraryEpoch&&AuthSession.state==='authenticated';}
function qhLinkMessage(el,key){qhLocaleText(el,key);}
function qhLinkRows(el,rows){
  if(!el)return;el.replaceChildren();
  for(const [label,value] of rows){const row=document.createElement('div');row.className='panel-row qh-link-row';const a=document.createElement('span'),b=document.createElement('span');a.className='panel-label';qhLocaleValue(a,label);qhLocaleValue(b,value);row.append(a,b);el.append(row);}
}

// ── Michi Home Administrative Enrollment QR & Pending Approvals (R1.7.3 S3 / S5 / S6) ──
function qhHomeAdmin(){return AuthSession.state==='authenticated'&&AuthSession.user?.is_admin===true&&window.location.protocol==='https:';}
const qhHomeMutations=new Map();
function qhHomeMutationStart(kind,id){if(!qhHomeAdmin()||typeof id!=='string'||!id.trim()||id.trim()!==id||id.length>512||id==='.'||id==='..'||/[\u0000-\u001f\u007f]/.test(id))return null;const key=kind+':'+id,epoch=AuthSession.generation,prior=qhHomeMutations.get(key);if(prior?.epoch===epoch)return null;const op={epoch};qhHomeMutations.set(key,op);return {current:()=>qhHomeAdmin()&&AuthSession.generation===epoch&&qhHomeMutations.get(key)===op,release:()=>{if(qhHomeMutations.get(key)===op)qhHomeMutations.delete(key);}};}
function qhLinkLater(fn,ms){return setTimeout(fn,ms);}
var _homeQrGeneration=0,_homeQrBusy=null;
var _homeQrPayload = null;
var _homeQrBlobUrl = null;
var _homeQrTimer = null;
var _homeQrCopyTimer = null;
var _homeQrLastCopyMsg = '';
var _homeQrControlsBound = false;

var _qhLinkPendingCounts = { home: 0, pin: 0 };
var _qhLinkActiveCount = 0;

function qhUpdateLinkStepper(opts) {
  if (opts && Number.isInteger(opts.activeCount) && opts.activeCount >= 0) {
    _qhLinkActiveCount = opts.activeCount;
  }
  var stepper = $('#qh-link-stepper');
  if (!stepper || typeof stepper.querySelectorAll !== 'function') return;
  var hasQr = !!(opts && opts.hasQr) || !!_homeQrPayload;
  var hasPending = (_qhLinkPendingCounts.home + _qhLinkPendingCounts.pin) > 0;
  var hasActive = _qhLinkActiveCount > 0;
  var activeStep = 2;
  if (hasPending) activeStep = 4;
  else if (hasActive) activeStep = 5;
  else if (hasQr) activeStep = 3;
  var steps = stepper.querySelectorAll('.qh-step');
  steps.forEach(function (el, i) {
    el.classList.toggle('active', i < activeStep);
    el.classList.toggle('current', i === activeStep - 1);
  });
}

function qhSelectLinkMethod(method, focusTab) {
  var next = method === 'pin' ? 'pin' : 'home';
  var area = $('[data-qh-link-area="connect"]');
  if (area && typeof area.setAttribute === 'function') area.setAttribute('data-qh-link-method', next);
  var homeTab = $('#qh-link-method-home'), pinTab = $('#qh-link-method-pin');
  if (homeTab) { if (homeTab.classList) homeTab.classList.toggle('active', next === 'home'); if (typeof homeTab.setAttribute === 'function') homeTab.setAttribute('aria-selected', String(next === 'home')); homeTab.tabIndex = next === 'home' ? 0 : -1; }
  if (pinTab) { if (pinTab.classList) pinTab.classList.toggle('active', next === 'pin'); if (typeof pinTab.setAttribute === 'function') pinTab.setAttribute('aria-selected', String(next === 'pin')); pinTab.tabIndex = next === 'pin' ? 0 : -1; }
  if (focusTab) { var active = next === 'pin' ? pinTab : homeTab; if (active && typeof active.focus === 'function') active.focus(); }
  qhUpdateLinkStepper();
}

function qhUpdateLinkPendingSummary() {
  var summary = $('#qh-link-pending-summary');
  var homePanel = $('#home-pairing-panel'), pinPanel = $('#pin-pairing-panel');
  if (homePanel) {
    if (_qhLinkPendingCounts.home > 0) { if (typeof homePanel.setAttribute === 'function') homePanel.setAttribute('data-qh-has-active', 'true'); }
    else if (typeof homePanel.removeAttribute === 'function') homePanel.removeAttribute('data-qh-has-active');
  }
  if (pinPanel) {
    if (_qhLinkPendingCounts.pin > 0) { if (typeof pinPanel.setAttribute === 'function') pinPanel.setAttribute('data-qh-has-active', 'true'); }
    else if (typeof pinPanel.removeAttribute === 'function') pinPanel.removeAttribute('data-qh-has-active');
  }
  qhUpdateLinkStepper();
  if (!summary) return;
  var total = _qhLinkPendingCounts.home + _qhLinkPendingCounts.pin;
  if (total <= 0) {
    qhLocaleValue(summary, '');
    if (summary.classList) summary.classList.add('hidden');
    return;
  }
  if (summary.classList) summary.classList.remove('hidden');
  qhLocaleBind(summary, 'textContent', function () {
    var parts = [];
    if (_qhLinkPendingCounts.home > 0) parts.push(t('qh.compat.pending_title') + ': ' + _qhLinkPendingCounts.home);
    if (_qhLinkPendingCounts.pin > 0) parts.push(t('qh.compat.pin_title') + ': ' + _qhLinkPendingCounts.pin);
    return parts.join(' · ');
  });
}

function bindMichiHomeQrControls() {
  if (_homeQrControlsBound) return;
  _homeQrControlsBound = true;
  var homeTab = $('#qh-link-method-home');
  if (homeTab) homeTab.addEventListener('click', function () { qhSelectLinkMethod('home'); });
  var pinTab = $('#qh-link-method-pin');
  if (pinTab) pinTab.addEventListener('click', function () { qhSelectLinkMethod('pin'); });
  var tablist = $('#qh-link-method-tabs');
  if (tablist) {
    tablist.addEventListener('keydown', function (e) {
      if (!e) return;
      if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
        e.preventDefault();
        var area = $('[data-qh-link-area="connect"]');
        var cur = area && area.getAttribute('data-qh-link-method') === 'pin' ? 'pin' : 'home';
        qhSelectLinkMethod(cur === 'home' ? 'pin' : 'home', true);
      } else if (e.key === 'Home') {
        e.preventDefault();
        qhSelectLinkMethod('home', true);
      } else if (e.key === 'End') {
        e.preventDefault();
        qhSelectLinkMethod('pin', true);
      }
    });
  }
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
  var grantsRefreshBtn = $('#btn-msh-grants-refresh');
  if (grantsRefreshBtn) {
    grantsRefreshBtn.addEventListener('click', function () {
      loadMshAccessGrants();
    });
  }
  var grantsPanel = $('#msh-access-grants-panel');
  if (grantsPanel) {
    grantsPanel.addEventListener('toggle', function () {
      if (grantsPanel.open && AuthSession.state === 'authenticated') {
        loadMshAccessGrants();
      }
    });
  }
}

function qhCompatDetail(err){return err?.qhLocaleError==='qh.compat.home_qr_invalid'||err?.qhLocaleError==='qh.room.unconfirmed'?t(err.qhLocaleError):String(err?.message||err); }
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
  qhLocaleValue(span,text);
  el.appendChild(span);
  if (httpsLinkUrl && /^https:\/\//i.test(httpsLinkUrl)) {
    el.appendChild(document.createTextNode(' '));
    var link = document.createElement('a');
    link.href = httpsLinkUrl;
    qhLocaleText(link,'qh.compat.open_https',{url:httpsLinkUrl});
    link.className='qh-pairing-help-link';
    el.appendChild(link);
  }
}

function setHomeEnrollmentFeedback(kind, text) {
  var el = $('#home-enrollment-feedback');
  if (!el) return;
  if (!text) {
    qhLocaleValue(el,'');
    el.className = 'pairing-banner hidden';
    return;
  }
  el.className = 'pairing-banner pairing-banner--' + (kind || 'ok');
  qhLocaleValue(el,text);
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
  ++_homeQrGeneration;_homeQrBusy=null;clearTimeout(_homeQrCopyTimer);_homeQrCopyTimer=null;
  _homeQrPayload = null;setHomePairingDiagnostic(null,'');
  for(const id of ['#home-qr-home-id','#home-qr-source-id','#home-qr-pinned-url','#home-qr-spki','#home-qr-copy-status']){const el=$(id);if(el)qhLocaleValue(el,'');}
  const gen=$('#btn-home-qr-generate'),regen=$('#btn-home-qr-regenerate');if(gen)gen.disabled=!qhHomeAdmin();if(regen)regen.disabled=!qhHomeAdmin();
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
  if (img) { img.removeAttribute('src');qhLocaleTextAttribute(img,'alt','qh.compat.home_qr_alt'); }
  if (container) container.classList.add('hidden');
  if (regenBtn) regenBtn.classList.add('hidden');
  if (closeBtn) closeBtn.classList.add('hidden');
  if (copyBtn) copyBtn.classList.add('hidden');
  if (genBtn) genBtn.classList.remove('hidden');
  if (countdown) qhLocaleValue(countdown,'--');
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
    closeHomeEnrollmentQr();
    var img = $('#home-qr-img');
    if (img) { img.removeAttribute('src');qhLocaleTextAttribute(img,'alt','qh.compat.home_qr_alt'); }
    qhLocaleText(countdown,'qh.link.qr.expired');
    setHomePairingDiagnostic('warn',qhLocaleKey('qh.link.qr.expired'));
    return;
  }
  qhLocaleText(countdown,'qh.link.qr.remaining',{seconds:remainingSec});
}

async function copyHomeEnrollmentQrJson() {
  var statusEl = $('#home-qr-copy-status');
  if (!qhHomeAdmin()||!_homeQrPayload||_homeQrPayload.expiresAtMillis<=Date.now()) {
    if (statusEl) qhLocaleText(statusEl,'qh.compat.home_copy_unavailable');
    return;
  }
  const generation=_homeQrGeneration,epoch=AuthSession.generation,payload=_homeQrPayload;const current=()=>qhHomeAdmin()&&generation===_homeQrGeneration&&epoch===AuthSession.generation&&payload===_homeQrPayload&&payload.expiresAtMillis>Date.now();
  var text = JSON.stringify(payload);
  var copied = false;
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(text);
      copied = true;
    }
  } catch (clipErr) {
    console.warn('Async clipboard failed, trying fallback:', clipErr);
  }
  if(!current())return;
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
  if (current()&&statusEl) {
    clearTimeout(_homeQrCopyTimer);
    const key=copied?'toast.copied':'qh.compat.home_copy_failed';
    const suffix=key===_homeQrLastCopyMsg?'\u00A0':'';
    _homeQrLastCopyMsg=key;
    qhLocaleValue(statusEl,'');
    requestAnimationFrame(function () {
      if(current())qhLocaleBind(statusEl,'textContent',()=>t(key)+suffix);
    });
    _homeQrCopyTimer = qhLinkLater(function () {
      if(current())qhLocaleValue(statusEl,'');
    }, 2500);
  }
}

async function generateHomeEnrollmentQr() {
  bindMichiHomeQrControls();
  if (!qhHomeAdmin() || !canPerformProtectedAction()) {
    setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.admin_help'));
    return;
  }
  if(_homeQrBusy)return;
  closeHomeEnrollmentQr();const generation=_homeQrGeneration,epoch=AuthSession.generation,operation={};_homeQrBusy=operation;
  const current=()=>qhHomeAdmin()&&epoch===AuthSession.generation&&generation===_homeQrGeneration&&_homeQrBusy===operation;
  var genBtn = $('#btn-home-qr-generate');
  var regenBtn = $('#btn-home-qr-regenerate');
  if (genBtn) genBtn.disabled = true;
  if (regenBtn) regenBtn.disabled = true;
  setHomeEnrollmentFeedback(null, '');

  try {
    var st = await MichiAPI.aircatStatus();if(!current())return;
    if (st?.tls_configured!==true||st.tls_listener_ready!==true) {
      closeHomeEnrollmentQr();
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.home_tls_setup'));
      showToast(null,true,'qh.compat.home_tls_setup');
      return;
    }

    var payload = await MichiAPI.aircatEnrollmentQr();if(!current())return;
    if (!payload || payload.type !== 'michi.aircat.home.enrollment.v1'||!Number.isSafeInteger(payload.expiresAtMillis)||payload.expiresAtMillis<=Date.now()) {
      throw Object.assign(new Error('Invalid Home QR payload'),{qhLocaleError:'qh.compat.home_qr_invalid'});
    }

    var svgText = await MichiAPI.aircatEnrollmentQrSvg(payload);if(!current())return;if(payload.expiresAtMillis<=Date.now())throw Object.assign(new Error('Expired Home QR payload'),{qhLocaleError:'qh.compat.home_qr_invalid'});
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
      qhLocaleTextAttribute(img,'alt','qh.compat.home_qr_alt');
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
    // The first tick can expire/close a payload whose remaining time is <1s.
    // Do not reacquire a timer or overwrite its expiry notice in that case.
    if(!current()||_homeQrPayload!==payload)return;
    _homeQrTimer = setInterval(()=>{if(_homeQrGeneration===generation&&_homeQrPayload===payload&&qhHomeAdmin())updateHomeQrCountdown();}, 1000);

    const qrUrl=String(payload.pinnedBaseUrl||'');
    var profile = st.certificate_profile || 'unknown';
    if (profile === 'self_signed_verified' || profile === 'self_issued_unverified' || profile === 'incomplete_chain') {
      setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.home_android_warn'));
    } else if (st.android_trust_verification_status !== 'verified_with_explicit_trust_roots') {
      setHomePairingDiagnostic('warn', ()=>t('qh.compat.home_qr_active',{url:qrUrl})+' '+t(st.android_trust_verification_status==='verification_failed'?'qh.compat.aircat.trust_failed':'qh.trust.unknown'));
    } else {
      setHomePairingDiagnostic('ok', ()=>t('qh.compat.home_qr_active',{url:qrUrl})+' '+t('qh.compat.aircat.trust_explicit'));
    }
    showToast(null,false,'qh.compat.home_qr_generated');
  } catch (err) {
    if(!current())return;closeHomeEnrollmentQr();
    var pinnedHint = (State.serverInfo && State.serverInfo.tls_ready && State.serverInfo.tls_port)
      ? ('https://' + window.location.hostname + ':' + State.serverInfo.tls_port + '/')
      : null;
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.admin_help'), pinnedHint);
    } else if (err.code === 'TLS_NOT_CONFIGURED' || err.status === 503) {
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.home_tls_setup'));
    } else if (err.status === 401 || err.status === 403) {
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.admin_help'));
    } else {
      setHomePairingDiagnostic('error', ()=>t('qh.compat.home_qr_failed',{detail:qhCompatDetail(err)}));
    }
    if(err?.qhLocaleError==='qh.compat.home_qr_invalid')showToast(null,true,'qh.compat.home_qr_invalid');else showToast(null,true,'qh.compat.home_qr_failed',{detail:String(err.message||err)});
  } finally {
    if(current()){_homeQrBusy=null;if (genBtn) genBtn.disabled = false;if (regenBtn) regenBtn.disabled = false;}
  }
}
window.generateHomeEnrollmentQr = generateHomeEnrollmentQr;

var _homeEnrollmentsReqSeq = 0;
function qhResetHomeEnrollmentsSeq() { ++_homeEnrollmentsReqSeq; }
async function refreshHomeEnrollmentRequests() {
  bindMichiHomeQrControls();
  var reqSeq = ++_homeEnrollmentsReqSeq;
  var authEpoch = _authEpoch;
  var authGen = typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0;
  var listEl = $('#home-pending-enrollments-list');
  if (!qhHomeAdmin() || !canPerformProtectedAction()) {
    if (listEl) qhLocaleText(listEl,'qh.compat.admin_help');
    return;
  }
  if (listEl && !listEl.querySelector('.chain-item')) {
    qhLocaleText(listEl,'common.loading');
  }

  try {
    var st = await MichiAPI.aircatStatus();
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    if (st?.tls_configured!==true||st.tls_listener_ready!==true) {
      setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.home_tls_setup'));
      if (listEl) qhLocaleText(listEl,'qh.compat.home_tls_setup');
      return;
    }

    var pendRes = await MichiAPI.homePendingEnrollments();
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    var requests = qhDeviceRows(pendRes,'requests');
    var seenValidation = new Set();
    for (var vi = 0; vi < requests.length; vi++) {
      var vrid = typeof requests[vi].request_id === 'string' ? requests[vi].request_id.trim() : '';
      if (!vrid || seenValidation.has(vrid)) throw Error('Invalid or duplicate Home enrollment request_id');
      seenValidation.add(vrid);
    }
    if (typeof _qhLinkPendingCounts !== 'undefined' && typeof qhUpdateLinkPendingSummary === 'function') {
      _qhLinkPendingCounts.home = requests.length;
      qhUpdateLinkPendingSummary();
    }
    if (!_homeQrPayload) {
      var profile = st.certificate_profile || 'unknown';
      if (profile === 'self_signed_verified' || profile === 'self_issued_unverified' || profile === 'incomplete_chain') {
        setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.home_android_warn'));
      } else if (st.android_trust_verification_status === 'verified_with_explicit_trust_roots') {
        setHomePairingDiagnostic('ok', () => t('qh.compat.tls_ready') + ' · ' + t('qh.compat.aircat.trust_explicit'));
      } else if (st.android_trust_verification_status === 'verification_failed') {
        setHomePairingDiagnostic('error', () => t('qh.compat.tls_ready') + ' · ' + t('qh.compat.aircat.trust_failed'));
      } else {
        setHomePairingDiagnostic('warn', () => t('qh.compat.tls_ready') + ' · ' + t('qh.trust.unknown'));
      }
    }

    if (!listEl) return;
    var hasDom = typeof listEl.querySelectorAll === 'function' && typeof listEl.insertBefore === 'function' && typeof document !== 'undefined';
    var hadFocus = hasDom && typeof document.activeElement !== 'undefined' && typeof listEl.contains === 'function' && listEl.contains(document.activeElement);
    var canReconcile = hasDom;
    var activeFocus = hadFocus ? document.activeElement : null;

    if (requests.length === 0) {
      qhLocaleValue(listEl,'');
      var emptyP = document.createElement('p');
      emptyP.className='qh-compat-empty';
      qhLocaleText(emptyP,'qh.compat.home_pending_empty');
      listEl.appendChild(emptyP);
      if (hadFocus) {
        var refBtn = $('#btn-home-pending-refresh');
        if (refBtn && refBtn.isConnected && !refBtn.disabled) refBtn.focus();
      }
      return;
    }

    var existingById = new Map();
    if (canReconcile) {
      Array.from(listEl.querySelectorAll('.qh-enrollment-card[data-home-request-id]')).forEach(function (el) {
        var rid = el.getAttribute('data-home-request-id');
        if (rid && !existingById.has(rid)) existingById.set(rid, el);
      });
      Array.from(listEl.children).forEach(function (child) {
        if (!child.classList || !child.classList.contains('qh-enrollment-card') || !child.getAttribute('data-home-request-id')) {
          child.remove();
        }
      });
    } else {
      qhLocaleValue(listEl,'');
    }

    var seenIds = new Set();
    var cursor = canReconcile ? listEl.firstChild : null;

    requests.forEach(function (req) {
      var reqId = String(req.request_id || '');
      var deviceLabel = req.device_name || req.client_michi_id || '';
      var roles = Array.isArray(req.requested_roles) && req.requested_roles.length ? req.requested_roles.join(', ') : null;
      var expires = req.expires_at ? String(req.expires_at) : null;
      var card = (canReconcile && reqId && !seenIds.has(reqId)) ? existingById.get(reqId) : null;
      if (reqId) seenIds.add(reqId);

      if (card) {
        var nameEl = card.querySelector('[data-qh-enroll-name]');
        if (nameEl) { if (req.device_name) { qhLocaleValue(nameEl, String(req.device_name)); } else { qhLocaleText(nameEl, 'qh.compat.device_generic'); } }
        var typeBadge = card.querySelector('[data-qh-enroll-type]');
        if (typeBadge) { if (req.device_type) { qhLocaleValue(typeBadge, String(req.device_type)); } else { qhLocaleText(typeBadge, 'qh.service.unknown'); } }
        var meta = card.querySelector('.meta');
        if (meta) {
          qhLocaleBind(meta, 'textContent', () => 'Michi ID: ' + (req.client_michi_id || '--') + ' · ' + t('qh.compat.roles_requested', { roles: roles || t('qh.compat.roles_none') }) + (expires ? ' · ' + t('qh.compat.expires_at', { time: expires }) : ''));
        }
        card._qhEnrollLabel = deviceLabel;
        if (card !== cursor) listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
        return;
      }

      card = document.createElement('div');
      card.className = 'chain-item qh-enrollment-card';
      if (reqId) card.setAttribute('data-home-request-id', reqId);
      card._qhEnrollLabel = deviceLabel;

      var info = document.createElement('div');
      info.className = 'info';

      var titleRow = document.createElement('div');
      titleRow.className = 'name';
      var nameSpan = document.createElement('span');
      nameSpan.setAttribute('data-qh-enroll-name', 'true');
      if (req.device_name) nameSpan.textContent = String(req.device_name); else qhLocaleText(nameSpan, 'qh.compat.device_generic');
      titleRow.appendChild(nameSpan); titleRow.appendChild(document.createTextNode(' '));
      var typeBadgeEl = document.createElement('span');
      typeBadgeEl.className = 'badge beta';
      typeBadgeEl.setAttribute('data-qh-enroll-type', 'true');
      if (req.device_type) typeBadgeEl.textContent = String(req.device_type); else qhLocaleText(typeBadgeEl, 'qh.service.unknown');
      var pendingBadge = document.createElement('span');
      pendingBadge.className = 'badge qh-enrollment-pending';
      qhLocaleText(pendingBadge, 'qh.job.pending');
      titleRow.appendChild(typeBadgeEl);
      titleRow.appendChild(pendingBadge);

      var metaEl = document.createElement('div');
      metaEl.className = 'meta';
      qhLocaleBind(metaEl, 'textContent', () => 'Michi ID: ' + (req.client_michi_id || '--') + ' · ' + t('qh.compat.roles_requested', { roles: roles || t('qh.compat.roles_none') }) + (expires ? ' · ' + t('qh.compat.expires_at', { time: expires }) : ''));

      info.appendChild(titleRow);
      info.appendChild(metaEl);

      var actions = document.createElement('div');
      actions.className = 'qh-enrollment-actions';

      var approveBtn = document.createElement('button');
      approveBtn.type = 'button';
      approveBtn.className = 'btn btn-sm btn-primary';
      qhLocaleText(approveBtn, 'qh.compat.home_approve');
      approveBtn.setAttribute('data-home-enroll-approve', reqId);
      approveBtn.addEventListener('click', function () {
        approveHomeEnrollmentRequest(reqId, card._qhEnrollLabel || '');
      });

      var rejectBtn = document.createElement('button');
      rejectBtn.type = 'button';
      rejectBtn.className = 'btn btn-sm btn-ghost';
      qhLocaleText(rejectBtn, 'qh.compat.home_reject');
      rejectBtn.setAttribute('data-home-enroll-reject', reqId);
      rejectBtn.addEventListener('click', function () {
        rejectHomeEnrollmentRequest(reqId, card._qhEnrollLabel || '');
      });

      actions.appendChild(approveBtn);
      actions.appendChild(rejectBtn);
      card.appendChild(info);
      card.appendChild(actions);
      if (canReconcile) {
        listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
      } else {
        listEl.appendChild(card);
      }
    });

    if (canReconcile) {
      existingById.forEach(function (el, rid) {
        if (!seenIds.has(rid) && el.parentNode === listEl) el.remove();
      });
      if (hadFocus && document.activeElement !== activeFocus) {
        if (activeFocus && activeFocus.isConnected && !activeFocus.disabled) activeFocus.focus();
        else {
          var fallbackBtn = $('#btn-home-pending-refresh');
          if (fallbackBtn && fallbackBtn.isConnected && !fallbackBtn.disabled) fallbackBtn.focus();
        }
      }
    }
  } catch (err) {
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    var pinnedHint = (State.serverInfo && State.serverInfo.tls_ready && State.serverInfo.tls_port)
      ? ('https://' + window.location.hostname + ':' + State.serverInfo.tls_port + '/')
      : null;
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.admin_help'), pinnedHint);
      if (listEl) qhLocaleText(listEl,'qh.compat.admin_help');
    } else {
      if (listEl) qhLocaleText(listEl,'qh.compat.home_read_failed',{detail:String(err.message||err)});
    }
  }
}
window.refreshHomeEnrollmentRequests = refreshHomeEnrollmentRequests;

async function approveHomeEnrollmentRequest(requestId, deviceLabel) {
  const op=qhHomeMutationStart('enrollment',requestId);if(!op)return;const current=op.current;++_homeEnrollmentsReqSeq;
  try {
    const receipt=await MichiAPI.approveHomeEnrollment(requestId);if(!current())return;if(receipt?.status!=='approved'||receipt.request_id!==requestId)throw Object.assign(Error('Unconfirmed operation'),{qhLocaleError:'qh.room.unconfirmed'});
    setHomeEnrollmentFeedback('ok', qhLocaleKey('qh.compat.home_approved',{device:deviceLabel||requestId}));
    showToast(null,false,'qh.compat.home_approved',{device:deviceLabel||requestId});
    await refreshHomeEnrollmentRequests();
    if (current()&&typeof refreshHomeRoster === 'function') {
      await refreshHomeRoster();
    }
  } catch (err) {
    if(!current())return;
    setHomeEnrollmentFeedback('error', ()=>t('qh.compat.home_action_failed',{detail:qhCompatDetail(err)}));
    if(err?.qhLocaleError==='qh.room.unconfirmed')showToast(null,true,'qh.room.unconfirmed');else showToast(null,true,'qh.compat.home_action_failed',{detail:String(err.message||err)});
    if(current())await refreshHomeEnrollmentRequests();
  }finally{op.release();}
}

async function rejectHomeEnrollmentRequest(requestId, deviceLabel) {
  const op=qhHomeMutationStart('enrollment',requestId);if(!op)return;const current=op.current;++_homeEnrollmentsReqSeq;
  try {
    const receipt=await MichiAPI.rejectHomeEnrollment(requestId);if(!current())return;if(receipt?.status!=='rejected'||receipt.request_id!==requestId)throw Object.assign(Error('Unconfirmed operation'),{qhLocaleError:'qh.room.unconfirmed'});
    setHomeEnrollmentFeedback('warn', qhLocaleKey('qh.compat.home_rejected',{device:deviceLabel||requestId}));
    showToast(null,false,'qh.compat.home_rejected',{device:deviceLabel||requestId});
    await refreshHomeEnrollmentRequests();
  } catch (err) {
    if(!current())return;
    setHomeEnrollmentFeedback('error', ()=>t('qh.compat.home_action_failed',{detail:qhCompatDetail(err)}));
    if(err?.qhLocaleError==='qh.room.unconfirmed')showToast(null,true,'qh.room.unconfirmed');else showToast(null,true,'qh.compat.home_action_failed',{detail:String(err.message||err)});
    if(current())await refreshHomeEnrollmentRequests();
  }finally{op.release();}
}


// ── MSH Granular Access Grants, Requests, Diff Preview & Transfers (R3-D04 / R4-D06 / R4-D07 / CL03 / CL04) ──
// Single-owner module using ONLY the 5 canonical presets and exact scope registry
// from crates/michi-api/src/access.rs (`library_only`, `music_control`, `playlist_collab`,
// `transfers`, `limited_manage`) plus real CAS expected_revision, draft-preserving 409
// conflict recovery, subset approval, and real Operational Transfer & Activity Center.
const QH_MSH_CANONICAL_PRESETS = [
  'library_only',
  'music_control',
  'playlist_collab',
  'transfers',
  'limited_manage',
];

// Exact mirror of crates/michi-api/src/access.rs::PresetProfile::expand_scopes()
const QH_MSH_PRESET_SCOPES = Object.freeze({
  library_only: ['hub.read', 'catalog.read', 'playlist.read', 'playback.read'],
  music_control: ['hub.read', 'catalog.read', 'playlist.read', 'playback.read', 'playback.control', 'queue.write', 'output.read', 'output.control'],
  playlist_collab: ['hub.read', 'catalog.read', 'playlist.read', 'playlist.write', 'playback.read'],
  transfers: ['hub.read', 'catalog.read', 'playlist.read', 'aircat.pull', 'aircat.push', 'sync.read', 'sync.write'],
  limited_manage: ['hub.read', 'catalog.read', 'playlist.read', 'playback.read', 'output.read', 'output.control', 'rooms.manage', 'library.maintenance', 'settings.read', 'settings.write.safe'],
});

const QH_MSH_POLICY_KEYS = [
  'remote_control_enabled',
  'remote_catalog_enabled',
  'aircat_pull_enabled',
  'aircat_push_enabled',
  'sync_delegation_enabled',
  'safe_settings_delegation_enabled',
];

// Preserves operator draft preset selections across 409 GRANT_REVISION_CONFLICT reloads, scoped by AuthSession.generation
const _qhGrantDrafts = new Map();
let _qhCachedTransferRoots = [];
let _qhSelectedTransferId = null;

function qhGrantDraftKey(pid) {
  return String(typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0) + ':' + String(pid || '');
}

function qhPruneStaleGrantDrafts() {
  var prefix = String(typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0) + ':';
  Array.from(_qhGrantDrafts.keys()).forEach(function (k) {
    if (!k.startsWith(prefix)) _qhGrantDrafts.delete(k);
  });
}

function qhScopePolicyKey(scope) {
  var s = String(scope || '');
  if (s === 'catalog.read' || s === 'playlist.read' || s === 'playlist.write') return 'remote_catalog_enabled';
  if (s === 'playback.control' || s === 'queue.write' || s === 'output.control' || s === 'rooms.manage') return 'remote_control_enabled';
  if (s === 'aircat.pull') return 'aircat_pull_enabled';
  if (s === 'aircat.push') return 'aircat_push_enabled';
  if (s === 'sync.read' || s === 'sync.write') return 'sync_delegation_enabled';
  if (s === 'settings.write.safe') return 'safe_settings_delegation_enabled';
  return null;
}

function qhTransferProgressEl(s) {
  var wrap = document.createElement('div');
  wrap.className = 'qh-transfer-progress';
  wrap.setAttribute('role', 'progressbar');
  var pct = 0;
  var mod = '';
  if (s.is_published) {
    pct = 100;
    mod = 'qh-transfer-progress__fill--ok';
  } else if (s.upper === 'FAILED' || s.upper === 'CANCELLED') {
    pct = s.declared_size_bytes > 0 && s.received_bytes !== null
      ? Math.max(4, Math.min(100, Math.round((s.received_bytes / s.declared_size_bytes) * 100)))
      : 100;
    mod = 'qh-transfer-progress__fill--err';
  } else if (s.can_retry || s.upper === 'IMPORT_PENDING' || s.upper === 'VERIFIED') {
    pct = 92;
    mod = 'qh-transfer-progress__fill--warn';
  } else if (s.declared_size_bytes > 0 && s.received_bytes !== null) {
    pct = Math.max(4, Math.min(92, Math.round((s.received_bytes / s.declared_size_bytes) * 100)));
  } else if (s.upper === 'ADMITTED' || s.upper === 'PROPOSED') {
    pct = 10;
  }
  wrap.setAttribute('aria-valuemin', '0');
  wrap.setAttribute('aria-valuemax', '100');
  wrap.setAttribute('aria-valuenow', String(pct));
  var fill = document.createElement('div');
  fill.className = 'qh-transfer-progress__fill' + (mod ? ' ' + mod : '');
  fill.style.width = pct + '%';
  wrap.appendChild(fill);
  return wrap;
}

function qhInferCredentialKindKey(g) {
  var kind = String(g && (g.credential_kind || g.auth_kind) || '').toLowerCase();
  var pid = String(g && g.principal_id || '').toLowerCase();
  if (kind.includes('home') || pid.startsWith('home:')) return 'qh.access.cred_home';
  if (kind.includes('pin') || pid.startsWith('pin:') || pid.startsWith('device:')) return 'qh.access.cred_pin';
  return 'qh.access.cred_legacy';
}

function qhGroupScopesByDomain(scopes) {
  var groups = { library: [], playback: [], playlists: [], transfers: [], admin: [] };
  (Array.isArray(scopes) ? scopes : []).forEach(function (s) {
    var str = String(s || '');
    if (str.startsWith('catalog.') || str.startsWith('stream.') || str.startsWith('library.')) groups.library.push(str);
    else if (str.startsWith('playback.') || str.startsWith('queue.') || str.startsWith('output.') || str.startsWith('rooms.')) groups.playback.push(str);
    else if (str.startsWith('playlist')) groups.playlists.push(str);
    else if (str.startsWith('aircat.') || str.startsWith('sync.') || str.startsWith('transfer')) groups.transfers.push(str);
    else if (str) groups.admin.push(str);
  });
  return groups;
}

function qhFormatScopeDiff(oldPreset, newPreset, currentScopes) {
  var before = new Set(Array.isArray(currentScopes) && currentScopes.length ? currentScopes : (QH_MSH_PRESET_SCOPES[oldPreset] || []));
  var after = new Set(QH_MSH_PRESET_SCOPES[newPreset] || []);
  var added = [], removed = [];
  after.forEach(function (s) { if (!before.has(s)) added.push('+' + s); });
  before.forEach(function (s) { if (!after.has(s)) removed.push('-' + s); });
  return { added: added, removed: removed };
}

function qhFormatResourceSummary(resources) {
  if (!resources || typeof resources !== 'object') return '';
  var parts = [];
  Object.keys(resources).forEach(function (k) {
    var v = resources[k];
    if (Array.isArray(v) && v.length) parts.push(k + '=' + v.join(','));
    else if (typeof v === 'string' && v.trim()) parts.push(k + '=' + v.trim());
  });
  return parts.join(' · ');
}

function qhRenderGrantDiff(diffBox, oldPreset, selectedPreset, currentScopes) {
  if (!selectedPreset || selectedPreset === oldPreset) {
    diffBox.classList.add('hidden');
    diffBox.textContent = '';
    return;
  }
  var d = qhFormatScopeDiff(oldPreset, selectedPreset, currentScopes);
  var parts = [t('qh.access.preview_changes') + ': ' + (oldPreset || 'custom') + ' -> ' + selectedPreset];
  if (d.added.length) parts.push(d.added.join(' '));
  if (d.removed.length) parts.push(d.removed.join(' '));
  diffBox.textContent = parts.join(' · ');
  diffBox.classList.remove('hidden');
}

async function loadMshAccessGrants() {
  var container = $('#msh-access-grants-list');
  if (!container) return;
  if (AuthSession.state !== 'authenticated') {
    _qhGrantDrafts.clear();
    container.textContent = '';
    var p = document.createElement('p');
    p.className = 'qh-muted-help';
    p.dataset.i18n = 'qh.compat.admin_help';
    p.textContent = t('qh.compat.admin_help');
    container.appendChild(p);
    return;
  }
  var authGen = AuthSession.generation;
  var prevFocusKey = document.activeElement?.dataset?.qhMshFocus || null;
  var prevScrollTop = container.scrollTop;
  try {
    var results = await Promise.allSettled([
      MichiAPI.listAccessGrants(),
      MichiAPI.listAccessRequests(),
      MichiAPI.getAccessPolicies(),
    ]);
    if (authGen !== AuthSession.generation) return;
    if (results[0].status !== 'fulfilled') throw results[0].reason;

    var grantsResp = results[0].value;
    var reqResp = results[1].status === 'fulfilled' ? results[1].value : null;
    var polResp = results[2].status === 'fulfilled' ? results[2].value : null;

    var grants = Array.isArray(grantsResp && grantsResp.grants) ? grantsResp.grants : [];
    qhPruneStaleGrantDrafts();
    var requests = Array.isArray(reqResp && reqResp.requests)
      ? reqResp.requests.filter(function (r) { return r && r.status === 'pending'; })
      : [];
    var policies = polResp && polResp.policies && typeof polResp.policies === 'object' ? polResp.policies : null;

    container.textContent = '';

    var conflictBanner = document.createElement('div');
    conflictBanner.id = 'qh-msh-conflict-banner';
    conflictBanner.className = 'pairing-banner pairing-banner--warn hidden';
    conflictBanner.setAttribute('role', 'alert');
    container.appendChild(conflictBanner);

    function showConflictBanner(focusKeyAfterReload) {
      conflictBanner.textContent = '';
      var msg = document.createElement('span');
      msg.textContent = t('qh.access.conflict');
      var reload = document.createElement('button');
      reload.type = 'button';
      reload.id = 'qh-msh-conflict-reload-btn';
      reload.className = 'btn btn-sm btn-ghost';
      reload.textContent = t('qh.access.reload_latest');
      reload.addEventListener('click', async function () {
        await loadMshAccessGrants();
        if (focusKeyAfterReload) {
          var targetEl = container.querySelector('[data-qh-msh-focus="' + CSS.escape(focusKeyAfterReload) + '"]');
          if (targetEl && !targetEl.disabled) targetEl.focus();
        }
      });
      conflictBanner.appendChild(msg);
      conflictBanner.appendChild(reload);
      conflictBanner.classList.remove('hidden');
      reload.focus();
    }

    // 1. Global Hub Policies (R3-B01)
    if (policies) {
      var polBox = document.createElement('div');
      polBox.className = 'qh-msh-policies-group';
      polBox.dataset.qhMshSection = 'policies';
      QH_MSH_POLICY_KEYS.forEach(function (polKey) {
        if (typeof policies[polKey] !== 'boolean') return;
        var row = document.createElement('div');
        row.className = 'device-card qh-policy-row';
        var info = document.createElement('div');
        info.className = 'device-card__info';
        var label = document.createElement('div');
        label.className = 'device-card__name panel-mono';
        label.textContent = polKey;
        info.appendChild(label);
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'btn btn-sm ' + (policies[polKey] ? 'btn-primary' : 'btn-ghost');
        btn.setAttribute('aria-pressed', String(policies[polKey]));
        btn.dataset.qhMshFocus = 'policy:' + polKey;
        btn.textContent = policies[polKey] ? t('qh.ui.enabled') : t('qh.ui.disabled');
        btn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            var body = {};
            body[polKey] = !policies[polKey];
            await MichiAPI.updateAccessPolicies(body);
            loadMshAccessGrants();
          } catch (err) {
            showToast(qhCompatDetail(err), true);
          }
        });
        row.appendChild(info);
        row.appendChild(btn);
        polBox.appendChild(row);
      });
      container.appendChild(polBox);
    }

    // 2. Pending Access Requests with Subset Scope Approval (R3-B03 / R4-D06 / CL03)
    if (requests.length) {
      var reqBox = document.createElement('div');
      reqBox.className = 'qh-msh-requests-group';
      reqBox.dataset.qhMshSection = 'requests';
      requests.forEach(function (req) {
        var card = document.createElement('div');
        card.className = 'device-card qh-request-row';
        card.dataset.requestId = String(req.request_id || '');
        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name panel-mono';
        title.textContent = String(req.principal_id || 'principal');
        var meta = document.createElement('div');
        meta.className = 'device-card__meta';
        var reqScopes = Array.isArray(req.requested_scopes) ? req.requested_scopes : [];
        meta.textContent = reqScopes.join(', ') + (req.reason ? ' · ' + String(req.reason) : '');
        info.appendChild(title);
        info.appendChild(meta);

        // Subset scope checkboxes
        var checkboxes = [];
        if (reqScopes.length) {
          var scopeList = document.createElement('div');
          scopeList.className = 'qh-scope-checklist';
          reqScopes.forEach(function (sc) {
            var lbl = document.createElement('label');
            lbl.className = 'qh-scope-check';
            var cb = document.createElement('input');
            cb.type = 'checkbox';
            cb.checked = true;
            cb.value = String(sc);
            cb.className = 'qh-checkbox';
            var span = document.createElement('span');
            span.className = 'panel-mono';
            span.textContent = String(sc);
            lbl.appendChild(cb);
            lbl.appendChild(span);
            scopeList.appendChild(lbl);
            checkboxes.push(cb);
          });
          info.appendChild(scopeList);
        }

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var approveBtn = document.createElement('button');
        approveBtn.type = 'button';
        approveBtn.className = 'btn btn-sm btn-ghost';
        approveBtn.dataset.qhMshFocus = 'req-approve:' + String(req.request_id || '');
        approveBtn.textContent = t('qh.access.approve_selected');
        approveBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          var selected = checkboxes.length
            ? checkboxes.filter(function (c) { return c.checked; }).map(function (c) { return c.value; })
            : reqScopes;
          try {
            await MichiAPI.approveAccessRequest(req.request_id, { scopes: selected });
            loadMshAccessGrants();
          } catch (err) {
            if (err && err.status === 409) showConflictBanner(approveBtn.dataset.qhMshFocus);
            showToast(qhCompatDetail(err), true);
          }
        });
        var rejectBtn = document.createElement('button');
        rejectBtn.type = 'button';
        rejectBtn.className = 'btn btn-sm btn-danger';
        rejectBtn.dataset.qhMshFocus = 'req-reject:' + String(req.request_id || '');
        rejectBtn.textContent = t('common.cancel');
        rejectBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.rejectAccessRequest(req.request_id);
            loadMshAccessGrants();
          } catch (err) {
            showToast(qhCompatDetail(err), true);
          }
        });
        actions.appendChild(approveBtn);
        actions.appendChild(rejectBtn);
        card.appendChild(info);
        card.appendChild(actions);
        reqBox.appendChild(card);
      });
      container.appendChild(reqBox);
    }

    // 3. Active & Revoked Device Access Grants with Grouped Scopes, Resource Restrictions, Draft-Preserving CAS & Diff Preview (R4-D06 / CL03)
    if (!grants.length) {
      var empty = document.createElement('p');
      empty.className = 'qh-muted-help';
      empty.dataset.i18n = 'qh.device.roster_empty';
      empty.textContent = t('qh.device.roster_empty');
      container.appendChild(empty);
    } else {
      grants.forEach(function (g) {
        var pid = String(g.principal_id || '');
        var card = document.createElement('div');
        card.className = 'device-card qh-grant-row';
        card.dataset.principalId = pid;

        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name';
        title.textContent = (g.device_name || pid || 'device') + ' [' + (g.preset_profile || 'custom') + ']';
        var credBadge = document.createElement('span');
        credBadge.className = 'badge ' + (g.revoked_at ? 'error' : 'format') + ' qh-cred-badge';
        credBadge.textContent = t(qhInferCredentialKindKey(g));
        title.appendChild(document.createTextNode(' '));
        title.appendChild(credBadge);

        var meta = document.createElement('div');
        meta.className = 'device-card__meta panel-mono';
        var revNum = Number.isInteger(g.grant_revision) ? g.grant_revision : 0;
        var stateLabel = g.revoked_at ? 'revoked' : 'active';
        var resSummary = qhFormatResourceSummary(g.resources);
        meta.textContent = pid + ' · rev ' + String(revNum) + ' · ' + stateLabel + (resSummary ? ' · ' + resSummary : '');
        info.appendChild(title);
        info.appendChild(meta);

        // Effective scopes grouped by domain
        var effScopes = Array.isArray(g.scopes) && g.scopes.length ? g.scopes : (QH_MSH_PRESET_SCOPES[g.preset_profile] || []);
        var grouped = qhGroupScopesByDomain(effScopes);
        var scopeWrap = document.createElement('div');
        scopeWrap.className = 'qh-scope-domains';
        var domainLabels = {
          library: 'qh.access.domain_library',
          playback: 'qh.access.domain_playback',
          playlists: 'qh.access.domain_playlists',
          transfers: 'qh.access.domain_transfers',
          admin: 'qh.access.domain_admin',
        };
        Object.keys(grouped).forEach(function (dom) {
          if (!grouped[dom].length) return;
          var blockedBy = [];
          if (policies) {
            grouped[dom].forEach(function (sc) {
              var pk = qhScopePolicyKey(sc);
              if (pk && policies[pk] === false && !blockedBy.includes(pk)) blockedBy.push(pk);
            });
          }
          var chip = document.createElement('span');
          chip.className = 'qh-scope-domain-chip' + (blockedBy.length ? ' qh-scope-domain-chip--blocked' : '');
          chip.textContent = t(domainLabels[dom] || 'qh.access.domain_admin') + ': ' + grouped[dom].join(', ') + (blockedBy.length ? ' [' + t('qh.ui.disabled') + ']' : '');
          if (blockedBy.length) chip.title = blockedBy.join(', ') + ' = false';
          scopeWrap.appendChild(chip);
        });
        if (scopeWrap.children.length) info.appendChild(scopeWrap);

        var diffBox = document.createElement('div');
        diffBox.className = 'qh-grant-diff hidden';
        diffBox.setAttribute('aria-live', 'polite');
        info.appendChild(diffBox);

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var select = document.createElement('select');
        select.className = 'panel-select panel-select--sm';
        select.setAttribute('aria-label', pid || 'preset');
        select.dataset.qhMshFocus = 'grant-select:' + pid;
        var draftKey = qhGrantDraftKey(pid);
        var savedDraft = _qhGrantDrafts.get(draftKey);
        var initialPreset = savedDraft && QH_MSH_CANONICAL_PRESETS.includes(savedDraft) ? savedDraft : (g.preset_profile || QH_MSH_CANONICAL_PRESETS[0]);
        QH_MSH_CANONICAL_PRESETS.forEach(function (preset) {
          var opt = document.createElement('option');
          opt.value = preset;
          opt.textContent = preset;
          if (initialPreset === preset) opt.selected = true;
          select.appendChild(opt);
        });

        // If a draft survived a 409 conflict reload, display its live diff immediately
        if (savedDraft) {
          qhRenderGrantDiff(diffBox, g.preset_profile, select.value, g.scopes);
        }

        select.addEventListener('change', function () {
          if (select.value === g.preset_profile) {
            _qhGrantDrafts.delete(draftKey);
          } else {
            _qhGrantDrafts.set(draftKey, select.value);
          }
          qhRenderGrantDiff(diffBox, g.preset_profile, select.value, g.scopes);
        });

        var saveBtn = document.createElement('button');
        saveBtn.type = 'button';
        saveBtn.className = 'btn btn-sm btn-ghost';
        saveBtn.dataset.qhMshFocus = 'grant-save:' + pid;
        saveBtn.textContent = t('common.save');
        saveBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          var chosenPreset = select.value;
          try {
            await MichiAPI.updateAccessGrant(pid, {
              preset_profile: chosenPreset,
              expected_revision: revNum,
            });
            _qhGrantDrafts.delete(draftKey);
            loadMshAccessGrants();
          } catch (err) {
            if (err && (err.status === 409 || err.code === 'GRANT_REVISION_CONFLICT')) {
              _qhGrantDrafts.set(draftKey, chosenPreset);
              showConflictBanner('grant-save:' + pid);
            }
            showToast(qhCompatDetail(err), true);
          }
        });

        var revokeBtn = document.createElement('button');
        revokeBtn.type = 'button';
        revokeBtn.className = 'btn btn-sm btn-danger';
        revokeBtn.dataset.qhMshFocus = 'grant-revoke:' + pid;
        revokeBtn.textContent = t('qh.link.revoke');
        revokeBtn.disabled = !!g.revoked_at;
        revokeBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.revokeAccessGrant(pid, revNum);
            _qhGrantDrafts.delete(draftKey);
            loadMshAccessGrants();
          } catch (err) {
            if (err && (err.status === 409 || err.code === 'GRANT_REVISION_CONFLICT')) {
              showConflictBanner('grant-revoke:' + pid);
            }
            showToast(qhCompatDetail(err), true);
          }
        });

        actions.appendChild(select);
        actions.appendChild(saveBtn);
        actions.appendChild(revokeBtn);
        card.appendChild(info);
        card.appendChild(actions);
        container.appendChild(card);
      });
    }

    container.scrollTop = prevScrollTop;
    if (prevFocusKey) {
      var target = container.querySelector('[data-qh-msh-focus="' + CSS.escape(prevFocusKey) + '"]');
      if (target && !target.disabled) target.focus();
    }
  } catch (err) {
    if (authGen !== AuthSession.generation) return;
    container.textContent = '';
    var errEl = document.createElement('p');
    errEl.className = 'qh-muted-help';
    errEl.textContent = qhCompatDetail(err);
    container.appendChild(errEl);
  }
}

// ── Operational Transfer & Activity Center (R4-D07 / CL04) ──
function qhNormalizePushSession(raw) {
  if (!raw || typeof raw !== 'object') return null;
  var s = (raw.session && typeof raw.session === 'object') ? raw.session : raw;
  var state = String(s.state || s.status || 'unknown');
  var upper = state.toUpperCase();
  var received = Number.isFinite(s.received_bytes) ? s.received_bytes : (Number.isFinite(s.total_bytes) ? s.total_bytes : null);
  var declared = Number.isFinite(s.declared_size_bytes) ? s.declared_size_bytes : (Number.isFinite(s.total_bytes) ? s.total_bytes : null);
  return {
    session_id: String(s.session_id || ''),
    owner_principal_id: String(s.owner_principal_id || ''),
    state: state,
    upper: upper,
    index_state: String(s.index_state || 'NONE'),
    destination_root_id: String(s.destination_root_id || s.root_alias || ''),
    filename: String(s.filename || s.relative_path || s.session_id || ''),
    received_bytes: received,
    declared_size_bytes: declared,
    published_track_id: s.published_track_id || s.track_id || null,
    receipt_id: s.receipt_id || null,
    error_code: s.error_code || null,
    error_message: s.error_message || null,
    can_retry: s.can_retry === true || upper === 'IMPORT_PENDING' || upper === 'STAGED' || raw.import_pending === true,
    can_cancel: ['PROPOSED', 'ADMITTED', 'RECEIVING', 'VERIFIED', 'IMPORT_PENDING'].includes(upper),
    is_published: upper === 'PUBLISHED' || upper === 'INDEXED' || upper === 'COMMITTED',
    is_error: ['FAILED', 'QUARANTINED', 'RECONCILIATION_REQUIRED', 'REJECTED'].includes(upper),
  };
}

async function qhFetchTransferRoots() {
  if (!AuthSession.user || AuthSession.user.is_admin !== true) return _qhCachedTransferRoots;
  try {
    var resp = await MichiAPI.adminAircatRoots();
    if (resp && Array.isArray(resp.roots)) {
      _qhCachedTransferRoots = resp.roots;
    }
  } catch (_) {}
  return _qhCachedTransferRoots;
}

async function loadTransferCenter() {
  var listEl = $('#qh-transfer-sessions-list');
  var syncEl = $('#qh-transfer-sync-list');
  if (!listEl) return;
  if (AuthSession.state !== 'authenticated') {
    listEl.textContent = '';
    if (syncEl) syncEl.textContent = '';
    _qhCachedTransferRoots = [];
    _qhSelectedTransferId = null;
    return;
  }
  var authGen = AuthSession.generation;
  var statusFilter = ($('#qh-transfer-filter-status')?.value || '').trim();
  var principalFilter = ($('#qh-transfer-filter-principal')?.value || '').trim();
  listEl.textContent = t('common.loading');
  try {
    var isAdmin = AuthSession.user && AuthSession.user.is_admin === true;
    var pushSessions = [];
    var syncUploads = [];
    if (isAdmin) {
      var [adminRes, actRes] = await Promise.allSettled([
        MichiAPI.adminAircatPushSessions({
          status: statusFilter || undefined,
          principal_id: principalFilter || undefined,
          limit: 50,
          offset: 0,
        }),
        MichiAPI.activityMy(),
      ]);
      if (authGen !== AuthSession.generation) return;
      if (adminRes.status === 'fulfilled' && adminRes.value) {
        if (Array.isArray(adminRes.value.sessions)) pushSessions = adminRes.value.sessions;
        if (Array.isArray(adminRes.value.roots)) _qhCachedTransferRoots = adminRes.value.roots;
      }
      if (actRes.status === 'fulfilled' && actRes.value && Array.isArray(actRes.value.sync_uploads)) {
        syncUploads = actRes.value.sync_uploads;
      }
    } else {
      var act = await MichiAPI.activityMy();
      if (authGen !== AuthSession.generation) return;
      if (act && Array.isArray(act.aircat_pushes)) {
        pushSessions = act.aircat_pushes.filter(function (s) {
          if (statusFilter && String(s.state || '').toUpperCase() !== statusFilter.toUpperCase()) return false;
          return true;
        });
      }
      if (act && Array.isArray(act.sync_uploads)) syncUploads = act.sync_uploads;
    }

    listEl.textContent = '';
    var stripEl = $('#qh-transfer-summary-strip');
    if (stripEl) {
      stripEl.textContent = '';
      var normAll = pushSessions.map(qhNormalizePushSession).filter(function (x) { return x && x.session_id; });
      var pubCount = normAll.filter(function (x) { return x.is_published; }).length;
      var pendCount = normAll.filter(function (x) { return x.can_retry || x.upper === 'IMPORT_PENDING'; }).length;
      var errCount = normAll.filter(function (x) { return x.is_error; }).length;
      var addStat = function (label, val, mod) {
        var pill = document.createElement('span');
        pill.className = 'qh-transfer-stat' + (mod ? ' ' + mod : '');
        pill.textContent = label + ': ' + String(val);
        stripEl.appendChild(pill);
      };
      if (normAll.length || syncUploads.length) {
        addStat(t('qh.transfers.state_published'), pubCount, pubCount ? 'qh-transfer-stat--ok' : '');
        addStat(t('qh.transfers.state_import_pending'), pendCount, pendCount ? 'qh-transfer-stat--warn' : '');
        if (errCount) addStat(t('qh.transfers.state_failed'), errCount, 'qh-transfer-stat--err');
        addStat(t('qh.transfers.sync_uploads'), syncUploads.length, '');
      }
    }
    if (!pushSessions.length) {
      var emptyP = document.createElement('p');
      emptyP.className = 'qh-muted-help';
      emptyP.textContent = t('qh.transfers.empty');
      listEl.appendChild(emptyP);
    } else {
      pushSessions.forEach(function (raw) {
        var s = qhNormalizePushSession(raw);
        if (!s || !s.session_id) return;
        var row = document.createElement('div');
        var isSelected = !!_qhSelectedTransferId && s.session_id === _qhSelectedTransferId;
        row.className = 'device-card qh-transfer-list-row' + (isSelected ? ' is-selected' : '');
        if (isSelected) row.setAttribute('aria-current', 'true');
        row.dataset.transferSessionId = s.session_id;
        row.dataset.transferState = s.upper;

        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name';
        title.textContent = s.filename + ' ';
        var badge = document.createElement('span');
        badge.className = 'badge ' + (s.is_published ? 'stable' : s.can_retry ? 'warning' : s.is_error ? 'error' : 'disabled');
        badge.textContent = s.state;
        title.appendChild(badge);
        info.appendChild(title);

        var meta = document.createElement('div');
        meta.className = 'device-card__meta panel-mono';
        var mParts = [];
        if (s.owner_principal_id) mParts.push(s.owner_principal_id);
        if (s.destination_root_id) mParts.push('root=' + s.destination_root_id);
        if (s.received_bytes !== null && s.declared_size_bytes !== null) {
          mParts.push(String(s.received_bytes) + '/' + String(s.declared_size_bytes) + ' B');
        } else if (s.declared_size_bytes !== null) {
          mParts.push(String(s.declared_size_bytes) + ' B');
        }
        if (s.error_code) mParts.push('err=' + s.error_code);
        meta.textContent = mParts.join(' · ');
        info.appendChild(meta);
        info.appendChild(qhTransferProgressEl(s));

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var selectBtn = document.createElement('button');
        selectBtn.type = 'button';
        selectBtn.className = 'btn btn-sm btn-ghost';
        selectBtn.dataset.qhTransferSelect = s.session_id;
        selectBtn.textContent = t('qh.transfers.inspect');
        selectBtn.addEventListener('click', function () {
          inspectAirCatPushSession(s.session_id);
        });
        actions.appendChild(selectBtn);

        row.appendChild(info);
        row.appendChild(actions);
        listEl.appendChild(row);
      });
    }

    if (syncEl) {
      syncEl.textContent = '';
      if (syncUploads.length) {
        var syncHead = document.createElement('div');
        syncHead.className = 'device-card__meta qh-mt-2';
        syncHead.textContent = t('qh.transfers.sync_uploads') + ' (' + String(syncUploads.length) + ')';
        syncEl.appendChild(syncHead);
        syncUploads.forEach(function (u) {
          var sRow = document.createElement('div');
          sRow.className = 'device-card qh-sync-upload-row';
          var sInfo = document.createElement('div');
          sInfo.className = 'device-card__info';
          var sName = document.createElement('div');
          sName.className = 'device-card__name';
          sName.textContent = String(u.filename || u.file_id || 'sync') + ' ';
          var sBadge = document.createElement('span');
          sBadge.className = 'badge ' + (String(u.status || '').toLowerCase() === 'completed' ? 'stable' : 'beta');
          sBadge.textContent = String(u.status || 'unknown');
          sName.appendChild(sBadge);
          var sMeta = document.createElement('div');
          sMeta.className = 'device-card__meta panel-mono';
          sMeta.textContent = 'sync=' + String(u.file_id || '') + ' · ' + String(u.file_size || 0) + ' B · chunks=' + String(u.total_chunks || 0);
          sInfo.appendChild(sName);
          sInfo.appendChild(sMeta);
          sRow.appendChild(sInfo);
          syncEl.appendChild(sRow);
        });
      }
    }
  } catch (err) {
    if (authGen !== AuthSession.generation) return;
    listEl.textContent = qhCompatDetail(err);
  }
}
window.loadTransferCenter = loadTransferCenter;

async function inspectAirCatPushSession(explicitId) {
  if (!canPerformProtectedAction()) return;
  var input = $('#qh-transfer-session-id');
  var out = $('#qh-transfer-session-result');
  if (!out) return;
  var sid = typeof explicitId === 'string' && explicitId.trim() ? explicitId.trim() : (input ? input.value.trim() : '');
  if (!sid) {
    out.textContent = t('qh.transfers.session_id');
    return;
  }
  _qhSelectedTransferId = sid;
  var transferListEl = $('#qh-transfer-sessions-list');
  if (transferListEl) {
    transferListEl.querySelectorAll('.qh-transfer-list-row').forEach(function (r) {
      var active = r.dataset.transferSessionId === sid;
      r.classList.toggle('is-selected', active);
      if (active) r.setAttribute('aria-current', 'true');
      else r.removeAttribute('aria-current');
    });
  }
  if (input && input.value.trim() !== sid) input.value = sid;
  out.textContent = t('common.loading');
  try {
    var [data, roots] = await Promise.all([
      MichiAPI.aircatPushStatus(sid),
      qhFetchTransferRoots(),
    ]);
    var s = qhNormalizePushSession(data);
    if (!s) throw Error('Invalid transfer session payload');
    out.textContent = '';

    var card = document.createElement('div');
    card.className = 'device-card qh-transfer-card';
    card.dataset.transferSessionId = sid;
    card.dataset.transferState = s.upper;

    var info = document.createElement('div');
    info.className = 'device-card__info';
    var head = document.createElement('div');
    head.className = 'device-card__name';
    head.textContent = s.filename + ' ';
    var badge = document.createElement('span');
    badge.className = 'badge ' + (s.is_published ? 'stable' : s.can_retry ? 'warning' : s.is_error ? 'error' : 'disabled');
    badge.textContent = s.state;
    head.appendChild(badge);
    info.appendChild(head);

    var meta = document.createElement('div');
    meta.className = 'device-card__meta panel-mono';
    var metaParts = ['session=' + sid];
    if (s.owner_principal_id) metaParts.push('owner=' + s.owner_principal_id);
    if (s.destination_root_id) metaParts.push('root=' + s.destination_root_id);
    if (s.index_state && s.index_state !== 'NONE') metaParts.push('index=' + s.index_state);
    if (s.received_bytes !== null && s.declared_size_bytes !== null) {
      metaParts.push('bytes=' + String(s.received_bytes) + '/' + String(s.declared_size_bytes));
    } else if (s.declared_size_bytes !== null) {
      metaParts.push('bytes=' + String(s.declared_size_bytes));
    }
    if (s.published_track_id) metaParts.push('track=' + s.published_track_id);
    if (s.receipt_id) metaParts.push('receipt=' + s.receipt_id);
    if (s.error_code) metaParts.push('reason=' + s.error_code);
    meta.textContent = metaParts.join(' · ');
    info.appendChild(meta);
    info.appendChild(qhTransferProgressEl(s));

    if (s.can_retry) {
      var warn = document.createElement('p');
      warn.className = 'pairing-banner pairing-banner--warn qh-mt-2';
      warn.textContent = t('qh.transfers.import_pending') + (s.error_message ? ' (' + s.error_message + ')' : '');
      info.appendChild(warn);

      var actions = document.createElement('div');
      actions.className = 'qh-wrap-actions qh-mt-2';

      // Server-authorized destination root selector (never hardcoded single assumption)
      var rootSelect = document.createElement('select');
      rootSelect.id = 'qh-transfer-retry-root';
      rootSelect.className = 'panel-select panel-select--sm';
      rootSelect.setAttribute('aria-label', t('qh.transfers.retry_root'));
      var writableCount = 0;
      (Array.isArray(roots) ? roots : []).forEach(function (r) {
        if (!r || !r.root_id) return;
        var opt = document.createElement('option');
        opt.value = String(r.root_id);
        var writable = r.writable === true;
        if (writable) writableCount += 1;
        opt.disabled = !writable;
        opt.textContent = String(r.root_id) + ' — ' + String(r.label || r.kind || 'root') + (writable ? '' : ' (' + String(r.reason || 'read-only') + ')');
        if (writable && writableCount === 1) opt.selected = true;
        rootSelect.appendChild(opt);
      });
      if (!rootSelect.options.length) {
        var fallbackOpt = document.createElement('option');
        fallbackOpt.value = '';
        fallbackOpt.disabled = true;
        fallbackOpt.selected = true;
        fallbackOpt.textContent = t('qh.transfers.no_writable_root');
        rootSelect.appendChild(fallbackOpt);
      }

      var retryBtn = document.createElement('button');
      retryBtn.type = 'button';
      retryBtn.id = 'qh-transfer-retry-btn';
      retryBtn.className = 'btn btn-sm btn-ghost';
      retryBtn.textContent = t('qh.transfers.retry_import');
      retryBtn.disabled = writableCount === 0;
      retryBtn.addEventListener('click', async function () {
        if (!canPerformProtectedAction()) return;
        var chosenRoot = rootSelect.value;
        if (!chosenRoot) return;
        retryBtn.disabled = true;
        try {
          await MichiAPI.aircatPushRetry(sid, { destination_root_id: chosenRoot });
          await inspectAirCatPushSession(sid);
          await loadTransferCenter();
          showToast(t('qh.transfers.published'), false, 'qh.transfers.published');
        } catch (err) {
          showToast(qhCompatDetail(err), true);
        } finally {
          retryBtn.disabled = false;
        }
      });

      actions.appendChild(rootSelect);
      actions.appendChild(retryBtn);

      if (s.can_cancel) {
        var cancelBtn = document.createElement('button');
        cancelBtn.type = 'button';
        cancelBtn.id = 'qh-transfer-cancel-btn';
        cancelBtn.className = 'btn btn-sm btn-danger';
        cancelBtn.textContent = t('qh.transfers.cancel_session');
        cancelBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.aircatPushCancel(sid);
            await inspectAirCatPushSession(sid);
            await loadTransferCenter();
          } catch (err) {
            showToast(qhCompatDetail(err), true);
          }
        });
        actions.appendChild(cancelBtn);
      }
      info.appendChild(actions);
    } else if (s.can_cancel) {
      var cancelOnlyWrap = document.createElement('div');
      cancelOnlyWrap.className = 'qh-wrap-actions qh-mt-2';
      var cancelOnlyBtn = document.createElement('button');
      cancelOnlyBtn.type = 'button';
      cancelOnlyBtn.id = 'qh-transfer-cancel-btn';
      cancelOnlyBtn.className = 'btn btn-sm btn-danger';
      cancelOnlyBtn.textContent = t('qh.transfers.cancel_session');
      cancelOnlyBtn.addEventListener('click', async function () {
        if (!canPerformProtectedAction()) return;
        try {
          await MichiAPI.aircatPushCancel(sid);
          await inspectAirCatPushSession(sid);
          await loadTransferCenter();
        } catch (err) {
          showToast(qhCompatDetail(err), true);
        }
      });
      cancelOnlyWrap.appendChild(cancelOnlyBtn);
      info.appendChild(cancelOnlyWrap);
    } else if (s.is_published) {
      var ok = document.createElement('p');
      ok.className = 'qh-muted-help qh-mt-2';
      ok.textContent = t('qh.transfers.published');
      info.appendChild(ok);
    } else if (s.is_error) {
      var errNote = document.createElement('p');
      errNote.className = 'pairing-banner pairing-banner--warn qh-mt-2';
      errNote.textContent = s.state + (s.error_code ? ' (' + s.error_code + ')' : '') + (s.error_message ? ': ' + s.error_message : '');
      info.appendChild(errNote);
    }

    card.appendChild(info);
    out.appendChild(card);
  } catch (err) {
    out.textContent = qhCompatDetail(err);
  }
}

// ── SERVER_CODE Numeric PIN Sessions (HTTPS Admin Only — R1.7.3 S2) ──
var _pairingSessionsReqSeq = 0;
var _pinExpiryTimer = null;
var _pinExpiryBySession = new Map();
var _pinExpiryAuthGen = -1;

function qhClearPinExpiryTracking() {
  if (_pinExpiryTimer) { clearTimeout(_pinExpiryTimer); _pinExpiryTimer = null; }
  _pinExpiryBySession.clear();
  _pinExpiryAuthGen = -1;
}

function qhPurgeCardPinDom(card) {
  if (!card || typeof card.querySelector !== 'function') return;
  var right = card.querySelector('.qh-pin-actions');
  if (!right) return;
  var stalePin = right.querySelector('.pin-code-display');
  if (stalePin) stalePin.remove();
  var staleCd = right.querySelector('.qh-pin-countdown');
  if (staleCd) staleCd.remove();
  var staleCancel = right.querySelector('[data-pin-cancel-session]');
  if (staleCancel) staleCancel.remove();
  var clearedSpan = right.querySelector('.qh-pin-cleared');
  if (!clearedSpan) {
    clearedSpan = document.createElement('span');
    clearedSpan.className = 'qh-pin-cleared';
    right.appendChild(clearedSpan);
  }
  qhLocaleText(clearedSpan, 'qh.compat.pin_unavailable');
}

function qhFormatPinCountdown(remSec) {
  var s = Math.max(0, Math.ceil(remSec));
  var m = Math.floor(s / 60);
  var r = s % 60;
  return String(m) + ':' + (r < 10 ? '0' : '') + String(r);
}

function qhUpdatePinCountdowns(nowMs) {
  var listEl = $('#pin-sessions-list');
  if (!listEl || typeof listEl.querySelectorAll !== 'function') return;
  Array.from(listEl.querySelectorAll('.pin-session-card[data-pin-session-id]')).forEach(function (c) {
    var sid = c.getAttribute('data-pin-session-id');
    var expMs = sid ? _pinExpiryBySession.get(sid) : undefined;
    var cd = c.querySelector('.qh-pin-countdown');
    if (!cd || !Number.isFinite(expMs)) return;
    var remSec = Math.max(0, (expMs - nowMs) / 1000);
    cd.textContent = qhFormatPinCountdown(remSec);
    cd.className = 'badge ' + (remSec <= 30 ? 'warning' : 'beta') + ' qh-pin-countdown';
  });
}

function qhSchedulePinExpirySweep(authEpoch, authGen) {
  if (_pinExpiryTimer) { clearTimeout(_pinExpiryTimer); _pinExpiryTimer = null; }
  if (!_pinExpiryBySession.size || typeof qhLinkLater !== 'function') return;
  var now = Date.now();
  qhUpdatePinCountdowns(now);
  var soonestMs = Infinity;
  _pinExpiryBySession.forEach(function (expMs) {
    if (expMs < soonestMs) soonestMs = expMs;
  });
  if (!Number.isFinite(soonestMs)) return;
  _pinExpiryAuthGen = authGen;
  var delayMs = Math.max(250, Math.min(soonestMs - now + 150, 1000));
  _pinExpiryTimer = qhLinkLater(function () {
    _pinExpiryTimer = null;
    if (authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) {
      qhClearPinExpiryTracking();
      return;
    }
    var curNow = Date.now();
    var expiredAny = false;
    var curList = $('#pin-sessions-list');
    Array.from(_pinExpiryBySession.entries()).forEach(function (entry) {
      var sid = entry[0], expMs = entry[1];
      if (expMs <= curNow + 50) {
        _pinExpiryBySession.delete(sid);
        expiredAny = true;
        if (curList && typeof curList.querySelectorAll === 'function') {
          Array.from(curList.querySelectorAll('.pin-session-card[data-pin-session-id]')).forEach(function (c) {
            if (c.getAttribute('data-pin-session-id') === sid) qhPurgeCardPinDom(c);
          });
        }
      }
    });
    qhUpdatePinCountdowns(curNow);
    qhSchedulePinExpirySweep(authEpoch, authGen);
    if (expiredAny && qhHomeAdmin() && canPerformProtectedAction() && _pinExpiryBySession.size === 0) {
      loadPairingSessions();
    }
  }, delayMs);
}

async function loadPairingSessions() {
  var reqSeq = ++_pairingSessionsReqSeq;
  var authEpoch = _authEpoch;
  var authGen = typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0;
  var listEl = $('#pin-sessions-list');
  if (!qhHomeAdmin() || !canPerformProtectedAction()) {
    qhClearPinExpiryTracking();
    if (listEl) qhLocaleText(listEl,'qh.compat.admin_help');
    return;
  }
  if (listEl && !listEl.querySelector('.pin-session-card')) {
    qhLocaleText(listEl,'common.loading');
  }

  try {
    var data = await MichiAPI.pairingSessions();
    if (reqSeq !== _pairingSessionsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    var sessions = qhDeviceRows(data,'sessions');
    var seenPinValidation = new Set();
    for (var pi = 0; pi < sessions.length; pi++) {
      var vsid = typeof sessions[pi].session_id === 'string' ? sessions[pi].session_id.trim() : '';
      if (!vsid || seenPinValidation.has(vsid)) throw Error('Invalid or duplicate PIN session_id');
      seenPinValidation.add(vsid);
    }
    if (!listEl) {
      if (typeof _qhLinkPendingCounts !== 'undefined' && typeof qhUpdateLinkPendingSummary === 'function') {
        _qhLinkPendingCounts.pin = sessions.filter(function (s) { return s && s.status === 'pending'; }).length;
        qhUpdateLinkPendingSummary();
      }
      return;
    }

    var hasDom = typeof listEl.querySelectorAll === 'function' && typeof listEl.insertBefore === 'function' && typeof document !== 'undefined';
    var hadFocus = hasDom && typeof document.activeElement !== 'undefined' && typeof listEl.contains === 'function' && listEl.contains(document.activeElement);
    var canReconcile = hasDom;
    var activeFocus = hadFocus ? document.activeElement : null;
    if (hadFocus && sessions.length === 0 && typeof qhSelectLinkMethod === 'function') {
      qhSelectLinkMethod('pin');
    }
    if (typeof _qhLinkPendingCounts !== 'undefined' && typeof qhUpdateLinkPendingSummary === 'function') {
      _qhLinkPendingCounts.pin = sessions.filter(function (s) { return s && s.status === 'pending'; }).length;
      qhUpdateLinkPendingSummary();
    }

    if (sessions.length === 0) {
      qhClearPinExpiryTracking();
      qhLocaleValue(listEl,'');
      var empty = document.createElement('p');
      empty.className='qh-compat-empty';
      qhLocaleText(empty,'qh.compat.pin_empty');
      listEl.appendChild(empty);
      if (hadFocus) {
        var refBtn = $('#btn-pin-sessions-refresh');
        if (refBtn && refBtn.isConnected && !refBtn.disabled) refBtn.focus();
      }
      return;
    }

    var existingById = new Map();
    if (canReconcile) {
      Array.from(listEl.querySelectorAll('.pin-session-card[data-pin-session-id]')).forEach(function (el) {
        var sid = el.getAttribute('data-pin-session-id');
        if (sid && !existingById.has(sid)) existingById.set(sid, el);
      });
      Array.from(listEl.children).forEach(function (child) {
        if (!child.classList || !child.classList.contains('pin-session-card') || !child.getAttribute('data-pin-session-id')) {
          child.remove();
        }
      });
    } else {
      qhLocaleValue(listEl,'');
    }

    var seenIds = new Set();
    var cursor = canReconcile ? listEl.firstChild : null;
    var nextExpiryMap = new Map();
    var renderNow = Date.now();

    sessions.forEach(function (sess) {
      var sid = String(sess.session_id || '');
      var status = String(sess.status || 'unknown');
      var statusKey = qhEnumKey(status,{pending:'qh.job.pending',confirmed:'qh.compat.pin_confirmed',cancelled:'qh.job.cancelled',expired:'qh.compat.pin_expired',exhausted:'qh.diag.failed',failed:'qh.diag.failed'});
      var rem = typeof sess.expires_in_seconds === 'number' ? sess.expires_in_seconds : 0;
      var parsedExp = typeof sess.expires_at === 'string' ? Date.parse(sess.expires_at) : NaN;
      var expMs = renderNow + rem * 1000;
      if (Number.isFinite(parsedExp) && parsedExp > renderNow && parsedExp < expMs) expMs = parsedExp;
      var hasValidPin = status === 'pending' && /^[0-9]{6}$/.test(String(sess.pin)) && Number.isFinite(rem) && rem > 0;
      if (hasValidPin && sid) nextExpiryMap.set(sid, expMs);

      var card = (canReconcile && sid && !seenIds.has(sid)) ? existingById.get(sid) : null;
      if (sid) seenIds.add(sid);

      if (card) {
        var nameEl = card.querySelector('[data-qh-pin-name]');
        if (nameEl) { if (sess.device_name) qhLocaleValue(nameEl, String(sess.device_name)); else qhLocaleText(nameEl, 'qh.compat.device_generic'); }
        var stBadge = card.querySelector('[data-qh-pin-status]');
        if (stBadge) {
          stBadge.className = 'badge ' + (status === 'pending' ? 'beta' : (status === 'confirmed' ? 'stable' : 'disabled'));
          qhLocaleBind(stBadge, 'textContent', () => t(statusKey) + (statusKey === 'qh.service.unknown' && status !== 'unknown' ? ' (' + status + ')' : ''));
        }
        var meta1 = card.querySelector('.qh-pin-id');
        if (meta1) qhLocaleBind(meta1, 'textContent', () => t('qh.compat.pin_session') + ': ' + (sess.session_id || '--') + ' · Michi ID: ' + (sess.client_michi_id || '--'));
        var meta2 = card.querySelector('.qh-pin-meta');
        if (meta2) qhLocaleBind(meta2, 'textContent', () => t('qh.compat.pin_device_type', { type: sess.device_type || t('qh.service.unknown') }) + ' · IP: ' + (sess.source_ip || '--') + ' · ' + (status === 'pending' ? (t('qh.link.qr.remaining', { seconds: Math.max(0, rem) }) + ' · ' + t('qh.compat.pin_attempts', { attempts: sess.attempts_remaining ?? 0 })) : (t('qh.ui.status') + ': ' + t(statusKey) + (statusKey === 'qh.service.unknown' && status !== 'unknown' ? ' (' + status + ')' : ''))));
        var right = card.querySelector('.qh-pin-actions');
        if (right) {
          if (hasValidPin) {
            var existingPin = right.querySelector('.pin-code-display');
            var existingCancel = right.querySelector('[data-pin-cancel-session]');
            var existingCleared = right.querySelector('.qh-pin-cleared');
            if (existingCleared) existingCleared.remove();
            if (!existingPin) {
              existingPin = document.createElement('div');
              existingPin.className = 'pin-code-display';
              qhLocaleTextAttribute(existingPin, 'aria-label', 'qh.compat.pin_label');
              right.insertBefore(existingPin, existingCancel || null);
            }
            if (existingPin.textContent !== String(sess.pin)) existingPin.textContent = String(sess.pin);
            var existingCd = right.querySelector('.qh-pin-countdown');
            if (!existingCd) {
              existingCd = document.createElement('span');
              existingCd.className = 'badge beta qh-pin-countdown';
              existingCd.setAttribute('role', 'timer');
              existingCd.setAttribute('aria-live', 'off');
              right.insertBefore(existingCd, existingCancel || null);
            }
            existingCd.textContent = qhFormatPinCountdown(Math.max(0, (expMs - renderNow) / 1000));
            if (!existingCancel) {
              existingCancel = document.createElement('button');
              existingCancel.type = 'button';
              existingCancel.className = 'btn btn-sm btn-ghost';
              qhLocaleText(existingCancel, 'common.cancel');
              existingCancel.setAttribute('data-pin-cancel-session', sid);
              existingCancel.addEventListener('click', function () { cancelPairingSession(sid); });
              right.appendChild(existingCancel);
            }
          } else {
            var stalePin = right.querySelector('.pin-code-display');
            if (stalePin) stalePin.remove();
            var staleCd = right.querySelector('.qh-pin-countdown');
            if (staleCd) staleCd.remove();
            var staleCancel = right.querySelector('[data-pin-cancel-session]');
            if (staleCancel) staleCancel.remove();
            var clearedSpan = right.querySelector('.qh-pin-cleared');
            if (!clearedSpan) {
              clearedSpan = document.createElement('span');
              clearedSpan.className = 'qh-pin-cleared';
              right.appendChild(clearedSpan);
            }
            qhLocaleText(clearedSpan, 'qh.compat.pin_unavailable');
          }
        }
        if (card !== cursor) listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
        return;
      }

      card = document.createElement('div');
      card.className = 'pin-session-card';
      if (sid) card.setAttribute('data-pin-session-id', sid);

      var info = document.createElement('div');
      info.className='qh-pin-info';

      var title = document.createElement('div');
      title.className='qh-pin-title';
      var nameNode = document.createElement('span');
      nameNode.setAttribute('data-qh-pin-name', 'true');
      if(sess.device_name)nameNode.textContent=String(sess.device_name);else qhLocaleText(nameNode,'qh.compat.device_generic');title.appendChild(nameNode);title.appendChild(document.createTextNode(' '));

      var stBadgeNode = document.createElement('span');
      stBadgeNode.setAttribute('data-qh-pin-status', 'true');
      stBadgeNode.className = 'badge ' + (status === 'pending' ? 'beta' : (status === 'confirmed' ? 'stable' : 'disabled'));
      qhLocaleBind(stBadgeNode,'textContent',()=>t(statusKey)+(statusKey==='qh.service.unknown'&&status!=='unknown'?' ('+status+')':''));
      title.appendChild(stBadgeNode);

      var meta1Node = document.createElement('div');
      meta1Node.className='panel-mono qh-pin-id';
      qhLocaleBind(meta1Node,'textContent',()=>t('qh.compat.pin_session')+': '+(sess.session_id||'--')+' · Michi ID: '+(sess.client_michi_id||'--'));

      var meta2Node = document.createElement('div');
      meta2Node.className='qh-pin-meta';
      qhLocaleBind(meta2Node,'textContent',()=>t('qh.compat.pin_device_type',{type:sess.device_type||t('qh.service.unknown')})+' · IP: '+(sess.source_ip||'--')+' · '+(status==='pending'?(t('qh.link.qr.remaining',{seconds:Math.max(0,rem)})+' · '+t('qh.compat.pin_attempts',{attempts:sess.attempts_remaining??0})):(t('qh.ui.status')+': '+t(statusKey)+(statusKey==='qh.service.unknown'&&status!=='unknown'?' ('+status+')':''))));

      info.appendChild(title);
      info.appendChild(meta1Node);
      info.appendChild(meta2Node);
      card.appendChild(info);

      var rightNode = document.createElement('div');
      rightNode.className='qh-pin-actions';

      if (hasValidPin) {
        var pinBox = document.createElement('div');
        pinBox.className = 'pin-code-display';
        qhLocaleTextAttribute(pinBox,'aria-label','qh.compat.pin_label');
        pinBox.textContent = String(sess.pin);
        rightNode.appendChild(pinBox);

        var cdBadge = document.createElement('span');
        cdBadge.className = 'badge beta qh-pin-countdown';
        cdBadge.setAttribute('role', 'timer');
        cdBadge.setAttribute('aria-live', 'off');
        cdBadge.textContent = qhFormatPinCountdown(Math.max(0, (expMs - renderNow) / 1000));
        rightNode.appendChild(cdBadge);

        var cancelBtn = document.createElement('button');
        cancelBtn.type = 'button';
        cancelBtn.className = 'btn btn-sm btn-ghost';
        qhLocaleText(cancelBtn,'common.cancel');
        cancelBtn.setAttribute('data-pin-cancel-session', sid);
        cancelBtn.addEventListener('click', function () {
          cancelPairingSession(sid);
        });
        rightNode.appendChild(cancelBtn);
      } else {
        var cleared = document.createElement('span');
        cleared.className='qh-pin-cleared';
        qhLocaleText(cleared,'qh.compat.pin_unavailable');
        rightNode.appendChild(cleared);
      }

      card.appendChild(rightNode);
      if (canReconcile) {
        listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
      } else {
        listEl.appendChild(card);
      }
    });

    if (canReconcile) {
      existingById.forEach(function (el, id) {
        if (!seenIds.has(id) && el.parentNode === listEl) el.remove();
      });
      if (hadFocus && document.activeElement !== activeFocus) {
        if (activeFocus && activeFocus.isConnected && !activeFocus.disabled) activeFocus.focus();
        else {
          var fallbackPinBtn = $('#btn-pin-sessions-refresh');
          if (fallbackPinBtn && fallbackPinBtn.isConnected && !fallbackPinBtn.disabled) fallbackPinBtn.focus();
        }
      }
    }

    _pinExpiryBySession = nextExpiryMap;
    qhSchedulePinExpirySweep(authEpoch, authGen);
  } catch (err) {
    if (reqSeq !== _pairingSessionsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    qhClearPinExpiryTracking();
    if (!listEl) return;
    qhLocaleValue(listEl,'');
    var banner = document.createElement('div');
    banner.className = 'pairing-banner pairing-banner--warn';
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      qhLocaleText(banner,'qh.compat.admin_help');
    } else if (err.code === 'TLS_NOT_CONFIGURED' || err.status === 503) {
      qhLocaleText(banner,'qh.compat.home_tls_setup');
    } else {
      banner.className = 'pairing-banner pairing-banner--error';
      qhLocaleText(banner,'qh.compat.pin_load_failed',{detail:String(err.message||err)});
    }
    listEl.appendChild(banner);
  }
}
window.loadPairingSessions = loadPairingSessions;

async function cancelPairingSession(sessionId) {
  const op=qhHomeMutationStart('pin',sessionId);if(!op)return;const current=op.current;++_pairingSessionsReqSeq;
  try {
    const receipt=await MichiAPI.cancelPairingSession(sessionId);if(!current())return;if(receipt?.status!=='cancelled'||receipt.session_id!==sessionId)throw Object.assign(Error('Unconfirmed operation'),{qhLocaleError:'qh.room.unconfirmed'});
    showToast(null,false,'qh.compat.pin_cancelled');
    await loadPairingSessions();
  } catch (err) {
    if(!current())return;
    if(err?.qhLocaleError==='qh.room.unconfirmed')showToast(null,true,'qh.room.unconfirmed');else showToast(null,true,'qh.compat.pin_cancel_failed',{detail:String(err.message||err)});
    if(current())await loadPairingSessions();
  }finally{op.release();}
}
window.cancelPairingSession = cancelPairingSession;

let qhCompatDiscoveryRead=0;
// A missing observation is not evidence of a disabled or idle publisher.
function qhCompatDiscoveryState(active,enabled,activeKey){
  if(active===true&&enabled!==false)return qhLocaleKey(activeKey);
  if(active===false&&enabled===true)return qhLocaleKey('qh.compat.discovery.enabled_idle');
  if(active===false&&enabled===false)return qhLocaleKey('qh.compat.discovery.disabled');
  return qhLocaleKey('qh.service.unknown');
}
function qhRenderCompatDiscovery(out,d){
  if(!out)return;
  if(!d||typeof d!=='object'||Array.isArray(d)||d.error)throw Error('Invalid discovery observation');
  const w=d.whisker||{},m=d.mdns||{};
  const key=name=>qhLocaleKey('qh.compat.discovery.'+name);
  const unknown=qhLocaleKey('qh.service.unknown');
  const string=v=>typeof v==='string'&&v.trim()?v:unknown;
  const port=v=>Number.isInteger(v)&&v>=1&&v<=65535?String(v):unknown;
  const count=v=>Number.isSafeInteger(v)&&v>=0?String(v):unknown;
  const addrs=Array.isArray(d.advertised_addresses)&&d.advertised_addresses.every(v=>typeof v==='string'&&v.trim())
    ? (d.advertised_addresses.length?d.advertised_addresses.join(', '):key('no_addresses')):unknown;
  const group=typeof w.multicast_group==='string'&&w.multicast_group.trim()?w.multicast_group:null;
  const multicast=group&&typeof port(w.multicast_port)==='string'?group+':'+w.multicast_port:unknown;
  const rows=[
    [key('readiness'),d.ready===true?key('ready'):d.ready===false?key('starting'):unknown],
    [key('http_port'),port(d.http_port)],
    ['TLS',d.tls_ready===true?qhLocaleKey('qh.compat.tls_ready'):d.tls_ready===false?qhLocaleKey('qh.link.tls.missing'):unknown],
    [key('tls_port'),port(d.tls_port)],
    ['Whisker UDP',qhCompatDiscoveryState(w.announcing,w.enabled,'qh.compat.discovery.announcing')],
    [key('multicast'),multicast],[key('announces_sent'),count(w.announces_sent)],
    ['mDNS',qhCompatDiscoveryState(m.publishing,m.enabled,'qh.compat.discovery.publishing')],
    [key('service_type'),string(m.service_type)],[key('hostname'),string(m.hostname)],
    [key('lan_ips'),addrs]
  ];
  if(typeof w.last_error==='string'&&w.last_error.trim())rows.push([key('whisker_error'),w.last_error]);
  if(typeof m.last_error==='string'&&m.last_error.trim())rows.push([key('mdns_error'),m.last_error]);
  if(Array.isArray(d.warnings))for(const msg of d.warnings)if(typeof msg==='string'&&msg.trim())rows.push([key('warning'),msg]);
  // Text nodes only: backend values, addresses and error details are never interpreted as HTML.
  qhLocaleValue(out,'');qhLinkRows(out,rows);
}
async function loadDiscoveryDiagnostics() {
  const epoch=AuthSession.generation,read=++qhCompatDiscoveryRead,current=()=>epoch===AuthSession.generation&&read===qhCompatDiscoveryRead;
  const out=$('#discovery-status-panel');qhLocaleText(out,'common.loading');
  if(out&&typeof out.closest==='function')out.closest('details')?.setAttribute('open','');
  try {
    const d=await MichiAPI.request('/api/v1/discovery/status',{cache:'no-store'});if(!current())return;
    qhRenderCompatDiscovery(out,d);
  }catch(_){if(current())qhLocaleText(out,'qh.compat.discovery.read_failed');}
}

async function testMichiLink(){
  if(!canPerformProtectedAction())return;
  const btn=$('#page-michilink button[data-qh-click="test-michi-link"]');if(btn?.disabled)return;
  const epoch=qhLibraryEpoch,read=qhBumpLinkTestRead(),current=()=>qhLinkCurrent(epoch)&&read===qhLinkTestRead;
  const results=$('#michilink-self-test-results'),summary=$('#qh-link-test-summary');if(btn)btn.disabled=true;
  qhLinkMessage(summary,'common.loading');if(results)results.replaceChildren();
  try{
    const [info,caps,test]=await Promise.allSettled([MichiAPI.serverInfo(),MichiAPI.capabilities(),MichiAPI.linkSelfTest()]);if(!current())return;
    const self=test.status==='fulfilled'?test.value:null;
    const checks=Array.isArray(self?.checks)?self.checks:[];
    const passed=info.status==='fulfilled'&&!!info.value&&!info.value.error&&caps.status==='fulfilled'&&!!caps.value&&!caps.value.error&&self?.status==='passed'&&checks.length>0&&checks.every(c=>c?.status==='passed');
    qhLinkMessage(summary,passed?'qh.link.test.passed':'qh.link.test.incomplete');
    const labels={server_identity:'qh.legacy.server_identity',pairing_registry:'qh.diag.pair_registry',receiver_manager:'qh.diag.receiver_manager',playback_engine:'qh.diag.playback_engine',token_store:'qh.diag.token_store',database:'qh.ui.database'};
    const states={passed:'qh.diag.passed',warning:'qh.diag.warning',failed:'qh.diag.failed'};
    qhLinkRows(results,checks.map(c=>[Object.hasOwn(labels,c?.name)?qhLocaleKey(labels[c.name]):String(c?.name||'—'),()=>t(qhEnumKey(c?.status,states))+(typeof c?.info==='string'&&c.info?' · '+c.info:'')]));
    if(results)results.closest('details')?.toggleAttribute('open',!passed);
  }catch(_){if(current())qhLinkMessage(summary,'common.error');}
  finally{if(current()&&btn)btn.disabled=false;}
}
// A chain verified by this server is not a verification of Android's live trust store.
function qhAircatSummaryKey(st){
  if(st.tls_configured===false)return st.tls_listener_ready===true?'qh.service.unknown':'qh.link.tls.missing';
  if(st.tls_configured!==true)return 'qh.service.unknown';
  if(st.tls_listener_ready===true)return 'qh.compat.tls_ready';
  if(st.tls_listener_ready===false)return 'qh.compat.aircat.listener_not_ready';
  return 'qh.link.tls.configured';
}
function qhAircatEvidenceKey(value,keys){return typeof value==='string'&&Object.hasOwn(keys,value)?keys[value]:'qh.service.unknown';}
let qhAircatRead=0;
async function loadAirCatStatus(){
  if(!canPerformProtectedAction())return;
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,read=++qhAircatRead,current=()=>qhLinkCurrent(epoch)&&generation===AuthSession.generation&&read===qhAircatRead&&canPerformProtectedAction();
  const out=$('#aircat-status-panel'),summary=$('#qh-aircat-summary');qhLinkMessage(summary,'common.loading');qhLocaleValue(out,'');
  try{
    const st=await MichiAPI.aircatStatus();if(!current())return;
    if(!st||typeof st!=='object'||Array.isArray(st)||st.error||typeof st.tls_configured!=='boolean')throw Error('Unconfirmed TLS configuration');
    qhLinkMessage(summary,qhAircatSummaryKey(st));
    const unknown=qhLocaleKey('qh.service.unknown'),configured=st.tls_configured===true;
    const profiles={self_signed_verified:'qh.compat.aircat.cert_self_signed',self_issued_unverified:'qh.compat.aircat.cert_self_issued',ca_issued_chain_present:'qh.compat.aircat.cert_ca_chain',incomplete_chain:'qh.compat.aircat.cert_incomplete'};
    const trusts={not_verified:'qh.trust.unknown',verified_with_explicit_trust_roots:'qh.compat.aircat.trust_explicit',verification_failed:'qh.compat.aircat.trust_failed'};
    const text=v=>typeof v==='string'&&v.trim()?v:unknown;
    const profile=configured?qhLocaleKey(qhAircatEvidenceKey(st.certificate_profile,profiles)):unknown;
    const trust=configured?qhLocaleKey(qhAircatEvidenceKey(st.android_trust_verification_status,trusts)):unknown;
    let endpoint=unknown;if(configured&&typeof st.pinned_base_url==='string'){try{const url=new URL(st.pinned_base_url);if(url.protocol==='https:'&&url.host&&!url.username&&!url.password)endpoint=qhDeviceEndpoint(st.pinned_base_url);}catch(_){}}
    const chain=configured&&st.chain_cryptographically_verified===true?qhLocaleKey('qh.diag.passed'):unknown;
    const stats=st.stats||{},count=k=>Number.isSafeInteger(stats[k])&&stats[k]>=0?String(stats[k]):unknown;
    qhLinkRows(out,[[qhLocaleKey('qh.diag.protocol'),text(st.protocol)],[qhLocaleKey('qh.compat.certificate'),profile],[qhLocaleKey('qh.compat.aircat.chain'),chain],[qhLocaleKey('qh.compat.android_trust'),trust],[qhLocaleKey('qh.diag.pinned_url'),endpoint],['SPKI',configured?text(st.tls_spki_sha256):unknown],[qhLocaleKey('qh.diag.snapshots'),count('active_snapshots')],[qhLocaleKey('qh.diag.digests'),count('cached_digests')],[qhLocaleKey('qh.diag.cache_hits'),count('digest_cache_hits')],[qhLocaleKey('qh.diag.downloads'),count('downloads_started')],[qhLocaleKey('qh.diag.bytes'),count('bytes_served')],[qhLocaleKey('qh.diag.revocation_aborts'),count('midstream_revocations')]]);
  }catch(_){if(current()){qhLocaleValue(out,'');qhLinkMessage(summary,'common.error');}}
}
window.loadAirCatStatus=loadAirCatStatus;
// A view owns its confirmed rows. A new read temporarily disables actions;
// a failed or invalid read clears the projection rather than claiming current state.
const qhLinkDeviceViews=new WeakMap();
function qhLinkDeviceFocus(container){
  const refresh=$('#page-michilink button[data-qh-click="load-ecosystem-devices"]');
  if(refresh?.isConnected)refresh.focus();else{container.tabIndex=-1;container.focus();}
}
function qhLinkDeviceActionCurrent(container,view,entry){
  return qhLinkDeviceViews.get(container)===view&&view.ready&&view.read===qhLinkDevicesRead&&qhLinkCurrent(view.epoch)&&view.generation===AuthSession.generation&&container.isConnected&&entry.row.parentNode===container&&view.rows.get(entry.id)===entry&&entry.revoked===false&&entry.button?.isConnected&&!qhLinkRevocations.has(entry.id);
}
function qhLinkDeviceBusy(container,view,busy){
  view.ready=!busy;container.setAttribute('aria-busy',String(busy));
  if(busy){if(!view.loading){view.loading=qhLocaleNode('p','meta','common.loading');container.prepend(view.loading);}}
  else if(view.loading){view.loading.remove();view.loading=null;}
  for(const entry of view.rows.values())if(entry.button){if(busy)entry.button.setAttribute('aria-disabled','true');else entry.button.removeAttribute('aria-disabled');}
}
function qhLinkDeviceRow(id){
  const row=document.createElement('div');row.className='chain-item qh-link-device';
  const info=document.createElement('div');info.className='info';
  const title=document.createElement('strong'),state=document.createElement('div');state.className='meta';info.append(title,state);row.append(info);
  return {id,row,title,state,button:null,name:'',revoked:null,key:null,revision:0};
}
function qhLinkDeviceUpdate(container,view,entry,d){
  const name=typeof d.alias==='string'?d.alias:'',revoked=d.revoked===true?true:d.revoked===false?false:null;
  if(entry.name!==name||entry.revoked!==revoked)++entry.revision;
  entry.name=name;entry.revoked=revoked;
  const label=entry.name||'—';if(entry.title.textContent!==label)entry.title.textContent=label;
  const key=d.revoked===true?'qh.link.device.revoked':d.revoked!==false?'qh.link.device.unknown':d.online===true?'qh.link.device.recent':'qh.link.device.not_recent';
  if(entry.key!==key||entry.state.textContent!==t(key)){entry.key=key;qhLocaleText(entry.state,key);}
  if(d.revoked===false){
    if(!entry.button){const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.dataset.qhAction='michilink.device_revoke';btn.dataset.i18n='qh.link.revoke';btn.textContent=t('qh.link.revoke');entry.button=btn;btn.addEventListener('click',()=>{if(entry.button===btn&&qhLinkDeviceActionCurrent(container,view,entry))revokeDevice(entry.id,entry.name);});entry.row.append(btn);}
    else if(entry.button.textContent!==t('qh.link.revoke'))entry.button.textContent=t('qh.link.revoke');
  }else if(entry.button){entry.button.remove();entry.button=null;}
}
async function loadEcosystemDevices(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,read=qhBumpLinkDevicesRead();
  const container=$('#ecosystem-devices');if(!container)return;
  let view=qhLinkDeviceViews.get(container);
  if(!view||view.epoch!==epoch||view.generation!==generation||[...view.rows.values()].some(e=>e.row.parentNode!==container)){
    view={epoch,generation,read,ready:false,rows:new Map(),loading:null};qhLinkDeviceViews.set(container,view);qhLocaleValue(container,'');
  }
  view.read=read;const current=()=>qhLinkCurrent(epoch)&&generation===AuthSession.generation&&read===qhLinkDevicesRead&&qhLinkDeviceViews.get(container)===view&&container.isConnected;
  if(!view.rows.size){container.replaceChildren();view.loading=null;}
  qhLinkDeviceBusy(container,view,true);
  try{
    const raw=await MichiAPI.linkDevices();if(!current())return;
    if(!Array.isArray(raw?.devices)||raw.devices.some(d=>!qhValidTrackId(d?.device_id))||new Set(raw.devices.map(d=>d.device_id.toLowerCase())).size!==raw.devices.length)throw Error('Unconfirmed devices');
    const focus=document.activeElement,hadFocus=container.contains(focus);
    if(!raw.devices.length){view.rows.clear();qhLinkDeviceBusy(container,view,false);renderEmpty(container,fluentIcon('devices'),t('empty.no_devices'),'','empty.no_devices');if(hadFocus)qhLinkDeviceFocus(container);return;}
    const ids=new Set(raw.devices.map(d=>d.device_id));
    for(const [id,entry] of view.rows)if(!ids.has(id)){entry.row.remove();view.rows.delete(id);}
    qhLinkDeviceBusy(container,view,false);
    let cursor=container.firstChild;
    for(const d of raw.devices){let entry=view.rows.get(d.device_id);if(!entry){entry=qhLinkDeviceRow(d.device_id);view.rows.set(d.device_id,entry);}qhLinkDeviceUpdate(container,view,entry,d);if(entry.row!==cursor)container.insertBefore(entry.row,cursor);cursor=entry.row.nextSibling;}
    if(hadFocus&&document.activeElement!==focus){if(focus.isConnected)focus.focus();else qhLinkDeviceFocus(container);}
  }catch(_){if(current()){
    const hadFocus=container.contains(document.activeElement);view.ready=false;view.rows.clear();view.loading=null;container.setAttribute('aria-busy','false');container.replaceChildren(qhLocaleNode('p','','common.error'));const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.dataset.i18n='common.retry';btn.textContent=t('common.retry');btn.addEventListener('click',()=>{if(current()&&btn.parentNode===container)loadEcosystemDevices();});container.append(btn);if(hadFocus)btn.focus();
  }}
}
async function revokeDevice(deviceId,name){
  if(!canPerformProtectedAction()||!qhValidTrackId(deviceId)||qhLinkRevocations.has(deviceId))return;
  const container=$('#ecosystem-devices'),view=container&&qhLinkDeviceViews.get(container),entry=view?.rows.get(deviceId);
  if(!entry||!qhLinkDeviceActionCurrent(container,view,entry))return;
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,revision=entry.revision,session=()=>qhLinkCurrent(epoch)&&AuthSession.generation===generation;
  showModal(()=>t('qh.link.revoke'),()=>t('qh.link.revoke.help')+' '+(name||''),()=>t('qh.link.revoke'),async()=>{
    if(!session())return;
    if(entry.revision!==revision||!qhLinkDeviceActionCurrent(container,view,entry)){showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');return;}
    qhLinkRevocations.add(deviceId);
    try{const reply=await MichiAPI.revokeLinkDevice(deviceId);if(!session())return;if(reply?.status!=='revoked')throw Error('Unconfirmed revocation');showToast(t('toast.saved'),false,'toast.saved');await loadEcosystemDevices();}
    catch(_){if(session())showToast(t('common.error'),true,'common.error');}finally{if(session())qhLinkRevocations.delete(deviceId);}
  });
}

// ── QR Pairing ───────────────────────────────────────────────────
var _qrCode = null;
var _qrExpiresAt = null;
var _qrTimer = null;
var _qrState = 'IDLE';
let qhQrGeneration=0,qhQrPolling=false;
function qhQrCurrent(g){return g===qhQrGeneration&&AuthSession.state==='authenticated';}
function qhQrState(state){
  _qrState=state;
  const msg=$('#qr-countdown'),button=$('#qh-qr-generate'),container=$('#qr-code-container'),image=$('#qr-svg'),connected=$('#qr-connected');
  if(msg){msg.textContent=t('qh.link.qr.'+state.toLowerCase());msg.dataset.state=state;}
  if(button){button.disabled=state==='GENERATING'||state==='WAITING_FOR_SCAN'||AuthSession.state!=='authenticated';}
  if(container)container.classList.remove('hidden');
  if(connected)connected.classList.toggle('hidden',state!=='CLAIMED');
  if(state!=='WAITING_FOR_SCAN'){
    if(image)image.replaceChildren();if(_qrTimer!==null)clearInterval(_qrTimer);_qrTimer=null;
    _qrCode=null;_qrExpiresAt=null;
  }
}
async function generateQR(){
  if(!canPerformProtectedAction()||['GENERATING','WAITING_FOR_SCAN'].includes(_qrState))return;
  const legacyDetails=$('#qh-legacy-compat-details');if(legacyDetails)legacyDetails.open=true;
  const g=++qhQrGeneration;qhQrPolling=false;qhQrState('GENERATING');
  try{
    const resp=await MichiAPI.qrPair(window.location.origin);if(!qhQrCurrent(g))return;
    const expires=Date.parse(resp?.expires_at);
    if(!qhValidTrackId(resp?.qr_code)||!Number.isFinite(expires)||resp.svg_url!=='/api/v1/pair/qr/'+resp.qr_code+'/svg')throw Error('Invalid QR response');
    if(expires<=Date.now()){qhQrState('EXPIRED');return;}
    _qrCode=resp.qr_code;_qrExpiresAt=new Date(expires);qhQrState('WAITING_FOR_SCAN');renderQR(resp);pollQRStatus();
  }catch(_){if(qhQrCurrent(g))qhQrState('ERROR');}
}
function renderQR(resp){
  const el=$('#qr-svg');if(!el)return;
  const g=qhQrGeneration,img=document.createElement('img');qhLocaleBind(img,'alt',()=>t('qh.link.qr.image'));img.src=resp.svg_url;img.referrerPolicy='no-referrer';
  img.addEventListener('error',()=>{if(qhQrCurrent(g)&&_qrState==='WAITING_FOR_SCAN')qhQrState('ERROR');});
  el.replaceChildren(img);updateQRCountdown();
}
function updateQRCountdown(){
  if(_qrState!=='WAITING_FOR_SCAN'||!_qrExpiresAt)return;
  const diff=Math.ceil((_qrExpiresAt-Date.now())/1000);if(diff<=0){qhQrState('EXPIRED');return;}
  const el=$('#qr-countdown');if(el){el.textContent=t('qh.link.qr.remaining',{seconds:diff});el.dataset.state='WAITING_FOR_SCAN';}
}
function pollQRStatus(){
  if(_qrTimer!==null)clearInterval(_qrTimer);
  const g=qhQrGeneration;
  _qrTimer=setInterval(async()=>{
    if(!qhQrCurrent(g)||_qrState!=='WAITING_FOR_SCAN')return;
    updateQRCountdown();if(_qrState!=='WAITING_FOR_SCAN'||qhQrPolling)return;
    const code=_qrCode;qhQrPolling=true;
    try{
      const st=await MichiAPI.qrStatus(code);
      if(!qhQrCurrent(g)||_qrState!=='WAITING_FOR_SCAN'||code!==_qrCode)return;
      if(st?.qr_code!==code)throw Error('QR mismatch');
      if(st.status==='expired'&&st.claimed===false){qhQrState('EXPIRED');return;}
      if(st.status==='claimed'&&st.claimed===true){qhQrState('CLAIMED');loadEcosystemDevices();return;}
      if(st.status!=='waiting_for_scan'||st.claimed!==false)throw Error('Unknown QR state');
    }catch(_){if(qhQrCurrent(g)&&_qrState==='WAITING_FOR_SCAN')qhQrState('ERROR');}
    finally{if(qhQrCurrent(g))qhQrPolling=false;}
  },1500);
}
function resetQR(){++qhQrGeneration;qhQrPolling=false;qhQrState('IDLE');}

function updateServerUrlDisplay() {
  const inp = $('#server-url-input');
  if (!inp) return;
  inp.value = window.location.origin;
}

async function copyServerUrl() {
  const inp=$('#server-url-input');if(!inp)return false;
  if(!inp.value)updateServerUrlDisplay();
  const generation=AuthSession.generation,value=inp.value;
  const current=()=>generation===AuthSession.generation&&inp.isConnected&&inp.value===value;
  let copied=false;
  try{if(!navigator.clipboard?.writeText)throw Error('Clipboard unavailable');await navigator.clipboard.writeText(value);copied=true;}
  catch(_){
    if(!current())return false;
    try{const focus=document.activeElement;inp.select();copied=document.execCommand('copy')===true;if(focus?.isConnected)focus.focus();}catch(_){copied=false;}
  }
  if(!current())return false;
  const key=copied?'toast.copied':'common.error';showToast(t(key),!copied,key);return copied;
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhInvalidateLinkReads(){
  _pairingSessionsReqSeq += 1;
  qhResetHomeEnrollmentsSeq();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLinkReads(){
  ++qhAircatRead;
  qhResetLinkTestCounters();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLinkPresentation(){
  for(const id of ['#ecosystem-devices','#michilink-self-test-results','#qh-link-test-summary','#aircat-status-panel','#qh-aircat-summary','#qh-transfer-summary-strip','#qh-transfer-session-result','#qh-transfer-sessions-list','#qh-transfer-sync-list']){const el=$(id);if(el)qhLocaleValue(el,'');}
  const devices=$('#ecosystem-devices');if(devices){qhLinkDeviceViews.delete(devices);devices.removeAttribute('aria-busy');}
  const linkTest=$('#page-michilink button[data-qh-click="test-michi-link"]');if(linkTest)linkTest.disabled=false;
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHomePresentation(){
  qhClearPinExpiryTracking();
  _qhLinkPendingCounts.home = 0; _qhLinkPendingCounts.pin = 0;
  if (typeof qhUpdateLinkStepper === 'function') qhUpdateLinkStepper({ activeCount: 0 });
  qhUpdateLinkPendingSummary();
  if (typeof closeHomeEnrollmentQr === 'function') {
    closeHomeEnrollmentQr();qhHomeMutations.clear();setHomePairingDiagnostic(null,'');setHomeEnrollmentFeedback(null,'');
  }
  for(const id of ['#michilink-home-roster-list','#discovery-status-panel']){const el=$(id);if(el)qhLocaleValue(el,'');}
  var pinListEl = $('#pin-sessions-list');
  if (pinListEl) {
    qhLocaleText(pinListEl,'qh.compat.admin_help');
  }
  var pendingListEl = $('#home-pending-enrollments-list');
  if (pendingListEl) {
    qhLocaleText(pendingListEl,'qh.compat.admin_help');
  }
}

// ── Playlists ────────────────────────────────────────────────────
let qhPlaylistsRead=0;
async function loadPlaylists(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhPlaylistsRead,current=()=>epoch===qhLibraryEpoch&&read===qhPlaylistsRead&&AuthSession.state==='authenticated';
  for(const id of ['#playlists-list','#smart-playlists-list'])renderEmpty($(id),fluentIcon('clock'),t('common.loading'),'','common.loading');
  const count=$('#playlist-count');if(count)count.textContent='—';
  try{const raw=await MichiAPI.playlists();if(!current())return;if(!Array.isArray(raw?.playlists)||raw.playlists.some(p=>!qhValidTrackId(p?.id)))throw Error('Unconfirmed playlists');
    renderPlaylists(raw.playlists);if(count)count.textContent=String(raw.playlists.length);renderSmartList(raw.playlists.filter(p=>typeof p.description==='string'&&p.description.startsWith('Smart playlist')));
  }catch(_){if(current())for(const id of ['#playlists-list','#smart-playlists-list']){const el=$(id);if(!el)continue;renderEmpty(el,fluentIcon('warning'),t('common.error'),'','common.error');const retry=document.createElement('button');retry.type='button';retry.className='btn btn-ghost';retry.dataset.i18n='common.retry';retry.textContent=t('common.retry');retry.addEventListener('click',loadPlaylists);el.append(retry);}}
}
function qhRenderPlaylistCards(playlists,container){
  if(!container)return;if(!playlists?.length){renderEmpty(container,fluentIcon('list'),t('empty.no_playlists'),'','empty.no_playlists');return;}
  container.replaceChildren();const epoch=qhLibraryEpoch;
  for(const p of playlists){if(!qhValidTrackId(p.id))continue;
    const card=document.createElement('div');card.className='playlist-item qh-playlist-card';
    const isSmart=typeof p.description==='string'&&p.description.startsWith('Smart playlist');
    const open=document.createElement('button');open.type='button';open.className='qh-playlist-open';open.innerHTML=fluentIcon(isSmart?'star':'list')+'<span><strong>'+esc(p.name||'—')+(isSmart?' <span class="badge beta qh-playlist-smart-badge">'+esc(t('qh.ui.playlist_smart'))+'</span>':'')+'</strong><span>'+esc(p.description||'')+'</span></span>';
    const current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated'&&card.isConnected;
    open.addEventListener('click',()=>{if(current())openPlaylistTracks(p.id,p.name);});card.append(open);
    const meta=document.createElement('span');meta.className='qh-playlist-count';meta.textContent=Number.isSafeInteger(p.track_count)&&p.track_count>=0?String(p.track_count):'—';card.append(meta);
    const exportBtn=document.createElement('button');exportBtn.type='button';exportBtn.dataset.qhAction='playlists.export';exportBtn.className='btn btn-ghost';exportBtn.textContent='M3U';exportBtn.addEventListener('click',()=>{if(current())exportPlaylistM3U(p.id);});card.append(exportBtn);
    const edit=document.createElement('button');edit.type='button';edit.className='btn btn-ghost';edit.dataset.qhPlaylistEdit=p.id;qhLocaleLabel(edit,'qh.playlist.edit',' '+(p.name||''));qhLocaleText(edit,'qh.playlist.edit');edit.addEventListener('click',()=>{if(current())qhOpenPlaylistEditor(p,edit);});card.append(edit);
    const del=document.createElement('button');del.type='button';del.dataset.qhAction='playlists.delete';del.className='btn btn-ghost';del.innerHTML=fluentIcon('delete');qhLocaleLabel(del,'common.delete',' '+(p.name||''));del.addEventListener('click',()=>{if(current())confirmDeletePlaylist(p.id,p.name);});card.append(del);container.append(card);
  }
}
function renderPlaylists(playlists){qhRenderPlaylistCards(playlists,$('#playlists-list'));}
async function openPlaylistTracks(id,name){if(!qhValidTrackId(id))return;return qhOpenLibraryView('playlist',{id,name},()=>MichiAPI.playlistTracks(id));}

function exportPlaylistM3U(id) {
  if (!canPerformProtectedAction()) return;
  window.open('/api/v1/playlists/' + id + '/export/m3u', '_blank');
}

function confirmDeletePlaylist(id, name) {
  if (!canPerformProtectedAction()) return;
  if(!qhValidTrackId(id))return;const epoch=qhLibraryEpoch;
  showModal(()=>t('common.delete'),()=>t('qh.legacy.delete_playlist',{name}),()=>t('common.delete'), async function () {
    if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;
    try {
      const raw=await MichiAPI.deletePlaylist(id);
      if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;
      if(raw?.status!=='deleted')throw Error('Unconfirmed deletion');
      showToast(t('toast.deleted'),false,'toast.deleted');
      qhRemoveLibraryPlaylist(id);
      loadPlaylists();
    } catch (_) {
      if(epoch===qhLibraryEpoch&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');
    }
  });
}

function renderSmartList(playlists){qhRenderPlaylistCards(playlists,$('#smart-playlists-list'));}

const QH_PLAYLIST_TABS=['browse','smart','backup'];
function switchPlaylistTab(tab) {
  if(!QH_PLAYLIST_TABS.includes(tab))return;
  if(tab!=='browse')qhResetPlaylistEditor();
  $$('#qh-playlist-tabs [role="tab"]').forEach(b=>{
    const selected=b.dataset.tab===tab;b.classList.toggle('active',selected);
    b.setAttribute('aria-selected',String(selected));b.tabIndex=selected?0:-1;
  });
  for(const key of QH_PLAYLIST_TABS){const pane=$('#playlist-tab-'+key);if(pane)pane.classList.toggle('hidden',key!==tab);}
  if(tab==='browse')loadPlaylists();
}
function qhPlaylistTabKey(e){
  const button=e.target.closest('#qh-playlist-tabs [role="tab"]');if(!button)return;
  const index=QH_PLAYLIST_TABS.indexOf(button.dataset.tab);if(index<0)return;
  let next;if(e.key==='ArrowRight')next=(index+1)%3;else if(e.key==='ArrowLeft')next=(index+2)%3;else if(e.key==='Home')next=0;else if(e.key==='End')next=2;else return;
  e.preventDefault();switchPlaylistTab(QH_PLAYLIST_TABS[next]);$('#qh-playlist-tab-'+QH_PLAYLIST_TABS[next])?.focus();
}
document.addEventListener('keydown',qhPlaylistTabKey);

function qhRenderSmartRule(){
  const rule=$('#smart-rule'),row=$('#smart-param-row'),label=$('#smart-param-label'),input=$('#smart-param');
  if(!rule||!row||!label||!input)return;
  const key=rule.value==='by_genre'?'qh.ui.genre':rule.value==='by_year'?'qh.ui.year':null;
  row.style.display=key?'flex':'none';
  if(key){label.dataset.i18n=key;label.textContent=t(key);qhLocaleBind(input,'placeholder',()=>t(key)+' · '+(key==='qh.ui.genre'?'Jazz':'2024'));}
  else {qhLocaleBindings.get(input)?.delete('placeholder');input.placeholder='';}
}
document.addEventListener('DOMContentLoaded',()=>{$('#smart-rule')?.addEventListener('change',qhRenderSmartRule);qhRenderSmartRule();});

// The WebUI editor never treats an accepted write as proof of persisted metadata.
let qhPlaylistEditor=null,qhPlaylistWrite=null;
function qhPlaylistMetadata(p){return qhValidTrackId(p?.id)&&typeof p.name==='string'&&(p.description==null||typeof p.description==='string');}
function qhPlaylistFieldsEqual(p,name,description){return qhPlaylistMetadata(p)&&p.name===name&&(p.description??'')===description;}
function qhResetPlaylistEditor(restore=false){
  const old=qhPlaylistEditor;qhPlaylistEditor=null;const form=$('#qh-playlist-editor');if(form){form.hidden=true;form.reset();}
  for(const id of ['#qh-playlist-name','#qh-playlist-description','#qh-playlist-create-submit','#qh-playlist-update-submit','#qh-playlist-cancel','#qh-picker-query','#sync-playlist-tracks']){const el=$(id);if(el)el.disabled=false;}
  const tracks=$('#sync-playlist-tracks');if(tracks)tracks.value='';
  const picker=$('#qh-playlist-picker');if(picker)picker.replaceChildren();
  const pickerQuery=$('#qh-picker-query');if(pickerQuery)pickerQuery.value='';
  const pickerCount=$('#qh-picker-count');if(pickerCount)pickerCount.textContent='0';
  const message=$('#qh-playlist-editor-result');if(message)qhLocaleValue(message,'');
  if(restore){const target=old?.trigger?.isConnected?old.trigger:$('#qh-playlist-new');target?.focus();}
}
function qhOpenPlaylistEditor(p,trigger,withSongs=false){
  if(!canPerformProtectedAction()||qhPlaylistWrite||!$('#qh-playlist-editor')||(p&&!qhPlaylistMetadata(p)))return;
  if(qhPlaylistEditor&&!withSongs){$('#qh-playlist-name')?.focus();return;}
  if($('#playlist-tab-browse')?.classList.contains('hidden')) switchPlaylistTab('browse');
  qhResetPlaylistEditor();
  qhPlaylistEditor={epoch:qhLibraryEpoch,original:p?{id:p.id,name:p.name,description:p.description??''}:null,trigger,withSongs:!!withSongs&&!p};
  const name=$('#qh-playlist-name'),desc=$('#qh-playlist-description');name.value=p?.name??'';desc.value=p?.description??'';
  // Preserve the server's Smart playlist provenance marker; metadata editing cannot erase it.
  desc.readOnly=!!p&&typeof p.description==='string'&&p.description.startsWith('Smart playlist');
  const songsBox=$('#qh-playlist-composer-songs');if(songsBox)songsBox.hidden=!!p;
  $('#qh-playlist-create-submit').hidden=!!p;$('#qh-playlist-update-submit').hidden=!p;
  const title=$('#qh-playlist-editor-title');
  title.dataset.i18n=p?'qh.playlist.edit':(withSongs?'qh.playlist.choose_songs':'qh.playlist.new_empty');
  qhLocaleText(title,title.dataset.i18n);$('#qh-playlist-editor').hidden=false;name.focus();
}
function qhOpenPlaylistComposerWithSongs(){
  if(!canPerformProtectedAction())return;
  switchPlaylistTab('browse');
  qhOpenPlaylistEditor(null,$('#qh-playlist-new-songs'),true);
}
async function qhCreatePlaylistRecord(name, description, trackIds) {
  const response = Array.isArray(trackIds) && trackIds.length > 0
    ? await MichiAPI.createPlaylist(name, description, trackIds)
    : await MichiAPI.createPlaylist(name, description);
  const playlist = response?.playlist || null;
  const id = response?.id || playlist?.id || null;
  return { response, playlist, id };
}

async function createPlaylist(name, description, trackIds) {
  if(!canPerformProtectedAction()||qhPlaylistWrite)return;
  name=typeof name==='string'?name.trim():'';description=typeof description==='string'?description:'';
  const ids=Array.isArray(trackIds)?trackIds.map(v=>typeof v==='string'?v.trim():'').filter(Boolean):[];
  if(!name)return;
  if(ids.some(id=>!qhValidTrackId(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  const epoch=qhLibraryEpoch,token={};qhPlaylistWrite=token;const current=()=>qhLinkCurrent(epoch)&&qhPlaylistWrite===token;
  try{
    const created=await qhCreatePlaylistRecord(name,description,ids);if(!current())return;
    const p=created.playlist;if(!qhPlaylistFieldsEqual(p,name,description))throw Error('Unconfirmed playlist creation');
    const read=await MichiAPI.playlist(p.id);if(!current())return;
    if(read?.playlist?.id!==p.id||!qhPlaylistFieldsEqual(read.playlist,name,description))throw Error('Unconfirmed playlist readback');
    showToast(ids.length?t('qh.legacy.playlist_created',{name,n:ids.length}):t('toast.created'),false,ids.length?'qh.legacy.playlist_created':'toast.created',ids.length?{name,n:ids.length}:undefined);
    await loadPlaylists();return current()?read.playlist:undefined;
  }catch(_){if(current()){showToast(t('qh.music.playlist_uncertain'),true,'qh.music.playlist_uncertain');await loadPlaylists();}}
  finally{if(qhPlaylistWrite===token)qhPlaylistWrite=null;}
}
window.createPlaylist = createPlaylist;

async function updatePlaylist(id, body, expected) {
  if(!canPerformProtectedAction()||qhPlaylistWrite||!qhValidTrackId(id))return;
  if(!body||typeof body!=='object'||(body.name!==undefined&&typeof body.name!=='string')||(body.description!==undefined&&typeof body.description!=='string'))return;
  if(body.name!==undefined&&!body.name.trim())return;
  const epoch=qhLibraryEpoch,token={};qhPlaylistWrite=token;const current=()=>qhLinkCurrent(epoch)&&qhPlaylistWrite===token;
  try{
    const before=await MichiAPI.playlist(id);if(!current())return;
    const original=before?.playlist;if(original?.id!==id||!qhPlaylistMetadata(original))throw Error('Unconfirmed playlist');
    if(expected&&(!qhPlaylistFieldsEqual(original,expected.name,expected.description)||expected.id!==id))throw Error('Playlist changed');
    const name=body.name===undefined?original.name:body.name.trim(),description=body.description===undefined?(original.description??''):body.description;
    if(original.description?.startsWith('Smart playlist')&&description!==original.description)throw Error('Smart provenance');
    const response=await MichiAPI.updatePlaylist(id,body.name===undefined?undefined:name,body.description===undefined?undefined:description);if(!current())return;
    if(response?.status!=='ok'||response.playlist?.id!==id||!qhPlaylistFieldsEqual(response.playlist,name,description))throw Error('Unconfirmed update');
    const read=await MichiAPI.playlist(id);if(!current())return;
    if(read?.playlist?.id!==id||!qhPlaylistFieldsEqual(read.playlist,name,description))throw Error('Unconfirmed readback');
    qhRenameLibraryPlaylist(id,name);
    showToast(t('toast.updated'),false,'toast.updated');await loadPlaylists();return current()?read.playlist:undefined;
  }catch(_){if(current()){showToast(t('common.error'),true,'common.error');await loadPlaylists();}}
  finally{if(qhPlaylistWrite===token)qhPlaylistWrite=null;}
}
window.updatePlaylist = updatePlaylist;

async function qhSubmitPlaylistEditor(event){
  event.preventDefault();const editor=qhPlaylistEditor;
  if(!editor||editor.epoch!==qhLibraryEpoch||qhPlaylistWrite||editor.submitted||!canPerformProtectedAction())return;
  const name=$('#qh-playlist-name').value.trim(),description=$('#qh-playlist-description').value;
  if(!name){showToast(t('error.please_enter_name'),true,'error.please_enter_name');return;}
  const trackIds=!editor.original?($('#sync-playlist-tracks')?.value||'').split(/\r?\n/).map(v=>v.trim()).filter(Boolean):[];
  if(trackIds.some(id=>!qhValidTrackId(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  editor.submitted=true;const form=$('#qh-playlist-editor');for(const el of form.querySelectorAll('input,textarea,button'))el.disabled=true;
  qhLocaleText($('#qh-playlist-editor-result'),'common.loading');
  const result=editor.original?await updatePlaylist(editor.original.id,{name,description},editor.original):await createPlaylist(name,description,trackIds);
  if(qhPlaylistEditor!==editor||!qhLinkCurrent(editor.epoch))return;
  if(result){qhResetPlaylistEditor(true);return;}
  // A network error may have committed. Do not retry an ambiguous mutation from the same form.
  qhLocaleText($('#qh-playlist-editor-result'),editor.original?'qh.playlist.update_uncertain':'qh.music.playlist_uncertain');$('#qh-playlist-cancel').disabled=false;
}
const qhPlaylistBound=new WeakSet();
function qhBindPlaylistEditor(){
  const form=$('#qh-playlist-editor');if(!form||qhPlaylistBound.has(form))return;qhPlaylistBound.add(form);
  $('#qh-playlist-new')?.addEventListener('click',event=>qhOpenPlaylistEditor(null,event.currentTarget));
  form.addEventListener('submit',qhSubmitPlaylistEditor);
  $('#qh-playlist-cancel')?.addEventListener('click',()=>{if(!qhPlaylistWrite)qhResetPlaylistEditor(true);});
  form.addEventListener('keydown',event=>{if(event.key==='Escape'&&!qhPlaylistWrite){event.preventDefault();event.stopPropagation();qhResetPlaylistEditor(true);}});
}
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',qhBindPlaylistEditor,{once:true});else qhBindPlaylistEditor();

let qhSmartBusy=false;
async function createSmartPlaylist() {
  if (!canPerformProtectedAction()||qhSmartBusy) return;
  var name = $('#smart-name')?.value.trim();
  var rule = $('#smart-rule')?.value;
  var limitText = $('#smart-limit')?.value.trim() || '';
  var limit = /^\d+$/.test(limitText) ? Number(limitText) : NaN;
  if (!Number.isSafeInteger(limit) || limit < 1 || limit > 200) {
    showToast(t('qh.legacy.valid_limit'),true,'qh.legacy.valid_limit');
    return;
  }
  if (!name) { showToast(t('error.please_enter_name'),true,'error.please_enter_name'); return; }

  var params = {};
  if (rule === 'by_genre' || rule === 'by_year') {
    var pval = $('#smart-param')?.value.trim();
    if (!pval) { showToast(t('error.please_enter_value'),true,'error.please_enter_value'); return; }
    if (rule === 'by_year') {
      const year = /^\d+$/.test(pval) ? Number(pval) : NaN;
      if (!Number.isSafeInteger(year) || year < 1 || year > 9999) {
        showToast(t('qh.legacy.valid_year'),true,'qh.legacy.valid_year');
        return;
      }
      params.year = year;
    } else params.genre = pval;
  }
  params.limit = limit;
  const epoch=qhLibraryEpoch,current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated',button=$('#qh-smart-create'),result=$('#qh-smart-result');
  qhSmartBusy=true;if(button)button.disabled=true;if(result)qhLocaleText(result,'common.loading');
  try {
    const raw=await MichiAPI.smartPlaylist(name,rule,params);if(!current())return;
    const id=raw?.playlist?.id;if(!qhValidTrackId(id))throw Error('Unconfirmed creation');
    if($('#smart-name')?.value.trim()===name)$('#smart-name').value='';
    // The backend counts attempted additions, not necessarily successful writes. Read the actual playlist.
    let messageKey='qh.music.playlist_partial',messageVars;
    try{const observed=await MichiAPI.playlistTracks(id);if(!current())return;if(observed?.playlist?.id===id&&qhTracksValid(observed)&&observed.tracks.length===raw.tracks_added){messageKey='qh.music.playlist_count';messageVars={n:observed.tracks.length};}}catch(_){}
    if(!current())return;if(result)qhLocaleText(result,messageKey,messageVars);loadPlaylists();
  }catch(_){if(current()&&result)qhLocaleText(result,'qh.music.playlist_uncertain');}
  finally{if(current()){qhSmartBusy=false;if(button)button.disabled=false;}}
}

// ── History ──────────────────────────────────────────────────────
let _historyOffset = 0, qhHistoryRead=0, qhHistoryClearBusy=false;
const _historyLimit = 50;

function qhReadNotice(el,kind,retry){
  if(!el)return;renderEmpty(el,fluentIcon(kind==='error'?'warning':'clock'),t(kind==='error'?'common.error':'common.loading'),'',kind==='error'?'common.error':'common.loading');
  if(kind==='error'&&retry){const button=document.createElement('button');button.type='button';button.className='btn btn-ghost';qhLocaleText(button,'common.retry');button.addEventListener('click',()=>{if(button.isConnected&&AuthSession.state==='authenticated')retry();});el.append(button);}
}
async function loadHistory(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhHistoryRead,offset=_historyOffset,current=()=>epoch===qhLibraryEpoch&&read===qhHistoryRead&&AuthSession.state==='authenticated';
  const listEl=$('#history-table'),statsEl=$('#history-stats'),pagination=$('#history-pagination');if(pagination)pagination.replaceChildren();
  qhReadNotice(listEl,'loading');if(statsEl)qhLocaleText(statsEl,'common.loading');
  const [list,stats]=await Promise.allSettled([MichiAPI.history({limit:_historyLimit,offset}),MichiAPI.historyStats()]);if(!current())return;
  if(list.status==='fulfilled'&&Array.isArray(list.value?.history)&&Number.isSafeInteger(list.value.total)&&list.value.total>=0)renderHistory(list.value);
  else qhReadNotice(listEl,'error',loadHistory);
  if(stats.status==='fulfilled'&&stats.value&&typeof stats.value==='object')renderHistoryStats(stats.value);else if(statsEl)qhLocaleText(statsEl,'common.error');
}
function renderHistoryStats(stats){
  const el=$('#history-stats');if(!el)return;el.replaceChildren();
  for(const [key,label] of [['total','total'],['unique_tracks','unique'],['today','today'],['this_week','week'],['this_month','month']]){const card=document.createElement('div');card.className='history-stat';const v=Number.isSafeInteger(stats?.[key])&&stats[key]>=0?stats[key]:'—';card.innerHTML='<div class="stat-value">'+v+'</div><div class="stat-label" data-i18n="qh.history.'+label+'">'+esc(t('qh.history.'+label))+'</div>';el.append(card);}
}
function renderHistory(list){
  const container=$('#history-table'),pag=$('#history-pagination');if(!container)return;
  if(pag)pag.replaceChildren();
  const entries=list.history;if(!entries.length)renderEmpty(container,fluentIcon('history'),t('empty.no_history'),'','empty.no_history');
  else{const table=document.createElement('table');table.className='qh-history-table';table.innerHTML='<thead><tr><th scope="col" data-i18n="qh.music.song">'+esc(t('qh.music.song'))+'</th><th scope="col" data-i18n="qh.history.played">'+esc(t('qh.history.played'))+'</th></tr></thead>';
    const body=document.createElement('tbody');for(const e of entries){const row=document.createElement('tr'),song=document.createElement('td'),date=document.createElement('td');song.innerHTML='<div class="qh-song-copy"><strong>'+esc(e?.title||'—')+'</strong><span>'+esc([e?.artist,e?.album].filter(Boolean).join(' · ')||'—')+'</span></div>';qhLocaleBind(date,'textContent',()=>e?.played_at&&!Number.isNaN(new Date(e.played_at).getTime())?fmtDate(e.played_at):'—');row.append(song,date);body.append(row);}table.append(body);container.replaceChildren(table);
  }
  if(!pag)return;const button=(key,offset)=>{const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';qhLocaleText(b,key);b.addEventListener('click',()=>{if(b.isConnected)historyPage(offset);});pag.append(b);};
  if(_historyOffset>0)button('qh.history.prev',Math.max(0,_historyOffset-_historyLimit));
  const text=document.createElement('span');qhLocaleText(text,'qh.history.page',{n:Math.floor(_historyOffset/_historyLimit)+1,total:Math.max(1,Math.ceil(list.total/_historyLimit))});pag.append(text);
  if(_historyOffset+_historyLimit<list.total)button('qh.history.next',_historyOffset+_historyLimit);
}
function historyPage(offset){if(!Number.isSafeInteger(offset)||offset<0||!canPerformProtectedAction())return;_historyOffset=offset;return loadHistory();}

async function exportHistory() {
  if (!canPerformProtectedAction()) return;
  const epoch=qhLibraryEpoch;
  try {
    const data=await MichiAPI.exportHistory();if(!qhLinkCurrent(epoch))return;
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
    const a = document.createElement('a');
    a.download = 'michi-history-' + new Date().toISOString().slice(0, 10) + '.json';
    const url = URL.createObjectURL(blob);
    try {
      a.href = url;
      document.body.appendChild(a);
      a.click();
    } finally {
      a.remove();
      URL.revokeObjectURL(url);
    }
    showToast(t('toast.saved'),false,'toast.saved');
  } catch (e) { if(qhLinkCurrent(epoch))showToast(t('common.error'),true,'common.error'); }
}

async function clearHistory(){
  if(!canPerformProtectedAction()||qhHistoryClearBusy)return;const epoch=qhLibraryEpoch;
  showModal(()=>t('qh.history.clear'),()=>t('qh.history.clear_help'),()=>t('common.delete'),async()=>{
    if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated'||qhHistoryClearBusy)return;qhHistoryClearBusy=true;
    try{const raw=await MichiAPI.clearHistory();if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;if(raw?.status!=='cleared')throw Error('Unconfirmed history clear');_historyOffset=0;await loadHistory();if(epoch===qhLibraryEpoch)showToast(t('toast.deleted'),false,'toast.deleted');}
    catch(_){if(epoch===qhLibraryEpoch&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');}finally{if(epoch===qhLibraryEpoch)qhHistoryClearBusy=false;}
  });
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHistoryReads(){++qhHistoryRead;qhHistoryClearBusy=false;}
function qhResetSmartPresentation(){qhSmartBusy=false;const smartButton=$("#qh-smart-create");if(smartButton)smartButton.disabled=false;for(const id of ["#smart-name","#smart-param"]){const el=$(id);if(el)el.value="";}const smartResult=$("#qh-smart-result");if(smartResult)qhLocaleValue(smartResult,'');}
function qhResetHistoryPresentation(){for(const id of ['#history-table','#history-stats','#history-pagination']){const el=$(id);if(el)qhLocaleValue(el,'');}}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHistoryOffset(){
  _historyOffset=0;
}

function qhResetPlaylistSession(){++qhPlaylistsRead;qhPlaylistWrite=null;qhResetPlaylistEditor();}

// ── Room Groups ──────────────────────────────────────────────────
let qhRoomRead=0,qhRoomPickerRead=0,qhRoomBusy=false;
const qhRoomMutations=new Set();
function qhRoomEligible(d){return typeof d?.receiver_id==='string'&&!!d.receiver_id.trim()&&!d.receiver_id.includes(',')&&d.paired===true&&d.revoked===false&&d.authenticated===true;}
async function qhRoomChoices(){const raw=await MichiAPI.receivers();if(!Array.isArray(raw?.receivers))throw Error('Unconfirmed receivers');const counts=new Map();for(const d of raw.receivers)if(typeof d?.receiver_id==='string')counts.set(d.receiver_id,(counts.get(d.receiver_id)||0)+1);return raw.receivers.filter(d=>qhRoomEligible(d)&&counts.get(d.receiver_id)===1);}
async function qhLoadRoomPicker(){
  if(!canPerformProtectedAction()||qhRoomBusy)return;const box=$('#qh-room-picker'),input=$('#rg-receivers');if(!box||!input)return;
  const epoch=qhLibraryEpoch,read=++qhRoomPickerRead,current=()=>qhLinkCurrent(epoch)&&read===qhRoomPickerRead;qhLinkMessage(box,'common.loading');
  try{const list=await qhRoomChoices();if(!current())return;box.replaceChildren();const selected=new Set(input.value.split(',').map(x=>x.trim()).filter(Boolean));
    if(!list.length){qhLinkMessage(box,'qh.room.none');return;}
    for(const d of list){const label=document.createElement('label');label.className='qh-room-option';const check=document.createElement('input');check.type='checkbox';check.checked=selected.has(d.receiver_id);const copy=document.createElement('span');qhLocaleBind(copy,'textContent',()=> (d.name||d.receiver_id)+' · '+t(d.presence==='verified_online'?'qh.room.present':'qh.room.unverified'));label.append(check,copy);check.addEventListener('change',()=>{if(!current()||!label.isConnected)return;const ids=new Set(input.value.split(',').map(x=>x.trim()).filter(Boolean));if(check.checked)ids.add(d.receiver_id);else ids.delete(d.receiver_id);input.value=[...ids].join(', ');});box.append(label);}
    const missing=[...selected].filter(id=>!list.some(d=>d.receiver_id===id));if(missing.length){const warning=document.createElement('p');qhLocaleText(warning,'qh.room.selection_changed');box.append(warning);}
  }catch(_){if(current())qhLinkMessage(box,'common.error');}
}
async function loadRoomGroups(){
  if(AuthSession.state!=='authenticated')return;const epoch=qhLibraryEpoch,read=++qhRoomRead,current=()=>qhLinkCurrent(epoch)&&read===qhRoomRead;const box=$('#room-groups-list');if(!box)return;qhLinkMessage(box,'common.loading');
  try{const raw=await MichiAPI.roomGroups();if(!current())return;if(!Array.isArray(raw?.groups)||raw.groups.some(g=>!qhValidTrackId(g?.id)||!Array.isArray(g.receiver_ids)))throw Error('Unconfirmed groups');box.replaceChildren();
    if(!raw.groups.length){renderEmpty(box,fluentIcon('devices'),t('empty.no_groups'),'','empty.no_groups');return;}
    for(const g of raw.groups){const row=document.createElement('div');row.className='chain-item qh-link-device';const info=document.createElement('div');info.className='info';const name=document.createElement('strong');name.textContent=g.name||'—';const state=document.createElement('p');state.className='meta';qhLocaleBind(state,'textContent',()=>t(g.active===true?'qh.room.some_active':g.active===false?'qh.room.inactive':'qh.link.device.unknown')+' · '+g.receiver_ids.length);info.append(name,state);row.append(info);
      for(const [icon,label,fn] of [[g.active===true?'stop':'play',g.active===true?'qh.room.stop':'qh.room.start',()=>g.active===true?deactivateRoomGroup(g.id):activateRoomGroup(g.id)],[ 'delete','common.delete',()=>deleteRoomGroup(g.id,g.name)]]){const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.innerHTML=fluentIcon(icon);qhLocaleLabel(btn,label);btn.disabled=g.active!==true&&g.active!==false&&icon!=='delete';if(icon==='delete')btn.dataset.qhAction='rooms.delete';else if(g.active===true)btn.dataset.qhAction='rooms.deactivate';else if(g.active===false)btn.dataset.qhAction='rooms.activate';btn.addEventListener('click',()=>{if(current()&&row.isConnected)fn();});row.append(btn);}box.append(row);}
  }catch(_){if(current()){box.replaceChildren(qhLocaleNode('p','','common.error'));const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.dataset.i18n='common.retry';btn.textContent=t('common.retry');btn.addEventListener('click',loadRoomGroups);box.append(btn);}}
}
async function createRoomGroup(){
  if(!canPerformProtectedAction()||qhRoomBusy)return;const name=$('#rg-name')?.value.trim(),mode=$('#rg-mode')?.value,input=$('#rg-receivers');const ids=(input?.value||'').split(',').map(x=>x.trim()).filter(Boolean);const result=$('#qh-room-result'),button=$('#qh-room-create');
  if(!name||!['relax','party','custom'].includes(mode)||!ids.length||new Set(ids).size!==ids.length){qhLinkMessage(result,'qh.room.invalid');return;}
  const epoch=qhLibraryEpoch;qhRoomBusy=true;if(button)button.disabled=true;qhLinkMessage(result,'common.loading');
  try{const list=await qhRoomChoices();if(!qhLinkCurrent(epoch))return;if(ids.some(id=>!list.some(d=>d.receiver_id===id))||$('#rg-name')?.value.trim()!==name||$('#rg-mode')?.value!==mode||(input?.value||'').split(',').map(x=>x.trim()).filter(Boolean).join(',')!==ids.join(',')){qhLinkMessage(result,'qh.room.selection_changed');return;}
    const resp=await MichiAPI.createRoomGroup({name,mode,receiver_ids:ids});if(!qhLinkCurrent(epoch))return;const group=resp?.group;
    if(!qhValidTrackId(group?.id)||group.name!==name||!Array.isArray(group.receiver_ids)||group.receiver_ids.length!==ids.length||!ids.every(id=>group.receiver_ids.includes(id)))throw Error('Unconfirmed group');
    qhLinkMessage(result,'qh.room.created');if($('#rg-name')?.value.trim()===name)$('#rg-name').value='';if(input?.value.split(',').map(x=>x.trim()).filter(Boolean).join(',')===ids.join(','))input.value='';await loadRoomGroups();
  }catch(_){if(qhLinkCurrent(epoch))qhLinkMessage(result,'qh.room.unconfirmed');}
  finally{if(qhLinkCurrent(epoch)){qhRoomBusy=false;if(button)button.disabled=false;qhLoadRoomPicker();}}
}
async function qhRoomAction(id,action){
  if(!canPerformProtectedAction()||!qhValidTrackId(id)||qhRoomMutations.has(id))return;const epoch=qhLibraryEpoch;qhRoomMutations.add(id);
  const result=$('#qh-room-result');qhLinkMessage(result,'common.loading');
  try{const reply=await MichiAPI[action](id);if(!qhLinkCurrent(epoch))return;
    if(action==='deleteRoomGroup')qhLinkMessage(result,reply?.status==='deleted'?'toast.deleted':'qh.room.unconfirmed');
    else if(action==='activateRoomGroup')qhLinkMessage(result,reply?.status==='active'||reply?.status==='already_active'?'qh.room.some_active':reply?.status==='partial'?'qh.room.partial':'qh.room.unconfirmed');
    else qhLinkMessage(result,reply?.status==='deactivated'?'qh.room.stop_reported':reply?.status==='partial'?'qh.room.partial':'qh.room.unconfirmed');
    await loadRoomGroups();
  }catch(_){if(qhLinkCurrent(epoch))qhLinkMessage(result,'qh.room.unconfirmed');}
  finally{if(qhLinkCurrent(epoch))qhRoomMutations.delete(id);}
}
async function activateRoomGroup(id){if(!canPerformProtectedAction())return;return qhRoomAction(id,'activateRoomGroup');}
async function deactivateRoomGroup(id){if(!canPerformProtectedAction())return;return qhRoomAction(id,'deactivateRoomGroup');}
async function deleteRoomGroup(id,name){if(!canPerformProtectedAction()||!qhValidTrackId(id))return;const epoch=qhLibraryEpoch;showModal(()=>t('common.delete'),()=>t('qh.room.delete.help')+' '+(name||''),()=>t('common.delete'),()=>{if(qhLinkCurrent(epoch))qhRoomAction(id,'deleteRoomGroup');});}

// ── Broadcast & Sources ──────────────────────────────────────────
let qhSourceRead=0,qhEpisodeRead=0,qhSourceAddBusy=false;const qhSourceDeletes=new Set();
async function loadSources(){
  if(AuthSession.state!=='authenticated')return;const epoch=qhLibraryEpoch,read=++qhSourceRead,current=()=>epoch===qhLibraryEpoch&&read===qhSourceRead&&AuthSession.state==='authenticated';
  const container=$('#sources-list'),count=$('#sources-count');if(count)count.textContent='—';qhReadNotice(container,'loading');
  try{const raw=await MichiAPI.sources();if(!current())return;if(!Array.isArray(raw?.sources)||raw.sources.some(x=>!qhValidTrackId(x?.id)))throw Error('Unconfirmed sources');
    const sources=raw.sources;if(count)count.textContent=String(sources.length);if(!container)return;
    if(!sources.length){renderEmpty(container,fluentIcon('cast'),t('empty.no_sources'),'','empty.no_sources');return;}
    container.replaceChildren();for(const source of sources){
      const card=document.createElement('div');card.className='chain-item qh-source-card';const kind={radio:'cast',podcast:'mic',directfile:'streaming'}[source.stream_type]||'question';
      const title=document.createElement('div');title.className='qh-source-title';title.innerHTML=fluentIcon(kind)+'<span class="qh-song-copy"><strong>'+esc(source.name||source.url||'—')+'</strong><span></span></span>';const typeLine=title.querySelector('.qh-song-copy > span');qhLocaleBind(typeLine,'textContent',()=>[source.stream_type==='radio'?t('qh.source.radio_artist'):source.stream_type==='podcast'?t('qh.source.podcast_artist'):source.stream_type==='directfile'?t('qh.music.song'):'—',source.codec,source.genre].filter(Boolean).join(' · '));card.append(title);
      const action=document.createElement('button');action.type='button';action.className='btn btn-ghost';qhLocaleText(action,source.stream_type==='podcast'?'qh.source.episodes':'qh.source.browser');action.disabled=source.enabled!==true;if(source.stream_type!=='podcast')action.dataset.qhAction='broadcast.play_source';action.addEventListener('click',()=>{if(current()&&card.isConnected){if(source.stream_type==='podcast')showEpisodes(source.id,source.name||source.url);else playSource(source.id);}});card.append(action);
      const del=document.createElement('button');del.type='button';del.dataset.qhAction='broadcast.source_delete';del.className='btn btn-ghost';del.innerHTML=fluentIcon('delete');qhLocaleLabel(del,'common.delete',' '+(source.name||''));del.addEventListener('click',()=>{if(current()&&card.isConnected)deleteSource(source.id,source.name||source.url);});card.append(del);container.append(card);
    }
  }catch(_){if(current())qhReadNotice(container,'error',loadSources);}
}
async function addSource(){
  if(!canPerformProtectedAction()||qhSourceAddBusy)return;const input=$('#source-url-input'),url=input?.value.trim();if(!url){showToast(t('error.please_enter_url'),true,'error.please_enter_url');return;}
  const epoch=qhLibraryEpoch,current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated',el=$('#source-add-result'),button=$('#qh-add-source');qhSourceAddBusy=true;if(button)button.disabled=true;if(el){el.dataset.state='loading';qhLocaleText(el,'common.loading');}
  try{const raw=await MichiAPI.addSource(url);if(!current())return;if(!qhValidTrackId(raw?.source?.id))throw Error('Unconfirmed source');
    if(input.value.trim()===url)input.value='';const partial=raw.feed_status==='fetch_failed'||(Number.isFinite(raw.episodes_failed)&&raw.episodes_failed>0);
    if(el){el.dataset.state=partial?'warning':'ready';qhLocaleText(el,partial?'qh.source.partial':'toast.created');}
    await loadSources();
  }catch(_){if(current()&&el){el.dataset.state='error';qhLocaleText(el,'common.error');}}
  finally{if(current()){qhSourceAddBusy=false;if(button)button.disabled=false;}}
}
async function deleteSource(id,name){
  if(!canPerformProtectedAction()||!qhValidTrackId(id)||qhSourceDeletes.has(id))return;const epoch=qhLibraryEpoch;
  showModal(()=>t('common.delete'),()=>t('qh.source.delete_help',{name:name||id}),()=>t('common.delete'),async()=>{
    if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated'||qhSourceDeletes.has(id))return;qhSourceDeletes.add(id);
    try{const raw=await MichiAPI.deleteSource(id);if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;if(raw?.status!=='deleted')throw Error('Unconfirmed deletion');qhCloseEpisodes();loadSources();showToast(t('toast.deleted'),false,'toast.deleted');}
    catch(_){if(epoch===qhLibraryEpoch&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');}finally{if(epoch===qhLibraryEpoch)qhSourceDeletes.delete(id);}
  });
}
function qhCloseEpisodes(){++qhEpisodeRead;$('#episode-view')?.classList.add('hidden');const list=$('#episodes-list'),name=$('#episode-source-name');if(list)list.replaceChildren();if(name)name.textContent='';}

async function updateEpisode(id, position_ms, played) {
  if (!canPerformProtectedAction()) return;
  const epoch=qhLibraryEpoch;
  try {
    const result=await MichiAPI.updateEpisode(id, position_ms, played);
    if(qhLinkCurrent(epoch))return result;
  } catch (e) {
    if(qhLinkCurrent(epoch))showToast(t('common.error'),true,'common.error');
  }
}
window.updateEpisode = updateEpisode;
let qhBroadcastPlayRead=0;
function qhInvalidateBroadcastPlayback(){++qhBroadcastPlayRead;}
function playSource(id){
  if(!canPerformProtectedAction()||!qhValidTrackId(id))return;qhStartBrowserSource();const epoch=qhLibraryEpoch,read=++qhBroadcastPlayRead,audio=getAudio();audio.src='/api/v1/stream/proxy/'+id;const src=audio.src;
  return audio.play().then(()=>{if(epoch!==qhLibraryEpoch||read!==qhBroadcastPlayRead||AuthSession.state!=='authenticated'||audio.src!==src)return;
    qhSetBroadcastTrack('radio',id);updateNowPlaying(State.currentTrack);updateMiniPlayer(State.currentTrack);updatePlaybackControlsUI();updatePlayButtons();
  }).catch(err=>{if(epoch===qhLibraryEpoch&&read===qhBroadcastPlayRead&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');});
}
async function showEpisodes(sourceId,sourceName){
  if(!canPerformProtectedAction()||!qhValidTrackId(sourceId))return;const epoch=qhLibraryEpoch,read=++qhEpisodeRead,current=()=>epoch===qhLibraryEpoch&&read===qhEpisodeRead&&AuthSession.state==='authenticated';
  const view=$('#episode-view'),name=$('#episode-source-name'),container=$('#episodes-list');view?.classList.remove('hidden');if(name)qhLocaleValue(name,sourceName||qhLocaleKey('qh.source.episodes'));qhReadNotice(container,'loading');
  try{const raw=await MichiAPI.sourceEpisodes(sourceId);if(!current())return;if(!Array.isArray(raw?.episodes)||raw.episodes.some(x=>!qhValidTrackId(x?.id)))throw Error('Unconfirmed episodes');if(!container)return;
    if(!raw.episodes.length){renderEmpty(container,fluentIcon('mic'),t('empty.no_episodes'),'','empty.no_episodes');return;}
    container.replaceChildren();for(const ep of raw.episodes){const card=document.createElement('div');card.className='chain-item qh-source-card';const title=document.createElement('div');title.className='qh-source-title';title.innerHTML=fluentIcon('mic')+'<span class="qh-song-copy"><strong>'+esc(ep.title||'—')+'</strong><span>'+esc(Number.isFinite(ep.duration_secs)?fmtDur(ep.duration_secs*1000):'—')+'</span></span>';card.append(title);
      const button=document.createElement('button');button.type='button';button.className='btn btn-ghost';qhLocaleText(button,'qh.source.browser');button.dataset.qhAction='broadcast.play_episode';button.addEventListener('click',()=>{if(current()&&button.isConnected)playEpisode(ep.id,Number.isFinite(ep.position_ms)&&ep.position_ms>=0?ep.position_ms:0).catch(()=>{console.warn("Michi: podcast playback rejected");});});card.append(button);container.append(card);}
  }catch(_){if(current())qhReadNotice(container,'error',()=>showEpisodes(sourceId,sourceName));}
}

var _episodeProgressTimeout = null;
function playEpisode(episodeId,resumePositionMs){
  if(!canPerformProtectedAction()||!qhValidTrackId(episodeId))return Promise.resolve();
  qhStartBrowserSource();const epoch=qhLibraryEpoch,read=++qhBroadcastPlayRead,audio=getAudio();audio.src='/api/v1/stream/proxy/episode/'+episodeId;const src=audio.src;
  return audio.play().then(function(){
    if(epoch!==qhLibraryEpoch||read!==qhBroadcastPlayRead||AuthSession.state!=='authenticated'||audio.src!==src)return;
    qhSetBroadcastTrack('podcast',episodeId);
    if (resumePositionMs && resumePositionMs > 0) {
      audio.currentTime = resumePositionMs / 1000;
    }
    updateNowPlaying(State.currentTrack);
    updateMiniPlayer(State.currentTrack);
    updatePlaybackControlsUI();updatePlayButtons();
  }).catch(function(err){
    if(epoch===qhLibraryEpoch&&read===qhBroadcastPlayRead&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');
    throw err;
  });
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetRoomReads(){
  ++qhRoomRead;++qhRoomPickerRead;qhRoomBusy=false;qhRoomMutations.clear();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetRoomPresentation(){
  for(const id of ['#qh-room-picker','#qh-room-result','#room-groups-list']){const el=$(id);if(el)qhLocaleValue(el,'');}
  for(const id of ['#rg-name','#rg-receivers']){const el=$(id);if(el)el.value='';}const roomButton=$('#qh-room-create');if(roomButton)roomButton.disabled=false;
}

function qhResetSourceReads(){++qhSourceRead;qhInvalidateBroadcastPlayback();qhSourceAddBusy=false;}
function qhResetSourceEpisodes(){qhSourceDeletes.clear();qhCloseEpisodes();}
function qhResetSourcePresentation(){for(const id of ['#sources-list','#sources-count','#source-add-result']){const el=$(id);if(el)qhLocaleValue(el,'');}const sourceInput=$('#source-url-input');if(sourceInput)sourceInput.value='';const sourceAdd=$('#qh-add-source');if(sourceAdd)sourceAdd.disabled=false;}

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
let qhUploadOp=null;
const qhUploadResume=new Map();
// The status route returns the same typed progress for every chunk and poll.
function qhUploadProgress(reply,fileId,total){const p=reply?.progress;if(!p||p.file_id!==fileId||p.total_chunks!==total||!Number.isSafeInteger(p.uploaded_chunks)||p.uploaded_chunks<0||p.uploaded_chunks>total||!['uploading','finalizing','completed','failed','cancelled'].includes(p.status)||reply.status!==p.status||typeof p.completed!=='boolean'||p.completed!==(p.status==='completed')||(['finalizing','completed'].includes(p.status)&&p.uploaded_chunks!==total))throw Error('Invalid upload progress');return p;}
function qhUploadControls(){const busy=!!qhUploadOp;for(const id of ['#settings-file-input','#qh-upload-submit']){const el=$(id);if(el)el.disabled=busy||AuthSession.state!=='authenticated';}}
function qhResetUpload(){qhUploadOp=null;qhUploadResume.clear();const input=$('#settings-file-input'),wrap=$('#upload-progress-wrap'),fill=$('#upload-progress-fill'),text=$('#upload-progress-text');if(input)input.value='';if(wrap)wrap.classList.add('hidden');if(fill)fill.style.width='0%';if(text){qhLocaleBindings.get(text)?.delete('textContent');text.textContent='';}qhUploadControls();}
async function uploadFile(){
  if(!canPerformProtectedAction()||qhUploadOp)return false;
  const input=$('#settings-file-input'),file=input?.files?.[0],wrap=$('#upload-progress-wrap'),fill=$('#upload-progress-fill'),text=$('#upload-progress-text');
  if(!file||file.size<=0){showToast(t('error.please_select_file'),true,'error.please_select_file');return false;}
  const operation={},epoch=qhLibraryEpoch;qhUploadOp=operation;qhUploadControls();
  const current=()=>qhLinkCurrent(epoch)&&qhUploadOp===operation;
  const requireCurrent=()=>{if(!current())throw Error('Obsolete upload');};
  const progress=(key,vars)=>{requireCurrent();qhLocaleText(text,key,vars);};
  wrap?.classList.remove('hidden');if(fill)fill.style.width='0%';
  let hash=null;
  try{
    progress('qh.legacy.checksum',{name:file.name});
    hash=await computeFileSha256Streaming(file,(cur,tot)=>{requireCurrent();qhLocaleBind(text,'textContent',()=>t('qh.legacy.checksum',{name:file.name})+' ('+Math.round(cur/tot*100)+'%)');});requireCurrent();
    const chunkSize=1024*1024,totalChunks=Math.ceil(file.size/chunkSize);
    let fileId=qhUploadResume.get(hash),startChunk=0,done=false;
    if(fileId){
      const status=await MichiAPI.syncUploadStatus(fileId);requireCurrent();const state=status?.status||status?.progress?.status;
      if(state==='not_found'){qhUploadResume.delete(hash);fileId=null;}
      else{const observed=qhUploadProgress(status,fileId,totalChunks);if(observed.status==='completed')done=true;else if(observed.status==='finalizing')startChunk=totalChunks;else if(observed.status==='uploading')startChunk=observed.uploaded_chunks;else{qhUploadResume.delete(hash);fileId=null;}}
    }
    if(!fileId){
      progress('common.loading');const reply=await MichiAPI.syncUploadInit({filename:file.name,original_path:file.name,file_size:file.size,expected_hash:hash,uploaded_by:'web-ui'});requireCurrent();
      if(reply?.status==='exists'&&qhValidTrackId(reply.file_id))done=true;
      else{if(reply?.status!=='initialized'||!qhValidTrackId(reply.file_id))throw Error('Invalid upload ID');fileId=reply.file_id;qhUploadResume.set(hash,fileId);}
    }
    if(!done){
      for(let n=startChunk;n<totalChunks;n++){
        requireCurrent();const bytes=new Uint8Array(await file.slice(n*chunkSize,Math.min(file.size,(n+1)*chunkSize)).arrayBuffer());requireCurrent();
        const receipt=await MichiAPI.syncUploadChunk(fileId,{file_id:fileId,chunk_index:n,total_chunks:totalChunks,data:Array.from(bytes),chunk_hash:computeBytesSha256(bytes)});requireCurrent();
        const observed=qhUploadProgress(receipt,fileId,totalChunks);if(observed.uploaded_chunks!==n+1||!['uploading','finalizing','completed'].includes(observed.status))throw Error('Unconfirmed chunk');
        const pct=Math.round((n+1)/totalChunks*100);if(fill)fill.style.width=pct+'%';progress('qh.legacy.upload_chunk',{n:n+1,total:totalChunks,pct});
      }
      progress('qh.legacy.finalizing');
      for(let n=0;n<30;n++){
        requireCurrent();const status=await MichiAPI.syncUploadStatus(fileId);requireCurrent();const state=qhUploadProgress(status,fileId,totalChunks).status;
        if(state==='completed'){done=true;break;}
        if(state==='failed'||state==='cancelled'){qhUploadResume.delete(hash);throw Error('Upload failed');}
        if(state!=='uploading'&&state!=='finalizing')throw Error('Unconfirmed upload status');
        if(n<29)await new Promise(resolve=>setTimeout(resolve,500));
      }
      if(!done)throw Error('Unconfirmed upload completion');
    }
    requireCurrent();if(fill)fill.style.width='100%';progress(fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name});showToast(t(fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name}),false,fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name});input.value='';qhUploadResume.delete(hash);if(typeof window.loadTransferCenter==='function')window.loadTransferCenter();return true;
  }catch(_){if(current()){progress('qh.legacy.upload_error');showToast(t('qh.legacy.upload_error'),true,'qh.legacy.upload_error');}return false;}
  finally{if(qhUploadOp===operation){qhUploadOp=null;qhUploadControls();}}
}

function qhFocusTransferUpload(){
  const panel=$('#qh-transfer-upload-panel')||$('#qh-transfer-center-panel');
  if(panel&&typeof panel.scrollIntoView==='function')panel.scrollIntoView({block:'nearest'});
  const input=$('#settings-file-input');if(input&&!input.disabled)input.focus();
}

let qhLocalPlaylistGeneration=0, qhLocalPlaylistBusy=false;
let qhPickerRead=0;const qhSelectedTracks=new Map();
function qhPickerRender(tracks){
  const box=$('#qh-playlist-picker');if(!box)return;box.replaceChildren();
  const status=$('#qh-picker-count');if(status)status.textContent=String(qhSelectedTracks.size);
  if(!tracks.length){renderEmpty(box,fluentIcon('streaming'),t('qh.music.no_results'),'','qh.music.no_results');return;}
  for(const track of tracks.slice(0,100)){
    if(!qhValidTrackId(track.id))continue;const row=document.createElement('label');row.className='qh-picker-row';
    const check=document.createElement('input');check.type='checkbox';check.checked=qhSelectedTracks.has(track.id);
    const copy=document.createElement('span');copy.textContent=[track.title,track.artist,track.album].filter(Boolean).join(' · ')||track.id;
    check.addEventListener('change',()=>{if(AuthSession.state!=='authenticated'||qhLocalPlaylistBusy||!check.isConnected){check.checked=qhSelectedTracks.has(track.id);return;}const target=$('#sync-playlist-tracks');if(!target)return;
      // Preserve ordered selection & duplicate track IDs entered in the advanced field.
      const ids=target.value.split(/\r?\n/).map(v=>v.trim()).filter(Boolean);
      if(check.checked){ids.push(track.id);qhSelectedTracks.set(track.id,track);}
      else{const idx=ids.indexOf(track.id);if(idx>=0)ids.splice(idx,1);if(!ids.includes(track.id))qhSelectedTracks.delete(track.id);}
      target.value=ids.join('\n');if(status)status.textContent=String(ids.length);
    });row.append(check,copy);box.append(row);
  }
}
async function qhLoadPlaylistPicker(){
  if(!canPerformProtectedAction()||qhLocalPlaylistBusy)return;
  const query=$('#qh-picker-query')?.value.trim()||'',epoch=qhLibraryEpoch,read=++qhPickerRead,box=$('#qh-playlist-picker');
  if(!box)return;renderEmpty(box,fluentIcon('clock'),t('common.loading'),'','common.loading');
  const current=()=>epoch===qhLibraryEpoch&&read===qhPickerRead&&AuthSession.state==='authenticated';
  try{const raw=await(query?MichiAPI.search(query):MichiAPI.tracks({limit:100}));if(!current())return;if(!qhTracksValid(raw))throw Error('Unconfirmed tracks');
    qhSelectedTracks.clear();const ids=new Set(($('#sync-playlist-tracks')?.value||'').split(/\r?\n/).map(v=>v.trim()).filter(Boolean));for(const id of ids)qhSelectedTracks.set(id,null);
    qhPickerRender(raw.tracks);
  }catch(_){if(current())renderEmpty(box,fluentIcon('warning'),t('common.error'),'','common.error');}
}
function qhResetPicker(){++qhPickerRead;qhSelectedTracks.clear();for(const id of ['#qh-playlist-picker','#qh-picker-count']){const el=$(id);if(el)el.textContent='';}const input=$('#qh-picker-query');if(input)input.value='';const count=$('#qh-picker-count');if(count)count.textContent=String(new Set(($('#sync-playlist-tracks')?.value||'').split(/\r?\n/).map(v=>v.trim()).filter(Boolean)).size);}

function resetLocalPlaylistCreation() {
  ++qhLocalPlaylistGeneration; qhLocalPlaylistBusy=false;
  const button=$('#qh-local-playlist-create')||$('#qh-playlist-create-submit'); if(button) button.disabled=false;
  const result=$('#sync-playlist-result')||$('#qh-playlist-editor-result'); if(result) result.textContent='';
  const name=$('#sync-playlist-name')||$('#qh-playlist-name'); if(name) name.value='';
  const tracks=$('#sync-playlist-tracks'); if(tracks) tracks.value=''; qhResetPicker();
}
async function syncPlaylist() {
  if (!canPerformProtectedAction() || qhLocalPlaylistBusy) return;
  var nameInput = $('#sync-playlist-name') || $('#qh-playlist-name');
  var tracksInput = $('#sync-playlist-tracks');
  var resEl = $('#sync-playlist-result') || $('#qh-playlist-editor-result');

  var name = nameInput ? nameInput.value.trim() : '';
  var tracksText = tracksInput ? tracksInput.value.trim() : '';

  if (!name) {
    showToast(t('error.please_enter_name'),true,'error.please_enter_name');
    return;
  }

  var trackIds = tracksText
    ? tracksText.split('\n').map(function(s) { return s.trim(); }).filter(function(s) { return s.length > 0; })
    : [];

  const isUuid=typeof qhValidTrackId==='function'?qhValidTrackId:(id=>typeof id==='string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id));
  if(trackIds.some(id=>!isUuid(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  const generation=++qhLocalPlaylistGeneration; qhLocalPlaylistBusy=true;
  const button=$('#qh-local-playlist-create'); if(button) button.disabled=true;
  const current=()=>generation===qhLocalPlaylistGeneration && AuthSession.state==='authenticated';
  if (resEl) qhLocaleText(resEl,'common.loading');

  try {
    var created = typeof qhCreatePlaylistRecord==='function'
      ? await qhCreatePlaylistRecord(name, 'Created from track IDs')
      : (function(r){ return { response: r, playlist: r?.playlist || null, id: r?.id || r?.playlist?.id || null }; })(await MichiAPI.createPlaylist(name, 'Created from track IDs'));
    if (!current()) return;
    var plId = created.id;
    if (!isUuid(plId)) throw new Error('Playlist creation could not be confirmed; check the playlist collection before retrying.');
    var added = 0;
    var failures = [];

    for (var i = 0; i < trackIds.length; i++) {
      try {
        if (!current()) return;
        const reply=await MichiAPI.addPlaylistTrack(plId, trackIds[i]);
        if (!current()) return;
        if(reply?.status!=='ok'||!reply.playlist_track)throw Error('Unconfirmed track');
        added++;
      } catch (err) {
        if (!current()) return;
        failures.push({ track_id: trackIds[i] });
      }
    }

    if (failures.length === 0) {
      qhResultMarkup(resEl,'check','green','qh.legacy.playlist_created',{name,n:added});
      showToast(t('qh.legacy.playlist_created',{name,n:added}),false,'qh.legacy.playlist_created',{name,n:added});
    } else {
      const key=added>0?'qh.legacy.playlist_partial':'qh.legacy.playlist_none';
      qhResultMarkup(resEl,added>0?'warning':'error',added>0?'amber':'error',key,undefined,{counts:{added,failed:failures.length},ids:failures.map(f=>f.track_id)});
      showToast(t(key),true,key);
    }

    // Creation is confirmed even if tracks were rejected. Clear the original name to avoid creating a duplicate on retry.
    if (nameInput && nameInput.value.trim()===name) nameInput.value = '';
    if (tracksInput && failures.length === 0 && tracksInput.value.trim()===tracksText){tracksInput.value='';qhResetPicker();}
    loadPlaylists();
  } catch (e) {
    if (!current()) return;
    if (resEl) qhLocaleText(resEl,'qh.music.playlist_uncertain');
    showToast(t('qh.music.playlist_uncertain'),true,'qh.music.playlist_uncertain');
  } finally {
    if (current()) { qhLocalPlaylistBusy=false; if(button) button.disabled=false; }
  }
}

let qhHandoffBusy=false,qhHandoffSnapshot=null;
function qhReadBrowserHandoff(){
  const track=BrowserPlayback.currentTrack,audio=getAudio();
  if(ServerPlayback.outputTarget!=='browser'||!qhValidTrackId(track?.id)||State.currentTrack?.id!==track.id||!audio||!Number.isFinite(audio.currentTime)||audio.currentTime<0||audio.readyState<1||audio.ended)return null;
  try{if(new URL(audio.currentSrc||audio.src,window.location.href).href!==new URL(MichiAPI.streamUrl(track.id),window.location.href).href)return null;}catch(_){return null;}
  return {id:track.id,title:track.title||'—',position:Math.round(audio.currentTime*1000),playing:!audio.paused,src:audio.currentSrc||audio.src};
}
function qhFillHandoff(){
  if(!canPerformProtectedAction()||qhHandoffBusy)return;
  const snapshot=qhReadBrowserHandoff(),result=$('#qh-handoff-selection');qhHandoffSnapshot=snapshot;
  if(!snapshot){qhLinkMessage(result,'qh.handoff.none');return;}
  $('#handoff-track-id').value=snapshot.id;$('#handoff-position').value=String(snapshot.position);$('#handoff-playing').checked=snapshot.playing;
  if(result)qhLocaleValue(result,snapshot.title+' · '+fmtDur(snapshot.position));
}
function qhConfirmHandoff(){
  if(!canPerformProtectedAction()||qhHandoffBusy||qhOutputBusy)return;
  const selected=qhHandoffSnapshot,now=qhReadBrowserHandoff(),result=$('#qh-handoff-selection');
  if(!selected||!now||selected.id!==now.id||selected.src!==now.src||selected.playing!==now.playing){qhLinkMessage(result,'qh.handoff.changed');return;}
  if(now.playing&&!qhHandoffOutput){qhLinkMessage(result,'qh.output.required');return;}
  const epoch=qhLibraryEpoch,output=qhHandoffOutput;showModal(()=>t('qh.handoff.title'),()=>t('qh.handoff.help')+' '+selected.title,()=>t('qh.handoff.send'),()=>{
    if(qhLinkCurrent(epoch))return transferHandoff({selected,output});
  });
}
function qhHandoffSourceMatches(expected,actual){return !!expected&&!!actual&&expected.id===actual.id&&expected.src===actual.src&&expected.playing===actual.playing;}
async function transferHandoff(browserIntent=null) {
  if(!canPerformProtectedAction()||qhHandoffBusy||qhOutputBusy)return;
  const trackInput=$('#handoff-track-id'),posInput=$('#handoff-position'),playingInput=$('#handoff-playing'),resEl=$('#handoff-result'),curStateEl=$('#handoff-current-state');
  let trackId=trackInput?.value.trim()||'',posText=posInput?.value.trim()||'',posMs=/^\d+$/.test(posText)?Number(posText):NaN,playing=playingInput?.checked===true;
  if(browserIntent){const source=qhReadBrowserHandoff();if(!qhHandoffSourceMatches(browserIntent.selected,source)){qhLinkMessage($('#qh-handoff-selection'),'qh.handoff.changed');return;}trackId=source.id;posMs=source.position;playing=source.playing;}
  if(!Number.isSafeInteger(posMs)||posMs<0){showToast(t('qh.legacy.position'),true,'qh.legacy.position');return;}
  if(!qhValidTrackId(trackId)){showToast(t('error.please_enter_track_id'),true,'error.please_enter_track_id');return;}
  const epoch=qhLibraryEpoch,operation={},current=()=>qhLinkCurrent(epoch)&&qhHandoffBusy===operation;qhHandoffBusy=operation;
  const buttons=[$('#qh-handoff-send'),$('#qh-handoff-manual')].filter(Boolean);buttons.forEach(b=>b.disabled=true);
  if(resEl)qhLocaleText(resEl,'common.loading');if(curStateEl)qhLocaleValue(curStateEl,'');
  try{
    let output=null;
    if(playing){
      const expected=browserIntent?browserIntent.output:qhHandoffOutput;
      const raw=await MichiAPI.getPlaybackOutput();if(!current())return;output=qhOutputValue(raw);
      if(!output||(browserIntent&&(!expected||!qhOutputMatches(output,expected.kind,expected.id)))||(expected&&!qhOutputMatches(output,expected.kind,expected.id))){if(browserIntent)qhLinkMessage($('#qh-handoff-selection'),'qh.output.required');throw Error('Output unconfirmed');}
    }
    if(browserIntent){const latest=qhReadBrowserHandoff();if(!qhHandoffSourceMatches(browserIntent.selected,latest)){qhLinkMessage($('#qh-handoff-selection'),'qh.handoff.changed');if(resEl)qhLocaleText(resEl,'qh.room.unconfirmed');return;}posMs=latest.position;if(!Number.isSafeInteger(posMs)||posMs<0)throw Error('Invalid position');trackInput.value=trackId;posInput.value=String(posMs);playingInput.checked=playing;}
    if(!current())return;const startTime=Date.now();
    const receipt=await MichiAPI.handoff({track_id:trackId,position_ms:posMs,playing});if(!current())return;
    if(receipt?.status!=='handoff_accepted'||receipt.track_id!==trackId||typeof receipt.playing!=='boolean'||!Number.isSafeInteger(receipt.position_ms)||receipt.position_ms<0)throw Error('Unconfirmed handoff');
    let readback=null,trackConverged=false,stateConverged=false,fullConverged=false,observedPos=null;
    for(let attempt=0;attempt<5;attempt++){
      if(!current())return;readback=await MichiAPI.playbackState();if(!current())return;
      const ids=[readback?.track_id,readback?.current_track?.id,readback?.track?.id].filter(v=>v!=null);
      const curPlaying=readback?.playing;
      const coherent=typeof curPlaying==='boolean'&&(readback.is_playing===undefined||readback.is_playing===curPlaying)&&(readback.state===undefined||(curPlaying?readback.state==='playing':readback.state==='paused'));
      trackConverged=ids.length>0&&ids.every(id=>id===trackId);stateConverged=trackConverged&&coherent&&curPlaying===playing;
      observedPos=Number.isSafeInteger(readback?.position_ms)&&readback.position_ms>=0?readback.position_ms:null;
      const expected=playing?posMs+(Date.now()-startTime):posMs;
      if(stateConverged&&observedPos!==null&&Math.abs(observedPos-expected)<=(playing?2500:1000)){
        if(output){const after=qhOutputValue(await MichiAPI.getPlaybackOutput());if(!current())return;if(!qhOutputMatches(after,output.kind,output.id))throw Error('Output changed');}
        fullConverged=true;break;
      }
      if(attempt<4)await new Promise(resolve=>setTimeout(resolve,200));
    }
    if(!current())return;if(curStateEl)qhLocaleValue(curStateEl,JSON.stringify(readback,null,2));
    if(resEl){
      if(fullConverged){qhResultMarkup(resEl,'check','green','qh.legacy.handoff_full');showToast(t('qh.legacy.handoff_full'),false,'qh.legacy.handoff_full');}
      else if(stateConverged){qhResultMarkup(resEl,'warning','amber','qh.legacy.handoff_position',{observed:observedPos===null?'—':observedPos,requested:posMs});showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
      else if(trackConverged){qhResultMarkup(resEl,'warning','amber','qh.legacy.handoff_track');showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
      else{qhResultMarkup(resEl,'warning','amber','qh.legacy.handoff_pending');showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
    }
  }catch(_){if(current()){if(resEl)qhLocaleText(resEl,'qh.room.unconfirmed');showToast(t('common.error'),true,'common.error');}}
  finally{if(current()){qhHandoffBusy=false;buttons.forEach(b=>b.disabled=false);}}
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHandoffSession(){
  qhResetOutputSession();const handoffOutput=$('#qh-handoff-output');if(handoffOutput)qhLocaleValue(handoffOutput,'');
  qhHandoffBusy=false;qhHandoffSnapshot=null;const handoffPlaying=$('#handoff-playing');if(handoffPlaying)handoffPlaying.checked=false;for(const id of ['#qh-handoff-selection','#handoff-result','#handoff-current-state']){const el=$(id);if(el)qhLocaleValue(el,'');}
  for(const id of ['#handoff-track-id','#handoff-position']){const el=$(id);if(el)el.value=id.endsWith('position')?'0':'';}for(const id of ['#qh-handoff-send','#qh-handoff-manual']){const el=$(id);if(el)el.disabled=false;}
}

function startDevicePolling() {
  if(AuthSession.state!=='authenticated')return;
  const generation=AuthSession.generation;
  const current=()=>AuthSession.state==='authenticated'&&AuthSession.generation===generation;
  qhSessionPolls.start('devices',5000,current,()=>{
    const pane=$('#stab-devices');
    if(!pane||pane.classList.contains('hidden')||currentSection!=='settings'){stopDevicePolling();return;}
    if(!document.hidden)return discoverDevices(true);
  });
}
function stopDevicePolling() {
  qhSessionPolls.stop('devices');
  qhResetDevices();resetHomeTrust();
}
window.startDevicePolling = startDevicePolling;
window.stopDevicePolling = stopDevicePolling;


function formatRelativeTime(isoString) {
  if (!isoString) return '';
  const seconds=Math.floor((Date.now()-Date.parse(isoString))/1000);
  if(!Number.isFinite(seconds)||seconds<0)return '';
  const [amount,unit]=seconds<60?[0,'second']:seconds<3600?[Math.floor(seconds/60),'minute']:seconds<86400?[Math.floor(seconds/3600),'hour']:[Math.floor(seconds/86400),'day'];
  const locale=QH_LOCALES.has(_currentLang)?_currentLang:'en';
  return t('qh.diag.last_seen')+': '+new Intl.RelativeTimeFormat(locale,{numeric:'auto'}).format(-amount,unit);
}
window.formatRelativeTime = formatRelativeTime;


// WUI-K14: all receiver reads and actions belong to the current authenticated devices view.
let qhDevicesGeneration=0, qhDiscoveryFlight=null, qhRosterRead=0, qhDiagRead=0, qhDeviceWrite=null;
function qhDeviceIconClass(deviceType){
  const k=typeof deviceType==='string'?deviceType.trim().toLowerCase():'';
  if(k==='server')return 'ui-icon fluent-server';
  if(['mobile','phone','android','ios','tablet','handheld'].includes(k))return 'ui-icon fluent-phone';
  if(['desktop','pc','mac','macos','linux','windows','workstation'].includes(k))return 'ui-icon fluent-desktop';
  return 'ui-icon fluent-devices';
}
function qhDeviceContext(){return {epoch:qhLibraryEpoch,view:qhDevicesGeneration,section:currentSection};}
function qhDevicesCurrent(c){return qhLinkCurrent(c.epoch)&&c.view===qhDevicesGeneration&&(c.section==='michilink'?currentSection==='michilink'&&qhHomeAdmin():currentSection==='settings'&&!!$('#stab-devices')&&!$('#stab-devices').classList.contains('hidden'));}
function qhDeviceId(id){return typeof id==='string'&&id.length>0&&id.length<=512&&id.trim()===id&&id!=='.'&&id!=='..'&&!/[\u0000-\u001f\u007f]/.test(id);}
function qhDeviceRows(raw,key){if(!Array.isArray(raw?.[key])||raw[key].some(x=>!x||typeof x!=='object'||Array.isArray(x)))throw Error('Invalid '+key);return raw[key];}
function qhUniqueDevice(rows,key,id){if(!qhDeviceId(id))return null;const matches=rows.filter(x=>x?.[key]===id);return matches.length===1?matches[0]:null;}
function qhDeviceEligible(d){return qhRoomEligible(d)&&d.presence==='verified_online'&&d.qualification==='qualified';}
function qhDeviceAuthEligible(d){return d?.authenticated===false&&d.revoked===false&&d.presence==='verified_online'&&typeof d.qualification==='string'&&!!d.qualification&&d.qualification!=='identity_mismatch';}
function qhResetDevices(){++qhDevicesGeneration;++qhRosterRead;++qhDiagRead;closeReceiverDiagnosticsModal();for(const id of ['#discover-result','#home-roster-list','#devices-last-updated']){const el=$(id);if(el){el.textContent='';delete el.dataset.cardsFingerprint;el.removeAttribute('aria-busy');}}const badge=$('#discovery-status-badge'),label=$('#discovery-status-text');if(badge)badge.className='discovery-status-badge discovery-status-badge--unavailable';if(label)qhLocaleText(label,'qh.trust.unknown');}
async function qhDeviceMutation(context,work){
  if(!qhDevicesCurrent(context)||qhDeviceWrite)return;
  const token={};qhDeviceWrite=token;const current=()=>qhDevicesCurrent(context)&&qhDeviceWrite===token;
  try{const message=await work(current);if(current())showToast(t(message||'qh.room.unconfirmed'),!message||message==='qh.room.unconfirmed',message||'qh.room.unconfirmed');}
  catch(_){if(current())showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
  finally{try{if(current()){if(qhDiscoveryFlight)await qhDiscoveryFlight.promise;if(current()){if(context.section==='michilink')await refreshHomeRoster();else await discoverDevices(true);}}}finally{if(qhDeviceWrite===token)qhDeviceWrite=null;}}
}
async function discoverDevices(silent) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!canPerformProtectedAction())return;
  if(qhDiscoveryFlight){const old=qhDiscoveryFlight;if(old.context.epoch===context.epoch&&old.context.view===context.view)return old.promise;await old.promise;if(qhDevicesCurrent(context))return discoverDevices(silent);return;}
  const flight={context};qhDiscoveryFlight=flight;
  flight.promise=qhDiscoverDevices(silent,context).finally(()=>{if(qhDiscoveryFlight===flight)qhDiscoveryFlight=null;});return flight.promise;
}
function qhDiscoveryState(d){
  if(!d||typeof d.active!=='boolean'||typeof d.degraded!=='boolean'||typeof d.whisker_listening!=='boolean'||!Number.isSafeInteger(d.interfaces_joined)||d.interfaces_joined<0)return 'unknown';
  if(d.degraded||!d.active||!d.whisker_listening||d.interfaces_joined===0)return 'degraded';
  return 'active';
}
function qhRegistryKnown(d){return typeof d?.paired==='boolean'&&typeof d.authenticated==='boolean'&&typeof d.revoked==='boolean';}
function qhReceiverPresence(d){if(d?.qualification==='identity_mismatch')return 'conflict';return ['verified_online','provisional_mdns','degraded','offline'].includes(d?.presence)?d.presence:'unknown';}
function qhReceiverTrust(d){return d?.revoked===true?'revoked':!qhRegistryKnown(d)?'unknown':d.authenticated===true?'authenticated':'unauthenticated';}
function qhDeviceText(value){return typeof value==='string'&&value.trim()?value:'—';}
function qhDeviceEndpoint(value){try{const url=new URL(value);return ['http:','https:'].includes(url.protocol)&&url.host?url.protocol+'//'+url.host:'—';}catch(_){return '—';}}
function qhDeviceBool(value){return typeof value==='boolean'?t(value?'qh.maint.yes':'qh.maint.no'):t('qh.link.device.unknown');}
function qhDeviceNode(tag,cls,text){const el=document.createElement(tag);if(cls)el.className=cls;if(text!==undefined)qhLocaleValue(el,text);return el;}
function qhDeviceButton(label,action,key,context,cls='btn btn-ghost'){
  const b=qhDeviceNode('button',cls,qhLocaleKey(label));b.type='button';b.dataset.qhDeviceFocus=key;if(key==='refresh')b.dataset.qhAction='receivers.discover';
  b.addEventListener('click',()=>{if(b.isConnected&&qhDevicesCurrent(context)&&!b.disabled)action();});return b;
}
function qhDiscoveryBadge(state){const badge=$('#discovery-status-badge'),label=$('#discovery-status-text');if(badge)badge.className='discovery-status-badge discovery-status-badge--'+(state==='unknown'?'unavailable':state);if(label)qhLocaleText(label,'qh.discovery.'+state);}
function qhDiscoveryCards(box,rows,context,state){
  const fingerprint=JSON.stringify([rows.map(d=>[d.receiver_id,d.name,d.device_type,d.qualification,d.presence,d.paired,d.authenticated,d.revoked,d.michi_id,qhDeviceEndpoint(d.base_url||d.host),d.last_seen]),state,document.documentElement.lang]);if(box.dataset.cardsFingerprint===fingerprint)return;
  const focused=box.contains(document.activeElement)?document.activeElement?.dataset?.qhDeviceFocus:null;
  const expanded=new Set(Array.from(box.querySelectorAll('details[open]')).map(e=>e.dataset.receiverId));
  const fragment=document.createDocumentFragment();
  if(!rows.length){fragment.append(qhDeviceNode('p','panel-result',qhLocaleKey(state==='active'?'qh.discovery.empty':'qh.discovery.incomplete')));}
  const wrap=qhDeviceNode('div','qh-device-list');wrap.id='devices-container';
  for(const d of rows){
    const id=d.receiver_id,presence=qhReceiverPresence(d),trust=qhReceiverTrust(d),registered=qhRegistryKnown(d);
    const card=qhDeviceNode('article','device-card qh-discovery-card');card.dataset.stableId=id;
    const info=qhDeviceNode('div','qh-device-info'),header=qhDeviceNode('div','device-card__header');const icon=qhDeviceNode('span',qhDeviceIconClass(d.device_type));icon.setAttribute('aria-hidden','true');header.append(icon,qhDeviceNode('strong','device-card__title',qhDeviceText(d.name)));
    const severity=presence==='conflict'?'danger':presence==='verified_online'?'verified':presence==='provisional_mdns'?'provisional':presence==='degraded'?'warning':'offline';
    const presenceKey=presence==='verified_online'?'qh.room.present':presence==='unknown'?'qh.link.device.unknown':'qh.discovery.'+presence;
    const trustKey=trust==='revoked'?'qh.link.device.revoked':trust==='authenticated'?'qh.device.authenticated':trust==='unauthenticated'?'qh.discovery.unauthenticated':'qh.link.device.unknown';
    info.append(header,qhDeviceNode('span','device-badge device-badge--'+severity,qhLocaleKey(presenceKey)),qhDeviceNode('p','device-card__meta',qhLocaleKey(trustKey)));
    const details=qhDeviceNode('details','qh-link-details');details.dataset.receiverId=id;details.open=expanded.has(id);const summary=qhDeviceNode('summary','',qhLocaleKey('qh.link.details'));summary.dataset.qhDeviceFocus=JSON.stringify([id,'details']);details.append(summary,qhDeviceNode('p','panel-mono',id),qhDeviceNode('p','panel-mono',qhDeviceText(d.device_type)),qhDeviceNode('p','panel-mono',qhDeviceText(d.qualification)),qhDeviceNode('p','panel-mono',qhDeviceEndpoint(d.base_url||d.host)),qhDeviceNode('p','panel-mono',()=>qhDiagDate(d.last_seen)));info.append(details);
    const actions=qhDeviceNode('div','device-card__actions');const button=(key,label,fn,cls)=>actions.append(qhDeviceButton(label,fn,JSON.stringify([id,key]),context,cls));
    // Scent-only observations have no authoritative registry trust flags. Do not offer registry mutations.
    if(registered){
      if(qhDeviceEligible(d))button('output','qh.discovery.use_output',()=>selectOutputTarget('receiver',id),'btn btn-primary action-use-output');
      if(qhDeviceAuthEligible(d))button('auth','qh.device.authenticate',()=>authenticateReceiver(id),'btn btn-primary action-auth-device');
      button('diag','qh.discovery.diagnostics',()=>openReceiverDiagnostics(id),'btn btn-ghost action-diagnostics');
      if(trust==='authenticated'&&presence!=='conflict'&&qhDeviceId(d.michi_id))button('revoke','qh.link.revoke',()=>revokeDevicePrompt(d.michi_id),'btn btn-ghost action-revoke-device');
      button('forget','qh.device.forget',()=>unpairReceiver(id),'btn btn-ghost action-forget');
    }else{info.append(qhDeviceNode('p','device-card__meta',qhLocaleKey('qh.discovery.observation_only')));}
    card.append(info,actions);wrap.append(card);
  }
  fragment.append(wrap,qhDeviceButton('common.retry',()=>discoverDevices(false),'refresh',context));box.replaceChildren(fragment);box.dataset.cardsFingerprint=fingerprint;
  if(focused){const target=Array.from(box.querySelectorAll('[data-qh-device-focus]')).find(e=>e.dataset.qhDeviceFocus===focused&&!e.disabled);(target||box.querySelector('[data-qh-device-focus="refresh"]'))?.focus();}
}
async function qhDiscoverDevices(silent,context){
  const current=()=>qhDevicesCurrent(context),box=$('#discover-result'),updated=$('#devices-last-updated');
  if(!current())return;if(box){box.setAttribute('aria-busy','true');if(!box.dataset.cardsFingerprint&&!box.querySelector('.device-card'))qhLocaleText(box,'common.loading');}
  // These reads are independent of discovery; a failure must not erase the other evidence.
  const other=Promise.allSettled([loadHomeTrustInfo(),refreshHomeRoster()]);
  try{
    const raw=await MichiAPI.discoverDevices();if(!current())return;
    const rows=qhDeviceRows(raw,'receivers');const ids=new Set();for(const d of rows){if(!qhDeviceId(d.receiver_id)||ids.has(d.receiver_id))throw Error('Ambiguous receiver identity');ids.add(d.receiver_id);}
    const state=qhDiscoveryState(raw.discovery);qhDiscoveryBadge(state);if(updated){const at=new Date();qhLocaleBind(updated,'textContent',()=>t('qh.maint.last_checked')+': '+at.toLocaleTimeString(document.documentElement?.lang||'en'));}
    if(box)qhDiscoveryCards(box,rows,context,state);
  }catch(_){if(current()){qhDiscoveryBadge('unknown');if(updated)updated.textContent='';if(box){delete box.dataset.cardsFingerprint;box.replaceChildren(qhDeviceNode('p','panel-result',qhLocaleKey('common.error')),qhDeviceButton('common.retry',()=>discoverDevices(false),'refresh',context));}if(!silent)showToast(t('common.error'),true,'common.error');}}
  finally{if(current()&&box)box.setAttribute('aria-busy','false');await other;}
}
window.discoverDevices = discoverDevices;

async function qhReadReceiver(id){const r=await MichiAPI.request('/api/v1/receivers/'+encodeURIComponent(id));if(r?.receiver_id!==id)throw Error('Receiver identity mismatch');return r;}
async function unpairReceiver(receiverId) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!qhDeviceId(receiverId)||qhDeviceWrite)return;
  showModal(()=>t('qh.device.forget'),()=>t('qh.device.forget_help')+' '+receiverId,()=>t('qh.device.forget'),()=>qhDeviceMutation(context,async current=>{
    await qhReadReceiver(receiverId);if(!current())return;
    const receipt=await MichiAPI.request('/api/v1/receivers/'+encodeURIComponent(receiverId),{method:'DELETE'});if(!current()||receipt?.status!=='unpaired'||receipt.receiver_id!==receiverId)return 'qh.room.unconfirmed';
    const rows=qhDeviceRows(await MichiAPI.receivers(),'receivers');return rows.some(r=>r.receiver_id===receiverId)?'qh.room.unconfirmed':'qh.device.forgotten';
  }));
}
window.unpairReceiver = unpairReceiver;
window.forgetReceiver = unpairReceiver;

async function selectOutputTarget(type,id) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||type!=='receiver'||!qhDeviceId(id)||qhDeviceWrite||qhOutputBusy)return;
  const token={};qhDeviceWrite=token;
  try{const r=await qhReadReceiver(id);if(!qhDevicesCurrent(context)||qhDeviceWrite!==token)return;if(!qhDeviceEligible(r)){showToast(t('qh.room.selection_changed'),true,'qh.room.selection_changed');return;}await selectServerOutputTarget('receiver',id,r.name||id);}
  catch(_){if(qhDevicesCurrent(context))showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
  finally{if(qhDeviceWrite===token)qhDeviceWrite=null;}
}
window.selectOutputTarget = selectOutputTarget;

async function authenticateReceiver(id) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!canPerformProtectedAction()||!qhDeviceId(id))return;
  return qhDeviceMutation(context,async current=>{const before=await qhReadReceiver(id);if(!current()||!qhDeviceAuthEligible(before))return 'qh.room.unconfirmed';
    const receipt=await MichiAPI.authReceiver(id);if(!current()||receipt?.status!=='authenticated'||receipt.receiver?.id!==id||receipt.receiver.authenticated!==true||receipt.receiver.revoked!==false)return 'qh.room.unconfirmed';
    const after=await qhReadReceiver(id);return after.authenticated===true&&after.revoked===false&&qhDeviceId(after.michi_id)&&after.michi_id===receipt.receiver.michi_id&&(!before.michi_id||before.michi_id===after.michi_id)?'qh.device.authenticated':'qh.room.unconfirmed';});
}
window.authenticateReceiver = authenticateReceiver;

async function revokeDevicePrompt(michiId) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!canPerformProtectedAction()||!qhDeviceId(michiId)||qhDeviceWrite)return;
  showModal(()=>t('qh.link.revoke'),()=>t('qh.device.revoke_help')+' '+michiId,()=>t('qh.link.revoke'),()=>qhDeviceMutation(context,async current=>{
    const roster=qhDeviceRows(await MichiAPI.homeRoster(),'devices');if(!current())return;const member=qhUniqueDevice(roster,'device_michi_id',michiId);if(!member||member.device_type==='server'||(member.authenticated!==true&&member.membership_status!=='enrolled')||member.revoked!==false)return 'qh.room.unconfirmed';
    const receipt=await MichiAPI.homeRevoke(michiId,'Revoked by user via Web UI');if(!current()||receipt?.status!=='revoked'||receipt.revocation?.revoked_device_michi_id!==michiId)return 'qh.room.unconfirmed';
    const revocations=qhDeviceRows(await MichiAPI.homeRevocations(),'revocations');return revocations.some(r=>r.revoked_device_michi_id===michiId)?'qh.device.revoked_local':'qh.room.unconfirmed';
  }));
}
window.revokeDevicePrompt = revokeDevicePrompt;

let qhDiagFocus=null;
function qhDiagTasks(rows,receiver){
  return rows.filter(task=>task.receiver_id===receiver.receiver_id&&(!qhDeviceId(task.receiver_michi_id)||!qhDeviceId(receiver.michi_id)||task.receiver_michi_id===receiver.michi_id));
}
function qhDiagDate(value){if(typeof value!=='string'||!Number.isFinite(Date.parse(value)))return '—';return fmtDate(value);}
function qhDiagNumber(value,unit=''){return Number.isSafeInteger(value)&&value>=0?String(value)+unit:'—';}
const QH_DIAG_LABELS={receiver_id:'qh.diag.receiver_id',michi_id:'qh.diag.michi_id',device_type:'qh.diag.device_type',presence:'qh.diag.presence',last_seen:'qh.diag.last_seen',endpoint:'qh.diag.endpoint',michi_home_id:'qh.legacy.home_id',authority_supported:'qh.diag.authority',paired:'qh.diag.paired',authenticated:'qh.device.authenticated',revoked:'qh.link.device.revoked',qualification:'qh.diag.qualification',max_sample_rate:'qh.ui.sample_rate',max_bit_depth:'qh.ui.bit_depth',supported_codecs:'qh.diag.codecs',session_active:'qh.diag.session',revocation_id:'qh.diag.revocation_id',attempt_count:'qh.diag.attempts',last_attempt_at:'qh.diag.last_attempt',acknowledged_at:'qh.diag.ack_at'};
function qhDiagLabel(label){return qhEnumKey(label,QH_DIAG_LABELS);}
function qhDiagSection(title,pairs){const panel=qhDeviceNode('section','panel qh-diag-panel');panel.append(qhDeviceNode('h4','',title));for(const [label,value] of pairs){const row=qhDeviceNode('div','panel-row');row.append(qhDeviceNode('span','panel-label',qhLocaleKey(qhDiagLabel(label))),qhDeviceNode('span','panel-mono',value));panel.append(row);}return panel;}
async function openReceiverDiagnostics(receiverId){
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!qhDeviceId(receiverId))return;
  const read=++qhDiagRead,current=()=>qhDevicesCurrent(context)&&read===qhDiagRead;
  const overlay=$('#receiver-diagnostics-modal'),body=$('#rd-modal-body');if(!overlay||!body)return;
  if(overlay.classList.contains('hidden'))qhDiagFocus=document.activeElement;overlay.classList.remove('hidden');overlay.setAttribute('role','dialog');overlay.setAttribute('aria-modal','true');qhLocaleBind(overlay,'aria-label',()=>t('qh.discovery.diagnostics'));qhLocaleText(body,'common.loading');body.setAttribute('aria-busy','true');overlay.querySelector('button')?.focus();
  try{
    const [receiver,outbox]=await Promise.allSettled([qhReadReceiver(receiverId),MichiAPI.homeOutbox()]);if(!current())return;
    if(receiver.status!=='fulfilled')throw Error('Receiver unavailable');const rec=receiver.value;
    let tasks=null;try{if(outbox.status==='fulfilled')tasks=qhDiagTasks(qhDeviceRows(outbox.value,'outbox'),rec);}catch(_){}
    const trust=qhReceiverTrust(rec),presence=qhReceiverPresence(rec),fragment=document.createDocumentFragment();
    fragment.append(qhDiagSection(qhDeviceText(rec.name),[['receiver_id',receiverId],['michi_id',qhDeviceText(rec.michi_id)],['device_type',qhDeviceText(rec.device_type)],['presence',qhLocaleKey(presence==='verified_online'?'qh.room.present':presence==='unknown'?'qh.link.device.unknown':'qh.discovery.'+presence)],['last_seen',()=>qhDiagDate(rec.last_seen)],['endpoint',qhDeviceEndpoint(rec.base_url||rec.host)]]));
    fragment.append(qhDiagSection(qhLocaleKey('qh.link.details'),[['michi_home_id',qhDeviceText(rec.michi_home_id)],['authority_supported',()=>qhDeviceBool(rec.authority_supported)],['paired',()=>qhDeviceBool(rec.paired)],['authenticated',()=>qhDeviceBool(rec.authenticated)],['revoked',()=>qhDeviceBool(rec.revoked)]]));
    fragment.append(qhDiagSection(qhLocaleKey('qh.link.details'),[['qualification',qhDeviceText(rec.qualification)],['max_sample_rate',qhDiagNumber(rec.max_sample_rate,' Hz')],['max_bit_depth',qhDiagNumber(rec.max_bit_depth,' bit')],['supported_codecs',Array.isArray(rec.supported_codecs)&&rec.supported_codecs.every(x=>typeof x==='string')?rec.supported_codecs.join(', ')||'—':'—'],['session_active',()=>qhDeviceBool(rec.session_active)]]));
    const delivery=qhDeviceNode('section','panel qh-diag-panel');delivery.append(qhDeviceNode('h4','',qhLocaleKey('qh.device.delivery')));const retry=new Set();
    if(tasks===null||tasks.length===0)delivery.append(qhDeviceNode('p','panel-result',qhLocaleKey(tasks===null?'qh.device.outbox_unknown':'qh.device.delivery_empty')));
    else for(const task of tasks){const state=['acknowledged','failed','pending'].includes(task.status)?task.status:'unknown';delivery.append(qhDiagSection(qhLocaleKey('qh.device.delivery_'+state),[['revocation_id',qhDeviceText(task.revocation_id)],['attempt_count',qhDiagNumber(task.attempt_count)],['last_attempt_at',()=>qhDiagDate(task.last_attempt_at)],['acknowledged_at',()=>qhDiagDate(task.acknowledged_at)]]));if(state==='failed'&&qhDeviceId(task.revocation_id)&&!retry.has(task.revocation_id)){retry.add(task.revocation_id);delivery.append(qhDeviceButton('qh.device.retry_group',()=>{if(current()){closeReceiverDiagnosticsModal();qhRetryDelivery(task.revocation_id);}},JSON.stringify(['retry',task.revocation_id]),context));}}
    fragment.append(delivery);if(qhDeviceAuthEligible(rec))fragment.append(qhDeviceButton('qh.device.authenticate',()=>{if(current()){closeReceiverDiagnosticsModal();authenticateReceiver(receiverId);}},'auth',context,'btn btn-primary'));
    body.replaceChildren(fragment);
  }catch(_){if(current())body.replaceChildren(qhDeviceNode('p','panel-result',qhLocaleKey('common.error')),qhDeviceButton('common.retry',()=>openReceiverDiagnostics(receiverId),'retry',context));}
  finally{if(current())body.setAttribute('aria-busy','false');}
}
window.openReceiverDiagnostics = openReceiverDiagnostics;

function closeReceiverDiagnosticsModal() {
  ++qhDiagRead;const body=$('#rd-modal-body');if(body){body.textContent='';body.removeAttribute('aria-busy');}
  var overlay = $('#receiver-diagnostics-modal');
  if (overlay) overlay.classList.add('hidden');
  if(qhDiagFocus?.isConnected)qhDiagFocus.focus();qhDiagFocus=null;
}
window.closeReceiverDiagnosticsModal = closeReceiverDiagnosticsModal;
document.addEventListener('keydown',e=>{const modal=$('#receiver-diagnostics-modal');if(!modal||modal.classList.contains('hidden'))return;if(e.key==='Escape'){e.preventDefault();e.stopImmediatePropagation();closeReceiverDiagnosticsModal();return;}if(e.key!=='Tab')return;const items=Array.from(modal.querySelectorAll('button:not([disabled]), summary, a[href], input:not([disabled])')).filter(x=>x.getClientRects().length);if(!items.length)return;const first=items[0],last=items.at(-1);if(!items.includes(document.activeElement)||(e.shiftKey&&document.activeElement===first)||(!e.shiftKey&&document.activeElement===last)){e.preventDefault();e.stopImmediatePropagation();(e.shiftKey?last:first).focus();}},true);

let qhTrustGeneration = 0;
function classifyHomeTrust(info) {
  if (info?.trust_state === 'recovery_required') return 'recovery';
  if (info?.trust_state === 'degraded') return 'degraded';
  if (info?.trust_state === 'ready' && typeof info.home_id === 'string' && info.home_id.trim() &&
      typeof info.root_authority_public_key === 'string' && info.root_authority_public_key.trim()) return 'ready';
  return 'unknown';
}
function resetHomeTrust() {
  ++qhTrustGeneration;
  const badge = $('#home-trust-badge');
  if (badge) { badge.className='badge disabled'; qhLocaleText(badge,'qh.trust.unknown'); }
  ['#home-id-val','#home-root-pk-val','#home-server-role-val'].forEach(id=>{ const el=$(id); if(el) el.textContent='—'; });
}
async function loadHomeTrustInfo() {
  if (AuthSession.state !== 'authenticated') return;
  resetHomeTrust(); const generation = qhTrustGeneration;
  const badge = $('#home-trust-badge');
  if (badge) qhLocaleText(badge,'qh.trust.checking');
  const current=()=>generation===qhTrustGeneration && AuthSession.state==='authenticated';
  try {
    const info=await MichiAPI.homeInfo(); if (!current()) return;
    const state=classifyHomeTrust(info);
    const hid=$('#home-id-val'), pk=$('#home-root-pk-val'), role=$('#home-server-role-val');
    if (hid) hid.textContent=typeof info?.home_id==='string'?info.home_id:'—';
    if (pk) pk.textContent=typeof info?.root_authority_public_key==='string'?info.root_authority_public_key:'—';
    if (role) role.textContent=Array.isArray(info?.server_membership?.roles)?info.server_membership.roles.filter(r=>typeof r==='string').join(', ')||'—':'—';
    if (badge) { badge.className='badge '+({ready:'stable',degraded:'warning',recovery:'error',unknown:'disabled'}[state]); qhLocaleText(badge,'qh.trust.'+state); }
  } catch (_) { if(current()) resetHomeTrust(); }
}
window.loadHomeTrustInfo = loadHomeTrustInfo;

function qhRetryDelivery(id){
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||(id!==null&&!qhDeviceId(id))||qhDeviceWrite)return;
  showModal(()=>t('qh.device.retry'),()=>t(id===null?'qh.device.retry_all_help':'qh.device.retry_group_help')+(id===null?'':' '+id),()=>t('qh.device.retry'),()=>qhDeviceMutation(context,async current=>{const tasks=qhDeviceRows(await MichiAPI.homeOutbox(),'outbox');if(!current()||!tasks.some(o=>(id===null||o.revocation_id===id)&&o.status==='failed'))return 'qh.room.unconfirmed';
    const receipt=await MichiAPI.homeRetryOutbox(id);return receipt?.status==='scheduled'&&Number.isSafeInteger(receipt.retried_count)&&receipt.retried_count>0?'qh.device.retry_scheduled':'qh.room.unconfirmed';}));
}
function qhRosterNode(tag,cls,text){const el=document.createElement(tag);if(cls)el.className=cls;if(text!==undefined)qhLocaleValue(el,text);return el;}
function qhRosterAction(text,fn,key){const b=qhRosterNode('button','btn btn-ghost',text);b.type='button';if(key){b.dataset.qhRosterKey=key;if(key.startsWith('revoke:')){b.className+=' action-revoke-device';b.dataset.michiId=key.slice(7);}else if(key.startsWith('retry:')){b.className+=' action-retry-outbox';if(key!=='retry:all')b.dataset.revocationId=key.slice(6);}}b.addEventListener('click',()=>{if(b.isConnected)fn();});return b;}
async function refreshHomeRoster() {
  const context=qhDeviceContext(),read=++qhRosterRead,current=()=>qhDevicesCurrent(context)&&read===qhRosterRead;
  const listEl=$(context.section==='michilink'?'#michilink-home-roster-list':'#home-roster-list');if(!listEl||!current())return;
  listEl.setAttribute('aria-busy','true');
  try{
    const devices=qhDeviceRows(await MichiAPI.homeRoster(),'devices');if(!current())return;
    const revocations=qhDeviceRows(await MichiAPI.homeRevocations(),'revocations');if(!current())return;
    const revokedIds=new Set(revocations.map(r=>r.revoked_device_michi_id).filter(qhDeviceId));
    let outbox=null;try{outbox=qhDeviceRows(await MichiAPI.homeOutbox(),'outbox');}catch(_){}if(!current())return;
    const openDetails=new Set(Array.from(listEl.querySelectorAll('[data-qh-roster-detail]')).filter(el=>el.open).map(el=>el.dataset.qhRosterDetail));
    const fragment=document.createDocumentFragment();
    const serverMid=(typeof State!=='undefined'&&State?.serverInfo?.michi_id)?State.serverInfo.michi_id:null;
    const isLocalServer=d=>Boolean(d&&((serverMid&&d.device_michi_id===serverMid)||d.device_type==='server'));
    const externalDevices=devices.filter(d=>!isLocalServer(d));
    const activeExternalCount=externalDevices.filter(d=>d&&d.revoked===false&&!revokedIds.has(d.device_michi_id)&&(d.authenticated===true||d.membership_status==='enrolled')).length;
    if(typeof qhUpdateLinkStepper==='function')qhUpdateLinkStepper({activeCount:activeExternalCount});
    if(listEl.dataset){listEl.dataset.qhTotalCount=String(devices.length);listEl.dataset.qhExternalCount=String(externalDevices.length);}
    if(outbox===null)fragment.append(qhRosterNode('p','panel-result',qhLocaleKey('qh.device.outbox_unknown')));
    if(!devices.length)fragment.append(qhRosterNode('p','panel-result',qhLocaleKey('qh.device.roster_empty')));
    const orderedDevices=[...externalDevices,...devices.filter(isLocalServer)];
    const nameCounts=new Map();
    for(const d of orderedDevices){
      const key=String(d.name||d.receiver_id||'').trim().toLowerCase();
      if(key)nameCounts.set(key,(nameCounts.get(key)||0)+1);
    }
    for(const d of orderedDevices){
      const mid=d.device_michi_id,unique=qhUniqueDevice(devices,'device_michi_id',mid)===d;
      const localSrv=isLocalServer(d);
      const revoked=d.revoked===true||revokedIds.has(mid),trusted=d.authenticated===true&&d.revoked===false&&!revoked,authorized=d.membership_status==='enrolled'&&d.revoked===false&&!revoked;
      const card=qhRosterNode('article','device-card qh-roster-card');
      if(localSrv)card.setAttribute('data-qh-local-server','true');
      const info=qhRosterNode('div','qh-roster-info');
      const header=qhRosterNode('div','qh-roster-header');
      const icon=qhRosterNode('span',qhDeviceIconClass(localSrv?'server':d.device_type));
      icon.setAttribute('aria-hidden','true');
      const displayName=d.name||d.receiver_id||'—';
      const name=qhRosterNode('strong','device-card__title',displayName);
      header.append(icon,name);
      const dupKey=String(d.name||d.receiver_id||'').trim().toLowerCase();
      if(dupKey&&(nameCounts.get(dupKey)||0)>1&&qhDeviceId(mid)){
        const tag=document.createElement('span');
        tag.className='qh-device-id-chip';
        tag.textContent='id#'+String(mid).slice(0,8);
        header.append(tag);
      }
      const badges=qhRosterNode('div','qh-roster-badges');
      badges.append(qhRosterNode('span','device-badge '+(revoked?'device-badge--danger':trusted?'device-badge--verified':'device-badge--warning'),qhLocaleKey(revoked?'qh.link.device.revoked':trusted?'qh.device.authenticated':authorized?'qh.compat.authorized':'qh.link.device.unknown')));
      if(['online','offline','revoked'].includes(d.presence_state))badges.append(qhRosterNode('span','device-badge device-badge--muted',qhLocaleKey(d.presence_state==='online'?'qh.legacy.online':d.presence_state==='offline'?'qh.legacy.offline':'qh.link.device.revoked')));
      const detail=qhRosterNode('details','qh-link-details'),summary=qhRosterNode('summary','',qhLocaleKey('qh.link.details'));if(unique){detail.dataset.qhRosterDetail=mid;detail.open=openDetails.has(mid);summary.dataset.qhRosterKey='detail:'+mid;}detail.append(summary,qhRosterNode('div','panel-mono',qhDeviceId(mid)?mid:'—'));
      info.append(header,badges,detail);
      card.append(info);
      if(unique&&(trusted||authorized)&&!localSrv)card.append(qhRosterAction(qhLocaleKey('qh.link.revoke'),()=>revokeDevicePrompt(mid),'revoke:'+mid));
      fragment.append(card);
    }
    if(devices.length&&!externalDevices.length){
      fragment.append(qhRosterNode('p','panel-result qh-external-empty',qhLocaleKey('empty.no_devices')));
    }
    // Delivery is independent of roster membership; a task is not proof of remote revocation.
    if(outbox!==null){
      if(!outbox.length){
        const deliveryDetails=qhRosterNode('details','qh-link-details qh-revocation-summary');
        deliveryDetails.dataset.qhRosterDetail='outbox:empty';
        deliveryDetails.open=openDetails.has('outbox:empty');
        deliveryDetails.append(qhRosterNode('summary','',qhLocaleKey('qh.device.delivery')),qhRosterNode('p','panel-result',qhLocaleKey('qh.device.delivery_empty')));
        fragment.append(deliveryDetails);
      }else{
        fragment.append(qhRosterNode('h4','',qhLocaleKey('qh.device.delivery')));
        const retryIds=new Set();if(outbox.some(o=>o.status==='failed'))fragment.append(qhRosterAction(qhLocaleKey('qh.device.retry_all'),()=>qhRetryDelivery(null),'retry:all'));
        for(const task of outbox){
          const card=qhRosterNode('article','device-card qh-roster-card'),copy=qhRosterNode('div','qh-roster-info');
          copy.append(qhRosterNode('strong','',task.receiver_michi_id||task.receiver_id||'—'),qhRosterNode('span','panel-mono',qhDeviceId(task.revocation_id)?task.revocation_id:'—'));
          const status=['acknowledged','failed','pending'].includes(task.status)?task.status:'unknown';
          copy.append(qhRosterNode('span','device-badge '+(status==='failed'?'device-badge--danger':status==='acknowledged'?'device-badge--verified':'device-badge--warning'),qhLocaleKey('qh.device.delivery_'+status)));
          card.append(copy);
          if(status==='failed'&&qhDeviceId(task.revocation_id)&&!retryIds.has(task.revocation_id)){retryIds.add(task.revocation_id);card.append(qhRosterAction(qhLocaleKey('qh.device.retry_group'),()=>qhRetryDelivery(task.revocation_id),'retry:'+task.revocation_id));}
          fragment.append(card);
        }
      }
    }
    // Preserve focus when the same action is still present; no destructive action auto-focus.
    const focused=document.activeElement,key=listEl.contains(focused)?focused?.dataset?.qhRosterKey:null;
    listEl.replaceChildren(fragment);
    if(key){const same=Array.from(listEl.querySelectorAll('[data-qh-roster-key]')).find(b=>b.dataset.qhRosterKey===key);if(same)same.focus();}
  }catch(_){if(current()){listEl.replaceChildren(qhLocaleNode('p','panel-result','common.error'));listEl.append(qhRosterAction(qhLocaleKey('common.retry'),refreshHomeRoster));}}
  finally{if(current())listEl.setAttribute('aria-busy','false');}
}
window.refreshHomeRoster = refreshHomeRoster;

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetDiscoverySession(){
  qhResetUpload();stopDevicePolling();qhDiscoveryFlight=null;qhDeviceWrite=null;
}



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

// WUI-K11: a single static, non-secret index over existing settings destinations.
const QH_FIND_TABS = ["overview", "general", "library", "streaming", "devices", "integrations", "maintenance", "advanced"];
const QH_FIND_ITEMS = [
  {
    "tab": "general",
    "selector": "#lang-select",
    "title": "qh.field.language",
    "help": "qh.help.language",
    "key": "language",
    "aliases": "UI language Idioma translation traduccion castellano español idioma"
  },
  {
    "tab": "general",
    "selector": ".theme-options",
    "title": "qh.field.theme",
    "help": "qh.help.theme",
    "key": "theme",
    "aliases": "Appearance Apariencia dark light night day tema oscuro claro noche"
  },
  {
    "tab": "general",
    "selector": "#settings-cover-art",
    "title": "qh.field.cover_art_enabled",
    "help": "qh.help.cover_art_enabled",
    "key": "cover_art_enabled",
    "aliases": "Album artwork Carátulas cover portada album image imagen"
  },
  {
    "tab": "general",
    "selector": "#settings-sidebar-collapsed",
    "title": "qh.field.sidebar_collapsed",
    "help": "qh.help.sidebar_collapsed",
    "key": "sidebar_collapsed",
    "aliases": "Sidebar at startup Barra lateral al abrir compact collapse navigation menu compacto menú"
  },
  {
    "tab": "streaming",
    "selector": "#settings-stream-profile",
    "title": "qh.field.stream_profile",
    "help": "qh.help.stream_profile",
    "key": "stream_profile",
    "aliases": "Playback quality Calidad de reproducción flac mp3 opus lossless hi res sin perdida sonido audio calidad"
  },
  {
    "tab": "streaming",
    "selector": "#settings-format-policy",
    "title": "qh.field.format_policy",
    "help": "qh.help.format_policy",
    "key": "format_policy",
    "aliases": "Format compatibility Compatibilidad de formatos codec format conversion transcode convertir codec"
  },
  {
    "tab": "streaming",
    "selector": "#settings-max-remote-bitrate",
    "title": "qh.field.max_remote_bitrate",
    "help": "qh.help.max_remote_bitrate",
    "key": "max_remote_bitrate",
    "aliases": "Remote audio bitrate limit Límite de audio remoto bandwidth data rate bitrate ancho de banda datos fuera de casa"
  },
  {
    "tab": "integrations",
    "selector": "#settings-scrobble-toggle",
    "title": "qh.field.scrobble_enabled",
    "help": "qh.help.scrobble_enabled",
    "key": "scrobble_enabled",
    "aliases": "Record listening activity Registrar lo que escuchas privacy listening history historial privacidad scrobbling"
  },
  {
    "tab": "maintenance",
    "selector": "#settings-auto-backup",
    "title": "qh.field.auto_backup_enabled",
    "help": "qh.help.auto_backup_enabled",
    "key": "auto_backup_enabled",
    "aliases": "Automatic backups Copias automáticas schedule automatic automatico respaldo"
  },
  {
    "tab": "maintenance",
    "selector": "#settings-backup-max-keep",
    "title": "qh.field.backup_max_keep",
    "help": "qh.help.backup_max_keep",
    "key": "backup_max_keep",
    "aliases": "Backups to keep Copias conservadas retention retencion conservar respaldo"
  },
  {
    "tab": "advanced",
    "selector": "#settings-resource-profile",
    "title": "qh.field.resource_profile",
    "help": "qh.help.resource_profile",
    "key": "resource_profile",
    "aliases": "Server performance Rendimiento del servidor cpu ram memory rendimiento memoria"
  },
  {
    "tab": "advanced",
    "selector": "#settings-job-max-concurrent",
    "title": "qh.field.job_max_concurrent",
    "help": "qh.help.job_max_concurrent",
    "key": "job_max_concurrent",
    "aliases": "Concurrent jobs Tareas simultáneas workers concurrency concurrencia procesos"
  },
  {
    "tab": "advanced",
    "selector": "#settings-remote-sync",
    "title": "qh.field.remote_sync",
    "help": "qh.help.remote_sync",
    "key": "remote_sync",
    "aliases": "Sync with other servers Sincronización con otros servidores sync sincronizar sincronizacion"
  },
  {
    "tab": "advanced",
    "selector": "#settings-dev-mode-select",
    "title": "qh.field.dev_mode",
    "help": "qh.help.dev_mode",
    "key": "dev_mode",
    "aliases": "Development web access Acceso web de desarrollo cors development developers seguridad desarrollo"
  },
  {
    "tab": "advanced",
    "selector": "#settings-sync-name-input",
    "title": "qh.field.sync_name",
    "help": "qh.help.sync_name",
    "key": "sync_name",
    "aliases": "Synchronization name Nombre de sincronización node nodo nombre"
  },
  {
    "tab": "advanced",
    "selector": "#settings-peers-list",
    "title": "qh.field.sync_peers",
    "help": "qh.help.sync_peers",
    "key": "sync_peers",
    "aliases": "Other music servers Otros servidores de música peer host address direccion ip servidores"
  },
  {
    "tab": "advanced",
    "selector": "#settings-reconnect-delay-max",
    "title": "qh.field.reconnect_delay_max",
    "help": "qh.help.reconnect_delay_max",
    "key": "reconnect_delay_max",
    "aliases": "Maximum reconnect delay Espera máxima de reconexión retry reconnect reintento tiempo segundos"
  },
  {
    "tab": "library",
    "selector": "#settings-music-paths",
    "title": "qh.operation.paths",
    "aliases": "Music folders Carpetas de música"
  },
  {
    "tab": "library",
    "selector": "#qh-settings-scan",
    "title": "qh.operation.scan",
    "aliases": "Update library Actualizar biblioteca"
  },
  {
    "tab": "library",
    "selector": "#qh-settings-open-transfers",
    "title": "qh.operation.import",
    "aliases": "Import music Importar música"
  },
  {
    "tab": "library",
    "selector": "#qh-settings-open-playlists",
    "title": "qh.operation.playlist",
    "aliases": "Create playlist Crear lista de reproducción"
  },
  {
    "tab": "streaming",
    "selector": "#handoff-track-id",
    "title": "qh.operation.handoff",
    "aliases": "Continue playback on server Continuar reproducción en el servidor"
  },
  {
    "tab": "devices",
    "selector": "#home-trust-panel",
    "title": "qh.operation.trust",
    "aliases": "Device authorization Autorización de dispositivos"
  },
  {
    "tab": "devices",
    "selector": "#btn-refresh-devices",
    "title": "qh.operation.devices",
    "aliases": "Find devices Buscar dispositivos"
  },
  {
    "tab": "devices",
    "selector": "#rg-name",
    "title": "qh.operation.rooms",
    "aliases": "Room groups Grupos de habitaciones"
  },
  {
    "tab": "integrations",
    "selector": "#settings-lb-status",
    "title": "qh.operation.listenbrainz",
    "aliases": "ListenBrainz ListenBrainz"
  },
  {
    "tab": "integrations",
    "selector": "#settings-lfm-status",
    "title": "qh.operation.lastfm",
    "aliases": "Last.fm Last.fm"
  },
  {
    "tab": "integrations",
    "selector": "#webhook-status",
    "title": "qh.operation.webhook",
    "aliases": "Webhook Webhook"
  },
  {
    "tab": "integrations",
    "selector": "#ha-discovery-status",
    "title": "qh.operation.ha",
    "aliases": "Home Assistant Home Assistant"
  },
  {
    "tab": "maintenance",
    "selector": "#update-channel-select",
    "title": "qh.operation.updates",
    "aliases": "Check updates Buscar actualizaciones"
  },
  {
    "tab": "maintenance",
    "selector": "#qh-settings-backup",
    "title": "qh.operation.backup",
    "aliases": "Download backup Descargar copia de seguridad"
  },
  {
    "tab": "maintenance",
    "selector": "#qh-settings-restore",
    "title": "qh.operation.restore",
    "aliases": "Restore data Restaurar datos"
  },
  {
    "tab": "maintenance",
    "selector": "#verify-integrity-btn",
    "title": "qh.operation.integrity",
    "aliases": "Check database Comprobar base de datos"
  },
  {
    "tab": "advanced",
    "selector": "#diag-status",
    "title": "qh.operation.diagnostics",
    "aliases": "Diagnostics Diagnóstico"
  },
  {
    "tab": "advanced",
    "selector": "#jobs-list",
    "title": "qh.operation.jobs",
    "aliases": "Job queue Cola de tareas"
  },
  {
    "tab": "overview",
    "selector": "#settings-version",
    "title": "qh.operation.version",
    "aliases": "Server version Versión del servidor"
  }
];
function qhFindNormalize(text) {
  return String(text || '').normalize('NFKD').replace(/\p{M}/gu,'').toLocaleLowerCase().trim();
}
function qhFindMatches(query, translate=t) {
  const words=qhFindNormalize(query).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  return QH_FIND_ITEMS.filter(item=>{
    const hay=qhFindNormalize([translate(item.title),item.help?translate(item.help):'',translate('qh.category.'+item.tab),item.aliases].join(' '));
    return words.every(word=>hay.includes(word));
  });
}
function qhFindNavigate(tab, selector) {
  if (AuthSession.state!=='authenticated' || currentSection!=='settings' || !QH_FIND_TABS.includes(tab)) return;
  const query=$('#qh-settings-query'); if(query) query.value='';
  qhFindRender(); switchSettingsTab(tab);
  const pane=$('#stab-'+tab); const target=selector?pane?.querySelector(selector):pane;
  if (!target) return;
  for(let parent=target.closest('details');parent;parent=parent.parentElement?.closest('details'))parent.open=true;
  if (!target.getClientRects().length) return;
  // Focus a read-only row for disabled/locked controls, never activate an operation.
  const focus=target.matches('input,select,textarea,button')&&!target.disabled?target:target.closest('.panel-row')||target;
  if (!focus.matches('input,select,textarea,button,a[href]')) focus.tabIndex=-1;
  focus.focus({preventScroll:true});
  const scrollTarget=target.closest('.panel-row')||focus;
  scrollTarget.scrollIntoView?.({block:'center',inline:'nearest'});
}
function qhFindRender() {
  const input=$('#qh-settings-query'), results=$('#qh-settings-results'), count=$('#qh-settings-result-count'), index=$('#qh-settings-index');
  if (!input || !results || !count || !index) return;
  results.replaceChildren(); count.textContent=''; index.replaceChildren();
  results.hidden=true;
  if (AuthSession.state!=='authenticated') {input.value=''; return;}
  function button(tab,title,subtitle,selector,icon) {
    const b=document.createElement('button'); b.type='button'; b.className='qh-find-item';
    const mark=document.createElement('span'); mark.className='ui-icon fluent-'+icon; mark.setAttribute('aria-hidden','true');
    const copy=document.createElement('span'); copy.className='qh-find-copy';
    const name=document.createElement('strong'); name.textContent=title; copy.append(name);
    if(subtitle){const detail=document.createElement('small');detail.textContent=subtitle;copy.append(detail);}
    b.append(mark,copy);b.addEventListener('click',()=>qhFindNavigate(tab,selector));return b;
  }
  QH_FIND_TABS.filter(tab=>tab!=='overview').forEach(tab=>index.append(button(tab,t('qh.category.'+tab),'',null,tab)));
  if (!input.value.trim()) return;
  const found=qhFindMatches(input.value).filter(item=>$('#stab-'+item.tab)?.querySelector(item.selector));
  count.textContent=found.length?t('qh.find.count',{count:found.length}):t('qh.find.empty');
  results.hidden=!found.length;
  found.forEach(item=>results.append(button(item.tab,t(item.title),t('qh.category.'+item.tab),item.selector,item.tab)));
}
function qhFindDecorate() {
  QH_FIND_TABS.forEach(tab=>{
    const b=$('.settings-rail-item[data-stab="'+tab+'"]'), pane=$('#stab-'+tab), option=$('#settings-rail-mobile option[value="'+tab+'"]');
    if(b){b.id='qh-tab-'+tab;b.setAttribute('aria-controls','stab-'+tab);b.tabIndex=b.classList.contains('active')?0:-1;const text=b.querySelector('[data-i18n]');if(text){text.dataset.i18n='qh.category.'+tab;text.textContent=t(text.dataset.i18n);}}
    if(option)option.textContent=t('qh.category.'+tab);
    if(pane){pane.setAttribute('role','tabpanel');pane.setAttribute('aria-labelledby','qh-tab-'+tab);if(!pane.querySelector('.qh-settings-heading')){const heading=document.createElement('h3');heading.className='qh-settings-heading';heading.dataset.i18n='qh.category.'+tab;pane.prepend(heading);}pane.querySelector('.qh-settings-heading').textContent=t('qh.category.'+tab);}
  });
  QH_FIND_ITEMS.filter(item=>item.help).forEach(item=>{
    const control=$(item.selector), row=control?.closest('.panel-row'), label=row?.querySelector('.panel-label'); if(!row||!label)return;
    row.classList.add('qh-setting-row'); label.id='qh-label-'+item.key;label.textContent=t(item.title);
    control.setAttribute('aria-labelledby',label.id);
    let help=row.querySelector('.qh-setting-help');if(!help){help=document.createElement('span');help.id='qh-help-'+item.key;help.className='qh-setting-help';label.after(help);}
    help.textContent=t(item.help);
    const desc=[help.id,...(control.getAttribute('aria-describedby')||'').split(/\s+/).filter(x=>x&&x!==help.id)];control.setAttribute('aria-describedby',desc.join(' '));
  });
  qhFindRender();
}
function qhFindReset(){const input=$('#qh-settings-query');if(input)input.value='';qhFindRender();}
function qhFindInit(){
  const input=$('#qh-settings-query');if(!input||input.dataset.bound)return;input.dataset.bound='true';
  input.addEventListener('input',qhFindRender);input.addEventListener('keydown',e=>{if(e.key==='Escape'){input.value='';qhFindRender();e.preventDefault();}else if(e.key==='Enter'){const first=$('#qh-settings-results button');if(first){e.preventDefault();first.click();}}});
  $('#qh-settings-back')?.addEventListener('click',()=>{qhFindNavigate('overview');$('#qh-settings-query')?.focus();});
  $('.settings-rail-nav')?.addEventListener('keydown',e=>{
    const button=e.target.closest('[data-stab]');if(!button)return;const idx=QH_FIND_TABS.indexOf(button.dataset.stab);let next;
    if(e.key==='ArrowDown'||e.key==='ArrowRight')next=(idx+1)%QH_FIND_TABS.length;else if(e.key==='ArrowUp'||e.key==='ArrowLeft')next=(idx+QH_FIND_TABS.length-1)%QH_FIND_TABS.length;else if(e.key==='Home')next=0;else if(e.key==='End')next=QH_FIND_TABS.length-1;else return;
    e.preventDefault();switchSettingsTab(QH_FIND_TABS[next]);$('#qh-tab-'+QH_FIND_TABS[next])?.focus();
  });
  qhFindDecorate();
}


function switchSettingsTab(tab) {
  if(AuthSession.state!=='authenticated') return;
  var target = SETTINGS_TAB_ALIASES[tab] || tab || 'overview';
  if(!QH_FIND_TABS.includes(target))return;
  const back=$('#qh-settings-back');if(back)back.hidden=target==='overview';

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
    const main = $('#main-content');
    if (main && main.scrollTop > 0) main.scrollTop = 0;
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
    qhLoadRoomPicker();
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
  const generation=AuthSession.generation,read=qhServerInfoRead;
  try {
    var info = await MichiAPI.serverInfo();
    if(generation!==AuthSession.generation)return '—';
    if(read!==qhServerInfoRead)return State.serverInfo?.version||'—';
    return typeof State.serverInfo?.version==='string'&&State.serverInfo.version?State.serverInfo.version:typeof info?.version==='string'&&info.version?info.version:'—';
  } catch (e) {
    return '—';
  }
}
window.getCanonicalServerVersion = getCanonicalServerVersion;

// Canonical server-settings readback. Runtime parameters and browser preferences have distinct semantics.
const QH_SETTING_CONTROLS = {
  resource_profile:'#settings-resource-profile', stream_profile:'#settings-stream-profile',
  format_policy:'#settings-format-policy', job_max_concurrent:'#settings-job-max-concurrent',
  max_remote_bitrate:'#settings-max-remote-bitrate', remote_sync:'#settings-remote-sync',
  auto_backup_enabled:'#settings-auto-backup', backup_max_keep:'#settings-backup-max-keep',
  reconnect_delay_max:'#settings-reconnect-delay-max', dev_mode:'#settings-dev-mode-select',
  scrobble_enabled:'#settings-scrobble-toggle', sync_name:'#settings-sync-name-input',
  cover_art_enabled:'#settings-cover-art', sidebar_collapsed:'#settings-sidebar-collapsed',
  language:'#lang-select', theme:'.theme-options', sync_peers:'#settings-peers-list'
};
const QH_PREFERENCES = new Set(['language','theme','cover_art_enabled','sidebar_collapsed']);
const QH_BOOLEAN = new Set(['remote_sync','dev_mode','scrobble_enabled','auto_backup_enabled','cover_art_enabled','sidebar_collapsed']);
const QH_RANGES = {job_max_concurrent:[1,32],backup_max_keep:[1,100],reconnect_delay_max:[5,3600],max_remote_bitrate:[32000,20000000]};
const QH_ENUMS = {resource_profile:['eco','balanced','performance'],stream_profile:['original','lossless','opus96','opus160','mp3192','mp3320'],format_policy:['lossless','standard','direct'],language:['en','es','pt','de','fr','it','ru','zh','ja'],theme:['dark','light','system']};
let qhSettings = null, qhSettingsRead = 0, qhSettingsEpoch = 0, qhSettingsBusy = false;
let qhSettingsDraft = null, qhScrobbleObserved = null;
function qhValidSetting(key, value) {
  if (QH_BOOLEAN.has(key)) return typeof value === 'boolean';
  if (QH_RANGES[key]) return Number.isSafeInteger(value) && value >= QH_RANGES[key][0] && value <= QH_RANGES[key][1];
  if (QH_ENUMS[key]) return QH_ENUMS[key].includes(value);
  if (key === 'sync_peers') return Array.isArray(value) && value.every(v => typeof v === 'string');
  return key === 'sync_name' && typeof value === 'string';
}
function qhSettingState(snapshot, key) {
  const preference = QH_PREFERENCES.has(key);
  const active = preference ? snapshot?.[key] : snapshot?.active?.[key];
  const saved = snapshot?.configured_available === false ? undefined : snapshot?.configured?.[key];
  const locked = snapshot?.effective_sources?.[key] === 'environment' ||
    (Array.isArray(snapshot?.env_overrides) && snapshot.env_overrides.includes(key));
  const pending = Array.isArray(snapshot?.pending_restart_fields) && snapshot.pending_restart_fields.includes(key);
  const revision=key==='sync_peers'&&typeof snapshot?.sync_peers_revision==='string'&&/^[a-f0-9]{64}$/.test(snapshot.sync_peers_revision)?snapshot.sync_peers_revision:null;
  const known = snapshot?.configured_available !== false && qhValidSetting(key, active) && qhValidSetting(key, saved) && (!preference || active === saved) && (key!=='sync_peers'||revision!==null);
  const different = known && JSON.stringify(active) !== JSON.stringify(saved);
  // An unexplained difference is not proof of a restart requirement or of application.
  return {active,saved,locked,pending,known,different,preference,revision};
}
function qhScrobbleEvidence(snapshot, observed) {
  const saved=qhSettingState(snapshot,'scrobble_enabled');
  if(!saved.known || typeof observed!=='boolean')return 'unknown';
  return observed===saved.saved ? (observed?'on':'off') : 'different';
}
function qhBrowserPreference(key) {
  if(key==='language')return _currentLang;
  if(key==='theme')return document.documentElement.dataset.themePreference;
  const value=document.documentElement.getAttribute(key==='cover_art_enabled'?'data-cover-art':'data-sidebar-collapsed');
  return value==='true'?true:value==='false'?false:null;
}
async function qhApplySavedPreference(key,value,current) {
  if(!QH_PREFERENCES.has(key))return true;
  if(!current())return false;
  if(key==='language'){
    if(_currentLang!==value || !Object.keys(_i18n).length){if(!await loadI18n(value,current)||!current())return false;}
    localStorage.setItem('michi_lang_manual','true');
  }else if(key==='theme'){setTheme(value,false);localStorage.setItem('michi_theme_manual','true');}
  else if(key==='cover_art_enabled')applyCoverArtPreference(value);
  else if(key==='sidebar_collapsed')applySidebarPreference(value);
  return current()&&qhBrowserPreference(key)===value;
}
function qhValueText(key, value, el) {
  if (!qhValidSetting(key,value)) return '—';
  if (key === 'sync_peers') return String(value.length);
  if (key === 'theme') return value === 'dark' ? t('qh.ui.dark') : value === 'light' ? t('qh.ui.light') : t('qh.ui.system');
  if (el?.options) {
    const option = Array.from(el.options).find(o => o.value === String(value));
    if (option) return option.textContent;
  }
  if (key === 'max_remote_bitrate') return String(value / 1000) + ' kbps';
  if (typeof value === 'boolean') return t(value ? 'qh.settings.on' : 'qh.settings.off');
  return String(value);
}
function qhRenderSettings() {
  Object.entries(QH_SETTING_CONTROLS).forEach(([key,selector]) => {
    const el = $(selector); if (!el) return;
    const state = qhSettingState(qhSettings,key);
    const draft = qhSettingsDraft?.key === key ? qhSettingsDraft : null;
    const editable = AuthSession.state==='authenticated' && state.known && !state.locked && !qhSettingsBusy && !qhServicesBusy && (!qhSettingsDraft || !!draft);
    const value = draft ? draft.value : state.saved;
    el.dataset.truthState = state.known ? 'known' : 'unknown';
    if (key === 'theme') {
      el.querySelectorAll('button').forEach(btn => {btn.disabled = !editable; btn.setAttribute('aria-pressed',String(btn.dataset.themeOption === document.documentElement.dataset.themePreference));});
    } else if (key === 'sync_peers') {
      renderSyncPeers(state.known ? state.saved : null);
      const migration=qhPeerMigration(state.saved),peerEditable=editable&&!draft;
      const input = $('#settings-new-peer'); if (input) input.disabled = !peerEditable||migration.needed;
      const add = $('#qh-add-peer'); if (add) add.disabled = !peerEditable||migration.needed;
      el.querySelectorAll('button').forEach(btn => {btn.disabled = !peerEditable||(migration.needed&&btn.dataset.qhPeerAction!=='migrate');});
    } else {
      if (el.tagName === 'SELECT' && state.known && key === 'max_remote_bitrate' && !Array.from(el.options).some(o => o.value === String(value))) {
        const option = document.createElement('option'); option.value = String(value); option.textContent = qhValueText(key,value); option.dataset.qhCustom = 'true'; el.append(option);
      }
      if (state.known && (!draft || qhValidSetting(key,value))) el.value = String(value);
      else if (!draft) el.value = '';
      if (key === 'language' && state.known && !draft && localStorage.getItem('michi_lang_manual')) el.value = _currentLang;
      el.disabled = !editable;
    }
    const row = el.closest('.panel-row'); if (!row) return;
    let status = row.querySelector('.qh-setting-state');
    if (!status) {
      status = document.createElement('div'); status.className = 'qh-setting-state';
      status.id = 'qh-state-' + key; status.setAttribute('role','status'); row.append(status);
      const desc=(el.getAttribute('aria-describedby')||'').split(/\s+/).filter(Boolean); if(!desc.includes(status.id))desc.push(status.id); el.setAttribute('aria-describedby',desc.join(' '));
    }
    const activeValue = state.preference ? qhBrowserPreference(key) : state.active;
    const activeText = qhValueText(key,activeValue,el), savedText = qhValueText(key,state.saved,el);
    let message = !state.known ? 'qh.settings.unknown' : state.locked ? 'qh.settings.locked' :
      state.preference ? 'qh.settings.preference' : state.pending ? 'qh.settings.pending' :
      state.different ? 'qh.settings.unverified' : 'qh.settings.applied';
    const observedMessage=t(message,{active:activeText,saved:savedText});
    if (draft) message = qhSettingsBusy ? 'qh.settings.saving' : draft.error ? 'qh.settings.error' : 'qh.settings.unverified';
    const focusAction=status.contains(document.activeElement)?document.activeElement.dataset.qhSettingAction:null;
    const confirmedEqual = state.known && !state.locked && !state.pending && !state.different && !draft && JSON.stringify(activeValue) === JSON.stringify(state.saved);
    if (confirmedEqual) {
      const compactText = (state.preference && key === 'theme' && activeValue === 'system' && typeof resolvedTheme === 'function')
        ? activeText + ' (' + qhValueText('theme', resolvedTheme('system'), el) + ')'
        : activeText;
      status.textContent = compactText;
      status.title = observedMessage;
      status.dataset.synced = 'true';
    } else {
      status.textContent = t(message,{active:activeText,saved:savedText})+(draft&&draft.error?' '+observedMessage:'');
      status.removeAttribute('title');
      delete status.dataset.synced;
    }
    if(key==='scrobble_enabled'&&state.known)status.append(document.createTextNode(' '+t('qh.settings.scrobble_'+qhScrobbleEvidence(qhSettings,qhScrobbleObserved))));
    status.dataset.state = draft?.error ? 'error' : state.pending || state.locked ? 'notice' : 'neutral';
    if (draft && !qhSettingsBusy) {
      const retry = document.createElement('button'); retry.type='button'; retry.className='btn btn-sm btn-ghost'; retry.textContent=t('qh.settings.retry');retry.dataset.qhSettingAction='retry';
      retry.disabled = !qhValidSetting(key,draft.value) || state.locked; retry.addEventListener('click',async()=>{
        if (qhSettingsBusy) return;
        const epoch=qhSettingsEpoch;
        if (await loadSettings() && epoch===qhSettingsEpoch && qhSettingsDraft===draft) {
          const latest=qhSettingState(qhSettings,key);
          if (JSON.stringify(latest.saved) !== JSON.stringify(draft.baseSaved) && JSON.stringify(latest.saved) !== JSON.stringify(draft.value)) {
            // Another client changed the same setting. Never replay an old list or scalar blindly.
            draft.error=true; qhRenderSettings(); return;
          }
          await saveSetting(key,draft.value);
        }
      });
      const cancel = document.createElement('button'); cancel.type='button'; cancel.className='btn btn-sm btn-ghost'; cancel.textContent=t('qh.settings.discard');cancel.dataset.qhSettingAction='discard';
      cancel.addEventListener('click',()=>{qhSettingsDraft=null;qhRenderSettings();}); status.append(retry,cancel);if(focusAction==='retry'&&!retry.disabled)retry.focus();else if(focusAction==='discard')cancel.focus();
    }
  });
  renderRestartBanner(qhSettings?.restart_required === true);
}
function qhClearSettingsOverview(){
  for(const id of ['#settings-port','#settings-version','#settings-commit','#settings-platform','#settings-ffmpeg','#settings-ffmpeg-avail','#settings-watcher-status','#settings-music-paths','#settings-sync-name','#settings-cors','#settings-auth','#settings-dev-mode','#settings-scrobble','#settings-scan-concurrency','#settings-max-transcodes','#settings-db-pool']){
    const el=$(id);if(el){qhLocaleValue(el,null);if(el.classList.contains('badge'))el.className='badge disabled';}
  }
}
function resetQhSettings() {
  ++qhSettingsEpoch; ++qhSettingsRead; qhCancelLocaleRead(); qhSettings = null; qhSettingsDraft = null; qhSettingsBusy = false; qhScrobbleObserved=null;
  qhClearSettingsOverview();qhRenderSettings();
}

function classifyWatcherStatus(response) {
  const scan=Array.isArray(response?.modules)?response.modules.find(m=>m?.name==='scan'):null;
  return scan?.enabled===false?'disabled':scan?.enabled===true?'enabled_unverified':'unknown';
}
async function loadSettings(writeReadback = false) {
  if (AuthSession.state !== 'authenticated' || (qhSettingsBusy && writeReadback !== true)) return false;
  const read = ++qhSettingsRead, epoch = qhSettingsEpoch;
  const current = () => read === qhSettingsRead && epoch === qhSettingsEpoch && AuthSession.state === 'authenticated';
  try {
    var s = await MichiAPI.settings();
    if (!current()) return false;
    if (!s || typeof s !== 'object' || Array.isArray(s)) throw Error('invalid settings response');
    if (!$('#settings-port')) return false;
    $('#settings-port').textContent = Number.isInteger(s.port)&&s.port>0&&s.port<=65535?String(s.port):'—';
    var canonicalVersion = await getCanonicalServerVersion();
    if (!current()) return false;
    if ($('#settings-version')) $('#settings-version').textContent = canonicalVersion;
    if ($('#settings-commit')) $('#settings-commit').textContent = typeof s.commit==='string'&&s.commit?s.commit.slice(0,10):'—';
    if ($('#settings-platform')) $('#settings-platform').textContent = typeof s.deployment_platform==='string'&&s.deployment_platform?s.deployment_platform:'—';
    if ($('#update-current-version')) $('#update-current-version').textContent = canonicalVersion;
    qhRenderLocalizedBadge($('#settings-ffmpeg'),s.ffmpeg_available,'qh.legacy.available','qh.legacy.not_found','qh.legacy.unavailable');
    qhRenderLocalizedBadge($('#settings-ffmpeg-avail'),s.ffmpeg_available,'qh.legacy.available','qh.legacy.not_found','qh.legacy.unavailable');
    qhSettings = s; qhScrobbleObserved=null;
    // Prefer confirmed server values unless a browser-local language/theme override exists.
    for(const key of QH_PREFERENCES){
      const p=qhSettingState(s,key);if(!p.known || qhSettingsDraft?.key===key)continue;
      if(key==='cover_art_enabled')applyCoverArtPreference(p.saved);
      else if(key==='sidebar_collapsed')applySidebarPreference(p.saved);
      else if(key==='theme'&&!localStorage.getItem('michi_theme_manual'))setTheme(p.saved,false);
      else if(key==='language'&&!localStorage.getItem('michi_lang_manual')&&p.saved!==_currentLang){await loadI18n(p.saved,current);if(!current())return false;}
    }
    qhRenderSettings();
    try {const observed=await MichiAPI.getScrobbleStatus();if(!current())return false;qhScrobbleObserved=observed?.configuration_available!==false&&typeof observed?.scrobble_enabled==='boolean'?observed.scrobble_enabled:null;}
    catch(_){if(!current())return false;qhScrobbleObserved=null;}
    qhRenderSettings();

    // Dynamic Watcher Status with honest fail-closed fallback
    var watcherEl = $('#settings-watcher-status');
    if (watcherEl) {
      try {
        var modRes = await MichiAPI.modules();
        if (!current()) return false;
        const status=classifyWatcherStatus(modRes);
        watcherEl.className='badge disabled';
        qhLocaleText(watcherEl,{disabled:'qh.legacy.watcher_off',enabled_unverified:'qh.legacy.watcher_unknown',unknown:'qh.legacy.unavailable'}[status]);
      } catch (e) {
        if (!current()) return false;
        watcherEl.className = 'badge disabled';
        qhLocaleText(watcherEl,'qh.legacy.unavailable');
      }
    }


    const paths=$('#settings-music-paths');
    qhLocaleValue(paths,Array.isArray(s.music_paths)?(s.music_paths.length?s.music_paths.join('\n'):qhLocaleKey('qh.scan.no_paths')):null);
    qhLocaleValue($('#settings-sync-name'),typeof s.sync_name==='string'&&s.sync_name.trim()?s.sync_name:null);
    qhLocaleValue($('#settings-cors'),typeof s.cors_origin==='string'&&s.cors_origin?s.cors_origin:qhLocaleKey('qh.legacy.unavailable'));
    qhRenderLocalizedBadge($('#settings-auth'),s.auth_enabled,'qh.ui.enabled','qh.ui.disabled','qh.legacy.unavailable');
    qhRenderLocalizedBadge($('#settings-dev-mode'),s.dev_mode,'qh.settings.on','qh.settings.off','qh.legacy.unavailable');
    qhLocaleText($('#settings-scrobble'),'qh.settings.scrobble_'+qhScrobbleEvidence(qhSettings,qhScrobbleObserved));
    updateScrobbleStatusUI();

    for(const [id,value] of [['#settings-scan-concurrency',s.effective_scan_workers],['#settings-max-transcodes',s.effective_transcode_workers],['#settings-db-pool',s.effective_db_pool]]){
      qhLocaleValue($(id),Number.isFinite(value)?String(value):qhLocaleKey('qh.legacy.unavailable'));
    }

    return current();
  } catch (e) {
    if (!current()) return false;
    qhSettings = null; qhScrobbleObserved=null; qhClearSettingsOverview();qhRenderSettings();
    console.warn('settings: load failed');
    showToast(t('settings.unable_load'),true,'settings.unable_load');
    return false;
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

// WUI-K14-DEV10: provider configuration and upstream verification are distinct.
let qhServicesRead=0,qhServicesBusy=null,qhServicesState=null;
function qhResetProviderState(){++qhServicesRead;qhServicesBusy=null;qhServicesState=null;}
function qhResetProviderPresentation(){
  for(const id of ['#settings-lb-token','#settings-lfm-token']){const el=$(id);if(el)el.value='';}
  for(const id of ['#settings-lb-result','#settings-lfm-result']){const el=$(id);if(el)el.textContent='';}
}
const QH_PROVIDERS={lb:{provider:'listenbrainz',save:'setListenBrainz',test:'testListenBrainz',remove:'disconnectListenBrainz',saveHandler:'saveListenBrainzToken',testHandler:'testListenBrainz',removeHandler:'disconnectListenBrainz'},lfm:{provider:'lastfm',save:'setLastFm',test:'testLastFm',remove:'disconnectLastFm',saveHandler:'saveLastFmToken',testHandler:'testLastFm',removeHandler:'disconnectLastFm'}};
function qhServiceMessage(selector,key,params){const el=$(selector);if(el){qhLocaleText(el,key,params);el.setAttribute('role','status');}}
function qhServiceButton(handler){return $('#stab-integrations button[data-qh-click="'+handler.replace(/[A-Z]/g,c=>'-'+c.toLowerCase())+'"]');}
function qhProviderState(raw,id){
  const p=QH_PROVIDERS[id].provider,c=raw?.[p+'_configured'],r=raw?.[p+'_ready'],m=raw?.[p+'_managed_by'];
  if(raw?.configuration_available===false||typeof raw?.scrobble_enabled!=='boolean'||typeof c!=='boolean'||typeof r!=='boolean'||(r&&(!c||!raw.scrobble_enabled))||(![undefined,null,'environment','config'].includes(m))||(m==='config'&&!c)||(c&&!['config','environment'].includes(m)))return {known:false};
  return {known:true,configured:c,ready:r,managed:m==='environment'};
}
function qhRenderServices(){
  const allowed=AuthSession.state==='authenticated';
  for(const [id,p] of Object.entries(QH_PROVIDERS)){
    const state=qhProviderState(qhServicesState,id),busy=!!qhServicesBusy||qhSettingsBusy,known=allowed&&state.known;
    const badge=$('#settings-'+id+'-status'),input=$('#settings-'+id+'-token');
    if(badge){badge.textContent=t(!known?'qh.service.unknown':state.managed?'qh.service.managed':!state.configured?'qh.service.unconfigured':state.ready?'qh.service.ready':'qh.service.configured');badge.className='badge '+(!known?'disabled':state.ready?'format':'warning');}
    if(input){input.disabled=!known||state.managed||busy;input.autocomplete='off';input.removeAttribute('aria-label');}
    const save=qhServiceButton(p.saveHandler),test=qhServiceButton(p.testHandler),remove=qhServiceButton(p.removeHandler);
    if(save){save.disabled=!known||state.managed||busy;save.className='btn btn-sm '+(state.configured?'btn-ghost':'btn-primary');save.textContent=t(state.configured?'qh.service.replace':'qh.service.save');}
    if(test){test.disabled=!known||!state.configured||busy;test.className='btn btn-sm '+(state.configured?'btn-primary':'btn-ghost');}
    if(remove){remove.disabled=!known||state.managed||!state.configured||busy;remove.hidden=!known||state.managed||!state.configured;}
  }
}
async function updateScrobbleStatusUI(internal=false){
  if(AuthSession.state!=='authenticated'||(qhServicesBusy&&!internal))return false;
  const epoch=qhLibraryEpoch,read=++qhServicesRead,current=()=>qhLinkCurrent(epoch)&&read===qhServicesRead;
  qhServicesState=null;qhRenderServices();
  try{const raw=await MichiAPI.getScrobbleStatus();if(!current())return false;qhServicesState=raw;qhRenderServices();return true;}
  catch(_){if(current())qhRenderServices();return false;}
}
async function qhProviderAction(id,action){
  if(!canPerformProtectedAction()||qhServicesBusy||qhSettingsBusy)return;
  const p=QH_PROVIDERS[id],input=$('#settings-'+id+'-token'),selector='#settings-'+id+'-result',token=input?.value.trim()||'';
  const before=qhProviderState(qhServicesState,id),epoch=qhLibraryEpoch;
  if(!before.known||(action!=='test'&&before.managed)||(action!=='save'&&!before.configured))return;
  if(action==='save'&&!token){qhServiceMessage(selector,'qh.settings.invalid');return;}
  if(action==='remove'&&!window.confirm(t('qh.service.confirm_remove')))return;
  if(action==='save'&&!window.confirm(t('qh.service.confirm_save')))return;
  const op={};qhServicesBusy=op;const current=()=>qhLinkCurrent(epoch)&&qhServicesBusy===op;
  qhRenderServices();qhRenderSettings();qhServiceMessage(selector,'common.loading');
  try{
    if(!await updateScrobbleStatusUI(true)||!current())throw Error('Read unavailable');
    const fresh=qhProviderState(qhServicesState,id);
    if(!fresh.known||(action!=='test'&&fresh.managed)||(action!=='save'&&!fresh.configured))throw Error('State changed');
    const res=action==='save'?await MichiAPI[p.save](token):await MichiAPI[p[action]]();if(!current())return;
    if(res?.provider!==p.provider||res.status!==({save:'configured',test:'ok',remove:'disconnected'}[action])||((action==='test'||(action==='save'&&id==='lb'))&&res.valid!==true))throw Error('Unconfirmed receipt');
    if(action==='save'||action==='remove'){if(input)input.value='';if(!await updateScrobbleStatusUI(true)||!current())throw Error('Readback unavailable');const observed=qhProviderState(qhServicesState,id);if(!observed.known||observed.managed||observed.configured!==(action==='save'))throw Error('Readback differs');}
    qhServiceMessage(selector,action==='test'?'qh.service.verified':action==='save'?'qh.service.saved':'qh.service.removed');
    if(action!=='test')void loadSettings();
  }catch(_){if(current()){if(action!=='test')qhServicesState=null;qhServiceMessage(selector,'qh.service.unconfirmed');}}
  finally{if(current()){qhServicesBusy=null;qhRenderServices();qhRenderSettings();}}
}
function saveListenBrainzToken(){if(!canPerformProtectedAction())return;return qhProviderAction('lb','save');}
function saveLastFmToken(){if(!canPerformProtectedAction())return;return qhProviderAction('lfm','save');}
function disconnectListenBrainz(){if(!canPerformProtectedAction())return;return qhProviderAction('lb','remove');}
function testListenBrainz(){if(!canPerformProtectedAction())return;return qhProviderAction('lb','test');}
function disconnectLastFm(){if(!canPerformProtectedAction())return;return qhProviderAction('lfm','remove');}
function testLastFm(){if(!canPerformProtectedAction())return;return qhProviderAction('lfm','test');}
window.updateScrobbleStatusUI = updateScrobbleStatusUI;
window.saveListenBrainzToken = saveListenBrainzToken;
window.disconnectListenBrainz = disconnectListenBrainz;
window.testListenBrainz = testListenBrainz;
window.saveLastFmToken = saveLastFmToken;
window.disconnectLastFm = disconnectLastFm;
window.testLastFm = testLastFm;

function renderRestartBanner(required) {
  let banner = $('#settings-restart-banner');
  if (!required) { if (banner) banner.remove(); return; }
  const target = $('#page-settings .hero') || $('#page-settings');
  if (!target) return;
  if (!banner) { banner = document.createElement('div'); banner.id='settings-restart-banner'; banner.className='qh-settings-banner'; banner.setAttribute('role','status'); target.append(banner); }
  banner.textContent = t('qh.settings.restart');
}

function qhRequestSettingChange(key,value) {
  const current=qhSettingState(qhSettings,key);
  if(!canPerformProtectedAction()||qhSettingsBusy||qhServicesBusy||qhSettingsDraft||!current.known||current.locked||!qhValidSetting(key,value)){qhRenderSettings();return;}
  if(value===current.saved)return;
  const epoch=qhSettingsEpoch, saved=JSON.stringify(current.saved);
  qhRenderSettings(); // Restore actual saved value until user explicitly confirms.
  showModal(()=>t('qh.field.'+key),()=>t('qh.help.'+key)+' '+t('qh.confirm.change'),()=>t('common.confirm'),()=>{
    const now=qhSettingState(qhSettings,key);
    if(epoch!==qhSettingsEpoch||AuthSession.state!=='authenticated'||qhSettingsBusy||qhServicesBusy||qhSettingsDraft||!now.known||now.locked||JSON.stringify(now.saved)!==saved){qhRenderSettings();return;}
    saveSetting(key,value);
  });
}

function qhSetSettingsSaveStatus(state, messageKey) {
  const el = $('#qh-settings-save-status');
  if (!el) return;
  if (!state) {
    el.className = 'pairing-banner hidden';
    el.textContent = '';
    return;
  }
  el.textContent = '';
  el.className = 'pairing-banner ' + (state === 'conflict' || state === 'error' ? 'pairing-banner--warn' : state === 'saved' ? 'pairing-banner--ok' : '');
  const span = document.createElement('span');
  span.textContent = t(messageKey || (state === 'saving' ? 'qh.settings.saving' : state === 'saved' ? 'qh.settings.saved' : state === 'conflict' ? 'qh.settings.conflict' : 'qh.settings.error'));
  el.appendChild(span);
  if (state === 'conflict') {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn btn-sm btn-primary';
    btn.textContent = t('qh.access.reload_latest');
    btn.addEventListener('click', () => { qhSettingsDraft = null; qhSetSettingsSaveStatus(null); void loadSettings(true); });
    el.appendChild(btn);
  }
}

async function saveSetting(key, value) {
  if (!canPerformProtectedAction() || qhSettingsBusy || qhServicesBusy || !Object.hasOwn(QH_SETTING_CONTROLS,key)) {qhRenderSettings();return false;}
  const state = qhSettingState(qhSettings,key);
  if (!state.known || state.locked || (qhSettingsDraft && qhSettingsDraft.key !== key)) {qhRenderSettings();return false;}
  if (!qhValidSetting(key,value)) { qhRenderSettings(); showToast(t('qh.settings.invalid'),true,'qh.settings.invalid'); return false; }
  if (qhSettingsDraft && JSON.stringify(state.saved)!==JSON.stringify(qhSettingsDraft.baseSaved) && JSON.stringify(state.saved)!==JSON.stringify(value)) {
    qhRenderSettings(); if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('conflict'); showToast(t('qh.settings.error'),true,'qh.settings.error'); return false;
  }
  const epoch = qhSettingsEpoch;
  const current = () => epoch === qhSettingsEpoch && AuthSession.state === 'authenticated';
  qhSettingsBusy = true; qhSettingsDraft = {key,value,baseSaved:state.saved,error:false}; ++qhSettingsRead; if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('saving'); qhRenderSettings(); qhRenderServices();
  let accepted = false;
  try {
    if (JSON.stringify(state.saved) === JSON.stringify(value)) {
      const refreshed=await loadSettings(true);if(!current())return false;
      const latest=qhSettingState(qhSettings,key);
      if(!refreshed||!latest.known||latest.locked||JSON.stringify(latest.saved)!==JSON.stringify(value))throw Error('Unconfirmed current value');
      if(!await qhApplySavedPreference(key,value,current)||!current())throw Error('Preference not applied');
      qhSettingsDraft=null; if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('saved'); return true;
    }
    if (key === 'sync_peers') {
      const refreshed = await loadSettings(true);
      if (!current()) return false;
      const latest = qhSettingState(qhSettings,key);
      if (!refreshed || !latest.known || latest.locked || latest.revision!==state.revision || JSON.stringify(latest.saved)!==JSON.stringify(state.saved)) throw Error('peer list changed');
    }
    const body={[key]:value};
    if(key==='sync_peers')body.expected_sync_peers_revision=state.revision;
    else body.expected_setting_value={field:key,value:state.saved};
    const res = await MichiAPI.updateSettings(body);
    if (!current()) return false;
    if (res?.status !== 'settings_updated') throw Error('unconfirmed write');
    accepted = true;
    const read = await loadSettings(true);
    if (!current()) return false;
    const confirmed=qhSettingState(qhSettings,key);
    if (!read || !confirmed.known || confirmed.locked || JSON.stringify(confirmed.saved) !== JSON.stringify(value)) throw Error('unconfirmed readback');
    if(!await qhApplySavedPreference(key,value,current))throw Error('Preference not applied');
    if(!current())return false;
    qhSettingsDraft = null;
    if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('saved');
    showToast(t('toast.updated'),false,'toast.updated');
    return true;
  } catch (err) {
    if (!current()) return false;
    // A write may have reached the server even if transport or readback failed. Do not retry automatically.
    qhSettingsDraft.error = true;
    if (accepted) qhSettingsDraft.unverified = true;
    if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus(err?.status === 409 ? 'conflict' : 'error');
    showToast(t('qh.settings.error'),true,'qh.settings.error');
    return false;
  } finally {
    if (current()) { qhSettingsBusy = false; qhRenderSettings(); qhRenderServices(); }
  }
}

// ── Settings Sync Peer Management & Migration (R3-D06) ───────────────────────
// Extracted from 12-settings.js as a single-owner module for sync_peers normalization,
// migration review, and CAS-backed peer mutations.
var _currentPeers = [];
function renderSyncPeers(peers) {
  _currentPeers = Array.isArray(peers) ? peers.slice() : [];
  const list = $('#settings-peers-list'); if (!list) return;
  const previous=document.activeElement?.dataset?.qhPeerFocus;
  list.replaceChildren();
  if (!Array.isArray(peers)) { list.textContent=t('qh.settings.unknown',{active:'—',saved:'—'}); return; }
  if (!peers.length) { list.textContent=t('qh.settings.no_peers'); return; }
  const migration=qhPeerMigration(peers);
  peers.forEach((peer,index)=>{
    const row=document.createElement('div');row.className='qh-peer-row';
    const label=document.createElement('span'),safe=normalizePeerInput(peer,true);
    // Never echo invalid legacy values (they might contain userinfo or secrets).
    label.textContent=safe?peer:t('qh.peer.invalid_row',{n:index+1});
    row.append(label);
    if(!migration.needed){const button=document.createElement('button');button.type='button';button.className='btn btn-ghost btn-sm';button.textContent=t('qh.settings.remove');button.dataset.qhPeerFocus=safe;button.dataset.qhAction='sync.peer_remove';button.setAttribute('aria-label',t('qh.settings.remove')+' '+safe);button.addEventListener('click',()=>{if(button.isConnected)removeSyncPeer(peer);});row.append(button);}
    list.append(row);
  });
  if(migration.needed){
    const warning=document.createElement('p');warning.className='panel-result';warning.setAttribute('role','status');qhLocaleText(warning,'qh.peer.review',{changed:migration.changed,invalid:migration.invalid,duplicates:migration.duplicates});list.append(warning);
    const button=document.createElement('button');button.type='button';button.className='btn btn-ghost';button.dataset.qhPeerAction='migrate';button.dataset.qhPeerFocus='migrate';button.textContent=t('qh.peer.review_action');button.addEventListener('click',()=>{if(button.isConnected)qhRequestPeerMigration();});list.append(button);
  }
  if(previous!==undefined)Array.from(list.querySelectorAll('button')).find(b=>b.dataset.qhPeerFocus===previous)?.focus();
}
function normalizePeerInput(raw, legacy=false) {
  if(typeof raw!=='string'||!raw||/[\\\s?#@\u0000-\u001f\u007f-\u009f]/u.test(raw))return null;
  let value=raw;
  if(legacy){
    if(/^wss?:\/\//i.test(value))value=value.replace(/^ws/i,'http');
    else if(!value.includes('://'))value='http://'+value;
  }
  if(!/^https?:\/\//i.test(value))return null;
  const match=value.match(/^https?:\/\/([^/]+)(.*)$/i);
  if(!match||!['','/','/api/sync'].includes(match[2]))return null;
  try{
    const url=new URL(value);
    if(!url.hostname||url.username||url.password||url.search||url.hash||url.port==='0'||!['http:','https:'].includes(url.protocol))return null;
    return url.origin;
  }catch(_){return null;}
}
function qhPeerMigration(peers){
  const values=[],seen=new Set();let changed=0,invalid=0,duplicates=0;
  if(!Array.isArray(peers))return {values,changed,invalid,duplicates,needed:false};
  for(const peer of peers){const safe=normalizePeerInput(peer,true);if(!safe){invalid++;continue;}if(seen.has(safe)){duplicates++;continue;}seen.add(safe);values.push(safe);if(safe!==peer)changed++;}
  return {values,changed,invalid,duplicates,needed:changed+invalid+duplicates>0};
}
function qhRequestPeerMigration(){
  if(!canPerformProtectedAction()||qhSettingsBusy||qhServicesBusy||qhSettingsDraft)return;
  const state=qhSettingState(qhSettings,'sync_peers');if(!state.known||state.locked)return;
  const plan=qhPeerMigration(state.saved);if(!plan.needed)return;
  const epoch=qhSettingsEpoch,base=JSON.stringify(state.saved);
  const message=()=>t('qh.peer.review',{changed:plan.changed,invalid:plan.invalid,duplicates:plan.duplicates})+'\n\n'+t('qh.peer.replacement')+'\n'+(plan.values.join('\n')||t('qh.settings.no_peers'));
  showModal(()=>t('qh.peer.review_action'),message,()=>t('common.confirm'),()=>{
    const latest=qhSettingState(qhSettings,'sync_peers');
    if(epoch!==qhSettingsEpoch||AuthSession.state!=='authenticated'||qhSettingsBusy||qhServicesBusy||qhSettingsDraft||!latest.known||latest.locked||JSON.stringify(latest.saved)!==base)return;
    return saveSetting('sync_peers',plan.values);
  });
}
async function addSyncPeer() {
  if (!canPerformProtectedAction()) return;
  const input=$('#settings-new-peer'); const raw=input?.value.trim() || '';
  const val=normalizePeerInput(raw);
  if (!val) { showToast(t('qh.settings.invalid'),true,'qh.settings.invalid'); return; }
  if(qhPeerMigration(_currentPeers).needed){showToast(t('qh.peer.review_action'),true,'qh.peer.review_action');return;}
  if (_currentPeers.some(peer=>normalizePeerInput(peer,true)===val)) { showToast(t('qh.settings.duplicate'),true,'qh.settings.duplicate'); return; }
  const epoch=qhLibraryEpoch;
  const saved=await saveSetting('sync_peers',_currentPeers.concat([val]));
  if (qhLinkCurrent(epoch)&&saved && input && input.value.trim()===raw) input.value='';
}
async function removeSyncPeer(peer) {
  if (!canPerformProtectedAction() || !_currentPeers.includes(peer)||qhPeerMigration(_currentPeers).needed) return;
  await saveSetting('sync_peers',_currentPeers.filter(value=>value!==peer));
}

// ── Webhooks ─────────────────────────────────────────────────────
function qhWebhookURL(value){try{const url=new URL(value);return ['http:','https:'].includes(url.protocol)&&!!url.hostname&&!url.username&&!url.password&&!url.hash&&!/[\s\\]/.test(value)?value:null;}catch(_){return null;}}
let qhWebhookState=null,qhWebhookRead=0,qhWebhookBusy=null,qhHaRead=0;
function qhWebhookReceipt(raw){return raw?.status==='success'&&Number.isInteger(raw.status_code)&&raw.status_code>=200&&raw.status_code<300;}
function qhRenderWebhook(){
  const known=AuthSession.state==='authenticated'&&qhWebhookState!==null,busy=!!qhWebhookBusy,configured=known&&qhWebhookState.configured;
  const input=$('#webhook-url');if(input){input.disabled=!known||busy;input.type='password';input.autocomplete='off';input.setAttribute('aria-label',t('qh.service.destination'));}
  for(const [handler,enabled] of [['setWebhook',known],['testWebhook',configured],['deleteWebhook',configured]]){const button=qhServiceButton(handler);if(button){button.disabled=!enabled||busy;if(handler==='deleteWebhook')button.hidden=!configured;button.className='btn btn-sm '+(handler==='setWebhook'&&!configured||handler==='testWebhook'&&configured?'btn-primary':'btn-ghost');}}
  qhServiceMessage('#qh-webhook-state',!known?'qh.service.unknown':configured?'qh.service.configured':'qh.service.unconfigured');
}
async function qhReadWebhook(internal=false){
  if(AuthSession.state!=='authenticated'||(qhWebhookBusy&&!internal))return false;
  const epoch=qhLibraryEpoch,read=++qhWebhookRead,current=()=>qhLinkCurrent(epoch)&&read===qhWebhookRead;
  qhWebhookState=null;qhRenderWebhook();
  try{const raw=await MichiAPI.request('/api/v1/webhook');if(!current())return false;if(!raw||!Object.hasOwn(raw,'webhook_url')||!(raw.webhook_url===null||typeof raw.webhook_url==='string'))throw Error('Unknown webhook');qhWebhookState={configured:!!raw.webhook_url?.trim()};qhRenderWebhook();return raw;}
  catch(_){if(current())qhRenderWebhook();return false;}
}
async function qhWebhookAction(action){
  if(!canPerformProtectedAction()||qhWebhookBusy||!qhWebhookState||(action!=='save'&&!qhWebhookState.configured))return;
  const input=$('#webhook-url'),value=input?.value.trim()||'',epoch=qhLibraryEpoch;
  if(action==='save'&&!qhWebhookURL(value)){qhServiceMessage('#webhook-status','qh.settings.invalid');return;}
  if(action!=='save'&&!window.confirm(t(action==='test'?'qh.service.confirm_webhook':'qh.service.confirm_remove')))return;
  const op={};qhWebhookBusy=op;const current=()=>qhLinkCurrent(epoch)&&qhWebhookBusy===op;qhRenderWebhook();qhServiceMessage('#webhook-status','common.loading');
  try{const fresh=await qhReadWebhook(true);if(!current())return;if(!fresh||(action!=='save'&&!qhWebhookState?.configured))throw Error('Unavailable');
    const res=action==='save'?await MichiAPI.setWebhook(value):action==='test'?await MichiAPI.testWebhook():await MichiAPI.deleteWebhook();if(!current())return;
    if(action==='test'){if(!qhWebhookReceipt(res))throw Error('Unconfirmed test');qhServiceMessage('#webhook-status','qh.service.http',{code:res.status_code});}
    else{if(res?.status!==(action==='save'?'webhook_set':'webhook_deleted'))throw Error('Unconfirmed write');if(input)input.value='';const readback=await qhReadWebhook(true);if(!current())return;if(!readback||(action==='save'?readback.webhook_url!==value:!!readback.webhook_url?.trim()))throw Error('Unconfirmed readback');qhServiceMessage('#webhook-status',action==='save'?'qh.service.saved':'qh.service.removed');}
  }catch(_){if(current()){if(action!=='test')qhWebhookState=null;qhServiceMessage('#webhook-status','qh.service.unconfirmed');}}finally{if(current()){qhWebhookBusy=null;qhRenderWebhook();}}
}
function setWebhook(){if(!canPerformProtectedAction())return;return qhWebhookAction('save');}
function testWebhook(){if(!canPerformProtectedAction())return;return qhWebhookAction('test');}
function deleteWebhook(){if(!canPerformProtectedAction())return;return qhWebhookAction('remove');}
function qhResetServices(){
  qhResetProviderState();++qhWebhookRead;++qhHaRead;qhWebhookBusy=null;qhWebhookState=null;
  qhResetProviderPresentation();const input=$('#webhook-url');if(input)input.value='';
  const status=$('#webhook-status');if(status)status.textContent='';
  qhServiceMessage('#ha-discovery-status','qh.service.unknown');qhRenderServices();qhRenderWebhook();
}

// ── Backup, Diagnostics, Jobs, Integrations ───────────────────────
let qhMaintenanceOp=null,qhMaintenanceRead=0,qhJobRead=0,qhJobOp=null,qhRestoreDialogCancel=null;
function qhCount(value){return Number.isSafeInteger(value)&&value>=0;}
function qhBackupStats(raw){const s=raw?.snapshot?.stats;if(raw?.status!=='snapshot_created'||!s||!['tracks','albums','artists'].every(k=>qhCount(s[k]))||typeof raw.snapshot.exported_at!=='string'||!Number.isFinite(Date.parse(raw.snapshot.exported_at)))return null;return {...s,at:raw.snapshot.exported_at};}
function qhBackupObject(value){return !!value&&typeof value==='object'&&!Array.isArray(value);}
function qhBackupPayload(raw){
  if(!qhBackupObject(raw))return null;
  const keys=['tracks','playlists','starred_tracks','play_history'];
  if(!keys.every(k=>Array.isArray(raw[k])&&raw[k].every(qhBackupObject)))return null;
  if(!raw.playlists.every(p=>typeof p.name==='string'&&Array.isArray(p.tracks)&&p.tracks.every(qhBackupObject)))return null;
  if(!raw.play_history.every(h=>['track_id','played_at','timestamp'].every(k=>typeof h[k]==='string')))return null;
  if(!raw.tracks.length&&!raw.starred_tracks.length)return null; // Fail closed for a destructive empty import.
  return Object.fromEntries(keys.map(k=>[k,raw[k]])); // never import a caller-supplied force flag or unrelated config
}
function qhRestoreReceipt(raw){return raw?.status==='restored'&&['tracks','playlists','starred','history'].every(k=>qhCount(raw[k]));}
function qhMaintenanceLock(){const locked=AuthSession.state!=='authenticated'||!!qhMaintenanceOp;for(const el of $$('#stab-maintenance button[data-qh-click="create-snapshot"], #stab-maintenance button[data-qh-click="restore-backup"], #backup-restore-file'))el.disabled=locked;}
function qhResetMaintenance(){if(qhRestoreDialogCancel)qhRestoreDialogCancel();++qhMaintenanceRead;++qhJobRead;qhMaintenanceOp=null;qhJobOp=null;for(const id of ['#snapshot-result','#backup-restore-result','#qh-backup-feedback','#jobs-list','#diag-caps-list']){const el=$(id);if(el)el.textContent='';}for(const id of ['#diag-status','#diag-ffmpeg','#diag-transcodes','#diag-db-pool','#jobs-max-concurrent']){const el=$(id);if(el)el.textContent='—';}const input=$('#backup-restore-file');if(input)input.value='';qhMaintenanceLock();}
async function createSnapshot(){
  if(!canPerformProtectedAction()||qhMaintenanceOp)return;
  const epoch=qhLibraryEpoch,op={};qhMaintenanceOp=op;const current=()=>qhLinkCurrent(epoch)&&qhMaintenanceOp===op;
  qhMaintenanceLock();qhServiceMessage('#snapshot-result','common.loading');
  try{const res=await MichiAPI.backupSnapshot();if(!current())return;const s=qhBackupStats(res);if(!s)throw Error('Unconfirmed snapshot');const el=$('#snapshot-result');if(el){qhLocaleBind(el,'textContent',()=>t('qh.maint.snapshot_result',{tracks:s.tracks,albums:s.albums,artists:s.artists,at:fmtDate(s.at)}));el.setAttribute('role','status');}}
  catch(_){if(current())qhServiceMessage('#snapshot-result','qh.service.unconfirmed');}finally{if(current()){qhMaintenanceOp=null;qhMaintenanceLock();}}
}
function downloadBackup(){
  if(!canPerformProtectedAction())return;
  const a=document.createElement('a');a.href='/api/v1/backup/download';a.download='michi-backup.json';a.rel='noopener';document.body.append(a);a.click();a.remove();
  qhServiceMessage('#qh-backup-feedback','qh.maint.download_requested');
}
function qhConfirmRestore(counts){
  const dialog=document.createElement('dialog');
  if(typeof dialog.showModal!=='function')return Promise.resolve(window.confirm((typeof counts==='function'?counts():counts)+'\n\n'+t('qh.maint.restore_warning')));
  return new Promise(resolve=>{
    dialog.className='qh-restore-dialog';dialog.setAttribute('aria-labelledby','qh-restore-title');
    const title=document.createElement('h2');title.id='qh-restore-title';qhLocaleText(title,'qh.maint.restore_action');
    const preview=document.createElement('p');qhLocaleValue(preview,counts);const warning=document.createElement('p');qhLocaleText(warning,'qh.maint.restore_warning');
    const actions=document.createElement('div');actions.className='qh-restore-actions';
    const button=(key,kind,fn)=>{const b=document.createElement('button');b.type='button';b.className='btn '+kind;qhLocaleText(b,key);b.addEventListener('click',fn);actions.append(b);return b;};
    let settled=false;const finish=confirmed=>{if(settled)return;settled=true;qhRestoreDialogCancel=null;if(dialog.open)dialog.close();dialog.remove();resolve(confirmed);};
    qhRestoreDialogCancel=()=>finish(false);dialog.addEventListener('cancel',e=>{e.preventDefault();finish(false);});dialog.addEventListener('close',()=>finish(false));
    const cancel=button('common.cancel','btn-ghost',()=>finish(false));button('qh.maint.backup_action','btn-ghost',downloadBackup);button('qh.maint.restore_action','btn-danger',()=>finish(true));
    dialog.append(title,preview,warning,actions);document.body.append(dialog);try{dialog.showModal();cancel.focus();}catch(_){finish(false);}
  });
}
async function restoreBackup(){
  if(!canPerformProtectedAction()||qhMaintenanceOp)return;
  const input=$('#backup-restore-file'),file=input?.files?.[0],selector='#backup-restore-result';
  if(!file){qhServiceMessage(selector,'qh.settings.invalid');return;}
  const epoch=qhLibraryEpoch,op={};qhMaintenanceOp=op;const current=()=>qhLinkCurrent(epoch)&&qhMaintenanceOp===op;
  qhMaintenanceLock();qhServiceMessage(selector,'common.loading');let sent=false;
  try{
    const raw=JSON.parse(await file.text());if(!current())return;const payload=qhBackupPayload(raw);if(!payload)throw Error('Invalid backup');
    const counts=()=>t('qh.maint.restore_counts',{tracks:payload.tracks.length,playlists:payload.playlists.length,starred:payload.starred_tracks.length,history:payload.play_history.length});
    const approved=await qhConfirmRestore(counts);if(!current())return;if(!approved){qhServiceMessage(selector,'qh.maint.cancelled');return;}
    if(!current()||input.files?.[0]!==file)return;sent=true;
    const res=await MichiAPI.restoreBackup({...payload,force:true});if(!current())return;
    if(!qhRestoreReceipt(res))throw Error('Unconfirmed restore');input.value='';
    // force=true clears backend auth sessions. Do not retain protected result counts.
    AuthSession.setUnauthenticated();teardownProtected();
    showToast(t('qh.maint.restore_reauth'),false,'qh.maint.restore_reauth');
  }catch(_){if(current()){qhServiceMessage(selector,sent?'qh.service.unconfirmed':'qh.maint.invalid_backup');if(sent)showToast(t('qh.maint.restore_reauth'),true,'qh.maint.restore_reauth');}}
  finally{if(current()){qhMaintenanceOp=null;qhMaintenanceLock();}}
}

function qhDiagnosticHealth(diag){return typeof diag?.healthy!=='boolean'||typeof diag?.degraded!=='boolean'?'unknown':diag.degraded?'degraded':diag.healthy?'healthy':'unhealthy';}
async function loadDiagnostics(){
  if(!canPerformProtectedAction())return;
  const epoch=qhLibraryEpoch,read=++qhMaintenanceRead,current=()=>qhLinkCurrent(epoch)&&read===qhMaintenanceRead;
  for(const id of ['#diag-status','#diag-ffmpeg','#diag-transcodes','#diag-db-pool','#diag-caps-list'])qhServiceMessage(id,'common.loading');
  const results=await Promise.allSettled([MichiAPI.diagnostics(),MichiAPI.settings()]);if(!current())return;
  const [diag,s]=results.map(r=>r.status==='fulfilled'?r.value:null),health=qhDiagnosticHealth(diag),badge=$('#diag-status');
  if(badge){qhLocaleText(badge,'qh.maint.health_'+health);badge.className='badge '+(health==='healthy'?'format':health==='unknown'?'disabled':'warning');}
  const tri=v=>v===true?t('qh.maint.yes'):v===false?t('qh.maint.no'):t('qh.service.unknown');
  const value=(id,v)=>{const el=$(id);if(el)qhLocaleValue(el,v);};
  value('#diag-ffmpeg',()=>tri(s?.ffmpeg_available));value('#diag-transcodes',()=>qhCount(s?.effective_transcode_workers)?String(s.effective_transcode_workers):t('qh.service.unknown'));value('#diag-db-pool',()=>qhCount(s?.effective_db_pool)?String(s.effective_db_pool):t('qh.service.unknown'));
  const caps=$('#diag-caps-list'),pc=diag?.player_compatibility;
  if(caps){caps.replaceChildren();for(const [label,val] of [['qh.legacy.contract',()=>typeof pc?.contract_status==='string'?pc.contract_status:t('qh.service.unknown')],['qh.legacy.queue_transfer',()=>tri(pc?.supports_queue_transfer)],['qh.legacy.import_preflight',()=>tri(pc?.supports_import_preflight)],['qh.legacy.receiver_e2e',()=>tri(pc?.receiver_e2e_ready)],['qh.ui.tracks',()=>qhCount(diag?.db?.total_tracks)?String(diag.db.total_tracks):t('qh.service.unknown')]]){const row=document.createElement('div');qhLocaleBind(row,'textContent',()=>t(label)+': '+val());caps.append(row);}}
}
function qhJobList(raw){if(!Array.isArray(raw?.jobs)||!raw.jobs.every(j=>typeof j?.id==='string'&&j.id.trim()&&typeof j.status==='string')||new Set(raw.jobs.map(j=>j.id)).size!==raw.jobs.length)return null;return raw.jobs;}
function qhJobCancellable(job){return job?.status==='running'||job?.status==='pending';}
async function loadJobs(){
  if(!canPerformProtectedAction())return;
  const epoch=qhLibraryEpoch,read=++qhJobRead,current=()=>qhLinkCurrent(epoch)&&read===qhJobRead,list=$('#jobs-list');
  qhServiceMessage('#jobs-list','common.loading');qhServiceMessage('#jobs-max-concurrent','common.loading');
  const results=await Promise.allSettled([MichiAPI.jobs(),MichiAPI.settings()]);if(!current())return;
  const jobs=results[0].status==='fulfilled'?qhJobList(results[0].value):null,s=results[1].status==='fulfilled'?results[1].value:null,max=$('#jobs-max-concurrent');
  if(max)max.textContent=qhCount(s?.job_max_concurrent)?String(s.job_max_concurrent):'—';
  if(!list)return;list.replaceChildren();if(!jobs){qhServiceMessage('#jobs-list','qh.service.unknown');return;}if(!jobs.length){qhServiceMessage('#jobs-list','qh.maint.jobs_empty');return;}
  for(const job of jobs){const row=document.createElement('div');row.className='qh-job-row';const label=document.createElement('strong');const kind=job.kind||job.type;const kinds={scan:'nav.scan',sync:'settings.sync',backup:'settings.backup',cleanup:'qh.job.cleanup'};if(Object.hasOwn(kinds,kind))qhLocaleText(label,kinds[kind]);else label.textContent=typeof kind==='string'?kind:'—';const status=document.createElement('span');qhLocaleText(status,qhEnumKey(job.status,{pending:'qh.job.pending',running:'qh.job.running',completed:'qh.job.completed',failed:'qh.diag.failed',cancelled:'qh.job.cancelled'}));const detail=document.createElement('details'),summary=document.createElement('summary'),id=document.createElement('code');qhLocaleText(summary,'qh.maint.details');id.textContent=job.id;detail.append(summary,id);row.append(label,status,detail);if(qhJobCancellable(job)){const button=document.createElement('button');button.type='button';button.className='btn btn-ghost btn-sm';qhLocaleText(button,'common.cancel');button.dataset.qhAction='jobs.cancel';button.disabled=!!qhJobOp;button.addEventListener('click',()=>{if(current()&&button.isConnected)cancelJobAction(job.id);});row.append(button);}list.append(row);}
}
async function cancelJobAction(id){
  if(!canPerformProtectedAction()||qhJobOp||typeof id!=='string'||!id.trim()||!window.confirm(t('qh.maint.job_confirm')))return;
  const epoch=qhLibraryEpoch,op={};qhJobOp=op;const current=()=>qhLinkCurrent(epoch)&&qhJobOp===op;for(const b of $$('#jobs-list button'))b.disabled=true;
  try{const raw=await MichiAPI.jobs();if(!current())return;const job=qhJobList(raw)?.find(j=>j.id===id);if(!qhJobCancellable(job))throw Error('Not cancellable');const receipt=await MichiAPI.cancelJob(id);if(!current())return;if(receipt?.status!=='cancelled'||receipt.job_id!==id)throw Error('Unconfirmed cancellation');showToast(t('qh.maint.job_reported'),false,'qh.maint.job_reported');}
  catch(_){if(current())showToast(t('qh.service.unconfirmed'),true,'qh.service.unconfirmed');}finally{if(current()){qhJobOp=null;await loadJobs();}}
}

function qhHomeAssistantState(ha){
  if(!ha||typeof ha.enabled!=='boolean')return 'unknown';
  if(!ha.enabled)return 'disabled';
  if(typeof ha.configured!=='boolean')return 'unknown';
  if(!ha.configured)return 'unconfigured';
  if(typeof ha.connected!=='boolean')return 'unknown';
  if(!ha.connected)return 'disconnected';
  if(typeof ha.discovery_published!=='boolean')return 'unknown';
  return ha.discovery_published?'published':'pending';
}
async function loadIntegrations(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhHaRead,current=()=>qhLinkCurrent(epoch)&&read===qhHaRead;
  qhServiceMessage('#ha-discovery-status','common.loading');
  // Independent reads: an unavailable MQTT diagnostic must not hide scrobbling or webhook controls.
  const diag=MichiAPI.diagnostics(),settings=MichiAPI.settings();
  const services=Promise.allSettled([updateScrobbleStatusUI(),qhReadWebhook()]);
  const results=await Promise.allSettled([diag,settings]);
  if(current()){
    const ha=results[0].status==='fulfilled'?results[0].value?.homeassistant:null,state=qhHomeAssistantState(ha),badge=$('#ha-discovery-status');
    if(badge){badge.className='badge '+(state==='published'?'format':state==='unknown'?'disabled':'warning');qhLocaleText(badge,'qh.service.ha_'+state);}
    const s=results[1].status==='fulfilled'?results[1].value:null,peers=$('#integ-sync-peers'),delay=$('#integ-reconnect-max');
    if(peers)peers.textContent=Array.isArray(s?.sync_peers)?String(s.sync_peers.length):'—';
    if(delay)delay.textContent=qhCount(s?.reconnect_delay_max)?String(s.reconnect_delay_max)+' s':'—';
    await services;
  }
}

// A positive result requires agreement of every field in the existing API contract.
function classifyIntegrityResult(resp) {
  if (!resp || typeof resp.quick_check !== 'string' || !resp.quick_check.trim() ||
      !Number.isSafeInteger(resp.foreign_key_violations) || resp.foreign_key_violations < 0 ||
      typeof resp.integrity_verified !== 'boolean') return { state: 'unknown' };
  const clean = resp.quick_check === 'ok' && resp.foreign_key_violations === 0;
  if (resp.status === 'ok' && resp.integrity_verified === true && clean) {
    return { state: 'ok', count: 0 };
  }
  if (resp.status === 'corrupt' && resp.integrity_verified === false && !clean) {
    return { state: 'corrupt', count: resp.foreign_key_violations };
  }
  return { state: 'unknown' };
}

var _integrityResult = null;
var _integrityGeneration = 0;
function renderIntegrityResult() {
  const el = $('#integrity-result');
  const button = $('#verify-integrity-btn');
  if (button) button.disabled = _integrityResult?.state === 'checking';
  if (!el) return;
  el.textContent = '';
  el.className = 'panel-result';
  el.setAttribute('aria-busy', _integrityResult?.state === 'checking' ? 'true' : 'false');
  if (!_integrityResult) return;
  const state = _integrityResult.state;
  el.classList.add('qh-integrity-' + state);
  const symbol = {ok: 'check', corrupt: 'error', unknown: 'question', error: 'error', checking: 'clock'}[state];
  const icon = document.createElement('span');
  icon.className = 'ui-icon fluent-' + symbol;
  icon.setAttribute('aria-hidden', 'true');
  const copy = document.createElement('span');
  const messageKey = {ok: 'qh.integrity.ok', corrupt: 'qh.integrity.corrupt', unknown: 'qh.integrity.unknown', error: 'qh.integrity.error', checking: 'qh.integrity.checking'}[state];
  copy.textContent = t(messageKey);
  if (Number.isSafeInteger(_integrityResult.count)) {
    copy.textContent += ' ' + t('qh.integrity.violations', {count: _integrityResult.count});
  }
  el.append(icon, copy);
}

function resetIntegrityResult() {
  ++_integrityGeneration;
  _integrityResult = null;
  renderIntegrityResult();
}

async function verifyIntegrity() {
  if (!canPerformProtectedAction() || _integrityResult?.state === 'checking') return;
  const generation = ++_integrityGeneration;
  _integrityResult = {state: 'checking'};
  renderIntegrityResult();
  try {
    const resp = await MichiAPI.backupVerify();
    if (generation !== _integrityGeneration || AuthSession.state !== 'authenticated') return;
    _integrityResult = classifyIntegrityResult(resp);
  } catch (_) {
    if (generation !== _integrityGeneration || AuthSession.state !== 'authenticated') return;
    _integrityResult = {state: 'error'};
  }
  renderIntegrityResult();
}

// ── Chains ───────────────────────────────────────────────────────
var _currentChainId = null;
let qhChainRead=0,qhChainListRead=0,qhChainCreateBusy=false,qhChainSnapshot=null,qhChainTrackRead=0;
const qhChainWrites=new Map();
function qhChainContext(id,epoch,read){return qhLinkCurrent(epoch)&&currentSection==='chains'&&_currentChainId===id&&qhChainRead===read;}
function qhChainValid(raw,id){
  return raw?.chain?.id===id&&Array.isArray(raw.links)&&raw.links.every(l=>qhValidTrackId(l?.id)&&l.chain_id===id&&typeof l.receiver_id==='string'&&l.receiver_id.trim())&&new Set(raw.links.map(l=>l.id)).size===raw.links.length;
}
function qhChainPercent(value){return typeof value==='number'||(typeof value==='string'&&/^\d+$/.test(value))?Number.isInteger(Number(value))&&Number(value)>=0&&Number(value)<=100?Number(value):null:null;}
function qhChainCommonVolume(links){if(!links.length)return null;const first=qhChainPercent(links[0].volume);return first!==null&&links.every(l=>qhChainPercent(l.volume)===first)?first:null;}
function qhChainNotice(key,vars){
  const el=$('#qh-chain-result');if(el)qhLocaleText(el,key,vars);
}
function qhChainLockUI(locked){
  const detail=$('#chain-detail');if(!detail)return;
  detail.querySelectorAll('button,input,select').forEach(el=>{if(el.getAttribute('data-qh-click')==='close-chain-detail')return;if(locked){if(!el.disabled){el.disabled=true;el.dataset.qhChainLock='1';}}else if(el.dataset.qhChainLock==='1'){delete el.dataset.qhChainLock;el.disabled=false;}});
}
function qhResetChains(){
  ++qhChainRead;++qhChainListRead;++qhChainTrackRead;cancelChainVolume();qhChainSnapshot=null;_currentChainId=null;qhChainWrites.clear();qhChainCreateBusy=false;
  $('#chain-detail')?.classList.add('hidden');$('#chain-create-form')?.classList.add('hidden');
  for(const id of ['#chains-list','#chain-detail-name','#chain-links','#qh-chain-result','#qh-chain-track-results','#qh-chain-track-selected','#chain-master-vol-label']){const el=$(id);if(el)el.textContent='';}
  for(const id of ['#new-chain-name','#chain-track-id','#qh-chain-track-query']){const el=$(id);if(el)el.value='';}
  $('#chain-add-receiver')?.replaceChildren();qhChainLockUI(false);
  const create=$('#qh-chain-create');if(create)create.disabled=false;
}
function qhEnterChains(){_currentChainId=null;return loadChains();}
async function loadChains(){
  if(AuthSession.state!=='authenticated')return;
  const box=$('#chains-list');if(!box)return;const epoch=qhLibraryEpoch,read=++qhChainListRead,current=()=>qhLinkCurrent(epoch)&&read===qhChainListRead&&currentSection==='chains';
  const feature=hasServerFeature('receivers');if(feature!==true){renderEmpty(box,fluentIcon('devices'),t(feature===false?'qh.chain.unavailable':'qh.link.device.unknown'),'',feature===false?'qh.chain.unavailable':'qh.link.device.unknown');return;}
  qhReadNotice(box,'loading');
  try{const raw=await MichiAPI.chains();if(!current())return;
    if(!Array.isArray(raw?.chains)||raw.chains.some(c=>!qhValidTrackId(c?.id))||new Set(raw.chains.map(c=>c.id)).size!==raw.chains.length)throw Error('Unconfirmed routes');
    box.replaceChildren();if(!raw.chains.length){renderEmpty(box,fluentIcon('flow'),t('empty.no_chains'),'','empty.no_chains');return;}
    for(const c of raw.chains){const button=document.createElement('button');button.type='button';button.className='chain-item qh-playlist-open';const info=document.createElement('span'),name=document.createElement('strong'),state=document.createElement('span');name.textContent=c.name||'—';qhLocaleText(state,c.playing===true?'qh.chain.reported_playing':c.playing===false?'qh.chain.reported_idle':'qh.link.device.unknown');info.append(name,state);button.append(info);button.addEventListener('click',()=>{if(current()&&button.isConnected)openChain(c.id);});box.append(button);}
  }catch(_){if(current())qhReadNotice(box,'error',loadChains);}
}
function showCreateChain(){if(!canPerformProtectedAction()||!hasServerFeature('receivers'))return;$('#chain-create-form')?.classList.remove('hidden');$('#new-chain-name')?.focus();}
function hideCreateChain(){if(!qhChainCreateBusy)$('#chain-create-form')?.classList.add('hidden');}
async function createChain(){
  if(!canPerformProtectedAction()||!hasServerFeature('receivers')||qhChainCreateBusy)return;
  const input=$('#new-chain-name'),name=input?.value.trim();if(!name){showToast(t('error.please_enter_name'),true,'error.please_enter_name');return;}
  const epoch=qhLibraryEpoch,current=()=>qhLinkCurrent(epoch),button=$('#qh-chain-create');qhChainCreateBusy=true;if(button)button.disabled=true;qhChainNotice('common.loading');
  try{const raw=await MichiAPI.createChain(name);if(!current())return;if(!qhValidTrackId(raw?.chain?.id)||raw.chain.name!==name)throw Error('Unconfirmed creation');const observed=await MichiAPI.chain(raw.chain.id);if(!current())return;if(!qhChainValid(observed,raw.chain.id)||observed.chain.name!==name)throw Error('Unconfirmed route');if(input.value.trim()===name)input.value='';qhChainNotice('toast.created');$('#chain-create-form')?.classList.add('hidden');if(currentSection==='chains')await loadChains();}
  catch(_){if(current())qhChainNotice('qh.room.unconfirmed');}finally{if(current()){qhChainCreateBusy=false;if(button)button.disabled=false;}}
}
async function openChain(id,notice=null){
  if(!canPerformProtectedAction()||!hasServerFeature('receivers')||!qhValidTrackId(id)||currentSection!=='chains'||qhChainWrites.has(id))return;
  cancelChainVolume();++qhChainTrackRead;const read=++qhChainRead,epoch=qhLibraryEpoch,current=()=>qhChainContext(id,epoch,read);_currentChainId=id;qhChainSnapshot=null;
  const detail=$('#chain-detail');detail?.classList.remove('hidden');qhChainLockUI(true);qhChainNotice('common.loading');
  for(const sel of ['#chain-detail-name','#chain-links','#qh-chain-track-results','#qh-chain-track-selected','#chain-master-vol-label']){const el=$(sel);if(el)el.textContent='—';}
  for(const sel of ['#chain-track-id','#qh-chain-track-query']){const el=$(sel);if(el)el.value='';}$('#chain-add-receiver')?.replaceChildren();
  try{const raw=await MichiAPI.chain(id);if(!current())return;if(!qhChainValid(raw,id))throw Error('Unconfirmed route');
    const links=raw.links,chain=raw.chain;qhChainSnapshot=raw;$('#chain-detail-name').textContent=chain.name||'—';$('#chain-track-id').value=qhValidTrackId(chain.track_id)?chain.track_id:'';
    const vol=qhChainCommonVolume(links),range=$('#chain-master-vol');range.value=vol===null?'50':String(vol);$('#chain-master-vol-label').textContent=vol===null?'—':String(vol)+'%';if(vol===null)qhLocaleBind(range,'aria-valuetext',()=>t('qh.chain.mixed_volume'));else{qhLocaleBindings.get(range)?.delete('aria-valuetext');range.setAttribute('aria-valuetext',String(vol)+'%');}
    renderChainLinks(links);qhChainLockUI(true);const selector=$('#chain-add-receiver');selector.replaceChildren();const option=document.createElement('option');option.value='';option.dataset.i18n='qh.room.receivers';option.textContent=t('qh.room.receivers');selector.append(option);
    try{const recvs=await qhRoomChoices();if(!current())return;for(const r of recvs){if(links.some(l=>l.receiver_id===r.receiver_id))continue;const opt=document.createElement('option');opt.value=r.receiver_id;qhLocaleBind(opt,'textContent',()=> (r.name||r.receiver_id)+' · '+t(r.presence==='verified_online'?'qh.room.present':'qh.room.unverified'));selector.append(opt);}qhChainNotice(notice||'qh.chain.details');}
    catch(_){if(current()){const warning=document.createElement('option');warning.value='';qhLocaleText(warning,'qh.room.selection_changed');selector.replaceChildren(warning);qhChainNotice(notice||'qh.room.selection_changed');}}
    if(current()){qhChainLockUI(false);range.disabled=!links.length;const selected=$('#qh-chain-track-selected');if(qhValidTrackId(chain.track_id)&&selected){try{const song=await MichiAPI.track(chain.track_id);if(current()&&$('#chain-track-id').value===chain.track_id&&song?.id===chain.track_id)selected.textContent=[song.title,song.artist].filter(Boolean).join(' · ')||'—';}catch(_){}}}
  }catch(_){if(current()){qhChainSnapshot=null;qhChainNotice('common.error');}}
}
function qhLeaveChains(){cancelChainVolume();++qhChainRead;++qhChainListRead;++qhChainTrackRead;qhChainSnapshot=null;_currentChainId=null;$('#chain-detail')?.classList.add('hidden');qhChainLockUI(false);}
function closeChainDetail(){qhLeaveChains();loadChains();}
function renderChainLinks(links){
  const container=$('#chain-links');if(!container)return;container.replaceChildren();if(!links.length){renderEmpty(container,fluentIcon('devices'),t('empty.no_links'),'','empty.no_links');return;}
  const id=_currentChainId,epoch=qhLibraryEpoch,read=qhChainRead;
  for(const l of links){const row=document.createElement('div');row.className='chain-link-card';const info=document.createElement('div'),name=document.createElement('strong'),meta=document.createElement('span');info.className='link-info';name.textContent=l.receiver_name||l.receiver_id;meta.className='detail';meta.textContent=Number.isFinite(l.delay_ms)?String(l.delay_ms)+' ms':'—';info.append(name,meta);row.append(info);
    const group=document.createElement('div');group.className='link-volume';const range=document.createElement('input'),label=document.createElement('span'),vol=qhChainPercent(l.volume);range.type='range';range.min='0';range.max='100';range.value=vol===null?'50':String(vol);label.textContent=vol===null?'—':String(vol)+'%';qhLocaleBind(range,'aria-label',()=>t('qh.chain.volume')+' · '+name.textContent);range.setAttribute('aria-valuetext',label.textContent);range.addEventListener('change',()=>{if(qhChainContext(id,epoch,read)&&row.isConnected)saveLinkVolume(l.id,id,range.value);});group.append(range,label);row.append(group);
    const remove=document.createElement('button');remove.type='button';remove.dataset.qhAction='chains.remove_link';remove.className='btn btn-ghost';remove.innerHTML=fluentIcon('dismiss');qhLocaleLabel(remove,'common.delete',' '+name.textContent);remove.addEventListener('click',()=>{if(qhChainContext(id,epoch,read)&&row.isConnected)removeLink(l.id,id,name.textContent);});row.append(remove);container.append(row);}
}
async function qhLoadChainTracks(){
  if(!canPerformProtectedAction()||!qhChainSnapshot)return;const id=_currentChainId,epoch=qhLibraryEpoch,read=qhChainRead,g=++qhChainTrackRead,current=()=>qhChainContext(id,epoch,read)&&g===qhChainTrackRead;
  const input=$('#qh-chain-track-query'),query=input?.value.trim()||'',box=$('#qh-chain-track-results');if(!box)return;qhReadNotice(box,'loading');
  try{const raw=await(query?MichiAPI.search(query):MichiAPI.tracks({limit:100}));if(!current())return;if(input?.value.trim()!==query){box.replaceChildren();return;}if(!qhTracksValid(raw))throw Error('Unconfirmed tracks');box.replaceChildren();const counts=new Map();for(const track of raw.tracks)counts.set(track.id,(counts.get(track.id)||0)+1);for(const track of raw.tracks.slice(0,100)){if(counts.get(track.id)!==1)continue;const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';b.textContent=[track.title,track.artist,track.album].filter(Boolean).join(' · ')||'—';b.addEventListener('click',()=>{if(current()&&b.isConnected&&!qhChainWrites.has(id)){$('#chain-track-id').value=track.id;$('#qh-chain-track-selected').textContent=b.textContent;qhChainNotice('qh.chain.track_selected');}});box.append(b);}if(!box.children.length)renderEmpty(box,fluentIcon('streaming'),t('qh.music.no_results'),'','qh.music.no_results');}
  catch(_){if(current())qhReadNotice(box,'error',qhLoadChainTracks);}
}
async function qhChainWrite(id,operation){
  if(!canPerformProtectedAction()||!hasServerFeature('receivers')||!qhValidTrackId(id)||_currentChainId!==id||currentSection!=='chains'||qhChainSnapshot?.chain?.id!==id)return;
  if(qhChainWrites.size){qhChainNotice('common.loading');return;}
  const epoch=qhLibraryEpoch,read=qhChainRead,token={},current=()=>qhChainContext(id,epoch,read)&&qhChainWrites.get(id)===token;qhChainWrites.set(id,token);cancelChainVolume();qhChainLockUI(true);qhChainNotice('common.loading');
  let notice='qh.room.unconfirmed';try{const before=await MichiAPI.chain(id);if(!current())return;if(!qhChainValid(before,id))throw Error('Route changed');notice=await operation(before,current);if(!current())return;}
  catch(_){}finally{if(qhChainWrites.get(id)===token)qhChainWrites.delete(id);if(qhChainContext(id,epoch,read)){qhChainLockUI(false);await openChain(id,notice);if(qhLinkCurrent(epoch)&&currentSection==='chains')loadChains();}}
}
async function addLink(){if(!canPerformProtectedAction())return;const id=_currentChainId,receiver=$('#chain-add-receiver')?.value;if(!receiver)return;
  return qhChainWrite(id,async(before,current)=>{const options=await qhRoomChoices();if(!current()||$('#chain-add-receiver')?.value!==receiver||before.links.some(l=>l.receiver_id===receiver)||!options.some(r=>r.receiver_id===receiver))return 'qh.room.selection_changed';const receipt=await MichiAPI.addChainLink(id,{receiver_id:receiver});if(!current()||!qhValidTrackId(receipt?.link?.id)||receipt.link.chain_id!==id||receipt.link.receiver_id!==receiver)return 'qh.room.unconfirmed';const after=await MichiAPI.chain(id);return qhChainValid(after,id)&&after.links.some(l=>l.id===receipt.link.id&&l.receiver_id===receiver)?'toast.created':'qh.room.unconfirmed';});
}
async function removeLink(linkId,chainId,name){if(!canPerformProtectedAction()||!qhValidTrackId(linkId)||_currentChainId!==chainId)return;const epoch=qhLibraryEpoch,read=qhChainRead;showModal(()=>t('common.delete'),()=>t('qh.chain.remove_help')+' '+(name||''),()=>t('common.delete'),()=>{if(qhChainContext(chainId,epoch,read))return qhChainWrite(chainId,async(before,current)=>{if(!before.links.some(l=>l.id===linkId))return 'qh.room.selection_changed';const receipt=await MichiAPI.removeChainLink(chainId,linkId);if(!current()||receipt?.status!=='deleted')return 'qh.room.unconfirmed';const after=await MichiAPI.chain(chainId);return qhChainValid(after,chainId)&&!after.links.some(l=>l.id===linkId)?'toast.deleted':'qh.room.unconfirmed';});});}
async function saveLinkVolume(linkId,chainId,val){const volume=qhChainPercent(val);if(volume===null||!qhValidTrackId(linkId))return;return qhChainWrite(chainId,async(before,current)=>{if(!before.links.some(l=>l.id===linkId))return 'qh.room.selection_changed';const receipt=await MichiAPI.updateChainLink(chainId,linkId,{volume});if(!current()||receipt?.status!=='updated')return 'qh.room.unconfirmed';const after=await MichiAPI.chain(chainId);return qhChainValid(after,chainId)&&after.links.some(l=>l.id===linkId&&l.volume===volume)?'qh.chain.volume_saved':'qh.room.unconfirmed';});}
async function setChainTrack(){if(!canPerformProtectedAction())return;const id=_currentChainId,trackId=$('#chain-track-id')?.value.trim();if(!qhValidTrackId(trackId)){qhChainNotice('qh.chain.track_required');return;}return qhChainWrite(id,async(before,current)=>{const track=await MichiAPI.track(trackId);if(!current()||track?.id!==trackId||$('#chain-track-id')?.value.trim()!==trackId)return 'qh.room.selection_changed';const receipt=await MichiAPI.request('/api/v1/chains/'+id,{method:'PUT',body:{track_id:trackId}});if(!current()||receipt?.status!=='updated')return 'qh.room.unconfirmed';const after=await MichiAPI.chain(id);return qhChainValid(after,id)&&after.chain.track_id===trackId?'toast.updated':'qh.room.unconfirmed';});}
function qhChainPlayResult(r,id){if(r?.chain_id!==id||r.status!=='accepted'||r.lifecycle!=='preparing'||!Number.isSafeInteger(r.active_links)||!Number.isSafeInteger(r.configured_links)||r.active_links<0||r.configured_links<1||r.active_links>r.configured_links)return 'qh.room.unconfirmed';return r.active_links===0?'qh.chain.no_active':r.active_links<r.configured_links?'qh.chain.preparing_partial':'qh.chain.preparing';}
async function playChain(){if(!canPerformProtectedAction())return;const id=_currentChainId;return qhChainWrite(id,async(before,current)=>{if(!before.links.length)return 'empty.no_links';if(!qhValidTrackId(before.chain.track_id))return 'qh.chain.track_required';const response=await MichiAPI.playChain(id);return current()?qhChainPlayResult(response,id):'qh.room.unconfirmed';});}
async function stopChain(){const id=_currentChainId,epoch=qhLibraryEpoch,read=qhChainRead;if(!canPerformProtectedAction()||!qhValidTrackId(id))return;showModal(()=>t('qh.chain.stop'),()=>t('qh.chain.stop_help'),()=>t('qh.chain.stop'),()=>{if(qhChainContext(id,epoch,read))return qhChainWrite(id,async(before,current)=>{const output=await MichiAPI.getPlaybackOutput();if(!current()||!qhOutputMatches(output?.output,'chain',id))return 'qh.chain.stop_other';const reply=await MichiAPI.stopChain(id);if(!current()||reply?.chain_id!==id||!Number.isSafeInteger(reply.stopped_count)||reply.stopped_count<0||!Number.isSafeInteger(reply.failed_count)||reply.failed_count<0)return 'qh.room.unconfirmed';return reply.status==='partial'||reply.failed_count>0?'qh.room.partial':reply.status==='stopped'&&reply.failed_count===0&&reply.stopped_count===before.links.length?'qh.room.stop_reported':'qh.room.unconfirmed';});});}
var _chainVolTimeout = null;
var _chainVolumeGeneration = 0;
function cancelChainVolume(){++_chainVolumeGeneration;if(_chainVolTimeout!==null)clearTimeout(_chainVolTimeout);_chainVolTimeout=null;}
function qhChainVolumeResult(reply,volume,before,after,id){
  if(reply?.requested_volume!==volume||!Array.isArray(reply.links)||!qhChainValid(after,id)||!before.links.length)return 'qh.room.unconfirmed';
  const ids=before.links.map(l=>l.receiver_id);if(new Set(ids).size!==ids.length||reply.links.length!==ids.length||ids.some(rid=>reply.links.filter(l=>l.receiver_id===rid).length!==1))return 'qh.room.unconfirmed';
  if(reply.status==='partial'||reply.status==='failed')return 'qh.chain.volume_partial';
  if(reply.status!=='success'||!reply.links.every(l=>l.status==='updated'&&l.effective_volume===volume)||after.links.length!==before.links.length||!before.links.every(l=>after.links.some(a=>a.id===l.id&&a.receiver_id===l.receiver_id&&a.volume===volume)))return 'qh.room.unconfirmed';return 'qh.chain.volume_reported';
}
function setChainVolume(val){
  const chainId=_currentChainId,volume=qhChainPercent(val),epoch=qhLibraryEpoch,read=qhChainRead;if(volume===null||!qhChainSnapshot||!qhChainContext(chainId,epoch,read)||!canPerformProtectedAction()||qhChainWrites.has(chainId))return;
  const label=$('#chain-master-vol-label');if(label)qhLocaleBind(label,'textContent',()=>String(volume)+'% · '+t('common.loading'));cancelChainVolume();const generation=_chainVolumeGeneration;
  _chainVolTimeout=setTimeout(async()=>{_chainVolTimeout=null;if(generation!==_chainVolumeGeneration||!qhChainContext(chainId,epoch,read))return;await qhChainWrite(chainId,async(before,current)=>{if(!before.links.length)return 'empty.no_links';const reply=await MichiAPI.setChainVolume(chainId,volume);if(!current())return 'qh.room.unconfirmed';const after=await MichiAPI.chain(chainId);return qhChainVolumeResult(reply,volume,before,after,chainId);});},200);
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetChainSession(){
  cancelChainVolume();
  _currentChainId = null;
}

// ── Keyboard shortcuts ─────────────────────────────────────────
document.addEventListener('keydown', function (e) {
  if(e.defaultPrevented||e.altKey||e.repeat||e.isComposing)return;
  if ((e.ctrlKey||e.metaKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    var si = $('#search-input');
    if (si) { si.focus(); si.select(); }
  }
  if (e.key === ' ' && !e.ctrlKey&&!e.metaKey&&!e.target.closest('input, textarea, select, button, a, summary, [role="button"], [contenteditable="true"]')) {
    if(AuthSession.state!=='authenticated')return;
    e.preventDefault();
    playPause();
  }
});

// ── Update Subsystem ───────────────────────────────────────────
function renderUpdateStatus(info) {
  if (!info) return;
  const state=qhUpdateState(info),badge=$('#update-status-badge'),current=$('#update-current-version'),sel=$('#update-channel-select');
  if(current)current.textContent=typeof info.current_version==='string'&&info.current_version.trim()?info.current_version:'—';
  if(sel&&['stable','preview'].includes(info.channel)&&!sel.dataset.userChanged)sel.value=info.channel;
  if(badge){badge.className='badge '+(state==='up_to_date'?'format':state==='unknown'||state==='check_failed'?'disabled':'warning');qhLocaleText(badge,state==='unknown'?'qh.service.unknown':'update.'+(state==='update_available'?'available':state));}
  const details=$('#update-details'),latest=$('#update-latest-version'),published=$('#update-published-date'),link=$('#update-release-link');
  const show=['up_to_date','update_available','stale_cache'].includes(state)&&typeof info.latest_version==='string'&&!!info.latest_version;
  if(details)details.style.display=show?'flex':'none';if(latest)latest.textContent=show?info.latest_version:'';
  if(published)qhLocaleBind(published,'textContent',()=>show&&typeof info.published_at==='string'&&Number.isFinite(Date.parse(info.published_at))?new Date(info.published_at).toLocaleDateString(document.documentElement?.lang||'en'):'');
  const url=show?qhReleaseURL(info.release_url):null;if(link){link.removeAttribute('href');if(url)link.href=url;link.style.display=url?'inline-flex':'none';}
  const row=$('#update-guidance-row'),guidance=$('#update-guidance');
  const platform=typeof info.deployment_platform==='string'?info.deployment_platform.toLowerCase():null;
  const guides={zimaos:'qh.update.guide_zimaos',casaos:'qh.update.guide_casaos',docker:'qh.update.guide_docker'};
  const instructionKey=platform!==null&&typeof info.instructions==='string'&&info.instructions.trim()&&state!=='unknown'?(Object.hasOwn(guides,platform)?guides[platform]:'qh.update.guide_generic'):null;
  if(row)row.style.display=instructionKey?'flex':'none';if(guidance){if(instructionKey)qhLocaleText(guidance,instructionKey);else qhLocaleValue(guidance,'');}
  const last=$('#qh-update-last');if(last)qhLocaleBind(last,'textContent',()=>typeof info.last_checked_at==='string'&&Number.isFinite(Date.parse(info.last_checked_at))?fmtDate(info.last_checked_at):'—');
}
let qhUpdateRead=0,qhUpdateOp=null;
function qhUpdateState(info){
  if(!['stable','preview'].includes(info?.channel))return 'unknown';
  if(info.status==='check_failed'||info.status==='stale_cache')return info.status;
  if(typeof info.latest_version!=='string'||!info.latest_version.trim())return 'unknown';
  if(info.status==='update_available'&&info.update_available===true)return 'update_available';
  if(info.status==='up_to_date'&&info.update_available===false)return 'up_to_date';return 'unknown';
}
function qhReleaseURL(raw){try{const u=new URL(raw);return u.protocol==='https:'&&u.hostname==='github.com'&&!u.username&&!u.password&&!u.port&&u.pathname.startsWith('/pitydah/michi-micro-server/releases/')?u.href:null;}catch(_){return null;}}
function qhResetUpdate(){++qhUpdateRead;qhUpdateOp=null;renderUpdateStatus({});const sel=$('#update-channel-select'),btn=$('#update-check-btn');if(sel){sel.disabled=true;delete sel.dataset.userChanged;}if(btn){btn.disabled=true;btn.textContent=t('settings.check_updates');}}
async function qhQueryUpdate(channel,explicit){
  if(AuthSession.state!=='authenticated'||qhUpdateOp)return;
  const sel=$('#update-channel-select'),btn=$('#update-check-btn');if(channel&&!['stable','preview'].includes(channel))return;
  if(channel&&sel)sel.dataset.userChanged='true';const chosen=channel||(sel?.dataset.userChanged?sel.value:undefined);if(chosen&&!['stable','preview'].includes(chosen))return;
  const epoch=qhLibraryEpoch,read=++qhUpdateRead,op={};qhUpdateOp=op;const current=()=>qhLinkCurrent(epoch)&&read===qhUpdateRead&&qhUpdateOp===op;
  if(btn)btn.disabled=true;if(sel)sel.disabled=true;renderUpdateStatus({});qhServiceMessage('#update-status-badge','update.checking');
  try{const info=explicit?await MichiAPI.updateCheck({channel:chosen||'stable'}):await MichiAPI.updateStatus(chosen);if(!current())return;if(!info||chosen&&info.channel!==chosen)throw Error('Mismatched channel');renderUpdateStatus(info);}
  catch(_){if(current())renderUpdateStatus({status:'check_failed',channel:chosen||'stable'});}
  finally{if(current()){qhUpdateOp=null;if(sel){sel.disabled=false;sel.querySelector('option[value=""]')?.remove();if(!['stable','preview'].includes(sel.value))sel.value='stable';}if(btn){btn.disabled=false;btn.textContent=t('settings.check_updates');}}}
}
function checkUpdateStatus(channel){qhMaintenanceLock();return qhQueryUpdate(channel,false);}
function checkForUpdates(){const sel=$('#update-channel-select');return qhQueryUpdate(sel?.value||'stable',true);}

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

// K18: static UI actions, no eval or executable markup for migrated controls.
const QH_STATIC_ACTIONS=Object.freeze({
  'toggle-navigation-false': function(event) { toggleNavigation(false); },
  'show-section-dashboard': function(event) { showSection('dashboard'); },
  'show-section-library': function(event) { if (event && event.currentTarget && event.currentTarget.dataset && event.currentTarget.dataset.qhHeroMode === 'signin') { openAuthModal(); return; } showSection('library'); },
  'show-section-playlists': function(event) { showSection('playlists'); },
  'show-section-broadcast': function(event) { showSection('broadcast'); },
  'show-section-scan': function(event) { showSection('scan'); },
  'show-section-michilink': function(event) { showSection('michilink'); },
  'show-section-status': function(event) { showSection('status'); },
  'show-section-settings': function(event) { showSection('settings'); },
  'show-section-history': function(event) { showSection('history'); },
  'show-section-chains': function(event) { showSection('chains'); },
  'toggle-navigation': function(event) { toggleNavigation(); },
  'toggle-sidebar-collapse': function(event) { toggleSidebarCollapse(); },
  'qh-library-mode-songs': function(event) { qhSwitchLibraryMode('songs'); },
  'qh-library-mode-albums': function(event) { qhSwitchLibraryMode('albums'); },
  'qh-reload-stale-catalog': function(event) { qhReloadStaleCatalog(); },
  'qh-clear-queue': function(event) { qhClearQueue(); },
  'inspect-aircat-push-session': function(event) { if (typeof inspectAirCatPushSession === 'function') inspectAirCatPushSession(); },
  'load-transfer-center': function(event) { if (typeof loadTransferCenter === 'function') loadTransferCenter(); },
  'toggle-theme': function(event) { toggleTheme(); },
  'handle-scan': function(event) { handleScan(); },
  'discover-devices-false': function(event) { discoverDevices(false); },
  'test-michi-link': function(event) { testMichiLink(); },
  'play-pause': function(event) { playPause(); },
  'qh-open-transfer-center-upload': function(event) { showSection('michilink'); if (typeof loadTransferCenter === 'function') loadTransferCenter(); qhFocusTransferUpload(); },
  'generate-home-enrollment-qr': function(event) { generateHomeEnrollmentQr(); },
  'refresh-home-enrollment-requests': function(event) { refreshHomeEnrollmentRequests(); },
  'load-pairing-sessions': function(event) { loadPairingSessions(); },
  'generate-qr': function(event) { generateQR(); },
  'copy-server-url': function(event) { copyServerUrl(); },
  'load-air-cat-status': function(event) { loadAirCatStatus(); },
  'load-discovery-diagnostics': function(event) { loadDiscoveryDiagnostics(); },
  'qh-open-playlist-composer-songs': function(event) { showSection('playlists'); qhOpenPlaylistComposerWithSongs(); qhLoadPlaylistPicker(); },
  'create-smart-playlist': function(event) { createSmartPlaylist(); },
  'download-backup': function(event) { downloadBackup(); },
  'add-source': function(event) { addSource(); },
  'set-theme-dark-true': function(event) { setTheme('dark', true); },
  'set-theme-light-true': function(event) { setTheme('light', true); },
  'set-theme-system-true': function(event) { setTheme('system', true); },
  'upload-file': function(event) { uploadFile(); },
  'qh-load-playlist-picker': function(event) { qhLoadPlaylistPicker(); },
  'qh-fill-handoff': function(event) { qhFillHandoff(); },
  'show-output-selector-modal-true': function(event) { showOutputSelectorModal(true); },
  'qh-confirm-handoff': function(event) { qhConfirmHandoff(); },
  'transfer-handoff': function(event) { transferHandoff(); },
  'qh-load-room-picker': function(event) { qhLoadRoomPicker(); },
  'create-room-group': function(event) { createRoomGroup(); },
  'load-integrations': function(event) { loadIntegrations(); },
  'save-listen-brainz-token': function(event) { saveListenBrainzToken(); },
  'test-listen-brainz': function(event) { testListenBrainz(); },
  'disconnect-listen-brainz': function(event) { disconnectListenBrainz(); },
  'save-last-fm-token': function(event) { saveLastFmToken(); },
  'test-last-fm': function(event) { testLastFm(); },
  'disconnect-last-fm': function(event) { disconnectLastFm(); },
  'set-webhook': function(event) { setWebhook(); },
  'test-webhook': function(event) { testWebhook(); },
  'delete-webhook': function(event) { deleteWebhook(); },
  'create-snapshot': function(event) { createSnapshot(); },
  'restore-backup': function(event) { restoreBackup(); },
  'verify-integrity': function(event) { verifyIntegrity(); },
  'add-sync-peer': function(event) { addSyncPeer(); },
  'load-diagnostics': function(event) { loadDiagnostics(); },
  'load-jobs': function(event) { loadJobs(); },
  'export-history': function(event) { exportHistory(); },
  'clear-history': function(event) { clearHistory(); },
  'create-chain': function(event) { createChain(); },
  'play-chain': function(event) { playChain(); },
  'stop-chain': function(event) { stopChain(); },
  'qh-load-chain-tracks': function(event) { qhLoadChainTracks(); },
  'set-chain-track': function(event) { setChainTrack(); },
  'add-link': function(event) { addLink(); },
  'toggle-output-target': function(event) { toggleOutputTarget(); },
  'toggle-shuffle': function(event) { toggleShuffle(); },
  'toggle-repeat': function(event) { toggleRepeat(); },
  'submit-auth': function(event) { if (event && typeof event.preventDefault === 'function') event.preventDefault(); submitAuth(); },
  'handle-logout': function(event) { handleLogout(); },
  'close-receiver-diagnostics-modal': function(event) { closeReceiverDiagnosticsModal(); },

  'open-auth-modal': function(event) { openAuthModal(); },
  'qh-return-catalog': function(event) { qhReturnCatalog(); },
  'refresh-home-roster': function(event) { refreshHomeRoster(); },
  'load-ecosystem-devices': function(event) { loadEcosystemDevices(); },
  'switch-playlist-tab-browse': function(event) { switchPlaylistTab('browse'); },
  'switch-playlist-tab-smart': function(event) { switchPlaylistTab('smart'); },
  'switch-playlist-tab-backup': function(event) { switchPlaylistTab('backup'); },
  'qh-close-episodes': function(event) { qhCloseEpisodes(); },
  'switch-settings-tab-this-value': function(event) { switchSettingsTab(this.value); },
  'switch-settings-tab-overview': function(event) { switchSettingsTab('overview'); },
  'switch-settings-tab-general': function(event) { switchSettingsTab('general'); },
  'switch-settings-tab-library': function(event) { switchSettingsTab('library'); },
  'switch-settings-tab-streaming': function(event) { switchSettingsTab('streaming'); },
  'switch-settings-tab-devices': function(event) { switchSettingsTab('devices'); },
  'switch-settings-tab-integrations': function(event) { switchSettingsTab('integrations'); },
  'switch-settings-tab-maintenance': function(event) { switchSettingsTab('maintenance'); },
  'switch-settings-tab-advanced': function(event) { switchSettingsTab('advanced'); },
  'set-language-this-value': function(event) { setLanguage(this.value); },
  'save-setting-cover-art-enabled-this-value-true': function(event) { saveSetting('cover_art_enabled', this.value === 'true'); },
  'save-setting-sidebar-collapsed-this-value-true': function(event) { saveSetting('sidebar_collapsed', this.value === 'true'); },
  'if-event-key-enter-event-prevent-default-qh-load-playlist-picker': function(event) { if(event.key==='Enter'){event.preventDefault();qhLoadPlaylistPicker()}; },
  'qh-reset-picker': function(event) { qhResetPicker(); },
  'save-setting-stream-profile-this-value': function(event) { saveSetting('stream_profile', this.value); },
  'save-setting-format-policy-this-value': function(event) { saveSetting('format_policy', this.value); },
  'save-setting-max-remote-bitrate-parse-int-this-value-10': function(event) { saveSetting('max_remote_bitrate', parseInt(this.value, 10)); },
  'qh-request-setting-change-scrobble-enabled-this-value-true': function(event) { qhRequestSettingChange('scrobble_enabled', this.value === 'true'); },
  'check-update-status-this-value': function(event) { checkUpdateStatus(this.value); },
  'check-for-updates': function(event) { checkForUpdates(); },
  'qh-request-setting-change-auto-backup-enabled-this-value-true': function(event) { qhRequestSettingChange('auto_backup_enabled', this.value === 'true'); },
  'save-setting-backup-max-keep-this-value-na-n-number-this-value': function(event) { saveSetting('backup_max_keep', this.value === '' ? NaN : Number(this.value)); },
  'save-setting-resource-profile-this-value': function(event) { saveSetting('resource_profile', this.value); },
  'save-setting-job-max-concurrent-this-value-na-n-number-this-value': function(event) { saveSetting('job_max_concurrent', this.value === '' ? NaN : Number(this.value)); },
  'qh-request-setting-change-remote-sync-this-value-true': function(event) { qhRequestSettingChange('remote_sync', this.value === 'true'); },
  'qh-request-setting-change-dev-mode-this-value-true': function(event) { qhRequestSettingChange('dev_mode', this.value === 'true'); },
  'save-setting-sync-name-this-value-trim': function(event) { saveSetting('sync_name', this.value.trim()); },
  'save-setting-reconnect-delay-max-this-value-na-n-number-this-value': function(event) { saveSetting('reconnect_delay_max', this.value === '' ? NaN : Number(this.value)); },
  'show-create-chain': function(event) { showCreateChain(); },
  'hide-create-chain': function(event) { hideCreateChain(); },
  'close-chain-detail': function(event) { closeChainDetail(); },
  'set-chain-volume-this-value': function(event) { setChainVolume(this.value); },
  'qh-chain-track-selected-text-content': function(event) { $('#qh-chain-track-selected').textContent='—'; },
  'qh-toggle-player-false': function(event) { qhTogglePlayer(false); },
  'qh-toggle-player-true': function(event) { qhTogglePlayer(true); },
  'close-modal': function(event) { closeModal(); },
  'event-stop-propagation': function(event) { event.stopPropagation(); },
  'close-auth-modal': function(event) { closeAuthModal(); },
  'switch-auth-tab-login': function(event) { switchAuthTab('login'); },
  'switch-auth-tab-register': function(event) { switchAuthTab('register'); },
  'close-track-detail-modal': function(event) { closeTrackDetailModal(); },
});
const qhStaticBound=new WeakMap();
function qhBindStaticActions(){
  if(typeof bindMichiHomeQrControls==='function')bindMichiHomeQrControls();
  const authForm=document.getElementById('auth-form-container');
  if(authForm&&authForm.tagName==='FORM'&&!qhStaticBound.has(authForm)){
    authForm.addEventListener('submit',function(event){event.preventDefault();if(typeof submitAuth==='function')submitAuth();});
    qhStaticBound.set(authForm,new Set(['submit']));
  }
  const settingsRail=document.querySelector('.settings-rail-nav[role="tablist"]');
  if(settingsRail&&!qhStaticBound.has(settingsRail)){
    settingsRail.addEventListener('keydown',function(event){
      const tabs=Array.from(settingsRail.querySelectorAll('[role="tab"]'));
      const idx=tabs.indexOf(document.activeElement);
      if(idx===-1||!tabs.length)return;
      let next=-1;
      if(event.key==='ArrowDown'||event.key==='ArrowRight')next=(idx+1)%tabs.length;
      else if(event.key==='ArrowUp'||event.key==='ArrowLeft')next=(idx-1+tabs.length)%tabs.length;
      else if(event.key==='Home')next=0;
      else if(event.key==='End')next=tabs.length-1;
      if(next>=0){
        event.preventDefault();
        tabs[next].focus();
        const stab=tabs[next].getAttribute('data-stab');
        if(stab&&typeof switchSettingsTab==='function')switchSettingsTab(stab);
      }
    });
    qhStaticBound.set(settingsRail,new Set(['keydown']));
  }
  for(const eventName of ['click','change','input','keydown']){
    for(const node of document.querySelectorAll('[data-qh-'+eventName+']')){
      const bound=qhStaticBound.get(node)||new Set();if(bound.has(eventName))continue;
      const key=node.getAttribute('data-qh-'+eventName);
      if(!Object.hasOwn(QH_STATIC_ACTIONS,key))continue;
      node.addEventListener(eventName,QH_STATIC_ACTIONS[key]);bound.add(eventName);qhStaticBound.set(node,bound);
    }
  }
}
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',qhBindStaticActions,{once:true});else qhBindStaticActions();
let _qhNetListenersBound=false;
if(typeof window!=='undefined'&&!_qhNetListenersBound){
  _qhNetListenersBound=true;
  window.addEventListener('offline',function(){if(typeof qhHandleNetworkOffline==='function')qhHandleNetworkOffline();});
  window.addEventListener('online',function(){if(typeof qhHandleNetworkOnline==='function')qhHandleNetworkOnline();});
}
