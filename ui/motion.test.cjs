const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Small movable DOM: identity, layout edges and user/event paths, without dependencies.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty(k, v) { this[k] = v; } };
    this.className = '';
    this.classList = { add: c => { this.className += ` ${c}`; }, remove: c => { this.className = this.className.split(' ').filter(x => x !== c).join(' '); } };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0]; }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  replaceWith(n) { const p = this.parentNode; if (p) { const next = p.children[p.children.indexOf(this) + 1]; this.remove(); p.insertBefore(n, next); } }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { this.text = ''; for (const n of this.children) n.parentNode = null; this.children = []; this.append(...nodes); }
  setAttribute(k, v) { this.attrs[k] = v; }
  addEventListener(k, fn) { this.handlers[k] = fn; }
  getBoundingClientRect() { return { top: this.parentNode?.children.indexOf(this) * 20 || 0 }; }
  animate(frames, options) { (this.animations ||= []).push({ frames, options }); }
  querySelectorAll(s) {
    const matches = n => s.startsWith('.') ? n.className.split(' ').includes(s.slice(1)) : s === '[data-since]' && n.dataset.since;
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(s)]);
  }
  querySelector(s) { return this.querySelectorAll(s)[0] || null; }
}
async function boot({ events = [], usage = [], view = 'thread', reduced = false } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(k => [k, new Node()]));
  const buttons = ['thread', 'columns', 'compact'].map((name, i) => { const n = new Node('button'); n.dataset.view = name; n.offsetLeft = i * 90; n.offsetWidth = 90; return n; });
  ids.views = new Node(); ids.views.append(...buttons);
  const listeners = new Map(), calls = [], timers = new Map(), intervals = []; let timer = 0;
  const document = { body: new Node(), documentElement: new Node(), getElementById: k => ids[k], createElement: t => new Node(t), createTextNode: t => { const n = new Node('#text'); n.textContent = t; return n; }, querySelectorAll: s => s === '#views button' ? buttons : [], addEventListener() {} };
  const tauri = { event: { listen: async (k, fn) => listeners.set(k, fn) }, core: { invoke: async k => { calls.push(k); return k === 'get_recent' ? events : k === 'get_usage' ? usage : k === 'get_claude_usage_status' ? { state: 'available' } : ''; } } };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), { document, window: { __TAURI__: tauri }, location: { hash: '' }, console, localStorage: { getItem: k => k === 'view' ? view : null, setItem() {} }, matchMedia: q => ({ matches: reduced && q.includes('reduced-motion') }), setTimeout: (fn, ms) => { timers.set(++timer, { fn, ms }); return timer; }, clearTimeout: id => timers.delete(id), setInterval: (fn, ms) => intervals.push({ fn, ms }) });
  await new Promise(r => setImmediate(r));
  const flush = (max = 40) => { for (const [id, t] of [...timers]) if (t.ms <= max) { timers.delete(id); t.fn(); } };
  flush();
  return { ids, document, calls, flush, emit(k, payload) { listeners.get(k)({ payload }); flush(); }, tick() { intervals.filter(t => t.ms === 500).forEach(t => t.fn()); } };
}
let seq = 0;
const ev = (x = {}) => ({ id: `motion-${++seq}`, agent: 'claude', sessionId: 'root', ts: Date.now(), kind: 'message', text: 'answer', ...x });
const quota = p => ({ agent: 'claude', windows: [{ label: '5h', windowMins: 300, usedPercent: p, resetsAt: Date.now() + 7200000 }], updatedMs: Date.now() });

test('rail rows, lamps, meter fills and Today split retain identity through events and ticks', async () => {
  const app = await boot({ events: [ev({ kind: 'prompt', text: 'go', ts: Date.now() - 2000 })], usage: [quota(20)] });
  const view = app.ids.view;
  const row = view.querySelector('.ag'), lamp = row.querySelector('.lamp');
  const meter = view.querySelector('.u-row'), fill = meter.querySelector('.u-bar').children[0];
  const today = view.querySelector('.today'), split = today.querySelector('.td-split').children[0];
  app.emit('usage-update', quota(40)); app.tick();
  assert.ok(view.querySelector('.ag') === row, 'stable agent row'); assert.ok(row.querySelector('.lamp') === lamp, 'stable lamp');
  assert.ok(view.querySelector('.u-row') === meter, 'stable window'); assert.ok(meter.querySelector('.u-bar').children[0] === fill, 'stable fill');
  assert.equal(fill.style.width, '40%'); assert.match(meter.textContent, /60% restante/);
  assert.ok(view.querySelector('.today') === today, 'stable Today'); assert.ok(today.querySelector('.td-split').children[0] === split, 'stable split');
  app.emit('agent-event', ev({ kind: 'turn.end' }));
  assert.ok(row.querySelector('.lamp') === lamp); assert.equal(lamp.dataset.state, 'idle');
});
test('nested heading contrast strengthens existing theme tokens without changing the palette', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  assert.match(css, /\.thread-child-title \.mdl\s*\{\s*color: color-mix\(in srgb, var\(--muted\) 75%, var\(--ink\)\)/);
  for (const [state, token] of [['active', 'ok'], ['waiting', 'amber']]) {
    assert.ok(css.includes(`.thread-child-status[data-state="${state}"] { color: color-mix(in srgb, var(--${token}) 75%, var(--ink)); }`));
  }
});

test('near-bottom completion, metadata, usage and ticks retain offset; new content still follows', async () => {
  const app = await boot({ events: [ev({ source: 'gentle-shell', kind: 'prompt', text: 'task' }), ev({ source: 'gentle-shell' })] });
  const scroller = app.ids.view.querySelector('.tscroll');
  const message = scroller.querySelector('.tmsg');
  scroller.scrollHeight = 1000; scroller.clientHeight = 400; scroller.scrollTop = 590;
  app.emit('agent-event', ev({ source: 'gentle-shell', kind: 'turn.end', text: undefined }));
  assert.equal(scroller.scrollTop, 590, 'terminal receipt is ordering only');
  app.emit('agent-event', ev({ source: 'gentle-shell', kind: 'session.start', actorId: 'task-root', text: undefined }));
  assert.equal(scroller.scrollTop, 590, 'text-free metadata is not incoming content');
  app.emit('usage-update', quota(40));
  assert.equal(scroller.scrollTop, 590, 'usage redraw must not follow');
  app.tick(); app.flush();
  assert.equal(scroller.scrollTop, 590, 'timer redraw must not follow');
  assert.equal(scroller.querySelector('.tmsg'), message, 'cached message survives refreshes');
  for (const kind of ['prompt', 'message', 'tool.start', 'tool.end']) {
    scroller.scrollTop = 590;
    app.emit('agent-event', ev({ source: 'gentle-shell', kind, text: kind === 'prompt' || kind === 'message' ? 'new content' : undefined, tool: 'Read', callId: 'follow-read' }));
    assert.equal(scroller.scrollTop, 1000, `${kind} still follows near bottom`);
  }
  scroller.scrollTop = 150;
  app.emit('agent-event', ev({ source: 'gentle-shell', text: 'reader stays above' }));
  assert.equal(scroller.scrollTop, 150, 'incoming content respects a reader away from bottom');
});

test('Columns hides idle providers, restores working providers and preserves waiting/errors', async () => {
  const app = await boot({ view: 'columns', events: [ev({ kind: 'prompt' })] });
  const cols = () => app.ids.view.querySelectorAll('.col').filter(n => !n.hidden);
  assert.equal(cols().length, 1);
  app.emit('agent-event', ev({ agent: 'codex', kind: 'prompt' })); assert.equal(cols().length, 2);
  app.emit('agent-event', ev({ agent: 'codex', kind: 'turn.end' })); assert.equal(cols().length, 1);
  app.emit('agent-event', ev({ agent: 'codex', kind: 'permission.request', tool: 'Bash' })); assert.equal(cols().length, 2);
  app.emit('agent-event', ev({ agent: 'agy', kind: 'error' })); assert.equal(cols().length, 3);
  assert.equal(app.ids.view.firstElementChild.style.gridTemplateColumns.split('minmax').length - 1, 3);
});
test('new Thread messages animate once and survive unrelated redraws', async () => {
  const app = await boot({ events: [ev()] });
  const msg = app.ids.view.querySelector('.tmsg');
  assert.match(msg.className, /message-enter/);
  app.emit('usage-update', quota(30)); // redraw before animationend must not restart it
  msg.handlers.animationend?.();
  assert.ok(app.ids.view.querySelector('.tmsg') === msg);
  assert.doesNotMatch(msg.className, /message-enter/);
  app.emit('agent-event', ev({ text: 'new answer' }));
  const messages = app.ids.view.querySelectorAll('.tmsg');
  assert.equal(messages.length, 2); assert.match(messages[1].className, /message-enter/);
});
test('scroll masks only mark edges with hidden content', async () => {
  const app = await boot();
  for (const cls of ['tscroll', 'rail']) {
    const n = app.ids.view.querySelector(`.${cls}`);
    n.handlers.scroll?.(); assert.equal(n.dataset.scrollTop, 'false'); assert.equal(n.dataset.scrollBottom, 'false');
    n.scrollHeight = 400; n.clientHeight = 100; n.handlers.scroll?.();
    assert.equal(n.dataset.scrollTop, 'false'); assert.equal(n.dataset.scrollBottom, 'true');
    n.scrollTop = 50; n.handlers.scroll(); assert.equal(n.dataset.scrollTop, 'true');
    n.scrollTop = 300; n.handlers.scroll(); assert.equal(n.dataset.scrollBottom, 'false');
  }
});
test('theme transition is toggle-only, lasts 200ms and collector is never invoked', async () => {
  const app = await boot(); const html = app.document.documentElement;
  assert.doesNotMatch(html.className, /theme-transition/);
  app.ids.theme.handlers.click(); assert.match(html.className, /theme-transition/);
  app.flush(199); assert.match(html.className, /theme-transition/);
  app.flush(200); assert.doesNotMatch(html.className, /theme-transition/);
  assert.ok(!app.calls.includes('collector_address'));
});
test('rail priority reorder keeps agent identity and uses no FLIP in reduced motion', async () => {
  for (const reduced of [false, true]) {
    const app = await boot({ reduced }); const rows = app.ids.view.querySelectorAll('.ag');
    const codex = rows.find(n => n.textContent.includes('Codex'));
    app.emit('agent-event', ev({ agent: 'codex', kind: 'prompt' }));
    assert.ok(app.ids.view.querySelector('.ag') === codex, 'working provider moves first with its original row');
    assert.equal(!!codex.animations?.length, !reduced);
  }
});
test('view selector slides its indicator to the publicly selected button without adding a view crossfade', async () => {
  const app = await boot(); const selector = app.ids.views;
  assert.equal(selector.style['--selection-x'], '0px');
  await selector.children[1].handlers.click();
  assert.equal(selector.style['--selection-x'], '90px');
  assert.equal(selector.style['--selection-width'], '90px');
  assert.equal(app.document.body.dataset.view, 'columns');
  assert.equal(selector.children[1].attrs['aria-pressed'], 'true');
});

test('selected CSS motion is opt-in for theme, reduced-motion safe, and collector markup is absent', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  assert.match(css, /:root\.theme-transition[\s\S]*transition-duration: 200ms/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)[\s\S]*transition: none !important; animation: none !important/);
  for (const selector of ['.message-enter', '.u-warn', '.usage-pop:not([hidden])', '.td-split i', '[data-scroll-top="true"]']) assert.ok(css.includes(selector), selector);
  assert.doesNotMatch(readFileSync('ui/index.html', 'utf8'), /id="collector"/);
});

test('nested disclosure hierarchy uses theme tokens, focus styling and explicit scroll anchoring', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  assert.match(css, /\.thread-child \{[^}]*border: 1px solid var\(--rule\)[^}]*background: var\(--sheet\)/);
  assert.match(css, /\.thread-child::after \{[^}]*border-top: 1px solid var\(--rule\)/);
  assert.match(css, /\.thread-child-role \{[^}]*color: var\(--k-agent\)/);
  assert.match(css, /\.thread-child-identity, \.thread-child-note \{[^}]*overflow-wrap: anywhere/);
  assert.match(css, /\.thread-child > summary:focus-visible \{[^}]*outline: 2px solid/);
  assert.match(css, /\.tscroll \{ overflow-anchor: none; \}/);
});

test('Usage popover shares rail reset duration and leaves expired windows honest', async () => {
  const app = await boot({ usage: [quota(30)] }); app.ids.usage.handlers.click();
  assert.match(app.ids['usage-pop'].textContent, /reinicia en 2h 00m/);
  app.emit('usage-update', { ...quota(100), windows: [{ ...quota(100).windows[0], resetsAt: 1 }] });
  assert.match(app.ids['usage-pop'].textContent, /ventana reiniciada/); assert.doesNotMatch(app.ids['usage-pop'].textContent, /reinicia en \d/);
});

test('thread and columns have small motion: flowing rail, attention breathing, column sweep, soft entrances', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  for (const name of ['rail-flow', 'node-pulse', 'attn-breathe', 'attn-blink', 'col-sweep', 'item-in-soft']) assert.ok(css.includes(`@keyframes ${name}`), name);
  assert.ok(css.includes('.scard:not(.compact):not(.scard-orphan):has(> .sc-head[data-state="active"]) > .sc-zone::after {'), 'working rail flows');
  assert.ok(css.includes('.ask:not([data-resolved="1"]) { animation: attn-breathe'), 'an open request breathes');
  assert.ok(css.includes('.sc-head[data-state="waiting"] .sc-state { animation: attn-blink'), 'the waiting word blinks');
  assert.ok(css.includes('.col[data-state="active"] .col-head::after'), 'working column sweep');
  assert.ok(css.includes('.col[data-state="waiting"] .col-head { animation: attn-breathe'), 'waiting column breathes');
  assert.ok(css.includes('.scard .msg.in, .scard .tool.in { animation: item-in-soft'), 'soft entrance');
  assert.ok(css.includes('.u-bar i { transition: width 0.6s'), 'meters glide');
  assert.ok(css.includes('#sound[aria-pressed="false"]'), 'sound toggle off state');
  assert.ok(/@media \(prefers-reduced-motion: reduce\)[^}]*\*[^}]*animation: none !important/.test(css), 'reduced motion switches every animation off');
});
