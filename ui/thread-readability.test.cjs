const { test } = require('node:test');
const assert = require('node:assert/strict');
const { startApp, ev } = require('./app-harness.cjs');

// Unit 2 of odd/tasks/aether-experience.md: S6 tables, S7 tool rows, S8 sub-agent progress, S9 project hub.
/** The declaration block of a top-level rule whose selector is exactly `selector`, or '' (a stylesheet guard). */
const cssRule = (css) => (selector) => {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\"=]/g, (c) => `\\${c}`);
  return new RegExp(`^${escaped}\\s*\\{([^}]*)\\}`, 'm').exec(css)?.[1] || '';
};
const reply = async (text, extra = {}) => {
  const app = await startApp({ events: [ev({ sessionId: 's1', text, ...extra })] });
  return app.view;
};

// ---- S6: markdown tables -------------------------------------------------------------------------------
const TABLE = [
  'Resumen del día:',
  '| Agente | Tests | Estado |',
  '|:--|--:|---|',
  '| Claude | 12 | ok |',
  '| Codex | 3 | `fail` |',
  '',
  'Fin.',
].join('\n');

test('a markdown table is drawn as a real table inside a horizontally scrollable wrapper', async () => {
  const view = await reply(TABLE);
  const wrap = view.querySelector('.md-table-wrap');
  assert.ok(wrap, 'wrapper that owns the horizontal scroll');
  const table = wrap.querySelector('.md-table');
  assert.equal(table.tag, 'table');
  assert.deepEqual(table.querySelectorAll('th').map((n) => n.textContent), ['Agente', 'Tests', 'Estado']);
  const rows = table.querySelectorAll('tr');
  assert.equal(rows.length, 3, 'one header row and two body rows');
  assert.deepEqual(rows[1].querySelectorAll('td').map((n) => n.textContent), ['Claude', '12', 'ok']);
  assert.equal(rows[2].querySelectorAll('td')[2].querySelectorAll('.md-code').length, 1, 'inline code inside a cell');
});

test('column alignment comes from the separator row', async () => {
  const view = await reply(TABLE);
  const head = view.querySelectorAll('th');
  assert.deepEqual(head.map((n) => n.dataset.align || ''), ['left', 'right', '']);
  assert.deepEqual(view.querySelectorAll('td').slice(0, 3).map((n) => n.dataset.align || ''), ['left', 'right', '']);
});

test('the paragraph before a table and the text after it stay paragraphs', async () => {
  const view = await reply(TABLE);
  const paragraphs = view.querySelectorAll('.md-p').map((n) => n.textContent);
  assert.ok(paragraphs.includes('Resumen del día:'), paragraphs.join('|'));
  assert.ok(paragraphs.includes('Fin.'));
});

test('an escaped pipe stays in its cell and ragged rows are padded or cut to the header width', async () => {
  const view = await reply(['| a | b |', '|---|---|', '| x \\| y | z |', '| solo |', '| 1 | 2 | 3 |'].join('\n'));
  const rows = view.querySelectorAll('tr');
  assert.deepEqual(rows[1].querySelectorAll('td').map((n) => n.textContent), ['x | y', 'z']);
  assert.deepEqual(rows[2].querySelectorAll('td').map((n) => n.textContent), ['solo', '']);
  assert.deepEqual(rows[3].querySelectorAll('td').map((n) => n.textContent), ['1', '2']);
});

test('a header with no body rows is still a table', async () => {
  const view = await reply('| a | b |\n|---|---|');
  assert.equal(view.querySelectorAll('th').length, 2);
  assert.equal(view.querySelectorAll('td').length, 0);
});

test('lines with pipes that are not a table stay plain text', async () => {
  for (const text of ['a | b | c', '| a | b |\nno separator here', '| a | b |\n|--|\n| 1 | 2 |']) {
    const view = await reply(text);
    assert.equal(view.querySelectorAll('.md-table-wrap').length, 0, JSON.stringify(text));
    assert.match(view.textContent, /a/);
  }
});

test('cell text is never interpreted as markup', async () => {
  const view = await reply('| x |\n|---|\n| <img src=x onerror=alert(1)> |');
  assert.equal(view.querySelectorAll('td')[0].textContent, '<img src=x onerror=alert(1)>');
});

test('lists, code fences and quotes still render as before next to a table', async () => {
  const view = await reply(['- uno', '- dos', '', '| a |', '|---|', '| 1 |', '', '```', 'code', '```', '> cita'].join('\n'));
  assert.equal(view.querySelectorAll('.md-list').length, 1);
  assert.equal(view.querySelectorAll('.md-pre').length, 1);
  assert.equal(view.querySelectorAll('.md-quote').length, 1);
  assert.equal(view.querySelectorAll('.md-table-wrap').length, 1);
});

test('the stylesheet gives tables their own horizontal scroll, a 12px tabular mono face and a darker header', () => {
  const css = require('node:fs').readFileSync('ui/style.css', 'utf8');
  const rule = cssRule(css);
  assert.match(rule('.md-table-wrap'), /overflow-x:\s*auto/);
  assert.match(rule('.md-table-wrap'), /max-width:\s*100%/);
  const table = rule('.md-table');
  assert.match(table, /12px/);
  assert.match(table, /JetBrains Mono/);
  assert.match(table, /Fira Code/);
  assert.match(table, /tabular-nums/);
  assert.match(rule('.md-table th'), /background:/, 'header is tinted');
});

// ---- S7: tool rows ---------------------------------------------------------------------------------------
const LONG = 'cargo test --workspace --all-features -- --nocapture --test-threads=1 2>&1 | tail -n 50';
const toolEvents = (t0 = Date.now() - 60000) => [
  ev({ sessionId: 's1', kind: 'prompt', text: 'run the tests', ts: t0 }),
  ev({ sessionId: 's1', kind: 'tool.start', tool: 'Bash', detail: LONG, callId: 'c1', ts: t0 + 1000, text: undefined }),
  ev({ sessionId: 's1', kind: 'tool.end', tool: 'Bash', callId: 'c1', status: 'ok', durationMs: 4800, ts: t0 + 5800, text: undefined }),
  ev({ sessionId: 's1', kind: 'tool.start', tool: 'Read', detail: 'src/a.rs', callId: 'c2', ts: t0 + 6000, text: undefined }),
  ev({ sessionId: 's1', kind: 'tool.end', tool: 'Read', callId: 'c2', status: 'ok', durationMs: 12, ts: t0 + 6100, text: undefined }),
  ev({ sessionId: 's1', kind: 'tool.start', tool: 'Bash', detail: 'false', callId: 'c3', ts: t0 + 7000, text: undefined }),
  ev({ sessionId: 's1', kind: 'tool.end', tool: 'Bash', callId: 'c3', status: 'error', durationMs: 30, ts: t0 + 7100, text: undefined }),
];
const toolApp = async () => {
  const app = await startApp({ events: toolEvents() });
  return app;
};
const unfold = (app) => app.press(app.view.querySelector('.fold'));

test('tools stay folded behind one chip until asked, and the chip says how many and for how long', async () => {
  const app = await toolApp();
  assert.equal(app.view.querySelectorAll('.tl').length, 0);
  assert.match(app.view.querySelector('.fold').textContent, /3 herramientas/);
});

test('an unfolded tool is one compact row: name, short detail, duration and a plain status word', async () => {
  const app = await toolApp();
  unfold(app);
  const rows = app.view.querySelectorAll('.tl');
  assert.equal(rows.length, 3);
  assert.equal(rows[0].querySelector('.tn').textContent, 'Bash');
  assert.match(rows[0].querySelector('.td').textContent, /cargo test/);
  assert.equal(rows[0].querySelector('.dur').textContent, '4.8 s');
  assert.equal(rows[0].querySelector('.ts').textContent, 'Exitoso');
  assert.equal(rows[1].querySelector('.ts').textContent, 'Exitoso');
  assert.equal(rows[2].querySelector('.ts').textContent, 'Falló');
  assert.equal(rows[2].dataset.status, 'error');
  assert.match(rows[1].querySelector('.tx').textContent, /^Read src\/a\.rs$/, 'name and detail stay separated for screen readers and copy');
});

test('a long command gets a button for its full text in a scrollable block; short ones do not', async () => {
  const app = await toolApp();
  unfold(app);
  const [long, short] = app.view.querySelectorAll('.tl');
  assert.equal(short.querySelectorAll('.tl-more').length, 0);
  assert.equal(app.view.querySelectorAll('.tl-log').length, 0, 'closed by default');
  const more = long.querySelector('.tl-more');
  assert.equal(more.tag, 'button');
  assert.equal(more.attrs['aria-expanded'], 'false');
  app.press(more);
  const log = app.view.querySelector('.tl-log');
  assert.equal(log.textContent, LONG);
  assert.equal(app.view.querySelector('.tl-more').attrs['aria-expanded'], 'true');
  app.press(app.view.querySelector('.tl-more'));
  assert.equal(app.view.querySelectorAll('.tl-log').length, 0, 'it folds again');
});

test('an opened log and the unfolded list survive new activity in the thread', async () => {
  const app = await toolApp();
  unfold(app);
  app.press(app.view.querySelector('.tl-more'));
  app.emit(ev({ sessionId: 's1', kind: 'message', text: 'more news' }));
  assert.equal(app.view.querySelectorAll('.tl').length, 3);
  assert.equal(app.view.querySelectorAll('.tl-log').length, 1);
});

test('tool details are text, never markup', async () => {
  const evil = '<img src=x onerror=alert(1)> ' + 'x'.repeat(120);
  const app = await startApp({ events: [
    ev({ sessionId: 's1', kind: 'prompt', text: 'go', ts: Date.now() - 5000 }),
    ev({ sessionId: 's1', kind: 'tool.start', tool: 'Bash', detail: evil, callId: 'e1', ts: Date.now() - 4000, text: undefined }),
    ev({ sessionId: 's1', kind: 'tool.end', tool: 'Bash', callId: 'e1', status: 'ok', durationMs: 5, ts: Date.now() - 3000, text: undefined }),
  ] });
  unfold(app);
  app.press(app.view.querySelector('.tl-more'));
  assert.equal(app.view.querySelector('.tl-log').textContent, evil);
});

test('the stylesheet clamps the detail to one line and scrolls the full log inside the card', () => {
  const css = require('node:fs').readFileSync('ui/style.css', 'utf8');
  const rule = cssRule(css);
  assert.match(rule('.tl .td'), /text-overflow:\s*ellipsis/);
  assert.match(rule('.tl-log'), /overflow:\s*auto/);
  assert.match(rule('.tl-log'), /max-height:/);
});

// ---- S8: sub-agent progress in the compact card -----------------------------------------------------------
const sub = (extra = {}) => ev({ sessionId: 's1', actor: 'Explore', actorId: 'sub1', model: 'claude-haiku', text: undefined, ...extra });
const subEvents = (t0 = Date.now() - 60000, open = false) => [
  ev({ sessionId: 's1', kind: 'prompt', text: 'map the repo', ts: t0 }),
  ev({ sessionId: 's1', kind: 'subagent.start', tool: 'Explore', callId: 'a', ts: t0 + 1000, text: undefined }),
  sub({ kind: 'prompt', text: 'list the files', ts: t0 + 2000 }),
  sub({ kind: 'tool.start', tool: 'Read', detail: 'a.rs', callId: 'r1', ts: t0 + 3000 }),
  sub({ kind: 'tool.end', tool: 'Read', callId: 'r1', status: 'ok', durationMs: 5, ts: t0 + 3100 }),
  sub({ kind: 'tool.start', tool: 'Bash', detail: 'false', callId: 'r2', ts: t0 + 4000 }),
  sub({ kind: 'tool.end', tool: 'Bash', callId: 'r2', status: 'error', durationMs: 7, ts: t0 + 4100 }),
  ...(open ? [sub({ kind: 'tool.start', tool: 'Grep', detail: 'todo', callId: 'r3', ts: t0 + 5000 })] : []),
];
const progress = (app) => app.view.querySelector('.thread-child').querySelector('.thread-child-progress');

test('a sub-agent card shows its role, model and progress in the closed summary', async () => {
  const app = await startApp({ events: subEvents() });
  const card = app.view.querySelector('.thread-child');
  assert.ok(card, 'nested sub-agent card');
  const summary = card.firstElementChild;
  assert.equal(summary.tag, 'summary');
  assert.match(summary.textContent, /Explore/);
  assert.match(summary.textContent, /haiku/);
  assert.equal(progress(app).textContent, '2 herramientas · 1 turno · 1 fallida');
  assert.ok(summary.querySelector('.thread-child-progress'), 'progress lives in the summary, visible while closed');
});

test('progress follows the sub-agent as it works: a running tool is counted and then settles', async () => {
  const app = await startApp({ events: subEvents(Date.now() - 60000, true) });
  assert.equal(progress(app).textContent, '2 herramientas · 1 turno · 1 fallida · 1 en curso');
  app.emit(sub({ kind: 'tool.end', tool: 'Grep', callId: 'r3', status: 'ok', durationMs: 9 }));
  assert.equal(progress(app).textContent, '3 herramientas · 1 turno · 1 fallida');
});

test('a sub-agent that has only been prompted reports its turn and no invented tool counts', async () => {
  const t0 = Date.now() - 5000;
  const app = await startApp({ events: [
    ev({ sessionId: 's1', kind: 'prompt', text: 'go', ts: t0 }),
    ev({ sessionId: 's1', kind: 'subagent.start', tool: 'Explore', callId: 'a', ts: t0 + 100, text: undefined }),
    sub({ kind: 'prompt', text: 'work', ts: t0 + 200 }),
  ] });
  assert.equal(progress(app).textContent, '1 turno');
});

// ---- S9: project hub -------------------------------------------------------------------------------------
const NOW = Date.now();
const at = (agent, session, project, extra = {}) => ev({ agent, sessionId: session, project, ts: NOW - 1000, model: `${agent}-m`, source: undefined, ...extra });
const hubApp = (events) => startApp({ events, now: NOW });
const tabs = (app) => app.view.querySelectorAll('.phub-tab');
const shown = (app) => app.view.querySelectorAll('.scard').filter((c) => !c.hidden);

test('two agents in the same project share one hub with one pill per agent and no duplicated cards', async () => {
  const app = await hubApp([
    at('claude', 's1', 'C:/work/app', { text: 'claude here' }),
    at('codex', 's2', 'C:/work/app', { text: 'codex here' }),
  ]);
  assert.equal(app.view.querySelectorAll('.phub').length, 1);
  assert.deepEqual(tabs(app).map((t) => t.dataset.agent).sort(), ['claude', 'codex']);
  assert.equal(app.view.querySelectorAll('.scard').length, 2, 'one card per session, none repeated');
  assert.equal(shown(app).length, 1, 'only the chosen agent is open');
  assert.match(app.view.querySelector('.phub-name').textContent, /app/);
});

test('two sessions of the same agent in one project are a hub too, with numbered pills', async () => {
  const same = await hubApp([at('claude', 's1', 'C:/work/app', { text: 'first' }), at('claude', 's2', 'C:/work/app', { text: 'second' })]);
  assert.equal(same.view.querySelectorAll('.phub').length, 1);
  assert.deepEqual(tabs(same).map((t) => t.querySelector('.phub-label').textContent).sort(), ['Claude Code 1', 'Claude Code 2']);
  assert.equal(same.view.querySelectorAll('.scard').length, 2);
  assert.equal(shown(same).length, 1);
});

test('the hub does not come and go as other agents start and finish', async () => {
  const claudes = [at('claude', 's1', 'C:/work/app'), at('claude', 's2', 'C:/work/app')];
  const app = await hubApp(claudes);
  const before = app.view.querySelectorAll('.phub').length;
  assert.equal(before, 1);
  app.emit(at('codex', 's3', 'C:/work/app', { kind: 'prompt', text: 'joins' }));
  assert.equal(app.view.querySelectorAll('.phub').length, 1, 'still one hub, now with three pills');
  assert.equal(tabs(app).length, 3);
  app.emit(at('codex', 's3', 'C:/work/app', { kind: 'turn.end', text: undefined }));
  assert.equal(app.view.querySelectorAll('.phub').length, 1, 'a finished agent does not dissolve it');
  assert.equal(app.view.querySelectorAll('.scard').length, 3);
});

test('a session keeps its project when a later event does not carry one', async () => {
  const app = await hubApp([at('claude', 's1', 'C:/work/app'), at('codex', 's2', 'C:/work/app')]);
  assert.equal(app.view.querySelectorAll('.phub').length, 1);
  app.emit(at('claude', 's1', undefined, { kind: 'prompt', text: 'turn start without a cwd' }));
  app.emit(at('codex', 's2', null, { kind: 'message', text: 'no project either' }));
  assert.equal(app.view.querySelectorAll('.phub').length, 1);
  assert.equal(tabs(app).length, 2);
});

test('a card with only sub-agent events still belongs to its project hub', async () => {
  const app = await hubApp([
    at('claude', 's1', 'C:/work/app'),
    at('codex', 's2', 'C:/work/app', { actor: 'Explore', actorId: 'only-sub', kind: 'prompt', text: 'child before its parent' }),
  ]);
  assert.equal(app.view.querySelectorAll('.phub').length, 1, 'the second card has no root events but a known project');
  assert.equal(tabs(app).length, 2);
});

test('a long session whose first events left the feed window keeps its place in the hub', async () => {
  const events = [at('claude', 's1', 'C:/work/app', { text: 'root of the long session' }), at('codex', 's2', 'C:/work/app')];
  for (let i = 0; i < 320; i += 1) events.push(at('claude', 's1', 'C:/work/app', { actor: 'Explore', actorId: 'long', kind: 'message', text: `child ${i}` }));
  const app = await hubApp(events);
  assert.ok(!app.view.textContent.includes('root of the long session'), 'the root event really left the feed window');
  assert.equal(app.view.querySelectorAll('.phub').length, 1);
  assert.equal(tabs(app).length, 2);
});

test('hubs need a known project and two sessions in the same one', async () => {
  const apart = await hubApp([at('claude', 's1', 'C:/work/app'), at('codex', 's2', 'C:/work/other')]);
  assert.equal(apart.view.querySelectorAll('.phub').length, 0);
  const unknown = await hubApp([at('claude', 's1', undefined), at('codex', 's2', undefined)]);
  assert.equal(unknown.view.querySelectorAll('.phub').length, 0, 'no project, no guessing');
  assert.equal(unknown.view.querySelectorAll('.scard').length, 2);
});

test('the same folder written with another case, slashes or a trailing slash is one project', async () => {
  const app = await hubApp([at('claude', 's1', 'C:\\Work\\App'), at('codex', 's2', 'c:/work/app/')]);
  assert.equal(app.view.querySelectorAll('.phub').length, 1);
  assert.equal(tabs(app).length, 2);
});

test('each pill carries a state badge and a plain-language title', async () => {
  const app = await hubApp([
    at('claude', 's1', 'C:/work/app', { kind: 'prompt', text: 'working' }),
    at('codex', 's2', 'C:/work/app', { ts: NOW - 20 * 60000 }),
    at('deepseek', 's3', 'C:/work/app', { kind: 'permission.request', tool: 'Bash', detail: 'ls', text: undefined }),
  ]);
  const by = (agent) => tabs(app).find((t) => t.dataset.agent === agent);
  assert.equal(by('claude').dataset.state, 'active');
  assert.equal(by('codex').dataset.state, 'idle');
  assert.equal(by('deepseek').dataset.state, 'waiting');
  assert.match(by('claude').querySelector('.phub-badge').textContent, /●/);
  assert.match(by('codex').querySelector('.phub-badge').textContent, /○/);
  assert.match(by('deepseek').querySelector('.phub-badge').textContent, /!/);
  assert.match(by('codex').title, /Codex.*reposo/);
  assert.match(by('deepseek').title, /te necesita/);
});

test('with no choice made, the agent that needs you is open, then the one at work', async () => {
  const waiting = await hubApp([
    at('claude', 's1', 'C:/work/app', { kind: 'prompt', text: 'busy' }),
    at('codex', 's2', 'C:/work/app', { kind: 'permission.request', tool: 'Bash', detail: 'ls', text: undefined }),
  ]);
  assert.equal(tabs(waiting).find((t) => t.attrs['aria-selected'] === 'true').dataset.agent, 'codex');
  const working = await hubApp([
    at('claude', 's1', 'C:/work/app', { ts: NOW - 20 * 60000 }),
    at('codex', 's2', 'C:/work/app', { kind: 'prompt', text: 'busy' }),
  ]);
  assert.equal(tabs(working).find((t) => t.attrs['aria-selected'] === 'true').dataset.agent, 'codex');
});

test('clicking a pill shows that agent only, and the choice survives new activity', async () => {
  const app = await hubApp([
    at('claude', 's1', 'C:/work/app', { text: 'claude here', kind: 'prompt' }),
    at('codex', 's2', 'C:/work/app', { text: 'codex here', ts: NOW - 20 * 60000 }),
  ]);
  const pick = (agent) => tabs(app).find((t) => t.dataset.agent === agent);
  assert.match(shown(app)[0].textContent, /claude here/);
  pick('codex').handlers.click(); app.flush();
  assert.equal(shown(app).length, 1);
  assert.match(shown(app)[0].textContent, /codex here/);
  assert.equal(pick('codex').attrs['aria-selected'], 'true');
  assert.equal(pick('claude').attrs['aria-selected'], 'false');
  app.emit(at('claude', 's1', 'C:/work/app', { text: 'claude keeps talking' }));
  assert.match(shown(app)[0].textContent, /codex here/, 'new activity does not steal the view');
  assert.equal(pick('claude').dataset.state === 'active' || pick('claude').dataset.state === 'idle', true);
});

test('pills are real buttons in a tablist, so the keyboard works', async () => {
  const app = await hubApp([at('claude', 's1', 'C:/work/app'), at('codex', 's2', 'C:/work/app')]);
  const list = app.view.querySelector('.phub-tabs');
  assert.equal(list.attrs.role, 'tablist');
  for (const t of tabs(app)) {
    assert.equal(t.tag, 'button');
    assert.equal(t.type, 'button');
    assert.equal(t.attrs.role, 'tab');
  }
});

test('a sub-agent never becomes a pill, and two sessions of one agent get numbered pills', async () => {
  const app = await hubApp([
    at('claude', 's1', 'C:/work/app'),
    at('claude', 's3', 'C:/work/app'),
    at('codex', 's2', 'C:/work/app'),
    at('claude', 's1', 'C:/work/app', { actor: 'Explore', actorId: 'k1', kind: 'prompt', text: 'sub work' }),
  ]);
  assert.equal(tabs(app).length, 3, 'three top-level sessions');
  assert.deepEqual(tabs(app).map((t) => t.querySelector('.phub-label').textContent).sort(), ['Claude Code 1', 'Claude Code 2', 'Codex']);
});

test('the stylesheet keeps hidden hub cards hidden', () => {
  const css = require('node:fs').readFileSync('ui/style.css', 'utf8');
  assert.match(css, /\.phub-body\s*>\s*\[hidden\]\s*\{[^}]*display:\s*none/);
});
