const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const AetherUI = require('./aether.js');

// The cabin chat (odd/tasks/aether-cabin-chat.md, T1): the chat is an always-visible right panel, an intermediate
// `say` is never drawn as the answer, a busy turn shows one pending card, and a final answer is a readable card.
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
  contains(n) { return walk(this).includes(n); }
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
const S = (over = {}) => ({ id: 'a', sessionId: 'sa', label: 'alpha', agent: 'claude', hue: '#e57', source: '', state: 'active', project: 'alpha', parent: null, ...over });

function view({ sessions = [], handlers = {} } = {}) {
  const calls = [];
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); const h = handlers[name]; return h ? h(args) : undefined; } } };
  const deps = { el, tauri, getSessions: () => sessions, getAlerts: () => [], reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true, colors: (h) => h };
  const v = AetherUI.create(deps);
  const root = new Node();
  const all = (cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
  return {
    v, root, calls, all, named: (n) => calls.filter((c) => c.name === n),
    q: (cls) => { const n = all(cls)[0]; assert.ok(n, `missing .${cls}`); return n; },
    async mount() { v.mount(root); await settle(); },
    async type(text) { const i = all('ae-input')[0]; i.value = text; fire(i, 'keydown', { key: 'Enter' }); await settle(); },
  };
}
const occurrences = (haystack, needle) => haystack.split(needle).length - 1;

// ---- S2: the chat is a panel that is always there ----------------------------------------------------------------
test('the chat is a visible right panel from the first paint, with its header, thread and composer inside', async () => {
  const t = view({ sessions: [S(), S({ id: 'b', sessionId: 'sb', label: 'beta' })] });
  await t.mount();
  const chat = t.q('ae-chat');
  assert.equal(chat.tag, 'aside');
  assert.equal(chat.hidden, false, 'not a drawer that starts closed');
  assert.equal(chat.attrs['aria-label'], 'Chat con AETHER');
  assert.equal(t.q('ae-chat-title').textContent, 'AETHER');
  assert.equal(t.q('ae-scope-chip').textContent, '→ todos · 2 agentes', 'the scope area says who the chat talks about');
  assert.equal(t.q('ae-scope-chip').dataset.scope, 'all');
  const inChat = (cls) => assert.ok(chat.contains(t.q(cls)), `.${cls} lives in the chat panel`);
  for (const cls of ['ae-chat-head', 'ae-thread', 'ae-scope', 'ae-quick', 'ae-bar', 'ae-chips', 'ae-input', 'ae-send']) inChat(cls);
  const kids = chat.children.map((n) => n.className.split(' ')[0]);
  assert.ok(kids.indexOf('ae-chat-head') < kids.indexOf('ae-thread') && kids.indexOf('ae-thread') < kids.indexOf('ae-dock'), `header, thread, composer: ${kids}`);
  assert.ok(chat.className.split(' ').includes('ae-log'), 'the chat is the panel that used to be the hidden log, now open');
  assert.ok(!t.all('ae-headbtn').some((b) => b.textContent === 'Historial'), 'no Historial button: the conversation is already there');
});

test('the scope chip counts the agents of the scene, singular and plural', async () => {
  const one = view({ sessions: [S()] });
  await one.mount();
  assert.equal(one.q('ae-scope-chip').textContent, '→ todos · 1 agente');
  const none = view();
  await none.mount();
  assert.equal(none.q('ae-scope-chip').textContent, '→ todos · 0 agentes');
});

test('settings take the chat\'s place while open and the chat comes back when they close: they never overlap', async () => {
  const t = view();
  await t.mount();
  const gear = t.all('ae-headbtn').find((b) => b.textContent === 'Ajustes');
  fire(gear, 'click'); await settle();
  assert.equal(t.q('ae-drawer').hidden, false);
  assert.equal(t.q('ae-chat').hidden, true);
  fire(gear, 'click');
  assert.equal(t.q('ae-drawer').hidden, true);
  assert.equal(t.q('ae-chat').hidden, false);
});

test('the universe re-centres in the width the party and the chat leave free', async () => {
  Node.prototype.getContext = () => new Proxy({}, { get: () => () => ({ addColorStop() {}, width: 1 }), set: () => true });
  try {
    const t = view({ sessions: [S()] });
    await t.mount();
    t.q('ae-party').getBoundingClientRect = () => ({ left: 16, right: 288, width: 272 });
    t.q('ae-chat').getBoundingClientRect = () => ({ left: 540, right: 1000, width: 460 });
    t.v.update();
    assert.deepEqual(t.v.state().focus, { x0: 288 - 0 + 8, x1: 540 - 0 - 8 });
  } finally { delete Node.prototype.getContext; }
});

test('the composer keeps its parts in order: scope, quick answers, bar, chips', async () => {
  const t = view();
  await t.mount();
  const kids = t.q('ae-dock').children.map((n) => n.className.split(' ')[0]);
  assert.deepEqual(kids.filter((k) => ['ae-scope', 'ae-quick', 'ae-bar', 'ae-chips'].includes(k)), ['ae-scope', 'ae-quick', 'ae-bar', 'ae-chips']);
});

// ---- S1: what arrives on the way is not the answer ---------------------------------------------------------------
test('while a turn is busy, intermediate text is a folded step and the turn shows one pending card', async () => {
  let release;
  const t = view({ handlers: { aether_say: () => new Promise((r) => { release = r; }) } });
  await t.mount();
  await t.type('mira los tests');
  t.v.onEvent({ type: 'say', text: 'Voy a mirar los datos del repo.', final: false });
  t.v.onEvent({ type: 'tool', tool: 'read_file', ok: true, summary: 'README.md' });
  t.v.onEvent({ type: 'tool', tool: 'list_dir', ok: true, summary: 'ui/' });
  assert.equal(t.all('ae-ans').length, 0, 'no answer card yet');
  assert.equal(t.all('ae-sub').length, 0, 'and no bubble over the scene');
  const pending = t.all('ae-pending-turn');
  assert.equal(pending.length, 1, 'one pending card, however many steps arrive');
  assert.equal(pending[0].attrs['aria-busy'], 'true');
  assert.equal(t.q('ae-pend-title').textContent, 'AETHER está investigando · 3 pasos');
  assert.deepEqual(t.all('ae-pend-step').map((n) => n.textContent), ['✓ ui/'], 'only the latest tool line');
  assert.equal(t.q('ae-pend-note').textContent, 'La respuesta aparece completa cuando termine.');
  assert.equal(t.all('ae-skel').length, 1, 'a placeholder skeleton');
  assert.ok(!pending[0].textContent.includes('Voy a mirar'), 'the intermediate text is not in the card');
  const steps = t.q('ae-steps');
  assert.equal(steps.open, false, 'steps stay folded while busy');
  assert.equal(steps.children[0].textContent, '3 pasos');
  assert.ok(steps.contains(walk(t.root).find((n) => n.textContent === 'Voy a mirar los datos del repo.' && n.dataset.role === 'aether')), 'the note is kept inside the folded steps');
  release(); await settle();
});

test('the final answer appears once, complete, and the pending card goes away', async () => {
  let release;
  const t = view({ handlers: { aether_say: () => new Promise((r) => { release = r; }) } });
  await t.mount();
  await t.type('mira los tests');
  t.v.onEvent({ type: 'say', text: 'Déjame mirar.', final: false });
  t.v.onEvent({ type: 'tool', tool: 'read_file', ok: true, summary: 'README.md' });
  const answer = 'Los tests pasan.\n\n- 12 de 12 verdes';
  t.v.onEvent({ type: 'say', text: answer, final: true });
  assert.equal(t.all('ae-pending-turn').length, 0, 'the answer replaces the card as soon as it arrives');
  assert.equal(t.all('ae-ans').length, 1);
  release(); await settle();
  assert.equal(t.all('ae-ans').length, 1, 'still once after the turn ends');
  assert.equal(occurrences(t.q('ae-thread').textContent, 'Los tests pasan.'), 1, 'the text exists once in the whole chat');
  assert.equal(t.q('ae-steps').open, false);
  assert.equal(t.q('ae-steps').children[0].textContent, '2 pasos');
});

test('a turn that fails shows its error and no pending card', async () => {
  const t = view({ handlers: { aether_say: () => { throw { message: 'Sigo con lo anterior' }; } } });
  await t.mount();
  await t.type('hola');
  assert.equal(t.all('ae-pending-turn').length, 0);
  assert.ok(t.all('ae-tool-bad').some((m) => m.textContent === 'Sigo con lo anterior'));
});

test('an idle chat has no pending card', async () => {
  const t = view({ handlers: { aether_history: () => [{ role: 'user', text: 'hola' }, { role: 'aether', text: 'Hola.' }] } });
  await t.mount();
  assert.equal(t.all('ae-pending-turn').length, 0);
  assert.equal(t.all('ae-ans').length, 1, 'the restored answer is a card too');
});

test('the stylesheet only animates the skeleton when motion is allowed', () => {
  const css = fs.readFileSync('ui/style.css', 'utf8');
  const base = /^\.ae-skel i\s*\{([^}]*)\}/m.exec(css)?.[1] || '';
  assert.ok(base, 'the skeleton has a static style');
  assert.doesNotMatch(base, /animation/);
  const motion = /@media \(prefers-reduced-motion: no-preference\)\s*\{[^@]*\.ae-skel i[^}]*animation/m.test(css);
  assert.ok(motion, 'the shimmer lives inside prefers-reduced-motion: no-preference');
});

// ---- S3: answerBlocks, the pure reading of an answer -------------------------------------------------------------
const kinds = (spans) => spans.map((s) => [s.kind, s.text]);

test('answerBlocks: the first paragraph is the lead and the next ones are paragraphs', () => {
  const b = AetherUI.answerBlocks('Hay dos agentes.\n\nUno espera.\nOtro trabaja.');
  assert.deepEqual(b.map((x) => x.type), ['lead', 'p']);
  assert.deepEqual(kinds(b[0].inline), [['text', 'Hay dos agentes.']]);
  assert.deepEqual(kinds(b[1].inline), [['text', 'Uno espera. Otro trabaja.']], 'lines of one paragraph join');
});

test('answerBlocks: lines starting with - * or • become one list', () => {
  const b = AetherUI.answerBlocks('Resumen:\n- uno\n* dos\n• tres\n\nFin.');
  assert.deepEqual(b.map((x) => x.type), ['lead', 'list', 'p']);
  assert.deepEqual(b[1].items.map((i) => i[0].text), ['uno', 'dos', 'tres']);
});

test('answerBlocks: `code` and **bold** are spans, everything else stays text', () => {
  const [lead] = AetherUI.answerBlocks('Corre `npm test` y mira **el resumen** ahora.');
  assert.deepEqual(kinds(lead.inline), [['text', 'Corre '], ['code', 'npm test'], ['text', ' y mira '], ['bold', 'el resumen'], ['text', ' ahora.']]);
  const [open] = AetherUI.answerBlocks('Sin cerrar `esto y **esto');
  assert.deepEqual(kinds(open.inline), [['text', 'Sin cerrar `esto y **esto']]);
});

test('answerBlocks: glyph markers make the three labelled sections', () => {
  const b = AetherUI.answerBlocks('Todo va bien.\n\n● Observado\n- claude escribió 2 archivos\n- pasó 12 pruebas\n\n◐ Interpretación\nEl trabajo avanza.\n\n○ No se sabe\n- cuánto falta');
  assert.deepEqual(b.map((x) => x.type), ['lead', 'section', 'section', 'section']);
  assert.deepEqual(b.slice(1).map((x) => [x.key, x.glyph, x.title]), [['observed', '●', 'Observado'], ['interp', '◐', 'Interpretación'], ['unknown', '○', 'No se sabe']]);
  assert.deepEqual(b[1].blocks.map((x) => x.type), ['list']);
  assert.equal(b[1].blocks[0].items.length, 2);
  assert.deepEqual(b[2].blocks.map((x) => x.type), ['p']);
  assert.deepEqual(b[3].blocks[0].items.map((i) => i[0].text), ['cuánto falta']);
});

test('answerBlocks: the words Observado:, Interpretación: and No se sabe: open the same sections', () => {
  const b = AetherUI.answerBlocks('Observado: codex espera.\nInterpretación: falta tu respuesta.\nNo se sabe: cuánto tardará.');
  assert.deepEqual(b.map((x) => [x.type, x.key]), [['section', 'observed'], ['section', 'interp'], ['section', 'unknown']]);
  assert.deepEqual(b.map((x) => x.blocks[0].type), ['p', 'p', 'p'], 'one statement is a paragraph, not a one-item list');
  assert.deepEqual(kinds(b[0].blocks[0].inline), [['text', 'codex espera.']], 'the label is not repeated in the text');
  const g = AetherUI.answerBlocks('● Observado: a\n● b\n◐ c');
  assert.deepEqual(g.map((x) => [x.key, x.blocks[0].type]), [['observed', 'list'], ['interp', 'p']], 'consecutive lines of one marker are one list');
});

test('answerBlocks: markup in the answer stays literal text and nothing else is invented', () => {
  const b = AetherUI.answerBlocks('<img src=x onerror=alert(1)> y <b>no</b>');
  assert.deepEqual(kinds(b[0].inline), [['text', '<img src=x onerror=alert(1)> y <b>no</b>']]);
  for (const empty of ['', '   \n\n ', null, undefined, 42]) assert.deepEqual(AetherUI.answerBlocks(empty), []);
  assert.deepEqual(AetherUI.answerBlocks('a\r\n\r\nb').map((x) => x.type), ['lead', 'p'], 'windows line endings read the same');
});

test('the answer card shows meta, a lead, a list, code, bold and the labelled sections, as created nodes only', async () => {
  const t = view();
  await t.mount();
  await t.type('estado');
  t.v.onEvent({ type: 'say', text: 'Hay **un** agente en `ui/`.\n\n- primero\n- segundo\n\n● Observado\n- vi <img src=x onerror=alert(1)>\n\n◐ Interpretación\nTodo bien.\n\n○ No se sabe\n- cuánto falta', final: true });
  const card = t.q('ae-ans');
  assert.equal(card.tag, 'article');
  assert.equal(card.attrs['aria-label'], 'Respuesta de AETHER');
  assert.equal(t.q('ae-ans-who').textContent, '◈ AETHER');
  assert.match(t.q('ae-ans-hash').textContent, /^[0-9a-f]{7}$/);
  assert.equal(t.q('ae-ans-lead').tag, 'p');
  assert.equal(t.q('ae-ans-lead').textContent, 'Hay un agente en ui/.');
  assert.equal(walk(card).find((n) => n.tag === 'strong').textContent, 'un');
  assert.equal(walk(card).find((n) => n.tag === 'code').textContent, 'ui/');
  assert.deepEqual(t.all('ae-ans-sec').map((n) => n.dataset.key), ['observed', 'interp', 'unknown']);
  assert.deepEqual(t.all('ae-ans-sec').map((n) => n.children[0].textContent), ['●Observado', '◐Interpretación', '○No se sabe']);
  assert.equal(walk(card).filter((n) => n.tag === 'li').length, 4, 'the two list items and the two section items');
  assert.ok(card.textContent.includes('<img src=x onerror=alert(1)>'), 'markup is shown as text');
  assert.ok(!walk(card).some((n) => n.tag === 'img'), 'and never becomes an element');
});
