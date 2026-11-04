const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

test('session pages and live snapshots', async () => {
  class Element {
    constructor() { this.children = []; this.textContent = ''; this.value = ''; this.hidden = false; this.listeners = {}; this.disabled = false; }
    addEventListener(name, fn) { this.listeners[name] = fn; }
    append(...nodes) { this.children.push(...nodes); }
    replaceChildren(...nodes) { this.children = nodes; }
    setAttribute() {}
    click() { return this.listeners.click?.(); }
  }
  const ids = ['sessions-toggle','sessions-panel','sessions-refresh','sessions-select','sessions-load','sessions-source','sessions-status','sessions-live'];
  const nodes = Object.fromEntries(ids.map(id => [id, new Element()]));
  let listener, resolveOld; const calls = [];
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'pi_session_list') return [{id:'one',parent:'root'}, {id:'two'}];
    if (args.sessionId === 'one') return new Promise(resolve => { resolveOld = resolve; });
    if (!args.cursor) return {content:'<first>',next:{offset:4,prefix_hash:'18446744073709551615'},eof:false,warnings:[]};
    return {content:' second',next:null,eof:true,warnings:[]};
  };
  const document = {getElementById: id => nodes[id], createElement: () => new Element()};
  vm.runInNewContext(fs.readFileSync('ui/pi-sessions.js','utf8'), {document, window:{__TAURI__:{core:{invoke},event:{listen:async (_, fn) => { listener = fn; }}}}, Map, String});
  await nodes['sessions-refresh'].click();
  nodes['sessions-select'].value = 'one'; const old = nodes['sessions-select'].listeners.change();
  nodes['sessions-select'].value = 'two'; await nodes['sessions-select'].listeners.change();
  resolveOld({content:'stale',eof:true,warnings:[]}); await old;
  assert.equal(nodes['sessions-source'].textContent, '<first>');
  await nodes['sessions-load'].click();
  assert.equal(nodes['sessions-source'].textContent, '<first> second');
  assert.equal(calls.at(-1)[1].cursor.prefix_hash, '18446744073709551615');
  const frame = {schema:'aether.pi-live/v1',observerId:'o',sessionId:'two',streamId:'s',sequence:1,kind:'tool',phase:'start',toolName:'shell',text:'<old>',truncated:false};
  listener({payload:frame}); listener({payload:{...frame,sequence:2,phase:'update',text:'<new>'}}); listener({payload:{...frame,text:'backward'}});
  assert.match(nodes['sessions-live'].children[0].textContent, /<new>/);
  assert.doesNotMatch(nodes['sessions-live'].children[0].textContent, /old|backward/);
  listener({payload:{...frame,sequence:3,kind:'session',phase:'shutdown'}});
  assert.match(nodes['sessions-live'].textContent, /cobertura/i);
});
