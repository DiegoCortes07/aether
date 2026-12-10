#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { isAbsolute, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const required = ['AETHER_GROUNDED_CODEX_BIN', 'AETHER_GROUNDED_CODEX_HOME', 'AETHER_GROUNDED_MODEL', 'AETHER_GROUNDED_EFFORT'];
const historical = process.argv.length === 3 && process.argv[2] === '--historical';
if ((!historical && process.argv.length !== 2) || process.env.AETHER_GROUNDED_LIVE !== '1' ||
    required.some(key => !process.env[key]?.trim()) ||
    required.slice(0, 2).some(key => !isAbsolute(process.env[key]))) {
  console.error('Set AETHER_GROUNDED_LIVE=1 and ' + required.join(', ') + ' (absolute paths for BIN and HOME). See docs/perf/grounded-followups.md.');
  process.exitCode = 2;
} else {
  const discovery = mkdtempSync(join(tmpdir(), 'aether-grounded-discovery-'));
  try {
    const args = ['test', '--offline', '--manifest-path', 'src-tauri/Cargo.toml', '--lib',
      `aether::tests::latency_tests::grounded_followups::${historical ? 'grounded_historical_live' : 'grounded_followups_live'}`,
      '--', '--exact', '--ignored', '--nocapture', '--test-threads=1'];
    const run = spawnSync('cargo', args, {
      cwd: fileURLToPath(new URL('../', import.meta.url)),
      env: { ...process.env, AGENT_RADAR_GENTLE_SHELL_DIR: discovery },
      stdio: 'inherit',
    });
    if (run.error) console.error(`Could not launch Cargo: ${run.error.message}`);
    if (run.signal) console.error(`Cargo was interrupted by ${run.signal}`);
    process.exitCode = run.status ?? 1;
  } finally {
    try { rmdirSync(discovery); }
    catch { console.error(`Could not remove discovery directory: ${discovery}`); }
  }
}
