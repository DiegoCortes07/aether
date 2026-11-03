const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync, existsSync } = require('node:fs');
const vm = require('node:vm');

// Retro + branches layer (design/retro-branches): the pieces that need JS. Same fake DOM as the other
// card tests, plus the top-bar status strip (#hud, #minimap) and appendChild for the view-change wipe.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty() {} }; this.className = '';
    this.classList = { add: c => { this.className += ` ${c}`; }, remove: c => { this.className = this.className.split(' ').filter(x => x !== c).join(' '); } };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0]; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  getBoundingClientRect() { return { top: 0 }; }
  focus() {}
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  appendChild(n) { this.append(n); return n; }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') ? (n.className || '').split(' ').includes(selector.slice(1)) : selector === '[data-since]' && n.dataset.since;
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const has = (n, c) => (n.className || '').split(' ').includes(c);
async function start(events, view = 'thread', { reduced = false } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'hud', 'minimap'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = []; const slow = [];
  const viewButtons = ['thread', 'columns'].map(name => { const n = new Node('button'); n.dataset.view = name; return n; });
  const body = new Node();
  const document = {
    body, documentElement: new Node(), getElementById: id => ids[id] || body.children.find(c => c.id === id),
    createElement: tag => { const n = new Node(tag); n.ownerDocument = document; return n; }, createTextNode: text => { const n = new Node('#text'); n.textContent = text; return n; },
    querySelectorAll: selector => selector === '#views button' ? viewButtons : [], addEventListener() {},
  };
  const window = { __TAURI__: {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async name => name === 'get_recent' ? events : name === 'get_usage' ? [] : '' },
  } };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window, location: { hash: '' }, console,
    localStorage: { getItem: k => (k === 'view' ? view : undefined), setItem() {} }, matchMedia: () => ({ matches: reduced }),
    // Short timers (the redraw debounce) run on flush; the 1.2 s "merged" clean-up waits for `settle`.
    setTimeout: (fn, ms) => { (ms >= 1000 ? slow : timers).push(fn); }, setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return {
    view: ids.view, hud: ids.hud, minimap: ids.minimap, body, flush,
    settle() { while (slow.length) slow.shift()(); },
    switchView(name) { viewButtons.find(b => b.dataset.view === name).handlers.click(); flush(); },
    emit(ev) { listeners.get('agent-event')({ payload: ev }); flush(); },
  };
}
let seq = 0;
const T = Date.now();
const ev = (extra = {}) => ({ id: `rt${++seq}`, ts: T, agent: 'claude', sessionId: 'root', kind: 'message', text: 'root reply', model: 'claude-opus', ...extra });
const counts = app => Object.fromEntries(app.hud.children.map(i => [i.dataset.s, Number(i.querySelector('.hud-n')?.textContent ?? i.children[i.children.length - 1].textContent)]));
const walk = n => [n, ...n.children.flatMap(walk)];

test('the top bar counts agents by state, each with its glyph and word, and ticks when a count changes', async () => {
  const app = await start([
    ev({ kind: 'prompt', text: 'work' }),
    ev({ agent: 'codex', sessionId: 'cx', kind: 'prompt', text: 'ask' }),
    ev({ agent: 'codex', sessionId: 'cx', kind: 'permission.request', text: 'cargo test' }),
  ]);
  assert.deepEqual(app.hud.children.map(i => i.dataset.s), ['active', 'waiting', 'finished', 'failed']);
  assert.deepEqual(app.hud.children.map(i => i.textContent.replace(/\s+/g, ' ').trim()), ['… trabajando 1', '? te necesita 1', '0 terminó 0', '1 falló 0']);
  assert.ok(app.hud.children.every(i => !walk(i).some(n => has(n, 'tick'))), 'the first draw does not tick');
  app.emit(ev({ kind: 'turn.end' }));
  const done = app.hud.children.find(i => i.dataset.s === 'finished');
  assert.match(done.textContent, /0 terminó 1/);
  assert.ok(walk(done).some(n => has(n, 'tick')), 'the changed counter ticks');
});

test('the minimap draws one git-graph line per session and a fork for each working sub-agent', async () => {
  const app = await start([ev({ kind: 'prompt', text: 'work' }), ev({ actor: 'Explore', actorId: 'kid', kind: 'prompt', text: 'looking' })]);
  const lines = app.minimap.children.map(l => l.textContent);
  assert.equal(lines.length, 2);
  assert.match(lines[0], /^\* claude\s+…$/);
  assert.match(lines[1], /^\|\\ Explore$/);
  assert.equal(app.minimap.hidden, false);
});

test('every turn carries a stable seven-digit hash, different per turn', async () => {
  const events = [ev({ kind: 'prompt', text: 'one', ts: T - 5000 }), ev({ kind: 'message', text: 'first', ts: T - 4000 }),
    ev({ kind: 'prompt', text: 'two', ts: T - 2000 }), ev({ kind: 'message', text: 'second', ts: T - 1000 })];
  const hashes = app => walk(app.view).filter(n => n.dataset.hash).map(n => n.dataset.hash);
  const app = await start(events);
  const first = hashes(app);
  assert.ok(first.length >= 2, 'turn headers have hashes');
  assert.ok(first.every(h => /^[0-9a-f]{7}$/.test(h)));
  assert.equal(new Set(first).size, first.length, 'one hash per turn');
  const again = await start(events);
  assert.deepEqual(hashes(again), first, 'the same turns hash the same on a fresh start');
  assert.ok(walk(app.view).filter(n => n.dataset.hash).every(n => n.title === `commit ${n.dataset.hash}`));
});

test('a touched file with a line delta gets a decorative diff --stat bar that adds no text to its path', async () => {
  const app = await start([ev({ kind: 'prompt', text: 'edit' }),
    ev({ kind: 'tool.start', callId: 'a', tool: 'Edit', detail: 'ui/a.css (+30/-10)' }), ev({ kind: 'tool.end', callId: 'a', tool: 'Edit' }),
    ev({ kind: 'tool.start', callId: 'b', tool: 'Edit', detail: 'ui/b.js (+5)' }), ev({ kind: 'tool.end', callId: 'b', tool: 'Edit' }),
    ev({ kind: 'tool.start', callId: 'c', tool: 'Edit', detail: 'ui/c.js' }), ev({ kind: 'tool.end', callId: 'c', tool: 'Edit' })]);
  const files = walk(app.view).filter(n => has(n, 'sc-file'));
  const byPath = Object.fromEntries(files.map(f => [f.textContent, f]));
  assert.deepEqual(Object.keys(byPath).sort(), ['ui/a.css', 'ui/b.js', 'ui/c.js'], 'the text of a file is still its path');
  const stat = f => f.children.find(c => has(c, 'sc-stat'));
  assert.deepEqual([stat(byPath['ui/a.css']).dataset.pl, stat(byPath['ui/a.css']).dataset.mn], ['++++++', '--'], '30 added and 10 removed over 8 cells');
  assert.deepEqual([stat(byPath['ui/b.js']).dataset.pl, stat(byPath['ui/b.js']).dataset.mn], ['++++++++', ''], 'only additions fill the bar');
  assert.equal(stat(byPath['ui/c.js']), undefined, 'no delta, no bar');
  assert.equal(stat(byPath['ui/a.css']).attrs['aria-hidden'], 'true');
});

test('a sub-agent that finishes while watched merges once, and one already finished at load does not animate', async () => {
  const kid = { sessionId: 'root', actor: 'Explore', actorId: 'kid' };
  const finishedAtLoad = await start([ev({ kind: 'prompt', text: 'work' }), ev({ ...kid, text: 'done' }), ev({ ...kid, kind: 'turn.end' })]);
  assert.ok(!walk(finishedAtLoad.view).some(n => has(n, 'merged')), 'loading history does not replay the merge');
  const app = await start([ev({ kind: 'prompt', text: 'work' }), ev({ ...kid, text: 'working' })]);
  const child = () => walk(app.view).find(n => has(n, 'thread-child'));
  assert.ok(!has(child(), 'merged'));
  app.emit(ev({ ...kid, kind: 'turn.end' }));
  assert.ok(has(child(), 'merged'), 'finishing merges back');
  app.settle(); app.flush();
  assert.ok(!has(child(), 'merged'), 'the class is dropped after the animation');
});

test('changing view plays the tile wipe; the first view, the same view and reduced motion do not', async () => {
  const app = await start([ev({ kind: 'prompt', text: 'work' })], 'thread');
  assert.equal(app.body.children.length, 0, 'mounting the first view plays nothing');
  app.switchView('columns');
  const wipe = app.body.children.find(n => n.id === 'wipe');
  assert.ok(wipe && has(wipe, 'wipe') && has(wipe, 'go'));
  assert.equal(wipe.children.length, 50, '10 x 5 tiles');
  assert.equal(wipe.attrs['aria-hidden'], 'true');
  app.switchView('columns');
  assert.equal(app.body.children.filter(n => n.id === 'wipe').length, 1, 'the overlay is reused');
  const reduced = await start([ev({ kind: 'prompt', text: 'work' })], 'thread', { reduced: true });
  reduced.switchView('columns');
  assert.equal(reduced.body.children.length, 0, 'reduced motion never builds the overlay');
});

test('retro CSS: pixel face bundled with its licence, stepped frames, bevel buttons, and every animation stops under reduced motion', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  assert.match(css, /@font-face \{ font-family: "Silkscreen"; font-weight: 400; src: url\("fonts\/silkscreen-latin-400-normal\.woff2"\)/);
  assert.match(css, /@font-face \{ font-family: "Silkscreen"; font-weight: 700; src: url\("fonts\/silkscreen-latin-700-normal\.woff2"\)/);
  for (const f of ['silkscreen-latin-400-normal.woff2', 'silkscreen-latin-700-normal.woff2', 'silkscreen-OFL.txt']) assert.ok(existsSync(`ui/fonts/${f}`), f);
  assert.match(css, /\.scard \{ border-radius: 0; clip-path: var\(--notch-4\); \}/);
  assert.match(css, /\.sc-proj::before \{ content: "HEAD → ";/);
  assert.match(css, /\.th\[data-hash\]::after \{ content: attr\(data-hash\);/);
  const reduce = css.slice(css.lastIndexOf('@media (prefers-reduced-motion: reduce)'));
  for (const sel of ['.brand::after', '.hud-i b.tick', '.sc-subs > .thread-child.spawn::after', '.thread-child.merged::after', '.thread-child.merged .thread-child-title .mascot'])
    assert.ok(reduce.includes(sel), `${sel} stops under reduced motion`);
  assert.match(reduce, /\.wipe \{ display: none; \}/);
});

test('the git rail, its square nodes and the sub-agent elbow match the zones where they actually live (inside .sc-content)', async () => {
  const app = await start([ev({ kind: 'prompt', text: 'work' }), ev({ kind: 'message', text: 'reply' })]);
  const card = walk(app.view).find(n => has(n, 'scard'));
  const content = card.children.find(n => has(n, 'sc-content'));
  assert.ok(content, 'zones are wrapped by .sc-content');
  assert.ok(!card.children.some(n => has(n, 'sc-zone')), 'no zone is a direct child of the card any more');
  assert.ok(content.children.some(n => has(n, 'sc-sent')) && content.children.some(n => has(n, 'sc-resp')));

  const css = readFileSync('ui/style.css', 'utf8');
  const rail = '.scard:not(.compact):not(.scard-orphan) > .sc-content';
  const body = selector => { const at = css.indexOf(`${selector} {`); assert.ok(at >= 0, `rule ${selector}`); return css.slice(at, css.indexOf('}', at)); };
  assert.match(body(`${rail} > .sc-zone::after`), /width: 2px; background: var\(--hue\)/, 'rail line in the agent colour');
  const node = body(`${rail} > .sc-zone::before`);
  assert.match(node, /border: 2px solid var\(--hue\)/, 'hollow node');
  assert.doesNotMatch(node, /border-radius/, 'the node is a square pixel');
  assert.match(body(`${rail} > .sc-zone.sc-sent::before`), /background: var\(--hue\)/, 'Sent node is filled');
  assert.match(body(`${rail} > .sc-subs > .thread-child::after`), /border-left: 2px solid var\(--hue\); border-bottom: 2px solid var\(--hue\)/, 'sub-agent elbow');
  assert.match(body(`.scard:not(.compact):not(.scard-orphan):has(> .sc-head[data-state="active"]) > .sc-content > .sc-zone::after`), /animation: rail-flow/, 'a working rail flows');
});
