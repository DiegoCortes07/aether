import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { observedImage, isExecutableImage, validateDispatch, suiteEvidence, classifyRunFailure, verifyEnvironment, markerEnablesRuntimeSmoke, smokeOutputPassed, smokeExecutionOptions, expectedSmokeLine, outputBudgetDecision, reconcileOutputs, safeFailureReason, stageUpload, summarizeFile } from './runner.mjs';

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
  const oversizedNames = { ...report, passed: false, failedTests: Array.from({ length: 512 }, () => 'x'.repeat(300)) };
  assert.deepEqual(suiteEvidence(commit, oversizedNames, 'failed'), { status: 'failed', failed_tests: null });
});

test('run failure classification exports only bounded infrastructure reason codes', () => {
  assert.equal(classifyRunFailure({ error: Object.assign(new Error('process timed out'), { code: 'ETIMEDOUT' }), output: '' }), 'timeout');
  assert.equal(classifyRunFailure({ error: Object.assign(new Error('disk full'), { code: 'ENOSPC' }), output: '' }), 'disk');
  assert.equal(classifyRunFailure({ error: new Error('ordinary nonzero exit'), output: 'error: test failed' }), null);
  assert.equal(classifyRunFailure({ error: new Error('out of memory'), output: '' }), 'memory');
  assert.equal(classifyRunFailure({ output: 'error: OS error 112: There is not enough space on the disk.' }), 'disk');
  assert.equal(classifyRunFailure({ output: 'error: cannot allocate memory for compiler arena' }), 'memory');
  assert.equal(classifyRunFailure({ output: `error: ENOSPC: no space left on device\n${'x'.repeat(20_000)}` }), 'disk');
  assert.equal(classifyRunFailure({ output: 'error: command timed out while waiting for compiler' }), 'timeout');
  assert.equal(classifyRunFailure({ output: 'test suite::timeout_case ... ok' }), null);
  assert.equal(classifyRunFailure({ output: 'test setup ... ok\r\n  error: job timed out\r\n' }), 'timeout');
  assert.equal(classifyRunFailure({ output: '\n'.repeat(100_000) }), null);
  assert.equal(classifyRunFailure({ output: 'x'.repeat(4 * 1024 * 1024 + 1) }), 'unknown');
  assert.equal(classifyRunFailure({ output: 'no space left on device', inspectionComplete: false }), 'unknown');
});

test('Compute children receive only platform and pinned toolchain environment, not Actions authority or overrides', () => {
  const safe = verifyEnvironment({
    path: 'tools', SystemRoot: 'C:/Windows', HOME: '/home/runner', RUSTUP_HOME: '/rustup', CARGO_HOME: '/cargo',
    RUSTUP_TOOLCHAIN: 'malicious-override', CARGO_TARGET_DIR: '/elsewhere', RUSTFLAGS: '--cfg bad',
    AETHER_ONLY_TESTS: '["test"]', aether_only_tests: '[]', GITHUB_ENV: '/runner/env', github_token: 'secret',
    ACTIONS_RUNTIME_TOKEN: 'runtime-secret', GITHUB_OUTPUT: '/runner/output', GITHUB_PATH: '/runner/path',
    GITHUB_STEP_SUMMARY: '/runner/summary', GH_TOKEN: 'token', NODE_OPTIONS: '--require evil.js',
  });
  assert.equal(safe.PATH, 'tools');
  assert.equal(safe.SYSTEMROOT, 'C:/Windows');
  assert.equal(safe.HOME, '/home/runner');
  assert.equal(safe.RUSTUP_HOME, '/rustup');
  assert.equal(safe.CARGO_HOME, '/cargo');
  assert.equal(safe.RUSTUP_TOOLCHAIN, '1.93.0');
  assert.equal(safe.CI, 'true');
  for (const key of ['CARGO_TARGET_DIR', 'RUSTFLAGS', 'AETHER_ONLY_TESTS', 'GITHUB_ENV', 'github_token', 'ACTIONS_RUNTIME_TOKEN', 'GITHUB_OUTPUT', 'GITHUB_PATH', 'GITHUB_STEP_SUMMARY', 'GH_TOKEN', 'NODE_OPTIONS']) {
    assert.equal(Object.keys(safe).some((candidate) => candidate.toUpperCase() === key.toUpperCase()), false, key);
  }
});

test('output budget rejects zero, oversized, and combined-over-budget files without consuming allowance', () => {
  const cap = 96 * 1024 * 1024;
  assert.equal(outputBudgetDecision(0, 1), 'keep');
  assert.equal(outputBudgetDecision(0, 0), 'empty');
  assert.equal(outputBudgetDecision(0, 128 * 1024 * 1024 + 1), 'oversized');
  assert.equal(outputBudgetDecision(cap - 4, 5), 'artifact_limit');
  assert.equal(outputBudgetDecision(cap - 4, 4), 'keep');
  assert.equal(outputBudgetDecision(-1, 4), 'invalid');
});

test('final manifest reconciliation removes only changed outputs and their smoke claims', () => {
  const receipt = {
    outputs: [
      { name: 'aether-tui', bytes: 10, sha256: 'a'.repeat(64) },
      { name: 'aether-observer', bytes: 20, sha256: 'b'.repeat(64) },
    ],
    smoke_tests: [
      { name: 'aether-tui', command: '--compute-smoke', status: 'passed', sha256: 'a'.repeat(64) },
      { name: 'aether-observer', command: '--compute-smoke', status: 'passed', sha256: 'b'.repeat(64) },
    ], failures: [],
  };
  reconcileOutputs(receipt, [
    { name: 'aether-tui', bytes: 10, sha256: 'a'.repeat(64) },
    { name: 'aether-observer', bytes: 21, sha256: 'c'.repeat(64) },
  ]);
  assert.deepEqual(receipt.outputs.map((item) => item.name), ['aether-tui']);
  assert.deepEqual(receipt.smoke_tests.map((item) => item.name), ['aether-tui']);
  assert.equal(receipt.failures.length, 1);
  assert.equal(receipt.failures[0].step, 'final_digest');
  assert.equal(JSON.stringify(receipt).includes('c'.repeat(64)), false);
});

test('failure receipts use fixed reason labels and never retain arbitrary runner text', () => {
  assert.equal(safeFailureReason({ error: Object.assign(new Error('private path /secret'), { code: 'ETIMEDOUT' }) }), 'timed out');
  assert.equal(safeFailureReason({ error: Object.assign(new Error('disk full /private'), { code: 'ENOSPC' }) }), 'no space left on device');
  assert.equal(safeFailureReason({ error: new Error('token=private-value'), inspectionComplete: false }), 'classification_unavailable');
  assert.equal(safeFailureReason({ error: null }), 'command_failed');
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

test('Windows builds keep long tool paths and SDK locations without inheriting focused tests', () => {
  const paths = 'C:/sdk/bin;'.repeat(500);
  const hints = verifyEnvironment({ Path: paths, 'ProgramFiles(x86)': 'C:/sdk', AETHER_ONLY_TESTS: 'x' });
  assert.equal(hints.PATH, paths);
  assert.equal(hints['PROGRAMFILES(X86)'], 'C:/sdk');
  assert.equal(hints.AETHER_ONLY_TESTS, undefined);
});

test('upload starts clean, rechecks copies, and never treats receipt strings as file paths', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'compute-upload-test-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const source = path.join(root, 'copies');
  fs.mkdirSync(source);
  const items = ['aether-tui.exe', 'aether-observer.exe', 'not-a-product.txt', '../other'];
  const outputs = items.map(name => {
    const file = path.join(source, name);
    fs.writeFileSync(file, 'original');
    return summarizeFile(file, name);
  });
  fs.writeFileSync(path.join(source, 'aether-observer.exe'), 'modified');
  const receipt = { outputs, smoke_tests: outputs.map(({ name, sha256 }) => ({ name, sha256 })), failures: [] };
  const upload = stageUpload(root, source, 'windows-x64', receipt);
  assert.deepEqual(fs.readdirSync(upload).sort(), ['aether-tui.exe', 'receipt.json']);
  assert.equal(fs.readFileSync(path.join(root, 'other'), 'utf8'), 'original');
  const saved = JSON.parse(fs.readFileSync(path.join(upload, 'receipt.json'), 'utf8'));
  assert.deepEqual(saved.outputs.map(x => x.name), ['aether-tui.exe']);
  assert.deepEqual(saved.smoke_tests.map(x => x.name), ['aether-tui.exe']);
  assert.equal(saved.failures.length, 3);
  assert.ok(!JSON.stringify(saved).includes('../other'));
});
