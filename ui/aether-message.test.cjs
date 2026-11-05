const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const AetherUI = require('./aether.js');

// AETHER's spoken line over the scene: a glass panel the reader can scroll and close (button or Esc), and the
// denser DeepSeek grid in the usage card. The wording of the message itself is pinned elsewhere.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.placeholder = '';
    this.style = { setProperty() {} };
    const self = this;
    this.classList = {
      add(...c) { self.className = [...new Set([...self.className.split(' ').filter(Boolean), ...c])].join(' '); },
      remove(...c) { self.className = self.className.split(' ').filter((x) => x && !c.includes(x)).join(' '); },
      toggle(c, on) { on ? this.add(c) : this.remove(c); },
      contains(c) { return self.className.split(' ').includes(c); },
    };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0; this.width = 0; this.height = 0;
  }
  get className() { return this._cls; }
  set className(v) { this._cls = String(v); }
  set innerHTML(v) { throw new Error('innerHTML must not be used'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((n) => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0, width: 800, height: 500 }; }
  focus() { this.focused = true; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return this; }
  querySelectorAll(selector) {
    const matches = (n) => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap((n) => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = (n) => [n, ...n.children.flatMap(walk)];
const fire = (node, name, extra = {}) => (node.handlers[name] || []).map((fn) => fn({ target: node, currentTarget: node, preventDefault() {}, stopPropagation() {}, ...extra }));
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise((r) => setImmediate(r)); };
const el = (tag, cls, text) => { const n = new Node(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

async function mounted() {
  const deps = { el, tauri: { core: { invoke: async () => undefined } }, getSessions: () => [], getAlerts: () => [], reducedMotion: () => true, now: () => 5000, raf() {}, visible: () => true, colors: (h) => h };
  const v = AetherUI.create(deps);
  const root = new Node();
  v.mount(root);
  await settle();
  const all = (cls) => walk(root).filter((x) => (x.className || '').split(' ').includes(cls));
  return { v, root, all, q: (cls) => { const n = all(cls)[0]; assert.ok(n, `missing .${cls}`); return n; } };
}
const say = (t, text) => t.v.onEvent({ type: 'say', text, final: true });

test('the message and its close button share one box in the dock', async () => {
  const t = await mounted();
  const box = t.q('ae-sub-box');
  assert.ok(box.children.includes(t.q('ae-sub')) && box.children.includes(t.q('ae-sub-close')));
  assert.ok(t.q('ae-dock').children.includes(box), 'the box, not the bare message, is in the dock');
  assert.equal(t.q('ae-sub').attrs['aria-live'], 'polite', 'screen readers still hear the message');
});

test('the close button exists only while there is a message', async () => {
  const t = await mounted();
  const close = t.q('ae-sub-close');
  assert.equal(close.hidden, true, 'nothing to close at the start');
  say(t, 'Hola, soy AETHER.');
  assert.equal(close.hidden, false);
  assert.equal(close.attrs['aria-label'], 'Cerrar mensaje');
  assert.match(close.attrs.title, /Esc/);
  assert.equal(close.tag, 'button');
});

test('the close button clears the message', async () => {
  const t = await mounted();
  say(t, 'Algo que decir.');
  assert.equal(t.q('ae-sub').textContent, 'Algo que decir.');
  fire(t.q('ae-sub-close'), 'click');
  assert.equal(t.q('ae-sub').textContent, '');
  assert.equal(t.q('ae-sub-close').hidden, true);
});

test('Esc clears the message, wherever in the view the keyboard is, and only when there is one', async () => {
  const t = await mounted();
  say(t, 'Un mensaje largo.');
  fire(t.root.children[0], 'keydown', { key: 'a' });
  assert.equal(t.q('ae-sub').textContent, 'Un mensaje largo.', 'other keys do nothing');
  fire(t.root.children[0], 'keydown', { key: 'Escape' });
  assert.equal(t.q('ae-sub').textContent, '');
  assert.equal(t.q('ae-sub-close').hidden, true);
  let prevented = 0;
  fire(t.root.children[0], 'keydown', { key: 'Escape', preventDefault() { prevented += 1; } });
  assert.equal(prevented, 0, 'with no message Esc is left to everything else');
});

test('a new message after closing one shows again', async () => {
  const t = await mounted();
  say(t, 'Primero.');
  fire(t.q('ae-sub-close'), 'click');
  say(t, 'Segundo.');
  assert.equal(t.q('ae-sub').textContent, 'Segundo.');
  assert.equal(t.q('ae-sub-close').hidden, false);
});

test('an empty message from the backend leaves no empty close button', async () => {
  const t = await mounted();
  say(t, 'Algo.');
  t.v.onEvent({ type: 'say', text: '', final: true }); // ignored by the view: the message stays
  assert.equal(t.q('ae-sub').textContent, 'Algo.');
  fire(t.q('ae-sub-close'), 'click');
  assert.equal(t.q('ae-sub-close').hidden, true);
});

// ---- the stylesheet ---------------------------------------------------------------------------------------------
const css = fs.readFileSync('ui/style.css', 'utf8');
const rule = (selector) => {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\"=:()]/g, (c) => `\\${c}`);
  return new RegExp(`^${escaped}\\s*\\{([^}]*)\\}`, 'm').exec(css)?.[1] || '';
};

test('the stylesheet lets a long message scroll instead of covering the scene, and keeps the glass', () => {
  const sub = rule('.ae-sub');
  assert.match(sub, /max-height:/);
  assert.match(sub, /overflow-y:\s*auto/);
  assert.match(sub, /white-space:\s*pre-wrap/, 'paragraphs of the answer keep their breaks');
  assert.match(sub, /backdrop-filter:\s*blur\(12px\)/);
  assert.match(sub, /background:\s*rgba\(10,\s*8,\s*20,\s*0\.75\)/);
  assert.doesNotMatch(sub, /-webkit-line-clamp/, 'no more cutting the message at three lines');
});

test('the close button sits on the corner of the message and an empty message hides the whole box', () => {
  assert.match(rule('.ae-sub-box'), /position:\s*relative/);
  assert.match(rule('.ae-sub-close'), /position:\s*absolute/);
  assert.match(rule('.ae-sub-close'), /border-radius:\s*50%/);
  assert.match(css, /\.ae-sub-close\[hidden\]\s*\{\s*display:\s*none/);
  assert.match(css, /\.ae-sub-box:has\(\.ae-sub:empty\)\s*\{\s*display:\s*none/);
  assert.match(css, /\.ae-sub:empty\s*\{\s*display:\s*none/);
});

test('the DeepSeek grid is dense, mono and never wider than its card', () => {
  const grid = rule('.u-ds-grid');
  assert.match(grid, /display:\s*grid/);
  assert.match(grid, /var\(--mono\)/);
  assert.match(grid, /tabular-nums/);
  const value = rule('.u-ds-v');
  assert.match(value, /overflow:\s*hidden/);
  assert.match(value, /text-overflow:\s*ellipsis/, 'a long balance message is cut inside the card, not through it');
  assert.match(rule('.u-ds-k'), /var\(--mono\)/);
});
