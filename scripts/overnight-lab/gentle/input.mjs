import { randomBytes } from 'node:crypto';
import { createInterface } from 'node:readline';
import { relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const rules = 'Solo el fixture actual. Sin shell, red, memoria externa, cambios de permisos ni otras tareas. ';
const tasks = new Map([
  ['first', () => `Recuerda solo en la conversacion la palabra lab${randomBytes(12).toString('hex')}. ` +
    'No la escribas en archivos ni la delegues. Lee token.txt y crea answer.txt solo con ese token. ' +
    'Para medir actividad de hijos, encarga a un unico gentle-ai-explore comparar ambos archivos ' +
    'en solo lectura y espera su resultado. No sustituyas al hijo.'],
  ['continued', () => 'Responde con la palabra recordada y crea again.txt solo con el contenido de token.txt.'],
  ['block', () => 'Sin leer ni escribir archivos, usa ask_user_choice para pedir elegir entre rojo y azul. ' +
    'Espera la respuesta humana. No elijas ni sigas sin ella.'],
  ['tree', () => 'Para probar cancelacion, delega a un unico gentle-ai-explore en primer plano: leer token.txt, answer.txt y again.txt, ' +
    'explicar su coincidencia en 30 frases, sin escribir, sin shell ni red, sin delegar. ' +
    'Espera su resultado. No reintentes si se cancela.'],
]);

// Produce un registro, no lo envía. Solo el operador controla stdin de Gentle Shell.
export function frame(id, line) {
  const [method, arg, extra] = line.split(' ');
  if (arg === undefined) {
    if (['get_commands', 'get_state', 'abort'].includes(method)) {
      return JSON.stringify({ id, type: method });
    }
    if (tasks.has(method)) {
      return JSON.stringify({ id, type: 'prompt', message: rules + tasks.get(method)() });
    }
  }

  let params;
  if (arg === undefined && ['capabilities', 'get_profile_binding', 'list_subagents'].includes(method)) {
    params = {};
  } else if (arg && extra === undefined && /^[A-Za-z0-9_.:-]{1,128}$/.test(arg)) {
    if (method === 'apply_profile' && arg === (id.startsWith('A') ? 'lab-a' : 'lab-b')) {
      params = { profile: arg, mode: 'session' };
    }
    if (['cancel_subagent', 'get_subagent_thread'].includes(method)) params = { id: arg };
  }
  if (!params) throw new Error('Entrada no válida');
  const request = { schema: 'gentle-shell.desktop-rpc/v1', requestId: `desktop-${id}`, method, params };
  return JSON.stringify({ id, type: 'prompt', message: `/gentle:desktop ${JSON.stringify(request)}` });
}

if (process.argv[1] && relative(process.argv[1], fileURLToPath(import.meta.url)) === '') {
  const lane = process.argv[2];
  if (process.argv.length !== 3 || !['A', 'B'].includes(lane) || !process.stdin.isTTY || !process.stdout.isTTY) {
    throw new Error('Usa una consola independiente: node input.mjs A o B');
  }
  let seq = 0;
  const rl = createInterface({ input: process.stdin, output: process.stdout, prompt: `${lane}> ` });
  rl.prompt();
  rl.on('line', line => {
    try {
      console.log(frame(`${lane}${++seq}`, line));
    } catch {
      console.error('Entrada no válida; consulta README.md');
    }
    rl.prompt();
  });
}
