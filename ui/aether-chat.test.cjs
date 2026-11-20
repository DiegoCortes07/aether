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

function view({ sessions = [], alerts = [], handlers = {}, speech } = {}) {
  const calls = [];
  const live = { sessions, alerts };
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); const h = handlers[name]; return h ? h(args) : undefined; } } };
  const deps = { speech, el, tauri, getSessions: () => live.sessions, getAlerts: () => live.alerts, reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true, colors: (h) => h };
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
  fire(t.q('ae-scope-x'), 'click'); // the session is in the scene, so its scope lives in the chip (T2); the old note is for sessions outside it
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
test('the chat panel is called AETHER and its thread is the conversation, not a git command', async () => {
  const t = view();
  await t.mount();
  assert.equal(t.q('ae-chat-title').textContent, 'AETHER');
  assert.equal(t.q('ae-thread').attrs['aria-label'], 'Conversación con AETHER');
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

// ---- a conversation that keeps flowing -----------------------------------------------------------------------
// The input is disabled while AETHER answers, which makes a browser drop its focus: the next question must be
// typeable the moment the answer lands, with no click.
function flowView(extra = {}) {
  const calls = [];
  const live = { sessions: [], alerts: [], active: null };
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); const h = (extra.handlers || {})[name]; return h ? h(args) : undefined; } } };
  const deps = { el, tauri, getSessions: () => live.sessions, getAlerts: () => live.alerts, reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true, colors: (h) => h, activeElement: () => live.active };
  const v = AetherUI.create(deps);
  const root = new Node();
  const all = (cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
  return { v, root, calls, live, all, q: (cls) => { const n = all(cls)[0]; assert.ok(n, `missing .${cls}`); return n; },
    named: (n) => calls.filter((c) => c.name === n),
    async mount() { v.mount(root); await settle(); }, chips: () => all('ae-chip-action') };
}

test('when the answer lands the input has the focus again, with no click', async () => {
  const t = flowView();
  await t.mount();
  const input = t.q('ae-input');
  input.value = 'primera pregunta';
  input.focused = false; // the browser dropped it when the field was disabled
  fire(input, 'keydown', { key: 'Enter' });
  await settle();
  assert.equal(input.disabled, false);
  assert.equal(input.focused, true, 'focus is back on the input');
});

test('a conversation of several turns needs no click between them', async () => {
  const t = flowView();
  await t.mount();
  const input = t.q('ae-input');
  for (const q of ['uno', 'dos', 'tres']) {
    assert.equal(input.disabled, false, `ready for "${q}"`);
    input.focused = false;
    input.value = q;
    fire(input, 'keydown', { key: 'Enter' });
    await settle();
    assert.equal(input.focused, true);
  }
  assert.deepEqual(t.named('aether_say').map((c) => c.args.text), ['uno', 'dos', 'tres']);
  assert.equal(t.all('ae-msg').filter((m) => m.dataset.role === 'user').length, 3);
});

test('clicking a chip does not strand the keyboard: after the answer the input has the focus', async () => {
  const t = flowView();
  await t.mount();
  const chip = t.chips()[0];
  chip.focused = true;
  fire(chip, 'click');
  chip.focused = false; // disabled while busy
  const input = t.q('ae-input');
  input.focused = false;
  await settle();
  assert.equal(input.focused, true);
  assert.ok(t.chips().every((b) => !b.disabled));
});

test('a failed turn also gives the keyboard back', async () => {
  const t = flowView({ handlers: { aether_say: () => { throw new Error('sin conexión'); } } });
  await t.mount();
  const input = t.q('ae-input');
  input.value = 'hola'; input.focused = false;
  fire(input, 'keydown', { key: 'Enter' });
  await settle();
  assert.equal(input.focused, true);
  assert.equal(input.disabled, false);
});

test('focus the user moved on purpose is left alone', async () => {
  const t = flowView();
  await t.mount();
  const elsewhere = new Node('input');
  t.live.active = elsewhere; // e.g. a field in the settings drawer
  const input = t.q('ae-input');
  input.value = 'hola'; input.focused = false;
  fire(input, 'keydown', { key: 'Enter' });
  await settle();
  assert.equal(input.focused, false, 'the answer does not steal the focus');
  t.live.active = { tagName: 'BODY' };
  input.value = 'otra'; fire(input, 'keydown', { key: 'Enter' });
  await settle();
  assert.equal(input.focused, true, 'nowhere in particular: the input gets it');
});

test('chips that change while one has the keyboard focus keep the focus on the same suggestion', async () => {
  const t = flowView();
  t.live.sessions = [S({ state: 'active' })];
  await t.mount();
  const diffs = t.chips().find((b) => b.dataset.chip === 'diffs');
  fire(t.q('ae-chips'), 'focusin', { target: diffs });
  t.live.sessions = [S({ state: 'waiting' })];
  t.v.update();
  const again = t.chips().find((b) => b.dataset.chip === 'diffs');
  assert.notEqual(again, diffs, 'the row was rebuilt');
  assert.equal(again.focused, true, 'the keyboard did not fall out of the chips');
});

test('if the focused chip goes away the focus goes to the input, never to nothing', async () => {
  const t = flowView();
  t.live.sessions = [S({ state: 'waiting' })];
  await t.mount();
  const waiting = t.chips().find((b) => b.dataset.chip === 'waiting');
  fire(t.q('ae-chips'), 'focusin', { target: waiting });
  t.q('ae-input').focused = false;
  t.live.sessions = [S({ state: 'idle' })];
  t.v.update();
  assert.ok(!t.chips().some((b) => b.dataset.chip === 'waiting'));
  assert.equal(t.q('ae-input').focused, true);
});

test('leaving the chips forgets which one had the focus', async () => {
  const t = flowView();
  t.live.sessions = [S({ state: 'active' })];
  await t.mount();
  const input = t.q('ae-input');
  input.focused = false;
  const diffs = t.chips().find((b) => b.dataset.chip === 'diffs');
  fire(t.q('ae-chips'), 'focusin', { target: diffs });
  fire(t.q('ae-chips'), 'focusout', { target: diffs });
  t.live.sessions = [S({ state: 'waiting' })];
  t.v.update();
  assert.equal(input.focused, false, 'a chip the user left does not pull the focus back');
  assert.ok(t.chips().every((b) => !b.focused));
});

test('the side panels follow the real height of the header, one line of pills or two', async () => {
  const t = view();
  await t.mount();
  const seen = {};
  t.q('ae-root').style = { setProperty: (k, v) => { seen[k] = v; } };
  t.v.update();
  assert.equal(seen['--ae-head-bottom'], '524px', '12px above + the header (500px in the fake DOM) + 12px of air');
});

test('resizing the window re-measures the header, so the panels never sit under a wrapped strip', async () => {
  const observers = [];
  globalThis.ResizeObserver = class { constructor(cb) { this.cb = cb; this.disconnected = false; observers.push(this); } observe(n) { this.target = n; } disconnect() { this.disconnected = true; } };
  try {
    const t = view();
    await t.mount();
    assert.equal(observers.length, 1, 'the header is observed');
    assert.equal(observers[0].target, t.q('ae-head'));
    const seen = {};
    t.q('ae-root').style = { setProperty: (k, v) => { seen[k] = v; } };
    observers[0].cb();
    assert.equal(seen['--ae-head-bottom'], '524px');
    await t.mount(); // the view is built again on every visit
    assert.equal(observers[0].disconnected, true, 'the old observer is released');
    assert.equal(observers.length, 2);
  } finally { delete globalThis.ResizeObserver; }
});

test('without ResizeObserver the view still mounts', async () => {
  assert.equal(typeof globalThis.ResizeObserver, 'undefined');
  const t = view();
  await t.mount();
  assert.ok(t.q('ae-head'));
});

test('the chips are drawn again every time the view is built, not only the first time', async () => {
  const t = view({ sessions: [S({ state: 'idle' })] });
  await t.mount();
  assert.equal(t.chips().length, 3);
  await t.mount(); // Hilo → AETHER again: the view is built from scratch on every visit
  assert.equal(t.chips().length, 3, 'the new row is not left empty');
  t.v.focusSession({ sessionId: 'sa' });
  await t.mount();
  assert.equal(t.chips()[0].textContent, 'Resumir esta sesión', 'and it still follows the scope after a third visit');
});

test('the composer keeps modified Enter and IME local and sends the full multiline draft', async () => {
  const t = view();
  await t.mount();
  const input = t.q('ae-input');
  assert.equal(input.tag, 'textarea');
  input.value = `first line\n${'wide'.repeat(90)}\nlast line`;
  const draft = input.value;
  for (const extra of [{ shiftKey: true }, { altKey: true }, { ctrlKey: true }, { metaKey: true }, { isComposing: true }]) {
    fire(input, 'keydown', { key: 'Enter', preventDefault() { assert.fail('not the send key'); }, ...extra });
    assert.equal(input.value, draft);
  }
  fire(input, 'keydown', { key: 'Enter' });
  assert.equal(input.value, '');
  assert.equal(t.q('ae-msg').textContent, draft);
});

// ---- a confirmation as a card: what it will do, the text it will send, the quoted data and how to answer ---------
const OK_QUESTION = 'Para esto necesito tu OK: voy a abrir codex en blog y pasarle esta tarea: «Revisa el login.». ¿Lo hago? (responde sí o no)';
const DANGER_QUESTION = '⚠ Esto es peligroso (reescribe main): voy a fusionar la misión en main. Para autorizarlo escribe exactamente AUTORIZO PELIGRO; o «no» para cancelar.';

test('a confirmation draws the action, the prompt with who receives it and the quoted data as separate blocks', async () => {
  const t = view();
  await t.mount();
  const prompt = 'Revisa el login.\n<b>No</b> toques la base de datos.';
  t.v.onEvent({
    type: 'confirm', title: 'Lanzar agente', what: `abrir codex en blog y pasarle esta tarea: «${prompt}»`, danger: [],
    parts: [
      { kind: 'action', text: 'abrir codex en blog' },
      { kind: 'prompt', label: 'Tarea para codex', text: prompt },
      { kind: 'data', label: 'Pantalla de codex', text: '› listo\n$ git status' },
    ],
  });
  const card = t.q('ae-cf');
  assert.equal(card.tag, 'article');
  assert.equal(card.dataset.tone, 'ask');
  assert.match(card.attrs['aria-label'], /confirmación: Lanzar agente/);
  assert.equal(t.q('ae-cf-title').textContent, 'Lanzar agente');
  assert.deepEqual(t.all('ae-cf-action').map((n) => n.textContent), ['abrir codex en blog'], 'the action is a paragraph of its own');
  assert.deepEqual(t.all('ae-cf-block').map((b) => [b.dataset.kind, b.querySelector('.ae-cf-label').textContent]), [['prompt', 'Tarea para codex'], ['data', 'Pantalla de codex']]);
  assert.equal(t.q('ae-cf-prompt').textContent, prompt, 'the prompt is literal text, with its line breaks');
  assert.equal(t.q('ae-cf-prompt').attrs['aria-label'], 'Tarea para codex');
  assert.deepEqual(t.all('ae-cf-row').map((n) => n.textContent), ['› listo', '$ git status'], 'quoted data: one row per line');
  assert.equal(t.all('ae-cf-danger').length, 0);
  assert.equal(t.q('ae-cf-how').textContent, 'Responde sí o no.');

  t.v.onEvent({ type: 'confirm', title: 'Fusionar', what: 'fusionar la misión en main', danger: ['reescribe main'], parts: [{ kind: 'action', text: 'fusionar la misión en main' }], question: DANGER_QUESTION });
  const danger = t.all('ae-cf')[1];
  assert.equal(danger.dataset.tone, 'danger');
  assert.match(danger.attrs['aria-label'], /peligroso: Fusionar/);
  assert.equal(danger.querySelector('.ae-cf-danger').textContent, 'Peligroreescribe main', 'the reasons, under a label in words');
  assert.equal(danger.querySelector('.ae-cf-how').textContent, 'Para autorizarlo escribe exactamente AUTORIZO PELIGRO; o «no» para cancelar.');
  assert.equal(danger.querySelector('.ae-cf-phrase').textContent, 'AUTORIZO PELIGRO');
  assert.equal(walk(danger).filter((n) => n.tag === 'button').length, 0, 'nothing on a dangerous card can approve it');
});

test('the question AETHER says right after its card is shown once, and is still read aloud', async () => {
  const spoken = [];
  class Recognition { constructor() { Recognition.last = this; } start() {} stop() { if (this.onend) this.onend(); } }
  class Utterance { constructor(text) { this.text = text; } }
  const t = view({ speech: { Recognition, synth: { cancel() {}, speak: (u) => spoken.push(u) }, Utterance, lang: 'es-ES' } });
  await t.mount();
  fire(t.q('ae-mic'), 'pointerdown'); // a spoken turn: its final answer is read aloud
  Recognition.last.onresult({ resultIndex: 0, results: [Object.assign([{ transcript: 'lanza codex en blog' }], { isFinal: true })] });
  Recognition.last.stop();
  await settle();
  t.v.onEvent({ type: 'confirm', title: 'Lanzar agente', what: 'abrir codex en blog', danger: [], question: OK_QUESTION });
  t.v.onEvent({ type: 'say', text: 'Voy a necesitar tu permiso.', final: false });
  t.v.onEvent({ type: 'say', text: OK_QUESTION, final: true });
  assert.equal(t.all('ae-cf').length, 1);
  assert.equal(t.all('ae-ans').length, 0, 'the card already says it: no second copy as the reply');
  assert.deepEqual(t.v.state().thread.map((m) => m.kind), ['', 'confirm', 'note']);
  assert.deepEqual(spoken.map((u) => u.text), [OK_QUESTION.replace(/[«»]/g, ' ')], 'folded in the chat, not in the voice');
  assert.equal(AetherUI.exchanges(t.v.state().thread).at(-1).status, '?', 'the turn still reads as waiting for an answer');
});

test('a say that is not the question of the card is shown as before, and the fold does not outlive its question', async () => {
  const t = view();
  await t.mount();
  const answers = () => t.all('ae-ans-lead').map((n) => n.textContent);
  t.v.onEvent({ type: 'confirm', what: 'abrir codex en blog', danger: [], question: OK_QUESTION });
  t.v.onEvent({ type: 'say', text: 'No pude preguntarlo: la terminal ya no existe.', final: true });
  assert.deepEqual(answers(), ['No pude preguntarlo: la terminal ya no existe.']);
  t.v.onEvent({ type: 'say', text: OK_QUESTION, final: true });
  assert.equal(answers().length, 2, 'another final text ended the fold');

  t.v.onEvent({ type: 'confirm', what: 'abrir codex en blog', danger: [], question: OK_QUESTION });
  const input = t.q('ae-input');
  input.value = 'no';
  fire(input, 'keydown', { key: 'Enter' }); await settle();
  t.v.onEvent({ type: 'say', text: OK_QUESTION, final: true });
  assert.equal(answers().length, 3, 'a new message of the user ended it');

  t.v.onEvent({ type: 'confirm', what: 'abrir codex en blog', danger: [], question: OK_QUESTION });
  t.v.onEvent({ type: 'cleared' });
  t.v.onEvent({ type: 'say', text: OK_QUESTION, final: true });
  assert.deepEqual(answers(), [OK_QUESTION], 'and so did forgetting the conversation');
});
