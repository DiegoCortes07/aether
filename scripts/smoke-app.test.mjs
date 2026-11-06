import { test } from 'node:test';
import assert from 'node:assert/strict';
import { join, sep } from 'node:path';
import {
  OFFLINE_VAR, PORT, SMOKE_SESSION_ID, SMOKE_PAIRS, TOOL_USE_ID, syntheticEnv, claudeTranscript, transcriptPath, diffSnapshots, descendants, decide, exitCode, visibleTauriWindow, idleQuitAllowed, permissionRequestPayload, toastVerdict, awayVerdict, ledgerVerdict, BLOCK_MS, cspViolations, TOAST_SESSION_ID, TOAST_CWD, TOAST_SECRET_COMMAND, TOAST_TITLE, TOAST_BODY, cpuPercent, descendantPids, parseSeconds,
} from './smoke-app.lib.mjs';

test('constants match the collector port and the offline switch', () => {
  assert.equal(OFFLINE_VAR, 'AETHER_OFFLINE');
  assert.equal(PORT, 47821);
});

// ---- syntheticEnv ----
const ROOT = join('C:', 'tmp', 'smoke-root');
const realEnv = () => ({
  PATH: 'C:\\Windows\\System32', SystemRoot: 'C:\\Windows', windir: 'C:\\Windows',
  TEMP: 'C:\\Users\\REAL_USER_X\\AppData\\Local\\Temp', TMP: 'C:\\Users\\REAL_USER_X\\AppData\\Local\\Temp',
  USERPROFILE: 'C:\\Users\\REAL_USER_X', APPDATA: 'C:\\Users\\REAL_USER_X\\AppData\\Roaming',
  LOCALAPPDATA: 'C:\\Users\\REAL_USER_X\\AppData\\Local', HOME: 'C:\\Users\\REAL_USER_X',
  CLAUDE_CONFIG_DIR: 'C:\\Users\\REAL_USER_X\\.claude', CODEX_HOME: 'C:\\Users\\REAL_USER_X\\.codex',
  XDG_CONFIG_HOME: '/x/config', XDG_DATA_HOME: '/x/data', AGENT_RADAR_ANYTHING: 'secret', AGENT_RADAR_PORT: '1',
});

test('syntheticEnv points the profile variables under root', () => {
  const env = syntheticEnv(realEnv(), ROOT);
  assert.equal(env.USERPROFILE, join(ROOT, 'Home'));
  assert.equal(env.HOME, join(ROOT, 'Home'));
  assert.equal(env.APPDATA, join(ROOT, 'Home', 'AppData', 'Roaming'));
  assert.equal(env.LOCALAPPDATA, join(ROOT, 'Home', 'AppData', 'Local'));
  assert.equal(env.WEBVIEW2_USER_DATA_FOLDER, join(ROOT, 'webview2'));
});

test('syntheticEnv removes config, XDG and AGENT_RADAR_* variables', () => {
  const env = syntheticEnv(realEnv(), ROOT);
  for (const key of ['CLAUDE_CONFIG_DIR', 'CODEX_HOME', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'AGENT_RADAR_ANYTHING', 'AGENT_RADAR_PORT']) {
    assert.equal(key in env, false, `${key} must be removed`);
  }
});

test('syntheticEnv turns the offline switch on with exactly "1"', () => {
  assert.equal(syntheticEnv(realEnv(), ROOT)[OFFLINE_VAR], '1');
});

test('syntheticEnv keeps PATH, SystemRoot, windir, TEMP and TMP unchanged', () => {
  const real = realEnv();
  const env = syntheticEnv(real, ROOT);
  for (const key of ['PATH', 'SystemRoot', 'windir', 'TEMP', 'TMP']) assert.equal(env[key], real[key]);
});

test('syntheticEnv does not mutate the real environment object', () => {
  const real = realEnv();
  const copy = structuredClone(real);
  syntheticEnv(real, ROOT);
  assert.deepEqual(real, copy);
});

test('syntheticEnv never leaks the real profile values', () => {
  const env = syntheticEnv(realEnv(), ROOT);
  assert.notEqual(env.USERPROFILE, 'C:\\Users\\REAL_USER_X');
  assert.notEqual(env.APPDATA, 'C:\\Users\\REAL_USER_X\\AppData\\Roaming');
  assert.notEqual(env.LOCALAPPDATA, 'C:\\Users\\REAL_USER_X\\AppData\\Local');
  // TEMP/TMP are kept on purpose; every other value must be free of the real user name.
  for (const [key, value] of Object.entries(env)) {
    if (key === 'TEMP' || key === 'TMP') continue;
    assert.equal(String(value).includes('REAL_USER_X'), false, `${key} leaks the real profile`);
  }
});

// ---- claudeTranscript ----
// Shape taken from the Rust extractor and its tests:
//   src-tauri/src/agent_digest/extract.rs:94-127 (`claude`): top-level `type` "assistant"/"user";
//     `message.role` must equal `type`; `message.content` is an array of blocks; assistant `tool_use`
//     needs `id` + `name` and an object `input` (`input.command` for Bash); user `tool_result` needs
//     `tool_use_id`, `content` text and `is_error` (true => errors from the text lines).
//   extract.rs:46-62 (`accepts`): a line's `sessionId`, when present, must equal the stream's session id or be the reader's mask `[redacted]`.
//   src-tauri/src/agent_feed/tests.rs:60-67 (`use_line` / `result_line`) builds the same two lines.
//   src-tauri/src/adapters/claude.rs:59 reads the project dir from `cwd`.
const SID = '0b8e6c1a-1111-4222-8333-444455556666';
const CWD = 'C:\\Users\\someone\\work\\proj';
const parsed = () => claudeTranscript(SID, CWD).split('\n').slice(0, -1).map(l => JSON.parse(l));
const blocks = (rows) => rows.flatMap(r => (Array.isArray(r.message?.content) ? r.message.content : []));

test('claudeTranscript is newline-terminated JSONL where every line parses', () => {
  const text = claudeTranscript(SID, CWD);
  assert.ok(text.length > 0);
  assert.ok(text.endsWith('\n'));
  assert.ok(!text.endsWith('\n\n'));
  for (const line of text.split('\n').slice(0, -1)) assert.doesNotThrow(() => JSON.parse(line));
});

test('claudeTranscript has prompt, tool_use, failing tool_result and final text in order', () => {
  const rows = parsed();
  assert.deepEqual(rows.map(r => r.type), ['user', 'assistant', 'user', 'assistant']);
  for (const row of rows) assert.equal(row.message.role, row.type);
  assert.equal(typeof rows[0].message.content, 'string');
  const [use] = rows[1].message.content;
  assert.equal(use.type, 'tool_use');
  assert.equal(use.name, 'Bash');
  assert.equal(typeof use.input.command, 'string');
  assert.ok(use.input.command.length > 0);
  const [res] = rows[2].message.content;
  assert.equal(res.type, 'tool_result');
  assert.equal(rows[3].message.content.at(-1).type, 'text');
});

test('claudeTranscript pairs exactly one tool_use with its failing tool_result', () => {
  const all = blocks(parsed());
  const uses = all.filter(b => b.type === 'tool_use');
  const results = all.filter(b => b.type === 'tool_result');
  assert.equal(uses.length, 1);
  assert.equal(results.length, 1);
  assert.ok(typeof uses[0].id === 'string' && uses[0].id.length > 0);
  assert.equal(results[0].tool_use_id, uses[0].id);
  assert.equal(results[0].is_error, true);
  assert.ok(typeof results[0].content === 'string' && results[0].content.trim().length > 0);
});

test('claudeTranscript carries sessionId and cwd on every line', () => {
  const rows = parsed();
  assert.equal(rows.length, 4);
  for (const row of rows) {
    assert.equal(row.sessionId, SID);
    assert.equal(row.cwd, CWD);
  }
});

test('claudeTranscript is deterministic and depends on its inputs', () => {
  assert.equal(claudeTranscript(SID, CWD), claudeTranscript(SID, CWD));
  assert.notEqual(claudeTranscript(SID, CWD), claudeTranscript('another-session', CWD));
});

// The store drops rows older than its 30-day retention (agent_digest.rs: `DELETE ... WHERE timestamp_ms < now - retention`)
// and the feeder skips streams older than it (schedule.rs), so the transcript must be dated relative to "now".
test('claudeTranscript dates every line from the given "now", within one minute, in order', () => {
  const now = Date.UTC(2031, 5, 15, 12, 0, 0);
  const stamps = claudeTranscript(SID, CWD, now).split('\n').slice(0, -1).map(l => Date.parse(JSON.parse(l).timestamp));
  assert.equal(stamps.length, 4);
  for (const t of stamps) {
    assert.ok(t <= now && now - t < 60_000, `${new Date(t).toISOString()} is not within a minute before now`);
  }
  assert.deepEqual([...stamps].sort((a, b) => a - b), stamps, 'timestamps keep the order of the lines');
  assert.notEqual(claudeTranscript(SID, CWD, now), claudeTranscript(SID, CWD, now + 3_600_000), 'a different now gives different text');
});

// ---- transcriptPath ----
// Tailer/store facts: the store lists `projects/<project>/<session>.jsonl`
// (src-tauri/src/native_transcript.rs:92) and accepts only ids of [A-Za-z0-9-] (pi_transcript.rs:39);
// `tailer.rs:43-51` fixes the root `<home>/.claude/projects`. Neither imposes the <project> name; the
// repository only exemplifies it (src-tauri/tests/native_transcript.rs:25 uses `C--work-app`). The rule used
// here is Claude Code's own: every non-alphanumeric character of the cwd becomes '-'.
test('transcriptPath lies under <home>/.claude/projects and ends with <sessionId>.jsonl', () => {
  const home = join('C:', 'tmp', 'smoke-root', 'Home');
  const file = transcriptPath(home, CWD, SID);
  const base = join(home, '.claude', 'projects') + sep;
  assert.ok(file.startsWith(base), file);
  assert.ok(file.endsWith(`${sep}${SID}.jsonl`), file);
});

test('transcriptPath names the project dir by replacing non-alphanumerics with "-"', () => {
  const home = join('C:', 'tmp', 'smoke-root', 'Home');
  const rest = transcriptPath(home, CWD, SID).slice((join(home, '.claude', 'projects') + sep).length);
  assert.equal(rest, `C--Users-someone-work-proj${sep}${SID}.jsonl`);
  // Digits are alphanumeric: they must survive (a rule that only keeps letters would rename this folder).
  const withDigits = transcriptPath(home, 'C:\\Users\\dev2\\app_v3', SID).slice((join(home, '.claude', 'projects') + sep).length);
  assert.equal(withDigits, `C--Users-dev2-app-v3${sep}${SID}.jsonl`);
});

// ---- diffSnapshots ----
const snap = () => ({
  'a.db': { size: 10, mtimeMs: 1000 },
  'b.json': { size: 5, mtimeMs: 2000 },
  'gone.txt': null,
});

test('diffSnapshots reports nothing for identical snapshots and for null -> null', () => {
  assert.deepEqual(diffSnapshots(snap(), snap()), { changed: [] });
});

test('diffSnapshots reports a size change', () => {
  const after = snap();
  after['a.db'] = { size: 11, mtimeMs: 1000 };
  assert.deepEqual(diffSnapshots(snap(), after), { changed: ['a.db'] });
});

test('diffSnapshots reports an mtime change', () => {
  const after = snap();
  after['b.json'] = { size: 5, mtimeMs: 2001 };
  assert.deepEqual(diffSnapshots(snap(), after), { changed: ['b.json'] });
});

test('diffSnapshots reports a path that disappears', () => {
  const after = snap();
  after['a.db'] = null;
  assert.deepEqual(diffSnapshots(snap(), after), { changed: ['a.db'] });
});

test('diffSnapshots reports a path that appears', () => {
  const after = snap();
  after['gone.txt'] = { size: 1, mtimeMs: 3000 };
  assert.deepEqual(diffSnapshots(snap(), after), { changed: ['gone.txt'] });
});

test('diffSnapshots lists only the exact changed paths', () => {
  const after = snap();
  after['a.db'] = { size: 99, mtimeMs: 1000 };
  after['gone.txt'] = { size: 1, mtimeMs: 3000 };
  assert.deepEqual(diffSnapshots(snap(), after).changed.sort(), ['a.db', 'gone.txt']);
});

// ---- decide / exitCode ----
const ok = { name: 'ok', ok: true, detail: '' };
const bad = { name: 'bad', ok: false, detail: 'boom' };
const unknown = { name: 'unknown', ok: null, detail: 'n/a' };

test('decide returns PASS only when every check is true', () => {
  assert.deepEqual(decide([ok, { ...ok, name: 'ok2' }]), { verdict: 'PASS', failed: [] });
});

test('decide returns FAIL and names exactly the failed checks', () => {
  assert.deepEqual(decide([ok, bad, { ...bad, name: 'bad2' }]), { verdict: 'FAIL', failed: ['bad', 'bad2'] });
});

test('decide returns Unavailable when a check could not be determined', () => {
  assert.deepEqual(decide([ok, unknown]), { verdict: 'Unavailable', failed: [] });
});

test('decide precedence: FAIL beats Unavailable beats PASS', () => {
  assert.deepEqual(decide([ok, unknown, bad]), { verdict: 'FAIL', failed: ['bad'] });
  assert.equal(decide([unknown, ok]).verdict, 'Unavailable');
});

test('decide treats an empty list as Unavailable, never PASS', () => {
  assert.deepEqual(decide([]), { verdict: 'Unavailable', failed: [] });
});

test('exitCode maps PASS 0, FAIL 1, Unavailable 2', () => {
  assert.equal(exitCode('PASS'), 0);
  assert.equal(exitCode('FAIL'), 1);
  assert.equal(exitCode('Unavailable'), 2);
});

test('exitCode throws on an unknown verdict', () => {
  assert.throws(() => exitCode('MAYBE'));
  assert.throws(() => exitCode(undefined));
});

// The digest store (agent_digest.rs: valid_identity) accepts only a canonical hexadecimal UUID or an id that
// `redact` leaves unchanged; any other id is refused before a single page is read (found by the first real run).
test('the smoke session id is a canonical hexadecimal UUID', () => {
  assert.match(SMOKE_SESSION_ID, /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/);
});

// ---- descendants ----
// A process whose ParentProcessId equals ours but that was created BEFORE us is a leftover of an earlier owner of
// that (reused) PID, not our child (found by the second real run: a codex.exe of the user showed up as a "child").
const T0 = Date.UTC(2031, 0, 1, 12, 0, 0);
const iso = (ms) => new Date(ms).toISOString();
const proc = (ProcessId, ParentProcessId, Name, ms) => ({ ProcessId, ParentProcessId, Name, Created: ms === undefined ? undefined : iso(ms) });

test('descendants walks children and grandchildren created after their parent, as sorted unique names', () => {
  const list = [
    proc(100, 1, 'agent-radar.exe', T0),
    proc(101, 100, 'msedgewebview2.exe', T0 + 1000),
    proc(102, 101, 'msedgewebview2.exe', T0 + 2000),
    proc(103, 102, 'conhost.exe', T0 + 3000),
    proc(200, 1, 'unrelated.exe', T0 + 500),
  ];
  assert.deepEqual(descendants(list, 100), ['conhost.exe', 'msedgewebview2.exe']);
});

test('descendants ignores a process created before its supposed parent (PID reuse)', () => {
  const list = [
    proc(100, 1, 'agent-radar.exe', T0),
    proc(300, 100, 'codex.exe', T0 - 5000),
    proc(301, 300, 'codex-code-mode-host.exe', T0 - 4000),
    proc(101, 100, 'msedgewebview2.exe', T0 + 1000),
  ];
  assert.deepEqual(descendants(list, 100), ['msedgewebview2.exe']);
});

test('descendants never counts a process whose creation time is unknown, and survives cycles', () => {
  const list = [
    proc(100, 1, 'agent-radar.exe', T0),
    proc(101, 100, 'unknown-age.exe', undefined),
    proc(102, 103, 'loop-a.exe', T0 + 10),
    proc(103, 102, 'loop-b.exe', T0 + 20),
    proc(104, 100, 'ok.exe', T0),
  ];
  assert.deepEqual(descendants(list, 100), ['ok.exe']);
});

test('descendants is null when the root process is not in the list or has no creation time', () => {
  assert.equal(descendants([proc(1, 0, 'x.exe', T0)], 100), null);
  assert.equal(descendants([proc(100, 1, 'agent-radar.exe', undefined)], 100), null);
});

// ---- a transcript larger than one page ----
// agent_feed.rs persists the cursor only at intermediate page boundaries (a stream that ends inside its first page
// never writes one), and PAGE_CHARS is 16384 with 2 pages per pass: to exercise the real paging and the cursor the
// seeded transcript must be well over two pages (found by the third real run: one page => 0 cursor rows by design).
test('SMOKE_PAIRS makes the seeded transcript longer than three feed pages', () => {
  assert.ok(Buffer.byteLength(claudeTranscript(SID, CWD, T0, SMOKE_PAIRS)) > 3 * 16384, 'must exceed three pages');
});

test('claudeTranscript with N pairs has prompt, N unique tool_use/failing result pairs and a closing text', () => {
  const n = 7;
  const rows = claudeTranscript(SID, CWD, T0, n).split('\n').slice(0, -1).map(l => JSON.parse(l));
  assert.equal(rows.length, 2 * n + 2);
  const uses = rows.flatMap(r => (Array.isArray(r.message.content) ? r.message.content : []).filter(b => b.type === 'tool_use'));
  const results = rows.flatMap(r => (Array.isArray(r.message.content) ? r.message.content : []).filter(b => b.type === 'tool_result'));
  assert.equal(uses.length, n);
  assert.equal(new Set(uses.map(u => u.id)).size, n, 'tool ids are unique');
  assert.equal(uses[0].id, TOOL_USE_ID, 'the first id stays the one the runner checks');
  assert.deepEqual(results.map(r => r.tool_use_id), uses.map(u => u.id), 'each result answers its own use, in order');
  assert.ok(results.every(r => r.is_error === true));
  assert.deepEqual(rows.map(r => Date.parse(r.timestamp)), rows.map(r => Date.parse(r.timestamp)).sort((a, b) => a - b), 'timestamps stay in order');
  assert.ok(Date.parse(rows.at(-1).timestamp) <= T0 && T0 - Date.parse(rows[0].timestamp) < 60_000);
  assert.equal(claudeTranscript(SID, CWD, T0, 1), claudeTranscript(SID, CWD, T0), 'one pair is the default');
});

// Both processes name the other as parent and were created at the same instant: each is reachable from the root.
// Without the `seen` guard the walk never ends (the earlier "survives cycles" test never reached that guard).
test('descendants terminates on a reachable parent cycle with equal creation times', () => {
  assert.deepEqual(descendants([proc(100, 101, 'a.exe', T0), proc(101, 100, 'b.exe', T0)], 100), ['b.exe']);
});


test('visibleTauriWindow reads the Tauri window of the process, not the helper windows around it', () => {
  const row = (handle, visible, cls, title = '') => handle + ' visible=' + visible + ' owner=0 class=' + cls + ' title=' + title;
  const shown = [row(1, 'False', 'tray_icon_app'), row(2, 'True', 'Tauri Window', 'Aether'), row(3, 'True', 'dev.diegocortes.agentradar-sic', 'dev.diegocortes.agentradar-siw')].join('\n');
  const hidden = [row(1, 'False', 'tray_icon_app'), row(2, 'False', 'Tauri Window', 'Aether'), row(3, 'True', 'dev.diegocortes.agentradar-sic', 'dev.diegocortes.agentradar-siw'), row(4, 'True', 'Tao Thread Event Target')].join('\r\n');
  assert.equal(visibleTauriWindow(shown), true);
  assert.equal(visibleTauriWindow(hidden), false, 'a visible helper window does not count');
  assert.equal(visibleTauriWindow(hidden + '\r\nMAINWINDOWHANDLE=3'), false);
  assert.equal(visibleTauriWindow(row(9, 'True', 'Tauri Windows')), null, 'a different class is not the window');
  assert.equal(visibleTauriWindow(row(9, 'True', 'Other', 'Tauri Window')), null, 'the title is not the class');
  assert.equal(visibleTauriWindow(row(9, 'false', 'Tauri Window')), false, 'only the exact visible=True counts');
  assert.equal(visibleTauriWindow(row(9, 'True', 'Tauri Window') + '\n' + row(8, 'False', 'Tauri Window')), true, 'any visible Tauri window');
  assert.equal(visibleTauriWindow('MAINWINDOWHANDLE=5'), null, 'no Tauri window listed: nothing can be said');
  assert.equal(visibleTauriWindow(''), null);
  assert.equal(visibleTauriWindow('   '), null);
  assert.equal(visibleTauriWindow(undefined), null);
  assert.equal(visibleTauriWindow(null), null);
});

test('cpuPercent is CPU seconds over wall seconds, as a percentage of one core', () => {
  assert.equal(cpuPercent(2, 10), 20);
  assert.equal(cpuPercent(0, 10), 0);
  assert.equal(cpuPercent(15, 10), 150, 'several cores can exceed one');
  assert.equal(cpuPercent(1, 0), null, 'no time elapsed: nothing to say');
  assert.equal(cpuPercent(1, -3), null);
  assert.equal(cpuPercent(-1, 10), null, 'a process that restarted has no meaningful delta');
  assert.equal(cpuPercent(NaN, 10), null);
  assert.equal(cpuPercent(1, NaN), null);
  assert.equal(cpuPercent(null, 10), null);
  assert.equal(cpuPercent(Infinity, 10), null);
});

test('descendantPids lists pids below the root, sorted, without the root, honouring PID reuse', () => {
  const list = [
    proc(100, 1, 'agent-radar.exe', T0),
    proc(205, 100, 'msedgewebview2.exe', T0 + 1000),
    proc(150, 205, 'msedgewebview2.exe', T0 + 2000),
    proc(300, 100, 'codex.exe', T0 - 5000),
    proc(400, 999, 'other.exe', T0 + 1000),
  ];
  assert.deepEqual(descendantPids(list, 100), [150, 205]);
  assert.deepEqual(descendantPids(list, 150), []);
});

test('descendantPids is null when the root is unknown or undated, and survives cycles', () => {
  assert.equal(descendantPids([proc(1, 0, 'a.exe', T0)], 99), null);
  assert.equal(descendantPids([{ ProcessId: 5, ParentProcessId: 0, Name: 'a.exe' }], 5), null);
  const cyc = [proc(10, 11, 'a.exe', T0), proc(11, 10, 'b.exe', T0)];
  assert.deepEqual(descendantPids(cyc, 10), [11]);
});

test('parseSeconds reads a non-negative decimal number and nothing else', () => {
  assert.equal(parseSeconds('12.5\r\n'), 12.5);
  assert.equal(parseSeconds('0'), 0);
  assert.equal(parseSeconds(' 3 '), 3);
  assert.equal(parseSeconds('12,5'), null, 'a decimal comma is not trusted');
  assert.equal(parseSeconds(''), null);
  assert.equal(parseSeconds('abc'), null);
  assert.equal(parseSeconds('-1'), null);
  assert.equal(parseSeconds('1e3'), null);
  assert.equal(parseSeconds('Infinity'), null);
  assert.equal(parseSeconds(undefined), null);
});

test('a --quit with no instance of ours is sent only when the collector port is known to be free', () => {
  // The single-instance lock is keyed on the app identifier, not on the synthetic profile: if the port answers,
  // another Aether (maybe the user's own) is running and would receive the --quit.
  assert.equal(idleQuitAllowed(false), true);
  assert.equal(idleQuitAllowed(true), false);
  assert.equal(idleQuitAllowed(null), false);
  assert.equal(idleQuitAllowed(undefined), false);
  assert.equal(idleQuitAllowed('false'), false);
  assert.equal(idleQuitAllowed(0), false);
});

test('permissionRequestPayload is the Claude hook body for a permission request, carrying a command that must not leak', () => {
  const body = JSON.parse(permissionRequestPayload());
  assert.equal(body.hook_event_name, 'PermissionRequest');
  assert.equal(body.session_id, TOAST_SESSION_ID);
  assert.equal(body.cwd, TOAST_CWD);
  assert.equal(body.tool_name, 'Bash');
  assert.deepEqual(body.tool_input, { command: TOAST_SECRET_COMMAND });
  assert.ok(typeof body.tool_use_id === 'string' && body.tool_use_id.length > 0);
});

const goodRow = (extra = {}) => ({ execution_status: 'ok', payload: JSON.stringify({ title: TOAST_TITLE, body: TOAST_BODY, grouped: 0 }), ...extra });

test('toastVerdict accepts exactly one good toast', () => {
  const v = toastVerdict([goodRow()]);
  assert.equal(v.ok, true, v.detail);
});

test('toastVerdict rejects no row, several rows, a failed toast and unreadable payloads', () => {
  assert.equal(toastVerdict([]).ok, false);
  assert.equal(toastVerdict(undefined).ok, false);
  assert.equal(toastVerdict([goodRow(), goodRow()]).ok, false, 'two toasts for one alert');
  assert.equal(toastVerdict([goodRow({ execution_status: 'failed' })]).ok, false);
  assert.equal(toastVerdict([goodRow({ payload: 'not json' })]).ok, false);
  assert.equal(toastVerdict([goodRow({ payload: null })]).ok, false);
});

test('toastVerdict rejects a toast with the wrong text', () => {
  const wrongTitle = JSON.stringify({ title: 'Claude Code - other', body: TOAST_BODY, grouped: 0 });
  const wrongBody = JSON.stringify({ title: TOAST_TITLE, body: 'Terminó.', grouped: 0 });
  assert.equal(toastVerdict([goodRow({ payload: wrongTitle })]).ok, false);
  assert.equal(toastVerdict([goodRow({ payload: wrongBody })]).ok, false);
});

test('toastVerdict rejects any leak of the command, the path or a separator, even inside the right fields', () => {
  for (const leak of [TOAST_SECRET_COMMAND, 'smoke-toast-secret', 'C:', 'work\\toastproj', 'users']) {
    const payload = JSON.stringify({ title: TOAST_TITLE, body: TOAST_BODY, grouped: 0, extra: leak });
    const v = toastVerdict([goodRow({ payload })]);
    assert.equal(v.ok, false, `${leak} should be rejected`);
  }
  const inBody = JSON.stringify({ title: TOAST_TITLE, body: TOAST_BODY + ' ' + TOAST_SECRET_COMMAND, grouped: 0 });
  assert.equal(toastVerdict([goodRow({ payload: inBody })]).ok, false);
});

test('BLOCK_MS is the unattended-block wait that monitor.rs really uses', async () => {
  const { readFileSync } = await import('node:fs');
  const source = readFileSync(new URL('../src-tauri/src/monitor.rs', import.meta.url), 'utf8');
  const m = /pub const BLOCK_MS: u64 = (\d+) \* ([\d_]+);/.exec(source);
  assert.ok(m, 'monitor.rs still declares BLOCK_MS as <n> * <ms>');
  assert.equal(Number(m[1]) * Number(m[2].replace(/_/g, '')), BLOCK_MS);
});

test('TOAST_BODY is the fixed phrase that notify.rs really uses for a blocked agent', async () => {
  const { readFileSync } = await import('node:fs');
  const source = readFileSync(new URL('../src-tauri/src/notify.rs', import.meta.url), 'utf8');
  const m = /pub const PHRASE_BLOCKED: &str = "([^"]+)";/.exec(source);
  assert.ok(m, 'notify.rs still declares PHRASE_BLOCKED');
  assert.equal(m[1], TOAST_BODY);
});

test('cspViolations keeps only the messages that are content security policy violations', () => {
  const style = "Refused to apply inline style because it violates the following Content Security Policy directive: \"style-src 'self'\". Either the 'unsafe-inline' keyword, a hash ('sha256-x'), or a nonce is required to enable inline execution.";
  const script = "Refused to execute inline script because it violates the following Content Security Policy directive: \"script-src 'self'\".";
  const connect = "Refused to connect to 'https://example.com/' because it violates the following Content Security Policy directive: \"connect-src ipc: http://ipc.localhost\".";
  const out = cspViolations(['hello', style, 'Failed to load resource: the server responded with a status of 404', script, 'TypeError: x is not a function', connect]);
  assert.equal(out.length, 3);
  assert.ok(out.some(m => m.includes('style-src')) && out.some(m => m.includes('script-src')) && out.some(m => m.includes('connect-src')));
});

test('cspViolations ignores ordinary console noise, even when it mentions policies or refusing', () => {
  for (const noise of ['', 'policy changed', 'I refused to quit', 'Failed to load resource', 'Uncaught ReferenceError: Terminal is not defined', 'Download the React DevTools']) {
    assert.deepEqual(cspViolations([noise]), [], JSON.stringify(noise));
  }
});

test('cspViolations is tolerant of bad input, removes duplicates and shortens long messages', () => {
  assert.deepEqual(cspViolations(undefined), []);
  assert.deepEqual(cspViolations(null), []);
  assert.deepEqual(cspViolations([null, undefined, 42, {}]), []);
  const one = "Refused to apply inline style because it violates the following Content Security Policy directive: \"style-src 'self'\".";
  assert.equal(cspViolations([one, one, one]).length, 1, 'the same message once');
  const long = one + ' ' + 'x'.repeat(2000);
  assert.ok(cspViolations([long])[0].length <= 240, 'cut so a log line stays readable');
});

test('cspViolations also reports the eval wording', () => {
  const m = "Refused to evaluate a string as JavaScript because 'unsafe-eval' is not an allowed source of script in the following Content Security Policy directive: \"script-src 'self'\".";
  assert.equal(cspViolations([m]).length, 1);
  const wasm = "Refused to compile or instantiate WebAssembly module because 'wasm-unsafe-eval' is not an allowed source of script in the following Content Security Policy directive: \"script-src 'self'\".";
  assert.equal(cspViolations([wasm]).length, 1);
});

// ---- awayVerdict ----
const awayAnswer = (extra = {}) => ({
  since: 1_000, now: 90_000, firstRun: false, observed: true, partial: true, observedFrom: 50_000,
  rows: [{ id: 'blocked:s1', kind: 'blocked', ts: 60_000, agent: 'claude', folder: 'toastproj', subject: 'Bash', count: null, files: null, turns: null, resolved: false, fromStorage: false }],
  more: 0, notObserved: [{ what: 'blocked', agents: ['Codex'] }, { what: 'quota', agents: ['OpenCode'] }], ...extra,
});

test('awayVerdict accepts a well-formed pair of answers where the second look moved forward', () => {
  const v = awayVerdict(awayAnswer({ since: 1_000 }), awayAnswer({ since: 80_000 }));
  assert.equal(v.ok, true, v.detail);
  assert.equal(awayVerdict(awayAnswer({ since: 5_000 }), awayAnswer({ since: 5_000 })).ok, true, 'the same instant is not backwards');
  assert.equal(awayVerdict(awayAnswer({ since: null, firstRun: true }), awayAnswer({ since: 80_000 })).ok, true, 'a first answer may be the first run');
  assert.equal(awayVerdict(awayAnswer({ rows: [], more: 0 }), awayAnswer({ rows: [] })).ok, true, 'no rows is fine when nothing happened');
});

test('awayVerdict rejects answers that are not objects or miss a field', () => {
  for (const bad of [null, undefined, 'x', 7, [], {}]) {
    assert.equal(awayVerdict(bad, awayAnswer()).ok, false, JSON.stringify(bad));
    assert.equal(awayVerdict(awayAnswer(), bad).ok, false, JSON.stringify(bad));
  }
  for (const key of ['since', 'now', 'firstRun', 'observed', 'partial', 'observedFrom', 'rows', 'more', 'notObserved']) {
    const answer = awayAnswer();
    delete answer[key];
    assert.equal(awayVerdict(awayAnswer(), answer).ok, false, `${key} missing in the second answer`);
  }
});

test('awayVerdict rejects a second answer that is still the first run or looks backwards', () => {
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ firstRun: true, since: null })).ok, false, 'the look was recorded, so it is not the first run');
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ firstRun: true, since: 80_000 })).ok, false, 'a first run cannot come with a recorded look');
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ firstRun: 'no' })).ok, false, 'only a real false counts');
  assert.equal(awayVerdict(awayAnswer({ since: 80_000 }), awayAnswer({ since: 79_999 })).ok, false, 'never backwards');
});

test('awayVerdict rejects too many rows, a leaked path, junk kinds and an impossible clock', () => {
  const rows = Array.from({ length: 6 }, (_, i) => ({ id: `r${i}`, kind: 'red', folder: 'p' }));
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ rows })).ok, false, 'six rows');
  for (const folder of ['C:\\Users\\x\\proj', 'a/b', 'c:proj']) {
    const leak = awayAnswer({ rows: [{ id: 'r', kind: 'red', folder }] });
    assert.equal(awayVerdict(awayAnswer(), leak).ok, false, folder);
  }
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ rows: [{ id: 'r', kind: 'weird', folder: 'p' }] })).ok, false);
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ rows: [null] })).ok, false);
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ observedFrom: 90_001 })).ok, false, 'watching since the future');
});

test('awayVerdict rejects an empty or malformed list of what could not be observed', () => {
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ notObserved: [] })).ok, false, 'Codex gives no blocks: it must be said');
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ notObserved: [{ what: 'blocked', agents: [] }] })).ok, false);
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ notObserved: [{ what: 'other', agents: ['Codex'] }] })).ok, false);
  assert.equal(awayVerdict(awayAnswer(), awayAnswer({ notObserved: [{ what: 'blocked', agents: [3] }] })).ok, false);
});

test('awayVerdict rejects fields of the wrong type instead of trusting or crashing on them', () => {
  for (const since of [null, 'yesterday', undefined, '5']) {
    assert.equal(awayVerdict(awayAnswer(), awayAnswer({ since })).ok, false, `since ${since}`);
  }
  for (const rows of [null, {}, 5, 'abc']) {
    assert.equal(awayVerdict(awayAnswer(), awayAnswer({ rows })).ok, false, `rows ${JSON.stringify(rows)}`);
  }
  for (const now of ['abc', null, undefined, {}]) {
    assert.equal(awayVerdict(awayAnswer(), awayAnswer({ now })).ok, false, `now ${now}`);
  }
  const backslash = awayAnswer({ rows: [{ id: 'r', kind: 'red', folder: 'a\\b' }] });
  assert.equal(awayVerdict(awayAnswer(), backslash).ok, false, 'a backslash alone makes it a path');
});

// ---- ledgerVerdict ----
const ledgerAnswer = (extra = {}) => ({
  before: 0, first: { counted: true, total: 1 }, second: { counted: false, total: 1 }, after: 1, refused: 'refused', ...extra,
});

test('ledgerVerdict accepts a new mark that counts once, a repeat that does not and a refused kind', () => {
  const v = ledgerVerdict(ledgerAnswer());
  assert.equal(v.ok, true, v.detail);
  assert.equal(ledgerVerdict(ledgerAnswer({ before: 4, first: { counted: true, total: 5 }, second: { counted: false, total: 5 }, after: 5 })).ok, true, 'it works from any starting count');
});

test('ledgerVerdict rejects anything that is not an object or lacks a field', () => {
  for (const bad of [null, undefined, 3, 'x', [], {}]) assert.equal(ledgerVerdict(bad).ok, false, JSON.stringify(bad));
  for (const key of ['before', 'first', 'second', 'after', 'refused']) {
    const answer = ledgerAnswer();
    delete answer[key];
    assert.equal(ledgerVerdict(answer).ok, false, `${key} missing`);
  }
});

test('ledgerVerdict rejects a first mark that did not count or a total that is not one more', () => {
  assert.equal(ledgerVerdict(ledgerAnswer({ first: { counted: false, total: 1 } })).ok, false);
  assert.equal(ledgerVerdict(ledgerAnswer({ first: { counted: true, total: 2 }, second: { counted: false, total: 2 }, after: 2 })).ok, false, 'one more than before');
  assert.equal(ledgerVerdict(ledgerAnswer({ first: { counted: true, total: 0 }, second: { counted: false, total: 0 }, after: 0 })).ok, false);
  assert.equal(ledgerVerdict(ledgerAnswer({ before: -1, first: { counted: true, total: 0 }, second: { counted: false, total: 0 }, after: 0 })).ok, false, 'a negative count');
  assert.equal(ledgerVerdict(ledgerAnswer({ before: 0.5 })).ok, false);
  assert.equal(ledgerVerdict(ledgerAnswer({ before: 0.5, first: { counted: true, total: 1.5 }, second: { counted: false, total: 1.5 }, after: 1.5 })).ok, false, 'a fractional count that is otherwise consistent');
  assert.equal(ledgerVerdict(ledgerAnswer({ first: null })).ok, false);
});

test('ledgerVerdict rejects a repeat that counts again or moves the total, and a count that disagrees', () => {
  assert.equal(ledgerVerdict(ledgerAnswer({ second: { counted: true, total: 1 } })).ok, false, 'idempotent');
  assert.equal(ledgerVerdict(ledgerAnswer({ second: { counted: false, total: 2 } })).ok, false, 'the total does not move');
  assert.equal(ledgerVerdict(ledgerAnswer({ second: null })).ok, false);
  assert.equal(ledgerVerdict(ledgerAnswer({ after: 2 })).ok, false, 'the count agrees with the last total');
  assert.equal(ledgerVerdict(ledgerAnswer({ after: '1' })).ok, false);
});

test('ledgerVerdict rejects an unknown kind that was accepted', () => {
  assert.equal(ledgerVerdict(ledgerAnswer({ refused: 'accepted' })).ok, false);
  assert.equal(ledgerVerdict(ledgerAnswer({ refused: undefined })).ok, false);
});
