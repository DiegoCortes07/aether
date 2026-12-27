# Aether latency: Windows comparison against `0d8ef228`

With 5,000 events, moving down and back up took **16.7 ms instead of 75.9 ms**
at the median. A single read-only MCP call no longer waits for a batch: its
median round trip dropped from **15.7 ms to 0.34 ms**. Live responses were
faster in the two observed turns for three providers, but not for Claude Code.

These are measurements on one Windows machine in the Rust debug/test profile,
not release numbers or service-level guarantees. Both builds used the same
probes, run serially. The baseline was a disposable archive of `0d8ef228`
with the new test probes only, omitting the new worker hooks. The candidate
was measured before the final checks for busy WAL readers and digest retention
and test timing fixes. No live calls were needed for those fixes.

## Input and rendering

Times in milliseconds. Each cell shows **median / p95**. Five agents unless
noted. A movement pair times the two actions, not terminal paint. The input
probes include the wait until the change is visible.

| Probe | Samples per build | Base | Candidate |
|---|---:|---:|---:|
| Down + Up, 5,000 events | 500 | 75.912 / 118.740 | 16.746 / 24.018 |
| Typing, poll + frame | 200 | 25.693 / 35.966 | 11.388 / 19.425 |
| Idle frame | 200 | 13.181 / 29.267 | 8.986 / 13.123 |
| Chat animation frame | 200 | 9.152 / 12.698 | 5.336 / 7.386 |
| Chat input, no terminal | 40 | 12.357 / 27.825 | 11.607 / 25.599 |
| Wheel to history | 40 | 11.575 / 30.874 | 10.682 / 21.379 |
| Enter to provider dispatch | 24 | 29.433 / 62.772 | 15.534 / 21.524 |
| Handoff shortcut | 24 | 33.678 / 77.856 | 16.261 / 21.084 |
| Session rows | 20 | 17.747 / 22.824 | 9.243 / 10.403 |
| Snapshot + rebuild, 5,000 events | 50 | 63.825 / 119.824 | 37.439 / 46.764 |
| Time between input reads, terminal open | 266 / 368 | 8.970 / 33.736 | 7.899 / 17.596 |
| Time between input reads, terminal closed | 116 / 119 | 0.518 / 44.330 | 0.754 / 34.825 |

The event loop ran for about four seconds per configuration. With a terminal
open the longest input gap fell from 152.8 to 40.4 ms; without one the maximum
rose from 64.7 to 105.7 ms. In the eight-sample terminal-switch sequence,
opening a terminal improved (37.2 to 28.6 ms median), but detaching it
(25.3 to 27.5 ms) and typing immediately afterwards (17.4 to 41.9 ms) were
slower. This is a different sequence from the 40-sample chat-only test.
Three additional runs per build, interleaved to check that result, put the
median detach time at 19.4–23.9 ms on the base and 14.7–17.6 ms on the
candidate. Typing after detach still warrants attention: the run medians
were 9.4–15.0 ms on the base and 14.7–18.5 ms on the candidate, without
any extra mirror queries or event copies.

## Local operations

Medians in milliseconds. The MCP test uses the matching `aether-tui` executable
over stdio and a synthetic tool, excluding the first exchange. The settings
test resolves a nested path against 20 project overrides on a file-backed DB.

| Probe | Samples | Base | Candidate |
|---|---:|---:|---:|
| Single MCP read | 101 | 15.717 | 0.341 |
| 20 effective settings lookups | 101 | 6.433 | 0.343 |
| Pre-turn setup, 5,000 events | 10 | 227.421 | 101.143 |
| Context evidence within setup | 10 | 136.406 | 61.856 |
| Native turn overhead | 10 | 22.751 | 23.896 |
| Local HTTP loop | 5 | 79.086 | 62.146 |
| Git status, eight branches | 5 | 1,668.411 | 714.635 |
| Git rev-parse | 15 | 99.262 | 51.626 |
| Claude session list, 600 files | 10 | 143.412 | 68.691 |
| Claude timeline, cold | 3 | 344.506 | 205.711 |
| Claude timeline, incremental append | 5 | 144.851 | 132.260 |
| Claude timeline, revisit after another | 5 | 20.122 | 25.234 |

The p95 for a single MCP read fell from 16.578 to 0.425 ms; for the settings
batch it fell from 9.150 to 0.603 ms. Small samples, filesystem caching and
process startup noise make the Git and transcript results less conclusive.

## Live CLI turns

Each cell is **first tool call / total response**, in milliseconds from
`run_native` entry. Each provider ran two consecutive turns in one process
with a fresh runner, synthetic MCP host and unpredictable proof per turn.
The tool returned only that proof. **All 16 answers contained the correct
proof.** The candidate logged worker reuse on turn 2 for AGY and OpenCode.
The pilot baseline taken during compilation is excluded.

| Provider (reported model) | Base 1 | Candidate 1 | Base 2 | Candidate 2 |
|---|---:|---:|---:|---:|
| Antigravity (`gemini-4-hydrogen-medium`) | 14437 / 18227 | 10072 / 13799 | 6803 / 10582 | 5871 / 9525 |
| OpenCode (`opencode-go/deepseek-v4.1-flash`) | 6737 / 7889 | 5956 / 6975 | 5714 / 7417 | 1765 / 3143 |
| Codex (`default`) | 6966 / 8801 | 6089 / 7980 | 7251 / 9480 | 5305 / 7908 |
| Claude Code (`claude-sonnet-5-5`) | 1770 / 2754 | 1984 / 2917 | 1604 / 2411 | 1692 / 2574 |

The second OpenCode turn finished 4.27 seconds sooner. Claude Code finished
about 0.16 seconds later on each turn. Two turns cannot separate model and
network variability from local startup costs. These are not time-to-first-token
measurements and do not exercise long conversations.

## Reproduce the offline comparison

Use an authorized build machine. From `src-tauri`, with a temporary directory
outside AppData and the repository, run the same filters on each build:

```powershell
cargo build --bin aether-tui
$env:AETHER_PERF_BIN = (Resolve-Path .\target\debug\aether-tui.exe).Path
cargo test --lib -- --ignored --nocapture --test-threads=1 mcp_bridge::perf::solitary_stdio mcp_bridge::perf::sqlite_lookup mind_latency_baseline_suite tui::perf::navigation_mouse
cargo test --lib -- --ignored --nocapture --test-threads=1 tui::perf:: --skip tui::perf::navigation_mouse --skip tui::perf::hosted_latency
```

For the baseline, port only the test module and the Down/Up probe; the old
runner has no `attach_host` or warm-pool cleanup. The separate, ignored
[`live_pair` probe](../../src-tauri/src/aether/mcp_bridge/perf.rs) consumes
subscription quota. It needs explicit permission, the matching binary,
`AETHER_PERF_PROVIDER` and a fresh, isolated assistant directory for each run.
Do not include it in a general sweep of ignored tests.
