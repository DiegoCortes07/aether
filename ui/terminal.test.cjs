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
  scrollIntoView() { this.scrollIntoViewCalls = (this.scrollIntoViewCalls || 0) + 1; }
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
  { id: 'agy', label: 'Antigravity CLI', available: true, canResume: true },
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

async function start({ handlers = {}, hostRunning = true, sessions = [S1, S2], events = EVENTS, asyncTerm = false, clock = null } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'assistant', 'assistant-pop',
    'terminals', 'terminals-pop', 'term-view'].map(id => [id, new Node()]));
  ids['assistant-pop'].hidden = true; ids['terminals-pop'].hidden = true; ids['term-view'].hidden = true;
  const listeners = new Map(); const calls = []; const timers = []; const terms = []; const winHandlers = {};
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: t => { const n = new Node('#text'); n.text = String(t); return n; },
    querySelectorAll: selector => selector === '.sc-ask' ? ids.view.querySelectorAll(selector) : [], addEventListener() {},
  };
  class Terminal {
    constructor(opts) { this.opts = opts; this.cols = 80; this.rows = 24; this.written = []; this.queue = []; this.resets = 0; this.dataFns = []; this.scrollFns = []; this.buffer = { active: { viewportY: 0, baseY: 0 } }; terms.push(this); }
    open(node) { this.parent = node; }
    write(d, done) { if (asyncTerm) this.queue.push({ d, done }); else { this.written.push(d); done?.(); } }
    drain() { const item = this.queue.shift(); if (item) { this.written.push(item.d); this.buffer.active.baseY = Math.max(this.buffer.active.baseY, this.buffer.active.viewportY) + 10; this.buffer.active.viewportY = this.buffer.active.baseY; this.scrollFns.forEach(fn => fn(this.buffer.active.viewportY)); item.done?.(); } }
    onScroll(fn) { this.scrollFns.push(fn); return { dispose() {} }; }
    scrollToLine(line) { this.buffer.active.viewportY = line; this.scrollFns.forEach(fn => fn(line)); }
    userScroll(line) { this.buffer.active.viewportY = line; this.scrollFns.forEach(fn => fn(line)); }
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
    ...(clock ? { Date: class extends Date { static now() { return clock.t; } } } : {}),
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

test('console is default, uses the selected project folder, and direct launch remains available', async () => {
  const programs = [...PROGRAMS, { id: 'shell', label: 'Consola', available: true }];
  const app = await start({ handlers: { term_programs: () => programs } });
  await app.openDock();
  const program = app.q(app.dock, 'td-program');
  const folders = app.q(app.dock, 'td-folders');
  assert.equal(program.value, 'shell');
  assert.equal(app.q(app.dock, 'td-start').textContent, 'Abrir consola');
  folders.value = '/work/beta'; fire(folders, 'change');
  await app.click(app.q(app.dock, 'td-start'));
  assert.equal(app.named('term_spawn')[0].args.program, 'shell');
  assert.equal(app.named('term_spawn')[0].args.cwd, '/work/beta');
  const fallback = await start(); await fallback.openDock();
  assert.equal(fallback.q(fallback.dock, 'td-program').value, 'gentle-shell');
  assert.equal(fallback.q(fallback.dock, 'td-start').textContent, 'Nueva terminal');
});

test('console agent labels are literal and show when a run ends without claiming it is active', async () => {
  const shell = { ...S1, program: 'shell', linkedSessionId: null, agents: [{ agent: '<img onerror=x>', endedMs: null }] };
  const app = await start({ sessions: [shell] }); await app.openDock();
  assert.equal(app.q(app.row('t1'), 'td-agent').textContent, '▸ <img onerror=x>');
  await app.emit('term-list', [{ ...shell, agents: [{ agent: '<img onerror=x>', endedMs: T0 + 1 }] }]);
  assert.equal(app.q(app.row('t1'), 'td-agent').textContent, 'Finalizó: <img onerror=x>');
});

test('console card actions disappear when the host removes the ended run link', async () => {
  const shell = { ...S1, program: 'shell', agents: [{ agent: 'claude', endedMs: null }] };
  const app = await start({ sessions: [shell] }); await app.cards();
  const card = () => walk(app.ids.view).find(n => cls(n, 'scard') && n.textContent.includes('Fix the parser'));
  assert.ok(walk(card()).some(n => cls(n, 'sc-act') && n.textContent === 'Terminal'));
  await app.emit('term-list', [{ ...shell, linkedSessionId: null, agents: [{ agent: 'claude', endedMs: T0 + 1 }] }]);
  await app.cards();
  assert.ok(!walk(card()).some(n => cls(n, 'sc-act') && n.textContent === 'Terminal'));
  assert.equal(app.named('term_write').length, 0);
});

test('startup reconnects only to a running host and the header counts live sessions', async () => {
  const idle = await start({ hostRunning: false });
  assert.equal(idle.named('term_host_running').length, 1);
  assert.equal(idle.named('term_sessions').length, 0, 'opening Radar never starts a host by itself');
  assert.equal(idle.named('term_programs').length, 0);
  assert.equal(idle.ids.terminals.querySelector('.term-count').textContent, '0');

  const app = await start();
  assert.equal(app.named('term_sessions').length, 1);
  assert.equal(app.ids.terminals.querySelector('.term-count').textContent, '1', 'only running sessions count');
  await app.emit('term-list', [S1, S2, S3]);
  assert.equal(app.ids.terminals.querySelector('.term-count').textContent, '2');
});

test('the dock lists hosted sessions literally, with Stop for running and Forget for exited only', async () => {
  const app = await start();
  assert.equal(app.dock.hidden, true);
  await app.openDock();
  assert.equal(app.dock.hidden, false);
  assert.equal(app.ids.terminals.getAttribute('aria-expanded'), 'true');
  assert.equal(app.pop.hidden, true, 'the Assistant stays closed');
  assert.equal(app.rows().length, 2);
  const r1 = app.row('t1'), r2 = app.row('t2');
  assert.equal(app.q(r1, 'td-title').textContent, 'Refactor <b>x</b>', 'an HTML-looking title stays text');
  assert.equal(app.q(r1, 'td-prog').textContent, 'gentle-shell');
  assert.equal(app.q(r1, 'td-folder').textContent, 'alpha');
  assert.equal(app.q(r1, 'td-folder').title, 'C:\\work\\alpha');
  assert.equal(app.q(r1, 'td-state').textContent, 'en ejecución');
  assert.equal(app.q(r2, 'td-state').textContent, 'finalizada (código 3)');
  assert.ok(app.q(r1, 'td-time').textContent.length > 0);
  assert.ok(r1.querySelector('.td-stop') && !r1.querySelector('.td-forget'));
  assert.ok(!r2.querySelector('.td-stop') && r2.querySelector('.td-forget'));
  await app.click(r2.querySelector('.td-forget'));
  assert.deepEqual(app.named('term_forget').map(c => c.args), [{ id: 't2' }]);
  // Opening the Usage popover closes the dock, like the other popovers.
  await app.click(app.ids.usage);
  assert.equal(app.dock.hidden, true);
});

test('Stop asks for confirmation in the UI before killing, in the dock and in the view', async () => {
  const app = await start();
  await app.openDock();
  await app.click(app.row('t1').querySelector('.td-stop'));
  assert.equal(app.named('term_kill').length, 0, 'nothing is killed on the first click');
  await app.click(app.q(app.dock, 'term-confirm-no'));
  assert.equal(app.named('term_kill').length, 0);
  await app.click(app.row('t1').querySelector('.td-stop'));
  await app.click(app.q(app.dock, 'term-confirm-yes'));
  assert.deepEqual(app.named('term_kill').map(c => c.args), [{ id: 't1' }]);

  const view = await start();
  await view.openView('t1');
  await view.click(view.q(view.tv, 'tv-stop'));
  assert.equal(view.named('term_kill').length, 0);
  await view.click(view.q(view.tv, 'term-confirm-yes'));
  assert.deepEqual(view.named('term_kill').map(c => c.args), [{ id: 't1' }]);
});

test('New Gentle Shell spawns in the chosen folder with the fitted size and opens the view', async () => {
  const app = await start();
  await app.openDock();
  const prog = app.q(app.dock, 'td-program');
  assert.deepEqual(prog.children.map(o => o.value), ['gentle-shell', 'claude', 'codex', 'opencode', 'agy'], 'only available programs');
  assert.deepEqual(prog.children.map(o => o.textContent), ['Gentle Shell', 'Claude Code', 'Codex', 'OpenCode', 'Antigravity CLI']);
  const folders = app.q(app.dock, 'td-folders');
  assert.ok(folders.children.some(o => o.value === '/work/alpha'), 'known project folders are offered');
  folders.value = '/work/alpha'; fire(folders, 'change'); await settle();
  const title = app.q(app.dock, 'td-title-in'); title.value = 'My task';
  await app.click(app.q(app.dock, 'td-start'));
  assert.deepEqual(app.named('term_spawn').map(c => c.args), [{ program: 'gentle-shell', cwd: '/work/alpha', title: 'My task', cols: 100, rows: 30 }]);
  assert.deepEqual(app.named('term_attach').map(c => c.args), [{ id: 't3' }]);
  assert.equal(app.tv.hidden, false);

  // A free path wins over the picker; a backend error is shown as text.
  const bad = await start({ handlers: { term_spawn: () => { throw { code: 'bad_cwd', message: 'The folder must be an existing local directory' }; } } });
  await bad.openDock();
  const path = bad.q(bad.dock, 'td-path'); path.value = 'D:\\elsewhere';
  await bad.click(bad.q(bad.dock, 'td-start'));
  assert.equal(bad.named('term_spawn')[0].args.cwd, 'D:\\elsewhere');
  assert.equal(bad.named('term_spawn')[0].args.title, undefined, 'no title when none was typed');
  assert.match(bad.q(bad.dock, 'td-error').textContent, /existing local directory/);
  assert.equal(bad.tv.hidden, true);
});

test('the view attaches, replays the snapshot, streams output, sends keys and nudges the size once', async () => {
  const app = await start();
  await app.openView('t1');
  assert.equal(app.tv.hidden, false);
  assert.deepEqual(app.named('term_attach').map(c => c.args), [{ id: 't1' }]);
  assert.equal(app.terms.length, 1);
  const t = app.terms[0];
  assert.match(String(t.opts.fontFamily || ''), /mono|Consolas|monospace/i);
  assert.deepEqual(app.named('term_resize').map(c => c.args), [{ id: 't1', cols: 100, rows: 29 }, { id: 't1', cols: 100, rows: 30 }]);
  assert.match(app.q(app.tv, 'tv-title').textContent, /Refactor <b>x<\/b>/);
  assert.equal(app.q(app.tv, 'tv-state').textContent, 'en ejecución');

  await app.emit('term-output', { id: 't1', data: b64('earlier'), snapshot: true });
  const resetAt = t.written.lastIndexOf('<reset>');
  assert.ok(resetAt >= 0, 'snapshot resets first');
  assert.equal(text(t.written[resetAt + 1]), 'earlier');
  assert.ok(t.written[resetAt + 1] instanceof Uint8Array || ArrayBuffer.isView(t.written[resetAt + 1]));
  const resets = t.resets;
  await app.emit('term-output', { id: 't1', data: b64('live ñ'), snapshot: false });
  assert.equal(text(t.written[t.written.length - 1]), 'live ñ');
  assert.equal(t.resets, resets, 'live output never resets');
  const before = t.written.length;
  await app.emit('term-output', { id: 't2', data: b64('other'), snapshot: false });
  assert.equal(t.written.length, before, 'output of another session is ignored');

  t.type('ls\r'); t.type('ñ'); await settle();
  assert.deepEqual(app.named('term_write').map(c => c.args), [{ id: 't1', data: b64('ls\r') }, { id: 't1', data: b64('ñ') }]);

  // Window resize refits and reports the new size.
  t.cols = 1; (app.winHandlers.resize || []).forEach(fn => fn()); app.flush(); await settle();
  assert.equal(app.named('term_resize').length, 2, 'unchanged size is not resent');

  await app.click(app.q(app.tv, 'tv-min'));
  assert.deepEqual(app.named('term_detach').map(c => c.args), [{ id: 't1' }]);
  assert.equal(app.tv.hidden, true);
  assert.equal(app.named('term_kill').length, 0, 'minimizing never stops the session');
  assert.equal(app.named('term_resize').length, 2, 'the nudge is sent once per attach');
});

test('terminal output preserves the viewport and a user scroll during a pending write', async () => {
  const app = await start({ asyncTerm: true });
  await app.openView('t1');
  const t = app.terms[0];
  t.userScroll(20);
  await app.emit('term-output', { id: 't1', data: b64('first') });
  t.userScroll(12);
  await app.emit('term-output', { id: 't1', data: b64('second') });
  t.drain();
  assert.equal(t.buffer.active.viewportY, 12);
  t.drain();
  assert.equal(t.buffer.active.viewportY, 12);
});

test('asynchronous output resets after pending writes and drops stale generations', async () => {
  const app = await start({ asyncTerm: true });
  await app.openView('t1');
  const t = app.terms[0];
  await app.emit('term-output', { id: 't1', data: b64('OLD') });
  await app.emit('term-output', { id: 't1', data: b64('NEW'), snapshot: true });
  t.drain(); await settle();
  t.drain(); await settle();
  const reset = t.written.lastIndexOf('<reset>');
  assert.deepEqual(t.written.slice(reset + 1).map(text), ['NEW']);
  await app.emit('term-output', { id: 't1', data: b64('in flight') });
  await app.emit('term-output', { id: 't1', data: b64('discard me') });
  await app.openView('t2');
  await app.emit('term-output', { id: 't2', data: '!!!', snapshot: false });
  await app.emit('term-output', { id: 't2', data: b64('OTHER'), snapshot: true });
  t.drain(); await settle(); t.drain(); await settle();
  const last = t.written.lastIndexOf('<reset>');
  assert.deepEqual(t.written.slice(last + 1).map(text), ['OTHER']);
});

test('delayed attach is detached after minimize and same-id reopen stays attached', async () => {
  const gate = deferred(); const done = []; let count = 0;
  const app = await start({ handlers: {
    term_attach: async ({ id }) => { if (++count === 1) await gate.promise; done.push('attach ' + id); },
    term_detach: ({ id }) => { done.push('detach ' + id); },
  } });
  await app.openView('t1');
  await app.click(app.q(app.tv, 'tv-min'));
  await app.openView('t1');
  gate.resolve(); await settle();
  assert.deepEqual(done, ['attach t1', 'detach t1', 'attach t1']);
  await app.click(app.q(app.tv, 'tv-min'));
  assert.deepEqual(done, ['attach t1', 'detach t1', 'attach t1', 'detach t1']);
});

test('pending keystrokes remain FIFO and retain their owner across a switch', async () => {
  const gate = deferred(); let n = 0;
  const app = await start({ handlers: { term_write: async () => { if (++n === 1) await gate.promise; } } });
  await app.openView('t1'); app.terms[0].type('A'); app.terms[0].type('B'); await settle();
  await app.openView('t2'); gate.resolve(); await settle();
  assert.deepEqual(app.named('term_write').map(c => [c.args.id, text(Buffer.from(c.args.data, 'base64'))]), [['t1', 'A'], ['t1', 'B']]);
});

test('exit shows the code and stops input', async () => {
  const app = await start();
  await app.openView('t1');
  await app.emit('term-exit', { id: 't1', code: 7 });
  assert.equal(app.q(app.tv, 'tv-state').textContent, 'finalizada (código 7)');
  app.terms[0].type('x'); await settle();
  assert.equal(app.named('term_write').length, 0);
  // The dock draws from the updated local list at once (before its refresh from the host returns).
  fire(app.ids.terminals, 'click');
  assert.equal(app.q(app.row('t1'), 'td-state').textContent, 'finalizada (código 7)');
  assert.ok(app.row('t1').querySelector('.td-forget') && !app.row('t1').querySelector('.td-stop'));
  await settle();
});

// Bridge the UI harness to the vendored asynchronous parser, not a synchronous mock.
async function realBridge(app) {
  const { Terminal: RealTerminal } = require('./vendor/xterm/xterm.js');
  const real = new RealTerminal({ cols: 80, rows: 24, allowProposedApi: true });
  let sent = 0, done = 0;
  app.terms[0].write = (data, cb) => {
    sent++;
    real.write(data, () => { done++; cb?.(); });
  };
  app.terms[0].reset = () => real.reset();
  return {
    real,
    async drained(min) {
      for (let i = 0; i < 200; i++) {
        if (sent >= min && done === sent) return;
        await new Promise(r => setTimeout(r, 5));
      }
      assert.fail('xterm callback drain timed out');
    },
  };
}

test('real xterm snapshot resets after pending output', async () => {
  const app = await start();
  await app.openView('t1');
  const bridge = await realBridge(app);
  try {
    app.listeners.get('term-output')({ payload: { id: 't1', data: b64('OLD'), snapshot: false } });
    app.listeners.get('term-output')({ payload: { id: 't1', data: b64('NEW'), snapshot: true } });
    await bridge.drained(2);
    assert.equal(bridge.real.buffer.active.getLine(0).translateToString(true), 'NEW');
  } finally { bridge.real.dispose(); }
});

test('real xterm switch drops stale generation output', async () => {
  const app = await start({ sessions: [S1, { ...S2, alive: true, exitCode: null }] });
  await app.openView('t1');
  await app.openDock();
  const target = app.row('t2').querySelector('.td-open');
  const bridge = await realBridge(app);
  try {
    app.listeners.get('term-output')({ payload: { id: 't1', data: b64('OLD'), snapshot: false } });
    app.listeners.get('term-output')({ payload: { id: 't1', data: b64('STALE'), snapshot: false } });
    fire(target, 'click');
    app.listeners.get('term-output')({ payload: { id: 't2', data: b64('OTHER'), snapshot: true } });
    await bridge.drained(2);
    assert.equal(bridge.real.buffer.active.getLine(0).translateToString(true), 'OTHER');
  } finally { bridge.real.dispose(); }
});

test('the Terminal card action appears only for hosted sessions and opens the right one', async () => {
  const app = await start();
  await app.cards();
  const buttons = walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === 'Terminal');
  assert.equal(buttons.length, 1, 'only the hosted session card offers Terminal');
  let card = buttons[0].parentNode; while (card && !cls(card, 'scard')) card = card.parentNode;
  assert.match(card.textContent, /Fix the parser/);
  await app.click(buttons[0]);
  assert.deepEqual(app.named('term_attach').map(c => c.args), [{ id: 't1' }]);
  assert.equal(app.tv.hidden, false);
});

test('Preguntar offers the terminal tail only for hosted cards, and it is part of the request', async () => {
  const gate = deferred();
  let asks = 0;
  const app = await start({ handlers: { assistant_ask: async () => { asks++; if (asks === 1) await gate.promise; return answer(); } } });
  await app.cards();
  const redraw = async () => { await settle(); app.flush(); await settle(); };
  const ask = text => walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === 'Preguntar')
    .find(b => { let c = b.parentNode; while (c && !cls(c, 'scard')) c = c.parentNode; return c && c.textContent.includes(text); });
  const panel = text => walk(app.ids.view).find(n => cls(n, 'sc-ask') && (() => { let c = n.parentNode; while (c && !cls(c, 'scard')) c = c.parentNode; return c && c.textContent.includes(text); })());
  const inside = (p, c) => walk(p).find(n => cls(n, c));
  await app.click(ask('Other session')); await redraw();
  assert.equal(inside(panel('Other session'), 'ask-term-box').parentNode.hidden, true, 'not hosted: no terminal option');
  await app.click(ask('Fix the parser')); await redraw();
  let p = panel('Fix the parser');
  const box = inside(p, 'ask-term-box');
  assert.equal(box.parentNode.hidden, false);
  assert.equal(box.checked, false);
  const share = inside(p, 'ask-consent-box'); share.checked = true; fire(share, 'change'); await redraw();
  p = panel('Fix the parser');
  const box2 = inside(p, 'ask-term-box'); box2.checked = true; fire(box2, 'change'); await redraw();
  p = panel('Fix the parser');
  fire(walk(p).filter(n => cls(n, 'ask-preset'))[0], 'click'); await redraw();
  const req = app.named('assistant_ask')[0].args.req;
  assert.equal(req.includeTerminal, true);
  assert.equal(req.session, 'sess-1');
  // Unticking while the answer is in flight discards it.
  const box3 = inside(panel('Fix the parser'), 'ask-term-box'); box3.checked = false; fire(box3, 'change'); await redraw();
  gate.resolve(); await redraw();
  assert.doesNotMatch(panel('Fix the parser').textContent, /It ran a tool/);
  fire(walk(panel('Fix the parser')).filter(n => cls(n, 'ask-preset'))[0], 'click'); await redraw();
  assert.equal('includeTerminal' in app.named('assistant_ask')[1].args.req, false);
});

test('the view Preguntar button opens the inline panel of the linked card and minimizes the view', async () => {
  const app = await start({ sessions: [S1, S3] });
  await app.cards();
  await app.openView('t1');
  await app.click(app.q(app.tv, 'tv-ask'));
  await settle(); app.flush(); await settle();
  assert.equal(app.pop.hidden, true, 'the popover stays closed');
  assert.equal(app.tv.hidden, true, 'the terminal view is minimized so the card is visible');
  const panel = walk(app.ids.view).find(n => cls(n, 'sc-ask'));
  assert.ok(panel, 'the linked card shows its panel');
  assert.equal(panel.scrollIntoViewCalls || 0, 0, 'opening Ask does not navigate the reading view');
  let card = panel.parentNode; while (card && !cls(card, 'scard')) card = card.parentNode;
  assert.ok(card.textContent.includes('Fix the parser'), 'it is the card of sess-1');
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0, 'opening sends nothing');
});

test('the view Preguntar button says so when the session has no observed card yet', async () => {
  const app = await start({ sessions: [S1, S3] });
  await app.cards();
  await app.openView('t3');
  await app.click(app.q(app.tv, 'tv-ask'));
  await settle(); app.flush(); await settle();
  assert.equal(app.pop.hidden, true);
  assert.equal(walk(app.ids.view).filter(n => cls(n, 'sc-ask')).length, 0);
  assert.match(app.q(app.tv, 'tv-error').textContent, /no hay tarjeta donde preguntar/);
  assert.equal(app.tv.hidden, false, 'the view stays open to show the message');
});

test('Detener on a hosted live card opens the dock already asking, and only kills after the confirmation', async () => {
  const app = await start({ sessions: [S1, S2] });
  await app.cards();
  const buttons = walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === 'Detener');
  assert.equal(buttons.length, 1, 'only the card whose terminal is alive offers it');
  await app.click(buttons[0]);
  assert.equal(app.dock.hidden, false, 'the dock opens');
  assert.equal(app.named('term_kill').length, 0, 'nothing is killed by the card button alone');
  assert.match(app.q(app.dock, 'term-confirm-text').textContent, /¿Detener esta terminal\?/);
  await app.click(app.q(app.dock, 'term-confirm-yes'));
  assert.deepEqual(app.named('term_kill').map(c => c.args), [{ id: 't1' }]);
});

// ---- create terminals from the app, and "Continuar aquí" ---------------------------------

test('the new-terminal form is visible with the dock, lists every available program and names the action', async () => {
  const app = await start();
  await app.openDock();
  const form = app.q(app.dock, 'td-new');
  assert.equal(form.hidden, false, 'the form is not collapsed');
  assert.match(app.q(form, 'td-form-title').textContent, /Nueva terminal|Crear/);
  assert.equal(app.q(app.dock, 'td-start').textContent, 'Nueva terminal');
  assert.equal(app.q(app.dock, 'td-start').disabled, false);
  assert.equal(app.q(app.dock, 'td-reason').textContent, '', 'no reason while a program is available');
  const prog = app.q(app.dock, 'td-program');
  assert.deepEqual(prog.children.map(o => [o.value, o.textContent]),
    [['gentle-shell', 'Gentle Shell'], ['claude', 'Claude Code'], ['codex', 'Codex'], ['opencode', 'OpenCode'], ['agy', 'Antigravity CLI']]);
  // Picking another program spawns that one.
  prog.value = 'codex';
  app.q(app.dock, 'td-path').value = 'C:\\work\\x';
  await app.click(app.q(app.dock, 'td-start'));
  assert.equal(app.named('term_spawn')[0].args.program, 'codex');
  assert.equal('resume' in app.named('term_spawn')[0].args, false, 'a plain new terminal never sends resume');
});

test('Nueva terminal stays disabled with a reason when no program is available', async () => {
  const none = PROGRAMS.map(p => ({ ...p, available: false }));
  const app = await start({ handlers: { term_programs: () => none } });
  await app.openDock();
  const start_ = app.q(app.dock, 'td-start');
  assert.equal(start_.disabled, true);
  assert.match(app.q(app.dock, 'td-reason').textContent, /No hay ningún programa disponible/);
  assert.equal(start_.getAttribute('aria-describedby'), app.q(app.dock, 'td-reason').getAttribute('id'));
  await app.click(start_);
  assert.equal(app.named('term_spawn').length, 0);
});

const RS = (over) => ({ id: 'e', agent: 'claude', sessionId: 'sess-claude-1', project: '/work/beta', ts: T0, kind: 'prompt', text: 'p', ...over });
const RESUME_EVENTS = [
  RS({ id: 'a1', sessionId: 'claude-alive-0001', project: '/work/alpha', text: 'prompt alive' }),
  RS({ id: 'a2', sessionId: 'claude-dead-0001', project: '/work/dead', text: 'prompt dead', ts: T0 + 10 }),
  RS({ id: 'a3', sessionId: 'claude-free-0001', project: '/work/free', text: 'prompt free', ts: T0 + 20 }),
  RS({ id: 'a4', sessionId: 'codex-sess-0001', agent: 'codex', project: '/work/gamma', text: 'prompt codex', ts: T0 + 30 }),
  RS({ id: 'a5', sessionId: 'ses_opencode01', agent: 'opencode', project: '/work/delta', text: 'prompt opencode', ts: T0 + 40 }),
  RS({ id: 'a6', sessionId: 'claude-noproj-001', project: null, text: 'prompt noproject', ts: T0 + 50 }),
  RS({ id: 'a7', sessionId: 'agy:0c9e8f3a-1b2d-4e5f-8a9b-123456789abc', agent: 'agy', source: 'Antigravity CLI', project: '/work/agy', text: 'prompt agy', ts: T0 + 60 }),
  RS({ id: 'a7k', sessionId: 'agy:child-0001-2222-3333-444455556666', agent: 'agy', source: 'Antigravity CLI', parentSessionId: 'agy:0c9e8f3a-1b2d-4e5f-8a9b-123456789abc', actor: 'Codebase Researcher', actorId: 'child-0001-2222-3333-444455556666', project: '/work/agy', kind: 'message', text: 'prompt agykid', ts: T0 + 65 }),
  RS({ id: 'a8', sessionId: 'pi-session-0001', agent: 'codex', source: 'gentle-shell', project: '/work/pi', text: 'prompt pi', ts: T0 + 70 }),
  RS({ id: 'a8k', sessionId: 'pi-kid-session-001', agent: 'codex', source: 'gentle-shell', parentSessionId: 'pi-session-0001', actor: 'verify', actorId: 'task-kid', project: '/work/pi', kind: 'message', text: 'prompt pikid', ts: T0 + 75 }),
  RS({ id: 'a9', sessionId: 'short', project: '/work/short', text: 'prompt short', ts: T0 + 80 }),
  RS({ id: 'b1', sessionId: 'claude-parent-001', project: '/work/parent', text: 'prompt parent', ts: T0 + 90 }),
  RS({ id: 'b2', sessionId: 'claude-parent-001', project: '/work/parent', kind: 'message', actor: 'Explore', actorId: 'sub-a', text: 'prompt child', ts: T0 + 95 }),
];
const HOSTED = [
  { id: 'h1', program: 'claude', title: 'live', cwd: 'C:\\work\\alpha', linkedSessionId: 'claude-alive-0001', startedMs: T0, alive: true, exitCode: null },
  { id: 'h2', program: 'claude', title: 'dead', cwd: 'C:\\work\\dead', linkedSessionId: 'claude-dead-0001', startedMs: T0, alive: false, exitCode: 0 },
];
const cardOf = b => { let c = b.parentNode; while (c && !cls(c, 'scard')) c = c.parentNode; return c; };
const resumeButtons = app => walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === 'Continuar aquí');
const resumeFor = (app, text) => resumeButtons(app).find(b => cardOf(b).textContent.includes(text));

test('Continuar aquí appears only on top-level cards of a resumable agent with a folder, an id and no live terminal', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const shown = ['prompt dead', 'prompt free', 'prompt codex', 'prompt opencode', 'prompt agy', 'prompt pi', 'prompt parent'];
  for (const text of shown) assert.ok(resumeFor(app, text), `${text}: offers Continuar aquí`);
  for (const text of ['prompt alive', 'prompt noproject', 'prompt short']) {
    assert.equal(resumeFor(app, text), undefined, `${text}: no Continuar aquí`);
  }
  assert.equal(resumeButtons(app).length, shown.length, 'nothing else carries the action (Gentle Shell, Antigravity and Claude sub-agents included)');
  // The live terminal is still covered by the existing actions.
  const alive = walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === 'Terminal').map(b => cardOf(b).textContent);
  assert.ok(alive.some(c => c.includes('prompt alive')));
  // An exited terminal keeps Terminal and still allows continuing the session.
  assert.ok(walk(app.ids.view).some(n => cls(n, 'sc-act') && n.textContent === 'Terminal' && cardOf(n).textContent.includes('prompt dead')));
  assert.equal(resumeFor(app, 'prompt free').title, 'Continuar aquí');
});

test('Continuar aquí sends the program, the card folder and the session id, then opens the terminal', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, handlers: { term_spawn: () => ({ id: 't3', linkedSessionId: 'codex-sess-0001' }) } });
  await app.cards();
  await app.click(resumeFor(app, 'prompt codex'));
  assert.deepEqual(app.named('term_spawn').map(c => c.args),
    [{ program: 'codex', cwd: '/work/gamma', resume: 'codex-sess-0001', title: 'Continuar · gamma', cols: 100, rows: 30 }]);
  assert.deepEqual(app.named('term_attach').map(c => c.args), [{ id: 't3' }]);
  assert.equal(app.tv.hidden, false);
  assert.equal(app.dock.hidden, true);

  const map = [['prompt free', 'claude', '/work/free', 'claude-free-0001'], ['prompt opencode', 'opencode', '/work/delta', 'ses_opencode01'],
    ['prompt agy', 'agy', '/work/agy', 'agy:0c9e8f3a-1b2d-4e5f-8a9b-123456789abc'],
    ['prompt pi', 'gentle-shell', '/work/pi', 'pi-session-0001'], ['prompt dead', 'claude', '/work/dead', 'claude-dead-0001']];
  for (const [text, program, cwd, resume] of map) {
    const one = await start({ events: RESUME_EVENTS, sessions: HOSTED });
    await one.cards();
    await one.click(resumeFor(one, text));
    const args = one.named('term_spawn')[0].args;
    assert.deepEqual([args.program, args.cwd, args.resume], [program, cwd, resume], text);
  }
});

test('Continuar aquí shows backend errors in the dock and never opens a terminal', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED,
    handlers: { term_spawn: () => { throw { code: 'bad_cwd', message: 'La carpeta debe ser un directorio local existente' }; } } });
  await app.cards();
  await app.click(resumeFor(app, 'prompt free'));
  assert.equal(app.dock.hidden, false, 'the dock opens to show the error');
  assert.match(app.q(app.dock, 'td-error').textContent, /directorio local existente/);
  assert.equal(app.tv.hidden, true);
  assert.equal(app.named('term_attach').length, 0);
});

test('Continuar aquí refuses programs the host does not offer or cannot resume, without spawning', async () => {
  const noCodex = PROGRAMS.map(p => (p.id === 'codex' ? { ...p, available: false } : p));
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, handlers: { term_programs: () => noCodex } });
  await app.openDock(); await app.click(app.ids.terminals); // the dock loads the programs, then closes
  await app.cards();
  assert.equal(resumeFor(app, 'prompt codex'), undefined, 'known to be missing: the action is hidden');
  assert.ok(resumeFor(app, 'prompt free'));

  // A host built before resume existed reports no canResume: the action hides, and never sends `resume`.
  const old = PROGRAMS.map(({ canResume, ...p }) => p);
  const legacy = await start({ events: RESUME_EVENTS, sessions: HOSTED, handlers: { term_programs: () => old } });
  await legacy.openDock(); await legacy.click(legacy.ids.terminals);
  await legacy.cards();
  assert.equal(resumeButtons(legacy).length, 0);
  assert.equal(legacy.named('term_spawn').length, 0);
});

test('with the programs not loaded yet the action loads them on click and checks before spawning', async () => {
  const noClaude = PROGRAMS.map(p => (p.id === 'claude' ? { ...p, available: false } : p));
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, hostRunning: false, handlers: { term_programs: () => noClaude } });
  await app.cards();
  assert.equal(app.named('term_programs').length, 0, 'opening Radar never starts a host');
  const button = resumeFor(app, 'prompt free');
  assert.ok(button, 'offered optimistically while the programs are unknown');
  await app.click(button);
  assert.equal(app.named('term_programs').length, 1);
  assert.equal(app.named('term_spawn').length, 0, 'unavailable program: nothing is started');
  assert.match(app.q(app.dock, 'td-error').textContent, /Claude Code no está instalado/);
});

// ---- Hablar: type into the card's own hosted terminal without opening it --------------------

const sayButtons = (app, text) => walk(app.ids.view).filter(n => cls(n, 'sc-act') && n.textContent === 'Preguntar' && cardOf(n).textContent.includes(text));
const sayPanel = (app, text) => walk(app.ids.view).find(n => cls(n, 'sc-ask') && cardOf(n)?.textContent.includes(text));
const inside = (root, c) => { const n = walk(root).find(x => cls(x, c)); assert.ok(n, `missing .${c}`); return n; };
const allInside = (root, c) => walk(root).filter(x => cls(x, c));
const redrawAll = async app => { await settle(); app.flush(); await settle(); };
const pressKey = (node, k) => (node.handlers.keydown || []).forEach(fn => fn({ key: k, target: node, preventDefault() {} }));
async function openSay(app, text) {
  const b = sayButtons(app, text)[0]; assert.ok(b, `a Preguntar button on ${text}`);
  await app.click(b); await redrawAll(app);
  const mode = allInside(sayPanel(app, text), 'ask-mode').find(m => m.dataset.mode === 'say');
  await app.click(mode); await redrawAll(app);
  return () => sayPanel(app, text);
}
const sendSay = async (app, panel, value) => {
  const input = inside(panel(), 'say-input'); input.value = value; fire(input, 'input');
  await app.click(inside(panel(), 'say-send')); await redrawAll(app);
};
// Existing direct-terminal assertions focus on bytes; a dedicated test checks their guard.
const writes = app => app.named('term_write').map(c => {
  const { expectedOwner, ...args } = c.args;
  return expectedOwner?.runId ? c.args : args;
});

test('direct card writes carry the session guard', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  await sendSay(app, panel, 'hello');
  assert.deepEqual(app.named('term_write').map(c => c.args.expectedOwner), [
    { sessionId: 'claude-alive-0001' }, { sessionId: 'claude-alive-0001' },
  ]);
});

test('Hablar sends the Enter as a separate write after the text, so a TUI submits instead of treating it as a paste', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  const input = inside(panel(), 'say-input'); input.value = 'revisa esto'; fire(input, 'input');
  await app.click(inside(panel(), 'say-send'));
  await settle();
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('revisa esto') }], 'the text goes first, alone, with no Enter attached');
  app.flush(); await settle();
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('revisa esto') }, { id: 'h1', data: b64('\r') }], 'the Enter follows on its own');
});

test('Hablar writes the message plus a carriage return to the hosted terminal of that card, as base64', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  assert.match(inside(panel(), 'say-note').textContent, /Se escribe en la terminal de esta sesión/);
  assert.equal(inside(panel(), 'ask-consent-box').checked, false, 'no consent is needed, and none is ticked');
  assert.equal(inside(panel(), 'say-send').disabled, true, 'nothing to send yet');
  await sendSay(app, panel, 'ejecuta los tests');
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('ejecuta los tests') }, { id: 'h1', data: b64('\r') }]);
  assert.equal(inside(panel(), 'say-input').value, '', 'the input is cleared after sending');
  const entry = allInside(panel(), 'ask-entry');
  assert.equal(entry.length, 1);
  assert.equal(entry[0].dataset.kind, 'say');
  assert.match(inside(entry[0], 'ask-sum').textContent, />_ ejecuta los tests/);
  assert.match(inside(entry[0], 'ask-sum').textContent, /enviado/);
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0, 'nothing goes to the provider');
});

test('Hablar keeps UTF-8 intact, sends on Enter, and Escape closes the panel as in Preguntar', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  const input = inside(panel(), 'say-input'); input.value = 'añade ✓ tests 🙂';
  pressKey(input, 'Enter');
  await redrawAll(app);
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('añade ✓ tests 🙂') }, { id: 'h1', data: b64('\r') }]);
  pressKey(inside(panel(), 'say-input'), 'Escape');
  await redrawAll(app);
  assert.equal(sayPanel(app, 'prompt alive'), undefined);
});

// Simulate output activity after a write; silence is a timing heuristic, not proof of paste acceptance.
async function sendWithClock(sessionsAt, until, message = 'un texto muy largo', surface = 'say') {
  const clock = { t: 1000 };
  const wrote = [];
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, clock, handlers: {
    term_sessions: () => HOSTED.map(x => ({ ...x, idleMs: sessionsAt(clock.t) })),
    term_write: args => { wrote.push({ at: clock.t, data: Buffer.from(args.data, 'base64').toString() }); },
  } });
  await app.cards();
  if (surface === 'say') {
    const panel = await openSay(app, 'prompt alive');
    const input = inside(panel(), 'say-input'); input.value = message; fire(input, 'input');
    await app.click(inside(panel(), 'say-send'));
  } else {
    const input = inCompose(app, 'prompt alive', 'compose-ta'); input.value = message; fire(input, 'input');
    keyEv(input, 'Enter'); await settle();
  }
  for (; clock.t <= until; clock.t += 80) { app.flush(); await settle(); }
  return wrote;
}

test('Hablar waits for output to go quiet after a simulated burst', async () => {
  const busyUntil = 2900; // the agent is still writing for 1.9 s after the text arrived
  const wrote = await sendWithClock(t => (t < 1000 ? 5000 : Math.max(0, t - busyUntil)), 6000);
  assert.equal(wrote[0].data, 'un texto muy largo');
  assert.equal(wrote.length, 2);
  assert.equal(wrote[1].data, '\r');
  assert.ok(wrote[1].at >= busyUntil + 250, `Enter went at ${wrote[1].at}, before the terminal was quiet`);
});

for (const surface of ['say', 'compose']) {
  test(`${surface} waits a bounded minimum for long UTF-8 text even when output is silent`, async () => {
    const message = 'mensaje largo ñ\n'.repeat(1000);
    const wrote = await sendWithClock(() => 60000, 5000, message, surface);
    assert.deepEqual(wrote.map(w => w.data), [message, '\r']);
    assert.ok(wrote[1].at >= 4000 && wrote[1].at <= 4100, `CR at ${wrote[1].at}`);
  });
}

test('long messages also wait the minimum after an early output burst', async () => {
  const message = 'x'.repeat(1024);
  const wrote = await sendWithClock(t => Math.max(0, t - 1100), 5000, message);
  assert.deepEqual(wrote.map(w => w.data), [message, '\r']);
  assert.ok(wrote[1].at >= 4000 && wrote[1].at <= 4100);
});

test('messages below the byte threshold retain the existing silent timeout', async () => {
  const message = 'x'.repeat(1023);
  const wrote = await sendWithClock(() => 60000, 3000, message);
  assert.deepEqual(wrote.map(w => w.data), [message, '\r']);
  assert.equal(wrote[1].at, 2200);
});

test('Hablar does not wait forever for a terminal that never echoes', async () => {
  const wrote = await sendWithClock(() => 60000, 6000);
  assert.equal(wrote.length, 2);
  assert.ok(wrote[1].at >= 1000 + 1200 && wrote[1].at <= 1000 + 1500, `Enter went at ${wrote[1].at}`);
});

for (const surface of ['say', 'compose']) {
  for (const change of ['ended', 'unlinked', 'new run', 'replaced terminal', 'list error']) {
    test(`${surface} keeps its draft and sends no CR if ${change} occurs during the wait`, async () => {
      const run = { agent: 'claude', cwd: '/work/alpha', startedMs: 10, endedMs: null, sessionId: 'claude-alive-0001', runId: 'run-1' };
      const original = { ...HOSTED[0], program: 'shell', agents: [run] };
      let changed = false;
      const app = await start({ events: RESUME_EVENTS, sessions: [original], handlers: {
        term_write: () => { changed = true; },
        term_sessions: () => {
          if (!changed) return [original];
          if (change === 'list error') throw new Error('host unavailable');
          if (change === 'ended') return [{ ...original, linkedSessionId: null, agents: [{ ...run, endedMs: 11 }] }];
          if (change === 'unlinked') return [{ ...original, linkedSessionId: 'other' }];
          if (change === 'new run') return [{ ...original, agents: [{ ...run, endedMs: 11 }, { ...run, startedMs: 12, runId: 'run-2' }] }];
          return [{ ...original, startedMs: original.startedMs + 1 }];
        },
      } });
      await app.cards();
      let input;
      if (surface === 'say') {
        const panel = await openSay(app, 'prompt alive');
        input = inside(panel(), 'say-input'); input.value = 'texto'; fire(input, 'input');
        await app.click(inside(panel(), 'say-send'));
      } else {
        input = inCompose(app, 'prompt alive', 'compose-ta'); input.value = 'texto'; fire(input, 'input');
        keyEv(input, 'Enter'); await settle();
      }
      await redrawAll(app); await redrawAll(app);
      assert.deepEqual(writes(app), [{ id: 'h1', data: b64('texto'), expectedOwner: { sessionId: run.sessionId, runId: run.runId } }]);
      assert.equal(input.value, 'texto');
    });
  }
}

for (const surface of ['say', 'compose']) {
  for (const rejected of ['text', 'CR']) {
    test(`${surface} host rejects stale run immediately before ${rejected}`, async () => {
      const run = { agent: 'claude', cwd: '/work/alpha', startedMs: 10, endedMs: null, sessionId: 'claude-alive-0001', runId: 'run-1' };
      const original = { ...HOSTED[0], program: 'shell', agents: [run] };
      const delivered = [];
      const app = await start({ events: RESUME_EVENTS, sessions: [original], handlers: {
        term_sessions: () => [original],
        term_write: args => {
          const text = Buffer.from(args.data, 'base64').toString();
          if ((rejected === 'text' || text === '\r') && args.expectedOwner) throw new Error('stale owner');
          delivered.push(text);
        },
      } });
      await app.cards();
      let input, panel;
      if (surface === 'say') {
        panel = await openSay(app, 'prompt alive');
        input = inside(panel(), 'say-input'); input.value = 'draft'; fire(input, 'input');
        await app.click(inside(panel(), 'say-send'));
      } else {
        input = inCompose(app, 'prompt alive', 'compose-ta'); input.value = 'draft'; fire(input, 'input');
        keyEv(input, 'Enter'); await settle();
      }
      await redrawAll(app); await redrawAll(app);
      assert.deepEqual(delivered, rejected === 'text' ? [] : ['draft']);
      assert.equal(input.value, 'draft');
      if (panel) assert.equal(allInside(panel(), 'ask-entry').length, 0);
      for (const args of writes(app)) assert.deepEqual(args.expectedOwner, { sessionId: run.sessionId, runId: run.runId });
    });
  }
}

test('old hosts without run identity fail closed for console card writes', async () => {
  const run = { agent: 'claude', startedMs: 10, endedMs: null, sessionId: 'claude-alive-0001' };
  const original = { ...HOSTED[0], program: 'shell', agents: [run] };
  const app = await start({ events: RESUME_EVENTS, sessions: [original] });
  await app.cards();
  const input = inCompose(app, 'prompt alive', 'compose-ta'); input.value = 'draft'; fire(input, 'input');
  keyEv(input, 'Enter'); await redrawAll(app);
  assert.deepEqual(writes(app), []);
  assert.equal(input.value, 'draft');
});

test('console card lone Enter and Esc carry the owner guard', async () => {
  const run = { agent: 'claude', endedMs: null, sessionId: 'claude-alive-0001', runId: 'run-1' };
  const original = { ...HOSTED[0], program: 'shell', agents: [run] };
  const app = await start({ events: RESUME_EVENTS, sessions: [original] });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  await app.click(allInside(panel(), 'say-key')[0]); await redrawAll(app);
  await app.click(allInside(panel(), 'say-key')[1]); await redrawAll(app);
  assert.deepEqual(writes(app), ['\r', '\x1b'].map(data => ({ id: 'h1', data: b64(data), expectedOwner: { sessionId: run.sessionId, runId: run.runId } })));
});

test('a stale cached console link is checked before writing the message', async () => {
  const run = { agent: 'claude', cwd: '/work/alpha', startedMs: 10, endedMs: null, sessionId: 'claude-alive-0001', runId: 'run-1' };
  const original = { ...HOSTED[0], program: 'shell', agents: [run] };
  let ended = false;
  const app = await start({ events: RESUME_EVENTS, sessions: [original], handlers: {
    term_sessions: () => ended ? [{ ...original, linkedSessionId: null, agents: [{ ...run, endedMs: 11 }] }] : [original],
  } });
  await app.cards();
  const input = inCompose(app, 'prompt alive', 'compose-ta'); input.value = 'borrador'; fire(input, 'input');
  ended = true; keyEv(input, 'Enter'); await redrawAll(app); await redrawAll(app);
  assert.deepEqual(writes(app), []);
  assert.equal(input.value, 'borrador');
});

test('closing Hablar during a pending send cancels its CR and retains the draft', async () => {
  const gate = deferred();
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, handlers: { term_write: () => gate.promise } });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  const input = inside(panel(), 'say-input'); input.value = 'borrador'; fire(input, 'input');
  await app.click(inside(panel(), 'say-send'));
  pressKey(input, 'Escape'); await settle();
  gate.resolve(); await redrawAll(app); await redrawAll(app);
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('borrador') }]);
  assert.equal(input.value, 'borrador');
});

test('the Enter and Esc buttons send a lone carriage return or escape byte', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  const keys = allInside(panel(), 'say-key');
  assert.deepEqual(keys.map(k => k.textContent), ['↵ Enter', 'Esc']);
  await app.click(keys[0]); await redrawAll(app);
  await app.click(allInside(panel(), 'say-key')[1]); await redrawAll(app);
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('\r') }, { id: 'h1', data: b64('\x1b') }]);
  assert.equal(allInside(panel(), 'ask-entry').length, 0, 'key presses are not messages');
});

test('empty or blank text sends nothing', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  await sendSay(app, panel, '');
  await sendSay(app, panel, '   ');
  const input = inside(panel(), 'say-input'); input.value = '  ';
  pressKey(input, 'Enter');
  await redrawAll(app);
  assert.equal(app.named('term_write').length, 0);
});

test('without a live hosted terminal Hablar shows the hint and never writes', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  // An exited terminal, and a session Radar does not host at all.
  for (const text of ['prompt dead', 'prompt short']) {
    const panel = await openSay(app, text);
    assert.match(inside(panel(), 'say-none').textContent, /Esta sesión no tiene una terminal de Radar/);
    assert.equal(inside(panel(), 'say-input').disabled, true);
    assert.equal(inside(panel(), 'say-send').disabled, true);
    assert.ok(allInside(panel(), 'say-key').every(k => k.disabled));
    // Even if the handlers are fired by hand, nothing reaches any terminal.
    const input = inside(panel(), 'say-input'); input.value = 'hola'; pressKey(input, 'Enter');
    fire(inside(panel(), 'say-send'), 'click'); allInside(panel(), 'say-key').forEach(k => fire(k, 'click'));
    await redrawAll(app);
  }
  assert.equal(app.named('term_write').length, 0);
});

test('the hint offers Continuar aquí exactly when the card could be continued, and runs that same action', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, handlers: { term_spawn: () => ({ id: 't9', linkedSessionId: 'claude-free-0001' }) } });
  await app.cards();
  const short = await openSay(app, 'prompt short');
  assert.equal(allInside(short(), 'say-resume').length, 0, 'not resumable: only the hint');
  const free = await openSay(app, 'prompt free');
  const resume = inside(free(), 'say-resume');
  assert.equal(resume.textContent, 'Continuar aquí');
  await app.click(resume);
  assert.equal(app.named('term_spawn').length, 1);
  assert.equal(app.named('term_spawn')[0].args.program, 'claude');
  assert.equal(app.named('term_spawn')[0].args.resume, 'claude-free-0001', 'the same call as the card action');
});

test('a failed write shows an error block, keeps the typed text and logs nothing', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED, handlers: { term_write: () => Promise.reject({ message: 'pipe roto' }) } });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  await sendSay(app, panel, 'no llega');
  const oops = allInside(panel(), 'oops');
  assert.equal(oops.length, 1);
  assert.match(oops[0].textContent, /No se pudo escribir en la terminal\..*pipe roto/);
  assert.equal(inside(panel(), 'say-input').value, 'no llega');
  assert.equal(allInside(panel(), 'ask-entry').length, 0);
});

test('each card writes only to its own terminal, and a sub-agent never writes into its parent', async () => {
  const live = [...HOSTED, { id: 'h5', program: 'claude', title: 'parent', cwd: 'C:\\work\\parent', linkedSessionId: 'claude-parent-001', startedMs: T0, alive: true, exitCode: null }];
  const app = await start({ events: RESUME_EVENTS, sessions: live });
  await app.cards();
  const alive = await openSay(app, 'prompt alive');
  const parent = await openSay(app, 'prompt parent');
  await sendSay(app, parent, 'para el padre');
  await sendSay(app, alive, 'para el vivo');
  assert.deepEqual(writes(app), [{ id: 'h5', data: b64('para el padre') }, { id: 'h5', data: b64('\r') }, { id: 'h1', data: b64('para el vivo') }, { id: 'h1', data: b64('\r') }]);
  // The Claude sub-agent card lives inside the parent session: it has no terminal of its own.
  const inChild = n => { let c = n.parentNode; while (c && !cls(c, 'thread-child')) c = c.parentNode; return !!c && c.textContent.includes('prompt child'); };
  const sub = walk(app.ids.view).find(n => cls(n, 'sc-act') && n.textContent === 'Preguntar' && inChild(n));
  assert.ok(sub, 'the sub-agent card has Preguntar');
  await app.click(sub); await redrawAll(app);
  const sp = walk(app.ids.view).find(n => cls(n, 'sc-ask') && inChild(n));
  assert.ok(sp, 'sub-agent panel');
  await app.click(allInside(sp, 'ask-mode')[1]); await redrawAll(app);
  const sp2 = walk(app.ids.view).find(n => cls(n, 'sc-ask') && inChild(n));
  assert.match(inside(sp2, 'say-none').textContent, /subagente/);
  assert.equal(inside(sp2, 'say-send').disabled, true);
  assert.equal(writes(app).length, 4, 'two messages, each as its text followed by its own Enter');
});

// ---- the message bar: always at the bottom of a card, no need to open Preguntar ----------------

const composeOf = (app, t) => walk(app.ids.view).find(n => cls(n, 'sc-compose') && cardOf(n)?.textContent.includes(t));
// Returns whether the handler asked to cancel the browser's own Enter behaviour (a new line).
const keyEv = (node, key, extra = {}) => { let prevented = false; (node.handlers.keydown || []).forEach(fn => fn({ key, target: node, preventDefault() { prevented = true; }, ...extra })); return prevented; };
const inCompose = (app, t, c) => inside(composeOf(app, t), c);

test('a live hosted card has a message bar at its bottom, without opening Preguntar; Enter writes to its terminal', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  assert.ok(composeOf(app, 'prompt alive'), 'the bar exists on the card');
  assert.equal(walk(app.ids.view).filter(n => cls(n, 'sc-ask')).length, 0, 'no Preguntar panel was opened');
  const ta = inCompose(app, 'prompt alive', 'compose-ta');
  assert.equal(ta.tag, 'textarea');
  assert.equal(ta.disabled, false);
  assert.equal(inCompose(app, 'prompt alive', 'compose-go').disabled, true, 'nothing to send yet');
  ta.value = 'continúa con la tarea 2'; fire(ta, 'input');
  assert.equal(inCompose(app, 'prompt alive', 'compose-go').disabled, false);
  assert.equal(keyEv(ta, 'Enter'), true, 'Enter sends instead of adding a line');
  await redrawAll(app);
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('continúa con la tarea 2') }, { id: 'h1', data: b64('\r') }]);
  assert.equal(inCompose(app, 'prompt alive', 'compose-ta').value, '', 'cleared after sending');
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0, 'nothing goes to the provider');
});

test('Shift+Enter adds a new line and never sends; multi-line messages keep their line breaks', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const ta = inCompose(app, 'prompt alive', 'compose-ta');
  ta.value = 'primera línea'; fire(ta, 'input');
  assert.equal(keyEv(ta, 'Enter', { shiftKey: true }), false, 'Shift+Enter keeps the browser new line');
  assert.equal(keyEv(ta, 'Enter', { isComposing: true }), false, 'Enter while composing text (IME) does not send');
  await redrawAll(app);
  assert.equal(writes(app).length, 0, 'nothing was sent');
  ta.value = 'a\r\nb\nc'; fire(ta, 'input');
  keyEv(ta, 'Enter'); await redrawAll(app);
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('a\nb\nc') }, { id: 'h1', data: b64('\r') }], 'line breaks travel as LF, then Enter sends');
});

test('minimize retains a hosted composer draft without terminal operations', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const ta = inCompose(app, 'prompt alive', 'compose-ta');
  ta.value = 'borrador'; fire(ta, 'input');
  const findCard = () => cardOf(inCompose(app, 'prompt alive', 'compose-ta'));
  const before = app.calls.length;
  await app.click(app.q(findCard(), 'sc-minimize')); await redrawAll(app);
  assert.equal(app.q(findCard(), 'sc-content').hidden, true);
  await app.emit('agent-event', RS({ id: 'min-live', sessionId: 'claude-alive-0001', project: '/work/alpha', kind: 'message', text: 'actividad', ts: T0 + 500 }));
  await redrawAll(app);
  await app.click(app.q(findCard(), 'sc-minimize')); await redrawAll(app);
  assert.equal(inCompose(app, 'prompt alive', 'compose-ta'), ta);
  assert.equal(ta.value, 'borrador');
  assert.deepEqual(app.calls.slice(before).filter(c => ['term_kill', 'term_detach', 'term_write', 'term_spawn'].includes(c.name)), []);
});

test('the bar keeps a draft across redraws and is the same node', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const ta = inCompose(app, 'prompt alive', 'compose-ta');
  ta.value = 'borrador a medias'; fire(ta, 'input');
  await app.emit('agent-event', RS({ id: 'zz1', sessionId: 'claude-alive-0001', project: '/work/alpha', kind: 'message', text: 'más trabajo', ts: T0 + 500 }));
  await redrawAll(app);
  const after = inCompose(app, 'prompt alive', 'compose-ta');
  assert.equal(after, ta, 'the same node is reused');
  assert.equal(after.value, 'borrador a medias');
});

test('without a live terminal the bar is there but disabled, says why, and offers Continuar aquí when it can', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  for (const t of ['prompt dead', 'prompt free', 'prompt agy']) {
    assert.equal(inCompose(app, t, 'compose-ta').disabled, true, `${t}: disabled`);
    assert.match(inCompose(app, t, 'compose-hint').textContent, /otra terminal/, `${t}: says why`);
  }
  assert.equal(inCompose(app, 'prompt noproject', 'compose-resume').hidden, true, 'a session that cannot be resumed offers nothing');
  assert.equal(inCompose(app, 'prompt agy', 'compose-resume').hidden, false, 'an Antigravity session with folder and id can be resumed');
  assert.equal(inCompose(app, 'prompt free', 'compose-resume').hidden, false, 'a resumable one does');
  const go = inCompose(app, 'prompt free', 'compose-resume');
  assert.equal(go.textContent, 'Continuar aquí');
  await app.click(go); await redrawAll(app);
  const spawn = app.named('term_spawn')[0].args;
  assert.equal(spawn.program, 'claude'); assert.equal(spawn.resume, 'claude-free-0001'); assert.equal(spawn.cwd, '/work/free');
  assert.equal(writes(app).length, 0, 'resuming does not type anything');
});

test('sub-agent cards have no message bar: only the session itself can be written to', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  assert.ok(composeOf(app, 'prompt parent'), 'the parent has one');
  const inChild = walk(app.ids.view).filter(n => cls(n, 'sc-compose')).filter(n => { let c = n.parentNode; while (c) { if (cls(c, 'thread-child')) return true; c = c.parentNode; } return false; });
  assert.equal(inChild.length, 0);
});

test('Preguntar and Hablar inputs are multi-line too: Shift+Enter is a new line there as well', async () => {
  const app = await start({ events: RESUME_EVENTS, sessions: HOSTED });
  await app.cards();
  const panel = await openSay(app, 'prompt alive');
  const say = inside(panel(), 'say-input'), ask = inside(panel(), 'ask-input');
  assert.equal(say.tag, 'textarea'); assert.equal(ask.tag, 'textarea');
  say.value = 'hola'; fire(say, 'input');
  assert.equal(keyEv(say, 'Enter', { shiftKey: true }), false);
  assert.equal(keyEv(ask, 'Enter', { shiftKey: true }), false);
  await redrawAll(app);
  assert.equal(writes(app).length, 0, 'Shift+Enter in Hablar sends nothing');
  assert.equal(app.named('assistant_preview').length, 0, 'Shift+Enter in Preguntar asks nothing');
  assert.equal(keyEv(say, 'Enter'), true);
  await redrawAll(app);
  assert.deepEqual(writes(app), [{ id: 'h1', data: b64('hola') }, { id: 'h1', data: b64('\r') }]);
});

test('in the terminal view Shift+Enter types a line feed (a new line in Claude Code, Codex and OpenCode), Enter stays Enter', async () => {
  const app = await start();
  await app.openView('t1');
  const t = app.terms[0];
  assert.equal(typeof t.keyFn, 'function', 'a key handler is attached to the terminal');
  assert.equal(t.keyFn({ type: 'keydown', key: 'Enter', shiftKey: true }), false, 'xterm does not also send its own Enter');
  await settle();
  assert.deepEqual(app.named('term_write').map(c => c.args), [{ id: 't1', data: b64('\n') }]);
  assert.equal(t.keyFn({ type: 'keydown', key: 'Enter' }), true, 'plain Enter is left to xterm');
  assert.equal(t.keyFn({ type: 'keyup', key: 'Enter', shiftKey: true }), true, 'only the key press is handled');
  assert.equal(t.keyFn({ type: 'keydown', key: 'a', shiftKey: true }), true);
  await settle();
  assert.equal(app.named('term_write').length, 1);
});
