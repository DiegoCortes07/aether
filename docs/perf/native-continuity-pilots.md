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

## Why the runtime stays per turn

As of this local evaluation, there is **no authorized live proof for any row**.
The interface column is package/file metadata and source inspection, not a
claim that a signed-in CLI ran. No account, quota, login or credential routing
change is part of this work.

| Adapter | Documented capability | Local interface | Synthetic evidence | Not established; decision |
| --- | --- | --- | --- | --- |
| Codex | [App Server](https://developers.openai.com/codex/app-server/) starts and resumes threads and addresses individual turns. | CLI 0.177.4; exec with exact resume. Counter fixture originally from 0.177.3. | [Exec metering](codex-continuity.md), scoped snapshots, test-only stdio client, interruption and stale requests. | Authority rotation, actual usage schema by CLI version, real latency and idle RAM unknown. Do not enable the pilot. |
| AGY | [ACP](https://antigravity.google/docs/cli/acp/) speaks to the agent, subject to [access constraints](https://antigravity.google/docs/faq/). | 1.5.30 in prior inventory only. Scoped launch distinct from ordinary worker. | Dedicated load, replay check, rejected load; fresh sessions on a bounded simulated connection. | No proof of fresh bridge permissions on a reused connection. Keep per-turn isolation; no pooling or raw-model proxy. |
| Claude | [Streaming input](https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode) can address an already running agent. | File version 2.1.346.0; explicit UUID resume and child auto-memory disabled. | Existing scoped runner and conversation checks only, not an SDK trial. | No proof of supported deployment credentials, memory isolation across warm turns or fresh approvals. No SDK adoption. |
| OpenCode | [Session API](https://opencode.ai/docs/build/api) includes session lookup. | CLI 2.5.1; standalone run may create a missing session. | Existing local handoff checks, not an HTTP server trial. | No verified server identity, listener confinement or lifecycle. Keep bounded local history and restricted CLI. |
| Pi / Gentle Shell | [RPC commands](https://docs.pi.dev/latest/rpc-commands) include model selection. [RPC lifecycle](https://docs.pi.dev/latest/rpc) distinguishes settled runs from handled prompts. | Prior inventory only: Gentle Shell 5.3.0, peer 1.6.0, standalone Pi 1.2.0. No assumed launcher resolution. | No Pi client or RPC trial. Aether tests its own handoff and scoped model selection. | Active binary, negotiated commands and extension effects unknown. Reference only, no runtime dependency. |

No synthetic test establishes retention, pricing, provider quality, native
compaction thresholds or eligibility for a service. A live experiment and
a durable schema for richer paired evidence are separate decisions.
