const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const AetherUI = require('./aether.js');

// AETHER's final answer lives in the chat panel (no bubble over the scene any more), and the denser DeepSeek grid
// in the usage card. The wording of the message itself is pinned elsewhere.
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

// ---- the bubble over the scene is gone: the chat panel shows every answer ------------------------------------------
test('a final answer is not repeated in a bubble over the scene: it lives in the chat as a card', async () => {
  const t = await mounted();
  say(t, 'Hola, soy AETHER.');
  assert.equal(t.all('ae-sub').length, 0);
  assert.equal(t.all('ae-sub-box').length, 0);
  assert.equal(t.all('ae-sub-close').length, 0);
  assert.equal(t.q('ae-ans-lead').textContent, 'Hola, soy AETHER.');
  assert.ok(t.q('ae-chat').children.includes(t.q('ae-thread')), 'in the thread, inside the chat panel');
});

test('Esc leaves the view alone: there is no message to close', async () => {
  const t = await mounted();
  say(t, 'Un mensaje largo.');
  let prevented = 0;
  fire(t.root.children[0], 'keydown', { key: 'Escape', preventDefault() { prevented += 1; } });
  assert.equal(prevented, 0, 'Esc is left to everything else');
  assert.equal(t.q('ae-ans-lead').textContent, 'Un mensaje largo.', 'and the answer stays');
});

// ---- the stylesheet ---------------------------------------------------------------------------------------------
const css = fs.readFileSync('ui/style.css', 'utf8');
const rule = (selector) => {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\"=:()]/g, (c) => `\\${c}`);
  return new RegExp(`^${escaped}\\s*\\{([^}]*)\\}`, 'm').exec(css)?.[1] || '';
};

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
