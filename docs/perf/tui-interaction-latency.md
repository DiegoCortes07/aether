# Typing and switching with busy hosted terminals

The multi-second pauses came from rebuilding the radar on the input thread and replaying retained output on every switch. With three printing ConPTYs, the worst observed key-to-echo delay fell from **2,515 to 47 ms**. The median echo itself did not improve: it went from 23 to 27 ms. Returning to a visited terminal took 9 ms at p95; first visits still cost roughly half a second in this debug build.

## Three-agent comparison

[Per-run measurements (CSV)](tui-interaction-latency.csv) contain the counts and timing summaries printed by all ten probe runs, not individual key traces.

Milliseconds. Three consecutive before/after pairs, 24 rounds per run. The first two numbers are the median of the three run medians and the median of the three run p95s (nearest rank), not pooled percentiles. Max is the worst observation across all three runs. Each run has 22 revisits, 2 first switches and one initial open. Timing starts when the key is due, not when the loop finally reads it.

| 3 agents | Before: p50 / p95 / max | After: p50 / p95 / max |
|---|---:|---:|
| Terminal key → visible echo | 22.64 / 47.29 / 2515.15 | 27.37 / 44.31 / 46.62 |
| UI portion of echo (estimate) | 8.87 / 16.35 / 2502.38 | 8.40 / 12.46 / 20.84 |
| Chat key → visible draft | 17.09 / 27.33 / 2654.65 | 12.57 / 20.20 / 26.17 |
| Switch to a visited terminal | 496.36 / 2900.81 / 3163.97 | 6.11 / 8.61 / 15.10 |
| Terminal → chat | 16.75 / 2253.84 / 2377.49 | 12.90 / 24.70 / 52.68 |
| Chat → terminal | 9.14 / 2273.03 / 2427.37 | 8.54 / 14.62 / 26.75 |
| All cycles, including first visits | 504.12 / 2900.81 / 3163.97 | 6.23 / 517.30 / 558.25 |
| Initial open | 2477.55 / 2477.55 / 2729.57 | 498.31 / 498.31 / 511.92 |

All three runs met the proposed p95 goals for the chat (<30 ms), estimated UI part of echo (<30 ms), both focus directions (<50 ms), and revisits (<100 ms). The 24-cycle p95 includes cold switches and does **not** meet 100 ms. No threshold is a test assertion.

| Three-agent p95, by run | Before (ms) | After (ms) |
|---|---:|---:|
| Terminal key → visible echo | 42.49 / 47.29 / 52.91 | 44.58 / 44.31 / 41.13 |
| UI portion of echo (estimate) | 11.21 / 16.35 / 17.04 | 13.84 / 12.26 / 12.46 |
| Chat key → visible draft | 28.89 / 21.66 / 27.33 | 20.20 / 26.10 / 19.51 |
| Switch to a visited terminal | 2900.81 / 2900.63 / 3028.31 | 11.42 / 8.61 / 7.48 |
| Terminal → chat | 2309.92 / 2253.84 / 20.89 | 29.10 / 21.94 / 24.70 |
| Chat → terminal | 2273.03 / 17.15 / 2418.80 | 22.56 / 14.62 / 14.48 |
| All cycles, including first visits | 2900.81 / 2900.63 / 3028.31 | 532.08 / 517.30 / 453.04 |

A single 24-sample p95 can miss an entire stall. In one baseline run, for example, typing in the chat had a p95 of 28.89 ms but a maximum of 2,654.65 ms. Which action collided with a radar refresh varied between runs.

## What changed and why

1. **Stop probing the filesystem per event** (`805ed4b`). Each own-engine check could canonicalize assistant workspace roots. The actor view repeated the whole scan. A 67-event regression fixture observed 130 root resolutions before and one after. Resolve lazily for one scan only, memoize identical raw paths within it, and share the exclusion set across parent and actor rows. Markers, descendant exclusions and sibling-path boundaries still apply. On the separate five-agent `rebuild_parts` probe, median session-row construction dropped from 1,949.67 to 9.41 ms (20 samples; background load varied).
2. **Keep recently visited panes live** (`0487704`). Each three-agent run needed 25 replays before and 3 after. Up to four previous panes stay subscribed, with the existing 5,000-row limit per pane. Screens wider than 240 columns are not parked. Hidden panes consume CPU and memory but do not drive redraws. Removal, eviction and view closure release subscriptions; no host protocol change or replacement is needed. On retirement the worker drains accepted input in order instead of abandoning a queued paste.
3. **Reduce the cost of each painted frame** (`e674b81`). Clip once, traverse the visible buffer row and assign terminal colours and modifiers directly. The focused live 196×44 `pane_paint` median went from 3.49 to 2.68 ms. Tests cover a clipped nonzero origin, stale colours, wide glyphs, cursor and scrollback.
4. **Give input a bounded turn** (`7c9cd3d`). Check once for input waiting at an idle deadline. A newly sent key gets up to one 30 ms pane interval for its echo, without moving subsequent refresh deadlines. Continuous input must not starve maintenance.
5. **Prepare large snapshots off the input loop** (`cfea384`). Even after removing the per-event probes, the five-agent full snapshot plus rebuild cost 38.94 ms at p95 in `mirror_tick`. With a pane attached, only one changed snapshot of at least 1,024 events can be grouped off-thread at a time. Rows travel with their own events. Selection and notifications remain on the UI thread. Initial and explicit refreshes remain synchronous; an explicit refresh invalidates pending results even if the event key did not change.

| 3 agents | Before: p50 / p95 / max | After: p50 / p95 / max |
|---|---:|---:|
| Periodic UI work | 0.54 / 2428.40 / 2710.30 | 8.39 / 13.03 / 27.68 |
| Draw through backend, including observation | 7.00 / 12.67 / 361.58 | 6.13 / 10.77 / 370.09 |
| Terminal lock wait | 0.00 / 0.00 / 453.42 | 0.00 / 0.00 / 402.83 |
| Snapshot base64 decode | 48.76 / 53.96 / 57.56 | 49.19 / 50.55 / 53.50 |
| Snapshot VT replay | 335.11 / 383.65 / 411.20 | 323.75 / 343.38 / 357.66 |
| Terminal key due → input read | 0.31 / 0.64 / 2486.48 | 0.37 / 5.59 / 14.90 |
| Key due → independent host tap | 17.16 / 39.35 / 2499.24 | 21.17 / 34.62 / 40.82 |
| Tap → visible echo (nonnegative) | 8.63 / 13.69 / 16.64 | 7.52 / 11.36 / 14.34 |

The lock can still stall a cold frame. Its p95 rounded to zero, so contention was not a consistent explanation for ordinary typing. The host tap includes input queueing, the child, IPC and output flushing. The UI estimate is computed **per key** as queue delay plus the nonnegative delay from the independent tap to the first matching frame. Tap delivery can lag the pane; it is not a precision trace of host internals. The data do not establish a host write bottleneck, so the request protocol and per-key semantics were left alone.

## Reproduce on Windows

Use an isolated source copy, not the installed application. The baseline is `6fdf565` (production code from `885b434` plus test instrumentation) with only `src-tauri/src/tui/perf/hosted_latency.rs` copied from `cfea384` to report revisits and UI estimates identically. Compare against `cfea384`. Run from each copy's `src-tauri` directory, sequentially, using the same unoptimized Cargo test profile:

```powershell
$env:CARGO_BUILD_JOBS = '2'
$env:AETHER_PERF_COUNTS = '3'
cargo test --lib tui::perf::hosted_latency::measure -- --ignored --nocapture --test-threads=1
```

For the table, alternate baseline and candidate for counts **3, 3, 3, 1, 5**, using a separate test process per count. The ignored probe also accepts `1,3,5` in one process. The auxiliary ignored tests are `tui::perf::rebuild_parts`, `tui::perf::pane_paint` and `tui::perf::mirror_tick`.

- The fixture launches its own host process with a newly created temporary `AGENT_RADAR_TERMINAL_DIR`, and uses only that host's IDs. Each test shell runs profile-free Windows PowerShell, emits 11,000 lines of scrollback, then prints a numbered marker and the last input character with a 16 ms sleep. These are controlled workloads, not model invocations.
- The real hosted loop runs in Rail mode at 200×50 with 100 conversation turns, a 5,000-event store, a new step per agent and a chat delta every 100 ms. Events are scripted 95 ms apart after completion, one outstanding action at a time. Terminal typing, Ctrl+B then C, chat typing, Ctrl+B back and Ctrl+B then N are checked in the rendered cells, not just by counting draws. Switch timing starts at the command key, not the prefix.
- ConPTY is real on the child side. The outer Ratatui backend is in memory: no Windows Terminal paint, physical keystroke, desktop compositor, live provider, credential-store access, or production HUD acquisition was timed. No release-mode comparison was made. Other processes varied during the runs; CPU and disk competition are possible amplifiers, not proven causes.

## One and five agents

Single before/after pairs; same units, sample definitions and workload per agent. One agent has no other terminal to switch to. Five have four first switches and 20 revisits.

| 1 agent | Before: p50 / p95 / max | After: p50 / p95 / max |
|---|---:|---:|
| Terminal key → visible echo | 35.97 / 40.92 / 5651.78 | 21.33 / 42.37 / 43.71 |
| UI portion of echo (estimate) | 9.45 / 13.11 / 5622.98 | 8.37 / 13.91 / 17.27 |
| Chat key → visible draft | 16.04 / 2588.43 / 2704.60 | 14.07 / 21.82 / 23.53 |
| Terminal → chat | 17.68 / 22.71 / 50.78 | 13.41 / 24.98 / 52.30 |
| Chat → terminal | 9.78 / 13.35 / 13.47 | 8.34 / 14.73 / 26.82 |

| 5 agents | Before: p50 / p95 / max | After: p50 / p95 / max |
|---|---:|---:|
| Terminal key → visible echo | 28.53 / 2450.01 / 2635.56 | 27.09 / 36.54 / 40.66 |
| UI portion of echo (estimate) | 9.30 / 2435.16 / 2599.08 | 7.64 / 13.84 / 25.76 |
| Chat key → visible draft | 14.63 / 24.13 / 24.95 | 13.05 / 21.77 / 23.70 |
| Switch to a visited terminal | 477.19 / 2770.91 / 2922.63 | 5.60 / 14.33 / 15.83 |
| Terminal → chat | 15.09 / 2262.60 / 2347.17 | 13.13 / 23.14 / 47.88 |
| Chat → terminal | 9.94 / 18.41 / 19.86 | 7.41 / 12.64 / 14.44 |
| All cycles, including first visits | 477.40 / 2922.63 / 3053.99 | 6.11 / 487.72 / 489.17 |

## Remaining opportunities

- **First visit:** the largest remaining visible pause. With three agents a replay still took 324 ms at the median and decoding took 49 ms. The longest observed lock acquisition was 403 ms, even though p95 rounded to zero at every fleet size. Test preparing a fresh parser off-lock first. Before adopting it, verify resize, history, modes, cursor replies and output order during the swap. This is a candidate, not a measured fix.
- **Busy stores:** `observer::Session::mirror` still calls `EventStore::snapshot` on the UI thread when events or visibility change. The store clones visible events under its mutex. In a separate final `mirror_tick` run (50 repetitions, 5,000 events), copy-only p95 was 5.35 ms with one agent and 3.88 ms with five. The synchronous copy-plus-rebuild reference cost 35.05 and 25.61 ms respectively. The amount of history matters even at low agent counts. Profile copying separately on a real feed before considering incremental updates; preserve filtering and reset semantics.
- **Production I/O:** host observation is already threaded. Session listing still visits every session, but the measurements do not implicate that operation as the cause of the pauses. Instrument real console flush, HUD/provider lookup and host listing separately before investing in a new host protocol or batching input.

## Verification

`node scripts/verify.mjs quick` passed. The first unfiltered `node scripts/verify.mjs full` stopped after the main library (6,588 passed, 60 ignored). Four timing/process tests failed:

- `aether::dispatch::tools_tests::natural_comparison_tests::comparison_natural_visual_completion_prompts_only_the_selected_merge`
- `aether::edit::run_tests::timeout_kills_process_tree_and_grandchild`
- `aether::edit::run_tests::node_test_passes_and_fails_and_caps_large_output`
- `verify::exec_tests::a_grandchild_left_behind_by_a_check_that_ends_is_killed_with_the_run`

All four passed with two test threads on both the original production code with the probe and the candidate. This is consistent with load sensitivity, not proof of pre-existing failures. With `CARGO_BUILD_JOBS=2` and `RUST_TEST_THREADS=2`, the full command passed at `cfea384`: both Rust suites including integration tests (6,835 passed, 63 ignored) and npm (126 passed, 3 skipped). No test filters or timeout changes. The ignored performance probes above ran separately.
