import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

const capture = 'capture-fixtures.mjs';
const fixtures = 'src-tauri/tests/fixtures';
const metadata = 'CLOSED\n1.2.3\nprovider --example\n';
const confirmation = 'Type CLOSED to attest every listed session is closed: ';
const questions = `${confirmation}Provider CLI version: Command that produced the transcript(s): `;
const roots = {
  codex: '.codex/sessions', agy: '.gemini/antigravity-cli/brain',
  pi: '.gentle-shell/agent/sessions', claude: '.claude/projects',
};

function sandbox(t) {
  const dir = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'aether-capture-')));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const repo = path.join(dir, 'repo');
  const home = path.join(dir, 'home');
  const temp = path.join(dir, 'scratch');
  const scripts = path.join(repo, 'scripts');
  const put = (base, name, content) => {
    const file = path.join(base, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, content);
    return file;
  };
  for (const name of fs.readdirSync(new URL('.', import.meta.url))) {
    if (name.startsWith('capture-fixtures') && name.endsWith('.mjs') && !name.endsWith('.test.mjs')) {
      put(scripts, name, fs.readFileSync(new URL(name, import.meta.url)));
    }
  }
  fs.mkdirSync(path.join(repo, 'src-tauri/tests'), { recursive: true });
  fs.mkdirSync(home);
  fs.mkdirSync(temp);
  function run(args, input = metadata) {
    const result = spawnSync(process.execPath, [path.join(scripts, capture), ...args], {
      cwd: temp, input, encoding: 'utf8', timeout: 5000,
      env: { HOME: home, USERPROFILE: home, TEMP: temp, TMP: temp, TMPDIR: temp, SystemRoot: process.env.SystemRoot },
    });
    assert.ifError(result.error);
    return { status: result.status, stdout: result.stdout, stderr: result.stderr };
  }
  return {
    dir, repo, home, temp, run,
    out: (provider = 'codex') => path.join(repo, fixtures, provider),
    put: (provider, name, data) => put(home, `${roots[provider]}/${name}`, data),
  };
}

const row = '{"type":"session_meta","payload":{"cwd":"/synthetic/project","id":"test-id"}}\n';
const proposal = (...names) => names.map(name => `Candidate: .codex/sessions/${name}\n`).join('');
function rejected(box, args, message, input, stdout = '') {
  assert.deepEqual(box.run(args, input), { status: 1, stdout, stderr: `Capture refused: ${message}\n` });
  assert.ok(!fs.existsSync(path.join(box.repo, fixtures)), 'no destination created on rejection');
}
function written(box, provider, expected) {
  const folder = box.out(provider);
  const facts = JSON.parse(fs.readFileSync(path.join(folder, 'provenance.json'), 'utf8'));
  assert.equal(facts.provider, provider);
  assert.match(facts.capturedAt, /^\d{4}-\d\d-\d\dT/);
  assert.equal(facts.os, process.platform);
  assert.equal(facts.cliVersion, '1.2.3');
  assert.equal(facts.command, 'provider --example');
  assert.equal(facts.closure, 'human attested');
  assert.deepEqual(fs.readdirSync(folder).sort(), ['.gitattributes', 'README.md', 'provenance.json', ...facts.files.map(file => file.fixture)].sort());
  assert.equal(fs.readFileSync(path.join(folder, '.gitattributes'), 'utf8'), '* -text\n');
  const readme = fs.readFileSync(path.join(folder, 'README.md'), 'utf8');
  assert.match(readme, /does not prove the absence of secrets/);
  assert.match(readme, /duplicates `assistant::redact`/);
  const values = facts.files.map(file => fs.readFileSync(path.join(folder, file.fixture), 'utf8'));
  if (expected) assert.deepEqual(values, expected);
  return { facts, values };
}

test('help is side-effect free; unsupported provider, missing root and arbitrary output are refused', t => {
  const box = sandbox(t);
  const help = box.run(['--help']);
  assert.equal(help.status, 0, help.stderr);
  assert.equal(help.stderr, '');
  assert.match(help.stdout, /^Usage: node scripts\/capture-fixtures\.mjs/);
  assert.match(help.stdout, /CLOSED/);
  rejected(box, ['unknown'], 'Unknown provider: use codex, agy, pi, or claude.');
  rejected(box, ['opencode'], 'OpenCode is not supported yet.');
  rejected(box, ['codex'], 'No Codex session root exists.');
  rejected(box, ['codex', '--output', box.temp], 'Invalid arguments; use --help.');
});

test('latest proposal never stands in for human attestation, including explicit files', t => {
  const box = sandbox(t);
  const older = box.put('codex', '2026/11/28/rollout-older.jsonl', row);
  const newer = box.put('codex', '2026/11/28/rollout-newer.jsonl', row);
  fs.utimesSync(older, 1, 1);
  fs.utimesSync(newer, 2, 2);
  rejected(box, ['codex'], 'Session closure was not attested.', 'yes\n', proposal('2026/11/28/rollout-newer.jsonl') + confirmation);
  rejected(box, ['codex', '--file', older], 'Session closure was not attested.', '', proposal('2026/11/28/rollout-older.jsonl') + confirmation);
  rejected(box, ['codex'], 'CLI version and producing command are required.', 'CLOSED\n\n\n', proposal('2026/11/28/rollout-newer.jsonl') + questions);
  const result = box.run(['codex']);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  assert.match(result.stdout, /Present: metadata\nMissing: prompt, reply, reasoning, tool start, tool OK, tool error, subagent, end\n$/);
  const { facts } = written(box, 'codex', [row.replace('/synthetic/project', '/<PROJECT>')]);
  assert.equal(facts.files[0].source, `${path.parse(box.home).root.replaceAll('\\', '/')}<HOME>/.codex/sessions/2026/11/28/rollout-<SESSION>.jsonl`);
  assert.equal(fs.readFileSync(newer, 'utf8'), row);
});

test('substitutions preserve JSON tokens, escapes, line endings and absolute path shapes', t => {
  const box = sandbox(t);
  const home = box.home.replaceAll('\\', '/');
  const cwd = `${home}/source/private-project`;
  const absoluteMarker = `${path.parse(box.home).root.replaceAll('\\', '/')}<PROJECT>`;
  const input = [
    ` { "type":"session_meta", "payload":{"cwd":${JSON.stringify(cwd)},"id":"01234567-89ab-4cde-8123-456789abcdef"}, "n":9.00e2 }\r\n`,
    `{"type":"event_msg","payload":{"type":"agent_message","message":"caf\\u00e9 token=synthetic \\/ ${cwd}/file.txt"}}\r\n`,
    '{"type":"event_msg","payload":{"type":"user_message","message":"private example","other":true}}\r\n',
    '{"type":"event_msg","payload":{"type":"agent_message","message":"safe reply"}}',
  ].join('');
  const file = box.put('codex', 'rollout-example.jsonl', input);
  const result = box.run(['codex', '--file', file, '--mask-prompt', '3'], `CLOSED\n1.2.3\nprovider --example\n`);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  assert.match(result.stdout, /Present: metadata, prompt, reply\n/);
  const { facts } = written(box, 'codex', [input.replaceAll(cwd, absoluteMarker).replace('token=synthetic', 'token=[redacted]').replace('private example', '<PROMPT>')]);
  assert.ok(facts.files[0].substitutions.includes('<PROMPT>'));
  assert.equal(facts.files[0].lines, 4);
  assert.equal(facts.files[0].discardedBytes, 0);
  assert.equal(fs.readFileSync(file, 'utf8'), input);
});

test('credential redaction preserves escaped bytes between changes inside embedded JSON', t => {
  const box = sandbox(t);
  // Two edits within one embedded string surround an outer unicode escape.
  const escapedArgs = String.raw`{\"command\":\"token=example n\u006fte password=example\"}`;
  const input = `{"type":"response_item","payload":{"type":"function_call","call_id":"call-1","arguments":"${escapedArgs}"}}\n`;
  box.put('codex', 'rollout-embedded.jsonl', input);
  const result = box.run(['codex']);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  assert.match(result.stdout, /Present: tool start\n/);
  written(box, 'codex', [input.replaceAll('example', '[redacted]')]);
});

test('redacts free text and the human-supplied command without executing it', t => {
  const box = sandbox(t);
  const prefix = 'ghp_abcdefghijklm';
  const hash = '0123456789abcdef0123456789abcdef01234567';
  const pem = '-----BEGIN RSA PRIVATE KEY-----\nplaceholder\n-----END RSA PRIVATE KEY-----';
  const scratch = box.temp.replaceAll('\\', '/');
  const home = box.home.replaceAll('\\', '/');
  const drive = path.parse(box.home).root.replaceAll('\\', '/');
  const before = `Authorization: Bearer example; --password another; https://synthetic:demo@example.test; ${prefix}; ${hash}; ${pem}; ${scratch}/result; ${home}/example`;
  const after = `Authorization: Bearer [redacted]; --password [redacted]; https://[redacted]@example.test; [redacted]; [redacted]; [redacted private key]; ${drive}<SCRATCH>/result; ${drive}<HOME>/example`;
  box.put('codex', 'rollout-redaction.jsonl', `${JSON.stringify({ type: 'event_msg', payload: { type: 'agent_message', message: before } })}\n`);
  const command = `node -e "require('fs').writeFileSync('${scratch}/sentinel', 'unexpected')" -- api_key=example`;
  const result = box.run(['codex'], `CLOSED\n1.2.3\n${command}\n`);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  const folder = box.out();
  const facts = JSON.parse(fs.readFileSync(path.join(folder, 'provenance.json'), 'utf8'));
  assert.equal(facts.command, command.replace(scratch, `${drive}<SCRATCH>`).replace('api_key=example', 'api_key=[redacted]'));
  const [file] = facts.files;
  assert.deepEqual(file.substitutions, ['<SCRATCH>', '<HOME>', 'assistant::redact']);
  assert.equal(result.stdout, `${proposal('rollout-redaction.jsonl')}${questions}\n${file.fixture}: 1 lines, ${file.bytes} bytes, 0 bytes discarded; substitutions: <SCRATCH>, <HOME>, assistant::redact\nPresent: reply\nMissing: metadata, prompt, reasoning, tool start, tool OK, tool error, subagent, end\n`);
  assert.equal(fs.readFileSync(path.join(folder, file.fixture), 'utf8'), `${JSON.stringify({ type: 'event_msg', payload: { type: 'agent_message', message: after } })}\n`);
  assert.deepEqual(fs.readdirSync(box.temp), []);
});

function capturedRegression(box, provider, args, input, expected, present, missing) {
  const result = box.run([provider, ...args]);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  const { facts } = written(box, provider);
  const [file] = facts.files;
  assert.deepEqual({
    transcript: fs.readFileSync(path.join(box.out(provider), file.fixture), 'utf8'),
    present: facts.present,
    missing: facts.missing.filter(category => missing.includes(category)),
    summary: result.stdout.split('\n').filter(line => /^(Present|Missing):/.test(line)),
    source: fs.readFileSync(input.file, 'utf8'),
  }, {
    transcript: expected,
    present,
    missing,
    summary: [`Present: ${present.join(', ') || 'none'}`, `Missing: ${['metadata', 'prompt', 'reply', 'reasoning', 'tool start', 'tool OK', 'tool error', 'subagent', 'end'].filter(category => !present.includes(category)).join(', ') || 'none'}`],
    source: input.raw,
  });
}

test('Codex argv keeps next-token redaction state across adjacent command elements', t => {
  const box = sandbox(t);
  const raw = String.raw`{"type":"response_item","payload":{"type":"function_call","call_id":"call-1","arguments":"{\"command\":[\"curl\", \"-u\",\"demo:placeholder\", \"https:\/\/example.test\"], \"note\":\"\u0061\"}"}}` + '\r\n';
  const file = box.put('codex', 'rollout-argv.jsonl', raw);
  capturedRegression(box, 'codex', [], { file, raw }, raw.replace('demo:placeholder', '[redacted]'), ['tool start'], ['tool OK', 'tool error']);
});

test('Codex exit metadata in encoded output takes precedence over display text', t => {
  const box = sandbox(t);
  const raw = String.raw`{"type":"response_item","payload":{"type":"function_call_output","call_id":"call-1","output":"{\"output\":\"failed\",\"metadata\":{\"exit_code\":7}}"}}` + '\n';
  const file = box.put('codex', 'rollout-exit.jsonl', raw);
  capturedRegression(box, 'codex', [], { file, raw }, raw, ['tool error'], ['tool OK']);
});

for (const [kind, conversation, record, present] of [
  ['creation', 'parent', { step_index: 1, source: 'MODEL', type: 'GENERIC', status: 'DONE', content: 'Created the following subagent:\n{"conversationId":"fedcba98-7654-4321-8765-0123456789ab"}\n' }, ['subagent']],
  ['child', 'child', { step_index: 0, source: 'SYSTEM', type: 'SYSTEM_MESSAGE', status: 'DONE', content: '<SYSTEM_MESSAGE>\n[Message] sender=01234567-89ab-4cde-8123-456789abcdef content=Check the example\n</SYSTEM_MESSAGE>' }, ['metadata', 'subagent']],
]) {
  test(`AgY preserves ${kind} lineage bytes and reports subagent`, t => {
    const box = sandbox(t);
    const raw = JSON.stringify(record) + '\n';
    const file = box.put('agy', `${conversation}/.system_generated/logs/transcript.jsonl`, raw);
    capturedRegression(box, 'agy', [], { file, raw }, raw, present, ['tool OK']);
  });
}

test('Codex masks personal prompt blocks without masking or counting injected context', t => {
  const box = sandbox(t);
  const raw = String.raw`{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>\nexample\n</environment_context>"},{"type":"input_text","text":"personal example"}]}}` + '\n';
  const file = box.put('codex', 'rollout-injected.jsonl', raw);
  capturedRegression(box, 'codex', ['--mask-prompt', '1'], { file, raw }, raw.replace('personal example', '<PROMPT>'), [], ['prompt']);
});

test('Pi sessions from the gentle-agents root report subagent with unchanged bytes', t => {
  const box = sandbox(t);
  const raw = '{"type":"session","id":"child-1"}\n';
  const dir = path.join(box.home, '.gentle-shell/agent/gentle-agents/sessions/workspace');
  const file = path.join(dir, 'session.jsonl');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(file, raw);
  capturedRegression(box, 'pi', [], { file, raw }, raw, ['metadata', 'subagent'], ['prompt']);
});

test('provider allowlists select the AgY transcript, both Pi roots and Claude subagents', t => {
  const box = sandbox(t);
  box.put('agy', 'conversation/.system_generated/logs/transcript.jsonl', '{"step_index":0,"type":"USER_INPUT","source":"USER_EXPLICIT","content":"hi"}\n');
  box.put('agy', 'conversation/arbitrary.jsonl', 'not a transcript');
  const pi = box.put('pi', 'workspace/session.jsonl', '{"type":"session","cwd":"C:\\\\src\\\\project"}\n');
  const gentle = pi.replace(`${path.sep}sessions${path.sep}`, `${path.sep}gentle-agents${path.sep}sessions${path.sep}`);
  fs.mkdirSync(path.dirname(gentle), { recursive: true });
  fs.writeFileSync(gentle, '{"type":"session","cwd":"/c/src/project","path":"C:/src/project/example"}\n');
  const claude = box.put('claude', 'workspace/session/subagents/agent-child.jsonl', '{"type":"assistant","sessionId":"session-a","message":{"content":[{"type":"text","text":"reply"}]}}\n');
  for (const [provider, args, expected] of [
    ['agy', [], undefined],
    ['pi', ['--file', pi, '--file', gentle], ['{"type":"session","cwd":"C:\\\\<PROJECT>"}\n', '{"type":"session","cwd":"/c/<PROJECT>","path":"C:/<PROJECT>/example"}\n']],
    ['claude', ['--file', claude, '--mask-reply', '1'], ['{"type":"assistant","sessionId":"session-a","message":{"content":[{"type":"text","text":"<REPLY>"}]}}\n']],
  ]) {
    const result = box.run([provider, ...args]);
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stderr, '');
    written(box, provider, expected);
  }
});

test('trims only whole trailing lines, caps files and enforces cumulative byte budget', t => {
  const box = sandbox(t);
  const large = `{"text":"${'a '.repeat(700)}"}\n`;
  const capped = `${row.repeat(400)}{"tail":true}`;
  const files = [box.put('codex', 'rollout-a.jsonl', capped), box.put('codex', 'rollout-b.jsonl', large.repeat(300)), box.put('codex', 'rollout-c.jsonl', row)];
  const args = files.flatMap(file => ['--file', file]);
  rejected(box, ['codex', ...args, '--file', files[0]], 'Select at most three distinct files.');
  const result = box.run(['codex', ...args]);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  const { facts, values } = written(box, 'codex');
  assert.equal(facts.files.length, 3);
  assert.equal(values[0], row.replace('/synthetic/project', '/<PROJECT>').repeat(400));
  assert.equal(facts.files[0].discardedBytes, Buffer.byteLength('{"tail":true}'));
  assert.ok(facts.files[1].lines > 0 && facts.files[1].lines < 300);
  assert.equal(values[1], large.repeat(facts.files[1].lines));
  assert.equal(facts.files[1].discardedBytes, Buffer.byteLength(large) * (300 - facts.files[1].lines));
  assert.equal(values[2], row.replace('/synthetic/project', '/<PROJECT>'));
  assert.ok(fs.readdirSync(box.out()).reduce((sum, name) => sum + fs.statSync(path.join(box.out(), name)).size, 0) <= 256 * 1024);
});

test('rejects malformed JSON, non-transcripts, traversal and hardlinks without writes', t => {
  const box = sandbox(t);
  const bad = box.put('codex', 'rollout-bad.jsonl', `${row}{bad}\n`);
  const other = box.put('codex', 'not-a-session.jsonl', row);
  const outside = path.join(box.temp, 'rollout-outside.jsonl');
  fs.writeFileSync(outside, row);
  const link = path.join(path.dirname(bad), 'rollout-hardlink.jsonl');
  fs.linkSync(outside, link);
  for (const file of [other, outside, link, `${path.dirname(bad)}/../sessions/rollout-bad.jsonl`]) {
    rejected(box, ['codex', '--file', file], 'Not an allowed regular transcript.');
  }
  rejected(box, ['codex', '--file', bad], 'Transcript 1 has invalid JSON at line 2.', metadata, proposal('rollout-bad.jsonl') + questions);
  assert.equal(fs.readFileSync(outside, 'utf8'), row);
  assert.equal(fs.readFileSync(bad, 'utf8'), `${row}{bad}\n`);
});

test('empty, unfit and unmatched mask inputs are rejected before any output', t => {
  const box = sandbox(t);
  const empty = box.put('codex', 'rollout-empty.jsonl', '\n');
  const unfit = box.put('codex', 'rollout-unfit.jsonl', `{"text":"${'x '.repeat(150_000)}"}\n`);
  const masked = box.put('codex', 'rollout-masked.jsonl', row);
  rejected(box, ['codex', '--file', empty], 'Transcript 1 has no complete JSON records within the read limit.', metadata, proposal('rollout-empty.jsonl') + questions);
  rejected(box, ['codex', '--file', unfit], 'No complete capture fits the provider byte budget.', metadata, proposal('rollout-unfit.jsonl') + questions);
  rejected(box, ['codex', '--file', masked, '--mask-reply', '1'], 'A mask did not identify a recognized nonempty prompt or reply.', metadata, proposal('rollout-masked.jsonl') + questions);
});

test('rejects source junctions and destination junctions or existing output without touching them', t => {
  const box = sandbox(t);
  const good = box.put('codex', 'rollout-good.jsonl', row);
  const source = path.join(path.dirname(good), 'redirect');
  fs.writeFileSync(path.join(box.temp, 'rollout-other.jsonl'), row);
  fs.symlinkSync(box.temp, source, 'junction');
  rejected(box, ['codex', '--file', path.join(source, 'rollout-other.jsonl')], 'Not an allowed regular transcript.');
  const parent = path.dirname(box.out());
  fs.symlinkSync(box.temp, parent, 'junction');
  const refused = { status: 1, stdout: '', stderr: 'Capture refused: Unsafe or nonempty fixture destination.\n' };
  assert.deepEqual(box.run(['codex', '--file', good]), refused);
  assert.deepEqual(fs.readdirSync(box.temp), ['rollout-other.jsonl']);
  fs.unlinkSync(parent);
  fs.mkdirSync(box.out(), { recursive: true });
  fs.writeFileSync(path.join(box.out(), 'existing.jsonl'), 'sentinel');
  assert.deepEqual(box.run(['codex', '--file', good]), refused);
  assert.deepEqual(fs.readdirSync(box.out()), ['existing.jsonl']);
  assert.equal(fs.readFileSync(path.join(box.out(), 'existing.jsonl'), 'utf8'), 'sentinel');
});
