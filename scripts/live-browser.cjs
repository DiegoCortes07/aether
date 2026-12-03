'use strict';

// Embedded in the Rust host. The pipe carries only approved, bounded steps, never executable code.
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { once } = require('node:events');
const { setTimeout: pause } = require('node:timers/promises');

const ACTION_MS = 4500;
// The host approves at most 20 steps; an interaction step can last up to a minute.
const SESSION_MS = 22 * 60_000;
const MAX_LINE = 8192;

function allowed(origin, value) {
  try {
    const url = new URL(value);
    return url.protocol === 'http:' && url.origin === origin && !url.username && !url.password;
  } catch { return false; }
}

// Context routes are not rerun for every redirect hop. The deny-by-default Chromium proxy
// checks those hops too, never resolves external names, and never opens a tunnel.
async function fence(base, blockedRedirect, lostConnection = () => {}) {
  let probeUrl;
  const server = http.createServer({ requestTimeout: ACTION_MS }, (req, reply) => {
    if (probeUrl && req.url === probeUrl) {
      reply.writeHead(200, { 'content-type': 'text/plain', 'cache-control': 'no-store' }).end('ready');
      return;
    }
    if (!allowed(base.origin, req.url)) {
      blockedRedirect(req);
      reply.writeHead(403).end();
      return;
    }
    const url = new URL(req.url);
    const headers = { ...req.headers, host: base.host };
    for (const name of ['connection', 'proxy-connection', 'proxy-authorization', 'upgrade']) delete headers[name];
    const upstream = http.request({
      hostname: base.hostname, port: base.port || 80, path: url.pathname + url.search,
      method: req.method, headers, agent: false, autoSelectFamily: true,
      lookup: (_, options, done) => {
        const addresses = [{ address: '127.0.0.1', family: 4 }, { address: '::1', family: 6 }];
        if (options.all) done(null, addresses);
        else {
          const { address, family } = addresses[options.family === 6 ? 1 : 0];
          done(null, address, family);
        }
      },
    }, response => {
      const { statusCode, headers: output } = response;
      const redirect = statusCode >= 300 && statusCode < 400 && output.location;
      let target;
      try { if (redirect) target = new URL(redirect, url).href; } catch {}
      const outOfScope = redirect && !allowed(base.origin, target);
      if (outOfScope || /\battachment\b/i.test(output['content-disposition'] || '')) {
        if (outOfScope) blockedRedirect(req);
        reply.writeHead(403).end();
        response.destroy();
        return;
      }
      for (const name of ['alt-svc', 'connection', 'proxy-authenticate', 'upgrade']) delete output[name];
      reply.writeHead(statusCode, output);
      response.on('error', () => {
        if (!reply.destroyed) lostConnection(req);
        reply.destroy();
      });
      response.pipe(reply);
    });
    upstream.setTimeout(ACTION_MS, () => upstream.destroy());
    upstream.on('error', () => {
      if (!reply.destroyed) lostConnection(req);
      if (reply.headersSent) reply.destroy();
      else reply.writeHead(502).end();
    });
    reply.on('close', () => upstream.destroy());
    req.on('error', () => upstream.destroy());
    req.pipe(upstream);
  });
  for (const event of ['connect', 'upgrade']) server.on(event, (_, socket) => socket.destroy());
  server.maxConnections = 48;
  server.setTimeout(ACTION_MS, socket => socket.destroy());
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  probeUrl = 'http://127.0.0.1:' + server.address().port + '/' + randomUUID();
  server.probeUrl = probeUrl;
  return server;
}

const failed = code => { throw new Error(code); };

function css(value) {
  if (!value || value.includes('>>')) failed('step_failed');
  return 'css=' + value;
}

function installedChannel(chromium) {
  const bundled = chromium.executablePath();
  if (!path.isAbsolute(bundled)) failed('unavailable');
  try {
    fs.statSync(bundled);
    return {};
  } catch (error) {
    if (error.code !== 'ENOENT' && error.code !== 'ENOTDIR') throw error;
    // Playwright resolves the standard installed stable channel, never a path from the plan.
    return { channel: 'chrome' };
  }
}

async function session(chromium, initial, writeCapture = fs.writeFileSync) {
  const base = new URL(initial);
  if (!/^http:\/\/(?:localhost|127\.0\.0\.1):[1-9][0-9]*(?:\/|$)/.test(initial) ||
      !allowed(base.origin, initial)) failed('outside');
  let blocked = false;
  let unreachable = false;
  const proxy = await fence(base,
    req => { if (req.headers['sec-fetch-dest'] === 'document') blocked = true; },
    req => { if (req.headers['sec-fetch-dest'] === 'document') unreachable = true; });
  let browser;
  async function close() {
    proxy.close();
    proxy.closeAllConnections?.();
    await browser?.close();
  }
  try {
    browser = await chromium.launch({
      headless: false, chromiumSandbox: true, timeout: 10_000,
      ...installedChannel(chromium),
      args: [
        '--proxy-server=http://127.0.0.1:' + proxy.address().port,
        '--proxy-bypass-list=<-loopback>',
        '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
        '--disable-quic',
        '--force-webrtc-ip-handling-policy=disable_non_proxied_udp',
      ],
    });
    const context = await browser.newContext({ acceptDownloads: false, serviceWorkers: 'block' });
    await context.routeWebSocket('**/*', socket => socket.close());
    let page;
    let probing = true;
    await context.route('**/*', async route => {
      const request = route.request();
      let frame;
      try { frame = request.frame(); } catch {}
      const belongs = frame && frame.page() === page;
      const navigation = request.isNavigationRequest();
      if (probing && belongs && navigation && frame === page.mainFrame() && request.url() === proxy.probeUrl) {
        await route.continue();
        return;
      }
      if (!belongs || !allowed(base.origin, request.url()) || (!navigation && !allowed(base.origin, frame.url()))) {
        if (belongs && navigation && frame === page.mainFrame()) blocked = true;
        await route.abort();
      } else await route.continue();
    });
    page = await context.newPage();
    context.on('page', popup => { if (popup !== page) popup.close().catch(() => {}); });
    // Prove the launched browser uses this proxy before serving the approved site. A direct
    // browser connection sends a relative URL and is rejected, as is a failed managed setup.
    const proof = await page.goto(proxy.probeUrl, { timeout: ACTION_MS, waitUntil: 'domcontentloaded' });
    if (proof?.status() !== 200) failed('unavailable');
    probing = false;
    page.on('framenavigated', frame => {
      if (frame === page.mainFrame() && !allowed(base.origin, frame.url())) {
        if (!unreachable || !frame.url().startsWith('chrome-error:')) blocked = true;
        page.close().catch(() => {});
      }
    });
    page.on('download', download => download.cancel().catch(() => {}));
    page.on('filechooser', chooser => chooser.setFiles([]).catch(() => {}));
    const options = { timeout: ACTION_MS };
    async function goto(value, relativeTo) {
      const url = new URL(value, relativeTo);
      if (!allowed(base.origin, url.href)) failed('outside');
      let response;
      try { response = await page.goto(url.href, { ...options, waitUntil: 'domcontentloaded' }); }
      catch {
        if (blocked) failed('outside');
        if (unreachable) failed('target_unavailable');
        if (page.isClosed()) failed('closed');
        failed('step_failed');
      }
      if (blocked) failed('outside');
      if (unreachable) failed('target_unavailable');
      if (response && !response.ok()) failed('step_failed');
    }
    const ensurePage = () => {
      if (blocked) failed('outside');
      if (unreachable) failed('target_unavailable');
      if (page.isClosed()) failed('closed');
      if (!allowed(base.origin, page.url())) failed('outside');
    };
    await goto(initial);
    ensurePage();
    return {
      close,
      async step({ action, value, selector, destination }) {
        ensurePage();
        switch (action) {
          case 'goto': await goto(value, base); break;
          case 'click': {
            if (value === 'text=') failed('step_failed');
            const element = value.startsWith('text=')
              ? page.getByText(value.slice(5), { exact: true }) : page.locator(css(value));
            await element.click(options);
            break;
          }
          case 'fill': await page.locator(css(selector)).fill(value, options); break;
          case 'interact': {
            if (!/^(?:[1-9]|[1-5][0-9]|60)$/.test(value)) failed('step_failed');
            const end = performance.now() + Number(value) * 1000;
            while (performance.now() < end) {
              await pause(Math.min(100, Math.max(0, end - performance.now())));
              ensurePage();
            }
            break;
          }
          case 'expect_text': {
            const body = page.locator('body');
            const deadline = performance.now() + ACTION_MS;
            do {
              if (await body.isVisible() && (await body.innerText({ timeout: 250 })).includes(value)) {
                ensurePage();
                return;
              }
              await pause(75);
            } while (performance.now() < deadline);
            failed('text_missing');
            break;
          }
          case 'screenshot': {
            try {
              const png = await page.screenshot({ ...options, type: 'png' });
              if (png.length > 8 * 1024 * 1024) failed('capture_failed');
              ensurePage();
              writeCapture(destination, png, { flag: 'wx', mode: 0o600 });
            } catch { failed('capture_failed'); }
            break;
          }
          default: failed('step_failed');
        }
        ensurePage();
      },
    };
  } catch (error) {
    await close();
    throw error;
  }
}

async function main() {
  let run;
  let shuttingDown = false;
  let queue = Buffer.alloc(0);
  let busy = false;
  const codes = new Set(['outside', 'closed', 'target_unavailable', 'step_failed', 'text_missing', 'capture_failed']);
  async function close() {
    if (shuttingDown) return;
    shuttingDown = true;
    setTimeout(() => process.exit(0), 1000).unref();
    try { await run?.close(); } finally { process.exit(0); }
  }
  const lifetime = setTimeout(close, SESSION_MS);
  process.stdin.on('end', close);
  process.stdin.on('error', close);
  process.stdout.on('error', close);
  process.stdin.on('data', async chunk => {
    if (busy || queue.length + chunk.length > MAX_LINE) return close();
    queue = Buffer.concat([queue, chunk]);
    if (queue[queue.length - 1] !== 10) return;
    busy = true;
    let result = 'ok';
    try {
      const command = JSON.parse(queue.toString('utf8'));
      queue = Buffer.alloc(0);
      if (!run) {
        try {
          if (!path.isAbsolute(command.module)) failed('unavailable');
          // Rust canonicalizes local paths before spawning us. Use Node's native spelling
          // of that same directory: CommonJS cannot resolve all Windows namespace paths.
          const directory = fs.realpathSync.native(command.module);
          const pkg = JSON.parse(fs.readFileSync(path.join(directory, 'package.json'), 'utf8'));
          if (!['playwright', 'playwright-core'].includes(pkg.name)) failed('unavailable');
          const { chromium } = require(path.join(directory, 'index.js'));
          run = await session(chromium, command.url);
        } catch (error) { result = codes.has(error.message) ? error.message : 'unavailable'; }
      } else {
        try { await run.step(command); }
        catch (error) { result = codes.has(error.message) ? error.message : 'step_failed'; }
      }
    } catch { result = 'step_failed'; }
    busy = false;
    if (!shuttingDown) await new Promise(resolve => process.stdout.write(result + '\n', resolve));
    if (result === 'outside' || result === 'closed' || !run) {
      clearTimeout(lifetime);
      await close();
    }
  });
}

if (module.parent) module.exports = { allowed, fence, session };
else void main();
