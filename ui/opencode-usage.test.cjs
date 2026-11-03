const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
class Node {
  constructor() { this.children = []; this.handlers = {}; this.dataset = {}; this.style = { setProperty() {} }; this.classList = { add() {}, remove() {} }; }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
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
    assert.match(text, /Hoy.*pasos 7/);
    assert.match(text, /Costo informado: \$0/);
    assert.match(text, /entrada 9 · salida 2 · razonamiento 1 · lectura de caché 3 · escritura de caché 0/);
    assert.match(text, /opencode\/<flash> \(high\).*pasos 1.*Costo informado: no disponible/);
    assert.equal(text.split('opencode/<flash>').length, 2);
    assert.match(text, /Cuota no expuesta/);
    assert.match(text, /no son conteos de solicitudes a la API/);
    assert.match(text, /no es facturación de suscripción/);
  }
});
test('zero counters stay zero; absent and invalid counters or cost stay unavailable', async () => {
  const app = await start(report);
  const snapshot = { ...report.snapshot, models: [], steps: 0, cost: 0, tokens: { input: 0 } };
  app.emit({ ...report, snapshot });
  for (const id of ['view', 'usage-pop']) {
    assert.match(app.ids[id].textContent, /pasos 0 · Costo informado: \$0 · entrada 0 · salida no disponible/);
    assert.doesNotMatch(app.ids[id].textContent, /opencode\/<flash>/);
  }
  for (const n of [undefined, null, -1, '0', NaN, Infinity]) {
    app.emit({ ...report, snapshot: { ...snapshot, steps: n, cost: n } });
    assert.match(app.ids['usage-pop'].textContent, /pasos no disponible · Costo informado: no disponible/);
  }
});
test('waiting, unavailable and error never invent zero; live update wins startup race', async () => {
  const app = await start({ state: 'waiting' });
  assert.match(app.ids['usage-pop'].textContent, /Esperando las estadísticas de OpenCode/);
  for (const state of ['unavailable', 'error']) {
    app.emit({ state });
    assert.match(app.ids['usage-pop'].textContent, new RegExp(`Estadísticas de OpenCode: ${state}`));
    assert.doesNotMatch(app.ids['usage-pop'].textContent, /Costo informado: \$0|pasos 0/);
  }
  const raced = await start({ state: 'waiting' }, report);
  assert.match(raced.ids['usage-pop'].textContent, /pasos 7/);
});
