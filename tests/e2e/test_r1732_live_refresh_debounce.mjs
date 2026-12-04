// R1.7.3.2 Fase B — Deterministic tests for Live Event Refresh Debounce & Out-of-Order Fencing
// Extracts and runs the REAL `createLiveRefreshCoordinator` from `crates/michi-api/static/app.js`
// plus verifies real function wiring and out-of-order response fencing across all 9 required scenarios.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import vm from 'node:vm';

const APP_JS_PATH = path.resolve(
  path.dirname(new URL(import.meta.url).pathname),
  '../../crates/michi-api/static/app.js',
);
const appSource = fs.readFileSync(APP_JS_PATH, 'utf8');

function extractCoordinatorFactory() {
  const start = appSource.indexOf('function createLiveRefreshCoordinator(');
  assert.ok(start !== -1, 'createLiveRefreshCoordinator must exist in app.js');
  const endMarker = '\nif (typeof window !== \'undefined\') {';
  const end = appSource.indexOf(endMarker, start);
  assert.ok(end !== -1, 'createLiveRefreshCoordinator block end marker not found');
  const fnSource = appSource.slice(start, end);
  const sandbox = { Promise, Object, console, setTimeout, clearTimeout };
  vm.runInNewContext(fnSource, sandbox);
  assert.equal(typeof sandbox.createLiveRefreshCoordinator, 'function');
  return sandbox.createLiveRefreshCoordinator;
}

const createLiveRefreshCoordinator = extractCoordinatorFactory();

function makeFakeClock() {
  let now = 0;
  let nextId = 1;
  const timers = new Map();
  return {
    now() {
      return now;
    },
    setTimeout(fn, ms) {
      const id = nextId++;
      timers.set(id, { fn, at: now + ms });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
    advance(ms) {
      now += ms;
      while (true) {
        let ready = null;
        for (const [id, entry] of timers.entries()) {
          if (entry.at <= now && (!ready || entry.at < ready.entry.at)) {
            ready = { id, entry };
          }
        }
        if (!ready) break;
        timers.delete(ready.id);
        ready.entry.fn();
      }
    },
    pendingCount() {
      return timers.size;
    },
  };
}

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function drainMicrotasks(rounds = 8) {
  for (let i = 0; i < rounds; i++) {
    await Promise.resolve();
  }
}

test('0. app.js wires real loader functions (no dead function names)', () => {
  assert.ok(appSource.includes('async function loadPairingSessions()'));
  assert.ok(appSource.includes('async function loadEcosystemDevices()'));
  assert.ok(appSource.includes('async function refreshHomeEnrollmentRequests()'));
  assert.ok(appSource.includes('async function refreshHomeRoster()'));
  assert.ok(appSource.includes('async function loadHomeTrustInfo()'));
  assert.ok(!appSource.includes('loadHomeEnrollmentPending'), 'dead loader name must not remain');
  assert.ok(!appSource.includes('loadPairedDevices'), 'dead loader name must not remain');
  assert.ok(!appSource.includes('loadHomeMembers'), 'dead loader name must not remain');
  assert.ok(appSource.includes('_pairingSessionsReqSeq'), 'loadPairingSessions must fence out-of-order responses');
  assert.ok(appSource.includes('_homeEnrollmentsReqSeq'), 'refreshHomeEnrollmentRequests must fence out-of-order responses');
});

test('1. Pairing -> Home within debounce window executes BOTH categories (zero drop)', async () => {
  const clock = makeFakeClock();
  const calls = [];
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => { calls.push('pairing'); },
      home_enrollment: () => { calls.push('home_enrollment'); },
    },
    { delayMs: 150, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout },
  );

  coord.schedule('pairing');
  clock.advance(50);
  coord.schedule('home_enrollment');
  clock.advance(149);
  assert.deepEqual(calls, []);
  clock.advance(1);
  await drainMicrotasks();
  assert.deepEqual(calls, ['pairing', 'home_enrollment']);
});

test('2. Home -> Pairing within debounce window executes BOTH categories (zero drop)', async () => {
  const clock = makeFakeClock();
  const calls = [];
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => { calls.push('pairing'); },
      home_enrollment: () => { calls.push('home_enrollment'); },
    },
    { delayMs: 150, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout },
  );

  coord.schedule('home_enrollment');
  clock.advance(40);
  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.deepEqual(calls, ['pairing', 'home_enrollment']);
});

test('3. Multiple concurrent events across categories coalesce cleanly without unbounded duplicates', async () => {
  const clock = makeFakeClock();
  const counts = { pairing: 0, home_enrollment: 0 };
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => { counts.pairing += 1; },
      home_enrollment: () => { counts.home_enrollment += 1; },
    },
    { delayMs: 150, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout },
  );

  for (let i = 0; i < 10; i++) {
    coord.schedule('pairing');
    coord.schedule('home_enrollment');
  }
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(counts.pairing, 1);
  assert.equal(counts.home_enrollment, 1);
});

test('4. Repeated events of same category collapse into single debounced request', async () => {
  const clock = makeFakeClock();
  let pairingCalls = 0;
  let homeCalls = 0;
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => { pairingCalls += 1; },
      home_enrollment: () => { homeCalls += 1; },
    },
    { delayMs: 150, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout },
  );

  coord.schedule('pairing');
  clock.advance(100);
  coord.schedule('pairing');
  clock.advance(100);
  coord.schedule('pairing');
  assert.equal(pairingCalls, 0);
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(pairingCalls, 1);
  assert.equal(homeCalls, 0);
});

test('5. Disconnect / rejection during refresh does not block future events', async () => {
  const clock = makeFakeClock();
  const errors = [];
  let attempt = 0;
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => {
        attempt += 1;
        if (attempt === 1) return Promise.reject(new Error('network_disconnect'));
        return Promise.resolve('ok');
      },
      home_enrollment: () => Promise.resolve('ok'),
    },
    {
      delayMs: 150,
      setTimeout: clock.setTimeout,
      clearTimeout: clock.clearTimeout,
      onError: (cat, err) => errors.push(`${cat}:${err.message}`),
    },
  );

  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.deepEqual(errors, ['pairing:network_disconnect']);
  assert.equal(coord.isInFlight('pairing'), false);

  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(attempt, 2);
});

test('6. Reconnect triggers complete resync of all categories', async () => {
  const clock = makeFakeClock();
  const calls = [];
  let connected = false;
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => { calls.push('pairing'); },
      home_enrollment: () => { calls.push('home_enrollment'); },
    },
    {
      delayMs: 150,
      canRun: () => connected,
      setTimeout: clock.setTimeout,
      clearTimeout: clock.clearTimeout,
    },
  );

  // Event while unauthenticated/disconnected is ignored safely
  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.deepEqual(calls, []);

  // Reconnect triggers full 'all' resync
  connected = true;
  coord.schedule('all');
  clock.advance(150);
  await drainMicrotasks();
  assert.deepEqual(calls, ['pairing', 'home_enrollment']);
});

test('7. Out-of-order responses in loadPairingSessions cannot overwrite newer DOM state', async () => {
  const slowStale = deferred();
  const fastFresh = deferred();
  let reqCounter = 0;
  const dom = { textContent: '', children: [] };

  // Extract real loadPairingSessions from app.js and execute in controlled sandbox
  const start = appSource.indexOf('var _pairingSessionsReqSeq = 0;');
  const end = appSource.indexOf('window.loadPairingSessions = loadPairingSessions;', start);
  assert.ok(start !== -1 && end !== -1);
  const fnSrc = appSource.slice(start, end);

  const listEl = {
    textContent: '',
    querySelector: () => null,
    appendChild(node) {
      dom.children.push(node);
    },
  };
  const sandbox = {
    Promise,
    Array,
    String,
    Math,
    _authEpoch: 0,
    $: () => listEl,
    canPerformProtectedAction: () => true,
    qhHomeAdmin: () => true,
    qhDeviceRows: (data,key) => data[key],
    qhLocaleText: (node,key) => { node.textContent = key; },
    qhLocaleValue: (node,value) => { node.textContent = value; },
    cancelPairingSession: () => {},
    MichiAPI: {
      pairingSessions() {
        reqCounter += 1;
        return reqCounter === 1 ? slowStale.promise : fastFresh.promise;
      },
    },
    document: {
      createElement(tag) {
        return {
          tag,
          className: '',
          style: {},
          textContent: '',
          children: [],
          attrs: {},
          setAttribute(k, v) { this.attrs[k] = v; },
          addEventListener() {},
          appendChild(c) { this.children.push(c); },
        };
      },
    },
  };
  vm.runInNewContext(fnSrc, sandbox);

  const p1 = sandbox.loadPairingSessions();
  const p2 = sandbox.loadPairingSessions();

  // Newer response (#2: cancelled / empty) arrives FIRST
  fastFresh.resolve({ sessions: [] });
  await p2;
  assert.equal(dom.children.length, 1);
  assert.equal(dom.children[0].textContent, 'qh.compat.pin_empty');

  // Older response (#1: stale active PIN 999999) arrives LATE — MUST be discarded!
  slowStale.resolve({
    sessions: [
      {
        session_id: 'stale-1',
        device_name: 'Stale Phone',
        status: 'pending',
        pin: '999999',
        expires_in_seconds: 120,
        attempts_remaining: 5,
      },
    ],
  });
  await p1;
  assert.equal(dom.children.length, 1, 'stale response must NOT append stale PIN card');
  assert.ok(!JSON.stringify(dom.children).includes('999999'));
});

test('8. Session cancelled during in-flight refresh triggers one follow-up refresh with post-cancel state', async () => {
  const clock = makeFakeClock();
  const firstFetch = deferred();
  const secondFetch = deferred();
  let calls = 0;
  let observedState = 'initial';

  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => {
        calls += 1;
        if (calls === 1) {
          return firstFetch.promise.then((st) => { observedState = st; });
        }
        return secondFetch.promise.then((st) => { observedState = st; });
      },
      home_enrollment: () => Promise.resolve(),
    },
    { delayMs: 150, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout },
  );

  // Start initial refresh
  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(calls, 1);
  assert.equal(coord.isInFlight('pairing'), true);

  // Session cancelled mid-flight (plus duplicate rapid events) -> sets dirty without spawning parallel call
  coord.schedule('pairing');
  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(calls, 1, 'must not spawn unbounded concurrent duplicate fetches');

  // First fetch resolves -> coordinator schedules ONE follow-up refresh
  firstFetch.resolve('pending:123456');
  await drainMicrotasks();
  assert.equal(observedState, 'pending:123456');

  clock.advance(150);
  await drainMicrotasks();
  assert.equal(calls, 2);
  secondFetch.resolve('cancelled:empty');
  await drainMicrotasks();
  assert.equal(observedState, 'cancelled:empty');
});

test('9. Expired session update clears expired PIN cleanly and leaves coordinator idle', async () => {
  const clock = makeFakeClock();
  const renderedStates = [];
  const snapshots = [
    [{ session_id: 'exp-1', status: 'pending', pin: '654321' }],
    [],
  ];
  let idx = 0;

  const coord = createLiveRefreshCoordinator(
    {
      pairing: async () => {
        renderedStates.push(snapshots[idx++]);
      },
      home_enrollment: async () => {},
    },
    { delayMs: 150, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout },
  );

  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(renderedStates[0][0].pin, '654321');

  // Expiry event arrives
  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.deepEqual(renderedStates[1], []);
  assert.equal(coord.isInFlight('pairing'), false);
  assert.equal(clock.pendingCount(), 0);
});

test('10. Continuous event stream does NOT starve debounce (maxWaitMs guarantees flush)', async () => {
  const clock = makeFakeClock();
  let pairingCalls = 0;
  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => { pairingCalls += 1; },
      home_enrollment: () => {},
    },
    {
      delayMs: 150,
      maxWaitMs: 500,
      now: clock.now,
      setTimeout: clock.setTimeout,
      clearTimeout: clock.clearTimeout,
    },
  );

  // Fire an event every 100ms (< 150ms) for 600ms; without maxWaitMs this would starve forever!
  for (let t = 0; t < 6; t++) {
    coord.schedule('pairing');
    clock.advance(100);
    await drainMicrotasks();
  }
  assert.ok(pairingCalls >= 1, `expected maxWaitMs flush without starvation, got ${pairingCalls}`);
});

test('11. Logout during in-flight loadPairingSessions prevents stale protected PIN from rendering', async () => {
  const inflight = deferred();
  let loggedIn = true;
  const dom = { textContent: '', children: [] };

  const start = appSource.indexOf('var _pairingSessionsReqSeq = 0;');
  const end = appSource.indexOf('window.loadPairingSessions = loadPairingSessions;', start);
  const fnSrc = appSource.slice(start, end);

  const listEl = {
    textContent: '',
    querySelector: () => null,
    appendChild(node) { dom.children.push(node); },
  };
  const sandbox = {
    Promise,
    Array,
    String,
    Math,
    _authEpoch: 1,
    $: () => listEl,
    canPerformProtectedAction: () => loggedIn,
    qhHomeAdmin: () => loggedIn,
    qhDeviceRows: (data,key) => data[key],
    qhLocaleText: (node,key) => { node.textContent = key; },
    qhLocaleValue: (node,value) => { node.textContent = value; },
    cancelPairingSession: () => {},
    MichiAPI: { pairingSessions: () => inflight.promise },
    document: {
      createElement(tag) {
        return {
          tag,
          className: '',
          style: {},
          textContent: '',
          children: [],
          attrs: {},
          setAttribute(k, v) { this.attrs[k] = v; },
          addEventListener() {},
          appendChild(c) { this.children.push(c); },
        };
      },
    },
  };
  vm.runInNewContext(fnSrc, sandbox);

  // Admin initiates fetch while logged in
  const p = sandbox.loadPairingSessions();
  // Admin logs out BEFORE response arrives (mirrors teardownProtected)
  loggedIn = false;
  sandbox._authEpoch += 1;
  listEl.textContent = 'Signed out';

  // Late response carrying secret 6-digit PIN arrives AFTER logout -> MUST be discarded!
  inflight.resolve({
    sessions: [
      {
        session_id: 'secret-1',
        device_name: 'Admin Phone',
        status: 'pending',
        pin: '777888',
        expires_in_seconds: 120,
        attempts_remaining: 5,
      },
    ],
  });
  await p;
  assert.equal(dom.children.length, 0, 'post-logout response MUST NOT render protected PIN');
  assert.equal(listEl.textContent, 'Signed out');
});

test('12. User switch / re-authentication (_authEpoch bump) discards previous session response', async () => {
  const prevUserFetch = deferred();
  const dom = { children: [] };

  const start = appSource.indexOf('var _pairingSessionsReqSeq = 0;');
  const end = appSource.indexOf('window.loadPairingSessions = loadPairingSessions;', start);
  const fnSrc = appSource.slice(start, end);

  const listEl = {
    textContent: '',
    querySelector: () => null,
    appendChild(node) { dom.children.push(node); },
  };
  const sandbox = {
    Promise,
    Array,
    String,
    Math,
    _authEpoch: 1,
    $: () => listEl,
    canPerformProtectedAction: () => true,
    qhHomeAdmin: () => true,
    qhDeviceRows: (data,key) => data[key],
    qhLocaleText: (node,key) => { node.textContent = key; },
    qhLocaleValue: (node,value) => { node.textContent = value; },
    cancelPairingSession: () => {},
    MichiAPI: { pairingSessions: () => prevUserFetch.promise },
    document: {
      createElement(tag) {
        return {
          tag, className: '', style: {}, textContent: '', children: [], attrs: {},
          setAttribute(k, v) { this.attrs[k] = v; },
          addEventListener() {},
          appendChild(c) { this.children.push(c); },
        };
      },
    },
  };
  vm.runInNewContext(fnSrc, sandbox);

  const p = sandbox.loadPairingSessions();
  // User switches account / re-authenticates -> _authEpoch bumps even though canPerformProtectedAction is still true!
  sandbox._authEpoch += 1;

  prevUserFetch.resolve({
    sessions: [{ session_id: 'old-user', status: 'pending', pin: '112233', expires_in_seconds: 60, attempts_remaining: 5 }],
  });
  await p;
  assert.equal(dom.children.length, 0, 'pre-reauth response MUST be discarded after _authEpoch bump');
});

test('13. Coordinator reset() on logout cancels pending timers and blocks dirty follow-up', async () => {
  const clock = makeFakeClock();
  const firstFetch = deferred();
  let calls = 0;
  let loggedIn = true;

  const coord = createLiveRefreshCoordinator(
    {
      pairing: () => {
        calls += 1;
        return firstFetch.promise;
      },
      home_enrollment: () => {},
    },
    {
      delayMs: 150,
      maxWaitMs: 1000,
      now: clock.now,
      canRun: () => loggedIn,
      setTimeout: clock.setTimeout,
      clearTimeout: clock.clearTimeout,
    },
  );

  coord.schedule('pairing');
  clock.advance(150);
  await drainMicrotasks();
  assert.equal(calls, 1);

  // Event arrives mid-flight, then user logs out and calls reset()
  coord.schedule('pairing');
  loggedIn = false;
  coord.reset();
  assert.equal(clock.pendingCount(), 0);

  // In-flight request settles after logout -> MUST NOT trigger follow-up!
  firstFetch.resolve();
  await drainMicrotasks();
  clock.advance(500);
  await drainMicrotasks();
  assert.equal(calls, 1);
  assert.equal(clock.pendingCount(), 0);
});
