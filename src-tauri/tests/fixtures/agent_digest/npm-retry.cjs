// One correction: distinct empty user and global npm configurations.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-corpus-'));
const cwd = path.join(scratch, 'npm-fixture');
fs.mkdirSync(cwd);
const dependencies = {};
for (let i = 1; i <= 8; i++) {
  const name = `corpus-local-${i}`;
  const dir = path.join(scratch, name);
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name, version: '1.0.0', main: 'index.js' }, null, 2));
  fs.writeFileSync(path.join(dir, 'index.js'), `module.exports = ${i};\n`);
  dependencies[name] = `file:../${name}`;
}
fs.writeFileSync(path.join(cwd, 'package.json'), JSON.stringify({ name: 'aether-offline-corpus', version: '1.0.0', private: true, dependencies }, null, 2));
for (const name of ['user-npmrc', 'global-npmrc']) fs.writeFileSync(path.join(scratch, name), '');
const args = ['install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund', '--progress=true', '--loglevel=silly'];
const result = spawnSync('npm', args, { cwd, env: { ...process.env, npm_config_userconfig: path.join(scratch, 'user-npmrc'), npm_config_globalconfig: path.join(scratch, 'global-npmrc'), npm_config_cache: path.join(scratch, 'npm-cache') }, encoding: null, maxBuffer: 100 * 1024 * 1024, shell: process.platform === 'win32' });
if (result.error) throw result.error;
const normalize = b => Buffer.from(b.toString('utf8').split(scratch).join('<SCRATCH>').split(scratch.replaceAll('\\', '/')).join('<SCRATCH>'));
fs.writeFileSync(path.join(__dirname, 'npm-retry.stdout'), normalize(result.stdout));
fs.writeFileSync(path.join(__dirname, 'npm-retry.stderr'), normalize(result.stderr));
fs.writeFileSync(path.join(__dirname, 'npm-retry.json'), JSON.stringify({ command: 'npm', args, cwd: '<SCRATCH>/npm-fixture', exit: result.status, signal: result.signal }, null, 2) + '\n');
console.log(`npm retry: exit ${result.status}; owned scratch retained: ${scratch}`);
