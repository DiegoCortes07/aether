import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { acquireBuildSlot, environment, isPidAlive, semaphoreDir, semaphoreSlots, steps, tempDir } from './verify.mjs';

test('quick type-checks both crates and runs the script tests; full runs every test of both and npm test', () => {
  const quick = steps('quick');
  assert.deepEqual(quick[0], ['cargo', ['check', '--lib', '--tests'], 'src-tauri']);
  const full = steps('full', ['--lib', 'aether::dispatch']);
  assert.deepEqual(full[0], ['cargo', ['test', '--lib', 'aether::dispatch'], 'src-tauri']);
  assert.deepEqual(quick[1], ['cargo', ['check', '--manifest-path', 'crates/aether-worktrees/Cargo.toml', '--all-targets'], '.']);
  assert.deepEqual(full[1], ['cargo', ['test', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.']);
  assert.equal(quick.length, 3);
  assert.equal(full.length, 3);
  // Quick runs the script tests with node; full runs them through `npm test`, as CI does.
  assert.deepEqual(quick[2], ['node', ['--test', 'scripts/aether-profile-extension.test.cjs', 'scripts/verify.test.mjs', 'scripts/aether-compare.test.mjs', 'scripts/capture-fixtures.test.mjs', 'scripts/live-browser.test.cjs', 'scripts/npm-wrapper.test.mjs'], '.']);
  assert.deepEqual(full[2][1], ['test']);
  const build = steps('build');
  assert.deepEqual(build, [
    ['cargo', ['build'], 'src-tauri'],
    ['cargo', ['build', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'],
  ]);
  assert.equal(steps('other'), null);
});

test('the main crate runs from src-tauri, where cargo reads the fast linker config', () => {
  for (const level of ['quick', 'full', 'build']) assert.equal(steps(level)[0][2], 'src-tauri');
});

test('the temp folder is next to the checkout, never inside it', () => {
  const checkout = path.join(path.sep, 'work', 'repo');
  assert.equal(tempDir(checkout), path.join(path.sep, 'work', '.aether-test-temp'));
});

test('sccache is used when it is installed and nothing chose a wrapper, and the temp folder is set three ways', () => {
  const env = environment({ PATH: 'x' }, '/t', () => true);
  assert.deepEqual([env.TEMP, env.TMP, env.TMPDIR, env.RUSTC_WRAPPER], ['/t', '/t', '/t', 'sccache']);
  assert.equal(environment({}, '/t', () => false).RUSTC_WRAPPER, undefined, 'not installed: plain rustc');
  assert.equal(environment({ RUSTC_WRAPPER: 'other' }, '/t', () => true).RUSTC_WRAPPER, 'other', 'a chosen wrapper is kept');
  const held = environment({ PATH: 'x' }, '/t', () => true, '/sem/slot-0.lock');
  assert.equal(held.AETHER_BUILD_SEMAPHORE_HELD, '/sem/slot-0.lock');
  assert.equal(held.RUSTC_WRAPPER, 'sccache');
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
    assert.equal(guard.heldEnvValue, guard.slotPath);
    assert.equal(fs.existsSync(guard.slotPath), true);

    const payload = JSON.parse(fs.readFileSync(guard.slotPath, 'utf8'));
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
    fs.writeFileSync(slotPath, JSON.stringify({ pid: deadPid, startedAt: 1, label: 'crashed-agent' }));

    const waits = [];
    const guard = acquireBuildSlot({
      dir,
      slots: 1,
      label: 'fresh-run',
      env: {},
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

test('build semaphore skips acquisition when AETHER_BUILD_SEMAPHORE_HELD is already set', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-sem-reentrant-'));
  try {
    const outer = acquireBuildSlot({ dir, slots: 1, label: 'outer', env: {} });
    try {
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

test('npm test and quick run the same script-test files, so CI and quick never drift', () => {
  const pkg = JSON.parse(fs.readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  assert.deepEqual(pkg.scripts.test.split(/\s+/).slice(2), steps('quick')[2][1].slice(1));
});
