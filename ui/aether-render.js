// AETHER's drawing: the scene (pure data) and the picture. Nothing here touches the page: `drawFrame` takes any
// 2D context, so it is tested with a recording context and looks the same in the app. Light is additive
// ("lighter"), glows are cached sprites, and every moving part is a function of the time `t` (seconds).
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.AetherRender = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const TAU = Math.PI * 2;
  const GOLDEN = 2.399963229728653;
  // Distance from the entity (fraction of the universe radius) by what the agent is doing.
  const RING = { active: 0.34, waiting: 0.5, idle: 0.66, finished: 0.82, failed: 0.82 };
  const SPEED = { active: 0.085, waiting: 0.04, idle: 0.022, finished: 0.011, failed: 0.011 };
  const RING_LABEL = [[RING.active, '// trabajando'], [RING.waiting, '// esperando'], [RING.idle, '// en reposo'], [RING.finished, '// terminado']];
  const STATE_LABEL = {
    reposo: 'En calma', escuchando: 'Escuchando', pensando: 'Pensando…', investigando: 'Investigando…', hablando: 'Hablando',
    actuando: 'Actuando…', esperando: 'Esperando tu respuesta', peligro: 'Esperando tu autorización', parado: 'Parada', atento: 'Atenta a una alerta',
  };
  // How each entity state looks. tone = [hue, saturation, lightness]; spin = rotation speed; glow = halo strength;
  // fil = filament length; fx = special effect.
  const LOOK = {
    reposo: { pulse: 0.025, spin: 0.12, glow: 0.7, fil: 0.9, tone: [266, 82, 62] },
    escuchando: { pulse: 0.05, spin: 0.3, glow: 0.9, fil: 1.0, tone: [276, 90, 70], fx: 'listen' },
    pensando: { pulse: 0.04, spin: 1.2, glow: 0.85, fil: 1.1, tone: [248, 88, 66], rings: 4, fx: 'think' },
    investigando: { pulse: 0.04, spin: 0.7, glow: 0.9, fil: 1.2, tone: [208, 92, 62], fx: 'scan' },
    hablando: { pulse: 0.09, spin: 0.4, glow: 1.05, fil: 1.3, tone: [288, 90, 72], fx: 'voice' },
    actuando: { pulse: 0.06, spin: 0.9, glow: 1.05, fil: 1.5, tone: [304, 92, 68], fx: 'bolt' },
    atento: { pulse: 0.07, spin: 0.35, glow: 0.95, fil: 1.1, tone: [290, 92, 68] },
    esperando: { pulse: 0.09, spin: 0.2, glow: 0.95, fil: 1.0, tone: [262, 70, 80] },
    peligro: { pulse: 0.11, spin: 0.5, glow: 1.1, fil: 1.4, tone: [356, 90, 60], fx: 'alarm' },
    parado: { pulse: 0, spin: 0, glow: 0.25, fil: 0.3, tone: [262, 14, 38] },
  };

  /** Stable number in [0, 1) from a string, so a body keeps its place between redraws. */
  function unit(str) {
    let h = 2166136261;
    for (let i = 0; i < str.length; i++) { h ^= str.charCodeAt(i); h = Math.imul(h, 16777619); }
    return ((h >>> 0) % 100000) / 100000;
  }

  /** Smooth pseudo-random value in [-1, 1] for a lane `i` at time `t`. */
  const wave = (i, t) => Math.sin(i * 12.9898 + t * 1.7) * 0.5 + Math.sin(i * 78.233 - t * 2.3) * 0.3 + Math.sin(i * 39.1 + t * 0.9) * 0.2;

  // ---- the scene -------------------------------------------------------------------------------------------------

  /**
   * sessions: [{ id, sessionId, label, agent, hue, source, state, project, parent }] (flat; sub-agents carry `parent`)
   * alerts:   [{ id, kind, sessions: [sessionId...] }]
   * -> { bodies, links, alerts, summary }
   */
  function buildScene(sessions, alerts) {
    const list = Array.isArray(sessions) ? sessions : [];
    const top = list.filter((s) => !s.parent);
    const bodies = top.map((s) => ({
      id: s.id, label: String(s.label || s.agent || '?'), agent: s.agent, hue: s.hue, source: s.source || '', state: s.state || 'idle',
      project: s.project || '', model: s.model || '',
      subs: list.filter((x) => x.parent === s.id).map((x) => ({ id: x.id, state: x.state || 'idle', agent: x.agent, source: x.source || '', role: String(x.role || x.label || 'subagente'), model: x.model || '' })),
      sessionIds: [s.sessionId, ...list.filter((x) => x.parent === s.id).map((x) => x.sessionId)].filter(Boolean),
    }));
    const links = [];
    const byProject = new Map();
    for (const b of bodies) if (b.project) { if (!byProject.has(b.project)) byProject.set(b.project, []); byProject.get(b.project).push(b.id); }
    for (const [project, ids] of byProject) for (let i = 1; i < ids.length; i++) links.push({ project, a: ids[i - 1], b: ids[i] });
    const marks = [];
    for (const a of Array.isArray(alerts) ? alerts : []) {
      if (!a || typeof a.id !== 'string') continue;
      const wanted = new Set(Array.isArray(a.sessions) ? a.sessions : []);
      const hit = bodies.find((b) => b.sessionIds.some((sid) => wanted.has(sid)));
      marks.push({ id: a.id, kind: String(a.kind || ''), bodyId: hit ? hit.id : null });
    }
    const count = (st) => bodies.filter((b) => b.state === st).length;
    return { bodies, links, alerts: marks, summary: { total: bodies.length, active: count('active'), waiting: count('waiting'), failed: count('failed'), alerts: marks.length } };
  }

  /** Where one body is at time `t`. */
  function place(b, index, cx, cy, R, t, still) {
    const ring = RING[b.state] ?? RING.idle;
    const base = index * GOLDEN + unit(b.id) * 0.6;
    const angle = base + (still ? 0 : t * (SPEED[b.state] ?? SPEED.idle) * TAU);
    const wobble = still ? 0 : Math.sin(t * 0.4 + unit(b.id) * TAU) * 0.012;
    const r = (ring + wobble) * R;
    return { x: cx + Math.cos(angle) * r, y: cy + Math.sin(angle) * r * 0.8, size: 8 + Math.min(6, b.subs.length * 2), angle };
  }

  /**
   * Where everything is at time `t` (seconds). With `still`, bodies hold still (reduced motion). `focus`
   * ({ x0, x1 }) is the part of the width left free by open side panels: the universe centres there.
   */
  function layout(scene, w, h, t, still, focus) {
    const x0 = focus ? Math.max(0, focus.x0) : 0, x1 = focus ? Math.min(w, focus.x1) : w;
    const span = x1 - x0 >= 240 ? x1 - x0 : w;
    const cx = span === w ? w / 2 : (x0 + x1) / 2, cy = h * 0.43;
    const R = Math.max(60, Math.min(span * 0.5, h * 0.5) - 30);
    const pos = new Map();
    scene.bodies.forEach((b, i) => pos.set(b.id, place(b, i, cx, cy, R, t, still)));
    return { cx, cy, R, pos, w, h, span };
  }

  /** The body under a point (canvas pixels), or null: the nearest one within reach of its character. */
  function hitTest(scene, w, h, t, still, x, y, focus) {
    const lay = layout(scene, w, h, t, still, focus);
    let best = null, bestD = 26;
    for (const b of scene.bodies) {
      const p = lay.pos.get(b.id);
      const d = Math.hypot(p.x - x, p.y - y);
      if (d < bestD) { best = b.id; bestD = d; }
    }
    return best;
  }

  /** The state the entity shows: an open alert makes a calm entity attentive. */
  function effectiveState(entityState, scene) {
    if ((entityState === 'reposo' || !entityState) && scene.alerts.length) return 'atento';
    return LOOK[entityState] ? entityState : 'reposo';
  }

  // ---- colour helpers ----------------------------------------------------------------------------------------------

  const hsl = (tone, a = 1, dl = 0, dh = 0) => `hsla(${(((Math.round(tone[0] + dh)) % 360) + 360) % 360}, ${Math.round(tone[1])}%, ${Math.round(Math.max(0, Math.min(100, tone[2] + dl)))}%, ${a})`;

  function rgbOf(color) {
    if (typeof color !== 'string') return null;
    const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(color.trim());
    if (hex) {
      const h = hex[1].length === 3 ? hex[1].split('').map((c) => c + c).join('') : hex[1];
      return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
    }
    const rgb = /^rgba?\(\s*(\d+)[ ,]+(\d+)[ ,]+(\d+)/i.exec(color.trim());
    return rgb ? [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])] : null;
  }
  const withAlpha = (color, a) => {
    const c = rgbOf(color);
    if (c) return `rgba(${c[0]}, ${c[1]}, ${c[2]}, ${a})`;
    const h = /^hsla?\(\s*([\d.]+)[ ,]+([\d.]+)%[ ,]+([\d.]+)%/i.exec(String(color).trim());
    return h ? `hsla(${h[1]}, ${h[2]}%, ${h[3]}%, ${a})` : color;
  };
  /** Mixes a colour towards white (k > 0) or black (k < 0). */
  function shade(color, k) {
    const c = rgbOf(color);
    if (!c) return color;
    const to = k >= 0 ? 255 : 0, f = Math.abs(k);
    return `rgb(${c.map((v) => Math.round(v + (to - v) * f)).join(', ')})`;
  }

  // ---- cached glow sprites --------------------------------------------------------------------------------------------

  /** `factory(w, h)` returns an offscreen canvas or null (no DOM): glows then fall back to gradients. */
  function makeSprites(factory) {
    const cache = new Map();
    return {
      glow(color) {
        if (cache.has(color)) return cache.get(color);
        if (cache.size > 160) cache.clear();
        const c = factory ? factory(128, 128) : null;
        const g = c && c.getContext ? c.getContext('2d') : null;
        if (!g) { cache.set(color, null); return null; }
        const grad = g.createRadialGradient(64, 64, 0, 64, 64, 64);
        grad.addColorStop(0, color); grad.addColorStop(0.35, withAlpha(color, 0.45)); grad.addColorStop(1, withAlpha(color, 0));
        g.fillStyle = grad; g.fillRect(0, 0, 128, 128);
        cache.set(color, c);
        return c;
      },
    };
  }

  /** A soft round light. */
  function glow(ctx, sprites, color, x, y, r, a) {
    if (r <= 0 || a <= 0) return;
    const sp = sprites && sprites.glow(color);
    ctx.globalAlpha = Math.min(1, a);
    if (sp) ctx.drawImage(sp, x - r, y - r, r * 2, r * 2);
    else {
      const g = ctx.createRadialGradient(x, y, 0, x, y, r);
      g.addColorStop(0, color); g.addColorStop(1, withAlpha(color, 0));
      ctx.fillStyle = g; ctx.beginPath(); ctx.arc(x, y, r, 0, TAU); ctx.fill();
    }
    ctx.globalAlpha = 1;
  }

  function pill(ctx, x, y, w, h) {
    const r = h / 2;
    ctx.beginPath();
    ctx.moveTo(x + r, y); ctx.lineTo(x + w - r, y); ctx.arc(x + w - r, y + r, r, -Math.PI / 2, Math.PI / 2);
    ctx.lineTo(x + r, y + h); ctx.arc(x + r, y + r, r, Math.PI / 2, Math.PI * 1.5); ctx.closePath();
  }

  /** A rectangle with one-step notched corners: the app's retro frame (no curves). */
  function notch(ctx, x, y, w, h, k) {
    ctx.beginPath();
    ctx.moveTo(x + k, y); ctx.lineTo(x + w - k, y); ctx.lineTo(x + w - k, y + k); ctx.lineTo(x + w, y + k);
    ctx.lineTo(x + w, y + h - k); ctx.lineTo(x + w - k, y + h - k); ctx.lineTo(x + w - k, y + h); ctx.lineTo(x + k, y + h);
    ctx.lineTo(x + k, y + h - k); ctx.lineTo(x, y + h - k); ctx.lineTo(x, y + k); ctx.lineTo(x + k, y + k); ctx.closePath();
  }

  // ---- the characters ------------------------------------------------------------------------------------------------
  // The same 12×8 family as the app's CSS sprites (`.mascot`, ui/style.css): one body, the crest on top tells the
  // agent. '#' body, 'e' eye, 'a' accent, 'm' mouth. Gentle Shell keeps its rose. Decorative: the label says it all.
  const SPRITES = {
    claude: ['............', '..########..', '..#e####e#..', '############', '############', '..########..', '..#.#..#.#..', '..#.#..#.#..'],
    codex: ['....a..a....', '...######...', '.##########.', '.##e####e##.', '.####mm####.', '.##########.', '..########..', '...##..##...'],
    agy: ['.....aa.....', '..########..', '.##########.', '.##e####e##.', '.##########.', '.##########.', '.##########.', '.#.##.##.##.'],
    opencode: ['..########..', '.##########.', '.#ee####ee#.', '.#ee####ee#.', '.##########.', '.##mmmmmm##.', '.##########.', '..##....##..'],
    rose: ['...rrrrrr...', '..rppppppr..', '.rppcccpppr.', '.rpccpccppr.', '..rppcpppr..', '...rrrrrr...', '.gg..ss.gg..', '..gggsggg...'],
  };
  const ROSE = { r: '#c2185b', p: '#ff1f7a', c: '#880e4f', g: '#3f9d5a', s: '#2e7d46' };
  const spriteOf = (agent, source) => source === 'gentle-shell' ? 'rose' : (SPRITES[agent] ? agent : 'claude');

  /**
   * Draws one character centred on (x, y) with pixels of `px`. The pose follows the state through shape, as in
   * the app: idle closes the eyes, failed turns them red, finished adds a sparkle.
   */
  function drawSprite(ctx, kind, x, y, px, color, state) {
    const grid = SPRITES[kind] || SPRITES.claude;
    const left = Math.round(x - 6 * px), top = Math.round(y - 4 * px);
    const eye = state === 'failed' ? '#ff5b5b' : '#14181e';
    const pal = kind === 'rose' ? ROSE : { '#': color, a: shade(color, 0.55), m: shade(color, -0.5), e: eye };
    for (let r = 0; r < 8; r++) {
      const row = grid[r];
      for (let c = 0; c < 12; c++) {
        const ch = row[c];
        if (ch === '.') continue;
        if (ch === 'e' && state === 'idle') { // closed eyes: a thin line
          ctx.fillStyle = pal['#']; ctx.fillRect(left + c * px, top + r * px, px, px);
          ctx.fillStyle = eye; ctx.fillRect(left + c * px, top + r * px + px * 0.6, px, Math.max(1, px * 0.35));
          continue;
        }
        ctx.fillStyle = pal[ch] || pal['#'];
        ctx.fillRect(left + c * px, top + r * px, px + 0.35, px + 0.35);
      }
    }
    if (state === 'finished') {
      ctx.fillStyle = '#fff6c2';
      const sx = left + 12 * px + 1, sy = top - px;
      ctx.fillRect(sx, sy, px, px); ctx.fillRect(sx - px, sy + px, px, px); ctx.fillRect(sx + px, sy + px, px, px); ctx.fillRect(sx, sy + 2 * px, px, px);
    }
    return { left, top, w: 12 * px, h: 8 * px };
  }

  // State as an exit code: glyph + word, always, never colour alone (design/system.md).
  const EXIT = { active: ['…', 'trabajando'], waiting: ['?', 'esperándote'], idle: ['–', 'en reposo'], finished: ['0', 'terminado'], failed: ['1', 'fallido'] };
  /** The line of source the entity wears as a ring, in the words of its state. */
  const codeLine = (state) => `aether.estado = "${(STATE_LABEL[state] || STATE_LABEL.reposo).toLowerCase().replace(/…/g, '')}"; observar(agentes); ` + '{ } ';
  const EXIT_COLOR = { active: '#9be7c0', waiting: '#f0b44c', idle: '#a8a3c7', finished: '#c9c3ff', failed: '#ff8a80' };

  // ---- the picture ---------------------------------------------------------------------------------------------------

  /** The HUD: a dot matrix, a retro floor, target brackets around the universe and its readouts. */
  function drawHud(ctx, w, h, lay, t, still, scene) {
    const { cx, cy, R } = lay;
    // dot matrix
    ctx.fillStyle = 'rgba(196, 181, 253, 0.07)';
    for (let x = 14; x < w; x += 28) for (let y = 14; y < h; y += 28) ctx.fillRect(x, y, 1, 1);
    // a retro floor that runs towards the viewer
    const horizon = Math.min(h - 40, cy + R * 0.86);
    if (horizon < h - 20) {
      ctx.strokeStyle = 'rgba(167, 139, 250, 0.11)'; ctx.lineWidth = 1;
      const run = still ? 0 : (t * 0.35) % 1;
      for (let i = 0; i < 9; i++) {
        const k = (i + run) / 9, y = horizon + (h - horizon) * k * k;
        ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(w, y); ctx.stroke();
      }
      for (let i = -12; i <= 12; i++) {
        ctx.beginPath(); ctx.moveTo(cx + i * 22, horizon); ctx.lineTo(cx + i * w * 0.16, h); ctx.stroke();
      }
    }
    // target brackets around the universe
    // (kept below the header, which covers the top 66px)
    const bw = Math.min(w - 40, R * 2.1);
    const y0 = Math.max(84, cy - R * 0.875), bh = Math.min(h - 40, cy + R * 0.875) - y0;
    const x0 = cx - bw / 2, k = 16;
    ctx.strokeStyle = 'rgba(196, 181, 253, 0.42)'; ctx.lineWidth = 1.5;
    for (const [x, y, dx, dy] of [[x0, y0, 1, 1], [x0 + bw, y0, -1, 1], [x0, y0 + bh, 1, -1], [x0 + bw, y0 + bh, -1, -1]]) {
      ctx.beginPath(); ctx.moveTo(x, y + dy * k); ctx.lineTo(x, y); ctx.lineTo(x + dx * k, y); ctx.stroke();
    }
    ctx.lineWidth = 1;
    // crosshair ticks on the centre
    ctx.fillStyle = 'rgba(196, 181, 253, 0.35)';
    for (const [dx, dy] of [[-1, 0], [1, 0], [0, -1], [0, 1]]) ctx.fillRect(cx + dx * (R * 1.02) - (dy ? 0.5 : 4), cy + dy * (R * 0.84) - (dx ? 0.5 : 4), dy ? 1 : 8, dx ? 1 : 8);
    // readouts, like a debugger overlay
    ctx.font = '10px "Geist Mono", ui-monospace, Consolas, monospace'; ctx.fillStyle = 'rgba(205, 190, 255, 0.5)';
    ctx.textAlign = 'left'; ctx.fillText('sys://aether', x0 + 4, y0 - 6);
    ctx.textAlign = 'right';
    ctx.fillText(`agentes: ${scene.summary.total}`, x0 + bw - 4, y0 - 6);
    ctx.fillText(still ? 't=pausa' : `t=${t.toFixed(1)}s`, x0 + bw - 4, y0 + bh + 14);
    ctx.textAlign = 'left';
    ctx.fillText(`alertas: ${scene.summary.alerts}`, x0 + 4, y0 + bh + 14);
  }

  function drawBackground(ctx, w, h, t, still, sprites) {
    const bg = ctx.createRadialGradient(w / 2, h * 0.43, 0, w / 2, h * 0.43, Math.max(w, h) * 0.8);
    bg.addColorStop(0, '#1d1140'); bg.addColorStop(0.45, '#0e0825'); bg.addColorStop(1, '#04030b');
    ctx.fillStyle = bg; ctx.fillRect(0, 0, w, h);
    ctx.globalCompositeOperation = 'lighter';
    // Nebula: three slow, huge clouds
    const clouds = [['hsl(268, 90%, 55%)', 0.2, 0.3, 0.55, 0.16], ['hsl(215, 90%, 52%)', 0.78, 0.65, 0.5, 0.12], ['hsl(320, 85%, 50%)', 0.62, 0.2, 0.42, 0.09]];
    clouds.forEach(([color, fx, fy, fr, a], i) => {
      const dx = still ? 0 : Math.sin(t * 0.05 + i * 2) * w * 0.03, dy = still ? 0 : Math.cos(t * 0.04 + i) * h * 0.03;
      glow(ctx, sprites, color, w * fx + dx, h * fy + dy, Math.max(w, h) * fr, a);
    });
    // Stars in three depths, each drifting a little differently
    for (let i = 0; i < 150; i++) {
      const depth = 0.3 + unit('sd' + i) * 0.7;
      const drift = still ? 0 : t * (1.5 + depth * 5);
      const sx = (unit('sx' + i) * w + drift) % w, sy = unit('sy' + i) * h;
      const tw = still ? 0.6 : 0.45 + 0.55 * Math.sin(t * (0.5 + unit('tw' + i) * 1.5) + i);
      const tint = unit('st' + i);
      ctx.fillStyle = `rgba(${tint > 0.8 ? '190, 210, 255' : tint < 0.2 ? '255, 215, 190' : '225, 215, 255'}, ${(0.12 + 0.5 * tw * depth).toFixed(3)})`;
      const size = 0.6 + depth * 1.4;
      ctx.fillRect(sx, sy, size, size);
    }
    // A shooting star now and then
    if (!still) {
      const period = 8, k = Math.floor(t / period), age = (t % period) / 1.1;
      if (age >= 0 && age < 1 && unit('ss' + k) > 0.25) {
        const x0 = unit('sx0' + k) * w * 0.7, y0 = unit('sy0' + k) * h * 0.4;
        const x = x0 + age * w * 0.3, y = y0 + age * h * 0.22;
        const tail = ctx.createLinearGradient(x, y, x - w * 0.09, y - h * 0.065);
        tail.addColorStop(0, `rgba(255, 255, 255, ${0.8 * (1 - age)})`); tail.addColorStop(1, 'rgba(255, 255, 255, 0)');
        ctx.strokeStyle = tail; ctx.lineWidth = 1.6; ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x - w * 0.09, y - h * 0.065); ctx.stroke();
      }
    }
    ctx.globalCompositeOperation = 'source-over';
  }

  function drawOrbits(ctx, lay, t, still, look) {
    const { cx, cy, R } = lay;
    ctx.lineWidth = 1;
    RING_LABEL.forEach(([f, label], i) => {
      ctx.setLineDash([3, 9]);
      ctx.strokeStyle = 'rgba(190, 170, 255, 0.28)';
      ctx.beginPath(); ctx.ellipse(cx, cy, f * R, f * R * 0.8, 0, 0, TAU); ctx.stroke();
      ctx.setLineDash([]);
      // a bright arc sweeping along the ring
      const a0 = still ? i : t * (0.25 - i * 0.04) + i * 1.7;
      ctx.strokeStyle = hsl(look.tone, 0.55, 12); ctx.lineWidth = 1.6;
      ctx.beginPath(); ctx.ellipse(cx, cy, f * R, f * R * 0.8, 0, a0, a0 + 0.55); ctx.stroke();
      ctx.lineWidth = 1;
      // twelve ticks
      ctx.fillStyle = 'rgba(210, 195, 255, 0.4)';
      for (let k = 0; k < 12; k++) { const a = k * TAU / 12; ctx.fillRect(cx + Math.cos(a) * f * R - 1, cy + Math.sin(a) * f * R * 0.8 - 1, 2, 2); }
      const la = -0.62;
      ctx.fillStyle = 'rgba(155, 231, 192, 0.5)'; ctx.font = 'italic 10px "Geist Mono", ui-monospace, Consolas, monospace'; ctx.textAlign = 'left';
      ctx.fillText(label, cx + Math.cos(la) * f * R + 8, cy + Math.sin(la) * f * R * 0.8 + 3);
    });
  }

  function drawConstellations(ctx, scene, pos, t, still) {
    ctx.setLineDash([2, 6]);
    for (const l of scene.links) {
      const a = pos.get(l.a), b = pos.get(l.b);
      if (!a || !b) continue;
      ctx.strokeStyle = 'rgba(200, 180, 255, 0.3)'; ctx.lineWidth = 1;
      ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke();
    }
    ctx.setLineDash([]);
    // The project's name where its bodies meet
    const groups = new Map();
    for (const b of scene.bodies) if (b.project) { if (!groups.has(b.project)) groups.set(b.project, []); groups.get(b.project).push(pos.get(b.id)); }
    ctx.font = '9px "Silkscreen", "Segoe UI", sans-serif'; ctx.textAlign = 'center'; ctx.fillStyle = 'rgba(215, 200, 255, 0.45)';
    for (const [name, ps] of groups) {
      if (ps.length < 2) continue;
      ctx.fillText(String(name).slice(0, 16).toUpperCase(), ps.reduce((s, p) => s + p.x, 0) / ps.length, ps.reduce((s, p) => s + p.y, 0) / ps.length - 10);
    }
  }

  function drawLinks(ctx, scene, lay, t, still, look, colors, entityColor) {
    const { cx, cy, pos } = lay;
    ctx.globalCompositeOperation = 'lighter';
    scene.bodies.forEach((b, i) => {
      const p = pos.get(b.id);
      const strength = b.state === 'active' ? 0.55 : b.state === 'waiting' ? 0.4 : b.state === 'failed' ? 0.3 : 0.1;
      const color = colors(b.hue);
      const bend = (unit(b.id) - 0.5) * 120;
      const mx = (cx + p.x) / 2 - (p.y - cy) * 0.18 + bend * 0.2, my = (cy + p.y) / 2 + (p.x - cx) * 0.18;
      const g = ctx.createLinearGradient(cx, cy, p.x, p.y);
      g.addColorStop(0, withAlpha(entityColor, strength)); g.addColorStop(1, withAlpha(color, strength * 0.7));
      ctx.strokeStyle = g; ctx.lineWidth = b.state === 'active' ? 1.6 : 1;
      ctx.beginPath(); ctx.moveTo(cx, cy); ctx.quadraticCurveTo(mx, my, p.x, p.y); ctx.stroke();
      // light travelling along the thread (towards the entity while it works, away while it waits)
      if (!still && strength >= 0.3) {
        for (let k = 0; k < 2; k++) {
          let u = (t * (b.state === 'active' ? 0.42 : 0.2) + unit(b.id) + k * 0.5) % 1;
          if (b.state === 'active') u = 1 - u;
          const x = (1 - u) * (1 - u) * cx + 2 * (1 - u) * u * mx + u * u * p.x, y = (1 - u) * (1 - u) * cy + 2 * (1 - u) * u * my + u * u * p.y;
          ctx.fillStyle = withAlpha(shade(color, 0.5), 0.9); ctx.beginPath(); ctx.arc(x, y, 1.8, 0, TAU); ctx.fill();
        }
      }
    });
    ctx.globalCompositeOperation = 'source-over';
  }

  function drawBodies(ctx, scene, lay, t, still, colors, sprites, selected) {
    const { cx, cy, R, pos } = lay;
    const order = scene.bodies.map((b, i) => [b, i]).sort((x, y) => pos.get(x[0].id).y - pos.get(y[0].id).y);
    for (const [b, i] of order) {
      const p = pos.get(b.id);
      const color = colors(b.hue);
      const alive = b.state === 'active' || b.state === 'waiting';
      const px = 3;
      const kind = spriteOf(b.agent, b.source);
      // the path it just travelled
      if (!still && (alive || b.state === 'idle')) {
        let prev = p;
        ctx.lineWidth = 2;
        for (let k = 1; k <= 14; k++) {
          const q = place(b, i, cx, cy, R, t - k * 0.35, false);
          ctx.strokeStyle = withAlpha(color, (alive ? 0.42 : 0.16) * (1 - k / 15));
          ctx.beginPath(); ctx.moveTo(prev.x, prev.y); ctx.lineTo(q.x, q.y); ctx.stroke();
          prev = q;
        }
        ctx.lineWidth = 1;
      }
      ctx.globalCompositeOperation = 'lighter';
      glow(ctx, sprites, color, p.x, p.y, alive ? 46 : 28, alive ? 0.5 : 0.22);
      ctx.globalCompositeOperation = 'source-over';
      // a spawn pad under the character, its dashes turn while it works
      const padY = p.y + 4 * px + 4;
      ctx.fillStyle = 'rgba(4, 3, 11, 0.55)'; ctx.beginPath(); ctx.ellipse(p.x, padY, 7.5 * px, 2.2 * px, 0, 0, TAU); ctx.fill();
      ctx.strokeStyle = withAlpha(color, alive ? 0.85 : 0.45); ctx.lineWidth = 1.4;
      ctx.setLineDash([4, 3]); ctx.lineDashOffset = still || b.state !== 'active' ? 0 : -t * 14;
      ctx.beginPath(); ctx.ellipse(p.x, padY, 7.5 * px, 2.2 * px, 0, 0, TAU); ctx.stroke();
      ctx.setLineDash([]); ctx.lineDashOffset = 0; ctx.lineWidth = 1;
      // state, as shape as well as colour
      if (b.state === 'active') {
        for (let k = 0; k < 2; k++) {
          const age = still ? 0.4 : ((t * 0.7 + k * 0.5 + unit(b.id)) % 1);
          ctx.strokeStyle = withAlpha(color, 0.5 * (1 - age));
          ctx.beginPath(); ctx.ellipse(p.x, padY, 7.5 * px + age * 16, 2.2 * px + age * 5, 0, 0, TAU); ctx.stroke();
        }
      } else if (b.state === 'waiting') {
        ctx.strokeStyle = '#f0b44c'; ctx.lineWidth = 2; ctx.setLineDash([5, 4]);
        ctx.beginPath(); ctx.arc(p.x, p.y, 8 * px, still ? 0 : t * 1.2, (still ? 0 : t * 1.2) + TAU); ctx.stroke();
        ctx.setLineDash([]); ctx.lineWidth = 1;
      } else if (b.state === 'failed') {
        ctx.strokeStyle = '#ff6b6b'; ctx.lineWidth = 2; ctx.beginPath(); ctx.arc(p.x, p.y, 8 * px, 0, TAU); ctx.stroke(); ctx.lineWidth = 1;
      }
      // the character: it bobs while it works and waves while it waits
      const bob = still ? 0 : b.state === 'active' ? Math.round(Math.sin(t * 7 + unit(b.id) * TAU)) * 1.5 : b.state === 'waiting' ? Math.sin(t * 9) * 1.2 : 0;
      ctx.globalAlpha = b.state === 'finished' ? 0.6 : 1;
      const box = drawSprite(ctx, kind, p.x + (b.state === 'waiting' ? bob : 0), p.y + (b.state === 'active' ? bob : 0), px, color, b.state);
      ctx.globalAlpha = 1;
      // the question it is waiting on, as a speech bubble
      if (b.state === 'waiting' || b.state === 'failed') {
        const gx = box.left + box.w + 4, gy = box.top - 6;
        notch(ctx, gx, gy - 9, 13, 13, 2);
        ctx.fillStyle = b.state === 'waiting' ? '#f0b44c' : '#ff6b6b'; ctx.fill();
        ctx.fillStyle = '#1a0f05'; ctx.font = '700 10px "Geist Mono", ui-monospace, monospace'; ctx.textAlign = 'center';
        ctx.fillText(b.state === 'waiting' ? '?' : '!', gx + 6.5, gy + 1);
      }
      // sub-agents: the same character, small, in the parent's colour, orbiting
      b.subs.forEach((sub, k) => {
        const spd = sub.state === 'active' ? 1.4 : 0.45;
        const a = (still ? 0 : t * spd) + k * (TAU / Math.max(1, b.subs.length)), r = 11 * px;
        const mx = p.x + Math.cos(a) * r, my = p.y - px + Math.sin(a) * r * 0.55;
        ctx.globalCompositeOperation = 'lighter';
        glow(ctx, sprites, color, mx, my, 10, sub.state === 'active' ? 0.65 : 0.2);
        ctx.globalCompositeOperation = 'source-over';
        ctx.globalAlpha = sub.state === 'active' || sub.state === 'waiting' ? 1 : 0.55;
        drawSprite(ctx, spriteOf(sub.agent || b.agent, sub.source || b.source), mx, my, 1.25, color, sub.state);
        ctx.globalAlpha = 1;
      });
      // the target lock of the selected body
      if (selected === b.id) {
        const s = 9 * px + (still ? 0 : Math.sin(t * 4) * 2), k = 7;
        ctx.strokeStyle = '#f3efff'; ctx.lineWidth = 2;
        for (const [dx, dy] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) {
          const x = p.x + dx * s, y = p.y + dy * s;
          ctx.beginPath(); ctx.moveTo(x, y - dy * k); ctx.lineTo(x, y); ctx.lineTo(x - dx * k, y); ctx.stroke();
        }
        ctx.lineWidth = 1;
      }
      // name and exit code on a notched tag
      const text = String(b.label).slice(0, 18);
      const [glyph, word] = EXIT[b.state] || EXIT.idle;
      const code = `${glyph} ${word}`;
      ctx.font = '11px "Silkscreen", "Segoe UI", sans-serif';
      const m1 = ctx.measureText ? ctx.measureText(text) : null;
      ctx.font = '10px "Geist Mono", ui-monospace, Consolas, monospace';
      const m2 = ctx.measureText ? ctx.measureText(code) : null;
      const tw = Math.max((m1 && m1.width) || text.length * 7, (m2 && m2.width) || code.length * 6);
      const ty = padY + 2.2 * px + 8;
      notch(ctx, p.x - tw / 2 - 8, ty, tw + 16, 30, 3);
      ctx.fillStyle = selected === b.id ? 'rgba(40, 22, 84, 0.92)' : 'rgba(10, 6, 26, 0.78)'; ctx.fill();
      ctx.strokeStyle = withAlpha(color, selected === b.id ? 0.95 : 0.55); ctx.stroke();
      ctx.fillStyle = color; ctx.fillRect(p.x - tw / 2 - 8, ty + 3, 2, 24); // the identity edge
      ctx.textAlign = 'center';
      ctx.font = '11px "Silkscreen", "Segoe UI", sans-serif'; ctx.fillStyle = 'rgba(243, 239, 255, 0.96)'; ctx.fillText(text, p.x, ty + 13);
      ctx.font = '10px "Geist Mono", ui-monospace, Consolas, monospace'; ctx.fillStyle = EXIT_COLOR[b.state] || EXIT_COLOR.idle; ctx.fillText(code, p.x, ty + 25);
      if (b.subs.length) {
        ctx.textAlign = 'left'; ctx.fillStyle = 'rgba(201, 166, 255, 0.9)';
        ctx.fillText(`+${b.subs.length}`, p.x + tw / 2 + 12, ty + 13);
      }
    }
  }

  function drawAlerts(ctx, scene, lay, t, still) {
    const { cx, cy, R, pos } = lay;
    scene.alerts.forEach((a, i) => {
      const p = pos.get(a.bodyId) || { x: cx + Math.cos(i * 1.7) * R * 0.18, y: cy + Math.sin(i * 1.7) * R * 0.14, size: 9 };
      const hot = a.kind === 'unattended_block' || a.kind === 'execution_loop';
      const color = hot ? '255, 107, 107' : '255, 184, 77';
      for (let k = 0; k < 2; k++) {
        const age = still ? 0.4 + k * 0.3 : ((t * 0.5 + k * 0.5 + i * 0.2) % 1);
        ctx.strokeStyle = `rgba(${color}, ${0.7 * (1 - age)})`; ctx.lineWidth = 2;
        ctx.beginPath(); ctx.arc(p.x, p.y, p.size + 8 + age * 26, 0, TAU); ctx.stroke();
      }
      ctx.lineWidth = 1;
      // a small warning triangle above
      const ty = p.y - p.size - 20;
      ctx.fillStyle = `rgb(${color})`; ctx.beginPath(); ctx.moveTo(p.x, ty - 8); ctx.lineTo(p.x + 8, ty + 6); ctx.lineTo(p.x - 8, ty + 6); ctx.closePath(); ctx.fill();
      ctx.fillStyle = '#1a0f05'; ctx.font = '700 10px "Segoe UI", sans-serif'; ctx.textAlign = 'center'; ctx.fillText('!', p.x, ty + 4);
    });
  }

  function drawEntity(ctx, lay, t, still, look, tone, entity, scene, pos, sprites) {
    const { cx, cy } = lay;
    const { w, h } = lay;
    const core = Math.min(lay.span, h) * 0.105 * (1 + (still ? 0 : Math.sin(t * 1.5) * look.pulse) + (entity.boost || 0));
    const dir = (i) => (i % 2 ? -1 : 1);
    const light = hsl(tone, 1, 22), mid = hsl(tone, 1, 0), deep = hsl(tone, 1, -26);
    ctx.globalCompositeOperation = 'lighter';
    // aura
    glow(ctx, sprites, hsl(tone, 1, 0), cx, cy, core * 7, 0.28 * look.glow);
    glow(ctx, sprites, hsl(tone, 1, 8, -14), cx, cy, core * 4.2, 0.4 * look.glow);
    glow(ctx, sprites, hsl(tone, 1, 14), cx, cy, core * 2.5, 0.55 * look.glow);
    // radar sweep while investigating
    if (look.fx === 'scan') {
      const a = still ? 0 : t * 2.2;
      const g = ctx.createRadialGradient(cx, cy, core, cx, cy, lay.R * 0.9);
      g.addColorStop(0, hsl(tone, 0.32, 10)); g.addColorStop(1, hsl(tone, 0, 10));
      ctx.fillStyle = g; ctx.beginPath(); ctx.moveTo(cx, cy); ctx.arc(cx, cy, lay.R * 0.9, a, a + 0.7); ctx.closePath(); ctx.fill();
    }
    // filaments: thin curved tendrils of light
    ctx.lineWidth = 1.2;
    for (let i = 0; i < 14; i++) {
      const a = i * TAU / 14 + (still ? 0 : t * 0.16 * dir(i)) + unit('fa' + i) * 0.5;
      const len = core * (1.2 + unit('fl' + i) * 0.9) * look.fil * (still ? 1 : 0.85 + 0.15 * Math.sin(t * 0.9 + i));
      const r0 = core * 0.95, r1 = core + len, sw = (still ? 0.4 : Math.sin(t * 0.7 + i * 1.9)) * 0.55;
      ctx.strokeStyle = hsl(tone, 0.2 + 0.18 * unit('fb' + i), 14);
      ctx.beginPath();
      ctx.moveTo(cx + Math.cos(a) * r0, cy + Math.sin(a) * r0);
      ctx.bezierCurveTo(cx + Math.cos(a + sw * 0.5) * (r0 + len * 0.4), cy + Math.sin(a + sw * 0.5) * (r0 + len * 0.4),
        cx + Math.cos(a + sw) * (r0 + len * 0.75), cy + Math.sin(a + sw) * (r0 + len * 0.75), cx + Math.cos(a + sw * 1.2) * r1, cy + Math.sin(a + sw * 1.2) * r1);
      ctx.stroke();
      ctx.fillStyle = hsl(tone, 0.8, 24); ctx.beginPath(); ctx.arc(cx + Math.cos(a + sw * 1.2) * r1, cy + Math.sin(a + sw * 1.2) * r1, 1.5, 0, TAU); ctx.fill();
    }
    ctx.lineWidth = 1;
    // tilted orbit rings with bright beads
    const rings = look.rings || 3;
    for (let i = 0; i < rings; i++) {
      const rx = core * (1.65 + i * 0.5), tilt = -0.5 + i * 0.55, spin = (still ? 0 : t * look.spin * 0.5 * dir(i));
      ctx.strokeStyle = hsl(tone, 0.22 + 0.06 * i, 18);
      ctx.beginPath(); ctx.ellipse(cx, cy, rx, rx * 0.3, tilt, 0, TAU); ctx.stroke();
      for (let k = 0; k < 2; k++) {
        const u = (still ? i * 1.1 + k * 3 : t * (0.5 + look.spin * 0.9 + i * 0.12) * dir(i) + k * Math.PI + i);
        const ex = Math.cos(u) * rx, ey = Math.sin(u) * rx * 0.3;
        const x = cx + ex * Math.cos(tilt) - ey * Math.sin(tilt), y = cy + ex * Math.sin(tilt) + ey * Math.cos(tilt);
        glow(ctx, sprites, hsl(tone, 1, 24), x, y, core * 0.2, 0.9);
        ctx.fillStyle = '#fff'; ctx.beginPath(); ctx.arc(x, y, 1.8, 0, TAU); ctx.fill();
      }
      void spin;
    }
    // drifting particles
    for (let i = 0; i < 70; i++) {
      const sp = (0.05 + unit('ps' + i) * 0.13) * (look.spin * 0.7 + 0.35) * (unit('pd' + i) > 0.5 ? 1 : -1);
      const a = unit('pa' + i) * TAU + (still ? 0 : t * sp * TAU);
      let r = core * (1.3 + unit('pr' + i) * 1.9);
      if (look.fx === 'voice' && !still) r *= 1 + 0.1 * Math.sin(t * 7 + i);
      if (look.fx === 'think' && !still) r *= 0.8 + 0.2 * Math.sin(t * 1.4 + i);
      const tw = still ? 0.7 : 0.4 + 0.6 * Math.abs(Math.sin(t * (0.8 + unit('pt' + i)) + i));
      ctx.fillStyle = hsl(tone, 0.25 + 0.6 * tw, 26, unit('ph' + i) * 40 - 20);
      const s = 0.8 + unit('pz' + i) * 1.6;
      ctx.beginPath(); ctx.arc(cx + Math.cos(a) * r, cy + Math.sin(a) * r * 0.82, s, 0, TAU); ctx.fill();
    }
    ctx.globalCompositeOperation = 'source-over';
    // the plasma body
    ctx.save();
    ctx.beginPath(); ctx.arc(cx, cy, core, 0, TAU); ctx.clip();
    const body = ctx.createRadialGradient(cx - core * 0.25, cy - core * 0.3, core * 0.05, cx, cy, core);
    body.addColorStop(0, light); body.addColorStop(0.5, mid); body.addColorStop(1, deep);
    ctx.fillStyle = body; ctx.fillRect(cx - core, cy - core, core * 2, core * 2);
    ctx.globalCompositeOperation = 'lighter';
    for (let k = 0; k < 6; k++) {
      const a = (still ? k * 1.1 : t * (0.3 + 0.11 * k + look.spin * 0.25) * dir(k)) + k * 1.3;
      const rr = core * (0.3 + 0.22 * (still ? 0.5 : 0.5 + 0.5 * Math.sin(t * 0.6 + k)));
      glow(ctx, sprites, hsl(tone, 1, 6 + k * 3, (k - 2.5) * 16), cx + Math.cos(a) * rr, cy + Math.sin(a) * rr * 0.9, core * (0.8 + 0.15 * Math.sin(k + (still ? 0 : t))), 0.42);
    }
    // a bright, moving heart
    glow(ctx, sprites, '#ffffff', cx + (still ? 0 : Math.sin(t * 0.9) * core * 0.08), cy + (still ? 0 : Math.cos(t * 0.7) * core * 0.08), core * 0.55, 0.55);
    ctx.restore();
    ctx.globalCompositeOperation = 'source-over';
    // rim and highlight
    ctx.strokeStyle = hsl(tone, 0.85, 26); ctx.lineWidth = 2; ctx.beginPath(); ctx.arc(cx, cy, core, 0, TAU); ctx.stroke(); ctx.lineWidth = 1;
    ctx.fillStyle = 'rgba(255, 255, 255, 0.32)'; ctx.beginPath(); ctx.ellipse(cx - core * 0.32, cy - core * 0.4, core * 0.26, core * 0.13, -0.6, 0, TAU); ctx.fill();
    ctx.globalCompositeOperation = 'lighter';
    // the ring of ticks that becomes a voice
    const voiceAmp = look.fx === 'voice' ? 1 : look.fx === 'listen' ? 0.45 : look.fx === 'think' ? 0.2 : 0.07;
    ctx.lineCap = 'round'; ctx.lineWidth = 2.2;
    const N = 72;
    for (let i = 0; i < N; i++) {
      const a = i * TAU / N + (still ? 0 : t * 0.1);
      const lvl = still ? 0.5 : Math.abs(wave(i * 0.31, t * (look.fx === 'voice' ? 3.3 : 1.6)));
      const len = core * (0.06 + 0.5 * voiceAmp * lvl);
      const r0 = core * 1.16;
      ctx.strokeStyle = hsl(tone, 0.25 + 0.55 * voiceAmp * (0.3 + lvl), 24);
      ctx.beginPath(); ctx.moveTo(cx + Math.cos(a) * r0, cy + Math.sin(a) * r0); ctx.lineTo(cx + Math.cos(a) * (r0 + len), cy + Math.sin(a) * (r0 + len)); ctx.stroke();
    }
    ctx.lineCap = 'butt'; ctx.lineWidth = 1;
    // a ring of code: AETHER's own state, written as a line of source that turns around her
    ctx.globalCompositeOperation = 'source-over';
    const src = codeLine(entity.state);
    const gr = core * 2.45, n = Math.max(24, Math.floor(TAU * gr / 8.5));
    const turn = still ? 0 : -t * 0.06 * (look.spin + 0.4);
    const cursor = still ? 0 : (t * 0.35) % 1;
    ctx.font = '10px "Geist Mono", ui-monospace, Consolas, monospace'; ctx.textAlign = 'center';
    for (let i = 0; i < n; i++) {
      const ch = src[i % src.length];
      if (ch === ' ') continue;
      const a = turn + i * TAU / n;
      const near = Math.abs(((i / n - cursor + 1.5) % 1) - 0.5);
      const lit = Math.max(0, 1 - near * 9);
      ctx.fillStyle = hsl(tone, 0.22 + 0.7 * lit, 24 + lit * 10);
      ctx.fillText(ch, cx + Math.cos(a) * gr, cy + Math.sin(a) * gr * 0.82 + 3);
    }
    ctx.globalCompositeOperation = 'lighter';
    // an action: a bolt of light to the body concerned
    if (look.fx === 'bolt' && scene.bodies.length) {
      const target = pos.get(entity.target) || pos.get(scene.bodies[0].id);
      const dx = target.x - cx, dy = target.y - cy, len = Math.hypot(dx, dy) || 1, nx = -dy / len, ny = dx / len;
      for (const [width, alpha] of [[5, 0.18], [1.8, 0.9]]) {
        ctx.strokeStyle = hsl(tone, alpha, 26); ctx.lineWidth = width;
        ctx.beginPath(); ctx.moveTo(cx, cy);
        const steps = 14;
        for (let i = 1; i < steps; i++) {
          const u = i / steps, jig = (still ? 0 : wave(i, t * 12)) * 16 * Math.sin(u * Math.PI);
          ctx.lineTo(cx + dx * u + nx * jig, cy + dy * u + ny * jig);
        }
        ctx.lineTo(target.x, target.y); ctx.stroke();
      }
      ctx.lineWidth = 1;
      glow(ctx, sprites, hsl(tone, 1, 30), target.x, target.y, 26, 0.8);
    }
    // ripples that leave the entity when something happens
    for (const t0 of entity.ripples || []) {
      const age = t - t0;
      if (age < 0 || age > 2.4) continue;
      const k = age / 2.4;
      ctx.strokeStyle = hsl(tone, 0.6 * (1 - k), 26); ctx.lineWidth = 3 * (1 - k) + 0.6;
      ctx.beginPath(); ctx.arc(cx, cy, core * (1.15 + k * 3.4), 0, TAU); ctx.stroke();
    }
    ctx.lineWidth = 1;
    // a soft anamorphic streak across the heart
    const streak = ctx.createLinearGradient(cx - core * 4.2, cy, cx + core * 4.2, cy);
    streak.addColorStop(0, hsl(tone, 0, 30)); streak.addColorStop(0.5, hsl(tone, 0.5 * look.glow, 34)); streak.addColorStop(1, hsl(tone, 0, 30));
    ctx.fillStyle = streak; ctx.fillRect(cx - core * 4.2, cy - 1, core * 8.4, 2);
    if (look.fx === 'alarm') {
      ctx.fillStyle = `rgba(255, 60, 60, ${still ? 0.08 : 0.06 + 0.06 * Math.abs(Math.sin(t * 6))})`; ctx.fillRect(0, 0, w, h);
    }
    ctx.globalCompositeOperation = 'source-over';
    return core;
  }

  /**
   * Draws one frame.
   *   entity: { state, target, boost, ripples: [t0...], tone?: [h, s, l], selected?: bodyId }
   *   opts:   { still, colors(hue) -> css colour, sprites, focus?: { x0, x1 } }
   */
  function drawFrame(ctx, w, h, t, scene, entity, opts = {}) {
    const still = !!opts.still;
    const colors = opts.colors || ((hue) => hue || '#999999');
    const sprites = opts.sprites || null;
    const look = LOOK[entity.state] || LOOK.reposo;
    const tone = entity.tone || look.tone;
    const lay = layout(scene, w, h, t, still, opts.focus || null);
    drawBackground(ctx, w, h, t, still, sprites);
    drawHud(ctx, w, h, lay, t, still, scene);
    drawOrbits(ctx, lay, t, still, look);
    drawConstellations(ctx, scene, lay.pos, t, still);
    drawLinks(ctx, scene, lay, t, still, look, colors, hsl(tone, 1, 10));
    drawBodies(ctx, scene, lay, t, still, colors, sprites, entity.selected || null);
    drawAlerts(ctx, scene, lay, t, still);
    drawEntity(ctx, lay, t, still, look, tone, entity, scene, lay.pos, sprites);
    // darker edges keep the eye in the middle
    const vg = ctx.createRadialGradient(w / 2, h * 0.45, Math.min(w, h) * 0.35, w / 2, h * 0.45, Math.max(w, h) * 0.78);
    vg.addColorStop(0, 'rgba(0, 0, 0, 0)'); vg.addColorStop(1, 'rgba(2, 1, 8, 0.62)');
    ctx.fillStyle = vg; ctx.fillRect(0, 0, w, h);
    return lay;
  }

  return { buildScene, layout, place, hitTest, drawFrame, drawSprite, spriteOf, effectiveState, makeSprites, unit, hsl, withAlpha, shade, STATE_LABEL, LOOK, RING, EXIT, SPRITES };
});
