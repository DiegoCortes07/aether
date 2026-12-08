# Antigravity quota: how to show it without visible terminals

Status: implemented as recommended below (2026-12-08), opt-in. `agy_usage::ENABLED` stays `false`: the background poll is still off.
Every cost below is marked **measured**, **estimated**, or **unmeasured**. Web sources checked 2026-12-04.

## What shipped

- **Passive reading.** `aether-agy-statusline` (a native binary, `src-tauri/src/agy_statusline.rs`) is the status line command `agy` runs. It keeps only `quota` and `plan_tier` from the payload (never `email`, `cwd` or the session), writes them atomically to `agy-quota.json` in Aether's data folder (at most once a minute while nothing changes), and then runs the status line command the user had, with the same payload on stdin and its output passed through. The observer reads that file only when its size or time changes (one `stat` every 5 s on a parked thread; no `agy` process, no network, no credential).
- **Opt-in install.** Nothing touches `~/.gemini/antigravity-cli/settings.json` unless the user runs `aether agy-quota install` (`aether-tui --agy-quota install`): it shows the change, asks (default no), backs the file up as `settings.json.aether-backup-<UTC time>` and writes through a temporary file. Without a status line of the user's own it sets `stack_with_default`, so the built-in line stays. `aether agy-quota uninstall` puts back exactly what was there. `aether agy-quota` (status) only reads.
- **Panel.** Antigravity's windows show with their reset and the age of the reading («hace 3m»); past 15 min (`QUOTA_FRESH_MS`) the reading says «obsoleta · 2h 05m»; a window whose reset has passed reads «reiniciado»; `disabled` and epoch buckets are left out; without a reading the row says «sin lectura» and why (no hook, waiting for `agy`, unreadable, no quota in use).
- **On-demand fallback, off by default.** `aether agy-quota refresh` runs `agy usage --json` once, behind a 5 min cache (the reading file itself) and single-flight, through an injected runner. It refuses unless `AETHER_AGY_USAGE_ON_DEMAND=1`, because the window-safety probe below has not passed (`agy_usage::WINDOW_SAFETY_PROVEN` is `false`). Nothing but that command reaches it; a test pins that.

Still open, all **unmeasured**: whether `agy` shows a window when it runs a status line command on Windows (the hook itself opens none, but `agy` starts it through `cmd /c`); the hook's cost per run and the idle impact (the measurements in the verification plan were not run: they need a live `agy` session); and the exact shape of `agy usage --json`, taken from user reports rather than from a run. The single-flight is per process, so two `refresh` commands started at once in two terminals can both run.

## Decision for the quota panel (investigation, 2026-12-04)

Keep Antigravity quota collection off. The preferred status-line hook does not start a process from Aether, but `agy` still invokes `cmd /c`; console inheritance and the absence of visible windows on Windows have not been verified. Installing it would also change the user's global CLI configuration. The on-demand fallback has a known child-window risk. Neither path meets a no-new-window guarantee on the available evidence. Do not launch a live probe as part of panel verification; revisit with a separately authorized Windows session and an opt-in hook installation.

## Recommendation (short)

1. **Primary source: the `agy` status line payload (passive).** On every agent state change,
   `agy` runs the configured `statusLine.command` through `cmd /c` and pipes a JSON object to its
   stdin. That object includes `quota` (bucket id → `remaining_fraction`, `reset_time`,
   `reset_in_seconds`, optional `disabled`) and `plan_tier`. Aether would ship a tiny native
   command that writes that JSON atomically to its data folder, then read the file the way it
   reads transcripts. Aether starts no process and makes no remote call, and no credential is read.
2. **Fallback, on demand only:** `agy usage --json`, a subcommand since CLI 1.5.22. Run it only
   when the user asks and no fresh status-line reading exists. Use a 5 min cache and single-flight,
   and gate it on the window-safety probe below, because this is the path that opened windows.
3. Keep the background poll off. Do not re-enable a fixed 300 s `agy usage` loop.
4. Show age and staleness honestly. Treat a reading older than 15 min as stale (same as
   `QUOTA_FRESH_MS`). A bucket whose `reset_time` has passed reads "reiniciado". A bucket with
   `disabled` or an epoch `reset_time` (`1970-01-01T00:00:00Z`) is skipped. A missing reading reads
   "sin lectura (motivo)" with the AGY-specific reason.

## Evidence

| Fact | Source |
|---|---|
| Poll is gated off; the window comes from a child `agy usage` starts, and a hidden desktop or separate window station did not stop it | `src-tauri/src/agy_usage.rs:103-106`, commit `b1139ce` |
| `agy` is a native executable here (`%LOCALAPPDATA%\agy\bin\agy.exe`) | `where agy` on this machine |
| Status line contract: `cmd /c` on Windows, JSON on stdin, run "whenever the agent state changes"; `quota` and `plan_tier` fields | antigravity.google/docs/cli/statusline |
| Real payload has buckets `gemini-5h`, `gemini-weekly`, `3p-5h`, `3p-weekly` with exact fractions; it exists only while an interactive TUI session is open | google-antigravity/antigravity-cli#543 (comment of 2026-11-27, agy 1.5.18) |
| `agy usage` with `--json` / `--output-format` was added in 1.5.22 | antigravity-cli CHANGELOG, 1.5.22 (2026-12-02) |
| Launching the unmodified `agy` locally is allowed if it "avoids rapid polling loops"; extracting or reusing Antigravity OAuth tokens to call private endpoints is prohibited by Additional Terms §6 | discuss.ai.google.dev thread 186954 (forum reply, staff badge not confirmed) |
| AGY transcripts carry no quota fields | the `quota\|exhaust\|429\|RESOURCE_EXHAUSTED\|remaining` searches find no match in `agy_watcher.rs`, `agy_session.rs`, `agent_feed/agy.rs` |
| The TUI ignores `updated_ms` age; only Claude gets a missing-reading reason | `tui/quota.rs:415-443`, `tui/quota.rs:243-244` |

## What each source can actually verify

| Source | Values | Reset | Aether cost | Window risk | Terms |
|---|---|---|---|---|---|
| **Status line payload** | Exact remaining fraction per bucket (Gemini 5 h/weekly, third-party 5 h/weekly), plan tier | Exact `reset_time` | None (`agy` runs the hook) | None expected: the hook inherits `agy`'s own console (**unmeasured**) | Documented feature |
| `agy usage --json` | Same buckets | Exact | One `agy` process per read, ~6 s reported for `-p /usage` (**unmeasured** here) | **Yes** (observed with `agy usage`) | Allowed without rapid polling |
| `agy usage` text (former parser) | Remaining % rounded to whole numbers | ISO instant; window length inferred from the row name | Same as above | Yes | Same |
| Local language server `GetUserStatus` | Per-model fractions | Yes | Process scan + local HTTP | No | Undocumented; needs a CSRF token from another process's command line. **Rejected** |
| Cloud Code API (`retrieveUserQuota*`) | Pooled buckets | Yes | One HTTPS call | No | Needs Google OAuth tokens. **Rejected**: §6 risk of account suspension |
| AGY transcripts / ACP errors | Nothing / only "exhausted now" | None | None | No | — |

The status line gap: it only reports while an interactive `agy` session is open, and it does not
see quota spent from the Antigravity app or IDE, which share the account quota, until the next CLI
state change. That is why the reading needs its age shown.

## Status line integration notes

- `statusLine.command` holds one command per user. The hook must call the user's previous command,
  if any, and print its output, so the user's own status line keeps working.
- Installing the hook edits `~/.gemini/antigravity-cli/settings.json`. That needs the user's
  explicit consent, a backup, and an uninstall path.
- Keep the hook native and tiny (a Rust `bin` that copies stdin to a temp file and renames it).
  A Node script would cost a runtime start on every state change (**estimated** tens of ms and tens
  of MB per run).

## Other providers, ranked by Aether-side cost

| Provider | Today | Aether cost | Assessment |
|---|---|---|---|
| Claude | OAuth usage endpoint over HTTPS every 5 min, backing off to 30 min (`claude_oauth_usage.rs:22,28-29`), plus the status line payload (`usage.rs:156`) | One in-process HTTPS request per interval; no process | Near optimal. Possible gain: skip the OAuth request while a status line reading is fresh |
| DeepSeek | `GET /user/balance` over HTTPS (`deepseek_balance.rs:15`) | One in-process request | Near optimal |
| Codex | Resident `codex app-server` child, asked every 60 s (`codex_usage.rs:1-6,17`) | One process alive for Aether's whole life (**unmeasured** RAM) | The most expensive. Codex already writes `rate_limits` (`used_percent`, `window_minutes`, `resets_at`) in every `token_count` event of its rollout files, which `codex_watcher.rs` already tails. Reading them would remove the resident process; the app-server would be kept only for on-demand refresh |

Common rule: quota only changes when the account spends it, from any surface, or when a window
resets at a known time. Passive per-session readings are therefore exact while the agent is in use.
Polling only buys freshness for spending done elsewhere, such as claude.ai chat, the ChatGPT app, or
the Antigravity app.

## Window-safety probe (needs authorization to run `agy`)

An `#[ignore]` live test, in the same style as `live_agy_usage_is_readable_through_the_bounded_runner`:

1. Spawn `agy.exe usage --json` directly (no `cmd.exe`), suspended, in a Job object, with `CREATE_NO_WINDOW`.
2. After exit, read `JOBOBJECT_BASIC_ACCOUNTING_INFORMATION.TotalProcesses` and
   `JOBOBJECT_EXTENDED_LIMIT_INFORMATION.PeakJobMemoryUsed`, plus wall time.
   `TotalProcesses > 1` is the child that can get its own console.
3. Snapshot visible top-level windows (`EnumWindows` + `IsWindowVisible`) before and after the run. Any new
   window whose owner is `WindowsTerminal.exe`, `conhost.exe`, or `OpenConsole.exe` fails the probe.
4. If step 2 shows a child, rerun with `JOB_OBJECT_LIMIT_ACTIVE_PROCESS = 1`. Pass only if the JSON
   still parses and step 3 still sees no new window.
5. Repeat 20 runs, since the window appeared "sometimes".

## Verification plan for the shipped change

- Unit tests (deterministic, no `agy`): parse a recorded status line payload (exact fractions,
  epoch and `disabled` buckets skipped, `plan_tier` kept). Cover the atomic write of the hook,
  stale after 15 min, `reset_time` in the past → "reiniciado", the cache TTL and single-flight of
  the fallback, and "no request → no spawn" through an injected runner.
- Keep the invariant in `observer/capture/tests.rs:157-167` that no background AGY spawn exists.
- Idle impact: sample Aether's process (CPU time, thread count, handle count, child processes) every
  10 s for 30 min idle, once with today's build and once with the change. They should match exactly:
  same thread count and zero `agy` children.
- Hook cost: time 100 runs of the hook with a recorded payload on stdin; report the p50 and p95 wall
  time and the peak working set.
