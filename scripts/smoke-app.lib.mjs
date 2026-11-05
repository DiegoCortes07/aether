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
export function descendants(procs, rootPid) {
  const born = (p) => (p && p.Created ? Date.parse(p.Created) : NaN);
  const root = procs.find(p => p.ProcessId === rootPid);
  if (!Number.isFinite(born(root))) return null;
  const names = new Set();
  const seen = new Set([rootPid]);
  const queue = [root];
  while (queue.length > 0) {
    const parent = queue.shift();
    for (const p of procs) {
      if (p.ParentProcessId !== parent.ProcessId || seen.has(p.ProcessId)) continue;
      if (!Number.isFinite(born(p)) || born(p) < born(parent)) continue;
      seen.add(p.ProcessId);
      names.add(String(p.Name));
      queue.push(p);
    }
  }
  return [...names].sort();
}
