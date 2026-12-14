import test from 'node:test';
import assert from 'node:assert/strict';
import { runBenchmark, summarize, compareFidelity } from './universal-conversation-bench.mjs';

test('synthetic protocol fixture benchmark reports cold and reused cohorts honestly', async () => {
  const result = await runBenchmark({ iterations: 2 });
  assert.equal(result.source, 'local synthetic protocol fixtures');
  assert.equal(result.realProviderEvidence, false);
  assert.deepEqual(result.cohorts.map(x => x.name), ['cold', 'reused']);
  for (const cohort of result.cohorts) {
    assert.equal(cohort.samples.length, 2);
    assert.ok(cohort.samples.every(x => Number.isFinite(x.elapsedMs) && x.elapsedMs >= 0));
    assert.ok(cohort.samples.every(x => Number.isFinite(x.harnessRssDeltaBytes)));
    assert.ok(cohort.samples.every(x => Number.isFinite(x.inputBytes) && x.inputBytes > 0));
  }
  assert.equal(result.cohorts[1].samples.every(x => x.fidelity === 'exact'), true);
});

test('summary distinguishes measured fields from absent token and RSS deltas', () => {
  const summary = summarize([{ elapsedMs: 4, harnessRssDeltaBytes: 100, inputBytes: 5, outputBytes: 5, fidelity: 'exact', fixtureTokens: null }]);
  assert.equal(summary.elapsedMs.p50, 4);
  assert.equal(summary.harnessRssDeltaBytes.p50, 100);
  assert.equal(summary.fixtureReportedTokens, 'not observable from this fixture');
});

test('fidelity comparison does not claim unsupported semantic equivalence', () => {
  assert.equal(compareFidelity('literal response', 'literal response'), 'exact');
  assert.equal(compareFidelity('literal response', 'different'), 'different');
  assert.equal(compareFidelity(null, 'literal response'), 'not observable');
});
