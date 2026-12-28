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
      || !Array.isArray(report.failedTests) || !report.failedTests.every(name => typeof name === 'string' && name.length <= 512)
      || report.failedTests.length > 512) return { status: 'failed', failed_tests: null };
  const passed = observed === 'passed' && report.passed === true && report.failedTests.length === 0;
  return { status: passed ? 'passed' : 'failed', failed_tests: passed || report.failedTests.length ? report.failedTests : null };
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

function run(program, args, cwd, label, receipt) {
  const started = Date.now();
  // A large suite must not hit spawnSync's pipe ceiling. Never replay arbitrary workflow commands.
  const file = path.join(process.env.RUNNER_TEMP, `compute-${process.pid}-${label}.log`);
  const fd = fs.openSync(file, 'wx+', 0o600);
  let result, output;
  try {
    result = spawnSync(program, args, { cwd, stdio: ['ignore', fd, fd], windowsHide: true, shell: program.endsWith('.cmd') });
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
    receipt.failures.push({ step: label, exit_code: result.status, error: result.error?.message ?? null, log_tail: output.slice(-MAX_LOG) });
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
    const versions = {};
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
    const done = run(process.execPath, ['scripts/verify.mjs', 'full'], candidate, 'full_suite', receipt);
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
    const done = run(process.execPath, ['scripts/verify.mjs', 'release'], candidate, 'release_build', receipt);
    receipt.build.status = done.status;
    writeReceipt(receipt);
    if (done.status !== 'passed') process.exitCode = 1;
    return;
  }
  if (action === 'collect') {
    if (receipt.build.status === 'not_run') throw new Error('no build was attempted');
    for (const item of cargoFiles(candidate, process.env.PLATFORM_ID)) {
      let regular = false;
      try { regular = fs.lstatSync(item.path).isFile(); } catch { regular = false; }
      if (!regular) {
        receipt.smoke_tests.push({ name: item.name, command: 'inspect-executable-header', status: 'not_available', sha256: null });
        receipt.failures.push({ step: 'missing_output', binary: item.name, exit_code: null, error: 'release binary was not produced', log_tail: '' });
        continue;
      }
      if (fs.realpathSync(item.path) !== path.resolve(item.path) || fs.statSync(item.path).size > 128 * 1024 * 1024) {
        throw new Error('unexpected linked or oversized output: ' + item.name);
      }
      const digest = summarizeFile(item.path, item.name);
      const target = path.join(evidenceDir(), item.name);
      fs.copyFileSync(item.path, target);
      const copied = summarizeFile(target, item.name);
      if (digest.sha256 !== copied.sha256) {
        receipt.failures.push({ step: 'artifact_copy', binary: item.name, exit_code: null, error: 'digest changed while copying', log_tail: '' });
        continue;
      }
      receipt.outputs.push(copied);
      const validImage = isExecutableImage(fs.readFileSync(item.path), process.env.PLATFORM_ID);
      const status = validImage ? 'passed' : 'failed';
      receipt.smoke_tests.push({ name: item.name, command: 'inspect-executable-header', status, sha256: digest.sha256 });
      if (!validImage) receipt.failures.push({ step: 'binary_format', binary: item.name, exit_code: null, error: 'output is not a valid platform executable image', log_tail: '' });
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
      if (action === 'build') receipt.build.status = 'failed';
      if (action === 'setup') receipt.dependencies = 'failed';
      if (action === 'collect') {
        const ext = process.env.PLATFORM_ID === 'windows-x64' ? '.exe' : '';
        for (const name of BINARIES.map((bin) => `${bin}${ext}`)) {
          if (!receipt.smoke_tests.some((item) => item.name === name)) receipt.smoke_tests.push({ name, command: 'inspect-executable-header', status: 'not_available', sha256: null });
        }
      }
      receipt.failures.push({ step: action, exit_code: 1, error: String(error?.message ?? error).slice(0, MAX_LOG), log_tail: '' });
      writeReceipt(receipt);
    } catch { /* early dispatch validation has no platform evidence directory */ }
    console.error(String(error?.message ?? error));
    process.exitCode = 1;
  }
}
