const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const { startApp, ev } = require('./app-harness.cjs');

// The badge tells whether the events on screen are backed by an observer (client mode) or by no capture owner at all.
const NOW = 1_700_000_000_000;
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
const text = (n) => (n.text || '') + (n.children || []).map(text).join('');
const mirror = (extra = {}) => ({ status: 'live', atMs: NOW, gapCause: null, endedReason: null, lastOkAtMs: NOW - 1000, consecutiveFailures: 0, eventsApplied: 3, omitted: 0, retentionLosses: 0, epochResets: 0, ...extra });
const client = (m = {}, extra = {}) => ({ mode: 'client', mirror: mirror(m), usageMergeRunning: true, observer: { captureEnabled: true, writeFailures: 0 }, ...extra });
const OWNER = { mode: 'owner', mirror: null, usageMergeRunning: null, observer: null };
const UNGUARDED = { mode: 'unguarded', mirror: null, usageMergeRunning: null, observer: null };
const boot = (view, extra = {}) => startApp({ now: NOW, commands: { observer_status: () => view }, ...extra });
const badge = (app) => app.ids['observer-status'];
const title = (app) => badge(app).attrs.title || '';
const polls = (app) => app.calls.filter(([n]) => n === 'observer_status').length;

test('owner mode shows no badge; unguarded says there is no capture owner', async () => {
  const owner = await boot(OWNER); await settle();
  assert.equal(badge(owner).hidden, true);
  assert.equal(polls(owner), 1, 'asked once at startup');
  const open = await boot(UNGUARDED); await settle();
  assert.equal(badge(open).hidden, false);
  assert.equal(text(badge(open)), 'Captura sin propietario');
});

test('every client status word has its copy', async () => {
  const copy = { live: 'Observador conectado', gap: 'Historial incompleto', busy: 'Observador ocupado', unavailable: 'Sin observador', rejected: 'Conexión rechazada', disconnected: 'Conexión perdida', observerError: 'Error del observador', notConnected: 'Conectando…' };
  for (const [status, expected] of Object.entries(copy)) {
    const app = await boot(client({ status, lastOkAtMs: NOW - 1000 })); await settle();
    assert.equal(badge(app).hidden, false, status);
    assert.equal(text(badge(app)), expected, status);
  }
});

test('an ended mirror wins over its last status', async () => {
  for (const [endedReason, expected] of [['stopped', 'Observación detenida'], ['panicked', 'Observación caída']]) {
    const app = await boot(client({ status: 'live', endedReason })); await settle();
    assert.equal(text(badge(app)), expected);
  }
});

test('words the UI does not know read as unknown and are never echoed', async () => {
  const raw = 'C:\\secret\\<b>weird</b>';
  for (const view of [client({ status: raw }), client({ endedReason: raw }), { ...OWNER, mode: raw }]) {
    const app = await boot(view); await settle();
    const shown = text(badge(app)) + '|' + title(app);
    assert.ok(!shown.includes('secret') && !shown.includes('weird'), shown);
    assert.equal(text(badge(app)), 'Estado desconocido');
  }
  const cause = await boot(client({ status: 'gap', gapCause: raw })); await settle();
  assert.equal(text(badge(cause)), 'Historial incompleto');
  assert.ok(!(text(badge(cause)) + title(cause)).includes('secret'));
});

test('a link not confirmed for more than 15 s is not called connected', async () => {
  const stale = await boot(client({ lastOkAtMs: NOW - 20_000 })); await settle();
  assert.equal(text(badge(stale)), 'Sin confirmar');
  assert.match(title(stale), /ltima observaci.n hace 20 s/);
  assert.match(title(stale), /Datos del observador posiblemente desactualizados/);
  const fresh = await boot(client({ lastOkAtMs: NOW - 2_000 })); await settle();
  assert.equal(text(badge(fresh)), 'Observador conectado');
  assert.match(title(fresh), /ltima observaci.n hace 2 s/);
  assert.doesNotMatch(title(fresh), /desactualizados/);
  const gap = await boot(client({ status: 'gap', gapCause: 'retentionLoss', lastOkAtMs: NOW - 20_000 })); await settle();
  assert.equal(text(badge(gap)), 'Sin confirmar');
});

test('the title carries the counters, the warning and the staleness of the observer facts', async () => {
  const app = await boot(client({ omitted: 2, retentionLosses: 3, epochResets: 4 }, { usageMergeRunning: false, observer: { captureEnabled: true, writeFailures: 5 } })); await settle();
  const t = title(app);
  for (const line of ['Eventos omitidos: 2', 'Pérdidas de historial: 3', 'Reinicios del observador: 4', 'Fallos de escritura del observador: 5', 'Uso del observador sin actualizar']) assert.ok(t.includes(line), `${line} in ${t}`);
  assert.ok(badge(app).classList.contains('hud-warn'), 'write failures warn');
  const calm = await boot(client()); await settle();
  assert.ok(!badge(calm).classList.contains('hud-warn'));
  for (const line of ['omitidos', 'Pérdidas', 'Reinicios', 'Fallos', 'sin actualizar', 'desactualizados']) assert.ok(!title(calm).includes(line), `${line} absent`);
  const a2 = await boot(client({ status: 'unavailable' })); await settle();
  assert.match(title(a2), /Datos del observador posiblemente desactualizados/);
  const noFacts = await boot(client({ status: 'unavailable' }, { observer: null })); await settle();
  assert.doesNotMatch(title(noFacts), /desactualizados/);
});

test('a pushed observer://status updates the badge', async () => {
  const app = await boot(OWNER); await settle();
  assert.equal(badge(app).hidden, true);
  app.emitTauri('observer://status', client({ status: 'busy' }));
  assert.equal(badge(app).hidden, false);
  assert.equal(text(badge(app)), 'Observador ocupado');
  app.emitTauri('observer://status', OWNER);
  assert.equal(badge(app).hidden, true);
});

test('client mode polls observer_status every 10 s; owner and unguarded do not', async () => {
  const poll = (app) => { const t = app.intervals.filter((i) => i.ms === 10_000); assert.equal(t.length, 1, 'one 10 s poll'); t[0].fn(); return settle(); };
  const c = await boot(client()); await settle();
  assert.equal(polls(c), 1);
  await poll(c); assert.equal(polls(c), 2);
  await poll(c); assert.equal(polls(c), 3);
  for (const view of [OWNER, UNGUARDED]) {
    const app = await boot(view); await settle();
    await poll(app); await poll(app);
    assert.equal(polls(app), 1, view.mode);
  }
  // the poll replaces the view: a mirror that lost its link is shown as such
  let view = client();
  const live = await startApp({ now: NOW, commands: { observer_status: () => view } }); await settle();
  assert.equal(text(badge(live)), 'Observador conectado');
  view = client({ status: 'disconnected' });
  await poll(live);
  assert.equal(text(badge(live)), 'Conexión perdida');
});

test('radar://events-reset empties the list without asking the backend to clear its store', async () => {
  const app = await boot(OWNER, { events: [ev({ text: 'UNIQUE-REPLY-TEXT' })] }); await settle();
  assert.ok(text(app.view).includes('UNIQUE-REPLY-TEXT'), 'seeded');
  app.emitTauri('radar://events-reset', { reason: 'observerRestarted' });
  assert.ok(!text(app.view).includes('UNIQUE-REPLY-TEXT'), 'cleared');
  assert.equal(app.calls.filter(([n]) => n === 'clear_events').length, 0);
});

test('the Limpiar button still clears the backend store (preserved)', async () => {
  const app = await boot(OWNER, { events: [ev({ text: 'UNIQUE-REPLY-TEXT' })] }); await settle();
  await app.ids.clear.handlers.click(); await settle();
  assert.equal(app.calls.filter(([n]) => n === 'clear_events').length, 1);
  assert.ok(!text(app.view).includes('UNIQUE-REPLY-TEXT'));
});

// ---- the Pi live panel (ui/pi-sessions.js) ----
function pi(view) {
  class Element {
    constructor() { this.children = []; this.textContent = ''; this.value = ''; this.hidden = false; this.listeners = {}; }
    addEventListener(name, fn) { this.listeners[name] = fn; }
    append(...n) { this.children.push(...n); }
    replaceChildren(...n) { this.children = n; this.textContent = ''; }
    setAttribute() {}
  }
  const ids = ['toggle', 'panel', 'refresh', 'select', 'load', 'source', 'status', 'live'];
  const nodes = Object.fromEntries(ids.map((id) => ['sessions-' + id, new Element()]));
  const listeners = {};
  const invoke = async (cmd) => { if (cmd === 'observer_status') return view; return []; };
  const document = { getElementById: (id) => nodes[id], createElement: () => new Element() };
  const context = { document, window: { __TAURI__: { core: { invoke }, event: { listen: async (name, fn) => { listeners[name] = fn; } } } }, Map, String, JSON };
  vm.runInNewContext(fs.readFileSync('ui/pi-sessions.js', 'utf8'), context);
  return { live: nodes['sessions-live'], listeners };
}
const NOTE = 'En modo cliente no hay eventos Pi en vivo; solo se muestran los completados.';

test('the Pi live panel says there is no live source in client mode and keeps its text in owner mode', async () => {
  const c = pi(client()); await settle();
  assert.equal(c.live.textContent, NOTE);
  const o = pi(OWNER); await settle();
  assert.match(o.live.textContent, /cobertura desconocida/);
  const late = pi(null); await settle();
  assert.match(late.live.textContent, /cobertura desconocida/);
  late.listeners['observer://status']({ payload: client() });
  assert.equal(late.live.textContent, NOTE);
  late.listeners['observer://status']({ payload: OWNER });
  assert.match(late.live.textContent, /cobertura desconocida/);
});

// ---- how this window came to own (or not own) the capture: the `launch` field ----
const launch = (outcome, reason = null) => ({ outcome, reason });
const owner = (l) => ({ ...OWNER, launch: l });
const FALLBACK_LINE = 'No se pudo iniciar el observador compartido; esta ventana captura por su cuenta y la observación se detiene al cerrarla.';

test('owner that fell back to in-process capture shows a warning with the reason', async () => {
  const reasons = { spawnFailed: 'Motivo: no se pudo lanzar el proceso', exitedEarly: 'Motivo: el observador terminó al iniciar', notReady: 'Motivo: el observador no respondió a tiempo' };
  for (const [reason, line] of Object.entries(reasons)) {
    const app = await boot(owner(launch('fallback', reason))); await settle();
    assert.equal(badge(app).hidden, false, reason);
    assert.equal(text(badge(app)), 'Captura local (sin observador)');
    assert.ok(badge(app).classList.contains('hud-warn'), 'warns');
    assert.deepEqual(title(app).split('\n'), [FALLBACK_LINE, line]);
  }
  const raw = 'C:\secret\<b>weird</b>';
  const odd = await boot(owner(launch('fallback', raw))); await settle();
  assert.deepEqual(title(odd).split('\n'), [FALLBACK_LINE, 'Motivo: desconocido']);
  assert.ok(!(text(badge(odd)) + title(odd)).includes('secret'));
});

test('owner with the shared observer disabled shows a neutral chip', async () => {
  const app = await boot(owner(launch('disabled'))); await settle();
  assert.equal(badge(app).hidden, false);
  assert.equal(text(badge(app)), 'Captura local');
  assert.equal(title(app), 'La observación compartida está desactivada (AGENT_RADAR_OBSERVER=inprocess).');
  assert.ok(!badge(app).classList.contains('hud-warn'));
});

test('owner with no launch, launched, joined or an unknown outcome stays hidden', async () => {
  for (const l of [null, undefined, launch('launched'), launch('joined'), launch('weird')]) {
    const app = await boot(owner(l)); await settle();
    assert.equal(badge(app).hidden, true, JSON.stringify(l));
    assert.ok(!badge(app).classList.contains('hud-warn'));
  }
});

test('a client adds a title line for how the observer came to run', async () => {
  const lineFor = async (l) => { const app = await boot(client({}, { launch: l })); await settle(); assert.equal(text(badge(app)), 'Observador conectado'); return { t: title(app), app }; };
  assert.ok((await lineFor(launch('launched'))).t.includes('Observador iniciado por esta ventana'));
  assert.ok((await lineFor(launch('joined'))).t.includes('Observador ya en ejecución'));
  assert.ok((await lineFor(launch('fallback', 'notReady'))).t.includes('El observador no respondió al iniciar.'));
  for (const l of [null, launch('fallback', 'spawnFailed'), launch('disabled'), launch('weird', 'weird')]) {
    const { t } = await lineFor(l);
    assert.ok(!/iniciado|ya en ejecución|no respondió al iniciar|weird/.test(t), t);
  }
});

// ---- the explicit, audited "Detener observador" action (D8 q4) ----
const stopSlot = (app) => app.ids['observer-stop'];
const buttons = (app) => stopSlot(app).all().filter((n) => n.tag === 'button');
const stops = (app) => app.calls.filter(([n]) => n === 'observer_stop').length;
const CONFIRM = '¿Detener el observador compartido? La observación se detendrá para todas las ventanas hasta que vuelvas a abrir la app.';
const click = async (node) => { node.handlers.click(); await settle(); };
const bootStop = (view, stop = async () => undefined) => boot(view, { commands: { observer_status: () => view, observer_stop: stop } });

test('the stop control shows only for a client whose mirror is live or has a gap', async () => {
  const shown = async (view) => { const app = await bootStop(view); await settle(); return !stopSlot(app).hidden; };
  assert.equal(await shown(client({ status: 'live' })), true);
  assert.equal(await shown(client({ status: 'gap', gapCause: 'retentionLoss' })), true);
  for (const status of ['busy', 'unavailable', 'rejected', 'disconnected', 'observerError', 'notConnected']) assert.equal(await shown(client({ status })), false, status);
  assert.equal(await shown(client({ status: 'live', endedReason: 'stopped' })), false);
  assert.equal(await shown(OWNER), false);
  assert.equal(await shown(UNGUARDED), false);
  assert.equal(await shown({ ...OWNER, launch: { outcome: 'fallback', reason: 'notReady' } }), false);
  const app = await bootStop(client()); await settle();
  assert.deepEqual(buttons(app).map(text), ['Detener observador']);
});

test('the button asks first and nothing is invoked until the user confirms', async () => {
  const app = await bootStop(client()); await settle();
  await click(buttons(app)[0]);
  assert.ok(text(stopSlot(app)).includes(CONFIRM), text(stopSlot(app)));
  assert.deepEqual(buttons(app).map(text), ['Detener', 'Conservar']);
  assert.equal(stops(app), 0);
});

test('cancelling invokes nothing and restores the button', async () => {
  const app = await bootStop(client()); await settle();
  await click(buttons(app)[0]);
  await click(buttons(app)[1]);
  assert.equal(stops(app), 0);
  assert.deepEqual(buttons(app).map(text), ['Detener observador']);
  assert.ok(!text(stopSlot(app)).includes('¿'));
});

test('confirming invokes observer_stop once and reports success', async () => {
  const app = await bootStop(client()); await settle();
  await click(buttons(app)[0]);
  await click(buttons(app)[0]);
  assert.equal(stops(app), 1);
  assert.equal(text(stopSlot(app)), 'Observador detenido');
  assert.equal(stopSlot(app).hidden, false);
  assert.deepEqual(buttons(app), []);
});

test('each fixed error word has its Spanish copy and raw words are never echoed', async () => {
  const copy = {
    unavailable: 'el observador no responde', busy: 'el observador está ocupado', rejected: 'conexión rechazada', broken: 'conexión interrumpida',
    unexpected: 'respuesta inesperada', not_client: 'esta ventana no usa un observador compartido', audit_unavailable: 'sin registro de auditoría',
  };
  for (const [word, spanish] of Object.entries(copy)) {
    const app = await bootStop(client(), async () => { throw word; }); await settle();
    await click(buttons(app)[0]); await click(buttons(app)[0]);
    assert.equal(text(stopSlot(app)), `No se pudo detener el observador (${spanish})`, word);
    assert.ok(!text(stopSlot(app)).includes(word), word);
  }
  for (const raw of ['C:\secret\<b>weird</b>', new Error('os error 5 secret'), { code: 'weird' }, 'toString']) {
    const app = await bootStop(client(), async () => { throw raw; }); await settle();
    await click(buttons(app)[0]); await click(buttons(app)[0]);
    assert.equal(text(stopSlot(app)), 'No se pudo detener el observador (error desconocido)');
  }
});

test('after a stop the status is read again and the preserved badge still works', async () => {
  const app = await bootStop(client()); await settle();
  const before = polls(app);
  await click(buttons(app)[0]); await click(buttons(app)[0]);
  assert.equal(polls(app), before + 1);
  assert.equal(text(badge(app)), 'Observador conectado');
});
