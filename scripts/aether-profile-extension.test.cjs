const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const SOURCE = 'src-tauri/src/terminal/gentle_extension/aether-profile.ts';
const TYPE = 'gentle-pi.session-profile/v1';
const SESSION = 'a1b2c3d4-0000-4000-8000-000000000001';

const PROFILES = {
  kind: 'gentle-pi.agent_model_profiles', version: 1, active: 'other',
  profiles: {
    work: {
      orchestrator: {model: 'claude-bridge/claude-opus-5-5', thinking: 'medium'},
      'gentle-ai-worker': {model: 'openai-codex/gpt-6.1-terra', thinking: 'medium', tier: 'fast', junk: 'dropped'},
      'gentle-ai-explore': 'deepseek/deepseek-flash',
    },
    badroute: {orchestrator: {model: 'a b'}},
    badthink: {orchestrator: {model: 'a/b', thinking: 'ludicrous'}},
    empty: {},
  },
};

// The extension is plain JavaScript in a .ts file (jiti loads it in Pi), so Node can import its source directly.
async function load() {
  const source = fs.readFileSync(SOURCE, 'utf8');
  return import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'));
}

function setup(t, {profiles = JSON.stringify(PROFILES), sessionId = SESSION, hasUI = true} = {}) {
  const local = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-profile-ext-'));
  const previous = process.env.LOCALAPPDATA;
  process.env.LOCALAPPDATA = local;
  t.after(() => {
    if (previous === undefined) delete process.env.LOCALAPPDATA; else process.env.LOCALAPPDATA = previous;
    fs.rmSync(local, {recursive: true, force: true});
  });
  const launch = path.join(local, 'agent-radar', 'launch');
  fs.mkdirSync(launch, {recursive: true});
  if (profiles !== null) {
    const cfg = path.join(local, 'gentle-shell', 'config', 'gentle-ai');
    fs.mkdirSync(cfg, {recursive: true});
    fs.writeFileSync(path.join(cfg, 'profiles.json'), profiles);
  }
  const handoff = (id, body) => fs.writeFileSync(path.join(launch, `${id}.json`), typeof body === 'string' ? body : JSON.stringify(body));
  const appended = [];
  const notices = [];
  const hooks = {};
  const pi = {on(name, fn) { hooks[name] = fn; }, appendEntry(type, data) { appended.push([type, data]); }};
  const ctx = {hasUI, sessionManager: {getSessionId: () => sessionId}, ui: {notify: (text, level) => notices.push([text, level])}};
  const start = async (reason = 'startup') => { await hooks.session_start({type: 'session_start', reason}, ctx); };
  return {launch, handoff, appended, notices, hooks, pi, start, file: id => path.join(launch, `${id}.json`)};
}

test('a fresh handoff binds the whole profile (orchestrator included, known fields only) and is consumed', async t => {
  const env = setup(t);
  (await load()).default(env.pi);
  assert.deepEqual(Object.keys(env.hooks), ['session_start']);
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  await env.start();
  assert.deepEqual(env.appended, [[TYPE, {
    kind: 'bind', origin: 'user', name: 'work',
    modelProfiles: {
      orchestrator: {model: 'claude-bridge/claude-opus-5-5', thinking: 'medium'},
      'gentle-ai-worker': {model: 'openai-codex/gpt-6.1-terra', thinking: 'medium', tier: 'fast'},
      'gentle-ai-explore': {model: 'deepseek/deepseek-flash'},
    },
  }]]);
  assert.equal(fs.existsSync(env.file(SESSION)), false, 'the handoff is deleted after it is read');
  assert.deepEqual(env.notices, []);
});

test('a handoff is one-shot: a second start of the same session binds nothing', async t => {
  const env = setup(t);
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  await env.start();
  await env.start('reload');
  assert.equal(env.appended.length, 1);
});

test('no handoff, or one for another session, does nothing and leaves the other file alone', async t => {
  const env = setup(t);
  (await load()).default(env.pi);
  await env.start();
  assert.deepEqual([env.appended, env.notices], [[], []]);
  const other = 'ffffffff-0000-4000-8000-00000000000f';
  env.handoff(other, {profile: 'work', createdMs: Date.now()});
  await env.start();
  assert.deepEqual([env.appended, env.notices], [[], []]);
  assert.ok(fs.existsSync(env.file(other)), 'a subagent session never consumes the handoff of another session');
});

test('an expired (or far-future) handoff does nothing and is deleted', async t => {
  const env = setup(t);
  (await load()).default(env.pi);
  for (const createdMs of [Date.now() - 61_000, Date.now() + 3_600_000, 'now', null]) {
    env.handoff(SESSION, {profile: 'work', createdMs});
    await env.start();
    assert.equal(fs.existsSync(env.file(SESSION)), false, String(createdMs));
  }
  assert.deepEqual(env.appended, []);
  // A handoff a few seconds old is still good.
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now() - 30_000});
  await env.start();
  assert.equal(env.appended.length, 1);
});

test('a malformed handoff or an unsafe session id does nothing', async t => {
  const env = setup(t);
  (await load()).default(env.pi);
  for (const body of ['not json', '[]', {profile: 3, createdMs: Date.now()}, {profile: '../x', createdMs: Date.now()}, {profile: '-x', createdMs: Date.now()}, {profile: '__proto__', createdMs: Date.now()}, {profile: 'a'.repeat(65), createdMs: Date.now()}]) {
    env.handoff(SESSION, body);
    await env.start();
  }
  assert.deepEqual(env.appended, []);
  const unsafe = setup(t, {sessionId: '../../evil'});
  (await load()).default(unsafe.pi);
  await unsafe.start();
  assert.deepEqual(unsafe.appended, []);
});

test('a malformed, missing or incomplete profiles.json binds nothing and says so once', async t => {
  for (const profiles of ['not json', '[]', '{"profiles": 3}', JSON.stringify({profiles: {work: 7}}), null]) {
    const env = setup(t, {profiles});
    (await load()).default(env.pi);
    env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
    await env.start();
    assert.deepEqual(env.appended, [], String(profiles));
    assert.equal(env.notices.length, 1, String(profiles));
    assert.equal(env.notices[0][1], 'warning');
    assert.ok(env.notices[0][0].length < 160);
    assert.equal(fs.existsSync(env.file(SESSION)), false);
  }
});

test('an unknown profile or one with an invalid route is never appended (an invalid record would block launches)', async t => {
  for (const profile of ['missing', 'badroute', 'badthink', 'empty']) {
    const env = setup(t);
    (await load()).default(env.pi);
    env.handoff(SESSION, {profile, createdMs: Date.now()});
    await env.start();
    assert.deepEqual(env.appended, [], profile);
    assert.equal(env.notices.length, 1, profile);
  }
});

test('without a UI the failure is silent and nothing crashes', async t => {
  const env = setup(t, {profiles: 'not json', hasUI: false});
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  await env.start();
  assert.deepEqual([env.appended, env.notices], [[], []]);
});

test('a failing appendEntry or session manager is swallowed', async t => {
  const env = setup(t);
  (await load()).default({...env.pi, appendEntry() { throw new Error('boom'); }});
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  await env.start();
  const broken = setup(t);
  (await load()).default(broken.pi);
  await broken.hooks.session_start({}, {hasUI: true, sessionManager: null, ui: {notify() {}}});
});
