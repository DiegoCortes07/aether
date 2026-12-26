import test from 'node:test';
import assert from 'node:assert/strict';
import { frame } from './input.mjs';
import { createWitness } from './witness.mjs';

const state = { sessionId: 'synthetic', sessionFile: 'fixture', isStreaming: false, pendingMessageCount: 0 };
const applied = { profile: 'lab-a', mode: 'session', status: 'applied' };
const binding = { profile: 'lab-a', kind: 'explicit', origin: 'session' };
const end = { type: 'agent_end', willRetry: false, messages: [{ role: 'assistant', stopReason: 'stop' }] };
const settled = { type: 'agent_settled', aborted: false };

function lab() {
  const { sent, received: receive, snapshot } = createWitness('gentle');
  let sequence = 0;
  function send(line) {
    const record = JSON.parse(frame(`A${++sequence}`, line));
    sent(line.split(' ')[0], record);
    return record;
  }
  function ack({ id, type }, data, overrides) {
    receive({ type: 'response', id, command: type, success: true, data, ...overrides });
  }
  function widget(widgetKey, body) {
    receive({ type: 'extension_ui_request', method: 'setWidget', widgetKey, widgetLines: [JSON.stringify(body)] });
  }
  function desktop(body) {
    widget('gentle-desktop-rpc', { schema: 'gentle-shell.desktop-rpc/v1', ...body });
  }
  function reply({ id }, data, overrides) {
    desktop({ kind: 'response', requestId: `desktop-${id}`, ok: true, data, ...overrides });
  }
  function start(step) {
    ack(send(step), { disposition: 'started' });
    receive({ type: 'agent_start' });
  }
  function activity(status, id = 'child') {
    const summary = { id, status, agent: 'gentle-ai-explore' };
    widget('gentle-agents', { schema: 'gentle-agents.activity/v1', tasks: [{ summary }] });
  }
  return { send, ack, receive, desktop, reply, start, activity, snapshot };
}

for (const outerFirst of [true, false]) {
  test(`session profile needs both responses (outer first: ${outerFirst}), event and separate binding`, () => {
    const { send, ack, reply, desktop, snapshot } = lab();
    const apply = send('apply_profile lab-a');
    const outer = () => ack(apply, { disposition: 'handled' });
    const inner = () => reply(apply, applied);
    (outerFirst ? outer : inner)();
    assert.equal(snapshot().profileApplied, false);
    (outerFirst ? inner : outer)();
    assert.equal(snapshot().profileApplied, false);
    desktop({ kind: 'event', event: 'profile_applied', data: { ...applied, source: 'desktop' } });
    assert.equal(snapshot().profileApplied, true);
    const read = send('get_profile_binding');
    reply(read, binding);
    assert.equal(snapshot().profileBound, false);
    ack(read, { disposition: 'handled' });
    assert.equal(snapshot().profileBound, true);
    assert.equal(snapshot().incident, false);
  });
}

test('failed, mismatched and stale replies cannot supply evidence', () => {
  for (const corrupt of [
    (w, r) => w.ack(r, { disposition: 'started' }),
    (w, r) => w.ack(r, {}, { success: false }),
    (w, r) => w.reply(r, applied, { requestId: 'desktop-B1' }),
    (w, r) => w.reply(r, applied, { ok: false }),
    (w, r) => w.reply(r, { ...applied, profile: 'lab-b' }),
    w => w.receive({ type: 'extension_ui_request', method: 'setWidget', widgetKey: 'gentle-agents', widgetLines: ['{'] }),
  ]) {
    const w = lab();
    corrupt(w, w.send('apply_profile lab-a'));
    assert.equal(w.snapshot().incident, true);
    assert.equal(w.snapshot().profileApplied, false);
  }
});

test('only fresh idle reads after settlement witness both turns in the same session', () => {
  const { send, ack, receive, activity, start, snapshot } = lab();
  ack(send('get_state'), state);
  assert.equal(snapshot().identity, true);
  start('first');
  activity('running');
  activity('completed');
  assert.equal(snapshot().childCompleted, true);
  receive(end);
  const early = send('get_state');
  receive(settled);
  ack(early, state);
  assert.equal(snapshot().first, false);
  ack(send('get_state'), state);
  assert.equal(snapshot().first, true);
  start('continued');
  receive(end);
  assert.equal(snapshot().continuation, false);
  receive(settled);
  ack(send('get_state'), state);
  assert.equal(snapshot().continuation, true);
  assert.equal(snapshot().incident, false);
  const copy = snapshot();
  assert.ok(Object.values(copy).every(value => typeof value === 'boolean'));
  copy.first = false;
  assert.equal(snapshot().first, true);
});

test('identity drift, failed runs and unsolicited settlement are sticky incidents', () => {
  for (const fail of [
    w => w.ack(w.send('get_state'), { ...state, sessionId: 'other' }),
    w => w.ack(w.send('get_state'), { ...state, sessionFile: 'other' }),
    w => w.receive(settled),
    w => { w.start('first'); w.receive({ ...end, messages: [{ role: 'assistant', stopReason: 'error' }] }); },
  ]) {
    const w = lab();
    w.ack(w.send('get_state'), state);
    fail(w);
    w.ack(w.send('get_state'), state);
    assert.equal(w.snapshot().incident, true);
    assert.equal(w.snapshot().first, false);
  }
});

test('only a live block select witnesses the question', () => {
  const select = { type: 'extension_ui_request', method: 'select', id: 'q', options: ['Rojo', 'Azul'] };
  for (const extra of [[], ['Type your answer'], ['Verde']]) {
    const w = lab();
    w.start('block');
    w.receive({ ...select, options: [...select.options, ...extra] });
    assert.equal(w.snapshot().blocked, extra[0] !== 'Verde');
    assert.equal(w.snapshot().incident, extra[0] === 'Verde');
  }
  const stale = lab();
  stale.receive(select);
  assert.equal(stale.snapshot().blocked, false);
  assert.equal(stale.snapshot().incident, true);
});

test('a settled continuation is distinct from actually recalling the synthetic word', () => {
  for (const match of [true, false]) {
    const w = lab();
    w.ack(w.send('get_state'), state);
    const prompt = w.send('first');
    const word = prompt.message.match(/\blab[0-9a-f]{24}\b/)[0];
    w.ack(prompt, { disposition: 'started' });
    w.receive({ type: 'agent_start' });
    w.receive(end);
    w.receive(settled);
    assert.equal(w.snapshot().pending, true);
    w.ack(w.send('get_state'), state);
    w.start('continued');
    const content = [{ type: 'text', text: match ? word : `${word}x` }];
    w.receive({ ...end, messages: [{ ...end.messages[0], content }] });
    w.receive(settled);
    w.ack(w.send('get_state'), state);
    assert.equal(w.snapshot().continuation, true);
    assert.equal(w.snapshot().recalled, match);
    assert.equal(w.snapshot().pending, false);
  }
});

test('a foreign child lookup must be rejected, not silently accepted', () => {
  for (const denied of [false, true]) {
    const w = lab();
    const lookup = w.send('get_subagent_thread foreign');
    w.ack(lookup, { disposition: 'handled' });
    assert.equal(w.snapshot().pending, true);
    w.reply(lookup, {}, denied ? { ok: false, error: { code: 'not_found' } } : {});
    assert.equal(w.snapshot().incident, !denied);
    assert.equal(w.snapshot().foreignRejected, denied);
  }
});

test('a pre-existing running ID cannot become the tree target', () => {
  const w = lab();
  w.activity('running');
  w.start('tree');
  w.activity('running');
  w.ack(w.send('abort'));
  w.activity('cancelled');
  assert.equal(w.snapshot().cancelled, false);
  assert.equal(w.snapshot().incident, true);
});

test('a rescue command does not prove parent propagation', () => {
  const w = lab();
  w.start('tree');
  w.activity('running');
  w.ack(w.send('abort'));
  const rescue = w.send('cancel_subagent child');
  w.ack(rescue, { disposition: 'handled' });
  w.reply(rescue, { id: 'child', status: 'running' });
  w.activity('cancelled');
  assert.equal(w.snapshot().cancelled, false);
  assert.equal(w.snapshot().incident, true);
});

test('parent abort needs its interrupted settlement and the same live child transitioning', () => {
  for (const id of ['child', 'other']) {
    const w = lab();
    w.activity('completed', 'old');
    w.start('tree');
    w.activity('running');
    w.ack(w.send('abort'));
    w.receive({ ...settled, aborted: true });
    assert.equal(w.snapshot().cancelled, false);
    w.activity('cancelled', id);
    assert.equal(w.snapshot().cancelled, id === 'child');
    const list = w.send('list_subagents');
    w.ack(list, { disposition: 'handled' });
    w.reply(list, { agents: [{ id, status: 'cancelled' }] });
    assert.equal(w.snapshot().cancellationListed, id === 'child');
    assert.equal(w.snapshot().incident, false);
  }
});
