import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { compare, coverageOf, detailOf, durationOf, parseInput, report } from './aether-compare.mjs';

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), 'aether-compare.mjs');
const Q = 'What did the agent in mission 12 change?';

const entries = (records) => records.map((value, i) => ({ value, at: `test:${i + 1}` }));
const record = (fields) => ({ question: Q, model: 'claude-opus-5-5', answer: 'It edited files.', ...fields });

test('pairs both conditions of one question and model, ignoring case and whitespace in the question', () => {
  const result = compare(entries([
    record({ condition: 'aether', answer: 'It changed `src/main.rs` and `docs/a.md`.', durationMs: 4000, source: 'with.jsonl' }),
    record({ condition: 'baseline', question: '  what did the agent   in mission 12 change? ', durationMs: 9000 }),
  ]));
  assert.equal(result.issues.length, 0);
  assert.equal(result.pairs.length, 1);
  const [pair] = result.pairs;
  assert.equal(pair.model, 'claude-opus-5-5');
  assert.equal(pair.aether.source, 'with.jsonl');
  assert.equal(pair.aether.durationMs, 4000);
  assert.equal(pair.baseline.durationMs, 9000);
  assert.equal(pair.delta.durationMs, -5000);
  assert.equal(pair.aether.detail.fileRefs, 2);
  assert.equal(pair.delta.fileRefs, 2);
});

test('the same question with two models makes two pairs, never one across models', () => {
  const result = compare(entries([
    record({ condition: 'aether' }), record({ condition: 'baseline' }),
    record({ condition: 'aether', model: 'gpt-6' }), record({ condition: 'baseline', model: 'gpt-6' }),
  ]));
  assert.deepEqual(result.pairs.map((p) => p.model).sort(), ['claude-opus-5-5', 'gpt-6']);
  assert.equal(result.issues.length, 0);
});

test('a key with a missing condition or a repeated one is listed as not compared', () => {
  const result = compare(entries([
    record({ condition: 'aether', question: 'Only with Aether?' }),
    record({ condition: 'baseline' }), record({ condition: 'baseline' }), record({ condition: 'aether' }),
  ]));
  assert.equal(result.pairs.length, 0);
  assert.deepEqual(result.issues, [
    { at: 'test:1', problem: '"Only with Aether?" (claude-opus-5-5): no baseline answer' },
    { at: 'test:2, test:3', problem: `"${Q}" (claude-opus-5-5): 2 baseline answers, expected one` },
  ]);
  assert.equal(result.summary.pairs, 0);
});

test('invalid records are reported with where they came from and are not paired', () => {
  const result = compare(entries([
    record({ condition: 'with' }),
    { question: Q, condition: 'aether', answer: 'x' },
    record({ condition: 'aether', expected: 'not a list' }),
    record({ condition: 'aether', score: '9' }),
    'text',
  ]));
  assert.equal(result.pairs.length, 0);
  assert.deepEqual(result.issues.map((i) => `${i.at} ${i.problem}`), [
    'test:1 condition must be "aether" or "baseline", not "with"',
    'test:2 missing model',
    'test:3 expected must be a list of strings',
    'test:4 score must be a number',
    'test:5 not an object',
  ]);
});

test('time comes from durationMs, else from startedAt and endedAt, else it is not measured', () => {
  assert.equal(durationOf({ durationMs: 1500 }), 1500);
  assert.equal(durationOf({ durationMs: 0, startedAt: '2026-11-28T10:00:00Z', endedAt: '2026-11-28T10:00:05Z' }), 0);
  assert.equal(durationOf({ startedAt: '2026-11-28T10:00:00Z', endedAt: '2026-11-28T10:00:12.5Z' }), 12500);
  assert.equal(durationOf({ startedAt: '2026-11-28T10:00:10Z', endedAt: '2026-11-28T10:00:00Z' }), null);
  assert.equal(durationOf({ durationMs: -3 }), null);
  assert.equal(durationOf({ startedAt: 'yesterday', endedAt: 'today' }), null);
  assert.equal(durationOf({}), null);
});

test('detail counts words, lines, lists, headings, code and distinct file references', () => {
  const answer = [
    '## What changed',
    '- Edited `src-tauri/src/aether/direct.rs`',
    '- Added a test in direct.rs',
    '1. Ran `cargo test`',
    '```rust',
    'let x = `y`;',
    '```',
    '',
  ].join('\r\n');
  assert.deepEqual(detailOf(answer), {
    chars: answer.replace(/\r\n/g, '\n').length,
    words: 22,
    lines: 7,
    listItems: 3,
    headings: 1,
    codeBlocks: 1,
    inlineCode: 2,
    fileRefs: 2,
  });
});

test('coverage is the share of expected points mentioned, and is not evaluated without them', () => {
  assert.deepEqual(coverageOf('It changed Direct.rs and ran the tests.', ['direct.rs', 'tests', 'commit']),
    { ratio: 2 / 3, hit: 2, of: 3, missing: ['commit'] });
  assert.equal(coverageOf('anything', []), null);
});

test('expected points from either side apply to both answers of the pair', () => {
  const [pair] = compare(entries([
    record({ condition: 'aether', answer: 'Changed direct.rs; tests pass.', expected: ['direct.rs'] }),
    record({ condition: 'baseline', answer: 'Some files changed.', expected: ['tests'] }),
  ])).pairs;
  assert.deepEqual(pair.expected, ['direct.rs', 'tests']);
  assert.equal(pair.aether.coverage.ratio, 1);
  assert.equal(pair.baseline.coverage.ratio, 0);
  assert.equal(pair.delta.coverage, 1);
});

test('the summary averages each side and counts wins only over pairs where both sides have the value', () => {
  const { summary } = compare(entries([
    record({ question: 'q1', condition: 'aether', durationMs: 2000, answer: 'one two three', score: 8 }),
    record({ question: 'q1', condition: 'baseline', durationMs: 6000, answer: 'one', score: 5 }),
    record({ question: 'q2', condition: 'aether', durationMs: 5000, answer: 'one' }),
    record({ question: 'q2', condition: 'baseline', durationMs: 3000, answer: 'one' }),
    record({ question: 'q3', condition: 'aether', answer: 'a b' }),
    record({ question: 'q3', condition: 'baseline', durationMs: 1000, answer: 'a b c d' }),
  ]));
  assert.equal(summary.pairs, 3);
  assert.deepEqual(summary.durationMs, {
    pairs: 2,
    aether: { mean: 3500, median: 3500 },
    baseline: { mean: 4500, median: 4500 },
    wins: { aether: 1, baseline: 1, tie: 0 },
  });
  assert.deepEqual(summary.words.wins, { aether: 1, baseline: 1, tie: 1 });
  assert.equal(summary.score.pairs, 1);
  assert.deepEqual(summary.score.wins, { aether: 1, baseline: 0, tie: 0 });
  assert.equal(summary.coverage.pairs, 0);
});

test('input is a JSON array or JSON Lines, and unreadable lines are reported', () => {
  const array = parseInput(JSON.stringify([record({ condition: 'aether' })]), 'a.json');
  assert.deepEqual(array.records.map((r) => r.at), ['a.json[0]']);
  const lines = parseInput(`${JSON.stringify(record({ condition: 'aether' }))}\r\n\r\n{oops\n`, 'b.jsonl');
  assert.deepEqual(lines.records.map((r) => r.at), ['b.jsonl:1']);
  assert.equal(lines.issues.length, 1);
  assert.equal(lines.issues[0].at, 'b.jsonl:3');
  assert.match(lines.issues[0].problem, /^invalid JSON/);
  assert.equal(parseInput('[oops', 'c.json').issues[0].at, 'c.json');
  assert.deepEqual(parseInput('  \n', 'd.jsonl'), { records: [], issues: [] });
});

test('the text report shows each answer, the comparison and the summary, and says what was not measured', () => {
  const text = report(compare(entries([
    record({ condition: 'aether', durationMs: 4200, answer: 'Changed a.rs', expected: ['a.rs', 'tests'], source: 's1' }),
    record({ condition: 'baseline', answer: 'Changed things' }),
    record({ question: 'lonely', condition: 'aether' }),
  ])));
  assert.match(text, new RegExp(`^## ${Q.replace(/\?/g, '\\?')}\nmodel: claude-opus-5-5\n`));
  assert.match(text, /  aether   time 4\.2 s · 2 words, 1 lines, .*, 1 file refs · coverage 50% \(1\/2\) · source s1\n           missing: tests\n/);
  assert.match(text, /  baseline time not measured · .* coverage 0% \(0\/2\)\n/);
  assert.match(text, /aether vs baseline: time n\/a, words 0, file refs \+1, coverage \+50 pts\n/);
  assert.match(text, /time: no pair has both values\n/);
  assert.match(text, /# Not compared \(1\)\n- test:3: "lonely" \(claude-opus-5-5\): no baseline answer\n$/);
});

function run(args) {
  return spawnSync(process.execPath, [SCRIPT, ...args], { encoding: 'utf8' });
}

test('the command reads files, prints the report or JSON, and fails with usage or an unreadable file', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-compare-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const withAether = path.join(dir, 'with.jsonl');
  const without = path.join(dir, 'without.json');
  fs.writeFileSync(withAether, JSON.stringify(record({ condition: 'aether', durationMs: 1000 })) + '\n{bad\n');
  fs.writeFileSync(without, JSON.stringify([record({ condition: 'baseline', durationMs: 3000 })]));

  const text = run([withAether, without]);
  assert.equal(text.status, 0);
  assert.equal(text.stderr, '');
  assert.match(text.stdout, /pairs compared: 1\n/);
  assert.match(text.stdout, /- with\.jsonl:2: invalid JSON/);

  const json = run([withAether, without, '--json']);
  assert.equal(json.status, 0);
  const parsed = JSON.parse(json.stdout);
  assert.equal(parsed.pairs.length, 1);
  assert.equal(parsed.pairs[0].delta.durationMs, -2000);
  assert.equal(parsed.issues[0].at, 'with.jsonl:2');

  const usage = run([]);
  assert.equal(usage.status, 2);
  assert.equal(usage.stdout, '');
  assert.match(usage.stderr, /^usage: node scripts\/aether-compare\.mjs/);

  const missing = run([path.join(dir, 'nope.jsonl')]);
  assert.equal(missing.status, 2);
  assert.equal(missing.stdout, '');
  assert.equal(missing.stderr, `cannot read ${path.join(dir, 'nope.jsonl')}: ENOENT\n`);
});

test('the command pairs across files, reports unmeasured time and lists duplicate keys without failing', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-compare-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const withAether = path.join(dir, 'with.jsonl');
  const without = path.join(dir, 'without.jsonl');
  const extra = path.join(dir, 'extra.jsonl');
  const line = (fields) => JSON.stringify({ model: 'm1', ...fields }) + '\n';
  fs.writeFileSync(withAether, line({ question: 'What changed?', condition: 'aether', answer: 'It edited src/main.rs.' })
    + line({ question: 'Duplicated?', condition: 'aether', answer: 'one' })
    + line({ question: 'Duplicated?', condition: 'aether', answer: 'two' }));
  fs.writeFileSync(without, line({ question: '  what CHANGED? ', condition: 'baseline', answer: 'Things.' }));
  fs.writeFileSync(extra, line({ question: 'Duplicated?', condition: 'baseline', answer: 'base' }));

  const out = run([withAether, without, extra]);
  assert.equal(out.status, 0);
  assert.equal(out.stderr, '');
  assert.match(out.stdout, /pairs compared: 1\n/);
  assert.match(out.stdout, /  aether {3}time not measured · /);
  assert.match(out.stdout, /  baseline time not measured · /);
  assert.match(out.stdout, /# Not compared \(1\)\n- with\.jsonl:2, with\.jsonl:3: "Duplicated\?" \(m1\): 2 aether answers, expected one\n$/);
});
