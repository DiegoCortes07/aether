#!/usr/bin/env node
// The checks of this repository, in one place, with the environment they need:
//
//   node scripts/verify.mjs quick   type-checks both Rust crates and their tests and runs the standalone script tests
//   node scripts/verify.mjs full    what CI runs: every Rust test of both crates, then the UI tests
//
// Extra arguments after `--` go to the Rust test run of the main crate, to run only what a change touches:
//   node scripts/verify.mjs full -- --lib aether::dispatch
//
// The Rust suite builds git repositories under the temp directory and refuses one under AppData or inside another
// repository, so a plain `cargo test` fails dozens of tests on Windows. This points TEMP at a folder next to the
// checkout. `aether-worktrees verify` runs this script (`.aether/project.json`).
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const [level, ...rest] = process.argv.slice(2);
const split = rest.indexOf('--');
const extra = split === -1 ? [] : rest.slice(split + 1);

// Each step: program, arguments, and the folder it runs in. The main crate runs from `src-tauri` so cargo reads
// `src-tauri/.cargo/config.toml` (the fast linker); cargo finds its config from the current folder, not the manifest.
export function steps(level, extra = []) {
  const worktrees = ['cargo', ['test', '--manifest-path', 'crates/aether-worktrees/Cargo.toml'], '.'];
  const ui = [process.platform === 'win32' ? 'npm.cmd' : 'npm', ['test'], '.'];
  // The UI suite reads a fixture the Rust suite writes, so quick runs only the script tests that stand alone.
  const scripts = ['node', ['--test', 'scripts/aether-profile-extension.test.cjs', 'scripts/verify.test.mjs'], '.'];
  // Quick type-checks both crates; the small crate's own suite drives git for over a minute, so it runs in full only.
  const worktreesCheck = ['cargo', ['check', '--manifest-path', 'crates/aether-worktrees/Cargo.toml', '--all-targets'], '.'];
  if (level === 'quick') return [['cargo', ['check', '--lib', '--tests'], 'src-tauri'], worktreesCheck, scripts];
  if (level === 'full') return [['cargo', ['test', ...extra], 'src-tauri'], worktrees, ui];
  return null;
}

// The environment every step runs in: the temp folder below and, when `sccache` is installed and nothing chose a compiler
// wrapper already, that shared compiler cache, so a new worktree does not recompile every dependency from scratch.
export function environment(base, temp, onPath) {
  const env = { ...base, TEMP: temp, TMP: temp, TMPDIR: temp };
  if (!env.RUSTC_WRAPPER && onPath('sccache')) env.RUSTC_WRAPPER = 'sccache';
  return env;
}

// Whether `program` can be started by name from this environment's PATH.
export function onPath(program, env = process.env) {
  const exts = process.platform === 'win32' ? (env.PATHEXT || '.EXE;.CMD;.BAT').split(';') : [''];
  return (env.PATH || env.Path || '').split(path.delimiter).filter(Boolean)
    .some((dir) => exts.some((ext) => fs.existsSync(path.join(dir, program + ext))));
}

// A folder next to the checkout: outside AppData and outside any repository, shared by nothing else.
export function tempDir(checkout) {
  return path.join(path.dirname(checkout), '.aether-test-temp');
}

function main() {
  const plan = steps(level, extra);
  if (!plan) {
    console.error('uso: node scripts/verify.mjs quick|full [-- <argumentos de cargo test>]');
    return 2;
  }
  const temp = tempDir(root);
  fs.mkdirSync(temp, { recursive: true });
  const env = environment(process.env, temp, onPath);
  if (env.RUSTC_WRAPPER === 'sccache' && !process.env.RUSTC_WRAPPER) console.error('caché de compilación: sccache');
  const report = [];
  let failed = false;
  for (const [program, args, folder] of plan) {
    const label = `${program} ${args.join(' ')}${folder === '.' ? '' : `  (en ${folder})`}`;
    if (failed) { report.push(`no ejecutado   ${label}`); continue; }
    console.error(`\n== ${label}`);
    const started = Date.now();
    // `.cmd` shims need a shell on Windows; every argument here is fixed text or the caller's own test filter.
    const done = spawnSync(program, args, { cwd: path.join(root, folder), env, stdio: 'inherit', shell: program.endsWith('.cmd') });
    const seconds = ((Date.now() - started) / 1000).toFixed(1);
    failed = done.status !== 0;
    report.push(`${failed ? 'FALLÓ' : 'ok   '} ${seconds.padStart(7)} s  ${label}`);
  }
  console.error(`\nVerificación ${level}:`);
  for (const line of report) console.error(`  ${line}`);
  return failed ? 1 : 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exit(main());
