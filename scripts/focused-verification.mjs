import { createHash, randomBytes } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import {
  lstat, mkdir, open, readFile, readdir, realpath, rename, unlink,
} from 'node:fs/promises';
import path from 'node:path';

const MAP_RELATIVE = '.aether/test-map.json';
const MAX_MAP_BYTES = 1024 * 1024;

function safeRelative(value) {
  if (typeof value !== 'string' || value.length === 0 || value.includes('\0') || value.includes('\\')) return false;
  if (path.posix.isAbsolute(value) || /^[A-Za-z]:/.test(value)) return false;
  const parts = value.split('/');
  return parts.every(part => part && part !== '.' && part !== '..') && path.posix.normalize(value) === value;
}

function inside(root, candidate) {
  const from = process.platform === 'win32' ? root.toLowerCase() : root;
  const to = process.platform === 'win32' ? candidate.toLowerCase() : candidate;
  const relative = path.relative(from, to);
  return relative === '' || (!relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative));
}

async function regularFile(root, relative, allowMissing = false) {
  if (!safeRelative(relative)) return false;
  let current = root;
  const parts = relative.split('/');
  for (let index = 0; index < parts.length; index++) {
    current = path.join(current, parts[index]);
    try {
      const stat = await lstat(current);
      if (stat.isSymbolicLink()) return false;
      if (index === parts.length - 1) return stat.isFile();
      if (!stat.isDirectory()) return false;
    } catch (error) {
      return allowMissing && error.code === 'ENOENT';
    }
  }
  return false;
}

async function loadMap(root) {
  const mapPath = path.join(root, ...MAP_RELATIVE.split('/'));
  try {
    if (!(await regularFile(root, MAP_RELATIVE))) return null;
    const stat = await lstat(mapPath);
    if (!stat.isFile() || stat.isSymbolicLink() || stat.size > MAX_MAP_BYTES) return null;
    const parsed = JSON.parse(await readFile(mapPath, 'utf8'));
    if (!parsed || parsed.version !== 1 || !parsed.files || Array.isArray(parsed.files) || typeof parsed.files !== 'object') return null;
    const entries = Object.entries(parsed.files);
    if (!entries.length) return null;
    for (const [file, detail] of entries) {
      if (!safeRelative(file) || file === MAP_RELATIVE || !detail || typeof detail !== 'object' || Array.isArray(detail)) return null;
      if (!Array.isArray(detail.dependencies) || !Array.isArray(detail.tests)) return null;
      if (![...detail.dependencies, ...detail.tests].every(safeRelative)) return null;
      if (new Set(detail.dependencies).size !== detail.dependencies.length || new Set(detail.tests).size !== detail.tests.length) return null;
    }
    for (const [, detail] of entries) {
      for (const related of [...detail.dependencies, ...detail.tests]) if (!Object.hasOwn(parsed.files, related)) return null;
    }
    return parsed;
  } catch {
    return null;
  }
}

function git(root, args) {
  const result = spawnSync('git', ['-C', root, ...args], { encoding: 'buffer', windowsHide: true, maxBuffer: 8 * 1024 * 1024 });
  if (result.error || result.status !== 0) return null;
  return result.stdout;
}

function addDiffChanges(buffer, result) {
  const fields = buffer.toString('utf8').split('\0');
  for (let index = 0; index < fields.length;) {
    const status = fields[index++];
    if (!status) continue;
    if (!/^(?:A|C\d*|D|M|R\d*|T|U|X|B)$/.test(status)) return false;
    const first = fields[index++];
    if (!first || !safeRelative(first)) return false;
    result.add(first);
    if (/^[RC]/.test(status)) {
      const second = fields[index++];
      if (!second || !safeRelative(second)) return false;
      result.add(second);
    }
  }
  return true;
}

function addStatusChanges(buffer, result) {
  const fields = buffer.toString('utf8').split('\0');
  for (let index = 0; index < fields.length;) {
    const record = fields[index++];
    if (!record) continue;
    const status = record.slice(0, 2);
    const file = record.slice(3);
    if (record.length < 4 || record[2] !== ' ' || !safeRelative(file)) return false;
    // Any ignored, untracked, conflicted, renamed, or otherwise non-clean path is evidence.
    if (status !== '  ') result.add(file);
    if (/^[RC]/.test(status[0]) || /^[RC]/.test(status[1])) {
      const oldPath = fields[index++];
      if (!oldPath || !safeRelative(oldPath)) return false;
      result.add(oldPath);
    }
  }
  return true;
}

async function changedFiles(root, base) {
  if (typeof base !== 'string' || !base || base.startsWith('-') || base.includes('\0')) return null;
  const diff = git(root, ['diff', '--name-status', '-z', '--find-renames', base, '--']);
  const status = git(root, ['status', '--porcelain=v1', '-z', '--untracked-files=all', '--ignored=matching']);
  if (!diff || !status) return null;
  const changes = new Set();
  if (!addDiffChanges(diff, changes) || !addStatusChanges(status, changes)) return null;
  return changes;
}

async function verifiedRoot(root) {
  if (typeof root !== 'string' || !path.isAbsolute(root)) return null;
  try {
    const resolved = await realpath(root);
    const stat = await lstat(root);
    return stat.isDirectory() && !stat.isSymbolicLink() ? resolved : null;
  } catch { return null; }
}

/** Return impacted project-relative test paths, or null when proof is insufficient. */
export async function selectTests(root, base) {
  const projectRoot = await verifiedRoot(root);
  if (!projectRoot) return null;
  const map = await loadMap(projectRoot);
  if (!map) return null;
  const changes = await changedFiles(projectRoot, base);
  if (!changes) return null;
  if (changes.has(MAP_RELATIVE)) return null;
  for (const file of Object.keys(map.files)) {
    if (!(await regularFile(projectRoot, file, true))) return null;
    if (!(await regularFile(projectRoot, file)) && !changes.has(file)) return null;
  }
  for (const file of changes) {
    if (!Object.hasOwn(map.files, file)) return null;
    if (!(await regularFile(projectRoot, file, true))) return null;
  }
  const reverse = new Map();
  for (const [file, detail] of Object.entries(map.files)) {
    for (const dependency of detail.dependencies) {
      if (!reverse.has(dependency)) reverse.set(dependency, []);
      reverse.get(dependency).push(file);
    }
  }
  const declaredTests = new Set(Object.values(map.files).flatMap(value => value.tests));
  const selected = new Set();
  // A covered change cannot hide a second file with no route to any test.
  for (const change of changes) {
    const seen = new Set();
    const pending = [change];
    let covered = false;
    while (pending.length) {
      const file = pending.pop();
      if (seen.has(file)) continue;
      seen.add(file);
      if (declaredTests.has(file)) { selected.add(file); covered = true; }
      for (const test of map.files[file].tests) { selected.add(test); covered = true; }
      for (const dependent of reverse.get(file) ?? []) pending.push(dependent);
    }
    if (!covered) return null;
  }
  for (const file of selected) if (!(await regularFile(projectRoot, file))) return null;
  return [...selected].sort((a, b) => a < b ? -1 : a > b ? 1 : 0);
}

function stable(value) {
  if (Array.isArray(value)) return `[${value.map(stable).join(',')}]`;
  if (value && typeof value === 'object') return `{${Object.keys(value).sort().map(key => `${JSON.stringify(key)}:${stable(value[key])}`).join(',')}}`;
  return JSON.stringify(value);
}

function hashParts(parts) {
  const hash = createHash('sha256');
  for (const part of parts) {
    const bytes = Buffer.isBuffer(part) ? part : Buffer.from(String(part));
    hash.update(String(bytes.length)); hash.update(':'); hash.update(bytes);
  }
  return hash.digest('hex');
}

async function projectDigest(root) {
  const parts = [`project:${process.platform}:${process.arch}`];
  let remaining = 256 * 1024 * 1024;
  async function visit(directory, relative) {
    const children = await readdir(directory, { withFileTypes: true });
    children.sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
    for (const child of children) {
      if (!relative && child.name === '.git') continue;
      const name = relative ? `${relative}/${child.name}` : child.name;
      if (child.isSymbolicLink() || parts.length > 50000) throw new Error('unsafe or oversized tree');
      const full = path.join(directory, child.name);
      const before = await lstat(full);
      if (child.isDirectory() && before.isDirectory()) {
        parts.push(`dir:${name}:${before.mode & 0o7777}`);
        await visit(full, name);
      }
      else if (child.isFile() && before.isFile()) {
        remaining -= before.size;
        if (remaining < 0 || before.size > 32 * 1024 * 1024) throw new Error('oversized inputs');
        const bytes = await readFile(full);
        const after = await lstat(full);
        if (before.dev !== after.dev || before.ino !== after.ino || before.size !== after.size ||
            before.mtimeMs !== after.mtimeMs || before.ctimeMs !== after.ctimeMs || before.mode !== after.mode) throw new Error('file changed while hashing');
        parts.push(`file:${name}:${before.mode & 0o7777}`, hashParts([bytes]));
      }
      else throw new Error('unsupported filesystem entry');
    }
  }
  await visit(root, '');
  return hashParts(parts);
}

async function canonicalWithoutSymlinks(target) {
  const resolved = path.resolve(target);
  const canonical = await realpath(resolved);
  if (canonical === resolved) return canonical;
  if (process.platform !== 'win32') return null;
  const resolvedRoot = path.parse(resolved).root;
  const canonicalRoot = path.parse(canonical).root;
  if (!resolvedRoot || resolvedRoot.toUpperCase() !== canonicalRoot.toUpperCase()) return null;
  const resolvedParts = resolved.slice(resolvedRoot.length).split(path.sep).filter(Boolean);
  const canonicalParts = canonical.slice(canonicalRoot.length).split(path.sep).filter(Boolean);
  if (resolvedParts.length !== canonicalParts.length) return null;
  let currentResolved = resolvedRoot;
  let currentCanonical = canonicalRoot;
  for (let index = 0; index < resolvedParts.length; index++) {
    currentResolved = path.join(currentResolved, resolvedParts[index]);
    currentCanonical = path.join(currentCanonical, canonicalParts[index]);
    const [rawStat, canonicalStat] = await Promise.all([
      lstat(currentResolved, { bigint: true }),
      lstat(currentCanonical, { bigint: true }),
    ]);
    if (rawStat.isSymbolicLink() || canonicalStat.isSymbolicLink()) return null;
    if (rawStat.ino === 0n || rawStat.dev !== canonicalStat.dev || rawStat.ino !== canonicalStat.ino) return null;
  }
  return canonical;
}

async function outsideCache(projectRoot, cacheDir) {
  if (typeof cacheDir !== 'string' || !path.isAbsolute(cacheDir) || inside(projectRoot, cacheDir)) return null;
  try {
    const resolved = path.resolve(cacheDir);
    let existing = resolved;
    const missing = [];
    while (true) {
      try {
        await lstat(existing);
        break;
      } catch (error) {
        if (error.code !== 'ENOENT') return null;
        const parent = path.dirname(existing);
        if (parent === existing) return null;
        missing.unshift(path.basename(existing));
        existing = parent;
      }
    }
    const existingCanonical = await canonicalWithoutSymlinks(existing);
    if (!existingCanonical) return null;
    const projected = missing.length ? path.join(existingCanonical, ...missing) : existingCanonical;
    if (inside(projectRoot, projected)) return null;
    await mkdir(projected, { recursive: true, mode: 0o700 });
    const canonical = await canonicalWithoutSymlinks(resolved);
    const stat = await lstat(resolved);
    if (!canonical || !stat.isDirectory() || stat.isSymbolicLink() || inside(projectRoot, canonical)) return null;
    if (process.platform !== 'win32' && (stat.mode & 0o077) !== 0) return null;
    return canonical;
  } catch { return null; }
}

async function executableDigest(command) {
  if (typeof command !== 'string' || !path.isAbsolute(command)) return null;
  try {
    const stat = await lstat(command);
    if (!stat.isFile() || stat.isSymbolicLink()) return null;
    const canonical = await canonicalWithoutSymlinks(command);
    if (!canonical) return null;
    return hashParts([canonical, await readFile(canonical)]);
  } catch { return null; }
}

async function cacheRead(cacheDir, digest) {
  const file = path.join(cacheDir, `${digest}.json`);
  try {
    const stat = await lstat(file);
    if (!stat.isFile() || stat.isSymbolicLink() || (process.platform !== 'win32' && (stat.mode & 0o077) !== 0)) return false;
    const entry = JSON.parse(await readFile(file, 'utf8'));
    return entry.version === 1 && entry.digest === digest && entry.status === 0;
  } catch { return false; }
}

async function cacheWrite(cacheDir, digest) {
  const destination = path.join(cacheDir, `${digest}.json`);
  const temporary = path.join(cacheDir, `.${randomBytes(16).toString('hex')}.tmp`);
  let handle;
  try {
    handle = await open(temporary, 'wx', 0o600);
    await handle.writeFile(JSON.stringify({ version: 1, digest, status: 0 }));
    await handle.sync();
    await handle.close(); handle = null;
    await rename(temporary, destination);
  } catch {
    if (handle) await handle.close().catch(() => {});
    await unlink(temporary).catch(() => {});
  }
}

function commandDeclaration(map, command, args) {
  if (!Array.isArray(map.reusableCommands)) return null;
  const testPaths = new Set(Object.values(map.files).flatMap(value => value.tests));
  return map.reusableCommands.find(entry => entry && entry.pure === true &&
    typeof entry.id === 'string' && entry.id.length > 0 && entry.command === command &&
    Array.isArray(entry.args) && entry.args.every(value => typeof value === 'string') &&
    (stable(entry.args) === stable(args) || (entry.appendTests === true && args.length > entry.args.length &&
      stable(args.slice(0, entry.args.length)) === stable(entry.args) &&
      args.slice(entry.args.length).every(test => testPaths.has(test)) &&
      new Set(args.slice(entry.args.length)).size === args.length - entry.args.length)) &&
    Array.isArray(entry.inputs) && entry.inputs.length > 0 && entry.inputs.every(safeRelative) &&
    Array.isArray(entry.dependencies) && entry.dependencies.every(safeRelative));
}

/** Run an explicitly approved command, reusing only a demonstrated project-wide pure result. */
export async function runFocused({ root, command, args, env, cacheDir, execute } = {}) {
  const run = async () => {
    try {
      const status = await execute();
      return { status: Number.isInteger(status) ? status : 1, reused: false };
    } catch { return { status: 1, reused: false }; }
  };
  if (typeof execute !== 'function' || !Array.isArray(args) || !args.every(value => typeof value === 'string') ||
      !env || typeof env !== 'object' || Array.isArray(env) || Object.values(env).some(value => typeof value !== 'string')) return run();
  const projectRoot = await verifiedRoot(root);
  if (!projectRoot) return run();
  const map = await loadMap(projectRoot);
  const declaration = map && commandDeclaration(map, command, args);
  if (!declaration || declaration.dependencies.some(file => !Object.hasOwn(map.files, file))) return run();
  for (const file of declaration.inputs) if (!(await regularFile(projectRoot, file))) return run();
  for (const file of declaration.dependencies) if (!(await regularFile(projectRoot, file))) return run();
  const toolHash = await executableDigest(command);
  const cacheRoot = await outsideCache(projectRoot, cacheDir);
  if (!toolHash || !cacheRoot) return run();
  let before;
  try { before = await projectDigest(projectRoot); } catch { return run(); }
  const environment = () => {
    const all = { ...process.env, ...env };
    delete all.AETHER_BUILD_SEMAPHORE_HELD;
    return stable(all);
  };
  const completeEnvironment = environment();
  const unchanged = async () => before === await projectDigest(projectRoot) &&
    toolHash === await executableDigest(command) && completeEnvironment === environment() &&
    stable(map) === stable(await loadMap(projectRoot));
  const identity = hashParts([
    'focused-result-v1', path.resolve(projectRoot), process.platform, process.arch,
    toolHash, stable(args), completeEnvironment, before,
    stable(declaration.inputs), stable(declaration.dependencies),
  ]);
  if (await cacheRead(cacheRoot, identity)) {
    try {
      if (await unchanged()) return { status: 0, reused: true };
    } catch { /* Run normally when the second snapshot cannot be proven. */ }
  }
  const result = await run();
  try {
    if (result.status === 0 && await unchanged()) await cacheWrite(cacheRoot, identity);
  } catch { /* No reuse without a stable snapshot. */ }
  return result;
}
