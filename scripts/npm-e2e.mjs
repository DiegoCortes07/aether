// Local install e2e (S8): stage, `npm pack` both packages into a fresh temp folder OUTSIDE the repo, install the
// tarballs with `npm install --prefix`, then run the installed `aether` shim. Offline: local tarballs only.
// There is no `--fake-bins` mode: a stand-in .exe that runs on Windows needs a compiler or a copied runtime.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { stage } from './npm-stage.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const win = process.platform === 'win32';
const npm = win ? 'npm.cmd' : 'npm';

function fail(step, detail) {
  console.error(`e2e FALLÓ en el paso «${step}»${detail ? `: ${detail}` : ''}`);
  process.exit(1);
}

function run(step, cmd, args, opts = {}) {
  console.log(`> ${step}`);
  // `.cmd` shims need a shell on Windows; every argument is a path or a fixed flag, quoted when it has spaces.
  const shell = win && /\.cmd$/i.test(cmd);
  const q = (s) => (shell && /\s/.test(s) ? `"${s}"` : s);
  const r = spawnSync(q(cmd), args.map(q), { encoding: 'utf8', shell, ...opts });
  if (r.error || r.status !== 0) fail(step, (r.error?.message ?? `${r.stdout ?? ''}${r.stderr ?? ''}`).trim() || `código ${r.status}`);
  return r.stdout ?? '';
}

const args = process.argv.slice(2);
const i = args.indexOf('--bin-dir');
if (i < 0 || !args[i + 1]) fail('argumentos', 'uso: node scripts/npm-e2e.mjs --bin-dir <carpeta con los .exe>');

try { stage({ repoRoot, binDir: path.resolve(args[i + 1]) }); } catch (e) { fail('npm-stage', e.message); }

const temp = mkdtempSync(path.join(tmpdir(), 'aether-e2e-'));
try {
  const packDir = path.join(temp, 'pack');
  const prefix = path.join(temp, 'prefix');
  mkdirSync(packDir);
  const tgz = ['npm/aether-win32-x64', 'npm/aether'].map((pkg) => {
    const out = run(`npm pack ${pkg}`, npm, ['pack', path.join(repoRoot, pkg), '--pack-destination', packDir, '--silent'], { cwd: temp });
    return path.join(packDir, out.trim().split(/\r?\n/).pop());
  });
  run('npm install --prefix', npm, ['install', '--prefix', prefix, ...tgz, '--no-audit', '--no-fund'], { cwd: temp });

  const shim = path.join(prefix, 'node_modules', '.bin', win ? 'aether.cmd' : 'aether');
  if (!existsSync(shim)) fail('shim instalado', shim);
  const version = run('aether --version', shim, ['--version']).trim();
  console.log(`  versión ${version}`);
  run('aether --help', shim, ['--help']);
  run('aether history --help', shim, ['history', '--help']);
  run('aether worktrees --help', shim, ['worktrees', '--help']);
  const statusline = path.join(prefix, 'node_modules', '@diegocortes07', 'aether', 'assets', 'claude-statusline.mjs');
  if (!existsSync(statusline)) fail('assets/claude-statusline.mjs instalado', statusline);
  console.log('e2e OK');
} finally {
  rmSync(temp, { recursive: true, force: true });
}
