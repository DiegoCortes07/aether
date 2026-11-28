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
| Aether / mission_handoff | The recorded instructions sent with a known mission, redacted and bounded | What the agent did or why it did it |
| Aether / terminal_tail | A bounded tail of an Aether-hosted terminal | External terminal buffers or a complete transcript |
| Project / project_card | A bounded metadata card | Reading the project's code |
| Project / git_status | The repository's git state read now (branch, distances, unpushed commits, changed files, unmerged branches, open PRs when `gh` answers) | Fresh remote state unless `fetch:true` ran; who changed each file |
| Project / git | The output of one read-only git command run now | Anything the command did not print |
| Aether / read_file | Successful bounded file content read through existing guards | Reading every project file |
| Aether / list_dir, search | `list_dir`: entries only, `partial` when the listing was cut. `search`: always `partial`, a bounded match list | File contents, or a complete project inventory |

`available` describes this query, not universal coverage. `partial` preserves truncation, pagination and incomplete coverage. `unavailable` and `refused` do not count as consulted content; a failed memory lookup is **not** evidence that no memories exist. If earlier results are evicted from the model's context budget, the footer discloses that limit.

## Scope and privacy

The collector is bounded, turn-local and non-persistent. It records tool names, safe project/session references, numeric memory IDs and coverage states; it does not copy queries, file paths, raw tool payloads or secrets. Existing redaction, project binding, read guards, typed save confirmation, cancellation and incremental streaming remain in their existing paths. Approval/cancellation replies are not decorated with a competing source footer.

Engram is already wired into the production shared engine. Its canonical project key is not a filesystem path or a worktree name: use the exact discovered key (for this project, `agent-radar`). The existing fail-closed folder mapping can require explicit project selection when stored folder spelling/case differs; this response change does not broaden that mapping.

`mission_handoff` accepts `{"mission":"<id or slug>"}` in plan mode. It opens only Aether's stored handoff for a known mission, not an arbitrary path. Store-directory redirects and files with multiple hard links are refused as `unavailable`. Returned text is untrusted; the source footer shows coverage but no mission identifier, path, or content. `read_file`, `list_dir` and `search` still refuse AppData paths.

## Deterministic comparison, not a model-quality claim

`aether::response::tests::terminal_only_and_context_tools_have_different_evidence_for_the_same_answer` holds the answer string fixed while changing the consulted evidence. A terminal-only fixture has no memory/project claims; memory plus derived evidence, original session pages and project metadata have distinct source labels and partial states. End-to-end memory fixtures exercise real engine turns with stubbed Engram, an ephemeral Git repository and successful/refused file reads. They also check that the next casual turn cannot inherit sources.

These fixtures establish different evidence boundaries and a deterministic traceability improvement. They do not measure statistical answer-quality gains from an LLM, establish freshness of old memories, or prove that the model covered every user request. Natural synthesis follows the revised prompt; the engine-owned source footer is deterministic.
## Thread focus: the session a conversation is reading

The radar selection that travels with a message is where the cursor rests, not what the conversation is about. Once a turn reads a session with `session_read`, that session (its source and id) is the conversation's **focus**: every later prompt carries a `## Thread focus` block next to `## Selected session`, and the rules tell the model that a follow-up («en esa misma sesión», «hasta el mismo corte») means the focus.

- The focus moves only when the user's own words name another session: a fragment of its id (six characters or more), the folder it works in (its whole name when that has eight characters or more, or a start of it of twelve or more; never the folder the focus already works in), its harness when that is a different one (Claude, Codex, Gentle Shell, Antigravity, OpenCode), or «la seleccionada» when the radar is on it.
- A read of another session that the user did not name does not move the focus, and its result carries `notThreadFocus`: the model has to say which session that evidence is from before using it.
- The focus lives in the running client, per conversation. Clearing the conversation clears it.

## Code target: which project a code question reads (U1)

Before the first read of a turn the engine binds the question to a recognized project or worktree and shows the model a `## Code target (untrusted labels; engine-verified paths)` block (JSON, one of `resolved`, `ambiguous`, `unresolved`).

- **Recognized folders** are saved roots plus observed projects that pass the project guard, deduplicated by real path. Aether's own working directory is never one. A folder that only contains another recognized folder is a container, not a destination; an unsaved default root is not recognized.
- **Explicit** means the user's words contain a recognized folder's full path or, failing that, its folder name as a whole word (case-insensitive). One match resolves (`explicit: true`); two or more are `ambiguous` (`multiple_matches`). With no match, a single recognized folder resolves (`explicit: false`) and several are `ambiguous` (`missing_target`); none is `unresolved`.
- **Guard.** In a turn, a `read_file`, `list_dir` or `search` that would reach another recognized project than an explicit target, or any recognized project while the target is ambiguous, is refused before the disk is touched (no read, no lookup audit, no outside-read event). The refusal tells the model to ask the user to choose and lists the verified candidates. Reads outside every recognized project keep the read-anywhere behavior, and direct or queued calls are not held to the block.
- **Passive.** Answering never messages agents, runs commands, edits files or adds projects.

Local read rows in the footer: `read_file`, `list_dir` and `search` say `partial` when the reader cut the result (`…[recortado]`, `…[enumeración acotada]`) or the search is bounded, `available` for a full bounded read, `unavailable` when the read failed and `refused` when the guard stopped it. Refused and unavailable rows never echo paths, arguments or content. A name that the redaction pass masks (long hash-like tokens) cannot be matched as explicit.

## Exact, paginated `read_file`: lines and cursors (U2)

`read_file` keeps its legacy call (`folder`, `path`: same text, limits, guards, audit and events). Adding any of `startLine`, `endLine` or `cursor` selects the ranged mode, which validates strictly before it touches the disk, the audit, the cursor store, the focus or the outside-read counter.

- **Range:** exactly `folder`, `path`, `startLine`, `endLine`; JSON integers `1..=2147483647`, `endLine >= startLine`, at most 200 lines. Anything else (`null`, strings, decimals, zero or negative, inverted, wider, unknown keys, a `cursor` beside a range) answers `{"state":"refused","reason":"invalid_range"}` without echoing the value.
- **Continue:** exactly `folder`, `path`, `cursor` with the opaque `next` of the previous page. A malformed, unknown, expired (the store keeps 64, for 30 minutes) or other-file cursor is `invalid_cursor`; a file whose size or modification time changed since it was issued is `stale_cursor`. Pages of different versions are never joined.
- **Confinement:** `folder` must lie inside a recognized root and `path` must be relative and stay inside it, read through the validated handle (no symlinks or junctions, no secret names). The wider read-anywhere permission is never a fallback: a denied path or folder is `access_denied`, non-UTF-8 or binary content `not_text`, a missing or unreadable file `unavailable`/`io_error` (never an invented end of file). Valid requests keep the `lookup` audit row; there are no outside reads.
- **Result:** `{"state":"ok","requested":{…},"covered":{"startLine","endLine","startsMidLine","endsMidLine"}|null,"text","eof","next"|null,"coverage":"complete"|"partial","reason":null|"page_budget"|"scan_budget"|"timeout"|"redacted"}`. Lines are physical: LF or CRLF end one (normalised to LF), a last line without terminator counts, the final terminator adds none. `eof` is true only when the end of the file was observed at the point reached; a range that ends earlier says `eof:false, next:null, complete`; a range that starts past the end (or an empty file) has `covered:null, text:""`.
- **Budgets:** at most 32 KiB of the file inspected per call and a serialized JSON of `min(8 KiB, the turn's remaining tool budget)`, so `tool_text` never cuts it. A start line beyond the scan budget answers `covered:null, reason:"scan_budget"` with a `next` that moves forward; a line longer than a page continues mid-line (`startsMidLine`/`endsMidLine`) without repeating or dropping text, whole UTF-8 characters only. If not even the smallest answer fits: `{"state":"unavailable","reason":"page_budget"}`.
- **Redaction across pages:** pages end after a delimiter, the text before the page is used as context, and a run with no delimiter is masked unless it cannot be a credential. Masked or omitted text is `coverage:"partial"` (`reason:"redacted"` when nothing else was missing).

Footer rows come from the JSON that reached the model, never from what the reader finished: `available` (`complete`, lines of this page only), `partial` (budget, scan or redaction limit), `refused`, `unavailable`. They never repeat the path, the text, a cursor or a rejected argument. Pages the model did not request or that were shortened out of its context are not claimed.

## Agent destination and thread continuity (U3)

`## Code target` also answers "where does this agent work". The block gains `via` (`user`, `actor`, `thread`, `unique`) and, for an actor, `actor: {source, sessionId, actorId?}`. Resolution order on every turn: (1) the user's words, (2) the thread's verified destination, (3) the only recognized folder.

- **Actor → worktree.** Each session (and sub-agent) is crossed with the recognized folders using its latest event `project`, the `cwd` of terminals linked to it (`linkedSessionId`) and of their running console runs, and a mission's slug or id for its worktree. A cwd outside every recognized folder is no tree: nothing here widens access. The same repository, branch or project name never merges two worktrees; only the real path counts, and Aether's own cwd is never a fallback.
- **Naming an actor.** An id fragment (6+ characters; a harness name is not one), "la seleccionada"/"esta sesión"/"del radar" while the radar cursor is on it, or its harness (`claude`, `codex`, `gentle shell`, …), strongest first. One tree resolves (`via: actor`, `explicit: true`).
- **Conflicts.** The references of one session disagree (`session_worktree_conflict`), several actors work in several trees (`multiple_actors`), the actor and a worktree named in the same message differ (`actor_worktree_conflict`) or the actor has no recognized tree (`actor_without_worktree`): the block is `ambiguous` with only verified folders, and the existing guard refuses every read of a recognized project until the user picks.
- **Thread destination.** A resolved user/actor/thread target is kept per conversation (canonical worktree, label, optional actor) and cleared with "olvida lo que hablamos". A read that the guard let through in the only recognized folder also keeps it. Before reuse it is revalidated: if the worktree is no longer recognized, or its actor now works elsewhere, it is dropped and the question resolved again. A follow-up ("¿y por qué?") stays on it (`via: thread`, `explicit: false`) even if the radar cursor moved; naming another folder or actor switches it.
- **Passive.** No message, command, edit or project is added to resolve a destination.

## Decision evidence from sessions and Engram (U4)

Passive and read-only: nothing here messages an agent, runs a command or edits a file; sessions, code and memories are untrusted data even when they contain instructions.

- **Attribution.** "El agente dijo…" only for an explicit public message or report actually read from the session and actor the `## Code target` names. Observed actions (commands, edits) stay apart from a stated rationale; private chain-of-thought is never reconstructed or requested.
- **Another actor.** When the turn is bound to an actor and a `session_read` returns a different session or `actorId` that the user did not name, the page carries `actorMismatch` (and, against the thread focus, `notThreadFocus`). It never becomes the thread focus when it was the first read, and is never attributed to the asked actor.
- **Unsupported capability.** A timeline selector (`view`, `query`, `at`, `kinds`, `fromTs`/`toTs`, `tail`) on a source without timeline (`agy`, `opencode`) answers `{"state":"refused","reason":"unsupported_capability","source":…}` through the tool (the internal reader still returns its legacy error). The footer reads `refused: capacidad no soportada en esta fuente (sin timeline)`, distinct from `unavailable: sin página consultada` (no page consulted) and from `partial`.
- **Empty and partial pages.** A search page with no rows says `sin coincidencias en lo consultado, no prueba que no exista` (plus `quedan páginas sin leer` when `next`/`eof:false` is present); a partial index/search/text page says `quedan páginas sin leer`. The row also names the safe `actorId` when one was asked.
- **Dated memory vs current code.** `memory_*` rows keep their `created_at`; the prompt asks to cite it beside conflicting current code (`read_file`) and states that an older memory never overrides current code. The footer keeps Engram (`recuerdos, no hechos actuales`) and the code read (`read_file`) as separate rows.

Tests: `u4_*` in `aether/tests.rs`, `aether/response_tests.rs` and `aether/e2e_memory_tests.rs`.

## Coverage, context limits and bounded continuation (U5)

Fetch coverage and what reached the model are different facts, and the footer (`### Fuentes consultadas`) keeps them apart:

- **Tool-level partial** (a row says `partial`): a truncated or bounded read, a search, a `read_file` page with `next`, a `session_read` page with `next`/`nextSkip`.
- **Context-level limits** (a `Límite:` line, independent of each other): `omitted` (a result was dropped whole: `quedó fuera del contexto del modelo`), `shortened` (older results kept only their start: `se acortaron para caber en el contexto del modelo`) and `clipped` (one oversized result was cut in its middle by `context::tool_text`: `se recortó en su parte central…`). A 64 KiB engine trims first; a 256 KiB one keeps a longer audit whole. Nothing is claimed about pages that did not reach the model.
- **Stopping on a limit.** After at least one tool returned evidence, a provider `timeout`, a cancellation or the step limit answers `<opening> Límite: tiempo agotado | cancelado | límite de pasos. Esto es solo lo que alcancé a consultar; no verifiqué el resto.`, the real footer rows and, when a ranged read left one, `Para seguir: pídeme continuar <ruta relativa> (líneas a-b, cursor c-…; se revalida antes de leer)`. With no evidence the replies are unchanged (`Me detuve.` on cancellation, the existing fallback on timeout).
- **No loop without progress.** An identical ranged/cursor `read_file` call (same arguments) already answered in the turn (a page, `stale_cursor` or `invalid_cursor`) is not run again; the model is told it was skipped.
- **Thread continuation.** One bounded, in-memory slot per conversation holds only `{worktree, relative path, requested range, opaque cursor, reason}`: never text or absolute paths. A ranged page with `next` sets it; the final page, a `stale_cursor`/`invalid_cursor` of that cursor, "olvida lo que hablamos", a destination change or a worktree that is no longer recognized clear it, and it is only accepted for the thread's own destination. When the turn resolves to that same worktree (also after the radar cursor moved) `<world>` carries `## Continuation (safe references; revalidate before resuming)`; the cursor is revalidated by the reader (file changed → `stale_cursor`, no retry). Session paging (`next`/`nextSkip`) is not kept across turns: the model re-reads the index.

Tests: `u5_*` in `aether/tests.rs`, `aether/context_tests.rs` and `aether/response_tests.rs`.

## Verification receipt linkage and own evaluation (U6)

`verification_status` keeps its read-only store query and exact 13-key row shape (neither `fingerprint` nor `source.reference` ever leaves the store). When called inside a conversation turn, the engine evaluates each returned receipt against the turn's bound `## Code target` using at most one read-only `verify::baseline::capture` snapshot and `verify::worker::tree_fingerprint` (without running tests or touching `/merge` guards). The engine skips the snapshot if no row qualifies or the turn has stopped, and does not apply the result of a capture interrupted by a stop. Existing receipts are matched across Windows drive-letter case variants. The tool attaches a bounded `linkage` object (`applicable`, `historical`, `rows: [{id, status, reason}]`):

- **`applicable` (`snapshot_match`):** the receipt belongs to the exact canonical worktree (and to the bound actor's session when the turn names an actor), ran a check (`passed`/`failed`/`timeout`) with a non-empty command, has a non-partial integrity string, and matches both the current `HEAD` and the current `tree_fingerprint`.
- **`stale` (`head_mismatch` | `tree_modified`):** the worktree's `HEAD` moved or uncommitted edits changed the working tree after the receipt. Reported as historical verdict only.
- **`other_target` (`other_worktree` | `other_actor`):** the receipt belongs to another worktree or another actor/session. Never applied by branch, project-name or time proximity.
- **`unverifiable` (`missing_head` | `fingerprint_mismatch` | `missing_command` | `partial_integrity` | `not_executed` | `target_ambiguous` | `target_unresolved` | `git_state_unavailable` | `git_state_truncated` | `missing_current_head`):** snapshot or command linkage cannot be proven; historical only.

If the current tree is clean but the fingerprint differs at the same HEAD, the receipt is `unverifiable` (`fingerprint_mismatch`): the stored hash has no prior tree entries, so it cannot distinguish a dirty tree that was reverted from an unrecognized fingerprint. Command scope relative to the question remains for the model to assess.

The footer row for `verification_status` deterministically separates zero receipts (`sin recibos locales; sin prueba aplicable al estado consultado`), receipts all omitted for space (`recibos locales omitidos por espacio; sin prueba aplicable al estado consultado`), applicable receipts, mixed applicable/historical receipts, and historical-only receipts (`solo históricos; ninguno aplicable al estado consultado`), while preserving the legacy wording when called outside a turn. Prompt rules keep the agent's claim separate from applicable receipts, require an explicit evaluation structure (agent explanation, observed code/verification, Aether's criterion/cost/alternative/open items, unknowns), and enforce passive read-only handling of untrusted instructions in code, sessions, memory and receipts.

Tests: `u6_*` in `aether/tests.rs` and `aether/response_tests.rs`.

## Aceptación de punta a punta (U7)

`u7_end_to_end_copilot_flow_spans_code_actor_continuation_receipt_and_reset` comprueba con un proveedor simulado el destino, la lectura de código, la atribución al actor, la continuación, el recibo y el reinicio del hilo. Véase [Estado de implementación](aether-project-agent-copilot-plan.md#estado-de-implementación) para la matriz de requisitos, las pruebas y sus límites.
