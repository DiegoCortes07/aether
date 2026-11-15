# First-turn background context

AETHER reads a per-instance background discovery snapshot once per turn and reuses the resulting world across provider steps. Current in-memory events are still included when the turn starts. Terminal discovery and Pi transcript enumeration no longer run on the provider-turn path; explicit tools remain on demand and retain their existing guards.

## Freshness and limits

- The worker refreshes roughly every two seconds. Host and session-link sections report their observation time and are marked fresh, stale, warming or unavailable. Missing data is not evidence that no agent exists; stale data is not live.
- Host entries are capped at 64 terminals and 64 programs, with bounded fields and console runs. Session links are capped at 512; selected-session families are capped at 32 identifiers. These limits make the view incomplete, not an inventory.
- A failed refresh preserves the last successful data, marks it stale and reports the failure. No cache lock is held while calling the host or scanning transcripts.
- Each AETHER instance owns its worker. Destruction signals it, wakes it and joins it; an in-flight host or filesystem call must return before the join completes. No detached poller or global cache is used.

## Scope

This removes discovery waits from context assembly; it does not promise zero model or network latency. Detailed agent evidence, guarded project Git facts and conversation guidance remain separate work. Existing confirmation, egress and root controls still apply to actions and explicit tools.
