'use strict';
// Designed by the independent verifier (T6c5d, A1): the status strip must stay hidden unless some #hud child is visible.
const test = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');

const css = readFileSync(path.join(__dirname, 'style.css'), 'utf8');
const html = readFileSync(path.join(__dirname, 'index.html'), 'utf8');
const RULE = '.statusbar:has(.hud:empty), .statusbar:not(:has(.hud > :not([hidden]))) { display: none; }';

const hudChildren = () => {
  const open = html.indexOf('<div class="hud" id="hud"');
  const end = html.indexOf('</div>', open);
  const inner = html.slice(html.indexOf('>', open) + 1, end);
  return [...inner.matchAll(/<(\w+)\s([^>]*)>/g)].map((m) => ({ tag: m[1], id: /id="([^"]+)"/.exec(m[2])?.[1], hidden: /(^|\s)hidden(\s|$|=)/.test(m[2]) }));
};
const stripHidden = (children) => children.length === 0 || children.every((c) => c.hidden);

test('the strip rule is the one that hides it when no #hud child is visible', () => {
  assert.ok(css.includes(RULE), 'selector changed: re-check owner/client/fallback/alert visibility');
});
test('every #hud child ships hidden so the strip starts hidden, and each hidden chip really has display none', () => {
  const children = hudChildren();
  assert.deepEqual(children.map((c) => c.id), ['observer-status', 'observer-stop']);
  assert.ok(children.every((c) => c.hidden));
  assert.equal(stripHidden(children), true);
  for (const id of ['hud-observer', 'hud-stop']) assert.ok(css.includes(`.${id}[hidden] { display: none; }`), id);
});
test('owner, client, fallback and alert cases keep their visibility', () => {
  const chips = (statusHidden, stopHidden, extra = []) => [{ hidden: statusHidden }, { hidden: stopHidden }, ...extra];
  assert.equal(stripHidden(chips(true, true)), true, 'owner, nothing to say');
  assert.equal(stripHidden(chips(false, true)), false, 'owner fallback warning');
  assert.equal(stripHidden(chips(false, false)), false, 'client live with stop control');
  assert.equal(stripHidden(chips(true, true, [{ hidden: false }])), false, 'alert chip only');
});
