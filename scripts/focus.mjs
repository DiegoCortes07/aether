// The caller chooses the executable and fixed arguments, never the project's map.
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { runFocused, selectTests } from './focused-verification.mjs';
import { semaphoreDir } from './verify.mjs';

async function main([base, separator, command, ...prefix]) {
  if (separator !== '--' || !command || !path.isAbsolute(command)) {
    console.error('Uso: node scripts/focus.mjs <base> -- <programa absoluto> [argumentos]');
    return 2;
  }
  const root = process.cwd();
  const tests = await selectTests(root, base);
  if (!tests || tests.some(name => name.startsWith('-') || name.startsWith('@'))) {
    console.error('No hay evidencia suficiente para elegir pruebas. Ejecuta la verificación normal del proyecto.');
    return 2;
  }
  if (!tests.length) {
    console.error('No hay cambios que verificar. No se ha ejecutado una comprobación completa.');
    return 0;
  }
  const args = [...prefix, ...tests];
  const result = await runFocused({
    root, command, args, env: process.env,
    cacheDir: path.join(semaphoreDir(), 'focused-v1'),
    execute: () => {
      const child = spawnSync(command, args, { cwd: root, shell: false, stdio: 'inherit' });
      if (child.error) console.error(child.error.message);
      return child.status ?? 1;
    },
  });
  if (result.reused) console.error('Resultado puntual reutilizado; no sustituye la verificación completa.');
  return result.status;
}

process.exitCode = await main(process.argv.slice(2));
