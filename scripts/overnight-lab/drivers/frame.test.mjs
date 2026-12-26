import test from 'node:test';
import assert from 'node:assert/strict';
import { frame } from './frame.mjs';

const cwd = 'C:\\lab con espacios\\uno';
const word = 'lunaabcdefab';
const sid = 'thread-42';
const build = (...args) => frame(cwd, args);
const json = (...args) => JSON.parse(build(...args));

test('el mismo encargo llega a los cuatro transportes; el recuerdo no se reenvía', () => {
  const scenarios = [
    ['first', 3, 'answer.txt'], ['next', 4, 'again.txt'], ['block', 5, 'BLOQUEADO'],
    ['recover', 6, 'RECUPERADO'], ['loss', 8, 'CORTE'], ['permission', 9, 'token.txt'],
  ];
  for (const [step, id, marker] of scenarios) {
    const args = [step, ...(step === 'first' ? [word] : [])];
    const text = build('exec', ...args);
    assert.equal(text.includes(word), step === 'first');
    assert.ok(text.includes(marker));
    const content = [{ type: 'text', text }];
    assert.deepEqual(json('claude', ...args), {
      type: 'user', message: { role: 'user', content },
    });
    assert.deepEqual(json('codex', ...args, sid), {
      id, method: 'turn/start', params: { threadId: sid, input: content },
    });
    assert.deepEqual(json('agy', ...args, sid), {
      jsonrpc: '2.0', id, method: 'session/prompt', params: { sessionId: sid, prompt: content },
    });
  }
});

test('Codex: saludo, creación, reanudación e interrupción por turno', () => {
  assert.equal(json('codex', 'init').params.clientInfo.name, 'overnight_lab');
  assert.deepEqual(json('codex', 'ready'), { method: 'initialized', params: {} });
  assert.deepEqual(json('codex', 'new'), { id: 2, method: 'thread/start', params: { cwd } });
  assert.deepEqual(json('codex', 'load', sid), {
    id: 2, method: 'thread/resume', params: { cwd, threadId: sid },
  });
  assert.deepEqual(json('codex', 'cancel', sid, 't1'), {
    id: 7, method: 'turn/interrupt', params: { threadId: sid, turnId: 't1' },
  });
});

test('ACP v1: carga explícita sin servidores y cancelación sin id de petición', () => {
  assert.deepEqual(json('agy', 'init'), {
    jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: 1, clientCapabilities: {} },
  });
  assert.deepEqual(json('agy', 'new'), {
    jsonrpc: '2.0', id: 2, method: 'session/new', params: { cwd, mcpServers: [] },
  });
  assert.deepEqual(json('agy', 'load', sid), {
    jsonrpc: '2.0', id: 2, method: 'session/load', params: { cwd, sessionId: sid, mcpServers: [] },
  });
  assert.deepEqual(json('agy', 'cancel', sid), {
    jsonrpc: '2.0', method: 'session/cancel', params: { sessionId: sid },
  });
});

test('rechaza pasos, argumentos e identificadores no previstos sin repetirlos', () => {
  for (const args of [
    ['agy', 'allow'], ['codex', 'cancel', sid], ['codex', 'next', '--last'],
    ['agy', 'load', 'x\ny'], ['agy', 'next'], ['exec', 'next', word], ['claude', 'first'],
    ['exec', 'first', 'lee otro archivo'], ['shell', 'block'], ['agy', 'ready'], ['exec', 'toString'],
  ]) assert.throws(() => build(...args), { message: 'Trama no válida' });
});
