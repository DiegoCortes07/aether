const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Minimal DOM for exercising the real app through buttons and Tauri events.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty() {} }; this.classList = { add() {}, remove() {} };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
async function start({ status = { state: 'waitingForStatusline', lastReceivedMs: null }, usage = [], duringStatus } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(); const calls = []; const timers = [];
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node(); n.textContent = text; return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async name => {
      calls.push(name);
      if (name === 'get_claude_usage_status') { duringStatus?.(listeners); return status; }
      return name === 'get_usage' ? usage : name === 'get_recent' ? [] : '';
    } },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri }, location: { hash: '' }, console,
    localStorage: { getItem() {}, setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); return timers.length; }, setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  ids.usage.handlers.click();
  return { ids, calls, listeners, flush, emit(name, payload) { assert.ok(listeners.has(name), `subscribed to ${name}`); listeners.get(name)({ payload }); flush(); } };
}
const quota = (agent = 'claude', resetsAt = Date.now() + 3600000) => ({ agent, updatedMs: 1700000000000, windows: [{ label: '5h', usedPercent: 37, resetsAt, windowMins: 300 }] });

const waiting = oauth => ({ state: 'waitingForStatusline', lastReceivedMs: null, oauth });

test('a failed OAuth poll replaces the status line hint with its named status', async () => {
  const cases = [
    [{ state: 'tokenExpired' }, /Token caducado: abre Claude Code para renovarlo/],
    [{ state: 'noCredentials' }, /Sin acceso OAuth/],
    [{ state: 'noOauthToken' }, /Sin acceso OAuth/],
    [{ state: 'unauthorized' }, /Sin acceso OAuth/],
    [{ state: 'rateLimited', retryInMins: 10 }, /Límite de consultas, reintento en 10 min/],
  ];
  for (const [oauth, pattern] of cases) {
    const app = await start({ status: waiting(oauth) });
    assert.match(app.ids['usage-pop'].textContent, pattern, oauth.state);
    assert.match(app.ids.view.textContent, pattern, oauth.state);
    assert.doesNotMatch(app.ids['usage-pop'].textContent, /Esperando la línea de estado/, oauth.state);
    assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 0, 'never a fabricated 0 %');
  }
});

test('an OAuth snapshot renders like a status line one and a later failure is announced live', async () => {
  const app = await start({ usage: [{ ...quota(), source: 'Claude OAuth' }] });
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 1);
  app.emit('claude-usage-status', waiting({ state: 'rateLimited', retryInMins: 20 }));
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 1, 'the last good snapshot stays');
});

test('a successful or absent OAuth status keeps the existing waiting hint', async () => {
  for (const oauth of [undefined, { state: 'ok' }]) {
    const app = await start({ status: waiting(oauth) });
    assert.match(app.ids['usage-pop'].textContent, /Esperando la línea de estado de Claude Code/);
  }
});
