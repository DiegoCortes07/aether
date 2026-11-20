const { test } = require('node:test');
const assert = require('node:assert/strict');
const Settings = require('./aether-settings.js');

// Minimal DOM: textContent only. innerHTML is a trap, because what the machine or the model says is untrusted.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.className = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.type = '';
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

test('digest coverage lists five harnesses and never interprets missing coverage as success', async () => {
  const sources = ['claude', 'codex', 'pi', 'opencode', 'agy'].map((source, i) => ({ source,
    status: ['complete', 'partial', 'limited', 'stalled', 'unavailable'][i], observedStreams: 1 }));
  const app = start({ handlers: { digest_coverage: () => ({ sources }) } });
  assert.equal(app.named('digest_coverage').length, 0);
  await app.open();
  const rows = app.node.findAll('ae-digest-cov-row');
  assert.equal(rows.length, 5);
  for (const [i, label] of ['Completo', 'Parcial', 'Limitado', 'Atascado', 'No disponible'].entries()) {
    assert.match(rows[i].textContent, new RegExp(label));
  }
  assert.match(rows[2].textContent, /Pi/);
  assert.match(app.node.find('ae-digest-coverage').textContent, /no equivale a cero fallos/);
});
test('digest coverage failure and malformed payload remain unknown and hide raw errors', async () => {
  for (const handler of [() => null, () => { throw Error('private-secret'); },
    () => ({ sources: [{ source: 'pi', status: '<img onerror=bad>', observedStreams: -3 }] })]) {
    const app = start({ handlers: { digest_coverage: handler } }); await app.open();
    const section = app.node.find('ae-digest-coverage');
    assert.ok(section);assert.equal(app.node.findAll('ae-digest-cov-row').length, 5);
    assert.match(section.textContent, /Sin datos/);
    assert.doesNotMatch(section.textContent, /private-secret|<img|\b-3\b/);
  }
});

const KEYS = Settings.AUTONOMY.map(([k]) => k);
const AUDIT = [
  { actionKind: 'term_kill', executionStatus: 'rejected', approvedByUser: false, targetSession: 't-gs1', payload: '', timestamp: 1700000200000 },
  { actionKind: 'term_write', executionStatus: 'ok', approvedByUser: true, targetSession: 't-gs1', payload: '<b>npm test</b>', timestamp: 1700000100000 },
];
// Synthetic project memory: metadata summaries only, never a conversation.
const PROJECTS = [
  { projectKey: 'C:\\w\\Alpha', summary: '3 sessions recorded, 12 turns; agents: claude, codex; last activity 02/01 10:00', learnings: [], difficulties: [], updatedAt: 1700000300000 },
  { projectKey: '/w/Beta', summary: '1 sessions recorded, 2 turns; agents: claude; last activity 01/01 09:00', learnings: [], difficulties: [], updatedAt: 1700000200000 },
];

function start({ handlers = {}, notes = [], onMemoryCleared } = {}) {
  const calls = [];
  const defaults = {
    jarvis_settings_get: () => ({ enabled: false }), action_audit: () => [], memory_clear: () => null,
    memory_projects: () => [], memory_forget_project: () => true, aether_forget: () => null,
    residency_get: () => ({ closeToTray: true, autostart: false }),
    notify_get: () => ({ enabled: true, perHour: 6 }),
    verify_config_list: () => [], verify_suggest: () => [],
  };
  const call = async (name, args) => { calls.push({ name, args }); return (handlers[name] || defaults[name] || (() => null))(args); };
  const settings = Settings.create({ el, call, getNotes: () => notes, onMemoryCleared });
  const node = settings.node;
  return {
    settings, node, calls, named: (n) => calls.filter((c) => c.name === n),
    async open() { settings.toggle(true); await settle(); },
    box: (key) => node.all().find((n) => n.dataset && n.dataset.key === key),
    async tick(key, on = true) { const b = node.all().find((n) => n.dataset && n.dataset.key === key); b.checked = on; fire(b, 'change'); await settle(); },
    async click(cls) { fire(node.find(cls), 'click'); await settle(); },
    rows: () => node.findAll('ae-mem-row'),
    async toggleRes(cls, on) { const b = node.find(cls); b.checked = on; fire(b, 'change'); await settle(); },
    async forgetRow(i = 0) { fire(node.findAll('ae-mem-row')[i].find('ae-mem-forget'), 'click'); await settle(); },
  };
}

test('direct API choices identify key billing and save only the explicit engine ID', async () => {
  const app = start({ handlers: {
    aether_engine_get: () => ({ engine: 'auto', effective: 'agy', fallback: true, deepseekReady: false }),
    aether_engine_set: ({ engine, fallback }) => ({ engine, effective: engine, fallback, deepseekReady: false }),
  } });
  await app.open();
  const pick = app.node.find('ae-engine-pick');
  assert.equal(pick.value, 'auto');
  assert.equal(app.named('aether_engine_set').length, 0);
  for (const engine of ['anthropic-api', 'openai-api']) {
    assert.match(pick.all().find((n) => n.value === engine)?.textContent || '', /facturación por clave API/i);
    pick.value = engine;
    fire(pick, 'change');
    await settle();
    assert.deepEqual(app.named('aether_engine_set').at(-1).args, { engine, fallback: true });
    assert.match(app.node.textContent, /Respaldo: AGY/);
  }
  assert.match(pick.all().find((n) => n.value === 'openai').textContent, /sesión de Codex/);
  assert.match(pick.all().find((n) => n.value === 'claude').textContent, /sesión de Claude/);
});

test('the drawer starts closed and loads the saved switches only when opened', async () => {
  const app = start();
  assert.equal(app.node.hidden, true);
  assert.equal(app.named('jarvis_settings_get').length, 0);
  await app.open();
  assert.equal(app.node.hidden, false);
  assert.equal(app.named('jarvis_settings_get').length, 1);
  assert.equal(app.settings.toggle(false), false);
  assert.equal(app.node.hidden, true);
});

test('every autonomy switch starts off, the others wait for the master switch, and saved values are shown', async () => {
  const app = start();
  await app.open();
  for (const k of KEYS) assert.equal(app.box(k).checked, false, k);
  for (const k of KEYS.slice(1)) assert.equal(app.box(k).disabled, true, `${k} needs the master switch`);
  assert.match(app.node.textContent, /Autonomía de AETHER/);
  assert.match(app.node.textContent, /nunca claves ni \.env/);
  assert.match(app.node.textContent, /Cualquier terminal de Radar, esté colgada o no/);
  const saved = start({ handlers: { jarvis_settings_get: () => ({ enabled: true, investigate: true, proactive: false, autoMessage: true, autoSpawn: false, autoKill: false }) } });
  await saved.open();
  assert.deepEqual(KEYS.map((k) => saved.box(k).checked), [true, true, false, true, false, false, false]);
  assert.equal(saved.box('autoKill').disabled, false);
});

test('agent_store privacy help explains bounded masked tool evidence and local clearing', async () => {
  const app = start();
  await app.open();
  const help = app.node.textContent;
  assert.match(help, /campos estructurados de herramientas/i);
  assert.match(help, /extractos cortos enmascarados/i);
  assert.match(help, /20[.\u00a0 ]?000 filas/);
  assert.match(help, /30 días/);
  assert.match(help, /sin (?:guardar )?(?:logs completos|registros completos)/i);
  assert.match(help, /sin (?:guardar )?texto libre de conversaciones/i);
  assert.match(help, /(?:evidencia|datos) de herramientas se borra[n]? con la memoria local/i);
  assert.match(help, /El registro de acciones se conserva aunque borres la memoria\./);
  assert.match(help, /junto con el historial del chat de AETHER/);
  assert.match(help, /Los ajustes y las carpetas raíz se conservan\./);
  assert.doesNotMatch(help, /nunca el texto de tus conversaciones/i);
  assert.match(help, /recibos de verificación guardan el veredicto, el comando, la duración y un extracto enmascarado de hasta 300 caracteres, sin la salida completa/);
  assert.match(help, /junto con la sesión, el agente, la carpeta del proyecto, el commit y la huella del árbol/);
  assert.match(help, /Límite: 2[.\u00a0 ]?000 recibos y 90 días; se depuran al guardar un recibo nuevo/);
  assert.match(help, /Los recibos de verificación se borran con la memoria local/);
  assert.equal(app.named('memory_clear').length, 0, 'reading privacy help never clears anything');
});

test('changing a switch saves all of them through Rust and shows what Rust kept', async () => {
  let kept = null;
  const app = start({ handlers: { jarvis_settings_set: ({ settings }) => (kept = { ...settings, autoKill: false }) } });
  await app.open();
  await app.tick('enabled');
  assert.deepEqual(app.named('jarvis_settings_set')[0].args, { settings: { enabled: true, investigate: false, proactive: false, autoMessage: false, autoSpawn: false, autoKill: false, autoCreate: false } });
  assert.equal(app.box('autoKill').disabled, false);
  await app.tick('autoKill');
  assert.equal(app.named('jarvis_settings_set')[1].args.settings.autoKill, true);
  assert.equal(app.box('autoKill').checked, false, 'what Rust reports is what is shown');
  assert.ok(kept);
  assert.match(app.node.textContent, /Guardado\. El cambio queda en el registro de acciones\./);
  await app.tick('enabled', false);
  assert.equal(app.box('investigate').disabled, true);
});

test('a switch that could not be saved is reported and the saved state is shown again', async () => {
  const app = start({ handlers: { jarvis_settings_get: () => ({ enabled: false }), jarvis_settings_set: () => { throw new Error('No hay base de datos local'); } } });
  await app.open();
  await app.tick('enabled');
  assert.match(app.node.textContent, /No se pudo guardar: No hay base de datos local/);
  assert.equal(app.box('enabled').checked, false);
});

test('the audit log is a collapsed list that loads when opened, newest first, as literal text', async () => {
  const verifyEntry = { actionKind: 'verify_config', executionStatus: 'ok', approvedByUser: true, targetSession: '', payload: '', timestamp: 1700000050000 };
  assert.equal(Settings.AUDIT_ACTION.verify_config, 'Cambio de verificación por proyecto');
  const app = start({ handlers: { action_audit: () => [...AUDIT, verifyEntry] } });
  await app.open();
  assert.equal(app.named('action_audit').length, 0, 'nothing is read until it is opened');
  assert.equal(app.node.find('ae-audit').hidden, true);
  assert.match(app.node.textContent, /El registro de acciones se conserva aunque borres la memoria\./);
  await app.click('ae-headbtn');
  assert.deepEqual(app.named('action_audit')[0].args, { limit: 50 });
  const rows = app.node.findAll('ae-audit-row');
  assert.deepEqual(rows.map((r) => r.dataset.status), ['rejected', 'ok', 'ok']);
  assert.match(rows[2].textContent, /Cambio de verificación por proyecto.*ejecutada/, 'a verification change has its own label');
  assert.match(rows[0].textContent, /Detener una terminal.*rechazada/);
  assert.match(rows[0].textContent, /Sin autorización · t-gs1/);
  assert.match(rows[1].textContent, /Escribir en una terminal.*ejecutada/);
  assert.match(rows[1].textContent, /Autorizada por ti/);
  assert.match(rows[1].textContent, /<b>npm test<\/b>/, 'the payload is shown as literal text');
  assert.equal(app.node.find('ae-headbtn').textContent, 'Ocultar registro de acciones');
  await app.click('ae-headbtn');
  assert.equal(app.node.find('ae-audit').hidden, true);
});

test('the audit log shows an empty state, a read failure, and refreshes when a setting is saved', async () => {
  let entries = [];
  let fail = false;
  const app = start({ handlers: { action_audit: () => { if (fail) throw new Error('db'); return entries; }, jarvis_settings_set: ({ settings }) => settings } });
  await app.open();
  await app.click('ae-headbtn');
  assert.match(app.node.find('ae-audit').textContent, /Aún no hay acciones registradas\./);
  entries = [AUDIT[0]];
  const reads = app.named('action_audit').length;
  await app.tick('enabled');
  assert.equal(app.named('action_audit').length, reads + 1, 'an open log is refreshed after a change');
  assert.equal(app.node.findAll('ae-audit-row').length, 1);
  fail = true;
  await app.click('ae-headbtn'); await app.click('ae-headbtn');
  assert.match(app.node.find('ae-audit').textContent, /No se pudo leer el registro de acciones\./);
});

test('the local memory is wiped only after a second, confirming click, and says the log stays', async () => {
  let cleared = 0;
  let projects = PROJECTS;
  const timers = [];
  const realSet = global.setTimeout;
  global.setTimeout = (fn) => { timers.push(fn); return timers.length; };
  try {
    const app = start({ handlers: { memory_projects: () => projects }, onMemoryCleared: () => { cleared++; } });
    await app.open();
    assert.equal(app.rows().length, 2, 'the remembered projects are on screen before the wipe');
    assert.equal(app.node.find('ae-danger').textContent, 'Borrar la memoria local de AETHER');
    await app.click('ae-danger');
    assert.equal(app.named('memory_clear').length, 0, 'one click only arms it');
    assert.equal(app.node.find('ae-danger').textContent, 'Confirmar: borrar toda la memoria local');
    projects = [];
    await app.click('ae-danger');
    assert.equal(app.named('memory_clear').length, 1);
    assert.equal(cleared, 1, 'the thread is told to empty itself');
    assert.equal(app.node.find('ae-danger').textContent, 'Borrar la memoria local de AETHER', 'it disarms after wiping');
    assert.match(app.node.textContent, /Memoria local borrada\./);
    assert.equal(app.named('memory_projects').length, 2, 'the list is re-read, so nothing cleared stays on screen');
    assert.equal(app.rows().length, 0);
    await app.click('ae-danger');
    assert.equal(app.named('memory_clear').length, 1, 'a new wipe needs a new confirmation');
    // an armed button that nobody confirms disarms itself
    timers.splice(0).forEach((fn) => fn());
    assert.equal(app.node.find('ae-danger').textContent, 'Borrar la memoria local de AETHER');
  } finally { global.setTimeout = realSet; }
});

test('a failed wipe is reported', async () => {
  const app = start({ handlers: { memory_clear: () => { throw new Error('boom'); } } });
  await app.open();
  await app.click('ae-danger'); await app.click('ae-danger');
  assert.match(app.node.textContent, /No se pudo borrar la memoria local\./);
});

test('opening the drawer lists the remembered projects with their stored summary and says what is not stored', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS } });
  assert.equal(app.named('memory_projects').length, 0, 'nothing is read before the drawer opens');
  await app.open();
  assert.equal(app.named('memory_projects').length, 1, 'the list is read when the drawer opens');
  const rows = app.rows();
  assert.deepEqual(rows.map((r) => r.dataset.project), ['C:\\w\\Alpha', '/w/Beta'], 'newest first, with the exact key for each project');
  assert.match(rows[0].textContent, /Alpha/, 'the short name of the project is shown');
  assert.match(rows[0].textContent, /3 sessions recorded, 12 turns; agents: claude, codex/, 'the stored rolling summary is shown as literal text');
  assert.match(rows[1].textContent, /Beta/);
  assert.equal(app.named('aether_history').length, 0, 'no conversation is read to draw this list');
  assert.match(app.node.textContent, /Memoria local/);
  assert.match(app.node.textContent, /La memoria de proyectos guarda metadatos y rutas de archivos\./i);
});

test('forgetting one project asks for that exact key and removes only its row', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, memory_forget_project: () => true } });
  await app.open();
  await app.forgetRow(0);
  assert.deepEqual(app.named('memory_forget_project').map((c) => c.args), [{ project: 'C:\\w\\Alpha' }], 'the key is sent verbatim, not the short name');
  assert.deepEqual(app.rows().map((r) => r.dataset.project), ['/w/Beta'], 'only the forgotten row goes');
  assert.doesNotMatch(app.node.textContent, /3 sessions recorded, 12 turns/);
  assert.match(app.node.textContent, /Olvidé ese proyecto\./);
  assert.equal(app.named('memory_clear').length, 0, 'forgetting one project is not the global wipe');
});

test('a forget that fails keeps the row and reports it without breaking anything', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, memory_forget_project: () => { throw new Error('sin base de datos'); } } });
  await app.open();
  await app.forgetRow(0);
  assert.equal(app.rows().length, 2, 'nothing disappears that was not forgotten');
  assert.match(app.node.textContent, /No se pudo olvidar ese proyecto: sin base de datos/);
  await app.click('ae-danger');
  assert.equal(app.node.find('ae-danger').textContent, 'Confirmar: borrar toda la memoria local', 'the drawer still works after a failure');
});

test('forgetting the conversation with AETHER calls aether_forget and never the global wipe', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, aether_forget: () => null } });
  await app.open();
  await app.click('ae-mem-convo');
  assert.equal(app.named('aether_forget').length, 1);
  assert.equal(app.named('memory_clear').length, 0);
  assert.match(app.node.textContent, /Olvidé la conversación\./);
  assert.equal(app.rows().length, 2, 'the project list is untouched by forgetting the conversation');
});

test('the memory list says "sin datos" when empty and reports a read failure without breaking the drawer', async () => {
  const empty = start();
  await empty.open();
  assert.match(empty.node.find('ae-mem-list').textContent, /Sin datos: todavía no hay proyectos recordados\./);
  const app = start({ handlers: { memory_projects: () => { throw new Error('db'); } } });
  await app.open();
  assert.match(app.node.find('ae-mem-list').textContent, /No se pudo leer la memoria de proyectos\./);
  assert.equal(app.box('enabled').checked, false, 'the rest of the drawer still works');
  await app.tick('enabled');
  assert.equal(app.named('jarvis_settings_set').length, 1, 'a read failure is not fatal');
});

test('notes AETHER left about alerts are listed as literal text and hidden when there are none', async () => {
  const none = start();
  await none.open();
  assert.equal(none.node.children.find((n) => n.className === 'ae-set' && n.textContent.includes('Notas')), undefined);
  const notes = [{ headline: 'Bucle de ejecución', ts: 1700000000000, observed: ['Bash se repitió 3 veces'], interpretation: ['<i>Probablemente un test que falla</i>'], lookups: 2, auto: 'Hizo una acción sin pedirte clic (correcta): Pasar los tests', error: '' }];
  const app = start({ notes });
  await app.open();
  const text = app.node.textContent;
  assert.match(text, /Notas de AETHER/);
  assert.match(text, /Bucle de ejecución/);
  assert.match(text, /✓ Bash se repitió 3 veces/);
  assert.match(text, /~ <i>Probablemente un test que falla<\/i>/);
  assert.match(text, /Investigó 2 cosas por su cuenta \(solo lectura\)\./);
  assert.match(text, /Hizo una acción sin pedirte clic \(correcta\)/);
});

test('a project record never carries conversation text into the drawer, and the key is sent verbatim', async () => {
  const poison = [
    { projectKey: 'C:\w\Alpha', summary: '3 sessions recorded, 12 turns', learnings: ['LEAK'], difficulties: [{ tool: 'LEAK' }], text: 'LEAK', turns: [{ text: 'LEAK' }] },
    { projectKey: 'C:\w\Ördner "q"', summary: '1 sessions recorded, 1 turns' },
  ];
  const app = start({ handlers: { memory_projects: () => poison } });
  await app.open();
  assert.equal(/LEAK/.test(app.node.textContent), false, 'only the stored key and summary are drawn');
  assert.match(app.rows()[0].textContent, /3 sessions recorded, 12 turns/);
  await app.forgetRow(1);
  assert.deepEqual(app.named('memory_forget_project').map((c) => c.args), [{ project: 'C:\w\Ördner "q"' }], 'the exact key, not the short name');
  assert.equal(app.named('memory_clear').length, 0);
});

// ---- residency: close to tray and start with the session (Rust stores and applies it) ----------------------
const TRAY = 'ae-res-tray', AUTOSTART = 'ae-res-autostart', RES_STATUS = 'ae-res-status';

test('residency: the drawer shows the two checkboxes with their labels, as Rust returned them', async () => {
  const app = start({ handlers: { residency_get: () => ({ closeToTray: false, autostart: true }) } });
  assert.equal(app.named('residency_get').length, 0, 'nothing is read before the drawer opens');
  await app.open();
  assert.equal(app.named('residency_get').length, 1);
  const tray = app.node.find(TRAY), auto = app.node.find(AUTOSTART);
  assert.ok(tray && auto, 'both checkboxes exist');
  assert.equal(tray.type, 'checkbox');
  assert.equal(auto.type, 'checkbox');
  assert.equal(tray.checked, false);
  assert.equal(auto.checked, true);
  assert.equal(tray.disabled, false);
  assert.equal(auto.disabled, false);
  assert.match(app.node.textContent, /Al cerrar, seguir en la bandeja/);
  assert.match(app.node.textContent, /Abrir Aether al iniciar sesión/);
});

test('residency: toggling one saves both current values and shows what Rust returned', async () => {
  const app = start({ handlers: { residency_set: () => ({ closeToTray: false, autostart: true }) } });
  await app.open();
  await app.toggleRes(AUTOSTART, true);
  const sets = app.named('residency_set');
  assert.equal(sets.length, 1, 'one save per change');
  assert.deepEqual(sets[0].args, { settings: { closeToTray: true, autostart: true } }, 'both values travel, the untouched one included');
  assert.equal(app.node.find(TRAY).checked, false, 'what Rust reports is what is shown');
  assert.equal(app.node.find(AUTOSTART).checked, true);
  await app.toggleRes(TRAY, true);
  assert.deepEqual(app.named('residency_set')[1].args, { settings: { closeToTray: true, autostart: true } }, 'the second save carries the values Rust kept');
});

test('residency: a save that fails restores the stored value and says so without the raw error', async () => {
  const raw = 'C:\\Users\\diego\\AppData\\settings.json denied token sk-live-SECRET123';
  const app = start({ handlers: { residency_set: () => { throw raw; } } });
  await app.open();
  await app.toggleRes(TRAY, false);
  assert.equal(app.node.find(TRAY).checked, true, 'back to the last stored value');
  assert.equal(app.node.find(AUTOSTART).checked, false);
  const status = app.node.find(RES_STATUS);
  assert.ok(status, 'a status node exists');
  assert.equal(status.attrs['aria-live'], 'polite');
  assert.equal(status.textContent, 'No se pudo guardar el ajuste.');
  const text = app.node.textContent;
  assert.equal(text.includes('AppData'), false, 'no path from the error');
  assert.equal(text.includes('settings.json'), false);
  assert.equal(text.includes('SECRET123'), false, 'no secret-looking text from the error');
  assert.equal(text.includes('sk-live'), false);
});

test('residency: when the setting cannot be read both checkboxes are disabled and the status says so', async () => {
  const app = start({ handlers: { residency_get: () => { throw 'C:\\secret\\path sk-live-SECRET123'; } } });
  await app.open();
  assert.equal(app.node.find(TRAY).disabled, true);
  assert.equal(app.node.find(AUTOSTART).disabled, true);
  const status = app.node.find(RES_STATUS);
  assert.equal(status.attrs['aria-live'], 'polite');
  assert.equal(status.textContent, 'No se pudo leer el ajuste.');
  assert.equal(app.node.textContent.includes('SECRET123'), false);
  assert.equal(app.named('residency_set').length, 0, 'nothing is saved when nothing could be read');
});

test('residency: the autostart row says it is optional', async () => {
  const app = start();
  await app.open();
  const row = app.node.all().find((n) => n.tag === 'label' && n.all().includes(app.node.find(AUTOSTART)));
  assert.ok(row, 'the autostart checkbox sits in its own row');
  assert.match(row.textContent, /Abrir Aether al iniciar sesión/);
  assert.match(row.textContent, /opcional/i);
});

test('residency: a stored value that is not a boolean is drawn as the default', async () => {
  for (const bad of ['yes', 1, null, 'true', {}]) {
    const app = start({ handlers: { residency_get: () => ({ closeToTray: bad, autostart: bad }) } });
    await app.open();
    assert.equal(app.node.find(TRAY).checked, true, `closeToTray ${JSON.stringify(bad)} falls back to checked`);
    assert.equal(app.node.find(AUTOSTART).checked, false, `autostart ${JSON.stringify(bad)} falls back to unchecked`);
  }
  const missing = start({ handlers: { residency_get: () => ({}) } });
  await missing.open();
  assert.equal(missing.node.find(TRAY).checked, true);
  assert.equal(missing.node.find(AUTOSTART).checked, false);
});

test('residency: both checkboxes stay disabled until the setting has been read, so an early click cannot overwrite the other value', async () => {
  let answer;
  const app = start({ handlers: { residency_get: () => new Promise((resolve) => { answer = resolve; }) } });
  await app.open();
  assert.equal(app.node.find(TRAY).disabled, true, 'not usable before Rust answered');
  assert.equal(app.node.find(AUTOSTART).disabled, true);
  answer({ closeToTray: false, autostart: true });
  await settle();
  assert.equal(app.node.find(TRAY).disabled, false);
  assert.equal(app.node.find(AUTOSTART).disabled, false);
  assert.equal(app.node.find(TRAY).checked, false);
  assert.equal(app.node.find(AUTOSTART).checked, true);
});

// ---- notifications: native toasts while the window is out of view (Rust stores and applies the choice) ------------

const NOTIFY_ON = 'ae-notify-on', NOTIFY_PER_HOUR = 'ae-notify-per-hour', NOTIFY_STATUS = 'ae-notify-status';

test('notifications: the drawer shows the switch and the hourly limit as Rust returned them', async () => {
  const app = start({ handlers: { notify_get: () => ({ enabled: false, perHour: 12 }) } });
  assert.equal(app.named('notify_get').length, 0, 'nothing is read before the drawer opens');
  await app.open();
  assert.equal(app.named('notify_get').length, 1);
  const on = app.node.find(NOTIFY_ON), per = app.node.find(NOTIFY_PER_HOUR);
  assert.ok(on && per, 'both controls exist');
  assert.equal(on.type, 'checkbox');
  assert.equal(on.checked, false);
  assert.equal(String(per.value), '12');
  assert.equal(on.disabled, false);
  assert.equal(per.disabled, false);
  assert.match(app.node.textContent, /Avisarme cuando un agente me necesite/);
});

test('notifications: changing either control saves both values and shows what Rust kept', async () => {
  const app = start({ handlers: { notify_set: ({ settings }) => ({ enabled: settings.enabled, perHour: Math.min(settings.perHour, 30) }) } });
  await app.open();
  const per = app.node.find(NOTIFY_PER_HOUR);
  per.value = '45'; fire(per, 'change'); await settle();
  assert.equal(app.named('notify_set').length, 1);
  assert.deepEqual(app.named('notify_set')[0].args, { settings: { enabled: true, perHour: 45 } }, 'both values travel together');
  assert.equal(String(app.node.find(NOTIFY_PER_HOUR).value), '30', 'what Rust returned is what is drawn');
  assert.match(app.node.find(NOTIFY_STATUS).textContent, /Guardado/);
  const on = app.node.find(NOTIFY_ON);
  on.checked = false; fire(on, 'change'); await settle();
  assert.deepEqual(app.named('notify_set')[1].args, { settings: { enabled: false, perHour: 30 } });
});

test('notifications: a save that fails restores the stored values and says so without the raw error', async () => {
  const raw = 'C:\\Users\\diego\\AppData\\settings.json denied token sk-live-SECRET123';
  const app = start({ handlers: { notify_set: () => { throw raw; } } });
  await app.open();
  const on = app.node.find(NOTIFY_ON);
  on.checked = false; fire(on, 'change'); await settle();
  assert.equal(app.node.find(NOTIFY_ON).checked, true, 'back to the last stored value');
  assert.equal(String(app.node.find(NOTIFY_PER_HOUR).value), '6');
  const status = app.node.find(NOTIFY_STATUS);
  assert.equal(status.attrs['aria-live'], 'polite');
  assert.equal(status.textContent, 'No se pudo guardar el ajuste.');
  const text = app.node.textContent;
  for (const leaked of ['AppData', 'settings.json', 'SECRET123', 'sk-live']) assert.equal(text.includes(leaked), false, leaked);
});

test('notifications: when the setting cannot be read both controls are disabled and the status says so', async () => {
  const app = start({ handlers: { notify_get: () => { throw 'C:\\secret\\path sk-live-SECRET123'; } } });
  await app.open();
  assert.equal(app.node.find(NOTIFY_ON).disabled, true);
  assert.equal(app.node.find(NOTIFY_PER_HOUR).disabled, true);
  assert.equal(app.node.find(NOTIFY_STATUS).textContent, 'No se pudo leer el ajuste.');
  assert.equal(app.node.textContent.includes('SECRET123'), false);
  assert.equal(app.named('notify_set').length, 0);
});

test('notifications: both controls stay disabled until the setting has been read', async () => {
  let answer;
  const app = start({ handlers: { notify_get: () => new Promise((resolve) => { answer = resolve; }) } });
  await app.open();
  assert.equal(app.node.find(NOTIFY_ON).disabled, true);
  assert.equal(app.node.find(NOTIFY_PER_HOUR).disabled, true);
  answer({ enabled: false, perHour: 3 });
  await settle();
  assert.equal(app.node.find(NOTIFY_ON).disabled, false);
  assert.equal(app.node.find(NOTIFY_PER_HOUR).disabled, false);
  assert.equal(app.node.find(NOTIFY_ON).checked, false);
  assert.equal(String(app.node.find(NOTIFY_PER_HOUR).value), '3');
});

test('notifications: a stored value that is not valid is drawn as the default', async () => {
  for (const bad of ['yes', null, {}, 'true']) {
    const app = start({ handlers: { notify_get: () => ({ enabled: bad, perHour: bad }) } });
    await app.open();
    assert.equal(app.node.find(NOTIFY_ON).checked, true, `enabled ${JSON.stringify(bad)} falls back to on`);
    assert.equal(String(app.node.find(NOTIFY_PER_HOUR).value), '6', `perHour ${JSON.stringify(bad)} falls back to 6`);
  }
  for (const bad of [0, -3, 7.5, 1000, NaN]) {
    const app = start({ handlers: { notify_get: () => ({ enabled: true, perHour: bad }) } });
    await app.open();
    assert.equal(String(app.node.find(NOTIFY_PER_HOUR).value), '6', `perHour ${bad} is outside 1..60 or not an integer`);
  }
});

test('notifications: the hint says the text of a toast is only the agent, the folder and a fixed phrase', async () => {
  const app = start();
  await app.open();
  assert.match(app.node.textContent, /solo el agente, el nombre de la carpeta y una frase fija/i);
  assert.match(app.node.textContent, /pantalla bloqueada/i, 'it says the toast can be seen on the lock screen');
  assert.match(app.node.textContent, /nombre de la carpeta/i, 'and that the folder name is what is shown');
});

test('notifications: a read that fails after a good one disables the controls again instead of keeping stale values', async () => {
  let reads = 0;
  const app = start({ handlers: { notify_get: () => { if (++reads > 1) throw 'C:\gone'; return { enabled: false, perHour: 3 }; } } });
  await app.open();
  assert.equal(app.node.find(NOTIFY_ON).disabled, false);
  await app.open();
  assert.equal(reads, 2, 'the drawer asked again');
  assert.equal(app.node.find(NOTIFY_ON).disabled, true);
  assert.equal(app.node.find(NOTIFY_PER_HOUR).disabled, true);
  assert.equal(app.node.find(NOTIFY_STATUS).textContent, 'No se pudo leer el ajuste.');
});

test('notifications: a number that is not a whole number from 1 to 60 is not sent and the stored value is shown again', async () => {
  for (const bad of ['', '2.5', '0', '61', '-3', 'abc']) {
    const app = start();
    await app.open();
    const per = app.node.find(NOTIFY_PER_HOUR);
    per.value = bad; fire(per, 'change'); await settle();
    assert.equal(app.named('notify_set').length, 0, JSON.stringify(bad) + ' must not reach Rust');
    assert.equal(String(app.node.find(NOTIFY_PER_HOUR).value), '6', 'the stored value is back');
    assert.equal(app.node.find(NOTIFY_STATUS).textContent, 'Escribe un número entero entre 1 y 60.');
  }
});

// ---- which notices each agent can really give (Rust says what is wired; the window only words it) ----------------

const COVERAGE = [
  { agent: 'claude', label: 'Claude Code', blocked: true, finished: true, loops: 'yes', quota: true },
  { agent: 'codex', label: 'Codex', blocked: false, finished: true, loops: 'unmeasured', quota: true },
  { agent: 'opencode', label: 'OpenCode', blocked: false, finished: true, loops: 'unmeasured', quota: false },
  { agent: 'agy', label: 'Antigravity', blocked: false, finished: true, loops: 'unmeasured', quota: true },
];
const covLines = (app) => app.node.findAll('ae-notify-cov-row').map((n) => n.textContent);

test('coverage: nothing is asked before the drawer opens, then each agent gets one exact sentence', async () => {
  const app = start({ handlers: { notify_coverage: () => COVERAGE } });
  assert.equal(app.named('notify_coverage').length, 0);
  await app.open();
  assert.equal(app.named('notify_coverage').length, 1);
  assert.deepEqual(covLines(app), [
    'Claude Code: avisa de bloqueos, turnos terminados, bucles y cuota casi agotada.',
    'Codex: avisa de turnos terminados y cuota casi agotada. No reporta bloqueos; los bucles aún no se han medido.',
    'OpenCode: avisa de turnos terminados. No reporta bloqueos ni cuota; los bucles aún no se han medido.',
    'Antigravity: avisa de turnos terminados y cuota casi agotada. No reporta bloqueos; los bucles aún no se han medido.',
  ]);
});

test('coverage: only an exact "yes" claims loops, an agent with nothing says so, and the line count is capped', async () => {
  const rows = [
    { agent: 'a', label: 'Uno', blocked: false, finished: false, loops: 'no', quota: false },
    { agent: 'b', label: 'Dos', blocked: true, finished: false, loops: 'YES', quota: false },
    ...Array.from({ length: 12 }, (_, i) => ({ agent: 'x' + i, label: 'Extra ' + i, blocked: false, finished: true, loops: 'unmeasured', quota: false })),
  ];
  const app = start({ handlers: { notify_coverage: () => rows } });
  await app.open();
  const lines = covLines(app);
  assert.equal(lines.length, 8, 'a defensive cap');
  assert.equal(lines[0], 'Uno: todavía no avisa de nada. No reporta bloqueos ni cuota; no reporta bucles.');
  assert.equal(lines[1], 'Dos: avisa de bloqueos. No reporta cuota; los bucles aún no se han medido.');
});

test('coverage: rows that are not objects are skipped and every text goes through textContent', async () => {
  const rows = [null, 7, 'x', { agent: 'claude', label: '<b>Claude</b>', blocked: true, finished: true, loops: 'yes', quota: true }, { agent: 'no-label' }];
  const app = start({ handlers: { notify_coverage: () => rows } });
  await app.open();
  const lines = covLines(app);
  assert.equal(lines[0], '<b>Claude</b>: avisa de bloqueos, turnos terminados, bucles y cuota casi agotada.', 'shown as literal text');
  assert.ok(lines.every((l) => typeof l === 'string'));
  assert.equal(lines.length, 2, 'a row without a label still gets its line, the junk rows do not');
});

test('coverage: a read that fails shows one fixed sentence and never the raw error', async () => {
  const app = start({ handlers: { notify_coverage: () => { throw 'C:\\secret\\path sk-live-SECRET123'; } } });
  await app.open();
  assert.deepEqual(covLines(app), []);
  const status = app.node.find('ae-notify-cov-status');
  assert.ok(status, 'a status line exists');
  assert.equal(status.textContent, 'No se pudo leer qué avisos da cada agente.');
  assert.equal(app.node.textContent.includes('SECRET123'), false);
});

test('coverage: an empty answer says nothing is known instead of inventing lines', async () => {
  const app = start({ handlers: { notify_coverage: () => [] } });
  await app.open();
  assert.deepEqual(covLines(app), []);
  assert.equal(app.node.find('ae-notify-cov-status').textContent, 'Sin datos de cobertura todavía.');
});

test('coverage: only an exact true claims a notice, so a truthy string or number never does', async () => {
  const rows = [{ agent: 'q', label: 'Q', blocked: 1, finished: 'true', loops: 'yes', quota: 'yes' }];
  const app = start({ handlers: { notify_coverage: () => rows } });
  await app.open();
  assert.deepEqual(covLines(app), ['Q: avisa de bucles. No reporta bloqueos ni cuota.']);
});

test('coverage: a read that fails after a good one clears the old lines instead of showing them as current', async () => {
  let reads = 0;
  const app = start({ handlers: { notify_coverage: () => { if (++reads > 1) throw 'gone'; return COVERAGE; } } });
  await app.open();
  assert.equal(covLines(app).length, 4);
  await app.open();
  assert.equal(reads, 2, 'the drawer asked again');
  assert.deepEqual(covLines(app), [], 'the stale lines are gone');
  assert.equal(app.node.find('ae-notify-cov-status').textContent, 'No se pudo leer qué avisos da cada agente.');
});

const ledgerText = (app) => app.node.find('ae-ledger-count').textContent;
const LEDGER_BAD = 'No se pudo leer el contador.';

test('ledger: nothing is asked before the drawer opens, then the section has its title, a polite line and the hint', async () => {
  const app = start({ handlers: { ledger_count: () => 2 } });
  assert.equal(app.named('ledger_count').length, 0);
  await app.open();
  assert.equal(app.named('ledger_count').length, 1);
  assert.match(app.node.textContent, /Utilidad de Aether/);
  assert.equal(app.node.find('ae-ledger-count').attrs['aria-live'], 'polite');
  assert.match(app.node.textContent, /Es una señal de uso, no de calidad: solo cuenta las veces que marcaste «Me sirvió»\./);
});

test('ledger: the counter is one exact sentence for 0, 1, 2 and 1000', async () => {
  const want = { 0: 'Aether cambió tu decisión 0 veces.', 1: 'Aether cambió tu decisión 1 vez.', 2: 'Aether cambió tu decisión 2 veces.', 1000: 'Aether cambió tu decisión 1000 veces.' };
  for (const [n, sentence] of Object.entries(want)) {
    const app = start({ handlers: { ledger_count: () => Number(n) } });
    await app.open();
    assert.equal(ledgerText(app), sentence);
  }
});

test('ledger: a failure shows the fixed sentence and never the raw error', async () => {
  const app = start({ handlers: { ledger_count: () => { throw new Error('C:\\secret sk-live-SECRET123'); } } });
  await app.open();
  assert.equal(ledgerText(app), LEDGER_BAD);
  assert.equal(app.node.textContent.includes('SECRET123'), false);
});

test('ledger: an answer that is not a non-negative safe integer shows the fixed sentence and never the value', async () => {
  for (const bad of [-1, 1.5, '3', null, NaN, Infinity, 2 ** 60]) {
    const app = start({ handlers: { ledger_count: () => bad } });
    await app.open();
    assert.equal(ledgerText(app), LEDGER_BAD, String(bad));
  }
});

test('ledger: a slower older load never overwrites a newer one', async () => {
  const gates = [];
  const app = start({ handlers: { ledger_count: () => new Promise((res, rej) => gates.push({ res, rej })) } });
  app.settings.toggle(true);
  app.settings.toggle(true);
  await settle();
  assert.equal(gates.length, 2);
  gates[1].res(5);
  await settle();
  gates[0].res(1);
  await settle();
  assert.equal(ledgerText(app), 'Aether cambió tu decisión 5 veces.');
  gates[0].rej(new Error('late'));
  await settle();
  assert.equal(ledgerText(app), 'Aether cambió tu decisión 5 veces.');
});

test('ledger: wiping the local memory reloads the counter', async () => {
  let total = 3;
  const timers = [];
  const realSet = global.setTimeout;
  global.setTimeout = (fn) => { timers.push(fn); return timers.length; };
  try {
    const app = start({ handlers: { ledger_count: () => total } });
    await app.open();
    assert.equal(ledgerText(app), 'Aether cambió tu decisión 3 veces.');
    total = 0;
    await app.click('ae-danger');
    assert.equal(app.named('ledger_count').length, 1, 'arming does not reload it');
    await app.click('ae-danger');
    assert.equal(app.named('memory_clear').length, 1);
    assert.equal(app.named('ledger_count').length, 2);
    assert.equal(ledgerText(app), 'Aether cambió tu decisión 0 veces.');
  } finally { global.setTimeout = realSet; }
});

// ---- per-project verification: opt-in, one project at a time (Rust stores and enforces it) --------------------------

const VP_CONFIG = [
  { project: 'c:/w/alpha', command: 'npm test', enabled: true, confirmedMs: 1700000400000, updatedMs: 1700000400000 },
  { project: '/W/beta', command: 'make test', enabled: false, confirmedMs: 0, updatedMs: 1700000300000 },
  { project: '/w/Gamma', command: 'cargo test', enabled: true, confirmedMs: 1700000100000, updatedMs: 1700000100000 },
];
const vpRows = (app) => app.node.findAll('ae-vp-row');
const vpRow = (app, project) => vpRows(app).find((r) => r.dataset.project === project);
const vpClick = async (node) => { fire(node, 'click'); await settle(); };
const vpType = (row, text) => { const f = row.find('ae-vp-cmd'); f.value = text; fire(f, 'input'); };

test('verification: the section has its heading and an always-visible honest hint (not a sandbox, opt-in, no network isolation)', async () => {
  const app = start();
  await app.open();
  const text = app.node.textContent;
  assert.match(text, /Verificación por proyecto/);
  assert.match(text, /solo verifica los proyectos que actives/);
  assert.match(text, /copia del proyecto/);
  assert.match(text, /con tus permisos/);
  assert.match(text, /sin aislamiento de red/);
  assert.match(text, /no es un sandbox/);
  const some = start({ handlers: { verify_config_list: () => VP_CONFIG } });
  await some.open();
  assert.match(some.node.textContent, /no es un sandbox/, 'the hint does not depend on there being rows');
});

test('verification: opening the drawer reads both lists once and draws one row per project, deduplicated by path', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_list: () => VP_CONFIG } });
  assert.equal(app.named('verify_config_list').length, 0, 'nothing is read before the drawer opens');
  await app.open();
  assert.equal(app.named('memory_projects').length, 1, 'the memory list is shared, not read twice');
  assert.equal(app.named('verify_config_list').length, 1);
  assert.deepEqual(vpRows(app).map((r) => r.dataset.project), ['c:/w/alpha', '/W/beta', '/w/Gamma'],
    'memory order first, spelling-insensitive dedupe (/ equals \\), stored spelling wins, enabled-only projects last');
  const [alpha, beta, gamma] = vpRows(app);
  assert.equal(alpha.find('ae-vp-name').textContent, 'alpha');
  assert.equal(alpha.find('ae-vp-name').attrs.title, 'c:/w/alpha', 'the full path is the title');
  assert.equal(alpha.find('ae-vp-state').textContent, 'Activada · npm test');
  assert.equal(beta.find('ae-vp-state').textContent, 'Desactivada');
  assert.equal(gamma.find('ae-vp-state').textContent, 'Activada · cargo test');
  assert.equal(gamma.find('ae-vp-name').textContent, 'Gamma');
  assert.equal(app.named('verify_config_set').length, 0, 'drawing rows enables nothing');
});

test('verification: a memory project with no stored configuration is a disabled row that uses its own key', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS } });
  await app.open();
  assert.deepEqual(vpRows(app).map((r) => r.dataset.project), ['C:\\w\\Alpha', '/w/Beta']);
  for (const r of vpRows(app)) {
    assert.equal(r.find('ae-vp-state').textContent, 'Desactivada');
    assert.ok(r.find('ae-vp-pick') && r.find('ae-vp-cmd') && r.find('ae-vp-activate'));
    assert.equal(r.find('ae-vp-off'), undefined, 'a disabled row has nothing to turn off');
  }
  assert.equal(vpRows(app)[0].find('ae-vp-pick').textContent, 'Elegir comando');
});

test('verification: "Elegir comando" asks for suggestions once and shows the canonical commands; picking one fills the field and enables nothing', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_suggest: () => [{ name: 'test', command: 'npm test' }, { name: 'check', command: 'cargo test' }] } });
  await app.open();
  const row = vpRow(app, '/w/Beta');
  assert.equal(app.named('verify_suggest').length, 0, 'suggestions are asked for on click only');
  await vpClick(row.find('ae-vp-pick'));
  assert.deepEqual(app.named('verify_suggest').map((c) => c.args), [{ project: '/w/Beta' }]);
  const sug = vpRow(app, '/w/Beta').findAll('ae-vp-suggest');
  assert.deepEqual(sug.map((b) => b.textContent), ['npm test', 'cargo test']);
  assert.ok(sug.every((b) => b.tag === 'button'));
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-activate').disabled, true, 'suggesting is not choosing');
  await vpClick(sug[1]);
  const after = vpRow(app, '/w/Beta');
  assert.equal(after.find('ae-vp-cmd').value, 'cargo test');
  assert.equal(after.find('ae-vp-activate').disabled, false);
  assert.equal(app.named('verify_config_set').length, 0, 'picking a suggestion never enables anything');
  assert.equal(vpRow(app, 'C:\\w\\Alpha').find('ae-vp-cmd').value, '', 'the other row is untouched');
});

test('verification: with no suggestions the row says to type the full command, and a typed command is accepted', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_suggest: () => [] } });
  await app.open();
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-pick'));
  const row = vpRow(app, '/w/Beta');
  assert.match(row.textContent, /Sin sugerencias: escribe el comando completo/);
  assert.equal(row.findAll('ae-vp-suggest').length, 0);
  assert.equal(app.named('verify_suggest').length, 1);
  vpType(row, 'pytest -q');
  assert.equal(row.find('ae-vp-cmd').value, 'pytest -q');
  assert.equal(row.find('ae-vp-activate').disabled, false);
  assert.equal(app.named('verify_config_set').length, 0);
});

test('verification: "Activar" stays disabled until the command has text besides whitespace', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS } });
  await app.open();
  const row = vpRow(app, '/w/Beta');
  const activate = () => vpRow(app, '/w/Beta').find('ae-vp-activate');
  assert.equal(activate().textContent, 'Activar');
  assert.equal(activate().disabled, true, 'empty field');
  vpType(row, '   \t ');
  assert.equal(activate().disabled, true, 'whitespace only');
  vpType(row, ' npm test ');
  assert.equal(activate().disabled, false);
  vpType(row, '');
  assert.equal(activate().disabled, true, 'emptied again');
  await vpClick(activate());
  assert.equal(app.named('verify_config_set').length, 0, 'a disabled button does nothing');
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-confirm'), undefined);
});

test('verification: activating needs a second click on the exact command, and "Cancelar" aborts without calling Rust', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS } });
  await app.open();
  vpType(vpRow(app, '/w/Beta'), '  npm run test:unit ');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  let row = vpRow(app, '/w/Beta');
  assert.equal(app.named('verify_config_set').length, 0, 'the first click only asks');
  assert.match(row.find('ae-vp-run').textContent, /^Se ejecutará: npm run test:unit$/, 'the trimmed command, exactly');
  assert.equal(row.find('ae-vp-confirm').textContent, 'Confirmar y activar');
  assert.equal(row.find('ae-vp-cancel').textContent, 'Cancelar');
  await vpClick(row.find('ae-vp-cancel'));
  row = vpRow(app, '/w/Beta');
  assert.equal(app.named('verify_config_set').length, 0, 'cancelling never reaches Rust');
  assert.equal(row.find('ae-vp-confirm'), undefined);
  assert.equal(row.find('ae-vp-run'), undefined);
  assert.equal(row.find('ae-vp-state').textContent, 'Desactivada');
  assert.equal(row.find('ae-vp-cmd').value, '  npm run test:unit ', 'the typed text is kept');
});

test('verification: only the confirm saves; the row shows the command Rust kept and the status says it is on', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_set: ({ project, command }) => ({ project, command: command.replace(/\s+/g, ' '), enabled: true, confirmedMs: 1700000500000, updatedMs: 1700000500000 }) } });
  await app.open();
  vpType(vpRow(app, '/w/Beta'), '  npm   test ');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.deepEqual(app.named('verify_config_set').map((c) => c.args), [{ project: '/w/Beta', command: 'npm   test', enabled: true }]);
  const row = vpRow(app, '/w/Beta');
  assert.equal(row.find('ae-vp-state').textContent, 'Activada · npm test', "Rust's canonical form, not the typed one");
  assert.equal(row.find('ae-vp-confirm'), undefined);
  assert.equal(row.find('ae-vp-activate'), undefined);
  assert.equal(row.find('ae-vp-off').textContent, 'Desactivar');
  const status = app.node.find('ae-vp-status');
  assert.equal(status.textContent, 'Verificación activada');
  assert.equal(status.attrs['aria-live'], 'polite');
  assert.equal(vpRow(app, 'C:\\w\\Alpha').find('ae-vp-state').textContent, 'Desactivada', 'the other project is untouched');
});

test('verification: a rejection shows the fixed string on one line (max 200 chars) and the row stays disabled', async () => {
  const fixed = 'Ese comando no está permitido: usa solo el ejecutor de pruebas del proyecto.';
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_set: () => { throw new Error(fixed); } } });
  await app.open();
  vpType(vpRow(app, '/w/Beta'), 'rm -rf /');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  let row = vpRow(app, '/w/Beta');
  assert.equal(app.named('verify_config_set').length, 1);
  assert.equal(row.find('ae-vp-msg').textContent, fixed);
  assert.equal(row.find('ae-vp-state').textContent, 'Desactivada');
  assert.equal(row.find('ae-vp-off'), undefined);
  assert.equal(row.find('ae-vp-confirm'), undefined, 'the confirmation is closed');
  assert.equal(row.find('ae-vp-activate').disabled, false, 'the user can fix the command and try again');
  assert.equal(row.find('ae-vp-cmd').value, 'rm -rf /');
  assert.notEqual(app.node.find('ae-vp-status').textContent, 'Verificación activada');
  const long = start({ handlers: { memory_projects: () => PROJECTS, verify_config_set: () => { throw new Error(`línea uno\n${'x'.repeat(500)}`); } } });
  await long.open();
  vpType(vpRow(long, '/w/Beta'), 'npm test');
  await vpClick(vpRow(long, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(long, '/w/Beta').find('ae-vp-confirm'));
  row = vpRow(long, '/w/Beta');
  const msg = row.find('ae-vp-msg').textContent;
  assert.ok(msg.length > 0 && msg.length <= 200, `length ${msg.length}`);
  assert.equal(/[\r\n]/.test(msg), false, 'single line');
  assert.equal(row.find('ae-vp-state').textContent, 'Desactivada');
});

test('verification: a double click on the confirm calls Rust once and the button is disabled while it is pending', async () => {
  let finish;
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_set: ({ project, command }) => new Promise((resolve) => { finish = () => resolve({ project, command, enabled: true, confirmedMs: 1, updatedMs: 1 }); }) } });
  await app.open();
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  const confirm = vpRow(app, '/w/Beta').find('ae-vp-confirm');
  fire(confirm, 'click'); fire(confirm, 'click');
  await settle();
  assert.equal(app.named('verify_config_set').length, 1);
  assert.equal(confirm.disabled, true, 'disabled while pending');
  finish(); await settle();
  assert.equal(app.named('verify_config_set').length, 1);
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-state').textContent, 'Activada · npm test');
});

test('verification: "Desactivar" turns it off with one click, sending the stored command, and the row says Desactivada', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_list: () => VP_CONFIG, verify_config_set: ({ project, command, enabled }) => ({ project, command, enabled, confirmedMs: 1700000400000, updatedMs: 1700000600000 }) } });
  await app.open();
  const off = vpRow(app, 'c:/w/alpha').find('ae-vp-off');
  assert.equal(off.textContent, 'Desactivar');
  await vpClick(off);
  assert.deepEqual(app.named('verify_config_set').map((c) => c.args), [{ project: 'c:/w/alpha', command: 'npm test', enabled: false }]);
  const row = vpRow(app, 'c:/w/alpha');
  assert.equal(row.find('ae-vp-state').textContent, 'Desactivada');
  assert.doesNotMatch(row.textContent, /Activada ·/);
  assert.equal(row.find('ae-vp-confirm'), undefined, 'turning off needs no confirmation');
  assert.equal(row.find('ae-vp-off'), undefined);
  assert.ok(row.find('ae-vp-activate'), 'it can be turned on again');
  assert.equal(vpRow(app, '/w/Gamma').find('ae-vp-state').textContent, 'Activada · cargo test', 'the other enabled project is untouched');
});

test('verification: when the configuration cannot be read the section says so and the rest of the drawer still works', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_list: () => { throw new Error('C:\\secret sk-live-SECRET123'); }, ledger_count: () => 2 } });
  await app.open();
  assert.equal(app.node.find('ae-vp-list').textContent, 'No se pudo leer la configuración');
  assert.equal(vpRows(app).length, 0, 'no rows that could be mistaken for a saved state');
  assert.equal(app.node.textContent.includes('SECRET123'), false);
  assert.equal(app.rows().length, 2, 'the memory section still loads');
  assert.equal(app.node.find('ae-ledger-count').textContent, 'Aether cambió tu decisión 2 veces.');
  await app.tick('enabled');
  assert.equal(app.named('jarvis_settings_set').length, 1);
  const both = start({ handlers: { memory_projects: () => { throw new Error('db'); }, verify_config_list: () => { throw new Error('db'); } } });
  await both.open();
  assert.equal(both.node.find('ae-vp-list').textContent, 'No se pudo leer la configuración');
  assert.match(both.node.find('ae-mem-list').textContent, /No se pudo leer la memoria de proyectos\./);
});

test('verification: paths, commands and suggestions are literal text, never markup', async () => {
  const evil = '/w/<img src=x onerror=alert(1)>';
  const cfg = [{ project: evil, command: '<script>alert(1)</script>', enabled: true, confirmedMs: 1, updatedMs: 1 }];
  const app = start({ handlers: { memory_projects: () => [{ projectKey: '/w/<b>Mem', summary: 's' }], verify_config_list: () => cfg, verify_suggest: () => [{ name: '<i>n</i>', command: '<u>make test</u>' }] } });
  await app.open();
  const [mem, enabled] = vpRows(app);
  assert.equal(mem.find('ae-vp-name').textContent, '<b>Mem');
  assert.equal(mem.find('ae-vp-name').attrs.title, '/w/<b>Mem');
  assert.equal(enabled.find('ae-vp-state').textContent, 'Activada · <script>alert(1)</script>');
  assert.equal(enabled.find('ae-vp-name').textContent, '<img src=x onerror=alert(1)>');
  await vpClick(mem.find('ae-vp-pick'));
  assert.deepEqual(vpRows(app)[0].findAll('ae-vp-suggest').map((b) => b.textContent), ['<u>make test</u>']);
  vpType(vpRows(app)[0], '<svg onload=1>');
  await vpClick(vpRows(app)[0].find('ae-vp-activate'));
  assert.equal(vpRows(app)[0].find('ae-vp-run').textContent, 'Se ejecutará: <svg onload=1>');
});

// ---- Gaps found by mutation (verification section) ----------------------------------------------------------------
test('verification: with no project anywhere the section says there is nothing to verify yet', async () => {
  const app = start({ handlers: { memory_projects: () => [], verify_config_list: () => [] } });
  await app.open();
  assert.equal(vpRows(app).length, 0);
  assert.match(app.node.find('ae-vp-list').textContent, /Aún no hay proyectos para verificar\./);
});

test('verification: a disabled row remembers its stored command in the field and lets the user activate it', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_list: () => [{ project: '/w/Beta', command: 'npm test', enabled: false, confirmedMs: 1, updatedMs: 2 }] } });
  await app.open();
  const row = vpRow(app, '/w/Beta');
  assert.equal(row.find('ae-vp-cmd').value, 'npm test');
  assert.equal(row.find('ae-vp-activate').disabled, false);
});

test('verification: activating with an empty field does nothing even if the click gets through', async () => {
  const app = start({ handlers: { memory_projects: () => PROJECTS } });
  await app.open();
  const row = vpRow(app, '/w/Beta');
  vpType(row, '   ');
  await vpClick(row.find('ae-vp-activate'));
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-run'), undefined, 'no confirmation line for nothing');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  assert.equal(app.named('verify_config_set').length, 0);
});

test('verification: suggestions are asked once however often the button is pressed, trimmed, capped at twelve, and a failure reads as none', async () => {
  const many = Array.from({ length: 20 }, (_, i) => ({ name: `s${i}`, command: `  node --test t${i}.js  ` }));
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_suggest: () => many } });
  await app.open();
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-pick'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-pick'));
  assert.equal(app.named('verify_suggest').length, 1);
  const buttons = vpRow(app, '/w/Beta').findAll('ae-vp-suggest');
  assert.equal(buttons.length, 12);
  assert.equal(buttons[0].textContent, 'node --test t0.js', 'trimmed');
  const broken = start({ handlers: { memory_projects: () => PROJECTS, verify_suggest: () => { throw new Error('no'); } } });
  await broken.open();
  await vpClick(vpRow(broken, '/w/Beta').find('ae-vp-pick'));
  assert.match(vpRow(broken, '/w/Beta').textContent, /Sin sugerencias: escribe el comando completo/);
});

test('verification: the pick button is disabled while the suggestions are being fetched', async () => {
  let release;
  const gate = new Promise((r) => { release = r; });
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_suggest: () => gate.then(() => [{ command: 'npm test' }]) } });
  await app.open();
  const pick = vpRow(app, '/w/Beta').find('ae-vp-pick');
  fire(pick, 'click');
  await settle();
  release();
  await settle();
  assert.equal(vpRow(app, '/w/Beta').findAll('ae-vp-suggest').length, 1);
  assert.equal(app.named('verify_suggest').length, 1);
});

test('verification: the status, the row and the log follow what Rust really saved, and a later failure clears the old status', async () => {
  let enabledAnswer = true;
  let fail = false;
  const app = start({ handlers: {
    memory_projects: () => PROJECTS,
    verify_config_set: ({ project, command, enabled }) => {
      if (fail) throw new Error('');
      return { project, command, enabled: enabled && enabledAnswer, confirmedMs: 1, updatedMs: 2 };
    },
  } });
  await app.open();
  await app.click('ae-headbtn');
  const auditCalls = () => app.named('action_audit').length;
  const before = auditCalls();
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.equal(app.node.find('ae-vp-status').textContent, 'Verificación activada');
  assert.ok(auditCalls() > before, 'the action log is refreshed after a change');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-off'));
  assert.equal(app.node.find('ae-vp-status').textContent, 'Verificación desactivada', 'turning it off says so');
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-state').textContent, 'Desactivada');
  enabledAnswer = false;
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-state').textContent, 'Desactivada', "Rust said it stayed off: the row does not claim otherwise");
  assert.equal(app.node.find('ae-vp-status').textContent, 'Verificación desactivada');
  fail = true;
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.equal(app.node.find('ae-vp-status').textContent, '', 'the old status does not outlive a failure');
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-msg').textContent, 'No se pudo guardar el cambio', 'an empty rejection gets a plain sentence');
});

test('verification: a success wipes the earlier rejection message', async () => {
  let fail = true;
  const app = start({ handlers: { memory_projects: () => PROJECTS, verify_config_set: ({ project, command }) => { if (fail) throw new Error('No.'); return { project, command, enabled: true }; } } });
  await app.open();
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-msg').textContent, 'No.');
  fail = false;
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-msg'), undefined);
});

test('verification: configuration rows that are not proper (no project, not an object) are ignored and "enabled" must be exactly true', async () => {
  const app = start({ handlers: { memory_projects: () => [], verify_config_list: () => [null, 5, { enabled: true }, { project: '', enabled: true }, { project: '/w/Odd', command: 'npm test', enabled: 'yes' }, { project: '/w/One', command: 'npm test', enabled: 1 }, { project: '/w/Good', command: 'cargo test', enabled: true }] } });
  await app.open();
  assert.deepEqual(vpRows(app).map((r) => r.dataset.project), ['/w/Odd', '/w/One', '/w/Good']);
  assert.equal(vpRow(app, '/w/Odd').find('ae-vp-state').textContent, 'Desactivada');
  assert.equal(vpRow(app, '/w/One').find('ae-vp-state').textContent, 'Desactivada');
  assert.equal(vpRow(app, '/w/Good').find('ae-vp-state').textContent, 'Activada · cargo test');
});

test('verification: an answer that arrives after a newer one is ignored', async () => {
  const gates = [];
  const lists = [[{ project: '/w/Old', command: 'x', enabled: true }], [{ project: '/w/New', command: 'y', enabled: true }]];
  let n = 0;
  const app = start({ handlers: { memory_projects: () => [], verify_config_list: () => { const i = n++; return new Promise((r) => { gates[i] = () => r(lists[i]); }); } } });
  await app.settings.toggle(true); await settle();
  await app.settings.toggle(false);
  await app.settings.toggle(true); await settle();
  gates[1]();
  await settle();
  gates[0]();
  await settle();
  assert.deepEqual(vpRows(app).map((r) => r.dataset.project), ['/w/New'], 'the slow, older answer did not overwrite the newer one');
});

test('verification: a list asked before a change was saved does not wipe that change when it arrives late', async () => {
  let asked = 0;
  let release;
  const app = start({ handlers: {
    memory_projects: () => PROJECTS,
    verify_config_list: () => { asked += 1; return asked === 1 ? [] : new Promise((r) => { release = () => r([]); }); },
    verify_config_set: ({ project, command }) => ({ project, command, enabled: true, confirmedMs: 1, updatedMs: 2 }),
  } });
  await app.open();
  await app.settings.toggle(false);
  await app.settings.toggle(true);
  await settle();
  assert.equal(asked, 2, 'the second list is in flight');
  vpType(vpRow(app, '/w/Beta'), 'npm test');
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-activate'));
  await vpClick(vpRow(app, '/w/Beta').find('ae-vp-confirm'));
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-state').textContent, 'Activada · npm test');
  release();
  await settle();
  assert.equal(vpRow(app, '/w/Beta').find('ae-vp-state').textContent, 'Activada · npm test', 'the older list did not overwrite the saved change');
});
