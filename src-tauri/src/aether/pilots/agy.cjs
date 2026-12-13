// Minimal local ACP peer. It cannot run tools or access an account.
const send = message => process.stdout.write(JSON.stringify({jsonrpc:'2.0', ...message})+'\n');
const update = (sessionId, text) => send({method:'session/update', params:{sessionId,
  update:{sessionUpdate:'agent_message_chunk', content:{type:'text', text}}}});
let sessionId, previous, turn, count=0;
const idle = setTimeout(() => process.exit(0), 60000);
require('node:readline').createInterface({input:process.stdin}).on('line', line => {
  idle.refresh();
  const {id, method, params, result} = JSON.parse(line);
  const reply = result => send({id,result});
  if (method === 'initialize') return reply({protocolVersion:1,agentCapabilities:{loadSession:true}});
  if (method === 'session/new' || method === 'session/load') {
    if (params.mcpServers.length) process.exit(3);
    previous = sessionId;
    sessionId = params.sessionId || 'fixture-'+(++count);
    if (method === 'session/new') return reply({sessionId});
    if (sessionId === 'unknown') return send({id,error:{code:-1}});
    send({method:'session/update', params:{sessionId,update:{sessionUpdate:'tool_call',toolCallId:'old'}}});
    if (sessionId !== 'missing-replay') update(sessionId === 'wrong-scope' ? 'other' : sessionId, 'historical');
    return reply({});
  }
  if (method === 'session/cancel') process.exit(0);
  if (method === 'session/prompt') {
    if (params.sessionId !== sessionId) process.exit(4);
    const input = params.prompt[0].text;
    if (input === 'exit' || input === 'never send') process.exit(5);
    if (input === 'stall' || input === 'cancel') return;
    if (input === 'overflow') return update(sessionId,'x'.repeat(9000));
    if (input !== 'local handoff') process.exit(6);
    turn = id;
    if (previous) update(previous, 'old data');
    return send({id:1000+id,method:'session/request_permission',params:{sessionId,options:[]}});
  }
  if (id !== 1000+turn || result?.outcome?.outcome !== 'cancelled') process.exit(7);
  update(sessionId, 'current');
  send({id:turn,result:{stopReason:'end_turn',usage:{outputTokens:2}}});
});
