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

test('startup keeps Claude and Codex visible while waiting for their first reading', async () => {
  const app = await start();
  assert.ok(app.calls.includes('get_claude_usage_status'));
  assert.match(app.ids['usage-pop'].textContent, /Esperando la línea de estado de Claude Code/);
  assert.match(app.ids.view.textContent, /Esperando la línea de estado/);
  assert.match(app.ids.view.textContent, /Esperando a Codex/);
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 0);
  assert.equal(app.ids.view.querySelectorAll('.u-row').length, 0);
});

test('Thread has only density controls above it and keeps usage and Today in the right rail', async () => {
  const app = await start({ usage: [quota()] });
  const main = app.ids.view.querySelector('.tmain');
  assert.ok(main, 'thread main column');
  assert.equal(main.children.length, 2, 'only density controls above the thread');
  assert.match(main.children[0].className, /thread-density/);
  assert.match(main.children[1].className, /tscroll/);
  assert.equal(app.ids.view.querySelectorAll('.top-wrap').length, 0);

  const rail = app.ids.view.querySelector('.rail');
  assert.ok(rail, 'right rail');
  assert.equal(rail.querySelectorAll('.usage-top').length, 1, 'usage cards live in the rail');
  const last = rail.children[rail.children.length - 1];
  assert.match(last.className, /rail-today/, 'Today stays at the bottom of the rail');
});
test('no-limits observation is distinct; genuine quota survives later no-limits payloads', async () => {
  const app = await start({ status: { state: 'connectedWithoutLimits', lastReceivedMs: 1700000000000 } });
  assert.match(app.ids['usage-pop'].textContent, /Línea de estado recibida; no se informaron límites de cuota/);
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-row').length, 0);
  app.emit('usage-update', quota());
  app.emit('claude-usage-status', { state: 'available', lastReceivedMs: 1700000000001 });
  assert.match(app.ids['usage-pop'].textContent, /37% usado · 63% restante/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /Último informe de cuota/);
  app.emit('claude-usage-status', { state: 'connectedWithoutLimits', lastReceivedMs: 1700000000002 });
  assert.match(app.ids['usage-pop'].textContent, /no se informaron límites de cuota/);
  assert.match(app.ids['usage-pop'].textContent, /37% usado · 63% restante/);
});
test('startup renders reported Claude quota without waiting for another event', async () => {
  const app = await start({ status: { state: 'available', lastReceivedMs: 1700000000000 }, usage: [quota()] });
  assert.match(app.ids.view.textContent, /37% usado · 63% restante/);
  assert.match(app.ids['usage-pop'].textContent, /37% usado · 63% restante/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /Esperando la línea de estado de Claude Code/);
});
test('fractional Claude quota uses complementary integers in popup and Thread', async () => {
  const report = quota();
  report.windows[0].usedPercent = 37.5;
  const app = await start({ usage: [report] });
  for (const surface of [app.ids.view, app.ids['usage-pop']]) {
    assert.match(surface.textContent, /38% usado · 62% restante/);
    assert.equal(surface.querySelector('.u-pct').textContent, '38%');
  }
});
test('live status wins over an initial status response in flight', async () => {
  const app = await start({ duringStatus: listeners => listeners.get('claude-usage-status')({ payload: { state: 'connectedWithoutLimits', lastReceivedMs: 1700000000000 } }) });
  assert.match(app.ids['usage-pop'].textContent, /no se informaron límites de cuota/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /Esperando la línea de estado de Claude Code/);
});
test('preserves Codex percentages and expired windows without asserting fresh quota', async () => {
  const app = await start({ usage: [quota('codex'), quota('claude', 1)] });
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-pct').map(n => n.textContent).join('|'), '—|37%');
  assert.match(app.ids['usage-pop'].textContent, /ventana reiniciada/);
  assert.match(app.ids['usage-pop'].textContent, /37% usado · 63% restante/); // Codex shows used and left like Claude
});

const meter = (usedPercent, minsToReset) => ({ agent: 'codex', updatedMs: Date.now(), windows: [{ label: '5h', usedPercent, resetsAt: Date.now() + minsToReset * 60000, windowMins: 300 }] });

test('a meter shows used, left and reset duration without unsupported pace claims', async () => {
  const app = await start({ usage: [meter(9, 254)] });
  const text = app.ids['usage-pop'].textContent;
  assert.match(text, /9% usado · 91% restante/);
  assert.match(text, /reinicia en 4h 14m/);
  assert.doesNotMatch(text, /On pace|by reset|Not enough data|Steady/);
  assert.equal(app.ids['usage-pop'].querySelectorAll('.u-fc').length, 0);
});

test('a warning appears only when the current pace will exhaust the quota before it resets', async () => {
  const app = await start({ usage: [meter(90, 240)] });
  const warn = app.ids['usage-pop'].querySelector('.u-fc');
  assert.ok(warn, 'warning shown');
  assert.match(warn.textContent, /agotará/);
  assert.match(app.ids['usage-pop'].textContent, /reinicia en 4h 00m/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /On pace/);
});

test('the rail card flags a forecast that will exhaust the quota before it resets', async () => {
  const app = await start({ usage: [meter(85, 60)] });
  const warn = app.ids.view.querySelector('.u-warn');
  assert.ok(warn, 'warning marker on the compact card');
  assert.equal(warn.textContent, '!');
  assert.match(warn.title, /agotará/);
});

test('the rail always keeps Claude and Codex and adds other agents only when they report', async () => {
  const app = await start({ usage: [meter(9, 254)] });
  const cards = app.ids.view.querySelectorAll('.u-agent');
  assert.equal(cards.length, 2);
  const text = cards.map((c) => c.textContent).join('|');
  assert.match(text, /Claude Code[\s\S]*Esperando la línea de estado/);
  assert.match(text, /Codex[\s\S]*9% usado/);
  assert.equal(cards.filter((c) => /Antigravity/.test(c.textContent)).length, 0);
});

test('each rail meter shows what is left and when its window resets', async () => {
  const app = await start({ usage: [meter(37, 130)] });
  const card = app.ids.view.querySelectorAll('.u-agent').find((c) => /Codex/.test(c.textContent));
  assert.equal(card.querySelector('.u-rem').textContent, '63% restante');
  assert.match(card.querySelector('.u-reset').textContent, /reinicia en 2h 10m/);
});

test('OpenCode is not part of the usage view while it is switched off', async () => {
  const app = await start({ usage: [meter(9, 254)] });
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /OpenCode/);
  assert.doesNotMatch(app.ids.view.textContent, /Estadísticas de OpenCode|Cuota no expuesta/);
});

const agyQuota = () => ({ agent: 'agy', updatedMs: Date.now(), windows: [
  { label: 'Gemini 4 Argon · weekly', usedPercent: 17, resetsAt: Date.now() + 4 * 86400000, windowMins: 10080 },
  { label: 'Gemini Models · 5h', usedPercent: 1, resetsAt: Date.now() + 3600000, windowMins: 300 },
  { label: 'Claude and GPT models · 5h', usedPercent: 5, resetsAt: Date.now() + 3600000, windowMins: 300 },
] });

test('Antigravity shows what is left for each model group, Argon first', async () => {
  const app = await start({ usage: [agyQuota()] });
  const text = app.ids['usage-pop'].textContent;
  assert.match(text, /Gemini 4 Argon · weekly[\s\S]*17% usado · 83% restante/);
  assert.match(text, /Gemini Models · 5h[\s\S]*1% usado · 99% restante/);
  assert.match(text, /Claude and GPT models · 5h[\s\S]*5% usado · 95% restante/);
  assert.ok(text.indexOf('Gemini 4 Argon') < text.indexOf('Gemini Models'));
  assert.doesNotMatch(text, /no supported way|Not available yet/);
  assert.equal(app.ids.view.querySelectorAll('.u-row').length >= 3, true, 'also visible in Thread');
});

test('Antigravity before its first reading says it is waiting, not that it cannot be read', async () => {
  const app = await start({ usage: [] });
  const text = app.ids['usage-pop'].textContent;
  assert.match(text, /Antigravity[\s\S]*Esperando a Antigravity/);
  assert.doesNotMatch(text, /no supported way/);
});

test('the usage popover draws a line of the next 24 h with a tick where each window resets', async () => {
  const app = await start({ usage: [quota('claude', Date.now() + 3 * 3600000), quota('codex', Date.now() + 40 * 3600000)] });
  const line = app.ids['usage-pop'].querySelector('.rl');
  assert.ok(line, 'reset line');
  const ticks = line.querySelectorAll('.rl-tick');
  assert.equal(ticks.length, 1, 'only windows that reset within 24 h appear');
  assert.match(ticks[0].textContent, /↻ Claude Code 5h/);
  assert.match(line.textContent, /ahora/);
});

test('without a reset in the next 24 h the line says so', async () => {
  const app = await start({ usage: [quota('claude', Date.now() + 40 * 3600000)] });
  const line = app.ids['usage-pop'].querySelector('.rl');
  assert.equal(line.querySelectorAll('.rl-tick').length, 0);
  assert.match(line.textContent, /Ningún límite se reinicia en las próximas 24 h/);
});

test('meters are segmented like a CLI bar and the forecast is marked with a triangle', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  assert.ok(css.includes('.u-bar { -webkit-mask-image: repeating-linear-gradient(90deg'), 'segmented bar');
  assert.ok(css.includes('.u-fc::before { content: "▲ "; }'), 'forecast marker');
  assert.ok(css.includes('.rl-tick::after'), 'reset tick');
});

test('a quota reading keeps its source one hover away, not on the card, and an absent agent is never zero', async () => {
  const codex = { ...quota('codex', Date.now() + 3600000), source: 'Codex app-server' };
  const app = await start({ usage: [codex] });
  assert.doesNotMatch(app.ids.view.textContent, /informe del proveedor|app-server/);
  assert.doesNotMatch(app.ids['usage-pop'].textContent, /informe del proveedor|app-server/);
  const section = app.ids['usage-pop'].querySelectorAll('.u-agent').find((n) => /Codex/.test(n.textContent));
  assert.match(section.title, /Codex app-server/, 'the source is the hover text of its section');
  assert.match(app.ids.view.textContent, /Esperando la línea de estado/);
  assert.doesNotMatch(app.ids.view.textContent, /Claude Code · 0 %/);
});
