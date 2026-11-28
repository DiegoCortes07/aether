# AETHER retained-source tools

AETHER can request the verified retained readers on demand; it does not load every conversation into every prompt. Tool results remain untrusted data and are not persisted as raw transcript pages in chat turns, Memory or audit events.

## Tool calls

Existing Pi callers are unchanged:

```json
{"tool":"session_list","args":{"skip":0,"limit":20}}
{"tool":"session_read","args":{"sessionId":"pi-id","cursor":null,"pageChars":4000}}
```

Missing/null `source` or explicit `"pi"` uses the existing Pi reader, cursor, `skip` and `nextSkip` contract. Gentle Shell/Pi is a **source format**, not a model provider: a Claude or Codex model running inside Pi still uses `pi`. `"gentle-shell"` (the source label World shows for those sessions) is a transparent alias of `"pi"` in `session_list`, `session_read`, `agent_status` and `last_failure`; it never reaches the native `codex` or `claude` store.

To see what a running Pi session is doing now, read its tail instead of the first page:

```json
{"tool":"session_read","args":{"source":"pi","sessionId":"pi-id","tail":true,"pageChars":4000}}
```

A tail page holds the last `pageChars` of the sanitized stream, starting at a record boundary unless the final record alone is longer than the page. It has `eof: true`, no `next`, and `skippedChars` counting the earlier text. `tail` takes no `cursor`; forward pages keep their cursor contract and never carry `skippedChars`. A first page (`offset 0`, `eof: false`) is the start of the session, not evidence that nothing is happening now.

For native sources use `claude`, `codex`, `agy` or `opencode`:

```json
{"tool":"session_list","args":{"source":"claude","cursor":null,"limit":20}}
{"tool":"session_read","args":{"source":"claude","sessionId":"native-id","actorId":null,"cursor":null,"pageChars":4000}}
{"tool":"source_coverage","args":{}}
```

- Native lists return `next`; pass that value unchanged as `cursor`. They do not use `skip` (except zero). Read pages also return `next`/`eof`; never construct a cursor or carry it across sources/sessions/actors.
- Claude subagents use the same session ID as their parent and a separate `actorId`. The other native readers reject actor selectors. Resolve native IDs through the source list; event ID prefixes are not native IDs.
- No arbitrary filesystem paths, query URLs, HTTP methods or commands are accepted by these tools. Unknown sources or native argument fields fail rather than falling back to another source.
- List limits and text page sizes shrink to the existing `tool_results` byte budget. JSON is serialized whole, never truncated or redacted after serialization. At most six model steps with three calls per step apply; unread pages are not evidence.
- Missing/limited/error data is **sin datos**, not zero lifetime activity. Source availability is checked by the list/read result, not by the presence of a backend.

## Auditing a long session: index, search, time window

Paging a long session from its start does not reach the work: a Claude Code transcript opens with harness records (in one audited session, 1064 of 2710 records). For Claude Code, Codex and Pi/Gentle Shell sessions `session_read` also reads the session as a timeline of numbered entries (what the user asked, what the agent said, its commands, its edits and what each tool answered). Harness records, command echoes, reminders and reasoning are not entries.

```json
{"tool":"session_read","args":{"source":"claude","sessionId":"native-id","view":"index"}}
{"tool":"session_read","args":{"source":"claude","sessionId":"native-id","view":"index","kinds":["commit","worktree","git"],"toTs":"2026-11-24T01:14:50-03:00"}}
{"tool":"session_read","args":{"source":"claude","sessionId":"native-id","query":"cargo test"}}
{"tool":"session_read","args":{"source":"claude","sessionId":"native-id","view":"text","at":195,"pageChars":6000}}
{"tool":"session_read","args":{"source":"claude","sessionId":"native-id","tail":true}}
```

| Argument | What it does |
| --- | --- |
| `view: "index"` | Only the milestones, one row each: `#entry time kind text`. Kinds: `prompt`, `report` (the agent's closing words of a turn), `edit`, `commit`, `worktree`, `git` (merge, push, rebase, new branch), `test`, `build`, `result` (the line a test or build printed), `fail`, `agent` (a subagent started), `notice`. A run of edits with no other milestone between them is one row |
| `kinds` | Keeps only those kinds in the index |
| `fromTs`, `toTs` | A time window, inclusive. ISO-8601 with `Z` or an explicit offset (`2026-11-24T01:14:50-03:00`), or epoch milliseconds. A time with no offset is refused: its zone is never guessed |
| `query` | The entries whose text or tool output holds every word (case-insensitive); each row shows where it matched |
| `view: "text"` | The entries themselves from `at` on. The entry `at` names is shown whole, up to the page; the others keep the first 1200 characters of a long body |
| `at` | The entry number a row starts with. Also how every view continues: pass the returned `next` |
| `atChar` | With `view: "text"` and `at`: where to go on inside an entry longer than the page. A text page that could not finish the entry `at` names returns `next` (the same entry) and `nextChar`; pass it back as `atChar` |
| `tail: true` | The end of the session as text. With `source: "pi"` and no `view`, the raw tail above still answers |

- An argument that would have no effect is refused with the reason, never ignored: a search is `query` alone (with `fromTs`/`toTs` and `at`), `kinds` goes only with the index, `tail` only with the text, an empty `query` and an unknown argument are errors.
- Times in rows are UTC. Each answer carries `entries` (how many the session has) and, with a window, `window`.
- The first page of an index or a search carries `session.workingDirectories`: the folders the session ran commands, edited files and committed in, with the branch when a command named it (`git worktree add -b`, `git checkout -b`) and `createdByThisSession` for a worktree it made. A session records the folder it was opened in; an agent that makes a worktree and works there only shows it in its commands. `session.note` says so when work happened elsewhere.
- A `result` or `fail` row quotes the line the command printed. It is not a verdict: a suite behind a pipe exits 0 whatever it printed.
- A command is classified by what ran, not by text inside a heredoc or inside another command's arguments. Edits of temporary files are in the text and the search but are not milestones.
- Antigravity and OpenCode records carry no typed tool calls: those sources refuse these arguments and keep their cursor paging. The plain `cursor` paging of every source is unchanged, and `cursor` cannot be combined with these arguments.
- The parsed timeline of the last session read is reused while its file does not change, so the next page or a search after the index does not parse the transcript again.

## Verification

Parent canned-provider tests observed RED (four new source-tool cases failed) then GREEN, preserving the legacy Pi calls and existing safety tests. The complete suite passed: 520 Rust tests (two live canaries ignored), 301 UI tests (12 skipped), and release build.

Independent verification used the public production path `Assistant::complete → Aether::say → default source store → next canned-provider prompt`: four cases passed, including all sources, child selection, exact rejection messages, four-page Unicode/fence reconstruction, owned OpenCode shim GET arguments, unchanged fixture bytes and absence of raw tool pages in persisted turns/audit/emitted events. No model, private transcript or network request was used.

The historically verified harness at `src-tauri/tests/verification/aether_bridge_independent.rs` had SHA256 `a003353ab1c6b4c5ede087bb5d7c53f8dbd09fa7da2ea4ca8e98c6bab80fda9b`. The current compatibility revision adds `ProviderReply.usage: None` and has SHA256 `f5a346c026ec642690293a2dbf09ac5208056d887c572535d7f10a5b2295e36b`; the historical execution evidence above does not certify this revision. Its standalone check reached linking but failed with `LNK1181` (missing `windows.0.53.0.lib` in the supplied native library search paths), so no current bridge tests executed. Current Cargo test targets compile separately. The fixture is deliberately standalone, not an automatic Cargo integration test: it changes its own isolated process environment and requires `BRIDGE_SCRATCH` with an owned `tmp` directory and `workspace/src-tauri/src/aether.rs` marker file. Compile it with `rustc --edition=2021 --test`, `-L dependency=<project>/src-tauri/target/debug/deps` and `--extern agent_radar_lib=<same directory>/libagent_radar_lib.rlib`; execute with `--test-threads=1`. Use a fresh scratch folder and a built matching library. Do not copy only part of the dependency tree, point it at a real home, or invoke real providers.

## Coverage is not omniscience

`agent_status` and `last_failure` accept optional `sinceHoursAgo` and `untilHoursAgo` integer bounds, capped at 720 hours. The older bound is inclusive and the newer bound exclusive; for yesterday use 48 and 24 respectively. These bounds narrow retained derived evidence, not transcript coverage.

The additive `digestCoverage` field on `source_coverage` and `agent_status` describes **last-known observed streams**, separately from the unchanged capability fields. Settings uses the read-only `digest_coverage` command to show Claude Code, Codex, Pi/Gentle Shell, OpenCode and Antigravity. Opening Settings reads the existing worker snapshot only: no transcript reads, model calls or new background polling.

Each source reports `status` and `observedStreams`. Status is the most restrictive observed verdict: `unavailable`, `stalled`, `limited`, `partial`, then `complete`. No observed stream (including startup, missing worker or an unreadable snapshot) gives `status: null` / “Sin datos”, never an invented successful run. The count is observed streams, **not failures**. The map does not guarantee freshness or include every skipped/unlisted session; even `complete` applies only to the streams represented. `agent_status` scopes this coverage to its source/session/actor filters and accepts `claude`, `codex`, `pi`, `opencode` and `agy`; insufficient context budget yields an explicit unavailable coverage marker. IDs and raw reader-error messages never enter the coverage summary.

`source_coverage` reports **capabilities, not live evidence**. It does not inspect private sources or claim the observer is active. Pi/Claude/Codex/Antigravity files are bounded to 16 MiB; OpenCode CLI responses to 2 MiB/five seconds and 8,192 message pages. See `gentle-transcripts.md`, `native-transcripts.md` and `opencode-transcripts.md` for filtering, scan and cursor limits. Signatures, images and known sensitive outputs may be omitted; best-effort filtering cannot guarantee detection of every secret.

Hilo and World describe the captured observation window, not all retained history. Pi child observer activation/nesting is still unverified with a new live child. Retained source files remain queryable where they exist even when no new events have arrived.

Only AETHER-hosted target references are controllable under the existing Rust/I1 policy. External terminal buffers are not attached by these tools; retained command results are not a live terminal. OpenCode advertises provider-owned read-only shell/snapshot APIs, but they are not integrated or live-tested here. Other agents' ordinary consoles cannot be safely attached without ownership. No terminal write/kill, confirmation, autonomy or auditing rule changes.

Git status/diff can expose project changes, but cannot attribute a concurrent edit to an agent merely by timestamp. This workspace itself contains independent user UI/research changes; the reader does not label them as agent-authored. No common git watcher is added, and it is not substituted for source evidence.

## What World carries about sessions

World's "Agents and sessions" section is a **session tree**, rebuilt every turn from the captured events (so, like the rest of World, only the observation window). Top-level sessions come first, live ones before ended/older ones; subagents are nested under their caller: Gentle Shell/Pi children through `parent_session_id`, Claude subagents through `actor`/`actorId` inside the parent session. A live session shows agent/source, project, model, state, started/last activity and, redacted and bounded: its last user prompt, the current tool with its detail, the subagents it launched (`Task`/`Agent` and `subagent_run` tool starts with their description) and its last few activity lines (tools and short assistant snippets). Ended or older sessions are one compact line each.

The tree has its own character budget inside World's. When it does not fit, detail shrinks first (fewer activity lines, shorter prompts, then one line per session); only then are sessions dropped, and the cut is always announced as `(+N more sessions not shown …)`. Everything in it is untrusted data inside `<world>`. A session with nothing captured is "sin datos", not idle.

AETHER answers from World first and uses `session_list`/`session_read` (`tail: true` for current activity) for more. Those two tools are **not** gated by the "Investigar por su cuenta" switch; the switch only gates local search and terminal tails.

## Timeline capability and actor attribution (U4)

Only Pi/Gentle Shell, Claude and Codex answer `view` (`index`/`text`), `query`, `at`, `kinds`, `fromTs`/`toTs` and `tail` as a timeline. Antigravity and OpenCode page their retained text with `cursor` only: asking them for a timeline selector returns `{"state":"refused","reason":"unsupported_capability"}`, which is not "session not found" nor "unavailable", and says nothing about whether an explanation exists. A search with no rows covers only the page consulted; `next` or `eof:false` means pages remain unread. When a question is bound to one actor (Code target), a read of another session or Claude `actorId` the user did not name is marked `actorMismatch` and must not be attributed to the asked actor. Sources footer: see [context evidence](aether-context-evidence.md).
