# Local semantic compaction

Aether maintains a bounded, extractive conversation summary locally. It does not call a model to summarize, and the summary is partial context—not a transcript, quotation source, or durable user profile.

## What is retained

- The complete conversation remains in its existing authorized store; this summary is only a bounded prompt projection.
- Long turns are redacted before excerpting or extracting candidates. Pins are separate, explicit user-saved facts and keep their existing limits.
- Short local rules recognize common goal, decision, restriction, pending-work, and numbered-list cues. Candidate lines preserve role/proposal markers; assistant statements are explicitly not user intent.
- Common example and hypothetical markers in English and Spanish suppress semantic extraction from that line. The original sanitized excerpt can still appear in the rolling summary.
- Corrections receive higher retention priority than ordinary candidates. Newer turns and pinned facts remain protected by the existing bounded trimming rules.

## Limits and recovery

This is a portable heuristic, not model-based semantic understanding. It can miss paraphrases or misclassify unrecognized wording. Older unqualified `Memory:` entries are legacy candidates with no trustworthy role provenance; do not treat them as an explicit user preference. If a summary update cannot be persisted, the prior stored conversation-memory row remains the recovery source; Aether does not replace it with a generated fallback. Rebuild remains possible from the retained authorized turns.

See also: [verifiable-memory.md](verifiable-memory.md).
