const { test } = require('node:test');
const assert = require('node:assert/strict');
const Away = require('./away-summary.js');

// Minimal DOM: textContent only. innerHTML is a trap, because what the machine says is untrusted.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.className = '';
    this.hidden = false; this.type = '';
  }
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.children.push(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n); }
  replaceChildren(...nodes) { this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  all() { return [this, ...this.children.flatMap((n) => n.all())]; }
  findAll(cls) { return this.all().filter((n) => n.className.split(' ').includes(cls)); }
}
const el = (tag, cls, text) => { const n = new Node(tag); n.className = cls || ''; if (text != null) n.textContent = text; return n; };
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };

const NOW = 1_700_000_000_000;
const MIN = 60_000;
const row = (extra = {}) => ({
  id: 'r1', kind: 'blocked', ts: NOW - 5 * MIN, agent: 'claude', folder: 'alpha', subject: '', count: null,
  files: null, turns: null, resolved: false, fromStorage: false, ...extra,
});
const answer = (extra = {}) => ({
  since: NOW - 3_600_000, now: NOW, firstRun: false, observed: true, partial: false, observedFrom: 0, rows: [], more: 0, notObserved: [], ...extra,
});

function start({ get = () => answer(), seen = () => null } = {}) {
  const calls = [];
  const timers = [];
  const call = async (name, args) => {
    calls.push(name);
    if (name === 'away_summary_get') return get(args);
    if (name === 'away_seen') return seen(args);
    return null;
  };
  const setTimer = (fn, ms) => { timers.push({ fn, ms, live: true }); return timers.length - 1; };
  const clearTimer = (id) => { if (timers[id]) timers[id].live = false; };
  const away = Away.create({ el, call, setTimer, clearTimer });
  const fire = (i = timers.length - 1) => { if (timers[i] && timers[i].live) { timers[i].live = false; timers[i].fn(); } };
  return {
    away, node: away.node, calls, timers, fire,
    seen: () => calls.filter((c) => c === 'away_seen').length,
    heads: () => away.node.findAll('away-head').map((n) => n.textContent),
    evidence: () => away.node.findAll('away-evidence').map((n) => n.textContent),
    lines: () => away.node.findAll('away-line').map((n) => n.textContent),
    async show() { await away.refresh(); await settle(); },
  };
}
const one = async (r, extra = {}) => { const t = start({ get: () => answer({ rows: [r], ...extra }) }); await t.show(); return t; };

test('the panel root announces politely and carries the title', () => {
  const t = start();
  assert.equal(t.node.attrs['aria-live'], 'polite');
  assert.equal(Away.TITLE, 'Mientras no estabas');
  assert.equal(t.node.findAll('away-title')[0].textContent, 'Mientras no estabas');
});

test('rows keep their order and at most five are drawn, with «+N más» for the rest', async () => {
  const rows = ['a', 'b', 'c', 'd', 'e'].map((f) => row({ id: f, folder: f }));
  const t = start({ get: () => answer({ rows, more: 3 }) });
  await t.show();
  assert.deepEqual(t.heads(), rows.map((r) => `Claude Code · ${r.folder}: esperaba tu permiso`));
  assert.deepEqual(t.lines(), ['+3 más']);
  assert.equal(t.node.hidden, false);
});

test('more than five rows from Rust are capped on screen and counted in «+N más»', async () => {
  const rows = Array.from({ length: 7 }, (_, i) => row({ id: `x${i}`, folder: `f${i}` }));
  const t = start({ get: () => answer({ rows, more: 1 }) });
  await t.show();
  assert.equal(t.heads().length, 5);
  assert.deepEqual(t.lines(), ['+3 más']);
});

test('no «+N más» line when more is 0', async () => {
  const t = await one(row());
  assert.deepEqual(t.lines(), []);
});

test('red loop: needs attention, with the failure count when positive', async () => {
  let t = await one(row({ kind: 'red', id: 'loop:1', count: 4 }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: necesita atención: bucle de errores (4 fallos seguidos)']);
  t = await one(row({ kind: 'red', id: 'loop:1', count: null }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: necesita atención: bucle de errores']);
  t = await one(row({ kind: 'red', id: 'loop:1', count: 0 }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: necesita atención: bucle de errores']);
});

test('red quota: id starting with quota: says the quota is nearly gone', async () => {
  const t = await one(row({ kind: 'red', id: 'quota:codex', agent: 'codex', folder: '' }));
  assert.deepEqual(t.heads(), ['Codex: cuota casi agotada']);
});

test('blocked: waited for the user\'s permission', async () => {
  const t = await one(row({ kind: 'blocked' }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: esperaba tu permiso']);
});

test('finished: ended without verification; from storage it is a closed session', async () => {
  let t = await one(row({ kind: 'finished' }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: terminó · sin verificar']);
  t = await one(row({ kind: 'finished', fromStorage: true }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: sesión cerrada']);
});

test('resolved rows end their head with « (ya resuelto)»', async () => {
  const t = await one(row({ resolved: true }));
  assert.deepEqual(t.heads(), ['Claude Code · alpha: esperaba tu permiso (ya resuelto)']);
});

test('agent labels, and «Agente» for anything unknown or not a string', async () => {
  const labels = { claude: 'Claude Code', codex: 'Codex', opencode: 'OpenCode', agy: 'Antigravity', deepseek: 'DeepSeek', other: 'Agente', constructor: 'Agente' };
  for (const [agent, label] of Object.entries(labels)) {
    const t = await one(row({ agent, folder: '' }));
    assert.deepEqual(t.heads(), [`${label}: esperaba tu permiso`], agent);
  }
  const t = await one(row({ agent: 7, folder: '' }));
  assert.deepEqual(t.heads(), ['Agente: esperaba tu permiso']);
});

test('an empty folder leaves no « · » in the head', async () => {
  const t = await one(row({ folder: '' }));
  assert.deepEqual(t.heads(), ['Claude Code: esperaba tu permiso']);
});

test('evidence: subject, files (0, 1, n), turns (1, n) and time, joined with « · »', async () => {
  let t = await one(row({ subject: 'arreglar login', files: 3, turns: 7 }));
  assert.deepEqual(t.evidence(), ['arreglar login · 3 archivos modificados · 7 turnos · hace 5 min']);
  t = await one(row({ files: 1, turns: 1 }));
  assert.deepEqual(t.evidence(), ['1 archivo modificado · 1 turno · hace 5 min']);
  t = await one(row({ files: 0 }));
  assert.deepEqual(t.evidence(), ['0 archivos modificados · hace 5 min']);
  t = await one(row({ files: null, turns: null }));
  assert.deepEqual(t.evidence(), ['hace 5 min']);
});

test('time units and boundaries are computed from the summary clock', () => {
  const at = (ms) => Away.ago(NOW, NOW - ms);
  assert.equal(at(59_000), 'hace un momento');
  assert.equal(at(60_000), 'hace 1 min');
  assert.equal(at(59 * MIN), 'hace 59 min');
  assert.equal(at(60 * MIN), 'hace 1 h');
  assert.equal(at(23 * 60 * MIN), 'hace 23 h');
  assert.equal(at(24 * 60 * MIN), 'hace 1 d');
  assert.equal(at(3 * 24 * 60 * MIN), 'hace 3 d');
  assert.equal(at(-5 * MIN), 'hace un momento');
});

test('the time shown ignores the browser clock', async () => {
  const real = Date.now;
  Date.now = () => NOW + 10 * 24 * 60 * MIN;
  try {
    const t = await one(row({ ts: NOW - 59_000 }));
    assert.deepEqual(t.evidence(), ['hace un momento']);
  } finally { Date.now = real; }
});

test('first run draws nothing and hides the panel', async () => {
  const t = start({ get: () => answer({ firstRun: true, observed: true }) });
  await t.show();
  assert.equal(t.node.hidden, true);
  assert.equal(t.node.textContent.includes('Sin novedades'), false);
});

test('observed and not partial with no rows says «Sin novedades.»', async () => {
  const t = start();
  await t.show();
  assert.equal(t.node.hidden, false);
  assert.deepEqual(t.lines(), ['Sin novedades.']);
});

test('partial with no rows says it only watched since Aether started', async () => {
  const t = start({ get: () => answer({ partial: true }) });
  await t.show();
  assert.equal(t.node.hidden, false);
  assert.deepEqual(t.lines(), ['Sin novedades desde que arrancó Aether; antes no estaba vigilando.']);
  const u = start({ get: () => answer({ partial: true, observed: false }) });
  await u.show();
  assert.deepEqual(u.lines(), ['Sin novedades desde que arrancó Aether; antes no estaba vigilando.']);
});

test('not observed and not partial with no rows hides the panel and never says «Sin novedades» or «0»', async () => {
  const t = start({ get: () => answer({ observed: false, partial: false }) });
  await t.show();
  assert.equal(t.node.hidden, true);
  assert.equal(t.node.textContent.includes('Sin novedades'), false);
  assert.equal(t.node.textContent.includes('0'), false);
});

test('a hidden panel is shown again when a later answer has something to say', async () => {
  let a = answer({ firstRun: true });
  const t = start({ get: () => a });
  await t.show();
  assert.equal(t.node.hidden, true);
  a = answer({ rows: [row()] });
  await t.show();
  assert.equal(t.node.hidden, false);
});

test('partial with rows adds the note line', async () => {
  const t = await one(row(), { partial: true });
  assert.deepEqual(t.lines(), ['Solo lo visto desde que arrancó Aether, más las sesiones cerradas que quedaron guardadas.']);
});

test('not partial with rows has no note', async () => {
  const t = await one(row());
  assert.deepEqual(t.lines(), []);
});

test('«No observado» lists 1, 2 and 3 agents and skips entries without agents', async () => {
  const t = start({
    get: () => answer({
      notObserved: [
        { what: 'blocked', agents: ['Codex', 'OpenCode', 'Antigravity'] },
        { what: 'loops', agents: ['Codex', 'OpenCode'] },
        { what: 'quota', agents: ['OpenCode'] },
        { what: 'quota', agents: [] },
      ],
    }),
  });
  await t.show();
  assert.deepEqual(t.lines(), ['Sin novedades.', 'No observado: bloqueos de Codex, OpenCode y Antigravity; bucles de Codex y OpenCode; cuota de OpenCode.']);
});

test('«No observado» draws nothing when every entry is empty or unknown', async () => {
  const t = start({ get: () => answer({ notObserved: [{ what: 'quota', agents: [] }, { what: 'weird', agents: ['X'] }, null, 'x'] }) });
  await t.show();
  assert.deepEqual(t.lines(), ['Sin novedades.']);
});

test('XSS: markup in subject and folder is shown literally and innerHTML is never used', async () => {
  const t = await one(row({ subject: '<b>x</b>', folder: '<b>x</b>' }));
  assert.deepEqual(t.heads(), ['Claude Code · <b>x</b>: esperaba tu permiso']);
  assert.ok(t.evidence()[0].startsWith('<b>x</b> · '));
});

test('malformed answers draw nothing odd and never throw', async () => {
  for (const bad of [null, undefined, 'x', 42, [], {}, { rows: 'x' }, { rows: [null, 3, 'a', {}, { kind: 'nope' }], notObserved: 'x' }]) {
    const t = start({ get: () => bad });
    await t.show();
    assert.deepEqual(t.heads(), [], JSON.stringify(bad));
    assert.equal(t.node.textContent.includes('undefined'), false);
  }
});

test('malformed fields inside a valid row are ignored, not drawn', async () => {
  const t = await one(row({ folder: 5, subject: {}, count: 'x', files: -1, turns: NaN, ts: 'x', id: 9, kind: 'red' }));
  assert.deepEqual(t.heads(), ['Claude Code: necesita atención: bucle de errores']);
  assert.deepEqual(t.evidence(), []);
});

test('junk rows are skipped and good ones kept', async () => {
  const t = start({ get: () => answer({ rows: [null, row({ id: 'ok', folder: 'good' }), { kind: 'x' }] }) });
  await t.show();
  assert.deepEqual(t.heads(), ['Claude Code · good: esperaba tu permiso']);
});

test('a failed call shows one fixed sentence and never the raw error', async () => {
  const t = start({ get: () => { throw new Error('C:\\secret sk-live-SECRET123'); } });
  await t.show();
  assert.equal(t.node.hidden, false);
  assert.deepEqual(t.lines(), ['No se pudo leer el resumen.']);
  assert.equal(t.node.textContent.includes('secret'), false);
  assert.equal(t.node.textContent.includes('SECRET123'), false);
});

test('a rejected promise (not a throw) is handled the same way', async () => {
  const calls = [];
  const call = (name) => { calls.push(name); return name === 'away_summary_get' ? Promise.reject('C:\\secret sk-live-SECRET123') : null; };
  const away = Away.create({ el, call });
  await away.refresh(); await settle();
  assert.equal(away.node.textContent.includes('SECRET123'), false);
  assert.equal(away.node.textContent.includes('No se pudo leer el resumen.'), true);
});

test('a slower older refresh loses to a newer one', async () => {
  const gates = [];
  const call = (name) => (name === 'away_summary_get' ? new Promise((res) => gates.push(res)) : null);
  const away = Away.create({ el, call });
  const first = away.refresh();
  const second = away.refresh();
  gates[1](answer({ rows: [row({ folder: 'new' })] }));
  await second;
  gates[0](answer({ rows: [row({ folder: 'old' })] }));
  await first; await settle();
  const heads = away.node.findAll('away-head').map((n) => n.textContent);
  assert.deepEqual(heads, ['Claude Code · new: esperaba tu permiso']);
});

test('becoming visible refreshes and starts a 3 s timer; away_seen only after it fires, exactly once', async () => {
  const t = start();
  t.away.onVisibility(true);
  await settle();
  assert.equal(t.calls.filter((c) => c === 'away_summary_get').length, 1);
  assert.equal(t.timers.length, 1);
  assert.equal(t.timers[0].ms, 3000);
  assert.equal(t.seen(), 0);
  t.fire();
  assert.equal(t.seen(), 1);
  t.fire();
  assert.equal(t.seen(), 1);
});

test('the timer firing does not hide the panel', async () => {
  const t = start({ get: () => answer({ rows: [row()] }) });
  t.away.onVisibility(true);
  await settle();
  t.fire();
  assert.equal(t.node.hidden, false);
});

test('hiding the window cancels the timer so away_seen is never sent', async () => {
  const t = start();
  t.away.onVisibility(true);
  await settle();
  t.away.onVisibility(false);
  assert.equal(t.timers[0].live, false);
  t.fire(0);
  assert.equal(t.seen(), 0);
});

test('a repeated visible does not restart the timer or refresh again', async () => {
  const t = start();
  t.away.onVisibility(true);
  t.away.onVisibility(true);
  await settle();
  assert.equal(t.timers.length, 1);
  assert.equal(t.calls.filter((c) => c === 'away_summary_get').length, 1);
});

test('showing the window again after hiding starts a fresh refresh and timer', async () => {
  const t = start();
  t.away.onVisibility(true);
  t.away.onVisibility(false);
  t.away.onVisibility(true);
  await settle();
  assert.equal(t.timers.length, 2);
  assert.equal(t.calls.filter((c) => c === 'away_summary_get').length, 2);
  t.fire(0);
  assert.equal(t.seen(), 0);
  t.fire(1);
  assert.equal(t.seen(), 1);
});

test('«Entendido» hides the panel and calls away_seen once', async () => {
  const t = start({ get: () => answer({ rows: [row()] }) });
  await t.show();
  const ok = t.node.findAll('away-ok')[0];
  assert.equal(ok.textContent, 'Entendido');
  ok.handlers.click[0]();
  assert.equal(t.node.hidden, true);
  assert.equal(t.seen(), 1);
});

test('«Entendido» followed by the 3 s timer still sends away_seen only once', async () => {
  const t = start({ get: () => answer({ rows: [row()] }) });
  t.away.onVisibility(true);
  await settle();
  t.away.dismiss();
  t.fire(0);
  assert.equal(t.seen(), 1);
});

test('a failing away_seen is swallowed', async () => {
  const t = start({ seen: () => { throw new Error('C:\\secret'); } });
  t.away.onVisibility(true);
  await settle();
  t.fire();
  await settle();
  assert.equal(t.node.textContent.includes('secret'), false);
});

test('zero turns is «0 turnos», not a singular', async () => {
  const t = await one(row({ kind: 'finished', files: 0, turns: 0 }));
  assert.deepEqual(t.evidence(), ['0 archivos modificados · 0 turnos · hace 5 min']);
  const u = await one(row({ kind: 'finished', files: 2, turns: 2 }));
  assert.deepEqual(u.evidence(), ['2 archivos modificados · 2 turnos · hace 5 min']);
});

test('a slower older failure never replaces a newer good answer', async () => {
  const gates = [];
  const call = (name) => (name === 'away_summary_get' ? new Promise((res, rej) => gates.push({ res, rej })) : null);
  const away = Away.create({ el, call });
  const first = away.refresh();
  const second = away.refresh();
  gates[1].res(answer({ rows: [row({ folder: 'new' })] }));
  await second;
  gates[0].rej('late failure');
  await first; await settle();
  assert.deepEqual(away.node.findAll('away-head').map((n) => n.textContent), ['Claude Code · new: esperaba tu permiso']);
  assert.equal(away.node.textContent.includes('No se pudo leer el resumen.'), false);
});

test('the timer and «Entendido» together still tell rust only once for the same look', async () => {
  const t = start({ get: () => answer({ rows: [row()] }) });
  t.away.onVisibility(true);
  await settle();
  t.fire();
  assert.equal(t.seen(), 1);
  t.away.dismiss();
  assert.equal(t.seen(), 1, 'dismissing after the timer does not repeat it');
  const u = start({ get: () => answer({ rows: [row()] }) });
  u.away.onVisibility(true);
  await settle();
  u.away.dismiss();
  u.fire();
  assert.equal(u.seen(), 1, 'the timer after dismissing does not repeat it either');
});

const SECRET = 'C:\\secret sk-live-SECRET123';
function startMark({ mark = () => ({ counted: true, total: 1 }), rows = [row()] } = {}) {
  const calls = [];
  const state = { mark };
  const call = async (name, args) => {
    calls.push({ name, args });
    if (name === 'away_summary_get') return answer({ rows });
    if (name === 'ledger_mark') return state.mark(args);
    return null;
  };
  const away = Away.create({ el, call });
  return {
    away, node: away.node, calls, state,
    marks: () => calls.filter((c) => c.name === 'ledger_mark'),
    btns: () => away.node.findAll('away-useful'),
    statuses: () => away.node.findAll('away-useful-status'),
    async show() { await away.refresh(); await settle(); },
    press(i = 0) { for (const fn of this.btns()[i].handlers.click || []) fn(); },
    async click(i = 0) { this.press(i); await settle(); },
  };
}

test('mark: every drawn row has a «Me sirvió» button with the exact aria-label of its head', async () => {
  const t = startMark({ rows: [row({ id: 'a', folder: 'a' }), row({ id: 'b', kind: 'red', folder: 'b', count: 3 })] });
  await t.show();
  assert.equal(t.btns().length, 2);
  const heads = t.node.findAll('away-head').map((n) => n.textContent);
  t.btns().forEach((b, i) => {
    assert.equal(b.tag, 'button');
    assert.equal(b.type, 'button');
    assert.equal(b.textContent, 'Me sirvió');
    assert.equal(b.attrs['aria-label'], `Me sirvió: ${heads[i]}`);
  });
  assert.equal(t.btns()[0].attrs['aria-label'], 'Me sirvió: Claude Code · a: esperaba tu permiso');
  assert.equal(t.statuses()[0].attrs['aria-live'], 'polite');
});

test('mark: one click calls ledger_mark once with the row kind and id', async () => {
  const t = startMark({ rows: [row({ id: 'quota:claude:5h:99', kind: 'red' })] });
  await t.show();
  await t.click();
  assert.deepEqual(t.marks().map((c) => c.args), [{ kind: 'red', reference: 'quota:claude:5h:99' }]);
});

test('mark: a second click while the first is pending does not call again, and the button is disabled meanwhile', async () => {
  const gates = [];
  const t = startMark({ mark: () => new Promise((res) => gates.push(res)) });
  await t.show();
  t.press();
  t.press();
  await settle();
  assert.equal(t.marks().length, 1);
  assert.equal(t.btns()[0].disabled, true);
  gates[0]({ counted: true, total: 1 });
  await settle();
  assert.equal(t.marks().length, 1);
});

test('mark: success stays disabled and reads «Anotado», whether it counted or not', async () => {
  for (const counted of [true, false]) {
    const t = startMark({ mark: () => ({ counted, total: 4 }) });
    await t.show();
    await t.click();
    assert.equal(t.btns()[0].disabled, true, String(counted));
    assert.equal(t.btns()[0].textContent, 'Anotado', String(counted));
    await t.click();
    assert.equal(t.marks().length, 1, 'a marked row is not marked again');
  }
});

test('mark: a rejection enables the button again with the fixed sentence and never the raw error; a later success clears it', async () => {
  const t = startMark({ mark: () => { throw new Error(SECRET); } });
  await t.show();
  await t.click();
  assert.equal(t.btns()[0].disabled, false);
  assert.equal(t.btns()[0].textContent, 'Me sirvió');
  assert.equal(t.statuses()[0].textContent, 'No se pudo anotar.');
  assert.equal(t.node.textContent.includes('SECRET123'), false);
  assert.equal(t.node.textContent.includes('secret'), false);
  t.state.mark = () => ({ counted: true, total: 1 });
  await t.click();
  assert.equal(t.marks().length, 2);
  assert.equal(t.statuses()[0].textContent, '');
  assert.equal(t.btns()[0].textContent, 'Anotado');
});

test('mark: the row stays visible and away_seen is never called by a mark', async () => {
  const t = startMark();
  await t.show();
  await t.click();
  assert.equal(t.node.hidden, false);
  assert.equal(t.node.findAll('away-head').length, 1);
  assert.equal(t.calls.filter((c) => c.name === 'away_seen').length, 0);
});

test('mark: a row with an empty id gets no button', async () => {
  const t = startMark({ rows: [row({ id: '' }), row({ id: 'ok', folder: 'b' })] });
  await t.show();
  assert.equal(t.node.findAll('away-head').length, 2);
  assert.equal(t.btns().length, 1);
  assert.equal(t.btns()[0].attrs['aria-label'], 'Me sirvió: Claude Code · b: esperaba tu permiso');
});

test('mark: a new draw resets the buttons', async () => {
  const t = startMark();
  await t.show();
  await t.click();
  assert.equal(t.btns()[0].textContent, 'Anotado');
  await t.show();
  assert.equal(t.btns().length, 1);
  assert.equal(t.btns()[0].textContent, 'Me sirvió');
  assert.equal(!!t.btns()[0].disabled, false);
  assert.equal(t.statuses()[0].textContent, '');
});

test('mark: each row sends its own kind, blocked and finished included, not a fixed one', async () => {
  const t = startMark({ rows: [row({ id: 'b1', kind: 'blocked' }), row({ id: 'f1', kind: 'finished' }), row({ id: 'r1', kind: 'red' })] });
  await t.show();
  await t.click(0); await t.click(1); await t.click(2);
  assert.deepEqual(t.marks().map((c) => c.args), [
    { kind: 'blocked', reference: 'b1' }, { kind: 'finished', reference: 'f1' }, { kind: 'red', reference: 'r1' },
  ]);
});
