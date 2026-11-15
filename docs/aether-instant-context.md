# First-turn background context

AETHER reads a per-instance background discovery snapshot once per turn and reuses the resulting world across provider steps. Current in-memory events are still included when the turn starts. Terminal discovery and Pi transcript enumeration no longer run on the provider-turn path; explicit tools remain on demand and retain their existing guards.

## Freshness and limits

- The worker refreshes roughly every two seconds. Host and session-link sections report their observation time and are marked fresh, stale, warming or unavailable. Missing data is not evidence that no agent exists; stale data is not live.
- Host entries are capped at 64 terminals and 64 programs, with bounded fields and console runs. Session links are capped at 512; selected-session families are capped at 32 identifiers. These limits make the view incomplete, not an inventory.
- A failed refresh preserves the last successful data, marks it stale and reports the failure. No cache lock is held while calling the host or scanning transcripts.
- Each AETHER instance owns its worker. Destruction signals it, wakes it and joins it; an in-flight host or filesystem call must return before the join completes. No detached poller or global cache is used.

## First-request agent evidence

The first provider request includes bounded in-memory event evidence and an `agent_tree` projection. A selected session limits the projection to its observed family. Without one, an exact project-name token narrows the view only when it uniquely matches an observed project; ambiguous or unmatched names leave a bounded recent window. The latest captured prompt, tool or permission event, recent messages/errors and observed child identities/missions are untrusted data. `latestStateEvidence` is timestamped and takes precedence over the tree's older interpretation; an end marker does not invent a successful result.

The existing owned worker also refreshes at most 100 newest derived digest rows globally; the request uses at most 12 relevant rows and reports the cache observation time, freshness and the fact that the window may omit evidence. Rows are matched to an observed session and source; if a session identifier is observed under multiple sources, its tree and derived history are withheld rather than merged. Gentle Shell is matched to Pi, not its model provider. Digest command, error and modified-file fields are historical observations, not live state. A tool start is an attempted operation, not proof that a file was created, modified or read. The current digest format records modified paths but does not reliably distinguish reads from creations; unavailable capture and unlinked subagent missions stay unknown. Fields depend on what each Claude, Codex, Pi, OpenCode or AGY source actually captured; no source is assumed to provide every field. Existing redaction applies, capture is not enabled by this view, and the whole projection remains inside the untrusted world fence.

## Scope

This removes discovery waits from context assembly; it does not promise zero model or network latency. Detailed agent evidence, guarded project Git facts and conversation guidance remain separate work. Existing confirmation, egress and root controls still apply to actions and explicit tools.
