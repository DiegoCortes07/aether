const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Minimal DOM (same pattern as card-ask.test.cjs) plus mocked xterm.js and fit addon.
// innerHTML is a trap: terminal metadata must be rendered with textContent only.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false;
    this.style = { setProperty() {} };
    const self = this;
    this.classList = {
      add(...c) { self.className = [...new Set([...self.className.split(' ').filter(Boolean), ...c])].join(' '); },
      remove(...c) { self.className = self.className.split(' ').filter(x => x && !c.includes(x)).join(' '); },
      toggle(c, on) { on ? this.add(c) : this.remove(c); },
      contains(c) { return self.className.split(' ').includes(c); },
    };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0] || null; }
  get className() { return this._cls; }
  set className(v) { this._cls = String(v); }
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  appendChild(n) { this.append(n); return n; }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return null; }
  focus() {}
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = n => [n, ...n.children.flatMap(walk)];
const fire = (node, name) => (node.handlers[name] || []).map(fn => fn({ target: node, currentTarget: node, preventDefault() {}, stopPropagation() {} }));
const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; };
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise(r => setImmediate(r)); };
const b64 = s => Buffer.from(s, 'utf8').toString('base64');
const text = bytes => Buffer.from(bytes).toString('utf8');
const cls = (n, c) => (n.className || '').split(' ').includes(c);

const T0 = 1700000000000;
const S1 = { id: 't1', program: 'gentle-shell', title: 'Refactor <b>x</b>', cwd: 'C:\\work\\alpha', linkedSessionId: 'sess-1', startedMs: T0, alive: true, exitCode: null };
const S2 = { id: 't2', program: 'gentle-shell', title: 'Old run', cwd: 'C:\\work\\beta', linkedSessionId: 'sess-9', startedMs: T0 + 1000, alive: false, exitCode: 3 };
const S3 = { id: 't3', program: 'gentle-shell', title: 'Fresh', cwd: 'C:\\work\\gamma', linkedSessionId: 'sess-new', startedMs: T0 + 2000, alive: true, exitCode: null };
const PROGRAMS = [
  { id: 'gentle-shell', label: 'Gentle Shell', available: true, canResume: true },
  { id: 'claude', label: 'Claude Code', available: true, canResume: true },
  { id: 'codex', label: 'Codex', available: true, canResume: true },
  { id: 'opencode', label: 'OpenCode', available: true, canResume: true },
  { id: 'missing-one', label: 'Missing', available: false, canResume: false },
];
const PROJECTS = [{ project: '/work/alpha', events: 12, lastTs: T0 }, { project: '/work/beta', events: 3, lastTs: T0 + 5 }];
const EVENTS = [
  { id: 'p1', agent: 'claude', sessionId: 'sess-1', project: '/work/alpha', ts: T0, kind: 'prompt', text: 'Fix the parser' },
  { id: 'm1', agent: 'claude', sessionId: 'sess-1', project: '/work/alpha', ts: T0 + 1000, kind: 'message', text: 'Looking at it' },
  { id: 'q1', agent: 'claude', sessionId: 'sess-2', project: '/work/beta', ts: T0 + 4000, kind: 'prompt', text: 'Other session' },
];
const preview = () => ({ contextHash: 'h1', contextTs: T0, bytes: 10, text: 'ctx', eventCount: 1, truncated: false, refs: [] });
const answer = () => ({ requestId: 'r1', contextHash: 'h1', contextTs: T0, model: 'm', provider: 'agy', cached: false,
  observed: [{ text: 'It ran a tool.', refs: [] }], interpretation: [], unavailable: [], droppedRefs: 0 });

async function start({ handlers = {}, hostRunning = true, sessions = [S1, S2], events = EVENTS, asyncTerm = false } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'assistant', 'assistant-pop',
    'terminals', 'terminals-pop', 'term-view'].map(id => [id, new Node()]));
  ids['assistant-pop'].hidden = true; ids['terminals-pop'].hidden = true; ids['term-view'].hidden = true;
  const listeners = new Map(); const calls = []; const timers = []; const terms = []; const winHandlers = {};
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: t => { const n = new Node('#text'); n.text = String(t); return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  class Terminal {
    constructor(opts) { this.opts = opts; this.cols = 80; this.rows = 24; this.written = []; this.queue = []; this.resets = 0; this.dataFns = []; terms.push(this); }
    open(node) { this.parent = node; }
    write(d, done) { if (asyncTerm) this.queue.push({ d, done }); else { this.written.push(d); done?.(); } }
    drain() { const item = this.queue.shift(); if (item) { this.written.push(item.d); item.done?.(); } }
    reset() { this.resets++; this.written.push('<reset>'); }
    onData(fn) { this.dataFns.push(fn); return { dispose() {} }; }
    attachCustomKeyEventHandler(fn) { this.keyFn = fn; }
    onResize() { return { dispose() {} }; }
    loadAddon(a) { a.term = this; }
    dispose() {}
    focus() {}
    type(s) { for (const fn of this.dataFns) fn(s); }
  }
  class FitAddon {
    fit() { if (this.term) { this.term.cols = 100; this.term.rows = 30; } }
    proposeDimensions() { return { cols: 100, rows: 30 }; }
  }
  const defaults = {
    term_host_running: () => hostRunning,
    term_sessions: () => sessions,
    term_programs: () => PROGRAMS,
    term_spawn: () => ({ id: 't3', linkedSessionId: 'sess-new' }),
    term_attach: () => null, term_detach: () => null, term_write: () => null, term_resize: () => null,
    term_kill: () => null, term_forget: () => null,
    assistant_status: () => ({ available: true, model: 'agy-model', agentReady: true, fallback: { enabled: false } }),
    assistant_projects: () => PROJECTS,
    assistant_documents: () => [],
    assistant_preview: () => preview(),
    assistant_ask: () => answer(),
    assistant_cancel: () => null,
    get_recent: () => events, get_usage: () => [], get_claude_usage_status: () => ({ state: 'waitingForStatusline', lastReceivedMs: null }),
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async (name, args) => {
      args = args === undefined ? undefined : JSON.parse(JSON.stringify(args)); calls.push({ name, args });
      return (handlers[name] || defaults[name] || (() => ''))(args);
    } },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri, Terminal, FitAddon: { FitAddon }, addEventListener: (n, fn) => { (winHandlers[n] ||= []).push(fn); } },
    location: { hash: '' }, console, atob, btoa, TextEncoder,
    localStorage: { getItem() {}, setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); return timers.length; }, setInterval() {},
  });
  await settle();
  const app = {
    ids, calls, listeners, terms, winHandlers,
    dock: ids['terminals-pop'], tv: ids['term-view'], pop: ids['assistant-pop'],
    named: name => calls.filter(c => c.name === name),
    flush() { while (timers.length) timers.shift()(); },
    async cards() { for (let i = 0; i < 3; i++) { await settle(); app.flush(); } },
    async emit(name, payload) { assert.ok(listeners.has(name), `subscribed to ${name}`); listeners.get(name)({ payload }); await settle(); },
    async click(node) { assert.ok(node, 'clickable node exists'); fire(node, 'click'); await settle(); },
    async openDock() { await app.click(ids.terminals); },
    rows: () => app.dock.querySelectorAll('.td-item'),
    row: id => app.rows().find(r => r.dataset.id === id),
    async openView(id) { await app.openDock(); await app.click(app.row(id).querySelector('.td-open')); },
    q: (root, c) => { const n = root.querySelector('.' + c); assert.ok(n, `missing .${c}`); return n; },
  };
  return app;
}

// ---- loading the history of a Claude session (docs/session-history.md) ---------------------------
const cardOf = b => { let c = b.parentNode; while (c && !cls(c, 'scard')) c = c.parentNode; return c; };
const buttons = (app, label) => walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === label);
const histButton = (app, text) => buttons(app, 'Cargar historial').find(b => cardOf(b).textContent.includes(text));
const resumeButton = (app, text) => buttons(app, 'Continuar aquí').find(b => cardOf(b).textContent.includes(text));
const cardWith = (app, text) => walk(app.ids.view).find(n => cls(n, 'scard') && n.textContent.includes(text));
const composeStatus = (app, text) => walk(cardWith(app, text)).find(n => cls(n, 'compose-status'));
const stateOf = (app, text) => walk(cardWith(app, text)).find(n => cls(n, 'sc-state')).dataset.state;
const RS = (over) => ({ id: 'e', agent: 'claude', sessionId: 'sess-claude-1', project: '/work/beta', ts: T0, kind: 'prompt', text: 'p', ...over });
const OPENCODE = RS({ id: 'o1', sessionId: 'ses_opencode01', agent: 'opencode', project: '/work/delta', text: 'prompt opencode', ts: T0 + 60 });
const LIVE = [
  RS({ id: 'a1', sessionId: 'claude-free-0001', project: '/work/free', text: 'prompt free' }),
  RS({ id: 'a2', sessionId: 'claude-other-001', project: '/work/other', text: 'prompt other', ts: T0 + 10 }),
  RS({ id: 'a3', sessionId: 'codex-sess-0001', agent: 'codex', project: '/work/gamma', text: 'prompt codex', ts: T0 + 20 }),
  RS({ id: 'a4', sessionId: 'pi-session-0001', agent: 'claude', source: 'gentle-shell', project: '/work/pi', text: 'prompt pi', ts: T0 + 30 }),
  RS({ id: 'a5', sessionId: 'short', project: '/work/short', text: 'prompt short', ts: T0 + 40 }),
  RS({ id: 'b1', sessionId: 'claude-parent-001', project: '/work/parent', text: 'prompt parent', ts: T0 + 50 }),
  RS({ id: 'b2', sessionId: 'claude-parent-001', project: '/work/parent', kind: 'message', actor: 'Explore', actorId: 'sub-a', text: 'prompt child', ts: T0 + 55 }),
  OPENCODE,
];
const names = (app, ...wanted) => app.calls.map(c => c.name).filter(n => wanted.includes(n));

test('Continuar aquí on a Claude card asks for its history right after the terminal starts, with the card session id', async () => {
  const app = await start({ events: LIVE, sessions: [], handlers: { backfill_session: () => ({ events: 12, truncated: false }) } });
  await app.cards();
  await app.click(resumeButton(app, 'prompt free'));
  assert.deepEqual(names(app, 'term_spawn', 'backfill_session', 'term_attach'), ['term_spawn', 'backfill_session', 'term_attach']);
  assert.deepEqual(app.named('backfill_session').map(c => c.args), [{ sessionId: 'claude-free-0001' }]);
  assert.equal(app.tv.hidden, false, 'the terminal view opens as before');
});

test('only Claude hook sessions are backfilled on resume: Gentle Shell and the other agents never call it', async () => {
  for (const text of ['prompt codex', 'prompt pi', 'prompt opencode']) {
    const one = await start({ events: LIVE, sessions: [] });
    await one.cards();
    await one.click(resumeButton(one, text));
    assert.equal(one.named('term_spawn').length, 1, `${text}: resumed`);
    assert.equal(one.named('backfill_session').length, 0, `${text}: no backfill`);
  }
});

test('a failing backfill never undoes the resume: the terminal stays open and the message shows in the dock error area', async () => {
  const fail = () => { throw { code: 'not_found', message: 'No se encontró el historial de esta sesión en este equipo' }; };
  const app = await start({ events: LIVE, sessions: [], handlers: { backfill_session: fail } });
  await app.cards();
  await app.click(resumeButton(app, 'prompt free'));
  await app.cards();
  assert.equal(app.named('term_spawn').length, 1);
  assert.equal(app.named('term_attach').length, 1, 'the terminal was still attached');
  assert.equal(app.tv.hidden, false);
  assert.match(app.q(app.dock, 'td-error').textContent, /No se encontró el historial de esta sesión/);
  assert.match(composeStatus(app, 'prompt free').textContent, /No se encontró el historial/, 'and on the card');
});

test('Cargar historial is offered only on top-level Claude hook cards with a valid session id', async () => {
  const app = await start({ events: LIVE, sessions: [] });
  await app.cards();
  assert.ok(histButton(app, 'prompt free'));
  assert.ok(histButton(app, 'prompt other'));
  assert.ok(histButton(app, 'prompt parent'));
  assert.equal(buttons(app, 'Cargar historial').length, 3, 'not on Codex, OpenCode, Gentle Shell, short ids or sub-agent cards');
  assert.equal(histButton(app, 'prompt free').title, 'Cargar historial');
});

test('Cargar historial calls the command once, says how much arrived and disappears for that session', async () => {
  const app = await start({ events: LIVE, sessions: [], handlers: { backfill_session: () => ({ events: 7, truncated: false }) } });
  await app.cards();
  await app.click(histButton(app, 'prompt free'));
  await app.cards();
  assert.deepEqual(app.named('backfill_session').map(c => c.args), [{ sessionId: 'claude-free-0001' }]);
  assert.match(composeStatus(app, 'prompt free').textContent, /Historial cargado \(7 eventos\)/);
  assert.equal(histButton(app, 'prompt free'), undefined, 'loaded in this run');
  assert.ok(histButton(app, 'prompt other'), 'other sessions are untouched');
  // Resuming a session whose history is already loaded does not ask again.
  await app.click(resumeButton(app, 'prompt free'));
  assert.equal(app.named('backfill_session').length, 1);
});

test('Cargar historial says so when there is nothing older, and keeps the button after a failure', async () => {
  let reply = { events: 0, truncated: false };
  const app = await start({ events: LIVE, sessions: [], handlers: { backfill_session: () => { if (reply instanceof Error) throw reply; return reply; } } });
  await app.cards();
  await app.click(histButton(app, 'prompt other'));
  await app.cards();
  assert.match(composeStatus(app, 'prompt other').textContent, /No hay historial anterior/);

  reply = Object.assign(new Error('No se pudo leer el historial de esta sesión'), { code: 'io' });
  await app.click(histButton(app, 'prompt free'));
  await app.cards();
  assert.match(composeStatus(app, 'prompt free').textContent, /No se pudo leer el historial/);
  assert.ok(histButton(app, 'prompt free'), 'a failed load can be retried');
  assert.equal(composeStatus(app, 'prompt other').textContent.includes('No se pudo'), false);

  reply = { events: 1, truncated: true };
  await app.click(histButton(app, 'prompt free'));
  await app.cards();
  assert.match(composeStatus(app, 'prompt free').textContent, /Historial cargado \(1 evento\)/);
  assert.match(composeStatus(app, 'prompt free').textContent, /solo lo más reciente/);
});

test('clearing the events lets the history of a session be loaded again', async () => {
  const app = await start({ events: LIVE, sessions: [], handlers: { backfill_session: () => ({ events: 2, truncated: false }) } });
  await app.cards();
  await app.click(histButton(app, 'prompt free'));
  await app.cards();
  assert.equal(histButton(app, 'prompt free'), undefined);
  await app.click(app.ids.clear);
  await app.emit('agent-event', RS({ id: 'n2', sessionId: 'claude-free-0001', project: '/work/free', text: 'prompt free', ts: T0 + 100 }));
  await app.cards();
  assert.ok(histButton(app, 'prompt free'));
});

// ---- replayed events in the UI ---------------------------------------------------------------------

const OLD = Date.now() - 3 * 3600e3; // well before this run started
let seq = 0;
const bf = (over) => ({ id: `bf-${++seq}`, agent: 'claude', sessionId: 'claude-old-0001', project: '/work/old', ts: OLD, kind: 'message', ...over });
const HISTORY = () => [
  bf({ kind: 'prompt', text: 'old question', ts: OLD }),
  bf({ kind: 'message', text: 'old answer', model: 'claude-opus-5-5', ts: OLD + 1000 }),
  bf({ kind: 'tool.start', tool: 'Bash', detail: 'cargo test', callId: 'tu1', status: 'pending', ts: OLD + 2000 }),
  bf({ kind: 'tool.end', tool: 'Bash', detail: 'cargo test', callId: 'tu1', status: 'ok', durationMs: 1500, ts: OLD + 3500 }),
  bf({ kind: 'subagent.start', tool: 'Explore', callId: 'ab12', ts: OLD + 4000 }),
  bf({ kind: 'message', text: 'sub found it', actor: 'Explore', actorId: 'ab12', ts: OLD + 4500 }),
  bf({ kind: 'subagent.end', tool: 'Explore', callId: 'ab12', ts: OLD + 5000 }),
  bf({ kind: 'turn.end', ts: OLD + 6000 }),
];
const replay = async (app, evs) => { for (const e of evs) await app.emit('agent-event', e); await app.cards(); };

test('a card with no earlier events is complete after a replay and does not look like it is working', async () => {
  const app = await start({ events: [], sessions: [] });
  await replay(app, HISTORY());
  const card = cardWith(app, 'old question');
  assert.ok(card, 'the session appears');
  const text = card.textContent;
  for (const piece of ['old question', 'old answer', 'herramientas', 'sub found it', 'Explore']) assert.ok(text.includes(piece), `has ${piece}`);
  assert.equal(stateOf(app, 'old question'), 'finished');
  assert.equal(walk(app.ids.view).filter(n => cls(n, 'live-item')).length, 0, 'nothing is running or thinking');
  const subs = walk(card).filter(n => cls(n, 'thread-child'));
  assert.deepEqual(subs.map(s => s.dataset.identity), ['ab12'], 'the sub-agent has its own card');
});

test('replayed events older than the app start do not inflate Today', async () => {
  const app = await start({ events: [], sessions: [] });
  const today = () => app.ids.view.querySelector('.today');
  await replay(app, HISTORY());
  assert.ok(!walk(today()).some(n => cls(n, 'td-since')), 'the start-of-day marker is not moved to the replayed past');
  assert.match(today().textContent, /Aún no hay nada/, 'no turns, tools or working time');
});

test('replayed events that happened after this run started do count in Today', async () => {
  const app = await start({ events: [], sessions: [] });
  const now = Date.now();
  await replay(app, [
    bf({ sessionId: 'claude-new-0001', kind: 'prompt', text: 'fresh', ts: now + 1000 }),
    bf({ sessionId: 'claude-new-0001', kind: 'tool.start', tool: 'Read', callId: 'r1', status: 'pending', ts: now + 2000 }),
    bf({ sessionId: 'claude-new-0001', kind: 'tool.end', tool: 'Read', callId: 'r1', status: 'ok', ts: now + 2500 }),
    bf({ sessionId: 'claude-new-0001', kind: 'turn.end', ts: now + 3000 }),
  ]);
  const t = app.ids.view.querySelector('.today').textContent;
  assert.ok(t.includes('1turno'), t);
  assert.ok(t.includes('1herramienta'), t);
});

test('a replay cannot rewind or clear a session that is working right now', async () => {
  const now = Date.now();
  const liveSession = [
    { id: 'l1', agent: 'claude', sessionId: 'claude-old-0001', project: '/work/old', ts: now - 5000, kind: 'prompt', text: 'current question' },
    { id: 'l2', agent: 'claude', sessionId: 'claude-old-0001', project: '/work/old', ts: now - 2000, kind: 'tool.start', tool: 'Edit', detail: 'src/live.rs', callId: 'live-tool', status: 'pending' },
  ];
  const app = await start({ events: liveSession, sessions: [] });
  await app.cards();
  assert.equal(stateOf(app, 'current question'), 'active');
  await replay(app, HISTORY());
  assert.equal(stateOf(app, 'current question'), 'active', 'an old Stop does not end the live turn');
  const text = cardWith(app, 'current question').textContent;
  assert.ok(text.includes('Edit src/live.rs'), 'the running tool is still running');
  assert.ok(text.includes('old question') && text.includes('old answer'), 'the history is part of the same card');
  const earlier = walk(cardWith(app, 'current question')).find(n => cls(n, 'sc-history'));
  assert.ok(earlier && earlier.textContent.includes('old question') && !earlier.textContent.includes('current question'),
    'sorted into the feed by time: the replayed turn is an earlier turn, the live prompt stays the latest');
});

test('the same replayed event twice is ingested once', async () => {
  const app = await start({ events: [], sessions: [] });
  const evs = HISTORY();
  await replay(app, evs);
  const first = cardWith(app, 'old question').textContent;
  await replay(app, evs);
  assert.equal(cardWith(app, 'old question').textContent, first);
  assert.equal(walk(app.ids.view).filter(n => cls(n, 'scard') && n.textContent.includes('old question')).length, 1);
});
