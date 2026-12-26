import test from 'node:test';
import assert from 'node:assert/strict';
import { frame } from './frame.mjs';
import { createWitness } from './witness.mjs';

const word = 'luna1234abcd';
const sid = 'case-1';
function lab(driver) {
  const { sent, received: receive, snapshot } = createWitness(driver);
  function send(step, ...args) {
    const line = frame('C:/Lab', [driver, step, ...args]);
    const expected = driver === 'claude' || (driver === 'exec' && step !== 'first') ? sid : undefined;
    sent(step, driver === 'exec' ? line : JSON.parse(line), expected);
  }
  function check(expected) {
    const flags = snapshot();
    assert.ok(Object.values(flags).every(value => typeof value === 'boolean'));
    for (const [key, value] of Object.entries({ incident: false, ...expected })) assert.equal(flags[key], value, key);
    flags.incident = !flags.incident;
    assert.notEqual(snapshot().incident, flags.incident);
  }
  return { send, receive, check };
}

const init = { type: 'system', subtype: 'init', session_id: sid };
const success = { type: 'result', subtype: 'success', is_error: false, session_id: sid, result: 'ok' };
test('Claude matches the expected session at both ends and checks exact recall', () => {
  for (const result of [word, `${word}x`]) {
    const { send, receive, check } = lab('claude');
    send('first', word);
    receive(init);
    check({ identity: true, first: false });
    receive(success);
    send('next');
    receive(init);
    receive({ ...success, result });
    check({ first: true, continuation: result === word });
    send('block');
    receive(init);
    receive({ ...success, result: 'BLOQUEADO: ¿azul o verde?' });
    check({ blocked: true });
  }
});

test('replaying the original prompt as a continuation cannot demonstrate recall', () => {
  const witness = createWitness('claude');
  const original = JSON.parse(frame('C:/Lab', ['claude', 'first', word]));
  witness.sent('first', original, sid);
  witness.received(init);
  witness.received(success);
  witness.sent('next', original, sid);
  witness.received(init);
  witness.received({ ...success, result: word });
  assert.equal(witness.snapshot().incident, true);
  assert.equal(witness.snapshot().continuation, false);
});

test('Claude errors, denials and mismatches cannot be repaired by late success', () => {
  for (const patch of [{ session_id: 'other' }, { permission_denials: [{}] }, { is_error: true }, { result: 1 }]) {
    const { send, receive, check } = lab('claude');
    send('first', word);
    receive(init);
    receive({ ...success, ...patch });
    check({ incident: true, first: false });
    receive(success);
    check({ incident: true, first: false });
  }
});

const thread = { type: 'thread.started', thread_id: sid };
const message = text => ({ type: 'item.completed', item: { type: 'agent_message', text } });
test('exec needs a fresh matching thread and the last completed message before terminal', () => {
  for (const end of ['ok', 'changed', 'stale', 'failed']) {
    const { send, receive, check } = lab('exec');
    send('first', word);
    receive(thread);
    receive(message('done'));
    receive({ type: 'turn.completed' });
    send('next');
    receive(end === 'changed' ? { ...thread, thread_id: 'other' } : thread);
    receive(message(word));
    check({ first: true, continuation: false, incident: end === 'changed' });
    if (end === 'stale') receive(message('different'));
    receive({ type: end === 'failed' ? 'turn.failed' : 'turn.completed' });
    check({ continuation: end === 'ok', incident: ['changed', 'failed'].includes(end) });
  }
});

function rpc(driver, step = 'new', channel = lab(driver)) {
  const { send, receive } = channel;
  send('init');
  receive({ id: 1, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
  if (driver === 'codex') send('ready');
  send(step, ...(step === 'load' ? [sid] : []));
  if (step === 'new') receive({ id: 2, result: driver === 'agy' ? { sessionId: sid } : { thread: { id: sid } } });
  return channel;
}
const chunk = text => ({ method: 'session/update', params: { sessionId: sid, update: {
  sessionUpdate: 'agent_message_chunk', content: { type: 'text', text },
} } });
const done = id => ({ id, result: { stopReason: 'end_turn' } });
test('ACP separates load replay from new chunks and prompt completion', () => {
  for (const recall of [true, false]) {
    const channel = rpc('agy');
    const { send, receive, check } = channel;
    send('first', word, sid);
    receive(chunk('ok'));
    receive(done(3));
    rpc('agy', 'load', channel);
    receive(chunk(word));
    receive({ id: 2, result: {} });
    send('next', sid);
    receive(chunk('luna'));
    receive(chunk(recall ? word.slice(4) : 'other'));
    receive(done(4));
    check({ first: true, continuation: recall, loaded: true });
    send('recover', sid);
    receive(chunk(`RECUPERADO ${word}`));
    receive(done(6));
    check({ recovered: true, continuation: recall });
  }
});

test('a recovery marker in the uninterrupted ACP session does not prove reopening', () => {
  const channel = rpc('agy');
  const { send, receive, check } = channel;
  send('first', word, sid);
  receive(chunk('ok'));
  receive(done(3));
  send('recover', sid);
  receive(chunk(`RECUPERADO ${word}`));
  receive(done(6));
  check({ first: true, loaded: false, recovered: false });
});

test('ACP rejects another session and malformed text', () => {
  for (const event of [chunk(null), { method: 'session/update', params: { ...chunk(word).params, sessionId: 'wrong' } }]) {
    const { send, receive, check } = rpc('agy');
    send('first', word, sid);
    receive(event);
    receive(done(3));
    check({ incident: true, first: false });
  }
});

test('ACP permission request is distinct from semantic block and cancellation', () => {
  const { send, receive, check } = rpc('agy');
  send('permission', sid);
  receive({ id: 'p', method: 'session/request_permission', params: { sessionId: sid, toolCall: { toolCallId: 'tool' } } });
  check({ permission: true, blocked: false, cancelled: false, pending: true });
  send('cancel', sid);
  check({ cancelled: false, pending: true });
  receive({ id: 9, result: { stopReason: 'cancelled' } });
  check({ cancelled: true, first: false, pending: false });
});

const start = (id, turn) => ({ id, result: { turn: { id: turn } } });
const item = turnId => ({ method: 'item/completed', params: { threadId: sid, turnId, item: { type: 'agentMessage', text: word } } });
const terminal = (id, status = 'completed') => ({ method: 'turn/completed', params: { threadId: sid, turn: { id, status } } });
test('app-server correlates both message and terminal with the active turn', () => {
  for (const mismatch of ['none', 'item', 'terminal']) {
    const { send, receive, check } = rpc('codex');
    send('first', word, sid);
    receive(start(3, 'a'));
    receive(item('a'));
    receive(terminal('a'));
    send('next', sid);
    receive(start(4, 'b'));
    receive(item(mismatch === 'item' ? 'a' : 'b'));
    receive(terminal(mismatch === 'terminal' ? 'a' : 'b'));
    check({ first: true, continuation: mismatch === 'none', incident: mismatch !== 'none' });
  }
});

test('Codex recovery needs a successful resume of this thread after the decision block', () => {
  for (const resume of [false, true]) {
    const channel = rpc('codex');
    const { send, receive, check } = channel;
    function complete(id, turn, text) {
      receive(start(id, turn));
      const event = item(turn);
      event.params.item.text = text;
      receive(event);
      receive(terminal(turn));
    }
    send('first', word, sid);
    complete(3, 'first', 'ok');
    send('block', sid);
    complete(5, 'block', 'BLOQUEADO');
    if (resume) {
      rpc('codex', 'load', channel);
      receive({ id: 2, result: { thread: { id: sid } } });
    }
    send('recover', sid);
    complete(6, 'recover', `RECUPERADO ${word}`);
    check({ blocked: true, recovered: resume, loaded: resume });
  }
});

test('interrupted terminal can precede the interrupt reply without settling early', () => {
  const { send, receive, check } = rpc('codex');
  send('first', word, sid);
  receive(start(3, 'a'));
  send('cancel', sid, 'a');
  receive(terminal('a', 'interrupted'));
  check({ cancelled: false, pending: true });
  receive({ id: 7, result: {} });
  check({ cancelled: true, pending: false });
});

test('interrupt requires both reply and interrupted terminal; errors and unrelated replies fail closed', () => {
  for (const reply of [{ id: 7, result: {} }, { id: 7, error: {} }, { id: 6, result: {} }]) {
    const { send, receive, check } = rpc('codex');
    send('first', word, sid);
    receive(start(3, 'a'));
    send('cancel', sid, 'a');
    receive(reply);
    const incident = reply.id !== 7 || !!reply.error;
    check({ incident, cancelled: false });
    receive(terminal('a', 'interrupted'));
    check({ incident, cancelled: !incident, first: false });
  }
});
