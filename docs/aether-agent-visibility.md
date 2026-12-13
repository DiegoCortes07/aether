# Hiding and deleting agents

## Observed subagent work in the terminal

In Aether TUI, open **1 · Subagentes**, select with **↑/↓**, then **Enter**
(or click the row) to open the full subagent sheet. **↑/↓**, **PgUp/PgDn**
and the wheel scroll it; **Esc** returns to the list. The sheet keeps the
existing task, state, commands, files and child summaries, followed by:

- **actividad observada**: the newest 24 tool starts/ends, including reads,
  searches and edits, with observed time and tool-reported outcome;
- **mensajes**: the newest six assistant messages, up to 2,000 characters each.

These are bounded observations, not a complete transcript or proof that an edit
succeeded. Tool output and reasoning are not promoted to assistant messages.
Existing redaction and terminal sanitization apply. Narrow sheets wrap the new
content and use the existing scroll, rather than shrinking it to a summary.

Gentle Shell child sessions and Claude's in-session actors use the same
`AgentEvent` → `agents::observed` → detail path. Codex child sessions use their
observed parent link too. Native Codex shell argument objects may carry the
command in captured text rather than `detail`: only `cmd`/`command` is extracted,
never the raw object. No adapter or capture policy is changed by this view.

**Missing rendering is not missing capture:** an observed assistant message with
no text says `el texto no se capturó`; no message evidence says
`sin mensajes observados`. Likewise, `sin actividad observada` and
`sin archivos observados` do not claim that the worker did nothing. Capture-off,
missing parent/actor links, older events outside the retained window, and provider
fields not emitted by the existing capture cannot be reconstructed by the TUI.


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

## AETHER's own engine sessions

Sessions executed by AETHER's own assistant engine (Claude Code, Codex, AGY, or OpenCode) are excluded automatically rather than stored in `hidden_agents`. They are identified by the `[agent-radar-assistant-inference]` marker and/or Radar's own assistant workspace directories (`assistant/`, `assistant/claude`, `assistant/codex`, `assistant-opencode`) and dropped across live watchers, hooks, backfill, retained transcript stores, `session_rows`, World, `agent_tree`, `session_list`, `agent_status`, and TUI Radar. Real user sessions (including sessions opened directly or launched via `start_agent` / `dispatch_mission`) remain visible.

## Chat tools (AETHER in `aether-tui`)

The user can do everything from the AETHER chat ("oculta el agente X", "ya no quiero ver Y", "borra Z",
"qué tengo oculto"). The tools live in `src-tauri/src/aether/visibility.rs`:

| Tool | Does | Confirmation |
| --- | --- | --- |
| `hide_agent {session}` | Flags the agent hidden. Reversible; nothing is erased. | None; audited as `aether_hide_agent`. |
| `unhide_agent {session}` | Shows it again (only what is in `hidden_agents`). | None; audited as `aether_unhide_agent`. |
| `hidden_agents {}` | Read-only list: session id, when it was flagged, deleted or only hidden. | None. |
| `delete_agent {session}` | Forgets what Radar stored (see Delete) and, for an internal agent, stops it. | Always: the supervised question (`ask_op`), then audited as `aether_delete_agent`. A spoken yes is not enough. |

Naming an agent. The user says it the way they see it, and AETHER checks it against what the event store, the
database and the terminal host actually hold; nothing is guessed:

- a session id (from `agent_tree` or `session_list`);
- a hosted terminal (`t-...` or its id from `terminal_agents`);
- a mission id or its short name (slug).

An unknown name is refused in Spanish with what to call next. A terminal that has no observed session yet cannot be
hidden (there is no flag to set); it can still be stopped with `stop_agent` or removed with `delete_agent`.
Hide and delete accept `session`, `target` or `mission` as the argument name.

The delete question names the agent, says it will forget its stored rows, tool digests and verification receipts
(not recoverable), and states that it does NOT delete other tools' files (transcripts, configuration) nor touch
processes Radar did not start.

### Internal and external delete

- **Internal** (a terminal AETHER/Radar hosts, found by its `t-` ref, its id, or the session it is linked to): after the
  yes, a running terminal is stopped (`Terminals::kill`, the same stop as `stop_agent`; one that already exited is not
  killed again), then `Memory::delete_agent` forgets the data side. The `Terminals` seam has no `forget`, so the
  stopped terminal stays listed as exited until the user forgets it with `/forget <agente>` or `d` in the radar. If the stop fails, nothing is deleted.
- **External** (observed from another tool's transcripts or hooks): only `Memory::delete_agent`. No kill, no file.

### What stays out of every view

`agent_tree` and the World AETHER reads come from `EventStore::snapshot()`, which skips hidden sessions, so a hidden
agent disappears from them at once and is only visible through `hidden_agents`. The other readers are filtered too,
at the lowest layer that holds the rows:

- `Memory::agent_digest_status`, `agent_digest_last_failure` and `verify_receipts` (behind `agent_status`,
  `last_failure` and `verification_status`) leave out rows of hidden or deleted sessions
  whenever the read names no session id. Nothing is erased: the rows stay and come back with `unhide_agent`.
  `verify_receipt_last_for_project` (the verify gate's fact about a project) is not filtered.
- `session_list` (the Pi store and the native/OpenCode lists) never lists a hidden session id.

Final behavior: **lists never include hidden agents; a read that names the exact session id is allowed and the answer
is marked `hidden: true`** (`session_read` also adds a `hiddenNote` in Spanish saying the agent is hidden and
`unhide_agent` shows it again). This is how "qué le pasó al agente que oculté" still works, while no overview shows it.

An internal agent's terminal that `delete_agent` stopped stays listed as exited until the user forgets it with `/forget <agente>` or `d` in the radar (`Terminals` seam has no automatic `forget`).

The terminal chat shares the observer mirror's hidden set with its `Memory`
(`memory.attach_hidden(&store.hidden())`), so hiding from the terminal chat takes effect without waiting for the
once-a-second re-read of the database flag.

## Terminal controls (`aether-tui`)

In `aether-tui`, visibility is controlled via `/hide <agente>`, `/unhide <agente>`, `/hidden`, `d` / `D` in the radar, or by asking AETHER in chat (which invokes `hide_agent`, `unhide_agent`, `delete_agent`, or `hidden_agents`). *(Historical note: the former desktop window UI `ui/app.js` and its Tauri commands were removed in `odd/tasks/eliminar-ui-escritorio.md`.)*

## Which worktree an agent works in (U3)

When AETHER is asked about an agent it binds the question to that agent's worktree before reading code: the agent's
events (`project`), the terminals and console runs linked to its session (`cwd`) and a mission's worktree are crossed with
the recognized folders (see `docs/aether-context-evidence.md`, "Agent destination and thread continuity"). Two worktrees
of one repository are different destinations. If those references disagree, several agents match, or the agent has no
recognized folder, AETHER lists the verified options and asks; it reads nothing meanwhile. A follow-up keeps the same
agent and worktree even if the radar selection changes, unless the user names another one. Nothing here hides, shows or
touches an agent.
