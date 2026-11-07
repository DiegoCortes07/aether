# Gentle Shell subagent lineage

Radar joins Gentle Shell task metadata to **the canonical child session path**, then waits for that file's actual JSONL session header and a recognized provider. It never guesses relationships from model, project, process ID, or timestamps. A parent does not have to be observed before its children.

## Event contract

- `sessionId`: actual child JSONL header ID, never the task ID or parent ID.
- `parentSessionId`: optional caller ID from the task record; omitted for legacy/unmatched/native events.
- `actor`: task's authoritative agent role (for example `work` or `verify`).
- `actorId`: stable task ID, distinguishing parallel siblings.
- `source`: `gentle-shell`.
- `model`: actual session-reported model; task-declared model is a fallback only when no actual model is known. Task metadata never selects the provider card.

On first attachment, Radar emits one text-free `session.start` metadata event. This also handles records appearing after a child was already followed. Existing conversation events are not replayed or mutated. Subsequent events carry the same lineage. Consumers should treat this start event as an identity update, not as a conversation message or a second child. Nested relationships use the same contract; UI traversal must guard against cycles.

## Discovery and privacy

The existing watcher scans the sibling `gentle-agents/tasks` directory only for a configured `gentle-agents/sessions` root. The existing `AGENT_RADAR_GENTLE_SHELL_DIR` override continues to select the base directory; no new configuration is required.

Only `task.id`, `agent`, `parentSessionId`, `sessionPath`, and `model` are deserialized. Unknown fields, including prompts, result text and thread items, are skipped, not exported. Session text still obeys Show text. No model calls or additional threads are used.

Records require a matching safe filename/task ID, a nonempty bounded role and safe parent ID, and an absolute canonical JSONL path inside that exact child-session root. Invalid, oversized, unmatched, self-parented, and conflicting records do not create relationships. Native Claude/Codex adapters and ordinary Pi sessions are not joined to these records. The first accepted identity remains stable for a followed file.

Each existing scan considers at most 2,048 task filenames and reads at most the 128 most recently modified candidates. A record may be up to **1 MiB**, including ignored prompt/result/thread payloads; all roots share a **32 MiB read budget per scan**. This admits large task records without increasing the previous maximum scan-byte allowance (128 × 256 KiB). Reads remain bounded if a file grows during inspection. Modification time orders the bounded inspection budget only; it is never evidence of parentage. Oversized records or histories beyond these budgets can leave children unmatched. Multiple tasks naming one resumed session path are ambiguous and deliberately remain unmatched rather than guessing which task owns historical events.

The installed Gentle Shell history writer persists completed task records. Until a record is available on disk, a running child remains visible as a generic subagent with no invented parent. This backend cannot promise live nesting before the host exposes metadata; supporting that would require a separate host-side live metadata seam.

## Verification

Synthetic watcher fixtures cover large ignored thread payloads, the exact per-record limit and its overflow, the shared scan-byte budget, growth without replay, late attachment without replay, nested/sibling identity, actual model precedence and fallback, parent discovered later, bootstrap without history, privacy disabled, malformed/unmatched/conflicting records and unrelated sessions. Model tests cover optional-field wire compatibility. No real conversations are used as fixtures.
