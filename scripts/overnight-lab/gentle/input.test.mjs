import test from 'node:test';
import assert from 'node:assert/strict';
import { frame } from './input.mjs';

function parse(line, id = 'A1') {
  const wire = frame(id, line);
  assert.equal(wire.split('\n').length, 1);
  return JSON.parse(wire);
}

test('control directo, sin confundir abort con cancelar un hijo', () => {
  for (const type of ['get_commands', 'get_state', 'abort']) {
    assert.deepEqual(parse(type), { id: 'A1', type });
  }
});

test('doble correlación y perfil solo de sesión', () => {
  for (const [line, params] of [
    ['capabilities', {}], ['get_profile_binding', {}], ['list_subagents', {}],
    ['apply_profile lab-b', { profile: 'lab-b', mode: 'session' }],
    ['cancel_subagent t_123', { id: 't_123' }],
    ['get_subagent_thread t_456', { id: 't_456' }],
  ]) {
    const body = { schema: 'gentle-shell.desktop-rpc/v1', requestId: 'desktop-B9',
      method: line.split(' ')[0], params };
    assert.deepEqual(parse(line, 'B9'), { id: 'B9', type: 'prompt',
      message: `/gentle:desktop ${JSON.stringify(body)}` });
  }
});

test('la palabra no se reenvía; bloqueo y cancelación son turnos distintos', () => {
  const first = parse('first');
  assert.equal(first.type, 'prompt');
  assert.match(first.message, /token\.txt.*answer\.txt/);
  const word = first.message.match(/palabra (lab[a-f0-9]{24})/)[1];
  assert.match(parse('continued').message, /palabra.*again\.txt/);
  assert.match(parse('block').message, /ask_user_choice/);
  for (const action of ['first', 'tree']) assert.match(parse(action).message, /gentle-ai-explore/);
  for (const line of ['continued', 'block', 'tree']) {
    const req = parse(line);
    assert.equal(req.type, 'prompt');
    assert.ok(!req.message.includes(word));
  }
});

test('sin órdenes libres, permisos, confirmación ni cambios globales', () => {
  for (const line of ['bash whoami', 'extension_ui_response', 'save_profile a',
    'apply_profile', 'apply_profile lab-a default', 'apply_profile personal', 'apply_profile lab-b',
    'abort\nfirst', 'first texto',
    'cancel_subagent ../x', 'get_subagent_thread', 'constructor', 'apply_profile "x"']) {
    assert.throws(() => frame('A1', line), /Entrada no válida/);
  }
});
