const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
class Node {
  constructor() { this.children = []; this.handlers = {}; this.dataset = {}; this.style = { setProperty() {} }; this.classList = { add() {}, remove() {} }; }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  append(...n) { this.children.push(...n); }
  replaceChildren(...n) { this.text = ''; this.children = n; }
  setAttribute() {}
  addEventListener(k, f) { this.handlers[k] = f; }
  querySelectorAll() { return []; }
}
async function start(initial, live) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(k => [k, new Node()]));
  const listeners = new Map(), timers = [], calls = [];
  const tauri = { event: { listen: async (k, f) => listeners.set(k, f) }, core: { invoke: async k => {
    calls.push(k);
    if (k === 'get_opencode_usage') { if (live) listeners.get('opencode-usage')({ payload: live }); return initial; }
    return k === 'get_recent' || k === 'get_usage' ? [] : k === 'get_claude_usage_status' ? { state: 'waitingForStatusline' } : '';
  } } };
  // The OpenCode usage view is switched off in the shipped app; exercise it with the flag on.
  const source = readFileSync('ui/app.js', 'utf8').replace('const SHOW_OPENCODE_USAGE = false', 'const SHOW_OPENCODE_USAGE = true');
  assert.ok(source.includes('SHOW_OPENCODE_USAGE = true'), 'flag present in the shipped source');
  vm.runInNewContext(source, {
    document: { body: new Node(), documentElement: new Node(), getElementById: k => ids[k], createElement: () => new Node(), querySelectorAll: () => [], addEventListener() {} },
    window: { __TAURI__: tauri }, location: { hash: '' }, console,
    localStorage: { getItem() {}, setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: f => timers.push(f), setInterval() {},
  });
  await new Promise(r => setImmediate(r));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush(); ids.usage.handlers.click();
  return { calls, ids, emit(v) { assert.ok(listeners.has('opencode-usage')); listeners.get('opencode-usage')({ payload: v }); flush(); } };
}
const report = { state: 'available', updatedMs: 20, snapshot: { range: { from: 10, to: 20 }, steps: 7, cost: 0, tokens: { input: 9, output: 2, reasoning: 1, cache: { read: 3, write: 0 } }, models: [{ model: { id: '<flash>', providerID: 'opencode', variant: 'high' }, steps: 1, tokens: { input: 5 }, cost: null }] } };
test('startup and refresh replace independent totals and model rows on both surfaces', async () => {
  const app = await start(report);
  assert.ok(app.calls.includes('get_opencode_usage'));
  app.emit(report); app.emit(report);
  for (const id of ['view', 'usage-pop']) {
    const text = app.ids[id].textContent;
    assert.match(text, /Today.*7 steps/);
    assert.match(text, /Reported cost: \$0/);
    assert.match(text, /input 9 · output 2 · reasoning 1 · cache read 3 · cache write 0/);
    assert.match(text, /opencode\/<flash> \(high\).*1 steps.*Reported cost: unavailable/);
    assert.equal(text.split('opencode/<flash>').length, 2);
    assert.match(text, /Quota not exposed/);
    assert.match(text, /not API request counts/);
    assert.match(text, /not subscription billing/);
  }
});
test('zero counters stay zero; absent and invalid counters or cost stay unavailable', async () => {
  const app = await start(report);
  const snapshot = { ...report.snapshot, models: [], steps: 0, cost: 0, tokens: { input: 0 } };
  app.emit({ ...report, snapshot });
  for (const id of ['view', 'usage-pop']) {
    assert.match(app.ids[id].textContent, /0 steps · Reported cost: \$0 · input 0 · output unavailable/);
    assert.doesNotMatch(app.ids[id].textContent, /opencode\/<flash>/);
  }
  for (const n of [undefined, null, -1, '0', NaN, Infinity]) {
    app.emit({ ...report, snapshot: { ...snapshot, steps: n, cost: n } });
    assert.match(app.ids['usage-pop'].textContent, /unavailable steps · Reported cost: unavailable/);
  }
});
test('waiting, unavailable and error never invent zero; live update wins startup race', async () => {
  const app = await start({ state: 'waiting' });
  assert.match(app.ids['usage-pop'].textContent, /Waiting for OpenCode statistics/);
  for (const state of ['unavailable', 'error']) {
    app.emit({ state });
    assert.match(app.ids['usage-pop'].textContent, new RegExp(`OpenCode statistics ${state}`));
    assert.doesNotMatch(app.ids['usage-pop'].textContent, /Reported cost: \$0|0 steps/);
  }
  const raced = await start({ state: 'waiting' }, report);
  assert.match(raced.ids['usage-pop'].textContent, /7 steps/);
});
