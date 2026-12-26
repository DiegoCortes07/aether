// Private pipes only. One case per process. Never launch a CLI or echo a provider record.
import { once } from 'node:events';
import { createWitness as gentle } from './gentle/witness.mjs';
import { createWitness as native } from './drivers/witness.mjs';

const usage = `Uso: node observe.mjs gentle|claude|codex|exec|agy
Por stdin: un registro JSON por línea (UTF-8, LF o CRLF, máximo 4 MiB).
  {"step":"first","wire":"..."}     Petición enviada; session para Claude o exec al retomar.
  {"incoming":"..."}                Línea de salida JSON del ejecutor.
  {"exit":0}                        Código observado tras drenar la salida del proceso.
Por stdout: solo indicadores y contadores. Un código 0 no acredita la entrega.
No guardes la entrada. Consulta OBSERVAR.md para los límites y el procedimiento.`;

function requireValid(valid) {
  if (!valid) throw new Error('invalid');
}

// Split on LF, never on Unicode paragraph separators inside provider strings.
async function* records(input) {
  const decoder = new TextDecoder('utf-8', { fatal: true });
  const limit = 4 * 1024 * 1024;
  let parts = [];
  let bytes = 0;
  let total = 0;
  for await (const chunk of input) {
    total += chunk.length;
    requireValid(total <= 64 * 1024 * 1024);
    let start = 0;
    while (start < chunk.length) {
      const end = chunk.indexOf(10, start);
      const part = chunk.subarray(start, end === -1 ? chunk.length : end);
      bytes += part.length;
      requireValid(bytes <= limit);
      parts.push(part);
      if (end === -1) break;
      yield JSON.parse(decoder.decode(Buffer.concat(parts, bytes)));
      bytes = 0;
      parts = [];
      start = end + 1;
    }
  }
  requireValid(bytes === 0);
}

function object(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function decode(line) {
  requireValid(typeof line === 'string' && !/[\r\n]/.test(line));
  const value = JSON.parse(line);
  requireValid(object(value));
  return value;
}

function observe(driver) {
  const witness = driver === 'gentle' ? gentle(driver) : native(driver);
  const steps = new Set(driver === 'gentle'
    ? ['get_state', 'get_commands', 'capabilities', 'apply_profile', 'get_profile_binding',
      'list_subagents', 'get_subagent_thread', 'cancel_subagent', 'first', 'continued', 'block', 'tree', 'abort']
    : ['first', 'next', 'recover', 'block', 'permission', 'loss']);
  if (driver === 'agy' || driver === 'codex') {
    for (const step of ['init', 'new', 'load', 'cancel']) steps.add(step);
    if (driver === 'codex') steps.add('ready');
  }
  let sent = 0, received = 0, exits = 0;
  let sentAtExit = 0, receivedAtExit = 0;
  let abnormal = false;
  return row => {
    requireValid(object(row) && sent + received + exits < 10000);
    const keys = Object.keys(row).sort().join(',');
    if (keys === 'exit') {
      requireValid(Number.isSafeInteger(row.exit) && (sent > sentAtExit || received > receivedAtExit));
      abnormal ||= row.exit !== 0 || sent === sentAtExit || received === receivedAtExit;
      exits++;
      sentAtExit = sent;
      receivedAtExit = received;
    } else if (keys === 'incoming') {
      witness.received(decode(row.incoming));
      received++;
    } else {
      requireValid(keys === 'step,wire' || keys === 'session,step,wire');
      requireValid(steps.has(row.step));
      // A new process must not silently replace the active one in this capture.
      if (driver === 'exec' || driver === 'claude') requireValid(sent === sentAtExit);
      if (driver === 'agy' || driver === 'codex') {
        requireValid((row.step === 'init') === (sent === sentAtExit));
      }
      requireValid(typeof row.wire === 'string' && row.wire.length && !/[\r\n]/.test(row.wire));
      if ('session' in row) {
        requireValid(typeof row.session === 'string' && /^[a-zA-Z0-9][a-zA-Z0-9_.:-]{0,255}$/.test(row.session));
      }
      witness.sent(row.step, driver === 'exec' ? row.wire : decode(row.wire), row.session);
      sent++;
    }
    const signals = witness.snapshot();
    requireValid(typeof signals.incident === 'boolean' && typeof signals.pending === 'boolean' &&
      Object.values(signals).every(v => typeof v === 'boolean'));
    abnormal ||= signals.incident || (keys === 'exit' && signals.pending);
    return { sent, received, exits, open: sent !== sentAtExit || received !== receivedAtExit, abnormal, signals };
  };
}

async function main(args) {
  if (args.length === 1 && args[0] === '--help') return console.log(usage);
  if (args.length !== 1 || !['gentle', 'claude', 'codex', 'exec', 'agy'].includes(args[0]) || process.stdin.isTTY) {
    console.error(usage);
    process.exitCode = 1;
    return;
  }
  const record = observe(args[0]);
  let last;
  for await (const row of records(process.stdin)) {
    last = record(row);
    if (!process.stdout.write(JSON.stringify(last) + '\n')) await once(process.stdout, 'drain');
  }
  if (!last || last.open || last.abnormal) {
    console.error('Captura incompleta o con incidencias. No reenvíes la operación.');
    process.exitCode = 2;
  }
}

try {
  await main(process.argv.slice(2));
} catch {
  // Parser exceptions can contain the original prompt or response.
  console.error('Registro inválido o fuera de los límites del laboratorio.');
  process.exitCode = 1;
}
