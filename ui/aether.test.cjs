const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const AetherUI = require('./aether.js');

// --- a minimal DOM, enough to drive the view through its input, its events and the shell ------------------------
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.placeholder = '';
    this.style = { setProperty() {} };
    const self = this;
    this.classList = {
      add(...c) { self.className = [...new Set([...self.className.split(' ').filter(Boolean), ...c])].join(' '); },
      remove(...c) { self.className = self.className.split(' ').filter(x => x && !c.includes(x)).join(' '); },
      toggle(c, on) { on ? this.add(c) : this.remove(c); },
      contains(c) { return self.className.split(' ').includes(c); },
    };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0; this.width = 0; this.height = 0;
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
  getBoundingClientRect() { return { top: 0, width: 800, height: 500 }; }
  focus() { this.focused = true; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return this; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = n => [n, ...n.children.flatMap(walk)];
const fire = (node, name, extra = {}) => (node.handlers[name] || []).map(fn => fn({ target: node, currentTarget: node, preventDefault() {}, stopPropagation() {}, ...extra }));
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise(r => setImmediate(r)); };
const el = (tag, cls, text) => { const n = new Node(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

// A 2D context that records what is drawn and accepts anything.
function recorder() {
  const calls = [];
  const grad = { addColorStop() {} };
  const ctx = new Proxy({}, {
    get(_, name) {
      if (name === 'calls') return calls;
      if (name === 'createRadialGradient' || name === 'createLinearGradient') return (...a) => { calls.push([name, ...a]); return grad; };
      if (name === 'measureText') return (text) => ({ width: String(text).length * 6 });
      return (...a) => { calls.push([name, ...a]); };
    },
    set() { return true; },
  });
  return ctx;
}

const S = (over = {}) => ({ id: 'a', sessionId: 'sa', label: 'alpha', agent: 'claude', hue: '#e57', source: '', state: 'active', project: 'alpha', parent: null, ...over });

// ------------------------------------------------------------------------------------------------------------------
test('the scene groups sub-agents under their agent, links bodies of one project and puts alerts on the right body', () => {
  const scene = AetherUI.buildScene([
    S({ id: 'a', sessionId: 'sa', project: 'alpha' }),
    S({ id: 'a.1', sessionId: 'sa1', parent: 'a', state: 'active' }),
    S({ id: 'a.1.1', sessionId: 'sa11', parent: 'a.1', state: 'idle' }),
    S({ id: 'b', sessionId: 'sb', agent: 'codex', project: 'alpha', state: 'waiting' }),
    S({ id: 'c', sessionId: 'sc', agent: 'agy', project: 'beta', state: 'failed' }),
  ], [
    { id: 'loop:sa1', kind: 'execution_loop', sessions: ['sa1'] },
    { id: 'collision:x', kind: 'file_collision', sessions: ['sb', 'sc'] },
    { id: 'ghost', kind: 'stalled_session', sessions: ['nobody'] },
    null, { kind: 'x' },
  ]);
  assert.deepEqual(scene.bodies.map(b => b.id), ['a', 'b', 'c']);
  assert.deepEqual(scene.bodies[0].subs.map(s => s.id), ['a.1']);
  assert.deepEqual(scene.links, [{ project: 'alpha', a: 'a', b: 'b' }]);
  assert.deepEqual(scene.alerts.map(a => [a.id, a.bodyId]), [['loop:sa1', 'a'], ['collision:x', 'b'], ['ghost', null]]);
  assert.deepEqual(scene.summary, { total: 3, active: 1, waiting: 1, failed: 1, alerts: 3 });
  assert.deepEqual(AetherUI.buildScene(null, undefined).bodies, []);
});

test('bodies keep stable, distinct places inside the universe, and the busier an agent the closer it is to the entity', () => {
  const sessions = Array.from({ length: 12 }, (_, i) => S({ id: `s${i}`, sessionId: `x${i}`, state: ['active', 'waiting', 'idle', 'finished'][i % 4] }));
  const scene = AetherUI.buildScene(sessions, []);
  const a = AetherUI.layout(scene, 900, 600, 10, false), b = AetherUI.layout(scene, 900, 600, 10, false);
  assert.deepEqual([...a.pos], [...b.pos], 'same time, same places');
  const moved = AetherUI.layout(scene, 900, 600, 40, false);
  assert.notDeepEqual(moved.pos.get('s0'), a.pos.get('s0'));
  const still = [AetherUI.layout(scene, 900, 600, 1, true), AetherUI.layout(scene, 900, 600, 99, true)];
  assert.deepEqual([...still[0].pos], [...still[1].pos], 'reduced motion: nothing drifts');
  const dist = (id) => Math.hypot(a.pos.get(id).x - a.cx, (a.pos.get(id).y - a.cy) / 0.82);
  assert.ok(dist('s0') < dist('s1') && dist('s1') < dist('s2') && dist('s2') < dist('s3'), 'active < waiting < idle < finished');
  for (const [id, p] of a.pos) {
    assert.ok(p.x > 0 && p.x < 900 && p.y > 0 && p.y < 600, `${id} is inside the canvas`);
  }
  const keys = new Set([...a.pos.values()].map(p => `${Math.round(p.x / 6)}:${Math.round(p.y / 6)}`));
  assert.equal(keys.size, 12, 'no two bodies sit on top of each other');
});

test('an open alert makes a calm entity attentive but never hides what it is really doing', () => {
  const calm = AetherUI.buildScene([S()], []), alert = AetherUI.buildScene([S()], [{ id: 'x', kind: 'k', sessions: ['sa'] }]);
  assert.equal(AetherUI.effectiveState('reposo', calm), 'reposo');
  assert.equal(AetherUI.effectiveState('reposo', alert), 'atento');
  assert.equal(AetherUI.effectiveState('pensando', alert), 'pensando');
  assert.equal(AetherUI.effectiveState('peligro', alert), 'peligro');
  assert.equal(AetherUI.effectiveState('nonsense', calm), 'reposo');
  for (const st of Object.keys(AetherUI.LOOK)) assert.ok(AetherUI.STATE_LABEL[st], `${st} has words, not only colour`);
});

test('every entity state draws without errors, with and without motion, with no agents or many', () => {
  const many = AetherUI.buildScene(Array.from({ length: 40 }, (_, i) => S({ id: `s${i}`, sessionId: `x${i}`, project: `p${i % 5}`, state: ['active', 'waiting', 'idle', 'finished', 'failed'][i % 5] })), [{ id: 'z', kind: 'k', sessions: ['x3'] }]);
  const empty = AetherUI.buildScene([], []);
  for (const state of Object.keys(AetherUI.LOOK)) for (const scene of [many, empty]) for (const still of [false, true]) {
    const ctx = recorder();
    AetherUI.drawFrame(ctx, 900, 600, 12.5, scene, { state, target: 's2', boost: 0.1 }, { still });
    assert.ok(ctx.calls.length > 20, `${state}: something was drawn`);
  }
  const ctx = recorder();
  AetherUI.drawFrame(ctx, 900, 600, 1, many, { state: 'actuando', target: null }, { still: true, colors: (h) => h });
  const threads = ctx.calls.filter(c => c[0] === 'quadraticCurveTo');
  assert.equal(threads.length, 40, 'every body is tied to the entity by one thread of light');
  const labels = ctx.calls.filter(c => c[0] === 'fillText').map(c => c[1]);
  assert.equal(labels.filter(l => l === 'alpha').length, 40, 'every body carries its name');
  assert.ok(labels.every(l => l.length <= 18), 'labels are cut to fit');
});

// ------------------------------------------------------------------------------------------------------------------
function view({ sessions = [], alerts = [], handlers = {}, reduced = false, visible = () => true, speech } = {}) {
  const calls = [];
  const rafs = [];
  const tauri = { core: { invoke: async (name, args) => { calls.push({ name, args }); const h = handlers[name]; return h ? h(args) : undefined; } } };
  const deps = { speech, el, tauri, getSessions: () => sessions, getAlerts: () => alerts, reducedMotion: () => reduced, now: () => 5000, raf: fn => rafs.push(fn), visible, colors: h => h };
  const v = AetherUI.create(deps);
  const root = new Node();
  return {
    v, root, calls, rafs, named: n => calls.filter(c => c.name === n),
    async mount() { v.mount(root); await settle(); },
    q: cls => { const n = walk(root).find(x => (x.className || '').split(' ').includes(cls)); assert.ok(n, `missing .${cls}`); return n; },
    all: cls => walk(root).filter(x => (x.className || '').split(' ').includes(cls)),
    async type(text) { const i = walk(root).find(x => (x.className || '').split(' ').includes('ae-input')); i.value = text; fire(i, 'keydown', { key: 'Enter' }); await settle(); },
  };
}

test('the screen opens with the entity, a text bar, a stop control and a mic that says plainly when voice is not available', async () => {
  const t = view({ sessions: [S(), S({ id: 'b', sessionId: 'sb', state: 'waiting' })], alerts: [{ id: 'x', kind: 'k', sessions: ['sa'] }] });
  await t.mount();
  assert.ok(t.q('ae-canvas'));
  assert.equal(t.q('ae-input').placeholder, 'Dime qué necesitas…');
  assert.equal(t.q('ae-stop').textContent, 'Parar todo');
  assert.equal(t.q('ae-mic').disabled, true);
  assert.match(t.q('ae-mic').attrs.title, /no ofrece reconocimiento de voz aquí/);
  assert.equal(t.q('ae-summary').textContent, '2 agentes · 1 trabajando · 1 esperándote · 1 alerta');
  assert.equal(t.q('ae-status').textContent, 'Atenta a una alerta');
  assert.equal(t.q('ae-root').dataset.state, 'atento');
  assert.equal(t.q('ae-input').focused, true);
  const empty = view();
  await empty.mount();
  assert.equal(empty.q('ae-summary').textContent, 'Aún no veo ningún agente.');
  assert.equal(empty.q('ae-status').textContent, 'En calma');
});

test('typing a sentence and pressing Enter sends it as is, shows it, and locks the bar until AETHER is done', async () => {
  let release;
  const gate = new Promise(r => { release = r; });
  const t = view({ handlers: { aether_say: () => gate } });
  await t.mount();
  await t.type('  dile a Claude que pase los tests  ');
  assert.deepEqual(t.named('aether_say')[0].args, { text: 'dile a Claude que pase los tests' });
  assert.equal(t.q('ae-input').value, '');
  assert.equal(t.q('ae-input').disabled, true);
  assert.equal(t.q('ae-input').placeholder, 'AETHER está en ello…');
  const msgs = t.all('ae-msg');
  assert.deepEqual(msgs.map(m => [m.dataset.role, m.textContent]), [['user', 'dile a Claude que pase los tests']]);
  await t.type('otra cosa mientras tanto');
  assert.equal(t.named('aether_say').length, 1, 'one turn at a time');
  release();
  await settle();
  assert.equal(t.q('ae-input').disabled, false);
  assert.equal(t.q('ae-root').dataset.state, 'reposo');
  await t.type('   ');
  assert.equal(t.named('aether_say').length, 1, 'empty input sends nothing');
});

test('outside reads are counted visibly per turn, never as tool totals or raw paths', async () => {
  const t = view(); await t.mount(); await t.type('primera consulta');
  t.v.onEvent({ type: 'outsideRead', count: 2 });
  t.v.onEvent({ type: 'outsideRead', count: 1 });
  assert.deepEqual(t.all('ae-outside-read').map(n => n.textContent), ['leyó 3 archivos fuera de tus proyectos']);
  await t.type('segunda consulta');
  t.v.onEvent({ type: 'outsideRead', count: 1 });
  for (const count of ['2', -1, 0, 1.5, '<img>']) t.v.onEvent({ type: 'outsideRead', count });
  assert.deepEqual(t.all('ae-outside-read').map(n => n.textContent), ['leyó 3 archivos fuera de tus proyectos', 'leyó 1 archivo fuera de tus proyectos']);
  t.v.onEvent({ type: 'cleared' }); assert.equal(t.all('ae-outside-read').length, 0);
});

test('what AETHER says, does and asks arrives as events and is written as literal text', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'state', state: 'pensando' });
  assert.equal(t.q('ae-status').textContent, 'Pensando…');
  t.v.onEvent({ type: 'say', text: 'Déjame mirar.', final: false });
  t.v.onEvent({ type: 'tool', tool: 'read_file', ok: true, summary: 'proyecto › README.md' });
  t.v.onEvent({ type: 'tool', tool: 'term_write', ok: false, summary: 'La terminal ya no existe' });
  t.v.onEvent({ type: 'say', text: '<img src=x onerror=alert(1)> Todo en orden.', final: true });
  // what came on the way are steps; only the final text is the answer, drawn as a card
  const msgs = t.all('ae-msg').map(m => [m.dataset.role, m.className.replace('ae-msg ', ''), m.textContent]);
  assert.deepEqual(msgs, [
    ['aether', 'ae-note', 'Déjame mirar.'],
    ['aether', 'ae-tool', '✓ proyecto › README.md'],
    ['aether', 'ae-tool-bad', '✕ La terminal ya no existe'],
  ]);
  assert.equal(t.q('ae-ans-lead').textContent, '<img src=x onerror=alert(1)> Todo en orden.');
  assert.equal(t.all('ae-sub').length, 0, 'the answer lives in the chat, not in a bubble over the scene');
  t.v.onEvent({ type: 'say', text: '' });
  t.v.onEvent(null); t.v.onEvent({ type: 'what' }); t.v.onEvent('x');
  assert.equal(t.all('ae-msg').length + t.all('ae-ans').length, 4);
  t.v.onEvent({ type: 'cleared' });
  assert.equal(t.all('ae-msg').length + t.all('ae-ans').length, 0);
});

test('a question gets quick Sí/No shortcuts that just type the answer; a dangerous one gets none', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'confirm', title: 'Mensaje', what: 'escribir en gentle-shell: «pasa los tests»', danger: [], expiresAt: 1 });
  assert.equal(t.v.state().thread.at(-1).text, '¿escribir en gentle-shell: «pasa los tests»?');
  assert.equal(t.q('ae-cf-action').textContent, 'escribir en gentle-shell: «pasa los tests»', 'drawn as a card that says what it would do');
  const chips = t.all('ae-chip');
  assert.deepEqual(chips.map(c => c.textContent), ['Sí', 'No']);
  fire(chips[0], 'click'); await settle();
  assert.deepEqual(t.named('aether_say')[0].args, { text: 'sí' }, 'the shortcut is the same words the user could type');
  assert.equal(t.q('ae-quick').hidden, true);
  t.v.onEvent({ type: 'confirm', title: 'Peligro', what: 'git push --force', danger: ['red'], expiresAt: 1 });
  assert.equal(t.q('ae-quick').hidden, true, 'no shortcut for something that needs the exact phrase');
  assert.equal(t.all('ae-cf').filter(c => c.dataset.tone === 'danger').length, 1);
  assert.equal(t.v.state().thread.at(-1).text, '⚠ git push --force');
  assert.equal(t.all('ae-cf-action').at(-1).textContent, 'git push --force');
});

test('a failed turn is reported and unlocks the bar; "Parar todo" stops it and says so', async () => {
  const t = view({ handlers: { aether_say: () => { throw { code: 'busy', message: 'Sigo con lo anterior' }; } } });
  await t.mount();
  await t.type('hola');
  assert.ok(t.all('ae-tool-bad').some(m => m.textContent === 'Sigo con lo anterior'));
  assert.equal(t.q('ae-input').disabled, false);
  fire(t.q('ae-stop'), 'click'); await settle();
  assert.equal(t.named('aether_stop').length, 1);
  assert.equal(t.q('ae-status').textContent, 'Parada');
  assert.equal(t.q('ae-root').dataset.state, 'parado');
  assert.match(t.all('ae-msg').at(-1).textContent, /apagué mi autonomía/);
});

test('the conversation is restored when the screen opens, once', async () => {
  const turns = [{ role: 'user', text: 'hola' }, { role: 'aether', text: 'Hola, soy AETHER.' }];
  const t = view({ handlers: { aether_history: () => turns } });
  await t.mount();
  assert.deepEqual(t.all('ae-msg').map(m => [m.dataset.role, m.textContent]), [['user', 'hola']]);
  assert.equal(t.q('ae-ans-lead').textContent, 'Hola, soy AETHER.', 'the restored answer is a card in the chat');
  await t.mount();
  assert.equal(t.named('aether_history').length, 1);
});

test('the animation loop runs while visible, ends when another view takes over, and never starts under reduced motion', async () => {
  let shown = true;
  const t = view({ sessions: [S()], visible: () => shown });
  await t.mount();
  assert.equal(t.rafs.length, 1);
  t.rafs.shift()();
  assert.equal(t.rafs.length, 1, 'next frame is requested');
  shown = false;
  t.rafs.shift()();
  assert.equal(t.rafs.length, 0, 'hidden: the loop stops by itself');
  const quiet = view({ sessions: [S()], reduced: true });
  await quiet.mount();
  assert.equal(quiet.rafs.length, 0);
  quiet.v.update(); quiet.v.tick();
  assert.equal(quiet.rafs.length, 0);
});

// --- voice: push to talk and spoken answers ------------------------------------------------------------------------
class FakeRecognition {
  static last = null;
  constructor() { FakeRecognition.last = this; this.started = false; this.stopped = false; }
  start() { this.started = true; }
  stop() { this.stopped = true; this.onend && this.onend(); }
  say(text, final = true) { this.onresult({ resultIndex: 0, results: [Object.assign([{ transcript: text }], { isFinal: final })] }); }
  fail(error) { this.onerror({ error }); this.onend && this.onend(); }
}
function voiceView(extra = {}) {
  const spoken = [];
  const synth = { cancels: 0, cancel() { this.cancels++; }, getVoices: () => [{ lang: 'en-US' }, { lang: 'es-CL', name: 'Voz' }], speak: (u) => spoken.push(u) };
  class Utterance { constructor(text) { this.text = text; } }
  const t = view({ ...extra, speech: { Recognition: FakeRecognition, synth, Utterance, lang: 'es-ES' } });
  return Object.assign(t, { spoken, synth });
}

test('with recognition available the mic is enabled; a spoken sentence goes to AETHER marked as voice', async () => {
  const t = voiceView();
  await t.mount();
  assert.equal(t.q('ae-mic').disabled, false);
  assert.match(t.q('ae-mic').attrs.title, /Pulsar para hablar/);
  fire(t.q('ae-mic'), 'pointerdown');
  const rec = FakeRecognition.last;
  assert.ok(rec.started);
  assert.equal(rec.lang, 'es-ES');
  assert.equal(rec.interimResults, true);
  assert.equal(t.q('ae-mic').classList.contains('on'), true);
  assert.equal(t.q('ae-root').dataset.mic, 'on');
  assert.equal(t.q('ae-status').textContent, 'Escuchando');
  rec.say('dile a Claude', false);
  assert.equal(t.q('ae-input').value, 'dile a Claude', 'the words show up as they are heard');
  rec.say('dile a Claude que pase los tests', true);
  rec.stop();
  await settle();
  assert.deepEqual(t.named('aether_say')[0].args, { text: 'dile a Claude que pase los tests', voice: true });
  assert.equal(t.q('ae-mic').classList.contains('on'), false);
  assert.equal(t.all('ae-msg')[0].textContent, 'dile a Claude que pase los tests', 'what was understood is written down');
});

test('typed sentences carry no voice flag, and tapping the mic twice starts and ends listening', async () => {
  const t = voiceView();
  await t.mount();
  await t.type('hola');
  assert.deepEqual(t.named('aether_say')[0].args, { text: 'hola' });
  fire(t.q('ae-mic'), 'pointerdown'); fire(t.q('ae-mic'), 'pointerup');
  const rec = FakeRecognition.last;
  assert.equal(rec.stopped, false, 'a quick tap keeps listening');
  fire(t.q('ae-mic'), 'pointerdown');
  assert.equal(rec.stopped, true, 'the second tap ends it');
  await settle();
  assert.equal(t.named('aether_say').length, 1, 'nothing heard, nothing sent');
  fire(t.q('ae-mic'), 'keydown', { key: ' ' });
  assert.ok(FakeRecognition.last.started, 'the keyboard works too');
});

test('pressing Enter while the microphone is on ends the listening and sends the words as voice, never as typed', async () => {
  const t = voiceView();
  await t.mount();
  fire(t.q('ae-mic'), 'pointerdown');
  FakeRecognition.last.say('dile a Claude que sí', true);
  await t.type('dile a Claude que sí');
  assert.equal(FakeRecognition.last.stopped, true, 'Enter stopped the recognition');
  await settle();
  assert.deepEqual(t.named('aether_say').map(c => c.args), [{ text: 'dile a Claude que sí', voice: true }], 'sent once, marked as voice');
});

test('microphone problems are said plainly and never send anything', async () => {
  const t = voiceView();
  await t.mount();
  for (const [code, words] of [['not-allowed', /No tengo permiso/], ['no-speech', /No te oí/], ['network', /necesitó internet/], ['audio-capture', /No encuentro un micrófono/], ['weird', /falló/]]) {
    fire(t.q('ae-mic'), 'pointerdown');
    FakeRecognition.last.fail(code);
    assert.match(t.all('ae-tool-bad').at(-1).textContent, words, code);
  }
  fire(t.q('ae-mic'), 'pointerdown');
  FakeRecognition.last.fail('aborted');
  assert.equal(t.all('ae-tool-bad').length, 5, 'an abort is not an error');
  assert.equal(t.named('aether_say').length, 0);
});

test('only an answer to a spoken question is read aloud, "Silenciar voz" and "Parar todo" cut it, and typing cancels it', async () => {
  const t = voiceView();
  await t.mount();
  t.v.onEvent({ type: 'say', text: 'Respuesta escrita', final: true });
  assert.equal(t.spoken.length, 0, 'a typed turn is answered in silence');
  fire(t.q('ae-mic'), 'pointerdown');
  FakeRecognition.last.say('hola'); FakeRecognition.last.stop();
  await settle();
  t.v.onEvent({ type: 'say', text: '⚠ Esto «es» una respuesta', final: true });
  assert.equal(t.spoken.length, 1);
  assert.equal(t.spoken[0].text, '  Esto  es  una respuesta');
  assert.equal(t.spoken[0].lang, 'es-ES');
  assert.equal(t.spoken[0].voice.lang, 'es-CL', 'a Spanish voice is chosen when there is one');
  t.v.onEvent({ type: 'say', text: 'Estado parcial', final: false });
  assert.equal(t.spoken.length, 1, 'status lines are not spoken');
  t.spoken[0].onstart();
  assert.equal(t.q('ae-status').textContent, 'Hablando');
  t.spoken[0].onend();
  assert.equal(t.q('ae-status').textContent, 'En calma');
  fire(t.q('ae-mute'), 'click');
  assert.equal(t.q('ae-mute').textContent, 'Activar voz');
  const before = t.synth.cancels;
  t.v.onEvent({ type: 'say', text: 'Otra', final: true });
  assert.equal(t.spoken.length, 1, 'muted');
  fire(t.q('ae-mute'), 'click');
  fire(t.q('ae-stop'), 'click'); await settle();
  assert.ok(t.synth.cancels > before, 'stopping everything also silences the voice');
});

test('without recognition nothing pretends to listen, and the mute control is hidden when there is no voice either', async () => {
  const t = view();
  await t.mount();
  assert.equal(t.q('ae-mic').disabled, true);
  assert.equal(t.q('ae-mute').hidden, true);
  fire(t.q('ae-mic'), 'pointerdown');
  assert.equal(t.q('ae-root').dataset.mic, 'off');
});

// --- inside the real shell ----------------------------------------------------------------------------------------
async function shell(events = []) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'hud', 'minimap', 'assistant', 'assistant-pop'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = []; const calls = [];
  const viewButtons = ['thread', 'columns', 'aether'].map(name => { const n = new Node('button'); n.dataset.view = name; return n; });
  const body = new Node();
  body.dataset.view = 'thread';
  const document = {
    body, documentElement: new Node(), getElementById: id => ids[id] || body.children.find(c => c.id === id),
    createElement: tag => { const n = new Node(tag); n.ownerDocument = document; return n; }, createTextNode: text => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: selector => selector === '#views button' ? viewButtons : [], addEventListener() {},
  };
  const handlers = { get_recent: () => events, get_usage: () => [], monitor_alerts: () => [], jarvis_notes: () => [], aether_history: () => [] };
  const window = { __TAURI__: {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async (name, args) => { calls.push({ name, args }); return (handlers[name] || (() => ''))(args); } },
  } };
  const sandbox = {
    document, window, location: { hash: '' }, console,
    localStorage: { getItem: k => (k === 'view' ? 'thread' : undefined), setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: (fn, ms) => { if (!(ms >= 1000)) timers.push(fn); }, setInterval() {},
  };
  vm.createContext(sandbox);
  for (const f of ['aether-render.js', 'aether-settings.js', 'aether.js']) vm.runInContext(readFileSync('ui/' + f, 'utf8'), sandbox);
  vm.runInContext(readFileSync('ui/app.js', 'utf8'), sandbox);
  await settle();
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return { ids, body, calls, listeners, flush, viewButtons,
    async open() { viewButtons.find(b => b.dataset.view === 'aether').handlers.click?.[0] ? fire(viewButtons.find(b => b.dataset.view === 'aether'), 'click') : null; await settle(); flush(); },
    emit(name, payload) { listeners.get(name)({ payload }); flush(); } };
}

test('Hilo questions open AETHER without a model call and carry the selected session', async () => {
  const sh = await shell([{id:'scope-event',ts:Date.now(),agent:'claude',source:'gentle-shell',sessionId:'scope-root',kind:'message',text:'scope reply',project:'C:/work/example'}]);
  const ask = walk(sh.ids.view).find(n => n.textContent === 'Preguntar a AETHER');
  assert.ok(ask);
  fire(ask, 'click'); await settle(); sh.flush();
  assert.equal(sh.body.dataset.view, 'aether');
  assert.equal(sh.calls.filter(c => c.name === 'aether_say').length, 0);
  const input = walk(sh.ids.view).find(n => n.className === 'ae-input');
  input.value = '¿Qué hizo este agente?'; fire(input, 'keydown', {key:'Enter'}); await settle();
  assert.equal(sh.calls.find(c => c.name === 'aether_say').args.sessionId, 'scope-root');
  assert.equal(sh.calls.filter(c => c.name === 'assistant_ask').length, 0);
});

test('selected session context is visible, clearable and does not change confirmation text', async () => {
  const t = view(); await t.mount();
  t.v.focusSession({sessionId:'scope-child', project:'C:/work/example'});
  assert.match(t.q('ae-scope').textContent, /scope-child/);
  assert.equal(t.named('aether_say').length, 0);
  await t.type('sí');
  assert.deepEqual(t.named('aether_say')[0].args, {text:'sí', sessionId:'scope-child'});
  fire(t.q('ae-scope-clear'), 'click');
  assert.equal(t.q('ae-scope').hidden, true);
  await t.type('Pregunta general');
  assert.deepEqual(t.named('aether_say')[1].args, {text:'Pregunta general'});
});

test('inside the app: AETHER is a view of the selector, shows the real agents, and listens to its event channel', async () => {
  const T = Date.now();
  const sh = await shell([
    { id: 'e1', ts: T, agent: 'claude', sessionId: 'claude-1', kind: 'prompt', text: 'work', project: 'C:/w/alpha' },
    { id: 'e2', ts: T, agent: 'codex', sessionId: 'codex-1', kind: 'permission.request', tool: 'Bash', project: 'C:/w/beta' },
  ]);
  assert.ok(sh.listeners.has('aether://event'));
  await sh.open();
  assert.equal(sh.body.dataset.view, 'aether');
  const root = walk(sh.ids.view).find(n => (n.className || '').split(' ').includes('ae-root'));
  assert.ok(root, 'the AETHER screen is mounted in the main area');
  assert.match(walk(root).find(n => (n.className || '').split(' ').includes('ae-summary')).textContent, /^2 agentes/);
  sh.emit('aether://event', { type: 'say', text: 'Hola desde el backend', final: true });
  assert.ok(walk(root).some(n => n.textContent === 'Hola desde el backend'));
  assert.ok(sh.calls.some(c => c.name === 'aether_history'));
  sh.emit('radar://alert', { id: 'loop:claude-1', kind: 'execution_loop', state: 'open', ts: T, agent: 'claude', sessions: ['claude-1'], subject: 'Bash', count: 3 });
  assert.match(walk(root).find(n => (n.className || '').split(' ').includes('ae-summary')).textContent, /1 alerta$/);
});

// ------------------------------------------------------------------------------------------------------------------
// The picture: colours, glows and the screen that replaces the old "Asistente" button.
const Render = require('./aether-render.js');

test('colours keep working for every shape the entity uses: hex, rgb and hsl, with any hue', () => {
  assert.equal(Render.withAlpha('#ffffff', 0.5), 'rgba(255, 255, 255, 0.5)');
  assert.equal(Render.withAlpha('#0f8', 0), 'rgba(0, 255, 136, 0)');
  assert.equal(Render.withAlpha('rgb(10, 20, 30)', 0.25), 'rgba(10, 20, 30, 0.25)');
  assert.equal(Render.withAlpha('hsla(266, 80%, 60%, 1)', 0), 'hsla(266, 80%, 60%, 0)');
  // A hue pushed below zero or past a full turn is brought back into range, never left as an opaque colour.
  assert.match(Render.hsl([4, 90, 60], 1, 0, -40), /^hsla\(324, /);
  assert.match(Render.hsl([350, 90, 60], 1, 0, 30), /^hsla\(20, /);
  assert.match(Render.withAlpha(Render.hsl([4, 90, 60], 1, 0, -40), 0), /, 0\)$/);
  assert.equal(Render.withAlpha('not a colour', 0.5), 'not a colour');
  assert.match(Render.shade('#808080', 1), /rgb\(255, 255, 255\)/);
  assert.match(Render.shade('#808080', -1), /rgb\(0, 0, 0\)/);
});

test('a glow fades to nothing at its edge (no square halos) and is made once per colour', () => {
  const made = [];
  const factory = () => {
    const stops = [];
    const g = { createRadialGradient: () => ({ addColorStop: (at, c) => stops.push([at, c]) }), fillRect() {}, set fillStyle(v) {} };
    const c = { getContext: () => g, stops };
    made.push(c);
    return c;
  };
  const sprites = Render.makeSprites(factory);
  for (const color of ['#ffffff', Render.hsl([4, 90, 60], 1, 0, -40), 'rgb(1, 2, 3)']) {
    const a = sprites.glow(color);
    assert.equal(sprites.glow(color), a, 'cached');
    const last = a.stops.at(-1);
    assert.equal(last[0], 1);
    assert.match(last[1], /(, 0\))$/, `${color}: the last stop is fully transparent`);
  }
  assert.equal(made.length, 3);
  assert.equal(Render.makeSprites(null).glow('#fff'), null, 'without a canvas factory the glow falls back to gradients');
});

test('the entity looks different for what it is doing: speaking pulses harder, danger turns red, a stop dims it', () => {
  const L = Render.LOOK;
  assert.ok(L.hablando.pulse > L.reposo.pulse);
  assert.ok(L.parado.glow < L.reposo.glow);
  assert.ok(L.peligro.tone[0] > 340 || L.peligro.tone[0] < 20, 'danger is red');
  assert.ok(L.reposo.tone[0] >= 250 && L.reposo.tone[0] <= 290, 'calm is purple');
  assert.ok(L.atento.tone[0] >= 250 && L.atento.tone[0] <= 310, 'attentive stays purple: the alert is shown on the bodies');
});

test('the screen has the chat always open and a settings drawer instead of a separate assistant button', async () => {
  const t = view();
  await t.mount();
  assert.equal(t.q('ae-chat').hidden, false, 'the chat is always there: no Historial toggle');
  const gear = t.all('ae-headbtn').find(b => b.textContent === 'Ajustes');
  assert.ok(gear, 'the settings control is in the header');
  assert.ok(!t.all('ae-headbtn').some(b => b.textContent === 'Historial'));
  const drawer = t.q('ae-drawer');
  assert.equal(drawer.hidden, true);
  fire(gear, 'click'); await settle();
  assert.equal(drawer.hidden, false);
  assert.equal(gear.attrs['aria-expanded'], 'true');
  assert.equal(t.named('jarvis_settings_get').length, 1, 'the saved switches load when the drawer opens');
  assert.match(drawer.textContent, /Autonomía de AETHER/);
  fire(gear, 'click');
  assert.equal(drawer.hidden, true);
});

test('wiping the memory from the drawer empties the conversation shown', async () => {
  const timers = [];
  const real = global.setTimeout;
  global.setTimeout = (fn) => { timers.push(fn); return 1; };
  try {
    const t = view({ handlers: { aether_history: () => [{ role: 'user', text: 'hola' }, { role: 'aether', text: 'Hola Diego' }], memory_clear: () => null } });
    await t.mount();
    assert.equal(t.all('ae-msg').length + t.all('ae-ans').length, 2);
    fire(t.all('ae-headbtn').find(b => b.textContent === 'Ajustes'), 'click'); await settle();
    const wipe = t.q('ae-danger');
    fire(wipe, 'click'); fire(wipe, 'click'); await settle();
    assert.equal(t.named('memory_clear').length, 1);
    assert.equal(t.all('ae-msg').length + t.all('ae-ans').length, 0);
  } finally { global.setTimeout = real; }
});

test('ask() sends a question for the user, as typed, once the screen is open; before that it does nothing', async () => {
  const t = view();
  assert.equal(await t.v.ask('antes de abrir'), undefined);
  assert.equal(t.named('aether_say').length, 0);
  await t.mount();
  await t.v.ask('Alerta de Radar: Bucle. ¿Qué hago?');
  await settle();
  assert.deepEqual(t.named('aether_say')[0].args, { text: 'Alerta de Radar: Bucle. ¿Qué hago?' });
  assert.deepEqual(t.all('ae-msg').map(m => m.dataset.role), ['user']);
});

test('the drawing surface follows the screen in both directions, so nothing is left unpainted', async () => {
  Node.prototype.getContext = () => recorder();
  try {
    const sizes = [{ width: 800, height: 500 }];
    const t = view({ reduced: true });
    await t.mount();
    const canvas = t.q('ae-canvas');
    canvas.getBoundingClientRect = () => sizes[0];
    t.v.update();
    const first = [canvas.width, canvas.height];
    assert.ok(first[0] > 0 && first[1] > 0);
    sizes[0] = { width: 800, height: 700 };
    t.v.update();
    assert.equal(canvas.width, first[0]);
    assert.ok(canvas.height > first[1], 'a taller screen gets a taller bitmap even if the width is the same');
  } finally { delete Node.prototype.getContext; }
});

// ------------------------------------------------------------------------------------------------------------------
// The log opens one exchange at a time; steps fold; the party opens one agent at a time.
const turnsShown = (t) => t.all('ae-turn');

test('the conversation splits into exchanges: what the user said, the steps on the way (folded) and the answer', () => {
  const m = (id, role, text, kind = '', reply = false) => ({ id, role, text, kind, reply });
  const list = AetherUI.exchanges([
    m(1, 'aether', 'Hola, soy AETHER.'),
    m(2, 'user', 'mira los tests'), m(3, 'aether', 'Déjame mirar.', 'note'), m(4, 'aether', '✓ leí README', 'tool'), m(5, 'aether', '✕ falló', 'tool-bad'),
    m(6, 'aether', 'Todo en orden.'),
    m(7, 'user', 'hola'), m(8, 'aether', 'Sigo con lo anterior', 'tool-bad', true),
    m(9, 'user', 'borra todo'), m(10, 'aether', '⚠ borrar', 'confirm-danger'),
    m(11, 'user', 'otra'),
  ]);
  assert.deepEqual(list.map(x => [x.key, x.user && x.user.text, x.steps, x.failed, x.status, x.reply]), [
    [1, null, 0, 0, '✓', 'Hola, soy AETHER.'],
    [2, 'mira los tests', 3, 1, '✓', 'Todo en orden.'],
    [7, 'hola', 0, 0, '✕', 'Sigo con lo anterior'],
    [9, 'borra todo', 0, 0, '⚠', '⚠ borrar'],
    [11, 'otra', 0, 0, '…', ''],
  ]);
  assert.deepEqual(list[1].parts.map(p => p.type === 'steps' ? p.items.map(i => i.id) : p.m.id), [[3, 4, 5], 6], 'consecutive steps fold into one run, the answer stays in view');
});

test('the chat shows one block per exchange: the user\'s words and the answer as a card, new messages added in place', async () => {
  const turns = [{ role: 'user', text: 'hola' }, { role: 'aether', text: 'Hola.' }, { role: 'user', text: 'mira los tests' }, { role: 'aether', text: 'Pasan.' }];
  const t = view({ handlers: { aether_history: () => turns } });
  await t.mount();
  assert.equal(t.q('ae-chat').hidden, false, 'nothing to open: the conversation is already there');
  const shape = () => turnsShown(t).map(d => d.children.map(c => c.className.split(' ')[0]));
  assert.deepEqual(shape(), [['ae-msg', 'ae-ans'], ['ae-msg', 'ae-ans']]);
  assert.deepEqual(turnsShown(t).map(d => d.tag), ['div', 'div'], 'no disclosure to open or close around an exchange');
  assert.equal(turnsShown(t)[1].children[0].textContent, 'mira los tests');
  assert.match(turnsShown(t)[0].children[1].querySelector('.ae-ans-hash').textContent, /^[0-9a-f]{7}$/);
  t.v.onEvent({ type: 'say', text: 'Algo m\u00e1s.', final: true });
  assert.deepEqual(shape(), [['ae-msg', 'ae-ans'], ['ae-msg', 'ae-ans', 'ae-ans']]);
});

test('steps of a turn stay folded while AETHER works and after it answers, unless the user opens them', async () => {
  let release;
  const t = view({ handlers: { aether_say: () => new Promise(r => { release = r; }) } });
  await t.mount();
  await t.type('mira los tests');
  t.v.onEvent({ type: 'tool', tool: 'read_file', ok: true, summary: 'README.md' });
  t.v.onEvent({ type: 'tool', tool: 'term_write', ok: false, summary: 'no existe' });
  let steps = t.q('ae-steps');
  assert.equal(steps.open, false, 'live steps do not unfold by themselves: nothing moves while AETHER works');
  assert.equal(steps.children[0].textContent, '2 pasos \u00b7 1 fall\u00f3');
  assert.equal(t.all('ae-pending-turn').length, 1, 'the pending card says it is still going');
  t.v.onEvent({ type: 'say', text: 'Listo.', final: true });
  release(); await settle();
  steps = t.q('ae-steps');
  assert.equal(steps.open, false);
  assert.equal(t.all('ae-pending-turn').length, 0);
  assert.equal(steps.children[0].textContent, '2 pasos \u00b7 1 fall\u00f3');
  steps.open = true; fire(steps, 'toggle');
  t.v.onEvent({ type: 'say', text: 'Otra cosa.', final: true });
  assert.equal(t.q('ae-steps').open, true, 'opened by the user, they stay open');
});

test('an error that answers the user is never folded away with the steps', async () => {
  const t = view({ handlers: { aether_say: () => { throw { message: 'Sigo con lo anterior' }; } } });
  await t.mount();
  await t.type('hola');
  assert.equal(t.all('ae-steps').length, 0);
  assert.equal(t.q('ae-turn').dataset.status, '✕');
});

test('the party lists every agent; one opens at a time with its sub-agents, and asking only fills the bar', async () => {
  const t = view({ sessions: [S(), S({ id: 'a.1', sessionId: 'sa1', parent: 'a', role: 'Explore', state: 'active' }), S({ id: 'b', sessionId: 'sb', label: 'beta', project: 'beta', agent: 'codex', state: 'waiting' })] });
  await t.mount();
  const members = () => t.all('ae-member');
  assert.equal(t.q('ae-party-toggle').textContent, 'Agentes · 2');
  assert.deepEqual(members().map(m => [m.dataset.id, m.dataset.state, m.dataset.open]), [['a', 'active', 'false'], ['b', 'waiting', 'false']]);
  assert.equal(members()[1].querySelector('.ae-exit').textContent, '? esperándote', 'state as glyph and word');
  assert.equal(members()[0].querySelector('.ae-member-subs').textContent, '+1 sub');
  fire(members()[0].querySelector('.ae-member-sum'), 'click');
  assert.deepEqual(members().map(m => m.dataset.open), ['true', 'false']);
  assert.equal(t.v.state().selected, 'a', 'the canvas locks on the same agent');
  assert.match(members()[0].querySelector('.ae-subs').textContent, /Explore… trabajando/);
  fire(members()[1].querySelector('.ae-member-sum'), 'click');
  assert.deepEqual(members().map(m => m.dataset.open), ['false', 'true'], 'opening another closes the first');
  fire(t.q('ae-ask'), 'click');
  assert.equal(t.q('ae-input').value, '¿Qué está haciendo beta?');
  assert.equal(t.named('aether_say').length, 0, 'nothing is sent on its own');
  fire(members()[1].querySelector('.ae-member-sum'), 'click');
  assert.deepEqual(members().map(m => m.dataset.open), ['false', 'false'], 'clicking it again closes it');
  fire(t.q('ae-party-toggle'), 'click');
  assert.equal(t.q('ae-party-list').hidden, true);
  assert.equal(t.q('ae-party-toggle').attrs['aria-expanded'], 'false');
});

test('the chat and the settings never overlap: the settings take the chat\'s place and give it back', async () => {
  const t = view();
  await t.mount();
  const gear = t.all('ae-headbtn').find(b => b.textContent === 'Ajustes');
  assert.equal(t.q('ae-chat').hidden, false);
  fire(gear, 'click'); await settle();
  assert.equal(t.q('ae-chat').hidden, true);
  assert.equal(t.q('ae-drawer').hidden, false);
  assert.equal(gear.attrs['aria-expanded'], 'true');
  fire(gear, 'click');
  assert.equal(t.q('ae-chat').hidden, false);
  assert.equal(t.q('ae-drawer').hidden, true);
  assert.equal(gear.attrs['aria-expanded'], 'false');
});

test('agents are drawn as their pixel character with the state as an exit code, and can be picked on the canvas', () => {
  const scene = AetherUI.buildScene([S({ state: 'active' }), S({ id: 'b', sessionId: 'sb', label: 'beta', agent: 'codex', state: 'failed' }), S({ id: 'c', sessionId: 'sc', label: 'rosa', source: 'gentle-shell', state: 'finished' })], []);
  const ctx = recorder();
  Render.drawFrame(ctx, 900, 600, 3, scene, { state: 'reposo', selected: 'b' }, { still: true });
  const texts = ctx.calls.filter(c => c[0] === 'fillText').map(c => c[1]);
  for (const code of ['… trabajando', '1 fallido', '0 terminado']) assert.ok(texts.includes(code), `${code} is written`);
  assert.ok(ctx.calls.filter(c => c[0] === 'fillRect').length > 3 * 60, 'each character is painted pixel by pixel');
  assert.ok(Object.keys(Render.SPRITES).every(k => Render.SPRITES[k].length === 8 && Render.SPRITES[k].every(r => r.length === 12)), 'every sprite is 12x8, like the app');
  assert.equal(Render.spriteOf('codex', 'gentle-shell'), 'rose', 'Gentle Shell keeps its rose');
  assert.equal(Render.spriteOf('unknown', ''), 'claude');
  const lay = Render.layout(scene, 900, 600, 3, true);
  const p = lay.pos.get('b');
  assert.equal(Render.hitTest(scene, 900, 600, 3, true, p.x + 4, p.y - 3), 'b');
  assert.equal(Render.hitTest(scene, 900, 600, 3, true, lay.cx, lay.cy), null, 'the entity is not an agent');
});

test('open side panels move the universe into the space they leave free', () => {
  const scene = AetherUI.buildScene([S()], []);
  const full = Render.layout(scene, 1200, 700, 1, true), focused = Render.layout(scene, 1200, 700, 1, true, { x0: 300, x1: 760 });
  assert.equal(full.cx, 600);
  assert.equal(focused.cx, 530);
  assert.ok(focused.R < full.R, 'a narrower space gives a smaller universe');
  assert.equal(Render.layout(scene, 1200, 700, 1, true, { x0: 500, x1: 600 }).cx, 600, 'too little room: the panels are drawn over it instead');
});

test('Aether header mounts the horizontal subscription usage strip from the app shell', async () => {
  const usageNode = el('div', 'ae-usage');
  usageNode.append(el('span', 'aeu-win', 'Claude 5h 20%'));
  const ui = AetherUI.create({
    el,
    tauri: { event: { listen: async () => {} }, core: { invoke: async () => [] } },
    getUsage: () => usageNode,
  });
  const root = el('div');
  ui.mount(root);
  const slot = walk(root).find(n => n.className === 'ae-usage-slot');
  assert.ok(slot, 'usage slot mounted in Aether header');
  assert.match(slot.textContent, /Claude 5h 20%/);
});

test('the AETHER view carries agent state transitions across scene refreshes', async () => {
  let sessions = [S({ state: 'idle' })];
  let clock = 5000;
  const v = AetherUI.create({ el, tauri: { core: { invoke: async () => undefined } }, getSessions: () => sessions, getAlerts: () => [], reducedMotion: () => true, now: () => clock, raf: () => {}, visible: () => true, colors: h => h });
  v.mount(new Node());
  await settle();
  assert.equal(v.state().scene.bodies[0].from, undefined, 'nothing animates when the view opens');
  sessions = [S({ state: 'waiting' })]; clock = 8000;
  v.update();
  assert.deepEqual([v.state().scene.bodies[0].from, v.state().scene.bodies[0].changedAt], ['idle', 3]);
});

test('a tool call that stopped at a confirmation is a waiting step, never a failed one', async () => {
  const t = view();
  await t.mount();
  t.v.onEvent({ type: 'say', text: 'Voy.', final: false });
  t.v.onEvent({ type: 'toolWaiting', tool: 'dispatch_mission', summary: 'esperando confirmación' });
  const msgs = t.all('ae-msg').map(m => [m.className.replace('ae-msg ', ''), m.textContent]);
  assert.deepEqual(msgs, [['ae-note', 'Voy.'], ['ae-tool', '⏳ dispatch_mission: esperando confirmación']]);
  assert.equal(t.all('ae-tool-bad').length, 0);
});
