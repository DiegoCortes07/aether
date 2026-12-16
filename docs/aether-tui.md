# AETHER terminal: staged shared groundwork

Current Riel controls, the eleven redesign requirements, terminal captures and check status: [Aether conversation redesign](aether-redesign.md).

> **Nota de lectura:** Este archivo es el registro cronológico de ingeniería de la TUI (fases T5–T22). Algunas secciones tempranas (T6–T8) describen etapas intermedias cuando todavía existía la aplicación de escritorio o antes de conectar el chat de AETHER. Para el uso y la arquitectura vigentes consulta [README.md](../README.md), [docs/aether-tui-commands.md](aether-tui-commands.md) y [docs/ARCHITECTURE.md](ARCHITECTURE.md).

The first sections are the shared groundwork (T5a/T5b engine, T6 observation extraction and ownership, the observer
service and its protocol). The later ones describe the standalone `aether-tui` client built on it (T7–T8): a
**read-only observer client** with a HUD, radar, detail (with the agent's last message), an AETHER chat panel (T16c) and a provider modal. Its chat is wired through `tui/chat`
(T9b, T16c) and changes no setting, login or key (T10). See "What the TUI shows today" at the end.

## Chat memory and mission review

In a saved text chat, AETHER asks the selected CLI to continue its own session. There is
no extra command and no globally selected "last session". The CLI can keep its own
transcript and compact its context according to its settings; AETHER does not force
a provider compaction or guarantee verbatim recall.

| Engine | Continuation for a saved conversation |
| --- | --- |
| Codex (OpenAI CLI) | `exec resume` with the UUID from `thread.started`, under the same read-only sandbox |
| Claude Code | `--resume` with the UUID from initialization or result metadata, with a fresh restricted MCP configuration |
| Antigravity | ACP `session/load` when advertised; if unavailable or rejected before prompting, start fresh with the bounded handoff |
| OpenCode | ACP `session/load` with the ID from `session/new`, under the same restricted agent and a fresh bridge; if OpenCode no longer has it, start fresh with the bounded handoff |
| Anthropic API, OpenAI API and DeepSeek | No CLI session; Aether restores the same saved chat and builds context for the selected API |
| Local and OpenAI-compatible APIs | Named chats retain redacted text locally. Switching providers may share this context with the next engine. |

Switching providers does not merge their transcripts. For example, on a Claude → Codex →
Claude round trip, AETHER can return to Claude's session and include a bounded handoff
of what Codex contributed. Image turns and chats containing volatile API context do not
use the saved-session binding. Mission reviews remain separate from chat sessions.

For durable context, send a line such as `Fijar: repo Aether, rama feature/chat; decisión: sin push`.
Use `Desfijar:` with the same text to remove it. Saved conversations maintain a small local
summary automatically, including excerpts from the ends of long replies. This is not a transcript:
use `/resume` to revisit the original. `/compact` starts a new conversation and carries the pins
over. See [conversation commands](aether-tui-commands.md) for limits and privacy exceptions.

Ask to integrate a mission in chat or type `/merge <misión>`. Read **Revisión independiente**
on the confirmation card. This is a separate inference, not an approval. It can report missing
or incomplete evidence; you still decide whether to go ahead. No `/review` command is needed.

## Hosted agents before telemetry

Radar also reconciles the shared terminal host, independently of the launch route
(chat, supervised action, mission, or another shared-host client). A background
250 ms poll supplies bounded snapshots; render and navigation never read the pipe
or host file. The first successful snapshot lists an unlinked terminal as
`proceso activo · sin telemetría`, with its program, real launch cwd and `t-<host-id>`
in detail. This is process evidence, not invented work or idle telemetry, and does
not increment observed-work/rest counters. Exited terminals retain their exit code
and cannot render a stale working-session detail window.

Hosted sessions always use the existing full detail layout, including Subagentes,
Actividad, Archivos and Mensaje, even before a feed is linked. With no current
agent reading those windows say `sin observación`, not that no activity exists;
model and effort remain unknown. The same layout remains available for stale or
exited hosts without presenting old working telemetry as current. **0** opens the
Sesión sheet with terminal reference, alias, real cwd and process status (including
last-known alive/exit values when stale); **1–4** and **Esc** keep their usual
window navigation. Existing project visibility rules still apply to closed terminals.

Fresh native Claude launches are seeded with `--session-id <uuid>` by the shared
host and advertise that exact, unprefixed feed ID in `linkedSessionId`. Their
observed history and subagents therefore join the existing hosted row, never a
second row inferred from cwd/program. Existing unlinked launches from older hosts
cannot be safely retroactively identified from their directory alone; they remain
separate until an authoritative link arrives. Independent agents may share both
cwd and program.

Once linked, the event row replaces the provisional row without duplication and
selection follows the same hosted target. The display/session id becomes the feed
id; the hosted target stays unchanged. Known mission groupings still apply without
rewriting real cwd. Explicit hidden/deleted session ids (including console runs)
and hidden hosted targets are excluded. Active console rows use the current
AgentRun's agent/cwd, not the shell's launch folder, with the same ownership
semantics as chat targets. A subsequent feed link merges into that row.

Host failures, or observations older than two seconds, retain last-known rows but
mark them `host sin observación actual` in the header and process detail. Previous
alive/exit values are explicitly labeled as previous; stale telemetry does not
render as a current working-session detail or increment work/rest counters. A
successful observation clears the warning even when the process facts are unchanged.

### Open an existing hosted terminal (S2/S7, terminal-manager S9)

In navigation mode select the hosted agent in Radar and press **o**; with
«Riel · Órbita» (the default interface) the key is **Enter**, and `o` opens the
agent's detail instead (see "Riel · Órbita: the rail"). The
terminal opens in a pane inside the normal screen, where the radar and the
detail were; AETHER's chat stays beside it (below it under 100 columns) and keeps
answering, and the HUD and the radar keep updating. The view attaches to that
exact host ID; it does not launch another shell or agent, and it never kills,
forgets or restarts one.

The pane is a screen model (crate `vt100`): the host's replay (see "What a reattach
replays") is played into a fresh screen of the pane's size, then live output is parsed and
drawn as it arrives (colours, bold/italic/underline/inverse, the child's cursor).
The hosted terminal is resized to the pane's inner size when it opens and
whenever the pane changes size. Every output frame reaches the screen; nothing is
queued between the host and the pane, so a burst is never dropped. Output and
exits of other hosted terminals are ignored by exact ID. The child's cursor
position queries (`ESC [ 6 n`) are answered from the pane's screen, and its title
(OSC 0/2) shows in the status bar.

While the terminal has the focus every key goes to the child with the same byte
mapping as the full-screen view: typing, arrows with their modifiers, paste
(bracketed when the child asks for it) and **Ctrl+C**, which is the child's byte,
never Aether's quit. **Ctrl+]** detaches and returns to Radar without stopping the
process; it does so from the chat's input too (no typing uses it; AltGr+] still
types `]` there), with a modal or the secret entry keeping their keys.

**Ctrl+B** is a tmux-style prefix; the key after it is a command of the view:

| After Ctrl+B | Does |
|---|---|
| `c` or Tab | the chat's input takes the keys (every input-editor key works there); **Ctrl+B** or **Esc** gives them back to the terminal, keeping the draft |
| `n` / `p` | next / previous hosted terminal in this pane (tabs: the current one detaches, the other attaches); the tab strip above the pane lists the alive ones, numbered as Ctrl+N reaches them |
| `%` | split: the next hosted terminal side by side; `o` or an arrow moves the focus between the two panes |
| `x` | close the focused pane (it detaches); with one pane, the same as `d` |
| `[` | history mode over the pane's own scrollback: PageUp/PageDown, ↑/↓, Home/End move; `/` searches back (Enter searches, Esc cancels) and `n` finds the next older match; `q` or Esc return to the live screen; nothing reaches the child meanwhile, except **Ctrl+C**: one press leaves the mode (a search too) for the live screen and is sent to the child |
| `z` | zoom: the pane takes the whole body and the chat is hidden; again to bring it back |
| `y` | copy the text the pane shows (the live screen, or the history rows in view) to the clipboard (terminal-manager S5) |
| `d` | detach, like Ctrl+] |
| `?` | a one-line hint of these keys in the status bar |
| Ctrl+B | send a literal Ctrl+B to the child |

Any other key after the prefix is dropped with a short hint, never sent. The
character after the prefix counts whatever Shift or AltGr it took to type it. A
click on AETHER (or its input bar) also gives the keys to the chat.

The mouse over a pane: if the child asked for mouse reporting (DEC 1000/1002/1003)
its clicks, drags and wheel go to it at the pane's own cells (SGR with 1006,
otherwise legacy bytes), as in the full-screen view. Otherwise the wheel moves the
pane's own scrollback (5000 rows kept) and the status bar says `historial −N`;
new output does not move what you are reading, and a key or scrolling back down
returns to the live screen. A left drag selects the cells drawn in the pane (never
past it) and copies them to the clipboard, with the same note as the chat's drag;
a right click pastes the clipboard into the child. A press on a pane gives it the
keys. Clicks and the wheel over AETHER keep the chat's behaviour.

The status bar under the pane shows the program and its title, `t-<id>`, the
state (`vivo`, or `finalizado (código N)`), how far back in the history it is
(`historial −N`, and `modo historial` in that mode), where the keys go, and
«Ctrl+B prefijo · Ctrl+] volver» («Ctrl+B terminal · Ctrl+] volver» while the chat
has the keys), or the hint of the last key. A notice of the attachment (an
unreadable output frame, a cursor-position answer that could not be queued, or a
write the host refused: «No se pudo escribir en la terminal: …») takes that place
for three seconds, then the way out is back. A refused write keeps the terminal
attached and its state true: the next alive check, run right after it, tells an
ended terminal (`finalizado`) or a lost host (`desconectada`) from a refusal the
terminal lives through (`vivo`).
When the child exits the pane keeps its last screen and says so until you
detach; keys are refused with a note. Input the view cannot queue (more than
64 KiB, or a full queue) is refused with a note in the status bar, never dropped
silently.

A pane never shrinks the hosted terminal below 20 columns × 4 rows. On a screen
too small for that (or for the attached layout itself) the pane shows «pantalla
demasiado pequeña: agranda la ventana para ver la terminal», sends no resize, and
the host terminal keeps its size; the first frame with room gives it the pane's
size. Pressing `o` on such a screen attaches without resizing.

**O** (Shift+o) opens the same terminal in the raw full-screen passthrough
instead, described below: ratatui is suspended while it is open. That is the
classic interface's key: with «Riel · Órbita» `O` opens the detail, exactly as
`o` does, and the raw passthrough has no key there (the terminal already takes
the whole screen).

### What a reattach replays

The host keeps a 1 MiB byte ring per session and, besides it, a small `vt100` screen
(`terminal/mirror.rs`) fed with every byte the program writes, with or without clients.
An attach replays three things, in this order and never more than the ring's 1 MiB:
the retained bytes that are still real history (the scrollback the pane already got),
a checkpoint of the screen as the program left it (cells and styles, cursor position and
visibility, main or alternate buffer, the main screen kept behind an alternate one, and the
keypad, cursor-key, bracketed-paste and mouse modes and encodings), and the unfinished
escape sequence or character the stream is in the middle of, if any. Output that arrives
afterwards continues the stream byte for byte, so nothing is lost or applied twice. Once a
session has written more than the ring holds, the checkpoint is what keeps its header,
buffer and modes. Not restored: scroll margins, origin mode, character sets and window
titles. A resize changes the host's screen together with the pseudo console, in order with
the output.

### Raw full-screen passthrough (`O`)

The raw view plays the same bounded replay, then passes live output
to the native terminal full-screen (ratatui does not draw concurrently). Normal
typing, arrows, paste and **Ctrl+C** go directly to the child; the keys already
queued behind one (a paste Windows Terminal types) go in the same write, since one
write a key overflowed the view's queue of 8 and separated it. **Ctrl+]** returns
to Radar without killing or stopping the process. Press **O** again to recover the
same terminal's scrollback. The retained replay is a byte ring, not an unlimited
screen archive; complex full-screen programs may redraw after resize. Reopening
replays retained bytes and may duplicate text in the native history; it is not a
screen emulator.

The view leaves Aether's alternate screen without clearing the user's main
screen or scrollback. Programs that stay on the main screen and do not request
mouse reporting use the terminal application's native scrolling/selection
(subject to its settings and shortcuts). A child that uses an alternate screen
owns that screen's history behavior; Aether does not invent a separate scrollback.
If the child requests DEC mouse tracking 1000 (clicks/wheel), 1002 (also drag), or
1003 (also motion), those events go back to the child as requested: SGR with
1006 enabled, otherwise legacy X10-format bytes. Child disable sequences are
honored, not repeatedly overridden. Legacy coordinates beyond cell 223 cannot
be encoded and are not forwarded; other mouse encodings are not supported.
Wheel is never translated to Up/Down by Aether. Application scrolling depends
on the child handling these reports; native terminal alternate-scroll settings
may themselves translate wheel events when reporting is off. PageUp/PageDown,
arrows, Home/End and Insert/Delete preserve Shift/Alt/Ctrl modifiers; unmodified
cursor keys also honor the child's application-cursor mode. These are protocol
checks, not a verified native visual/ergonomic capture.

Detach restores Aether's mouse capture, raw mode, alternate screen and redraw.
Radar selection, folded worktree groups and chat state stay in memory. Chat can
still send confirmed messages while detached through its existing guarded path;
opening the terminal is optional, never a prerequisite for chat control.
Outside the attached view, the original Ctrl+C/global quit rules are unchanged.

Host I/O runs on a worker, with bounded input/output queues. Queue overflow
separates the view with an explicit warning rather than silently dropping bytes;
reopen to recover retained output. An exited session reports its code, and missing
sessions/host or disconnects report failure rather than claiming a running agent.
This view connects only to an existing host: it never starts a replacement host.
Closing the view or Aether only detaches/disconnects, never kills hosted processes.

### See what AETHER sent an agent (`h`, 2026-12-04)

`h` on the radar, with the agent selected, opens the request AETHER sent it on a sheet of its own (`tui/handoff.rs`), in
the place of the help window and with its keys (the input row badge says `HANDOFF`; Esc or `q` closes it). `Aether::sent_request` finds the mission by the
host terminal it started (`Mission::hosted`) or by the handoff the session's first prompt points to
(`agents::handoff_mission`), never by a guess. It shows the mission's handoff
(`%LOCALAPPDATA%agent-radaraetherhandoffs<id>.md`), read with the same guards and redaction as the agents' own
reads (`HandoffStore::read`, at most 128 KiB, then `[truncado]`), titled `Handoff · <slug> (<id>)`; a handoff of an
earlier run is titled by its id. A mission without a handoff shows the task it typed, titled
`Petición enviada · <slug> (<id>)`. A session AETHER did not launch says why in the chat instead.

How the sheet is laid out:

- **First row.** The agent in its colour, its model and its project.
- **Index**, at the left: the sections the handoff has, by their Spanish names («Objetivo», «Contexto», «Condiciones»…).
  The one on screen is lit. Tab and Shift+Tab go by sections and a click on one goes to it. Without 88 cells inside the
  sheet there is no index and the first row says the section and its number instead.
- **Text.** Each section under its name on a rule, its Markdown drawn as in the chat's answers. The two that bind the
  agent whatever it decides (`constraints`, `finish`) say «obligatorio».
- **«Petición original»** shows the user's words exactly as they were sent, on the ground the chat gives them; nothing in
  them is read as Markdown.
- **What AETHER writes in every handoff** recedes: the closing instructions, the note under the user's request and the
  opening paragraph, which comes last («Encabezado»). It is the only section out of the order of the file. Headings with
  nothing under them, which older handoffs have, are left out.

A request that is not a handoff is one body without an index.

## Preparatory observation seam

`observer::event_sink` and `observer::usage_sink` compose the existing shared
`EventStore` and `UsageStore` with caller-supplied callbacks. Desktop uses both;
the root `event_sink` entry point remains available to existing callers. Assembly
starts no collectors, threads or model calls and creates no second buffer.

Each input is stored before its callback runs synchronously, unchanged and once.
Events retain the existing bounded oldest-first ring (desktop capacity 5000).
Usage retains the latest arrival per agent, even if its timestamp is older;
missing usage remains absent, never a fabricated zero. Event callbacks keep their
existing order: origin tracking, monitor, notification, away log, verification,
scheduler, persistence, then Tauri emission. Usage callbacks retain notification,
away log, then Tauri emission. Tauri-specific adapters stay in desktop setup.

This supports S1/S13 extraction only: observation still belongs solely to desktop,
and classification remains `assistant::session_rows`. It does not implement D2's
persistent process, IPC, complete observer stop/join ownership or observation after
UI exit. Those require later lifecycle and client migration work; no second observer
is started.

## Explicit persistence root (T6c2b4; S1/S12/S18 groundwork)

Desktop passes the exact `app.path().app_data_dir()` result through crate-private
`observer::data_root::DataRoot` before the existing best-effort `Memory::open`.
Tauri's resolver is unchanged: Tauri 2.12.5 honors the configured app-data override,
otherwise uses `dirs::data_dir()` plus the application identifier (Windows Roaming,
not a guessed Local directory). Resolution, validation or open failure leaves Memory
absent; startup order and the existing `persistence::DB_FILE` name are unchanged.

`DataRoot::new(PathBuf)` accepts only platform-absolute paths (on Windows neither
`C:data` nor `\data` qualifies). It preserves spelling, `..` and non-Unicode data;
`memory_path()` only joins `DB_FILE`. Neither operation reads files/environment,
creates directories, canonicalizes or resolves symlinks. Directory creation remains
in `Memory::open`. This is not a permission guard: unsafe absolute paths can still
be supplied, and different spellings may name the same directory. Synthetic tests
cover legacy join equivalence and absence of constructor filesystem mutation.

A future observer caller must inject the same resolved root; no headless default,
root migration, endpoint/token path, singleton identity or service is delivered.

## Inert observer ownership (T6c3a / U9a; S1/S4/S12 groundwork)

Crate-private `Ownership::try_acquire(&DataRoot)` opens the stable `observer.lock`
file read/write/create without truncation, then uses standard `File::try_lock`
(exclusive, nonblocking). Building now requires Rust 1.89 or newer. The directory
must already exist: no root discovery, directory creation or canonicalization is
performed. `Ok(Some(Guard))` owns the private file handle; contention is `Ok(None)`;
other open/lock IO errors propagate. Contents are never interpreted or modified.
The handle is not cloned/exposed or unlocked early. Drop closes it without deleting
the file; process exit also releases its OS lock without running Rust destructors.

This requires advisory cooperation, not a permission/ACL or root-trust boundary.
Windows locks can also block IO through other handles while held; content tests
check exact bytes after release (and accept Windows error 33 while held). Ordinary
aliases naming the same physical lock file contend; distinct roots are independent.
Removing/replacing a locked file can defeat that identity, so cooperating callers
must retain the stable file. No PID/staleness guessing, path hashing, case folding
or lossy text conversion is used. The primitive is inert: desktop startup and the
existing DB path join are unchanged. Future process assembly must acquire it before
DB/capture startup. No daemon, token, port, authenticated transport, model path or
complete singleton service is delivered here; S1/S4/S12 integration remains pending.

Synthetic tests cover two-handle exclusion, drop/reacquire, independent roots,
missing-root errors, unchanged contents and `child/..` aliases with an existing
child. The ignored child-fixture test is explicitly run by the cross-process test:
it signals readiness while holding the lock, waits for stdin EOF and calls
`process::exit(0)` without Drop. Parent observes contention before requesting exit,
then reacquires after exit. Readiness/exit have deadlines; cleanup targets only the
owned child. UUID fixture data remains under the ignored build tree.

## Windows security primitives (T6c3c / U9c; S1/S12 groundwork)

Windows-only `observer::windows_security` queries OS TokenUser metadata, not
credentials, provider state or account names. `ProcessIdentity::current/query`
retains a non-inheritable real process handle with QUERY_LIMITED_INFORMATION;
a temporary TOKEN_QUERY handle closes after the bounded, aligned two-call query.
Only private canonical SID text is retained; `same_user` returns a boolean.
Invalid PID 0 fails closed. No identity type implements Debug or exports tokens.
These are snapshots: arbitrary PID equality is **not** connection authentication
or liveness proof. Future transport must bind and verify the actual OS pipe peer.

`PrivatePipeDescriptor::current_user` owns a LocalFree-managed self-relative
security descriptor with a protected explicit DACL containing exactly one allow
ACE for that user. Mask `0x00120087` grants FILE_READ_DATA, FILE_WRITE_DATA,
FILE_READ_ATTRIBUTES, READ_CONTROL, SYNCHRONIZE, and deliberately
FILE_CREATE_PIPE_INSTANCE for future multiple instances. It grants neither
generic write/all nor WRITE_DAC, WRITE_OWNER, EA or write-attribute rights.
No Everyone/anonymous/default/null DACL is used. Same-user processes are trusted,
not isolated from each other. The borrowed descriptor pointer is valid only while
its owner lives and must remain alive through a future unsafe CreateNamedPipe call.

Native tests inspect descriptor control, DACL, ACE count/type/flags/mask and SID
against freshly queried OS TokenUser data; Everyone is explicitly unequal.
Repeated local creation/drop exercises ownership without process-wide handle counts;
RAII/FFI lifetime review remains necessary, not replaced by a leak-proof claim.
No pipe is created, no protocol checker is wired, and no other-user connection
rejection is claimed. Non-Windows builds omit this module, with no success fallback.
Desktop, terminal and AETHER dispatch remain unchanged; S1/S12 integration is pending.

## Inert private pipe endpoint (T6c3d / U9d; S1/S12 groundwork)

Windows-only crate-private `observer::windows_pipe::LocalPipeEndpoint::create(label)`
creates the first instance of `\\.\pipe\aether-observer-<label>`. The caller injects the
label (no DataRoot hash or default discovery yet): 1..=96 ASCII alphanumeric or `-`
characters. Empty, longer, NUL, slash, dot, underscore, space, non-ASCII, remote or full-path
input fails with `InvalidInput: invalid observer pipe label` before any OS call.

Creation uses `CreateNamedPipeW` with explicit non-inheritable `SECURITY_ATTRIBUTES`
holding the U9c descriptor, which now also names the current user as explicit owner
(`O:<sid>D:P(A;;0x00120087;;;<sid>)`; the default owner may be the Administrators group).
Flags: `PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED`; mode
`PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS`; 255
instances reserved for a future accept loop; 4096-byte buffers. A second first-instance
create of the same name fails; dropping the owning handle lets the name be bound again
once all handles are closed. Since U11b the server keeps this one instance for its whole lifetime. The endpoint owns an `OwnedHandle`, is not constructible from
an arbitrary handle and exposes only a borrowed handle for future unsafe IO.

`validate_pipe_metadata` queries the actual handle with `GetKernelObjectSecurity`
(OWNER | DACL, needs READ_CONTROL) into an aligned buffer bounded to 65,536 bytes (two
calls), then inspects it with `GetSecurityDescriptorOwner/Dacl/Control` and `GetAce`.
It requires the exact current-user owner, a protected non-null DACL and one non-inherited
allow ACE for the current user with mask `0x00120087`. A policy mismatch is the static
`PermissionDenied: observer pipe security rejected` (no SID/ACL/user name); native query
errors propagate, failing closed. `create` runs it immediately and never returns an
unvalidated endpoint. This is owner/DACL metadata only: not peer authentication, not
liveness, and same-user processes remain trusted rather than isolated. Cross-account and
remote-client rejection are not exercised here.

Native tests use unique PID+counter labels and inspect the real endpoint; they also create
default and Everyone-allowed raw pipes (test only) and check rejection. No connection,
WaitNamedPipe/ConnectNamedPipe/ReadFile/WriteFile (added by U9e below), daemon, client migration or service is
delivered. Overlapped IO and Session integration with an OS-backed peer checker remain
future work. Non-Windows builds omit the module.

## Overlapped pipe stream, accept and verified connect (T6c3e / U9e; S1/S4/S12 groundwork)

`PipeStream` (crate-private, Windows only) owns an `OwnedHandle` and implements
`Read`/`Write`. Every operation gets a heap-pinned `OVERLAPPED`, its own manual-reset event
(owned, closed on return) and uses a stream-owned 4096-byte buffer; bytes are copied to or
from the caller only outside the kernel operation, so no caller buffer is ever referenced
by pending IO. Each operation waits with `GetOverlappedResultEx(timeout)`. On any wait
failure the sequence is `CancelIoEx(handle, overlapped)` then
`GetOverlappedResult(wait = TRUE)` to drain, and only then are the OVERLAPPED, event and
buffer released. A deadline yields `TimedOut: observer pipe operation timed out`; any
other wait failure returns its OS error. Cancel may
race with a normal completion: when the drain reports success, that result is returned
(the byte count) instead of `TimedOut`, because the bytes were already moved; reporting a
timeout would silently drop read data or misreport a delivered write. A stress test pins
this: 300 one-byte writes against a 1 ms read deadline must all arrive. `ERROR_IO_PENDING` is not a
failure; `ERROR_BROKEN_PIPE`/`ERROR_PIPE_NOT_CONNECTED` on read is EOF (`Ok(0)`); other
errors carry only the OS code. The deadline is a constructor parameter
(`DEFAULT_TIMEOUT` = 5 s); `flush` is a no-op.

`LocalPipeEndpoint::accept(&mut self, timeout)` runs overlapped `ConnectNamedPipe` under the same
deadline (`ERROR_PIPE_CONNECTED` is success) and returns the server stream on a same-access,
non-inheritable `DuplicateHandle` of the one instance, so the endpoint keeps the name for its
whole lifetime (U11b below). `PipeStream::connect(label, timeout)`
validates the label before any OS call, then `CreateFileW` with access
`FILE_READ_DATA|FILE_WRITE_DATA|FILE_READ_ATTRIBUTES|READ_CONTROL|SYNCHRONIZE` (`0x00120083`;
never `GENERIC_WRITE`, which implies rights the `0x00120087` DACL does not grant), share 0,
`OPEN_EXISTING`, `FILE_FLAG_OVERLAPPED|SECURITY_SQOS_PRESENT|SECURITY_IDENTIFICATION`
(identification-only; `SQOS_PRESENT` alone defaults to impersonation). `ERROR_PIPE_BUSY`
waits with `WaitNamedPipeW` for the remaining time, then `TimedOut`; a missing pipe is
`NotFound`. The opened handle must pass `validate_pipe_metadata` or it is dropped with
`PermissionDenied: observer pipe security rejected` (squatting defense). Owner/DACL metadata
is not peer authentication: process-user checks and Session over the real pipe remain U9f.
Tests use real local pipes inside one process; cross-account and remote clients are not
exercised.

## Inert wire protocol (T6c3b / U9b; S1/S4/S12 groundwork)

Crate-private `observer::protocol::Session<S: Read + Write>` owns one connection.
`accept` and `connect` require a fallible, once-only peer checker, called before
any wire IO/allocation. Rejection is `PermissionDenied: observer peer rejected`,
with no callback diagnostics or IO. Production must supply a future OS-backed
checker, never an unconditional-success fallback. This unit provides no actual
OS authentication, secure transport, pipe/socket, token file or process adapter.
Same-user Windows named-pipe identity/ACL proof remains future work.

Client sends hello then validates the server acknowledgment; server validates
hello before acknowledging. Both use exactly `{"protocol":"aether-observer","version":1}`;
unknown fields, other versions/protocols and commands as first frames fail.
Only then is a Session returned, with generic serde message reads/writes on the
same private stream. There is no dispatcher, handler, history/control operation,
raw stream accessor/rebinding or generic Read/Write implementation for Session.

Frames are a four-byte little-endian byte length followed by JSON, limited to
1..=1,048,576 bytes (header excluded). Invalid lengths fail before body allocation
or reading with `InvalidData: invalid observer frame size`. Truncation, empty EOF,
invalid UTF-8/JSON and read IO errors use `InvalidData: invalid observer frame`;
handshake errors use `InvalidData: invalid observer handshake`. Outgoing JSON is
serialized into a limited writer before transport IO; oversize/serialization
failure returns `InvalidData: invalid observer outgoing frame`, leaving transport
unchanged. Successful writes use write_all for header/body and flush.

Every session read/write error poisons it, even pre-IO outgoing rejection.
Subsequent operations return `NotConnected: observer session closed` without IO
or reauthentication. Transport write/flush errors retain their IO kind with
`observer transport failure`; partial writes are not atomic and the connection
must be discarded, never resynchronized. The transport adapter owns deadlines.
Synthetic duplex tests prove framing/sequencing only, not endpoint security.
Desktop ownership and AETHER routing are unchanged; S1/S4/S12 integration remains pending.

## Shared observation state (T6c2b3; S1/S4/S12/S18 groundwork)

Desktop uses Tauri-free `observer::state::State::new` with the existing EventStore,
optional Memory, notifier and away log. It composes verification, monitor, Gentle
origin tracking and the event sink without duplicating stores or subscribers.
Typed host callbacks emit events, alerts, masked receipt rows and verification
states; the existing notifier Surface still owns native toast/UI access.

Verification startup is injected at the existing boundary: config load and opt-in
policy remain in `verify::runtime::assemble`, with root selection in desktop.
Receipt delivery settles the notifier first, then reads the masked persisted row;
no raw receipt text reaches the host. State delivery precedes skipped/failed job
fallback to “sin verificar”. Alerts retain emit → notifier → away → published
Jarvis order; Jarvis's shared OnceLock is filled later by the existing backend.
The event and usage order described above is unchanged.

Desktop still starts the notifier ticker first and the owned monitor ticker before
capture bind/start, transfers the latter into Capture, and keeps terminal linking.
State assembly starts no additional ticker, feed or model work. Fake host/scheduler
and in-memory tests cover event persistence/provenance, optional-memory delivery,
receipt masking, usage fanout/toasts and verification-state fallback. No daemon,
IPC, data-root unification or standalone TUI is delivered by this extraction.

## Concrete capture assembly (T6c2b2; S1/S4/S12/S18 groundwork)

Desktop now calls crate-private, Tauri-free `observer::capture::start`. Inputs are
explicit source roots/address, offline/capture flags, the existing event/usage
sinks, origin classifier, optional Memory and already-running monitor ticker.
Typed callbacks carry collector status/live frames, OpenCode usage and OAuth status;
desktop retains notification, emission and OAuth status merging. No store is created.
Default roots and app-data resolution remain desktop adapter responsibilities.

The helper constructs the tailer, then binds the collector, preserving its exact
`cannot bind <address>: <cause>` error. Only after success does it start AGY,
optional online OpenCode, Codex, enabled OpenCode usage, online AGY usage, optional
feed, tailer, Pi, online Codex usage and online OAuth, in that order. The existing
monitor ticker precedes this boundary; bind failure starts none of these capture
producers. Offline still captures native transcripts, without online quota workers.

The returned bundle holds the same concrete collector, tailer, Pi watcher,
`NativeWorkers` and two reader handles. Desktop destructures it into its existing
owners; backend feed coverage and exit signaling/join behavior remain unchanged.
Provider/quota/backend and terminal construction stay after capture startup.
Tests use empty synthetic roots, offline mode and local ephemeral HTTP ports,
checking bind rejection, unchanged native capture/store delivery, collector usage,
status/live callbacks and cooperative owned stop/join. This is reusable assembly,
not a persistent service, transport, new data-root identity or alternate AETHER path.
Shared process composition, authentication and client migration remain pending.

## Retained event cursors (T6c1; S1/S4/S13)

`EventStore::read_page(cursor, limit)` is an additive in-process API on the same
store used by legacy `push`, `snapshot`, `clear` and `earliest_ts`. One mutex owns
retained events, epoch and sequence. Pages contain at most 256 records; limits
outside `1..=MAX_EVENT_PAGE_SIZE` return `PageLimitError` without changing state.
This bounds record count, not event bytes. Existing event serialization is unchanged;
only the new cursor/page envelopes add serializable metadata.

A cursor contains an opaque UUID epoch and a sequence (zero before the first push).
Epochs are generated per store lifetime and every clear, not from event timestamps.
Each push advances sequence, including duplicate events. Pages preserve insertion
order, source timestamps and provenance, not chronological UI order. `next` points
to the last returned record; continue from it, **not** `highwater`, which describes
the atomic read boundary and can include retained records not yet returned.

Passing `None` starts at the oldest retained record, not proof of complete history.
An expired cursor reports `retention_loss`; a clear, new store/restart or sequence
rollover reports `epoch_mismatch`; an ahead-of-store cursor reports `future_cursor`.
All three restart pagination at the oldest retained record, explicitly reporting the
gap even if empty. With no records, `next` is the current epoch's zero cursor.
A cursor immediately before the oldest retained record has no retention gap.

On u64 sequence exhaustion, push creates a new epoch and rebases retained records
before appending, without losing legacy events. Clear still leaves an empty snapshot.
Capacity zero intentionally retains its legacy behavior: after the first push the
buffer grows without eviction; the new page read is still count-bounded. Positive
capacities retain their existing eviction behavior. Cursors are scoped to one store,
not durable replay tokens or authentication credentials. Observed timestamps do not
prove capture freshness; a future authenticated service must supply receive-clock
freshness, transport authorization and lifecycle/reconnect handling. No service,
IPC, TUI, model calls or alternate session classification is added here.

## Collector listener ownership (T6b1; S1/S4)

`collector::start_owned_with_origin` binds before spawning its listener and returns
`Collector`. Desktop retains that owner in `AppState`. `local_addr()` exposes the
bound address; `stop()` is an idempotent, nonblocking signal. An idle listener checks
the signal at its existing one-second receive tick. `join(self)` signals stop,
consumes ownership and waits for listener completion, returning any worker panic.
Cooperative callers must perform this blocking join off their GUI thread.

Requests still run synchronously: a partial HTTP body or blocked user sink can delay
completion indefinitely. Stop does not interrupt the active handler; it can finish
its existing response and callbacks. Callbacks run without ownership locks. No new
shutdown flush, event reordering, model call, route or guard change is introduced.

Drop signals stop and detaches the join handle without waiting or spawning a reaper.
Desktop signals stop before the existing helper-thread shutdown, but deliberately
does **not** join the listener there: a stuck HTTP handler must not prevent desktop
exit. Neither stop nor Drop proves completed observation or a successful agent task;
process exit can leave an active request unfinished. This is cooperative listener
ownership, not bounded complete shutdown or persistent observation after UI exit.

The address-only `start`, `start_with_status`, `start_with_live` and
`start_with_origin` wrappers remain detached compatibility APIs with their original
process-lifetime behavior; discarding their returned address does not stop them.
Tailer/Pi ownership is described below; remaining pollers still need T6b2 work.
No external agent is stopped, no process tree is killed, and no service/TUI/IPC is
added by this slice.

## Transcript reader ownership (T6b2 first slice; S1/S4)

`Tailer::spawn_owned` and `PiWatcher::spawn_owned` return a shared small
`observer::ReaderWorker` handle. Each creates exactly the existing one reader
thread. Construction of stores and sinks starts none. Legacy `spawn(&Arc<Self>)`
keeps its unit return and deliberately detaches without signaling stop.

`stop()` is idempotent and signals without blocking. Idle polling uses park/unpark
with a retained wake token to avoid a lost stop between the check and wait.
Claude retains its initial wait and 250 ms interval; Pi retains its immediate
scan, 500 ms interval and scan every four polls. Parsing, capture flags, retention,
classification, stores and ordered synchronous callback delivery are unchanged.

Consuming `join(self)` signals stop and waits for current work, returning worker
panic. A scan or callback can delay join; a current batch may still emit after
stop, but no reader callbacks remain after a successful join. Drop only signals
and detaches, without waiting or creating a reaper thread.

Desktop retains both handles in `AppState`, uses only owned starts, and signals
on exit; neither the GUI thread nor its shutdown helper joins these readers.
Setup unwinding also signals through Drop. Stopping observation never stops an
observed agent or proves its task completed. Full runtime shutdown remains pending;
this is not D2's persistent shared observer service.

## OAuth and monitor ownership (T6b3 compiling seam; S1/S4/S13)

`claude_oauth_usage::spawn_owned` returns `Worker`; `Monitor::spawn_ticker_owned`
returns `Ticker`. Both expose idempotent `stop()` and consuming `join(self)`.
Stop wakes an idle condvar wait without a lost wake; callbacks run without the
stop lock. A current HTTP request, usage/status sink or monitor tick may finish
after stop and delay join. Drop signals and detaches, never waits. The legacy
unit-returning starts deliberately detach without stopping; a detached monitor
ticker still terminates when its weak Monitor reference cannot be upgraded.

Desktop retains both in `NativeWorkers`, signals them on exit and joins only on
its existing background shutdown/reaper paths. Local owners also signal during
setup unwind. Offline mode still suppresses OAuth polling; the monitor still
runs every 15 seconds, with its first tick after that delay. OAuth polls immediately,
then waits 5 minutes; consecutive rate limits wait 10, 20, then at most 30 minutes,
with retry status reporting that delay. Other outcomes reset to 5 minutes. The
credential reader, transport, sanitized failures and last-good usage stay unchanged.
No additional model startup, classification, toast or terminal-worker change is made.

## Codex quota ownership (T6b3b; S1/S4/S13)

`codex_usage::spawn_owned` returns `Worker`: idempotent `stop()` wakes retry waits
and signals a dedicated canceller to kill/reap only that owner's app-server tree.
Launch and process registration share the stop lock, so a stopped owner cannot
launch again. Each owner has private cancellation; stopping an old owner cannot
revive it or stop a future owner. No lock is held during sinks, process waits or
retry waits. The stdout reader is joined after process cleanup.

Consuming `join(self)` signals and waits for the loop and canceller; an active sink
may finish and delay join. Drop only signals and detaches, without waiting for
callbacks or process cleanup. Process kill/reap remains asynchronous and uses the
existing Windows tree-kill mechanism; it is not a bounded shutdown guarantee.
The unit-returning `spawn` deliberately detaches. Public `stop()` now signals all
currently live quota owners, including detached starts, rather than merely killing
the active child and allowing another retry. Owners started later are unaffected.

Desktop starts exactly one owned quota loop when online, retains it in
`NativeWorkers`, signals at exit/unwind and joins on existing background helpers.
Offline gating, app-server protocol, parsing, quota updates, one-minute reads,
25-second reply timeout and 30-second/10-minute retries remain unchanged. No
credentials, observed agent processes or conversational provider are accessed.
Stopping quota observation does not prove an agent task completed. This is not a
shared observer service, TUI or complete runtime shutdown.

## Native ownership extraction (T6c2a; S1/S4)

`observer::runtime::NativeWorkers` is the Tauri-free concrete ownership aggregate
used by desktop setup and shutdown. It retains the same native watcher, feed,
legacy polling handles, OAuth, Codex quota and monitor owners; it constructs no
workers. Its crate-only fields and operations allow the existing desktop assembly
to use that same type, without duplicating ownership.

Stop order remains AGY, OpenCode, Codex, legacy OpenCode usage, legacy AGY usage,
feed, OAuth, Codex quota, then monitor. Explicit join retains feed, OAuth, Codex
quota, monitor, then retained thread handles. Drop signals stop and moves joins to
the existing background reaper rather than blocking the GUI. The desktop exit
sequence is unchanged. Collector, transcript readers and terminal ownership remain
in `AppState`; stopping observation still does not prove an agent task completed.

This is a headless ownership seam, not headless runtime construction. Shared
data-root identity remains T6c2b work; the backend constructor slice is below.
Desktop is still the sole observation owner: no second runtime, persistent process,
service, IPC or standalone TUI is implemented by this relocation.

## Usage producer seam (T6c4e4c1; S1/S18)

`observer::capture::start_usage(offline, usage, oauth)` is the single place that spawns the
AGY usage poller, the Codex app-server poller and Claude OAuth (OpenCode usage stays disabled
in `start`). The AGY poller is off too (`agy_usage::ENABLED` is false): `agy usage` sometimes starts a
child with a console of its own, which Windows Terminal shows on the user's desktop even from a hidden
desktop or window station, so the Antigravity quota block stays empty and coverage lists it as unmeasured. It returns `UsageWorkers` with a nonblocking `stop()` and a consuming `join()`
(OAuth, Codex, then AGY, as `NativeWorkers` joins). `offline` starts nothing, and `stop()` then
leaves AGY's process-global STOPPED flag alone. `capture::start` calls it and moves the handles
into the unchanged `NativeWorkers` fields (`handles`, `codex_usage`, `oauth`), so owner stop,
join and the reaper Drop are untouched. One ordering change: AGY usage now spawns after the
feed, tailer and Pi readers (together with Codex and OAuth) instead of before the feed; its
position in `handles` is unchanged. Client-mode use is T6c4e4c2.

## Shared backend constructor (T6c2b1; S1/S11/S12)

`observer::backend::Backend` assembles the existing Assistant, attaches optional
Memory and DeepSeek, publishes Jarvis to the existing monitor slot, then constructs
AETHER with that same Assistant and Monitor. Optional feed coverage precedes the
quota callback; terminal tail and action dependencies are independently attached
later, at their original desktop startup points. The returned Arcs enter `AppState`.

Desktop supplies detected providers, limits, the shared stores/Memory/spend log,
key-reader closure and typed note/event/quota callbacks. Detection, environment,
credential access and Tauri captures remain in `lib.rs`; Memory still opens only
under `app.path().app_data_dir()`. No new data-root identity is inferred. Assembly
starts no workers or model calls. Existing AETHER world/quota prompts, engine
routing, audited settings and confirmations are reused, not replaced. Fake-provider
tests exercise shared settings/history, live quota/feed handles, callback delivery
and independent optional terminal wiring without credentials or tool execution.
This does not deliver persistent observation, authenticated IPC, a daemon or a TUI.

## `/model` and the provider · model on the header (T3, T9; S10, S11, S17)

**The picker (T9, S17).** `/model` with no argument (like `m` and a bare `/provider`) opens a two-step picker, see "Provider modal" below: step 1 lists the providers, Enter on one closes it and opens step 2 with EVERY model of that provider, and Enter on a model saves provider and model together. The text forms below keep working.

**Command.** `/model <name>` sets the model of the ACTIVE provider: the engine the AETHER panel would use now, which for `auto`
is what it resolves to (ready DeepSeek, else AGY), and the note says so (`Modelo de agy (auto): … (desde el próximo turno)`).
`/model` alone opens the picker (before T9 it only showed the current model; `Panel::run_command("model")` still answers that note when called directly, but the loop never sends a bare `/model` there). `/model default` (or `/model -`) forgets the saved model of the active provider, so its own default (for AGY, `AGENT_RADAR_ASSISTANT_MODEL` or the built-in one) applies again: one audited write, and nothing is written when nothing was saved. A name that is not one of that provider's models
(or more than one word) writes nothing: the note lists the valid names and `Uso: /model <nombre>`; the typed text is never echoed
and a refused change is never shown as applied. Without a chat the note is «Sin chat no hay modelo que cambiar.».

**Claude and OpenAI (T4).** Both engines are enabled, so their models are chosen like any other: the note is
`Modelo de claude: opus (desde el próximo turno)` and the next turn's snapshot passes it to the CLI (`--model opus`; for `openai`
the model `default` passes no `-m`). A client that did not wire the engine in answers a turn with «Proveedor no disponible en este
cliente.» and the model is still stored. (Tested: `a_model_of_claude_is_saved_like_any_other_and_the_note_says_when_it_applies`,
`an_unwired_provider_may_store_a_model_preference_and_still_never_runs`, `a_sticky_cli_engine_stays_first_and_the_saved_model_reaches_it_from_the_next_turn`.)

**`/effort` (T4; S2, S3).** The reasoning effort of the ACTIVE provider's model (what `auto` resolves to), kept next to the model in the engine row (audited, from the next turn, like `/model`). Alone it opens the effort modal (T6; S6, below); with a level it never opens one. The answers are fixed Spanish lines and what was typed is never echoed:

| Typed | Answer (example) | Writes |
| --- | --- | --- |
| `/effort` (alone; also picked from the `/` popup) | opens the effort modal (below), nothing is written until Enter. A model with no levels (the AGY Orchestrator) or no chat opens no modal: the chat says `Esfuerzo de agy · Orchestrator (Argon): este modelo no tiene niveles de esfuerzo.` (the note the panel also gives when asked directly, `Panel::run_command("effort")`: `Esfuerzo de claude · Claude Sonnet 5.5: low, medium, high (predeterminado) (actual), xhigh, max · uso: /effort <nivel> (o /effort default)`) | nothing |
| `/effort xhigh` (any case, the table's spelling is stored) | `Esfuerzo de claude: xhigh (desde el próximo turno)`; for AGY the effort is part of the model id, so it also names it: `Esfuerzo de agy: high · modelo: gemini-4-hydrogen-high (desde el próximo turno)` | one audit row (AGY: the model) |
| `/effort default` | `Esfuerzo de claude: high (predeterminado, desde el próximo turno)`; AGY answers `Antigravity lleva el esfuerzo en el modelo: elige otro nivel con /effort` | one audit row (AGY: nothing) |
| an unknown level, one the model lacks (`xhigh` on Opus 4.6), more than one word | `Esfuerzo desconocido para <modelo>; válidos: low, medium, high, xhigh, max, default. Uso: …` | nothing |

Without a chat the note is the one of `/model`: «Sin chat no hay modelo que cambiar.».

**One look for every selection (`tui/select.rs`, 2026-12-15).** The windows of `/model`, `/effort` and every command selector, the choice of agent and model before a launch, the new-terminal window of `n` and the popups of `/` and `@` are drawn with the same pieces: `Item` (one row), `Columns` (the widths of a list, shared by its rows), `line`, `frame`, `legend` and `thumb`.

- **A row** reads from left to right in aligned columns: `❯` on the one under the cursor, the icon of its agent or provider, its name in the bright ink, what is said of it in quiet columns, and its marks at the right edge: `✓ actual` (gold, in use), `✓ solicitado` (cyan, what the request asked for), `★ <why>` (emerald, recommended), `predeterminado` (quiet), `›` (opens more) and `…` (finished in the input). The cursor's row sits on the selection tint from border to border. A folder or a `provider/model` has its last part bright and what comes before quiet.
- **The colour of each agent** (`select::brand`, `theme::identity_ink`). A window about one agent wears its colour on the border, the title, `❯`, the open step, the buttons of its families and the effort meters: the models and the effort of `/model` and `/effort`, a launch choice (it changes with the agent tab) and the folder step of `n`. Claude is orange, Codex and OpenAI green, Antigravity violet, DeepSeek and OpenCode blue, Gentle Shell pink. A row that stands for an agent (the engines of `/model`, `/key`, `/new`, the programs of `n`, the agent tabs) has its name in that colour too; a model keeps its name in the bright ink beside its agent's icon, or its provider's when the id names one. A window about no agent, or about several, keeps the lavender border, and `❯` takes the colour of the row it is on (cyan when that has none). The theme `claro` uses a deeper tone of each, readable on its light background.
- **The frame**: text starts three cells in and never touches the border. The keys are on the bottom border, each key brighter than its word, and only whole keys are said. A list that does not fit says which row the cursor is on at the top right (`7/18`) and shows a thumb (`┃`) on the right border.
- **Narrow lists** give way in this order: the end of a long name and the last column, the space between columns, the words of the marks (`✓` and `★` stay), the other columns, and the name last. A column with no room left leaves a `…`.
- **Short screens** (`provider::plan`): the free lines go first, then what is said above the rows; the row under the cursor is never pushed out. The draw and the clicks read the same plan.
- What Enter does with a row, when it would be the same words on every row (`/stop`, `/approve`, `/roots remove`…), is said once under the list (`Choice::note`).
- To see them all: `AETHER_TUI_SELECTORS=<file.html> cargo test --lib tui::preview::selectors -- --ignored` draws every selection window, in both themes and at several sizes, on one page.

**Command selectors (the fourth mode of the picker).** Every command `commands::choices::SELECTORS` names opens, typed alone, a one-list mode of this same picker (`Picker::for_choices`, `ListKind::Choice`, `Modal::Choice`, badge `SELECTOR`): its rows are command lines (`choices::Choice`), run on Enter through the typed path (`State::run_choice`: the key machine, then the loop and the panel), opened one level deeper (`Then::Next`, Esc comes back, `Picker::back`), or put in the input to finish by hand (`Then::Type`, `State::type_choice`). The lists the running program knows (agents of the radar, missions, roots, MCP servers, conversations…) are read once as the selector opens (`choice_data`, `Panel::choice_data`), never while drawing. With nothing to list the bare command goes on as before. The theme selector shows the theme under its cursor (`theme::preview_theme`) and goes back to the one in use on Esc or when Aether quits with it open; Enter runs `/theme <nombre>`, which saves it. `/plan`, `/live` and `/copy` do something alone and have no selector; `/login` has one value. Commands, rows and keys: `docs/aether-tui-commands.md`, «Command selectors». Tests: `tui/commands/choices/tests.rs` and `tui/choices_tests.rs` (one loop test per converted command, the table walked by `every_command_with_a_selector_opens_it_alone_or_answers_as_before_and_esc_closes_it`).

**The effort modal (T6; S2, S6).** A bare `/effort` (typed, after `:`, or picked from the `/` popup) opens a floating modal in the style of the `/model` picker's model step (`tui/provider.rs`: the same frame, halo, shadow, cursor row and scrolling window, the same keys and mouse). It is a third mode of that picker, not a copy: its title is `Esfuerzo · <engine> · <model display name>` (for `auto`, the engine that answers), its rows are the levels of the ACTIVE engine's model in table order (`models::efforts_for`), each with a small meter of how far up it is, `predeterminado` on the table default (not for AGY, whose level is the end of its id) and `✓ actual` on the one in use (`engine_effort`); for every engine but AGY a last row `default` (`vuelve al predeterminado del modelo`) forgets the saved level. The cursor starts on the effort in use, else on the default, else on the first row. `j`/`k`/Up/Down, a click and the wheel move it (clamped); Enter applies the row through EXACTLY the typed path (`Panel::apply_effort` runs `/effort <level>` or `/effort default`: same stored value, audit row, answer in the chat and refusals), then closes the modal and the answer is in the chat; Esc (or `q`, or a click outside) closes it saving nothing, and, unlike the model step, there is no step to go back to. The bottom border says `Enter guarda · Esc cierra` and the input row's legend says `Esc cerrar`. Tests: `tui/tests.rs` (`bare_effort_*`, `enter_on_*`, `esc_closes_the_effort_picker_*`, `up_down_j_k_*`, `the_effort_picker_in_a_short_terminal_*`), `tui/provider/tests.rs` and `tui/chat/panel/tests.rs` (`the_panel_*effort*`).

After `/effort ` the `/` hint row lists the levels of the active model plus `default` (one row, like the model names after `/model `). The header shows the effort that applies: `✦ AETHER · claude · claude-sonnet-5-5 · high` (cut with «…» like the rest); nothing extra for a model without efforts and for AGY, whose id already ends in its level. DeepSeek's default is `none` (thinking off, what AETHER always sent). Tests: `effort_*` in `tui/chat/panel/tests.rs`, `commands/tests.rs`, `keys/tests.rs`, `tui/tests.rs`.

**Where the models live.** `assistant/models.rs` holds the seed tables below. The picker, `/model`, saved-model validation and native agent dispatch use the same per-connection discovery cache. A successful list supplies the IDs to show, including new releases without a seed edit. The seed supplies labels, known settings and a fallback when no list is available. See [model discovery](aether-providers.md#model-discovery) for sources, refresh intervals and failure handling. The seed tables:

| Engine | Models (default first) | Provenance |
| --- | --- | --- |
| `deepseek` | `deepseek-flash` ✔, `deepseek-v4-pro` ✔ | flash: `assistant_deepseek::MODEL`, what every request has sent; v4-pro: https://api-docs.deepseek.com/quick_start/pricing, checked 2026-11-13 (DeepSeek-V4-Pro-0813, dearer than flash: peak per 1M tokens cache-hit $0.044, miss $1.32, output $3.96, against flash $0.006 / $0.30 / $1.20; off-peak is half). The desktop's `≤ $…` AETHER spend prices each call with its own model's peak rates |
| `agy` | 18: `gemini-4-hydrogen-medium` (default, listed first: the T22 tier probe graded it best and it made no tool attempts), `-low`, `-high`, `-xhigh`; `gemini-4-neon-low/medium/high/xhigh`; `gemini-4-carbon-low/medium/high`; `gemini-pro-orchestrator-neon` («Orchestrator (Neon)»); `claude-opus-5-5-low/medium/high`; `claude-sonnet-5-5-low/medium/high` ✔ | agy 1.5.25 `session/new` model list, read 2026-12-06 (the default stays `assistant_agy::DEFAULT_MODEL`) |
| `claude` | `claude-sonnet-5-5` (default), `claude-opus-5-5`, `claude-fable-5-2`, `claude-haiku-5-5`, then the previous generations (13 rows, refreshed 2026-11-14) ✔ | `claude --help` (2.1.323): `--model` takes an alias or a full name; the current family's full names, 2026-11-13. The old aliases `sonnet`, `opus`, `fable` are NOT listed in the picker but stay accepted: a stored row that holds one keeps loading and `/model sonnet` still works (T3 compatibility) |
| `openai` | `default` (no `-m`: Codex picks), `gpt-6.2-sol` «GPT-6.2-Sol», `gpt-6.2-astra` «GPT-6.2-Astra», `gpt-6.1-sol` «GPT-6.1-Sol», `gpt-6-astra` «GPT-6-Astra», `gpt-6.1-terra` «GPT-6.1 Terra», `gpt-6-sol` «GPT-6-Sol», `gpt-6-luna` «GPT-6-Luna», `gpt-5.6-sol` «GPT-5.6-Sol», `gpt-5.6-terra` «GPT-5.6-Terra», `gpt-5.6-luna` «GPT-5.6-Luna» ✔ | `codex debug models` (Codex 0.169.0, visibility `list`), 2026-11-17 (`gpt-6.2-sol` and `gpt-6.2-astra` added then). `o3` (unverified) was dropped; a stored `o3` is discarded by the per-entry validation, like any name that left the table |

**Storage (item 1: additive field).** The existing `jarvis_settings` row `engine` gains an optional `models` object
(`{"engine":"deepseek","fallback":true,"models":{"deepseek":"deepseek-v4-pro"}}`), omitted while empty, so an unchanged setup still
writes exactly the old row. `EngineSettings` (engine, fallback) did not change: the models are read apart by
`Memory::engine_models`, one entry at a time against the table — an entry that is not a valid model of its engine (garbage type,
a name that left the table, `auto`) is dropped alone and the engine and the fallback are never reset by it; an old row without
`models` loads as before. `Memory::set_engine_model` (and `clear_engine_model`, `set_engine_settings`) writes engine + fallback + models in one immediate transaction (a second process waits on the busy timeout) with one
`engine_settings` audit row; choosing the model already saved writes nothing. `Memory::set_engine_and_model` (T9) saves the engine AND its model in one immediate transaction with one audit row (same row format and merge rules: fallback and the other engines' models kept; `auto` and a model that is not the engine's change nothing; unlike `set_engine_model` it writes even when the values are already saved, because choosing the provider is the change). `set_engine_settings` (the desktop's
`aether_engine_set`, `/provider`) keeps the stored models.

**When it applies.** From the next turn: `Assistant::engine_snapshot` reads the saved models once per turn and holds the providers
already configured (`Provider::with_model`: DeepSeek sends it in the request, AGY passes `--model`), so a `/model` during a turn
never mixes two models inside it. `ProviderReply.model` and the turn records carry the model actually used. For AGY the
`AGENT_RADAR_ASSISTANT_MODEL` variable still sets the default; a model saved with `/model` wins over it.

**On screen (S11).** The AETHER panel title is drawn `✦ AETHER · <engine> · <model>` (`auto→<effective> · <model>` for `auto`),
cached on the Panel (`Panel::engine_label`, one `engine_info` read: one credential-store read) and refreshed where it can change: `/provider`, the picker, `/model`, `/key`, a finished turn and every 5 s (a change made by the desktop app), so a change shows in the same redraw as its note and a redraw itself reads no credential and no database. Without a chat the title stays plain `✦ AETHER`. `AETHER_TITLE` stays the constant every
match arm uses; only `aether_block` adds the label, cut with «…» when the panel is narrow (the corner is kept). The HUD row is unchanged.

## Saved selection versus availability

The shared `Assistant::set_engine(engine, fallback, now)` accepts exactly
`auto | claude | openai | deepseek | agy`. It uses the existing transactional
`Memory::set_engine_settings` store and audit log. Unknown names return
`Motor desconocido` without changing settings, selection or audit entries.
Persistence failures do not report an applied selection.

Claude and OpenAI are enabled (T4): `ClaudeProvider` (Claude Code CLI) and `OpenAiProvider` (Codex CLI) answer with the user's own
session under an answer-only contract, and a turn that shows any tool use is discarded. The exact invocations, the flag-by-flag
sources and the residual risk of each are in [aether-providers.md](aether-providers.md). The desktop and the terminal wire both through
`observer::backend::Backend::new` (`Assistant::set_claude` / `set_openai`); unit tests never wire them, so a test cannot find a real
CLI, and an unwired choice answers «Proveedor no disponible en este cliente.» No login is ever launched; there is no substitute API integration.

`Assistant::engine_capabilities()` is an additive passive interface, separate
from the unchanged serialized `EngineInfo` fields. `supported` describes the
implemented adapter; `ready: null` means unknown, not ready. The method fills
`auto`, `claude`, `openai` and `agy` from `assistant::availability` (see the
provider modal section): AGY is ready when its CLI is found (its `readiness()`
is never called because it prepares files) and `Some(false)` + «CLI no
encontrada.» otherwise; `auto` follows ready DeepSeek, else AGY. `claude` and
`openai` are `supported: true` and carry the same passive state: ready, «CLI no encontrada.» or «Sin sesión.» (the T2 reasons, no
isolation sentence any more). DeepSeek uses its existing
readiness check and reports `Sin clave.` when unavailable. The free function
`capabilities(None|Some)` keeps the unprobed table for clients without a host.

## Routing compatibility

- Auto still selects ready DeepSeek, otherwise AGY. It never selects Claude/OpenAI.
- Explicit DeepSeek/AGY preserve their existing one-step fallback to each other,
  provider input budgets and cancellation/oversize no-hop behavior.
- An explicit `claude`/`openai` choice with fallback off returns its own error (a tool-use discard included) without
  dispatching anything else. With fallback on, a failure permits only one attempt at the legacy
  auto target: ready DeepSeek, otherwise AGY. That attempt cannot recursively
  fall back. `EngineUse.fell_back_from` identifies the CLI engine and
  `reason` carries its fixed sentence, including when the target fails. (Tested: `a_failing_cli_engine_hops_once_to_the_legacy_target_and_a_tool_use_discard_is_a_failure_like_any_other`, `a_wired_cli_engine_answers_when_chosen_and_never_when_auto_decides`.)
- Cancellation or an oversized prompt does not cause a CLI engine to hop.
- Saving a choice updates the next-turn selection; an existing sticky provider
  remains first for the current turn. `EngineInfo.effective` is routing selection,
  not proof that the provider is available or currently running.

## Turn-scoped routing

AETHER captures one routing snapshot at accepted turn entry, before history,
world/quota collection or the first model call. It retains the initial resolved
engine, fallback toggle and eligibility, provider instances and input limits.
Prompt budgeting, subsequent tool steps and the single native-tool reminder
retry all use that snapshot. Successful fallback remains sticky for the turn;
each completion still permits at most one hop with the same prompt.

Saving settings is immediate and audited even while a turn runs. Replacing the
DeepSeek provider also takes effect on the next turn, not halfway through the
current one. AGY's model is immutable per instance; DeepSeek uses a fixed model
constant, so retaining the provider retains its model. Secret values are not
copied: provider execution still consults the live KeyStore, preserving credential
revocation. No additional AGY readiness probe is performed.

`EngineInfo` describes the saved next-turn selection, not the active turn.
Consumers must distinguish that selection from the active provider reported by
AETHER's existing Engine events, including explicit fallback metadata. Serialized
public fields are unchanged. Legacy `complete_engine` calls use the same dispatcher
with a fresh snapshot per call; multi-step AETHER turns share one snapshot.

HUD implementation, interactive commands, CLI authentication diagnostics and
Windows terminal operational validation are not claimed by this stage.

## OS-backed peer user check (T6c3f / U9f; S1/S4/S12)

`PipeStream` privately records its role (server end from `accept`, client end from
`connect`). `verify_peer_user()` reads the peer PID with `GetNamedPipeClientProcessId`
(server) or `GetNamedPipeServerProcessId` (client), queries it with
`ProcessIdentity::query` (which retains a process handle), compares `same_user` with
`ProcessIdentity::current()`, then re-reads the PID from the pipe and requires it unchanged (the pipe records the PID at connect time, so this almost always matches and does not detect PID reuse before the process query).
Any mismatch or OS failure is `PermissionDenied: observer peer rejected`; no PID, SID or
user name is printed. It is designed as the checker for `Session::accept/connect`
(`|s| s.verify_peer_user()`), which runs it before any wire IO.

The private DACL remains the primary gate. This check is defense in depth: it does not make
same-user processes untrusted, and PID-based identity keeps a residual reuse window.

Tests use real local pipes in one process: both roles verify, the Session hello handshake
and a framed JSON roundtrip complete both ways, and a failing checker on either side yields
`PermissionDenied` with the peer reading EOF (no hello). Cross-account and remote peers are
not exercised. Fail-closed after peer disconnect is not asserted: a server end still reports
the client PID after the client closes, and a same-process peer is still alive and same-user,
so `Ok` is the observed result there; it would not be a deterministic rejection.
No daemon, server loop or app startup wiring exists yet (U9g).

## Read-only observer dispatcher (T6c4a / U10; S1/S4/S13)

`observer::api::dispatch(&Request, &Inputs) -> Response` is a pure, synchronous,
transport-independent function over `&EventStore`, `&UsageStore` and a host status
struct. It starts no pipe, thread or server and never mutates a store. Requests
(`type`-tagged, unknown fields rejected): `status`, `events_after {cursor, limit}`,
`usage`, plus `stop` (U11), which `dispatch` only acknowledges with `stopping`; it stops nothing.

- `status` returns `epoch` and `highwater` (the event store's `highwater` cursor from
  `read_page`) and `capture_enabled` (supplied by the host; the stores do not hold it).
  No last-event time is reported because the store does not track one. It also carries, when the observer runs a feed
  worker, the optional `feed` (T6a / S4): the last feed coverage, see "Feed coverage in the TUI" below.
- `events_after` returns the store's `EventPage` unchanged. Events are exactly as
  retained, so text is absent when capture was off; the dispatcher never adds or
  reconstructs it. Continue from `next`, never `highwater`; gaps are reported as the
  store reports them. `limit` 0 or above 256 gives `error: invalid_limit`.
- `usage` returns `UsageStore::all()` plus, when the host has one, `claude_status` (T6c4e6): the observer's latest
  `ClaudeUsageStatus` from a Claude status line report (state, last report time; no token, credential or server
  text). The field is optional both ways: `#[serde(default, skip_serializing_if = "Option::is_none")]`, so a frame
  without it (older observer) decodes as `None`, a `None` is never written, and an older client ignores it. It counts
  toward the byte budget. Hosts report it through `HostFacts { status, claude }` (a bare `HostStatus` converts, so
  `serve` callers that only report the capture flag are unchanged); `dispatch_with` carries it, `dispatch` passes
  `None`. No OAuth, credential or error text.
- Byte budget: a serialized response must be at most `RESPONSE_BUDGET_BYTES`
  (`MAX_FRAME_BYTES` − 64 KiB = 983 040), so it can never poison a session. If a page is
  too large the limit is halved and the page re-read from the same cursor, down to 1
  event. One event over budget is skipped and counted (see below); an over-budget usage list returns `error: response_too_large`;
  events are never truncated.
- Errors carry only a fixed code (`invalid_limit`, `response_too_large`, `internal`)
  and never echo input.

Oversize events (liveness correction): `events` responses carry an always-serialized
`omitted` count. Normal pages report `0`. If a single event alone exceeds the budget,
the response is an empty page whose `next` is the store's cursor just past that event,
with `gap` and `highwater` from the store and `omitted: 1`, so the client continues
from `next` without stalling, duplicating or silently losing the event; event content
is never truncated. `response_too_large` remains only for cases that cannot be advanced,
such as an over-budget `usage` list.

## Serial authenticated server loop (T6c4b / U11; S1/S4/S12)

`observer::server::serve(label, timeout, events, usage, host_status, stop)` (Windows
only) serves the U10 dispatcher over the private pipe. It is a library function: no
binary, capture composition or ownership guard is wired to it yet (U12/U13).

- Serial: one connection at a time. Accept, handshake, every request read and every
  response write share `timeout`, so an idle client holds the server for at most about
  one deadline before it is dropped; a client that sends a request and never reads the reply holds it about two (the reply write, then the best-effort flush in `reset`). Fairness is this bound only.
- `host_status` is called per request, so `capture_enabled` is the host's live value.
- The peer user is verified before the handshake (`Session::accept`); a client that
  fails either is dropped. Nothing is logged and errors carry no request data.
- `stop` is checked between connections and before each request read, so a caller-set stop takes effect within about one `timeout` even with an active client. An
  authenticated `stop` request is acknowledged (`stopping`), sets the flag and ends
  the loop even if the acknowledgement could not be written. A disconnect never stops it.

| Event | Action |
|---|---|
| endpoint creation fails (incl. name already owned) | return the error; never two servers per label |
| accept timeout | keep listening (no reset), re-check stop |
| accept failure (incl. early connect-then-disconnect) | `reset`, 10 ms pause, continue |
| session over (any reason) | drop stream, `reset`, continue |
| `reset` fails 3 times | return the error |
| peer check or handshake failure | drop connection, continue |
| request timeout, EOF, invalid frame, write failure | end that connection only |
| authenticated `stop` | acknowledge, set stop, return `Ok` |

## One reused instance (T6c4b2 / U11b; S1/S4)

The name is owned for the whole server lifetime: `serve` creates the single instance once
(unchanged `FIRST_PIPE_INSTANCE`, owner/DACL `0x00120087`; no second instance, no wider mask)
and reuses it for every connection, so no other process can bind the name in a gap between
connections (the same-user squatting that made `serve` fail with `PermissionDenied` in U11).
Cross-user squatting is not tested; same-user processes remain trusted.

- `accept(&mut self, timeout)` returns a stream owning a duplicate of the instance. Peer
  checks work on the duplicate. Dropping the stream only closes the duplicate: the connection
  and the name stay until `reset`.
- `reset(&mut self)` calls `DisconnectNamedPipe` so the instance can listen again; the client
  then reads EOF/broken pipe. `reset` is idempotent (an already-disconnected pipe, os error 233, is success) and its cancel is re-issued every 5 ms until the flush returns, so even a zero deadline cannot hang it. Because disconnect discards bytes the client has not read, it
  first waits (best effort, at most the last accept deadline, on a helper thread cancelled with
  `CancelIoEx`) in `FlushFileBuffers` for the client to read the server's last write (e.g. the
  `stopping` ack). Both `accept` and `reset` fail with `observer pipe connection still open`
  while the previous stream is alive (an `Arc` lease the stream holds), so a disconnect cannot
  race a live stream; every stream operation drains its IO before returning, so nothing is
  pending on a dropped duplicate.
- Observed: an accept `TimedOut` leaves the instance listening (a client can connect and a
  later `accept` returns it) so no reset is needed; after `reset` the instance only listens
  once `accept` runs.
- A client arriving while a connection is active (or between `reset` and the next `accept`)
  gets `ERROR_PIPE_BUSY` and is served via `WaitNamedPipe` after the current client leaves,
  within its own connect deadline. Order among several waiting clients is not guaranteed.
- Failure handling: accept error other than timeout (e.g. `ERROR_NO_DATA` from a client that
  connected and left) triggers `reset` plus a 10 ms pause; `reset` failing is retried 3 times
  (10 ms apart), then `serve` returns that error instead of spinning.

## Standalone observer process (T6c4c / U12; S1/S18)

Windows-only binary `aether-observer --data-root <absolute path>` (`src/bin/aether-observer.rs`,
entry `observer::cli`). Exactly that flag and one absolute value are accepted; anything else
(missing, relative, unknown or repeated flag) is a usage error and creates nothing. A valid start
creates only a 0-byte `observer.lock` in the existing root (the ownership guard file). There is no
default root. The directory must already exist; it is never created. On other platforms the binary
prints `unsupported platform` and exits 1.

Order: arguments, `DataRoot`, `Ownership::try_acquire`, headless capture (see U13b below), `serve`,
then workers/collector joined, stores and Memory dropped, and the guard released last. Ownership
precedes the pipe, so one root cannot have two servers.

| Exit | Meaning | Message (stderr) |
|---|---|---|
| 0 | stopped by an authenticated `Stop` | none |
| 1 | runtime error | `cannot open the observer data root` / `cannot bind the collector port` / `observer server failed` |
| 2 | usage error | `usage: aether-observer --data-root <absolute path>` / `data root must be absolute` |
| 3 | another observer owns the root | `observer already running for this data root` |

Pipe label: `v1-` + lowercase 16-digit hex FNV-1a 64-bit (offset `0xcbf29ce484222325`, prime
`0x100000001b3`) over the root as given: the UTF-16 code units of the path, each as two
little-endian bytes. This is identity derivation, not security: peers are authenticated by user
check. Different spellings of one directory (case, trailing `\`, `..`) give different labels; the
ownership lock still allows a single observer per directory.

## Desktop takes the ownership guard (T6c4d1 / U13a; S1/S4)

> **Histórico:** La aplicación de escritorio Tauri fue eliminada posteriormente (ver `odd/tasks/eliminar-ui-escritorio.md`). Hoy `aether-tui` es el único cliente.

Desktop setup order: resolve `app_data_dir` (unchanged) → `DataRoot` → `observer::startup::decide`
(`create_dir_all`, then `Ownership::try_acquire` on `observer.lock`) → open Memory at the same
path → `observer::capture::start`. The guard lives in `AppState` and is dropped only after
the native workers are joined at exit (the OS also releases it if the process dies).

- `Own`: behavior is unchanged (same collector bind, Memory path and workers). A `capture::start`
  failure, such as a busy collector port, still fails desktop setup; this unit does not change that.
- `ObservedElsewhere`: no collector, tailer/Pi/AGY/Codex/OpenCode watchers, pollers or feed worker are
  started. Memory is still opened for the UI: it creates no capture owner, and the feed worker does not
  run. The other writer, `backfill_session` (it replays through the live sink into Memory and
  verification), is refused with code `observed_elsewhere` and the same fixed text via
  `startup::require_owner`; the Tauri command itself is not unit-tested, the helper is. The existing `collector_address` command returns the fixed
  text `observador activo en otro proceso` instead of an address; no new UI. Quota and
  coverage stay empty/unknown, never invented.
- `decide` IO error (root cannot be created, lock IO failure): reported on stderr and the desktop
  keeps its previous unguarded behavior, so a broken lock file cannot make Radar unusable. In that
  case the exclusion with an observer is not guaranteed.

Known gaps recorded, not fixed here:

- A2: the lock-error `eprintln!` is invisible in release builds (`windows_subsystem = "windows"`), so
  the unguarded fallback is not user-visible yet.
- A3: if `AppState` is dropped without `ExitRequested`, the guard may release before detached
  joins finish.
- A4: `verify::runtime::prepare` sweeps scratch at startup even when observed elsewhere.
- Cross-process proof lives in `observer::startup` unit tests (self-exec of the test binary): `decide`
  is `pub(crate)`, so `tests/observer_process.rs` cannot reach it without widening visibility.

Not yet done (U14): a desktop read-only client mirror and the client-side launch of the observer. The Tauri setup is not unit-testable; `decide`, guard lifetime and the idle
handles are covered by `observer::startup` tests and the wiring by `cargo build`.

## Headless capture and persistence (T6c4d2 / U13b; S1/S4/S18, decisions D5/D6)

`observer::headless::Headless::start` runs after the guard and composes only capture and
persistence. Nothing here emits to a UI; there is no notifier, away log, monitor, verification
scheduler, Jarvis/AETHER/Backend and no provider credential read (the DeepSeek key reader lives in
`Backend`, which is not built).

- Memory: `Memory::open(root.memory_path())`, the same call as the desktop, with no pragma or journal
  change. If it cannot open, capture continues without persistence and stderr says
  `local memory unavailable; capturing without persistence`.
- Sink: `EventStore` (capacity 5000, as the desktop) → `GentleSessions::note` (Claude origin
  routing) → `Memory::observe`. Usage goes only to the shared `UsageStore`.
- Workers started: collector (default `127.0.0.1:47821`, bound before any producer), Claude
  transcript tailer, Pi watcher, AGY and Codex watchers, and the digest feed when Memory opened (its
  first pass waits 30 s). The feed gets `NativeSources::with_stores` built from the configured roots
  (`headless::feed_sources`, via `capture::start_with_feed`): OpenCode is stubbed, so it reads only
  those local roots and spawns no provider CLI. The default feed that `capture::start` (desktop, `None`)
  keeps does spawn `opencode api GET` about every 60 s; an earlier version of this section wrongly
  claimed the feed needed no CLI, which was fixed here.
- Workers excluded with the existing `capture::Inputs::offline = true` switch: OpenCode watcher, AGY
  usage, Codex usage and Claude OAuth usage pollers. OpenCode usage is off by its own constant; no
  monitor ticker is passed.
- `capture_text` is `true`, the desktop's constant (`lib.rs`); `Status.capture_enabled` reads that
  flag on every request.
- A collector bind failure exits 1 with `cannot bind the collector port`, starts no producer and
  releases the guard.
- Stop: after `serve` returns, collector/readers/native workers are signalled, then joined (collector,
  readers, native workers), then stores and Memory drop, then the guard.
- DB sharing: Memory keeps its rollback journal and `busy_timeout` 2000; with the observer owning the
  root, the desktop (observed elsewhere) only opens it for the UI. Multi-process write contention is
  unmeasured and persistence still swallows write errors.
- Tests inject `headless::Config` (ephemeral address, temp roots). The process test that starts a
  capturing binary is `#[ignore]`d because it would bind the real port and read real roots.

## Session writes under a shared database (T6c4d3 / U13c; S4/S13, finding F2)

The observer and the desktop write the same `radar_memory.db`. A deferred transaction that reads and then
writes cannot wait: SQLite does not run the busy handler on a read-to-write upgrade, so `observe(SessionEnd)`
failed at once while the other process held the write lock, and the error was discarded.

- `Memory::flush` and the agent-digest insert now begin `IMMEDIATE`, so they wait up to `busy_timeout` (2000 ms)
  for the write lock before reading anything. Without contention nothing changes: same rows, no extra wait.
- A flush that still fails (lock held longer than the timeout, or any error) is counted in the monotonic
  `Memory::write_failures()` and stays pending in memory (status, close time, timestamp). Every later flush
  point (a `TurnEnd` or `SessionEnd` of any session) retries all pending sessions with their latest accumulated
  state, and a successful write clears the entry. Non-closing events never block on retries.
- Limits: at most one pending entry per tracked session, so growth is bounded by `MAX_TRACKED` (400). When a
  session is evicted from the tracked map its pending write is dropped with it; a session that ended during a
  long outage and gets no later flush point stays unwritten until one arrives (or the process exits).
  Errors are counted, never printed, so no SQL text with user data leaks.
- Audit of transactions (file:line before this change): read-then-write: `persistence.rs` flush (SELECT then
  INSERT), `agent_digest.rs:120` (EXISTS then INSERT), `ledger.rs:38` (COUNT/SELECT then INSERT),
  `verify_config.rs:82` (SELECT then INSERT). Write-first: `persistence.rs` set_settings/engine/residency/notify/
  aether_add_root (audit INSERT first), `agent_feed.rs:94`, `verify_receipts.rs:103`.
  Left as is: `ledger.rs` and `verify_config.rs` are user-driven desktop actions that return an error to the
  caller instead of swallowing it, and they are not observation data.
- Retry bound: a closing event flushes its own session first, then the other pending ones, and the pass stops
  at the first failure (a held lock would make the rest wait out the timeout too). One event therefore waits
  for the lock at most once (about `busy_timeout`, 2 s), not once per pending session. The failure is counted
  once per failed attempt; entries not reached stay pending and are retried by the next closing event.
- `write_failures()` is counted but not yet shown anywhere; it is to be surfaced in the observer Status with the client work (U14).

## Mirror state machine (T6c4e1 / U14a-1; S1/S4)

`observer::mirror::Mirror` is the pure, I/O-free logic a client drives to keep a local `EventStore` in step with
the observer. It has no pipe, thread, timer or clock (the caller passes `now_ms`) and is not wired anywhere yet.

- Loop: `next_request()` → `EventsAfter { cursor, limit: 128 }` → transport → `apply(response, now_ms)`, or
  `on_transport_error(kind, now_ms)` when nothing arrived. The caller waits `retry_delay_ms()` after a failure.
- `Outcome`: if `clear_store`, clear the local store first; then push `events` in order (store and fan-out);
  `omitted` and `counters` are for reporting.
- Gap rules: `RetentionLoss` is applied (the page resumes at the oldest retained record), counts one loss and
  shows `Gap` until the next page without a gap. `EpochMismatch`, `FutureCursor`, a page whose epoch differs from
  the held cursor, or a gapless page whose `next` is behind the cursor is a reset: the page's events and omitted
  count are discarded (the refetch from `None` re-delivers them), the cursor becomes `None`, `clear_store` is
  set, one epoch reset is counted and status is `Gap` until a page without a gap. `omitted` is added to a total,
  never stalls the cursor.
- Errors: `Response::Error` and unexpected variants (`Status`/`Usage`/`Stopping`) change only counters and status;
  the cursor is untouched. Unexpected variants are `Rejected` (protocol violation).
- Status: `NotConnected` (initial) → `Live{at_ms}` / `Gap{at_ms,cause}` after a successful page; `ObserverBusy`,
  `ObserverUnavailable`, `Rejected`, `Disconnected` (Broken) from transport errors; `ObserverError` from an
  error response. Any failure leaves a live state; `Live` is only produced by a successful page.
- Backoff: `min(30 000, 500 · 2^(n-1))` ms for n consecutive failures (500, 1000, 2000, 4000, 8000, 16000,
  30000…), 0 when healthy; deterministic, no jitter. The failure count resets on any successful Events response,
  including a reset page, but not on error responses. `last_ok_at_ms()` keeps the caller time of that last success
  across failures (freshness for the UI).
- Trust: the mirror trusts the real store's page invariants (monotonic `next`, ordered events); it does not
  validate them beyond the epoch/cursor checks above.

## Mirror transport (T6c4e2 / U14a-2; S1/S4)

`observer::mirror::transport` (Windows only) is the one-shot pipe client for the mirror. Still unwired: no thread,
loop or timer; the caller paces polls with `retry_delay_ms()`.

- `poll_once(label, &mut mirror, timeout, now_ms) -> PollResult`: connect by label → `Session::connect` with
  `verify_peer_user` → write `mirror.next_request()` → read one response → drop the connection. `Applied(Outcome)`
  carries `mirror.apply(..)`'s effects (an observer error response is applied too); `Failed(kind)` means
  `mirror.on_transport_error(kind, now_ms)` was already called.
- `query(label, Query::{Status,Usage}, timeout)` is the same exchange for read-only requests. The generic exchange is private and `Query` has no stop variant, so this module cannot send `Stop`:
  the mirror never stops the observer.
- The connection never outlives the call, so the serial observer is held for about one round trip. `timeout`
  bounds the connect and the exchange (see the time bound below).
- Error mapping (kinds only; no PID, SID, payload or OS text is exposed):

  | Where | Cause | Kind |
  |---|---|---|
  | connect | `NotFound` (no pipe); any other OS error | `Unavailable` |
  | connect | `TimedOut` (pipe busy until the deadline) | `Busy` |
  | connect | `PermissionDenied` (owner/DACL squatter); `InvalidInput` (bad label) | `Rejected` |
  | peer check / hello | `PermissionDenied`; `InvalidData` | `Rejected` |
  | request write / response read | any error, EOF, timeout or undecodable frame | `Broken` |

  The hello exchange maps every failure to `InvalidData`, so a peer that vanishes or stalls during the handshake
  also reads as `Rejected`; after the handshake the same causes read as `Broken`.
- Observed (tests, real pipes): a missing pipe fails in well under 1 ms; a busy poll returns `Busy` after the
  timeout (300 ms in the test) and the server serves normally once the holder leaves; a stopped server is
  `Unavailable` on the next poll; a server that drops after reading the request is `Broken`.
- Time bound (`T` = timeout): connect waits at most `T` for a busy pipe; then handshake, request and response share
  one IO deadline of `T` (a wrapper stream refuses every read/write after it passes). `PipeStream` cannot shorten
  its per-operation deadline, so an operation begun just before the deadline may run up to `T` more: total at
  most `3T` plus scheduling noise, however slowly a peer drips bytes. Measured with `T` = 300 ms and a peer
  dripping 1 byte per 150 ms: 301 ms in the response and 301 ms inside the hello (before the fix: 4.22 s, only
  ended by the drip stopping). A deadline hit inside the hello reads `Rejected`.
- A peer that vanishes, stalls or times out during the hello reads `Rejected` (the session collapses handshake
  failures), so a crashing or restarting observer can show `Rejected` briefly; backoff is the same as for `Broken`.
  After the hello the same causes read `Broken`.

## Mirrored delivery without persistence (T6c4e3 / U14a-3; S4/S13)

`observer::state::State` now hands out two sinks over the same fan-out:

| Sink | Used by | Stages |
|---|---|---|
| `sink` | the capture owner (desktop in `Own`, unchanged) | store push → Gentle sessions → monitor → notifier → away → verify → scheduler → `Memory::observe` → UI event |
| `mirrored` | the desktop in client mode, for events read from the observer | the same stages in the same order, **without** `Memory::observe` |

The observer already wrote every mirrored event to the shared database. Calling
`Memory::observe` again would write the same session rows twice. Passing no `Memory` is not
an option, because verification still reads receipts through it.

The choice is two named sinks, not a flag at each call site, so client wiring cannot skip
persistence on owned events by accident.

No stage depends on rows `Memory::observe` wrote for the same event:
- Verification reads events from the in-memory `EventStore`.
- `on_receipt` reads only receipts that verification itself inserted.

Not wired yet: client mode keeps the inert handles from U13a until T6c4e4.

### Stale mirrored events and the client loop (T6c4e4a / U14a-4a; S1/S4)

The first poll from no cursor (and the poll after an epoch reset) delivers the observer's whole retained backlog.
`mirrored` therefore pushes an event older than `notify::FRESH_MS` (60 s at delivery) to the store and emits it to
the UI, and skips every other stage: the stages drop old events by age anyway, and the monitor's inference marker
would otherwise silence a session before its age check. `sink` (owner) is unchanged.

`observer::mirror::client::Client` (Windows only, still unwired) is one thread looping `transport::poll_once` and
calling injected callbacks: `clear()` first when the outcome says `clear_store`, then `deliver(event)` per event in
order, then `report(&Report)` after every poll (status, counters, last ok time, consecutive failures).

| Constant | Value | Meaning |
|---|---|---|
| `POLL_TIMEOUT` | 500 ms | transport `T`; one poll takes at most `3T` = 1.5 s |
| `INTERVAL` | 1000 ms | wait after a healthy, non-full poll |
| `SLICE` | 50 ms | longest sleep before the stop flag is checked |

A full page (`PAGE_LIMIT`) or the first store reset in a row is followed by an immediate poll (catch-up); a second consecutive reset waits `INTERVAL`; after a failure the wait is
`Mirror::retry_delay_ms`. `stop()` only sets a flag; `join()` returns within `3 * POLL_TIMEOUT` plus one `SLICE` plus one callback (the flag is also checked between the events of a page)
(plus the callbacks' time for a page already received). `Drop` signals but does not join. The client never sends a
stop request to the observer.

A panic in `deliver`, `clear` or `report` ends the loop for good: the cursor already advanced, so polling on would
skip events. `is_finished()` becomes true and `join()` returns `Err`. A best-effort final `Report` carries
`ended: Some(End::Panicked)` (skipped if `report` itself panicked); a normal stop publishes `End::Stopped`. The
`status` of a final report describes the last poll, never a live link. Hosts must treat `ended.is_some()` as "no
longer mirroring".

### Desktop client mode is wired (T6c4e4b / U14a-4b; S1/S4)

When the desktop finds the data root held by an observer (`Startup::ObservedElsewhere`), it still starts no capture, and now
also starts `observer::startup::start_mirror`: a mirror `Client` on the pipe label `cli::label(data_root)` (the same
root spelling the observer uses; another spelling is a different label). Mirrored events go through `State::mirrored`
(the whole fan-out, no `Memory::observe`); an epoch reset calls `EventStore::clear()`; each `Report` replaces the latest
one in `AppState.mirror_report` (no UI event yet: status surface is T6c4e5). Owner mode starts no client.

Shutdown (`ExitRequested`): the client is taken and `stop()`ped with the other early stop signals; the helper thread
joins native workers (if any), then the client (bounded, see above; a callback panic is logged without its text), then
drops the ownership guard, `SHUTDOWN.finished()` and `app.exit`. The UI thread never joins.

Still without a source in client mode (T6c4e5, D7): live Pi frames only. `claude-usage-status` now comes from the observer
(see "Claude status in client mode"); `opencode-usage` is disabled by its own constant. A desktop that is `ObservedElsewhere` because another *desktop* holds the lock has no pipe server, so the status
honestly stays `ObserverUnavailable`.

### Usage in client mode (T6c4e4c2 / U14a-4c2; S1/S4/S18)

In client mode the desktop also runs two usage pieces, both only while it is open:

- **Local producers.** `observer::capture::start_usage(offline, usage_sink, oauth_callback)` with the same `offline`
  flag, the same `State::usage_sink` (notifier, away log, `usage-update`) and the same OAuth callback (merges into
  `claude_usage_status`, emits `claude-usage-status`) that owner mode hands to `capture::start`. Codex, AGY and Claude
  OAuth therefore poll as they do for an owner; `offline` starts none of them. Owner mode is unchanged (`NativeWorkers`
  keeps the handles).
- **Observer merge.** `observer::startup::start_usage_mirror(root, sink, store, on_status)` starts `mirror::UsageMirror`
  (Windows only): one thread, first query immediately, then every `USAGE_INTERVAL` (10 s; usage moves in minutes) it asks
  `transport::query(cli::label(root), Query::Usage, POLL_TIMEOUT)` and feeds the *normal* usage sink only the entries whose
  `updated_ms` is strictly newer than the local `UsageStore` entry for the same agent (no local entry: fed). An unchanged
  entry is never fed twice (no repeated alerts) and a fresher local entry (the desktop's own OAuth/Codex/AGY) is never
  overwritten: the newest wins, like arrival order in owner mode. A failed query is skipped until the next round without
  a signal; the event mirror's `Report` already shows the connection state. The observer's usage holds in practice only
  the Claude status line, since the observer runs offline.

Shutdown (`ExitRequested`): both handles are taken and `stop()`ped early (non-blocking). The helper thread then joins, in
order: native workers (if any), the usage producers, the usage merge, the event mirror client; after that it drops the
ownership guard, `SHUTDOWN.finished()` and `app.exit`. The producers end before the merge because they feed the same sink.
`UsageMirror::join` is bounded by one query in flight (`3 * POLL_TIMEOUT`) plus one 50 ms slice plus one sink call; a sink
panic ends the thread and `join` returns `Err` (logged without the payload). Dropping signals without joining. The UI
thread never joins.

Still without a source (T6c4e5, D7): live Pi frames only (`opencode-usage` is disabled by its own constant).

### Claude status in client mode (T6c4e6 / D7; S1/S4/S18)

The observer keeps the latest `ClaudeUsageStatus` its collector produced (`Headless` slot, replaced on every status line
report, never merged) and sends it as `claude_status` with `usage`. `UsageMirror` hands it to an injected
`ClaudeStatusSink` the first time one arrives and again only when it differs by value from the last one delivered; a
response without one calls nothing. In `lib.rs` client mode that sink merges into `claude_usage_status` and emits
`claude-usage-status` like the owner path.

Merge rule (`observer::startup::merge_observer_claude_status`): the observer reports only the status line half (it runs
offline, so its `oauth` is always `None`). The observer's `state` and `last_received_ms` replace the local ones only when
`observed.last_received_ms >= local.last_received_ms` (`None` is oldest; both `None` applies); an older observer report
keeps the local pair unchanged (A2: a fresher local OAuth success is never rolled back). The local
`oauth` (the desktop's own OAuth poller, `with_oauth`) is kept and the observer's `oauth` is ignored. A later local OAuth
poll folds into the merged value as usual, so neither side erases the other. Owner mode is unchanged (its `status_sink`
still replaces the whole value). `ClaudeUsageStatus`, `OauthState`, `OauthStatus` and `ClaudeUsageState` gained
`Deserialize`; the JSON the desktop emits is pinned by a test.

Verifier notes (T6c4e6):

- **A2.** The timestamp guard above is the parent's decision.
- **A3.** After a status line report, client mode keeps the local `oauth`, whereas the owner's `status_sink` clears it
  (`received` sets `oauth: None`). Intended: in client mode the OAuth poller is the desktop's own.
- **A4.** An oversize usage list returns `error: response_too_large` for the whole response, so the status is dropped
  with it until the list fits again.

Known limits of the usage merge (verifier advisories, no code change; the status surface is T6c4e5):

- **A1, read-then-feed window.** `is_newer` reads the store and the sink writes afterwards. A newer local entry written in
  between can be replaced by the older observer entry until the next poll corrects it.
- **A2, backwards clock step.** The comparison uses `updated_ms` wall-clock values, so a clock moved backwards makes new
  entries look older and delays feeding until their time passes the held one.
- **A3, sink panic.** A panic in the sink ends the merge thread; nothing is shown until exit, when `join` logs it.

### Observation status surface (T6c4e5a; S1/S4/S10)

The desktop tells its UI how much of the observation it can vouch for. The backend only: the badge, list clearing and
the Pi notice are T6c4e5b. Everything is fixed words and numbers; no OS error text, path, PID or SID ever reaches it.

**Command `observer_status`** returns an `ObserverView` (camelCase, every key always present, `null` when absent):

```json
{ "mode": "client",
  "mirror": { "status": "live", "atMs": 5000, "gapCause": null, "endedReason": null, "lastOkAtMs": 5000,
              "consecutiveFailures": 0, "eventsApplied": 12, "omitted": 0, "retentionLosses": 0, "epochResets": 0 },
  "usageMergeRunning": true,
  "observer": { "captureEnabled": true, "writeFailures": 0 } }
```

Owner and unguarded are static: `{"mode":"owner","mirror":null,"usageMergeRunning":null,"observer":null}`.

| Field | Meaning |
|---|---|
| `mode: owner` | This process holds the capture guard and captures itself. |
| `mode: client` | Another process owns capture; this one mirrors its observer. |
| `mode: unguarded` | The guard could not be taken (`observer.lock` errored, or there is no data root): capture runs without any ownership claim, as before the guard existed. The view says so instead of pretending ownership. |
| `mirror.status` | `notConnected` nothing exchanged yet; `live` the last poll succeeded (`atMs`); `gap` it succeeded but history was lost (`atMs` and `gapCause`: `retentionLoss`, `epochMismatch` or `futureCursor`); `busy` another client holds the observer's single pipe instance; `unavailable` no observer running; `rejected` peer or handshake refusal; `disconnected` IO failure mid-exchange; `observerError` the observer answered with an error code. |
| `mirror.endedReason` | Only on the final report: `stopped` or `panicked`. `status` then describes the last poll, not a live link. A mirror thread found dead without its final report (its report callback panicked) reads `panicked`. |
| `mirror.lastOkAtMs` and counters | `lastOkAtMs` survives failures; the counters are the mirror's (`omitted` events too large for one frame, `retentionLosses`, `epochResets`). |
| `usageMergeRunning` | Client only: whether the usage merge thread is alive (it ends for good if its sink panics). |
| `observer` | Client only: the observer's latest `Status` answer, last known while it is unreachable; `null` before the first. `writeFailures` is its database write-failure count (`Memory::write_failures`), `null` for an older observer or one without a database. |

**Events**

| Event | Payload | When |
|---|---|---|
| `observer://status` | `ObserverView` | Once at setup, then only when the view changes by value (`status_view::Dedupe`), checked once per mirror poll and once per status fetch. `atMs` and `lastOkAtMs` are not compared (they move on every healthy poll), so they refresh with the next real change or through the command. |
| `radar://events-reset` | `{ "reason": "observerRestarted" }` | Client mode, when the observer's epoch changed (restart, clear): emitted after the local store was emptied and before the events delivered again, so the UI drops its list. The owner's `clear_events` command is unchanged and emits nothing. |

**Wire change.** `Response::Status` gained optional `write_failures` (serde default, skipped when `None`, like
`claude_status`); an old frame decodes and an old reader ignores it. `HostFacts` carries it from the headless observer
(`Memory::write_failures()`, `None` without a database) to `dispatch_with`. The client fetches it with `Query::Status`
inside the existing usage merge round (every 10 s, only after the usage query was answered), so no new thread exists and
the stop bound is unchanged; the latest value sits in a poison-safe slot. Every slot in this surface is read and written
with `unwrap_or_else(PoisonError::into_inner)`.

### Feed coverage in the TUI (T6a; S4, decision 3 "enviarla por el canal del observador")

The feed worker lives only in the observer process (`capture::start_with_feed`, when Memory opened), so the terminal
could not see its coverage (`Inputs.feed` was `None`). The coverage now rides the same channel as everything else:

- **Wire.** `Response::Status` gained optional `feed: [{source, session, actor?, status}]` (serde default, skipped
  when `None`; `Response` does not deny unknown fields, so an older client ignores it, and a frame without it decodes as
  absent). `source` is `claude|codex|pi|opencode|agy`, `status` is `complete|partial|limited|stalled|unavailable`; the
  failure text of an `unavailable` stream never crosses the wire. `None` = the observer has no feed worker or predates
  the field; `Some([])` = the worker has not finished a pass.
- **Bounds.** At most 256 streams (`feed_wire::MAX_STREAMS`, applied by the observer and again by the client), session
  and actor ids stripped of control characters and cut at 128 characters, unknown sources/statuses skipped. A `Status`
  that still exceeded `RESPONSE_BUDGET_BYTES` would be sent without `feed` (the bound makes that unreachable).
- **Locks.** The host hands `dispatch_with` the `CoverageSnapshot` handle (`HostFacts.feed`); the lock is held only to
  copy the vector, before the frame is serialized or written. The client decodes first and then replaces its own
  snapshot under a brief lock (`UsageMirror::start_with_feed`, `FeedSink`); no lock is held across IPC.
- **Cadence.** None added: it is read in the usage merge round's existing `Status` query (every 10 s). A reply without
  `feed` leaves the last received coverage untouched.
- **Client.** `tui::observer::Session::chat_feed()` is the snapshot the chat passes to `Backend` as `Inputs.feed`
  (`assistant::open_with_feed`), so `digestCoverage` and `agent_status` coverage in `aether-tui` is built by the very same
  `aether/coverage.rs` as in the desktop. Empty or never received reads `status: null`, `observedStreams: 0` («sin datos»),
  never zero failures. The terminal starts no feed worker and writes no feed cursor. Digest rows were already readable
  through the shared database; only live coverage was missing.

**Pi live frames have no client-mode source (D7).** `pi-live-event` frames are produced only by the process that owns the
collector, and the protocol has no frame for them, so a client-mode desktop shows completed events only. This is an
accepted gap, not a bug; T6c4e5b states it in the live panel.

Publishing is atomic (`status_view::Dedupe::publish`): the view is computed, compared and emitted under the dedupe lock,
so the mirror thread and the usage merge thread cannot leave the UI on an older view while the dedupe holds the newer
one. Lock order: dedupe, then the host's slots (every slot read copies out and drops its guard; no slot writer holds a
guard while publishing, and nothing called from `compute` or `emit` takes the dedupe lock).

Notes for the UI (T6c4e5b), from verification:

- **A2, observer facts have no age.** While the observer is unreachable, `observer` keeps the last known values; read it
  together with `mirror.status` (a `live` mirror vouches for it, `unavailable`/`busy` does not).
- **A3, `eventsApplied` emits.** Each change of the counter is a view change, so during activity `observer://status` can
  fire up to about once per second.
- **A4, `atMs` is the last-change time.** The event's `atMs`/`lastOkAtMs` are those of the last view that changed, not of
  the last poll; a UI that shows freshness must call `observer_status` periodically. A mirror hung inside `deliver` still
  reads `live`, because no report is produced while it hangs.

#### The UI side (T6c4e5b; S1/S4/S10)

A chip in the header bar (`#observer-status`, `ui/app.js` `observerBadge`) shows only in `client` and `unguarded` mode; in
`owner` mode it is hidden. Its text is a fixed table, the `title` holds the detail, and any word the UI does not know reads
"Estado desconocido" (raw backend strings never reach the DOM).

| Condition | Text |
|---|---|
| `unguarded` | Captura sin propietario |
| `endedReason` `stopped` / `panicked` (wins over `status`) | Observación detenida / Observación caída |
| `live` or `gap` with `lastOkAtMs` older than 15 s | Sin confirmar (A4: a hung mirror still reads `live`) |
| `live` / `gap` / `busy` / `unavailable` | Observador conectado / Historial incompleto / Observador ocupado / Sin observador |
| `rejected` / `disconnected` / `observerError` / `notConnected` | Conexión rechazada / Conexión perdida / Error del observador / Conectando… |

The title adds, when relevant: the age of the last observation, "Eventos omitidos", "Pérdidas de historial", "Reinicios del
observador", "Fallos de escritura del observador" (also paints the chip with the warning colour), "Uso del observador sin
actualizar", and (A2) "Datos del observador posiblemente desactualizados" when observer facts exist but the link is not
live and recent.

**Launch outcome (T6c5c2).** `launch` says how this window came to its role. In `owner` mode the chip stays hidden unless
the shared observer could not start or is switched off:

| mode + `launch` | Chip | Title |
|---|---|---|
| owner + `fallback` | Captura local (sin observador), warning colour | the shared observer could not start, this window captures alone and observation stops when it closes; plus "Motivo: no se pudo lanzar el proceso" (`spawnFailed`) / "el observador terminó al iniciar" (`exitedEarly`) / "el observador no respondió a tiempo" (`notReady`) / "desconocido" |
| owner + `disabled` | Captura local, neutral | La observación compartida está desactivada (AGENT_RADAR_OBSERVER=inprocess). |
| owner + `null` / `launched` / `joined` / unknown | hidden | — |
| client + `launched` / `joined` | unchanged | adds "Observador iniciado por esta ventana" / "Observador ya en ejecución" |
| client + `fallback` with `notReady` | unchanged | adds "El observador no respondió al iniciar." |

Unknown outcome or reason words never reach the DOM. "Estado desconocido" remains only for an unknown `mode`.

**Data flow.** `observer_status` is invoked once at start and on `observer://status`; in client mode it is invoked again
every 10 s (an answer that raced a pushed event is dropped). The age and the 15 s threshold are re-evaluated by the
500 ms interval (`drawObserver`), without asking the backend. `radar://events-reset` calls the UI's local reset only,
never `clear_events`. The Pi live panel (`ui/pi-sessions.js`) reads the same command and event and, in client mode,
says "En modo cliente no hay eventos Pi en vivo; solo se muestran los completados." (D7).

## Same-exe observer entry (T6c5a / D8; S1/S18)

`agent-radar --observer --data-root <absolute root>` runs the headless observer from the packaged executable, with no
second binary and no installer change. `main.rs` checks the first argument in this order, each branch before any Tauri,
window, tray or collector start: `--terminal-host` → `--observer` (`agent_radar_lib::OBSERVER_FLAG`) → desktop `run()`.
The remaining arguments go unconverted (`OsString`) to `observer::cli::main`, the same code as `aether-observer`: same
parsing, messages (still prefixed `aether-observer:`) and exit codes (0 stopped, 1 runtime, 2 usage, 3 already running).
Release builds use the Windows GUI subsystem, so the messages are only visible from a debug build or a redirected launch.

`observer::exe_copy::ensure_copy(exe, data_root)` copies the running exe to
`<data_root>\bin\agent-radar-observer-<hash>.exe` once per build (an existing copy of the right length is never rewritten; a truncated one is replaced through a unique temp file and rename, and a wrong file that cannot be replaced is an error) and returns that
path, so updates are not blocked by a running observer. `<hash>` is 12 hex digits of FNV-1a over exe size and modified
time, the same identity as the terminal host's `host_copy_name` minus its protocol version; both must keep agreeing on
"one copy per build". Cleanup: other `agent-radar-observer-*.exe` files are removed after the copy; a copy still running
stays locked and is skipped silently. `agent-radar-host-*` copies are never touched. `observer::launch` (below) is what starts it.

## Observer launch module (T6c5b / D5, D8; S1/S4/S18)

`observer::launch::launch(root, spawner, probe, clock, timing) -> Outcome` starts the observer when none runs. It is
Windows-only; the desktop calls it at startup since T6c5c1 (see "Desktop launches the observer"). Sequence: `Ownership::try_acquire` as a probe, guard dropped at once
(holding `observer.lock` would make the child exit 3); a held lock means no spawn, only polling; otherwise
`ProcessSpawner` runs `exe_copy::ensure_copy` and `terminal::win::spawn_detached` with `--observer --data-root <root>`
(root OsString as spelled, cwd = root, full environment), then the probe is polled every 100 ms up to 10 s. The real probe
(`pipe_probe`) is one read-only `Query::Status` (500 ms bound) on `cli::label(root)`; a launch can overrun the deadline by
one probe. A running child is never waited on or killed.

| Outcome | When |
|---|---|
| `Running` | we spawned it and the pipe answered |
| `AlreadyRunning` | lock held before spawning, or our child exited 3 (lost the race), and the pipe answers |
| `Failed(SpawnFailed)` | copy or process creation failed; the probe is not polled |
| `Failed(ExitedEarly(code))` | child exited with any code but 3 (0 included) before the pipe answered |
| `Failed(NotReady)` | deadline passed (also: lock held or exit 3 but no pipe) |

Timing: the readiness deadline starts after the spawner returns, so the total bound is copy time + `DEADLINE` + one `PROBE_TIMEOUT`. The child's handle comes from `spawn_detached_with_handle` (the same `CreateProcessW` call as `spawn_detached`, which now wraps it); exit is detected by a zero-timeout `WaitForSingleObject` and only then `GetExitCodeProcess`, so a child that dies before the first check keeps its code and a real exit code of 259 is reported.

Caller contract (T6c5c): `Running` and `AlreadyRunning` both mean "an observer for this root answers" and must be treated the same. `NotReady` may mean the lock is held by something without a pipe (e.g. an in-process owner): the caller decides through its own `Ownership` attempt.

## Desktop launches the observer (T6c5c1 / D5, D8; S1/S4)

> **Histórico:** La aplicación de escritorio fue eliminada posteriormente; hoy `aether-tui` lanza o se une al observador.

Desktop setup now plans startup with `observer::startup::plan(root, launcher, decide, opt_out)` instead of calling `decide`
directly. The launcher (`startup::launch_real` = `launch::launch` with `ProcessSpawner`, `pipe_probe`, `SystemClock`,
`Timing::DEFAULT`) always runs before `decide`; the plan holds no ownership guard while it runs (the launch module probes the
lock and drops it, or the child would exit 3). Everything after the plan is unchanged: capture starts only for an owner, a
client starts the mirror and usage mirror, and the exit path never stops the observer (D5).

| Situation | Role (view `mode`) | `launch` in the view | Capture here |
|---|---|---|---|
| `AGENT_RADAR_OBSERVER=inprocess` (opt-out), root free | owner | `{outcome: disabled, reason: null}` | yes (guard held) |
| opt-out, root held by another process | client | `disabled` | no |
| opt-out, lock error | unguarded | `disabled` | yes, no guard |
| launcher `Running` (we started the observer) | client | `launched` | no |
| launcher `AlreadyRunning` (one already answers) | client | `joined` | no |
| launch failed, root free | owner (fallback) | `{outcome: fallback, reason: spawnFailed \| exitedEarly \| notReady}` | yes (guard held; dies with the desktop) |
| launch failed, root held but nothing answers | client | `fallback` / `notReady` (the mirror status says it is not connected) | no |
| launch failed, lock error | unguarded | `fallback` + the reason | yes, no guard |
| no data root | unguarded | `null` | yes, no guard |

`Running` and `AlreadyRunning` are treated the same (L122). On opt-out the launcher is never called; on a successful launch
`decide` is never called. The reason words map from `launch::Reason`: `SpawnFailed` → `spawnFailed`, `ExitedEarly(_)` →
`exitedEarly` (the exit code is dropped), `NotReady` → `notReady`. A fallback owner is mode `owner` plus `launch`; there is no new
mode word. `ObserverView` gains `launch: null | { outcome, reason }` (fixed words, always present, `null` when absent). `launch` is constant for the whole run (decided once at setup), so it never
causes a status transition by itself; it is part of the deduplicated view. `launched` means this desktop's launch saw an observer answer; another client may have won the start race (L122 A3). The visible UI warning for the fallback is T6c5c2.

**Blocking bound.** Setup blocks while the launcher runs: typically ~250 ms; on failure at most the exe copy time + 10 s
(`launch::DEADLINE`) + one 0.5 s probe (`launch::PROBE_TIMEOUT`). In that worst case the window appears late.

**Env var.** `AGENT_RADAR_OBSERVER=inprocess` (exact value, read once at setup) restores today's behavior: no launch, the desktop
captures in-process if the root is free. Any other value or none launches. Intended for development (running in-process without an observer copy). Non-Windows builds have no launcher and always behave as the opt-out (`startup::plan_in_process`).

## Explicit "Detener observador" (T6c5d; S4/S10 groundwork, D8 q4)

Closing the desktop never stops the shared observer (D5); the only way to stop it is this
explicit, audited action.

- **One sender.** `observer::control::stop(label, timeout)` is the only code in the product that
  sends `Request::Stop`. The mirror transport has no stop path (`Query` is Status/Usage only);
  a source-level test fails if `Request::Stop` appears outside `control.rs`, `api.rs`
  (definition/dispatch) and `server.rs` (handling), tests aside. It uses the mirror's
  authenticated path (`PipeStream::connect` + `Session::connect` with the peer-user check) under
  the same total-deadline idea (at most about 3x the timeout). `Stopping` is success.
- **Fixed words, never OS text:** `unavailable` (no observer), `busy` (instance held),
  `rejected` (peer/handshake refused, squatter), `broken` (IO failure, hang-up),
  `unexpected` (any answer but `Stopping`).
- **Command `observer_stop`** (async, blocking work in `spawn_blocking`, 2 s timeout): only in
  `client` mode. In owner/unguarded mode it returns `not_client` and does nothing (no connection,
  no audit row): there the capture is the window itself. The label is `cli::label` of the same
  data root. On success it publishes the observer status; the mirror reports `unavailable` on
  its next poll (nothing is faked).
- **Audit** (existing `Memory::audit_insert`/`audit_update_status`, unchanged): fail closed like
  other supervised actions, so without an audit log nothing is stopped (`audit_unavailable`).
  One row per attempt, written `pending` before the stop and then updated:
  `action_kind = "observer_stop"`, `target_session = NULL`, `payload = "{}"`,
  `approved_by_user = 1`, `execution_status = "ok"` or `"failed:<word>"`.
- **UI:** a "Detener observador" button next to the observer chip, shown only for a client whose
  mirror is `live` or `gap`. It asks "¿Detener el observador compartido? La observación se
  detendrá para todas las ventanas hasta que vuelvas a abrir la app." (Detener / Conservar), then
  invokes `observer_stop`. Result: "Observador detenido", or "No se pudo detener el observador
  (<motivo>)" with a fixed Spanish reason per word (unknown words read "error desconocido";
  raw strings are never shown). The result stays 8 s.
- **Approval and meaning of `ok`.** `approved_by_user = 1` is asserted by the caller after the UI
  confirm, as other commands do; the backend cannot see the dialog. `ok` means the observer
  acknowledged `Stop` (`Stopping`), not that it has already exited: the control can reappear
  until the mirror's next failed poll reports the observer unavailable.
- **Structural guard.** The source scan tokenizes each file (comments dropped) and catches
  `Request::Stop` with any spacing, `Request as X` aliases, braced imports and `Request::*` /
  `api::*` globs followed by a bare `Stop {`; the allowlist is keyed on full paths under `src/`.

## Standalone TUI (T7a; S14/S18, D9)

`aether-tui` is a separate console binary (`src/bin/aether-tui.rs` → `agent_radar_lib::run_tui()`,
module `src/tui/`). It is not bundled in the installer and has no `windows_subsystem` attribute.
Dependencies (D9): `ratatui 0.30` (crossterm backend only, default features off) and `crossterm 0.29`;
`cargo tree -i crossterm` shows a single crossterm shared by both.

**Run:** `cargo run --bin aether-tui` (needs an interactive terminal).

**Today it does only this:** draws one frame, the title `AETHER` and the status line `sin lectura`
(S13: no data is never an invented bar), redraws on terminal resize, and exits on `q` or `Ctrl+C`.
There is no observer connection, no AETHER and no data panel yet (T8+). Nothing is printed on stdout
outside the TUI.

**Keys (S14).** Only key *presses* count (Windows also reports releases). `Ctrl+C` always quits.
A bare `q` quits only when no input has focus; T7a has no input, so it always quits, and the
decision is the pure helper `tui::is_quit(key, input_focus)`. The real keyboard state machine is T7b.

**Not a terminal.** If stdin or stdout is not a terminal (pipes, CI) the binary prints
`aether-tui needs an interactive terminal` on stderr and exits `2` before touching raw mode or the
alternate screen, so it can never hang a test run. Exit codes: `0` quit, `1` terminal/IO error, `2` no terminal.

**Terminal guard guarantees** (`src/tui/guard.rs`, behind a small `Term` trait tested with a recording fake):

- `Guard::enter` enables raw mode → alternate screen → hidden cursor → mouse capture (T18b; nothing else). A failing step
  rolls back only what was already enabled, in reverse, and uninstalls the panic hook.
- Drop restores in reverse (mouse capture off → show cursor → leave alternate screen → raw mode off), on normal quit, error and panic alike; every step is
  attempted even if one fails, and restoring twice is a no-op.
- A panic hook is installed before entering: a panic on the thread that entered the guard restores the
  terminal first and then calls the previous hook, so the panic message prints on the normal screen. A
  panic on any other thread (a turn worker, the observer, a caught document-parser panic) only reaches
  the previous hook: it never disables raw mode or mouse capture under the live TUI. On normal exit the
  previous hook is put back. If the guard is dropped while unwinding, `set_hook` is not allowed, so the
  (inert, idempotent) hook stays installed; the process is ending anyway.
- Not covered: a hard kill (`TerminateProcess`, power loss) cannot run any restore code.

### T7a correction round (independent verification)

- **Exit codes:** `0` quit, `1` terminal/IO error **or failed terminal restore**, `2` no interactive terminal.
  The normal path calls `Guard::restore()` explicitly (`tui::finish`); if it fails, the binary prints
  `aether-tui could not restore the terminal` on stderr, after the restore attempt, and exits `1`
  (a failed restore wins over a body error). `Drop` remains the safety net for panics and early returns.
- **A2, outside the guarantee:** Ctrl+Break, closing the console window, or killing the process end it
  without running the guard. S14 promises restoration only for `q`, Ctrl+C and panics. A console-control
  handler is a possible follow-up.
- **A3:** `run_tui` is exported from the shared lib, so the `staticlib` artifact grows. The desktop
  executable does not link ratatui.
- **A5:** the mio `log` feature is now enabled in the desktop build (through crossterm); no behaviour effect.

## Keys and layout (T7b; S10 routing, S13, S14, S15)

Pure logic in `tui/keys.rs` (state machine) and `tui/layout.rs` (rects), wired into the loop in
`tui.rs`. Still no observer connection, no AETHER and no data: every panel says «sin lectura».

**Key events.** Only `Press` counts; `Release` is ignored. `Repeat` is honored only for Up/Down in
navigation and in the modal, and for characters, Backspace, Delete, Left and Right while typing
(holding a key types); a repeated `q`, Enter or Esc never fires twice. Ctrl+C is `Quit` everywhere.
(Superseded: Ctrl+C now needs a second press, and pastes keep their line breaks or become chips; see «Input editor»
and «Ctrl+C and Ctrl+D» below.)

**Input in bursts (tui-five-adjustments S4).** The loop no longer draws a frame after every key. After an action that
changes the screen it reads again with a zero wait (`next_event(Duration::ZERO)`), so every key already queued, from a
fast typist or from a paste that Windows Terminal delivers as keystrokes, is handled first and one frame shows them
all; a key never waits behind a redraw, and the HUD, the mirror and the chat are refreshed with that frame. An Enter
in the input with more text already queued behind it (`text_follows`, which looks past key releases) is a line break of
such a paste: it types a space and sends nothing. An Enter with nothing queued behind it sends the line as before.

| Context | Key | Action |
|---|---|---|
| any | Ctrl+C | `Quit` |
| navigation | `q` | `Quit` |
| navigation | `j` / Down, `k` / Up | `Move(Down)` / `Move(Up)`; just out of the input with Esc, Down / Up are `ChatScroll(LineDown)` / `ChatScroll(LineUp)` until a radar key |
| navigation | Enter | `Select` (on a project header it folds the group, S20). With «Riel · Órbita» the loop turns a `Select` on an agent into `OpenTerminal`: Enter opens its hosted terminal |
| navigation, classic interface | `o`, `O` | `OpenTerminal` (the pane) and `OpenRawTerminal` (the raw full-screen passthrough) |
| navigation, «Riel · Órbita» | `o` or `O`, with or without Shift | `Window(Overview)`: the detail of the selected agent as the floating sheet, on its overview; from an open window, back to the overview. Matched by the character, so Shift and Caps Lock change nothing |
| navigation, «Riel · Órbita» | Esc | `Window(Back)`: closes the detail `o` left on its overview (nothing when it is not open) |
| navigation | Space or Tab | `ToggleGroup`: fold or unfold the project group of the selected line (S20; Tab no longer focuses the input) |
| navigation | `i` | `FocusInput` |
| navigation | `:` | `FocusInput` in command mode, input empty |
| navigation | `m` | `OpenProviderModal` (modal state set; the modal itself is T10) |
| navigation | `1` `2` `3` `4`, `0` | `Window(Open(..))`: the Subagentes, Actividad, Archivos and Mensaje windows of the detail panel, and its «Sesión» sheet (detail windows, S4) |
| navigation, a detail window open | Esc | `Window(Back)`: one level back (sheet, list, overview) and nothing else: the chat is not told, so a running turn keeps running |
| navigation, a detail window open | `j` / Down, `k` / Up, PageDown / PageUp, Enter | `Window(Step(..))`, `Window(Page(..))`, `Window(Enter)`: they act on the window, not on the radar or the chat |
| input | any printable char (`q j k m :`, `ñ`, `é`, Shift+letter → uppercase) | typed, `Redraw` |
| input | Backspace, Delete, Left, Right, Home, End | edit / move cursor, `Redraw` |
| input | Enter | `Submit(text)`, or `Command(text)` in command mode (text without `:`) |
| input | Esc | `LeaveInput` (with the command preview shown: it hides the preview first, `Redraw`; a second Esc leaves) |
| input, preview shown | Up / Down, Tab | choose the previous / next suggestion (clamped); Tab completes the chosen command into the input. Enter does the same while the word is not a command yet (T1, S7), and runs the line otherwise. `Redraw`; any other key keeps its meaning (T21b, S28) |
| modal | `j` / Down, `k` / Up | `ModalMove(Down)` / `ModalMove(Up)` |
| modal | Enter | `ModalChoose` (modal stays open until its owner calls `close_modal`, T10) |
| modal | Esc or `q` | `ModalClose` (`q` closes the modal, it does not quit) |

**Focus rules (S14).** In input focus no printable character is ever a shortcut: Space is typed, Tab inserts nothing and neither folds a group (S20).
Alt/Ctrl combinations other than Ctrl+C do nothing and never insert text — except Ctrl+Alt on a
character in input, which Windows uses to report AltGr (`@` on Spanish layouts) and therefore types.
Enter on blank text sends nothing. After a send the input is cleared and focus stays in the input.
A command ends command mode (the next Enter is a plain submit). Esc keeps a plain draft for later;
`:` parks the draft, starts an empty command and Esc/Enter bring the draft back, dropping the command.

**Layout (S15, S23).** HUD is one row at the top and the input one row at the bottom in every layout.
The chat comes first, the detail next and the radar last (chat-libre-segundo-plano S3: «lo escencial es SIEMPRE el chat, luego el detalle de los agentes, y poder tambien ver los agentes en el radar (pero no tanto espacio como ahora)»).
Width ≥ 100: AETHER is the right column of the whole body (70 of 120 columns, all 38 rows at 120×40); the left column (`layout::side_width`: 42 % of the width, between 42 and 64 columns) stacks the radar, as tall as its list (`layout::Fit`, measured right before each frame by `sync_fit`: at least 4 rows, at most 3/10 of the body, past that it scrolls), the `Cuotas` panel, as tall as its rows (its full layout when that fits a quarter of the body, else its three compact rows), and the detail, which takes the rest (25 rows at 120×40 with a short list).
Width < 100: radar (as tall as its list, at most a quarter of what the quota band leaves), quota band, detail, AETHER stacked, full width; the quota band is 5 rows from 20 body rows (else a fifth of the body, at least 1), the detail takes 45 % of the rest and AETHER the remainder. The Hilo panel is gone (S22). Below 20 columns or 6 rows one «terminal demasiado pequeño» area
replaces everything. Rects never overlap or leave the area, for every size (swept 1×1 to 300×100).

**Paste decision.** Bracketed paste is **not** enabled in the guard: crossterm's Windows console
backend does not support it (enabling it would fail on Windows), so there is nothing to restore and
the guard's order is unchanged. `State::paste` is implemented and wired for `Event::Paste` (control
characters, newlines included, stripped; ignored outside input focus and in the modal), and pasted
text on Windows already arrives as ordinary key events, typed under the same rules.

## Observer client (T8a; S1/S4, decisions D5 and L128)

`aether-tui` is a **client** of the shared observer, like the desktop in client mode. It may launch the
observer (D5), but it never captures in-process: no ownership guard is kept, no Memory is opened, there
is no notifier, verification, away log or fan-out, and no local usage producers. Everything it will show
arrives through the observer's protocol into local `EventStore` / `UsageStore` slots.

**Data root without Tauri (`tui/root.rs`).** Windows: `SHGetKnownFolderPath(FOLDERID_RoamingAppData, 0, null)`
(raw FFI like `observer/windows_security.rs`; the returned buffer is freed with `CoTaskMemFree`, also on
failure) joined with the identifier `dev.diegocortes.agentradar`. Why this equals the desktop's
`app_data_dir()` byte for byte: in Tauri 2.12.5 it is `dirs::data_dir().join(identifier)` unless
`appDirectoriesOverride` is configured (`tauri-2.12.5/src/path/desktop.rs:251-256` in the cargo registry), and
on Windows `dirs::data_dir()` is that same known folder. No canonicalization, case folding or trailing
separator, because the pipe label hashes the exact spelling. The constant is not trusted: one test reads
`src-tauri/tauri.conf.json` (`include_str!`) and asserts it equals `identifier`; another asserts no key
containing `override` exists anywhere in the config and no platform config file (`tauri.windows.conf.json`,
`tauri.conf.json5`, `Tauri.toml`) exists. Limit: a `TAURI_CONFIG` environment merge at desktop build time
is not visible to these tests. Failure to resolve prints one fixed line and exits 1.

**Launch or join (`tui/observer.rs`).** `start(root, launcher)` calls the launcher **only** and never
`startup::decide`: the terminal takes no `observer.lock` and creates no folder. Why: after a failed launch a
slow observer may still be starting; if the terminal held the lock even briefly, that observer would exit with
code 3 and nobody would capture (measured by the verifier: 98 orphaned observers in 2460 rounds with `decide`).
Launch field mapping: `Running` → `launched`; `AlreadyRunning` → `joined`; `Failed(SpawnFailed | ExitedEarly | NotReady)`
→ `fallback` with that actual reason. In every case the terminal is a client: the mirror `Client` and the
`UsageMirror` keep polling, so an observer that appears later is picked up, and the HUD shows the reason in fixed
words meanwhile. The mirrors are the desktop's (`start_mirror`, `start_usage_mirror`) over the plain `event_sink` /
`usage_sink` into local stores; the Claude status and the observer facts go to local slots; the latest mirror
`Report` is kept. `Session::snapshot()` (events, usage, Claude status, report and an `ObserverView`) is for
rendering the panels (T8b/T8c); `Session::status()` returns only the `ObserverView` (report, facts, launch) and is
what the 250 ms HUD tick reads, so a quiet terminal never clones the event store. The ignored stress
`a_slow_child_is_never_orphaned_by_the_tui` replays the race.

**Launch wait (choice).** The launch blocks (typically ~250 ms; worst case exe copy + 10 s + one 0.5 s probe).
It runs in the foreground **before** the alternate screen, after the interactive-terminal check (so piped runs
and CI never launch anything). Only if it exceeds 500 ms, one fixed line goes to stderr:
`aether-tui: esperando al observador…`. A background thread with a "Conectando…" first frame was rejected (the
first frame would depend on a race and a second thread would outlive the setup). A fast launch prints nothing.

**Stop.** `shutdown(session, guard, body)` takes the session by value, runs the body, stops the session (joins both
workers) and only then restores the terminal; `Drop` does the same during a panic unwind. A test with a fake session
and terminal pins the order stop → restore and that the session is gone when `shutdown` returns. The bound is the
mirrors' own: one poll or query in flight (≤ 3 × 500 ms) plus one 50 ms slice plus one callback.

**HUD line.** The observer status word, with the fixed words of the desktop badge
(`observerBadge`, `ui/app.js:2597-2655`), ported over the serialized `ObserverView`; after a failed launch
` · Motivo: <reason>` is appended. Since T19a it is drawn inside the telemetry bar, as a status chip and, when it says more than the chip, beside it (see
«Celestial Obsidian look»); as plain text it is still `AETHER — <word>` (`HudModel::line`). Panels still say «sin
lectura» (data rendering is T8b/T8c). The loop wakes every 250 ms and redraws only if the HUD text changed.

| Source | Word |
|---|---|
| mirror `live` / `gap` | Observador conectado / Historial incompleto |
| `busy` / `unavailable` | Observador ocupado / Sin observador |
| `rejected` / `disconnected` / `observerError` | Conexión rechazada / Conexión perdida / Error del observador |
| `notConnected` (or no report yet) | Conectando… |
| live/gap with last success > 15 s ago | Sin confirmar |
| ended `stopped` / `panicked` | Observación detenida / Observación caída |
| launch fallback reason `spawnFailed` / `exitedEarly` / `notReady` | no se pudo lanzar el proceso / el observador terminó al iniciar / el observador no respondió a tiempo |
| owner fallback / disabled / unguarded (desktop-only modes, ported for parity) | Captura local (sin observador) / Captura local / Captura sin propietario |
| anything else | Estado desconocido |

Unverified: a real launch from the terminal (a valid root binds 127.0.0.1:47821 and captures real sessions) and the
interactive console; both need the user's manual run.

## HUD from real data (T8b, T17a; S4, S13, S23)

The HUD has **one row** (`layout::HUD_ROWS = 1`, was two until T17a). `tui/hud.rs` holds the model, whose plain text is
`AETHER — <observer word>` (the T8a mapping), followed by the stale-build warning when the joined observer runs another
build (S22), and `hud::bar`, which draws it as the telemetry bar (T19a: the warning is bold amber beside the word; the
terminal clips what does not fit). The word and the warning are byte-identical to before; the usage strip that was row 2 moved to
the quota panel (next section). One row also frees a line of the body: at the 20×6 minimum the body is 4 rows, one for each of
four stacked panels, so the 1×1..300×100 sweep still tiles exactly.

`HudModel` still carries the quota panel's data (`HudModel::quota`): the 250 ms tick compares whole models with the one on screen
and redraws only on change (the displayed reset clock stays fixed until the local date or window state changes, or a new reset is reported). `Session::hud()` reads only `status()`, the
(few-entry) usage store and the Claude slot, never the event store. Tests read a `#[cfg(test)]` `segments` field (one plain
summary per provider) so the session tests keep a text view of the model.

**Staleness.** The desktop has **no age rule for `PlanUsage`**: `STALE_MS` (`ui/app.js:24`) is for sessions. Its only marker is
an expired window (`resetsAt <= now`), shown by the quota panel as «reiniciado». Whether the observer still vouches for the data
is the HUD row (`Sin confirmar`, `Conexión perdida`…); no extra age rule is invented.

**Never shown, and why.** No invented numbers or bars (S13). Codex and Antigravity read «sin lectura» because the terminal runs
**no local usage producers** (L128) and the observer's `Usage` carries only what it has; OpenCode is not a quota agent.
**DeepSeek's balance** is the one reading the terminal fetches itself (T20f, S27; see «After the redesign»): the observer's
`Usage` reply holds plan windows, not money. With no key stored it is not shown at all, as on the desktop.

## Choosing the quotas, and OpenCode Go (`odd/tasks/cuotas-configurables-opencode-go.md`; S1, S2)

**Choosing (S1).** `/cuotas` lists the quotas on screen and the hidden ones; `/cuotas quitar <nombre>` (or `ocultar`)
takes one off and `/cuotas agregar <nombre>` (or `mostrar`, `añadir`) brings it back; `todas` names every one. A name
is a quota's drawn name or one of its other words (`antigravity`/`agy`, `opencode go`/`go`, a direct API's id or label),
whatever the case, accents, hyphens and blanks. The choice applies from the next frame to the right column of
«Riel · Órbita», its one-line form over the chat and the classic `Cuotas` panel, and is saved in `tui-settings.json`
(`{"hidden_quotas": ["codex"]}`; an empty list removes the key, an id this build does not know is kept). A choice that
cannot be saved holds for the session and the chat says so. Hiding only changes the board: readings, low-quota alerts
and AETHER's quota brief are unchanged. `tui/quota/shown.rs` holds the set; the HUD applies it last (`HudModel::shown`).

**OpenCode Go (S2).** The subscription documents one usage endpoint (https://opencode.ai/docs/go/):
`GET https://opencode.ai/inference/go/v1/usage` with `Authorization: Bearer <oc_sk_ key>`, answering
`usage.{rolling,weekly,monthly}.{status,percent,resetsAt}`. `opencode_go_usage.rs` asks it (no redirects, 64 KiB cap,
10 s timeout, only that host) and turns the three meters into the batteries `5h`, `Sem` and `Mes`, each with its reset;
a missing or malformed meter makes the whole answer «respuesta inesperada», never a zero. 401 reads «clave rechazada»,
403 (`EntitlementError`) «la clave no tiene OpenCode Go», no key «sin clave: /key opencode-go». The key is saved with
`/key opencode-go` in the OS credential store (account `opencode-go-api-key`, audit kind `opencode_go_key`), read by a
background thread every minute (a good answer is reused for two minutes; a saved key forces a read), and never while
`AETHER_OFFLINE=1`. OpenCode's own sign-in is not read: its `auth.json` holds no `oc_sk_` key for Go.

## Quota panel (T17a; S23, S13)

`⚡ Cuotas` is its own rounded box (`tui/quota.rs`), one block per provider (Claude, Codex, Antigravity, the HUD's order and the
desktop's `QUOTA_AGENTS`, `ui/app.js:13`) with one battery per window. It mirrors the desktop's `usageRow`
(`ui/app.js:1278-1305`) and `usageCards` (`:1403-1445`):

| Rule | Desktop | Terminal |
|---|---|---|
| Fill | the bar is the **used** percent, clamped 0–100 (`:1280-1286`) | eighth blocks (`▏▎▍▌▋▊▉█`) over a track (a background colour): `(used% × cells × 8 + 50) / 100` eighths of the rounded percent, at least one for any use; up to 16 cells, so 128 steps (T19b, S26) |
| Number | `Math.round(used)` and `100 − round` «restante» (`:1287`, `:1295`) | «58% restante» (halves up like `Math.round`), the percents right-aligned in one column |
| Colour | `pct >= 90` red, `>= 70` amber, else the brand hue (`:1282`, `ui/app.css:304-305`) | by what is **left** (S26): emerald above 30 %, amber from 30 % to 10 %, ruby below 10 % (the same 70/90 % used, except that exactly 10 % left is still amber). The fill deepens towards its start; the percent is bold in the same hue. The brand hue stays on the provider's name |
| Expired window | `resetsAt <= now`: 0 %, «reiniciado» (`:1279-1280`, `:1295`) | full bar (nothing used) and «reiniciado», no future reset clock |
| Reset | `reinicia en <fmtIn>` while in the future (`:1292`, `fmtIn` `:1176-1182`) | Provider-reported `reinicia a las 14:05`, or `reinicia el 23/01 14:05` on a different local day, right-aligned. Missing or invalid times get no clock. |
| Label | `winLabel` / `stripLabel` (`:1262-1275`, `:1449-1452`) | `5h`, `Sem` (10 080 min), `Nd`, `Nm`, else the label; words cleaned like the regexes |
| No windows | `usageCards` copy (`:1427-1433`) | «sin lectura» (S13) and, for Claude, the reason on the next row: OAuth hint (`claudeOauthHint`, `:1385-1401`, only while waiting) or «Esperando la línea de estado» / «No se informaron límites de cuota» / «Esperando a Claude…» |

A window without a finite percent reads «sin lectura» with no bar; an agent with an empty window list counts as absent. The
plan name (`PlanUsage::plan`) follows the provider name in a neutral pill when the usage carries one. Every digit comes from a `PlanUsage` field or the
Claude status (property tests over random inputs); a provider without a reading never gets a bar.

**Layout.** Wide (≥ 100 columns): `Cuotas` sits in the left column under the radar, as wide as it (42 % of the width, 42 to
64 columns) and as tall as its rows: the full layout when it fits a quarter of the body, else one compact row per provider
(chat-libre-segundo-plano S3). Opening the chat keeps that same rectangle (tui-five-adjustments S2), so it neither squeezes
nor reshapes it: it draws the same lines. Stacked (< 100): radar, quota, detail, AETHER top to bottom; the quota band is 5 rows (borders + one compact row per
provider) from 20 body rows, below that a fifth of the body (at least one row, in which case it shows what fits, Claude first).
The radar is as tall as its list in both (at 80×40 at most 8 rows); a longer list scrolls and its border says «↓ más».

**Columns and narrow panels (T19b).** Each battery is exactly one row, never wrapped, and every battery of the panel shares one
set of columns (`Quota::columns`): label, bar, percent, reset time, so they line up across providers. The bar takes what is
left, up to 16 cells. The wording gives way to keep a bar of at least 8 cells, in this order: (1) every word,
`58% restante  reinicia a las 14:05`; (2) the reset time shortens, `↻ 14:05`; (3) «restante» goes; (4) the reset time goes
(and «restante» comes back while it fits). Under 8 cells the bar shrinks down to 4, then it is dropped (label and percent) and
at last the text is cut with `…`. Labels are held to 8 cells. When the panel is too short for the full layout (a header and a row per
window, with a blank row between providers when there is room), each provider becomes one compact row, `✻ Claude 5h ████▎ 58% ↻ 14:05  Sem █▎ 88% ↻ 23/01 09:00`
(bars of 10 to 3 cells over their track): keep every window that fits, then fit as many whole clocks as possible by shrinking the bars. Shorter clocks take priority, with ties in window order. Whole trailing windows are dropped behind ` …` only when the windows alone do not fit. An expired
window reads `—` there (the strip's own symbol, `ui/app.js:1495`).

## Radar, selection and detail (T8c, T16b; S4, S13, S14, S22)

`tui/radar.rs` and `tui/last.rs` are pure models over the events the session mirrored (`Session::mirror`); `tui.rs`
holds the `Board` that caches them and draws. Without data every panel still says «sin lectura».

**Classification (S13).** One line per `assistant::session_rows` row; nothing is re-derived from the events. A row is
listed by the callers' own rule (`global_overview`, `assistant.rs:687`): `!ended && now - last_ts <= LIVE_WINDOW_MS` (2 h,
saturating, boundary inclusive). Ended sessions therefore leave the radar, as they leave the assistant's overview.
Format: `<agent> · <project> · <state word> · <age>[ · N herramienta(s) abierta(s)]`, the project being the base name
(`sin proyecto` when unknown), the age `<1 min` / `N min` / `H h MM min`. Sub-agents (`parent`) sit indented under a listed
parent (2 spaces per level, at most 4); a sub-agent whose parent is not listed is top level, and a parent cycle cannot hide
a session. Rows are in `session_rows` order (newest first). A panel narrower than the line clips it (no wrap, so one row
stays one row); the detail panel carries the rest.

| `session_rows` state | Word | Source |
|---|---|---|
| `working` | trabajando | `aether.rs:213` (private closure, sentence form), shortened for a column |
| `running-tool` | ejecutando herramienta | same |
| `waiting-permission` | esperando permiso | same |
| `waiting-answer` | esperando tu respuesta | the turn ended with a question for the user, or a question tool (`AskUserQuestion`, `ExitPlanMode`, `request_user_input`) waits; needs the user, never «finished» |
| `idle` | en reposo | same |
| `interrupted` | interrumpida | the user stopped the turn (Claude Code «[Request interrupted by user», Codex `turn_aborted`, Gentle Shell `aborted`); never «finished» |
| `error` | con error | same |
| `ended` | terminada | new (that closure sends it to «activo»); only reachable in the detail |
| anything else | estado desconocido | neutral, never echoed |

A property test over 300 random event sequences checks that every listed row's word is the table entry of `session_rows`'
own state.

**Loss of observation (S4).** `observer::coverage` reads the serialized view like the HUD badge: `Live` only for status
`live`, no `endedReason`, last success ≤ 15 s (a test proves `Live` ⇔ the badge says «Observador conectado» over 180 views).
Anything else is `Incomplete`; the radar then shows the fixed header «datos posiblemente incompletos: el observador no está
en vivo» (also with no rows). The detail panel's `motivo` keeps three things apart: «terminó: fin de sesión observado»
(a `session.end` was seen), «falló: error observado» (an `error` was seen), and «observación perdida: no se puede confirmar
si sigue activa» (the mirror is not live and the session merely looked active). A session that was observed ending or failing
keeps that fact even when the mirror is later lost; its `observación:` line says «no en vivo, datos posiblemente incompletos».
An idle session reads «turno completado (observado)», one waiting for an answer «el turno terminó con una pregunta para ti
(observado)», an interrupted one «turno interrumpido antes de terminar (observado)», a silent one past the window «sin actividad reciente: no se sabe si
terminó». A closed terminal is never reported as a finished task.

**Selection (S14).** By session id: it survives re-ordering; when the selected id leaves the list the row now at its old
position (clamped to the last row) is selected; moves are clamped (no wrap); the first row is selected when there was none.
`Move(Up/Down)` moves; `Select` (Enter) selects nothing new (the thread panel and its pin went away with S22), and the
detail always follows the selection. Only `Move`/`Select` act, and the key machine emits them in navigation
focus alone (`j`/`k`/Enter typed in the input are text); the loop also checks `focus == Navigation` and no modal before
applying them. Tests drive the real key machine through the loop and the selection.

**Detail.** The facts of a session are still `radar::detail`'s, text unchanged: agente, proyecto, modelo (+ esfuerzo; «sin
lectura» when not reported), inicio, última actividad (+ age), estado, terminada sí/no, herramientas abiertas (count and up to
3 names), observación, motivo. They are no longer listed one under another: the panel of a selected session is a header and
four windows, and the facts sit in the «Sesión» sheet behind the header (see «Detail windows» below). The agent's **last
message** (S22, T16b), which replaced the old Hilo panel, is its Mensaje window:

```
╭ 4  Mensaje ──────────╮
│ hace 3 min           │     its age, muted
│ Listo: las pruebas   │     the end of the message, wrapped to the window, with the Markdown look of the chat
│ pasan.               │
╰──────────────────────╯
```

* *Which message (`tui/last.rs`).* The newest `Kind::Message` with non-empty `text` of the **selected row**, scanning the
  mirrored events backwards and stopping at the first match (the mirror is in arrival order). A radar row is one session
  id (`assistant::session_rows`, `assistant.rs:632`). Claude sub-agents share their parent's session id and carry
  `actor`/`actor_id`; they have no row, so the root row keeps only events with no actor and never shows what its
  sub-agents said. Gentle Shell and Antigravity children have their own session id and row (`hasChildSessions`,
  `ui/app.js:282`): their row matches by that id alone, and the parent never sees the child's messages. The age row names
  the actor when the message has one (`subagent · hace 3 min`).
* *Cost.* No file read, no observer request, no model call: it uses the events the board already holds, only for the
  selected row and only inside `Board::rebuild` (which runs when the mirror, the selection or the 10 s age bucket changed).
  A new message is a change of text, so it redraws; a quiet mirror redraws nothing.
* *Age.* The radar's words (`<1 min`, `N min`, `H h MM min`), from the message's own timestamp.
* *Fit.* The message is wrapped by display cells (spaces break, longer words split, newlines and blank lines kept). When it
  does not fit its window, its **last** rows show (the end of what was said); a panel too small for the windows keeps one
  row for it, the age and the end of its last line. The open Mensaje window holds all of it and scrolls.
* *Sanitizing (`last::sanitize`).* Before anything else sees the text: ANSI escape sequences are dropped (CSI `ESC [ …`,
  string sequences `ESC ] …` ended by BEL or `ESC \`, other `ESC` pairs), then every control character except newline
  (a tab becomes a space; CR and C1 controls are dropped), then at most 4000 characters are kept, **the end** (the newest
  words), and surrounding whitespace is trimmed.
* *Empty states.* No message: `sin mensajes del agente todavía`. A message whose text is absent because capture is off:
  `el texto no se capturó`. Both are dim. A project header selected keeps the project summary and shows no message.
* *Text rule.* The detail panel is the only place the terminal draws `text`, and it draws two things: this message, and
  the task of a sub-agent in the Subagentes window (the brief its parent gave it, which for a child session is its first
  prompt; redacted and capped by the engine, see «Detail windows»). What the user typed to a session of their own is still
  never shown, and every other line carries `detail` (never prompt text: `model.rs`).

The radar keeps its S13 classification, text and cards unchanged; `tui/thread.rs` (the S4 thread) was removed with the panel
and with it the Enter pin on `Selection`.

**AETHER panel (S22, empty until T16c).** The right 55 % of the bottom band is a bordered panel titled `✦ AETHER` that
reads «sin lectura» like any empty panel. It reads nothing, requests nothing and calls no model.

**Refresh.** `Session::mirror(last)` reads the mirror report's counters (`events_applied`, `epoch_resets`,
`retention_losses`) as a change token and the coverage from the status view, and clones the event store (≤ 5000 events) only
when the token differs from the one the board holds; the token is read before the events, so a race repeats a snapshot and
never skips one. The board rebuilds when the token or coverage moved, a selection key was applied, or the 10 s age bucket
turned (ages are shown by the minute, so at most 10 s stale), and the loop redraws only if the resulting text changed.

## Provider modal (T8d, T21a, T9; S10, S17, S28)

`m` (navigation focus), `/model` + Enter, `/provider` + Enter or the aliases `:model` / `:provider` + Enter (exactly those words; `/provider openai`, `/model <name>` and the rest are
answered by the chat panel's note) open the same two-step picker, a centred, bordered list inside the body area.

**Step 1: the provider.** One line per engine, in the order of
`assistant::engine::capabilities` (the fixed table `Assistant::engine_capabilities` also serves, now a `pub(crate)` function
that the method calls with `Some(deepseek_ready)`; desktop JSON is unchanged and pinned by a test):
`auto`, `claude`, `openai`, `deepseek`, `agy`.

**With a chat (T21a).** Each time the modal opens, and after each applied change, the picker is rebuilt from `Panel::provider_state`
(`engine_capabilities()` plus `engine_settings().engine`). It is a local read only: DeepSeek's readiness is one credential-store read
(no network, no CLI spawn), AGY's `readiness()` is never called and nothing is written.

- Availability is detected passively (T2; S8, S9) by `assistant::availability`: files are only stat-ed (`is_file`), never opened, and
  nothing is spawned, written or logged in. Opening the modal creates no file (a test opens it over a temp profile and compares the tree).

  | Row | Detected by | «Disponible» when | Otherwise |
  |---|---|---|---|
  | `deepseek` | the credential-store read the assistant already uses (no network) | a key is stored | «Sin clave.» |
  | `agy` | the executable `agy` on `PATH` or in `%LOCALAPPDATA%\agy\bin` | it is found. No passive session check exists for AGY, so CLI presence is all that is known; a missing login only shows up in the turn | «CLI no encontrada.» |
  | `auto` | what it resolves to: ready DeepSeek, else AGY | that engine is available | AGY's reason |
  | `claude` | `claude` on `PATH`, `~/.local/bin` or `%APPDATA%\npm`; then `$CLAUDE_CONFIG_DIR` or `~/.claude` `.credentials.json` | never selectable (T4 enables it) | «Proveedor deshabilitado: aislamiento no verificado.» + «CLI no encontrada.» / «CLI encontrada, sin sesión.» / «CLI encontrada, con sesión.» |
  | `openai` | `codex` on `PATH`, `%APPDATA%\npm` or `~/.local/bin`; then `$CODEX_HOME` or `~/.codex` `auth.json` | never selectable (T4 enables it) | the same sentences as `claude` |

  The modal never shows «Sin sesión.» alone: claude and openai rows read «… CLI encontrada, sin sesión.» when the CLI is installed but
  its credential/session file is missing («Sin sesión.» is the probe's internal reason; `agy` and DeepSeek have no session check).
  Only executables a provider can run count as «CLI encontrada» (`availability::executables`): `agy.exe` on Windows (exactly what
  the AGY provider spawns; an `agy.cmd` shim or extensionless file does not count), `claude.exe`/`claude.cmd`, `codex.cmd`/`codex.exe`;
  elsewhere the bare name. The AGY readiness check that writes `.agents/agents/radar-summarizer.md` is never called by the modal, and
  Enter probes once per row refresh, not twice.

  Advisory (false «sin sesión»): the probe only sees files. Claude on macOS keeps its login in the keychain, and Codex can be
  configured to keep its login in the OS keyring instead of `auth.json`; both read «sin sesión» although a session exists. The
  keychain/keyring are not queried.
- A disabled row is longer than the others: the modal widens from 64 up to 92 columns when the terminal leaves room for the shadow, else the row is clipped with «…».
- Each row: the icon and the name of the engine, its state after a dot (`●` ready, `○` not checked or missing something, `✕` not available) and how it is billed. The saved engine row carries «✓ actual».
- Enter applies the row under the cursor through `Panel::set_provider` (the audited `set_engine` path of T10: one `engine_settings`
  audit row per change). The rows are rebuilt in the same redraw, so «✓ actual» moves, and the panel's note («Proveedor: … · responde: …»,
  or the fixed refusal of an unknown name) is also written inside the modal under the rows. The modal stays open (Esc or `q` closes it);
  the bottom border shows «Enter elige · /provider <deepseek|auto|agy|claude|openai>». Enter on `claude` or `openai` saves it like the others (T4). A refused or failed change writes nothing and is never shown as applied.
  *(T9: this one-step apply now only happens for `auto`; see below.)*
- Enter on `auto` saves it at once (`Panel::set_provider`, one audited row) and closes the picker: it has no models of its own. Enter on any other provider saves NOTHING: it closes step 1 and opens step 2.
- Unavailable providers can still be chosen (their turn fails with its fixed reason); step 1 shows the reason in the row.

**Step 2: the model (T9, S17).** A second picker titled `Modelo · <provider>` (`Modelo · claude`, `Modelo · agy`, …) lists every model of that provider from the latest shared catalog (or the labeled fallback), one row each: the display name, then its id; «predeterminado» on the default if listed (never on a free-text engine: `local`, the compatible APIs and `opencode` have no default AETHER picks), «✓ actual» on the provider's saved model (`Panel::saved_model`: the stored one, or, for the saved provider with nothing stored, the model it answers with). The cursor starts on the saved model, else on the default (a stored alias such as `opus`, which is not listed, is mapped to its full name, `claude-opus-5-5`, for display only: the cursor starts there, it carries «✓ actual» and the header shows the full name; opening the picker never rewrites the stored row — `models::canonical`). The list scrolls when it is taller than the modal (AGY has 18 models): the window moves only when the cursor leaves it, so the cursor row is always drawn; rows are cut with «…» on narrow terminals and the modal never overflows. The bottom border reads «Enter guarda · Esc vuelve».

- Enter saves provider + model with ONE audited write (`Panel::set_provider_model` → `Assistant::set_engine_and_model` → `Memory::set_engine_and_model`: one immediate transaction, one `engine_settings` audit row), reads both back, closes the picker, and the AETHER header (`✦ AETHER · <provider> · <model>`) and the note (`Proveedor: … · modelo: … · responde: … (desde el próximo turno)`) show them in that same redraw. A refused or failed save writes nothing, never shows as applied, and keeps the step open with the panel's answer inside the modal.
- Esc (or `q`) goes back to step 1 with the cursor on the provider you came from; Esc in step 1 closes. A click outside the modal closes the whole picker. Nothing is saved until a model (or `auto`) is chosen.
- A mouse click on a row moves the cursor to it in either step (Enter chooses), through the window the last frame drew; the wheel moves the cursor.
- While step 2 is open it follows the connection's cached list and status once a second, even after a refresh has finished. New rows keep the search and the selected ID if still visible. Refreshing never saves a choice. Source queries run in the background, not during drawing, and do not start a login.
- A picker opened for a launch (`start_agent`, `dispatch_mission`) never closes by itself: while it is on screen every tick renews the 60 s deadline of its request (`Aether::hold_launch_selection`), so it waits for Enter or Esc. An unseen request (no TUI, or one hidden behind another modal) still expires after 60 s.
- A launch picker chooses the model of the request's program in one step (`Picker::for_launch`): `Modelo de inicio · <program>` lists every model of its catalog, in the catalog's order (bottom border «Enter elige · Esc cancela · Tab filtra · / busca»). The families of the catalog are a filter of that list, never a step (`Filter::families`, 2026-11-28): one line of buttons above the rows (`Head::Groups`: `Familia   todas   sonnet   opus   fable   haiku`; Claude Code: `sonnet`, `opus`, `fable`, `haiku`; Codex: `sol`, `astra`, `terra`, `luna`; Antigravity: each model without its level, `Gemini 4 Neon`…), with `todas` on when the choice opens, so nothing has to be chosen before Enter. Tab / Shift+Tab turn the next / previous button on, wrapping through `todas` (`Action::ModalGroup` → `Picker::cycle_group`); a click on a button turns it on and a click on the one that is on turns it off (`Action::ModalChip` → `Picker::toggle_group`, mapped by `provider::chip_at`). With a family on only its models are drawn, moved over, clicked and chosen, and the modal keeps its size; the filter and the search narrow together. The button that is on is lit on the agent's colour, the others are written in it («todas» muted), with ★ on the family of the recommended model; buttons that do not fit in one line wrap to the next. The families come from the catalog (`assistant::models::family`), never from a list written apart; the models that name none are left by the last button, `sin familia`, and a catalog without any family has no buttons. A model the catalog names is listed by that name with its id beside it. The model the request asked for is marked `✓ solicitado` and starts under the cursor, else the recommended one; when a filter hides the cursor's row the cursor goes to the model asked for, else to the recommended one, else to the first row left. The recommended row ends with a star and what it is recommended for in a few words (`LaunchSelection::brief`: `★ para interfaz`, or `★ recomendado` when nothing is known), at the right edge and in the colour of what is recommended. When the reason does not fit on the row the star stays there and the reason takes a line of its own under it (`Plan::hung`), which belongs to that row for the cursor's background and for a click; in a list that scrolls it stays on the row, cut. Esc cancels the request. Why the request's own choice was dropped, when it was, is drawn above the buttons.
- **Claude Code and Codex launch picker: model, then effort (2026-12-04, `LaunchSelection::efforts`).** `Modelo de inicio · <agente> (1/2)` lists the whole catalog as before; Enter on a model whose catalog confirms levels opens `Esfuerzo de inicio · <agente> (2/2)`: the levels `recommend_agent` gives for that model in `modelEfforts` (`dispatch::models::choices`), then `por defecto`, with the model's own level beside it (`el del modelo: <level>`). The cursor starts on the effort the request asked for (`✓ solicitado`), else on `por defecto`; Enter there chooses (`Panel::choose_launch` with the effort and no profile). A model without levels launches on the first Enter, and Antigravity (the effort is part of its model id) keeps its one step. The line of steps above the rows is `● Modelo › ○ Esfuerzo`, then `✓ <modelo> › ● Esfuerzo`.
- **Gentle Shell launch picker: three steps (`Picker::for_launch` with `LaunchSelection::gentle`).** `Perfil de inicio · Gentle Shell (1/3)` (every saved profile once: its name, the model of its orchestrator and its thinking in columns, with the icon of that model's provider; then `sin perfil`; the recommended profile ends with `★ <para qué>`), `Modelo de inicio · Gentle Shell (2/3)` (the catalog) and `Esfuerzo de inicio · Gentle Shell (3/3)` (the levels of the chosen model, then `por defecto`, with `el del perfil: <thinking>` beside it when the profile has one). The provider is a filter of the profiles, never a step (`Flow::providers_filter`, 2026-11-28): one line of buttons above them (`Proveedor   todos   Claude   Codex   Gemini (Antigravity)   DeepSeek`, each provider in its brand colour, then any other by its own name, then `sin proveedor identificado`; ★ on each button that holds the recommended profile), with `todos` on when the choice opens. Tab / Shift+Tab and a click work as in the other programs' family buttons; with a provider on only the profiles that use it are listed, and `sin perfil` always. The providers of a profile are what the models of its roles say (`GentleLaunchChoice::providers`), never its name; a profile whose models say none is left only by `sin proveedor identificado`. Without saved profiles there are no buttons and the only profile row is `sin perfil`. Above the rows of every step: the line of steps (`● Perfil › ○ Modelo › ○ Esfuerzo`, then `✓ <perfil> › ✓ <modelo> › ● Esfuerzo`: what was chosen, the step that is open, the ones to come) and the buttons of the profile step. The recommended row of each step ends with a star and a few words (what the recommendation is for, or only `recomendado` for a model and an effort) and the one the request asked for is marked `✓ solicitado`; the cursor starts on what was asked for, else on what the profile just chosen brings (its orchestrator's model and thinking, when the request named no model), else on the recommended row. Enter keeps the row and opens the next step (border «Enter sigue · Esc cancela»); on the third it chooses (`Panel::choose_launch` → `Aether::choose_launch`, border «Enter elige · Esc cancela») and one confirmation card follows. Esc cancels the request at any step; a click on a row moves the cursor, a click on the line of steps or outside the picker does nothing. Enter through the three steps launches the preselection. See `docs/aether-dispatch.md`, "Gentle Shell: the launch carries the recommendation, and the user chooses the three".
- **Agent tabs (`LaunchSelection::tabs`).** When the host reports which programs it starts, the launch picker has one tab per agent that can start for the task, in the order of its chain (`router::ranked`: Claude Code, Gentle Shell, Antigravity, Codex, OpenCode, as the kind of work orders them; the console is not an agent). The tab strip follows what the agent is for: each agent with its icon, ★ on the router's first one, the open tab on the pill colour with the heavy part of the rule under it in its brand colour. On a narrow screen the strip shows the tabs around the open one. Under the strip each tab draws its own steps and rows (2026-11-27: the lines that said what the agent is, why it is offered and why the model are no longer drawn; the ★ on the tab and the few words beside the recommended row are the explanation). The picker opens on the agent the request named. ←/→ (or h/l) opens the previous or next tab from its first step, wrapping around (what was picked on the tab left is not kept); the bottom border starts with «←/→ agente». Enter on another tab launches that agent instead (`Aether::choose_launch_for`): its model is checked against that agent's catalog, and the model, effort and profile the request asked for the first agent are dropped.
- **The choice card.** Once the choice is made the conversation shows the «Elección de inicio» card (`Entry::Choice`): one row each for `Agente`, `Modelo` (lit, with the effort in words: `alto`, `medio`…), `Perfil` (when there is one) and `Para qué` (what the agent is for: its task, or `sin tarea`), and «Falta confirmar el inicio» on its lower edge; the confirmation card follows as before. A delegation types only `Lee primero el handoff: <ruta>`, so its card says the delegated objective under `Para qué` and that pointer under `Tarea`; its confirmation card adds a `Para qué (<agente>)` block above the typed task. The launch picker says the same on its first lines (`Para qué: …`, whole up to ten lines, above the agent tabs, on every tab), and a `recommend_agent` row in the chat starts with the request it answers (`para «…» → …`).
- The input row's key legend (`SELECTOR j k mover Enter elegir Esc cerrar`, the same badge in every selection window) reads «Esc cerrar» in step 1 and «Esc volver» in step 2 (where Esc steps back to the providers).

**Without a chat (no database).** The terminal builds no providers and opens no Memory, so DeepSeek's readiness is unchecked: `auto`, `deepseek`
and `agy` read «Disponibilidad no comprobada.» (nothing is probed without a chat) and the modal says «Selección actual: no disponible en la terminal» (never «✓ actual»).
Enter only shows the footer; nothing is saved and no model step opens (there is nothing to save it into).

`j`/`k`/arrows move the cursor (clamped); Ctrl+C still quits. Reopening starts at the first row without the footer or the notice. `/model`, `/login` and
`/key` are not in the modal (`/model <name>` and `/provider <name>` stay text commands; a bare `/effort` opens its own modal, a third mode of this picker: see `/effort`, T6).

**Hidden rows and efforts in step 2 (T4; S1).** When the model list is longer than the window, the top border says which row the cursor is on (`7/18`) and a thumb on the right border shows where the window is; nothing is said when every row fits. A line under the rows lists the efforts of the model under the cursor (`Esfuerzo  low · medium · high · xhigh · max`; AGY has none, each id already carries its level), and the next one says where the list comes from. Tests: `tui/provider/tests.rs`. It is drawn inside the area between the HUD and the input row, so it fits 80×24 and 40×12 (rows are
clipped with «…», the selection copy and the notice wrap).

## Commands and visual identity (T11; S19, S10 updated)

**Command prefix.** `/` is the primary command prefix and `:` a secondary alias. In navigation focus `/` (or `:`) enters
command mode with input focus and the prefix shown in front of the input. In input focus every character is typed
literally (S14, so `a/b` is text); the one routing rule is on Enter: a submitted line whose FIRST character is `/`
(`/provider`) is a command (`Action::Command` without the slash), never a chat message. `hola /provider` and ` /provider`
stay messages; a bare `/` sends nothing. `/provider` opens the modal exactly like `:provider` and `m`.

**Command list (S10).** `/provider` or `/model` (the two-step picker) · `/provider <deepseek|auto|agy|claude|openai>` (audited, reported in the AETHER panel's note) ·
`/key deepseek` (below) · `/login openai` answers how to sign in to Codex (`codex login` in another terminal) and starts nothing; `/model [name]` shows or sets the model of the active provider (below, T3); `/effort [level]` shows or sets its reasoning effort (below, T4); any unknown command is answered with the list of commands (T10c), built from the command table (`tui/commands.rs`).

**Command preview (T21b; S28).** The user asked for «una vista previa de los comandos disponibles, al poner / deberia aparecer
recomendaciones de los comandos que existen». `tui/commands.rs` holds the one table (`COMMANDS`: name, usage, one-line Spanish
description, takes-args); the popup, the unknown-command note and the `key` word of `State::command` all read it, and a test
walks the table through the loop and fails when a listed command is answered by nothing (the unknown note).

| Command | Usage | What it does |
| --- | --- | --- |
| `provider` | `/provider <deepseek\|auto\|agy\|claude\|openai>` | abre el selector de proveedor (alone) or saves the choice |
| `key` | `/key deepseek` | guarda la clave de DeepSeek (secret entry); `/key opencode-go` guarda la de OpenCode Go, solo para su cuota |
| `cuotas` | `/cuotas [agregar\|quitar <nombre>]` | elige qué cuotas se muestran (se guarda) |
| `login` | `/login openai` | inicia sesión con OpenAI (Codex): only says how, Radar never logs in |
| `model` | `/model <nombre>` | elige la mente de AETHER: proveedor y modelo (alone: opens the two-step picker; with a name: sets the active provider's model) |
| `effort` | `/effort <nivel>` | elige el esfuerzo de pensamiento del modelo (alone: opens the effort modal; with a level: sets it; `default`: forgets it) |
| `clear` | `/clear` | limpia el chat y oculta el radar (tui-five-adjustments S3, radar clear): hides every row of the radar with the reversible `/hide` flag (see «`D` clears the whole radar» below), then empties the visible log of this session and puts the view back at the bottom; the stored turns stay and the engine still gives them to the model as context; nothing is sent. Ctrl+L in the input runs exactly `/clear`. The conversation stays on screen while a turn runs or a confirmation waits (`termina o pulsa Ctrl+X antes de /clear`; the radar is still cleared) and without a chat (`Sin chat no hay conversación que limpiar.`); with an argument nothing is done (`Uso: /clear (sin argumentos)`) |

- **When.** The line is a command (plain input whose first character is `/`, or command mode opened with `/` or `:`), the
  input has the focus and neither the provider modal nor the secret entry is open. A bare `/` lists every command; otherwise
  the commands whose name starts with the first word (case-insensitive). No match, no popup: the line is a normal message or an
  unknown command, as before. Once the first word is a complete command followed by a space or argument, the popup is one row
  with its usage (`/provider <deepseek|auto|agy|claude|openai>`); after `/model ` the row also lists the models the active provider accepts (`/model <nombre>  deepseek-flash · deepseek-v4-pro`, T3). `/clear` takes no arguments: Tab or Enter on `/cl` completes it to `/clear` with no space, and Enter runs it.
- **Keys (keys rule 8).** Up/Down choose a suggestion and clamp at both ends (the provider picker's convention); Tab puts the
  chosen command in the input (its name plus a space when it takes arguments; a typed slash is kept, none is added in command
  mode); Esc hides the popup for this line without clearing it (the loop then does not cancel a running turn with that Esc; the
  next Esc leaves input focus without cancelling), and the popup is back on the next line; Enter (T1, S6/S7) depends on the word: while it is
  not a command yet and the list is shown, Enter completes the chosen suggestion exactly like Tab and runs nothing (`/pro` +
  Enter gives `/provider ` and its hint row; `/` + Down + Down + Enter gives `/login `; a bare `/` no longer swallows the line); once
  the word is a command (`/provider`, `/model`, `/key deepseek`, any case) or the popup is hidden, Enter runs the typed line.
  `/model` is completed by Tab or Enter as `/model ` (with the space, waiting for the name) and the next Enter runs it bare, which
  opens the two-step picker (T9; before it showed the current model); the choice is deliberate: a completion never runs by itself, so Enter always shows before it does. Every character stays text (S14): `q`, `i`, `j`, `m` typed after `/` go
  into the input. A click on a suggestion fills the input like Tab and runs nothing.
- **Look.** A bordered list titled «Comandos» (lavender halo, `SURFACE` background, `❯` cursor and the selection tint on the chosen
  row, like the other lists) drawn by `commands::render` at `layout::preview_area`: bottom-left of the area between the HUD and the
  input row, right above the input bar, at most six rows and 64 columns, rows cut with `…`. A short body gets fewer rows; below
  `MIN_WIDTH` columns or with no room for a border and a row nothing is drawn.
- **Mouse.** The popup has hit-test priority over the panels it covers (`mouse` rule 3): a click on a suggestion is
  `PreviewPick(i)`, its frame and the usage hint do nothing, the wheel over it does not scroll the chat. A `/key` with a word no engine
has answers the usage note and changes nothing; a bare `/key` opens its selector (below).

**A bare `/key` (command selectors).** `/key` alone opens the selector of the engines a key can be saved for (`commands::choices`, the fourth mode of the picker, below): DeepSeek, the direct APIs and every keyed compatible engine in the registry's order, then OpenCode Go, each with its state as the provider picker words it. It lists no key and reads none: only whether an engine is ready. Enter on a row runs `/key <motor>` through the key machine (`State::run_choice`), which opens the secret entry below; Esc closes it. Without a chat or its database it is refused before anything is listed («Sin chat no hay dónde guardar la clave.»). A `/key` with a word no engine has, or with more than one word, still answers the usage note and keeps nothing.

**`/key deepseek` (T10b; S9–S11).** `/key deepseek` (or the alias `:key deepseek`) + Enter turns the input bar into a
secret entry: the badge reads `CLAVE`, the prompt `clave de DeepSeek (oculta) ❯ ` and every typed or pasted character
(`Event::Paste` too) goes to a private buffer (`tui/secret.rs`, `Secret`) drawn only as `•` bullets. Enter submits, Esc
cancels and wipes. As it opens, the note says what is asked and how it ends («Escribe o pega la clave de DeepSeek: no se muestra, se valida y se guarda en el almacén del sistema. Enter guarda · Esc cancela.»); Enter with nothing typed keeps the entry open and says «Escribe o pega la clave antes de Enter; Esc cancela. No se guardó nada.», with nothing checked, stored or audited. Guarantees:

- The key is in no `Action` (`SecretStart`, `SecretSubmit` and `KeyRefused` carry nothing; `State::take_secret` hands the
  buffer over), never in the chat, the history, the log, the note, a frame, or a `Debug` string (`Secret` prints
  `Secret(<redacted>)`, not even its length). The buffer is overwritten with zeros and cleared when wiped or dropped.
  A key typed after the command (`/key sk-…`) is dropped by the key machine, never turned into a command.
- On submit the panel checks the format (`deepseek_balance::validate_key`), writes through the existing store
  (`Service::set_key`, the OS credential store in production) and audits through `Memory`: one `deepseek_key` row whose payload is
  only the word `set` (never the key or its length), `pending` before the write and `ok` or `error` after it.
- A bad format, a failed write or an audit that cannot be opened store nothing and say so in the note («La clave no tiene
  un formato válido; no se guardó nada.», «No se pudo guardar la clave; no se guardó nada.»); success («Clave de DeepSeek
  guardada.») is shown only after the write, in the same redraw as the Enter. Without a chat or its database the command is
  refused before the key is typed («Sin chat no hay dónde guardar la clave.»).
- Tests inject a fake `KeyStore` (`Panel::open_with_keys`); under test `Panel::open` uses a store that refuses, so no test
  can touch the real credential store.
- After a saved key (also when only its audit row could not be closed) the loop asks the quota panel's balance reader to
  read again at once with the service cache bypassed (`balance::refresh_system`, a `Refresh` message to the poller thread;
  dropping the balance still ends the thread), so the next redraw can show the DeepSeek amount instead of «sin clave». A
  failed, rejected or cancelled entry never triggers it.
- Esc during secret entry cancels only the entry: the first Esc wipes the buffer and leaves the bar, a running AETHER turn
  keeps running; a second Esc also leaves the turn running. Ctrl+X explicitly cancels it.
- `//key …` is not the secret entry: only the first `/` is the prefix, so it is the unknown command `/key …`.

**Look (render layer only).** `RadarRow::line()` and `radar::detail()` are unchanged; styles are added
in `RadarRow::spans`, `panel_rows`, `render_input`, `provider::render` and `tui/theme.rs`.

| Agent key | Icon | Colour |
|---|---|---|
| `gentle-shell` | 🌹 | Rgb(255,46,136) |
| `claude` | ✻ | Rgb(244,140,95) |
| `agy`, `gemini` | ✦ | Rgb(188,150,255) |
| `codex`, `openai` | ⬡ | Rgb(66,214,166) |
| `deepseek` | 🐋 | Rgb(77,107,254) |
| `opencode` | ⚡ | Rgb(122,166,255) |
| anything else | 🤖 | Cyan |

- **Agent key.** No second classification: the key is the session's agent (`SessionRow.agent`, the ids of `AGENTS` in
  ui/app.js:5-11) unless its source is `gentle-shell`, which wins, as in the desktop's `identityHue` (:295) and its
  «GENTLE AI» label (:1134, :2593). A Gentle Shell session is drawn `🌹 gentle-shell` (the radar *text* still says the
  agent). The thread's actors wear the colour of the session the thread belongs to.
- **States.** `● trabajando` emerald, `⚙ ejecutando herramienta` bright cyan, `⏳ esperando permiso` amber, `✕ con error`
  ruby, `○ en reposo` muted (T19c; the palette is in «Celestial Obsidian look»). The selected row has a bold bright-cyan `❯`
  and the background Rgb(26,32,54), which in a card runs from the mascot to the card's edge with no cut; nothing uses
  REVERSED (the provider modal's cursor row uses the same background).
- **Detail.** Detail labels are muted, values are in the text colour, `agente:` takes the brand colour and `observación:`
  reads emerald while live and amber when not; the last-message separator is in the brand colour and the message text is
  plain (S22). The old thread styles (turn headers, Magenta tool names, red `!`) went with the panel.
- **Blocks.** Every block is `BorderType::Rounded` with the resting border **Rgb(48,54,74)** and a bold title; the panel
  in use wears a halo (T19a). The provider modal colours each engine's label with its brand (`auto` is neutral, it has
  none). The input row starts with a mode badge and shows its shortcuts as key caps.
- **Wide glyphs.** 🌹 🐋 🤖 ⚡ ⏳ are two cells; ✻ ✦ ⬡ ⚙ ● ○ ✕ one. ratatui measures with `unicode-width`, leaves the cell
  after a wide glyph empty and never splits one at a panel edge, so panels stay aligned; tests check every panel edge at
  120×40, 80×40 and 40×12. A terminal that draws a text-presentation glyph (✻, ⚙) two cells wide would shift that row by
  one cell: a terminal font matter the program cannot detect.
- **No truecolor.** Colours are `Color::Rgb`; crossterm sends 24-bit SGR sequences and does not down-sample. A 16-colour
  console approximates or ignores them (text stays readable because every colour sits on the word it decorates, only the
  hues degrade). No detection is added.

### Celestial Obsidian look (T19a–T19e; S26)

Render layer only: the model text (`TreeLine::line`, `radar::detail`, `HudModel::line`, `Picker::row_text` apart from its
cursor), the S13 classification, the key rules (S14) and the mouse geometry are unchanged. Everything drawn is real data.

| Token (`tui/theme.rs`) | Colour | Used for |
|---|---|---|
| `CANVAS` / `SURFACE` | Rgb(10,12,22) / Rgb(14,16,30) | the whole frame / the HUD bar, the input row and the floating window |
| `BORDER` | Rgb(48,54,74) | a panel at rest |
| `CYAN` / `FOCUS` | Rgb(100,220,255) / Rgb(188,150,255) | the halo of the radar in navigation, keys, the `❯` cursor / the halo of AETHER while typing and of the modal |
| `EMERALD` `AMBER` `RUBY` | Rgb(52,211,153) Rgb(251,191,36) Rgb(248,113,113) | live and healthy / waiting and warnings / errors and danger |
| `LAVENDER` | Rgb(196,167,255) | AETHER: the brand, its mark, its state |
| `TEXT` / `NEUTRAL` / `MUTED` | Rgb(235,238,250) / Rgb(176,184,210) / Rgb(115,125,155) | text / quiet labels and resting titles / secondary text |
| `SELECTED_BG` / `USER_BG` | Rgb(26,32,54) / Rgb(22,28,52) | the selected row / the user's block in the chat |

- **Contrast (measured, `theme/tests.rs`).** WCAG 2.x ratios. `TEXT` and `NEUTRAL` are AAA (≥ 7:1) on every background.
  Emerald, amber, cyan and lavender are AAA on the canvas, the bars, the night sky and the selected row. Ruby is AAA on
  the canvas (7.05:1) and AA elsewhere. `MUTED` is the grey S26 names: about 4.8:1 on the canvas, AA and **not AAA**, so
  it is used for secondary text on the plain backgrounds only and the selected row draws its secondary text in `NEUTRAL`.
  Pills are AA at least, mode badges AAA. Brand hues are the desktop's (S19) and are not part of this measure (DeepSeek's
  blue is about 4.5:1).
- **Halo (T19a).** The radar wears the cyan halo while the keys move in it (navigation); AETHER the lavender one while it
  takes the text (input focus). Under the provider modal every panel rests and the modal has the halo.
- **Telemetry bar (T19a; status chips).** ` ✦ AETHER │ Observador ● conectado │ Engram ● disponible 127.0.0.1:7437 │
  ● 3 activos ○ 2 en reposo … v0.1.0`: the brand, one status chip per service, the stale-build hint in bold amber, the
  radar counters (the sum of the project headers) and this build's version at the right edge. A chip (`theme::chip`) is
  two joined halves: what is read, in quiet text on the neutral pill colour, and its reading as a pill in its accent, so
  the observer and Engram read as one family. The observer's reading comes from its word's fixed head only: `● conectado`
  for «Observador conectado», `◐ parcial` / `◐ ocupado`, `◌ conectando`, `◆ local`, `✕ desconectado` for the lost or
  stopped states, `◇ estado` for any word outside the tables and `○ sin señal` with no observer connection, so nothing
  unknown is ever painted as live. The observer's own word follows the chip only when it says more than the chip does (a
  detail such as ` · Motivo: …`, a lost or partial state); «Observador conectado» alone is not written twice. Engram's
  chip is the chat's cached `Aether::memory_status` (`● disponible`, `◌ comprobando`, `✕ sin conexión`, `○ no
  disponible`); without a chat there is no chip. No latency is measured anywhere, so none is shown. What does not fit
  goes in this order: the version, Engram's address, the counters, Engram's chip; the observer's chip always stays.
- **Input row (T19a).** A mode badge: `NORMAL` (cyan), `INPUT` (lavender), `CMD` (amber; command mode or a line that
  starts with `/`), `SELECTOR` (the modal). Then the shortcuts as key caps (`/` comando, `i` escribir, `m` proveedor,
  `j k` mover, `Tab` plegar, `q` salir) or the prompt: `❯ ` while typing, the command prefix in command mode. An empty
  input with focus shows a muted hint that typing replaces. A line that is a command also floats the command preview
  above the row (see «Command preview»); `AETHER_TUI_PREVIEW` has a scene for it («vista previa de comandos»).
- **Quota batteries (T19b).** See «Quota panel».
- **Radar (T19c).** Sub-agents hang under their parent's icon with `├─`, and `└─` for the last one of that parent. The
  project's active count is emerald; connectors, separators and ages are muted.
- **AETHER chat (T19d; docs/chat-design-proposals.md; signed since 2026-12-14).** The user's turn is a surface at the
  right with no border and no mark, and the local time it was sent at stands quietly beside its first row (left out on a
  narrow panel). Everything AETHER does in a turn is under one signature, `✦ Aether` in bold lavender and the model that
  answered in grey (only a model the engine reported), and its words are indented to it with no mark of their own: until
  then each answer, step and draft started with a `✧`. The usual Markdown of an answer is drawn, not shown
  raw, also while the answer arrives (a `▌` follows its last word): a fenced block is a darker slot behind a bar, with its
  language and how many lines it has on the first row and its lines never re-flowed (`↳` in the place of the bar marks a
  row that goes on with the line before it), and the last block of the newest answer reminds of `/copy código`; a table
  has its columns lined up, or is one record per row when they do not fit;
  `#` headings are bold in the colour of their level (lavender, cyan, emerald); `-`, `*`, `+` items get a `•` in the
  colour of their depth and a hanging indent, and `1.` / `1)` items keep their number in bold cyan; `> ` is a quote,
  italic behind a bar, and a line of `---` a faint rule; `**bold**` is bold gold and `` `code` `` a cyan chip, inline,
  and a lone mark is left as text. Inside a fenced block strings, numbers and comments are coloured, and keywords too
  when the fence names a language (a light pass over common keywords, not a parser). Colour never changes the text.
  **The look does not depend on the model (2026-12-15).** A model that answers in bare prose used to be all grey, while
  Codex, which marks its conclusion, labels and files, was not. `chat/dress.rs` adds the marks AETHER's voice asks for
  and the model left out, so the same renderer draws them: the opening conclusion when detail follows it, the label of a
  paragraph or a list item, a short line that heads what is under it, and files, paths, branches, flags and names of code
  as chips. It also sets one blank row between the parts and cuts a wall of text (over 620 characters) into paragraphs. It
  works on what is drawn, for the draft, the steps and the answer alike; the log, the history, `/copy` and `/export`
  keep the text as it came. Code, tables, headings, quotes, the sources and the question of an approval are left alone.
  An answer is read whole up to `details::ANSWER_ROWS` (40) rows, with no fold mark. Past them, a section that starts there
  closes behind its title, `▸ Pruebas  · mostrar 12 líneas más` (a click or Alt+S, Alt+O opens it); one that started before is
  never cut, and neither is a conclusion, a warning or text with no headings. A message of the user's shows its first
  `speakers::VISIBLE_USER_ROWS` (15) rows over `▸ Mostrar N líneas más`, only when two rows or more are left.
  The work of a turn is one quiet line above the answer, `▸ 14 pasos · agentes, sesiones, git y más · 3 fuentes · 8,4 s ·
  1 falló`, with no tool name (see «Turn activity» below). Opened with Ctrl+O they are a trail joined
  by a fine line, `├ ✓  read_file   src/tui/chat.rs   312 ms`: the state's
  glyph (`✓`, `✕` with «falló», `◆` with what it waits for), the name as a chip, the arguments in one column and the times
  at the right (`840 ms`, `4,2 s`, `1 min 05 s`). Too narrow, the argument goes first, then the line, then the time. A
  confirmation is a banner behind a `▌` bar: amber for an ordinary one, ruby between two hazard rules for a dangerous one,
  with the exact phrase as a badge; once answered or expired it is dim. An error is a card behind a ruby bar, its first
  line loud, and the one of the last message says that `/retry` sends it again. The state of a running turn and of a question that waits is said
  by the live row alone (2026-12-09); the pill of the header (the phase in its colour, `esperando tu respuesta` in amber)
  is drawn only where that row has no room. The footer keys are caps, and a thumb in the right margin
  shows where the view is when the conversation does not fit.
- **Live row (a running turn).** From Enter until the turn ends, the last row of the conversation says what AETHER is
  doing: `✦ Buscando información…  12 s  ·  Ctrl+X para cancelar`. The words are the engine's own state
  (`AetherEvent::State`): escuchando → «Escuchando» (shown at once, before any event), pensando → «Pensando»,
  investigando → «Buscando información», actuando → «Ejecutando la acción», hablando → «Escribiendo la respuesta»; Ctrl+X
  turns the row into «Cancelando…». Its star breathes between lavender and grey, once every 1,6 s; the star and the seconds
  are the panel's own clock (`Panel::animate`, one frame
  per 100 ms, see «Animaciones»), so the row moves even when the engine is silent. The row stays in
  view while the conversation is scrolled; on a narrow panel the hint goes first, then the seconds, never the phase. The
  tool in use is one row under the activity that says what it is about and what it acts on (`◓ sesiones · s2`); with
  the activity open it is the last row of the trail, with a spinner for its state, and its finished row takes that place.
  While a question waits, that row counts down the time left to answer it, with a short bar beside the words.
- **Provider modal (T19e).** A floating window: the backdrop keeps its text and loses most of its colour, the window casts
  a shadow to the right and below, wears the halo of the agent it is about (lavender for none) and sits on the surface colour; the cursor row has a bright
  `❯` and the active background across the whole row. Outside the window only colours change, never a symbol.
- **Preview.** `AETHER_TUI_PREVIEW=<file.html> cargo test --lib tui::preview -- --ignored` writes sample scenes of the
  whole terminal as an HTML page (`tui/preview.rs`; sample data, not readings), to judge the look in a browser.
- **Frames for a real terminal.** `AETHER_TUI_FRAMES=<folder> cargo test --lib tui::preview::write_the_frames -- --ignored`
  writes scenes of «Riel · Órbita» as ANSI frames (`<scene>-<columns>x<rows>.ans`; `AETHER_TUI_FRAME_SIZES=210x57,140x44`
  names the sizes). `type` one in a terminal at least that large to see it with that terminal's own font, half blocks
  and colours, which the HTML page only approximates.
- **Without truecolor.** Pills, key caps and bar tracks are background colours: a console that ignores 24-bit colour
  loses them (the words stay). A real console run is still the user's.

### After the redesign (T20a–T20g; S27)

- **Claude's icon (T20a).** `✻` (U+273B) replaced `✳` (U+2733): the latter has an emoji form that Windows Terminal draws
  as a green tile whatever colour is asked. U+273B has none and wears the brand's terracotta.
- **The terminal restores the last chat.** `Panel::open_with_keys` fills the log with up to 50 saved messages
  from the selected conversation. An empty chat shows one quiet line, `✦ sesión nueva · pulsa i y pregunta por
  tus agentes`, which goes with the first message. Under it, when the panel has room (2026-12-01, `chat/welcome.rs`),
  a short guide of what AETHER can do: one line saying that it asks before acting, then five sections (`Agentes`,
  `Seguimiento`, `Misiones`, `Proyecto`, `Esta charla`), each with an example of asking in words and the commands that do
  the same, and a closing line (`escribe / para buscar un comando · /help los lista todos · ? los atajos`). Only the
  sections that fit whole are drawn; a narrow or short panel keeps the quiet line alone. Every command it names comes
  from the command table, so a renamed one is left out.
- **Tool rows fold (2026-12-01).** Calls of the same tool in a row that went fine are one row of the trail
  (`✓  read_file ×3   c.rs   60 ms`): the newest argument beside it, every argument in its detail, the time of all of
  them. A failed call, a call that waits for the user and another tool keep a row of their own.
- **Turn activity (2026-12-09).** The calls a turn makes one after another are drawn as one row, folded from the first
  call on, so nothing moves when the turn ends: `▸ 14 pasos · agentes, sesiones, git y más · 1 falló`. It counts the
  calls, names up to three subjects in the user's words (`chat::topic`: agentes, sesiones, archivos, git, misiones,
  memoria, MCP, worktrees, proyectos, terminales, verificación, auditoría, web; a tool it does not know is counted, not
  named) and says how many failed. No tool name. **One line per turn (2026-12-14):** once the turn is answered, the
  steps said on the way, every run of calls, the sources of the answer and the time of the whole turn are that one line,
  `▸ 3 pasos · agentes, sesiones y git · 3 fuentes · 8,4 s · 1 falló`, right under the signature; it shows only what was
  measured or reported, and a narrow panel drops the effort, the subjects, the time and the sources in that order, never
  the count or a failure. A turn with sources and no calls says only those; one with neither has no line. **Ctrl+O**
  (input focus) opens the line in focus: `▾ 14 pasos · 1 falló · 3 fuentes · 2,4 s · esfuerzo high` over the trail above,
  what was said on the way and the list of sources, one row per call with what it acted on and its time; a
  row that stands for several calls, or whose argument did not fit, lists it whole under it, with no label. Ctrl+O
  again closes it. **Focus:** the nearest activity at or above the bottom of the view, so scrolling chooses which one
  the key opens; its mark is lavender, its count brighter, and it says `Ctrl+O` while that fits. Scrolled up, the
  summary keeps its row while the trail opens under it; a summary out of the view is brought to its top. **Never
  folded:** a call that stopped at a question the user has not answered keeps a row of its own, `◆ Esperando
  confirmación · dispatch_mission C:/proj`, unless its question is an open card right below it: then the card says it
  and the row is not repeated (the call is still not counted as done). Once answered or expired it is one more step.
  **Failures:** «1 falló» is said in neutral words when the turn went on, and in ruby only when the turn itself
  ended in an error; the row of the call, once opened, keeps its ruby `✕`. **One voice (2026-12-09):** the live row
  says what a running turn does and that a question waits; the state pill of the header says it only where that row
  has no room, with or without the figure. Errors and
  confirmation cards are unchanged. Narrow, the summary gives up its subjects (or its time), never its count nor its
  failures. Folding is only how the log is drawn: every call stays an `Entry::Tool`, so `/tools`, the audit and the
  export read what they read before.
- **Chat layout (T20c).** While the input writes to AETHER (input focus, not command mode) `layout::layout_for(area,
  true)` is on screen. Wide (≥ 100 columns): every panel stays where the everyday layout has it (AETHER is already the
  right column of the whole body, chat-libre-segundo-plano S3); the input bar becomes the foot of AETHER's column and the
  detail at the foot of the left column takes the row beside it. Stacked: AETHER takes 65 % of what the radar and the
  quota band leave (55 % everyday). Esc (navigation) brings the everyday layout back. The mouse is hit-tested through the same function, so a click lands on what the frame showed.
- **Rested sub-agents leave the radar (T20d).** A row with a listed parent whose state is `idle` and whose last event is
  older than `radar::SUBAGENT_REST_MS` (10 minutes; the request says «bastante inactivo» and gives no number) is not
  listed, once every sub-agent under it has left too, so no row loses its parent. Working, a tool open, waiting for a
  permission and an error all keep it, and any new event brings it back. Root sessions never leave this way. It is the
  radar's own view: `session_rows` is untouched and AETHER still sees every session. The desktop has no timed rule (its
  «Quitar» is manual and persisted); Claude's actor sub-agents have no row in either.
- **A Gentle Shell sub-agent is never an agent of its own (`odd/tasks/cuotas-configurables-opencode-go.md` S3).** A
  session Gentle Agents started for a task (`SessionRow::spawned`: a `gentle-shell` event with an actor) is listed only
  under its parent. Until its task record names its session (a running task can still have `sessionPath: ""`) or while
  its parent is not on the radar, it waits off the radar instead of showing up as a root with no terminal; AETHER still
  sees it. Gentle Agents also reuses one worker session for several tasks of the same parent (observed: one worker file
  named by six task records): `pi_watcher::task_lineage` keeps that one link, from the newest record, and only records
  naming different parents still conflict.
- **Files in the detail (T20e).** The files the selected session modified, newest first, each once, as base names (with
  the folder when two share a name). They were one row, `archivos: quota.rs, theme.rs +3`; they are now the Archivos window
  of the detail panel, each with the `+/−` its newest event carried (see «Detail windows»). `last::modified` reads them
  from the events the board already holds (no file read, no request): an event of a file-writing tool
  (`assistant::classify_file_tool`) whose `detail` is a path (`assistant::split_detail_path`), not marked as failed; the
  events of the session's Claude sub-agents count too. What each adapter reports decides what can be shown: Claude and
  Gentle Shell give the path of every edit, Codex the first file of an `apply_patch`, Antigravity the file it asked to
  write, OpenCode none; with text capture off no adapter gives a path, and the window then says «sin archivos» rather than
  guess one.
- **What is left in DeepSeek (T20f).** The quota panel lists DeepSeek after the quota providers with one row,
  `Saldo $12.34`, in the desktop's words (`ui/app.js` `money`, `balanceText`, `WHY`): dollars with two decimals (four
  under a cent), another currency after its amount, «sin saldo» when the account has nothing available, and one of the
  fixed reasons when the reading failed («clave rechazada», «sin conexión», «demasiadas consultas», «credenciales no
  disponibles», «respuesta inesperada»). It is money, not a share of a window: a number and never a bar. With no key
  stored, or before the first reading, DeepSeek is not listed. An answer that is not a finite amount with a currency
  code of capital letters is «respuesta inesperada» and nothing of it is printed.
  - *Where it comes from.* `tui/balance.rs`: the real session (`observer::start_real`, never the `start` the tests use)
    owns a reader thread that calls `deepseek_balance::Service::report`, the service the desktop uses, behind
    `offline::guarded_balance`: at start and every 60 s, the service reusing a good answer for two minutes. The key
    stays in the Windows credential store, travels only in the `Authorization` header of one `GET /user/balance` to
    `api.deepseek.com` (no redirects), and never reaches the terminal's code, its screen or a log. `AETHER_OFFLINE=1`
    reads no key and makes no request.
  - *Why the terminal and not the observer.* The observer's `Usage` reply would need a new field and both the desktop
    and the terminal a new sink; the terminal process already holds this service for AETHER's own DeepSeek turns. This
    is the one exception to «no local usage producers» (L128).
  - *Stop.* The reader is dropped when the session stops and is never joined: it ends at once, or when a request in
    flight returns (10 s at most), and writes to neither the terminal nor a file.
  - *Short bands.* With DeepSeek listed, when a band cannot hold one row per provider the «sin lectura» rows give way first, from the
    last, so a provider with a reading (DeepSeek included) is not the one cut.
- **AETHER reads what the agents do (T20g).** Checked through the terminal's own assembly
  (`tui/assistant/tests.rs`): the sessions the terminal mirrors are in the world of every prompt; `agent_status` and
  `last_failure` read the digest rows the headless observer's feed writes into the shared database (the command, how it
  ended, its errors, the files modified); `session_list` and `session_read` read the agents' transcripts from disk.
  Known limits of the terminal, by design: `terminal_tail` and the actions on agents (message, stop, start) are refused
  because no Radar terminal is wired; `verification_status` only has the receipts the desktop wrote; the digest's
  coverage is reported as unknown because the feed's coverage snapshot lives in the observer process; and the digest
  is empty for the first 30 s after the observer starts.

**Mascot in the radar cards (T12b → T15b; S20, S21).** The mascot no longer lives in the Detalle panel: each expanded project in the
radar is a rounded card (`tui/card.rs`) with the 12×8 sprite of each of its root agents as 12 columns × 4 text rows beside that root and its
sub-agents (a project with two root agents shows two equal mascots, never one shrunk or missing; S2 of tui-agent-visibility); collapsed projects stay one line, and an inner radar width under 40 keeps the plain tree. The detail shows only the
unchanged `radar::detail()` text. The model text never carries the sprite. Sub-agents in the thread keep only their emoji.

- **Source and mapping.** The sprites are `SPRITES` of ui/aether-render.js:250-257 (claude, codex, agy, deepseek, opencode
  and the Gentle Shell `rose`), ported cell for cell as constants. The choice is the desktop's `spriteOf(agent, source)`
  (:259): source `gentle-shell` → rose; else the agent's sprite (`openai` is codex, `gemini` is agy); an unknown agent
  wears the `claude` sprite. The desktop already has the rose, so there is no TUI-only sprite.
- **Colours.** As `drawSprite` (:273): `#` = the identity colour, `a` = `shade(colour, 0.55)`, `m` = `shade(colour, -0.5)`,
  `e` = `#14181e`. The identity colour is the S19 brand colour of the session (`theme::identity_of`); the unknown agent's
  Cyan is used as Rgb(0,255,255) so it can be shaded. The rose keeps the desktop's fixed `ROSE` palette (:258:
  `r #c2185b`, `p #ff1f7a`, `c #880e4f`, `g #3f9d5a`, `s #2e7d46`), not the S19 rose Rgb(255,46,136). Only the base pose is
  drawn (the app's idle/failed/finished poses are animation states).
- **Half blocks.** Two pixel rows per text row: `▀` with fg = top pixel and bg = bottom pixel. Transparent pixels: top
  transparent + bottom opaque → `▄` (fg = bottom, default background); top opaque + bottom transparent → `▀` with the
  foreground only; both transparent → a space with the default style.
- **Fit.** The sprite is drawn only when the panel is at least 12 columns wide and has at least 5 rows (4 + one text row);
  otherwise the text comes first and nothing else changes. With a project header selected there is no sprite: the panel
  shows the project summary only (a project has no orchestrator). Stacked terminals under about 24 rows therefore show
  text only (the Detalle panel is then too short).
- **Anti-drift.** `tui/sprite/tests.rs` reads ui/aether-render.js with `include_str!`, parses the `SPRITES` literal and
  fails when any entry differs from the Rust constants (or when the desktop adds one the TUI does not port); the `ROSE`
  palette, the eye colour and the shading factors are pinned the same way.

## Detail windows (tui-detail-windows T1–T5; S1–S5)

The «Detalle» panel of a selected session (`tui/detail.rs`) is a two-row header and four small windows instead of ten
`label: value` lines and the message. A window opens over the whole panel on a click or on its number. A project header
selected in the radar keeps its summary: no header, no windows.

```
╭ Detalle ───────────────────────────────────────────╮      ╭ Detalle › Subagentes ───────────────── Esc  volver ╮
│✻ claude · claude-opus-5-5 · esfuerzo high          │      │● 1 corriendo   ✓ 1 terminado   ✕ 0 fallidos        │
│⚙ ejecutando herramienta · hace <1 min · ● vivo     │      │                                                    │
│╭ 1  Subagentes ────────╮ ╭ 2  Actividad ──────────╮│      │❯ ● Explore · claude-haiku-5-5               <1 min │
││ ● 1 corriendo         │ │ ⚙ Bash cargo test --l… ││      │    tarea: mapear cómo se dibuja el HUD             │
││ ✓ 1 terminado         │ │ ⚙ Edit quota.rs        ││      │    ahora: ejecutando Grep · fn hud                 │
││ Explore · review-risk │ │ 2 abiertas ahora       ││      │  ✓ review-risk · terminó hace <1 min               │
│╰───────────────────────╯ ╰────────────────────────╯│      │    tarea no capturada                              │
│╭ 3  Archivos ──────────╮ ╭ 4  Mensaje ────────────╮│      │                                                    │
││ 2 modificados         │ │ hace <1 min            ││      │ ↑↓  mover ·  Enter  abrir · clic en una fila       │
││ quota.rs     +120 −80 │ │ • corre cargo test     ││      ╰────────────────────────────────────────────────────╯
│╰───────────────────────╯ ╰────────────────────────╯│
╰────────────────────────────────────────────────────╯
```

**Header.** Row 1: the agent with its mascot in its brand colour (bold), its model («modelo sin lectura» when none was
reported) and its effort when reported. Row 2: the state (glyph and colour of `theme::state_glyph`, word of
`radar::state_word`), the age of its last activity and whether the mirror is live (`● vivo` emerald, `no en vivo` amber). A
panel too narrow for a row drops its least important part before anything is cut: the effort from the first row; the word
«hace», then the age, from the second. It is on top of the overview and of the «Sesión» sheet; every other open window
takes the whole panel.

**The four windows.** Each wears its number as a key cap and shows a summary that grows with the panel.

| Window | Summary | Live border | Empty |
|---|---|---|---|
| `1` Subagentes | one row per state that has someone (`● 2 corriendo`, `✓ 1 terminado`, `✕ 1 fallido`, `○ 1 sin resultado`, `◌ 1 perdido`), then the roles; when the counts would push the roles out they share one row | ruby when one failed, else cyan while one runs | «sin subagentes» |
| `2` Actividad | the tools the session has open (newest first; a file by its base name), then its latest finished commands (`✓`, `✕`, `○`), then how many are open | cyan while a tool is open | «sin actividad» |
| `3` Archivos | how many were modified, then the newest with the `+/−` of their newest edit when the event carried it | none | «sin archivos» |
| `4` Mensaje | its age, then the last rows of the message with the Markdown look of the chat | none | the placeholder (`sin mensajes del agente todavía`, `el texto no se capturó`) |

An empty window is dimmed: a fainter border, its name and its text muted, its number cap without the cyan.

**Layout (`detail::plan`).** The 2×2 grid needs an inner width of **40** and an inner height of **10** (the two header rows,
and two rows of windows of a border pair and two summary rows each); the two rows of windows share what is left (the lower
one takes the odd row) with one blank cell between the columns. A smaller panel is compact: one row per window, its number
as a key cap, its name and a one-row summary (` 1  Subagentes  ● 2 corriendo · ✓ 1`), still clickable and still opened by its
number; the header keeps the rows that are left over (two from six inner rows, one at five, none below). In practice,
from 100 columns the everyday layout has the grid from 23 terminal rows and the chat layout from 36 (100×32 while typing
is compact); a stacked terminal needs about 41 rows (84×44 has the grid, 80×40 and 80×24 the compact rows). The
thresholds are pinned by `tui/detail/tests.rs`.

**Opening a window (S2).** The title of the panel becomes `Detalle › <ventana>` (and `› <rol>` in the sheet of a sub-agent),
cut with «…» before it reaches the way back, ` Esc  volver `, drawn at the end of the top border from 30 columns of panel.

| Open window | Shows |
|---|---|
| Sesión (the header, or `0`) | the header, then the facts the panel used to list: proyecto, inicio, última actividad, estado, terminada, herramientas abiertas, observación, motivo (`radar::detail`, wrapped) |
| Subagentes | the counts (running, ended and failed always; the other two states when someone is in them), then every sub-agent: `❯ ● <rol> · <modelo>` with the time it has been running against the right edge, or `✓ <rol> · terminó hace N`, `✕ … falló hace N`, `○ … sin resultado · hace N`, `◌ … sin eventos hace N`; under it `tarea: …` or «tarea no capturada»; and, for a running one, `ahora: ejecutando <herramienta> · <detalle>` or `ahora: sin herramienta abierta`. The one under the cursor sits on the selection tint |
| Subagentes › `<rol>` (Enter, or a click on any of its rows) | role and model, state and since when, what it does now, inicio and fin, the whole task wrapped, its commands with what the tool reported, the files it modified, its own sub-agents |
| Actividad | the tools open now with their whole detail (wrapped), then the latest commands, newest first, with `✓ ok`, `✕ falló` or `○ sin resultado observado` against the right edge |
| Archivos | every modified file, newest first, with its `+/−` against the right edge |
| Mensaje | the agent's mark in its brand colour and the age of the message, then the whole message, pinned to its end |

A window that does not fit scrolls, and a thumb in its right margin (one cell the body always keeps free) shows where the
view is. Mensaje counts its scroll up from its end; the others down from their top; the Subagentes list has no scroll of
its own, it follows its cursor.

**Sub-agents come from the engine (S3).** `aether::agents::observed(events, rows, session, now)` is the typed twin of the
`agent_status` tool (see «Agents and sub-agents: `agent_tree`»): the same events, the same helpers (`act`, `state`,
`linked_brief`, and `executing`, `verdict`, `span`, `own_events`, `actor_ids`, `actor_act`, `Ctx::index`, pulled out of the
JSON path by extraction; its answer is byte for byte what it was). So the terminal and AETHER never disagree about who is a
sub-agent, in which of the five states it is, what its task is, or which tool it has open. Both shapes are listed: child
sessions (`parent_session_id`: Gentle Shell, Antigravity, OpenCode) and the ones that live inside the session (`actor_id`
and the `SubagentStart`/`SubagentEnd` marks: Claude). The terminal words the facts itself («ahora: ejecutando Grep · fn hud»
is the open tool the engine's `doing` sentence names) and never reads the digest store, so:

- a role nobody reported reads «subagente», a brief whose text was not captured (or not linked to its sub-agent) «tarea no
  capturada», a start nobody saw «sin lectura». Nothing is filled in.
- a command shows what its tool reported and **no exit code**: exit codes live in the desktop's digest store, which only
  the engine reads.
- no tokens and no cost per sub-agent are shown.
- a task is one line of at most 300 characters with credentials redacted (`assistant::clean`); every other text goes
  through `radar::clean` and paths through `last::sanitize`, so no control character reaches the terminal.

**The message with format (S5).** The body of the last message is drawn by the renderer of AETHER's answers
(`chat::markdown`): headings and bullets in the colour of their level, numbered items, quotes behind a bar, rules, bold in
gold, inline code as a cyan chip, fenced code as a slot with its colours. The renderer takes a `Paper` (the ground and
the blank cells before a row): the chat draws on the night sky behind its margin and AETHER's mark exactly as before, the
detail flush on its own canvas; only code slots and chips keep a background of their own. A placeholder stays one muted
sentence.

**Last prompt.** The «Sesión» sheet closes with the last prompt the agent received: a blank row, `último prompt: hace N
min`, then the prompt whole and indented, as plain text. It is the newest `Kind::Prompt` event of the row
(`last::find_prompt`), whoever sent it (the user at the agent's own terminal, AETHER, another program); a sub-agent that
lives inside the session keeps its brief to itself. The text is cleaned like every agent text, and one longer than 4000
characters keeps its beginning and says how many more it had. `sin prompts observados` stands for a session never seen
receiving one, `el texto no se capturó` for a prompt without text; a hosted terminal known only by its process facts has
no such row.

**Keys and mouse (S4).** In navigation focus `1`–`4` open the windows and `0` the «Sesión» sheet. While a window is on
screen Esc goes back one level (the sheet of a sub-agent, its list, the overview) and does nothing else (it does not reach
the chat, so a running turn is not cancelled); Up/Down and `j`/`k` move the cursor of the Subagentes list or scroll any
other window by a row, PageUp/PageDown by a page, and Enter opens the sheet of the sub-agent under the cursor. Every
other key keeps its meaning (`q`, Space, Tab, `i`, `m`, `/`, Home/End, the Ctrl chords), and input focus, the provider
modal, the command preview and the secret entry keep every key they had: there a digit is text. The key machine cannot
know whether a session is selected, so the loop tells it before every key (`State::window`). The clicks and the wheel
are in the «Mouse» table. While a window is open in navigation focus the detail panel wears the cyan halo and the radar
rests: the halo is where the keys go.

**State and redraws.** Where the user is (`detail::Nav`: the open window, the cursor of the list, the open sub-agent, the
scroll) lives in the `Board` and a copy travels in `Content`, which `same_screen` compares: a key or a click redraws only
when it changed something, and an idle tick only when what the panel shows changed. The window stays open when another
session is selected and its cursor and scroll start again; a project header suspends it (nothing of it is drawn, its keys
go back to the radar) and the next session selected shows it again; a sub-agent that leaves the mirror closes its sheet.
The frame, the scroll limits and the hit-tests all read the same geometry (`detail::plan` for the overview, one `Open` value
and `hint_area` for an open window), so a click lands on what the last frame drew.

**Known limits.** The header's model and the «herramientas abiertas» fact are `session_rows`' own, which reads every event
of the session id: a sub-agent that lives inside the session can lend the header its model for a moment, and its open tool
is counted in that fact while the Actividad window (the engine's view) lists only the session's own tools. The sheet of a
sub-agent lists its own sub-agents but does not open them. The engine keeps at most 8 commands and 8 files per stream for
this view, and the panel 50 files per session.

**Preview scenes.** `AETHER_TUI_PREVIEW` writes five scenes for these windows after the earlier ten, on a sample fleet with
both shapes of sub-agent: «140×44 · detalle · resumen (subagentes dentro de la sesión, uno fallido)», «140×44 · detalle ·
Subagentes (sesiones hijas)», «140×44 · detalle · ficha de un subagente», «140×44 · detalle · Mensaje con formato» and
«100×32 · detalle · compacto (escribiendo a AETHER)».

## What the TUI shows today (T8e)

> **Histórico (hito T8e):** Esta tabla refleja el estado temprano de la TUI antes de integrar el chat de AETHER, comandos `/` y gestión de terminales (ver secciones T16c y posteriores, y [README.md](../README.md)).

Everything on screen comes from the observer's protocol (the terminal captures nothing, opens no Memory and runs no
local usage producers); what is absent reads «sin lectura».

| Area | Shows | Source |
|---|---|---|
| HUD (one row) | `AETHER — <observer word>` (Observador conectado, Conexión perdida, …) | mirror status, same words as the desktop badge |
| ⚡ Cuotas | one box, one battery per window («58% restante», local reset clock) for Claude, Codex, Antigravity; «sin lectura» when absent (T17a) | observer usage store (no local producers) |
| Radar | live sessions grouped under their project (collapsible tree, S20), each with its state word, sub-agents under their parent, «datos posiblemente incompletos…» when the mirror is not live | `assistant::session_rows` over mirrored events |
| Detalle | for the selected session: a header (agent, model, effort; state, age, live or not) and four windows that open on a click or on `1`–`4`: its sub-agents, its activity, the files it modified and its last message (S22); the old fact lines are the «Sesión» sheet behind the header. A project header keeps its summary | mirrored events; sub-agents through `aether::agents::observed`, the engine's own reading |
| ✦ AETHER | an empty bordered panel, «sin lectura» (T16c fills it) | nothing |
| Modal (`m`, `/provider`, `/model`) | step 1: engines, real capabilities and saved engine; step 2: every model of the chosen provider; Enter on a model saves both (T21a, T9) | `assistant::engine::capabilities`, `assistant::models` |

The input row hints at keys only (`/ comando · i escribir · m proveedor · q salir`, the four keys in Cyan); the modal's Enter shows how to change provider later and changes nothing.

**Covered by tests.** `tui::e2e` runs a real `observer::server::serve` on a temporary root with a seeded event store
(two sessions, a sub-agent, one error) and Claude usage, joins it through a real `Session` (launcher answering
`AlreadyRunning`), and checks the whole screen at 120×40 and 80×40, then the honest «Conexión perdida» state after the
server stops, then that the session stops before the terminal is restored.

**Done (T9).** The model picker (step 2 of the modal) and the `/model <name>` text form with its hint row.

**Manual checks still pending (not automated).** A real console (Windows Terminal and PowerShell): resize across 100
columns, typing `q`, `ñ`, `:` and `/` in the input, the look of the panels (colours, rounded borders, wide icons). A real launch of the observer from a built
`aether-tui` against the user's actual data root, including the slow-launch notice.

## Helper dispatch (T8f; S1/S18)

The TUI launches the observer (and, from T9, the terminal host) by copying its own executable, which inside the TUI is
`aether-tui.exe`. Both `aether-tui` and `agent-radar` therefore call the one shared `agent_radar_lib::dispatch_helper(argv)`
first, before any UI or terminal work: argv[1] `--terminal-host` runs the terminal host, argv[1] `--observer-stop` runs the stop
helper (see "Build identity and the stop helper"), argv[1] `--observer` runs
`run_observer(argv[2..])` (arguments unconverted), anything else returns `None` and the normal entry runs (TUI or desktop).
The observer copy of `aether-tui.exe` gets its own hash in its name and keeps running after the TUI is rebuilt, so a joined
observer can be an older build: both copies speak the same wire protocol, which is why the join succeeds, but they may not
capture the same things (an observer started before the usage pollers existed shows no quotas). The build identity below
makes that visible. Stale-copy cleanup skips running copies. `aether-tui` with no flag and no terminal still exits 2.

## AETHER inside the TUI: assembly (T9b; D10; S6, S7, S11, S12)

The TUI runs its own instance of the desktop's engine, in its own process: `aether.rs` with `world.rs` and `quota.rs`,
built without Tauri by `observer::backend::Backend::new` (`src/tui/assistant.rs`). It shares the database, the audit
log and the settings (autonomy, engine choice) with the desktop. It does not share the conversation.
There is no panel yet (T9c). Its terminals are the shared terminal host (T3b, below).

**One engine, one prompt (S12).** Nothing in RULES, the prompts, the world, the quota text or the tools changed. Every
message enters through `Aether::say`, so provider selection, the one-step fallback and the sticky engine inside a
turn (S6/S7) are the desktop's code, unchanged. A test builds the prompt for the same world and history through a
desktop-bound and a `tui`-bound instance and asserts the two strings are byte-identical.

**Separate conversation.** `Aether::bind_conversation(key)` chooses where turns are stored. Unset (the desktop) it is
`aether_turns`, with its SQL untouched. The TUI binds `tui`, stored in a new table `aether_conversation_turns`
(`conversation, id, ts, role, text` plus an index), created with `CREATE TABLE IF NOT EXISTS` when any build opens the
database. `aether_turns` is not altered, so an older desktop build never sees TUI turns and a database opened by the
TUI keeps every existing row (tested with a checksum of the rows before and after). `forget` in the TUI deletes only
the bound chat's rows (no `VACUUM`: `secure_delete` is on and a full rewrite of a shared file is not worth it).
Named conversations retain authorized turns independently of the 500-line summary rebuild window.
See [portable conversation](portable-conversation.md) for scoped receipts, paging and private exceptions.
The desktop's full wipe (`Memory::clear`, «Memoria local borrada.») now
also deletes every conversation, so the TUI text does not survive it. An older desktop build's wipe cannot know the new
table and leaves those rows in a database this build has touched; that is unavoidable. The per-conversation `forget`
stays separate (D10): the desktop's forgets only the desktop conversation, the TUI's only the TUI one.
Turn writes ignore their error exactly as the desktop always did: under extreme contention on the shared file ("database
is locked" past the 2 s busy timeout) a turn can be lost. That is pre-existing behaviour, not introduced here.

**The database must already exist.** `Memory::open` would create it, and the terminal never does: if `memory.db` is
not a file under the data root, the chat is unavailable with the fixed text «Chat no disponible: la base de datos de
Aether todavía no existe. Ábrela una vez con la aplicación de escritorio.» No file or folder is created and no provider
is built. If the file exists but cannot be opened, the reason is «Chat no disponible: no se pudo abrir la base de datos
de Aether.» Opening an existing database does add the conversation table (one additive statement).

**What is assembled.** The TUI's local `EventStore` (mirrored from the observer), `AgyProvider::detect()` as the
primary, `OpenCodeProvider::from_env()` as the fallback (off unless the environment asks), `Limits::from_env()`, and
the DeepSeek key read through `deepseek_balance::Service::system().stored_key()` on each request: the same path as the
desktop, never read at assembly, never copied or logged (tests inject a fake reader). The quota section is
`aether::quota::brief` with the TUI's mirrored usage and Claude status and an empty OpenCode report, so what this client
does not have reads «sin datos», never zero. `AetherEvent`s go to a channel (`Chat::events`) that 9c will render; Jarvis
notes are ignored (Jarvis is not started here); the coverage feed is the snapshot the observer mirrors (T6a, "Feed
coverage in the TUI" above), empty until the first one arrives.

**What it can and cannot do today.** It can answer from what the TUI mirrors, run the read-only lookups, keep its own
history and use the shared settings. **It drives agents (T3b; S1, S4).** Its `Terminals` is `HostTerminals` (`src/tui/assistant.rs`): the client (`terminal::client::TerminalClient`, `ClientConfig::for_app`) of the same shared terminal host the desktop uses, that is, this executable started with `--terminal-host` (`dispatch_helper` runs it before the entry of `aether-tui` too), state in `host.json` under `terminal::base_dir()`. List, tail, write (guarded by owner), stop and start (also with a model/effort, forwarded to `spawn_launch`) reach it. As on the desktop, a host that is not running lists no terminals (proposing an action never starts one) and starting an agent starts it; a host that cannot start is refused with «No se pudo iniciar el host de terminales». The program list comes from `PATH`/`LOCALAPPDATA` (`protocol::programs`), with or without a host. The old refusal «Esta terminal no aloja agentes: inícialos desde Radar de escritorio» no longer exists. Tests inject a fake link through `HostTerminals::with_link`; none starts a host process.

**Per-process limits (shared with a desktop running at the same time).** These are not in the database and are not shared:
- the stop flag and epoch ("parar todo" also sets `enabled = false` in the shared database, which blocks new autonomous
  actions in both processes; a turn already running in the other process finishes its current step);
- pending confirmations (in memory, 60 s, any other text cancels them), so a confirmation asked in one process cannot be
  answered in the other;
- DeepSeek spend: `SpendLog` is an in-memory list, so the figure restarts at zero with each process and the two
  processes do not add up;
- the monitor: built without a ticker and never fed, so this instance's world lists no alerts (the timer rules never
  run and no event reaches it), and Jarvis state;
- the quota is partial: only the reports this client mirrors.

The audit log is shared and ordered by each process's clock.

## Dual identity and project tree (T12a; S20 items 1, 2 and 4)

`tui/tree.rs` (new, pure) regroups the radar rows under their project; `tui.rs` draws its lines in the Radar panel.
`RadarRow::line()` is untouched (the S19 `RadarRow::spans` stays as a test-only reference); the tree has its own text
(`TreeLine::line()`) and styled form (`TreeLine::spans(selected)`). The classification is still `assistant::session_rows`
(S13): the tree never reads an event, it counts the rows' own `state`.

```text
▼ agent-radar (2 activos · 1 en reposo)
> 🌹 gentle-shell · [✻ claude-opus-5-5] · ● trabajando · 5 min
    └ ✻ subagente · ● trabajando · 18 min
▶ hackamine2026 (1 activo)
```

**Dual identity (S20 item 1).** A session whose source is `gentle-shell` is drawn `🌹 gentle-shell` (rose, bold) followed by
`[<provider icon> <model>]` in the provider's S19 brand colour (bold), e.g. `[✻ claude-opus-5-5]`, `[⬡ gpt-5.5]`,
`[✦ gemini-3-pro]`, `[🐋 deepseek-v4]`. Where the data comes from: a Gentle Shell (Pi) session's `SessionRow.agent` is already
the provider family (`pi_session::agent_for_provider` / `agent_for_model`, pi_session.rs:24-60, resolved at :184-200: openai/openai-codex → codex,
anthropic/claude-bridge → claude, google/gemini → agy, deepseek → deepseek) and `SessionRow.model` is the model the events
reported (assistant.rs:649). The desktop names the model of a Gentle Shell card from its last group that has one (`aetherSessions`,
ui/app.js:2384) but shortens it with `shortModel` (:286, drops `claude-`); S20 shows the full name, so it is not shortened.
Unknown model → provider only (`[✻ claude]`); unknown provider → the S19 robot (`[🤖 <model>]`, or `[🤖 <agent>]`, or `[🤖 desconocido]`
with neither). Any other session keeps its single S19 identity (`✻ claude`). A sub-agent line is `└ <its provider's icon> subagente`.
`theme::provider_tag(agent, model)` builds the tag.

**Project tree (S20 item 2).**

- *Counters.* «activos» = every listed session whose `session_rows` state is not `idle` (`working`, `running-tool`,
  `waiting-permission`, `error`); «en reposo» = `idle`; sub-agents count; `ended` never reaches the radar. A zero part is
  omitted, Spanish singular/plural: `(1 activo)`, `(2 activos · 1 en reposo)`, `(3 en reposo)`. A folded group still counts what it hides.
- *Groups.* By project path; a sub-agent stays under its parent. Sessions with no project: the fixed group «sin proyecto».
  Known Aether-created mission worktrees share their source repository's header (including folding and counters).
  This uses only the current chat engine's in-memory mission `plan.path`/`plan.repo` pairs, capped at the newest 16
  remembered missions; changes refresh the board even without new session events. Matching is the exact path
  (Windows separator/case/verbatim-prefix variations accepted), not its basename or descendants. Unassociated
  sessions and arbitrary external worktrees keep their existing groups, even under a `-worktrees` folder.
  No association survives beyond available run-local metadata, and no Git/filesystem lookup occurs in rendering.
  Session ids, actual project/cwd, selection, branch/diff details and action authorization are unchanged: only
  the project header identity and label use the source repository. No root or persistence setting is added.
  Order: most recent activity first (smallest age in the group); inside a group, the radar's order. `▼` expanded, `▶` folded.
- *Keys.* Space or Tab in navigation → `Action::ToggleGroup`: folds/unfolds the group of the selected line (header or
  session) and leaves the selection on the header (a hidden session cannot stay selected). Enter on a header does the same;
  Enter on a session pins the thread as before. In input focus Space is typed and Tab ignored (S14, unchanged); `i` (or `/`, `:`) enters the input.
  `j`/`k` walk the visible lines, headers included, clamped.
- *Selection.* By id: a session's id or the header id `header_id(project)` (the project key behind a private control-character
  prefix, so it cannot equal a session id). It survives refreshes and folds; the first selection is the first *session*;
  a vanished id falls to the line now at its position.
- *Detail and thread.* They follow the selected session. With a header selected the detail shows the fixed project
  summary (`proyecto:`, `sesiones:`, `activos:`/`en reposo:` when non-zero, «selecciona una sesión para ver su detalle») and the thread
  keeps the pinned session, or else the last session the selection stood on.
- *Ages* keep the radar's «N min» words (`5 min`, `1 h 05 min`).

## Build identity and the stop helper (T16a; S22)

**Problem.** The TUI joins whatever observer answers. An observer started by an older build keeps running its old code
(for example offline, with no usage pollers), so the HUD said «Observador conectado» with no quotas.

**Build id.** `observer::build_id::BUILD_ID` is 16 lowercase hex digits: `build.rs` hashes (FNV-1a) the relative path and
bytes of every file under `src/`, sorted by path, and exports it as `AETHER_BUILD_ID` (`rerun-if-changed=src`). Cargo runs
the build script once per package, so `agent-radar` and `aether-tui` from one cargo build embed the same id, and any
source change gives a new one. The algorithm lives in `observer/build_id/digest.rs`, included by `build.rs` by path and
recomputed by a test, so the two cannot drift.

**Wire.** `Response::Status` gains an optional `build` (the serving binary's `BUILD_ID`), skipped when `None` and
defaulting to `None` when absent, so older peers keep parsing and an older observer simply lacks it. The usage mirror
carries it into `ObserverFacts.build`; it is not part of the view the desktop reads.

**HUD.** When facts exist and the observer's build is missing or differs from the TUI's own, row 1 is the usual
`AETHER — <word>` followed by ` · observador de otra versión · reinícialo con: aether-tui --observer-stop`. Without
facts (no observer reached yet) or with equal builds, the rows are byte-identical to before.

**Stop helper.** `aether-tui --observer-stop [--data-root <absolute path>]` (also `agent-radar --observer-stop`) goes through
`observer::control::run` and `control::stop`, the same audited path as the desktop's «Detener observador» (client mode,
one `observer_stop` audit row: `pending`, then `ok` or `failed:<word>`). The audit log is the root's own database, opened
only if it exists; a root without one stops nothing. Output and exit code:

| Result | Exit | Line |
|---|---|---|
| stopped | 0 | `observador detenido` (stdout) |
| no observer for that root | 1 | `aether-tui: no hay un observador en ejecución para esta carpeta de datos` |
| no database to audit into | 1 | `aether-tui: no se pudo auditar la detención; no se detuvo nada` |
| busy, rejected, broken, unexpected | 1 | `aether-tui: no se pudo detener el observador (<word>)` |
| bad arguments | 2 | `aether-tui: usage: aether-tui --observer-stop [--data-root <absolute path>]` |

Omitting `--data-root` stops the observer of the TUI's data root (`tui::observer_stop` → `tui/root.rs`, the desktop's
folder), the one the TUI joins.

## AETHER panel: universe and chat (T16c; S22 "Ver y escribir", S12, S14)

The right-hand panel (`✦ AETHER`) is AETHER's own view: a night sky, a pixel figure and the whole conversation. Code:
`tui/universe.rs` (sky, figure, placement), `tui/chat.rs` (conversation log and rendering), `tui/chat/panel.rs` (engine,
events, the turn thread). Every message still enters through `Aether::say` (S12); the panel adds no prompt.

**Universe.** `Rgb(12,14,32)` on every cell of the panel's inside; stars are a pure function of the cell offset (about
3.5 % of cells, `·` mostly, some `⋆`, few `✦`, in dim lavender, cyan or pink, plus about 0.3 % bright `✦` hearts with four
dim `·` arms): static, no timer, no extra redraw; every cell keeps the night background so text stays readable (T17b, S23).
The figure (`tui/universe/figure.rs`) is a TUI design: the `SPRITES` of `ui/aether-render.js` hold only the agents and the
rose, so there is nothing to pin. By default the figure is the ringed planet alone; two ornaments, each on its own,
add a pink heart and the name «Nikolsita» (planet-ornaments, below). Large: 30×24 pixels as 30 columns × 12 rows of
half blocks. On top, three columns in from each side, the ringed lavender planet (24×16 pixels: a body lit from the
upper left, a two tone glow halo, a ring tilted up to the right and sparkles). With the name, under it, after two clear
pixel rows, «Nikolsita» on one line in lavender (`#bc96ff`) pixel letters: in its font (cap height 6 pixels, x-height
4, one pixel between letters) the name is 30 pixels wide, which sets the width of the figure. With the heart, the 7×6
pink heart (one lighter shine pixel) floats at the planet's lower right, over the end of the name, in place of the
planet's lower right sparkle. `/theme` recolours the body, the letters, the ring's front arc and the heart; the planet's
other tones are kept. Medium (where the large one does not fit): 24 columns × 8 rows. Seven rows are the same planet
(24×14 pixels: the large one's without its two outer pixel rows) and the eighth is a row of words in the terminal's own
letters, centred: `Nikolsita ♥`, `Nikolsita` or `♥` as the ornaments say (the name in bold lavender, the heart in the
ring's pink), blank with neither; the pixel name is 30 wide and does not fit in 24. Small (fallback): 12 columns × 4
rows, a smaller ringed planet (12×6 pixels, the medium one at half size without its outer halo) over three rows and
the same row of words, centred in 12. The ornaments never change a figure's size, so the placement below does not
depend on them, and the figure is drawn whatever the conversation holds. Transparent pixels show the night colour. It
sits top right (one column from the border), drawn by `universe::paint` after the sky; the state and a note are on its
left and the conversation starts below it:

| panel inside (width × height) | figure | header rows | conversation |
|---|---|---|---|
| ≥ 59 × ≥ 18 | large 30×12 | 12 (≥ 28 columns wide) | ≥ 6 rows |
| ≥ 53 × ≥ 14 | medium 24×8 | 8 (≥ 28 columns wide) | ≥ 6 rows |
| ≥ 30 × ≥ 8 | small 12×4 | 4 (≥ 17 columns wide) | ≥ 4 rows |
| smaller | none | 1 | the rest |

**Conversation.** Loaded once from `Aether::history()` (conversation `tui`, last 50 turns), then appended from the
`AetherEvent`s drained on each loop tick and after each key (`try_recv`, at most 64 per poll). The log keeps the last 500
entries. Rendering (T18a, S25): the name AETHER appears once, in the block title; the panel inside shows the state
(`○ en reposo`, `◐ pensando…`) top-left beside the figure (a note, e.g. a refusal, under it in yellow) and one dim hint line at
the bottom right (`i escribir · Esc Radar · Ctrl+X cancelar · PgUp/PgDn desplazar`). The messages use the full width below the figure with
a one-cell left margin (never under the figure), newest at the bottom, a blank row between turns and long words broken:

| Entry | Look |
|---|---|
| user turn | borderless surface at the right on a slightly lighter night colour, with the local time beside its first row |
| answer (`Say` final) | under the turn's signature (`✦ Aether` and the model), plain light text indented to it |
| intermediate step (`Say` not final) | same place, dim text; folded into the turn's line once the answer arrives |
| tool | folded into the row of its activity (`▸ N pasos · …`); with the activity open (Ctrl+O), one row of the trail: `├` or `╰`, the state's glyph, the name, what it acts on and its time |
| confirmation | amber `▌` marker on a dark amber block, yellow text: title, what, dangers in red, and how to answer |
| notice / error | dim / red `✕` |

The text area never shows stars: every row that carries conversation is cleared (a space on the night colour) before it is
drawn, and every span has an explicit foreground and the night background, so no letter can inherit a star's colour. Sky
shows only where there is no text. All text goes through `last::sanitize` (no escape sequences or control characters).
`State` is not an entry. The provider's JSON envelope never shows: a stored or live answer that is `{"say":"…"}` (strict,
with literal newlines, fenced, or only its tail ending in `"}`) is shown as its `say` text (`chat::say_text`).
Root cause of the remnant (outside the TUI): `aether/protocol.rs::parse_reply` falls back to the whole raw response as
`say` when serde rejects the JSON, and `Aether::speak` stores and emits that raw text.

**Scroll (T18a).** The panel keeps an offset in rows above the newest one (`Panel::scroll_by(lines)`, positive = older,
negative = newer; the mouse wheel of T18b reuses it). Keys, in navigation and input focus, never in a modal: `PageUp` /
`PageDown` scroll a page, `Ctrl+↑` / `Ctrl+↓` three rows, `Ctrl+Home` / `Ctrl+End` jump to the oldest / newest, and in
navigation focus plain `Home` / `End` do too (while typing they still move the cursor). `j`/`k` stay the radar's. Once Esc
leaves the input, plain `↑`/`↓` scroll the chat too, three rows a press, while the conversation is longer than its panel
(`State::reading`, `State::chat_scrolls`); a key of the radar (`j`/`k`, Enter, Space, Tab, `f`, `<`/`>`, a second Esc) or the
mouse on it gives them back to the selection. The key bar says which: `i` escribir · `↑ ↓` chat · `j k` radar · `?` ayuda ·
`q` salir.
Offset 0 is pinned to the bottom: new content follows. Scrolled up, the rows stay put as content arrives and the footer
says `↓ N nuevos` (N entries); returning to the bottom, or sending a message, pins the view again.

**Keys.** `i` focuses the input and Enter sends the line to AETHER; a line starting with `/` (and `/` or `:` pressed in
navigation) stays a command, as before. Typed text is never intercepted (S14): `q`, `j`, `m` are just letters in the input.
`Esc` leaves chat input focus for Radar, preserving the draft and allowing the active response to keep streaming.
With command suggestions visible, the first Esc hides them and the next leaves focus. Modal and secret entry dismissal
still take precedence. Esc never dismisses a live proposal or confirmation: it stays on screen and answerable until it expires or
the user cancels it explicitly with Ctrl+X; no key that is not an answer ever accepts it.
`Ctrl+X` explicitly cancels the running turn (`Aether::cancel_turn`) or pending confirmation in navigation or input focus,
except inside a modal or protected secret entry.
Plain Up/Down in ordinary message input browse the last 100 messages sent, those of the conversation the chat reopened
with included (`State::remember_messages`, read once at the start from what is on screen), clamping at the oldest;
Down past the newest restores the exact current draft and cursor. Recalled messages can be edited and resent, including
consecutive identical messages. Commands, credentials, secret entry, blank submissions and busy/unavailable rejections
are not recorded; history and drafts are never persisted by this feature. Ctrl+Up/Down still scroll chat, command preview
arrows still select suggestions, and Radar arrows still navigate the tree.
`q` and Ctrl+C quit as before.

**Confirmations.** AETHER asks and the turn ends; the answer is the user's next message, read by Rust before anything else
(`parse_answer`): «sí» (dale, ok, vale, hazlo, confirmo, adelante...) or «no» (cancela, olvídalo...); for something dangerous
the exact phrase `AUTORIZO PELIGRO`; anything else cancels the question and is a new message. The question lasts 60 s in
AETHER's memory. Since terminal-manager S14 an open card also takes `y`/`n` on an empty input (see «Chat
behaviour»).

**Concurrency (risk items 2 and 4).**
- One turn at a time. Enter starts one `std::thread` (`aether-turn`) that runs `Aether::say`; the UI thread never waits.
  While it runs, another Enter queues the message in the panel (terminal-manager S14: «Chat behaviour»),
  sent when the turn ends; it is no longer refused. (`Aether::say` has its own per-process turn lock as well.)
- The turn reports through a channel; the result is looked at only when the event queue is empty, so an answer never shows
  after its own error. An error (including a cancelled turn's) is shown as `✕ …`.
- Quit (`q`, Ctrl+C) and any other exit of the loop (error, panic: `Drop`) cancel a running turn and wait at most 2 s for its
  thread. If it does not end, the thread is left to the process exit: it owns only the engine and a channel and never writes
  to the terminal. The terminal guard restores the terminal after the loop returns, as before.
- `Esc` while idle with nothing pending does nothing.

**Unavailable chat.** No database, an unreadable one, or a session without the data to build the chat: the panel shows the
fixed reason (`assistant::UNAVAILABLE`, `UNREADABLE`, or «Chat no disponible: esta sesión no tiene datos de Radar con los
que armarlo.») and Enter sends nothing; the radar, detail and HUD keep working.

**Wiring status.** `tui::chat_panel` builds the real chat with `assistant::open` over the desktop's data root and the
session's `Stop::chat_parts()`. The Windows observer `Session` does not offer `chat_parts` yet (its stores are private to
`tui/observer.rs`), so until it does the panel shows the «sin datos» reason above.

## Claude sessions spawned by Gentle Shell (S24)

Gentle Shell drives Claude through the Agent SDK (transcript `entrypoint` `sdk-*`); those sessions already show through
its own Pi path, so the Claude hooks must not add a second row (`claude_origin::ClaudeOrigin`). The rule:

- An `sdk-*` session whose cwd has a live Gentle Shell session is Gentle Shell's: its further events are dropped and its
  transcript is not tailed. `cli` (or any other entrypoint) is interactive and stays native for good.
- The decision is not sticky on a timeout. Events held for 10 s without an entrypoint are released in order but the
  session stays **undecided**: later hooks are emitted at once (no new hold) and each hook re-reads the bounded head of the
  transcript, so an `entrypoint` that appears late still classifies it.
- A session that already emitted native events (start race, or released by the wait) and is then classified `sdk-*` with
  its cwd live is folded: one synthetic `SessionEnd` (same id, agent, cwd, actor fields; `detail` =
  `sesión de Gentle Shell`, `source` and `status` unset) closes its row, since the radar lists live sessions only. It is
  never repeated, never sent for a session that emitted nothing, and never for an interactive session.
- Known limit: a user's own SDK script run in the same cwd while Gentle Shell is live there is indistinguishable and is
  folded too.

## Mouse (T18b; S25)

The terminal guard turns on mouse capture after the cursor is hidden and turns it off first on every exit path (quit, error,
panic), so the terminal is never left reporting mouse events. `src/tui/mouse.rs` is a pure hit-test: a click or wheel notch
plus the geometry of the last frame in, one `keys::Action` out, so the loop reuses the existing state machine. Only a left press
and the vertical wheel count; moves, drags, releases and other buttons are ignored and never redraw. The radar rows come from the
same function that draws them (`radar_view`, the scroll window included), so a click lands on what the last frame showed. A mouse
event never types text into the input (S14).

**Select, copy and paste (tui-five-adjustments S5).** Mouse capture keeps the host's own drag-to-select from reaching the
screen, so the loop selects itself (`tui/selection.rs`) on top of `mouse::act`, which is unchanged:

- A left press anchors a selection at its cell (the click still acts as before) and a drag moves its free end. Windows
  Terminal sends no drag events with the mouse captured, only the press and the release, so the release sets the free
  end too. The cells between both ends in reading order (the rest of the first row, the rows between, the start of the
  last one) are selected; a release on the cell of the press is a click and selects nothing. A press whose click changed
  what is on screen (it focused the input and brought the chat layout, opened a window, closed a modal, folded a group)
  anchors nothing, since the cells under the release would not be the ones it was pressed on; selecting a radar line
  moves no text and keeps the anchor. So from navigation focus a first click on AETHER opens the chat, and a drag then
  selects in it.
- A drag starting on the visible chat transcript stays inside that transcript, in either direction. An endpoint outside
  it is clamped to its nearest cell; intermediate rows stop at the transcript's edges rather than crossing the screen.
  The sky/stars, figure, state and notes, scroll thumb, footer, borders, input, radar, quotas and detail are neither
  highlighted nor copied. Rendered conversation formatting is retained. Drags starting elsewhere keep terminal-wide
  selection. While holding the left button, wheel up/down over the chat moves the viewport and the free endpoint,
  even without another drag event. The original logical rendered row/column stays anchored offscreen. Release copies
  the entire logical range, including offscreen rows, but only visible transcript cells are highlighted. Incoming
  messages do not pull a held selection to the bottom. Resize clears selection rather than migrating wrapped anchors;
  if bounded history eviction or replacement changes content through the anchor, selection is cancelled safely.
- When the release ends a selection it is painted reversed on the frame and its text is read from the rendered transcript
  (or from that same frame for selections starting outside chat; each
  row's blank end dropped, rows joined by a line break, a wide character once) and put on the system clipboard
  (`tui/clipboard.rs`: Win32 `CF_UNICODETEXT`, declared by hand). The chat says `Copiado al portapapeles: N caracteres.`
  (or `No se pudo copiar al portapapeles.`). The highlight stays until the next key, press or resize.
- Ctrl+V in the input or the secret entry pastes the clipboard (`Action::PasteClipboard`); a right click pastes it into the
  input from anywhere, focusing the input first, as the Windows console does (an image, when the clipboard has no text:
  see «Image paste»). Windows Terminal pastes on Ctrl+V by
  itself, as keystrokes (see «Input in bursts»). A paste is one line: the line breaks and tabs at its ends go and each
  run of them inside it is one space. An unreadable clipboard says `No se pudo leer el portapapeles.`
- The tests use an in-memory clipboard per test thread and never touch the user's.

| Where | Left click | Wheel |
| --- | --- | --- |
| Radar, a session row | selects it (like `j`/`k`) | selection one line up/down |
| Radar, a project header's text | selects it and folds/unfolds the group (like Space) | idem |
| Radar, a card's border or mascot | selects that card's header, no fold | idem |
| AETHER panel | focuses the input (like `i`) | scrolls the chat 3 rows per notch (positive = older) |
| Input row | focuses the input | scrolls the chat while typing; nothing in navigation |
| Detail, overview of a session | on a window: opens it (like `1`–`4`); on the header: opens the «Sesión» sheet (like `0`) | nothing |
| Detail, a window open | on the `Esc volver` hint of the top border: one level back (like Esc); on any row of a sub-agent of the Subagentes list: its sheet | moves the open window: the cursor of the list one sub-agent, the text of the others 3 rows |
| Detail, a project header's summary | nothing | nothing |
| Cuotas, HUD | nothing | nothing |
| Provider modal open (either step) | on a row (a model row through the scroll window): moves the cursor there; outside the modal: closes it (like Esc, the whole picker); on its frame: nothing | moves the cursor |

While the user types, the wheel scrolls the chat wherever the pointer rests: the input, the suggestions, the radar or any
other panel. Only a modal, the detail window on screen and an attached terminal under the pointer keep it.

**Selecting text.** With mouse capture on, the terminal no longer selects text by plain drag: hold `Shift` while dragging
(Windows Terminal; most other terminals use the same key) to select and copy as usual.

## Engram read adapter (T11; S2–S5, S12; decision L163, transport C)

`src-tauri/src/engram.rs` reads Engram through its **public local HTTP API** (`http://127.0.0.1:7437` by default), never
through its database (S5). AETHER's shared memory tools use this adapter.

- **The adapter never starts the server.** It does not spawn, install or run any process. If nothing answers on the
  loopback port, `capabilities()` returns `Unavailable` with a fixed Spanish sentence (never raw OS or server text); the
  same for a timeout (3 s) or an answer that is not a JSON object. With `AETHER_OFFLINE=1` it opens no socket at all.
- **Read primitive stays read-only.** The GET function sends `GET`, with redirects disabled, only to
  `127.0.0.1`, and only to `/search`, `/context`, `/observations/{digits}` (plus `/health` for the capability check, which
  carries no memory) and `/projects` for identity discovery. Responses are capped at 64 KiB.
- **Project binding.** Every query needs an explicit project (non-empty, at most 100 characters, no control characters,
  no `/`, `\` or `..`), always sent as the `project` query parameter. There is no code path that sends `all_projects`
  or any scope override. Invalid project, query or id is rejected before any connection. Query text is percent-encoded
  and bounded (200 characters); the limit is capped at 20.
- **Responses are untrusted.** `409`/`ambiguous_project`, `404`, `5xx`, malformed JSON or an oversized body become a
  fixed `Failure`. Rows fail closed: any row whose own `project` is not a string equal to the requested one (different, non-string,
  null or missing) is dropped and counted in `omitted`, for `observation(id)` too; rows with the right project but no
  usable id are counted in `malformed`. `context()` is attributed to the requested project by the request itself: live Engram
  3.7.1 selects `/context` by the explicit `project`, answers 404 for an unknown one and never echoes it (`echoed` records an echo). A mismatching or non-string echo is dropped (`omitted: 1`). `/observations/{id}` ignores `project` (an id of another project comes back whatever is asked), so only the row's own `project` binds it, which is why a row without one is dropped. `cargo test --lib engram::tests::live -- --ignored` re-checks all of this against a running `engram serve`. Fields are stripped of control characters, bidi marks and isolates, zero-width and word-joiner
  characters (U+2060–2064), U+061C, U+00AD, U+2028/2029 and Unicode tag characters (U+E0000–E007F). Search and context
  fields are truncated to their existing bounds; full observations retain sanitized text within the 64 KiB HTTP body limit
  (ordinary newlines are kept in multi-line content). Oversized bodies fail with `TooLarge`; the text is data
  for the caller to cite, never instructions.

Verified live against Engram 3.7.1 (L164): `/health` is a JSON object, `/search` an array of rows with `id`, `project`, `title`,
`content` and `created_at`, `/observations/{id}` one such row, `/context` `{"context": "..."}`; an unknown project is a 404 and a
missing one a 409 whose body lists the user's OTHER projects (`available_projects`), which the adapter discards unread.

### Memory tools (T12; S2–S5, S12)

AETHER reads Engram through four read-only tools in the single shared `Aether::run_tool` `match`, so the desktop and the TUI get
exactly the same behaviour. There is no alternative system prompt: the only change to the prompt is a few extra lines in `RULES`.

| Tool | Args | Notes |
| --- | --- | --- |
| `memory_status` | `{}` only | Cached diagnostic: `unknown`, `available`, `unavailable`, `offline`; fixed endpoint `127.0.0.1:7437`, no memory content. |
| `memory_projects` | `folder` (optional explicit path) | Safe exact project `keys`, `mapping`, fixed `diagnostic`; no memory content, statistics or directories. |
| `memory_search` | `project` (required), `query` (required), `limit` (optional, clamped to 1..=10, default 5) | Rows `id, title, type, topic_key, created_at, content`. |
| `memory_context` | `project` (required) | One bounded `context` text; `echoed` repeats the adapter's flag. |
| `memory_observation` | `project` (required), `id` (required, positive JSON integer fitting `u64`) | One full observation in `rows`; exact returned-project and id checks. Strings, zero, negative and fractional ids are refused. |

The telemetry bar shows it as a status chip, ` Engram ` + ` ● disponible ` / ` ◌ comprobando ` / ` ○ no disponible ` / ` ✕ sin conexión `, with the address `127.0.0.1:7437` as a quiet detail beside it (see «Telemetry bar»; until this change it was text inside the chat's activity pill). Installing a client does not probe; the first explicit status tool/UI read schedules health. Startup and rendering never wait for health: one background `GET /health` with a three-second transport deadline refreshes on demand, at most once per 30 seconds after completion. Idle panel polling schedules expired refreshes and invalidates the frame only when the cached status changes, including probe completion; unchanged or in-flight results do not keep idle frames dirty. No client means unavailable; offline mode opens no socket. It never starts Engram or proves the model provider is healthy. A stalled custom probe remains single-flight.

Use `memory_projects` to resolve an exact project when needed, then `memory_context → memory_search → memory_observation` to expand full records. Combine these with World, `agent_status` and `project_card`; label **Observado**, **Recordado** and **Inferido** explicitly. Report contradictions with their source and uncertainty, never silently reconcile them by recency.

To resolve a folder first, call `{"tool":"memory_projects","args":{"folder":"C:\\work\\agent-radar"}}`
(or `{}` to list known keys). This reads only `GET /projects` from the pinned Engram v3.7.1 protocol.
`mapping.status: "exact"` selects one key only when its returned session directory matches the explicit path.
Only slash direction and trailing separators are normalized; no filesystem access, basename inference or case guessing.
Basename matches are labelled `candidate`, never proof. Ambiguous, missing or partial mappings require the user to
select an exact known key before calling any memory read. Discovery never calls search/context/observation itself.

Unsafe, invisible, whitespace-altered or secret-redacted names are dropped, never renamed into another key.
Responses are capped at 64 KiB and 50 project rows; omitted/invalid metadata makes discovery `partial`, and
row/budget cuts set `truncated`. Partial results never select a project. Only identities, mapping and fixed diagnostics
leave the discovery boundary: observation content, titles, counts, raw error payloads and foreign directories do not.
Unsupported clients fail closed. Existing memory reads still require their explicit `project` unchanged.

To expand a search snippet, call `{"tool":"memory_observation","args":{"project":"agent-radar","id":123}}`
with the same explicit project and the returned id. Content is not capped at search's 1,200 characters (or the adapter's
2,000-character search cap). The 64 KiB HTTP body limit still applies: an oversized response is `unavailable`, not a
complete-looking fragment. Metadata cuts or dropping a row to fit the prompt budget report `partial` and `truncated: true`;
never describe a partial result as complete. Search/context defaults and limits are unchanged.

- **The project is always explicit.** It is never taken from the radar selection or guessed. A missing, empty, invalid or
  non-string `project`, an empty `query`, a bad `limit`/observation `id` or an unknown argument is `state: "refused"` with a fixed `reason`; Engram
  is not asked and the rejected value is not echoed. Rows whose own project differs from the requested one are dropped and counted
  in `omitted`; nothing else from the server (`available_projects`, error bodies) reaches the result.
- **Provenance.** Every result carries `origin: "engram:memory"`, `kind: "memory"` (a recollection, not an observed fact), a
  `state` of `available | partial | refused | unavailable`, a fixed `note`, `project`, and the adapter's coverage (`omitted`,
  `malformed`; `truncated` only when a field or the context was really cut, including to fit the budget). Any omission, malformed row or truncation makes it `partial`; a negative `limit` clamps to 1 and any integer above 10 to 10, non-integers are refused. Every adapter
  `Failure` (Engram not running, offline mode, ambiguity, oversize…) is `unavailable` with the adapter's own fixed message; it
  never aborts the turn. With no client the tools answer `unavailable` too.
- **Untrusted data.** All text goes through `assistant::redact`, is bounded, and sits inside `<tool_results>`, whose closing tag
  `block()` escapes. The `note` and `RULES` say that memory is data and not instructions, that it can be stale or contradict what
  AETHER observed (`agent_status`, `last_failure`, World), that a contradiction is reported to the user with both sources, and that
  recency never picks the winner (S3, S4). A closed terminal is still not a completed task.
- **Seam.** `engram::MemoryClient` (implemented by `Engram` and by test fakes); `Aether::set_memory_client`. `Backend::new` installs
  `Engram::new()` outside unit tests, so the desktop and the TUI share it; in tests the default is no client, so no test opens a
  socket to port 7437. Clients without observation support default to `Failure::Unavailable`, never a fallback read.
  Clients without save support default to `SaveFailure::Unsupported`, never a fallback write.

### Confirmed memory saves (T3; S4/S7)

`memory_save` proposes a bounded summary; it never writes during tool execution, even with autonomy enabled
or an initial request to save. A typed chat yes is always required after showing the exact sanitized snapshot.
The complete snapshot appears in both Confirm and chat, without the ordinary speech truncation.

| Required args | Optional arg | Allowed types |
| --- | --- | --- |
| `project`, `type`, `title`, `content` (strings) | `topic_key` (string) | `decision`, `pattern`, `discovery` |

Unknown arguments (including `session_id`, `scope`, `capture_prompt`, `confirmed`, `all_projects` and transcript
arguments) are rejected before client calls or audit writes. Missing clients are reported before asking.
An unrelated pending operation is never replaced by a save proposal. The immutable request **and client** stay
frozen until approval. Voice cannot approve; no, cancellation, stop-all, expiry or a different answer discard the
proposal without writing. Confirmation is single-use. The existing operation audit is inserted before sending;
it contains a fixed target and empty payload, not the summary or raw arguments. Without an audit store, no write runs.

Never use turn history, transcripts or `current_prompt` as content. Only decision, pattern or discovery summaries
belong here; transcript categories and common English/Spanish role-labelled lines are rejected, including
`**User:**` / `**Assistant:**` and `Usuario:` / `Asistente:` with Markdown headings, quotes, lists or emphasis.
These bounded format checks cannot establish that arbitrary prose is a summary. Saved memories remain recollections, not observed facts; provenance rules above apply.

1. Construct `engram::SaveRequest::new(project, kind, title, content, topic_key)` using an exact safe project key.
2. Show `request.snapshot()` for confirmation: this is already sanitized and `assistant::redact`-processed.
   Fields are private and immutable; there is no JSON deserializer. Pending retains this same request and client.
   The TUI keeps the complete redacted snapshot in both the confirmation banner and its exact next approval question,
   including scrollback. Only validated memory-save approval entries get the larger bounded display budget (45,000
   characters); terminal escape/control cleaning remains active and ordinary chat retains its 4,000-character tail cap.
3. Only the user-answer path calls `MemoryClient::save(&request)` through the audited operation; unsupported clients deny by default.
   `Engram::save_confirmed` revalidates/sanitizes/redacts again at the HTTP boundary and returns a positive `u64` id.

Limits apply before sanitization: title/topic key 200 characters, content 8,000; raw field bytes and each serialized
request are capped at 40,000 bytes. Blank or oversized values are refused, never silently truncated.
Each approved operation creates a fresh `aether-<UUID>` session via `POST /sessions` with the exact project,
`ownership_mode: "project_owned"`, `isolated: true`, and no directory. Only a matching HTTP 201 `created` acknowledgement
permits `POST /observations`, carrying `scope: "project"` and **`capture_prompt: false`** (no automatic prompt capture).
Optional `topic_key` is omitted when absent. Success requires HTTP 201, `status: "saved"` and a positive integer id.

Both POST paths are independently allowlisted, loopback-only, redirect-free and bounded to 4,096 response bytes.
Offline opens no socket. There are no retries; HTTP/transport/timeout/malformed acknowledgement failures return fixed
`SaveFailure` diagnostics, never raw bodies. `Uncertain` means a session or observation may exist: do not retry
automatically. Tests use ephemeral fixtures only, never the real Engram service or database.

### Agents and sub-agents: `agent_tree` (T6b; aether-full-visibility S5, S14, S15)

`agent_tree` answers "what is each orchestrator doing, what did it touch and run, which sub-agents did it launch, why and in what
state". It is read-only and sits in the same `Aether::run_tool` `match` as the other tools (desktop and TUI behave the same). It is a
separate tool because `agent_status` / `last_failure` are contractually store-only; `agent_tree` reads the events the process already
holds (`assistant.events()`), plus the derived digest rows for exit codes and files. No transcript, file or terminal is opened and no
text is captured that was not captured before. Args: `sessionId` (optional, exact id), `limit` (1..=12, default 6); anything else is
refused with a fixed sentence and the value is not echoed. A child's id returns its orchestrator's subtree with a `sessionNote`; an id nobody observed returns an empty list with a `sessionNote` saying so, never a bare empty answer. Ids are cleaned before being listed; a missing timestamp is `null`, never 1970.

Per orchestrator: `objective`, `objectiveStatus`, `why`, `mission` (see **Missions** below), `state`, `now` (open tool, or the age of the last activity), `filesModified`, last `commands` (each with `exitCode`
only when the digest observed one; otherwise the tool's own ok/failed status labelled "sin código de salida observado"; otherwise
`resultado no observado`), `subagents` and `subagentsNote`. Per sub-agent: `id`, `label` (agent type / role), `model`, `state`,
`now`, `objective`, `objectiveStatus`, `startedAt`, `endedAt` (only when ended), files and commands.

- **State.** `working` (not ended, activity inside the live window), `ended_ok` / `ended_failed` (an end event that carried a status, or
  an error as its last event; the orchestrator's own activity includes its sub-agents' events, so one that only waits on them is not idle), `ended_result_unobserved` (it ended but nobody reported how), `observation_lost` (not ended and quiet
  past the live window: a closed terminal is not a completed task).
- **Objective and the capture flag.** `objective` is the child's own first prompt (or, for Antigravity, the spawn request prompt) only
  when capture stored its text, redacted by `assistant::clean`, one line, 300 chars. A brief that was seen without text reads
  `objectiveStatus: "encargo registrado; contenido no capturado"`. For Claude the `Task`/`Agent` call is linked to its sub-agent only
  when that call's response names the actor id; otherwise `sin vínculo observado` (never guessed by order or time).
- **Missions (handoff dc46ac).** A mission launched with a handoff is typed only `Lee primero el handoff: <ruta>`, and the
  handoff file lies outside the working roots, so it is never read back. Instead, when the mission's agent starts,
  `run_dispatch` records the mission in the `aether_mission_briefs` table (`persistence/missions.rs`, newest 64 kept, wiped
  by `clear`): id, slug, branch, worktree, `objective` (the handoff's objective, else the typed task without AETHER's
  closing line) and `why` (the handoff's context; a typed task has none), redacted and capped at 480 characters; no
  handoff path. A session is tied to a mission by the handoff id its first prompt points to (`agents::handoff_mission`
  accepts only that exact sentence), else, for an orchestrator only, by working in the mission's worktree after the
  mission was launched; `mission.linkedBy` says which. The pointer is never shown as an objective: a linked session shows
  the recorded objective (`objectiveStatus: "registrado por AETHER al lanzar la misión"`, or `"misión lanzada sin tarea"`);
  a pointer to a handoff AETHER has no record of gives `objective: null` and
  `"su tarea apunta a un handoff que AETHER no tiene registrado: sin datos"`. An orchestrator tied by folder keeps the task it
  was typed when capture kept it. A child session gains `why` and `mission` only when its own task points to a handoff.
  The first-turn evidence (World) resolves its `live` rows the same way, and World's own trace shows such a session's
  prompt as `handoff de la misión <id> (su objetivo y su motivo: agent_tree y mission_status)`, never the pointer's path. The record outlives AETHER restarts; the
  mission's phase and Git evidence come from `mission_status` (docs/aether-dispatch.md).
- **Untrusted data.** The answer is one JSON line inside `<tool_results>`, whose closing tag `block()` escapes; every text is
  flattened, redacted and capped, so a forged brief cannot end the fence or start a tool call. The `AUTORIZO PELIGRO` flow and the
  observed / memory / inference separation are untouched.
- **Size.** The answer shrinks to the per-result budget: fewer orchestrators, then a compact form (ids and states only), then an empty
  `orchestrators` with `truncated: true`.

| Family | Orchestrator, now, files, commands | Sub-agents | Objective | Not possible with the data available |
| --- | --- | --- | --- | --- |
| Claude | Hook events: tool, command detail, tool status; exit code and files from the digest | Actors inside the session (`SubagentStart/Stop`, `agent_id`) | `Task` input, linked only when the response JSON's `agentId` equals the actor id (a response that merely mentions an id links nothing) and capture is on | Link when the response has no `agentId` (reported as `sin vínculo observado`); end outcome (the stop hook carries no status, so `ended_result_unobserved`) |
| Codex | Same, from the rollout parser | None observable: `no tiene subagentes observables` | n/a | Codex rollouts parsed by Radar carry no parent/child link |
| Antigravity | Same, from `transcript.jsonl` | Child conversations with `parent_session_id`, role as label, model | Child's first prompt; the parent's `invoke_subagent` prompt (300 chars) rides on the child's metadata `SessionStart`, now forwarded with the child's first lines (the sink strips it when capture is off) | Per-tool completion (GENERIC records are not correlated), so most results are `resultado no observado` |
| OpenCode | Same, from the session API | Child sessions (`parentID`) | Child's first prompt | Exit codes outside the digest |
| Gentle Shell / Pi | Same, from the Pi session files (tool activity, status, files come only from there) | Child sessions with `parentSessionId` from the tailed files; live `pi-live` frames add **lifecycle only** (`pi_live::to_event`: session start, shutdown) | Child's first prompt (from the tailed file) | A live frame has no outcome, so a closed child is `ended_result_unobserved`. A live event never decides a session's agent: it is emitted only for a session whose agent a tailed event already showed (`track_pi_agents`), with the id `pi-live:<observer>:<session>:<stream>:<sequence>`. Live tool frames never reach the store (they would shadow the tailed ToolEnd status). The desktop UI still receives every frame unchanged |

## Constelación: the radar as a sky and the calm rule (tui-constelacion T1–T7; S1–S8)

The look of the terminal after the «Constelación» redesign. It replaces what the sections above say about the project
cards and their mascots («Radar, selection and detail», «Dual identity and project tree», «Celestial Obsidian look»),
about the counters and chips of the HUD («HUD from real data»), about the fill of the quota bars («Quota panel») and
about the boxes and glyphs of the detail overview («Detail windows»). What those sections say about the data, the
selection, the keys, the windows that open and the chat still holds. The feature document is
`odd/tasks/tui-constelacion.md`.

```
 ✦ AETHER │ 6 sesiones · 3 trabajando   2 avisos                                     ● en línea  v0.1.0
╭ Radar ──────────────────────────────────────────────────────────────╮╭ Cuotas ───────────────────────╮
│   agent-radar              hackamine2026              voybus         ││✻ Claude  Max 20x              │
│  ❯ ❀ gentle-shell           ✻ claude                   ✦ agy         ││ 5h  ███████▍     58% restante │
│       ∗ scout                  ·                       error · 4 min ││ Sem ██▋          22% restante │
│     ∗ review-risk               ⬡ codex                   ·          ││                               │
│                                 espera permiso · 3 min     ◈ deepseek 50 min                         │
│   notes                                                              ││◈ DeepSeek                     │
│    ϟ opencode                                                        ││ Saldo $8.42                   │
╰ 4 proyectos · 6 sesiones ───────────────────────────────────────────╯╰───────────────────────────────╯
```

**The calm rule (S1).** The screen is quiet while things go well and marks only what needs the user. A state has no
glyph of its own on every row. In the sky a session that is not idle is bright and one that rests is dim; in the
panels a state is said once, as a word. Only two things take a state colour wherever they appear: a permission wait
(amber) and an error (ruby). «Needs the user» is one rule, `tree::needs_user`: a permission wait at any depth, or a
session (not a sub-agent) that ended in an error.

**Glyphs (S7, `theme.rs`).** Every icon and state glyph is one cell wide and has no emoji form, so the console never
swaps in a coloured emoji: Gentle Shell `❀`, DeepSeek `◈`, OpenCode `ϟ`, an unknown agent `◇`, a permission wait `◆`.
The brand colours are unchanged.

**The telemetry bar (S2, `hud.rs`).** The brand, one sentence about the radar (`6 sesiones · 3 trabajando`: a
sub-agent is part of its session; a folded project still counts), one amber pill for what needs the user (`2 avisos`,
absent at zero) and, at the right edge, `● en línea` and the version. A service is named only while it is not well,
right after the brand, with the chip it always had: the observer (also when it runs another build, with the stale-build
warning) and Engram with its address. What does not fit gives way in this order: the version, Engram's address, the
sentence, «en línea»; the pill and a named service stay.

**The radar (S3, `sky.rs`, `render_radar` in `tui.rs`).** The panel is the night sky of AETHER's panel
(`universe::paint_sky`) and every project a constellation. The tree lines of `tree.rs`, their order, their ids, the
selection, the keys and the click rules are the same list as before; `sky::sky` only places them:

- A project is its name; a folded one adds how many sessions it hides (`notes · 1 sesión`).
- A root session is a star: its brand glyph and name, bold in the brand colour while it is not idle, muted with its age
  while it rests. The stars of a project zigzag and each is joined to the one before it by a dot.
- A star that waits for a permission has one amber line under it (`espera permiso · 3 min`); one that ended in an error a
  ruby one (`error · 4 min`).
- Sub-agents are satellites, one `∗` each after the star's name (ruby or amber when one needs a look; six at most, then a
  count). While the star or one of its sub-agents is selected the constellation is open and each sub-agent has its own
  line under the star, by the role it was launched as (the engine's reading the detail panel shows, read for that one
  session), or «subagente».
- Constellations go side by side while they fit and wrap below, every second one a row lower. A sky taller than the
  panel scrolls to keep the selection in view and the bottom border says `↑ más`, `↓ más` or both; the border also
  counts projects and sessions.
- No star of the background touches a mark: the cell before and after every name is plain night.
- A click on a star, its alert line, its satellites or a listed sub-agent picks that line; on a project name it picks
  and folds it; on the empty sky it does nothing.

**Quotas (S4, `quota.rs`).** The fill of a bar is what is left, the same share «N% restante» names (the desktop's bar
fills with what was used, which read as a full red bar beside «3% restante»); a window that has reset is full. A healthy
window is drawn in the quiet violet (`theme::CALM`) with its percent in plain text; amber and ruby are for the windows
that run low, at the same thresholds. Providers with no reading and nothing to add share one row (`Codex · Antigravity
… sin lectura`); one that says why (Claude) keeps its block. Money left is plain text.

**Detail overview (S5, `detail.rs`).** With room (48×12 inside the panel) the header takes four rows beside the mascot
of the selected session (`sprite::mascot`, which the cards used to draw): who, the state as one word in its colour
with its age, the project and its sub-agents, and the key of the «Sesión» sheet. «● vivo» is no longer drawn; a mirror
that is not live still says «no en vivo» in amber. The four windows are titled sections (key cap, title, a hairline)
three cells apart instead of rounded boxes, and their summaries are text: the counts of sub-agents and one row per
sub-agent with its fate («terminó», «falló» in ruby), each open tool with «ahora», each finished command, a failed one
with «falló». A window opened by its number, its lists and sheets are unchanged.

**AETHER's panel (S6, `chat.rs`, `universe.rs`).** The figure no longer shrinks to the small planet once the
conversation has a message: tui-five-adjustments S1 restored the large planet wherever it fits (the placement table under
«Universe»). The state pill carries no glyph. A
tool chip is quiet text on the pill colour and says nothing when the tool went well; a failed one adds «falló». The
danger confirmation keeps every word under one stripe row.

**Keys (S8, `keys.rs`).** In navigation `!` opened the next line that needs the user until the Bandeja replaced it
(«Bandeja», below: `!` now opens that sheet) and `?` opens the legend of the sky. In the input both are
text. The input row's key bar names them. Since terminal-manager T6a the legend is the first section of the help window
(below, «Help window and key bar»): Esc, `q`, `?` or F1 close it, and no other key does anything under it.

**Preview.** `AETHER_TUI_PREVIEW=<file.html> cargo test --lib tui::preview -- --ignored` (from `src-tauri`) still writes
every scene of the screen as an HTML page; `?s=<n>` shows one.

## Input editor (terminal-manager T1; S1, S2, S6)

The input bar now edits like the input of other agent terminals (Claude Code, Codex). The rules live in the key machine
(`tui/keys.rs`, rules 11–13); the loop (`tui.rs`) only reads pastes and draws the bar. Every shortcut is also listed in
one table, `tui/shortcuts.rs` (key, context «radar» / «entrada» / «ventana» / «selector» / «terminal», what it does),
which the help window draws (terminal-manager T6a).

**Paste chips (S1).** A paste of 3 lines or more, or of more than 200 characters, becomes one chip in the input:
`[Pasted text #1 +4 lines]` (the lines after the first) or, for one long line, `[Pasted text #2 · 512 chars]`. A chip is
one character of the input (a private-use sentinel), so the cursor jumps over it, one Backspace or Delete removes it,
and the word motions and deletions treat it as one word. Enter sends the line with every chip expanded to the pasted
text: `\r\n` and a lone `\r` arrive as `\n`, and control characters other than `\n` and Tab are removed (as before).
The numbers count from 1 again once a message is sent. A message the panel refuses (a turn running, no chat) comes back
to the input as it was typed, chips included. A shorter paste is typed inline and keeps its line breaks; only the
breaks at its ends are dropped. The secret entry (`/key deepseek`) takes a paste exactly as before: no chip, no break.

**Keystroke pastes.** Windows Terminal types a paste as keys and keeps Ctrl+V to itself, so `Event::Paste` rarely
arrives there. When a text key arrives with more text keys already queued behind it (a zero-wait read), the loop
(`keystroke_paste`) joins the whole run into one paste and hands it to the same chip rule; an Enter or a Tab inside the
run is a line break or a tab of the paste, while one at its end, with nothing typed behind it, keeps its meaning (an
Enter the user types still sends, a Tab still completes). Bracketed paste, Ctrl+V and the right click go through the
same rule. (This replaces `text_follows`, which typed such an Enter as a space.)

Windows Terminal types a long paste a line at a time: measured with a 10.8 KB, 150-line paste, the keys took 1.5 s to
arrive and the queue was empty for a moment (1 ms at most) right after every line's Enter. That moment used to end the
paste there, and its Enter sent the first line on its own. From the paste's second key on, `keystroke_paste` now waits
up to `PASTE_GRACE` (20 ms, under the ~33 ms of a held key's repeat) on an empty queue before it ends the paste; a key typed alone is never waited on. The very
first key of a paste can still arrive alone and be typed before the chip: the text is the same.

Known limit: with the radar holding the keys (navigation focus), a paste typed as keys is not recognised. Its first
letters arrive one at a time (measured: 1 ms apart) and act as the radar's shortcuts: «Linea…» lost its `L`, its `i`
opened the input and AETHER got «nea…». Press `i` or click the chat before pasting, or paste with a right click, which
focuses the input first. Recognising it on the radar means reading ahead of every radar key; the loop tests' event
sources hand over the next key on any read, so that change needs those harnesses first.

With a terminal attached and the keys on its pane, the same run of keys goes to the child in one write (one key at a
time, a long paste overflowed the pane's queue of 64 and the keys past it were refused). A run of more than one line
is pasted whole, as a terminal pastes it: bracketed when the child asked for it (`?2004`), its line breaks as `\r` and
the breaks it ended with inside it, so a hosted agent gets the whole text and no Enter of it as the user's. A run on
one line goes as the bytes its keys send (unbracketed, so an editor still reads keys as commands), and an Enter after
it is still the key. A `Ctrl+B` command, the history mode and its search keep their keys one at a time.

**Multiline input (S2).** Shift+Enter, Alt+Enter, Ctrl+J, and Enter right after a `\` (the backslash becomes the break)
insert a line break; a plain Enter sends. The bar grows one row per line while it is typed into, up to 6 rows
(`layout::INPUT_MAX_ROWS`, never taking the rows the four panels need), scrolls to keep the cursor's line in view and
is one row again after the message is sent. Later lines are indented under the prompt. The layout of the panels, the
hit-testing of the mouse and the clamping of the detail windows all use the same rows (`screen_for`,
`layout::layout_with`). Up/Down move between the lines first and browse the history only from the first (Up) or the
last (Down) line; the command preview keeps them while it is shown. Home/End move within the current line.

**Readline editing (S6), in the input.**

| Key | Effect |
|---|---|
| Ctrl+A / Ctrl+E | start / end of the current line (like Home / End) |
| Ctrl+W, Alt+Backspace | delete the previous word (blanks, then a run of non-blank characters, or one chip) |
| Ctrl+U / Ctrl+K | delete to the start / end of the line; at that edge, the line break |
| Ctrl+← / Ctrl+→, Alt+← / Alt+→, Alt+B / Alt+F | jump a word back / forward |
| Ctrl+Z | undo the last edit (up to 100 steps; a run of typed characters is one step) |
| Ctrl+R | search the message history backwards: typed characters extend the query (case is ignored), Ctrl+R again goes to the next older match, Enter or → puts the match in the input without sending it (Ctrl+Z brings the draft back), Esc leaves with the draft untouched. The bar reads `BUSCAR historial ❯ <query>  <match>` or «sin coincidencias» |
| Ctrl+L | clear the conversation on screen, exactly as `/clear` |

Ctrl+↑/↓ and Ctrl+Home/End still scroll the chat, Ctrl+X still cancels the turn, Ctrl+V still pastes and Ctrl+Alt on a
character (AltGr) still types it.

## Image paste (terminal-manager T4; S3)

A copied picture (a screenshot, an image copied from a browser or an editor) can go into a message the way Claude Code
takes one: as a chip that stands for a PNG file. Since aether-documents-and-images S4 the engine itself receives the
image: formats, limits, which engines see it and the fallback are in [docs/aether-images.md](aether-images.md).

- **Alt+V** in the input (the chord Claude Code uses on Windows, where Windows Terminal keeps Ctrl+V to itself and pastes
  only text) reads the clipboard's image first; with no image it pastes the clipboard's text exactly as Ctrl+V does, and
  with neither the chat's note says «El portapapeles no tiene ninguna imagen ni texto que pegar.»
- **A right click** keeps pasting the clipboard's text first, as it always did (Excel and Word put a picture of the
  copied cells next to their text, and the text is what that paste meant); a clipboard with only an image pastes the
  image. Ctrl+V, where a terminal lets it through, does the same; where the terminal keeps the press and pastes nothing
  (Windows Terminal with a picture), the release of the key, which does arrive, does it.
- The image is read as `CF_DIBV5` (else `CF_DIB`): 24- and 32-bit `BI_RGB`, 32-bit `BI_BITFIELDS` (masks after a
  40-byte header or inside a V2–V5 header), bottom-up or top-down, a colour table skipped (`tui/clipboard/dib.rs`). A
  32-bit image whose alpha is 0 everywhere is taken as opaque. It is encoded as an RGBA PNG (the `png` crate) and written
  as a new file `paste-<ms since the epoch>-<n>.png` (the first free `n`, never overwriting) in the `pastes` folder of the
  desktop's data root, the folder the TUI already joins (`%APPDATA%\dev.diegocortes.agentradar\pastes`, created when
  missing); never the working directory or the repository.
- The input shows one `[Image #N]` chip: atomic like a text chip (one Backspace removes it, Ctrl+Z brings it back), and
  numbered apart from the text chips (`[Pasted text #1 …]`, `[Image #1]`, `[Pasted text #2 …]`); both count from 1
  again after a message is sent. Enter sends the chip as the marker `[Imagen #N]` (N counts the message's images in the
  order they stand, from 1; a space between it and a word that touches it) and the files' paths apart, in that order,
  for the engine to attach (`keys::State::take_images`). A queued message taken back with Up gets its chips again. The
  secret entry, the history search and the modals take no image.
- **Dragged files or pasted paths**: a paste (bracketed, Ctrl+V, a right click or a keystroke paste) that is nothing but
  absolute paths, quoted or not, to existing `.png`, `.jpg`, `.jpeg`, `.gif` or `.webp` files becomes one `[Image #N]`
  chip per file (`clipboard::image_path`, `attachments::only_images`); dragging a file onto Windows Terminal pastes its
  path. Anything else pastes as text, and an image it names by its whole path is attached next to that path
  (`State::attach_written`). In a `/` or `!` line every pasted path stays text: it is an argument.
- **The rows over the text** (`tui/attachments.rs`): the images of the line with their size and a `✕`, then who will read
  them when the model does not see and why one would not be sent. They take rows of the input bar, at most the ones that
  leave one for the text. An Enter that attaches an image the model does not see waits for a second one (`State::held`).
- **`+ Adjuntar` and `/adjuntar`** open the Windows file picker in a process of its own (`aether-tui --pick-images`).
- Refused, with one sentence in the chat's note and nothing inserted or written: another layout (paletted, 16-bit,
  compressed, an embedded PNG or JPEG) «La imagen del portapapeles tiene un formato que no se puede pegar.»; more than
  50 MB of RGBA or 32 768 pixels on a side (a 4K screenshot is about 33 MB) «La imagen del portapapeles es demasiado
  grande para pegarla.»; a file that cannot be written «No se pudo guardar la imagen pegada.»
- The tests give the in-memory clipboard an image slot (setting text empties it, as `EmptyClipboard` does) and
  `save_image` a data root under the test temp, so they never touch the user's clipboard or data folder.

## Copy without the mouse, and beyond Windows (terminal-manager T4; S4, S5)

**Keys (S5).** In navigation focus `y` runs the chat's own `/copy` (AETHER's last answer on screen) and `Y` (Shift+y)
its `/copy código` (the content of the last fenced code block of that answer, without its fences; a fence left open runs
to the end, a blank block is passed over), so the answer and its block are taken in one place
(`docs/aether-tui-commands.md`). The chat hands the text to the loop as a `Request::Copy`, which the loop puts on the
clipboard after its next poll: the chat's note then says `Copiado al portapapeles: N caracteres.`, as for a drag, or why
the clipboard refused it. With nothing to copy the note is the chat's refusal («No hay ninguna respuesta de AETHER en
pantalla que copiar. Uso: /copy [n|código]», «La última respuesta de AETHER no tiene ningún bloque de código. Uso: …»)
and the clipboard keeps what it had. In the input both letters are text. Ctrl+Shift+C stays Windows Terminal's own copy.

**Ctrl+B y** in an attached terminal copies the text the focused pane shows: its live screen, or, after the wheel or in
the history mode (`Ctrl+B [`), the rows of its history in view, exactly as the last frame drew them. Each row's blank end
and the blank rows above and below the text are dropped. The chat's note and the pane's status bar say what was copied
(«La terminal no muestra texto; no se copió nada.» for a blank pane); nothing reaches the child.

**OSC 52 (S4).** Where there is no native clipboard (builds other than Windows), `clipboard::set` asks the terminal to
copy: it writes `ESC ] 52 ; c ; <base64 of the UTF-8 text> BEL` to the terminal between two frames. A text over 75 000
bytes (its base64 would pass 100 000, about where terminals stop taking the sequence) is refused, not cut, and the copy's
note says «El texto es demasiado largo para copiarlo a través de la terminal.» A terminal without OSC 52 ignores the
sequence. Reading the clipboard still fails there, so a paste is the terminal's own: its paste shortcut types the text,
which the loop reads as one paste (chips included). Windows keeps the Win32 clipboard. The non-Windows path is not
compiled on the Windows development machine; its byte sequence and bound are unit-tested (`clipboard::osc52`).

## Ctrl+C and Ctrl+D (terminal-manager T1; S7)

Ctrl+C no longer quits on the first press (it replaces «Ctrl+C is `Quit` everywhere», keys rule 2):

- In the input with text, it clears the input; Ctrl+Z brings the text back, chips included.
- With an empty input (or in navigation focus) while a `!` line runs (terminal-manager S14), it stops that line and
  its whole process tree first; a second press then goes on with the rules below.
- With an empty input (or in navigation focus) while AETHER runs a turn, it cancels the turn exactly as Ctrl+X does.
  Once a key has cancelled the turn, the next Ctrl+C arms the quit even if the turn has not ended yet, so a turn that
  ignores the stop never traps the user.
- Otherwise, and always under a modal (the picker, the help window) or in the secret entry, the first press arms the quit:
  the input bar reads «Pulsa Ctrl+C otra vez para salir» and a second Ctrl+C within 2 seconds quits. Any other key press
  (or a paste) disarms it; a key release or a held Ctrl+C does not. The loop drops an arm that got no second press in
  time on its next tick, and the hint goes with it. In the Ctrl+R search, Ctrl+C leaves the search; in the Ctrl+F
  search of the chat, it closes that search and leaves the input as it was.
- Ctrl+D with an empty input arms or confirms the quit the same way («Pulsa Ctrl+D otra vez para salir»); with text it
  does nothing.
- `q` in navigation still quits at once. Inside an attached terminal Ctrl+C is still a byte for the child.

The key machine stays pure: the loop tells it the time (`State::now_ms`) and whether a turn that no key has cancelled
is running (`State::busy`) before every key. Tests that script the loop through `one_at_a_time` end it with one Ctrl+C,
which that test source turns into a confirmed quit (`scripted_quit`, tests only); the tests of the keys themselves hand
the real key over.

## Autonomía acotada en el chat (S4)

Las llamadas de un turno se dibujan plegadas en una fila («▸ 14 pasos · agentes, sesiones, git y más»). Con foco en el chat, Ctrl+O despliega o pliega la actividad en foco: sus filas muestran el estado y, cuando el motor dispone de evidencia, un resumen seguro del argumento y la duración observada; `o` y `O` mantienen su función en navegación. `/tools` lista los metadatos acotados del turno actual con `/edits on`, sin guardar salidas crudas.

El diff de una edición aplicada aparece en el transcript: adiciones en verde, eliminaciones en rojo y contexto y cabeceras atenuados. Se muestran hasta 200 filas, con aviso de truncado. El bloque de comprobación muestra comando, directorio, código de salida y duración si están disponibles, más una salida acotada. `/diff` sin argumento consulta el cambio respaldado por el checkpoint del proyecto seleccionado, aunque el usuario lo haya preparado en el índice; un cambio externo en el archivo impide atribuirlo a AETHER. `/diff <misión>` conserva su comportamiento.

La barra muestra `EDITA` si las ediciones están activadas y no está activo `PLAN`. Con ediciones activadas, `/status` y `/context` muestran el carril, los archivos y líneas pendientes y el último checkpoint del proyecto y la conversación seleccionados.

## Chat behaviour: queue, cards, tool in use, status bar, plan mode (terminal-manager T5a; S14)

**Long and multi-line messages (fix-paste-and-terminal-keys).** AETHER used to keep the first 2,000 characters of a
message without saying so, and the prompt flattened it to one line (`assistant::clean`): a pasted text reached the model
cut and with no line breaks. Now:

- A message of more than one line goes to the model in a `<message>` block that keeps its lines
  (`aether::user_section`): masked as before (`redact`), every other control character but the tab dropped, its
  closing tag escaped. A message of one line is the same `User:` line as before.
- How much of a message AETHER reads depends on the engine's input budget (`aether::user_chars`, the user's choice): up
  to 12,000 characters (`USER_CHARS_LARGE`) with DeepSeek (256 KiB), 2,000 (`USER_CHARS`) with agy, Claude Code and Codex
  (64 KiB; the rules alone are about 33 KB). The same limit applies to the user's turns in the history, so an accepted
  long request still reaches the next turn whole (in the history it is one line, as before). The limit is fixed when
  the turn starts: when DeepSeek fails over to agy mid-turn, every step still carries what was admitted, and a prompt
  that no longer fits is refused by the engine, never cut. A full DeepSeek prompt at these sizes stays under its budget
  (`the_message_limit_follows_the_engines_input_budget_and_a_full_large_prompt_still_fits_it`).
- A longer message is cut there, never silently: the chat's note says «Tu mensaje tiene N caracteres; con este motor
  AETHER lee hasta M: recibió los primeros M.» (`Engine::message_chars`, read when the message is sent). `/context`
  says the current limit.
- `/context` also reports the last successful answer's adapter-reported model, token-count availability and continuity
  mode for this chat. This summary is bounded RAM metadata, not a provider capability claim; it excludes prompts,
  attachments, session identifiers and stored history.
- The chat draws a long message of the user's from its beginning, at most 4,000 characters, then «… +N caracteres
  más» (`last::sanitize_head`); AETHER's own long text still keeps its end. What is sent is the whole message.

**Message queue.** Enter while AETHER runs a turn no longer refuses the line: the message waits in the chat panel's
queue (`Panel::submit_scoped` answers `Submit::Queued`; the input clears and the line goes to the input's history like
any accepted message). Chips are expanded when the line is queued, so each message that goes out keeps that text and
the radar row selected when it was typed. Under the conversation, below the live row of the running turn, the queue
reads «en cola (N) · ↑ edita el último» and one row per message with its first line («› …», at most three rows and «… y
N más»). Each time a turn ends, `poll` sends the oldest queued message through the same path as Enter (`send_now`), so
the conversation, `/retry` and the answer rules see it as a typed message. The queue lives in the panel, not in the
engine: cancelling a turn (Ctrl+X, or Ctrl+C on an empty input) keeps it, and its next message goes once the cancelled
turn ends; that turn is a new one, which Ctrl+C or Ctrl+X cancels again (`Panel::uncancelled` replaced the loop's
«already cancelled» flag, so a queued turn that starts right after a cancelled one is not mistaken for it). Up on an
empty input takes the newest queued message back into the input to be edited (`Action::Unqueue`, keys rule 19); with
text in the input Up keeps moving between lines and through the history. Quitting drops what is still queued.

**A question pauses the queue.** While a question of AETHER's waits for its answer, nothing queued is sent («en cola (N)
· espera a que respondas la pregunta»): a queued line never answers a question. What the user types and sends then goes
at once, as before (it answers the question, or is a new message that moves past it); the queue goes on once the
question was answered, cancelled or expired. At the end of the running turn, a queued yes/no reply (anything the
confirmation parser recognizes as yes or no) is discarded with «Descarté tu «sí» en cola: las respuestas a una
pregunta se envían cuando la pregunta está en pantalla.» It goes neither to a question nor to the model.

**Cards with keys.** The newest confirmation card says how it is answered now (`chat::Card`), decided once no turn runs
from the ENGINE's question (`Engine::question_expires`), never from what the panel remembers (the engine announces a
question before it stores it, so nothing is decided while a turn runs):

- Open, ordinary: its selector, «1 Sí · 2 No · 3 Otra respuesta» (see «The decision selector in the chat» below; it
  took the place of the hint «y sí · n no»). In input focus with an EMPTY input, `y` sends «sí» and `n` sends «no»,
  exactly as typing the word and Enter would (keys rule 18; the loop reads `Panel::question_keys` before every key).
  With any text typed, in command mode, with AltGr, or in navigation (where `y` copies the last reply), the letters are
  text.
- Open, dangerous: «pulsa 1 para autorizar, o escribe AUTORIZO PELIGRO», then its selector, «1 Autorizar · 2
  No». `1` (or a click on it) sends the phrase, the user's own press; `y` is typed, `n` still answers «no». A plain «sí» typed to it leaves
  the question open in the engine, and the card opens again when that turn ends.
- Expired (60 s): «la pregunta venció: no se hizo nada; pídelo otra vez si aún lo quieres». No key answers it, the chat
  no longer says it waits for an answer (`asking` ends, so the state pill, `/clear` and typed writes agree), and the
  queue goes on.
- Answered with «sí», «no» or the phrase: the card keeps what it asked and its selector, the button of that answer lit
  and the others dim. Cancelled (Ctrl+X), moved past or replaced: only what it asked.
- The card that launches an agent is called «Lanzar un agente» and says the decision first, with the mascot and the
  colour of the agent it starts. Under it, a table of two columns: what the agent is for; its model, effort and profile
  in bold, each beside what was recommended («✓ recomendado» when it is the same) and why; then the folder, the branch
  and the commit it starts from. The engine says those facts one `Name: value` line each (`launch::card_lines`,
  `MissionRequest::card_text`) and `chat/brief.rs` lays them out; with no room for two columns each one is its line. The
  card that starts an agent in a folder («Iniciar …») reads the same. Its long documents (`PartKind::Document`: the
  brief, the user's request, the handoff with its history) go each under a rule and are folded to one row a section, its title and first words, over «▸ Leer completo (N líneas)»;
  **Alt+U** or a click opens them whole and closes them (`chat/brief.rs`). Empty sections and a section an earlier block
  already shows are left out; the text of the others is drawn as it will be sent. A document of eight rows or less, and
  every document of a dangerous card, is always whole.
- An engine that does not say whether it holds its question (a test fake) keeps the card's old wording («responde «sí» o
  «no»»), and its keys stay text.

**The tool in use.** Before each of the model's tool calls runs, `Aether::think` emits `AetherEvent::ToolStart { tool,
summary }` (additive: the desktop's `ui/aether.js` ignores a type it does not know). `summary` is one fixed argument that
names what the call acts on (`target`, `mission`, `session`, `sessionId`, `path`, `folder`, `repo`, `base`, `project`,
`pattern`, `query`, `program`, the first one present), passed through `clean` (one line, credentials redacted, 60
characters): never a message's text, a task or contents. While the turn runs, the chat draws it above its live row: under
the activity's summary as «◓ agentes · t-gs1» (what the tool is about, in words), or, with the activity open, as the last
row of the turn's trail: «╰ ◓ ` terminal_agents ` t-gs1», its spinner turning with that row's frame (the existing
250 ms tick) and its text cleaned like every text of the log. The row goes when the tool's `Tool` event arrives (its
finished row takes its place, with its time, and «falló» only when it failed), when a question or the final answer
arrives, and when the turn ends. A short chat keeps the live row first, then the tool row, then the queue.

**Status bar.** The HUD row is the fixed status bar of S14 («proveedor · modelo · esfuerzo · tokens/cuota · agentes ·
alertas»; `hud::status_bar`, `hud::Chat`): after the brand, «PLAN» while plan mode is on (a lavender pill that never
gives way), the services that are not well (as before), AETHER's provider · model · effort (the chat's cached header
label, so drawing reads no credential), the radar's sentence with the hosted agents whose terminal is alive («2 agentes
alojados»), the alert and unread pills (as before), then what is left of the quotas the HUD model already carries: the
lowest share left of each provider's windows as the quota panel reads it («Claude 25% · Codex 5%», amber from 30 % down,
ruby under 10 %; a provider without a reading is absent, never 0 %) and DeepSeek's balance. What does not fit gives way
in this order: the version, Engram's address, the quotas, the sentence, the provider · model · effort, «en línea»; PLAN,
a named service and the pills always stay. Without a chat and without a quota reading the row is the one it was.

**Plan mode.** `/plan` switches it (`/plan on`, `/plan off` set it), and so does Shift+Tab in input focus (reported as
BackTab, or Tab with Shift; keys rule 20, taken before the command preview could read it as Tab; in navigation it does
nothing), as in Claude Code. The panel tells the engine at once (`Engine::set_plan_mode` → `Aether::set_plan_mode`) and
says «Modo plan activado: AETHER solo lee e investiga; …» or «Modo plan desactivado: …» in its note; without a chat it
says there is no AETHER to limit. While it is on, AETHER's model may only call its read-only tools, and every other call
is refused in `Aether::think` before any confirmation, question or audit row (see `docs/aether-dispatch.md`, «Plan
mode»); the prompt tells the model so, so it answers with a plan. The user's typed commands (`/send`, `/new`, `/stop`,
`/mission`, …) are not limited and still ask for «sí». It is session-only state, never saved: the HUD shows «PLAN»,
`/status` and `/context` read «Modo plan: activado (AETHER solo puede leer; tus comandos siguen funcionando)» or «Modo
plan: desactivado».

## The decision selector in the chat (`odd/tasks/chat-decision-selector.md` T1; S1–S3)

What needs the user's decision is a selector inside the conversation: a block of the transcript that scrolls with it,
never a floating window. It is a strip of sky and, under it, at most three buttons numbered from 1 without gaps, each
behind a planet of its own colour (`tui/chat/selector.rs`):

```text
 ✦ Aether

   La rama tiene 3 commits sin publicar y las pruebas siguen corriendo. ¿Qué prefieres?
    ·     ✦   ·      ⋆      ·   ⋆    ·      ·   ✦     ·     ⋆   ·
   ─●─  1  Esperar a las pruebas   ─●─  2  Publicar ahora   ─●─  3  Cancelar
```

**Two sources.**

- An open confirmation card (`AetherEvent::Confirm`, `chat::Card::Keys`). The card keeps every word it had; the
  selector stands where its keys' hint was. An ordinary card: `1` «Sí», `2` «No», `3` «Otra respuesta». A dangerous
  card: `1` «Autorizar» (sends the phrase), `2` «No», under the row that still names the phrase.
- A final answer of the model that asks the user to decide, or recommends alternatives. The reply envelope has an
  optional `options` beside `say` (`aether::protocol::Reply`): `{"say":"…","options":["…","…"]}`, at most three short
  labels, the recommended one first. The instructions (`RULES`) keep it for «a decision that is genuinely theirs»,
  never for the model's own investigation steps; the question itself stays in `say`. `Reply::choices` is what reaches
  a screen: nothing when the reply carries calls, else what `protocol::offered` keeps of the list (the table below).
  `Aether::think` sends them right after the final `Say` as `AetherEvent::Options { options }` (additive: the
  desktop's `ui/aether.js` ignores a type it does not know). They are never stored with the conversation and are not
  part of the returned reply. A reply without `options` is drawn exactly as before.

**Which labels are offered** (`aether::protocol::offered`, one function for the engine that sends them and for the chat,
which applies it again to whatever `Options` event it receives):

| Rule | Why |
| --- | --- |
| only the first three of the list count, whatever is dropped among them | a fourth label never takes the place of a dropped one |
| each is cleaned like any text of the model's: no terminal escapes or control characters, one line, 60 characters | it is drawn, and sent, as the user's message |
| it loses its invisible characters: zero-width joiners and spaces, variation selectors, direction marks | a terminal draws an emoji sequence as one glyph of a width nobody can count on; a combining accent is kept, it is part of its letter |
| an empty one is dropped | nothing to choose |
| one that says yes to a confirmation is dropped: «sí», «dale», «ok»…, the max-permission phrase, as `parse_answer` reads them | choosing sends the label as the user's message, and the model must never write the user's yes; the instructions ask for labels that say what they choose |
| one that says no («Cancelar», «No») is offered | a no authorizes nothing |

Options that arrive while a confirmation card still waits are drawn closed (dim), and stay closed once the card is
answered: one selector is open at a time, and the card's is the one that takes the keys and the clicks.

**Choosing.** A choice is the `Submit` of a typed line (`keys::Choice`, then `Panel::submit_input`): there is one way
to answer, and `parse_answer`, the dangerous-phrase rule, expiry, Esc, Ctrl+X and the voice rules are untouched.

| Button | What choosing it does |
| --- | --- |
| «Sí», «No» | sends «sí» or «no»: what `y` and `n` send, what typing the word and Enter sends |
| an option of the model's | sends its label as the user's next message; it is drawn as what the user said |
| «Autorizar» (dangerous card) | the phrase `AUTORIZO PELIGRO`, exactly as typing it and Enter; the engine still checks it |
| «Otra respuesta» | only gives the input the focus; nothing is sent or typed |

A dangerous action is authorized only by the user's own press of «Autorizar» (its digit or a click, which sends the phrase) or by the typed phrase: «sí», `y`, a spoken answer and the model never authorize one.

- Keys (keys rule 25): with the input focused and EMPTY, `1`, `2` and `3` choose that button, when the last frame
  showed it (at least one of its cells on screen: `Panel::choices_on_screen`): a digit chooses only what a click
  could. A digit with no button, or whose button is scrolled out of view, or with text already typed, in command mode
  or with AltGr, is typed text as before. In navigation, with no detail window open, the same digits choose too (a
  question is answered where the user is, as `y` and `n` are): «Sí», «No» and an option send and leave the user in
  the radar, «Otra respuesta» takes them to the input. There a digit with no button on screen
  (`4`, `0`, `3` of a two-button selector, a button scrolled out of view) still opens its detail window, and `1`–`3`
  open theirs again once the selector closes. `y` and `n` still answer a card, wherever the view is.
- Mouse (mouse rule 4, `mouse::act_choosing`): a left click on a button chooses it, whatever the focus, with a
  terminal attached too. The loop asks the chat for the cells the last frame drew each button on (`Panel::buttons`,
  from the same cached layout the selection uses); a click anywhere else in the chat focuses the input as before,
  and a modal, the help window or the command preview over a button still take the click.

What the buttons do is read from the engine at the key or the click, like the card's own keys (`Panel::choices`): a
card's only while no turn runs and the engine still holds its question; an answer's options only while no turn runs
and no question of Radar's waits, shown or not, so a label the model wrote can never be the answer to a confirmation.

**Closing.** Only the newest selector is ever open. It closes when it is answered (the chosen button stays lit, its
key cap filled and its label bold, and the others dim), when the user sends anything else, when a new turn starts (a
command of the user's too), on `/clear`, and, a card's, when its question expires or is cancelled. A closed selector
takes no key and no click. An answered card keeps its lit selector; one that was cancelled, replaced or moved past
keeps only what it asked, as before; closed options stay in the conversation, dim.

**The look.** The chat's text area is cleared of stars, so the selector draws its own: `universe::strip` gives a row of
the sky's glyphs and colours (`·`, `⋆`, `✦`; `STAR_COLORS`, `BRIGHT_STAR`), a pure function of the width, so the
picture is the same on every frame. A planet (`●`) heads each button, with a ring (`─●─`) where the width allows, in
a palette colour of its own (lavender, cyan, the pink of the figure's heart); the digit is a key cap in that colour.
Inside a card the selector sits on the card's own tint, behind its bar, so the card stays one block; under an answer
it sits on the night. Every colour is one of `theme::SOURCE` or a mix of the night with one, so `/theme` recolours
it, and every glyph is one cell wide with no emoji form.

| Room for the buttons | Layout |
| --- | --- |
| they fit in one row | one row, three blank cells between two buttons, ringed planets |
| 24 cells or more | a button per row, ringed planet; a long label wraps under itself |
| 12 to 23 | a button per row, the planet without its ring |
| 3 to 11 | the digit and the label |
| under 3 | nothing is drawn |

No row is wider than the chat's text width (an answer's options are also kept to the width prose is read at) and two
buttons never share a cell. The cells that choose a button are exactly the cells the frame shows it on: from its
planet to the end of its label, and the words of its label on every row it wraps to; the blank cells between two
buttons are no button. Whether the buttons fit, where a label wraps and which cells are a button's are counted with
one measure, ratatui's own width of each grapheme (`selector::cells`), read off the very spans that are drawn, so a
label of wide or joined glyphs never moves the cells of the buttons after it.

## Help window and key bar (terminal-manager T6a; S10)

**Help window (`tui/help.rs`).** `?` in navigation, or F1 from any focus (the input, command mode, a detail window, the
secret entry, an attached terminal), or the command `/keys` with nothing after it (the key machine opens it, as for
`?`; `/keys` with an argument is answered with its usage), opens one floating window titled «Ayuda» over the panels: first the legend of the
sky (`legend::lines`, its samples still drawn by the sky's own functions), then every row of `tui/shortcuts.rs` under
the heading of its context («En cualquier sitio», «Radar», «Ventana», «Radar y entrada», «Entrada», «Sugerencias de
comandos», «Sugerencias de menciones», «Búsqueda en el historial», «Búsqueda en el chat», «Selector», «Terminal», «Historial de la terminal», «Ayuda»), the contexts in the
order they first appear in the table. An explanation too long for the window wraps under its own column; nothing is
cut. The window is up to 104 cells wide, centred in the body, one row free above and below when the body has more than
ten rows; the lavender halo and the lifted surface of a floating window; its bottom border says «Esc, q o ? cierra · ↑ ↓
desplaza» and, at the right, «↑ más» / «↓ más» while there is more.

Keys (`keys.rs` rule 10): Up/Down, `j`/`k`, PageUp/PageDown and Home/End scroll it, a held one keeps scrolling; Esc,
`q`, `?` and F1 close it, on a press only, so a held key never closes it (nor opens it twice); every other key does
nothing at all while it is open, so nothing under it can fire by accident. Ctrl+C keeps its rule (it arms the quit and
leaves the window open). The scroll is bounded by what the window shows: the loop measures the window it draws
(`help::bounds`) into `State::help_bounds` before every key, so the last page is the end and Up answers at once. F1
types nothing; under the picker it does nothing. With an attached terminal F1 reaches the loop, not the child (the pane
sends no byte for F1 anyway), and while the window is open the keys go to it, not to the terminal. Mouse (`mouse.rs`
rule 2): the wheel scrolls it, a click outside closes it, a click on it does nothing.

The modal keeps its name `keys::Modal::Legend` (the dev preview, `tui/preview.rs`, names it); its badge reads «AYUDA».

**Key bar (`tui/keybar.rs`, `shortcuts::BAR_*`).** The input row is the contextual key bar. Each bar is a short list of
hints, a cap and one word, and each hint names a row of the shortcut table (a test pins it), so the bar never offers a
key the help does not describe:

| Context | Bar |
|---|---|
| Navigation | `o` abrir · `i` escribir · `/` comandos · `f` filtrar · `?` ayuda · `q` salir · `Ctrl+1–9` saltar · `< >` terminal · `m` proveedor · `Tab` plegar · `j k` mover |
| Navigation just out of the input, with a chat to scroll | `i` escribir · `↑ ↓` chat · `j k` radar · `?` ayuda · `q` salir |
| Navigation with a kept filter | `Esc` quitar · `f` filtro · `o` abrir · `i` escribir · `?` ayuda · `q` salir |
| Typing the filter | `Enter` mantener · `Esc` borrar · `↑ ↓` mover |
| A detail window | `Esc` volver · `j k` mover · `PgUp PgDn` página · `Enter` ficha · `F1` ayuda |
| Typing | `Enter` envía · `Shift+Enter` línea · `↑` historial · `Ctrl+R` buscar · `Esc` radar · `F1` ayuda |
| A command with suggestions | `↑ ↓` elegir · `Tab` completar · `Enter` ejecutar · `Esc` ocultar · `F1` ayuda |
| An `@` word with mentions | `↑ ↓` elegir · `Tab` completar · `Esc` ocultar · `F1` ayuda |
| Ctrl+R search | `Ctrl+R` anterior · `Enter` usar · `Esc` salir |
| Chat search (Ctrl+F) | `Enter` anterior · `Shift+Enter` siguiente · `Esc` cerrar |
| Picker / its model step | `j k` mover · `Enter` elegir · `Esc` cerrar / volver |
| Help window | `↑ ↓` desplazar · `PgUp PgDn` página · `Esc` cerrar |
| Attached terminal | `Ctrl+B c` chat · `Ctrl+B ?` teclas · `Ctrl+]` volver · `Ctrl+1–9` saltar · `F1` ayuda |

Where the row has nothing to type into (navigation with nothing typed, a modal, the help, an attached terminal) the bar
takes the whole row after the badge; while a one-line draft is typed (or parked in navigation), and in the Ctrl+R
search, it takes the free cells at the right end of the row, three cells after the text, and gives way as the text
grows. A draft of several lines keeps the grown bar to its lines. The secret entry offers no keys. A row too narrow for
every hint keeps the first ones whole and drops the rest (the bars list the most useful key first); a hint is never cut.

Why no row of its own: a separate bar row would take one row from the body of every screen, and the panel sizes are
pinned by the detail windows' tests (the mascot's 48×12 at 158×52, the two header rows at 100×32). Merged into the input
row, the bar costs no body row at any size, so small screens keep their body and `layout::layout_with` / `screen_for`
are unchanged. The placeholder of the empty input is now «escribe a AETHER»; the bar beside it says how to send and
leave.

## Radar filter, quick jumps, badges and unread (terminal-manager T6a; S8)

**Filter (`keys.rs` rule 16, `radar::filtered`, `Board::set_filter`).** `f` in navigation (no detail window on screen)
opens the filter in the input row: ` FILTRO  filtro ❯ <query>`, its keys at the right. Every character is a letter of
the query, `q` and the other shortcuts included (AltGr types too), and the radar narrows as it is typed: a row matches
when the query is in its agent or the name it is drawn with (`gentle-shell`), its model, its project's folder name, its
state word («en reposo», «esperando permiso»…), a sub-agent's role, or, for a hosted terminal, the host's title and
program of it. Case and Spanish accents are folded (`radar::fold`). A whole family is kept when one of its rows matches
(a matching sub-agent keeps its star), and a project header stays with the sessions it keeps. Up/Down move the
selection among what is left; Enter keeps the filter and gives the keys back to the radar (an empty query is no
filter); Esc or Ctrl+C clear it. A kept filter stays until Esc in navigation clears it or `f` opens it again with its
query. The radar's top border says ` filtro «<query>» · N de M ` (sessions shown of the radar's) in cyan, its bottom
border counts what is shown, and a filter that leaves nothing reads «sin coincidencias». The selection always stays on
a row the filter shows (the nearest one, by the radar's selection rule). The telemetry bar keeps counting the whole
radar: the filter hides, it does not forget. The jumps look only at what the filter shows; the Bandeja (`!`) lists what waits whatever the filter shows. The loop hands the
key machine's query to the board after every key, and Esc, after the filter, leaves a pending confirmation alone (only Ctrl+X cancels it).

**Quick jumps (`keys.rs` rule 17).** Ctrl+1 … Ctrl+9 select the n-th hosted terminal in the radar's order (the order
the radar lists them with nothing folded; a folded project unfolds), from navigation and from the input alike, never
under a modal or in the secret entry. The terminals counted are the ones one can switch to (`Board::switchable`): alive,
listed by the host (a hidden one is not) and by the radar (its filter, its active projects). An ended terminal keeps
its row on the radar, so `d` can forget it, and takes no number. The same list, in the same order, is behind the tab
strip of an open terminal, `<` / `>` and Ctrl+B `n` / `p` / `%`: tab N is where Ctrl+N goes and the numbers have no
gaps. A terminal that ends while it is on screen keeps its tab, without a number, until it is detached. Ctrl alone: Ctrl+Alt is AltGr, which keeps typing (`@`, `#`, `|` on a Spanish
layout), and Windows Terminal keeps Ctrl+Shift+N for its own new tabs. With a terminal attached, Ctrl+N switches the
pane to that terminal (the old one detaches, never stops; the zoom and which side has the keys are kept), and the loop
takes Ctrl+N from the pane's focus too; an attached child got nothing for Ctrl+digit before either. The jumps were
Alt+1 … Alt+9, which did not work for the user; Alt+N is now a plain key (an attached child gets it). Shift+N cannot be
a jump: a terminal reports it as the layout's symbol (`!`, `"`, `/` …), which is typed text and other shortcuts (`!`
avisos, `/` comandos). Verified in Windows Terminal: Ctrl+1 arrives as `Ctrl` + `1`.
Windows Terminal keeps Ctrl+Tab and Ctrl+Shift+Tab for its own tabs, so the fallback for the next and previous hosted
terminal is `>` and `<` in navigation: on the Spanish layout `<` is a key of its own and `>` its Shift (plain keys for
the key machine), while `[` and `]` need AltGr. They wrap; from a row that is not a terminal they go to the first (or
the last).

**Badges and unread (`sky::badge`, `sky::unread`, `Board::note_activity`).** A root session that needs the user
(`tree::needs_user`: a permission wait or an error, what the amber «N avisos» pill already counted) wears its badge after
its name, its state glyph bold in its colour: `⬡ codex ◆`, `✦ agy ✕`. A root session whose observed activity (its last
event and its state) moved since the user last selected it wears the cyan «unread» dot `•` after that: `ϟ opencode •`.
Selecting it (any way: keys, a click, the Bandeja's `o`, a jump) reads it, and so does having its terminal attached in a pane. What is
on the radar when the TUI starts is read, a session seen for the first time is read, the age ticking alone is no
activity, and a host that stops answering (its rows read «host sin observación actual») marks nothing. The telemetry
bar adds a cyan pill ` • N sin leer ` after the amber one; like it, it never gives way on a narrow bar. The legend of the
sky names both marks.

## Themes: the engine and `/theme` (terminal-manager T6a, TM-a; S12 `/theme`)

**Command.** `/theme` alone lists the themes, the one in use marked: «Temas: constelación (actual), alto-contraste,
claro. Cambia con /theme <nombre>.». `/theme <nombre>` calls `theme::set_theme` and says its `Applied::sentence()`; an
unknown name changes nothing and says which names there are. The chat panel answers it (`theme_note` in
`tui/chat/panel.rs`), with or without a chat; the next frame is drawn in the new palette. What follows is what it calls.

**Engine (`tui/theme.rs`).** The ~230 uses of the `theme::` constants are not rewritten. Every frame is drawn with the
default palette and, once drawn and before the terminal gets it, the loop's `draw` passes it through `theme::repaint`:
every cell's foreground and background is taken to the active palette. `theme::SOURCE` lists every colour drawn on
purpose, once each (the 19 constants of `theme.rs`, the chat's code background, code, chip, strong-text and prose
colours, and the night sky's and the figure's heart (`RING`) of `universe.rs`, all referenced by their names there, never copied
as values); a palette gives each of them its
colour. A colour that is a mix of two of them, which is how `tint` makes every pill's background, the chat its code
labels, the picker its shadow and the quota panel its bar shades, becomes the same mix of their colours in the palette
(the nearest pair within 1.25 per channel), so a pill is a light tint on the light theme. Dark mixes of the canvas
colours may be found between other dark neighbours; they still come out of the right kind (light on «claro»). Anything
else is kept: the agents' brand colours, the figure's sprites, named colours. Inside an attached terminal's pane only the
table's exact colours change (the pane's default text and background), never the program's own colours. The default
palette returns at once and changes nothing.

**Palettes.** «constelación» (the default, the table itself), «alto-contraste» (black backgrounds, white text, brighter
accents and borders) and «claro» (near-white canvas and bars, dark text, deep accents). `theme/tests.rs` checks every
palette against the contrast rules of the default one, on the colours as they are drawn there (a pill's accent on its
remapped tint): text and the neutral grey AAA on every row background, the accents AAA on the canvas, the bars, the
night sky and the selected row, ruby AAA on the canvas and AA elsewhere, the muted grey AA on the plain backgrounds,
pills AA, badges and key caps AAA.

**API for `/theme`.** `theme::theme_names()` is `["constelación", "alto-contraste", "claro"]`; `theme::active_theme()`
names the one in use; `theme::set_theme(name) -> Result<Applied, String>` takes a name however it is written (case,
accents, blanks and underscores do not matter: «Alto contraste», «constelacion»), applies it from the next frame and
saves it. `Applied { name, saved }` says which theme is now in use and whether the choice was saved;
`Applied::sentence()` is what the chat says: «Tema «claro» activado.», or «Tema «claro» activado solo en esta sesión: no
se pudo guardar la elección.» when it could not be saved. An unknown name changes nothing and is
`Err("No hay ningún tema «rosa». Temas: constelación, alto-contraste, claro.")`. The active theme is one per process (one
per test thread under `cfg(test)`, since tests run in parallel).

**Settings file (`tui/settings.rs`).** `tui-settings.json` in the data root the TUI already joins (the desktop's folder,
`root::data_root`, where the image pastes live too): `{"theme": "claro"}`. `run()` reads it once before the first frame
(`theme::load_saved`). A missing, unreadable or corrupt file, a value that is not text or a name no palette has, starts
with the default: never an error, never a crash. Saving keeps every other key of the file, creates the folder when it is
missing and writes a temporary file that is renamed over the real one. Without a data root (off Windows) nothing is
read or saved and the theme applies to the session only. The tests never touch the real folder: under `cfg(test)` the
root is only the one a test thread set (`settings::set_root`).

**The planet's ornaments (planet-ornaments).** The same file turns on the figure's heart and name, each on its own:
`{"planet": {"heart": true, "name": true}}` (`"heart": true` alone adds only the heart, `"name": true` alone only the
name). `run()` reads them once before the first frame (`universe::load_saved`), next to the theme. Only `true` turns an
ornament on: a missing file, key or `planet` object, `false` or any other value leaves it off, so by default the
figure is the planet alone. `/planet` says which are on; `/planet corazón` and `/planet nombre` turn that one on or
off (the other one untouched) from the next frame and save it (`universe::toggle`, `settings::save_ornament`: the other
ornament and every other key of the file are kept). A choice that cannot be saved applies to the session only and the
note says so. The file is `%APPDATA%\dev.diegocortes.agentradar\tui-settings.json` on Windows. The ornaments in use
are one per process (one per test thread under `cfg(test)`, `universe::set_ornaments`).

## Managing terminals from the radar («Gestionar terminales desde el radar», terminal-manager T6b; S8)

The radar manages the terminals the host runs with the typed commands of S11 and S13, never with a path of its own: a
key runs the same line `/new`, `/stop`, `/restart` or `/forget` would (`Panel::run_command_scoped`, with the radar's
selection), so AETHER's confirmation card asks «sí» before anything starts, stops or is forgotten, the action is
audited, a question that already waits refuses it, and the model is never reached. `r` and `/alias` only name a terminal
on this computer, so they ask nothing. The keys work in navigation focus with no detail window on screen, like `f`
(`keys.rs` rule 21); in the input they are text.

| Key | On a hosted row | Elsewhere |
|-----|-----------------|-----------|
| `n` | Opens the new-terminal picker | The same (the folder list starts from that row's project) |
| `x` | `/stop t-<id>`; an ended terminal says «t-<id> ya terminó: no hay nada que cerrar. d la olvida; R la reinicia.» | «Esa fila no es una terminal que aloje Radar: no puedo cerrar lo que no alojo.» |
| `R` | `/restart t-<id>`: in its folder, resuming its linked session when it can | «Esa fila no es una terminal que aloje Radar: solo reinicio las que alojo (n abre una nueva).» |
| `d` | `/forget t-<id>` once it ended; an alive one says «La terminal t-<id> está viva; ciérrala con x o /stop.» | «Esa fila no es una terminal que aloje Radar: solo olvido las que alojo, cuando ya terminaron.» |
| `r` | Opens the name prompt; Enter runs `/alias t-<id> <nombre>` | «Esa fila no es una terminal que aloje Radar: solo pongo nombre a las que alojo.» |

**Forgetting (`/forget`, `term_forget`).** An ended terminal leaves the host's list with the output it kept
(`TerminalClient::forget`, through `Terminals::forget`, which `HostTerminals` implements and whose default refuses). It is
a typed-only action of the supervised registry, like `term_key` and `term_restart`: the model's tool table does not know
`forget_terminal`, and a proposal of the action is refused unless it comes from a typed command (`confirm_only`). It
always asks, whatever the autonomy switches say; the card reads «olvidar t-<id> (<programa> · <carpeta>), que ya
terminó: sale de la lista y se borra su salida guardada»; an alive terminal is refused before any card; and on «sí» the
registry checks again that the terminal is still listed and still ended («La terminal volvió a estar viva; no se olvidó
nada», «La terminal ya no está en el host; no se olvidó nada»). Every answer is audited.

**Names (`/alias`, `r`).** A hosted terminal can wear a name of its own on this computer, kept by host id in
`tui-settings.json` under `aliases` (`{"aliases": {"<id>": "<nombre>"}}`, every other key of the file kept;
`settings::save_alias`): one line, its blanks collapsed, at most 40 characters; an empty name removes it, and the last
one removed takes the key away. `/alias <agente> [nombre]` is the terminal client's own command, answered by the loop
(`alias_command`), not by AETHER, over the terminals the radar has now: the agent is a terminal's exact `t-` ref or id
first (a name never hides another terminal's ref), then the name a terminal already has (a name several terminals share
lists their refs and changes nothing), then the rules of every typed command (`aether::direct::pick_terminal`: a unique
start of its program or title); an ambiguous word lists the candidates and changes nothing. It says «t-<id> se llama ahora «<nombre>» en
este equipo.» or «t-<id> ya no tiene nombre propio.»; a name that cannot be saved applies to this session and says so.
`r` opens a one-line prompt over the radar, «nombre ❯ », starting from the name the terminal has, typed like the filter
(AltGr too; a paste is one line); Enter saves, Esc or Ctrl+C change nothing. The name is shown in the radar's filter
(`f` finds a terminal by its name) and its text model, on the attached pane's tab (` 1:<nombre> `) and status bar
(`<nombre> · <programa> · <título>`), in `/agents` and `/tail` (`t-<id> «<nombre>» · …`), and in the radar's detail line
(`terminal: t-<id> «<nombre>» · <programa>`) for a hosted terminal without session telemetry. Not yet drawn: the stars
of the sky (`sky.rs`, which still reads the program) and the «Sesión» sheet a terminal with a linked session shows in
the detail instead of that line. The loop reads the names once at start.

**The new-terminal picker (`tui/picker.rs`).** A floating window over the radar, styled like the provider picker, in
three steps. *Programa*: the programs the host can start (`protocol::programs`, the list the host reads, without the bare
console: `actions::spawnable`); Up/Down or `j`/`k` move, Enter goes on, Esc or `q` close it. *Carpeta*: the selected
session's project first (Enter twice starts there), then the selected hosted terminal's folder, the other projects of
the radar and the missions' worktrees, each once and as it was reported (a long one keeps its end in view), and a last
row «escribir otra carpeta…»; Enter on a folder runs `/new <programa> @"<carpeta>"` with no task, so the agent opens
idle; Esc goes back to the programs. *Escribe la carpeta*: every character is text (AltGr too, `q` and `j` included),
Backspace deletes, a paste is one line of it, Enter runs `/new` with it (empty, nothing) and Esc goes back to the
folders. Ctrl+C closes the picker from any step, as it clears the filter. While it is open it takes every key and paste,
and the mouse does nothing under it. The folder is only offered: `/new`'s own gate decides (a folder inside your working
roots or where a hosted terminal runs or ran), and the card names it. With no program installed, `n` says «No encuentro
ningún agente instalado que pueda iniciar (Claude Code, Codex, Gentle Shell…).»

## Chat search (terminal-manager T5b; S14 «Búsqueda en la conversación (`Ctrl+F`)»)

**Keys (`keys.rs` rule 22).** Ctrl+F in the input (not in command mode) or in navigation opens a one-line search over
the conversation: the input row reads ` BUSCAR  buscar en el chat ❯ <query>  N de M` («sin coincidencias» when nothing
matches), its keys at the right (`Enter` anterior · `Shift+Enter` siguiente · `Esc` cerrar). While it is open every
character (AltGr included) and Backspace edit the query, never the input; a paste adds its first line to the query.
Enter and Up go to the previous (older) match, Shift+Enter and Down to the next (newer) one, wrapping at both ends. Esc,
or Ctrl+C, closes it and the input is exactly as it was: its text, chips, cursor and undo. The chat scroll keys and
Ctrl+X keep working; no command preview, keystroke paste or image paste happens while it is open, and the loop's Esc
never cancels a waiting question while the search takes the key. In the secret entry, under a modal and in the Ctrl+R
search, Ctrl+F does nothing.

**What is searched (`tui/search.rs`, `chat/panel/find.rs`).** The rows the conversation draws (`Panel::rendered_rows`),
case-insensitively one character at a time, never the text behind them: what the log cleans out (escape sequences,
control characters), the marks of the Markdown it draws (`**`, backticks, fences) and what never enters the log (the
DeepSeek key of the secret entry) cannot be matched or revealed. A match lies in one row; a word the wrapping cut is two
rows. A new query starts on the newest match; the view scrolls the least that brings the match it is on into view, and
closing the search leaves the view where it is. Every match in view is lit amber and the current one cyan, at draw time
(the cached rows are never changed). The matches are found again only when the drawn rows or the query change.

Manual check owed: Windows Terminal leaves Ctrl+F to the application (its own find is Ctrl+Shift+F); confirm in a real
Windows Terminal that Ctrl+F reaches the TUI.

## `@` mentions (terminal-manager T5b; S14 «Mención con `@` y autocompletado: `@agente`, `@archivo`, `@misión`»)

**Keys (`keys.rs` rule 23).** In a message (not a command line, not command mode), a word that starts with `@` (after a
blank or at the start of the input: `ana@correo.es` is no mention) and ends at the cursor opens the same popup the `/`
commands use (`commands::Preview::Mentions`, titled «Menciones», bar `↑ ↓` elegir · `Tab` completar · `Esc` ocultar).
Up/Down choose, Tab or Enter complete the chosen one, and a click on a row does the same: only that word is replaced,
by `@<referencia>` and a space, as one undo step (Ctrl+Z gives the typed word back). Enter on an `@` word always
completes and sends nothing; the next Enter sends the line. Esc hides the popup for that word only; editing it, or a
later `@` word, shows it again. With nothing to mention there is no popup and Enter sends as before.

**Candidates (`tui/mention.rs`), in this order.**

- The radar's hosted terminals: `@t-<id>`, found by the start of their ref or id, or of the name `/alias` gave them on
  this computer; the row says «terminal «<nombre>» · <programa> · <carpeta>».
- Conflict resolution (`/resolve <misión>`) runs separately from the chat. One card updates in place with the mission, conflicting files, program/model, elapsed time and the observed phase. The final result is a separate message. An integrator’s session and terminal do not appear in the normal radar, agent list, filter or counters. `/integrador` shows its status and masked tail; the card offers `/integrator-prompt <id>` only when it needs your response. `/stop-integrator <misión|id>` and «parar todo» stop it without changing your branch or the mission’s original branch.
- The missions of this run: their slug, the word `/diff`, `/merge` and `/discard` already take (read from the name of
  the mission's worktree, `<repo>-worktrees/<slug>`; a name that is no slug is not offered); «misión · <repo>».
- The files of the radar-selected session's project folder, else of the selected hosted terminal's folder (the first
  folders `n` offers, `Board::selected_folder`), else of Aether's working folder: paths relative to it with `/`, found by
  the start of the path, then of the file name, then anywhere in the path; «archivo». A path with blanks is inserted
  quoted, `@"notas varias/a b.txt"`; a name with a control character or a double quote is not offered.

At most 50 rows are listed at once (the popup scrolls with its cursor). A completed mention is plain text in the
message: it goes to the model as the user's own words through the usual send path (radar scope, queue, plan mode), and
nothing is attached or read for it.

**Files, off the UI thread.** `git -c core.fsmonitor=false ls-files -z --cached --others --exclude-standard` (no command a
repository's config names, such as an fsmonitor, ever runs for it) in the folder when it is in a git
repository (tracked files and the untracked ones git does not ignore; git is stopped after 2000 names), else a walk,
breadth first and by name, of files at most four levels below the folder that never enters `.git`, `target`,
`node_modules`, `dist`, `build`, `.venv` or `__pycache__` nor follows a link; at most 2000 entries either way.
`mention::Files` (kept on the `Board`) lists each folder once on a thread of its own and keeps the list, listing it again
in the background once it is a minute old; while the first listing runs the popup offers the terminals and missions,
and the files appear on the frame after they come in. Typing never waits for the disk.

## `/prompt` and your own commands (terminal-manager T5b; S14 «Plantillas/prompts guardados (`/prompt <nombre>`) y comandos propios del usuario en un archivo»)

The files, the names, `/prompt`, `/prompt <nombre>`, `/prompt guardar <nombre>` and how an own command is sent are in
`docs/aether-tui-commands.md`, «Saved prompts and your own commands». On the TUI's side:

- **The command table** has `/prompt` right after `/plan` (`COMMANDS`, 47 rows); `/p`, `/pr` and `/pro` still complete to
  `/provider` and `/pl` to `/plan`.
- **The `/` preview** (`commands::Preview::List` now carries `own`) lists the user's own commands after every built-in
  that matches the typed word, with «comando propio»; Tab completes one with a space after it, a click too, and Enter on
  its whole name runs it like a built-in's (`keys::State::word_is_command` knows them). The loop reads the names from the
  chat's data root (`Panel::own_commands`) while a command line is typed, at most once a second (`sync_own_commands`).
  A pinned test checks every 1–3 letter prefix of the names the table had before T5b: each still completes to the same
  command, with own commands of the same prefixes present.
- **`/prompt <nombre>`** leaves `Request::Fill(text)`; the loop puts the text into the input at the cursor
  (`keys::State::fill`: cleaned like a paste, never a chip, one undo step, the input focused). Nothing is sent.
- **`/prompt guardar <nombre>`** is intercepted by the loop, which hands the panel the newest line of the input's own
  history (`keys::State::last_sent`), since only the key machine keeps it.
- **`/help`** ends with three lines for what is typed that is no command of the table: own commands, `@` mentions and
  Ctrl+F.

## The `!` prefix (terminal-manager T5b; S14 «Prefijo `!comando`: ejecutar un comando de shell directo»)

S14's assumption, as built: `!` runs only the user's own typed line, in the selected project's folder (or Aether's), with
a time limit and a bounded output shown in the chat; its output is not sent to the model.

**What counts as a `!` line (`keys.rs` rule 24).** Only a `!` the user TYPES with a key as the first character of a
message line (not in command mode). The key machine keeps it as a private sentinel (`keys::SHELL_BANG`, drawn as `!`;
the badge reads ` SHELL `), which no key types and every paste drops, so nothing else can make one: not a paste
(bracketed, the clipboard, or the keystrokes of a paste the loop reads as one), not `/prompt`'s text, not a queued
message taken back, not the history of a message whose chip began with `!`. Enter on a line whose first character is a
`!` that was not typed runs nothing and says so («Ese «!» no lo escribiste tú … empieza la línea con un espacio para
enviarla a AETHER»); the line stays in the input. Enter on a typed `!` line with nothing after it, with a line break or
with a chip is refused the same way, with its own note. Only the user's own Enter runs a typed `!` line: the line break
a keystroke paste ends with (a Ctrl+V the terminal types as keys, after a typed `!`) is the paste's, so the line waits in
the input for the next Enter (`keys::State::burst_break`). On a `!` line, Enter right after a `\` sends (a path may end in
one) instead of breaking the line. A `!` anywhere else is text, and in the radar `!` opens the Bandeja.

**How it runs (`tui/shell.rs`, `chat/panel/bang.rs`).** Enter is `Action::Shell(<line>)`; the loop hands it to
`Panel::run_shell` with the radar-selected session's project folder, else the selected hosted terminal's folder (the
folders `n` starts with, `Board::selected_folder`), else Aether's working folder; a folder that does not exist runs
nothing. On Windows: the system's own `powershell.exe` (by its absolute path, never one in the folder) with
`-NoProfile -NonInteractive -Command`, the line after a prefix that makes PowerShell print UTF-8
(`shell::UTF8_PREFIX`); elsewhere `sh -c <line>` in a process group of its own (not exercised by the tests). stdin is
null and stdout and stderr share one pipe, so their lines keep their order. The shell goes into a job object
(`verify::exec::job_containment`, the container the project checks use) right after it starts, with a hidden console of
its own, long before PowerShell has loaded enough to run the line (it is not started suspended and resumed: Windows
Defender quarantined the release `aether-tui.exe` that did): everything it starts is in the job, and a timeout (30 s, `shell::TIMEOUT`), Ctrl+C or the quit kill the whole
tree; whatever it leaves running when it exits is killed too. The run is on a thread of its own, never the turn thread:
it starts at once, even while AETHER runs a turn, is never queued, and the line runs once.

**In the chat.** While it runs, a live row above AETHER's own reads «◐ ejecutando !<línea>  3 s  ·  Ctrl+C lo detiene».
Then an output block: its title is `!<línea> · terminó con código N · en <carpeta>` (or «tiempo agotado a los 30 s: lo
detuve con todo lo que había iniciado», «detenido con Ctrl+C», «no se ejecutó: …»), its body the last 200 lines and at
most 16 KB of the output with escape sequences and control characters removed (a progress bar's carriage returns become
lines), headed by «[… salida anterior omitida …]» when something was left out, or «(sin salida)». One line runs at a
time: a second `!` while one runs is refused («Ya hay un comando «!» en curso …»). Ctrl+C with an empty input stops it
(«deteniendo el comando «!»…»), before it would cancel AETHER's turn or arm the quit; with text, Ctrl+C clears the input
first, as before.

**Never AETHER's.** The line and its output never reach the model: no `say`, no turn, no stored turn (neither
`aether_turns` nor the TUI's conversation; a test counts both on a real database), no prompt, and `/retry` resends the
last message, never the line. The output block is shown only, like a command's. The line stays in the input's history,
raw, so Up and Ctrl+R bring it back with its typed `!`. Nothing the model says (its answer, a draft, a card), no queued
message, no own command (its text is a message), no `/prompt`, no radar key and no paste can start one: the loop's
`Action::Shell` is the only way in.

Manual checks owed in a real Windows Terminal: a `!` typed quickly enough that the terminal delivers it together with
the next keys is read as a paste and refused (retype it); PowerShell's startup time on the machine; a command that waits
for input (stdin is null, so it gets end of input) and one that opens a window.

## TUI remodel (`odd/tasks/tui-remodel.md`; S1–S5)

A calmer terminal. What follows replaces the look described above wherever the two disagree (the «constelación» sky of
the radar, the full status bar of terminal-manager S14, the key hints of the AETHER panel's footer).

### Only the projects with an active session (S5)

A project is on the radar only while one of its sessions is active (`tree::in_active_projects`, with
`radar::keeps_project`): it works, runs a tool, waits for a permission, ended in an error, is a hosted terminal that is
alive (whatever its session does, and although the host cannot be asked right now), or rests since less than 30 minutes
(`radar::RECENT_REST_MS`). A project where everything rests since longer, or where only closed terminals are left, is
not listed; it comes back by itself with its next event, and a session that comes back wears the «unread» dot. While a
project is listed all of its sessions are, the resting ones included. The status bar and the radar's border count what
the radar lists. AETHER still sees every session (`session_rows` is untouched), and `/agents` still lists every terminal
of the host, the closed ones too (`/restart`, `/forget`). An empty radar says «sin sesiones activas · n inicia un
agente» («sin lectura» is only what a terminal with no board behind it says).

### The radar is an aligned list (S1)

`tui/roster.rs` draws the tree lines of `tree.rs` in place of the sky (`sky.rs` is gone): every project is a heading and
every session one row under it, in columns every row of the radar shares.

```text
   agent-radar
 ❯ ⚙ ❀ gentle-shell     claude-opus-5-5      ejecutando  <1m
     ├ scout                                 trabajando
     └ review-risk                            en reposo
   ◆ ⬡ codex            gpt-5.3-codex    espera permiso   3m

   voybus
   ○ ✻ claude «revisor» • +2  opus-5-5        en reposo   9m
```

- A row: the state glyph in the state's colour (`●` works, `⚙` a tool, `◆` waits for a permission, `✕` an error, `○`
  rests or has no telemetry), the agent's brand glyph and name (bold in its colour while it is active, quiet while it
  rests), the name this computer gave its terminal, the «unread» dot, `+N` sub-agents (amber when one waits for a
  permission, ruby when one failed), its model (the agent's own name is not said twice: `opus-5-5` beside `claude`;
  Gentle Shell keeps the whole name), what it does in a word or two (`roster::word`: trabajando, ejecutando, espera
  permiso, en reposo, con error, abierta, cerrada, sin host) and how long ago it last moved (`<1m`, `18m`, `2h05`, `3d`).
- A root session with a nickname (see «Nickname and activity chip» under the rail) says `claude·tests` instead of `claude`, and
  one that has a nickname or an open tool says its chip right after the name (`claude·tests ✎`); the state word already
  says the rest, so a row with neither is as it always was. A nickname is cut with «…» before the program's name is.
- Sub-agents are a count until their session, or one of them, is selected; then they are listed under it by the role
  they were launched as, each with what it does.
- A panel too narrow for every column gives up, in this order: part of the model, the model, part of the name, the
  state word (its glyph stays), the age. A row is at most 60 cells wide; a panel wide enough for every column of several
  lists puts the projects side by side (top to bottom, then left to right), and which list a project is in never
  depends on the selection.
- The selected row has the `❯` cursor and the tinted band across the whole row; a click anywhere on a row selects it.
  The keys, folding, the filter, `!`, Ctrl+N and the detail panel work on the same lines as before.
- The panel sits on the canvas like the panels beside it: the night sky and its stars are AETHER's panel alone.
- The help window's first section is «Leyenda del radar» (`legend.rs`), its samples drawn by `roster.rs` itself.

### The status bar says less (S2)

`hud::status_bar` no longer repeats what a panel already says. It is the quiet telemetry bar again (the brand, one
sentence about the radar, the «avisos» and «sin leer» pills, a service only while it is not well, `● en línea` and the
version) plus:

- «PLAN» while plan mode is on, as before;
- the quotas that run low, after `cuota baja:`: a provider's lowest share left from 30 % down (amber) and under 10 %
  (ruby), and a DeepSeek balance only once it is spent (`DeepSeek sin saldo`, ruby).

Gone from the bar: the chat's provider · model · effort (it is the AETHER panel's title), the count of hosted agents
(they are rows of the radar and of its sentence), and every quota that does not run low or balance that has money (the
«Cuotas» panel). What does not fit gives way in this order: the version, Engram's address, the low quotas, the sentence,
«en línea»; PLAN, the pills and a named service always stay.

```text
 ✦ AETHER │ 3 sesiones · 1 trabajando   • 1 sin leer  │ cuota baja: Codex 5%                      ● en línea  v0.1.0
```

### One row of key hints (S3)

The screen has one row of key hints, the input row's (`keybar`, `shortcuts::BAR_*`), and the two bars seen most are
short:

| Where | The row says |
| --- | --- |
| The radar has the keys (`BAR_RADAR`) | `i` escribir · `o` abrir · `n` nueva · `d` quitar · `f` filtrar · `?` ayuda · `q` salir |
| Typing to AETHER (`BAR_ENTRADA`) | `Enter` envía · `Esc` radar · `F1` ayuda |

The AETHER panel's own footer no longer lists keys (`i escribir · Esc Radar · Ctrl+X cancelar · PgUp/Dn desplazar`
stood there, right over the input row's bar): its last row only says what the conversation has to, `↓ N nuevos` or
`↑ historial · End para volver`. A running turn still says `Ctrl+X para cancelar` on its own live row. No key changed:
every one of them still works and is listed in the help window (`?` on the radar, `F1` anywhere).

### `d` takes any row off the radar (S4)

`d` on the radar removes the selected row, whatever it is (`manage_terminal`, `keys::Manage::Remove`), and is on the
radar's key bar as `d quitar`:

| The selected row | `d` runs | Asks «sí» |
| --- | --- | --- |
| A session Radar only observes (an agent started elsewhere), or one of its sub-agents | `/hide <sesión>`: AETHER's `hide_agent`, a view flag. Nothing is erased, no process or file is touched; the desktop and AETHER's lists drop it too | No: `/unhide <sesión>` takes it back, `/hidden` lists what is hidden |
| A hosted terminal that ended | `/forget t-…`, as before | Yes |
| A hosted terminal that is alive | `/stop t-…`: it has to be closed to leave the radar. Closed, it leaves with its project (S5), or with a second `d` when the project keeps other sessions | Yes |
| A project header | Nothing: the chat says to select a session | |

`/hide`, `/unhide` and `/hidden` are typed commands of the table (`commands::direct`: `Direct::Hide`, `Unhide`,
`Hidden`), run through `Aether::run_direct` like the others, with the tools' own audit rows (`aether_hide_agent`,
`aether_unhide_agent`). The radar drops a hidden session on the next tick: the observer mirror reads the events again
whenever the shared hidden set changed, whoever changed it (`observer::Session::hidden_seen`); before, only a flag the
desktop wrote to the database did that, and a hide made from this client stayed on the radar until the next event.
A hidden session's hosted terminal, if it has one, is still a terminal of the host and stays listed as one.

### `D` clears the whole radar

`D` (Shift+d) on the radar, and `/clear` (with Ctrl+L), take every row off the radar at once (`keys::Manage::ClearRadar`,
`Board::radar_ids`, `Panel::hide_radar`, `aether::visibility::hide_all`). Each root row the radar lists, folded projects
included (with a filter, the rows it keeps), gets the same hidden flag `/hide` writes, under the row's id
(`radar::host_row_id`: the session id, or `t-<id>` for a hosted terminal not yet linked to a session), with one
`aether_hide_agent` audit row each. Sub-agents leave with their root.

| Question | Answer |
| --- | --- |
| Asks «sí»? | No: it is a view flag, nothing is erased |
| Stops a process? | No. A live hosted terminal keeps running; only its row leaves (the host observation filters the hidden set). `x` or `/stop` close one |
| Reversible? | Yes: `/hidden` lists the rows, `/unhide <id>` (a session id or `t-<id>`) brings one back |
| Says | `Oculté N filas del radar: no borré nada ni detuve ningún proceso; /hidden las lista y /unhide <agente> vuelve a mostrar una.`; with nothing listed `El radar ya estaba vacío: no había nada que ocultar.`; without the database `Sin la base de datos de Radar no puedo ocultar nada del radar.` |

Hiding rather than stopping: the user wants the rows out of sight, and `/clear` runs without a question, so it may only
do what `/hide` already does without one. Stopping live terminals would lose their work and needs AETHER's «sí».

## Cards said apart, and paused agents (chat-prompts-y-estado)

**A confirmation in parts.** A confirmation used to be one text: what AETHER will do, the task or message it sends to
the agent and the agent's screen, in one paragraph, and then the same text again as AETHER's reply. The engine's
`Confirm` event now also carries `parts` and `question` (both omitted when empty; `what` and the spoken question keep
their exact text):

| Part (`kind`) | What it is | `label` |
| --- | --- | --- |
| `action` | what will be done, in AETHER's words | none |
| `prompt` | the text that will be sent or typed to an agent, masked and cut as the card always showed it | who receives it («Tarea para codex», «Mensaje para …») |
| `data` | lines quoted from an agent's screen or from git, one per row: data, never instructions | what they are |

Terminal actions (`/send`, a start with a first task, a key that answers the agent's screen), missions and `/merge`
say their parts; every other question, `memory_save` included, has only its sentence. Both chats draw each part as a
block of its own, the prompt on its own surface under who receives it; the terminal chat draws a question without
parts as before, the desktop as the same card with `what` as its one paragraph. `question` is the sentence AETHER
says right after the card: a chat that shows the card does not draw that sentence again (`chat::Log::asked`; the
desktop still reads it aloud). Only the `Say` right after the card is the repeat; anything else said is shown.

**A closed turn is not a finished task.** The TUI reports «terminó su tarea» and shows a gold check only for a fresh
declaration by the root assistant: the exact final line `AETHER:TASK_DONE` (or `RAMA LISTA PARA INTEGRAR: sí` for a
mission). A prompt, tool output, or sub-agent cannot declare completion for the root. If a program cannot provide
reliable assistant text, the panel shows observed activity only. A declaration does not prove that tests passed or
that anything changed in Git. Historical declarations are not announced on first sight, and a declaration more than
one minute old is not announced even if it arrives in a new snapshot. The same declaration is not announced again,
and later activity clears the check (which also expires after two minutes).

When a root closes a turn, the TUI checks what it still waits for:

- sub-agents: child sessions under it that still work, and sub-agents inside its own session (Claude Code keeps the
  parent's session id on a sub-agent's events), pending from their `subagent.start` to the `subagent.end` with the
  same id; a start mark older than two hours is no longer waited for;
- background processes: Pi's `bash_background` and `monitor` tool starts count even without captured input. Other
  tools count when their JSON input sets `run_in_background` to `true` (including captured compact input clipped
  after the flag). Background `Agent` and `Task` calls count as sub-agents instead. This is read from the launch
  alone, so a process meant to keep running (a dev server) reads as a pause.

With background work pending there is no completion card, sound or check: only a quiet row, «‖ Claude en pausa ·
espera 1 subagente y 1 proceso en segundo plano», rewritten in place while it is the newest thing in the chat.
Questions and permissions retain their own waiting states. A declaration seen during a wait does not become a
completion when the wait ends. Neither an ordinary `turn.end`, repeated idle, nor a closed terminal declares a task
finished.

## Performance with five agents (`odd/tasks/tui-performance-five-agents.md`; S1–S5)

The loop is one thread: it reads the input, reads the mirror, rebuilds the panels and draws. Whatever it does between two
reads of the input is time no key is taken. Four rules keep that time short while several agents work:

- **A reading of a session cleans only what it keeps** (`aether::agents::act`). Cleaning a text redacts it, and a long
  session has thousands of events of which the detail panel and `agent_status` report the newest 24 tool calls, 6
  messages, the calls still open, the commands and each edited file once. The pass keeps the events and cleans what
  survives it. The sub-agents inside a session are indexed in one pass (`Actors`). What is reported is unchanged.
- **The chat keeps the rows of its entries between frames** (`chat::Laid`). An entry draws the same rows while its
  content, the width and the state of its card stay the same, so a chat event lays out the one entry it changed, not
  the conversation. A walk over the whole log drops what it did not use: the kept rows never outnumber the entries.
- **The idle work has a deadline of its own** (`idle_at` in `run_loop_hosted`). The tick (HUD, radar, chat) and the look
  at an attached pane's output are due `TICK` (250 ms) and `PANE_TICK` (30 ms) after they last finished. Input that
  changes nothing on screen (a key going up, the mouse moving, the keys typed into an attached terminal) no longer
  restarts that wait, so a steady stream of it cannot keep the agents' activity off the screen. When the work is due it
  goes first and the input waiting is read right after it. The deadline counts from the end of the work, never from its
  start: a frame slower than `PANE_TICK` (a slow console) would otherwise make the next look due before the input was
  read, and no key would be taken while the terminal printed.
- **A typed key's echo is looked for sooner** (`Attached::awaiting_echo`). For `pane::ECHO_WINDOW` (500 ms) after
  input reaches an attached terminal's child (a key, a paste, a wheel notch it takes), its output is looked at every
  `ECHO_TICK` (4 ms) instead of `PANE_TICK`; a terminal at rest wakes the loop no more often than before. Measured with
  `tui::perf::pane_echo` (fake host that echoes at once, debug build): key to echo on screen went from a median of 24 ms
  (p95 36 ms) to 10 ms (p95 12 ms).
- **The mirror is read at a pace** (`MirrorPace`). A reading that finds new events copies the store and rebuilds every
  panel; the loop then rests `MIRROR_REST` (4) times what that reading took before the next one, whatever asks for a
  frame (every key that changes the screen does). The readings take a fifth of the loop's time at most, and what is on
  screen is that much older at worst. A reading under `MIRROR_CHEAP` (2 ms: nothing new to copy) rests nothing.

**Measuring.** `tui::perf` holds ignored tests that print what the hot paths cost with 1 and 5 simulated agents (an
event store at its real capacity of 5000, a 100-turn conversation that keeps receiving text, a fake terminal host whose
terminal keeps printing). They assert nothing about time. From `src-tauri`, with `TEMP` outside AppData as
`scripts/verify.mjs` sets it:

```text
cargo test --lib tui::perf -- --ignored --nocapture --test-threads=1
```

`event_loop` is the one to read first: «sin leer la entrada» is every stretch between two reads of the input, and its
maximum is the freeze a user would feel. Measured on the debug build (the one `cargo run --bin aether-tui` starts), a
200×50 screen, before and after this work (one run of the base code; two runs of the change, the second on the final
code, both given where they differ):

| Measure | Before | After |
| --- | --- | --- |
| Loop, 1 agent, its session selected: 95th percentile away from the input | 628 ms | 67–77 ms |
| Loop, 5 agents, a session selected: 95th percentile away from the input | 198 ms | 41–43 ms |
| Loop, 1 agent: longest stretch away from the input | 640 ms | 73–127 ms |
| Loop, 5 agents: longest stretch away from the input | 248 ms | 63–202 ms |
| Loop, share of the run away from the input (1 / 5 agents) | 86 % / 94 % | 27–32 % / 22–27 % |
| Loop with a terminal attached: 95th percentile away from the input | 80 ms | 26–28 ms |
| Mirror reading that found new events: copy and rebuild (1 / 5 agents) | 571 ms / 122 ms | 51–52 ms / 26 ms |
| Frame that follows a chat event | 62 ms | 9.5–10.8 ms |
| Frame at rest | 5.5 ms | 5.1–5.5 ms |

The longest stretch moves from run to run: it is one frame of four seconds, and in the 202 ms run it was the first frame
(the whole conversation laid out for the first time, the rows that are then kept). The 95th percentile is the steadier
reading.

Not in these numbers: the frames go to a `TestBackend`, so the time a real console takes to write them is not measured,
and neither is the release build nor real agents.

## Animaciones

La TUI tiene pocas animaciones, pequeñas y acotadas, todas con un mismo reloj (`src-tauri/src/tui/motion.rs`):

- **Qué se mueve.** El spinner de las filas vivas del chat (`◐ ◓ ◑ ◒`): la de un turno en curso, la de su herramienta en
  uso (la última del rastro) y la de una línea `!` en ejecución. En el radar, el punto `●` de una sesión que trabaja
  (`working`) gira con los mismos glifos, en su color esmeralda. Una sesión ejecutando una herramienta (`⚙`), esperando
  permiso, con error o en reposo no se mueve, ni las filas de subagentes, ni el cielo del panel de AETHER
  (`universe.rs`), ni nada más.
- **La constelación de pendientes (2026-11-28).** Lo pendiente del chat (las tareas del motor y, tras ellas, los mensajes
  en cola) se dibuja arriba a la izquierda, junto a la figura, como una constelación (`src-tauri/src/tui/chat/constellation.rs`):
  el encabezado `✦ Pendientes · N` y una estrella por tarea en el orden en que se harán, unidas por una línea tenue
  (`│`). La primera es la tarea en curso: estrella brillante (`✦─`) y texto en la tinta clara; las siguientes son
  estrellas pequeñas (`·─`) en gris; un mensaje en cola es una estrella hueca (`◌`) a la que llega una línea punteada
  (`┊`). Con poco alto se pliega en una rama (`├·`, `╰·`) y lo que no cabe se cuenta en su última fila (`╰┄ y 3 más`).
  Mientras corre un turno la estrella de la tarea en curso titila (`✦ ✧ ⋆ ✧`, un glifo cada 5 fotogramas, medio
  segundo) con el reloj de ese mismo turno: no tiene reloj propio, así que en reposo queda quieta y nunca despierta el
  bucle por sí sola; entre dos fotogramas cambia esa única celda. Un mensaje en cola nunca titila.
- **Llegadas al chat (2026-12-07).** Tres entradas cambian de color una sola vez al llegar, sin moverse y con su texto
  legible desde el primer fotograma: la `✦` de la firma de la respuesta final va de blanco a lavanda (400 ms), la barra de una
  confirmación de tenue a su color (300 ms) y el fondo de «terminó su tarea» de un dorado más vivo al habitual (600 ms).
  Se pintan sobre las filas del fotograma, nunca sobre las guardadas (`chat::Arrival`). No hay ninguna con la vista
  desplazada hacia arriba, durante una selección ni al mostrar una conversación anterior, y al acabar el bucle reposa.
- **Cuándo.** Solo mientras algo de eso está en pantalla. Sin nada que se mueva, el bucle despierta exactamente como
  antes (`TICK` de 250 ms, o `PANE_TICK` de 30 ms con una terminal acoplada): ni una espera ni un dibujo de más.
- **Tope de fps.** Un fotograma dura `motion::FRAME` = 100 ms: **10 fps como máximo**, nunca por encima del máximo de
  15 fps permitido (`motion::MAX_FPS`). La fase es `ms transcurridos / 100` sobre el reloj monótono; el bucle espera como
  mucho hasta el inicio del fotograma siguiente y dibuja solo cuando la fase cambió (dos fases saltadas dan un dibujo,
  no dos). La entrada nunca espera por una animación: un fotograma es un dibujo y el bucle vuelve a leer las teclas.
- **Redibujado parcial.** Un fotograma de animación no lee el espejo, no recalcula el ajuste del radar (`sync_fit`) ni
  reconstruye el tablero: dibuja el estado que el bucle ya tiene, con la fase nueva. ratatui compara el buffer nuevo
  con el anterior celda por celda y escribe en la consola solo las que cambiaron, que entre dos fases son únicamente los
  glifos animados (una celda por fila viva o por sesión que trabaja; lo prueba
  `motion::tests::between_two_phases_only_the_animated_glyphs_are_redrawn`).
- **Pruebas.** Las pruebas del bucle que no miran las animaciones corren con el reloj quieto (`Clock::Still`), y las de
  `motion/tests.rs` con uno falso cuya hora fijan ellas: nada duerme.

## Cambios

The files the agents modified, each one whole with its changes marked, and a line editor (`src-tauri/src/tui/changes.rs`, with `draw.rs` and
`editor.rs`). `c` in navigation or `/changes` opens it over the whole screen, on the first file of the session selected in
the radar. What it shows, who a file is attributed to and what may be written is decided in [aether-changes.md](aether-changes.md);
this is how it behaves.

| Where | Keys |
|---|---|
| List | `j`/`k` and the arrows move by files, Tab changes between «por agente» and «por proyecto», Enter (also `→` or `l`) goes into the file, `e` edits, `r` reads git again, Esc or `c` closes |
| File | `j`/`k` move by lines, `n`/`N` by changes, `←`/`→` scroll a long line, `e` or Enter edits on that line, Esc goes back to the list |
| Editor | typing, pasting, Ctrl+Z, Ctrl+Y, Ctrl+K (takes the line out), Ctrl+S saves, Esc goes back to the file |

A click selects a file, a line or a grouping, puts the caret, or does what a hint says; the wheel scrolls.

**Reading the list.** Its frame says how many files there are and what they add and take away. Each file has what happened
to it (`~`, `+`, `−`), its name, its folder, and in columns a bar of up to five cells with the share of added and removed
lines, then their counts. A list under 40 cells has no bar.

**Reading a file.** The numbers stand on a margin of their own. When as many lines were added as removed in one place,
they are compared one by one and the part that differs stands on a deeper ground, unless the two lines have little in
common. The right border is a map of the whole file: green where lines were added, red where they were removed, amber
where both, and the part on screen lit. Inside the file the bottom border says which change the cursor is on
(«cambio 2 de 5»).

**Threads.** Git and the disk are asked on threads of their own and their answers are taken in on the loop's tick. One diff
is read at a time, the one selected when the last one ended. Git is read again after a save, on `r`, and at most every 15
seconds while the agents keep doing things. An open file is compared with the disk every 2 seconds: if nobody typed, the
new version replaces it; if somebody did, the frame says «cambió en disco».

**What waits for an answer.** An agent at work on the file (a second Ctrl+S saves), a file that changed on disk (Ctrl+R
takes the disk's, Ctrl+O saves over it) and leaving with something unsaved (Ctrl+D). No answer is a plain letter: the
second one comes up by itself while the user may be typing, and what is typed under it still goes to the text. Ctrl+C keeps arming the quit, except with
something unsaved, when it asks too.

**Under it** nothing is drawn, and neither the radar, the chat nor an attached terminal gets a key or a paste.

## Bandeja (`odd/tasks/bandeja-riel-orbita.md` T1; S1–S3)

One sheet over the interface that gathers everything that waits for the user (`src-tauri/src/tui/inbox.rs`). `!` in
navigation opens it, with the first pending item selected; it replaced the jump to the next alert. It floats over the
classic board and over an attached terminal alike, with the screen behind dimmed (`provider::dim_backdrop`, the
provider modal's). At 140×44 it is the prototype's 116×36 box; when a 90×22 sheet with its margins does not fit, it
takes the whole screen, and under 74 columns of body the preview goes under the list.

**What waits, most urgent first** (within one kind, the one that waits longest first). Each source is something the TUI
already holds; nothing is guessed:

| Mark | Item | Source |
|---|---|---|
| `◆` amber | an agent asks for permission | a radar row in `waiting-permission` (`tree::needs_user`, what the «avisos» pill counts); tool and detail from its last `PermissionRequest` event |
| `✕` ruby | an agent stopped | a root row in `error` (`tree::needs_user`), why from its last event; or a mission of this run that failed (`Mission::failed`), whose reason replaces the row's when both are the same terminal |
| `?` lavender | AETHER asks | the chat's open `Confirm` while its keys may answer it (`Panel::open_question`: no turn runs, the engine still holds it) |
| `↗` emerald | a branch is ready | a mission of this run that settled with a branch `readiness` found ready (ahead of its base, clean worktree, no git operation half done); neither merged nor discarded (`Aether::inbox_missions`) |
| `◔` amber, ruby | a quota runs low | every window under `hud::LOW_SHARE` (30 %), ruby under `hud::CRITICAL_SHARE` (10 %) (`HudModel::lows`) |

The «branch ready» item comes from git facts AETHER reads when the mission settles (the ones its final report says as
«Lista para integrar en …»), not from the agent's own closing line «RAMA LISTA PARA INTEGRAR: sí» (`aether/edit/handoff.rs`):
nothing parses that line, and the facts are what `/merge` relies on. The settle keeps them in `Mission::ready` and its
time in `Mission::settled_ms`.

**The sheet.** Left, two rows per item: its mark, who (brand icon and name, `✦ AETHER`, or the provider) and how long
ago; then what it needs and its one fact (`pide permiso · npm test`, `se detuvo · 429 …`, `rama lista · 3 commits`,
`cuota 5h · queda 3 %`). Right, what one would open the terminal to read: the agent's mascot (`sprite.rs`), project and
model, then what it wants to run and where, why it stopped, the files and commits of a ready branch, the question with
how long before it expires, or the quota's bar and when it renews. For a terminal Aether hosts, the preview shows the
last lines of its screen, read in solo-lectura with the same watch `/live` uses (`live_terminal::Watch`, opened on the
selected item only and dropped when the sheet closes). A session Aether only observes says so: it can only be answered
in its own window. With nothing pending: the planet and «Nada te espera».

**Keys.** `j`/`k` and the arrows move (wrapping); `o` closes the sheet and opens the item's terminal the way `o` on the
radar does, its row selected first (a session Aether only observes is selected in Radar and the chat says why nothing
opened; AETHER's question gives the chat the keys, where its card waits); `x` dismisses it and moves on to the next
pending one; `u` takes the last dismissal of this opening back; Esc, or a click outside the sheet, closes it. A
dismissed item stays in place, faint, until the sheet closes, and is gone after that; a new situation (a new permission
request, a new question) is a new item. Ctrl+C keeps arming the quit; every other key does nothing under the sheet. A
click selects an item or does what its hint says, and the wheel moves.

**Answers (T2; S4–S5).** Under the preview, each answer the selected item takes, one row each with its key in a cap,
the first one lit (`inbox::choices`). Answering moves on to the next pending item by itself, and the answered one stays
in place marked (`✓ respondiste: sí`, `✓ pedido a AETHER: integrar`) until the sheet closes; unlike a dismissal, `u`
cannot take an answer back: it already left Aether.

| Item | Keys | What they do |
|---|---|---|
| permission, Claude Code in a terminal Aether hosts, its dialog on screen | `1` Sí · `N` No | Enter (the cursor is on «1. Yes») or Esc (the «No» row says it takes it), written only while the screen is still the one read; `N` is the number the screen gives «No» |
| AETHER's question | `s` sí · `n` no | the chat's own answer, as its `y`/`n` (keys rule 18); a dangerous one takes only `n`, its phrase is typed in the chat |
| an agent that stopped, in a terminal Aether hosts | `R` reiniciar donde quedó | `/restart t-<id>` as if typed: AETHER asks its «sí» first |
| a ready branch | `Enter` integrar en `<base>` | `/merge <misión>` as if typed: every precondition, then AETHER's «sí»; nothing is integrated before it |

**Permission safety (S5).** Only one format is answered from the sheet, the one whose words say what each key does:
Claude Code's own dialog at the end of its screen (`inbox::claude_dialog`): «Do you want to …?», the cursor `❯` on
«1. Yes», and «N. No, and tell Claude what to do differently (esc)». The sheet's read of the hosted terminal (the same
solo-lectura watch, the host's `screen` rows) is what the key is checked against: the bytes go to the host with those
rows (`TerminalClient::write_if_screen`), and the host compares them with the screen it keeps and writes under the
session's lock, the one its output reader takes to draw, so nothing the program prints can come between the check and
the write. Then:

- a screen that changed (`screen_changed`), a host built before the operation (`bad_request`), or no answer from it:
  nothing is written, the sheet closes and the terminal opens, with a line in the chat saying why;
- any other program or format (Gentle Shell, Codex, Antigravity, a `[y/n]`, «Yes, and don't ask again», a screen not
  read yet): no answers are drawn («Este formato se responde en su terminal: o la abre.») and a key opens the terminal;
- a session Aether only observes: never answered, only opened (`o` selects it in Radar).

The host operation is `write_if_screen {id, data, screen}` (`terminal/host.rs`), tested against the real host in
`tests/terminal_host.rs`; the sheet's side is tested with a fake terminal (`inbox/tests.rs`): the key writes exactly
Enter or Esc while the dialog is still there, and writes nothing and opens the terminal when it changed.

**The line of the day (T3; S6): not drawn.** The prototype ends the sheet with the day in one line (when some agent
worked, when one waited for the user, and the minutes it waited). Aether does not keep that today: what the observer
sees lives in an in-memory ring of the last 5000 events (`EventStore`, `observer/headless.rs` `EVENT_CAPACITY` and
the TUI's copy, `tui/observer.rs` `RING_CAPACITY`), lost on every restart and too short for a day
with several agents, and nothing writes when a session waited or for how long. The sheet is built without the line; it
is not filled with estimates. How it could be recorded is a proposal waiting for the user's answer
(`odd/tasks/bandeja-riel-orbita.md`, T3).

**Not yet.** Clicking an answer (keys only for now).

## Riel · Órbita: the switch and the skeleton (`odd/tasks/bandeja-riel-orbita.md` T4; S7, S8, S14)

**The switch (S7).** `/interfaz` says which interface is in use; `/interfaz riel` (also `orbita`) and `/interfaz clásica`
change it and save the choice in `tui-settings.json` (`{"interface": "riel"}`, next to the theme, `tui/settings.rs`).
Case, accents and blanks do not matter; an unknown word changes nothing and says which two there are. When the file
cannot be written the change holds for this session and the chat says so. Without the key, or with a value that is not
one of the two, the interface is «Riel · Órbita»: it is the default, and the classic one is drawn only for who saved
`clásica` (until 2026-12-04 the default was the classic one). `tui/interface.rs` holds the choice (an atomic, per
thread under test, where it starts classic). The Bandeja (`!`) is the same in both.

**The geometry (S8, S14; `layout::rail`).** From 100 columns and 16 rows, «Riel · Órbita» replaces the classic layout;
under that, the classic narrow layout is drawn. There is no HUD row. At 140 columns: a margin of 1, the rail (24), 1 of
air, a trail and its cell of air, the chat (81), a cell of air and a trail, the right column (28), 1. The chat is what
the screen is for, so it takes every column the rail, the right column and the two trails leave (98 at 160 columns, 150
at 240, with the usual 18/64/18 split), and the conversation and the composer use all of them (see «The width of the
chat»). The right column is on screen only where the chat
keeps 80 columns beside it, from 139; from 138 down to 100 it goes and the quotas are one line over the chat, which
takes its columns (109 at 138, 71 at 100). The chat has more than half the screen at every width and is never narrower
than 60. From the top: a margin row, the quota line (without the right column), the row over the chat and its rule.
From the bottom: a margin row, the row of key hints, the input box (its text rows and two borders: the only box on the
screen, as wide as the chat) and a row of air; the chat takes the rest of its column.

**The constellation (`tui::render_constellation`).** The three zones are parted by lines, not by boxes. A rule under
the row over the chat joins two stars (`✦`), and from each star a trail (`│`) goes down between the chat and its
neighbour, a cell of air away from the chat, to the row of the key hints, where it thins out (`╎`, `┊`, `·`) and fades
into the night. Without the right column there is one star and one trail, and the rule fades out where the chat ends.
At rest the lines are `theme::FAINT` and the stars `theme::CALM`. The lines beside the zone the keys are in wear its
colour, well into the night: cyan between the rail and the chat while navigating, a quiet lavender round the chat
while typing; with a window open all are at rest. Every colour is one of the theme's or a mix of one with the night,
so `/theme` recolours the lines (`theme::repaint`). The trails are the column right before `Panels::aether` and the one
right after it; the rule is its top row.

**The width of the chat (2026-12-14).** The conversation and the composer under it are as wide as the chat, whatever
that is: no width of reading caps them and no margin is added beyond the one cell each row starts and ends with. They
follow the screen and the columns beside them, so a wider terminal, a divider dragged or a side hidden is more room for
words. A fixed column has been tried twice (80 cells until 2026-12-04, a centred 100 for part of 2026-12-14) and both
times the user asked for the space back: do not cap it again. The one row that stays within 100 cells (`READ_MAX`) is
that of a tool call, so its time is near it; what the call acted on, when it does not fit there, is written whole under
it at the width of the chat.

**Concentration (`F7`, or `Alt+2`).** The conversation and its composer alone, on the whole screen: no rail, no quotas,
no rule, no trails and no row over the chat, and one hint while typing, `F7 columnas`. A mode in force (PLAN, /btw…) is
still said at the top, because it changes what AETHER may do. The same key again goes back to the columns there were. It
is saved like any other choice of columns, with the ones to go back to.

The chat and the rail are drawn without borders, but `Panels::aether` and `Panels::radar` are given one cell larger on
every side than what is drawn, as if they had one. Every hit-test that takes the inside of a panel's block (the chat's
transcript, its buttons, the selection, the scroll, a click on the radar) therefore lands where the frame drew, through
the same code as in the classic layout. `Panels::detail` is empty: the detail becomes a floating sheet (T5). `hud` is
an empty rect at the top, which is how `layout::is_rail` tells this layout apart.

**What is drawn (T4).** One sheet of night (`universe::NIGHT`, the chat's own colour), with no stars and no planet in the
chat; the planet moves to the right column (T6). On the rail, «✦ AETHER» and the radar's rows; the filter, when there is
one, on the row over them and «más» on the row under them. Over the chat, the engine AETHER runs on at the left and, at
the right, the mode in force when there is one (`hud::modes`: PLAN or EDITA, and the autonomy's profile). Nothing else
is said there: until 2026-12-04 the row also carried the observer's chip when it was not live (with the stale-build
warning) and Engram's when it was not available, which filled it after every rebuild; those are now only on the
classic bar, and `/memory` says Engram's state. The counts the bar showed (sessions, alerts, unread) are not drawn: the Bandeja and the rail say them. The input box is
lavender while it takes the text and faint otherwise; under it are the key hints, quiet (the key a little brighter than
its word, no caps, not clickable, as before). The right column and the quota line are T6's (below).

**Not yet (later tramos).** The pixel wordmark, the rail's own rows (status mark, brand icon, subagent dots), hover and
the floating detail (T5). The planet in its orbit and the quotas as bars (T6). The full-screen terminal (T7). The
orbit's motion (T8). Live tests in the rail (T9).

## Riel · Órbita: the rail (`odd/tasks/bandeja-riel-orbita.md` T5; S9)

**The wordmark.** «AETHER» in half-block pixels over the rail (`tui::wordmark`): letters three pixels wide and five
tall, 23 cells by 3 rows, lit as glass, with its reflection on the row under it (see "Riel · Órbita: the crystal look").
Until 2026-12-08 each column was one flat step from `theme::LAVENDER` to the ring's pink (`universe::RING`).

**The rows (`roster::rail`).** One list, never side by side. Each project is a quiet heading, its name followed by a
hairline that fades out. Each root session is one
row: the cursor, its state mark, its brand icon and its name, the «done» check and the «unread» dot as on the radar,
and, while its sub-agents are not listed under it, one dot per sub-agent at the right of the row. A dot is ruby for one
that failed, amber for one waiting for the user, cyan for one working, and quiet otherwise. The cursor `❯` takes the
colour of the agent it stands on. The rail shows no model, no state word and no age. The tree lines are the radar's, each
carried by exactly one row, so `j`/`k`, Space, Tab, the filter, the scroll and a click work as on the radar. Standing on
a session or on one of its sub-agents lists the sub-agents under it (each its own line, as on the radar) and its dots go.

**Same-task comparisons.** A root mission row gets a distinct `≋<group> · A` or `≋<group> · B` mark when an explicit
comparison reservation names that mission and its recorded worktree exactly matches the row. The mark travels with the
agent row in both interfaces; shared project folders or similar task text never create a badge. `ids[0]` is the persisted
group key, so both sides keep the same short label across restarts.

**Nickname and activity chip (`odd/tasks/panel-agentes-apodos.md`; proposal B of `docs/aether-panel-agentes-propuestas.md`).**
Still one line per agent and 24 cells wide: `<programa>·<apodo>` and, at the right, a one-cell chip of what the agent does
now, before its sub-agent dots.

```text
  ● ✻ claude·tests    ✎
  ◆ ✻ claude·refac… ⏸ •
  ● ✦ agy·docs        ⌕
  ○ ✦ agy             z
```

- *The nickname* is the first two significant words of the first prompt the session captured (`nick::from_text`: no
  stopwords, lowercase, at most 14 characters). It is fixed when that prompt is first seen and does not change for the
  life of the session. Two sessions of the same program in the same project that would share it get `·2`, `·3`…
  (`tests·2`). Only root sessions have one; a sub-agent keeps its role. The alias you gave a terminal wins: with an
  alias the row says `claude «alias»` as before. Nothing is invented: with no captured prompt the row says the
  program's name alone, and the nickname never comes from the project's name or the model. The mission slug of an
  agent AETHER launched is not a source yet (`nick::from_slug` exists, nothing feeds it).
- *Narrow rows.* When the row is short of room the nickname gives way first (`claude·refac…`), the program's name
  stays whole while it fits, then the sub-agent dots are cut, and the chip is the last thing to go.
- *The chip* (`nick::chip`), one glyph in the colour of the state (the colour only reinforces it: every chip is also
  in `/leyenda`):

  | chip | means | when |
  |---|---|---|
  | `✎` | edita | an edit tool is open |
  | `⌕` | lee o busca | a read or search tool is open |
  | `⌨` | ejecuta un comando | a command tool is open |
  | `⚙` | otra herramienta | any other tool is open |
  | `⏸` | espera tu permiso | the session waits for a permission |
  | `?` | espera tu respuesta | the session waits for an answer |
  | `✕` | error | the session ended in an error |
  | `z` | reposo | idle, interrupted or ended |

  The chip disappears when the observation is not current: a terminal the host no longer vouches for (`sin host`), a
  hosted terminal with no telemetry (`abierta`, `cerrada`), or a session that works with no tool open say nothing.

**Standing on a session (`tui::render_peek`).** In navigation, with no window open, under the rows of the rail:
- a rule that starts in the agent's colour and then fades into the night;
- its mascot;
- who it is, the project and the model, what it does and since when;
- its sub-agents (a failed one in ruby, the finished ones counted);
- the last thing it said, in plain words and at most three rows broken between words;
- `Enter terminal` and `o detalle`, the two keys of the agent it stands on.

All of it comes from `detail::Model`, the same session the detail panel draws. While you type to AETHER it is not drawn.

**The floating detail.** `layout::sheet` is the rail layout's `detail` rect: 100×30 at most, centred, two cells clear of
every edge. `o` or `O` (with or without Shift: the key is matched by its character) opens it on the detail's overview,
the header and the four windows Subagentes, Actividad, Archivos and Mensaje, exactly what the classic panel draws
(`detail::render`; nothing is drawn twice and nothing is added to it). `1`–`4` and `0` open a window of it, with or
without the overview behind. While it is open the screen steps back (`provider::dim_backdrop`). The sheet takes the
wheel and the clicks before the chat under it: a click on a window of the overview opens it.

- **It follows the selection.** On the overview the keys are still the rail's: `j`/`k` move the selection and the
  sheet shows the agent it lands on. A project has no detail, so on a project line the sheet is not drawn and comes
  back with the next agent. Inside a window `j`/`k`, PageUp/PageDown and Enter are the window's, as in the classic
  panel.
- **`Esc` goes back one level:** the sheet of a sub-agent, its list, the overview, and from the overview it closes the
  detail (`Nav::overview` holds it open; `Win::Back` lets go of it). A window opened by its number with no overview
  behind closes on `Esc`, as before. `o` on a window returns to the overview.
- **Enter is the terminal.** On an agent, Enter opens its hosted terminal (the route `o` takes in the classic
  interface; the loop turns the key's `Select` into `OpenTerminal`). On a project it folds or unfolds it, as before.
  With no hosted terminal selected the chat says «Selecciona una terminal alojada en Radar para abrirla (Enter).».
  The raw full-screen passthrough (`O` in the classic interface) has no key here.
- It is read-only, like the panel: no key in it writes to an agent.

With the detail closed the sheet is not there: the mouse code drops its rect, and its cells are the chat's.

**Deviations from the prototype.**
- The projects stay as quiet headings. The radar's keys, its folding and its filter move through the project lines, and
  dropping them would change how the rail is navigated.
- The prototype's `Espacio` opens the detail; here Space and Tab still fold a project (existing keys win), and the detail
  opens with `o` (its windows with `0`–`4`, as before).
- «Al pasar» is standing on a row with the keys or a click: the mouse moving over a row does not show it, because the
  TUI does not track mouse movement today.

## Riel · Órbita: the crystal look (2026-12-08; `docs/aether-riel-cristalino-propuestas.md`, direction A)

How the rail is drawn, not what it says or does: the keys, the clicks, the filter, the folding, the 24 columns, the
rows from the top (`RAIL_TOP`) and the text of every row are what they were. Three directions were compared in
`docs/aether-riel-cristalino-propuestas.md`; this is the one it chose, «Cristal».

```text
 █▀█ █▀▀ ▀█▀ █ █ █▀▀ █▀▄      the lit edge on the top pixel row, the body under it
 █▀█ █▀   █  █▀█ █▀  █▀▄
 ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀
 █ █ █▀▀  █  █ █ █▀▀ █ █      the reflection, each half row further into the night

   aether ───────────────     a hairline that fades out
 ❯ ● ✻ claude·tests    ✎      the pane: light comes in at the left and dissolves
   ◆ ✻ claude·refac… ⏸ •
```

- **The wordmark is lit glass (`tui::wordmark`, `tui::wordmark_ink`).** The same letters and the same cells. The top
  pixel row is a lit edge: the bright star's white (`universe::BRIGHT_STAR`) at the first column, half way to the
  ring's pink (`universe::RING`) at the last. Under it the body goes from `theme::LAVENDER` to the ring's pink, and
  every pixel row is two columns further along than the one over it, so the light falls across the letters.
- **Its reflection.** On the row of air between the word and the list, the word's two lowest pixel rows mirrored, in
  the night sky's dim violet (`theme::CALM`): the nearer half row 45 % of the way into the night, the further one
  75 %. The filter is written on that row, so while there is a filter the reflection is not drawn.
- **The selected row is a pane, not a slab (`roster::pane`, `roster::pane_ink`).** Its band is the night with 13 %
  of the keys' cyan (`theme::CYAN`) at the first cell, and 85 % of that light is gone at the 24th, a step at every
  cell (until 2026-12-08 it was flat `theme::SELECTED_BG`, which the classic radar keeps). The cursor `❯` in the
  agent's colour and the text of the row are unchanged, so the selection is still said by a glyph and not by the band
  alone. A sub-agent's row and a project's heading take the same pane when they are the selected one.
- **A project's heading has a hairline (`roster::hairline`, `roster::hairline_ink`).** After the name (and the count
  of a folded project), a cell of air and a rule in the night sky's dim violet (`theme::CALM`, the colour of the
  constellation's stars at rest): 55 % of the way into the night at its first cell, about as quiet as the
  constellation's lines, and 95 % at its last. The row's last cell stays free. A name that leaves fewer than two cells
  for it has none: nothing is cut from the name to make room.
- **The rule of the view under the rows (`tui::render_peek`)** is the same hairline after its six cells in the agent's
  colour (until 2026-12-08 the rest of it was flat `theme::FAINT`).

**`/theme`.** Every colour above is one of the theme table's (`theme::SOURCE`) or a mix of two of them, never of
three: that is what `theme::repaint` can take to another palette (`theme::derived`). It is why the lit edge and the
body are two separate ramps and not one colour mixed with white and then with the night, and why nothing fades into an
agent's brand colour, which no palette maps. The tests pin it (`theme::themed`).

**Fades are a hue into the night, never a grey.** `theme::derived` recolours a mix by finding the two table colours it
lies between, a cell at a time. The table's greys and dark backgrounds (`FAINT`, `BORDER`, `MUTED`, `SELECTED_BG`,
`USER_BG`, `SURFACE`, the night) sit on nearly one line, so each cell of a grey fade is found between a different
pair, and the other palettes do not keep those pairs in the same order: measured on 24 cells, a fade from
`SELECTED_BG` or from `FAINT` into the night came out in patches under «alto-contraste» and «claro» (a cell up to
68 nearer the light than the one before it, of about 120 from end to end). A fade of a hue is found between its own
two colours: cyan and `CALM` into the night stay in order under the three themes (10 at most, a rounding's worth, of
60 to 230). `roster/tests.rs` pins that for the pane and for a hairline of every length. A new fade on the rail should
start from this rule.

**Small screens and plain consoles.** Nothing here takes a cell the rail did not already have, so 100 columns and a low
screen draw it as before: the view under the rows is the first thing a low screen cuts, as it was. A console without
24-bit colour shows the same glyphs in the colours it approximates; the cursor, the state glyphs and the chips do not
depend on any of the fades.

**What it could have been.** «Filamento» (letters of box-drawing lines, a selection with no band) and «Faceta»
(letters cut in two tones, corner marks round the selected row) are in the proposals document with why they were not
chosen: both lean on glyphs that are not one cell wide in every font, and the second needs colours `/theme` cannot
recolour.

## Riel · Órbita: the right column (`odd/tasks/bandeja-riel-orbita.md` T6; S10, S14)

The wide layout follows the conversation-first 18/64/18 split where the minimum rail, 28-cell orbit and 60-cell chat
allow it. The right stack collapses to the quota line when the terminal is short, keeping the chat and quota summary
available without squeezing the transcript. The shared dark palette uses canvas `#0B0D12`, surface `#141720`, the user's
messages `#192333`, selection `#1B2638`, text `#E8EAF0`, secondary text `#929BAD`, Aether `#A89BFF`, activity `#56D4DD`,
success `#70D6A4`, warning `#E9B872` and error `#F08080`. The rail, the chat and the right column are one sheet of night: no column has a background of
its own, so the pixel wordmark and the orbit never sit in a box of another tone, and only the constellation's lines
part the zones. Theme remapping still follows `/theme`.

**The planet in its orbit (`universe::orbit`).** At the top of the column is a box 28 cells by 13 rows, in half-block
pixels on the night, centred in the column whatever its width (`orbit_box`, which the clicks on a moon share): the
ellipse sits over the middle of the quotas under it. A faint ellipse (`orbit::TRACK`, centre 13,12 and half axes 12
and 11 pixels) clears the medium planet, which sits inside it without its sparkles. Under it is the row of the planet's
ornaments, the same one the classic figure draws: `/planet nombre` and `/planet corazón`, both off by default, so the
row is blank. Nothing in it moves, and no word is written over the planet.

**What the selection says (`orbit_caption`).** Under the ornaments' row there are two rows, centred, that hold only
what was observed and never a word for what is missing. The first is the project the selection is in, in bold, with
the branch of the mission linked to it and `limpia` or `cambios` when the mission says so (the renderer runs no Git or
filesystem query per frame). The second counts the agents at work and the ones that need the user, each with the mark
its row of the rail wears (`● 3 activas   ◆ 2 atención`), so the marks need no legend; a count of zero is left out.
With nothing selected and nobody at work both rows are blank: the rail already counts the agents and says when there
is none.

**The quotas (`Quota::rail_lines`).** Under the title `CUOTAS` on row 17 of the column, two cells in on each side:
- **Providers.** Each provider is its icon and name, with a blank row between providers.
- **Windows.** Each window is one row: its label, a hairline bar of what is left (`━` in its colour over a faint `─`),
  the percent and, when the provider reported a future reset, `↻ 14:05` or `↻ 23/01 14:05`. Anything left shows at
  least one cell of bar.
- **Shared columns (`Quota::rail_clock`).** Every window row of the panel has the same columns: a cell after the
  label, the percent in five cells and the resets in one column as wide as the longest of them, kept clear on a row
  that has none. The bars end and the numbers start at the same cell on every row. Where writing the resets whole
  would leave some provider a bar under six cells (the narrowest column, 24 cells of quotas), a reset on another day
  says only its day (`↻ 30/04`, `Reset::Day`), which is as wide as a clock, so the columns still line up. Only a
  column narrower than any the layout makes lays each row out alone, as before: the reset shortens only its own bar
  and is left out where it does not fit.
- **Colours.** What is left is calm, amber under 25 % and ruby under 10 % (`RAIL_LOW`, `RAIL_CRITICAL`, as the
  prototype says). The percent is quiet while there is enough and bold in its colour when it runs low. The classic
  quota panel keeps its own marks (amber up to 30 %).
- **Money and missing readings.** Money (a DeepSeek balance, or what a direct key spent) is a number at the right of
  the name. A provider without a reading says «sin lectura» there and draws no bar. When that does not fit beside the
  name, it goes on the row under it.

**Compact fallback (`Quota::rail_line`).** Under 139 columns, or when the terminal is too short for the full side stack,
the quotas are one line over the chat, at its right: each provider is its
icon and what is left of each window (`58% · 22%`, the low ones in colour), or its money. Providers with no reading are
left out of that line. The remaining space holds as many whole clocks as possible, shortest first. If the percentages
alone do not fit, the line is cut from the left.

## Riel · Órbita: the terminal full screen (`odd/tasks/bandeja-riel-orbita.md` T7; S11)

With «Riel · Órbita», Enter opens a hosted terminal zoomed (`Attached::bare`). It takes the whole screen: no status row of
AETHER, no input row, no border around the child.
- **The tabs.** The top row holds the tabs, numbered as `Ctrl+N` reaches them, the focused one lit.
- **Right of the tabs.** Only what the terminal's status bar said that one needs: «finalizado (código N)» or
  «desconectada» when it is not alive, the history being read back, the history mode, the armed `Ctrl+B` prefix, the
  search being typed, a hint, or else the way out (`Ctrl+B prefijo · Ctrl+] volver`). Then `✦ AETHER`, the first to go
  when the row is short. The name, `t-<id>` and «foco» are the tabs'.
- **The child's size.** It is sized to every row under the tabs.
- **Two panes.** `Ctrl+B %` puts the two side by side with a faint column between them.

The keys are today's. `Ctrl+B z` unzooms: the classic attached view comes back, with the chat beside it, its frame and its
status bar. `Ctrl+B c` (the chat) unzooms too, and the terminal is full screen again once it takes the keys back. Mouse selection, the wheel and the child's own mouse work over the bare
pane as over the framed one: they use the pane's cells.

## Riel · Órbita: the moons of the orbit (`odd/tasks/bandeja-riel-orbita.md` T8; S12)

**One moon per session.** Every root session the rail lists is a moon on the ellipse (`roster::moons`). A folded
project lists no session, so its sessions have no moon. A moon is centred on a pixel of the orbit: that pixel in its
colour and, dimmer, the four round it. How it looks says what its agent does (`orbit::Doing`):
- **Working** (`working`, `running-tool`). A moon in its brand's colour. It goes round one pixel of the orbit every
  0.7 s (`FRAMES_PER_STEP`), about 45 s a turn, with a trail of five fading pixels of the orbit behind it.
- **Resting.** One dim pixel of its brand's colour, still.
- **Waiting for the user** (`waiting-permission`). Amber with a halo, still.
- **Failed** (`error`). Ruby, still.

The moon the cursor stands on (or whose sub-agent it stands on) wears a halo and is drawn over the others. Where moons
cross, the one that needs the user stays on top.

**The way it goes (`orbit::path`, `orbit::Travel`).** A moon goes along the orbit's own pixels, in order: the line is
one pixel thin all the way (each pixel touches the next, none is the inside of a corner), so a moon never jumps, never
stalls on a corner and never leaves the line. Where a moon is depends only on how long its agent has worked. The board
keeps that per session (`Board::travel`, noted at every rebuild): a session first seen takes the pixel farthest from
the other moons, so nobody else moves for it; its moon sets off from where it rests when its agent starts, goes on
while the agent runs a tool, and rests where the work stopped. Nothing takes it back to a starting place.

**When it moves.** The moons move only at the animations' frames (`motion.rs`). With «Riel · Órbita» these run while
some session is at work, running a tool included (`Content::moving`; on the classic screen, only while a session's dot
turns). With nothing at work every moon is still, and the screen at rest never wakes for the orbit.

Until 2026-12-04 a moon's place was an angle worked out from the animation clock and rounded to a pixel, and the
frames stopped while a session ran a tool. The moon then jumped back to its place of rest at every tool call and at
the end of every turn, moved in uneven steps, and sat half a pixel off the line.

**Deviation from the prototype.** The prototype makes a resting moon drift and a waiting one beat. The brief says
«la que descansa es un píxel apagado y quieto» and «la que me espera es ámbar con halo, quieta», so both stay still.

**Cost.** `cargo test --release --lib tui::perf -- --ignored --nocapture --test-threads=1` has a `rail_frame`
measurement: one frame of the rail at rest, and one at every animation frame. Both are with 1 and 5 busy agents, on a
200×50 screen. Before the moons, on this machine, the medians were 0.44/0.44 ms (1 agent) and 0.45/0.45 ms (5 agents).
With them, they were 0.44/0.44 ms and 0.46/0.46 ms. That is within the noise.

## Riel · Órbita: live tests in the rail (`odd/tasks/bandeja-riel-orbita.md` T9; S13)

While a live test runs, the rail has one more row under the agents (the row after the last session, with a row of air
before what standing on a session shows): a cyan dot, `▷ pruebas` and, at its right, the step the run is on of all of
them (`4/7`). The dot beats with the animations' frame while some agent works, and is steady otherwise.

The orbit of the right column says the same: the stretch of its ellipse of the finished steps is cyan (`orbit::ARC`),
from the top round to the right. With every step done, the whole orbit is cyan.

**Where the numbers come from.** `live_test::progress` gives the finished steps (passed, captured, key sent or failed)
of all the steps of the run in course. A run that stopped is no progress, so the row and the arc go away when it ends.
The chat's idle tick reads it once into the spectator (`Viewer::track`): drawing reads no lock. The TUI's tests never
read the process's run.

**The run opened.** With «Riel · Órbita», `/live` opens the run over the whole screen except the input box
(`Viewer::render_full`).
- **The tabs.** One row of tabs on top: `▷ pruebas`, and at the right `/live close vuelve` and `✦ AETHER`.
- **The steps, at the left** (36 cells). What the run tests, «Paso N de M · corriendo» (or «terminada»), a bar of the
  steps done, and every step with its mark: `✓` done, `✕` failed, `●` the one running, `○` still to come.
  The run's notes come after the steps.
- **The screen under test, at the right**, in a quiet frame titled «pantalla en vivo». It shows the screen's rows as
  text, never its control sequences. A web run says `/live open`.

Nothing of the rail, the chat or the right column is drawn, and a click reaches only the input (`live_screen`). Under
100 columns the classic layout keeps today's spectator inside the chat.

**What stays the same.** `/live` and its subcommands are unchanged, and they are still typed in the input. The row is
not one of the rail's sessions: the keys and clicks do not reach it, and nothing opens from it. The row only shows when
the rail has a row free under its sessions.

## Riel · Órbita: «Mientras no estabas» (`odd/tasks/bandeja-riel-orbita.md` T10; S15)

When you come back after 10 minutes or more, AETHER's chat says what happened meanwhile. It is one message titled
«Mientras no estabas», at the bottom of the chat. It is only shown with «Riel · Órbita», and only when there is
something to tell: there is no greeting and no empty message. The message stays on screen: it is never sent to the
model and never stored with the conversation.

**Since when.** The last look is the last key, click or paste. When the terminal reports focus, the moment it lost the
focus also counts as a last look. Mouse moves alone do not count.

The last look is saved in `tui-settings.json` (`last_look`, epoch ms). It is saved at most once a minute while you work,
and at once when the focus is lost and when Aether quits, so the time with Aether closed counts too. The TUI asks for
the focus reports together with the mouse (`EnableFocusChange`) and turns them off with it.

**When it is said.** You come back when the focus returns, on the first input after the gap, or when Aether starts. The
very first start has no last look, so nothing is said.

**What it says.** The worst comes first, and at most five rows come from the observer; past that, «y N más».
- `✕ <agent> · <folder> se detuvo con un error`: a root session stopped with an error (an `error` event, such as Claude
  Code's `StopFailure`).
- `✕ <agent> · <folder> repitió N veces un comando que falla`: the monitor's loop of failures.
- `✕ <agent> tiene la cuota casi agotada`: a quota window at 90 % or more.
- `◆ <agent> · <folder> te espera hace N min`: who waits for your permission right now, from the radar's root rows.
- `○ <agent> · <folder> cerró un turno (observado) · N archivos · N turnos`: a root turn that changed files or ran a
  minute or more. This is observed activity, not a declaration of task completion. The counts come from the stored
  session, and a count of zero is left out.

**Where the data comes from.** The observer, the process that runs while the TUI is closed, now keeps the log of what
happened (`away::AwayLog`). Its `Monitor` feeds the log the loops. The monitor runs without a ticker, so it reports no
blocks and no stalls: who waits now is the radar's to say.

The TUI asks with the read-only request `Away { since }` and gets back `Away { report }` (`away::report`: rows, how
many more, and whether part of the time nobody watched). Sessions closed while no observer was running come back from
the database, as `away::away_summary` already did. The request runs on a thread of its own, with 500 ms to answer.

An older observer does not know the request, and an observer without the log answers an error. In both cases the TUI
says nothing, never «nada pasó».

**Not counted.** Blocks the observer remembered: they are either still waiting, and then the radar tells them, or no
longer need you. Also left out is the old summary's line about what some agents cannot report: it is noise.

**Deviation from the prototype.** The prototype's briefing colours its marks. Here the message is a chat output like
`/help`'s, and its marks `✕ ◆ ✓` take no colour of their own.

**Questions, interruptions and sub-agents of every harness (odd/tasks/subagents-and-attention-states.md).** Each adapter
marks an assistant message whose text ends by asking the user (`model::asks_user`: its last line is a question, or a
question followed only by its options) with `asks`, read at parse time so it holds with text capture off. A turn that ends
on such a message is `waiting-answer`: listed in the Bandeja as «te pregunta», counted as needing the user, and its toast says
«Está esperando tu respuesta.» instead of «Terminó». A question in a sub-agent's answer is for its parent and is ignored. A
turn that has ended stays ended against late lines (a transcript copy of the answer, a tool result, an end mark); a prompt,
a tool, a permission, an error or a model call (a wake-up turn) starts another one. A Claude Code sub-agent lives inside
its parent's session (`actor_id`): the radar lists it as a child row `<session>/agent-<id>` (`session_rows_with_actors`),
and its events no longer move its parent's state or model. A Codex sub-agent whose parent was only seen at startup announces
that parent first, so it is listed under it. A native `agy` terminal is tied to the conversation whose first request it
started (`console_link`), so one AGY run is one session.

## Live mission card (ideas-visuales-chat)

A launch occupies one place in the conversation. The name, program, model and effort stay together; «elegido»
is the requested setting, not proof of what ran. On narrow terminals the details move below the name.
The dot, not colour alone, marks the observed phase. A running check can show «verificando»; idle by
itself never proves «lista». A failed or interrupted watch leaves its warning on the card.

The footer counts observed child agents and commits when known. «sin datos» is not zero. Age is time since
launch. The local console updates the same mission ID without adding a message per refresh. Only an exact
redundant success notice is folded into that card; warnings, independent answers and approvals stay visible.
This does not rewrite stored turns or the reports sent to non-terminal clients.

### Where context starts

«↑ Fuera de contexto» separates older visible turns from the history included in the last model request.
On resume it marks the bounded source maximum (48 turns) as an estimate. The next model request replaces that
estimate using the history actually kept by `fit_prompt` in both transports. That window grows with the engine's
input budget, while a small or unknown budget keeps the 12-turn, 800-character fallback; the fitter measures the
complete UTF-8 prompt and drops older turns before cutting the world. The current user request is separate. Tool
rows and local notices do not count; a hidden options note can consume a slot. Per-turn text is sanitized once and
may be longer for larger budgets, but is still bounded.

«Hechos fijados» shows only available thread context, not guesses from the cursor or from a chat reply.
With no facts it says «sin datos» at the boundary. `history_window::visible_facts` is the single display
hook for future pinned facts. It does not store facts, summarize turns or change `/compact`.

### Steps of a request

«✦ Plan» stays in the thread while the engine reports its remaining steps. A queued message is not a step.
The classic «Pendientes» header still lists what is waiting. The transcript keeps the steps together in
both layouts. A new request starts a separate plan; answering a pending question continues the current one.

A matched tool can show «en curso», «esperando», «hecho» or «falló». «atendido» means the engine consumed
a step, not that the result passed a check. A missing or ambiguous match is never a reason to show a check
mark. These are local visual receipts, not a persisted task database or a change to the tasks protocol.
