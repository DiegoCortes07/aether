// External machine only. Exercises the public CLI without starting an agent.
import { strict as assert } from 'node:assert';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL('./fixture.mjs', import.meta.url));

function setup(t) {
  const dir = mkdtempSync(join(tmpdir(), 'overnight-lab-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function run(cwd, args, status, stdout, stderr = '') {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd, encoding: 'utf8' });
  assert.ifError(result.error);
  assert.equal(result.status, status, result.stderr);
  assert.equal(result.stdout, stdout);
  assert.equal(result.stderr, stderr);
}

function create(parent, name) {
  const dir = join(parent, name);
  const result = spawnSync(process.execPath, [cli, 'new', dir], { cwd: parent, encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, '');
  assert.deepEqual(readdirSync(dir), ['token.txt']);
  const raw = readFileSync(join(dir, 'token.txt'), 'utf8');
  assert.match(raw, /^[0-9a-f]{32}\n$/);
  const token = raw.trimEnd();
  const digest = createHash('sha256').update(token).digest('hex');
  assert.equal(result.stdout, `new sha256:${digest}\n`);
  return { dir, token, digest };
}

test('new requires an unused path outside Git; never reinitializes a case', (t) => {
  const parent = setup(t);
  const { dir, token } = create(parent, 'con espacios');
  run(parent, ['new', dir], 1, '', 'El destino ya existe. Usa otra carpeta nueva.\n');
  assert.equal(readFileSync(join(dir, 'token.txt'), 'utf8'), `${token}\n`);
  writeFileSync(join(parent, '.git'), 'gitdir: example');
  const target = join(parent, 'other');
  run(parent, ['new', target], 1, '', 'Crea el caso fuera de cualquier checkout Git.\n');
  assert.equal(existsSync(target), false);
});

test('first and continued require separate deliveries bound to this case', (t) => {
  const parent = setup(t);
  const a = create(parent, 'A');
  const b = create(parent, 'B');
  assert.notEqual(a.token, b.token);
  const answer = join(a.dir, 'answer.txt');
  const again = join(a.dir, 'again.txt');
  const missing = 'Faltan archivos o hay cambios fuera de la tarea.\n';
  run(a.dir, ['check', 'first'], 1, '', missing);
  writeFileSync(answer, b.token);
  run(a.dir, ['check', 'first'], 1, '', 'answer.txt no coincide con el caso.\n');
  assert.equal(readFileSync(answer, 'utf8'), b.token);
  writeFileSync(answer, `${a.token}\r\n`);
  mkdirSync(join(a.dir, '.git'));
  run(a.dir, ['check', 'first'], 0, `first sha256:${a.digest}\n`);
  run(a.dir, ['check', 'continued'], 1, '', missing);
  writeFileSync(again, `${a.token}\nextra`);
  run(a.dir, ['check', 'continued'], 1, '', 'again.txt no coincide con el caso.\n');
  writeFileSync(again, a.token);
  run(a.dir, ['check', 'first'], 1, '', missing);
  run(a.dir, ['check', 'continued'], 0, `continued sha256:${a.digest}\n`);
  writeFileSync(join(a.dir, 'other.txt'), 'unexpected');
  run(a.dir, ['check', 'continued'], 1, '', missing);
});
