import http from 'node:http';
import { randomUUID } from 'node:crypto';

const MAX_TEXT = 65536;
const MARK = '\n[truncado]';
const MAX_QUEUE = 64;

function safeId(value) {
  return typeof value === 'string' && value.length > 0 && value.length <= 256 && /^[A-Za-z0-9_.:/-]+$/.test(value) && !value.split('/').some(part => part === '.' || part === '..');
}
function redact(value) {
  return value.replace(/\b(sk-[A-Za-z0-9_-]*|gh[pousr]_[A-Za-z0-9_]*|Bearer\s+[A-Za-z0-9._~+/-]+)/gi, '[REDACTED]')
    .replace(/\b(api[_-]?key|token|password|secret)\s*[:=]\s*["']?[^\s,"']{8,}/gi, '$1=[REDACTED]');
}
// Walk only a bounded prefix; never serialize image bytes or provider replay signatures.
function readable(value) {
  let remaining = MAX_TEXT + 1024;
  let clipped = false;
  let nodes = 0;
  const seen = new WeakSet();
  function visit(v, depth) {
    if (++nodes > 1024 || remaining <= 0 || depth > 16) { clipped = true; return ''; }
    if (typeof v === 'string') {
      const part = v.slice(0, remaining);
      remaining -= part.length;
      if (part.length < v.length) clipped = true;
      return part;
    }
    if (v === null || typeof v !== 'object') return v == null ? '' : String(v);
    if (seen.has(v)) return '[circular]';
    seen.add(v);
    if (v.type === 'image' || v.type === 'image_url') return '[imagen omitida]';
    if (Array.isArray(v)) {
      const parts = [];
      for (const item of v) { if (remaining <= 0 || nodes >= 1024) { clipped = true; break; } parts.push(visit(item, depth + 1)); }
      return parts.filter(Boolean).join('\n');
    }
    const parts = [];
    for (const key of Object.keys(v)) {
      if (remaining <= 0 || nodes >= 1024) { clipped = true; break; }
      if (/^(signature|thinkingSignature|encryptedContent|encrypted_content|redactedThinking|redacted_thinking)$/i.test(key)) continue;
      const child = visit(v[key], depth + 1);
      if (child) parts.push(`${key}: ${child}`);
    }
    return parts.join('\n');
  }
  let text = redact(visit(value, 0));
  if (text.length > MAX_TEXT) clipped = true;
  if (clipped) text = text.slice(0, MAX_TEXT - MARK.length) + MARK;
  // JS strings may contain unpaired surrogates, including at a truncation boundary.
  text = text.replace(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g, '\uFFFD');
  return {text, truncated: clipped};
}
function messageText(message) {
  const content = message?.content;
  if (typeof content === 'string') return readable(content);
  if (Array.isArray(content)) {
    return readable(content.map(block => {
      if (block?.type === 'text') return block.text || '';
      if (block?.type === 'thinking') return block.thinking || '';
      if (block?.type === 'image') return '[imagen omitida]';
      if (block?.type === 'toolCall') return {name: block.name, arguments: block.arguments};
      return '';
    }));
  }
  return readable('');
}
function sendHttp(frame, done) {
  let finished = false;
  const finish = ok => { if (!finished) { finished = true; done(ok); } };
  const req = http.request({hostname:'127.0.0.1', port:47821, path:'/hooks/pi-live', method:'POST', headers:{'content-type':'application/json'}, timeout:1000}, res => {
    res.resume(); res.on('end', () => finish(res.statusCode >= 200 && res.statusCode < 300));
    res.on('error', () => finish(false));
  });
  req.on('timeout', () => req.destroy());
  req.on('error', () => finish(false));
  req.end(JSON.stringify(frame));
  return () => { req.destroy(); finish(false); };
}

// The injectable transport exists for synthetic tests; the default factory always uses loopback.
export function createObserver(pi, options = {}) {
  const send = options.send || sendHttp;
  let state;
  function status(s, text) {
    try { if (!s.retiring && s.ctx.hasUI) s.ctx.ui.setStatus('aether-observer', text); } catch (_) {}
  }
  function close(s) {
    if (!s || s.closed) return;
    s.closed = true;
    clearTimeout(s.timer); clearTimeout(s.watchdog); clearTimeout(s.deadline);
    if (s.cancel) s.cancel();
    s.queue.length = 0; s.tools.clear();
  }
  function retire(s) {
    if (!s || s.closed || s.retiring) return;
    status(s, undefined);
    s.retiring = true;
    // Prefer final snapshots over intermediate updates during the bounded drain.
    const retained = s.queue.filter(frame => frame.phase === 'end');
    s.dropped += s.queue.length - retained.length;
    s.queue = retained;
    emit(s, 'session', 'shutdown', 'session', {text:'', truncated:false});
    clearTimeout(s.timer); s.timer = undefined;
    s.deadline = setTimeout(() => {
      const lost = s.queue.filter(frame => frame.phase === 'end').length + (s.busy ? 1 : 0);
      if (lost || s.dropped) {
        try { if (s.ctx.hasUI) s.ctx.ui.notify(`Aether desconectado: datos finales posiblemente perdidos (${lost + s.dropped})`, 'warning'); } catch (_) {}
      }
      close(s);
    }, 1000);
    pump(s);
  }
  function pump(s) {
    if (s.closed || s.busy || !s.queue.length) return;
    const frame = s.queue.shift();
    frame.sequence = ++s.sequence;
    s.busy = true;
    let completed = false;
    const done = ok => {
      if (completed) return;
      completed = true; clearTimeout(s.watchdog); s.busy = false; s.cancel = undefined;
      if (s.closed) return;
      if (!ok) { s.dropped++; status(s, `Aether desconectado; perdidos ${s.dropped}`); }
      else status(s, s.dropped ? `Aether conectado; perdidos ${s.dropped}` : 'Aether conectado');
      if (s.retiring && !s.queue.length) {
        if (s.dropped) { try { if (s.ctx.hasUI) s.ctx.ui.notify(`Aether desconectado: datos posiblemente perdidos (${s.dropped})`, 'warning'); } catch (_) {} }
        close(s);
      } else schedule(s);
    };
    s.watchdog = setTimeout(() => { const cancel = s.cancel; done(false); if (cancel) cancel(); }, 1000);
    try {
      const cancel = send(frame, done);
      if (!completed) s.cancel = cancel;
    } catch (_) { done(false); }
  }
  function schedule(s) {
    if (s.closed || s.timer || s.busy || !s.queue.length) return;
    s.timer = setTimeout(() => { s.timer = undefined; pump(s); }, 10);
  }
  function emit(s, kind, phase, streamId, payload, fields = {}) {
    if (!s || s.closed) return;
    const frame = {schema:'aether.pi-live/v1', observerId:s.id, sessionId:s.sessionId, cwd:s.cwd, streamId, sequence:0, kind, phase, text:payload.text, ...fields, truncated:payload.truncated};
    if (payload.truncated) status(s, 'Aether: contenido truncado');
    if (phase === 'update') {
      const index = s.queue.findIndex(f => f.streamId === streamId && f.phase === 'update');
      if (index >= 0) { s.queue[index] = frame; return; }
    }
    if (s.queue.length >= MAX_QUEUE) { s.queue.shift(); s.dropped++; status(s, `Aether: perdidos ${s.dropped}`); }
    s.queue.push(frame); schedule(s);
  }
  pi.on('session_start', (_event, ctx) => {
    retire(state);
    state = undefined;
    const sessionId = ctx.sessionManager.getSessionId();
    if (!safeId(sessionId) || typeof ctx.cwd !== 'string' || !ctx.cwd.length || ctx.cwd.length > 4096 || /[\x00-\x1f\x7f]/.test(ctx.cwd)) return;
    state = {id:randomUUID(), sessionId, cwd:ctx.cwd, ctx, sequence:0, queue:[], tools:new Map(), closed:false, dropped:0};
    emit(state, 'session', 'start', 'session', {text:'', truncated:false});
  });
  for (const phase of ['start','update','end']) {
    pi.on(`message_${phase}`, event => {
      const s = state; if (!s || s.closed) return;
      if (phase === 'start' || !s.messageId) s.messageId = randomUUID();
      emit(s, 'message', phase, s.messageId, messageText(event.message));
      if (phase === 'end') s.messageId = undefined;
    });
    pi.on(`tool_execution_${phase}`, event => {
      const s = state; if (!s || s.closed || !safeId(event.toolCallId) || !safeId(event.toolName)) return;
      let id = s.tools.get(event.toolCallId);
      if (!id) { if (s.tools.size >= 256) { s.dropped++; return; } id = randomUUID(); s.tools.set(event.toolCallId, id); }
      const data = phase === 'start' ? event.args : phase === 'update' ? event.partialResult : event.result;
      emit(s, 'tool', phase, id, readable(data), {toolName:event.toolName, toolCallId:event.toolCallId});
      if (phase === 'end') s.tools.delete(event.toolCallId);
    });
  }
  // pi's ui_prompt_* events are notification-only and already coalesced; keep one open span and ignore strays.
  pi.on('ui_prompt_start', event => {
    try {
      const s = state; if (!s || s.closed || s.prompt) return;
      const kind = typeof event?.kind === 'string' && /^[a-z]{1,32}$/.test(event.kind) ? event.kind : 'prompt';
      s.prompt = {id:randomUUID(), toolName:`ui_${kind}`};
      const title = typeof event?.title === 'string' ? readable(event.title) : {text:'', truncated:false};
      emit(s, 'permission', 'start', s.prompt.id, title, {toolName:s.prompt.toolName, toolCallId:s.prompt.id});
    } catch (_) {}
  });
  pi.on('ui_prompt_end', () => {
    try {
      const s = state; if (!s || s.closed || !s.prompt) return;
      const {id, toolName} = s.prompt;
      s.prompt = undefined;
      emit(s, 'permission', 'end', id, {text:'', truncated:false}, {toolName, toolCallId:id});
    } catch (_) {}
  });
  pi.on('session_shutdown', () => { retire(state); state = undefined; });
}
export default function (pi) { createObserver(pi); }
