#!/usr/bin/env node
'use strict';
// Aether launcher: maps `aether <subcommand>` onto the native executables shipped by the platform package.
// No dependencies; the pure functions are exported for tests and the process wiring only runs as the entry point.
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const BIN_PACKAGE = '@diegocortes07/aether-win32-x64';

const HELP = `Aether: centro de mando en terminal para agentes de programación con IA.

Uso:
  aether                       Abre la TUI de Aether
  aether setup                 Asistente guiado de configuración
  aether stop                  Detiene el observador en segundo plano
  aether history <args...>     Historial de sesiones (agent-radar-history)
  aether worktrees <args...>   Gestor de worktrees de git (aether-worktrees)
  aether --help, -h            Muestra esta ayuda
  aether --version, -v         Muestra la versión

Requiere Windows 64-bit.
`;

/** Maps argv (without node/script) to what the wrapper must do: answer itself or run an executable. */
function resolveCommand(argv) {
  const [first, ...rest] = argv;
  if (first === '--help' || first === '-h') return { kind: 'help' };
  if (first === '--version' || first === '-v') return { kind: 'version' };
  if (first === undefined) return { kind: 'run', exe: 'aether-tui.exe', args: [] };
  if (first === 'setup') return { kind: 'run', exe: 'aether-tui.exe', args: ['--setup'] };
  if (first === 'stop') return { kind: 'run', exe: 'aether-tui.exe', args: ['--observer-stop'] };
  if (first === 'history') return { kind: 'run', exe: 'agent-radar-history.exe', args: rest };
  if (first === 'worktrees') return { kind: 'run', exe: 'aether-worktrees.exe', args: rest };
  return { kind: 'unknown', command: first };
}

/** True only on Windows 64-bit, the one platform the binaries are built for. */
function isSupportedPlatform(platform, arch) {
  return platform === 'win32' && arch === 'x64';
}

/** Spanish explanation shown when the platform or its binary package is unusable. */
function missingBinaryMessage(reason) {
  return [
    `Aether: ${reason}`,
    'Aether requiere Windows 64-bit (win32-x64).',
    'Instálalo en un Windows x64 con: npm install -g @diegocortes07/aether',
    'O compílalo desde el código fuente: cargo build --release (ver README, «Desarrollo desde el código fuente»).',
    '',
  ].join('\n');
}

/** Directory holding the executables, or an error reason. `resolve` is injectable for tests. */
function findBinDir(resolve = require.resolve) {
  try {
    return { dir: path.join(path.dirname(resolve(`${BIN_PACKAGE}/package.json`)), 'bin') };
  } catch {
    return { error: `no se encontró el paquete de binarios ${BIN_PACKAGE}.` };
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
    packageRoot = path.join(__dirname, '..'), env = process.env,
  } = deps;
  const cmd = resolveCommand(argv);
  if (cmd.kind === 'help') { out(HELP); return 0; }
  if (cmd.kind === 'version') { out(`${require('../package.json').version}\n`); return 0; }
  if (cmd.kind === 'unknown') {
    err(`Aether: subcomando desconocido «${cmd.command}».\n\n${HELP}`);
    return 1;
  }
  if (!isSupportedPlatform(platform, arch)) {
    err(missingBinaryMessage(`plataforma no compatible (${platform}-${arch}).`));
    return 1;
  }
  const found = findBinDir(resolve);
  if (found.error) { err(missingBinaryMessage(found.error)); return 1; }
  const result = spawn(path.join(found.dir, cmd.exe), cmd.args, {
    stdio: 'inherit', env: assetEnv(packageRoot, env),
  });
  if (result.error) {
    err(missingBinaryMessage(`no se pudo ejecutar ${cmd.exe} (${result.error.code || 'error'}).`));
    return 1;
  }
  return exitCodeOf(result);
}

module.exports = { resolveCommand, isSupportedPlatform, missingBinaryMessage, findBinDir, assetEnv, exitCodeOf, main, HELP };

if (require.main === module) process.exitCode = main(process.argv.slice(2));
