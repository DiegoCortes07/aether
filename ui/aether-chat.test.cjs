const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const AetherUI = require('./aether.js');

// Unit 4: AETHER's chat as a copilot conversation. Action chips under the input, a send button, and the
// look of the bubbles. The persona itself is pinned in src-tauri/src/aether/tests.rs.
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

function view({ sessions = [], alerts = [], handlers = {} } = {}) {
  const calls = [];
  const live = { sessions, alerts };
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); const h = handlers[name]; return h ? h(args) : undefined; } } };
  const deps = { el, tauri, getSessions: () => live.sessions, getAlerts: () => live.alerts, reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true, colors: (h) => h };
  const v = AetherUI.create(deps);
  const root = new Node();
  const all = (cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
  return {
    v, root, calls, live, all, named: (n) => calls.filter((c) => c.name === n),
    q: (cls) => { const n = all(cls)[0]; assert.ok(n, `missing .${cls}`); return n; },
    async mount() { v.mount(root); await settle(); },
    chips: () => all('ae-chip-action'),
  };
}

// ---- which chips, in what order ---------------------------------------------------------------------------
test('the base chips are the three the copilot offers when nothing else is going on', () => {
  const chips = AetherUI.chipSpecs({ summary: { total: 0, waiting: 0, failed: 0, alerts: 0 }, session: null });
  assert.deepEqual(chips.map((c) => c.label), ['Ver diffs recientes', '¿Cómo van las cuotas?', 'Comprobar tests']);
  for (const c of chips) {
    assert.ok(c.text.length > 10 && c.text.length < 300, c.label);
    assert.ok(c.key && typeof c.key === 'string');
  }
  assert.equal(new Set(chips.map((c) => c.key)).size, chips.length, 'keys are unique');
});

test('what is going on in the scene adds the chip that matters first', () => {
  const waiting = AetherUI.chipSpecs({ summary: { total: 2, waiting: 1, failed: 0, alerts: 0 }, session: null });
  assert.equal(waiting[0].label, '¿Quién me necesita?');
  const failed = AetherUI.chipSpecs({ summary: { total: 2, waiting: 0, failed: 1, alerts: 0 }, session: null });
  assert.equal(failed[0].label, '¿Qué falló?');
  const alerts = AetherUI.chipSpecs({ summary: { total: 2, waiting: 0, failed: 0, alerts: 2 }, session: null });
  assert.equal(alerts[0].label, 'Revisar alertas');
  const scoped = AetherUI.chipSpecs({ summary: { total: 2, waiting: 0, failed: 0, alerts: 0 }, session: { sessionId: 'sx' } });
  assert.equal(scoped[0].label, 'Resumir esta sesión');
  const everything = AetherUI.chipSpecs({ summary: { total: 9, waiting: 2, failed: 2, alerts: 2 }, session: { sessionId: 'sx' } });
  assert.ok(everything.length <= 5, 'never a wall of chips');
  assert.ok(everything.some((c) => c.label === 'Ver diffs recientes'), 'the base chips still make it when there is room');
});

test('garbage in the scene never breaks the chips', () => {
  for (const bad of [undefined, null, {}, { summary: null }, { summary: { waiting: 'x', alerts: NaN } }]) {
    const chips = AetherUI.chipSpecs(bad);
    assert.deepEqual(chips.map((c) => c.label).slice(-3), ['Ver diffs recientes', '¿Cómo van las cuotas?', 'Comprobar tests']);
  }
});

// ---- in the view ---------------------------------------------------------------------------------------------
test('the chips sit under the input, as buttons that say what they will ask', async () => {
  const t = view();
  await t.mount();
  const dock = t.q('ae-dock');
  const kids = dock.children.map((n) => n.className.split(' ')[0]);
  assert.ok(kids.indexOf('ae-chips') > kids.indexOf('ae-bar'), `chips come after the input bar: ${kids}`);
  assert.equal(t.chips().length, 3);
  for (const b of t.chips()) {
    assert.equal(b.tag, 'button');
    assert.equal(b.type, 'button', 'never a submit button');
    assert.ok(b.textContent.length > 3);
  }
  assert.equal(t.q('ae-chips').attrs['aria-label'], 'Sugerencias para AETHER');
});

test('clicking a chip sends its question as if the user had typed it', async () => {
  const t = view();
  await t.mount();
  const quotas = t.chips().find((b) => b.textContent === '¿Cómo van las cuotas?');
  fire(quotas, 'click'); await settle();
  const said = t.named('aether_say');
  assert.equal(said.length, 1);
  assert.match(said[0].args.text, /cuotas/i);
  assert.ok(!('voice' in said[0].args), 'a chip is typed text, never voice');
  assert.ok(t.all('ae-msg').some((m) => m.dataset.role === 'user' && /cuotas/i.test(m.textContent)), 'the question shows in the conversation');
});

test('chips wait while AETHER is answering', async () => {
  let release;
  const gate = new Promise((r) => { release = r; });
  const t = view({ handlers: { aether_say: () => gate } });
  await t.mount();
  fire(t.chips()[0], 'click'); await settle();
  assert.ok(t.chips().every((b) => b.disabled), 'disabled while busy');
  assert.equal(t.named('aether_say').length, 1);
  fire(t.chips()[1], 'click'); await settle();
  assert.equal(t.named('aether_say').length, 1, 'a second click while busy sends nothing');
  release(); await settle();
  assert.ok(t.chips().every((b) => !b.disabled), 'usable again');
});

test('the chips follow the scene: someone waiting for you puts that chip first', async () => {
  const t = view({ sessions: [S({ state: 'active' })] });
  await t.mount();
  assert.equal(t.chips()[0].textContent, 'Ver diffs recientes');
  t.live.sessions = [S({ state: 'waiting' })];
  t.v.update();
  assert.equal(t.chips()[0].textContent, '¿Quién me necesita?');
  t.live.sessions = [S({ state: 'idle' })];
  t.v.update();
  assert.equal(t.chips()[0].textContent, 'Ver diffs recientes');
});

test('asking about one session offers to summarise that session, and leaving the scope takes it away', async () => {
  const t = view({ sessions: [S()] });
  await t.mount();
  t.v.focusSession({ sessionId: 'sa' });
  assert.equal(t.chips()[0].textContent, 'Resumir esta sesión');
  fire(t.chips()[0], 'click'); await settle();
  assert.equal(t.named('aether_say')[0].args.sessionId, 'sa', 'the chip is scoped like a typed question');
  fire(t.q('ae-scope-clear'), 'click');
  assert.notEqual(t.chips()[0].textContent, 'Resumir esta sesión');
});

test('while AETHER waits for a yes or a no, no chip can be mistaken for the answer', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', what: 'borrar la carpeta', danger: [] });
  assert.equal(t.q('ae-chips').hidden, true, 'hidden while a confirmation is open');
  t.v.onEvent({ type: 'confirm', what: 'algo peligroso', danger: ['x'] });
  assert.equal(t.q('ae-chips').hidden, true, 'also for a dangerous one, which has no quick buttons');
  t.v.onEvent({ type: 'state', state: 'actuando' });
  assert.equal(t.q('ae-chips').hidden, false, 'the user answered: the turn is working');
});

test('the answer the user types also brings the chips back', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', what: 'algo peligroso', danger: ['x'] });
  assert.equal(t.q('ae-chips').hidden, true);
  const input = t.q('ae-input');
  input.value = 'no';
  fire(input, 'keydown', { key: 'Enter' }); await settle();
  assert.equal(t.q('ae-chips').hidden, false);
  t.v.onEvent({ type: 'confirm', what: 'otra', danger: ['x'] });
  t.v.onEvent({ type: 'cleared' });
  assert.equal(t.q('ae-chips').hidden, false, 'forgetting the conversation drops the question');
});

// ---- the send button ---------------------------------------------------------------------------------------
test('there is a send button, which sends what is typed and is off while busy', async () => {
  const t = view();
  await t.mount();
  const send = t.q('ae-send');
  assert.equal(send.tag, 'button');
  assert.equal(send.attrs['aria-label'], 'Enviar mensaje');
  t.q('ae-input').value = 'hola AETHER';
  fire(send, 'click'); await settle();
  assert.equal(t.named('aether_say')[0].args.text, 'hola AETHER');
  fire(send, 'click'); await settle();
  assert.equal(t.named('aether_say').length, 1, 'an empty field sends nothing');
});

// ---- the look ---------------------------------------------------------------------------------------------------
test('the conversation panel is called what it is, not a git command', async () => {
  const t = view();
  await t.mount();
  assert.equal(t.q('ae-log-title').textContent, 'Conversación');
});

test('the stylesheet gives each side its own bubble and avatar, roomy text, and joins the pending bar to the input', () => {
  const css = fs.readFileSync('ui/style.css', 'utf8');
  const block = (selector) => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\"=]/g, (c) => `\\${c}`);
    return new RegExp(`^${escaped}\\s*\\{([^}]*)\\}`, 'm').exec(css)?.[1] || '';
  };
  assert.match(block('.ae-msg[data-role="user"]'), /border-radius/);
  assert.match(block('.ae-msg[data-role="aether"]'), /border-radius/);
  assert.match(block('.ae-msg[data-role="user"]::before'), /content:/, 'the user avatar');
  assert.match(block('.ae-msg[data-role="aether"]::before'), /content:/, 'the AETHER avatar');
  assert.notEqual(block('.ae-msg[data-role="user"]::before'), block('.ae-msg[data-role="aether"]::before'), 'two different avatars');
  assert.match(block('.ae-msg[data-role="aether"]'), /line-height:\s*1\.[5-9]/, 'comfortable line height');
  assert.match(block('.ae-chip-action'), /border-radius:\s*999px/);
  assert.match(css, /\.ae-pending:not\(\[hidden\]\)\s*\+\s*\.ae-bar\s*\{[^}]*border-top-(left|right)-radius:\s*0/, 'the input continues the pending bar');
  assert.match(block('.ae-send'), /border-radius/);
});

test('the chips are right from the first paint, not only after the next update', async () => {
  const t = view({ sessions: [S({ state: 'waiting' })] });
  await t.mount();
  assert.equal(t.chips()[0].textContent, '¿Quién me necesita?');
  const scoped = view({ sessions: [S()], alerts: [{ id: 'x', kind: 'loop', sessions: ['sa'] }] });
  await scoped.mount();
  assert.equal(scoped.chips()[0].textContent, 'Revisar alertas');
});
