import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { frame } from './drivers/frame.mjs';

const cli = fileURLToPath(new URL('./observe.mjs', import.meta.url));
const invalid = 'Registro inválido o fuera de los límites del laboratorio.\n';

test('single Gentle lines keep lane and operator action separate from the protocol stream', () => {
  const line = fileURLToPath(new URL('./gentle/line.mjs', import.meta.url));
  const emit = (...args) => spawnSync(process.execPath, [line, ...args], { encoding: 'utf8' });
  const ok = emit('A1', 'get_state');
  assert.equal(ok.status, 0);
  assert.equal(ok.stdout, '{"id":"A1","type":"get_state"}\n');
  assert.equal(ok.stderr, '');
  for (const args of [['A1', 'apply_profile lab-b'], ['C1', 'first'], ['B1', 'extension_ui_response']]) {
    const failure = emit(...args);
    assert.equal(failure.status, 1);
    assert.equal(failure.stdout, '');
    assert.equal(failure.stderr, 'Usa node line.mjs <A1|B1|…> "orden del generador". Consulta gentle/README.md.\n');
  }
});
const incomplete = 'Captura incompleta o con incidencias. No reenvíes la operación.\n';
function run(driver, input, status, stderr) {
  const result = spawnSync(process.execPath, [cli, driver], { input, encoding: 'utf8' });
  assert.ifError(result.error);
  assert.equal(result.status, status, result.stderr);
  assert.equal(result.stderr, stderr);
  return result.stdout;
}

const id = 'session-private-1';
const word = 'luna374e542f';
const incoming = event => ({ incoming: JSON.stringify(event) });
const lines = records => records.map(item => JSON.stringify(item) + '\r\n').join('');
const first = { step: 'first', wire: frame('', ['exec', 'first', word]) };
const started = incoming({ type: 'thread.started', thread_id: id });
const turn = text => [
  incoming({ type: 'turn.started' }),
  incoming({ type: 'item.completed', item: { type: 'agent_message', id: 'i1', text } }),
  incoming({ type: 'turn.completed', usage: { input_tokens: 30, output_tokens: 10 } }),
];

test('one case over two CLI processes, with no transcript or provider identifiers in the report', () => {
  const records = [
    first, started, ...turn('secreto\u2028otra línea'), { exit: 0 },
    { step: 'next', wire: frame('', ['exec', 'next']), session: id },
    started, ...turn(word), { exit: 0 },
  ];
  const output = run('exec', lines(records), 0, '');
  assert.doesNotMatch(output, /secreto|otra línea|luna|session-private|token\.txt/);
  const rows = output.trimEnd().split('\n').map(line => JSON.parse(line));
  assert.equal(rows.length, records.length);
  assert.equal(rows[1].signals.first, false);
  assert.equal(rows.at(-1).signals.first, true);
  assert.equal(rows.at(-1).signals.continuation, true);
  assert.deepEqual(rows.at(-1), {
    sent: 2, received: 8, exits: 2, open: false, abnormal: false, signals: rows.at(-1).signals,
  });
  for (const row of rows) {
    assert.ok(Object.values(row.signals).every(flag => typeof flag === 'boolean'));
  }
});

test('an acknowledgement, process loss or non-zero exit never closes a clean capture', () => {
  assert.equal(run('exec', '', 2, incomplete), '');
  for (const records of [
    [first, started], [first, { exit: 0 }], [first, started, { exit: 0 }], [first, started, { exit: 9 }],
  ]) {
    const output = run('exec', lines(records), 2, incomplete);
    assert.equal(JSON.parse(output.trimEnd().split('\n').at(-1)).signals.first, false);
    assert.doesNotMatch(output, /luna|session-private/);
  }
});

test('a new single-turn process or RPC handshake cannot substitute for a recorded exit', () => {
  const init = { step: 'init', wire: frame('', ['codex', 'init']) };
  const cases = [
    ['codex', [init, incoming({ id: 1, result: {} })], init],
    ['exec', [first, started, ...turn('ok')], { step: 'recover', wire: frame('', ['exec', 'recover']), session: id }],
  ];
  for (const [driver, previous, command] of cases) {
    const output = run(driver, lines([...previous, command]), 1, invalid);
    assert.equal(output.trimEnd().split('\n').length, previous.length);
    assert.doesNotMatch(output, /luna|session-private/);
  }
});

test('an incomplete Gentle control exchange cannot be hidden by a zero exit', () => {
  const records = [
    { step: 'get_state', wire: JSON.stringify({ id: 'A1', type: 'get_state' }) },
    incoming({ type: 'extension_ui_request', method: 'notify', message: 'private' }),
    { exit: 0 },
  ];
  const output = run('gentle', lines(records), 2, incomplete);
  const last = JSON.parse(output.trimEnd().split('\n').at(-1));
  assert.equal(last.abnormal, true);
  assert.equal(last.signals.pending, true);
  assert.doesNotMatch(output, /private|A1/);
});

test('invalid records stop without echoing the input or processing later events', () => {
  for (const input of [
    'not-json-private\n', '{"incoming":"private"}\n', '{"exit":0}\n',
    lines([{ step: 'approval', wire: 'private' }, first]),
    '{"incoming":"[]"}\n', '{"exit":0,"incoming":"{}"}\n',
    JSON.stringify(first), Buffer.from([0xff, 10]), 'x'.repeat(4 * 1024 * 1024 + 1) + '\n',
  ]) assert.equal(run('exec', input, 1, invalid), '');
});
