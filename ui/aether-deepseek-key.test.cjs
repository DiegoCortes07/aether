const { test } = require('node:test');
const assert = require('node:assert/strict');
const Settings = require('./aether-settings.js');

// The DeepSeek API key is a credential: it goes to Rust once, from a password field that is emptied
// right away, and is never drawn, stored in the page or echoed in a status.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this.className = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false; this.type = '';
  }
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  set textContent(v) { this.text = String(v); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map((n) => n.textContent).join(''); }
  append(...nodes) { for (const n of nodes) this.children.push(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n); }
  replaceChildren(...nodes) { this.text = ''; this.children = []; this.append(...nodes); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  all() { return [this, ...this.children.flatMap((n) => n.all())]; }
  find(cls) { return this.all().find((n) => n.className.split(' ').includes(cls)); }
}
const el = (tag, cls, text) => { const n = new Node(tag); n.className = cls || ''; if (text != null) n.textContent = text; return n; };
const fire = (n, name) => (n.handlers[name] || []).map((fn) => fn({ target: n, preventDefault() {} }));
const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };

const KEY = 'sk-test-0123456789abcdef';
const OK = { state: 'ok', available: true, currency: 'USD', total: 12.34, granted: 2, toppedUp: 10.34, updatedMs: 1 };

function start({ stored = false, handlers = {} } = {}) {
  const calls = [];
  let has = stored;
  const defaults = {
    jarvis_settings_get: () => ({ enabled: false }), action_audit: () => [], memory_projects: () => [],
    deepseek_key_status: () => has,
    deepseek_key_set: () => { has = true; return null; },
    deepseek_key_clear: () => { has = false; return null; },
    get_deepseek_balance: () => OK,
  };
  const call = async (name, args) => { calls.push({ name, args }); return (handlers[name] || defaults[name] || (() => null))(args); };
  const settings = Settings.create({ el, call, getNotes: () => [] });
  const node = settings.node;
  const named = (n) => calls.filter((c) => c.name === n);
  const ui = {
    input: () => node.find('ae-ds-key'), save: () => node.find('ae-ds-save'), clear: () => node.find('ae-ds-clear'), status: () => node.find('ae-ds-status'),
  };
  return { settings, node, calls, named, ui, async open() { settings.toggle(true); await settle(); },
    async save(text) { ui.input().value = text; fire(ui.save(), 'click'); await settle(); } };
}

test('the section explains where the key lives and where it is sent, and asks for it in a password field', async () => {
  const app = start();
  await app.open();
  const input = app.ui.input();
  assert.equal(input.type, 'password');
  assert.equal(input.attrs.autocomplete, 'off');
  assert.equal(input.attrs.spellcheck, 'false');
  const text = app.node.textContent;
  assert.match(text, /Saldo de DeepSeek/);
  assert.match(text, /Administrador de credenciales de Windows/);
  assert.match(text, /api\.deepseek\.com/);
});

test('opening the drawer shows whether a key is stored and Quitar is only for a stored key', async () => {
  const none = start();
  await none.open();
  assert.equal(none.named('deepseek_key_status').length, 1);
  assert.match(none.ui.status().textContent, /Sin clave guardada/);
  assert.equal(none.ui.clear().disabled, true);
  const some = start({ stored: true });
  await some.open();
  assert.match(some.ui.status().textContent, /Clave guardada/);
  assert.equal(some.ui.clear().disabled, false);
});

test('saving sends the key once, empties the field, checks it against DeepSeek and reports the balance', async () => {
  const app = start();
  await app.open();
  await app.save(`  ${KEY}  `);
  assert.deepEqual(app.named('deepseek_key_set').map((c) => c.args), [{ key: KEY }]);
  assert.equal(app.ui.input().value, '', 'the field is emptied');
  assert.deepEqual(app.named('get_deepseek_balance').map((c) => c.args), [{ refresh: true }]);
  assert.match(app.ui.status().textContent, /Clave guardada/);
  assert.match(app.ui.status().textContent, /\$12\.34 USD/);
  assert.equal(app.ui.clear().disabled, false);
  for (const n of app.node.all()) {
    assert.ok(!n.textContent.includes(KEY) && !n.value.includes(KEY), 'the key is not left anywhere in the page');
    assert.ok(![...Object.values(n.attrs), ...Object.values(n.dataset)].some((v) => String(v).includes(KEY)));
  }
});

test('an empty field asks for nothing, and a key the backend refuses is reported without being echoed', async () => {
  const app = start({ handlers: { deepseek_key_set: () => { throw 'La clave no tiene un formato válido.'; } } });
  await app.open();
  await app.save('   ');
  assert.equal(app.named('deepseek_key_set').length, 0);
  assert.match(app.ui.status().textContent, /Pega tu clave/);
  await app.save(KEY);
  assert.equal(app.named('deepseek_key_set').length, 1);
  assert.match(app.ui.status().textContent, /formato válido/);
  assert.equal(app.ui.input().value, '', 'emptied even on failure');
  assert.equal(app.named('get_deepseek_balance').length, 0, 'nothing is asked of DeepSeek with a refused key');
  assert.ok(!app.node.textContent.includes(KEY));
});

test('every way the balance check can fail has its own plain message', async () => {
  const cases = [
    [{ state: 'error', reason: 'unauthorized' }, /DeepSeek rechazó la clave/],
    [{ state: 'error', reason: 'network' }, /Sin conexión con DeepSeek/],
    [{ state: 'error', reason: 'rate_limited' }, /Demasiadas consultas/],
    [{ state: 'error', reason: 'unexpected' }, /respuesta inesperada/],
    [{ state: 'error', reason: 'store' }, /credenciales de Windows/],
    [{ ...OK, available: false, total: 0 }, /Saldo agotado/],
    [{ state: 'noKey' }, /Sin clave guardada|Clave guardada/],
  ];
  for (const [report, want] of cases) {
    const app = start({ handlers: { get_deepseek_balance: () => report } });
    await app.open();
    await app.save(KEY);
    assert.match(app.ui.status().textContent, want, JSON.stringify(report));
  }
  const crashed = start({ handlers: { get_deepseek_balance: () => { throw new Error('boom'); } } });
  await crashed.open();
  await crashed.save(KEY);
  assert.match(crashed.ui.status().textContent, /Clave guardada/);
  assert.match(crashed.ui.status().textContent, /no se pudo consultar el saldo/i);
});

test('Quitar removes the stored key and says so', async () => {
  const app = start({ stored: true });
  await app.open();
  fire(app.ui.clear(), 'click'); await settle();
  assert.equal(app.named('deepseek_key_clear').length, 1);
  assert.match(app.ui.status().textContent, /Sin clave guardada/);
  assert.equal(app.ui.clear().disabled, true);
});

test('an older backend without the key commands leaves the drawer working', async () => {
  const app = start({ handlers: { deepseek_key_status: () => { throw new Error('unknown command'); } } });
  await app.open();
  assert.match(app.ui.status().textContent, /No disponible/);
  assert.ok(app.node.find('ae-mem-list') || app.node.all().length > 5, 'the rest of the drawer is still there');
});
