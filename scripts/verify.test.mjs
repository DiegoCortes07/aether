import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { Worker } from 'node:worker_threads';
import { acquireBuildSlot, cleanupComputeTempDir, computeTestScope, createComputeTempDir, environment, extractFailedTests, failureReport, freeRunningBinaries, isPidAlive, semaphoreDir, semaphoreSlots, stepEnvironment, steps, tempDir, usesComputeSocketTemp, writeVerifyReceipt } from './verify.mjs';
import { computeFailureReport } from './compute-failure-report.mjs';

test('short socket scratch is limited to unfiltered Compute full/release on Linux', () => {
  assert.equal(usesComputeSocketTemp(true, 'full', 'linux'), true);
  assert.equal(usesComputeSocketTemp(true, 'release', 'linux'), true);
  assert.equal(usesComputeSocketTemp(true, 'release-windows', 'linux'), false);
  for (const input of [
    [false, 'full', 'linux'], [true, 'quick', 'linux'], [true, 'build', 'linux'],
    [true, 'full', 'win32'], [true, 'release', 'darwin'],
  ]) assert.equal(usesComputeSocketTemp(...input), false);
});

test('ordinary validation keeps its deterministic sibling temp directory', () => {
  assert.equal(tempDir('/worktrees/app'), path.join('/worktrees', '.aether-test-temp', 'app'));
});

test('Linux Compute scratch is fresh, private under /tmp, and only its owner is cleaned', { skip: process.platform !== 'linux' }, () => {
  const owned = createComputeTempDir();
  try {
    assert.equal(path.dirname(owned.path), '/tmp');
    // The observer fixture appends a UUID, a private subfolder and socket label.
    assert.match(path.basename(owned.path), /^[A-Za-z0-9]{6}$/);
    assert.equal(Buffer.byteLength(owned.path), 11);
    const stat = fs.lstatSync(owned.path);
    assert.equal(stat.isDirectory(), true);
    assert.equal(stat.mode & 0o077, 0);
    assert.equal(cleanupComputeTempDir(owned), true);
    assert.equal(fs.existsSync(owned.path), false);
  } finally {
    cleanupComputeTempDir(owned);
  }
});

test('Compute also accepts a private user tmpfs, never a user-owned shared directory', { skip: process.platform !== 'linux' }, () => {
  const { lstatSync, readFileSync } = fs;
  const actual = lstatSync('/tmp');
  const uid = process.getuid();
  const mount = '31 20 0:41 / /tmp rw,nosuid,nodev - tmpfs tmpfs rw\n';
  let info = mount;
  let root = { uid, mode: 0o40700 };
  try {
    fs.lstatSync = (file, ...args) => file === '/tmp'
      ? Object.assign(Object.create(actual), root) : lstatSync(file, ...args);
    fs.readFileSync = (file, ...args) => {
      if (file === '/proc/self/mountinfo') return info;
      if (/^\/proc\/self\/fdinfo\/\d+$/.test(file)) return 'mnt_id:\t31\n';
      return readFileSync(file, ...args);
    };
    const owned = createComputeTempDir();
    assert.equal(cleanupComputeTempDir(owned), true);
    for (const bad of [{ uid: uid + 1 }, { uid: 65534 }, { uid: uid || 1000, mode: 0o41777 }, { mode: 0o40750 }, { mode: 0o120700 }]) {
      root = { uid, mode: 0o40700, ...bad };
      assert.throws(createComputeTempDir, /raíz/);
    }
    root = { uid, mode: 0o40700 };
    for (info of ['', mount.replace('/tmp ', '/other '), mount.replace('31 ', '32 '), mount.replace('tmpfs', 'ext4')]) {
      assert.throws(createComputeTempDir, /raíz/);
    }
  } finally {
    fs.lstatSync = lstatSync;
    fs.readFileSync = readFileSync;
  }
});

test('Compute scratch cleanup refuses a replaced path or weakened permissions', { skip: process.platform !== 'linux' }, () => {
  const owned = createComputeTempDir();
  const holder = createComputeTempDir();
  const moved = path.join(holder.path, 'original');
  let replacement;
  try {
    fs.renameSync(owned.path, moved);
    fs.mkdirSync(owned.path, { mode: 0o700 });
    const stat = fs.lstatSync(owned.path);
    replacement = { path: owned.path, uid: stat.uid, dev: stat.dev, ino: stat.ino };
    assert.equal(cleanupComputeTempDir(owned), false);
    assert.equal(fs.existsSync(owned.path), true, 'replacement is never removed');
  } finally {
    cleanupComputeTempDir(replacement);
    cleanupComputeTempDir(holder);
  }

  const mkdtemp = fs.mkdtempSync;
  let weakenedPath;
  try {
    fs.mkdtempSync = (...args) => {
      weakenedPath = mkdtemp(...args);
      fs.chmodSync(weakenedPath, 0o755);
      return weakenedPath;
    };
    assert.throws(createComputeTempDir, /no es privada/);
    assert.equal(fs.existsSync(weakenedPath), false, 'unsafe newly created root is cleaned only by its captured identity');
  } finally {
    fs.mkdtempSync = mkdtemp;
    // The failed creation owns its cleanup; do not remove any replacement by name.
  }
});

test('quick type-checks the crates and runs the script tests; full runs every test of the crates and npm test', () => {
  const quick = steps('quick');
  assert.deepEqual(quick[0], ['cargo', ['check', '--lib', '--tests'], 'src-tauri']);
  const full = steps('full', ['--lib', 'aether::dispatch']);
  assert.deepEqual(full[0], ['cargo', ['test', '--lib', 'aether::dispatch'], 'src-tauri']);
  assert.deepEqual(quick[1], ['cargo', ['check', '--manifest-path', 'crates/aether-worktrees/Cargo.toml', '--all-targets'], '.']);
  assert.deepEqual(full[1], ['cargo', ['test', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.']);
  assert.deepEqual(quick[3], ['cargo', ['check', '--locked', '--manifest-path', 'crates/aether-run/Cargo.toml', '--all-targets'], '.']);
  assert.equal(quick.length, process.platform === 'linux' ? 5 : 4);
  if (process.platform === 'linux') {
    assert.deepEqual(quick[4], ['cargo', ['check', '--locked', '--manifest-path', 'crates/aether-node/Cargo.toml', '--all-targets'], '.']);
    assert.deepEqual(full[5], ['cargo', ['test', '--locked', '--manifest-path', 'crates/aether-node/Cargo.toml'], '.']);
  }
  assert.deepEqual(full[2], ['cargo', ['test', '--manifest-path', 'crates/aether-desktop/Cargo.toml'], '.']);
  assert.deepEqual(full[3], ['cargo', ['test', '--locked', '--manifest-path', 'crates/aether-run/Cargo.toml'], '.']);
  assert.equal(full.length, process.platform === 'linux' ? 6 : 5);
  // Quick runs the script tests with node; full runs them through `npm test`, as CI does.
  assert.deepEqual(quick[2], ['node', ['--test', '.github/aether-cloud/runner.test.mjs', '.github/aether-compute/runner.test.mjs', 'scripts/aether-profile-extension.test.cjs', 'scripts/verify.test.mjs', 'scripts/aether-compare.test.mjs', 'scripts/capture-fixtures.test.mjs', 'scripts/live-browser.test.cjs', 'scripts/npm-wrapper.test.mjs', 'scripts/compute-node-stage.test.mjs', 'scripts/focused-verification.test.mjs'], '.']);
  assert.deepEqual(full[4][1], ['test']);
  const build = steps('build');
  assert.deepEqual(build, [
    ['cargo', ['build'], 'src-tauri'],
    ['cargo', ['build', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
  ]);
  assert.equal(steps('other'), null);
});

test('Compute full and release profiles lock every Cargo command and make full tests continue across targets', () => {
  const full = steps('full', [], true);
  // Selecting --all-targets would exclude doctests and also run benches.
  assert.ok(full.every(([, args]) => !args.includes('--all-targets')));
  assert.deepEqual(steps('full', ['filter'], true), steps('full', ['filter']));
  assert.deepEqual(full.map(([program, args]) => [program, args]), [
    ['cargo', ['test', '--locked', '--no-fail-fast']],
    ['cargo', ['test', '--locked', '--no-fail-fast', '--manifest-path', 'crates/aether-worktrees/Cargo.toml']],
    ['cargo', ['test', '--locked', '--no-fail-fast', '--manifest-path', 'crates/aether-desktop/Cargo.toml']],
    ['cargo', ['test', '--locked', '--no-fail-fast', '--manifest-path', 'crates/aether-run/Cargo.toml']],
    [process.platform === 'win32' ? 'npm.cmd' : 'npm', ['test']],
    ...(process.platform === 'linux' ? [['cargo', ['test', '--locked', '--no-fail-fast', '--manifest-path', 'crates/aether-node/Cargo.toml']]] : []),
  ]);
  const release = steps('release', [], true);
  assert.deepEqual(release.map(([, args]) => args), [
    ['build', '--release', '--locked', ...['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline'].flatMap(bin => ['--bin', bin])],
    ['build', '--release', '--locked', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'],
  ]);
  const windows = steps('release-windows', [], true);
  assert.deepEqual(windows.map(([, args]) => args), [
    ['build', '--release', '--target', 'x86_64-pc-windows-gnu', '--locked', ...['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-agy-statusline'].flatMap(bin => ['--bin', bin])],
    ['build', '--release', '--target', 'x86_64-pc-windows-gnu', '--locked', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'],
  ]);
  assert.deepEqual(steps('full').map(([, args]) => args), [
    ['test'],
    ['test', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'],
    ['test', '--manifest-path', 'crates/aether-desktop/Cargo.toml'],
    ['test', '--locked', '--manifest-path', 'crates/aether-run/Cargo.toml'],
    ['test'],
    ...(process.platform === 'linux' ? [['test', '--locked', '--manifest-path', 'crates/aether-node/Cargo.toml']] : []),
  ]);
});

test('release builds the five optimised binaries, and it is what this repository runs to rebuild', () => {
  assert.deepEqual(steps('release'), [
    ['cargo', ['build', '--release', '--bin', 'aether-tui', '--bin', 'aether-observer', '--bin', 'agent-radar-history', '--bin', 'aether-agy-statusline'], 'src-tauri'],
    ['cargo', ['build', '--release', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
  ]);
  const project = JSON.parse(fs.readFileSync(new URL('../.aether/project.json', import.meta.url), 'utf8'));
  assert.deepEqual(project.build.steps, [{ run: 'node scripts/verify.mjs release' }]);
});

test('Windows release is a fixed cross-target build while the Linux release stays unchanged', () => {
  assert.deepEqual(steps('release-windows'), [
    ['cargo', ['build', '--release', '--target', 'x86_64-pc-windows-gnu', '--bin', 'aether-tui', '--bin', 'aether-observer', '--bin', 'agent-radar-history', '--bin', 'aether-agy-statusline'], 'src-tauri'],
    ['cargo', ['build', '--release', '--target', 'x86_64-pc-windows-gnu', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
  ]);
  assert.deepEqual(steps('release'), [
    ['cargo', ['build', '--release', '--bin', 'aether-tui', '--bin', 'aether-observer', '--bin', 'agent-radar-history', '--bin', 'aether-agy-statusline'], 'src-tauri'],
    ['cargo', ['build', '--release', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
  ]);
});

test('a running .exe is set aside so a release build can replace it, and a working copy stays in its place', { skip: process.platform !== 'win32' }, async (t) => {
  const release = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'aether-running-exe-')), 'release');
  const deps = path.join(release, 'deps');
  fs.mkdirSync(deps, { recursive: true });
  // As cargo leaves it: the binary and a hard link to it in `deps`.
  const [exe, linked, idle] = [path.join(release, 'aether-tui.exe'), path.join(deps, 'aether_tui-1a2b.exe'), path.join(release, 'aether-observer.exe')];
  fs.copyFileSync(process.execPath, linked);
  fs.linkSync(linked, exe);
  fs.writeFileSync(idle, 'not running');
  const app = spawn(exe, ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore' });
  const closed = new Promise((done) => app.once('exit', done));
  t.after(async () => {
    app.kill();
    await closed;
    fs.rmSync(path.dirname(release), { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });
  await new Promise((done, fail) => { app.once('spawn', done); app.once('error', fail); });
  for (const file of [exe, linked]) assert.throws(() => fs.closeSync(fs.openSync(file, 'r+')), 'Windows refuses to write a running image');
  const before = fs.statSync(exe);

  assert.deepEqual(freeRunningBinaries(release), ['aether-tui.exe', 'aether_tui-1a2b.exe']);

  for (const file of [exe, linked]) {
    assert.equal(fs.statSync(file).size, before.size, `${path.basename(file)} still starts if the build fails`);
    assert.equal(Math.round(fs.statSync(file).mtimeMs), Math.round(before.mtimeMs), 'cargo and the launcher see the same date');
    fs.writeFileSync(file, 'the new build');
  }
  assert.ok(isPidAlive(app.pid), 'the open app is not touched');
  assert.equal(fs.readFileSync(idle, 'utf8'), 'not running');
  assert.deepEqual(freeRunningBinaries(release), [], 'nothing is in use any more');
  const aside = () => [release, deps].flatMap((dir) => fs.readdirSync(dir)).filter((name) => name.includes('.exe.old-'));
  assert.ok(aside().length >= 1, 'the image the app runs from is kept while it is open');

  app.kill();
  await closed;
  assert.deepEqual(freeRunningBinaries(release), []);
  assert.deepEqual(aside(), [], 'and removed by the next build once the app is closed');
});

test('a release folder that does not exist yet has nothing in use', () => {
  assert.deepEqual(freeRunningBinaries(path.join(os.tmpdir(), 'aether-no-such-release')), []);
});

test('coordinator wraps the original argv only outside a live lease', async (t) => {
  const { coordinationCommand } = await import('./verify.mjs');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-coordinate-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const env = { AETHER_BUILD_SEMAPHORE_DIR: dir, AETHER_WORKTREES_BIN: 'tool' };
  const args = ['verify.mjs', 'full', '--', 'literal & filter'];
  assert.deepEqual(coordinationCommand(env, args), ['tool', 'coordinate', 'run', '--', process.execPath, ...args]);
  const guard = acquireBuildSlot({ env });
  try {
    assert.equal(coordinationCommand({ ...env, AETHER_BUILD_SEMAPHORE_HELD: guard.heldEnvValue }, args), null);
  } finally { guard.release(); }
});

test('Linux Compute bounds concurrent terminal copies without overriding explicit settings', () => {
  const env = Object.freeze({ PATH: 'tools', AETHER_COMPUTE_CHECKS: '1' });
  const [program, args] = steps('full')[0];
  assert.deepEqual(stepEnvironment(env, program, args, 'linux'), { PATH: 'tools', RUST_TEST_THREADS: '2' });
  assert.deepEqual(stepEnvironment({ ...env, RUST_TEST_THREADS: '3' }, program, args, 'linux'),
    { PATH: 'tools', RUST_TEST_THREADS: '3' });
  assert.deepEqual(stepEnvironment(env, program, [...args, '--', '--test-threads=1'], 'linux'), { PATH: 'tools' });
  assert.deepEqual(stepEnvironment(env, 'npm', ['test'], 'linux'), { PATH: 'tools' });
  assert.deepEqual(stepEnvironment({ ...env, AETHER_COMPUTE_CHECKS: '0' }, program, args, 'linux'), { PATH: 'tools' });
});

test('Windows cargo test bounds Git fan-out without overriding explicit thread counts or changing other steps', async () => {
  const { stepEnvironment } = await import('./verify.mjs');
  const base = Object.freeze({ PATH: 'tools', TEMP: 'scratch' });
  const forStep = ([program, args], env = base, platform = 'win32') => stepEnvironment(env, program, args, platform);
  const [main, worktrees, desktop, contract, npm] = steps('full');
  for (const step of [main, worktrees, desktop, contract]) {
    assert.deepEqual(forStep(step), { ...base, RUST_TEST_THREADS: '2' });
    assert.deepEqual(forStep(step, base, 'linux'), base);
    for (const key of ['RUST_TEST_THREADS', 'Rust_Test_Threads']) {
      const user = { ...base, [key]: '5' };
      assert.deepEqual(forStep(step, user), user);
    }
  }
  for (const extra of [['--test-threads=4'], ['--test-threads', '3']]) {
    assert.deepEqual(forStep(steps('full', ['--lib', '--', ...extra])[0]), base);
  }
  for (const step of [npm, ...steps('quick'), ...steps('build'), ...steps('release')]) assert.deepEqual(forStep(step), base);
});

test('the main crate runs from src-tauri, where cargo reads the fast linker config', () => {
  for (const level of ['quick', 'full', 'build', 'release']) assert.equal(steps(level)[0][2], 'src-tauri');
});

test('the temp folder is next to the checkout, never inside it, and isolated per worktree', () => {
  const checkout = path.join(path.sep, 'work', 'repo');
  assert.equal(tempDir(checkout), path.join(path.sep, 'work', '.aether-test-temp', 'repo'));
  const wtA = path.join(path.sep, 'work', 'Aether-worktrees', 'branch-a');
  const wtB = path.join(path.sep, 'work', 'Aether-worktrees', 'branch-b');
  assert.notEqual(tempDir(wtA), tempDir(wtB));
  assert.equal(tempDir(wtA), path.join(path.sep, 'work', 'Aether-worktrees', '.aether-test-temp', 'branch-a'));
  assert.equal(tempDir(wtB), path.join(path.sep, 'work', 'Aether-worktrees', '.aether-test-temp', 'branch-b'));
});

test('outside Windows sccache is used when installed, and the temp folder is set three ways', () => {
  const env = environment({ PATH: 'x' }, '/t', () => true, undefined, 'linux');
  assert.deepEqual([env.TEMP, env.TMP, env.TMPDIR, env.RUSTC_WRAPPER], ['/t', '/t', '/t', 'sccache']);
  assert.equal(environment({}, '/t', () => false, undefined, 'linux').RUSTC_WRAPPER, undefined, 'not installed: plain rustc');
  assert.equal(environment({ RUSTC_WRAPPER: 'other' }, '/t', () => true, undefined, 'linux').RUSTC_WRAPPER, 'other', 'a chosen wrapper is kept');
  const held = environment({ PATH: 'x' }, '/t', () => true, '/sem/slot-0.lock', 'linux');
  assert.equal(held.AETHER_BUILD_SEMAPHORE_HELD, '/sem/slot-0.lock');
  assert.equal(held.RUSTC_WRAPPER, 'sccache');
});

test('Windows does not implicitly enable sccache and preserves explicit wrappers and step isolation', () => {
  const base = Object.freeze({ PATH: 'tools', TEMP: 'original' });
  const probe = () => { throw new Error('Windows must not probe for an implicit wrapper'); };
  assert.deepEqual(environment(base, '/t', probe, 'lease', 'win32'), {
    ...base, TEMP: '/t', TMP: '/t', TMPDIR: '/t', AETHER_BUILD_SEMAPHORE_HELD: 'lease',
  });
  for (const wrapper of ['sccache', 'other', '']) {
    assert.equal(environment({ RUSTC_WRAPPER: wrapper }, '/t', probe, undefined, 'win32').RUSTC_WRAPPER, wrapper);
  }
  assert.deepEqual(base, { PATH: 'tools', TEMP: 'original' });
});

test('semaphoreDir and semaphoreSlots honor environment overrides and platform defaults', () => {
  assert.equal(semaphoreDir({ AETHER_BUILD_SEMAPHORE_DIR: '/custom/sem' }, 'win32', '/h', '/tmp'), '/custom/sem');
  assert.equal(
    semaphoreDir({ LOCALAPPDATA: 'C:\\Users\\dev\\AppData\\Local' }, 'win32', 'C:\\Users\\dev', 'C:\\Temp'),
    path.join('C:\\Users\\dev\\AppData\\Local', 'aether', 'build-semaphore'),
  );
  assert.equal(
    semaphoreDir({}, 'win32', 'C:\\Users\\dev', 'C:\\Temp'),
    path.join('C:\\Temp', 'aether-build-semaphore'),
  );
  assert.equal(
    semaphoreDir({ XDG_CACHE_HOME: '/xdg' }, 'linux', '/home/dev', '/tmp'),
    path.join('/xdg', 'aether', 'build-semaphore'),
  );
  assert.equal(
    semaphoreDir({ HOME: '/home/dev' }, 'linux', '/home/dev', '/tmp'),
    path.join('/home/dev', '.cache', 'aether', 'build-semaphore'),
  );
  assert.equal(semaphoreSlots({}), 1);
  assert.equal(semaphoreSlots({ AETHER_BUILD_SLOTS: '3' }), 3);
  assert.equal(semaphoreSlots({ AETHER_BUILD_SLOTS: '0' }), 1);
  assert.equal(semaphoreSlots({ AETHER_BUILD_SLOTS: 'nope' }), 1);
});

test('build semaphore acquires a slot with JSON payload and releases it on release()', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-node-'));
  try {
    const guard = acquireBuildSlot({ dir, slots: 1, label: 'verify.mjs quick', env: {} });
    assert.equal(guard.reentrant, false);
    assert.equal(guard.slot, 0);
    assert.equal(guard.slotPath, path.join(dir, 'slot-0.lock'));
    assert.equal(fs.existsSync(guard.slotPath), true);

    const marker = JSON.parse(guard.heldEnvValue);
    assert.match(marker.lease, /^[\x21-\x7e]+$/);
    const payload = JSON.parse(fs.readFileSync(guard.slotPath, 'utf8'));
    assert.deepEqual(marker, { slot: 0, lease: payload.lease });
    assert.equal(payload.pid, process.pid);
    assert.equal(payload.label, 'verify.mjs quick');
    assert.equal(typeof payload.startedAt, 'number');

    guard.release();
    assert.equal(fs.existsSync(guard.slotPath), false);
    // Releasing twice is a safe no-op.
    guard.release();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('build semaphore recovers stale lock from a dead PID', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-stale-'));
  try {
    const slotPath = path.join(dir, 'slot-0.lock');
    // Pick a PID that is guaranteed not alive.
    const deadPid = 99999999;
    assert.equal(isPidAlive(deadPid), false);
    const lease = 'crashed-lease';
    fs.writeFileSync(slotPath, JSON.stringify({ pid: deadPid, startedAt: 1, label: 'crashed-agent', lease }));

    const waits = [];
    const guard = acquireBuildSlot({
      dir,
      slots: 1,
      label: 'fresh-run',
      env: { AETHER_BUILD_SEMAPHORE_HELD: JSON.stringify({ slot: 0, lease }) },
      onWait: (info) => waits.push(info),
    });
    try {
      assert.equal(guard.slot, 0);
      assert.equal(waits.length, 0, 'stale dead-PID lock should be reclaimed without waiting');
      const payload = JSON.parse(fs.readFileSync(slotPath, 'utf8'));
      assert.equal(payload.pid, process.pid);
      assert.equal(payload.label, 'fresh-run');
    } finally {
      guard.release();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('build semaphore preserves live nested acquisition even above the inner slot limit', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-reentrant-'));
  try {
    const first = acquireBuildSlot({ dir, slots: 2, label: 'first', env: {} });
    const outer = acquireBuildSlot({ dir, slots: 2, label: 'outer', env: {} });
    try {
      assert.equal(outer.slot, 1);
      const inner = acquireBuildSlot({
        dir,
        slots: 1,
        label: 'inner',
        env: { AETHER_BUILD_SEMAPHORE_HELD: outer.heldEnvValue },
      });
      assert.equal(inner.reentrant, true);
      assert.equal(inner.slot, null);
      assert.equal(inner.heldEnvValue, outer.heldEnvValue);
      inner.release();
      // Releasing the re-entrant guard must NOT delete the outer lock file.
      assert.equal(fs.existsSync(outer.slotPath), true);
    } finally {
      outer.release();
      first.release();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('build semaphore waits visibly while another live PID holds the slot until it releases', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-wait-'));
  const slotPath = path.join(dir, 'slot-0.lock');
  try {
    // Spawn a short-lived holder process that owns slot-0.lock and releases it after 450ms.
    const holderScript = `
      const fs = require('node:fs');
      const p = process.argv[1];
      fs.writeFileSync(p, JSON.stringify({ pid: process.pid, startedAt: Math.floor(Date.now() / 1000), label: 'live-holder' }));
      process.stdout.write('READY\\n');
      setTimeout(() => { try { fs.unlinkSync(p); } catch {} process.exit(0); }, 450);
    `;
    const holder = spawn(process.execPath, ['-e', holderScript, slotPath], { stdio: ['ignore', 'pipe', 'pipe'] });
    await new Promise((resolve, reject) => {
      holder.stdout.once('data', resolve);
      holder.once('error', reject);
      holder.once('exit', (code) => reject(new Error(`holder exited early: ${code}`)));
    });

    // Run a child Node process calling acquireBuildSlot so the holder's timer isn't blocked by our event loop.
    const waiterCode = `
      import { acquireBuildSlot } from './scripts/verify.mjs';
      const guard = acquireBuildSlot({ dir: process.env.TEST_SEM_DIR, slots: 1, label: 'waiter', env: {}, pollMs: 50, reminderMs: 10000 });
      guard.release();
    `;
    const waiter = spawn(process.execPath, ['--input-type=module', '-e', waiterCode], {
      cwd: process.cwd(),
      env: { ...process.env, TEST_SEM_DIR: dir },
      stdio: ['ignore', 'pipe', 'pipe'],
    });

    let stderr = '';
    waiter.stderr.on('data', (chunk) => { stderr += chunk.toString(); });
    const holderDone = holder.exitCode !== null ? Promise.resolve() : new Promise((resolve) => holder.once('exit', resolve));
    const [waiterCodeExit] = await new Promise((resolve) => waiter.once('exit', (...args) => resolve(args)));
    await holderDone;

    assert.equal(waiterCodeExit, 0, stderr);
    assert.match(stderr, /Esperando turno de compilación \(ranura ocupada por PID \d+, live-holder\)\.\.\./);
    assert.match(stderr, /Turno de compilación obtenido \(ranura 0, espera \d+\.\ds\)\./);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

for (const [initial, label] of [[JSON.stringify({ pid: 99999999 }), 'dead owner'], ['{', 'zero-grace corrupt owner']]) {
  test(`handoff cannot reclaim a replacement slot after observing a ${label}`, async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-handoff-'));
    const slotPath = path.join(dir, 'slot-0.lock');
    fs.writeFileSync(slotPath, initial);
    fs.utimesSync(slotPath, 1, 1);
    const state = new Int32Array(new SharedArrayBuffer(4 * 4));
    // Both contenders share a live PID (as Node workers can), but have independent synchronous call stacks.
    // Signal at ticket publication on v2, or at actual acquisition on the old unguarded path.
    const worker = new Worker(`
      import fs from 'node:fs';
      import path from 'node:path';
      import { parentPort, workerData } from 'node:worker_threads';
      import { acquireBuildSlot } from ${JSON.stringify(new URL('./verify.mjs', import.meta.url).href)};
      const { dir, buffer } = workerData;
      const state = new Int32Array(buffer);
      const signal = (i) => { Atomics.store(state, i, 1); Atomics.notify(state, i); };
      const mkdir = fs.mkdirSync;
      fs.mkdirSync = (name, ...args) => {
        const result = mkdir(name, ...args);
        if (path.basename(path.dirname(path.dirname(name))) === '.admission-v2' && /^t-[0-9]+$/.test(path.basename(name))) signal(1);
        return result;
      };
      if (Atomics.wait(state, 0, 0, 5000) === 'timed-out') throw new Error('first contender did not inspect stale slot');
      const guard = acquireBuildSlot({ dir, env: {}, label: 'second', pollMs: 5, corruptGraceMs: 0, onWait() {}, onAcquired() {} });
      try {
        fs.utimesSync(guard.slotPath, 1, 1);
        Atomics.store(state, 2, 1);
        signal(1);
        if (Atomics.wait(state, 3, 0, 5000) === 'timed-out') throw new Error('first contender did not finish');
        parentPort.postMessage(JSON.parse(fs.readFileSync(guard.slotPath, 'utf8')).label);
      } finally {
        guard.release();
      }
    `, { eval: true, workerData: { dir, buffer: state.buffer } });
    let owner;
    let workerError;
    worker.once('message', (message) => { owner = message; });
    worker.once('error', (error) => { workerError = error; });
    const workerDone = new Promise((resolve) => worker.once('exit', resolve));
    const read = fs.readFileSync;
    let snapshotTaken = false;
    fs.readFileSync = (file, ...args) => {
      const result = read(file, ...args);
      if (file === slotPath && !snapshotTaken) {
        snapshotTaken = true;
        Atomics.store(state, 0, 1);
        Atomics.notify(state, 0);
        assert.notEqual(Atomics.wait(state, 1, 0, 5000), 'timed-out', 'second contender reached the handoff');
      }
      return result;
    };
    let first;
    try {
      first = acquireBuildSlot({ dir, env: {}, label: 'first', pollMs: 5, corruptGraceMs: 0,
        onWait() { assert.fail('first contender must not wait for a live owner'); } });
      assert.equal(snapshotTaken, true);
      assert.equal(Atomics.load(state, 2), 0, 'second contender cannot own the slot while first holds it');
      assert.equal(JSON.parse(read(first.slotPath, 'utf8')).label, 'first');
    } finally {
      fs.readFileSync = read;
      first?.release();
      Atomics.store(state, 3, 1);
      Atomics.notify(state, 3);
      const exitCode = await workerDone;
      fs.rmSync(dir, { recursive: true, force: true });
      // Don't mask the handoff assertion on RED when the old first owner deleted the worker's slot.
      if (exitCode !== 0 && Atomics.load(state, 2) === 0) throw workerError ?? new Error(`worker exit ${exitCode}`);
    }
    assert.ifError(workerError);
    assert.equal(owner, 'second');
  });
}

for (const markerKind of ['stale lease', 'legacy path', 'different directory']) {
  test(`build semaphore waits on the replacement owner with an inherited ${markerKind}`, () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-inherited-'));
    try {
      const otherDir = path.join(dir, 'other');
      const prior = acquireBuildSlot({ dir: markerKind === 'different directory' ? otherDir : dir, env: {} });
      if (markerKind !== 'different directory') prior.release();
      const replacement = acquireBuildSlot({ dir, label: 'replacement', env: {} });
      try {
        const held = markerKind === 'legacy path' ? replacement.slotPath : prior.heldEnvValue;
        const events = [];
        const payload = fs.readFileSync(replacement.slotPath, 'utf8');
        const entrant = acquireBuildSlot({
          dir, env: { AETHER_BUILD_SEMAPHORE_HELD: held }, label: 'entrant', pollMs: 0,
          onWait(info) {
            events.push('wait');
            assert.equal(info.holderPid, process.pid);
            assert.equal(info.holderLabel, 'replacement');
            assert.equal(fs.readFileSync(replacement.slotPath, 'utf8'), payload);
            replacement.release();
            // A callback can wait for a contender; bound the wait so a regression cannot hang the test.
            const child = spawnSync(process.execPath, ['--input-type=module', '-e', `
              import { acquireBuildSlot } from ${JSON.stringify(new URL('./verify.mjs', import.meta.url).href)};
              acquireBuildSlot({ dir: process.argv[1], env: {} }).release();
            `, dir], { encoding: 'utf8', timeout: 3000 });
            assert.ifError(child.error);
            assert.equal(child.status, 0);
            assert.equal(child.stdout, '');
            assert.equal(child.stderr, '');
          },
          onAcquired() { events.push('acquired'); },
        });
        try {
          assert.equal(entrant.reentrant, false);
          assert.equal(entrant.slot, 0);
          assert.notEqual(entrant.heldEnvValue, replacement.heldEnvValue);
          assert.deepEqual(events, ['wait', 'acquired']);
        } finally {
          entrant.release();
        }
      } finally {
        replacement.release();
        prior.release();
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
}

test('a slot that vanishes during inspection is created without an admission unlink', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-vanished-'));
  const owner = acquireBuildSlot({ dir, env: {} });
  const read = fs.readFileSync;
  const unlink = fs.unlinkSync;
  let vanished = false;
  try {
    fs.readFileSync = (file, ...args) => {
      if (file === owner.slotPath && !vanished) {
        owner.release();
        vanished = true;
      }
      return read(file, ...args);
    };
    fs.unlinkSync = (file, ...args) => {
      assert.ok(file !== owner.slotPath || !vanished, 'a gone slot must not be unlinked');
      return unlink(file, ...args);
    };
    const next = acquireBuildSlot({ dir, env: {} });
    fs.unlinkSync = unlink;
    next.release();
    assert.equal(vanished, true);
    assert.equal(next.slot, 0);
  } finally {
    fs.readFileSync = read;
    fs.unlinkSync = unlink;
    owner.release();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('terminating a worker in Choosing unblocks a process without expiring a live registration', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-worker-'));
  const verifyUrl = JSON.stringify(new URL('./verify.mjs', import.meta.url).href);
  const worker = new Worker(`
    import fs from 'node:fs';
    import path from 'node:path';
    import { parentPort, workerData } from 'node:worker_threads';
    import { acquireBuildSlot } from ${verifyUrl};
    const mkdir = fs.mkdirSync;
    fs.mkdirSync = (name, ...args) => {
      const result = mkdir(name, ...args);
      if (path.basename(path.dirname(name)) === '.admission-v2') {
        parentPort.postMessage('choosing');
        while (true) {} // Terminate at this exact boundary, before any ticket or slot exists.
      }
      return result;
    };
    acquireBuildSlot({ dir: workerData, env: {} }).release();
  `, { eval: true, workerData: dir });
  function attempt(timeout) {
    return spawnSync(process.execPath, ['--input-type=module', '-e', `
      import fs from 'node:fs';
      import { acquireBuildSlot } from ${verifyUrl};
      fs.writeSync(1, 'started\\n');
      const guard = acquireBuildSlot({ dir: process.argv[1], env: {}, pollMs: 5 });
      guard.release();
      fs.writeSync(1, 'acquired\\n');
    `, dir], { encoding: 'utf8', timeout });
  }
  let timer;
  try {
    await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(new Error('worker did not enter Choosing')), 5000);
      worker.once('message', resolve);
      worker.once('error', reject);
    });
    const blocked = attempt(700);
    assert.equal(blocked.error?.code, 'ETIMEDOUT');
    assert.equal(blocked.stdout, 'started\n');
    assert.equal(blocked.stderr, '');
    assert.equal(fs.existsSync(path.join(dir, 'slot-0.lock')), false);
    await worker.terminate();
    const next = attempt(3000);
    assert.ifError(next.error);
    assert.equal(next.status, 0);
    assert.equal(next.stdout, 'started\nacquired\n');
    assert.equal(next.stderr, '');
    assert.equal(fs.existsSync(path.join(dir, 'slot-0.lock')), false);
  } finally {
    clearTimeout(timer);
    await worker.terminate();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

for (const outcome of ['vanished', 'still live', 'persistent error']) {
  test(`admission resolves sharing errors safely when a registration is ${outcome}`, () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-sharing-'));
    const peer = path.join(dir, '.admission-v2', `${process.pid}-peer`);
    fs.mkdirSync(path.join(peer, 't-9'), { recursive: true });
    const readdir = fs.readdirSync;
    const mkdir = fs.mkdirSync;
    const errors = ['EPERM', 'EACCES', 'EBUSY'];
    let reads = 0;
    let ticket;
    try {
      fs.readdirSync = (name, ...args) => {
        if (name === peer) {
          const code = errors[reads++] ?? (outcome === 'persistent error' ? 'EPERM' : null);
          if (code) throw Object.assign(new Error('registration sharing error'), { code });
          if (outcome === 'vanished') fs.rmSync(peer, { recursive: true, force: true });
        }
        return readdir(name, ...args);
      };
      fs.mkdirSync = (name, ...args) => {
        const result = mkdir(name, ...args);
        if (/^t-[0-9]+$/.test(path.basename(name))) {
          ticket = path.basename(name);
          if (outcome === 'still live') fs.rmSync(peer, { recursive: true, force: true });
        }
        return result;
      };
      const acquire = () => acquireBuildSlot({ dir, env: {}, pollMs: 5 });
      if (outcome === 'persistent error') {
        assert.throws(acquire, { code: 'EPERM' });
        assert.equal(ticket, undefined);
        assert.equal(fs.existsSync(path.join(peer, 't-9')), true);
      } else {
        const guard = acquire();
        guard.release();
        assert.equal(ticket, outcome === 'vanished' ? 't-1' : 't-10');
      }
      assert.ok(reads >= 4, 'retry all three sharing errors before proceeding or failing');
      assert.equal(fs.existsSync(path.join(dir, 'slot-0.lock')), false);
    } finally {
      fs.readdirSync = readdir;
      fs.mkdirSync = mkdir;
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
}

test('a Worker starts one cleanup helper across repeated busy polls', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-worker-poll-'));
  const worker = new Worker(`
    import childProcess from 'node:child_process';
    import { syncBuiltinESMExports } from 'node:module';
    import { parentPort, workerData } from 'node:worker_threads';
    const { acquireBuildSlot } = await import(${JSON.stringify(new URL('./verify.mjs', import.meta.url).href)});
    const owner = acquireBuildSlot({ dir: workerData, env: {} });
    const spawn = childProcess.spawn;
    let spawns = 0;
    childProcess.spawn = (...args) => { spawns += 1; return spawn(...args); };
    syncBuiltinESMExports();
    let waits = 0;
    try {
      const guard = acquireBuildSlot({
        dir: workerData, env: {}, reminderMs: 0, pollMs: 0,
        onWait() { if (++waits === 3) owner.release(); }, onAcquired() {},
      });
      const { slot } = guard;
      guard.release();
      parentPort.postMessage({ spawns, waits, slot });
    } finally {
      owner.release();
    }
  `, { eval: true, workerData: dir });
  let timer;
  try {
    let result;
    const exit = await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(new Error('worker or its cleanup helper did not exit')), 5000);
      worker.on('message', (message) => { result = message; });
      worker.once('error', reject);
      worker.once('exit', resolve);
    });
    assert.equal(exit, 0);
    assert.deepEqual(result, { spawns: 1, waits: 3, slot: 0 });
    assert.deepEqual(fs.readdirSync(path.join(dir, '.admission-v2')), []);
    assert.equal(fs.existsSync(path.join(dir, 'slot-0.lock')), false);
  } finally {
    clearTimeout(timer);
    await worker.terminate();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('a retirement error rolls back only the newly published slot', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-retire-'));
  const owner = acquireBuildSlot({ dir, env: {} });
  const rm = fs.rmSync;
  const nextSlot = path.join(dir, 'slot-1.lock');
  const retireError = Object.assign(new Error('cannot retire admission registration'), { code: 'EPERM' });
  try {
    const ownerPayload = fs.readFileSync(owner.slotPath, 'utf8');
    fs.rmSync = (name, ...args) => {
      if (path.dirname(name) === path.join(dir, '.admission-v2')) {
        assert.equal(JSON.parse(fs.readFileSync(nextSlot, 'utf8')).label, 'entrant');
        throw retireError;
      }
      return rm(name, ...args);
    };
    assert.throws(() => acquireBuildSlot({ dir, env: {}, slots: 2, label: 'entrant' }), (err) => err === retireError);
    assert.equal(fs.existsSync(nextSlot), false, 'the new owner never received a guard to release this slot');
    assert.equal(fs.readFileSync(owner.slotPath, 'utf8'), ownerPayload);
  } finally {
    fs.rmSync = rm;
    owner.release();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('verify usage exits without acquiring a slot or running the plan', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-verify-help-'));
  try {
    const result = spawnSync(process.execPath, ['scripts/verify.mjs', '--help'], {
      encoding: 'utf8', env: { ...process.env, AETHER_BUILD_SEMAPHORE_DIR: dir },
    });
    assert.equal(result.status, 2);
    assert.equal(result.stdout, '');
    assert.equal(result.stderr, 'uso: node scripts/verify.mjs quick|full|build|release|release-windows [-- <argumentos de cargo test>]\n');
    assert.deepEqual(fs.readdirSync(dir), []);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('npm test and quick run the same script-test files, so CI and quick never drift', () => {
  const pkg = JSON.parse(fs.readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  assert.deepEqual(pkg.scripts.test.split(/\s+/).slice(2), steps('quick')[2][1].slice(1));
});

test('extractFailedTests collects Rust and Node failing test names without duplicates', () => {
  const cargoOutput = [
    'running 3 tests',
    'test aether::edit::handoff_tests::every_handoff_tells_the_agent_how_to_leave_its_branch_ready_to_integrate ... FAILED',
    'test aether::tests::ok_case ... ok',
    'test aether::tests::project_tools_accept_any_path ... FAILED',
    '',
    'failures:',
    '    aether::edit::handoff_tests::every_handoff_tells_the_agent_how_to_leave_its_branch_ready_to_integrate',
    '    aether::tests::project_tools_accept_any_path',
    '',
    'test result: FAILED. 1 passed; 2 failed; 0 ignored',
  ].join('\n');
  assert.deepEqual(extractFailedTests(cargoOutput), [
    'aether::edit::handoff_tests::every_handoff_tells_the_agent_how_to_leave_its_branch_ready_to_integrate',
    'aether::tests::project_tools_accept_any_path',
  ]);

  const nodeOutput = [
    'ok 1 - passing test',
    'not ok 2 - fails on windows temp collision',
    '✖ another failing spec (12.3ms)',
  ].join('\n');
  assert.deepEqual(extractFailedTests(nodeOutput), [
    'fails on windows temp collision',
    'another failing spec',
  ]);
});

test('failure reports require complete capture and machine-readable failure counts', () => {
  const rust = [
    'test crate::first ... FAILED',
    'test crate::second ... FAILED',
    'failures:',
    '    crate::first',
    '    crate::second',
    'test result: FAILED. 7 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out',
  ].join('\n');
  assert.deepEqual(failureReport(rust, { status: 101, outputComplete: true }), {
    names: ['crate::first', 'crate::second'], complete: true,
  });
  assert.deepEqual(failureReport(rust, { status: 101, outputComplete: false }), { names: null, complete: false });
  assert.deepEqual(failureReport(rust.replace('2 failed', '3 failed'), { status: 101, outputComplete: true }), { names: null, complete: false });
  assert.deepEqual(failureReport('error: linker failed', { status: 101, outputComplete: true }), { names: null, complete: false });
  assert.deepEqual(failureReport(`${rust}\nerror: failed to compile another test target`, { status: 101, outputComplete: true }), { names: null, complete: false });
  assert.deepEqual(failureReport('test result: ok. 2 passed; 0 failed; 0 ignored', { status: 0, outputComplete: true }), {
    names: [], complete: true,
  });
});

test('Compute failure reports accept only exact Rust, TAP, or Node spec evidence and fail closed otherwise', () => {
  const rust = [
    'test crate::one ... FAILED',
    'failures:',
    '    crate::one',
    'test result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out',
    'error: 1 target failed: aether',
  ].join('\n');
  assert.deepEqual(computeFailureReport(rust, { status: 101, outputComplete: true }), { names: ['crate::one'], complete: true });
  assert.deepEqual(computeFailureReport(rust, { status: 101, outputComplete: true, testScope: 'src_tauri' }),
    { names: ['src_tauri::crate::one'], complete: true });
  assert.deepEqual(computeFailureReport(rust, { status: 101, outputComplete: true, testScope: 'aether_worktrees' }),
    { names: ['aether_worktrees::crate::one'], complete: true }, 'identical inner names stay distinct by suite');
  assert.deepEqual(computeFailureReport(rust, { status: 101, outputComplete: true, testScope: 'not-a-suite' }), { names: null, complete: false });

  const tap = [
    'TAP version 13', 'ok 1 - alpha', 'not ok 2 - fails on Windows', '  ---',
    "  failureType: 'testCodeFailure'", "  code: 'ERR_ASSERTION'", '  ...',
    'ok 3 - omega', '1..3', '# tests 3', '# suites 0', '# pass 2', '# fail 1',
    '# cancelled 0', '# skipped 0', '# todo 0', '# duration_ms 3.50',
  ].join('\n');
  assert.deepEqual(computeFailureReport(tap, { status: 1, outputComplete: true }), { names: ['fails on Windows'], complete: true });
  assert.deepEqual(computeFailureReport(tap, { status: 1, outputComplete: true, testScope: 'npm' }),
    { names: ['npm::fails on Windows'], complete: true });

  const spec = [
    '✔ alpha (1.0ms)', '✖ fails on Linux (2.0ms)', '✔ omega (3.0ms)',
    'ℹ tests 3', 'ℹ suites 0', 'ℹ pass 2', 'ℹ fail 1',
    'ℹ cancelled 0', 'ℹ skipped 0', 'ℹ todo 0', 'ℹ duration_ms 9.0',
    '✖ failing tests:', 'test at scripts/test.cjs:2:1', '✖ fails on Linux (2.0ms)',
    '  AssertionError [ERR_ASSERTION]: broken',
  ].join('\n');
  assert.deepEqual(computeFailureReport(spec, { status: 1, outputComplete: true }), { names: ['fails on Linux'], complete: true });

  const unknown = { names: null, complete: false };
  assert.deepEqual(computeFailureReport(rust.replace('FAILED.', 'ok.'), { status: 0, outputComplete: true, testScope: 'src_tauri' }),
    { names: null, complete: false }, 'a passing exit cannot contradict a failed summary');
  assert.deepEqual(computeFailureReport('ordinary successful output', { status: 0, outputComplete: true, testScope: 'src_tauri' }),
    { names: [], complete: true });
  for (const inconsistent of [
    tap.replace('ERR_ASSERTION', 'ERR_TEST_FAILURE'), tap.replace('testCodeFailure', 'cancelledByParent'),
    tap.replace('not ok 2', 'not ok 8'), tap.replace('# cancelled 0', '# cancelled 1'),
    spec.replace('ERR_ASSERTION', 'ERR_TEST_FAILURE'), spec.replace('✖ fails on Linux', '✖ different'),
    spec.replace('ℹ cancelled 0', 'ℹ cancelled 1'), spec.replace('✔ alpha (1.0ms)', ''),
    `${tap}\n${rust}`, `${spec}\n# fail 1`,
  ]) assert.deepEqual(computeFailureReport(inconsistent, { status: 1, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(rust, { status: 101, outputComplete: true, program: 'npm' }), unknown);
  assert.deepEqual(computeFailureReport(tap, { status: 1, outputComplete: true, program: 'cargo' }), unknown);
  assert.deepEqual(computeFailureReport(tap + '\nnpm ERR! lifecycle failed', { status: 1, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(rust + '\nerror[E0123]: compiler error', { status: 101, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(tap.replace('# fail 1', '# fail 2'), { status: 1, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(tap.replace('not ok 2 - fails on Windows', 'not ok 2 - fails on Windows\nnot ok 2 - duplicate'), { status: 1, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(`${rust}\nerror: could not compile target`, { status: 101, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(`${rust}\nerror: failed to write: No space left on device`, { status: 101, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(`${rust}\nerror: process timed out`, { status: 101, outputComplete: true }), unknown);
  assert.deepEqual(computeFailureReport(tap, { status: 1, outputComplete: false }), unknown);
  assert.deepEqual(computeFailureReport('process terminated without a test summary', { status: 1, outputComplete: true }), unknown);
});

test('Compute test identity scopes only exact known full-suite steps and preserves ordinary plans', () => {
  const plan = steps('full', [], true);
  const names = plan.map((step) => computeTestScope(...step));
  assert.deepEqual(names, ['src_tauri', 'aether_worktrees', 'aether_desktop', 'aether_run', 'npm', ...(process.platform === 'linux' ? ['aether_node'] : [])]);
  assert.equal(computeTestScope('cargo', ['test', '--locked', '--no-fail-fast', '--manifest-path', '../unknown/Cargo.toml'], '.'), null);
  assert.equal(computeTestScope('cargo', ['test'], 'src-tauri'), null);
  assert.equal(computeTestScope('npm', ['test'], '.'), 'npm');
  assert.equal(computeTestScope('npm.cmd', ['test'], '.'), 'npm');
  assert.equal(computeTestScope('npm', ['test', '--', 'filter'], '.'), null);
});

test('Compute profile is not inherited by per-step test or build children', () => {
  assert.deepEqual(stepEnvironment({ PATH: 'tools', aether_compute_checks: '1' }, 'npm', ['test'], 'win32'), { PATH: 'tools' });
  assert.deepEqual(stepEnvironment({ PATH: 'tools', AETHER_COMPUTE_CHECKS: '1' }, 'cargo', ['test'], 'win32'), {
    PATH: 'tools', RUST_TEST_THREADS: '2',
  });
});

test('writeVerifyReceipt persists HEAD-bound verification status under git dir and skips build', () => {
  const repo = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-verify-receipt-'));
  try {
    spawnSync('git', ['init', '-b', 'main'], { cwd: repo, stdio: 'ignore' });
    spawnSync('git', ['config', 'user.email', 'test@example.com'], { cwd: repo, stdio: 'ignore' });
    spawnSync('git', ['config', 'user.name', 'Test'], { cwd: repo, stdio: 'ignore' });
    fs.writeFileSync(path.join(repo, 'a.txt'), 'hello\n');
    spawnSync('git', ['add', 'a.txt'], { cwd: repo, stdio: 'ignore' });
    spawnSync('git', ['commit', '-m', 'init'], { cwd: repo, stdio: 'ignore' });
    const head = spawnSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).stdout.trim();

    assert.equal(writeVerifyReceipt(repo, { level: 'build', passed: true, failedTests: [] }), null);
    const written = writeVerifyReceipt(repo, {
      level: 'full',
      passed: false,
      failedTests: ['aether::tests::failing_one'],
      failedTestsComplete: true,
      outputComplete: true,
      allStepsRun: true,
      startHead: head,
      filtered: false,
    });
    assert.ok(written);
    const data = JSON.parse(fs.readFileSync(written, 'utf8'));
    assert.equal(data.commit, head);
    assert.equal(data.dirty, false);
    assert.equal(data.level, 'full');
    assert.equal(data.passed, false);
    assert.deepEqual(data.failedTests, ['aether::tests::failing_one']);
    assert.equal(data.failedTestsComplete, true);
    assert.equal(data.computeTestScope, undefined, 'legacy/unscoped verification remains unchanged');
    assert.equal(typeof data.finishedAt, 'number');
    const scoped = writeVerifyReceipt(repo, {
      level: 'full', passed: true, failedTests: [], failedTestsComplete: true, outputComplete: true,
      allStepsRun: true, startHead: head, filtered: false, computeTestScope: 'crate-v1',
    });
    assert.equal(JSON.parse(fs.readFileSync(scoped, 'utf8')).computeTestScope, 'crate-v1');
    const unknownScope = writeVerifyReceipt(repo, {
      level: 'full', passed: true, failedTests: [], failedTestsComplete: true, outputComplete: true,
      allStepsRun: true, startHead: head, filtered: false, computeTestScope: 'crate-v2',
    });
    assert.equal(JSON.parse(fs.readFileSync(unknownScope, 'utf8')).computeTestScope, undefined);
    const filteredScope = writeVerifyReceipt(repo, {
      level: 'full', passed: true, failedTests: [], failedTestsComplete: true, outputComplete: true,
      allStepsRun: true, startHead: head, filtered: true, computeTestScope: 'crate-v1',
    });
    assert.equal(JSON.parse(fs.readFileSync(filteredScope, 'utf8')).computeTestScope, undefined);
    for (const [startHead, filtered, completeRun] of [[head, false, true], [head, true, false], [null, false, false], ['stale', false, false]]) {
      const file = writeVerifyReceipt(repo, { level: 'full', passed: true, startHead, filtered, outputComplete: true, allStepsRun: true, failedTestsComplete: true, failedTests: [] });
      assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).completeRun, completeRun);
    }
    const unknownFile = writeVerifyReceipt(repo, { level: 'full', passed: false, startHead: head, filtered: false, outputComplete: false, allStepsRun: true, failedTests: null });
    const unknown = JSON.parse(fs.readFileSync(unknownFile, 'utf8'));
    assert.equal(unknown.failedTests, null);
    assert.equal(unknown.failedTestsComplete, false);
    assert.equal(unknown.completeRun, false, 'legacy readers must not treat an unknown list as a complete empty list');
  } finally {
    fs.rmSync(repo, { recursive: true, force: true });
  }
});
