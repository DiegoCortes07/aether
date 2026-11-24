import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { environment, steps, tempDir } from './verify.mjs';

test('quick type-checks both crates and runs the standalone script tests; full runs every test of both and the UI suite', () => {
  const quick = steps('quick');
  assert.deepEqual(quick[0], ['cargo', ['check', '--lib', '--tests'], 'src-tauri']);
  const full = steps('full', ['--lib', 'aether::dispatch']);
  assert.deepEqual(full[0], ['cargo', ['test', '--lib', 'aether::dispatch'], 'src-tauri']);
  assert.deepEqual(quick[1], ['cargo', ['check', '--manifest-path', 'crates/aether-worktrees/Cargo.toml', '--all-targets'], '.']);
  assert.deepEqual(full[1], ['cargo', ['test', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.']);
  assert.equal(quick.length, 3);
  assert.equal(full.length, 3);
  // The UI suite needs a fixture the Rust suite writes: only full, which ran it just before, includes it.
  assert.deepEqual(quick[2], ['node', ['--test', 'scripts/aether-profile-extension.test.cjs', 'scripts/verify.test.mjs'], '.']);
  assert.deepEqual(full[2][1], ['test']);
  assert.equal(steps('other'), null);
});

test('the main crate runs from src-tauri, where cargo reads the fast linker config', () => {
  for (const level of ['quick', 'full']) assert.equal(steps(level)[0][2], 'src-tauri');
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
});
