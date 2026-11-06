const { test } = require('node:test');
const assert = require('node:assert/strict');
const { startApp } = require('./app-harness.cjs');

// The panel itself is tested in away-summary.test.cjs; this proves app.js really mounts it, asks for the summary
// when the window is shown and tells Rust the window was looked at.
const SUMMARY = {
  since: 1000, now: 1000 + 600000, firstRun: false, observed: true, partial: false, observedFrom: 0,
  rows: [{ id: 'blocked:s1', kind: 'blocked', ts: 1500, agent: 'claude', folder: 'proj', subject: 'Bash', count: null, files: null, turns: null, resolved: false, fromStorage: false }],
  more: 0, notObserved: [],
};
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
const count = (app, name) => app.calls.filter(([n]) => n === name).length;
const text = (n) => (n.text || '') + (n.children || []).map(text).join('');
const boot = () => startApp({ commands: { away_summary_get: () => SUMMARY, away_seen: () => null } });

test('the panel is mounted above the main view and asks for the summary once when the app opens visible', async () => {
  const app = await boot();
  await settle();
  assert.equal(count(app, 'away_summary_get'), 1);
  const slot = app.ids['away-slot'];
  assert.equal(slot.children.length, 1, 'one panel in its slot');
  assert.equal(slot.children[0].hidden, false, 'there is something to say');
  assert.ok(text(slot).includes('Mientras no estabas'), text(slot));
  assert.ok(text(slot).includes('Claude Code · proj: esperaba tu permiso'), text(slot));
});

test('rust is told the window was looked at once the timer ran, and never twice for the same look', async () => {
  // the harness runs every pending timer while booting, so the three seconds of the first look have already passed
  const app = await boot();
  await settle();
  assert.equal(count(app, 'away_seen'), 1);
  app.flush();
  await settle();
  assert.equal(count(app, 'away_seen'), 1, 'running timers again does not repeat it');
});

test('hiding the window asks nothing and showing it again asks for a fresh summary', async () => {
  const app = await boot();
  await settle();
  assert.equal(count(app, 'away_seen'), 1);
  app.setHidden(true);
  app.fireDocument('visibilitychange');
  await settle();
  assert.equal(count(app, 'away_summary_get'), 1, 'nothing asked while hidden');
  app.setHidden(false);
  app.fireDocument('visibilitychange');
  await settle();
  assert.equal(count(app, 'away_summary_get'), 2, 'asked again when shown');
  assert.equal(count(app, 'away_seen'), 1, 'the new look has not lasted three seconds yet');
  app.flush();
  await settle();
  assert.equal(count(app, 'away_seen'), 2, 'the second look is told once it lasts');
});

test('a visibilitychange that leaves the window as it was changes nothing', async () => {
  const app = await boot();
  await settle();
  app.fireDocument('visibilitychange');
  app.fireDocument('visibilitychange');
  await settle();
  assert.equal(count(app, 'away_summary_get'), 1);
});

test('a summary that fails to load leaves one fixed sentence and the rest of the app untouched', async () => {
  const app = await startApp({ commands: { away_summary_get: () => { throw 'C:\\secret sk-live-SECRET123'; } } });
  await settle();
  const slot = app.ids['away-slot'];
  assert.ok(text(slot).includes('No se pudo leer el resumen.'), text(slot));
  assert.equal(text(slot).includes('SECRET123'), false);
  assert.equal(slot.children.length, 1);
});

test('index.html has the slot above the main view and loads the panel before app.js, with no inline script', () => {
  const html = require('node:fs').readFileSync(require('node:path').join(__dirname, 'index.html'), 'utf8');
  const at = (s) => { const i = html.indexOf(s); assert.notEqual(i, -1, s + ' is missing'); return i; };
  assert.ok(at('<div id="away-slot"></div>') < at('<main id="view"'), 'the slot sits above the main view');
  assert.ok(at('<script src="away-summary.js"></script>') < at('<script src="app.js"></script>'), 'loaded before app.js');
  assert.equal((html.match(/<div id="away-slot"/g) || []).length, 1);
  assert.equal(/<script(?![^>]*\ssrc=)[^>]*>/.test(html), false, 'no inline script');
});
