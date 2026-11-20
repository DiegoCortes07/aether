const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// The app shell around AETHER's chat: a question reachable from the other views, its deadline, and the live event that
// tells the AETHER view a root agent finished. The AETHER view itself is a recording fake (its own tests are elsewhere).
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.disabled = false; this.hidden = false;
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

async function start({ view = 'aether', answered = true } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = new Map(); let timerId = 0;
  const seen = { answers: [], done: [], paused: [], sounds: [] };
  // The chime, heard: every sound played is recorded as the notes it would play (the "done" one opens on an E5).
  class AudioContext {
    constructor() { this.state = 'running'; this.currentTime = 0; this.destination = {}; }
    createBiquadFilter() { seen.sounds.push([]); return { frequency: {}, connect() {} }; }
    createOscillator() { return { frequency: { setValueAtTime: (hz) => seen.sounds.at(-1).push(hz) }, connect() {}, start() {}, stop() {} }; }
    createGain() { return { gain: { setValueAtTime() {}, linearRampToValueAtTime() {}, exponentialRampToValueAtTime() {} }, connect() {} }; }
  }
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node(); n.textContent = text; return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  document.body.dataset.view = view;
  const fakeView = {
    mount() {}, update() {}, tick() {}, onEvent() {}, ask() {}, refreshNotes() {},
    taskDone(info) { seen.done.push(info); },
    taskPaused(info) { seen.paused.push(info); },
    answer(text) { seen.answers.push(text); return answered; },
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async name => (name === 'get_usage' || name === 'get_recent' ? [] : name === 'get_claude_usage_status' ? { state: 'available', lastReceivedMs: 1700000000000 } : '') },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri, AetherUI: { create: () => fakeView } }, location: { hash: '' }, console, AudioContext,
    localStorage: { getItem: key => (key === 'view' ? view : null), setItem() {} },
    matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.set(++timerId, fn); return timerId; },
    clearTimeout: id => { timers.delete(id); },
    setInterval() {},
  });
  const tick = () => new Promise(resolve => setImmediate(resolve));
  for (let i = 0; i < 12; i++) await tick();
  const flush = () => { for (const [id, fn] of [...timers]) { timers.delete(id); fn(); } };
  flush();
  const bar = () => document.body.querySelector('.ae-ask');
  const button = cls => bar() && bar().querySelector(`.${cls}`);
  return {
    document, ids, seen, tick, flush, bar, button, timers,
    doneChimes: () => seen.sounds.filter((notes) => notes[0] === 659.25).length,
    away: () => { document.body.dataset.view = 'thread'; },
    emit(name, payload) { assert.ok(listeners.has(name), `subscribed to ${name}`); listeners.get(name)({ payload }); },
  };
}

const ask = (what, danger = [], over = {}) => ({ type: 'confirm', what, danger, expiresAt: Date.now() + 60000, ...over });

test('away from the AETHER view an open question appears with Sí and No, and Sí sends the typed word', async () => {
  const app = await start();
  app.away();
  app.emit('aether://event', ask('borrar la carpeta build'));
  assert.ok(app.bar(), 'the banner exists');
  assert.equal(app.bar().hidden, false);
  assert.match(app.bar().textContent, /¿borrar la carpeta build\?/);
  assert.equal(app.bar().attrs.role, 'alert');
  app.button('ae-ask-yes').handlers.click();
  await app.tick();
  assert.deepEqual(app.seen.answers, ['sí'], 'the same word the chat would have sent');
  assert.equal(app.bar().hidden, true, 'answered: the banner goes');
});

test('No answers no', async () => {
  const app = await start();
  app.away();
  app.emit('aether://event', ask('borrar la carpeta build'));
  app.button('ae-ask-no').handlers.click();
  await app.tick();
  assert.deepEqual(app.seen.answers, ['no']);
  assert.equal(app.bar().hidden, true);
});

test('a dangerous question has no Sí: it can only be refused here or taken to the chat for its exact phrase', async () => {
  const app = await start();
  app.away();
  app.emit('aether://event', ask('forzar el push a main', ['reescribe el historial remoto']));
  assert.equal(app.bar().hidden, false);
  assert.match(app.bar().textContent, /⚠ forzar el push a main/);
  assert.equal(app.button('ae-ask-yes'), null, 'no approve control for something dangerous');
  for (const b of app.bar().querySelectorAll('button')) assert.doesNotMatch(b.textContent, /^s[íi]$|autoriz|aprobar|confirmar/i);
  assert.ok(app.button('ae-ask-open'), 'a way to the chat');
  app.button('ae-ask-no').handlers.click();
  await app.tick();
  assert.deepEqual(app.seen.answers, ['no']);
});

test('inside the AETHER view the chat carries the question, so the banner stays hidden', async () => {
  const app = await start({ view: 'aether' });
  app.emit('aether://event', ask('borrar la carpeta build'));
  assert.ok(!app.bar() || app.bar().hidden === true);
});

test('a refused answer (a turn is running) keeps the question and brings the buttons back', async () => {
  const app = await start({ answered: false });
  app.away();
  app.emit('aether://event', ask('borrar la carpeta build'));
  app.button('ae-ask-yes').handlers.click();
  await app.tick();
  assert.equal(app.bar().hidden, false, 'still asking');
  assert.equal(app.button('ae-ask-yes').disabled, false, 'and answerable again');
});

test('one press sends one answer', async () => {
  const app = await start();
  app.away();
  app.emit('aether://event', ask('borrar la carpeta build'));
  const yes = app.button('ae-ask-yes');
  yes.handlers.click(); yes.handlers.click();
  await app.tick();
  assert.equal(app.seen.answers.length, 1);
});

test('the question goes when its deadline passes, when the user answers in the chat, or when everything is cleared', async () => {
  const app = await start();
  app.away();
  app.emit('aether://event', ask('borrar la carpeta build'));
  app.flush(); // the deadline timer
  assert.equal(app.bar().hidden, true, 'expired');
  app.emit('aether://event', ask('otra cosa'));
  assert.equal(app.bar().hidden, false);
  app.emit('aether://event', { type: 'state', state: 'actuando' });
  assert.equal(app.bar().hidden, true, 'a working turn means it was answered');
  app.emit('aether://event', ask('y otra'));
  app.emit('aether://event', { type: 'cleared' });
  assert.equal(app.bar().hidden, true);
  app.emit('aether://event', ask('y otra más'));
  app.emit('aether://event', { type: 'state', state: 'parado' });
  assert.equal(app.bar().hidden, true, 'parar todo drops it in Rust');
});

test('the pending bar of the chat also goes when the deadline passes', async () => {
  const app = await start();
  app.emit('aether://event', ask('borrar la carpeta build'));
  const pending = () => app.ids.view.querySelector('.ae-pending');
  assert.equal(pending().hidden, false);
  app.flush();
  assert.equal(pending().hidden, true, 'no card left asking about a question Rust already dropped');
});

// ---- a root agent finishing, as the app hears it -------------------------------------------------------------------
const live = (over) => ({ id: `e-${Math.random()}`, agent: 'claude', sessionId: 'root-1', kind: 'turn.end', ts: Date.now(), status: 'ok', ...over });

test('a live turn.end of a root agent tells the AETHER view; a sub-agent, a replay and a different kind do not', async () => {
  const app = await start();
  app.emit('agent-event', live({ kind: 'prompt', text: 'hola' }));
  app.emit('agent-event', live({ actor: 'Explore', actorId: 'kid' }));
  app.emit('agent-event', live({ parentSessionId: 'root-1', sessionId: 'child' }));
  app.emit('agent-event', live({ id: 'bf-1' }));
  app.emit('agent-event', live({ ts: Date.now() - 10 * 60000 }));
  assert.deepEqual(app.seen.done, [], 'none of those is a root agent finishing live');
  app.emit('agent-event', live());
  assert.equal(JSON.stringify(app.seen.done), '[{"sessionId":"root-1"}]'); // JSON: the app runs in another vm realm
});

// ---- paused is not finished: a root that stops while something it launched still works ----------------------------
const said = (list) => JSON.stringify(list); // JSON: the app runs in another vm realm

test('a root turn.end while a sub-agent it launched still works is a pause; once nothing is left the task is finished', async () => {
  const app = await start();
  app.emit('agent-event', live({ kind: 'prompt', text: 'revisa el login' }));
  app.emit('agent-event', live({ kind: 'subagent.start', tool: 'Explore', callId: 'agent-k1' }));
  app.emit('agent-event', live()); // the root stops; its background sub-agent goes on
  assert.equal(said(app.seen.paused), '[{"sessionId":"root-1","subagents":1,"processes":0}]');
  assert.equal(said(app.seen.done), '[]', 'not announced as finished');
  assert.equal(app.doneChimes(), 0, 'and no "done" sound');
  app.emit('agent-event', live({ kind: 'subagent.end', tool: 'Explore', callId: 'agent-k1' }));
  app.emit('agent-event', live()); // the turn that woke up for its result ends with nothing pending
  assert.equal(said(app.seen.done), '[{"sessionId":"root-1"}]');
  assert.equal(app.doneChimes(), 1);
  assert.equal(app.seen.paused.length, 1);

  // an agent whose sub-agents are sessions of their own: the child still at work pauses its parent
  const shell = (over) => live({ source: 'gentle-shell', sessionId: 'gs-root', ...over });
  app.emit('agent-event', shell({ kind: 'prompt', text: 'reparte el trabajo' }));
  app.emit('agent-event', shell({ kind: 'prompt', text: 'tu parte', sessionId: 'gs-child', parentSessionId: 'gs-root' }));
  app.emit('agent-event', shell());
  assert.equal(said(app.seen.paused.slice(1)), '[{"sessionId":"gs-root","subagents":1,"processes":0}]');
  assert.equal(app.seen.done.length, 1, 'the parent is not finished while its child works');
});

test('a root turn.end after launching a background process in that turn is a pause; the next turn starts the count again', async () => {
  const app = await start();
  app.emit('agent-event', live({ kind: 'prompt', text: 'levanta el servidor' }));
  app.emit('agent-event', live({ kind: 'tool.start', tool: 'Bash', callId: 'c1', text: '{"command":"npm run dev","run_in_background":true}' }));
  app.emit('agent-event', live({ kind: 'tool.end', tool: 'Bash', callId: 'c1' }));
  app.emit('agent-event', live());
  assert.equal(said(app.seen.paused), '[{"sessionId":"root-1","subagents":0,"processes":1}]');
  assert.equal(said(app.seen.done), '[]');
  assert.equal(app.doneChimes(), 0);
  // the next turn launches nothing of its own (a sub-agent's launch is not the root's): it is a finished task
  app.emit('agent-event', live({ kind: 'tool.start', tool: 'Bash', callId: 'c2', text: '{"command":"ls","run_in_background":false}' }));
  app.emit('agent-event', live({ kind: 'tool.end', tool: 'Bash', callId: 'c2' }));
  app.emit('agent-event', live({ kind: 'tool.start', tool: 'Bash', callId: 'c3', actor: 'Explore', actorId: 'kid', text: '{"command":"sleep 99","run_in_background":true}' }));
  app.emit('agent-event', live({ kind: 'tool.end', tool: 'Bash', callId: 'c3', actor: 'Explore', actorId: 'kid' }));
  app.emit('agent-event', live());
  assert.equal(said(app.seen.done), '[{"sessionId":"root-1"}]');
  assert.equal(app.doneChimes(), 1);
  assert.equal(app.seen.paused.length, 1);
});

test('a root turn.end with nothing pending still sounds "done" and tells the AETHER view exactly once', async () => {
  const app = await start();
  app.emit('agent-event', live({ kind: 'prompt', text: 'hola' }));
  app.emit('agent-event', live({ kind: 'tool.start', tool: 'Bash', callId: 'c1', text: '{"command":"npm test"}' }));
  app.emit('agent-event', live({ kind: 'tool.end', tool: 'Bash', callId: 'c1' }));
  app.emit('agent-event', live({ kind: 'subagent.start', tool: 'Explore', callId: 'agent-k1' }));
  app.emit('agent-event', live({ kind: 'subagent.end', tool: 'Explore', callId: 'agent-k1' }));
  app.emit('agent-event', live());
  assert.equal(said(app.seen.done), '[{"sessionId":"root-1"}]');
  assert.equal(app.doneChimes(), 1);
  assert.equal(said(app.seen.paused), '[]');
});
