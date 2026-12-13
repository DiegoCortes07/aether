// Local stdio responder. No filesystem, accounts, subprocesses or tools.
const send = message => process.stdout.write(JSON.stringify(message) + '\n');
const notify = (method, params, id) => send({ method, params, id });
let initialized = false, n = 0, pending = null;
const idle = () => process.exit(0);
let timer = setTimeout(idle, 60000);
require('node:readline').createInterface({input:process.stdin}).on('line', line => {
  timer.refresh();
  const { id, method, params, result } = JSON.parse(line);
  const reply = value => send({id, result:value});
  if (method === 'initialize') return reply({userAgent:'synthetic'});
  if (method === 'initialized') { initialized = true; return; }
  if (!initialized) process.exit(2);
  if (method === 'thread/start' || method === 'thread/resume') {
    if (params.sandbox !== 'read-only' || params.approvalPolicy !== 'never') process.exit(3);
    if (params.threadId && params.threadId !== 'exact') return send({id,error:{code:-1}});
    if (method === 'thread/resume') n = 1;
    return reply({thread:{id:'exact'}});
  }
  if (method === 'turn/interrupt') return process.exit(0);
  if (method === 'turn/start') {
    if (params.threadId !== 'exact' || params.sandboxPolicy.type !== 'readOnly' || params.approvalPolicy !== 'never') process.exit(4);
    const turnId = 'turn-' + (++n);
    const scope = {threadId:'exact', turnId};
    reply({turn:{id:turnId}});
    const input = params.input[0].text;
    if (input === 'exit') process.exit(5);
    if (input === 'stall' || input === 'cancel') return;
    if (input === 'flood') {
      for(let i = 0; i < 140; i++) notify('item/started', scope);
      return;
    }
    notify('turn/completed', {threadId:'exact', turn:{id:'old',status:'completed'}});
    notify('item/agentMessage/delta', {...scope, turnId:'old', delta:'stale'});
    notify('item/agentMessage/delta', {...scope, threadId:'elsewhere', delta:'wrong'});
    pending = scope;
    return notify('item/commandExecution/requestApproval', scope, 1000+n);
  }
  if (!pending || id !== 1000+n || result?.decision !== 'decline') process.exit(6);
  const total = {inputTokens:n*100, cachedInputTokens:n*40, outputTokens:n*2};
  for (let i=0;i<2;i++) notify('thread/tokenUsage/updated', {...pending, tokenUsage:{total}});
  notify('item/agentMessage/delta', {...pending, delta:'ok'});
  notify('turn/completed', {threadId:'exact',turn:{id:pending.turnId,status:'completed'}});
  pending = null;
});
