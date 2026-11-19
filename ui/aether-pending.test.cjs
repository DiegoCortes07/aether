const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Minimal DOM for exercising the real app through the AETHER pending bar and Tauri events.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty() {} }; this.classList = { add() {}, remove() {} };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); this.parentNode = null; }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => (selector.startsWith('.') ? (n.className || '').split(' ').includes(selector.slice(1)) : n.tag === selector);
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}

/** Loads the real ui/app.js with a fake Tauri host, parked on the AETHER view. */
async function start(options = {}) {
  const { outcomes = ['pending'], failCancel = false } = Array.isArray(options) ? { outcomes: options } : options;
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(); const calls = []; const timers = new Map(); let timerId = 0;
  const queue = outcomes.slice();
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node(); n.textContent = text; return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async name => {
      calls.push(name);
      if (name === 'aether_cancel') { if (failCancel) throw new Error('aether_cancel unavailable'); return queue.length ? queue.shift() : 'idle'; }
      return name === 'get_usage' ? [] : name === 'get_recent' ? [] : name === 'get_claude_usage_status' ? { state: 'available', lastReceivedMs: 1700000000000 } : '';
    } },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri }, location: { hash: '' }, console,
    localStorage: { getItem: key => (key === 'view' ? 'aether' : null), setItem() {} },
    matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.set(++timerId, fn); return timerId; },
    clearTimeout: id => { timers.delete(id); },
    setInterval() {},
  });
  const tick = () => new Promise(resolve => setImmediate(resolve));
  // Startup awaits a chain of Tauri invokes; let it settle without running the timers.
  for (let i = 0; i < 12; i++) await tick();
  const flush = () => { for (const [id, fn] of [...timers]) { timers.delete(id); fn(); } };
  flush();
  const bar = () => ids.view.querySelector('.ae-pending');
  const what = () => { const node = bar(); const text = node && node.querySelector('.ae-pending-what'); return text ? text.textContent : ''; };
  const cancelButton = () => { const node = bar(); return node && node.querySelector('.ae-pending-cancel'); };
  return {
    ids, calls, tick, flush, bar, what, cancelButton,
    cancels: () => calls.filter(name => name === 'aether_cancel').length,
    emit(name, payload) { assert.ok(listeners.has(name), `subscribed to ${name}`); listeners.get(name)({ payload }); },
  };
}

const confirmPayload = (what, danger = []) => ({ type: 'confirm', what, danger, expiresAt: Date.now() + 60000 });

test('the pending bar starts hidden and shows nothing until AETHER asks something', async () => {
  const app = await start();
  const bar = app.bar();
  assert.ok(bar, 'the bar lives inside the mounted AETHER view');
  assert.equal(bar.className, 'ae-pending');
  assert.equal(bar.hidden, true, 'hidden by default');
  assert.equal(bar.textContent, '');
});

test('a dangerous confirmation shows its literal text and a cancel control, never an approve one', async () => {
  const app = await start();
  const what = 'escribir en gentle-shell: «<b>git push --force</b> & respaldo»';
  app.emit('aether://event', confirmPayload(what, ['reescribe el historial remoto']));
  const bar = app.bar();
  assert.equal(bar.hidden, false);
  assert.match(bar.attrs.role, /^status$/, 'announced as status');
  assert.equal(bar.attrs['aria-live'], 'polite');
  assert.ok(bar.textContent.includes(what), 'the text is rendered literally, not as markup');
  assert.equal(bar.querySelectorAll('button').length, 1, 'exactly one control');
  const cancel = app.cancelButton();
  assert.ok(cancel, 'the one control is the cancel button');
  assert.equal(cancel.textContent, 'Cancelar');
  assert.match(cancel.attrs['aria-label'], /cancelar/i);
  for (const control of bar.querySelectorAll('button')) assert.doesNotMatch(control.textContent, /s[íi]|aprobar|autoriz|confirmar|AUTORIZO/i);
});

test('the confirm-danger line kind is treated like any other open question', async () => {
  const app = await start();
  app.emit('aether://event', { type: 'confirm-danger', what: 'crear el repositorio PÚBLICO «blog» en tu GitHub', danger: ['será público'] });
  assert.equal(app.bar().hidden, false);
  assert.match(app.bar().textContent, /crear el repositorio PÚBLICO «blog»/);
  assert.equal(app.cancelButton().textContent, 'Cancelar');
});

test('cancelling calls aether_cancel once and renders each outcome it returns', async () => {
  const app = await start({ outcomes: ['pending', 'turn', 'idle'] });
  const expected = ['Cancelé lo pendiente.', 'Cancelé el turno.', 'No había nada en curso.'];
  for (const message of expected) {
    app.emit('aether://event', { type: 'state', state: 'pensando' });
    assert.equal(app.cancelButton().hidden, false);
    app.cancelButton().handlers.click();
    app.cancelButton().handlers.click(); // a second press must not call again
    await app.tick();
    assert.equal(app.bar().hidden, false, 'the answer stays visible');
    assert.equal(app.what(), message);
    app.flush();
    assert.equal(app.bar().hidden, true, 'and then it goes away');
  }
  assert.equal(app.cancels(), 3, 'one call per press, three presses');
});

test('a working state offers "Cancelar turno" and an unknown answer says nothing happened', async () => {
  const app = await start({ outcomes: ['otra cosa'] });
  app.emit('aether://event', { type: 'state', state: 'actuando' });
  assert.equal(app.bar().hidden, false);
  assert.match(app.bar().textContent, /AETHER está trabajando/);
  assert.equal(app.cancelButton().textContent, 'Cancelar turno');
  app.cancelButton().handlers.click();
  await app.tick();
  assert.equal(app.what(), 'No había nada en curso.');
  assert.equal(app.cancels(), 1);
});

test('the question card survives the whole turn: Rust then says hablando, the final answer and reposo', async () => {
  const app = await start(['pending']);
  const what = 'escribir en gentle-shell: «git push --force»';
  for (const payload of [
    { type: 'state', state: 'escuchando' },
    { type: 'state', state: 'pensando' },
    { type: 'state', state: 'actuando' },
    confirmPayload(what, ['borra datos']),
    { type: 'state', state: 'peligro' },
    { type: 'state', state: 'hablando' },
    { type: 'say', text: 'Escribe AUTORIZO PELIGRO.', final: true },
    { type: 'state', state: 'reposo' },
  ]) app.emit('aether://event', payload);
  assert.equal(app.bar().hidden, false, 'a still-open question keeps its fixed card');
  assert.equal(app.what(), what);
  assert.equal(app.cancelButton().textContent, 'Cancelar');
});

test('forgetting, parar todo or a working turn are the only things that clear an open question', async () => {
  const app = await start();
  const open = () => { app.emit('aether://event', confirmPayload('escribir en gentle-shell: «hola»')); assert.equal(app.bar().hidden, false); };
  open();
  app.emit('aether://event', { type: 'cleared' });
  assert.equal(app.bar().hidden, true, 'forgetting the thread closes it');

  open();
  app.emit('aether://event', { type: 'state', state: 'parado' });
  assert.equal(app.bar().hidden, true, 'parar todo drops the question in Rust, so the card goes too');

  open();
  app.emit('aether://event', { type: 'say', text: 'Déjame mirar.', final: false });
  assert.equal(app.bar().hidden, false, 'a running note is not an answer');
  app.emit('aether://event', { type: 'state', state: 'pensando' });
  assert.equal(app.bar().hidden, false, 'the turn is live, so the working card replaces the question');
  assert.equal(app.what(), 'AETHER está trabajando', 'a working state means the user already answered');
  assert.equal(app.cancelButton().textContent, 'Cancelar turno');
});

test('a cancel that fails keeps the question open instead of claiming nothing was happening', async () => {
  const app = await start({ failCancel: true });
  // no deadline here: the point is that only the user's cancel (not a timer) decides, and flush() runs every timer
  app.emit('aether://event', { ...confirmPayload('escribir en gentle-shell: «hola»', ['borra datos']), expiresAt: undefined });
  app.cancelButton().handlers.click();
  await app.tick();
  assert.equal(app.bar().hidden, false, 'the card is still there');
  assert.equal(app.what(), 'No pude cancelar; la pregunta sigue abierta.');
  assert.notEqual(app.what(), 'No había nada en curso.', 'no outcome is claimed');
  assert.equal(app.cancelButton().hidden, false, 'the control comes back');
  assert.equal(app.cancelButton().textContent, 'Cancelar');
  app.flush();
  assert.equal(app.bar().hidden, false, 'nothing hides it on a timer either');
  app.cancelButton().handlers.click();
  await app.tick();
  assert.equal(app.cancels(), 2, 'the user can try again');
  assert.equal(app.what(), 'No pude cancelar; la pregunta sigue abierta.');
});

test('an idle-like waiting state with no open question does not raise the bar', async () => {
  const app = await start();
  app.emit('aether://event', { type: 'state', state: 'esperando' });
  assert.equal(app.bar().hidden, true);
  app.emit('aether://event', { type: 'state', state: 'peligro' });
  assert.equal(app.bar().hidden, true, 'a dangerous warning after a cancelled question raises nothing');
});
