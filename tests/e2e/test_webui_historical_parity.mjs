import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../../crates/michi-api/static/app.js', import.meta.url), 'utf8');

function slice(startMarker, endMarker) {
  const i = src.indexOf(startMarker);
  const j = src.indexOf(endMarker, i + startMarker.length);
  assert.ok(i >= 0 && j > i, `Expected slice markers ${startMarker} ... ${endMarker}`);
  return src.slice(i, j);
}

function makeClassList() {
  const set = new Set();
  return {
    add: (...c) => c.forEach(x => set.add(x)),
    remove: (...c) => c.forEach(x => set.delete(x)),
    toggle: (c, force) => {
      const on = typeof force === 'boolean' ? force : !set.has(c);
      if (on) set.add(c); else set.delete(c);
      return on;
    },
    contains: c => set.has(c),
  };
}

test('FG02-1: computeBytesSha256 matches NIST SHA-256 vector ("abc") without SubtleCrypto', () => {
  const ctx = vm.createContext({ Uint8Array, Uint32Array, DataView, ArrayBuffer });
  vm.runInContext(slice('function computeBytesSha256(', 'async function computeFileSha256Streaming('), ctx);
  const hash = ctx.computeBytesSha256(new TextEncoder().encode('abc'));
  assert.equal(hash, 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
});

test('FG02-2: MichiAPI chunked resumable upload & canonical updateEpisode routes', async () => {
  const calls = [];
  const ctx = vm.createContext({
    AbortController,
    Headers,
    FormData,
    setTimeout,
    clearTimeout,
    URLSearchParams,
    encodeURIComponent,
    console,
    window: {},
    document: {},
    AuthSession: {
      state: 'authenticated',
      generation: 1,
      trackController: () => {},
      untrackController: () => {},
      handleUnauthorized: () => {},
    },
    fetch: async (url, init = {}) => {
      calls.push({ url, method: init.method || 'GET', body: init.body ? JSON.parse(init.body) : null });
      return {
        ok: true,
        status: 200,
        headers: { get: () => 'application/json' },
        json: async () => ({ status: 'ok' }),
        text: async () => '{"status":"ok"}',
      };
    },
  });
  ctx.window = ctx;
  const apiEnd = "rollbackImportSession(sessionId) { return this.request('/api/v1/import/rollback/' + sessionId, { method: 'POST' }); },\n};";
  vm.runInContext(slice('function qhCreateRequestScope(', apiEnd) + apiEnd + '\nthis.MichiAPI = MichiAPI;', ctx);

  await ctx.MichiAPI.syncUploadInit({ filename: 'sample.flac', total_size: 4096, chunk_size: 4096, sha256: 'a'.repeat(64) });
  await ctx.MichiAPI.syncUploadChunk('up-42', { chunk_index: 0, data_b64: 'AAAA', sha256: 'b'.repeat(64) });
  await ctx.MichiAPI.syncUploadStatus('up-42');
  await ctx.MichiAPI.updateEpisode('ep-123', 45000, false);

  assert.equal(calls[0].url, '/api/v1/sync/upload/init');
  assert.equal(calls[0].method, 'POST');
  assert.equal(calls[0].body.filename, 'sample.flac');
  assert.equal(calls[1].url, '/api/v1/sync/upload/up-42/chunk');
  assert.equal(calls[1].method, 'POST');
  assert.equal(calls[1].body.chunk_index, 0);
  assert.equal(calls[2].url, '/api/v1/sync/upload/up-42/status');
  assert.equal(calls[2].method, 'GET');
  assert.equal(calls[3].url, '/api/v1/sources/episodes/ep-123');
  assert.equal(calls[3].method, 'PUT');
  assert.equal(calls[3].body.position_ms, 45000);
});

test('FG02-3: applyCoverArtPreference and applySidebarPreference update DOM attributes & body classes', () => {
  const rootAttrs = new Map();
  const bodyClassList = makeClassList();
  const sidebarClassList = makeClassList();
  const ctx = vm.createContext({
    window: {},
    document: {
      documentElement: {
        setAttribute: (k, v) => rootAttrs.set(k, v),
        getAttribute: k => rootAttrs.get(k) ?? null,
      },
      body: { classList: bodyClassList },
    },
    $: sel => (sel === '#sidebar' ? { classList: sidebarClassList } : null),
  });
  vm.runInContext(slice('function applyCoverArtPreference(', '// WUI-K14-DEV10:'), ctx);

  ctx.applyCoverArtPreference(false);
  assert.equal(rootAttrs.get('data-cover-art'), 'false');
  assert.equal(bodyClassList.contains('hide-cover-art'), true);

  ctx.applyCoverArtPreference(true);
  assert.equal(rootAttrs.get('data-cover-art'), 'true');
  assert.equal(bodyClassList.contains('hide-cover-art'), false);

  ctx.applySidebarPreference(true);
  assert.equal(rootAttrs.get('data-sidebar-collapsed'), 'true');
  assert.equal(bodyClassList.contains('sidebar-collapsed'), true);
  assert.equal(sidebarClassList.contains('collapsed'), true);

  ctx.applySidebarPreference(false);
  assert.equal(rootAttrs.get('data-sidebar-collapsed'), 'false');
  assert.equal(bodyClassList.contains('sidebar-collapsed'), false);
  assert.equal(sidebarClassList.contains('collapsed'), false);
});

test('FG02-4: failed audio.play() in playEpisode never marks episode played or sets active track', async () => {
  let updateEpisodeCalls = 0;
  let broadcastSetCalls = 0;
  const toasts = [];
  const fakeAudio = {
    src: '',
    currentTime: 0,
    play: () => Promise.reject(new Error('NotAllowedError')),
  };
  const ctx = vm.createContext({
    AuthSession: { state: 'authenticated' },
    State: { currentTrack: null },
    qhLibraryEpoch: 1,
    qhBroadcastPlayRead: 0,
    canPerformProtectedAction: () => true,
    qhValidTrackId: id => /^[0-9a-f-]{36}$/i.test(id),
    qhStartBrowserSource: () => {},
    getAudio: () => fakeAudio,
    qhSetBroadcastTrack: () => { broadcastSetCalls++; },
    MichiAPI: { updateEpisode: async () => { updateEpisodeCalls++; } },
    updateNowPlaying: () => {},
    updateMiniPlayer: () => {},
    updatePlaybackControlsUI: () => {},
    updatePlayButtons: () => {},
    showToast: (...a) => toasts.push(a),
    t: k => k,
  });
  vm.runInContext(slice('var _episodeProgressTimeout = null;', '// Session reset boundary;'), ctx);

  await assert.rejects(
    () => ctx.playEpisode('11111111-1111-4111-8111-111111111111', 5000),
    /NotAllowedError/
  );
  assert.equal(updateEpisodeCalls, 0);
  assert.equal(broadcastSetCalls, 0);
  assert.equal(toasts.length, 1);
  assert.equal(toasts[0][1], true);
});

test('FG02-5: auth perimeter blocks anonymous/disabled toggleStar and handleSearch without protected calls', async () => {
  let starCalls = 0;
  let searchCalls = 0;
  let authModalOpens = 0;
  const toasts = [];
  const ctx = vm.createContext({
    window: {},
    AuthSession: { state: 'anonymous' },
    State: { tracks: [{ id: '11111111-1111-4111-8111-111111111111', starred: false }] },
    qhLibraryEpoch: 1,
    qhViewRead: 0,
    qhTrackMutations: new Map(),
    qhValidTrackId: () => true,
    currentSection: 'dashboard',
    showSection: () => {},
    qhReturnCatalog: () => {},
    qhRenderLibrary: () => {},
    $: () => ({ value: 'jazz' }),
    t: k => k,
    showToast: (...a) => toasts.push(a),
    openAuthModal: () => { authModalOpens++; },
    MichiAPI: {
      starTrack: async () => { starCalls++; },
      search: async () => { searchCalls++; return { tracks: [] }; },
      searchAdvanced: async () => { searchCalls++; return { tracks: [] }; },
    },
  });
  vm.runInContext(slice('function canPerformProtectedAction(', 'function openAuthModal('), ctx);
  vm.runInContext(slice('async function toggleStar(', 'document.addEventListener(\'keydown\', (e) => {'), ctx);

  // Anonymous toggleStar -> 0 network calls, track remains unstarred, opens auth modal
  await ctx.toggleStar(0);
  assert.equal(starCalls, 0);
  assert.equal(ctx.State.tracks[0].starred, false);
  assert.equal(authModalOpens, 1);

  // Anonymous handleSearch -> 0 network calls, opens auth modal
  await ctx.handleSearch('jazz');
  assert.equal(searchCalls, 0);
  assert.equal(authModalOpens, 2);

  // Disabled auth handleSearch -> 0 network calls, does NOT open auth modal
  ctx.AuthSession.state = 'disabled';
  await ctx.handleSearch('jazz');
  assert.equal(searchCalls, 0);
  assert.equal(authModalOpens, 2);
  assert.ok(toasts.some(x => x[2] === 'auth.signin_required'));
  assert.ok(toasts.some(x => x[2] === 'auth.disabled_notice'));
});
