# Antigravity quota: how to show it without visible terminals

Status: investigation only. `agy_usage::ENABLED` stays `false`; no product code or setting changed.
Every cost below is marked **measured**, **estimated**, or **unmeasured**.

## Recommendation (short)

1. Keep the background poll off. Do not re-enable a fixed 300 s `agy usage` loop.
2. Replace it with an **on-demand, single-flight refresh behind a bounded cache**: read the quota only
   when the user opens the quota view or asks AETHER about quota, at most once per 5 min (the cache
   TTL), and never more than one `agy` process at a time. With no request, Aether starts no thread
   and no process, so idle cost stays exactly what it is today.
3. Before re-enabling even the on-demand read, gate it on the **window-safety probe** described
   below. The probe runs `agy.exe` directly (no `cmd.exe`) in a Job object that counts every process
   `agy` starts. The read ships only if that count shows no extra console process, or if a Job limit
   that forbids extra processes still yields valid rows.
4. Show age and staleness honestly. Treat a reading older than 15 min as stale (same as
   `QUOTA_FRESH_MS`). A window whose `resets_at` has passed reads "reiniciado", not its old
   percentage. A missing reading reads "sin lectura (motivo)" with the AGY-specific reason.

## Evidence

| Fact | Source |
|---|---|
| Poll is gated off; the window comes from a child `agy usage` starts, and a hidden desktop or separate window station did not stop it | `src-tauri/src/agy_usage.rs:103-106`, commit `b1139ce` |
| Piping `/usage` into the interactive app opened an `agy.exe` Windows Terminal window every few minutes | commit `8e24d98`, `agy_usage.rs:77-78` |
| Runner flags: `CREATE_SUSPENDED \| CREATE_NO_WINDOW`, kill-on-close Job, 40 s timeout, 64 KiB cap | `opencode_process.rs:123-131`, `agy_usage.rs:16-19` |
| `agy` is a native executable here (`%LOCALAPPDATA%\agy\bin\agy.exe`), so the `cmd.exe /d /s /c` wrapper is not needed to resolve a shim | `where agy` on this machine |
| `agy acp` already runs headless over stdio pipes, with no reported window | `assistant_agy.rs:188-196` |
| AGY transcripts carry no quota, rate limit, or reset fields | the `quota\|exhaust\|429\|RESOURCE_EXHAUSTED\|remaining` searches find no match in `agy_watcher.rs`, `agy_session.rs`, `agent_feed/agy.rs` |
| The TUI ignores `updated_ms` age; only Claude gets a missing-reading reason | `tui/quota.rs:415-443`, `tui/quota.rs:243-244` |
| AETHER's brief already prints the reading's age and the "consulta apagada" reason | `aether/quota.rs:30`, `aether/quota.rs:87-88` |
| Red quota notices already expire after 15 min | `notify/events.rs:15`, `notify/events.rs:80` |

## What each source can actually verify

| Source | Values | Reset windows | Visible-window risk | Credentials / remote |
|---|---|---|---|---|
| `agy usage` (former source) | Remaining % per model group (Gemini Models, Claude and GPT models, Gemini 4 Argon/Neon) | ISO 8601 reset instant per row; the 5 h/weekly length is **inferred from the row name**, not reported | **Yes** (observed) | `agy`'s own session; one remote call per run |
| ACP error text (`assistant_agy.rs:103-106`) | Only "exhausted now" for the model in use, during an assistant turn | None | No | None extra |
| AGY transcripts | Nothing | Nothing | No | None |
| Antigravity language-server `GetUserStatus` or the Google quota API | Per-model fractions | Yes | No | **Rejected**: needs a CSRF token from another process's command line or an OAuth token, which the constraints forbid |

Not verifiable from any allowed source: absolute request counts, plan name (`PlanUsage.plan` is
`None`), or the start of a window.

## Tradeoffs

| Policy | Idle cost | Freshness | Window exposure |
|---|---|---|---|
| Off (today) | Zero | None: always "sin datos" | None |
| Fixed poll, 300 s (former) | 288 launches/day, each up to 40 s (**estimated** from constants) | ≤ 5 min | Up to 288 chances/day |
| **On-demand + 5 min cache (recommended)** | Zero while nobody looks; ≤ 12 launches/h under constant use | ≤ 5 min when looked at; stale label otherwise | Only after the probe passes, and only on a user action |
| Persistent `agy acp` with a usage method | One resident process (**unmeasured** RAM) | Live | Low, if such a method exists (**unmeasured**: no ACP usage method is known) |

Per-launch cost of `agy usage` (process start, peak memory, wall time) is **unmeasured**: running
it was out of scope here because it can open the window and calls Google.

## Window-safety probe (needs authorization to run `agy`)

An `#[ignore]` live test, in the same style as `live_agy_usage_is_readable_through_the_bounded_runner`:

1. Spawn `agy.exe usage` directly (no `cmd.exe`), suspended, in a Job object, with `CREATE_NO_WINDOW`.
2. After exit, read `JOBOBJECT_BASIC_ACCOUNTING_INFORMATION.TotalProcesses` and
   `JOBOBJECT_EXTENDED_LIMIT_INFORMATION.PeakJobMemoryUsed`, plus wall time.
   `TotalProcesses > 1` is the child that can get its own console.
3. Snapshot visible top-level windows (`EnumWindows` + `IsWindowVisible`) before and after the run. Any new
   window whose owner is `WindowsTerminal.exe`, `conhost.exe`, or `OpenConsole.exe` fails the probe.
4. If step 2 shows a child, rerun with `JOB_OBJECT_LIMIT_ACTIVE_PROCESS = 1`. Pass only if `parse`
   still returns rows and step 3 still sees no new window.
5. Repeat 20 runs, since the window appeared "sometimes".

## Verification plan for the shipped change

- Unit tests (deterministic, no `agy`): cache TTL and single-flight (two concurrent requests → one
  run), stale after 15 min, `resets_at` in the past → "reiniciado", missing → AGY reason, and
  "no request → no spawn" through an injected runner.
- Keep the invariant in `observer/capture/tests.rs:157-167` that no background AGY spawn exists.
- Idle impact: sample Aether's process (CPU time, thread count, handle count, child processes) every
  10 s for 30 min idle, once with today's build and once with the change. They should match exactly:
  same thread count and zero `agy` children.
