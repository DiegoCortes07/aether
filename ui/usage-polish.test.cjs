const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { startApp } = require('./app-harness.cjs');

// Cleaner quota and DeepSeek surfaces (Thread rail, popover, AETHER header strip) and the AETHER message glass.
const NOW = Date.now();
const h = (n) => n * 3600000;
const quotaOf = (agent, source, five, week, plan) => ({
  agent, plan, source, updatedMs: NOW,
  windows: [
    { label: '5h', usedPercent: five, resetsAt: NOW + h(3), windowMins: 300 },
    { label: 'Weekly', usedPercent: week, resetsAt: NOW + h(70), windowMins: 10080 },
  ],
});
const USAGE = [quotaOf('claude', 'Claude statusline', 20, 45, 'Max'), quotaOf('codex', 'Codex app-server', 11, 30, 'Pro'), quotaOf('agy', 'Antigravity /usage', 5, 9)];
const SPEND = { sinceMs: 0, calls: 3, input: 12300, output: 4100, cacheRead: 24600, costUsd: 1.14, cacheHitPercent: 66.67 };
const BALANCE = { state: 'ok', available: true, currency: 'USD', total: 5, granted: 0, toppedUp: 5, updatedMs: 1 };
const boot = (extra = {}) => startApp({ now: NOW, usage: USAGE, spend: SPEND, balance: BALANCE, aether: true, ...extra });
const open = async (app) => { app.ids.usage.handlers.click(); app.flush(); return app.ids['usage-pop']; };
const css = fs.readFileSync('ui/style.css', 'utf8');
const rule = (selector) => {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\"=]/g, (c) => `\\${c}`);
  return new RegExp(`^${escaped}\\s*\\{([^}]*)\\}`, 'm').exec(css)?.[1] || '';
};

// ---- 1. the report wording is gone ---------------------------------------------------------------------
test('no quota surface says "informe del proveedor" or prints the internal source name', async () => {
  const app = await boot();
  const pop = await open(app);
  const strip = app.aetherDeps.getUsage();
  for (const [name, text] of [['rail', app.ids.view.textContent], ['popover', pop.textContent], ['AETHER strip', strip.textContent]]) {
    assert.doesNotMatch(text, /informe del proveedor/, name);
    assert.doesNotMatch(text, /app-server|\/usage|statusline/i, `${name} must not print internal source names`);
  }
  assert.equal(pop.querySelectorAll('.u-src').length, 0);
  assert.equal(app.ids.view.querySelectorAll('.u-src').length, 0);
});

test('the plan stays, and the source is still one hover away', async () => {
  const app = await boot();
  const pop = await open(app);
  assert.match(pop.textContent, /Pro/, 'plan name');
  const codex = pop.querySelectorAll('.u-agent').find((n) => /Codex/.test(n.textContent));
  assert.match(codex.title, /Codex app-server/);
  assert.doesNotMatch(codex.title, /informe del proveedor/);
});

// ---- 1b. the DeepSeek card ----------------------------------------------------------------------------------
const card = (root) => root.querySelector('.u-ds');

test('the DeepSeek card is a compact metrics grid: spend, balance, tokens and cache', async () => {
  const app = await boot();
  const pop = await open(app);
  const c = card(pop);
  assert.ok(c, 'card in the popover');
  assert.doesNotMatch(c.textContent, /prepago/i);
  assert.equal(c.querySelectorAll('.u-plan').length, 0, 'no plan line');
  assert.deepEqual(c.querySelectorAll('.u-ds-k').map((n) => n.textContent), ['Gasto hoy', 'Saldo', 'Tokens']);
  assert.deepEqual(c.querySelectorAll('.u-ds-v').map((n) => n.textContent), ['$1.14', '$5.00', '12.3k↑ 4.1k↓ · caché 67%']);
  assert.ok(c.querySelector('.u-ds-grid'), 'one grid, not a column of paragraphs');
  assert.doesNotMatch(c.textContent, /entrada|salida|ahorro/, 'no spelled-out token jargon');
});

test('the DeepSeek card says what it does not know in the same grid', async () => {
  const noKey = await boot({ balance: { state: 'noKey' } });
  const t1 = card(await open(noKey));
  assert.match(t1.querySelectorAll('.u-ds-v')[1].textContent, /Conecta tu clave/);
  const rejected = await boot({ balance: { state: 'error', reason: 'unauthorized' } });
  assert.match(card(await open(rejected)).querySelectorAll('.u-ds-v')[1].textContent, /clave rechazada/);
  const empty = await boot({ balance: { ...BALANCE, available: false, total: 0 } });
  assert.match(card(await open(empty)).querySelectorAll('.u-ds-v')[1].textContent, /sin saldo/);
  const noCache = await boot({ spend: { ...SPEND, cacheHitPercent: null } });
  assert.equal(card(await open(noCache)).querySelectorAll('.u-ds-v')[2].textContent, '12.3k↑ 4.1k↓');
  const yuan = await boot({ balance: { ...BALANCE, currency: 'CNY', total: 99 } });
  assert.equal(card(await open(yuan)).querySelectorAll('.u-ds-v')[1].textContent, '99.00 CNY');
});

test('the stylesheet makes the DeepSeek grid mono and tabular', () => {
  const grid = rule('.u-ds-grid');
  assert.match(grid, /display:\s*grid/);
  assert.match(grid, /font-variant-numeric:\s*tabular-nums/);
  assert.match(rule('.u-ds-v'), /var\(--mono\)|monospace/);
});

// ---- 2. the AETHER header strip ------------------------------------------------------------------------------
const pills = (strip) => strip.querySelectorAll('.aeu-agent');

test('the header strip is one compact pill per agent, DeepSeek included, in a fixed order', async () => {
  const app = await boot();
  const strip = app.aetherDeps.getUsage();
  assert.deepEqual(pills(strip).map((p) => p.querySelector('.aeu-name').textContent), ['Claude', 'Codex', 'Antigravity', 'DeepSeek']);
});

test('each window reads like "5h 20%" with a micro-bar, and the week is "Sem"', async () => {
  const app = await boot();
  const claude = pills(app.aetherDeps.getUsage())[0];
  const wins = claude.querySelectorAll('.aeu-win');
  assert.deepEqual(wins.map((w) => w.querySelector('.aeu-lbl').textContent), ['5h', 'Sem']);
  assert.deepEqual(wins.map((w) => w.querySelector('.aeu-pct').textContent), ['20%', '45%']);
  assert.equal(wins[0].querySelectorAll('.aeu-bar').length, 1);
  assert.equal(claude.querySelectorAll('.aeu-reset').length, 0, 'the reset time lives in the tooltip, not on the line');
  assert.match(wins[0].title, /reinicia en/);
});

test('DeepSeek is "Hoy $1.14 | Saldo $5.00" and shows only what it has', async () => {
  const app = await boot();
  const ds = pills(app.aetherDeps.getUsage()).find((p) => p.dataset.key === 'deepseek');
  assert.deepEqual(ds.querySelectorAll('.aeu-k').map((n) => n.textContent), ['Hoy', 'Saldo']);
  assert.deepEqual(ds.querySelectorAll('.aeu-v').map((n) => n.textContent), ['$1.14', '$5.00']);
  assert.equal(ds.querySelectorAll('.aeu-sep').length, 1);
  const spendOnly = await boot({ balance: { state: 'noKey' } });
  const only = pills(spendOnly.aetherDeps.getUsage()).find((p) => p.dataset.key === 'deepseek');
  assert.deepEqual(only.querySelectorAll('.aeu-k').map((n) => n.textContent), ['Hoy']);
  assert.equal(only.querySelectorAll('.aeu-sep').length, 0);
  const balanceOnly = await boot({ spend: null });
  const b = pills(balanceOnly.aetherDeps.getUsage()).find((p) => p.dataset.key === 'deepseek');
  assert.deepEqual(b.querySelectorAll('.aeu-k').map((n) => n.textContent), ['Saldo']);
  const broken = await boot({ balance: { state: 'error', reason: 'network' } });
  const e = pills(broken.aetherDeps.getUsage()).find((p) => p.dataset.key === 'deepseek');
  assert.match(e.textContent, /sin conexión/);
});

test('no DeepSeek pill without DeepSeek data, and a quiet strip still says so', async () => {
  const none = await boot({ spend: null, balance: null });
  assert.ok(!pills(none.aetherDeps.getUsage()).some((p) => p.dataset.key === 'deepseek'));
  const empty = await boot({ usage: [], spend: null, balance: null });
  const strip = empty.aetherDeps.getUsage();
  assert.ok(strip.querySelectorAll('.aeu-agent').length >= 1, 'Claude and Codex wait visibly');
  assert.doesNotMatch(strip.textContent, /NaN|undefined/);
});

test('the strip wraps instead of scrolling or cutting, and has a row of its own under the title bar', () => {
  assert.match(rule('.ae-head'), /flex-wrap:\s*wrap/);
  const slot = rule('.ae-usage-slot');
  assert.match(slot, /flex:\s*1 1 100%/);
  assert.match(slot, /order:\s*\d+/);
  assert.doesNotMatch(slot, /overflow:\s*hidden/);
  const strip = rule('.ae-usage');
  assert.match(strip, /flex-wrap:\s*wrap/);
  assert.doesNotMatch(strip, /overflow-x:\s*auto/);
  assert.doesNotMatch(rule('.aeu-agent'), /text-overflow|overflow:\s*hidden/);
  assert.doesNotMatch(css, /\.aeu-[a-z-]+\s*\{[^}]*text-overflow:\s*ellipsis/);
  // the panels below the bar make room for the second row
  const panels = /^\.ae-party,\s*\.ae-log,\s*\.ae-drawer\s*\{[^}]*top:\s*var\(--ae-head-bottom,\s*(\d+)px\)/m.exec(css);
  assert.ok(panels && Number(panels[1]) >= 100, `panels follow the measured header and fall back to below one row of pills (${panels && panels[1]}px)`);
  assert.match(css, /@media \(max-width: 720px\)[^\n]*\.ae-party, \.ae-log, \.ae-drawer \{ top: 66px; \}/, 'with the strip hidden the panels go back up');
});

// ---- 3. AETHER's message over the scene -----------------------------------------------------------------------
test('AETHER\'s message sits in a translucent glass panel so it reads over the artwork', () => {
  const sub = rule('.ae-sub');
  for (const d of [
    /background:\s*rgba\(10,\s*8,\s*20,\s*0\.75\)/,
    /backdrop-filter:\s*blur\(12px\)/,
    /-webkit-backdrop-filter:\s*blur\(12px\)/,
    /border:\s*1px solid rgba\(139,\s*92,\s*246,\s*0\.3\)/,
    /border-radius:\s*12px/,
    /padding:\s*10px 20px/,
    /box-shadow:\s*0 4px 24px rgba\(0,\s*0,\s*0,\s*0\.5\)/,
    /box-sizing:\s*border-box/,
  ]) assert.match(sub, d);
  assert.match(css, /\.ae-sub:empty\s*\{[^}]*display:\s*none/, 'an empty message leaves no empty glass');
});
