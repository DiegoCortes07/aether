(() => {
  'use strict';

  // ===== constants ==============================================================
  const AGENTS = [
    { id: 'claude', label: 'Claude Code', hue: 'var(--claude)' },
    { id: 'codex', label: 'Codex', hue: 'var(--codex)' },
    { id: 'opencode', label: 'OpenCode', hue: 'var(--opencode)' },
    { id: 'agy', label: 'Antigravity', hue: 'var(--agy)' },
  ];
  const STATE_TEXT = { none: 'no signal yet', active: 'working', waiting: 'needs you', idle: 'idle' };
  const KIND_TEXT = {
    'session.start': 'session start', 'session.end': 'session end', prompt: 'prompt sent',
    'model.call': 'model call', message: 'wrote', 'tool.start': 'tool start', 'tool.end': 'tool end',
    'subagent.start': 'subagent start', 'subagent.end': 'subagent end',
    'permission.request': 'permission asked', 'turn.end': 'turn finished', error: 'error',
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
    if (s < 5) return 'just now';
    if (s < 60) return `${s}s ago`;
    if (s < 3600) return `${Math.floor(s / 60)}m ago`;
    return `${Math.floor(s / 3600)}h ago`;
  };
  const baseName = (p) => (p ? p.split(/[\\/]/).filter(Boolean).pop() : '');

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

  const fmtChars = (n) => (n < 1000 ? `${n} chars` : `${(n / 1000).toFixed(1)}k chars`);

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
    btn.title = it.open ? 'Click to close' : 'Click to read the whole prompt';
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


  // sub-agents: a chat and a live state of their own, keyed by session plus sub-agent id
  const normId = (id) => String(id || '').replace(/^agent-/, '');
  // Unidentified actors must never overwrite the root (or each other).
  const skey = (ev) => JSON.stringify([ev.source || '', ev.sessionId,
    ev.actorId ? normId(ev.actorId) : ev.actor && ev.source !== 'gentle-shell' ? `unknown:${ev.id}` : '']);
  const shortModel = (m) => String(m || '').replace(/^claude-/, '');
  /** The pixel character of an agent (drawn in CSS). Decorative: hidden from assistive tech. */
  function mascot(agentId, size) {
    const m = el('span', 'mascot ' + (size || 'md'));
    m.dataset.agent = agentId;
    m.setAttribute('aria-hidden', 'true');
    return m;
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
    n.title = 'The model asked to run this tool. Antigravity does not report how it ended.';
    const name = el('b', 'tn', it.tool);
    name.dataset.k = toolKind(it.tool);
    n.append(el('span', 'ic', '›'), name);
    if (it.count > 1) n.append(el('span', 'treq-n', `×${it.count}`));
    n.append(el('span', 'treq-s', 'requested'));
    return n;
  }
  /** The effort chip: what the provider reported for the call, or an explicit "not reported". */
  function effortChip(effort) {
    const known = !!effort;
    const c = el('span', 'mdl eff' + (known ? '' : ' none'), known ? `effort ${effort}` : 'effort not reported');
    c.title = known ? 'Reported by the provider for this call' : 'This provider did not report an effort for this call; it is not guessed';
    return c;
  }
  const modelHue = (m) => {
    const id = /^claude/.test(m) ? 'claude' : /^(gpt|codex|o\d)/.test(m) ? 'codex' : /^gemini/.test(m) ? 'agy' : null;
    return AGENTS.find((x) => x.id === id)?.hue || 'var(--muted)';
  };

  // ===== data model ==============================================================
  /** Running counters (exact, unlike the capped feed): what the Today strip adds up. */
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

  function trackSession(a, ev) {
    const k = skey(ev);
    const s = a.sessions.get(k) || { state: 'idle', running: new Map(), generatingSince: null, ts: ev.ts };
    s.state = nextState(ev.kind, s.state);
    s.ts = ev.ts;
    s.project = ev.project || s.project;
    s.sessionId = ev.sessionId; s.source = ev.source || '';
    s.actorId = ev.actorId ? normId(ev.actorId) : s.actorId;
    if (ev.actor || ev.actorId) { s.isSub = true; s.actor = ev.actor || 'subagent'; }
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
        s.running.set(key, { label: `${ev.tool || 'tool'} ${ev.detail || ''}`.trim(), ts: ev.ts });
        break;
      case 'subagent.start': s.running.set(key, { label: `subagent ${ev.tool || ''}`.trim(), ts: ev.ts }); break;
      case 'tool.end': s.running.delete(key); break;
      case 'subagent.end': {
        s.running.delete(key);
        // the sub-agent has its own live state: it is done now
        const sub = a.sessions.get(skey({ ...ev, actorId: ev.callId }));
        if (sub) { sub.state = 'idle'; sub.running.clear(); sub.generatingSince = null; sub.gen = null; }
        break;
      }
      case 'permission.request':
        s.running.set('perm:' + key, { label: `waiting for you: ${ev.tool || ''} ${ev.detail || ''}`.trim(), ts: ev.ts, wait: true });
        break;
      case 'turn.end': case 'session.end': case 'error': s.running.clear(); s.generatingSince = null; break;
      default: break;
    }
    if (ev.kind === 'tool.start' || ev.kind === 'tool.end') {
      for (const pk of [...s.running.keys()]) if (pk.startsWith('perm:')) s.running.delete(pk);
    }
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
          if (ev.kind === 'subagent.end') {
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

  function ingest(ev) {
    if (seen.has(ev.id)) return; // can arrive both live and in the initial snapshot
    seen.add(ev.id);
    const a = store.get(ev.agent);
    if (!a) return;
    a.total += 1;
    firstTs = firstTs == null ? ev.ts : Math.min(firstTs, ev.ts);
    const s = trackSession(a, ev);
    curSrc = ev.source || null;
    curSk = skey(ev);
    curActor = ev.actor || (ev.actorId ? 'subagent' : null);
    updateFeed(a, s, ev);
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
        lines.push({ cls: 'think', label: `thinking${s.model ? ' · ' + shortModel(s.model) : ''}…`, since: s.generatingSince, key: k, sub });
      }
    }
    lines.sort((x, y) => y.since - x.since);
    const latest = sessions.slice().sort((x, y) => y.ts - x.ts)[0];
    const busy = counted.filter((s) => effectiveState(s) !== 'idle').length;
    return { state, lines, latest, busy, sessions: counted.length };
  }

  function subText(a, now) {
    if (!now.latest) return 'Not connected';
    const proj = baseName(now.latest.project);
    return `${now.busy}/${now.sessions} busy · ${a.total} ${a.total === 1 ? 'event' : 'events'} · ${fmtAgo(now.latest.ts)}${proj ? ' · ' + proj : ''}`;
  }

  function liveNode(line) {
    const n = el('div', 'live-item ' + line.cls);
    n.append(el('span', 'lbl', line.label), el('span', 'el', fmtElapsed(Date.now() - line.since)));
    return n;
  }
  function liveNodes(lines) {
    const out = lines.slice(0, MAX_LIVE_LINES).map(liveNode);
    if (lines.length > MAX_LIVE_LINES) out.push(el('div', 'live-more', `+${lines.length - MAX_LIVE_LINES} more running`));
    return out;
  }
  function lamp(state, hue) {
    const l = el('span', 'lamp');
    l.dataset.state = state;
    l.style.setProperty('--hue', hue);
    return l;
  }

  // ===== view: columns ===========================================================
  const columns = (() => {
    let cols = new Map();

    function renderItem(it, hue) {
      switch (it.type) {
        case 'message': {
          if (it.req) return requestNode(it);
          const n = el('div', 'msg' + (it.sub ? ' sub' : ''));
          if (it.text) n.append(renderMarkdown(it.text));
          else { n.classList.add('hint'); n.textContent = `${it.detail || 'text'} written (the source did not provide its text)`; }
          if (it.model) { const meta = el('div', 'msg-meta'); meta.append(el('span', 'mdl', shortModel(it.model)), effortChip(it.effort)); n.append(meta); }
          return n;
        }
        case 'tool': {
          const n = el('div', 'tool');
          n.dataset.status = it.status;
          n.dataset.k = toolKind(it.tool);
          if (it.actor) { n.dataset.sub = '1'; n.title = `from a subagent (${it.actor})`; }
          n.style.setProperty('--hue', hue);
          const ic = el('span', 'ic', it.status === 'ok' ? '✓' : it.status === 'error' ? '✕' : '');
          const tx = el('span', 'tx');
          tx.append(el('b', 'tn', it.tool || 'tool'), document.createTextNode(it.detail || ''));
          tx.title = `${it.tool || ''} ${it.detail || ''}`.trim();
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
        case 'turn': return el('div', 'divider', `${it.sub ? 'subagent finished' : 'turn finished'} · ${fmtTime(it.ts)}${it.took ? ' · ' + fmtElapsed(it.took) : ''}`);
        case 'ask': {
          const n = el('div', 'ask');
          n.dataset.resolved = it.resolved ? '1' : '0';
          n.append(document.createTextNode('Needs you: '), el('code', '', `${it.tool || ''} ${it.detail || ''}`.trim()));
          return n;
        }
        case 'error': return el('div', 'oops', `Something went wrong at ${fmtTime(it.ts)}`);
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
        const it = b && a.feed.find((i) => i.id === b.dataset.pid);
        if (it) { it.open = !it.open; it.rev += 1; schedule(); }
      });
      const foot = el('div', 'col-foot');
      col.append(head, body, foot);
      return { col, head, body, foot, lampSlot, nodes: new Map(), lampEl: null };
    }

    function sync(a) {
      const v = cols.get(a.meta.id);
      const now = agentNow(a);
      v.col.dataset.state = now.state;
      // status
      const lampEl = lamp(now.state, a.meta.hue);
      v.lampSlot.replaceChildren(lampEl);
      v.head.querySelector('.state').textContent = STATE_TEXT[now.state];
      v.head.querySelector('.col-sub').textContent = subText(a, now);
      // model and effort of the most recently active session that has made a model call
      const withModel = [...a.sessions.values()].filter((s) => s.model).sort((x, y) => y.ts - x.ts)[0];
      const slot = v.head.querySelector('.col-model');
      slot.replaceChildren(...(withModel ? [el('span', 'mdl', shortModel(withModel.model)), effortChip(withModel.effort)] : []));
      v.foot.replaceChildren(...liveNodes(now.lines));

      // feed: drop trimmed items, append new ones, refresh the ones that changed
      const ids = new Set(a.feed.map((i) => i.id));
      for (const [id, n] of v.nodes) if (!ids.has(id)) { n.remove(); v.nodes.delete(id); }
      const body = v.body;
      const stick = body.scrollHeight - body.scrollTop - body.clientHeight < 48;
      body.querySelector('.col-empty')?.remove();
      for (const it of a.feed) {
        let n = v.nodes.get(it.id);
        if (!n) {
          n = renderItem(it, a.meta.hue); n.dataset.rev = it.rev; n.className = (n.className || '') + ' in'; v.nodes.set(it.id, n); body.append(n);
        } else if (n.dataset.rev !== String(it.rev)) {
          const nn = renderItem(it, a.meta.hue); nn.dataset.rev = it.rev; n.replaceWith(nn); v.nodes.set(it.id, nn);
        }
      }
      if (!a.feed.length) {
        body.append(el('p', 'col-empty', now.state === 'none'
          ? 'No signal yet. This agent is not connected.'
          : 'Nothing to show yet.'));
      }
      if (stick) body.scrollTop = body.scrollHeight;
    }

    function layout() {
      $('view').firstElementChild.style.gridTemplateColumns = AGENTS
        .map((m) => (store.get(m.id).total ? 'minmax(0, 1fr)' : 'minmax(150px, 0.45fr)')).join(' ');
    }

    return {
      mount(root) {
        cols = new Map();
        const wrap = el('div', 'cols');
        for (const a of store.values()) {
          const v = build(a); cols.set(a.meta.id, v); wrap.append(v.col);
        }
        root.replaceChildren(wrap);
        for (const v of cols.values()) v.body.scrollTop = 0;
        for (const a of store.values()) sync(a);
        layout();
        for (const v of cols.values()) v.body.scrollTop = v.body.scrollHeight;
      },
      update() { for (const a of store.values()) sync(a); layout(); },
      tick() {
        for (const a of store.values()) {
          const v = cols.get(a.meta.id);
          const now = agentNow(a);
          v.foot.replaceChildren(...liveNodes(now.lines));
          v.head.querySelector('.col-sub').textContent = subText(a, now);
          for (const it of a.open.values()) {
            const dur = v.nodes.get(it.id)?.querySelector('.dur');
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
    if (w.usedPercent >= 100) return { ...base, text: 'Limit reached', level: 'high' };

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
    return etaMs < toReset ? { ...base, rate, etaMs, text: `Will run out in ~${fmtIn(etaMs)}`, level: 'high' } : null;
  }

  function opencodeUsageNode() {
    const sec = el('div', 'u-agent');
    sec.style.setProperty('--hue', 'var(--opencode)');
    sec.append(el('b', 'u-head', 'OpenCode'));
    const report = opencodeUsage || { state: 'waiting' };
    sec.append(el('p', 'u-none', 'Quota not exposed. Steps are not API request counts; reported cost is not subscription billing.'));
    if (report.state !== 'available' || !report.snapshot) {
      sec.append(el('p', 'u-none', report.state === 'waiting' ? 'Waiting for OpenCode statistics…' : `OpenCode statistics ${report.state}.`));
      return sec;
    }
    const s = report.snapshot;
    const count = n => Number.isSafeInteger(n) && n >= 0 ? String(n) : 'unavailable';
    const cost = n => typeof n === 'number' && Number.isFinite(n) && n >= 0 ? `$${n}` : 'unavailable';
    const line = (label, row) => {
      const t = row.tokens || {}, c = t.cache || {};
      sec.append(el('p', 'u-none', `${label}: ${count(row.steps)} steps · Reported cost: ${cost(row.cost)} · input ${count(t.input)} · output ${count(t.output)} · reasoning ${count(t.reasoning)} · cache read ${count(c.read)} · cache write ${count(c.write)}`));
    };
    sec.append(el('p', 'u-none', `CLI range: ${new Date(s.range.from).toLocaleString()} – ${new Date(s.range.to).toLocaleString()} · Last report: ${new Date(report.updatedMs).toLocaleString()}`));
    line('Today (CLI --days 0; independent totals)', s);
    sec.append(el('p', 'u-none', `Sessions ${count(s.sessions)} · subagents ${count(s.subagents)} · prompts ${count(s.prompts)} · Models (up to 5; not exhaustive)`));
    for (const row of s.models) line(`${row.model.providerID}/${row.model.id}${row.model.variant ? ` (${row.model.variant})` : ''}`, row);
    return sec;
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
          ? 'Waiting for Claude Code status line. See README for setup; Radar must be running when it sends.'
          : state === 'connectedWithoutLimits'
            ? 'Status line received; no quota limits reported. Remaining quota is unknown.'
            : '';
        if (text) sec.append(el('p', 'u-none', text));
        if (!u) { box.append(sec); continue; }
      }
      if (!u) {
        sec.append(el('p', 'u-none', meta.id === 'agy'
          ? 'Waiting for Antigravity…'
          : 'Waiting for Codex…'));
        box.append(sec);
        continue;
      }
      for (const w of u.windows) {
        const expired = w.resetsAt != null && w.resetsAt <= now;
        const pct = expired ? 0 : Math.max(0, Math.min(100, w.usedPercent));
        const row = el('div', 'u-row');
        row.dataset.level = pct >= 90 ? 'high' : pct >= 70 ? 'mid' : 'ok';
        const bar = el('div', 'u-bar');
        const fill = el('i');
        fill.style.width = `${pct}%`;
        bar.append(fill);
        const detail = expired ? 'window reset' : `${Math.round(pct)}% used · ${100 - Math.round(pct)}% left`;
        row.append(el('span', 'u-lbl', w.label), el('span', 'u-pct', expired ? '—' : `${Math.round(w.usedPercent)}%`), bar, el('span', 'u-left', detail));
        const fc = forecastFor(meta.id, w, now);
        if (fc) {
          const f = el('span', 'u-fc', fc.text);
          f.dataset.level = fc.level;
          row.append(f);
        }
        sec.append(row);
      }
      box.append(sec);
    }
    if (!box.children.length) box.append(el('p', 'u-none', 'No usage data yet.'));
    return box;
  }

  // ===== shared wording ==========================================================
  /** One plain-language phrase for what an agent is doing, from agentNow(). */
  function phraseFor(now) {
    if (now.state === 'none') return 'No signal yet';
    if (now.state === 'waiting') return 'Needs you';
    const first = now.lines[0];
    if (first) {
      if (first.cls === 'think') return 'Thinking';
      const tool = first.label.split(' ')[0];
      if (tool === 'Bash') return 'Running a command';
      if (['Read', 'Grep', 'Glob'].includes(tool)) return 'Reading files';
      if (['Edit', 'Write', 'NotebookEdit'].includes(tool)) return 'Editing files';
      if (tool === 'subagent') return 'Running a subagent';
      return `Using ${tool}`;
    }
    return now.state === 'idle' ? 'Resting' : 'Working';
  }

  // ===== view: thread ============================================================
  // One conversation mixing every agent. Tools are folded into a chip ("4 tools · 38 s");
  // a rail on the right keeps the state of each agent. Only changed data rebuilds the DOM,
  // timers tick in place so text stays selectable.
  const thread = (() => {
    let root; let scroller; let railBox; let todayBox; let tickN = 0;
    const unfolded = new Set();
    const collapsedChildren = new Set();
    let itemGroup = new Map(); // feed item id -> id of the group that shows it
    let lastGroups = [];

    function buildGroups() {
      itemGroup = new Map();
      const merged = [];
      for (const a of store.values()) for (const it of a.feed) merged.push({ a, it });
      merged.sort((x, y) => x.it.ts - y.it.ts);
      const groups = [];
      const openBy = new Map(); // "agent|session[|subagent]" -> its current (not yet finished) chat
      for (const { a, it } of merged) {
        const k = `${a.meta.id}|${it.sk}`;
        let cur = openBy.get(k);
        if (!cur || cur.closed || it.type === 'prompt') {
          cur = { id: it.id, a, sk: it.sk, ts: it.ts, src: it.src, actor: it.actor, msgs: [], tools: [], asks: [], took: null, live: [], closed: false };
          groups.push(cur);
          openBy.set(k, cur);
          if (it.type === 'prompt') cur.prompt = it;
        }
        if (it.actor && (!cur.actor || cur.actor === 'subagent')) cur.actor = it.actor; // a specific kind beats the generic one
        itemGroup.set(it.id, cur.id);
        if (it.type === 'message') cur.msgs.push(it);
        else if (it.type === 'tool' && it.status !== 'pending') cur.tools.push(it);
        else if (it.type === 'ask') cur.asks.push(it);
        else if (it.type === 'turn') { cur.took = it.took; cur.closed = true; cur.subDone = !!it.sub; }
        else if (it.type === 'error') cur.failed = true;
      }
      const shown = groups.slice(-60);
      // Running work goes into the open chat of its own session or sub-agent, or starts a new one.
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
        const mine = [...shown].reverse().find((g) => g.a === a && g.sk === key);
        if (mine && !mine.closed) mine.live = lines;
        else shown.push({ id: `live-${a.meta.id}|${key}`, a, sk: key, ts: lines[0].since, actor: a.sessions.get(key)?.actor || null, msgs: [], tools: [], asks: [], took: null, live: lines, closed: false });
      }
      for (const g of shown) {
        g.session = g.a.sessions.get(g.sk);
        const lastCall = [...g.msgs].reverse().find((m) => m.model);
        g.model = lastCall?.model || g.session?.model;
        g.effort = lastCall ? lastCall.effort : g.session?.effort;
      }
      return shown;
    }

    function chip(text, cls) { return el('span', 'chip' + (cls ? ' ' + cls : ''), text); }

    function renderGroup(g) {
      const wrap = el('div', 'tg' + (g.actor ? '' : ' thread-root'));
      wrap.dataset.gid = g.id;
      wrap.style.setProperty('--hue', g.a.meta.hue);
      enterClass(wrap, 'g:' + g.id, 'enter');
      const head = el('div', 'th');
      const who = el('b');
      who.append(mascot(g.a.meta.id, g.actor ? 'sm' : 'md'), document.createTextNode(g.a.meta.label));
      head.append(who, el('span', 'tt', fmtHM(g.ts)));
      if (g.model) head.append(el('span', 'mdl', shortModel(g.model)), effortChip(g.effort));
      if (g.actor) {
        head.append(el('span', 'role', g.actor === 'subagent' ? 'subagent' : `subagent · ${g.actor}`));
        wrap.dataset.sub = '1';
      }
      if (g.src) head.append(el('span', 'via', SOURCE_NAME[g.src] || g.src));
      const body = el('div', 'tbody');
      if (g.prompt && g.prompt.text) body.append(promptNode(g.prompt));

      for (const m of g.msgs) {
        if (m.req) {
          body.append(requestNode(m));
        } else if (m.text) {
          const box = el('div', 'tmsg' + (m.sub ? ' sub' : ''));
          box.append(renderMarkdown(m.text));
          body.append(box);
        } else {
          body.append(el('div', 'tmsg hint', `${m.detail || 'text'} written (the source did not provide its text)`));
        }
      }
      for (const k of g.asks) {
        const ask = el('div', 'ask');
        ask.dataset.resolved = k.resolved ? '1' : '0';
        ask.append(document.createTextNode('Needs you: '), el('code', '', `${k.tool || ''} ${k.detail || ''}`.trim()));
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
        b.append(document.createTextNode(`${open ? '▾' : '▸'} ${g.tools.length} ${g.tools.length === 1 ? 'tool' : 'tools'} · ${fmtElapsed(ms)}`));
        // one dot per kind of tool used, so the colours tell what happened before unfolding
        for (const k of [...new Set(g.tools.map((t) => toolKind(t.tool)))]) {
          const d = el('i', 'kdot');
          d.dataset.k = k;
          b.append(d);
        }
        chips.append(b);
        if (failed) chips.append(chip(`${failed} failed`, 'bad'));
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
          tx.append(el('b', 'tn', t.tool || 'tool'), document.createTextNode(t.detail ? ' ' + t.detail : ''));
          r.append(el('span', 'ic', t.status === 'error' ? '✕' : '✓'), tx, el('span', 'dur', fmtDur(t.durationMs)));
          list.append(r);
        }
        body.append(list);
      }
      if (!body.children.length) body.append(el('div', 'tmsg hint', g.failed ? 'Something went wrong.' : 'Prompt sent.'));
      wrap.append(head, body);
      return wrap;
    }

    // Session ownership is explicit; ownership of a particular parent turn is not.
    // Keep root turns together rather than guessing a caller by timestamp or model.
    function renderTree(groups) {
      const buckets = new Map();
      for (const g of groups) {
        const s = g.session;
        const key = JSON.stringify([g.a.meta.id, s?.source, s?.sessionId]);
        if (!buckets.has(key)) buckets.set(key, { roots: [], children: new Map() });
        const bucket = buckets.get(key);
        if (!s?.isSub) bucket.roots.push(g);
        else {
          if (!bucket.children.has(g.sk)) bucket.children.set(g.sk, []);
          bucket.children.get(g.sk).push(g);
        }
      }
      const appendGroups = (target, list) => {
        for (const g of list) {
          target.append(renderGroup(g));
          if (g.closed) target.append(el('div', 'tturn', `${g.subDone ? 'subagent finished' : 'turn finished'}${g.took ? ' · ' + fmtElapsed(g.took) : ''}`));
        }
      };
      const nodes = [];
      for (const { roots, children } of buckets.values()) {
        const container = el('section', roots.length && children.size ? 'thread-session' : 'thread-entry');
        if (roots.length && children.size) container.append(el('h2', 'thread-label', `Session · ${roots[0].session.sessionId}`));
        appendGroups(container, roots);
        for (const [key, list] of children) {
          const s = list[0].session;
          const identified = !!s.actorId || s.source === 'gentle-shell';
          const identity = s.actorId || (identified ? s.sessionId : `unknown:${list[0].id}`);
          const child = el('details', 'thread-child');
          enterClass(child, 'c:' + key, 'spawn');
          child.dataset.identity = identity;
          child.open = !collapsedChildren.has(key);
          child.append(el('summary', '', `${s.actor || 'subagent'} · ${identity}${identified ? '' : ' · Identity unavailable'}${roots.length ? '' : ' · Parent not observed'}`));
          child.addEventListener('toggle', () => {
            if (child.open) collapsedChildren.delete(key); else collapsedChildren.add(key);
          });
          appendGroups(child, list);
          container.append(child);
        }
        nodes.push(container);
      }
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
      head.append(el('b', '', 'Today'));
      if (firstTs != null) {
        const d = new Date(firstTs);
        const sameDay = d.toDateString() === new Date().toDateString();
        head.append(el('span', 'td-since', `since ${sameDay ? '' : d.toLocaleDateString([], { weekday: 'short' }) + ' '}${fmtHM(firstTs)}`));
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
        box.append(el('p', 'td-none', 'Nothing yet. Totals appear as agents work.'));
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
        m(String(turns), turns === 1 ? 'turn' : 'turns'),
        m(work ? fmtElapsed(work) : '0s', 'working'),
        m(String(tools), tools === 1 ? 'tool' : 'tools'),
        m(String(failed), tools ? `failed · ${Math.round((failed / tools) * 100)}%` : 'failed', failed > 0),
      );
      box.append(metrics);
      if (per.length) {
        const total = per.reduce((s, p) => s + p.w, 0);
        const bar = el('div', 'td-split');
        const legend = el('div', 'td-legend');
        for (const p of per.sort((x, y) => y.w - x.w)) {
          const seg = el('i');
          seg.style.width = `${(p.w / total) * 100}%`;
          seg.style.setProperty('--hue', p.a.meta.hue);
          bar.append(seg);
          const lg = el('span', '', `${p.a.meta.label} ${fmtElapsed(p.w)}`);
          lg.style.setProperty('--hue', p.a.meta.hue);
          legend.append(lg);
        }
        box.append(bar, legend);
      }
      // time each model spent generating (exact for Gentle Shell, approximate for Claude Code)
      const byModel = {};
      for (const ag of store.values()) for (const [mdl, ms] of Object.entries(ag.stats.byModel)) byModel[mdl] = (byModel[mdl] || 0) + ms;
      const models = Object.entries(byModel).filter(([, ms]) => ms >= 1000).sort((x, y) => y[1] - x[1]);
      if (models.length) {
        const lg = el('div', 'td-legend models');
        lg.title = 'Time each model spent generating. Exact for Gentle Shell; approximate for Claude Code.';
        lg.append(el('b', 'td-lbl', 'Model time'));
        for (const [mdl, ms] of models) {
          const sp = el('span', '', `${shortModel(mdl)} ${fmtElapsed(ms)}`);
          sp.style.setProperty('--hue', modelHue(mdl));
          lg.append(sp);
        }
        box.append(lg);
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
            out.push({ kind: 'failed', rank: 1, a, id: it.id, ts: it.end || it.ts, label: `${it.tool || 'tool'} ${it.detail || ''}`.trim(), sub: it.durationMs ? `failed after ${fmtDur(it.durationMs)}` : 'failed' });
          } else if (it.type === 'error' && now - it.ts < 30 * 60000) {
            out.push({ kind: 'failed', rank: 1, a, id: it.id, ts: it.ts, label: 'Something went wrong', sub: 'error' });
          }
        }
        for (const p of a.perms) {
          out.push({ kind: 'wait', rank: 0, a, id: p.id, ts: p.ts, since: p.ts, label: `${p.tool || ''} ${p.detail || ''}`.trim(), sub: 'waiting for you' });
        }
        for (const l of agentNow(a).lines) {
          if (!l.cls && !l.sub && !/^subagent\b/.test(l.label) && now - l.since > 120000) {
            out.push({ kind: 'slow', rank: 2, a, id: null, ts: l.since, since: l.since, label: l.label, sub: 'still running' });
          }
        }
      }
      out.sort((x, y) => x.rank - y.rank || y.ts - x.ts);
      return out.slice(0, 8);
    }

    function attentionNode() {
      const items = attentionItems();
      const box = el('div', 'att');
      const h = el('h2', '', 'Attention');
      if (items.length) h.append(el('span', 'att-badge', String(items.length)));
      box.append(h);
      if (!items.length) {
        box.append(el('p', 'att-none', 'All clear. Nothing needs you right now.'));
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
      const target = lastGroups.find((g) => g.id === gid);
      if (target) collapsedChildren.delete(target.sk);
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
      if (!groups.length) nodes.push(el('p', 'tempty', 'Nothing yet. Start an agent and what it does will show up here.'));
      scroller.replaceChildren(...nodes);
      scroller.scrollTop = stick ? scroller.scrollHeight : keep;
      todayBox.replaceChildren(todayNode());
      drawRail();
    }

    function drawRail() {
      const rows = [el('h2', '', 'Agents')];
      for (const a of store.values()) {
        const now = agentNow(a);
        const r = el('div', 'ag ' + ({ active: 'on', waiting: 'wt', idle: 'rs', none: 'rs' })[now.state]);
        r.style.setProperty('--hue', a.meta.hue);
        const first = now.lines[0];
        const t = el('span', 'tm', first ? fmtElapsed(Date.now() - first.since) : (now.latest && now.state === 'idle' ? fmtAgo(now.latest.ts).replace(' ago', '') : ''));
        if (first) t.dataset.since = String(first.since);
        r.append(lamp(now.state, a.meta.hue), el('span', 'nm', a.meta.label), t, el('span', 'st', phraseFor(now)));
        rows.push(r);
      }
      rows.push(attentionNode());
      rows.push(el('h2', 'u-title', 'Limits'));
      rows.push(usageNode(true));
      railBox.replaceChildren(...rows);
    }

    return {
      mount(r) {
        root = el('div', 'thread');
        const main = el('div', 'tmain');
        todayBox = el('div', 'today-wrap');
        scroller = el('div', 'tscroll');
        railBox = el('aside', 'rail');
        main.append(todayBox, scroller);
        root.append(main, railBox);
        railBox.addEventListener('pointerdown', (e) => {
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
        todayBox.replaceChildren(todayNode()); // working time keeps counting
        tickN += 1;
        if (tickN % 30 === 0) drawRail(); // every ~15 s: "resets in", attention ages
      },
    };
  })();

  // ===== view: compact (the floating glass panel lives in its own window) =========
  const compact = (() => ({
    mount(r) {
      const p = el('p', 'col-empty', 'The floating panel is open. Use “Open full view” in it to come back.');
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
        const what = f.now.state === 'waiting' ? 'needs you' : (first ? first.label.replace(/^think.*/, 'thinking') : 'working');
        tx.append(el('b', '', SHORT[f.a.meta.id]), document.createTextNode(' ' + what));
        since = first ? first.since : null;
      } else {
        tx.append(el('span', 'dim', 'All quiet'));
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
        const sub = now.state === 'waiting' && first ? first.label.replace('waiting for you: ', 'Needs you · ') : phraseFor(now);
        const tm = el('span', 't', first ? fmtElapsed(Date.now() - first.since) : '');
        if (first) tm.dataset.since = String(first.since);
        r.append(lamp(now.state, a.meta.hue), el('span', 'n', a.meta.label), tm, el('span', 's', sub));
        panel.append(r);
      }
      const foot = el('div', 'g-foot');
      const open = el('button', 'g-link', 'Open full view');
      open.type = 'button';
      open.dataset.open = '1';
      foot.append(el('span', '', 'Always on top'), open);
      panel.append(foot);
      return panel;
    }

    function noteWaiting() {
      for (const a of store.values()) {
        const now = agentNow(a);
        if (now.state === 'waiting' && prev.get(a.meta.id) !== 'waiting') {
          const first = now.lines[0];
          toast = { title: `${SHORT[a.meta.id]} needs you`, body: first ? first.label.replace('waiting for you: ', '') : '' };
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
    views[name].mount($('view'));
  }

  function setTheme(t) {
    document.documentElement.dataset.theme = t;
    localStorage.setItem('theme', t);
    $('theme').textContent = t === 'dark' ? 'Light' : 'Dark';
  }

  function onLive(ev) {
    if (paused) { buffered.push(ev); return; }
    ingest(ev);
    schedule();
  }

  function resetAll() {
    for (const a of store.values()) {
      a.sessions.clear(); a.total = 0; a.feed = []; a.open.clear(); a.perms = []; a.stats = newStats();
    }
    seen.clear(); buffered = []; firstTs = null; usageHist.clear();
    views[current]?.mount($('view'));
  }

  async function initGlass() {
    document.body.dataset.view = 'glass';
    glass.mount($('view'));
    if (!tauri) return;
    await tauri.event.listen('agent-event', (e) => { ingest(e.payload); schedule(); });
    for (const ev of await tauri.core.invoke('get_recent')) ingest(ev);
    glass.prime();
    glass.update();
    setInterval(() => glass.tick(), 1000);
  }

  let usageOpen = false;
  function drawUsagePop() {
    const pop = $('usage-pop');
    pop.hidden = !usageOpen;
    $('usage').setAttribute('aria-expanded', String(usageOpen));
    if (usageOpen) pop.replaceChildren(el('h2', '', 'Usage & reported cost'), usageNode(false));
  }

  async function init() {
    if (isGlass) return initGlass();
    $('usage').addEventListener('click', () => { usageOpen = !usageOpen; drawUsagePop(); });
    document.addEventListener('pointerdown', (e) => {
      if (usageOpen && !e.target.closest('#usage-pop, #usage')) { usageOpen = false; drawUsagePop(); }
    });
    setInterval(() => { if (usageOpen) drawUsagePop(); }, 15000); // keep "resets in" fresh
    setTheme(localStorage.getItem('theme') || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'));
    $('theme').addEventListener('click', () => setTheme(document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark'));
    for (const b of document.querySelectorAll('#views button')) b.addEventListener('click', () => setView(b.dataset.view));

    $('pause').addEventListener('click', (e) => {
      paused = !paused;
      e.currentTarget.setAttribute('aria-pressed', String(paused));
      e.currentTarget.textContent = paused ? 'Resume' : 'Pause';
      if (!paused && buffered.length) { for (const ev of buffered) ingest(ev); buffered = []; schedule(); }
    });

    await setView(lastFull);

    if (!tauri) { $('collector').textContent = 'preview (no Tauri)'; return; }
    $('clear').addEventListener('click', async () => { await tauri.core.invoke('clear_events'); resetAll(); });
    $('collector').textContent = await tauri.core.invoke('collector_address');
    await tauri.event.listen('agent-event', (e) => onLive(e.payload));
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

    setInterval(() => views[current]?.tick(), 500); // elapsed timers, growing bars
  }

  init();
})();
