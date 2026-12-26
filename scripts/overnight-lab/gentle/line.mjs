import { frame } from './input.mjs';

// One explicit operator action for a private pipe. No launcher or protocol replies.
const usage = 'Usa node line.mjs <A1|B1|…> "orden del generador". Consulta gentle/README.md.';
const [id, action] = process.argv.slice(2);
if (id === '--help' && !action) {
  console.log(usage);
} else {
  try {
    if (process.argv.length !== 4 || !/^[AB][1-9]\d{0,5}$/.test(id)) throw new Error();
    console.log(frame(id, action));
  } catch {
    console.error(usage);
    process.exitCode = 1;
  }
}
