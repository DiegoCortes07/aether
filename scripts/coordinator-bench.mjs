// Local, bounded comparison. No project configuration or global profile is modified.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { acquireBuildSlot } from './verify.mjs';

const [tool, ...rest] = process.argv.slice(2);
if (tool === '--baseline') {
  const guard = acquireBuildSlot();
  try {
    const result = spawnSync(rest[0], rest.slice(1), { stdio: 'inherit', timeout: 15000 });
    process.exitCode = result.status ?? 1;
  } finally {
    guard.release();
  }
} else {
  if (!tool) throw new Error('Uso: node scripts/coordinator-bench.mjs <ruta a aether-worktrees>');
  const binary = path.resolve(tool);
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-bench-'));
  const js = path.join(root, 'node-project');
  const rust = path.join(root, 'rust-project');
  const test = path.join(rust, process.platform === 'win32' ? 'probe.exe' : 'probe');
  try {
    fs.mkdirSync(js);
    fs.mkdirSync(rust);
    fs.writeFileSync(path.join(js, 'full.cjs'), [
      "const fs = require('node:fs');",
      "require('node:test')('bounded full workload', async () => {",
      "  fs.writeFileSync('started', String(Date.now()));",
      "  await new Promise(resolve => setTimeout(resolve, 2200));",
      "  require('node:assert/strict').equal(2 + 2, 4);",
      "  fs.writeFileSync('finished', String(Date.now()));",
      '});',
    ].join('\n'));
    fs.writeFileSync(path.join(rust, 'probe.rs'), [
      '#[test] fn smoke() {',
      '    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();',
      '    std::fs::write("started", now.as_millis().to_string()).unwrap();',
      '    assert_eq!(2 + 2, 4);',
      '}',
    ].join('\n'));
    const compile = spawnSync('rustc', ['--test', 'probe.rs', '-o', test], { cwd: rust, timeout: 60000 });
    assert.equal(compile.status, 0, String(compile.stderr));
    for (const coordinated of [false, true]) {
      const env = { ...process.env, AETHER_BUILD_SLOTS: '1', AETHER_BUILD_SEMAPHORE_DIR: path.join(root, 'machine') };
      delete env.AETHER_BUILD_SEMAPHORE_HELD;
      const run = (cwd, id, args, light) => new Promise((resolve, reject) => {
        const [program, ...argv] = coordinated
          ? [binary, 'coordinate', 'run', ...(light ? ['--light'] : []), '--', ...args]
          : [process.execPath, process.argv[1], '--baseline', ...args];
        const child = spawn(program, argv, {
          cwd, env: { ...env, AETHER_AGENT_ID: id }, stdio: ['ignore', 'ignore', 'inherit'], timeout: 30000,
        });
        child.on('error', reject);
        child.on('exit', code => code === 0 ? resolve() : reject(new Error(id + ': ' + code)));
      });
      if (coordinated) {
        const setup = spawnSync(binary, ['coordinate', 'profile', 'Personalizado', '2', '5', '128', '128'], { env });
        assert.equal(setup.status, 0, String(setup.stderr));
      }
      const counters = () => os.cpus().reduce(([busy, total], { times }) => {
        const all = Object.values(times).reduce((a, b) => a + b, 0);
        return [busy + all - times.idle, total + all];
      }, [0, 0]);
      const [busy, total] = counters();
      let minRam = os.freemem();
      const monitor = setInterval(() => { minRam = Math.min(minRam, os.freemem()); }, 100);
      const start = Date.now();
      const began = path.join(js, 'started');
      const heavy = run(js, 'node-full', [process.execPath, 'full.cjs'], false);
      try {
        while (!fs.existsSync(began)) {
          assert.ok(Date.now() - start < 12000, 'full workload did not start');
          await Promise.race([heavy, sleep(40)]);
        }
        const requested = Date.now();
        await Promise.all([heavy, run(rust, 'rust-unit', [test], true)]);
        const light = Number(fs.readFileSync(path.join(rust, 'started')));
        const end = Number(fs.readFileSync(path.join(js, 'finished')));
        const [busyEnd, totalEnd] = counters();
        assert.ok(end >= Number(fs.readFileSync(began)) + 2000, 'full workload was shortened');
        if (!coordinated) assert.ok(light >= end, 'baseline must serialize');
        console.log(JSON.stringify({
          coordinated, lightWaitMs: light - requested, elapsedMs: Date.now() - start,
          overlap: light < end, hostCpuPercent: Math.round(100 * (busyEnd - busy) / (totalEnd - total)),
          minHostFreeMiB: Math.floor(minRam / 1048576),
        }));
      } finally {
        clearInterval(monitor);
        await heavy;
      }
      for (const file of [began, path.join(js, 'finished'), path.join(rust, 'started')]) fs.unlinkSync(file);
    }
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}
