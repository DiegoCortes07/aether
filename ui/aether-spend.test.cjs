const { test } = require('node:test');
const assert = require('node:assert/strict');
const { startApp } = require('./app-harness.cjs');

// What AETHER's own turns spent on DeepSeek, as its own row next to the Gentle Shell sessions' spend. The figure is an
// estimate that never undercounts (peak prices), so it is drawn as "≤".
const NOW = Date.now();
const SPEND = { sinceMs: 0, calls: 3, input: 12300, output: 4100, cacheRead: 24600, costUsd: 1.14, cacheHitPercent: 66.67 };
const BALANCE = { state: 'ok', available: true, currency: 'USD', total: 5, granted: 0, toppedUp: 5, updatedMs: 1 };
const AETHER = { calls: 14, input: 90000, output: 2100, cacheHit: 60000, estUsd: 0.0231 };
const open = async (app) => { app.ids.usage.handlers.click(); app.flush(); return app.ids['usage-pop']; };
const boot = (extra) => startApp({ now: NOW, usage: [], aether: true, ...extra });
const rows = (pop) => {
  const k = pop.querySelectorAll('.u-ds-k').map((n) => n.textContent), v = pop.querySelectorAll('.u-ds-v').map((n) => n.textContent);
  return Object.fromEntries(k.map((x, i) => [x, v[i]]));
};

test('AETHER\'s own spend is a row of its own with the calls and a "≤" estimate', async () => {
  const app = await boot({ spend: { ...SPEND, aether: AETHER }, balance: BALANCE });
  const r = rows(await open(app));
  assert.equal(r['Gasto hoy'], '$1.14', 'the sessions\' spend is untouched');
  assert.equal(r['AETHER'], '≤ $0.0231 · 14 resp.');
});

test('with no AETHER calls the card is exactly what it was', async () => {
  const none = await boot({ spend: { ...SPEND, aether: { calls: 0, input: 0, output: 0, cacheHit: 0, estUsd: 0 } }, balance: BALANCE });
  assert.deepEqual(Object.keys(rows(await open(none))), ['Gasto hoy', 'Saldo', 'Tokens']);
  const old = await boot({ spend: SPEND, balance: BALANCE });
  assert.deepEqual(Object.keys(rows(await open(old))), ['Gasto hoy', 'Saldo', 'Tokens']);
});

test('only AETHER spent today: the card still appears, with its row and the balance prompt', async () => {
  const app = await boot({ spend: { ...SPEND, calls: 0, input: 0, output: 0, cacheRead: 0, costUsd: 0, cacheHitPercent: null, aether: AETHER }, balance: null });
  const r = rows(await open(app));
  assert.equal(r['AETHER'], '≤ $0.0231 · 14 resp.');
  assert.match(r['Saldo'], /Conecta tu clave/);
});

test('a malformed AETHER figure is ignored, not drawn', async () => {
  for (const bad of [{ calls: -1, estUsd: 1 }, { calls: 2, estUsd: 'x' }, 'x', null, { calls: 2 }]) {
    const app = await boot({ spend: { ...SPEND, aether: bad }, balance: BALANCE });
    assert.equal(rows(await open(app))['AETHER'], undefined, JSON.stringify(bad));
  }
});

test('the AETHER header strip keeps showing the sessions\' spend and balance only', async () => {
  const app = await boot({ spend: { ...SPEND, aether: AETHER }, balance: BALANCE });
  await open(app);
  const strip = app.aetherDeps.getUsage().textContent;
  assert.match(strip, /\$1\.14/);
  assert.doesNotMatch(strip, /0\.0231/);
});
