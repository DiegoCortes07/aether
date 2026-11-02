(() => {
  'use strict';

  const AGENTS = [
    { id: 'claude', label: 'Claude Code', color: 'var(--claude)' },
    { id: 'codex', label: 'Codex', color: 'var(--codex)' },
    { id: 'opencode', label: 'OpenCode', color: 'var(--opencode)' },
    { id: 'agy', label: 'Antigravity', color: 'var(--agy)' },
  ];
  const MAX_ROWS = 600;
  const STALE_MS = 15 * 60 * 1000; // a session silent this long is shown as idle
  const MAX_LIVE_LINES = 3;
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
    message: 'wrote',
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
      case 'message':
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
    const s = a.sessions.get(ev.sessionId) || {
      state: 'idle', running: new Map(), generatingSince: null,
    };
    s.state = nextState(ev.kind, s.state);
    s.ts = ev.ts;
    s.project = ev.project || s.project;
    const key = ev.callId || ev.id;

    switch (ev.kind) {
      case 'prompt':
        s.running.clear();
        s.generatingSince = ev.ts; // the model is about to be called
        break;
      case 'model.call':
        s.generatingSince = ev.ts;
        s.model = ev.model || s.model;
        break;
      case 'tool.start':
        s.generatingSince = null;
        s.running.set(key, { label: `${ev.tool || 'tool'} ${ev.detail || ''}`.trim(), ts: ev.ts });
        break;
      case 'subagent.start':
        s.running.set(key, { label: `subagent ${ev.tool || ''}`.trim(), ts: ev.ts });
        break;
      case 'tool.end':
      case 'subagent.end':
        s.running.delete(key);
        break;
      case 'permission.request':
        s.running.set('perm:' + key, {
          label: `waiting for you: ${ev.tool || ''} ${ev.detail || ''}`.trim(), ts: ev.ts, wait: true,
        });
        break;
      case 'turn.end':
      case 'session.end':
      case 'error':
        s.running.clear();
        s.generatingSince = null;
        break;
      default:
        break;
    }
    // A permission prompt is resolved as soon as that tool starts or ends.
    if (ev.kind === 'tool.start' || ev.kind === 'tool.end') {
      for (const k of [...s.running.keys()]) if (k.startsWith('perm:')) s.running.delete(k);
    }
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
      const live = el('div', 'live');
      const sub = el('div', 'sub');
      card.append(head, live, sub);
      host.append(card);
      cardNodes.set(meta.id, { card, label: status.querySelector('.label'), live, sub });
    }
  }

  const fmtElapsed = (ms) => {
    const s = Math.max(0, Math.floor(ms / 1000));
    return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, '0')}s`;
  };

  function liveItem(cls, label, since) {
    const item = el('div', 'item ' + cls);
    item.append(el('span', 'lbl', label), el('span', 'el', fmtElapsed(Date.now() - since)));
    return item;
  }

  function effectiveState(s) {
    return Date.now() - s.ts > STALE_MS ? 'idle' : s.state;
  }

  function renderCards() {
    for (const meta of AGENTS) {
      const a = agents.get(meta.id);
      const n = cardNodes.get(meta.id);
      const sessions = [...a.sessions.values()];
      let state = 'none';
      if (sessions.some((s) => effectiveState(s) === 'waiting')) state = 'waiting';
      else if (sessions.some((s) => effectiveState(s) === 'active')) state = 'active';
      else if (sessions.length) state = 'idle';
      n.card.dataset.state = state;
      n.label.textContent = STATE_TEXT[state];

      // What is happening right now, across this agent's busy sessions.
      const items = [];
      for (const s of sessions) {
        if (effectiveState(s) === 'idle') continue;
        for (const r of s.running.values()) {
          items.push({ cls: r.wait ? 'wait' : '', label: r.label, since: r.ts });
        }
        if (!s.running.size && s.generatingSince) {
          items.push({ cls: 'think', label: `thinking${s.model ? ' · ' + s.model : ''}…`, since: s.generatingSince });
        }
      }
      items.sort((x, y) => y.since - x.since);
      const nodes = items.slice(0, MAX_LIVE_LINES).map((i) => liveItem(i.cls, i.label, i.since));
      if (items.length > MAX_LIVE_LINES) {
        nodes.push(el('div', 'more', `+${items.length - MAX_LIVE_LINES} more running`));
      }
      n.live.replaceChildren(...nodes);

      const latest = sessions.slice().sort((x, y) => y.ts - x.ts)[0];
      if (!latest) {
        n.sub.textContent = 'Adapter not connected or no activity yet';
      } else {
        const busy = sessions.filter((s) => effectiveState(s) !== 'idle').length;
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
    if (ev.kind === 'message') {
      if (ev.text) {
        what.textContent = ev.text;
        what.title = 'Click to expand';
        what.addEventListener('click', () => what.classList.toggle('open'));
      } else {
        what.classList.add('hint');
        what.textContent = `${ev.detail || 'text'} (hidden: turn on "Show message text")`;
      }
    } else {
      if (ev.tool) what.append(el('b', '', ev.tool));
      what.append(document.createTextNode(ev.detail || (ev.model ? `model ${ev.model}` : '')));
      what.title = `${ev.tool || ''} ${ev.detail || ''}`.trim();
    }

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
    const showText = $('show-text');
    showText.checked = localStorage.getItem('showText') === '1';
    await tauri.core.invoke('set_capture_text', { on: showText.checked });
    showText.addEventListener('change', async () => {
      localStorage.setItem('showText', showText.checked ? '1' : '0');
      await tauri.core.invoke('set_capture_text', { on: showText.checked });
    });
    await tauri.event.listen('agent-event', (e) => onLive(e.payload));
    const recent = await tauri.core.invoke('get_recent');
    if (recent.length) addEvents(recent, false);

    setInterval(renderCards, 1000); // tick the elapsed timers
  }

  init();
})();
