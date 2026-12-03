#!/usr/bin/env node
'use strict';
// Aether launcher: maps `aether <subcommand>` onto the native executables shipped by the platform package.
// No dependencies; the pure functions are exported for tests and the process wiring only runs as the entry point.
const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

/** `process.platform-process.arch` → the package that holds the binaries and the suffix of their file names. */
const TARGETS = {
  'win32-x64': { pkg: '@diegocortes07/aether-win32-x64', suffix: '.exe' },
  'linux-x64': { pkg: '@diegocortes07/aether-linux-x64', suffix: '' },
};

const HELP = `Aether: centro de mando en terminal para agentes de programación con IA.

Uso:
  aether                       Abre la TUI de Aether
  aether setup                 Asistente guiado de configuración
  aether stop                  Detiene el observador en segundo plano
  aether history <args...>     Historial de sesiones (agent-radar-history)
  aether worktrees <args...>   Gestor de worktrees de git (aether-worktrees)
  aether --help, -h            Muestra esta ayuda
  aether --version, -v         Muestra la versión

Requiere Windows 64-bit (x64) o Linux 64-bit (x64).
`;

/** The platform entry of `TARGETS`, or null when no binary package is built for it. */
function targetFor(platform, arch) {
  return Object.hasOwn(TARGETS, `${platform}-${arch}`) ? TARGETS[`${platform}-${arch}`] : null;
}

/** Maps argv (without node/script) to what the wrapper must do: answer itself or run an executable (named for `platform`). */
function resolveCommand(argv, platform = process.platform) {
  const [first, ...rest] = argv;
  const suffix = platform === 'win32' ? '.exe' : '';
  if (first === '--help' || first === '-h') return { kind: 'help' };
  if (first === '--version' || first === '-v') return { kind: 'version' };
  if (first === undefined) return { kind: 'run', exe: `aether-tui${suffix}`, args: [] };
  if (first === 'setup') return { kind: 'run', exe: `aether-tui${suffix}`, args: ['--setup'] };
  if (first === 'stop') return { kind: 'run', exe: `aether-tui${suffix}`, args: ['--observer-stop'] };
  if (first === 'history') return { kind: 'run', exe: `agent-radar-history${suffix}`, args: rest };
  if (first === 'worktrees') return { kind: 'run', exe: `aether-worktrees${suffix}`, args: rest };
  return { kind: 'unknown', command: first };
}

/** True only on Windows x64 and Linux x64, the platforms the binaries are built for. */
function isSupportedPlatform(platform, arch) {
  return targetFor(platform, arch) !== null;
}

/** Spanish explanation shown when the platform or its binary package is unusable. */
function missingBinaryMessage(reason) {
  return [
    `Aether: ${reason}`,
    'Aether requiere Windows 64-bit (win32-x64) o Linux 64-bit (linux-x64).',
    'Instálalo en un Windows o Linux x64 con: npm install -g @diegocortes07/aether',
    'O compílalo desde el código fuente: cargo build --release (ver README, «Desarrollo desde el código fuente»).',
    '',
  ].join('\n');
}

/** Directory holding the executables, or an error reason. `resolve` is injectable for tests. */
function findBinDir(pkg, resolve = require.resolve) {
  try {
    return { dir: path.join(path.dirname(resolve(`${pkg}/package.json`)), 'bin') };
  } catch {
    return { error: `no se encontró el paquete de binarios ${pkg}.` };
  }
}

/** Env handed to the executables: absolute paths of the packaged statusline script and hooks template (feature L5). */
function assetEnv(packageRoot, base = process.env) {
  return {
    ...base,
    AETHER_STATUSLINE_SCRIPT: path.join(packageRoot, 'assets', 'claude-statusline.mjs'),
    AETHER_HOOKS_TEMPLATE: path.join(packageRoot, 'assets', 'claude-code-hooks.json'),
  };
}

/**
 * Gives `file` the execute bits that match the read bits it already has (0644 → 0755, 0600 → 0700, 0640 → 0750) when a tarball
 * extraction lost them. Only a regular file (never a link, so a link's target keeps its mode) that sits directly in `binDir`
 * is touched; an executable, missing or any other file is left alone and spawning it reports the real problem.
 */
function ensureExecutable(file, binDir) {
  if (!binDir) return;
  let fd;
  try {
    if (fs.realpathSync(path.dirname(file)) !== fs.realpathSync(binDir)) return;
    const seen = fs.lstatSync(file);
    if (!seen.isFile() || (seen.mode & 0o111) !== 0) return;
    // O_NOFOLLOW: a link swapped in after the check is refused, and the mode is set on the very file that was opened.
    fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0));
    const opened = fs.fstatSync(fd);
    if (!opened.isFile() || opened.ino !== seen.ino || opened.dev !== seen.dev) return;
    fs.fchmodSync(fd, (opened.mode & 0o7777) | ((opened.mode & 0o444) >> 2));
  } catch {
    // Not there or not ours to change: spawning it will report the real problem.
  } finally {
    if (fd !== undefined) fs.closeSync(fd);
  }
}

/** Exit code for a finished child: its own code, or 1 when it died from a signal / failed to start. */
function exitCodeOf(result) {
  if (result.error || result.signal) return 1;
  return typeof result.status === 'number' ? result.status : 1;
}

/** Runs the wrapper; returns the process exit code. Side effects are injectable for tests. */
function main(argv, deps = {}) {
  const {
    platform = process.platform, arch = process.arch, resolve = require.resolve,
    spawn = spawnSync, out = (s) => process.stdout.write(s), err = (s) => process.stderr.write(s),
    packageRoot = path.join(__dirname, '..'), env = process.env, ensureExecutable: repair = ensureExecutable,
  } = deps;
  const cmd = resolveCommand(argv, platform);
  if (cmd.kind === 'help') { out(HELP); return 0; }
  if (cmd.kind === 'version') { out(`${require('../package.json').version}\n`); return 0; }
  if (cmd.kind === 'unknown') {
    err(`Aether: subcomando desconocido «${cmd.command}».\n\n${HELP}`);
    return 1;
  }
  const target = targetFor(platform, arch);
  if (!target) {
    err(missingBinaryMessage(`plataforma no compatible (${platform}-${arch}).`));
    return 1;
  }
  const found = findBinDir(target.pkg, resolve);
  if (found.error) { err(missingBinaryMessage(found.error)); return 1; }
  const exe = path.join(found.dir, cmd.exe);
  // Only the binary about to run, inside its own package folder, and only where a mode exists.
  if (platform !== 'win32') repair(exe, found.dir);
  const result = spawn(exe, cmd.args, { stdio: 'inherit', env: assetEnv(packageRoot, env) });
  if (result.error) {
    err(missingBinaryMessage(`no se pudo ejecutar ${cmd.exe} (${result.error.code || 'error'}).`));
    return 1;
  }
  return exitCodeOf(result);
}

module.exports = { resolveCommand, isSupportedPlatform, missingBinaryMessage, findBinDir, assetEnv, ensureExecutable, exitCodeOf, main, HELP, TARGETS };

if (require.main === module) process.exitCode = main(process.argv.slice(2));
