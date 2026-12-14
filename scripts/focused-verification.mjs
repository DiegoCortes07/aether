import { spawnSync } from 'node:child_process';
import {
  lstat, readFile, realpath,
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
