// A fake MCP server over stdio for the tests of src/mcp. FAKE_MODE picks a misbehaviour:
//   (unset)  well-behaved           garbage  answers tools/list with a line that is not JSON
//   oversize answers tools/list with a 2 MiB line   exit  exits on tools/list   hang  never answers tools/call
const readline = require('node:readline');
const mode = process.env.FAKE_MODE || '';
const send = (m) => process.stdout.write(JSON.stringify(m) + '\n');
const tool = (name, description) => ({ name, description, inputSchema: { type: 'object', properties: {} }, annotations: { readOnlyHint: true } });
readline.createInterface({ input: process.stdin }).on('line', (line) => {
  let m;
  try { m = JSON.parse(line); } catch { return; }
  if (m.method === 'initialize') {
    return send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'fake', version: '0' } } });
  }
  if (m.method === 'tools/list') {
    if (mode === 'garbage') return process.stdout.write('this is not json\n');
    if (mode === 'oversize') return process.stdout.write('x'.repeat(2 * 1024 * 1024) + '\n');
    if (mode === 'exit') process.exit(3);
    if (!m.params || !m.params.cursor) {
      return send({ jsonrpc: '2.0', id: m.id, result: { tools: [tool('echo', 'x'.repeat(500))], nextCursor: 'page2' } });
    }
    return send({ jsonrpc: '2.0', id: m.id, result: { tools: [tool('env_names', 'lists env'), tool('pid', 'pid')] } });
  }
  if (m.method === 'tools/call') {
    if (mode === 'hang') return;
    const { name, arguments: args } = m.params;
    let text;
    if (name === 'echo') text = JSON.stringify(args);
    else if (name === 'env_names') text = JSON.stringify(Object.keys(process.env));
    else if (name === 'pid') text = String(process.pid);
    else return send({ jsonrpc: '2.0', id: m.id, error: { code: -32602, message: 'unknown tool ' + name } });
    return send({ jsonrpc: '2.0', id: m.id, result: { content: [{ type: 'text', text }], isError: false } });
  }
});
