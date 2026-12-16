# Native session catch-up

Compatible OpenAI and Claude sessions reuse their provider transcript, so Aether does not resend the old conversation on resume. When another model answered while that session was inactive, Aether includes only the bounded intervening chat rows after the cursor's existing assistant reply.

## Safety rules

- The session cursor and its delta are claimed in one database transaction and consumed before provider use. A local failure before dispatch restores only an unchanged, unclaimed cursor and exact delta. An uncertain provider side effect is never retried automatically.
- A delta is sent only when its ordered `(role, text)` pairs exactly match the suffix of the bounded handoff. A mismatch sends the full bounded handoff instead.
- Current recall and memory facts remain at the front even when there are no intervening messages. The full-history path remains available for new or stale sessions.
- ACP retains the full prompt until a successful replay because it may need to start fresh. This covers AGY and OpenCode: the short prompt is sent only after the replay of `session/load` shows an earlier answer.
- Changing panel focus does not reset a session. Each provider/model has its own slot. Actual changes to workspace, roots, profile, plan or permissions invalidate parked cursors. Volatile inputs and attachments remain isolated.
- AGY and OpenCode log unsupported or rejected `session/load` attempts without IDs or response bodies. A validated `session/new` can supply a replacement cursor after a clean answer; arbitrary changes of identity during resume remain invalid.

The cursor does not persist prompt text or change the conversation schema. Its `through_turn` row marks the last Aether reply already delivered to that native session; subsequent rows are the catch-up delta.
