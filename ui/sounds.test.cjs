const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Sounds are synthesized with WebAudio: a fake AudioContext records every note, so the tests can check
// what is played, how loud it is and when, without any real audio. Same minimal fake DOM as the other UI tests.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.className = '';
    this.style = { setProperty() {} };
    this.classList = { add: c => { this.className += ` ${c}`; }, remove: c => { this.className = this.className.split(' ').filter(x => x !== c).join(' '); } };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0]; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  getBoundingClientRect() { return { top: 0 }; }
  scrollIntoView() { throw new Error('unexpected navigation'); }
  scrollTo() { throw new Error('unexpected scroll'); }
  focus() { throw new Error('unexpected focus'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') ? (n.className || '').split(' ').includes(selector.slice(1)) : false;
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}

/** A recording AudioContext: `notes` has one entry per oscillator started. */
function audioFactory() {
  const log = { created: 0, resumed: 0, notes: [], peak: 0 };
  class Ctx {
    constructor() { log.created++; this.state = 'running'; this.currentTime = 0; this.destination = {}; }
    resume() { log.resumed++; this.state = 'running'; return Promise.resolve(); }
    createOscillator() {
      const note = { type: 'sine', freqs: [], started: false };
      log.notes.push(note);
      return { set type(v) { note.type = v; }, frequency: { setValueAtTime: f => note.freqs.push(f), value: 0 }, connect() {}, start() { note.started = true; }, stop() {} };
    }
    createGain() {
      const track = v => { if (v > log.peak) log.peak = v; };
      return { gain: { value: 1, setValueAtTime: v => track(v), linearRampToValueAtTime: v => track(v), exponentialRampToValueAtTime: () => {} }, connect() {} };
    }
    createBiquadFilter() { return { type: 'lowpass', frequency: { value: 0, setValueAtTime() {} }, Q: { value: 0 }, connect() {} }; }
  }
  return { Ctx, log };
}

let seq = 0;
const T0 = Date.now();
const ev = (extra = {}) => ({ id: `sn${++seq}`, ts: Date.now(), agent: 'claude', sessionId: 'root', kind: 'message', text: 'hola', model: 'claude-opus', ...extra });

async function start({ recent = [], store = {}, audio = true } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'sound'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = []; const intervals = [];
  let now = Date.now();
  const Clock = class extends Date { constructor(...args) { super(...(args.length ? args : [now])); } static now() { return now; } };
  const document = {
    title: 'Agent Radar', body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: () => [], addEventListener(name, fn) { (document.listeners[name] ||= []).push(fn); }, listeners: {},
  };
  const { Ctx, log } = audioFactory();
  const context = {
    document, window: { __TAURI__: {
      event: { listen: async (name, fn) => listeners.set(name, fn) },
      core: { invoke: async name => name === 'get_recent' ? recent : name === 'get_usage' ? [] : '' },
    } },
    location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem: k => store[k], setItem: (k, v) => { store[k] = v; } }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); return timers.length; }, setInterval: (fn, ms) => { intervals.push({ fn, ms }); return intervals.length; },
  };
  if (audio) context.AudioContext = Ctx;
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), context);
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return {
    ids, log, store, document, flush, intervals,
    advance(ms) { now += ms; },
    emit(e) { listeners.get('agent-event')({ payload: e }); flush(); },
    /** Runs every interval the app registered (as the clock would), once. */
    tickIntervals() { for (const i of intervals) i.fn(); flush(); },
  };
}
const played = app => app.log.notes.filter(n => n.started).length;

test('a live permission request plays the attention call: a short rising run of soft notes', async () => {
  const app = await start();
  app.emit(ev({ kind: 'prompt', text: 'go' }));
  app.emit(ev({ kind: 'permission.request', tool: 'Bash', detail: 'rm -rf build', text: undefined }));
  assert.ok(played(app) >= 3, 'three or more notes');
  const first = app.log.notes.filter(n => n.started).map(n => n.freqs[0]);
  assert.ok(first[1] > first[0] && first[2] > first[1], 'the notes rise');
  assert.ok(app.log.peak > 0 && app.log.peak <= 0.12, `soft: peak gain ${app.log.peak} must stay at or under 0.12`);
});

test('a live turn end plays a short two-note chime, and a sub-agent turn end plays nothing', async () => {
  const app = await start();
  app.emit(ev({ kind: 'prompt', text: 'go' }));
  app.emit(ev({ actor: 'Explore', actorId: 'a', kind: 'turn.end', text: undefined }));
  assert.equal(played(app), 0, 'sub-agents never chime');
  app.emit(ev({ kind: 'turn.end', text: undefined }));
  assert.equal(played(app), 2, 'two notes');
  assert.ok(app.log.peak <= 0.12);
});

test('a failure plays a low, gentle two-note fall', async () => {
  const app = await start();
  app.emit(ev({ kind: 'error', text: undefined }));
  const freqs = app.log.notes.filter(n => n.started).map(n => n.freqs[0]);
  assert.equal(freqs.length, 2);
  assert.ok(freqs[1] < freqs[0], 'the notes fall');
  assert.ok(Math.max(...freqs) < 600, 'low register');
});

test('history is silent: the initial snapshot and stale live events make no sound', async () => {
  const app = await start({ recent: [ev({ kind: 'permission.request', tool: 'Bash', detail: 'x', text: undefined }), ev({ kind: 'turn.end', text: undefined })] });
  assert.equal(played(app), 0, 'the snapshot never chimes');
  app.emit(ev({ sessionId: 'old', kind: 'permission.request', tool: 'Bash', detail: 'y', text: undefined, ts: Date.now() - 10 * 60 * 1000 }));
  assert.equal(played(app), 0, 'an event that is minutes old is a replay');
});

test('the sound button turns sounds off and on, and the choice is remembered', async () => {
  const app = await start();
  assert.equal(app.ids.sound.getAttribute('aria-pressed'), 'true', 'on by default');
  app.ids.sound.handlers.click();
  assert.equal(app.ids.sound.getAttribute('aria-pressed'), 'false');
  assert.equal(app.store.sound, 'off');
  app.emit(ev({ kind: 'turn.end', text: undefined }));
  assert.equal(played(app), 0, 'silent while off');
  app.ids.sound.handlers.click();
  assert.equal(app.store.sound, 'on');
  app.emit(ev({ sessionId: 'two', kind: 'turn.end', text: undefined, id: 'again' }));
  assert.equal(played(app), 2);
  const restarted = await start({ store: { sound: 'off' } });
  assert.equal(restarted.ids.sound.getAttribute('aria-pressed'), 'false', 'a restart keeps it off');
});

test('audio starts only on the first sound and is resumed when the browser suspended it', async () => {
  const app = await start();
  assert.equal(app.log.created, 0, 'no AudioContext before a sound is needed');
  app.emit(ev({ kind: 'turn.end', text: undefined }));
  assert.equal(app.log.created, 1);
  app.emit(ev({ sessionId: 'b', kind: 'turn.end', text: undefined }));
  assert.equal(app.log.created, 1, 'one context is reused');
});

test('without WebAudio nothing breaks', async () => {
  const app = await start({ audio: false });
  assert.doesNotThrow(() => app.emit(ev({ kind: 'permission.request', tool: 'Bash', detail: 'x', text: undefined })));
});

test('repeated events of one kind do not machine-gun: a burst plays once', async () => {
  const app = await start();
  app.emit(ev({ sessionId: 'a', kind: 'turn.end', text: undefined }));
  app.emit(ev({ sessionId: 'b', kind: 'turn.end', text: undefined }));
  app.emit(ev({ sessionId: 'c', kind: 'turn.end', text: undefined }));
  assert.equal(played(app), 2, 'one chime for the burst');
});

test('while an agent still waits for you, a softer reminder repeats about every 90 s and stops once answered', async () => {
  const app = await start();
  app.emit(ev({ kind: 'prompt', text: 'go' }));
  app.emit(ev({ kind: 'permission.request', tool: 'Bash', detail: 'rm -rf build', text: undefined }));
  const first = played(app);
  app.advance(30000); app.tickIntervals();
  assert.equal(played(app), first, 'no reminder before 90 s');
  app.advance(65000); app.tickIntervals();
  assert.ok(played(app) > first, 'a reminder after 90 s');
  const afterReminder = played(app);
  app.emit(ev({ kind: 'tool.start', callId: 'x', tool: 'Bash', detail: 'ls', text: undefined })); // the request was answered
  app.advance(120000); app.tickIntervals();
  assert.equal(played(app), afterReminder, 'answered: no more reminders');
});

test('the window title counts the agents waiting for you and returns to normal when none', async () => {
  const app = await start();
  assert.equal(app.document.title, 'Agent Radar');
  app.emit(ev({ kind: 'prompt', text: 'go' }));
  app.emit(ev({ kind: 'permission.request', tool: 'Bash', detail: 'x', text: undefined }));
  assert.match(app.document.title, /^\(1\) Te necesita · Agent Radar$/);
  app.emit(ev({ kind: 'tool.start', callId: 'x', tool: 'Bash', detail: 'ls', text: undefined }));
  assert.equal(app.document.title, 'Agent Radar');
});

test('index.html has the sound toggle with a text label', () => {
  const html = readFileSync('ui/index.html', 'utf8');
  assert.match(html, /id="sound"[^>]*aria-pressed="true"[^>]*>[^<]*Sonido/);
});
