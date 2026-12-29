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
| `missed_page` | A continuation was available, but no result supplied the evidence | Cursor handling, especially empty pages |
| `missed_detail` | Only a clipped message or a project search result | Opening by ID or following the pointer |
| `no_hit` | The source was queried but the required evidence was not seen | Search terms and exclusions |
| `not_used` | Evidence reached the tool result, not the exact answer | Answer grounding or formatting |

The scorer is deliberately strict. A verbose correct paraphrase may score `not_used`. A single run is a diagnostic example, not a provider ranking. Compare like cases on the same revision and record missing coverage separately.
