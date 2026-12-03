// Local install e2e (S8): stage, `npm pack` both packages into a fresh temp folder OUTSIDE the repo, install the
// tarballs with `npm install --prefix`, then run the installed `aether` shim. Offline: local tarballs only.
// `--target` picks the platform package (default: this host's); the shim can only run on its own platform.
// There is no `--fake-bins` mode: a stand-in binary that runs needs a compiler or a copied runtime.
//
// Linux also runs what the brief's acceptance asks for: `aether setup` driven through a pty (`script`, from util-linux),
// a second `aether setup` that must change nothing, and `aether stop`, all with HOME and the XDG folders inside the temp folder,
// a PATH that holds node and the install prefix but no Rust toolchain, and an environment built from scratch (no real keys).
import { spawn, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { stage, hostTarget, TARGETS } from './npm-stage.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const win = process.platform === 'win32';
const npm = win ? 'npm.cmd' : 'npm';
const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b\][^\u0007]*\u0007/g;

/** The temp folder of this run, so a failure (which exits) still removes it. */
let scratch = null;

function fail(step, detail) {
  console.error(`e2e FALLÓ en el paso «${step}»${detail ? `: ${detail}` : ''}`);
  if (scratch) rmSync(scratch, { recursive: true, force: true });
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

/** What the wizard asks and what a person who accepts the defaults answers; an unknown question fails the run. */
function answerFor(shown) {
  const tail = shown.slice(shown.lastIndexOf('\n') + 1);
  if (/Elige 1-\d+ \[\d+\]: $/.test(tail)) return '\n';
  if (/¿Elegir el (modelo|esfuerzo)[^\n]*\[s\/N\] $/.test(tail)) return 'n\n';
  if (/¿Aplicar el cambio a [^\n]*\[s\/N\] $/.test(tail)) return 's\n';
  if (/¿Abrir AETHER ahora\? \[S\/n\] $/.test(tail)) return 'n\n';
  if (/\[(S\/n|s\/N)\] $/.test(tail) || /Elige 1-\d+ \[\d+\]: $/.test(tail)) throw new Error(`pregunta inesperada del asistente: ${tail.trim()}`);
  return null;
}

/** Runs `command` (a shell line) inside a pty made by `script`, answering the wizard's prompts; resolves with its exit code and text. */
function drive(command, env, timeoutMs = 90_000) {
  return new Promise((resolve) => {
    const child = spawn('script', ['-qec', command, '/dev/null'], { env, stdio: ['pipe', 'pipe', 'pipe'] });
    let shown = '';
    let cursor = 0;
    let problem = null;
    const timer = setTimeout(() => { problem = `sin respuesta tras ${timeoutMs / 1000} s`; child.kill('SIGKILL'); }, timeoutMs);
    child.stdout.on('data', (chunk) => {
      shown += chunk.toString('utf8').replace(ANSI, '').replace(/\r/g, '');
      try {
        const answer = answerFor(shown.slice(cursor));
        if (answer !== null) { cursor = shown.length; child.stdin.write(answer); }
      } catch (e) { problem = e.message; child.kill('SIGKILL'); }
    });
    child.stderr.on('data', (chunk) => { shown += chunk.toString('utf8'); });
    child.on('error', (e) => { problem = e.message; });
    child.on('close', (code) => { clearTimeout(timer); resolve({ code, shown, problem }); });
  });
}

const shellQuote = (s) => `'${s.replaceAll("'", "'\\''")}'`;

/** The checks that only make sense where the shim can run on Linux: setup (twice), stop and the real home left alone. */
async function linuxAcceptance(temp, prefix, shim) {
  const home = path.join(temp, 'home');
  const dirs = { data: 'xdg-data', state: 'xdg-state', config: 'xdg-config', cache: 'xdg-cache', runtime: 'xdg-run' };
  for (const d of Object.values(dirs)) mkdirSync(path.join(temp, d), { recursive: true });
  chmodSync(path.join(temp, dirs.runtime), 0o700);
  mkdirSync(path.join(home, '.claude'), { recursive: true });
  const settings = path.join(home, '.claude', 'settings.json');
  writeFileSync(settings, '{\n  "model": "opus",\n  "permissions": { "allow": ["Bash(ls)"] }\n}\n');
  // Built from scratch: no inherited API keys, no ~/.cargo/bin, no Rust or Cargo anywhere on the PATH.
  const env = {
    PATH: [path.dirname(process.execPath), path.join(prefix, 'bin'), '/usr/bin', '/bin'].join(':'),
    HOME: home, XDG_DATA_HOME: path.join(temp, dirs.data), XDG_STATE_HOME: path.join(temp, dirs.state),
    XDG_CONFIG_HOME: path.join(temp, dirs.config), XDG_CACHE_HOME: path.join(temp, dirs.cache), XDG_RUNTIME_DIR: path.join(temp, dirs.runtime),
    TERM: 'xterm', LANG: 'C.UTF-8', NO_COLOR: '1',
  };
  for (const tool of ['cargo', 'rustc']) {
    const found = spawnSync('sh', ['-c', `command -v ${tool}`], { env, encoding: 'utf8' });
    if (found.status === 0) fail('PATH sin Rust', `${tool} sigue en el PATH: ${found.stdout.trim()}`);
  }
  if (spawnSync('sh', ['-c', 'command -v script'], { env }).status !== 0) fail('pty', 'falta `script` (util-linux) para conducir `aether setup`');

  console.log('> aether setup (pty, primera vez)');
  const first = await drive(`${shellQuote(shim)} setup`, env);
  if (first.problem || first.code !== 0) fail('aether setup', `${first.problem ?? `código ${first.code}`}\n${first.shown}`);
  if (!/Paso 5 de 5/.test(first.shown) || !/(Todo listo|Casi listo)/.test(first.shown)) fail('aether setup', `no llegó al resumen final\n${first.shown}`);
  console.log(`  terminó con código ${first.code}: ${first.shown.split('\n').find((l) => /Todo listo|Casi listo/.test(l)).trim()}`);

  const saved = JSON.parse(readFileSync(settings, 'utf8'));
  const script = path.join(prefix, 'node_modules', '@diegocortes07', 'aether', 'assets', 'claude-statusline.mjs');
  if (saved.model !== 'opus' || saved.permissions?.allow?.[0] !== 'Bash(ls)') fail('settings.json', 'las claves previas no se conservaron');
  if (saved.statusLine?.command !== `node ${shellQuote(script)}`) fail('settings.json', `statusLine inesperado: ${saved.statusLine?.command}`);
  if (Object.keys(saved.hooks ?? {}).length === 0) fail('settings.json', 'no se añadieron hooks');
  const backups = readdirSync(path.join(home, '.claude')).filter((f) => f.startsWith('settings.json.aether-backup-'));
  if (backups.length !== 1) fail('copia de seguridad', `se esperaba 1, hay ${backups.length}`);
  if (readFileSync(path.join(home, '.claude', backups[0]), 'utf8') !== '{\n  "model": "opus",\n  "permissions": { "allow": ["Bash(ls)"] }\n}\n') fail('copia de seguridad', 'no es el original byte a byte');
  console.log(`  settings.json fusionado en el HOME temporal (${Object.keys(saved.hooks).length} eventos de hooks), copia: ${backups[0]}`);

  console.log('> aether setup (segunda vez: idempotente)');
  const before = readFileSync(settings, 'utf8');
  const second = await drive(`${shellQuote(shim)} setup`, env);
  if (second.problem || second.code !== 0) fail('aether setup (2.ª)', `${second.problem ?? `código ${second.code}`}\n${second.shown}`);
  if (!/ya está configurada/.test(second.shown)) fail('aether setup (2.ª)', `no dijo que ya estaba configurada\n${second.shown}`);
  if (readFileSync(settings, 'utf8') !== before) fail('aether setup (2.ª)', 'cambió settings.json');
  if (readdirSync(path.join(home, '.claude')).filter((f) => f.startsWith('settings.json.aether-backup-')).length !== 1) fail('aether setup (2.ª)', 'hizo otra copia de seguridad');
  console.log('  segunda ejecución: código 0, sin cambios ni copias nuevas');

  console.log('> aether stop (sin observador en marcha)');
  const idle = spawnSync(shim, ['stop'], { env, encoding: 'utf8' });
  if (idle.error || idle.status !== 1 || !/no hay un observador en ejecución/.test(idle.stderr)) fail('aether stop (en vacío)', `${idle.error?.message ?? ''}${idle.stdout}${idle.stderr} (código ${idle.status})`);
  console.log(`  código 1 (como en Windows): ${idle.stderr.trim()}`);

  console.log('> aether stop (con el observador instalado en marcha)');
  const observer = path.join(prefix, 'node_modules', '@diegocortes07', TARGETS['linux-x64'].dir, 'bin', 'aether-observer');
  const dataRoot = path.join(temp, dirs.data, 'aether');
  const child = spawn(observer, ['--data-root', dataRoot], { env, stdio: 'ignore', detached: true });
  const exited = new Promise((resolve) => child.once('exit', (code, signal) => resolve({ code, signal })));
  const sockets = () => (existsSync(path.join(temp, dirs.runtime, 'aether')) ? readdirSync(path.join(temp, dirs.runtime, 'aether')).filter((f) => f.endsWith('.sock')) : []);
  for (let i = 0; i < 100 && sockets().length === 0; i += 1) await new Promise((r) => setTimeout(r, 100));
  if (sockets().length === 0) fail('aether stop', 'el observador no abrió su socket en 10 s');
  console.log(`  observador en marcha, socket: ${sockets()[0]}`);
  const stop = spawnSync(shim, ['stop'], { env, encoding: 'utf8' });
  if (stop.error || stop.status !== 0) fail('aether stop', (stop.error?.message ?? `${stop.stdout}${stop.stderr}`).trim() || `código ${stop.status}`);
  for (let i = 0; i < 100 && sockets().length > 0; i += 1) await new Promise((r) => setTimeout(r, 100));
  if (sockets().length > 0) fail('aether stop', `quedó el socket ${sockets()[0]}`);
  const ended = await Promise.race([exited, new Promise((r) => setTimeout(() => r(null), 10_000))]);
  if (ended === null) { child.kill('SIGKILL'); fail('aether stop', 'el observador siguió vivo 10 s después de `aether stop`'); }
  console.log(`  código 0: ${stop.stdout.trim()}; el observador salió (código ${ended.code}) y no queda socket`);
  return env;
}

const args = process.argv.slice(2);
const opt = (name) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
const binDir = opt('--bin-dir');
if (!binDir) fail('argumentos', 'uso: node scripts/npm-e2e.mjs --bin-dir <carpeta con los binarios> [--target win32-x64|linux-x64]');
let target;
try { target = opt('--target') ?? hostTarget(); } catch (e) { fail('objetivo', e.message); }
if (!TARGETS[target]) fail('objetivo', `desconocido «${target}»`);
if (target !== hostTarget()) fail('objetivo', `el e2e ejecuta el paquete instalado: solo puede probar ${hostTarget()} en este sistema`);

try { stage({ repoRoot, binDir: path.resolve(binDir), target }); } catch (e) { fail('npm-stage', e.message); }

const temp = mkdtempSync(path.join(tmpdir(), 'aether-e2e-'));
scratch = temp;
try {
  const packDir = path.join(temp, 'pack');
  const prefix = path.join(temp, 'prefix');
  mkdirSync(packDir);
  // On Linux npm keeps its cache in the temp folder too: the e2e never touches ~/.npm.
  const npmEnv = win ? process.env : { ...process.env, npm_config_cache: path.join(temp, 'npm-cache') };
  const tgz = [`npm/${TARGETS[target].dir}`, 'npm/aether'].map((pkg) => {
    const out = run(`npm pack ${pkg}`, npm, ['pack', path.join(repoRoot, pkg), '--pack-destination', packDir, '--silent'], { cwd: temp, env: npmEnv });
    return path.join(packDir, out.trim().split(/\r?\n/).pop());
  });
  run('npm install --prefix', npm, ['install', '--prefix', prefix, ...tgz, '--no-audit', '--no-fund'], { cwd: temp, env: npmEnv });

  const shim = path.join(prefix, 'node_modules', '.bin', win ? 'aether.cmd' : 'aether');
  if (!existsSync(shim)) fail('shim instalado', shim);
  const statusline = path.join(prefix, 'node_modules', '@diegocortes07', 'aether', 'assets', 'claude-statusline.mjs');
  if (!existsSync(statusline)) fail('assets/claude-statusline.mjs instalado', statusline);
  if (win) {
    const version = run('aether --version', shim, ['--version']).trim();
    console.log(`  versión ${version}`);
    run('aether --help', shim, ['--help']);
    run('aether history --help', shim, ['history', '--help']);
    run('aether worktrees --help', shim, ['worktrees', '--help']);
  } else {
    const home = path.join(temp, 'home');
    mkdirSync(home, { recursive: true });
    // The same sandboxed environment drives every command; `linuxAcceptance` adds the interactive ones.
    const env = { PATH: [path.dirname(process.execPath), path.join(prefix, 'bin'), '/usr/bin', '/bin'].join(':'), HOME: home, LANG: 'C.UTF-8' };
    const exe = path.join(prefix, 'node_modules', '@diegocortes07', TARGETS[target].dir, 'bin', 'aether-tui');
    console.log(`  binario instalado: modo ${(statSync(exe).mode & 0o777).toString(8)}`);
    if ((statSync(exe).mode & 0o111) !== 0o111) fail('modo del binario', `${exe} no es ejecutable tras instalar`);
    const version = run('aether --version', shim, ['--version'], { env }).trim();
    console.log(`  versión ${version}`);
    run('aether --help', shim, ['--help'], { env });
    run('aether history --help', shim, ['history', '--help'], { env });
    run('aether worktrees --help', shim, ['worktrees', '--help'], { env });
    await linuxAcceptance(temp, prefix, shim);
  }
  console.log('e2e OK');
} finally {
  rmSync(temp, { recursive: true, force: true });
}
