const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

class Element {
  constructor() {
    this.children = []; this.dataset = {}; this.style = { setProperty() {} };
    this.classList = { add() {}, remove() {} }; this.handlers = {};
    this.scrollHeight = this.scrollTop = this.clientHeight = 0;
  }
  set textContent(s) { this.text = String(s); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  setAttribute() {}
  addEventListener(k, fn) { this.handlers[k] = fn; }
  querySelectorAll(s) {
    return this.children.flatMap(n => [...((n.className || '').split(' ').includes(s.slice(1)) ? [n] : []), ...n.querySelectorAll(s)]);
  }
  querySelector(s) { return this.querySelectorAll(s)[0] || null; }
}

test('Rust native watchers -> shared EventStore/emitter -> public Thread, including privacy and source/model isolation', async () => {
  // Required producer: cargo test --offline --manifest-path src-tauri/Cargo.toml.
  // No handwritten JS activity payloads: this file is emitted by the real Rust watchers.
  const events = JSON.parse(readFileSync('.tmp/native-activity/events.json', 'utf8'));
  assert.equal(events.length, 22);
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(k => [k, new Element()]));
  const listeners = new Map(), timers = [];
  // Freeze elapsed labels: snapshot overlap must test duplication, not a clock tick.
  const now = Date.now();
  const Clock = class extends Date {
    constructor(...args) { super(...(args.length ? args : [now])); }
    static now() { return now; }
  };
  const document = {
    body: new Element(), documentElement: new Element(), getElementById: k => ids[k],
    createElement: () => new Element(), createTextNode: s => { const n = new Element(); n.textContent = s; return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: {
      event: { listen: async (k, fn) => listeners.set(k, fn) },
      core: { invoke: async k => k === 'get_recent' || k === 'get_usage' ? [] : '' },
    } }, location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem() {}, setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => timers.push(fn), setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  for (const payload of events) { listeners.get('agent-event')({ payload }); flush(); }
  const text = ids.view.textContent;
  for (const s of ['agy prompt 2', 'agy reply 2', 'oc prompt 2', 'oc reply 2', 'Pi reply']) assert.ok(text.includes(s), s);
  assert.doesNotMatch(text, /HISTORY|SECRET|(?:agy|oc) (?:prompt|reply) [13]/);
  const chats = ids.view.querySelectorAll('.tg');
  assert.ok(chats.length >= 3, 'native agy, native OpenCode and Pi must remain separate');
  const agy = chats.find(c => c.textContent.includes('agy reply 2'));
  const oc = chats.find(c => c.textContent.includes('oc reply 2'));
  const pi = chats.find(c => c.textContent.includes('Pi reply'));
  assert.notEqual(agy, pi); assert.notEqual(agy, oc);
  assert.doesNotMatch(agy.textContent, /oc-model|pi-model|Pi reply/);
  assert.match(oc.textContent, /oc-model/); assert.match(pi.textContent, /pi-model/);
  for (const payload of events) { listeners.get('agent-event')({ payload }); flush(); }
  assert.equal(ids.view.textContent, text, 'snapshot/event overlap must not duplicate Thread content');
});
