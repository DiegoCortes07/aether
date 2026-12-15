# Less work per chat update

Two local workloads improved without changing the provider, terminal or context limits.
These are CPU-side timings, not end-to-end response times.

| Workload | Before (ms) | After (ms) |
| --- | ---: | ---: |
| Stream a piece into a 1 KB reply | 1.390 | 0.962 |
| 4 KB reply | 1.760 | 0.949 |
| 16 KB reply | 3.870 | 1.373 |
| 32 KB reply | 6.062 | 2.130 |
| Fit 24 tool results of about 10 KB each | 5.933 | 4.218 |

Windows, Cargo test profile, 2026-12-15. Each number is the median of three run medians
(60 samples each). Order: before, after, after, before, before, after. The baseline
was `908c1b4` with the same probes. Times vary with machine load; tests do not assert them.

## Reproduce offline

From `src-tauri`, run each binary with the same filters. To measure the baseline,
include the new `fit_many_tool_results` test from `src/aether/context_tests.rs` there too.

```sh
cargo test --lib -- --ignored --nocapture --test-threads=1 tui::perf::streamed_piece fit_many_tool_results
```

- **Chat:** the probe appends a word and lays out the transcript at 120 columns.
  Each cached width now keeps the user fold target alongside its rows. Completed
  draft blocks move to the next update; only the displayed copy receives a cursor.
- **Context:** the probe fits UTF-8 tool results into the default prompt budget.
  Rejected sets now cost a length check instead of joining the history and all
  tool payloads. The omission notice counts toward the limit and a single remaining
  result still uses the original head/tail fallback.
