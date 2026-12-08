// Stages the npm packages: packaged assets, the release binaries of one platform, one shared version, SHA256SUMS.txt.
// Binaries are never committed; `npm/aether/assets/` and each platform package's `bin/` are git-ignored.
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const EXES = ['aether-tui.exe', 'aether-observer.exe', 'agent-radar-history.exe', 'aether-worktrees.exe', 'aether-agy-statusline.exe'];

/** The platform packages: their folder under `npm/`, the five binaries they hold and the mode those get (null: leave as is). */
export const TARGETS = {
  'win32-x64': { dir: 'aether-win32-x64', binaries: EXES, mode: null },
  'linux-x64': { dir: 'aether-linux-x64', binaries: ['aether-tui', 'aether-observer', 'agent-radar-history', 'aether-worktrees', 'aether-agy-statusline'], mode: 0o755 },
};

/** The target of a host (default: this one); throws for a platform no package is built for. */
export function hostTarget(platform = process.platform, arch = process.arch) {
  const key = `${platform}-${arch}`;
  if (!(key in TARGETS)) throw new Error(`plataforma no compatible (${key}): solo hay paquetes para ${Object.keys(TARGETS).join(' y ')}; elige uno con --target <objetivo>`);
  return key;
}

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

/** Stages the assets and the binaries of `target` (default: the host); throws with a precise message when an input is missing or versions diverge. */
export function stage({ repoRoot, binDir, version, target = hostTarget() }) {
  const spec = TARGETS[target];
  if (!spec) throw new Error(`objetivo desconocido «${target}»; usa win32-x64 o linux-x64`);
  const wrapperDir = path.join(repoRoot, 'npm', 'aether');
  const binPkgDir = path.join(repoRoot, 'npm', spec.dir);
  const resolved = version ?? readCargoVersion(readFileSync(path.join(repoRoot, 'src-tauri', 'Cargo.toml'), 'utf8'));
  const sources = [
    [path.join(repoRoot, 'scripts', 'claude-statusline.mjs'), path.join(wrapperDir, 'assets', 'claude-statusline.mjs')],
    [path.join(repoRoot, 'docs', 'claude-code-hooks.json'), path.join(wrapperDir, 'assets', 'claude-code-hooks.json')],
    ...spec.binaries.map((e) => [path.join(binDir ?? '', e), path.join(binPkgDir, 'bin', e)]),
  ];
  for (const [from] of sources) if (!existsSync(from)) throw new Error(`falta ${from}`);
  for (const [from, to] of sources) {
    mkdirSync(path.dirname(to), { recursive: true });
    copyFileSync(from, to);
  }
  // npm keeps the execute bit of a packed file: set it on the staged copy, never on the build output. A Windows host cannot
  // express POSIX modes; the Linux package is built on Linux, and the wrapper repairs a lost bit before it launches anything.
  if (spec.mode !== null) for (const e of spec.binaries) chmodSync(path.join(binPkgDir, 'bin', e), spec.mode);
  const wrapper = readJson(path.join(wrapperDir, 'package.json'));
  // Every platform package that exists moves to the same version, so the wrapper never pins one that was not republished.
  const manifests = Object.values(TARGETS).map((t) => path.join(repoRoot, 'npm', t.dir, 'package.json')).filter((p) => existsSync(p));
  const bins = manifests.map((p) => [p, readJson(p)]);
  wrapper.version = resolved;
  const problems = [];
  for (const [, bin] of bins) {
    bin.version = resolved;
    wrapper.optionalDependencies = { ...wrapper.optionalDependencies, [bin.name]: resolved };
    problems.push(...checkVersionSync(wrapper, bin));
  }
  if (problems.length) throw new Error(problems.join('; '));
  writeJson(path.join(wrapperDir, 'package.json'), wrapper);
  for (const [p, bin] of bins) writeJson(p, bin);
  const sumsPath = path.join(binPkgDir, 'bin', 'SHA256SUMS.txt');
  writeFileSync(sumsPath, spec.binaries.map((e) => `${sha256(path.join(binPkgDir, 'bin', e))}  ${e}`).join('\n') + '\n');
  return { version: resolved, wrapperDir, binPkgDir, sumsPath, target };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const opt = (name) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
  const binDir = opt('--bin-dir');
  if (!binDir) { console.error('Uso: node scripts/npm-stage.mjs --bin-dir <carpeta con los binarios> [--target win32-x64|linux-x64] [--version X.Y.Z]'); process.exit(1); }
  try {
    const r = stage({ repoRoot: path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'), binDir: path.resolve(binDir), version: opt('--version'), target: opt('--target') });
    console.log(`Preparado ${r.version} (${r.target}); sumas en ${r.sumsPath}`);
  } catch (e) { console.error(`npm-stage falló: ${e.message}`); process.exit(1); }
}
