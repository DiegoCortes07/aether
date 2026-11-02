# Thread hierarchy

Thread groups observed Claude root turns and child branches under a session heading.
Each child summary shows its role and ID; expand or collapse it with mouse or keyboard.
Branches start open and retain their fold state across updates. Attention jumps open the
relevant branch. Each chat keeps its own model label; children never supply the root model.

## Evidence boundary

| Observed metadata | Display |
|---|---|
| Claude same agent, source and `sessionId`, child `actorId` | Nested under the observed root session; parallel IDs stay separate. |
| Claude child ID but root absent from the visible feed | Separate branch: **Parent not observed**. An exact root arriving later permits nesting. |
| Claude actor label without child ID | **Identity unavailable**; separate event identities avoid inventing sibling ownership. |
| Gentle Shell child session | Its own session ID, **Parent not observed**; never attached using time, model or project. |

`src-tauri/src/transcript.rs` already derives Claude actor IDs from `agentId` or
sub-agent transcript file hints, and roles from sidechain/query-source metadata.
`src-tauri/src/pi_session.rs` marks child files with an actor but supplies no parent link.
No new event fields or source formats are introduced. Different provider cards and sources
are not correlated. Exact parent turns and deeper child-to-child ancestry are unsupported.

The existing capped feed still applies (300 items per card, 60 visible chats); an evicted
root cannot establish visible nesting. Text capture, tool chips and running state retain
their existing behavior. This is an observation view, not a complete invocation trace.

## Checks

Run `node --test ui/thread-tree.test.cjs` for the real app's mocked-DOM/Tauri public-interface
checks: siblings, models, missing parents/IDs, source separation, folding, late roots,
ordinary prompts/tools/text and child completion. This harness is not a browser or WebView;
visual layout and native keyboard behavior still require manual acceptance.

## Model and effort per call

Every agent card in Thread shows the model of its latest call and an `effort` chip next to it.

| Source | Effort shown | Origin |
| --- | --- | --- |
| Gentle Shell (Pi) | the level, e.g. `high` | `thinking_level_change.thinkingLevel` in the session file, applied to the following calls |
| OpenCode | `variant <name>` | `model.variant` of the assistant message; a preset name, not proven reasoning effort |
| Claude Code | `effort high` once a hook reports it, else `not reported` | `effort.level` in hook payloads (see below) |
| Codex (native), Antigravity | `not reported` | no verified source of per-call effort; never inferred from the model name or current config |

The effort belongs to the call: a later call that reports none does not inherit the previous value.

### Claude Code effort and the Columns view

Claude Code documents the effort as `effort.level` in hook payloads that carry a tool-use context
(PreToolUse, PostToolUse, Stop, SubagentStop). The adapter reads exactly that shape and nothing else.
The transcript lines that carry the model have no effort, so the UI applies the latest effort seen on a
hook event **of the same session** to that session's following model calls. A call that reports its own
effort keeps it, and another session never inherits it. Until a hook with an effort arrives, the chip
says `not reported`.

Columns shows the same chips: the latest model and effort of the agent under its column header, and a
caption under each message.
