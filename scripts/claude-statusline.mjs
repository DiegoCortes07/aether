#!/usr/bin/env node
// Claude Code status line command for Agent Radar.
//
// Claude Code passes a JSON document on stdin (see https://code.claude.com/docs/en/statusline).
// For claude.ai Pro/Max/Ultra plans it contains `rate_limits.five_hour` and `rate_limits.seven_day`
// (used_percentage, resets_at). This script forwards that JSON to the local Agent Radar collector
// and prints a short line for Claude Code to show, e.g. "5h 37% · wk 12%".
//
// It never fails loudly: if Agent Radar is not running, or the plan has no limits, it just prints
// whatever it can (possibly nothing) and exits 0.

const COLLECTOR = process.env.AGENT_RADAR_URL || "http://127.0.0.1:47821";

async function readStdin() {
  const chunks = [];
  for await (const c of process.stdin) chunks.push(c);
  return Buffer.concat(chunks).toString("utf8");
}

const pct = (w) => (w && Number.isFinite(w.used_percentage) ? `${Math.round(w.used_percentage)}%` : null);

try {
  const raw = await readStdin();
  let data = {};
  try { data = JSON.parse(raw); } catch { /* not JSON: nothing to show */ }

  // Await acknowledgement, not an arbitrary grace period: a slow local collector still
  // needs to receive the payload. The deadline keeps an unavailable collector bounded.
  const forwarding = fetch(`${COLLECTOR}/usage/claude`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: raw,
    signal: AbortSignal.timeout(700),
  }).catch(() => {});

  const rl = data.rate_limits || {};
  const parts = [];
  if (pct(rl.five_hour)) parts.push(`5h ${pct(rl.five_hour)}`);
  if (pct(rl.seven_day)) parts.push(`wk ${pct(rl.seven_day)}`);
  if (parts.length) process.stdout.write(parts.join(" · "));
  await forwarding;
} catch {
  /* never break Claude Code's status line */
}
process.exit(0);
