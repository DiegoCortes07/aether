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
  const MAX_ALL = 3000;
  const STALE_MS = 15 * 60 * 1000; // a session silent this long is shown as idle
  const MAX_LIVE_LINES = 3;
  const LANE_WINDOWS = [[2, '2 min'], [5, '5 min'], [10, '10 min'], [30, '30 min']];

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
  const fmtClock = (ms) => {
    const s = Math.max(0, Math.floor(ms / 1000));
    return `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
  };
  const fmtAgo = (ts) => {
    const s = Math.max(0, Math.round((Date.now() - ts) / 1000));
    if (s < 5) return 'just now';
    if (s < 60) return `${s}s ago`;
    if (s < 3600) return `${Math.floor(s / 60)}m ago`;
    return `${Math.floor(s / 3600)}h ago`;
  };
  const baseName = (p) => (p ? p.split(/[\\/]/).filter(Boolean).pop() : '');
  const hueOf = (id) => AGENTS.find((a) => a.id === id)?.hue || 'var(--muted)';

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


  // ===== data model ==============================================================
  // Per agent: sessions (live state), feed (ordered items), open (running tools by call id),
  // think (model-call spans). Views read this; they never own data.
  const store = new Map(AGENTS.map((meta) => [meta.id, {
    meta, sessions: new Map(), total: 0, feed: [], open: new Map(), think: [], perms: [],
  }]));
  const usage = new Map(); // agent id -> PlanUsage (5-hour and weekly windows)
  const all = []; // lightweight copy of every event, for the sparkline and history drawer
  const seen = new Set();
  let seq = 0;
  let curSrc = null; // source of the event being ingested
  let paused = false;
  let buffered = [];

  function nextState(kind, prev) {
    switch (kind) {
      case 'session.start': case 'turn.end': case 'session.end': case 'error': return 'idle';
      case 'permission.request': return 'waiting';
      case 'prompt': case 'tool.start': case 'tool.end': case 'subagent.start':
      case 'subagent.end': case 'model.call': case 'message': return 'active';
      default: return prev;
    }
  }

  function trackSession(a, ev) {
    const s = a.sessions.get(ev.sessionId) || { state: 'idle', running: new Map(), generatingSince: null, ts: ev.ts };
    s.state = nextState(ev.kind, s.state);
    s.ts = ev.ts;
    s.project = ev.project || s.project;
    const key = ev.callId || ev.id;
    switch (ev.kind) {
      case 'prompt': s.running.clear(); s.generatingSince = ev.ts; s.turnStart = ev.ts; break;
      case 'model.call':
        s.model = ev.model || s.model;
        s.generatingSince = ev.status === 'ok' ? null : ev.ts;
        break;
      case 'tool.start':
        s.generatingSince = null;
        s.running.set(key, { label: `${ev.tool || 'tool'} ${ev.detail || ''}`.trim(), ts: ev.ts });
        break;
      case 'subagent.start': s.running.set(key, { label: `subagent ${ev.tool || ''}`.trim(), ts: ev.ts }); break;
      case 'tool.end': case 'subagent.end': s.running.delete(key); break;
      case 'permission.request':
        s.running.set('perm:' + key, { label: `waiting for you: ${ev.tool || ''} ${ev.detail || ''}`.trim(), ts: ev.ts, wait: true });
        break;
      case 'turn.end': case 'session.end': case 'error': s.running.clear(); s.generatingSince = null; break;
      default: break;
    }
    if (ev.kind === 'tool.start' || ev.kind === 'tool.end') {
      for (const k of [...s.running.keys()]) if (k.startsWith('perm:')) s.running.delete(k);
    }
    a.sessions.set(ev.sessionId, s);
    return s;
  }

  function pushItem(a, item) {
    item.id = item.id || `i${++seq}`;
    if (item.src === undefined) item.src = curSrc;
    item.rev = 0;
    a.feed.push(item);
    if (a.feed.length > MAX_FEED) a.feed.shift();
    return item;
  }

  function closeThink(a, sid, ts) {
    for (const t of a.think) if (t.sid === sid && t.end == null) t.end = ts;
  }

  function updateFeed(a, s, ev) {
    const sid = ev.sessionId;
    switch (ev.kind) {
      case 'prompt': pushItem(a, { type: 'prompt', ts: ev.ts, sid, text: ev.text }); closeThink(a, sid, ev.ts); break;
      case 'model.call':
        closeThink(a, sid, ev.ts);
        if (ev.status !== 'ok') {
          a.think.push({ id: `t${++seq}`, type: 'think', sid, start: ev.ts, end: null, model: ev.model });
          if (a.think.length > 200) a.think.shift();
        }
        break;
      case 'message':
        pushItem(a, { type: 'message', ts: ev.ts, text: ev.text, detail: ev.detail, sub: ev.tool === 'subagent', model: ev.model });
        break;
      case 'tool.start': case 'subagent.start': {
        closeThink(a, sid, ev.ts);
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
        const it = a.open.get(ev.callId || '');
        if (it) {
          it.end = ev.ts; it.status = ev.status || 'ok'; it.durationMs = ev.durationMs; it.rev++;
          a.open.delete(it.callId);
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
        closeThink(a, sid, ev.ts);
        pushItem(a, { type: 'turn', ts: ev.ts, took: s.turnStart ? ev.ts - s.turnStart : null });
        break;
      }
      case 'session.end': closeThink(a, sid, ev.ts); break;
      case 'error': closeThink(a, sid, ev.ts); pushItem(a, { type: 'error', ts: ev.ts }); break;
      default: break;
    }
  }

  function ingest(ev) {
    if (seen.has(ev.id)) return; // can arrive both live and in the initial snapshot
    seen.add(ev.id);
    const a = store.get(ev.agent);
    if (!a) return;
    a.total += 1;
    all.push({ ts: ev.ts, agent: ev.agent, kind: ev.kind, tool: ev.tool, detail: ev.detail });
    if (all.length > MAX_ALL) all.shift();
    const s = trackSession(a, ev);
    curSrc = ev.source || null;
    updateFeed(a, s, ev);
  }

  function effectiveState(s) { return Date.now() - s.ts > STALE_MS ? 'idle' : s.state; }

  /** Everything a view needs to say about one agent right now. */
  function agentNow(a) {
    const sessions = [...a.sessions.values()];
    let state = 'none';
    if (sessions.some((s) => effectiveState(s) === 'waiting')) state = 'waiting';
    else if (sessions.some((s) => effectiveState(s) === 'active')) state = 'active';
    else if (sessions.length) state = 'idle';
    const lines = [];
    for (const s of sessions) {
      if (effectiveState(s) === 'idle') continue;
      for (const r of s.running.values()) lines.push({ cls: r.wait ? 'wait' : '', label: r.label, since: r.ts });
      if (!s.running.size && s.generatingSince) {
        lines.push({ cls: 'think', label: `thinking${s.model ? ' · ' + s.model : ''}…`, since: s.generatingSince });
      }
    }
    lines.sort((x, y) => y.since - x.since);
    const latest = sessions.slice().sort((x, y) => y.ts - x.ts)[0];
    const busy = sessions.filter((s) => effectiveState(s) !== 'idle').length;
    return { state, lines, latest, busy, sessions: sessions.length };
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
          const n = el('div', 'msg' + (it.sub ? ' sub' : ''));
          if (it.text) n.append(renderMarkdown(it.text));
          else { n.classList.add('hint'); n.textContent = `${it.detail || 'text'} written (hidden — turn on “Show text”)`; }
          return n;
        }
        case 'tool': {
          const n = el('div', 'tool');
          n.dataset.status = it.status;
          n.dataset.k = toolKind(it.tool);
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
        case 'turn': return el('div', 'divider', `turn finished · ${fmtTime(it.ts)}${it.took ? ' · ' + fmtElapsed(it.took) : ''}`);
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
      title.append(lampSlot, el('span', 'name', a.meta.label), el('span', 'state'));
      head.append(title, el('div', 'col-sub'));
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
          n = renderItem(it, a.meta.hue); n.dataset.rev = it.rev; v.nodes.set(it.id, n); body.append(n);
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

  // ===== view: lanes =============================================================
  const lanes = (() => {
    let root; let selected = null; let windowMin = Number(localStorage.getItem('laneWindow')) || 5;

    function pack(items) {
      const rows = [];
      for (const it of items) {
        let r = rows.findIndex((last) => last <= it.t0);
        if (r < 0) { r = rows.length; rows.push(0); }
        rows[r] = it.t1;
        it.row = r;
      }
      return Math.max(1, rows.length);
    }

    function findSelected() {
      if (!selected) return null;
      for (const a of store.values()) {
        const f = a.feed.find((i) => i.id === selected) || a.think.find((i) => i.id === selected);
        if (f) return { a, it: f };
      }
      return null;
    }

    function detailNode() {
      const box = el('div', 'detail');
      const sel = findSelected();
      if (!sel) { box.append(el('p', 'detail-empty', 'Click a bar or a diamond to see what it was.')); return box; }
      const { a, it } = sel;
      const dl = el('dl');
      const row = (k, v) => { if (v) { dl.append(el('dt', 'k', k), el('dd', '', v)); } };
      row('Agent', a.meta.label);
      if (it.type === 'tool') {
        row('Tool', it.tool);
        row('What', it.detail);
        row('Started', fmtTime(it.ts));
        row('Took', it.end ? fmtDur(it.durationMs ?? it.end - it.ts) : `${fmtElapsed(Date.now() - it.ts)} so far`);
        row('Result', it.status === 'pending' ? 'running' : it.status);
      } else if (it.type === 'think') {
        row('Model call', it.model || 'model');
        row('Started', fmtTime(it.start));
        row('Took', it.end ? fmtElapsed(it.end - it.start) : `${fmtElapsed(Date.now() - it.start)} so far`);
      } else if (it.type === 'message') {
        row('Wrote', fmtTime(it.ts));
        if (it.model) row('Model', it.model);
        dl.append(el('p', 'says', it.text || `${it.detail || 'text'} (hidden — turn on “Show text”)`));
      }
      box.append(dl);
      return box;
    }

    function draw() {
      const now = Date.now();
      const win = windowMin * 60000;
      const t0 = now - win;
      const pct = (t) => `${Math.max(0, Math.min(100, ((t - t0) / win) * 100))}%`;
      const wrap = root.querySelector('.lane-wrap');
      const keepScroll = wrap.scrollTop;
      const laneNodes = [];

      for (const a of store.values()) {
        const items = [];
        for (const it of a.feed) {
          if (it.type !== 'tool') continue;
          const end = it.end ?? now;
          if (end < t0) continue;
          items.push({ it, t0: Math.max(it.ts, t0), t1: end, kind: 'tool' });
        }
        for (const t of a.think) {
          const end = t.end ?? now;
          if (end < t0) continue;
          items.push({ it: t, t0: Math.max(t.start, t0), t1: end, kind: 'think' });
        }
        items.sort((x, y) => x.t0 - y.t0);
        const rows = pack(items);
        const lane = el('div', 'lane');
        lane.style.setProperty('--hue', a.meta.hue);
        const label = el('div', 'lane-label');
        label.append(lamp(agentNow(a).state, a.meta.hue), el('span', '', a.meta.label));
        const track = el('div', 'track');
        track.style.height = `${rows * 28 + 24}px`;

        for (const x of items) {
          const b = el('button', 'bar');
          b.type = 'button';
          b.dataset.id = x.it.id;
          if (selected === x.it.id) b.dataset.sel = '1';
          b.style.left = pct(x.t0);
          b.style.width = `calc(${pct(x.t1)} - ${pct(x.t0)})`;
          b.style.top = `${18 + x.row * 28}px`;
          if (x.kind === 'think') {
            b.classList.add('think');
            b.textContent = 'thinking';
          } else {
            b.textContent = `${x.it.tool || 'tool'} ${x.it.detail || ''}`.trim();
            b.title = b.textContent;
            if (x.it.end == null) b.classList.add('running');
            if (x.it.status === 'error') b.classList.add('fail');
          }
          track.append(b);
        }
        for (const it of a.feed) {
          if (it.type !== 'message' || it.ts < t0) continue;
          const m = el('button', 'mk');
          m.type = 'button';
          m.dataset.id = it.id;
          m.title = it.text ? it.text.slice(0, 80) : 'wrote text';
          if (selected === it.id) m.dataset.sel = '1';
          m.style.left = pct(it.ts);
          m.style.top = '5px';
          track.append(m);
        }
        lane.append(label, track);
        laneNodes.push(lane);
      }

      const axis = el('div', 'axis');
      for (let i = 0; i <= 5; i++) {
        const ms = win - (win / 5) * i;
        const sp = el('span', '', i === 5 ? 'now' : `-${ms < 120000 ? Math.round(ms / 1000) + 's' : Math.round(ms / 60000) + 'm'}`);
        sp.style.left = `${i * 20}%`;
        axis.append(sp);
      }
      wrap.replaceChildren(...laneNodes);
      wrap.scrollTop = keepScroll;
      const old = root.querySelector('.axis');
      old.replaceWith(axis);
      const det = root.querySelector('.detail');
      det.replaceWith(detailNode());
    }

    return {
      mount(r) {
        root = el('div', 'lanes');
        const bar = el('div', 'lanes-bar');
        const sel = el('select');
        sel.setAttribute('aria-label', 'Time window');
        for (const [m, label] of LANE_WINDOWS) {
          const o = el('option', '', label); o.value = String(m); if (m === windowMin) o.selected = true; sel.append(o);
        }
        sel.addEventListener('change', () => { windowMin = Number(sel.value); localStorage.setItem('laneWindow', sel.value); draw(); });
        bar.append(document.createTextNode('Showing the last '), sel, document.createTextNode(' · bars grow while a tool runs'));
        root.append(bar, el('div', 'axis'), el('div', 'lane-wrap'), el('div', 'detail'));
        root.addEventListener('pointerdown', (e) => {
          if (e.target.closest('select')) return;
          const t = e.target.closest('[data-id]');
          selected = t ? t.dataset.id : null;
          draw();
        });
        r.replaceChildren(root);
        draw();
      },
      update: () => draw(),
      tick: () => draw(),
    };
  })();

  // ===== view: board =============================================================
  const board = (() => {
    let root; let drawerOpen = false; let refs = [];

    function sparkline(agentId, hue) {
      const sp = el('span', 'spark');
      sp.style.setProperty('--hue', hue);
      const now = Date.now();
      const counts = new Array(20).fill(0);
      for (const e of all) {
        if (e.agent !== agentId) continue;
        const idx = 19 - Math.floor((now - e.ts) / 15000);
        if (idx >= 0 && idx < 20) counts[idx] += 1;
      }
      for (const n of counts) {
        const i = el('i'); i.dataset.n = String(n); i.style.height = `${Math.min(24, 2 + n * 5)}px`; sp.append(i);
      }
      return sp;
    }

    function sentenceFor(now) {
      const first = now.lines[0];
      if (now.state === 'none') return ['No signal yet'];
      if (first) {
        if (first.cls === 'wait') return ['Needs you: ', el('span', 'cmd', first.label.replace('waiting for you: ', ''))];
        if (first.cls === 'think') return ['Thinking…'];
        return ['Running ', el('span', 'cmd', first.label)];
      }
      return [now.latest ? `Idle since ${fmtAgo(now.latest.ts)}` : 'Idle'];
    }

    function drawerNode() {
      const d = el('aside', 'drawer');
      d.append(el('h2', '', 'History'));
      for (const e of all.slice(-80).reverse()) {
        const r = el('div', 'hist');
        r.style.setProperty('--hue', hueOf(e.agent));
        const w = el('span', 'w');
        w.append(el('b', '', AGENTS.find((a) => a.id === e.agent)?.label || e.agent),
          document.createTextNode(`${KIND_TEXT[e.kind] || e.kind}${e.tool ? ' · ' + e.tool : ''}${e.detail ? ' ' + e.detail : ''}`));
        r.append(el('span', 't', fmtTime(e.ts)), w);
        d.append(r);
      }
      if (!all.length) d.append(el('p', 'detail-empty', 'No activity yet.'));
      return d;
    }

    function draw() {
      const oldScroll = root.querySelector('.drawer')?.scrollTop || 0;
      refs = [];
      const main = el('div', 'board-main');
      for (const a of store.values()) {
        const now = agentNow(a);
        const row = el('div', 'brow');
        row.dataset.state = now.state;
        row.style.setProperty('--hue', a.meta.hue);
        const timer = el('div', 'timer', now.lines[0] ? fmtClock(Date.now() - now.lines[0].since) : '');
        const sentence = el('div', 'now');
        sentence.replaceChildren(...sentenceFor(now));
        row.append(lamp(now.state, a.meta.hue), el('div', 'who', a.meta.label), timer, sentence);
        const meta = el('div', 'meta');
        meta.append(sparkline(a.meta.id, a.meta.hue),
          el('span', '', `${a.total} ${a.total === 1 ? 'event' : 'events'}${now.lines.length > 1 ? ` · ${now.lines.length} running` : ''}`));
        row.append(meta);
        main.append(row);
        refs.push({ a, timer, sentence });
      }
      const foot = el('div', 'board-foot');
      const btn = el('button', 'btn', drawerOpen ? 'Hide history' : 'History');
      btn.type = 'button';
      btn.setAttribute('aria-pressed', String(drawerOpen));
      btn.addEventListener('click', () => { drawerOpen = !drawerOpen; draw(); });
      foot.append(btn);
      main.append(foot);
      root.replaceChildren(main, ...(drawerOpen ? [drawerNode()] : []));
      const dr = root.querySelector('.drawer');
      if (dr) dr.scrollTop = oldScroll;
    }

    return {
      mount(r) { root = el('div', 'board'); r.replaceChildren(root); draw(); },
      update: () => draw(),
      // Only text changes between events, so the controls are never rebuilt under the pointer.
      tick() {
        for (const r of refs) {
          const now = agentNow(r.a);
          r.timer.textContent = now.lines[0] ? fmtClock(Date.now() - now.lines[0].since) : '';
          r.sentence.replaceChildren(...sentenceFor(now));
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

  /** One meter per window; `compact` drops the agent heading (used inside the Thread rail). */
  function usageNode(compact) {
    const box = el('div', 'usage');
    const now = Date.now();
    // OpenCode has no plan-usage source, so it is not listed.
    for (const meta of AGENTS.filter((m) => m.id !== 'opencode')) {
      const u = usage.get(meta.id);
      if (compact && !u) continue;
      const sec = el('div', 'u-agent');
      sec.style.setProperty('--hue', meta.hue);
      const head = el('div', 'u-head');
      head.append(el('b', '', meta.label), el('span', 'u-plan', u && u.plan ? u.plan : ''));
      sec.append(head);
      if (!u) {
        sec.append(el('p', 'u-none', meta.id === 'agy'
          ? 'Not available yet. Antigravity has no supported way to read its quota.'
          : meta.id === 'claude'
            ? 'Waiting for Claude Code. Add the status line from the README (docs/claude-statusline.json).'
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
        const left = expired ? 'window reset' : w.resetsAt ? `resets in ${fmtIn(w.resetsAt - now)}` : '';
        row.append(el('span', 'u-lbl', w.label), el('span', 'u-pct', expired ? '—' : `${Math.round(w.usedPercent)}%`), bar, el('span', 'u-left', left));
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
    let root; let scroller; let railBox; const unfolded = new Set();

    function buildGroups() {
      const merged = [];
      for (const a of store.values()) for (const it of a.feed) merged.push({ a, it });
      merged.sort((x, y) => x.it.ts - y.it.ts);
      const groups = [];
      const openBy = new Map(); // agent -> its current (not yet finished) group
      for (const { a, it } of merged) {
        let cur = openBy.get(a);
        if (!cur || cur.closed || it.type === 'prompt') {
          cur = { id: it.id, a, ts: it.ts, src: it.src, msgs: [], tools: [], asks: [], took: null, live: [], closed: false };
          groups.push(cur);
          openBy.set(a, cur);
          if (it.type === 'prompt') cur.prompt = it;
        }
        if (it.type === 'message') cur.msgs.push(it);
        else if (it.type === 'tool' && it.status !== 'pending') cur.tools.push(it);
        else if (it.type === 'ask') cur.asks.push(it);
        else if (it.type === 'turn') { cur.took = it.took; cur.closed = true; }
        else if (it.type === 'error') cur.failed = true;
      }
      const shown = groups.slice(-60);
      // Running work goes into that agent's open group, or starts a new one at the end.
      const states = new Map([...store.values()].map((a) => [a, agentNow(a)]));
      const busy = [...store.values()].filter((a) => states.get(a).lines.some((l) => l.cls !== 'wait'))
        .sort((x, y) => states.get(x).lines[0].since - states.get(y).lines[0].since);
      for (const a of busy) {
        const lines = states.get(a).lines;
        const mine = [...shown].reverse().find((g) => g.a === a);
        if (mine && !mine.closed) mine.live = lines;
        else shown.push({ id: 'live-' + a.meta.id, a, ts: lines[0].since, msgs: [], tools: [], asks: [], took: null, live: lines, closed: false });
      }
      return shown;
    }

    function chip(text, cls) { return el('span', 'chip' + (cls ? ' ' + cls : ''), text); }

    function renderGroup(g) {
      const wrap = el('div', 'tg');
      wrap.style.setProperty('--hue', g.a.meta.hue);
      const head = el('div', 'th');
      const who = el('b');
      who.append(el('i'), document.createTextNode(g.a.meta.label));
      head.append(who, el('span', 'tt', fmtHM(g.ts)));
      if (g.src) head.append(el('span', 'via', SOURCE_NAME[g.src] || g.src));
      const body = el('div', 'tbody');
      if (g.prompt && g.prompt.text) body.append(promptNode(g.prompt));

      for (const m of g.msgs) {
        if (m.text) {
          const box = el('div', 'tmsg' + (m.sub ? ' sub' : ''));
          box.append(renderMarkdown(m.text));
          body.append(box);
        } else {
          body.append(el('div', 'tmsg hint', `${m.detail || 'text'} written (hidden: turn on “Show text”)`));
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

    function draw() {
      const stick = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 60;
      const keep = scroller.scrollTop;
      const nodes = [];
      const groups = buildGroups();
      for (const g of groups) {
        nodes.push(renderGroup(g));
        if (g.closed) nodes.push(el('div', 'tturn', `turn finished${g.took ? ' · ' + fmtElapsed(g.took) : ''}`));
      }
      if (!groups.length) nodes.push(el('p', 'tempty', 'Nothing yet. Start an agent and what it does will show up here.'));
      scroller.replaceChildren(...nodes);
      scroller.scrollTop = stick ? scroller.scrollHeight : keep;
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
      if (usage.size) {
        rows.push(el('h2', 'u-title', 'Plan usage'));
        rows.push(usageNode(true));
      }
      railBox.replaceChildren(...rows);
    }

    return {
      mount(r) {
        root = el('div', 'thread');
        scroller = el('div', 'tscroll');
        railBox = el('aside', 'rail');
        root.append(scroller, railBox);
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
  const views = { thread, columns, lanes, board, compact };
  const FULL_VIEWS = ['thread', 'columns', 'lanes', 'board'];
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
      a.sessions.clear(); a.total = 0; a.feed = []; a.open.clear(); a.think = []; a.perms = [];
    }
    all.length = 0; seen.clear(); buffered = [];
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
    if (usageOpen) pop.replaceChildren(el('h2', '', 'Plan usage'), usageNode(false));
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
    const showText = $('show-text');
    showText.checked = localStorage.getItem('showText') === '1';
    await tauri.core.invoke('set_capture_text', { on: showText.checked });
    showText.addEventListener('change', async () => {
      localStorage.setItem('showText', showText.checked ? '1' : '0');
      await tauri.core.invoke('set_capture_text', { on: showText.checked });
    });
    await tauri.event.listen('agent-event', (e) => onLive(e.payload));
    // The glass window was closed (button or window controls): come back to the last full view.
    await tauri.event.listen('glass-closed', () => setView(lastFull));
    await tauri.event.listen('usage-update', (e) => { usage.set(e.payload.agent, e.payload); drawUsagePop(); schedule(); });
    for (const u of await tauri.core.invoke('get_usage')) usage.set(u.agent, u);
    drawUsagePop();
    const recent = await tauri.core.invoke('get_recent');
    for (const ev of recent) ingest(ev);
    if (recent.length || usage.size) schedule();

    setInterval(() => views[current]?.tick(), 500); // elapsed timers, growing bars
  }

  init();
})();
