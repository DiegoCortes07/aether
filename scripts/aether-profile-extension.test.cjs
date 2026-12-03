const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const SCRATCH = require('node:os').tmpdir();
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

// The environment the extension reads its folders from, for one test: a variable set to undefined is removed, and `platform`
// replaces process.platform (the extension only falls back to XDG/HOME off Windows). Everything is put back after the test, most
// recent change first, so changing the environment twice in one test is safe.
const undo = new WeakMap();
function environment(t, vars, platform) {
  if (!undo.has(t)) {
    const restores = [];
    undo.set(t, restores);
    t.after(() => { for (const restore of restores.reverse()) restore(); });
  }
  const restores = undo.get(t);
  for (const [name, value] of Object.entries(vars)) {
    const previous = process.env[name];
    restores.push(() => { if (previous === undefined) delete process.env[name]; else process.env[name] = previous; });
    if (value === undefined) delete process.env[name]; else process.env[name] = value;
  }
  if (platform) {
    const real = Object.getOwnPropertyDescriptor(process, 'platform');
    restores.push(() => Object.defineProperty(process, 'platform', real));
    Object.defineProperty(process, 'platform', {...real, value: platform});
  }
}

// Where each layout keeps what the extension reads and writes. `windows`: %LOCALAPPDATA%\agent-radar and \gentle-shell\config.
// `xdg`: $XDG_STATE_HOME/aether and $XDG_CONFIG_HOME/gentle-shell/gentle-ai. `home`: the same under ~/.local/state and ~/.config.
// These are the folders gentle_extension.rs and gentle_profiles.rs resolve (their tests spell the same paths).
function setup(t, {profiles = JSON.stringify(PROFILES), sessionId = SESSION, hasUI = true, layout = 'windows'} = {}) {
  const local = fs.mkdtempSync(path.join(SCRATCH, 'aether-profile-ext-'));
  t.after(() => fs.rmSync(local, {recursive: true, force: true}));
  let launch, cfg;
  if (layout === 'windows') {
    environment(t, {LOCALAPPDATA: local});
    launch = path.join(local, 'agent-radar', 'launch');
    cfg = path.join(local, 'gentle-shell', 'config', 'gentle-ai');
  } else if (layout === 'xdg') {
    environment(t, {LOCALAPPDATA: undefined, HOME: path.join(local, 'unused-home'), XDG_STATE_HOME: path.join(local, 'state'), XDG_CONFIG_HOME: path.join(local, 'config')}, 'linux');
    launch = path.join(local, 'state', 'aether', 'launch');
    cfg = path.join(local, 'config', 'gentle-shell', 'gentle-ai');
  } else {
    environment(t, {LOCALAPPDATA: undefined, HOME: local, XDG_STATE_HOME: undefined, XDG_CONFIG_HOME: undefined}, 'linux');
    launch = path.join(local, '.local', 'state', 'aether', 'launch');
    cfg = path.join(local, '.config', 'gentle-shell', 'gentle-ai');
  }
  fs.mkdirSync(launch, {recursive: true});
  if (profiles !== null) {
    fs.mkdirSync(cfg, {recursive: true});
    fs.writeFileSync(path.join(cfg, 'profiles.json'), profiles);
  }
  const handoff = (id, body) => fs.writeFileSync(path.join(launch, `${id}.json`), typeof body === 'string' ? body : JSON.stringify(body));
  const appended = [];
  const notices = [];
  const hooks = {};
  const pi = {on(name, fn) { hooks[name] = fn; }, appendEntry(type, data) { appended.push([type, data]); }};
  const ctx = {hasUI, sessionManager: {getSessionId: () => sessionId, getBranch: () => appended.map(([customType, data]) => ({type: 'custom', customType, data}))}, ui: {notify: (text, level) => notices.push([text, level])}};
  const start = async (reason = 'startup') => { await hooks.session_start({type: 'session_start', reason}, ctx); };
  return {launch, handoff, appended, notices, hooks, pi, ctx, start, file: id => path.join(launch, `${id}.json`)};
}

const LAUNCH = 'bbbbbbbb-0000-4000-8000-000000000002';
const ROUTING = {orchestrator: {model: 'openai-codex/gpt-6.1-sol'}, 'gentle-ai-worker': {model: 'openai-codex/gpt-6.1-terra'}};

async function acknowledged(t, {mutate = () => {}, appendFails = false, claimedOnly = false, priorBinding = false, layout} = {}) {
  const profiles = JSON.stringify({profiles: {'codex-only': ROUTING}});
  const env = setup(t, {profiles, layout});
  const request = {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: ROUTING};
  mutate(request);
  if (priorBinding) env.appended.push([TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]);
  const pi = {...env.pi, appendEntry: appendFails ? () => { throw new Error('private error'); } : claimedOnly ? () => {} : env.pi.appendEntry};
  (await load()).default(pi);
  env.handoff(SESSION, request);
  await env.start();
  const ack = JSON.parse(fs.readFileSync(path.join(env.launch, `${SESSION}.ack.json`), 'utf8'));
  return {env, ack};
}

test('exact codex-only routing is acknowledged only after branch readback, once, without global changes', async t => {
  const {env, ack} = await acknowledged(t);
  assert.deepEqual(ack, {version: 1, launchId: LAUNCH, sessionId: SESSION, profile: 'codex-only', createdMs: ack.createdMs, state: 'bound', modelProfiles: ROUTING, published: false});
  assert.ok(Math.abs(Date.now() - ack.createdMs) < 5000);
  assert.deepEqual(env.appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]]);
  const before = fs.readFileSync(path.join(env.launch, `${SESSION}.ack.json`), 'utf8');
  await env.start('reload');
  assert.equal(env.appended.length, 1);
  assert.equal(fs.readFileSync(path.join(env.launch, `${SESSION}.ack.json`), 'utf8'), before);
  assert.equal(fs.readFileSync(path.join(env.launch, '../../gentle-shell/config/gentle-ai/profiles.json'), 'utf8'), JSON.stringify({profiles: {'codex-only': ROUTING}}));
  assert.deepEqual(Object.keys(env.hooks), ['session_start'], 'no trust prompt handler or automatic task');
});

test('an old identical branch binding cannot acknowledge a new launch when append does nothing', async t => {
  const {env, ack} = await acknowledged(t, {claimedOnly: true, priorBinding: true});
  assert.equal(ack.state, 'failed');
  assert.equal(env.appended.length, 1, 'no new session entry');
});

test('name-only claims, failed append, changed routing and wrong session are failed acknowledgements', async t => {
  for (const options of [
    {claimedOnly: true}, {appendFails: true},
    {mutate: r => { r.modelProfiles = {orchestrator: {model: 'other/model'}}; }},
    {mutate: r => { r.sessionId = 'other-session-id'; }},
  ]) {
    const {env, ack} = await acknowledged(t, options);
    assert.equal(ack.state, 'failed');
    assert.equal(ack.launchId, LAUNCH);
    assert.equal(ack.sessionId, SESSION);
    assert.equal(ack.profile, 'codex-only');
    assert.equal('modelProfiles' in ack, false);
    assert.equal(JSON.stringify(ack).includes('private error'), false);
    if (options.mutate || options.appendFails || options.claimedOnly) assert.deepEqual(env.appended, []);
    assert.equal(fs.existsSync(env.file(SESSION)), false);
  }
});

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

for (const layout of ['xdg', 'home']) {
  test(`without LOCALAPPDATA (${layout} layout) the handoff, the profiles and the acknowledgement live in the Linux folders`, async t => {
    // The routing only matches if profiles.json was read from the Linux config folder, and the host reads the acknowledgement
    // from the same folder as the handoff.
    const {env, ack} = await acknowledged(t, {layout});
    assert.equal(ack.state, 'bound');
    assert.deepEqual(env.appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]]);
    assert.equal(fs.existsSync(env.file(SESSION)), false, 'the handoff is consumed');
    assert.equal(fs.existsSync(path.join(env.launch, `${SESSION}.ack.json`)), true);
  });
}

test('the Linux folders follow XDG: a relative or empty variable counts as unset', async t => {
  const env = setup(t, {layout: 'home'});
  environment(t, {XDG_STATE_HOME: 'relative/state', XDG_CONFIG_HOME: ''});
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  await env.start();
  assert.equal(env.appended.length, 1, 'the folders under HOME were used');
  assert.equal(fs.existsSync(env.file(SESSION)), false);
});

test('a set LOCALAPPDATA wins over the XDG folders, even on Linux', async t => {
  const env = setup(t, {layout: 'windows'});
  const elsewhere = fs.mkdtempSync(path.join(SCRATCH, 'aether-profile-xdg-'));
  t.after(() => fs.rmSync(elsewhere, {recursive: true, force: true}));
  environment(t, {HOME: elsewhere, XDG_STATE_HOME: path.join(elsewhere, 'state'), XDG_CONFIG_HOME: path.join(elsewhere, 'config')}, 'linux');
  const other = path.join(elsewhere, 'state', 'aether', 'launch');
  fs.mkdirSync(other, {recursive: true});
  fs.writeFileSync(path.join(other, `${SESSION}.json`), JSON.stringify({profile: 'work', createdMs: Date.now()}));
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  await env.start();
  assert.equal(env.appended.length, 1);
  assert.equal(fs.existsSync(env.file(SESSION)), false, 'the LOCALAPPDATA handoff was the one consumed');
  assert.equal(fs.existsSync(path.join(other, `${SESSION}.json`)), true, 'the XDG handoff was left alone');
});

test('on Windows without LOCALAPPDATA, and on Linux with no home and no XDG folder, nothing is read or written', async t => {
  const env = setup(t, {layout: 'home'});
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'work', createdMs: Date.now()});
  environment(t, {}, 'win32');
  await env.start();
  assert.equal(env.appended.length, 0, 'Windows has no XDG fallback');
  assert.equal(fs.existsSync(env.file(SESSION)), true);
  environment(t, {HOME: undefined}, 'linux');
  await env.start();
  assert.equal(env.appended.length, 0, 'no HOME and no XDG variable: nowhere to look');
  assert.equal(fs.existsSync(env.file(SESSION)), true);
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
  for (const createdMs of [Date.now() - 301_000, Date.now() + 3_600_000, 'now', null]) {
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

test('a slow Gentle Shell boot (measured up to ~48s after the session file, more under load) still binds and acknowledges', async t => {
  for (const age of [61_000, 120_000, 290_000]) {
    const {env, ack} = await acknowledged(t, {mutate: r => { r.createdMs = Date.now() - age; }});
    assert.equal(ack.state, 'bound', `handoff aged ${age}ms`);
    assert.deepEqual(env.appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]]);
  }
});

test('every failed acknowledgement says why, with a fixed code and never private text', async t => {
  for (const [options, reason] of [
    [{mutate: r => { r.createdMs = Date.now() - 301_000; }}, 'expired'],
    [{mutate: r => { r.sessionId = 'other-session-id'; }}, 'wrong_session'],
    [{mutate: r => { r.modelProfiles = {orchestrator: {model: 'other/model'}}; }}, 'routing_changed'],
    [{mutate: r => { r.profile = 'missing-profile'; }}, 'unknown_profile'],
    [{claimedOnly: true}, 'append_unconfirmed'],
    [{appendFails: true}, 'unexpected'],
  ]) {
    const {ack} = await acknowledged(t, options);
    assert.equal(ack.state, 'failed');
    assert.equal(ack.reason, reason);
    assert.equal(JSON.stringify(ack).includes('private error'), false);
  }
  const {ack} = await acknowledged(t);
  assert.equal('reason' in ack, false, 'a bound acknowledgement carries no reason');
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

test('preset multi-provider Gemini profiles bind and normalize antigravity-bridge routes', async t => {
  for (const [name, expectedOrch, expectedWorker] of [
    ['gemini-anthropic-mix', 'antigravity/gemini-4-neon', 'claude-bridge/claude-sonnet-5-5'],
    ['gemini-openai-mix', 'antigravity/gemini-4-neon', 'openai-codex/gpt-6.2-sol'],
    ['gemini-deepseek-mix', 'antigravity/gemini-4-neon', 'antigravity/gemini-4-hydrogen'],
    ['gemini-only', 'antigravity/gemini-4-neon', 'antigravity/gemini-4-hydrogen'],
  ]) {
    const env = setup(t);
    (await load()).default(env.pi);
    env.handoff(SESSION, {profile: name, createdMs: Date.now()});
    await env.start();
    assert.equal(env.appended.length, 1, name);
    const [type, payload] = env.appended[0];
    assert.equal(type, TYPE);
    assert.equal(payload.name, name);
    assert.equal(payload.modelProfiles.orchestrator.model, expectedOrch);
    assert.equal(payload.modelProfiles['gentle-ai-worker'].model, expectedWorker);
  }
  const bridgeProfiles = JSON.stringify({
    profiles: {
      bridge: {
        orchestrator: {model: 'antigravity-bridge/gemini-4-neon-high'},
        'gentle-ai-explore': 'antigravity-bridge/gemini-3.8-flash-low',
      },
    },
  });
  const env = setup(t, {profiles: bridgeProfiles});
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'bridge', createdMs: Date.now()});
  await env.start();
  assert.deepEqual(env.appended, [[TYPE, {
    kind: 'bind', origin: 'user', name: 'bridge',
    modelProfiles: {
      orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
      'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    },
  }]]);
});


const SONNET = {provider: 'claude-bridge', id: 'claude-sonnet-5-5'};
const NEON = {provider: 'antigravity', id: 'gemini-4-neon'};
const CATALOG = [SONNET, NEON, {provider: 'claude-bridge', id: 'claude-opus-5-5'}];

// The session as Gentle Shell (4.9.0 and later) leaves it at its own start: already switched to the active profile's orchestrator,
// whatever `--model/--thinking` said.
function live(env, {model = SONNET, thinking = 'high', catalog = CATALOG, authenticated = true, registry = true, setModel} = {}) {
  const state = {model, thinking, switched: [], levels: []};
  env.pi.setModel = setModel || (async next => {
    state.switched.push(`${next.provider}/${next.id}`);
    if (!authenticated) return false;
    state.model = next;
    return true;
  });
  env.pi.getThinkingLevel = () => state.thinking;
  env.pi.setThinkingLevel = level => { state.levels.push(level); state.thinking = level; };
  Object.defineProperty(env.ctx, 'model', {get: () => state.model});
  if (registry) env.ctx.modelRegistry = {find: (provider, id) => catalog.find(m => m.provider === provider && m.id === id)};
  return state;
}

const readAck = env => JSON.parse(fs.readFileSync(path.join(env.launch, `${SESSION}.ack.json`), 'utf8'));

test('a profile launch gets its approved orchestrator back after Gentle Shell switched it at start, and the acknowledgement names the effective one', async t => {
  const env = setup(t, {profiles: JSON.stringify({active: 'claude-only-balanced', profiles: {'codex-only': ROUTING}})});
  const state = live(env);
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: ROUTING,
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'medium'}});
  await env.start();
  assert.deepEqual(state.switched, ['antigravity/gemini-4-neon']);
  assert.deepEqual(state.levels, ['medium']);
  assert.deepEqual(state.model, NEON);
  const ack = readAck(env);
  assert.equal(ack.state, 'bound');
  assert.deepEqual(ack.modelProfiles, ROUTING);
  assert.deepEqual(ack.orchestrator, {state: 'applied', model: 'antigravity/gemini-4-neon', thinking: 'medium'});
  assert.deepEqual(env.appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]]);
  assert.deepEqual(env.notices, []);
});

test('a launch with a model and no profile binds nothing and still gets its model back', async t => {
  const env = setup(t);
  const state = live(env);
  (await load()).default(env.pi);
  env.handoff(SESSION, {sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), orchestrator: {model: 'antigravity/gemini-4-neon'}});
  await env.start();
  assert.deepEqual(state.switched, ['antigravity/gemini-4-neon']);
  assert.deepEqual(state.levels, [], 'no effort was chosen, so the level is left alone');
  assert.deepEqual(env.appended, [], 'no profile, no session record');
  const ack = readAck(env);
  assert.deepEqual(ack, {version: 1, launchId: LAUNCH, sessionId: SESSION, createdMs: ack.createdMs, state: 'no_profile',
    orchestrator: {state: 'applied', model: 'antigravity/gemini-4-neon', thinking: 'high'}});
  assert.equal(fs.existsSync(env.file(SESSION)), false, 'the handoff is consumed');
  assert.deepEqual(env.notices, []);
});

test('a session already on the approved model and effort is not switched again', async t => {
  const env = setup(t);
  const state = live(env, {model: NEON, thinking: 'medium'});
  (await load()).default(env.pi);
  env.handoff(SESSION, {sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'medium'}});
  await env.start();
  assert.deepEqual([state.switched, state.levels], [[], []]);
  assert.deepEqual(readAck(env).orchestrator, {state: 'applied', model: 'antigravity/gemini-4-neon', thinking: 'medium'});
});

test('an approved model that cannot be applied leaves the session as it is, says why with a fixed code and tells the user', async t => {
  for (const [options, wanted, reason] of [
    [{}, {model: 'antigravity/not-in-catalog'}, 'unknown_model'],
    [{authenticated: false}, {model: 'antigravity/gemini-4-neon'}, 'no_auth'],
    [{registry: false}, {model: 'antigravity/gemini-4-neon'}, 'registry_unavailable'],
    [{setModel: async () => { throw new Error('private provider text'); }}, {model: 'antigravity/gemini-4-neon'}, 'switch_failed'],
    [{}, {model: 'no-slash'}, 'bad_orchestrator'],
    [{}, {model: 'antigravity/gemini-4-neon', thinking: 'ludicrous'}, 'bad_orchestrator'],
    [{}, 'antigravity/gemini-4-neon', 'bad_orchestrator'],
  ]) {
    const env = setup(t);
    const state = live(env, options);
    (await load()).default(env.pi);
    env.handoff(SESSION, {sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), orchestrator: wanted});
    await env.start();
    const ack = readAck(env);
    assert.deepEqual(ack.orchestrator, {state: 'failed', reason, model: 'claude-bridge/claude-sonnet-5-5', thinking: 'high'}, reason);
    assert.deepEqual(state.model, SONNET, reason);
    assert.equal(JSON.stringify(ack).includes('private provider text'), false);
    assert.equal(env.notices.length, 1, reason);
    assert.match(env.notices[0][0], /^AETHER: esta sesión no quedó en el modelo aprobado/);
  }
});

test('a profile that was not bound never touches the orchestrator', async t => {
  const env = setup(t, {profiles: JSON.stringify({profiles: {}})});
  const state = live(env);
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: ROUTING,
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'medium'}});
  await env.start();
  assert.deepEqual([state.switched, state.levels], [[], []]);
  const ack = readAck(env);
  assert.equal(ack.state, 'failed');
  assert.equal(ack.orchestrator, undefined);
});

test('a thinking level the session refuses is reported and the model switch is kept', async t => {
  const env = setup(t);
  const state = live(env);
  env.pi.setThinkingLevel = () => { throw new Error('private'); };
  (await load()).default(env.pi);
  env.handoff(SESSION, {sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'low'}});
  await env.start();
  assert.deepEqual(state.model, NEON);
  assert.deepEqual(readAck(env).orchestrator, {state: 'failed', reason: 'thinking_failed', model: 'antigravity/gemini-4-neon', thinking: 'high'});
});

// gentle-pi (Gentle Shell 5) as the extension finds it in the same process: its lifecycle registry with this session's
// attachment, its binding store, its startup-none set and its observers, all behind its `Symbol.for` keys.
const GENTLE_KEYS = {
  lifecycle: Symbol.for('gentle-pi.session-profile.lifecycle'),
  bindings: Symbol.for('gentle-pi:session-profile-bindings'),
  startupNone: Symbol.for('gentle-pi:session-profile-startup-none'),
  observers: Symbol.for('gentle-pi:session-profile-binding-observers'),
};

// gentle-pi stores every route normalized (lib/model-routing-authority.ts `normalizeRoutingEntry`): a legacy `effort`
// becomes `thinking` unless there is one, and is dropped.
function stored(modelProfiles) {
  return Object.fromEntries(Object.entries(modelProfiles).map(([role, {effort, ...rest}]) =>
    [role, effort === undefined || 'thinking' in rest ? rest : {...rest, thinking: effort}]));
}

function gentlePi(t, env, {version = 1, outcome = 'not-persisted', appends = true} = {}) {
  t.after(() => { for (const key of Object.values(GENTLE_KEYS)) delete globalThis[key]; });
  const gentle = {binds: [], observed: [], store: new Map([['other-session-id', {name: 'kept', origin: 'user', modelProfiles: {}}]])};
  const attachment = {
    bind(name, modelProfiles) {
      gentle.binds.push([name, modelProfiles]);
      if (outcome === 'throws') throw new Error('private gentle-pi error');
      const data = {kind: 'bind', origin: 'user', name, modelProfiles: stored(modelProfiles)};
      if (appends) env.appended.push([TYPE, data]); // gentle-pi appends through its own pi.appendEntry
      return outcome === 'indeterminate'
        ? {status: 'indeterminate', state: {status: 'indeterminate', reason: 'append-not-corroborated'}}
        : {status: outcome, state: {status: 'bound', binding: {name, origin: 'user', modelProfiles: stored(modelProfiles)}}};
    },
  };
  const owners = new WeakMap([[env.ctx.sessionManager, {attachment}]]);
  globalThis[GENTLE_KEYS.lifecycle] = {version, owners, transfers: new Set()};
  globalThis[GENTLE_KEYS.bindings] = gentle.store;
  globalThis[GENTLE_KEYS.startupNone] = new Set([SESSION]);
  globalThis[GENTLE_KEYS.observers] = new Set([id => gentle.observed.push(id)]);
  // The extension must not append the record itself when gentle-pi binds it.
  env.pi.appendEntry = () => { throw new Error('appended outside gentle-pi'); };
  return gentle;
}

test('with gentle-pi in the process the profile is bound through its attachment and is in force and shown from the start', async t => {
  for (const outcome of ['not-persisted', 'persisted']) {
    const env = setup(t, {profiles: JSON.stringify({active: 'claude-only-balanced', profiles: {'codex-only': ROUTING}})});
    const gentle = gentlePi(t, env, {outcome});
    const state = live(env);
    (await load()).default(env.pi);
    env.handoff(SESSION, {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: ROUTING,
      orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'medium'}});
    await env.start();
    assert.deepEqual(gentle.binds, [['codex-only', ROUTING]], outcome);
    assert.deepEqual(env.appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]], 'one record, gentle-pi\'s');
    assert.deepEqual(gentle.store.get(SESSION), {name: 'codex-only', origin: 'user', modelProfiles: ROUTING}, 'what the status card shows');
    assert.deepEqual(gentle.store.get('other-session-id'), {name: 'kept', origin: 'user', modelProfiles: {}}, 'other sessions untouched');
    assert.equal(globalThis[GENTLE_KEYS.startupNone].has(SESSION), false);
    assert.deepEqual(gentle.observed, [SESSION]);
    const ack = readAck(env);
    assert.deepEqual([ack.state, ack.published, ack.modelProfiles], ['bound', true, ROUTING], outcome);
    assert.deepEqual(ack.orchestrator, {state: 'applied', model: 'antigravity/gemini-4-neon', thinking: 'medium'}, 'the approved model, after the bind');
    assert.deepEqual(state.model, NEON);
    assert.deepEqual(env.notices, []);
    for (const key of Object.values(GENTLE_KEYS)) delete globalThis[key];
  }
});

test('a selection gentle-pi does not adopt is never acknowledged, publishes nothing and leaves the model alone', async t => {
  for (const [options, reason] of [[{outcome: 'indeterminate'}, 'not_adopted'], [{outcome: 'throws', appends: false}, 'append_unconfirmed']]) {
    const env = setup(t, {profiles: JSON.stringify({profiles: {'codex-only': ROUTING}})});
    const gentle = gentlePi(t, env, options);
    const state = live(env);
    (await load()).default(env.pi);
    env.handoff(SESSION, {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: ROUTING,
      orchestrator: {model: 'antigravity/gemini-4-neon'}});
    await env.start();
    const ack = readAck(env);
    assert.deepEqual([ack.state, ack.reason, 'published' in ack], ['failed', reason, false], reason);
    assert.equal(gentle.store.has(SESSION), false, reason);
    assert.deepEqual(gentle.observed, [], reason);
    assert.deepEqual(state.switched, [], reason);
    assert.equal(JSON.stringify(ack).includes('private'), false);
    assert.match(env.notices.at(-1)[0], /el enlace del perfil no se confirmó/);
    for (const key of Object.values(GENTLE_KEYS)) delete globalThis[key];
  }
});

test('a gentle-pi lifecycle of another protocol version is left alone and the record is appended as before', async t => {
  const env = setup(t, {profiles: JSON.stringify({profiles: {'codex-only': ROUTING}})});
  const gentle = gentlePi(t, env, {version: 2});
  const appended = env.appended;
  env.pi.appendEntry = (type, data) => appended.push([type, data]);
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: ROUTING});
  await env.start();
  assert.deepEqual(gentle.binds, []);
  assert.deepEqual(appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: ROUTING}]]);
  assert.equal(gentle.store.has(SESSION), false);
  const ack = readAck(env);
  assert.deepEqual([ack.state, ack.published], ['bound', false]);
});

test('a profile written with the legacy effort key is bound through gentle-pi, which stores it as thinking', async t => {
  // What AETHER and the host read keeps `effort`; gentle-pi turns it into `thinking` (and drops it beside a `thinking`).
  const legacy = {orchestrator: {model: 'claude-bridge/claude-opus-5-5', effort: 'high'},
    'gentle-ai-worker': {model: 'openai-codex/gpt-6.1-terra', effort: 'low', thinking: 'medium'}};
  const env = setup(t, {profiles: JSON.stringify({profiles: {'codex-only': legacy}})});
  const gentle = gentlePi(t, env);
  const state = live(env);
  (await load()).default(env.pi);
  env.handoff(SESSION, {profile: 'codex-only', sessionId: SESSION, launchId: LAUNCH, createdMs: Date.now(), modelProfiles: legacy,
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'medium'}});
  await env.start();
  const normalized = {orchestrator: {model: 'claude-bridge/claude-opus-5-5', thinking: 'high'},
    'gentle-ai-worker': {model: 'openai-codex/gpt-6.1-terra', thinking: 'medium'}};
  assert.deepEqual(env.appended, [[TYPE, {kind: 'bind', origin: 'user', name: 'codex-only', modelProfiles: normalized}]]);
  const ack = readAck(env);
  assert.deepEqual([ack.state, ack.published, ack.modelProfiles], ['bound', true, legacy], 'the host still reads its own routing back');
  assert.deepEqual(gentle.store.get(SESSION), {name: 'codex-only', origin: 'user', modelProfiles: normalized});
  assert.deepEqual(ack.orchestrator, {state: 'applied', model: 'antigravity/gemini-4-neon', thinking: 'medium'}, 'and the approved model comes back');
  assert.deepEqual(state.model, NEON);
});
