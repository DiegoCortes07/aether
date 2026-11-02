import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';

async function run(input, url) {
  const child = spawn(process.execPath, ['scripts/claude-statusline.mjs'], {
    env: { ...process.env, AGENT_RADAR_URL: url }, stdio: ['pipe', 'pipe', 'pipe'], timeout: 2500,
  });
  let stdout = '', stderr = '';
  child.stdout.on('data', c => { stdout += c; });
  child.stderr.on('data', c => { stderr += c; });
  const done = new Promise((resolve, reject) => {
    child.on('error', reject);
    child.on('exit', code => resolve({ code, stdout, stderr }));
  });
  child.stdin.end(input);
  return done;
}

async function collector(fn) {
  const bodies = [];
  let acknowledged = false;
  const server = createServer(async (req, res) => {
    let body = '';
    for await (const chunk of req) body += chunk;
    bodies.push({ path: req.url, body });
    setTimeout(() => { acknowledged = true; res.end(); }, 350);
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    await fn(`http://127.0.0.1:${server.address().port}`, bodies, () => acknowledged);
  } finally {
    await new Promise(resolve => server.close(resolve));
  }
}

test('waits for acknowledgement and preserves both-window display and raw forwarding', { timeout: 5000 }, async () => {
  await collector(async (url, bodies, acknowledged) => {
    const input = '{"rate_limits":{"five_hour":{"used_percentage":37.5},"seven_day":{"used_percentage":12}}}';
    assert.deepEqual(await run(input, url), { code: 0, stdout: '5h 38% · wk 12%', stderr: '' });
    assert.deepEqual(bodies, [{ path: '/usage/claude', body: input }]);
    assert.equal(acknowledged(), true, 'bridge exited before collector acknowledged');
  });
});

test('absent limits still forwards a connection observation without inventing quota', { timeout: 5000 }, async () => {
  await collector(async (url, bodies) => {
    assert.deepEqual(await run('{"session_id":"synthetic"}', url), { code: 0, stdout: '', stderr: '' });
    assert.deepEqual(bodies, [{ path: '/usage/claude', body: '{"session_id":"synthetic"}' }]);
  });
});

test('offline collector remains quiet and preserves a single-window display', { timeout: 5000 }, async () => {
  assert.deepEqual(await run('{"rate_limits":{"seven_day":{"used_percentage":0}}}', 'http://127.0.0.1:0'),
    { code: 0, stdout: 'wk 0%', stderr: '' });
});

test('a collector that never acknowledges is bounded by the request deadline', { timeout: 5000 }, async () => {
  const server = createServer(req => req.resume());
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    assert.deepEqual(await run('{"rate_limits":{"five_hour":{"used_percentage":5}}}',
      `http://127.0.0.1:${server.address().port}`), { code: 0, stdout: '5h 5%', stderr: '' });
  } finally {
    await new Promise(resolve => server.close(resolve));
  }
});

test('malformed input never breaks the status line', { timeout: 5000 }, async () => {
  assert.deepEqual(await run('{nope', 'http://127.0.0.1:0'), { code: 0, stdout: '', stderr: '' });
});
