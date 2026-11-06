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
  PORT, TOOL_USE_ID, SMOKE_SESSION_ID, SMOKE_PAIRS, descendants, descendantPids, visibleTauriWindow, idleQuitAllowed, permissionRequestPayload, toastVerdict, awayVerdict, ledgerVerdict, BLOCK_MS, cspViolations, cpuPercent, parseSeconds, syntheticEnv, claudeTranscript, transcriptPath, diffSnapshots, decide, exitCode,
} from './smoke-app.lib.mjs';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_TAURI = path.join(REPO, 'src-tauri');
const EXE = path.join(SRC_TAURI, 'target', 'smoke-build', 'release', 'agent-radar.exe');
const APP_ID = 'dev.diegocortes.agentradar';
const SESSION_ID = SMOKE_SESSION_ID;
const SESSION_CWD = 'C:\\Users\\smoke\\work\\proj';
// A window hidden in the tray should be nearly idle. The limit is a ceiling, not a target.
const HIDDEN_CPU_WINDOW_MS = 10_000;
const HIDDEN_CPU_LIMIT_PERCENT = 3;
const OFFLINE_LINE = 'AETHER_OFFLINE=1: balance, usage and CLI pollers are off';
const WEBVIEW2_GUID = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
const WEBVIEW2_KEYS = [
  `HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}`,
  `HKCU\\Software\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}`,
];

const HELP = `Uso: node scripts/smoke-app.mjs [--no-build] [--toast] [--help]

Compila la app (cargo build --release --offline --target-dir target/smoke-build), la lanza con un perfil
sintetico en una carpeta temporal y comprueba el digest vivo, la ausencia de CLIs externos y la residencia: cerrar la ventana la oculta (sigue vivo, bajo consumo), una segunda ejecucion reutiliza la instancia y --quit la cierra con codigo 0.
Una ventana de Aether aparece unos segundos. Resultado final: SMOKE RESULT: PASS | FAIL | Unavailable
(codigos de salida 0, 1, 2).

  --no-build   no compila; usa el exe existente de target/smoke-build
  --toast      ademas comprueba el aviso nativo: una peticion de permiso sin responder debe acabar en un aviso
               registrado en la auditoria (tarda unos 4 minutos y muestra una notificacion real)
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

// Every process with its parent and creation instant, or null when it cannot be listed.
function processTable() {
  const out = powershell("Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,@{n='Created';e={if ($_.CreationDate) { $_.CreationDate.ToUniversalTime().ToString('o') }}} | ConvertTo-Json -Compress", process.env, 60_000);
  if (out.status !== 0) return null;
  try { const list = JSON.parse(out.stdout); return Array.isArray(list) ? list : [list]; } catch { return null; }
}

function descendantNames(pid) {
  const table = processTable();
  return table === null ? null : descendants(table, pid);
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
  // WebView2 debugging on a loopback port, only inside this synthetic profile: lets the run ask the page whether it knows it is hidden.
  const debugPort = await freePort();
  env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = `--remote-debugging-port=${debugPort}`;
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

  // 12 residency: closing the window only hides it, a second launch reuses the instance, --quit ends it
  if (!alive()) {
    record('close-to-tray', null, `la app ya habia salido (codigo ${child.exitCode})`);
  } else {
    await residentChecks({ child, env, root: state.root, alive, waitExit, debugPort, toast: args.toast, dbPath: path.join(home, 'AppData', 'Roaming', APP_ID, 'radar_memory.db') });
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

// The top-level windows of a process, one line each (scripts/window-list.ps1). MainWindowHandle is not used: it can pick a helper window.
const windowListing = (pid) => spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(REPO, 'scripts', 'window-list.ps1'), '-ProcessId', String(pid)], { encoding: 'utf8', timeout: 30_000, windowsHide: true }).stdout;

// CPU seconds spent so far by the app and everything below it (null when it cannot be read).
function treeCpuSeconds(rootPid) {
  const table = processTable();
  const pids = table && descendantPids(table, rootPid);
  if (!pids) return null;
  const all = [rootPid, ...pids].join(',');
  const out = powershell(`$s = (Get-Process -Id ${all} -ErrorAction SilentlyContinue | ForEach-Object { $_.TotalProcessorTime.TotalSeconds } | Measure-Object -Sum).Sum; if ($null -ne $s) { $s.ToString([cultureinfo]::InvariantCulture) }`, process.env, 30_000);
  return parseSeconds(out.stdout);
}

// Starts the app again with the same profile (a second launch) and waits for it to end.
async function launchAgain(env, root, args, ms) {
  const second = spawn(EXE, args, { env, cwd: root, windowsHide: false, stdio: 'ignore' });
  let error = null;
  second.once('error', (e) => { error = e?.code ?? 'error'; });
  const ended = new Promise(resolve => second.once('exit', resolve));
  await Promise.race([ended, sleep(ms)]);
  const done = second.exitCode !== null || second.signalCode !== null;
  if (!done) spawnSync('taskkill', ['/PID', String(second.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
  return { done, code: second.exitCode, error };
}

// Percent of one core used by the app and everything below it during `ms` (null when it cannot be measured).
async function measureCpu(pid, ms) {
  const t0 = Date.now();
  const cpu0 = treeCpuSeconds(pid);
  await sleep(ms);
  const cpu1 = treeCpuSeconds(pid);
  return cpu0 === null || cpu1 === null ? null : cpuPercent(cpu1 - cpu0, (Date.now() - t0) / 1000);
}

// The `notification_sent` rows of the audit log, or null when the database cannot be read yet.
function readToastRows(DatabaseSync, dbPath) {
  let db;
  try {
    db = new DatabaseSync(dbPath, { readOnly: true });
    return db.prepare("SELECT execution_status, payload FROM action_audit_log WHERE action_kind = 'notification_sent'").all();
  } catch {
    return null;
  } finally {
    try { db?.close(); } catch { /* ignore */ }
  }
}

// Opt-in (--toast): while the window sits hidden in the tray, a permission request that nobody answers must end in exactly one
// native toast, left in the audit log with the fixed text and without the command or the path. Takes about four minutes
// (the monitor waits BLOCK_MS before it calls the request unattended) and shows one real notification on this screen.
async function toastCheck({ alive, dbPath }) {
  let DatabaseSync;
  try { ({ DatabaseSync } = await import('node:sqlite')); } catch {
    record('toast-sent', null, 'node:sqlite no disponible (se requiere Node 24)');
    return;
  }
  let posted;
  try {
    posted = await fetch(`http://127.0.0.1:${PORT}/hooks/claude`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: permissionRequestPayload(), signal: AbortSignal.timeout(5000) });
  } catch { posted = null; }
  if (!posted || !posted.ok) {
    record('toast-sent', null, 'el colector no acepto la peticion de permiso sintetica');
    return;
  }
  const started = Date.now();
  let rows = [];
  for (const deadline = started + BLOCK_MS + 60_000; Date.now() < deadline && alive();) {
    rows = readToastRows(DatabaseSync, dbPath) ?? rows;
    if (rows.length > 0) break;
    await sleep(5000);
  }
  // Give a possible duplicate time to show up before judging "exactly one".
  if (rows.length > 0) { await sleep(20_000); rows = readToastRows(DatabaseSync, dbPath) ?? rows; }
  const verdict = toastVerdict(rows);
  record('toast-sent', verdict.ok, `${verdict.detail} (${Math.round((Date.now() - started) / 1000)} s)`);
}

// What the run does inside the page to exercise the two places a strict policy can break: the AETHER view (canvas) and an
// xterm terminal (it injects styles). The terminal is throwaway and lives off screen; the original view is restored.
const CSP_PROBE = `(async () => {
  try {
    const pause = (ms) => new Promise(r => setTimeout(r, ms));
    const view = (name) => document.querySelector('#views button[data-view="' + name + '"]')?.click();
    const original = document.body.dataset.view || 'thread';
    view('aether'); await pause(700);
    if (typeof Terminal !== 'function') return 'no-terminal-library';
    const host = document.createElement('div');
    host.style.cssText = 'position:fixed;left:-9999px;top:0;width:480px;height:120px';
    document.body.appendChild(host);
    const term = new Terminal({ cols: 24, rows: 4 });
    term.open(host); term.write('csp probe\\r\\n'); await pause(700);
    term.dispose(); host.remove(); view(original);
    return 'ok';
  } catch (e) { return 'error:' + (e && e.name); }
})()`;

// Content security policy violations the page reports, asked through WebView2's debugging port. Log.enable replays what was
// already logged; then the probe runs and the log is read again. Null when the page cannot be asked.
async function pageCspViolations(port) {
  try {
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(5000) })).json();
    const page = targets.find(t => t.type === 'page');
    if (!page) return null;
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; setTimeout(() => reject(new Error('timeout')), 5000); });
    const messages = [];
    const waiting = new Map();
    let nextId = 0;
    ws.onmessage = (m) => {
      const d = JSON.parse(m.data);
      if (d.id !== undefined && waiting.has(d.id)) { waiting.get(d.id)(d.result ?? null); waiting.delete(d.id); }
      else if (d.method === 'Log.entryAdded') messages.push(String(d.params?.entry?.text ?? ''));
      else if (d.method === 'Runtime.consoleAPICalled') messages.push((d.params?.args ?? []).map(a => String(a.value ?? a.description ?? '')).join(' '));
      else if (d.method === 'Runtime.exceptionThrown') messages.push(String(d.params?.exceptionDetails?.exception?.description ?? d.params?.exceptionDetails?.text ?? ''));
    };
    const send = (method, params = {}) => new Promise((resolve) => {
      const id = ++nextId;
      waiting.set(id, resolve);
      ws.send(JSON.stringify({ id, method, params }));
      setTimeout(() => { if (waiting.delete(id)) resolve(null); }, 8000);
    });
    await send('Log.enable');
    await send('Runtime.enable');
    await sleep(1500);
    const probe = await send('Runtime.evaluate', { expression: CSP_PROBE, returnByValue: true, awaitPromise: true });
    await sleep(1500);
    ws.close();
    return { violations: cspViolations(messages), probe: probe?.result?.value ?? 'sin respuesta' };
  } catch { return null; }
}

// What the page gets from the two "while you were away" commands: a summary, a look recorded, a summary again. Null when the
// page cannot be asked.
const AWAY_PROBE = `(async () => {
  try {
    const invoke = window.__TAURI__.core.invoke;
    const first = await invoke('away_summary_get');
    await invoke('away_seen');
    const second = await invoke('away_summary_get');
    return JSON.stringify({ first, second });
  } catch (e) { return 'error:' + (e && e.name); }
})()`;

async function pageAway(port) {
  try {
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(5000) })).json();
    const page = targets.find(t => t.type === 'page');
    if (!page) return null;
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; setTimeout(() => reject(new Error('timeout')), 5000); });
    const answer = await new Promise((resolve, reject) => {
      ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id === 1) resolve(d.result); };
      ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: AWAY_PROBE, returnByValue: true, awaitPromise: true } }));
      setTimeout(() => reject(new Error('timeout')), 8000);
    });
    ws.close();
    const value = answer?.result?.value;
    if (typeof value !== 'string' || value.startsWith('error:')) return { error: String(value ?? 'sin respuesta') };
    return JSON.parse(value);
  } catch { return null; }
}

// The ledger commands, run in the page against the throwaway profile: a mark, the same mark again, the count, and an unknown kind.
const LEDGER_PROBE = `(async () => {
  try {
    const invoke = window.__TAURI__.core.invoke;
    const before = await invoke('ledger_count');
    const first = await invoke('ledger_mark', { kind: 'blocked', reference: 'smoke:ledger-probe' });
    const second = await invoke('ledger_mark', { kind: 'blocked', reference: 'smoke:ledger-probe' });
    const after = await invoke('ledger_count');
    let refused = 'accepted';
    try { await invoke('ledger_mark', { kind: 'nope', reference: 'smoke:ledger-bad' }); } catch (e) { refused = 'refused'; }
    return JSON.stringify({ before, first, second, after, refused });
  } catch (e) { return 'error:' + (e && e.name); }
})()`;

async function pageLedger(port) {
  try {
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(5000) })).json();
    const page = targets.find(t => t.type === 'page');
    if (!page) return null;
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; setTimeout(() => reject(new Error('timeout')), 5000); });
    const answer = await new Promise((resolve, reject) => {
      ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id === 1) resolve(d.result); };
      ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: LEDGER_PROBE, returnByValue: true, awaitPromise: true } }));
      setTimeout(() => reject(new Error('timeout')), 8000);
    });
    ws.close();
    const value = answer?.result?.value;
    if (typeof value !== 'string' || value.startsWith('error:')) return { error: String(value ?? 'sin respuesta') };
    return JSON.parse(value);
  } catch { return null; }
}

// A free loopback port.
function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => { const { port } = server.address(); server.close(() => resolve(port)); });
  });
}

// What the page itself says about being hidden (document.hidden), asked through WebView2's debugging port; null when it cannot be asked.
async function pageHidden(port) {
  try {
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(5000) })).json();
    const page = targets.find(t => t.type === 'page');
    if (!page) return null;
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; setTimeout(() => reject(new Error('timeout')), 5000); });
    const answer = await new Promise((resolve, reject) => {
      ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id === 1) resolve(d.result); };
      ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: 'document.hidden', returnByValue: true } }));
      setTimeout(() => reject(new Error('timeout')), 5000);
    });
    ws.close();
    return typeof answer?.result?.value === 'boolean' ? answer.result.value : null;
  } catch { return null; }
}

async function residentChecks({ child, env, root, alive, waitExit, debugPort, toast, dbPath }) {
  const visiblePercent = await measureCpu(child.pid, 5000);
  const hiddenBefore = await pageHidden(debugPort);
  const csp = await pageCspViolations(debugPort);
  const cspOk = csp === null || csp.probe !== 'ok' ? null : csp.violations.length === 0;
  record('csp-clean', cspOk, csp === null ? 'la pagina no respondio' : csp.probe !== 'ok' ? `la sonda no se completo (${csp.probe})` : cspOk ? 'ninguna violacion (vista AETHER y terminal xterm abiertas)' : csp.violations.join(' | '));
  const away = await pageAway(debugPort);
  const awayResult = away === null ? null : away.error ? { ok: false, detail: `la sonda fallo (${away.error})` } : awayVerdict(away.first, away.second);
  record('away-summary', awayResult === null ? null : awayResult.ok, awayResult === null ? 'la pagina no respondio' : awayResult.detail);
  const ledger = await pageLedger(debugPort);
  const ledgerResult = ledger === null ? null : ledger.error ? { ok: false, detail: `la sonda fallo (${ledger.error})` } : ledgerVerdict(ledger);
  record('ledger', ledgerResult === null ? null : ledgerResult.ok, ledgerResult === null ? 'la pagina no respondio' : ledgerResult.detail);
  const close = powershell(`(Get-Process -Id ${child.pid}).CloseMainWindow()`, process.env);
  if ((close.stdout || '').trim() !== 'True') {
    record('close-to-tray', null, 'sin ventana principal que cerrar: no verificable');
    return;
  }
  await sleep(3000);
  const stillListening = alive() && await tcpOpen(PORT, 1000);
  const shownNow = alive() ? visibleTauriWindow(windowListing(child.pid)) : null;
  record('close-to-tray', !alive() ? false : shownNow === null ? null : stillListening && shownNow === false,
    !alive() ? `la app salio al cerrar la ventana (codigo ${child.exitCode})` : `viva: ${stillListening ? 'colector responde' : 'colector mudo'}; ventana ${shownNow === null ? 'Tauri no listada' : shownNow ? 'visible' : 'oculta'}`);
  if (!alive()) return;
  const hiddenInTray = await pageHidden(debugPort);

  // The hidden window must cost (almost) nothing.
  const percent = await measureCpu(child.pid, HIDDEN_CPU_WINDOW_MS);
  const reference = visiblePercent === null ? 'sin referencia' : `con la ventana visible: ${visiblePercent.toFixed(2)}%`;
  record('hidden-cpu', percent === null ? null : percent < HIDDEN_CPU_LIMIT_PERCENT,
    percent === null ? 'no se pudo medir' : `${percent.toFixed(2)}% de un nucleo en ${HIDDEN_CPU_WINDOW_MS / 1000} s (limite ${HIDDEN_CPU_LIMIT_PERCENT}%; ${reference})`);

  if (toast) await toastCheck({ alive, dbPath });
  if (!alive()) return;

  // A second launch ends by itself, leaves the first instance alive and brings its window back.
  const again = await launchAgain(env, root, [], 20_000);
  let shown = false;
  for (const deadline = Date.now() + 8000; Date.now() < deadline && alive() && !shown;) {
    shown = visibleTauriWindow(windowListing(child.pid)) === true;
    if (!shown) await sleep(500);
  }
  let hiddenAfter = null;
  for (const deadline = Date.now() + 5000; Date.now() < deadline && alive();) {
    hiddenAfter = await pageHidden(debugPort);
    if (hiddenAfter === false) break;
    await sleep(500);
  }
  const pages = [hiddenBefore, hiddenInTray, hiddenAfter];
  record('page-visibility', pages.some(v => v === null) ? null : pages[0] === false && pages[1] === true && pages[2] === false,
    `document.hidden: abierta ${pages[0]}, en la bandeja ${pages[1]}, tras reabrir ${pages[2]}`);
  record('second-instance', again.done && again.code === 0 && alive() && shown,
    again.error ? `no se pudo lanzar (${again.error})` : `2.a ejecucion: ${again.done ? `codigo ${again.code}` : 'no termino en 20 s'}; la primera ${alive() ? 'sigue viva' : 'murio'}; ventana ${shown ? 'visible' : 'oculta'}`);
  if (!alive()) return;

  // --quit from a second launch stops the running instance with exit code 0.
  const quit = await launchAgain(env, root, ['--quit'], 20_000);
  await waitExit(20_000);
  record('clean-close', quit.done && quit.code === 0 && !alive() && child.exitCode === 0,
    `--quit: codigo ${quit.done ? quit.code : 'sin terminar'}; la app ${alive() ? 'sigue viva' : `salio con codigo ${child.exitCode}`}`);
  if (alive()) return;

  // --quit with nothing running just ends. Only sent when the port is known to be free: otherwise another Aether
  // (maybe the user's own, sharing the single-instance lock) would receive it.
  if (!idleQuitAllowed(await tcpOpen(PORT, 1000))) {
    record('quit-without-instance', null, `${PORT} ocupado: hay otro Aether abierto, no se envia --quit`);
    return;
  }
  const idle = await launchAgain(env, root, ['--quit'], 20_000);
  record('quit-without-instance', idle.done && idle.code === 0, `codigo ${idle.done ? idle.code : 'sin terminar'}`);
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
const unknown = argv.filter(a => a !== '--no-build' && a !== '--toast');
if (unknown.length > 0) { console.log(`Argumento desconocido: ${unknown.join(' ')}\n\n${HELP}`); process.exit(2); }

const state = { root: null, child: null, stderrPath: null };
try {
  await main(state, { noBuild: argv.includes('--no-build'), toast: argv.includes('--toast') });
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
