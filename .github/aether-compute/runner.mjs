import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const SHA = /^[0-9a-f]{40}$/i;
const RUN = /^[0-9a-f]{32}$/;
const DIGEST = /^[0-9a-f]{64}$/;
const ATTEMPT = /^[1-9][0-9]*$/;
const BINARIES = ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline', 'aether-worktrees'];
const MAX_LOG = 12_000;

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

export function isExecutableImage(bytes, platform) {
  if (platform === 'linux-x64') return bytes.length >= 4 && bytes[0] === 0x7f && bytes.toString('ascii', 1, 4) === 'ELF';
  if (platform !== 'windows-x64' || bytes.length < 64 || bytes[0] !== 0x4d || bytes[1] !== 0x5a) return false;
  const pe = bytes.readUInt32LE(0x3c);
  return pe >= 64 && pe + 4 <= bytes.length && bytes.toString('ascii', pe, pe + 4) === 'PE\0\0';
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
  const result = spawnSync('git', ['rev-parse', '--verify', 'HEAD^{commit}'], { cwd: dir, encoding: 'utf8', maxBuffer: 4096 });
  if (result.status !== 0) throw new Error(`cannot resolve candidate HEAD: ${(result.stderr || '').slice(-1000)}`);
  return result.stdout.trim().toLowerCase();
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

// Use the exact checkout's full-suite report, not a log substring or a previous branch.
export function suiteEvidence(commit, report, observed) {
  if (report?.commit !== commit || report.level !== 'full' || report.completeRun !== true || report.dirty !== false
      || report.failedTestsComplete !== true || !Array.isArray(report.failedTests)
      || !report.failedTests.every(name => typeof name === 'string' && name.length <= 512)
      || report.failedTests.length > 512) return { status: 'failed', failed_tests: null };
  const passed = observed === 'passed' && report.passed === true && report.failedTests.length === 0;
  return { status: passed ? 'passed' : 'failed', failed_tests: report.failedTests.length ? report.failedTests : (passed ? [] : null) };
}

// Keep resource classification deterministic and bounded; raw process errors
// and arbitrary log text remain diagnostic-only and never become a label.
export function classifyRunFailure({ error, output = '' } = {}) {
  const message = `${error?.code ?? ''} ${error?.message ?? ''} ${output}`.toLowerCase();
  if (error?.code === 'ETIMEDOUT' || /timed? out|timeout|time limit/.test(message)) return 'timeout';
  if (error?.code === 'ENOSPC' || /no space left on device|disk full|not enough space/.test(message)) return 'disk';
  if (error?.code === 'ENOMEM' || /out of memory|cannot allocate memory|memory exhausted/.test(message)) return 'memory';
  return null;
}

export function verifyEnvironment(env) {
  return Object.fromEntries(Object.entries(env).filter(([key]) => key.toUpperCase() !== 'AETHER_ONLY_TESTS'));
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
    smoke_tests: [], outputs: [], failures: [], versions: {}, step_times_ms: {}, provider_run_id: process.env.PROVIDER_RUN_ID,
    provider_run_attempt: process.env.GITHUB_RUN_ATTEMPT, checked_commit: null, base_failed_tests: null,
  };
}

function evidenceDir() {
  if (!process.env.EVIDENCE_DIR) throw new Error('EVIDENCE_DIR is unavailable');
  fs.mkdirSync(process.env.EVIDENCE_DIR, { recursive: true });
  return process.env.EVIDENCE_DIR;
}

function readReceipt() {
  const file = path.join(evidenceDir(), 'receipt.json');
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch { return baseReceipt(envInputs()); }
}

function writeReceipt(receipt) {
  const target = path.join(evidenceDir(), 'receipt.json');
  const tmp = `${target}.${process.pid}.tmp`;
  fs.writeFileSync(tmp, `${JSON.stringify(receipt, null, 2)}\n`, { mode: 0o600 });
  fs.renameSync(tmp, target);
}

function run(program, args, cwd, label, receipt, env = process.env) {
  const started = Date.now();
  // A large suite must not hit spawnSync's pipe ceiling. Never replay arbitrary workflow commands.
  const file = path.join(process.env.RUNNER_TEMP, `compute-${process.pid}-${label}.log`);
  const fd = fs.openSync(file, 'wx+', 0o600);
  let result, output;
  try {
    result = spawnSync(program, args, { cwd, env, stdio: ['ignore', fd, fd], windowsHide: true, shell: program.endsWith('.cmd') });
    const size = fs.fstatSync(fd).size;
    const tail = Buffer.alloc(Math.min(size, MAX_LOG));
    fs.readSync(fd, tail, 0, tail.length, size - tail.length);
    output = tail.toString('utf8').replace(/\b(?:gh[pousr]_|github_pat_|sk-)[A-Za-z0-9_-]{10,}/g, '[redacted]')
      .replace(/(authorization:|password=|token=)[^\r\n]+/gi, '$1 [redacted]');
  } finally {
    fs.closeSync(fd);
    fs.unlinkSync(file);
  }
  const elapsed = Date.now() - started;
  receipt.step_times_ms[label] = elapsed;
  const status = result.status === 0 ? 'passed' : 'failed';
  console.log(`${label}: ${status} (${elapsed} ms)`);
  if (result.error || result.status !== 0) {
    const resource = classifyRunFailure({ error: result.error, output });
    receipt.failures.push({
      step: label, exit_code: result.status,
      error: resource === 'timeout' ? 'timed out'
        : resource === 'disk' ? 'no space left on device'
          : resource === 'memory' ? 'out of memory' : null,
      log_tail: output.slice(-MAX_LOG),
    });
  }
  return { status, elapsed, output };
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

function runtimeSmokeMarker(dir, commit) {
  const result = spawnSync('git', ['--no-pager', 'show', '--no-ext-diff', '--no-textconv', `${commit}:.aether/compute-smoke-v1`], {
    cwd: dir, encoding: 'utf8', maxBuffer: 1024, windowsHide: true,
    env: { ...process.env, GIT_PAGER: 'cat', GIT_CONFIG_NOSYSTEM: '1' },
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
    after = meta.isFile() && meta.size <= 128 * 1024 * 1024 ? summarizeFile(file, name) : null;
  } catch { after = null; }
  const unchanged = after?.sha256 === copiedDigest;
  return { passed: unchanged && smokeOutputPassed(result, expected), unchanged, result, after };
}

function verifyCandidate(input) {
  const dir = candidateDir(input);
  if (process.env.CONTROL_SHA && process.env.CONTROL_SHA.toLowerCase() !== input.control) throw new Error('control SHA does not match workflow control');
  return dir;
}

function main(action) {
  if (action === 'prepare') {
    const input = envInputs();
    const control = process.env.CONTROL_SHA?.toLowerCase();
    if (!SHA.test(control ?? '') || (input.control && input.control !== control)) throw new Error('control must be the full workflow SHA');
    emitOutputs({ commit: input.commit, run: input.run, attempt: input.attempt, spec_sha: input.specSha, control });
    return;
  }
  const input = envInputs();
  const candidate = verifyCandidate(input);
  const receipt = readReceipt();
  if (action === 'setup') {
    receipt.checked_commit = gitHead(candidate);
    const versions = observedImage(process.env);
    for (const [name, program, args] of [['node', process.execPath, ['--version']], ['npm', process.platform === 'win32' ? 'npm.cmd' : 'npm', ['--version']], ['rustc', 'rustc', ['--version']], ['cargo', 'cargo', ['--version']]]) {
      const result = spawnSync(program, args, { encoding: 'utf8', maxBuffer: 4096, windowsHide: true, shell: program.endsWith('.cmd') });
      versions[name] = result.status === 0 ? result.stdout.trim() : `unavailable (${result.error?.message ?? result.status})`;
    }
    receipt.versions = versions;
    const done = run(process.platform === 'win32' ? 'npm.cmd' : 'npm', ['ci', '--ignore-scripts'], candidate, 'dependencies', receipt);
    receipt.dependencies = done.status;
    writeReceipt(receipt);
    if (done.status !== 'passed') process.exitCode = 1;
    return;
  }
  if (action === 'suite') {
    const done = run(process.execPath, ['scripts/verify.mjs', 'full'], candidate, 'full_suite', receipt, verifyEnvironment(process.env));
    let report;
    try {
      const file = path.join(candidate, '.git', 'aether-last-verify.json');
      const info = fs.lstatSync(file);
      if (info.isFile() && info.size <= 512 * 1024) report = JSON.parse(fs.readFileSync(file, 'utf8'));
    } catch { /* Missing evidence is not a passing suite. */ }
    Object.assign(receipt.suite, suiteEvidence(input.commit, report, done.status));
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
    const done = run(process.execPath, ['scripts/verify.mjs', 'release'], candidate, 'release_build', receipt);
    receipt.build.status = done.status;
    writeReceipt(receipt);
    if (done.status !== 'passed') process.exitCode = 1;
    return;
  }
  if (action === 'collect') {
    if (receipt.build.status === 'not_run') throw new Error('no build was attempted');
    const runtimeSmoke = runtimeSmokeMarker(candidate, input.commit);
    for (const item of cargoFiles(candidate, process.env.PLATFORM_ID)) {
      let regular = false;
      try { regular = fs.lstatSync(item.path).isFile(); } catch { regular = false; }
      if (!regular) {
        receipt.failures.push({ step: 'missing_output', binary: item.name, exit_code: null, error: 'release binary was not produced', log_tail: '' });
        continue;
      }
      if (path.relative(item.path, fs.realpathSync(item.path)) !== '' || fs.statSync(item.path).size > 128 * 1024 * 1024) {
        throw new Error('unexpected linked or oversized output: ' + item.name);
      }
      const digest = summarizeFile(item.path, item.name);
      const target = path.join(evidenceDir(), item.name);
      fs.copyFileSync(item.path, target, fs.constants.COPYFILE_EXCL);
      const copied = summarizeFile(target, item.name);
      if (digest.sha256 !== copied.sha256) {
        fs.unlinkSync(target);
        receipt.failures.push({ step: 'artifact_copy', binary: item.name, exit_code: null, error: 'digest changed while copying', log_tail: '' });
        continue;
      }
      receipt.outputs.push(copied);
      let status = 'failed';
      let boundDigest = digest.sha256;
      if (runtimeSmoke) {
        const probe = smokeCopiedBinary(target, item.name, copied.sha256);
        status = probe.passed ? 'passed' : 'failed';
        if (!probe.unchanged) {
          fs.rmSync(target, { force: true });
          receipt.outputs = receipt.outputs.filter((output) => output.name !== item.name);
          boundDigest = null;
          receipt.failures.push({ step: 'smoke_digest', binary: item.name, exit_code: probe.result.status, error: 'binary changed during smoke execution', log_tail: '' });
        } else if (!probe.passed) {
          receipt.failures.push({ step: 'compute_smoke', binary: item.name, exit_code: probe.result.status, error: probe.result.error?.message ?? 'unexpected smoke output or exit status', log_tail: String(probe.result.stdout ?? '').slice(0, MAX_LOG) });
        }
      } else {
        const validImage = isExecutableImage(fs.readFileSync(target), process.env.PLATFORM_ID);
        status = validImage ? 'passed' : 'failed';
        if (!validImage) receipt.failures.push({ step: 'binary_format', binary: item.name, exit_code: null, error: 'output is not a valid platform executable image', log_tail: '' });
      }
      if (boundDigest) receipt.smoke_tests.push({ name: item.name, command: runtimeSmoke ? '--compute-smoke' : 'inspect-executable-header', status, sha256: boundDigest });
    }
    writeReceipt(receipt);
    if (receipt.smoke_tests.length !== 5 || receipt.smoke_tests.some((item) => item.status !== 'passed')) process.exitCode = 1;
    return;
  }
  throw new Error('usage: runner.mjs prepare|setup|suite|build|collect');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(process.argv[2]); }
  catch (error) {
    try {
      const receipt = readReceipt();
      const action = process.argv[2] || 'dispatch';
      if (action === 'suite') receipt.suite.status = 'failed';
      if (action === 'setup') receipt.dependencies = 'failed';
      if (action === 'collect') {
        receipt.failures.push({ step: action, exit_code: 1, error: 'collection did not complete; no additional binaries were certified', log_tail: '' });
      }
      receipt.failures.push({ step: action, exit_code: 1, error: String(error?.message ?? error).slice(0, MAX_LOG), log_tail: '' });
      writeReceipt(receipt);
    } catch { /* early dispatch validation has no platform evidence directory */ }
    console.error(String(error?.message ?? error));
    process.exitCode = 1;
  }
}
