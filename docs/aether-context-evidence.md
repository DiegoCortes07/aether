# Readable answers with traceable context

Aether separates brief tool-progress notes from a final synthesis. The shared engine now appends **Fuentes consultadas (este turno)** from actual tool execution, not from the model claiming that it read something. Small relevant Markdown headings are allowed in the final answer; casual no-tool replies stay unchanged.

## Reading the sources

| Source | What it supports | What it does not prove |
|---|---|---|
| Aether / World | Supplied bounded observations of agents and sessions | Complete lifetime history or unseen activity |
| Engram / memory_search, memory_context | Explicit-project recollections; search rows carry observation IDs | Current facts or complete search coverage |
| Engram / memory_observation | A retrieved full observation, identified by its returned ID | That its recollection is still true |
| Engram / memory_projects, memory_status | Project discovery or connection status | That memories were actually read |
| Aether / agent_status, last_failure | Locally retained derived evidence | Original transcript inspection or a live terminal |
| Aether / session_read | The original retained page actually returned, with its source/session reference | Unread pages or a live terminal buffer |
| Aether / terminal_tail | A bounded tail of an Aether-hosted terminal | External terminal buffers or a complete transcript |
| Project / project_card | A bounded metadata card | Reading the project's code |
| Project / git_status | The repository's git state read now (branch, distances, unpushed commits, changed files, unmerged branches, open PRs when `gh` answers) | Fresh remote state unless `fetch:true` ran; who changed each file |
| Project / git | The output of one read-only git command run now | Anything the command did not print |
| Aether / read_file | Successful bounded file content read through existing guards | Reading every project file |

`available` describes this query, not universal coverage. `partial` preserves truncation, pagination and incomplete coverage. `unavailable` and `refused` do not count as consulted content; a failed memory lookup is **not** evidence that no memories exist. If earlier results are evicted from the model's context budget, the footer discloses that limit.

## Scope and privacy

The collector is bounded, turn-local and non-persistent. It records tool names, safe project/session references, numeric memory IDs and coverage states; it does not copy queries, file paths, raw tool payloads or secrets. Existing redaction, project binding, read guards, typed save confirmation, cancellation and incremental streaming remain in their existing paths. Approval/cancellation replies are not decorated with a competing source footer.

Engram is already wired into the production shared engine. Its canonical project key is not a filesystem path or a worktree name: use the exact discovered key (for this project, `agent-radar`). The existing fail-closed folder mapping can require explicit project selection when stored folder spelling/case differs; this response change does not broaden that mapping.

## Deterministic comparison, not a model-quality claim

`aether::response::tests::terminal_only_and_context_tools_have_different_evidence_for_the_same_answer` holds the answer string fixed while changing the consulted evidence. A terminal-only fixture has no memory/project claims; memory plus derived evidence, original session pages and project metadata have distinct source labels and partial states. End-to-end memory fixtures exercise real engine turns with stubbed Engram, an ephemeral Git repository and successful/refused file reads. They also check that the next casual turn cannot inherit sources.

These fixtures establish different evidence boundaries and a deterministic traceability improvement. They do not measure statistical answer-quality gains from an LLM, establish freshness of old memories, or prove that the model covered every user request. Natural synthesis follows the revised prompt; the engine-owned source footer is deterministic.
## Thread focus: the session a conversation is reading

The radar selection that travels with a message is where the cursor rests, not what the conversation is about. Once a turn reads a session with `session_read`, that session (its source and id) is the conversation's **focus**: every later prompt carries a `## Thread focus` block next to `## Selected session`, and the rules tell the model that a follow-up («en esa misma sesión», «hasta el mismo corte») means the focus.

- The focus moves only when the user's own words name another session: a fragment of its id (six characters or more), the folder it works in (its whole name when that has eight characters or more, or a start of it of twelve or more; never the folder the focus already works in), its harness when that is a different one (Claude, Codex, Gentle Shell, Antigravity, OpenCode), or «la seleccionada» when the radar is on it.
- A read of another session that the user did not name does not move the focus, and its result carries `notThreadFocus`: the model has to say which session that evidence is from before using it.
- The focus lives in the running client, per conversation. Clearing the conversation clears it.
