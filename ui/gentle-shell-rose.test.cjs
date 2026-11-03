const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Reuse the public mocked-DOM harness without running its dismissal tests.
const harness = readFileSync('ui/subagent-dismiss.test.cjs', 'utf8').split("test('inactive Claude")[0]
  .replace('this.style = { setProperty() {} };', 'this.style = { setProperty(k, v) { this[k] = v; } };');
const { start, ev } = vm.runInNewContext(harness + '\n;({ start, ev })', { require, console, setImmediate, setTimeout, Date });
const all = (node, cls) => node.querySelectorAll('.' + cls);

for (const agent of ['claude', 'codex', 'agy']) {
  test(`Gentle Shell ${agent} keeps source identity and model in Thread and Columns`, async () => {
    const app = await start([ev({ agent, source: 'gentle-shell', model: 'model-x', effort: 'high' })]);
    let card = all(app.view, 'scard')[0];
    assert.equal(card.dataset.source, 'gentle-shell');
    assert.equal(card.style['--hue'], 'var(--gentle-rose)');
    assert.equal(card.querySelector('.mascot').dataset.source, 'gentle-shell');
    assert.equal(card.querySelector('.mascot').attrs['aria-hidden'], 'true');
    assert.match(card.textContent, /model-x/); assert.match(card.textContent, /high/);
    app.switchView('columns');
    card = all(app.view, 'scard')[0];
    assert.equal(card.dataset.source, 'gentle-shell');
    assert.equal(card.querySelector('.mascot').dataset.source, 'gentle-shell');
    assert.match(card.textContent, /model-x/); assert.match(card.textContent, /high/);
    assert.notEqual(all(app.view, 'col-head')[0].querySelector('.mascot').dataset.source, 'gentle-shell');
  });
}

test('native provider mascots stay native alongside Gentle sessions', async () => {
  const events = ['claude', 'codex', 'agy', 'opencode'].map(agent => ev({ agent, sessionId: agent, text: `native ${agent}` }));
  events.push(ev({ agent: 'codex', source: 'gentle-shell', sessionId: 'gentle', text: 'gentle' }));
  const app = await start(events);
  for (const agent of ['claude', 'codex', 'agy', 'opencode']) {
    const card = all(app.view, 'scard').find(n => n.textContent.includes(`native ${agent}`));
    assert.notEqual(card.dataset.source, 'gentle-shell');
    assert.equal(card.querySelector('.mascot').dataset.agent, agent);
    assert.notEqual(card.querySelector('.mascot').dataset.source, 'gentle-shell');
  }
});

test('cross-provider Gentle child and parent retain rose and source-scoped rails in both views', async () => {
  const source = 'gentle-shell';
  const app = await start([ev({ source, agent: 'claude', text: 'parent', model: 'root-model', effort: 'high' }),
    ev({ source, agent: 'codex', sessionId: 'kid', parentSessionId: 'root', actorId: 'task', actor: 'worker', text: 'child', model: 'child-model', effort: 'low' })]);
  let child = all(app.view, 'thread-child')[0];
  assert.equal(child.dataset.source, source);
  assert.equal(child.style['--hue'], 'var(--gentle-rose)');
  assert.equal(child.querySelector('.mascot').dataset.source, source);
  assert.match(app.view.textContent, /root-model/); assert.match(app.view.textContent, /child-model/);
  app.switchView('columns');
  child = all(app.view, 'sc-subcard')[0];
  assert.equal(child.dataset.source, source);
  assert.equal(child.querySelector('.mascot').dataset.source, source);
  assert.match(app.view.textContent, /child-model/);
});

test('model and provider switches preserve the source session and rose', async () => {
  const source = 'gentle-shell';
  const app = await start([ev({ source, agent: 'claude', model: 'first', effort: 'low' })]);
  const key = all(app.view, 'scard')[0].dataset.card;
  app.emit(ev({ source, agent: 'codex', model: 'second', effort: 'high', ts: Date.now() + 100 }));
  const card = all(app.view, 'scard')[0];
  assert.equal(card.dataset.card, key);
  assert.equal(card.querySelector('.mascot').dataset.source, source);
  assert.match(card.textContent, /second/); assert.match(card.textContent, /high/);
});

test('rose sprite, source hue and legacy overlay override are structurally defined', () => {
  const css = readFileSync('ui/style.css', 'utf8');
  assert.match(css, /--gentle-rose:/);
  assert.match(css, /\.mascot\[data-source="gentle-shell"\]\s*\{[^}]*--mc:\s*var\(--gentle-rose\)/);
  assert.match(css, /\[data-source="gentle-shell"\]/);
  assert.match(css, /mascot\[data-source="gentle-shell"\]::before/);
  assert.match(css, /mascot\[data-source="gentle-shell"\]::after/);
  assert.match(css, /image-rendering:\s*pixelated/);
  assert.match(css, /sc-zone::after[^}]*background:\s*var\(--hue\)/s);
  assert.match(css, /thread-child::after[^}]*border-left:\s*2px solid var\(--hue\)/s);
  assert.match(css, /scard\[data-source="gentle-shell"\][^}]*border-color:\s*var\(--gentle-rose\)/s);
});
