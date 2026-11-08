const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const AetherUI = require('./aether.js');
const { startApp, ev } = require('./app-harness.cjs');

// The cabin console (odd/tasks/aether-cabin-chat.md, T2): selecting an agent opens a live console at the left and
// scopes the chat to its session; x, the chip's x or Esc go back to the general chat.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.placeholder = ''; this.title = '';
    this.style = { setProperty() {} };
    const self = this;
    this.classList = {
      add(...c) { self.className = [...new Set([...self.className.split(' ').filter(Boolean), ...c])].join(' '); },
      remove(...c) { self.className = self.className.split(' ').filter((x) => x && !c.includes(x)).join(' '); },
      toggle(c, on) { on ? this.add(c) : this.remove(c); },
      contains(c) { return self.className.split(' ').includes(c); },
    };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0; this.width = 0; this.height = 0;
  }
  get className() { return this._cls; }
  set className(v) { this._cls = String(v); }
  set innerHTML(v) { throw new Error('innerHTML must not be used'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((n) => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0, width: 800, height: 500 }; }
  focus() { this.focused = true; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return this; }
  contains(n) { return walk(this).includes(n); }
  querySelectorAll(selector) {
    const matches = (n) => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap((n) => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = (n) => [n, ...n.children.flatMap(walk)];
const fire = (node, name, extra = {}) => (node.handlers[name] || []).map((fn) => fn({ target: node, currentTarget: node, preventDefault() { extra.prevented = true; }, stopPropagation() {}, ...extra }));
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise((r) => setImmediate(r)); };
const el = (tag, cls, text) => { const n = new Node(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
const pad = (n) => String(n).padStart(2, '0');
const clock = (ms) => { const d = new Date(ms); return `${pad(d.getHours())}:${pad(d.getMinutes())}`; };

const T0 = new Date(2026, 10, 8, 14, 21, 0).getTime();
const act = (kind, text, i = 0, extra = {}) => ({ id: `${kind}-${i}`, ts: T0 + i * 60000, kind, text, ...extra });
const S = (over = {}) => ({ id: 'a', sessionId: 'sa', label: 'alpha', agent: 'claude', hue: '#e57', source: '', state: 'active', project: 'alpha', model: 'opus-5', role: '', parent: null, activity: [], ...over });

function view({ sessions = [] } = {}) {
  const calls = [];
  const live = { sessions };
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); } } };
  const deps = { el, tauri, getSessions: () => live.sessions, getAlerts: () => [], reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true, colors: (h) => h };
  const v = AetherUI.create(deps);
  const root = new Node();
  const all = (cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
  return {
    v, root, calls, live, all, named: (n) => calls.filter((c) => c.name === n),
    q: (cls) => { const n = all(cls)[0]; assert.ok(n, `missing .${cls}`); return n; },
    async mount() { v.mount(root); await settle(); },
    async type(text) { const i = all('ae-input')[0]; i.value = text; fire(i, 'keydown', { key: 'Enter' }); await settle(); },
    member: (i) => all('ae-member')[i].querySelector('.ae-member-sum'),
    lines: () => all('ae-ln'),
  };
}
const two = () => [
  S({ activity: [act('run', 'node --test ui/x.test.cjs', 0), act('read', 'ui/aether.js', 1), act('write', 'ui/style.css  +3 −1', 2), act('agent', 'explore → mapear', 3), act('mem', 'mem_save · decisión', 4), act('say', 'Voy a separar el chat.', 5), act('find', 'Say llega con final:false.', 6), act('err', 'npm test falló', 7)] }),
  S({ id: 'b', sessionId: 'sb', label: 'beta', project: 'beta', agent: 'codex', state: 'waiting', activity: [act('read', 'src/lib.rs', 0)], ask: '¿Corro cargo test --release?' }),
];

// ---- S4: the console --------------------------------------------------------------------------------------------
test('in general mode there is no console and the party is there; selecting a member opens the console and replaces the party', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  const con = t.q('ae-console');
  assert.equal(con.tag, 'aside');
  assert.equal(con.hidden, true, 'closed until an agent is selected');
  assert.equal(t.q('ae-party').hidden, false);
  fire(t.member(0), 'click');
  assert.equal(con.hidden, false);
  assert.equal(con.attrs['aria-label'], 'Consola de alpha');
  assert.equal(t.q('ae-party').hidden, true, 'the console takes the left side from the party');
  assert.equal(t.v.state().selected, 'a');
});

test('the console shows who it is: name · role, HEAD → project · model, the exit-code state and a sprite slot', async () => {
  const t = view({ sessions: [S({ id: 'a', agent: 'claude', role: '' }), S({ id: 'b', sessionId: 'sb', label: 'beta', agent: 'codex', project: 'beta', model: 'gpt-5.3', state: 'waiting' })] });
  await t.mount();
  fire(t.member(1), 'click');
  assert.equal(t.q('ae-con-name').textContent, 'beta · codex');
  assert.equal(t.q('ae-con-sub').textContent, 'HEAD → beta · gpt-5.3');
  assert.equal(t.q('ae-con-state').textContent, '? esperándote');
  assert.equal(t.q('ae-con-sprite').children.length, 1, 'a character stands in the head');
  assert.ok(t.q('ae-console').contains(t.q('ae-con-head')));
  assert.equal(t.q('ae-con-close').attrs['aria-label'], 'Cerrar consola y volver a AETHER general');
});

test('the activity lines carry the time, a glyph by kind, and the target as literal text', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  const rows = t.lines();
  assert.deepEqual(rows.map((r) => r.dataset.kind), ['run', 'read', 'write', 'agent', 'mem', 'say', 'find', 'err']);
  const glyph = (r) => r.querySelector('.ae-ln-g').textContent;
  assert.deepEqual(rows.map(glyph), ['$', '←', '→', '⑂', '◆', '', '', '1']);
  assert.equal(rows[0].querySelector('.ae-ln-t').textContent, clock(T0));
  assert.equal(rows[1].querySelector('.ae-ln-t').textContent, clock(T0 + 60000));
  assert.equal(rows[0].querySelector('.ae-ln-tx').textContent, 'node --test ui/x.test.cjs');
  assert.ok(rows[5].className.split(' ').includes('ae-ln-say'), 'the narrative is its own kind (serif in CSS)');
  assert.ok(rows[6].className.split(' ').includes('ae-ln-find'), 'a finding is its own block (identity edge in CSS)');
  assert.ok(t.q('ae-con-body').contains(rows[0]));
});

test('everything in the console is literal text: markup stays text and no element is made from it', async () => {
  const evil = '<img src=x onerror=alert(1)>';
  const t = view({ sessions: [S({ label: evil, project: evil, activity: [act('say', evil, 0), act('run', evil, 1)] })] });
  await t.mount();
  fire(t.member(0), 'click');
  assert.ok(t.lines().every((r) => r.querySelector('.ae-ln-tx').textContent === evil));
  assert.ok(t.q('ae-con-name').textContent.startsWith(evil));
  assert.equal(walk(t.root).filter((n) => n.tag === 'img').length, 0);
});

test('a working agent shows a caret line; an agent that is not working does not', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  assert.equal(t.q('ae-con-caret').hidden, false, 'alpha is active');
  fire(t.q('ae-con-close'), 'click');
  fire(t.member(1), 'click');
  assert.equal(t.q('ae-con-caret').hidden, true, 'beta is waiting, not typing');
});

test('a waiting agent shows its question when the data has it, and nothing when it does not', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(1), 'click');
  const ask = t.q('ae-con-ask');
  assert.equal(ask.hidden, false);
  assert.match(ask.textContent, /¿Corro cargo test --release\?/);
  fire(t.q('ae-con-close'), 'click');
  fire(t.member(0), 'click');
  assert.equal(t.q('ae-con-ask').hidden, true, 'alpha is not waiting');
  fire(t.q('ae-con-close'), 'click');
  t.live.sessions = [S({ state: 'waiting' })];
  t.v.update();
  fire(t.member(0), 'click');
  assert.equal(t.q('ae-con-ask').hidden, true, 'waiting without a known question: no banner');
});

test('sub-agents hang from the console as a tree with their exit state, and the footer says it is read-only', async () => {
  const t = view({ sessions: [S(), S({ id: 'a.1', sessionId: 'sa1', parent: 'a', role: 'explore', state: 'finished' }), S({ id: 'a.2', sessionId: 'sa2', parent: 'a', role: 'verify-ui', state: 'active' })] });
  await t.mount();
  fire(t.member(0), 'click');
  const rows = t.all('ae-con-tree-row');
  assert.deepEqual(rows.map((r) => r.textContent.replace(/\s+/g, ' ').trim()), ['├─ ⑂ explore 0 terminado', '└─ ⑂ verify-ui … trabajando']);
  assert.equal(t.q('ae-con-note').textContent, 'solo lectura · cerrar no detiene el proceso');
  assert.equal(t.q('ae-con-follow').checked, true);
  assert.match(t.all('ae-con-follow-label')[0].textContent, /seguir en vivo/);
});

// ---- the live part ----------------------------------------------------------------------------------------------
test('new activity on update appends lines in place: earlier lines keep their nodes and the oldest drop off', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  const firstNode = t.lines()[1];
  t.live.sessions = [S({ activity: [...two()[0].activity, act('read', 'ui/new.js', 8), act('ok', '12 pruebas · 0 fallaron', 9)] }), two()[1]];
  t.v.update();
  const rows = t.lines();
  assert.equal(rows.length, 10);
  assert.equal(rows[1], firstNode, 'the line that was there is the same node');
  assert.deepEqual(rows.slice(-2).map((r) => r.dataset.kind), ['read', 'ok']);
  assert.equal(rows[9].querySelector('.ae-ln-g').textContent, '0');
  t.live.sessions = [S({ activity: [act('read', 'only.js', 20)] }), two()[1]];
  t.v.update();
  assert.deepEqual(t.lines().map((r) => r.querySelector('.ae-ln-tx').textContent), ['only.js']);
});

test('update does not steal the keyboard: the focus stays where the user left it', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  for (const n of walk(t.root)) n.focused = false;
  t.live.sessions = [S({ state: 'waiting', activity: [act('read', 'x', 30)] }), two()[1]];
  t.v.update();
  assert.deepEqual(walk(t.root).filter((n) => n.focused), []);
});

test('following live keeps the console at its end; with follow off the scroll stays and a pill counts the new lines', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  const body = t.q('ae-con-body');
  body.scrollHeight = 900; body.clientHeight = 300; body.scrollTop = 600;
  t.live.sessions = [S({ activity: [...two()[0].activity, act('read', 'one.js', 8)] }), two()[1]];
  t.v.update();
  assert.equal(body.scrollTop, 900, 'following: the new line is in view');
  assert.equal(t.q('ae-con-new').hidden, true);
  const follow = t.q('ae-con-follow');
  follow.checked = false; fire(follow, 'change');
  body.scrollTop = 120;
  t.live.sessions = [S({ activity: [...two()[0].activity, act('read', 'one.js', 8), act('read', 'two.js', 9), act('read', 'three.js', 10)] }), two()[1]];
  t.v.update();
  assert.equal(body.scrollTop, 120, 'the user is reading: nothing moves');
  assert.equal(t.q('ae-con-new').hidden, false);
  assert.equal(t.q('ae-con-new-btn').textContent, '↓ 2 líneas nuevas');
  t.live.sessions = [S({ activity: [...two()[0].activity, act('read', 'one.js', 8), act('read', 'two.js', 9), act('read', 'three.js', 10), act('read', 'four.js', 11)] }), two()[1]];
  t.v.update();
  assert.equal(t.q('ae-con-new-btn').textContent, '↓ 3 líneas nuevas');
  fire(t.q('ae-con-new-btn'), 'click');
  assert.equal(t.q('ae-con-new').hidden, true, 'jumping to the end clears the pill');
  assert.equal(body.scrollTop, body.scrollHeight);
});

test('one new line while not following reads in the singular', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  const follow = t.q('ae-con-follow');
  follow.checked = false; fire(follow, 'change');
  t.live.sessions = [S({ activity: [...two()[0].activity, act('read', 'one.js', 8)] }), two()[1]];
  t.v.update();
  assert.equal(t.q('ae-con-new-btn').textContent, '↓ 1 línea nueva');
});

// ---- S5: scope --------------------------------------------------------------------------------------------------
test('selecting an agent scopes the chat: chip, placeholder, and aether_say carries its sessionId', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  const chip = t.q('ae-scope-chip');
  assert.equal(chip.dataset.scope, 'session');
  assert.equal(t.q('ae-scope-name').textContent, '→ alpha · claude');
  assert.equal(t.q('ae-scope-x').attrs['aria-label'], 'Volver a AETHER general');
  assert.equal(t.q('ae-input').placeholder, 'Pregúntale a AETHER sobre alpha…');
  await t.type('¿qué haces?');
  assert.deepEqual(t.named('aether_say')[0].args, { text: '¿qué haces?', sessionId: 'sa' });
  assert.equal(t.q('ae-input').placeholder, 'Pregúntale a AETHER sobre alpha…', 'and it keeps the scope after the turn');
});

test('while a turn is busy the placeholder says so even with a scope, then the scope comes back', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  const input = t.q('ae-input');
  input.value = 'hola'; fire(input, 'keydown', { key: 'Enter' });
  assert.equal(input.placeholder, 'AETHER está en ello…');
  await settle();
  assert.equal(input.placeholder, 'Pregúntale a AETHER sobre alpha…');
});

test('the console x, the chip x and Esc each go back to the general chat', async () => {
  for (const how of ['console', 'chip', 'esc']) {
    const t = view({ sessions: two() });
    await t.mount();
    fire(t.member(0), 'click');
    for (const n of walk(t.root)) n.focused = false;
    if (how === 'console') fire(t.q('ae-con-close'), 'click');
    else if (how === 'chip') fire(t.q('ae-scope-x'), 'click');
    else fire(t.root.children[0], 'keydown', { key: 'Escape' });
    assert.equal(t.q('ae-console').hidden, true, `${how}: console closed`);
    assert.equal(t.q('ae-party').hidden, false, `${how}: party back`);
    assert.equal(t.v.state().selected, null);
    assert.equal(t.v.state().questionSession, null);
    assert.equal(t.q('ae-scope-chip').dataset.scope, 'all');
    assert.equal(t.q('ae-scope-chip').textContent, '→ todos · 2 agentes');
    assert.equal(t.q('ae-input').placeholder, 'Dime qué necesitas…');
    assert.equal(t.q('ae-input').focused, true, `${how}: the keyboard goes back to the input`);
    await t.type('general');
    assert.deepEqual(t.named('aether_say')[0].args, { text: 'general' }, `${how}: no sessionId`);
  }
});

test('Esc without a selected agent is left alone', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  const e = { key: 'Escape' };
  fire(t.root.children[0], 'keydown', e);
  assert.equal(e.prevented, undefined);
});

test('a click on an agent in the canvas opens its console; a click on empty space goes back to general', async () => {
  const t = view({ sessions: [S()] });
  await t.mount();
  const lay = AetherUI.layout(t.v.state().scene, 800, 500, 0, true);
  const p = lay.pos.get('a');
  const canvas = t.q('ae-canvas');
  canvas.getBoundingClientRect = () => ({ left: 0, top: 0, width: 800, height: 500 });
  fire(canvas, 'click', { clientX: p.x, clientY: p.y });
  assert.equal(t.v.state().selected, 'a');
  assert.equal(t.q('ae-console').hidden, false);
  assert.equal(t.v.state().questionSession.sessionId, 'sa');
  fire(canvas, 'click', { clientX: 2, clientY: 2 });
  assert.equal(t.v.state().selected, null);
  assert.equal(t.q('ae-console').hidden, true);
  assert.equal(t.q('ae-scope-chip').dataset.scope, 'all');
  assert.equal(t.v.state().questionSession, null);
});

test('if the selected agent leaves the scene, the console closes and the chat is general again', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  fire(t.member(0), 'click');
  t.live.sessions = [two()[1]];
  t.v.update();
  assert.equal(t.q('ae-console').hidden, true);
  assert.equal(t.q('ae-scope-chip').dataset.scope, 'all');
  assert.equal(t.v.state().questionSession, null);
});

test('asking about a card (focusSession) opens the console of that session when it is in the scene', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  t.v.focusSession({ sessionId: 'sb', key: 'b' });
  assert.equal(t.v.state().selected, 'b');
  assert.equal(t.q('ae-console').hidden, false);
  assert.equal(t.q('ae-scope-chip').dataset.scope, 'session');
  assert.equal(t.q('ae-input').focused, true);
  await t.type('hola');
  assert.equal(t.named('aether_say')[0].args.sessionId, 'sb');
});

test('asking about a session that is not in the scene keeps the scope line and opens no console', async () => {
  const t = view({ sessions: two() });
  await t.mount();
  t.v.focusSession({ sessionId: 'elsewhere' });
  assert.equal(t.q('ae-console').hidden, true);
  assert.match(t.q('ae-scope').textContent, /elsewhere/);
});

// ---- S6: layout -------------------------------------------------------------------------------------------------
test('the universe re-centres between the console and the chat', async () => {
  Node.prototype.getContext = () => new Proxy({}, { get: () => () => ({ addColorStop() {}, width: 1 }), set: () => true });
  try {
    const t = view({ sessions: two() });
    await t.mount();
    fire(t.member(0), 'click');
    t.q('ae-console').getBoundingClientRect = () => ({ left: 16, right: 420, width: 404 });
    t.q('ae-chat').getBoundingClientRect = () => ({ left: 540, right: 1000, width: 460 });
    t.v.update();
    assert.deepEqual(t.v.state().focus, { x0: 420 + 8, x1: 540 - 8 });
  } finally { delete Node.prototype.getContext; }
});

// ---- the stylesheet (S6 S7) -------------------------------------------------------------------------------------
const css = fs.readFileSync('ui/style.css', 'utf8');
const rule = (selector) => {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\"=:()]/g, (c) => `\\${c}`);
  return new RegExp(`^${escaped}\\s*\\{([^}]*)\\}`, 'm').exec(css)?.[1] || '';
};

test('the console is a notched glass panel ≈404px at the left, narrower under 1100px, stacked above the chat under 820px', () => {
  assert.match(css, /^\.ae-party, \.ae-chat, \.ae-console, \.ae-drawer \{[^}]*clip-path:\s*var\(--notch-4\)/m, 'one frame for the side panels');
  assert.match(rule('.ae-console'), /left:\s*16px/);
  assert.match(rule('.ae-console'), /width:\s*min\(404px/);
  assert.match(css, /@media \(max-width: 1100px\)[^{]*\{[^}]*\.ae-console\s*\{\s*width:\s*min\(340px/);
  assert.match(css, /@media \(max-width: 820px\)[^{]*\{\s*\.ae-console\s*\{[^}]*left:\s*8px;[^}]*bottom:\s*calc\(54%/, 'the console takes the space between the header and the chat sheet');
  assert.match(css, /^\[hidden\] \{ display: none !important; \}/m, 'hidden wins over every panel display');
});

test('the lines colour their glyph by kind with the --k-* tokens; a finding wears a 3px identity edge on --wash; the serif is for narrative', () => {
  for (const k of ['run', 'read', 'write', 'agent', 'mem']) assert.match(css, new RegExp(`\\.ae-ln-${k} \\.ae-ln-g\\s*\\{[^}]*var\\(--k-${k}`), `--k-${k}`);
  assert.match(rule('.ae-ln-find .ae-ln-tx'), /var\(--wash/);
  assert.match(rule('.ae-ln-find .ae-ln-tx'), /3px 0 0 var\(--hue/);
  assert.match(rule('.ae-ln-say .ae-ln-tx'), /Georgia|var\(--serif/);
});

test('the caret blink and the fresh-line flash only run when motion is welcome', () => {
  assert.doesNotMatch(rule('.ae-caret'), /animation/);
  assert.doesNotMatch(rule('.ae-ln-fresh'), /animation/);
  const motion = /@media \(prefers-reduced-motion: no-preference\) \{([\s\S]*?)\n\}/g;
  const inMotion = [...css.matchAll(motion)].map((m) => m[1]).join('\n');
  assert.match(inMotion, /\.ae-caret\s*\{[^}]*animation/);
  assert.match(inMotion, /\.ae-ln-fresh\s*\{[^}]*animation/);
});

test('keyboard focus stays visible on the console controls', () => {
  assert.match(css, /\.ae-con-close:focus-visible[^{]*\{[^}]*outline/);
  assert.match(css, /\.ae-scope-x:focus-visible[^{]*\{[^}]*outline/);
});

// ---- app.js: the per-session activity feed the console reads ------------------------------------------------------
test('app.js hands each session its recent activity, built from the same feed the Thread card shows', async () => {
  const now = Date.now();
  const app = await startApp({ aether: true, now, events: [] });
  const send = (extra) => app.emit(ev({ sessionId: 'act', source: 'gentle-shell', project: 'C:/work/demo', ...extra }));
  send({ kind: 'prompt', text: 'haz algo', ts: now - 9000 });
  send({ kind: 'message', text: 'Voy a leer el archivo.', ts: now - 8000 });
  send({ kind: 'tool.start', tool: 'Read', detail: 'ui/aether.js', callId: 'r1', ts: now - 7000 });
  send({ kind: 'tool.end', tool: 'Read', detail: 'ui/aether.js', callId: 'r1', status: 'ok', ts: now - 6900 });
  send({ kind: 'tool.start', tool: 'Bash', detail: 'npm test\nsegunda línea', callId: 'b1', ts: now - 6000 });
  send({ kind: 'tool.end', tool: 'Bash', detail: 'npm test\nsegunda línea', callId: 'b1', status: 'error', ts: now - 5000 });
  send({ kind: 'tool.start', tool: 'Edit', detail: 'ui/style.css', callId: 'w1', ts: now - 4000 });
  send({ kind: 'tool.start', tool: 'mem_save', detail: 'decisión', callId: 'm1', ts: now - 3000 });
  const entry = app.aetherDeps.getSessions().find((s) => s.sessionId === 'act');
  assert.ok(entry, 'the session is in the scene input');
  assert.deepEqual(JSON.parse(JSON.stringify(entry.activity.map((a) => [a.kind, a.text]))), [
    ['say', 'Voy a leer el archivo.'],
    ['read', 'ui/aether.js'],
    ['err', 'Bash npm test'],
    ['write', 'ui/style.css'],
    ['mem', 'mem_save decisión'],
  ]);
  assert.ok(entry.activity.every((a) => typeof a.ts === 'number' && a.id), 'each line has a time and a stable id');
  const again = app.aetherDeps.getSessions().find((s) => s.sessionId === 'act');
  assert.deepEqual([...again.activity.map((a) => a.id)], [...entry.activity.map((a) => a.id)], 'ids do not change between reads');
});

test('app.js keeps only the last 40 lines of a long session and the question of a waiting one', async () => {
  const now = Date.now();
  const app = await startApp({ aether: true, now, events: [] });
  for (let i = 0; i < 60; i++) app.emit(ev({ sessionId: 'long', kind: 'tool.end', tool: 'Read', detail: `f${i}.js`, callId: `c${i}`, status: 'ok', ts: now - 100000 + i * 1000 }));
  app.emit(ev({ sessionId: 'long', kind: 'permission.request', tool: 'Bash', detail: 'cargo test --release', ts: now - 10 }));
  const entry = app.aetherDeps.getSessions().find((s) => s.sessionId === 'long');
  assert.equal(entry.activity.length, 40);
  assert.equal(entry.activity.at(-1).text, 'f59.js');
  assert.equal(entry.ask, 'Bash cargo test --release');
});
