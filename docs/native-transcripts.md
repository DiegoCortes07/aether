# Native retained transcripts (Claude Code, Codex, Antigravity)

`native_transcript::NativeTranscriptStore` is a read-only backend for the JSONL transcripts that Claude Code, Codex and Antigravity keep on disk. Unlike the Thread, which shows activity summaries capped at 4,000 characters, it returns the **complete retained records**, filtered. Pi/Gentle Shell keeps its own reader (`pi_transcript`, see `docs/gentle-transcripts.md`). AETHER requests these records on demand with source-specific `session_list/session_read`; see `docs/aether-retained-sources.md` for the independently tested bridge and its limits.

## API

- `default_roots()` uses the same roots as the watchers: `~/.claude/projects` (or `CLAUDE_CONFIG_DIR/projects`), Codex sessions (`AGENT_RADAR_CODEX_DIR`, `CODEX_HOME/sessions` or `~/.codex/sessions`) and `~/.gemini/antigravity-cli/brain` (or `AGENT_RADAR_AGY_DIR/brain`). `new(...)` injects roots for tests.
- `list(source, cursor, limit)`: `source` is `claude`, `codex` or `agy`; limit 1–50. Returns `state`, `sessions` (`source`, `id`, `updatedMs`, and for a Claude subagent `actorId` plus `parentSessionId`), `next` and warnings. Newest first.
- `read(source, session_id, actor_id, cursor, page_chars)`: filtered JSONL text, oldest record first. `actor_id` only exists for Claude subagents. Page size 1–16,384 Unicode characters. Concatenate pages before parsing; echo cursors unchanged. Hashes are strings to survive JavaScript JSON.

## Identity

Callers select a session by source and id, never by path, and no path is returned.

| Source | Layout | Session id | Actor |
|---|---|---|---|
| Claude | `<project>/<session>.jsonl` | file name | — |
| Claude subagent | `<project>/<session>/subagents/agent-<actor>.jsonl` | parent session (same `sessionId`) | file name after `agent-` |
| Codex | `<year>/<month>/<day>/rollout-<time>-<uuid>.jsonl` | trailing ASCII 8-4-4-4-12 UUID; other names are not listed | — |
| Antigravity | `<conversation>/.system_generated/logs/transcript.jsonl` | conversation folder | — |

Claude's `parentUuid` links entries inside one transcript; it is not a session parent and is not used for hierarchy. Antigravity and Codex parent links are not inferred.

## Boundaries and privacy

- The walk counts every directory entry and stops at 4,096 (`limited`); it keeps only plain local entries inside the canonical root, rejecting symlinks, Windows reparse points and network paths.
- A file over 16 MiB returns `state: limited`, `eof: false`, no content and “sin datos”. It is not streamed or partially read.
- A missing root returns `unavailable` with “sin datos”; an existing root with no transcripts returns `empty`. Neither means zero lifetime activity.
- Malformed lines are skipped and counted in a warning; an unterminated final line (still being written) is not shown and is reported. A leading UTF-8 byte-order mark is ignored.
- Filtering runs on **parsed values, before serialization**, with the existing best-effort secret filter. Known opaque fields are omitted: thinking signatures, `redacted_thinking`, Codex `encrypted_content`, image blocks. Ordinary `data`, `model`, `provider`, `headers` and tool payloads stay readable. Recorded reasoning text and summaries are source data, not access to hidden model state.
- When a tool call's arguments look sensitive (`.env`, `credentials`, `id_rsa`, private keys, `.npmrc`, `.netrc`), its output is withheld — including the copies each agent repeats elsewhere: Claude's `toolUseResult` and nested `progress` records; Codex `event_msg` output (`stdout`, `stderr`, `aggregated_output`, `formatted_output`, MCP `result`) and items repeated in `compacted.replacement_history`. Image copies are omitted too: Claude `toolUseResult.file.base64` and Codex user-message images. Unknown secrets and record shapes not listed here can still escape this filter.
- Cursors are bound to source, session, actor and the filtered prefix: appending to the transcript keeps a cursor valid; rewriting earlier content makes it stale.
- Nothing is persisted to Memory or the audit log, and source files are only read.

## Antigravity digest feed

The fair background scheduler also lists `agy` conversations using transcript mtime for freshness and feeds the existing filtered native reader. It retains the global 200-session and per-source 50-row listing bounds and rotates the starting source when the budget is exhausted.

- Only records with unsigned `step_index` and status `ERROR` or `DONE` produce observations. `RUNNING`, unknown states and invalid step indices produce none.
- `ERROR` retains the filtered `content` as a bounded diagnostic (or a fixed missing-diagnostic marker). `DONE` retains an observation, not a claim that a command succeeded.
- No tool call ID, command, exit code, trace or modified file is inferred. The AGY `source` field identifies the step producer (`MODEL`/`USER`), not the harness. Stream identity comes from the reader; idempotency uses the existing filtered-line sequence, never fabricated tool correlation.
- AGY rows have `Step observation` summaries and persisted source code 5; existing source codes 0–4 are unchanged. Only cursor metadata and masked bounded digest fields enter Memory; transcript bodies are not copied wholesale. The reader itself remains read-only.
- AGY cursors must be source/session-bound native read cursors with no actor, numeric offset, 16-digit hexadecimal prefix hash and no unknown keys. Other sources retain their existing cursor rules. Pagination, oversized-source `limited`, stale-prefix and confinement behavior remain the native reader's responsibility.

## Evidence

**Fixtures only:** synthetic tests cover identity (root, subagent, Codex, Antigravity) without paths, unavailable versus empty roots, list paging, complete Unicode records across pages, value filtering and linked withholding in Claude and Codex, duplicated-output withholding, invalid selectors and foreign/stale cursors, append, the 16 MiB limit, malformed and incomplete lines. RED was observed against a stub (0/7). The duplicated-output test passed on first run, so two mutations proved it: disabling either guard leaked the synthetic copy.

**Independent verification:** a separate verifier's own harness found one blocker — a Codex file name ending in a multi-byte character made `list`/`read` panic for every Codex session — and six advisories. A metadata-only census of the real transcripts (counts only) showed which shapes exist: 175 Claude `toolUseResult.file.base64` image copies (which would have been returned), and zero `progress` records, MCP results, compacted histories, Codex user images, byte-order marks or non-UUID rollout names. All were fixed with RED observed first; the shapes absent from current data are fixture-only hardening.

**Independent correction check:** a reconstructed five-case harness passed against the corrected production library, with five actual Windows junctions created and rejected (Claude project/subagents, Codex year, Antigravity logs, and configured root). Unicode/non-UUID names, duplicated output filtering, BOM, exact Unicode reconstruction, cursor binding and unchanged fixture bytes were checked. The complete harness was returned inline and retained in `tests/native_retained_independent.rs`; it does not depend on an ephemeral scratch path.

**Real data on the corrected code (read-only, counts only):** nine retained files reached EOF. Claude: two roots with 163 and 1,094 records, one child with 64; Codex: 140, 101 and 26; Antigravity: 20, 2 and 70. Every count matched the raw complete JSONL records in an independent filesystem walk; zero invalid JSON lines, zero raw malformed/incomplete lines, original source prefixes unchanged. The second Claude root contained 39 sensitive-output withholding markers. Newest-first selection can change as sessions write; these numbers describe the sampled files, not global activity totals.

**Untested:** transcripts outside those samples, files changing other than the append cases in fixtures, new live model turns, and histories larger than the explicit 16 MiB limit. The source-specific AETHER bridge is independently fixture-tested, not a new live model-turn acceptance claim.
