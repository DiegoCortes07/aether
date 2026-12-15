# Native session catch-up

Compatible OpenAI and Claude sessions reuse their provider transcript, so Aether does not resend the old conversation on resume. When another model answered while that session was inactive, Aether includes only the bounded intervening chat rows after the cursor's existing assistant reply.

## Safety rules

- The session cursor and its delta are claimed in one database transaction and consumed before provider use. An uncertain provider side effect is never retried automatically.
- A delta is sent only when its ordered `(role, text)` pairs exactly match the suffix of the bounded handoff. A mismatch sends the full bounded handoff instead.
- Current recall and memory facts remain at the front even when there are no intervening messages. The full-history path remains available for new or stale sessions.
- ACP retains the full prompt until a successful replay because it may need to start fresh. This covers AGY and OpenCode: the short prompt is sent only after the replay of `session/load` shows an earlier answer.
- Volatile inputs, attached files, changed project/model/profile/destination/policy scope continue to exclude cursor reuse.

The cursor does not persist prompt text or change the conversation schema. Its `through_turn` row marks the last Aether reply already delivered to that native session; subsequent rows are the catch-up delta.
