import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { maxGlibc, exceeds } from '../../scripts/check-glibc.mjs';

const SHA = /^[0-9a-f]{40}$/i;
const RUN = /^[0-9a-f]{32}$/;
const DIGEST = /^[0-9a-f]{64}$/;
const ATTEMPT = /^[1-9][0-9]*$/;
const BINARIES = ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline', 'aether-worktrees'];
const MAX_FAILURE_SCAN_BYTES = 4 * 1024 * 1024;
const MAX_OUTPUT_BYTES = 96 * 1024 * 1024;
const MAX_SINGLE_OUTPUT_BYTES = 128 * 1024 * 1024;
const MAX_RECEIPT_BYTES = 512 * 1024;
const MAX_FAILED_TEST_BYTES = 128 * 1024;
const RESOURCE_SAMPLE_PERIOD_MS = 2000;
const MAX_RESOURCE_SAMPLES = 10000;
const MAX_RESOURCE_MIB = 2 ** 30;
const CHILD_ENV_NAMES = new Set([
  'PATH', 'SYSTEMROOT', 'WINDIR', 'COMSPEC', 'PATHEXT', 'TEMP', 'TMP', 'TMPDIR', 'HOME', 'USERPROFILE',
  'LOCALAPPDATA', 'APPDATA', 'CARGO_HOME', 'RUSTUP_HOME', 'SYSTEMDRIVE',
  'PROGRAMDATA', 'PROGRAMFILES', 'PROGRAMFILES(X86)', 'PROGRAMW6432', 'HOMEDRIVE', 'HOMEPATH',
  'USER', 'USERNAME', 'LANG', 'LC_ALL',
]);

export function validateDispatch(input) {
  const commit = input.commit?.trim();
  const run = input.run?.trim() ?? '';
  const attempt = (input.attempt?.trim() || '1');
  const specSha = input.specSha?.trim() ?? '';
  const control = input.control?.trim() ?? '';
  if (!SHA.test(commit ?? '')) throw new Error('commit must be a full 40-character hexadecimal SHA');
  if (run && !RUN.test(run)) throw new Error('run must be 32 lowercase hexadecimal characters');
  if (!ATTEMPT.test(attempt) || !Number.isSafeInteger(Number(attempt))) throw new Error('attempt must be a positive decimal integer');
  if (specSha && !DIGEST.test(specSha)) throw new Error('spec_sha must be 64 lowercase hexadecimal characters');
  if (control && !SHA.test(control)) throw new Error('control must be a full 40-character hexadecimal SHA');
  return { commit: commit.toLowerCase(), run, attempt, specSha, control };
}

export function summarizeFile(file, name) {
  const bytes = fs.readFileSync(file);
  return { name, bytes: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
}

export function outputBudgetDecision(total, bytes) {
  if (!Number.isSafeInteger(total) || total < 0 || !Number.isSafeInteger(bytes) || bytes < 0) return 'invalid';
  if (bytes === 0) return 'empty';
  if (bytes > MAX_SINGLE_OUTPUT_BYTES) return 'oversized';
  if (total + bytes > MAX_OUTPUT_BYTES) return 'artifact_limit';
  return 'keep';
}

export function reconcileOutputs(receipt, observed) {
  const actual = new Map(observed.map((item) => [item.name, item]));
  const kept = [];
  const dropped = [];
  for (const output of receipt.outputs) {
    const after = actual.get(output.name);
    const smoke = receipt.smoke_tests.find((item) => item.name === output.name);
    if (!after || after.bytes !== output.bytes || after.sha256 !== output.sha256 || smoke?.sha256 !== output.sha256) {
      dropped.push(output.name);
      receipt.failures.push({ step: 'final_digest', binary: output.name, exit_code: null, error: 'output changed after collection', log_tail: '' });
      continue;
    }
    kept.push(output);
  }
  receipt.outputs = kept;
  const names = new Set(kept.map((item) => item.name));
  receipt.smoke_tests = receipt.smoke_tests.filter((item) => names.has(item.name));
  return dropped;
}

export function isExecutableImage(bytes, platform) {
  if (platform === 'linux-x64') return isElf64X64Executable(bytes);
  if (platform !== 'windows-x64' || bytes.length < 64 || bytes[0] !== 0x4d || bytes[1] !== 0x5a) return false;
  const pe = bytes.readUInt32LE(0x3c);
  if (pe < 64 || pe + 24 > bytes.length || bytes.readUInt32LE(pe) !== 0x00004550) return false;
  const machine = bytes.readUInt16LE(pe + 4);
  const sectionCount = bytes.readUInt16LE(pe + 6);
  const optionalBytes = bytes.readUInt16LE(pe + 20);
  const characteristics = bytes.readUInt16LE(pe + 22);
  const optional = pe + 24;
  const entryPoint = optional + 20 <= bytes.length ? bytes.readUInt32LE(optional + 16) : 0;
  const sizeOfImage = optional + 60 <= bytes.length ? bytes.readUInt32LE(optional + 56) : 0;
  if (machine !== 0x8664 || sectionCount < 1 || sectionCount > 96 || optionalBytes < 240
      || optional + optionalBytes > bytes.length || bytes.readUInt16LE(optional) !== 0x20b
      || entryPoint === 0 || sizeOfImage <= entryPoint || (characteristics & 0x0002) === 0
      || (characteristics & 0x2100) !== 0) return false;
  const sectionTable = optional + optionalBytes;
  const sectionEnd = sectionTable + sectionCount * 40;
  const sizeOfHeaders = bytes.readUInt32LE(optional + 60);
  if (sectionEnd > bytes.length || sizeOfHeaders < sectionEnd || sizeOfHeaders > bytes.length) return false;
  let executableEntry = false;
  for (let index = 0; index < sectionCount; index += 1) {
    const at = sectionTable + index * 40;
    const rawBytes = bytes.readUInt32LE(at + 16);
    const rawOffset = bytes.readUInt32LE(at + 20);
    if (rawBytes > 0 && (rawOffset < sizeOfHeaders || rawOffset + rawBytes > bytes.length)) return false;
    const sectionAddress = bytes.readUInt32LE(at + 12);
    if ((bytes.readUInt32LE(at + 36) & 0x20000000) !== 0
        && sectionAddress <= entryPoint && entryPoint < sectionAddress + rawBytes) executableEntry = true;
  }
  return executableEntry;
}

function isElf64X64Executable(bytes) {
  if (bytes.length < 64 || bytes.readUInt32LE(0) !== 0x464c457f
      || bytes[4] !== 2 || bytes[5] !== 1 || bytes[6] !== 1) return false;
  const type = bytes.readUInt16LE(16);
  const entryPoint = bytes.readBigUInt64LE(24);
  if ((type !== 2 && type !== 3) || bytes.readUInt16LE(18) !== 62 || bytes.readUInt32LE(20) !== 1
      || entryPoint === 0n || bytes.readUInt16LE(52) !== 64) return false;
  const programOffset = bytes.readBigUInt64LE(32);
  const entryBytes = bytes.readUInt16LE(54);
  const entries = bytes.readUInt16LE(56);
  if (programOffset < 64n || entryBytes < 56 || entries < 1
      || programOffset + BigInt(entryBytes) * BigInt(entries) > BigInt(bytes.length)) return false;
  let executableEntry = false;
  for (let index = 0; index < entries; index += 1) {
    const at = Number(programOffset + BigInt(index * entryBytes));
    const kind = bytes.readUInt32LE(at);
    const fileOffset = bytes.readBigUInt64LE(at + 8);
    const fileBytes = bytes.readBigUInt64LE(at + 32);
    if (fileBytes && fileOffset + fileBytes > BigInt(bytes.length)) return false;
    if (kind !== 1) continue;
    const address = bytes.readBigUInt64LE(at + 16);
    if (fileBytes > bytes.readBigUInt64LE(at + 40)) return false;
    if ((bytes.readUInt32LE(at + 4) & 1) !== 0 && address <= entryPoint
        && entryPoint < address + fileBytes) executableEntry = true;
  }
  return executableEntry;
}

const GLIBC_SCAN_LIMIT = 8 * 1024 * 1024;
const GLIBC_LIMIT = '2.35';
// objdump prints separate binding/type columns for weak references ("w DF").
const GLIBC_SYMBOL = /^\s*[0-9a-f]+\s+(?:[a-z]+\s+){0,3}\*UND\*\s+[0-9a-f]+\s+\(GLIBC_(\d+(?:\.\d+)*)\)\s+\S+/i;

function canonicalGlibc(version) {
  return typeof version === 'string' && /^2\.(?:0|[1-9]\d{0,4})(?:\.(?:0|[1-9]\d{0,4}))?$/.test(version)
    && version.split('.').every((component) => Number(component) <= 65535);
}

export function assessGlibc(result = {}) {
  if (result.error || result.signal || result.status !== 0 || typeof result.stdout !== 'string'
      || Buffer.byteLength(result.stdout) > GLIBC_SCAN_LIMIT) {
    return { status: 'failed', maximum: null, error: 'glibc_scan_unavailable' };
  }
  const versions = [];
  for (const line of result.stdout.split(/\r?\n/)) {
    if (!/\*UND\*/i.test(line) || !/GLIBC_/i.test(line)) continue;
    const match = GLIBC_SYMBOL.exec(line);
    if (!match || !canonicalGlibc(match[1])) {
      return { status: 'failed', maximum: null, error: 'glibc_scan_unavailable' };
    }
    versions.push(`GLIBC_${match[1]}`);
  }
  const maximum = maxGlibc(versions.join('\n'));
  if (!canonicalGlibc(maximum)) {
    return { status: 'failed', maximum: null, error: 'glibc_version_unknown' };
  }
  if (exceeds(maximum, GLIBC_LIMIT)) return { status: 'failed', maximum, error: 'glibc_version_exceeds_limit' };
  return { status: 'passed', maximum, error: null };
}

export function combinedGlibcMaximum(platform, outputNames, maxima) {
  if (platform !== 'linux-x64' || !Array.isArray(outputNames) || !Array.isArray(maxima)
      || outputNames.length !== BINARIES.length || maxima.length !== BINARIES.length
      || new Set(outputNames).size !== BINARIES.length || !BINARIES.every((name) => outputNames.includes(name))
      || maxima.some((value) => !canonicalGlibc(value) || exceeds(value, GLIBC_LIMIT))) return null;
  return maxima.reduce((best, value) => (exceeds(value, best) ? value : best));
}

export function glibcExecutionOptions(file) {
  return {
    cwd: '/', env: { PATH: '/usr/bin:/bin', LANG: 'C', LC_ALL: 'C' }, encoding: 'utf8',
    maxBuffer: GLIBC_SCAN_LIMIT, timeout: 15_000, windowsHide: true, shell: false,
  };
}

function checkGlibc(file) {
  try {
    const result = spawnSync('/usr/bin/objdump', ['-T', file], glibcExecutionOptions(file));
    return assessGlibc(result);
  } catch {
    return { status: 'failed', maximum: null, error: 'glibc_scan_unavailable' };
  }
}

export function inspectProduct(file, platform, glibcProbe = checkGlibc) {
  let imageValid = false;
  try { imageValid = isExecutableImage(fs.readFileSync(file), platform); } catch { /* Preserve the output for bounded manual inspection. */ }
  if (!imageValid) return { imageValid: false, abi: null, eligible: false, error: 'invalid_platform_executable' };
  if (platform !== 'linux-x64') return { imageValid: true, abi: null, eligible: true, error: null };
  const abi = glibcProbe(file);
  return { imageValid: true, abi, eligible: abi.status === 'passed', error: abi.error };
}

export function markerEnablesRuntimeSmoke(contents) {
  return contents === 'aether-compute-smoke/v1\n';
}

export function smokeOutputPassed(result, expected) {
  return result.status === 0 && !result.error && !result.signal && result.stderr === ''
    && (result.stdout === `${expected}\n` || result.stdout === `${expected}\r\n`);
}

export function expectedSmokeLine(name) {
  return `aether-compute-smoke/v1 ${name.replace(/\.exe$/i, '')}`;
}

export function smokeExecutionOptions(file, cwd, sourceEnv = process.env) {
  const env = {};
  for (const key of ['PATH', 'SystemRoot', 'WINDIR']) if (sourceEnv[key]) env[key] = sourceEnv[key];
  return { cwd, env, encoding: 'utf8', maxBuffer: 4096, timeout: 3000, windowsHide: true, shell: false };
}

function gitHead(dir) {
  const result = spawnSync('git', ['rev-parse', '--verify', 'HEAD^{commit}'], {
    cwd: dir, encoding: 'utf8', maxBuffer: 4096, env: verifyEnvironment(process.env),
  });
  if (result.status !== 0) throw new Error('cannot resolve candidate HEAD');
  return result.stdout.trim().toLowerCase();
}

export function sourceStateReason(expectedHead, actualHead, statusOutput, available = true, failures = []) {
  if (failures.some(f => f?.step === 'candidate_source')) return 'candidate_previously_changed';
  if (!available || typeof expectedHead !== 'string' || typeof actualHead !== 'string' || typeof statusOutput !== 'string') {
    return 'candidate_state_unavailable';
  }
  if (actualHead.toLowerCase() !== expectedHead.toLowerCase()) return 'candidate_head_changed';
  if (statusOutput.length > 0) return 'candidate_tree_changed';
  return null;
}

function validResourceMetric(metric) {
  return metric && Number.isInteger(metric.total_mib) && metric.total_mib > 0 && metric.total_mib <= MAX_RESOURCE_MIB
    && Number.isInteger(metric.free_mib) && metric.free_mib >= 0 && metric.free_mib <= metric.total_mib;
}

export function createResourceSampler(read) {
  let count = 0;
  const state = {
    memory: { valid: true, total: null, start: null, low: null },
    volume: { valid: true, total: null, start: null, low: null },
  };
  const record = (name, value) => {
    const current = state[name];
    if (!current.valid) return;
    if (!validResourceMetric(value) || (current.total !== null && current.total !== value.total_mib)) {
      current.valid = false;
      return;
    }
    if (current.total === null) {
      current.total = value.total_mib;
      current.start = value.free_mib;
    }
    current.low = current.low === null ? value.free_mib : Math.min(current.low, value.free_mib);
  };
  return {
    sample() {
      if (count >= MAX_RESOURCE_SAMPLES) return;
      count += 1;
      let observed;
      try { observed = read(); } catch {
        state.memory.valid = false;
        state.volume.valid = false;
        return;
      }
      record('memory', observed?.memory);
      record('volume', observed?.volume);
    },
    finish() {
      while (count < 2) this.sample();
      const summarize = (value) => value.valid && value.total !== null
        ? { total_mib: value.total, start_free_mib: value.start, low_free_mib: value.low } : null;
      return {
        scope: 'runner-v1', period_ms: RESOURCE_SAMPLE_PERIOD_MS,
        count, memory: summarize(state.memory), volume: summarize(state.volume),
      };
    },
  };
}

function bytesToMib(bytes) {
  if (typeof bytes === 'number') {
    if (!Number.isSafeInteger(bytes) || bytes < 0) return null;
    bytes = BigInt(bytes);
  }
  if (typeof bytes !== 'bigint' || bytes < 0n) return null;
  const mib = bytes / 1048576n;
  if (mib > BigInt(MAX_RESOURCE_MIB)) return null;
  return Number(mib);
}

function readResourceObservation(dir) {
  let memory = null;
  try {
    const candidate = { total_mib: bytesToMib(os.totalmem()), free_mib: bytesToMib(os.freemem()) };
    if (validResourceMetric(candidate)) memory = candidate;
  } catch { /* unavailable metrics stay null */ }

  let volume = null;
  try {
    if (typeof fs.statfsSync === 'function') {
      const stats = fs.statfsSync(dir, { bigint: true });
      const candidate = {
        total_mib: bytesToMib(stats.blocks * stats.bsize),
        free_mib: bytesToMib(stats.bavail * stats.bsize),
      };
      if (validResourceMetric(candidate)) volume = candidate;
    }
  } catch { /* unavailable metrics stay null */ }
  return { memory, volume };
}

function candidateSourceReason(dir, expectedHead, failures) {
  const env = verifyEnvironment(process.env);
  let actualHead;
  try { actualHead = gitHead(dir); } catch { return 'candidate_state_unavailable'; }
  const status = spawnSync('git', ['status', '--porcelain=v1', '--untracked-files=all'], {
    cwd: dir, encoding: 'utf8', maxBuffer: 1024 * 1024, windowsHide: true, env,
  });
  const available = !status.error && status.status === 0;
  return sourceStateReason(expectedHead, actualHead, status.stdout, available, failures);
}

function sourceStateGuard(receipt, dir, expectedHead, phase) {
  const reason = candidateSourceReason(dir, expectedHead, receipt.failures);
  if (!reason) return true;
  receipt.failures.push({ step: 'candidate_source', exit_code: null, error: reason, log_tail: '' });
  if (phase === 'setup') receipt.dependencies = 'failed';
  if (phase === 'suite') {
    receipt.suite.status = 'failed';
    receipt.suite.failed_tests = null;
  }
  if (phase === 'build') receipt.build.status = 'failed';
  if (phase === 'collect') {
    receipt.suite.status = 'failed';
    receipt.suite.failed_tests = null;
    receipt.build.status = 'failed';
    receipt.outputs = [];
    receipt.smoke_tests = [];
  }
  writeReceipt(receipt);
  if (phase === 'collect') publishEvidence(receipt);
  process.exitCode = 1;
  return false;
}

function envInputs() {
  return validateDispatch({
    commit: process.env.INPUT_COMMIT ?? process.env.EXPECTED_COMMIT,
    run: process.env.INPUT_RUN ?? process.env.RUN_ID,
    attempt: process.env.INPUT_ATTEMPT ?? process.env.ATTEMPT,
    specSha: process.env.INPUT_SPEC_SHA ?? process.env.SPEC_SHA,
    control: process.env.INPUT_CONTROL ?? process.env.CONTROL_SHA,
  });
}

function emitOutputs(values) {
  const out = process.env.GITHUB_OUTPUT;
  if (!out) throw new Error('GITHUB_OUTPUT is unavailable');
  fs.appendFileSync(out, Object.entries(values).map(([key, value]) => `${key}=${value}\n`).join(''));
}

// The isolated Actions checkout must not bring its own result, even for the
// same SHA. Never unlink a report or follow a caller-selected Git directory.
export function freshSuiteReport(candidate) {
  const metadata = path.join(candidate, '.git');
  const git = fs.lstatSync(metadata);
  if (!git.isDirectory() || git.isSymbolicLink()) throw new Error('expected a standalone checkout');
  const file = path.join(metadata, 'aether-last-verify.json');
  try { fs.lstatSync(file); }
  catch (error) { if (error.code === 'ENOENT') return file; throw error; }
  throw new Error('expected a fresh full verification report');
}

// Use the exact checkout's full-suite report, not a log substring or a previous branch.
export function suiteEvidence(commit, report, observed) {
  const failClosed = { status: 'failed', failed_tests: null };
  if (report?.commit !== commit || report.level !== 'full' || report.completeRun !== true || report.dirty !== false
      || report.failedTestsComplete !== true || !Array.isArray(report.failedTests)
      || !report.failedTests.every(name => typeof name === 'string' && name.length <= 512)
      || report.failedTests.length > 512
      || Buffer.byteLength(JSON.stringify(report.failedTests)) > MAX_FAILED_TEST_BYTES) return failClosed;
  const scoped = report.computeTestScope !== undefined;
  if (scoped && report.computeTestScope !== 'crate-v1') return failClosed;
  if (scoped && report.failedTests.some((name) => !['src_tauri', 'aether_worktrees', 'aether_desktop', 'aether_run', 'npm', 'aether_node']
      .some((suite) => name.startsWith(`${suite}::`) && name.slice(suite.length + 2).trim().length > 0 && !/[\x00-\x1f\x7f]/.test(name)))) {
    return failClosed;
  }
  if (new Set(report.failedTests).size !== report.failedTests.length) return failClosed;
  const passed = observed === 'passed' && report.passed === true && report.failedTests.length === 0;
  const failed = observed === 'failed' && report.passed === false && report.failedTests.length > 0;
  if (!passed && !failed) return failClosed;
  return {
    status: passed ? 'passed' : 'failed',
    failed_tests: failed ? report.failedTests : [],
    ...(scoped ? { test_scope: 'crate-v1' } : {}),
  };
}

// Scan only a bounded complete log and require diagnostic-shaped timeout lines;
// ordinary test names and uninspected tails never become resource labels.
export function classifyRunFailure({ error, output = '', inspectionComplete = true } = {}) {
  if (!inspectionComplete || Buffer.byteLength(output) > MAX_FAILURE_SCAN_BYTES) return 'unknown';
  const code = String(error?.code ?? '').toUpperCase();
  if (code === 'ETIMEDOUT') return 'timeout';
  if (code === 'ENOSPC' || code === '112') return 'disk';
  if (code === 'ENOMEM') return 'memory';
  const message = `${error?.message ?? ''}\n${output}`.toLowerCase();
  if (/\b(?:enospc|os error 112)\b|no space left on device|disk full|not enough space(?: on (?:the )?disk)?/.test(message)) return 'disk';
  if (/\b(?:enomem|out of memory|cannot allocate memory|memory exhausted)\b/.test(message)) return 'memory';
  if (/^[ \t]*(?:error:[ \t]*)?(?:(?:process|command|job|step|operation|request|runner)[ \t]+(?:has[ \t]+)?(?:timed out|timeout(?: expired)?)|timed out|timeout expired|time limit exceeded|deadline exceeded)\b/m.test(message)) return 'timeout';
  return null;
}

export function verifyEnvironment(env) {
  const safe = {};
  for (const [key, value] of Object.entries(env)) {
    const canonical = key.toUpperCase();
    const limit = canonical === 'PATH' ? 32767 : 4096;
    if (CHILD_ENV_NAMES.has(canonical) && typeof value === 'string' && value.length <= limit) safe[canonical] = value;
  }
  safe.CI = 'true';
  safe.RUSTUP_TOOLCHAIN = '1.93.0';
  safe.GIT_CONFIG_NOSYSTEM = '1';
  safe.GIT_TERMINAL_PROMPT = '0';
  safe.GIT_PAGER = 'cat';
  return safe;
}

export function verificationCommandEnvironment(env, action) {
  const safe = verifyEnvironment(env);
  if (action === 'suite' || action === 'build') safe.AETHER_COMPUTE_CHECKS = '1';
  return safe;
}

export function safeFailureReason({ error, output = '', inspectionComplete = true } = {}) {
  const resource = classifyRunFailure({ error, output, inspectionComplete });
  if (resource === 'timeout') return 'timed out';
  if (resource === 'disk') return 'no space left on device';
  if (resource === 'memory') return 'out of memory';
  if (resource === 'unknown') return 'classification_unavailable';
  return error ? 'runner_error' : 'command_failed';
}

// Missing runner facts must not make two failed jobs appear comparable.
export function observedImage(env) {
  const tag = value => typeof value === 'string' && /^[a-z0-9._+-]{1,80}$/i.test(value) ? value : null;
  return { image: tag(env.ImageOS), image_version: tag(env.ImageVersion) };
}

function baseReceipt(input) {
  return {
    schema: 'aether.compute-evidence/v1', control_sha: input.control, commit: input.commit,
    run: input.run || null, attempt: input.attempt, spec_sha: input.specSha || null,
    platform: process.env.PLATFORM_ID, suite: { status: 'not_run', command: 'node scripts/verify.mjs full' },
    build: { status: 'not_run', command: 'node scripts/verify.mjs release' },
    smoke_tests: [], outputs: [], failures: [], versions: {}, step_times_ms: {}, resource_samples: {}, provider_run_id: process.env.PROVIDER_RUN_ID,
    provider_run_attempt: process.env.GITHUB_RUN_ATTEMPT, checked_commit: null, base_failed_tests: null,
  };
}

function evidenceDir() {
  if (!process.env.EVIDENCE_DIR) throw new Error('EVIDENCE_DIR is unavailable');
  const dir = path.resolve(process.env.EVIDENCE_DIR);
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (!fs.lstatSync(dir).isDirectory() || path.relative(dir, fs.realpathSync(dir)) !== '') {
    throw new Error('invalid evidence directory');
  }
  return dir;
}

function readReceipt() {
  const file = path.join(evidenceDir(), 'receipt.json');
  const meta = fs.lstatSync(file);
  if (!meta.isFile() || meta.nlink !== 1 || meta.size > MAX_RECEIPT_BYTES) throw new Error('invalid step receipt');
  const data = JSON.parse(fs.readFileSync(file, 'utf8'));
  const wanted = baseReceipt(envInputs());
  for (const key of ['schema', 'commit', 'control_sha', 'platform', 'run', 'attempt', 'spec_sha', 'provider_run_id', 'provider_run_attempt']) {
    if (data?.[key] !== wanted[key]) throw new Error('wrong step receipt');
  }
  if (data.checked_commit !== wanted.commit || data.outputs?.length !== 0 || data.smoke_tests?.length !== 0 ||
      !Array.isArray(data.failures) || data.failures.length > 16 || data.failures.some(f => f.log_tail)) {
    throw new Error('inconsistent step receipt');
  }
  return data;
}

function writeReceipt(receipt, dir = evidenceDir()) {
  const target = path.join(dir, 'receipt.json');
  const tmp = `${target}.${process.pid}.tmp`;
  const body = `${JSON.stringify(receipt, null, 2)}\n`;
  if (Buffer.byteLength(body) > MAX_RECEIPT_BYTES) throw new Error('receipt exceeds the fixed size limit');
  fs.writeFileSync(tmp, body, { mode: 0o600, flag: 'wx' });
  fs.renameSync(tmp, target);
}

export function waitForCommand(launch) {
  return new Promise((resolve) => {
    try {
      const child = launch();
      let error = null;
      // A spawn error also emits close. Keep the log handle open until the
      // child's stdio is closed; an error event alone is not a terminal exit.
      child.once('error', (cause) => { error = cause; });
      child.once('close', (code) => resolve({
        error, status: !error && Number.isInteger(code) && code >= 0 ? code : null,
      }));
    } catch (error) {
      resolve({ error, status: null });
    }
  });
}

async function run(program, args, cwd, label, receipt, action) {
  const started = Date.now();
  // Send output to a private file rather than buffering an entire suite.
  const file = path.join(process.env.RUNNER_TEMP, `compute-${process.pid}-${label}.log`);
  const fd = fs.openSync(file, 'wx+', 0o600);
  let result, scanOutput = '', inspectionComplete = false;
  const sampler = createResourceSampler(() => readResourceObservation(cwd));
  sampler.sample();
  const timer = setInterval(() => sampler.sample(), RESOURCE_SAMPLE_PERIOD_MS);
  try {
    result = await waitForCommand(() => spawn(program, args, {
      cwd, env: verificationCommandEnvironment(process.env, action),
      stdio: ['ignore', fd, fd], windowsHide: true, shell: program.endsWith('.cmd'),
    }));
    sampler.sample();
    const size = fs.fstatSync(fd).size;
    const scanBytes = !result.error && Number.isInteger(result.status) && result.status !== 0
      && size <= MAX_FAILURE_SCAN_BYTES ? Buffer.alloc(size) : null;
    if (scanBytes) {
      let offset = 0;
      while (offset < scanBytes.length) {
        const count = fs.readSync(fd, scanBytes, offset, scanBytes.length - offset, offset);
        if (count <= 0) break;
        offset += count;
      }
      inspectionComplete = offset === scanBytes.length && fs.fstatSync(fd).size === size;
      if (inspectionComplete) scanOutput = scanBytes.toString('utf8');
    }
  } catch (error) {
    result ??= { error, status: null };
    inspectionComplete = false;
  } finally {
    clearInterval(timer);
    fs.closeSync(fd);
    fs.unlinkSync(file);
  }
  if (!receipt.resource_samples || typeof receipt.resource_samples !== 'object' || Array.isArray(receipt.resource_samples)) {
    receipt.resource_samples = {};
  }
  receipt.resource_samples[label] = sampler.finish();
  const elapsed = Date.now() - started;
  receipt.step_times_ms[label] = elapsed;
  const status = !result.error && result.status === 0 ? 'passed' : 'failed';
  console.log(`${label}: ${status} (${elapsed} ms)`);
  if (status !== 'passed') {
    receipt.failures.push({
      step: label, exit_code: result.status,
      error: safeFailureReason({ error: result.error, output: scanOutput, inspectionComplete }),
      log_tail: '',
    });
  }
  return { status, elapsed };
}

function candidateDir(input) {
  const dir = path.resolve(process.env.CANDIDATE_DIR ?? 'candidate');
  const actual = gitHead(dir);
  if (actual !== input.commit) throw new Error(`candidate SHA mismatch: expected ${input.commit}, observed ${actual}`);
  return dir;
}

function cargoFiles(dir, platform) {
  const ext = platform === 'windows-x64' ? '.exe' : '';
  return BINARIES.map((name) => ({ name: `${name}${ext}`, path: name === 'aether-worktrees'
    ? path.join(dir, 'crates', 'aether-worktrees', 'target', 'release', `${name}${ext}`)
    : path.join(dir, 'src-tauri', 'target', 'release', `${name}${ext}`) }));
}

// Generate the published directory only after all candidate probes have ended.
// The allowlist, not a candidate's working directory, controls file selection.
export function stageUpload(parent, source, platform, receipt) {
  const dir = fs.mkdtempSync(path.join(parent, 'aether-compute-upload-'));
  const products = cargoFiles(source, platform);
  const allowed = new Set(products.map(item => item.name));
  const seen = new Set();
  receipt.outputs = receipt.outputs.filter(item => {
    if (!allowed.has(item.name) || seen.has(item.name)) {
      receipt.failures.push({ step: 'artifact_output', error: 'invalid product identity' });
      return false;
    }
    seen.add(item.name);
    return true;
  });
  const observed = [];
  let total = 0;
  for (const { name } of products) {
    const expected = receipt.outputs.find(item => item.name === name);
    if (!expected || outputBudgetDecision(total, expected.bytes) !== 'keep') continue;
    const file = path.join(source, name);
    const copy = path.join(dir, name);
    try {
      const meta = fs.lstatSync(file);
      if (!meta.isFile() || meta.nlink !== 1 || meta.size !== expected.bytes ||
          path.relative(file, fs.realpathSync(file)) !== '') continue;
      fs.copyFileSync(file, copy, fs.constants.COPYFILE_EXCL);
      if (fs.lstatSync(copy).size !== expected.bytes) continue;
      observed.push(summarizeFile(copy, name));
      total += expected.bytes;
    } catch { /* Keep other products; reconciliation records the omission. */ }
  }
  for (const name of reconcileOutputs(receipt, observed)) {
    fs.rmSync(path.join(dir, name), { force: true });
  }
  if (platform === 'linux-x64' && receipt.versions?.glibc_max
      && (receipt.outputs.length !== BINARIES.length || !BINARIES.every((name) => receipt.outputs.some((item) => item.name === name)))) {
    delete receipt.versions.glibc_max;
  }
  writeReceipt(receipt, dir);
  return dir;
}

function publishEvidence(receipt) {
  const dir = stageUpload(process.env.RUNNER_TEMP, evidenceDir(), process.env.PLATFORM_ID, receipt);
  const bundle = path.basename(dir);
  if (!/^aether-compute-upload-[a-zA-Z0-9]{6}$/.test(bundle)) throw new Error('invalid upload directory');
  emitOutputs({ bundle });
}

function runtimeSmokeMarker(dir, commit) {
  const result = spawnSync('git', ['--no-pager', 'show', '--no-ext-diff', '--no-textconv', `${commit}:.aether/compute-smoke-v1`], {
    cwd: dir, encoding: 'utf8', maxBuffer: 1024, windowsHide: true,
    env: verifyEnvironment(process.env),
  });
  return result.status === 0 && markerEnablesRuntimeSmoke(result.stdout);
}

function clearProductBinaries(dir, platform) {
  for (const item of cargoFiles(dir, platform)) {
    try {
      const dirName = path.dirname(item.path);
      if (path.relative(dirName, fs.realpathSync(dirName)) !== '') throw new Error('linked release directory');
      const existing = fs.lstatSync(item.path);
      if (!existing.isFile() && !existing.isSymbolicLink()) throw new Error('non-file release path');
      fs.unlinkSync(item.path);
    } catch (error) {
      if (error?.code !== 'ENOENT') throw error;
    }
  }
}

function smokeCopiedBinary(file, name, copiedDigest) {
  const expected = expectedSmokeLine(name);
  const result = spawnSync(file, ['--compute-smoke'], {
    ...smokeExecutionOptions(file, evidenceDir()),
  });
  let after;
  try {
    const meta = fs.lstatSync(file);
    after = meta.isFile() && meta.size <= MAX_SINGLE_OUTPUT_BYTES ? summarizeFile(file, name) : null;
  } catch { after = null; }
  const unchanged = after?.sha256 === copiedDigest;
  return { passed: unchanged && smokeOutputPassed(result, expected), unchanged, result, after };
}

function verifyCandidate(input) {
  const dir = candidateDir(input);
  if (process.env.CONTROL_SHA && process.env.CONTROL_SHA.toLowerCase() !== input.control) throw new Error('control SHA does not match workflow control');
  return dir;
}

async function main(action) {
  if (action === 'prepare') {
    const input = envInputs();
    const control = process.env.CONTROL_SHA?.toLowerCase();
    if (!SHA.test(control ?? '') || (input.control && input.control !== control)) throw new Error('control must be the full workflow SHA');
    emitOutputs({ commit: input.commit, run: input.run, attempt: input.attempt, spec_sha: input.specSha, control });
    return;
  }
  const input = envInputs();
  if (!['windows-x64', 'linux-x64'].includes(process.env.PLATFORM_ID)) throw new Error('platform identity is unavailable');
  const candidate = verifyCandidate(input);
  const receipt = action === 'setup' ? baseReceipt(input) : readReceipt();
  // verifyCandidate already matched HEAD against the requested SHA. Keep that
  // observation even when the checkout is dirty and setup must fail.
  if (action === 'setup') receipt.checked_commit = input.commit;
  if (!sourceStateGuard(receipt, candidate, input.commit, action)) return;
  if (action === 'setup') {
    const versions = observedImage(process.env);
    for (const [name, program, args] of [['node', process.execPath, ['--version']], ['npm', process.platform === 'win32' ? 'npm.cmd' : 'npm', ['--version']], ['rustc', 'rustc', ['--version']], ['cargo', 'cargo', ['--version']]]) {
      const result = spawnSync(program, args, { encoding: 'utf8', maxBuffer: 4096, windowsHide: true, shell: program.endsWith('.cmd'), env: verifyEnvironment(process.env) });
      const value = result.status === 0 ? result.stdout.trim() : '';
      versions[name] = value.length <= 120 && /^[A-Za-z0-9 .()+_-]*$/.test(value) ? value : 'unavailable';
    }
    receipt.versions = versions;
    const done = await run(process.platform === 'win32' ? 'npm.cmd' : 'npm', ['ci', '--ignore-scripts'], candidate, 'dependencies', receipt, 'setup');
    if (!sourceStateGuard(receipt, candidate, input.commit, 'setup')) return;
    receipt.dependencies = done.status;
    writeReceipt(receipt);
    if (done.status !== 'passed') process.exitCode = 1;
    return;
  }
  if (action === 'suite') {
    const file = freshSuiteReport(candidate);
    const done = await run(process.execPath, ['scripts/verify.mjs', 'full'], candidate, 'full_suite', receipt, 'suite');
    if (!sourceStateGuard(receipt, candidate, input.commit, 'suite')) return;
    let report;
    try {
      const info = fs.lstatSync(file);
      if (info.isFile() && info.nlink === 1 && info.size <= 512 * 1024) report = JSON.parse(fs.readFileSync(file, 'utf8'));
    } catch { /* Missing evidence is not a passing suite. */ }
    const suite = suiteEvidence(input.commit, report, done.status);
    const { test_scope: testScope, ...suiteResult } = suite;
    Object.assign(receipt.suite, suiteResult);
    if (testScope === 'crate-v1') receipt.versions.test_scope = testScope;
    if (receipt.suite.status !== 'passed' && done.status === 'passed') {
      receipt.failures.push({ step: 'full_suite', error: 'missing or inconsistent full verification report' });
    }
    writeReceipt(receipt);
    if (receipt.suite.status !== 'passed') process.exitCode = 1;
    return;
  }
  if (action === 'build') {
    clearProductBinaries(candidate, process.env.PLATFORM_ID);
    receipt.build.status = 'failed';
    writeReceipt(receipt);
    const done = await run(process.execPath, ['scripts/verify.mjs', 'release'], candidate, 'release_build', receipt, 'build');
    if (!sourceStateGuard(receipt, candidate, input.commit, 'build')) return;
    receipt.build.status = done.status;
    writeReceipt(receipt);
    if (done.status !== 'passed') process.exitCode = 1;
    return;
  }
  if (action === 'collect') {
    // Never turn names from an earlier step's receipt into filesystem operations.
    receipt.outputs = [];
    receipt.smoke_tests = [];
    if (receipt.build.status === 'not_run') {
      receipt.failures.push({ step: 'collect', error: 'no build was attempted' });
      publishEvidence(receipt);
      process.exitCode = 1;
      return;
    }
    const runtimeSmoke = runtimeSmokeMarker(candidate, input.commit);
    if (receipt.versions && typeof receipt.versions === 'object') delete receipt.versions.glibc_max;
    let totalBytes = 0;
    const checkedGlibc = [];
    for (const item of cargoFiles(candidate, process.env.PLATFORM_ID)) {
      let meta;
      try { meta = fs.lstatSync(item.path); } catch {
        receipt.failures.push({ step: 'artifact_output', binary: item.name, exit_code: null, error: 'missing_output', log_tail: '' });
        continue;
      }
      if (!meta.isFile()) {
        receipt.failures.push({ step: 'artifact_output', binary: item.name, exit_code: null, error: meta.isSymbolicLink() ? 'linked_output' : 'non_regular_output', log_tail: '' });
        continue;
      }
      let realPath;
      try { realPath = fs.realpathSync(item.path); } catch {
        receipt.failures.push({ step: 'artifact_output', binary: item.name, exit_code: null, error: 'unavailable_output', log_tail: '' });
        continue;
      }
      if (path.relative(item.path, realPath) !== '') {
        receipt.failures.push({ step: 'artifact_output', binary: item.name, exit_code: null, error: 'linked_output', log_tail: '' });
        continue;
      }
      const decision = outputBudgetDecision(totalBytes, meta.size);
      if (decision !== 'keep') {
        receipt.failures.push({ step: decision === 'artifact_limit' ? 'artifact_limit' : 'artifact_output', binary: item.name, exit_code: null, error: decision === 'artifact_limit' ? 'combined output budget exceeded' : `${decision}_output`, log_tail: '' });
        continue;
      }
      const target = path.join(evidenceDir(), item.name);
      try {
        const digest = summarizeFile(item.path, item.name);
        fs.copyFileSync(item.path, target, fs.constants.COPYFILE_EXCL);
        const copied = summarizeFile(target, item.name);
        const copiedDecision = outputBudgetDecision(totalBytes, copied.bytes);
        if (digest.sha256 !== copied.sha256 || copied.bytes !== digest.bytes || copiedDecision !== 'keep') {
          fs.rmSync(target, { force: true });
          receipt.failures.push({
            step: copiedDecision === 'artifact_limit' ? 'artifact_limit' : 'artifact_copy', binary: item.name, exit_code: null,
            error: copiedDecision === 'artifact_limit' ? 'combined output budget exceeded' : 'digest or size changed while copying', log_tail: '',
          });
          continue;
        }
        receipt.outputs.push(copied);
        const preflight = inspectProduct(target, process.env.PLATFORM_ID);
        if (!preflight.imageValid) {
          receipt.failures.push({ step: 'binary_format', binary: item.name, exit_code: null, error: preflight.error, log_tail: '' });
        } else if (preflight.abi?.status === 'passed') checkedGlibc.push(preflight.abi.maximum);
        else if (preflight.abi) {
          receipt.failures.push({ step: 'glibc_abi', binary: item.name, exit_code: null, error: preflight.error, log_tail: '' });
        }
        let status = preflight.eligible ? 'passed' : 'not_available';
        let boundDigest = digest.sha256;
        if (preflight.eligible && runtimeSmoke) {
          const probe = smokeCopiedBinary(target, item.name, copied.sha256);
          status = probe.passed ? 'passed' : 'failed';
          if (!probe.unchanged) {
            fs.rmSync(target, { force: true });
            receipt.outputs = receipt.outputs.filter((output) => output.name !== item.name);
            boundDigest = null;
            receipt.failures.push({ step: 'smoke_digest', binary: item.name, exit_code: probe.result.status, error: 'binary changed during smoke execution', log_tail: '' });
          } else if (!probe.passed) {
            receipt.failures.push({ step: 'compute_smoke', binary: item.name, exit_code: probe.result.status,
              error: probe.result.error ? safeFailureReason({ error: probe.result.error }) : 'unexpected smoke output or exit status', log_tail: '' });
          }
        }
        if (boundDigest) {
          totalBytes += copied.bytes;
          receipt.smoke_tests.push({ name: item.name, command: runtimeSmoke ? '--compute-smoke' : 'inspect-executable-header', status, sha256: boundDigest });
        }
      } catch {
        fs.rmSync(target, { force: true });
        receipt.outputs = receipt.outputs.filter((output) => output.name !== item.name);
        receipt.smoke_tests = receipt.smoke_tests.filter((smoke) => smoke.name !== item.name);
        receipt.failures.push({ step: 'artifact_output', binary: item.name, exit_code: null, error: 'unavailable_output', log_tail: '' });
      }
    }
    if (!sourceStateGuard(receipt, candidate, input.commit, 'collect')) return;
    receipt.versions = receipt.versions && typeof receipt.versions === 'object' && !Array.isArray(receipt.versions)
      ? receipt.versions : {};
    const glibcMaximum = combinedGlibcMaximum(process.env.PLATFORM_ID, receipt.outputs.map((item) => item.name), checkedGlibc);
    if (glibcMaximum !== null) receipt.versions.glibc_max = glibcMaximum;
    publishEvidence(receipt);
    if (receipt.failures.length || receipt.smoke_tests.length !== BINARIES.length || receipt.smoke_tests.some((item) => item.status !== 'passed')) process.exitCode = 1;
    return;
  }
  throw new Error('usage: runner.mjs prepare|setup|suite|build|collect');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { await main(process.argv[2]); }
  catch (error) {
    try {
      const receipt = readReceipt();
      const action = process.argv[2] || 'dispatch';
      if (action === 'suite') receipt.suite.status = 'failed';
      if (action === 'setup') receipt.dependencies = 'failed';
      receipt.failures.push({ step: action, exit_code: 1, error: safeFailureReason({ error }), log_tail: '' });
      if (action === 'collect') publishEvidence(receipt);
      else writeReceipt(receipt);
    } catch { /* early dispatch validation has no platform evidence directory */ }
    console.error('Compute runner action failed; inspect the bounded receipt status.');
    process.exitCode = 1;
  }
}
