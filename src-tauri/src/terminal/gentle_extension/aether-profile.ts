// AETHER per-launch Gentle Shell extension (loaded with `-e`, never installed). When AETHER launches Gentle Shell with a saved
// profile it writes a one-shot handoff `%LOCALAPPDATA%\agent-radar\launch\<session-id>.json` = {"profile":"<name>","createdMs":<n>}
// (`$XDG_STATE_HOME/aether/launch/` on Linux, see `folders` below).
// On that session's start (within 5 minutes of the handoff) this binds the WHOLE profile to the session by appending the documented `gentle-pi.session-profile/v1`
// record (the same one "Use in this session" writes), so subagents follow it too. It reads profiles.json, never writes it, and
// writes no global Gentle Shell file. Any mismatch binds nothing.
// The handoff may also carry {"orchestrator":{"model":"<provider>/<id>","thinking":"<level>"}}, with or without a profile: the
// model and effort the launch was approved with. Gentle Shell 4.9.0 and later switches a new session to its default profile's
// orchestrator at its own start, replacing `--model/--thinking`; after binding, this puts the approved ones back and reports in
// the acknowledgement (`<session-id>.ack.json`, field `orchestrator`) what the session really runs on.
// gentle-pi (Gentle Shell 5) keeps a session's profile in process: its status card reads that store every 2 s and its launches
// trust a record only once the session file holds it (Pi writes that file at the first answer). A record appended alone was
// therefore shown and used only after something reread it, such as opening /gentle:profiles. When gentle-pi's own session
// attachment is there, this binds through it, as "Use in this session" does, and publishes the result to that store, so the
// session shows and uses the profile from its start (`published` in the acknowledgement). Otherwise the record alone, as before.
// Plain JavaScript on purpose: Pi loads it through jiti and scripts/aether-profile-extension.test.cjs imports the source as is.
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { randomUUID } from 'node:crypto';

const CUSTOM_TYPE = 'gentle-pi.session-profile/v1';
// The launch window: Gentle Shell loads every extension before `session_start`, which took 9-48 s after the session file existed on
// a quiet machine (more under load), so 60 s dropped real launches. Keep in step with HANDOFF_TTL_MS in gentle_extension.rs.
const MAX_AGE_MS = 5 * 60_000;
const MAX_FUTURE_MS = 5_000;
const MAX_FILE_BYTES = 1024 * 1024;
// These mirror gentle-pi's own validation: an invalid record would block the session's subagent launches, so never append one.
const SESSION_ID = /^[A-Za-z0-9][A-Za-z0-9._-]{7,127}$/;
const PROFILE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const RESERVED = new Set(['__proto__', 'constructor', 'prototype']);
const ROLE_NAME = /^[A-Za-z0-9._:@/+%-]+$/;
const MODEL_ID = /^[A-Za-z0-9._~:@/+%-]+$/;
const THINKING = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];
const TIERS = ['standard', 'fast'];
// gentle-pi's process-wide keys (lib/session-profile-integration.ts and lib/session-profile-binding.ts): the session lifecycle
// registry whose attachment binds a profile, the binding store its status and launches read, and that store's companions.
const LIFECYCLE = Symbol.for('gentle-pi.session-profile.lifecycle');
const BINDINGS = Symbol.for('gentle-pi:session-profile-bindings');
const STARTUP_NONE = Symbol.for('gentle-pi:session-profile-startup-none');
const OBSERVERS = Symbol.for('gentle-pi:session-profile-binding-observers');

const PRESET_PROFILES = {
  'gemini-anthropic-mix': {
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'medium'},
    'gentle-ai-verify': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-risk': {model: 'claude-bridge/claude-opus-5-6', thinking: 'medium'},
    'review-resilience': {model: 'antigravity/gemini-4-argon', thinking: 'medium'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'medium'},
    'review-refuter': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-validator': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'medium'},
    'jd-judge-a': {model: 'antigravity/gemini-4-argon', thinking: 'medium'},
    'jd-fix-agent': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'medium'},
    'jd-judge-b': {model: 'claude-bridge/claude-opus-5-6', thinking: 'high'},
  },
  'gemini-deepseek-mix': {
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'gentle-ai-explore': {model: 'deepseek/deepseek-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'antigravity/gemini-4-hydrogen', thinking: 'medium'},
    'gentle-ai-verify': {model: 'deepseek/deepseek-flash', thinking: 'max'},
    'review-risk': {model: 'deepseek/deepseek-flash', thinking: 'max'},
    'review-resilience': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'review-refuter': {model: 'deepseek/deepseek-flash', thinking: 'max'},
    'review-validator': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'jd-judge-a': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'jd-fix-agent': {model: 'antigravity/gemini-4-hydrogen', thinking: 'medium'},
    'jd-judge-b': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
  },
  'gemini-openai-mix': {
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'gentle-ai-verify': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-risk': {model: 'openai-codex/gpt-6.2-astra', thinking: 'medium'},
    'review-resilience': {model: 'antigravity/gemini-4-argon', thinking: 'medium'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'review-refuter': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-validator': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'jd-judge-a': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'jd-fix-agent': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'jd-judge-b': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
  },
  'gemini-only': {
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'antigravity/gemini-4-hydrogen', thinking: 'medium'},
    'gentle-ai-verify': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-risk': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-resilience': {model: 'antigravity/gemini-4-argon', thinking: 'medium'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'antigravity/gemini-4-hydrogen', thinking: 'high'},
    'review-refuter': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-validator': {model: 'antigravity/gemini-4-argon', thinking: 'medium'},
    'jd-judge-a': {model: 'antigravity/gemini-4-argon', thinking: 'medium'},
    'jd-fix-agent': {model: 'antigravity/gemini-4-hydrogen', thinking: 'medium'},
    'jd-judge-b': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
  },
  'opencode-go-deepseek-flash': {
    orchestrator: {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'gentle-ai-explore': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'gentle-ai-verify': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'max'},
    'review-risk': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'max'},
    'review-resilience': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'review-readability': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'low'},
    'review-reliability': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'review-refuter': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'max'},
    'review-validator': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'jd-judge-a': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'jd-fix-agent': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'high'},
    'jd-judge-b': {model: 'opencode-go/deepseek-v4.1-flash', thinking: 'max'},
  },
};

function normalizeBridgeModel(rawModel, explicitThinking) {
  const trimmed = typeof rawModel === 'string' ? rawModel.trim() : '';
  const match = /^antigravity(?:-bridge)?\/(.+)$/.exec(trimmed);
  if (!match) return {model: trimmed, thinking: explicitThinking};
  const slug = match[1].trim();
  if (!slug) return {model: trimmed, thinking: explicitThinking};
  const tierMatch = /^((?:gemini|claude)-.+)-(low|medium|high)$/.exec(slug);
  const base = tierMatch ? tierMatch[1] : slug;
  const tier = tierMatch ? tierMatch[2] : undefined;
  const piId = base === 'gemini-3.8-flash' ? 'gemini-3-8-flash' : base;
  return {model: `antigravity/${piId}`, thinking: explicitThinking || tier};
}

function isRecord(value) {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function readJson(file) {
  const stat = fs.statSync(file);
  if (!stat.isFile() || stat.size > MAX_FILE_BYTES) throw new Error('not a usable file');
  return JSON.parse(fs.readFileSync(file, 'utf8'));
}

// Where AETHER (`radar`: the handoffs) and Gentle Shell (`profiles`: profiles.json) keep their files. With LOCALAPPDATA set it is
// the Windows layout. Without it (Linux) AETHER's state folder is $XDG_STATE_HOME/aether, else ~/.local/state/aether, and the
// profiles are in $XDG_CONFIG_HOME/gentle-shell/gentle-ai, else ~/.config/gentle-shell/gentle-ai; an empty or relative variable
// counts as unset. Keep in step with `radar_dir` (gentle_extension.rs) and `profiles_path` (gentle_profiles.rs): the Rust side
// writes the handoff exactly where this reads it. `profiles` is undefined when its folder cannot be told.
function folders() {
  const local = process.env.LOCALAPPDATA;
  if (local) return {radar: path.join(local, 'agent-radar'), profiles: path.join(local, 'gentle-shell', 'config', 'gentle-ai', 'profiles.json')};
  if (process.platform === 'win32') return undefined;
  const rooted = name => (process.env[name] && path.isAbsolute(process.env[name]) ? process.env[name] : undefined);
  const home = rooted('HOME');
  const base = (name, ...fallback) => rooted(name) ?? (home ? path.join(home, ...fallback) : undefined);
  const state = base('XDG_STATE_HOME', '.local', 'state');
  const config = base('XDG_CONFIG_HOME', '.config');
  if (!state) return undefined;
  return {radar: path.join(state, 'aether'), profiles: config ? path.join(config, 'gentle-shell', 'gentle-ai', 'profiles.json') : undefined};
}

// One routing entry reduced to the fields gentle-pi knows, or undefined when any of them is invalid.
function route(value) {
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!trimmed || !MODEL_ID.test(trimmed)) return undefined;
    const normalized = normalizeBridgeModel(trimmed, undefined);
    return normalized.thinking ? {model: normalized.model, thinking: normalized.thinking} : {model: normalized.model};
  }
  if (!isRecord(value)) return undefined;
  const out = {};
  if ('model' in value) {
    if (typeof value.model !== 'string' || !value.model.trim() || !MODEL_ID.test(value.model.trim())) return undefined;
    out.model = value.model.trim();
  }
  for (const key of ['thinking', 'effort']) {
    if (key in value) {
      if (!THINKING.includes(value[key])) return undefined;
      out[key] = value[key];
    }
  }
  if ('tier' in value) {
    if (!TIERS.includes(value.tier)) return undefined;
    out.tier = value.tier;
  }
  if ('model' in out) {
    const explicit = out.thinking || out.effort;
    const normalized = normalizeBridgeModel(out.model, explicit);
    out.model = normalized.model;
    if (!explicit && normalized.thinking) out.thinking = normalized.thinking;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

function modelProfiles(profile) {
  if (!isRecord(profile)) return undefined;
  const out = {};
  for (const [role, entry] of Object.entries(profile)) {
    const routed = ROLE_NAME.test(role) ? route(entry) : undefined;
    if (!routed) return undefined;
    out[role] = routed;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

function notify(ctx, text) {
  try {
    if (ctx && ctx.hasUI) ctx.ui.notify(text, 'warning');
  } catch {
    // No UI to tell.
  }
}

// gentle-pi's profile attachment of this session (what "Use in this session" binds through), when this process has one.
function gentleAttachment(manager) {
  try {
    const registry = Reflect.get(globalThis, LIFECYCLE);
    if (!isRecord(registry) || registry.version !== 1 || !(registry.owners instanceof WeakMap)) return undefined;
    const owner = registry.owners.get(manager);
    const attachment = isRecord(owner) ? owner.attachment : undefined;
    return isRecord(attachment) && typeof attachment.bind === 'function' ? attachment : undefined;
  } catch {
    return undefined;
  }
}

// Binds through gentle-pi's attachment. Its binding when gentle-pi adopted exactly this selection (written, or held until
// the session file exists), `undefined` otherwise; gentle-pi appends the record itself either way.
function adopt(attachment, name, routing) {
  let outcome;
  try {
    outcome = attachment.bind(name, routing);
  } catch {
    return undefined;
  }
  const state = isRecord(outcome) && isRecord(outcome.state) ? outcome.state : undefined;
  const binding = state && state.status === 'bound' && isRecord(state.binding) ? state.binding : undefined;
  if (!binding || (outcome.status !== 'persisted' && outcome.status !== 'not-persisted')) return undefined;
  return binding.name === name && binding.origin === 'user' && isDeepStrictEqual(asStored(binding.modelProfiles), asStored(routing)) ? binding : undefined;
}

// A routing as gentle-pi stores it (lib/model-routing-authority.ts `normalizeRoutingEntry`): the legacy `effort` of an
// entry becomes its `thinking` unless it has one, and is not kept. Only for comparing: AETHER's own routing keeps `effort`,
// as the host reads it (`gentle_profiles::routing`), and that is what the acknowledgement reports.
function asStored(routing) {
  if (!isRecord(routing)) return routing;
  return Object.fromEntries(Object.entries(routing).map(([role, entry]) => {
    if (!isRecord(entry) || !('effort' in entry)) return [role, entry];
    const {effort, ...rest} = entry;
    return [role, 'thinking' in rest ? rest : {...rest, thinking: effort}];
  }));
}

// Publishes an adopted binding as gentle-pi does after its own selection: into its store, then to its observers.
function publish(sessionId, binding) {
  try {
    const store = globalThis[BINDINGS] ??= new Map();
    if (!(store instanceof Map)) return false;
    const none = globalThis[STARTUP_NONE];
    if (none instanceof Set) none.delete(sessionId);
    store.set(sessionId, structuredClone(binding));
    const observers = globalThis[OBSERVERS];
    if (observers instanceof Set) {
      for (const observer of [...observers]) {
        try {
          observer(sessionId);
        } catch {
          // An observer never breaks a bind, as in gentle-pi.
        }
      }
    }
    return true;
  } catch {
    return false;
  }
}

// The record of an explicit selection of `name` with `routing`, whoever appended it (gentle-pi stores it normalized).
function isSelection(data, name, routing) {
  return isRecord(data) && data.kind === 'bind' && data.origin === 'user' && data.name === name
    && isDeepStrictEqual(asStored(data.modelProfiles), asStored(routing));
}

// What the session runs right now, as `provider/id` and a thinking level (each only when known).
function effective(pi, ctx) {
  const out = {};
  try {
    const model = ctx && ctx.model;
    if (model && typeof model.provider === 'string' && typeof model.id === 'string') out.model = `${model.provider}/${model.id}`;
    const level = typeof pi.getThinkingLevel === 'function' ? pi.getThinkingLevel() : undefined;
    if (typeof level === 'string') out.thinking = level;
  } catch {
    // Unknown stays unreported.
  }
  return out;
}

// Puts the session back on the orchestrator the launch approved. Gentle Shell (4.9.0 and later) switches a new session to its
// default profile's orchestrator at its own start, which replaces `--model/--thinking`; extensions run in load order and `-e`
// loads last, so this runs after that switch. Failures keep the session as it is and are reported with a fixed code.
async function orchestrate(pi, ctx, wanted) {
  const failed = reason => ({state: 'failed', reason, ...effective(pi, ctx)});
  const slash = isRecord(wanted) && typeof wanted.model === 'string' && MODEL_ID.test(wanted.model) ? wanted.model.indexOf('/') : -1;
  if (slash <= 0 || slash === wanted.model.length - 1) return failed('bad_orchestrator');
  if (wanted.thinking !== undefined && !THINKING.includes(wanted.thinking)) return failed('bad_orchestrator');
  const provider = wanted.model.slice(0, slash);
  const id = wanted.model.slice(slash + 1);
  const registry = ctx && ctx.modelRegistry;
  if (!registry || typeof registry.find !== 'function' || typeof pi.setModel !== 'function') return failed('registry_unavailable');
  const current = ctx.model;
  if (!current || current.provider !== provider || current.id !== id) {
    const model = registry.find(provider, id);
    if (!model) return failed('unknown_model');
    let switched;
    try {
      switched = await pi.setModel(model);
    } catch {
      return failed('switch_failed');
    }
    if (!switched) return failed('no_auth');
  }
  if (wanted.thinking !== undefined && effective(pi, ctx).thinking !== wanted.thinking) {
    try {
      pi.setThinkingLevel(wanted.thinking);
    } catch {
      return failed('thinking_failed');
    }
  }
  return {state: 'applied', ...effective(pi, ctx)};
}

async function start(pi, ctx) {
  const manager = ctx && ctx.sessionManager;
  const sessionId = manager && typeof manager.getSessionId === 'function' ? manager.getSessionId() : undefined;
  const where = folders();
  if (typeof sessionId !== 'string' || !SESSION_ID.test(sessionId) || !where) return;
  const handoff = path.join(where.radar, 'launch', `${sessionId}.json`);
  let request;
  try {
    request = readJson(handoff);
  } catch {
    return; // No handoff for this session: an ordinary session or a subagent.
  }
  try {
    fs.unlinkSync(handoff); // One-shot: consumed whether or not it is valid.
  } catch {
    return; // Without consuming it, another start could bind twice.
  }
  // Legacy handoffs still bind, but only host-minted, identity-bearing requests can acknowledge a launch.
  const acknowledged = isRecord(request) && typeof request.launchId === 'string' && SESSION_ID.test(request.launchId);
  // A launch that chose a model and no profile has nothing to bind: only its orchestrator is restored.
  const unbound = acknowledged && request.profile === undefined && request.orchestrator !== undefined;
  let bound;
  let published = false;
  let orchestrator;
  let reason = 'unexpected'; // Why a launch stayed unbound: a fixed code for the failed ACK, never error text.
  try {
    const age = isRecord(request) && typeof request.createdMs === 'number' ? Date.now() - request.createdMs : NaN;
    if (!(age <= MAX_AGE_MS && age >= -MAX_FUTURE_MS)) { reason = 'expired'; return; }
    if (acknowledged && request.sessionId !== sessionId) { reason = 'wrong_session'; return; }
    if (!unbound) {
      const name = request.profile;
      if (typeof name !== 'string' || !PROFILE_NAME.test(name) || RESERVED.has(name)) { reason = 'bad_profile'; return; }
      let routing;
      try {
        const document = readJson(where.profiles);
        const profiles = isRecord(document) && isRecord(document.profiles) ? document.profiles : undefined;
        if (profiles && Object.hasOwn(profiles, name)) {
          routing = modelProfiles(profiles[name]);
        } else if (profiles && Object.hasOwn(PRESET_PROFILES, name)) {
          routing = modelProfiles(PRESET_PROFILES[name]);
        }
      } catch {
        routing = acknowledged && Object.hasOwn(PRESET_PROFILES, name) ? modelProfiles(PRESET_PROFILES[name]) : undefined;
      }
      if (!routing) {
        reason = 'unknown_profile';
        notify(ctx, `AETHER: no pude aplicar el perfil "${name}" a esta sesión.`);
        return;
      }
      if (acknowledged && !isDeepStrictEqual(request.modelProfiles, routing)) { reason = 'routing_changed'; return; }
      const beforeCount = acknowledged ? manager.getBranch().length : 0;
      // Through gentle-pi's own attachment when there is one (it appends the record itself), else the record alone.
      const attachment = gentleAttachment(manager);
      const adopted = attachment ? adopt(attachment, name, routing) : undefined;
      if (!attachment) pi.appendEntry(CUSTOM_TYPE, {kind: 'bind', origin: 'user', name, modelProfiles: routing});
      if (acknowledged) {
        const branch = manager.getBranch();
        reason = 'append_unconfirmed';
        if (branch.length !== beforeCount + 1) return;
        const entry = branch.at(-1);
        if (!entry || entry.type !== 'custom' || entry.customType !== CUSTOM_TYPE || !isSelection(entry.data, name, routing)) return;
        // gentle-pi wrote the record but did not take it as this session's profile: nothing is in force.
        if (attachment && !adopted) { reason = 'not_adopted'; return; }
      }
      published = adopted !== undefined && publish(sessionId, adopted);
      if (acknowledged) bound = routing;
    }
    if (acknowledged && request.orchestrator !== undefined) {
      orchestrator = await orchestrate(pi, ctx, request.orchestrator);
      if (orchestrator.state !== 'applied') {
        notify(ctx, `AETHER: esta sesión no quedó en el modelo aprobado${typeof orchestrator.model === 'string' ? `; sigue en ${orchestrator.model}` : ''}.`);
      }
    }
  } finally {
    if (acknowledged) {
      const settled = unbound && orchestrator !== undefined;
      const status = {version: 1, launchId: request.launchId, sessionId, profile: request.profile, createdMs: Date.now(),
        state: bound ? 'bound' : settled ? 'no_profile' : 'failed',
        ...(bound ? {modelProfiles: bound, published} : settled ? {} : {reason}), ...(orchestrator ? {orchestrator} : {})};
      const target = path.join(where.radar, 'launch', `${sessionId}.ack.json`);
      const tmp = `${target}.${randomUUID()}.tmp`;
      try {
        fs.writeFileSync(tmp, JSON.stringify(status), {flag: 'wx'});
        fs.renameSync(tmp, target);
      } finally {
        if (fs.existsSync(tmp)) fs.unlinkSync(tmp);
      }
      if (!bound && !settled) notify(ctx, 'AETHER: el enlace del perfil no se confirmó; la tarea debe quedar retenida.');
    }
  }
}

export default function (pi) {
  pi.on('session_start', async (_event, ctx) => {
    try {
      await start(pi, ctx);
    } catch {
      notify(ctx, 'AETHER: no pude aplicar el perfil a esta sesión.');
    }
  });
}
