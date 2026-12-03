// Release gate: fails when an ELF binary needs a `GLIBC_` symbol version newer than the one the release targets.
// Binaries built on ubuntu-22.04 link glibc 2.35, which is what keeps them running on Ubuntu 22.04+, Debian 12+, Fedora, Arch
// and WSL2. Reads `objdump -T` (or `readelf -V`); the parsing and the comparison are pure so they are tested everywhere.
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const compare = (a, b) => {
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  for (let i = 0; i < Math.max(x.length, y.length); i += 1) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
};

/** The highest `GLIBC_x.y[.z]` version named in the text of `objdump -T` / `readelf -V`, or null (`GLIBC_PRIVATE` is not a version). */
export function maxGlibc(text) {
  const versions = [...text.matchAll(/GLIBC_(\d+(?:\.\d+)*)/g)].map((m) => m[1]);
  return versions.reduce((best, v) => (best === null || compare(v, best) > 0 ? v : best), null);
}

/** True when `version` is newer than `max` (numeric, so 2.10 > 2.9 and 2.4 < 2.35). */
export function exceeds(version, max) {
  return version !== null && compare(version, max) > 0;
}

/** The dynamic symbol table of a binary, through `objdump -T`. */
function dynamicSymbols(file) {
  const r = spawnSync('objdump', ['-T', file], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (r.error || r.status !== 0) throw new Error(`objdump -T ${file}: ${r.error?.message ?? r.stderr.trim() ?? `código ${r.status}`}`);
  return r.stdout;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const at = args.indexOf('--max');
  const max = at >= 0 ? args[at + 1] : undefined;
  const files = args.filter((_, i) => i !== at && i !== at + 1);
  if (!max || !/^\d+(\.\d+)*$/.test(max) || files.length === 0) {
    console.error('Uso: node scripts/check-glibc.mjs --max 2.35 <binario>...');
    process.exit(2);
  }
  let failed = false;
  for (const file of files) {
    try {
      const found = maxGlibc(dynamicSymbols(file));
      const bad = exceeds(found, max);
      failed ||= bad;
      console.log(`${bad ? 'FALLA' : 'ok   '} ${path.basename(file)}: glibc máxima ${found ?? 'ninguna'} (límite ${max})`);
    } catch (e) {
      console.error(e.message);
      failed = true;
    }
  }
  process.exit(failed ? 1 : 0);
}
