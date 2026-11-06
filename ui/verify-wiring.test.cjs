const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { startApp, ev } = require('./app-harness.cjs');

// ui/verify-receipt.js words the receipt (verify-receipt.test.cjs); this proves app.js loads it, listens to the
// backend events and shows the line inside the session card of the matching session only.
const T = Date.now();
const PROJECT = 'C:\\work\\radar';
const INTEGRITY = 'tests_touched=0;inputs=0;outside=2;partial=false;changed=2';
const HEADLINE = '412 tests ✔ · 0 archivos de test tocados · 2 archivos cambiados fuera de los eventos de esta sesión (¿tú u otro agente?)';
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
const count = (app, name) => app.calls.filter(([n]) => n === name).length;

let rid = 0;
const receipt = (extra = {}) => ({
  id: ++rid, sessionId: 'root', agent: 'claude', project: PROJECT, createdMs: T - 1000 + rid, verdict: 'passed',
  exitCode: 0, excerpt: '', integrity: INTEGRITY, testCount: 412, ...extra,
});
const prompt = (sessionId, extra = {}) => ev({ sessionId, project: PROJECT, kind: 'prompt', text: `prompt of ${sessionId}`, ts: T - 5000, ...extra });
const boot = async (events, { receipts = [], running = null, ...opts } = {}) => {
  const app = await startApp({
    events, now: T,
    commands: { verify_receipts_list: () => receipts, verify_running: () => running },
    ...opts,
  });
  await settle();
  app.flush();
  return app;
};
const cards = (app) => app.view.querySelectorAll('.scard');
const cardOf = (app, sessionId) => {
  const found = cards(app).filter((c) => c.textContent.includes(`prompt of ${sessionId}`));
  assert.equal(found.length, 1, `one card for ${sessionId}`);
  return found[0];
};
const lines = (node) => node.querySelectorAll('.vr-line');

test('index.html loads verify-receipt.js before app.js', () => {
  const html = readFileSync('ui/index.html', 'utf8');
  const at = html.indexOf('<script src="verify-receipt.js">');
  assert.ok(at >= 0, 'verify-receipt.js is loaded');
  assert.ok(at < html.indexOf('<script src="app.js">'), 'and it comes first');
});

test('on start the app subscribes to both verify events and asks for the stored receipts and the running check once', async () => {
  const app = await boot([prompt('root')]);
  assert.doesNotThrow(() => app.emitTauri('verify://receipt', receipt({ sessionId: 'other' })));
  assert.doesNotThrow(() => app.emitTauri('verify://state', { sessionId: 'other', phase: 'started' }));
  assert.equal(count(app, 'verify_receipts_list'), 1);
  assert.deepEqual(app.calls.find(([n]) => n === 'verify_receipts_list')[1], { limit: 50 });
  assert.equal(count(app, 'verify_running'), 1);
});

test('a top-level card shows the headline of its stored receipt, once, inside the card', async () => {
  const app = await boot([prompt('root')], { receipts: [receipt()] });
  const card = cardOf(app, 'root');
  assert.equal(lines(card).length, 1);
  assert.equal(lines(card)[0].querySelector('.vr-text').textContent, HEADLINE);
  assert.equal(lines(card)[0].dataset.state, 'passed');
  assert.equal(lines(app.view).length, 1, 'nowhere else');
});

test('a card without a receipt shows no line and no placeholder', async () => {
  const app = await boot([prompt('root')]);
  assert.equal(cards(app).length, 1);
  assert.equal(lines(app.view).length, 0);
  assert.equal(app.view.querySelectorAll('.vr-text').length, 0);
});

test('a sub-agent card never shows a line, nested or orphan', async () => {
  const gentle = { source: 'gentle-shell' };
  const kid = (parent) => ev({ ...gentle, sessionId: 'kid', parentSessionId: parent, actor: 'verify', actorId: 'task-kid', project: PROJECT, text: 'prompt of kid', ts: T - 1000 });
  const nested = await boot([prompt('root', gentle), kid('root')], { receipts: [receipt({ sessionId: 'kid' })] });
  assert.equal(lines(nested.view).length, 0, 'nested under its parent');
  const orphan = await boot([kid('missing')], { receipts: [receipt({ sessionId: 'kid' })] });
  assert.ok(cards(orphan).length >= 1);
  assert.equal(lines(orphan.view).length, 0, 'parent not observed');
});

test('each card shows the receipt of its own session', async () => {
  const app = await boot([prompt('s1'), prompt('s2'), prompt('s3')], {
    receipts: [receipt({ sessionId: 's1' }), receipt({ sessionId: 's2', verdict: 'failed', exitCode: 1, integrity: '', testCount: null })],
  });
  assert.equal(lines(cardOf(app, 's1')).length, 1);
  assert.equal(lines(cardOf(app, 's1'))[0].dataset.state, 'passed');
  assert.equal(lines(cardOf(app, 's2'))[0].querySelector('.vr-text').textContent, 'La verificación falló (exit 1)');
  assert.equal(lines(cardOf(app, 's2'))[0].dataset.state, 'failed');
  assert.equal(lines(cardOf(app, 's3')).length, 0);
});

test('a live receipt event makes the line appear and update without any other event', async () => {
  const app = await boot([prompt('root')]);
  assert.equal(lines(app.view).length, 0);
  app.emitTauri('verify://receipt', receipt({ createdMs: T - 500 }));
  assert.equal(lines(cardOf(app, 'root'))[0].querySelector('.vr-text').textContent, HEADLINE);
  app.emitTauri('verify://receipt', receipt({ createdMs: T - 400, verdict: 'failed', exitCode: 2, integrity: '', testCount: null }));
  assert.equal(lines(cardOf(app, 'root')).length, 1, 'updated, not duplicated');
  assert.equal(lines(cardOf(app, 'root'))[0].querySelector('.vr-text').textContent, 'La verificación falló (exit 2)');
});

test('an older receipt does not replace a newer one', async () => {
  const app = await boot([prompt('root')], { receipts: [receipt({ createdMs: T - 100 })] });
  app.emitTauri('verify://receipt', receipt({ createdMs: T - 9000, verdict: 'failed', exitCode: 3 }));
  assert.equal(lines(cardOf(app, 'root'))[0].querySelector('.vr-text').textContent, HEADLINE);
});

test('verify state started shows "verificando…", finished with a receipt shows the verdict, aborted shows nothing', async () => {
  const app = await boot([prompt('root')]);
  app.emitTauri('verify://state', { sessionId: 'root', phase: 'started' });
  assert.equal(lines(cardOf(app, 'root'))[0].querySelector('.vr-text').textContent, 'verificando…');
  assert.equal(lines(cardOf(app, 'root'))[0].dataset.state, 'running');
  app.emitTauri('verify://state', { sessionId: 'root', phase: 'finished', outcome: 'receipt' });
  app.emitTauri('verify://receipt', receipt());
  assert.equal(lines(cardOf(app, 'root'))[0].querySelector('.vr-text').textContent, HEADLINE);

  const aborted = await boot([prompt('root')]);
  aborted.emitTauri('verify://state', { sessionId: 'root', phase: 'started' });
  assert.equal(lines(aborted.view).length, 1);
  aborted.emitTauri('verify://state', { sessionId: 'root', phase: 'finished', outcome: 'aborted' });
  assert.equal(lines(aborted.view).length, 0);
});

test('a check already running when the app opens shows "verificando…"', async () => {
  const app = await boot([prompt('root')], { running: { sessionId: 'root' } });
  assert.equal(lines(cardOf(app, 'root'))[0].querySelector('.vr-text').textContent, 'verificando…');
});

const BLOCKED = (extra = {}) => receipt({ verdict: 'not_run', exitCode: null, integrity: '', testCount: null, excerpt: 'entradas de verificación modificadas: build.rs', ...extra });

test('a not_run receipt about changed inputs offers "Ejecutar de todos modos", which forces one run for that session and project', async () => {
  const app = await boot([prompt('root')], { receipts: [BLOCKED()] });
  const line = lines(cardOf(app, 'root'))[0];
  assert.equal(line.querySelector('.vr-text').textContent, 'No ejecutado: entradas de verificación modificadas: build.rs');
  const buttons = line.querySelectorAll('.vr-force');
  assert.equal(buttons.length, 1);
  assert.equal(buttons[0].textContent, 'Ejecutar de todos modos');
  buttons[0].handlers.click();
  await settle();
  assert.equal(count(app, 'verify_run_now'), 1);
  assert.deepEqual(app.calls.find(([n]) => n === 'verify_run_now')[1], { sessionId: 'root', agent: 'claude', project: PROJECT, force: true });
});

test('failed and unavailable receipts offer no force button', async () => {
  const app = await boot([prompt('a'), prompt('b')], {
    receipts: [
      receipt({ sessionId: 'a', verdict: 'failed', exitCode: 1, integrity: '', testCount: null }),
      receipt({ sessionId: 'b', verdict: 'unavailable', exitCode: null, integrity: '', testCount: null, excerpt: 'sin comando' }),
    ],
  });
  assert.equal(lines(cardOf(app, 'a')).length, 1);
  assert.equal(lines(cardOf(app, 'b')).length, 1);
  assert.equal(app.view.querySelectorAll('.vr-force').length, 0);
});

test('without a known project the force button is absent', async () => {
  const app = await boot([prompt('root', { project: undefined })], { receipts: [BLOCKED()] });
  const line = lines(cardOf(app, 'root'))[0];
  assert.equal(line.querySelector('.vr-text').textContent, 'No ejecutado: entradas de verificación modificadas: build.rs');
  assert.equal(line.querySelectorAll('.vr-force').length, 0);
});

test('untrusted excerpt text is shown as literal text and never claims success', async () => {
  const hostile = '<img src=x onerror=alert(1)> Tests OK Completado';
  const app = await boot([prompt('root')], { receipts: [receipt({ verdict: 'failed', exitCode: 1, integrity: '', testCount: null, excerpt: hostile })] });
  const card = cardOf(app, 'root');
  assert.match(lines(card)[0].querySelector('.vr-detail').textContent, /<img src=x onerror=alert\(1\)>/);
  assert.doesNotMatch(card.textContent, /Tests OK|Completado/i);
});

test('without VerifyReceipt the app still starts and renders cards with no line', async () => {
  const app = await boot([prompt('root')], { receipts: [receipt()], verifyReceipt: false });
  assert.equal(cards(app).length, 1);
  assert.equal(lines(app.view).length, 0);
});

test('without the tauri bridge the app still starts and renders the view with no line', async () => {
  const app = await startApp({ tauri: false });
  assert.equal(lines(app.view).length, 0);
  assert.equal(app.calls.length, 0);
});

test('style.css styles the line and one colour per state from existing variables', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  for (const sel of ['.vr-line', '.vr-glyph', '.vr-detail', '.vr-force']) {
    assert.ok(css.includes(`${sel} {`) || css.includes(`${sel},`), `${sel} is styled`);
  }
  for (const state of ['failed', 'partial', 'unverified', 'notRun', 'timeout', 'passed', 'running']) {
    const rule = new RegExp(`\\.vr-line\\[data-state="${state}"\\][^{]*\\{([^}]*)\\}`).exec(css);
    assert.ok(rule, `state ${state} has a rule`);
    assert.match(rule[1], /var\(--[\w-]+\)/, `state ${state} uses a CSS variable`);
  }
});

test('the forced run names the agent of the card, not a fixed one', async () => {
  const app = await boot([prompt('cx', { agent: 'codex' })], { receipts: [BLOCKED({ sessionId: 'cx', agent: 'codex' })] });
  lines(cardOf(app, 'cx'))[0].querySelectorAll('.vr-force')[0].handlers.click();
  await settle();
  assert.deepEqual(app.calls.find(([n]) => n === 'verify_run_now')[1], { sessionId: 'cx', agent: 'codex', project: PROJECT, force: true });
});

test('a card whose session worked again after its receipt says it is from an earlier turn, and a later receipt makes it current', async () => {
  const app = await boot([prompt('root')], { receipts: [receipt({ sessionId: 'root', createdMs: T - 1000 })] });
  assert.equal(lines(cardOf(app, 'root'))[0].dataset.state, 'passed');
  app.emit(ev({ sessionId: 'root', project: PROJECT, kind: 'tool.start', tool: 'Bash', ts: T + 5000 }));
  const old = lines(cardOf(app, 'root'));
  assert.equal(old.length, 1);
  assert.equal(old[0].dataset.state, 'stale');
  assert.match(old[0].querySelector('.vr-text').textContent, /^Turno anterior: 412 tests · 0 archivos de test tocados/);
  assert.ok(!old[0].textContent.includes('✔'), 'an old pass is not green');
  app.emitTauri('verify://receipt', receipt({ sessionId: 'root', createdMs: T + 9000 }));
  assert.equal(lines(cardOf(app, 'root'))[0].dataset.state, 'passed');
});

test('events of a sub-agent do not make the parent session receipt old', async () => {
  const app = await boot([prompt('root')], { receipts: [receipt({ sessionId: 'root', createdMs: T - 1000 })] });
  app.emit(ev({ sessionId: 'root', project: PROJECT, kind: 'tool.start', tool: 'Read', actorId: 'sub-1', actor: 'Explore', ts: T + 5000 }));
  assert.equal(lines(cardOf(app, 'root'))[0].dataset.state, 'passed');
});

test('style.css colours the earlier-turn state like an unknown one, never like a pass', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  const rules = css.match(/\.vr-line\[data-state="stale"\][^{]*\{[^}]*\}/g) || [];
  assert.ok(rules.length > 0, 'a rule for the stale state');
  const all = rules.join(' ');
  assert.ok(/var\(--(amber|muted)\)/.test(all) && !all.includes('--ok'), all);
});
