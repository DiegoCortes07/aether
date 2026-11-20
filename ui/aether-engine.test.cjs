const { test } = require('node:test');
const assert = require('node:assert/strict');
const Settings = require('./aether-settings.js');
const AetherUI = require('./aether.js');

// The engine AETHER's own answers come from: a selector in the settings drawer, a plain sentence saying who answers
// now, a small label in the header, and a visible line whenever the answer came from the other engine.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.type = ''; this.placeholder = '';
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
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((n) => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0, width: 800, height: 500 }; }
  focus() { this.focused = true; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return this.attrs[k]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return this; }
  querySelectorAll(sel) {
    const matches = (n) => sel.startsWith('.') && (n.className || '').split(' ').includes(sel.slice(1));
    return this.children.flatMap((n) => [...(matches(n) ? [n] : []), ...n.querySelectorAll(sel)]);
  }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
}
const walk = (n) => [n, ...n.children.flatMap(walk)];
const withClass = (root, cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
const fire = (n, name) => (n.handlers[name] || []).map((fn) => fn({ target: n, currentTarget: n, preventDefault() {}, stopPropagation() {} }));
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise((r) => setImmediate(r)); };
const el = (tag, cls, text) => { const n = new Node(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

const INFO = { engine: 'auto', fallback: true, effective: 'deepseek', deepseekReady: true };

function settings({ info = INFO, handlers = {} } = {}) {
  const calls = [];
  let cur = { ...info };
  const defaults = {
    jarvis_settings_get: () => ({ enabled: false }), action_audit: () => [], memory_projects: () => [], deepseek_key_status: () => cur.deepseekReady,
    deepseek_key_set: () => { cur = { ...cur, deepseekReady: true, effective: cur.engine === 'agy' ? 'agy' : 'deepseek' }; return null; },
    get_deepseek_balance: () => null,
    aether_engine_get: () => cur,
    aether_engine_set: ({ engine, fallback }) => (cur = { ...cur, engine, fallback, effective: engine === 'auto' ? (cur.deepseekReady ? 'deepseek' : 'agy') : engine }),
  };
  const call = async (name, args) => { calls.push({ name, args }); return (handlers[name] || defaults[name] || (() => null))(args); };
  const s = Settings.create({ el, call, getNotes: () => [] });
  return {
    s, calls, named: (n) => calls.filter((c) => c.name === n),
    pick: () => withClass(s.node, 'ae-engine-pick')[0], fb: () => withClass(s.node, 'ae-engine-fallback')[0], line: () => withClass(s.node, 'ae-engine-status')[0],
    async open() { s.toggle(true); await settle(); },
  };
}

test('opening the drawer reads the engine and shows the choice, the fallback and who answers now', async () => {
  const t = settings({ info: { engine: 'agy', fallback: false, effective: 'agy', deepseekReady: true } });
  await t.open();
  assert.equal(t.named('aether_engine_get').length, 1);
  assert.equal(t.pick().value, 'agy');
  assert.equal(t.fb().checked, false);
  assert.match(t.line().textContent, /Ahora responde: AGY/);
  assert.match(t.s.node.textContent, /Motor de AETHER/);
});

test('the selector preserves the five legacy choices and adds two explicit key-billed APIs', async () => {
  const t = settings();
  await t.open();
  const options = t.pick().children;
  assert.deepEqual(options.map((o) => o.value), ['auto', 'deepseek', 'agy', 'claude', 'openai', 'anthropic-api', 'openai-api']);
  for (const option of options.slice(5)) assert.match(option.textContent, /facturación por clave API/);
  assert.equal(t.named('aether_engine_set').length, 0, 'opening never selects an API');
  t.pick().value = 'openai-api';
  fire(t.pick(), 'change');
  await settle();
  assert.deepEqual(t.named('aether_engine_set')[0].args, { engine: 'openai-api', fallback: true });
  assert.match(t.s.node.textContent, /se envía al motor que elijas/);
});

test('choosing an engine saves it together with the fallback and shows the answer from Rust', async () => {
  const t = settings();
  await t.open();
  t.pick().value = 'agy';
  fire(t.pick(), 'change');
  await settle();
  assert.deepEqual(t.named('aether_engine_set')[0].args, { engine: 'agy', fallback: true });
  assert.match(t.line().textContent, /Ahora responde: AGY/);
});

test('turning the fallback off saves the engine as it is', async () => {
  const t = settings();
  await t.open();
  t.fb().checked = false;
  fire(t.fb(), 'change');
  await settle();
  assert.deepEqual(t.named('aether_engine_set')[0].args, { engine: 'auto', fallback: false });
});

test('DeepSeek without a key says so, and what happens with and without the fallback', async () => {
  const t = settings({ info: { engine: 'deepseek', fallback: true, effective: 'deepseek', deepseekReady: false } });
  await t.open();
  assert.match(t.line().textContent, /DeepSeek no tiene clave guardada/);
  assert.match(t.line().textContent, /responde AGY/);
  const off = settings({ info: { engine: 'deepseek', fallback: false, effective: 'deepseek', deepseekReady: false } });
  await off.open();
  assert.match(off.line().textContent, /DeepSeek no tiene clave guardada/);
  assert.doesNotMatch(off.line().textContent, /responde AGY/);
});

test('a failed save says so and shows what Rust has', async () => {
  const t = settings({ handlers: { aether_engine_set: () => { throw new Error('Motor desconocido'); } } });
  await t.open();
  t.pick().value = 'agy';
  fire(t.pick(), 'change');
  await settle();
  assert.match(t.line().textContent, /No se pudo guardar: Motor desconocido/);
  assert.equal(t.pick().value, 'auto', 'the selector goes back to the saved choice');
});

test('an older backend without the command leaves the section out of the way', async () => {
  const t = settings({ handlers: { aether_engine_get: () => { throw new Error('unknown command'); } } });
  await t.open();
  assert.match(t.line().textContent, /No disponible en esta versión/);
  assert.equal(t.pick().disabled, true);
  assert.equal(t.fb().disabled, true);
});

test('saving the DeepSeek key refreshes who answers', async () => {
  const t = settings({ info: { engine: 'auto', fallback: true, effective: 'agy', deepseekReady: false } });
  await t.open();
  const before = t.named('aether_engine_get').length;
  withClass(t.s.node, 'ae-ds-key')[0].value = 'sk-abc';
  fire(withClass(t.s.node, 'ae-ds-save')[0], 'click');
  await settle();
  assert.ok(t.named('aether_engine_get').length > before);
  assert.match(t.line().textContent, /Ahora responde: DeepSeek/);
});

test('the audit log names an engine change in plain words', () => {
  assert.equal(Settings.AUDIT_ACTION.engine_settings, 'Cambio de motor de AETHER');
});

test('the engine name and the hop notice are plain sentences', () => {
  assert.equal(Settings.engineName('deepseek'), 'DeepSeek');
  assert.equal(Settings.engineName('agy'), 'AGY');
  assert.equal(Settings.hopNotice({ engine: 'agy', fellBackFrom: 'deepseek', reason: 'Sin saldo en DeepSeek.' }), 'DeepSeek no respondió (Sin saldo en DeepSeek.). Respondió AGY.');
  assert.equal(Settings.hopNotice({ engine: 'agy', fellBackFrom: 'deepseek' }), 'DeepSeek no respondió. Respondió AGY.');
  assert.equal(Settings.hopNotice({ engine: 'deepseek' }), '', 'no hop, no notice');
  assert.equal(Settings.hopNotice({ engine: 'agy', fellBackFrom: 'x' }), '', 'an unknown engine says nothing');
  assert.equal(Settings.engineName('claude'), 'Claude Code');
  assert.equal(Settings.engineName('openai'), 'OpenAI (Codex)');
  assert.equal(Settings.hopNotice({ engine: 'deepseek', fellBackFrom: 'claude', reason: 'Claude Code informó un error' }), 'Claude Code no respondió (Claude Code informó un error). Respondió DeepSeek.');
  assert.equal(Settings.hopNotice({ engine: 'agy', fellBackFrom: 'openai' }), 'OpenAI (Codex) no respondió. Respondió AGY.');
  assert.equal(Settings.engineLine({ engine: 'claude', effective: 'claude', fallback: true }), 'Ahora responde: Claude Code.');
});

// ---- the view -------------------------------------------------------------------------------------------------
async function mounted() {
  const deps = { el, tauri: { core: { invoke: async () => undefined } }, getSessions: () => [], getAlerts: () => [], reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true };
  const v = AetherUI.create(deps);
  const root = new Node();
  v.mount(root);
  await settle();
  return { v, root };
}

test('the header names the engine only after the first answer, and follows a change', async () => {
  const t = await mounted();
  const label = () => withClass(t.root, 'ae-engine')[0];
  assert.ok(label(), 'the label exists');
  assert.equal(label().hidden, true);
  t.v.onEvent({ type: 'engine', engine: 'deepseek' });
  assert.equal(label().hidden, false);
  assert.equal(label().textContent, 'Motor: DeepSeek');
  t.v.onEvent({ type: 'engine', engine: 'agy', fellBackFrom: 'deepseek', reason: 'Sin saldo.' });
  assert.equal(label().textContent, 'Motor: AGY (respaldo)');
});

test('a hop leaves a line in the conversation with the reason; a steady engine leaves none', async () => {
  const t = await mounted();
  const lines = () => walk(t.root).map((n) => n.textContent).filter((x) => /no respondió/.test(x));
  t.v.onEvent({ type: 'engine', engine: 'deepseek' });
  assert.equal(lines().length, 0);
  t.v.onEvent({ type: 'engine', engine: 'agy', fellBackFrom: 'deepseek', reason: 'Sin saldo.' });
  assert.ok(lines().some((x) => x.includes('DeepSeek no respondió (Sin saldo.). Respondió AGY.')));
});

test('an engine event with an unknown engine is ignored', async () => {
  const t = await mounted();
  t.v.onEvent({ type: 'engine', engine: '<img onerror=x>' });
  assert.equal(withClass(t.root, 'ae-engine')[0].hidden, true);
});

test('an engine id the window does not know never reaches the selector', async () => {
  const t = settings({ info: { engine: 'weird', fallback: true, effective: 'agy', deepseekReady: false } });
  await t.open();
  assert.equal(t.pick().value, '', 'the selector keeps its empty initial value');
  assert.doesNotMatch(t.line().textContent, /weird/);
});
