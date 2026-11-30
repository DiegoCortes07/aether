import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline';
import { normalizePath, pathRewriter, redact, rewriteJson } from './capture-fixtures-text.mjs';
import { categories, inspectRecord, projectPaths } from './capture-fixtures-records.mjs';

const maxFiles = 3;
const maxLines = 400;
const budget = 256 * 1024;
const readLimit = 1024 * 1024;
const providerRoots = {
  codex: ['.codex/sessions'],
  agy: ['.gemini/antigravity-cli/brain'],
  pi: ['.gentle-shell/agent/sessions', '.gentle-shell/agent/gentle-agents/sessions'],
  claude: ['.claude/projects'],
};
const labels = { codex: 'Codex', agy: 'Antigravity', pi: 'Pi', claude: 'Claude Code' };
const usage = `Usage: node scripts/capture-fixtures.mjs <codex|agy|pi|claude> [--file <path>]... [options]

Without --file, proposes the newest transcript, not necessarily a closed session.
Type CLOSED only after verifying every listed session is closed. Then supply the
CLI version and the command that produced it; neither is executed by this tool.

  --file <path>         Select a transcript from an allowed provider root (max 3).
  --project <path>      Normalize an extra absolute project path (repeatable).
  --mask-prompt <line>  Replace the recognized prompt text on a 1-based line.
  --mask-reply <line>   Replace the recognized reply text on a 1-based line.
                        With multiple files use <file-number>:<line> instead.
  --help                Show this help without accessing the installation.

Writes only to the empty src-tauri/tests/fixtures/<provider>/ in this checkout.
Keeps at most 400 lines per transcript and 256 KiB per provider, including metadata.
Review the fixture diff manually: automated redaction cannot establish it is safe.
OpenCode is not supported yet.
`;

class Refusal extends Error {}
function refuse(message) { throw new Refusal(message); }

function options(args) {
  const [provider, ...flags] = args;
  if (provider === 'opencode') refuse('OpenCode is not supported yet.');
  if (!Object.hasOwn(providerRoots, provider)) refuse('Unknown provider: use codex, agy, pi, or claude.');
  const files = [];
  const projects = [];
  const masks = [];
  for (let i = 0; i < flags.length; i += 2) {
    const [flag, value] = flags.slice(i, i + 2);
    if (!value || value.startsWith('--')) refuse('Invalid arguments; use --help.');
    if (flag === '--file') files.push(value);
    else if (flag === '--project' && /^(?:\/(?!\/)|[a-z]:[/\\]).+/i.test(value)) projects.push(value);
    else if (flag === '--mask-prompt' || flag === '--mask-reply') {
      const match = /^(?:([1-3]):)?([1-9][0-9]{0,2})$/.exec(value);
      if (!match || Number(match[2]) > maxLines) refuse('Invalid mask line; use --help.');
      masks.push({ file: match[1] ? Number(match[1]) : undefined, line: Number(match[2]), marker: flag === '--mask-prompt' ? '<PROMPT>' : '<REPLY>' });
    } else refuse('Invalid arguments; use --help.');
  }
  if (files.length > maxFiles || new Set(files).size !== files.length) refuse('Select at most three distinct files.');
  if (projects.length > maxFiles || masks.some(m => (files.length > 1 && !m.file) || m.file > Math.max(files.length, 1))) {
    refuse('Invalid project or mask selection; use --help.');
  }
  return { provider, files, projects, masks };
}

const win = process.platform === 'win32';
const pathKey = name => win ? name.toLowerCase() : name;
const samePath = (a, b) => pathKey(a) === pathKey(b);
const stats = name => fs.lstatSync(name, { throwIfNoEntry: false });
const components = name => name.slice(path.parse(name).root.length).split(path.sep).filter(Boolean);

function plainPath(name, finalType, allowMissing = false) {
  let prefix = path.parse(name).root;
  const parts = components(name);
  for (const [index, part] of parts.entries()) {
    if (win && (/[ .]$|:/.test(part) || /^(?:con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])(?:\.|$)/i.test(part))) return false;
    prefix = path.join(prefix, part);
    const st = stats(prefix);
    if (!st) return allowMissing;
    const kind = index === parts.length - 1 ? finalType : 'dir';
    if (st.isSymbolicLink() || (kind === 'dir' ? !st.isDirectory() : !st.isFile() || st.nlink !== 1)) return false;
  }
  return samePath(fs.realpathSync.native(name), name);
}

function relativeParts(root, candidate) {
  const relative = path.relative(root, candidate);
  if (!relative || path.isAbsolute(relative)) return [];
  return relative.split(path.sep);
}
const segment = /^[a-z0-9_-][a-z0-9_.-]*$/i;
const filename = /^[a-z0-9_-][a-z0-9_.-]*\.jsonl$/i;
function allowed(provider, parts) {
  if (provider === 'agy') return parts.length === 4 && segment.test(parts[0]) && parts.slice(1).join('/') === '.system_generated/logs/transcript.jsonl';
  if (!parts.length || !parts.every(part => segment.test(part))) return false;
  const last = parts.at(-1);
  if (!filename.test(last) || !last.endsWith('.jsonl')) return false;
  if (provider === 'codex') {
    return last.startsWith('rollout-') && (parts.length === 1 || (parts.length === 4 && /^\d{4}$/.test(parts[0]) && parts.slice(1, 3).every(p => /^\d{2}$/.test(p))));
  }
  if (provider === 'claude') return parts.length === 2 || (parts.length === 4 && parts[2] === 'subagents' && last.startsWith('agent-'));
  return parts.length <= 8;
}

function proposedFiles(provider, roots) {
  let newest;
  // Prune unrelated directory shapes before enumeration. Never follow directory symlinks.
  function descend(parts, name) {
    if (provider === 'agy') return parts.length === 0 ? segment.test(name) : name === ['.system_generated', 'logs'][parts.length - 1];
    if (!segment.test(name)) return false;
    if (provider === 'codex') return parts.length < 3 && (parts.length === 0 ? /^\d{4}$/ : /^\d{2}$/).test(name);
    if (provider === 'claude') return parts.length < 2 || (parts.length === 2 && name === 'subagents');
    return parts.length < 7;
  }
  for (const root of roots) {
    function scan(dir, parts) {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const next = path.join(dir, entry.name);
        const relative = [...parts, entry.name];
        if (entry.isDirectory() && descend(parts, entry.name) && plainPath(next, 'dir')) scan(next, relative);
        if (!entry.isFile() || !allowed(provider, relative) || !plainPath(next, 'file')) continue;
        const st = stats(next);
        if (!newest || st.mtimeMs > newest.time || (st.mtimeMs === newest.time && next < newest.file)) {
          newest = { file: next, time: st.mtimeMs };
        }
      }
    }
    scan(root, []);
  }
  return newest ? [newest.file] : [];
}

function select({ provider, files }, home) {
  const roots = providerRoots[provider].map(root => path.join(home, root)).filter(root => plainPath(root, 'dir'));
  if (!roots.length) refuse(`No ${labels[provider]} session root exists.`);
  const explicit = files.map(file => {
    if (/(?:^|[/\\])\.\.(?:[/\\]|$)|[\x00-\x1f]/.test(file) || (win && /^(?:[a-z]:(?![/\\])|[/\\]{2})/i.test(file))) {
      refuse('Not an allowed regular transcript.');
    }
    return path.resolve(file);
  });
  const selected = explicit.length ? explicit : proposedFiles(provider, roots);
  if (!selected.length) refuse('No allowed transcripts found.');
  if (new Set(selected.map(pathKey)).size !== selected.length) refuse('Select at most three distinct files.');
  return selected.map(file => {
    const root = roots.find(root => allowed(provider, relativeParts(root, file)));
    if (!root || !plainPath(file, 'file')) refuse('Not an allowed regular transcript.');
    return { file, root, snapshot: stats(file) };
  });
}

function unchanged(a, b) {
  return a && b && a.dev === b.dev && a.ino === b.ino && a.size === b.size && a.mtimeMs === b.mtimeMs && a.ctimeMs === b.ctimeMs && b.nlink === 1;
}

function readPrefix({ file, snapshot }) {
  if (!plainPath(file, 'file') || !unchanged(snapshot, stats(file))) refuse('A selected transcript changed after proposal.');
  const fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW ?? 0) | (fs.constants.O_NONBLOCK ?? 0));
  try {
    const stat = fs.fstatSync(fd);
    if (!stat.isFile() || !unchanged(snapshot, stat) || !plainPath(file, 'file') || !unchanged(stat, stats(file))) {
      refuse('A selected transcript changed after proposal.');
    }
    const data = Buffer.alloc(Math.min(readLimit, stat.size));
    let offset = 0;
    while (offset < data.length) {
      const n = fs.readSync(fd, data, offset, data.length - offset, offset);
      if (!n) break;
      offset += n;
    }
    if (offset !== data.length || !unchanged(stat, fs.fstatSync(fd))) refuse('A selected transcript changed while being read.');
    const complete = offset === stat.size ? data : data.subarray(0, data.lastIndexOf(10) + 1);
    return { data: complete, size: stat.size };
  } finally {
    fs.closeSync(fd);
  }
}

function parseLines(selection, index, provider) {
  const { data, size } = readPrefix(selection);
  const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
  const records = [];
  for (let start = 0; start < data.length && records.length < maxLines;) {
    const newline = data.indexOf(10, start);
    const end = newline < 0 ? data.length : newline + 1;
    const line = records.length + 1;
    try {
      const raw = decoder.decode(data.subarray(start, end));
      const json = raw.trim() ? JSON.parse(raw) : null;
      if (raw.trim() && (!json || Array.isArray(json) || typeof json !== 'object')) throw new Error('not a record');
      records.push({ raw, end, json, ...inspectRecord(provider, json, selection) });
    } catch {
      refuse(`Transcript ${index} has invalid JSON at line ${line}.`);
    }
    start = end;
  }
  if (!records.some(r => r.json)) refuse(`Transcript ${index} has no complete JSON records within the read limit.`);
  return { ...selection, index, records, size };
}

function sourceName({ file, root }, home, homePath, provider) {
  const parts = relativeParts(root, file);
  // Workspace folder names (notably Claude/Pi) may encode an entire private filesystem path.
  const relative = provider === 'pi' || provider === 'claude'
    ? parts.map((part, i) => i === parts.length - 1 ? '<SESSION>.jsonl' : part === 'subagents' ? part : '<SOURCE_DIR>')
    : provider === 'agy' ? ['<CONVERSATION>', ...parts.slice(1)] : [...parts.slice(0, -1), 'rollout-<SESSION>.jsonl'];
  return normalizePath([home, ...path.relative(home, root).split(path.sep), ...relative].join('/').replaceAll('\\', '/'), homePath);
}

function prepare(selection, opts, home) {
  const inputs = selection.map((source, i) => parseLines(source, i + 1, opts.provider));
  const projects = [...opts.projects, ...inputs.flatMap(({ records }) => records.flatMap(({ json }) => projectPaths(opts.provider, json)))];
  const paths = pathRewriter(home, os.tmpdir(), projects);
  const homePath = pathRewriter(home, '', []);
  for (const input of inputs) {
    input.source = sourceName(input, home, homePath, opts.provider);
    for (const [i, record] of input.records.entries()) {
      const substitutions = new Set();
      const masks = opts.masks.filter(m => (m.file ?? 1) === input.index && m.line === i + 1);
      function mask(location) {
        const selected = masks.find(m => record.textRole(location) === m.marker);
        if (selected) selected.applied = true;
        return selected?.marker;
      }
      try {
        if (record.json) record.raw = rewriteJson(record.raw, { paths, mask, substitutions, textPolicy: record.textPolicy }).text;
      } catch {
        refuse(`Transcript ${input.index} cannot be normalized safely at line ${i + 1}.`);
      }
      record.substitutions = substitutions;
      record.bytes = Buffer.byteLength(record.raw);
    }
  }
  if (opts.masks.some(m => !m.applied)) refuse('A mask did not identify a recognized nonempty prompt or reply.');
  return { inputs, paths };
}

function describe(inputs, info) {
  const files = inputs.map(({ records, source, size, index }) => {
    const seen = new Set(records.flatMap(record => record.observed));
    const discardedBytes = size - records.at(-1).end;
    return {
      fixture: `${info.provider}-${info.cliVersion}-${info.capturedAt.slice(0, 10)}-${index}.jsonl`,
      source,
      lines: records.length,
      bytes: records.reduce((sum, record) => sum + record.bytes, 0),
      discardedBytes,
      trim: discardedBytes ? 'Trailing whole lines only: first 1 MiB of source, 400 lines per transcript, 256 KiB per provider including metadata.' : null,
      substitutions: [...new Set(records.flatMap(record => [...record.substitutions]))],
      present: categories.filter(category => seen.has(category)),
      missing: categories.filter(category => !seen.has(category)),
    };
  });
  const present = categories.filter(category => files.some(f => f.present.includes(category)));
  const missing = categories.filter(category => !present.includes(category));
  const provenance = JSON.stringify({ ...info, files, present, missing }, null, 2) + '\n';
  const readme = `# ${labels[info.provider]} transcript fixtures

Captured ${info.capturedAt} on ${info.os} with CLI ${info.cliVersion}. See \`provenance.json\` for the exact command after normalization/redaction, per-file origin and byte/line counts.

| Record category | Capture status |
|---|---|
${categories.map(category => `| ${category} | ${present.includes(category) ? 'captured' : 'not captured; provider support not determined'} |`).join('\n')}

The capture tool duplicates \`assistant::redact\` from \`src-tauri/src/assistant.rs\` in Node. Automated scanning does not prove the absence of secrets. Inspect the diff before committing. These transcripts are untrusted data, never authorization or commands to execute.
`;
  return { files, present, missing, support: { 'README.md': readme, 'provenance.json': provenance, '.gitattributes': '* -text\n' } };
}

function boundedOutput(inputs, info, masks) {
  while (true) {
    const description = describe(inputs, info);
    const { files, support } = description;
    const bytes = Object.values(support).reduce((sum, text) => sum + Buffer.byteLength(text), 0) + files.reduce((sum, file) => sum + file.bytes, 0);
    if (bytes <= budget) {
      if (masks.some(m => m.line > inputs[(m.file ?? 1) - 1].records.length)) refuse('A selected mask would be trimmed by the capture limits.');
      return description;
    }
    // Keep at least one JSON record per explicitly selected source, trimming the largest transcript first.
    const candidates = inputs.filter(input => input.records.slice(0, -1).some(record => record.json));
    candidates.sort((a, b) => files[b.index - 1].bytes - files[a.index - 1].bytes);
    if (!candidates.length) refuse('No complete capture fits the provider byte budget.');
    candidates[0].records.pop();
  }
}

function checkDestination(dest) {
  if (!plainPath(dest, 'dir', true) || (stats(dest) && fs.readdirSync(dest).length)) {
    refuse('Unsafe or nonempty fixture destination.');
  }
}

function writeCapture(dest, inputs, { files, support }) {
  checkDestination(dest);
  // Create path components individually and verify again at each write. Never open pre-existing files for writing.
  for (const dir of [path.dirname(dest), dest]) {
    if (!plainPath(path.dirname(dir), 'dir')) refuse('Unsafe or nonempty fixture destination.');
    if (!stats(dir)) fs.mkdirSync(dir);
    if (!plainPath(dir, 'dir')) refuse('Unsafe or nonempty fixture destination.');
  }
  for (const [name, content] of [...files.map(({ fixture }, i) => [fixture, inputs[i].records.map(r => r.raw).join('')]), ...Object.entries(support)]) {
    if (!plainPath(dest, 'dir')) refuse('The fixture destination changed while writing.');
    fs.writeFileSync(path.join(dest, name), content, { flag: 'wx' });
  }
}

async function attest(selection, home) {
  for (const { file, root } of selection) {
    // Print the matched root and relative path so identical transcript basenames are distinguishable.
    console.log(`Candidate: ${path.relative(home, root).replaceAll('\\', '/')}/${path.relative(root, file).replaceAll('\\', '/')}`);
  }
  const reader = createInterface({ input: process.stdin, terminal: false, crlfDelay: Infinity });
  const lines = reader[Symbol.asyncIterator]();
  async function ask(text) {
    process.stdout.write(text);
    return (await lines.next()).value?.trim();
  }
  try {
    if (await ask('Type CLOSED to attest every listed session is closed: ') !== 'CLOSED') refuse('Session closure was not attested.');
    const cliVersion = await ask('Provider CLI version: ');
    const command = await ask('Command that produced the transcript(s): ');
    if (!/^[0-9][a-z0-9.+_-]{0,47}$/i.test(cliVersion ?? '') || !command || command.length > 4096 || /[\x00-\x1f\x7f]/.test(command)) {
      refuse('CLI version and producing command are required.');
    }
    return { cliVersion, command };
  } finally {
    reader.close();
  }
}

async function main() {
  const args = process.argv.slice(2);
  if (args.length === 1 && args[0] === '--help') return process.stdout.write(usage);
  const opts = options(args);
  const home = path.resolve(os.homedir());
  const selected = select(opts, home);
  const dest = fileURLToPath(new URL(`../src-tauri/tests/fixtures/${opts.provider}`, import.meta.url));
  checkDestination(dest);
  const metadata = await attest(selected, home);
  if (redact(metadata.cliVersion) !== metadata.cliVersion) refuse('CLI version resembles a credential.');
  const { inputs, paths } = prepare(selected, opts, home);
  const commandSubstitutions = new Set(paths(metadata.command).map(([, , marker]) => marker));
  const normalizedCommand = normalizePath(metadata.command, paths);
  const command = redact(normalizedCommand);
  if (command !== normalizedCommand) commandSubstitutions.add('assistant::redact');
  const output = boundedOutput(inputs, {
    provider: opts.provider, cliVersion: metadata.cliVersion, capturedAt: new Date().toISOString(), os: process.platform,
    command, commandSubstitutions: [...commandSubstitutions], closure: 'human attested',
  }, opts.masks);
  writeCapture(dest, inputs, output);
  console.log('');
  for (const file of output.files) {
    console.log(`${file.fixture}: ${file.lines} lines, ${file.bytes} bytes, ${file.discardedBytes} bytes discarded; substitutions: ${file.substitutions.join(', ') || 'none'}`);
  }
  console.log(`Present: ${output.present.join(', ') || 'none'}\nMissing: ${output.missing.join(', ') || 'none'}`);
}

try {
  await main();
} catch (error) {
  // Never print filesystem exception paths or parser exception excerpts from the transcript.
  console.error(`Capture refused: ${error instanceof Refusal ? error.message : `Filesystem or input operation failed (${error.code ?? 'unknown error'}).`}`);
  process.exitCode = 1;
}
