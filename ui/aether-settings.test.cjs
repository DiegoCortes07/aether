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
  const app = start({ handlers: { action_audit: () => AUDIT } });
  await app.open();
  assert.equal(app.named('action_audit').length, 0, 'nothing is read until it is opened');
  assert.equal(app.node.find('ae-audit').hidden, true);
  assert.match(app.node.textContent, /El registro de acciones se conserva aunque borres la memoria\./);
  await app.click('ae-headbtn');
  assert.deepEqual(app.named('action_audit')[0].args, { limit: 50 });
  const rows = app.node.findAll('ae-audit-row');
  assert.deepEqual(rows.map((r) => r.dataset.status), ['rejected', 'ok']);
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
