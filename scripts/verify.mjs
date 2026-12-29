#!/usr/bin/env node
// The checks of this repository, in one place, with the environment they need:
//
//   node scripts/verify.mjs quick   type-checks the Rust crates and their tests and runs the standalone script tests
//   node scripts/verify.mjs full    what CI runs: the Rust suites, then `npm test` (the script tests)
//   node scripts/verify.mjs build   compiles both Rust crates (development profile)
//   node scripts/verify.mjs release compiles the five optimised binaries, also while Aether runs from one of them;
//                                   it is the build step of this repository (`.aether/project.json`)
//
// Extra arguments after `--` go to the Rust test run of the main crate, to run only what a change touches:
//   node scripts/verify.mjs full -- --lib aether::dispatch
//
// The Rust suite builds git repositories under the temp directory and refuses one under AppData or inside another
// repository, so a plain `cargo test` fails dozens of tests on Windows. This points TEMP at a folder next to the
// checkout. `aether-worktrees verify` runs this script (`.aether/project.json`).
import { spawn, spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import { StringDecoder } from 'node:string_decoder';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { withBuildAdmission } from './build-admission.mjs';
import { computeFailureReport } from './compute-failure-report.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const [level, ...rest] = process.argv.slice(2);
const split = rest.indexOf('--');
const extra = split === -1 ? [] : rest.slice(split + 1);

export const SEMAPHORE_DIR_ENV = 'AETHER_BUILD_SEMAPHORE_DIR';
export const SEMAPHORE_SLOTS_ENV = 'AETHER_BUILD_SLOTS';
export const SEMAPHORE_HELD_ENV = 'AETHER_BUILD_SEMAPHORE_HELD';

const RELEASE_BINS = ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline'];
const DEFAULT_SLOTS = 1;
const DEFAULT_POLL_MS = 150;
const DEFAULT_REMINDER_MS = 10_000;
const DEFAULT_CORRUPT_GRACE_MS = 5_000;
const sleepBuffer = new Int32Array(new SharedArrayBuffer(4));

function sleepSync(ms) {
  if (ms > 0) Atomics.wait(sleepBuffer, 0, 0, ms);
}

// Each step: program, arguments, and the folder it runs in. The main crate runs from `src-tauri` so cargo reads
// `src-tauri/.cargo/config.toml` (the fast linker); cargo finds its config from the current folder, not the manifest.
export function steps(level, extra = [], computeChecks = false) {
  const worktrees = ['cargo', ['test', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'];
  const npmTest = [process.platform === 'win32' ? 'npm.cmd' : 'npm', ['test'], '.'];
  // `npm test` is what CI runs; quick runs the same script tests directly with node.
  const scripts = ['node', ['--test', '.github/aether-cloud/runner.test.mjs', '.github/aether-compute/runner.test.mjs', 'scripts/aether-profile-extension.test.cjs', 'scripts/verify.test.mjs', 'scripts/aether-compare.test.mjs', 'scripts/capture-fixtures.test.mjs', 'scripts/live-browser.test.cjs', 'scripts/npm-wrapper.test.mjs', 'scripts/compute-node-stage.test.mjs', 'scripts/focused-verification.test.mjs'], '.'];
  const linuxNode = (action) => process.platform !== 'linux' ? [] : [
    ['cargo', [action, '--locked', '--manifest-path', 'crates/aether-node/Cargo.toml', ...(action === 'check' ? ['--all-targets'] : [])], '.'],
  ];
  const contractCheck = ['cargo', ['check', '--locked', '--manifest-path', 'crates/aether-run/Cargo.toml', '--all-targets'], '.'];
  // Quick type-checks the crates; the small crate's own suite drives git for over a minute, so it runs in full only.
  const worktreesCheck = ['cargo', ['check', '--manifest-path', 'crates/aether-worktrees/Cargo.toml', '--all-targets'], '.'];
  if (level === 'quick') return [['cargo', ['check', '--lib', '--tests'], 'src-tauri'], worktreesCheck, scripts, contractCheck, ...linuxNode('check')];
  // The desktop engine is a library of the main crate, which already type-checks it; its own suite takes seconds.
  const desktop = ['cargo', ['test', '--manifest-path', 'crates/aether-desktop/Cargo.toml'], '.'];
  const contract = ['cargo', ['test', '--locked', '--manifest-path', 'crates/aether-run/Cargo.toml'], '.'];
  if (level === 'full') {
    const plan = [['cargo', ['test', ...extra], 'src-tauri'], worktrees, desktop, contract, npmTest, ...linuxNode('test')];
    if (!computeChecks || extra.length) return plan;
    // Preserve cargo test's normal target selection, including doctests.
    return plan.map(([program, args, folder]) => {
      if (program !== 'cargo') return [program, args, folder];
      const rest = args.slice(1).filter((arg) => arg !== '--locked');
      return [program, ['test', '--locked', '--no-fail-fast', ...rest], folder];
    });
  }
  if (level === 'build') {
    return [
      ['cargo', ['build'], 'src-tauri'],
      ['cargo', ['build', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
    ];
  }
  if (level === 'release') {
    return [
      ['cargo', ['build', '--release', ...(computeChecks ? ['--locked'] : []), ...RELEASE_BINS.flatMap((bin) => ['--bin', bin])], 'src-tauri'],
      ['cargo', ['build', '--release', ...(computeChecks ? ['--locked'] : []), '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
    ];
  }
  if (level === 'release-windows') {
    const target = 'x86_64-pc-windows-gnu';
    return [
      ['cargo', ['build', '--release', '--target', target, ...(computeChecks ? ['--locked'] : []), ...RELEASE_BINS.flatMap((bin) => ['--bin', bin])], 'src-tauri'],
      ['cargo', ['build', '--release', '--target', target, ...(computeChecks ? ['--locked'] : []), '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
    ];
  }
  return null;
}

// Labels describe an exact strict step, never a slot in the current plan:
// reordering steps or adding a new crate must not rename existing failures.
const COMPUTE_TEST_MANIFESTS = new Map([
  ['crates/aether-worktrees/Cargo.toml', 'aether_worktrees'],
  ['crates/aether-desktop/Cargo.toml', 'aether_desktop'],
  ['crates/aether-run/Cargo.toml', 'aether_run'],
  ['crates/aether-node/Cargo.toml', 'aether_node'],
]);

export function computeTestScope(program, args, folder) {
  if (!Array.isArray(args) || args[0] !== 'test') return null;
  if (program === 'npm' || program === 'npm.cmd') return folder === '.' && args.length === 1 ? 'npm' : null;
  if (program !== 'cargo' || args[1] !== '--locked' || args[2] !== '--no-fail-fast') return null;
  if (folder === 'src-tauri' && args.length === 3) return 'src_tauri';
  if (folder !== '.' || args.length !== 5 || args[3] !== '--manifest-path') return null;
  return COMPUTE_TEST_MANIFESTS.get(args[4]) ?? null;
}

// The `release` folder a step writes to, asked to cargo itself so CARGO_TARGET_DIR and every config file count.
function releaseDir(args, cwd, env) {
  const manifest = args.indexOf('--manifest-path');
  const asked = spawnSync('cargo', ['metadata', '--no-deps', '--format-version', '1',
    ...(args.includes('--locked') ? ['--locked'] : []),
    ...(manifest === -1 ? [] : args.slice(manifest, manifest + 2))],
    { cwd, env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 16 * 1024 * 1024 });
  try { return path.join(JSON.parse(asked.stdout).target_directory, 'release'); } catch { return null; }
}

// Windows never lets a running .exe be overwritten or deleted, but it does let it be renamed. Each one in use in cargo's
// `release` folder (and in its `deps`, the same file under another name) is set aside and a copy takes its place: the open
// app goes on running, cargo can write, and there is a working .exe at every moment, even if the build fails. What an
// earlier build set aside is deleted once nothing runs from it. Returns the names that were in use.
export function freeRunningBinaries(release) {
  if (process.platform !== 'win32') return [];
  const inUse = [];
  for (const dir of [release, path.join(release, 'deps')]) {
    let names = [];
    try { names = fs.readdirSync(dir); } catch { continue; }
    for (const name of names) {
      const file = path.join(dir, name);
      if (/\.exe\.old-[0-9a-f-]+$/i.test(name)) {
        try { fs.unlinkSync(file); } catch {}
        continue;
      }
      if (!/\.exe$/i.test(name)) continue;
      try { fs.closeSync(fs.openSync(file, 'r+')); continue; } catch (err) { if (err?.code === 'ENOENT') continue; }
      const aside = `${file}.old-${randomUUID()}`;
      try { fs.renameSync(file, aside); } catch { continue; }
      try { fs.copyFileSync(aside, file); } catch (err) {
        fs.rmSync(file, { force: true });
        fs.renameSync(aside, file);
        throw err;
      }
      inUse.push(name);
    }
  }
  return inUse;
}

// The environment every step runs in: the temp folder below, the held build-semaphore marker (for anti-deadlock
// re-entrancy). On Windows, keep compiler caching opt-in: a persistent sccache server
// can outlive this runner's temporary directory. Explicit compiler wrappers are kept.
export function environment(base, temp, onPathFn, heldSlot, platform = process.platform) {
  const env = { ...base, TEMP: temp, TMP: temp, TMPDIR: temp };
  if (platform !== 'win32' && !env.RUSTC_WRAPPER && onPathFn('sccache')) env.RUSTC_WRAPPER = 'sccache';
  if (heldSlot) env[SEMAPHORE_HELD_ENV] = heldSlot;
  return env;
}

// Whether `program` can be started by name from this environment's PATH.
export function onPath(program, env = process.env) {
  const exts = process.platform === 'win32' ? (env.PATHEXT || '.EXE;.CMD;.BAT').split(';') : [''];
  return (env.PATH || env.Path || '').split(path.delimiter).filter(Boolean)
    .some((dir) => exts.some((ext) => fs.existsSync(path.join(dir, program + ext))));
}

function tempDirKey(checkout) {
  const base = path.basename(checkout).replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^-+|-+$/g, '');
  return base || 'checkout';
}

// A folder next to the checkout, isolated per checkout/worktree: outside AppData and outside any repository.
export function tempDir(checkout) {
  return path.join(path.dirname(checkout), '.aether-test-temp', tempDirKey(checkout));
}

const COMPUTE_TEMP_ROOT = '/tmp';
const COMPUTE_TEMP_NAME = /^[A-Za-z0-9]{6}$/;

export function usesComputeSocketTemp(computeChecks, level, platform = process.platform) {
  return computeChecks && platform === 'linux' && (level === 'full' || level === 'release');
}

// A systemd user unit can mount its own 0700 tmpfs instead of using the
// system's sticky /tmp. Match the open directory's mount, not a hidden
// mount with the same name or a folder on a larger tmpfs.
function privateComputeMount(stat) {
  if (stat.uid !== process.getuid?.() || stat.uid === 65534 || (stat.mode & 0o7777) !== 0o700) return false;
  let fd;
  try {
    fd = fs.openSync(COMPUTE_TEMP_ROOT, fs.constants.O_DIRECTORY | fs.constants.O_NOFOLLOW);
    const current = fs.fstatSync(fd);
    if (current.dev !== stat.dev || current.ino !== stat.ino) return false;
    const info = fs.readFileSync(`/proc/self/fdinfo/${fd}`, 'utf8');
    const id = /^mnt_id:\s+(\d+)$/m.exec(info)?.[1];
    if (!id) return false;
    return fs.readFileSync('/proc/self/mountinfo', 'utf8').split('\n').some(line => {
      const fields = line.split(' ');
      return fields[0] === id && fields[3] === '/' && fields[4] === COMPUTE_TEMP_ROOT
        && line.includes(' - tmpfs ');
    });
  } catch {
    return false;
  } finally {
    if (fd !== undefined) fs.closeSync(fd);
  }
}

function assertProtectedComputeTempRoot() {
  const stat = fs.lstatSync(COMPUTE_TEMP_ROOT);
  const shared = stat.uid === 0 && (stat.mode & 0o700) === 0o700
    && (stat.mode & 0o1000) !== 0 && (stat.mode & 0o002) !== 0;
  if (!stat.isDirectory() || stat.isSymbolicLink() || fs.realpathSync(COMPUTE_TEMP_ROOT) !== COMPUTE_TEMP_ROOT
      || (!shared && !privateComputeMount(stat))) {
    throw new Error('La raíz /tmp no es un directorio canónico con propietario y permisos seguros.');
  }
}

function ownedComputeTempStat(owned) {
  const basename = owned && typeof owned.path === 'string' ? path.basename(owned.path) : '';
  if (!owned || typeof owned.path !== 'string'
      || path.dirname(owned.path) !== COMPUTE_TEMP_ROOT
      || !COMPUTE_TEMP_NAME.test(basename)) return null;
  try {
    const stat = fs.lstatSync(owned.path);
    if (!stat.isDirectory() || stat.isSymbolicLink() || owned.uid !== process.getuid?.() || stat.uid !== owned.uid
        || stat.dev !== owned.dev || stat.ino !== owned.ino
        || fs.realpathSync(owned.path) !== owned.path) return null;
    return stat;
  } catch {
    return null;
  }
}

function assertPrivateComputeTempDir(owned) {
  const stat = ownedComputeTempStat(owned);
  const expectedUid = process.getuid?.();
  if (!stat || expectedUid === undefined || stat.uid !== expectedUid
      || (stat.mode & 0o700) !== 0o700 || (stat.mode & 0o077) !== 0) {
    throw new Error('La carpeta temporal Compute dejó de ser privada o fue reemplazada.');
  }
}

export function createComputeTempDir() {
  assertProtectedComputeTempRoot();
  // Keep the trailing slash: mkdtemp appends six bytes to the prefix.
  // A longer basename can overflow the Linux sun_path buffer in observer tests.
  const folder = fs.mkdtempSync(`${COMPUTE_TEMP_ROOT}/`);
  let stat;
  try {
    stat = fs.lstatSync(folder);
    const expectedUid = process.getuid?.();
    if (!stat.isDirectory() || stat.isSymbolicLink() || expectedUid === undefined
        || stat.uid !== expectedUid || (stat.mode & 0o700) !== 0o700 || (stat.mode & 0o077) !== 0
        || path.dirname(folder) !== COMPUTE_TEMP_ROOT
        || !COMPUTE_TEMP_NAME.test(path.basename(folder))
        || fs.realpathSync(folder) !== folder) {
      throw new Error('La carpeta temporal Compute no es privada o fue reemplazada.');
    }
    return { path: folder, dev: stat.dev, ino: stat.ino, uid: stat.uid };
  } catch (error) {
    if (stat && stat.uid === process.getuid?.()) {
      cleanupComputeTempDir({ path: folder, dev: stat.dev, ino: stat.ino, uid: stat.uid });
    }
    throw error;
  }
}

export function cleanupComputeTempDir(owned) {
  if (!ownedComputeTempStat(owned)) return false;
  try {
    fs.rmSync(owned.path, { recursive: true, force: false });
    return true;
  } catch {
    return false;
  }
}

export function extractFailedTests(output) {
  if (typeof output !== 'string' || !output) return [];
  const seen = new Set();
  const names = [];
  const add = (raw) => {
    const name = raw.trim();
    if (!name || seen.has(name)) return;
    seen.add(name);
    names.push(name);
  };
  let inRustFailures = false;
  for (const rawLine of output.split(/\r?\n/)) {
    const line = rawLine.trimEnd();
    if (inRustFailures) {
      if (!line || line.startsWith('test result:')) {
        inRustFailures = false;
      } else {
        const m = /^    (\S+)$/.exec(line);
        if (m) add(m[1]);
        continue;
      }
    }
    if (line === 'failures:') {
      inRustFailures = true;
      continue;
    }
    const rustInline = /^test\s+(\S+)\s+\.\.\.\s+FAILED\b/.exec(line);
    if (rustInline) {
      add(rustInline[1]);
      continue;
    }
    const tap = /^not ok \d+\s+-\s+(.+)$/.exec(line);
    if (tap) {
      add(tap[1]);
      continue;
    }
    const spec = /^\s*[✖×]\s+(.+?)(?:\s+\(\d+(?:\.\d+)?m?s\))?$/.exec(line);
    if (spec && !spec[1].endsWith(':')) {
      add(spec[1]);
    }
  }
  return names;
}

// A list is known only when the entire capture includes a summary that proves
// the number of named failures. Exit code alone cannot distinguish test failure
// from a build, resource, runner, or output-capture failure.
export function failureReport(output, { status, outputComplete = false } = {}) {
  if (!outputComplete || typeof output !== 'string') return { names: null, complete: false };
  if (status === 0) return { names: [], complete: true };
  if (status === undefined || status === null) return { names: null, complete: false };
  if (/^(?:error(?:\[[A-Z]\d+\])?:\s+(?!test failed, to rerun pass\b)|could not compile\b|failed to compile\b|caused by:)/im.test(output)) {
    return { names: null, complete: false };
  }
  const summaries = [...output.matchAll(/test result:\s*FAILED\.[^\r\n]*?\b(\d+) failed\b/g)];
  if (!summaries.length) return { names: null, complete: false };
  const names = extractFailedTests(output);
  const declared = summaries.reduce((total, match) => total + Number(match[1]), 0);
  return declared > 0 && names.length === declared
    ? { names, complete: true }
    : { names: null, complete: false };
}

function cleanHead(checkout) {
  const git = (args) => spawnSync('git', args, { cwd: checkout, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
  const status = git(['status', '--porcelain']);
  if (status.status !== 0 || status.stdout.trim()) return null;
  const head = git(['rev-parse', 'HEAD']);
  return head.status === 0 ? head.stdout.trim() : null;
}

export function writeVerifyReceipt(checkout, {
  level, passed, failedTests = null, failedTestsComplete = false, startHead, filtered = true,
  outputComplete = false, allStepsRun = false, computeTestScope,
}) {
  if (level !== 'quick' && level !== 'full') return null;
  const git = (args) => spawnSync('git', args, { cwd: checkout, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
  const dirRes = git(['rev-parse', '--git-dir']);
  if (dirRes.status !== 0) return null;
  const headRes = git(['rev-parse', 'HEAD']);
  if (headRes.status !== 0) return null;
  const statusRes = git(['status', '--porcelain']);
  if (statusRes.status !== 0) return null;
  const gitDir = path.resolve(checkout, dirRes.stdout.trim());
  const receiptFile = path.join(gitDir, 'aether-last-verify.json');
  const payload = {
    commit: headRes.stdout.trim(),
    dirty: statusRes.stdout.trim().length > 0,
    level,
    passed: Boolean(passed),
    completeRun: !filtered && allStepsRun && outputComplete
      && (level !== 'full' || (failedTestsComplete && Array.isArray(failedTests)))
      && startHead === headRes.stdout.trim() && !statusRes.stdout.trim(),
    failedTestsComplete: level === 'full' && !filtered && allStepsRun && outputComplete && failedTestsComplete && Array.isArray(failedTests),
    failedTests: level === 'full' && !filtered && allStepsRun && outputComplete && failedTestsComplete && Array.isArray(failedTests) ? failedTests : null,
    ...(level === 'full' && !filtered && computeTestScope === 'crate-v1' ? { computeTestScope } : {}),
    finishedAt: Math.floor(Date.now() / 1000),
  };
  fs.writeFileSync(receiptFile, `${JSON.stringify(payload, null, 2)}\n`);
  return receiptFile;
}

// Machine-wide semaphore directory. Uses LOCALAPPDATA on Windows because `verify.mjs` redirects TEMP per checkout.
export function semaphoreDir(env = process.env, platform = process.platform, homedir = os.homedir(), tmpdir = os.tmpdir()) {
  const override = env[SEMAPHORE_DIR_ENV];
  if (override && override.trim()) return override;
  if (platform === 'win32') {
    const localAppData = env.LOCALAPPDATA;
    if (localAppData && localAppData.trim()) return path.join(localAppData, 'aether', 'build-semaphore');
    return path.join(tmpdir, 'aether-build-semaphore');
  }
  const xdg = env.XDG_CACHE_HOME;
  if (xdg && xdg.trim()) return path.join(xdg, 'aether', 'build-semaphore');
  const home = (env.HOME && env.HOME.trim()) || homedir;
  if (home) return path.join(home, '.cache', 'aether', 'build-semaphore');
  return '/tmp/aether-build-semaphore';
}

export function semaphoreSlots(env = process.env) {
  const raw = env[SEMAPHORE_SLOTS_ENV];
  if (typeof raw !== 'string' || !/^[1-9]\d*$/.test(raw.trim())) return DEFAULT_SLOTS;
  const parsed = Number.parseInt(raw.trim(), 10);
  return Number.isSafeInteger(parsed) && parsed >= 1 ? parsed : DEFAULT_SLOTS;
}

export function isPidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err?.code === 'EPERM';
  }
}

function writeSlotFile(slotPath, label, lease) {
  const fd = fs.openSync(slotPath, 'wx');
  try {
    const payload = JSON.stringify({
      pid: process.pid,
      startedAt: Math.floor(Date.now() / 1000),
      label,
      lease,
    });
    fs.writeFileSync(fd, payload, 'utf8');
  } finally {
    fs.closeSync(fd);
  }
}

function inspectSlot(slotPath, corruptGraceMs) {
  let raw;
  try {
    raw = fs.readFileSync(slotPath, 'utf8');
  } catch (err) {
    if (err?.code === 'ENOENT') return { state: 'gone' };
    return { state: 'busy', holderPid: null, holderLabel: '' };
  }

  let parsed = null;
  try {
    parsed = JSON.parse(raw);
  } catch {
    parsed = null;
  }

  if (parsed && typeof parsed === 'object' && Number.isInteger(parsed.pid) && parsed.pid > 0) {
    if (!isPidAlive(parsed.pid)) return { state: 'stale' };
    return {
      state: 'busy',
      holderPid: parsed.pid,
      holderLabel: typeof parsed.label === 'string' ? parsed.label : '',
    };
  }

  // Corrupt or half-written lock file: only unlink if older than corruptGraceMs.
  try {
    const stat = fs.statSync(slotPath);
    if (corruptGraceMs === 0 || Date.now() - stat.mtimeMs >= corruptGraceMs) return { state: 'stale' };
  } catch (err) {
    if (err?.code === 'ENOENT') return { state: 'gone' };
  }
  return { state: 'busy', holderPid: null, holderLabel: '' };
}

// Called only within the v2 admission gate. An ordinary release can still race
// this inspection, so ENOENT permits a fresh create, never an unlink.
function tryClaimSlot(slotPath, label, lease, corruptGraceMs) {
  try {
    writeSlotFile(slotPath, label, lease);
    return { acquired: true };
  } catch (err) {
    if (err?.code !== 'EEXIST') throw err;
  }

  const info = inspectSlot(slotPath, corruptGraceMs);
  if (info.state === 'stale') {
    try {
      fs.unlinkSync(slotPath);
    } catch (err) {
      if (err?.code !== 'ENOENT') return { acquired: false, holderPid: null, holderLabel: '' };
    }
  }
  if (info.state === 'stale' || info.state === 'gone') {
    try {
      writeSlotFile(slotPath, label, lease);
      return { acquired: true };
    } catch (err) {
      if (err?.code !== 'EEXIST') throw err;
      const retryInfo = inspectSlot(slotPath, corruptGraceMs);
      return {
        acquired: false,
        holderPid: retryInfo.holderPid ?? null,
        holderLabel: retryInfo.holderLabel ?? '',
      };
    }
  }

  return {
    acquired: false,
    holderPid: info.holderPid ?? null,
    holderLabel: info.holderLabel ?? '',
  };
}

function defaultOnWait({ holderPid, holderLabel }) {
  const detail = holderPid
    ? (holderLabel ? `ranura ocupada por PID ${holderPid}, ${holderLabel}` : `ranura ocupada por PID ${holderPid}`)
    : 'ranura ocupada';
  console.error(`Esperando turno de compilación (${detail})...`);
}

function defaultOnAcquired({ slot, waitedMs }) {
  console.error(`Turno de compilación obtenido (ranura ${slot}, espera ${(waitedMs / 1000).toFixed(1)}s).`);
}

function hasLiveLease(dir, held) {
  if (typeof held !== 'string') return false;
  try {
    const marker = JSON.parse(held);
    if (!Number.isSafeInteger(marker?.slot) || marker.slot < 0 ||
        typeof marker.lease !== 'string' || !marker.lease || /[^\x21-\x7e]/.test(marker.lease)) return false;
    const owner = JSON.parse(fs.readFileSync(path.join(dir, `slot-${marker.slot}.lock`), 'utf8'));
    return owner?.lease === marker.lease && isPidAlive(owner.pid);
  } catch {
    return false;
  }
}

function releaseSlot(slotPath) {
  // A live initialized owner cannot be reclaimed by another contender.
  try {
    fs.unlinkSync(slotPath);
  } catch (err) {
    if (err?.code !== 'ENOENT') throw err;
  }
}

// Acquires a cross-process build/verify slot, waiting visibly while all slots are busy.
// A nested invocation can skip acquisition only if its inherited lease is still live.
export function acquireBuildSlot(options = {}) {
  const env = options.env ?? process.env;
  const dir = options.dir ?? semaphoreDir(env);
  const alreadyHeld = env[SEMAPHORE_HELD_ENV];
  if (hasLiveLease(dir, alreadyHeld)) {
    return {
      slot: null,
      slotPath: null,
      heldEnvValue: alreadyHeld,
      reentrant: true,
      waitedMs: 0,
      release() {},
    };
  }

  const slots = Math.max(1, options.slots ?? semaphoreSlots(env));
  const label = options.label ?? 'verify.mjs';
  const pollMs = options.pollMs ?? DEFAULT_POLL_MS;
  const reminderMs = options.reminderMs ?? DEFAULT_REMINDER_MS;
  const corruptGraceMs = options.corruptGraceMs ?? DEFAULT_CORRUPT_GRACE_MS;
  const onWait = options.onWait ?? defaultOnWait;
  const onAcquired = options.onAcquired ?? defaultOnAcquired;

  const lease = randomUUID();
  const startedAt = Date.now();
  let waitedOnce = false;
  let lastNotified = 0;

  return withBuildAdmission(dir, isPidAlive, () => sleepSync(pollMs), (attempt) => {
    while (true) {
      let firstHolder = null;
      const acquired = attempt(() => {
        for (let slot = 0; slot < slots; slot += 1) {
          const slotPath = path.join(dir, `slot-${slot}.lock`);
          const claim = tryClaimSlot(slotPath, label, lease, corruptGraceMs);
          if (claim.acquired) return { slot, slotPath };
          if (!firstHolder && claim.holderPid) firstHolder = claim;
        }
        return null;
      }, ({ slotPath }) => releaseSlot(slotPath));
      if (acquired) {
        const { slot, slotPath } = acquired;
        const waitedMs = Date.now() - startedAt;
        let released = false;
        const guard = {
          slot,
          slotPath,
          heldEnvValue: JSON.stringify({ slot, lease }),
          reentrant: false,
          waitedMs,
          release() {
            if (released) return;
            releaseSlot(slotPath);
            released = true;
          },
        };
        if (waitedOnce) {
          try { onAcquired({ slot, waitedMs }); } catch (err) {
            guard.release();
            throw err;
          }
        }
        return guard;
      }

      const now = Date.now();
      if (!waitedOnce || now - lastNotified >= reminderMs) {
        onWait({
          holderPid: firstHolder?.holderPid ?? null,
          holderLabel: firstHolder?.holderLabel ?? '',
          waitedMs: now - startedAt,
        });
        waitedOnce = true;
        lastNotified = now;
      }
      sleepSync(pollMs);
    }
  });
}

export function stepEnvironment(env, program, args, platform = process.platform) {
  const linuxCompute = platform === 'linux' && env.AETHER_COMPUTE_CHECKS === '1';
  if (Object.keys(env).some((key) => key.toUpperCase() === 'AETHER_COMPUTE_CHECKS')) {
    env = { ...env };
    for (const key of Object.keys(env)) if (key.toUpperCase() === 'AETHER_COMPUTE_CHECKS') delete env[key];
  }
  // A single test can launch several Git processes. One such test per logical
  // CPU on Windows can starve unrelated timers even with just one build slot.
  // On Compute, each concurrent terminal integration test copies a full
  // debug executable into the unit's private, memory-backed /tmp.
  if ((!linuxCompute && platform !== 'win32') || program !== 'cargo' || args[0] !== 'test') return env;
  if (Object.keys(env).some(key => key.toUpperCase() === 'RUST_TEST_THREADS')
      || args.some(arg => arg === '--test-threads' || arg.startsWith('--test-threads='))) return env;
  return { ...env, RUST_TEST_THREADS: '2' };
}

function runStep(program, args, cwd, env) {
  return new Promise((resolve) => {
    const child = spawn(program, args, {
      cwd,
      env: stepEnvironment(env, program, args),
      stdio: ['inherit', 'pipe', 'pipe'],
      shell: program.endsWith('.cmd'),
    });
    const maxCaptured = 2 * 1024 * 1024;
    let captured = '';
    let outputComplete = true;
    const record = (text) => {
      captured += text;
      if (Buffer.byteLength(captured, 'utf8') > maxCaptured) {
        outputComplete = false;
        captured = captured.slice(-maxCaptured);
      }
    };
    const recordStream = (stream, destination) => {
      if (!stream) return;
      const decoder = new StringDecoder('utf8');
      stream.on('data', (chunk) => { destination.write(chunk); record(decoder.write(chunk)); });
      stream.on('end', () => record(decoder.end()));
    };
    recordStream(child.stdout, process.stdout);
    recordStream(child.stderr, process.stderr);
    child.on('error', () => resolve({ status: 1, output: captured, outputComplete: false }));
    child.on('close', (code) => resolve({ status: code ?? 1, output: captured, outputComplete: outputComplete && code !== null }));
  });
}

// An explicit binary or a configured global profile opts standalone Node runs
// into native scheduling. A nested runner already owns a validated lease.
export function coordinationCommand(env, argv) {
  const dir = semaphoreDir(env);
  if (hasLiveLease(dir, env[SEMAPHORE_HELD_ENV])) return null;
  if (!env.AETHER_WORKTREES_BIN && !fs.existsSync(path.join(dir, 'profile.json'))) return null;
  return [env.AETHER_WORKTREES_BIN || 'aether-worktrees', 'coordinate', 'run', '--', process.execPath, ...argv];
}

async function main() {
  const computeChecks = process.env.AETHER_COMPUTE_CHECKS === '1' && extra.length === 0;
  const plan = steps(level, extra, computeChecks);
  if (!plan) {
    console.error('uso: node scripts/verify.mjs quick|full|build|release|release-windows [-- <argumentos de cargo test>]');
    return 2;
  }

  const wrapped = coordinationCommand(process.env, process.argv.slice(1));
  if (wrapped) {
    const result = spawnSync(wrapped[0], wrapped.slice(1), { stdio: 'inherit', shell: false });
    if (result.error) console.error('No se pudo iniciar el coordinador; comprueba AETHER_WORKTREES_BIN:', result.error.message);
    return result.status ?? 1;
  }
  const guard = acquireBuildSlot({ label: `verify.mjs ${level} (${path.basename(root)})` });
  const release = () => {
    try { guard.release(); } catch {}
  };
  process.once('exit', release);
  const onSigint = () => { release(); process.exit(130); };
  const onSigterm = () => { release(); process.exit(143); };
  process.once('SIGINT', onSigint);
  process.once('SIGTERM', onSigterm);

  const shortComputeTemp = usesComputeSocketTemp(computeChecks, level);
  let temp;
  let ownedTemp;
  let tempCleaned = false;
  const cleanupTemp = () => {
    if (tempCleaned) return;
    tempCleaned = true;
    if (ownedTemp) {
      if (!cleanupComputeTempDir(ownedTemp)) console.error('No se pudo retirar de forma segura la carpeta temporal privada de Compute.');
    } else if (temp) {
      try { fs.rmSync(temp, { recursive: true, force: true }); } catch {}
    }
  };
  if (shortComputeTemp) process.once('exit', cleanupTemp);
  try {
    if (shortComputeTemp) {
      ownedTemp = createComputeTempDir();
      temp = ownedTemp.path;
    } else {
      temp = tempDir(root);
      try { fs.rmSync(temp, { recursive: true, force: true }); } catch {}
      fs.mkdirSync(temp, { recursive: true });
    }
    const env = environment(process.env, temp, onPath, guard.heldEnvValue);
    if (env.RUSTC_WRAPPER === 'sccache' && !process.env.RUSTC_WRAPPER) console.error('caché de compilación: sccache');
    const checks = level === 'quick' || level === 'full';
    const startHead = checks ? cleanHead(root) : null;
    const outputs = new Set();
    let inUse = 0;
    const report = [];
    let failedTests = [];
    let failedTestsComplete = true;
    let outputComplete = true;
    let failed = false;
    for (const [program, args, folder] of plan) {
      const label = `${program} ${args.join(' ')}${folder === '.' ? '' : `  (en ${folder})`}`;
      if (failed && level !== 'full') { report.push(`no ejecutado   ${label}`); continue; }
      console.error(`\n== ${label}`);
      const started = Date.now();
      if (shortComputeTemp) assertPrivateComputeTempDir(ownedTemp);
      const release = level === 'release' ? releaseDir(args, path.join(root, folder), stepEnvironment(env, program, args)) : null;
      if (release) {
        outputs.add(release);
        inUse += freeRunningBinaries(release).length;
      }
      // `.cmd` shims need a shell on Windows; every argument here is fixed text or the caller's own test filter.
      const done = await runStep(program, args, path.join(root, folder), env);
      const seconds = ((Date.now() - started) / 1000).toFixed(1);
      const stepFailed = done.status !== 0;
      failed ||= stepFailed;
      outputComplete &&= done.outputComplete;
      if (level === 'full' && (computeChecks || stepFailed)) {
        const parsed = computeChecks
          ? computeFailureReport(done.output, { ...done, program, testScope: computeTestScope(program, args, folder) })
          : failureReport(done.output, done);
        if (!parsed.complete || parsed.names === null) failedTestsComplete = false;
        else for (const name of parsed.names) {
          if (!failedTests.includes(name)) failedTests.push(name);
          else if (computeChecks) failedTestsComplete = false; // duplicate within one suite
        }
      }
      report.push(`${stepFailed ? 'FALLÓ' : 'ok   '} ${seconds.padStart(7)} s  ${label}`);
    }
    const allStepsRun = report.length === plan.length && report.every(line => !line.startsWith('no ejecutado'));
    try { writeVerifyReceipt(root, {
      level, passed: !failed, failedTests, failedTestsComplete, startHead,
      filtered: extra.length > 0, outputComplete, allStepsRun,
      computeTestScope: computeChecks && level === 'full' ? 'crate-v1' : undefined,
    }); } catch {}
    console.error(`\n${checks ? `Verificación ${level}` : level === 'release' ? 'Compilación release' : 'Compilación'}:`);
    for (const line of report) console.error(`  ${line}`);
    if (!failed) for (const dir of outputs) console.error(`  ejecutables en ${dir}`);
    if (!failed && inUse > 0) console.error('  Aether estaba abierto desde uno de ellos: ciérralo y vuelve a abrirlo para usar la versión nueva.');
    if (failedTests.length > 0) console.error(`  Tests fallidos: ${failedTests.join(', ')}`);
    return failed ? 1 : 0;
  } finally {
    cleanupTemp();
    if (shortComputeTemp) process.removeListener('exit', cleanupTemp);
    process.removeListener('SIGINT', onSigint);
    process.removeListener('SIGTERM', onSigterm);
    process.removeListener('exit', release);
    release();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().then((code) => process.exit(code));
}
