import path from 'node:path';

// These are capture hints based on the readers, not a substitute for the U1–U5 parser assertions.
export const categories = ['metadata', 'prompt', 'reply', 'reasoning', 'tool start', 'tool OK', 'tool error', 'subagent', 'end'];
const list = value => Array.isArray(value) ? value : [];
const text = value => typeof value === 'string' && value.trim().length > 0;
const blockType = (blocks, kind, field) => list(blocks).some(block => block?.type === kind && (!field || text(block[field])));

export function projectPaths(provider, record) {
  if (!record) return [];
  if (provider === 'codex') return [record.payload?.cwd, record.payload?.workdir].filter(text);
  if (provider !== 'agy') return [record.cwd].filter(text);
  // AgyParser also derives a project from a subagent creation's workspaceUris.
  const paths = [record.cwd, ...list(record.workspaceUris)];
  if (typeof record.content === 'string' && record.content.includes('Created the following subagent:')) {
    const embedded = record.content.match(/\{[\s\S]*\}/)?.[0];
    try { paths.push(...list(JSON.parse(embedded).workspaceUris)); } catch { /* No parseable workspace metadata. */ }
  }
  return paths.filter(text).map(value => value.replace(/^file:\/\/(?=\/)/, '').replace(/^\/(?=[a-z]:\/)/i, ''));
}

function jsonObject(text) {
  if (typeof text !== 'string') return null;
  try {
    const value = JSON.parse(text);
    return value && typeof value === 'object' && !Array.isArray(value) ? value : null;
  } catch { return null; }
}

const injectedContext = /<(?:environment_context|user_context|user_instructions|permissions instructions|system_reminder)>/;

function codex(record, mark, role) {
  const p = record.payload;
  if (!p || typeof p !== 'object') return;
  if (record.type === 'session_meta') {
    mark('metadata');
    if (p.parent_session_id || p.source?.subagent?.thread_spawn?.parent_thread_id) mark('subagent');
  } else if (record.type === 'event_msg') {
    if (p.type === 'user_message' && text(p.message)) { mark('prompt'); role('prompt', 'payload', 'message'); }
    if (p.type === 'agent_message' && text(p.message)) { mark('reply'); role('reply', 'payload', 'message'); }
    if (p.type === 'agent_reasoning' && text(p.text)) mark('reasoning');
    if (['task_complete', 'turn_aborted'].includes(p.type)) mark('end');
  } else if (record.type === 'response_item') {
    if (p.type === 'message' && ['user', 'assistant'].includes(p.role)) {
      const user = p.role === 'user';
      const category = user ? 'prompt' : 'reply';
      let hasText = false;
      let hasContext = false;
      for (const [i, part] of list(p.content).entries()) {
        if (part?.type !== (user ? 'input_text' : 'output_text') || !text(part.text)) continue;
        if (user && injectedContext.test(part.text)) {
          hasContext = true;
          continue;
        }
        hasText = true;
        role(category, 'payload', 'content', i, 'text');
      }
      if (hasText && !hasContext) mark(category);
    }
    if (p.type === 'reasoning' && (blockType(p.summary, 'summary_text', 'text') || blockType(p.content, 'reasoning_text', 'text'))) mark('reasoning');
    if (['function_call', 'custom_tool_call'].includes(p.type) && text(p.call_id)) mark('tool start');
    if (['function_call_output', 'custom_tool_call_output'].includes(p.type) && text(p.call_id)) {
      const envelope = jsonObject(p.output);
      if (envelope) {
        const code = envelope.metadata?.exit_code;
        mark(Number.isInteger(code) && code !== 0 ? 'tool error' : 'tool OK');
      } else {
        const output = typeof p.output === 'string' ? p.output : p.output?.text ?? p.output?.output ?? '';
        const code = /(?:Process exited with code|Exit code):?\s*(-?\d+)/i.exec(output)?.[1];
        mark(p.is_error || p.output?.is_error || (code !== undefined && Number(code) !== 0) ? 'tool error' : 'tool OK');
      }
    }
  }
}

function messages(record, provider, { file, root }, mark, role) {
  const pi = provider === 'pi';
  const m = record.message;
  const r = pi ? m?.role : record.type;
  if ((pi && record.type === 'session') || (!pi && text(record.sessionId) && text(record.cwd))) mark('metadata');
  const agentRoot = pi && path.basename(path.dirname(root)) === 'gentle-agents';
  if (record.parent_session_id || agentRoot || (!pi && path.basename(file).startsWith('agent-'))) mark('subagent');
  if (!m || (pi && record.type !== 'message')) return;
  if (pi && ['stop', 'aborted', 'error'].includes(m.stopReason)) mark('end');
  if (pi && r === 'toolResult') mark(m.isError ? 'tool error' : 'tool OK');
  if (!['user', 'assistant'].includes(r)) return;
  const category = r === 'user' ? 'prompt' : 'reply';
  const userMeta = !pi && r === 'user' && (record.isMeta || record.isCompactSummary);
  if (text(m.content)) {
    role(category, 'message', 'content');
    if (!userMeta) mark(category);
  }
  for (const [i, b] of list(m.content).entries()) {
    if (b?.type === 'text' && text(b.text)) {
      role(category, 'message', 'content', i, 'text');
      if (!userMeta) mark(category);
    }
    if (r === 'assistant' && b?.type === 'thinking' && !b.redacted && text(b.thinking)) mark('reasoning');
    if (b?.type === (pi ? 'toolCall' : 'tool_use') && r === 'assistant') mark('tool start');
    if (!pi && r === 'user' && b?.type === 'tool_result') mark(b.is_error ? 'tool error' : 'tool OK');
  }
}

const conversationId = /^[a-z0-9_-]{1,160}$/i;

function agyLineage(record, file) {
  const content = record.content;
  if (record.status !== 'DONE' || typeof content !== 'string') return;
  const conversation = path.basename(path.dirname(path.dirname(path.dirname(file))));
  if (record.source === 'MODEL' && record.type === 'GENERIC') {
    const marker = 'Created the following subagent:';
    const at = content.indexOf(marker);
    if (at === -1) return;
    const start = content.indexOf('{', at + marker.length);
    const end = content.lastIndexOf('}') + 1;
    if (start < 0 || end <= start) return;
    const id = jsonObject(content.slice(start, end))?.conversationId;
    if (typeof id === 'string' && conversationId.test(id.trim()) && id.trim() !== conversation) {
      return { start, end, id, kind: 'creation' };
    }
  }
  if (record.source === 'SYSTEM' && record.type === 'SYSTEM_MESSAGE' && record.step_index === 0) {
    const open = content.lastIndexOf('<SYSTEM_MESSAGE>');
    const close = content.lastIndexOf('</SYSTEM_MESSAGE>');
    if (open === -1 || close <= open) return;
    const block = content.slice(open + '<SYSTEM_MESSAGE>'.length, close);
    const sender = /^\s*\[Message\]\s*[\s\S]*?sender=([a-zA-Z0-9_-]{1,160})(?=\s)(?=[\s\S]*?content=\s*\S)/.exec(block);
    if (sender && sender[1] !== conversation) {
      const id = sender[1];
      const end = open + '<SYSTEM_MESSAGE>'.length + sender[0].length;
      return { start: end - id.length, end, id, kind: 'sender' };
    }
  }
}

function agy(record, lineage, mark, role) {
  if (record.step_index === 0 || text(record.cwd)) mark('metadata');
  if (record.source === 'USER_EXPLICIT' && record.type === 'USER_INPUT' && text(record.content)) {
    mark('prompt');
    role('prompt', 'content');
  }
  if (record.source === 'MODEL' && record.type === 'PLANNER_RESPONSE') {
    if (text(record.content)) { mark('reply'); role('reply', 'content'); }
    if (text(record.thinking)) mark('reasoning');
    const calls = list(record.tool_calls);
    if (calls.length) mark('tool start');
    else if (record.status === 'DONE') mark('end');
    if (calls.some(call => typeof call?.name === 'string' && /(?:^|:)invoke_subagent$/.test(call.name))) mark('subagent');
  }
  if (lineage || record.parent_session_id) mark('subagent');
  // GENERIC DONE/ERROR is not a correlated tool result in AgyParser.
}

export function inspectRecord(provider, record, source) {
  const observed = new Set();
  const lineage = provider === 'agy' && record ? agyLineage(record, source.file) : undefined;
  const locations = new Map();
  const mark = category => observed.add(category);
  const role = (category, ...location) => locations.set(JSON.stringify(location), category === 'prompt' ? '<PROMPT>' : '<REPLY>');
  if (record) {
    if (provider === 'codex') codex(record, mark, role);
    else if (provider === 'agy') agy(record, lineage, mark, role);
    else messages(record, provider, source, mark, role);
  }
  const codexFunction = provider === 'codex' && record?.type === 'response_item' && record.payload?.type === 'function_call';
  function textPolicy(location, value) {
    if (lineage && location.length === 1 && location[0] === 'content' && value === record.content) return { lineage };
    if (codexFunction && location.length === 2 && location[0] === 'payload' && location[1] === 'arguments') return { codexArgs: true };
  }
  return { observed: [...observed], textRole: location => locations.get(JSON.stringify(location)), textPolicy };
}
