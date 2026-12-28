import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { PRODUCT_NAMES, parseArguments, stageDistribution } from './compute-node-stage.mjs';
import { TARGETS } from './npm-stage.mjs';

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'compute-node-stage-test-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const repoRoot = path.join(root, 'repo');
  const binDir = path.join(root, 'input-bins');
  const outDir = path.join(root, 'staged-output');
  fs.mkdirSync(binDir);
  fs.mkdirSync(path.join(repoRoot, 'scripts'), { recursive: true });
  fs.mkdirSync(path.join(repoRoot, 'docs'), { recursive: true });
  fs.mkdirSync(path.join(repoRoot, 'src-tauri'), { recursive: true });
  fs.mkdirSync(path.join(repoRoot, 'npm', 'aether', 'bin'), { recursive: true });
  fs.mkdirSync(path.join(repoRoot, 'npm', TARGETS['linux-x64'].dir), { recursive: true });
  fs.writeFileSync(path.join(repoRoot, 'scripts', 'claude-statusline.mjs'), 'asset\n');
  fs.writeFileSync(path.join(repoRoot, 'docs', 'claude-code-hooks.json'), '{}\n');
  fs.writeFileSync(path.join(repoRoot, 'src-tauri', 'Cargo.toml'), '[package]\nname="fixture"\nversion="7.8.9"\n');
  fs.writeFileSync(path.join(repoRoot, 'npm', 'aether', 'bin', 'aether.js'), 'wrapper\n');
  fs.writeFileSync(path.join(repoRoot, 'npm', 'aether', 'package.json'), JSON.stringify({
    name: '@diegocortes07/aether', version: '1.0.0', optionalDependencies: { '@diegocortes07/aether-linux-x64': '1.0.0' },
  }));
  fs.writeFileSync(path.join(repoRoot, 'npm', TARGETS['linux-x64'].dir, 'package.json'), JSON.stringify({
    name: '@diegocortes07/aether-linux-x64', version: '1.0.0', files: TARGETS['linux-x64'].binaries.map((name) => `bin/${name}`),
  }));
  for (const name of PRODUCT_NAMES) fs.writeFileSync(path.join(binDir, name), `fixture binary ${name}\n`);
  return { root, repoRoot, binDir, outDir };
}

const linuxFixture = { skip: process.platform !== 'linux' || process.arch !== 'x64' };
const inspect = () => ({ imageValid: true, eligible: true, abi: { status: 'passed', maximum: '2.34', error: null }, error: null });

test('CLI accepts only two explicit absolute path options and rejects extras or duplicates', () => {
  const binDir = path.resolve('absolute', 'bins');
  const outDir = path.resolve('absolute', 'out');
  assert.deepEqual(parseArguments(['--bin-dir', binDir, '--out', outDir]), { binDir, outDir });
  for (const argv of [
    [], ['--bin-dir', 'relative', '--out', '/out'], ['--bin-dir', '/bins'],
    ['--bin-dir', '/bins', '--out', '/out', '--target', 'linux-x64'],
    ['--bin-dir', '/bins', '--bin-dir', '/again', '--out', '/out'],
  ]) assert.throws(() => parseArguments(argv), /invalid_arguments/);
});

test('staging writes only fixed Linux products, explicit node allowlist, executable modes and verified sums', linuxFixture, (t) => {
  const f = fixture(t);
  const inspected = [];
  const result = stageDistribution({ ...f, inspectProduct: (file, platform) => { inspected.push([path.basename(file), platform]); return inspect(); } });
  assert.equal(result.version, '7.8.9');
  assert.deepEqual(inspected.map(([name]) => name).sort(), [...PRODUCT_NAMES].sort());
  const packageBin = path.join(result.packageDir, 'bin');
  const packageJson = JSON.parse(fs.readFileSync(path.join(result.packageDir, 'package.json'), 'utf8'));
  assert.ok(packageJson.files.includes('bin/aether-node'));
  assert.ok(packageJson.files.includes('bin/SHA256SUMS.txt'));
  for (const folder of [result.rawBinDir, packageBin]) {
    const entries = fs.readdirSync(folder).sort();
    assert.deepEqual(entries, [...PRODUCT_NAMES, 'SHA256SUMS.txt'].sort());
    const sums = fs.readFileSync(path.join(folder, 'SHA256SUMS.txt'), 'utf8').trim().split('\n');
    assert.equal(sums.length, 6);
    for (const name of PRODUCT_NAMES) {
      const file = path.join(folder, name);
      assert.equal(fs.statSync(file).mode & 0o777, 0o755);
      const digest = createHash('sha256').update(fs.readFileSync(file)).digest('hex');
      assert.ok(sums.includes(`${digest}  ${name}`));
    }
  }
  const sums = fs.readFileSync(path.join(result.rawBinDir, 'SHA256SUMS.txt'));
  assert.deepEqual(sums, fs.readFileSync(path.join(packageBin, 'SHA256SUMS.txt')));
  assert.equal(fs.readFileSync(path.join(f.outDir, 'COMPLETE.txt'), 'utf8'),
    `aether-compute-node-stage/v1\nversion=7.8.9\nsha256sums=${createHash('sha256').update(sums).digest('hex')}\n`);
  assert.equal(fs.readdirSync(f.binDir).length, 6);
  assert.equal(fs.existsSync(path.join(f.repoRoot, 'npm', TARGETS['linux-x64'].dir, 'bin')), false);
});

test('an invalid or changed product leaves no completion marker and never replaces the input', linuxFixture, (t) => {
  const f = fixture(t);
  const before = fs.readFileSync(path.join(f.binDir, 'aether-tui'));
  assert.throws(() => stageDistribution({ ...f, inspectProduct: (file) => {
    if (path.basename(file) === 'aether-observer') return { imageValid: true, eligible: false, abi: { status: 'failed', error: 'glibc_version_exceeds_limit' }, error: 'glibc_version_exceeds_limit' };
    return inspect();
  } }), /invalid_product/);
  assert.equal(fs.existsSync(path.join(f.outDir, 'COMPLETE.txt')), false);
  assert.deepEqual(fs.readFileSync(path.join(f.binDir, 'aether-tui')), before);
});

test('an input that changes during inspection is rejected before an output root is created', linuxFixture, (t) => {
  const f = fixture(t);
  const file = path.join(f.binDir, 'aether-tui');
  const original = fs.readFileSync(file);
  assert.throws(() => stageDistribution({ ...f, inspectProduct: (input) => {
    if (path.basename(input) === 'aether-tui') fs.writeFileSync(input, 'changed during check');
    return inspect();
  } }), /product_changed/);
  fs.writeFileSync(file, original);
  assert.equal(fs.existsSync(f.outDir), false);
});

test('unsafe symlink inputs and existing output destinations are refused without overwrite', linuxFixture, (t) => {
  const f = fixture(t);
  const badBinDir = path.join(f.root, 'linked-bins');
  fs.symlinkSync(f.binDir, badBinDir, 'dir');
  assert.throws(() => stageDistribution({ ...f, binDir: badBinDir, inspectProduct: inspect }), /unsafe_path/);
  const linkedProduct = path.join(f.binDir, 'aether-tui');
  const realProduct = path.join(f.root, 'aether-tui.real');
  fs.renameSync(linkedProduct, realProduct);
  fs.symlinkSync(realProduct, linkedProduct);
  assert.throws(() => stageDistribution({ ...f, inspectProduct: inspect }), /unsafe_product/);
  fs.unlinkSync(linkedProduct);
  fs.renameSync(realProduct, linkedProduct);
  fs.mkdirSync(f.outDir);
  fs.writeFileSync(path.join(f.outDir, 'keep'), 'keep');
  assert.throws(() => stageDistribution({ ...f, inspectProduct: inspect }), /output_exists/);
  assert.equal(fs.readFileSync(path.join(f.outDir, 'keep'), 'utf8'), 'keep');
});

test('a staging error after copies does not advertise a completed package', linuxFixture, (t) => {
  const f = fixture(t);
  const manifest = path.join(f.repoRoot, 'npm', TARGETS['linux-x64'].dir, 'package.json');
  const bad = JSON.parse(fs.readFileSync(manifest, 'utf8'));
  bad.files.pop();
  fs.writeFileSync(manifest, JSON.stringify(bad));
  assert.throws(() => stageDistribution({ ...f, inspectProduct: inspect }), /npm_stage_manifest_mismatch/);
  assert.equal(fs.existsSync(f.outDir), true);
  assert.equal(fs.existsSync(path.join(f.outDir, 'COMPLETE.txt')), false);
  assert.deepEqual(JSON.parse(fs.readFileSync(manifest, 'utf8')), bad);
});
