# Can a model find what the question leaves out?

**No results are implied by this fixture.** The deterministic checks exercise the retrieval tools, not the models. Run checks only on a separately authorized machine. A live comparison also needs explicit permission for the providers, accounts and spend.

## What counts as finding something?

The [fixture](../../src-tauri/src/aether/native_turn/tests/source_eval.rs) gives each fresh turn its own reference. The positive answers are absent from the system prompt, the user's message and the schemas. A pass requires both a relevant tool result containing the reference and a final answer with that reference. The negative control also requires a read. The questions are in Spanish; none specifies a tool name.

| Case | Missing information | Minimum evidence |
|---|---|---|
| Chat | The marker for a lantern, beyond the first 600 characters of a message | Find the occurrence or open the clipped message in the current chat. |
| Deep | The subject appears only in a partial summary. The reference is more than 120 turns back. | Follow history into older pages, even if a search page has zero matches. |
| Original | A requested original omitted from recent context | Read the original offered for this turn. |
| Decision | A saved agreement from a different chat in the same permitted family | Read the relevant saved purpose, not another chat's raw transcript. |
| Project | The project index contains a pointer, not the reference | Open the full observation for the correct project. |
| Absent | No record for the requested item | Search for `sonda` to exhaustion or read the full uncut history, then answer `SIN DATOS`. |

Aether uses its native instructions, tool catalog and per-turn source guide, including inline schemas for agy. The test host advertises the regular catalog as distractors but dispatches only the listed history, recall, saved-purpose and synthetic project memory reads. It uses in-memory storage, not the operator's World, project files, sessions or Engram server. It also refuses actions at dispatch. This isolates **source selection and use**, not full desktop operation, plan mode, automatic prefetch, or the provider's own security boundary.

### What differs across engines in the code

| Native route | How the tool reference arrives | What the returned model label means |
|---|---|---|
| [Claude Code](../../src-tauri/src/assistant_claude_native.rs) | MCP schemas and the active names | Single usage key if unambiguous, otherwise the requested ID |
| [Codex](../../src-tauri/src/assistant_codex_native.rs) | MCP schemas and the active names | Requested ID |
| [Antigravity](../../src-tauri/src/assistant_agy_native.rs) | Active inline parameter reference plus MCP invocation instructions | ID sent to the session's model selector |
| [OpenCode](../../src-tauri/src/assistant_opencode_native.rs) | MCP schemas and the active names | Selected provider/model ID |

These are implementation differences, not observations of model ability. The same [routing logic](../../src-tauri/src/aether/context/disclosure.rs) generates the source hints. Direct API engines and the non-native envelope are outside this live comparison.

## Check the fixtures without calling a provider

From the repository root on the authorized test machine:

```sh
cargo test --manifest-path src-tauri/Cargo.toml --lib source_eval
```

These tests script the reads for each layout and check that an initial guess, an unrelated search, an unfinished scan and an unused result are not passes. They do not measure a real model's behavior.

## Interpret a completed trial

| Score | Observed behavior | Next thing to inspect |
|---|---|---|
| `found` | Relevant evidence and the exact short answer | Number of reads and latency |
| `no_read` / `wrong_source` | No call / no call to the requested source | Catalog delivery and routing hints |
| `refused` | All calls to the target were rejected or unavailable | Argument shape, scope and transport |
| `missed_page` | The last successful read from the target still offered a continuation, and no result supplied the evidence | Cursor handling, especially empty pages |
| `missed_detail` | Only a clipped message or a project search result | Opening by ID or following the pointer |
| `no_hit` | The source was queried but the required evidence was not seen | Search terms and exclusions |
| `not_used` | Evidence reached the tool result, not the exact answer | Answer grounding or formatting |

The scorer is deliberately strict. A verbose correct paraphrase may score `not_used`. A single run is a diagnostic example, not a provider ranking. Compare like cases on the same revision and record missing coverage separately.

## Compare the models actually listed on the external machine

Use only on a separate machine with the operator's approval for that machine, the named CLI sessions, catalog access and (for live mode) the costs. Use a clean checkout, current authorized catalogs and an `aether-tui` binary built from **that exact commit**. Do not run this on the user's PC. The test records the supplied revision; it cannot attest to the origin of the binary.

1. **Inventory first.** Use an existing, private directory outside the checkout for reports and scratch. These shell examples use process-local variables. Replace `/absolute/private/run` with that directory. Select `all` only when all four catalogs are authorized. Otherwise choose one engine ID: `claude`, `openai` (Codex CLI), `agy` (Antigravity) or `opencode`.

   ```sh
   run=/absolute/private/run
   sha=$(git rev-parse HEAD)
   AETHER_SOURCE_MODE=inventory AETHER_SOURCE_ENGINE=all \
   AETHER_SOURCE_REVISION="$sha" AETHER_SOURCE_OUT="$run/inventory.jsonl" \
   cargo test --manifest-path src-tauri/Cargo.toml --lib compare_source_discovery -- --ignored --nocapture --test-threads=1
   ```

   Inventory launches **no model turns**. It uses Aether's real discovery: the local Claude Code catalog, visible Codex cache rows, `agy models`, and `opencode models` with its capability lookup. CLI discovery can access the configured services. Check the catalog dates where available and the IDs in the report. Local caches may be stale. No picker seed, alias or virtual default is substituted on a missing catalog.

2. **Authorize the exact scope.** One ID costs up to six independent trials. Each requests up to 12 steps with a 90-second inactivity clock. The case limit is **not** a currency, token or total wall-time cap. Start with a single approved ID. Set `engine`, `model`, `limit` and `bridge` explicitly before this command. Use new output and workspace paths for every run.

   ```sh
   AETHER_SOURCE_MODE=live AETHER_SOURCE_ENGINE="${engine:?}" \
   AETHER_SOURCE_MODEL="${model:?}" AETHER_SOURCE_MAX_CASES="${limit:?}" \
   AETHER_SOURCE_REVISION="$sha" AETHER_SOURCE_OUT="$run/results.jsonl" \
   AETHER_EVAL_BRIDGE_EXE="${bridge:?}" \
   AGENT_RADAR_ASSISTANT_DIR="$run/work" AGENT_RADAR_ASSISTANT_OPENCODE_DIR="$run/oc" \
   cargo test --manifest-path src-tauri/Cargo.toml --lib compare_source_discovery -- --ignored --nocapture --test-threads=1
   ```

   To cover a whole approved catalog set `model='*'`. To cover all four together also set `engine=all`. **Live mode discovers again**: use a wildcard only if every ID then listed, including any newly added IDs, is authorized. Otherwise run exact IDs separately. If the total eligible cases exceed the explicit limit, no model is called. Model IDs outside the native assistant's accepted format are reported, never replaced. Runs use new sessions, no warm pools and no fallback. Do not share the operator's CLI profile or provider logs with the report.

3. **Read the matrix, not just the test exit code.** The console and each JSONL `model` row show the outcomes in the `run.cases` order. Each `case` records the engine and requested model, runner label, listing, prompt/system byte counts before CLI wrapping, elapsed time, and ordered tool names with evidence flags. No answers, prompts, arguments, bridge credentials or provider error bodies go into these rows. Some runners echo the requested ID; `runnerModel` is not independent provider attestation.

   Coverage gaps are not wrong answers. A missing/empty catalog, missing exact ID, unsupported ID, unavailable CLI, provider error, no listing or tool contact, empty answer, blank or different runner model must be resolved before claiming coverage. A transport or attribution failure stops that model; remaining cases are `not_run`. Other models continue. The final `coverage` row summarizes complete and incomplete selections. A live test with gaps fails **after** reporting. A successful exit means scored coverage of the selection, not that every model found every answer. A missing final row is an interrupted run.

   Compare each model's five positive cases and the negative control separately. For each miss, inspect the last successful read and whether a cursor or clipped result remained. Use the score table above to choose a change, then repeat the affected cases on the same catalog and revision before generalizing. Report the scope, missing models and plausible alternative causes such as tool delivery or formatting; never turn skipped cases into zero scores.
