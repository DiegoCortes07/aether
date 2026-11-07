# OpenCode retained messages

`opencode_transcript::OpenCodeTranscriptStore` is a read-only backend for OpenCode v2. It reads the provider's full retained `/api/session/{id}/message` records, not just `/context` or the activity watcher’s 4,000-character summaries. AETHER now requests it through source-specific `session_list/session_read`; see `docs/aether-retained-sources.md` for the independently tested bridge.

## API

- `default()` uses the existing bounded CLI process runner. `with_get(...)` injects a GET implementation for synthetic tests.
- `list(cursor, limit)` returns source/session metadata, `state`, `sessions`, `next` and warnings. Limit: 1–50. `updatedMs` is included only when the provider supplies an unsigned integer `time.updated`; missing freshness is not invented.
- `read(session_id, cursor, page_chars)` returns filtered JSONL text, `next`, `eof`, state and warnings. Concatenate content pages before parsing JSONL. Page size: 1–16,384 Unicode characters. Echo returned cursors unchanged; do not construct them. Hashes are strings to survive JavaScript JSON.

The first message query uses `limit=1&order=asc`; subsequent provider queries use `limit=1&cursor=...`, never cursor plus order. Partial text pages re-read the same provider message and validate the message ID and filtered prefix. A changed prefix requires restarting. Records are returned oldest first; no final-state, tool success or file write is invented.

## Boundaries and privacy

Only fixed GET templates are executable. IDs accept ASCII letters/digits/underscore/dash (128 bytes); provider cursors have the same character class (4,096 bytes). Windows quotes the complete URI inside the npm shim command, preserving the constant `&` delimiter. No POST, model invocation, agent configuration, credentials file or database access is added. No input is sent to agent terminals.

Each CLI request has a five-second deadline and a combined 2 MiB stdout/stderr cap. A continuation permits at most 8,192 provider messages; a further nonempty message reports `state: limited`, `eof: false`. A trailing empty provider page at exactly the limit still completes normally. The most recent eight message IDs detect short pagination cycles. This is not an unbounded snapshot or a guarantee against every long server cycle. The server may change while reading.

Parsed values use the existing best-effort secret filter **before serialization**. Sensitive tool inputs withhold their explicitly associated output. Known content-block images and reasoning replay signatures are omitted; ordinary `data`, `model`, `provider`, `headers` and tool payload containers remain readable. Recorded reasoning text is source data, not a claim of access to opaque internal model state. Unknown secrets may escape this filter. Page content is not persisted in Memory, audit or copied into repository fixtures.

Missing/failed/oversized CLI data returns `state: unavailable`, `eof: false` and “sin datos”; a provider-confirmed empty result on the **first** read is `empty`. Neither means zero lifetime activity. Real OpenCode returns a `next` cursor on the last message and then an empty page; that final page ends a non-empty history with `eof: true` and `state: available`, never `empty`. Invalid selectors/cursors or malformed/nonprogressing provider responses fail explicitly.

## Digest feed

The background digest scheduler includes OpenCode using the same filtered GET reader. Tool parts with explicit `completed` or `error` status yield structured observations from their own input/result; `pending`, `running`, unknown states and reasoning do not. `callID`, when supplied, identifies the call; otherwise the retained part ID is the stable key. Bash commands and successful edit/write paths are retained, but numeric exits are not inferred from prose. Unknown exit metadata stays unknown.

OpenCode children remain independent session streams, not actors in a parent's stream. Resume cursors are validated against OpenCode's typed, session-bound shape before persistence; the existing native/Pi cursor format is unchanged. The scheduler retains its shared bounded allowance and source rotation. Sessions without provider freshness are not treated as recent on a guess.

## Evidence

**Fixtures only:** synthetic tests cover list, escaped Unicode pagination across provider boundaries, the trailing empty provider page, sensitive-result withholding, benign payload/tree IDs, malformed selectors, stale prefixes, empty/unavailable data, and Windows shim argument handling. An independent verifier's five-case harness is retained as `tests/opencode_retained_independent.rs`.

**Real data (read-only, counts only):** the production reader read three retained sessions to EOF: 85, 13 and 60 records, zero invalid JSON lines, zero duplicate IDs. An independent raw GET count (50-record pages) returned exactly 85, 13 and 60 unique IDs. That probe exposed the trailing-empty-page defect described above, which the fixtures had missed; it is fixed and pinned by a regression test.

**Synthetic digest checks:** extractor status/input mapping, real retained-store feed resume/deduplication, final empty page, the 8,192/8,193-message boundary, rejected cursor invariants, and child-process-only Windows CLI injection (no global PATH mutation).

**Untested with live data:** sessions beyond the three sampled, histories larger than 8,192 messages, a session changing while it is read, and a new live model turn. AETHER's source-specific bridge is independently verified using an owned synthetic CLI; a new live model conversation remains untested.
