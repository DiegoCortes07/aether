const UNKNOWN = Object.freeze({ names: null, complete: false });
const TEST_SCOPES = new Set(['src_tauri', 'aether_worktrees', 'aether_desktop', 'aether_run', 'npm', 'aether_node']);

function integer(value) {
  if (!/^(?:0|[1-9][0-9]*)$/.test(value)) return null;
  const parsed = Number(value);
  return Number.isSafeInteger(parsed) ? parsed : null;
}

function failedRustNames(output) {
  const summaries = [...output.matchAll(/^test result:\s*FAILED\.[^\r\n]*?\b([0-9]+) failed\b[^\r\n]*$/gm)];
  if (!summaries.length) return null;
  const counts = summaries.map((match) => integer(match[1]));
  if (counts.some((count) => count === null || count < 1)) return null;
  const aggregate = [...output.matchAll(/^error:\s*([0-9]+) targets? failed:/gm)];
  if (aggregate.length > 1) return null;
  if (aggregate.length && integer(aggregate[0][1]) !== summaries.length) return null;
  for (const line of output.split(/\r?\n/)) {
    if (/^error:/i.test(line.trim()) && !/^error:\s*test failed, to rerun pass `[^`]+`$/i.test(line.trim())
        && !/^error:\s*[0-9]+ targets? failed:/i.test(line.trim())) return null;
  }

  const inlineNames = [];
  const listedNames = [];
  let inFailureList = false;
  for (const raw of output.split(/\r?\n/)) {
    const line = raw.trimEnd();
    if (inFailureList) {
      if (!line || line.startsWith('test result:')) inFailureList = false;
      else {
        const item = /^    (\S+)$/.exec(line);
        if (item) listedNames.push(item[1]);
        continue;
      }
    }
    if (line === 'failures:') { inFailureList = true; continue; }
    const inline = /^test\s+(\S+)\s+\.\.\.\s+FAILED\b/.exec(line);
    if (inline) inlineNames.push(inline[1]);
  }
  const declared = counts.reduce((sum, count) => sum + count, 0);
  const unique = (names) => names.length === declared && new Set(names).size === names.length;
  if (inlineNames.length && !unique(inlineNames)) return null;
  if (listedNames.length && !unique(listedNames)) return null;
  if (inlineNames.length && listedNames.length) {
    return inlineNames.every((name) => listedNames.includes(name)) && listedNames.every((name) => inlineNames.includes(name))
      ? inlineNames : null;
  }
  if (inlineNames.length) return inlineNames;
  return unique(listedNames) ? listedNames : null;
}

// Only flat, complete Node reports. A file-level loader error, an aborted
// worker or a cancelled parent is not a named assertion in the project.
function nodeCounts(lines, marker) {
  const counts = new Map();
  for (const line of lines) {
    if (!line.startsWith(marker)) continue;
    const match = /^(tests|suites|pass|fail|cancelled|skipped|todo) ([0-9]+)$/.exec(line.slice(marker.length));
    if (!match) continue;
    if (counts.has(match[1]) || integer(match[2]) === null) return null;
    counts.set(match[1], integer(match[2]));
  }
  if (counts.size !== 7 || counts.get('suites') || counts.get('cancelled') || counts.get('todo')) return null;
  const total = counts.get('tests');
  const failed = counts.get('fail');
  if (!failed || failed + counts.get('pass') + counts.get('skipped') !== total) return null;
  return { total, failed };
}

function failedTapNames(lines) {
  const counts = nodeCounts(lines, '# ');
  const plans = lines.filter(line => /^1\.\./.test(line));
  if (!counts || plans.length !== 1 || plans[0] !== '1..' + counts.total
      || lines.filter(line => line === 'TAP version 13').length !== 1) return null;
  const names = [];
  let row = 0;
  let pending = null;
  for (const line of lines) {
    if (pending) {
      if (line === '  ...') {
        if (!pending.assertion || !pending.test) return null;
        pending = null;
        continue;
      }
      if (!line.startsWith('  ')) return null;
      if (/^  failureType:/.test(line)) {
        if (pending.test || !/^  failureType: ['"]?testCodeFailure['"]?$/.test(line)) return null;
        pending.test = true;
      }
      if (/^  code:/.test(line)) {
        if (pending.assertion || !/^  code: ['"]?ERR_ASSERTION['"]?$/.test(line)) return null;
        pending.assertion = true;
      }
      continue;
    }
    const item = /^(ok|not ok) ([0-9]+) - (.+)$/.exec(line);
    if (!item) continue;
    if (integer(item[2]) !== ++row) return null;
    if (item[1] === 'not ok') {
      names.push(item[3].trim());
      pending = {};
    }
  }
  return !pending && row === counts.total && names.length === counts.failed ? names : null;
}

function failedSpecNames(lines) {
  const counts = nodeCounts(lines, 'ℹ ');
  const end = lines.indexOf('✖ failing tests:');
  if (!counts || end < 0 || lines.lastIndexOf('✖ failing tests:') !== end) return null;
  const entries = [];
  let rows = 0;
  const item = /^(✔|✖|﹣) (.+?)(?: \([0-9]+(?:\.[0-9]+)?m?s\))?$/;
  for (const line of lines.slice(0, end)) {
    const row = item.exec(line);
    if (!row) continue;
    rows++;
    if (row[1] === '✖') entries.push(row[2]);
  }
  if (rows !== counts.total || entries.length !== counts.failed) return null;
  const reported = [];
  let awaitingError = false;
  for (const line of lines.slice(end + 1)) {
    const row = item.exec(line);
    if (row) {
      if (awaitingError || row[1] !== '✖') return null;
      reported.push(row[2]);
      awaitingError = true;
    } else if (/^  AssertionError \[ERR_ASSERTION\](?::|$)/.test(line)) {
      if (!awaitingError) return null;
      awaitingError = false;
    }
  }
  return !awaitingError && reported.length === entries.length
    && entries.every((name, i) => reported[i] === name) ? entries : null;
}

export function computeFailureReport(output, options = {}) {
  const { status, outputComplete = false, program, testScope } = options;
  const scoped = Object.prototype.hasOwnProperty.call(options, 'testScope');
  if (!outputComplete || typeof output !== 'string') return UNKNOWN;
  if (scoped && !TEST_SCOPES.has(testScope)) return UNKNOWN;
  if (status === 0) {
    if (scoped && /^(?:test\s+\S+\s+\.\.\.\s+FAILED\b|test result:\s*FAILED\.|test result:.*\b[1-9][0-9]* failed\b|not ok [0-9]+(?:\s|$)|# fail [1-9][0-9]*\b|ℹ fail [1-9][0-9]*\b|✖ failing tests:)/m.test(output)) return UNKNOWN;
    return { names: [], complete: true };
  }
  if (status !== 1 && status !== 101) return UNKNOWN;
  const lines = output.split(/\r?\n/);
  if (/\b(?:no space left on device|enospc|disk full|not enough space on the disk|out of memory|cannot allocate memory|enomem|os error 112|process timed out|command timed out|job timed out|timed out|timeout expired|time limit exceeded|deadline exceeded)\b/i.test(output)
      || /^(?:error\[[A-Z]\d+\]:|could not compile\b|failed to compile\b|caused by:|Bail out!|npm (?:ERR!|error\b))/im.test(output)) return UNKNOWN;

  const rust = /^test result:\s*FAILED\./m.test(output);
  const tap = /^(?:TAP version |# (?:tests|pass|fail) )/m.test(output);
  const spec = /^ℹ (?:tests|pass|fail) /m.test(output);
  if ([rust, tap, spec].filter(Boolean).length !== 1) return UNKNOWN;
  if (program && (rust ? program !== 'cargo' : !['npm', 'npm.cmd'].includes(program))) return UNKNOWN;
  if (rust && status !== 101) return UNKNOWN;
  if (!rust && (status !== 1 || /^error:/im.test(output))) return UNKNOWN;
  const names = rust ? failedRustNames(output) : tap ? failedTapNames(lines) : failedSpecNames(lines);
  if (!names || names.some(name => !name.trim() || name.includes('\ufffd')) || new Set(names).size !== names.length) return UNKNOWN;
  return { names: scoped ? names.map((name) => `${testScope}::${name}`) : names, complete: true };
}
