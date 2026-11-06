// The «Mientras no estabas» panel: what happened while the window was not being looked at. Rust decides every
// row and every flag; this only words it and shows it. Everything that comes from the machine goes in with
// textContent (through `el`), never as HTML.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.AwaySummary = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const MAX_ROWS = 5;
  const SEEN_AFTER_MS = 3000;
  const TITLE = 'Mientras no estabas';
  const FAILED = 'No se pudo leer el resumen.';
  const USEFUL = 'Me sirvió';
  const USEFUL_DONE = 'Anotado';
  const USEFUL_FAILED = 'No se pudo anotar.';
  const EMPTY_OBSERVED = 'Sin novedades.';
  const EMPTY_PARTIAL = 'Sin novedades desde que arrancó Aether; antes no estaba vigilando.';
  const PARTIAL_NOTE = 'Solo lo visto desde que arrancó Aether, más las sesiones cerradas que quedaron guardadas.';
  const AGENT = { claude: 'Claude Code', codex: 'Codex', opencode: 'OpenCode', agy: 'Antigravity', deepseek: 'DeepSeek' };
  const WHAT = { blocked: 'bloqueos', loops: 'bucles', quota: 'cuota' };
  const KINDS = ['red', 'blocked', 'finished'];

  const str = (v) => (typeof v === 'string' ? v : '');
  const num = (v) => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null);
  const agentLabel = (a) => (typeof a === 'string' && Object.prototype.hasOwnProperty.call(AGENT, a) ? AGENT[a] : 'Agente');

  /** "hace N min / h / d" from the summary's own clock; under a minute (or a clock that went backwards) is "un momento". */
  function ago(now, ts) {
    if (typeof now !== 'number' || typeof ts !== 'number' || !Number.isFinite(now) || !Number.isFinite(ts)) return '';
    const min = Math.floor((now - ts) / 60000);
    if (min < 1) return 'hace un momento';
    if (min < 60) return `hace ${min} min`;
    const h = Math.floor(min / 60);
    if (h < 24) return `hace ${h} h`;
    return `hace ${Math.floor(h / 24)} d`;
  }

  function head(r) {
    let who = agentLabel(r.agent);
    if (r.folder) who += ` · ${r.folder}`;
    let what;
    if (r.kind === 'red') {
      what = r.id.startsWith('quota:') ? 'cuota casi agotada' : 'necesita atención: bucle de errores';
      if (r.count !== null && r.count > 0) what += ` (${r.count} fallos seguidos)`;
    } else if (r.kind === 'blocked') what = 'esperaba tu permiso';
    else what = r.fromStorage ? 'sesión cerrada' : 'terminó · sin verificar';
    return `${who}: ${what}${r.resolved ? ' (ya resuelto)' : ''}`;
  }

  function evidence(r, now) {
    const parts = [];
    if (r.subject) parts.push(r.subject);
    if (r.files !== null) parts.push(r.files === 1 ? '1 archivo modificado' : `${r.files} archivos modificados`);
    if (r.turns !== null) parts.push(r.turns === 1 ? '1 turno' : `${r.turns} turnos`);
    const when = ago(now, r.ts);
    if (when) parts.push(when);
    return parts.join(' · ');
  }

  /** A row from Rust, or null for junk. */
  function cleanRow(r) {
    if (!r || typeof r !== 'object' || !KINDS.includes(r.kind)) return null;
    return {
      id: str(r.id), kind: r.kind, ts: r.ts, agent: r.agent, folder: str(r.folder), subject: str(r.subject),
      count: num(r.count), files: num(r.files), turns: num(r.turns), resolved: r.resolved === true, fromStorage: r.fromStorage === true,
    };
  }

  function listAgents(names) {
    if (names.length < 2) return names.join('');
    return `${names.slice(0, -1).join(', ')} y ${names[names.length - 1]}`;
  }

  function notObservedLine(list) {
    if (!Array.isArray(list)) return '';
    const parts = [];
    for (const n of list) {
      if (!n || typeof n !== 'object' || !Object.prototype.hasOwnProperty.call(WHAT, n.what) || !Array.isArray(n.agents)) continue;
      const agents = n.agents.filter((a) => typeof a === 'string' && a.trim());
      if (agents.length) parts.push(`${WHAT[n.what]} de ${listAgents(agents)}`);
    }
    return parts.length ? `No observado: ${parts.join('; ')}.` : '';
  }

  /** What to draw for an answer: { lines, rows, show }. `rows` are [head, evidence, kind, id] tuples. */
  function view(a) {
    if (!a || typeof a !== 'object') return { show: false, lines: [], rows: [] };
    const valid = (Array.isArray(a.rows) ? a.rows : []).map(cleanRow).filter(Boolean);
    const shown = valid.slice(0, MAX_ROWS);
    const more = (num(a.more) || 0) + (valid.length - shown.length);
    const partial = a.partial === true;
    const lines = [];
    const rows = shown.map((r) => [head(r), evidence(r, a.now), r.kind, r.id]);
    if (!shown.length) {
      if (a.firstRun === true) return { show: false, lines: [], rows: [] };
      if (a.observed === true && !partial) lines.push(EMPTY_OBSERVED);
      else if (partial) lines.push(EMPTY_PARTIAL);
      else return { show: false, lines: [], rows: [] };
    } else if (partial) lines.push(PARTIAL_NOTE);
    if (more > 0) lines.push(`+${Math.floor(more)} más`);
    const no = notObservedLine(a.notObserved);
    if (no) lines.push(no);
    return { show: true, lines, rows };
  }

  function create({ el, call, setTimer = (fn, ms) => setTimeout(fn, ms), clearTimer = (id) => clearTimeout(id) }) {
    const node = el('section', 'away');
    node.setAttribute('aria-live', 'polite');
    node.setAttribute('aria-label', TITLE);
    node.hidden = true;
    const title = el('h2', 'away-title', TITLE);
    const body = el('div', 'away-body');
    const ok = el('button', 'btn away-ok', 'Entendido');
    ok.type = 'button';
    node.append(title, body, ok);

    let seq = 0;
    let visible = false;
    let timer = null;
    let seenSent = false;

    /** The «Me sirvió» control of one drawn row. Per drawn row: a new draw builds a fresh one. */
    function usefulControl(kind, id, h) {
      const wrap = el('div', 'away-useful-wrap');
      const btn = el('button', 'btn away-useful', USEFUL);
      btn.type = 'button';
      btn.setAttribute('aria-label', `${USEFUL}: ${h}`);
      const status = el('div', 'away-useful-status');
      status.setAttribute('aria-live', 'polite');
      let busy = false;
      let done = false;
      btn.addEventListener('click', async () => {
        if (busy || done) return;
        busy = true;
        btn.disabled = true;
        try {
          await call('ledger_mark', { kind, reference: id });
          done = true;
          btn.textContent = USEFUL_DONE;
          status.textContent = '';
        } catch (e) {
          // Never the raw error: it can carry a path or a secret.
          btn.disabled = false;
          status.textContent = USEFUL_FAILED;
        } finally { busy = false; }
      });
      wrap.append(btn, status);
      return wrap;
    }

    function draw(v) {
      body.replaceChildren(
        ...v.rows.map(([h, e, kind, id]) => {
          const row = el('div', 'away-row');
          row.append(el('div', 'away-head', h));
          if (e) row.append(el('div', 'away-evidence', e));
          if (id) row.append(usefulControl(kind, id, h));
          return row;
        }),
        ...v.lines.map((l) => el('div', 'away-line', l)),
      );
      node.hidden = !v.show;
    }

    async function refresh() {
      const mine = ++seq;
      let answer;
      try { answer = await call('away_summary_get'); } catch (e) {
        if (mine !== seq) return;
        draw({ show: true, rows: [], lines: [FAILED] });
        return;
      }
      if (mine !== seq) return;
      draw(view(answer));
    }

    function markSeen() {
      if (seenSent) return;
      seenSent = true;
      try {
        const r = call('away_seen');
        if (r && typeof r.catch === 'function') r.catch(() => {});
      } catch (e) { /* the window was looked at; failing to say so is not worth a message */ }
    }

    function cancelTimer() {
      if (timer !== null) { clearTimer(timer); timer = null; }
    }

    function onVisibility(now) {
      const next = !!now;
      if (next === visible) return;
      visible = next;
      if (!visible) { cancelTimer(); return; }
      seenSent = false;
      refresh();
      cancelTimer();
      timer = setTimer(() => { timer = null; markSeen(); }, SEEN_AFTER_MS);
    }

    function dismiss() {
      node.hidden = true;
      cancelTimer();
      markSeen();
    }

    ok.addEventListener('click', dismiss);
    return { node, refresh, onVisibility, dismiss };
  }

  return { create, ago, view, TITLE, FAILED };
});
