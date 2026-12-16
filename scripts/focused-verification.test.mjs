import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { lstat, mkdtemp, mkdir, readFile, readdir, symlink, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { selectTests, runFocused } from './focused-verification.mjs';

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

test('focus CLI passes only affected test paths and never treats unknown input as a pass', async () => {
  const { root } = await project();
  const cli = fileURLToPath(new URL('./focus.mjs', import.meta.url));
  const run = () => spawnSync(process.execPath, [cli, 'HEAD', '--', process.execPath, '-e',
    'process.stdout.write(JSON.stringify(process.argv.slice(1)))'], { cwd: root, encoding: 'utf8' });
  await writeFile(path.join(root, 'src.js'), 'changed');
  const result = run();
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), ['one.test.js']);
  await writeFile(path.join(root, 'unknown'), 'changed');
  assert.equal(run().status, 2);
});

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

test('runFocused reuses only a matching successful opt-in pure command', async () => {
  const { root } = await project();
  const executable = path.join(scratch, `tool-${++serial}.exe`);
  await writeFile(executable, 'test executable identity');
  const inputs = ['src.js', 'dep.js', 'one.test.js', 'two.test.js', '.aether/test-map.json'];
  const mapPath = path.join(root, '.aether', 'test-map.json');
  const map = JSON.parse(await readFile(mapPath, 'utf8'));
  map.reusableCommands = [{ id: 'unit-one', command: executable, args: ['--test'], appendTests: true, inputs, dependencies: ['dep.js'], pure: true }];
  await writeFile(mapPath, JSON.stringify(map));
  const cacheDir = path.join(scratch, 'cache');
  let executions = 0;
  const options = {
    root, command: executable, args: ['--test', 'one.test.js'], env: { NODE_ENV: 'test', TOKEN: 'never-store-this-secret' }, cacheDir,
    execute: async () => { executions++; return 0; },
  };
  assert.deepEqual(await runFocused(options), { status: 0, reused: false });
  assert.deepEqual(await runFocused(options), { status: 0, reused: true });
  assert.equal(executions, 1);
  assert.deepEqual(await runFocused({ ...options, env: { ...options.env, TOKEN: 'different-environment' } }), { status: 0, reused: false });
  assert.equal(executions, 2);
  const cacheFiles = await readdir(cacheDir);
  for (const file of cacheFiles) assert.equal((await readFile(path.join(cacheDir, file), 'utf8')).includes('never-store-this-secret'), false);
  assert.deepEqual(await runFocused({ ...options, args: ['--test', 'unmapped.test.js'] }), { status: 0, reused: false });
  assert.equal(executions, 3);
  await writeFile(path.join(root, 'unmapped.txt'), 'all project inputs count');
  assert.deepEqual(await runFocused(options), { status: 0, reused: false });
  assert.equal(executions, 4);
  await writeFile(path.join(root, '.gitignore'), '.hidden-input\n');
  await writeFile(path.join(root, '.hidden-input'), 'ignored but still hashed');
  assert.deepEqual(await runFocused(options), { status: 0, reused: false });
  assert.equal(executions, 5);
  for (const file of ['src.js', 'dep.js', 'package-lock.json', 'settings.toml']) {
    await writeFile(path.join(root, file), 'new input');
    assert.deepEqual(await runFocused(options), { status: 0, reused: false });
    assert.deepEqual(await runFocused(options), { status: 0, reused: true });
  }
  await writeFile(executable, 'replacement runtime');
  assert.deepEqual(await runFocused(options), { status: 0, reused: false });
});

test('runFocused never caches failure or executes an undeclared command', async () => {
  const { root } = await project();
  const executable = path.join(scratch, `tool-${++serial}.exe`);
  await writeFile(executable, 'test executable identity');
  const mapPath = path.join(root, '.aether', 'test-map.json');
  const map = JSON.parse(await readFile(mapPath, 'utf8'));
  map.reusableCommands = [{ id: 'unit-one', command: executable, args: [], inputs: ['src.js'], dependencies: [], pure: true }];
  await writeFile(mapPath, JSON.stringify(map));
  const cacheDir = path.join(scratch, 'cache-failure');
  let executions = 0;
  const options = { root, command: executable, args: [], env: {}, cacheDir,
    execute: async () => { executions++; return 1; } };
  assert.deepEqual(await runFocused(options), { status: 1, reused: false });
  assert.deepEqual(await runFocused(options), { status: 1, reused: false });
  assert.equal(executions, 2);
  assert.equal((await runFocused({ ...options, command: path.join(root, 'src.js') })).status, 1);
});

test('runFocused invalidates reuse when the project changes during execution', async () => {
  const { root } = await project();
  const executable = path.join(scratch, `tool-${++serial}.exe`);
  await writeFile(executable, 'test executable identity');
  const mapPath = path.join(root, '.aether', 'test-map.json');
  const map = JSON.parse(await readFile(mapPath, 'utf8'));
  map.reusableCommands = [{ id: 'unit-one', command: executable, args: [], inputs: ['src.js'], dependencies: [], pure: true }];
  await writeFile(mapPath, JSON.stringify(map));
  const cacheDir = path.join(scratch, 'cache-race');
  const first = await runFocused({ root, command: executable, args: [], env: {}, cacheDir,
    execute: async () => { await writeFile(path.join(root, 'src.js'), 'changed during command'); return 0; } });
  assert.deepEqual(first, { status: 0, reused: false });
  const second = await runFocused({ root, command: executable, args: [], env: {}, cacheDir,
    execute: async () => 0 });
  assert.deepEqual(second, { status: 0, reused: false });
});

test('runFocused reuses through Windows path aliases and refuses aliased cache inside the project', { skip: process.platform !== 'win32' }, async () => {
  const aliasBase = await mkdtemp(path.join(scratch, 'runneradmin-alias-'));
  const { root } = await project();
  const realExecutable = path.join(aliasBase, `tool-${++serial}.exe`);
  await writeFile(realExecutable, 'windows alias executable');
  const shortQuery = spawnSync('cmd', ['/c', 'for', '%I', 'in', `(${aliasBase})`, 'do', '@echo', '%~sI'], { encoding: 'utf8' });
  const shortBase = shortQuery.status === 0 ? shortQuery.stdout.trim() : '';
  const variants = [];
  if (shortBase && shortBase !== aliasBase) variants.push(shortBase);
  const flippedDrive = aliasBase[0] === aliasBase[0].toUpperCase()
    ? `${aliasBase[0].toLowerCase()}${aliasBase.slice(1)}`
    : `${aliasBase[0].toUpperCase()}${aliasBase.slice(1)}`;
  variants.push(flippedDrive);
  const mapPath = path.join(root, '.aether', 'test-map.json');
  for (let index = 0; index < variants.length; index++) {
    const base = variants[index];
    const aliasedExecutable = path.join(base, path.basename(realExecutable));
    const aliasedCache = path.join(base, `cache-${index}`);
    const map = JSON.parse(await readFile(mapPath, 'utf8'));
    map.reusableCommands = [{ id: `alias-${index}`, command: aliasedExecutable, args: [], inputs: ['src.js'], dependencies: [], pure: true }];
    await writeFile(mapPath, JSON.stringify(map));
    let executions = 0;
    const options = {
      root, command: aliasedExecutable, args: [], env: { NODE_ENV: 'test' }, cacheDir: aliasedCache,
      execute: async () => { executions++; return 0; },
    };
    assert.deepEqual(await runFocused(options), { status: 0, reused: false });
    assert.deepEqual(await runFocused(options), { status: 0, reused: true });
    assert.equal(executions, 1);
  }
  const rootShortQuery = spawnSync('cmd', ['/c', 'for', '%I', 'in', `(${root})`, 'do', '@echo', '%~sI'], { encoding: 'utf8' });
  const aliasedRoot = rootShortQuery.status === 0 && rootShortQuery.stdout.trim()
    ? rootShortQuery.stdout.trim()
    : `${root[0].toLowerCase()}${root.slice(1)}`;
  const insideCache = path.join(aliasedRoot, 'must-not-be-created', 'cache');
  const map = JSON.parse(await readFile(mapPath, 'utf8'));
  map.reusableCommands = [{ id: 'inside-alias', command: realExecutable, args: [], inputs: ['src.js'], dependencies: [], pure: true }];
  await writeFile(mapPath, JSON.stringify(map));
  let insideExecutions = 0;
  const insideOptions = {
    root, command: realExecutable, args: [], env: {}, cacheDir: insideCache,
    execute: async () => { insideExecutions++; return 0; },
  };
  assert.deepEqual(await runFocused(insideOptions), { status: 0, reused: false });
  assert.deepEqual(await runFocused(insideOptions), { status: 0, reused: false });
  assert.equal(insideExecutions, 2);
  await assert.rejects(lstat(path.join(root, 'must-not-be-created')), { code: 'ENOENT' });
});

test('runFocused refuses reuse when command or cacheDir traverses a symlink or junction', async t => {
  const { root } = await project();
  const realDir = path.join(scratch, `real-dir-${++serial}`);
  const linkDir = path.join(scratch, `link-dir-${++serial}`);
  await mkdir(realDir, { recursive: true });
  try {
    await symlink(realDir, linkDir, process.platform === 'win32' ? 'junction' : 'dir');
  } catch (error) {
    if (error.code === 'EPERM' || error.code === 'EACCES') {
      t.skip(`symlink creation not permitted in this environment (${error.code})`);
      return;
    }
    throw error;
  }
  const realExecutable = path.join(realDir, `tool-${++serial}.exe`);
  const linkedExecutable = path.join(linkDir, path.basename(realExecutable));
  await writeFile(realExecutable, 'symlink target executable');
  const mapPath = path.join(root, '.aether', 'test-map.json');
  const map = JSON.parse(await readFile(mapPath, 'utf8'));
  map.reusableCommands = [
    { id: 'linked-cmd', command: linkedExecutable, args: [], inputs: ['src.js'], dependencies: [], pure: true },
    { id: 'real-cmd', command: realExecutable, args: [], inputs: ['src.js'], dependencies: [], pure: true },
  ];
  await writeFile(mapPath, JSON.stringify(map));
  const safeCache = path.join(scratch, `safe-cache-${++serial}`);
  let cmdRuns = 0;
  const cmdOptions = {
    root, command: linkedExecutable, args: [], env: {}, cacheDir: safeCache,
    execute: async () => { cmdRuns++; return 0; },
  };
  assert.deepEqual(await runFocused(cmdOptions), { status: 0, reused: false });
  assert.deepEqual(await runFocused(cmdOptions), { status: 0, reused: false });
  assert.equal(cmdRuns, 2);

  const linkedCache = path.join(linkDir, 'nested-cache');
  let cacheRuns = 0;
  const cacheOptions = {
    root, command: realExecutable, args: [], env: {}, cacheDir: linkedCache,
    execute: async () => { cacheRuns++; return 0; },
  };
  assert.deepEqual(await runFocused(cacheOptions), { status: 0, reused: false });
  assert.deepEqual(await runFocused(cacheOptions), { status: 0, reused: false });
  assert.equal(cacheRuns, 2);
  await assert.rejects(lstat(path.join(realDir, 'nested-cache')), { code: 'ENOENT' });
});
