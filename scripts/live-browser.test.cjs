'use strict';

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const http = require('node:http');
const net = require('node:net');
const { once, EventEmitter } = require('node:events');
const { test } = require('node:test');
const { allowed, fence, session } = require('./live-browser.cjs');

async function listening(t, serve) {
  const server = http.createServer(serve).listen(0, '127.0.0.1');
  t.after(() => server.close());
  await once(server, 'listening');
  return `http://127.0.0.1:${server.address().port}`;
}

async function request(proxy, target, method = 'GET') {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: '127.0.0.1', port: proxy.address().port, path: target, method, agent: false });
    req.on('error', reject);
    req.on('response', response => {
      response.resume();
      resolve(response.statusCode);
    });
    req.end();
  });
}

test('only HTTP with the exact approved host and port is allowed', () => {
  const origin = 'http://localhost:4123';
  assert.equal(allowed(origin, origin + '/page?q=yes'), true);
  for (const url of ['http://127.0.0.1:4123', 'http://localhost:4124', 'https://localhost:4123',
    'http://user@localhost:4123', 'http://localhost:4123.evil.invalid', 'file:///page']) {
    assert.equal(allowed(origin, url), false, url);
  }
});

test('the embedded subprocess reports unavailable instead of loading a relative project package', async () => {
  const body = fs.readFileSync(require.resolve('./live-browser.cjs'), 'utf8');
  const node = spawn(process.execPath, ['--no-global-search-paths', '--input-type=commonjs', '-e', body], {
    env: {},
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  let stdout = '';
  let stderr = '';
  node.stdout.on('data', chunk => { stdout += chunk; });
  node.stderr.on('data', chunk => { stderr += chunk; });
  node.stdin.end('{"module":"./node_modules/playwright","url":"http://127.0.0.1:8/"}\n');
  assert.deepEqual(await once(node, 'close'), [0, null]);
  assert.equal(stderr, '');
  assert.equal(stdout, 'unavailable\n');
});

test('the embedded loader accepts the OS canonical spelling of a trusted local package', async t => {
  const path = require('node:path');
  const dir = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'live-loader-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name: 'playwright-core' }));
  // A recognized diagnostic proves index.js ran. No browser or server is needed.
  fs.writeFileSync(path.join(dir, 'index.js'), "throw new Error('text_missing')");
  const body = fs.readFileSync(require.resolve('./live-browser.cjs'), 'utf8');
  const child = spawn(process.execPath, ['--no-global-search-paths', '--input-type=commonjs', '-e', body]);
  let output = '';
  child.stdout.on('data', chunk => { output += chunk; });
  child.stdin.end(JSON.stringify({ module: path.toNamespacedPath(dir), url: 'http://127.0.0.1:8/' }) + '\n');
  assert.deepEqual(await once(child, 'close'), [0, null]);
  assert.equal(output, 'text_missing\n');
});

test('the proxy allows same-origin HTTP and blocks cross-origin redirects, tunnels, and WebSockets', async t => {
  let seen = 0;
  let blocked = 0;
  const approved = await listening(t, (req, res) => {
    if (req.url === '/unapproved') seen++;
    if (req.url === '/escape') res.writeHead(302, { location: other + '/unapproved' });
    if (req.url === '/same') res.writeHead(302, { location: '/landing' });
    res.end();
  });
  const other = approved.replace('127.0.0.1', 'localhost');
  const proxy = await fence(new URL(approved), () => blocked++);
  t.after(() => { if (proxy.listening) proxy.close(); });
  assert.equal(await request(proxy, approved + '/landing'), 200);
  assert.equal(await request(proxy, approved + '/same'), 302);
  assert.equal(await request(proxy, approved + '/escape'), 403);
  assert.equal(await request(proxy, other + '/unapproved'), 403);
  for (const raw of [
    'CONNECT ' + new URL(other).host + ' HTTP/1.1\r\nHost: ' + new URL(other).host + '\r\n\r\n',
    'GET ' + approved + '/ws HTTP/1.1\r\nConnection: upgrade\r\nUpgrade: websocket\r\n\r\n',
  ]) {
    const socket = net.createConnection({ host: '127.0.0.1', port: proxy.address().port });
    await once(socket, 'connect');
    socket.write(raw);
    let response = '';
    socket.on('data', chunk => { response += chunk; });
    await once(socket, 'close');
    assert.equal(response, '');
  }
  assert.equal(seen, 0);
  assert.equal(blocked, 2);
  await new Promise(resolve => proxy.close(resolve));
  const localhost = new URL(other);
  const aliasProxy = await fence(localhost, () => {});
  t.after(() => aliasProxy.close());
  assert.equal(await request(aliasProxy, localhost.href), 200);
});

function mock() {
  const observed = [];
  const page = Object.assign(new EventEmitter(), {
    url: () => 'http://localhost:4123/',
    isClosed: () => false,
    goto: async url => { observed.push(url); return { status: () => 200, ok: () => true }; },
    screenshot: async () => Buffer.from('PNG fixture'),
    getByText: (literal, options) => ({
      click: async () => observed.push(['text', literal, options.exact]),
    }),
    locator: css => ({
      click: async () => observed.push(['click', css]),
      fill: async text => observed.push(['fill', css, text]),
      isVisible: async () => true,
      innerText: async () => 'Rendered greeting',
    }),
  });
  const ctx = Object.assign(new EventEmitter(), {
    route: async (_, callback) => { ctx.http = callback; },
    routeWebSocket: async (_, callback) => { ctx.ws = callback; },
    newPage: async () => page,
  });
  const browser = Object.assign(new EventEmitter(), {
    newContext: async options => { observed.push(options); return ctx; },
    close: async () => {},
  });
  return { page, ctx, observed, chromium: {
    executablePath: () => process.execPath,
    launch: async options => { observed.push(options); return browser; },
  } };
}

test('stable Chrome is selected once only if the Playwright Chromium executable is absent', async t => {
  const m = mock();
  m.chromium.executablePath = () => process.execPath + '.absent-headed-fixture';
  const run = await session(m.chromium, 'http://localhost:4123/');
  t.after(() => run.close());
  assert.equal(m.observed[0].channel, 'chrome');
  assert.equal(m.observed[0].chromiumSandbox, true);
  assert.equal(m.observed[0].executablePath, undefined);
  const installed = mock();
  let attempts = 0;
  installed.chromium.launch = async options => {
    assert.equal(options.channel, undefined);
    attempts++;
    throw new Error('fixture sandbox refusal');
  };
  await assert.rejects(session(installed.chromium, 'http://localhost:4123/'), /sandbox refusal/);
  assert.equal(attempts, 1);
});

test('headed actions use literal text, confined CSS, and rendered text, not scripts or source', async t => {
  const m = mock();
  const run = await session(m.chromium, 'http://localhost:4123/');
  t.after(() => run.close());
  assert.equal(m.observed[0].headless, false);
  assert.equal(m.observed[0].chromiumSandbox, true);
  assert.deepEqual(m.observed[1], { acceptDownloads: false, serviceWorkers: 'block' });
  await run.step({ action: 'goto', value: '/account' });
  await run.step({ action: 'click', value: 'text=Let "me" in' });
  await run.step({ action: 'click', value: '[role=button]' });
  await run.step({ action: 'fill', selector: '#name', value: 'plain text' });
  await run.step({ action: 'expect_text', value: 'Rendered greeting' });
  await assert.rejects(run.step({ action: 'goto', value: '//localhost:4124' }));
  await assert.rejects(run.step({ action: 'click', value: 'body >> internal:role=button' }));
  await assert.rejects(run.step({ action: 'evaluate', value: 'alert(1)' }));
  assert.match(m.observed[2], /^http:\/\/127\.0\.0\.1:\d+\/[a-f0-9-]+$/);
  assert.deepEqual(m.observed.slice(3), ['http://localhost:4123/', 'http://localhost:4123/account',
    ['text', 'Let "me" in', true], ['click', 'css=[role=button]'], ['fill', 'css=#name', 'plain text']]);
});

test('screenshots use the host destination, exclusive writing and a fixed PNG format', async t => {
  const m = mock();
  const observed = [];
  const run = await session(m.chromium, 'http://localhost:4123/', (...args) => observed.push(args));
  t.after(() => run.close());
  await run.step({ action: 'screenshot', value: 'not-a-filename', destination: 'host-owned.png' });
  assert.deepEqual(observed, [['host-owned.png', Buffer.from('PNG fixture'), { flag: 'wx', mode: 0o600 }]]);
});

test('a launch that succeeds cannot blame missing tools for an unreachable local page', async () => {
  const m = mock();
  const probe = m.page.goto;
  m.page.goto = async url => {
    if (url.startsWith('http://127.0.0.1:')) return probe(url);
    throw new Error('local transport error containing details');
  };
  await assert.rejects(session(m.chromium, 'http://localhost:4123/'), { message: 'step_failed' });
});

test('a lost document connection fails following steps without inspecting a stale page', async t => {
  const app = http.createServer((_, res) => res.end()).listen(0, '127.0.0.1');
  await once(app, 'listening');
  const initial = 'http://127.0.0.1:' + app.address().port;
  const m = mock();
  m.page.url = () => initial;
  const run = await session(m.chromium, initial);
  t.after(() => run.close());
  await new Promise(resolve => app.close(resolve));
  const proxy = new URL(m.observed[0].args.find(s => s.startsWith('--proxy-server=')).split('=')[1]);
  m.page.goto = url => new Promise((resolve, reject) => {
    http.get({ hostname: proxy.hostname, port: proxy.port, path: url,
      headers: { 'sec-fetch-dest': 'document' } }, res => {
      res.resume();
      resolve({ ok: () => res.statusCode < 400 });
    }).on('error', reject);
  });
  for (const step of [{ action: 'goto', value: '/next' },
    { action: 'expect_text', value: 'Rendered greeting' }, { action: 'screenshot' }]) {
    await assert.rejects(run.step(step), { message: 'target_unavailable' });
  }
});

test('proxy preflight failure never navigates to the target or retries another browser', async () => {
  const m = mock();
  let attempts = 0;
  m.page.goto = async url => {
    assert.match(url, /^http:\/\/127\.0\.0\.1:\d+\//);
    attempts++;
    return { status: () => 403 };
  };
  await assert.rejects(session(m.chromium, 'http://localhost:4123/'), { message: 'unavailable' });
  assert.equal(attempts, 1);
  assert.equal(m.observed.filter(item => item.headless === false).length, 1);
});

test('manual interaction is time-bounded and notices a closed page during the wait', async t => {
  const m = mock();
  const run = await session(m.chromium, 'http://localhost:4123/');
  t.after(() => run.close());
  for (const invalid of ['0', '01', '61', '1.5']) {
    await assert.rejects(run.step({ action: 'interact', value: invalid }), /step_failed/);
  }
  const before = performance.now();
  await run.step({ action: 'interact', value: '1' });
  assert.ok(performance.now() - before >= 1000);
  const waiting = run.step({ action: 'interact', value: '60' });
  m.page.isClosed = () => true;
  await assert.rejects(waiting, /closed/);
});

test('cross-origin requests, popup requests and WebSockets are never allowed through', async t => {
  const m = mock();
  const run = await session(m.chromium, 'http://localhost:4123/');
  t.after(() => run.close());
  const sent = [];
  function route(url, page, issuer = 'http://localhost:4123/') {
    return {
      request: () => ({ url: () => url, frame: () => ({ page: () => page, url: () => issuer }), isNavigationRequest: () => false }),
      abort: async () => sent.push('abort'),
      continue: async () => sent.push('continue'),
    };
  }
  await m.ctx.http(route('http://localhost:4123/ok', m.page));
  await m.ctx.http(route('http://127.0.0.1:4123/not-same', m.page));
  await m.ctx.http(route('http://localhost:4123/popup', {}));
  await m.ctx.http(route('http://localhost:4123/from-outside', m.page, 'file:///different'));
  m.ctx.ws({ close: async () => sent.push('ws-close') });
  assert.deepEqual(sent, ['continue', 'abort', 'abort', 'abort', 'ws-close']);
});
