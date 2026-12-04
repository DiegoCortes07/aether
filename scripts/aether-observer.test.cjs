const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');

async function load() {
  const source = fs.readFileSync('scripts/aether-observer.ts', 'utf8');
  return import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'));
}
function setup(mod, send) {
  const hooks = {};
  mod.createObserver({on(name, fn) { hooks[name] = fn; }}, {send});
  const status = [];
  const ctx = {cwd: '/project', sessionManager: {getSessionId: () => 'session-1'}, hasUI: true,
    ui: {setStatus: (_key, value) => status.push(value)}};
  return {hooks, ctx, status};
}
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

test('message and tool snapshots have stable identity, sequence, final reconciliation and privacy', async () => {
  const frames = [];
  const {hooks, ctx} = setup(await load(), (frame, done) => { frames.push(frame); done(true); return () => {}; });
  hooks.session_start({}, ctx);
  hooks.message_start({message: {role:'assistant', content: [{type:'text', text:'hello'}]}}, ctx);
  hooks.message_update({message: {role:'assistant', content: [{type:'thinking', thinking:'visible', thinkingSignature:'opaque-signature'}, {type:'text', text:'partial'}]}}, ctx);
  await sleep(120);
  hooks.message_end({message: {role:'assistant', content: [{type:'text', text:'finished'}]}}, ctx);
  hooks.tool_execution_start({toolCallId:'call/1', toolName:'read', args:{data:'benign-data', model:'benign-model', provider:'benign-provider', image:{type:'image', data:'aW1hZ2VieXRlcw=='}}}, ctx);
  hooks.tool_execution_update({toolCallId:'call/1', toolName:'read', partialResult:{content:[{type:'text',text:'progress'}]}}, ctx);
  await sleep(120);
  hooks.tool_execution_end({toolCallId:'call/1', toolName:'read', result:{content:[{type:'text',text:'complete'}]}}, ctx);
  await sleep(120);
  const messages = frames.filter(f => f.kind === 'message');
  const tools = frames.filter(f => f.kind === 'tool');
  assert.equal(new Set(messages.map(f => f.streamId)).size, 1);
  assert.equal(new Set(tools.map(f => f.streamId)).size, 1);
  assert.equal(messages.at(-1).text, 'finished');
  assert.match(tools.at(-1).text, /complete/);
  const all = JSON.stringify(frames);
  for (const value of ['visible', 'partial', 'benign-data', 'benign-model', 'benign-provider', 'progress']) assert.ok(all.includes(value), value);
  assert.doesNotMatch(all, /opaque-signature|aW1hZ2VieXRlcw==/);
  assert.deepEqual(frames.map(f => f.sequence), frames.map((_, i) => i + 1));
  assert.ok(frames.every(f => f.sessionId === 'session-1' && f.schema === 'aether.pi-live/v1'));
  hooks.session_shutdown({}, ctx);
});

test('bounded queue, truncation, nonblocking failure and idempotent cleanup', async () => {
  let cancel = 0;
  const frames = [];
  const {hooks, ctx, status} = setup(await load(), (frame, done) => {frames.push(frame); return () => {cancel++;};});
  hooks.session_start({}, ctx);
  const started = Date.now();
  hooks.message_start({message:{content:'x'.repeat(70000)}}, ctx);
  for (let i=0;i<500;i++) hooks.message_update({message:{content:'x'.repeat(70000)}}, ctx);
  assert.ok(Date.now() - started < 1500);
  await sleep(1150);
  assert.ok(status.some(s => typeof s === 'string' && /desconect|perdid|trunc/i.test(s)));
  hooks.session_shutdown({}, ctx); hooks.session_shutdown({}, ctx);
  assert.ok(cancel >= 1);
  const count = frames.length;
  await sleep(150);
  assert.equal(frames.length, count);
});

for (const transition of ['shutdown', 'reload']) {
  test(`${transition} drains the old observer's queued final snapshot or closure`, async () => {
    const frames = [];
    const {hooks, ctx} = setup(await load(), (frame, done) => { frames.push(frame); done(true); return () => {}; });
    hooks.session_start({}, ctx);
    hooks.message_start({message:{content:'partial'}}, ctx);
    await sleep(60);
    const old = frames.find(f => f.kind === 'message');
    assert.ok(old);
    hooks.message_end({message:{content:'complete'}}, ctx);
    if (transition === 'shutdown') hooks.session_shutdown({}, ctx);
    else hooks.session_start({}, {...ctx, sessionManager:{getSessionId:() => 'session-2'}});
    await sleep(150);
    const ending = frames.filter(f => f.observerId === old.observerId && f.sessionId === old.sessionId && f.sequence > old.sequence);
    assert.ok(ending.some(f => (f.kind === 'message' && f.phase === 'end' && f.text === 'complete') || (f.kind === 'session' && f.phase === 'shutdown')));
    if (transition === 'reload') {
      assert.ok(frames.some(f => f.sessionId === 'session-2' && f.observerId !== old.observerId));
      hooks.session_shutdown({}, ctx);
    }
  });
}

test('stalled old transport is cancelled within a second without cancelling replacement', async () => {
  const cancelled = [];
  const notices = [];
  const {hooks, ctx} = setup(await load(), (frame, done) => {
    if (frame.sessionId === 'session-2') { done(true); return () => cancelled.push('new'); }
    return () => cancelled.push('old');
  });
  ctx.ui.notify = text => notices.push(text);
  hooks.session_start({}, ctx);
  await sleep(30);
  hooks.message_end({message:{content:'complete'}}, ctx);
  const started = Date.now();
  hooks.session_start({}, {...ctx, sessionManager:{getSessionId:()=> 'session-2'}});
  assert.ok(Date.now() - started < 100);
  await sleep(1100);
  assert.ok(cancelled.includes('old'));
  assert.ok(!cancelled.includes('new'));
  assert.ok(notices.some(text => /perdid/i.test(text)));
  hooks.session_shutdown({}, ctx);
});

test('truncation does not split a Unicode scalar or emit lone surrogates', async () => {
  const frames = [];
  const {hooks,ctx} = setup(await load(), (frame, done) => {frames.push(frame); done(true); return () => {};});
  hooks.session_start({},ctx);
  hooks.message_start({message:{content:'x'.repeat(65524)+'😀'+'y'.repeat(100)}},ctx);
  await sleep(60);
  const frame = frames.find(f => f.kind === 'message');
  assert.ok(frame.truncated);
  assert.ok(frame.text.length <= 65536);
  assert.equal(Buffer.from(frame.text, 'utf8').toString('utf8'), frame.text);
  hooks.session_shutdown({},ctx);
});

test('text limit has an explicit marker and masks obvious credentials', async () => {
  const frames=[];
  const {hooks,ctx} = setup(await load(), (frame, done) => {frames.push(frame); done(true); return () => {};});
  hooks.session_start({},ctx);
  hooks.message_start({message:{content:'token=sk-abcdefghijklmnopqrstuvwxyz123456 ' + 'x'.repeat(70000)}},ctx);
  await sleep(120);
  const f=frames.find(f=>f.kind==='message');
  assert.ok(f.truncated); assert.ok(f.text.length <= 65536); assert.match(f.text,/trunc/i);
  assert.doesNotMatch(f.text,/sk-abcdefghijklmnopqrstuvwxyz123456/);
  hooks.session_shutdown({},ctx);
});

const idPattern = /^[A-Za-z0-9_.:/-]+$/;
function permissionSetup(mod) {
  const frames = [];
  const env = setup(mod, (frame, done) => { frames.push(frame); done(true); return () => {}; });
  env.hooks.session_start({}, env.ctx);
  return {...env, frames, permission: () => frames.filter(f => f.kind === 'permission')};
}

test('ui prompt start/end posts exactly two permission frames with matching valid ids and the title as text', async () => {
  const {hooks, ctx, frames, permission} = permissionSetup(await load());
  hooks.ui_prompt_start({reason:'ui_prompt', kind:'confirm', title:'Allow write to notes.md?'}, ctx);
  await sleep(60);
  hooks.ui_prompt_end({reason:'ui_prompt'}, ctx);
  await sleep(60);
  const [start, end, ...rest] = permission();
  assert.equal(rest.length, 0);
  assert.equal(start.phase, 'start'); assert.equal(end.phase, 'end');
  assert.equal(start.toolName, 'ui_confirm'); assert.equal(end.toolName, start.toolName);
  assert.equal(end.toolCallId, start.toolCallId);
  assert.ok(idPattern.test(start.toolCallId) && start.toolCallId.length <= 256);
  assert.ok(idPattern.test(start.toolName) && start.toolName.length <= 256);
  assert.equal(start.text, 'Allow write to notes.md?');
  assert.equal(start.schema, 'aether.pi-live/v1');
  assert.deepEqual(frames.map(f => f.sequence), frames.map((_, i) => i + 1));
  assert.ok(end.sequence > start.sequence);
  hooks.session_shutdown({}, ctx);
});

test('a later prompt gets a fresh toolCallId and an absent title sends empty text', async () => {
  const {hooks, ctx, permission} = permissionSetup(await load());
  hooks.ui_prompt_start({reason:'ui_prompt', kind:'weird kind!'}, ctx);
  hooks.ui_prompt_end({reason:'ui_prompt'}, ctx);
  hooks.ui_prompt_start({reason:'ui_prompt', kind:'select', title:'pick'}, ctx);
  hooks.ui_prompt_end({reason:'ui_prompt'}, ctx);
  await sleep(150);
  const p = permission();
  assert.equal(p.length, 4);
  assert.equal(p[0].text, '');
  assert.ok(idPattern.test(p[0].toolName));
  assert.notEqual(p[0].toolCallId, p[2].toolCallId);
  assert.equal(p[2].toolName, 'ui_select');
  hooks.session_shutdown({}, ctx);
});

test('ui prompt end without an open span sends nothing', async () => {
  const {hooks, ctx, permission} = permissionSetup(await load());
  hooks.ui_prompt_end({reason:'ui_prompt'}, ctx);
  await sleep(60);
  assert.equal(permission().length, 0);
  hooks.session_shutdown({}, ctx);
});

test('nested ui prompt start is coalesced into the first span', async () => {
  const {hooks, ctx, permission} = permissionSetup(await load());
  hooks.ui_prompt_start({reason:'ui_prompt', kind:'select', title:'outer'}, ctx);
  hooks.ui_prompt_start({reason:'ui_prompt', kind:'input', title:'inner'}, ctx);
  await sleep(60);
  assert.equal(permission().length, 1);
  hooks.ui_prompt_end({reason:'ui_prompt'}, ctx);
  await sleep(60);
  const p = permission();
  assert.deepEqual(p.map(f => f.phase), ['start', 'end']);
  assert.equal(p[0].text, 'outer'); assert.equal(p[1].toolName, 'ui_select');
  assert.equal(p[1].toolCallId, p[0].toolCallId);
  hooks.session_shutdown({}, ctx);
});

test('ui prompt handlers never throw, even with malformed events or no session', async () => {
  const mod = await load();
  const env = setup(mod, (frame, done) => { done(true); return () => {}; });
  assert.doesNotThrow(() => { env.hooks.ui_prompt_start(undefined, env.ctx); env.hooks.ui_prompt_end(null, env.ctx); });
  env.hooks.session_start({}, env.ctx);
  assert.doesNotThrow(() => { env.hooks.ui_prompt_start({title: {x:1}, kind: 42}, env.ctx); env.hooks.ui_prompt_end({}, env.ctx); });
  env.hooks.session_shutdown({}, env.ctx);
});
