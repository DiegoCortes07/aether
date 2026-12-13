# Native continuity pilots: isolated stdio only

**Keep the existing runtime.** These are real local subprocesses running
scripted protocol responders. Neither a real model nor a real provider
process was started. The pilot clients are compiled only in Rust tests,
have no bridge or account and cannot be selected by a live chat.

## Codex first

The [App Server protocol](https://developers.openai.com/codex/app-server/)
describes initialization, thread start/resume and turn start/interrupt.
The local npm manifests report 0.177.4. A fake stdio peer checks that each
turn gets read-only policy; all approval requests are declined. Thread,
turn and request IDs plus the active lease gate the response. The first
matched successful terminal ends it. Old text, completions and duplicate
usage do not create new work. The same counter subtraction as exec applies.

From `src-tauri` run `cargo test --offline --lib aether::pilots::codex`.
For the benchmark only:
`cargo test --offline --lib aether::pilots::codex::synthetic_cohorts -- --ignored --exact --nocapture`.
Never opt in to ignored tests as a group.

Milliseconds, nearest-rank p50 / p95, same short synthetic task, model,
no tools, output and environment. Each trial starts a thread, uses it
again, discards the client, then resumes that thread in a new process.
Setup includes initialization and cold thread creation. Resume is the
separate protocol exchange. First text and total are offsets from entry.

| Mode | n | Spawn + setup | Resume | First visible text p50 / p95 | Total | Input / cached / output per turn | Idle RAM | Errors / fallbacks |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Cold | 20 | 162.153 / 275.775 | N/A | 164.911 / 289.722 | 164.972 / 289.745 | 100 / 40 / 2 | Not sampled | 0 / 0 |
| Resumed | 20 | 171.402 / 251.635 | 2.856 / 14.306 | 179.184 / 312.758 | 179.215 / 312.894 | Unknown without baseline | Not sampled | 0 / 0 |
| Active | 20 | N/A | N/A | 3.504 / 21.257 | 3.526 / 21.741 | 100 / 40 / 2 | Not sampled | 0 / 0 |

These timings describe Node startup and scripted IPC, **not** provider speed,
price or token savings. The [exec fixture](codex-continuity.md) is a different
protocol and run, not a matched control. No idle RSS or real authorization
refresh was measured. No deployment is justified.

## AGY second

The [AGY ACP interface](https://antigravity.google/docs/cli/acp/) is an
agent connection, not a raw inference API. Follow the [official access
boundaries](https://antigravity.google/docs/faq/) and [terms](https://antigravity.google/terms/).
The earlier local inventory reported 1.5.30, not a live test.
The [ACP prompt protocol](https://agentclientprotocol.com/protocol/v1/prompt-turn)
correlates updates with a session. A session ID alone cannot disambiguate
late updates from an earlier prompt in the same session.

The isolated client therefore tries **process reuse, not authority reuse**:
each warm prompt uses a unique new session with a local handoff. It rejects
reissued IDs, drops the connection after 16 sessions, offers no client
filesystem or terminal, and answers permission requests with cancellation.
A load requires advertisement, a successful reply and matching nonblank
assistant replay. Historical tools are inert. Loaded sessions use a separate
connection, never returned to the warm slot. The production scoped MCP bridge
cannot currently prove that its authority can rotate on a warm connection;
it continues to start per turn.

Run `cargo test --offline --lib aether::pilots::agy` in `src-tauri`. These
are functional probes only, not a latency or memory comparison. No account
access, billing, quality or retention test was run.

## Failure boundary

The client admits one lease, at most 128 frames, 32 KiB per frame, 8 KiB
visible output, at most 5 seconds for setup and 2 for the synthetic reply.
The fixture exits after 60 seconds idle. An unsupported or rejected load can
return a local handoff before dispatch. Once sending the prompt is possible,
cancel, disconnect, overflow and timeout drop the child, return an uncertain
outcome and require reconciliation; never send again automatically.
Rollback is to omit the test modules, not to change runtime configuration.
