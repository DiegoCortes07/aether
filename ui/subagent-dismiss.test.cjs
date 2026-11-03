const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty() {} }; this.className = '';
    this.classList = { add() {}, remove() {} };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0]; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  getBoundingClientRect() { return { top: 0 }; }
  scrollIntoView() {} scrollTo() {} focus() {}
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
async function start(events, view = 'thread', storage = {}, initialNow = T) {
  let now = initialNow;
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(), timers = [], intervals = [];
  const viewButtons = ['thread', 'aether'].map(name => { const b = new Node('button'); b.dataset.view = name; return b; });
  const Clock = class extends Date { constructor(...args) { super(...(args.length ? args : [now])); } static now() { return now; } };
  const document = { body: new Node(), documentElement: new Node(), getElementById: id => ids[id], createElement: tag => new Node(tag), createTextNode: text => { const n = new Node(); n.textContent = text; return n; }, querySelectorAll: selector => selector === '#views button' ? viewButtons : [], addEventListener() {} };
  const tauri = { event: { listen: async (name, fn) => listeners.set(name, fn) }, core: { invoke: async name => name === 'get_recent' ? events : name === 'get_usage' ? [] : '' } };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), { document, window: { __TAURI__: tauri }, location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem: k => k === 'view' ? view : storage[k], setItem: (k, v) => { storage[k] = v; } }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); }, setInterval(fn, ms) { if (ms === 500) intervals.push(fn); } });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return { view: ids.view, storage, emit(e) { listeners.get('agent-event')({ payload: e }); flush(); }, advance(ms) { now += ms; intervals.forEach(fn => fn()); flush(); }, switchView(name) { viewButtons.find(b => b.dataset.view === name).handlers.click(); flush(); }, click(n) { assert.ok(n, 'button exists'); n.handlers.click({ currentTarget: n }); flush(); }, pause() { ids.pause.handlers.click({ currentTarget: ids.pause }); flush(); } };
}
const T = Date.now(); let seq = 0;
const ev = (extra = {}) => ({ id: `dismiss-${++seq}`, ts: T - 30000, agent: 'claude', sessionId: 'root', kind: 'message', text: 'root text', ...extra });
const child = (id, extra = {}) => ev({ actor: 'Explore', actorId: id, text: `child ${id}`, ...extra });
const action = (node, name = 'Quitar') => node.querySelectorAll('.sc-act').find(n => n.textContent === name);
const kid = (app, text) => app.view.querySelectorAll('.thread-child').find(n => n.textContent.includes(text));

test('inactive Claude child hides alone, persists on restart, restores and preserves root dismissal', async () => {
  const events = [ev(), child('a'), child('b')]; const storage = {};
  let app = await start(events, 'thread', storage);
  app.click(action(kid(app, 'child a')));
  assert.doesNotMatch(app.view.textContent, /child a/); assert.match(app.view.textContent, /root text/); assert.match(app.view.textContent, /child b/);
  assert.equal(storage.dismissed, undefined);
  app = await start(events, 'thread', storage);
  assert.doesNotMatch(app.view.textContent, /child a/);
  app.click(app.view.querySelector('.tdismissed-restore'));
  assert.match(app.view.textContent, /child a/);
  const root = app.view.querySelector('.scard'); app.click(action(root));
  assert.doesNotMatch(app.view.textContent, /root text/); assert.deepEqual(JSON.parse(storage.dismissed), ['root']);
});

test('active and waiting children cannot be dismissed; quiet expiry enables the action on a tick', async () => {
  const events = [ev(), child('a', { kind: 'tool.end', tool: 'Read', text: undefined, ts: T }), child('b', { kind: 'permission.request', tool: 'Bash', text: undefined, ts: T })];
  const app = await start(events);
  const byId = id => app.view.querySelectorAll('.thread-child').find(n => n.dataset.identity === id);
  assert.equal(action(byId('a')), undefined); assert.equal(action(byId('b')), undefined);
  app.advance(21000);
  assert.ok(action(byId('a'))); assert.equal(action(byId('b')), undefined);
});

test('live activity restores a hidden child, while replay and late metadata do not', async () => {
  const base = { source: 'gentle-shell', sessionId: 'kid', parentSessionId: 'root', actor: 'work', actorId: 'task' };
  const events = [ev({ source: 'gentle-shell' }), ev({ ...base, text: 'gentle child' })];
  const app = await start(events); app.click(action(kid(app, 'gentle child')));
  app.emit(ev({ ...base, kind: 'session.start', text: undefined, ts: T + 1 }));
  assert.doesNotMatch(app.view.textContent, /gentle child/);
  app.emit(ev({ ...base, text: 'old backfill', ts: T - 40000 }));
  assert.doesNotMatch(app.view.textContent, /gentle child|old backfill/);
  app.emit(ev({ ...base, kind: 'tool.start', tool: 'Read', text: undefined, ts: T + 2 }));
  assert.match(app.view.textContent, /gentle child/);
});

test('late reparenting and Claude backfill preserve child dismissal', async () => {
  const source = 'gentle-shell';
  const orphan = { source, sessionId: 'orphan', actorId: 'task', actor: 'work' };
  const app = await start([ev({ source }), ev({ ...orphan, text: 'late child' }), ev(), child('a')]);
  app.click(action(kid(app, 'late child')));
  app.click(action(kid(app, 'child a')));
  app.emit(ev({ ...orphan, parentSessionId: 'root', kind: 'session.start', text: undefined, ts: T + 1 }));
  app.emit(child('a', { id: 'bf-old', text: 'backfilled child', ts: T + 1 }));
  assert.doesNotMatch(app.view.textContent, /late child|child a|backfilled child/);
  app.click(app.view.querySelector('.tdismissed-restore'));
  assert.match(app.view.textContent, /late child/); assert.match(app.view.textContent, /backfilled child/);
});

test('buffered live activity re-exposes a child when unpaused', async () => {
  const app = await start([ev(), child('a')]);
  app.click(action(kid(app, 'child a')));
  app.pause();
  app.emit(child('a', { kind: 'tool.start', tool: 'Read', text: undefined, ts: T }));
  assert.doesNotMatch(app.view.textContent, /child a/);
  app.pause();
  assert.match(app.view.textContent, /child a/);
  app.emit(child('a', { kind: 'turn.end', text: undefined, ts: T + 1 }));
  assert.match(app.view.textContent, /child a/);
});

test.skip('Columns offers a visible restore button when every provider is idle', async () => {
  const app = await start([ev(), child('a')]);
  app.click(action(kid(app, 'child a')));
  app.switchView('columns');
  const visible = n => { for (let p = n; p; p = p.parentNode) if (p.hidden) return false; return true; };
  const restore = app.view.querySelectorAll('.tdismissed-restore').find(visible);
  assert.ok(restore, 'restore is not inside a hidden provider column');
  app.click(restore);
  app.switchView('thread');
  assert.match(app.view.textContent, /child a/);
});

test('inactive ancestor with working descendant cannot be hidden', async () => {
  const source = 'gentle-shell';
  const app = await start([ev({ source }), ev({ source, sessionId: 'kid', parentSessionId: 'root', actorId: 'kid-task', actor: 'work', text: 'parent child' }), ev({ source, sessionId: 'grand', parentSessionId: 'kid', actorId: 'grand-task', actor: 'verify', kind: 'tool.start', tool: 'Read', ts: T })]);
  assert.equal(action(kid(app, 'parent child')), undefined);
  assert.match(app.view.textContent, /Read/);
});

test('stale child action cannot hide newly active work', async () => {
  const app = await start([ev(), child('a')]);
  const stale = action(kid(app, 'child a'));
  app.emit(child('a', { kind: 'tool.start', tool: 'Read', text: undefined, ts: T }));
  app.click(stale);
  assert.match(app.view.textContent, /child a/);
  assert.equal(app.storage.dismissedChildren, undefined);
  app.emit(child('a', { kind: 'turn.end', text: undefined, ts: T + 1 }));
  assert.match(app.view.textContent, /child a/);
});

test('AGY Gentle real child and orphan hide independently without changing Today counters', async () => {
  const base = { agent: 'agy', source: 'gentle-shell', model: 'gemini-4', effort: 'high' };
  const events = [ev({ ...base, text: 'agy root' }), ev({ ...base, sessionId: 'kid', parentSessionId: 'root', actorId: 'task', actor: 'work', text: 'agy child' }), ev({ ...base, sessionId: 'orphan', parentSessionId: 'missing', actorId: 'orphan-task', actor: 'work', text: 'agy orphan' }), ev({ ...base, sessionId: 'kid', parentSessionId: 'root', actorId: 'task', actor: 'work', kind: 'tool.end', tool: 'Read', text: undefined }), ev({ ...base, sessionId: 'kid', parentSessionId: 'root', actorId: 'task', actor: 'work', kind: 'turn.end', text: undefined })];
  const app = await start(events);
  const before = app.view.querySelector('.today').textContent;
  assert.match(before, /1/);
  app.click(action(kid(app, 'agy child')));
  assert.doesNotMatch(app.view.textContent, /agy child/); assert.match(app.view.textContent, /agy orphan/); assert.match(app.view.textContent, /agy root/);
  assert.equal(app.view.querySelector('.today').textContent, before);
  app.click(action(kid(app, 'agy orphan')));
  assert.doesNotMatch(app.view.textContent, /agy orphan/);
  assert.equal(app.view.querySelector('.today').textContent, before);
  app.click(app.view.querySelector('.tdismissed-restore'));
  assert.match(app.view.textContent, /agy child/); assert.match(app.view.textContent, /agy orphan/);
  assert.equal(app.view.querySelector('.today').textContent, before);
});

test.skip('child identity isolates other parents and sources and Columns can restore', async () => {
  const events = [ev(), child('a'), ev({ sessionId: 'other', text: 'other root' }), child('a', { sessionId: 'other', text: 'other child' }), ev({ source: 'gentle-shell', sessionId: 'groot', text: 'gentle root' }), ev({ source: 'gentle-shell', sessionId: 'a', parentSessionId: 'groot', actorId: 'task', actor: 'work', text: 'gentle sibling' })];
  const storage = {}; let app = await start(events, 'thread', storage); app.click(action(kid(app, 'child a')));
  assert.match(app.view.textContent, /other child/); assert.match(app.view.textContent, /gentle sibling/);
  app.switchView('columns');
  assert.doesNotMatch(app.view.textContent, /child a/);
  app = await start(events, 'columns', storage);
  assert.doesNotMatch(app.view.textContent, /child a/);
  app.click(app.view.querySelector('.tdismissed-restore'));
  assert.match(app.view.textContent, /child a/);
});
