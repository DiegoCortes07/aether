// AETHER per-launch Gentle Shell extension (loaded with `-e`, never installed). When AETHER launches Gentle Shell with a saved
// profile it writes a one-shot handoff `%LOCALAPPDATA%\agent-radar\launch\<session-id>.json` = {"profile":"<name>","createdMs":<n>}.
// On that session's start (within 5 minutes of the handoff) this binds the WHOLE profile to the session by appending the documented `gentle-pi.session-profile/v1`
// record (the same one "Use in this session" writes), so subagents follow it too. It reads profiles.json, never writes it, and
// writes no global Gentle Shell file. Any mismatch binds nothing. Plain JavaScript on purpose: Pi loads it through jiti and
// scripts/aether-profile-extension.test.cjs imports the source as is.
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

const PRESET_PROFILES = {
  'claude-gemini': {
    orchestrator: {model: 'claude-bridge/claude-opus-5-5', thinking: 'medium'},
    'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'gentle-ai-verify': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'high'},
    'review-risk': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-resilience': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'review-refuter': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-validator': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'medium'},
    'jd-judge-a': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'jd-fix-agent': {model: 'claude-bridge/claude-sonnet-5-5', thinking: 'medium'},
    'jd-judge-b': {model: 'claude-bridge/claude-opus-5-5', thinking: 'high'},
  },
  'deepseek-gemini': {
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'gentle-ai-explore': {model: 'deepseek/deepseek-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'gentle-ai-verify': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-risk': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-resilience': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'review-readability': {model: 'deepseek/deepseek-flash', thinking: 'low'},
    'review-reliability': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'review-refuter': {model: 'deepseek/deepseek-flash', thinking: 'max'},
    'review-validator': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'jd-judge-a': {model: 'deepseek/deepseek-flash', thinking: 'high'},
    'jd-fix-agent': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'jd-judge-b': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
  },
  'openai-gemini': {
    orchestrator: {model: 'openai-codex/gpt-6-astra', thinking: 'medium'},
    'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'gentle-ai-verify': {model: 'openai-codex/gpt-6.2-sol', thinking: 'high'},
    'review-risk': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-resilience': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'review-refuter': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-validator': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'jd-judge-a': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'jd-fix-agent': {model: 'openai-codex/gpt-6.2-sol', thinking: 'medium'},
    'jd-judge-b': {model: 'openai-codex/gpt-6-astra', thinking: 'high'},
  },
  'solo-gemini': {
    orchestrator: {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'gentle-ai-explore': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'gentle-ai-worker': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'gentle-ai-verify': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-risk': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-resilience': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'review-readability': {model: 'antigravity/gemini-3-8-flash', thinking: 'low'},
    'review-reliability': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'review-refuter': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
    'review-validator': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'jd-judge-a': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'jd-fix-agent': {model: 'antigravity/gemini-4-neon', thinking: 'medium'},
    'jd-judge-b': {model: 'antigravity/gemini-4-neon', thinking: 'high'},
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

function bind(pi, ctx) {
  const manager = ctx && ctx.sessionManager;
  const sessionId = manager && typeof manager.getSessionId === 'function' ? manager.getSessionId() : undefined;
  const local = process.env.LOCALAPPDATA;
  if (typeof sessionId !== 'string' || !SESSION_ID.test(sessionId) || !local) return;
  const handoff = path.join(local, 'agent-radar', 'launch', `${sessionId}.json`);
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
  let bound;
  let reason = 'unexpected'; // Why a launch stayed unbound: a fixed code for the failed ACK, never error text.
  try {
    const age = isRecord(request) && typeof request.createdMs === 'number' ? Date.now() - request.createdMs : NaN;
    if (!(age <= MAX_AGE_MS && age >= -MAX_FUTURE_MS)) { reason = 'expired'; return; }
    if (acknowledged && request.sessionId !== sessionId) { reason = 'wrong_session'; return; }
    const name = request.profile;
    if (typeof name !== 'string' || !PROFILE_NAME.test(name) || RESERVED.has(name)) { reason = 'bad_profile'; return; }
    let routing;
    try {
      const document = readJson(path.join(local, 'gentle-shell', 'config', 'gentle-ai', 'profiles.json'));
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
    const data = {kind: 'bind', origin: 'user', name, modelProfiles: routing};
    const beforeCount = acknowledged ? manager.getBranch().length : 0;
    pi.appendEntry(CUSTOM_TYPE, data);
    if (acknowledged) {
      const branch = manager.getBranch();
      reason = 'append_unconfirmed';
      if (branch.length !== beforeCount + 1) return;
      const entry = branch.at(-1);
      if (!entry || entry.type !== 'custom' || entry.customType !== CUSTOM_TYPE || !isDeepStrictEqual(entry.data, data)) return;
      bound = routing;
    }
  } finally {
    if (acknowledged) {
      const status = {version: 1, launchId: request.launchId, sessionId, profile: request.profile,
        createdMs: Date.now(), state: bound ? 'bound' : 'failed', ...(bound ? {modelProfiles: bound} : {reason})};
      const target = path.join(local, 'agent-radar', 'launch', `${sessionId}.ack.json`);
      const tmp = `${target}.${randomUUID()}.tmp`;
      try {
        fs.writeFileSync(tmp, JSON.stringify(status), {flag: 'wx'});
        fs.renameSync(tmp, target);
      } finally {
        if (fs.existsSync(tmp)) fs.unlinkSync(tmp);
      }
      if (!bound) notify(ctx, 'AETHER: el enlace del perfil no se confirmó; la tarea debe quedar retenida.');
    }
  }
}

export default function (pi) {
  pi.on('session_start', (_event, ctx) => {
    try {
      bind(pi, ctx);
    } catch {
      notify(ctx, 'AETHER: no pude aplicar el perfil a esta sesión.');
    }
  });
}
