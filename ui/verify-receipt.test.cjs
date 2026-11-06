const { test } = require('node:test');
const assert = require('node:assert/strict');
const VR = require('./verify-receipt.js');

// Minimal DOM: textContent only. innerHTML is a trap, because what the machine or the model says is untrusted.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.className = '';
    this.disabled = false; this.hidden = false; this.type = '';
  }
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.children.push(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n); }
  replaceChildren(...nodes) { this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  all() { return [this, ...this.children.flatMap((n) => n.all())]; }
  find(cls) { return this.all().find((n) => n.className.split(' ').includes(cls)); }
  findAll(cls) { return this.all().filter((n) => n.className.split(' ').includes(cls)); }
}
const el = (tag, cls, text) => { const n = new Node(tag); n.className = cls || ''; if (text != null) n.textContent = text; return n; };
const fire = (n, name) => (n.handlers[name] || []).map((fn) => fn({ target: n }));
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };

const OUTSIDE = ' archivos cambiados fuera de los eventos de esta sesión (¿tú u otro agente?)';
const integ = (t = 0, i = 0, o = 0, partial = false, c = 0) => `tests_touched=${t};inputs=${i};outside=${o};partial=${partial};changed=${c}`;
let seq = 0;
const row = (over = {}) => ({
  id: `r${++seq}`, createdMs: 1700000000000 + seq, sessionId: 's1', agent: 'claude', project: 'C:\\w\\Alpha', head: 'abc',
  fingerprint: 'fp', command: 'npm test', verdict: 'passed', exitCode: 0, durationMs: 10, testCount: 3,
  integrity: integ(), excerpt: '', source: { kind: 'verify_run', reference: 'run-1' }, ...over,
});

// ---- parseIntegrity -----------------------------------------------------------------------------------------
test('parseIntegrity reads the five fields of a well-formed text', () => {
  assert.deepEqual(VR.parseIntegrity('tests_touched=2;inputs=1;outside=4;partial=true;changed=7'),
    { testsTouched: 2, inputs: 1, outside: 4, partial: true, changed: 7, testsBefore: null });
  assert.equal(VR.parseIntegrity(integ(0, 0, 0, false, 0)).partial, false);
});

test('parseIntegrity ignores unknown extra keys and key order', () => {
  assert.deepEqual(VR.parseIntegrity('extra=9;changed=1;partial=false;outside=0;inputs=0;tests_touched=0'),
    { testsTouched: 0, inputs: 0, outside: 0, partial: false, changed: 1, testsBefore: null });
});

test('parseIntegrity returns null when a field is missing, non-numeric, negative or partial is not a boolean', () => {
  for (const bad of [
    'inputs=0;outside=0;partial=false;changed=0', 'tests_touched=0;inputs=0;outside=0;partial=false',
    'tests_touched=x;inputs=0;outside=0;partial=false;changed=0', 'tests_touched=-1;inputs=0;outside=0;partial=false;changed=0',
    'tests_touched=0;inputs=0;outside=1.5;partial=false;changed=0', 'tests_touched=0;inputs=0;outside=0;partial=maybe;changed=0',
    'tests_touched=0;inputs=0;outside=0;partial=1;changed=0', 'tests_touched=;inputs=0;outside=0;partial=false;changed=0',
    '', 'garbage', null, undefined, 42, {},
  ]) assert.equal(VR.parseIntegrity(bad), null, String(bad));
});

test('parseIntegrity reads tests_before as a whole non-negative number', () => {
  assert.equal(VR.parseIntegrity(integ(0, 0, 0, false, 0) + ';tests_before=412').testsBefore, 412);
  assert.equal(VR.parseIntegrity(integ(0, 0, 0, false, 0) + ';tests_before=0').testsBefore, 0);
});

test('parseIntegrity gives testsBefore null when the key is absent', () => {
  assert.equal(VR.parseIntegrity(integ()).testsBefore, null);
});

test('parseIntegrity: an invalid tests_before is null and does not make the rest unreadable', () => {
  for (const bad of ['x', '-1', '1.5', '', '1e3']) {
    assert.deepEqual(VR.parseIntegrity(integ(2, 1, 4, false, 7) + ';tests_before=' + bad),
      { testsTouched: 2, inputs: 1, outside: 4, partial: false, changed: 7, testsBefore: null }, bad);
  }
});

// ---- describe: fewer tests than before -------------------------------------------------------------------------
const withBefore = (before, over = {}) => row({ integrity: integ(0, 0, 2, false, 2) + ';tests_before=' + before, ...over });

test('describe passed: one test fewer than before says so in the singular, right after the count, and stays passed', () => {
  const v = VR.describe(withBefore(412, { testCount: 411 }));
  assert.equal(v.headline, '411 tests ✔ · 1 test menos que en la verificación anterior (había 412) · 0 archivos de test tocados · 2 archivos cambiados fuera de los eventos de esta sesión (¿tú u otro agente?)');
  assert.equal(v.state, 'passed');
  assert.equal(v.glyph, '✔');
});

test('describe passed: five tests fewer than before says so in the plural', () => {
  const v = VR.describe(withBefore(10, { testCount: 5 }));
  assert.equal(v.headline, '5 tests ✔ · 5 tests menos que en la verificación anterior (había 10) · 0 archivos de test tocados · 2 archivos cambiados fuera de los eventos de esta sesión (¿tú u otro agente?)');
  assert.equal(v.state, 'passed');
});

test('describe passed: the same or more tests than before add no segment', () => {
  for (const [n, b] of [[10, 10], [11, 10]]) {
    const v = VR.describe(withBefore(b, { testCount: n }));
    assert.equal(v.headline, `${n} tests ✔ · 0 archivos de test tocados · 2${OUTSIDE}`, `${n} vs ${b}`);
  }
});

test('describe passed: an unknown count now or before adds no segment', () => {
  assert.equal(VR.describe(withBefore(10, { testCount: null })).headline, 'Check ✔ (sin recuento de tests) · 0 archivos de test tocados · 2' + OUTSIDE);
  const invalid = row({ testCount: 5, integrity: integ(0, 0, 0, false, 0) + ';tests_before=x' });
  assert.equal(VR.describe(invalid).headline, '5 tests ✔ · 0 archivos de test tocados');
  assert.equal(VR.describe(row({ testCount: 5, integrity: integ(0, 0, 0, false, 0) })).headline, '5 tests ✔ · 0 archivos de test tocados');
});

test('describe: a partial pass is unaffected by tests_before', () => {
  const v = VR.describe(row({ testCount: 5, excerpt: 'copia incompleta', integrity: integ(0, 0, 0, true, 0) + ';tests_before=10' }));
  assert.equal(v.state, 'partial');
  assert.equal(v.headline, 'Verificación parcial: copia incompleta');
});

// ---- describe: passed -----------------------------------------------------------------------------------------
test('describe passed: plural headline with the three segments, green glyph', () => {
  const v = VR.describe(row({ testCount: 3, integrity: integ(2, 0, 4, false, 7) }));
  assert.equal(v.state, 'passed');
  assert.equal(v.glyph, '✔');
  assert.equal(v.headline, `3 tests ✔ · 2 archivos de test tocados · 4${OUTSIDE}`);
  assert.equal(v.canForce, false);
});

test('describe passed: singular forms for one test, one touched test file and one outside file', () => {
  const v = VR.describe(row({ testCount: 1, integrity: integ(1, 0, 1, false, 1) }));
  assert.equal(v.headline, '1 test ✔ · 1 archivo de test tocado · 1 archivo cambiado fuera de los eventos de esta sesión (¿tú u otro agente?)');
});

test('describe passed: zero outside files drops the whole third segment', () => {
  const v = VR.describe(row({ testCount: 5, integrity: integ(2, 0, 0, false, 2) }));
  assert.equal(v.headline, '5 tests ✔ · 2 archivos de test tocados');
  assert.ok(!v.headline.includes('fuera de los eventos'));
});

test('describe passed: zero tests and zero touched files use the plural', () => {
  assert.equal(VR.describe(row({ testCount: 0, integrity: integ(0, 0, 0, false, 0) })).headline, '0 tests ✔ · 0 archivos de test tocados');
});

test('describe passed: a null test count says Check ✔ (sin recuento de tests)', () => {
  const v = VR.describe(row({ testCount: null, integrity: integ(2, 0, 3, false, 3) }));
  assert.equal(v.headline, `Check ✔ (sin recuento de tests) · 2 archivos de test tocados · 3${OUTSIDE}`);
  assert.equal(v.state, 'passed');
});

// ---- describe: partial ----------------------------------------------------------------------------------------
test('describe partial: passed with integrity partial=true is amber and never reads as green', () => {
  const v = VR.describe(row({ verdict: 'passed', testCount: 4, integrity: integ(1, 0, 0, true, 1), excerpt: 'faltan archivos' }));
  assert.equal(v.state, 'partial');
  assert.equal(v.glyph, '◐');
  assert.equal(v.headline, 'Verificación parcial: faltan archivos');
  assert.ok(!`${v.headline}${v.detail}`.includes('✔'));
  assert.equal(v.canForce, false);
});

test('describe partial: passed + partial integrity + empty excerpt says the evidence is incomplete', () => {
  const v = VR.describe(row({ verdict: 'passed', integrity: integ(0, 0, 0, true, 0), excerpt: '' }));
  assert.equal(v.state, 'partial');
  assert.equal(v.headline, 'Verificación parcial: la evidencia está incompleta');
  assert.ok(!`${v.headline}${v.detail}`.includes('✔'));
});

test('describe partial: unavailable with an excerpt starting with "copia parcial" is partial, not unverified', () => {
  const v = VR.describe(row({ verdict: 'unavailable', exitCode: 0, integrity: integ(1, 0, 1, true, 2), excerpt: 'copia parcial: el árbol era demasiado grande' }));
  assert.equal(v.state, 'partial');
  assert.equal(v.glyph, '◐');
  assert.ok(v.headline.startsWith('Verificación parcial: '));
  assert.ok(v.headline.includes('copia parcial: el árbol era demasiado grande'));
  assert.ok(!`${v.headline}${v.detail}`.includes('✔'));
});

// ---- describe: other verdicts ---------------------------------------------------------------------------------
test('describe failed: red glyph, exit code in the headline, excerpt as detail', () => {
  const v = VR.describe(row({ verdict: 'failed', exitCode: 2, testCount: null, excerpt: '1 failing: foo' }));
  assert.deepEqual({ state: v.state, glyph: v.glyph, headline: v.headline, detail: v.detail, canForce: v.canForce },
    { state: 'failed', glyph: '✖', headline: 'La verificación falló (exit 2)', detail: '1 failing: foo', canForce: false });
});

test('describe failed: a null exit code reads "exit ?"', () => {
  assert.equal(VR.describe(row({ verdict: 'failed', exitCode: null })).headline, 'La verificación falló (exit ?)');
});

test('describe timeout: clock glyph and the time-limit headline', () => {
  const v = VR.describe(row({ verdict: 'timeout', exitCode: null }));
  assert.equal(v.state, 'timeout');
  assert.equal(v.glyph, '⏱');
  assert.equal(v.headline, 'La verificación superó el tiempo límite');
  assert.equal(v.canForce, false);
});

test('describe not_run: the reason is the excerpt and an ordinary reason cannot be forced', () => {
  const v = VR.describe(row({ verdict: 'not_run', exitCode: null, excerpt: 'no hay comando de verificación' }));
  assert.equal(v.state, 'notRun');
  assert.equal(v.glyph, '⏸');
  assert.equal(v.headline, 'No ejecutado: no hay comando de verificación');
  assert.equal(v.canForce, false);
});

test('describe not_run: only "entradas de verificación modificadas" offers Ejecutar de todos modos', () => {
  const v = VR.describe(row({ verdict: 'not_run', exitCode: null, excerpt: 'entradas de verificación modificadas desde la última confianza' }));
  assert.equal(v.state, 'notRun');
  assert.equal(v.canForce, true);
  assert.equal(v.headline, 'No ejecutado: entradas de verificación modificadas desde la última confianza');
});

test('describe unavailable: "Sin verificar" with the reason, or "motivo desconocido" when empty', () => {
  const a = VR.describe(row({ verdict: 'unavailable', exitCode: null, excerpt: 'sin git en el proyecto' }));
  assert.deepEqual({ state: a.state, glyph: a.glyph, headline: a.headline, canForce: a.canForce },
    { state: 'unverified', glyph: '?', headline: 'Sin verificar: sin git en el proyecto', canForce: false });
  assert.equal(VR.describe(row({ verdict: 'unavailable', excerpt: '' })).headline, 'Sin verificar: motivo desconocido');
});

test('describe: an unreadable row or an unknown verdict is "recibo ilegible"', () => {
  for (const bad of [null, undefined, 'passed', 7, [], row({ verdict: 'weird' }), row({ verdict: undefined })]) {
    const v = VR.describe(bad);
    assert.equal(v.state, 'unverified', String(bad));
    assert.equal(v.headline, 'Sin verificar: recibo ilegible');
    assert.equal(v.canForce, false);
    assert.ok(!`${v.headline}${v.detail}`.includes('✔'));
  }
});

// ---- describe: untrusted excerpts -----------------------------------------------------------------------------
test('excerpts: control characters become spaces', () => {
  const v = VR.describe(row({ verdict: 'failed', excerpt: 'a\u0000b\u001b[31mc\nd\te' }));
  assert.ok(!/[\u0000-\u001f\u007f]/.test(`${v.headline}${v.detail}`));
  assert.equal(v.detail, 'a b [31mc d e');
});

test('excerpts: cut at 160 characters with an ellipsis, shorter ones untouched', () => {
  const long = VR.describe(row({ verdict: 'failed', excerpt: 'x'.repeat(400) }));
  assert.equal(long.detail, `${'x'.repeat(160)}…`);
  const exact = VR.describe(row({ verdict: 'failed', excerpt: 'y'.repeat(160) }));
  assert.equal(exact.detail, 'y'.repeat(160));
  assert.ok(VR.describe(row({ verdict: 'not_run', excerpt: 'z'.repeat(400) })).headline.endsWith(`${'z'.repeat(160)}…`));
});

test('excerpts: "Tests OK" and "Completado" are replaced by […] whatever the case', () => {
  const v = VR.describe(row({ verdict: 'failed', excerpt: 'Tests OK y TESTS ok y completado y COMPLETADO' }));
  assert.equal(v.detail, '[…] y […] y […] y […]');
  assert.equal(VR.describe(row({ verdict: 'unavailable', excerpt: 'Completado' })).headline, 'Sin verificar: […]');
});

test('excerpts: a forbidden phrase rebuilt by turning control characters into spaces is still removed', () => {
  const v = VR.describe(row({ verdict: 'failed', excerpt: 'Tests\u0000OK Tests\tOK' }));
  assert.ok(!/tests ok/i.test(v.detail), v.detail);
});

// ---- the copy rules as a property -----------------------------------------------------------------------------
test('property: no view ever says "Tests OK" or "Completado", and only a clean passed row shows ✔', () => {
  const verdicts = ['passed', 'failed', 'not_run', 'unavailable', 'timeout', 'weird', null];
  const excerpts = [
    '', 'ok', 'Tests OK', 'tests ok', 'TESTS OK', 'Completado', 'completado', 'COMPLETADO', 'Tests\u0000OK', 'Tests\nOK',
    'Comple\u0007tado', 'Tests Tests OK OK', 'xTests OKx', 'Tests Completado OK', '✔ todo bien', 'Tests OK ✔', 'copia parcial: Completado',
    'copia parcial', 'entradas de verificación modificadas Tests OK', 'a'.repeat(155) + 'Tests OK', 'a'.repeat(300), '\u001b[32m✔\u001b[0m',
  ];
  const integrities = [integ(), integ(1, 1, 1, true, 1), integ(3, 0, 2, false, 5), 'broken', '', null];
  const counts = [null, 0, 1, 7];
  let n = 0;
  for (const verdict of verdicts) for (const excerpt of excerpts) for (const integrity of integrities) for (const testCount of counts) {
    const r = row({ verdict, excerpt, integrity, testCount, exitCode: testCount === 7 ? null : 1 });
    const v = VR.describe(r);
    const text = `${v.headline}\n${v.detail}`;
    assert.ok(!/tests ok|completado/i.test(text), JSON.stringify(r) + ' -> ' + text);
    const parsed = VR.parseIntegrity(integrity);
    const cleanPassed = verdict === 'passed' && !(parsed && parsed.partial) && v.state === 'passed';
    if (!cleanPassed) assert.ok(!text.includes('✔'), JSON.stringify(r) + ' -> ' + text);
    if (v.state === 'partial') assert.ok(!text.includes('✔'));
    n++;
  }
  assert.ok(n > 1000);
  for (const bad of [null, 'x', 3, {}]) { const t = VR.describe(bad); assert.ok(!/tests ok|completado/i.test(`${t.headline}${t.detail}`)); }
});

// ---- runningView ----------------------------------------------------------------------------------------------
test('runningView is the "verificando…" view and cannot be forced', () => {
  assert.deepEqual(VR.runningView(), { state: 'running', glyph: '…', headline: 'verificando…', detail: '', canForce: false });
});

// ---- buildLine ------------------------------------------------------------------------------------------------
test('buildLine returns null for a null view', () => {
  assert.equal(VR.buildLine(el, null, {}), null);
});

test('buildLine makes div.vr-line with state, glyph and headline, and no button or detail when there is none', () => {
  const node = VR.buildLine(el, VR.describe(row({ testCount: 2, integrity: integ(1, 0, 0, false, 1) })), {});
  assert.equal(node.tag, 'div');
  assert.ok(node.className.split(' ').includes('vr-line'));
  assert.equal(node.dataset.state, 'passed');
  assert.equal(node.find('vr-glyph').tag, 'span');
  assert.equal(node.find('vr-glyph').textContent, '✔');
  assert.equal(node.find('vr-text').tag, 'span');
  assert.equal(node.find('vr-text').textContent, '2 tests ✔ · 1 archivo de test tocado');
  assert.equal(node.find('vr-detail'), undefined);
  assert.equal(node.find('vr-force'), undefined);
});

test('buildLine adds small.vr-detail only when the view has a detail', () => {
  const node = VR.buildLine(el, VR.describe(row({ verdict: 'failed', exitCode: 1, excerpt: 'boom' })), {});
  assert.equal(node.dataset.state, 'failed');
  assert.equal(node.find('vr-detail').tag, 'small');
  assert.equal(node.find('vr-detail').textContent, 'boom');
});

test('buildLine shows the force button only when canForce, and a click calls onForce exactly once', () => {
  let forced = 0;
  const view = VR.describe(row({ verdict: 'not_run', exitCode: null, excerpt: 'entradas de verificación modificadas' }));
  const node = VR.buildLine(el, view, { onForce: () => { forced++; } });
  const btn = node.find('vr-force');
  assert.equal(btn.tag, 'button');
  assert.ok(btn.className.split(' ').includes('btn'));
  assert.equal(btn.textContent, 'Ejecutar de todos modos');
  assert.equal(forced, 0);
  fire(btn, 'click');
  assert.equal(forced, 1);
  const other = VR.buildLine(el, VR.describe(row({ verdict: 'not_run', excerpt: 'otro motivo' })), { onForce: () => {} });
  assert.equal(other.find('vr-force'), undefined);
});

test('buildLine puts untrusted text in through textContent only (innerHTML would throw)', () => {
  const node = VR.buildLine(el, VR.describe(row({ verdict: 'failed', exitCode: 1, excerpt: '<img src=x onerror=alert(1)>' })), {});
  assert.equal(node.find('vr-detail').textContent, '<img src=x onerror=alert(1)>');
});

// ---- controller -----------------------------------------------------------------------------------------------
function ctl({ receipts = [], running = null, failList = false, failRunning = false, runNow } = {}) {
  const calls = [];
  const call = async (name, args) => {
    calls.push({ name, args });
    if (name === 'verify_receipts_list') { if (failList) throw new Error('boom list'); return receipts; }
    if (name === 'verify_running') { if (failRunning) throw new Error('boom running'); return running; }
    if (name === 'verify_run_now') { if (runNow) return runNow(args); return null; }
    return null;
  };
  const c = VR.createController({ call });
  return { c, calls, named: (n) => calls.filter((x) => x.name === n) };
}

test('controller.load asks for the last 50 receipts and the running run once each', async () => {
  const t = ctl({ receipts: [row({ sessionId: 'a' })] });
  await t.c.load();
  assert.deepEqual(t.named('verify_receipts_list').map((x) => x.args), [{ limit: 50 }]);
  assert.equal(t.named('verify_running').length, 1);
  assert.equal(t.c.viewFor('a', 'p').state, 'passed');
});

test('controller.load never throws and leaves the state empty when the calls fail', async () => {
  const t = ctl({ failList: true, failRunning: true });
  await t.c.load();
  assert.equal(t.c.viewFor('a', 'p'), null);
  const t2 = ctl({ receipts: [row({ sessionId: 'a' })], failRunning: true });
  await t2.c.load();
  assert.equal(t2.c.viewFor('a', 'p').state, 'passed');
});

test('controller.load marks the session reported by verify_running as running', async () => {
  const t = ctl({ running: { sessionId: 'a', project: 'p' } });
  await t.c.load();
  assert.deepEqual(t.c.viewFor('a', 'p'), VR.runningView());
  assert.equal(t.c.viewFor('b', 'p'), null);
});

test('controller keeps the newest receipt per session (createdMs, ties by id), however they arrive', async () => {
  const t = ctl({ receipts: [
    row({ id: 'n', sessionId: 'a', createdMs: 500, verdict: 'failed', exitCode: 1 }),
    row({ id: 'o', sessionId: 'a', createdMs: 100, verdict: 'timeout' }),
  ] });
  await t.c.load();
  assert.equal(t.c.viewFor('a', 'p').state, 'failed');
  t.c.onReceipt(row({ id: 'older', sessionId: 'a', createdMs: 200, verdict: 'timeout' }));
  assert.equal(t.c.viewFor('a', 'p').state, 'failed');
  t.c.onReceipt(row({ id: 7, sessionId: 'a', createdMs: 900, verdict: 'unavailable', excerpt: 'x' }));
  assert.equal(t.c.viewFor('a', 'p').state, 'unverified');
  t.c.onReceipt(row({ id: 8, sessionId: 'a', createdMs: 900, verdict: 'timeout' }));
  assert.equal(t.c.viewFor('a', 'p').state, 'timeout', 'same createdMs: the greater id wins');
  t.c.onReceipt(row({ id: 3, sessionId: 'a', createdMs: 900, verdict: 'failed' }));
  assert.equal(t.c.viewFor('a', 'p').state, 'timeout', 'the smaller id does not replace it');
});

test('controller.viewFor is per session: another session, or none, of the same project gets null', async () => {
  const t = ctl({ receipts: [row({ sessionId: 'a', project: 'p' })] });
  await t.c.load();
  assert.equal(t.c.viewFor('a', 'p').state, 'passed');
  assert.equal(t.c.viewFor('b', 'p'), null);
  assert.equal(t.c.viewFor('', 'p'), null);
  assert.equal(t.c.viewFor(undefined, 'p'), null);
  assert.equal(t.c.viewFor(null, null), null);
});

test('controller.onReceipt ignores unreadable rows without notifying', () => {
  const t = ctl();
  let n = 0; t.c.subscribe(() => { n++; });
  t.c.onReceipt(null); t.c.onReceipt({}); t.c.onReceipt({ id: 'x' }); t.c.onReceipt('row');
  assert.equal(n, 0);
});

test('controller state events: started shows running, finished(receipt) shows the stored receipt', async () => {
  const t = ctl({ receipts: [row({ id: 'old', sessionId: 'a', createdMs: 10, verdict: 'failed', exitCode: 1 })] });
  await t.c.load();
  t.c.onState({ phase: 'started', sessionId: 'a', project: 'p' });
  assert.deepEqual(t.c.viewFor('a', 'p'), VR.runningView(), 'running wins over the older receipt');
  assert.equal(t.c.viewFor('b', 'p'), null);
  t.c.onReceipt(row({ id: 'new', sessionId: 'a', createdMs: 20 }));
  t.c.onState({ phase: 'finished', sessionId: 'a', project: 'p', outcome: 'receipt', id: 'new' });
  assert.equal(t.c.viewFor('a', 'p').state, 'passed');
});

test('controller state events: finished skipped/aborted clears running and falls back to the last receipt or null', async () => {
  for (const outcome of ['skipped', 'aborted']) {
    const t = ctl({ receipts: [row({ sessionId: 'a', verdict: 'timeout' })] });
    await t.c.load();
    t.c.onState({ phase: 'started', sessionId: 'a', project: 'p' });
    t.c.onState({ phase: 'started', sessionId: 'z', project: 'p' });
    t.c.onState({ phase: 'finished', sessionId: 'a', project: 'p', outcome });
    assert.equal(t.c.viewFor('a', 'p').state, 'timeout', outcome);
    assert.equal(t.c.viewFor('z', 'p').state, 'running', 'another session keeps running');
    t.c.onState({ phase: 'finished', sessionId: 'z', project: 'p', outcome });
    assert.equal(t.c.viewFor('z', 'p'), null, outcome);
  }
});

test('controller state events: finished failed clears running and shows "falló antes de guardarse" until a newer receipt', async () => {
  const t = ctl({ receipts: [row({ id: 'old', sessionId: 'a', createdMs: 10, verdict: 'timeout' })] });
  await t.c.load();
  t.c.onState({ phase: 'started', sessionId: 'a', project: 'p' });
  t.c.onState({ phase: 'finished', sessionId: 'a', project: 'p', outcome: 'failed' });
  const v = t.c.viewFor('a', 'p');
  assert.equal(v.state, 'unverified');
  assert.equal(v.headline, 'Sin verificar: la verificación falló antes de guardarse');
  assert.equal(v.canForce, false);
  t.c.onReceipt(row({ id: 'fresh', sessionId: 'a', createdMs: 99 }));
  assert.equal(t.c.viewFor('a', 'p').state, 'passed');
  const none = ctl();
  none.c.onState({ phase: 'finished', sessionId: 'q', project: 'p', outcome: 'failed' });
  assert.equal(none.c.viewFor('q', 'p').headline, 'Sin verificar: la verificación falló antes de guardarse');
});

test('controller.onState ignores malformed events without notifying', () => {
  const t = ctl();
  let n = 0; t.c.subscribe(() => { n++; });
  t.c.onState(null); t.c.onState({}); t.c.onState({ phase: 'started' }); t.c.onState({ phase: 'bogus', sessionId: 'a' });
  assert.equal(n, 0);
  assert.equal(t.c.viewFor('a', 'p'), null);
});

test('controller.subscribe notifies after every change, not for ignored receipts, and unsubscribes', async () => {
  const t = ctl();
  let n = 0;
  const off = t.c.subscribe(() => { n++; });
  t.c.onReceipt(row({ id: 'r', sessionId: 'a', createdMs: 100 }));
  assert.equal(n, 1);
  t.c.onReceipt(row({ id: 'old', sessionId: 'a', createdMs: 50 }));
  assert.equal(n, 1, 'an older receipt is ignored');
  t.c.onState({ phase: 'started', sessionId: 'a', project: 'p' });
  assert.equal(n, 2);
  t.c.onState({ phase: 'finished', sessionId: 'a', project: 'p', outcome: 'skipped' });
  assert.equal(n, 3);
  off();
  t.c.onReceipt(row({ id: 'later', sessionId: 'a', createdMs: 200 }));
  assert.equal(n, 3);
});

test('controller.force calls verify_run_now with force:true and resolves ok', async () => {
  const t = ctl();
  const res = await t.c.force('a', 'claude', 'p');
  assert.deepEqual(res, { ok: true });
  assert.deepEqual(t.named('verify_run_now').map((x) => x.args), [{ sessionId: 'a', agent: 'claude', project: 'p', force: true }]);
});

test('controller.force hides the raw error behind a fixed message', async () => {
  const t = ctl({ runNow: () => { throw new Error('secret path C:\\Users\\x failed'); } });
  const res = await t.c.force('a', 'claude', 'p');
  assert.deepEqual(res, { ok: false, error: 'No se pudo ejecutar la verificación.' });
  assert.ok(!JSON.stringify(res).includes('secret'));
});

test('controller.force refuses without calling when session, agent or project is not a non-empty string', async () => {
  const t = ctl();
  for (const args of [['', 'claude', 'p'], ['a', '', 'p'], ['a', 'claude', ''], [undefined, 'claude', 'p'], ['a', null, 'p'], ['a', 'claude', 7]]) {
    const res = await t.c.force(...args);
    assert.deepEqual(res, { ok: false, error: 'No se pudo ejecutar la verificación.' }, JSON.stringify(args));
  }
  await settle();
  assert.equal(t.named('verify_run_now').length, 0);
});

test('a receipt id is a number in production: numeric ids are accepted, compared as numbers and a bad id is ignored', async () => {
  const t = ctl({ receipts: [] });
  await t.c.load();
  t.c.onReceipt(row({ id: 9, sessionId: 'n', createdMs: 100, verdict: 'failed', exitCode: 1 }));
  assert.equal(t.c.viewFor('n', 'p').state, 'failed', 'a numeric id is not dropped');
  t.c.onReceipt(row({ id: 10, sessionId: 'n', createdMs: 100, verdict: 'timeout' }));
  assert.equal(t.c.viewFor('n', 'p').state, 'timeout', '10 is after 9 (as numbers, not as text)');
  for (const bad of [NaN, Infinity, '', null, undefined, {}, []]) {
    const before = t.c.viewFor('n', 'p').state;
    t.c.onReceipt(row({ id: bad, sessionId: 'n', createdMs: 9999, verdict: 'unavailable', excerpt: 'x' }));
    assert.equal(t.c.viewFor('n', 'p').state, before, `id ${String(bad)} is ignored`);
  }
});

// ---- Gaps found by mutation ----------------------------------------------------------------------------------------
test('a test count that is not a whole non-negative number reads as unknown, never as a number of tests', () => {
  for (const bad of [2.5, -3, NaN, Infinity, 'x', {}, undefined]) {
    const v = VR.describe(row({ verdict: 'passed', testCount: bad, integrity: integ(0, 0, 0) }));
    assert.match(v.headline, /^Check ✔ \(sin recuento de tests\)/, String(bad));
  }
  assert.match(VR.describe(row({ verdict: 'passed', testCount: '12', integrity: integ() })).headline, /^12 tests ✔/, 'a numeric text counts');
  assert.match(VR.describe(row({ verdict: 'passed', testCount: 0, integrity: integ() })).headline, /^0 tests ✔/);
});

test('a passed receipt whose integrity cannot be read is never green', () => {
  for (const bad of [undefined, null, '', 'tests_touched=1', 'nope', 7, 'tests_touched=1;inputs=0;outside=0;partial=maybe;changed=0']) {
    const v = VR.describe(row({ verdict: 'passed', integrity: bad }));
    assert.equal(v.state, 'partial', String(bad));
    assert.ok(!v.headline.includes('✔'), v.headline);
  }
});

test('untrusted text: DEL becomes a space, a check mark with its variation selector is removed whole, and a non-text excerpt is empty', () => {
  const del = VR.describe(row({ verdict: 'unavailable', excerpt: 'a\u007fb' }));
  assert.equal(del.headline, 'Sin verificar: a b');
  const glyph = VR.describe(row({ verdict: 'unavailable', excerpt: 'listo \u2714\ufe0f ya' }));
  assert.equal(glyph.headline, 'Sin verificar: listo  ya');
  assert.ok(!glyph.headline.includes('\ufe0f'));
  for (const odd of [123, { a: 1 }, ['x'], true]) {
    assert.equal(VR.describe(row({ verdict: 'unavailable', excerpt: odd })).headline, 'Sin verificar: motivo desconocido', JSON.stringify(odd));
  }
});

test('a decimal exit code is cut to its whole part and a non-finite one is unknown', () => {
  assert.equal(VR.describe(row({ verdict: 'failed', exitCode: 2.9 })).headline, 'La verificación falló (exit 2)');
  assert.equal(VR.describe(row({ verdict: 'failed', exitCode: NaN })).headline, 'La verificación falló (exit ?)');
  assert.equal(VR.describe(row({ verdict: 'failed', exitCode: -1 })).headline, 'La verificación falló (exit -1)');
});

test('a not-run receipt without a reason says the reason is unknown', () => {
  assert.equal(VR.describe(row({ verdict: 'not_run', excerpt: '' })).headline, 'No ejecutado: motivo desconocido');
});

test('a receipt is about a session and needs a time: without either it is ignored', async () => {
  const t = ctl({ receipts: [] });
  await t.c.load();
  let notified = 0;
  t.c.subscribe(() => { notified += 1; });
  t.c.onReceipt(row({ sessionId: undefined }));
  t.c.onReceipt(row({ sessionId: '' }));
  t.c.onReceipt(row({ sessionId: 'z', createdMs: undefined }));
  t.c.onReceipt(row({ sessionId: 'z', createdMs: 'soon' }));
  assert.equal(t.c.viewFor('z', 'p'), null);
  assert.equal(notified, 0);
});

test('load tells the subscribers when it found something, and not when it found nothing', async () => {
  const some = ctl({ receipts: [row({ sessionId: 'a' })] });
  let seen = 0;
  some.c.subscribe(() => { seen += 1; });
  await some.c.load();
  assert.equal(seen, 1);
  const none = ctl({ receipts: [] });
  none.c.subscribe(() => { seen += 10; });
  await none.c.load();
  assert.equal(seen, 1, 'nothing found, nobody told');
  const running = ctl({ receipts: [], running: { sessionId: 's', project: 'C:\p' } });
  running.c.subscribe(() => { seen += 100; });
  await running.c.load();
  assert.equal(seen, 101, 'a running check counts as something found');
});

test('a started check clears an old "failed before saving" notice for good', async () => {
  const t = ctl({ receipts: [] });
  await t.c.load();
  t.c.onState({ phase: 'started', sessionId: 's', project: 'p' });
  t.c.onState({ phase: 'finished', sessionId: 's', project: 'p', outcome: 'failed' });
  assert.match(t.c.viewFor('s', 'p').headline, /falló antes de guardarse/);
  t.c.onState({ phase: 'started', sessionId: 's', project: 'p' });
  t.c.onState({ phase: 'finished', sessionId: 's', project: 'p', outcome: 'skipped' });
  assert.equal(t.c.viewFor('s', 'p'), null, 'the old notice does not come back after a later run that was skipped');
});

test('the view handed out is a copy: changing it changes nothing stored', async () => {
  const t = ctl({ receipts: [row({ sessionId: 'a', verdict: 'failed', exitCode: 1 })] });
  await t.c.load();
  const first = t.c.viewFor('a', 'p');
  first.headline = 'otra cosa';
  first.state = 'passed';
  assert.equal(t.c.viewFor('a', 'p').state, 'failed');
  assert.match(t.c.viewFor('a', 'p').headline, /falló/);
});

test('a subscriber that throws does not stop the others', async () => {
  const t = ctl({ receipts: [] });
  await t.c.load();
  let reached = 0;
  t.c.subscribe(() => { throw new Error('boom'); });
  t.c.subscribe(() => { reached += 1; });
  t.c.onReceipt(row({ sessionId: 'q' }));
  assert.equal(reached, 1);
  t.c.onState({ phase: 'started', sessionId: 'q', project: 'p' });
  assert.equal(reached, 2);
});

// ---- Findings of the independent check of P2-7 ---------------------------------------------------------------------
const work = (kind, sessionId, ts, extra = {}) => ({ kind, sessionId, ts, ...extra });

test('a receipt stops reading as the verdict once its session works again, and a newer receipt brings it back', async () => {
  const t = ctl({ receipts: [row({ id: 5, sessionId: 'a', createdMs: 1000, verdict: 'passed', testCount: 5, integrity: integ(0, 0, 0) })] });
  await t.c.load();
  assert.equal(t.c.viewFor('a', 'p').state, 'passed');
  let changes = 0;
  t.c.subscribe(() => { changes += 1; });
  // none of these is the session going back to work after that receipt
  for (const e of [
    work('message', 'a', 5000), work('tool.end', 'a', 5000), work('turn.end', 'a', 5000), work('session.end', 'a', 5000), work('model.call', 'a', 5000),
    work('prompt', 'a', 1000), work('tool.start', 'a', 900),
    work('tool.start', 'a', 5000, { parentSessionId: 'main' }), work('tool.start', 'a', 5000, { actorId: 'sub-1' }), work('tool.start', 'a', 5000, { actor: 'Explore' }),
    work('prompt', 'other', 5000), null, 7, 'x', { kind: 'prompt' }, { kind: 'prompt', sessionId: 'a', ts: 'late' },
  ]) t.c.onActivity(e);
  assert.equal(t.c.viewFor('a', 'p').state, 'passed', 'still the verdict');
  assert.equal(changes, 0, 'and nobody was told for nothing');
  t.c.onActivity(work('tool.start', 'a', 1001));
  const stale = t.c.viewFor('a', 'p');
  assert.equal(stale.state, 'stale');
  assert.equal(stale.glyph, '◌');
  assert.match(stale.headline, /^Turno anterior: 5 tests · 0 archivos de test tocados/);
  assert.ok(!stale.headline.includes('✔') && !stale.glyph.includes('✔'), 'an old pass is never green');
  assert.equal(stale.canForce, false);
  assert.equal(changes, 1);
  t.c.onActivity(work('prompt', 'a', 9000));
  assert.equal(changes, 1, 'already old: nobody is told again');
  t.c.onReceipt(row({ id: 6, sessionId: 'a', createdMs: 20000, verdict: 'failed', exitCode: 2 }));
  assert.equal(t.c.viewFor('a', 'p').state, 'failed', 'a receipt made after the work is current');
});

test('each resuming kind makes the receipt old, however the work arrived relative to the receipt', async () => {
  for (const kind of ['prompt', 'tool.start', 'subagent.start', 'permission.request']) {
    const t = ctl({ receipts: [] });
    t.c.onActivity(work(kind, 's', 5000)); // the work is known before the receipt is
    t.c.onReceipt(row({ id: 1, sessionId: 's', createdMs: 4000, verdict: 'passed', integrity: integ() }));
    assert.equal(t.c.viewFor('s', 'p').state, 'stale', kind);
    t.c.onReceipt(row({ id: 2, sessionId: 's', createdMs: 6000, verdict: 'passed', integrity: integ() }));
    assert.equal(t.c.viewFor('s', 'p').state, 'passed', `${kind}: a receipt after the work is current`);
  }
});

test('an old receipt that was not green stays what it was, only marked as from an earlier turn', async () => {
  const t = ctl({ receipts: [row({ id: 3, sessionId: 'f', createdMs: 100, verdict: 'failed', exitCode: 4 })] });
  await t.c.load();
  t.c.onActivity(work('prompt', 'f', 200));
  const v = t.c.viewFor('f', 'p');
  assert.equal(v.state, 'stale');
  assert.equal(v.headline, 'Turno anterior: La verificación falló (exit 4)');
  assert.equal(t.c.viewFor('nobody', 'p'), null);
});

test('the running view wins over an old receipt and the memory of work is bounded', async () => {
  const t = ctl({ receipts: [row({ id: 1, sessionId: 'r', createdMs: 100, verdict: 'passed', integrity: integ() })] });
  await t.c.load();
  t.c.onActivity(work('prompt', 'r', 200));
  t.c.onState({ phase: 'started', sessionId: 'r', project: 'p' });
  assert.equal(t.c.viewFor('r', 'p').state, 'running');
  for (let i = 0; i < 2000; i++) t.c.onActivity(work('prompt', `s${i}`, 300));
  t.c.onReceipt(row({ id: 9, sessionId: 's0', createdMs: 100, verdict: 'passed', integrity: integ() }));
  assert.ok(['passed', 'stale'].includes(t.c.viewFor('s0', 'p').state), 'forgetting the oldest work only ever errs towards green for very old sessions, never throws');
});

test('a check that finished while load() was still asking is not left running', async () => {
  let release;
  const gate = new Promise((r) => { release = r; });
  const call = async (name) => (name === 'verify_receipts_list' ? [] : name === 'verify_running' ? gate.then(() => ({ sessionId: 's', project: 'p' })) : null);
  const c = VR.createController({ call });
  const loading = c.load();
  await settle();
  c.onState({ phase: 'started', sessionId: 's', project: 'p' });
  c.onState({ phase: 'finished', sessionId: 's', project: 'p', outcome: 'skipped' });
  release();
  await loading;
  assert.equal(c.viewFor('s', 'p'), null, 'the finished event is newer than the answer of load');
  const other = VR.createController({ call: async (name) => (name === 'verify_running' ? { sessionId: 'z', project: 'p' } : []) });
  await other.load();
  assert.equal(other.viewFor('z', 'p').state, 'running', 'without a later event the running check is shown');
});

test('events that arrive out of order never make an old receipt look current again', async () => {
  const t = ctl({ receipts: [row({ id: 1, sessionId: 'o', createdMs: 1000, verdict: 'passed', integrity: integ() })] });
  await t.c.load();
  t.c.onActivity(work('tool.start', 'o', 3000));
  assert.equal(t.c.viewFor('o', 'p').state, 'stale');
  t.c.onActivity(work('prompt', 'o', 1500)); // an older event, delivered late
  t.c.onActivity(work('prompt', 'o', 500));
  assert.equal(t.c.viewFor('o', 'p').state, 'stale');
});

test('an earlier-turn view keeps what the receipt said (the reason) and never offers to run again', async () => {
  const t = ctl({ receipts: [
    row({ id: 1, sessionId: 'f', createdMs: 100, verdict: 'failed', exitCode: 2, excerpt: 'assertion failed in a.test.js' }),
    row({ id: 2, sessionId: 'n', createdMs: 100, verdict: 'not_run', exitCode: null, integrity: '', testCount: null, excerpt: 'entradas de verificación modificadas: build.rs' }),
  ] });
  await t.c.load();
  assert.equal(t.c.viewFor('n', 'p').canForce, true, 'current: the user can force it');
  t.c.onActivity(work('prompt', 'f', 200));
  t.c.onActivity(work('prompt', 'n', 200));
  assert.equal(t.c.viewFor('f', 'p').detail, 'assertion failed in a.test.js');
  const old = t.c.viewFor('n', 'p');
  assert.equal(old.state, 'stale');
  assert.equal(old.canForce, false, 'the receipt is about a turn that is over: forcing it would verify the wrong thing');
  assert.match(old.headline, /^Turno anterior: No ejecutado: entradas de verificación modificadas: build\.rs$/);
});
