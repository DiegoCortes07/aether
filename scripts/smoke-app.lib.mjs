// Pure helpers of `npm run smoke:app` (no I/O: the runner in smoke-app.mjs does all of it).
import { join } from 'node:path';

export const OFFLINE_VAR = 'AETHER_OFFLINE';
export const PORT = 47821;
// Id of the first tool_use in the synthetic transcript; the runner expects it back as `call_id`.
export const TOOL_USE_ID = 'toolu_smoke_0001';

// Variables that would let the app reach the real profile, config or settings.
const DROP_EXACT = ['CLAUDE_CONFIG_DIR', 'CODEX_HOME', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME'];
const DROP_PREFIX = ['AGENT_RADAR_'];

// A copy of `real` whose profile lives under `root`, with the offline switch on. Never mutates `real`.
export function syntheticEnv(real, root) {
  const home = join(root, 'Home');
  const set = {
    USERPROFILE: home,
    HOME: home,
    APPDATA: join(home, 'AppData', 'Roaming'),
    LOCALAPPDATA: join(home, 'AppData', 'Local'),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview2'),
    [OFFLINE_VAR]: '1',
  };
  const replaced = new Set(Object.keys(set).map(k => k.toUpperCase()));
  const env = {};
  for (const [key, value] of Object.entries(real)) {
    const upper = key.toUpperCase();
    if (replaced.has(upper)) continue;
    if (DROP_EXACT.includes(upper) || DROP_PREFIX.some(p => upper.startsWith(p))) continue;
    env[key] = value;
  }
  return Object.assign(env, set);
}

// Pairs in the seeded transcript: the feeder persists a cursor only at intermediate page boundaries (PAGE_CHARS is
// 16384, two pages per pass), so the transcript must span well over two pages to exercise paging and the cursor.
export const SMOKE_PAIRS = 70;

// Claude Code JSONL: a prompt, then `pairs` times (one Bash tool_use and its failing tool_result), and a closing text.
// `nowMs` dates the lines (10 ms apart, the last at `nowMs`): the digest store prunes anything older than its retention,
// so the runner passes the real clock; the default is a fixed instant so the text stays deterministic for unit tests.
// The first tool id is TOOL_USE_ID; the others are numbered after it.
export function claudeTranscript(sessionId, cwd, nowMs = Date.UTC(2030, 0, 1), pairs = 1) {
  const base = { sessionId, cwd, version: '2.0.0' };
  const total = 2 * pairs + 2;
  const at = (index) => new Date(nowMs - (total - 1 - index) * 10).toISOString();
  const toolId = (n) => (n === 0 ? TOOL_USE_ID : `toolu_smoke_${String(n + 1).padStart(4, '0')}`);
  const rows = [{ ...base, type: 'user', timestamp: at(0), message: { role: 'user', content: 'run the build and fix what breaks' } }];
  for (let n = 0; n < pairs; n += 1) {
    rows.push({
      ...base, type: 'assistant', timestamp: at(1 + 2 * n),
      message: { role: 'assistant', content: [{ type: 'tool_use', id: toolId(n), name: 'Bash', input: { command: `cargo build --offline --package smoke${n}` } }] },
    });
    rows.push({
      ...base, type: 'user', timestamp: at(2 + 2 * n),
      message: {
        role: 'user',
        content: [{
          type: 'tool_result', tool_use_id: toolId(n), is_error: true,
          content: `error[E0425]: cannot find value \`smoke${n}\` in this scope\n --> src/main.rs:1:1\nerror: could not compile \`smoke${n}\` due to 1 previous error`,
        }],
      },
    });
  }
  rows.push({ ...base, type: 'assistant', timestamp: at(total - 1), message: { role: 'assistant', content: [{ type: 'text', text: 'The build failed: `smoke` is not defined.' }] } });
  return rows.map(r => JSON.stringify(r)).join('\n') + '\n';
}

// <home>/.claude/projects/<cwd with every non-alphanumeric as '-'>/<sessionId>.jsonl
export function transcriptPath(home, cwd, sessionId) {
  return join(home, '.claude', 'projects', cwd.replace(/[^A-Za-z0-9]/g, '-'), `${sessionId}.jsonl`);
}

// Paths whose {size, mtimeMs} (or absence, null) differ between two snapshots.
export function diffSnapshots(before, after) {
  const changed = [];
  for (const key of new Set([...Object.keys(before), ...Object.keys(after)])) {
    const a = before[key] ?? null;
    const b = after[key] ?? null;
    if (a === null && b === null) continue;
    if (a === null || b === null || a.size !== b.size || a.mtimeMs !== b.mtimeMs) changed.push(key);
  }
  return { changed };
}

// FAIL if any check is false, else PASS only when every check is true (null or empty => Unavailable).
export function decide(checks) {
  const failed = checks.filter(c => c.ok === false).map(c => c.name);
  if (failed.length > 0) return { verdict: 'FAIL', failed };
  if (checks.length === 0 || checks.some(c => c.ok !== true)) return { verdict: 'Unavailable', failed: [] };
  return { verdict: 'PASS', failed: [] };
}

export function exitCode(verdict) {
  switch (verdict) {
    case 'PASS': return 0;
    case 'FAIL': return 1;
    case 'Unavailable': return 2;
    default: throw new Error(`unknown verdict: ${String(verdict)}`);
  }
}

// A canonical hexadecimal UUID: the digest store refuses any other session id (agent_digest.rs: valid_identity).
export const SMOKE_SESSION_ID = '5a0e1c2d-3b4f-4a6b-8c7d-9e0f1a2b3c4d';

// Names of the processes below `rootPid`, sorted and unique. `procs` rows are {ProcessId, ParentProcessId, Name, Created}
// with Created an ISO instant. A process counts only if it was created at or after its parent: Windows reuses PIDs, so a
// stale row whose ParentProcessId equals ours is a leftover of an earlier owner of that PID, not our child.
// Null when the root itself is unknown or has no creation time (nothing can be said).
function walk(procs, rootPid) {
  const born = (p) => (p && p.Created ? Date.parse(p.Created) : NaN);
  const root = procs.find(p => p.ProcessId === rootPid);
  if (!Number.isFinite(born(root))) return null;
  const found = [];
  const seen = new Set([rootPid]);
  const queue = [root];
  while (queue.length > 0) {
    const parent = queue.shift();
    for (const p of procs) {
      if (p.ParentProcessId !== parent.ProcessId || seen.has(p.ProcessId)) continue;
      if (!Number.isFinite(born(p)) || born(p) < born(parent)) continue;
      seen.add(p.ProcessId);
      found.push(p);
      queue.push(p);
    }
  }
  return found;
}

export function descendants(procs, rootPid) {
  const found = walk(procs, rootPid);
  return found === null ? null : [...new Set(found.map(p => String(p.Name)))].sort();
}

// Pids of the same descendants, sorted; the root itself is not included. Null when the root is unknown.
export function descendantPids(procs, rootPid) {
  const found = walk(procs, rootPid);
  return found === null ? null : found.map(p => p.ProcessId).sort((a, b) => a - b);
}

// Whether the Tauri window of the app is shown, from a listing with one `<handle> visible=<True|False> ... class=<class> ...`
// line per top-level window of the process. The helper windows around it (single instance, tray, event loop) are ignored:
// .NET's MainWindowHandle picks one of them, so it says nothing about the real window. Null when no Tauri window is listed.
export function visibleTauriWindow(listing) {
  const rows = String(listing ?? '').split(/\r?\n/).filter(line => /\bclass=Tauri Window(?: |$)/.test(line));
  if (rows.length === 0) return null;
  return rows.some(line => /\bvisible=True\b/.test(line));
}

// Percent of one core: CPU seconds spent over wall seconds elapsed. Null when it cannot be said.
export function cpuPercent(cpuSeconds, wallSeconds) {
  if (!Number.isFinite(cpuSeconds) || !Number.isFinite(wallSeconds)) return null;
  if (wallSeconds <= 0 || cpuSeconds < 0) return null;
  return (cpuSeconds / wallSeconds) * 100;
}

// A non-negative decimal number of seconds printed by PowerShell, or null.
export function parseSeconds(text) {
  const t = String(text ?? '').trim();
  return /^[0-9]+(\.[0-9]+)?$/.test(t) ? Number(t) : null;
}

// Whether a `--quit` may be sent when none of our own instances is running: only when the collector port is KNOWN to be free.
// The single-instance lock is keyed on the app identifier, not on the synthetic profile, so a running Aether of the user
// (it holds the port) would receive that --quit.
export function idleQuitAllowed(portOpen) { return portOpen === false; }

// ---- the toast check (opt-in `--toast`) ---------------------------------------------------------------------
export const TOAST_SESSION_ID = 'toast-smoke-session-1';
export const TOAST_CWD = 'C:\\Users\\smoke\\work\\toastproj';
// A command that must never reach a toast or the audit log.
export const TOAST_SECRET_COMMAND = 'echo smoke-toast-secret-9f3';
export const TOAST_TITLE = 'Claude Code - toastproj';
export const TOAST_BODY = 'Está esperando tu respuesta.';

// The hook body Claude Code sends when it asks for a permission (the format of docs/claude-code-hooks.json).
export function permissionRequestPayload() {
  return JSON.stringify({
    hook_event_name: 'PermissionRequest',
    session_id: TOAST_SESSION_ID,
    cwd: TOAST_CWD,
    tool_name: 'Bash',
    tool_use_id: 'toolu_toast_0001',
    tool_input: { command: TOAST_SECRET_COMMAND },
  });
}

// Whether two answers of `away_summary_get` (the second one after `away_seen`) are what the window needs: every field there,
// the second look recorded and never backwards, at most five rows with a folder name and never a path, and a non-empty
// list of what cannot be observed (Codex gives no blocks, so that must be said).
const AWAY_KEYS = ['since', 'now', 'firstRun', 'observed', 'partial', 'observedFrom', 'rows', 'more', 'notObserved'];
const AWAY_KINDS = ['red', 'blocked', 'finished'];
const AWAY_WHAT = ['blocked', 'loops', 'quota'];
export function awayVerdict(first, second) {
  const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
  if (!isObject(first) || !isObject(second)) return { ok: false, detail: 'respuesta que no es un objeto' };
  for (const [name, answer] of [['primera', first], ['segunda', second]]) {
    const missing = AWAY_KEYS.filter(key => !(key in answer));
    if (missing.length > 0) return { ok: false, detail: `falta en la ${name} respuesta: ${missing.join(', ')}` };
  }
  if (second.firstRun !== false) return { ok: false, detail: 'tras away_seen sigue siendo la primera vez' };
  if (typeof second.since !== 'number') return { ok: false, detail: 'la segunda respuesta no dice desde cuando' };
  if (typeof first.since === 'number' && second.since < first.since) return { ok: false, detail: `la ultima mirada retrocedio (${first.since} -> ${second.since})` };
  if (!Array.isArray(second.rows) || second.rows.length > 5) return { ok: false, detail: `filas: ${Array.isArray(second.rows) ? second.rows.length : 'no es una lista'} (maximo 5)` };
  for (const row of second.rows) {
    if (!isObject(row) || !AWAY_KINDS.includes(row.kind)) return { ok: false, detail: 'fila con tipo desconocido' };
    if (/[\\/:]/.test(String(row.folder ?? ''))) return { ok: false, detail: `la carpeta parece una ruta: ${row.folder}` };
  }
  if (typeof second.now !== 'number' || typeof second.observedFrom !== 'number' || second.observedFrom > second.now) return { ok: false, detail: 'observedFrom posterior a now' };
  const lines = second.notObserved;
  if (!Array.isArray(lines) || lines.length === 0) return { ok: false, detail: 'no dice que no puede observar (Codex no da bloqueos)' };
  for (const line of lines) {
    if (!isObject(line) || !AWAY_WHAT.includes(line.what) || !Array.isArray(line.agents) || line.agents.length === 0 || !line.agents.every(a => typeof a === 'string' && a.trim())) {
      return { ok: false, detail: 'linea de no observado mal formada' };
    }
  }
  return { ok: true, detail: `${second.rows.length} filas, desde ${second.since}, ${lines.length} avisos de no observado` };
}

// Whether the answers of the two ledger commands, run in the page against the throwaway profile, behave: a new mark counts
// once, the same reference again does not, the count agrees, and an unknown kind is refused.
export function ledgerVerdict(answer) {
  const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
  const count = (v) => Number.isSafeInteger(v) && v >= 0;
  if (!isObject(answer)) return { ok: false, detail: 'respuesta que no es un objeto' };
  const missing = ['before', 'first', 'second', 'after', 'refused'].filter(key => !(key in answer));
  if (missing.length > 0) return { ok: false, detail: `falta: ${missing.join(', ')}` };
  const { before, first, second, after, refused } = answer;
  if (!count(before)) return { ok: false, detail: `contador inicial invalido: ${before}` };
  if (!isObject(first) || !isObject(second)) return { ok: false, detail: 'una marca no devolvio un objeto' };
  if (first.counted !== true || first.total !== before + 1) return { ok: false, detail: `la primera marca no sumo uno (${before} -> ${first.total}, counted ${first.counted})` };
  if (second.counted !== false || second.total !== first.total) return { ok: false, detail: `repetir la marca no fue idempotente (counted ${second.counted}, total ${second.total})` };
  if (after !== first.total) return { ok: false, detail: `el contador (${after}) no coincide con el total (${first.total})` };
  if (refused !== 'refused') return { ok: false, detail: 'un tipo desconocido fue aceptado' };
  return { ok: true, detail: `${before} -> ${after}; repetir no suma; un tipo desconocido se rechaza` };
}

// Whether the `notification_sent` rows of the audit log ({execution_status, payload}) show exactly one good toast: sent, with
// the fixed text, and with nothing of the command or the path anywhere in the row.
export function toastVerdict(rows) {
  const list = Array.isArray(rows) ? rows : [];
  if (list.length === 0) return { ok: false, detail: 'ninguna fila notification_sent' };
  if (list.length > 1) return { ok: false, detail: `${list.length} filas notification_sent (se esperaba 1)` };
  const [row] = list;
  if (row.execution_status !== 'ok') return { ok: false, detail: `estado ${row.execution_status}` };
  const text = String(row.payload ?? '');
  let payload;
  try { payload = JSON.parse(text); } catch { return { ok: false, detail: 'payload ilegible' }; }
  if (payload === null || typeof payload !== 'object') return { ok: false, detail: 'payload ilegible' };
  if (payload.title !== TOAST_TITLE || payload.body !== TOAST_BODY) return { ok: false, detail: `texto inesperado: ${payload.title} / ${payload.body}` };
  const leaks = ['smoke-toast-secret', 'echo ', 'C:', 'work\\', 'users', '\\'].filter(piece => text.toLowerCase().includes(piece.toLowerCase()));
  if (leaks.length > 0) return { ok: false, detail: `fuga en la fila: ${leaks.join(', ')}` };
  return { ok: true, detail: `${payload.title}: ${payload.body}` };
}

// How long the monitor waits for a permission answer before it calls the request unattended (tied to monitor.rs by a test).
export const BLOCK_MS = 3 * 60_000;

// The console messages that are content security policy violations (Chromium words them "... violates the following Content Security Policy directive" or "... is not an allowed source of script in the
// following Content Security Policy directive: ..."), each once and cut short so a log line stays readable.
export function cspViolations(messages) {
  const found = new Set();
  for (const m of Array.isArray(messages) ? messages : []) {
    if (typeof m !== 'string') continue;
    if (!/the following Content Security Policy directive/i.test(m)) continue;
    found.add(m.length > 240 ? `${m.slice(0, 237)}...` : m);
  }
  return [...found];
}
