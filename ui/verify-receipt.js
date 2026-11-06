// What the screen says about a stored verification receipt. Rust decides the verdict; this only words it, and the
// wording never claims more than the receipt proves. Everything that comes from the machine goes in with
// textContent (through `el`), never as HTML.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.VerifyReceipt = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const EXCERPT_MAX = 160;
  const FORCE_PREFIX = 'entradas de verificación modificadas';
  const PARTIAL_PREFIX = 'copia parcial';
  const FORCE_ERROR = 'No se pudo ejecutar la verificación.';
  const VERDICTS = ['passed', 'failed', 'not_run', 'unavailable', 'timeout'];
  const MAX_REMEMBERED = 1000;
  const RESUMING = new Set(['prompt', 'tool.start', 'subagent.start', 'permission.request']);
  const OUTSIDE = 'fuera de los eventos de esta sesión (¿tú u otro agente?)';

  const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
  const isText = (v) => typeof v === 'string' && v.length > 0;
  /** A receipt id: the store sends a number; text is accepted too (never an empty or non-finite one). */
  const isId = (v) => (typeof v === 'number' && Number.isFinite(v)) || isText(v);
  const idAfter = (a, b) => (typeof a === 'number' && typeof b === 'number' ? a > b : String(a) > String(b));

  // A finite number, or null when the value is unknown (null, NaN, text that is not a number, ...).
  function num(v) {
    if (typeof v === 'number') return Number.isFinite(v) ? v : null;
    if (typeof v === 'string' && v.trim() !== '') { const n = Number(v); return Number.isFinite(n) ? n : null; }
    return null;
  }
  function count(v) { const n = num(v); return n !== null && Number.isInteger(n) && n >= 0 ? n : null; }

  // Untrusted text: controls become spaces, the ✔ glyph and the two forbidden phrases never survive, then it is cut.
  // The glyph goes before the phrases so that removing it cannot rebuild one.
  function sanitize(value) {
    if (typeof value !== 'string') return '';
    const text = value
      .replace(/[\u0000-\u001f\u007f]/g, ' ')
      .replace(/\u2714\ufe0f?/g, '')
      .replace(/tests ok|completado/gi, '[…]');
    const chars = Array.from(text);
    return chars.length > EXCERPT_MAX ? `${chars.slice(0, EXCERPT_MAX).join('')}…` : text;
  }

  function parseIntegrity(text) {
    if (typeof text !== 'string') return null;
    const map = new Map();
    for (const part of text.split(';')) {
      const i = part.indexOf('=');
      if (i > 0) map.set(part.slice(0, i), part.slice(i + 1));
    }
    const readCount = (key) => {
      const raw = map.get(key);
      return typeof raw === 'string' && /^\d+$/.test(raw) ? Number(raw) : null;
    };
    const testsTouched = readCount('tests_touched');
    const inputs = readCount('inputs');
    const outside = readCount('outside');
    const changed = readCount('changed');
    const partialRaw = map.get('partial');
    if ([testsTouched, inputs, outside, changed].includes(null)) return null;
    if (partialRaw !== 'true' && partialRaw !== 'false') return null;
    // Optional: how many tests the previous verdict counted. A bad value only loses this, never the rest.
    return { testsTouched, inputs, outside, partial: partialRaw === 'true', changed, testsBefore: readCount('tests_before') };
  }

  const view = (state, glyph, headline, detail, canForce) => ({ state, glyph, headline, detail: detail || '', canForce: !!canForce });
  const unreadable = () => view('unverified', '?', 'Sin verificar: recibo ilegible', '', false);
  const runningView = () => view('running', '…', 'verificando…', '', false);
  // The same words, from an earlier turn, and without the check mark: an old pass must not read as the current state.
  const staleView = (v) => view('stale', '◌', `Turno anterior: ${String(v.headline).replace(/\s*\u2714\ufe0f?/g, '')}`, v.detail, false);

  function describePassed(row, excerpt) {
    const integrity = parseIntegrity(row.integrity);
    if (!integrity || integrity.partial) {
      return view('partial', '◐', `Verificación parcial: ${excerpt || 'la evidencia está incompleta'}`, '', false);
    }
    const n = count(row.testCount);
    const parts = [n === null ? 'Check ✔ (sin recuento de tests)' : `${n} ${n === 1 ? 'test' : 'tests'} ✔`];
    // A suite that shrank between two verdicts is visible: the pass is real, but a deleted test deserves a look.
    const before = integrity.testsBefore;
    if (n !== null && before !== null && n < before) {
      const d = before - n;
      parts.push(`${d} ${d === 1 ? 'test' : 'tests'} menos que en la verificación anterior (había ${before})`);
    }
    const t = integrity.testsTouched;
    parts.push(`${t} ${t === 1 ? 'archivo de test tocado' : 'archivos de test tocados'}`);
    const o = integrity.outside;
    if (o > 0) parts.push(`${o} ${o === 1 ? 'archivo cambiado' : 'archivos cambiados'} ${OUTSIDE}`);
    return view('passed', '✔', parts.join(' · '), '', false);
  }

  function describe(row) {
    try {
      if (!isObject(row) || !VERDICTS.includes(row.verdict)) return unreadable();
      const excerpt = sanitize(row.excerpt);
      switch (row.verdict) {
        case 'passed': return describePassed(row, excerpt);
        case 'failed': {
          const code = num(row.exitCode);
          return view('failed', '✖', `La verificación falló (exit ${code === null ? '?' : Math.trunc(code)})`, excerpt, false);
        }
        case 'timeout': return view('timeout', '⏱', 'La verificación superó el tiempo límite', excerpt, false);
        case 'not_run':
          return view('notRun', '⏸', `No ejecutado: ${excerpt || 'motivo desconocido'}`, '', excerpt.startsWith(FORCE_PREFIX));
        default:
          if (excerpt.startsWith(PARTIAL_PREFIX)) return view('partial', '◐', `Verificación parcial: ${excerpt}`, '', false);
          return view('unverified', '?', `Sin verificar: ${excerpt || 'motivo desconocido'}`, '', false);
      }
    } catch (_) {
      return unreadable();
    }
  }

  function buildLine(el, v, opts) {
    if (!isObject(v)) return null;
    const line = el('div', 'vr-line');
    line.dataset.state = String(v.state);
    line.append(el('span', 'vr-glyph', String(v.glyph)), el('span', 'vr-text', String(v.headline)));
    if (v.detail) line.append(el('small', 'vr-detail', String(v.detail)));
    if (v.canForce) {
      const btn = el('button', 'btn vr-force', 'Ejecutar de todos modos');
      btn.type = 'button';
      btn.addEventListener('click', () => {
        if (opts && typeof opts.onForce === 'function') opts.onForce();
      });
      line.append(btn);
    }
    return line;
  }

  function createController(opts) {
    const call = opts && typeof opts.call === 'function' ? opts.call : async () => null;
    const latest = new Map(); // sessionId -> { id, createdMs, view } (plain data only)
    const running = new Set();
    const failedBeforeSave = new Set();
    const listeners = new Set();
    // The session's latest event that put it back to work, and the order in which state events arrived (both bounded).
    const lastWork = new Map();
    const lastState = new Map();
    let stateSeq = 0;
    const remember = (map, key, value) => {
      map.delete(key);
      map.set(key, value);
      if (map.size > MAX_REMEMBERED) map.delete(map.keys().next().value);
    };
    // A receipt is about a turn: once its session works again, it is the verdict of an earlier turn, never a current one.
    const isOld = (sessionId, cur) => (lastWork.has(sessionId) ? lastWork.get(sessionId) : -Infinity) > cur.createdMs;

    function notify() {
      for (const fn of [...listeners]) { try { fn(); } catch (_) { /* a listener must not break the others */ } }
    }

    // Returns true when the receipt became the newest one for its session.
    function accept(row) {
      if (!isObject(row) || !isId(row.id) || !isText(row.sessionId)) return false;
      const createdMs = num(row.createdMs);
      if (createdMs === null) return false;
      const cur = latest.get(row.sessionId);
      if (cur && !(createdMs > cur.createdMs || (createdMs === cur.createdMs && idAfter(row.id, cur.id)))) return false;
      latest.set(row.sessionId, { id: row.id, createdMs, view: describe(row) });
      failedBeforeSave.delete(row.sessionId);
      return true;
    }

    return {
      async load() {
        let changed = false;
        const startedAt = stateSeq;
        try {
          const rows = await call('verify_receipts_list', { limit: 50 });
          if (Array.isArray(rows)) for (const r of rows) if (accept(r)) changed = true;
        } catch (_) { /* nothing stored yet is a valid state */ }
        try {
          const r = await call('verify_running', {});
          // An event that arrived while we were asking is newer than the answer: the check may already be over.
          if (isObject(r) && isText(r.sessionId) && !running.has(r.sessionId) && !((lastState.get(r.sessionId) || 0) > startedAt)) { running.add(r.sessionId); changed = true; }
        } catch (_) { /* unknown means not running */ }
        if (changed) notify();
      },
      onReceipt(row) { if (accept(row)) notify(); },
      // A root session going back to work (not a sub-agent, not the end of a turn) after a receipt makes that receipt old.
      onActivity(event) {
        if (!isObject(event) || !RESUMING.has(event.kind) || !isText(event.sessionId)) return;
        if (event.parentSessionId || event.actorId || event.actor) return;
        const ts = num(event.ts);
        if (ts === null) return;
        if (lastWork.has(event.sessionId) && lastWork.get(event.sessionId) >= ts) return;
        const cur = latest.get(event.sessionId);
        const wasOld = cur ? isOld(event.sessionId, cur) : false;
        remember(lastWork, event.sessionId, ts);
        if (cur && !wasOld && isOld(event.sessionId, cur)) notify();
      },
      onState(event) {
        if (!isObject(event) || !isText(event.sessionId)) return;
        const id = event.sessionId;
        if (event.phase !== 'started' && event.phase !== 'finished') return;
        remember(lastState, id, ++stateSeq);
        if (event.phase === 'started') {
          running.add(id);
          failedBeforeSave.delete(id);
        } else if (event.phase === 'finished') {
          running.delete(id);
          if (event.outcome === 'failed') failedBeforeSave.add(id);
        } else return;
        notify();
      },
      viewFor(sessionId, project) {
        if (!isText(sessionId)) return null;
        if (running.has(sessionId)) return runningView();
        if (failedBeforeSave.has(sessionId)) return view('unverified', '?', 'Sin verificar: la verificación falló antes de guardarse', '', false);
        const cur = latest.get(sessionId);
        if (!cur) return null;
        return isOld(sessionId, cur) ? staleView(cur.view) : { ...cur.view };
      },
      subscribe(fn) {
        if (typeof fn !== 'function') return () => {};
        listeners.add(fn);
        return () => { listeners.delete(fn); };
      },
      async force(sessionId, agent, project) {
        if (!isText(sessionId) || !isText(agent) || !isText(project)) return { ok: false, error: FORCE_ERROR };
        try {
          await call('verify_run_now', { sessionId, agent, project, force: true });
          return { ok: true };
        } catch (_) {
          return { ok: false, error: FORCE_ERROR };
        }
      },
    };
  }

  return { parseIntegrity, describe, runningView, buildLine, createController };
});
