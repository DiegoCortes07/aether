const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

// The window must not gain powers: a strict CSP, a fixed capability list, and a page that needs none of what the CSP forbids.
const root = path.resolve(__dirname, '..');
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');
const conf = JSON.parse(read('src-tauri/tauri.conf.json'));
const csp = conf.app && conf.app.security ? conf.app.security.csp : undefined;

function directives(policy) {
  const out = new Map();
  for (const part of String(policy).split(';')) {
    const tokens = part.trim().split(/\s+/).filter(Boolean);
    if (tokens.length === 0) continue;
    out.set(tokens[0], tokens.slice(1));
  }
  return out;
}

// The scripts the page ships (not tests, not the vendored terminal library).
const pageScripts = fs.readdirSync(path.join(root, 'ui')).filter((n) => n.endsWith('.js') && !n.includes('.test.'));

test('the content security policy is a real policy, not null', () => {
  assert.equal(typeof csp, 'string', 'csp must be a string');
  assert.ok(csp.trim().length > 0);
  const d = directives(csp);
  for (const name of ['default-src', 'script-src', 'style-src', 'img-src', 'font-src', 'connect-src', 'object-src', 'base-uri', 'form-action', 'frame-ancestors']) {
    assert.ok(d.has(name), `${name} is declared`);
  }
});

test('the policy never allows eval, a wildcard, or inline or remote script', () => {
  const d = directives(csp);
  assert.ok(!/unsafe-eval|wasm-unsafe-eval/.test(csp), 'no unsafe-eval');
  for (const [name, sources] of d) {
    assert.ok(!sources.includes('*'), `${name} has no wildcard source`);
    assert.ok(!sources.some((s) => /^https?:\/\/\*/.test(s) || s === 'https:' || s === 'http:'), `${name} allows no remote scheme`);
  }
  assert.deepEqual(d.get('default-src'), ["'self'"]);
  assert.deepEqual(d.get('script-src'), ["'self'"], 'scripts only from the app itself');
});

test('the page can only talk to the Tauri IPC', () => {
  assert.deepEqual([...directives(csp).get('connect-src')].sort(), ['http://ipc.localhost', 'ipc:']);
});

test('nothing can be embedded, framed, submitted or rebased', () => {
  const d = directives(csp);
  assert.deepEqual(d.get('object-src'), ["'none'"]);
  assert.deepEqual(d.get('frame-ancestors'), ["'none'"]);
  assert.deepEqual(d.get('form-action'), ["'none'"]);
  assert.deepEqual(d.get('base-uri'), ["'none'"]);
});

test('styles, images and fonts stay local; a relaxed style-src is limited to unsafe-inline', () => {
  const d = directives(csp);
  assert.ok(d.get('style-src').every((s) => s === "'self'" || s === "'unsafe-inline'"), `style-src: ${d.get('style-src')}`);
  assert.ok(d.get('style-src').includes("'self'"));
  assert.ok(d.get('img-src').every((s) => s === "'self'" || s === 'data:'), `img-src: ${d.get('img-src')}`);
  assert.deepEqual(d.get('font-src'), ["'self'"]);
});

test('Tauri is not told to skip its own CSP handling', () => {
  assert.notEqual(conf.app.security.dangerousDisableAssetCspModification, true);
});

test('the capability file keeps exactly the two permissions the window needs, for the main window only', () => {
  const cap = JSON.parse(read('src-tauri/capabilities/default.json'));
  assert.deepEqual(cap.permissions, ['core:default', 'core:window:allow-start-dragging']);
  assert.deepEqual(cap.windows, ['main']);
  assert.equal(fs.readdirSync(path.join(root, 'src-tauri/capabilities')).filter((n) => n.endsWith('.json')).length, 1, 'no second capability file');
});

test('index.html has no inline script, no inline handler, no inline style and no remote resource', () => {
  const html = read('ui/index.html');
  const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  assert.ok(scripts.length > 0);
  for (const [, attrs, body] of scripts) {
    assert.match(attrs, /\bsrc="[^"]+"/, 'every script is external');
    assert.equal(body.trim(), '', 'and has no inline body');
  }
  assert.ok(!/\son[a-z]+\s*=/i.test(html), 'no on* handler attributes');
  assert.ok(!/<style\b/i.test(html), 'no <style> element');
  assert.ok(!/\sstyle\s*=/i.test(html), 'no style attribute');
  assert.ok(!/(?:src|href)\s*=\s*"(?:https?:)?\/\//i.test(html), 'no remote src or href');
});

test('the page scripts need nothing the policy forbids', () => {
  for (const name of pageScripts) {
    const src = read(`ui/${name}`);
    const bad = [
      [/\beval\s*\(/, 'eval'],
      [/\bnew\s+Function\s*\(/, 'new Function'],
      [/document\.write\s*\(/, 'document.write'],
      [/insertAdjacentHTML\s*\(/, 'insertAdjacentHTML'],
      [/\.innerHTML\s*=/, 'innerHTML assignment'],
      [/setAttribute\s*\(\s*['"]style['"]/, 'setAttribute("style")'],
      [/\bfetch\s*\(|new\s+(?:XMLHttpRequest|WebSocket|EventSource)\b|\bimportScripts\s*\(|navigator\.sendBeacon/, 'a network API'],
      [/setTimeout\s*\(\s*['"`]/, 'setTimeout with a string'],
      [/setInterval\s*\(\s*['"`]/, 'setInterval with a string'],
    ];
    for (const [pattern, label] of bad) assert.ok(!pattern.test(src), `${name} uses ${label}`);
  }
});

test('the page cannot reach the notification plugin or show system notifications by itself', () => {
  for (const name of pageScripts) {
    const src = read(`ui/${name}`);
    assert.ok(!/plugin:notification|plugin:autostart|plugin:single-instance|new\s+Notification\s*\(|__TAURI__\.notification/.test(src), `${name} reaches a plugin`);
  }
});

test('style-src allows inline styles only because of the vendored terminal; the app itself never creates them', () => {
  // xterm injects <style> elements whose CSS depends on the theme (so hashes cannot pin them); nothing of ours does.
  for (const name of pageScripts) {
    const src = read('ui/' + name);
    assert.ok(!/createElement\(\s*['"]style['"]\s*\)/.test(src), name + ' creates a <style> element');
    assert.ok(!/<style\b/i.test(src), name + ' writes a <style> tag');
  }
  const xterm = read('ui/vendor/xterm/xterm.js');
  assert.match(xterm, /createElement\("style"\)/, 'if xterm stops injecting styles, tighten style-src back to self only');
});

test('the policy has no repeated, unknown or risky directive', () => {
  const names = String(csp).split(';').map((p) => p.trim().split(/\s+/)[0].toLowerCase()).filter(Boolean);
  assert.equal(new Set(names).size, names.length, 'a directive appears twice (browsers keep the first, the parser here keeps the last)');
  assert.deepEqual([...names].sort(), ['base-uri', 'connect-src', 'default-src', 'font-src', 'form-action', 'frame-ancestors', 'img-src', 'object-src', 'script-src', 'style-src'], 'only the ten pinned directives');
  const withoutIpc = String(csp).replace(/http:\/\/ipc\.localhost/g, '');
  assert.ok(!/'unsafe-(?:eval|hashes)'|'strict-dynamic'|\bblob:|filesystem:|\bwss?:|https?:|\*/i.test(withoutIpc), 'no eval, hashes, strict-dynamic, blob:, filesystem:, websocket, remote scheme or wildcard');
  assert.ok(!/unsafe-inline/i.test(String(csp).replace(/style-src[^;]*/i, '')), "'unsafe-inline' appears only in style-src");
});

test('Tauri is not told to skip its CSP handling, in any form', () => {
  assert.equal(conf.app.security.dangerousDisableAssetCspModification === undefined || conf.app.security.dangerousDisableAssetCspModification === false, true, 'neither true nor a list of directives');
});

test('page scripts have no HTML sink at all', () => {
  for (const name of pageScripts) {
    const src = read('ui/' + name);
    assert.ok(!/\b(?:inner|outer)HTML\b|\bDOMParser\b|createContextualFragment|\bsrcdoc\b/.test(src), name + ' has an HTML sink');
    assert.ok(!/setAttribute\s*\(\s*['"]style['"]/i.test(src), name + ' sets a style attribute');
  }
});
