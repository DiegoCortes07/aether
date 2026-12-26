// Disposable input for supervised external trials. Never starts a CLI or modifies an existing case.
import { createHash, randomBytes } from 'node:crypto';
import { lstatSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs';
import { basename, dirname, isAbsolute, join, resolve } from 'node:path';

const usage = `Uso (solo en un entorno externo aislado):
  node fixture.mjs new <ruta-absoluta-nueva>    Crea token.txt fuera de Git.
  node fixture.mjs check first                  Comprueba answer.txt desde el caso.
  node fixture.mjs check continued              Comprueba answer.txt y again.txt.
Compara las tres huellas. Los archivos no acreditan la identidad ni la continuidad de una sesión.`;

function createCase(path) {
  if (!isAbsolute(path) || resolve(path) === dirname(resolve(path))) throw new Error(usage);
  const destination = resolve(path);
  const parent = realpathSync(dirname(destination));
  for (let dir = parent; ; dir = dirname(dir)) {
    if (lstatSync(join(dir, '.git'), { throwIfNoEntry: false })) {
      throw new Error('Crea el caso fuera de cualquier checkout Git.');
    }
    if (dirname(dir) === dir) break;
  }
  const dir = join(parent, basename(destination));
  const token = randomBytes(16).toString('hex');
  try {
    mkdirSync(dir, { mode: 0o700 });
  } catch (error) {
    if (error.code === 'EEXIST') throw new Error('El destino ya existe. Usa otra carpeta nueva.');
    throw error;
  }
  writeFileSync(join(dir, 'token.txt'), `${token}\n`, { flag: 'wx', mode: 0o600 });
  return token;
}

function readToken(file) {
  const info = lstatSync(file);
  if (!info.isFile() || info.nlink !== 1 || info.size > 64) {
    throw new Error(`${file} no es un archivo simple de hasta 64 bytes.`);
  }
  return readFileSync(file, 'utf8').replace(/\r?\n$/, '');
}

function check(stage) {
  const answers = stage === 'first' ? ['answer.txt'] : ['answer.txt', 'again.txt'];
  const expected = ['token.txt', ...answers];
  const files = readdirSync('.', { withFileTypes: true })
    .filter((e) => !(e.name === '.git' && e.isDirectory()));
  if (files.length !== expected.length || files.some((f) => !expected.includes(f.name))) {
    throw new Error('Faltan archivos o hay cambios fuera de la tarea.');
  }
  const token = readToken('token.txt');
  if (!/^[0-9a-f]{32}$/.test(token)) throw new Error('token.txt no contiene un caso válido.');
  for (const file of answers) {
    if (readToken(file) !== token) throw new Error(`${file} no coincide con el caso.`);
  }
  return token;
}

function main(args) {
  if (args.length === 1 && args[0] === '--help') return console.log(usage);
  const [action, value] = args;
  if (args.length !== 2 || !(action === 'new' || (action === 'check' && ['first', 'continued'].includes(value)))) {
    throw new Error(usage);
  }
  const token = action === 'new' ? createCase(value) : check(value);
  const digest = createHash('sha256').update(token).digest('hex');
  console.log(`${action === 'new' ? action : value} sha256:${digest}`);
}

try {
  main(process.argv.slice(2));
} catch (error) {
  console.error(error.code ? `Error de archivo: ${error.code}` : error.message);
  process.exitCode = 1;
}
