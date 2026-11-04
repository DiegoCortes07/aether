const {test}=require('node:test');
const assert=require('node:assert/strict');
const {label}=require('./aether-identity.js');

test('same-project scene labels identify provider and a short session without changing identifiers',()=>{
  const claude={agent:'Claude Code',project:'same-project',sessionId:'00000000-0000-4000-8000-111111111111',id:'card-one'};
  const codex={agent:'Codex',project:'same-project',sessionId:'00000000-0000-4000-8000-222222222222',id:'card-two'};
  const second={...claude,sessionId:codex.sessionId};
  const before=JSON.stringify([claude,codex,second]);
  assert.equal(label(claude),'Claude Code #11111111 · same-project');
  assert.equal(label(codex),'Codex #22222222 · same-project');
  assert.equal(new Set([label(claude),label(codex),label(second)]).size,3);
  assert.equal(label({...claude,source:'gentle-shell'}),'Pi / Claude Code #11111111 · same-project');
  assert.equal(JSON.stringify([claude,codex,second]),before);
});
