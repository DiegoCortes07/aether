const { test } = require('node:test');
const assert = require('node:assert/strict');
const { startApp, ev } = require('./app-harness.cjs');

// While the window is hidden nobody sees a redraw, so the app skips it and does one catch-up when the window is
// shown again. The events themselves are always ingested: only the drawing is suspended.
// The harness has no #hud element, so `drawHud()` returns early and cannot be observed here: `counts.update`
// (the AETHER view's update()) is the one redraw signal.
const boot = () => startApp({ view: 'aether', aether: true });
const show = (app) => { app.setHidden(false); app.fireDocument('visibilitychange'); app.flush(); };

test('baseline: with the window visible a live event redraws the view', async () => {
  const app = await boot();
  const before = app.counts.update;
  app.emit(ev({ sessionId: 'visible-1' }));
  assert.ok(app.counts.update > before, 'the redraw ran after the flush');
});

test('events that arrive while the window is hidden do not redraw the view', async () => {
  const app = await boot();
  app.setHidden(true);
  const before = app.counts.update;
  for (let i = 0; i < 5; i++) app.emit(ev({ sessionId: `hid-${i}` }));
  app.flush();
  assert.equal(app.counts.update, before, 'no redraw while hidden');
});

test('showing the window again does exactly one catch-up redraw, however many events arrived', async () => {
  const app = await boot();
  app.setHidden(true);
  for (let i = 0; i < 5; i++) app.emit(ev({ sessionId: `catch-${i}` }));
  const before = app.counts.update;
  show(app);
  assert.equal(app.counts.update, before + 1, 'one redraw, not one per event');
  app.flush();
  assert.equal(app.counts.update, before + 1, 'and nothing keeps redrawing afterwards');
});

test('a visibilitychange while the window is still hidden does nothing', async () => {
  const app = await boot();
  app.setHidden(true);
  app.emit(ev({ sessionId: 'still-hidden' }));
  const before = app.counts.update;
  app.fireDocument('visibilitychange');
  app.flush();
  assert.equal(app.counts.update, before);
  show(app);
  assert.equal(app.counts.update, before + 1, 'the pending redraw was kept for when the window shows');
});

test('showing the window when nothing happened while hidden does not redraw', async () => {
  const app = await boot();
  app.setHidden(true);
  const before = app.counts.update;
  show(app);
  assert.equal(app.counts.update, before, 'no spurious redraw on every show');
  app.setHidden(true);
  app.emit(ev({ sessionId: 'once' }));
  show(app);
  const after = app.counts.update;
  show(app);
  assert.equal(app.counts.update, after, 'the catch-up is consumed: a second show redraws nothing');
});

test('events that arrive while the window is hidden are not lost', async () => {
  const app = await boot();
  const known = () => app.aetherDeps.getSessions().map((s) => s.sessionId);
  app.setHidden(true);
  app.emit(ev({ sessionId: 'lost-1' }));
  app.emit(ev({ sessionId: 'lost-2' }));
  assert.ok(known().includes('lost-1') && known().includes('lost-2'), 'ingested while hidden, with no redraw');
  show(app);
  assert.ok(known().includes('lost-1') && known().includes('lost-2'), 'still there after the catch-up');
});
