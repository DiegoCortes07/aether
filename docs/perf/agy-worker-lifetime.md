# What stays warm in AGY

Only the **tool-free** ACP provider reuses a process. Its restricted agent
has no tools and inherits no MCP servers. Every prompt still opens a new
session, sets the requested model and closes the session. It never carries
the user's answer to a confirmation into another turn.

The worker closes after 60 idle seconds, or rotates before a 65th session.
The request lock also guards expiry. A disconnected timer cannot reap a
replacement process. Reissued session IDs, unconfirmed closes, process
loss, cancellation, tool requests and timeouts discard the worker. A
subsequent request starts clean; the failed prompt is not replayed.

The native tool adapter is different: its staged configuration contains a
turn-specific relay. Aether creates a new child, ticket and bridge for each
turn. A compatible saved chat can load a native session, but reuse of that
session never reuses a tool grant. Changing the active scope prevents reuse.

The tests in `src-tauri/src/assistant_agy/tests.rs` run a scripted Node peer
with a synthetic generation ID. They do not exercise a Google account.
