const { test } = require('node:test');
const assert = require('node:assert/strict');
const R = require('./aether-render.js');

function frame(t, still, dpr = 1.25, w = 900, h = 600) {
  const calls = [], state = { globalAlpha: 1, globalCompositeOperation: 'source-over' };
  const grad = { addColorStop() {} };
  const ctx = new Proxy(state, {
    set(o, k, v) { o[k] = v; return true; },
    get(o, k) {
      if (k in o) return o[k];
      if (k === 'getTransform') return () => ({ a: dpr, d: dpr, e: 0, f: 0 });
      if (k === 'measureText') return () => ({ width: 30 });
      if (k === 'createRadialGradient' || k === 'createLinearGradient') return (...args) => { calls.push({ kind: 'gradient', args }); return grad; };
      return (...args) => calls.push({ kind: k, args, color: o.fillStyle, alpha: o.globalAlpha, composite: o.globalCompositeOperation });
    },
  });
  const scene = R.buildScene([{ id: 'a', label: 'alpha', agent: 'claude', state: 'idle' }], []);
  const lay = R.drawFrame(ctx, w, h, t, scene, { state: 'reposo' }, { still, galaxy: 'dither' });
  const hud = calls.findIndex(c => c.kind === 'fillRect' && c.color === 'rgba(196, 181, 253, 0.07)');
  return { calls, background: calls.slice(0, hud), lay, scene };
}

test('galaxy is an opaque, bounded palette of device-aligned pixel rectangles below the HUD and agents', () => {
  for (const [w, h, dpr] of [[900, 600, 1.25], [320, 180, 2]]) {
    const { calls, background, lay, scene } = frame(1, false, dpr, w, h);
    assert.ok(background.length > 300 && background.length < 20000);
    assert.ok(background.every(c => c.kind === 'fillRect' && c.alpha === 1 && c.composite === 'source-over'));
    assert.ok(new Set(background.map(c => c.color)).size <= 19);
    for (const c of background.slice(1)) for (const n of c.args) assert.ok(Math.abs(n * dpr - Math.round(n * dpr)) < 1e-7);
    assert.ok(calls.findIndex(c => c.kind === 'fillText' && c.args[0] === 'alpha') > background.length);
    assert.equal(R.hitTest(scene, w, h, 1, false, lay.pos.get('a').x, lay.pos.get('a').y), 'a');
    assert.ok(!calls.slice(background.length).some(c => c.kind === 'fillRect' && c.args[0] === 0 && c.args[1] === 0 && c.args[2] === w && c.args[3] === h), 'no full-screen vignette after the foreground');
  }
});

test('galaxy repeats deterministically, animates, and freezes under reduced motion', () => {
  assert.deepEqual(frame(3, false).background, frame(3, false).background);
  assert.notDeepEqual(frame(3, false).background, frame(20, false).background);
  assert.deepEqual(frame(3, true).background, frame(20, true).background);
});

test('galaxy is purple, has blinking stars, and its arms and nebulae move between frames', () => {
  const { background } = frame(3, false);
  const hues = background.slice(1).map(c => c.color).filter(c => /^#[0-9a-f]{6}$/.test(c)).map(c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)));
  const purple = hues.filter(([r, g, b]) => b > g && b >= r * 0.8).length;
  assert.ok(purple / hues.length > 0.97, 'every colour is a violet or a lilac-white star');
  const lit = (f) => new Set(f.background.filter(c => c.color === '#ffffff').map(c => c.args.join()));
  const a = lit(frame(3, false)), b = lit(frame(3.7, false));
  assert.ok(a.size > 0 && [...a].some(k => !b.has(k)), 'stars blink: some lit star is not lit 0.7 s later');
  const arms = (f) => f.background.filter(c => c.color === '#7a45c8').map(c => c.args.join()).join('|');
  assert.notEqual(arms(frame(10, false)), arms(frame(40, false)), 'spiral arms turn');
  assert.equal(arms(frame(10, true)), arms(frame(40, true)), 'and stop under reduced motion');
});

test('galaxy styles are listed, labelled, the pixel illustration is the default, and without an offscreen canvas every style falls back to the dithered galaxy', () => {
  assert.deepEqual(R.GALAXY_STYLES, ['dither', 'poster', 'real', 'neon']);
  for (const g of R.GALAXY_STYLES) assert.ok(R.GALAXY_LABEL[g]);
  const calls = [], state = { globalAlpha: 1 };
  const ctx = new Proxy(state, { set(o, k, v) { o[k] = v; return true; }, get(o, k) { if (k in o) return o[k]; if (k === 'getTransform') return () => ({ a: 1 }); if (k === 'measureText') return () => ({ width: 3 }); return (...a) => { calls.push(k); return { addColorStop() {} }; }; } });
  const scene = R.buildScene([], []);
  for (const galaxy of ['nope', 'poster', 'real']) { calls.length = 0; R.drawFrame(ctx, 600, 400, 2, scene, { state: 'reposo' }, { galaxy }); assert.ok(calls.filter(k => k === 'fillRect').length > 300, galaxy); }
});

test('layers: "galaxy" draws the sky alone, with no HUD, rings, agents or labels', () => {
  const calls = [], state = { globalAlpha: 1 };
  const ctx = new Proxy(state, { set(o, k, v) { o[k] = v; return true; }, get(o, k) { if (k in o) return o[k]; if (k === 'getTransform') return () => ({ a: 1 }); if (k === 'measureText') return () => ({ width: 3 }); return (...a) => { calls.push({ k, color: o.fillStyle, a }); return { addColorStop() {} }; }; } });
  const scene = R.buildScene([{ id: 'a', label: 'alpha', agent: 'claude', state: 'active' }], []);
  R.drawFrame(ctx, 600, 400, 2, scene, { state: 'reposo' }, { layers: 'galaxy' });
  assert.ok(calls.length > 300);
  assert.ok(!calls.some(c => c.k === 'fillText'), 'no labels or code');
  assert.ok(!calls.some(c => c.color === 'rgba(196, 181, 253, 0.07)'), 'no HUD');
});

test('the app draws the pixel illustration unless another style is asked for', () => {
  const state = { globalAlpha: 1 };
  const ctx = new Proxy(state, { set(o, k, v) { o[k] = v; return true; }, get(o, k) { if (k in o) return o[k]; if (k === 'getTransform') return () => ({ a: 1 }); if (k === 'measureText') return () => ({ width: 3 }); return () => ({ addColorStop() {} }); } });
  const scene = R.buildScene([], []);
  assert.equal(R.drawFrame(ctx, 600, 400, 1, scene, { state: 'reposo' }, {}).style, 'poster');
  assert.equal(R.drawFrame(ctx, 600, 400, 1, scene, { state: 'reposo' }, { galaxy: 'neon' }).style, 'neon');
  assert.equal(R.drawFrame(ctx, 600, 400, 1, scene, { state: 'reposo' }, { galaxy: 'nope' }).style, 'poster');
});
