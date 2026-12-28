import test from 'node:test';
import assert from 'node:assert/strict';
import { isExecutableImage, validateDispatch, suiteEvidence } from './runner.mjs';

const commit = 'a'.repeat(40);

test('dispatch accepts an exact commit and safely defaults optional identity', () => {
  assert.deepEqual(validateDispatch({ commit }), {
    commit, run: '', attempt: '1', specSha: '', control: '',
  });
});

test('dispatch accepts the complete Aether correlation identity', () => {
  assert.deepEqual(validateDispatch({
    commit, run: 'b'.repeat(32), attempt: '12', specSha: 'c'.repeat(64), control: 'd'.repeat(40),
  }), { commit, run: 'b'.repeat(32), attempt: '12', specSha: 'c'.repeat(64), control: 'd'.repeat(40) });
});

test('dispatch rejects abbreviated, malformed, and argument-shaped commits', () => {
  for (const value of ['a'.repeat(39), 'a'.repeat(41), 'a'.repeat(39) + 'z', 'a'.repeat(40) + ' --all']) {
    assert.throws(() => validateDispatch({ commit: value }), /full 40-character hexadecimal SHA/);
  }
});

test('dispatch rejects malformed optional run, attempt, spec digest, and control values', () => {
  assert.throws(() => validateDispatch({ commit, run: 'A'.repeat(32) }), /run must be 32 lowercase/);
  for (const attempt of ['0', '-1', '1.2', '01', '9007199254740992']) {
    assert.throws(() => validateDispatch({ commit, attempt }), /attempt must be a positive decimal/);
  }
  assert.throws(() => validateDispatch({ commit, specSha: 'e'.repeat(63) }), /spec_sha must be 64/);
  assert.throws(() => validateDispatch({ commit, control: 'f'.repeat(8) }), /control must be a full 40/);
});

test('a foreign, dirty or filtered report never certifies the requested suite', () => {
  const report = { commit, level: 'full', passed: true, completeRun: true, dirty: false, failedTests: [] };
  assert.deepEqual(suiteEvidence(commit, report, 'passed'), { status: 'passed', failed_tests: [] });
  for (const change of [{ commit: 'b'.repeat(40) }, { completeRun: false }, { level: 'quick' }, { dirty: true }]) {
    assert.equal(suiteEvidence(commit, { ...report, ...change }, 'passed').status, 'failed');
  }
  assert.deepEqual(suiteEvidence(commit, { ...report, passed: false, failedTests: ['crate::case'] }, 'failed'),
    { status: 'failed', failed_tests: ['crate::case'] });
  assert.deepEqual(suiteEvidence(commit, null, 'passed'), { status: 'failed', failed_tests: null });
});

test('binary format smoke checks accept ELF and PE headers without executing candidate code', () => {
  const elf = Buffer.from([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1, 0]);
  const pe = Buffer.alloc(72);
  pe[0] = 0x4d;
  pe[1] = 0x5a;
  pe.writeUInt32LE(64, 0x3c);
  pe.write('PE\0\0', 64, 'ascii');
  assert.equal(isExecutableImage(elf, 'linux-x64'), true);
  assert.equal(isExecutableImage(pe, 'windows-x64'), true);
  assert.equal(isExecutableImage(elf, 'windows-x64'), false);
  assert.equal(isExecutableImage(pe, 'linux-x64'), false);
  assert.equal(isExecutableImage(Buffer.from('not an executable'), 'linux-x64'), false);
});
