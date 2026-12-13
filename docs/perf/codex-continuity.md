# Measuring Codex continuity without provider calls

Aether must never add a resumed thread's entire usage to a one-turn log.
The historical input fixture totals **637,689**, not **2,414,406**. Of those
tokens 526,336 were reported cached, not extra input. Turn 8 added 117,732.
The next reading of 766,359 means 128,670 only with the prior snapshot.
Neither figure measures a bill.

## Reproduce locally

In `src-tauri`, with Cargo dependencies already cached and Node on PATH:

```text
cargo test --offline --lib assistant_codex_native::tests::metering
cargo test --offline --lib assistant_codex_native::tests::metering::compare_cold_and_exact_resume -- --ignored --exact --nocapture
```

The second command selects **only** the synthetic benchmark. Do not run all
ignored tests: other ignored tests can contact providers. A Node child replaces
the CLI, consuming the same synthetic input, fixed answer, model, effort, MCP
configuration and deadline in both cohorts. Each of 20 pairs uses a fresh
process and thread, then a fresh process acknowledging that exact thread.
Aether recreates the runner, not its client's counter book. No provider, real
profile, authentication, external tool or API is needed.

## What is being measured

`Aether::latency().native` is an optional in-memory record for a saved Codex
chat. It contains only microsecond durations and flags. No prompt, arguments,
path, message, provider identifier, or provider error text belongs in it.

| Field | Boundaries |
| --- | --- |
| `setupUs` | Runner entry through local preparation, process spawn, prompt write and stdin close. |
| `resumeUs` | After stdin close to the first matching `thread.started` on resume. Absent for cold, conflicting or missing identity. Includes child initialization; not isolated provider time or proof of history freshness. |
| `firstTextUs` | Entry to the first nonblank assistant text passed to the callback. Not a tool event, reasoning, UI paint or time per token. |
| `totalUs` | Entry through runner return including child teardown. Does not include Aether's outer bridge lifecycle. |
| `resumed`, `failed` | Resume was requested; the runner returned an error. A missing milestone is not a zero-duration sample. |

## Synthetic comparison

Nearest-rank p50 / p95, milliseconds. Each cohort has 20 measurements,
so p95 is one order statistic, not a stable tail estimate.

| Mode | n | Spawn + setup | Resume | First visible text p50 / p95 | Total | Input / cached / output per turn | Idle RAM | Errors / fallbacks |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Cold | 20 | 14.221 / 19.945 | N/A | 116.445 / 148.702 | 128.464 / 159.876 | 100 / 40 / 2 | Not sampled | 0 / 0 |
| Resumed | 20 | 18.654 / 22.270 | 91.563 / 130.772 | 109.109 / 152.254 | 120.035 / 169.328 | 100 / 40 / 2 | Not sampled | 0 / 0 |
| Active | 0 | — | N/A | — | — | — | Not sampled | Not exercised |

Only the process and driver timings are measured. Token values are fixture
inputs. There is no warm transport here; no speed, retention or savings claim
can be made about a provider. The historical observation was on 0.177.3;
the local Codex npm and Windows binary package manifests now report 0.177.4.
No behavior was tested on a logged-in CLI.

## Accounting boundaries

| Source | Unit and fallback |
| --- | --- |
| Codex scoped exec | Treat `turn.completed.usage` as a thread snapshot. Consume at most the first terminal event. Direct turn counts take precedence per known metric; the optional `turn_usage` shape is exercised by the stand-in only, not claimed as CLI support. |
| Codex fresh / ephemeral | Starts at zero. No previous thread is required and an unbound run cannot seed a saved chat. |
| Claude Code | The native result represents one invocation. Uncached input, cache reads and cache creation are distinct. No Codex-style subtraction. |
| AGY ACP | Per-prompt result fields for output and cache reads/writes when present. Input/cache inclusion is unknown; do not infer total input or misses. |
| OpenCode | The current chat reader returns no token report. Unknown, not zero. |
| Direct APIs | Existing per-request meters; do not add a second native row. |

Keep up to 64 snapshots per Aether client in RAM. Only exact thread, model
and conversation scope matches can supply a baseline. A restart, eviction,
scope change, missed report, or unconfirmed identity cannot charge historical
totals. Decreases start a new epoch per counter; subsequent differences need
two valid readings. Cache misses are derived after normalization, never by
subtracting cumulative misses. A change in wire semantics without an observable
signal cannot be detected from increasing numbers alone; revalidate the
adapter on version changes. There is no schema migration or session-file read.

Rollback is local: remove the Codex counter and timing hooks as one unit.
The existing per-turn transport, confirmations, isolation and cursor protocol
remain in use. Reverting accounting would also restore the known overcount.
