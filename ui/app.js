(() => {
  'use strict';

  // ===== constants ==============================================================
  const AGENTS = [
    { id: 'claude', label: 'Claude Code', hue: 'var(--claude)' },
    { id: 'codex', label: 'Codex', hue: 'var(--codex)' },
    { id: 'opencode', label: 'OpenCode', hue: 'var(--opencode)' },
    { id: 'agy', label: 'Antigravity', hue: 'var(--agy)' },
    { id: 'deepseek', label: 'DeepSeek', hue: 'var(--deepseek)' },
  ];
  // Agents whose usage is a subscription window (percent used). DeepSeek is prepaid: it has its own spend card.
  const QUOTA_AGENTS = AGENTS.filter((m) => m.id !== 'opencode' && m.id !== 'deepseek');
  const KIND_TEXT = {
    'session.start': 'inicio de sesión', 'session.end': 'fin de sesión', prompt: 'prompt enviado',
    'model.call': 'llamada al modelo', message: 'escribió', 'tool.start': 'inicio de herramienta', 'tool.end': 'fin de herramienta',
    'subagent.start': 'inicio de subagente', 'subagent.end': 'fin de subagente',
    'permission.request': 'permiso solicitado', 'turn.end': 'turno terminado', error: 'error',
  };
  const SOURCE_NAME = { 'gentle-shell': 'Gentle Shell' };
  const MAX_FEED = 300;
  // The verification receipt controller (ui/verify-receipt.js); null until it is created, or when the module/bridge is missing.
  let verifyReceipts = null;
  const STALE_MS = 15 * 60 * 1000; // a session silent this long is shown as idle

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
  /** A short, stable commit-like id (FNV-1a, 7 hex digits), so a turn reads like a line of `git log --oneline`. */
  const shortHash = (key) => {
    let h = 2166136261;
    for (const ch of String(key)) { h ^= ch.codePointAt(0); h = Math.imul(h, 16777619); }
    return (h >>> 0).toString(16).padStart(8, '0').slice(0, 7);
  };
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
    const n = String(name || '').toLowerCase().replace(/^.*:/, '');
    if (/^(bash|shell|powershell|cmd|exec|run|send_command)/.test(n)) return 'run';
    if (/^(read|view|grep|glob|find|ls|list_dir|search|websearch|webfetch|fetch|web_)/.test(n) || n.startsWith('codegraph')) return 'read';
    if (/^(edit|write|create|delete|remove|multiedit|notebookedit|apply_patch|patch|replace_file|multi_replace|str_replace)/.test(n)) return 'write';
    if (/^(task|subagent|agent|gentle_|invoke_subagent|define_subagent|manage_subagents)/.test(n)) return 'agent';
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

  /** Cells of a `| a | b |` row: an escaped `|` stays inside its cell. Null when the line is not a pipe row. */
  function tableCells(line) {
    const m = /^\s*\|(.*)\|\s*$/.exec(line);
    if (!m) return null;
    const cells = []; let cur = '';
    for (let k = 0; k < m[1].length; k += 1) {
      const ch = m[1][k];
      if (ch === '\\' && m[1][k + 1] === '|') { cur += '|'; k += 1; }
      else if (ch === '|') { cells.push(cur.trim()); cur = ''; }
      else cur += ch;
    }
    cells.push(cur.trim());
    return cells;
  }
  /** Column alignments of a separator row (`|:--|--:|`), or null if the line is not one. */
  function tableAligns(line) {
    const cells = tableCells(line);
    if (!cells || !cells.every((c) => /^:?-+:?$/.test(c))) return null;
    return cells.map((c) => (c.startsWith(':') && c.endsWith(':') ? 'center' : c.endsWith(':') ? 'right' : c.startsWith(':') ? 'left' : ''));
  }

  /** Paragraphs, headings, lists, quotes, tables and fenced code; inline code, bold and italics. */
  function renderMarkdown(text) {
    const rootNode = el('div', 'md');
    const lines = String(text).replace(/\r/g, '').split('\n');
    const bullet = /^\s*[-*•]\s+/;
    const numbered = /^\s*\d+[.)]\s+/;
    const special = (l) => /^```/.test(l) || /^#{1,4}\s/.test(l) || bullet.test(l) || numbered.test(l) || /^>\s?/.test(l);
    // A table is a pipe row followed by a separator row with the same number of columns.
    const tableAt = (j) => {
      const head = j + 1 < lines.length ? tableCells(lines[j]) : null;
      const aligns = head ? tableAligns(lines[j + 1]) : null;
      return aligns && aligns.length === head.length ? { head, aligns } : null;
    };
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      const table = tableAt(i);
      if (table) {
        const wrap = el('div', 'md-table-wrap');
        const grid = el('table', 'md-table');
        const cell = (tag, value, col) => {
          const c = el(tag);
          if (table.aligns[col]) c.dataset.align = table.aligns[col];
          renderInline(value, c);
          return c;
        };
        const headRow = el('tr');
        table.head.forEach((value, col) => headRow.append(cell('th', value, col)));
        const thead = el('thead'); thead.append(headRow);
        const tbody = el('tbody');
        i += 2;
        for (let cells = i < lines.length ? tableCells(lines[i]) : null; cells; cells = i < lines.length ? tableCells(lines[i]) : null) {
          const row = el('tr');
          table.head.forEach((_, col) => row.append(cell('td', cells[col] ?? '', col)));
          tbody.append(row);
          i += 1;
        }
        grid.append(thead, tbody);
        wrap.append(grid);
        rootNode.append(wrap);
      } else if (/^```/.test(line)) {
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
        while (i < lines.length && lines[i].trim() && (para.length === 0 || (!special(lines[i]) && !tableAt(i)))) { para.push(lines[i]); i += 1; }
        const p = el('p', 'md-p');
        renderInline(para.join('\n'), p);
        rootNode.append(p);
      }
    }
    return rootNode;
  }


  // Gentle Shell and Antigravity have actual child sessions: task/role metadata may arrive later
  // and is not session identity. Claude actors share their parent's session, so keep their actor isolation.
  const hasChildSessions = (src) => src === 'gentle-shell' || src === 'Antigravity CLI';
  const normId = (id) => String(id || '').replace(/^agent-/, '');
  const skey = (ev) => JSON.stringify([ev.source || '', ev.sessionId,
    hasChildSessions(ev.source) ? '' : ev.actorId ? normId(ev.actorId) : ev.actor ? `unknown:${ev.id}` : '']);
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
    const metadataOnly = hasChildSessions(ev.source) && ev.kind === 'session.start' && !ev.text && !!(ev.actorId || ev.parentSessionId);
    if (!existing || !metadataOnly) { s.state = nextState(ev.kind, s.state); s.ts = ev.ts; }
    if (metadataOnly && !s.model && ev.model) { s.model = ev.model; s.effort = ev.effort; }
    s.project = ev.project || s.project;
    s.sessionId = ev.sessionId; s.source = ev.source || '';
    s.actorId = ev.actorId ? (hasChildSessions(ev.source) ? ev.actorId : normId(ev.actorId)) : s.actorId;
    if (hasChildSessions(ev.source) && ev.parentSessionId) s.parentSessionId = ev.parentSessionId;
    if (ev.actor || ev.actorId) { s.isSub = true; s.actor = ev.actor || s.actor || 'subagent'; }
    // Claude reports effort on hook events (tools, stop), not on the transcript lines that carry the
    // model: remember the latest one seen for THIS session and apply it to its model calls.
    if (ev.effort && ev.kind !== 'model.call' && ev.kind !== 'message') s.hookEffort = ev.effort;
    const key = ev.callId || ev.id;
    // time the model spent generating: from "call started" to the first thing it produced
    if (s.gen && GEN_ENDERS.includes(ev.kind)) { addModelMs(a, s.gen.model, ev.ts - s.gen.t); s.gen = null; }
    switch (ev.kind) {
      case 'prompt':
        if (ev.model) { s.model = ev.model; s.effort = ev.effort || s.hookEffort; }
        s.running.clear(); s.generatingSince = ev.ts; s.turnStart = ev.ts;
        break;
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
        const sub = !hasChildSessions(ev.source) && a.sessions.get(skey({ ...ev, actorId: ev.callId }));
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
          if (ev.detail) {
            if (!last.details) last.details = last.detail ? [last.detail] : [];
            last.details.push(ev.detail);
            last.detail = ev.detail;
          }
          break;
        }
        pushItem(a, { type: 'message', ts: ev.ts, text: ev.text, detail: ev.detail, details: ev.detail ? [ev.detail] : [], sub: !!ev.actor, model: ev.model, effort: ev.effort || s.hookEffort, tool: ev.tool, req: isRequest, count: 1 });
        break;
      }
      case 'observation':
        pushItem(a, { type: 'observation', ts: ev.ts, text: ev.text, detail: ev.detail, source: ev.source });
        break;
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
          it.end = ev.ts; it.status = ev.status || 'ok'; it.durationMs = ev.durationMs;
          if (ev.detail) it.detail = ev.detail;
          it.rev++;
          a.open.delete(it.callId);
          // close the sub-agent's own chat, if it produced one
          if (ev.kind === 'subagent.end' && !hasChildSessions(ev.source)) {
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
      case 'error':
        pushItem(a, { type: 'error', ts: ev.ts });
        if (ev.source === 'Antigravity CLI' && ev.detail?.startsWith('GENERIC ERROR')) {
          pushItem(a, { type: 'observation', ts: ev.ts, text: ev.text, detail: ev.detail, source: ev.source });
        }
        break;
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
    // A receipt is the verdict of a turn: any work after it (live or from the history) makes it an earlier turn's.
    if (verifyReceipts) verifyReceipts.onActivity(ev);
    const a = store.get(ev.agent);
    if (!a) return;
    if (ev.agent === 'deepseek' && ev.kind === 'model.call' && ev.status !== 'pending') deepseek.touch();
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

  function lamp(state, hue) {
    const l = el('span', 'lamp');
    l.dataset.state = state;
    l.style.setProperty('--hue', hue);
    return l;
  }

  // ===== sessions as cards (Thread) ========================
  // One card per session: what was sent, what the agent answered, its sub-agents and the files
  // it touched. Turns ("groups") stay the unit of the feed; sessions ("buckets") group them.
  const MAX_CARDS = 40;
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
      if (it.type === 'message' || it.type === 'observation') {
        cur.msgs.push(it);
        if (it.req && it.tool) cur.touched.push(it);
      }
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
      if (hasChildSessions(g.session?.source)) g.actor = g.session.actor || g.actor;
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
    // Gentle Shell and Antigravity sessions can use different model providers or child session files.
    // Only source + actual session ID joins their lineage; Claude actors retain their existing same-provider/session grouping.
    const bucketKey = (source, sid, agent) => JSON.stringify([hasChildSessions(source) ? '' : agent, source, sid]);
    for (const g of groups) {
      const s = g.session;
      const key = bucketKey(s?.source, s?.sessionId, g.a.meta.id);
      if (!buckets.has(key)) buckets.set(key, { key, a: g.a, session: s, roots: [], children: new Map(), nested: [] });
      const b = buckets.get(key);
      if (hasChildSessions(s?.source) || !s?.isSub) b.roots.push(g);
      else {
        if (!b.children.has(g.sk)) b.children.set(g.sk, []);
        b.children.get(g.sk).push(g);
      }
    }
    for (const b of buckets.values()) {
      const s = b.session;
      if (hasChildSessions(s?.source) && s.parentSessionId) b.parent = buckets.get(bucketKey(s.source, s.parentSessionId));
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
   *  bottom without moving the reader's view (a working card never jumps). */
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
    const isSub = hasChildSessions(b.session?.source) && !!(b.session.isSub || b.session.parentSessionId);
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

  /** What a sub-agent has done so far, from observed events only: "2 herramientas · 1 turno · 1 fallida · 1 en curso". */
  function subProgress(c) {
    const tools = c.own.reduce((n, g) => n + g.tools.length, 0);
    const failed = c.own.reduce((n, g) => n + g.tools.filter((t) => t.status === 'error').length, 0);
    const running = c.own.reduce((n, g) => n + g.live.filter((l) => !l.cls).length, 0);
    const turns = c.own.length;
    return [
      tools && `${tools} ${plural(tools, 'herramienta', 'herramientas')}`,
      turns && `${turns} ${plural(turns, 'turno', 'turnos')}`,
      failed && `${failed} ${plural(failed, 'fallida', 'fallidas')}`,
      running && `${running} en curso`,
    ].filter(Boolean).join(' · ');
  }

  /** Identity notes of a sub-agent card: what is not known is said, never guessed. */
  function childNote(c) {
    const identified = !!c.s?.actorId || hasChildSessions(c.s?.source);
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
    // and Antigravity sub-agents are sessions of their own, so the session id alone scopes them.
    actorId: c.isSub && !hasChildSessions(c.source || c.s?.source) ? (c.s?.actorId ?? null) : null,
    state, finished: state !== 'active' && state !== 'waiting' && !!c.own[c.own.length - 1]?.closed,
  });

  function zone(cls, label) {
    const z = el('div', 'sc-zone ' + cls);
    z.append(el('div', 'sc-label', label));
    return z;
  }

  /**
   * One earlier turn as its own disclosure, so turns open one at a time. The summary reads like a log line:
   * `#2 14:02 prompt… · 3 herramientas`, with the last reply under it. `body(details)` fills the turn.
   */
  function turnDisclosure(g, n, openSet, body) {
    const d = el('details', 'sc-turn');
    d.dataset.turn = g.id;
    d.open = openSet.has(g.id);
    d.addEventListener('toggle', () => { if (d.open) openSet.add(g.id); else openSet.delete(g.id); });
    const sum = el('summary', 'sc-turn-sum');
    const line = el('span', 'sc-turn-line');
    line.append(el('span', 'sc-turn-n', `#${n}`), el('span', 'sc-turn-t', fmtHM(g.ts)),
      el('span', 'sc-turn-p', g.prompt?.text ? promptPreview(g.prompt.text, 90) : 'sin prompt observado'));
    const meta = [];
    if (g.tools.length) meta.push(`${g.tools.length} ${plural(g.tools.length, 'herramienta', 'herramientas')}`);
    if (g.tools.some((t) => t.status === 'error') || g.failed) meta.push('falló');
    if (meta.length) line.append(el('span', 'sc-turn-m', meta.join(' · ')));
    sum.append(line);
    const reply = [...g.msgs].reverse().find((m) => m.type === 'message' && m.text && !m.req)?.text;
    if (reply) sum.append(el('span', 'sc-turn-r', promptPreview(reply, 120)));
    d.append(sum);
    body(d);
    return d;
  }

  // A sub-agent opens to one section at a time: tabs over its zones, in a bounded box that scrolls on its own.
  const subTabChoice = new Map(); // sub-agent card key -> zone class of the chosen tab (survives redraws)
  const SUB_TABS = [['sc-resp', 'Respuesta'], ['sc-sent', 'Enviado'], ['sc-subs', 'Subagentes'], ['sc-files', 'Archivos']];
  const hasCls = (n, c) => String(n.className || '').split(' ').includes(c);
  function subTabs(target, c) {
    const zones = [...target.children].filter((n) => hasCls(n, 'sc-zone'));
    const tabs = SUB_TABS.map(([cls, label]) => [cls, label, zones.find((z) => hasCls(z, cls))]).filter((t) => t[2]);
    if (tabs.length < 2) return;
    const counts = { 'sc-sent': c.own.length, 'sc-subs': c.subs.length, 'sc-files': touchedFiles(c.own, c.subs).write.length };
    let chosen = subTabChoice.get(c.key);
    if (!tabs.some((t) => t[0] === chosen)) chosen = 'sc-resp';
    const bar = el('div', 'sc-tabs');
    bar.setAttribute('role', 'tablist');
    bar.setAttribute('aria-label', 'Secciones del subagente');
    const box = el('div', 'sc-tabbox');
    const buttons = [];
    const show = (cls, focus) => {
      subTabChoice.set(c.key, cls);
      for (const [k, , z] of tabs) z.hidden = k !== cls;
      for (const b of buttons) {
        const on = b.dataset.tab === cls;
        b.setAttribute('aria-selected', String(on));
        b.tabIndex = on ? 0 : -1;
        if (on && focus) b.focus?.({ preventScroll: true });
      }
    };
    for (const [cls, label, z] of tabs) {
      const b = el('button', 'sc-tab');
      b.type = 'button';
      b.dataset.tab = cls;
      b.setAttribute('role', 'tab');
      b.append(document.createTextNode(label));
      if (counts[cls] !== undefined) b.append(el('span', 'sc-tab-n', String(counts[cls])));
      b.addEventListener('click', () => show(cls, false));
      b.addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        e.preventDefault?.();
        const i = tabs.findIndex((t) => t[0] === cls);
        show(tabs[(i + (e.key === 'ArrowRight' ? 1 : tabs.length - 1)) % tabs.length][0], true);
      });
      buttons.push(b);
      bar.append(b);
      z.setAttribute('role', 'tabpanel');
    }
    target.insertBefore(bar, zones[0]);
    target.insertBefore(box, zones[0]);
    box.append(...tabs.map((t) => t[2]), ...zones.filter((z) => !tabs.some((t) => t[2] === z)));
    show(chosen, false);
  }

  // Only details the source reported for write/read tools, and only when they look like a path.
  const looksLikePath = (d) => d.length > 0 && d.length < 400 && !/^Tool request:/i.test(d) && !/^\w+:\/\//.test(d)
    && !/[\r\n*?"<>|]/.test(d.replace(/^[A-Za-z]:/, '')) && (/[\\/]/.test(d) || /^[^\s\\/]+\.[A-Za-z0-9]{1,10}$/.test(d));
  function parseFileDetail(raw) {
    const s = String(raw || '').trim();
    if (!s || /^Tool request:/i.test(s)) return null;
    const m = s.match(/^(.*?)\s+\((\+\d+(?:\/-\d+)?|-\d+)\)$/);
    const path = (m ? m[1] : s).trim();
    const delta = m ? m[2] : '';
    return looksLikePath(path) ? { path, delta } : null;
  }
  function touchedFiles(groups, subs = []) {
    const write = new Map(); const read = new Map();
    const record = (t, actorLabel) => {
      const kind = toolKind(t.tool);
      if (kind !== 'write' && kind !== 'read') return;
      const details = Array.isArray(t.details) && t.details.length ? t.details : [t.detail];
      const map = kind === 'write' ? write : read;
      const cleanTool = String(t.tool || '').replace(/^.*:/, '');
      for (const raw of details) {
        const parsed = parseFileDetail(raw);
        if (!parsed) continue;
        let entry = map.get(parsed.path);
        if (!entry) {
          entry = { path: parsed.path, count: 0, tools: new Set(), added: 0, removed: 0, hasDelta: false, hasRemoved: false, actors: new Set() };
          map.set(parsed.path, entry);
        }
        entry.count += 1;
        if (cleanTool) entry.tools.add(cleanTool);
        if (actorLabel) entry.actors.add(actorLabel);
        if (parsed.delta) {
          const dm = parsed.delta.match(/^(?:\+(\d+))?(?:\/?-(\d+))?$/);
          if (dm && (dm[1] || dm[2])) {
            entry.hasDelta = true;
            if (dm[1]) entry.added += Number(dm[1]);
            if (dm[2]) { entry.removed += Number(dm[2]); entry.hasRemoved = true; }
          }
        }
      }
    };
    for (const g of groups || []) for (const t of g.touched || []) record(t, '');
    const walkSubs = (list) => {
      for (const sub of list || []) {
        const label = subName(sub.s?.actor || sub.own?.[0]?.actor || 'subagent');
        for (const g of sub.own || []) for (const t of g.touched || []) record(t, label);
        if (sub.subs?.length) walkSubs(sub.subs);
      }
    };
    walkSubs(subs);
    for (const p of write.keys()) read.delete(p);
    const finalize = (entry) => {
      const delta = entry.hasDelta
        ? (entry.hasRemoved ? `+${entry.added}/-${entry.removed}` : `+${entry.added}`)
        : '';
      const toolStr = [...entry.tools].slice(0, 2).join('/');
      const parts = [];
      if (toolStr) parts.push(entry.count > 1 ? `${toolStr} ×${entry.count}` : toolStr);
      else if (entry.count > 1) parts.push(`×${entry.count}`);
      if (delta) parts.push(delta);
      const sub = [...entry.actors].join(', ');
      if (sub) parts.push(`⎇ ${sub}`);
      return { path: entry.path, ops: parts.join(' · '), delta, sub, count: entry.count, added: entry.added, removed: entry.removed };
    };
    return { write: [...write.values()].map(finalize), read: [...read.values()].map(finalize) };
  }
  /** `git diff --stat` bar: 8 cells, `+` for what was added, `-` for what was removed. Decorative; the numbers are in the chip. */
  function diffStat(added, removed) {
    const w = 8, a = Number(added) || 0, d = Number(removed) || 0, t = a + d;
    if (!t) return null;
    const plus = !a ? 0 : !d ? w : Math.min(w - 1, Math.max(1, Math.round((a / t) * w)));
    // No text of its own (a file's text is its path); CSS draws both halves from the data attributes.
    const bar = el('span', 'sc-stat');
    bar.setAttribute('aria-hidden', 'true');
    bar.dataset.pl = '+'.repeat(plus);
    bar.dataset.mn = '-'.repeat(w - plus);
    return bar;
  }
  function fileList(items, kind, project) {
    const list = el('ul', 'sc-filelist');
    for (const item of items) {
      const p = typeof item === 'string' ? item : item.path;
      // A written file with a known project can show its diff; the path itself is the button.
      const canOpen = kind === 'write' && !!project && !!diffView;
      const li = el('li', 'sc-file', canOpen ? '' : p);
      if (canOpen) {
        const open = el('button', 'sc-file-open', p);
        open.type = 'button';
        open.setAttribute('aria-label', `Ver cambios de ${p}`);
        open.addEventListener('click', () => diffView.open({ project, path: p, opener: open }));
        li.append(open);
      }
      li.dataset.k = kind;
      if (item && typeof item === 'object') {
        if (item.ops) li.dataset.ops = item.ops;
        if (item.delta) li.dataset.delta = item.delta;
        if (item.sub) li.dataset.sub = item.sub;
        li.title = item.ops ? `${p} (${item.ops})` : p;
        const stat = item.delta ? diffStat(item.added, item.removed) : null;
        if (stat) li.append(stat);
      } else {
        li.title = p;
      }
      list.append(li);
    }
    return list;
  }
  function filesZone(groups, subs = [], project = '') {
    const { write, read } = touchedFiles(groups, subs);
    const z = zone('sc-files', 'Archivos');
    z.append(write.length ? fileList(write, 'write', project) : el('p', 'sc-none', 'No se observaron cambios en archivos'));
    if (read.length) z.append(el('div', 'sc-sublabel', 'Leídos'), fileList(read, 'read'));
    return z;
  }

  // ---- C3: card actions. Later features (Ask, Terminal) add buttons to card headers through this.
  const minimizedCards = new Set(); // presentation only
  const minimizeButtons = new Map();
  const cardMinimizeChoices = new Set();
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
  // Agents hidden or deleted through the backend (hide_agent, delete_agent; AETHER's chat sets the same flags). Unlike
  // "Quitar", the flag is stored by Radar and every view drops the agent: after a change the sessions are read again.
  // Delete forgets only what Radar stored about it; no file of another tool and no process is touched.
  const hiddenAgents = (() => {
    let list = [], open = false, asking = null;
    const invoke = (name, args) => tauri.core.invoke(name, args);
    async function refresh() {
      try {
        const recent = await invoke('get_recent');
        resetAll();
        for (const ev of Array.isArray(recent) ? recent : []) ingest(ev);
      } catch (e) { /* keep what is shown */ }
      try {
        const rows = await invoke('list_hidden_agents');
        list = (Array.isArray(rows) ? rows : []).filter((x) => x && typeof x.sessionId === 'string');
      } catch (e) { list = []; }
      if (!list.length) open = false;
      schedule();
    }
    async function change(command, sessionId) {
      asking = null;
      try { await invoke(command, { sessionId }); } catch (e) { console.error(e); }
      await refresh();
    }
    function confirmRow(sessionId) {
      const row = el('div', 'term-confirm');
      row.setAttribute('role', 'group');
      const yes = el('button', 'btn term-confirm-yes', 'Borrar'), no = el('button', 'btn term-confirm-no', 'Conservar');
      yes.type = 'button'; no.type = 'button';
      yes.addEventListener('click', () => change('delete_agent', sessionId));
      no.addEventListener('click', () => { asking = null; schedule(); });
      row.append(el('span', 'term-confirm-text', '¿Borrar este agente? Radar olvidará lo que guardó de él (registros, resúmenes y recibos) y dejará de mostrarlo. No borra archivos de otras herramientas ni detiene su proceso.'), yes, no);
      return row;
    }
    function note() {
      const box = el('div', 'tdismissed tdismissed-hidden');
      const toggle = el('button', 'btn tdismissed-restore', `Ocultos (${list.length})`);
      toggle.type = 'button';
      toggle.setAttribute('aria-expanded', String(open));
      toggle.addEventListener('click', () => { open = !open; schedule(); });
      box.append(toggle);
      if (open) {
        const rows = el('ul', 'tdismissed-list');
        for (const h of list) {
          const li = el('li', 'tdismissed-row');
          const name = el('span', '', `${String(h.sessionId).slice(0, 24)} · ${h.deleted ? 'borrado' : 'oculto'}`);
          name.title = String(h.sessionId);
          li.append(name);
          if (!h.deleted) {
            const show = el('button', 'btn tdismissed-show', 'Mostrar');
            show.type = 'button';
            show.addEventListener('click', () => change('unhide_agent', h.sessionId));
            li.append(show);
          }
          rows.append(li);
        }
        box.append(rows);
      }
      return box;
    }
    return {
      refresh, note, confirmRow,
      count: () => list.length,
      asking: (sessionId) => asking === sessionId,
      hide: (sessionId) => change('hide_agent', sessionId),
      ask: (sessionId) => { asking = sessionId; schedule(); },
    };
  })();
  const seenCards = new Map();
  function actionsRow(info) {
    if (info.sessionId && !info.isSub && hiddenAgents.asking(info.sessionId)) {
      const asked = el('div', 'sc-actions');
      asked.append(hiddenAgents.confirmRow(info.sessionId));
      return asked;
    }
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
  function cardHead(c, refs) {
    const head = el('div', 'sc-head');
    sourceIdentity(head, c.source, c.a.meta.hue);
    const who = el('b', 'sc-who');
    const proj = baseName(c.s?.project);
    const label = c.source === 'gentle-shell' ? 'GENTLE AI' : c.a.meta.label;
    who.append(mascot(c.a.meta.id, 'md', c.source), document.createTextNode(label));
    if (c.sessionId) who.title = `Sesión ${c.sessionId}`;
    head.append(who);
    if (proj) { const p = el('span', 'sc-proj', proj); p.title = c.s.project; head.append(p); }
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
    if (!c.isSub) {
      const minimized = minimizedCards.has(c.key);
      const button = el('button', 'sc-act sc-minimize', minimized ? 'Restaurar' : 'Minimizar');
      button.type = 'button';
      button.dataset.minimizeKey = c.key;
      minimizeButtons.set(c.key, button);
      button.setAttribute('aria-expanded', String(!minimized));
      button.addEventListener('click', () => {
        cardMinimizeChoices.add(c.key);
        if (minimizedCards.has(c.key)) minimizedCards.delete(c.key); else minimizedCards.add(c.key);
        schedule();
      });
      head.append(button);
    }
    return head;
  }
  /** The index of the latest assistant message of a turn: earlier ones fold away in the card. */
  function latestSplit(msgs) {
    let i = msgs.length - 1;
    while (i > 0 && msgs[i].req) i -= 1;
    return Math.max(0, i);
  }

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

  // ===== DeepSeek: prepaid by API key, so the card shows money and tokens of today, not a quota =====
  // The backend sums the Gentle Shell session files since the local midnight we pass; the cache saving is
  // cacheRead / (input + cacheRead), reported by the backend as null when no prompt token was seen.
  const deepseek = (() => {
    let spend = null; let balance = null; let timer = null; let own = null;
    const num = (v) => typeof v === 'number' && Number.isFinite(v) && v >= 0;
    const valid = (s) => !!s && typeof s === 'object' && num(s.calls) && num(s.costUsd) && num(s.input) && num(s.output);
    const usd = (n) => `$${n === 0 || n >= 0.01 ? n.toFixed(2) : n.toFixed(4)}`;
    const tok = (n) => (n < 1000 ? String(n) : n < 1e6 ? `${(n / 1000).toFixed(1)}k` : `${(n / 1e6).toFixed(2)}M`);
    const WHY = { unauthorized: 'clave rechazada', network: 'sin conexión', rate_limited: 'demasiadas consultas', unexpected: 'respuesta inesperada', store: 'credenciales no disponibles' };
    const validBalance = (b) => !!b && typeof b === 'object' && (b.state === 'noKey'
      || (b.state === 'ok' && num(b.total) && typeof b.currency === 'string' && /^[A-Z]{1,8}$/.test(b.currency))
      || (b.state === 'error' && typeof b.reason === 'string'));
    const money = (b) => (b.currency === 'USD' ? usd(b.total) : `${b.total.toFixed(2)} ${b.currency}`);
    const hasSpend = () => !!spend && spend.calls > 0;
    // What AETHER's own turns spent: absent on an older backend, and ignored when malformed.
    const validOwn = (a) => !!a && typeof a === 'object' && num(a.calls) && num(a.estUsd);
    const hasOwn = () => !!own && own.calls > 0;
    const midnight = () => { const d = new Date(Date.now()); d.setHours(0, 0, 0, 0); return d.getTime(); };
    async function reload() {
      timer = null;
      if (!tauri) return;
      try {
        const next = await tauri.core.invoke('get_deepseek_usage', { sinceMs: midnight() });
        spend = valid(next) ? next : null;
        own = spend && validOwn(next.aether) ? next.aether : null;
      } catch (e) { /* older backend: no DeepSeek reader */ }
      try {
        const b = await tauri.core.invoke('get_deepseek_balance', { refresh: false });
        balance = validBalance(b) ? b : null;
      } catch (e) { /* older backend: no balance */ }
      drawUsagePop(); schedule();
    }
    return {
      reload,
      /** A DeepSeek call finished: refresh soon, once for a burst. */
      touch() { if (!timer) timer = setTimeout(reload, 1500); },
      /** The card exists once there is spend today, or a balance (good or failing) to show. */
      has: () => hasSpend() || hasOwn() || (!!balance && balance.state !== 'noKey'),
      /** Label/value pairs of the compact card. What is not known is said in the same grid, never hidden. */
      lines() {
        const rows = [];
        if (hasSpend()) rows.push(['Gasto hoy', usd(spend.costUsd)]);
        const left = this.balanceText();
        if (left) rows.push(['Saldo', left]);
        else if (hasSpend() || hasOwn()) rows.push(['Saldo', 'Conecta tu clave en Ajustes de AETHER']);
        if (hasOwn()) rows.push(['AETHER', `≤ $${own.estUsd.toFixed(own.estUsd < 1 ? 4 : 2)} · ${own.calls} resp.`]);
        if (hasSpend()) rows.push(['Tokens', `${tok(spend.input)}↑ ${tok(spend.output)}↓${num(spend.cacheHitPercent) ? ` · caché ${Math.round(spend.cacheHitPercent)}%` : ''}`]);
        return rows;
      },
      /** The balance as one short phrase, or '' when there is nothing to say yet. */
      balanceText() {
        if (balance && balance.state === 'ok') return balance.available ? money(balance) : 'sin saldo';
        if (balance && balance.state === 'error') return WHY[balance.reason] || WHY.unexpected;
        return '';
      },
      /** What the AETHER header strip shows: today's spend and what is left. */
      strip() { return { spend: hasSpend() ? usd(spend.costUsd) : '', balance: this.balanceText() }; },
      title: () => (spend ? `${spend.calls} respuestas desde las 00:00 · costo informado por DeepSeek en cada respuesta` : ''),
    };
  })();
  function deepseekCard() {
    if (!deepseek.has()) return null;
    const meta = AGENTS.find((m) => m.id === 'deepseek');
    const sec = el('div', 'u-agent u-ds');
    sec.dataset.key = meta.id;
    sec.style.setProperty('--hue', meta.hue);
    sec.title = deepseek.title();
    const head = el('div', 'u-head');
    head.append(el('b', '', meta.label));
    sec.append(head);
    const grid = el('div', 'u-ds-grid');
    for (const [label, value] of deepseek.lines()) grid.append(el('span', 'u-ds-k', label), el('span', 'u-ds-v', value));
    sec.append(grid);
    return sec;
  }

  /** Named reason the OAuth usage poll has no reading ('' when it is fine or never ran). */
  function claudeOauthHint() {
    const o = claudeUsageStatus.oauth;
    if (!o || o.state === 'ok') return '';
    switch (o.state) {
      case 'tokenExpired': return 'Token caducado: abre Claude Code para renovarlo';
      case 'noCredentials': return 'Sin acceso OAuth: no hay credenciales de Claude Code';
      case 'noOauthToken': return 'Sin acceso OAuth: la cuenta no usa token OAuth';
      case 'credentialsInvalid': return 'Sin acceso OAuth: credenciales de Claude Code ilegibles';
      case 'unauthorized': return 'Sin acceso OAuth: Anthropic rechazó el token; abre Claude Code';
      case 'rateLimited': return o.retryInMins ? `Límite de consultas, reintento en ${o.retryInMins} min` : 'Límite de consultas, se reintentará';
      case 'network': return 'Sin conexión con el endpoint de uso; se reintenta';
      case 'parseError': return 'Respuesta de uso ilegible; se reintenta';
      default: return '';
    }
  }

  /** The compact meters in the right column; Claude and Codex stay visible even while waiting. */
  function usageCards() {
    const box = el('div', 'usage usage-top');
    const now = Date.now();
    if (SHOW_OPENCODE_USAGE) box.append(opencodeUsageNode());
    for (const meta of QUOTA_AGENTS) {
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
      if (has && u.source) sec.title = `Fuente: ${u.source}`;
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
            ? (claudeOauthHint() || 'Esperando la línea de estado')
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
    const ds = deepseekCard();
    if (ds) box.append(ds);
    if (!box.children.length) box.append(el('p', 'u-none', 'Aún no hay datos de uso.'));
    return box;
  }

  /** The same subscription limits as the Thread rail, laid out in one horizontal line for the AETHER header. */
  /** A window as the strip writes it: "5h", "Sem" for the week, otherwise the usual label. */
  function stripLabel(w) {
    if (w.windowMins === 10080) return 'Sem';
    return winLabel(w);
  }
  const STRIP_NAME = { claude: 'Claude' };
  function usageStrip() {
    const box = el('div', 'ae-usage');
    box.setAttribute('aria-label', 'Límites de uso de las suscripciones');
    const now = Date.now();
    for (const meta of QUOTA_AGENTS) {
      const u = usage.get(meta.id);
      const has = !!(u && u.windows && u.windows.length);
      if (!has && meta.id !== 'claude' && meta.id !== 'codex') continue;
      const sec = el('div', 'aeu-agent');
      sec.dataset.key = meta.id;
      sec.style.setProperty('--hue', meta.hue);
      sec.append(el('b', 'aeu-name', STRIP_NAME[meta.id] || meta.label));
      if (u && u.source) sec.title = `Fuente: ${u.source}`;
      if (!has) {
        const waiting = meta.id === 'claude' && claudeUsageStatus.state === 'connectedWithoutLimits' ? 'sin límites informados' : 'esperando…';
        sec.append(el('span', 'aeu-none', waiting));
      } else {
        for (const w of u.windows) {
          const expired = w.resetsAt != null && w.resetsAt <= now;
          const pct = expired ? 0 : Math.max(0, Math.min(100, w.usedPercent));
          const fc = forecastFor(meta.id, w, now);
          const win = el('span', 'aeu-win');
          win.dataset.level = pct >= 90 ? 'high' : pct >= 70 ? 'mid' : 'ok';
          const bar = el('span', 'aeu-bar'); const fill = el('i'); fill.style.width = `${pct}%`; bar.append(fill);
          const reset = w.resetsAt && w.resetsAt > now ? fmtIn(w.resetsAt - now) : '';
          win.append(el('span', 'aeu-lbl', stripLabel(w)), bar, el('span', 'aeu-pct', expired ? '—' : `${Math.round(w.usedPercent)}%`));
          if (fc && fc.level === 'high') win.append(el('span', 'aeu-warn', '!'));
          win.title = `${meta.label} · ${w.label} · ${expired ? 'ventana reiniciada' : `${Math.round(pct)}% usado · ${100 - Math.round(pct)}% restante`}${reset ? ` · reinicia en ${reset}` : ''}${fc ? ` · ${fc.text}` : ''}`;
          sec.append(win);
        }
      }
      box.append(sec);
    }
    if (deepseek.has()) {
      const sec = el('div', 'aeu-agent');
      sec.dataset.key = 'deepseek';
      sec.style.setProperty('--hue', 'var(--deepseek)');
      sec.title = deepseek.title();
      sec.append(el('b', 'aeu-name', 'DeepSeek'));
      const { spend: today, balance: left } = deepseek.strip();
      const pair = (k, v) => { const kv = el('span', 'aeu-kv'); kv.append(el('span', 'aeu-k', k), el('span', 'aeu-v', v)); return kv; };
      if (today) sec.append(pair('Hoy', today));
      if (today && left) sec.append(el('span', 'aeu-sep', '|'));
      if (left) sec.append(pair('Saldo', left));
      box.append(sec);
    }
    if (!box.children.length) box.append(el('span', 'aeu-none', 'Aún no hay datos de uso.'));
    return box;
  }

  /** One meter per window; `compact` drops the agent heading (used inside the Thread rail). */
  function usageNode(compact) {
    const box = el('div', 'usage');
    const now = Date.now();
    if (SHOW_OPENCODE_USAGE) box.append(opencodeUsageNode());
    for (const meta of QUOTA_AGENTS) {
      const u = usage.get(meta.id);
      if (compact && !u && meta.id !== 'claude') continue;
      const sec = el('div', 'u-agent');
      sec.style.setProperty('--hue', meta.hue);
      const head = el('div', 'u-head');
      head.append(el('b', '', meta.label), el('span', 'u-plan', u && u.plan ? u.plan : ''));
      if (u && u.source) sec.title = `Fuente: ${u.source}`;
      sec.append(head);
      if (meta.id === 'claude') {
        const state = claudeUsageStatus.state;
        const text = state === 'waitingForStatusline'
          ? (claudeOauthHint() || 'Esperando la línea de estado de Claude Code. Consulta el README para configurarla; Radar debe estar abierto cuando la envíe.')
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
    const ds = deepseekCard();
    if (ds) box.append(ds);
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
    const openToolLogs = new Set(); // tool item ids whose full command is shown in its scrollable block
    const hubChoice = new Map(); // project key -> card key the reader picked in that project's hub
    const TOOL_DETAIL_INLINE = 72; // longer commands get a "Ver completo" button
    const childOpen = new Map(); // sub-agent card key -> open, once the reader toggled it
    const openHistory = new Set(); // card keys whose earlier turns are expanded
    const openMore = new Set(); // turn ids whose earlier messages are expanded
    const openTurn = new Set(); // earlier turn ids opened one by one
    let itemGroup = new Map(); // feed item id -> id of the group that shows it
    let groupOpeners = new Map(); // turn id -> disclosures to open so it can be seen
    let cardHeads = [];
    let lastGroups = [];
    let updateThreadEdges = () => {}; let updateRailEdges = () => {};
    const messageNodes = new Map();
    const seenMessages = new Set();
    const childNodes = new Map();
    const disclosureChoices = new Map();
    const densityGroups = new Set();
    const densityCards = new Set();
    const densityPrompts = new Set();
    let density = null; // null: compact sections, without hiding whole sessions

    function rememberDisclosure(node, key, defaultOpen = false) {
      node.open = disclosureChoices.has(key) ? disclosureChoices.get(key) : density === 'expand' || (density === null && defaultOpen);
      node.addEventListener('toggle', () => {
        if (node.isConnected === false) return;
        disclosureChoices.set(key, node.open);
      });
      return node;
    }

    function compactZone(node, key, preview) {
      const section = rememberDisclosure(el('details', node.className), key, hasCls(node, 'sc-resp'));
      const label = node.children[0];
      const summary = el('summary', 'sc-section-summary');
      summary.append(label, el('span', 'sc-section-preview', preview));
      section.append(summary, ...node.children);
      return section;
    }

    function setDensity(next) {
      density = next;
      disclosureChoices.clear();
      childOpen.clear(); openHistory.clear(); openMore.clear(); openTurn.clear(); unfolded.clear();
      minimizedCards.clear(); cardMinimizeChoices.clear();
      for (const node of messageNodes.values()) node.open = next === 'expand';
      for (const a of store.values()) for (const item of a.feed) if (item.type === 'prompt') item.open = next === 'expand';
      for (const g of lastGroups) if (next === 'expand') {
        unfolded.add(g.id); openMore.add(g.id); openTurn.add(g.id);
      }
      if (next === 'expand') {
        const expandHistory = c => { openHistory.add(c.key); c.subs.forEach(expandHistory); };
        sessionBuckets(lastGroups).tops.map(sessionCard).forEach(expandHistory);
      }
      draw();
    }

    function buildGroups() {
      const built = feedGroups();
      itemGroup = built.itemGroup;
      return built.groups;
    }

    function chip(text, cls) { return el('span', 'chip' + (cls ? ' ' + cls : ''), text); }

    function messageNode(m) {
      if (m.type === 'observation') {
        const box = el('div', 'tmsg step-observation');
        box.append(el('div', 'sc-label', 'Observación de paso (sin correlación de herramienta)'));
        box.append(el('div', 'sc-label', `${m.source || 'Antigravity CLI'} · ${m.detail || ''}`));
        if (m.text) box.append(el('pre', '', m.text));
        else box.append(el('p', 'sc-none', 'Sin texto capturado'));
        return box;
      }
      if (m.req) return requestNode(m);
      let box = messageNodes.get(m.id);
      if (!box) {
        box = el('div', 'tmsg' + (m.sub ? ' sub' : '') + (m.text ? '' : ' hint'));
        const body = box;
        if (m.text) body.append(renderMarkdown(m.text));
        else body.textContent = writtenHint(m.detail);
        box = rememberDisclosure(el('details', 'message-disclosure'), `message:${m.id}`, true);
        box.append(el('summary', 'message-summary', promptPreview(m.text || writtenHint(m.detail), 120)), body);
        if (!seenMessages.has(m.id)) {
          seenMessages.add(m.id);
          body.classList.add('message-enter');
          body.addEventListener('animationend', () => body.classList.remove('message-enter'), { once: true });
        }
        messageNodes.set(m.id, box);
      }
      // Reparenting a cached node must not restart its entrance mid-animation.
      else box.querySelector('.tmsg')?.classList.remove('message-enter');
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
      head.dataset.hash = shortHash(g.id); // drawn by CSS at the end of the line, like `git log --oneline`
      head.title = `commit ${head.dataset.hash}`;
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
          const detail = String(t.detail || '');
          // The line shows the first line of the command, clamped by CSS; the whole text opens in a scrollable block.
          const long = detail.length > TOOL_DETAIL_INLINE || detail.includes('\n');
          const logOpen = long && openToolLogs.has(t.id);
          const tx = el('span', 'tx');
          // The plain space keeps "Read file.rs" readable for screen readers and copy/paste (the gap is CSS).
          tx.append(el('b', 'tn', toolLabel(t.tool)), document.createTextNode(detail ? ' ' : ''), el('span', 'td', detail.split('\n')[0]));
          r.append(el('span', 'ic', t.status === 'error' ? '✕' : '✓'), tx, el('span', 'dur', fmtDur(t.durationMs)),
            el('span', 'ts', t.status === 'error' ? 'Falló' : 'Exitoso'));
          if (long) {
            const more = el('button', 'tl-more', logOpen ? 'Ocultar' : 'Ver completo');
            more.type = 'button';
            more.dataset.toolMore = t.id;
            more.setAttribute('aria-expanded', String(logOpen));
            r.append(more);
          }
          list.append(r);
          if (logOpen) list.append(el('pre', 'tl-log', detail));
        }
        body.append(list);
      }
      if (!body.children.length) body.append(el('div', 'tmsg hint', g.failed ? 'Algo salió mal.' : 'Prompt enviado.'));
      wrap.append(head, body);
      return wrap;
    }

    // ---- project hub: several agents working in one folder share one container ---------------------------
    // The same folder can be written with another case, slash direction or a trailing slash.
    const projectKey = (p) => String(p || '').replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
    // A card keeps the project it was last seen with: a redraw where its root session is momentarily absent
    // (only sub-agent events so far, a turn start with no cwd) must not make it leave and rejoin its hub.
    const knownProject = new Map(); // card key -> last known project
    function cardProject(c) {
      const seen = [c.s?.project, ...c.own.map((g) => g.session?.project).reverse(), ...c.subs.map((sub) => sub.s?.project)].find(Boolean);
      if (seen) {
        if (knownProject.size > 2000) knownProject.clear();
        knownProject.set(c.key, seen);
      }
      return seen || knownProject.get(c.key) || '';
    }
    const hubKeyOf = (c) => (c.isSub ? '' : projectKey(cardProject(c)));
    const HUB_STATE = { active: ['●', 'trabajando'], waiting: ['!', 'te necesita'], idle: ['○', 'reposo'], finished: ['✓', 'listo'], failed: ['✕', 'falló'] };
    /** Which card of a hub is open: the reader's choice while it exists, else who needs you, else who is working. */
    function hubPick(key, list, states) {
      const chosen = hubChoice.get(key);
      if (list.some((c) => c.key === chosen)) return chosen;
      for (const wanted of ['waiting', 'active']) {
        const i = states.lastIndexOf(wanted);
        if (i >= 0) return list[i].key;
      }
      return list[list.length - 1].key;
    }
    function renderHub(key, list, renderCard) {
      const states = list.map(cardState);
      const picked = hubPick(key, list, states);
      const hub = el('section', 'phub');
      hub.dataset.project = key;
      const head = el('div', 'phub-head');
      const projectPath = cardProject(list[0]);
      const name = el('b', 'phub-name', baseName(projectPath));
      name.title = projectPath;
      const tabs = el('div', 'phub-tabs');
      tabs.setAttribute('role', 'tablist');
      tabs.setAttribute('aria-label', 'Agentes de este proyecto');
      const total = new Map();
      for (const c of list) total.set(c.a.meta.id, (total.get(c.a.meta.id) || 0) + 1);
      const ordinal = new Map();
      list.forEach((c, i) => {
        const id = c.a.meta.id;
        ordinal.set(id, (ordinal.get(id) || 0) + 1);
        const label = total.get(id) > 1 ? `${c.a.meta.label} ${ordinal.get(id)}` : c.a.meta.label;
        const [icon, word] = HUB_STATE[states[i]] || HUB_STATE.idle;
        const tab = el('button', 'phub-tab');
        tab.type = 'button';
        tab.setAttribute('role', 'tab');
        tab.setAttribute('aria-selected', String(c.key === picked));
        tab.dataset.agent = id;
        tab.dataset.state = states[i];
        tab.dataset.hubPick = c.key;
        tab.title = `${label} · ${word}`;
        sourceIdentity(tab, c.source, c.a.meta.hue);
        tab.append(el('span', 'phub-label', label), el('span', 'phub-badge', icon));
        tab.addEventListener('click', () => { hubChoice.set(key, c.key); draw(); });
        tabs.append(tab);
      });
      head.append(name, el('span', 'phub-count', `${list.length} agentes`), tabs);
      const body = el('div', 'phub-body');
      for (const c of list) {
        const node = renderCard(c);
        node.hidden = c.key !== picked;
        body.append(node);
      }
      hub.append(head, body);
      return hub;
    }
    /** Cards in order; two or more sessions in one project, of the same agent or not, are always one hub, placed
     *  where its first card was. Stable on purpose: another agent starting or finishing never changes it. */
    function hubNodes(cards, renderCard) {
      const byProject = new Map();
      for (const c of cards) {
        const key = hubKeyOf(c);
        if (key) byProject.set(key, [...(byProject.get(key) || []), c]);
      }
      const hubs = new Map([...byProject].filter(([, list]) => list.length >= 2));
      const placed = new Set();
      const out = [];
      for (const c of cards) {
        const key = hubKeyOf(c);
        const list = hubs.get(key);
        if (!list) out.push(renderCard(c));
        else if (!placed.has(key)) { placed.add(key); out.push(renderHub(key, list, renderCard)); }
      }
      return out;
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
          earlier.forEach((g, i) => {
            openers.push(['t', g.id]);
            h.append(turnDisclosure(g, i + 1, openTurn, (d) => appendGroups(d, [g], false)));
            openers.pop();
          });
          openers.pop();
          sent.append(h);
        }
        const resp = zone('sc-resp', 'Respuesta');
        if (last) appendGroups(resp, [last], true);
        else resp.append(el('p', 'sc-none', 'No se observó respuesta'));
        const subs = zone('sc-subs', 'Subagentes');
        if (c.subs.length) for (const sub of c.subs) subs.append(disclosure(sub, false));
        else subs.append(el('p', 'sc-none', 'No se observaron subagentes'));
        const files = touchedFiles(c.own, c.subs);
        const reply = [...(last?.msgs || [])].reverse().find(m => m.type === 'message' && m.text && !m.req)?.text;
        const previews = [
          [sent, last?.prompt?.text ? promptPreview(last.prompt.text) : `${c.own.length} turnos`],
          [resp, reply ? promptPreview(reply, 120) : (cardState(c) === 'waiting' ? 'Te necesita' : 'Sin respuesta observada')],
          [subs, `${c.subs.length} ${plural(c.subs.length, 'subagente', 'subagentes')}`],
          [filesZone(c.own, c.subs, c.s?.project), `${files.write.length} ${plural(files.write.length, 'modificado', 'modificados')} · ${files.read.length} ${plural(files.read.length, 'leído', 'leídos')}${files.write.length + files.read.length ? ' · ' + [...files.write, ...files.read].slice(0, 2).map(f => baseName(f.path)).join(', ') : ''}`],
        ];
        target.append(...previews.map(([node, preview]) => compactZone(node, `${c.key}:${node.className}`, preview)));
        if (!c.isSub && verifyReceipts) {
          const info = cardInfo(c, cardState(c));
          const project = info.project || '';
          const v = info.sessionId ? verifyReceipts.viewFor(info.sessionId, project) : null;
          const line = v && window.VerifyReceipt.buildLine(el, project ? v : { ...v, canForce: false }, {
            onForce: () => { verifyReceipts.force(info.sessionId, info.agent, project); },
          });
          if (line) target.append(line);
        }
        const ask = cardAsk.node(cardInfo(c, cardState(c)));
        if (ask) target.append(ask);
        if (!c.isSub) target.append(cardAsk.composer(cardInfo(c, cardState(c))));
      };
      // A sub-agent: a compact card (role, model, state, last message) that opens to its full card.
      const disclosure = (c, topLevel) => {
        const s = c.s;
        const identified = !!s?.actorId || hasChildSessions(s?.source);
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
        const open = childOpen.has(c.key) ? childOpen.get(c.key) : density === 'expand';
        child.expected = open;
        if (child.open !== open) child.open = open;
        child.dataset.identity = identity;
        // A branch that finishes while you watch merges back: the character runs to the rail (CSS), once.
        const cs = cardState(c);
        if (child.dataset.cs && child.dataset.cs !== 'finished' && cs === 'finished') {
          child.classList.add('merged');
          const t = setTimeout(() => child.classList.remove('merged'), 1200);
          t?.unref?.();
        }
        child.dataset.cs = cs;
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
        const progress = subProgress(c);
        if (progress) summary.append(el('span', 'thread-child-progress', progress));
        const note = childNote(c);
        if (note) summary.append(el('span', 'thread-child-note', note));
        const lastText = [...c.own].reverse().flatMap(g => [...g.msgs].reverse()).find(m => m.type === 'message' && m.text)?.text;
        if (lastText) summary.append(el('span', 'thread-child-last', promptPreview(lastText, 100)));
        child.replaceChildren(summary, actionsRow(cardInfo(c, cardState(c))));
        openers.push(['c', c.key]);
        zones(child, c);
        openers.pop();
        subTabs(child, c);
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
        if (density === 'collapse' && !cardMinimizeChoices.has(c.key)) minimizedCards.add(c.key);
        card.append(cardHead(c, cardHeads));
        const lastReply = [...c.own].reverse().flatMap(g => [...g.msgs].reverse()).find(m => m.type === 'message' && m.text && !m.req)?.text;
        const files = touchedFiles(c.own, c.subs);
        const preview = el('div', 'sc-card-preview', `${promptPreview(lastReply || c.own[c.own.length - 1]?.prompt?.text || 'Sin respuesta observada', 120)} · ${files.write.length + files.read.length} archivos · ${c.subs.length} subagentes`);
        preview.hidden = !minimizedCards.has(c.key);
        card.append(preview);
        const content = el('div', 'sc-content');
        content.hidden = minimizedCards.has(c.key);
        zones(content, c);
        card.append(content);
        return card;
      };
      const nodes = hubNodes(cardOrder(tops).map(sessionCard).map(visibleCard).filter(Boolean), renderCard);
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
      for (const al of radarAlerts.list()) {
        const a = store.get(al.agent) || store.values().next().value;
        if (!a) continue;
        const [headline, detail] = radarAlerts.words(al);
        const note = jarvisNotes.get(al.id);
        out.push({ kind: 'alert', rank: -1, a, id: null, alertId: al.id, ts: al.ts || now, label: headline, sub: note ? `${detail} · Jarvis: ${jarvisNotes.summary(note)}` : detail });
      }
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
        if (it.alertId) row.dataset.alert = it.alertId;
        row.dataset.agent = it.a.meta.id;
        row.style.setProperty('--hue', it.a.meta.hue);
        const ic = el('i', 'att-ic', it.kind === 'failed' ? '✕' : it.kind === 'wait' ? '◆' : it.kind === 'alert' ? '⚠' : '◷');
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
      const openers = groupOpeners.get(gid) || [];
      openers.forEach(([kind, key], i) => {
        if (kind === 'h') openHistory.add(key);
        else if (kind === 't') openTurn.add(key);
        else {
          childOpen.set(key, true);
          // the sub-agent tab that holds what comes next: its earlier turns, a nested sub-agent, or its latest turn
          const next = openers[i + 1];
          subTabChoice.set(key, !next ? 'sc-resp' : next[0] === 'h' ? 'sc-sent' : 'sc-subs');
        }
      });
      // Attention navigation must reveal the target even in compact mode.
      const reveal = (card) => {
        const childMatches = card.subs.map(reveal).some(Boolean);
        if (!childMatches && !card.own.some(g => g.id === gid)) return false;
        minimizedCards.delete(card.key); cardMinimizeChoices.add(card.key);
        for (const cls of ['sc-sent', 'sc-resp', 'sc-subs']) disclosureChoices.set(`${card.key}:sc-zone ${cls}`, true);
        return true;
      };
      // A target inside a hub opens that agent's tab, so Attention never lands on a hidden card.
      sessionBuckets(lastGroups).tops.map(sessionCard).forEach((card) => { if (reveal(card) && hubKeyOf(card)) hubChoice.set(hubKeyOf(card), card.key); });
      draw();
      const node = scroller.querySelector(`[data-gid="${gid}"]`);
      if (!node) return;
      node.scrollIntoView({ block: 'center', behavior: 'smooth' });
      node.classList.add('flash');
      setTimeout(() => node.classList.remove('flash'), 1600);
    }

    function draw() {
      const keep = scroller.scrollTop;
      const nodes = [];
      const groups = buildGroups();
      lastGroups = groups;
      // Apply the bulk default once per newly observed item, never on later redraws
      // where it would undo an individual choice.
      for (const a of store.values()) for (const item of a.feed) if (item.type === 'prompt' && !densityPrompts.has(item.id)) {
        densityPrompts.add(item.id);
        if (density === 'expand') item.open = true;
      }
      for (const g of groups) if (!densityGroups.has(g.id)) {
        densityGroups.add(g.id);
        if (density === 'expand') { unfolded.add(g.id); openMore.add(g.id); openTurn.add(g.id); }
      }
      const initializeCard = c => {
        if (!densityCards.has(c.key)) {
          densityCards.add(c.key);
          if (density === 'expand') openHistory.add(c.key);
        }
        c.subs.forEach(initializeCard);
      };
      sessionBuckets(groups).tops.map(sessionCard).forEach(initializeCard);
      nodes.push(...renderTree(groups));
      if (dismissed.size || dismissedChildren.size) nodes.push(dismissedNote());
      if (hiddenAgents.count()) nodes.push(hiddenAgents.note());
      if (!groups.length) nodes.push(el('p', 'tempty', 'Aún no hay nada. Inicia un agente y lo que haga aparecerá aquí.'));
      scroller.replaceChildren(...nodes);
      const visibleMessages = new Set(groups.flatMap(g => g.msgs.map(m => m.id)));
      for (const id of messageNodes.keys()) if (!visibleMessages.has(id)) messageNodes.delete(id);
      const retainedItems = new Set([...store.values()].flatMap(a => a.feed.map(it => it.id)));
      for (const id of seenMessages) if (!retainedItems.has(id)) seenMessages.delete(id);
      scroller.scrollTop = keep;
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
        const densityBar = el('div', 'thread-density');
        densityBar.setAttribute('role', 'group');
        densityBar.setAttribute('aria-label', 'Nivel de detalle de las sesiones');
        for (const [action, label] of [['collapse', 'Minimizar todo'], ['expand', 'Ampliar todo']]) {
          const button = el('button', 'sc-act thread-density-action', label);
          button.type = 'button';
          button.dataset.density = action;
          button.addEventListener('click', () => setDensity(action));
          densityBar.append(button);
        }
        main.append(densityBar, scroller);
        rail.append(agentsBox, usageBox, attBox, todayBox);
        root.append(main, rail);
        rail.addEventListener('pointerdown', (e) => {
          const b = e.target.closest('[data-jump], [data-agent]');
          if (b && b.classList.contains('att-row')) {
            // An alert opens the Assistant with the problem described; any other row jumps to its chat.
            if (b.dataset.alert) askAetherAboutAlert(radarAlerts.get(b.dataset.alert));
            else jumpTo(b.dataset.jump || null, b.dataset.agent);
          }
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
          const more = e.target.closest('[data-tool-more]');
          if (more) {
            const id = more.dataset.toolMore;
            if (openToolLogs.has(id)) openToolLogs.delete(id); else openToolLogs.add(id);
            draw();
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

  // ===== shell: views, theme, wiring =============================================
  const views = { thread };
  const FULL_VIEWS = ['thread', 'aether'];
  let current = null;
  let lastFull = localStorage.getItem('view');
  if (!FULL_VIEWS.includes(lastFull)) lastFull = 'thread';
  const tauri = window.__TAURI__;
  // The drawer that shows what a session changed in one file (ui/diff-view.js); Rust computes the diff.
  const diffView = window.DiffView && tauri ? window.DiffView.create({ el, call: (name, args) => tauri.core.invoke(name, args) }) : null;

  // «Mientras no estabas» (ui/away-summary.js): Rust decides the rows; the panel sits above the main view.
  const awaySummary = window.AwaySummary && tauri ? window.AwaySummary.create({ el, call: (name, args) => tauri.core.invoke(name, args) }) : null;
  const awaySlot = $('away-slot');
  if (awaySummary && awaySlot) awaySlot.append(awaySummary.node);
  if (awaySummary) {
    awaySummary.onVisibility(!document.hidden);
    document.addEventListener('visibilitychange', () => awaySummary.onVisibility(!document.hidden));
  }

  // The verification receipt line of each session card (ui/verify-receipt.js); Rust runs the check and saves the receipt.
  verifyReceipts = window.VerifyReceipt && tauri ? window.VerifyReceipt.createController({ call: (name, args) => tauri.core.invoke(name, args) }) : null;
  if (verifyReceipts) verifyReceipts.subscribe(() => schedule());

  // ===== view: AETHER (the assistant's own screen; see ui/aether.js) =============================
  // The console of a selected agent (ui/aether.js): the recent work of one session as short lines, read from the
  // turns the Thread card already shows (feedGroups -> sessionBuckets -> sessionCard), with no new backend call. The
  // text is what the card shows (the collector already redacted it), cut to a line.
  const AETHER_LINES = 40;
  const lineOf = (v, max) => { const t = String(v == null ? '' : v).replace(/\s+/g, ' ').trim(); return t.length > max ? t.slice(0, max - 1) + '…' : t; };
  function aetherActivity(c) {
    const rows = [];
    for (const g of c.own) {
      for (const m of g.msgs) {
        if (m.req) continue; // a requested tool is read below, with the other tools
        const text = lineOf(m.text, 600);
        if (!text) continue;
        rows.push({ id: m.id, ts: m.ts, kind: m.type === 'observation' ? 'find' : 'say', text });
      }
      for (const t of g.touched) {
        const kind = t.status === 'error' ? 'err' : toolKind(t.tool);
        const detail = lineOf(String(t.detail || '').split('\n')[0], 200);
        const named = kind === 'err' || kind === 'mem' || kind === 'other';
        rows.push({ id: t.id, ts: t.ts, kind, text: named ? `${toolLabel(t.tool)} ${detail}`.trim() : detail || toolLabel(t.tool) });
      }
    }
    return rows.sort((x, y) => x.ts - y.ts).slice(-AETHER_LINES);
  }
  /** What a waiting card waits for, as one line, or ''. */
  const aetherQuestion = (c) => {
    const open = c.own.flatMap((g) => g.asks).filter((k) => !k.resolved).pop();
    return open ? lineOf(`${open.tool || ''} ${open.detail || ''}`, 200) : '';
  };
  function aetherSessions() {
    const out = [];
    const add = (c, parent) => {
      const id = c.key || c.sessionId || `${c.a.meta.id}-${out.length}`;
      const project = c.s?.project ? baseName(c.s.project) : '';
      const model = [...c.own].reverse().find((g) => g.model)?.model;
      out.push({
        id, sessionId: c.sessionId || null, agent: c.a.meta.id, source: c.source || '', state: cardState(c), parent,
        label: window.AetherIdentity ? window.AetherIdentity.label({agent:c.a.meta.label,project,sessionId:c.sessionId,id,source:c.source}) : (project || c.a.meta.label), project,
        hue: identityHue(c.source, c.a.meta.hue), model: model ? shortModel(model) : '',
        role: parent ? subName(c.s?.actor || c.own?.[0]?.actor) : '',
        activity: aetherActivity(c), ask: aetherQuestion(c),
      });
      c.subs.forEach((sub) => add(sub, id));
    };
    sessionBuckets(feedGroups().groups).tops.map(sessionCard).forEach((c) => add(c, null));
    return out;
  }
  const cssColor = (hue) => {
    const m = /^var\((--[\w-]+)\)$/.exec(hue || '');
    if (!m) return hue || '#999';
    return (typeof getComputedStyle === 'function' && getComputedStyle(document.documentElement).getPropertyValue(m[1]).trim()) || '#999';
  };
  const aetherView = window.AetherUI && tauri ? window.AetherUI.create({
    el, tauri, onAgentsChanged: () => hiddenAgents.refresh(), getSessions: aetherSessions, getAlerts: () => radarAlerts.list(), getUsage: usageStrip, reducedMotion, mascot,
    colors: cssColor, visible: () => document.body.dataset.view === 'aether',
    getNotes: () => jarvisNotes.list().map((n) => {
      const alert = radarAlerts.get(n.alertId);
      const l = jarvisNotes.lines(n);
      return {
        headline: alert ? radarAlerts.words(alert)[0] : 'Alerta ya resuelta', ts: n.ts, error: l.error || '', observed: l.observed, interpretation: l.interpretation, lookups: l.lookups,
        auto: l.auto ? `Hizo una acción sin pedirte clic (${l.auto.status === 'ok' ? 'correcta' : 'falló'}): ${String(l.auto.title || l.auto.action || '')}` : '',
      };
    }),
    speech: { Recognition: window.SpeechRecognition || window.webkitSpeechRecognition || null, synth: window.speechSynthesis || null, Utterance: window.SpeechSynthesisUtterance || null, lang: 'es-ES' },
  }) : {
    mount(r) { r.replaceChildren(el('p', 'col-empty', 'AETHER necesita la aplicación de escritorio.')); },
    update() {}, tick() {}, onEvent() {}, ask() {}, refreshNotes() {}, taskDone() {}, taskPaused() {}, answer() { return false; },
  };
  views.aether = aetherView;
  // ===== the pending bar: the open question, fixed above the composer ==========================
  // Its only control cancels. Approving stays what it always was: the user's own typed words, read by
  // Rust; there is no button here that could ever authorize anything.
  const aetherPending = (() => {
    const WORKING = new Set(['pensando', 'investigando', 'actuando']);
    const QUESTION_ARIA = 'Cancelar la pregunta pendiente de AETHER';
    const TURN_ARIA = 'Cancelar el turno de AETHER';
    const OUTCOME = { pending: 'Cancelé lo pendiente.', turn: 'Cancelé el turno.', idle: 'No había nada en curso.' };
    let bar = null, what = null, cancel = null;
    let question = false;      // a question is open, so the rest of its turn must not hide the card
    let answering = false;     // the answer to a cancel stays readable for a moment
    let busy = false;          // one press, one cancellation
    let label = 'Cancelar', aria = QUESTION_ARIA;
    let hideTimer = 0;
    let expiryTimer = 0;       // Rust drops the question at its deadline and refuses a late yes: the card must go with it

    function build() {
      bar = el('div', 'ae-pending');
      bar.hidden = true;
      bar.setAttribute('role', 'status');
      bar.setAttribute('aria-live', 'polite');
      what = el('span', 'ae-pending-what');
      cancel = el('button', 'btn ae-pending-cancel');
      cancel.type = 'button';
      cancel.addEventListener('click', onCancel);
      bar.append(what, cancel);
    }

    function show(text, cancelLabel, cancelAria) {
      if (!bar) return;
      what.textContent = String(text == null ? '' : text);
      label = cancelLabel;
      aria = cancelAria;
      cancel.textContent = label;
      cancel.setAttribute('aria-label', aria);
      cancel.hidden = false;
      bar.hidden = false;
    }

    function stopTimer() { if (hideTimer) { clearTimeout(hideTimer); hideTimer = 0; } }

    function stopExpiry() { if (expiryTimer) { clearTimeout(expiryTimer); expiryTimer = 0; } }

    function hide() {
      stopTimer();
      stopExpiry();
      answering = false;
      if (bar) bar.hidden = true;
    }

    function armExpiry(expiresAt) {
      stopExpiry();
      if (!Number.isFinite(expiresAt)) return;
      expiryTimer = setTimeout(() => {
        expiryTimer = 0;
        if (answering) return; // the answer to a cancel is still being read
        question = false;
        hide();
      }, Math.max(0, expiresAt - Date.now()));
    }

    async function onCancel() {
      if (!bar || busy || cancel.hidden) return;
      busy = true;
      cancel.hidden = true;
      let outcome = null, failed = false;
      try { outcome = String(await tauri.core.invoke('aether_cancel')); } catch (e) { failed = true; }
      busy = false;
      stopTimer();
      if (failed) {
        // Rust did not answer, so nothing was cancelled: the question stays open and the control comes back.
        what.textContent = 'No pude cancelar; la pregunta sigue abierta.';
        cancel.textContent = label;
        cancel.setAttribute('aria-label', aria);
        cancel.hidden = false;
        bar.hidden = false;
        return;
      }
      question = false;
      answering = true;
      what.textContent = OUTCOME[outcome] || OUTCOME.idle;
      bar.hidden = false;
      hideTimer = setTimeout(hide, 2600);
    }

    /** Fed by the one `aether://event` subscription; it never subscribes to anything itself. */
    function apply(e) {
      if (!bar || !e || typeof e !== 'object') return;
      if (e.type === 'confirm' || e.type === 'confirm-danger') {
        question = true;
        answering = false;
        stopTimer();
        bar.dataset.danger = Array.isArray(e.danger) && e.danger.length ? '1' : '0';
        show(e.what, 'Cancelar', QUESTION_ARIA);
        armExpiry(e.expiresAt);
        return;
      }
      if (answering) return; // the answer to the last cancel is what the user needs to read
      if (e.type === 'state') {
        const state = String(e.state || '');
        // Working means the user already answered: the open question is done and the turn is live.
        if (WORKING.has(state)) { question = false; stopExpiry(); show('AETHER está trabajando', 'Cancelar turno', TURN_ARIA); return; }
        // An open question outlives the rest of its own turn: Rust goes on to peligro, hablando, the final
        // answer and reposo while it still waits for the user, so the card stays reachable the whole time.
        // "parado" is the exception: parar todo drops the question in Rust, so there is nothing left to cancel.
        if (question && state !== 'parado') return;
        question = false;
        hide();
        return;
      }
      if (e.type === 'say') { if (e.final && !question) hide(); return; }
      if (e.type === 'cleared') { question = false; hide(); }
    }

    /** Places the bar inside the mounted AETHER view, directly above the composer. */
    function attach(root) {
      if (!bar) build();
      const dock = root && root.querySelector ? root.querySelector('.ae-dock') : null;
      if (dock) { dock.insertBefore(bar, dock.querySelector('.ae-bar')); return; }
      if (root) root.append(bar);
    }

    return { apply, attach };
  })();
  // ===== the question banner: the same open question, reachable from every other view =========
  // Before this the only place to answer AETHER was its own chat, so a question asked while the user was in Hilo
  // sat there until they went looking for it. Answering stays the user's own words, read by Rust: "Sí" and "No" are
  // the same text the chat's quick row sends, and a dangerous question has no "Sí" here at all (it needs its exact
  // phrase, typed in the chat), only a way to that chat and a way to say no.
  const aetherAsk = (() => {
    const WORKING = new Set(['pensando', 'investigando', 'actuando']);
    let bar = null, what = null, actions = null;
    let q = null;        // the open question: { what, danger }
    let expiry = 0;      // timer for its deadline
    let sending = false; // one press, one answer

    const away = () => document.body.dataset.view !== 'aether'; // the chat already carries it when AETHER is the view
    const btn = (cls, text, onClick) => { const b = el('button', cls, text); b.type = 'button'; b.addEventListener('click', onClick); return b; };

    function build() {
      bar = el('div', 'ae-ask');
      bar.hidden = true;
      bar.setAttribute('role', 'alert');
      what = el('span', 'ae-ask-what');
      actions = el('span', 'ae-ask-actions');
      bar.append(el('span', 'ae-ask-who', 'AETHER pregunta'), what, actions);
      document.body.append(bar); // fixed at the bottom of the window, over any view
    }

    function render() {
      if (!q || !away()) { if (bar) bar.hidden = true; return; } // nothing is built until there is a question
      if (!bar) build();
      bar.dataset.danger = q.danger ? '1' : '0';
      what.textContent = q.danger ? `⚠ ${q.what}` : `¿${q.what}?`;
      const open = btn('btn ae-ask-open', 'Abrir chat', () => setView('aether'));
      const no = btn('btn ae-ask-no', 'No', () => answer('no'));
      no.setAttribute('aria-label', 'Responder no: cancelar lo que AETHER pregunta');
      const yes = q.danger ? null : btn('btn ae-ask-yes', 'Sí', () => answer('sí'));
      if (yes) yes.setAttribute('aria-label', 'Responder sí a lo que AETHER pregunta');
      actions.replaceChildren(...(yes ? [yes, no] : [open, no]));
      for (const b of actions.children) b.disabled = sending;
      bar.hidden = false;
    }

    function close() {
      q = null;
      if (expiry) { clearTimeout(expiry); expiry = 0; }
      render();
    }

    async function answer(text) {
      if (!q || sending) return;
      sending = true; render();
      let sent = false;
      try { sent = (await aetherView.answer(text)) !== false; } catch (e) { sent = false; }
      sending = false;
      if (sent) close(); else render(); // refused (busy): the question is still open, so the buttons come back
    }

    function apply(e) {
      if (!e || typeof e !== 'object') return;
      if (e.type === 'confirm' || e.type === 'confirm-danger') {
        q = { what: String(e.what == null ? '' : e.what), danger: Array.isArray(e.danger) && e.danger.length > 0 };
        if (expiry) clearTimeout(expiry);
        expiry = Number.isFinite(e.expiresAt) ? setTimeout(close, Math.max(0, e.expiresAt - Date.now())) : 0;
        render();
        return;
      }
      if (!q) return;
      if (e.type === 'cleared' || (e.type === 'state' && (WORKING.has(String(e.state)) || e.state === 'parado'))) close();
    }

    return { apply, sync: render };
  })();
  // The view is built again on every mount, so the bar is put back each time.
  const mountAetherView = aetherView.mount;
  aetherView.mount = (r) => { mountAetherView.call(aetherView, r); aetherPending.attach(r); };
  /** A clicked alert opens AETHER and asks it about the problem. */
  function askAetherAboutAlert(alert) {
    if (!alert) return;
    const [headline, detail] = radarAlerts.words(alert);
    setView('aether').then(() => aetherView.ask(`Alerta de Radar: ${headline}. ${detail}. ¿Qué está pasando y qué debería hacer?`));
  }
  function askAboutCard(card) {
    if (!aetherView.focusSession) { cardAsk.open(card.key); schedule(); return; }
    return setView('aether').then(() => aetherView.focusSession(card));
  }

  function askAboutCardKey(key) {
    const find = c => c.key === key ? c : c.subs.map(find).find(Boolean);
    const card = sessionBuckets(feedGroups().groups).tops.map(sessionCard).map(find).find(Boolean);
    if (card) return askAboutCard(cardInfo(card, cardState(card)));
  }
  let frame = 0;

  // While the window sits hidden in the tray the event-driven redraw is suspended and the first show draws once, however many events
  // came. The few fixed timers (usage, attention, deepseek) keep running, throttled by the browser engine once the page is hidden.
  let dirtyWhileHidden = false;
  document.addEventListener('visibilitychange', () => {
    if (!dirtyWhileHidden) return; // still hidden? schedule() below keeps it pending
    dirtyWhileHidden = false;
    schedule();
  });

  function schedule() {
    if (frame) return;
    if (document.hidden) { dirtyWhileHidden = true; return; }
    // A short timer instead of requestAnimationFrame: rAF is paused while the window is hidden or
    // minimised, which would leave a stale flag and block later redraws.
    frame = setTimeout(() => {
      frame = 0;
      const focusedKey = document.activeElement?.dataset?.minimizeKey;
      minimizeButtons.clear();
      views[current]?.update();
      drawHud();
      if (focusedKey) minimizeButtons.get(focusedKey)?.focus({ preventScroll: true });
    }, 40);
  }

  // ---- retro chrome: the alert chip and a `git log --graph` minimap in the top bar ----
  const STATE_GLYPH = { active: '…', waiting: '?', idle: '–', finished: '0', failed: '1' };
  let hudAlert = null;
  function drawHud() {
    const hud = $('hud'), map = $('minimap');
    if (!hud || !map) return;
    const tops = sessionBuckets(feedGroups().groups).tops.map(sessionCard);
    // Anomalies the monitor found: a chip that exists only while there is one, so a quiet bar stays quiet.
    const alertsOpen = radarAlerts.count();
    if (alertsOpen && !hudAlert) {
      hudAlert = el('button', 'hud-i hud-alert'); hudAlert.type = 'button'; hudAlert.dataset.s = 'alert';
      hudAlert.addEventListener('click', () => askAetherAboutAlert(radarAlerts.list()[0]));
      hud.append(hudAlert);
    }
    if (hudAlert) {
      if (!alertsOpen) { hudAlert.remove(); hudAlert = null; }
      else {
        const text = `⚠ ${alertsOpen} ${alertsOpen === 1 ? 'alerta' : 'alertas'}`;
        if (hudAlert.textContent !== text) hudAlert.textContent = text;
        hudAlert.setAttribute('title', radarAlerts.list().map((a) => radarAlerts.words(a)[0]).join(' · '));
      }
    }
    const lines = [];
    for (const c of tops) {
      const hue = identityHue(c.source, c.a.meta.hue);
      const name = c.source === 'gentle-shell' ? 'GENTLE AI' : c.a.meta.id.padEnd(8);
      lines.push(['*', hue, `${name} ${STATE_GLYPH[cardState(c)] || ''}`]);
      for (const sub of c.subs) if (cardState(sub) === 'active') lines.push(['|\\', hue, subName(sub.s?.actor)]);
    }
    map.replaceChildren(...lines.slice(0, 5).map(([glyph, hue, text]) => {
      const row = el('span', 'mm-line'), g = el('b', '', glyph);
      g.style.setProperty('--hue', hue);
      row.append(g, ' ' + text);
      return row;
    }));
    map.hidden = !lines.length;
  }

  // ---- observation status: who vouches for the events on screen (client mirror / no capture owner) ----
  // The backend sends fixed words and numbers only; anything outside these tables reads as unknown and is never echoed.
  const OBSERVER_STALE_MS = 15000;
  const OBSERVER_POLL_MS = 10000;
  const OBSERVER_MIRROR = {
    live: 'Observador conectado', gap: 'Historial incompleto', busy: 'Observador ocupado', unavailable: 'Sin observador',
    rejected: 'Conexión rechazada', disconnected: 'Conexión perdida', observerError: 'Error del observador', notConnected: 'Conectando…',
  };
  const OBSERVER_ENDED = { stopped: 'Observación detenida', panicked: 'Observación caída' };
  const OBSERVER_GAP_CAUSE = { retentionLoss: 'pérdida de retención', epochMismatch: 'el observador se reinició', futureCursor: 'cursor adelantado' };
  const OBSERVER_LAUNCH_REASON = { spawnFailed: 'no se pudo lanzar el proceso', exitedEarly: 'el observador terminó al iniciar', notReady: 'el observador no respondió a tiempo' };
  const OBSERVER_UNKNOWN = 'Estado desconocido';
  let observerView = null, observerEvents = 0;
  const observerCount = (v) => (typeof v === 'number' && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);
  /** What the badge says for a view: { text, lines, warn }, or null when there is nothing to show (owner, or no answer). */
  function observerBadge(view, nowMs) {
    if (!view || typeof view !== 'object') return null;
    const launch = view.launch && typeof view.launch === 'object' ? view.launch : {};
    if (view.mode === 'owner') {
      // Plain owner is quiet. An owner that is only here because the shared observer could not start (or was switched off) says so.
      if (launch.outcome === 'fallback') {
        const why = Object.hasOwn(OBSERVER_LAUNCH_REASON, launch.reason) ? OBSERVER_LAUNCH_REASON[launch.reason] : 'desconocido';
        return { text: 'Captura local (sin observador)', warn: true, lines: ['No se pudo iniciar el observador compartido; esta ventana captura por su cuenta y la observación se detiene al cerrarla.', `Motivo: ${why}`] };
      }
      if (launch.outcome === 'disabled') return { text: 'Captura local', warn: false, lines: ['La observación compartida está desactivada (AGENT_RADAR_OBSERVER=inprocess).'] };
      return null;
    }
    if (view.mode === 'unguarded') return { text: 'Captura sin propietario', lines: ['Sin guardia de captura: no se pudo reclamar la propiedad.'], warn: false };
    if (view.mode !== 'client') return { text: OBSERVER_UNKNOWN, lines: [], warn: false };
    const m = view.mirror && typeof view.mirror === 'object' ? view.mirror : { status: 'notConnected' };
    const lines = ['Este proceso refleja al observador de otra instancia.'];
    if (launch.outcome === 'launched') lines.push('Observador iniciado por esta ventana');
    else if (launch.outcome === 'joined') lines.push('Observador ya en ejecución');
    else if (launch.outcome === 'fallback' && launch.reason === 'notReady') lines.push('El observador no respondió al iniciar.');
    const lastOk = typeof m.lastOkAtMs === 'number' && Number.isFinite(m.lastOkAtMs) ? m.lastOkAtMs : null;
    const ageMs = lastOk == null ? null : Math.max(0, nowMs - lastOk);
    const stale = !m.endedReason && (m.status === 'live' || m.status === 'gap') && ageMs != null && ageMs > OBSERVER_STALE_MS;
    let text;
    if (m.endedReason) text = Object.hasOwn(OBSERVER_ENDED, m.endedReason) ? OBSERVER_ENDED[m.endedReason] : OBSERVER_UNKNOWN;
    else if (stale) text = 'Sin confirmar';
    else text = typeof m.status === 'string' && Object.hasOwn(OBSERVER_MIRROR, m.status) ? OBSERVER_MIRROR[m.status] : OBSERVER_UNKNOWN;
    if (m.status === 'gap' && typeof m.gapCause === 'string' && Object.hasOwn(OBSERVER_GAP_CAUSE, m.gapCause)) lines.push(`Causa del hueco: ${OBSERVER_GAP_CAUSE[m.gapCause]}`);
    if (ageMs != null) lines.push(`Última observación hace ${Math.round(ageMs / 1000)} s`);
    if (observerCount(m.omitted)) lines.push(`Eventos omitidos: ${observerCount(m.omitted)}`);
    if (observerCount(m.retentionLosses)) lines.push(`Pérdidas de historial: ${observerCount(m.retentionLosses)}`);
    if (observerCount(m.epochResets)) lines.push(`Reinicios del observador: ${observerCount(m.epochResets)}`);
    const o = view.observer && typeof view.observer === 'object' ? view.observer : null;
    const writeFailures = o ? observerCount(o.writeFailures) : 0;
    if (writeFailures) lines.push(`Fallos de escritura del observador: ${writeFailures}`);
    if (view.usageMergeRunning === false) lines.push('Uso del observador sin actualizar');
    // A2: the observer's facts keep their last value while it is unreachable; only a live, recent link vouches for them.
    if (o && (m.endedReason || stale || m.status !== 'live')) lines.push('Datos del observador posiblemente desactualizados');
    return { text, lines, warn: writeFailures > 0 };
  }
  /** Paints the badge. Runs on every status change and on the 500 ms tick, so the age and the 15 s threshold keep moving. */
  function drawObserver() {
    drawObserverStop();
    const chip = $('observer-status');
    if (!chip) return;
    const badge = observerBadge(observerView, Date.now());
    chip.hidden = !badge;
    if (!badge) return;
    if (chip.textContent !== badge.text) chip.textContent = badge.text;
    chip.setAttribute('title', badge.lines.join('\n'));
    if (badge.warn) chip.classList.add('hud-warn'); else chip.classList.remove('hud-warn');
  }
  // ---- explicit "Detener observador" (D8 q4): the only way to stop the shared observer; closing the desktop never does ----
  // The backend answers with fixed words; anything outside this table reads as unknown and is never echoed.
  const OBSERVER_STOP_ERROR = {
    unavailable: 'el observador no responde', busy: 'el observador está ocupado', rejected: 'conexión rechazada', broken: 'conexión interrumpida',
    unexpected: 'respuesta inesperada', not_client: 'esta ventana no usa un observador compartido', audit_unavailable: 'sin registro de auditoría',
  };
  const OBSERVER_STOP_NOTE_MS = 8000;
  let observerStop = { step: 'idle', note: null, at: 0 }; // step: idle | confirm | busy
  const observerStopLive = (view) => view?.mode === 'client' && !view.mirror?.endedReason && (view.mirror?.status === 'live' || view.mirror?.status === 'gap');
  function drawObserverStop() {
    const slot = $('observer-stop');
    if (!slot) return;
    if (observerStop.note && Date.now() - observerStop.at > OBSERVER_STOP_NOTE_MS) observerStop.note = null;
    const live = observerStopLive(observerView);
    const show = live || observerStop.step !== 'idle' || !!observerStop.note;
    slot.hidden = !show;
    // Rebuilt only when what it shows changes, so the 500 ms tick never replaces a button under the pointer.
    const shown = `${show}|${live}|${observerStop.step}|${observerStop.note}`;
    if (!show || slot.dataset.shown === shown) return;
    slot.dataset.shown = shown;
    const button = (cls, text, fn) => { const b = el('button', 'btn ' + cls, text); b.type = 'button'; b.addEventListener('click', fn); return b; };
    const set = (step) => { observerStop = { ...observerStop, step, note: null }; drawObserverStop(); };
    if (observerStop.step === 'confirm') {
      const row = el('div', 'term-confirm');
      row.setAttribute('role', 'group');
      row.append(el('span', 'term-confirm-text', '¿Detener el observador compartido? La observación se detendrá para todas las ventanas hasta que vuelvas a abrir la app.'),
        button('term-confirm-yes observer-stop-yes', 'Detener', stopObserver), button('term-confirm-no observer-stop-no', 'Conservar', () => set('idle')));
      slot.replaceChildren(row);
    } else if (observerStop.step === 'busy') slot.replaceChildren(el('span', 'observer-stop-note', 'Deteniendo observador…'));
    else if (observerStop.note) slot.replaceChildren(el('span', 'observer-stop-note', observerStop.note));
    else slot.replaceChildren(button('observer-stop-btn', 'Detener observador', () => set('confirm')));
  }
  async function stopObserver() {
    observerStop = { step: 'busy', note: null, at: 0 };
    drawObserverStop();
    let note;
    try {
      await tauri.core.invoke('observer_stop');
      note = 'Observador detenido';
    } catch (e) {
      note = `No se pudo detener el observador (${typeof e === 'string' && Object.hasOwn(OBSERVER_STOP_ERROR, e) ? OBSERVER_STOP_ERROR[e] : 'error desconocido'})`;
    }
    observerStop = { step: 'idle', note, at: Date.now() };
    drawObserverStop();
    refreshObserver();
  }

  function setObserverView(view) {
    observerView = view && typeof view === 'object' ? view : null;
    drawObserver();
  }
  /** Asks the backend. An answer that raced a pushed event is dropped: the event is newer and the next poll catches up. */
  async function refreshObserver() {
    const before = observerEvents;
    try {
      const view = await tauri.core.invoke('observer_status');
      if (observerEvents === before) setObserverView(view);
    } catch (e) { /* older backend: no observation status, no badge */ }
  }

  // ---- view change: a dithered tile wipe uncovers the new view in 150 ms (not under reduced motion) ----
  let wipeReady = false;
  function playWipe() {
    if ((typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches) || !document.body?.appendChild) return;
    let w = $('wipe');
    if (!w) {
      w = el('div', 'wipe');
      w.id = 'wipe';
      w.setAttribute('aria-hidden', 'true');
      for (let n = 0; n < 50; n++) {
        const cell = el('i');
        cell.style.setProperty('--x', String(n % 10));
        cell.style.setProperty('--y', String(Math.floor(n / 10)));
        w.append(cell);
      }
      document.body.appendChild(w);
    }
    w.classList.remove('go'); void w.offsetWidth; w.classList.add('go');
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
    const previous = current;
    current = name;
    lastFull = name; localStorage.setItem('view', name);
    document.body.dataset.view = name;
    for (const b of document.querySelectorAll('#views button')) b.setAttribute('aria-pressed', String(b.dataset.view === name));
    positionViewSelector();
    views[name].mount($('view'));
    aetherAsk.sync();
    if (wipeReady && previous !== name) playWipe();
    wipeReady = true;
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

  // ---- paused or finished: what the end of a root agent's turn means ------------------------------------------------
  // A root agent also "stops" while a sub-agent or a background process it launched keeps working, and stops again when
  // that wakes it up: neither is a finished task. Sub-agents are read from the store. A background process leaves no
  // record but the input of the tool.start that launched it, so those are counted per root session, one turn at a time.
  const BG_LAUNCH = /"run_in_background"\s*:\s*true/;
  const SUBAGENT_TOOLS = new Set(['Agent', 'Task']); // launching one in the background starts a sub-agent: the store counts it
  const MAX_BG_SESSIONS = 64, MAX_BG_CALLS = 32;
  const bgLaunches = new Map(); // root session -> call ids it launched in the background in the turn in progress

  /**
   * Feeds the count with a live event of a root agent. The end of its turn (or of the session, or a failed turn) takes the
   * entry away and answers how many background processes that turn launched; anything else answers 0.
   */
  function noteLaunch(ev) {
    const key = JSON.stringify([ev.agent, ev.source || '', ev.sessionId]);
    if (ev.kind === 'turn.end' || ev.kind === 'session.end' || ev.kind === 'error') {
      const n = bgLaunches.get(key)?.size || 0;
      bgLaunches.delete(key);
      return n;
    }
    if (ev.kind !== 'tool.start' || SUBAGENT_TOOLS.has(ev.tool) || typeof ev.text !== 'string' || !BG_LAUNCH.test(ev.text)) return 0;
    const calls = bgLaunches.get(key) || new Set();
    bgLaunches.delete(key); // back in as the newest: the oldest session is the one dropped when there are too many
    bgLaunches.set(key, calls);
    if (calls.size < MAX_BG_CALLS) calls.add(ev.callId || ev.id);
    while (bgLaunches.size > MAX_BG_SESSIONS) bgLaunches.delete(bgLaunches.keys().next().value);
    return 0;
  }

  /**
   * Pure: what a root agent still waits for when its turn ends. `open` are the feed items of its agent still running,
   * `sessions` every known session as { parentSessionId, state }, `launches` the background processes of that turn.
   * The same sub-agent can show both ways (its start on the root and a session of its own), so those two are not added.
   * -> { subagents, processes, paused }
   */
  function rootWaits({ sessionId, open, sessions, launches }) {
    const started = open.filter((it) => it.tool === 'subagent' && it.status === 'pending' && it.sid === sessionId).length;
    const children = sessions.filter((c) => c.parentSessionId === sessionId && (c.state === 'active' || c.state === 'waiting')).length;
    const subagents = Math.max(started, children);
    const processes = launches > 0 ? launches : 0;
    return { subagents, processes, paused: subagents + processes > 0 };
  }

  /** Live events only. Attention beats everything: it also sounds while the view is paused. */
  let attentionAt = 0; // when the last "needs you" sound played; 0 when nothing waits
  function notifyLive(ev, pausedNow) {
    if (!ev || isBackfill(ev)) return; // replayed history is never news
    const ts = typeof ev.ts === 'number' ? (ev.ts < 1e11 ? ev.ts * 1000 : ev.ts) : Date.now();
    if (Date.now() - ts > 60000) return; // minutes old: a replay, not news
    if (ev.kind === 'permission.request') { chime.play('attention'); attentionAt = Date.now(); return; }
    if (ev.actor || ev.actorId || ev.parentSessionId) return; // sub-agents stay quiet
    const launches = noteLaunch(ev); // also while the view is paused: the agent's turn goes on all the same
    if (pausedNow) return; // a paused view stays quiet
    if (ev.kind === 'turn.end') {
      const waits = rootWaits({
        sessionId: ev.sessionId, launches, open: [...(store.get(ev.agent)?.open.values() || [])],
        sessions: [...store.values()].flatMap((a) => [...a.sessions.values()]).filter((c) => c.parentSessionId).map((c) => ({ parentSessionId: c.parentSessionId, state: effectiveState(c) })),
      });
      if (waits.paused) aetherView.taskPaused({ sessionId: ev.sessionId, subagents: waits.subagents, processes: waits.processes });
      else { chime.play('done'); aetherView.taskDone({ sessionId: ev.sessionId }); }
    } else if (ev.kind === 'error') chime.play('fail');
  }
  const pendingAsks = () => [...store.values()].reduce((n, a) => n + a.perms.filter((p) => !p.resolved).length, 0);
  const baseTitle = document.title || 'Aether';
  /** The window title counts what waits for you; a softer reminder repeats while it still does. */
  function syncAttention() {
    const n = pendingAsks();
    const title = n > 0 ? `(${n}) Te necesita · ${baseTitle}` : baseTitle;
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
    bfOpen.clear(); bfTurn.clear(); bgLaunches.clear(); sessionHistory.reset();
    views[current]?.mount($('view'));
  }

  // ===== Alerts: anomalies found by the Rust monitor (no model involved) ===========================
  // The backend announces an alert when it opens and again, as "resolved", when it clears.
  const radarAlerts = (() => {
    const open = new Map();
    const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));
    const KINDS = new Set(['file_collision', 'execution_loop', 'stalled_session', 'unattended_block']);
    const lastName = (p) => str(p).split(/[\\/]/).filter(Boolean).pop() || str(p);
    const valid = (a) => !!a && typeof a === 'object' && typeof a.id === 'string' && KINDS.has(a.kind) && Array.isArray(a.sessions);
    return {
      /** Applies one announcement. Returns true when what is shown changed. */
      apply(a) {
        if (!valid(a)) return false;
        if (a.state === 'resolved') return open.delete(a.id);
        open.set(a.id, a);
        return true;
      },
      reset(list) { open.clear(); for (const a of Array.isArray(list) ? list : []) if (valid(a) && a.state !== 'resolved') open.set(a.id, a); },
      get: (id) => open.get(id),
      count: () => open.size,
      list: () => [...open.values()].sort((x, y) => (y.ts || 0) - (x.ts || 0)),
      /** [headline, detail] in Spanish. Everything comes from structured fields. */
      words(a) {
        const subject = str(a.subject);
        if (a.kind === 'file_collision') return [`Colisión en ${lastName(subject)}`, `${a.sessions.length} sesiones distintas editan ${subject} casi a la vez`];
        if (a.kind === 'execution_loop') return [`Bucle de errores: ${subject}`, `${subject} falló ${a.count || 3} veces seguidas con el mismo comando`];
        if (a.kind === 'stalled_session') return [`Sin respuesta: ${subject || 'herramienta'}`, `${subject || 'Una herramienta'} lleva más de 10 minutos sin dar señales`];
        return ['Permiso sin atender', 'Una solicitud de permiso lleva más de 3 minutos esperando'];
      },
    };
  })();

  // ===== Jarvis notes: what the assistant concluded on its own about an alert =======================
  const jarvisNotes = (() => {
    const notes = new Map(); // alertId -> note (newest wins)
    const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));
    const valid = (n) => !!n && typeof n === 'object' && typeof n.alertId === 'string' && n.alertId !== '';
    const texts = (list, n = 3) => (Array.isArray(list) ? list : []).map((i) => str(i && i.text)).filter(Boolean).slice(0, n);
    return {
      apply(n) {
        if (!valid(n)) return false;
        notes.delete(n.alertId);
        notes.set(n.alertId, n);
        while (notes.size > 20) notes.delete(notes.keys().next().value);
        return true;
      },
      reset(list) { notes.clear(); for (const n of (Array.isArray(list) ? list : []).slice().reverse()) if (valid(n)) this.apply(n); },
      get: (id) => notes.get(id),
      /** Newest first. */
      list: () => [...notes.values()].sort((a, b) => (b.ts || 0) - (a.ts || 0)),
      lines(n) {
        const r = n.result || {};
        return { observed: texts(r.observed), interpretation: texts(r.interpretation), lookups: Array.isArray(r.lookups) ? r.lookups.length : 0, auto: r.autoAction || null, error: str(n.error) };
      },
      /** One short line for the alert row. */
      summary(n) {
        const l = this.lines(n);
        if (l.error) return `no pudo analizarlo (${l.error})`;
        const first = l.interpretation[0] || l.observed[0] || 'sin conclusiones';
        return first.length > 160 ? first.slice(0, 159) + '…' : first;
      },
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
    const focusInput = (p) => setTimeout(() => { try { (p.mode === 'say' ? p.u.sayInput : p.u.input).focus({ preventScroll: true }); } catch (e) { /* no focus in this environment */ } }, 0);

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
    // Enter travels separately from text. Output quiet and elapsed time are only heuristics: neither proves that
    // a TUI has accepted a paste. Never retry Enter, which could approve an unrelated prompt.
    const SUBMIT_DELAY_MS = 150;
    /** Hablar: write to the card's own live terminal. `data` is one write or a list of writes sent in order, each
     *  after the terminal has settled. `keep` is the message to log (none for lone keys). */
    async function say(p, data, keep, note) {
      const target = sayTarget(p); // looked up at send time: never a terminal chosen earlier
      if (!target || p.sayBusy || !data) return false;
      p.sayBusy = true; p.sayError = null; p.sayNote = ''; render(p);
      try {
        const writes = Array.isArray(data) ? data : [data];
        let startedAt;
        const sessionId = p.info.sessionId, token = p.token;
        // Snapshot the console run before the first asynchronous write, not after a possible relink.
        const owner = terms.owner(target, sessionId);
        if (!owner || !(await terms.sameOwner(owner)) || p.token !== token || sayTarget(p)?.id !== target.id || p.info?.sessionId !== sessionId) {
          throw new Error('No se pudo confirmar la sesión de la terminal.');
        }
        for (let i = 0; i < writes.length; i++) {
          if (i) {
            await terms.settle(target.id, startedAt, SUBMIT_DELAY_MS, writes[0]);
            const valid = await terms.sameOwner(owner);
            const current = sayTarget(p);
            if (!valid || p.token !== token || !current || current.id !== target.id || p.info?.sessionId !== sessionId) {
              throw new Error('La sesión de la terminal cambió; no se envió Enter.');
            }
          }
          await terms.write(target.id, writes[i], owner);
          if (!i) startedAt = Date.now();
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
        const keep = u.log.scrollTop;
        u.log.replaceChildren(...list.map((e, n) => entryNode(p, e, n === list.length - 1)));
        u.log.hidden = !list.length;
        u.log.scrollTop = keep;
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
        if (refocus) setTimeout(() => { try { ta.focus({ preventScroll: true }); if (caret) ta.setSelectionRange(caret[0], caret[1]); } catch (e) { /* no focus in this environment */ } }, 0);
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
    const NO_PROGRAMS = 'No hay ningún programa disponible: instala Gentle Shell, Claude Code, Codex, OpenCode o Antigravity CLI para crear una terminal.';
    // "Continuar aquí": which hosted program continues a card's session. The host decides what to run;
    // this only picks the program id. Gentle Shell cards (source) are Pi sessions whatever model they use.
    const RESUME_PROGRAM = { claude: 'claude', codex: 'codex', opencode: 'opencode', agy: 'agy' };
    const RESUME_LABEL = { 'gentle-shell': 'Gentle Shell', claude: 'Claude Code', codex: 'Codex', opencode: 'OpenCode', agy: 'Antigravity CLI' };
    // Same shape the host accepts (8..128 of A-Za-z0-9._-, no leading - or ., no ..); the host validates again.
    const resumeIdOk = (id) => typeof id === 'string' && /^[A-Za-z0-9._-]{8,128}$/.test(id) && !/^[-.]/.test(id) && !id.includes('..');
    const resumeRawId = (card) => (card && card.agent === 'agy' && typeof card.sessionId === 'string' ? card.sessionId.replace(/^agy:/, '') : card?.sessionId);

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
      d.program.addEventListener('change', () => drawStartLabel());
      d.start = button('td-start', 'Nueva terminal', () => spawnNew());
      d.reason = el('p', 'td-reason'); d.reason.setAttribute('id', 'td-reason'); d.reason.setAttribute('aria-live', 'polite');
      d.start.setAttribute('aria-describedby', 'td-reason');
      d.error = el('p', 'td-error'); d.error.setAttribute('aria-live', 'polite');
      const head = el('div', 'td-head');
      head.append(el('h2', '', 'Terminales'), button('td-close', 'Cerrar', () => setDock(false)));
      const form = el('div', 'td-new');
      const row = el('div', 'td-row'); row.append(d.path, d.start);
      form.append(el('h3', 'td-form-title', 'Crear una consola o terminal'), lab('Programa', d.program), lab('Carpeta', d.folders), row, d.reason, lab('Título', d.title));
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
      // An agent started from a console runs inside it: say which one.
      const inside = (Array.isArray(x.agents) ? x.agents : []).filter((a) => a && a.endedMs == null && typeof a.agent === 'string').map((a) => a.agent);
      if (x.alive && inside.length) {
        const chip = el('span', 'td-agent', `▸ ${inside.join(', ')}`);
        chip.title = 'Agente en ejecución dentro de esta consola';
        meta.append(chip);
      } else if (x.alive && x.program === 'shell' && Array.isArray(x.agents)) {
        const ended = x.agents.filter((a) => a && a.endedMs != null && typeof a.agent === 'string').at(-1);
        if (ended) meta.append(el('span', 'td-agent', `Finalizó: ${ended.agent}`));
      }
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
      // The console is what opens by default: from it any agent starts by typing its name.
      d.program.value = progs.some((p) => p.id === keep) ? keep : (progs.find((p) => p.id === 'shell') || progs[0])?.id || '';
      const pick = d.folders.value;
      const opts = [Object.assign(el('option', '', s.projects.length ? 'Carpetas de proyectos conocidas…' : 'No hay carpetas de proyectos conocidas'), { value: '' })];
      for (const p of s.projects) {
        const o = el('option', '', baseName(p.project) || p.project);
        o.value = p.project; o.setAttribute('title', p.project);
        opts.push(o);
      }
      d.folders.replaceChildren(...opts);
      d.folders.value = s.projects.some((p) => p.project === pick) ? pick : '';
      if (!d.path.value && s.projects.length) d.path.value = s.projects[0].project;
      drawStartLabel();
      d.start.disabled = s.starting || !progs.length;
      d.reason.textContent = progs.length ? '' : (s.programs ? NO_PROGRAMS : 'Buscando los programas instalados…');
    }
    function drawStartLabel() {
      if (d.start) d.start.textContent = d.program.value === 'shell' ? 'Abrir consola' : 'Nueva terminal';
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
      if (!card || card.isSub || !card.sessionId || !card.project || !resumeIdOk(resumeRawId(card))) return null;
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
      const fail = (text) => { closeUsagePop(); setDock(true); showDockError(text); };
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
      v.ask.title = 'Preguntar a AGY sobre esta sesión';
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
      t.onScroll?.(() => {
        if (!outputBusy || restoringOutput || !outputViewport) return;
        const buffer = t.buffer.active;
        // A growing base at the bottom is xterm following output, not reader navigation.
        if (!(buffer.baseY > outputViewport.base && buffer.viewportY === buffer.baseY)) {
          outputViewport.line = buffer.viewportY;
        }
        outputViewport.base = buffer.baseY;
      });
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
    let outputViewport = null, restoringOutput = false;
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
        const buffer = v.term.buffer?.active;
        outputViewport = buffer ? { line: buffer.viewportY, base: buffer.baseY } : null;
        try { v.term.write(item.data, () => {
          if (item.token === v.token && outputViewport) {
            restoringOutput = true;
            try { v.term.scrollToLine(outputViewport.line); } finally { restoringOutput = false; }
          }
          outputViewport = null;
          outputBusy = false;
          pumpOutput();
        }); }
        catch (e) { outputViewport = null; outputBusy = false; continue; }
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
      askAboutCard(card);
      closeView(); // the process keeps running while the question opens in AETHER
      schedule();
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
      write: (id, data, owner) => call('term_write', { id, data: toB64(data), expectedOwner: { sessionId: owner.sessionId, ...(owner.run ? { runId: owner.run.runId } : {}) } }),
      // Console run identity is distinct from the terminal identity, which survives agent exit and relaunch.
      owner(target, sessionId) {
        if (!target || !target.alive || target.linkedSessionId !== sessionId || typeof target.startedMs !== 'number') return null;
        let run = null;
        if (target.program === 'shell') {
          const active = (target.agents || []).filter(a => a && a.endedMs == null && a.sessionId === sessionId);
          if (active.length !== 1 || typeof active[0].runId !== 'string' || !active[0].runId) return null;
          run = { runId: active[0].runId };
        }
        return { id: target.id, program: target.program, startedMs: target.startedMs, sessionId, run };
      },
      async sameOwner(owner) {
        const list = await call('term_sessions');
        const x = Array.isArray(list) ? list.find(i => i && i.id === owner.id) : null;
        const fresh = this.owner(x, owner.sessionId);
        return !!fresh && fresh.program === owner.program && fresh.startedMs === owner.startedMs &&
          JSON.stringify(fresh.run) === JSON.stringify(owner.run);
      },
      /** A bounded delay plus output quiet reduces paste/Enter conflation; it is not an acceptance acknowledgement. */
      async settle(id, since, fallbackMs, text) {
        const QUIET_MS = 250, ECHO_WAIT_MS = 1200, MAX_MS = 4000, POLL_MS = 80;
        const minWait = new TextEncoder().encode(text).length >= 1024 ? 3000 : 0;
        let echoed = false;
        for (;;) {
          let idle = null;
          try {
            const list = await call('term_sessions');
            const x = Array.isArray(list) ? list.find((i) => i && i.id === id) : null;
            if (x && typeof x.idleMs === 'number') idle = x.idleMs;
          } catch (e) { /* treated like an unknown idle time */ }
          const waited = Date.now() - since;
          if (idle === null) { await new Promise((r) => setTimeout(r, Math.max(fallbackMs, minWait - waited))); return; }
          if (idle < waited) echoed = true;
          if (waited >= minWait && echoed && idle >= QUIET_MS) return;
          if (waited >= Math.max(minWait, echoed ? MAX_MS : ECHO_WAIT_MS)) return;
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
    if (diffView) document.body.append(diffView.node);
    $('usage').addEventListener('click', () => { terms.closeDock(); usageOpen = !usageOpen; drawUsagePop(); });
    $('terminals')?.addEventListener('click', () => { if (terms.toggleDock()) { closeUsagePop(); } });
    registerCardAction({
      id: 'ask', label: aetherView.focusSession ? 'Preguntar a AETHER' : 'Preguntar',
      when: (card) => !!card.sessionId,
      run: (card) => { if (aetherView.focusSession) askAboutCard(card); else { cardAsk.toggle(card.key); schedule(); } },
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
    if (tauri) {
      registerCardAction({
        id: 'hide', label: 'Ocultar',
        when: (card) => !!card.sessionId && !card.isSub,
        run: (card) => { hiddenAgents.hide(card.sessionId); },
      });
      registerCardAction({
        id: 'delete', label: 'Borrar',
        when: (card) => !!card.sessionId && !card.isSub,
        run: (card) => { hiddenAgents.ask(card.sessionId); },
      });
    }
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
      run: (card) => { const x = terms.hostedFor(card.sessionId); if (x) { closeUsagePop(); terms.askStop(x.id); } },
    });
    $('view')?.addEventListener('keydown', (e) => {
      const t = e.target;
      if (e.key === '?' && t && (t.className || '').split(' ').includes('scard') && t.dataset.card) { if (aetherView.focusSession) askAboutCardKey(t.dataset.card); else { cardAsk.toggle(t.dataset.card); schedule(); } }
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
    $('clear').addEventListener('click', async () => { cardAsk.clear(); await tauri.core.invoke('clear_events'); resetAll(); });
    await tauri.event.listen('agent-event', (e) => onLive(e.payload));
    await tauri.event.listen('observer://status', (e) => { observerEvents++; setObserverView(e.payload); });
    // The observer restarted or cleared: its history arrives again, so drop ours. Not `clear_events`: that would wipe the observer's store.
    await tauri.event.listen('radar://events-reset', () => { resetAll(); schedule(); });
    await tauri.event.listen('aether://event', (e) => { aetherPending.apply(e.payload); aetherAsk.apply(e.payload); aetherView.onEvent(e.payload); });
    if (verifyReceipts) {
      await tauri.event.listen('verify://receipt', (e) => verifyReceipts.onReceipt(e.payload));
      await tauri.event.listen('verify://state', (e) => verifyReceipts.onState(e.payload));
      verifyReceipts.load();
    }
    await tauri.event.listen('radar://alert', (e) => { if (radarAlerts.apply(e.payload)) { views[current]?.update(); schedule(); } });
    try { radarAlerts.reset(await tauri.core.invoke('monitor_alerts')); } catch (e) { /* older backend: no alerts */ }
    await tauri.event.listen('radar://jarvis', (e) => { if (jarvisNotes.apply(e.payload)) { aetherView.refreshNotes && aetherView.refreshNotes(); views[current]?.update(); schedule(); } });
    try { jarvisNotes.reset(await tauri.core.invoke('jarvis_notes')); } catch (e) { /* older backend: no notes */ }
    await terms.start();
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
    deepseek.reload();
    setInterval(() => deepseek.reload(), 60000); // the files also change while no event reaches this window
    drawUsagePop();
    refreshObserver();
    // Client mode only: the pushed event carries the last change, not the last poll, so freshness needs the command.
    setInterval(() => { if (observerView?.mode === 'client') refreshObserver(); }, OBSERVER_POLL_MS);
    const recent = await tauri.core.invoke('get_recent');
    for (const ev of recent) ingest(ev);
    schedule();
    hiddenAgents.refresh();

    let previousStates = sessionStates();
    setInterval(() => {
      const states = sessionStates();
      if (states !== previousStates) { previousStates = states; views[current]?.update(); drawHud(); }
      views[current]?.tick();
    }, 500); // elapsed timers, growing bars and quiet-expiry card actions
    setInterval(drawObserver, 500); // the age in the badge title and its 15 s stale threshold
  }

  init();
})();
