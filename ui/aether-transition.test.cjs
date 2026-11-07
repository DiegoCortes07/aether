const { test } = require('node:test');
const assert = require('node:assert/strict');
const R = require('./aether-render.js');

const S = (over = {}) => ({ id: 'a', sessionId: 'sa', label: 'alpha', agent: 'claude', hue: '#e57', source: '', state: 'idle', project: '', parent: null, ...over });

test('a body that changes state remembers where it came from and when; new bodies and the first scene do not', () => {
  const first = R.carryTransitions(null, R.buildScene([S(), S({ id: 'b' })], []), 10);
  assert.ok(first.bodies.every(b => !b.from), 'nothing animates when the view opens');
  const next = R.carryTransitions(first, R.buildScene([S({ state: 'active' }), S({ id: 'b' }), S({ id: 'c' })], []), 12);
  const [a, b, c] = next.bodies;
  assert.deepEqual([a.from, a.changedAt], ['idle', 12]);
  assert.equal(b.from, undefined, 'unchanged');
  assert.equal(c.from, undefined, 'a new agent just appears');
  const later = R.carryTransitions(next, R.buildScene([S({ state: 'active' }), S({ id: 'b' }), S({ id: 'c' })], []), 12.5);
  assert.deepEqual([later.bodies[0].from, later.bodies[0].changedAt], ['idle', 12], 'a refresh mid-transition keeps it going');
  const again = R.carryTransitions(later, R.buildScene([S({ state: 'finished' }), S({ id: 'b' }), S({ id: 'c' })], []), 13);
  assert.deepEqual([again.bodies[0].from, again.bodies[0].changedAt], ['active', 13]);
});

test('a changing body glides from its old ring to the new one, and stands on the new ring under reduced motion', () => {
  const [cx, cy, R0] = [450, 260, 200];
  const ringR = (p) => Math.hypot(p.x - cx, (p.y - cy) / 0.8) / R0;
  const b = { ...R.buildScene([S({ state: 'active' })], []).bodies[0], from: 'idle', changedAt: 10 };
  const before = ringR(R.place(b, 0, cx, cy, R0, 9.9, false)), mid = ringR(R.place(b, 0, cx, cy, R0, 10.6, false)), after = ringR(R.place(b, 0, cx, cy, R0, 12, false));
  assert.ok(Math.abs(before - R.RING.idle) < 0.02, `before the change it is on the old ring (${before})`);
  assert.ok(mid < R.RING.idle - 0.03 && mid > R.RING.active + 0.03, `half-way it is between the rings (${mid})`);
  assert.ok(Math.abs(after - R.RING.active) < 0.02, `after it is on the new ring (${after})`);
  assert.ok(Math.abs(ringR(R.place(b, 0, cx, cy, R0, 10.6, true)) - R.RING.active) < 1e-9, 'reduced motion: no glide');
});

test('a change shows a burst and the new state rising above the agent, then nothing once it is over', () => {
  const texts = (t, still = false) => {
    const out = [], state = { globalAlpha: 1 };
    const ctx = new Proxy(state, { set(o, k, v) { o[k] = v; return true; }, get(o, k) { if (k in o) return o[k]; if (k === 'getTransform') return () => ({ a: 1 }); if (k === 'measureText') return () => ({ width: 30 }); if (k === 'fillText') return (s) => out.push(s); return () => ({ addColorStop() {} }); } });
    const scene = R.buildScene([S({ state: 'active' })], []);
    scene.bodies[0].from = 'idle'; scene.bodies[0].changedAt = 10;
    R.drawFrame(ctx, 900, 600, t, scene, { state: 'reposo' }, { still });
    return out;
  };
  assert.ok(texts(10.4).includes('→ trabajando'));
  assert.ok(!texts(13).includes('→ trabajando'), 'gone after the animation');
  assert.ok(!texts(10.4, true).includes('→ trabajando'), 'reduced motion: no animation');
});
