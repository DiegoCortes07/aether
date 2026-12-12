# Dispatch and merge chat latency — 221696

The chat displayed progress sooner without waiting for a new animation frame. This measures the terminal UI, not how long a model, a mission launch or Git takes. Full verification was **not green**.

## Reproduce

In `src-tauri`, run `cargo test --lib mission_latency -- --include-ignored --nocapture --test-threads=1`. The measurement uses the real TUI loop, turn thread, console queue and project grouping. A fake engine handles the request and confirmation and emits dispatch tool updates or merge activity. No real launches or user branch integrations are needed.

The input clock starts when a key is due, not when the loop finally reads it. The event clock starts at emission. Both stop at the first matching cells on a 200×50 Ratatui test backend. The fixture uses 100 conversation turns and 5,000 radar events across five simulated sessions. Each active run checks the request, the keyboard approval, all 20 progress markers in order, the final reply and 20 typed characters. Idle uses the same typing schedule without a turn.

## Results on Windows

Median of three per-run p95 values in milliseconds, measured with the same test profile and fixture. Order: before, after, after, before, before, after. Before: `c471455` (probe only over `6a0fe32`). After: `8406540`.

| Scenario | Key → display before | After | Progress → display before | After |
|---|---:|---:|---:|---:|
| Idle | 11.7 | 11.5 | — | — |
| Dispatch | 17.1 | 12.7 | 95.7 | 35.8 |
| Merge request | 17.3 | 11.6 | 80.5 | 35.1 |

- **Turn updates:** the loop could sleep until the next 100 ms animation frame. It now checks the existing bounded turn queue after at most 25 ms of requested sleep, or earlier for input, animation or idle work. This is not a display deadline. Empty polls do not redraw or postpone the radar tick.
- **Radar:** grouping cloned every visible event to obtain the most recent 64 project-bearing entries. The new read applies the same visibility rules under the existing locks and limits before deduplication. Median grouping time dropped from 6.68 to 0.11 ms during dispatch and 8.45 to 0.11 ms during merge.
- **Limits:** physical terminal output, real provider/Git work and post-turn background activity were not timed. The input difference was small and variable; a severe typing stall was not consistently reproduced. A separate loaded run reached 139 ms idle key p95 and 145 ms dispatch progress p95. One preliminary baseline attempt did not finish cleanly and is not part of the six complete runs. These are comparative samples, not guarantees.

## Verification

The installed `aether-worktrees verify --quick` rejected the configuration's `build` key before running tests. The exact configured alternatives were used. `node scripts/verify.mjs quick` passed (126 script tests passed, 3 skipped). Both focused regressions and the display probe passed. Ten existing confirmation, dispatch, grouping, merge and idle checks produced the same outcomes before and after.

`node scripts/verify.mjs full` failed in the main Rust suite, so neither the worktrees crate suite nor the final npm step ran. Run A: 6,482 passed, 5 failed, 58 ignored. Run B with `RUST_TEST_THREADS=4`: 6,483 passed, 4 failed, 58 ignored. No filters or timeout changes.

| Failing test | Run | Evidence |
|---|---|---|
| `aether::direct::tests::mission::resolve_correction_rejects_markers_moved_to_another_file` | A | Integrator timed out; passed in isolation on both builds. |
| `aether::dispatch::tools_tests::terminal_agents_stays_inside_the_budget_and_with_no_agents_says_so` | A, B | Missing last tail line; passed in isolation on both builds. |
| `aether::tests::e2e_memory_tests::when_engram_is_down_the_turn_still_answers_with_the_card_and_an_unavailable_memory` | A | Partial project card; passed in isolation on both builds. |
| `aether::tests::ordinary_project_names_that_look_like_words_for_secrets_still_get_a_card` | A, B | Partial card. Passed in the first isolated comparison; failed again on the changed build in the second, on another name. Cause unresolved. |
| `aether::tests::project_card_tool_is_on_demand_cached_and_invalidates_manifests` | A | Partial project card; passed in isolation on both builds. |
| `aether::direct::tests::deliver::after_trust_clears_the_exact_approved_task_is_delivered_automatically` | B | Automatic delivery did not resume; passed in isolation on both builds. |
| `assistant_codex_native::tests::no_file_with_the_token_is_left_in_the_workspace_and_an_error_never_carries_it` | B | Wrong provider error. A scratch path containing `401` reproduced the same false login diagnosis on both builds. The fake embeds its path in the error and the classifier matches the substring. |

The failing checks exercise backend fixtures rather than the modified turn loop. The card lookup has its own two-second deadline. These are reasons to investigate timing and fixture sensitivity, not proof that every failure predates the change. No unrelated tests, credentials, timeouts, merge policy, activity-card layout or security checks were changed.
