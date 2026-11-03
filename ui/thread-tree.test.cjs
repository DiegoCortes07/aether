const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Exercise the shipped app via its Tauri event interface, not private grouping state.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {};
    this.style = { setProperty() {} }; this.classList = { add() {}, remove() {} };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get firstElementChild() { return this.children[0]; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  replaceWith(n) { const p = this.parentNode; if (p) { const i = p.children.indexOf(this); this.remove(); p.insertBefore(n, p.children[i]); } }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  getBoundingClientRect() { return { top: 0 }; }
  scrollIntoView() { throw new Error('unexpected completion navigation'); }
  scrollTo() { throw new Error('unexpected completion scroll'); }
  focus() { throw new Error('unexpected completion focus'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(key, value) { this.attrs[key] = value; }
  addEventListener(name, fn) { this.handlers[name] = fn; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') ? (n.className || '').split(' ').includes(selector.slice(1)) : selector === '[data-since]' && n.dataset.since;
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
async function start(events, view, now) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = []; const intervals = [];
  const Clock = now === undefined ? Date : class extends Date {
    constructor(...args) { super(...(args.length ? args : [now])); }
    static now() { return now; }
  };
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node(); n.textContent = text; return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async name => name === 'get_recent' ? events : name === 'get_usage' ? [] : '' },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri }, location: { hash: '' }, console, Date: Clock,
    localStorage: { getItem: (k) => (k === 'view' ? view : undefined), setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); }, setInterval(fn, ms) { if (ms === 500) intervals.push(fn); },
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return { view: ids.view, emit(ev) { listeners.get('agent-event')({ payload: ev }); flush(); }, advance(ms) { now += ms; intervals.forEach(fn => fn()); flush(); } };
}
let seq = 0;
const event = (extra = {}) => ({ id: `e${++seq}`, ts: Date.now(), agent: 'claude', sessionId: 'root', kind: 'message', text: 'root reply', model: 'claude-opus', ...extra });
const child = (actorId, extra = {}) => event({ actor: 'Explore', actorId, text: `child ${actorId}`, model: 'claude-sonnet', ...extra });

for (const kind of ['turn.end', 'session.end', 'error']) test(`${kind} lifts the finished native root above running work without navigating, even near bottom`, async () => {
  const now = Date.now();
  const app = await start([event({ sessionId: 'first', text: 'first-root', ts: now - 2000 }), event({ sessionId: 'second', text: 'second-root', ts: now - 1000 })], undefined, now);
  const scroller = app.view.querySelector('.tscroll');
  scroller.scrollHeight = 1000; scroller.clientHeight = 400; scroller.scrollTop = 590;
  const message = app.view.querySelectorAll('.tmsg')[1];
  app.emit(event({ kind, sessionId: 'second', text: undefined, ts: now }));
  assert.deepEqual(app.view.querySelectorAll('.tmsg').map(n => n.textContent), ['second-root', 'first-root']);
  assert.equal(scroller.scrollTop, 590, 'completion must not follow bottom');
  assert.equal(app.view.querySelectorAll('.tmsg')[0], message);
});

test('Claude actor completion orders siblings and ancestor family, preserving collapse and other work', async () => {
  const now = Date.now();
  const app = await start([
    event({ kind: 'tool.start', tool: 'Read', callId: 'root-read', ts: now - 5000 }),
    event({ kind: 'subagent.start', tool: 'Explore', callId: 'a', ts: now - 4000 }),
    child('a', { text: 'actor-a', ts: now - 3000 }), child('b', { ts: now - 2000 }),
    event({ sessionId: 'other', text: 'other-root', ts: now - 1000 }),
  ], undefined, now);
  const a = app.view.querySelectorAll('.thread-child')[0]; a.open = false; a.handlers.toggle();
  const message = a.querySelector('.tmsg');
  const scroller = app.view.querySelector('.tscroll'); scroller.scrollHeight = 2000; scroller.clientHeight = 400; scroller.scrollTop = 150;
  app.emit(event({ kind: 'subagent.end', callId: 'a', text: undefined, ts: now }));
  const children = app.view.querySelectorAll('.thread-child');
  assert.deepEqual(children.map(n => n.dataset.identity), ['b', 'a']);
  assert.equal(children[1], a, 'native disclosure node survives reorder');
  assert.equal(children[1].open, false); assert.equal(children[1].querySelector('.tmsg'), message);
  assert.match(scroller.children[0].textContent, /other-root/);
  assert.equal(scroller.scrollTop, 150);
  assert.equal(app.view.querySelectorAll('.thread-root').find(n => /Read/.test(n.textContent)).querySelectorAll('.live').length, 1);
});

test('recursive cross-provider Gentle completion lifts the finished family above running work and moves the child after siblings; ticks and metadata do not reorder', async () => {
  const now = Date.now();
  const gentle = { source: 'gentle-shell' };
  const work = { ...gentle, sessionId: 'work', parentSessionId: 'root', actor: 'work', actorId: 'task-work' };
  const verify = { ...gentle, agent: 'codex', sessionId: 'verify', parentSessionId: 'work', actor: 'verify', actorId: 'task-verify' };
  const app = await start([
    event({ ...gentle, ts: now - 6000 }),
    event({ ...work, text: 'work-message', ts: now - 5000 }),
    event({ ...verify, text: 'verify-message', ts: now - 4000 }),
    event({ ...gentle, sessionId: 'sibling', parentSessionId: 'root', actor: 'work', actorId: 'sibling-task', ts: now - 3000 }),
    event({ ...gentle, sessionId: 'other', text: 'other-root', ts: now - 2000 }),
  ], undefined, now);
  const order = () => app.view.querySelectorAll('.thread-child').map(n => n.dataset.identity);
  app.emit(event({ ...verify, kind: 'turn.end', text: undefined, ts: now }));
  assert.deepEqual(order(), ['sibling-task', 'task-work', 'task-verify']);
  const scroller = app.view.querySelector('.tscroll');
  const settledFirst = () => scroller.textContent.indexOf('verify-message') < scroller.textContent.indexOf('other-root');
  assert.ok(settledFirst(), 'the ended family sits above the session still running');
  const before = scroller.textContent;
  app.advance(1000);
  app.emit(event({ ...work, kind: 'session.start', text: undefined, model: 'gpt-work', ts: now + 1000 }));
  assert.deepEqual(order(), ['sibling-task', 'task-work', 'task-verify']);
  assert.ok(settledFirst());
  assert.equal(app.view.querySelectorAll('.tmsg').filter(n => n.textContent === 'verify-message').length, 1);
  assert.ok(before.includes('verify-message'));
});

test('child status follows existing quiet expiry on ticks without moving or replacing its disclosure', async () => {
  const now = Date.now();
  const app = await start([event({ ts: now }), child('a', { kind: 'tool.end', callId: 'read', tool: 'Read', text: undefined, ts: now }), child('b', { ts: now })], undefined, now);
  const a = app.view.querySelector('.thread-child');
  assert.equal(a.querySelector('.thread-child-status').textContent, 'trabajando');
  app.advance(21000);
  assert.equal(app.view.querySelector('.thread-child'), a);
  assert.equal(a.querySelector('.thread-child-status').textContent, 'inactivo');
  assert.deepEqual(app.view.querySelectorAll('.thread-child').map(n => n.dataset.identity), ['a', 'b']);
});

test('terminal receipt order wins over start time and tied timestamps, and ticks never shuffle it', async () => {
  const now = Date.now();
  const app = await start([event({ sessionId: 'a', text: 'root-a', ts: now - 2000 }), event({ sessionId: 'b', text: 'root-b', ts: now - 1000 })], undefined, now);
  const order = () => app.view.querySelectorAll('.tmsg').map(n => n.textContent);
  app.emit(event({ sessionId: 'b', kind: 'session.end', text: undefined, ts: now }));
  assert.deepEqual(order(), ['root-b', 'root-a']);
  app.emit(event({ sessionId: 'a', kind: 'session.end', text: undefined, ts: now }));
  assert.deepEqual(order(), ['root-b', 'root-a']);
  app.advance(2000);
  assert.deepEqual(order(), ['root-b', 'root-a']);
  app.emit(event({ sessionId: 'a', text: 'late text', ts: now + 1 }));
  assert.deepEqual(order(), ['root-b', 'root-a', 'late text']);
  assert.equal(app.view.querySelectorAll('.live').length, 0, 'late output does not revive finished work');
});

test('tool completion and active late identity do not move a root family; messages preserve scroll', async () => {
  const now = Date.now();
  const app = await start([
    event({ source: 'gentle-shell', kind: 'tool.start', callId: 'read', tool: 'Read', ts: now - 2000 }),
    event({ sessionId: 'second', text: 'second-root', ts: now - 1000 }),
  ], undefined, now);
  const scroller = app.view.querySelector('.tscroll'); scroller.scrollHeight = 1000; scroller.clientHeight = 400; scroller.scrollTop = 590;
  app.emit(event({ source: 'gentle-shell', kind: 'tool.end', callId: 'read', tool: 'Read', status: 'ok', text: undefined, ts: now }));
  assert.match(scroller.children[1].textContent, /second-root/);
  assert.equal(scroller.scrollTop, 590, 'ordinary content preserves the reading position');
  app.emit(event({ source: 'gentle-shell', kind: 'session.start', actorId: 'identity', text: undefined, ts: now + 1 }));
  assert.match(scroller.children[1].textContent, /second-root/);
});

test('Claude children nest under the explicit session with separate sibling identities and models', async () => {
  const app = await start([event(), child('a'), child('b')]);
  const session = app.view.querySelector('.thread-session');
  assert.ok(session, 'session-level orchestrator container');
  const children = session.querySelectorAll('.thread-child');
  assert.equal(children.length, 2);
  assert.deepEqual(children.map(n => n.dataset.identity), ['a', 'b']);
  assert.match(session.querySelector('.thread-root').textContent, /opus/);
  for (const c of children) {
    assert.match(c.textContent, /sonnet/);
    assert.doesNotMatch(c.textContent, /opus/);
    assert.equal(c.tag, 'details');
    assert.equal(c.open, false, 'sub-agents start as compact cards inside the session card');
  }
  children[0].open = true;
  children[0].handlers.toggle({ target: children[0] });
  app.emit(child('b', { text: 'another reply' }));
  assert.equal(app.view.querySelectorAll('.thread-child')[0].open, true, 'expansion survives redraw');
  assert.equal(app.view.querySelectorAll('.thread-child')[1].open, false, 'sibling stays compact');
});
test('child without an observed root remains explicitly unlinked; later exact root can link it', async () => {
  const app = await start([child('a')]);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
  assert.match(app.view.querySelector('.thread-child').textContent, /Padre no observado/);
  app.emit(event());
  assert.equal(app.view.querySelector('.thread-session').querySelectorAll('.thread-child').length, 1);
});
test('Pi separate child sessions stay distinct and unlinked despite matching time and model', async () => {
  const app = await start([event({ source: 'gentle-shell' }), child(null, { sessionId: 'pi-a', source: 'gentle-shell' }), child(null, { sessionId: 'pi-b', source: 'gentle-shell' })]);
  const children = app.view.querySelectorAll('.thread-child');
  assert.equal(children.length, 2);
  assert.deepEqual(children.map(n => n.dataset.identity), ['pi-a', 'pi-b']);
  for (const c of children) assert.match(c.textContent, /Padre no observado/);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
});
test('Gentle Shell explicit parents nest recursively even when children arrive first', async () => {
  const app = await start([
    child('verify-task', { source: 'gentle-shell', sessionId: 'grandchild', parentSessionId: 'worker', actor: 'verify', model: 'gpt-verify' }),
    child('work-task', { source: 'gentle-shell', sessionId: 'worker', parentSessionId: 'root', actor: 'work', model: 'gpt-work' }),
  ]);
  assert.match(app.view.textContent, /Padre no observado/);
  app.emit(event({ source: 'gentle-shell' }));
  const session = app.view.querySelector('.thread-session');
  const work = session.querySelectorAll('.thread-child').find(n => n.dataset.identity === 'work-task');
  assert.ok(work); assert.match(work.textContent, /work.*gpt-work/s);
  const verify = work.querySelector('.thread-child');
  assert.equal(verify.dataset.identity, 'verify-task'); assert.match(verify.textContent, /verify.*gpt-verify/s);
  assert.doesNotMatch(session.textContent, /Padre no observado/);
});
test('Gentle Shell lineage crosses model providers and preserves exact task identity and reported role', async () => {
  const app = await start([
    event({ agent: 'codex', source: 'gentle-shell', model: 'gpt-root' }),
    child('agent-work-task', { agent: 'claude', source: 'gentle-shell', sessionId: 'worker', parentSessionId: 'root', actor: 'work' }),
  ]);
  app.emit(child('agent-work-task', { source: 'gentle-shell', sessionId: 'worker', actor: undefined, text: 'follow-up' }));
  const session = app.view.querySelector('.thread-session');
  assert.ok(session); assert.match(session.textContent, /gpt-root/);
  const nested = session.querySelector('.thread-child');
  assert.equal(nested.dataset.identity, 'agent-work-task');
  assert.equal(nested.children[0].querySelector('.thread-child-role').textContent, 'work');
  assert.equal(nested.children[0].querySelector('.mdl').textContent, 'sonnet');
  assert.equal(nested.children[0].querySelector('.thread-child-identity').textContent, 'agent-work-task');
  assert.match(nested.textContent, /follow-up/);
});

test('late Gentle Shell metadata reparents the exact existing message without a new chat or turn', async () => {
  const now = Date.now();
  const generic = { source: 'gentle-shell', sessionId: 'child', actor: 'subagent', actorId: undefined, model: undefined, ts: now - 1000 };
  const app = await start([
    event({ source: 'gentle-shell', ts: now - 2000 }),
    child(null, { ...generic, text: 'child-visible' }),
    child(null, { ...generic, kind: 'turn.end', text: undefined }),
  ], undefined, now);
  const message = app.view.querySelectorAll('.tmsg').find(n => n.textContent === 'child-visible');
  const beforeToday = app.view.querySelector('.today').textContent;
  const beforeChats = app.view.querySelectorAll('.tg').length;
  const childNode = app.view.querySelector('.thread-child');
  childNode.open = false; childNode.handlers.toggle();
  app.emit(child('task-child', { ...generic, actorId: 'task-child', actor: 'verify', parentSessionId: 'root', kind: 'session.start', text: undefined, model: 'claude-sonnet', ts: now }));
  const session = app.view.querySelector('.thread-session');
  assert.ok(session, 'metadata reparents the observed child under its exact root');
  const nested = session.querySelector('.thread-child');
  assert.equal(nested.dataset.identity, 'task-child');
  assert.equal(nested.children[0].querySelector('.thread-child-role').textContent, 'verify');
  assert.equal(nested.children[0].querySelector('.mdl').textContent, 'sonnet');
  assert.equal(nested.children[0].querySelector('.thread-child-identity').textContent, 'task-child');
  assert.equal(nested.children[0].querySelector('.thread-child-status').textContent, 'inactivo');
  assert.equal(nested.open, false, 'fold state remains attached to the actual session');
  assert.ok(nested.querySelector('.tmsg') === message, 'original conversation message DOM survives adoption');
  assert.equal(app.view.querySelectorAll('.tmsg').filter(n => n.textContent === 'child-visible').length, 1);
  assert.equal(app.view.querySelectorAll('.tg').length, beforeChats);
  assert.equal(app.view.querySelector('.today').textContent, beforeToday, 'metadata does not add a turn or working time');
  assert.equal(app.view.querySelectorAll('.live').length, 0);
});

test('late Gentle Shell metadata preserves running work and linked completion leaves no ghost or inflated Today', async () => {
  const now = Date.now();
  const generic = { source: 'gentle-shell', sessionId: 'child', actor: 'subagent', actorId: undefined, model: undefined };
  const app = await start([
    event({ source: 'gentle-shell', ts: now - 11000 }),
    child(null, { ...generic, kind: 'prompt', text: 'inspect file', ts: now - 10000 }),
    child(null, { ...generic, kind: 'tool.start', callId: 'read-1', tool: 'Read', text: undefined, ts: now - 8000 }),
  ], undefined, now);
  app.advance(2000);
  const beforeToday = app.view.querySelector('.today').textContent;
  const beforeChats = app.view.querySelectorAll('.tg').length;
  assert.match(app.view.querySelector('.live').textContent, /Read.*10s/);
  const linked = { ...generic, actorId: 'task-child', actor: 'work', parentSessionId: 'root', text: undefined };
  app.emit(child('task-child', { ...linked, kind: 'session.start', model: 'claude-sonnet', ts: now + 2000 }));
  const afterMetadata = {
    chats: app.view.querySelectorAll('.tg').length,
    live: app.view.querySelectorAll('.live').length,
    elapsed: app.view.querySelector('.live').textContent,
    today: app.view.querySelector('.today').textContent,
    state: app.view.querySelectorAll('.ag').find(n => /Claude Code/.test(n.textContent)).querySelector('.lamp').dataset.state,
  };
  app.emit(child('task-child', { ...linked, kind: 'tool.end', callId: 'read-1', tool: 'Read', status: 'ok', durationMs: 11000, ts: now + 3000 }));
  app.emit(child('task-child', { ...linked, kind: 'turn.end', ts: now + 3000 }));
  assert.equal(app.view.querySelectorAll('.live').length, 0, 'completion clears the original running map');
  assert.equal(afterMetadata.chats, beforeChats, 'metadata does not open a new chat');
  assert.equal(afterMetadata.live, 1, 'one existing running tool, not a second session');
  assert.match(afterMetadata.elapsed, /Read.*10s/);
  assert.equal(afterMetadata.today, beforeToday);
  assert.equal(afterMetadata.state, 'active');
  assert.match(app.view.querySelector('.chips').textContent, /1 herramienta · 11s/);
  const totals = app.view.querySelector('.today').textContent;
  assert.match(totals, /1turno13strabajando1herramienta0fallidas/);
  app.advance(5000);
  assert.equal(app.view.querySelector('.today').textContent, totals, 'finished session cannot accrue ghost working time');
  assert.equal(app.view.querySelectorAll('.live').length, 0);
});

test('Gentle Shell parent subagent completion retains its other tool and the separate child session', async () => {
  const now = Date.now();
  const app = await start([
    event({ source: 'gentle-shell', kind: 'prompt', ts: now - 5000 }),
    event({ source: 'gentle-shell', kind: 'tool.start', callId: 'root-read', tool: 'Read', ts: now - 4000 }),
    event({ source: 'gentle-shell', kind: 'subagent.start', callId: 'task-child', tool: 'work', ts: now - 3000 }),
    child('task-child', { source: 'gentle-shell', sessionId: 'child', parentSessionId: 'root', actor: 'work', kind: 'tool.start', callId: 'child-read', tool: 'Read', ts: now - 2000 }),
  ], undefined, now);
  app.emit(event({ source: 'gentle-shell', kind: 'subagent.end', callId: 'task-child', status: 'ok', ts: now }));
  assert.equal(app.view.querySelectorAll('.live').length, 2, 'only the parent spawn call is complete');
  const session = app.view.querySelector('.thread-session');
  assert.equal(session.querySelector('.thread-root').querySelectorAll('.live').length, 1);
  assert.equal(session.querySelector('.thread-child').querySelectorAll('.live').length, 1);
  assert.doesNotMatch(app.view.textContent, /subagente terminado|turno terminado/);
  assert.match(app.view.querySelector('.today').textContent, /0turnos/);
});

test('Gentle Shell self-parent cycles and unrelated sessions never conceal a child', async () => {
  const app = await start([
    event({ source: 'gentle-shell', sessionId: 'unrelated' }),
    child('self-task', { source: 'gentle-shell', sessionId: 'self', parentSessionId: 'self', text: 'self-visible' }),
  ]);
  assert.match(app.view.querySelector('.thread-child').textContent, /Ciclo de linaje.*self-visible/s);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
});

test('Gentle Shell cycles and missing parents retain every message without false ownership', async () => {
  const app = await start([
    child('a', { source: 'gentle-shell', sessionId: 'a', parentSessionId: 'b', text: 'alpha-visible' }),
    child('b', { source: 'gentle-shell', sessionId: 'b', parentSessionId: 'a', text: 'beta-visible' }),
    child('c', { source: 'gentle-shell', sessionId: 'c', parentSessionId: 'missing', text: 'orphan-visible' }),
  ]);
  assert.match(app.view.textContent, /alpha-visible/); assert.match(app.view.textContent, /beta-visible/);
  assert.match(app.view.textContent, /orphan-visible/); assert.match(app.view.textContent, /Ciclo de linaje/);
  assert.match(app.view.textContent, /Padre no observado/);
});

test('actor without identity never merges into the root or another unidentified child', async () => {
  const app = await start([event(), child(null), child(null)]);
  const children = app.view.querySelectorAll('.thread-child');
  assert.equal(children.length, 2);
  assert.notEqual(children[0].dataset.identity, children[1].dataset.identity);
  for (const c of children) assert.match(c.textContent, /Identidad no disponible/);
  assert.doesNotMatch(app.view.querySelector('.thread-root').textContent, /child null/);
});
test('matching session on another source is not evidence of a parent', async () => {
  const app = await start([event({ source: 'gentle-shell' }), child('a')]);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
  assert.match(app.view.querySelector('.thread-child').textContent, /Padre no observado/);
});
test('ordinary root retains model, prompt, text-less message, tool status and turn finish', async () => {
  const app = await start([
    event({ kind: 'prompt', text: 'original prompt' }), event(),
    event({ text: null, detail: '12 characters' }),
    event({ kind: 'tool.start', callId: 't1', tool: 'Read', detail: 'file.rs' }),
    event({ kind: 'tool.end', callId: 't1', status: 'ok', durationMs: 20 }),
    event({ kind: 'turn.end' }),
  ]);
  assert.match(app.view.textContent, /original prompt/);
  assert.match(app.view.textContent, /root reply/);
  assert.match(app.view.textContent, /12 caracteres escrito \(la fuente no entregó su texto\)/);
  assert.match(app.view.textContent, /1 herramienta/);
  assert.match(app.view.textContent, /turno terminado/);
  assert.equal(app.view.querySelectorAll('.thread-child').length, 0);
  const fold = app.view.querySelector('.fold');
  app.view.querySelector('.tscroll').handlers.pointerdown({ target: { closest: sel => sel === '[data-fold]' ? fold : null } });
  assert.match(app.view.querySelector('.unfolded').textContent, /Read file.rs/);
  assert.match(app.view.querySelector('.unfolded').textContent, /20 ms/);
});
test('existing subagent completion still closes its own chat and tools, not its sibling', async () => {
  const app = await start([
    event(), event({ kind: 'subagent.start', callId: 'agent-a', tool: 'Explore' }),
    child('a', { kind: 'tool.start', callId: 'read-a', tool: 'Read' }),
    child('b', { kind: 'tool.start', callId: 'read-b', tool: 'Read' }),
  ]);
  app.emit(event({ kind: 'subagent.end', callId: 'agent-a', status: 'ok' }));
  const children = app.view.querySelectorAll('.thread-child');
  const a = children.find(n => n.dataset.identity === 'a');
  const b = children.find(n => n.dataset.identity === 'b');
  assert.match(a.textContent, /subagente terminado/);
  assert.equal(a.querySelectorAll('.live').length, 0);
  assert.equal(b.querySelectorAll('.live').length, 1);
});

test('each agent card shows the model and its reported effort, or says it was not reported', async () => {
  const app = await start([
    event({ agent: 'codex', sessionId: 'pi1', kind: 'message', model: 'gpt-6.1-sol', effort: 'high', text: 'codex reply' }),
    event({ agent: 'opencode', sessionId: 'oc1', kind: 'message', model: 'opencode/flash', effort: 'variant high', text: 'oc reply' }),
    event({ agent: 'claude', sessionId: 'c1', kind: 'message', model: 'claude-opus-5-5', text: 'claude reply' }),
  ]);
  const heads = app.view.querySelectorAll('.th').map((h) => h.textContent);
  const find = (re) => heads.find((t) => re.test(t)) || '';
  assert.match(find(/gpt-6\.1-sol/), /esfuerzo high/);
  assert.match(find(/opencode\/flash/), /esfuerzo variant high/);
  assert.match(find(/opus-5-5/), /esfuerzo no informado/);
});

test('effort follows the latest call: an unreported effort never inherits the previous one', async () => {
  const app = await start([
    event({ sessionId: 's', model: 'm-a', effort: 'high', text: 'first' }),
    event({ sessionId: 's', model: 'm-b', text: 'second' }),
  ]);
  const heads = app.view.querySelectorAll('.th').map((h) => h.textContent).join('|');
  assert.match(heads, /m-b.*esfuerzo no informado/);
  assert.doesNotMatch(heads, /m-b.*esfuerzo high/);
});

test.skip('Columns shows the model and effort of each agent in its header and on its messages', async () => {
  const app = await start([
    event({ agent: 'codex', sessionId: 'pi1', model: 'gpt-6.1-sol', effort: 'high', text: 'codex reply' }),
    event({ agent: 'claude', sessionId: 'c1', model: 'claude-opus-5-5', text: 'claude reply' }),
  ], 'columns');
  const cols = app.view.querySelectorAll('.col').map((c) => c.textContent);
  const codex = cols.find((x) => /gpt-6\.1-sol/.test(x)) || '';
  const claude = cols.find((x) => /opus-5-5/.test(x)) || '';
  assert.match(codex, /esfuerzo high/);
  assert.match(claude, /esfuerzo no informado/);
  assert.ok(app.view.querySelectorAll('.col-model').length >= 2, 'header line per agent with a model');
  assert.ok(app.view.querySelectorAll('.msg-meta').length >= 2, 'caption on messages');
});

test('Claude effort seen on hook events labels the session model calls that follow', async () => {
  const app = await start([
    event({ sessionId: 'cs', kind: 'tool.start', callId: 'x', tool: 'Read', model: undefined, effort: 'high' }),
    event({ sessionId: 'cs', kind: 'tool.end', callId: 'x', status: 'ok', model: undefined, effort: 'high' }),
    event({ sessionId: 'cs', model: 'claude-opus-5-5', text: 'answer after the tool' }),
  ]);
  const heads = app.view.querySelectorAll('.th').map((h) => h.textContent).join('|');
  assert.match(heads, /opus-5-5.*esfuerzo high/);
});

test('hook effort never leaks into another session or onto a model call that reports its own', async () => {
  const app = await start([
    event({ sessionId: 'a', kind: 'tool.start', callId: 'x', tool: 'Read', model: undefined, effort: 'high' }),
    event({ sessionId: 'b', model: 'claude-opus-5-5', text: 'other session' }),
    event({ agent: 'codex', sessionId: 'p', model: 'gpt-6.1-sol', effort: 'low', text: 'own effort wins' }),
  ]);
  const heads = app.view.querySelectorAll('.th').map((h) => h.textContent);
  assert.match(heads.find((h) => /opus-5-5/.test(h)), /esfuerzo no informado/);
  assert.match(heads.find((h) => /gpt-6/.test(h)), /esfuerzo low/);
});

const stateOf = (app, label) => {
  const col = app.view.querySelectorAll('.col').find((c) => c.textContent.includes(label));
  return col ? col.querySelector('.state').textContent : null;
};

test.skip('a message that arrives after the turn ended does not bring the agent back to working', async () => {
  const now = Date.now();
  const app = await start([
    event({ sessionId: 'late', kind: 'prompt', text: 'go', ts: now - 5000 }),
    event({ sessionId: 'late', kind: 'turn.end', ts: now - 3000 }),
    event({ sessionId: 'late', kind: 'message', text: 'final text written to the transcript', ts: now - 2000 }),
  ], 'columns');
  assert.equal(stateOf(app, 'Claude Code'), 'inactivo');
});

test.skip('a session with nothing running and nothing being generated falls back to idle', async () => {
  const app = await start([
    event({ sessionId: 'quiet', kind: 'tool.end', callId: 'z', status: 'ok', ts: Date.now() - 60000 }),
  ], 'columns');
  assert.equal(stateOf(app, 'Claude Code'), 'inactivo');
});

test.skip('a tool that is still running keeps the agent working', async () => {
  const app = await start([
    event({ sessionId: 'busy', kind: 'prompt', text: 'go', ts: Date.now() - 60000 }),
    event({ sessionId: 'busy', kind: 'tool.start', callId: 'long', tool: 'Bash', detail: 'npm test', ts: Date.now() - 50000 }),
  ], 'columns');
  assert.equal(stateOf(app, 'Claude Code'), 'trabajando');
});

const hasClass = (n, c) => (n.className || '').split(' ').includes(c);

test('every Thread chat shows the character of its agent', async () => {
  const app = await start([
    event({ agent: 'claude', sessionId: 'a', text: 'claude says' }),
    event({ agent: 'codex', sessionId: 'b', model: 'gpt-6.1-sol', text: 'codex says' }),
    event({ agent: 'agy', sessionId: 'c', model: 'gemini-4', text: 'agy says' }),
  ]);
  const seen = app.view.querySelectorAll('.mascot').map((m) => m.dataset.agent).sort();
  assert.deepEqual(seen, ['agy', 'claude', 'codex']);
});

test.skip('every Columns header shows the character of its agent, and the sprite is decorative', async () => {
  const app = await start([event({ text: 'hi' })], 'columns');
  const heads = app.view.querySelectorAll('.mascot');
  assert.deepEqual(heads.map((m) => m.dataset.agent).sort(), ['agy', 'claude', 'codex', 'opencode']);
  assert.ok(heads.every((m) => m.attrs['aria-hidden'] === 'true'), 'hidden from assistive tech');
});

test('a newly created orchestrator chat plays its entrance animation', async () => {
  const app = await start([event({ sessionId: 'fresh', text: 'just created' })]);
  const chat = app.view.querySelectorAll('.tg').find((n) => n.textContent.includes('just created'));
  assert.ok(chat && hasClass(chat, 'enter'), 'enter animation on a new chat');
});

test('a newly created sub-agent gets its own spawn animation and a small character', async () => {
  const app = await start([
    event({ sessionId: 'root', text: 'orchestrator' }),
    child('sub-1', { sessionId: 'root' }),
  ]);
  const kid = app.view.querySelector('.thread-child');
  assert.ok(kid && hasClass(kid, 'spawn'), 'spawn animation on a new sub-agent');
  const small = kid.querySelectorAll('.mascot');
  assert.ok(small.length >= 1 && small.every((m) => hasClass(m, 'sm')), 'sub-agents use the small sprite');
});

const request = (extra = {}) => event({ agent: 'agy', sessionId: 'agy:1', model: undefined, text: undefined,
  tool: 'run_command', detail: 'Tool request: run_command (completion unavailable)', ...extra });

test('Antigravity tool requests read as one clear line, not as a message without text', async () => {
  const app = await start([request(), request(), request(), request()]);
  const text = app.view.textContent;
  assert.match(text, /run_command/);
  assert.match(text, /×4/);
  assert.match(text, /solicitada/);
  assert.doesNotMatch(text, /no entregó su texto|completion unavailable/);
});

test.skip('the same clear line is used in Columns, and different tools or a real reply break the run', async () => {
  const app = await start([
    request(), request(), request({ tool: 'view_file', detail: 'Tool request: view_file (completion unavailable)' }),
    event({ agent: 'agy', sessionId: 'agy:1', model: undefined, text: 'a real reply' }),
    request(),
  ], 'columns');
  const text = app.view.textContent;
  assert.match(text, /run_command[\s\S]*×2/);
  assert.match(text, /view_file/);
  assert.match(text, /a real reply/);
  assert.doesNotMatch(text, /no entregó su texto|completion unavailable/);
  assert.equal(app.view.querySelectorAll('.treq').length, 3, 'run_command x2, view_file, then run_command again');
});

test('message steps with no text and no detail are not drawn as placeholders', async () => {
  const app = await start([event({ text: undefined, detail: undefined })]);
  assert.doesNotMatch(app.view.textContent, /no entregó su texto|escrito/);
});

test('a captured-off message still states how much text was withheld', async () => {
  const app = await start([event({ text: undefined, detail: '18 characters' })]);
  assert.match(app.view.textContent, /18 caracteres escrito/);
});
