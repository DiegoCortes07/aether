const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');

// Minimal DOM that drives the real app through buttons, inputs and mocked Tauri commands.
// innerHTML is a trap: the Assistant must render untrusted text with textContent only.
class Node {
  constructor(tag = 'div') {
    this.tag = tag; this.children = []; this.dataset = {}; this.attrs = {}; this.handlers = {}; this._cls = '';
    this.value = ''; this.checked = false; this.disabled = false; this.hidden = false;
    this.style = { setProperty() {} };
    const self = this;
    this.classList = {
      add(...c) { self.className = [...new Set([...self.className.split(' ').filter(Boolean), ...c])].join(' '); },
      remove(...c) { self.className = self.className.split(' ').filter(x => x && !c.includes(x)).join(' '); },
      toggle(c, on) { on ? this.add(c) : this.remove(c); },
      contains(c) { return self.className.split(' ').includes(c); },
    };
    this.scrollHeight = 0; this.scrollTop = 0; this.clientHeight = 0;
  }
  get className() { return this._cls; }
  set className(v) { this._cls = String(v); }
  set innerHTML(v) { throw new Error('innerHTML must not be used for untrusted content'); }
  set textContent(value) { this.text = String(value); this.children = []; }
  get textContent() { return (this.text || '') + this.children.map(n => n.textContent).join(''); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(n => n !== this); }
  insertBefore(n, before) { n.remove(); const i = this.children.indexOf(before); this.children.splice(i < 0 ? this.children.length : i, 0, n); n.parentNode = this; }
  append(...nodes) { for (const n of nodes) this.insertBefore(typeof n === 'string' ? Object.assign(new Node('#text'), { text: n }) : n, null); }
  appendChild(n) { this.append(n); return n; }
  replaceChildren(...nodes) { for (const n of this.children) n.parentNode = null; this.text = ''; this.children = []; this.append(...nodes); }
  getBoundingClientRect() { return { top: 0 }; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  addEventListener(name, fn) { (this.handlers[name] ||= []).push(fn); }
  closest() { return null; }
  querySelectorAll(selector) {
    const matches = n => selector.startsWith('.') && (n.className || '').split(' ').includes(selector.slice(1));
    return this.children.flatMap(n => [...(matches(n) ? [n] : []), ...n.querySelectorAll(selector)]);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}
const walk = n => [n, ...n.children.flatMap(walk)];
const fire = (node, name) => (node.handlers[name] || []).map(fn => fn({ target: node, currentTarget: node, preventDefault() {}, stopPropagation() {} }));
const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; };
const settle = async () => { for (let i = 0; i < 8; i++) await new Promise(r => setImmediate(r)); };
const pad = n => String(n).padStart(2, '0');
const stamp = ts => { const d = new Date(ts); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`; };

const PROJECTS = [{ project: '/work/alpha', events: 12, lastTs: 1700000000000 }, { project: '/work/beta', events: 3, lastTs: 1700000005000 }];
const DOCS = { '/work/alpha': [{ name: 'README.md', bytes: 120, sensitive: false }, { name: 'package.json', bytes: 80, sensitive: false }], '/work/beta': [{ name: 'Cargo.toml', bytes: 50, sensitive: false }] };
const CTX_TS = 1700000123000;
const preview = (over = {}) => ({
  contextHash: 'h1', contextTs: CTX_TS, bytes: 345, text: 'PROJECT alpha\n[e1] tool ran\n[d1] README.md', eventCount: 12, truncated: false,
  refs: [{ ref: 'e1', kind: 'event', label: 'Event 12:00 tool ran' }, { ref: 'd1', kind: 'doc', label: 'README.md' }], ...over,
});
const answer = (over = {}) => ({
  requestId: 'r1', contextHash: 'h1', contextTs: CTX_TS, model: 'agy-model', provider: 'agy', cached: false,
  observed: [{ text: 'It ran a tool.', refs: ['e1'] }], interpretation: [{ text: 'Probably a build.', refs: ['d1', 'zz'] }],
  unavailable: ['No test results.'], droppedRefs: 0, ...over,
});

async function start({ handlers = {} } = {}) {
  const ids = Object.fromEntries(['view', 'usage', 'usage-pop', 'theme', 'pause', 'clear', 'collector', 'assistant', 'assistant-pop'].map(id => [id, new Node()]));
  ids['assistant-pop'].hidden = true;
  const listeners = new Map(); const calls = []; const timers = [];
  const document = {
    body: new Node(), documentElement: new Node(), getElementById: id => ids[id],
    createElement: tag => new Node(tag), createTextNode: text => { const n = new Node('#text'); n.text = String(text); return n; },
    querySelectorAll: () => [], addEventListener() {},
  };
  const defaults = {
    assistant_status: () => ({ available: true, model: 'agy-model', agentReady: true, fallback: { enabled: false } }),
    assistant_projects: () => PROJECTS,
    assistant_documents: ({ project }) => DOCS[project] || [],
    assistant_preview: () => preview(),
    assistant_ask: () => answer(),
    assistant_cancel: () => null,
    clear_events: () => null,
    get_recent: () => [], get_usage: () => [], get_claude_usage_status: () => ({ state: 'waitingForStatusline', lastReceivedMs: null }),
  };
  const tauri = {
    event: { listen: async (name, fn) => listeners.set(name, fn) },
    core: { invoke: async (name, args) => { args = args === undefined ? undefined : JSON.parse(JSON.stringify(args)); calls.push({ name, args }); return (handlers[name] || defaults[name] || (() => ''))(args); } },
  };
  vm.runInNewContext(readFileSync('ui/app.js', 'utf8'), {
    document, window: { __TAURI__: tauri }, location: { hash: '' }, console,
    localStorage: { getItem() {}, setItem() {} }, matchMedia: () => ({ matches: false }),
    setTimeout: fn => { timers.push(fn); return timers.length; }, setInterval() {},
  });
  await settle();
  const pop = ids['assistant-pop'];
  const q = cls => { const n = pop.querySelector('.' + cls); assert.ok(n, `missing .${cls}`); return n; };
  const app = {
    ids, calls, pop, q, listeners,
    named: name => calls.filter(c => c.name === name),
    async open() { fire(ids.assistant, 'click'); await settle(); },
    async pick(project) { const s = q('as-project'); s.value = project; fire(s, 'change'); await settle(); },
    async tick(cls, on = true) { const b = q(cls); b.checked = on; fire(b, 'change'); await settle(); },
    async docBox(name, on = true) { const b = pop.querySelectorAll('.as-doc').find(x => x.dataset.name === name); assert.ok(b, `doc box ${name}`); b.checked = on; fire(b, 'change'); await settle(); },
    async type(cls, value, evt = 'input') { const b = q(cls); b.value = value; fire(b, evt); await settle(); },
    async click(cls) { fire(q(cls), 'click'); await settle(); },
    async ready(project = '/work/alpha') { await app.open(); await app.pick(project); await app.tick('as-share'); },
    async clear() { fire(ids.clear, 'click'); await settle(); },
    text: cls => q(cls).textContent,
    answerText: () => (pop.querySelector('.as-answer')?.textContent || ''),
  };
  return app;
}

test('opening shows the note and loads projects with nothing selected, shared or ticked', async () => {
  const app = await start();
  assert.equal(app.pop.hidden, true);
  await app.open();
  assert.equal(app.pop.hidden, false);
  assert.match(app.pop.textContent, /Envía a AGY solo el contexto mostrado en la vista previa\. Se ejecuta sin herramientas\. Limitado al proyecto que elijas\./);
  assert.equal(app.named('assistant_projects').length, 1);
  assert.equal(app.named('assistant_status').length, 1);
  assert.equal(app.q('as-project').value, '');
  assert.equal(app.q('as-share').checked, false);
  assert.equal(app.q('as-text').checked, false);
  assert.match(app.pop.textContent, /Permitir compartir este contexto con Antigravity \(AGY\)/);
  assert.match(app.pop.textContent, /Independiente de la captura de texto local/);
  assert.match(app.pop.textContent, /Incluir extractos breves \(mensajes, comandos, nombres de archivo\)/);
  for (const cls of ['as-btn-preview', 'as-btn-summary', 'as-btn-activity', 'as-btn-ask', 'as-btn-cancel']) assert.equal(app.q(cls).disabled, true, cls);
  assert.equal(app.named('assistant_documents').length, 0);
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0);
  assert.equal(app.pop.querySelectorAll('.as-doc').length, 0);
});

test('projects are separated: documents and previews only use the picked project', async () => {
  const app = await start();
  await app.ready('/work/alpha');
  assert.deepEqual(app.named('assistant_documents').map(c => c.args), [{ project: '/work/alpha' }]);
  assert.deepEqual(app.pop.querySelectorAll('.as-doc').map(b => [b.dataset.name, b.checked]), [['README.md', false], ['package.json', false]]);
  await app.docBox('README.md');
  await app.click('as-btn-preview');
  assert.deepEqual(app.named('assistant_preview').at(-1).args.req.project, '/work/alpha');
  assert.deepEqual(app.named('assistant_preview').at(-1).args.req.docs, ['README.md']);

  await app.pick('/work/beta');
  assert.deepEqual(app.named('assistant_documents').map(c => c.args), [{ project: '/work/alpha' }, { project: '/work/beta' }]);
  assert.deepEqual(app.pop.querySelectorAll('.as-doc').map(b => [b.dataset.name, b.checked]), [['Cargo.toml', false]], 'only beta documents, none ticked');
  assert.equal(app.text('as-preview'), '', 'alpha preview is not shown for beta');
  await app.click('as-btn-preview');
  const req = app.named('assistant_preview').at(-1).args.req;
  assert.equal(req.project, '/work/beta');
  assert.deepEqual(req.docs, [], 'documents ticked for alpha are not carried over');
});

test('a late document list from a previously picked project is ignored', async () => {
  const slow = deferred();
  const app = await start({ handlers: { assistant_documents: ({ project }) => project === '/work/alpha' ? slow.promise : DOCS[project] } });
  await app.open();
  await app.pick('/work/alpha');
  await app.pick('/work/beta');
  slow.resolve(DOCS['/work/alpha']);
  await settle();
  assert.deepEqual(app.pop.querySelectorAll('.as-doc').map(b => b.dataset.name), ['Cargo.toml']);
});

test('nothing is previewed or asked without a project and the separate sharing consent', async () => {
  const app = await start();
  await app.open();
  for (const cls of ['as-btn-preview', 'as-btn-summary', 'as-btn-activity', 'as-btn-ask']) fire(app.q(cls), 'click'); // handlers must refuse too
  await settle();
  await app.pick('/work/alpha');
  await app.type('as-question', 'What changed?');
  for (const cls of ['as-btn-preview', 'as-btn-summary', 'as-btn-activity', 'as-btn-ask']) {
    assert.equal(app.q(cls).disabled, true, `${cls} stays disabled without consent`);
    fire(app.q(cls), 'click');
  }
  await settle();
  assert.equal(app.named('assistant_preview').length + app.named('assistant_ask').length, 0);
  await app.tick('as-share');
  for (const cls of ['as-btn-preview', 'as-btn-summary', 'as-btn-activity', 'as-btn-ask']) assert.equal(app.q(cls).disabled, false, cls);
  await app.tick('as-share', false);
  assert.equal(app.q('as-btn-summary').disabled, true, 'withdrawing consent disables again');
});

test('request payloads carry project, documents, description, excerpts, consent and kind', async () => {
  const app = await start();
  await app.ready('/work/alpha');
  await app.docBox('README.md');
  await app.type('as-desc', '  A CLI tool  ');
  await app.tick('as-text');
  await app.click('as-btn-summary');
  await app.click('as-btn-activity');
  await app.type('as-question', '  Why is it slow? ');
  await app.click('as-btn-ask');
  const base = { project: '/work/alpha', docs: ['README.md'], description: 'A CLI tool', includeText: true, share: true, expectedHash: 'h1' };
  assert.deepEqual(app.named('assistant_ask').map(c => c.args), [
    { req: { ...base, kind: 'summary' } },
    { req: { ...base, kind: 'activity' } },
    { req: { ...base, kind: 'question', question: 'Why is it slow?' } },
  ]);
  assert.ok(!('question' in app.named('assistant_ask')[0].args.req), 'no question key for summary');
  assert.deepEqual(app.named('assistant_preview').map(c => c.args.req.kind), ['summary', 'activity', 'question']);
  assert.equal(app.named('assistant_preview').at(-1).args.req.question, 'Why is it slow?');
});

test('Ask needs a non-empty question', async () => {
  const app = await start();
  await app.ready();
  assert.equal(app.q('as-btn-ask').disabled, true);
  await app.type('as-question', '   ');
  assert.equal(app.q('as-btn-ask').disabled, true);
  fire(app.q('as-btn-ask'), 'click'); await settle();
  assert.equal(app.named('assistant_ask').length, 0);
  await app.type('as-question', 'Hi');
  assert.equal(app.q('as-btn-ask').disabled, false);
});

test('Preview shows the exact text, event count, bytes, truncation and context date', async () => {
  const app = await start({ handlers: { assistant_preview: () => preview({ truncated: true, text: 'line one\nline two  <b>x</b>' }) } });
  await app.ready();
  await app.click('as-btn-preview');
  assert.equal(app.text('as-preview'), 'line one\nline two  <b>x</b>');
  const meta = app.text('as-preview-meta');
  assert.match(meta, /12 eventos/);
  assert.match(meta, /345 bytes/);
  assert.match(meta, /recortado/i);
  assert.ok(meta.includes(stamp(CTX_TS)), meta);
  assert.equal(app.named('assistant_ask').length, 0, 'preview never asks');
});

test('asking previews first when needed, shows the preview while generating and reuses it afterwards', async () => {
  const gate = deferred();
  const app = await start({ handlers: { assistant_ask: () => gate.promise } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.deepEqual(app.calls.filter(c => c.name === 'assistant_preview' || c.name === 'assistant_ask').map(c => c.name), ['assistant_preview', 'assistant_ask']);
  assert.match(app.text('as-preview'), /PROJECT alpha/, 'preview text is visible while the ask runs');
  assert.match(app.text('as-status'), /Generando/);
  assert.equal(app.q('as-btn-cancel').disabled, false);
  assert.equal(app.q('as-btn-summary').disabled, true, 'one request at a time');
  gate.resolve(answer());
  await settle();
  assert.match(app.text('as-status'), /Inactivo/);
  assert.equal(app.q('as-btn-cancel').disabled, true);
  await app.click('as-btn-summary');
  assert.equal(app.named('assistant_preview').length, 1, 'same selection reuses the preview already shown');
  assert.equal(app.named('assistant_ask').length, 2);
});

test('answers are split into observed facts, model interpretation and not-available, with ref chips', async () => {
  const app = await start();
  await app.ready();
  await app.click('as-btn-summary');
  const observed = app.q('as-g-observed'), interp = app.q('as-g-interpretation'), unavailable = app.q('as-g-unavailable');
  assert.match(observed.textContent, /Hechos observados/);
  assert.match(observed.textContent, /It ran a tool\./);
  assert.deepEqual(observed.querySelectorAll('.as-chip').map(c => c.textContent), ['Event 12:00 tool ran']);
  assert.match(interp.textContent, /Interpretación del modelo/);
  assert.match(interp.textContent, /Probably a build\./);
  assert.deepEqual(interp.querySelectorAll('.as-chip').map(c => c.textContent), ['README.md', 'referencia desconocida']);
  assert.notEqual(interp.className, observed.className, 'interpretation is visibly styled as non-fact');
  assert.ok(interp.className.includes('as-nonfact'));
  assert.match(unavailable.textContent, /No disponible/);
  assert.match(unavailable.textContent, /No test results\./);
  assert.equal(app.pop.querySelector('.as-stale-label'), null);
});

test('model text, refs, labels and messages are rendered as literal text, never markup', async () => {
  const evil = '<img src=x onerror=alert(1)>';
  const app = await start({
    handlers: {
      assistant_preview: () => preview({ text: evil, refs: [{ ref: 'e1', kind: 'event', label: evil }] }),
      assistant_ask: () => answer({ observed: [{ text: evil + ' **bold**', refs: ['e1', evil] }], interpretation: [{ text: '**bold**', refs: [] }], unavailable: [evil], model: evil }),
    },
  });
  await app.ready();
  await app.click('as-btn-summary');
  const text = app.answerText();
  assert.ok(text.includes(evil + ' **bold**'), 'literal markup text');
  assert.ok(text.includes('**bold**'));
  assert.equal(app.text('as-preview'), evil);
  assert.ok(app.text('as-status').includes(evil), 'model name is literal text');
  assert.equal(walk(app.pop).filter(n => ['img', 'script', 'b'].includes(n.tag)).length, 0, 'no element is created from model text');
  assert.deepEqual(app.pop.querySelector('.as-g-observed').querySelectorAll('.as-chip').map(c => c.textContent), [evil, 'referencia desconocida']);
});

test('error messages are literal text too', async () => {
  const evil = '<img src=x onerror=alert(1)>';
  const app = await start({ handlers: { assistant_ask: () => { throw { code: 'provider', message: evil }; } } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.ok(app.text('as-status').includes(evil));
  assert.equal(walk(app.pop).filter(n => n.tag === 'img').length, 0);
});

test('a response for an older selection is discarded silently and the in-flight run is cancelled', async () => {
  const gate = deferred();
  const app = await start({ handlers: { assistant_ask: () => gate.promise } });
  await app.ready('/work/alpha');
  await app.click('as-btn-summary');
  await app.pick('/work/beta');
  assert.equal(app.named('assistant_cancel').length, 1, 'the abandoned run is cancelled in the backend');
  gate.resolve(answer({ observed: [{ text: 'ALPHA ANSWER', refs: [] }] }));
  await settle();
  assert.equal(app.pop.textContent.includes('ALPHA ANSWER'), false);
  assert.equal(app.pop.querySelector('.as-answer'), null);
  assert.doesNotMatch(app.text('as-status'), /Generando|Error|Cancelado/);
  assert.equal(app.q('as-btn-summary').disabled, false);
});

test('changing documents, description, excerpts or consent while generating discards the answer', async () => {
  for (const change of [
    app => app.docBox('README.md'),
    app => app.type('as-desc', 'changed'),
    app => app.tick('as-text'),
    app => app.tick('as-share', false),
  ]) {
    const gate = deferred();
    const app = await start({ handlers: { assistant_ask: () => gate.promise } });
    await app.ready();
    await app.click('as-btn-summary');
    await change(app);
    gate.resolve(answer({ observed: [{ text: 'OLD', refs: [] }] }));
    await settle();
    assert.equal(app.pop.textContent.includes('OLD'), false);
  }
});

test('a displayed answer is marked outdated when the project changes', async () => {
  const app = await start();
  await app.ready('/work/alpha');
  await app.click('as-btn-summary');
  assert.equal(app.pop.querySelector('.as-stale-label'), null);
  await app.pick('/work/beta');
  const ans = app.q('as-answer');
  assert.ok(ans.className.split(' ').includes('stale'));
  assert.match(app.q('as-stale-label').textContent, /Desactualizado: el contexto cambió/);
});

test('Clear marks the answer outdated, drops the preview, cancels a run and refreshes projects', async () => {
  const app = await start();
  await app.ready();
  await app.click('as-btn-summary');
  assert.equal(app.named('assistant_projects').length, 1);
  await app.clear();
  assert.equal(app.named('clear_events').length, 1);
  assert.ok(app.q('as-answer').className.split(' ').includes('stale'));
  assert.match(app.q('as-stale-label').textContent, /Desactualizado: el contexto cambió/);
  assert.equal(app.text('as-preview'), '');
  assert.equal(app.named('assistant_projects').length, 2, 'projects reloaded after clear');
  assert.equal(app.named('assistant_cancel').length, 0, 'nothing was running');

  const gate = deferred();
  const busy = await start({ handlers: { assistant_ask: () => gate.promise } });
  await busy.ready();
  await busy.click('as-btn-summary');
  await busy.clear();
  assert.equal(busy.named('assistant_cancel').length, 1);
  gate.resolve(answer({ observed: [{ text: 'AFTER CLEAR', refs: [] }] }));
  await settle();
  assert.equal(busy.pop.textContent.includes('AFTER CLEAR'), false);
});

test('a project that disappears after Clear is no longer selected', async () => {
  let list = PROJECTS;
  const app = await start({ handlers: { assistant_projects: () => list } });
  await app.ready('/work/alpha');
  list = [];
  await app.clear();
  assert.equal(app.q('as-project').value, '');
  assert.equal(app.q('as-btn-summary').disabled, true);
});

test('Cancel calls assistant_cancel only while generating, shows cancelled and ignores the late result', async () => {
  const gate = deferred();
  const app = await start({ handlers: { assistant_ask: () => gate.promise } });
  await app.ready();
  fire(app.q('as-btn-cancel'), 'click'); await settle();
  assert.equal(app.named('assistant_cancel').length, 0, 'idle Cancel does nothing');
  await app.click('as-btn-summary');
  assert.equal(app.q('as-btn-cancel').disabled, false);
  await app.click('as-btn-cancel');
  assert.equal(app.named('assistant_cancel').length, 1);
  assert.match(app.text('as-status'), /Cancelado/);
  assert.equal(app.q('as-btn-cancel').disabled, true);
  gate.resolve(answer({ observed: [{ text: 'LATE', refs: [] }] }));
  await settle();
  assert.equal(app.pop.textContent.includes('LATE'), false);
  assert.match(app.text('as-status'), /Cancelado/);
});

test('an answer whose context hash differs from the latest preview is marked outdated', async () => {
  const app = await start({ handlers: { assistant_ask: () => answer({ contextHash: 'other' }) } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.match(app.q('as-stale-label').textContent, /Desactualizado: el contexto cambió/);
  assert.ok(app.q('as-answer').className.split(' ').includes('stale'));
});

test('provider errors map to short messages without crashing, and a later ask still works', async () => {
  const expected = {
    busy: /ya hay otra solicitud/i, cancelled: /cancelado/i, timeout: /demasiado/i, tool_use: /herramientas/i,
    invalid_response: /válida/i, provider: /proveedor/i, consent: /compartir/i, unsupported: /no está disponible/i,
    no_context: /no hay contexto/i, oversize: /demasiado grande/i,
  };
  for (const [code, pattern] of Object.entries(expected)) {
    let fail = true;
    const app = await start({ handlers: { assistant_ask: () => { if (fail) throw { code, message: `detail for ${code}` }; return answer(); } } });
    await app.ready();
    await app.click('as-btn-summary');
    const status = app.text('as-status');
    assert.match(status, pattern, code);
    if (code !== 'cancelled') assert.ok(status.includes(`detail for ${code}`), `${code} message shown`);
    assert.equal(app.pop.querySelector('.as-answer'), null, `${code}: no answer`);
    assert.equal(app.q('as-btn-summary').disabled, false, `${code}: usable again`);
    assert.equal(app.q('as-btn-cancel').disabled, true);
    fail = false;
    await app.click('as-btn-summary');
    assert.match(app.answerText(), /It ran a tool\./, `${code}: next ask works`);
  }
});

test('non-object rejections and malformed answers do not crash the section', async () => {
  let mode = 'string';
  const app = await start({ handlers: { assistant_ask: () => { if (mode === 'string') throw 'boom'; return { requestId: 'x' }; } } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.match(app.text('as-status'), /boom/);
  mode = 'bad';
  await app.click('as-btn-summary');
  assert.equal(app.q('as-btn-summary').disabled, false);
  assert.ok(app.pop.querySelector('.as-answer'));
});

test('a preview failure is reported and never reaches the ask', async () => {
  const app = await start({ handlers: { assistant_preview: () => { throw { code: 'no_context', message: 'Nothing to share' }; } } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.equal(app.named('assistant_ask').length, 0);
  assert.match(app.text('as-status'), /Nothing to share/);
});

test('model, provider, context date and cached marker are shown; the OpenCode fallback is flagged with its reason', async () => {
  let reply = answer({ cached: true });
  const app = await start({ handlers: { assistant_ask: () => reply } });
  await app.ready();
  await app.click('as-btn-summary');
  let status = app.text('as-status');
  assert.match(status, /agy-model/);
  assert.match(status, /Antigravity/);
  assert.ok(status.includes(stamp(CTX_TS)));
  assert.match(status, /en caché/i);
  assert.doesNotMatch(status, /respaldo/i);

  reply = answer({ provider: 'opencode', model: 'oc/model', fallbackReason: 'AGY quota exhausted', cached: false });
  await app.click('as-btn-summary');
  status = app.text('as-status');
  assert.match(status, /OpenCode/);
  assert.match(status, /respaldo/i);
  assert.match(status, /AGY quota exhausted/);
  assert.doesNotMatch(status, /en caché/i);
  assert.ok(app.q('as-provider').className.split(' ').includes('fallback'));
});

test('dropped references are disclosed', async () => {
  const app = await start({ handlers: { assistant_ask: () => answer({ droppedRefs: 2 }) } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.match(app.answerText(), /2 referencias no verificables descartadas/);
});

test('projects reload each time the section opens and the Assistant status is shown', async () => {
  const app = await start({ handlers: { assistant_status: () => ({ available: false, model: null, agentReady: false, reason: 'AGY CLI not found', fallback: { enabled: false } }) } });
  await app.open();
  assert.match(app.pop.textContent, /AGY CLI not found/);
  await app.open(); // closes
  assert.equal(app.pop.hidden, true);
  await app.open();
  assert.equal(app.named('assistant_projects').length, 2);
});

test('the OpenCode fallback can only be requested when it is configured, and only by ticking it', async () => {
  const off = await start();
  await off.ready();
  assert.equal(off.q('as-fallback').hidden, true, 'hidden when no fallback is configured');
  await off.click('as-btn-summary');
  assert.ok(!('allowFallback' in off.named('assistant_ask')[0].args.req));
  const status = () => ({ available: true, model: 'agy-model', agentReady: true, fallback: { enabled: true, provider: 'opencode', model: 'prov/model' } });
  const on = await start({ handlers: { assistant_status: status } });
  await on.ready();
  assert.equal(on.q('as-fallback').hidden, false);
  assert.equal(on.q('as-fallback').checked, false, 'never ticked by default');
  assert.match(on.pop.textContent, /Permitir el respaldo de OpenCode si AGY no puede responder \(prov\/model\)/);
  await on.click('as-btn-summary');
  assert.ok(!('allowFallback' in on.named('assistant_ask')[0].args.req));
  await on.tick('as-fallback');
  await on.click('as-btn-summary');
  assert.equal(on.named('assistant_ask')[1].args.req.allowFallback, true);
});

test('an ask carries the previewed hash, and a stale refusal drops the preview so the next run previews again', async () => {
  let stale = true;
  const app = await start({ handlers: { assistant_ask: () => { if (stale) { stale = false; throw { code: 'stale', message: 'changed' }; } return answer(); } } });
  await app.ready();
  await app.click('as-btn-summary');
  assert.equal(app.named('assistant_ask')[0].args.req.expectedHash, 'h1');
  assert.match(app.pop.textContent, /El contexto cambió después de la vista previa\. Vuelve a previsualizarlo\./);
  assert.equal(app.answerText(), '');
  const previews = app.named('assistant_preview').length;
  await app.click('as-btn-summary');
  assert.equal(app.named('assistant_preview').length, previews + 1, 'previewed again before asking');
  assert.match(app.answerText(), /Hechos observados/i);
});
