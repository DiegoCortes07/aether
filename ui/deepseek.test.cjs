const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// DeepSeek (Gentle Shell provider "deepseek") must get its own card, mascot and label like every other agent.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty() {} }; this.className = '';
    this.classList = { add: c => { this.className += ` ${c}`; }, remove: c => { this.className = this.className.split(' ').filter(x => x !== c).join(' '); } };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0]; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  getBoundingClientRect() { return { top: 0 }; }
  scrollIntoView() { throw new Error('unexpected navigation'); }
  scrollTo() { throw new Error('unexpected scroll'); }
  focus(options) { assert.equal(options?.preventScroll, true, 'focus must not scroll'); this.ownerDocument.activeElement = this; }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') ? (n.className || '').split(' ').includes(selector.slice(1)) : selector === '[data-since]' && n.dataset.since;
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
async function start(events, view, now = Date.now(), store = {}, spend = null, balance = null) {
  const invoked = [];
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = [];
  const viewButtons = ['thread', 'aether'].map(name => { const n = new Node('button'); n.dataset.view = name; return n; });
  const Clock = class extends Date {
    constructor(...args) { super(...(args.length ? args : [now])); }
    static now() { return now; }
  };
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => { const n = new Node(tag); n.ownerDocument = document; return n; }, createTextNode: text => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: selector => selector === '#views button' ? viewButtons : [], addEventListener() {},
  };
  const window = { __TAURI__: {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async (name, args) => { invoked.push([name, args]); return name === 'get_recent' ? events : name === 'get_usage' ? [] : name === 'get_deepseek_usage' ? (typeof spend === 'function' ? spend() : spend) : name === 'get_deepseek_balance' ? (typeof balance === 'function' ? balance() : balance) : ''; } },
  } };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window, location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem: k => (k === 'view' ? view : store[k]), setItem: (k, v) => { store[k] = v; } }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); }, setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return { ids, invoked, view: ids.view, document, window, store, flush, switchView(name) { viewButtons.find(b => b.dataset.view === name).handlers.click(); flush(); }, emit(ev) { listeners.get('agent-event')({ payload: ev }); flush(); } };
}
let seq = 0;
const T = Date.now();
const ev = (extra = {}) => ({ id: `ds${++seq}`, ts: T, agent: 'deepseek', sessionId: 'ds-1', kind: 'message', text: 'hola desde DeepSeek', model: 'deepseek-flash', source: 'gentle-shell', project: 'C:/work/proj', ...extra });
const cards = app => app.view.querySelectorAll('.scard');

test('a DeepSeek event creates a card under the DeepSeek identity', async () => {
  const app = await start([ev()], 'thread');
  const found = cards(app);
  assert.equal(found.length, 1, 'the event is not dropped');
  assert.match(found[0].textContent, /hola desde DeepSeek/);
  const mascots = found[0].querySelectorAll('.mascot');
  assert.ok(mascots.length > 0 && mascots.every(m => m.dataset.agent === 'deepseek'), 'DeepSeek mascot');
});

test('live DeepSeek events are ingested as well as the snapshot', async () => {
  const app = await start([], 'thread');
  assert.equal(cards(app).length, 0);
  app.emit(ev({ id: 'live-1', text: 'en vivo' }));
  assert.equal(cards(app).length, 1);
  assert.match(cards(app)[0].textContent, /en vivo/);
});

const spend = (extra = {}) => ({ sinceMs: 0, calls: 3, input: 12300, output: 4100, cacheRead: 24600, costUsd: 0.1834, cacheHitPercent: 66.67, ...extra });
const pop = async (app) => { app.ids.usage.handlers.click(); app.flush(); return app.ids['usage-pop'].textContent; };

test('the usage popover shows the DeepSeek spend of today, tokens and cache saving', async () => {
  const app = await start([], 'thread', Date.now(), {}, spend());
  app.flush();
  const text = await pop(app);
  assert.match(text, /DeepSeek/);
  assert.match(text, /\$0\.18 USD/);
  assert.match(text, /12\.3k entrada/);
  assert.match(text, /4\.1k salida/);
  assert.match(text, /67% de ahorro/);
});

test('without DeepSeek activity there is no DeepSeek card and no wrong "Esperando a Codex"', async () => {
  for (const none of [null, '', spend({ calls: 0, costUsd: 0, cacheHitPercent: null })]) {
    const app = await start([], 'thread', Date.now(), {}, none);
    app.flush();
    const text = await pop(app);
    assert.doesNotMatch(text, /DeepSeek/);
    assert.equal((text.match(/Esperando a Codex/g) || []).length, 1, 'Codex keeps its single waiting line');
  }
});

test('a day-local cut is requested and a live DeepSeek call refreshes the numbers', async () => {
  let current = spend({ calls: 1, costUsd: 0.01 });
  const app = await start([], 'thread', Date.now(), {}, () => current);
  app.flush();
  const first = app.invoked.find(([n]) => n === 'get_deepseek_usage');
  assert.ok(first, 'asked the backend for the spend');
  const midnight = new Date(); midnight.setHours(0, 0, 0, 0);
  assert.equal(first[1].sinceMs, midnight.getTime(), 'since local midnight');
  assert.match(await pop(app), /\$0\.01 USD/);
  current = spend({ calls: 2, costUsd: 0.25 });
  app.emit(ev({ id: 'mc-1', kind: 'model.call', status: 'ok', text: undefined, tokens: { input: 1, output: 1, cached: 0 } }));
  await new Promise(r => setImmediate(r)); app.flush();
  assert.match(app.ids['usage-pop'].textContent, /\$0\.25 USD/);
});

test('tiny amounts keep enough decimals to be non-zero and garbage replies are ignored', async () => {
  const app = await start([], 'thread', Date.now(), {}, spend({ costUsd: 0.00056, calls: 1 }));
  app.flush();
  assert.match(await pop(app), /\$0\.0006 USD/);
  const bad = await start([], 'thread', Date.now(), {}, { calls: 'x', costUsd: NaN });
  bad.flush();
  assert.doesNotMatch(await pop(bad), /DeepSeek/);
});

const OKB = (extra = {}) => ({ state: 'ok', available: true, currency: 'USD', total: 12.34, granted: 2, toppedUp: 10.34, updatedMs: 1, ...extra });

test('the card shows the remaining balance next to the spend of today', async () => {
  const app = await start([], 'thread', Date.now(), {}, spend(), OKB());
  app.flush();
  const text = await pop(app);
  assert.match(text, /Saldo/);
  assert.match(text, /\$12\.34 USD/);
  assert.match(text, /\$0\.18 USD/);
  const ask = app.invoked.find(([n]) => n === 'get_deepseek_balance');
  assert.equal(JSON.stringify(ask[1]), '{"refresh":false}', 'the background poll may use the backend cache');
});

test('a balance alone is enough to show the card, and an empty account is said plainly', async () => {
  const app = await start([], 'thread', Date.now(), {}, null, OKB());
  app.flush();
  assert.match(await pop(app), /\$12\.34 USD/);
  const empty = await start([], 'thread', Date.now(), {}, null, OKB({ available: false, total: 0 }));
  empty.flush();
  assert.match(await pop(empty), /sin saldo/i);
});

test('without a key the card hints where to add it, and rejected or offline keys say so', async () => {
  const noKey = await start([], 'thread', Date.now(), {}, spend(), { state: 'noKey' });
  noKey.flush();
  assert.match(await pop(noKey), /Conecta tu clave en Ajustes de AETHER/);
  for (const [reason, want] of [['unauthorized', /clave rechazada/i], ['network', /sin conexión/i], ['rate_limited', /demasiadas consultas/i]]) {
    const app = await start([], 'thread', Date.now(), {}, spend(), { state: 'error', reason });
    app.flush();
    assert.match(await pop(app), want, reason);
  }
});

test('no key and no spend: still no DeepSeek card; garbage balances are ignored', async () => {
  for (const bad of [{ state: 'noKey' }, null, '', { state: 'ok', total: 'x' }, { state: 'ok', available: true, currency: 'USD', total: -1 }]) {
    const app = await start([], 'thread', Date.now(), {}, null, bad);
    app.flush();
    assert.doesNotMatch(await pop(app), /DeepSeek/, JSON.stringify(bad));
  }
});
