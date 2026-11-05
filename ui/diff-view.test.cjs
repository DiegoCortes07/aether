const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { Node, startApp, ev } = require('./app-harness.cjs');

// The diff drawer: what a session changed in one file, GitHub style (line numbers, +green / -red),
// with a button that opens the file in the editor. Rust owns the diff and the path checks; this only draws.
const DiffView = require('./diff-view.js');

const el = (tag, cls, text) => { const n = new Node(tag); n.className = cls || ''; if (text != null) n.textContent = text; return n; };
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
const fire = (n, name, extra = {}) => n.handlers[name]?.({ preventDefault() {}, ...extra });

const line = (kind, old, neu, text) => ({ kind, old, new: neu, text });
const MODIFIED = {
  path: 'src/a.rs', state: 'modified', additions: 3, deletions: 2, truncated: false, firstLine: 12,
  hunks: [
    { header: '@@ -10,3 +10,4 @@ fn main', lines: [line('ctx', 10, 10, 'let a = 1;'), line('del', 11, null, 'let b = 2;'), line('add', null, 11, 'let b = 3;'), line('add', null, 12, 'let c = 4;'), line('meta', null, null, '\\ No newline at end of file')] },
    { header: '@@ -40 +41 @@', lines: [line('del', 40, null, 'old'), line('add', null, 41, 'new')] },
  ],
};
const state = (s, extra = {}) => ({ path: 'src/a.rs', state: s, additions: 0, deletions: 0, truncated: false, firstLine: null, hunks: [], ...extra });

function start(handlers = {}) {
  const calls = [];
  const defaults = { file_diff: () => MODIFIED, open_in_editor: () => null };
  const call = async (name, args) => { calls.push({ name, args }); return (handlers[name] || defaults[name])(args); };
  const view = DiffView.create({ el, call });
  const q = (cls) => view.node.querySelector(`.${cls}`);
  const qa = (cls) => view.node.querySelectorAll(`.${cls}`);
  return { view, calls, q, qa, named: (n) => calls.filter((c) => c.name === n),
    async open(path = 'src/a.rs', extra = {}) { view.open({ project: 'C:/work/app', path, ...extra }); await settle(); } };
}

test('the drawer is closed, labelled, and is not a modal trap', () => {
  const app = start();
  assert.equal(app.view.node.hidden, true);
  assert.equal(app.view.node.attrs.role, 'dialog');
  assert.match(app.view.node.attrs['aria-label'], /Cambios/);
  assert.equal(app.view.node.attrs['aria-modal'], 'false');
  assert.equal(app.view.isOpen(), false);
});

test('opening asks Rust for that file of that project and shows the path, state and totals', async () => {
  const app = start();
  await app.open();
  assert.deepEqual(app.named('file_diff').map((c) => c.args), [{ project: 'C:/work/app', path: 'src/a.rs' }]);
  assert.equal(app.view.node.hidden, false);
  assert.equal(app.q('dv-path').textContent, 'src/a.rs');
  assert.match(app.q('dv-state').textContent, /modificado/i);
  assert.equal(app.q('dv-add').textContent, '+3');
  assert.equal(app.q('dv-del').textContent, '−2');
});

test('every diff line is a row with both line numbers, a sign and its text', async () => {
  const app = start();
  await app.open();
  const rows = app.qa('dv-row');
  assert.equal(rows.length, 7);
  const cell = (row, cls) => row.querySelector(`.${cls}`).textContent;
  assert.deepEqual([rows[0].dataset.kind, cell(rows[0], 'dv-old'), cell(rows[0], 'dv-new'), cell(rows[0], 'dv-sign'), cell(rows[0], 'dv-code')], ['ctx', '10', '10', '', 'let a = 1;']);
  assert.deepEqual([rows[1].dataset.kind, cell(rows[1], 'dv-old'), cell(rows[1], 'dv-new'), cell(rows[1], 'dv-sign'), cell(rows[1], 'dv-code')], ['del', '11', '', '-', 'let b = 2;']);
  assert.deepEqual([rows[2].dataset.kind, cell(rows[2], 'dv-old'), cell(rows[2], 'dv-new'), cell(rows[2], 'dv-sign')], ['add', '', '11', '+']);
  assert.equal(rows[4].dataset.kind, 'meta');
  assert.deepEqual(app.qa('dv-hunk').map((h) => h.textContent), ['@@ -10,3 +10,4 @@ fn main', '@@ -40 +41 @@']);
});

test('what the file says is text, never markup', async () => {
  const evil = '<img src=x onerror=alert(1)>';
  const app = start({ file_diff: () => ({ ...MODIFIED, path: evil, hunks: [{ header: evil, lines: [line('add', null, 1, evil)] }] }) });
  await app.open(evil);
  assert.equal(app.q('dv-code').textContent, evil);
  assert.equal(app.q('dv-path').textContent, evil);
});

test('each state without a diff says plainly why', async () => {
  const cases = [
    ['unchanged', /Sin cambios sin commitear/],
    ['notRepo', /no es un repositorio git/],
    ['missing', /ya no existe/],
    ['binary', /binario/],
    ['tooLarge', /demasiado grande/],
    ['notUtf8', /no está en UTF-8/],
    ['filtered', /filtro de git.*no ejecuta filtros/],
    ['ignored', /Git ignora este archivo.*no muestra su contenido/],
  ];
  for (const [s, want] of cases) {
    const app = start({ file_diff: () => state(s) });
    await app.open();
    assert.match(app.q('dv-msg').textContent, want, s);
    assert.equal(app.qa('dv-row').length, 0, s);
  }
});

test('a deleted file and an untracked one are named, a cut diff says how much is shown', async () => {
  const del = start({ file_diff: () => ({ ...MODIFIED, state: 'deleted', additions: 0, deletions: 2 }) });
  await del.open();
  assert.match(del.q('dv-state').textContent, /eliminado/i);
  const fresh = start({ file_diff: () => ({ ...MODIFIED, state: 'untracked' }) });
  await fresh.open();
  assert.match(fresh.q('dv-state').textContent, /sin seguimiento|nuevo/i);
  const cut = start({ file_diff: () => ({ ...MODIFIED, truncated: true }) });
  await cut.open();
  assert.match(cut.q('dv-note').textContent, /primeras 7 líneas/);
});

test('a failing request is shown as an error and a slow old answer never overwrites a newer file', async () => {
  const bad = start({ file_diff: () => { throw 'Ese archivo está fuera del proyecto.'; } });
  await bad.open();
  assert.match(bad.q('dv-msg').textContent, /No se pudo cargar el diff: Ese archivo está fuera del proyecto\./);
  assert.equal(bad.q('dv-msg').attrs.role, 'alert');

  let release;
  const slow = new Promise((r) => { release = r; });
  const app = start({ file_diff: ({ path }) => (path === 'old.rs' ? slow : { ...MODIFIED, path }) });
  app.view.open({ project: 'C:/work/app', path: 'old.rs' });
  app.view.open({ project: 'C:/work/app', path: 'new.rs' });
  await settle();
  release({ ...MODIFIED, path: 'old.rs', hunks: [{ header: 'stale', lines: [line('add', null, 1, 'STALE')] }] });
  await settle();
  assert.equal(app.q('dv-path').textContent, 'new.rs');
  assert.ok(!app.view.node.textContent.includes('STALE'));
});

test('the editor button sends the first changed line and reports the outcome', async () => {
  const app = start();
  await app.open();
  const button = app.q('dv-editor');
  assert.equal(button.tag, 'button');
  assert.equal(button.textContent, 'Abrir en Editor');
  fire(button, 'click'); await settle();
  assert.deepEqual(app.named('open_in_editor').map((c) => c.args), [{ project: 'C:/work/app', path: 'src/a.rs', line: 12 }]);
  assert.match(app.q('dv-editor-status').textContent, /Abriendo en el editor/);
  assert.equal(button.disabled, false, 'usable again');

  const failing = start({ open_in_editor: () => { throw 'No se encontró Visual Studio Code (el comando «code»). Instálalo o añádelo al PATH.'; } });
  await failing.open();
  fire(failing.q('dv-editor'), 'click'); await settle();
  assert.match(failing.q('dv-editor-status').textContent, /No se encontró Visual Studio Code/);
  assert.equal(failing.q('dv-editor-status').attrs.role, 'alert');
});

test('a file that is gone cannot be opened in the editor, one that never changed still can', async () => {
  for (const s of ['missing', 'deleted']) {
    const app = start({ file_diff: () => state(s) });
    await app.open();
    assert.equal(app.q('dv-editor').disabled, true, s);
  }
  const same = start({ file_diff: () => state('unchanged') });
  await same.open();
  assert.equal(same.q('dv-editor').disabled, false);
  fire(same.q('dv-editor'), 'click'); await settle();
  assert.equal(same.named('open_in_editor')[0].args.line, undefined, 'no line when nothing changed');
});

test('closing hides the drawer and gives focus back; Escape closes it too', async () => {
  const app = start();
  let focused = 0;
  const opener = { focus: () => { focused += 1; } };
  await app.open('src/a.rs', { opener });
  fire(app.q('dv-close'), 'click');
  assert.equal(app.view.node.hidden, true);
  assert.equal(focused, 1);
  await app.open('src/a.rs', { opener });
  fire(app.view.node, 'keydown', { key: 'Escape' });
  assert.equal(app.view.isOpen(), false);
  assert.equal(focused, 2);
  await app.open('src/a.rs', { opener });
  fire(app.view.node, 'keydown', { key: 'a' });
  assert.equal(app.view.isOpen(), true, 'other keys do nothing');
});

test('the stylesheet colours additions green and deletions red, in a side drawer above the page', () => {
  const css = fs.readFileSync('ui/style.css', 'utf8');
  assert.match(css, /\.dv\s*\{[^}]*position:\s*fixed/);
  assert.match(css, /\.dv-row\[data-kind="add"\]\s*\{[^}]*background/);
  assert.match(css, /\.dv-row\[data-kind="del"\]\s*\{[^}]*background/);
  assert.match(css, /\.dv-code\s*\{[^}]*white-space:\s*pre/);
});

// ---- wired into the thread -------------------------------------------------------------------------------
const edit = (extra) => ev({ sessionId: 's1', project: 'C:/work/app', ts: Date.now() - 3000, text: undefined, ...extra });
const touching = (project = 'C:/work/app') => [
  edit({ kind: 'prompt', text: 'change a.rs', project }),
  edit({ kind: 'tool.start', tool: 'Edit', detail: 'src/a.rs (+3/-2)', callId: 'e1', project }),
  edit({ kind: 'tool.end', tool: 'Edit', callId: 'e1', status: 'ok', durationMs: 4, project }),
  edit({ kind: 'tool.start', tool: 'Read', detail: 'src/b.rs', callId: 'r1', project }),
  edit({ kind: 'tool.end', tool: 'Read', callId: 'r1', status: 'ok', durationMs: 4, project }),
];

test('a touched file in a card opens its diff with that card\'s project, and focus returns to it', async () => {
  const app = await startApp({ events: touching(), commands: { file_diff: () => MODIFIED } });
  const open = app.view.querySelectorAll('.sc-file-open');
  assert.equal(open.length, 1, 'only written files have a diff to open');
  assert.equal(open[0].textContent, 'src/a.rs');
  assert.equal(open[0].tag, 'button');
  assert.match(open[0].attrs['aria-label'], /Ver cambios de src\/a\.rs/);
  assert.equal(app.view.querySelector('.sc-file').textContent, 'src/a.rs', 'the row still reads as the path');
  open[0].handlers.click();
  await settle();
  const call = app.calls.find(([n]) => n === 'file_diff');
  assert.equal(JSON.stringify(call[1]), '{"project":"C:/work/app","path":"src/a.rs"}');
  const drawer = app.document.body.querySelector('.dv');
  assert.ok(drawer && !drawer.hidden, 'the drawer is part of the page and open');
  assert.equal(drawer.querySelector('.dv-path').textContent, 'src/a.rs');
});

test('without a known project a touched file offers no diff (nothing to compare against)', async () => {
  const app = await startApp({ events: touching(null) });
  assert.equal(app.view.querySelectorAll('.sc-file-open').length, 0);
  assert.deepEqual(app.view.querySelectorAll('.sc-file').filter((n) => n.dataset.k === 'write').map((n) => n.textContent), ['src/a.rs'], 'the file is still listed');
});
