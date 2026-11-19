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

  // How long an agent takes to glide from one ring to another when its state changes, and how long the burst lasts.
  const GLIDE = 1.2, BURST = 1.6;
  // A root agent that finished a task: gold (no state uses it), a burst of DONE_BURST s, and the badge for DONE_KEEP s.
  const DONE_COLOR = '#ffd166', DONE_BURST = 2.6, DONE_KEEP = 150;
  const ease = (u) => (u < 0.5 ? 4 * u * u * u : 1 - Math.pow(-2 * u + 2, 3) / 2);

  /**
   * Marks the bodies of `next` whose state differs from the same body in `prev`: `from` (the old state) and
   * `changedAt` (seconds). A change still under way is carried over; new bodies and the first scene never animate.
   */
  function carryTransitions(prev, next, t) {
    const old = new Map((prev && prev.bodies ? prev.bodies : []).map((b) => [b.id, b]));
    for (const b of next.bodies) {
      const was = old.get(b.id);
      if (!was) continue;
      if (was.state !== b.state) { b.from = was.state; b.changedAt = t; } else if (was.from && t - was.changedAt < Math.max(GLIDE, BURST)) { b.from = was.from; b.changedAt = was.changedAt; }
    }
    return next;
  }

  /** Where one body is at time `t`. */
  function place(b, index, cx, cy, R, t, still) {
    const at = (state) => {
      const angle = index * GOLDEN + unit(b.id) * 0.6 + (still ? 0 : t * (SPEED[state] ?? SPEED.idle) * TAU);
      return { ring: RING[state] ?? RING.idle, angle };
    };
    let { ring, angle } = at(b.state);
    // a fresh change: glide from the old ring (and the old place on it) to the new one
    if (!still && b.from && Number.isFinite(b.changedAt) && t - b.changedAt < GLIDE) {
      const was = at(b.from), u = ease(Math.max(0, (t - b.changedAt) / GLIDE));
      const turn = ((angle - was.angle) % TAU + TAU * 1.5) % TAU - Math.PI; // the short way round
      ring = was.ring + (ring - was.ring) * u; angle = was.angle + turn * u;
    }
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
    let best = null, bestD = 38;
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
    const surfs = new Map();
    return {
      /** An offscreen cols×rows surface with its ImageData (one per `name`), or null without a DOM. */
      surface(cols, rows, name = 'main') {
        if (!factory) return null;
        let surf = surfs.get(name);
        if (!surf || surf.canvas.width !== cols || surf.canvas.height !== rows) {
          const c = factory(cols, rows), g = c && c.getContext ? c.getContext('2d') : null;
          surf = g && g.createImageData ? { canvas: c, ctx: g, image: g.createImageData(cols, rows), stamp: '' } : null;
          surfs.set(name, surf);
        }
        return surf;
      },
      /** A small canvas drawn once by `draw(g)` and kept under `key` (null without a DOM). */
      cached(key, w, h, draw) {
        if (!factory) return null;
        const k = 'img:' + key;
        if (cache.has(k)) return cache.get(k);
        if (cache.size > 160) cache.clear();
        const c = factory(w, h), g = c && c.getContext ? c.getContext('2d') : null;
        if (!g) { cache.set(k, null); return null; }
        draw(g);
        cache.set(k, c);
        return c;
      },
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
    deepseek: ['....a.......', '..#######...', '.##e#######.', '.#########a.', '.##########.', '..########..', '...######...', '..##....##..'],
    opencode: ['..########..', '.##########.', '.#ee####ee#.', '.#ee####ee#.', '.##########.', '.##mmmmmm##.', '.##########.', '..##....##..'],
    rose: ['...rrrrrr...', '..rppppppr..', '.rppcccpppr.', '.rpccpccppr.', '..rppcpppr..', '...rrrrrr...', '.gg..ss.gg..', '..gggsggg...'],
  };
  const ROSE = { r: '#c2185b', p: '#ff1f7a', c: '#880e4f', g: '#3f9d5a', s: '#2e7d46' };
  const spriteOf = (agent, source) => source === 'gentle-shell' ? 'rose' : (SPRITES[agent] ? agent : 'claude');

  /**
   * Draws one character centred on (x, y) with pixels of `px`. The pose follows the state through shape, as in
   * the app: idle closes the eyes, failed turns them red, finished adds a sparkle.
   */
  function drawSprite(ctx, kind, x, y, px, color, state, silhouette) {
    const grid = SPRITES[kind] || SPRITES.claude;
    const left = Math.round(x - 6 * px), top = Math.round(y - 4 * px);
    const eye = state === 'failed' ? '#ff5b5b' : '#14181e';
    if (silhouette) {
      for (let r = 0; r < 8; r++) for (let c = 0; c < 12; c++) if (grid[r][c] !== '.') { ctx.fillStyle = color; ctx.fillRect(left + c * px, top + r * px, px + 0.35, px + 0.35); }
      return { left, top, w: 12 * px, h: 8 * px };
    }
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

  // ---- the pixel galaxy ------------------------------------------------------------------------------------------
  // Everything below is drawn on one square lattice (`gridOf`), so the galaxy, the core and the rings share the same
  // pixels. The galaxy is a function of the cell and the time: two spiral arms that turn rigidly (a density wave),
  // dust lanes that go with them, two slow nebulae, and stars that blink. It is ordered-dithered into a fixed palette
  // (no gradients, no alpha), and cached per 0.1 s step, which is also what gives the motion its stepped, pixel feel.

  /** The pixel lattice: `size` is one pixel in CSS px, always a whole number of device pixels. */
  function gridOf(ctx, w, h, style) {
    const tr = ctx.getTransform && ctx.getTransform();
    const dpr = tr && Number.isFinite(tr.a) && tr.a > 0 ? tr.a : 1;
    const m = Math.max(w, h);
    const css = style === 'poster' ? Math.max(3, Math.min(5, Math.round(m / 260))) : style === 'real' ? Math.max(3, Math.min(5, Math.round(m / 260))) : style === 'neon' ? 2 : Math.max(4, Math.min(8, Math.round(m / 180)));
    return { dpr, size: Math.max(1, Math.round(css * dpr)) / dpr };
  }

  function hash2(ix, iy) {
    let k = Math.imul(ix, 374761393) ^ Math.imul(iy, 668265263);
    k = Math.imul(k ^ (k >>> 13), 1274126177);
    return ((k ^ (k >>> 16)) >>> 0) / 4294967296;
  }
  /** Smooth value noise in [0, 1). */
  function vnoise(x, y) {
    const ix = Math.floor(x), iy = Math.floor(y), fx = x - ix, fy = y - iy;
    const u = fx * fx * (3 - 2 * fx), v = fy * fy * (3 - 2 * fy);
    const a = hash2(ix, iy), b = hash2(ix + 1, iy), c = hash2(ix, iy + 1), d = hash2(ix + 1, iy + 1);
    return a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v;
  }

  // [0] space · [1..9] the galaxy, dark to white-hot · [10..12] magenta nebula · [13..15] indigo nebula · [16..18] stars
  const PALETTE = [
    '#07040f',
    '#120a26', '#1b0f3a', '#2a1656', '#3d2178', '#5630a0', '#7a45c8', '#a56ee6', '#d2a9f7', '#f1dcff',
    '#2a0f4d', '#431670', '#661f93',
    '#171049', '#241a72', '#33269a',
    '#8f7fd1', '#d9ccff', '#ffffff',
  ];
  const NEB_A = 10, NEB_B = 13, STAR = 16;
  const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5].map((v) => (v + 0.5) / 16);
  const ARM_PITCH = 4.4, TILT = -0.38, ARM_SPIN = 0.06, NEBULA_SPIN = 0.022;
  const CT = Math.cos(TILT), ST = Math.sin(TILT);

  const BG_STARS = Array.from({ length: 150 }, (_, i) => ({
    x: unit('bs-x' + i), y: unit('bs-y' + i), ph: unit('bs-p' + i) * TAU, sp: 0.6 + unit('bs-v' + i) * 1.4, big: unit('bs-z' + i) > 0.8,
  }));
  // Stars born along the two arms; they turn with them and sway a little along their own orbit.
  const ARM_STARS = Array.from({ length: 420 }, (_, i) => {
    const r = 0.03 + Math.pow(unit('as-r' + i), 1.35) * 0.95;
    const spread = (unit('as-s' + i) + unit('as-t' + i) - 1) * (0.9 - 0.55 * Math.min(1, r));
    return { r, th0: ARM_PITCH / 2 * Math.log(r + 0.07) + (i % 2) * Math.PI + spread, ph: unit('as-p' + i) * TAU, sp: 0.5 + unit('as-v' + i) * 1.6, epi: 0.05 + unit('as-e' + i) * 0.1 };
  });
  /** Blink state at time `t`: -1 off, 0 dim, 1 lit, 2 flash. */
  const blink = (s, t) => { const v = Math.sin(t * s.sp + s.ph); return v > 0.82 ? 2 : v > 0 ? 1 : v > -0.55 ? 0 : -1; };

  /** The whole picture as one palette index per cell, row-major. */
  function paintGalaxy(w, h, t, cx, cy, size) {
    const cols = Math.ceil(w / size), rows = Math.ceil(h / size);
    const idx = new Uint8Array(cols * rows);
    const A = Math.max(w * 0.56, h * 0.95), B = A * 0.52;
    const spin = t * ARM_SPIN, nspin = t * NEBULA_SPIN, cN = Math.cos(nspin), sN = Math.sin(nspin);
    const breathe = 1 + 0.06 * Math.sin(t * 0.6);
    for (let j = 0; j < rows; j++) {
      const dy = (j + 0.5) * size - cy;
      for (let i = 0; i < cols; i++) {
          const dx = (i + 0.5) * size - cx;
          const ex = (dx * CT + dy * ST) / A, ey = (-dx * ST + dy * CT) / B;
          const r = Math.hypot(ex, ey), th = Math.atan2(ey, ex) - spin;
          const bay = BAYER[(j & 3) * 4 + (i & 3)];
          // arms + dust lanes + bulge
          const s = 0.5 + 0.5 * Math.cos(2 * th - ARM_PITCH * Math.log(r + 0.07));
          const disc = Math.exp(-r * 1.15) * (r < 1.05 ? 1 : Math.max(0, 1 - (r - 1.05) * 2.5));
          const nx = r * Math.cos(th), ny = r * Math.sin(th);
          const lane = vnoise(nx * 8 + 11.3, ny * 8 - 4.7) * 0.65 + vnoise(nx * 17 - 2.1, ny * 17 + 8.9) * 0.35;
          const v = (s * s * s * s * 1.5 + 0.07) * breathe * disc * (0.5 + 0.8 * lane) + Math.exp(-r * r * 60) * 0.55;
          const gl = Math.min(9, Math.floor(v * 9 + bay));
          let color = gl;
          if (gl < 2) {
            // two slow nebulae, turning rigidly about the centre
            const ax = ex * cN - ey * sN, ay = ex * sN + ey * cN;
            const n = vnoise(ax * 2.3 + 7.1, ay * 2.3 + 3.3) * 0.6 + vnoise(ax * 5.1 - 4.4, ay * 5.1 + 9.2) * 0.4;
            const nb = Math.max(0, Math.min(1, (n - 0.5) / 0.3)) * 0.8 * (0.35 + 0.65 * Math.exp(-r * 0.8));
            const nl = Math.min(3, Math.floor(nb * 3 + bay));
            if (nl > 0) color = (vnoise(ax * 1.3 - 9, ay * 1.3 + 2) > 0.55 ? NEB_B : NEB_A) + nl - 1;
          }
          idx[j * cols + i] = color;
      }
    }
    // stars on top
    const put = (c, i, j) => { if (j >= 0 && j < rows && i >= 0 && i < cols) idx[j * cols + i] = STAR + c; };
    const star = (x, y, level, big) => {
      if (level < 0) return;
      const i = Math.floor(x / size), j = Math.floor(y / size);
      if (level === 2 && big) { put(2, i, j); put(1, i - 1, j); put(1, i + 1, j); put(1, i, j - 1); put(1, i, j + 1); }
      else put(level, i, j);
    };
    for (const s of BG_STARS) star(s.x * w, s.y * h, blink(s, t), s.big);
    for (const s of ARM_STARS) {
      const ang = s.th0 + spin + s.epi * Math.sin(t * 0.5 + s.ph);
      const X = A * s.r * Math.cos(ang), Y = B * s.r * Math.sin(ang);
      star(cx + X * CT - Y * ST, cy + X * ST + Y * CT, Math.max(0, blink(s, t)), false);
    }
    return { cols, rows, idx };
  }

  /** Runs of equal cells per colour: bucket[c] = [col, row, length, ...] (the path for contexts with no offscreen canvas). */
  function runsOf(g) {
    const buckets = PALETTE.map(() => []);
    for (let j = 0; j < g.rows; j++) {
      let from = 0;
      for (let i = 1; i <= g.cols; i++) {
        const c = g.idx[j * g.cols + from];
        if (i === g.cols || g.idx[j * g.cols + i] !== c) { if (c > 0) buckets[c].push(from, j, i - from); from = i; }
      }
    }
    return buckets;
  }

  const PALETTE_RGB = PALETTE.map((c) => [1, 3, 5].map((k) => parseInt(c.slice(k, k + 2), 16)));
  let galaxyCache = null;
  function drawDither(ctx, w, h, t, still, lay, sprites) {
    const { dpr, size } = gridOf(ctx, w, h, 'dither');
    const surface = sprites && sprites.surface ? sprites.surface(Math.ceil(w / size), Math.ceil(h / size)) : null;
    // With an offscreen canvas the galaxy is recomputed 30 times a second and scaled up with no smoothing (smooth
    // motion, hard pixels); without one it is drawn as rectangles and moves in 0.1 s steps.
    const tq = still ? 0 : Math.floor(t * (surface ? 30 : 10)) / (surface ? 30 : 10);
    const key = [w, h, dpr, size, tq, lay.cx, lay.cy, surface ? 1 : 0].join('|');
    if (!galaxyCache || galaxyCache.key !== key) {
      const g = paintGalaxy(w, h, tq, lay.cx, lay.cy, size);
      galaxyCache = { key, g, runs: surface ? null : runsOf(g), painted: false };
    }
    if (surface) {
      if (!galaxyCache.painted || surface.stamp !== key) {
        const d = surface.image.data, idx = galaxyCache.g.idx;
        for (let k = 0; k < idx.length; k++) { const c = PALETTE_RGB[idx[k]]; d[k * 4] = c[0]; d[k * 4 + 1] = c[1]; d[k * 4 + 2] = c[2]; d[k * 4 + 3] = 255; }
        surface.ctx.putImageData(surface.image, 0, 0);
        surface.stamp = key; galaxyCache.painted = true;
      }
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(surface.canvas, 0, 0, surface.canvas.width * size, surface.canvas.height * size);
      return;
    }
    ctx.fillStyle = PALETTE[0]; ctx.fillRect(0, 0, w, h);
    for (let c = 1; c < PALETTE.length; c++) {
      const b = galaxyCache.runs[c];
      if (!b.length) continue;
      ctx.fillStyle = PALETTE[c];
      for (let k = 0; k < b.length; k += 3) ctx.fillRect(b[k] * size, b[k + 1] * size, b[k + 2] * size, size);
    }
  }

  // ---- galaxy styles -----------------------------------------------------------------------------------------------
  // dither: the palette galaxy above · poster: flat bands like a pixel-art illustration · real: smooth and photographic
  // · neon: glowing lines. `still` freezes all of them; styles other than dither need an offscreen canvas (the app has
  // one) and fall back to dither without it.
  const GALAXY_STYLES = ['dither', 'poster', 'real', 'neon'];
  const GALAXY_LABEL = { dither: 'Pixel (tramado)', poster: 'Ilustración pixel', real: 'Realista', neon: 'Neón' };

  const POSTER_PAL = ['#17112b', '#1c2548', '#243260', '#2c1d4a', '#43296b', '#5e3585', '#7f3f9e', '#a24db3', '#c76ccc', '#ec9be6', '#fbd6f6', '#ffffff',
    '#4d2916', '#7a4120', '#b0692a', '#dc9440', '#ffd98a', '#fff7d6', '#5ee6e0', '#ffd24a', '#ffffff', '#ff6b6b', '#d9ccff', '#2f9aa8',
    '#1b2f55', '#2c4f8c', '#4a7fc6', '#86b9ee', '#d4ebff',
    '#0f3a40', '#16626a', '#2a9a9a', '#6fd6c8', '#c8fff4', // 29 teal planet
    '#3d1424', '#7a2238', '#c23b4e', '#f07a6a', '#ffc2a8', // 34 coral planet
    '#3a2418', '#6e4426', '#a8703a', '#d9a35c', '#f5d8a0', // 39 gas giant
    '#2a2638', '#4a4560', '#7a7494', '#b3aecb', '#e6e2f5', // 44 moon
    '#0b0620', '#f4f2ff', '#c9c4de', '#8a85a3']; // 49 outline, 50..52 flag and pole
  const POSTER_RGB = POSTER_PAL.map((c) => [1, 3, 5].map((k) => parseInt(c.slice(k, k + 2), 16)));
  const SPARK = [18, 19, 20, 22, 20, 22, 21, 20]; // cyan, yellow, white, lilac… by hash
  const clamp01 = (x) => (x < 0 ? 0 : x > 1 ? 1 : x);

  /** Where the big poster galaxy sits: shared by the picture and by the code that flows along its arms. */
  const posterGeom = (w, h) => ({ A: Math.max(w * 0.56, h * 0.98), B: Math.max(w * 0.56, h * 0.98) * 0.52, tl: -0.4 });
  // Barred spiral: arms wind ~1.5 turns (pitch), starting at the ends of the bar.
  const POSTER_PITCH = 6, POSTER_R0 = 0.09;
  const posterArm = (r, arm) => POSTER_PITCH / 2 * Math.log(r + POSTER_R0) + arm * Math.PI; // angle of an arm's ridge
  const BAR_ANGLE = posterArm(0.2, 0);
  const smooth01 = (a, b, x) => { const u = Math.max(0, Math.min(1, (x - a) / (b - a))); return u * u * (3 - 2 * u); };
  const ORANGE = [12, 13, 14, 15, 16, 17], BLUE = [24, 25, 26, 27, 28, 20];

  /** A small spiral galaxy: 0 (empty) or a level 1..6 for the caller's colour ramp. g = { x, y, rad, ratio, tilt, spin, pitch, seed }. */
  function miniGalaxy(px, py, g) {
    const dx = px - g.x, dy = py - g.y;
    if (Math.abs(dx) > g.rad * 1.3 || Math.abs(dy) > g.rad * 1.3) return 0;
    const c = Math.cos(g.tilt), sn = Math.sin(g.tilt);
    const ex = (dx * c + dy * sn) / g.rad, ey = (-dx * sn + dy * c) / (g.rad * g.ratio), r = Math.hypot(ex, ey);
    if (r > 1.2) return 0;
    const th = Math.atan2(ey, ex) - g.spin, nx = r * Math.cos(th) * 4 + g.seed, ny = r * Math.sin(th) * 4 - g.seed;
    const ph = 2 * (th + (vnoise(nx, ny) - 0.5) * 0.5) - g.pitch * Math.log(r + 0.1);
    const a = 0.5 + 0.5 * Math.cos(ph), dust = Math.pow(0.5 + 0.5 * Math.cos(ph - 0.8), 6) * Math.min(1, r * 2.5);
    let d = (0.42 + 0.58 * Math.pow(a, 1.6)) * (1 - Math.pow(Math.min(r, 1), 1.8) * 0.78) - dust * 0.12 + Math.exp(-r * r * 36) * 1.35;
    if (a > 0.7 && r > 0.2 && r < 0.95 && vnoise(nx * 5 + 40, ny * 5 + 7) > 0.8) d += 0.35; // star-forming knots
    if (r > 1) d *= 0.35;
    return d < 0.26 ? 0 : d < 0.4 ? 1 : d < 0.55 ? 2 : d < 0.72 ? 3 : d < 0.95 ? 4 : d < 1.3 ? 5 : 6;
  }

  // ---- props: planets, astronauts and a satellite, painted into the same lattice -----------------------------------
  const TEAL = [29, 30, 31, 32, 33], CORAL = [34, 35, 36, 37, 38], GAS = [39, 40, 41, 42, 43], MOON = [44, 45, 46, 47, 48];
  const OUT = 49;
  /** A lit, textured pixel planet (with an optional ring). put(colorIndex, i, j). */
  function paintPlanet(put, size, p, t) {
    const R = p.r, ext = R * (p.ring ? 2.3 : 1.15);
    const i0 = Math.floor((p.x - ext) / size), i1 = Math.ceil((p.x + ext) / size), j0 = Math.floor((p.y - ext) / size), j1 = Math.ceil((p.y + ext) / size);
    const rc = Math.cos(p.ringTilt || 0), rs = Math.sin(p.ringTilt || 0), edge = 1 + size / R;
    for (let j = j0; j <= j1; j++) for (let i = i0; i <= i1; i++) {
      const dx = ((i + 0.5) * size - p.x) / R, dy = ((j + 0.5) * size - p.y) / R, d2 = dx * dx + dy * dy;
      let ring = 0;
      if (p.ring) {
        const u = dx * rc + dy * rs, v = (-dx * rs + dy * rc) / 0.28, rr = Math.hypot(u, v);
        if (rr > 1.4 && rr < 2.15 && !(rr > 1.7 && rr < 1.78)) ring = v > 0 ? 2 : 1; // 2: in front of the planet
        if (ring) ring = ring * 10 + (rr < 1.55 ? 0 : rr < 1.7 ? 1 : rr < 1.95 ? 2 : 3);
      }
      if (d2 <= 1 && !(ring >= 20)) {
        const nz = Math.sqrt(1 - d2), lam = -0.55 * dx - 0.62 * dy + 0.56 * nz;
        const lon = Math.atan2(dx, nz) + t * p.spin, lat = dy;
        let tex = 0;
        if (p.kind === 'gas') tex = Math.sin(lat * 11 + vnoise(lon * 1.4 + p.seed, lat * 5) * 2.4) * 0.75 + (Math.hypot(lon % TAU - 1.2, (lat - 0.35) * 2.2) < 0.32 ? -0.7 : 0);
        else if (p.kind === 'moon') { const c = vnoise(lon * 4 + p.seed, lat * 4.5); tex = c > 0.7 ? -0.6 : c > 0.64 ? 0.35 : 0; }
        else tex = (vnoise(lon * 2.2 + p.seed, lat * 3.2) - 0.5) * 1.1;
        const lv = Math.max(0, Math.min(4, Math.floor(lam * 2.6 + (p.kind === 'gas' ? 1.3 : 2) + tex + ((i + j) & 1 ? 0.22 : 0))));
        put(p.ramp[lv], i, j);
      } else if (ring) put([22, 8, 22, 9][ring % 10], i, j);
      else if (d2 <= edge * edge) put(OUT, i, j);
    }
  }

  /** Planets and a moon with a flag (the astronauts and the satellite are fine props, drawn later). */
  function paintProps(put, w, h, t, size) {
    const m = Math.min(w, h), bob = (k, a) => Math.sin(t * 0.35 + k) * a;
    paintPlanet(put, size, { x: w * 0.995, y: h * 0.99, r: m * 0.19, ramp: GAS, kind: 'gas', spin: 0.05, seed: 3 }, t);
    paintPlanet(put, size, { x: w * 0.1, y: h * 0.8 + bob(1, 4), r: m * 0.06, ramp: TEAL, kind: 'rock', spin: 0.12, seed: 11, ring: true, ringTilt: -0.35 }, t);
    paintPlanet(put, size, { x: w * 0.55, y: h * 0.1 + bob(2, 3), r: m * 0.026, ramp: CORAL, kind: 'rock', spin: 0.2, seed: 5 }, t);
    paintPlanet(put, size, { x: w * 0.31, y: h * 0.93 + bob(3, 3), r: m * 0.034, ramp: TEAL, kind: 'rock', spin: 0.16, seed: 19 }, t);
    // the moon, with a flag planted on it
    const mo = { x: w * 0.045, y: h * 0.5 + bob(4, 3), r: m * 0.05, ramp: MOON, kind: 'moon', spin: 0.04, seed: 29 };
    paintPlanet(put, size, mo, t);
    const fi = Math.floor((mo.x + mo.r * 0.35) / size), fj = Math.floor((mo.y - mo.r * 0.93) / size);
    for (let k = 1; k <= 6; k++) put(52, fi, fj - k);
    for (let c = 1; c <= 5; c++) {
      const wave = Math.round(Math.sin(t * 4 - c * 0.9) * 0.6);
      for (let r = 0; r < 3; r++) put(c === 3 && r === 1 ? 50 : c % 2 ? 6 : 7, fi + c, fj - 6 + r + wave);
    }
  }

  // ---- fine pixel props (poster style) ------------------------------------------------------------------------------
  // The astronauts, their satellite and the orange galaxy use a finer pixel than the galaxy lattice, so they can carry
  // detail (visor reflections, chest lights, dust lanes) and still stay crisp, device-aligned pixel art.
  const ASTRO = [
    '......oooooo........',
    '....oowwwwwwoo......',
    '...owwwwwwwwggo.....',
    '..owwwwwwwwwwggo....',
    '..owwvvvvvvvvwgo....',
    '.owwvbbbbbbcchvgo...',
    '.owwvbbbbbbbchvgo...',
    'okowvbbbbbbbbcvgo...',
    'oKkwvbbbbbbbbbvgo...',
    'oKkwwvvvvvvvvvwgo...',
    'oKkowwwwwwwwwwggo...',
    'oKkkoaaaaaaaaaao....',
    'oKkowwwwwwwwwggoo...',
    'oKkowwrwGwwwwggowo..',
    'oKkowwwwwwwwwggowwo.',
    'okkowwdddwwwwggoowgo',
    '.oooowwwwwwwggo.oddo',
    '...owwwwwwwwggo..oo.',
    '...oaaawwoaaago.....',
    '...owwwwo.owwwgo....',
    '...owwwgo.owwwgo....',
    '...oddddo.odddddo...',
    '...oooooo.ooooooo...',
  ];
  const SAT = [
    '..........a..........',
    '..........o..........',
    'ooooooo..ooo..ooooooo',
    'opqpqpo.owwwo.opqpqpo',
    'oqpqpqooowggoooqpqpqo',
    'opqpqpo.owggo.opqpqpo',
    'ooooooo..ooo..ooooooo',
    '.........odo.........',
  ];
  const ASTRO_COL = { o: '#0b0620', w: '#f4f2ff', g: '#b9b3d1', d: '#7a7494', v: '#16224f', b: '#2f5fb0', c: '#6fb3f0', h: '#e6f6ff', a: '#ff8a3d', k: '#4b4566', K: '#6b6585', r: '#ff5a6a', G: '#7dffb0', p: '#2c4f8c', q: '#4a7fc6' };
  const ORANGE_RGB = [[77, 41, 22], [122, 65, 32], [176, 105, 42], [220, 148, 64], [255, 217, 138], [255, 247, 214]];

  /** A sprite rotated by `ang` about (x, y): nearest-neighbour onto a `ps` lattice, one fillStyle per colour. */
  function drawPixelSprite(ctx, grid, colors, x, y, ang, ps, flip) {
    const H = grid.length, W = grid[0].length, ext = Math.ceil(Math.hypot(W, H) / 2) + 1;
    const ox = Math.round(x / ps), oy = Math.round(y / ps), c = Math.cos(ang), sn = Math.sin(ang), by = {};
    for (let j = -ext; j <= ext; j++) for (let i = -ext; i <= ext; i++) {
      let sx = c * (i + 0.5) + sn * (j + 0.5) + W / 2;
      const sy = -sn * (i + 0.5) + c * (j + 0.5) + H / 2;
      if (flip) sx = W - sx;
      const row = grid[Math.floor(sy)], ch = row && row[Math.floor(sx)];
      if (ch && ch !== '.') (by[ch] || (by[ch] = [])).push(i, j);
    }
    for (const ch in by) {
      ctx.fillStyle = colors[ch] || '#ff00ff';
      const a = by[ch];
      for (let k = 0; k < a.length; k += 2) ctx.fillRect((ox + a[k]) * ps, (oy + a[k + 1]) * ps, ps, ps);
    }
  }

  /** A face-on orange spiral: flat bands, a dust lane, a hot core, a dithered halo and a few blue-white stars. */
  function paintOrange(img, cols, rows, t) {
    const d = img.data, rad = cols / 2 / 1.15, cT = Math.cos(-0.4), sT = Math.sin(-0.4), spin = t * 0.14;
    for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) {
      const px = i + 0.5 - cols / 2, py = j + 0.5 - rows / 2;
      const u = (px * cT + py * sT) / rad, v = (-px * sT + py * cT) / (rad * 0.86), r = Math.hypot(u, v), o = (j * cols + i) * 4;
      d[o + 3] = 0;
      if (r > 1.12) continue;
      const th = Math.atan2(v, u) - spin, rx = r * Math.cos(th), ry = r * Math.sin(th);
      const wob = vnoise(rx * 3 + 7, ry * 3 - 7);
      const ph = 2 * (th + (wob - 0.5) * 0.35) - 3.4 * Math.log(r + 0.08), a = 0.5 + 0.5 * Math.cos(ph);
      let dens = (0.12 + 0.88 * Math.pow(a, 2.4)) * (1 - Math.pow(Math.min(1, r), 1.6) * 0.85) + Math.exp(-r * r * 40) * 1.5 + Math.exp(-r * r * 8) * 0.25;
      if (r > 0.12 && r < 0.9) dens -= Math.pow(0.5 + 0.5 * Math.cos(ph - 0.75), 8) * 0.35;
      let lv = dens < 0.16 ? -1 : dens < 0.3 ? 0 : dens < 0.46 ? 1 : dens < 0.64 ? 2 : dens < 0.86 ? 3 : dens < 1.15 ? 4 : 5;
      if (lv < 0 && r < 1.05 && dens > 0.07 && ((i + j) & 1)) lv = 0;
      if (lv < 0) continue;
      let c = ORANGE_RGB[lv];
      const hsh = hash2(Math.floor(rx * rad) + 500, Math.floor(ry * rad) + 500);
      if (a > 0.72 && r > 0.25 && r < 0.95 && hsh > 0.972) c = hsh > 0.988 && Math.sin(t * 3 + hsh * 40) > 0 ? [255, 255, 255] : [94, 230, 224];
      d[o] = c[0]; d[o + 1] = c[1]; d[o + 2] = c[2]; d[o + 3] = 255;
    }
  }

  function drawPosterProps(ctx, w, h, t, still, lay, sprites) {
    const { dpr, size } = gridOf(ctx, w, h, 'poster');
    const ps = Math.max(2, Math.round(size * 0.6 * dpr)) / dpr, m = Math.min(w, h), tt = still ? 0 : t;
    const bob = (k, a) => (still ? 0 : Math.sin(t * 0.35 + k) * a);
    // the orange galaxy, top left
    const rad = m * 0.17, cols = Math.ceil(rad * 2.3 / ps), rows = cols;
    const surface = sprites && sprites.surface ? sprites.surface(cols, rows, 'orange') : null;
    if (surface) {
      const key = [cols, still ? 0 : Math.floor(t * 15)].join('|');
      if (surface.stamp !== key) { paintOrange(surface.image, cols, rows, still ? 0 : Math.floor(t * 15) / 15); surface.ctx.putImageData(surface.image, 0, 0); surface.stamp = key; }
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(surface.canvas, Math.round((w * 0.15 - cols * ps / 2) / ps) * ps, Math.round((h * 0.23 - rows * ps / 2) / ps) * ps, cols * ps, rows * ps);
    }
    // a satellite with a blinking beacon, and the astronaut fixing it on a tether
    const sat = { x: w * 0.6, y: h * 0.9 + bob(5, 5) }, as = { x: w * 0.75, y: h * 0.85 + bob(6, 7) };
    const on = still || Math.sin(t * 4) > 0;
    // the tether first, so both ends sit on top of it
    ctx.fillStyle = '#b9b3d1';
    for (let k = 0; k <= 60; k++) {
      const u = k / 60, x = sat.x + 10 * ps + (as.x - 7 * ps - sat.x - 10 * ps) * u;
      const y = sat.y + (as.y + 2 * ps - sat.y) * u + Math.sin(u * Math.PI) * (16 + (still ? 0 : Math.sin(t * 0.8) * 6));
      if (k % 5 !== 4) ctx.fillRect(Math.round(x / ps) * ps, Math.round(y / ps) * ps, ps, ps);
    }
    drawPixelSprite(ctx, SAT, { ...ASTRO_COL, a: on ? '#ff8a3d' : '#5b5575' }, sat.x, sat.y, still ? 0 : Math.sin(t * 0.2) * 0.12, ps, false);
    const chest = { ...ASTRO_COL, r: on ? '#ff5a6a' : '#5b2030', G: on ? '#2b6b4a' : '#7dffb0' };
    drawPixelSprite(ctx, ASTRO, chest, as.x, as.y, still ? 0 : Math.sin(t * 0.3) * 0.3, ps, true);
    // a second astronaut adrift, tumbling slowly, a thruster puffing behind its backpack
    const dx = w * 0.19 + bob(7, 12), dy = h * 0.6 + bob(8, 6), ang = tt * 0.08;
    if (!still) {
      for (let k = 0; k < 6; k++) {
        const age = (t * 1.2 + k / 6) % 1, back = -8.5 - age * 9, side = Math.sin(k * 2.3) * age * 2;
        const x = dx + (Math.cos(ang) * back - Math.sin(ang) * side) * ps, y = dy + (Math.sin(ang) * back + Math.cos(ang) * side) * ps;
        ctx.globalAlpha = 1 - age; ctx.fillStyle = age < 0.3 ? '#ffd9b0' : '#d9ccff';
        ctx.fillRect(Math.round(x / ps) * ps, Math.round(y / ps) * ps, ps, ps);
      }
      ctx.globalAlpha = 1;
    }
    drawPixelSprite(ctx, ASTRO, chest, dx, dy, ang, ps, false);
  }

  // The poster galaxy and its nebulae are textures in their own turning frames, computed once per size: a frame only
  // turns them and looks them up (a few multiplications per pixel instead of several noise samples).
  let galaxyTex = null, nebulaTex = null;
  function posterGalaxy(A, size) {
    const n = Math.min(900, Math.ceil(2.3 * A / size)), half = 1.15, key = n + '|' + A;
    if (galaxyTex && galaxyTex.key === key) return galaxyTex;
    const tex = new Uint8Array(n * n), step = 2 * half / n;
    for (let v = 0; v < n; v++) for (let u = 0; u < n; u++) {
      const nx = -half + (u + 0.5) * step, ny = -half + (v + 0.5) * step, r = Math.hypot(nx, ny), th0 = Math.atan2(ny, nx);
      // ragged edges: a little noise in radius and angle
      const wn = vnoise(nx * 5 + 3.1, ny * 5 - 1.7);
      const rr = r * (1 + (wn - 0.5) * 0.16), thw = th0 + (wn - 0.5) * 0.4;
      const ph = 2 * thw - POSTER_PITCH * Math.log(rr + POSTER_R0);
      const sArm = 0.5 + 0.5 * Math.cos(ph);
      // arms: broad and bright, born at the bar's ends, thinning outwards
      const armProfile = smooth01(0.08, 0.2, rr) * Math.max(0, 1 - Math.pow(rr, 1.5) * 0.9);
      let d = Math.pow(sArm, 1.7) * armProfile * 1.55;
      // the disc between the arms, the bulge and the bar
      d += 0.24 * Math.exp(-rr * 2.6) * (rr < 1 ? 1 : 0);
      d += 1.5 * Math.exp(-(r * r) / 0.011) + 0.5 * Math.exp(-(r * r) / 0.05);
      const bx = nx * Math.cos(BAR_ANGLE) + ny * Math.sin(BAR_ANGLE), by = -nx * Math.sin(BAR_ANGLE) + ny * Math.cos(BAR_ANGLE);
      d += 0.85 * Math.exp(-(bx * bx / 0.032 + by * by / 0.0022));
      let c = 0;
      if (d > 0.1) {
        c = d < 0.2 ? 3 : d < 0.3 ? 4 : d < 0.43 ? 5 : d < 0.56 ? 6 : d < 0.7 ? 7 : d < 0.84 ? 8 : d < 1.0 ? 9 : d < 1.35 ? 10 : 11;
        // a dark dust lane hugging the inner edge of each arm, a bright ridge along its spine
        const lane = Math.pow(0.5 + 0.5 * Math.cos(ph + 1.3), 16);
        if (lane > 0.3 && rr > 0.16 && rr < 0.92 && c < 10) c = Math.max(3, c - 2);
        else if (sArm > 0.9 && rr > 0.2 && rr < 0.9 && c < 10) c += 1;
        // painterly texture inside the arms
        const sc = vnoise(nx * 26 + 9, ny * 26 - 4);
        if (c >= 6 && c <= 9 && sc > 0.78) c -= 1;
        // star-forming knots that ride the arms: pink-white and young blue
        if (sArm > 0.6 && rr > 0.22 && rr < 0.98) {
          const hk = hash2(Math.floor(nx * 90) + 1000, Math.floor(ny * 90) + 1000);
          if (hk > 0.965) c = hk > 0.985 ? 27 : 10;
        }
      } else if (r < 1.08 && r > 0.9 && ((u + v) & 1) && d > 0.05) c = 3; // a dithered rim
      tex[v * n + u] = c;
    }
    galaxyTex = { key, n, half, step, tex };
    return galaxyTex;
  }
  function posterNebula(w, h, A, B, cx, cy, size, cT, sT) {
    let half = 0;
    for (const [x, y] of [[0, 0], [w, 0], [0, h], [w, h]]) {
      const dx = x - cx, dy = y - cy;
      half = Math.max(half, Math.hypot((dx * cT + dy * sT) / A, (-dx * sT + dy * cT) / B));
    }
    half = Math.ceil(half * 10 + 1) / 10;
    const step = 1.6 * size / A, n = Math.min(1400, Math.ceil(2 * half / step)), key = [n, half, A].join('|');
    if (nebulaTex && nebulaTex.key === key) return nebulaTex;
    const tex = new Uint8Array(n * n), st = 2 * half / n;
    for (let v = 0; v < n; v++) for (let u = 0; u < n; u++) {
      const ax = -half + (u + 0.5) * st, ay = -half + (v + 0.5) * st;
      const nz = vnoise(ax * 1.4 + 5, ay * 3.2 + 2) * 0.6 + vnoise(ax * 3 + 1, ay * 6 - 3) * 0.4;
      tex[v * n + u] = nz > 0.64 ? 2 : nz > 0.55 ? 1 : 0;
    }
    nebulaTex = { key, n, half, step: st, tex };
    return nebulaTex;
  }

  /** Flat-banded galaxy in the manner of a pixel-art illustration. -> { cols, rows, idx } of POSTER_PAL indices. */
  function paintPoster(w, h, t, cx, cy, size) {
    const cols = Math.ceil(w / size), rows = Math.ceil(h / size), idx = new Uint8Array(cols * rows);
    const { A, B, tl } = posterGeom(w, h), cT = Math.cos(tl), sT = Math.sin(tl);
    const spin = t * 0.05, nsp = t * 0.02, cN = Math.cos(nsp), sN = Math.sin(nsp);
    const m = Math.min(w, h);
    const blue = { x: w * 0.91, y: h * 0.56, rad: m * 0.09, ratio: 0.42, tilt: 0.35, spin: t * 0.1, pitch: 3.6, seed: 23 };
    const gal = posterGalaxy(A, size), neb = posterNebula(w, h, A, B, cx, cy, size, cT, sT);
    const cS = Math.cos(spin), sS = Math.sin(spin);
    for (let j = 0; j < rows; j++) {
      const py = (j + 0.5) * size, dy = py - cy;
      for (let i = 0; i < cols; i++) {
        const px = (i + 0.5) * size, dx = px - cx;
        const ex = (dx * cT + dy * sT) / A, ey = (-dx * sT + dy * cT) / B;
        // the galaxy turns rigidly: sample its texture in the turning frame
        const gu = Math.floor((ex * cS + ey * sS + gal.half) / gal.step), gv = Math.floor((-ex * sS + ey * cS + gal.half) / gal.step);
        let c = gu >= 0 && gv >= 0 && gu < gal.n && gv < gal.n ? gal.tex[gv * gal.n + gu] : 0;
        if (c === 0) { // dark blue wisps in the empty space, turning more slowly
          const nu = Math.floor((ex * cN - ey * sN + neb.half) / neb.step), nv = Math.floor((ex * sN + ey * cN + neb.half) / neb.step);
          if (nu >= 0 && nv >= 0 && nu < neb.n && nv < neb.n) c = neb.tex[nv * neb.n + nu];
        }
        // a distant spiral galaxy
        const lb = miniGalaxy(px, py, blue);
        if (lb) c = BLUE[lb - 1];
        idx[j * cols + i] = c;
      }
    }
    const put = (c, i, j) => { if (j >= 0 && j < rows && i >= 0 && i < cols) idx[j * cols + i] = c; };
    const plus = (c, i, j, arm) => { put(c, i, j); for (let k = 1; k <= arm; k++) { put(c, i - k, j); put(c, i + k, j); put(c, i, j - k); put(c, i, j + k); } };
    BG_STARS.forEach((s, k) => {
      const lv = blink(s, t), u = unit('bs-c' + k);
      if (lv < 0) return;
      const i = Math.floor(s.x * w / size), j = Math.floor(s.y * h / size);
      const col = u < 0.16 ? 18 : u < 0.3 ? 19 : u < 0.34 ? 21 : lv === 0 ? 22 : 20;
      if (s.big && lv === 2 && k % 5 === 0) plus(col, i, j, 2); else if (s.big && lv >= 1 && k % 2 === 0) plus(col, i, j, 1); else put(col, i, j);
    });
    ARM_STARS.forEach((s, k) => {
      const lv = blink(s, t);
      if (lv < 0) return;
      const spread = s.th0 - (ARM_PITCH / 2 * Math.log(s.r + 0.07) + (k % 2) * Math.PI);
      const ang = posterArm(s.r, k % 2) + spread * 0.6 + t * 0.05 + s.epi * Math.sin(t * 0.5 + s.ph);
      const X = A * s.r * Math.cos(ang), Y = B * s.r * Math.sin(ang);
      const i = Math.floor((cx + X * cT - Y * sT) / size), j = Math.floor((cy + X * sT + Y * cT) / size);
      if (k % 3 === 0 && lv >= 1) plus(22, i, j, 1); else put(lv === 2 ? 20 : 22, i, j);
    });
    // a globular cluster
    for (let k = 0; k < 46; k++) {
      const ang = unit('gc-a' + k) * TAU, rad = Math.pow(unit('gc-r' + k), 1.7) * 30;
      put(unit('gc-c' + k) > 0.8 ? 19 : 22, Math.floor((w * 0.27 + Math.cos(ang) * rad) / size), Math.floor((h * 0.9 + Math.sin(ang) * rad * 0.8) / size));
    }
    paintProps(put, w, h, t, size);
    // a comet now and then
    const ph = (t % 16) / 3.4;
    if (ph < 1) {
      const hi = Math.floor((w * (0.5 + ph * 0.5)) / size), hj = Math.floor((h * (0.68 - ph * 0.05)) / size);
      for (let k = 14; k >= 1; k--) if (k % 2 === 0 || k < 6) put(k < 6 ? 18 : 23, hi - k, hj + Math.floor(k / 5));
      put(20, hi, hj); put(20, hi + 1, hj); put(18, hi - 1, hj);
    }
    return { cols, rows, idx };
  }

  /** Smooth, photographic galaxy written straight into `d` (RGBA, cols×rows). */
  function paintReal(d, w, h, t, cx, cy, size) {
    const cols = Math.ceil(w / size), rows = Math.ceil(h / size);
    const A = Math.max(w * 0.6, h), B = A * 0.5, spin = t * 0.05, nsp = t * 0.018, cN = Math.cos(nsp), sN = Math.sin(nsp);
    for (let j = 0; j < rows; j++) {
      const dy = (j + 0.5) * size - cy;
      for (let i = 0; i < cols; i++) {
        const dx = (i + 0.5) * size - cx;
        const ex = (dx * CT + dy * ST) / A, ey = (-dx * ST + dy * CT) / B;
        const r = Math.hypot(ex, ey), th = Math.atan2(ey, ex) - spin;
        const nx = r * Math.cos(th), ny = r * Math.sin(th);
        const ph = 2 * th - 4.4 * Math.log(r + 0.07);
        const s = 0.5 + 0.5 * Math.cos(ph), arm = s * s * s;
        const dust = Math.pow(0.5 + 0.5 * Math.cos(ph - 0.9), 5);
        const f = vnoise(nx * 9 + 11, ny * 9 - 4) * 0.62 + vnoise(nx * 24 - 2, ny * 24 + 9) * 0.38;
        const disc = Math.exp(-r * 1.25) * (r < 1.05 ? 1 : Math.max(0, 1 - (r - 1.05) * 2.5));
        let dens = (arm * 0.95 + 0.1) * disc * (0.45 + 0.9 * f);
        dens *= 1 - 0.9 * dust * Math.min(1, r * 3) * (0.5 + f * 0.5);
        const bulge = Math.exp(-r * r * 60) * 0.8;
        const knot = s > 0.55 && r > 0.12 && r < 0.95 ? Math.max(0, (vnoise(nx * 38 + 3, ny * 38 - 8) - 0.84) * 6) * disc * 1.2 : 0;
        const tc = Math.min(1, r * 1.5);
        const ax = ex * cN - ey * sN, ay = ex * sN + ey * cN;
        const nb = Math.pow(vnoise(ax * 1.9 + 4, ay * 1.9 - 2) * 0.65 + vnoise(ax * 4.2 - 7, ay * 4.2 + 3) * 0.35, 3);
        const k = 2.6 * dens;
        const R = k * (255 - tc * 150) + bulge * 250 + knot * 255 + nb * 70 + 4;
        const G = k * (180 - tc * 120) + bulge * 200 + knot * 110 + nb * 22 + 2;
        const Bl = k * (140 + tc * 115) + bulge * 170 + knot * 235 + nb * 130 + 10;
        const o = (j * cols + i) * 4;
        d[o] = 255 * (1 - Math.exp(-R / 170)); d[o + 1] = 255 * (1 - Math.exp(-G / 170)); d[o + 2] = 255 * (1 - Math.exp(-Bl / 170)); d[o + 3] = 255;
      }
    }
    const add = (i, j, r, g, b) => {
      if (i < 0 || j < 0 || i >= cols || j >= rows) return;
      const o = (j * cols + i) * 4;
      d[o] = Math.min(255, d[o] + r); d[o + 1] = Math.min(255, d[o + 1] + g); d[o + 2] = Math.min(255, d[o + 2] + b);
    };
    const tint = (u) => (u < 0.2 ? [170, 195, 255] : u > 0.82 ? [255, 205, 160] : u > 0.6 ? [255, 238, 225] : [225, 215, 255]);
    for (let k = 0; k < 520; k++) {
      const u = unit('rs-c' + k), [r, g, b] = tint(u), tw = 0.55 + 0.45 * Math.sin(t * (0.6 + u * 1.8) + k);
      const m = (0.25 + 0.75 * unit('rs-b' + k) ** 2) * tw;
      add(Math.floor(unit('rs-x' + k) * cols), Math.floor(unit('rs-y' + k) * rows), r * m, g * m, b * m);
    }
    for (let k = 0; k < 22; k++) {
      const [r, g, b] = tint(unit('rb-c' + k)), tw = 0.7 + 0.3 * Math.sin(t * (0.5 + unit('rb-s' + k) * 1.2) + k * 3);
      const ci = Math.floor(unit('rb-x' + k) * cols), cj = Math.floor(unit('rb-y' + k) * rows), big = 0.6 + unit('rb-z' + k);
      for (let dj = -6; dj <= 6; dj++) for (let di = -6; di <= 6; di++) {
        const q = Math.exp(-(di * di + dj * dj) / (2.2 * big)) * tw;
        const sp = (Math.abs(di) === 0 || Math.abs(dj) === 0) ? Math.exp(-Math.hypot(di, dj) / (2.6 * big)) * 0.7 * tw : 0;
        const m = q + sp;
        if (m > 0.04) add(ci + di, cj + dj, r * m, g * m, b * m);
      }
    }
  }

  /** Glowing-line galaxy drawn straight on the context. */
  function drawNeon(ctx, w, h, t, still, lay) {
    const { cx, cy } = lay, A = Math.max(w * 0.56, h * 0.95), B = A * 0.52, spin = still ? 0 : t * ARM_SPIN;
    ctx.fillStyle = '#05030f'; ctx.fillRect(0, 0, w, h);
    const g = ctx.createRadialGradient(cx, cy, 0, cx, cy, A * 0.9);
    g.addColorStop(0, 'rgba(120, 60, 220, 0.34)'); g.addColorStop(0.35, 'rgba(70, 30, 150, 0.16)'); g.addColorStop(1, 'rgba(5, 3, 15, 0)');
    ctx.fillStyle = g; ctx.fillRect(0, 0, w, h);
    ctx.globalCompositeOperation = 'lighter';
    for (let k = 0; k < 170; k++) {
      const tw = still ? 0.7 : 0.35 + 0.65 * Math.abs(Math.sin(t * (0.5 + unit('ns-v' + k) * 1.5) + k));
      ctx.fillStyle = `rgba(${unit('ns-c' + k) > 0.8 ? '160, 200, 255' : '215, 195, 255'}, ${(0.15 + 0.6 * tw * unit('ns-b' + k)).toFixed(3)})`;
      const sz = unit('ns-z' + k) > 0.9 ? 2 : 1;
      ctx.fillRect(unit('ns-x' + k) * w, unit('ns-y' + k) * h, sz, sz);
    }
    const point = (r, th) => { const X = A * r * Math.cos(th), Y = B * r * Math.sin(th); return [cx + X * CT - Y * ST, cy + X * ST + Y * CT]; };
    ctx.lineCap = 'round'; ctx.lineJoin = 'round';
    for (let arm = 0; arm < 4; arm++) {
      const gain = arm < 2 ? 1 : 0.5;
      for (const [lw, a, col] of [[26, 0.04, '120, 50, 240'], [11, 0.1, '160, 80, 255'], [4, 0.2, '200, 130, 255'], [1.6, 0.75, '240, 205, 255']]) {
        ctx.strokeStyle = `rgba(${col}, ${a * gain})`; ctx.lineWidth = lw; ctx.beginPath();
        for (let k = 0; k <= 110; k++) {
          const r = 0.04 + k / 110 * 0.96, th = ARM_PITCH / 2 * Math.log(r + 0.07) + arm * Math.PI / (arm < 2 ? 1 : 2) + (arm < 2 ? 0 : Math.PI / 2) + spin;
          const [x, y] = point(r, th);
          if (k) ctx.lineTo(x, y); else ctx.moveTo(x, y);
        }
        ctx.stroke();
      }
    }
    // light beads drifting outwards along the arms
    for (let k = 0; k < 320; k++) {
      const arm = k % 2, u = (unit('nb-u' + k) + (still ? 0 : t * (0.015 + unit('nb-v' + k) * 0.02))) % 1, r = 0.06 + u * 0.92;
      const th = ARM_PITCH / 2 * Math.log(r + 0.07) + arm * Math.PI + spin + (unit('nb-s' + k) - 0.5) * (0.25 + 0.5 * (0.4 + r));
      const [x, y] = point(r, th), fade = Math.sin(u * Math.PI);
      ctx.fillStyle = `rgba(245, 220, 255, ${(0.7 * fade).toFixed(3)})`; ctx.beginPath(); ctx.arc(x, y, 0.8 + unit('nb-z' + k) * 1.2, 0, TAU); ctx.fill();
    }
    ctx.strokeStyle = 'rgba(160, 110, 255, 0.12)'; ctx.lineWidth = 1;
    for (const f of [0.35, 0.65, 0.95]) { ctx.beginPath(); ctx.ellipse(cx, cy, A * f, B * f, TILT, 0, TAU); ctx.stroke(); }
    ctx.globalCompositeOperation = 'source-over';
  }

  /** Draws the chosen galaxy style. */
  function drawBackground(ctx, w, h, t, still, lay, sprites, style) {
    const kind = GALAXY_STYLES.includes(style) ? style : 'dither';
    if (kind === 'neon') return drawNeon(ctx, w, h, t, still, lay);
    const { dpr, size } = gridOf(ctx, w, h, kind);
    const surface = sprites && sprites.surface ? sprites.surface(Math.ceil(w / size), Math.ceil(h / size)) : null;
    if (kind === 'dither' || !surface) return drawDither(ctx, w, h, t, still, lay, sprites);
    const hz = 15, tq = still ? 0 : Math.floor(t * hz) / hz;
    const key = [kind, w, h, dpr, size, tq, lay.cx, lay.cy].join('|');
    if (surface.stamp !== key) {
      const data = surface.image.data;
      if (kind === 'poster') {
        const g = paintPoster(w, h, tq, lay.cx, lay.cy, size);
        for (let k = 0; k < g.idx.length; k++) { const c = POSTER_RGB[g.idx[k]]; data[k * 4] = c[0]; data[k * 4 + 1] = c[1]; data[k * 4 + 2] = c[2]; data[k * 4 + 3] = 255; }
      } else paintReal(data, w, h, tq, lay.cx, lay.cy, size);
      surface.ctx.putImageData(surface.image, 0, 0);
      surface.stamp = key;
    }
    ctx.imageSmoothingEnabled = kind === 'real';
    if (kind === 'real' && 'imageSmoothingQuality' in ctx) ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(surface.canvas, 0, 0, surface.canvas.width * size, surface.canvas.height * size);
  }

  /** Walks a pixel ellipse (arc a0..a1), calling `cb(x, y)` with the top-left of each lattice cell it crosses. */
  function eachRingCell(cx, cy, rx, ry, tilt, size, cb, a0 = 0, a1 = TAU) {
    const steps = Math.max(8, Math.ceil(Math.abs(a1 - a0) * Math.max(rx, ry) / size * 1.4));
    const c = Math.cos(tilt), s = Math.sin(tilt);
    let last = '';
    for (let k = 0; k <= steps; k++) {
      const a = a0 + (a1 - a0) * k / steps;
      const ex = Math.cos(a) * rx, ey = Math.sin(a) * ry;
      const i = Math.floor((cx + ex * c - ey * s) / size), j = Math.floor((cy + ex * s + ey * c) / size);
      const key = i + ',' + j;
      if (key !== last) { last = key; cb(i * size, j * size); }
    }
  }

  const RING_STATE = ['active', 'waiting', 'idle', 'finished'];
  /** The parts of the rings that only move when the layout does: shadow, line and ticks. */
  function drawRingsStatic(g, lay, size) {
    const { cx, cy, R } = lay;
    RING_LABEL.forEach(([f], i) => {
      const rx = f * R, ry = f * R * 0.8, col = EXIT_COLOR[RING_STATE[i]];
      // a solid ring with a drop shadow, so it reads over the bright arms
      g.fillStyle = 'rgba(11, 6, 32, 0.6)';
      eachRingCell(cx, cy + size, rx, ry, 0, size, (x, y) => g.fillRect(x, y, size, size));
      g.fillStyle = withAlpha(col, i === 0 ? 0.62 : 0.45);
      eachRingCell(cx, cy, rx, ry, 0, size, (x, y) => g.fillRect(x, y, size, size));
      g.fillStyle = 'rgba(230, 220, 255, 0.7)';
      for (let k = 0; k < 12; k++) { const an = k * TAU / 12; g.fillRect(Math.floor((cx + Math.cos(an) * rx) / size) * size - size / 2, Math.floor((cy + Math.sin(an) * ry) / size) * size - size / 2, size * 2, size * 2); }
    });
  }

  function drawOrbits(ctx, lay, t, still, look, sprites) {
    const { cx, cy, R, w, h } = lay;
    const { dpr, size } = gridOf(ctx, w, h, lay.style === 'real' ? 'neon' : lay.style);
    // the static rings are drawn once per layout into their own layer, then stamped each frame
    const surf = sprites && sprites.surface ? sprites.surface(Math.ceil(w * dpr), Math.ceil(h * dpr), 'rings') : null;
    if (surf && surf.ctx.setTransform) {
      const key = [w, h, dpr, size, cx, cy, R].join('|');
      if (surf.stamp !== key) {
        surf.ctx.setTransform(1, 0, 0, 1, 0, 0); surf.ctx.clearRect(0, 0, surf.canvas.width, surf.canvas.height);
        surf.ctx.setTransform(dpr, 0, 0, dpr, 0, 0); drawRingsStatic(surf.ctx, lay, size); surf.stamp = key;
      }
      ctx.drawImage(surf.canvas, 0, 0, surf.canvas.width / dpr, surf.canvas.height / dpr);
    } else drawRingsStatic(ctx, lay, size);
    const cell = (x, y) => ctx.fillRect(Math.floor(x / size) * size, Math.floor(y / size) * size, size, size);
    RING_LABEL.forEach(([f], i) => {
      const rx = f * R, ry = f * R * 0.8, st = RING_STATE[i], col = EXIT_COLOR[st];
      // chevrons travelling at the speed of the agents on this ring, pointing the way they turn
      const count = Math.max(6, Math.round(TAU * rx / 110));
      const turn = still ? 0 : t * (SPEED[st] || 0.02) * TAU;
      ctx.fillStyle = withAlpha(col, 0.95);
      for (let k = 0; k < count; k++) {
        const an = k * TAU / count + turn + i * 0.4;
        const px = cx + Math.cos(an) * rx, py = cy + Math.sin(an) * ry;
        let tx = -Math.sin(an) * rx, ty = Math.cos(an) * ry; const tl = Math.hypot(tx, ty) || 1; tx /= tl; ty /= tl;
        const nx = -ty, ny = tx;
        cell(px, py);
        cell(px - tx * size + nx * size, py - ty * size + ny * size); cell(px - tx * size - nx * size, py - ty * size - ny * size);
        cell(px - tx * 2 * size + nx * 2 * size, py - ty * 2 * size + ny * 2 * size); cell(px - tx * 2 * size - nx * 2 * size, py - ty * 2 * size - ny * 2 * size);
      }
      // a bright run of pixels sweeping along the ring, with a fading tail
      const a0 = still ? i : t * (0.25 - i * 0.04) + i * 1.7;
      for (let k = 0; k < 4; k++) {
        ctx.fillStyle = hsl(look.tone, 0.9 - k * 0.2, 18);
        eachRingCell(cx, cy, rx, ry, 0, size, (x, y) => ctx.fillRect(x, y, size, size), a0 - (k + 1) * 0.14, a0 - k * 0.14);
      }
    });
  }

  /**
   * Projects as constellations: the agents of one project are its stars, joined by a dotted line of light in the
   * project's own colour (a closed figure from three agents on), with small twinkling stars along each edge and the
   * project's name where they meet.
   */
  /** The constellation's name, on the middle of its longest edge (clear of the characters at the corners). */
  function drawConstellationName(ctx, name, col, edges) {
    const [p, q] = edges.reduce((best, e) => (Math.hypot(e[1].x - e[0].x, e[1].y - e[0].y) > Math.hypot(best[1].x - best[0].x, best[1].y - best[0].y) ? e : best));
    const mx = (p.x + q.x) / 2, my = (p.y + q.y) / 2;
    const label = String(name).slice(0, 18).toUpperCase();
    ctx.font = '10px "Silkscreen", "Geist Mono", ui-monospace, monospace'; ctx.textAlign = 'center';
    const tw = (ctx.measureText && ctx.measureText(label).width) || label.length * 7;
    const ly = my + 4;
    notch(ctx, mx - tw / 2 - 16, ly - 11, tw + 26, 16, 2); ctx.fillStyle = 'rgba(8, 5, 22, 0.82)'; ctx.fill();
    ctx.strokeStyle = col; ctx.globalAlpha = 0.75; ctx.stroke(); ctx.globalAlpha = 1;
    ctx.fillStyle = col;
    const sx = Math.round((mx - tw / 2 - 8) / 2) * 2, sy = Math.round((ly - 4) / 2) * 2; // a small four-pointed star
    ctx.fillRect(sx, sy - 3, 2, 8); ctx.fillRect(sx - 3, sy, 8, 2);
    ctx.fillText(label, mx + 5, ly + 1);
  }

  function drawConstellations(ctx, scene, lay, t, still, part = 'lines') {
    const { pos, w, h } = lay;
    const { size: lattice } = gridOf(ctx, w, h, lay.style === 'real' ? 'neon' : lay.style);
    const px = Math.max(2, Math.round(lattice * 0.6));
    const groups = new Map();
    for (const b of scene.bodies) if (b.project && pos.get(b.id)) { if (!groups.has(b.project)) groups.set(b.project, []); groups.get(b.project).push(pos.get(b.id)); }
    for (const [name, ps] of groups) {
      if (ps.length < 2) continue;
      const hue = Math.round(unit('project:' + name) * 360), col = `hsl(${hue}, 85%, 78%)`;
      const mx = ps.reduce((a, p) => a + p.x, 0) / ps.length, my = ps.reduce((a, p) => a + p.y, 0) / ps.length;
      const ring = ps.length > 2 ? [...ps].sort((p, q) => Math.atan2(p.y - my, p.x - mx) - Math.atan2(q.y - my, q.x - mx)) : ps;
      const edges = ring.length > 2 ? ring.map((p, k) => [p, ring[(k + 1) % ring.length]]) : [[ring[0], ring[1]]];
      if (part === 'labels') { drawConstellationName(ctx, name, col, edges); continue; }
      edges.forEach(([p, q], e) => {
        const len = Math.hypot(q.x - p.x, q.y - p.y), steps = Math.floor(len / px);
        // the line: dotted pixels with a dark shadow, kept clear of the characters at both ends
        for (let k = 0; k <= steps; k++) {
          const u = k / Math.max(1, steps), x = p.x + (q.x - p.x) * u, y = p.y + (q.y - p.y) * u;
          if (u * len < 34 || (1 - u) * len < 34 || k % 3 === 2) continue;
          const sx = Math.round(x / px) * px, sy = Math.round(y / px) * px;
          ctx.fillStyle = 'rgba(11, 6, 32, 0.6)'; ctx.fillRect(sx + px, sy + px, px, px);
          ctx.globalAlpha = 0.75; ctx.fillStyle = col; ctx.fillRect(sx, sy, px, px); ctx.globalAlpha = 1;
        }
        // twinkling stars along the edge
        for (let k = 1; k <= 2; k++) {
          const u = k / 3 + (unit(name + e + k) - 0.5) * 0.12, x = Math.round((p.x + (q.x - p.x) * u) / px) * px, y = Math.round((p.y + (q.y - p.y) * u) / px) * px;
          const tw = still ? 1 : 0.5 + 0.5 * Math.sin(t * 2.4 + e * 1.7 + k * 2.3);
          ctx.globalAlpha = 0.45 + 0.55 * tw; ctx.fillStyle = '#ffffff'; ctx.fillRect(x, y, px, px);
          ctx.fillStyle = col;
          const arm = tw > 0.7 ? 2 : 1;
          for (let a = 1; a <= arm; a++) { ctx.fillRect(x - a * px, y, px, px); ctx.fillRect(x + a * px, y, px, px); ctx.fillRect(x, y - a * px, px, px); ctx.fillRect(x, y + a * px, px, px); }
          ctx.globalAlpha = 1;
        }
      });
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
      const px = 5;
      const kind = spriteOf(b.agent, b.source);
      // the path it just travelled: a trail of pixels that fades out
      if (!still && (alive || b.state === 'idle')) {
        const { size } = gridOf(ctx, lay.w, lay.h, lay.style === 'real' ? 'neon' : lay.style);
        const seen = new Set();
        for (let k = 22; k >= 1; k--) {
          const q = place(b, i, cx, cy, R, t - k * 0.2, false), key = Math.floor(q.x / size) + ',' + Math.floor(q.y / size);
          if (seen.has(key)) continue;
          seen.add(key);
          ctx.fillStyle = withAlpha(color, (alive ? 0.85 : 0.4) * (1 - k / 23));
          ctx.fillRect(Math.floor(q.x / size) * size, Math.floor(q.y / size) * size, size, size);
        }
      }
      ctx.globalCompositeOperation = 'lighter';
      glow(ctx, sprites, color, p.x, p.y, alive ? 78 : 46, alive ? 0.62 : 0.3);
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
      const sx = p.x + (b.state === 'waiting' ? bob : 0), sy = p.y + (b.state === 'active' ? bob : 0), o = Math.max(1, px * 0.45);
      const outlined = (g, x, y) => { // dark outline so it reads over bright arms, then the character
        for (const [ox, oy] of [[-o, 0], [o, 0], [0, -o], [0, o], [-o, -o], [o, -o], [-o, o], [o, o]]) drawSprite(g, kind, x + ox, y + oy, px, '#0b0620', b.state, true);
        drawSprite(g, kind, x, y, px, color, b.state);
      };
      // drawn once per look into a small canvas, then stamped (the outline alone is eight passes)
      const tr = ctx.getTransform && ctx.getTransform(), dpr = tr && tr.a > 0 ? tr.a : 1;
      const pad = Math.ceil(o) + 2, lw = 15 * px + 2 * pad, lh = 10 * px + 2 * pad;
      const img = sprites && sprites.cached ? sprites.cached(['body', kind, color, b.state, px, dpr].join('|'), Math.ceil(lw * dpr), Math.ceil(lh * dpr), (g) => { g.setTransform(dpr, 0, 0, dpr, 0, 0); outlined(g, pad + 6 * px, pad + 6 * px); }) : null;
      const box = { left: Math.round(sx - 6 * px), top: Math.round(sy - 4 * px), w: 12 * px, h: 8 * px };
      if (img) ctx.drawImage(img, box.left - pad, box.top - pad - 2 * px, lw, lh);
      else outlined(ctx, sx, sy);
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
        const a = (still ? 0 : t * spd) + k * (TAU / Math.max(1, b.subs.length)), r = 9 * px;
        const mx = p.x + Math.cos(a) * r, my = p.y - px + Math.sin(a) * r * 0.55;
        ctx.globalCompositeOperation = 'lighter';
        glow(ctx, sprites, color, mx, my, 10, sub.state === 'active' ? 0.65 : 0.2);
        ctx.globalCompositeOperation = 'source-over';
        ctx.globalAlpha = sub.state === 'active' || sub.state === 'waiting' ? 1 : 0.55;
        drawSprite(ctx, spriteOf(sub.agent || b.agent, sub.source || b.source), mx, my, 2, color, sub.state);
        ctx.globalAlpha = 1;
      });
      // a fresh change of state: a ring of pixels bursting out in the new state's colour, and the new state rising
      const age = b.from && Number.isFinite(b.changedAt) ? t - b.changedAt : -1;
      if (!still && age >= 0 && age < BURST) {
        const k = age / BURST, col = EXIT_COLOR[b.state] || '#ffffff', cs = Math.max(2, Math.round(px * 0.6));
        ctx.fillStyle = col;
        const rr = 14 + ease(Math.min(1, k * 1.6)) * 46, n = 20;
        ctx.globalAlpha = Math.max(0, 1 - k * 1.2);
        for (let q = 0; q < n; q++) {
          if ((q + Math.floor(age * 12)) % 2) continue; // it twinkles as it spreads
          const a = q * TAU / n;
          ctx.fillRect(Math.round((p.x + Math.cos(a) * rr) / cs) * cs, Math.round((p.y + Math.sin(a) * rr * 0.8) / cs) * cs, cs, cs);
        }
        ctx.globalAlpha = Math.max(0, 1 - k);
        const word = '→ ' + (EXIT[b.state] || EXIT.idle)[1];
        const ty = box.top - 16 - ease(Math.min(1, k * 1.4)) * 18;
        ctx.font = '10px "Silkscreen", "Geist Mono", ui-monospace, monospace'; ctx.textAlign = 'center';
        const tw = (ctx.measureText && ctx.measureText(word).width) || word.length * 7;
        notch(ctx, p.x - tw / 2 - 6, ty - 10, tw + 12, 14, 2); ctx.fillStyle = 'rgba(8, 5, 22, 0.85)'; ctx.fill();
        ctx.strokeStyle = col; ctx.stroke();
        ctx.fillStyle = col; ctx.fillText(word, p.x, ty);
        ctx.globalAlpha = 1;
      }
      // a root agent that finished a task: a gold crown ring and a check badge for a while, and a burst when it happens
      const doneAge = Number.isFinite(b.doneAt) ? t - b.doneAt : -1;
      if (doneAge >= 0 && doneAge < DONE_KEEP) {
        const fade = 1 - 0.45 * (doneAge / DONE_KEEP);
        ctx.globalCompositeOperation = 'lighter';
        glow(ctx, sprites, DONE_COLOR, p.x, p.y, 64, 0.28 * fade);
        ctx.globalCompositeOperation = 'source-over';
        ctx.strokeStyle = withAlpha(DONE_COLOR, 0.9 * fade); ctx.lineWidth = 2;
        ctx.beginPath(); ctx.arc(p.x, p.y, 10 * px, 0, TAU); ctx.stroke(); ctx.lineWidth = 1;
        const bx = box.left - 5, by = box.top - 9;
        notch(ctx, bx, by, 14, 14, 2); ctx.fillStyle = DONE_COLOR; ctx.fill();
        ctx.fillStyle = '#2a1c00'; ctx.font = '700 10px "Geist Mono", ui-monospace, monospace'; ctx.textAlign = 'center';
        ctx.fillText('✓', bx + 7, by + 11);
        if (!still && doneAge < DONE_BURST) {
          const k = doneAge / DONE_BURST;
          ctx.strokeStyle = withAlpha(DONE_COLOR, Math.max(0, 0.9 - k)); ctx.lineWidth = 3;
          ctx.beginPath(); ctx.arc(p.x, p.y, 12 * px + ease(Math.min(1, k * 1.4)) * 34, 0, TAU); ctx.stroke(); ctx.lineWidth = 1;
          ctx.globalAlpha = Math.max(0, 1 - k * k);
          const word = '✓ tarea terminada';
          const ty = box.top - 22 - ease(Math.min(1, k * 1.4)) * 16;
          ctx.font = '10px "Silkscreen", "Geist Mono", ui-monospace, monospace'; ctx.textAlign = 'center';
          const tw = (ctx.measureText && ctx.measureText(word).width) || word.length * 7;
          notch(ctx, p.x - tw / 2 - 6, ty - 10, tw + 12, 14, 2); ctx.fillStyle = 'rgba(30, 20, 4, 0.9)'; ctx.fill();
          ctx.strokeStyle = DONE_COLOR; ctx.stroke();
          ctx.fillStyle = DONE_COLOR; ctx.fillText(word, p.x, ty);
          ctx.globalAlpha = 1;
        }
      }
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

  /** AETHER herself: a small spiral galaxy of pixels at the heart of the big one, on the same lattice. State changes its colour, size and effects. */
  function drawEntity(ctx, lay, t, still, look, tone, entity, scene, pos) {
    const { cx, cy, w, h } = lay;
    const { size } = gridOf(ctx, w, h, lay.style === 'real' ? 'neon' : lay.style);
    const core = Math.min(lay.span, h) * 0.105 * (1 + (still ? 0 : Math.sin(t * 1.5) * look.pulse) + (entity.boost || 0));
    const n = Math.max(4, core / size);                 // body radius, in pixels
    const ox = Math.round(cx / size) * size, oy = Math.round(cy / size) * size; // top-left of the centre pixel
    const mx = ox + size / 2, my = oy + size / 2;
    const dir = (i) => (i % 2 ? -1 : 1);
    const C = [hsl(tone, 1, 38), hsl(tone, 1, 26), hsl(tone, 1, 14), hsl(tone, 1, 0), hsl(tone, 1, -14)]; // white-hot … deep
    const smooth = lay.style === 'real' || lay.style === 'neon'; // smooth styles get a soft, drawn nucleus
    const cellAt = (x, y) => [Math.round((x - mx) / size), Math.round((y - my) / size)];
    const put = (i, j, color, a = 1) => { ctx.globalAlpha = a; ctx.fillStyle = color; ctx.fillRect(ox + i * size, oy + j * size, size, size); };
    const line = (i0, j0, i1, j1, color, a = 1) => { // Bresenham
      const di = Math.abs(i1 - i0), dj = -Math.abs(j1 - j0), si = i0 < i1 ? 1 : -1, sj = j0 < j1 ? 1 : -1;
      let err = di + dj, i = i0, j = j0;
      for (let guard = 0; guard < 400; guard++) {
        put(i, j, color, a);
        if (i === i1 && j === j1) break;
        const e2 = 2 * err;
        if (e2 >= dj) { err += dj; i += si; }
        if (e2 <= di) { err += di; j += sj; }
      }
    };
    const ring = (rx, ry, tilt, cb, a0 = 0, a1 = TAU) => {
      const seen = new Set();
      eachRingCell(mx, my, rx, ry, tilt, size, (x, y) => {
        const i = Math.round((x - ox) / size), j = Math.round((y - oy) / size), k = i + ',' + j;
        if (!seen.has(k)) { seen.add(k); cb(i, j, seen.size); }
      }, a0, a1);
    };

    // 1. a stippled halo
    const halo = hsl(tone, 1, -8);
    const hr = Math.ceil(n * 2.5);
    for (let j = -hr; j <= hr; j++) for (let i = -hr; i <= hr; i++) {
      const d = Math.hypot(i, j);
      if (smooth || lay.style === 'poster' || d < n * 0.9 || d > n * 2.5) continue;
      const k = (1 - (d - n * 0.9) / (n * 1.6)) * look.glow * 0.55;
      if (BAYER[(((j % 4) + 4) % 4) * 4 + (((i % 4) + 4) % 4)] < k) put(i, j, halo, 0.32);
    }
    // radar beam while investigating: three pixel rays, the oldest fainter
    if (look.fx === 'scan') {
      for (let k = 0; k < 3; k++) {
        const a = (still ? 0 : t * 2.2) - k * 0.14, len = lay.R * 0.9 / size;
        const [ei, ej] = [Math.round(Math.cos(a) * len), Math.round(Math.sin(a) * len)];
        line(Math.round(Math.cos(a) * n * 1.2), Math.round(Math.sin(a) * n * 1.2), ei, ej, C[2], 0.5 - k * 0.15);
      }
    }
    // 2. tilted orbit rings: dotted pixels with a bead and a short trail
    const rings = look.rings || 3;
    for (let r = 0; r < rings; r++) {
      const rx = core * (1.65 + r * 0.5), tilt = -0.5 + r * 0.55;
      ring(rx, rx * 0.3, tilt, (i, j, count) => { if (count % 2 === 0) put(i, j, C[2], 0.5); });
      for (let b = 0; b < 2; b++) {
        for (let tr = 2; tr >= 0; tr--) {
          const u = (still ? r * 1.1 + b * 3 : t * (0.5 + look.spin * 0.9 + r * 0.12) * dir(r) + b * Math.PI + r) - tr * 0.1 * dir(r);
          const ex = Math.cos(u) * rx, ey = Math.sin(u) * rx * 0.3;
          const [i, j] = cellAt(mx + ex * Math.cos(tilt) - ey * Math.sin(tilt), my + ex * Math.sin(tilt) + ey * Math.cos(tilt));
          put(i, j, tr === 0 ? C[0] : C[1], tr === 0 ? 1 : 0.6 - tr * 0.2);
        }
      }
    }
    // 3. drifting sparks
    for (let i = 0; i < 40; i++) {
      const sp = (0.05 + unit('ps' + i) * 0.13) * (look.spin * 0.7 + 0.35) * (unit('pd' + i) > 0.5 ? 1 : -1);
      const a = unit('pa' + i) * TAU + (still ? 0 : t * sp * TAU);
      let r = core * (1.3 + unit('pr' + i) * 1.9);
      if (look.fx === 'voice' && !still) r *= 1 + 0.1 * Math.sin(t * 7 + i);
      if (look.fx === 'think' && !still) r *= 0.8 + 0.2 * Math.sin(t * 1.4 + i);
      const tw = still ? 0.7 : 0.4 + 0.6 * Math.abs(Math.sin(t * (0.8 + unit('pt' + i)) + i));
      const [ci, cj] = cellAt(mx + Math.cos(a) * r, my + Math.sin(a) * r * 0.82);
      put(ci, cj, tw > 0.8 ? C[0] : C[1], 0.3 + 0.7 * tw);
    }
    // 4. the nucleus: a spinning two-armed galaxy in the state's colour, dithered, with no solid body
    const nr = n * (lay.style === 'poster' ? 0.42 : 1.3), M = Math.ceil(nr) + 1;
    const lift = lay.style === 'poster' ? 10 : 0;
    const ramp = [hsl(tone, 1, -26 + lift), hsl(tone, 1, -12 + lift), hsl(tone, 1, 2 + lift), hsl(tone, 1, 16 + lift), hsl(tone, 1, 32), '#ffffff'];
    const spinN = still ? 0 : t * (0.55 + look.spin * 0.7);
    ctx.globalAlpha = 1;
    if (smooth) {
      const rad = core * 1.15;
      ctx.globalCompositeOperation = 'lighter';
      const g = ctx.createRadialGradient(mx, my, 0, mx, my, rad * 1.5);
      g.addColorStop(0, hsl(tone, 0.55, 18)); g.addColorStop(0.4, hsl(tone, 0.2, 4)); g.addColorStop(1, hsl(tone, 0, 0));
      ctx.fillStyle = g; ctx.beginPath(); ctx.arc(mx, my, rad * 1.5, 0, TAU); ctx.fill();
      ctx.lineCap = 'round';
      for (let arm = 0; arm < 2; arm++) for (const [lw, a] of [[6, 0.16], [2, 0.85]]) {
        ctx.strokeStyle = hsl(tone, a, 22); ctx.lineWidth = lw; ctx.beginPath();
        for (let k = 0; k <= 40; k++) {
          const r = 0.08 + k / 40 * 0.92, th = 1.7 * Math.log(r + 0.1) + arm * Math.PI + spinN;
          const x = mx + Math.cos(th) * r * rad, y = my + Math.sin(th) * r * rad * 0.8;
          if (k) ctx.lineTo(x, y); else ctx.moveTo(x, y);
        }
        ctx.stroke();
      }
      const c2 = ctx.createRadialGradient(mx, my, 0, mx, my, rad * 0.3);
      c2.addColorStop(0, 'rgba(255, 255, 255, 0.95)'); c2.addColorStop(1, 'rgba(255, 255, 255, 0)');
      ctx.fillStyle = c2; ctx.beginPath(); ctx.arc(mx, my, rad * 0.3, 0, TAU); ctx.fill();
      ctx.globalCompositeOperation = 'source-over'; ctx.lineCap = 'butt'; ctx.lineWidth = 1;
    } else for (let j = -M; j <= M; j++) for (let i = -M; i <= M; i++) {
      const r = Math.hypot(i, j / 0.8) / nr;
      if (r > 1.02) continue;
      const th = Math.atan2(j / 0.8, i) - spinN;
      const arm = 0.5 + 0.5 * Math.cos(2 * th - 3.4 * Math.log(r + 0.1));
      const v = lay.style === 'poster' ? Math.pow(1 - Math.min(1, r), 0.85) * 1.05 + (arm - 0.5) * 0.16 * r : (arm * arm * 0.85 + 0.12) * Math.pow(1 - Math.min(1, r), 0.8) + Math.exp(-r * r * 22) * 0.75;
      const level = Math.min(5, Math.floor(v * 5.4 + (lay.style === 'poster' ? 0.5 : BAYER[(((j % 4) + 4) % 4) * 4 + (((i % 4) + 4) % 4)])));
      if (level > 0) put(i, j, ramp[level], 1);
    }
    // 5. sparkles that blink in turn around the nucleus
    for (let k = 0; k < (smooth ? 0 : 4); k++) {
      if (!still && Math.sin(t * 2.2 + k * 1.57) < 0.2) continue;
      const di = k % 2 ? 1 : -1, dj = k < 2 ? -1 : 1, d = Math.round(nr * 0.8);
      put(di * d, dj * d, C[0]); put(di * (d + 1), dj * d, C[2], 0.7); put(di * d, dj * (d + 1), C[2], 0.7);
    }
    // 6. the ring of ticks that becomes a voice: pixel bars growing outwards
    const voiceAmp = look.fx === 'voice' ? 1 : look.fx === 'listen' ? 0.45 : look.fx === 'think' ? 0.2 : 0.07;
    const N = 28;
    for (let k = 0; k < N; k++) {
      const a = k * TAU / N + (still ? 0 : t * 0.1);
      const lvl = still ? 0.5 : Math.abs(wave(k * 0.31, t * (look.fx === 'voice' ? 3.3 : 1.6)));
      const len = 1 + Math.round(6 * voiceAmp * lvl);
      for (let s = 0; s < len; s++) {
        const [ci, cj] = cellAt(mx + Math.cos(a) * (core * 1.16 + s * size), my + Math.sin(a) * (core * 1.16 + s * size));
        put(ci, cj, s === len - 1 ? C[0] : C[2], 0.9 - s * 0.08);
      }
    }
    // 7. a ring of code: AETHER's own state, written as a line of source that turns around her (not in the poster sky)
    ctx.globalAlpha = 1;
    const src = lay.style === 'poster' ? '' : codeLine(entity.state);
    const gr = core * 2.45, cn = Math.max(24, Math.floor(TAU * gr / 8.5));
    const turn = still ? 0 : -t * 0.06 * (look.spin + 0.4);
    const cursor = still ? 0 : (t * 0.35) % 1;
    ctx.font = '10px "Silkscreen", "Geist Mono", ui-monospace, Consolas, monospace'; ctx.textAlign = 'center';
    for (let i = 0; src && i < cn; i++) {
      const ch = src[i % src.length];
      if (ch === ' ') continue;
      const a = turn + i * TAU / cn;
      const near = Math.abs(((i / cn - cursor + 1.5) % 1) - 0.5);
      const lit = Math.max(0, 1 - near * 9);
      ctx.fillStyle = hsl(tone, 0.4 + 0.6 * lit, 22 + lit * 14);
      ctx.fillText(ch, cx + Math.cos(a) * gr, cy + Math.sin(a) * gr * 0.82 + 3);
    }
    // 8. an action: a jagged bolt of pixels to the body concerned
    if (look.fx === 'bolt' && scene.bodies.length) {
      const target = pos.get(entity.target) || pos.get(scene.bodies[0].id);
      const dx = target.x - mx, dy = target.y - my, len = Math.hypot(dx, dy) || 1, nx = -dy / len, ny = dx / len;
      const steps = 14;
      let prev = [0, 0];
      for (let s = 1; s <= steps; s++) {
        const u = s / steps, jig = s === steps ? 0 : (still ? 0 : wave(s, t * 12)) * 16 * Math.sin(u * Math.PI);
        const cur = cellAt(mx + dx * u + nx * jig, my + dy * u + ny * jig);
        line(prev[0], prev[1], cur[0], cur[1], C[0], 0.95);
        prev = cur;
      }
      const [ti, tj] = cellAt(target.x, target.y);
      for (const [a, b] of [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1], [2, 0], [-2, 0], [0, 2], [0, -2]]) put(ti + a, tj + b, C[a || b ? 1 : 0], a || b ? 0.8 : 1);
    }
    // 9. ripples that leave her when something happens
    for (const t0 of entity.ripples || []) {
      const age = t - t0;
      if (age < 0 || age > 2.4) continue;
      const k = age / 2.4, rr = core * (1.15 + k * 3.4);
      ring(rr, rr, 0, (i, j) => put(i, j, C[1], 0.8 * (1 - k)));
    }
    // 10. danger: a pulsing red frame of pixels around the whole scene
    if (look.fx === 'alarm') {
      const a = still ? 0.45 : 0.25 + 0.3 * Math.abs(Math.sin(t * 6)), th = size * 2;
      ctx.globalAlpha = a; ctx.fillStyle = '#ff3c3c';
      const cw = Math.ceil(w / size) * size, ch2 = Math.ceil(h / size) * size;
      ctx.fillRect(0, 0, cw, th); ctx.fillRect(0, ch2 - th, cw, th); ctx.fillRect(0, th, th, ch2 - 2 * th); ctx.fillRect(cw - th, th, th, ch2 - 2 * th);
    }
    ctx.globalAlpha = 1;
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
    lay.style = GALAXY_STYLES.includes(opts.galaxy) ? opts.galaxy : 'poster'; // the pixel illustration is AETHER's sky
    drawBackground(ctx, w, h, t, still, lay, sprites, lay.style);
    if (lay.style === 'poster') drawPosterProps(ctx, w, h, t, still, lay, sprites);
    if (opts.layers === 'galaxy') return lay; // the sky alone (design previews)
    drawHud(ctx, w, h, lay, t, still, scene);
    drawOrbits(ctx, lay, t, still, look, sprites);
    drawConstellations(ctx, scene, lay, t, still);
    drawLinks(ctx, scene, lay, t, still, look, colors, hsl(tone, 1, 10));
    drawBodies(ctx, scene, lay, t, still, colors, sprites, entity.selected || null);
    drawAlerts(ctx, scene, lay, t, still);
    drawConstellations(ctx, scene, lay, t, still, 'labels');
    drawEntity(ctx, lay, t, still, look, tone, entity, scene, lay.pos);
    return lay;
  }

  return { buildScene, carryTransitions, layout, place, hitTest, drawFrame, drawSprite, spriteOf, effectiveState, makeSprites, GALAXY_STYLES, GALAXY_LABEL, unit, hsl, withAlpha, shade, STATE_LABEL, LOOK, RING, EXIT, SPRITES };
});
