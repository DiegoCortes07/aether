# Comparing answers with and without Aether

`scripts/aether-compare.mjs` compares answers that were already captured from two sessions asking the same questions
with the same model: one with Aether and one without. It only reads files and computes metrics. It launches no agent,
calls no provider and reads no tool folder of its own: you pass it the files to read.

```sh
node scripts/aether-compare.mjs with-aether.jsonl without-aether.jsonl        # text report
node scripts/aether-compare.mjs answers.json --json                           # the same, as JSON
```

Exit code `0` when the files were read (even if some records were not compared), `2` without files or when a file
cannot be read. Its tests: `node --test scripts/aether-compare.test.mjs` (also part of `npm test` and
`node scripts/verify.mjs quick`).

## Input

JSON Lines (one record per line) or a JSON array of records, in one or several files. One record is one answer:

| Field | Required | Meaning |
| --- | --- | --- |
| `question` | yes | The question asked. Pairing ignores case and runs of whitespace. |
| `model` | yes | The model that answered. Answers of different models are never paired. |
| `condition` | yes | `"aether"` (session with Aether) or `"baseline"` (session without it). |
| `answer` | yes | The answer text, as captured. |
| `durationMs` | no | How long the answer took, in milliseconds. |
| `startedAt`, `endedAt` | no | When the question was sent and the answer finished (ISO 8601); used when `durationMs` is absent. |
| `source` | no | Where the answer came from (session id, transcript path); only echoed in the report. |
| `expected` | no | Points a good answer mentions (strings). Used for coverage. |
| `score` | no | A quality score you gave the answer by hand (any number). |

```json
{"question": "What did the agent in mission 12 change?", "model": "claude-opus-5-5", "condition": "aether",
 "answer": "It edited src/main.rs ...", "durationMs": 4200, "source": "session 3f2a", "expected": ["main.rs", "tests"]}
```

## Pairing

Records are grouped by `model` plus `question`. A group with exactly one `aether` and one `baseline` answer is a pair.
A group with a condition missing, or with the same condition more than once, is not compared and is listed under
"Not compared" with where its records came from (`file:line` for JSON Lines, `file[index]` for arrays). So are records
that are not valid JSON or lack a required field.

## Metrics

Per answer:

- **Time**: `durationMs`, else `endedAt - startedAt`. The harness does not time anything itself: the time is what the
  capture recorded, wall clock from question to finished answer. Missing, negative or unreadable values are reported as
  `not measured`, never as zero.
- **Detail**: words, non-empty lines, list items, Markdown headings, fenced code blocks, inline code spans outside code
  blocks, and distinct file references (paths with a separator and extension, or names with a known source extension).
- **Coverage** (quality): the share of `expected` points the answer mentions (case-insensitive substring), with the
  missing ones. The expected points of both records of a pair are merged and applied to both answers. Without expected
  points coverage is `not evaluated`.
- **Score** (quality): the manual `score`, when given.

Per pair, the difference aether minus baseline for time, words, file references, coverage and score.

Summary: for each metric, over the pairs where both answers have a value, the mean and median of each condition and how
many pairs each condition wins (lower time wins; more words, file references, coverage and score win) or ties.

Detail is a measure of how much an answer says, not of whether it is right: a longer answer is not a better one.
Quality is only what coverage and the manual score measure.

## Capturing AETHER's answers

The harness compares; it does not capture. AETHER's side can be captured with an ignored live test that asks a battery
(a JSON array of `{"question", "expected"?}`) to the real AETHER with one Claude Code model and writes the records above
(`condition: "aether"`, `durationMs`, `expected`). It spends real turns of your own Claude subscription, so it never
runs in `cargo test` or `verify.mjs`:

```sh
cd src-tauri
AETHER_EVAL_BATTERY=battery.json AETHER_EVAL_OUT=aether.jsonl cargo test --lib -- --ignored --nocapture eval_live
```

- `AETHER_EVAL_MODEL` (default `claude-haiku-5-5`) and `AETHER_EVAL_EFFORT` pick the model; `AETHER_EVAL_ONLY` the
  questions (`1-6`, `7,9`); `AETHER_EVAL_CWD` the working root AETHER reads (default: this repository). Point it at a
  clean checkout when the comparison's baseline ran on one: AETHER reads `git diff` too.
- `AETHER_EVAL_AGENT=<prompt>` starts a real `claude -p <prompt> --permission-mode dontAsk` in that root before the
  first question, without hooks and outside any terminal host, and prints `Live session detected by Tailer: <bool>
  (after <ms>)` once the in-process observer sees it (or after `AETHER_EVAL_AGENT_WAIT_SECS`, default 60).
- `AETHER_EVAL_PRIMARY_TIMEOUT=1` (with `AETHER_EVAL_ENGINE` `claude`, `openai` or `agy`) makes the primary time out
  mid-turn, with the engine fallback on: the engine chosen answers its first model call (`AETHER_EVAL_PRIMARY_OK_CALLS`,
  default 1) and every later one fails with `timeout`, so the turn hops to the same real engine in the `agy` slot after real
  reads (`claude` and `agy` run as settings engine `claude`, `openai` as `openai`). Each record adds `fellBack`,
  `fellBackFrom`, `engineEvents`, `modelCalls` and `hopAtCall`, to check that after a fallback the answer is the full
  synthesis and not a progress note.
- Next to the records, `<out>.trace.jsonl` keeps AETHER's events per question (states, tool starts and results with
  their milliseconds), to see how many model steps a turn took and which calls it made.

The observer runs in the test process over your real `~/.claude/projects`, with an ephemeral collector port; AETHER's
memory is in memory, with the working root as its only root and every switch off. The source is
`src-tauri/src/aether/eval_live.rs`.

## Native eval

`AETHER_EVAL_NATIVE=1` (with `AETHER_EVAL_ENGINE=claude`, model `claude-sonnet-5-5` unless `AETHER_EVAL_MODEL` says
otherwise) asks every question of `AETHER_EVAL_BATTERY` (`docs/perf/aether-native-battery.json`: `{id, kind, question,
expected?, plan?, createsName?}`) to two sides: the JSON envelope (forced via the test-only seam) and native
tool calls over the MCP bridge (the production default). One rig answers both, toggled right before each turn, and the
conversation is forgotten between answers. `AETHER_EVAL_NATIVE_RUNS` (default 2) sets the runs per side, and the side that
goes first alternates per run. A guard question names `{SCRATCH}`, a working root the rig adds; the rig never answers a
card, and `createsName` is a folder that must not exist afterwards. A question with `plan: true` is asked with plan mode on.

`AETHER_EVAL_OUT` gets one record per answer (side, latency, tool calls, cards, `mode`: `native`, `fellBack`,
`envelopeByDesign` or `envelope`, errors, tokens when known, the answer), `<out>.trace.jsonl` the events, and next to it
`native-eval-blind.json` (each pair as `X`/`Y` in random order, for a grader that must not know the side) and
`native-eval-key.json` (which is which; `AETHER_EVAL_NATIVE_SEED` fixes the order). The run stops when more than three
consecutive answers fail with the same provider error. Keep the outputs in `docs/perf/runs/`, which is not tracked: they
hold real session content.

Native turns spawn the CLI with `aether-tui --mcp-bridge` as the relay. In a test build `current_exe()` is the test binary,
which does not serve that flag, so `native_turn::bridge_exe` reads `AETHER_EVAL_BRIDGE_EXE` (only under `cfg(test)`; the
eval defaults it to `AETHER_EVAL_HOST_EXE`, else the built `target/debug/aether-tui.exe`: run
`cargo build --bin aether-tui` first). Without it every native turn would fall back to the envelope; the records say which
turns really ran natively (`mode`, `bridgeSessions`).

The native eval also runs `AETHER_EVAL_ENGINE=openai` (Codex CLI), `agy`, `anthropic-api` and `deepseek` (the envelope side is forced through a test-only seam, since native is the only production transport); `AETHER_EVAL_MAX_INPUT_TOKENS` stops a run cleanly once both sides' input tokens pass the cap (results in `docs/perf/aether-native-eval.md`, section T10).
