const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Monitor alerts: the Rust engine announces them on "radar://alert"; the UI shows them in the top-bar
// chip and the Attention panel, and a click opens AETHER and asks it about the problem.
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
  get className() { return this._cls; }
  set className(v) { this._cls = String(v); }
  get firstElementChild() { return this.children[0]; }
  set innerHTML(v) { throw new Error('innerHTML must not be used'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  appendChild(n) { this.append(n); return n; }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  focus() {}
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return this; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') ? (n.className || '').split(' ').includes(selector.slice(1)) : selector === '[data-since]' && n.dataset.since;
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = n => [n, ...n.children.flatMap(walk)];
const fire = (node, name) => (node.handlers[name] || []).map(fn => fn({ target: node, currentTarget: node, preventDefault() {}, stopPropagation() {} }));
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise(r => setImmediate(r)); };
const T = Date.now();
let seq = 0;
const ev = (extra = {}) => ({ id: `al${++seq}`, ts: T, agent: 'claude', sessionId: 'claude-1', kind: 'message', text: 'a reply', model: 'claude-opus', ...extra });

const COLLISION = { id: 'collision:src/lib.rs:claude-1:codex-1', kind: 'file_collision', state: 'open', ts: T, agent: 'claude', sessions: ['claude-1', 'codex-1'], subject: 'src/lib.rs' };
const LOOP = { id: 'loop:claude-1', kind: 'execution_loop', state: 'open', ts: T + 1, agent: 'claude', sessions: ['claude-1'], project: '/w/p', subject: 'Bash', count: 3 };

async function start({ events = [ev()], alerts = [], notes = [] } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'hud', 'minimap'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = []; const calls = [];
  const asked = []; let notesRefreshed = 0; let aetherDeps = null;
  const viewButtons = ['thread', 'columns', 'aether'].map(name => { const n = new Node('button'); n.dataset.view = name; return n; });
  const body = new Node();
  const document = {
    body, documentElement: new Node(), getElementById: id => ids[id] || body.children.find(c => c.id === id),
    createElement: tag => { const n = new Node(tag); n.ownerDocument = document; return n; }, createTextNode: text => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: selector => selector === '#views button' ? viewButtons : [], addEventListener() {},
  };
  const handlers = {
    get_recent: () => events, get_usage: () => [], monitor_alerts: () => alerts, jarvis_notes: () => notes,
  };
  const AetherUI = { create: (deps) => { aetherDeps = deps; return { mount() {}, update() {}, tick() {}, onEvent() {}, ask: (t) => { asked.push(t); }, refreshNotes: () => { notesRefreshed++; } }; } };
  const window = { AetherUI, __TAURI__: {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async (name, args) => { calls.push({ name, args }); return (handlers[name] || (() => ''))(args); } },
  } };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window, location: { hash: '' }, console,
    localStorage: { getItem: k => (k === 'view' ? 'thread' : undefined), setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: (fn, ms) => { if (!(ms >= 1000)) timers.push(fn); }, setInterval() {},
  });
  await settle();
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return {
    ids, body, calls, flush, asked, notesRefreshed: () => notesRefreshed, aetherNotes: () => aetherDeps.getNotes(),
    named: name => calls.filter(c => c.name === name),
    alert(payload) { listeners.get('radar://alert')({ payload }); flush(); },
    note(payload) { listeners.get('radar://jarvis')({ payload }); flush(); },
    chip: () => walk(ids.hud).find(n => (n.className || '').split(' ').includes('hud-alert')),
    rows: () => walk(ids.view).filter(n => (n.className || '').split(' ').includes('att-row') && n.dataset.alert),
    clickRow(row) {
      const rail = walk(ids.view).find(n => (n.className || '').split(' ').includes('rail'));
      for (const fn of rail.handlers.pointerdown) fn({ target: row, preventDefault() {} });
    },
  };
}

test('with no alert the top bar keeps its four counters and shows no alert chip', async () => {
  const app = await start();
  assert.deepEqual(app.ids.hud.children.map(i => i.dataset.s), ['active', 'waiting', 'finished', 'failed']);
  assert.equal(app.chip(), undefined);
  assert.equal(app.rows().length, 0);
});

test('an alert adds a chip with the count and a row in Attention, and resolving removes both', async () => {
  const app = await start();
  app.alert(COLLISION);
  assert.equal(app.chip().textContent, '⚠ 1 alerta');
  assert.equal(app.ids.hud.children.length, 5);
  assert.equal(app.rows().length, 1);
  assert.match(app.rows()[0].textContent, /Colisión en lib\.rs/);
  assert.match(app.rows()[0].textContent, /2 sesiones distintas editan src\/lib\.rs casi a la vez/);
  app.alert(LOOP);
  assert.equal(app.chip().textContent, '⚠ 2 alertas');
  assert.match(app.rows()[0].textContent, /Bucle de errores: Bash/, 'the newest alert comes first');
  app.alert({ ...COLLISION, state: 'resolved' });
  app.alert({ ...LOOP, state: 'resolved' });
  assert.equal(app.chip(), undefined);
  assert.equal(app.rows().length, 0);
  assert.equal(app.ids.hud.children.length, 4);
});

test('alerts already open when the window starts are loaded, and malformed payloads are ignored', async () => {
  const app = await start({ alerts: [LOOP, { id: 'x', kind: 'nope', sessions: [] }, null] });
  assert.equal(app.rows().length, 1, 'only the valid open alert is shown');
  app.alert(null);
  app.alert({ id: 5, kind: 'file_collision', sessions: [] });
  app.alert({ id: 'y', kind: 'file_collision', sessions: 'a' });
  app.alert({ ...COLLISION, state: 'resolved' });
  app.flush();
  assert.equal(app.rows().length, 1);
  assert.match(app.rows()[0].textContent, /Bucle de errores: Bash/);
});

test('alert text is rendered as literal text, never markup', async () => {
  const app = await start();
  app.alert({ ...COLLISION, subject: '<img src=x onerror=alert(1)>.rs' });
  assert.match(app.rows()[0].textContent, /<img src=x onerror=alert\(1\)>\.rs/);
});

test('clicking a loop alert opens AETHER and asks it about that problem', async () => {
  const app = await start();
  app.alert(LOOP);
  app.clickRow(app.rows()[0]);
  await settle();
  assert.equal(app.body.dataset.view, 'aether');
  assert.deepEqual(app.asked, ['Alerta de Radar: Bucle de errores: Bash. Bash falló 3 veces seguidas con el mismo comando. ¿Qué está pasando y qué debería hacer?']);
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0, 'the old assistant is not involved');
});

test('a collision alert is asked about as written, with both sessions in the alert', async () => {
  const app = await start();
  app.alert(COLLISION);
  app.clickRow(app.rows()[0]);
  await settle();
  assert.equal(app.body.dataset.view, 'aether');
  assert.match(app.asked[0], /Colisión en lib\.rs\. 2 sesiones distintas editan src\/lib\.rs casi a la vez\./);
});

test('the top-bar chip asks AETHER about the newest alert', async () => {
  const app = await start();
  app.alert(COLLISION);
  app.alert(LOOP);
  fire(app.chip(), 'click');
  await settle();
  assert.equal(app.body.dataset.view, 'aether');
  assert.equal(app.asked.length, 1);
  assert.match(app.asked[0], /Bucle de errores/);
});

// --- notes Jarvis leaves by itself -------------------------------------------------------------------

const NOTE = (over = {}) => ({
  alertId: LOOP.id, alertKind: 'execution_loop', ts: T + 5,
  result: { observed: [{ text: 'El comando falló tres veces', refs: ['e1'] }], interpretation: [{ text: 'Probablemente falta una dependencia', refs: [] }], unavailable: [],
    lookups: [{ kind: 'read_file', what: 'x', ok: true, chars: 10 }], autoAction: { action: 'term_write', title: 'Pasar los tests', status: 'ok' } },
  ...over,
});

test('a note from Jarvis is shown on the alert row it is about', async () => {
  const app = await start();
  app.alert(LOOP);
  assert.doesNotMatch(app.rows()[0].textContent, /Jarvis:/);
  app.note(NOTE());
  assert.match(app.rows()[0].textContent, /Bucle de errores: Bash/);
  assert.match(app.rows()[0].textContent, /Jarvis: Probablemente falta una dependencia/);
  app.note(NOTE({ result: { observed: [], interpretation: [] }, error: 'El proveedor devolvió un error' }));
  assert.match(app.rows()[0].textContent, /Jarvis: no pudo analizarlo \(El proveedor devolvió un error\)/);
  app.note({ nope: true });
  app.note(null);
  assert.match(app.rows()[0].textContent, /no pudo analizarlo/, 'malformed notes change nothing');
});

test('AETHER is told when a note arrives and shows what Jarvis saw, looked up and did', async () => {
  const app = await start({ notes: [NOTE()] });
  app.alert(LOOP);
  const [n] = app.aetherNotes();
  assert.equal(n.headline, 'Bucle de errores: Bash');
  assert.deepEqual(n.observed, ['El comando falló tres veces']);
  assert.deepEqual(n.interpretation, ['Probablemente falta una dependencia']);
  assert.equal(n.lookups, 1);
  assert.match(n.auto, /Hizo una acción sin pedirte clic \(correcta\): Pasar los tests/);
  const before = app.notesRefreshed();
  app.note(NOTE({ alertId: 'stalled:x', alertKind: 'stalled_session', ts: T + 9, result: undefined, error: '<b>falló</b>' }));
  assert.equal(app.notesRefreshed(), before + 1);
  const gone = app.aetherNotes().find((x) => x.headline === 'Alerta ya resuelta');
  assert.equal(gone.error, '<b>falló</b>', 'kept as text for the view to write literally');
  app.note({ nope: true });
  assert.equal(app.notesRefreshed(), before + 1, 'a malformed note changes nothing');
});
