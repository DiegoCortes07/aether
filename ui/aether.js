// AETHER: the screen of the assistant. A purple entity at the center, the user's agents around it as pixel
// characters, alerts as disturbances, a party roster of the agents (or, once one is selected, its live console) and the chat panel (thread, answer cards, composer). The scene is
// built by a pure function and drawn by another, so both are testable without a window. Everything AETHER or the
// machine says goes in with textContent only.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.AetherUI = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const R = (typeof module === 'object' && module.exports) ? require('./aether-render.js') : (typeof window !== 'undefined' ? window.AetherRender : globalThis.AetherRender);
  const { buildScene, carryTransitions, layout, drawFrame, effectiveState, makeSprites, unit, hitTest, EXIT, STATE_LABEL, LOOK, RING } = R;
  const Settings = (typeof module === 'object' && module.exports) ? require('./aether-settings.js') : (typeof window !== 'undefined' ? window.AetherSettings : globalThis.AetherSettings);

  // Steps are what AETHER did on the way (notes, tool calls); everything else is an answer and stays in view.
  const STEP_KINDS = new Set(['note', 'tool', 'tool-bad']);
  const DONE_GRACE = 2; // seconds an agent may still read as working after it finished before that counts as new work
  const hash7 = (key) => Math.floor(unit(String(key)) * 0xfffffff).toString(16).padStart(7, '0');
  const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;

  /**
   * Splits the flat thread into exchanges: each starts at a message of the user (what came before the first one
   * is an exchange of its own). Inside, consecutive steps fold into one run. Pure, so it is tested alone.
   * -> [{ key, user, parts: [{ type: 'msg', m } | { type: 'steps', items: [m...] }], steps, failed, status, reply }]
   */
  function exchanges(thread) {
    const out = [];
    let cur = null;
    for (const m of thread) {
      if (!cur || m.role === 'user') { cur = { key: m.id, user: m.role === 'user' ? m : null, parts: [], steps: 0, failed: 0, reply: '', status: '…' }; out.push(cur); if (m.role === 'user') continue; }
      if (STEP_KINDS.has(m.kind) && !m.reply) {
        const last = cur.parts[cur.parts.length - 1];
        if (last && last.type === 'steps') last.items.push(m); else cur.parts.push({ type: 'steps', items: [m] });
        cur.steps++;
        if (m.kind === 'tool-bad') cur.failed++;
      } else if (m.kind === 'done' || m.kind === 'paused') {
        // A root agent finished (or only paused) on its own: news in the thread, never the answer to the user's turn.
        cur.parts.push({ type: 'msg', m });
      } else {
        cur.parts.push({ type: 'msg', m });
        cur.reply = m.text;
        cur.status = m.kind === 'confirm-danger' ? '⚠' : m.kind === 'confirm' ? '?' : m.kind === 'tool-bad' ? '✕' : '✓';
      }
    }
    return out;
  }

  // ---- an answer read as blocks: lead, paragraphs, lists, labelled sections; `code` and **bold** as spans -----------
  const SECTIONS = { '●': { key: 'observed', title: 'Observado' }, '◐': { key: 'interp', title: 'Interpretación' }, '○': { key: 'unknown', title: 'No se sabe' } };
  const SECTION_GLYPH = { Observado: '●', 'Interpretación': '◐', 'No se sabe': '○' };
  const LABEL = '(Observado|Interpretación|No se sabe)';
  const LABEL_AFTER_GLYPH = new RegExp(`^(?:\\*\\*)?${LABEL}(?:\\s*:(?:\\*\\*)?|(?:\\*\\*)?$)\\s*`);
  const LABEL_FIRST = new RegExp(`^(?:\\*\\*)?${LABEL}\\s*:(?:\\*\\*)?\\s*(.*)$`);

  function inlineSpans(text) {
    const spans = [];
    const re = /`([^`\n]+)`|\*\*([^*\n]+?)\*\*/g;
    let at = 0, m;
    while ((m = re.exec(text))) {
      if (m.index > at) spans.push({ kind: 'text', text: text.slice(at, m.index) });
      spans.push(m[1] != null ? { kind: 'code', text: m[1] } : { kind: 'bold', text: m[2] });
      at = m.index + m[0].length;
    }
    if (at < text.length) spans.push({ kind: 'text', text: text.slice(at) });
    return spans;
  }

  /** A line that opens a section: -> { glyph, rest } (rest = what follows the marker on the same line), or null. */
  function sectionMarker(line) {
    const g = /^([●◐○])(?:\s+(.*))?$/.exec(line);
    if (g) return { glyph: g[1], rest: (g[2] || '').replace(LABEL_AFTER_GLYPH, '') };
    const w = LABEL_FIRST.exec(line);
    return w ? { glyph: SECTION_GLYPH[w[1]], rest: w[2] } : null;
  }

  /**
   * Reads the text of an answer into blocks, without touching the DOM (so it is tested alone and the view only creates
   * nodes from it): blank lines split paragraphs, the first paragraph is the lead, `- `/`* `/`• ` lines are a list, a
   * marker line (`● `, `◐ `, `○ `, or `Observado:`, `Interpretación:`, `No se sabe:`) opens a labelled section that
   * owns everything up to the next marker. Anything else, markup included, stays literal text.
   * -> [{ type: 'lead' | 'p', inline } | { type: 'list', items: [inline] } | { type: 'section', key, glyph, title, blocks }]
   * where inline = [{ kind: 'text' | 'code' | 'bold', text }].
   */
  function answerBlocks(text) {
    const out = [];
    const marked = new Set(); // lists made of marker lines: a lone one reads as a paragraph
    let dest = out, sec = null, para = null, list = null;
    const endPara = () => { if (para) { dest.push({ type: 'p', inline: inlineSpans(para.join(' ')) }); para = null; } };
    for (const raw of (typeof text === 'string' ? text : '').replace(/\r\n?/g, '\n').split('\n')) {
      const line = raw.trim();
      if (!line) { endPara(); list = null; continue; }
      const mk = sectionMarker(line);
      if (mk) {
        endPara(); list = null;
        const def = SECTIONS[mk.glyph];
        if (!sec || sec.key !== def.key) { sec = { type: 'section', key: def.key, glyph: mk.glyph, title: def.title, blocks: [] }; out.push(sec); dest = sec.blocks; }
        if (mk.rest) {
          const prev = dest[dest.length - 1];
          list = prev && marked.has(prev) ? prev : { type: 'list', items: [] };
          if (list !== prev) { dest.push(list); marked.add(list); }
          list.items.push(inlineSpans(mk.rest));
        }
        continue;
      }
      const bullet = /^[-*•]\s+(.*)$/.exec(line);
      if (bullet) {
        endPara();
        if (!list) { list = { type: 'list', items: [] }; dest.push(list); }
        list.items.push(inlineSpans(bullet[1]));
        continue;
      }
      list = null;
      (para || (para = [])).push(line);
    }
    endPara();
    for (const b of out) {
      if (b.type !== 'section') continue;
      b.blocks = b.blocks.map((x) => (marked.has(x) && x.items.length === 1 ? { type: 'p', inline: x.items[0] } : x));
    }
    if (out[0] && out[0].type === 'p') out[0].type = 'lead';
    return out;
  }

  // ---- a confirmation read as a card: its parts apart, and how it is answered ------------------------------------------
  const PART_KINDS = new Set(['action', 'prompt', 'data']);
  // How the engine closes the question of something dangerous. Anchored at the end, where only the engine writes: the
  // text of a task or of an agent's screen, quoted earlier in the same sentence, can never pass for the phrase.
  const PHRASE_ASKED = /Para autorizarlo escribe exactamente ([^.;«»\n]{1,60}); o «no» para cancelar\.$/;

  /**
   * What the card of a `confirm` event shows, without touching the DOM. `parts` come apart from the engine (the action,
   * the text that will be sent with who receives it, lines quoted from a screen or from git); an event without them is
   * one action paragraph, its `what`. `fold` is the sentence AETHER says right after the card and the card already
   * covers: empty when there is none, or when it holds the phrase to type and the card could not read it from there.
   * -> { title, dangerous, reasons: [text], parts: [{ kind: 'action' | 'prompt' | 'data', label, text }], phrase, fold }
   */
  function confirmCard(e) {
    const str = (v) => (typeof v === 'string' ? v : '');
    const dangerous = Array.isArray(e.danger) && e.danger.length > 0;
    const given = (Array.isArray(e.parts) ? e.parts : [])
      .filter((p) => p && typeof p === 'object' && str(p.text))
      .map((p) => ({ kind: PART_KINDS.has(p.kind) ? p.kind : 'action', label: str(p.label), text: p.text }));
    const question = str(e.question);
    const phrase = dangerous ? (PHRASE_ASKED.exec(question) || [])[1] || '' : '';
    return {
      title: str(e.title), dangerous, reasons: dangerous ? e.danger.map(str).filter(Boolean) : [],
      parts: given.length ? given : [{ kind: 'action', label: '', text: str(e.what) }],
      phrase, fold: dangerous && !phrase ? '' : question,
    };
  }

  /**
   * The chips under the input: what a copilot would offer next. Pure: the same scene gives the same chips, the
   * most pressing first, never more than five. `state` = { summary: buildScene().summary, session: selected card }.
   */
  function chipSpecs(state) {
    const count = (v) => (typeof v === 'number' && Number.isFinite(v) && v > 0 ? v : 0);
    const summary = (state && state.summary) || {};
    const out = [];
    if (state && state.session && state.session.sessionId) out.push({ key: 'session', label: 'Resumir esta sesión', text: 'Resúmeme esta sesión: qué hizo, en qué punto está y cuál sería el siguiente paso.' });
    if (count(summary.waiting)) out.push({ key: 'waiting', label: '¿Quién me necesita?', text: '¿Qué agentes me están esperando y qué necesita cada uno de mí?' });
    if (count(summary.failed)) out.push({ key: 'failed', label: '¿Qué falló?', text: '¿Qué ha fallado y cuál es la causa más probable? Propón qué hacer.' });
    if (count(summary.alerts)) out.push({ key: 'alerts', label: 'Revisar alertas', text: 'Revisa las alertas abiertas y dime cuáles importan de verdad.' });
    out.push(
      { key: 'diffs', label: 'Ver diffs recientes', text: 'Enséñame qué archivos han cambiado los agentes hace poco y qué cambió en lo más importante.' },
      { key: 'quota', label: '¿Cómo van las cuotas?', text: '¿Cómo van las cuotas de mis suscripciones? Avísame si alguna se acaba pronto.' },
      { key: 'tests', label: 'Comprobar tests', text: '¿Qué dicen las sesiones sobre los tests? Dime si hay alguno fallando o sin ejecutar.' },
    );
    return out.slice(0, 5);
  }

  // ---- the console of the selected agent: how a line of its activity reads ----------------------------------------
  const GLYPH = { run: '$', read: '←', write: '→', agent: '⑂', mem: '◆', ok: '0', err: '1', other: '·', say: '', find: '' };
  const KIND_WORD = { run: 'comando', read: 'lectura', write: 'escritura', agent: 'subagente', mem: 'memoria', ok: 'correcto', err: 'falló', other: 'otro', say: 'dice', find: 'hallazgo' };
  const MAX_LINES = 40;
  const newConsoleState = () => ({ id: null, lines: new Map(), unseen: 0, follow: true, primed: false, headSig: '', treeSig: '' });

  /**
   * Builds the view. deps: { el, tauri, getSessions, getAlerts, getUsage, reducedMotion, colors, now, raf, visible, mascot,
   * activeElement } (`activeElement` says where the keyboard focus is; it defaults to the document's).
   */
  function create(deps) {
    const { el, tauri } = deps;
    const call = (name, args) => tauri.core.invoke(name, args);
    const now = deps.now || (() => Date.now());
    // Without a frame callback (no window) there is simply no animation loop.
    const raf = deps.raf || ((fn) => { if (typeof requestAnimationFrame === 'function') requestAnimationFrame(fn); });
    const visible = deps.visible || (() => true);
    const still = () => !!(deps.reducedMotion && deps.reducedMotion());
    const colors = deps.colors || ((h) => h || '#999999');

    const ui = {};
    const speech = deps.speech || {};
    const voiceOK = !!speech.Recognition;
    const s = {
      listening: false, rec: null, voiceTurn: false, muted: false, held: 0, mounted: false, scene: buildScene([], []), hiddenIds: new Set(),
      entity: { state: 'reposo', target: null, boost: 0, since: 0 }, busy: false, thread: [], seq: 0, loop: 0, started: now(), loaded: false, ripples: [],
      outsideReads: new Map(), openSteps: new Map(), selected: null, partyHidden: false, partySig: '', questionSession: null,
      raw: new Map(), con: newConsoleState(),
      done: new Map(), // body id -> scene seconds when a root agent finished a task (the radar's badge)
      confirmTimer: null,
      asked: '', // the sentence the open card already says: AETHER's next text is that same question, not shown twice
    };
    const later = deps.setTimeout || ((fn, ms) => setTimeout(fn, ms));
    const unlater = deps.clearTimeout || ((id) => clearTimeout(id));
    const sprites = makeSprites(deps.makeCanvas || (typeof document !== 'undefined' ? (w, h) => { const c = document.createElement('canvas'); c.width = w; c.height = h; return c; } : null));
    const ripple = () => { s.ripples.push((now() - s.started) / 1000); while (s.ripples.length > 4) s.ripples.shift(); };
    const button = (cls, text, onClick) => { const b = el('button', cls, text); b.type = 'button'; if (onClick) b.addEventListener('click', onClick); return b; };

    /**
     * opts.reply: a notice that answers the user (an error, a stop) and must not fold away with the steps.
     * opts.done / opts.paused / opts.confirm: what the card or row of that kind of message draws, kept beside its text.
     */
    function addMessage(role, text, kind, opts) {
      const drawn = {};
      for (const key of ['done', 'paused', 'confirm']) if (opts && opts[key]) drawn[key] = opts[key];
      s.thread.push({ id: ++s.seq, role, text, kind: kind || '', reply: !!(opts && opts.reply), at: now(), ...drawn });
      while (s.thread.length > 80) s.thread.shift();
      renderThread(role === 'user');
    }

    // ---- the chat: one block per exchange; the user's words, the steps folded, then the answer as a card ----------
    function msgNode(m) {
      const row = el('div', `ae-msg ${m.kind ? 'ae-' + m.kind : ''}`.trim(), m.text);
      row.dataset.role = m.role;
      return row;
    }

    const clock = (ms) => { if (!ms) return ''; const d = new Date(ms); return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`; };

    function inlineNodes(spans) {
      return spans.map((sp) => (sp.kind === 'code' ? el('code', 'ae-ans-code', sp.text) : sp.kind === 'bold' ? el('strong', '', sp.text) : sp.text));
    }

    function blockNode(b) {
      if (b.type === 'list') {
        const ul = el('ul', 'ae-ans-list');
        for (const item of b.items) { const li = el('li'); li.append(...inlineNodes(item)); ul.append(li); }
        return ul;
      }
      const p = el('p', b.type === 'lead' ? 'ae-ans-lead' : 'ae-ans-p');
      p.append(...inlineNodes(b.inline));
      return p;
    }

    /** AETHER's answer as a card: meta line, the lead, the paragraphs and lists, the labelled sections. */
    function answerNode(m, turn) {
      const card = el('article', 'ae-ans');
      card.setAttribute('aria-label', 'Respuesta de AETHER');
      const meta = el('div', 'ae-ans-meta');
      meta.append(el('span', 'ae-ans-who', '◈ AETHER'));
      if (m.at) meta.append(el('time', 'ae-ans-time', clock(m.at)));
      meta.append(el('span', 'ae-ans-hash', hash7(`${turn}:${m.id}`)));
      card.append(meta);
      for (const b of answerBlocks(m.text)) {
        if (b.type !== 'section') { card.append(blockNode(b)); continue; }
        const sec = el('section', 'ae-ans-sec');
        sec.dataset.key = b.key;
        const glyph = el('span', 'ae-ans-gl', b.glyph);
        glyph.setAttribute('aria-hidden', 'true');
        const title = el('h4', 'ae-ans-sec-title');
        title.append(glyph, b.title);
        sec.append(title, ...b.blocks.map(blockNode));
        card.append(sec);
      }
      return card;
    }

    /** A root agent finished its task: a card in the agent's own colour, apart from AETHER's answers and notes. */
    function doneNode(m) {
      const d = m.done;
      const card = el('article', 'ae-done');
      card.setAttribute('aria-label', `${d.label} terminó su tarea`);
      const hue = (s.raw.get(d.bodyId) || {}).hue;
      if (hue && card.style && card.style.setProperty) card.style.setProperty('--hue', colors(hue));
      const glyph = el('span', 'ae-done-gl', '✓');
      glyph.setAttribute('aria-hidden', 'true');
      const head = el('div', 'ae-done-head');
      head.append(glyph, el('strong', 'ae-done-title', `${d.label} terminó su tarea`));
      if (m.at) head.append(el('time', 'ae-ans-time', clock(m.at)));
      card.append(head);
      const facts = [d.project, d.agent, d.model, d.subs ? plural(d.subs, 'subagente', 'subagentes') : ''].filter(Boolean);
      if (facts.length) card.append(el('div', 'ae-done-facts', facts.join(' · ')));
      const open = button('ae-done-open', 'Abrir consola', () => { if (s.scene.bodies.some((b) => b.id === d.bodyId)) openAgent(d.bodyId, false); });
      open.setAttribute('aria-label', `Abrir la consola de ${d.label}`);
      card.append(open);
      return card;
    }

    /** A root agent that only paused: one muted line, never a card; the pause mark takes the agent's own colour. */
    function pausedNode(m) {
      const p = m.paused;
      const row = el('div', 'ae-paused');
      const hue = (s.raw.get(p.bodyId) || {}).hue;
      if (hue && row.style && row.style.setProperty) row.style.setProperty('--hue', colors(hue));
      const glyph = el('span', 'ae-paused-gl');
      glyph.setAttribute('aria-hidden', 'true');
      const text = el('span', 'ae-paused-text');
      text.append(el('strong', 'ae-paused-who', p.label), p.status);
      row.append(glyph, text);
      if (m.at) row.append(el('time', 'ae-ans-time', clock(m.at)));
      return row;
    }

    /** A text AETHER will send (to whom, above it) or lines it quotes: a labelled block of its own, scrolling inside when long. */
    function quoteNode(p) {
      const prompt = p.kind === 'prompt';
      const label = p.label || (prompt ? 'Texto que se enviará' : 'Datos citados');
      const box = el('figure', 'ae-cf-block');
      box.dataset.kind = p.kind;
      const body = prompt ? el('blockquote', 'ae-cf-prompt', p.text) : el('div', 'ae-cf-data');
      if (!prompt) body.append(...p.text.replace(/\r\n?/g, '\n').replace(/\n+$/, '').split('\n').map((line) => el('div', 'ae-cf-row', line)));
      body.tabIndex = 0; // a long text scrolls inside its block, so the keyboard has to reach it
      body.setAttribute('role', 'group');
      body.setAttribute('aria-label', label);
      box.append(el('figcaption', 'ae-cf-label', label), body);
      return box;
    }

    /**
     * A confirmation as a card: what AETHER will do, each text it will send and each thing it quotes in a block of its
     * own, why it is dangerous, and how to answer. Approving stays the user's typed words: the card has no control.
     */
    function confirmNode(m) {
      const c = m.confirm;
      const title = c.title || (c.dangerous ? 'Acción peligrosa' : 'Confirmación');
      const card = el('article', 'ae-cf');
      card.dataset.tone = c.dangerous ? 'danger' : 'ask';
      card.setAttribute('aria-label', `${c.dangerous ? 'AETHER pide autorización para algo peligroso' : 'AETHER pide confirmación'}: ${title}`);
      const glyph = el('span', 'ae-cf-gl', c.dangerous ? '!' : '?');
      glyph.setAttribute('aria-hidden', 'true');
      const head = el('div', 'ae-cf-head');
      head.append(glyph, el('strong', 'ae-cf-title', title));
      if (m.at) head.append(el('time', 'ae-ans-time', clock(m.at)));
      card.append(head);
      for (const p of c.parts) {
        if (p.kind !== 'action') card.append(quoteNode(p));
        else if (p.text) card.append(el('p', 'ae-cf-action', p.text));
      }
      if (c.dangerous) {
        const why = el('div', 'ae-cf-danger');
        why.append(el('span', 'ae-cf-label', 'Peligro'));
        if (c.reasons.length) { const list = el('ul', 'ae-cf-reasons'); list.append(...c.reasons.map((r) => el('li', '', r))); why.append(list); }
        card.append(why);
      }
      const how = el('p', 'ae-cf-how');
      if (!c.dangerous) how.textContent = 'Responde sí o no.';
      else if (c.phrase) how.append('Para autorizarlo escribe exactamente ', el('code', 'ae-cf-phrase', c.phrase), '; o «no» para cancelar.');
      else how.textContent = 'Para autorizarlo escribe exactamente la frase que AETHER te pide; o «no» para cancelar.';
      card.append(how);
      return card;
    }

    /** One message of a turn, drawn by what it is: an answer, a finished or paused agent, a confirmation, or a plain line. */
    function partNode(m, turn) {
      if (m.role === 'aether' && !m.kind) return answerNode(m, turn);
      if (m.kind === 'done' && m.done) return doneNode(m);
      if (m.kind === 'paused' && m.paused) return pausedNode(m);
      if (m.confirm) return confirmNode(m);
      return msgNode(m);
    }

    /** The one card a busy turn shows instead of its intermediate text: how far it got and the latest tool line. */
    function pendingNode(x) {
      const card = el('div', 'ae-pending-turn');
      card.setAttribute('aria-busy', 'true');
      card.append(el('div', 'ae-pend-title', `AETHER está investigando · ${plural(x.steps, 'paso', 'pasos')}`));
      const lines = x.parts.filter((p) => p.type === 'steps').flatMap((p) => p.items).filter((m) => m.kind === 'tool' || m.kind === 'tool-bad');
      if (lines.length) card.append(el('div', 'ae-pend-step', lines[lines.length - 1].text));
      const skel = el('div', 'ae-skel');
      skel.setAttribute('aria-hidden', 'true');
      skel.append(el('i'), el('i'), el('i'));
      card.append(skel, el('p', 'ae-pend-note', 'La respuesta aparece completa cuando termine.'));
      return card;
    }

    function renderThread(toBottom) {
      if (!ui.thread) return;
      const t = ui.thread;
      // keep reading where the user is, unless they are at the end (or have just spoken)
      const atEnd = toBottom || t.scrollHeight === undefined || t.scrollHeight - t.scrollTop - (t.clientHeight || 0) < 48;
      const list = exchanges(s.thread);
      const ids = new Set(list.map(x => x.key));
      for (const id of s.outsideReads.keys()) if (!ids.has(id)) s.outsideReads.delete(id);
      const lastId = list.length ? list[list.length - 1].key : null;
      const nodes = list.map((x) => {
        const d = el('div', 'ae-turn');
        d.dataset.id = String(x.key);
        d.dataset.status = x.status;
        if (x.user) d.append(msgNode(x.user));
        const outside = s.outsideReads.get(x.key) || 0;
        if (outside) d.append(el('span', 'ae-outside-read', `leyó ${plural(outside, 'archivo', 'archivos')} fuera de tus proyectos`));
        x.parts.forEach((p, k) => {
          if (p.type === 'msg') { d.append(partNode(p.m, x.key)); return; }
          const stepsId = `${x.key}:${k}`;
          const st = el('details', 'ae-steps');
          st.open = s.openSteps.get(stepsId) === true; // folded unless the user opened it: nothing moves while AETHER works
          st.addEventListener('toggle', () => { s.openSteps.set(stepsId, st.open); });
          const bad = p.items.filter((m) => m.kind === 'tool-bad').length;
          st.append(el('summary', 'ae-steps-sum', `${plural(p.items.length, 'paso', 'pasos')}${bad ? ` · ${bad} ${bad === 1 ? 'falló' : 'fallaron'}` : ''}`));
          for (const m of p.items) st.append(msgNode(m));
          d.append(st);
        });
        if (s.busy && x.key === lastId && !x.reply) d.append(pendingNode(x));
        return d;
      });
      t.replaceChildren(...nodes);
      if (atEnd && t.scrollHeight !== undefined) t.scrollTop = t.scrollHeight;
    }

    function setEntity(state) {
      s.entity.state = LOOK[state] ? state : 'reposo';
      s.entity.since = now();
      ripple();
      if (ui.status) ui.status.textContent = STATE_LABEL[effectiveState(s.entity.state, s.scene)] || '';
      if (ui.root) ui.root.dataset.state = effectiveState(s.entity.state, s.scene);
    }

    /** Puts the keyboard back in the input after a turn, unless the user moved it on purpose somewhere else. */
    function restoreFocus() {
      s.chipFocus = null;
      if (!ui.input || !ui.input.focus || !s.mounted || !visible()) return;
      const active = deps.activeElement ? deps.activeElement() : (typeof document !== 'undefined' ? document.activeElement : null);
      const inComposer = (n) => n === ui.input || n === ui.send || !!(ui.chips && ui.chips.contains && ui.chips.contains(n));
      const nowhere = !active || active.disabled || String(active.tagName || '').toUpperCase() === 'BODY' || inComposer(active);
      if (nowhere) ui.input.focus({ preventScroll: true });
    }

    function setBusy(on) {
      const was = s.busy;
      s.busy = on;
      if (!ui.input) return;
      ui.input.disabled = on;
      syncPlaceholder();
      if (ui.send) ui.send.disabled = on;
      renderChips();
      if (was && !on) restoreFocus();
    }

    function onEvent(e) {
      if (!e || typeof e !== 'object') return;
      if (e.type === 'state') {
        setEntity(String(e.state || ''));
        if (['pensando', 'investigando', 'actuando', 'parado'].includes(String(e.state))) endConfirm();
        if (['reposo', 'parado'].includes(String(e.state)) && s.thread.at(-1)?.draft) {
          s.thread.pop();
          renderThread(false);
        }
      }
      else if (e.type === 'sayDelta') {
        const delta = String(e.text || '');
        if (!delta) return;
        const last = s.thread.at(-1);
        if (last && last.draft) {
          last.text += delta;
          renderThread(false);
        } else {
          s.thread.push({ id: ++s.seq, role: 'aether', text: delta, kind: 'note', draft: true, reply: false, at: now() });
          while (s.thread.length > 80) s.thread.shift();
          renderThread(false);
        }
      }
      else if (e.type === 'say') {
        const drafted = !!s.thread.at(-1)?.draft;
        if (drafted) s.thread.pop();
        const text = String(e.text || '');
        if (!text) return;
        // The question of the open card, word for word: the card already says it, so it is not written again as the reply.
        const repeated = !!s.asked && text === s.asked;
        if (repeated || e.final) s.asked = ''; // said, or the turn ended on something else
        // Only the final text is the answer; anything said on the way is a step, folded, never drawn as the reply.
        if (!repeated) addMessage('aether', text, e.final ? '' : 'note');
        else if (drafted) renderThread(false);
        if (e.final) speak(text);
      } else if (e.type === 'tool') {
        addMessage('aether', `${e.ok ? '✓' : '✕'} ${String(e.summary || e.tool || '')}`, e.ok ? 'tool' : 'tool-bad');
        s.entity.boost = 0.12;
      } else if (e.type === 'toolWaiting') {
        // The call stopped at a question for the user (its card follows): a step that waits, never a failed one.
        addMessage('aether', `⏳ ${String(e.tool || '')}: ${String(e.summary || '')}`, 'tool');
      } else if (e.type === 'outsideRead') {
        const turn = exchanges(s.thread).at(-1);
        if (!turn || !Number.isSafeInteger(e.count) || e.count <= 0) return;
        const total = (s.outsideReads.get(turn.key) || 0) + e.count;
        if (!Number.isSafeInteger(total)) return;
        s.outsideReads.set(turn.key, total);
        renderThread();
      } else if (e.type === 'confirm') {
        const danger = Array.isArray(e.danger) && e.danger.length;
        s.confirming = true;
        renderChips();
        const card = confirmCard(e);
        s.asked = card.fold;
        addMessage('aether', danger ? `⚠ ${e.what}` : `¿${e.what}?`, danger ? 'confirm-danger' : 'confirm', { confirm: card });
        if (!danger) renderQuick();
        armExpiry(e.expiresAt);
      } else if (e.type === 'engine') {
        onEngine(e);
      } else if (e.type === 'cleared') {
        endConfirm();
        s.asked = '';
        s.thread = []; s.openSteps.clear(); renderThread();
      }
    }

    /** Which engine answers, in the header; and, when the answer came from the other one, a line saying so. */
    function onEngine(e) {
      const name = Settings ? Settings.engineName(e.engine) : '';
      if (!name || !ui.engine) return;
      const hop = !!(Settings && Settings.engineName(e.fellBackFrom));
      ui.engine.textContent = `Motor: ${name}${hop ? ' (respaldo)' : ''}`;
      ui.engine.hidden = false;
      const notice = Settings ? Settings.hopNotice(e) : '';
      if (notice) addMessage('aether', notice, 'note');
    }

    // "Sí" / "No" are only shortcuts for typing the same word; the answer is read by Rust from the text.
    function endConfirm() {
      disarmExpiry();
      if (s.confirming) { s.confirming = false; renderChips(); }
    }

    function disarmExpiry() { if (s.confirmTimer != null) { unlater(s.confirmTimer); s.confirmTimer = null; } }

    /**
     * Rust drops a question after `expiresAt` (epoch ms) and refuses a late yes, so the screen must stop offering one:
     * otherwise the Sí/No row and the hidden suggestions outlive the question and the chat looks stuck on it.
     * A question without a usable deadline is left to the other ways it ends (an answer, a new turn, `cleared`).
     */
    function armExpiry(expiresAt) {
      disarmExpiry();
      if (!Number.isFinite(expiresAt)) return;
      s.confirmTimer = later(() => {
        s.confirmTimer = null;
        if (!s.confirming) return;
        if (ui.quick) { ui.quick.hidden = true; ui.quick.replaceChildren(); }
        endConfirm();
        addMessage('aether', 'La pregunta caducó sin respuesta, así que no hice nada. Pídemelo otra vez si lo quieres.', 'alert');
      }, Math.max(0, expiresAt - Date.now()));
    }

    /** The suggestions under the input: rebuilt only when they change (so focus stays), disabled while busy. */
    function renderChips() {
      if (!ui.chips) return;
      ui.chips.hidden = !!s.confirming;
      const specs = chipSpecs({ summary: s.scene && s.scene.summary, session: s.questionSession });
      const sig = specs.map((c) => c.key).join('|');
      if (sig !== s.chipSig) {
        const refocus = s.chipFocus;
        s.chipSig = sig;
        ui.chips.replaceChildren(...specs.map((c) => {
          const b = button('ae-chip-action', c.label, () => send(c.text));
          b.dataset.chip = c.key;
          b.setAttribute('title', c.text);
          return b;
        }));
        if (refocus) {
          s.chipFocus = null;
          const same = [...ui.chips.children].find((b) => b.dataset.chip === refocus);
          const target = same && !same.disabled ? same : ui.input;
          if (target && target.focus) target.focus();
        }
      }
      for (const b of ui.chips.children) b.disabled = !!s.busy;
    }

    function renderQuick() {
      if (!ui.quick) return;
      ui.quick.hidden = false;
      ui.quick.replaceChildren(button('ae-chip', 'Sí', () => send('sí')), button('ae-chip', 'No', () => send('no')));
    }

    async function send(text, opts) {
      // `ui.input` is gone while the AETHER view is not mounted: an answer from elsewhere (`answer`) still works.
      const value = String(text == null ? (ui.input ? ui.input.value : '') : text).trim();
      if (!value || s.busy) return;
      s.voiceTurn = !!(opts && opts.voice);
      if (!s.voiceTurn) cancelSpeech();
      if (ui.input) ui.input.value = '';
      if (ui.quick) { ui.quick.hidden = true; ui.quick.replaceChildren(); }
      endConfirm();
      s.asked = ''; // a new turn: whatever AETHER says now is not the question of an older card
      setBusy(true);
      addMessage('user', value);
      setEntity('escuchando');
      try {
        const args = s.voiceTurn ? { text: value, voice: true } : { text: value };
        if (s.questionSession) args.sessionId = s.questionSession.sessionId;
        await call('aether_say', args);
      } catch (err) {
        const msg = err && typeof err === 'object' && err.message ? String(err.message) : 'No se pudo completar.';
        addMessage('aether', msg, 'tool-bad', { reply: true });
      }
      setBusy(false);
      renderThread(); // the pending card goes once the turn is over
      if (s.entity.state !== 'parado' && s.entity.state !== 'esperando' && s.entity.state !== 'peligro') setEntity('reposo');
    }

    // The chat is always on the right; the settings drawer takes its place while open (the chat yields), so they never overlap.
    function toggleSettings(on) {
      if (!ui.settings) return;
      const open = ui.settings.toggle(typeof on === 'boolean' ? on : undefined);
      ui.gear.setAttribute('aria-expanded', String(open));
      ui.chat.hidden = open;
      if (!open && ui.thread.scrollHeight !== undefined) ui.thread.scrollTop = ui.thread.scrollHeight;
      if (still()) frame(); // the universe moves to the width that is left
    }

    async function stopAll() {
      stopListening(); cancelSpeech();
      try { await call('aether_stop'); } catch (e) { /* the entity still shows stopped */ }
      setBusy(false);
      setEntity('parado');
      addMessage('aether', 'Me detuve y apagué mi autonomía. Actívala de nuevo en Autonomía de AETHER cuando quieras.', 'note', { reply: true });
    }

    // ---- selecting an agent: its console opens at the left and the chat is scoped to its session -------------------
    /** The scene body the chat is scoped to, or null in the general chat. */
    function scopedBody() { return s.selected && s.questionSession ? s.scene.bodies.find((b) => b.id === s.selected) || null : null; }

    function syncPlaceholder() {
      if (!ui.input) return;
      const b = scopedBody();
      ui.input.placeholder = s.busy ? 'AETHER está en ello…' : b ? `Pregúntale a AETHER sobre ${b.label}…` : 'Dime qué necesitas…';
    }

    /** Everything the scope shows: the chip, the note for a session outside the scene, the placeholder, the chips. */
    function syncScope() {
      renderScopeChip();
      renderScope();
      syncPlaceholder();
    }

    const sessionOf = (id) => { const raw = s.raw.get(id); return raw && raw.sessionId ? { sessionId: String(raw.sessionId) } : null; };

    function openAgent(id, byParty) {
      s.selected = id;
      s.questionSession = sessionOf(id);
      s.con = newConsoleState();
      if (ui.conBody) ui.conBody.replaceChildren(ui.conCaret);
      syncScope();
      renderParty(true);
      renderConsole();
      // the member that was clicked has just been replaced by the console: the keyboard goes with it
      if (byParty && ui.conClose && ui.conClose.focus) ui.conClose.focus({ preventScroll: true });
      if (still()) frame();
    }

    /** Back to the general chat: console closed, party back, no session in the questions. */
    function goGeneral(focusInput) {
      s.selected = null;
      s.questionSession = null;
      s.con = newConsoleState();
      syncScope();
      renderParty(true);
      renderConsole();
      if (focusInput && ui.input && ui.input.focus) ui.input.focus({ preventScroll: true });
      if (still()) frame();
    }

    function select(id, byParty) {
      if (s.selected === id) goGeneral(false); else openAgent(id, byParty);
    }

    function onRootKey(e) {
      if (!e || e.key !== 'Escape' || !s.selected || e.defaultPrevented) return;
      if (e.preventDefault) e.preventDefault();
      goGeneral(true);
    }

    // ---- the console: simple, live, read-only; it updates in place so the scroll and the keyboard stay where they are
    function lineNode(it) {
      const kind = GLYPH[it.kind] !== undefined ? it.kind : 'other';
      const li = el('li', `ae-ln ae-ln-${kind}`);
      li.dataset.kind = kind;
      li.setAttribute('title', KIND_WORD[kind]);
      const g = el('span', 'ae-ln-g', GLYPH[kind]);
      g.setAttribute('aria-hidden', 'true');
      li.append(el('time', 'ae-ln-t', clock(it.ts)), g, el('span', 'ae-ln-tx', String(it.text == null ? '' : it.text)));
      return li;
    }

    const lineKey = (it) => (it.id != null ? String(it.id) : `${it.ts}|${it.kind}|${it.text}`);
    const consoleAtEnd = () => { const b = ui.conBody; return b.scrollHeight === undefined || b.scrollHeight - b.scrollTop - (b.clientHeight || 0) < 8; };
    const consoleToEnd = () => { if (ui.conBody.scrollHeight !== undefined) ui.conBody.scrollTop = ui.conBody.scrollHeight; };
    function clearUnseen() { s.con.unseen = 0; if (ui.conNew) ui.conNew.hidden = true; }
    function showUnseen() {
      const n = s.con.unseen;
      if (!n) { clearUnseen(); return; }
      ui.conNewBtn.textContent = `↓ ${n} ${n === 1 ? 'línea nueva' : 'líneas nuevas'}`;
      ui.conNew.hidden = false;
    }

    function renderConsole() {
      if (!ui.console) return;
      const b = s.selected && s.scene.bodies.find((x) => x.id === s.selected);
      if (!b) { ui.console.hidden = true; return; }
      const raw = s.raw.get(b.id) || {};
      const c = s.con;
      if (c.id !== b.id) { c.id = b.id; ui.conFollow.checked = true; clearUnseen(); }
      ui.console.hidden = false;
      ui.console.setAttribute('aria-label', `Consola de ${b.label}`);
      ui.console.style.setProperty('--hue', colors(b.hue));
      ui.console.dataset.state = b.state;
      const role = raw.role || b.agent;
      const headSig = JSON.stringify([b.label, role, b.project, b.model, b.state, b.agent, b.source]);
      if (headSig !== c.headSig) {
        c.headSig = headSig;
        ui.conSprite.replaceChildren(spriteNode(b.agent, b.source, 'md'));
        ui.conName.textContent = `${b.label} · ${role}`;
        ui.conSub.textContent = `HEAD → ${b.project || '—'}${b.model ? ` · ${b.model}` : ''}`;
        ui.conState.replaceChildren(exitNode(b.state));
      }
      const question = b.state === 'waiting' && raw.ask ? String(raw.ask) : '';
      ui.conAsk.hidden = !question;
      ui.conAsk.textContent = question ? `? Te necesita: ${question}` : '';
      ui.conCaret.hidden = b.state !== 'active';

      // the lines: keep the ones that are still there, add the new ones at the end, drop what fell out of the window
      const items = (Array.isArray(raw.activity) ? raw.activity : []).slice(-MAX_LINES);
      const keys = new Set(items.map(lineKey));
      for (const [k, l] of c.lines) if (!keys.has(k)) { l.node.remove(); c.lines.delete(k); }
      const wasAtEnd = consoleAtEnd();
      let added = 0;
      for (const it of items) {
        const k = lineKey(it);
        const sig = `${it.kind}|${it.text}`;
        const have = c.lines.get(k);
        if (have && have.sig === sig) continue;
        const node = lineNode(it);
        if (have) { ui.conBody.insertBefore(node, have.node); have.node.remove(); } else {
          ui.conBody.insertBefore(node, ui.conCaret);
          if (c.primed) { added++; node.classList.add('ae-ln-fresh'); }
        }
        c.lines.set(k, { node, sig });
      }
      if (!c.primed) { c.primed = true; consoleToEnd(); } else if (added) {
        if (c.follow && wasAtEnd) { consoleToEnd(); clearUnseen(); } else { c.unseen += added; showUnseen(); }
      }

      const subSig = JSON.stringify(b.subs.map((x) => [x.id, x.role, x.state]));
      if (subSig !== c.treeSig) {
        c.treeSig = subSig;
        ui.conTree.hidden = !b.subs.length;
        ui.conTree.replaceChildren(...b.subs.map((x, i) => {
          const row = el('li', 'ae-con-tree-row');
          row.dataset.state = x.state;
          row.append(el('span', 'ae-con-tree-br', i === b.subs.length - 1 ? '└─' : '├─'), ' ', el('span', 'ae-con-tree-g', '⑂'), ' ', el('span', 'ae-con-tree-role', x.role), ' ', exitNode(x.state));
          return row;
        }));
      }
    }

    // ---- the party: every agent as a member, one opens at a time, in step with the target lock on the canvas ------

    function partySignature() {
      return JSON.stringify([s.selected, s.partyHidden, s.scene.bodies.map((b) => [b.id, b.label, b.state, b.project, b.model, b.source, b.subs.map((x) => [x.id, x.role, x.state])])]);
    }

    function spriteNode(agent, source, size) {
      if (deps.mascot) return deps.mascot(agent, size, source);
      const n = el('span', 'ae-sprite'); n.dataset.agent = agent || ''; n.setAttribute('aria-hidden', 'true');
      return n;
    }

    function exitNode(state) {
      const [glyph, word] = EXIT[state] || EXIT.idle;
      const n = el('span', 'ae-exit');
      n.dataset.state = state;
      n.append(el('b', 'ae-exit-g', glyph), el('span', 'ae-exit-w', ` ${word}`));
      return n;
    }

    function renderParty(force) {
      if (!ui.party) return;
      ui.party.hidden = !!s.selected; // the console takes the left side while an agent is open
      const sig = partySignature();
      if (!force && sig === s.partySig) return;
      s.partySig = sig;
      if (s.selected && !s.scene.bodies.some((b) => b.id === s.selected)) s.selected = null;
      ui.party.dataset.collapsed = s.partyHidden ? 'true' : 'false';
      ui.partyToggle.setAttribute('aria-expanded', String(!s.partyHidden));
      ui.partyToggle.textContent = `Agentes · ${s.scene.bodies.length}`;
      ui.partyList.hidden = s.partyHidden;
      if (!s.scene.bodies.length) { ui.partyList.replaceChildren(el('p', 'ae-party-empty', 'Ningún agente a la vista. Pídeme que inicie uno.')); return; }
      ui.partyList.replaceChildren(...s.scene.bodies.map((b) => {
        const open = s.selected === b.id;
        const item = el('div', 'ae-member');
        item.dataset.id = b.id; item.dataset.state = b.state; item.dataset.open = String(open);
        if (b.source) item.dataset.source = b.source;
        item.style.setProperty('--hue', colors(b.hue));
        const head = button('ae-member-sum', null, () => select(b.id, true));
        head.setAttribute('aria-expanded', String(open));
        const names = el('span', 'ae-member-names');
        names.append(el('b', 'ae-member-name', b.label), el('span', 'ae-member-sub', b.project && b.project !== b.label ? b.project : (b.agent || '')));
        head.append(spriteNode(b.agent, b.source, 'md'), names, exitNode(b.state));
        if (b.subs.length) head.append(el('span', 'ae-member-subs', `+${b.subs.length} sub`));
        item.append(head);
        if (open) {
          const body = el('div', 'ae-member-body');
          const facts = el('dl', 'ae-facts');
          const fact = (k, v) => { if (v) facts.append(el('dt', '', k), el('dd', '', v)); };
          fact('agente', b.agent); fact('origen', b.source); fact('proyecto', b.project); fact('modelo', b.model);
          body.append(facts);
          if (b.subs.length) {
            const subs = el('ul', 'ae-subs');
            subs.setAttribute('aria-label', 'Subagentes');
            for (const x of b.subs) {
              const li = el('li', 'ae-sub-row');
              li.dataset.state = x.state;
              li.append(spriteNode(x.agent || b.agent, x.source || b.source, 'sm'), el('span', 'ae-sub-role', x.role), exitNode(x.state));
              subs.append(li);
            }
            body.append(subs);
          } else body.append(el('p', 'ae-none', 'Sin subagentes.'));
          // Hides the agent from every view (the flag is persisted by the backend; AETHER can show it again). Nothing is deleted.
          const sid = sessionOf(b.id);
          if (sid) body.append(button('ae-chip ae-hide', 'Ocultar', () => {
            Promise.resolve(call('hide_agent', { sessionId: sid.sessionId })).then(() => { s.hiddenIds.add(b.id); refreshScene(); if (deps.onAgentsChanged) deps.onAgentsChanged(); }).catch(() => {});
          }));
          // Fills the bar for the user to send or change: nothing is sent on its own.
          body.append(button('ae-chip ae-ask', 'Preguntar a AETHER', () => {
            ui.input.value = `¿Qué está haciendo ${b.label}${b.project && b.project !== b.label ? ` en ${b.project}` : ''}?`;
            if (ui.input.focus) ui.input.focus();
          }));
          item.append(body);
        }
        return item;
      }));
    }

    function onCanvasClick(e) {
      if (!ui.canvas || !ui.canvas.getBoundingClientRect) return;
      const r = ui.canvas.getBoundingClientRect();
      const x = (e.clientX || 0) - (r.left || 0), y = (e.clientY || 0) - (r.top || 0);
      const id = hitTest(s.scene, Math.max(200, Math.floor(r.width || 800)), Math.max(160, Math.floor(r.height || 500)), (now() - s.started) / 1000, still(), x, y, s.focus);
      if (!id) { if (s.selected) goGeneral(false); return; } // a click on empty space goes back to the general chat
      s.partyHidden = false;
      select(id);
    }

    // ---- voice: push to talk (the browser's recognition) and spoken answers (the system voice) ----------------
    const MIC_ERRORS = {
      'not-allowed': 'No tengo permiso para usar el micrófono.', 'service-not-allowed': 'El sistema no deja usar el reconocimiento de voz.',
      'no-speech': 'No te oí. Prueba otra vez.', 'audio-capture': 'No encuentro un micrófono.', network: 'El reconocimiento de voz necesitó internet y no lo tuvo.',
      'language-not-supported': 'Ese idioma no está disponible para el reconocimiento de voz.',
    };

    function micState() {
      if (!ui.mic) return;
      ui.mic.classList.toggle('on', s.listening);
      ui.mic.setAttribute('aria-pressed', String(s.listening));
      ui.mic.setAttribute('aria-label', s.listening ? 'Micrófono encendido: pulsa para terminar' : (voiceOK ? 'Pulsar para hablar' : 'Voz no disponible'));
      if (ui.root) ui.root.dataset.mic = s.listening ? 'on' : 'off';
    }

    function startListening() {
      if (!voiceOK || s.listening || s.busy) return;
      cancelSpeech();
      let rec;
      try { rec = new speech.Recognition(); } catch (e) { addMessage('aether', 'No pude encender el micrófono.', 'tool-bad', { reply: true }); return; }
      rec.lang = speech.lang || 'es-ES'; rec.interimResults = true; rec.continuous = false; rec.maxAlternatives = 1;
      let said = '';
      rec.onresult = (ev) => {
        let interim = '';
        for (let i = ev.resultIndex || 0; i < ev.results.length; i++) {
          const r = ev.results[i];
          if (r.isFinal) said += r[0].transcript; else interim += r[0].transcript;
        }
        ui.input.value = (said + interim).trim();
      };
      rec.onerror = (ev) => {
        const code = ev && ev.error;
        if (code && code !== 'aborted') { const m = MIC_ERRORS[code] || 'El reconocimiento de voz falló.'; addMessage('aether', m, 'tool-bad', { reply: true }); }
      };
      rec.onend = () => {
        s.listening = false; s.rec = null; micState();
        const heard = said.trim();
        if (heard) send(heard, { voice: true }); else { ui.input.value = ''; if (s.entity.state === 'escuchando') setEntity('reposo'); }
      };
      s.rec = rec; s.listening = true; micState(); setEntity('escuchando');
      try { rec.start(); } catch (e) { s.listening = false; s.rec = null; micState(); }
    }

    function stopListening() {
      if (s.rec) { try { s.rec.stop(); } catch (e) { /* already stopped */ } }
    }

    function cancelSpeech() { if (speech.synth && speech.synth.cancel) { try { speech.synth.cancel(); } catch (e) { /* nothing speaking */ } } }

    /** Spoken answers only follow a spoken question, and "Silenciar" cuts them at once. */
    function speak(text) {
      if (!speech.synth || !speech.Utterance || !s.voiceTurn || s.muted) return;
      cancelSpeech();
      const u = new speech.Utterance(text.replace(/[⚠✓✕«»]/g, ' '));
      u.lang = speech.lang || 'es-ES';
      const voices = speech.synth.getVoices ? speech.synth.getVoices() : [];
      const es = voices.find((v) => v.lang && v.lang.toLowerCase().startsWith('es'));
      if (es) u.voice = es;
      u.onstart = () => setEntity('hablando');
      u.onend = () => { if (s.entity.state === 'hablando') setEntity('reposo'); };
      speech.synth.speak(u);
    }

    // ---- the header: state, subscription limits in one line, and the summary in words ---------------------------
    /** The usage strip can take one or two lines: the panels under the header follow its real height. */
    function syncHeadSpace() {
      if (!ui.head || !ui.root || !ui.root.style || !ui.head.getBoundingClientRect) return;
      const box = ui.head.getBoundingClientRect();
      if (box && box.height) ui.root.style.setProperty('--ae-head-bottom', `${Math.ceil(12 + box.height + 12)}px`);
    }

    /** The app shell supplies the usage strip (the same data as the Thread rail); without it the slot stays empty. */
    function renderUsage() {
      if (!ui.usage) return;
      const strip = deps.getUsage ? deps.getUsage() : null;
      ui.usage.replaceChildren(...(strip ? [strip] : []));
      syncHeadSpace();
    }

    /**
     * A root agent that finished a task keeps its mark on the radar until it works again (a short grace covers the
     * refresh that lands before the state settles) or leaves the scene; `doneAt` is what `drawFrame` reads.
     */
    function markDone() {
      const at = (now() - s.started) / 1000;
      for (const [id, since] of [...s.done]) {
        const body = s.scene.bodies.find((b) => b.id === id);
        if (!body || (body.state === 'active' && at - since > DONE_GRACE)) { s.done.delete(id); continue; }
        body.doneAt = since;
      }
    }

    /** The root body of the scene that `info.sessionId` names, or null: what the app shell's news about an agent points at. */
    function rootBody(info) {
      const sessionId = info && typeof info.sessionId === 'string' ? info.sessionId : '';
      if (!sessionId) return null;
      // The view may be on another screen, with the scene of the last time it was drawn: read the sessions as they are now.
      syncScene();
      return s.scene.bodies.find((b) => (s.raw.get(b.id) || {}).sessionId === sessionId) || null;
    }

    /**
     * Called by the app shell when a root agent ends a turn live while it still waits for sub-agents or for a background
     * process it launched (`{ sessionId, subagents, processes }`): it is not finished, so there is no card and no radar
     * mark, only one quiet status row, rewritten in place while it is still the newest thing in the thread.
     */
    function taskPaused(info) {
      const body = rootBody(info);
      if (!body) return;
      const count = (v) => (Number.isSafeInteger(v) && v > 0 ? v : 0);
      const subs = count(info.subagents), procs = count(info.processes);
      const waits = [subs ? plural(subs, 'subagente', 'subagentes') : '', procs ? `${plural(procs, 'proceso', 'procesos')} en segundo plano` : ''].filter(Boolean).join(' y ');
      const paused = { bodyId: body.id, label: body.label, status: ` en pausa${waits ? ` · espera ${waits}` : ''}` };
      const text = paused.label + paused.status;
      const last = s.thread.at(-1);
      if (last && last.kind === 'paused' && last.paused && last.paused.bodyId === body.id) {
        Object.assign(last, { text, paused, at: now() });
        renderThread(false);
      } else addMessage('aether', text, 'paused', { paused });
    }

    /**
     * Called by the app shell when a root agent (never a sub-agent) ends a turn live. Marks it on the radar and says so in
     * the chat with a card of its own, so it is not lost among the plain lines. A session the radar does not show as a
     * root body is ignored: nothing to point at.
     */
    function taskDone(info) {
      const body = rootBody(info);
      if (!body) return;
      s.done.set(body.id, (now() - s.started) / 1000);
      body.doneAt = s.done.get(body.id);
      const raw = s.raw.get(body.id) || {};
      addMessage('aether', `${body.label} terminó su tarea`, 'done', {
        done: { bodyId: body.id, label: body.label, agent: body.agent, project: body.project || '', model: body.model || '', subs: body.subs.length, role: raw.role || '' },
      });
      ripple();
      if (still()) frame();
    }

    /** The data half of a refresh: no DOM, so it also runs while the view is not on screen. */
    function syncScene() {
      // an agent that changes state glides to its new ring: the scene remembers where it came from
      const list = deps.getSessions ? deps.getSessions() : [];
      s.raw = new Map(list.map((x) => [x.id, x])); // the console reads the activity from the sessions as given
      s.scene = carryTransitions(s.scene, buildScene(list, deps.getAlerts ? deps.getAlerts() : []), (now() - s.started) / 1000);
      markDone();
      if (s.selected && !s.scene.bodies.some((b) => b.id === s.selected)) { s.selected = null; s.questionSession = null; s.con = newConsoleState(); } // it left the scene
      else if (s.selected) {
        const sid = sessionOf(s.selected), was = s.questionSession;
        if ((sid && sid.sessionId) !== (was && was.sessionId)) s.questionSession = sid; // it got (or lost) a session
      }
    }

    function refreshScene() {
      syncScene();
      if (ui.root) {
        ui.root.dataset.agents = String(s.scene.summary.total);
        ui.root.dataset.alerts = String(s.scene.summary.alerts);
      }
      if (ui.status) ui.status.textContent = STATE_LABEL[effectiveState(s.entity.state, s.scene)] || '';
      if (ui.root) ui.root.dataset.state = effectiveState(s.entity.state, s.scene);
      if (ui.summary) {
        const sm = s.scene.summary;
        ui.summary.textContent = sm.total ? `${sm.total} ${sm.total === 1 ? 'agente' : 'agentes'} · ${sm.active} trabajando · ${sm.waiting} esperándote${sm.alerts ? ` · ${sm.alerts} ${sm.alerts === 1 ? 'alerta' : 'alertas'}` : ''}` : 'Aún no veo ningún agente.';
      }
      renderUsage();
      renderScopeChip();
      syncPlaceholder();
      renderScope();
      renderParty(false);
      renderConsole();
    }

    /** The width the open side panels leave free, in canvas pixels, so the universe is never under them. */
    function focusOf(rect, w) {
      const box = (n) => { const r = n && !n.hidden && n.getBoundingClientRect ? n.getBoundingClientRect() : null; return r && r.width > 0 && Number.isFinite(r.left) && Number.isFinite(r.right) ? r : null; };
      const left = Number.isFinite(rect.left) ? rect.left : 0;
      const lead = box(ui.console) || (!s.partyHidden && box(ui.party)); // the console replaces the party
      const side = box(ui.chat) || (ui.settings && box(ui.settings.node)); // the settings take the chat's place, never both
      const x0 = lead ? lead.right - left + 8 : 0, x1 = side ? side.left - left - 8 : w;
      return x0 || x1 !== w ? { x0, x1 } : null;
    }

    function frame() {
      if (!ui.canvas || !ui.ctx) return;
      const rect = ui.canvas.getBoundingClientRect ? ui.canvas.getBoundingClientRect() : { width: 800, height: 500 };
      const w = Math.max(200, Math.floor(rect.width || 800)), h = Math.max(160, Math.floor(rect.height || 500));
      const dpr = (typeof window !== 'undefined' && window.devicePixelRatio) || 1;
      if (ui.canvas.width !== Math.floor(w * dpr) || ui.canvas.height !== Math.floor(h * dpr)) { ui.canvas.width = Math.floor(w * dpr); ui.canvas.height = Math.floor(h * dpr); }
      ui.ctx.setTransform && ui.ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      const t = (now() - s.started) / 1000;
      if (s.entity.boost > 0) s.entity.boost = Math.max(0, s.entity.boost - 0.004);
      const entity = { ...s.entity, state: effectiveState(s.entity.state, s.scene), ripples: s.ripples, selected: s.selected };
      s.focus = focusOf(rect, w);
      drawFrame(ui.ctx, w, h, t, s.scene, entity, { still: still(), colors, sprites, focus: s.focus });
    }

    function loop(token) {
      if (token !== s.loop || !s.mounted) return;
      if (!visible()) return; // another view took over: the loop ends until this one is mounted again
      if (!still()) { frame(); raf(() => loop(token)); }
    }

    function start() {
      s.loop++;
      frame();
      if (!still()) raf(() => loop(s.loop));
    }

    async function loadHistory() {
      if (s.loaded) return;
      s.loaded = true;
      try {
        const turns = await call('aether_history');
        if (Array.isArray(turns) && !s.thread.length) {
          s.thread = turns.map((t) => ({ id: ++s.seq, role: t.role === 'user' ? 'user' : 'aether', text: String(t.text || ''), kind: '', reply: false }));
          renderThread(true);
        }
      } catch (e) { /* no history yet */ }
    }

    /**
     * The scope chip in the chat header: `→ todos · N agentes` in the general chat, `→ name · role ×` once an agent is
     * selected. It is rebuilt only when what it says changes, so the keyboard stays on its ×.
     */
    function renderScopeChip() {
      if (!ui.scopeChip) return;
      const b = scopedBody();
      const role = b ? ((s.raw.get(b.id) || {}).role || b.agent) : '';
      const sig = b ? `s|${b.label}|${role}` : `a|${s.scene.summary.total}`;
      if (sig === s.scopeSig) return;
      s.scopeSig = sig;
      if (!b) { ui.scopeChip.dataset.scope = 'all'; ui.scopeChip.textContent = `→ todos · ${plural(s.scene.summary.total, 'agente', 'agentes')}`; return; }
      ui.scopeChip.dataset.scope = 'session';
      const x = button('ae-scope-x', '×', () => goGeneral(true));
      x.setAttribute('aria-label', 'Volver a AETHER general');
      x.setAttribute('title', 'Volver a AETHER general (Esc)');
      ui.scopeChip.replaceChildren(el('span', 'ae-scope-name', `→ ${b.label} · ${role}`), x);
    }

    /** The note under the thread for a session that is asked about but is not in the scene (so it has no console). */
    function renderScope() {
      renderChips();
      if (!ui.scope) return;
      const outside = s.questionSession && !s.selected;
      ui.scope.hidden = !outside;
      ui.scope.replaceChildren();
      if (outside) ui.scope.append(el('span', '', `Sesión: ${s.questionSession.sessionId}`), button('ae-mini ae-scope-clear', 'Consulta general', () => { s.questionSession = null; syncScope(); }));
    }

    return {
      /** The Thread card's "ask": opens the console of that session when it is in the scene, else just scopes the questions. */
      focusSession(card) {
        const body = card && s.scene.bodies.find((b) => b.id === card.key || (card.sessionId && (s.raw.get(b.id) || {}).sessionId === card.sessionId));
        if (body) openAgent(body.id, false);
        else {
          if (s.selected) { s.selected = null; s.con = newConsoleState(); renderParty(true); renderConsole(); }
          s.questionSession = card?.sessionId ? { sessionId: String(card.sessionId) } : null;
          syncScope();
        }
        ui.input?.focus?.();
      },
      mount(rootNode) {
        ui.root = el('div', 'ae-root');
        ui.root.addEventListener('keydown', onRootKey);
        ui.canvas = el('canvas', 'ae-canvas');
        ui.canvas.setAttribute('aria-hidden', 'true');
        ui.canvas.addEventListener('click', onCanvasClick);
        ui.ctx = ui.canvas.getContext ? ui.canvas.getContext('2d') : null;
        ui.status = el('div', 'ae-status'); ui.status.setAttribute('aria-live', 'polite');
        ui.engine = el('div', 'ae-engine'); ui.engine.hidden = true;
        ui.engine.setAttribute('title', 'El motor que respondió por última vez; se cambia en Ajustes');
        ui.summary = el('div', 'ae-summary');
        ui.usage = el('div', 'ae-usage-slot');
        ui.stop = button('btn ae-stop', 'Parar todo', stopAll);
        ui.stop.setAttribute('title', 'Corta lo que AETHER esté haciendo y apaga su autonomía');
        // The chat: a right-hand panel that is always there. Header (title + scope chip), thread, then the composer.
        ui.thread = el('div', 'ae-thread'); ui.thread.setAttribute('role', 'log'); ui.thread.setAttribute('aria-label', 'Conversación con AETHER');
        ui.chat = el('aside', 'ae-chat');
        ui.chat.setAttribute('aria-label', 'Chat con AETHER');
        // The scope chip is the hook for the agent scope: data-scope is 'all' for the general chat.
        ui.scopeChip = el('span', 'ae-scope-chip'); ui.scopeChip.dataset.scope = 'all';
        const chatHead = el('header', 'ae-chat-head');
        chatHead.append(el('h3', 'ae-chat-title', 'AETHER'), ui.scopeChip);
        // The party.
        ui.party = el('aside', 'ae-party'); ui.party.setAttribute('aria-label', 'Tus agentes');
        ui.partyToggle = button('ae-party-toggle', 'Agentes · 0', () => { s.partyHidden = !s.partyHidden; renderParty(true); });
        ui.partyList = el('div', 'ae-party-list');
        ui.party.append(ui.partyToggle, ui.partyList);
        // The console of the selected agent (artboard #console): head, its question if it waits, the lines, the foot.
        ui.console = el('aside', 'ae-console'); ui.console.hidden = true;
        ui.conSprite = el('span', 'ae-con-sprite');
        ui.conName = el('div', 'ae-con-name'); ui.conSub = el('div', 'ae-con-sub');
        ui.conState = el('span', 'ae-con-state');
        ui.conClose = button('ae-con-close', '×', () => goGeneral(true));
        ui.conClose.setAttribute('aria-label', 'Cerrar consola y volver a AETHER general');
        ui.conClose.setAttribute('title', 'Cerrar consola (Esc) · no detiene el proceso');
        const names = el('div', 'ae-con-names'); names.append(ui.conName, ui.conSub);
        const conHead = el('header', 'ae-con-head'); conHead.append(ui.conSprite, names, ui.conState, ui.conClose);
        ui.conAsk = el('div', 'ae-con-ask'); ui.conAsk.setAttribute('role', 'status'); ui.conAsk.hidden = true;
        ui.conBody = el('ol', 'ae-con-body'); ui.conBody.setAttribute('aria-label', 'Actividad reciente'); ui.conBody.setAttribute('tabindex', '0');
        ui.conBody.addEventListener('scroll', () => { if (s.con.unseen && consoleAtEnd()) clearUnseen(); });
        ui.conCaret = el('li', 'ae-con-caret'); ui.conCaret.setAttribute('aria-hidden', 'true'); ui.conCaret.hidden = true;
        ui.conCaret.append(el('span', 'ae-caret'));
        ui.conBody.append(ui.conCaret);
        ui.conNew = el('div', 'ae-con-new'); ui.conNew.hidden = true;
        ui.conNewBtn = button('ae-con-new-btn', '', () => { consoleToEnd(); clearUnseen(); });
        ui.conNew.append(ui.conNewBtn);
        ui.conTree = el('ul', 'ae-con-tree'); ui.conTree.setAttribute('aria-label', 'Subagentes'); ui.conTree.hidden = true;
        ui.conFollow = el('input', 'ae-con-follow'); ui.conFollow.type = 'checkbox'; ui.conFollow.checked = true;
        ui.conFollow.addEventListener('change', () => { s.con.follow = !!ui.conFollow.checked; if (s.con.follow) { consoleToEnd(); clearUnseen(); } });
        const followLabel = el('label', 'ae-con-follow-label'); followLabel.append(ui.conFollow, ' seguir en vivo');
        const conRow = el('div', 'ae-con-row'); conRow.append(followLabel, el('span', 'ae-con-note', 'solo lectura · cerrar no detiene el proceso'));
        const conFoot = el('footer', 'ae-con-foot'); conFoot.append(ui.conTree, conRow);
        ui.console.append(conHead, ui.conAsk, ui.conBody, ui.conNew, conFoot);
        s.con = newConsoleState(); s.scopeSig = '';
        ui.quick = el('div', 'ae-quick'); ui.quick.hidden = true;
        ui.input = el('textarea', 'ae-input'); ui.input.rows = 2; ui.input.autocomplete = 'off';
        ui.input.setAttribute('aria-label', 'Habla con AETHER'); ui.input.placeholder = 'Dime qué necesitas…';
        // While the microphone is on, Enter ends the listening: the words are sent as heard (as voice), never as typed.
        ui.input.addEventListener('keydown', (e) => {
          if (e.key !== 'Enter' || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey || e.isComposing) return;
          e.preventDefault?.();
          if (s.listening) stopListening(); else send();
        });
        ui.mic = button('btn ae-mic', '🎙'); ui.mic.disabled = !voiceOK;
        ui.mic.setAttribute('title', voiceOK ? 'Pulsar para hablar: mantén pulsado, o toca para empezar y toca de nuevo para terminar' : 'Tu ventana no ofrece reconocimiento de voz aquí. Puedes escribir.');
        ui.mic.setAttribute('aria-label', voiceOK ? 'Pulsar para hablar' : 'Voz no disponible');
        ui.mic.addEventListener('pointerdown', () => { if (s.listening) stopListening(); else { s.held = now(); startListening(); } });
        ui.mic.addEventListener('pointerup', () => { if (s.listening && now() - s.held >= 600) stopListening(); });
        ui.mic.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { if (e.preventDefault) e.preventDefault(); if (s.listening) stopListening(); else startListening(); } });
        ui.mute = button('btn ae-mute', 'Silenciar voz'); ui.mute.setAttribute('aria-pressed', 'false'); ui.mute.hidden = !(speech.synth && speech.Utterance);
        ui.mute.addEventListener('click', () => {
          s.muted = !s.muted; ui.mute.setAttribute('aria-pressed', String(s.muted)); ui.mute.textContent = s.muted ? 'Activar voz' : 'Silenciar voz';
          if (s.muted) cancelSpeech();
        });
        ui.gear = button('btn ae-headbtn', 'Ajustes', () => toggleSettings()); ui.gear.setAttribute('aria-expanded', 'false');
        ui.settings = Settings ? Settings.create({
          el, call, getNotes: deps.getNotes,
          onMemoryCleared: () => { s.thread = []; s.openSteps.clear(); renderThread(); },
        }) : null;
        const prompt = el('span', 'ae-prompt', 'aether>'); prompt.setAttribute('aria-hidden', 'true');
        ui.send = button('btn ae-send', '↑', () => send()); ui.send.setAttribute('aria-label', 'Enviar mensaje'); ui.send.setAttribute('title', 'Enviar (Enter)');
        s.chipSig = ''; s.chipFocus = null; // a new row starts empty: the next renderChips must fill it
        ui.chips = el('div', 'ae-chips'); ui.chips.setAttribute('role', 'group'); ui.chips.setAttribute('aria-label', 'Sugerencias para AETHER');
        ui.chips.addEventListener('focusin', (e) => { const k = e && e.target && e.target.dataset && e.target.dataset.chip; s.chipFocus = k || null; });
        ui.chips.addEventListener('focusout', () => { s.chipFocus = null; });
        const bar = el('div', 'ae-bar'); bar.append(prompt, ui.input, ui.mic, ui.mute, ui.send);
        const brand = el('div', 'ae-brand'); brand.append(el('span', 'ae-logo', 'AETHER'), ui.status, ui.engine);
        const head = el('div', 'ae-head'); head.append(brand, ui.usage, ui.summary, ui.gear, ui.stop);
        ui.head = head;
        // a window resize can wrap the usage strip onto a second line: re-measure whenever the header changes size
        if (ui.headObserver) ui.headObserver.disconnect();
        ui.headObserver = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => syncHeadSpace()) : null;
        if (ui.headObserver) ui.headObserver.observe(head);
        const dock = el('div', 'ae-dock');
        ui.scope = el('div', 'ae-scope');
        ui.scope.setAttribute('role', 'status');
        renderScope();
        dock.append(ui.scope, ui.quick, bar, ui.chips); // the composer, under the thread
        ui.chat.append(chatHead, ui.thread, dock);
        ui.root.append(ui.canvas, head, ui.party, ui.console, ui.chat);
        if (ui.settings) ui.root.append(ui.settings.node);
        rootNode.replaceChildren(ui.root);
        s.mounted = true;
        s.partySig = '';
        setBusy(s.busy);
        micState();
        renderThread();
        refreshScene();
        syncScope();
        renderChips(); // the scene is only known now: the chips must match it from the first paint
        loadHistory();
        start();
        if (ui.input.focus) ui.input.focus();
      },
      update() { if (!s.mounted) return; refreshScene(); renderChips(); if (still()) frame(); },
      /** Asks AETHER something on the user's behalf (a clicked alert): it appears in the thread and is sent as typed. */
      ask(text) { if (s.mounted) return send(String(text || '')); },
      /**
       * The user's own words as the answer to an open question, from anywhere in the app (the banner of the other views):
       * sent as typed, never as voice, and shown in the thread like any message. Rust still reads the words, so a dangerous
       * question keeps needing its exact phrase.
       */
      answer(text) { return s.busy ? false : send(String(text || '')); }, // false: not sent (a turn is running), so the question stays open
      /** A root agent ended a task: `{ sessionId }`. A card in the chat and a badge on the radar. */
      taskDone,
      /** A root agent stopped but still waits: `{ sessionId, subagents, processes }`. One quiet status row in the chat. */
      taskPaused,
      /** A note from AETHER about an alert arrived: the drawer shows it, and the thread says so once. */
      refreshNotes() { if (ui.settings) ui.settings.refreshNotes(); },
      tick() { if (!s.mounted || !visible()) return; if (still()) frame(); },
      /** The backend event channel ("aether://event"). */
      onEvent,
      /** For tests and the app shell. */
      state: () => s,
    };
  }

  return { buildScene, layout, drawFrame, effectiveState, create, exchanges, answerBlocks, chipSpecs, unit, STATE_LABEL, LOOK, RING };
});
