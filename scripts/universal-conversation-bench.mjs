import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const fixture = resolve(root, 'src-tauri/src/aether/pilots/codex.cjs');

function percentile(values, p) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.max(0, Math.ceil(p * sorted.length) - 1)];
}

export function compareFidelity(expected, actual) {
  if (expected == null || actual == null) return 'not observable';
  return expected === actual ? 'exact' : 'different';
}

export function summarize(samples) {
  const distribution = key => ({ p50: percentile(samples.map(x => x[key]), .5), p95: percentile(samples.map(x => x[key]), .95) });
  return {
    elapsedMs: distribution('elapsedMs'),
    harnessRssDeltaBytes: distribution('harnessRssDeltaBytes'),
    inputBytes: distribution('inputBytes'),
    outputBytes: distribution('outputBytes'),
    fixtureReportedTokens: samples.every(x => x.fixtureTokens === null) ? 'not observable from this fixture' : 'synthetic fixture values only',
    fidelity: samples.map(x => x.fidelity)
  };
}

function peer() {
  const child = spawn(process.execPath, [fixture], { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true });
  const lines = createInterface({ input: child.stdout });
  const replies = lines[Symbol.asyncIterator]();
  const timer = setTimeout(() => child.kill(), 30_000);
  child.once('close', () => clearTimeout(timer));
  async function next() {
    const { value, done } = await replies.next();
    if (done) throw new Error('Synthetic peer closed before completing its reply');
    return JSON.parse(value);
  }
  let id = 0;
  function send(message) { child.stdin.write(`${JSON.stringify(message)}\n`); }
  async function rpc(method, params) {
    const requestId = ++id;
    send({ id: requestId, method, params });
    for (;;) {
      const message = await next();
      if (message.id === requestId && message.error) throw new Error('Synthetic peer rejected request');
      if (message.id === requestId && message.result) return message.result;
    }
  }
  async function start() {
    await rpc('initialize', {});
    send({ method: 'initialized' });
    return rpc('thread/start', { sandbox: 'read-only', approvalPolicy: 'never' });
  }
  async function turn(threadId) {
    const input = 'synthetic benchmark turn';
    const start = performance.now();
    const request = await rpc('turn/start', { threadId, input: [{ type: 'text', text: input }], sandboxPolicy: { type: 'readOnly' }, approvalPolicy: 'never' });
    let text = '', tokens = null;
    for (;;) {
      const message = await next();
      const p = message.params ?? {};
      if (message.method === 'item/commandExecution/requestApproval') {
        send({ id: message.id, result: { decision: 'decline' } });
      } else if (message.method === 'item/agentMessage/delta' && p.threadId === threadId && p.turnId === request.turn.id) text += p.delta;
      else if (message.method === 'thread/tokenUsage/updated' && p.threadId === threadId && p.turnId === request.turn.id) tokens = p.tokenUsage.total;
      else if (message.method === 'turn/completed' && p.threadId === threadId && p.turn?.id === request.turn.id) break;
    }
    return { elapsedMs: performance.now() - start, inputBytes: Buffer.byteLength(input), outputBytes: Buffer.byteLength(text), text, tokens };
  }
  return { child, start, turn };
}

async function sample(existing, thread) {
  const before = process.memoryUsage.rss();
  const totalStart = performance.now();
  const p = existing ?? peer();
  try {
    const active = thread ?? (await p.start()).thread;
    const outcome = await p.turn(active.id);
    const after = process.memoryUsage.rss();
    return { ...outcome, elapsedMs: performance.now() - totalStart, harnessRssDeltaBytes: after - before,
      fixtureTokens: outcome.tokens ? outcome.tokens.inputTokens + outcome.tokens.outputTokens : null,
      fidelity: compareFidelity('ok', outcome.text), _peer: p };
  } catch (error) {
    p.child.kill();
    throw error;
  }
}

export async function runBenchmark({ iterations = 10 } = {}) {
  if (!Number.isInteger(iterations) || iterations < 1 || iterations > 100) throw new RangeError('iterations must be an integer from 1 to 100');
  const cold = [];
  for (let i = 0; i < iterations; i++) {
    const row = await sample(); row._peer.child.kill(); delete row._peer; cold.push(row);
  }
  const warmPeer = peer();
  try {
    const { thread } = await warmPeer.start();
    const reused = [];
    for (let i = 0; i < iterations; i++) { const row = await sample(warmPeer, thread); delete row._peer; reused.push(row); }
    return { source: 'local synthetic protocol fixtures', fixture: 'Codex App Server-shaped local responder; no provider executable launched', realProviderEvidence: false,
      rssScope: 'benchmark Node parent process only; not child or provider RSS', iterations,
      cohorts: [{ name: 'cold', samples: cold, summary: summarize(cold) }, { name: 'reused', samples: reused, summary: summarize(reused) }] };
  } finally { warmPeer.child.kill(); }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const result = await runBenchmark();
  console.log(JSON.stringify(result, null, 2));
}
