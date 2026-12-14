import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtemp, mkdir, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { rm } from 'node:fs/promises';
import { selectTests } from './focused-verification.mjs';

const scratch = await mkdtemp(path.join(os.tmpdir(), 'aether-focused-test-'));
after(() => rm(scratch, { recursive: true, force: true }));
let serial = 0;

async function project() {
  const root = path.join(scratch, `project-${++serial}`);
  await mkdir(root, { recursive: true });
  const git = (...args) => {
    const result = spawnSync('git', ['-C', root, ...args], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout;
  };
  git('init', '-q');
  git('config', 'user.email', 'focused@example.invalid');
  git('config', 'user.name', 'Focused Test');
  await writeFile(path.join(root, 'src.js'), 'export const value = 1;\n');
  await writeFile(path.join(root, 'dep.js'), 'export const dep = 1;\n');
  await writeFile(path.join(root, 'one.test.js'), 'assert.equal(1, 1);\n');
  await writeFile(path.join(root, 'two.test.js'), 'assert.equal(2, 2);\n');
  await mkdir(path.join(root, '.aether'), { recursive: true });
  await writeFile(path.join(root, '.aether', 'test-map.json'), JSON.stringify({
    version: 1,
    files: {
      'src.js': { dependencies: ['dep.js'], tests: ['one.test.js'] },
      'dep.js': { dependencies: [], tests: ['two.test.js'] },
      'one.test.js': { dependencies: [], tests: [] },
      'two.test.js': { dependencies: [], tests: [] },
    },
  }));
  git('add', '-A');
  git('commit', '-qm', 'base');
  return { root, git };
}

test('selectTests maps a transitive dependency change to sorted tests', async () => {
  const { root } = await project();
  await writeFile(path.join(root, 'dep.js'), 'export const dep = 2;\n');
  assert.deepEqual(await selectTests(root, 'HEAD'), ['one.test.js', 'two.test.js']);
});

test('selectTests includes known untracked changes and returns [] for no changes', async () => {
  const { root } = await project();
  assert.deepEqual(await selectTests(root, 'HEAD'), []);
  await writeFile(path.join(root, 'src.js'), 'export const value = 2;\n');
  assert.deepEqual(await selectTests(root, 'HEAD'), ['one.test.js']);
});

test('selectTests resolves deleted and renamed files, and falls back for unknown paths', async () => {
  const { root } = await project();
  const { rm, rename } = await import('node:fs/promises');
  await rm(path.join(root, 'dep.js'));
  assert.deepEqual(await selectTests(root, 'HEAD'), ['one.test.js', 'two.test.js']);
  await rename(path.join(root, 'src.js'), path.join(root, 'renamed.js'));
  assert.equal(await selectTests(root, 'HEAD'), null);
  await writeFile(path.join(root, 'unmapped.txt'), 'unknown');
  assert.equal(await selectTests(root, 'HEAD'), null);
});

test('selectTests fails closed when the opt-in map is missing or malformed', async () => {
  const { root } = await project();
  await writeFile(path.join(root, '.aether', 'test-map.json'), '{');
  assert.equal(await selectTests(root, 'HEAD'), null);
});
