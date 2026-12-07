# AETHER as an MCP server: spike and head-to-head benchmark

Branch `spike/aether-mcp-server` (2026-12-05). Feature document: `odd/tasks/aether-mcp-spike.md` (local, `odd/` is ignored).

## What was built

- `aether-tui --mcp-serve --root <folder>` (`src-tauri/src/aether/mcp_serve.rs`): a stdio MCP server that lists AETHER's 38
  `READ_ONLY_TOOLS` and runs every `tools/call` through the engine's own `dispatch_call`, with plan mode on. Any other tool is
  refused before dispatch. Tool descriptions and input schemas come from the RULES catalog lines.
- `native_rules()`: RULES without the JSON envelope contract and without the tool catalog (the MCP tool list carries it).
- Benchmark: `eval_live` with `AETHER_EVAL_MCP=1` asks every question to both sides at the same moment of the machine
  (`AETHER_EVAL_MCP_FIRST=1` asks B first). Test builds count envelope repairs and unreadable replies (`protocol.rs`).

```text
AETHER_EVAL_BATTERY=docs/perf/aether-mcp-spike-battery.json AETHER_EVAL_OUT=<out>.jsonl AETHER_EVAL_ENGINE=claude \
AETHER_EVAL_MODEL=claude-sonnet-5-5 AETHER_EVAL_CWD=<repo> AETHER_EVAL_MCP=1 \
cargo test --lib -- --ignored --nocapture eval_live_answers_a_battery_with_one_claude_model
```

## Setup

- A, current system: JSON envelope + RULES, `claude -p` with the provider's flags, one process per step.
- B, MCP: `claude -p --tools "" --restricted --mcp-config aether.json --strict-mcp-config --allowedTools mcp__aether`,
  `native_rules()` as the system prompt, and the same `<world>` text A would read at that moment, before the question.
  `--safe-mode` is left out because it turns MCP servers off.
- Both sides: Claude Code CLI on the user's subscription, `claude-sonnet-5-5`, debug build, the real agent stores, an
  in-memory AETHER memory rooted at the main checkout.
- 8 real questions (`aether-mcp-spike-battery.json`) × 3 runs = 24 answers per side. Run 2 asked B first.
- Quality was checked against git (`git log`, `git rev-list`, `git diff --stat`), the source, and the sessions the
  answers cite.

## Results

| Q | Question | A median | B median | A model calls / tools | B turns / tools | A correct | B correct |
|---|---|---:|---:|---|---|---:|---:|
| 1 | Branch and last commit | 4.4 s | 9.3 s | 1 / 3 | 3 / 2 | 3/3 | 3/3 |
| 2 | Agents that worked today | 15.8 s | 11.4 s | 2 / 12 | 4 / 3 | 3/3 | 3/3 |
| 3 | Worktrees with work not in main | 15.3 s | 16.0 s | 2 / 6 | 3 / 2 | 3/3 | 3/3 |
| 4 | What the latest session of a worktree did | 8.1 s | 19.3 s | 1 / 8 | 7 / 6 | **0/3** | 3/3 |
| 5 | Where MAX_STEPS is defined and what happens at it | 20.5 s | 22.1 s | 3 / 8 | 7 / 6 | 2/3 | 3/3 |
| 6 | How protocol.rs repairs a non-JSON reply | 45.2 s | 21.6 s | 2 / 11 | 4 / 3 | **0/3** | 3/3 |
| 7 | Branch vs main: commits and files | 13.6 s | 11.4 s | 2 / 6 | 4 / 3 | 3/3 | 3/3 |
| 8 | What the latest Aether agent is doing | 10.9 s | 23.1 s | 1 / 9 | 9 / 8 | 3/3 | 3/3 |

| Over the 24 answers per side | A (envelope) | B (MCP) |
|---|---:|---:|
| Latency, median | 14.4 s | 16.1 s |
| Latency, mean | 26.9 s | 16.8 s |
| Latency, p90 | 46.8 s | 23.1 s |
| Model calls or turns, median | 2 | 4 |
| Tool calls, median (A includes prefetch) | 8 | 3 |
| Format retries (`NO_NATIVE_TOOLS` / `FORMAT_REMINDER`) | 5 | 0 |
| Envelope repaired / no envelope at all | 2 / 4 | n/a |
| Answers lost to a format failure | 4 | 0 |
| Provider timeouts (120 s each) | 2 | 0 |
| MCP tool errors / permission denials | n/a | 0 / 0 |
| Correct answers | 17/24 (71 %) | 24/24 (100 %) |
| Input tokens, median (mostly cache reads) | 60.2 k | 72.7 k |
| Output tokens, median | 1.1 k | 1.3 k |

- A's four format losses all ended in «No pude pensar ahora: el modelo respondió con marcas de herramientas nativas…»:
  Q6 in all three runs, Q5 once. Sonnet wrote native tool-call markup instead of the envelope twice in a row.
- A missed Q4 in every run: it answered from git after one model call («No pude leer esa sesión»). B found the
  Gentle Shell session, its pause document and its 35 failing tests each time.
- A is faster when prefetch already answers (Q1) and when it stops early (Q4, Q8). Its tail is slow: two 120 s CLI
  timeouts and the format retries. B's spread is narrow.
- B's server was ready in about 2.0 s (median, debug build) and overlapped with the first model turn.

## Caveats

- One model, one machine, debug builds, 24 answers per side.
- B has none of A's turn machinery: no prefetch, no reading budget, no sources footer, no `options`/`tasks`. B gives each
  call the whole 12 KB result budget, where A splits it over the calls of a step.
- B runs without `--safe-mode`. `--restricted` alone took the prompt from 41 k to 11 k tokens (user settings skipped),
  but that CLAUDE.md, skills and plugins all stay out under `--restricted` still has to be confirmed.
- The automatic failure detector flagged three answers that only quote failure text (B Q6, A Q5 run 1). They were
  checked by hand and counted as correct.

## Verdict

The numbers justify moving AETHER's tool calls to native tool calling for the engines that support it. Accuracy went
from 71 % to 100 %, format failures went from 4 lost answers to none, and p90 latency halved. The price is a median
1.7 s
slower and about 20 % more input tokens, almost all cache reads.

What migrates is the transport, not the guards: `dispatch_call` stays the only gate.

## Production plan (for the user's OK)

> **Status (2026-12-06): implemented** on branch `feat/aether-mcp-native`. How it works and how to turn it on or off:
> [aether-native-tools.md](../aether-native-tools.md); provider command lines and isolation evidence: [aether-providers.md](../aether-providers.md);
> live evaluation and blind grading: [aether-native-eval.md](aether-native-eval.md). Differences from the plan below:
> - The installed Claude CLI (2.1.337) has no `--max-turns`: the engine counts the model's turns in the stream and stops the CLI.
> - The bridge token is the engine's own (no observer IPC token existed); the bridge checks it in constant time before any call.
> - `agy` stays on the envelope as planned; `auto` stays on the envelope too.
> - Default: on for the explicit Claude CLI engine only; Codex and the API engines are opt-in (`/native on`).

1. **Bridge into the live engine.** The MCP server runs inside the engine that owns the turn, not as a separate observer.
   `aether-tui --mcp-bridge --pipe <name> --token <turn>` relays stdio to the engine over the existing authenticated IPC.
   Every call then sees the real memory, pending questions, plan state and audit database. New `ClaudeNativeProvider`:
   `--restricted --strict-mcp-config --allowedTools mcp__aether --max-turns 20 --output-format stream-json` (streamed text and
   tool events feed `SayDelta`/`ToolStart`).
2. **Plan mode, enforced twice.**
   - `tools/list` is built per turn from the mode: in plan mode it lists only `READ_ONLY_TOOLS`, so the model never
     sees a mutating tool.
   - `dispatch_call` keeps refusing anything else with `PLAN_REFUSAL` (unchanged). A toggle during a turn applies on the
     next call and sends `notifications/tools/list_changed`.
3. **Confirmations and `AUTORIZO PELIGRO`.** These stay in Rust and never travel through MCP.
   - A mutating call returns `ToolOutcome::Ask` as today. The engine stores `Pending::Op`, shows the card, and ends
     the turn: the tool result tells the model the user was asked, and the engine stops the CLI.
   - The user's yes, or the exact phrase typed on the keyboard for a Max danger, is handled by the existing pending path.
     `policy::danger` is still checked inside the tool.
   - A model or an injected transcript cannot supply the phrase: it is never an argument.
4. **`action_audit_log`.** No change to where rows are written: `run_tool_recorded` and the confirm paths. Add the transport
   (`mcp`/`envelope`) to each row, and one row per bridge session (engine, model, turn token).
5. **Keep what the envelope loop adds.**
   - Prefetch results go into the first message.
   - Sources still come from `dispatch_call`.
   - `options`/`tasks` become two effect-free tools (`offer_options`, `propose_tasks`).
   - `MAX_STEPS` becomes `--max-turns`, and the reading budget becomes a wall-clock limit.
6. **Engines.**
   - Native tools for `claude` and `codex` (CLI MCP).
   - Native function calling for `anthropic-api`, `openai-api` and `deepseek`, using the same tool registry and schemas.
   - `agy` stays on the envelope until its ACP tool support is checked.
   - The envelope stays as the fallback hop until native has run in daily use.
7. **Rollout.**
   - A setting (`native_tools`), off by default.
   - Then `eval_live` on the full existing battery (`docs/aether-compare.md`) plus this one.
   - Then default on for `claude`.

Risk of the implementation: items 2 (confirmations, plan-mode guard) and 3 (provider contract). Each unit gets its own
commit and an independent verifier.
