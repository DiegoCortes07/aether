const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const AetherUI = require('./aether.js');
const Render = require('./aether-render.js');

// Chat and radar polish: a root agent that finishes a task is celebrated in the chat and on the radar, a question that
// Rust has let expire stops asking, a question can be answered without opening the chat, and the chat has room to read.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.placeholder = '';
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
  querySelectorAll(selector) {
    const matches = (n) => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap((n) => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = (n) => [n, ...n.children.flatMap(walk)];
const fire = (node, name, extra = {}) => (node.handlers[name] || []).map((fn) => fn({ target: node, currentTarget: node, preventDefault() {}, stopPropagation() {}, ...extra }));
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise((r) => setImmediate(r)); };
const el = (tag, cls, text) => { const n = new Node(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
const S = (over = {}) => ({ id: 'a', sessionId: 'sa', label: 'alpha', agent: 'claude', hue: '#e57', source: '', state: 'idle', project: 'alpha', parent: null, ...over });

function view({ sessions = [], handlers = {} } = {}) {
  const calls = [], timers = [], clock = { t: 5000 };
  const live = { sessions };
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); const h = handlers[name]; return h ? h(args) : undefined; } } };
  const deps = {
    el, tauri, getSessions: () => live.sessions, getAlerts: () => [], reducedMotion: () => true, now: () => clock.t, raf() {}, visible: () => true, colors: (h) => h,
    setTimeout: (fn, ms) => { timers.push({ fn, ms }); return timers.length; }, clearTimeout: (id) => { if (timers[id - 1]) timers[id - 1].fn = null; },
  };
  const v = AetherUI.create(deps);
  const root = new Node();
  const all = (cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
  return {
    v, root, calls, live, timers, clock, all, named: (n) => calls.filter((c) => c.name === n),
    q: (cls) => { const n = all(cls)[0]; assert.ok(n, `missing .${cls}`); return n; },
    async mount() { v.mount(root); await settle(); },
    expire() { for (const t of timers.splice(0)) if (t.fn) t.fn(); },
  };
}

// ---- 3: a root agent that finishes a task --------------------------------------------------------------------
test('a root agent finishing a task gets its own card in the chat, not a plain line', async () => {
  const t = view({ sessions: [S({ project: 'blog', model: 'opus' })] });
  await t.mount();
  t.v.taskDone({ sessionId: 'sa', ts: 1700000000000 });
  const card = t.q('ae-done');
  assert.equal(card.tag, 'article');
  assert.match(card.attrs['aria-label'], /terminó/i);
  assert.match(card.textContent, /alpha/);
  assert.match(card.textContent, /terminó/i);
  assert.match(card.textContent, /blog/);
  const last = t.v.state().thread.at(-1);
  assert.equal(last.kind, 'done');
  assert.equal(last.role, 'aether');
});

test('a sub-agent, or a session the radar does not show, never gets the card', async () => {
  const t = view({ sessions: [S(), S({ id: 'b', sessionId: 'sb', parent: 'a', label: 'sub' })] });
  await t.mount();
  t.v.taskDone({ sessionId: 'sb' });
  t.v.taskDone({ sessionId: 'nobody' });
  t.v.taskDone({});
  assert.equal(t.all('ae-done').length, 0);
  assert.equal(t.v.state().thread.length, 0);
});

test('the done card is not the answer of a running turn: the pending card stays', () => {
  const thread = [{ id: 1, role: 'user', text: 'hola' }, { id: 2, role: 'aether', text: 'alpha terminó', kind: 'done' }];
  const [turn] = AetherUI.exchanges(thread);
  assert.equal(turn.reply, '', 'it does not count as the reply');
  assert.equal(turn.status, '…');
  assert.equal(turn.parts.length, 1);
  assert.equal(turn.steps, 0);
});

test('the done card offers the console of that agent', async () => {
  const t = view({ sessions: [S()] });
  await t.mount();
  t.v.taskDone({ sessionId: 'sa' });
  const open = t.q('ae-done-open');
  assert.equal(open.tag, 'button');
  fire(open, 'click');
  assert.equal(t.v.state().selected, 'a');
});

test('the radar marks the finished root: a burst, then a badge for a while, then nothing', () => {
  const texts = (t, doneAt, over = {}) => {
    const out = [];
    const state = {};
    const ctx = new Proxy(state, { set(o, k, v) { o[k] = v; return true; }, get(o, k) { if (k in o) return o[k]; if (k === 'getTransform') return () => ({ a: 1 }); if (k === 'measureText') return () => ({ width: 30 }); if (k === 'fillText') return (s) => out.push(s); return () => ({ addColorStop() {} }); } });
    const scene = Render.buildScene([S({ state: 'idle' })], []);
    if (doneAt != null) scene.bodies[0].doneAt = doneAt;
    Render.drawFrame(ctx, 900, 600, t, scene, { state: 'reposo' }, { still: false, ...over });
    return out;
  };
  assert.ok(texts(10.5, 10).includes('✓ tarea terminada'), 'the burst names it');
  assert.ok(texts(30, 10).includes('✓'), 'the badge stays after the burst');
  assert.ok(!texts(30, 10).includes('✓ tarea terminada'), 'the burst is over');
  assert.ok(!texts(400, 10).includes('✓'), 'and the badge goes with time');
  assert.ok(!texts(10.5).includes('✓') && !texts(10.5).includes('✓ tarea terminada'), 'a body that did not finish has none');
  assert.ok(texts(10.5, 10, { still: true }).includes('✓'), 'reduced motion keeps the static badge');
});

test('the scene keeps what taskDone marked across refreshes and drops it when the agent works again', async () => {
  const t = view({ sessions: [S()] });
  await t.mount();
  t.v.taskDone({ sessionId: 'sa' });
  t.v.update();
  assert.ok(Number.isFinite(t.v.state().scene.bodies[0].doneAt), 'still marked after a refresh');
  t.live.sessions = [S({ state: 'active' })];
  t.v.update();
  assert.ok(Number.isFinite(t.v.state().scene.bodies[0].doneAt), 'a refresh right after the finish still reads as working: grace');
  t.clock.t += 5000;
  t.v.update();
  assert.equal(t.v.state().scene.bodies[0].doneAt, undefined, 'working again: no longer "done"');
});

test('a root agent that only paused gets one quiet status row, rewritten in place: no card, no radar mark, never the reply', async () => {
  const t = view({ sessions: [S()] });
  await t.mount();
  t.v.taskPaused({ sessionId: 'sa', subagents: 2, processes: 0 });
  const row = t.q('ae-paused');
  assert.notEqual(row.tag, 'article', 'a status line, not a card');
  assert.equal(t.q('ae-paused-text').textContent, 'alpha en pausa · espera 2 subagentes');
  assert.equal(t.q('ae-paused-gl').attrs['aria-hidden'], 'true', 'the pause mark is decoration: the words say it');
  assert.equal(t.all('ae-done').length, 0);
  assert.equal(t.v.state().scene.bodies[0].doneAt, undefined, 'the radar does not mark it as finished');
  const first = t.v.state().thread.at(-1);
  assert.deepEqual([first.role, first.kind, first.text], ['aether', 'paused', 'alpha en pausa · espera 2 subagentes']);

  t.v.taskPaused({ sessionId: 'sa', subagents: 1, processes: 2 });
  assert.equal(t.all('ae-paused').length, 1, 'the same row, updated');
  assert.equal(t.v.state().thread.length, 1);
  assert.equal(t.q('ae-paused-text').textContent, 'alpha en pausa · espera 1 subagente y 2 procesos en segundo plano');
  t.v.taskPaused({ sessionId: 'sa', subagents: 0, processes: 1 });
  assert.equal(t.q('ae-paused-text').textContent, 'alpha en pausa · espera 1 proceso en segundo plano');
  assert.equal(t.v.state().thread.at(-1).text, 'alpha en pausa · espera 1 proceso en segundo plano');
  t.v.taskPaused({ sessionId: 'nobody', subagents: 1, processes: 0 });
  assert.equal(t.v.state().thread.length, 1, 'a session the radar does not show gets no row');

  const [turn] = AetherUI.exchanges([{ id: 1, role: 'user', text: 'hola' }, { id: 2, role: 'aether', text: 'alpha en pausa', kind: 'paused' }]);
  assert.deepEqual([turn.reply, turn.status, turn.parts.length, turn.steps], ['', '…', 1, 0], 'news in the thread, not the answer of the turn');
});

// ---- 4: a question that expires, and a question answered from anywhere --------------------------------------
test('a confirmation without parts or question keeps its thread message, its Sí/No row and its expiry', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', what: 'borrar la carpeta', danger: [], expiresAt: Date.now() + 60000 });
  const asked = t.v.state().thread.at(-1);
  assert.deepEqual([asked.role, asked.kind, asked.text], ['aether', 'confirm', '¿borrar la carpeta?']);
  assert.deepEqual(t.all('ae-cf-action').map((n) => n.textContent), ['borrar la carpeta'], 'the card says what it would do, in one paragraph');
  assert.equal(t.all('ae-cf-block').length, 0);
  assert.equal(t.q('ae-quick').hidden, false);
  assert.deepEqual(t.all('ae-chip').map((c) => c.textContent), ['Sí', 'No']);
  assert.equal(t.v.state().confirming, true);
  assert.equal(t.timers.filter((x) => x.fn && x.ms > 0 && x.ms <= 60000).length, 1, 'one timer for its expiry');
  t.v.onEvent({ type: 'say', text: 'Para esto necesito tu OK: voy a borrar la carpeta. ¿Lo hago? (responde sí o no)', final: true });
  assert.equal(t.all('ae-ans').length, 1, 'without a question on the event, what AETHER says next is shown');

  const d = view();
  await d.mount();
  d.v.onEvent({ type: 'confirm', what: 'git push --force', danger: ['red'] });
  const dangerous = d.v.state().thread.at(-1);
  assert.deepEqual([dangerous.kind, dangerous.text], ['confirm-danger', '⚠ git push --force']);
  assert.equal(d.q('ae-quick').hidden, true, 'no Sí for something dangerous');
  assert.equal(d.timers.filter((x) => x.fn).length, 0, 'no deadline given, no timer');
});

test('a question stops asking when Rust lets it expire', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', what: 'borrar la carpeta', danger: [], expiresAt: Date.now() + 60000 });
  assert.equal(t.q('ae-quick').hidden, false);
  assert.ok(t.timers.some((x) => x.fn && x.ms > 0 && x.ms <= 60000), 'a timer was set for the expiry');
  t.expire();
  assert.equal(t.q('ae-quick').hidden, true, 'no Sí/No left to press');
  assert.equal(t.q('ae-chips').hidden, false, 'the suggestions are back');
  assert.equal(t.v.state().confirming, false);
  assert.match(t.v.state().thread.at(-1).text, /caduc/i, 'and the chat says so once');
});

test('answering a question cancels its expiry; a question without a deadline sets no timer', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', what: 'x', danger: [], expiresAt: Date.now() + 60000 });
  fire(t.all('ae-chip')[0], 'click'); await settle();
  assert.equal(t.timers.filter((x) => x.fn).length, 0, 'the timer is gone once answered');
  const n = t.v.state().thread.length;
  t.expire();
  assert.equal(t.v.state().thread.length, n, 'nothing is said about an expiry that did not happen');
  t.v.onEvent({ type: 'confirm', what: 'y', danger: [] });
  assert.equal(t.timers.filter((x) => x.fn).length, 0);
});

test('a new question replaces the expiry of the old one', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', what: 'a', danger: [], expiresAt: Date.now() + 1000 });
  t.v.onEvent({ type: 'confirm', what: 'b', danger: [], expiresAt: Date.now() + 60000 });
  assert.equal(t.timers.filter((x) => x.fn).length, 1, 'only the newest deadline counts');
});

test('answer() sends the words even when the AETHER view is not mounted, and shows them in the chat', async () => {
  const t = view();
  await t.v.answer('sí');
  assert.equal(t.named('aether_say')[0].args.text, 'sí');
  assert.equal(t.named('aether_say')[0].args.voice, undefined, 'typed, never voice');
  assert.equal(t.v.state().thread.find((m) => m.role === 'user').text, 'sí');
  assert.equal(t.v.state().busy, false);
});

// ---- 2: the chat has room -----------------------------------------------------------------------------------------
test('the chat column is wider than it was, and the settings drawer that replaces it matches', () => {
  const css = fs.readFileSync(require.resolve('./style.css'), 'utf8');
  const chat = /\.ae-chat \{[^}]*width: ([^;]+);/.exec(css);
  const drawer = /\.ae-drawer \{[^}]*width: ([^;]+);/.exec(css);
  assert.ok(chat && drawer);
  assert.equal(chat[1], drawer[1], 'one width for both, so the universe does not jump when they swap');
  assert.doesNotMatch(chat[1], /min\(464px/);
  assert.match(chat[1], /vw/, 'it grows with the window');
});
