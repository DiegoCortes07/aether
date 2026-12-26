const schema = 'gentle-shell.desktop-rpc/v1';
const text = value => typeof value === 'string' && value.trim() !== '';
function requireFact(condition) {
  if (!condition) throw new Error('Invalid protocol evidence');
}

// One isolated lane. Preserve earlier observations but stop attributing new
// facts after a contradiction: untagged run events cannot repair correlation.
export function createWitness(driver) {
  if (driver !== 'gentle') throw new Error('Unsupported witness');
  const facts = {
    identity: false, first: false, continuation: false, blocked: false, cancelled: false, incident: false,
    profileApplied: false, profileBound: false, childCompleted: false, childCancelled: false,
    parentAborted: false, cancellationListed: false, recalled: false, foreignRejected: false,
  };
  const requests = new Map();
  const seen = new Set();
  const steps = new Set();
  let sessionId, sessionFile, apply, turn, word;
  let outstanding = 0;

  function observe(fn) {
    return (...args) => {
      if (facts.incident) return;
      try { fn(...args); } catch { facts.incident = true; }
    };
  }

  function sent(step, { id, type, message }) {
    requireFact(text(id) && !requests.has(id));
    const request = { step, type };
    requests.set(id, request);
    outstanding++;
    if (['first', 'continued', 'block', 'tree'].includes(step)) {
      requireFact(type === 'prompt' && !turn && !steps.has(step));
      if (step === 'first') {
        word = message.match(/\blab[0-9a-f]{24}\b/)?.[0];
        requireFact(word);
      }
      if (step === 'continued') requireFact(facts.first && !message.includes(word));
      steps.add(step);
      turn = request;
      turn.identified = facts.identity;
    } else if (type === 'prompt') {
      requireFact(message.startsWith('/gentle:desktop '));
      const body = JSON.parse(message.slice('/gentle:desktop '.length));
      requireFact(body.schema === schema && body.method === step && body.requestId === `desktop-${id}`);
      request.desktop = true;
      outstanding++; // Desktop response in addition to the outer prompt receipt.
      request.params = body.params;
      if (step === 'apply_profile') {
        requireFact(!apply && body.params.mode === 'session' && text(body.params.profile));
        apply = request;
      }
      if (step === 'get_profile_binding') request.afterApply = facts.profileApplied;
      requireFact(step !== 'cancel_subagent'); // rescue is not propagation
      if (step === 'list_subagents') request.afterAbort = turn?.aborting;
    } else {
      requireFact(type === step);
      if (step === 'get_state' && turn?.settled) request.finished = turn;
      if (step === 'abort') {
        requireFact(turn?.started && !turn.settled && !turn.aborting);
        requireFact(turn.step === 'tree' ? turn.running : turn.step === 'block' && facts.blocked);
        turn.aborting = true;
        request.target = turn;
      }
    }
  }

  function state(request, data) {
    requireFact(text(data.sessionId) && text(data.sessionFile));
    sessionId ??= data.sessionId;
    sessionFile ??= data.sessionFile;
    requireFact(sessionId === data.sessionId && sessionFile === data.sessionFile);
    facts.identity = true;
    if (!request.finished) return;
    requireFact(request.finished === turn && data.isStreaming === false && data.pendingMessageCount === 0);
    if (!turn.aborting) requireFact(!turn.child || turn.terminal);
    if (turn.identified && turn.step === 'first') facts.first = true;
    if (turn.identified && turn.step === 'continued') {
      facts.continuation = true;
      facts.recalled = turn.recalled;
    }
    turn.idle = true;
    if (!turn.aborting) turn = undefined;
  }

  function response({ id, command, success, data }) {
    const r = requests.get(id);
    requireFact(r && !r.ack && success === true && command === r.type);
    if (command === 'prompt') {
      requireFact(data.disposition === (r.desktop ? 'handled' : 'started'));
    }
    if (command === 'get_state') state(r, data);
    if (command === 'abort') r.target.abortAck = true;
    r.ack = true;
    outstanding--;
    if (r.desktop) reconcile(r);
  }

  function reconcile(r) {
    if (!r.ack || !r.domain) return;
    if (r === apply && r.event) facts.profileApplied = true;
    if (r.afterApply) facts.profileBound = true;
    if (r.listed) facts.cancellationListed = true;
    if (r.foreign) facts.foreignRejected = true;
  }

  function matchesProfile(data) {
    return apply && data.mode === 'session' && data.profile === apply.params.profile;
  }

  function desktop({ schema: version, kind, event, requestId, ok, data, error }) {
    requireFact(version === schema);
    if (kind === 'event') {
      requireFact(text(event));
      if (event === 'profile_applied') {
        requireFact(matchesProfile(data) && data.source === 'desktop' && !apply.event);
        apply.event = true;
        reconcile(apply);
      }
      return;
    }
    requireFact(kind === 'response' && requestId.startsWith('desktop-'));
    const r = requests.get(requestId.slice('desktop-'.length));
    requireFact(r?.desktop && !r.domain);
    // B intentionally queries A's foreign ID. Ownership is checked by the operator.
    r.foreign = r.step === 'get_subagent_thread' && !seen.has(r.params.id);
    if (r.foreign) requireFact(ok === false && error?.code === 'not_found');
    else requireFact(ok === true && data && typeof data === 'object' && !Array.isArray(data));
    if (r === apply) requireFact(matchesProfile(data) && data.status === 'applied');
    if (r.afterApply) {
      requireFact(data.kind === 'explicit' && data.origin === 'session' && data.profile === apply.params.profile);
    }
    if (r.step === 'list_subagents') {
      requireFact(Array.isArray(data.agents));
      r.listed = r.afterAbort && turn?.child && data.agents.some(a => a.id === turn.child && a.status === 'cancelled');
    }
    r.domain = true;
    outstanding--;
    reconcile(r);
  }

  function activity({ schema, tasks }) {
    requireFact(schema === 'gentle-agents.activity/v1' && Array.isArray(tasks));
    const ids = new Set();
    for (const { summary: { id, status, agent } } of tasks) {
      requireFact(text(id) && text(agent) && !ids.has(id));
      ids.add(id);
      requireFact(['queued', 'running', 'waiting', 'completed', 'cancelled'].includes(status));
      const fresh = !seen.has(id);
      seen.add(id);
      if (!turn?.started || !turn.ack || !['first', 'tree'].includes(turn.step)) continue;
      if (fresh && !turn.settled && ['queued', 'running'].includes(status)) {
        requireFact(!turn.child && agent === 'gentle-ai-explore');
        turn.child = id;
      }
      if (turn.child !== id) continue;
      requireFact(agent === 'gentle-ai-explore' && (!turn.terminal || turn.terminal === status));
      if (status === 'completed' || status === 'cancelled') {
        if (!turn.terminal) {
          requireFact(turn.running && (turn.step === 'first' ? status === 'completed' :
            turn.aborting && status === 'cancelled'));
          turn.terminal = status;
          if (turn.step === 'first') facts.childCompleted = true;
          else facts.childCancelled = true;
        }
      }
      turn.running = status === 'running';
    }
    if (turn?.child && !ids.has(turn.child)) turn.running = false;
  }

  function ui({ method, id, options, widgetKey, widgetLines }) {
    if (method === 'select') {
      requireFact(turn?.step === 'block' && turn.started && turn.ack && !turn.aborting && !facts.blocked && text(id));
      requireFact(Array.isArray(options) && options.every(text));
      const labels = options.at(-1) === 'Type your answer' ? options.slice(0, -1) : options;
      requireFact(labels.length === 2 && labels.map(label => label.toLowerCase()).sort().join(',') === 'azul,rojo');
      facts.blocked = true;
    } else if (['gentle-agents', 'gentle-desktop-rpc'].includes(widgetKey)) {
      requireFact(method === 'setWidget' && Array.isArray(widgetLines) && widgetLines.length === 1);
      requireFact(text(widgetLines[0]));
      const body = JSON.parse(widgetLines[0]);
      if (widgetKey === 'gentle-agents') activity(body);
      else desktop(body);
    } else if (['confirm', 'input', 'editor'].includes(method)) requireFact(false);
  }

  function received(record) {
    requireFact(text(record.type));
    switch (record.type) {
      case 'response': return response(record);
      case 'extension_ui_request': return ui(record);
      case 'agent_start':
        requireFact(turn && !turn.started);
        turn.started = true;
        break;
      case 'message_end':
        requireFact(record.message.stopReason !== 'error' && (!record.message.isError || turn?.aborting));
        break;
      case 'tool_execution_end':
        requireFact(!record.isError || turn?.aborting);
        break;
      case 'agent_end': {
        requireFact(turn?.started && !turn.settled && !turn.ended && record.willRetry === false);
        requireFact(!record.messages.some(message => message.stopReason === 'error'));
        const last = record.messages.findLast(message => message.role === 'assistant');
        requireFact(turn.aborting || last?.stopReason === 'stop');
        if (turn.step === 'continued') {
          turn.recalled = Boolean(last?.content?.some(part => part.type === 'text' &&
            text(part.text) && part.text.split(/[^\p{L}\p{N}_]+/u).includes(word)));
        }
        turn.ended = true;
        break;
      }
      case 'agent_settled':
        requireFact(turn?.started && turn.ack && !turn.settled);
        if (turn.aborting) {
          requireFact(record.aborted === true);
          facts.parentAborted = true;
        } else requireFact(turn.ended && record.aborted === false && ['first', 'continued'].includes(turn.step));
        turn.settled = true;
        break;
      case 'error': case 'auto_retry_start': requireFact(false);
    }
  }

  function snapshot() {
    const pending = outstanding !== 0 || Boolean((turn && !turn.idle) || (apply && !apply.event) ||
      (turn?.child && !turn.terminal));
    return { ...facts, pending, cancelled: Boolean(facts.parentAborted && turn?.abortAck && facts.childCancelled) };
  }
  return { sent: observe(sent), received: observe(received), snapshot };
}
