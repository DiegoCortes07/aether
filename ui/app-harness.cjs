// Shared test harness: runs the shipped ui/app.js in a vm with a minimal fake DOM and the public Tauri
// interface (agent events in, DOM out). Not a test file: `npm test` only runs ui/*.test.cjs.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.className = '';
    this.style = { setProperty() {} }; this.hidden = false; this.open = false;
    this.classList = {
      add: (c) => { if (!this.className.split(' ').includes(c)) this.className = `${this.className} ${c}`.trim(); },
      remove: (c) => { this.className = this.className.split(' ').filter((x) => x !== c).join(' '); },
      contains: (c) => this.className.split(' ').includes(c),
    };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  get firstElementChild() { return this.children[0]; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((n) => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  getBoundingClientRect() { return { top: 0 }; }
  scrollIntoView() {}
  scrollTo() {}
  focus() {}
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  closest(selector) {
    const key = /^\[data-([\w-]+)\]$/.exec(selector)?.[1];
    for (let n = this; n; n = n.parentNode) if (key && n.dataset && n.dataset[key.replace(/-(\w)/g, (_, c) => c.toUpperCase())] !== undefined) return n;
    return null;
  }
  _match(selector) {
    if (selector.startsWith('.')) return this.className.split(' ').includes(selector.slice(1));
    if (selector === '[data-since]') return !!this.dataset.since;
    return this.tag === selector;
  }
  querySelectorAll(selector) { return this.children.flatMap((n) => [...(n._match(selector) ? [n] : []), ...n.querySelectorAll(selector)]); }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
  all() { return [this, ...this.children.flatMap((n) => n.all())]; }
}

/**
 * opts: { events, view = 'thread', now, store, spend, balance, usage, aether, commands, verifyReceipt = true, tauri = true } (the last two false leave out ui/verify-receipt.js or the Tauri bridge). `usage` answers get_usage; `aether: true` stands in for the AETHER canvas view and exposes the deps app.js gives it (`app.aetherDeps.getUsage()` is the header strip). `commands[name](args)` answers other Tauri commands; `calls` records every one. Returns the DOM root of the view and helpers.
 * `emit` feeds a live agent event; `flush` runs the timers the app scheduled.
 */
async function startApp({ events = [], view = 'thread', now = Date.now(), store = {}, spend = null, balance = null, usage = [], aether = false, commands = {}, verifyReceipt = true, tauri = true } = {}) {
  const calls = [];
  const captured = {};
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'away-slot', 'observer-status', 'observer-stop'].map((id) => [id, new Node()]));
  const listeners = new Map(); const timers = []; const intervals = [];
  const docHandlers = {}; const counts = { update: 0 };
  const viewButtons = ['thread', 'aether'].map((name) => { const n = new Node('button'); n.dataset.view = name; return n; });
  const Clock = class extends Date {
    constructor(...args) { super(...(args.length ? args : [now])); }
    static now() { return now; }
  };
  const document = {
    hidden: false, body: new Node(), documentElement: new Node(), getElementById: (id) => ids[id],
    createElement: (tag) => { const n = new Node(tag); n.ownerDocument = document; return n; },
    createTextNode: (text) => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: (selector) => (selector === '#views button' ? viewButtons : []),
    addEventListener(name, fn) { (docHandlers[name] ||= []).push(fn); },
  };
  // Arguments built inside the vm context carry that context's Object.prototype: record a host-realm copy so strict deepEqual works.
  const hostCopy = (value) => (value === undefined ? value : JSON.parse(JSON.stringify(value)));
  const invoke = async (name, args) => (calls.push([name, hostCopy(args)]), commands[name]) ? commands[name](args) : (name === 'get_recent' ? events : name === 'get_usage' ? usage : name === 'get_deepseek_usage' ? spend : name === 'get_deepseek_balance' ? balance : '');
  const stub = { mount() {}, update() { counts.update++; }, tick() {}, onEvent() {}, refreshNotes() {}, ask() {}, focusSession() {}, state: () => ({}) };
  const bridge = { event: { listen: async (name, fn) => listeners.set(name, fn) }, core: { invoke } };
  const window = { ...(aether ? { AetherUI: { create: (deps) => { captured.deps = deps; return stub; } } } : {}), ...(tauri ? { __TAURI__: bridge } : {}) };
  const sandbox = vm.createContext({
    document, window, location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem: (k) => (k === 'view' ? view : store[k]), setItem: (k, v) => { store[k] = v; } },
    matchMedia: () => ({ matches: false }), setTimeout: (fn) => { timers.push(fn); return timers.length; }, clearTimeout() {}, setInterval: (fn, ms) => { intervals.push({ fn, ms }); },
  });
  for (const script of ['ui/diff-view.js', 'ui/away-summary.js', ...(verifyReceipt ? ['ui/verify-receipt.js'] : []), 'ui/app.js']) vm.runInContext(readFileSync(script, 'utf8'), sandbox);
  await new Promise((resolve) => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return {
    ids, view: ids.view, document, store, flush, calls, counts, intervals, get aetherDeps() { return captured.deps; },
    /** The window is hidden or shown: only flips `document.hidden`; fire `visibilitychange` with `fireDocument`. */
    setHidden(hidden) { document.hidden = !!hidden; },
    /** Calls the handlers the app registered on `document` for this event name. */
    fireDocument(name) { for (const fn of docHandlers[name] || []) fn({}); },
    emit(ev) { assert.ok(listeners.has('agent-event'), 'subscribed to agent-event'); listeners.get('agent-event')({ payload: ev }); flush(); },
    /** Feeds a live event of any name (e.g. 'verify://receipt') to the listener the app registered for it. */
    emitTauri(name, payload) { assert.ok(listeners.has(name), `subscribed to ${name}`); listeners.get(name)({ payload }); flush(); },
    /** A pointerdown on a node, the way the thread view listens for fold and prompt toggles (delegated). */
    press(node) { ids.view.querySelector('.tscroll').handlers.pointerdown({ target: node }); flush(); },
  };
}

let seq = 0;
/** A synthetic agent event; override anything. */
const ev = (extra = {}) => ({ id: `h${++seq}`, ts: Date.now(), agent: 'claude', sessionId: 'root', kind: 'message', text: 'reply', model: 'claude-opus', ...extra });

module.exports = { Node, startApp, ev };
