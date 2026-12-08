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
  aether agy-quota [acción]    Cuota de Antigravity: status (por defecto), install, uninstall, refresh
  aether --help, -h            Muestra esta ayuda
  aether --version, -v         Muestra la versión

Al abrir Aether (o aether setup), una vez al día se comprueba si hay una versión nueva en npm y se pregunta
si quieres actualizar (s/n). AETHER_NO_UPDATE_CHECK=1 o AETHER_OFFLINE=1 lo desactivan.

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
  if (first === 'agy-quota') return { kind: 'run', exe: `aether-tui${suffix}`, args: ['--agy-quota', ...rest] };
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

// ---- Update prompt ----------------------------------------------------------------------------------------------------
// Opening Aether (`aether`, `aether setup`) checks npm at most once a day. When a newer version exists it asks
// «¿Actualizar a vX? (s/n)»; a yes stops the observer (its running executable could not be replaced on Windows), runs
// `npm install -g @diegocortes07/aether@<that version>` and opens the new version. This runs here, before any Aether
// executable starts, so none of the files npm replaces is in use. Nothing is ever installed without a yes.

const PACKAGE = '@diegocortes07/aether';
const LATEST_URL = 'https://registry.npmjs.org/@diegocortes07%2Faether/latest';
const CHECK_EVERY_MS = 24 * 60 * 60 * 1000;
const CHECK_TIMEOUT_MS = 2000;
const MANUAL_UPDATE = `npm install -g ${PACKAGE}@latest`;
/** Set only on the relaunch right after an update, so the new version does not ask again; removed before Aether starts. */
const JUST_UPDATED = 'AETHER_JUST_UPDATED';
const OBSERVER_STOP_TIMEOUT_MS = 10_000;

/** `x.y.z` as three numbers; null for anything else (a prerelease, a `v` prefix, junk), so only plain releases count. */
function parseVersion(text) {
  const m = typeof text === 'string' ? /^(\d+)\.(\d+)\.(\d+)$/.exec(text) : null;
  return m ? m.slice(1).map(Number) : null;
}

/** True when `latest` is a plain release above `current`. */
function isNewer(latest, current) {
  const [a, b] = [parseVersion(latest), parseVersion(current)];
  if (!a || !b) return false;
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i] > b[i];
  return false;
}

/**
 * The answers that accept the update (s, si, sí, y, yes); anything else, an empty line included, declines. A Windows
 * console hands the line over in its own code page, so the `í` of `sí` can arrive as any other character: one letter
 * outside printable ASCII is read as that `i`.
 */
function isYes(answer) {
  if (typeof answer !== 'string') return false;
  const plain = answer.trim().toLowerCase().replace(/[^\x20-\x7e]/g, 'i');
  return ['s', 'si', 'y', 'yes'].includes(plain);
}

/** `update-check.json` in Aether's state folder: `%LOCALAPPDATA%\agent-radar` or `$XDG_STATE_HOME/aether` (`~/.local/state/aether`). */
function updateStateFile(platform, env, home) {
  const p = platform === 'win32' ? path.win32 : path.posix;
  if (platform === 'win32') {
    return env.LOCALAPPDATA && p.isAbsolute(env.LOCALAPPDATA) ? p.join(env.LOCALAPPDATA, 'agent-radar', 'update-check.json') : null;
  }
  const base = env.XDG_STATE_HOME && p.isAbsolute(env.XDG_STATE_HOME) ? env.XDG_STATE_HOME : home ? p.join(home, '.local', 'state') : null;
  return base ? p.join(base, 'aether', 'update-check.json') : null;
}

/** Only opening Aether asks, only in a terminal someone can answer, and never when switched off. */
function wantsUpdateCheck(argv, env, interactive) {
  const opensAether = argv.length === 0 || (argv.length === 1 && argv[0] === 'setup');
  return opensAether && interactive && env.AETHER_OFFLINE !== '1' && env.AETHER_NO_UPDATE_CHECK !== '1' && env[JUST_UPDATED] !== '1';
}

/** The version npm marks `latest`, or a rejection after `CHECK_TIMEOUT_MS`. */
async function fetchLatest() {
  const res = await fetch(LATEST_URL, { signal: AbortSignal.timeout(CHECK_TIMEOUT_MS), headers: { accept: 'application/json' } });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return (await res.json()).version;
}

/** One line typed at the terminal, read synchronously from fd 0 so no stdin stream is left open for the TUI. */
function askLine(question) {
  process.stdout.write(question);
  const buf = Buffer.alloc(256);
  let line = '';
  for (;;) {
    let n;
    try {
      n = fs.readSync(0, buf, 0, buf.length, null);
    } catch (e) {
      if (e.code === 'EAGAIN') { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 50); continue; }
      return '';
    }
    if (n === 0) return line;
    line += buf.toString('utf8', 0, n);
    if (line.includes('\n')) return line.split('\n')[0];
  }
}

function readUpdateCache(file) {
  try { return file ? JSON.parse(fs.readFileSync(file, 'utf8')) : null; } catch { return null; }
}

function writeUpdateCache(file, value) {
  if (!file) return;
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, JSON.stringify(value));
  } catch {
    // Without a cache the check simply runs again at the next launch.
  }
}

/**
 * Offers a newer version before Aether opens. Returns null to go on opening this version, or the exit code of the new
 * version when it was installed and opened. Every side effect is injectable for tests.
 */
async function maybeUpdate(argv, deps = {}) {
  const {
    version = require('../package.json').version, platform = process.platform, arch = process.arch, env = process.env,
    // `tty.isatty`, not `process.stdin.isTTY`: touching `process.stdin` would open a stream on the console the TUI needs.
    interactive = require('node:tty').isatty(0) && require('node:tty').isatty(1), now = Date.now,
    fetchLatest: latestOf = fetchLatest, ask = askLine, resolve = require.resolve, spawn = spawnSync,
    execPath = process.execPath, script = __filename,
    out = (s) => process.stdout.write(s), err = (s) => process.stderr.write(s),
  } = deps;
  if (!wantsUpdateCheck(argv, env, interactive)) return null;
  const file = deps.readCache ? null : updateStateFile(platform, env, require('node:os').homedir());
  const readCache = deps.readCache || (() => readUpdateCache(file));
  const writeCache = deps.writeCache || ((value) => writeUpdateCache(file, value));
  const cached = readCache();
  if (cached && typeof cached.checkedAt === 'number' && now() - cached.checkedAt >= 0 && now() - cached.checkedAt < CHECK_EVERY_MS) return null;

  let latest = null;
  try { latest = await latestOf(); } catch { latest = null; }
  writeCache({ checkedAt: now(), latest: parseVersion(latest) ? latest : null });
  if (!isNewer(latest, version)) return null;

  const answer = await ask(`Hay una versión nueva de Aether: v${latest} (tienes v${version}).\n¿Actualizar a v${latest}? (s/n) `);
  if (!isYes(answer)) {
    out(`Sigues con v${version}. Para actualizar más tarde: ${MANUAL_UPDATE}\n`);
    return null;
  }

  // The observer runs from the installed package: stopped, its executable can be replaced.
  const target = targetFor(platform, arch);
  const found = target ? findBinDir(target.pkg, resolve) : { error: 'sin binarios' };
  if (!found.error) spawn(path.join(found.dir, `aether-tui${target.suffix}`), ['--observer-stop'], { stdio: 'ignore', timeout: OBSERVER_STOP_TIMEOUT_MS });

  // On Windows npm is `npm.cmd`, which needs a shell; the shell gets one string, since arguments next to `shell: true`
  // are deprecated (DEP0190). `latest` passed parseVersion: digits and dots only, nothing the shell could read as syntax.
  const npmArgs = ['install', '-g', `${PACKAGE}@${latest}`];
  const installed = platform === 'win32'
    ? spawn(`npm ${npmArgs.join(' ')}`, [], { stdio: 'inherit', shell: true })
    : spawn('npm', npmArgs, { stdio: 'inherit' });
  if (installed.error || installed.status !== 0) {
    err(`No se pudo actualizar Aether. Ciérralo (aether stop) y ejecuta: ${MANUAL_UPDATE}\nSe abre la versión actual (v${version}).\n`);
    return null;
  }
  out(`Aether se actualizó a v${latest}. Abriendo la nueva versión…\n`);
  const relaunched = spawn(execPath, [script, ...argv], { stdio: 'inherit', env: { ...env, [JUST_UPDATED]: '1' } });
  return exitCodeOf(relaunched);
}

/**
 * The entry point: the update question first, then the requested command. Whatever goes wrong in the update step, this
 * version still opens; the relaunch marker never reaches Aether or the consoles it starts.
 */
async function run(argv, deps = {}) {
  const env = deps.env || process.env;
  let relaunched = null;
  try {
    relaunched = await maybeUpdate(argv, { ...deps, env });
  } catch {
    relaunched = null;
  }
  delete env[JUST_UPDATED];
  return relaunched === null ? main(argv, { ...deps, env }) : relaunched;
}

module.exports = {
  resolveCommand, isSupportedPlatform, missingBinaryMessage, findBinDir, assetEnv, ensureExecutable, exitCodeOf, main, HELP, TARGETS,
  parseVersion, isNewer, isYes, updateStateFile, wantsUpdateCheck, maybeUpdate, run,
};

if (require.main === module) run(process.argv.slice(2)).then((code) => { process.exitCode = code; });
