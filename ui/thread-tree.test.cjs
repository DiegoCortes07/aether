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
  remove() {}
  replaceWith() {}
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
async function start(events, view) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector'].map(id => [id, new Node()]));
  const listeners = new Map(); const timers = [];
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
    document, window: { __TAURI__: tauri }, location: { hash: '' }, console,
    localStorage: { getItem: (k) => (k === 'view' ? view : undefined), setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); }, setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  const flush = () => { while (timers.length) timers.shift()(); };
  flush();
  return { view: ids.view, emit(ev) { listeners.get('agent-event')({ payload: ev }); flush(); } };
}
let seq = 0;
const event = (extra = {}) => ({ id: `e${++seq}`, ts: Date.now(), agent: 'claude', sessionId: 'root', kind: 'message', text: 'root reply', model: 'claude-opus', ...extra });
const child = (actorId, extra = {}) => event({ actor: 'Explore', actorId, text: `child ${actorId}`, model: 'claude-sonnet', ...extra });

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
    assert.equal(c.open, true);
  }
  children[0].open = false;
  children[0].handlers.toggle({ target: children[0] });
  app.emit(child('b', { text: 'another reply' }));
  assert.equal(app.view.querySelectorAll('.thread-child')[0].open, false, 'fold survives redraw');
});
test('child without an observed root remains explicitly unlinked; later exact root can link it', async () => {
  const app = await start([child('a')]);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
  assert.match(app.view.querySelector('.thread-child').textContent, /Parent not observed/);
  app.emit(event());
  assert.equal(app.view.querySelector('.thread-session').querySelectorAll('.thread-child').length, 1);
});
test('Pi separate child sessions stay distinct and unlinked despite matching time and model', async () => {
  const app = await start([event({ source: 'gentle-shell' }), child(null, { sessionId: 'pi-a', source: 'gentle-shell' }), child(null, { sessionId: 'pi-b', source: 'gentle-shell' })]);
  const children = app.view.querySelectorAll('.thread-child');
  assert.equal(children.length, 2);
  assert.deepEqual(children.map(n => n.dataset.identity), ['pi-a', 'pi-b']);
  for (const c of children) assert.match(c.textContent, /Parent not observed/);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
});
test('actor without identity never merges into the root or another unidentified child', async () => {
  const app = await start([event(), child(null), child(null)]);
  const children = app.view.querySelectorAll('.thread-child');
  assert.equal(children.length, 2);
  assert.notEqual(children[0].dataset.identity, children[1].dataset.identity);
  for (const c of children) assert.match(c.textContent, /Identity unavailable/);
  assert.doesNotMatch(app.view.querySelector('.thread-root').textContent, /child null/);
});
test('matching session on another source is not evidence of a parent', async () => {
  const app = await start([event({ source: 'gentle-shell' }), child('a')]);
  assert.equal(app.view.querySelectorAll('.thread-session').length, 0);
  assert.match(app.view.querySelector('.thread-child').textContent, /Parent not observed/);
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
  assert.match(app.view.textContent, /12 characters written \(the source did not provide its text\)/);
  assert.match(app.view.textContent, /1 tool/);
  assert.match(app.view.textContent, /turn finished/);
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
  const [a, b] = app.view.querySelectorAll('.thread-child');
  assert.match(a.textContent, /subagent finished/);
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
  assert.match(find(/gpt-6\.1-sol/), /effort high/);
  assert.match(find(/opencode\/flash/), /effort variant high/);
  assert.match(find(/opus-5-5/), /effort not reported/);
});

test('effort follows the latest call: an unreported effort never inherits the previous one', async () => {
  const app = await start([
    event({ sessionId: 's', model: 'm-a', effort: 'high', text: 'first' }),
    event({ sessionId: 's', model: 'm-b', text: 'second' }),
  ]);
  const heads = app.view.querySelectorAll('.th').map((h) => h.textContent).join('|');
  assert.match(heads, /m-b.*effort not reported/);
  assert.doesNotMatch(heads, /m-b.*effort high/);
});

test('Columns shows the model and effort of each agent in its header and on its messages', async () => {
  const app = await start([
    event({ agent: 'codex', sessionId: 'pi1', model: 'gpt-6.1-sol', effort: 'high', text: 'codex reply' }),
    event({ agent: 'claude', sessionId: 'c1', model: 'claude-opus-5-5', text: 'claude reply' }),
  ], 'columns');
  const cols = app.view.querySelectorAll('.col').map((c) => c.textContent);
  const codex = cols.find((x) => /gpt-6\.1-sol/.test(x)) || '';
  const claude = cols.find((x) => /opus-5-5/.test(x)) || '';
  assert.match(codex, /effort high/);
  assert.match(claude, /effort not reported/);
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
  assert.match(heads, /opus-5-5.*effort high/);
});

test('hook effort never leaks into another session or onto a model call that reports its own', async () => {
  const app = await start([
    event({ sessionId: 'a', kind: 'tool.start', callId: 'x', tool: 'Read', model: undefined, effort: 'high' }),
    event({ sessionId: 'b', model: 'claude-opus-5-5', text: 'other session' }),
    event({ agent: 'codex', sessionId: 'p', model: 'gpt-6.1-sol', effort: 'low', text: 'own effort wins' }),
  ]);
  const heads = app.view.querySelectorAll('.th').map((h) => h.textContent);
  assert.match(heads.find((h) => /opus-5-5/.test(h)), /effort not reported/);
  assert.match(heads.find((h) => /gpt-6/.test(h)), /effort low/);
});

const stateOf = (app, label) => {
  const col = app.view.querySelectorAll('.col').find((c) => c.textContent.includes(label));
  return col ? col.querySelector('.state').textContent : null;
};

test('a message that arrives after the turn ended does not bring the agent back to working', async () => {
  const now = Date.now();
  const app = await start([
    event({ sessionId: 'late', kind: 'prompt', text: 'go', ts: now - 5000 }),
    event({ sessionId: 'late', kind: 'turn.end', ts: now - 3000 }),
    event({ sessionId: 'late', kind: 'message', text: 'final text written to the transcript', ts: now - 2000 }),
  ], 'columns');
  assert.equal(stateOf(app, 'Claude Code'), 'idle');
});

test('a session with nothing running and nothing being generated falls back to idle', async () => {
  const app = await start([
    event({ sessionId: 'quiet', kind: 'tool.end', callId: 'z', status: 'ok', ts: Date.now() - 60000 }),
  ], 'columns');
  assert.equal(stateOf(app, 'Claude Code'), 'idle');
});

test('a tool that is still running keeps the agent working', async () => {
  const app = await start([
    event({ sessionId: 'busy', kind: 'prompt', text: 'go', ts: Date.now() - 60000 }),
    event({ sessionId: 'busy', kind: 'tool.start', callId: 'long', tool: 'Bash', detail: 'npm test', ts: Date.now() - 50000 }),
  ], 'columns');
  assert.equal(stateOf(app, 'Claude Code'), 'working');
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

test('every Columns header shows the character of its agent, and the sprite is decorative', async () => {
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
  assert.match(text, /requested/);
  assert.doesNotMatch(text, /did not provide its text|completion unavailable/);
});

test('the same clear line is used in Columns, and different tools or a real reply break the run', async () => {
  const app = await start([
    request(), request(), request({ tool: 'view_file', detail: 'Tool request: view_file (completion unavailable)' }),
    event({ agent: 'agy', sessionId: 'agy:1', model: undefined, text: 'a real reply' }),
    request(),
  ], 'columns');
  const text = app.view.textContent;
  assert.match(text, /run_command[\s\S]*×2/);
  assert.match(text, /view_file/);
  assert.match(text, /a real reply/);
  assert.doesNotMatch(text, /did not provide its text|completion unavailable/);
  assert.equal(app.view.querySelectorAll('.treq').length, 3, 'run_command x2, view_file, then run_command again');
});
