import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { observedImage, isExecutableImage, inspectProduct, assessGlibc, combinedGlibcMaximum, glibcExecutionOptions, validateDispatch, freshSuiteReport, suiteEvidence, classifyRunFailure, verifyEnvironment, verificationCommandEnvironment, sourceStateReason, createResourceSampler, waitForCommand, markerEnablesRuntimeSmoke, smokeOutputPassed, smokeExecutionOptions, expectedSmokeLine, outputBudgetDecision, reconcileOutputs, safeFailureReason, stageUpload, summarizeFile } from './runner.mjs';

const commit = 'a'.repeat(40);

test('only Compute suite and release commands receive the strict verification profile', () => {
  const env = { PATH: 'tools', aether_compute_checks: 'caller-value', TOKEN: 'not forwarded' };
  const base = verifyEnvironment(env);
  assert.equal(base.AETHER_COMPUTE_CHECKS, undefined);
  assert.equal(base.TOKEN, undefined);
  for (const action of ['suite', 'build']) {
    assert.deepEqual(verificationCommandEnvironment(env, action), { ...base, AETHER_COMPUTE_CHECKS: '1' });
  }
  for (const action of ['setup', 'collect']) {
    assert.deepEqual(verificationCommandEnvironment(env, action), base);
  }
});

test('candidate source evidence requires exact HEAD and no tracked, indexed, or untracked changes', () => {
  assert.equal(sourceStateReason(commit, commit, '', true), null);
  assert.equal(sourceStateReason(commit, 'b'.repeat(40), '', true), 'candidate_head_changed');
  assert.equal(sourceStateReason(commit, commit, ' M src-tauri/src/lib.rs', true), 'candidate_tree_changed');
  assert.equal(sourceStateReason(commit, commit, 'M  src-tauri/src/lib.rs', true), 'candidate_tree_changed');
  assert.equal(sourceStateReason(commit, commit, '?? generated/source.rs', true), 'candidate_tree_changed');
  assert.equal(sourceStateReason(commit, commit, '', false), 'candidate_state_unavailable');
  // A later clean checkout cannot re-attribute products made in a dirty step.
  assert.equal(sourceStateReason(commit, commit, '', true, [{ step: 'candidate_source' }]), 'candidate_previously_changed');
  assert.equal(sourceStateReason(commit, commit, '', true, [{ step: 'full_suite' }]), null);
});

test('command observation waits for close, preserving nonzero and launch errors', async () => {
  const callbacks = {};
  const observed = waitForCommand(() => ({ once(event, fn) { callbacks[event] = fn; } }));
  callbacks.close(7);
  assert.deepEqual(await observed, { status: 7, error: null });

  const unavailable = new Error('launch');
  const failed = waitForCommand(() => ({ once(event, fn) { callbacks[event] = fn; } }));
  callbacks.error(unavailable);
  callbacks.close(-1);
  assert.deepEqual(await failed, { status: null, error: unavailable });
  assert.deepEqual(await waitForCommand(() => { throw unavailable; }), { status: null, error: unavailable });
});

test('resource sampler reports bounded low free memory and volume with the initial total', () => {
  const samples = [
    { memory: { total_mib: 8192, free_mib: 4096 }, volume: { total_mib: 100000, free_mib: 80000 } },
    { memory: { total_mib: 8192, free_mib: 3072 }, volume: { total_mib: 100000, free_mib: 50000 } },
  ];
  const sampler = createResourceSampler(() => samples.shift());
  sampler.sample();
  sampler.sample();
  assert.deepEqual(sampler.finish(), {
    scope: 'runner-v1', period_ms: 2000, count: 2,
    memory: { total_mib: 8192, start_free_mib: 4096, low_free_mib: 3072 },
    volume: { total_mib: 100000, start_free_mib: 80000, low_free_mib: 50000 },
  });
});

test('resource sampler nulls only unavailable, changing, oversized, or failed metric categories', () => {
  const samples = [
    { memory: { total_mib: 4096, free_mib: 2000 }, volume: { total_mib: 100000, free_mib: 90000 } },
    { memory: { total_mib: 4096, free_mib: 1500 }, volume: { total_mib: 100001, free_mib: 80000 } },
  ];
  const sampler = createResourceSampler(() => samples.shift());
  sampler.sample();
  sampler.sample();
  assert.equal(sampler.finish().memory.low_free_mib, 1500);
  assert.equal(sampler.finish().volume, null);

  let calls = 0;
  const unavailable = createResourceSampler(() => {
    calls += 1;
    if (calls === 1) throw new Error('do not retain this text');
    return { memory: { total_mib: 2 ** 30 + 1, free_mib: 1 }, volume: null };
  });
  unavailable.sample();
  unavailable.sample();
  assert.deepEqual(unavailable.finish(), {
    scope: 'runner-v1', period_ms: 2000, count: 2, memory: null, volume: null,
  });
});

function elf64X64() {
  const bytes = Buffer.alloc(120);
  bytes.set([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1], 0);
  bytes.writeUInt16LE(3, 16);
  bytes.writeUInt16LE(62, 18);
  bytes.writeUInt32LE(1, 20);
  bytes.writeBigUInt64LE(0x1000n, 24);
  bytes.writeBigUInt64LE(64n, 32);
  bytes.writeUInt16LE(64, 52);
  bytes.writeUInt16LE(56, 54);
  bytes.writeUInt16LE(1, 56);
  bytes.writeUInt32LE(1, 64);
  bytes.writeUInt32LE(5, 68); // executable PT_LOAD
  bytes.writeBigUInt64LE(0x1000n, 80);
  bytes.writeBigUInt64LE(64n, 72);
  bytes.writeBigUInt64LE(56n, 96);
  bytes.writeBigUInt64LE(56n, 104);
  return bytes;
}

function pe32PlusX64() {
  const pe = 0x80;
  const optional = pe + 24;
  const section = optional + 240;
  const bytes = Buffer.alloc(0x400);
  bytes[0] = 0x4d;
  bytes[1] = 0x5a;
  bytes.writeUInt32LE(pe, 0x3c);
  bytes.write('PE\0\0', pe, 'ascii');
  bytes.writeUInt16LE(0x8664, pe + 4);
  bytes.writeUInt16LE(1, pe + 6);
  bytes.writeUInt16LE(240, pe + 20);
  bytes.writeUInt16LE(0x0002, pe + 22);
  bytes.writeUInt16LE(0x20b, optional);
  bytes.writeUInt32LE(0x1000, optional + 16);
  bytes.writeUInt32LE(0x2000, optional + 56);
  bytes.writeUInt32LE(0x200, optional + 60);
  bytes.writeUInt32LE(0x1000, section + 12);
  bytes.writeUInt32LE(0x20000000, section + 36); // IMAGE_SCN_MEM_EXECUTE
  bytes.writeUInt32LE(0x200, section + 16);
  bytes.writeUInt32LE(0x200, section + 20);
  return bytes;
}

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

test('a strict run requires a fresh report and never deletes or uses a previous result', (t) => {
  const candidate = fs.mkdtempSync(path.join(os.tmpdir(), 'compute-report-'));
  t.after(() => fs.rmSync(candidate, { recursive: true, force: true }));
  const git = path.join(candidate, '.git');
  fs.mkdirSync(git);
  const report = path.join(git, 'aether-last-verify.json');
  assert.equal(freshSuiteReport(candidate), report);
  fs.writeFileSync(report, 'old result for this commit');
  assert.throws(() => freshSuiteReport(candidate), /fresh/);
  assert.equal(fs.readFileSync(report, 'utf8'), 'old result for this commit');
});

test('scoped full reports keep only consistent crate-v1 identities and preserve legacy reports', () => {
  const base = { commit, level: 'full', completeRun: true, dirty: false, failedTestsComplete: true };
  const pass = { ...base, passed: true, failedTests: [], computeTestScope: 'crate-v1' };
  assert.deepEqual(suiteEvidence(commit, pass, 'passed'), { status: 'passed', failed_tests: [], test_scope: 'crate-v1' });

  const fail = { ...base, passed: false, failedTests: ['src_tauri::aether::tests::broken'], computeTestScope: 'crate-v1' };
  assert.deepEqual(suiteEvidence(commit, fail, 'failed'), {
    status: 'failed', failed_tests: ['src_tauri::aether::tests::broken'], test_scope: 'crate-v1',
  });
  for (const bad of [
    { ...pass, computeTestScope: 'crate-v2' },
    { ...pass, computeTestScope: '' },
    { ...pass, failedTests: ['src_tauri::aether::tests::broken'] },
    { ...fail, failedTests: ['aether::tests::broken'] },
    { ...fail, failedTests: ['src_tauri::   '] },
    { ...fail, failedTests: ['src_tauri::broken\ncase'] },
    { ...fail, failedTests: ['src_tauri::aether::tests::broken', 'src_tauri::aether::tests::broken'] },
  ]) assert.deepEqual(suiteEvidence(commit, bad, bad.passed ? 'passed' : 'failed'), { status: 'failed', failed_tests: null });
  assert.deepEqual(suiteEvidence(commit, pass, 'failed'), { status: 'failed', failed_tests: null }, 'outer exit must match the report');

  const legacy = { ...base, passed: false, failedTests: ['crate::case'] };
  assert.deepEqual(suiteEvidence(commit, legacy, 'failed'), { status: 'failed', failed_tests: ['crate::case'] });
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
  const elf = elf64X64();
  const pe = pe32PlusX64();
  assert.equal(isExecutableImage(elf, 'linux-x64'), true);
  assert.equal(isExecutableImage(pe, 'windows-x64'), true);
  assert.equal(isExecutableImage(elf, 'windows-x64'), false);
  assert.equal(isExecutableImage(pe, 'linux-x64'), false);
  assert.equal(isExecutableImage(Buffer.from('not an executable'), 'linux-x64'), false);
});

test('executable checks require complete x64 ELF and PE executable headers', () => {
  for (const mutate of [
    (bytes) => { bytes[1] |= 0x80; },
    (bytes) => { bytes.writeUInt32LE(4, 68); },
    (bytes) => { bytes.writeBigUInt64LE(0x2000n, 24); },
    (bytes) => { bytes[4] = 1; },
    (bytes) => { bytes[5] = 2; },
    (bytes) => { bytes.writeUInt16LE(3, 18); },
    (bytes) => { bytes.writeUInt16LE(1, 16); },
    (bytes) => { bytes.writeBigUInt64LE(200n, 32); },
  ]) {
    const bytes = elf64X64();
    mutate(bytes);
    assert.equal(isExecutableImage(bytes, 'linux-x64'), false);
  }
  for (const mutate of [
    (bytes) => { bytes[0x80] |= 0x80; },
    (bytes) => { bytes.writeUInt32LE(0, 0x80 + 24 + 240 + 36); },
    (bytes) => { bytes.writeUInt32LE(0x1800, 0x80 + 24 + 16); },
    (bytes) => { bytes.writeUInt16LE(0x14c, 0x84); },
    (bytes) => { bytes.writeUInt16LE(0x010f, 0x96); },
    (bytes) => { bytes.writeUInt16LE(0x2000, 0x96); },
    (bytes) => { bytes.writeUInt32LE(0x10000, 0x80 + 24 + 60); },
  ]) {
    const bytes = pe32PlusX64();
    mutate(bytes);
    assert.equal(isExecutableImage(bytes, 'windows-x64'), false);
  }
  assert.equal(isExecutableImage(elf64X64().subarray(0, 63), 'linux-x64'), false);
  assert.equal(isExecutableImage(pe32PlusX64().subarray(0, 300), 'windows-x64'), false);
});

test('Linux ABI checks require actual bounded undefined-symbol GLIBC evidence', () => {
  const symbols = [
    '0000000000000000      DF *UND* 0000000000000000 (GLIBC_2.2.5) memcpy',
    '0000000000000000      DF *UND* 0000000000000000 (GLIBC_2.34) __libc_start_main',
  ].join('\n');
  assert.deepEqual(assessGlibc({ status: 0, stdout: symbols }), { status: 'passed', maximum: '2.34', error: null });
  const weak = '0000000000000000  w   DF *UND*\t0000000000000000 (GLIBC_2.18) __cxa_thread_atexit_impl';
  assert.equal(assessGlibc({ status: 0, stdout: weak }).maximum, '2.18');
  for (const version of ['2.035', '2.35.0.0', '2.4.65536']) {
    assert.equal(assessGlibc({ status: 0, stdout: weak.replace('2.18', version) }).error, 'glibc_scan_unavailable');
  }
  assert.equal(assessGlibc({ status: 0, stdout: `${symbols}\n000 *UND* GLIBC_99` }).error, 'glibc_scan_unavailable');
  assert.equal(assessGlibc({ status: 0, stdout: 'no versioned undefined symbols' }).error, 'glibc_version_unknown');
  assert.equal(assessGlibc({ status: 0, stdout: symbols.replace('2.34', '2.36') }).error, 'glibc_version_exceeds_limit');
  assert.equal(assessGlibc({ status: 1, stdout: symbols }).error, 'glibc_scan_unavailable');
  assert.equal(assessGlibc({ status: 0, error: new Error('missing'), stdout: symbols }).error, 'glibc_scan_unavailable');
  assert.equal(assessGlibc({ status: 0, stdout: 'x'.repeat(8 * 1024 * 1024 + 1) }).error, 'glibc_scan_unavailable');
});

test('glibc_max is emitted only for all five retained Linux products with valid compatible observations', () => {
  const names = ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline', 'aether-worktrees'];
  assert.equal(combinedGlibcMaximum('linux-x64', names, ['2.34', '2.35', '2.2.5', '2.17', '2.35']), '2.35');
  assert.equal(combinedGlibcMaximum('windows-x64', names, ['2.34', '2.35', '2.2.5', '2.17', '2.35']), null);
  assert.equal(combinedGlibcMaximum('linux-x64', names.slice(1), ['2.34', '2.35', '2.2.5', '2.17', '2.35']), null);
  assert.equal(combinedGlibcMaximum('linux-x64', names, ['2.34', '2.36', '2.2.5', '2.17', '2.35']), null);
  assert.equal(combinedGlibcMaximum('linux-x64', names, ['2.34', null, '2.2.5', '2.17', '2.35']), null);
});

test('ABI inspection uses only the fixed system objdump with bounded shell-free execution', () => {
  const options = glibcExecutionOptions('/evidence/aether-tui', { PATH: 'bad', GH_TOKEN: 'secret' });
  assert.deepEqual(options, {
    cwd: '/', env: { PATH: '/usr/bin:/bin', LANG: 'C', LC_ALL: 'C' }, encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024, timeout: 15_000, windowsHide: true, shell: false,
  });
});

test('invalid formats and failed ABI scans remain available but are ineligible for smoke execution', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'compute-preflight-test-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const invalid = path.join(root, 'bad-elf');
  fs.writeFileSync(invalid, Buffer.from('not ELF'));
  let scannerCalled = false;
  const bad = inspectProduct(invalid, 'linux-x64', () => { scannerCalled = true; throw new Error('must not scan'); });
  assert.deepEqual(bad, { imageValid: false, abi: null, eligible: false, error: 'invalid_platform_executable' });
  assert.equal(scannerCalled, false);
  assert.equal(fs.existsSync(invalid), true);

  const valid = path.join(root, 'valid-elf');
  fs.writeFileSync(valid, elf64X64());
  assert.equal(inspectProduct(valid, 'linux-x64', () => ({ status: 'passed', maximum: '2.35', error: null })).eligible, true);
  const abiFailure = inspectProduct(valid, 'linux-x64', () => ({ status: 'failed', maximum: null, error: 'glibc_scan_unavailable' }));
  assert.deepEqual(abiFailure, {
    imageValid: true, abi: { status: 'failed', maximum: null, error: 'glibc_scan_unavailable' },
    eligible: false, error: 'glibc_scan_unavailable',
  });
  assert.equal(fs.existsSync(valid), true);

  const windows = path.join(root, 'valid.exe');
  fs.writeFileSync(windows, pe32PlusX64());
  assert.equal(inspectProduct(windows, 'windows-x64').eligible, true);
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
