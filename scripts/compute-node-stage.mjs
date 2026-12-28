import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { stage, TARGETS } from './npm-stage.mjs';
import { inspectProduct as inspectTrustedProduct } from '../.github/aether-compute/runner.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PLATFORM = 'linux-x64';
const BINARIES = TARGETS[PLATFORM].binaries;
export const PRODUCT_NAMES = Object.freeze([...BINARIES, 'aether-node']);
const MAX_FILE_BYTES = 128 * 1024 * 1024;
const MAX_TOTAL_BYTES = 256 * 1024 * 1024;
const PACKAGE_FILES = [
  'scripts/claude-statusline.mjs',
  'docs/claude-code-hooks.json',
  'src-tauri/Cargo.toml',
  'npm/aether/package.json',
  'npm/aether/bin/aether.js',
  `npm/${TARGETS[PLATFORM].dir}/package.json`,
];

function failure(code) {
  const error = new Error(code);
  error.code = code;
  throw error;
}

function within(root, candidate) {
  const relative = path.relative(root, candidate);
  return relative === '' || (relative !== '..' && !relative.startsWith(`..${path.sep}`) && !path.isAbsolute(relative));
}

function canonicalDirectory(value, code) {
  if (typeof value !== 'string' || !path.isAbsolute(value)) failure(code);
  const resolved = path.resolve(value);
  let info;
  try { info = fs.lstatSync(resolved); } catch { failure(code); }
  if (!info.isDirectory() || info.isSymbolicLink()) failure(code);
  try { if (fs.realpathSync(resolved) !== resolved) failure(code); } catch { failure(code); }
  return resolved;
}

export function parseArguments(args) {
  const parsed = {};
  for (let index = 0; index < args.length; index += 2) {
    const key = args[index];
    const value = args[index + 1];
    if ((key !== '--bin-dir' && key !== '--out') || parsed[key] !== undefined
        || typeof value !== 'string' || value.startsWith('--') || !path.isAbsolute(value)) failure('invalid_arguments');
    parsed[key] = path.resolve(value);
  }
  if (!parsed['--bin-dir'] || !parsed['--out'] || Object.keys(parsed).length !== 2) failure('invalid_arguments');
  return { binDir: parsed['--bin-dir'], outDir: parsed['--out'] };
}

function inputFiles(binDir) {
  let names;
  try { names = fs.readdirSync(binDir).sort(); } catch { failure('unsafe_path'); }
  if (names.length !== PRODUCT_NAMES.length || names.some((name, index) => name !== [...PRODUCT_NAMES].sort()[index])) {
    failure('unexpected_bin_directory_contents');
  }
  const files = new Map();
  let total = 0;
  for (const name of PRODUCT_NAMES) {
    const file = path.join(binDir, name);
    let info;
    try { info = fs.lstatSync(file); } catch { failure('unsafe_product'); }
    if (!info.isFile() || info.isSymbolicLink() || info.nlink !== 1 || info.size < 1 || info.size > MAX_FILE_BYTES) failure('unsafe_product');
    try { if (fs.realpathSync(file) !== file) failure('unsafe_product'); } catch { failure('unsafe_product'); }
    total += info.size;
    if (total > MAX_TOTAL_BYTES) failure('product_size_limit');
    files.set(name, { file, bytes: info.size, sha256: digest(file) });
  }
  return files;
}

function digest(file) {
  try { return createHash('sha256').update(fs.readFileSync(file)).digest('hex'); } catch { failure('product_unavailable'); }
}

function sourceFile(repoRoot, relative) {
  const file = path.join(repoRoot, relative);
  let info;
  try { info = fs.lstatSync(file); } catch { failure('staging_source_unavailable'); }
  if (!info.isFile() || info.isSymbolicLink() || info.nlink !== 1) failure('staging_source_unsafe');
  try { if (fs.realpathSync(file) !== file) failure('staging_source_unsafe'); } catch { failure('staging_source_unsafe'); }
  return file;
}

function copySource(repoRoot, stageRoot) {
  for (const relative of PACKAGE_FILES) {
    const source = sourceFile(repoRoot, relative);
    const target = path.join(stageRoot, relative);
    fs.mkdirSync(path.dirname(target), { recursive: true, mode: 0o700 });
    fs.copyFileSync(source, target, fs.constants.COPYFILE_EXCL);
  }
}

function safeOutputRoot(outDir, binDir, repoRoot) {
  if (typeof outDir !== 'string' || !path.isAbsolute(outDir)) failure('unsafe_path');
  const resolved = path.resolve(outDir);
  const parent = path.dirname(resolved);
  let parentInfo;
  try { parentInfo = fs.lstatSync(parent); } catch { failure('unsafe_path'); }
  if (!parentInfo.isDirectory() || parentInfo.isSymbolicLink()) failure('unsafe_path');
  try { if (fs.realpathSync(parent) !== parent) failure('unsafe_path'); } catch { failure('unsafe_path'); }
  try { fs.lstatSync(resolved); failure('output_exists'); } catch (error) {
    if (error?.code !== 'ENOENT') throw error;
  }
  if (within(repoRoot, resolved) || within(resolved, repoRoot)
      || within(binDir, resolved) || within(resolved, binDir)) failure('unsafe_path');
  return resolved;
}

function sumText(records) {
  return PRODUCT_NAMES.map((name) => `${records.get(name).sha256}  ${name}`).join('\n') + '\n';
}

function verifyOutputFile(file, expected) {
  let info;
  try { info = fs.lstatSync(file); } catch { failure('staged_product_missing'); }
  if (!info.isFile() || info.isSymbolicLink() || info.nlink !== 1 || info.size !== expected.bytes
      || (info.mode & 0o777) !== 0o755) failure('staged_product_mismatch');
  try { if (fs.realpathSync(file) !== file) failure('staged_product_mismatch'); } catch { failure('staged_product_mismatch'); }
  if (digest(file) !== expected.sha256) failure('staged_product_mismatch');
}

function verifyChecksumFile(file, expectedText) {
  let info;
  try { info = fs.lstatSync(file); } catch { failure('checksum_manifest_mismatch'); }
  if (!info.isFile() || info.isSymbolicLink() || info.nlink !== 1) failure('checksum_manifest_mismatch');
  try { if (fs.readFileSync(file, 'utf8') !== expectedText) failure('checksum_manifest_mismatch'); } catch { failure('checksum_manifest_mismatch'); }
}

export function stageDistribution({ binDir, outDir, repoRoot = REPO_ROOT, inspectProduct = inspectTrustedProduct } = {}) {
  const root = canonicalDirectory(repoRoot, 'repository_unavailable');
  const input = canonicalDirectory(binDir, 'unsafe_path');
  const output = safeOutputRoot(outDir, input, root);
  const records = inputFiles(input);
  for (const name of PRODUCT_NAMES) {
    let checked;
    try { checked = inspectProduct(records.get(name).file, PLATFORM); } catch { failure('product_inspection_failed'); }
    if (checked?.imageValid !== true || checked?.eligible !== true || checked?.abi?.status !== 'passed'
        || typeof checked.abi.maximum !== 'string' || !/^\d+(?:\.\d+)+$/.test(checked.abi.maximum)) failure('invalid_product');
    if (digest(records.get(name).file) !== records.get(name).sha256) failure('product_changed');
  }

  fs.mkdirSync(output, { mode: 0o700 });
  const rawBinDir = path.join(output, 'linux-bin');
  const stageRoot = path.join(output, 'npm-stage');
  fs.mkdirSync(rawBinDir, { mode: 0o700 });
  fs.mkdirSync(stageRoot, { mode: 0o700 });
  // Freeze the raw six first. The ordinary npm helper stages its usual
  // five inputs from these verified copies, never a second read of binDir.
  for (const [name, record] of records) {
    const raw = path.join(rawBinDir, name);
    fs.copyFileSync(record.file, raw, fs.constants.COPYFILE_EXCL);
    fs.chmodSync(raw, 0o755);
    verifyOutputFile(raw, record);
  }
  copySource(root, stageRoot);
  try { stage({ repoRoot: stageRoot, binDir: rawBinDir, target: PLATFORM }); } catch { failure('npm_stage_failed'); }

  const packageDir = path.join(stageRoot, 'npm', TARGETS[PLATFORM].dir);
  const packageBinDir = path.join(packageDir, 'bin');
  const node = path.join(packageBinDir, 'aether-node');
  fs.copyFileSync(path.join(rawBinDir, 'aether-node'), node, fs.constants.COPYFILE_EXCL);
  fs.chmodSync(node, 0o755);

  const expectedBinaries = BINARIES.map((name) => `bin/${name}`);
  const manifestPath = path.join(packageDir, 'package.json');
  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  if (!Array.isArray(manifest.files) || manifest.files.length !== expectedBinaries.length
      || expectedBinaries.some((file, index) => manifest.files[index] !== file)) failure('npm_stage_manifest_mismatch');
  manifest.files = [...expectedBinaries, 'bin/aether-node', 'bin/SHA256SUMS.txt'];
  fs.writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
  const stagedManifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  if (JSON.stringify(stagedManifest.files) !== JSON.stringify(manifest.files)) failure('npm_stage_manifest_mismatch');

  const sums = sumText(records);
  fs.writeFileSync(path.join(rawBinDir, 'SHA256SUMS.txt'), sums, { flag: 'wx', mode: 0o600 });
  fs.writeFileSync(path.join(packageBinDir, 'SHA256SUMS.txt'), sums, { flag: 'w', mode: 0o600 });
  verifyChecksumFile(path.join(rawBinDir, 'SHA256SUMS.txt'), sums);
  verifyChecksumFile(path.join(packageBinDir, 'SHA256SUMS.txt'), sums);

  for (const folder of [rawBinDir, packageBinDir]) {
    const entries = fs.readdirSync(folder).sort();
    const expected = [...PRODUCT_NAMES, 'SHA256SUMS.txt'].sort();
    if (entries.length !== expected.length || entries.some((name, index) => name !== expected[index])) failure('staged_contents_mismatch');
    for (const name of PRODUCT_NAMES) verifyOutputFile(path.join(folder, name), records.get(name));
  }
  const version = manifest.version;
  if (typeof version !== 'string' || !/^\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/.test(version)) failure('npm_stage_manifest_mismatch');
  const completion = `aether-compute-node-stage/v1\nversion=${version}\nsha256sums=${digest(path.join(rawBinDir, 'SHA256SUMS.txt'))}\n`;
  const pending = path.join(output, '.complete.pending');
  fs.writeFileSync(pending, completion, { flag: 'wx', mode: 0o600 });
  fs.linkSync(pending, path.join(output, 'COMPLETE.txt'));
  try { fs.unlinkSync(pending); } catch { /* Only the completed marker denotes a finished stage. */ }
  return { outDir: output, rawBinDir, packageDir, version, completion };
}

function main(args) {
  if (process.platform !== 'linux' || process.arch !== 'x64') failure('linux_x64_required');
  const parsed = parseArguments(args);
  const result = stageDistribution(parsed);
  console.log(`Distribución preparada sin instalar: ${result.outDir}`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(process.argv.slice(2)); } catch (error) {
    console.error(`compute-node-stage: ${error?.code ?? 'staging_failed'}`);
    if (error?.code === 'invalid_arguments') {
      console.error('Uso en Linux x64: node scripts/compute-node-stage.mjs --bin-dir <ruta absoluta> --out <ruta absoluta nueva>');
    }
    process.exitCode = 1;
  }
}
