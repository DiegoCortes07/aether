const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Same minimal fake DOM as thread-tree.test.cjs: only `.class` selectors, className and the
// public Tauri event interface. Navigation (scrollIntoView, scrollTo, focus) is never expected.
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
  focus() { throw new Error('unexpected focus'); }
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
  const Clock = class extends Date {
    constructor(...args) { super(...(args.length ? args : [now])); }
    static now() { return now; }
  };
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: () => [], addEventListener() {},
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
  return { view: ids.view, window, store, flush, emit(ev) { listeners.get('agent-event')({ payload: ev }); flush(); } };
}
let seq = 0;
const T = Date.now();
const ev = (extra = {}) => ({ id: `sc${++seq}`, ts: T, agent: 'claude', sessionId: 'root', kind: 'message', text: 'root reply', model: 'claude-opus', ...extra });
const cards = app => app.view.querySelectorAll('.scard');
const zone = (card, cls) => card.querySelectorAll(`.${cls}`)[0];
const has = (n, c) => (n.className || '').split(' ').includes(c);

test('one card per session: two sessions give two cards, turns of one session stay in one card', async () => {
  const app = await start([
    ev({ sessionId: 's1', kind: 'prompt', text: 'first prompt', ts: T - 5000 }),
    ev({ sessionId: 's1', text: 'first reply', ts: T - 4900 }),
    ev({ sessionId: 's1', kind: 'turn.end', text: undefined, ts: T - 4800 }),
    ev({ sessionId: 's1', kind: 'prompt', text: 'second prompt', ts: T - 3000 }),
    ev({ sessionId: 's1', text: 'second reply', ts: T - 2900 }),
    ev({ sessionId: 's2', text: 'other session reply', ts: T - 1000 }),
  ]);
  assert.equal(cards(app).length, 2);
  const s1 = cards(app).find(c => c.textContent.includes('second reply'));
  assert.ok(s1.textContent.includes('first reply'), 'earlier turns of the same session stay in its card');
  assert.ok(!s1.textContent.includes('other session reply'));
});

test('a card shows Sent, Response and Sub-agents zones; earlier turns are collapsed and expandable', async () => {
  const app = await start([
    ev({ kind: 'prompt', text: 'first prompt', ts: T - 9000 }),
    ev({ text: 'first reply', ts: T - 8900 }),
    ev({ kind: 'turn.end', text: undefined, ts: T - 8800 }),
    ev({ kind: 'prompt', text: 'second prompt', ts: T - 7000 }),
    ev({ text: 'second reply', ts: T - 6900 }),
    ev({ kind: 'turn.end', text: undefined, ts: T - 6800 }),
    ev({ kind: 'prompt', text: 'latest prompt', ts: T - 3000 }),
    ev({ text: 'draft answer', ts: T - 2900 }),
    ev({ text: 'latest answer', ts: T - 2800 }),
  ]);
  const card = cards(app)[0];
  const sent = zone(card, 'sc-sent'); const resp = zone(card, 'sc-resp'); const subs = zone(card, 'sc-subs');
  assert.ok(sent && resp && subs, 'three zones');
  assert.match(zone(sent, 'sc-label').textContent, /Enviado/);
  assert.match(zone(resp, 'sc-label').textContent, /Respuesta/);
  assert.match(zone(subs, 'sc-label').textContent, /Subagentes/);
  assert.equal(zone(sent, 'tprompt').querySelector('.pt').textContent, 'latest prompt', 'latest prompt is the visible one');
  const history = zone(sent, 'sc-history');
  assert.equal(history.tag, 'details'); assert.equal(history.open, false, 'earlier turns start collapsed');
  assert.equal(history.children[0].textContent, '2 turnos anteriores');
  assert.match(history.textContent, /first prompt[\s\S]*first reply[\s\S]*second prompt[\s\S]*second reply/);
  assert.doesNotMatch(resp.textContent, /first reply|second reply/);
  const msgs = resp.querySelectorAll('.tmsg').map(n => n.textContent);
  assert.equal(msgs[msgs.length - 1], 'latest answer', 'latest assistant message is in the Response zone');
  const more = zone(resp, 'sc-more');
  assert.ok(more && more.open === false && more.textContent.includes('draft answer'), 'earlier messages of the turn fold away');
  assert.match(subs.textContent, /No se observaron subagentes/);
  history.open = true; history.handlers.toggle();
  app.emit(ev({ text: 'new chunk', ts: T - 100 }));
  assert.equal(zone(cards(app)[0], 'sc-history').open, true, 'expansion survives redraw');
});

test('Claude actors become nested compact sub-agent cards inside their session card', async () => {
  const app = await start([
    ev({ text: 'orchestrator' }),
    ev({ actor: 'Explore', actorId: 'a', text: 'child a found the bug', model: 'claude-sonnet' }),
    ev({ actor: 'Explore', actorId: 'b', text: 'child b says hi', model: 'claude-haiku' }),
  ]);
  assert.equal(cards(app).length, 1, 'actors share their session card');
  const subs = zone(cards(app)[0], 'sc-subs');
  const kids = subs.querySelectorAll('.thread-child');
  assert.deepEqual(kids.map(k => k.dataset.identity), ['a', 'b']);
  const summary = kids[0].children[0];
  assert.equal(summary.querySelector('.thread-child-role').textContent, 'Explore');
  assert.equal(summary.querySelector('.mdl').textContent, 'sonnet');
  assert.equal(summary.querySelector('.thread-child-last').textContent, 'child a found the bug');
  assert.equal(kids[0].open, false, 'compact until expanded');
  assert.ok(zone(kids[0], 'sc-resp'), 'expanding shows its own full card');
  assert.ok(zone(kids[0], 'sc-sent') && zone(kids[0], 'sc-subs'));
  assert.doesNotMatch(zone(cards(app)[0], 'sc-resp').textContent, /child a/);
});

test('Gentle Shell children nest by exact parentSessionId; an unobserved parent keeps its note', async () => {
  const gentle = { source: 'gentle-shell' };
  const app = await start([
    ev({ ...gentle, text: 'root work' }),
    ev({ ...gentle, sessionId: 'kid', parentSessionId: 'root', actor: 'verify', actorId: 'task-kid', text: 'verified' }),
    ev({ ...gentle, sessionId: 'lost', parentSessionId: 'missing', actor: 'work', actorId: 'task-lost', text: 'orphan text' }),
  ]);
  const root = cards(app).find(c => c.textContent.includes('root work'));
  const kid = zone(root, 'sc-subs').querySelector('.thread-child');
  assert.equal(kid.dataset.identity, 'task-kid');
  assert.match(kid.textContent, /verified/);
  const orphan = cards(app).find(c => c.textContent.includes('orphan text'));
  assert.notEqual(orphan, root);
  assert.match(orphan.textContent, /Padre no observado/);
  assert.match(zone(root, 'sc-head').textContent, /Gentle Shell/);
});

test('Files lists each written path once, keeps reads apart and never shows commands; none says so', async () => {
  const app = await start([
    ev({ sessionId: 'w', kind: 'tool.start', callId: 'e1', tool: 'Edit', detail: 'src/a.rs', ts: T - 900 }),
    ev({ sessionId: 'w', kind: 'tool.end', callId: 'e1', tool: 'Edit', status: 'ok', ts: T - 800 }),
    ev({ sessionId: 'w', kind: 'tool.end', callId: 'e2', tool: 'Edit', detail: 'src/a.rs', status: 'ok', ts: T - 700 }),
    ev({ sessionId: 'w', kind: 'tool.end', callId: 'w1', tool: 'Write', detail: 'C:\\repo\\b.md', status: 'ok', ts: T - 600 }),
    ev({ sessionId: 'w', kind: 'tool.end', callId: 'r1', tool: 'Read', detail: 'src/c.rs', status: 'ok', ts: T - 500 }),
    ev({ sessionId: 'w', kind: 'tool.end', callId: 'b1', tool: 'Bash', detail: 'cargo test', status: 'ok', ts: T - 400 }),
    ev({ sessionId: 'w', kind: 'tool.end', callId: 'g1', tool: 'Grep', detail: 'fn main', status: 'ok', ts: T - 300 }),
    ev({ sessionId: 'quiet', text: 'only talk', ts: T - 200 }),
  ]);
  const writer = cards(app).find(c => !c.textContent.includes('only talk'));
  const files = zone(writer, 'sc-files');
  assert.match(zone(files, 'sc-label').textContent, /Archivos/);
  const written = files.querySelectorAll('.sc-file').filter(n => n.dataset.k === 'write').map(n => n.textContent);
  assert.deepEqual(written, ['src/a.rs', 'C:\\repo\\b.md']);
  assert.deepEqual(files.querySelectorAll('.sc-file').filter(n => n.dataset.k === 'read').map(n => n.textContent), ['src/c.rs']);
  assert.doesNotMatch(files.textContent, /cargo test|fn main/);
  const quiet = cards(app).find(c => c.textContent.includes('only talk'));
  assert.equal(zone(zone(quiet, 'sc-files'), 'sc-none').textContent, 'No se observaron cambios en archivos');
  assert.equal(zone(quiet, 'sc-files').querySelectorAll('.sc-file').length, 0);
});

test('a permission request shows the Needs you block and the waiting state in the card', async () => {
  const app = await start([
    ev({ kind: 'prompt', text: 'go', ts: T - 2000 }),
    ev({ kind: 'permission.request', tool: 'Bash', detail: 'rm -rf build', text: undefined, ts: T - 1000 }),
  ]);
  const card = cards(app)[0];
  const ask = zone(card, 'sc-resp').querySelector('.ask');
  assert.ok(ask, 'Needs you block lives in the Response zone');
  assert.match(ask.textContent, /Te necesita: Bash rm -rf build/);
  const state = zone(card, 'sc-state');
  assert.equal(state.dataset.state, 'waiting'); assert.match(state.textContent, /esperándote/);
});

test('a finished card moves above a working one without auto-scrolling, and states are named', async () => {
  const app = await start([
    ev({ sessionId: 'first', kind: 'prompt', text: 'first task', ts: T - 3000 }),
    ev({ sessionId: 'first', kind: 'tool.start', callId: 'x', tool: 'Bash', detail: 'npm test', ts: T - 2900 }),
    ev({ sessionId: 'second', kind: 'prompt', text: 'second task', ts: T - 2000 }),
    ev({ sessionId: 'second', kind: 'tool.start', callId: 'y', tool: 'Read', detail: 'a.rs', ts: T - 1900 }),
  ]);
  const order = () => cards(app).map(c => (c.textContent.match(/first task|second task/) || [''])[0]);
  assert.deepEqual(order(), ['first task', 'second task']);
  const scroller = app.view.querySelector('.tscroll');
  scroller.scrollHeight = 1000; scroller.clientHeight = 400; scroller.scrollTop = 590;
  const secondCard = cards(app)[1];
  app.emit(ev({ sessionId: 'second', kind: 'tool.end', callId: 'y', tool: 'Read', status: 'ok', text: undefined, ts: T - 100 }));
  scroller.scrollTop = 590;
  app.emit(ev({ sessionId: 'second', kind: 'turn.end', text: undefined, ts: T }));
  assert.deepEqual(order(), ['second task', 'first task']);
  assert.equal(scroller.scrollTop, 590, 'completion is ordering only');
  const [done, working] = cards(app);
  assert.equal(zone(working, 'sc-state').dataset.state, 'active'); assert.match(zone(working, 'sc-state').textContent, /trabajando/);
  assert.equal(zone(done, 'sc-state').dataset.state, 'finished'); assert.match(zone(done, 'sc-state').textContent, /terminado/);
  assert.ok(has(secondCard, 'scard'));
});

test('a new session lands at the bottom of Hilo and the view only follows when already there', async () => {
  const app = await start([
    ev({ sessionId: 'old', kind: 'prompt', text: 'old task', ts: T - 3000 }),
    ev({ sessionId: 'old', kind: 'turn.end', text: undefined, ts: T - 2900 }),
  ]);
  const order = () => cards(app).map(c => (c.textContent.match(/old task|new task|newer task/) || [''])[0]);
  const scroller = app.view.querySelector('.tscroll');
  scroller.scrollHeight = 1000; scroller.clientHeight = 400; scroller.scrollTop = 100; // reading higher up
  app.emit(ev({ sessionId: 'new', kind: 'prompt', text: 'new task', ts: T }));
  assert.deepEqual(order(), ['old task', 'new task'], 'the new card sits below the finished one');
  assert.equal(scroller.scrollTop, 100, 'a new session never drags the view away');
  scroller.scrollTop = 590; // already at the bottom
  app.emit(ev({ sessionId: 'newer', kind: 'prompt', text: 'newer task', ts: T + 1 }));
  assert.deepEqual(order(), ['old task', 'new task', 'newer task']);
  assert.equal(scroller.scrollTop, 1000, 'at the bottom the view follows the card that arrived there');
});

test('Columns shows one compact card per session of that agent, running ones at the bottom', async () => {
  const app = await start([
    ev({ sessionId: 'c1', kind: 'prompt', text: 'claude one', ts: T - 3000 }),
    ev({ sessionId: 'c2', kind: 'prompt', text: 'claude two', ts: T - 2000 }),
    ev({ agent: 'codex', sessionId: 'x1', kind: 'prompt', text: 'codex one', model: 'gpt-6', ts: T - 1000 }),
  ], 'columns');
  const col = label => app.view.querySelectorAll('.col').find(c => c.querySelector('.name').textContent === label);
  const order = label => col(label).querySelector('.col-body').querySelectorAll('.scard').map(c => (c.textContent.match(/claude one|claude two|codex one/) || [''])[0]);
  assert.deepEqual(order('Claude Code'), ['claude one', 'claude two']);
  assert.deepEqual(order('Codex'), ['codex one']);
  assert.ok(col('Claude Code').querySelectorAll('.scard').every(c => has(c, 'compact')));
  const body = col('Claude Code').querySelector('.col-body');
  body.scrollHeight = 900; body.clientHeight = 300; body.scrollTop = 590; // near the bottom
  app.emit(ev({ sessionId: 'c2', kind: 'turn.end', text: undefined, ts: T }));
  assert.deepEqual(order('Claude Code'), ['claude two', 'claude one']);
  assert.equal(body.scrollTop, 590, 'completion only reorders, it does not follow');
  app.emit(ev({ sessionId: 'c1', text: 'fresh output', ts: T + 1 }));
  assert.equal(body.scrollTop, 900, 'new content near the bottom still follows');
  const card = col('Claude Code').querySelectorAll('.scard')[0];
  assert.ok(zone(card, 'sc-sent') && zone(card, 'sc-resp') && zone(card, 'sc-subs') && zone(card, 'sc-files'));
});

test('Columns nests cross-provider children once and retains orphans', async () => {
  const gentle = { source: 'gentle-shell' };
  const app = await start([
    ev({ ...gentle, kind: 'prompt', text: 'parent task' }),
    ev({ ...gentle, agent: 'codex', sessionId: 'kid', parentSessionId: 'root', actor: 'worker', actorId: 'kid-id', text: 'unique child output' }),
    ev({ ...gentle, agent: 'codex', sessionId: 'orphan', parentSessionId: 'missing', actor: 'worker', actorId: 'orphan-id', text: 'orphan output' }),
  ], 'columns');
  assert.equal(cards(app).length, 2);
  const parent = cards(app).find(c => c.textContent.includes('parent task'));
  assert.match(zone(parent, 'sc-subs').textContent, /unique child output/);
  assert.ok(cards(app).some(c => c.textContent.includes('orphan output')));
});

test('a resumed card goes to the bottom and then sits after the older finished cards in both views', async () => {
  for (const view of ['thread', 'columns']) {
    const app = await start([
      ev({ sessionId: 'a', kind: 'prompt', text: 'task a', ts: T - 5000 }),
      ev({ sessionId: 'a', kind: 'turn.end', text: undefined, ts: T - 4000 }),
      ev({ sessionId: 'b', kind: 'prompt', text: 'task b', ts: T - 3000 }),
      ev({ sessionId: 'b', kind: 'turn.end', text: undefined, ts: T - 2000 }),
    ], view);
    app.emit(ev({ sessionId: 'b', kind: 'prompt', text: 'resumed b', ts: T - 1000 }));
    assert.match(cards(app)[1].textContent, /resumed b/, view);
    assert.match(cards(app)[0].textContent, /task a/, view);
    app.emit(ev({ sessionId: 'b', kind: 'turn.end', text: undefined, ts: T }));
    assert.match(cards(app)[1].textContent, /resumed b/, view);
  }
});

test('older Gentle Shell replay retains live state and chronological turns', async () => {
  const app = await start([
    ev({ source: 'gentle-shell', kind: 'prompt', text: 'live prompt', ts: T - 1000 }),
    ev({ source: 'gentle-shell', kind: 'message', text: 'live reply', model: 'claude-sonnet', ts: T - 950 }),
    ev({ source: 'gentle-shell', kind: 'tool.start', tool: 'Bash', detail: 'live command', callId: 'live', ts: T - 900 }),
  ]);
  app.emit(ev({ source: 'gentle-shell', kind: 'prompt', text: 'old prompt', ts: T - 60000 }));
  app.emit(ev({ source: 'gentle-shell', kind: 'message', text: 'old answer', model: 'old-model', ts: T - 59000 }));
  app.emit(ev({ source: 'gentle-shell', kind: 'turn.end', text: undefined, ts: T - 58000 }));
  const card = cards(app)[0];
  assert.equal(zone(card, 'sc-state').dataset.state, 'active');
  assert.match(zone(card, 'sc-resp').textContent, /live command/);
  assert.equal(zone(card, 'sc-head').querySelector('.mdl').textContent, 'sonnet');
  assert.ok(app.view.querySelectorAll('.td-m').some(n => n.textContent === '1turno'));
  assert.ok(app.view.querySelectorAll('.td-m').some(n => n.textContent === '0herramientas'));
  assert.equal(zone(zone(card, 'sc-sent'), 'tprompt').querySelector('.pt').textContent, 'live prompt');
  assert.match(zone(card, 'sc-history').textContent, /old prompt[\s\S]*old answer/);
  app.emit(ev({ source: 'gentle-shell', kind: 'session.start', text: undefined, parentSessionId: 'missing', actorId: 'id', ts: T - 70000 }));
  assert.match(cards(app)[0].textContent, /Padre no observado/);
  assert.match(cards(app)[0].textContent, /live command/);
});

test('registered card actions render only where `when` holds and run with the card object', async () => {
  const gentle = { source: 'gentle-shell' };
  const app = await start([
    ev({ ...gentle, project: 'C:\\work\\radar', kind: 'prompt', text: 'go', ts: T - 2000 }),
    ev({ ...gentle, sessionId: 'kid', parentSessionId: 'root', actor: 'verify', actorId: 'task-kid', text: 'checked', ts: T - 1000 }),
  ]);
  const ran = [];
  app.window.radarCardActions.register({ id: 'ask', label: 'Ask', when: c => !c.isSub, run: c => ran.push(c) });
  app.flush();
  const buttons = app.view.querySelectorAll('.sc-act').filter(b => b.textContent === 'Ask');
  assert.equal(buttons.length, 1, 'only the top-level card qualifies');
  assert.equal(buttons[0].textContent, 'Ask');
  buttons[0].handlers.click();
  assert.equal(ran.length, 1);
  const card = ran[0];
  assert.deepEqual(Object.keys(card).sort(), ['actor', 'actorId', 'agent', 'finished', 'isSub', 'key', 'parentSessionId', 'project', 'sessionId', 'source', 'state'].sort());
  assert.equal(card.agent, 'claude'); assert.equal(card.sessionId, 'root'); assert.equal(card.isSub, false);
  assert.equal(card.project, 'C:\\work\\radar'); assert.equal(card.state, 'active'); assert.equal(card.finished, false);
  assert.match(zone(cards(app)[0], 'sc-head').textContent, /radar/, 'project basename in the header');
  app.window.radarCardActions.register({ id: 'kid', label: 'Inspect', when: c => c.isSub, run: c => ran.push(c) });
  app.flush();
  const kidButton = app.view.querySelectorAll('.sc-act').find(b => b.textContent === 'Inspect');
  kidButton.handlers.click();
  assert.equal(ran[1].isSub, true); assert.equal(ran[1].sessionId, 'kid'); assert.equal(ran[1].parentSessionId, 'root'); assert.equal(ran[1].actor, 'verify');
});

test('model text from the provider is rendered literally in the card header', async () => {
  const evil = '<img src=x onerror=alert(1)>';
  const app = await start([ev({ model: evil, text: 'hi' })]);
  const head = zone(cards(app)[0], 'sc-head');
  assert.equal(head.querySelector('.mdl').textContent, evil);
  const walk = n => [n, ...n.children.flatMap(walk)];
  assert.ok(walk(app.view).every(n => !Object.prototype.hasOwnProperty.call(n, 'innerHTML')), 'no innerHTML anywhere');
});

// ---- thread rail: state is a glyph + word (never colour alone); zones sit on a rail; sub-agents branch ----
test('card state is a word with no lamp; its glyph comes from CSS so the text stays the word', async () => {
  const app = await start([
    ev({ kind: 'prompt', text: 'go', ts: T - 2000 }),
    ev({ kind: 'permission.request', tool: 'Bash', detail: 'rm -rf build', text: undefined, ts: T - 1000 }),
  ]);
  const state = zone(cards(app)[0], 'sc-state');
  assert.equal(state.querySelectorAll('.lamp').length, 0, 'the lamp is replaced by the glyph');
  assert.equal(state.querySelector('.sc-word').textContent, 'esperándote');
});

test('style.css gives every card state its glyph and puts zones and sub-agents on a coloured rail', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  const glyphs = { active: '…', waiting: '?', idle: '–', finished: '0', failed: '1' };
  for (const [state, glyph] of Object.entries(glyphs)) {
    assert.ok(css.includes(`.sc-state[data-state="${state}"] .sc-word::before { content: "${glyph}"`), `glyph for ${state}`);
  }
  assert.match(css, /\.scard:not\(\.compact\):not\(\.scard-orphan\) > \.sc-zone::after \{[^}]*background: var\(--hue\)/, 'rail line in the agent colour');
  assert.match(css, /\.scard:not\(\.compact\):not\(\.scard-orphan\) > \.sc-zone::before \{[^}]*border-radius: 50%/, 'rail node');
  assert.match(css, /\.scard:not\(\.compact\):not\(\.scard-orphan\) > \.sc-subs > \.thread-child::after \{[^}]*border-bottom-left-radius/, 'sub-agent elbow');
  assert.match(css, /\.sc-subs > \.thread-child\.spawn::before \{[^}]*display: none/, 'the spawn tick does not double the rail');
});

// ---- character poses: the state travels to the character's container; CSS draws the pose ----
test('the card head and each sub-agent title carry the state their character poses with', async () => {
  const app = await start([
    ev({ kind: 'prompt', text: 'go', ts: T - 2000 }),
    ev({ actor: 'Explore', actorId: 'a', text: 'child a', model: 'claude-sonnet' }),
    ev({ kind: 'permission.request', tool: 'Bash', detail: 'rm -rf build', text: undefined, ts: T - 1000 }),
  ]);
  const card = cards(app)[0];
  assert.equal(zone(card, 'sc-head').dataset.state, zone(card, 'sc-state').dataset.state);
  assert.equal(zone(card, 'sc-head').dataset.state, 'waiting');
  const title = zone(card, 'sc-subs').querySelector('.thread-child-title');
  assert.equal(title.dataset.state, title.querySelector('.thread-child-status').dataset.state);
});

test('style.css poses every agent for needs-you, idle, finished and failed, and moves the card character', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  for (const agent of ['claude', 'codex', 'agy', 'opencode']) {
    for (const state of ['waiting', 'idle', 'finished', 'failed']) {
      assert.ok(css.includes(`.sc-head[data-state="${state}"] .mascot[data-agent="${agent}"]::after`), `${agent} ${state} pose`);
    }
  }
  assert.ok(css.includes('.sc-head[data-state="idle"] .mascot { --eye: var(--mc); }'), 'closed eyes hide the open ones');
  assert.ok(css.includes('.sc-head[data-state="failed"] .mascot { --eye: var(--red);'), 'failed eyes are red');
  for (const [state, anim] of [['active', 'mc-bob'], ['waiting', 'mc-wiggle'], ['idle', 'mc-breathe'], ['failed', 'mc-shake']]) {
    const start = css.indexOf(`.sc-head[data-state="${state}"] .mascot,`);
    assert.ok(start >= 0, `${state} motion rule`);
    const rule = css.slice(start, css.indexOf('}', start));
    assert.ok(rule.includes(`animation: ${anim} `), `${state} motion`);
  }
});

test('action lines carry a glyph per operation and failures read as a finding block', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  const glyphs = { run: '$ ', read: '← ', write: '→ ', agent: '⑂ ', mem: '◆ ' };
  for (const [kind, glyph] of Object.entries(glyphs)) {
    assert.ok(css.includes(`.tool[data-k="${kind}"] .tn::before { content: "${glyph}"; }`), `glyph for ${kind}`);
  }
  assert.ok(css.includes('.tool .tn { color: var(--k, var(--muted));'), 'the glyph and name take the operation colour');
  const oops = css.slice(css.lastIndexOf('.oops {'), css.indexOf('}', css.lastIndexOf('.oops {')));
  assert.ok(oops.includes('border-left: 3px solid var(--red)'), 'a failure is a finding block with its own edge');
});

// ---- quitar una sesión: hidden from the views, remembered, and restorable ----
const quitar = app => app.view.querySelectorAll('.sc-act').filter(b => b.textContent === 'Quitar');
const flushDraw = async app => { await new Promise(r => setImmediate(r)); app.flush(); };

test('Quitar hides a session and its sub-agents, remembers it, and Restaurar brings it back', async () => {
  const app = await start([
    ev({ sessionId: 'one', kind: 'prompt', text: 'first task', ts: T - 3000 }),
    ev({ sessionId: 'one', actor: 'Explore', actorId: 'a', text: 'child of one', ts: T - 2900 }),
    ev({ sessionId: 'two', kind: 'prompt', text: 'second task', ts: T - 2000 }),
  ]);
  assert.equal(cards(app).length, 2);
  const rootActions = quitar(app).filter(b => b.dataset.action === 'dismiss');
  assert.equal(rootActions.length, 2, 'one Quitar per top-level card');
  assert.equal(quitar(app).filter(b => b.dataset.action === 'dismiss-child').length, 1, 'inactive child has its own action');
  const first = rootActions.find(b => { let n = b.parentNode; while (n && !has(n, 'scard')) n = n.parentNode; return n && n.textContent.includes('first task'); });
  first.handlers.click(); await flushDraw(app);
  assert.equal(cards(app).length, 1, 'the session is gone from the view');
  assert.doesNotMatch(app.view.textContent, /first task|child of one/);
  assert.match(app.view.textContent, /second task/);
  assert.deepEqual(JSON.parse(app.store.dismissed), ['one'], 'remembered');
  const note = app.view.querySelector('.tdismissed');
  assert.match(note.textContent, /1 sesión quitada/);
  note.querySelector('.tdismissed-restore').handlers.click(); await flushDraw(app);
  assert.equal(cards(app).length, 2, 'Restaurar brings it back');
  assert.deepEqual(JSON.parse(app.store.dismissed), []);
  assert.equal(app.store.dismissedChildren, undefined, 'restoring a root does not write child state');
});

test('a removed session stays hidden after a restart, and a new session is unaffected', async () => {
  const app = await start([
    ev({ sessionId: 'one', kind: 'prompt', text: 'first task', ts: T - 3000 }),
    ev({ sessionId: 'two', kind: 'prompt', text: 'second task', ts: T - 2000 }),
  ], undefined, Date.now(), { dismissed: JSON.stringify(['one']) });
  assert.equal(cards(app).length, 1);
  assert.match(app.view.textContent, /second task/);
  assert.doesNotMatch(app.view.textContent, /first task/);
});

test('removing a session never touches the agent: nothing but the local list is written', async () => {
  const app = await start([ev({ sessionId: 'one', kind: 'prompt', text: 'first task', ts: T - 3000 })]);
  quitar(app)[0].handlers.click(); await flushDraw(app);
  assert.deepEqual(Object.keys(app.store).filter(k => !['view', 'theme'].includes(k)), ['dismissed']);
});

test('the right column is larger, grows with the window, and the thread fills wide and full-screen windows', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  const tail = css.slice(css.indexOf('/* ===== Layout: bigger right column'));
  assert.ok(tail.includes('.thread { --rail-zoom: 1.1; grid-template-columns: minmax(0, 1fr) calc(300px * var(--rail-zoom)); }'), 'base: 330px column');
  assert.ok(tail.includes('.rail { zoom: var(--rail-zoom); }'), 'the whole column scales, not only its width');
  for (const [min, zoom] of [[1500, '1.2'], [1900, '1.35'], [2500, '1.7']]) {
    assert.ok(tail.includes(`@media (min-width: ${min}px) { .thread { --rail-zoom: ${zoom};`), `${min}px: rail zoom ${zoom}`);
  }
  assert.ok(tail.includes('@media (max-width: 900px) { .thread { --rail-zoom: 1; grid-template-columns: minmax(0, 1fr) 250px; }'), 'narrow windows keep the compact column');
  assert.match(tail, /\.scard:not\(\.compact\), \.tdismissed, \.tg, \.tturn \{ max-width: none; \}/, 'cards no longer stop at 820px');
  assert.ok(tail.includes('.tmain { zoom: var(--main-zoom, 1); }'), 'the thread scales up on big screens');
});

test('style.css styles the message bar and lets the message fields grow instead of scrolling sideways', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  const tail = css.slice(css.indexOf('/* ===== Message bar'));
  for (const sel of ['.sc-compose', '.compose-box', '.compose-box:focus-within', '.compose-ta', '.compose-go', '.compose-go:disabled', '.compose-hint', '.compose-resume', '.sc-compose[data-live="false"] .compose-box']) {
    assert.ok(tail.includes(sel), sel);
  }
  assert.ok(tail.includes('.compose-ta { flex: 1;') && tail.includes('resize: none;'), 'a growing textarea, not resizable by hand');
  assert.ok(tail.includes('.ask-input, .say-input { resize: none;'), 'the Preguntar and Hablar fields too');
  assert.ok(tail.includes('background: var(--hue); color: var(--on-hue);'), 'the send button wears the agent colour with readable text');
});
