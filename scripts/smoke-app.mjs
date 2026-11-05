// `npm run smoke:app`: builds the real app, launches it with a synthetic profile and verifies that
// the digest thread feeds SQLite from a synthetic Claude transcript and that the app shuts down cleanly.
// The only things it touches: read-only stats of the real data, the smoke-build target, a temp root.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  PORT, TOOL_USE_ID, SMOKE_SESSION_ID, SMOKE_PAIRS, descendants, syntheticEnv, claudeTranscript, transcriptPath, diffSnapshots, decide, exitCode,
} from './smoke-app.lib.mjs';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_TAURI = path.join(REPO, 'src-tauri');
const EXE = path.join(SRC_TAURI, 'target', 'smoke-build', 'release', 'agent-radar.exe');
const APP_ID = 'dev.diegocortes.agentradar';
const SESSION_ID = SMOKE_SESSION_ID;
const SESSION_CWD = 'C:\\Users\\smoke\\work\\proj';
const OFFLINE_LINE = 'AETHER_OFFLINE=1: balance, usage and CLI pollers are off';
const WEBVIEW2_GUID = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
const WEBVIEW2_KEYS = [
  `HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}`,
  `HKCU\\Software\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}`,
];

const HELP = `Uso: node scripts/smoke-app.mjs [--no-build] [--help]

Compila la app (cargo build --release --offline --target-dir target/smoke-build), la lanza con un perfil
sintetico en una carpeta temporal y comprueba el digest vivo, la ausencia de CLIs externos y el cierre limpio.
Una ventana de Aether aparece unos segundos. Resultado final: SMOKE RESULT: PASS | FAIL | Unavailable
(codigos de salida 0, 1, 2).

  --no-build   no compila; usa el exe existente de target/smoke-build
  --help       muestra esta ayuda`;

const sleep = (ms) => new Promise(resolve => setTimeout(resolve, ms));
const checks = [];
const record = (name, ok, detail = '') => { checks.push({ name, ok, detail }); return ok; };

function tcpOpen(port, timeoutMs) {
  return new Promise(resolve => {
    const socket = net.connect({ host: '127.0.0.1', port });
    const done = (value) => { socket.destroy(); resolve(value); };
    socket.setTimeout(timeoutMs, () => done(false));
    socket.once('connect', () => done(true));
    socket.once('error', () => done(false));
  });
}

const powershell = (command, env, timeout = 20_000) =>
  spawnSync('powershell', ['-NoProfile', '-Command', command], { env, encoding: 'utf8', timeout, windowsHide: true });

function webview2Installed() {
  return WEBVIEW2_KEYS.some(key => spawnSync('reg', ['query', key], { windowsHide: true, stdio: 'ignore' }).status === 0);
}

function statOrNull(file) {
  try {
    const s = fs.statSync(file);
    return { size: s.size, mtimeMs: s.mtimeMs };
  } catch { return null; }
}

// Read-only stats of the REAL data (taken from this process's real environment).
function realSnapshot() {
  const snap = {};
  const roaming = process.env.APPDATA;
  const local = process.env.LOCALAPPDATA;
  if (roaming) {
    const db = path.join(roaming, APP_ID, 'radar_memory.db');
    for (const file of [db, `${db}-wal`, `${db}-shm`]) snap[file] = statOrNull(file);
  }
  if (local) {
    const dir = path.join(local, APP_ID);
    let names = [];
    try { names = fs.readdirSync(dir); } catch { /* absent */ }
    for (const name of names) snap[path.join(dir, name)] = statOrNull(path.join(dir, name));
  }
  return snap;
}

function readDigest(DatabaseSync, dbPath) {
  let db;
  try {
    db = new DatabaseSync(dbPath, { readOnly: true });
    const rows = db.prepare('SELECT call_id, error_excerpt FROM agent_digest WHERE session_id = ?').all(SESSION_ID);
    const cursors = db.prepare('SELECT COUNT(*) AS n FROM agent_feed_cursor').get().n;
    return { rows, cursors };
  } catch {
    return null; // the file may not exist yet or be busy
  } finally {
    try { db?.close(); } catch { /* ignore */ }
  }
}

function descendantNames(pid) {
  const out = powershell("Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,@{n='Created';e={if ($_.CreationDate) { $_.CreationDate.ToUniversalTime().ToString('o') }}} | ConvertTo-Json -Compress", process.env, 60_000);
  if (out.status !== 0) return null;
  let list;
  try { list = JSON.parse(out.stdout); } catch { return null; }
  return descendants(Array.isArray(list) ? list : [list], pid);
}

function safeToRemove(root) {
  const resolved = path.resolve(root);
  const tmp = path.resolve(os.tmpdir()).toLowerCase() + path.sep;
  return resolved.toLowerCase().startsWith(tmp) && path.basename(resolved).startsWith('aether-smoke-');
}

async function main(state, args) {
  // 0 platform
  if (process.platform !== 'win32') return record('platform', null, `solo Windows (plataforma: ${process.platform})`);

  // 1 port: never kill anything, just ask the user.
  if (await tcpOpen(PORT, 1000)) {
    console.log(`El puerto ${PORT} está ocupado: cierra Aether y vuelve a ejecutar. No se ha tocado nada.`);
    return record('port-free', null, `127.0.0.1:${PORT} ocupado`);
  }
  record('port-free', true, `127.0.0.1:${PORT} libre`);

  // 2 WebView2
  if (!webview2Installed()) return record('webview2-runtime', null, 'runtime de WebView2 no instalado');
  record('webview2-runtime', true, 'instalado');

  // 3 real data, before
  const before = realSnapshot();

  // 4 synthetic root
  state.root = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-smoke-'));
  const home = path.join(state.root, 'Home');
  fs.mkdirSync(path.join(home, 'AppData', 'Roaming'), { recursive: true });
  fs.mkdirSync(path.join(home, 'AppData', 'Local'), { recursive: true });
  fs.mkdirSync(path.join(state.root, 'webview2'), { recursive: true });
  const env = syntheticEnv(process.env, state.root);
  record('synthetic-root', true, state.root);

  // 5 profile preflight: a fresh child must resolve APPDATA under the synthetic home.
  const probe = powershell("[Environment]::GetFolderPath('ApplicationData')", env);
  const resolved = (probe.stdout || '').trim().toLowerCase();
  const prefixes = [home, fs.realpathSync.native(home)].map(p => p.toLowerCase());
  if (probe.status !== 0 || !prefixes.some(p => resolved.startsWith(p))) {
    return record('profile-redirect', false, 'profile redirection not effective');
  }
  record('profile-redirect', true, 'APPDATA sintetico efectivo en un proceso nuevo');

  // 6 build (real environment)
  if (!args.noBuild) {
    const build = spawnSync('cargo', ['build', '--release', '--offline', '--target-dir', 'target/smoke-build'], {
      cwd: SRC_TAURI, stdio: 'inherit', timeout: 45 * 60 * 1000,
    });
    if (build.error && build.error.code === 'ENOENT') return record('build', null, 'cargo no encontrado');
    if (build.error || build.status !== 0) return record('build', false, `cargo build fallo (estado ${build.status ?? build.error?.code})`);
    record('build', true, 'cargo build --release --offline --target-dir target/smoke-build');
  } else {
    // A skipped build can leave an executable older than the sources: the run can inform, never PASS.
    record('build', null, 'omitido (--no-build): el ejecutable puede estar desactualizado');
  }
  if (EXE.includes('release-build')) return record('exe', false, 'se niega a ejecutar release-build (exe del usuario)');
  if (!fs.existsSync(EXE)) return record('exe', null, `no existe ${EXE}`);

  // 7 seed
  const transcript = transcriptPath(home, SESSION_CWD, SESSION_ID);
  fs.mkdirSync(path.dirname(transcript), { recursive: true });
  fs.writeFileSync(transcript, claudeTranscript(SESSION_ID, SESSION_CWD, Date.now(), SMOKE_PAIRS));
  record('seed', true, transcript);

  // 8 launch
  const stderrPath = path.join(state.root, 'stderr.log');
  state.stderrPath = stderrPath;
  console.log('Una ventana de Aether aparece unos segundos.');
  const errFd = fs.openSync(stderrPath, 'w');
  const child = spawn(EXE, [], { env, cwd: state.root, windowsHide: false, stdio: ['ignore', 'ignore', errFd] });
  fs.closeSync(errFd);
  state.child = child;
  let spawnError = null;
  child.once('error', (e) => { spawnError = e?.code ?? 'error'; });
  await sleep(200);
  if (spawnError || !child.pid) return record('launch', false, `no se pudo lanzar el ejecutable (${spawnError ?? 'sin pid'})`);
  const exited = new Promise(resolve => child.once('exit', resolve));
  const alive = () => child.exitCode === null && child.signalCode === null;
  const waitExit = (ms) => Promise.race([exited, sleep(ms)]);

  // 9 collector
  let listening = false;
  for (const deadline = Date.now() + 60_000; Date.now() < deadline && alive();) {
    if (await tcpOpen(PORT, 1000)) { listening = true; break; }
    await sleep(500);
  }
  const text = fs.existsSync(stderrPath) ? fs.readFileSync(stderrPath, 'utf8') : '';
  record('offline-switch-seen', text.split(/\r?\n/).includes(OFFLINE_LINE), OFFLINE_LINE);
  if (!listening) {
    record('collector', false, alive() ? `sin respuesta en 127.0.0.1:${PORT} tras 60 s` : `el proceso salio antes (codigo ${child.exitCode})`);
  } else {
    record('collector', true, `127.0.0.1:${PORT} responde`);

    // 10 digest
    await checkDigest(path.join(home, 'AppData', 'Roaming', APP_ID, 'radar_memory.db'));
    // 11 external CLIs, sampled after the digest
    const names = descendantNames(child.pid);
    if (names === null) record('no-external-clis', null, 'no se pudo listar los procesos');
    else record('no-external-clis', !names.some(n => /codex|agy|opencode/i.test(n)), `descendientes: ${names.join(', ') || '(ninguno)'}`);
  }

  // 12 clean close
  if (!alive()) {
    record('clean-close', null, `la app ya habia salido (codigo ${child.exitCode})`);
  } else {
    const close = powershell(`(Get-Process -Id ${child.pid}).CloseMainWindow()`, process.env);
    if ((close.stdout || '').trim() !== 'True') {
      record('clean-close', null, 'sin ventana principal que cerrar: no verificable');
    } else {
      await waitExit(20_000);
      if (!alive() && child.exitCode === 0) record('clean-close', true, 'salio con codigo 0');
      else {
        record('clean-close', false, alive() ? 'no salio en 20 s' : `codigo de salida ${child.exitCode}`);
        if (alive()) spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
      }
    }
  }

  // 13 no orphan WAL
  if (alive()) {
    record('no-orphan-wal', null, 'la app sigue viva: no verificable');
  } else {
    const wal = statOrNull(path.join(home, 'AppData', 'Roaming', APP_ID, 'radar_memory.db-wal'));
    record('no-orphan-wal', wal === null || wal.size === 0, wal ? `radar_memory.db-wal ${wal.size} bytes` : 'sin -wal');
  }

  // 14 real data, after
  const { changed } = diffSnapshots(before, realSnapshot());
  record('real-data-untouched', changed.length === 0, changed.length === 0 ? 'sin cambios' : `cambiaron: ${changed.join(', ')}`);
}

// Polls the synthetic DB (<= 150 s, every 2 s). Returns true when the DB was readable at least once.
async function checkDigest(dbPath) {
  let DatabaseSync;
  try { ({ DatabaseSync } = await import('node:sqlite')); } catch {
    record('digest', null, 'node:sqlite no disponible (se requiere Node 24)');
    return false;
  }
  let last = null;
  const good = (s) => s && s.rows.some(r => r.call_id === TOOL_USE_ID && String(r.error_excerpt ?? '').trim() !== '') && s.cursors >= 1;
  for (const deadline = Date.now() + 150_000; Date.now() < deadline;) {
    last = readDigest(DatabaseSync, dbPath) ?? last;
    if (good(last)) break;
    await sleep(2000);
  }
  const counts = last ? `agent_digest(sesion)=${last.rows.length}, agent_feed_cursor=${last.cursors}` : 'base de datos no legible';
  record('digest-row', !!last && last.rows.length >= 1, counts);
  record('digest-call-id-and-error', !!last && last.rows.some(r => r.call_id === TOOL_USE_ID && String(r.error_excerpt ?? '').trim() !== ''), `call_id esperado ${TOOL_USE_ID}`);
  record('feed-cursor', !!last && last.cursors >= 1, counts);
  return !!last;
}

function cleanup(state) {
  const { child, root } = state;
  if (child && child.exitCode === null && child.signalCode === null) {
    spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
  }
  if (!root) return;
  if (checks.some(c => c.ok !== true) && state.stderrPath && fs.existsSync(state.stderrPath)) {
    const tail = fs.readFileSync(state.stderrPath, 'utf8').split(/\r?\n/).filter(Boolean).slice(-15);
    console.log('--- ultimas lineas de stderr.log ---');
    for (const line of tail) console.log(line);
  }
  if (!safeToRemove(root)) { console.log(`No se borra ${root}: fuera del patron seguro.`); return; }
  try { fs.rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch (e) {
    console.log(`No se pudo borrar ${root}: ${e.code ?? 'error'}`);
  }
}

const argv = process.argv.slice(2);
if (argv.includes('--help')) { console.log(HELP); process.exit(0); }
const unknown = argv.filter(a => a !== '--no-build');
if (unknown.length > 0) { console.log(`Argumento desconocido: ${unknown.join(' ')}\n\n${HELP}`); process.exit(2); }

const state = { root: null, child: null, stderrPath: null };
try {
  await main(state, { noBuild: argv.includes('--no-build') });
} catch (e) {
  record('runner', false, `error inesperado: ${e?.code ?? e?.name ?? 'error'}`);
} finally {
  cleanup(state);
}

const label = (ok) => (ok === true ? 'PASS' : ok === false ? 'FAIL' : '?');
const width = Math.max(...checks.map(c => c.name.length));
for (const c of checks) console.log(`${c.name.padEnd(width)}  ${label(c.ok).padEnd(4)}  ${c.detail}`);
const { verdict, failed } = decide(checks);
if (failed.length > 0) console.log(`Fallaron: ${failed.join(', ')}`);
console.log(`SMOKE RESULT: ${verdict}`);
process.exit(exitCode(verdict));
