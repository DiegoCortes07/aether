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
async function start(events, view, now = Date.now(), store = {}) {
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
    core: { invoke: async name => name === 'get_recent' ? events : name === 'get_usage' ? [] : '' },
  } };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window, location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem: k => (k === 'view' ? view : store[k]), setItem: (k, v) => { store[k] = v; } }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); }, setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return { view: ids.view, document, window, store, flush, switchView(name) { viewButtons.find(b => b.dataset.view === name).handlers.click(); flush(); }, emit(ev) { listeners.get('agent-event')({ payload: ev }); flush(); } };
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
