// AETHER: the screen of the assistant. A purple entity at the center, the user's agents around it as pixel
// characters, alerts as disturbances, a party roster of the agents, a log of exchanges and a chat bar. The scene is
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
  const preview = (text, n) => { const s = String(text || '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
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
      } else {
        cur.parts.push({ type: 'msg', m });
        cur.reply = m.text;
        cur.status = m.kind === 'confirm-danger' ? '⚠' : m.kind === 'confirm' ? '?' : m.kind === 'tool-bad' ? '✕' : '✓';
      }
    }
    return out;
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
      listening: false, rec: null, voiceTurn: false, muted: false, held: 0, mounted: false, scene: buildScene([], []),
      entity: { state: 'reposo', target: null, boost: 0, since: 0 }, busy: false, thread: [], seq: 0, loop: 0, started: now(), loaded: false, ripples: [],
      outsideReads: new Map(), openTurns: new Map(), openSteps: new Map(), selected: null, partyHidden: false, partySig: '', questionSession: null,
    };
    const sprites = makeSprites(deps.makeCanvas || (typeof document !== 'undefined' ? (w, h) => { const c = document.createElement('canvas'); c.width = w; c.height = h; return c; } : null));
    const ripple = () => { s.ripples.push((now() - s.started) / 1000); while (s.ripples.length > 4) s.ripples.shift(); };
    const button = (cls, text, onClick) => { const b = el('button', cls, text); b.type = 'button'; if (onClick) b.addEventListener('click', onClick); return b; };

    /** opts.reply: a notice that answers the user (an error, a stop) and must not fold away with the steps. */
    function addMessage(role, text, kind, opts) {
      s.thread.push({ id: ++s.seq, role, text, kind: kind || '', reply: !!(opts && opts.reply) });
      while (s.thread.length > 80) s.thread.shift();
      renderThread();
    }

    // ---- the log: one disclosure per exchange, steps folded inside ------------------------------------------------
    function msgNode(m) {
      const row = el('div', `ae-msg ${m.kind ? 'ae-' + m.kind : ''}`.trim(), m.text);
      row.dataset.role = m.role;
      return row;
    }

    function renderThread() {
      if (!ui.thread) return;
      const list = exchanges(s.thread);
      const keys = new Set(list.map(x => x.key));
      for (const key of s.outsideReads.keys()) if (!keys.has(key)) s.outsideReads.delete(key);
      const lastKey = list.length ? list[list.length - 1].key : null;
      const nodes = list.map((x, i) => {
        const latest = x.key === lastKey;
        const d = el('details', 'ae-turn');
        d.dataset.key = String(x.key);
        d.dataset.status = x.status;
        d.open = s.openTurns.has(x.key) ? s.openTurns.get(x.key) : latest;
        d.addEventListener('toggle', () => { s.openTurns.set(x.key, d.open); });
        const sum = el('summary', 'ae-turn-sum');
        const top = el('span', 'ae-turn-top');
        top.append(el('span', 'ae-hash', hash7(`${x.key}:${x.user ? x.user.text : ''}`)), el('span', 'ae-turn-n', `#${i + 1}`),
          el('span', 'ae-turn-q', x.user ? preview(x.user.text, 80) : 'AETHER'));
        const meta = el('span', 'ae-turn-meta');
        meta.append(el('span', 'ae-turn-st', x.status));
        const outside = s.outsideReads.get(x.key) || 0;

        if (x.steps) meta.append(el('span', 'ae-turn-steps', `${plural(x.steps, 'paso', 'pasos')}${x.failed ? ` · ${x.failed} ${x.failed === 1 ? 'falló' : 'fallaron'}` : ''}`));
        top.append(meta);
        sum.append(top);
        if (outside) sum.append(el('span', 'ae-outside-read', `leyó ${plural(outside, 'archivo', 'archivos')} fuera de tus proyectos`));
        if (x.reply) sum.append(el('span', 'ae-turn-a', preview(x.reply, 110)));
        d.append(sum);
        const body = el('div', 'ae-turn-body');
        if (x.user) body.append(msgNode(x.user));
        x.parts.forEach((p, k) => {
          if (p.type === 'msg') { body.append(msgNode(p.m)); return; }
          const key = `${x.key}:${k}`;
          const st = el('details', 'ae-steps');
          st.open = s.openSteps.has(key) ? s.openSteps.get(key) : (latest && s.busy);
          st.addEventListener('toggle', () => { s.openSteps.set(key, st.open); });
          const bad = p.items.filter((m) => m.kind === 'tool-bad').length;
          st.append(el('summary', 'ae-steps-sum', `${plural(p.items.length, 'paso', 'pasos')}${bad ? ` · ${bad} ${bad === 1 ? 'falló' : 'fallaron'}` : ''}`));
          for (const m of p.items) st.append(msgNode(m));
          body.append(st);
        });
        d.append(body);
        return d;
      });
      ui.thread.replaceChildren(...nodes);
      if (ui.logCount) ui.logCount.textContent = list.length ? plural(list.length, 'intercambio', 'intercambios') : 'vacío';
      if (ui.thread.scrollHeight !== undefined) ui.thread.scrollTop = ui.thread.scrollHeight;
    }

    function setAllTurns(open) {
      for (const x of exchanges(s.thread)) s.openTurns.set(x.key, open);
      renderThread();
    }

    function setSub(text) {
      if (ui.sub) ui.sub.textContent = text || '';
      if (ui.subClose) ui.subClose.hidden = !text;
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
      ui.input.placeholder = on ? 'AETHER está en ello…' : 'Dime qué necesitas…';
      if (ui.send) ui.send.disabled = on;
      renderChips();
      if (was && !on) restoreFocus();
    }

    function onEvent(e) {
      if (!e || typeof e !== 'object') return;
      if (e.type === 'state') {
        setEntity(String(e.state || ''));
        if (['pensando', 'investigando', 'actuando', 'parado'].includes(String(e.state))) endConfirm();
      }
      else if (e.type === 'say') {
        const text = String(e.text || '');
        if (!text) return;
        addMessage('aether', text, e.final ? '' : 'note');
        setSub(text);
        if (e.final) speak(text);
      } else if (e.type === 'tool') {
        addMessage('aether', `${e.ok ? '✓' : '✕'} ${String(e.summary || e.tool || '')}`, e.ok ? 'tool' : 'tool-bad');
        s.entity.boost = 0.12;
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
        addMessage('aether', danger ? `⚠ ${e.what}` : `¿${e.what}?`, danger ? 'confirm-danger' : 'confirm');
        if (!danger) renderQuick();
      } else if (e.type === 'engine') {
        onEngine(e);
      } else if (e.type === 'cleared') {
        endConfirm();
        s.thread = []; s.openTurns.clear(); s.openSteps.clear(); renderThread(); setSub('');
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
    function endConfirm() { if (s.confirming) { s.confirming = false; renderChips(); } }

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
      const value = String(text == null ? ui.input.value : text).trim();
      if (!value || s.busy) return;
      s.voiceTurn = !!(opts && opts.voice);
      if (!s.voiceTurn) cancelSpeech();
      ui.input.value = '';
      if (ui.quick) { ui.quick.hidden = true; ui.quick.replaceChildren(); }
      endConfirm();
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
        setSub(msg);
      }
      setBusy(false);
      renderThread(); // the live steps fold once the turn is over
      if (s.entity.state !== 'parado' && s.entity.state !== 'esperando' && s.entity.state !== 'peligro') setEntity('reposo');
    }

    // Only one side panel at a time: the log or the settings.
    function toggleHistory(on) {
      const open = typeof on === 'boolean' ? on : ui.root.dataset.history !== 'open';
      if (open) toggleSettings(false);
      ui.root.dataset.history = open ? 'open' : 'closed';
      ui.history.setAttribute('aria-expanded', String(open));
      ui.log.hidden = !open;
      if (open && ui.thread.scrollHeight !== undefined) ui.thread.scrollTop = ui.thread.scrollHeight;
      if (still()) frame(); // the universe moves out of the panel's way
    }

    function toggleSettings(on) {
      if (!ui.settings) return;
      const open = ui.settings.toggle(typeof on === 'boolean' ? on : undefined);
      ui.gear.setAttribute('aria-expanded', String(open));
      if (open && ui.root.dataset.history === 'open') toggleHistory(false);
    }

    async function stopAll() {
      stopListening(); cancelSpeech();
      try { await call('aether_stop'); } catch (e) { /* the entity still shows stopped */ }
      setBusy(false);
      setEntity('parado');
      addMessage('aether', 'Me detuve y apagué mi autonomía. Actívala de nuevo en Autonomía de AETHER cuando quieras.', 'note', { reply: true });
    }

    // ---- the party: every agent as a member, one opens at a time, in step with the target lock on the canvas ------
    function select(id) {
      s.selected = s.selected === id ? null : id;
      renderParty(true);
      if (still()) frame();
    }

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
        const head = button('ae-member-sum', null, () => select(b.id));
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
      if (!id) { if (s.selected) select(s.selected); return; } // a click on empty space lets go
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
        if (code && code !== 'aborted') { const m = MIC_ERRORS[code] || 'El reconocimiento de voz falló.'; addMessage('aether', m, 'tool-bad', { reply: true }); setSub(m); }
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

    function refreshScene() {
      // an agent that changes state glides to its new ring: the scene remembers where it came from
      s.scene = carryTransitions(s.scene, buildScene(deps.getSessions ? deps.getSessions() : [], deps.getAlerts ? deps.getAlerts() : []), (now() - s.started) / 1000);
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
      renderParty(false);
    }

    /** The width the open side panels leave free, in canvas pixels, so the universe is never under them. */
    function focusOf(rect, w) {
      const box = (n) => { const r = n && !n.hidden && n.getBoundingClientRect ? n.getBoundingClientRect() : null; return r && r.width > 0 && Number.isFinite(r.left) && Number.isFinite(r.right) ? r : null; };
      const left = Number.isFinite(rect.left) ? rect.left : 0;
      const party = !s.partyHidden && box(ui.party);
      const side = box(ui.log) || (ui.settings && box(ui.settings.node));
      const x0 = party ? party.right - left + 8 : 0, x1 = side ? side.left - left - 8 : w;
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
          renderThread();
          const last = [...turns].reverse().find((t) => t.role !== 'user');
          if (last) setSub(String(last.text || ''));
        }
      } catch (e) { /* no history yet */ }
    }

    function renderScope() {
      renderChips();
      if (!ui.scope) return;
      ui.scope.hidden = !s.questionSession;
      ui.scope.replaceChildren();
      if (s.questionSession) ui.scope.append(el('span', '', `Sesión: ${s.questionSession.sessionId}`), button('ae-mini ae-scope-clear', 'Consulta general', () => { s.questionSession = null; renderScope(); }));
    }

    return {
      focusSession(card) {
        s.questionSession = card?.sessionId ? { sessionId: String(card.sessionId) } : null;
        renderScope();
        ui.input?.focus?.();
      },
      mount(rootNode) {
        ui.root = el('div', 'ae-root');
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
        ui.sub = el('div', 'ae-sub'); ui.sub.setAttribute('aria-live', 'polite');
        ui.subClose = button('ae-sub-close', '✕', () => setSub(''));
        ui.subClose.setAttribute('title', 'Cerrar mensaje (Esc)');
        ui.subClose.setAttribute('aria-label', 'Cerrar mensaje');
        ui.subClose.hidden = true;
        const subBox = el('div', 'ae-sub-box');
        subBox.append(ui.sub, ui.subClose);
        // The log: a side panel with one disclosure per exchange.
        ui.thread = el('div', 'ae-thread'); ui.thread.setAttribute('role', 'log'); ui.thread.setAttribute('aria-label', 'Conversación con AETHER');
        ui.log = el('aside', 'ae-log'); ui.log.hidden = true; ui.log.setAttribute('aria-label', 'Historial de AETHER');
        const logHead = el('div', 'ae-log-head');
        ui.logCount = el('span', 'ae-log-count', 'vacío');
        const logTitle = el('h3', 'ae-log-title', 'Conversación');
        logHead.append(logTitle, ui.logCount, button('ae-mini', 'Abrir todo', () => setAllTurns(true)), button('ae-mini', 'Cerrar todo', () => setAllTurns(false)));
        ui.log.append(logHead, ui.thread);
        // The party.
        ui.party = el('aside', 'ae-party'); ui.party.setAttribute('aria-label', 'Tus agentes');
        ui.partyToggle = button('ae-party-toggle', 'Agentes · 0', () => { s.partyHidden = !s.partyHidden; renderParty(true); });
        ui.partyList = el('div', 'ae-party-list');
        ui.party.append(ui.partyToggle, ui.partyList);
        ui.quick = el('div', 'ae-quick'); ui.quick.hidden = true;
        ui.input = el('input', 'ae-input'); ui.input.type = 'text'; ui.input.autocomplete = 'off';
        ui.input.setAttribute('aria-label', 'Habla con AETHER'); ui.input.placeholder = 'Dime qué necesitas…';
        // While the microphone is on, Enter ends the listening: the words are sent as heard (as voice), never as typed.
        ui.input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey) { if (e.preventDefault) e.preventDefault(); if (s.listening) stopListening(); else send(); } });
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
        ui.history = button('btn ae-headbtn', 'Historial', () => toggleHistory()); ui.history.setAttribute('aria-expanded', 'false');
        ui.gear = button('btn ae-headbtn', 'Ajustes', () => toggleSettings()); ui.gear.setAttribute('aria-expanded', 'false');
        ui.settings = Settings ? Settings.create({
          el, call, getNotes: deps.getNotes,
          onMemoryCleared: () => { s.thread = []; s.openTurns.clear(); s.openSteps.clear(); renderThread(); setSub(''); },
        }) : null;
        const prompt = el('span', 'ae-prompt', 'aether>'); prompt.setAttribute('aria-hidden', 'true');
        ui.send = button('btn ae-send', '↑', () => send()); ui.send.setAttribute('aria-label', 'Enviar mensaje'); ui.send.setAttribute('title', 'Enviar (Enter)');
        s.chipSig = ''; s.chipFocus = null; // a new row starts empty: the next renderChips must fill it
        ui.chips = el('div', 'ae-chips'); ui.chips.setAttribute('role', 'group'); ui.chips.setAttribute('aria-label', 'Sugerencias para AETHER');
        ui.chips.addEventListener('focusin', (e) => { const k = e && e.target && e.target.dataset && e.target.dataset.chip; s.chipFocus = k || null; });
        ui.chips.addEventListener('focusout', () => { s.chipFocus = null; });
        const bar = el('div', 'ae-bar'); bar.append(prompt, ui.input, ui.mic, ui.mute, ui.send);
        const brand = el('div', 'ae-brand'); brand.append(el('span', 'ae-logo', 'AETHER'), ui.status, ui.engine);
        const head = el('div', 'ae-head'); head.append(brand, ui.usage, ui.summary, ui.history, ui.gear, ui.stop);
        ui.head = head;
        // a window resize can wrap the usage strip onto a second line: re-measure whenever the header changes size
        if (ui.headObserver) ui.headObserver.disconnect();
        ui.headObserver = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => syncHeadSpace()) : null;
        if (ui.headObserver) ui.headObserver.observe(head);
        const dock = el('div', 'ae-dock');
        ui.scope = el('div', 'ae-scope');
        ui.scope.setAttribute('role', 'status');
        renderScope();
        dock.append(ui.scope, subBox, ui.quick, bar, ui.chips);
        ui.root.append(ui.canvas, head, ui.party, ui.log, dock);
        ui.root.addEventListener('keydown', (e) => { if (e.key === 'Escape' && ui.sub && ui.sub.textContent) setSub(''); });
        if (ui.settings) ui.root.append(ui.settings.node);
        rootNode.replaceChildren(ui.root);
        s.mounted = true;
        s.partySig = '';
        setBusy(s.busy);
        micState();
        renderThread();
        refreshScene();
        renderChips(); // the scene is only known now: the chips must match it from the first paint
        loadHistory();
        start();
        if (ui.input.focus) ui.input.focus();
      },
      update() { if (!s.mounted) return; refreshScene(); renderChips(); if (still()) frame(); },
      /** Asks AETHER something on the user's behalf (a clicked alert): it appears in the thread and is sent as typed. */
      ask(text) { if (s.mounted) return send(String(text || '')); },
      /** A note from AETHER about an alert arrived: the drawer shows it, and the thread says so once. */
      refreshNotes() { if (ui.settings) ui.settings.refreshNotes(); },
      tick() { if (!s.mounted || !visible()) return; if (still()) frame(); },
      /** The backend event channel ("aether://event"). */
      onEvent,
      /** For tests and the app shell. */
      state: () => s,
    };
  }

  return { buildScene, layout, drawFrame, effectiveState, create, exchanges, chipSpecs, unit, STATE_LABEL, LOOK, RING };
});
