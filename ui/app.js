(() => {
  'use strict';

  const AGENTS = [
    { id: 'claude', label: 'Claude Code', color: 'var(--claude)' },
    { id: 'codex', label: 'Codex', color: 'var(--codex)' },
    { id: 'opencode', label: 'OpenCode', color: 'var(--opencode)' },
    { id: 'agy', label: 'Antigravity', color: 'var(--agy)' },
  ];
  const MAX_ROWS = 600;
  const STATE_TEXT = {
    none: 'no signal yet',
    active: 'working',
    waiting: 'needs you',
    idle: 'idle',
  };
  const KIND_TEXT = {
    'session.start': 'session start',
    'session.end': 'session end',
    prompt: 'prompt sent',
    'model.call': 'model call',
    'tool.start': 'tool start',
    'tool.end': 'tool end',
    'subagent.start': 'subagent start',
    'subagent.end': 'subagent end',
    'permission.request': 'permission asked',
    'turn.end': 'turn finished',
    error: 'error',
  };

  // agent id -> { sessions: Map(sessionId -> {state, ts, now, project}), total }
  const agents = new Map(AGENTS.map((a) => [a.id, { sessions: new Map(), total: 0 }]));
  const hidden = new Set();
  const seen = new Set();
  let paused = false;
  let buffered = [];

  const $ = (id) => document.getElementById(id);
  const el = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  };

  const fmtTime = (ts) =>
    new Date(ts).toLocaleTimeString([], { hour12: false });
  const fmtDur = (ms) => {
    if (ms == null) return '';
    if (ms < 1000) return `${ms} ms`;
    if (ms < 60000) return `${(ms / 1000).toFixed(1)} s`;
    return `${Math.floor(ms / 60000)}m ${Math.round((ms % 60000) / 1000)}s`;
  };
  const fmtAgo = (ts) => {
    const s = Math.max(0, Math.round((Date.now() - ts) / 1000));
    if (s < 5) return 'just now';
    if (s < 60) return `${s}s ago`;
    if (s < 3600) return `${Math.floor(s / 60)}m ago`;
    return `${Math.floor(s / 3600)}h ago`;
  };
  const baseName = (p) => (p ? p.split(/[\\/]/).filter(Boolean).pop() : '');

  // ---- per-session state machine -------------------------------------------
  function nextState(kind, prev) {
    switch (kind) {
      case 'session.start':
      case 'turn.end':
      case 'session.end':
        return 'idle';
      case 'permission.request':
        return 'waiting';
      case 'prompt':
      case 'tool.start':
      case 'tool.end':
      case 'subagent.start':
      case 'subagent.end':
      case 'model.call':
        return 'active';
      case 'error':
        return 'idle';
      default:
        return prev;
    }
  }

  function track(ev) {
    const a = agents.get(ev.agent);
    if (!a) return;
    a.total += 1;
    const s = a.sessions.get(ev.sessionId) || { state: 'idle', now: '' };
    s.state = nextState(ev.kind, s.state);
    s.ts = ev.ts;
    s.project = ev.project || s.project;
    if (ev.kind === 'tool.start') s.now = `${ev.tool || 'tool'} ${ev.detail || ''}`.trim();
    else if (ev.kind === 'subagent.start') s.now = `subagent ${ev.tool || ''}`.trim();
    else if (ev.kind === 'permission.request') s.now = `asking permission: ${ev.tool || ''}`.trim();
    else if (ev.kind === 'turn.end' || ev.kind === 'session.end') s.now = '';
    a.sessions.set(ev.sessionId, s);
  }

  // ---- cards ---------------------------------------------------------------
  const cardNodes = new Map();
  function buildCards() {
    const host = $('cards');
    for (const meta of AGENTS) {
      const card = el('article', 'card');
      card.style.setProperty('--accent', meta.color);
      const head = el('div', 'head');
      head.append(el('span', 'name', meta.label));
      const status = el('span', 'status');
      status.append(el('span', 'dot'), el('span', 'label'));
      head.append(status);
      const now = el('div', 'now');
      const sub = el('div', 'sub');
      card.append(head, now, sub);
      host.append(card);
      cardNodes.set(meta.id, { card, label: status.querySelector('.label'), now, sub });
    }
  }

  function renderCards() {
    for (const meta of AGENTS) {
      const a = agents.get(meta.id);
      const n = cardNodes.get(meta.id);
      const sessions = [...a.sessions.values()];
      let state = 'none';
      if (sessions.some((s) => s.state === 'waiting')) state = 'waiting';
      else if (sessions.some((s) => s.state === 'active')) state = 'active';
      else if (sessions.length) state = 'idle';
      n.card.dataset.state = state;
      n.label.textContent = STATE_TEXT[state];

      const live = sessions
        .filter((s) => s.state !== 'idle')
        .sort((x, y) => y.ts - x.ts)[0];
      const latest = sessions.slice().sort((x, y) => y.ts - x.ts)[0];
      n.now.textContent = live ? live.now || '…' : '';
      if (!latest) {
        n.sub.textContent = 'Adapter not connected or no activity yet';
      } else {
        const busy = sessions.filter((s) => s.state !== 'idle').length;
        const proj = baseName(latest.project);
        n.sub.textContent =
          `${busy}/${sessions.length} sessions busy · ${a.total} events · ` +
          `${fmtAgo(latest.ts)}${proj ? ` · ${proj}` : ''}`;
      }
    }
  }

  // ---- filters -------------------------------------------------------------
  function buildFilters() {
    const host = $('filters');
    for (const meta of AGENTS) {
      const b = el('button', 'chip', meta.label);
      b.type = 'button';
      b.style.setProperty('--accent', meta.color);
      b.setAttribute('aria-pressed', 'true');
      b.addEventListener('click', () => {
        const off = b.getAttribute('aria-pressed') === 'true';
        b.setAttribute('aria-pressed', off ? 'false' : 'true');
        if (off) hidden.add(meta.id);
        else hidden.delete(meta.id);
        for (const row of $('timeline').children) {
          row.hidden = hidden.has(row.dataset.agent);
        }
        updateCount();
      });
      host.append(b);
    }
  }

  // ---- timeline ------------------------------------------------------------
  function rowFor(ev, fresh) {
    const meta = AGENTS.find((a) => a.id === ev.agent);
    const row = el('li', 'row' + (fresh ? ' fresh' : ''));
    row.dataset.agent = ev.agent;
    row.dataset.kind = ev.kind;
    if (ev.status) row.dataset.status = ev.status;
    row.hidden = hidden.has(ev.agent);

    const badge = el('span', 'badge', meta ? meta.label : ev.agent);
    if (meta) badge.style.setProperty('--accent', meta.color);

    const what = el('span', 'what');
    if (ev.tool) what.append(el('b', '', ev.tool));
    what.append(document.createTextNode(ev.detail || (ev.model ? `model ${ev.model}` : '')));
    what.title = `${ev.tool || ''} ${ev.detail || ''}`.trim();

    row.append(
      el('span', 't', fmtTime(ev.ts)),
      badge,
      el('span', 'kind', KIND_TEXT[ev.kind] || ev.kind),
      what,
      el('span', 'took', fmtDur(ev.durationMs)),
    );
    return row;
  }

  function addEvents(list, fresh) {
    const tl = $('timeline');
    for (const ev of list) {
      // An event can arrive both live and in the initial snapshot; show it once.
      if (seen.has(ev.id)) continue;
      seen.add(ev.id);
      track(ev);
      tl.prepend(rowFor(ev, fresh));
    }
    while (tl.children.length > MAX_ROWS) tl.lastElementChild.remove();
    $('empty').hidden = tl.children.length > 0;
    renderCards();
    updateCount();
  }

  function updateCount() {
    const shown = [...$('timeline').children].filter((r) => !r.hidden).length;
    $('count').textContent = shown ? `${shown} events` : '';
  }

  function resetAll() {
    for (const a of agents.values()) {
      a.sessions.clear();
      a.total = 0;
    }
    $('timeline').replaceChildren();
    seen.clear();
    buffered = [];
    $('empty').hidden = false;
    renderCards();
    updateCount();
  }

  // ---- wiring --------------------------------------------------------------
  function onLive(ev) {
    if (paused) buffered.push(ev);
    else addEvents([ev], true);
  }

  async function init() {
    buildCards();
    buildFilters();
    renderCards();

    $('pause').addEventListener('click', (e) => {
      paused = !paused;
      e.currentTarget.setAttribute('aria-pressed', String(paused));
      e.currentTarget.textContent = paused ? 'Resume' : 'Pause';
      if (!paused && buffered.length) {
        addEvents(buffered, false);
        buffered = [];
      }
    });

    const tauri = window.__TAURI__;
    if (!tauri) {
      $('collector').textContent = 'preview mode (no Tauri)';
      return;
    }
    $('clear').addEventListener('click', async () => {
      await tauri.core.invoke('clear_events');
      resetAll();
    });
    $('collector').textContent = `collector: ${await tauri.core.invoke('collector_address')}`;
    await tauri.event.listen('agent-event', (e) => onLive(e.payload));
    const recent = await tauri.core.invoke('get_recent');
    if (recent.length) addEvents(recent, false);

    setInterval(renderCards, 5000); // keep "x ago" fresh
  }

  init();
})();
