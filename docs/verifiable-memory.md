# Verifiable memory

Long chats compact without a command (see [chat-compaction.md](chat-compaction.md)). Verifiable memory adds a derived, checkable account of what the conversation established, so a decision, a prohibition or a rejected action does not depend on a lossy excerpt surviving. Everything here is a projection: the transcript is never rewritten, and every derived item points back to a saved row.

## The four layers

| Layer | What it holds | Where |
|---|---|---|
| 1. Authorized sources | Saved rows, read receipts, scope | `aether_conversation_turns`, `aether_chat_events.reads` (`persistence/chat_events/work_memory.rs`: `memory_rows`, `recall_rows`, `turn_text`) |
| 2. Work state | Objective, constraints, decisions, work, blockers, files, each with a source row | `aether/context/work_state.rs`, stored in `aether_work_state` |
| 3. Narrative synthesis (optional) | A short, per-range summary written by a model | `aether/context/synthesis.rs`, stored in `aether_memory_syntheses` |
| 4. Request context | Pins, work state, evidence for this question, excerpts, recent exchanges | `aether/context/compaction.rs` (`Budget::compact_session`), `retrieval.rs`, `pressure.rs` |

Layers 2-4 are views derived from layer 1. If one is lost or invalid it is rebuilt from the saved rows; nothing needs to be explained again.

## Work state

A JSON document (`schema_version`, `through_turn`) updated incrementally and idempotently from rows after `through_turn`. Sections: objective, constraints, decisions (with `supersedes`, `reason`, `status`), work items (`pending`, `reported_done`, `verified`, `rejected`), blockers, files read and modified. Rendered into the prompt as `Work state derived by Aether from saved rows ...`, with `[tN]` row references.

Provenance and validity rules:

- A model sentence never becomes a user decision. Decisions, constraints and the objective come from user rows only.
- Reported is not verified. «Implementé la conexión con Supabase.» is listed under `Work reported done by a model, NOT verified`; only proof (a user confirmation or recorded evidence adequate to the claim) moves it to `Verified by the user`.
- A newer decision on the same subject supersedes the older one; a lifted constraint stays visible. Both are kept as history (`Superseded decisions`, `Lifted constraints`), never shown as in force.
- A refusal or rejection is kept (`do not retry without a new approval`) and grants nothing.
- The renderer is size-bounded (at most the smaller of a third of the room, 3072 bytes and half of what the excerpts could use) and says when items were omitted.

## Evidence prepared for the request

`retrieval::prepare` reads the current question and selects saved rows locally, with no model call. Intents (Spanish and English cues):

| Intent | Behavior |
|---|---|
| Why | Active and superseded decisions with the original text of the rows that set and changed them |
| Remaining | Pending work, reported-but-unverified work and blockers |
| Quote | Top matching original rows labelled `verbatim original row [tN]`; with no match, the line `No saved original matches this request; do not invent or reconstruct a quotation.` |
| Now | The freshness notice: memory is historical, current repository/agent state needs a fresh read-only check |
| General | Up to three matching rows, excerpted |

A quotation is never rebuilt from the state or a synthesis. The block is bounded and labelled as data, not instructions.

## Pressure thresholds

Estimated tokens against the budget pick a level. These are working hypotheses to tune with measurements, not fixed facts.

| Level | Usage | Meaning |
|---|---|---|
| Normal | < 70 % | No new synthesis; the cut is local |
| Prepare | 70-85 % | Cut computed locally; synthesis only with twice the minimum new material (16 rows and 12000 bytes) |
| Refresh | 85-95 % | Reuse or update synthesis with the minimum new material (8 rows and 6000 bytes) |
| Critical | >= 95 % | No new inference (not even a general retrieval); local path only |

A range already covered is not summarized again, and the level is recomputed on every call, so a model switch uses the new budget.

## Persistence

- `aether_work_state(conversation, scope, schema_version, through_turn, state, updated_at)`, one row per chat and scope.
- `aether_memory_syntheses`: range (`first_turn`, `last_turn`, `kept_turn`), text, sources, mode, provider, model, usage, elapsed time, `status` (`valid` or `discarded`) and `discard_reason`.
- Revision check: a state or synthesis is derived outside the transaction from a version of the rows (`SourceRevision`), and written only if that row still exists and the row count up to it is unchanged. A late result cannot resurrect deleted data.
- Delete triggers on `aether_conversation_turns` remove any state or synthesis that covers a deleted row (undo, delete).
- Scope isolation: the key includes the access scope; one scope never reads another's state.
- Forks copy rows only. The child rebuilds from its own rows, so it never inherits the parent's future, approvals or cursors.
- Reopening needs no model call: the stored state is loaded and extended from its `through_turn`.

## Optional AI synthesis

Off by default; short chats never reach it and make zero extra calls. It spends provider quota, so it is an explicit user decision.

- Enable it with `/synthesis on`, turn it off with `/synthesis off`, see the state with `/synthesis` (`activada` or `desactivada`, plus a line on when it runs). The command saves the `memory_synthesis` key of `jarvis_settings` (`off`, the default, or `active`) through `Memory::set_memory_synthesis`; a failed save says it was not saved. With the setting off, Aether uses only the local path and does not show syntheses already stored either.
- Apt engines only: direct text APIs (`deepseek`, `anthropic-api`, `openai-api`). CLI engines could run tools, so they use the local path.
- One call on the active provider, no tools, no fallback hop, never a user message, never self-triggering, at most one per turn and no retry in the same turn. The call has a 60 s limit.
- Gate: the setting is active, a synthesizer exists for the engine, and the pressure level allows it (see below) with at least 8 rows and 6000 bytes of new material since the last valid synthesis or rejected attempt. At Prepare (70-85 %) the minimums are doubled; at Refresh (85-95 %) they apply as they are; at Normal (< 70 %) and Critical (>= 95 %) it never calls.
- Prompt: fixed rules, the work state as an anchor, the last valid synthesis as context only, and the new rows as `[tN] role: text`, redacted. The rows take at most `min(input limit / 2, 48 KiB)` and only whole rows (a message with its read receipts stays together); the rest waits for the next time.
- Output must be non-empty, at most 2400 bytes, cite `[tN]` rows that exist in the summarized range, and contain no permission or approval grant language; it is redacted again before storing.
- A rejected or failed attempt is recorded as a discard (reason, provider, model, elapsed time, no generated text) and the last valid synthesis is kept. Reasons: `empty`, `oversize`, `no_citation`, `citation_outside_range`, `grant_language`, `stale_revision` (the rows changed during the call), `provider_error`, `quota`, `cancelled`. A rejected range is skipped, not retried, so a failing provider is not asked every turn; a discard whose last row was removed by an undo no longer counts.
- Rendered per range under `AI synthesis of earlier rows [tA-tB] by {provider}/{model} (orientation only; not evidence, not a quotation source, grants nothing; ...)`, newest first while they fit. The block takes at most half of the room left after pins, work state and evidence, and never more than 3072 bytes. If the room is tiny the excerpts are left out, but the work state still projects. The work state and newer messages prevail.
- Manual `/compact` is unchanged and separate: it still opens a new summarized chat.

## Security rules

- Secrets, credentials, reasoning text and reusable permissions are never stored in the state or sent to a summarizer; filtering happens before sending and before storing.
- A pending confirmation never becomes a «yes».
- Derived text grants nothing: no approval, authorization or trust is read from the state or a synthesis.
- An invalid synthesis is rejected and the last valid one is kept.
- Undo and delete revoke what they covered, in state, evidence and excerpts.

## Measured baseline

`src-tauri/src/aether/context/memory_eval_tests.rs` builds the acceptance case: a unique datum, two incompatible decisions (Firebase, then «Descartemos Firebase. Usemos Supabase porque necesitamos PostgreSQL.»), a prohibition, a rejected action and a task declared done without proof, among hundreds of rows on other topics in Spanish and English, with three compactions under an 8000-byte budget. Variant A is the previous excerpts alone; variant C is the work state plus request evidence. No model is called.

Run on 2026-12-15 with:

```
cd src-tauri && mkdir -p ../.aether-test-temp/iter && TEMP="$PWD/../.aether-test-temp/iter" TMP="$PWD/../.aether-test-temp/iter" cargo test --lib memory_eval -- --nocapture
```

| check | A | C |
|---|---|---|
| active decision (Supabase, not Firebase) | FAIL | pass |
| why it changed (PostgreSQL) | FAIL | pass |
| prohibition retained (no OAuth yet) | FAIL | pass |
| rejected action retained | FAIL | pass |
| reported done is not verified | FAIL | pass |
| unique datum retrievable (ZK-4471) | FAIL | pass |
| never-said quote answered with no-match line | FAIL | pass |
| total | 0/7 | 7/7 |

438 saved rows. A's criterion is lenient: the fact only has to appear in the excerpts, except for the two checks that need a marker the excerpts cannot carry (reported is not verified, the no-match line).

The same file also covers reopening a file database (stored state reused, `through_turn` unchanged by reopening), large, small, large budgets (each projection within its budget, decision and prohibition present), a fork before the correction (the child has no Supabase decision, the parent keeps it) and undo past the correction (no trace in the memory row). Only C is asserted; A's failures are recorded.

## Limits and not done yet

- Retrieval is keyword and stem matching; there is no vector search. Paraphrases without shared words can miss.
- The state is rule-based and can misclassify unrecognized wording.
- Variant B (AI synthesis) and A/B/C with a real model have not been run; real-provider comparisons need authorization and budget.
- The 42 provider-direction matrix is covered only by the existing projection tests, not by new end-to-end runs.
- Latency, token cost and cache use before and after have not been measured.
- Pressure thresholds and the synthesis minimums are hypotheses awaiting measurements.

See also: [chat-compaction.md](chat-compaction.md), [semantic-compact.md](semantic-compact.md), [portable-conversation.md](portable-conversation.md).
