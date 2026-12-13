# Switching models without moving authority

Aether builds a new prompt from local sources. A provider cursor can shorten
that prompt; it cannot grant access to another chat or approve an action.
Pi's session history and Gentle Shell's separation of roles are design
references, not installed requirements.

## What can cross a turn?

| Source | Projection | Lifetime |
| --- | --- | --- |
| Visible exchanges | User and assistant text in time order; at most one requested, redacted original if it fits | Existing chat storage; direct API text stays in RAM |
| Facts and decisions | Pins plus bounded extracts with a count of retained excerpts and candidates, not a claim of complete coverage | Existing chat summary, or the private in-memory equivalent |
| Read evidence | A call name paired with its result category or row count and a source category; never a runnable tool message | In memory, most recent four read pairs in eight frames, maximum 64 frames per client |
| Model change | Previous and selected provider/model labels on a scoped switch | Same bounded in-memory journal |
| Attachment | The current request only, including a failed attachment and the response | Not eligible for local history, pinning, recall or a reusable cursor |

The read journal accepts only known read tool names. It never copies tool
arguments, result bodies, credentials, provider session IDs, hidden reasoning,
approval cards or action permissions. The visible answer remains the source
for substantive results. The journal is partitioned by chat and selected
target. Undo and forget invalidate it. Cancellation and errors discard the
pending frame. A private API answer is not fed back through a durable turn.

After a restart the database supplies saved visible messages, pins and
extracts, not inferred tool data. After manual compaction the new chat has
the summary and pins, not permission to quote another chat. Resume the
source chat for an original. A summary is not a quotation. A future durable
event schema requires a separate decision.

Privacy boundaries here describe Aether's local memory, not a provider's
retention policies. Existing confirmation and plan-mode gates apply to each
new action, including requests that refer to old results.

## Lease boundary

A single client admits one chat turn. A scoped runner receives a fresh
revocable ticket and a new bridge, never a prior permission or approval.
The key covers chat, provider, model, profile, selected target, working
directory, roots, plan mode and effective autonomy settings. Only saved
chats without private input qualify. A changed policy fingerprint causes a
cold handoff, not a migration. The old ticket expires before bridge teardown.

The database cursor is consumed before use. If another provider intervened,
the old cursor is not evidence that history is current: send the local
handoff. OpenCode always keeps it; AGY can shorten it only after a verified
replay. A worker must match both key and current cursor, have been idle less
than 60 seconds, and support fresh authority. Production CLIs remain
per-turn here. Only the isolated pilots can park a worker.

## Local context budget

The transport's input cap is in UTF-8 bytes, not tokens. Recompute the
history allowance for the selected provider and model at each step.
Local, Claude Haiku and the two named Luna profiles use at most the
64 KiB history profile (12 entries, 800 characters of assistant text);
other models scale with the transport up to 48 entries and 3,200 characters.
These are conservative Aether policies, not advertised model windows.

Charge policy, current request, summary, world, suffix, digest and native
catalog before assembling a larger window. Reserve the current results
(at least 1/16), reply (1/32, or 1/16 for compact profiles) and margin
(1/32). These are history allowances, not provider output guarantees.
Under pressure remove older turns before cutting the world or shortening
tool envelopes. Never offer a clipped original as a quotation. A bare
small prompt without results keeps the legacy fit. No new native
compaction is assumed: keep the last valid local summary on failure.
