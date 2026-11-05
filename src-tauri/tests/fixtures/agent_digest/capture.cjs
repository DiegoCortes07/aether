// Offline corpus capture; run from the repository root with Node.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const root = process.cwd();
const output = __dirname;
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-corpus-'));
const normalize = (buffer) => Buffer.from(buffer.toString('utf8').split(scratch).join('<SCRATCH>').split(scratch.replaceAll('\\', '/')).join('<SCRATCH>'));
const records = [];
function run(name, command, args, cwd, env = {}) {
  const result = spawnSync(command, args, { cwd, env: { ...process.env, ...env }, encoding: null, maxBuffer: 100 * 1024 * 1024, shell: process.platform === 'win32' && command === 'npm' });
  if (result.error) throw result.error;
  fs.writeFileSync(path.join(output, `${name}.stdout`), normalize(result.stdout));
  fs.writeFileSync(path.join(output, `${name}.stderr`), normalize(result.stderr));
  records.push({ name, command, args: args.map(a => a.split(scratch).join('<SCRATCH>')), cwd: cwd === root ? '<REPO>' : cwd === path.join(root, 'src-tauri') ? '<REPO>/src-tauri' : cwd.split(scratch).join('<SCRATCH>'), exit: result.status, signal: result.signal });
  fs.writeFileSync(path.join(output, 'provenance.json'), JSON.stringify({ scratch: '<SCRATCH>', captures: records }, null, 2) + '\n');
  console.log(`${name}: exit ${result.status}`);
}
const npmDir = path.join(scratch, 'npm-fixture');
fs.mkdirSync(npmDir);
const dependencies = {};
for (let i = 1; i <= 8; i++) {
  const name = `corpus-local-${i}`;
  const dir = path.join(scratch, name);
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name, version: '1.0.0', main: 'index.js' }, null, 2));
  fs.writeFileSync(path.join(dir, 'index.js'), `module.exports = ${i};\n`);
  dependencies[name] = `file:../${name}`;
}
fs.writeFileSync(path.join(npmDir, 'package.json'), JSON.stringify({ name: 'aether-offline-corpus', version: '1.0.0', private: true, dependencies }, null, 2));
fs.writeFileSync(path.join(scratch, 'empty-npmrc'), '');
const test = path.join(scratch, 'failing.test.cjs');
fs.writeFileSync(test, "const test = require('node:test');\nconst assert = require('node:assert/strict');\ntest('offline corpus intentional failure', () => {\n  assert.equal(2 + 2, 5, 'intentional corpus assertion');\n});\n");
run('cargo-build', 'cargo', ['build', '--offline'], path.join(root, 'src-tauri'), { CARGO_TARGET_DIR: path.join(scratch, 'cargo-target') });
run('npm-install', 'npm', ['install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund', '--progress=true', '--loglevel=silly'], npmDir, { npm_config_userconfig: path.join(scratch, 'empty-npmrc'), npm_config_globalconfig: path.join(scratch, 'empty-npmrc'), npm_config_cache: path.join(scratch, 'npm-cache') });
run('node-failure', process.execPath, ['--test', test], scratch);
for (let i = 1; i <= 20; i++) run(`node-repeat-${String(i).padStart(2, '0')}`, process.execPath, ['--test', test], scratch);
run('git-clone', 'git', ['-c', 'protocol.file.allow=always', 'clone', '--progress', '--no-checkout', '--no-local', '.', path.join(scratch, 'clone')], root);
console.log(`Owned scratch retained: ${scratch}`);
