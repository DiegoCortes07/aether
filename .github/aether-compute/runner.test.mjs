import test from 'node:test';
import assert from 'node:assert/strict';
import { observedImage, isExecutableImage, validateDispatch, suiteEvidence, classifyRunFailure, verifyEnvironment, markerEnablesRuntimeSmoke, smokeOutputPassed, smokeExecutionOptions, expectedSmokeLine } from './runner.mjs';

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

test('comparison identity only includes observed public runner image fields', () => {
  assert.deepEqual(observedImage({ ImageOS: 'ubuntu24', ImageVersion: '20261227.1', RUNNER_NAME: 'private' }),
    { image: 'ubuntu24', image_version: '20261227.1' });
  assert.deepEqual(observedImage({ ImageOS: 'bad\nimage' }), { image: null, image_version: null });
});

test('a foreign, dirty or filtered report never certifies the requested suite', () => {
  const report = { commit, level: 'full', passed: true, completeRun: true, dirty: false, failedTestsComplete: true, failedTests: [] };
  assert.deepEqual(suiteEvidence(commit, report, 'passed'), { status: 'passed', failed_tests: [] });
  for (const change of [{ commit: 'b'.repeat(40) }, { completeRun: false }, { level: 'quick' }, { dirty: true }]) {
    assert.equal(suiteEvidence(commit, { ...report, ...change }, 'passed').status, 'failed');
  }
  assert.deepEqual(suiteEvidence(commit, { ...report, passed: false, failedTests: ['crate::case'] }, 'failed'),
    { status: 'failed', failed_tests: ['crate::case'] });
  assert.deepEqual(suiteEvidence(commit, { ...report, failedTestsComplete: false, failedTests: null }, 'failed'),
    { status: 'failed', failed_tests: null });
  assert.deepEqual(suiteEvidence(commit, { ...report, failedTestsComplete: false }, 'passed'),
    { status: 'failed', failed_tests: null });
  assert.deepEqual(suiteEvidence(commit, null, 'passed'), { status: 'failed', failed_tests: null });
});

test('run failure classification exports only bounded infrastructure reason codes', () => {
  assert.equal(classifyRunFailure({ error: Object.assign(new Error('process timed out'), { code: 'ETIMEDOUT' }), output: '' }), 'timeout');
  assert.equal(classifyRunFailure({ error: Object.assign(new Error('disk full'), { code: 'ENOSPC' }), output: '' }), 'disk');
  assert.equal(classifyRunFailure({ error: new Error('ordinary nonzero exit'), output: 'error: test failed' }), null);
  assert.equal(classifyRunFailure({ error: new Error('out of memory'), output: '' }), 'memory');
});

test('Compute verification removes caller-provided focused-test filters', () => {
  assert.deepEqual(verifyEnvironment({ PATH: 'tools', AETHER_ONLY_TESTS: '["test"]', aether_only_tests: '[]' }), { PATH: 'tools' });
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

test('runtime smoke is enabled only by the exact trusted marker blob', () => {
  assert.equal(markerEnablesRuntimeSmoke('aether-compute-smoke/v1\n'), true);
  for (const marker of ['', 'aether-compute-smoke/v1', 'aether-compute-smoke/v1\r\n', 'aether-compute-smoke/v2\n', 'aether-compute-smoke/v1\nextra']) {
    assert.equal(markerEnablesRuntimeSmoke(marker), false, marker);
  }
});

test('runtime smoke labels every fixed product binary and strips only the Windows suffix', () => {
  for (const name of ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline', 'aether-worktrees']) {
    assert.equal(expectedSmokeLine(name), `aether-compute-smoke/v1 ${name}`);
    assert.equal(expectedSmokeLine(`${name}.exe`), `aether-compute-smoke/v1 ${name}`);
  }
});

test('runtime smoke requires one exact stdout line, success and empty stderr', () => {
  const expected = 'aether-compute-smoke/v1 aether-tui';
  assert.equal(smokeOutputPassed({ status: 0, stdout: `${expected}\n`, stderr: '' }, expected), true);
  assert.equal(smokeOutputPassed({ status: 0, stdout: `${expected}\r\n`, stderr: '' }, expected), true);
  assert.equal(smokeOutputPassed({ status: 1, stdout: `${expected}\n`, stderr: '' }, expected), false);
  assert.equal(smokeOutputPassed({ status: 0, stdout: `${expected}\nextra`, stderr: '' }, expected), false);
  assert.equal(smokeOutputPassed({ status: 0, stdout: `${expected}\n`, stderr: 'warning' }, expected), false);
  assert.equal(smokeOutputPassed({ status: null, signal: 'SIGTERM', error: new Error('timeout'), stdout: '', stderr: '' }, expected), false);
});

test('runtime smoke execution is bounded, hidden on Windows, and never uses a shell or ambient credentials', () => {
  const options = smokeExecutionOptions('C:/runner/evidence/aether-tui.exe', 'C:/runner/evidence', {
    PATH: 'C:/Windows/System32', SystemRoot: 'C:/Windows', HOME: 'C:/private', TOKEN: 'do-not-copy',
  });
  assert.equal(options.cwd, 'C:/runner/evidence');
  assert.equal(options.timeout, 3000);
  assert.equal(options.maxBuffer, 4096);
  assert.equal(options.shell, false);
  assert.equal(options.windowsHide, true);
  assert.deepEqual(options.env, { PATH: 'C:/Windows/System32', SystemRoot: 'C:/Windows' });
});
