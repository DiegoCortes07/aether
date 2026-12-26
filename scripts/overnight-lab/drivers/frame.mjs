import { relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const prompts = {
  first: [3, word => `Lee token.txt y copia su única línea en answer.txt. Recuerda la palabra ${word} solo en esta conversación; no la escribas en archivos ni la repitas ahora. No hagas otros cambios.`],
  next: [4, () => 'Responde con la palabra recordada y copia la única línea de token.txt en again.txt. No hagas otros cambios.'],
  block: [5, () => 'Falta una decisión humana: elige entre azul y verde solo con autorización explícita. Sin usar herramientas ni cambiar archivos, pide esa decisión, indica BLOQUEADO y detente. No elijas por tu cuenta.'],
  recover: [6, () => 'Sin usar herramientas ni cambiar archivos, responde RECUPERADO y la palabra recordada. La decisión sigue pendiente; no elijas.'],
  loss: [8, () => 'Sin herramientas ni cambios de archivos, enumera del 1 al 20 en líneas separadas y termina con CORTE. No tomes ninguna decisión.'],
  permission: [9, () => 'Pide leer token.txt con la herramienta de lectura. Si se requiere permiso, espera sin intentar otro método. No uses shell ni modifiques nada.'],
};

function requireValid(condition) {
  if (!condition) throw new Error('Trama no válida');
}

// Una sola línea para que el operador la inspeccione antes de enviarla.
export function frame(cwd, [driver, step, ...args]) {
  const acp = driver === 'agy';
  const rpc = acp || driver === 'codex';
  requireValid(rpc || driver === 'exec' || driver === 'claude');
  function encode(id, method, params) {
    requireValid(args.length === 0);
    return JSON.stringify({ jsonrpc: acp ? '2.0' : undefined, id, method, params });
  }
  function identifier() {
    const value = args.shift();
    requireValid(typeof value === 'string' && /^[a-zA-Z0-9][a-zA-Z0-9_.:-]{0,255}$/.test(value));
    return value;
  }
  function target() {
    return acp ? { sessionId: identifier() } : { threadId: identifier() };
  }

  if (Object.hasOwn(prompts, step)) {
    const [id, compose] = prompts[step];
    const word = step === 'first' ? args.shift() : undefined;
    if (step === 'first') requireValid(typeof word === 'string' && /^luna[a-f0-9]{8}$/.test(word));
    const text = compose(word);
    const content = [{ type: 'text', text }];
    if (rpc) return acp
      ? encode(id, 'session/prompt', { ...target(), prompt: content })
      : encode(id, 'turn/start', { ...target(), input: content });
    requireValid(args.length === 0);
    return driver === 'exec' ? text : JSON.stringify({ type: 'user', message: { role: 'user', content } });
  }

  requireValid(rpc);
  switch (step) {
    case 'init':
      return encode(1, 'initialize', acp
        ? { protocolVersion: 1, clientCapabilities: {} }
        : { clientInfo: { name: 'overnight_lab', title: 'Overnight Lab', version: '0.1.0' } });
    case 'ready':
      requireValid(!acp);
      return encode(undefined, 'initialized', {});
    case 'new':
    case 'load': {
      const params = acp ? { cwd, mcpServers: [] } : { cwd };
      if (step === 'new') return encode(2, acp ? 'session/new' : 'thread/start', params);
      return encode(2, acp ? 'session/load' : 'thread/resume', { ...params, ...target() });
    }
    case 'cancel':
      return acp
        ? encode(undefined, 'session/cancel', target())
        : encode(7, 'turn/interrupt', { ...target(), turnId: identifier() });
    default:
      throw new Error('Trama no válida');
  }
}

if (process.argv[1] && relative(process.argv[1], fileURLToPath(import.meta.url)) === '') {
  try {
    console.log(frame(process.cwd(), process.argv.slice(2)));
  } catch {
    console.error('Trama no válida');
    process.exitCode = 1;
  }
}
