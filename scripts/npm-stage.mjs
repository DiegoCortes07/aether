// Stages the npm packages: packaged assets, release executables, one shared version, SHA256SUMS.txt.
// Binaries are never committed; `npm/aether/assets/` and `npm/aether-win32-x64/bin/` are git-ignored.
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const EXES = ['aether-tui.exe', 'aether-observer.exe', 'agent-radar-history.exe', 'aether-worktrees.exe'];

/** `version` of the `[package]` table of a Cargo.toml (dependency tables are ignored). */
export function readCargoVersion(toml) {
  const m = /\[package\]([\s\S]*?)(?:\n\[|$)/.exec(toml);
  const v = m && /^version\s*=\s*"([^"]+)"/m.exec(m[1]);
  if (!v) throw new Error('no se encontró [package] version en Cargo.toml');
  return v[1];
}

/** Divergences between the wrapper, the binary package and the wrapper's optionalDependencies pin. */
export function checkVersionSync(wrapper, bin) {
  const problems = [];
  if (wrapper.version !== bin.version) problems.push(`versiones distintas: ${wrapper.version} (wrapper) y ${bin.version} (binarios)`);
  const pin = wrapper.optionalDependencies?.[bin.name];
  if (pin !== bin.version) problems.push(`optionalDependencies[${bin.name}] es ${pin}, debe ser ${bin.version}`);
  return problems;
}

const sha256 = (file) => createHash('sha256').update(readFileSync(file)).digest('hex');
const readJson = (file) => JSON.parse(readFileSync(file, 'utf8'));
const writeJson = (file, value) => writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);

/** Stages everything; throws with a precise message when an input is missing or versions diverge. */
export function stage({ repoRoot, binDir, version }) {
  const wrapperDir = path.join(repoRoot, 'npm', 'aether');
  const binPkgDir = path.join(repoRoot, 'npm', 'aether-win32-x64');
  const resolved = version ?? readCargoVersion(readFileSync(path.join(repoRoot, 'src-tauri', 'Cargo.toml'), 'utf8'));
  const sources = [
    [path.join(repoRoot, 'scripts', 'claude-statusline.mjs'), path.join(wrapperDir, 'assets', 'claude-statusline.mjs')],
    [path.join(repoRoot, 'docs', 'claude-code-hooks.json'), path.join(wrapperDir, 'assets', 'claude-code-hooks.json')],
    ...EXES.map((e) => [path.join(binDir ?? '', e), path.join(binPkgDir, 'bin', e)]),
  ];
  for (const [from] of sources) if (!existsSync(from)) throw new Error(`falta ${from}`);
  for (const [from, to] of sources) {
    mkdirSync(path.dirname(to), { recursive: true });
    copyFileSync(from, to);
  }
  const wrapper = readJson(path.join(wrapperDir, 'package.json'));
  const bin = readJson(path.join(binPkgDir, 'package.json'));
  wrapper.version = bin.version = resolved;
  wrapper.optionalDependencies = { ...wrapper.optionalDependencies, [bin.name]: resolved };
  const problems = checkVersionSync(wrapper, bin);
  if (problems.length) throw new Error(problems.join('; '));
  writeJson(path.join(wrapperDir, 'package.json'), wrapper);
  writeJson(path.join(binPkgDir, 'package.json'), bin);
  const sumsPath = path.join(binPkgDir, 'bin', 'SHA256SUMS.txt');
  writeFileSync(sumsPath, EXES.map((e) => `${sha256(path.join(binPkgDir, 'bin', e))}  ${e}`).join('\n') + '\n');
  return { version: resolved, wrapperDir, binPkgDir, sumsPath };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const opt = (name) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
  const binDir = opt('--bin-dir');
  if (!binDir) { console.error('Uso: node scripts/npm-stage.mjs --bin-dir <carpeta con los .exe> [--version X.Y.Z]'); process.exit(1); }
  try {
    const r = stage({ repoRoot: path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'), binDir: path.resolve(binDir), version: opt('--version') });
    console.log(`Preparado ${r.version}; sumas en ${r.sumsPath}`);
  } catch (e) { console.error(`npm-stage falló: ${e.message}`); process.exit(1); }
}
