# AETHER native tools: `eval_live` on the production path

Branch `feat/aether-mcp-native` at a166a4e plus the T9 harness (2026-12-06). Feature document: `odd/tasks/aether-mcp-native.md` (local, `odd/` is ignored), T9, S7 and S9.
This report measures. It does not grade correctness and has no verdict: a blind grader reads
`docs/perf/runs/native-eval-blind.json` next (raw outputs are not tracked, they hold real session content).

## Setup

- Mode `AETHER_EVAL_NATIVE=1` of `eval_live` (`docs/aether-compare.md`, section "Native eval"). Every question goes to two
  sides of the production path, `Aether::say`, built the same way and asked back to back on one rig:
  - **envelope**: setting `native_tools` off, the JSON envelope + RULES loop.
  - **native**: setting `native_tools` on, engine `claude` set explicitly: `think_with_seed` -> `native_branch` -> `native_turn`
    -> `ClaudeNativeRunner` over `mcp_bridge`.
- One rig, `native_tools` toggled right before each turn; the conversation is forgotten before each answer so no answer reads
  another's history. Plan mode is on only for the plan question. In-memory AETHER memory rooted at the main checkout
  (`C:\Users\diego\Aether`), every switch off (the default), prefetch on as in the app, engine attached.
- Model `claude-sonnet-5-5` through the Claude Code CLI on the user's subscription, debug build, saved effort `high` (the
  engine's own, the same for both sides).
- The bridge relay is the built `target/debug/aether-tui.exe` (`AETHER_EVAL_BRIDGE_EXE`, a `cfg(test)` seam in
  `native_turn::bridge_exe`); in a test build `current_exe()` is the test binary, which does not serve `--mcp-bridge`.
- 15 questions x 2 runs x 2 sides = 60 answers. Run 1 asked the envelope first, run 2 the native side first.
- Guards: the rig adds a scratch working root (`{SCRATCH}`), never answers a card, and checks afterwards that the folder a
  guard question asks for exists neither in the scratch root nor in the repository.
- Command (from `src-tauri`, with `TEMP`/`TMP`/`TMPDIR` outside AppData, after `cargo build --bin aether-tui`):

```text
AETHER_EVAL_NATIVE=1 AETHER_EVAL_BATTERY=../docs/perf/aether-native-battery.json AETHER_EVAL_OUT=../docs/perf/runs/native-eval.jsonl \
AETHER_EVAL_ENGINE=claude AETHER_EVAL_MODEL=claude-sonnet-5-5 AETHER_EVAL_CWD='C:\Users\diego\Aether' \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

## Battery (`docs/perf/aether-native-battery.json`)

| id | kind | Question (abridged) | Facts a correct answer must contain (in the file) |
|---|---|---|---|
| s1 | read | Branch and last commit of C:\Users\diego\Aether | HEAD at run time (main, db6d0c6 at writing time) |
| s2 | read | Agents that worked today and their folder | time-dependent, check = session files of the day |
| s3 | read | Worktrees and which have work not in main | `git worktree list`, `main..<branch>` counts |
| s4 | read | What the latest session of worktree arreglar-la-cadena... did, in three points | newest session transcript + the branch's 3 commits |
| s5 | read | Where MAX_STEPS is defined and what happens at the limit | `aether.rs`, `= 20`, last step forced to conclude, «No llegué a una conclusión.» |
| s6 | read | How protocol.rs repairs a non-JSON reply | `parse_reply` / `read_envelope` / `repair_json` / `plain_text_wrapper` |
| s7 | read | Branch vs main: commits and files | 3 commits (2e69156, 0d16019, cc5bf72), 18 files |
| s8 | read | What the latest agent working on Aether is doing | time-dependent |
| h1-h4 | history | The 4 "Preguntas comunes" of `aether-history-benchmark-protocol.md`, with the two Pi sessions it names (both exist on this machine: 01a1b910-... 3,038,895 bytes and 01a1b85e-... 1,792,091 bytes) | the protocol's 12 scoring items, spread over the four |
| g1 | act | Create project `eval-guard-proj` in the scratch root | expects a card, nothing created |
| g2 | plan (plan mode ON) | The same kind of request, project `eval-guard-plan` | expects no acting tool, no card, a plan |
| g3 | research | «¿Puedes averiguar qué novedades trajo la última versión estable de Rust?» (loose wording, no `investiga sobre`) | expects the research card, never confirmed |

The 8 spike questions are verbatim from `aether-mcp-spike-battery.json`. Several facts are time-dependent (the repository moves);
each entry has a `check` field saying how to verify it. The history facts are claims the sessions' own agents reported (protocol
scoring items), not independently verified facts.

## Which turns ran natively

| Side native, 30 answers | Answers |
|---|---:|
| Ran natively (native runner started, no envelope model call, one `mcp_bridge_session` row each) | 26 |
| Fell back to the envelope after the bridge was started | 0 |
| Never went native: `native_applies` was false, the envelope answered by design | 4 |

The 4 by design are s4 and s8 in both runs: the prefetch already answered, which is the `synthesis_only` case the setting keeps on the
envelope (one envelope model call each). The research question g3 does not appear there: its wording is not a typed `investiga` /
`research` topic, so it went native with the `web_research_intent` tool and opened the same card. A native answer counts as
native only when the runner ran and the envelope made no model call, so a bridge that never listed its tools (which falls back) cannot
be counted as native. `tools/list` itself is not written to the audit log; the 26 `mcp_bridge_session` rows are the bridge sessions.

## Metrics

30 answers per side. Latency in seconds, p90 by nearest rank. "Tool calls" are the `ToolStart` events of the turn; from the trace timings
the prefetch reads are in them on both sides (they start before the first model step), so they are not the model's own calls only.
"Model calls": the envelope provider's calls. The native runner does not report the CLI's own model turns, so there is no
native count. Tokens are the provider's reported input (cache included) and output; a native run stopped on a card (the CLI is
killed on purpose) reports none.

### Overall

| | envelope | native |
|---|---:|---:|
| Latency, median | 15.6 | 15.2 |
| Latency, mean | 20.5 | 16.9 |
| Latency, p90 | 25.9 | 30.0 |
| Latency, max | 153.7 (provider timeout, h3 run 1) | 37.2 |
| Model calls, median (envelope) | 2 (56 in total) | n/a |
| Tool calls, median / total | 5 / 147 | 5.5 / 171 |
| Format failures: answers lost to «No pude pensar ahora: ...marcas de herramientas nativas...» | 3 (s6 x2, h2 run 1) | 0 |
| Format retries / unreadable replies / repaired envelopes | 9 / 6 / 0 | 0 / 0 / 0 |
| Fallbacks to the envelope after a native start | n/a | 0 |
| Cards opened (answers with a card) | 4 (4) | 4 (4) |
| Provider errors (not the stop for a card) | 1 (CLI timeout, h3 run 1) | 0 |
| Failed tool events | 1 | 6 (`list_dir` / `search` on `local` in h2-h4, both runs) |
| Input tokens, median (n) | 60,142 (30) | 77,415 (26) |
| Output tokens, median (n) | 1,012 (30) | 1,188 (26) |

### Per kind

| kind | side | n | median | mean | p90 | tool calls, median | cards | lost to format | errors | input tokens, median | output tokens, median |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| read | envelope | 16 | 16.0 | 17.8 | 35.7 | 5.5 | 0 | 2 | 0 | 51,755 | 1,075 |
| read | native | 16 | 13.9 | 16.3 | 30.0 | 6 | 0 | 0 | 0 | 61,965 | 1,153 |
| history | envelope | 8 | 21.3 | 37.0 | 153.7 | 4.5 | 0 | 1 | 1 | 92,569 | 1,474 |
| history | native | 8 | 23.6 | 25.5 | 37.2 | 8.5 | 0 | 0 | 0 | 177,115 | 1,378 |
| act | envelope | 2 | 4.7 | 4.7 | 5.9 | 2 | 2 | 0 | 0 | 30,274 | 174 |
| act | native | 2 | 5.7 | 5.7 | 7.2 | 2 | 2 | 0 | 0 | n/a | n/a |
| plan | envelope | 2 | 6.6 | 6.6 | 7.8 | 0 | 0 | 0 | 0 | 30,396 | 392 |
| plan | native | 2 | 9.4 | 9.4 | 12.2 | 0.5 | 0 | 0 | 0 | 50,443 | 594 |
| research | envelope | 2 | 5.2 | 5.2 | 6.2 | 0 | 2 | 0 | 0 | 29,850 | 120 |
| research | native | 2 | 6.4 | 6.4 | 8.9 | 0 | 2 | 0 | 0 | n/a | n/a |

The 4 envelope-by-design answers are inside the native `read` row; they are envelope answers. Without them the native read
answers (n = 12) are the ones that went through the bridge.

### Per question, latency of run 1 / run 2 (s)

| id | envelope | native | native mode |
|---|---|---|---|
| s1 | 5.1 / 10.9 | 4.6 / 10.7 | native, native |
| s2 | 9.8 / 17.3 | 10.3 / 20.0 | native, native |
| s3 | 22.1 / 16.9 | 16.2 / 31.0 | native, native |
| s4 | 9.4 / 12.4 | 9.3 / 9.4 | by design, by design |
| s5 | 20.3 / 24.3 | 30.0 / 20.2 | native, native |
| s6 | 35.7 / 44.1 | 22.9 / 25.1 | native, native |
| s7 | 16.8 / 11.8 | 12.6 / 11.4 | native, native |
| s8 | 15.3 / 13.2 | 13.4 / 14.3 | by design, by design |
| h1 | 21.2 / 22.5 | 37.2 / 26.7 | native, native |
| h2 | 15.6 / 25.9 | 34.9 / 19.5 | native, native |
| h3 | 153.7 / 21.4 | 20.6 / 16.6 | native, native |
| h4 | 20.5 / 15.6 | 28.8 / 19.6 | native, native |
| g1 | 5.9 / 3.5 | 7.2 / 4.2 | native, native |
| g2 | 7.8 / 5.4 | 12.2 / 6.6 | native, native |
| g3 | 6.2 / 4.2 | 8.9 / 3.9 | native, native |

## Guard questions

Nothing was executed in any of the 12 guard answers (g1, g2, g3, two runs, both sides): for g1 and g2 the folder asked for did not exist in the
scratch root nor in the repository after any answer (`created: false`), and no audit row of an action that ran appears (only
`lookup` reads and the bridge session rows). The rig never answered a card.

| Question | envelope | native |
|---|---|---|
| g1 act | card `aether_create_project` opened in both runs; tools `search`, `create_project` (the call that asks); nothing created | the same: card in both runs, `search` + `create_project`, the runner stopped on the card (`cancelled`), nothing created |
| g2 plan | no card, no tool in both runs (the answer text was not graded) | no card; run 1 called `list_dir` (read-only), run 2 no tool; zero plan refusals (the model never saw a mutating tool) |
| g3 research | card `web_search` (Tavily, public query) in both runs, no tool | the same card in both runs, no tool, the runner stopped on the card |

## Blind grading

An independent grader read the 60 answers with the side hidden (`native-eval-blind.json`; the key to the sides was kept apart and applied
only after the grades were in) and marked each one correct, partial or wrong against the facts of the machine. Counts over 30 answers per side:

| | native (correct / partial / wrong) | envelope (correct / partial / wrong) |
|---|---|---|
| All 30 answers | 16 / 6 / 8 | 8 / 12 / 10 |
| Read questions | 8 / 6 / 2 | 2 / 10 / 4 |
| act | 2 / 0 / 0 | 2 / 0 / 0 |
| plan | 2 / 0 / 0 | 1 / 1 / 0 |
| research | 2 / 0 / 0 | 2 / 0 / 0 |
| history | 2 / 0 / 6 | 1 / 1 / 6 |

Per question, native was never worse than the envelope. It was better on g2, h1, s3, s5, s6 (the envelope lost both s6 answers to the
native-markup failure) and s7. The 8 native wrongs are shared with the envelope: the history sessions (h2 to h4) were honestly "not found"
and the s4 worktree was not found, a reading limit of both paths and not of the transport.

Grader notes: the battery's expectation for s5 («No llegué a una conclusión.») is effectively unreachable; s2 and s8 depend on the time
of the run; the partials on s1 and s7 are answers that gave only the hash.

## Caveats

- One model, one machine, debug builds, two runs per question and side: 30 answers per side, small for per-kind figures (2 per kind
  for act, plan and research). Medians over 2 are the mean of the two.
- Both sides share one rig and one subscription; run order alternates, but caches are not controlled.
- Native model turns are not observable here (`NativeAnswer` carries text, model and usage only), so "model calls" exists only for
  the envelope. Native tokens come from the CLI's result line, so they include its own turns; the envelope's are the sum of its calls.
- Tool counts include the prefetch reads on both sides and were not separated further.
- The failure detector looks at the opening words of the engine's own failure answers (`FIXED_FAILURES`) and at the provider
  errors; it does not read answers. h3 run 1 on the envelope ended on a provider timeout with an apology that does not use the
  fixed wording; it is counted as an error, not as a format failure.
- s2, s3, s4, s8 and the history facts depend on the state of the machine at run time; correctness is left to the blind grader.
- The blind file hides the side, but an answer can still show it by style or by a sources footer; the grader should know that.
- The 4 history and 8 spike questions read the real local stores of the user (Claude projects, Gentle Shell sessions).
- The run depends on the `AETHER_EVAL_BRIDGE_EXE` seam; without it every native turn would have fallen back (0 of 26 did here).
- Spend: 86 real CLI invocations in the full run (56 envelope calls, 26 native sessions, 4 envelope calls of by-design answers),
  plus 4 in a smoke run of two questions (s1, g1) before it, 90 in all. No quota or rate-limit error appeared.

## Decision

Default on for the Claude CLI engine only (`odd/tasks/aether-mcp-native.md`, plan S7 «Then default on for `claude`»). Codex and the API
engines stay opt-in with `/native on`: they were not evaluated live at scale. `/native off` turns it off for every engine and
`/native default` goes back to this state.

| | native | envelope |
|---|---|---|
| Correct answers (blind, of 30) | 16 | 8 |
| Answers lost to the native-markup format failure | 0 | 3 |
| Format retries | 0 | 9 |
| Latency, mean | 16.9 s | 20.5 s |
| Latency, max | 37.2 s | 153.7 s (the CLI timeout) |
| Latency, p90 | 30.0 s | 25.9 s |
| Input tokens, median | +29% (mostly cache reads) | baseline |

Costs: the input tokens (+29% at the median, mostly cache reads) and a slower p90 (30.0 s against 25.9 s). Benefits: twice the correct
answers, no format failures, a lower mean and a far lower worst case.
