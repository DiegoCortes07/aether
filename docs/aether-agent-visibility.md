# Hiding and deleting agents

An agent is identified by its `session_id`. The flag lives in the table `hidden_agents`
(`session_id`, `hidden_at`, `deleted`) of `radar_memory.db`, created with `CREATE TABLE IF NOT EXISTS`;
no existing table changes.

## Hide

- `Memory::hide_agent(session_id, now)` flags the agent; `unhide_agent(session_id)` shows it again;
  `hidden_agents()` lists what is hidden ("qué tengo oculto").
- A hidden agent (and its sub-agents) is gone from the desktop list, the terminal Radar/tree and what AETHER
  lists to the model. Nothing is erased: the events stay in the ring, so showing it again restores it.
- One filter serves every view: `EventStore::snapshot()` skips hidden sessions. `Memory::attach_hidden`
  shares the set with the store. The live `agent-event` the desktop receives is filtered the same way.
- The flag survives new events and restarts: a hidden agent that is the live observation of a running
  process stays hidden.
- The terminal runs in another process and never opens `Memory`: it re-reads the flag read-only
  (`read_hidden_ids`, at most once a second, never creating the file).

## Delete

- `Memory::delete_agent(session_id, now)` removes what AETHER stored about that session (its record, its
  tool digests, its verification receipts) and hides it, with `deleted = 1`. Later events of that session
  are not remembered again, even by another process that was already tracking it.
- Internal agents (a terminal AETHER hosts): the caller stops/forgets the terminal (`term_kill`,
  `term_forget`) and then calls `delete_agent` for the data side.
- External agents (observed from transcripts/hooks): `delete_agent` is the whole operation.
- `unhide_agent` on a deleted agent lifts the flag, but the removed data is not recovered.

## Never touched

Another tool's files (transcripts, configuration), any process, the feed cursors, project memory, the
audit log and the AETHER conversation. Delete is not a wipe.

## Desktop commands

`hide_agent`, `unhide_agent`, `delete_agent` and `list_hidden_agents` (`sessionId` argument). The AETHER
party panel has an "Ocultar" button; there is no delete or "show hidden" control in the UI yet.
