// Hiding and deleting agents in the desktop window (odd/tasks/aether-agent-control.md, S5): the flags live in the
// backend (hide_agent / unhide_agent / delete_agent / list_hidden_agents), the window reads the sessions again so the
// agent leaves every view at once, and what is hidden can be shown again.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { startApp, ev } = require('./app-harness.cjs');

/** A backend that keeps the flags the way Rust does: the listing it returns never holds a hidden session. */
function backend(sessions) {
  const flags = new Map(); // sessionId -> deleted
  const events = sessions.map((id) => ev({ sessionId: id, text: `texto de ${id}` }));
  const log = [];
  const commands = {
    get_recent: () => events.filter((e) => !flags.has(e.sessionId)),
    list_hidden_agents: () => [...flags].map(([sessionId, deleted]) => ({ sessionId, hiddenAt: 1, deleted })),
    hide_agent: ({ sessionId }) => { log.push(`hide ${sessionId}`); flags.set(sessionId, flags.get(sessionId) || false); },
    unhide_agent: ({ sessionId }) => { log.push(`unhide ${sessionId}`); return flags.delete(sessionId); },
    delete_agent: ({ sessionId }) => { log.push(`delete ${sessionId}`); flags.set(sessionId, true); return { records: 1, digests: 0, receipts: 0 }; },
  };
  return { commands, log, flags };
}

const tick = () => new Promise((resolve) => setImmediate(resolve));
const act = (app, name) => app.view.querySelectorAll('.sc-act').find((n) => n.textContent === name);
const click = async (app, node) => { assert.ok(node, 'the control exists'); node.handlers.click({ currentTarget: node }); await tick(); await tick(); app.flush(); };
const disclosure = (app) => app.view.querySelectorAll('button').find((n) => /^Ocultos \(\d+\)$/.test(n.textContent));

test('Ocultar flags the agent in the backend and drops it from the window at once', async () => {
  const b = backend(['alfa', 'beta']);
  const app = await startApp({ events: b.commands.get_recent(), commands: b.commands });
  assert.match(app.view.textContent, /texto de alfa/);
  assert.equal(disclosure(app), undefined, 'nothing hidden: no disclosure');
  await click(app, act(app, 'Ocultar'));
  assert.deepEqual(b.log.length, 1);
  assert.match(b.log[0], /^hide (alfa|beta)$/);
  const hidden = b.log[0].split(' ')[1];
  assert.doesNotMatch(app.view.textContent, new RegExp(`texto de ${hidden}`), 'the card is gone');
  assert.match(app.view.textContent, /texto de (alfa|beta)/, 'the other agent stays');
  assert.ok(app.calls.filter(([name]) => name === 'get_recent').length >= 2, 'the sessions were read again');
  assert.match(disclosure(app).textContent, /Ocultos \(1\)/);
});

test('Ocultos (n) lists what is hidden and Mostrar restores it', async () => {
  const b = backend(['alfa']);
  const app = await startApp({ events: b.commands.get_recent(), commands: b.commands });
  await click(app, act(app, 'Ocultar'));
  assert.doesNotMatch(app.view.textContent, /texto de alfa/);
  assert.doesNotMatch(app.view.textContent, /alfa · oculto/, 'the list is folded until opened');
  await click(app, disclosure(app));
  assert.match(app.view.textContent, /alfa · oculto/);
  const show = app.view.querySelectorAll('button').find((n) => n.textContent === 'Mostrar');
  await click(app, show);
  assert.deepEqual(b.log, ['hide alfa', 'unhide alfa']);
  assert.match(app.view.textContent, /texto de alfa/, 'the agent is back');
  assert.equal(disclosure(app), undefined, 'nothing left hidden: the disclosure goes away');
});

test('Borrar asks first, Conservar leaves everything, and the yes deletes and says what it never touches', async () => {
  const b = backend(['alfa']);
  const app = await startApp({ events: b.commands.get_recent(), commands: b.commands });
  await click(app, act(app, 'Borrar'));
  assert.deepEqual(b.log, [], 'asking deletes nothing');
  assert.match(app.view.textContent, /¿Borrar este agente\?.*No borra archivos de otras herramientas ni detiene su proceso/);
  await click(app, app.view.querySelectorAll('button').find((n) => n.textContent === 'Conservar'));
  assert.deepEqual(b.log, []);
  assert.doesNotMatch(app.view.textContent, /¿Borrar este agente\?/);
  assert.match(app.view.textContent, /texto de alfa/);

  await click(app, act(app, 'Borrar'));
  await click(app, app.view.querySelectorAll('button').find((n) => n.textContent === 'Borrar' && n.className.includes('term-confirm-yes')));
  assert.deepEqual(b.log, ['delete alfa']);
  assert.doesNotMatch(app.view.textContent, /texto de alfa/);
  await click(app, disclosure(app));
  assert.match(app.view.textContent, /alfa · borrado/);
  assert.equal(app.view.querySelectorAll('button').find((n) => n.textContent === 'Mostrar'), undefined, 'a deleted agent cannot be shown: its data is gone');
});

test('the AETHER party-panel chip tells the window to read the sessions again', async () => {
  const b = backend(['alfa']);
  const app = await startApp({ events: b.commands.get_recent(), commands: b.commands, aether: true });
  const before = app.calls.filter(([name]) => name === 'get_recent').length;
  b.commands.hide_agent({ sessionId: 'alfa' }); // the chip's own invoke happened in aether.js; the window is only told
  await app.aetherDeps.onAgentsChanged();
  app.flush();
  assert.ok(app.calls.filter(([name]) => name === 'get_recent').length > before);
  assert.doesNotMatch(app.view.textContent, /texto de alfa/);
  assert.match(disclosure(app).textContent, /Ocultos \(1\)/);
});
