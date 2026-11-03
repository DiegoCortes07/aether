(() => {
  'use strict';

  // ===== constants ==============================================================
  const AGENTS = [
    { id: 'claude', label: 'Claude Code', hue: 'var(--claude)' },
    { id: 'codex', label: 'Codex', hue: 'var(--codex)' },
    { id: 'opencode', label: 'OpenCode', hue: 'var(--opencode)' },
    { id: 'agy', label: 'Antigravity', hue: 'var(--agy)' },
  ];
  const STATE_TEXT = { none: 'sin señal aún', active: 'trabajando', waiting: 'te necesita', idle: 'inactivo' };
  const KIND_TEXT = {
    'session.start': 'inicio de sesión', 'session.end': 'fin de sesión', prompt: 'prompt enviado',
    'model.call': 'llamada al modelo', message: 'escribió', 'tool.start': 'inicio de herramienta', 'tool.end': 'fin de herramienta',
    'subagent.start': 'inicio de subagente', 'subagent.end': 'fin de subagente',
    'permission.request': 'permiso solicitado', 'turn.end': 'turno terminado', error: 'error',
  };
  const SOURCE_NAME = { 'gentle-shell': 'Gentle Shell' };
  const MAX_FEED = 300;
  const STALE_MS = 15 * 60 * 1000; // a session silent this long is shown as idle
  const MAX_LIVE_LINES = 3;

  // ===== helpers ================================================================
  const $ = (id) => document.getElementById(id);
  const el = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  };
  const pad = (n) => String(n).padStart(2, '0');
  const fmtTime = (ts) => {
    const d = new Date(ts);
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  };
  const fmtHM = (ts) => fmtTime(ts).slice(0, 5);
  const fmtDur = (ms) => {
    if (ms == null) return '';
    if (ms < 1000) return `${ms} ms`;
    if (ms < 60000) return `${(ms / 1000).toFixed(1)} s`;
    return `${Math.floor(ms / 60000)}m ${pad(Math.round((ms % 60000) / 1000))}s`;
  };
  const fmtElapsed = (ms) => {
    const s = Math.max(0, Math.floor(ms / 1000));
    return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${pad(s % 60)}s`;
  };
  const fmtAgo = (ts) => {
    const s = Math.max(0, Math.round((Date.now() - ts) / 1000));
    if (s < 5) return 'ahora';
    if (s < 60) return `hace ${s}s`;
    if (s < 3600) return `hace ${Math.floor(s / 60)}m`;
    return `hace ${Math.floor(s / 3600)}h`;
  };
  const baseName = (p) => (p ? p.split(/[\\/]/).filter(Boolean).pop() : '');
  // Display names: the data keeps the sentinel 'subagent'; the screen says it in Spanish.
  const subName = (a) => (!a || a === 'subagent' ? 'subagente' : a);
  const toolLabel = (t) => (!t ? 'herramienta' : t === 'subagent' ? 'subagente' : t);
  const plural = (n, one, many) => (n === 1 ? one : many);

  const reducedMotion = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
  // Reconcile passive rail templates by semantic key, mutating text and widths in place.
  const childNodes = (n) => [...(n.childNodes || n.children)];
  function patchNode(old, fresh) {
    if (old.nodeType === 3) {
      if (old.textContent !== fresh.textContent) old.textContent = fresh.textContent;
      return;
    }
    if (old.className !== fresh.className) old.className = fresh.className;
    for (const k of Object.keys(old.dataset)) if (!(k in fresh.dataset)) delete old.dataset[k];
    for (const [k, v] of Object.entries(fresh.dataset)) if (old.dataset[k] !== v) old.dataset[k] = v;
    if (old.title !== fresh.title) old.title = fresh.title || '';
    if (old.style.cssText !== fresh.style.cssText) old.style.cssText = fresh.style.cssText;
    for (const prop of ['width', '--hue']) {
      const value = fresh.style.getPropertyValue ? fresh.style.getPropertyValue(prop) : fresh.style[prop] || '';
      const prior = old.style.getPropertyValue ? old.style.getPropertyValue(prop) : old.style[prop] || '';
      if (prior !== value) old.style.setProperty(prop, value);
    }
    if (!childNodes(fresh).length) {
      if (old.textContent !== fresh.textContent) old.textContent = fresh.textContent;
    } else syncChildren(old, childNodes(fresh));
  }
  function syncChildren(target, fresh) {
    const previous = childNodes(target);
    const key = (n) => n.dataset?.key || `${n.nodeName || n.tag}:${String(n.className || '').split(' ')[0]}`;
    const keyed = new Map(previous.filter(n => n.dataset?.key).map(n => [key(n), n]));
    const kept = new Set();
    fresh.forEach((template, i) => {
      const candidate = template.dataset?.key ? keyed.get(key(template)) : previous[i];
      const node = candidate && !kept.has(candidate) && key(candidate) === key(template) ? candidate : template;
      if (node !== template) patchNode(node, template);
      kept.add(node);
      if (childNodes(target)[i] !== node) target.insertBefore(node, childNodes(target)[i] || null);
    });
    for (const n of previous) if (!kept.has(n)) n.remove();
  }
  function scrollEdges(n) {
    const update = () => {
      const overflow = n.scrollHeight > n.clientHeight + 1;
      n.dataset.scrollTop = String(overflow && n.scrollTop > 1);
      n.dataset.scrollBottom = String(overflow && n.scrollHeight - n.clientHeight - n.scrollTop > 1);
    };
    n.addEventListener('scroll', update, { passive: true });
    if (typeof ResizeObserver !== 'undefined') {
      const observer = new ResizeObserver(() => { if (n.isConnected) update(); else observer.disconnect(); });
      observer.observe(n);
    }
    update();
    return update;
  }

  // ===== message formatting ======================================================
  /** Category of a tool by name; drives its colour in every view. */
  function toolKind(name) {
    const n = String(name || '').toLowerCase();
    if (/^(bash|shell|powershell|cmd|exec|run)/.test(n)) return 'run';
    if (/^(read|grep|glob|find|ls|search|websearch|webfetch|fetch|web_)/.test(n) || n.startsWith('codegraph')) return 'read';
    if (/^(edit|write|multiedit|notebookedit|apply_patch|patch)/.test(n)) return 'write';
    if (/^(task|subagent|agent|gentle_)/.test(n)) return 'agent';
    if (/^(mem_|todo|engram)/.test(n)) return 'mem';
    return 'other';
  }

  // The size note some sources send for text they did not capture ("12 characters").
  const writtenHint = (detail) => `${String(detail || 'texto').replace(/^(\d+) characters$/, '$1 caracteres')} escrito (la fuente no entregó su texto)`;
  const fmtChars = (n) => (n < 1000 ? `${n} car.` : `${(n / 1000).toFixed(1)}k car.`);

  /** First meaningful line of a prompt, collapsed to one short line. */
  function promptPreview(text, max = 90) {
    const first = (String(text).split('\n').map((l) => l.trim()).find(Boolean) || '').replace(/\s+/g, ' ');
    return first.length > max ? first.slice(0, max - 1) + '…' : first;
  }

  /** The prompt as one short line; clicking it (data-pid) opens the full text. */
  function promptNode(it) {
    const box = el('div', 'tprompt' + (it.open ? ' open' : ''));
    const btn = el('button', 'pbtn');
    btn.type = 'button';
    btn.dataset.pid = it.id;
    btn.setAttribute('aria-expanded', String(!!it.open));
    btn.title = it.open ? 'Haz clic para cerrar' : 'Haz clic para leer el prompt completo';
    const long = it.text.length > 110 || it.text.includes('\n');
    btn.append(el('span', 'pq', '›'), el('span', 'pt', promptPreview(it.text)),
      el('span', 'pm', (it.open ? '▾' : '▸') + (long ? ' ' + fmtChars(it.text.length) : '')));
    box.append(btn);
    if (it.open) box.append(el('div', 'pfull', it.text));
    return box;
  }

  const INLINE = /(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|(__[^_\n]+__)|(\[[^\]\n]+\]\([^)\s]+\))|(\*[^*\s][^*\n]*?\*)/g;

  function renderInline(text, parent) {
    let last = 0;
    let m;
    INLINE.lastIndex = 0;
    while ((m = INLINE.exec(text))) {
      if (m.index > last) parent.append(document.createTextNode(text.slice(last, m.index)));
      const tok = m[0];
      if (m[1]) parent.append(el('code', 'md-code', tok.slice(1, -1)));
      else if (m[2] || m[3]) parent.append(el('strong', '', tok.slice(2, -2)));
      else if (m[4]) parent.append(el('span', 'md-link', /^\[([^\]]+)\]/.exec(tok)[1])); // never a real link
      else parent.append(el('em', '', tok.slice(1, -1)));
      last = m.index + tok.length;
    }
    if (last < text.length) parent.append(document.createTextNode(text.slice(last)));
  }

  /** Paragraphs, headings, lists, quotes and fenced code; inline code, bold and italics. */
  function renderMarkdown(text) {
    const rootNode = el('div', 'md');
    const lines = String(text).replace(/\r/g, '').split('\n');
    const bullet = /^\s*[-*•]\s+/;
    const numbered = /^\s*\d+[.)]\s+/;
    const special = (l) => /^```/.test(l) || /^#{1,4}\s/.test(l) || bullet.test(l) || numbered.test(l) || /^>\s?/.test(l);
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (/^```/.test(line)) {
        const code = [];
        i += 1;
        while (i < lines.length && !/^```/.test(lines[i])) { code.push(lines[i]); i += 1; }
        i += 1;
        const pre = el('pre', 'md-pre');
        pre.append(el('code', '', code.join('\n')));
        rootNode.append(pre);
      } else if (/^#{1,4}\s/.test(line)) {
        const h = el('div', 'md-h');
        renderInline(line.replace(/^#+\s+/, ''), h);
        rootNode.append(h);
        i += 1;
      } else if (bullet.test(line) || numbered.test(line)) {
        const re = numbered.test(line) ? numbered : bullet;
        const list = el(re === numbered ? 'ol' : 'ul', 'md-list');
        while (i < lines.length && re.test(lines[i])) {
          const li = el('li');
          renderInline(lines[i].replace(re, ''), li);
          list.append(li);
          i += 1;
        }
        rootNode.append(list);
      } else if (/^>\s?/.test(line)) {
        const parts = [];
        while (i < lines.length && /^>\s?/.test(lines[i])) { parts.push(lines[i].replace(/^>\s?/, '')); i += 1; }
        const q = el('blockquote', 'md-quote');
        renderInline(parts.join('\n'), q);
        rootNode.append(q);
      } else if (!line.trim()) {
        i += 1;
      } else {
        const para = [];
        while (i < lines.length && lines[i].trim() && (para.length === 0 || !special(lines[i]))) { para.push(lines[i]); i += 1; }
        const p = el('p', 'md-p');
        renderInline(para.join('\n'), p);
        rootNode.append(p);
      }
    }
    return rootNode;
  }


  // Gentle Shell has actual child sessions: task/role metadata may arrive later and is not
  // session identity. Claude actors share their parent's session, so keep their actor isolation.
  const normId = (id) => String(id || '').replace(/^agent-/, '');
  const skey = (ev) => JSON.stringify([ev.source || '', ev.sessionId,
    ev.source === 'gentle-shell' ? '' : ev.actorId ? normId(ev.actorId) : ev.actor ? `unknown:${ev.id}` : '']);
  const shortModel = (m) => String(m || '').replace(/^claude-/, '');
  /** The pixel character of an agent (drawn in CSS). Decorative: hidden from assistive tech. */
  function mascot(agentId, size, source) {
    const m = el('span', 'mascot ' + (size || 'md'));
    m.dataset.agent = agentId;
    if (source) m.dataset.source = source;
    m.setAttribute('aria-hidden', 'true');
    return m;
  }
  const identityHue = (source, hue) => source === 'gentle-shell' ? 'var(--gentle-rose)' : hue;
  function sourceIdentity(node, source, hue) {
    if (source) node.dataset.source = source;
    node.style.setProperty('--hue', identityHue(source, hue));
  }
  // Entrance animations play once. Views redraw often, so a node created again within the animation
  // window resumes it where it was (negative delay) instead of restarting it.
  const ENTER_MS = 900;
  const firstSeen = new Map();
  function enterAge(key) {
    const now = Date.now();
    if (!firstSeen.has(key)) firstSeen.set(key, now);
    if (firstSeen.size > 4000) firstSeen.clear();
    return now - firstSeen.get(key);
  }
  function enterClass(node, key, cls) {
    const age = enterAge(key);
    if (age >= ENTER_MS) return;
    node.className = (node.className || '') + ' ' + cls;
    node.style.setProperty('--enter-delay', `-${age}ms`);
  }
  /** "run_command ×3 · requested": a tool the model asked for, whose outcome the source does not report. */
  function requestNode(it) {
    const n = el('div', 'treq');
    n.title = 'El modelo pidió ejecutar esta herramienta. Antigravity no informa cómo terminó.';
    const name = el('b', 'tn', it.tool);
    name.dataset.k = toolKind(it.tool);
    n.append(el('span', 'ic', '›'), name);
    if (it.count > 1) n.append(el('span', 'treq-n', `×${it.count}`));
    n.append(el('span', 'treq-s', 'solicitada'));
    return n;
  }
  /** The effort chip: what the provider reported for the call, or an explicit "not reported". */
  function effortChip(effort) {
    const known = !!effort;
    const c = el('span', 'mdl eff' + (known ? '' : ' none'), known ? `esfuerzo ${effort}` : 'esfuerzo no informado');
    c.title = known ? 'Informado por el proveedor para esta llamada' : 'El proveedor no informó el esfuerzo de esta llamada; no se adivina';
    return c;
  }

  // ===== data model ==============================================================
  /** Running counters (exact, unlike the capped feed): what the Today totals add up. */
  function newStats() { return { turns: 0, workMs: 0, tools: 0, failed: 0, byModel: {} }; }
  let firstTs = null; // first event this app run has seen
  // Per agent: sessions (live state), feed (ordered items), open (running tools by call id),
  // think (model-call spans). Views read this; they never own data.
  const store = new Map(AGENTS.map((meta) => [meta.id, {
    meta, sessions: new Map(), total: 0, feed: [], open: new Map(), perms: [], stats: newStats(),
  }]));
  let claudeUsageStatus = { state: 'waitingForStatusline', lastReceivedMs: null };
  // OpenCode quota is switched off for now (free models expose none); the view and the backend
  // poller stay in place so turning this on later is a one-line change here and in opencode_usage::ENABLED.
  const SHOW_OPENCODE_USAGE = false;
  let opencodeUsage = { state: 'waiting' };
  const usage = new Map(); // agent id -> PlanUsage (5-hour and weekly windows)
  const usageHist = new Map(); // 'agent|window' -> [{t, p}] readings since the window last reset
  const seen = new Set();
  let seq = 0;
  let terminalOrder = 0; // receipt order, independent of start times and timer redraws
  let curSrc = null; // source of the event being ingested
  let curSk = null; // session key of the event being ingested
  let curActor = null; // sub-agent kind of the event being ingested
  let paused = false;
  let buffered = [];

  function nextState(kind, prev) {
    switch (kind) {
      case 'session.start': case 'turn.end': case 'session.end': case 'error': return 'idle';
      case 'permission.request': return 'waiting';
      case 'prompt': case 'tool.start': case 'tool.end': case 'subagent.start':
      case 'subagent.end': case 'model.call': return 'active';
      // Written text is output, not a new burst of work: a transcript line that lands after the
      // turn already ended must not bring the agent back to "working".
      case 'message': return prev === 'idle' ? 'idle' : 'active';
      default: return prev;
    }
  }

  function addModelMs(a, model, ms) {
    if (!model || !(ms > 0) || ms > 30 * 60e3) return;
    a.stats.byModel[model] = (a.stats.byModel[model] || 0) + ms;
  }

  const GEN_ENDERS = ['tool.start', 'message', 'turn.end', 'error', 'permission.request', 'subagent.start'];

  function trackSession(a, ev, historical = false) {
    const k = skey(ev);
    const existing = a.sessions.get(k);
    const s = existing || { state: 'idle', running: new Map(), generatingSince: null, ts: ev.ts };
    const metadataOnly = ev.source === 'gentle-shell' && ev.kind === 'session.start' && !ev.text && !!(ev.actorId || ev.parentSessionId);
    if (!existing || !metadataOnly) { s.state = nextState(ev.kind, s.state); s.ts = ev.ts; }
    if (metadataOnly && !s.model && ev.model) { s.model = ev.model; s.effort = ev.effort; }
    s.project = ev.project || s.project;
    s.sessionId = ev.sessionId; s.source = ev.source || '';
    s.actorId = ev.actorId ? (ev.source === 'gentle-shell' ? ev.actorId : normId(ev.actorId)) : s.actorId;
    if (ev.source === 'gentle-shell' && ev.parentSessionId) s.parentSessionId = ev.parentSessionId;
    if (ev.actor || ev.actorId) { s.isSub = true; s.actor = ev.actor || s.actor || 'subagent'; }
    // Claude reports effort on hook events (tools, stop), not on the transcript lines that carry the
    // model: remember the latest one seen for THIS session and apply it to its model calls.
    if (ev.effort && ev.kind !== 'model.call' && ev.kind !== 'message') s.hookEffort = ev.effort;
    const key = ev.callId || ev.id;
    // time the model spent generating: from "call started" to the first thing it produced
    if (s.gen && GEN_ENDERS.includes(ev.kind)) { addModelMs(a, s.gen.model, ev.ts - s.gen.t); s.gen = null; }
    switch (ev.kind) {
      case 'prompt': s.running.clear(); s.generatingSince = ev.ts; s.turnStart = ev.ts; break;
      case 'model.call':
        if (ev.model) { s.model = ev.model; s.effort = ev.effort || s.hookEffort; } // a call's own effort wins; never inherited from a previous call
        if (ev.status === 'ok') {
          s.generatingSince = null;
          s.gen = null;
          addModelMs(a, ev.model || s.model, ev.durationMs); // exact when the source reports it
        } else {
          if (s.gen) addModelMs(a, s.gen.model, ev.ts - s.gen.t);
          s.gen = { t: ev.ts, model: ev.model || s.model };
          s.generatingSince = ev.ts;
        }
        break;
      case 'message': if (ev.model) { s.model = ev.model; s.effort = ev.effort || s.hookEffort; } break;
      case 'tool.start':
        s.generatingSince = null;
        s.running.set(key, { label: `${ev.tool || 'herramienta'} ${ev.detail || ''}`.trim(), ts: ev.ts });
        break;
      case 'subagent.start': s.running.set(key, { label: `subagente ${ev.tool || ''}`.trim(), ts: ev.ts }); break;
      case 'tool.end': s.running.delete(key); break;
      case 'subagent.end': {
        s.running.delete(key);
        // the sub-agent has its own live state: it is done now
        const sub = ev.source !== 'gentle-shell' && a.sessions.get(skey({ ...ev, actorId: ev.callId }));
        if (sub) { sub.state = 'idle'; sub.running.clear(); sub.generatingSince = null; sub.gen = null; if (!historical) sub.terminalOrder = ++terminalOrder; }
        break;
      }
      case 'permission.request':
        s.running.set('perm:' + key, { label: `esperándote: ${ev.tool || ''} ${ev.detail || ''}`.trim(), ts: ev.ts, wait: true });
        break;
      case 'turn.end': case 'session.end': case 'error': s.running.clear(); s.generatingSince = null; break;
      default: break;
    }
    if (ev.kind === 'tool.start' || ev.kind === 'tool.end') {
      for (const pk of [...s.running.keys()]) if (pk.startsWith('perm:')) s.running.delete(pk);
    }
    if (!historical && ['turn.end', 'session.end', 'error'].includes(ev.kind)) s.terminalOrder = ++terminalOrder;
    a.sessions.set(k, s);
    return s;
  }

  function pushItem(a, item) {
    item.id = item.id || `i${++seq}`;
    if (item.src === undefined) item.src = curSrc;
    if (item.sk === undefined) item.sk = curSk;
    if (item.actor === undefined) item.actor = curActor;
    item.rev = 0;
    a.feed.push(item);
    if (a.feed.length > MAX_FEED) a.feed.shift();
    return item;
  }

  function updateFeed(a, s, ev) {
    const sid = ev.sessionId;
    switch (ev.kind) {
      case 'prompt': pushItem(a, { type: 'prompt', ts: ev.ts, sid, text: ev.text }); break;
      case 'message': {
        // A step with no text and no detail (usually a tool-only step) has nothing to show.
        if (!ev.text && !ev.detail && !ev.tool) break;
        // Antigravity only reports that a tool was REQUESTED (never how it ended): show that, once per run.
        const isRequest = !!ev.tool && !ev.text;
        const last = a.feed[a.feed.length - 1];
        if (isRequest && last && last.req && last.tool === ev.tool && last.sk === curSk) {
          last.count += 1; last.rev += 1;
          break;
        }
        pushItem(a, { type: 'message', ts: ev.ts, text: ev.text, detail: ev.detail, sub: !!ev.actor, model: ev.model, effort: ev.effort || s.hookEffort, tool: ev.tool, req: isRequest, count: 1 });
        break;
      }
      case 'tool.start': case 'subagent.start': {
        const isSub = ev.kind === 'subagent.start';
        const it = pushItem(a, {
          type: 'tool', ts: ev.ts, end: null, status: 'pending', sid,
          tool: isSub ? 'subagent' : ev.tool, detail: isSub ? ev.tool : ev.detail,
          callId: ev.callId || ev.id,
        });
        a.open.set(it.callId, it);
        for (const p of a.perms) { p.resolved = true; p.rev++; }
        a.perms = [];
        break;
      }
      case 'tool.end': case 'subagent.end': {
        if (ev.kind === 'tool.end') {
          a.stats.tools += 1;
          if (ev.status === 'error') a.stats.failed += 1;
        }
        const it = a.open.get(ev.callId || '');
        if (it) {
          it.end = ev.ts; it.status = ev.status || 'ok'; it.durationMs = ev.durationMs; it.rev++;
          a.open.delete(it.callId);
          // close the sub-agent's own chat, if it produced one
          if (ev.kind === 'subagent.end' && ev.source !== 'gentle-shell') {
            const subKey = skey({ ...ev, actorId: ev.callId });
            if (a.feed.some((i) => i.sk === subKey)) {
              pushItem(a, { type: 'turn', ts: ev.ts, took: ev.ts - it.ts, sub: true, sk: subKey, actor: it.detail || 'subagent' });
            }
          }
        } else {
          pushItem(a, { type: 'tool', ts: ev.ts - (ev.durationMs || 0), end: ev.ts, status: ev.status || 'ok', sid,
            tool: ev.kind === 'subagent.end' ? 'subagent' : ev.tool,
            detail: ev.kind === 'subagent.end' ? ev.tool : ev.detail, durationMs: ev.durationMs });
        }
        for (const p of a.perms) { p.resolved = true; p.rev++; }
        a.perms = [];
        break;
      }
      case 'permission.request': a.perms.push(pushItem(a, { type: 'ask', ts: ev.ts, tool: ev.tool, detail: ev.detail, resolved: false })); break;
      case 'turn.end': {
        pushItem(a, { type: 'turn', ts: ev.ts, took: s.turnStart ? ev.ts - s.turnStart : null });
        a.stats.turns += 1;
        if (s.turnStart) a.stats.workMs += Math.max(0, ev.ts - s.turnStart);
        s.turnStart = null; // a second Stop for the same prompt must not count twice
        break;
      }
      case 'error': pushItem(a, { type: 'error', ts: ev.ts }); break;
      default: break;
    }
  }

  // ---- replayed history (backfill_session) -------------------------------------------------------
  // The backend replays a session's transcript with ids that start with "bf-" and the timestamps the
  // lines were written at. They fill the cards and the feed, but they are the past: they never change
  // what a session is doing now, never leave a tool "running", and do not count as today's work unless
  // they happened after this run started.
  const APP_START = Date.now();
  const isBackfill = (ev) => typeof ev.id === 'string' && ev.id.startsWith('bf-') && ev.source !== 'gentle-shell';
  const bfOpen = new Map(); // call id -> feed item, for replayed tools only (kept apart from live ones)
  const bfTurn = new Map(); // session key -> start of the replayed turn in progress
  function ingestBackfill(a, ev) {
    const quiet = ev.ts < APP_START;
    if (!quiet) firstTs = firstTs == null ? ev.ts : Math.min(firstTs, ev.ts);
    const k = skey(ev);
    let s = a.sessions.get(k);
    const newer = !s || ev.ts >= s.ts;
    if (!s) s = { state: 'idle', running: new Map(), generatingSince: null, ts: ev.ts };
    // Only identity and "last seen" move; the state, running work and model of a live session stay.
    if (newer) { s.ts = ev.ts; if (ev.kind === 'message' && ev.model) s.model = ev.model; }
    s.project = s.project || ev.project;
    s.sessionId = ev.sessionId; s.source = ev.source || '';
    if (ev.actorId) s.actorId = normId(ev.actorId);
    if (ev.actor || ev.actorId) { s.isSub = true; s.actor = ev.actor || s.actor || 'subagent'; }
    a.sessions.set(k, s);
    curSrc = ev.source || null;
    curSk = k;
    curActor = ev.actor || (ev.actorId ? 'subagent' : null);
    // A full feed already holds newer items than this one: it would be dropped right away.
    if (a.feed.length >= MAX_FEED && ev.ts < a.feed[0].ts) return;
    const target = { ...a, open: bfOpen, perms: [], stats: quiet ? newStats() : a.stats };
    if (ev.kind === 'prompt') bfTurn.set(k, ev.ts);
    const before = a.feed[a.feed.length - 1];
    updateFeed(target, { turnStart: bfTurn.get(k) ?? null, hookEffort: s.hookEffort }, ev);
    if (ev.kind === 'turn.end') bfTurn.delete(k);
    // Keep the feed in time order: a replayed item may be older than live ones already there.
    const added = a.feed[a.feed.length - 1];
    if (added !== before) {
      let i = a.feed.length - 1;
      while (i > 0 && a.feed[i - 1].ts > added.ts) { a.feed[i] = a.feed[i - 1]; i -= 1; }
      a.feed[i] = added;
    }
  }

  function ingest(ev) {
    if (seen.has(ev.id)) return; // can arrive both live and in the initial snapshot
    seen.add(ev.id);
    const a = store.get(ev.agent);
    if (!a) return;
    a.total += 1;
    if (isBackfill(ev)) return ingestBackfill(a, ev);
    firstTs = firstTs == null ? ev.ts : Math.min(firstTs, ev.ts);
    const current = a.sessions.get(skey(ev));
    const metadata = ev.source === 'gentle-shell' && ev.kind === 'session.start' && !ev.text && !!(ev.actorId || ev.parentSessionId);
    const historical = ev.source === 'gentle-shell' && current && ev.ts < current.ts && !metadata;
    // Replay contributes to the transcript and aggregate counters, but cannot rewind live work.
    const target = historical ? (a.replay ||= { ...a, sessions: new Map(), open: new Map(), perms: [] }) : a;
    const s = trackSession(target, ev, !!historical);
    curSrc = ev.source || null;
    curSk = skey(ev);
    curActor = ev.actor || (ev.actorId ? 'subagent' : null);
    updateFeed(target, s, ev);
  }

  const QUIET_MS = 20 * 1000; // "working" with no tool running and no model generating this long is over
  function effectiveState(s) {
    const age = Date.now() - s.ts;
    if (age > STALE_MS) return 'idle';
    if (s.state === 'active' && !s.running.size && !s.generatingSince && age > QUIET_MS) return 'idle';
    return s.state;
  }

  /** Everything a view needs to say about one agent right now. */
  function agentNow(a) {
    const entries = [...a.sessions.entries()];
    const sessions = entries.map(([, s]) => s);
    const mains = sessions.filter((s) => !s.isSub);
    const counted = mains.length ? mains : sessions; // sub-agents are not "sessions" in the header
    let state = 'none';
    if (sessions.some((s) => effectiveState(s) === 'waiting')) state = 'waiting';
    else if (sessions.some((s) => effectiveState(s) === 'active')) state = 'active';
    else if (sessions.length) state = 'idle';
    const lines = [];
    for (const [k, s] of entries) {
      if (effectiveState(s) === 'idle') continue;
      const sub = !!s.isSub;
      for (const r of s.running.values()) lines.push({ cls: r.wait ? 'wait' : '', label: r.label, since: r.ts, key: k, sub });
      if (!s.running.size && s.generatingSince) {
        lines.push({ cls: 'think', label: `pensando${s.model ? ' · ' + shortModel(s.model) : ''}…`, since: s.generatingSince, key: k, sub });
      }
    }
    lines.sort((x, y) => y.since - x.since);
    const latest = sessions.slice().sort((x, y) => y.ts - x.ts)[0];
    const busy = counted.filter((s) => effectiveState(s) !== 'idle').length;
    return { state, lines, latest, busy, sessions: counted.length };
  }

  function subText(a, now) {
    if (!now.latest) return 'No conectado';
    const proj = baseName(now.latest.project);
    return `${now.busy}/${now.sessions} activas · ${a.total} ${a.total === 1 ? 'evento' : 'eventos'} · ${fmtAgo(now.latest.ts)}${proj ? ' · ' + proj : ''}`;
  }

  function liveNode(line) {
    const n = el('div', 'live-item ' + line.cls);
    n.append(el('span', 'lbl', line.label), el('span', 'el', fmtElapsed(Date.now() - line.since)));
    return n;
  }
  function liveNodes(lines) {
    const out = lines.slice(0, MAX_LIVE_LINES).map(liveNode);
    if (lines.length > MAX_LIVE_LINES) out.push(el('div', 'live-more', `+${lines.length - MAX_LIVE_LINES} más en curso`));
    return out;
  }
  function lamp(state, hue) {
    const l = el('span', 'lamp');
    l.dataset.state = state;
    l.style.setProperty('--hue', hue);
    return l;
  }

  // ===== sessions as cards (shared by Thread and Columns) ========================
  // One card per session: what was sent, what the agent answered, its sub-agents and the files
  // it touched. Turns ("groups") stay the unit of the feed; sessions ("buckets") group them.
  const MAX_CARDS = 40;
  const MAX_FILES = 12;
  const CARD_STATE_TEXT = { waiting: 'esperándote', active: 'trabajando', idle: 'inactivo', finished: 'terminado', failed: 'fallido' };

  /** Turns of every agent in time order; running work joins the open turn of its session. */
  function feedGroups() {
    const itemGroup = new Map(); // feed item id -> id of the turn that shows it
    const merged = [];
    for (const a of store.values()) for (const it of a.feed) merged.push({ a, it });
    merged.sort((x, y) => x.it.ts - y.it.ts);
    const groups = [];
    const openBy = new Map(); // "agent|session[|subagent]" -> its current (not yet finished) turn
    const blank = () => ({ msgs: [], tools: [], touched: [], asks: [], took: null, live: [], closed: false });
    for (const { a, it } of merged) {
      const k = `${a.meta.id}|${it.sk}`;
      let cur = openBy.get(k);
      if (!cur || cur.closed || it.type === 'prompt') {
        cur = { id: it.id, a, sk: it.sk, ts: it.ts, src: it.src, actor: it.actor, ...blank() };
        groups.push(cur);
        openBy.set(k, cur);
        if (it.type === 'prompt') cur.prompt = it;
      }
      if (it.actor && (!cur.actor || cur.actor === 'subagent')) cur.actor = it.actor; // a specific kind beats the generic one
      itemGroup.set(it.id, cur.id);
      if (it.type === 'message') cur.msgs.push(it);
      else if (it.type === 'tool') { if (it.status !== 'pending') cur.tools.push(it); cur.touched.push(it); }
      else if (it.type === 'ask') cur.asks.push(it);
      else if (it.type === 'turn') { cur.took = it.took; cur.closed = true; cur.subDone = !!it.sub; }
      else if (it.type === 'error') cur.failed = true;
    }
    // Running work goes into the open turn of its own session or sub-agent, or starts a new one.
    const live = [];
    for (const a of store.values()) {
      const byKey = new Map();
      for (const l of agentNow(a).lines) {
        if (!byKey.has(l.key)) byKey.set(l.key, []);
        byKey.get(l.key).push(l);
      }
      for (const [key, lines] of byKey) if (lines.some((l) => l.cls !== 'wait')) live.push({ a, key, lines });
    }
    live.sort((x, y) => x.lines[0].since - y.lines[0].since);
    for (const { a, key, lines } of live) {
      const mine = [...groups].reverse().find((g) => g.a === a && g.sk === key);
      if (mine && !mine.closed) mine.live = lines;
      else groups.push({ id: `live-${a.meta.id}|${key}`, a, sk: key, ts: lines[0].since, actor: a.sessions.get(key)?.actor || null, ...blank(), live: lines });
    }
    for (const g of groups) {
      g.session = g.a.sessions.get(g.sk);
      if (g.session?.source === 'gentle-shell') g.actor = g.session.actor || g.actor;
      const lastCall = [...g.msgs].reverse().find((m) => m.model);
      g.model = lastCall?.model || g.session?.model;
      g.effort = lastCall ? lastCall.effort : g.session?.effort;
    }
    if (dismissed.size) {
      const hidden = (g) => !!g.session && (dismissed.has(g.session.sessionId) || dismissed.has(g.session.parentSessionId));
      return { groups: groups.filter((g) => !hidden(g)), itemGroup };
    }
    return { groups, itemGroup };
  }

  /** Sessions with their lineage. Ownership is explicit; ownership of a parent turn is not guessed. */
  function sessionBuckets(groups) {
    const buckets = new Map();
    // Gentle Shell sessions can use different model providers. Only source + actual session ID
    // joins their lineage; Claude actors retain their existing same-provider/session grouping.
    const bucketKey = (source, sid, agent) => JSON.stringify([source === 'gentle-shell' ? '' : agent, source, sid]);
    for (const g of groups) {
      const s = g.session;
      const key = bucketKey(s?.source, s?.sessionId, g.a.meta.id);
      if (!buckets.has(key)) buckets.set(key, { key, a: g.a, session: s, roots: [], children: new Map(), nested: [] });
      const b = buckets.get(key);
      if (s?.source === 'gentle-shell' || !s?.isSub) b.roots.push(g);
      else {
        if (!b.children.has(g.sk)) b.children.set(g.sk, []);
        b.children.get(g.sk).push(g);
      }
    }
    for (const b of buckets.values()) {
      const s = b.session;
      if (s?.source === 'gentle-shell' && s.parentSessionId) b.parent = buckets.get(bucketKey(s.source, s.parentSessionId));
    }
    // Cut cyclic edges before rendering. No member or event is dropped, including self cycles.
    for (const b of buckets.values()) {
      const path = new Set(); let cur = b;
      while (cur && !path.has(cur)) { path.add(cur); cur = cur.parent; }
      if (cur) { let member = cur; do { member.cycle = true; member = member.parent; } while (member !== cur); }
    }
    for (const b of buckets.values()) {
      if (b.cycle) b.parent = null;
      if (b.parent) b.parent.nested.push(b);
    }
    const all = [...buckets.values()];
    return { all, tops: all.filter((b) => !b.parent) };
  }

  // A terminal descendant moves its whole ancestor family, never its card alone.
  const listOrder = (list) => Math.max(0, ...list.map((g) => g.session?.terminalOrder || 0));
  const familyOrder = (b) => Math.max(listOrder(b.roots), ...[...b.children.values()].map(listOrder), ...b.nested.map(familyOrder));
  const lastActive = (list) => Math.max(0, ...list.map((g) => Math.max(g.ts, g.session?.ts || 0)));
  const familyActive = (b) => Math.max(lastActive(b.roots), ...[...b.children.values()].map(lastActive), ...b.nested.map(familyActive));
  /** The most recent MAX_CARDS families; finished ones first, in receipt order, so a new session lands at the
   *  bottom where the view follows (a working card never jumps). */
  function cardOrder(list) {
    const kept = new Set(list.slice().sort((x, y) => familyActive(y) - familyActive(x)).slice(0, MAX_CARDS));
    // Settled = done (or ended without a closing turn); anything still running or never ended stays below.
    const finished = (b) => {
      const state = cardState(sessionCard(b));
      return state === 'finished' || state === 'failed' || (state === 'idle' && familyOrder(b) > 0) ? 0 : 1;
    };
    return list.filter((b) => kept.has(b)).sort((x, y) => finished(x) - finished(y) || familyOrder(x) - familyOrder(y));
  }

  /** A card: one session (or one Claude actor inside it), its own turns and its sub-agent cards. */
  function sessionCard(b) {
    const isSub = b.session?.source === 'gentle-shell' && !!(b.session.isSub || b.session.parentSessionId);
    const s = b.roots.length ? b.roots[b.roots.length - 1].session : isSub ? b.session : null;
    const subs = [...b.children].sort((x, y) => listOrder(x[1]) - listOrder(y[1])).map(([key, list]) => ({
      key, a: list[0].a, s: list[0].session, own: list, subs: [], isSub: true, linked: b.roots.length > 0, cycle: false,
      sessionId: list[0].session?.sessionId, source: list[0].session?.source || '',
    }));
    subs.push(...b.nested.slice().sort((x, y) => familyOrder(x) - familyOrder(y)).map(sessionCard));
    return {
      key: isSub ? b.roots[0].sk : b.key, a: b.a, s, own: b.roots, subs, isSub, linked: !!b.parent, cycle: !!b.cycle,
      sessionId: b.session?.sessionId, source: b.session?.source || '',
    };
  }

  /** Identity notes of a sub-agent card: what is not known is said, never guessed. */
  function childNote(c) {
    const identified = !!c.s?.actorId || c.s?.source === 'gentle-shell';
    return `${identified ? '' : 'Identidad no disponible'}${c.cycle ? ' · Ciclo de linaje' : c.linked ? '' : ' · Padre no observado'}`.replace(/^ · /, '');
  }

  /** working / waiting for you / idle / finished / failed; sub-agents at work keep their card working. */
  function cardState(c) {
    const own = c.s ? effectiveState(c.s) : 'idle';
    if (own === 'waiting' || own === 'active') return own;
    const subs = c.subs.map(cardState);
    if (subs.includes('waiting')) return 'waiting';
    if (subs.includes('active')) return 'active';
    const last = c.own[c.own.length - 1];
    if (last?.failed) return 'failed';
    return last?.closed ? 'finished' : 'idle';
  }

  /** The public description of a card handed to card actions (C3). */
  const cardInfo = (c, state) => ({
    key: c.key, agent: c.a.meta.id, sessionId: c.sessionId ?? null, parentSessionId: c.s?.parentSessionId ?? null,
    project: c.s?.project ?? null, isSub: !!c.isSub, actor: c.isSub ? (c.s?.actor || 'subagent') : null,
    source: c.source || c.s?.source || '',
    // A Claude sub-agent lives inside its caller's session: its actor id is what scopes it. Gentle Shell
    // sub-agents are sessions of their own, so the session id alone scopes them.
    actorId: c.isSub && (c.source || c.s?.source) !== 'gentle-shell' ? (c.s?.actorId ?? null) : null,
    state, finished: state !== 'active' && state !== 'waiting' && !!c.own[c.own.length - 1]?.closed,
  });

  function zone(cls, label) {
    const z = el('div', 'sc-zone ' + cls);
    z.append(el('div', 'sc-label', label));
    return z;
  }

  // Only details the source reported for write/read tools, and only when they look like a path.
  const looksLikePath = (d) => d.length > 0 && d.length < 400 && !/^\w+:\/\//.test(d)
    && !/[\r\n*?"<>|]/.test(d.replace(/^[A-Za-z]:/, '')) && (/[\\/]/.test(d) || /^[^\s\\/]+\.[A-Za-z0-9]{1,10}$/.test(d));
  function touchedFiles(groups) {
    const write = new Set(); const read = new Set();
    for (const g of groups) for (const t of g.touched || []) {
      const kind = toolKind(t.tool);
      const d = String(t.detail || '').trim();
      if ((kind === 'write' || kind === 'read') && looksLikePath(d)) (kind === 'write' ? write : read).add(d);
    }
    for (const p of write) read.delete(p);
    return { write: [...write], read: [...read] };
  }
  function fileList(paths, kind) {
    const list = el('ul', 'sc-filelist');
    if (paths.length > MAX_FILES) list.append(el('li', 'sc-file-more', `+${paths.length - MAX_FILES} anteriores`));
    for (const p of paths.slice(-MAX_FILES)) {
      const li = el('li', 'sc-file', p);
      li.dataset.k = kind;
      li.title = p;
      list.append(li);
    }
    return list;
  }
  function filesZone(groups) {
    const { write, read } = touchedFiles(groups);
    const z = zone('sc-files', 'Archivos');
    z.append(write.length ? fileList(write, 'write') : el('p', 'sc-none', 'No se observaron cambios en archivos'));
    if (read.length) z.append(el('div', 'sc-sublabel', 'Leídos'), fileList(read, 'read'));
    return z;
  }

  // ---- C3: card actions. Later features (Ask, Terminal) add buttons to card headers through this.
  const cardActions = [];
  const actionButtons = new Map(); // "card key|action id" -> { button, info }: stable across redraws
  /** registerCardAction({ id, label, when(card), run(card) }); returns a function that removes it. */
  function registerCardAction(action) {
    if (!action || typeof action.id !== 'string' || typeof action.run !== 'function') {
      throw new TypeError('registerCardAction expects { id, label, when(card), run(card) }');
    }
    const i = cardActions.findIndex((x) => x.id === action.id);
    if (i >= 0) cardActions[i] = action; else cardActions.push(action);
    schedule();
    return () => {
      const j = cardActions.indexOf(action);
      if (j >= 0) { cardActions.splice(j, 1); schedule(); }
    };
  }
  window.radarCardActions = { register: registerCardAction };
  // The latest top-level card per session id, so the terminal view can ask about its real card.
  // Sessions the reader removed from view ("Quitar"). Only this local list changes: the agent's own
  // files and processes are never touched. Hidden until restored, also across restarts.
  const dismissed = (() => {
    try {
      const v = JSON.parse(localStorage.getItem('dismissed') || '[]');
      return new Set(Array.isArray(v) ? v.filter((x) => typeof x === 'string').slice(-500) : []);
    } catch (e) { return new Set(); }
  })();
  const saveDismissed = () => { try { localStorage.setItem('dismissed', JSON.stringify([...dismissed].slice(-500))); } catch (e) { /* storage unavailable */ } };
  const dismissedChildren = (() => {
    try {
      const v = JSON.parse(localStorage.getItem('dismissedChildren') || '[]');
      return new Set(Array.isArray(v) ? v.filter(x => typeof x === 'string').slice(-500) : []);
    } catch (e) { return new Set(); }
  })();
  const saveDismissedChildren = () => { try { localStorage.setItem('dismissedChildren', JSON.stringify([...dismissedChildren].slice(-500))); } catch (e) { /* storage unavailable */ } };
  // Real Gentle sessions can change providers; native actors belong to one provider and session.
  const childKey = (agent, source, key) => JSON.stringify([source === 'gentle-shell' ? '' : agent, key]);
  const cardChildKey = c => childKey(c.a.meta.id, c.source, c.key);
  function visibleCard(c) {
    const state = cardState(c); // include descendants before filtering them
    if (c.isSub && dismissedChildren.has(cardChildKey(c)) && state !== 'active' && state !== 'waiting') return null;
    c.subs = c.subs.map(visibleCard).filter(Boolean);
    return c;
  }
  const sessionStates = () => JSON.stringify([...store.values()].flatMap(a => [...a.sessions].map(([k, s]) => [a.meta.id, k, effectiveState(s)])));
  function dismissedNote() {
    const n = dismissed.size + dismissedChildren.size;
    const note = el('div', 'tdismissed');
    const back = el('button', 'btn tdismissed-restore', 'Restaurar');
    back.type = 'button';
    back.addEventListener('click', () => {
      if (dismissed.size) { dismissed.clear(); saveDismissed(); }
      if (dismissedChildren.size) { dismissedChildren.clear(); saveDismissedChildren(); }
      schedule();
    });
    note.append(el('span', '', n === 1 ? '1 sesión quitada' : `${n} sesiones quitadas`), back);
    return note;
  }
  const seenCards = new Map();
  function actionsRow(info) {
    if (info.sessionId && !info.isSub) {
      if (seenCards.size > 2000) seenCards.clear();
      seenCards.set(info.sessionId, info);
    }
    const row = el('div', 'sc-actions');
    for (const act of cardActions) {
      let show = false;
      try { show = typeof act.when === 'function' ? !!act.when(info) : true; } catch (err) { console.error(err); }
      if (!show) continue;
      const id = `${info.key}|${act.id}`;
      let entry = actionButtons.get(id);
      if (!entry) {
        const button = el('button', 'sc-act');
        button.type = 'button';
        entry = { button, info };
        button.addEventListener('click', () => {
          const current = cardActions.find((x) => x.id === act.id);
          try { current?.run(entry.info); } catch (err) { console.error(err); }
        });
        if (actionButtons.size > 2000) actionButtons.clear();
        actionButtons.set(id, entry);
      }
      entry.info = info;
      entry.button.dataset.action = act.id;
      entry.button.textContent = String(act.label ?? act.id);
      entry.button.title = entry.button.textContent;
      row.append(entry.button);
    }
    return row;
  }

  /** Updates a card header's state and time in place (also on timer ticks). */
  function syncCardHead(ref) {
    const state = cardState(ref.c);
    if (ref.state !== state) {
      ref.state = state;
      ref.st.dataset.state = state;
      ref.head.dataset.state = state; // the character poses with it (CSS)
      // The glyph (… ? – 0 1) is drawn by CSS from data-state, so the text stays the word.
      ref.st.replaceChildren(el('span', 'sc-word', CARD_STATE_TEXT[state]));
    }
    const last = ref.c.own[ref.c.own.length - 1];
    if (state === 'active' && last) {
      ref.time.dataset.since = String(last.ts);
      ref.time.textContent = fmtElapsed(Date.now() - last.ts);
      ref.time.title = 'Trabajando en este turno desde hace';
    } else {
      delete ref.time.dataset.since;
      const ts = ref.c.s?.ts || last?.ts;
      ref.time.textContent = ts ? fmtHM(ts) : '';
      ref.time.title = ts ? `Última actividad ${fmtTime(ts)}` : '';
    }
    return state;
  }

  /** Card header: agent, project, model/effort, state, time, source and the registered actions. */
  function cardHead(c, compact, refs) {
    const head = el('div', 'sc-head');
    sourceIdentity(head, c.source, c.a.meta.hue);
    const who = el('b', 'sc-who');
    const proj = baseName(c.s?.project);
    if (compact) {
      if (c.source === 'gentle-shell') who.append(mascot(c.a.meta.id, 'sm', c.source));
      who.append(document.createTextNode(proj || (c.sessionId ? `sesión ${String(c.sessionId).slice(0, 8)}` : 'sesión')));
      if (proj) who.title = c.s.project;
    } else {
      who.append(mascot(c.a.meta.id, 'md', c.source), document.createTextNode(c.a.meta.label));
      if (c.sessionId) who.title = `Sesión ${c.sessionId}`;
    }
    head.append(who);
    if (!compact && proj) { const p = el('span', 'sc-proj', proj); p.title = c.s.project; head.append(p); }
    if (c.isSub) {
      head.append(el('span', 'role', `subagente · ${subName(c.s?.actor)}`));
      const note = childNote(c);
      if (note) head.append(el('span', 'thread-child-note', note));
    }
    const last = c.own[c.own.length - 1];
    if (last?.model) head.append(el('span', 'mdl', shortModel(last.model)), effortChip(last.effort));
    const ref = { c, head, st: el('span', 'sc-state'), time: el('span', 'sc-time') };
    const state = syncCardHead(ref);
    head.append(ref.st, ref.time);
    if (c.source) head.append(el('span', 'via', SOURCE_NAME[c.source] || c.source));
    if (refs) refs.push(ref);
    head.append(actionsRow(cardInfo(c, state)));
    return head;
  }
  /** The index of the latest assistant message of a turn: earlier ones fold away in the card. */
  function latestSplit(msgs) {
    let i = msgs.length - 1;
    while (i > 0 && msgs[i].req) i -= 1;
    return Math.max(0, i);
  }

  // ===== view: columns ===========================================================
  const columns = (() => {
    let cols = new Map();
    let restoreSlot;

    function renderItem(it, hue) {
      switch (it.type) {
        case 'message': {
          if (it.req) return requestNode(it);
          const n = el('div', 'msg' + (it.sub ? ' sub' : ''));
          if (it.text) n.append(renderMarkdown(it.text));
          else { n.classList.add('hint'); n.textContent = writtenHint(it.detail); }
          if (it.model) { const meta = el('div', 'msg-meta'); meta.append(el('span', 'mdl', shortModel(it.model)), effortChip(it.effort)); n.append(meta); }
          return n;
        }
        case 'tool': {
          const n = el('div', 'tool');
          n.dataset.status = it.status;
          n.dataset.k = toolKind(it.tool);
          if (it.actor) { n.dataset.sub = '1'; n.title = `de un subagente (${it.actor})`; }
          n.style.setProperty('--hue', hue);
          const ic = el('span', 'ic', it.status === 'ok' ? '✓' : it.status === 'error' ? '✕' : '');
          const tx = el('span', 'tx');
          tx.append(el('b', 'tn', toolLabel(it.tool)), document.createTextNode(it.detail || ''));
          tx.title = `${it.tool ? toolLabel(it.tool) : ''} ${it.detail || ''}`.trim();
          const dur = el('span', 'dur', it.status === 'pending' ? fmtElapsed(Date.now() - it.ts) : fmtDur(it.durationMs));
          n.append(ic, tx, dur);
          return n;
        }
        case 'prompt': {
          const w = el('div', 'pwrap');
          w.append(el('div', 'divider', `prompt · ${fmtTime(it.ts)}`));
          if (it.text) w.append(promptNode(it));
          return w;
        }
        case 'turn': return el('div', 'divider', `${it.sub ? 'subagente terminado' : 'turno terminado'} · ${fmtTime(it.ts)}${it.took ? ' · ' + fmtElapsed(it.took) : ''}`);
        case 'ask': {
          const n = el('div', 'ask');
          n.dataset.resolved = it.resolved ? '1' : '0';
          n.append(document.createTextNode('Te necesita: '), el('code', '', `${it.tool || ''} ${it.detail || ''}`.trim()));
          return n;
        }
        case 'error': return el('div', 'oops', `Algo salió mal a las ${fmtTime(it.ts)}`);
        default: return el('div');
      }
    }

    function build(a) {
      const col = el('section', 'col');
      col.style.setProperty('--hue', a.meta.hue);
      const head = el('div', 'col-head');
      const title = el('div', 'col-title');
      const lampSlot = el('span');
      const face = el('span', 'face');
      face.append(mascot(a.meta.id, 'md'), lampSlot);
      title.append(face, el('span', 'name', a.meta.label), el('span', 'state'));
      head.append(title, el('div', 'col-sub'), el('div', 'col-model'));
      const body = el('div', 'col-body');
      body.addEventListener('pointerdown', (e) => {
        const b = e.target.closest('[data-pid]');
        if (!b) return;
        for (const ag of store.values()) {
          const it = ag.feed.find((i) => i.id === b.dataset.pid);
          if (it) { it.open = !it.open; it.rev += 1; schedule(); break; }
        }
      });
      const foot = el('div', 'col-foot');
      col.append(head, body, foot);
      return { col, head, body, foot, lampSlot, lampEl: null, drawnContent: '', drawnTerminal: 0 };
    }

    // Item nodes are kept across redraws (selection, one-time entrance); a sub-agent card opened
    // inside another card renders fresh copies so no node is ever shown twice.
    const nodes = new Map();
    const openHistory = new Set(); const openMore = new Set(); const openSubs = new Set();
    let heads = [];
    function itemNode(it, hue, fresh) {
      if (fresh) return renderItem(it, hue);
      let n = nodes.get(it.id);
      if (!n) {
        n = renderItem(it, hue); n.dataset.rev = it.rev; n.className = (n.className || '') + ' in'; n.addEventListener('animationend', () => n.classList.remove('in'), { once: true }); nodes.set(it.id, n);
      } else if (n.dataset.rev !== String(it.rev)) {
        const nn = renderItem(it, hue); nn.dataset.rev = it.rev; n.replaceWith(nn); nodes.set(it.id, nn); n = nn;
      }
      return n;
    }
    function disclose(cls, set, key, label) {
      const d = el('details', cls);
      d.open = set.has(key);
      d.addEventListener('toggle', () => { if (d.open) set.add(key); else set.delete(key); });
      d.append(el('summary', cls + '-sum', label));
      return d;
    }
    function toolSummary(g) {
      const chips = el('div', 'chips');
      if (g.tools.length) {
        const ms = g.tools.reduce((sum, t) => sum + (t.durationMs ?? (t.end ? t.end - t.ts : 0)), 0);
        const c = el('span', 'chip', `${g.tools.length} ${plural(g.tools.length, 'herramienta', 'herramientas')} · ${fmtElapsed(ms)}`);
        for (const k of [...new Set(g.tools.map((t) => toolKind(t.tool)))]) { const d = el('i', 'kdot'); d.dataset.k = k; c.append(d); }
        chips.append(c);
        const failed = g.tools.filter((t) => t.status === 'error').length;
        if (failed) chips.append(el('span', 'chip bad', `${failed} ${plural(failed, 'fallida', 'fallidas')}`));
      }
      return chips;
    }
    const turnEnd = (g) => el('div', 'divider', `${g.subDone ? 'subagente terminado' : 'turno terminado'}${g.took ? ' · ' + fmtElapsed(g.took) : ''}`);
    function compactZones(target, c, fresh) {
      const hue = c.a.meta.hue;
      const last = c.own[c.own.length - 1];
      const sent = zone('sc-sent', 'Enviado');
      if (last?.prompt?.text) sent.append(promptNode(last.prompt));
      else sent.append(el('p', 'sc-none', c.own.length ? 'No se observó prompt en este turno' : 'No se observó prompt'));
      const earlier = c.own.slice(0, -1);
      if (earlier.length) {
        const h = disclose('sc-history', openHistory, c.key, `${earlier.length} ${plural(earlier.length, 'turno anterior', 'turnos anteriores')}`);
        for (const g of earlier) {
          if (g.prompt) h.append(itemNode(g.prompt, hue, fresh));
          for (const m of g.msgs) h.append(itemNode(m, hue, fresh));
          for (const k of g.asks) h.append(itemNode(k, hue, fresh));
          const chips = toolSummary(g);
          if (chips.children.length) h.append(chips);
          if (g.closed) h.append(turnEnd(g));
        }
        sent.append(h);
      }
      const resp = zone('sc-resp', 'Respuesta');
      if (last) {
        const split = latestSplit(last.msgs);
        if (split > 0) {
          const more = disclose('sc-more', openMore, last.id, `${split} ${plural(split, 'mensaje anterior', 'mensajes anteriores')}`);
          for (const m of last.msgs.slice(0, split)) more.append(itemNode(m, hue, fresh));
          resp.append(more);
        }
        for (const m of last.msgs.slice(split)) resp.append(itemNode(m, hue, fresh));
        for (const k of last.asks) resp.append(itemNode(k, hue, fresh));
        for (const t of last.touched) if (t.status === 'pending') resp.append(itemNode(t, hue, fresh));
        const chips = toolSummary(last);
        if (chips.children.length) resp.append(chips);
        if (last.failed) resp.append(el('div', 'oops', 'Algo salió mal.'));
        if (last.closed) resp.append(turnEnd(last));
      } else resp.append(el('p', 'sc-none', 'No se observó respuesta'));
      const subs = zone('sc-subs', 'Subagentes');
      if (!c.subs.length) subs.append(el('p', 'sc-none', 'No se observaron subagentes'));
      for (const sub of c.subs) {
        const d = el('details', 'sc-subcard');
        sourceIdentity(d, sub.source, sub.a.meta.hue);
        d.open = openSubs.has(sub.key);
        d.addEventListener('toggle', () => { if (d.open) openSubs.add(sub.key); else openSubs.delete(sub.key); });
        const sum = el('summary', 'sc-subcard-sum');
        const state = cardState(sub);
        const word = el('span', 'sc-state', CARD_STATE_TEXT[state]);
        word.dataset.state = state;
        const model = [...sub.own].reverse().find((g) => g.model)?.model;
        if (sub.source === 'gentle-shell') sum.append(mascot(sub.a.meta.id, 'sm', sub.source));
        sum.append(el('b', 'thread-child-role', subName(sub.s?.actor)));
        if (model) sum.append(el('span', 'mdl', shortModel(model)));
        sum.append(word);
        const note = childNote(sub);
        if (note) sum.append(el('span', 'thread-child-note', note));
        const lastText = [...sub.own].reverse().flatMap((g) => [...g.msgs].reverse()).find((m) => m.text)?.text;
        if (lastText) sum.append(el('span', 'thread-child-last', promptPreview(lastText, 100)));
        d.append(sum, actionsRow(cardInfo(sub, state)));
        compactZones(d, sub, true);
        subs.append(d);
      }
      target.append(sent, resp, subs, filesZone(c.own));
      const ask = cardAsk.node(cardInfo(c, cardState(c)));
      if (ask) target.append(ask);
      if (!c.isSub) target.append(cardAsk.composer(cardInfo(c, cardState(c))));
    }
    function compactCard(c) {
      const card = el('section', 'scard compact');
      card.dataset.card = c.key;
      sourceIdentity(card, c.source, c.a.meta.hue);
      card.append(cardHead(c, true, heads));
      compactZones(card, c, false);
      return card;
    }
    /** Per agent, its top-level session families. */
    function cardsByAgent() {
      const { all } = sessionBuckets(feedGroups().groups);
      const by = new Map();
      for (const b of all) {
        if (b.parent) continue;
        if (!by.has(b.a)) by.set(b.a, []);
        by.get(b.a).push(b);
      }
      for (const [a, list] of by) by.set(a, cardOrder(list).map(sessionCard).map(visibleCard).filter(Boolean));
      return by;
    }

    function sync(a, cards) {
      const v = cols.get(a.meta.id);
      const now = agentNow(a);
      v.col.dataset.state = now.state;
      // status
      if (!v.lampEl) { v.lampEl = lamp(now.state, a.meta.hue); v.lampSlot.append(v.lampEl); }
      v.lampEl.dataset.state = now.state;
      v.head.querySelector('.state').textContent = STATE_TEXT[now.state];
      v.head.querySelector('.col-sub').textContent = subText(a, now);
      // model and effort of the most recently active session that has made a model call
      const withModel = [...a.sessions.values()].filter((s) => s.model).sort((x, y) => y.ts - x.ts)[0];
      const slot = v.head.querySelector('.col-model');
      slot.replaceChildren(...(withModel ? [el('span', 'mdl', shortModel(withModel.model)), effortChip(withModel.effort)] : []));
      v.foot.replaceChildren(...liveNodes(now.lines));

      // body: this agent's session cards, finished ones at the bottom. Follow new content near the
      // bottom, never a completion that only reorders cards.
      const body = v.body;
      const stick = body.scrollHeight - body.scrollTop - body.clientHeight < 48;
      const keep = body.scrollTop;
      const shown = cards.map(compactCard);
      if (!shown.length) {
        shown.push(el('p', 'col-empty', now.state === 'none'
          ? 'Aún sin señal. Este agente no está conectado.'
          : 'Aún no hay nada que mostrar.'));
      }
      body.replaceChildren(...shown);
      const content = JSON.stringify(a.feed.map((it) => [it.id, it.rev]));
      body.scrollTop = stick && content !== v.drawnContent && terminalOrder === v.drawnTerminal ? body.scrollHeight : keep;
      v.drawnContent = content;
      v.drawnTerminal = terminalOrder;
    }
    function syncAll() {
      heads = [];
      restoreSlot.replaceChildren(...(dismissed.size || dismissedChildren.size ? [dismissedNote()] : []));
      const by = cardsByAgent();
      for (const a of store.values()) sync(a, by.get(a) || []);
      const ids = new Set([...store.values()].flatMap((a) => a.feed.map((it) => it.id)));
      for (const id of nodes.keys()) if (!ids.has(id)) nodes.delete(id);
    }

    function layout() {
      let count = 0;
      for (const a of store.values()) {
        const state = agentNow(a).state;
        const attention = a.perms.length || a.feed.some(it => (it.type === 'error' || it.type === 'tool' && it.status === 'error') && Date.now() - (it.end || it.ts) < 30 * 60000);
        const visible = state === 'active' || state === 'waiting' || !!attention;
        cols.get(a.meta.id).col.hidden = !visible;
        if (visible) count++;
      }
      const wrap = $('view').firstElementChild;
      wrap.style.gridTemplateColumns = Array(count).fill('minmax(0, 1fr)').join(' ');
      let empty = wrap.querySelector('.columns-empty');
      if (!count && !empty) { empty = el('p', 'columns-empty', 'Ningún agente trabajando. Los agentes activos aparecen aquí automáticamente.'); wrap.append(empty); }
      if (count && empty) empty.remove();
    }

    return {
      mount(root) {
        cols = new Map();
        const wrap = el('div', 'cols');
        for (const a of store.values()) {
          const v = build(a); cols.set(a.meta.id, v); wrap.append(v.col);
        }
        restoreSlot = el('div');
        root.replaceChildren(wrap, restoreSlot);
        for (const v of cols.values()) v.body.scrollTop = 0;
        syncAll();
        layout();
        for (const v of cols.values()) v.body.scrollTop = v.body.scrollHeight;
      },
      update() { syncAll(); layout(); },
      tick() {
        layout();
        for (const ref of heads) syncCardHead(ref);
        for (const a of store.values()) {
          const v = cols.get(a.meta.id);
          const now = agentNow(a);
          v.foot.replaceChildren(...liveNodes(now.lines));
          v.head.querySelector('.col-sub').textContent = subText(a, now);
          for (const it of a.open.values()) {
            const dur = nodes.get(it.id)?.querySelector('.dur');
            if (dur) dur.textContent = fmtElapsed(Date.now() - it.ts);
          }
        }
      },
    };
  })();

  // ===== plan usage =============================================================
  const fmtIn = (ms) => {
    const m = Math.max(0, Math.round(ms / 60000));
    if (m < 60) return `${m}m`;
    const h = Math.floor(m / 60);
    if (h < 48) return `${h}h ${pad(m % 60)}m`;
    return `${Math.floor(h / 24)}d ${h % 24}h`;
  };

  /** Keeps the readings of each window so a burn rate can be worked out. */
  function recordUsage(u) {
    for (const w of u.windows) {
      const key = `${u.agent}|${w.label}`;
      let arr = usageHist.get(key) || [];
      const last = arr[arr.length - 1];
      if (last && w.usedPercent < last.p - 3) arr = []; // the window reset
      const t = u.updatedMs || Date.now();
      if (!(last && last.p === w.usedPercent && t - last.t < 45000)) {
        arr.push({ t, p: w.usedPercent });
        arr.sort((r1, r2) => r1.t - r2.t); // readings can arrive out of order
      }
      if (arr.length > 500) arr.splice(0, arr.length - 500);
      usageHist.set(key, arr);
    }
  }

  /**
   * What the current pace means for this window. Short windows use the recent burn rate
   * (last 30 min of readings); otherwise the average pace since the window started.
   * Returns { text, level }.
   */
  function forecastFor(agentId, w, now) {
    if (!w.resetsAt || w.resetsAt <= now || !w.windowMins) return null;
    const total = w.windowMins * 60000;
    const start = w.resetsAt - total; // readings before the window began belong to the previous one
    const toReset = w.resetsAt - now;
    const hist = (usageHist.get(`${agentId}|${w.label}`) || []).filter((r) => r.t >= start);
    const base = {};
    if (w.usedPercent >= 100) return { ...base, text: 'Límite alcanzado', level: 'high' };

    let rate = null;
    let recent = false;
    if (hist.length >= 2) {
      const last = hist[hist.length - 1];
      const first = hist.find((r) => last.t - r.t <= 30 * 60000) || hist[0];
      const dt = last.t - first.t;
      if (dt >= 4 * 60000) {
        recent = true;
        rate = Math.max(0, (last.p - first.p) / dt);
      }
    }
    if (rate == null) {
      const elapsed = total - toReset;
      if (elapsed > total * 0.03 && w.usedPercent > 0) rate = w.usedPercent / elapsed;
    }
    if (rate == null || rate === 0) return null;

    const etaMs = (100 - w.usedPercent) / rate;
    // Only worth saying when the quota will be gone before it resets.
    return etaMs < toReset ? { ...base, rate, etaMs, text: `Se agotará en ~${fmtIn(etaMs)}`, level: 'high' } : null;
  }

  function opencodeUsageNode() {
    const sec = el('div', 'u-agent');
    sec.style.setProperty('--hue', 'var(--opencode)');
    sec.append(el('b', 'u-head', 'OpenCode'));
    const report = opencodeUsage || { state: 'waiting' };
    sec.append(el('p', 'u-none', 'Cuota no expuesta. Los pasos no son conteos de solicitudes a la API; el costo informado no es facturación de suscripción.'));
    if (report.state !== 'available' || !report.snapshot) {
      sec.append(el('p', 'u-none', report.state === 'waiting' ? 'Esperando las estadísticas de OpenCode…' : `Estadísticas de OpenCode: ${report.state}.`));
      return sec;
    }
    const s = report.snapshot;
    const count = n => Number.isSafeInteger(n) && n >= 0 ? String(n) : 'no disponible';
    const cost = n => typeof n === 'number' && Number.isFinite(n) && n >= 0 ? `$${n}` : 'no disponible';
    const line = (label, row) => {
      const t = row.tokens || {}, c = t.cache || {};
      sec.append(el('p', 'u-none', `${label}: pasos ${count(row.steps)} · Costo informado: ${cost(row.cost)} · entrada ${count(t.input)} · salida ${count(t.output)} · razonamiento ${count(t.reasoning)} · lectura de caché ${count(c.read)} · escritura de caché ${count(c.write)}`));
    };
    sec.append(el('p', 'u-none', `Rango de la CLI: ${new Date(s.range.from).toLocaleString()} – ${new Date(s.range.to).toLocaleString()} · Último informe: ${new Date(report.updatedMs).toLocaleString()}`));
    line('Hoy (CLI --days 0; totales independientes)', s);
    sec.append(el('p', 'u-none', `Sesiones ${count(s.sessions)} · subagentes ${count(s.subagents)} · prompts ${count(s.prompts)} · Modelos (hasta 5; no exhaustivo)`));
    for (const row of s.models) line(`${row.model.providerID}/${row.model.id}${row.model.variant ? ` (${row.model.variant})` : ''}`, row);
    return sec;
  }

  /** A short window name for the compact strip ("5h", "7d", "Argon 7d"). */
  function winLabel(w) {
    const m = w.windowMins;
    const time = m ? (m % 1440 === 0 ? `${m / 1440}d` : m % 60 === 0 ? `${m / 60}h` : `${m}m`) : '';
    const parts = String(w.label || '').split('·').map((s) => s.trim()).filter(Boolean);
    if (!time || parts.length < 2) return time || String(w.label || '');
    const group = parts.slice(0, -1).join(' ')
      .replace(/^Gemini\s+\d+(?:\.\d+)?\s+/i, '')
      .replace(/\bmodels?\b/gi, '')
      .replace(/\band\b/gi, '+')
      .replace(/\s*\+\s*/g, '+')
      .replace(/\s+/g, ' ')
      .trim();
    return group ? `${group} ${time}` : time;
  }

  /** One meter row: used/left is the only claim, the forecast is an extra line. */
  function usageRow(meta, w, now, label, fc = forecastFor(meta.id, w, now), rail = false) {
    const expired = w.resetsAt != null && w.resetsAt <= now;
    const pct = expired ? 0 : Math.max(0, Math.min(100, w.usedPercent));
    const row = el('div', 'u-row');
    row.dataset.level = pct >= 90 ? 'high' : pct >= 70 ? 'mid' : 'ok';
    const bar = el('div', 'u-bar');
    const fill = el('i');
    fill.style.width = `${pct}%`;
    bar.append(fill);
    const left = 100 - Math.round(pct);
    const detail = expired ? 'ventana reiniciada' : `${Math.round(pct)}% usado · ${left}% restante`;
    const lbl = el('span', 'u-lbl', label || w.label);
    if (label) lbl.title = w.label;
    row.append(lbl, el('span', 'u-pct', expired ? '—' : `${Math.round(w.usedPercent)}%`), bar, el('span', 'u-left', detail));
    const reset = w.resetsAt && w.resetsAt > now ? `reinicia en ${fmtIn(w.resetsAt - now)}` : '';
    row.dataset.key = `window:${w.label}`;
    if (rail) {
      row.append(el('span', 'u-rem', expired ? 'reiniciado' : `${left}% restante`));
    }
    if (reset) row.append(el('span', 'u-reset', reset));
    if (fc) {
      const f = el('span', 'u-fc', fc.text);
      f.dataset.level = fc.level;
      row.append(f);
    }
    row.title = `${w.label} · ${detail}${reset ? ` · ${reset}` : ''}${fc ? ` · ${fc.text}` : ''}`;
    return row;
  }

  /** The compact meters in the right column; Claude and Codex stay visible even while waiting. */
  function usageCards() {
    const box = el('div', 'usage usage-top');
    const now = Date.now();
    if (SHOW_OPENCODE_USAGE) box.append(opencodeUsageNode());
    for (const meta of AGENTS.filter((m) => m.id !== 'opencode')) {
      const u = usage.get(meta.id);
      const has = !!(u && u.windows && u.windows.length);
      const always = meta.id === 'claude' || meta.id === 'codex';
      if (!has && !always) continue;
      const sec = el('div', 'u-agent');
      sec.dataset.key = meta.id;
      sec.style.setProperty('--hue', meta.hue);
      const head = el('div', 'u-head');
      head.append(el('b', '', meta.label));
      if (has && u.plan) head.append(el('span', 'u-plan', u.plan));
      const fcs = has ? u.windows.map((w) => forecastFor(meta.id, w, now)) : [];
      const warn = fcs.find((f) => f && f.level === 'high');
      if (warn) {
        const mark = el('span', 'u-warn', '!');
        mark.title = warn.text;
        head.append(mark);
      }
      sec.append(head);
      if (!has) {
        const state = claudeUsageStatus.state;
        const text = meta.id === 'claude'
          ? (state === 'waitingForStatusline'
            ? 'Esperando la línea de estado'
            : state === 'connectedWithoutLimits'
              ? 'No se informaron límites de cuota'
              : 'Esperando a Claude…')
          : `Esperando a ${meta.label}…`;
        sec.append(el('p', 'u-none', text));
      } else {
        u.windows.forEach((w, i) => sec.append(usageRow(meta, w, now, winLabel(w), fcs[i], true)));
      }
      box.append(sec);
    }
    if (!box.children.length) box.append(el('p', 'u-none', 'Aún no hay datos de uso.'));
    return box;
  }

  /** One meter per window; `compact` drops the agent heading (used inside the Thread rail). */
  function usageNode(compact) {
    const box = el('div', 'usage');
    const now = Date.now();
    if (SHOW_OPENCODE_USAGE) box.append(opencodeUsageNode());
    for (const meta of AGENTS.filter((m) => m.id !== 'opencode')) {
      const u = usage.get(meta.id);
      if (compact && !u && meta.id !== 'claude') continue;
      const sec = el('div', 'u-agent');
      sec.style.setProperty('--hue', meta.hue);
      const head = el('div', 'u-head');
      head.append(el('b', '', meta.label), el('span', 'u-plan', u && u.plan ? u.plan : ''));
      sec.append(head);
      if (meta.id === 'claude') {
        const state = claudeUsageStatus.state;
        const text = state === 'waitingForStatusline'
          ? 'Esperando la línea de estado de Claude Code. Consulta el README para configurarla; Radar debe estar abierto cuando la envíe.'
          : state === 'connectedWithoutLimits'
            ? 'Línea de estado recibida; no se informaron límites de cuota. Se desconoce la cuota restante.'
            : '';
        if (text) sec.append(el('p', 'u-none', text));
        if (!u) { box.append(sec); continue; }
      }
      if (!u) {
        sec.append(el('p', 'u-none', meta.id === 'agy'
          ? 'Esperando a Antigravity…'
          : 'Esperando a Codex…'));
        box.append(sec);
        continue;
      }
      for (const w of u.windows) sec.append(usageRow(meta, w, now));
      box.append(sec);
    }
    if (!box.children.length) box.append(el('p', 'u-none', 'Aún no hay datos de uso.'));
    return box;
  }

  // ===== shared wording ==========================================================
  /** One plain-language phrase for what an agent is doing, from agentNow(). */
  function phraseFor(now) {
    if (now.state === 'none') return 'Sin señal aún';
    if (now.state === 'waiting') return 'Te necesita';
    const first = now.lines[0];
    if (first) {
      if (first.cls === 'think') return 'Pensando';
      const tool = first.label.split(' ')[0];
      if (tool === 'Bash') return 'Ejecutando un comando';
      if (['Read', 'Grep', 'Glob'].includes(tool)) return 'Leyendo archivos';
      if (['Edit', 'Write', 'NotebookEdit'].includes(tool)) return 'Editando archivos';
      if (tool === 'subagente') return 'Ejecutando un subagente';
      return `Usando ${tool}`;
    }
    return now.state === 'idle' ? 'En reposo' : 'Trabajando';
  }

  // ===== view: thread ============================================================
  // One conversation mixing every agent. Tools are folded into a chip ("4 tools · 38 s");
  // a rail on the right keeps the state of each agent. Only changed data rebuilds the DOM,
  // timers tick in place so text stays selectable.
  const thread = (() => {
    let root; let scroller; let agentsBox; let usageBox; let attBox; let todayBox; let tickN = 0;
    const unfolded = new Set();
    const childOpen = new Map(); // sub-agent card key -> open, once the reader toggled it
    const openHistory = new Set(); // card keys whose earlier turns are expanded
    const openMore = new Set(); // turn ids whose earlier messages are expanded
    let itemGroup = new Map(); // feed item id -> id of the group that shows it
    let groupOpeners = new Map(); // turn id -> disclosures to open so it can be seen
    let cardHeads = [];
    let lastGroups = [];
    let updateThreadEdges = () => {}; let updateRailEdges = () => {};
    const messageNodes = new Map();
    const seenMessages = new Set();
    const childNodes = new Map();
    let drawnTerminalOrder = 0;
    let drawnContent = ''; // feed identity/revision, not rail, metadata or elapsed time

    function buildGroups() {
      const built = feedGroups();
      itemGroup = built.itemGroup;
      return built.groups;
    }

    function chip(text, cls) { return el('span', 'chip' + (cls ? ' ' + cls : ''), text); }

    function messageNode(m) {
      if (m.req) return requestNode(m);
      let box = messageNodes.get(m.id);
      if (!box) {
        box = el('div', 'tmsg' + (m.sub ? ' sub' : '') + (m.text ? '' : ' hint'));
        if (m.text) box.append(renderMarkdown(m.text));
        else box.textContent = writtenHint(m.detail);
        if (!seenMessages.has(m.id)) {
          seenMessages.add(m.id);
          box.classList.add('message-enter');
          box.addEventListener('animationend', () => box.classList.remove('message-enter'), { once: true });
        }
        messageNodes.set(m.id, box);
      }
      // Reparenting a cached node must not restart its entrance mid-animation.
      else box.classList.remove('message-enter');
      return box;
    }

    /** One turn. As the latest turn of a card (`latest`), its prompt sits in "Sent" and earlier messages fold. */
    function renderGroup(g, latest) {
      const wrap = el('div', 'tg' + (g.actor ? '' : ' thread-root'));
      wrap.dataset.gid = g.id;
      sourceIdentity(wrap, g.session?.source, g.a.meta.hue);
      enterClass(wrap, 'g:' + g.id, 'enter');
      // The card header names the agent, project and source; a turn keeps its time and model call.
      const head = el('div', 'th');
      head.append(el('span', 'tt', fmtHM(g.ts)));
      if (g.model) head.append(el('span', 'mdl', shortModel(g.model)), effortChip(g.effort));
      if (g.actor) {
        head.append(el('span', 'role', g.actor === 'subagent' ? 'subagente' : `subagente · ${g.actor}`));
        wrap.dataset.sub = '1';
      }
      const body = el('div', 'tbody');
      if (!latest && g.prompt && g.prompt.text) body.append(promptNode(g.prompt));
      const split = latest ? latestSplit(g.msgs) : 0;
      if (split > 0) {
        const more = el('details', 'sc-more');
        more.open = openMore.has(g.id);
        more.addEventListener('toggle', () => { if (more.open) openMore.add(g.id); else openMore.delete(g.id); });
        more.append(el('summary', 'sc-more-sum', `${split} ${plural(split, 'mensaje anterior', 'mensajes anteriores')}`));
        for (const m of g.msgs.slice(0, split)) more.append(messageNode(m));
        body.append(more);
      }
      for (const m of g.msgs.slice(split)) body.append(messageNode(m));
      for (const k of g.asks) {
        const ask = el('div', 'ask');
        ask.dataset.resolved = k.resolved ? '1' : '0';
        ask.append(document.createTextNode('Te necesita: '), el('code', '', `${k.tool || ''} ${k.detail || ''}`.trim()));
        body.append(ask);
      }
      const chips = el('div', 'chips');
      if (g.tools.length) {
        const ms = g.tools.reduce((sum, t) => sum + (t.durationMs ?? (t.end ? t.end - t.ts : 0)), 0);
        const failed = g.tools.filter((t) => t.status === 'error').length;
        const open = unfolded.has(g.id);
        const b = el('button', 'chip fold');
        b.type = 'button';
        b.dataset.fold = g.id;
        b.setAttribute('aria-expanded', String(open));
        b.append(document.createTextNode(`${open ? '▾' : '▸'} ${g.tools.length} ${plural(g.tools.length, 'herramienta', 'herramientas')} · ${fmtElapsed(ms)}`));
        // one dot per kind of tool used, so the colours tell what happened before unfolding
        for (const k of [...new Set(g.tools.map((t) => toolKind(t.tool)))]) {
          const d = el('i', 'kdot');
          d.dataset.k = k;
          b.append(d);
        }
        chips.append(b);
        if (failed) chips.append(chip(`${failed} ${plural(failed, 'fallida', 'fallidas')}`, 'bad'));
      }
      for (const l of g.live.filter((x) => x.cls !== 'wait')) {
        const live = el('span', 'chip live' + (l.cls ? ' ' + l.cls : ''));
        live.append(el('span', 'sp'));
        if (l.cls) live.append(document.createTextNode(`${l.label} `));
        else {
          const [first, ...rest] = l.label.split(' ');
          const tn = el('b', 'tn', first);
          tn.dataset.k = toolKind(first);
          live.append(tn, document.createTextNode(` ${rest.join(' ')} `));
        }
        const t = el('span', 'el', fmtElapsed(Date.now() - l.since));
        t.dataset.since = String(l.since);
        live.append(t);
        chips.append(live);
      }
      if (chips.children.length) body.append(chips);
      if (unfolded.has(g.id) && g.tools.length) {
        const list = el('div', 'unfolded');
        for (const t of g.tools) {
          const r = el('div', 'tl');
          r.dataset.status = t.status;
          r.dataset.k = toolKind(t.tool);
          const tx = el('span', 'tx');
          tx.append(el('b', 'tn', toolLabel(t.tool)), document.createTextNode(t.detail ? ' ' + t.detail : ''));
          r.append(el('span', 'ic', t.status === 'error' ? '✕' : '✓'), tx, el('span', 'dur', fmtDur(t.durationMs)));
          list.append(r);
        }
        body.append(list);
      }
      if (!body.children.length) body.append(el('div', 'tmsg hint', g.failed ? 'Algo salió mal.' : 'Prompt enviado.'));
      wrap.append(head, body);
      return wrap;
    }

    // One card per session. Session ownership is explicit; ownership of a particular parent turn is
    // not, so a session's turns stay together rather than guessing a caller by timestamp or model.
    function renderTree(groups) {
      const { tops } = sessionBuckets(groups);
      const retainedChildren = new Set();
      groupOpeners = new Map();
      cardHeads = [];
      const openers = []; // disclosures enclosing what is being rendered (for Attention jumps)
      const appendGroups = (target, list, latest) => {
        for (const g of list) {
          groupOpeners.set(g.id, [...openers]);
          target.append(renderGroup(g, latest));
          if (g.closed) target.append(el('div', 'tturn', `${g.subDone ? 'subagente terminado' : 'turno terminado'}${g.took ? ' · ' + fmtElapsed(g.took) : ''}`));
        }
      };
      // Sent (latest prompt, earlier turns folded), Response (latest turn), Sub-agents, Files.
      const zones = (target, c) => {
        const last = c.own[c.own.length - 1];
        const sent = zone('sc-sent', 'Enviado');
        if (last?.prompt?.text) sent.append(promptNode(last.prompt));
        else sent.append(el('p', 'sc-none', c.own.length ? 'No se observó prompt en este turno' : 'No se observó prompt'));
        const earlier = c.own.slice(0, -1);
        if (earlier.length) {
          const h = el('details', 'sc-history');
          h.open = openHistory.has(c.key);
          h.addEventListener('toggle', () => { if (h.open) openHistory.add(c.key); else openHistory.delete(c.key); });
          h.append(el('summary', 'sc-history-sum', `${earlier.length} ${plural(earlier.length, 'turno anterior', 'turnos anteriores')}`));
          openers.push(['h', c.key]);
          appendGroups(h, earlier, false);
          openers.pop();
          sent.append(h);
        }
        const resp = zone('sc-resp', 'Respuesta');
        if (last) appendGroups(resp, [last], true);
        else resp.append(el('p', 'sc-none', 'No se observó respuesta'));
        const subs = zone('sc-subs', 'Subagentes');
        if (c.subs.length) for (const sub of c.subs) subs.append(disclosure(sub, false));
        else subs.append(el('p', 'sc-none', 'No se observaron subagentes'));
        target.append(sent, resp, subs, filesZone(c.own));
        const ask = cardAsk.node(cardInfo(c, cardState(c)));
        if (ask) target.append(ask);
        if (!c.isSub) target.append(cardAsk.composer(cardInfo(c, cardState(c))));
      };
      // A sub-agent: a compact card (role, model, state, last message) that opens to its full card.
      const disclosure = (c, topLevel) => {
        const s = c.s;
        const identified = !!s?.actorId || s?.source === 'gentle-shell';
        const identity = s?.actorId || (identified ? s.sessionId : `unknown:${c.own[0].id}`);
        retainedChildren.add(c.key);
        let child = childNodes.get(c.key);
        if (!child) {
          child = el('details', 'thread-child');
          child.append(el('summary', 'thread-child-heading'));
          // Only the reader's toggles are remembered, not the ones this code makes.
          child.addEventListener('toggle', () => {
            if (child.open === child.expected) return;
            child.expected = child.open;
            childOpen.set(c.key, child.open);
          });
          childNodes.set(c.key, child);
          enterClass(child, 'c:' + c.key, 'spawn');
        } else child.classList.remove('spawn');
        const open = childOpen.has(c.key) ? childOpen.get(c.key) : topLevel;
        child.expected = open;
        if (child.open !== open) child.open = open;
        child.dataset.identity = identity;
        sourceIdentity(child, c.source, c.a.meta.hue);
        const model = [...c.own].reverse().find(g => g.model)?.model;
        const summary = child.firstElementChild;
        const heading = el('span', 'thread-child-title');
        heading.append(mascot(c.a.meta.id, 'sm', c.source), el('b', 'thread-child-role', subName(s?.actor)));
        if (model) heading.append(el('span', 'mdl', shortModel(model)));
        const state = s ? effectiveState(s) : 'idle';
        const status = el('span', 'thread-child-status', stateWord({ state }));
        status.dataset.state = state;
        heading.dataset.state = state; // the sub-agent's character poses with it (CSS)
        heading.append(status);
        summary.replaceChildren(heading, el('span', 'thread-child-identity', identity));
        const note = childNote(c);
        if (note) summary.append(el('span', 'thread-child-note', note));
        const lastText = [...c.own].reverse().flatMap(g => [...g.msgs].reverse()).find(m => m.text)?.text;
        if (lastText) summary.append(el('span', 'thread-child-last', promptPreview(lastText, 100)));
        child.replaceChildren(summary, actionsRow(cardInfo(c, cardState(c))));
        openers.push(['c', c.key]);
        zones(child, c);
        openers.pop();
        return child;
      };
      const renderCard = (c) => {
        const card = el('section', 'scard');
        card.setAttribute('tabindex', '0');
        card.dataset.card = c.key;
        sourceIdentity(card, c.source, c.a.meta.hue);
        enterClass(card, 'card:' + c.key, 'enter');
        // A session whose parent was not observed (or is cyclic) stays a sub-agent card, unconcealed.
        if (c.isSub) { card.className += ' scard-orphan'; card.append(disclosure(c, true)); return card; }
        card.className += c.own.length && c.subs.length ? ' thread-session' : ' thread-entry';
        card.append(cardHead(c, false, cardHeads));
        zones(card, c);
        return card;
      };
      const nodes = cardOrder(tops).map(sessionCard).map(visibleCard).filter(Boolean).map(renderCard);
      for (const key of childNodes.keys()) if (!retainedChildren.has(key)) childNodes.delete(key);
      return nodes;
    }

    // ---- Today: running totals across every agent ----
    function liveWorkMs(a) {
      let ms = 0;
      for (const s of a.sessions.values()) {
        if (effectiveState(s) !== 'idle' && s.turnStart) ms += Math.min(Date.now() - s.turnStart, 4 * 3600e3);
      }
      return ms;
    }

    function todayNode() {
      const box = el('div', 'today');
      const head = el('div', 'td-head');
      head.append(el('b', '', 'Hoy'));
      if (firstTs != null) {
        const d = new Date(firstTs);
        const sameDay = d.toDateString() === new Date().toDateString();
        head.append(el('span', 'td-since', `desde ${sameDay ? '' : d.toLocaleDateString('es', { weekday: 'short' }) + ' '}${fmtHM(firstTs)}`));
      }
      box.append(head);
      let turns = 0; let tools = 0; let failed = 0; let work = 0;
      const per = [];
      for (const a of store.values()) {
        const w = a.stats.workMs + liveWorkMs(a);
        turns += a.stats.turns; tools += a.stats.tools; failed += a.stats.failed; work += w;
        if (w > 0) per.push({ a, w });
      }
      if (!turns && !tools && !work) {
        box.append(el('p', 'td-none', 'Aún no hay nada. Los totales aparecen cuando los agentes trabajan.'));
        return box;
      }
      const metrics = el('div', 'td-metrics');
      const m = (value, label, bad) => {
        const n = el('div', 'td-m');
        if (bad) n.dataset.level = 'bad';
        n.append(el('b', '', value), el('span', '', label));
        return n;
      };
      metrics.append(
        m(String(turns), plural(turns, 'turno', 'turnos')),
        m(work ? fmtElapsed(work) : '0s', 'trabajando'),
        m(String(tools), plural(tools, 'herramienta', 'herramientas')),
        m(String(failed), tools ? `${plural(failed, 'fallida', 'fallidas')} · ${Math.round((failed / tools) * 100)}%` : plural(failed, 'fallida', 'fallidas'), failed > 0),
      );
      box.append(metrics);
      if (per.length) {
        const total = per.reduce((s, p) => s + p.w, 0);
        const bar = el('div', 'td-split');
        const legend = el('div', 'td-legend');
        for (const p of per.sort((x, y) => y.w - x.w)) {
          const seg = el('i');
          seg.dataset.key = p.a.meta.id;
          seg.style.width = `${(p.w / total) * 100}%`;
          seg.style.setProperty('--hue', p.a.meta.hue);
          bar.append(seg);
          const lg = el('span', '', `${p.a.meta.label} ${fmtElapsed(p.w)}`);
          lg.dataset.key = p.a.meta.id;
          lg.style.setProperty('--hue', p.a.meta.hue);
          legend.append(lg);
        }
        box.append(bar, legend);
      }
      return box;
    }

    // ---- Attention: what needs a look ----
    function attentionItems() {
      const now = Date.now();
      const out = [];
      for (const a of store.values()) {
        for (const it of a.feed) {
          if (it.type === 'tool' && it.status === 'error' && now - (it.end || it.ts) < 30 * 60000) {
            out.push({ kind: 'failed', rank: 1, a, id: it.id, ts: it.end || it.ts, label: `${toolLabel(it.tool)} ${it.detail || ''}`.trim(), sub: it.durationMs ? `falló tras ${fmtDur(it.durationMs)}` : 'falló' });
          } else if (it.type === 'error' && now - it.ts < 30 * 60000) {
            out.push({ kind: 'failed', rank: 1, a, id: it.id, ts: it.ts, label: 'Algo salió mal', sub: 'error' });
          }
        }
        for (const p of a.perms) {
          out.push({ kind: 'wait', rank: 0, a, id: p.id, ts: p.ts, since: p.ts, label: `${p.tool || ''} ${p.detail || ''}`.trim(), sub: 'esperándote' });
        }
        for (const l of agentNow(a).lines) {
          if (!l.cls && !l.sub && !/^subagente\b/.test(l.label) && now - l.since > 120000) {
            out.push({ kind: 'slow', rank: 2, a, id: null, ts: l.since, since: l.since, label: l.label, sub: 'sigue en curso' });
          }
        }
      }
      out.sort((x, y) => x.rank - y.rank || y.ts - x.ts);
      return out.slice(0, 8);
    }

    function attentionNode() {
      const items = attentionItems();
      const box = el('div', 'att');
      const h = el('h2', '', 'Atención');
      if (items.length) h.append(el('span', 'att-badge', String(items.length)));
      box.append(h);
      if (!items.length) {
        box.append(el('p', 'att-none', 'Todo en orden. Nada te necesita ahora.'));
        return box;
      }
      for (const it of items) {
        const row = el('button', 'att-row');
        row.type = 'button';
        row.dataset.kind = it.kind;
        if (it.id) row.dataset.jump = it.id;
        row.dataset.agent = it.a.meta.id;
        row.style.setProperty('--hue', it.a.meta.hue);
        const ic = el('i', 'att-ic', it.kind === 'failed' ? '✕' : it.kind === 'wait' ? '◆' : '◷');
        const main = el('span', 'att-main');
        main.append(el('b', 'att-ag', it.a.meta.label), document.createTextNode(it.label));
        main.title = it.label;
        const sub = el('span', 'att-sub');
        if (it.since) {
          const t = el('span', 'att-el', fmtElapsed(Date.now() - it.since));
          t.dataset.since = String(it.since);
          sub.append(document.createTextNode(`${it.sub} · `), t);
        } else {
          sub.textContent = `${it.sub} · ${fmtAgo(it.ts)}`;
        }
        row.append(ic, main, sub);
        box.append(row);
      }
      return box;
    }

    /** Scrolls to the chat that shows this item (unfolding its tools) and flashes it. */
    function jumpTo(itemId, agentId) {
      let gid = itemId ? itemGroup.get(itemId) : null;
      if (!gid && agentId) {
        const g = [...lastGroups].reverse().find((x) => x.a.meta.id === agentId);
        gid = g && g.id;
      }
      if (!gid) return;
      if (itemId) unfolded.add(gid);
      // open every card disclosure (earlier turns, sub-agent cards) that encloses the turn
      for (const [kind, key] of groupOpeners.get(gid) || []) {
        if (kind === 'h') openHistory.add(key); else childOpen.set(key, true);
      }
      draw();
      const node = scroller.querySelector(`[data-gid="${gid}"]`);
      if (!node) return;
      node.scrollIntoView({ block: 'center', behavior: 'smooth' });
      node.classList.add('flash');
      setTimeout(() => node.classList.remove('flash'), 1600);
    }

    function draw() {
      const stick = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 60;
      const keep = scroller.scrollTop;
      const nodes = [];
      const groups = buildGroups();
      lastGroups = groups;
      nodes.push(...renderTree(groups));
      if (dismissed.size || dismissedChildren.size) nodes.push(dismissedNote());
      if (!groups.length) nodes.push(el('p', 'tempty', 'Aún no hay nada. Inicia un agente y lo que haga aparecerá aquí.'));
      scroller.replaceChildren(...nodes);
      const visibleMessages = new Set(groups.flatMap(g => g.msgs.map(m => m.id)));
      for (const id of messageNodes.keys()) if (!visibleMessages.has(id)) messageNodes.delete(id);
      const retainedItems = new Set([...store.values()].flatMap(a => a.feed.map(it => it.id)));
      for (const id of seenMessages) if (!retainedItems.has(id)) seenMessages.delete(id);
      // Follow incoming feed content, never a metadata/usage redraw or completion ordering.
      const content = JSON.stringify([...store.values()].flatMap(a => a.feed.map(it => [it.id, it.rev])));
      scroller.scrollTop = terminalOrder === drawnTerminalOrder && content !== drawnContent && stick ? scroller.scrollHeight : keep;
      drawnTerminalOrder = terminalOrder;
      drawnContent = content;
      syncChildren(todayBox, [todayNode()]);
      drawRail();
      updateThreadEdges(); updateRailEdges();
    }

    const stateWord = (now) => now.state === 'waiting' ? 'te necesita'
      : now.state === 'active' ? 'trabajando'
        : now.state === 'idle' ? 'inactivo' : 'sin señal';

    function drawRail() {
      const rows = [el('h2', '', 'Agentes')];
      const rank = { waiting: 0, active: 1, idle: 2, none: 3 };
      const ordered = [...store.values()].sort((a, b) => rank[agentNow(a).state] - rank[agentNow(b).state]);
      const positions = new Map([...agentsBox.children].map(n => [n.dataset.key, n.getBoundingClientRect?.().top]));
      for (const a of ordered) {
        const now = agentNow(a);
        const r = el('div', 'ag ' + ({ active: 'on', waiting: 'wt', idle: 'rs', none: 'rs' })[now.state]);
        r.style.setProperty('--hue', a.meta.hue);
        r.dataset.key = a.meta.id;
        r.title = `${a.meta.label} · ${phraseFor(now)}`;
        const first = now.lines[0];
        r.append(lamp(now.state, a.meta.hue), el('span', 'nm', a.meta.label));
        if (first) {
          const t = el('span', 'tm', fmtElapsed(Date.now() - first.since));
          t.dataset.since = String(first.since);
          r.append(t);
        }
        r.append(el('span', 'st', stateWord(now)));
        rows.push(r);
      }
      syncChildren(agentsBox, rows);
      if (!reducedMotion()) for (const row of agentsBox.children) {
        const before = positions.get(row.dataset.key);
        const delta = before == null ? 0 : before - row.getBoundingClientRect().top;
        if (delta) row.animate?.([{ transform: `translateY(${delta}px)` }, { transform: 'translateY(0)' }], { duration: 180, easing: 'ease-out' });
      }
      syncChildren(usageBox, [el('h2', '', 'Uso'), usageCards()]);
      syncChildren(attBox, [attentionNode()]);
    }

    return {
      mount(r) {
        root = el('div', 'thread');
        const main = el('div', 'tmain');
        scroller = el('div', 'tscroll');
        const rail = el('aside', 'rail');
        updateThreadEdges = scrollEdges(scroller);
        updateRailEdges = scrollEdges(rail);
        agentsBox = el('div', 'ag-list');
        usageBox = el('div', 'rail-usage');
        attBox = el('div', 'att-wrap');
        todayBox = el('div', 'rail-today');
        main.append(scroller);
        rail.append(agentsBox, usageBox, attBox, todayBox);
        root.append(main, rail);
        rail.addEventListener('pointerdown', (e) => {
          const b = e.target.closest('[data-jump], [data-agent]');
          if (b && b.classList.contains('att-row')) jumpTo(b.dataset.jump || null, b.dataset.agent);
        });
        // pointerdown, not click: a redraw between press and release must not swallow it
        scroller.addEventListener('pointerdown', (e) => {
          const p = e.target.closest('[data-pid]');
          if (p) {
            for (const ag of store.values()) {
              const it = ag.feed.find((i) => i.id === p.dataset.pid);
              if (it) { it.open = !it.open; draw(); break; }
            }
            return;
          }
          const b = e.target.closest('[data-fold]');
          if (!b) return;
          const id = b.dataset.fold;
          if (unfolded.has(id)) unfolded.delete(id); else unfolded.add(id);
          draw();
        });
        r.replaceChildren(root);
        draw();
        scroller.scrollTop = scroller.scrollHeight;
      },
      update: () => draw(),
      tick() {
        const now = Date.now();
        for (const n of root.querySelectorAll('[data-since]')) n.textContent = fmtElapsed(now - Number(n.dataset.since));
        for (const g of lastGroups) {
          const status = childNodes.get(g.sk)?.querySelector('.thread-child-status');
          if (!status || !g.session) continue;
          const state = effectiveState(g.session);
          status.textContent = stateWord({ state });
          status.dataset.state = state;
          if (status.parentNode) status.parentNode.dataset.state = state;
        }
        for (const ref of cardHeads) syncCardHead(ref); // quiet expiry: working -> idle in place
        syncChildren(todayBox, [todayNode()]); // working time keeps counting
        tickN += 1;
        if (tickN % 2 === 0) drawRail(); // state expiry and reset countdowns stay current
        updateThreadEdges(); updateRailEdges();
      },
    };
  })();

  // ===== view: compact (the floating glass panel lives in its own window) =========
  const compact = (() => ({
    mount(r) {
      const p = el('p', 'col-empty', 'El panel flotante está abierto. Usa «Abrir vista completa» en él para volver.');
      p.style.margin = '60px 24px';
      r.replaceChildren(p);
    },
    update() {},
    tick() {},
  }))();

  // ===== glass: floating always-on-top panel (runs inside the "glass" window) =====
  const glass = (() => {
    let box; let pinned = false; let hover = false; let leaveTimer = 0; let toast = null; let toastTimer = 0;
    let lastHeight = 0; const prev = new Map();
    const SHORT = { claude: 'Claude', codex: 'Codex', opencode: 'OpenCode', agy: 'Antigravity' };

    function focusAgent() {
      const list = [...store.values()].map((a) => ({ a, now: agentNow(a) }));
      return list.find((x) => x.now.state === 'waiting')
        || list.filter((x) => x.now.state === 'active').sort((x, y) => y.now.latest.ts - x.now.latest.ts)[0]
        || null;
    }

    function pillNode() {
      const pill = el('div', 'g-pill');
      const dots = el('div', 'g-dots');
      for (const a of store.values()) dots.append(lamp(agentNow(a).state, a.meta.hue));
      const f = focusAgent();
      const tx = el('div', 'g-tx');
      let since = null;
      if (f) {
        const first = f.now.lines[0];
        const what = f.now.state === 'waiting' ? 'te necesita' : (first ? first.label.replace(/^pensando.*/, 'pensando') : 'trabajando');
        tx.append(el('b', '', SHORT[f.a.meta.id]), document.createTextNode(' ' + what));
        since = first ? first.since : null;
      } else {
        tx.append(el('span', 'dim', 'Todo tranquilo'));
      }
      const tm = el('div', 'g-tm', since ? fmtElapsed(Date.now() - since) : '');
      if (since) tm.dataset.since = String(since);
      pill.append(dots, tx, tm);
      for (const n of pill.querySelectorAll('*')) n.setAttribute('data-tauri-drag-region', '');
      pill.setAttribute('data-tauri-drag-region', '');
      pill.dataset.toggle = '1';
      return pill;
    }

    function panelNode() {
      const panel = el('div', 'g-panel');
      for (const a of store.values()) {
        const now = agentNow(a);
        const first = now.lines[0];
        const r = el('div', 'g-row ' + ({ active: 'on', waiting: 'wt', idle: 'rs', none: 'rs' })[now.state]);
        r.style.setProperty('--hue', a.meta.hue);
        const sub = now.state === 'waiting' && first ? first.label.replace('esperándote: ', 'Te necesita · ') : phraseFor(now);
        const tm = el('span', 't', first ? fmtElapsed(Date.now() - first.since) : '');
        if (first) tm.dataset.since = String(first.since);
        r.append(lamp(now.state, a.meta.hue), el('span', 'n', a.meta.label), tm, el('span', 's', sub));
        panel.append(r);
      }
      const foot = el('div', 'g-foot');
      const open = el('button', 'g-link', 'Abrir vista completa');
      open.type = 'button';
      open.dataset.open = '1';
      foot.append(el('span', '', 'Siempre visible'), open);
      panel.append(foot);
      return panel;
    }

    function noteWaiting() {
      for (const a of store.values()) {
        const now = agentNow(a);
        if (now.state === 'waiting' && prev.get(a.meta.id) !== 'waiting') {
          const first = now.lines[0];
          toast = { title: `${SHORT[a.meta.id]} te necesita`, body: first ? first.label.replace('esperándote: ', '') : '' };
          clearTimeout(toastTimer);
          toastTimer = setTimeout(() => { toast = null; draw(); }, 9000);
        }
        prev.set(a.meta.id, now.state);
      }
    }

    function draw() {
      noteWaiting();
      const expanded = pinned || hover;
      const nodes = [pillNode()];
      if (expanded) nodes.push(panelNode());
      else if (toast) {
        const t = el('div', 'g-toast');
        const ic = el('div', 'ic', '◆');
        const txt = el('div');
        txt.append(el('b', '', toast.title), el('span', '', toast.body));
        t.append(ic, txt);
        nodes.push(t);
      }
      box.replaceChildren(...nodes);
      fit();
    }

    function fit() {
      const h = Math.ceil(box.getBoundingClientRect().height) + 24; // room for the shadow
      if (h !== lastHeight) {
        lastHeight = h;
        window.__TAURI__?.core.invoke('fit_glass', { height: h }).catch(() => {});
      }
    }

    return {
      mount(r) {
        r.classList.add('g-root');
        box = el('div', 'g-box');
        r.replaceChildren(box);
        r.addEventListener('pointerenter', () => { hover = true; clearTimeout(leaveTimer); draw(); });
        r.addEventListener('pointerleave', () => { leaveTimer = setTimeout(() => { hover = false; draw(); }, 450); });
        r.addEventListener('pointerdown', (e) => {
          if (e.target.closest('[data-open]')) { window.__TAURI__?.core.invoke('set_compact', { on: false }); return; }
          if (e.target.closest('[data-toggle]')) { pinned = !pinned; draw(); }
        });
        draw();
      },
      // Remember who is already waiting so opening the panel does not announce old news.
      prime() { for (const a of store.values()) prev.set(a.meta.id, agentNow(a).state); },
      update: () => draw(),
      tick() {
        const now = Date.now();
        for (const n of box.querySelectorAll('[data-since]')) n.textContent = fmtElapsed(now - Number(n.dataset.since));
      },
    };
  })();

  // ===== shell: views, theme, wiring =============================================
  const views = { thread, columns, compact };
  const FULL_VIEWS = ['thread', 'columns'];
  let current = null;
  let lastFull = localStorage.getItem('view');
  if (!FULL_VIEWS.includes(lastFull)) lastFull = 'thread';
  const tauri = window.__TAURI__;
  const isGlass = location.hash === '#glass'
    || window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label === 'glass';
  let frame = 0;

  function schedule() {
    if (frame) return;
    // A short timer instead of requestAnimationFrame: rAF is paused while the window is hidden or
    // minimised, which would leave a stale flag and block later redraws.
    frame = setTimeout(() => { frame = 0; (isGlass ? glass : views[current])?.update(); }, 40);
  }

  function positionViewSelector() {
    const segment = $('views');
    const selected = [...document.querySelectorAll('#views button')].find(b => b.dataset.view === current);
    if (!segment || !selected) return;
    segment.style.setProperty('--selection-x', `${selected.offsetLeft}px`);
    segment.style.setProperty('--selection-width', `${selected.offsetWidth}px`);
    segment.dataset.selected = 'true';
  }

  async function setView(name) {
    if (!views[name]) return;
    if (name === 'compact') {
      // The glass panel is a separate native window; without the desktop app there is nothing to open.
      if (!tauri) return;
      try { await tauri.core.invoke('set_compact', { on: true }); } catch (e) { console.error(e); return; }
    }
    current = name;
    if (name !== 'compact') { lastFull = name; localStorage.setItem('view', name); }
    document.body.dataset.view = name;
    for (const b of document.querySelectorAll('#views button')) b.setAttribute('aria-pressed', String(b.dataset.view === name));
    positionViewSelector();
    views[name].mount($('view'));
  }

  let themeTimer;
  function setTheme(t, animate = false) {
    if (animate) {
      clearTimeout(themeTimer);
      document.documentElement.classList.add('theme-transition');
      themeTimer = setTimeout(() => document.documentElement.classList.remove('theme-transition'), 200);
    }
    document.documentElement.dataset.theme = t;
    localStorage.setItem('theme', t);
    $('theme').textContent = t === 'dark' ? 'Claro' : 'Oscuro';
    terms.retheme();
  }

  // ===== Sonidos: soft chimes synthesized with WebAudio (no files, nothing to load) =====
  // Small rising/falling runs of soft triangle notes through a low-pass filter, very quiet and short, so they
  // inform without bothering. A live event is needed: the initial snapshot and replays are always silent.
  //   done      two notes up   (a top-level turn finished)
  //   attention four notes up  (an agent stopped and needs you: permission or a decision)
  //   reminder  two notes      (softer repeat while it still waits for you, about every 90 s)
  //   fail      two notes down (an error)
  const chime = (() => {
    const MIN_GAP_MS = 1500;
    // [frequency Hz, start s, duration s]
    const SOUNDS = {
      done: { gain: 0.05, notes: [[659.25, 0, 0.16], [987.77, 0.12, 0.28]] }, // E5 B5
      attention: { gain: 0.09, notes: [[783.99, 0, 0.14], [987.77, 0.11, 0.14], [1174.66, 0.22, 0.14], [1567.98, 0.36, 0.55]] }, // G5 B5 D6 G6
      reminder: { gain: 0.05, notes: [[783.99, 0, 0.14], [1174.66, 0.12, 0.32]] },
      fail: { gain: 0.05, notes: [[440, 0, 0.2], [329.63, 0.15, 0.34]] }, // A4 E4
    };
    let on = true;
    try { on = localStorage.getItem('sound') !== 'off'; } catch (e) { /* storage unavailable: stay on */ }
    let ctx = null;
    const last = {};

    function audio() {
      if (ctx) return ctx;
      const AC = typeof AudioContext !== 'undefined' ? AudioContext : null;
      if (!AC) return null;
      try { ctx = new AC(); } catch (e) { ctx = null; }
      return ctx;
    }
    function play(kind) {
      if (!on || !SOUNDS[kind]) return;
      const now = Date.now();
      if (kind in last && now - last[kind] < MIN_GAP_MS) return;
      const c = audio();
      if (!c) return;
      try {
        if (c.state === 'suspended') c.resume();
        const { gain, notes } = SOUNDS[kind];
        const filter = c.createBiquadFilter();
        filter.type = 'lowpass';
        filter.frequency.value = 2600;
        filter.connect(c.destination);
        const t0 = c.currentTime + 0.02;
        for (const [freq, at, dur] of notes) {
          const osc = c.createOscillator();
          const amp = c.createGain();
          osc.type = 'triangle';
          osc.frequency.setValueAtTime(freq, t0 + at);
          amp.gain.setValueAtTime(0.0001, t0 + at);
          amp.gain.linearRampToValueAtTime(gain, t0 + at + 0.012);
          amp.gain.exponentialRampToValueAtTime(0.0001, t0 + at + dur);
          osc.connect(amp);
          amp.connect(filter);
          osc.start(t0 + at);
          osc.stop(t0 + at + dur + 0.05);
        }
        last[kind] = now;
      } catch (e) { /* audio is a nicety: never break the app over it */ }
    }
    /** Browsers only allow sound after a gesture: the first click or key press wakes the context. */
    function unlock() {
      const c = audio();
      if (c && c.state === 'suspended') c.resume();
    }
    return {
      play,
      unlock,
      enabled: () => on,
      toggle() {
        on = !on;
        try { localStorage.setItem('sound', on ? 'on' : 'off'); } catch (e) { /* storage unavailable */ }
        return on;
      },
    };
  })();

  /** Live events only. Attention beats everything: it also sounds while the view is paused. */
  let attentionAt = 0; // when the last "needs you" sound played; 0 when nothing waits
  function notifyLive(ev, pausedNow) {
    if (!ev || isBackfill(ev)) return; // replayed history is never news
    const ts = typeof ev.ts === 'number' ? (ev.ts < 1e11 ? ev.ts * 1000 : ev.ts) : Date.now();
    if (Date.now() - ts > 60000) return; // minutes old: a replay, not news
    if (ev.kind === 'permission.request') { chime.play('attention'); attentionAt = Date.now(); return; }
    if (pausedNow || ev.actor || ev.actorId || ev.parentSessionId) return; // sub-agents and paused views stay quiet
    if (ev.kind === 'turn.end') chime.play('done');
    else if (ev.kind === 'error') chime.play('fail');
  }
  const pendingAsks = () => [...store.values()].reduce((n, a) => n + a.perms.filter((p) => !p.resolved).length, 0);
  /** The window title counts what waits for you; a softer reminder repeats while it still does. */
  function syncAttention() {
    const n = pendingAsks();
    const title = n > 0 ? `(${n}) Te necesita · Agent Radar` : 'Agent Radar';
    if (document.title !== title) document.title = title;
    if (n === 0) { attentionAt = 0; return; }
    if (attentionAt && Date.now() - attentionAt >= 90000) { chime.play('reminder'); attentionAt = Date.now(); }
  }

  function ingestLive(ev) {
    const previous = store.get(ev.agent)?.sessions.get(skey(ev));
    const activity = ['prompt', 'message', 'tool.start', 'subagent.start', 'permission.request', 'model.call'].includes(ev.kind);
    if (activity && !isBackfill(ev) && (!previous || ev.ts >= previous.ts)) {
      if (dismissedChildren.delete(childKey(ev.agent, ev.source || '', skey(ev)))) saveDismissedChildren();
    }
    ingest(ev);
  }
  function onLive(ev) {
    if (paused) { notifyLive(ev, true); buffered.push(ev); return; }
    ingestLive(ev);
    notifyLive(ev, false);
    syncAttention();
    schedule();
  }

  function resetAll() {
    for (const a of store.values()) {
      a.sessions.clear(); a.total = 0; a.feed = []; a.open.clear(); a.perms = []; a.stats = newStats(); a.replay = null;
    }
    seen.clear(); buffered = []; firstTs = null; usageHist.clear();
    bfOpen.clear(); bfTurn.clear(); sessionHistory.reset();
    views[current]?.mount($('view'));
  }

  async function initGlass() {
    document.body.dataset.view = 'glass';
    glass.mount($('view'));
    if (!tauri) return;
    await tauri.event.listen('agent-event', (e) => { ingest(e.payload); notifyLive(e.payload, false); syncAttention(); schedule(); });
    for (const ev of await tauri.core.invoke('get_recent')) ingest(ev);
    glass.prime();
    glass.update();
    setInterval(() => glass.tick(), 1000);
    setInterval(syncAttention, 5000);
    document.addEventListener('pointerdown', chime.unlock, { once: true });
    document.addEventListener('keydown', chime.unlock, { once: true });
  }

  // ===== Assistant: on-demand project summaries through AGY ==========================
  // Everything the model returns is untrusted: it is only ever inserted with textContent (el()).
  const assistant = (() => {
    const ERROR_TEXT = {
      busy: 'Ya hay otra solicitud del asistente en curso.',
      cancelled: 'Cancelado.',
      timeout: 'El proveedor tardó demasiado y se detuvo.',
      consent: 'No se permitió compartir para esta solicitud.',
      unsupported: 'El asistente no está disponible en esta instalación.',
      no_context: 'No hay contexto que compartir para esta selección.',
      invalid_response: 'La respuesta del proveedor no era válida y se descartó.',
      tool_use: 'El proveedor intentó usar herramientas, así que se rechazó su respuesta.',
      provider: 'El proveedor devolvió un error.',
      oversize: 'El contexto o la respuesta era demasiado grande.',
      stale: 'El contexto cambió después de la vista previa. Vuelve a previsualizarlo.',
    };
    const PROVIDER_NAME = { agy: 'Antigravity (AGY)', opencode: 'OpenCode (respaldo)' };
    const s = {
      open: false, built: false, token: 0, projReq: 0, docsReq: 0,
      projects: [], project: '', docs: [], docsNote: '', picked: new Set(),
      busy: null, // null | 'preview' | 'ask'
      state: 'idle', error: null, preview: null, answer: null, stale: false,
      card: null, // the session card questions are bound to (C3 "Ask"), or null for project mode
    };
    // Predefined questions for a card: [label, kind, question text, only for sub-agents]
    const PRESETS = [
      ['Contexto general', 'summary'],
      ['¿Qué está haciendo ahora?', 'activity'],
      ['¿Qué hace este subagente?', 'question', '¿Qué hace este subagente, qué se le pidió y qué informó?', true],
      ['¿Qué decisiones tomó y por qué?', 'question', '¿Qué decisiones tomó y por qué?'],
      ['¿Va bien? ¿Hay riesgos?', 'question', '¿Va bien? ¿Hay riesgos?'],
      ['¿Qué archivos cambió?', 'question', '¿Qué archivos cambió?'],
    ];
    const u = {}; // built nodes, by name
    const call = (name, args) => tauri.core.invoke(name, args);
    const stamp = (ts) => {
      if (typeof ts !== 'number' || !isFinite(ts)) return 'desconocido';
      const d = new Date(ts < 1e11 ? ts * 1000 : ts);
      return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
    };
    const arr = (v) => (Array.isArray(v) ? v : []);
    const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));

    // The selection a response must still match to be applied: project, documents and options.
    const selection = () => JSON.stringify([s.card ? s.card.key : s.project, [...s.picked].sort(), u.desc.value, !!u.text.checked, !!u.share.checked, wantsTerminal()]);
    // The terminal tail is offered only in card mode, for a session Radar hosts.
    const wantsTerminal = () => !!s.card && !!u.term && !u.termWrap.hidden && !!u.term.checked;
    const buildReq = (kind, preset) => {
      const req = s.card ? {
        project: '', docs: [], description: u.desc.value.trim(), includeText: !!u.text.checked, share: !!u.share.checked, kind,
      } : {
        project: s.project, docs: s.docs.filter(d => s.picked.has(d.name)).map(d => d.name),
        description: u.desc.value.trim(), includeText: !!u.text.checked, share: !!u.share.checked, kind,
      };
      if (kind === 'question') req.question = (preset || u.question.value).trim();
      if (s.card) {
        req.session = s.card.sessionId;
        if (s.card.actorId) req.actorId = String(s.card.actorId).replace(/^agent-/, '');
        if (wantsTerminal()) req.includeTerminal = true;
      }
      if (!u.fallback.hidden && u.fallback.checked) req.allowFallback = true;
      return req;
    };
    const canRun = () => (s.card ? !!s.card.sessionId : !!s.project) && !!u.share.checked && !s.busy;

    function field(label, control) {
      const wrap = el('label', 'as-field');
      wrap.append(el('span', 'as-lbl', label), control);
      return wrap;
    }
    function check(cls, label, hint) {
      const box = el('input', cls); box.type = 'checkbox'; box.checked = false;
      const wrap = el('label', 'as-opt');
      const span = el('span', '', label);
      wrap.append(box, span);
      if (hint) wrap.append(el('small', 'as-hint', hint));
      return { box, wrap, span };
    }
    function btn(cls, label) {
      const b = el('button', `btn ${cls}`, label); b.type = 'button'; b.disabled = true;
      return b;
    }

    function build() {
      const root = $('assistant-pop');
      u.project = el('select', 'as-project'); u.project.addEventListener('change', onProject);
      u.refresh = btn('as-refresh', 'Actualizar'); u.refresh.disabled = false; u.refresh.addEventListener('click', () => loadProjects());
      const projRow = el('div', 'as-row'); projRow.append(u.project, u.refresh);
      u.docs = el('div', 'as-docs');
      u.desc = el('textarea', 'as-desc'); u.desc.rows = 2; u.desc.placeholder = 'Descripción breve del proyecto (opcional)';
      u.desc.addEventListener('input', () => changed());
      const excerpts = check('as-text', 'Incluir extractos breves (mensajes, comandos, nombres de archivo)');
      excerpts.box.addEventListener('change', () => changed());
      u.text = excerpts.box;
      const termTail = check('as-term', 'Incluir las últimas líneas de su terminal', 'Hasta 200 líneas de la terminal alojada por Radar, como texto plano.');
      termTail.box.addEventListener('change', () => changed());
      termTail.wrap.hidden = true;
      u.term = termTail.box; u.termWrap = termTail.wrap;
      const consent = check('as-share', 'Permitir compartir este contexto con Antigravity (AGY)', 'Independiente de la captura de texto local en este equipo.');
      consent.box.addEventListener('change', () => changed());
      consent.wrap.classList.add('as-consent');
      u.share = consent.box;
      const fallback = check('as-fallback', 'Permitir el respaldo de OpenCode si AGY no puede responder', 'Desactivado por defecto. Solo se usa en esta solicitud, y la respuesta indica cuándo se usó.');
      fallback.wrap.hidden = true; fallback.box.hidden = true;
      u.fallback = fallback.box; u.fallbackWrap = fallback.wrap; u.fallbackLabel = fallback.span;
      u.previewBtn = btn('as-btn-preview', 'Vista previa del contexto compartido');
      u.summary = btn('as-btn-summary', 'Resumir proyecto');
      u.activity = btn('as-btn-activity', '¿Qué está pasando?');
      u.previewBtn.addEventListener('click', () => runPreview());
      u.summary.addEventListener('click', () => run('summary'));
      u.activity.addEventListener('click', () => run('activity'));
      const actions = el('div', 'as-row'); actions.append(u.previewBtn, u.summary, u.activity);
      u.card = el('div', 'as-card'); u.card.hidden = true;
      u.cardText = el('span', 'as-card-text');
      u.back = btn('as-back', 'Volver a proyectos'); u.back.disabled = false; u.back.addEventListener('click', () => leaveCard());
      u.card.append(u.cardText, u.back);
      u.presets = el('div', 'as-row as-presets'); u.presets.hidden = true;
      u.projWrap = el('div', 'as-project-wrap');
      u.question = el('input', 'as-question'); u.question.type = 'text'; u.question.placeholder = 'Haz una pregunta sobre este proyecto';
      u.question.addEventListener('input', () => render());
      u.ask = btn('as-btn-ask', 'Preguntar'); u.ask.addEventListener('click', () => run('question'));
      u.cancel = btn('as-btn-cancel', 'Cancelar'); u.cancel.addEventListener('click', onCancel);
      const askRow = el('div', 'as-row'); askRow.append(u.question, u.ask, u.cancel);
      u.status = el('div', 'as-status'); u.status.setAttribute('aria-live', 'polite');
      u.previewMeta = el('div', 'as-preview-meta');
      u.previewText = el('pre', 'as-preview'); u.previewText.setAttribute('aria-label', 'Contexto compartido con el proveedor');
      u.answer = el('div', 'as-answer-wrap');
      const close = el('button', 'btn as-close', 'Cerrar'); close.type = 'button'; close.addEventListener('click', () => setOpen(false));
      const head = el('div', 'as-head'); head.append(el('h2', '', 'Asistente'), close);
      u.avail = el('p', 'as-avail');
      root.replaceChildren(
        head,
        el('p', 'as-note', 'Envía a AGY solo el contexto mostrado en la vista previa. Se ejecuta sin herramientas. Limitado al proyecto que elijas.'),
        u.avail,
        u.card, u.projWrap,
        field('Descripción', u.desc), excerpts.wrap, u.termWrap, consent.wrap, u.fallbackWrap, actions, u.presets, askRow,
        u.status, u.previewMeta, u.previewText, u.answer,
      );
      u.projWrap.append(field('Proyecto', projRow), el('div', 'as-lbl', 'Documentos (no se comparte ninguno si no lo marcas)'), u.docs);
      s.built = true;
    }

    // ---- card mode (C3 "Ask") -------------------------------------------------------
    function renderCardMode() {
      const c = s.card;
      u.card.hidden = !c; u.projWrap.hidden = !!c; u.presets.hidden = !c;
      u.summary.hidden = !!c; u.activity.hidden = !!c;
      u.question.placeholder = c ? 'Haz una pregunta sobre esta sesión' : 'Haz una pregunta sobre este proyecto';
      syncTermOption();
      if (!c) { u.presets.replaceChildren(); return; }
      const where = c.project ? baseName(c.project) || c.project : 'proyecto desconocido';
      const who = c.isSub ? ('subagente ' + (c.actor && c.actor !== 'subagent' ? c.actor : '')).trim() : 'sesión';
      u.cardText.textContent = c.agent + ' · ' + where + ' · ' + who + ' …' + String(c.sessionId || '').slice(-8);
      u.presets.replaceChildren(...PRESETS.filter(p => !p[3] || c.isSub).map(([label, kind, question]) => {
        const b = btn('as-preset', label);
        b.addEventListener('click', () => run(kind, question));
        return b;
      }));
    }
    /** Shows the terminal-tail option only while the card's session is hosted; hiding it unticks it. */
    function syncTermOption() {
      const hosted = !!s.card && !!terms.hostedFor(s.card.sessionId);
      if (u.termWrap.hidden === !hosted) return false;
      u.termWrap.hidden = !hosted;
      const was = u.term.checked;
      if (!hosted) u.term.checked = false;
      return was && !hosted;
    }
    function enterCard(card) {
      s.card = card;
      u.term.checked = false; // never carried over from another card
      u.text.checked = true; // a session is understood through its prompts and replies; consent still gates sending
      invalidate(); renderCardMode(); render();
    }
    function leaveCard() {
      s.card = null;
      invalidate(); renderCardMode(); render();
    }

    // ---- rendering ------------------------------------------------------------------
    function renderProjects() {
      const names = s.projects.map(p => baseName(p.project) || p.project);
      const opts = [Object.assign(el('option', '', s.projects.length ? 'Elige un proyecto…' : 'Aún no hay proyectos con actividad'), { value: '' })];
      s.projects.forEach((p, i) => {
        const label = names.indexOf(names[i]) !== names.lastIndexOf(names[i]) ? p.project : names[i];
        const o = el('option', '', `${label} · ${p.events} eventos`);
        o.value = p.project; o.setAttribute('title', p.project);
        opts.push(o);
      });
      u.project.replaceChildren(...opts);
      u.project.value = s.project;
    }
    function renderDocs() {
      if (!s.project) { u.docs.replaceChildren(); return; }
      if (s.docsNote) { u.docs.replaceChildren(el('small', 'as-hint', s.docsNote)); return; }
      if (!s.docs.length) { u.docs.replaceChildren(el('small', 'as-hint', 'No se encontraron documentos conocidos del proyecto.')); return; }
      u.docs.replaceChildren(...s.docs.map(d => {
        const box = el('input', 'as-doc'); box.type = 'checkbox'; box.checked = s.picked.has(d.name); box.dataset.name = d.name;
        box.addEventListener('change', () => { box.checked ? s.picked.add(d.name) : s.picked.delete(d.name); changed(); });
        const row = el('label', 'as-opt'); row.append(box, el('span', '', `${d.name} (${d.bytes} B)`));
        return row;
      }));
    }
    function renderPreview() {
      const p = s.preview;
      u.previewText.textContent = p ? p.text : '';
      const bits = p ? [`${p.eventCount} eventos`, `${p.bytes} bytes`, `contexto ${stamp(p.contextTs)}`] : [];
      if (p && p.truncated) bits.push('recortado para caber en el límite');
      u.previewMeta.textContent = p ? `Compartido con el proveedor: ${bits.join(' · ')}` : '';
    }
    function isStale() {
      return !!s.answer && (s.stale || (!!s.preview && s.answer.contextHash !== s.preview.contextHash));
    }
    function chips(refs, labels) {
      const row = el('span', 'as-refs');
      for (const r of arr(refs)) {
        const known = typeof r === 'string' && labels.has(r);
        const c = el('span', known ? 'as-chip' : 'as-chip unknown', known ? labels.get(r) : 'referencia desconocida');
        c.setAttribute('title', str(r));
        row.append(c);
      }
      return row;
    }
    function group(cls, title, items, labels, note) {
      const g = el('section', `as-group ${cls}`);
      g.append(el('h3', '', title));
      if (note) g.append(el('p', 'as-hint', note));
      if (!items.length) g.append(el('p', 'as-none', 'Ninguno.'));
      const list = el('ul', 'as-list');
      for (const it of items) {
        const li = el('li', '', typeof it === 'string' ? it : str(it.text));
        if (typeof it !== 'string') li.append(chips(it.refs, labels));
        list.append(li);
      }
      if (items.length) g.append(list);
      return g;
    }
    function renderAnswer() {
      const a = s.answer;
      if (!a) { u.answer.replaceChildren(); return; }
      const stale = isStale();
      const wrap = el('div', stale ? 'as-answer stale' : 'as-answer');
      if (stale) wrap.append(el('div', 'as-stale-label', 'Desactualizado: el contexto cambió'));
      wrap.append(
        group('as-g-observed', 'Hechos observados', a.observed, a.labels),
        group('as-g-interpretation as-nonfact', 'Interpretación del modelo', a.interpretation, a.labels, 'No verificado: es la lectura que el modelo hace de los hechos anteriores.'),
        group('as-g-unavailable', 'No disponible', a.unavailable, a.labels),
      );
      if (a.droppedRefs > 0) wrap.append(el('p', 'as-hint', `${a.droppedRefs} ${a.droppedRefs === 1 ? 'referencia no verificable descartada' : 'referencias no verificables descartadas'}.`));
      u.answer.replaceChildren(wrap);
    }
    function renderStatus() {
      const row = el('div', 'as-state');
      const text = { idle: 'Inactivo', previewing: 'Generando la vista previa…', generating: 'Generando…', cancelled: 'Cancelado.' }[s.state];
      if (s.state === 'error') {
        row.append(el('b', '', ERROR_TEXT[s.error.code] || ERROR_TEXT.provider));
        if (s.error.message) row.append(el('span', 'as-err-msg', ` ${s.error.message}`));
        row.classList.add('error');
      } else row.append(el('span', '', text));
      const nodes = [row];
      const a = s.answer;
      if (a) {
        const meta = el('div', 'as-meta');
        const fallback = a.provider === 'opencode' || !!a.fallbackReason;
        const prov = el('span', fallback ? 'as-provider fallback' : 'as-provider', `Proveedor: ${PROVIDER_NAME[a.provider] || a.provider || 'desconocido'}`);
        meta.append(el('span', 'as-model', `Modelo: ${a.model || 'desconocido'}`), prov, el('span', 'as-ctx', `Contexto: ${stamp(a.contextTs)}`));
        if (a.cached) meta.append(el('span', 'as-cached', 'en caché'));
        nodes.push(meta);
        if (fallback) nodes.push(el('div', 'as-fallback-reason', `Se usó el respaldo de OpenCode${a.fallbackReason ? `: ${a.fallbackReason}` : '.'}`));
      }
      u.status.replaceChildren(...nodes);
    }
    function render() {
      if (!s.built) return;
      const ok = canRun();
      u.previewBtn.disabled = !ok;
      u.summary.disabled = !ok;
      u.activity.disabled = !ok;
      u.ask.disabled = !ok || !u.question.value.trim();
      u.cancel.disabled = s.busy !== 'ask';
      for (const b of u.presets.children) b.disabled = !ok;
      renderStatus(); renderPreview(); renderAnswer();
    }

    // ---- invalidation ---------------------------------------------------------------
    // Bumping the token makes any request still in flight a late response that is discarded silently.
    function invalidate({ keepPreview = false } = {}) {
      s.token++;
      if (s.busy === 'ask') call('assistant_cancel').catch(() => {});
      s.busy = null;
      if (s.state === 'previewing' || s.state === 'generating') s.state = 'idle';
      if (!keepPreview) s.preview = null;
      if (s.answer) s.stale = true;
    }
    function changed() { if (!s.built) return; invalidate(); render(); }

    // ---- data -----------------------------------------------------------------------
    async function loadProjects() {
      const my = ++s.projReq;
      let list;
      try { list = await call('assistant_projects'); } catch (e) { return; }
      if (my !== s.projReq) return;
      s.projects = arr(list).filter(p => p && typeof p.project === 'string');
      if (s.project && !s.projects.some(p => p.project === s.project)) { selectProject(''); invalidate(); }
      renderProjects(); render();
    }
    async function loadStatus() {
      try {
        const st = await call('assistant_status');
        const bits = [];
        if (st && st.available === false) bits.push(`AGY no está disponible${st.reason ? `: ${st.reason}` : '.'}`);
        else if (st && st.model) bits.push(`Modelo: ${st.model}`);
        const fb = !!(st && st.fallback && st.fallback.enabled);
        if (fb) bits.push(`El respaldo de OpenCode está activado${st.fallback.model ? ` (${st.fallback.model})` : ''}.`);
        u.fallbackWrap.hidden = !fb; u.fallback.hidden = !fb;
        if (!fb) u.fallback.checked = false;
        else u.fallbackLabel.textContent = `Permitir el respaldo de OpenCode si AGY no puede responder${st.fallback.model ? ` (${st.fallback.model})` : ''}`;
        u.avail.textContent = bits.join(' ');
      } catch (e) { u.avail.textContent = ''; }
    }
    async function loadDocs(project) {
      const my = ++s.docsReq;
      s.docs = []; s.docsNote = '';
      try {
        const list = await call('assistant_documents', { project });
        if (my !== s.docsReq) return;
        s.docs = arr(list).filter(d => d && typeof d.name === 'string');
      } catch (e) {
        if (my !== s.docsReq) return;
        s.docsNote = 'No se pudieron listar los documentos del proyecto.';
      }
      renderDocs(); render();
    }
    function selectProject(project) {
      s.project = project; s.picked.clear(); s.docsReq++;
      s.docs = []; s.docsNote = '';
      renderDocs();
    }
    function onProject() {
      selectProject(u.project.value || '');
      invalidate(); render();
      if (s.project) loadDocs(s.project);
    }

    // ---- running --------------------------------------------------------------------
    const current = (my, key) => my === s.token && key === selection();
    function failure(e) {
      const o = e && typeof e === 'object' ? e : { code: 'provider', message: str(e) };
      s.error = { code: str(o.code), message: str(o.message) };
      s.state = s.error.code === 'cancelled' ? 'cancelled' : 'error';
      if (s.error.code === 'stale') s.preview = null; // the next run previews the new context first
    }
    async function fetchPreview(req, my, key) {
      s.busy = 'preview'; s.state = 'previewing'; s.error = null; render();
      const p = await call('assistant_preview', { req });
      if (!current(my, key)) return null;
      s.preview = {
        contextHash: str(p.contextHash), contextTs: p.contextTs, bytes: p.bytes, text: str(p.text),
        eventCount: p.eventCount, truncated: !!p.truncated, refs: arr(p.refs), req: JSON.stringify(req),
      };
      return s.preview;
    }
    async function runPreview() {
      if (!canRun()) return;
      const my = ++s.token, key = selection();
      s.error = null;
      try {
        if (await fetchPreview(buildReq('summary'), my, key)) { s.busy = null; s.state = 'idle'; }
      } catch (e) { if (!current(my, key)) return; s.busy = null; failure(e); }
      if (current(my, key)) render();
    }
    async function run(kind, preset) {
      if (!canRun() || (kind === 'question' && !(preset || u.question.value).trim())) return;
      const req = buildReq(kind, preset), my = ++s.token, key = selection();
      s.answer = null; s.stale = false; s.error = null;
      try {
        let p = s.preview && s.preview.req === JSON.stringify(req) ? s.preview : null;
        if (!p) { p = await fetchPreview(req, my, key); if (!p) return; }
        s.busy = 'ask'; s.state = 'generating'; render();
        const r = await call('assistant_ask', { req: { ...req, expectedHash: p.contextHash } });
        if (!current(my, key)) return;
        const labels = new Map(p.refs.filter(x => x && typeof x.ref === 'string').map(x => [x.ref, str(x.label)]));
        s.answer = {
          contextHash: str(r.contextHash), contextTs: r.contextTs, model: str(r.model), provider: str(r.provider),
          fallbackReason: str(r.fallbackReason), cached: !!r.cached, droppedRefs: Number(r.droppedRefs) || 0, labels,
          observed: arr(r.observed).map(x => ({ text: str(x && x.text), refs: arr(x && x.refs) })),
          interpretation: arr(r.interpretation).map(x => ({ text: str(x && x.text), refs: arr(x && x.refs) })),
          unavailable: arr(r.unavailable).map(str),
        };
        s.busy = null; s.state = 'idle';
      } catch (e) {
        if (!current(my, key)) return;
        s.busy = null; failure(e);
      }
      render();
    }
    function onCancel() {
      if (s.busy !== 'ask') return;
      invalidate({ keepPreview: true });
      s.state = 'cancelled'; s.error = null;
      render();
    }

    function setOpen(on) {
      if (!$('assistant-pop')) return;
      s.open = on;
      if (on && !s.built) build();
      $('assistant-pop').hidden = !on;
      $('assistant').setAttribute('aria-expanded', String(on));
      if (on) { loadStatus(); loadProjects(); render(); }
    }
    return {
      toggle() { if (!$('assistant-pop') || !$('assistant')) return false; setOpen(!s.open); return s.open; },
      close() { if (s.open) setOpen(false); },
      // Clear wipes the events the context was built from: whatever is shown no longer matches them.
      beforeClear() { if (s.built) { invalidate(); render(); } },
      afterClear() { if (s.built) loadProjects(); },
      /** Opens the Assistant bound to one session card (C3 action "Ask"). */
      openForCard(card) {
        if (!$('assistant-pop') || !$('assistant') || !card || !card.sessionId) return;
        if (!s.open) setOpen(true);
        enterCard(card);
      },
      /** The hosted-terminal list changed: the terminal-tail option may appear or go away. */
      syncTerminal() { if (s.built && syncTermOption()) changed(); },
    };
  })();

  // ===== Preguntar / Hablar: an inline REPL panel inside the card (design/system.md "Asking Antigravity") =====
  // Two modes share one panel and one history:
  //   ?>  Preguntar: ask Antigravity ABOUT the session. A single consent box says exactly what is sent;
  //       nothing is previewed or sent until it is ticked.
  //   >_  Hablar: type into the card's OWN hosted terminal (term_write). Nothing leaves the machine.
  // Every question and every message is an entry of a per-card history kept in localStorage ("askHistory").
  // Consent, requests in flight and the hidden/shown state stay in memory. The panel node is kept across
  // redraws so typing survives. Everything untrusted (answers, questions, stored text) goes in with textContent.
  const cardAsk = (() => {
    const call = (name, args) => tauri.core.invoke(name, args);
    const arr = (v) => (Array.isArray(v) ? v : []);
    const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));
    const clip = (v, n) => str(v).slice(0, n);
    const ERRORS = {
      busy: 'Ya hay otra pregunta en curso.',
      cancelled: 'Cancelado.',
      timeout: 'El proveedor tardó demasiado y se detuvo.',
      consent: 'No se permitió compartir el contexto.',
      unsupported: 'El asistente no está disponible en esta instalación.',
      no_context: 'No hay contexto que compartir para esta sesión.',
      invalid_response: 'La respuesta del proveedor no era válida y se descartó.',
      tool_use: 'El proveedor intentó usar herramientas, así que se rechazó su respuesta.',
      provider: 'El proveedor devolvió un error.',
      oversize: 'El contexto o la respuesta era demasiado grande.',
      stale: 'El contexto cambió. Vuelve a preguntar.',
    };
    // [label, kind, question text, only for sub-agents]
    const PRESETS = [
      ['Contexto general', 'summary'],
      ['¿Qué está haciendo ahora?', 'activity'],
      ['¿Qué hace este subagente?', 'question', '¿Qué hace este subagente, qué se le pidió y qué informó?', true],
      ['¿Qué decisiones tomó y por qué?', 'question', '¿Qué decisiones tomó y por qué?'],
      ['¿Va bien? ¿Hay riesgos?', 'question', '¿Va bien? ¿Hay riesgos?'],
      ['¿Qué archivos cambió?', 'question', '¿Qué archivos cambió?'],
    ];

    // ---- the history: one localStorage key, newest last, bounded -------------------------------
    const HISTORY_KEY = 'askHistory';
    const MAX_ENTRIES = 30, MAX_CARDS = 60, MAX_CHARS = 1500000;
    let hist = null; // card key -> entries, least recently used card first
    let seq = 0;
    const newId = () => `${Date.now().toString(36)}-${(seq++).toString(36)}`;
    const items = (list) => arr(list).slice(0, 12).map((x) => ({
      text: clip(x && x.text, 1500),
      refs: arr(x && x.refs).filter((r) => typeof r === 'string').slice(0, 12).map((r) => clip(r, 40)),
    }));
    function cleanAnswer(a) {
      if (!a || typeof a !== 'object') return null;
      const labels = {};
      if (a.labels && typeof a.labels === 'object') {
        for (const [k, v] of Object.entries(a.labels).slice(0, 24)) labels[clip(k, 40)] = clip(v, 160);
      }
      const out = {
        observed: items(a.observed), interpretation: items(a.interpretation),
        unavailable: arr(a.unavailable).slice(0, 12).map((x) => clip(x, 1500)),
        model: clip(a.model, 80), provider: clip(a.provider, 80), droppedRefs: Number(a.droppedRefs) > 0 ? Math.floor(Number(a.droppedRefs)) : 0, labels,
      };
      const why = clip(a.fallbackReason, 200);
      if (why) out.fallbackReason = why;
      return out;
    }
    function cleanEntry(e) {
      if (!e || typeof e !== 'object' || (e.kind !== 'ask' && e.kind !== 'say') || typeof e.text !== 'string') return null;
      if (typeof e.time !== 'number' || !Number.isFinite(e.time)) return null;
      const out = { id: typeof e.id === 'string' && e.id ? clip(e.id, 40) : newId(), kind: e.kind, text: clip(e.text, 2000), time: e.time };
      if (e.kind === 'say') { out.status = 'sent'; return out; }
      if (e.answer) { const a = cleanAnswer(e.answer); if (!a) return null; out.answer = a; return out; }
      if (e.error && typeof e.error === 'object') { out.error = { code: clip(e.error.code, 40), message: clip(e.error.message, 300) }; return out; }
      return null;
    }
    function history() {
      if (hist) return hist;
      hist = new Map();
      try {
        const raw = localStorage.getItem(HISTORY_KEY);
        const o = raw ? JSON.parse(raw) : null;
        if (o && typeof o === 'object' && !Array.isArray(o)) {
          for (const [k, list] of Object.entries(o)) {
            const es = arr(list).map(cleanEntry).filter(Boolean).slice(-MAX_ENTRIES);
            if (es.length) hist.set(k, es);
          }
        }
      } catch (e) { /* unreadable storage or a broken value: start empty */ }
      while (hist.size > MAX_CARDS) hist.delete(hist.keys().next().value);
      return hist;
    }
    function saveHistory() {
      try {
        const h = history();
        const dump = () => { const o = {}; for (const [k, v] of h) o[k] = v; return JSON.stringify(o); };
        let s = dump();
        while (s.length > MAX_CHARS && h.size > 1) { h.delete(h.keys().next().value); s = dump(); }
        localStorage.setItem(HISTORY_KEY, s);
      } catch (e) { /* storage full or unavailable: the history lives on for this run only */ }
    }
    const entriesOf = (key) => history().get(key) || [];
    function addEntry(key, entry) {
      const h = history();
      const list = [...(h.get(key) || []), { id: newId(), time: Date.now(), ...entry }].slice(-MAX_ENTRIES);
      h.delete(key); h.set(key, list); // most recently used last
      while (h.size > MAX_CARDS) h.delete(h.keys().next().value);
      saveHistory();
    }
    function wipe(key) { history().delete(key); saveHistory(); }

    // ---- per-card state (memory only) -------------------------------------------------------
    /** Enter sends; Shift+Enter is a new line; Enter while an IME is composing text only confirms the composition. */
    const isSend = (e) => e.key === 'Enter' && !e.shiftKey && !e.isComposing;
    /** A textarea grows with its text up to a few lines. */
    const grow = (ta) => { ta.style.height = 'auto'; ta.style.height = `${Math.min(ta.scrollHeight || 0, 168)}px`; };
    const panels = new Map();
    const get = (key) => {
      let p = panels.get(key);
      if (!p) {
        p = { key, open: false, hidden: false, mode: 'ask', consent: false, term: false, token: 0, busy: false, status: '', pending: null,
          error: null, sayError: null, sayNote: '', sayBusy: false, confirmWipe: false, openMap: new Map(), logSig: null,
          info: null, preview: null, node: null, wantFocus: false, cNode: null, cu: null };
        panels.set(key, p);
      }
      return p;
    };
    const hosted = (p) => !!p.info && !!terms.hostedFor(p.info.sessionId);
    /** The one terminal Hablar may write to: this card's own live hosted session, never a sub-agent's parent. */
    const sayTarget = (p) => {
      if (!p.info || !p.info.sessionId || (p.info.isSub && p.info.actorId)) return null;
      const x = terms.hostedFor(p.info.sessionId);
      return x && x.alive ? x : null;
    };
    const buildReq = (p, kind, question) => {
      const req = { project: '', docs: [], description: '', includeText: true, share: true, kind };
      if (kind === 'question') req.question = str(question).trim();
      req.session = p.info.sessionId;
      if (p.info.actorId) req.actorId = String(p.info.actorId).replace(/^agent-/, '');
      if (p.term && hosted(p)) req.includeTerminal = true;
      return req;
    };
    const canSend = (p) => p.consent && !p.busy && !!p.info?.sessionId;
    const focusInput = (p) => setTimeout(() => { try { (p.mode === 'say' ? p.u.sayInput : p.u.input).focus(); } catch (e) { /* no focus in this environment */ } }, 0);

    /** Drops whatever is running or shown: a late response then finds a newer token and is ignored. */
    function reset(p) {
      p.token++;
      if (p.busy) {
        call('assistant_cancel').catch(() => {});
        if (p.pending != null) addEntry(p.key, { kind: 'ask', text: p.pending, error: { code: 'cancelled', message: '' } });
      }
      p.busy = false; p.status = ''; p.pending = null; p.error = null; p.preview = null;
    }
    function errorOf(e) {
      const o = e && typeof e === 'object' ? e : { code: 'provider', message: str(e) };
      const code = str(o.code);
      return { code, text: ERRORS[code] || ERRORS.provider, message: code === 'cancelled' ? '' : str(o.message) };
    }
    async function fetchPreview(p, req, my) {
      const r = await call('assistant_preview', { req });
      if (my !== p.token) return null;
      p.preview = { contextHash: str(r.contextHash), contextTs: r.contextTs, bytes: r.bytes, text: str(r.text), eventCount: r.eventCount, truncated: !!r.truncated, refs: arr(r.refs) };
      return p.preview;
    }
    /** The stored shape of an answer: plain strings, and only the labels of the references it cites. */
    function answerOf(r, pv) {
      const labels = {};
      const known = new Map(pv.refs.filter((x) => x && typeof x.ref === 'string').map((x) => [x.ref, str(x.label)]));
      const a = {
        observed: arr(r.observed), interpretation: arr(r.interpretation), unavailable: arr(r.unavailable).map(str),
        model: str(r.model), provider: str(r.provider), fallbackReason: str(r.fallbackReason), droppedRefs: r.droppedRefs, labels,
      };
      for (const it of [...a.observed, ...a.interpretation]) for (const ref of arr(it && it.refs)) if (known.has(ref)) labels[ref] = known.get(ref);
      return cleanAnswer(a);
    }
    async function run(p, kind, question, label) {
      if (!canSend(p) || (kind === 'question' && !str(question).trim())) return;
      const req = buildReq(p, kind, question), my = ++p.token;
      const text = clip(kind === 'question' ? str(question).trim() : label || 'Contexto general', 2000);
      p.error = null; p.busy = true; p.pending = text; p.status = 'Preparando el contexto…'; render(p);
      try {
        const pv = await fetchPreview(p, req, my);
        if (!pv) return;
        p.status = 'Preguntando a Antigravity…'; render(p);
        const r = await call('assistant_ask', { req: { ...req, expectedHash: pv.contextHash } });
        if (my !== p.token) return;
        addEntry(p.key, { kind: 'ask', text, answer: answerOf(r, pv) });
        p.busy = false; p.status = ''; p.pending = null;
      } catch (e) {
        if (my !== p.token) return;
        const err = errorOf(e);
        addEntry(p.key, { kind: 'ask', text, error: { code: clip(err.code, 40), message: clip(err.message, 300) } });
        p.busy = false; p.status = ''; p.pending = null;
        if (err.code === 'stale') p.preview = null;
      }
      render(p);
    }
    function cancel(p) {
      if (!p.busy) return;
      reset(p);
      render(p);
    }
    /** "Ver qué se envía": the exact context, fetched only while the consent box is ticked. */
    async function showPreview(p) {
      if (!p.consent || !p.info?.sessionId || p.preview) return render(p);
      const my = ++p.token;
      try { await fetchPreview(p, buildReq(p, 'summary'), my); } catch (e) { if (my === p.token) p.error = errorOf(e); }
      if (my === p.token) render(p);
    }
    // A TUI agent (Claude Code, Codex...) treats text that arrives together with its Enter as a paste, so the Enter
    // becomes a line break instead of a send. The Enter travels as its own write, once the terminal has taken the
    // text in and gone quiet (a long text keeps the agent busy for a while); if the host does not report that, a
    // fixed pause is used.
    const SUBMIT_DELAY_MS = 150;
    /** Hablar: write to the card's own live terminal. `data` is one write or a list of writes sent in order, each
     *  after the terminal has settled. `keep` is the message to log (none for lone keys). */
    async function say(p, data, keep, note) {
      const target = sayTarget(p); // looked up at send time: never a terminal chosen earlier
      if (!target || p.sayBusy || !data) return false;
      p.sayBusy = true; p.sayError = null; p.sayNote = ''; render(p);
      try {
        const writes = Array.isArray(data) ? data : [data];
        const startedAt = Date.now();
        for (let i = 0; i < writes.length; i++) {
          if (i) await terms.settle(target.id, startedAt, SUBMIT_DELAY_MS);
          await terms.write(target.id, writes[i]);
        }
      } catch (e) {
        const msg = e && typeof e === 'object' && e.message ? str(e.message) : str(e);
        p.sayBusy = false; p.sayError = { text: 'No se pudo escribir en la terminal.', message: clip(msg, 300) };
        render(p);
        return false;
      }
      p.sayBusy = false; p.sayNote = note || '';
      if (keep) addEntry(p.key, { kind: 'say', text: clip(keep, 2000), status: 'sent' });
      render(p);
      return true;
    }
    async function sendTyped(p) {
      const text = p.u.sayInput.value;
      if (!text.trim() || !sayTarget(p)) return;
      const sent = text.replace(/\r\n?/g, '\n'); // a line break inside the message is a new line for the agent, not a send
      if (await say(p, [sent, '\r'], sent.trim(), 'Enviado.') && p.u.sayInput.value === text) { p.u.sayInput.value = ''; grow(p.u.sayInput); render(p); }
    }
    function setMode(p, mode) {
      if (p.mode === mode) return;
      p.mode = mode; p.error = null; p.sayError = null; p.sayNote = '';
      render(p); focusInput(p);
    }

    // ---- drawing ---------------------------------------------------------------------------
    function tagged(kind, glyph, label, list, labels) {
      const out = [];
      for (const it of list) {
        const row = el('div', 'ask-ans');
        row.append(el('span', `ask-tag ${kind}`, `${glyph} ${label}`));
        const body = el('p', '', typeof it === 'string' ? it : it.text);
        if (typeof it !== 'string') for (const r of it.refs) {
          const known = typeof r === 'string' && Object.prototype.hasOwnProperty.call(labels, r);
          const chip = el('span', known ? 'as-chip' : 'as-chip unknown', known ? `[${r}]` : '[?]');
          chip.title = known ? labels[r] : 'referencia desconocida';
          if (known) chip.setAttribute('aria-label', `Referencia ${r}: ${labels[r]}`);
          body.append(' ', chip);
        }
        row.append(body);
        out.push(row);
      }
      return out;
    }
    function errorBlock(text, message) {
      const f = el('div', 'oops', text);
      if (message) f.append(el('span', 'ask-err-msg', ` ${message}`));
      return f;
    }
    function entryBody(e) {
      const body = el('div', 'ask-lines');
      if (e.kind === 'say') {
        body.append(el('div', 'ask-meta', `Escrito en la terminal de esta sesión · ${fmtTime(e.time)}`));
        return body;
      }
      if (e.error) {
        body.append(errorBlock(ERRORS[e.error.code] || ERRORS.provider, e.error.code === 'cancelled' ? '' : e.error.message));
        return body;
      }
      const a = e.answer;
      const rows = [...tagged('obs', '●', 'observado', a.observed, a.labels), ...tagged('int', '◐', 'interpretación', a.interpretation, a.labels),
        ...tagged('unk', '○', 'no se sabe', a.unavailable, a.labels)];
      body.append(...rows);
      const meta = [`Modelo: ${a.model || 'desconocido'}`, `Proveedor: ${a.provider || 'desconocido'}`];
      if (a.provider === 'opencode' || a.fallbackReason) meta.push(`Se usó OpenCode${a.fallbackReason ? `: ${a.fallbackReason}` : ''}`);
      if (a.droppedRefs > 0) meta.push(`${a.droppedRefs} ${a.droppedRefs === 1 ? 'referencia no verificable descartada' : 'referencias no verificables descartadas'}`);
      body.append(el('div', 'ask-meta', meta.join(' · ')));
      return body;
    }
    function entryNode(p, e, newest) {
      const d = el('details', 'ask-entry');
      d.dataset.kind = e.kind; d.dataset.id = e.id;
      d.open = p.openMap.has(e.id) ? p.openMap.get(e.id) : newest;
      const tail = e.kind === 'say' ? 'enviado' : e.error ? (e.error.code === 'cancelled' ? 'cancelado' : 'error') : (e.answer.model || 'respuesta');
      const sum = el('summary', 'ask-sum');
      sum.title = e.text;
      sum.append(el('b', 'ask-mark', e.kind === 'say' ? '>_' : '?>'), ' ', el('span', 'ask-q', e.text), ' ', el('span', 'ask-when', `${fmtHM(e.time)} · ${tail}`));
      d.append(sum, entryBody(e));
      // A user toggle is remembered; the toggle our own `open` assignment causes matches the wanted state and is ignored.
      d.addEventListener('toggle', () => {
        const last = entriesOf(p.key).slice(-1)[0];
        const want = p.openMap.has(e.id) ? p.openMap.get(e.id) : !!last && last.id === e.id;
        if (d.open !== want) p.openMap.set(e.id, d.open);
      });
      return d;
    }

    function build(p) {
      const node = el('div', 'sc-zone sc-ask');
      node.dataset.ask = p.key;
      const u = p.u = {};
      // header: the title with the count, who is addressed, hide/show and close
      u.title = el('b', 'ask-title', 'Preguntar');
      u.busyMark = el('span', 'ask-cursor', '▍'); u.busyMark.setAttribute('aria-hidden', 'true');
      u.chip = el('span', 'ask-chip');
      u.toggle = el('button', 'btn ask-toggle', 'Ocultar'); u.toggle.type = 'button';
      u.toggle.addEventListener('click', () => { p.hidden = !p.hidden; render(p); if (!p.hidden) focusInput(p); });
      u.close = el('button', 'btn ask-close', 'Cerrar'); u.close.type = 'button';
      u.close.addEventListener('click', () => { api.toggle(p.key); schedule(); });
      const head = el('div', 'ask-head');
      const tools = el('span', 'ask-tools'); tools.append(u.toggle, u.close);
      head.append(u.title, u.busyMark, u.chip, tools);
      // the log: entries, newest at the bottom; the working line and findings below it
      u.log = el('div', 'ask-log'); u.log.setAttribute('role', 'group'); u.log.setAttribute('aria-label', 'Historial de preguntas y mensajes');
      u.status = el('div', 'ask-status'); u.status.setAttribute('aria-live', 'polite');
      // mode switch
      const modes = el('div', 'ask-modes'); modes.setAttribute('role', 'group'); modes.setAttribute('aria-label', 'Modo');
      u.modeAsk = el('button', 'btn ask-mode', '?> Preguntar'); u.modeSay = el('button', 'btn ask-mode', '>_ Hablar');
      u.modeAsk.dataset.mode = 'ask'; u.modeSay.dataset.mode = 'say';
      for (const [b, m] of [[u.modeAsk, 'ask'], [u.modeSay, 'say']]) { b.type = 'button'; b.addEventListener('click', () => setMode(p, m)); }
      modes.append(u.modeAsk, u.modeSay);
      // Preguntar pane (to Antigravity)
      u.paneAsk = el('div', 'ask-pane ask-pane-ask');
      u.presets = el('div', 'ask-presets');
      u.input = el('textarea', 'ask-input'); u.input.rows = 1; u.input.placeholder = 'Pregunta sobre esta sesión';
      u.input.setAttribute('aria-label', 'Pregunta');
      u.send = el('button', 'btn ask-send', 'Enviar'); u.send.type = 'button';
      u.cancel = el('button', 'btn ask-cancel', 'Cancelar'); u.cancel.type = 'button'; u.cancel.hidden = true;
      const prompt = el('div', 'ask-prompt');
      prompt.append(el('b', 'ask-mark', '?>'), u.input, u.send, u.cancel);
      const send = () => run(p, 'question', u.input.value);
      u.send.addEventListener('click', send);
      u.input.addEventListener('keydown', (e) => {
        if (isSend(e)) { if (e.preventDefault) e.preventDefault(); send(); }
        else if (e.key === 'Escape') { api.toggle(p.key); schedule(); }
      });
      u.input.addEventListener('input', () => { grow(u.input); render(p); });
      u.cancel.addEventListener('click', () => cancel(p));
      u.consentBox = el('input', 'ask-consent-box'); u.consentBox.type = 'checkbox';
      u.consentBox.addEventListener('change', () => { reset(p); p.consent = !!u.consentBox.checked; if (!p.consent) p.term = false; render(p); });
      const consent = el('label', 'ask-consent');
      consent.append(u.consentBox, el('span', '', 'Compartir mensajes, comandos y nombres de archivo de esta sesión con Antigravity'));
      u.hint = el('small', 'ask-hint', 'Hasta que marques la casilla no se envía nada.');
      u.termBox = el('input', 'ask-term-box'); u.termBox.type = 'checkbox';
      u.termBox.addEventListener('change', () => { reset(p); p.term = !!u.termBox.checked; render(p); });
      u.termWrap = el('label', 'ask-consent');
      u.termWrap.append(u.termBox, el('span', '', 'Incluir las últimas líneas de su terminal (hasta 200, como texto plano)'));
      u.preview = el('details', 'ask-preview');
      u.preview.append(el('summary', '', 'Ver qué se envía'));
      u.previewMeta = el('div', 'ask-hint'); u.previewText = el('pre', 'ask-preview-text');
      u.previewText.setAttribute('aria-label', 'Contexto compartido con el proveedor');
      u.preview.append(u.previewMeta, u.previewText);
      u.preview.addEventListener('toggle', () => { if (u.preview.open) showPreview(p); });
      u.paneAsk.append(u.presets, prompt, consent, u.hint, u.termWrap, u.preview);
      // Hablar pane (to the card's own terminal)
      u.paneSay = el('div', 'ask-pane ask-pane-say');
      u.sayNoteText = el('small', 'say-note', 'Se escribe en la terminal de esta sesión: nada se envía a Antigravity ni a otro lugar.');
      u.sayTarget = el('small', 'say-target');
      u.sayInput = el('textarea', 'say-input'); u.sayInput.rows = 1; u.sayInput.setAttribute('aria-label', 'Mensaje para el agente');
      u.saySend = el('button', 'btn say-send', 'Enviar'); u.saySend.type = 'button';
      const sayPrompt = el('div', 'ask-prompt say-prompt');
      sayPrompt.append(el('b', 'ask-mark', '>_'), u.sayInput, u.saySend);
      u.saySend.addEventListener('click', () => sendTyped(p));
      u.sayInput.addEventListener('keydown', (e) => {
        if (isSend(e)) { if (e.preventDefault) e.preventDefault(); sendTyped(p); }
        else if (e.key === 'Escape') { api.toggle(p.key); schedule(); }
      });
      u.sayInput.addEventListener('input', () => { grow(u.sayInput); render(p); });
      u.keyEnter = el('button', 'btn say-key', '↵ Enter'); u.keyEsc = el('button', 'btn say-key', 'Esc');
      u.keyEnter.dataset.key = 'enter'; u.keyEsc.dataset.key = 'esc';
      for (const b of [u.keyEnter, u.keyEsc]) b.type = 'button';
      u.keyEnter.title = 'Envía Enter a la terminal'; u.keyEsc.title = 'Envía Esc a la terminal';
      u.keyEnter.addEventListener('click', () => say(p, '\r', null, 'Enter enviado.'));
      u.keyEsc.addEventListener('click', () => say(p, '\x1b', null, 'Esc enviado.'));
      const keys = el('div', 'say-keys'); keys.append(u.keyEnter, u.keyEsc);
      u.saySlot = el('div', 'say-slot');
      u.paneSay.append(u.sayNoteText, u.sayTarget, sayPrompt, keys, u.saySlot);
      // footer: clear this card's history (asks first)
      u.foot = el('div', 'ask-foot');
      u.wipe = el('button', 'btn ask-wipe', 'Borrar historial'); u.wipe.type = 'button';
      u.wipe.addEventListener('click', () => { p.confirmWipe = true; render(p); });
      u.body = el('div', 'ask-body');
      u.body.append(u.log, u.status, modes, u.paneAsk, u.paneSay, u.foot);
      node.append(head, u.body);
      p.node = node;
    }

    // ---- the message bar: always at the bottom of a card -------------------------------------
    // Talks to the card's own live hosted terminal (term_write): nothing leaves the machine. A session
    // that runs in another terminal cannot be reached, so the bar says so and offers "Continuar aquí".
    function buildCompose(p) {
      const node = el('div', 'sc-compose');
      node.dataset.compose = p.key;
      const u = p.cu = {};
      u.ta = el('textarea', 'compose-ta'); u.ta.rows = 1; u.ta.setAttribute('aria-label', 'Mensaje para el agente');
      u.go = el('button', 'btn compose-go', '↑'); u.go.type = 'button';
      u.go.setAttribute('aria-label', 'Enviar mensaje'); u.go.title = 'Enviar (Enter)';
      u.resume = el('button', 'btn compose-resume', 'Continuar aquí'); u.resume.type = 'button'; u.resume.hidden = true;
      const box = el('div', 'compose-box');
      box.append(u.ta, u.go, u.resume);
      u.hint = el('small', 'compose-hint');
      u.status = el('div', 'compose-status'); u.status.setAttribute('aria-live', 'polite');
      node.append(box, u.hint, u.status);
      u.ta.addEventListener('keydown', (e) => { if (isSend(e)) { if (e.preventDefault) e.preventDefault(); sendCompose(p); } });
      u.ta.addEventListener('input', () => { grow(u.ta); if (p.sayNote) p.sayNote = ''; renderCompose(p); });
      u.go.addEventListener('click', () => sendCompose(p));
      u.resume.addEventListener('click', () => { if (p.info) terms.resumeFrom(p.info); });
      p.cNode = node;
    }
    function agentLabel(i) {
      if (i.source === 'gentle-shell') return 'Gentle Shell';
      const m = AGENTS.find((x) => x.id === i.agent);
      return m ? m.label : 'el agente';
    }
    function renderCompose(p) {
      if (!p.cNode) return;
      const u = p.cu, i = p.info || {};
      const target = sayTarget(p);
      p.cNode.dataset.live = String(!!target);
      p.cNode.dataset.busy = String(!!p.sayBusy);
      u.ta.disabled = !target;
      u.ta.placeholder = target ? `Escríbele a ${agentLabel(i)}…` : 'Esta sesión no está en una terminal de Radar';
      u.go.disabled = !target || p.sayBusy || !u.ta.value.trim();
      u.go.hidden = !target;
      u.resume.hidden = !!target || !terms.canResume(i);
      u.hint.textContent = target
        ? '↵ envía · ⇧↵ nueva línea · va directo a la terminal de esta sesión'
        : 'Esta sesión corre en otra terminal. Radar solo puede escribirle si la continúas aquí.';
      const rows = [];
      if (p.sayError) rows.push(errorBlock(p.sayError.text, p.sayError.message));
      else if (p.sayNote) rows.push(el('span', 'compose-note', p.sayNote));
      u.status.replaceChildren(...rows);
    }
    async function sendCompose(p) {
      const text = p.cu.ta.value;
      if (!text.trim() || !sayTarget(p)) return;
      const sent = text.replace(/\r\n?/g, '\n');
      if (await say(p, [sent, '\r'], sent.trim(), 'Enviado.') && p.cu.ta.value === text) { p.cu.ta.value = ''; grow(p.cu.ta); renderCompose(p); }
    }

    function wipeRow(p) {
      const row = el('div', 'term-confirm ask-wipe-confirm');
      row.setAttribute('role', 'group');
      const yes = el('button', 'btn ask-wipe-yes', 'Borrar'), no = el('button', 'btn ask-wipe-no', 'Conservar');
      yes.type = 'button'; no.type = 'button';
      yes.addEventListener('click', () => { wipe(p.key); p.openMap.clear(); p.confirmWipe = false; render(p); });
      no.addEventListener('click', () => { p.confirmWipe = false; render(p); });
      row.append(el('span', 'ask-wipe-text', '¿Borrar el historial de esta tarjeta?'), yes, no);
      return row;
    }

    function render(p) {
      if (p.cNode) renderCompose(p);
      if (!p.node) return;
      const u = p.u, i = p.info || {};
      const list = entriesOf(p.key);
      u.title.textContent = list.length ? `Preguntar · ${list.length}` : 'Preguntar';
      u.busyMark.hidden = !p.busy;
      const who = i.isSub ? subName(i.actor) : 'sesión completa';
      u.chip.textContent = `ask → ${i.agent || 'agente'} → ${who}`;
      u.toggle.textContent = p.hidden ? 'Mostrar' : 'Ocultar';
      u.toggle.setAttribute('aria-expanded', String(!p.hidden));
      u.body.hidden = p.hidden;
      for (const b of [u.modeAsk, u.modeSay]) b.setAttribute('aria-pressed', String(b.dataset.mode === p.mode));
      u.paneAsk.hidden = p.mode !== 'ask'; u.paneSay.hidden = p.mode !== 'say';

      // Preguntar pane
      u.input.placeholder = i.isSub ? 'Pregunta sobre este subagente' : 'Pregunta sobre esta sesión';
      u.consentBox.checked = p.consent;
      u.termWrap.hidden = !hosted(p);
      u.termBox.checked = p.term && hosted(p);
      u.hint.hidden = p.consent;
      const ok = canSend(p);
      u.send.disabled = !ok || !u.input.value.trim();
      u.cancel.hidden = !p.busy;
      u.presets.replaceChildren(...PRESETS.filter((x) => !x[3] || i.isSub).map(([label, kind, question]) => {
        const b = el('button', 'btn ask-preset', label); b.type = 'button'; b.disabled = !ok;
        b.addEventListener('click', () => run(p, kind, question, label));
        return b;
      }));
      const pv = p.preview;
      u.previewText.textContent = pv ? pv.text : '';
      u.previewMeta.textContent = pv
        ? [`${pv.eventCount} eventos`, `${pv.bytes} bytes`, pv.truncated ? 'recortado para caber en el límite' : ''].filter(Boolean).join(' · ')
        : p.consent ? '' : 'Marca la casilla para ver el contexto que se enviaría.';

      // Hablar pane
      const target = sayTarget(p);
      u.sayInput.disabled = !target;
      u.sayInput.placeholder = target ? 'Escribe un mensaje para el agente' : 'Sin terminal de Radar';
      u.saySend.disabled = !target || p.sayBusy || !u.sayInput.value.trim();
      u.keyEnter.disabled = u.keyEsc.disabled = !target || p.sayBusy;
      u.sayTarget.textContent = target ? `→ ${target.program || 'terminal'}${target.title ? ` · ${target.title}` : ''}` : '';
      u.sayTarget.hidden = !target;
      const slot = [];
      if (!target) {
        const sub = i.isSub && i.actorId;
        slot.push(el('div', 'ask-hint say-none', sub
          ? 'Un subagente no tiene terminal propia: habla con la sesión principal desde su tarjeta.'
          : 'Esta sesión no tiene una terminal de Radar.'));
        if ($('term-view') && $('terminals-pop') && terms.canResume(i)) {
          const b = el('button', 'btn say-resume', 'Continuar aquí'); b.type = 'button';
          b.title = 'Abre una terminal de Radar que continúa esta sesión';
          b.addEventListener('click', () => terms.resumeFrom(p.info));
          slot.push(b);
        }
      }
      u.saySlot.replaceChildren(...slot);

      // the log (rebuilt only when the entries change, so selections and open entries survive typing)
      const sig = list.map((e) => e.id).join(',');
      if (sig !== p.logSig) {
        p.logSig = sig;
        u.log.replaceChildren(...list.map((e, n) => entryNode(p, e, n === list.length - 1)));
        u.log.hidden = !list.length;
        try { u.log.scrollTop = u.log.scrollHeight; } catch (e) { /* no layout here */ }
      }

      // the working line, findings and notes
      const status = [];
      if (p.busy) {
        const w = el('div', 'ask-working');
        w.append(el('b', 'ask-mark', '?>'), ' ', el('span', 'ask-q', p.pending || ''), ' ', el('span', 'ask-working-msg', p.status), ' ', el('span', 'ask-cursor', '▍'));
        status.push(w);
      }
      if (p.error) status.push(errorBlock(p.error.text, p.error.message));
      if (p.sayError) status.push(errorBlock(p.sayError.text, p.sayError.message));
      if (p.sayNote) status.push(el('div', 'say-ok', p.sayNote));
      u.status.replaceChildren(...status);

      // footer
      u.foot.replaceChildren(...(p.confirmWipe && list.length ? [wipeRow(p)] : list.length ? [u.wipe] : []));
      if (!list.length) p.confirmWipe = false;
    }

    const api = {
      isOpen: (key) => !!panels.get(key)?.open,
      /** The always-visible message bar of a top-level card. The same node is reused on every redraw, so a draft survives. */
      composer(info) {
        const p = get(info.key);
        p.info = info;
        if (!p.cNode) buildCompose(p);
        const ta = p.cu.ta;
        const refocus = typeof document !== 'undefined' && document.activeElement === ta;
        const caret = refocus ? [ta.selectionStart, ta.selectionEnd] : null;
        renderCompose(p);
        if (refocus) setTimeout(() => { try { ta.focus(); if (caret) ta.setSelectionRange(caret[0], caret[1]); } catch (e) { /* no focus in this environment */ } }, 0);
        return p.cNode;
      },
      /** A short status under the message bar of a card ("Historial cargado"); `isError` shows it as an error. */
      status(key, text, isError) {
        const p = get(key);
        p.sayError = isError ? { text, message: '' } : null;
        p.sayNote = isError ? '' : text;
        if (p.cNode) renderCompose(p);
      },
      /** Opens (never closes) the panel of a card. */
      open(key) { const p = get(key); if (!p.open) { p.open = true; p.wantFocus = true; } },
      /** Opens or closes the panel of a card; closing cancels whatever it was running. The history stays. */
      toggle(key) {
        const p = get(key);
        p.open = !p.open;
        if (p.open) p.wantFocus = true; else { reset(p); p.confirmWipe = false; p.sayError = null; p.sayNote = ''; }
        return p.open;
      },
      /** The panel for a card, or null while it is closed. The same node is reused on every redraw. */
      node(info) {
        const p = get(info.key);
        if (!p.open) return null;
        p.info = info;
        if (!p.node) build(p);
        const active = typeof document !== 'undefined' ? document.activeElement : null;
        const refocus = p.wantFocus || (!!active && (active === p.u.input || active === p.u.sayInput));
        render(p);
        if (refocus) { p.wantFocus = false; focusInput(p); }
        return p.node;
      },
      /** Clear wipes the events a context was built from: whatever is running stops. The history is kept. */
      clear() { for (const p of panels.values()) { reset(p); if (p.node) render(p); } },
    };
    return api;
  })();

  // ===== Session history: what happened before Radar started watching ====================
  // The backend replays the transcript of a Claude Code session into events (ids "bf-..."), see
  // docs/session-history.md. Only Claude hook sessions have one; it is read from the user's own disk.
  const sessionHistory = (() => {
    const loaded = new Set(); // session ids loaded in this run
    const loading = new Set();
    const idOk = (id) => typeof id === 'string' && /^[A-Za-z0-9._-]{8,128}$/.test(id) && !/^[-.]/.test(id) && !id.includes('..');
    const eligible = (card) => !!card && card.agent === 'claude' && card.source !== 'gentle-shell' && !card.isSub && idOk(card.sessionId);
    const errMessage = (e) => (e && typeof e === 'object' && e.message ? String(e.message) : String(e || 'No se pudo cargar el historial de esta sesión.'));
    /** Never rejects: a failure is shown (card and, when given, `onError`) and the caller carries on. */
    async function load(card, onError) {
      if (!eligible(card) || loaded.has(card.sessionId) || loading.has(card.sessionId)) return null;
      const id = card.sessionId;
      loading.add(id);
      try {
        const r = await tauri.core.invoke('backfill_session', { sessionId: id });
        loaded.add(id);
        const n = Number(r && r.events) || 0;
        const more = r && r.truncated ? ' · solo lo más reciente' : '';
        cardAsk.status(card.key, n > 0 ? `Historial cargado (${n} ${n === 1 ? 'evento' : 'eventos'})${more}` : 'No hay historial anterior');
        return r;
      } catch (e) {
        const text = errMessage(e);
        cardAsk.status(card.key, text, true);
        if (onError) onError(text);
        return null;
      } finally {
        loading.delete(id);
        schedule();
      }
    }
    return {
      canLoad: (card) => eligible(card) && !loaded.has(card.sessionId) && !loading.has(card.sessionId),
      load,
      reset() { loaded.clear(); loading.clear(); },
    };
  })();

  // ===== Hosted terminals: real CLIs (Gentle Shell first) that outlive Radar ===========
  // See docs/terminal-host.md. Titles and paths are untrusted text: only el()/textContent here;
  // the terminal stream itself is rendered by xterm.js.
  const terms = (() => {
    const s = { sessions: [], programs: null, projects: [], dockOpen: false, confirm: null, starting: false };
    const d = {}; // dock nodes
    const v = { built: false, id: null, term: null, fit: null, size: '', exited: false, confirm: false, token: 0 }; // the view
    const call = (name, args) => tauri.core.invoke(name, args);
    const errText = (e) => (e && typeof e === 'object' && e.message ? String(e.message) : String(e || 'Falló la solicitud a la terminal.'));
    const stateText = (x) => (x.alive ? 'en ejecución' : `finalizada${x.exitCode == null ? '' : ` (código ${x.exitCode})`}`);
    const find = (id) => s.sessions.find((x) => x.id === id) || null;
    const MONO = '"Geist Mono", ui-monospace, Consolas, monospace';
    const NO_PROGRAMS = 'No hay ningún programa disponible: instala Gentle Shell, Claude Code, Codex u OpenCode para crear una terminal.';
    // "Continuar aquí": which hosted program continues a card's session. The host decides what to run;
    // this only picks the program id. Gentle Shell cards (source) are Pi sessions whatever model they use.
    const RESUME_PROGRAM = { claude: 'claude', codex: 'codex', opencode: 'opencode' };
    const RESUME_LABEL = { 'gentle-shell': 'Gentle Shell', claude: 'Claude Code', codex: 'Codex', opencode: 'OpenCode' };
    // Same shape the host accepts (8..128 of A-Za-z0-9._-, no leading - or ., no ..); the host validates again.
    const resumeIdOk = (id) => typeof id === 'string' && /^[A-Za-z0-9._-]{8,128}$/.test(id) && !/^[-.]/.test(id) && !id.includes('..');

    function toB64(str) {
      const bytes = new TextEncoder().encode(str);
      let bin = '';
      for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
      return btoa(bin);
    }
    function fromB64(data) {
      const bin = atob(String(data || ''));
      const out = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
      return out;
    }
    function cssVar(name) {
      if (typeof getComputedStyle !== 'function') return '';
      try { return getComputedStyle(document.documentElement).getPropertyValue(name).trim(); } catch (e) { return ''; }
    }
    function themeColors() {
      const bg = cssVar('--sheet') || '#19212a', fg = cssVar('--ink') || '#e6ebf1';
      return { background: bg, foreground: fg, cursor: fg, cursorAccent: bg, selectionBackground: cssVar('--rule') || '#2b3643' };
    }

    /** The hosted session linked to a radar session id: a running one first, else the latest. */
    function hostedFor(sessionId) {
      if (!sessionId) return null;
      const all = s.sessions.filter((x) => x.linkedSessionId === sessionId);
      return all.find((x) => x.alive) || all.sort((a, b) => (b.startedMs || 0) - (a.startedMs || 0))[0] || null;
    }

    function setSessions(list) {
      s.sessions = (Array.isArray(list) ? list : []).filter((x) => x && typeof x.id === 'string');
      if (s.confirm && !find(s.confirm)?.alive) s.confirm = null;
      drawCount();
      if (s.dockOpen) drawList();
      drawViewHead();
      assistant.syncTerminal();
      schedule(); // the Terminal card action depends on this list
    }

    // ---- header button + dock ------------------------------------------------------
    function drawCount() {
      const b = $('terminals');
      if (!b) return;
      let c = b.querySelector('.term-count');
      if (!c) { c = el('span', 'term-count'); b.append(c); }
      const live = s.sessions.filter((x) => x.alive).length;
      c.textContent = String(live);
      b.dataset.live = String(live > 0);
      b.title = `Terminales alojadas: ${live} en ejecución. Siguen ejecutándose cuando Radar se cierra.`;
    }
    function lab(text, control) {
      const w = el('label', 'td-field');
      w.append(el('span', 'td-lbl', text), control);
      return w;
    }
    function button(cls, text, fn) {
      const b = el('button', 'btn ' + cls, text);
      b.type = 'button';
      b.addEventListener('click', fn);
      return b;
    }
    function confirmRow(text, yes, no) {
      const row = el('div', 'term-confirm');
      row.setAttribute('role', 'group');
      row.append(el('span', 'term-confirm-text', text), button('term-confirm-yes', 'Detenerla', yes), button('term-confirm-no', 'Seguir ejecutando', no));
      return row;
    }
    function buildDock() {
      const pop = $('terminals-pop');
      d.list = el('div', 'td-list');
      d.program = el('select', 'td-program');
      d.folders = el('select', 'td-folders');
      d.folders.addEventListener('change', () => { if (d.folders.value) d.path.value = d.folders.value; });
      d.path = el('input', 'td-path'); d.path.type = 'text'; d.path.placeholder = 'Ruta de la carpeta, p. ej. C:\\code\\project';
      d.title = el('input', 'td-title-in'); d.title.type = 'text'; d.title.placeholder = 'Título (opcional)';
      d.start = button('td-start', 'Nueva terminal', () => spawnNew());
      d.reason = el('p', 'td-reason'); d.reason.setAttribute('id', 'td-reason'); d.reason.setAttribute('aria-live', 'polite');
      d.start.setAttribute('aria-describedby', 'td-reason');
      d.error = el('p', 'td-error'); d.error.setAttribute('aria-live', 'polite');
      const head = el('div', 'td-head');
      head.append(el('h2', '', 'Terminales'), button('td-close', 'Cerrar', () => setDock(false)));
      const form = el('div', 'td-new');
      const row = el('div', 'td-row'); row.append(d.path, d.start);
      form.append(el('h3', 'td-form-title', 'Crear una terminal nueva'), lab('Programa', d.program), lab('Carpeta', d.folders), row, d.reason, lab('Título', d.title));
      pop.replaceChildren(head, el('p', 'td-note', 'Las terminales alojadas siguen ejecutándose cuando Radar se cierra. Detener finaliza el programa y todo lo que inició.'),
        d.list, form, d.error);
    }
    function drawList() {
      if (!d.list) return;
      const list = [...s.sessions].sort((a, b) => (b.alive - a.alive) || ((b.startedMs || 0) - (a.startedMs || 0)));
      d.list.replaceChildren(...(list.length ? list.map(dockRow) : [el('p', 'td-empty', 'Aún no hay terminales alojadas.')]));
    }
    function dockRow(x) {
      const r = el('div', 'td-item');
      r.dataset.id = x.id;
      r.dataset.state = x.alive ? 'running' : 'exited';
      const meta = el('div', 'td-meta');
      const folder = el('span', 'td-folder', baseName(x.cwd) || x.cwd || '');
      folder.title = x.cwd || '';
      const time = el('span', 'td-time', x.startedMs ? fmtHM(x.startedMs) : '');
      if (x.startedMs) time.title = `Iniciada ${new Date(x.startedMs).toLocaleString()}`;
      meta.append(el('b', 'td-title', x.title || x.program || 'terminal'), el('span', 'td-prog', x.program || ''), folder,
        el('span', 'td-state', stateText(x)), time);
      const acts = el('div', 'td-actions');
      if (s.confirm === x.id) {
        acts.append(confirmRow('¿Detener esta terminal?', () => { s.confirm = null; drawList(); kill(x.id, showDockError); },
          () => { s.confirm = null; drawList(); }));
      } else {
        acts.append(button('td-open', 'Abrir', () => openSession(x.id)));
        if (x.alive) acts.append(button('td-stop', 'Detener', () => { s.confirm = x.id; drawList(); }));
        else acts.append(button('td-forget', 'Olvidar', () => forget(x.id)));
      }
      r.append(meta, acts);
      return r;
    }
    function drawForm() {
      if (!d.program) return;
      const progs = (s.programs || []).filter((p) => p && p.available && typeof p.id === 'string');
      const keep = d.program.value;
      d.program.replaceChildren(...progs.map((p) => Object.assign(el('option', '', p.label || p.id), { value: p.id })));
      d.program.value = progs.some((p) => p.id === keep) ? keep : (progs[0]?.id || '');
      const pick = d.folders.value;
      const opts = [Object.assign(el('option', '', s.projects.length ? 'Carpetas de proyectos conocidas…' : 'No hay carpetas de proyectos conocidas'), { value: '' })];
      for (const p of s.projects) {
        const o = el('option', '', baseName(p.project) || p.project);
        o.value = p.project; o.setAttribute('title', p.project);
        opts.push(o);
      }
      d.folders.replaceChildren(...opts);
      d.folders.value = s.projects.some((p) => p.project === pick) ? pick : '';
      d.start.disabled = s.starting || !progs.length;
      d.reason.textContent = progs.length ? '' : (s.programs ? NO_PROGRAMS : 'Buscando los programas instalados…');
    }
    function showDockError(text) { if (d.error) d.error.textContent = text || ''; }
    /** A message for the dock error area even while the dock has never been opened (it keeps the text until then). */
    function dockNote(text) { if (!d.list && $('terminals-pop')) buildDock(); showDockError(text); }
    async function refreshDock() {
      // Opening the dock is a request for terminals: this may start the host.
      const [progs, projects] = await Promise.all([
        s.programs ? s.programs : call('term_programs').catch((e) => { showDockError(errText(e)); return null; }),
        call('assistant_projects').catch(() => []),
      ]);
      if (Array.isArray(progs)) { s.programs = progs; schedule(); }
      s.projects = (Array.isArray(projects) ? projects : []).filter((p) => p && typeof p.project === 'string' && p.project);
      drawForm();
      try { setSessions(await call('term_sessions')); } catch (e) { showDockError(errText(e)); }
    }
    /** Opens the dock with "¿Detener esta terminal?" already asked for this one. */
    function askStop(id) {
      setDock(true);
      s.confirm = id;
      drawList();
    }
    function setDock(on) {
      const pop = $('terminals-pop');
      if (!pop) return false;
      s.dockOpen = on;
      pop.hidden = !on;
      $('terminals')?.setAttribute('aria-expanded', String(on));
      s.confirm = null;
      if (on) {
        if (!d.list) buildDock();
        showDockError('');
        drawList(); drawForm();
        refreshDock();
      }
      return on;
    }
    async function spawnNew() {
      if (s.starting) return;
      const program = d.program.value;
      const cwd = String(d.path.value || '').trim() || d.folders.value || '';
      const title = String(d.title.value || '').trim();
      if (!program) { showDockError('No hay ningún programa disponible para iniciar.'); return; }
      if (!cwd) { showDockError('Primero elige o escribe una carpeta.'); return; }
      s.starting = true; d.start.disabled = true; showDockError('');
      const size = proposedSize();
      try {
        const r = await call('term_spawn', { program, cwd, title: title || undefined, cols: size.cols, rows: size.rows });
        d.title.value = '';
        if (!find(r.id)) {
          setSessions([...s.sessions, { id: r.id, program, title: title || program, cwd, linkedSessionId: r.linkedSessionId ?? null,
            startedMs: Date.now(), alive: true, exitCode: null }]);
        }
        await openSession(r.id);
      } catch (e) {
        showDockError(errText(e));
      } finally {
        s.starting = false;
        drawForm();
      }
    }
    function resumeProgram(card) {
      if (!card || card.isSub || !card.sessionId || !card.project || !resumeIdOk(card.sessionId)) return null;
      return card.source === 'gentle-shell' ? 'gentle-shell' : (RESUME_PROGRAM[card.agent] || null);
    }
    /** Offered for a top-level card whose session another terminal can continue and that has no live hosted terminal. */
    function canResume(card) {
      const program = resumeProgram(card);
      if (!program) return false;
      const live = hostedFor(card.sessionId);
      if (live && live.alive) return false; // the Terminal action already covers it
      if (!s.programs) return true; // unknown until the host is asked (that starts it, so only on click)
      const info = s.programs.find((p) => p && p.id === program);
      return !!info && info.available === true && info.canResume === true;
    }
    async function resumeFrom(card) {
      const program = resumeProgram(card);
      if (!program || s.starting) return;
      s.starting = true; drawForm();
      const fail = (text) => { assistant.close(); closeUsagePop(); setDock(true); showDockError(text); };
      try {
        if (!s.programs) {
          const progs = await call('term_programs');
          if (Array.isArray(progs)) { s.programs = progs; schedule(); }
        }
        const info = (s.programs || []).find((p) => p && p.id === program);
        const label = RESUME_LABEL[program];
        if (!info || !info.available) return fail(`${label} no está instalado en este equipo.`);
        if (info.canResume !== true) return fail(`${label} no puede continuar sesiones en el host de terminales actual. Reinicia Radar y vuelve a intentarlo.`);
        const size = proposedSize();
        const title = `Continuar · ${baseName(card.project) || card.project}`;
        const r = await call('term_spawn', { program, cwd: card.project, resume: card.sessionId, title, cols: size.cols, rows: size.rows });
        if (!find(r.id)) {
          setSessions([...s.sessions, { id: r.id, program, title, cwd: card.project, linkedSessionId: r.linkedSessionId ?? card.sessionId,
            startedMs: Date.now(), alive: true, exitCode: null }]);
        }
        // What happened before Radar watched this session (Claude hook sessions only). Never rejects.
        const history = card.agent === 'claude' && card.source !== 'gentle-shell' ? sessionHistory.load(card, dockNote) : null;
        await openSession(r.id);
        await history;
      } catch (e) {
        fail(errText(e));
      } finally {
        s.starting = false;
        drawForm();
      }
    }
    async function kill(id, onError) {
      try { await call('term_kill', { id }); } catch (e) { onError(errText(e)); }
    }
    async function forget(id) {
      try {
        await call('term_forget', { id });
        if (v.id === id) closeView();
        setSessions(s.sessions.filter((x) => x.id !== id));
      } catch (e) { showDockError(errText(e)); }
    }

    // ---- the terminal view ---------------------------------------------------------
    function buildView() {
      const root = $('term-view');
      if (v.built || !root) return !!root;
      v.title = el('b', 'tv-title'); v.prog = el('span', 'tv-prog'); v.folder = el('span', 'tv-folder'); v.state = el('span', 'tv-state');
      const meta = el('div', 'tv-meta'); meta.append(v.title, v.prog, v.folder, v.state);
      v.ask = button('tv-ask', 'Preguntar', () => askFromView());
      v.ask.title = 'Preguntar al Asistente sobre esta sesión';
      v.stop = button('tv-stop', 'Detener', () => { v.confirm = true; drawConfirm(); });
      v.min = button('tv-min', 'Minimizar', () => closeView());
      v.min.title = 'Oculta la terminal; sigue ejecutándose';
      const acts = el('div', 'tv-actions'); acts.append(v.ask, v.stop, v.min);
      const head = el('div', 'tv-head'); head.append(meta, acts);
      v.confirmSlot = el('div', 'tv-confirm');
      v.error = el('p', 'tv-error'); v.error.setAttribute('aria-live', 'polite');
      v.body = el('div', 'tv-body');
      root.replaceChildren(head, v.confirmSlot, v.error, v.body);
      if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => scheduleRefit()).observe(v.body);
      v.built = true;
      return true;
    }
    function ensureTerm() {
      if (!buildView()) return null;
      if (v.term || typeof window.Terminal !== 'function') return v.term;
      const t = new window.Terminal({ fontFamily: cssVar('--mono') || MONO, fontSize: 13, cursorBlink: true, scrollback: 5000, theme: themeColors() });
      if (window.FitAddon && typeof window.FitAddon.FitAddon === 'function') {
        v.fit = new window.FitAddon.FitAddon();
        t.loadAddon(v.fit);
      }
      t.open(v.body);
      t.onData((data) => send(data));
      if (typeof t.attachCustomKeyEventHandler === 'function') {
        t.attachCustomKeyEventHandler((e) => {
          if (e.type === 'keydown' && e.key === 'Enter' && e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) { send('\n'); return false; }
          return true;
        });
      }
      v.term = t;
      return t;
    }
    function proposedSize() {
      ensureTerm();
      let dims = null;
      try { dims = v.fit ? v.fit.proposeDimensions() : null; } catch (e) { dims = null; }
      const ok = dims && Number.isFinite(dims.cols) && Number.isFinite(dims.rows) && dims.cols >= 20 && dims.rows >= 5;
      return ok ? { cols: Math.floor(dims.cols), rows: Math.floor(dims.rows) } : { cols: 120, rows: 32 };
    }
    function fitNow() { try { v.fit?.fit(); } catch (e) { /* hidden or not laid out yet */ } }
    let refitTimer = 0;
    function scheduleRefit() {
      if (refitTimer) return;
      refitTimer = setTimeout(() => { refitTimer = 0; refit(); }, 80);
    }
    function refit() {
      const t = v.term, id = v.id;
      if (!t || !id || $('term-view')?.hidden) return;
      fitNow();
      const key = `${t.cols}x${t.rows}`;
      if (key === v.size || v.exited) return;
      v.size = key;
      call('term_resize', { id, cols: t.cols, rows: t.rows }).catch(() => {});
    }
    /** Full-screen TUIs redraw on a size change: one rows-1 then rows, in order, after attaching. */
    async function nudge(id, my) {
      const t = v.term;
      if (!t) return;
      fitNow();
      const cols = t.cols, rows = t.rows;
      try {
        await call('term_resize', { id, cols, rows: Math.max(2, rows - 1) });
        if (my !== v.token) return;
        await call('term_resize', { id, cols, rows });
        if (my === v.token) v.size = `${cols}x${rows}`;
      } catch (e) { if (my === v.token) showViewError(errText(e)); }
    }
    // Keystrokes go out one request at a time, so they reach the program in order.
    const writes = []; let pumping = false;
    function send(data) {
      if (!v.id || v.exited || !data) return;
      const last = writes[writes.length - 1];
      if (last && last.id === v.id) last.data += data; else writes.push({ id: v.id, data });
      if (!pumping) pump();
    }
    async function pump() {
      pumping = true;
      while (writes.length) {
        const { id, data } = writes.shift();
        try { await call('term_write', { id, data: toB64(data) }); } catch (e) { if (id === v.id) showViewError(errText(e)); }
      }
      pumping = false;
    }
    function showViewError(text) { if (v.error) v.error.textContent = text || ''; }
    function drawConfirm() {
      if (!v.built) return;
      v.confirmSlot.replaceChildren(...(v.confirm && v.id && !v.exited
        ? [confirmRow('¿Detener esta terminal? El programa y todo lo que inició terminarán.',
          () => { v.confirm = false; drawConfirm(); kill(v.id, showViewError); },
          () => { v.confirm = false; drawConfirm(); })]
        : []));
    }
    function drawViewHead() {
      if (!v.built || !v.id) return;
      const x = find(v.id);
      if (x) v.exited = !x.alive;
      v.title.textContent = x ? (x.title || x.program || 'terminal') : 'terminal';
      v.prog.textContent = x ? (x.program || '') : '';
      v.folder.textContent = x ? (baseName(x.cwd) || x.cwd || '') : '';
      v.folder.title = x?.cwd || '';
      v.state.textContent = x ? stateText(x) : (v.exited ? 'finalizada' : 'no listada');
      v.state.dataset.state = v.exited ? 'exited' : 'running';
      v.stop.disabled = v.exited;
      v.ask.hidden = !x?.linkedSessionId;
      if (v.exited && v.confirm) { v.confirm = false; drawConfirm(); }
    }
    function showView(on) {
      const root = $('term-view');
      if (root) root.hidden = !on;
    }
    // Host subscription operations must complete in order, even across close/reopen of one id.
    let lifecycle = Promise.resolve();
    function subscription(op, id) {
      const next = lifecycle.then(() => call(op, { id }));
      lifecycle = next.catch(() => {});
      return next;
    }
    // xterm parses writes asynchronously: resets are ordered behind the preceding write callback.
    const output = []; let outputBusy = false;
    function queueOutput(item) {
      output.push(item);
      pumpOutput();
    }
    function pumpOutput() {
      if (outputBusy) return;
      while (output.length) {
        const item = output.shift();
        if (item.token !== v.token) continue;
        if (item.reset) v.term.reset();
        if (!item.data) continue;
        outputBusy = true;
        try { v.term.write(item.data, () => { outputBusy = false; pumpOutput(); }); }
        catch (e) { outputBusy = false; continue; }
        return;
      }
    }
    async function openSession(id) {
      if (!$('term-view')) return;
      setDock(false);
      if (v.id && v.id !== id) subscription('term_detach', v.id).catch(() => {});
      const my = ++v.token;
      const x = find(id);
      v.id = id; v.exited = x ? !x.alive : false; v.confirm = false; v.size = '';
      showView(true);
      const t = ensureTerm();
      showViewError(t ? '' : 'No se pudo cargar el componente de la terminal.');
      if (t) queueOutput({ token: my, reset: true });
      drawViewHead(); drawConfirm();
      fitNow();
      // The snapshot event arrives before this reply; v.id is already set so it is not missed.
      try { await subscription('term_attach', id); } catch (e) { if (my === v.token) showViewError(errText(e)); return; }
      if (my !== v.token) return;
      await nudge(id, my);
      if (my === v.token) t?.focus?.();
    }
    function closeView() {
      if (v.id) subscription('term_detach', v.id).catch(() => {});
      v.id = null; v.token++; v.confirm = false;
      writes.length = 0;
      drawConfirm();
      showView(false);
    }
    function askFromView() {
      const x = find(v.id);
      const sid = x?.linkedSessionId;
      if (!sid) return;
      const card = seenCards.get(sid);
      if (!card) { showViewError('Aún no hay actividad observada de esta sesión, así que no hay tarjeta donde preguntar.'); return; }
      showViewError('');
      closeUsagePop();
      cardAsk.open(card.key);
      closeView(); // the process keeps running; the card with its panel is now in sight
      schedule();
      setTimeout(() => {
        const panel = [...document.querySelectorAll('.sc-ask')].find((n) => n.dataset.ask === card.key);
        if (panel) panel.scrollIntoView({ block: 'nearest' });
      }, 80);
    }

    // ---- events ------------------------------------------------------------------------
    function onOutput(p) {
      if (!p || p.id !== v.id || !v.term) return;
      try { queueOutput({ token: v.token, reset: !!p.snapshot, data: fromB64(p.data) }); }
      catch (e) { /* malformed chunk: skip it */ }
    }
    function onExit(p) {
      if (!p || typeof p.id !== 'string') return;
      if (p.id === v.id) v.exited = true;
      setSessions(s.sessions.map((x) => (x.id === p.id ? { ...x, alive: false, exitCode: p.code ?? null } : x)));
    }

    return {
      hostedFor,
      /** Types into one hosted terminal (base64 over term_write, like the view's keystrokes). Only Hablar uses it. */
      write: (id, data) => call('term_write', { id, data: toB64(data) }),
      /** Resolves once the terminal has echoed what was written since `since` and been quiet for a moment (or after a
       *  cap). Without an idle time from the host it waits `fallbackMs`. */
      async settle(id, since, fallbackMs) {
        const QUIET_MS = 250, ECHO_WAIT_MS = 1200, MAX_MS = 4000, POLL_MS = 80;
        let echoed = false;
        for (;;) {
          let idle = null;
          try {
            const list = await call('term_sessions');
            const x = Array.isArray(list) ? list.find((i) => i && i.id === id) : null;
            if (x && typeof x.idleMs === 'number') idle = x.idleMs;
          } catch (e) { /* treated like an unknown idle time */ }
          if (idle === null) { await new Promise((r) => setTimeout(r, fallbackMs)); return; }
          const waited = Date.now() - since;
          if (idle < waited) echoed = true;
          if (echoed && idle >= QUIET_MS) return;
          if (waited >= (echoed ? MAX_MS : ECHO_WAIT_MS)) return;
          await new Promise((r) => setTimeout(r, POLL_MS));
        }
      },
      canResume,
      resumeFrom,
      askStop,
      open: (id) => openSession(id),
      dockOpen: () => s.dockOpen,
      toggleDock: () => setDock(!s.dockOpen),
      closeDock() { if (s.dockOpen) setDock(false); },
      retheme() { if (v.term) { try { v.term.options.theme = themeColors(); } catch (e) { /* older xterm */ } } },
      /** Subscribes to host events and reconnects to a host that is already running (never starts one). */
      async start() {
        drawCount();
        await tauri.event.listen('term-output', (e) => onOutput(e.payload));
        await tauri.event.listen('term-exit', (e) => onExit(e.payload));
        await tauri.event.listen('term-list', (e) => setSessions(e.payload));
        window.addEventListener?.('resize', () => scheduleRefit());
        (async () => {
          try {
            if ((await call('term_host_running')) !== true) return;
            setSessions(await call('term_sessions'));
            const progs = await call('term_programs'); // the host already runs: this never starts one
            if (Array.isArray(progs)) { s.programs = progs; drawForm(); schedule(); }
          } catch (e) { /* no host: nothing to show */ }
        })();
      },
    };
  })();
  function closeUsagePop() { if (usageOpen) { usageOpen = false; drawUsagePop(); } }

  let usageOpen = false;
  /** The next 24 h as a line: a tick where each reported window resets (design: a reset is a cron tick). */
  function resetTimeline(now) {
    const DAY = 24 * 3600000;
    const box = el('div', 'rl');
    box.append(el('div', 'rl-title', 'Reinicios · próximas 24 h'));
    const ticks = [];
    for (const meta of AGENTS) {
      const u = usage.get(meta.id);
      for (const w of (u && u.windows) || []) if (w.resetsAt && w.resetsAt > now && w.resetsAt - now <= DAY) ticks.push({ meta, w });
    }
    if (!ticks.length) { box.append(el('p', 'u-none', 'Ningún límite se reinicia en las próximas 24 h')); return box; }
    ticks.sort((x, y) => x.w.resetsAt - y.w.resetsAt);
    const axis = el('div', 'rl-axis');
    axis.append(el('span', 'rl-now', 'ahora'));
    ticks.forEach((t, i) => {
      const tick = el('div', 'rl-tick' + (i % 2 ? ' low' : ''));
      tick.style.setProperty('--hue', t.meta.hue);
      tick.style.left = `${((t.w.resetsAt - now) / DAY) * 100}%`;
      tick.append(el('b', '', `↻ ${t.meta.label} ${winLabel(t.w)}`), el('span', '', fmtHM(t.w.resetsAt)));
      tick.title = `${t.meta.label} · ${t.w.label}: reinicia en ${fmtIn(t.w.resetsAt - now)}`;
      axis.append(tick);
    });
    box.append(axis);
    return box;
  }

  function drawUsagePop() {
    const pop = $('usage-pop');
    pop.hidden = !usageOpen;
    $('usage').setAttribute('aria-expanded', String(usageOpen));
    if (usageOpen) pop.replaceChildren(el('h2', '', 'Uso y costo informado'), usageNode(false), resetTimeline(Date.now()));
  }

  async function init() {
    if (isGlass) return initGlass();
    $('usage').addEventListener('click', () => { assistant.close(); terms.closeDock(); usageOpen = !usageOpen; drawUsagePop(); });
    $('assistant')?.addEventListener('click', () => { if (assistant.toggle()) { usageOpen = false; drawUsagePop(); terms.closeDock(); } });
    $('terminals')?.addEventListener('click', () => { if (terms.toggleDock()) { assistant.close(); closeUsagePop(); } });
    registerCardAction({
      id: 'ask', label: 'Preguntar',
      when: (card) => !!card.sessionId,
      run: (card) => { cardAsk.toggle(card.key); schedule(); },
    });
    // A Claude session that started before Radar was watching: bring in what it already did.
    registerCardAction({
      id: 'history', label: 'Cargar historial',
      when: (card) => sessionHistory.canLoad(card),
      run: (card) => { sessionHistory.load(card); },
    });
    // A session Radar hosts (live or exited) opens its terminal from its card.
    if ($('term-view')) registerCardAction({
      id: 'terminal', label: 'Terminal',
      when: (card) => !!terms.hostedFor(card.sessionId),
      run: (card) => { const x = terms.hostedFor(card.sessionId); if (x) terms.open(x.id); },
    });
    // Continue a session started in another terminal, here: a new hosted terminal runs the CLI's own resume.
    if ($('term-view') && $('terminals-pop')) registerCardAction({
      id: 'resume', label: 'Continuar aquí',
      when: (card) => terms.canResume(card),
      run: (card) => { terms.resumeFrom(card); },
    });
    registerCardAction({
      id: 'dismiss', label: 'Quitar',
      when: (card) => !!card.sessionId && !card.isSub,
      run: (card) => { dismissed.add(card.sessionId); saveDismissed(); schedule(); },
    });
    registerCardAction({
      id: 'dismiss-child', label: 'Quitar',
      when: (card) => !!card.sessionId && card.isSub && card.state !== 'active' && card.state !== 'waiting',
      run: (card) => {
        const find = (c) => (c.isSub && cardChildKey(c) === childKey(card.agent, card.source, card.key))
          ? c : c.subs.map(find).find(Boolean);
        const current = sessionBuckets(feedGroups().groups).tops.map(sessionCard).map(find).find(Boolean);
        if (!current || ['active', 'waiting'].includes(cardState(current))) return;
        dismissedChildren.add(cardChildKey(current)); saveDismissedChildren(); schedule();
      },
    });
    if ($('terminals-pop')) registerCardAction({
      id: 'stop', label: 'Detener',
      when: (card) => { const x = terms.hostedFor(card.sessionId); return !!x && x.alive; },
      run: (card) => { const x = terms.hostedFor(card.sessionId); if (x) { assistant.close(); closeUsagePop(); terms.askStop(x.id); } },
    });
    $('view')?.addEventListener('keydown', (e) => {
      const t = e.target;
      if (e.key === '?' && t && (t.className || '').split(' ').includes('scard') && t.dataset.card) { cardAsk.toggle(t.dataset.card); schedule(); }
    });
    document.addEventListener('pointerdown', (e) => {
      if (usageOpen && !e.target.closest('#usage-pop, #usage')) { usageOpen = false; drawUsagePop(); }
      if (terms.dockOpen() && !e.target.closest('#terminals-pop, #terminals')) terms.closeDock();
    });
    setInterval(() => { if (usageOpen) drawUsagePop(); }, 15000); // keep "resets in" fresh
    setInterval(syncAttention, 5000); // title count and the reminder while something still waits for you
    document.addEventListener('pointerdown', chime.unlock, { once: true });
    document.addEventListener('keydown', chime.unlock, { once: true });
    const soundBtn = $('sound');
    if (soundBtn) {
      soundBtn.setAttribute('aria-pressed', String(chime.enabled()));
      soundBtn.addEventListener('click', () => soundBtn.setAttribute('aria-pressed', String(chime.toggle())));
    }
    setTheme(localStorage.getItem('theme') || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'));
    $('theme').addEventListener('click', () => setTheme(document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark', true));
    for (const b of document.querySelectorAll('#views button')) b.addEventListener('click', () => setView(b.dataset.view));
    if (typeof ResizeObserver !== 'undefined' && $('views')) new ResizeObserver(positionViewSelector).observe($('views'));

    $('pause').addEventListener('click', (e) => {
      paused = !paused;
      e.currentTarget.setAttribute('aria-pressed', String(paused));
      e.currentTarget.textContent = paused ? 'Reanudar' : 'Pausar';
      if (!paused && buffered.length) { for (const ev of buffered) ingestLive(ev); buffered = []; schedule(); }
    });

    await setView(lastFull);

    if (!tauri) return;
    $('clear').addEventListener('click', async () => { assistant.beforeClear(); cardAsk.clear(); await tauri.core.invoke('clear_events'); resetAll(); assistant.afterClear(); });
    await tauri.event.listen('agent-event', (e) => onLive(e.payload));
    await terms.start();
    // The glass window was closed (button or window controls): come back to the last full view.
    await tauri.event.listen('glass-closed', () => setView(lastFull));
    let liveClaudeStatus = false;
    await tauri.event.listen('claude-usage-status', (e) => {
      liveClaudeStatus = true;
      claudeUsageStatus = e.payload;
      drawUsagePop(); schedule();
    });
    await tauri.event.listen('usage-update', (e) => { usage.set(e.payload.agent, e.payload); recordUsage(e.payload); drawUsagePop(); schedule(); });
    let liveOpenCode = false;
    await tauri.event.listen('opencode-usage', (e) => {
      liveOpenCode = true; opencodeUsage = e.payload; drawUsagePop(); schedule();
    });
    const initialOpenCode = await tauri.core.invoke('get_opencode_usage');
    if (!liveOpenCode && initialOpenCode && typeof initialOpenCode === 'object') opencodeUsage = initialOpenCode;
    const initialClaudeStatus = await tauri.core.invoke('get_claude_usage_status');
    if (!liveClaudeStatus) claudeUsageStatus = initialClaudeStatus;
    for (const u of await tauri.core.invoke('get_usage')) { usage.set(u.agent, u); recordUsage(u); }
    drawUsagePop();
    const recent = await tauri.core.invoke('get_recent');
    for (const ev of recent) ingest(ev);
    schedule();

    let previousStates = sessionStates();
    setInterval(() => {
      const states = sessionStates();
      if (states !== previousStates) { previousStates = states; views[current]?.update(); }
      views[current]?.tick();
    }, 500); // elapsed timers, growing bars and quiet-expiry card actions
  }

  init();
})();
