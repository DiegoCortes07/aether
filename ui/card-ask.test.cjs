const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Minimal DOM that drives the real app through buttons, inputs and mocked Tauri commands.
// innerHTML is a trap: the Assistant must render untrusted text with textContent only.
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
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  appendChild(n) { this.append(n); return n; }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return null; }
  focus(options) { this.focusOptions = options; }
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
const pad = n => String(n).padStart(2, '0');
const stamp = ts => { const d = new Date(ts); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`; };

const PROJECTS = [{ project: '/work/alpha', events: 12, lastTs: 1700000000000 }, { project: '/work/beta', events: 3, lastTs: 1700000005000 }];
const DOCS = { '/work/alpha': [{ name: 'README.md', bytes: 120, sensitive: false }, { name: 'package.json', bytes: 80, sensitive: false }], '/work/beta': [{ name: 'Cargo.toml', bytes: 50, sensitive: false }] };
const CTX_TS = 1700000123000;
const preview = (over = {}) => ({
  contextHash: 'h1', contextTs: CTX_TS, bytes: 345, text: 'PROJECT alpha\n[e1] tool ran\n[d1] README.md', eventCount: 12, truncated: false,
  refs: [{ ref: 'e1', kind: 'event', label: 'Event 12:00 tool ran' }, { ref: 'd1', kind: 'doc', label: 'README.md' }], ...over,
});
const answer = (over = {}) => ({
  requestId: 'r1', contextHash: 'h1', contextTs: CTX_TS, model: 'agy-model', provider: 'agy', cached: false,
  observed: [{ text: 'It ran a tool.', refs: ['e1'] }], interpretation: [{ text: 'Probably a build.', refs: ['d1', 'zz'] }],
  unavailable: ['No test results.'], droppedRefs: 0, ...over,
});

async function start({ handlers = {}, store = {}, storage } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'assistant', 'assistant-pop'].map(id => [id, new Node()]));
  ids['assistant-pop'].hidden = true;
  const listeners = new Map(); const calls = []; const timers = [];
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node('#text'); n.text = String(text); return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  const defaults = {
    assistant_status: () => ({ available: true, model: 'agy-model', agentReady: true, fallback: { enabled: false } }),
    assistant_projects: () => PROJECTS,
    assistant_documents: ({ project }) => DOCS[project] || [],
    assistant_preview: () => preview(),
    assistant_ask: () => answer(),
    assistant_cancel: () => null,
    clear_events: () => null,
    get_recent: () => [], get_usage: () => [], get_claude_usage_status: () => ({ state: 'waitingForStatusline', lastReceivedMs: null }),
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async (name, args) => { args = args === undefined ? undefined : JSON.parse(JSON.stringify(args)); calls.push({ name, args }); return (handlers[name] || defaults[name] || (() => ''))(args); } },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri }, location: { hash: '' }, console,
    localStorage: storage || { getItem: k => (k in store ? store[k] : null), setItem: (k, v) => { store[k] = v; } }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); return timers.length; }, setInterval() {},
  });
  await settle();
  const pop = ids['assistant-pop'];
  const q = cls => { const n = pop.querySelector('.' + cls); assert.ok(n, `missing .${cls}`); return n; };
  const app = {
    ids, calls, pop, q, listeners, store,
    named: name => calls.filter(c => c.name === name),
    async open() { fire(ids.assistant, 'click'); await settle(); },
    async pick(project) { const s = q('as-project'); s.value = project; fire(s, 'change'); await settle(); },
    async tick(cls, on = true) { const b = q(cls); b.checked = on; fire(b, 'change'); await settle(); },
    async docBox(name, on = true) { const b = pop.querySelectorAll('.as-doc').find(x => x.dataset.name === name); assert.ok(b, `doc box ${name}`); b.checked = on; fire(b, 'change'); await settle(); },
    async type(cls, value, evt = 'input') { const b = q(cls); b.value = value; fire(b, evt); await settle(); },
    async click(cls) { fire(q(cls), 'click'); await settle(); },
    async ready(project = '/work/alpha') { await app.open(); await app.pick(project); await app.tick('as-share'); },
    async clear() { fire(ids.clear, 'click'); await settle(); },
    text: cls => q(cls).textContent,
    answerText: () => (pop.querySelector('.as-answer')?.textContent || ''),
    flush() { while (timers.length) timers.shift()(); },
  };
  return app;
}


const T0 = 1700000000000;
const EVENTS = [
  { id: 'p1', agent: 'claude', sessionId: 'sess-1', project: '/work/alpha', ts: T0, kind: 'prompt', text: 'Fix the parser' },
  { id: 'm1', agent: 'claude', sessionId: 'sess-1', project: '/work/alpha', ts: T0 + 1000, kind: 'message', text: 'Looking at it' },
  { id: 'a1', agent: 'claude', sessionId: 'sess-1', project: '/work/alpha', ts: T0 + 2000, kind: 'subagent.start', callId: 'x1', actor: 'Explore', detail: 'map files' },
  { id: 'a2', agent: 'claude', sessionId: 'sess-1', project: '/work/alpha', ts: T0 + 3000, kind: 'message', actor: 'Explore', actorId: 'x1', text: 'Found 3 files' },
  { id: 'q1', agent: 'claude', sessionId: 'sess-2', project: '/work/beta', ts: T0 + 4000, kind: 'prompt', text: 'Other session' },
];
async function cards(extra = {}) {
  const app = await start({ ...extra, handlers: { get_recent: () => EVENTS } });
  for (let i = 0; i < 3; i++) { await settle(); app.flush(); }
  return app;
}
const askButtons = (app) => walk(app.ids.view).filter(n => (n.className || '').split(' ').includes('sc-act') && /Preguntar/.test(n.textContent));
// The nearest card around a button: a top-level card (.scard) or a sub-agent card (.thread-child).
const holder = (b) => { let n = b.parentNode; while (n && !/(^| )(scard|thread-child)( |$)/.test(n.className || '')) n = n.parentNode; return n; };
const cardOf = (app, text) => askButtons(app).find(b => /(^| )scard( |$)/.test(holder(b)?.className || '') && holder(b).textContent.includes(text));
const hasClass = (n, c) => (n.className || '').split(' ').includes(c);
const panelOf = (app, text) => walk(app.ids.view).find(n => hasClass(n, 'sc-ask') && holder(n)?.textContent.includes(text));
const subPanel = (app) => walk(app.ids.view).find(n => hasClass(n, 'sc-ask') && /(^| )thread-child( |$)/.test(holder(n)?.className || ''));
const inPanel = (panel, cls) => { const n = walk(panel).find(x => hasClass(x, cls)); assert.ok(n, 'missing .' + cls); return n; };
const allIn = (panel, cls) => walk(panel).filter(x => hasClass(x, cls));
const key = (node, k) => (node.handlers.keydown || []).forEach(fn => fn({ key: k, target: node, preventDefault() {} }));
const redraw = async (app) => { await settle(); app.flush(); await settle(); };
async function open(app, button) { fire(button, 'click'); await redraw(app); }
async function consent(app, find) {
  const box = inPanel(find(), 'ask-consent-box'); box.checked = true; fire(box, 'change'); await redraw(app);
  return find();
}
async function withHandlers(handlers, extra = {}) {
  const app = await start({ ...extra, handlers: { get_recent: () => EVENTS, ...handlers } });
  for (let i = 0; i < 3; i++) { await settle(); app.flush(); }
  return app;
}

for (const view of ['thread', 'columns']) test(`minimize hides Ask and retains its draft in ${view}`, async () => {
  const app = await cards({ store: { view } });
  await open(app, cardOf(app, 'Fix the parser'));
  const panel = panelOf(app, 'Fix the parser');
  const input = inPanel(panel, 'ask-input');
  input.value = 'pregunta pendiente'; fire(input, 'input');
  const card = () => holder(cardOf(app, 'Fix the parser'));
  const minimize = () => card().querySelector('.sc-minimize');
  fire(minimize(), 'click'); await redraw(app);
  assert.equal(card().querySelector('.sc-content').hidden, true);
  assert.ok(card().querySelector('.sc-head'));
  assert.ok(card().querySelector('.sc-content').querySelector('.sc-ask'), 'Ask is inside hidden content');
  fire(minimize(), 'click'); await redraw(app);
  assert.equal(card().querySelector('.sc-content').hidden, false);
  assert.equal(inPanel(panelOf(app, 'Fix the parser'), 'ask-input').value, 'pregunta pendiente');
});

const panelNow = (app) => panelOf(app, 'Fix the parser');
const entriesOf = (panel) => allIn(panel, 'ask-entry');
const stored = (app) => JSON.parse(app.store.askHistory || '{}');
async function ask(app, label) {
  const panel = panelNow(app);
  const preset = allIn(panel, 'ask-preset').find(p => p.textContent === label);
  assert.ok(preset, 'preset ' + label);
  fire(preset, 'click'); await redraw(app);
}
async function typeAsk(app, text) {
  const input = inPanel(panelNow(app), 'ask-input'); input.value = text;
  key(input, 'Enter'); await redraw(app);
}
async function readyPanel(app) {
  await open(app, cardOf(app, 'Fix the parser'));
  return consent(app, () => panelNow(app));
}

test('every session card offers Preguntar, which opens an inline panel in that card and never the popover', async () => {
  const app = await cards();
  assert.ok(askButtons(app).length >= 2, 'a Preguntar button per card');
  assert.equal(panelOf(app, 'Fix the parser'), undefined, 'closed until asked for');
  await open(app, cardOf(app, 'Fix the parser'));
  const panel = panelOf(app, 'Fix the parser');
  assert.ok(panel, 'the panel lives inside the card');
  assert.equal(app.pop.hidden, true, 'the popover stays closed');
  assert.match(inPanel(panel, 'ask-chip').textContent, /ask → claude → sesión completa/);
  assert.equal(panelOf(app, 'Other session'), undefined, 'other cards are untouched');
});

test('Ask history updates and input focus preserve the reading position', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  const panel = panelNow(app);
  const input = inPanel(panel, 'ask-input');
  assert.equal(input.focusOptions?.preventScroll, true);
  await consent(app, () => panelNow(app));
  const log = inPanel(panel, 'ask-log');
  log.scrollHeight = 900; log.clientHeight = 300; log.scrollTop = 200;
  await ask(app, 'Contexto general');
  assert.equal(log.scrollTop, 200);
  log.scrollTop = 600;
  await ask(app, 'Contexto general');
  assert.equal(log.scrollTop, 600);
});

test('the panel reads like a REPL: a header with the entry count and two text-labelled modes', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  const panel = panelNow(app);
  assert.equal(inPanel(panel, 'ask-title').textContent, 'Preguntar', 'no count while the history is empty');
  const modes = allIn(panel, 'ask-mode');
  assert.deepEqual(modes.map(m => m.dataset.mode), ['ask', 'say']);
  assert.match(modes[0].textContent, /\?>.*Preguntar/);
  assert.match(modes[1].textContent, />_.*Hablar/);
  assert.deepEqual(modes.map(m => m.getAttribute('aria-pressed')), ['true', 'false']);
  fire(modes[1], 'click'); await redraw(app);
  assert.deepEqual(allIn(panelNow(app), 'ask-mode').map(m => m.getAttribute('aria-pressed')), ['false', 'true']);
  assert.equal(inPanel(panelNow(app), 'ask-pane-ask').hidden, true);
  assert.equal(inPanel(panelNow(app), 'ask-pane-say').hidden, false);
  fire(allIn(panelNow(app), 'ask-mode')[0], 'click'); await redraw(app);
  assert.equal(inPanel(panelNow(app), 'ask-pane-ask').hidden, false);
});

test('nothing is previewed or asked until the single consent box is ticked; ticking it enables presets and send', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  const panel = panelOf(app, 'Fix the parser');
  const presets = allIn(panel, 'ask-preset');
  assert.deepEqual(presets.map(p => p.textContent), ['Contexto general', '¿Qué está haciendo ahora?', '¿Qué decisiones tomó y por qué?', '¿Va bien? ¿Hay riesgos?', '¿Qué archivos cambió?']);
  assert.equal(inPanel(panel, 'ask-consent-box').checked, false);
  assert.ok(presets.every(p => p.disabled), 'presets are disabled before consent');
  assert.equal(inPanel(panel, 'ask-send').disabled, true);
  fire(presets[2], 'click'); await settle();
  const input = inPanel(panel, 'ask-input'); input.value = 'hola';
  key(input, 'Enter'); await settle();
  fire(inPanel(panel, 'ask-send'), 'click'); await settle();
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0, 'nothing is sent without consent');
  assert.equal(entriesOf(panelNow(app)).length, 0, 'a refused question leaves no history');
  const after = await consent(app, () => panelOf(app, 'Fix the parser'));
  assert.ok(allIn(after, 'ask-preset').every(p => !p.disabled), 'presets enable after consent');
  assert.equal(inPanel(after, 'ask-send').disabled, false);
});

test('a preset runs at once with the card scope and logs the answer as tagged lines in an entry', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await ask(app, '¿Qué decisiones tomó y por qué?');
  const req = app.named('assistant_ask')[0].args.req;
  assert.deepEqual({ ...req, expectedHash: undefined }, { project: '', docs: [], description: '', includeText: true, share: true, kind: 'question',
    question: '¿Qué decisiones tomó y por qué?', session: 'sess-1', expectedHash: undefined });
  assert.equal(app.named('assistant_preview')[0].args.req.session, 'sess-1');
  assert.equal(req.expectedHash, 'h1', 'the ask carries the previewed hash');
  const done = panelNow(app);
  const list = entriesOf(done);
  assert.equal(list.length, 1);
  assert.equal(list[0].dataset.kind, 'ask');
  assert.equal(list[0].open, true, 'the newest entry is open');
  assert.match(inPanel(list[0], 'ask-sum').textContent, /\?>/);
  assert.match(inPanel(list[0], 'ask-sum').textContent, /¿Qué decisiones tomó y por qué\?/);
  assert.match(inPanel(list[0], 'ask-sum').textContent, /agy-model/);
  assert.deepEqual(allIn(list[0], 'ask-tag').map(n => n.textContent), ['● observado', '◐ interpretación', '○ no se sabe']);
  assert.match(list[0].textContent, /It ran a tool\./);
  assert.match(list[0].textContent, /Probably a build\./);
  assert.match(list[0].textContent, /No test results\./);
  assert.equal(inPanel(done, 'ask-title').textContent, 'Preguntar · 1');
});

test('references are bracketed chips whose title is the label; unknown ones are marked', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await ask(app, 'Contexto general');
  const chips = allIn(panelNow(app), 'as-chip');
  assert.deepEqual(chips.map(c => c.textContent), ['[e1]', '[d1]', '[?]']);
  assert.equal(chips[0].title, 'Event 12:00 tool ran');
  assert.equal(chips[1].title, 'README.md');
  assert.ok(hasClass(chips[2], 'unknown'));
  assert.match(chips[2].title, /desconocida/);
});

test('a sub-agent card asks about that actor and offers the sub-agent question', async () => {
  const app = await cards();
  const sub = askButtons(app).find(b => /thread-child/.test(holder(b)?.className || '') && holder(b).textContent.includes('Found 3 files'));
  assert.ok(sub, 'the sub-agent card has its own Preguntar');
  await open(app, sub);
  assert.ok(subPanel(app), 'the panel is inside the sub-agent card');
  assert.match(inPanel(subPanel(app), 'ask-chip').textContent, /ask → claude → Explore/);
  const panel = await consent(app, () => subPanel(app));
  const preset = allIn(panel, 'ask-preset').find(p => p.textContent === '¿Qué hace este subagente?');
  assert.ok(preset, 'sub-agent-only preset');
  fire(preset, 'click'); await redraw(app);
  const req = app.named('assistant_ask')[0].args.req;
  assert.equal(req.session, 'sess-1');
  assert.equal(req.actorId, 'x1');
});

test('a free question uses the card scope and Escape closes the panel', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await typeAsk(app, 'Why did it touch the lexer?');
  assert.equal(app.named('assistant_ask')[0].args.req.question, 'Why did it touch the lexer?');
  assert.equal(app.named('assistant_ask')[0].args.req.session, 'sess-1');
  assert.match(panelNow(app).textContent, /It ran a tool\./);
  key(inPanel(panelNow(app), 'ask-input'), 'Escape'); await redraw(app);
  assert.equal(panelNow(app), undefined, 'Escape closes the panel');
});

test('closing while a request runs cancels it and its late answer is discarded', async () => {
  const gate = deferred();
  const app = await withHandlers({ assistant_ask: () => gate.promise });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  fire(allIn(panelNow(app), 'ask-preset')[0], 'click'); await redraw(app);
  assert.ok(allIn(panelNow(app), 'ask-cancel').some(n => !n.hidden), 'Cancelar shows while running');
  assert.ok(allIn(panelNow(app), 'ask-working').length === 1, 'a log-style working line shows while it runs');
  assert.match(inPanel(panelNow(app), 'ask-working').textContent, /▍/, 'with a block cursor');
  fire(cardOf(app, 'Fix the parser'), 'click'); await redraw(app); // toggles the panel closed
  assert.equal(panelNow(app), undefined);
  assert.ok(app.named('assistant_cancel').length >= 1, 'closing cancels the running request');
  gate.resolve(answer()); await redraw(app);
  await open(app, cardOf(app, 'Fix the parser'));
  assert.doesNotMatch(panelNow(app).textContent, /It ran a tool\./, 'a late answer is not shown');
  assert.doesNotMatch(app.store.askHistory || '', /It ran a tool\./, 'nor stored');
});

test('Cancelar logs a cancelled entry and the late answer never replaces it', async () => {
  const gate = deferred();
  const app = await withHandlers({ assistant_ask: () => gate.promise });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  fire(allIn(panelNow(app), 'ask-preset')[1], 'click'); await redraw(app);
  fire(inPanel(panelNow(app), 'ask-cancel'), 'click'); await redraw(app);
  const list = entriesOf(panelNow(app));
  assert.equal(list.length, 1);
  assert.match(list[0].textContent, /Cancelado\./);
  assert.ok(allIn(list[0], 'oops').length === 1);
  gate.resolve(answer()); await redraw(app);
  assert.equal(entriesOf(panelNow(app)).length, 1);
  assert.doesNotMatch(panelNow(app).textContent, /It ran a tool\./);
});

test('a provider error is an entry with a Spanish finding block, and is remembered', async () => {
  const app = await withHandlers({ assistant_ask: () => Promise.reject({ code: 'timeout', message: '' }) });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await ask(app, 'Contexto general');
  const failed = allIn(panelNow(app), 'oops');
  assert.equal(failed.length, 1);
  assert.match(failed[0].textContent, /El proveedor tardó demasiado y se detuvo\./);
  assert.equal(entriesOf(panelNow(app)).length, 1);
  assert.equal(Object.values(stored(app))[0][0].error.code, 'timeout');
});

test('untrusted answer text is rendered literally, never as markup', async () => {
  const app = await withHandlers({ assistant_ask: () => answer({ observed: [{ text: '<img src=x onerror=alert(1)>', refs: ['e1'] }] }) });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await ask(app, 'Contexto general');
  assert.match(panelNow(app).textContent, /<img src=x onerror=alert\(1\)>/);
});

// ---- the history that is kept ----------------------------------------------------------------

test('every question becomes an entry: newest at the bottom and open, older ones collapsed but toggleable', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await typeAsk(app, 'primera');
  await typeAsk(app, 'segunda');
  const list = entriesOf(panelNow(app));
  assert.equal(list.length, 2);
  assert.match(list[0].textContent, /primera/);
  assert.match(list[1].textContent, /segunda/);
  assert.deepEqual(list.map(e => e.open), [false, true]);
  assert.equal(inPanel(panelNow(app), 'ask-title').textContent, 'Preguntar · 2');
  // The user opens the older one: it stays open across redraws.
  const first = list[0]; first.open = true; fire(first, 'toggle'); await redraw(app);
  assert.deepEqual(entriesOf(panelNow(app)).map(e => e.open), [true, true]);
});

test('the history survives closing and reopening the panel, hiding it, and a redraw', async () => {
  const app = await cards();
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await typeAsk(app, 'recuérdame');
  fire(cardOf(app, 'Fix the parser'), 'click'); await redraw(app);
  assert.equal(panelNow(app), undefined, 'closed');
  await open(app, cardOf(app, 'Fix the parser'));
  assert.equal(entriesOf(panelNow(app)).length, 1, 'kept after reopening');
  assert.match(panelNow(app).textContent, /recuérdame/);
  assert.doesNotMatch(app.store.askHistory, /consent|share/i, 'consent is never written to storage');
  // Ocultar collapses the body but keeps the header and the history.
  const toggle = inPanel(panelNow(app), 'ask-toggle');
  assert.equal(toggle.textContent, 'Ocultar');
  fire(toggle, 'click'); await redraw(app);
  assert.equal(inPanel(panelNow(app), 'ask-body').hidden, true);
  assert.equal(inPanel(panelNow(app), 'ask-toggle').textContent, 'Mostrar');
  assert.equal(inPanel(panelNow(app), 'ask-title').textContent, 'Preguntar · 1', 'the header stays visible');
  fire(inPanel(panelNow(app), 'ask-toggle'), 'click'); await redraw(app);
  assert.equal(inPanel(panelNow(app), 'ask-body').hidden, false);
  assert.equal(entriesOf(panelNow(app)).length, 1);
});

test('the history survives an app restart through one localStorage key', async () => {
  const store = {};
  const first = await cards({ store });
  await open(first, cardOf(first, 'Fix the parser'));
  await consent(first, () => panelNow(first));
  await typeAsk(first, 'antes del reinicio');
  const saved = stored(first);
  assert.equal(Object.keys(saved).length, 1);
  const [id] = Object.keys(saved);
  const e = saved[id][0];
  assert.deepEqual(Object.keys(e).sort(), ['answer', 'id', 'kind', 'text', 'time']);
  assert.equal(e.kind, 'ask'); assert.equal(e.text, 'antes del reinicio'); assert.equal(typeof e.time, 'number');
  assert.deepEqual(e.answer.observed, [{ text: 'It ran a tool.', refs: ['e1'] }]);
  assert.equal(e.answer.model, 'agy-model'); assert.equal(e.answer.provider, 'agy');
  assert.equal(e.answer.labels.e1, 'Event 12:00 tool ran');
  const second = await cards({ store });
  await open(second, cardOf(second, 'Fix the parser'));
  const list = entriesOf(panelNow(second));
  assert.equal(list.length, 1);
  assert.match(list[0].textContent, /antes del reinicio/);
  assert.match(list[0].textContent, /It ran a tool\./);
  assert.equal(second.named('assistant_ask').length + second.named('assistant_preview').length, 0, 'restoring sends nothing');
  assert.equal(entriesOf(panelNow(second))[0].open, true);
});

test('only 30 entries per card and 60 cards are kept; the oldest go first', async () => {
  const store = {};
  const first = await cards({ store });
  await open(first, cardOf(first, 'Fix the parser'));
  await consent(first, () => panelNow(first));
  await typeAsk(first, 'semilla');
  const [id] = Object.keys(stored(first));
  const seed = {};
  for (let i = 0; i < 59; i++) seed[`other-${i}`] = [{ id: `o${i}`, kind: 'ask', text: `otra ${i}`, time: 1000 + i, error: { code: 'timeout' } }];
  seed[id] = Array.from({ length: 30 }, (_, i) => ({ id: `e${i}`, kind: 'say', text: `mensaje ${i}`, time: 2000 + i, status: 'sent' }));
  const second = await cards({ store: { askHistory: JSON.stringify(seed) } });
  await open(second, cardOf(second, 'Fix the parser'));
  assert.equal(entriesOf(panelNow(second)).length, 30);
  await consent(second, () => panelNow(second));
  await typeAsk(second, 'la número 31');
  const list = entriesOf(panelNow(second));
  assert.equal(list.length, 30, 'capped');
  assert.doesNotMatch(list[0].textContent, /mensaje 0\b/, 'the oldest was dropped');
  assert.match(list[0].textContent, /mensaje 1\b/);
  assert.match(list[29].textContent, /la número 31/);
  // A 61st card pushes the least recently used card out.
  const third = await cards({ store: second.store });
  await open(third, cardOf(third, 'Other session'));
  await consent(third, () => panelOf(third, 'Other session'));
  const preset = allIn(panelOf(third, 'Other session'), 'ask-preset')[0];
  fire(preset, 'click'); await redraw(third);
  const keys = Object.keys(stored(third));
  assert.equal(keys.length, 60);
  assert.ok(!keys.includes('other-0'), 'the oldest card was dropped');
  assert.ok(keys.includes(id));
});

test('Borrar historial asks first and clears only that card', async () => {
  const store = {};
  const app = await cards({ store });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await typeAsk(app, 'una');
  await open(app, cardOf(app, 'Other session'));
  await consent(app, () => panelOf(app, 'Other session'));
  fire(allIn(panelOf(app, 'Other session'), 'ask-preset')[0], 'click'); await redraw(app);
  assert.equal(Object.keys(stored(app)).length, 2);
  fire(inPanel(panelNow(app), 'ask-wipe'), 'click'); await redraw(app);
  assert.match(inPanel(panelNow(app), 'ask-wipe-text').textContent, /¿Borrar el historial de esta tarjeta\?/);
  assert.equal(entriesOf(panelNow(app)).length, 1, 'nothing is erased by the first click');
  fire(inPanel(panelNow(app), 'ask-wipe-no'), 'click'); await redraw(app);
  assert.equal(entriesOf(panelNow(app)).length, 1, 'Conservar keeps it');
  assert.equal(allIn(panelNow(app), 'ask-wipe-yes').length, 0);
  fire(inPanel(panelNow(app), 'ask-wipe'), 'click'); await redraw(app);
  fire(inPanel(panelNow(app), 'ask-wipe-yes'), 'click'); await redraw(app);
  assert.equal(entriesOf(panelNow(app)).length, 0);
  assert.equal(inPanel(panelNow(app), 'ask-title').textContent, 'Preguntar');
  assert.equal(entriesOf(panelOf(app, 'Other session')).length, 1, 'the other card keeps its history');
  assert.equal(Object.keys(stored(app)).length, 1);
});

test('Limpiar never erases the history', async () => {
  const store = {};
  const app = await cards({ store });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await typeAsk(app, 'sobrevive a Limpiar');
  const before = app.store.askHistory;
  await app.clear(); await redraw(app);
  assert.equal(app.store.askHistory, before, 'Limpiar writes nothing to the history');
  assert.equal(Object.values(stored(app))[0].length, 1);
  // The same session comes back (Limpiar only empties the live view): its history is still there.
  const again = await cards({ store });
  await open(again, cardOf(again, 'Fix the parser'));
  assert.match(panelNow(again).textContent, /sobrevive a Limpiar/);
});

test('broken or unavailable storage never breaks the panel', async () => {
  const boom = { getItem: k => { if (k === 'askHistory') throw new Error('denied'); return null; }, setItem: k => { if (k === 'askHistory') throw new Error('full'); } };
  const app = await cards({ storage: boom });
  await open(app, cardOf(app, 'Fix the parser'));
  await consent(app, () => panelNow(app));
  await typeAsk(app, 'sin disco');
  assert.equal(entriesOf(panelNow(app)).length, 1, 'the entry still shows for this run');
  const junk = await cards({ store: { askHistory: '{not json' } });
  await open(junk, cardOf(junk, 'Fix the parser'));
  assert.equal(entriesOf(panelNow(junk)).length, 0);
  const odd = await cards({ store: { askHistory: JSON.stringify({ a: 'x', b: [null, 3, { kind: 'zzz' }, { id: 'ok', kind: 'say', text: '<b>hola</b>', time: 5 }] }) } });
  await open(odd, cardOf(odd, 'Fix the parser'));
  assert.equal(entriesOf(panelNow(odd)).length, 0, 'unknown shapes are ignored');
});

test('a stored entry with markup is shown as text', async () => {
  const hostile = JSON.stringify({});
  const probe = await cards({ store: { askHistory: hostile } });
  await open(probe, cardOf(probe, 'Fix the parser'));
  await consent(probe, () => panelNow(probe));
  await typeAsk(probe, 'x');
  const id = Object.keys(stored(probe))[0];
  const seed = { [id]: [{ id: 'h1', kind: 'ask', text: '<script>alert(1)</script>', time: 5,
    answer: { observed: [{ text: '<b onclick=x>hi</b>', refs: ['e1'] }], interpretation: [], unavailable: [], model: '<i>m</i>', provider: 'agy', droppedRefs: 0, labels: { e1: '<u>lbl</u>' } } }] };
  const app = await cards({ store: { askHistory: JSON.stringify(seed) } });
  await open(app, cardOf(app, 'Fix the parser'));
  const entry = entriesOf(panelNow(app))[0];
  assert.match(entry.textContent, /<script>alert\(1\)<\/script>/);
  assert.match(entry.textContent, /<b onclick=x>hi<\/b>/);
  assert.equal(allIn(entry, 'as-chip')[0].title, '<u>lbl</u>');
});

test('style.css styles the REPL panel: log lines, tags with glyphs, chips, the cursor and the entries', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  for (const sel of ['.ask-chip', '.ask-prompt', '.ask-preset', '.ask-tag.obs', '.ask-tag.int', '.ask-tag.unk', '.ask-consent',
    '.ask-entry', '.ask-sum', '.ask-mode', '.ask-cursor', '.say-key', '.ask-wipe']) assert.ok(css.includes(sel), sel);
  assert.match(css, /@keyframes ask-blink/);
});
