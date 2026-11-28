import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const script = path.resolve('scripts/compare-responses.mjs');
function run(data) {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'aether-comparison-'));
  try {
    const file = path.join(dir, 'input.json');
    writeFileSync(file, JSON.stringify(data));
    return spawnSync(process.execPath, [script, file], { encoding: 'utf8' });
  } finally { rmSync(dir, { recursive: true, force: true }); }
}
const sample = { questions: [
  { question: 'What happened?', withAether: { response: 'one two three', durationMs: 1200 }, withoutAether: { response: 'one two', durationMs: 800 } },
  { question: 'Equal?', withAether: { response: 'same words', durationMs: 500 }, withoutAether: { response: 'other words', durationMs: 500 } },
] };
test('reports word-count detail, timing, ties, and summary for each question', () => {
  const result = run(sample);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /What happened\?/);
  assert.match(result.stdout, /With Aether: 3 words, 1200 ms/);
  assert.match(result.stdout, /Without Aether: 2 words, 800 ms/);
  assert.match(result.stdout, /More detail \(word count\): With Aether/);
  assert.match(result.stdout, /Faster: Without Aether/);
  assert.match(result.stdout, /More detail \(word count\): Tie/);
  assert.match(result.stdout, /Faster: Tie/);
  assert.match(result.stdout, /Summary[\s\S]*2 questions/);
});
test('rejects missing or invalid captured data without a report', () => {
  for (const input of [{ questions: [] }, { questions: [{ ...sample.questions[0], withAether: { response: '', durationMs: -1 } }] }]) {
    const result = run(input);
    assert.notEqual(result.status, 0);
    assert.equal(result.stdout, '');
    assert.match(result.stderr, /Error:/);
  }
});
