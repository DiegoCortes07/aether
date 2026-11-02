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
  append(...nodes) { this.children.push(...nodes); }
  replaceChildren(...nodes) { this.text = ''; this.children = nodes; }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
async function start({ status = { state: 'waitingForStatusline', lastReceivedMs: null }, usage = [], duringStatus } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'show-text'].map(id => [id, new Node()]));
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

test('startup shows Claude waiting in popup and Thread without inventing a meter', async () => {
  const app = await start();
  assert.ok(app.calls.includes('get_claude_usage_status'));
  assert.match(app.ids['usage-pop'].textContent, /Waiting for Claude Code status line/);
  assert.match(app.ids.view.textContent, /Waiting for Claude Code status line/);
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 0);
});
test('no-limits observation is distinct; genuine quota survives later no-limits payloads', async () => {
  const app = await start({ status: { state: 'connectedWithoutLimits', lastReceivedMs: 1700000000000 } });
  assert.match(app.ids['usage-pop'].textContent, /Status line received; no quota limits reported/);
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 0);
  app.emit('usage-update', quota());
  app.emit('claude-usage-status', { state: 'available', lastReceivedMs: 1700000000001 });
  assert.match(app.ids['usage-pop'].textContent, /37% used · 63% left/);
  const stamp = new Date(1700000000000).toLocaleString();
  assert.ok(app.ids['usage-pop'].textContent.includes(`Last quota report: ${stamp}`));
  app.emit('claude-usage-status', { state: 'connectedWithoutLimits', lastReceivedMs: 1700000000002 });
  assert.match(app.ids['usage-pop'].textContent, /no quota limits reported/);
  assert.match(app.ids['usage-pop'].textContent, /37% used · 63% left/);
  assert.ok(app.ids['usage-pop'].textContent.includes(stamp));
});
test('startup renders reported Claude quota without waiting for another event', async () => {
  const app = await start({ status: { state: 'available', lastReceivedMs: 1700000000000 }, usage: [quota()] });
  assert.match(app.ids.view.textContent, /37% used · 63% left/);
  assert.match(app.ids['usage-pop'].textContent, /37% used · 63% left/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /Waiting for Claude Code/);
});
test('fractional Claude quota uses complementary integers in popup and Thread', async () => {
  const report = quota();
  report.windows[0].usedPercent = 37.5;
  const app = await start({ usage: [report] });
  for (const surface of [app.ids.view, app.ids['usage-pop']]) {
    assert.match(surface.textContent, /38% used · 62% left/);
    assert.equal(surface.querySelector('.u-pct').textContent, '38%');
  }
});
test('live status wins over an initial status response in flight', async () => {
  const app = await start({ duringStatus: listeners => listeners.get('claude-usage-status')({ payload: { state: 'connectedWithoutLimits', lastReceivedMs: 1700000000000 } }) });
  assert.match(app.ids['usage-pop'].textContent, /no quota limits reported/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /Waiting for Claude Code/);
});
test('preserves Codex percentages and expired windows without asserting fresh quota', async () => {
  const app = await start({ usage: [quota('codex'), quota('claude', 1)] });
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-pct').map(n => n.textContent).join('|'), '—|37%');
  assert.match(app.ids['usage-pop'].textContent, /window reset/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /63% left/);
});
