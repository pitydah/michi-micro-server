import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../../crates/michi-api/static/app.js', import.meta.url), 'utf8');

function sliceInit() {
  const start = src.indexOf('let qhInitFlight = null;');
  const end = src.indexOf("document.addEventListener('DOMContentLoaded', init);", start);
  assert.ok(start >= 0 && end > start, 'Expected qhInitFlight ... DOMContentLoaded slice');
  return src.slice(start, end);
}

function makeFixture() {
  const counts = { theme: 0, i18n: 0, pub: 0, check: 0, prot: 0, teardown: 0, sw: 0 };
  let failI18n = false;
  let failCheck = false;
  let checkDefer = null;
  const ctx = vm.createContext({
    Promise,
    localStorage: { getItem: () => 'dark' },
    navigator: {},
    qhAuthBusy: null,
    AuthSession: {
      state: 'checking',
      async check() {
        counts.check++;
        if (checkDefer) await checkDefer.promise;
        if (failCheck) throw new Error('Network failure during auth check');
        return ctx.AuthSession.state;
      },
    },
    setTheme: () => { counts.theme++; },
    loadI18n: async () => {
      counts.i18n++;
      if (failI18n) throw new Error('Unexpected i18n rejection');
    },
    updateServerUrlDisplay: () => {},
    showSection: () => {},
    bootstrapPublic: async () => { counts.pub++; },
    bootstrapProtected: async () => { counts.prot++; },
    teardownProtected: () => { counts.teardown++; },
  });
  vm.runInContext(sliceInit(), ctx);
  return {
    ctx,
    counts,
    setFailI18n: v => { failI18n = v; },
    setFailCheck: v => { failCheck = v; },
    setCheckDefer: d => { checkDefer = d; },
  };
}

test('FG04-1: rejected init() on unexpected loadI18n failure releases flight so subsequent init() recovers cleanly', async () => {
  const f = makeFixture();
  f.setFailI18n(true);
  f.ctx.AuthSession.state = 'anonymous';

  await assert.rejects(() => f.ctx.init(), /Unexpected i18n rejection/);
  assert.equal(f.counts.i18n, 1);
  assert.equal(f.counts.prot, 0);

  // Subsequent controlled retry after transient error clears MUST recover instead of returning cached rejection
  f.setFailI18n(false);
  await f.ctx.init();
  assert.equal(f.counts.i18n, 2);
  assert.equal(f.counts.pub, 1);
  assert.equal(f.counts.check, 1);
  assert.equal(f.counts.teardown, 1);
  assert.equal(f.counts.prot, 0);
});

test('FG04-2: rejected init() on AuthSession.check network error never grants protected access and allows recovery', async () => {
  const f = makeFixture();
  f.setFailCheck(true);
  f.ctx.AuthSession.state = 'checking';

  await assert.rejects(() => f.ctx.init(), /Network failure/);
  assert.equal(f.counts.prot, 0);

  f.setFailCheck(false);
  f.ctx.AuthSession.state = 'authenticated';
  await f.ctx.init();
  assert.equal(f.counts.check, 2);
  assert.equal(f.counts.prot, 1);
});

test('FG04-3: concurrent init() calls share one active flight and successful init() never re-bootstraps', async () => {
  const f = makeFixture();
  let resolveCheck;
  const defer = { promise: new Promise(r => { resolveCheck = r; }) };
  f.setCheckDefer(defer);
  f.ctx.AuthSession.state = 'authenticated';

  const p1 = f.ctx.init();
  const p2 = f.ctx.init();
  assert.equal(p1, p2, 'Concurrent init() calls must coalesce to exact same flight promise');
  resolveCheck();
  await Promise.all([p1, p2]);

  assert.equal(f.counts.i18n, 1);
  assert.equal(f.counts.pub, 1);
  assert.equal(f.counts.check, 1);
  assert.equal(f.counts.prot, 1);

  // Post-success calls must be idempotent no-ops (zero duplicate listeners/polling/bootstrap)
  await f.ctx.init();
  await f.ctx.init();
  assert.equal(f.counts.i18n, 1);
  assert.equal(f.counts.pub, 1);
  assert.equal(f.counts.check, 1);
  assert.equal(f.counts.prot, 1);
});
