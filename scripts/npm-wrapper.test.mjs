import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync, statSync, chmodSync, symlinkSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { stage, checkVersionSync, readCargoVersion, hostTarget, TARGETS, EXES } from './npm-stage.mjs';
import { maxGlibc, exceeds } from './check-glibc.mjs';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const w = require('../npm/aether/bin/aether.js');
const isWindowsHost = process.platform === 'win32';
// A Windows checkout with core.autocrlf gives CRLF files; the assertions below are written against LF.
const read = (...p) => readFileSync(path.join(root, ...p), 'utf8').replace(/\r\n/g, '\n');
const json = (...p) => JSON.parse(read(...p));

const LINUX_BINARIES = ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-worktrees', 'aether-agy-statusline'];

test('every subcommand maps to its executable and arguments on both platforms', () => {
  for (const [platform, suffix] of [['win32', '.exe'], ['linux', '']]) {
    const exe = (name) => `${name}${suffix}`;
    assert.deepEqual(w.resolveCommand([], platform), { kind: 'run', exe: exe('aether-tui'), args: [] });
    assert.deepEqual(w.resolveCommand(['setup'], platform), { kind: 'run', exe: exe('aether-tui'), args: ['--setup'] });
    assert.deepEqual(w.resolveCommand(['stop'], platform), { kind: 'run', exe: exe('aether-tui'), args: ['--observer-stop'] });
    assert.deepEqual(w.resolveCommand(['history', '--help', 'x'], platform), { kind: 'run', exe: exe('agent-radar-history'), args: ['--help', 'x'] });
    assert.deepEqual(w.resolveCommand(['worktrees', 'list', '-a'], platform), { kind: 'run', exe: exe('aether-worktrees'), args: ['list', '-a'] });
    assert.deepEqual(w.resolveCommand(['agy-quota'], platform), { kind: 'run', exe: exe('aether-tui'), args: ['--agy-quota'] });
    assert.deepEqual(w.resolveCommand(['agy-quota', 'install'], platform), { kind: 'run', exe: exe('aether-tui'), args: ['--agy-quota', 'install'] });
    assert.deepEqual(w.resolveCommand(['nope'], platform), { kind: 'unknown', command: 'nope' });
  }
});

test('help and version are answered by the wrapper without launching anything', () => {
  for (const f of ['--help', '-h']) assert.deepEqual(w.resolveCommand([f]), { kind: 'help' });
  for (const f of ['--version', '-v']) assert.deepEqual(w.resolveCommand([f]), { kind: 'version' });
  let out = '';
  const spawn = () => assert.fail('must not spawn');
  assert.equal(w.main(['--help'], { spawn, out: (s) => { out += s; } }), 0);
  assert.match(out, /aether setup/);
  assert.match(out, /Windows 64-bit/);
  assert.match(out, /Linux 64-bit/);
  out = '';
  assert.equal(w.main(['-v'], { spawn, out: (s) => { out += s; } }), 0);
  assert.equal(out.trim(), json('npm', 'aether', 'package.json').version);
});

test('only Windows x64 and Linux x64 are supported platforms', () => {
  assert.equal(w.isSupportedPlatform('win32', 'x64'), true);
  assert.equal(w.isSupportedPlatform('linux', 'x64'), true);
  for (const [platform, arch] of [['win32', 'arm64'], ['linux', 'arm64'], ['linux', 'ia32'], ['darwin', 'arm64'], ['darwin', 'x64'], ['freebsd', 'x64']]) {
    assert.equal(w.isSupportedPlatform(platform, arch), false, `${platform}-${arch}`);
  }
});

test('an unsupported platform exits 1 with the Spanish message naming both supported platforms', () => {
  for (const [platform, arch] of [['darwin', 'arm64'], ['linux', 'arm64'], ['win32', 'arm64']]) {
    let err = '';
    const code = w.main(['setup'], { platform, arch, spawn: () => assert.fail('no spawn'), err: (s) => { err += s; } });
    assert.equal(code, 1, `${platform}-${arch}`);
    assert.match(err, new RegExp(`plataforma no compatible \\(${platform}-${arch}\\)`));
    assert.match(err, /Windows 64-bit/);
    assert.match(err, /Linux 64-bit/);
    assert.match(err, /npm install -g @diegocortes07\/aether/);
    assert.match(err, /cargo build --release/);
    assert.match(err, /Desarrollo desde el código fuente/);
  }
});

test('a missing binary package exits 1 and names the package of that platform', () => {
  for (const [platform, pkg] of [['win32', '@diegocortes07/aether-win32-x64'], ['linux', '@diegocortes07/aether-linux-x64']]) {
    let err = '';
    const asked = [];
    const resolve = (id) => { asked.push(id); throw new Error('MODULE_NOT_FOUND'); };
    const code = w.main([], { platform, arch: 'x64', resolve, spawn: () => assert.fail('no spawn'), err: (s) => { err += s; } });
    assert.equal(code, 1);
    assert.deepEqual(asked, [`${pkg}/package.json`]);
    assert.match(err, new RegExp(pkg.replace('/', '\\/')));
    assert.match(err, /Windows 64-bit/);
    assert.match(err, /Linux 64-bit/);
  }
});

test('launch passes args, inherits stdio, sets asset env and propagates the exit code (both platforms)', () => {
  for (const [platform, pkg, name] of [['win32', 'aether-win32-x64', 'agent-radar-history.exe'], ['linux', 'aether-linux-x64', 'agent-radar-history']]) {
    const calls = [];
    const spawn = (exe, args, opts) => { calls.push({ exe, args, opts }); return { status: 7 }; };
    const resolve = () => path.join(path.sep, 'g', pkg, 'package.json');
    const code = w.main(['history', '--help'], { platform, arch: 'x64', resolve, spawn, ensureExecutable: () => {}, packageRoot: path.join(path.sep, 'g', 'aether'), env: { KEEP: '1' } });
    assert.equal(code, 7);
    assert.equal(calls[0].exe, path.join(path.sep, 'g', pkg, 'bin', name));
    assert.deepEqual(calls[0].args, ['--help']);
    assert.equal(calls[0].opts.stdio, 'inherit');
    assert.equal(calls[0].opts.env.KEEP, '1');
    assert.equal(calls[0].opts.env.AETHER_STATUSLINE_SCRIPT, path.join(path.sep, 'g', 'aether', 'assets', 'claude-statusline.mjs'));
    assert.equal(calls[0].opts.env.AETHER_HOOKS_TEMPLATE, path.join(path.sep, 'g', 'aether', 'assets', 'claude-code-hooks.json'));
  }
});

test('the execute-bit guard runs only for the Linux binary it is about to launch', () => {
  const guarded = [];
  const resolve = (id) => path.join(path.sep, 'g', id.split('/')[1], 'package.json');
  const run = (platform) => w.main(['stop'], { platform, arch: 'x64', resolve, spawn: () => ({ status: 0 }), ensureExecutable: (file, binDir) => guarded.push(file, binDir) });
  assert.equal(run('win32'), 0);
  assert.deepEqual(guarded, [], 'nothing to chmod on Windows');
  assert.equal(run('linux'), 0);
  assert.deepEqual(guarded, [path.join(path.sep, 'g', 'aether-linux-x64', 'bin', 'aether-tui'), path.join(path.sep, 'g', 'aether-linux-x64', 'bin')], 'only the launched binary, with the package bin folder it must sit in');
});

test('a binary that lost its execute bit is repaired before launch, and an executable one is left alone', { skip: isWindowsHost && 'POSIX modes' }, () => {
  const tmp = mkdtempSync(path.join(tmpdir(), 'aether-chmod-'));
  try {
    const file = path.join(tmp, 'aether-tui');
    writeFileSync(file, '#!/bin/sh\n');
    chmodSync(file, 0o644);
    w.ensureExecutable(file, tmp);
    assert.equal(statSync(file).mode & 0o111, 0o111);
    chmodSync(file, 0o750);
    w.ensureExecutable(file, tmp);
    assert.equal(statSync(file).mode & 0o777, 0o750, 'an executable file keeps its mode');
    assert.doesNotThrow(() => w.ensureExecutable(path.join(tmp, 'missing'), tmp), 'a missing file is left to the launcher to report');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('the execute bits added match the read bits the file already has, never more', { skip: isWindowsHost && 'POSIX modes' }, () => {
  const tmp = mkdtempSync(path.join(tmpdir(), 'aether-chmod-'));
  try {
    for (const [before, after] of [[0o644, 0o755], [0o600, 0o700], [0o640, 0o750], [0o444, 0o555], [0o200, 0o200]]) {
      const file = path.join(tmp, `aether-tui-${before.toString(8)}`);
      writeFileSync(file, '#!/bin/sh\n');
      chmodSync(file, before);
      w.ensureExecutable(file, tmp);
      assert.equal(statSync(file).mode & 0o777, after, `${before.toString(8)} → ${after.toString(8)}`);
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('a link in the bin folder is never followed and a file outside it is never touched', { skip: isWindowsHost && 'POSIX modes and links' }, () => {
  const tmp = mkdtempSync(path.join(tmpdir(), 'aether-chmod-'));
  try {
    const bin = path.join(tmp, 'bin');
    mkdirSync(bin);
    const target = path.join(tmp, 'elsewhere');
    writeFileSync(target, 'secret\n');
    chmodSync(target, 0o600);
    const link = path.join(bin, 'aether-tui');
    symlinkSync(target, link);
    w.ensureExecutable(link, bin);
    assert.equal(statSync(target).mode & 0o777, 0o600, 'the target of a link keeps its mode');
    const outside = path.join(tmp, 'outside-tui');
    writeFileSync(outside, '#!/bin/sh\n');
    chmodSync(outside, 0o644);
    w.ensureExecutable(outside, bin);
    assert.equal(statSync(outside).mode & 0o777, 0o644, 'a file that is not in the package bin folder is left alone');
    const inner = path.join(bin, 'nested');
    mkdirSync(inner);
    const deep = path.join(inner, 'aether-tui');
    writeFileSync(deep, '#!/bin/sh\n');
    chmodSync(deep, 0o644);
    w.ensureExecutable(deep, bin);
    assert.equal(statSync(deep).mode & 0o777, 0o644, 'a file in a sub-folder is not the package binary');
    w.ensureExecutable(outside);
    assert.equal(statSync(outside).mode & 0o777, 0o644, 'without a bin folder nothing is touched');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('signals and spawn errors become a non-zero exit code', () => {
  assert.equal(w.exitCodeOf({ status: null, signal: 'SIGTERM' }), 1);
  assert.equal(w.exitCodeOf({ status: 0 }), 0);
  assert.equal(w.exitCodeOf({ error: new Error('x') }), 1);
});

test('package manifests: names, bin, platform pins and one shared version', () => {
  const wrapper = json('npm', 'aether', 'package.json');
  const win = json('npm', 'aether-win32-x64', 'package.json');
  const linux = json('npm', 'aether-linux-x64', 'package.json');
  assert.equal(wrapper.name, '@diegocortes07/aether');
  assert.deepEqual(wrapper.bin, { aether: 'bin/aether.js' });
  assert.equal(wrapper.engines.node, '>=18');
  assert.match(wrapper.description, /Windows x64/);
  assert.match(wrapper.description, /Linux x64/);
  assert.deepEqual(win.os, ['win32']);
  assert.deepEqual(win.cpu, ['x64']);
  assert.equal(linux.name, '@diegocortes07/aether-linux-x64');
  assert.deepEqual(linux.os, ['linux']);
  assert.deepEqual(linux.cpu, ['x64']);
  assert.deepEqual(linux.files, LINUX_BINARIES.map((b) => `bin/${b}`), 'the five binaries, not SHA256SUMS.txt');
  assert.equal(linux.license, win.license);
  assert.deepEqual(linux.repository, win.repository);
  for (const bin of [win, linux]) {
    assert.equal(bin.scripts, undefined);
    assert.equal(wrapper.optionalDependencies[bin.name], bin.version);
    assert.deepEqual(checkVersionSync(wrapper, bin), []);
  }
  assert.deepEqual(Object.keys(wrapper.optionalDependencies).sort(), [win.name, linux.name].sort());
  assert.equal(wrapper.version, readCargoVersion(read('src-tauri', 'Cargo.toml')));
});

test('the targets know their package, binaries and mode, and the host decides the default', () => {
  assert.deepEqual(Object.keys(TARGETS).sort(), ['linux-x64', 'win32-x64']);
  assert.deepEqual(TARGETS['linux-x64'].binaries, LINUX_BINARIES);
  assert.equal(TARGETS['linux-x64'].mode, 0o755);
  assert.deepEqual(TARGETS['win32-x64'].binaries, EXES);
  assert.deepEqual(EXES, ['aether-tui.exe', 'aether-observer.exe', 'agent-radar-history.exe', 'aether-worktrees.exe', 'aether-agy-statusline.exe']);
  assert.equal(hostTarget('win32', 'x64'), 'win32-x64');
  assert.equal(hostTarget('linux', 'x64'), 'linux-x64');
  assert.throws(() => hostTarget('darwin', 'arm64'), /darwin-arm64/);
  assert.throws(() => hostTarget('linux', 'arm64'), /linux-arm64/);
});

test('checkVersionSync reports every divergence', () => {
  const problems = checkVersionSync(
    { version: '1.0.0', optionalDependencies: { b: '0.9.0' } },
    { name: 'b', version: '1.1.0' },
  );
  assert.equal(problems.length, 2);
});

/** A throwaway repo shaped like this one (assets, manifests of both platform packages, a Cargo.toml) plus a folder of fake binaries. */
function fixture(binaries) {
  const tmp = mkdtempSync(path.join(tmpdir(), 'aether-stage-'));
  const repo = path.join(tmp, 'repo');
  const binDir = path.join(tmp, 'bins');
  for (const d of ['scripts', 'docs', 'src-tauri', 'npm/aether', 'npm/aether-win32-x64', 'npm/aether-linux-x64']) mkdirSync(path.join(repo, d), { recursive: true });
  mkdirSync(binDir, { recursive: true });
  writeFileSync(path.join(repo, 'scripts', 'claude-statusline.mjs'), '// s');
  writeFileSync(path.join(repo, 'docs', 'claude-code-hooks.json'), '{}');
  writeFileSync(path.join(repo, 'src-tauri', 'Cargo.toml'), '[package]\nname = "x"\nversion = "2.3.4"\n\n[dependencies]\nfoo = { version = "9.9.9" }\n');
  writeFileSync(path.join(repo, 'npm/aether/package.json'), JSON.stringify({ name: 'w', version: '1.0.0', optionalDependencies: { bw: '1.0.0', bl: '1.0.0' } }));
  writeFileSync(path.join(repo, 'npm/aether-win32-x64/package.json'), JSON.stringify({ name: 'bw', version: '1.0.0' }));
  writeFileSync(path.join(repo, 'npm/aether-linux-x64/package.json'), JSON.stringify({ name: 'bl', version: '1.0.0' }));
  for (const e of binaries) writeFileSync(path.join(binDir, e), `bytes-${e}`);
  return { tmp, repo, binDir };
}

test('stage (win32-x64) copies assets and exes, syncs every version and writes SHA256SUMS.txt', () => {
  const { tmp, repo, binDir } = fixture(EXES);
  try {
    const r = stage({ repoRoot: repo, binDir, target: 'win32-x64' });
    assert.equal(r.version, '2.3.4');
    assert.ok(existsSync(path.join(repo, 'npm/aether/assets/claude-statusline.mjs')));
    assert.ok(existsSync(path.join(repo, 'npm/aether/assets/claude-code-hooks.json')));
    for (const e of EXES) assert.ok(existsSync(path.join(repo, 'npm/aether-win32-x64/bin', e)));
    assert.ok(!existsSync(path.join(repo, 'npm/aether-linux-x64/bin')), 'the other platform package is not staged');
    const w2 = JSON.parse(readFileSync(path.join(repo, 'npm/aether/package.json'), 'utf8'));
    assert.equal(w2.version, '2.3.4');
    assert.equal(JSON.parse(readFileSync(path.join(repo, 'npm/aether-win32-x64/package.json'), 'utf8')).version, '2.3.4');
    assert.equal(JSON.parse(readFileSync(path.join(repo, 'npm/aether-linux-x64/package.json'), 'utf8')).version, '2.3.4', 'the sibling package keeps the same version');
    assert.deepEqual(w2.optionalDependencies, { bw: '2.3.4', bl: '2.3.4' });
    const sums = readFileSync(r.sumsPath, 'utf8');
    const hash = createHash('sha256').update('bytes-aether-tui.exe').digest('hex');
    assert.ok(sums.includes(`${hash}  aether-tui.exe`));
    assert.equal(sums.trim().split('\n').length, 5);

    rmSync(path.join(binDir, 'aether-worktrees.exe'));
    assert.throws(() => stage({ repoRoot: repo, binDir, target: 'win32-x64' }), /aether-worktrees\.exe/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('stage (linux-x64) copies the five binaries without .exe, keeps mode 0755 and writes SHA256SUMS.txt', () => {
  const { tmp, repo, binDir } = fixture(LINUX_BINARIES);
  try {
    for (const b of LINUX_BINARIES) chmodSync(path.join(binDir, b), 0o644);
    const r = stage({ repoRoot: repo, binDir, target: 'linux-x64' });
    assert.equal(r.binPkgDir, path.join(repo, 'npm', 'aether-linux-x64'));
    assert.equal(r.version, '2.3.4');
    for (const b of LINUX_BINARIES) {
      const staged = path.join(repo, 'npm/aether-linux-x64/bin', b);
      assert.ok(existsSync(staged), b);
      if (!isWindowsHost) assert.equal(statSync(staged).mode & 0o777, 0o755, `${b} is executable for everyone`);
    }
    assert.ok(!existsSync(path.join(repo, 'npm/aether-win32-x64/bin')), 'the other platform package is not staged');
    const sums = readFileSync(r.sumsPath, 'utf8');
    assert.equal(r.sumsPath, path.join(repo, 'npm/aether-linux-x64/bin/SHA256SUMS.txt'));
    const hash = createHash('sha256').update('bytes-aether-observer').digest('hex');
    assert.ok(sums.includes(`${hash}  aether-observer\n`), sums);
    assert.ok(!sums.includes('.exe'));
    assert.equal(JSON.parse(readFileSync(path.join(repo, 'npm/aether-win32-x64/package.json'), 'utf8')).version, '2.3.4');
    rmSync(path.join(binDir, 'aether-tui'));
    assert.throws(() => stage({ repoRoot: repo, binDir, target: 'linux-x64' }), /aether-tui/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('stage defaults to the host platform and refuses a target it does not know', () => {
  const host = hostTarget();
  const { tmp, repo, binDir } = fixture(TARGETS[host].binaries);
  try {
    const r = stage({ repoRoot: repo, binDir });
    assert.equal(r.binPkgDir, path.join(repo, 'npm', TARGETS[host].dir));
    assert.throws(() => stage({ repoRoot: repo, binDir, target: 'darwin-arm64' }), /darwin-arm64/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('the glibc check reads the highest GLIBC_ version of objdump -T or readelf -V output and compares them numerically', () => {
  const objdump = [
    '0000000000000000      DF *UND*\t0000000000000000 (GLIBC_2.2.5) memcpy',
    '0000000000000000      DF *UND*\t0000000000000000 (GLIBC_2.34) pthread_create',
    '0000000000000000      DF *UND*\t0000000000000000 (GLIBC_2.9) pipe2',
    '0000000000000000      DO *UND*\t0000000000000000 (GLIBC_PRIVATE) _rtld_global',
  ].join('\n');
  assert.equal(maxGlibc(objdump), '2.34');
  assert.equal(maxGlibc('  0x0010: Name: GLIBC_2.35  Flags: none  Version: 3\n  0x0020: Name: GLIBC_2.4'), '2.35');
  assert.equal(maxGlibc('GLIBC_2.9 GLIBC_2.10'), '2.10', '2.10 is newer than 2.9');
  assert.equal(maxGlibc('no versioned symbols'), null);
  assert.equal(exceeds('2.35', '2.35'), false);
  assert.equal(exceeds('2.34', '2.35'), false);
  assert.equal(exceeds('2.36', '2.35'), true);
  assert.equal(exceeds('2.4', '2.35'), false, '2.4 is older than 2.35');
  assert.equal(exceeds('3.0', '2.35'), true);
  assert.equal(exceeds(null, '2.35'), false);
});

// ------------------------------------------------------------------ workflows

/** The text of one job of a workflow file: from its header to the next job (or the end of the file). */
const jobOf = (y, name) => {
  const at = y.indexOf(`\n  ${name}:\n`);
  assert.ok(at >= 0, `job ${name} exists`);
  const next = y.slice(at + 1).search(/\n  [a-z-]+:\n/);
  return y.slice(at, next < 0 ? undefined : at + 1 + next);
};

test('release workflow: only v* tags and manual dispatch; publish is gated and ordered', () => {
  const y = read('.github', 'workflows', 'release.yml').replace(/\r\n/g, '\n');
  const on = y.slice(y.indexOf('\non:'), y.indexOf('\npermissions:'));
  assert.match(on, /push:\s*\n\s+tags: \['v\*'\]/);
  assert.match(on, /workflow_dispatch:/);
  assert.match(on, /publish:[\s\S]*type: boolean[\s\S]*default: false/);
  assert.doesNotMatch(on, /pull_request/);
  assert.doesNotMatch(on, /branches/);
  assert.match(y, /if: github\.event_name == 'workflow_dispatch' && inputs\.publish && startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  // Trusted publishing: npm exchanges the job's OIDC token, so no long-lived npm token or secret is read anywhere.
  assert.doesNotMatch(y, /NPM_TOKEN|NODE_AUTH_TOKEN|secrets\./);
  assert.match(jobOf(y, 'publish'), /npm 11\.5\.1/, 'the job fails early when npm is too old for trusted publishing');
  // Write permissions live only in the job that needs them: the builds read, release writes contents, publish mints the id token.
  for (const build of ['build', 'build-linux']) {
    assert.doesNotMatch(jobOf(y, build), /: write/, build);
    assert.doesNotMatch(jobOf(y, build), /npm publish/, build);
    assert.doesNotMatch(jobOf(y, build), /NPM_TOKEN/, build);
    assert.doesNotMatch(jobOf(y, build), /secrets\./, build);
  }
  assert.match(jobOf(y, 'github-release'), /contents: write/);
  assert.doesNotMatch(jobOf(y, 'github-release'), /id-token/);
  assert.match(jobOf(y, 'publish'), /id-token: write/);
  assert.doesNotMatch(jobOf(y, 'publish'), /contents: write/);
  // Both platform packages go out before the wrapper that depends on them.
  const win = y.indexOf('npm publish dist/pack/diegocortes07-aether-win32-x64-');
  const linux = y.indexOf('npm publish dist/linux-x64/pack/diegocortes07-aether-linux-x64-');
  const wrapper = y.indexOf('npm publish dist/pack/diegocortes07-aether-[0-9]');
  assert.ok(win > 0 && linux > 0 && wrapper > win && wrapper > linux, 'platform packages are published first');
  assert.equal((y.match(/npm publish [^\n]+ --access public\n/g) ?? []).length, 3, 'three public publishes');
  assert.match(y, /startsWith\(github\.ref, 'refs\/tags\/v'\)/);
});

test('release workflow: Windows stays on windows-latest and Linux builds on ubuntu-22.04 behind the glibc 2.35 gate', () => {
  const y = read('.github', 'workflows', 'release.yml');
  assert.match(jobOf(y, 'build'), /runs-on: windows-latest/);
  const linux = jobOf(y, 'build-linux');
  assert.match(linux, /runs-on: ubuntu-22\.04/, 'glibc 2.35: compatible with Ubuntu 22.04+, Debian 12+, Fedora, Arch and WSL2');
  assert.match(linux, /cargo build --release --bin aether-tui --bin aether-observer --bin agent-radar-history --bin aether-agy-statusline/);
  for (const job of [jobOf(y, 'build'), linux]) {
    assert.match(job, /for \w+ in aether-tui aether-observer agent-radar-history aether-agy-statusline; do cp /, 'the status line hook is collected with the rest');
  }
  assert.match(linux, /cargo build --release --manifest-path crates\/aether-worktrees\/Cargo\.toml/);
  assert.match(linux, /chmod 0755/);
  assert.match(linux, /node scripts\/check-glibc\.mjs --max 2\.35 /, 'a binary needing a newer glibc fails the job');
  assert.match(linux, /node scripts\/npm-stage\.mjs --target linux-x64 --bin-dir /);
  assert.match(linux, /node scripts\/npm-e2e\.mjs --target linux-x64 --bin-dir /);
  assert.match(linux, /npm pack \.\/npm\/aether-linux-x64 --pack-destination dist\/linux-x64\/pack/);
  assert.match(linux, /SHA256SUMS/);
  assert.ok(linux.indexOf('check-glibc.mjs') < linux.indexOf('npm-stage.mjs'), 'the gate runs before anything is staged or packed');
  assert.match(linux, /actions\/upload-artifact@v4/);
  // The release and the publish need both builds, and consume the Linux artifact next to the Windows one.
  for (const job of ['github-release', 'publish']) {
    const text = jobOf(y, job);
    assert.match(text, /needs: \[build, build-linux\]/, job);
    assert.match(text, /name: aether-release-linux-x64/, job);
    assert.match(text, /path: dist\/linux-x64/, job);
  }
  assert.match(jobOf(y, 'github-release'), /dist\/linux-x64\/pack\/\*\.tgz/);
  assert.match(jobOf(y, 'github-release'), /dist\/linux-x64\/SHA256SUMS-linux-x64\.txt/);
});

test('ci workflow: Linux runs the whole suite and nothing in CI can publish', () => {
  const y = read('.github', 'workflows', 'ci.yml');
  const linux = jobOf(y, 'test-linux');
  assert.match(linux, /runs-on: ubuntu-latest/);
  assert.match(linux, /apt-get install -y zsh/, 'the Zsh console tests print SKIP without it');
  assert.match(linux, /npm ci/);
  assert.match(linux, /cargo test --manifest-path crates\/aether-worktrees\/Cargo\.toml/);
  assert.match(linux, /working-directory: src-tauri\n\s+run: cargo test/);
  assert.match(linux, /run: npm test/);
  assert.doesNotMatch(linux, /libdbus/, 'keyring is built with vendored libdbus');
  assert.match(jobOf(y, 'test'), /runs-on: windows-latest/);
  assert.doesNotMatch(y, /npm publish|NPM_TOKEN|: write/);
});

test('workflows: a pull request only reads, and only a version tag can create a release or write', () => {
  const ci = read('.github', 'workflows', 'ci.yml');
  const release = read('.github', 'workflows', 'release.yml');
  assert.match(ci, /^permissions:\n  contents: read$/m);
  assert.match(ci, /^on:\n  push:\n    branches: \[main\]\n  pull_request:$/m);
  assert.doesNotMatch(ci, /pull_request_target|secrets\.|contents: write|id-token/);
  assert.match(release, /^permissions:\n  contents: read$/m);
  const job = (name) => release.split(new RegExp(`^  ${name}:\n`, 'm'))[1].split(/^  [a-z-]+:\n/m)[0];
  assert.match(job('github-release'), /if: startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(job('github-release'), /contents: write/);
  for (const name of ['build', 'build-linux', 'publish']) assert.doesNotMatch(job(name), /contents: write/, name);
  assert.equal((release.match(/contents: write/g) ?? []).length, 1, 'one job may write');
  assert.equal((release.match(/id-token: write/g) ?? []).length, 1, 'only publish gets the OIDC token');
  assert.doesNotMatch(release, /echo[^\n]*(NODE_AUTH_TOKEN|NPM_TOKEN|secrets\.)/);
});

test('npm-stage and npm-e2e on a host that is neither target say which targets exist and that --target selects one', () => {
  // The scripts run as a child whose `process.arch` is arm64, so the case does not depend on the machine running the tests.
  const sentence = 'plataforma no compatible (' + process.platform + '-arm64): solo hay paquetes para win32-x64 y linux-x64; elige uno con --target <objetivo>';
  assert.throws(() => hostTarget(process.platform, 'arm64'), { message: sentence });
  for (const [script, prefix] of [['npm-stage.mjs', 'npm-stage falló: '], ['npm-e2e.mjs', 'e2e FALLÓ en el paso «objetivo»: ']]) {
    const run = spawnSync(process.execPath, ['--import', "data:text/javascript,Object.defineProperty(process,'arch',{value:'arm64'})", path.join(root, 'scripts', script), '--bin-dir', path.join(tmpdir(), 'aether-no-such-bin-dir')], { encoding: 'utf8' });
    assert.equal(run.status, 1, script);
    assert.equal(run.stdout, '', script);
    assert.equal(run.stderr, prefix + sentence + '\n', script);
    assert.match(run.stderr, /win32-x64 y linux-x64/);
    assert.match(run.stderr, /--target/);
  }
});

// ---- update prompt: on opening Aether, a newer npm version is offered with a yes/no question ----

test('versions compare as x.y.z numbers and only plain releases count', () => {
  assert.deepEqual(w.parseVersion('1.10.2'), [1, 10, 2]);
  for (const bad of ['1.2', 'v1.2.3', '1.2.3-beta.1', '1.2.3 ', '', undefined, '1.2.3; rm -rf /']) assert.equal(w.parseVersion(bad), null, String(bad));
  assert.equal(w.isNewer('1.1.0', '1.0.0'), true);
  assert.equal(w.isNewer('1.10.0', '1.9.9'), true, 'numeric, not alphabetical');
  assert.equal(w.isNewer('1.0.0', '1.0.0'), false);
  assert.equal(w.isNewer('0.9.0', '1.0.0'), false);
  assert.equal(w.isNewer('2.0.0-rc.1', '1.0.0'), false, 'a prerelease is never offered');
});

test('only s, si, sí, y and yes accept the update; anything else, empty included, declines', () => {
  for (const yes of ['s', 'S', 'si', 'Sí', ' sí \r', 'y', 'YES', 's�', 's¡']) assert.equal(w.isYes(yes), true, JSON.stringify(yes));
  for (const no of ['', 'n', 'no', 'sip', 'ok', 'n�', null]) assert.equal(w.isYes(no), false, String(no));
});

test('the update state lives in the state folder Aether already uses', () => {
  assert.equal(w.updateStateFile('win32', { LOCALAPPDATA: 'C:\\Users\\a\\AppData\\Local' }, 'C:\\Users\\a'), path.win32.join('C:\\Users\\a\\AppData\\Local', 'agent-radar', 'update-check.json'));
  assert.equal(w.updateStateFile('win32', {}, 'C:\\Users\\a'), null, 'no LOCALAPPDATA: no state file');
  assert.equal(w.updateStateFile('linux', { XDG_STATE_HOME: '/x/state' }, '/home/a'), path.posix.join('/x/state', 'aether', 'update-check.json'));
  assert.equal(w.updateStateFile('linux', { XDG_STATE_HOME: 'relative' }, '/home/a'), path.posix.join('/home/a', '.local', 'state', 'aether', 'update-check.json'));
  assert.equal(w.updateStateFile('linux', {}, '/home/a'), path.posix.join('/home/a', '.local', 'state', 'aether', 'update-check.json'));
});

/** Every side effect of the update flow, recorded; `answer`/`latest` drive it. */
function updateDeps({ answer = 'n', latest = '1.1.0', fetchFails = false, cache = null, npmStatus = 0, relaunchStatus = 7, ...over } = {}) {
  const log = { asked: [], spawned: [], written: [], out: '', err: '', fetched: 0 };
  const deps = {
    version: '1.0.0', platform: 'linux', arch: 'x64', env: {}, interactive: true, now: () => 1_000_000_000_000,
    fetchLatest: async () => { log.fetched++; if (fetchFails) throw new Error('offline'); return latest; },
    ask: (q) => { log.asked.push(q); return answer; },
    readCache: () => cache, writeCache: (c) => log.written.push(c),
    resolve: () => path.join(path.sep, 'g', 'aether-linux-x64', 'package.json'),
    spawn: (cmd, args, opts) => {
      log.spawned.push({ cmd, args, opts });
      if (cmd === 'npm') return { status: npmStatus };
      if (cmd === '/usr/bin/node') return { status: relaunchStatus };
      return { status: 0 };
    },
    execPath: '/usr/bin/node', script: '/g/aether/bin/aether.js',
    out: (s) => { log.out += s; }, err: (s) => { log.err += s; },
    ...over,
  };
  return { deps, log };
}

test('opening Aether with a newer version asks «¿Actualizar a vX?» and a no keeps the current version', async () => {
  for (const argv of [[], ['setup']]) {
    const { deps, log } = updateDeps({ answer: 'n' });
    assert.equal(await w.maybeUpdate(argv, deps), null, 'null: go on and open this version');
    assert.equal(log.asked.length, 1);
    assert.match(log.asked[0], /v1\.1\.0/);
    assert.match(log.asked[0], /tienes v1\.0\.0/);
    assert.match(log.asked[0], /¿Actualizar a v1\.1\.0\? \(s\/n\) $/);
    assert.deepEqual(log.spawned, [], 'nothing is installed or stopped');
    assert.match(log.out, /npm install -g @diegocortes07\/aether@latest/, 'says how to update later');
    assert.deepEqual(log.written, [{ checkedAt: 1_000_000_000_000, latest: '1.1.0' }], 'not asked again until the next check');
  }
});

test('a yes stops the observer, installs exactly that version with npm and opens the new one without asking again', async () => {
  for (const platform of ['linux', 'win32']) {
    const { deps, log } = updateDeps({ answer: 'sí', platform, env: { KEEP: '1' } });
    assert.equal(await w.maybeUpdate(['setup'], deps), 7, 'the exit code of the new version');
    const [stop, npm, relaunch] = log.spawned;
    assert.equal(log.spawned.length, 3);
    assert.equal(path.basename(stop.cmd), platform === 'win32' ? 'aether-tui.exe' : 'aether-tui');
    assert.deepEqual(stop.args, ['--observer-stop'], 'the running observer would keep its executable busy');
    assert.equal(stop.opts.timeout, 10_000, 'a stuck observer stop cannot hold the launch');
    if (platform === 'win32') {
      // npm.cmd needs a shell, and the shell gets one string: arguments next to `shell: true` are deprecated (DEP0190).
      assert.deepEqual([npm.cmd, npm.args, npm.opts.shell], ['npm install -g @diegocortes07/aether@1.1.0', [], true]);
    } else {
      assert.deepEqual([npm.cmd, npm.args, npm.opts.shell], ['npm', ['install', '-g', '@diegocortes07/aether@1.1.0'], undefined]);
    }
    assert.equal(npm.opts.stdio, 'inherit');
    assert.equal(relaunch.cmd, '/usr/bin/node');
    assert.deepEqual(relaunch.args, ['/g/aether/bin/aether.js', 'setup']);
    assert.equal(relaunch.opts.env.AETHER_JUST_UPDATED, '1', 'the new version does not ask again');
    assert.equal(relaunch.opts.env.AETHER_NO_UPDATE_CHECK, undefined, 'the user switch is left alone');
    assert.equal(relaunch.opts.env.KEEP, '1');
    assert.match(log.out, /v1\.1\.0/);
  }
});

test('a failed npm install says how to update by hand and opens the current version', async () => {
  const { deps, log } = updateDeps({ answer: 's', npmStatus: 1 });
  assert.equal(await w.maybeUpdate([], deps), null);
  assert.equal(log.spawned.length, 2, 'observer stop and npm, no relaunch');
  assert.match(log.err, /No se pudo actualizar/);
  assert.match(log.err, /npm install -g @diegocortes07\/aether@latest/);
});

test('no question when it cannot or should not be asked, and at most one check a day', async () => {
  const skipped = [
    ['history'], ['worktrees', 'list'], ['stop'], ['--help'], ['-v'], ['nope'],
  ].map((argv) => ({ argv, over: {} }));
  skipped.push({ argv: [], over: { interactive: false } });
  skipped.push({ argv: [], over: { env: { AETHER_OFFLINE: '1' } } });
  skipped.push({ argv: [], over: { env: { AETHER_NO_UPDATE_CHECK: '1' } } });
  skipped.push({ argv: [], over: { env: { AETHER_JUST_UPDATED: '1' } } });
  skipped.push({ argv: [], over: { cache: { checkedAt: 1_000_000_000_000 - 60_000, latest: '1.1.0' } } });
  for (const { argv, over } of skipped) {
    const { deps, log } = updateDeps({ answer: 's', ...over });
    assert.equal(await w.maybeUpdate(argv, deps), null, JSON.stringify({ argv, over }));
    assert.equal(log.fetched, 0, JSON.stringify({ argv, over }));
    assert.deepEqual([log.asked, log.spawned, log.written], [[], [], []], JSON.stringify({ argv, over }));
  }
  // A day later the registry is asked again.
  const { deps, log } = updateDeps({ answer: 'n', cache: { checkedAt: 1_000_000_000_000 - 25 * 3600_000, latest: '1.0.0' } });
  await w.maybeUpdate([], deps);
  assert.equal(log.fetched, 1);
});

test('an unreachable registry, the same version or a bad answer from it never asks and never blocks the launch', async () => {
  for (const over of [{ fetchFails: true }, { latest: '1.0.0' }, { latest: 'not-a-version' }, { latest: '0.9.0' }]) {
    const { deps, log } = updateDeps({ answer: 's', ...over });
    assert.equal(await w.maybeUpdate([], deps), null, JSON.stringify(over));
    assert.deepEqual([log.asked, log.spawned, log.err], [[], [], ''], JSON.stringify(over));
    assert.equal(log.written.length, 1, 'remembered, so an offline machine does not wait at every launch');
  }
});

test('run opens this version whatever the update step throws, and the relaunch marker never reaches Aether', async () => {
  const launched = [];
  const base = {
    platform: 'linux', arch: 'x64', interactive: true, ensureExecutable: () => {},
    resolve: () => path.join(path.sep, 'g', 'aether-linux-x64', 'package.json'),
    spawn: (cmd, args, opts) => { launched.push({ cmd, args, env: opts.env }); return { status: 0 }; },
  };
  // A broken state folder (here: the cache read throws) must not stop the launch.
  assert.equal(await w.run([], { ...base, env: { KEEP: '1' }, readCache: () => { throw new Error('boom'); } }), 0);
  assert.equal(path.basename(launched[0].cmd), 'aether-tui');
  assert.equal(launched[0].env.KEEP, '1');
  // Right after an update: no question, and the marker is gone from what Aether and its consoles inherit.
  const env = { AETHER_JUST_UPDATED: '1', KEEP: '1' };
  assert.equal(await w.run(['history', '--x'], { ...base, env, fetchLatest: async () => assert.fail('no check') }), 0);
  assert.equal(launched[1].env.AETHER_JUST_UPDATED, undefined);
  assert.equal(env.AETHER_JUST_UPDATED, undefined);
  assert.deepEqual(launched[1].args, ['--x']);
});

test('the help says how to turn the update question off', () => {
  assert.match(w.HELP, /AETHER_NO_UPDATE_CHECK=1/);
});
