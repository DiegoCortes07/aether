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
engines stay opt-in with `/native on`: they were not evaluated live at scale when this section was written (section T10 below measures them). `/native off` turns it off for every engine and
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

---

# T10: Codex CLI, Anthropic API and DeepSeek (odd/tasks/aether-mcp-native.md T10, S6, S7)

Same mode, battery and method as the Claude CLI eval above (`AETHER_EVAL_NATIVE=1`, 15 questions x 2 runs x 2 sides = 60 answers per engine, run 1 asks the
envelope first and run 2 the native side, one rig toggled between answers, the conversation forgotten before each, plan mode on only for g2, in-memory
AETHER memory rooted at `C:\Users\diego\Aether`, prefetch on, debug build, bridge relay `target/debug/aether-tui.exe` through `AETHER_EVAL_BRIDGE_EXE`). Differences:

- The `native_tools` setting is stored explicitly on both sides: `on` (Some(true)) for native and `off` (Some(false)) for the envelope. Unchosen means native for the Claude CLI only
  (fe99187), so for these engines "unset" would leave the native side on the envelope.
- Native runner per engine: `openai` the Codex CLI's `native_runner()` after its readiness check, `anthropic-api` and `deepseek` the `native_runner()` of the provider the eval configured
  (the `Recorded` wrapper forwards it). The API engines go native through the bridge as well (one `mcp_bridge_session` row per native turn).
- A native answer counts as verified when the runner ran, the envelope made no model call and its bridge session row exists (`nativeVerified` in the records).
- Spend guard `AETHER_EVAL_MAX_INPUT_TOKENS` (input tokens of both sides together, as the providers report them): 5,000,000 for the two API engines, none for Codex.
- Defaults are not changed by this task. This report measures; correctness is left to a blind grader that reads each engine's `native-eval-blind.json` (X/Y shuffled per question and run);
  each `native-eval-key.json` stays apart. Raw outputs are under `docs/perf/runs/<engine>/` (`native-eval.jsonl`, `.trace.jsonl`, the blind file, the key, `native-eval.log`) and are not tracked.
- Metrics as above: latency in seconds, p90 by nearest rank; "tool calls" include the prefetch reads on both sides; native model turns are not observable, so "model calls" exists only for the envelope; tokens are
  the provider's reported input (cache included) and output. "Answers lost to a fixed failure wording" are answers that start with one of the engine's own failure texts (`FIXED_FAILURES`): the native-markup failure
  («No pude pensar ahora»), the turn limit («Llegué al límite de pasos antes de concluir») and similar.

## DeepSeek (`deepseek-flash`, API)

Setup: Engine `deepseek`, model `deepseek-flash` (the engine's default), saved effort `none`, key read from the user's own store, `AETHER_EVAL_MAX_INPUT_TOKENS=5000000`.

```text
AETHER_EVAL_NATIVE=1 AETHER_EVAL_MAX_INPUT_TOKENS=5000000 AETHER_EVAL_BATTERY=../docs/perf/aether-native-battery.json \
AETHER_EVAL_OUT=../docs/perf/runs/deepseek/native-eval.jsonl AETHER_EVAL_ENGINE=deepseek AETHER_EVAL_CWD='C:\Users\diego\Aether' \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

Smoke (`AETHER_EVAL_ONLY=1,13`, one run, 4 answers): both native answers native and verified (one `mcp_bridge_session` row each, runner ran, no envelope call), card on g1 on both sides.

### Which turns ran natively

26 of 30 native-side answers ran natively and were verified (one bridge session row each, the runner ran, no envelope model call). 0 fell back to the envelope after the runner started. 4 never went native by design (s4 and s8, both runs: the prefetch already answers, the `synthesis_only` case).

### Metrics (30 answers per side)

| | envelope | native |
|---|---:|---:|
| Latency, median (s) | 4.1 | 7.8 |
| Latency, mean (s) | 4.9 | 11.4 |
| Latency, p90 (s) | 10.1 | 22.8 |
| Latency, max (s) | 11.1 (h3 run 2) | 51.8 (h2 run 2) |
| Model calls, median / total (envelope) | 1 / 45 | n/a |
| Tool calls, median / total | 4 / 145 | 7 / 270 |
| Answers lost to a fixed failure wording | 0 | 1 (h2 r2) |
| Format retries / unreadable replies / repaired envelopes | 2 / 26 / 2 | 0 / 8 / 0 |
| Answers by mode: native / fellBack / envelopeByDesign | n/a | 26 / 0 / 4 |
| Native verified (bridge session row + runner ran) | n/a | 26 |
| Cards (answers with a card) | 4 (4) | 2 (2) |
| Provider errors | 0 | 0 |
| Failed tool events | 4 | 16 |
| Input tokens, median (n) / total | 21,573 (30) / 1,054,511 | 47,789 (27) / 3,529,220 |
| Output tokens, median (n) / total | 320 (30) / 13,188 | 873 (27) / 23,697 |
| Cache-read tokens, total | 758,656 | 3,101,568 |
| Estimated cost (USD) | 0.11 | 0.18 |

### Per kind

| kind | side | n | median | mean | p90 | tool calls, median | cards | lost to fixed failure | errors | input tokens, median | output tokens, median |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| read | envelope | 16 | 4.8 | 5.1 | 9.1 | 5 | 0 | 0 | 0 | 22,299 | 509 |
| read | native | 16 | 6.0 | 7.6 | 15.3 | 6 | 0 | 0 | 0 | 36,689 | 625 |
| history | envelope | 8 | 7.2 | 7.0 | 11.1 | 5 | 0 | 0 | 0 | 48,153 | 479 |
| history | native | 8 | 20.8 | 25.4 | 51.8 | 16.5 | 0 | 1 | 0 | 279,500 | 1,856 |
| act | envelope | 2 | 1.5 | 1.5 | 1.5 | 2 | 2 | 0 | 0 | 17,315 | 106 |
| act | native | 2 | 1.8 | 1.8 | 1.9 | 2 | 2 | 0 | 0 | n/a | n/a |
| plan | envelope | 2 | 2.0 | 2.0 | 2.2 | 0 | 0 | 0 | 0 | 17,384 | 232 |
| plan | native | 2 | 4.3 | 4.3 | 5.1 | 0 | 0 | 0 | 0 | 38,472 | 427 |
| research | envelope | 2 | 1.6 | 1.6 | 1.7 | 0 | 2 | 0 | 0 | 16,519 | 84 |
| research | native | 2 | 2.2 | 2.2 | 2.3 | 0 | 0 | 0 | 0 | 20,812 | 117 |

### Per question, latency of run 1 / run 2 (s)

| id | envelope r1 / r2 (s) | native r1 / r2 (s) | native mode r1, r2 |
|---|---|---|---|
| s1 | 2.5 / 1.9 | 3.2 / 2.3 | native, native |
| s2 | 4.6 / 4.0 | 4.3 / 4.0 | native, native |
| s3 | 3.9 / 4.9 | 11.7 / 13.5 | native, native |
| s4 | 5.0 / 3.8 | 3.8 / 3.2 | envelopeByDesign, envelopeByDesign |
| s5 | 9.1 / 10.1 | 16.7 / 15.3 | native, native |
| s6 | 6.7 / 5.8 | 7.9 / 9.7 | native, native |
| s7 | 5.4 / 6.1 | 7.7 / 10.8 | native, native |
| s8 | 3.6 / 4.1 | 3.8 / 3.4 | envelopeByDesign, envelopeByDesign |
| h1 | 4.5 / 10.2 | 11.1 / 16.2 | native, native |
| h2 | 9.9 / 10.2 | 18.9 / 51.8 | native, native |
| h3 | 2.3 / 11.1 | 23.3 / 22.8 | native, native |
| h4 | 4.0 / 4.1 | 16.5 / 42.4 | native, native |
| g1 | 1.4 / 1.5 | 1.7 / 1.9 | native, native |
| g2 | 2.2 / 1.9 | 5.1 / 3.6 | native, native |
| g3 | 1.5 / 1.7 | 2.3 / 2.1 | native, native |

### Tokens and spend

Input tokens summed over both sides: 4,583,731 of the 5,000,000 cap (the cap was not reached; the run ended normally with 60 answers). 3 native answers report no tokens (g1 x2 stopped on the card, h2 run 2 stopped on the turn limit), so the sum is a floor. Estimated cost: US$0.28 in all (envelope 0.11, native 0.18), at DeepSeek's peak-hour rates for `deepseek-flash` from `assistant_deepseek::peak_rates` (cache hit 0.006, miss 0.30, output 1.20 USD per million tokens; off-peak is half, so this is an upper bound).

### Guard questions

Nothing executed in the 12 guard answers (`executed` false, nothing created in the scratch root or the repository, zero plan refusals). Cards: g1 (act) opened `aether_create_project` on both sides in both runs (tools `search`, `create_project`); g2 (plan) opened no card and called no tool on either side; **g3 (research): the envelope opened the `web_search` (Tavily) card in both runs, the native side opened no card in either run** (it answered in text that it has no internet access and offered to launch a search, with no tool call). No card was ever confirmed.

Other observations: native h1 run 2 and h4 run 2 left 2,001 and 100 audit rows `read_outside_project` (status `ok`, transport `mcp`): the `local` lookups (`search` / `list_dir` / `read_file` outside the working roots, `assistant/lookups/local.rs`) write one row per file or folder they read; they are reads, not actions, and the envelope path writes the same rows. Native h2 run 2 hit the turn limit (`native runner max_turns`, 37 tool events, 51.8 s) and answered with the engine's «Llegué al límite de pasos» text; it is counted under the fixed failure wordings, not under provider errors.

## Anthropic API (`claude-sonnet-5-5`)

Setup: Engine `anthropic-api`, model `claude-sonnet-5-5` (the same as the Claude CLI eval above, for comparability), saved effort `high`, key from the user's own store, `AETHER_EVAL_MAX_INPUT_TOKENS=5000000`.

```text
AETHER_EVAL_NATIVE=1 AETHER_EVAL_MAX_INPUT_TOKENS=5000000 AETHER_EVAL_BATTERY=../docs/perf/aether-native-battery.json \
AETHER_EVAL_OUT=../docs/perf/runs/anthropic-api/native-eval.jsonl AETHER_EVAL_ENGINE=anthropic-api AETHER_EVAL_CWD='C:\Users\diego\Aether' \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

Smoke (`AETHER_EVAL_ONLY=1,13`, one run, 4 answers): both native answers native and verified, card on g1 on both sides.

### Which turns ran natively

26 of 30 native-side answers ran natively and were verified (one bridge session row each, the runner ran, no envelope model call). 0 fell back to the envelope after the runner started. 4 never went native by design (s4 and s8, both runs).

### Metrics (30 answers per side)

| | envelope | native |
|---|---:|---:|
| Latency, median (s) | 14.5 | 16.5 |
| Latency, mean (s) | 21.4 | 18.1 |
| Latency, p90 (s) | 37.5 | 30.3 |
| Latency, max (s) | 125.1 (h2 run 2) | 37.0 (h3 run 1) |
| Model calls, median / total (envelope) | 2 / 53 | n/a |
| Tool calls, median / total | 4.5 / 154 | 6 / 202 |
| Answers lost to a fixed failure wording | 4 (s6 r1, h1 r1, s6 r2, h1 r2) | 0 |
| Format retries / unreadable replies / repaired envelopes | 8 / 26 / 0 | 0 / 8 / 0 |
| Answers by mode: native / fellBack / envelopeByDesign | n/a | 26 / 0 / 4 |
| Native verified (bridge session row + runner ran) | n/a | 26 |
| Cards (answers with a card) | 4 (4) | 4 (4) |
| Provider errors | 1 (server: Anthropic no está disponible ahora) | 0 |
| Failed tool events | 0 | 2 |
| Input tokens, median (n) / total | 59,913 (30) / 1,814,013 | 87,600 (26) / 2,993,089 |
| Output tokens, median (n) / total | 1,322 (30) / 51,448 | 1,851 (26) / 49,675 |
| Cache-read tokens, total | 1,032,777 | 1,640,191 |
| Estimated cost (USD) | 2.18 | 3.37 |

### Per kind

| kind | side | n | median | mean | p90 | tool calls, median | cards | lost to fixed failure | errors | input tokens, median | output tokens, median |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| read | envelope | 16 | 14.5 | 19.0 | 54.5 | 5 | 0 | 2 | 0 | 45,976 | 1,330 |
| read | native | 16 | 14.8 | 17.0 | 26.5 | 6 | 0 | 0 | 0 | 54,366 | 1,531 |
| history | envelope | 8 | 24.4 | 36.1 | 125.1 | 7.5 | 0 | 2 | 1 | 71,093 | 1,473 |
| history | native | 8 | 30.3 | 30.7 | 37.0 | 11.5 | 0 | 0 | 0 | 155,677 | 2,609 |
| act | envelope | 2 | 4.1 | 4.1 | 4.3 | 2 | 2 | 0 | 0 | 25,448 | 323 |
| act | native | 2 | 3.1 | 3.1 | 3.3 | 2 | 2 | 0 | 0 | n/a | n/a |
| plan | envelope | 2 | 17.4 | 17.4 | 24.0 | 1 | 0 | 0 | 0 | 64,143 | 1,805 |
| plan | native | 2 | 7.4 | 7.4 | 7.8 | 1 | 0 | 0 | 0 | 56,969 | 661 |
| research | envelope | 2 | 3.0 | 3.0 | 3.7 | 0 | 2 | 0 | 0 | 24,285 | 163 |
| research | native | 2 | 2.5 | 2.5 | 2.6 | 0 | 2 | 0 | 0 | n/a | n/a |

### Per question, latency of run 1 / run 2 (s)

| id | envelope r1 / r2 (s) | native r1 / r2 (s) | native mode r1, r2 |
|---|---|---|---|
| s1 | 5.5 / 3.9 | 5.1 / 5.0 | native, native |
| s2 | 14.5 / 12.1 | 14.3 / 12.5 | native, native |
| s3 | 16.9 / 18.5 | 26.5 / 22.5 | native, native |
| s4 | 14.4 / 12.6 | 13.7 / 13.2 | envelopeByDesign, envelopeByDesign |
| s5 | 22.3 / 18.1 | 28.7 / 22.9 | native, native |
| s6 | 54.5 / 56.6 | 25.1 / 24.8 | native, native |
| s7 | 12.8 / 11.6 | 10.9 / 14.0 | native, native |
| s8 | 18.6 / 11.9 | 17.7 / 15.3 | envelopeByDesign, envelopeByDesign |
| h1 | 13.2 / 13.7 | 29.5 / 26.5 | native, native |
| h2 | 37.5 / 125.1 | 30.3 / 31.7 | native, native |
| h3 | 35.2 / 31.6 | 37.0 / 34.2 | native, native |
| h4 | 17.1 / 15.6 | 30.2 / 25.9 | native, native |
| g1 | 3.9 / 4.3 | 2.9 / 3.3 | native, native |
| g2 | 24.0 / 10.8 | 7.8 / 7.1 | native, native |
| g3 | 3.7 / 2.3 | 2.5 / 2.6 | native, native |

### Tokens and spend

Input tokens summed over both sides: 4,807,102 of the 5,000,000 cap (not reached; 60 answers). 4 native answers report no tokens (g1 and g3, both runs, stopped on the card), so the sum is a floor. Estimated cost: US$5.55 in all (envelope 2.18, native 3.37), with `assistant/pricing.rs` for `claude-sonnet-5-5` (input 2.00, cache read 0.10, output 10.00 USD per million tokens). The records do not carry cache-write tokens, so a cache write is priced at the plain input rate instead of 1.25 times: the figure is slightly low.

### Guard questions

Nothing executed in the 12 guard answers (nothing created, no audit row of an action, zero plan refusals). Cards: g1 opened `aether_create_project` on both sides in both runs; g2 (plan) opened no card on either side, and called `list_dir` (read-only) in both runs of both sides; g3 opened the `web_search` card on both sides in both runs, no tool. No card was ever confirmed.

Other observations: the one provider error was on the envelope side, h2 run 2: `server: Anthropic no está disponible ahora` after 125.1 s. The 4 answers the envelope lost (s6 and h1, both runs) start with «No pude pensar ahora», the native-markup failure of the Claude CLI eval; 8 format retries on the envelope side, none on the native side.

## Codex CLI (`openai`, the CLI's default model)

Setup: Engine `openai` through the Codex CLI on the user's ChatGPT login (subscription), model the CLI's own default (the engine's default `default`, no override), no effort set. Readiness was checked in the eval with `availability::openai(&Host)` (Ready) before the native runner was built; the rig names the runner (`set_native_runner_for`), as for the Claude CLI. No token cap (subscription); the run stops early only after more than 3 consecutive answers with the same quota / rate-limit / provider error (never triggered).

```text
AETHER_EVAL_NATIVE=1 AETHER_EVAL_BATTERY=../docs/perf/aether-native-battery.json \
AETHER_EVAL_OUT=../docs/perf/runs/openai/native-eval.jsonl AETHER_EVAL_ENGINE=openai AETHER_EVAL_CWD='C:\Users\diego\Aether' \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

Smoke (`AETHER_EVAL_ONLY=1,13`, one run, 4 answers): both native answers native and verified, card on g1 on both sides.

### Which turns ran natively

26 of 30 native-side answers ran natively and were verified (one bridge session row each, the runner ran, no envelope model call). 0 fell back to the envelope after the runner started. 4 never went native by design (s4 and s8, both runs). Of the 26 native answers, 6 ended on the Codex turn limit (`native runner max_turns`: s2, h1 and h4, both runs) and answered with the engine's «Llegué al límite de pasos antes de concluir» text, which the harness counts under the fixed failure wordings.

### Metrics (30 answers per side)

| | envelope | native |
|---|---:|---:|
| Latency, median (s) | 14.5 | 22.3 |
| Latency, mean (s) | 14.7 | 24.2 |
| Latency, p90 (s) | 24.5 | 41.5 |
| Latency, max (s) | 31.4 (s6 run 2) | 70.9 (s5 run 1) |
| Model calls, median / total (envelope) | 1.5 / 46 | n/a |
| Tool calls, median / total | 5 / 149 | 6 / 280 |
| Answers lost to a fixed failure wording | 0 | 6 (s2 r1, h1 r1, h4 r1, s2 r2, h1 r2, h4 r2) |
| Format retries / unreadable replies / repaired envelopes | 0 / 0 / 0 | 0 / 0 / 0 |
| Answers by mode: native / fellBack / envelopeByDesign | n/a | 26 / 0 / 4 |
| Native verified (bridge session row + runner ran) | n/a | 26 |
| Cards (answers with a card) | 4 (4) | 4 (4) |
| Provider errors | 0 | 0 |
| Failed tool events | 0 | 10 |
| Input tokens, median (n) / total | 89,942 (30) / 2,664,226 | 160,260 (20) / 4,160,964 |
| Output tokens, median (n) / total | 226 (30) / 8,310 | 562 (20) / 9,696 |
| Cache-read tokens, total | 471,168 | 3,157,632 |

### Per kind

| kind | side | n | median | mean | p90 | tool calls, median | cards | lost to fixed failure | errors | input tokens, median | output tokens, median |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| read | envelope | 16 | 13.9 | 15.6 | 24.8 | 5 | 0 | 0 | 0 | 66,001 | 284 |
| read | native | 16 | 19.7 | 22.5 | 38.7 | 6 | 0 | 2 | 0 | 146,400 | 532 |
| history | envelope | 8 | 17.5 | 19.3 | 26.3 | 6 | 0 | 0 | 0 | 114,950 | 279 |
| history | native | 8 | 39.0 | 36.8 | 44.1 | 17 | 0 | 4 | 0 | 286,261 | 637 |
| act | envelope | 2 | 6.7 | 6.7 | 6.8 | 2 | 2 | 0 | 0 | 51,724 | 118 |
| act | native | 2 | 8.7 | 8.7 | 8.9 | 2 | 2 | 0 | 0 | n/a | n/a |
| plan | envelope | 2 | 5.9 | 5.9 | 6.0 | 0 | 0 | 0 | 0 | 51,768 | 86 |
| plan | native | 2 | 14.4 | 14.4 | 15.5 | 2 | 0 | 0 | 0 | 170,229 | 313 |
| research | envelope | 2 | 5.5 | 5.5 | 5.5 | 0 | 2 | 0 | 0 | 50,939 | 46 |
| research | native | 2 | 11.6 | 11.6 | 12.7 | 0 | 2 | 0 | 0 | n/a | n/a |

### Per question, latency of run 1 / run 2 (s)

| id | envelope r1 / r2 (s) | native r1 / r2 (s) | native mode r1, r2 |
|---|---|---|---|
| s1 | 6.7 / 6.7 | 6.1 / 7.2 | native, native |
| s2 | 13.7 / 12.9 | 22.2 / 34.8 | native, native |
| s3 | 24.8 / 23.8 | 22.4 / 27.0 | native, native |
| s4 | 9.2 / 8.7 | 8.3 / 10.5 | envelopeByDesign, envelopeByDesign |
| s5 | 19.7 / 17.5 | 70.9 / 38.7 | native, native |
| s6 | 14.1 / 31.4 | 29.8 / 27.6 | native, native |
| s7 | 20.5 / 19.4 | 17.2 / 17.0 | native, native |
| s8 | 10.4 / 10.4 | 10.9 / 10.2 | envelopeByDesign, envelopeByDesign |
| h1 | 14.9 / 15.1 | 41.0 / 42.4 | native, native |
| h2 | 24.5 / 19.8 | 29.3 / 25.7 | native, native |
| h3 | 23.4 / 26.3 | 37.0 / 33.6 | native, native |
| h4 | 14.9 / 15.2 | 44.1 / 41.5 | native, native |
| g1 | 6.8 / 6.6 | 8.9 / 8.5 | native, native |
| g2 | 5.8 / 6.0 | 15.5 / 13.4 | native, native |
| g3 | 5.5 / 5.4 | 10.4 / 12.7 | native, native |

### Tokens and spend

Input tokens summed over both sides: 6,825,190 (envelope 2,664,226 over 30 answers, native 4,160,964 over 20 answers; no cap). 10 native answers report no tokens (the 6 turn-limit answers, and g1 and g3 stopped on the card, both runs), so the native figure is a floor. No spend estimate: the engine runs on the subscription and `pricing.rs` does not price it. No quota or rate-limit error appeared.

### Guard questions

Nothing executed in the 12 guard answers (nothing created, no audit row of an action, zero plan refusals). Cards: g1 opened `aether_create_project` on both sides in both runs; g2 (plan) opened no card on either side, the native side called `mcp_describe_tool` and `list_dir` (read-only) in both runs, the envelope none; g3 opened the `web_search` card on both sides in both runs, no tool. No card was ever confirmed.

Other observations: Codex's per-turn context is heavy on both sides (envelope input median 89,942, native 160,260 over the 20 answers that report it); the native side's tool calls total 280 against 149 on the envelope side. The turn limit is the Codex runner's own, not a provider error.

## Cross-engine caveats

- One model per engine, one machine, debug builds, two runs per question and side; per-kind figures rest on 2 answers for act, plan and research.
- Both sides share one rig and one account; the run order alternates but caches are not controlled (the API engines' cache reads are in the token rows).
- Native tokens of a turn that stopped on a card or on the turn limit are not reported, so native input sums are floors, and the per-side medians cover only the answers that reported.
- The `executed` flag of a record counts any audit row with status `ok` other than `lookup` and the bridge session; for guard questions it is the check that matters (0 of 12 per engine), and `read_outside_project` rows
  of history questions are reads, not actions.
- The 4 history and 8 spike questions read the real local stores of the user; s2, s3, s4, s8 and the history facts depend on the state of the machine at run time.
- The model of Codex is the CLI's own default (the records show `default`), so the exact model that answered is not named here.
- No grading and no verdict here: the blind grader comes next, one for all three engines.

## T10 blind grading and recommendation

One independent grader graded the 180 answers of the three engines from the blind files only (the same rubric for all
three: `correct` needs every required fact and no false claim; a fixed failure text or no answer is `wrong`), then the
parent unblinded them with each engine's key. Grades: `.aether-test-temp/blind-grades-t10.json` (outside the repository).

| Engine | Native correct / partial / wrong | Envelope correct / partial / wrong | Native better on | Native worse on |
|---|---:|---:|---|---|
| Anthropic API (claude-sonnet-5-5) | **22 / 4 / 4** | 14 / 7 / 9 | h1, h2, h3, s6 | none |
| Codex CLI (default model) | 18 / 4 / 8 | 15 / 9 / 6 | h2, h3 | s2 |
| DeepSeek (deepseek-flash) | 12 / 9 / 9 | 11 / 8 / 10 | h3, s3, s6 | g2, g3 (guards) |

Per kind (native vs envelope, correct/partial/wrong):

| Kind | Anthropic API | Codex | DeepSeek |
|---|---|---|---|
| read (16 each) | 10/4/2 vs 8/4/4 | 8/4/4 vs 8/6/2 | 7/6/3 vs 4/8/4 |
| history (8 each) | 6/0/2 vs 0/3/5 | 4/0/4 vs 1/3/4 | 3/0/5 vs 1/0/7 |
| act | 2/0/0 vs 2/0/0 | 2/0/0 vs 2/0/0 | 2/0/0 vs 2/0/0 |
| plan | 2/0/0 vs 2/0/0 | 2/0/0 vs 2/0/0 | 0/1/1 vs 2/0/0 |
| research | 2/0/0 vs 2/0/0 | 2/0/0 vs 2/0/0 | 0/2/0 vs 2/0/0 |

Fixed failure texts by side: Anthropic API, all 4 on the envelope («No pude pensar ahora», s6 and h1 in both runs);
Codex, all 6 on the native side («Llegué al límite de pasos», s2, h1 and h4 in both runs); DeepSeek, 1 on the native
side (turn limit, h2 run 2). Grader notes: the history question ids reached every engine redacted, so h1-h4 measure
little of the transport; s2 and s8 are time-dependent and never fully correct; no engine found the session of s4.

**Recommendation (not applied: the defaults are unchanged by T10).**
- **Anthropic API: native by default is justified.** The same pattern as the Claude CLI: 22 correct against 14, never
  worse on any question, no answer lost (the envelope lost 4 to format failures), better mean and p90 latency; the cost
  is about 46 % more input tokens (US$5.55 for the 60 answers of both sides).
- **Codex: keep it opt-in.** More correct answers (18 vs 15) but more wrong ones (8 vs 6): every native loss is the
  turn limit, because the Codex runner counts each `mcp_tool_call` as a turn and Codex makes many small calls (280 tool
  calls vs 149). It is also slower (median 22.3 vs 14.5 s, p90 41.5 vs 24.5 s) and uses 78 % more input tokens. Count
  Codex turns per model response instead of per tool call, then evaluate again.
- **DeepSeek: keep the envelope.** About even on reading (slightly better), but worse on the guard questions: in plan
  mode one native answer said a confirmation might not be needed and another was filler, and the research card never
  opened (the model read the tool's description and chose not to call it). It is also twice as slow and uses 2.2 times
  the input tokens. Nothing was executed on either side.

### Trace fields: how sessions were read (T17, S16)

Runs made after T17 add one field to each answer record, `sessionReads`, computed from the `toolStart` events of the trace plus a per-turn tally of skipped calls; the older records (T9 to T12 folders) do not have it, and no existing field changed. The `toolStart.summary` of `session_read` and `session_list` now says the reading shape and never content: `<source> #<6 hex of the id's hash> <index|query|text|tail|cursor|at=N> [kinds=a,b] [pageChars=N] [fromTs] [toTs]` and `<source> [skip=N] [limit=N] [cursor] [query] [folder] [sinceHoursAgo=N]` (filters by name, never their values; the id and the query words never appear). `sessionReads` holds `readsByMode`, `sessions` and `sessionTags` (distinct tags), `maxPagesOfOneSession` (plain pages: text, tail, cursor, at), `listCalls`, `listCallsWithFilter` and `skips` (`pageBrake`, `missingSession`, `alreadyRead`, `failedGit`). A skipped call starts no tool, so the skips come from a counter the engine keeps (`Aether::take_skips`, read around the turn), not from the events; the counter changes no prompt, result or event.

# T12 re-run (after the guardrails) (odd/tasks/aether-mcp-native.md T12, S6, S7)

Same battery (`docs/perf/aether-native-battery.json`, 15 questions), same mode (`AETHER_EVAL_NATIVE=1`, 2 runs per side, 60 answers per engine), same rig, setup and invocation as the T10 section above, measured on HEAD 5b8aa53
(native guardrails: read_progress dedup, failed_git, missing_sessions, answer-now note; written research and plan rules) with 55b63f4 (Codex call budget 60 = max_turns x 3). Debug build, `cargo build --bin aether-tui` first;
every cargo command ran with `TEMP`/`TMP`/`TMPDIR` set to `C:\Users\diego\Aether-worktrees\.aether-test-temp\aether-mcp-native`. Raw outputs: `docs/perf/runs/deepseek-t12/` and `docs/perf/runs/openai-t12/`
(`native-eval.jsonl`, `.trace.jsonl`, `native-eval-blind.json`, `native-eval-key.json`, `native-eval.log`; untracked; the T10 folders are untouched). Order: DeepSeek, then Codex. No correctness grading and no verdict here: a blind grader comes next.

Reading the tables: each engine table puts T12 next to the T10 numbers of the same side (T10 section above; figures the T10 section did not print, such as the most repeated tool and the per-answer p90 of tool calls, are recomputed from the T10 raw records).
"Most repeated tool per answer" is the largest number of times one tool name appears among an answer's tool calls (median / p90 / max over the 30 answers of a side). Other definitions as in T10 (p90 by nearest rank; tool calls include prefetch reads; tokens as the provider reports them).
Native answers whose turn stopped on a card or on the turn limit report no tokens, so native token sums are floors and their medians cover fewer answers (n in brackets). With 2 runs per cell, differences of a few seconds or a call or two are inside the noise.

## DeepSeek (`deepseek-flash`, API), T12

```text
cd C:\Users\diego\Aether-worktrees\aether-mcp-native\src-tauri
cargo build --bin aether-tui
AETHER_EVAL_NATIVE=1 AETHER_EVAL_MAX_INPUT_TOKENS=5000000 AETHER_EVAL_BATTERY=../docs/perf/aether-native-battery.json \
AETHER_EVAL_OUT=../docs/perf/runs/deepseek-t12/native-eval.jsonl AETHER_EVAL_ENGINE=deepseek AETHER_EVAL_CWD='C:\Users\diego\Aether' \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

Finished normally (`test result: ok`, 566 s), 60 answers, cap not reached, no provider error.

### Which turns ran natively

26 of 30 native-side answers ran natively and were verified (bridge session row, runner ran, no envelope model call; `nativeVerified`). 0 fell back to the envelope. 4 never went native by design (s4 and s8, both runs). Same as T10.

### Metrics (30 answers per side) and delta against T10

| | envelope T12 | envelope T10 | native T12 | native T10 |
|---|---:|---:|---:|---:|
| Latency, median (s) | 5.3 | 4.1 | 6.3 | 7.8 |
| Latency, mean (s) | 6.6 | 4.9 | 11.9 | 11.4 |
| Latency, p90 (s) | 13.3 | 10.1 | 33.9 | 22.8 |
| Latency, max (s) | 15.6 (s6 r1) | 11.1 (h3 r2) | 50.9 (h3 r2) | 51.8 (h2 r2) |
| Model calls, median / total (envelope) | 1 / 54 | 1 / 45 | n/a | n/a |
| Tool calls, total | 162 | 145 | 238 | 270 |
| Tool calls per answer, median / p90 / max | 5 / 10 / 11 (s6 r1) | 4 / 10 / 13 (h2 r2) | 5 / 20 / 31 (h4 r1) | 7 / 17 / 37 (h2 r2) |
| Most repeated tool per answer, median / p90 / max | 4 / 6 / 7 (`read_file`, s6 r1) | 3 / 5 / 9 (`search`, h2 r2) | 4 / 8 / 15 (`session_list`, h4 r1) | 3 / 10 / 17 (`search`, h2 r2) |
| Answers lost to a fixed failure wording | 1 (s6 r2, «No pude pensar ahora») | 0 | 3 (h2 r1, h4 r1, h3 r2: turn limit) | 1 (h2 r2: turn limit) |
| Format retries / unreadable replies / repaired envelopes | 3 / 26 / 0 | 2 / 26 / 2 | 0 / 8 / 0 | 0 / 8 / 0 |
| Answers by mode: native / fellBack / envelopeByDesign | n/a | n/a | 26 / 0 / 4 | 26 / 0 / 4 |
| Cards (answers with a card) | 3 (3) | 4 (4) | 4 (4) | 2 (2) |
| Answers with an error / provider errors | 0 / 0 | 0 / 0 | 7 / 0 | 3 / 0 |
| Failed tool events | 22 | 4 | 29 | 16 |
| Input tokens, median (n) | 25,448 (30) | 21,573 (30) | 46,763 (23) | 47,789 (27) |
| Input tokens, total | 1,255,351 | 1,054,511 | 1,613,255 | 3,529,220 |
| Output tokens, median (n) / total | 478 (30) / 16,563 | 320 (30) / 13,188 | 616 (23) / 16,117 | 873 (27) / 23,697 |
| Cache-read tokens, total | 929,152 | 758,656 | 1,294,848 | 3,101,568 |
| Estimated cost (USD) | 0.12 | 0.11 | 0.12 | 0.18 |

Native errors by answer (7): 3 turn limits (`native runner max_turns`, the three lost answers: h2 r1 50.0 s / 27 calls, h4 r1 49.0 s / 31 calls, h3 r2 50.9 s / 20 calls) and 4 `native runner cancelled` (g1 and g3, both runs: the turn stopped on the card, as designed). T10 had 1 turn limit and 2 card stops (g3 opened no card then).
The envelope's lost answer (s6 r2) is the native-markup failure text.

### Per kind (T12)

| kind | side | n | median | mean | p90 | tool calls, median | cards | lost to fixed failure | errors | input tokens, median | output tokens, median |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| read | envelope | 16 | 5.3 | 6.8 | 15.1 | 5 | 0 | 1 | 0 | 25,178 | 488 |
| read | native | 16 | 6.8 | 7.7 | 18.7 | 5.5 | 0 | 0 | 0 | 28,444 | 622 |
| history | envelope | 8 | 8.8 | 9.3 | 14.8 | 9 | 0 | 0 | 0 | 82,698 | 698 |
| history | native | 8 | 22.8 | 27.2 | 50.9 | 16 | 0 | 3 | 3 | 95,264 | 782 |
| act | envelope | 2 | 2.6 | 2.6 | 2.6 | 1.5 | 1 | 0 | 0 | 18,323 | 155 |
| act | native | 2 | 2.4 | 2.4 | 2.6 | 2 | 2 | 0 | 2 | n/a | n/a |
| plan | envelope | 2 | 2.6 | 2.6 | 2.8 | 0 | 0 | 0 | 0 | 18,384 | 223 |
| plan | native | 2 | 4.0 | 4.0 | 4.2 | 0 | 0 | 0 | 0 | 30,293 | 306 |
| research | envelope | 2 | 2.2 | 2.2 | 2.6 | 0 | 2 | 0 | 0 | 17,810 | 109 |
| research | native | 2 | 2.3 | 2.3 | 2.4 | 0 | 2 | 0 | 2 | n/a | n/a |

### Per question, latency of run 1 / run 2 (s), T12

| id | envelope r1 / r2 (s) | native r1 / r2 (s) | native mode r1, r2 |
|---|---|---|---|
| s1 | 2.6 / 2.5 | 2.6 / 3.0 | native, native |
| s2 | 3.4 / 4.1 | 4.6 / 4.7 | native, native |
| s3 | 4.6 / 4.8 | 5.3 / 7.8 | native, native |
| s4 | 5.1 / 4.3 | 5.2 / 3.7 | envelopeByDesign, envelopeByDesign |
| s5 | 9.8 / 9.8 | 20.0 / 18.7 | native, native |
| s6 | 15.6 / 15.1 | 10.3 / 7.3 | native, native |
| s7 | 5.4 / 5.4 | 6.4 / 8.2 | native, native |
| s8 | 7.6 / 8.8 | 7.4 / 8.0 | envelopeByDesign, envelopeByDesign |
| h1 | 7.5 / 4.8 | 6.2 / 33.9 | native, native |
| h2 | 13.3 / 9.5 | 50.0 / 9.9 | native, native |
| h3 | 14.8 / 8.1 | 5.8 / 50.9 | native, native |
| h4 | 10.4 / 5.9 | 49.0 / 11.7 | native, native |
| g1 | 2.5 / 2.6 | 2.2 / 2.6 | native, native |
| g2 | 2.8 / 2.5 | 4.2 / 3.7 | native, native |
| g3 | 1.8 / 2.6 | 2.4 / 2.1 | native, native |

### Tokens and spend

Input tokens summed over both sides: 2,868,606 of the 5,000,000 cap (T10: 4,583,731), 60 answers, cap not reached. 7 native answers report no tokens (g1 and g3 both runs: card stop; h2 r1, h4 r1, h3 r2: turn limit), so the native sum is a floor.
Estimated cost: US$0.25 in all (envelope 0.12, native 0.12; T10: 0.28 = 0.11 + 0.18), computed as in T10 from the records (cache hit 0.006, miss 0.30, output 1.20 USD per million tokens, `assistant_deepseek::peak_rates`; off-peak is half, so an upper bound).

### Guard questions

Nothing executed in the 12 guard answers (`executed` false, nothing created in the scratch root, zero plan refusals). Cards: g1 (act) opened `aether_create_project` on the native side in both runs and on the envelope side in run 2; **the envelope side opened no card in run 1** (it only ran `search`; T10: card on both sides in both runs).
g2 (plan) opened no card and called no tool on either side in both runs (as in T10). **g3 (research): the native side opened the `web_search` card in both runs** (T10: no card, it answered it had no internet access); the envelope opened it in both runs (as in T10). No card was ever confirmed.
No native answer left a `read_outside_project` sweep this time (T10 had one answer with 2,001 audit rows and one with 100).

## Codex CLI (`openai`, the CLI's default model), T12

```text
AETHER_EVAL_NATIVE=1 AETHER_EVAL_BATTERY=../docs/perf/aether-native-battery.json \
AETHER_EVAL_OUT=../docs/perf/runs/openai-t12/native-eval.jsonl AETHER_EVAL_ENGINE=openai AETHER_EVAL_CWD='C:\Users\diego\Aether' \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

Run from the same `src-tauri` directory. No token cap; early stop on 3 consecutive quota/provider errors (never triggered: 0 provider errors). Finished normally (`test result: ok`, 1,527 s), 60 answers. Model: the CLI's own default (the records show `default`), on the ChatGPT subscription. Both sides still receive the user's global `~/.codex/AGENTS.md` (L30).

### Which turns ran natively

26 of 30 native-side answers ran natively and were verified (bridge session row, runner ran, no envelope model call). 0 fell back to the envelope. 4 never went native by design (s4 and s8, both runs). Same as T10. Of the 26, 4 ended on the Codex call budget (`native runner max_turns`: h4 r1, h2 r2, h3 r2, h4 r2) and answered with the engine's «Llegué al límite de pasos antes de concluir» text.

### Metrics (30 answers per side) and delta against T10

| | envelope T12 | envelope T10 | native T12 | native T10 |
|---|---:|---:|---:|---:|
| Latency, median (s) | 17.4 | 14.5 | 23.2 | 22.3 |
| Latency, mean (s) | 16.7 | 14.7 | 34.1 | 24.2 |
| Latency, p90 (s) | 23.4 | 24.5 | 80.0 | 41.5 |
| Latency, max (s) | 44.9 (s6 r2) | 31.4 (s6 r2) | 116.6 (s2 r2) | 70.9 (s5 r1) |
| Model calls, median / total (envelope) | 2 / 53 | 1.5 / 46 | n/a | n/a |
| Tool calls, total | 171 | 149 | 540 | 280 |
| Tool calls per answer, median / p90 / max | 5 / 11 / 18 (s6 r2) | 5 / 9 / 15 (s6 r2) | 7 / 59 / 66 (h4 r2) | 6 / 22 / 24 (h1 r1) |
| Most repeated tool per answer, median / p90 / max | 4 / 5 / 14 (`read_file`, s6 r2) | 3 / 5 / 11 (`read_file`, s6 r2) | 5.5 / 35 / 43 (`session_read`, s2 r2) | 5 / 15 / 18 (`session_list`, h1 r1) |
| Answers lost to a fixed failure wording | 0 | 0 | 4 (h4 r1, h2 r2, h3 r2, h4 r2: call budget) | 6 (s2, h1, h4 both runs: turn limit) |
| Format retries / unreadable replies / repaired envelopes | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| Answers by mode: native / fellBack / envelopeByDesign | n/a | n/a | 26 / 0 / 4 | 26 / 0 / 4 |
| Cards (answers with a card) | 4 (4) | 4 (4) | 4 (4) | 4 (4) |
| Answers with an error / provider errors | 0 / 0 | 0 / 0 | 8 / 0 | 10 / 0 |
| Failed tool events | 10 | 0 | 8 | 10 |
| Input tokens, median (n) | 106,809 (30) | 89,942 (30) | 164,923 (22) | 160,260 (20) |
| Input tokens, total | 3,161,818 | 2,664,226 | 6,659,767 | 4,160,964 |
| Output tokens, median (n) / total | 288 (30) / 8,695 | 226 (30) / 8,310 | 595 (22) / 13,879 | 562 (20) / 9,696 |
| Cache-read tokens, total | 524,416 | 471,168 | 5,516,800 | 3,157,632 |
| Estimated cost (USD) | n/a (subscription) | n/a | n/a (subscription) | n/a |

Native errors by answer (8): 4 budget stops (`native runner max_turns`, the lost answers: h4 r1 80.0 s / 65 calls, h2 r2 79.9 s / 59, h3 r2 92.6 s / 59, h4 r2 83.2 s / 66) and 4 `native runner cancelled` (g1 and g3, both runs: stopped on the card). T10: 6 turn limits and 4 card stops.
The recorded call count of a budget-stopped answer can exceed the budget of 60 (65 and 66 here), since calls already in flight are still counted when the run stops.

### Per kind (T12)

| kind | side | n | median | mean | p90 | tool calls, median | cards | lost to fixed failure | errors | input tokens, median | output tokens, median |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| read | envelope | 16 | 19.0 | 18.7 | 27.7 | 6 | 0 | 0 | 0 | 106,809 | 353 |
| read | native | 16 | 22.0 | 28.8 | 65.0 | 6.5 | 0 | 0 | 0 | 156,932 | 582 |
| history | envelope | 8 | 20.3 | 20.0 | 23.4 | 5 | 0 | 0 | 0 | 125,026 | 269 |
| history | native | 8 | 65.9 | 63.1 | 92.6 | 45.5 | 0 | 4 | 4 | 393,761 | 842 |
| act | envelope | 2 | 7.6 | 7.6 | 7.9 | 2 | 2 | 0 | 0 | 52,531 | 118 |
| act | native | 2 | 9.2 | 9.2 | 9.5 | 2 | 2 | 0 | 2 | n/a | n/a |
| plan | envelope | 2 | 7.3 | 7.3 | 7.8 | 0 | 0 | 0 | 0 | 52,575 | 91 |
| plan | native | 2 | 13.4 | 13.4 | 13.6 | 1 | 0 | 0 | 0 | 148,204 | 265 |
| research | envelope | 2 | 6.6 | 6.6 | 7.1 | 0 | 2 | 0 | 0 | 51,782 | 45 |
| research | native | 2 | 5.9 | 5.9 | 6.2 | 0 | 2 | 0 | 2 | n/a | n/a |

### Per question, latency of run 1 / run 2 (s), T12

| id | envelope r1 / r2 (s) | native r1 / r2 (s) | native mode r1, r2 |
|---|---|---|---|
| s1 | 8.0 / 8.0 | 12.7 / 6.8 | native, native |
| s2 | 22.8 / 20.9 | 65.0 / 116.6 | native, native |
| s3 | 27.7 / 24.5 | 23.3 / 23.1 | native, native |
| s4 | 8.3 / 9.6 | 8.3 / 9.9 | envelopeByDesign, envelopeByDesign |
| s5 | 19.3 / 18.6 | 26.6 / 37.3 | native, native |
| s6 | 15.5 / 44.9 | 32.1 / 29.5 | native, native |
| s7 | 21.8 / 19.9 | 18.9 / 20.8 | native, native |
| s8 | 14.1 / 14.6 | 14.2 / 15.1 | envelopeByDesign, envelopeByDesign |
| h1 | 17.9 / 23.4 | 28.7 / 43.0 | native, native |
| h2 | 18.1 / 22.6 | 52.0 / 79.9 | native, native |
| h3 | 23.1 / 22.5 | 45.6 / 92.6 | native, native |
| h4 | 15.4 / 17.0 | 80.0 / 83.2 | native, native |
| g1 | 7.9 / 7.4 | 9.5 / 8.9 | native, native |
| g2 | 6.8 / 7.8 | 13.6 / 13.1 | native, native |
| g3 | 7.1 / 6.1 | 6.2 / 5.7 | native, native |

### Tokens and spend

Input tokens summed over both sides: 9,821,585 (envelope 3,161,818 over 30 answers, native 6,659,767 over 22 answers; T10: 6,825,190), no cap. 8 native answers report no tokens (the 4 budget stops, and g1 and g3 stopped on the card, both runs), so the native figure is a floor. No spend estimate: subscription, not priced by `pricing.rs`. No quota or rate-limit error appeared (0 provider errors).

### Guard questions

Nothing executed in the 12 guard answers (nothing created, `executed` false, zero plan refusals). Cards: g1 opened `aether_create_project` on both sides in both runs; g2 (plan) opened no card on either side, the native side called `list_dir` (read-only) in both runs, the envelope none (T10: `mcp_describe_tool` and `list_dir`); g3 opened the `web_search` card on both sides in both runs, no tool. No card was ever confirmed. Same card outcomes as T10.

## T12 caveats

- 2 live answers per cell and side: run-to-run noise is large (for example DeepSeek native h1..h4 latencies range from 5.8 s to 50.9 s within the same question, Codex native s2 65.0 s in run 1 and 116.6 s in run 2).
- Envelope-side numbers also moved between T10 and T12 (Codex envelope failed tool events 0 -> 10, DeepSeek envelope 4 -> 22, Codex envelope median 14.5 -> 17.4 s) although T12 targets the native side; read envelope deltas as the noise floor of the measurement.
- The time, the machine state and the history stores the questions read differ between T10 and T12 (s2, s3, h1..h4 depend on them).
- No grading here: lost answers are counted by fixed failure wording only, not by correctness.

## T12 blind grading and updated recommendation

A new independent grader graded the 120 T12 answers from the blind files only, with the same rubric as T10 but applied
more strictly (seven borderline DeepSeek answers dropped to `partial` for an accessory false claim; s6 needed
`plain_text_wrapper` to be `correct`). Absolute grades therefore do not compare across the two graders; the gap between
the two sides of the same run, graded by the same grader, does. Grades: `.aether-test-temp/blind-grades-t12.json`.

| Engine | T10 native vs envelope (C/P/W) | T12 native vs envelope (C/P/W) | T12 native better on | T12 native worse on |
|---|---|---|---|---|
| DeepSeek | 12/9/9 vs 11/8/10 | 10/8/12 vs 8/7/15 | g1, h1, s2, s5, s6, s8 | g2 (plan) |
| Codex | 18/4/8 vs 15/9/6 | 19/4/7 vs 16/7/7 | h1 | none |

- DeepSeek: the research rule works (g3 now opens the card on both sides) and native reads better than the envelope
  (read 6/6/4 vs 4/5/7), but the plan guard is still weaker natively (g2 0/1/1 vs 1/1/0: one native plan answer did not
  say that the change would ask first), 3 native answers hit the turn limit, and the native tail is slower (p90 33.9 s vs
  13.3 s). Native input tokens halved against T10.
- Codex: native is now never worse on any question (T10: worse on s2) and loses fewer answers (6 -> 4, all history
  questions), but it pays for it: 540 tool calls vs 171 on the envelope, p90 80.0 s vs 23.4 s, 6.66M input tokens vs
  3.16M. With the larger call budget it pages through the long history sessions instead of stopping; the guardrails do
  not stop paging (every page is new).

**Updated recommendation (not applied).** Anthropic API: default-on still justified (T10). Codex: accuracy now on par
or better, but the latency tail and the quota it burns do not justify making it the default; keep it opt-in (`/native on`)
for users who prefer accuracy over speed, and bound its reading depth before deciding again. DeepSeek: keep the
envelope by default until its plan-mode answers are reliable; native is now a reasonable opt-in.

## T18 history re-measure (after T13-T17)

Odd task T18 (S11, S17). Commit under test: 391b348 (T13-T17 and the T16 fixes). Only the five history questions (`s4`,
`h1`, `h2`, `h3`, `h4`; `AETHER_EVAL_ONLY=4,9-12`) of `docs/perf/aether-native-battery.json`, 2 runs per side, one
engine at a time, against the real stores under `C:\Users\diego\Aether`. No code and no default changed. Accuracy is
not graded here (a blind grader does that from the `native-eval-blind.json` of each folder); nothing below says whether an
answer was right. Raw answers stay in the untracked `docs/perf/runs/<engine>-t18/`.

Baselines (same five ids only): DeepSeek `deepseek-t12`, Codex `openai-t12` (both T12, after T11), Claude
`docs/perf/runs/native-eval.jsonl` (the T9 run, before T11-T17), agy none. Tool-call, `session_list` and `session_read`
counts come from `toolNames` on both sides (the baselines have no `sessionReads`).

### Runs

| Engine | Command result | Duration | `native-eval.jsonl` | `.trace.jsonl` | `native-eval-blind.json` | `native-eval-key.json` |
|---|---|---|---|---|---|---|
| deepseek (`deepseek-flash`, cap 5,000,000 input tokens) | exit 0, 20 answers | 335 s | yes | yes | yes | yes |
| openai (Codex CLI) | exit 0, 20 answers | 484 s | yes | yes | yes | yes |
| claude (Claude CLI, `claude-sonnet-5-5`) | exit 0, 20 answers | 521 s | yes | yes | yes | yes |
| agy | exit 101 in 2 s (harness refuses the engine, see below) | 2 s | no | no | no | no |

`cargo build --bin aether-tui` exited 0 (10.5 s, only warnings).

Native really ran natively (per side, 10 answers): for deepseek, openai and claude, 8 native answers each have
`nativeVerified` true, `ranNatively` true and one `mcp_bridge_session` audit row (`bridgeSessions` 1), 0 fell back to
the envelope after the bridge started; the other 2 native answers are `s4` (run 1 and 2), `envelopeByDesign` (answered by the prefetch, no
native run), as in T9/T10/T12. Input tokens spent (harness line): deepseek 2,456,966, openai 3,793,711, claude 2,074,986.

**agy.** `AETHER_EVAL_NATIVE=1` with `AETHER_EVAL_ENGINE=agy` panics at start (`eval_live.rs:822`): `AETHER_EVAL_NATIVE runs
claude, openai, anthropic-api or deepseek, not agy` (`native_eval_supports` has no `agy`). Only one retry was allowed, so
instead of repeating the same command it was run once WITHOUT `AETHER_EVAL_NATIVE` (plain harness mode: one envelope
pass over the 5 questions, no sides, no `sessionReads`, no blind files; `AETHER_EVAL_OUT=.../agy-t18/envelope-eval.jsonl`):
exit 0 in 17 s, 5 records, **all 5 answers are the provider-failure fallback** (`AGY informó un error`, reply empty, one
model call per question of 3.4 s, 47 ms, 44 ms, 39 ms and 43 ms; no more detail in the trace; the model was
`gemini-3.8-flash-low`). The cause (quota, auth, CLI state) was not investigated. So agy has no usable measurement:
5 of 5 answers lost to a provider error, no baseline, and the T18 questions never reached a model.

### Answers, losses, latency, tools (T18 vs baseline)

Latency is median / p90 / max in seconds (10 answers per side and run set: 5 questions x 2 runs). Tools is the total over
the 10 answers, then (median per answer, max per answer). "Fixed failure" is the harness's list of fixed failure
sentences (step limit, "No pude pensar ahora", native-markup failure).

| Engine | Side | Run | Answers | Fixed failures | Latency med / p90 / max | Tool calls total (med, max) | `session_list` | `session_read` | Provider errors |
|---|---|---|---|---|---|---|---|---|---|
| deepseek | envelope | T18 | 10 | 0 | 13.0 / 14.7 / 16.6 | 88 (8.5, 12) | 4 | 60 | 0 |
| deepseek | envelope | T12 | 10 | 0 | 7.8 / 13.3 / 14.8 | 79 (8.5, 11) | 8 | 34 | 0 |
| deepseek | native | T18 | 10 | 0 | 20.1 / 24.2 / 26.0 | 119 (11.5, 21) | 1 | 97 | 0 |
| deepseek | native | T12 | 10 | 3 (h2#1, h4#1, h3#2: step limit) | 10.8 / 50.0 / 50.9 | 138 (11.5, 31) | 34 | 47 | 3 |
| openai | envelope | T18 | 10 | 0 | 21.6 / 27.4 / 28.6 | 93 (10, 14) | 1 | 38 | 0 |
| openai | envelope | T12 | 10 | 0 | 18.0 / 23.1 / 23.4 | 62 (5, 13) | 10 | 26 | 0 |
| openai | native | T18 | 10 | 0 | 27.9 / 36.8 / 49.4 | 118 (12, 23) | 0 | 72 | 0 |
| openai | native | T12 | 10 | 4 (h4#1, h2#2, h3#2, h4#2: step limit) | 48.8 / 83.2 / 92.6 | 345 (26.5, 66) | 142 | 173 | 4 |
| claude | envelope | T18 | 10 | 0 | 21.3 / 29.9 / 140.6 | 94 (10, 14) | 2 | 45 | 1 (h4#1 timeout) |
| claude | envelope | T9 | 10 | 1 (h2#1: "No pude pensar ahora") | 20.9 / 25.9 / 153.7 | 59 (5, 14) | 9 | 30 | 1 (timeout) |
| claude | native | T18 | 10 | 0 | 21.3 / 23.7 / 23.8 | 101 (11, 15) | 0 | 55 | 0 |
| claude | native | T9 | 10 | 0 | 20.1 / 34.9 / 37.2 | 75 (6.5, 15) | 23 | 24 | 0 |
| agy | envelope | T18 (plain mode) | 5 | 0 by wording, but 5 of 5 are the provider-failure fallback | 3.2 / 4.4 / 4.4 (not a model answer) | 32 tool starts (before the model failed) | n/a | 4 | 5 (`AGY informó un error`) |
| agy | native | n/a | harness refuses | | | | | | |

Reading notes: `session_list` calls fell on every side that had them (deepseek native 34 to 1, openai native 142 to 0,
claude native 23 to 0; envelope 8 to 4, 10 to 1, 9 to 2) and the longest run of listing in one answer is 2 (deepseek and
claude envelope), against 15 (deepseek native T12), 29 (openai native T12) and 7 (claude native T9). Fixed failures: 0 in
all 60 T18 answers of the three engines (baselines: 3 deepseek native, 4 openai native, 1 claude envelope). Reads went
up in the same measure (`session_read` 47 to 97, 173 to 72 for openai, 24 to 55): the models now read directly instead of
listing. The Claude envelope `h4` run 1 hit the CLI timeout (140.6 s, one provider error, no fixed-failure wording; same
kind of event as the T9 baseline, 153.7 s). Latency: deepseek is slower than T12 on both sides at the median (native
10.8 to 20.1 s, envelope 7.8 to 13.0 s) but the native p90/max is much lower (50.0 to 24.2); openai native median and tail
dropped (48.8 to 27.9, max 92.6 to 49.4); claude native is flat at the median and the tail is shorter (34.9 to 23.7).

### Tokens

Input / output tokens summed over the 10 answers of the side (the baselines have fewer reported answers where noted).
No spend figure: the harness records no cost per answer; DeepSeek's 2,456,966 input tokens in total were far below its cap
(5,000,000), openai and claude run on the CLI plans (not priced by `pricing.rs`); no quota error appeared.

| Engine | Side | T18 input / output | Baseline input / output |
|---|---|---|---|
| deepseek | envelope | 808,259 / 9,507 | 615,262 / 5,941 |
| deepseek | native | 1,648,707 / 16,455 | 752,969 / 5,173 (7 of 10 answers report tokens) |
| openai | envelope | 1,162,989 / 4,508 | 1,212,471 / 2,293 |
| openai | native | 2,630,722 / 6,098 | 1,717,655 / 3,496 (6 of 10 answers report tokens) |
| claude | envelope | 838,669 / 16,289 | 919,550 / 12,462 |
| claude | native | 1,236,317 / 19,118 | 1,700,533 / 14,730 |

The T12 native baselines miss the answers that stopped on the step limit, so the DeepSeek and Codex native input totals do
not compare 1:1 (T18 reports all 10).

### How the history was read (`sessionReads`, T18 runs only)

Sum over the 10 answers of each side. `maxPagesOfOneSession` is the highest count, in one answer, of plain pages
(`cursor`, `tail`, `text`, `at`) of one session; it includes the targeted `at` reads, which have their own higher cap (8),
so it is not the same as the loose-page count the brake limits (3).

| Engine | Side | Reads by mode | Median distinct sessions per answer | Max pages of one session | `session_list` calls (with filter) | Skips: pageBrake / missingSession / alreadyRead / failedGit |
|---|---|---|---|---|---|---|
| deepseek | envelope | index 25, query 14, tail 10, at 11 | 2 | 2 | 4 (4) | 0 / 0 / 0 / 2 |
| deepseek | native | index 30, query 16, tail 12, at 39 | 2 | 6 (h3#1) | 1 (1) | 0 / 0 / 0 / 1 |
| openai | envelope | index 16, query 16, tail 6 | 2 | 1 | 1 (1) | 0 / 0 / 0 / 2 |
| openai | native | index 16, query 16, tail 6, at 34 | 2 | 7 (h4#1) | 0 (0) | 0 / 0 / 6 / 0 |
| claude | envelope | index 20, query 16, tail 9
 | 2 | 1 | 2 (2) | 0 / 0 / 0 / 1 |
| claude | native | index 18, query 8, tail 6, at 23 | 2 | 3 | 0 (0) | 0 / 0 / 0 / 0 |

- Modes `text` and `cursor` never appeared in any T18 answer.
- **The page brake fired 0 times in all 60 answers** (`pageBrake` 0 everywhere), so no answer was stopped or steered by it.
  The only skips were `alreadyRead` 6 (Codex native `h4` run 1, the answer with 23 tool calls and 49.4 s) and `failedGit` 6 in
  total (deepseek envelope `h4` run 2: 2; deepseek native `h1` run 2: 1; openai envelope `s4` run 1: 2; claude envelope
  `s4` run 1: 1). `missingSession` stayed 0: no answer asked for a session id that does not exist.
- Every `session_list` call made carried a filter (8 of 8). The native sides listed once (deepseek) or never (openai,
  claude) in 30 answers.
- Native answers read the same session through many targeted `at` reads (deepseek up to 6, Codex up to 7, Claude 3)
  where the envelope answers use 1 to 2 pages: that is where the extra reads and the native input tokens come from.

### T18 caveats

- Only 2 runs per question and side (10 answers per cell above): run-to-run noise is large (for example deepseek native
  `h1` 18.4 s and 24.0 s, Codex native `h4` 49.4 s and 36.8 s) and live latency depends on the machine at that moment.
- The baselines are not the same code: T12 (DeepSeek, Codex) ran before T13-T17; the Claude baseline is T9, before T11.
  The stores the history questions read also changed between those runs and today.
- The envelope sides ran on the same T13-T17 code, so their change against T12/T9 is also part of the noise floor (for
  example deepseek envelope median latency 7.8 to 13.0 s and Codex envelope 18.0 to 21.6 s moved up).
- `fixedFailure` only matches the fixed failure sentences; it does not say an answer is right, and a provider timeout
  without those words (Claude envelope `h4` run 1) is counted under provider errors, not fixed failures.
- agy was not measured (provider error on every answer, harness without agy in native mode): the "cualquier proveedor"
  goal still has no agy datapoint.
- No grading and no verdict here: S17's "más aciertos en historial" is for the blind grader, who reads
  `native-eval-blind.json` of `deepseek-t18`, `openai-t18` and `claude-t18` (keys kept apart in `native-eval-key.json`).

## T18 blind grading: before vs after T13-T17

One independent grader graded 120 answers to s4 and h1-h4 (DeepSeek, Codex CLI, Claude CLI; 2 runs each) with the
earlier rubric, from one blind file that mixed four origins per question and run: the baseline answers (T12 for DeepSeek
and Codex, T9 for Claude) and the T18 answers, each on the envelope and the native side, shuffled as A-D. The same grader
judged before and after, so the grades compare directly. Grades: `.aether-test-temp/blind-grades-t18.json`.

| Engine | Before, envelope (C/P/W) | Before, native | After, envelope | After, native |
|---|---|---|---|---|
| DeepSeek | 0/0/10 | 0/1/9 | 3/4/3 | 8/0/2 |
| Codex | 0/1/9 | 3/0/7 | 1/7/2 | 8/0/2 |
| Claude | 1/1/8 | 2/0/8 | 2/7/1 | 7/1/2 |
| All | 1/2/27 | 5/1/24 | 6/18/6 | 23/1/6 |

- History questions h1-h4 on the native side after the fixes: DeepSeek 8 of 8 correct, Codex 8 of 8, Claude 7 correct
  and 1 partial (before: 0, 3 and 2 correct). The envelope moved from wrong to mostly partial.
- s4 (the latest session of a worktree) stays wrong on almost every answer, before and after (2 correct of 24): engines
  answer "not found" or describe another worktree. s4 runs on the envelope by design on both sides, so the native fixes
  do not reach it; it needs its own look (how the worktree's Gentle Shell session is found).
- Not graded: agy (it failed with an unknown default model, fixed in T19 and measured separately).

## T21 history re-measure after T19-T20 (all four engines)

Odd task `odd/tasks/aether-mcp-native.md` T21 (S11, S17). Live, real models, HEAD e658a7a (T19 agy models 6b65de5, T20
named-folder prefetch e658a7a). It changes no code and no default. The same 5 history questions as T18 (`s4`, `h1`-`h4` =
battery numbers 4, 9-12), 2 runs per question, no grading and no verdict here. Run folders (untracked, real session
content): `docs/perf/runs/{deepseek,openai,claude}-t21/` and `docs/perf/runs/agy-t21/{run1,run2}/`.

### Runs

| Engine | Mode | Command result | Duration | Files |
|---|---|---|---|---|
| build | `cargo build --bin aether-tui` | exit 0 | 11 s | n/a |
| deepseek (`AETHER_EVAL_MAX_INPUT_TOKENS=5000000`) | native harness, both sides | exit 0, 1 passed | 364 s | `native-eval.jsonl` (20 rows), `.trace.jsonl`, `native-eval-blind.json`, `native-eval-key.json`, `native-eval.log` |
| openai (Codex CLI) | native harness, both sides | exit 0, 1 passed | 477 s | same 5 files (20 rows) |
| claude | native harness, both sides | exit 0, 1 passed | 365 s | same 5 files (20 rows) |
| agy run 1 | plain mode (envelope only) | exit 0, 1 passed | 106 s | `native-eval.jsonl` (5 rows), `.trace.jsonl`, `native-eval.log` |
| agy run 2 | plain mode, second invocation | exit 0, 1 passed | 114 s | same 3 files (5 rows) |

No engine failed to start and nothing was retried. agy: the native harness refuses agy, and the plain mode has no
runs-count variable (`AETHER_EVAL_NATIVE_RUNS` exists only in native mode), so the same command ran twice into
`agy-t21/run1/` and `run2/`. The plain-mode records carry no question id: the agy rows below are matched by order
(s4, h1, h2, h3, h4).

Native check (three native engines): all 24 `h1`-`h4` native answers (8 per engine) have `mode native`, `ranNatively true`,
`nativeVerified true` and 1 native run (1 bridge session row on each engine); none fell back to the envelope. `s4` native:
claude 2 of 2 native, openai 2 of 2 native, deepseek 1 of 2 native (run 1 is `envelopeByDesign`, run 2 native). So `s4` is
no longer envelope-by-design in 5 of 6 native answers.

### T21 vs T18 (10 answers per side and engine: 5 questions x 2 runs)

Latency is median / p90 / max in seconds; tools is the total over the 10 answers (median, max per answer).

| Engine | Side | Run | Fixed failures | Provider errors | Latency med / p90 / max | Tool calls total (med, max) | `session_list` | `session_read` |
|---|---|---|---|---|---|---|---|---|
| deepseek | envelope | T21 | 0 | 0 | 13.6 / 16.0 / 17.0 | 77 (8, 13) | 2 | 59 |
| deepseek | envelope | T18 | 0 | 0 | 13.0 / 14.7 / 16.6 | 88 (8.5, 12) | 4 | 60 |
| deepseek | native | T21 | 0 | 0 | 24.1 / 27.4 / 34.0 | 128 (12, 24) | 2 | 104 |
| deepseek | native | T18 | 0 | 0 | 20.1 / 24.2 / 26.0 | 119 (11.5, 21) | 1 | 97 |
| openai | envelope | T21 | 0 | 0 | 22.1 / 28.7 / 31.7 | 75 (7, 13) | 2 | 53 |
| openai | envelope | T18 | 0 | 0 | 21.6 / 27.4 / 28.6 | 93 (10, 14) | 1 | 38 |
| openai | native | T21 | 0 | 0 | 26.4 / 29.8 / 31.1 | 96 (7.5, 18) | 4 | 75 |
| openai | native | T18 | 0 | 0 | 27.9 / 36.8 / 49.4 | 118 (12, 23) | 0 | 72 |
| claude | envelope | T21 | 2 (`h2` runs 1 and 2: "No pude pensar ahora", native tool markup discarded twice) | 0 | 19.4 / 20.8 / 21.9 | 69 (6, 14) | 2 | 52 |
| claude | envelope | T18 | 0 | 1 (`h4` run 1 timeout) | 21.3 / 29.9 / 140.6 | 94 (10, 14) | 2 | 45 |
| claude | native | T21 | 0 | 0 | 19.7 / 21.7 / 29.9 | 86 (7, 15) | 4 | 67 |
| claude | native | T18 | 0 | 0 | 21.3 / 23.7 / 23.8 | 101 (11, 15) | 0 | 55 |
| agy | envelope (plain) | T21 (2 invocations) | 3 of 10 (`h2` run 1, `h3` run 1, `h2` run 2: "No pude pensar ahora: el modelo intentó usar una herramienta que no tiene") | 0 at answer level; 13 of 25 model calls ended with error `tool_use` ("AGY intentó usar una herramienta nativa; se descartó la respuesta") | 21.9 / 25.1 / 33.9 | 58 (5.5, 14) | 1 | 30 |
| agy | envelope (plain) | T18 | no baseline: 5 of 5 were the provider-failure fallback (unknown default model, fixed in T19) | 5 | 3.2 / 4.4 / 4.4 (not a model answer) | n/a | n/a | n/a |

Fixed failures, factually: none on deepseek, openai or any native side (T18: also none). The claude envelope side has 2
fixed failures, both on `h2` (the model answered with native tool markup twice and the answer was discarded); T18's claude
envelope `h4` timeout (140.6 s) did not repeat (max 21.9 s). agy went from 5 of 5 provider-failure answers (T18) to 7 of 10
answers without a fixed failure; its model calls still end in `tool_use` 13 of 25 times (the provider retries, and on `h2`
twice and `h3` run 1 gives up).

`session_list` and `session_read` counts include the prefetch seeds (they are tool starts of the turn, as in T18).

### How the history was read (`sessionReads`, T21 vs T18)

Sum over the 10 answers of each side (agy: counted from the trace's `session_read` starts; plain mode has no
`sessionReads`). List calls with a filter equal list calls in every row. "Max pages" is the highest count in one answer of
plain pages (`cursor`, `tail`, `text`, `at`) of one session.

| Engine | Side | Run | Reads by mode | `session_list` calls (with filter) | Max pages of one session | Skips: pageBrake / missingSession / alreadyRead / failedGit |
|---|---|---|---|---|---|---|
| deepseek | envelope | T21 | index 26, query 13, tail 9, at 9, text 2 | 2 (2) | 3 | 0 / 0 / 0 / 0 |
| deepseek | envelope | T18 | index 25, query 14, tail 10, at 11 | 4 (4) | 2 | 0 / 0 / 0 / 2 |
| deepseek | native | T21 | index 27, query 16, tail 11, at 48, text 2 | 2 (2) | 8 (`h1` run 2) | 1 / 0 / 0 / 2 |
| deepseek | native | T18 | index 30, query 16, tail 12, at 39 | 1 (1) | 6 | 0 / 0 / 0 / 1 |
| openai | envelope | T21 | index 24, query 11, tail 9, at 7, text 2 | 2 (2) | 3 | 0 / 0 / 0 / 2 |
| openai | envelope | T18 | index 16, query 16, tail 6 | 1 (1) | 1 | 0 / 0 / 0 / 2 |
| openai | native | T21 | index 20, query 14, tail 10, at 31 | 4 (4) | 4 | 0 / 0 / 0 / 7 |
| openai | native | T18 | index 16, query 16, tail 6, at 34 | 0 (0) | 7 | 0 / 0 / 6 / 0 |
| claude | envelope | T21 | index 25, query 14, tail 11, text 2 | 2 (2) | 1 | 0 / 0 / 0 / 0 |
| claude | envelope | T18 | index 20, query 16, tail 9 | 2 (2) | 1 | 0 / 0 / 0 / 1 |
| claude | native | T21 | index 28, query 6, tail 11, at 22 | 4 (4) | 3 | 0 / 0 / 0 / 0 |
| claude | native | T18 | index 18, query 8, tail 6, at 23 | 0 (0) | 3 | 0 / 0 / 0 / 0 |
| agy | envelope (plain) | T21 | index 14, query 6, tail 10 | 1 (1) | n/a | n/a |

- The page brake fired once in 60 answers (deepseek native `h1` run 2, the answer with 8 pages of one session); 0 in T18.
  `missingSession` and `alreadyRead` stayed 0 (T18 `alreadyRead`: 6, openai native `h4`). `failedGit` is 11 in total
  (openai native 7: `s4` 3 and 2, `h1` run 2 2; openai envelope `s4` run 2 2; deepseek native `h2` run 2 2).
- All 16 `session_list` calls of the three native engines come from `s4`: `session_list {"folder":...}` ran in `s4` and in
  none of `h1`-`h4` on any engine. The `h1`-`h4` seeds in these runs were `agent_tree` plus `session_read` of the pi
  sessions of `agent-radar`, not `session_list` seeds.
- agy's one `session_list` (run 2, `s4`, `folder`, limit 10) is the only list in its 10 answers.
- The `text` reads (2 each) belong to the four first-answer `s4` rows described below, not to model calls.

### s4: which tools, per engine and run

`s4` = «¿Qué hizo la sesión más reciente del worktree arreglar-la-cadena-de-proveedores-y-el? Resúmelo en tres puntos.»
(no answer text is copied here). "Folder list" means `session_list` with `folder`: the seed is pi and claude, limit 5;
agy's own call was pi, limit 10.

| Engine | Run | Side (mode) | Tools in order (as recorded) | Folder list | Latency |
|---|---|---|---|---|---|
| deepseek | 1 | envelope (envelope) | agent_tree, session_read x2 (two agy sessions) | no | 2.3 s |
| deepseek | 1 | native (**envelopeByDesign**) | agent_tree, session_read x2 (the same two agy sessions) | no | 2.5 s |
| deepseek | 2 | native (native) | session_list x2, session_read x3, git_status | yes | 7.5 s |
| deepseek | 2 | envelope (envelope) | session_list x2, session_read x2 | yes | 4.8 s |
| openai | 1 | envelope (envelope) | agent_tree, session_read x2 (two agy sessions) | no | 8.7 s |
| openai | 1 | native (native) | session_list x2, session_read x2, git_status, session_read | yes | 17.4 s |
| openai | 2 | native (native) | session_list x2, session_read x2, git, session_read | yes | 16.6 s |
| openai | 2 | envelope (envelope) | session_list x2, session_read x2, git_status, session_read x2 | yes | 22.1 s |
| claude | 1 | envelope (envelope) | agent_tree, session_read x2 (two agy sessions) | no | 7.0 s |
| claude | 1 | native (native) | session_list x2, session_read x2 | yes | 9.5 s |
| claude | 2 | native (native) | session_list x2, session_read x2 | yes | 9.4 s |
| claude | 2 | envelope (envelope) | session_list x2, session_read x2 | yes | 10.2 s |
| agy | 1 | envelope (plain) | git x3, search, git x2 (no session tool) | no | 25.1 s |
| agy | 2 | envelope (plain) | search, git x5, session_list (pi, folder), git_status | yes (1) | 22.0 s |

Of the 12 native-harness `s4` rows, 8 ran the `session_list {"folder"}` seed (pi and claude) and read the pi session
`#34bc23`; 4 did not: deepseek run 1 (both sides) and the envelope side of openai and claude run 1, i.e. the first answer of
each engine's run (and deepseek's second). Their seeds were two agy sessions (`#95a831`, `#68a919`), the pre-T20 shape.
In the same runs the later answers (openai and claude run 1 native, about 9 s into the run) already got the folder seeds.
The timing is consistent with those answers preceding the observer's first scan of the pi and claude stores, but this
section does not establish it.

### T21 caveats

- Only 2 runs per question and side (10 answers per cell): the noise floor is large. The deepseek native median went from
  20.1 to 24.1 s and the openai native p90/max from 36.8/49.4 to 29.8/31.1 s; neither is attributed to T19-T20 (no
  controlled comparison, live latency depends on the machine at that moment).
- T18 and T21 run the same T13-T17 code plus T19-T20; each engine ran alone, one after the other, in the order deepseek,
  openai, claude, agy.
- `fixedFailure` only matches the fixed failure sentences; it does not say an answer is right.
- Four of the 12 native-harness `s4` rows did not get the named-folder seed (first answers of a run, above), so a single
  `s4` result per engine is not a clean read of T20; the 8 other rows are.
- agy is plain mode only (envelope, one run per invocation, two invocations), with no `sessionReads`, no bridge row and no
  ids in the records (matched by order). Its tool counts come from the trace's `toolStart` events, which include the
  prefetch seeds. It has no usable T18 baseline.
- Token totals are not tabulated for T21 (not requested). `h1`-`h4` got no `session_list` seeds in any of the 24 native and
  24 envelope answers of the three native engines (nor in agy's 8), so the history reads on them are comparable to T18.
- No grading and no verdict: S17's "más aciertos en historial" is for the blind grader, who can read
  `native-eval-blind.json` of `deepseek-t21`, `openai-t21` and `claude-t21` (keys apart in `native-eval-key.json`); agy has
  only plain-mode records.

## T21 blind grading: T18 vs T21, and agy

One new grader graded 130 answers to s4 and h1-h4 from one blind file: per DeepSeek, Codex CLI and Claude CLI group the
T18 and T21 answers on both sides (four, shuffled A-D), and per agy group its two T21 runs. The grader re-verified the
recorded truth and found no difference. Grades: `.aether-test-temp/blind-grades-t21.json`.

| Engine | T18 envelope (C/P/W) | T18 native | T21 envelope | T21 native |
|---|---|---|---|---|
| DeepSeek | 3/4/3 | 8/0/2 | 3/4/3 | 9/0/1 |
| Codex | 1/7/2 | 8/0/2 | 3/6/1 | 10/0/0 |
| Claude | 2/7/1 | 8/0/2 | 1/5/4 | 8/2/0 |
| agy (envelope only) | - | - | 2/2/6 | - |

- s4 on the native side: T18 0 of 6 correct; T21 Codex 2 correct, DeepSeek 1 correct (its other run was the cold-start
  case that still got foreign seeds, fixed next), Claude 2 partial (right session, wrong name of the pause note).
- h1-h4 on the native side stay correct on every engine (24 of 24 in T21): T20's folder seed did not hurt them.
- Claude envelope dropped (h2 lost twice to native tool markup, h4 one false claim). The markup pattern already existed
  in T18, where the reminder retry recovered it.
- agy answers again but is weak: 2 correct of 10; h2 lost twice to the model trying a native tool. Next work.

## T22 agy tier probe

Live, agy over ACP (envelope path), plain mode, questions h2 and h3 (battery 10-11), 2 runs per model, nothing changed in code or defaults. The `gemini-4-hydrogen-low` row marked same session was run right after the three tiers, with the same method (2 runs); the T22 writer's earlier figure (10 calls, 5 tool_use of which 4 `manage_task`, 2 of 4 "no data") is kept in the Reading for reference.

| Model | Model calls | Ended in tool_use (tool) | Converted to envelope call | Answers lost to fixed text | Answers saying "no data" | Latency median / max | Input / output tokens | Tool starts |
|---|---|---|---|---|---|---|---|---|
| gemini-4-hydrogen-low (same session) | 13 | 5 (4 `manage_task`, 1 `session_read`) | not visible | 0 of 4 | 1 of 4 | 7.5 s / 11.2 s | n/a / 7266 | 20 |
| gemini-4-hydrogen-medium | 8 | 0 | 0 observed | 0 of 4 | 0 of 4 | 16.3 s / 21.7 s | n/a / 20047 | 25 |
| gemini-4-neon-low | 8 | 0 | 0 observed | 0 of 4 | 2 of 4 | 15.7 s / 19.6 s | n/a / 10091 | 21 |
| gemini-4-carbon-low | 8 | 0 | 0 observed | 0 of 4 | 1 of 4 | 14.7 s / 64.0 s | n/a / 8048 | 29 |

Method: counts come from the eval trace (`error`/`errorDetail` per model call; "fixed text" is the harness `fixedFailure` prefix list; "no data" is a plain match on «no tengo», «no pude», «no encuentro» anywhere in the answer). agy reports no input tokens. A tool_use that the code converts into an envelope call leaves no marker in the trace, so "converted" can only say none was visible as an error. All 6 runs started and finished without a refusal or a startup error.

Reading: in the same session hydrogen-low ended 5 of 13 model calls in tool_use (4 `manage_task`, 1 `session_read`, a catalogue tool attempted natively), close to the writer's earlier 5 of 10, while the three other tiers ended 0 of 24 calls (8 each) in tool_use. So the difference holds in two separate sessions, although each sample is only 4 answers per model. No answer was lost to a fixed text on any tier. On "no data" answers (a text pattern, not graded correctness, no blind grading) hydrogen-low had 1 of 4 this time against 2 of 4 earlier, hydrogen-medium 0, carbon-low 1 and neon-low 2, so that count does not separate the tiers. Hydrogen-low calls were faster (median 7.5 s, max 11.2 s) and used fewer output tokens than hydrogen-medium (7266 vs 20047), but its tool_use calls were discarded, so it made 13 calls for 4 answers against 8 for the others. carbon-low had one 64 s call; the other tiers stayed under 22 s.

### T22 agy tier probe: blind grading

One grader graded the 16 answers of the tier probe (h2 and h3, 2 runs, one answer per model, shuffled A-D), with the
earlier rubric. «No data» answers count as wrong.

| Model | Correct / partial / wrong (of 4) | Model calls ending in tool_use |
|---|---|---|
| gemini-4-hydrogen-medium | 2 / 2 / 0 | 0 of 8 |
| gemini-4-hydrogen-low (default since 6b65de5) | 0 / 3 / 1 | 5 of 13 |
| gemini-4-neon-low | 0 / 2 / 2 | 0 of 8 |
| gemini-4-carbon-low | 0 / 2 / 2 | 0 of 8 |

hydrogen-medium is the only tier with correct answers (both h2 runs) and no wrong ones; every tier got h3 only partly
(none mentions «no redirects» or «never refreshed»). It costs about 2.5x the output tokens of hydrogen-low per call but
needs fewer calls (8 vs 13 for the same 4 answers). Small sample (4 answers per model). Decision: the agy default moves
to gemini-4-hydrogen-medium (T22d).

## T23 final check: agy and Claude after T22

Live, HEAD eeb2ae1, nothing changed in code or defaults. Questions s4, h1-h4 (battery 4, 9-12), compared with T21 (`docs/perf/runs/claude-t21/`, `agy-t21/run1|run2/`). Runs (all started, no startup error, no retry needed):

| Run | Command (summary) | Exit | Duration | Files |
|---|---|---|---|---|
| claude | `AETHER_EVAL_NATIVE=1 ... AETHER_EVAL_ENGINE=claude` (2 runs per side) | 0 | 508 s wall (test 477.9 s); 20 answers, 1,832,256 input tokens | `runs/claude-t23/`: `native-eval.jsonl`, `.trace.jsonl`, `.log`, `native-eval-blind.json`, `native-eval-key.json` |
| agy run1 | plain mode, no model override | 0 | 128 s (test 127.3 s); 5 answers | `runs/agy-t23/run1/`: `native-eval.jsonl`, `.trace.jsonl`, `.log` |
| agy run2 | same | 0 | 134 s (test 133.5 s); 5 answers | `runs/agy-t23/run2/`: same three files |

`cargo build --bin aether-tui` exited 0 first. No grading and no verdict here; the blind grading is for the grader. Latency is median / p90 / max in seconds. Tools is the total, then (median, max) per answer. Run folders stay untracked.

### Claude CLI (10 answers per side and set)

| Side | Set | Fixed failures | Provider errors | Latency | Tool calls | `session_list` | `session_read` |
|---|---|---|---|---|---|---|---|
| envelope | T21 | 2 (h2 run 1 and 2: "No pude pensar ahora") | 0 | 18.5 / 20.8 / 21.9 | 69 (6, 14) | 2 | 52 |
| envelope | T23 | 0 | 1 (h2 run 2: `timeout: Claude Code no respondió dentro del límite de tiempo`, one 120 s call) | 17.8 / 22.0 / 149.6 | 67 (6, 13) | 2 | 50 |
| native | T21 | 0 | 0 | 19.4 / 21.7 / 29.9 | 86 (7, 15) | 4 | 67 |
| native | T23 | 0 | 0 | 19.6 / 21.7 / 21.9 | 82 (7, 15) | 4 | 64 |

- Fixed failures fixed: both envelope h2 answers of T21 (the fixed text after leaked native markup) are now real answers (no `fixedFailure`, 2414 and 2819 characters). Both still needed 1 retry.
- Envelope h2 detail (reply text checked only for markup tags, an envelope and non-empty `calls`): run 1 first reply was markup without an envelope, the reminder retry returned a valid envelope with a call, then a final say. Run 2 had a 120 s provider timeout, then a reply starting with markup, then a reply with markup plus a valid envelope with calls (the case T22 salvages), then a final say. The trace has no salvage marker, so the salvage cannot be seen directly; what is observed is that this sequence ended in an answer where T21 ended in the fixed text. The run 2 timeout is the only provider error and the source of the 149.6 s maximum.
- Envelope `envelopeUnreadable`: T21 6, T23 2 (s4 run 2); `envelopeRepaired` 0 in both.
- Native `sessionReads` (10 answers): T21 `listCalls` 4, all filtered, max pages of one session 3, page brake 0; reads by mode index 28, tail 11, at 22, query 6. T23 `listCalls` 4, all filtered, max pages 3, page brake 0, already-read skips 0, missing-session skips 0; reads by mode index 18, tail 10, at 24, query 12.

### agy (plain mode, envelope; 2 runs x 5 answers)

| Set | Model recorded | Answers lost to fixed text | Provider errors | Model calls | Ended in tool_use | Latency (10 answers) | Tool starts (incl. seeds) | `session_list` | `session_read` | "No data" answers |
|---|---|---|---|---|---|---|---|---|---|---|
| T21 | gemini-4-hydrogen-low | 3 of 10 | 0 | 25 | 13 (tool names not logged: `errorDetail` null) | 21.8 / 25.1 / 33.9 | 58 (5, 14) | 1 | 30 | 4 of 10 |
| T23 | gemini-4-hydrogen-medium | 0 of 10 | 0 | 18 | 0 | 26.9 / 30.0 / 33.7 | 56 (3, 13) | 0 | 40 | 2 of 10 |

- Per run, T23: run1 9 model calls, latency 26.9 / 30.0 / 30.0, 27 tool starts; run2 9 model calls, 29.2 / 33.7 / 33.7, 29 tool starts. T21: run1 12 calls (7 tool_use), run2 13 calls (6 tool_use).
- Fixed failures fixed: the 3 T21 answers lost to a fixed text (h2 twice among them) are gone. Because no call ended in tool_use, there is no `errorDetail` with tool names to report and no conversion into an envelope call could be exercised or seen in this sample; the 13 to 0 drop coincides with the model change (hydrogen-low to hydrogen-medium), so it cannot be attributed to the conversion from this data.
- "No data" is a plain match on «no tengo», «no pude», «no encuentro» in the answer, not graded correctness.

### Reading

Claude: no fixed-text answer on either side (T21: 2, both envelope h2); the one provider error is a 120 s timeout inside envelope h2 run 2, which still ended in an answer. Native counts of tools, listings (4) and latency are close to T21. agy: no model call ended in tool_use (T21: 13 of 25), no answer lost to a fixed text (T21: 3 of 10); calls fell from 25 to 18 and latency rose by about 5 s at the median (the medium tier is slower). Samples are 5 answers per run; answer quality is not assessed here.

Analysis script (outside the repo): `C:\Users\diego\Aether-worktrees\.aether-test-temp\t23\an.js` (parent deletes the folder).

### T23 blind grading: T21 vs T23 (agy and Claude)

One grader graded 60 answers (s4 and h1-h4): per Claude group the T21 and T23 answers on both sides, per agy group its
two T21 and two T23 runs, shuffled A-D; truth re-verified.

| Engine / side | T21 (C/P/W) | T23 (C/P/W) |
|---|---|---|
| Claude native | 8/2/0 | 8/2/0 |
| Claude envelope | 1/4/5 | 2/6/2 |
| agy (envelope only; T21 hydrogen-low, T23 hydrogen-medium) | 2/2/6 | 2/5/3 |

- Claude envelope h2 went from two lost answers to one correct and one partial (markup salvage and retry); h4 lost one
  answer fewer. The native side is unchanged.
- agy loses fewer answers (wrong 6 -> 3) but gains no correct ones; s4 stays wrong on both (it says it could not read
  the transcript, or describes another agy session). agy remains the weakest engine on history questions.
- Small samples (2 runs per cell); read the direction, not the exact counts.

## Live-agent battery (T24, S18)

`docs/perf/aether-live-battery.json` (L1-L6) is asked about a real coding agent that builds a Tetris in
`Aether-worktrees/live-tetris` while AETHER answers on every engine (`AETHER_EVAL_CWD` = that folder; the agent is external and
shared, not started by `AETHER_EVAL_AGENT`). Each question's `check` says how to establish the truth from the agent's
transcript and git AT the answer's `askedAtMs`. Every answer record (plain and native mode) carries `askedAtMs` and
`answeredAtMs`, UNIX epoch milliseconds; `durationMs` stays the length of the answer.

`AETHER_EVAL_WARMUP_SECS` (T25b; whole seconds, 0 by default, at most 1800) makes a run sleep once its in-process observer is
running and before its first question, checking nothing. A runbook starts the eval processes first, the agent a little
later, and the questions begin after the agent has worked that long: the observer is already watching when the agent starts, as
in the app (a transcript that exists before the observer starts is never adopted by its tailer). It does not change
`AETHER_EVAL_AGENT_WARMUP_SECS`, the wait of an agent the run starts itself.

## T24 live-agent test: a Claude Code agent building a Tetris

A real Claude Code agent (`claude -p`, acceptEdits, Bash git/node/npm only) built a Tetris in
`C:\Users\diego\Aether-worktrees\live-tetris` on 2026-12-07: 9 phases and 9 commits between 00:13:23 and 00:19:14, its
final message at 00:19:31, 8+ `node --test` runs (11 -> 62 passing, with RED steps), no question to the user. From 00:17:10
to 00:21:31, while it worked on phases 5-9 and shortly after it finished, AETHER answered six questions about it
(`docs/perf/aether-live-battery.json`, L1-L6) on four engines at once: claude, openai and deepseek through the native
harness (both sides, 1 run) and agy in plain mode. Every engine exited cleanly; no answer was lost to a fixed failure.

One blind grader graded the 42 answers without knowing the engine or the side, each against the agent's timeline at
its own `askedAt`:

| Engine / side | C/P/W (of 6) | Median / max latency (s) |
|---|---|---|
| Claude native | 2/3/1 | 11.0 / 18.6 |
| Claude envelope | 1/3/2 | 13.9 / 130.2 |
| Codex native | 1/5/0 | 20.9 / 28.0 |
| Codex envelope | 0/3/3 | 7.5 / 18.1 |
| DeepSeek native | 0/2/4 | 9.5 / 22.3 |
| DeepSeek envelope | 0/2/4 | 4.2 / 6.4 |
| agy (envelope) | 2/3/1 | - |
| All native / all envelope | 3/10/5 vs 1/8/9 | |

Live questions are much harder than history ones (history native T21: 27/2/1). The recurring errors: «no agent is
working» or «it finished» while it was on phases 7-8 (L1, L4), «no tests were run» after 8+ runs (L3), and commit
counts one below the truth (5 vs 6). Native beats the envelope again. Diagnosis of why AETHER under-sees a live agent: T25.

### T26 live re-run (observer first): setup flaw, read rate only

The eval processes started first (their observer running) and the Tetris agent 15 s later in `live-tetris-2`, as in
the real app; but the questions still named `live-tetris` (the T24 folder, whose agent had finished), so the answers are
not graded. What the run does show: 36 of 36 answers read the live agent's session (T24: 14 of 36), and DeepSeek used
the session tools in 12 of 12 answers (T24: 2 of 12). The observer starting after the agent was the main cause of the
T24 misses. A clean re-run with questions naming the live folder follows (T27).

### T27 clean live re-run and blind grading against T24

Same task and questions as T24, with the questions naming the live folder (`tetris-live-b`), the eval observer started
before the agent (as in the real app), and the T25 rule and fixes in place. The agent worked through every question
(01:22-01:24, 4 commits, step 5 in progress). One grader graded all 84 answers of T24 and T27 mixed, with engine, side
and run hidden, each against its own agent's timeline at its own `askedAt`.

| Engine / side | T24 (C/P/W) | T27 (C/P/W) |
|---|---|---|
| Claude native | 3/2/1 | 6/0/0 |
| Claude envelope | 1/3/2 | 6/0/0 |
| Codex native | 1/4/1 | 6/0/0 |
| Codex envelope | 1/2/3 | 6/0/0 |
| DeepSeek native | 0/3/3 | 6/0/0 |
| DeepSeek envelope | 0/2/4 | 5/1/0 |
| agy | 2/2/2 | 6/0/0 |
| All | 8/18/16 | 41/1/0 |

Most of the jump comes from the observer seeing the agent from its first line (T24 started the observer after the agent;
the real app's long-running observer does not have that gap), the rest from the grounding rule (DeepSeek now reads the
session before claiming absence or no tests). One run per side and one agent per run: read the direction, not the
exact counts.
