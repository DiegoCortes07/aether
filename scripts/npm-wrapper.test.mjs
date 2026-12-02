import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { stage, checkVersionSync, readCargoVersion, EXES } from './npm-stage.mjs';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const w = require('../npm/aether/bin/aether.js');
// A Windows checkout with core.autocrlf gives CRLF files; the assertions below are written against LF.
const read = (...p) => readFileSync(path.join(root, ...p), 'utf8').replace(/\r\n/g, '\n');

test('every subcommand maps to its executable and arguments', () => {
  assert.deepEqual(w.resolveCommand([]), { kind: 'run', exe: 'aether-tui.exe', args: [] });
  assert.deepEqual(w.resolveCommand(['setup']), { kind: 'run', exe: 'aether-tui.exe', args: ['--setup'] });
  assert.deepEqual(w.resolveCommand(['stop']), { kind: 'run', exe: 'aether-tui.exe', args: ['--observer-stop'] });
  assert.deepEqual(w.resolveCommand(['history', '--help', 'x']), { kind: 'run', exe: 'agent-radar-history.exe', args: ['--help', 'x'] });
  assert.deepEqual(w.resolveCommand(['worktrees', 'list', '-a']), { kind: 'run', exe: 'aether-worktrees.exe', args: ['list', '-a'] });
  assert.deepEqual(w.resolveCommand(['nope']), { kind: 'unknown', command: 'nope' });
});

test('help and version are answered by the wrapper without launching anything', () => {
  for (const f of ['--help', '-h']) assert.deepEqual(w.resolveCommand([f]), { kind: 'help' });
  for (const f of ['--version', '-v']) assert.deepEqual(w.resolveCommand([f]), { kind: 'version' });
  let out = '';
  const spawn = () => assert.fail('must not spawn');
  assert.equal(w.main(['--help'], { spawn, out: (s) => { out += s; } }), 0);
  assert.match(out, /aether setup/);
  assert.match(out, /Windows 64-bit/);
  out = '';
  assert.equal(w.main(['-v'], { spawn, out: (s) => { out += s; } }), 0);
  assert.equal(out.trim(), JSON.parse(read('npm', 'aether', 'package.json')).version);
});

test('unsupported platform exits 1 with the Spanish install/build message', () => {
  let err = '';
  const code = w.main(['setup'], { platform: 'linux', arch: 'x64', spawn: () => assert.fail('no spawn'), err: (s) => { err += s; } });
  assert.equal(code, 1);
  assert.match(err, /Windows 64-bit/);
  assert.match(err, /npm install -g @diegocortes07\/aether/);
  assert.match(err, /cargo build --release/);
  assert.match(err, /Desarrollo desde el código fuente/);
  assert.equal(w.isSupportedPlatform('win32', 'x64'), true);
  assert.equal(w.isSupportedPlatform('win32', 'arm64'), false);
  assert.equal(w.isSupportedPlatform('darwin', 'arm64'), false);
});

test('missing binary package exits 1 with the same message', () => {
  let err = '';
  const resolve = () => { throw new Error('MODULE_NOT_FOUND'); };
  const code = w.main([], { platform: 'win32', arch: 'x64', resolve, spawn: () => assert.fail('no spawn'), err: (s) => { err += s; } });
  assert.equal(code, 1);
  assert.match(err, /@diegocortes07\/aether-win32-x64/);
  assert.match(err, /Windows 64-bit/);
});

test('launch passes args, inherits stdio, sets asset env and propagates the exit code', () => {
  const calls = [];
  const spawn = (exe, args, opts) => { calls.push({ exe, args, opts }); return { status: 7 }; };
  const resolve = () => path.join('C:', 'g', 'aether-win32-x64', 'package.json');
  const code = w.main(['history', '--help'], { platform: 'win32', arch: 'x64', resolve, spawn, packageRoot: path.join('C:', 'g', 'aether'), env: { KEEP: '1' } });
  assert.equal(code, 7);
  assert.equal(calls[0].exe, path.join('C:', 'g', 'aether-win32-x64', 'bin', 'agent-radar-history.exe'));
  assert.deepEqual(calls[0].args, ['--help']);
  assert.equal(calls[0].opts.stdio, 'inherit');
  assert.equal(calls[0].opts.env.KEEP, '1');
  assert.equal(calls[0].opts.env.AETHER_STATUSLINE_SCRIPT, path.join('C:', 'g', 'aether', 'assets', 'claude-statusline.mjs'));
  assert.equal(calls[0].opts.env.AETHER_HOOKS_TEMPLATE, path.join('C:', 'g', 'aether', 'assets', 'claude-code-hooks.json'));
});

test('signals and spawn errors become a non-zero exit code', () => {
  assert.equal(w.exitCodeOf({ status: null, signal: 'SIGTERM' }), 1);
  assert.equal(w.exitCodeOf({ status: 0 }), 0);
  assert.equal(w.exitCodeOf({ error: new Error('x') }), 1);
});

test('package manifests: names, bin, platform pins and one shared version', () => {
  const wrapper = JSON.parse(read('npm', 'aether', 'package.json'));
  const bin = JSON.parse(read('npm', 'aether-win32-x64', 'package.json'));
  assert.equal(wrapper.name, '@diegocortes07/aether');
  assert.deepEqual(wrapper.bin, { aether: 'bin/aether.js' });
  assert.equal(wrapper.engines.node, '>=18');
  assert.deepEqual(bin.os, ['win32']);
  assert.deepEqual(bin.cpu, ['x64']);
  assert.equal(bin.scripts, undefined);
  assert.equal(wrapper.optionalDependencies[bin.name], bin.version);
  assert.deepEqual(checkVersionSync(wrapper, bin), []);
  assert.equal(wrapper.version, readCargoVersion(read('src-tauri', 'Cargo.toml')));
});

test('checkVersionSync reports every divergence', () => {
  const problems = checkVersionSync(
    { version: '1.0.0', optionalDependencies: { b: '0.9.0' } },
    { name: 'b', version: '1.1.0' },
  );
  assert.equal(problems.length, 2);
});

test('stage copies assets and exes, syncs versions and writes SHA256SUMS.txt', () => {
  const tmp = mkdtempSync(path.join(tmpdir(), 'aether-stage-'));
  try {
    const repo = path.join(tmp, 'repo');
    const binDir = path.join(tmp, 'bins');
    for (const d of ['scripts', 'docs', 'src-tauri', 'npm/aether', 'npm/aether-win32-x64']) mkdirSync(path.join(repo, d), { recursive: true });
    mkdirSync(binDir, { recursive: true });
    writeFileSync(path.join(repo, 'scripts', 'claude-statusline.mjs'), '// s');
    writeFileSync(path.join(repo, 'docs', 'claude-code-hooks.json'), '{}');
    writeFileSync(path.join(repo, 'src-tauri', 'Cargo.toml'), '[package]\nname = "x"\nversion = "2.3.4"\n\n[dependencies]\nfoo = { version = "9.9.9" }\n');
    writeFileSync(path.join(repo, 'npm/aether/package.json'), JSON.stringify({ name: 'w', version: '1.0.0', optionalDependencies: { b: '1.0.0' } }));
    writeFileSync(path.join(repo, 'npm/aether-win32-x64/package.json'), JSON.stringify({ name: 'b', version: '1.0.0' }));
    for (const e of EXES) writeFileSync(path.join(binDir, e), `bytes-${e}`);

    const r = stage({ repoRoot: repo, binDir });
    assert.equal(r.version, '2.3.4');
    assert.ok(existsSync(path.join(repo, 'npm/aether/assets/claude-statusline.mjs')));
    assert.ok(existsSync(path.join(repo, 'npm/aether/assets/claude-code-hooks.json')));
    for (const e of EXES) assert.ok(existsSync(path.join(repo, 'npm/aether-win32-x64/bin', e)));
    const w2 = JSON.parse(readFileSync(path.join(repo, 'npm/aether/package.json'), 'utf8'));
    const b2 = JSON.parse(readFileSync(path.join(repo, 'npm/aether-win32-x64/package.json'), 'utf8'));
    assert.equal(w2.version, '2.3.4');
    assert.equal(b2.version, '2.3.4');
    assert.equal(w2.optionalDependencies.b, '2.3.4');
    const sums = readFileSync(r.sumsPath, 'utf8');
    const hash = createHash('sha256').update('bytes-aether-tui.exe').digest('hex');
    assert.ok(sums.includes(`${hash}  aether-tui.exe`));

    rmSync(path.join(binDir, 'aether-worktrees.exe'));
    assert.throws(() => stage({ repoRoot: repo, binDir }), /aether-worktrees\.exe/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('release workflow: only v* tags and manual dispatch; publish is gated and ordered', () => {
  const y = read('.github', 'workflows', 'release.yml');
  const on = y.slice(y.indexOf('\non:'), y.indexOf('\npermissions:'));
  assert.match(on, /push:\s*\n\s+tags: \['v\*'\]/);
  assert.match(on, /workflow_dispatch:/);
  assert.match(on, /publish:[\s\S]*type: boolean[\s\S]*default: false/);
  assert.doesNotMatch(on, /pull_request/);
  assert.doesNotMatch(on, /branches/);
  assert.match(y, /if: github\.event_name == 'workflow_dispatch' && inputs\.publish && startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(y, /NODE_AUTH_TOKEN: \$\{\{ secrets\.NPM_TOKEN \}\}/);
  // Write permissions live only in the job that needs them: build reads, release writes contents, publish mints the id token.
  const job = (name) => { const at = y.indexOf(`\n  ${name}:\n`); const next = y.slice(at + 1).search(/\n  [a-z-]+:\n/); return y.slice(at, next < 0 ? undefined : at + 1 + next); };
  assert.doesNotMatch(job('build'), /: write/);
  assert.doesNotMatch(job('build'), /npm publish/);
  assert.match(job('github-release'), /contents: write/);
  assert.doesNotMatch(job('github-release'), /id-token/);
  assert.match(job('publish'), /id-token: write/);
  assert.doesNotMatch(job('publish'), /contents: write/);
  const first = y.indexOf('npm publish dist/pack/diegocortes07-aether-win32-x64-');
  const second = y.indexOf('npm publish dist/pack/diegocortes07-aether-[0-9]', first);
  assert.ok(first > 0 && second > first, 'binary package is published first');
  assert.match(y, /--provenance --access public/);
  assert.match(y, /startsWith\(github\.ref, 'refs\/tags\/v'\)/);
});
