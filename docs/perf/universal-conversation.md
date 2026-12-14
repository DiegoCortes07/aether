# Universal conversation: local interface and measurement evidence

## Decision

Keep privileged MCP execution per turn. Only the restricted, tool-free
AGY provider can park its existing ACP worker. The repository has synthetic
protocol peers for Codex App Server-shaped JSON-RPC and AGY ACP, but no
authorized live provider observations. A local harness now measures fixture
startup versus fixture-process reuse; it is not evidence that a production
adapter is faster, preserves provider context, or can safely reuse authority.

## Local interface inventory

This inventory distinguishes repository evidence from a verified service
capability. No external documentation, account, network connection, provider
binary, credential, or user profile was consulted for this task.

| Interface | What local evidence establishes | Limits / safe path |
| --- | --- | --- |
| Pi / Gentle Shell | Inspected bundled `@earendil-works/pi-coding-agent` 1.6.0, `dist/core/session-manager.js`: `appendMessage`, `appendThinkingLevelChange`, `appendModelChange`, `appendCompaction` and `buildSessionContext`. Gentle Pi 5.3.0's `extensions/gentle-ai.ts` switches live orchestrators through `setModel` and `setThinkingLevel`. | Use the distinction between stored entries and the rebuilt model view. Do not import their session files, auto-switch profiles, or make them runtime dependencies. |
| Codex App Server | `src-tauri/src/aether/pilots/codex.rs` is an isolated test pilot; `codex.cjs` is a deterministic stdio responder. It exercises initialize, thread start/resume, turn start, interrupt, approval decline, deltas and token-usage snapshots. | The CJS file is not Codex. Production CLI execution, current wire compatibility, credential routing, authority refresh, native memory, and session retention remain unverified. Existing production path remains per turn. |
| Claude Code / Agent SDK | `docs/perf/native-continuity-pilots.md` records a prior local inventory and scoped-runner checks, explicitly not an SDK trial. | No Claude process or SDK was run. Resume guarantees, warm-process permission renewal, shared-memory isolation, and current package/version behavior are not established. Use existing per-turn path pending separately authorized tests. |
| AGY ACP | `src-tauri/src/aether/pilots/agy.rs` plus `agy.cjs` model a local ACP peer with synthetic session load/new, replay, prompt and permission cancellation. The pilot denies tools and uses synthetic paths. | A local responder is not AGY. The actual service, account, launch mode, tool policy, permission rotation, latency, and retention are unverified. Preserve per-turn production isolation. |
| OpenCode | `docs/perf/native-continuity-pilots.md` records a previous CLI/API inventory and local handoff checks. | No server was started and no HTTP endpoint, listener binding, authentication, session lifecycle, or external tool behavior was exercised here. Do not treat a session lookup API as authorization to reuse a worker. |
| Direct provider APIs | `docs/portable-conversation.md` describes rebuilding each request from Aether-local sources and keeps direct-API answer text in RAM. `docs/perf/codex-continuity.md` separates per-request API metering from native rows. | No provider API was called. Provider-specific windows, token meters, caching, retention, and comparative quality are not established by this harness. Use the current request adapter and report unknown fields as unknown, never as zero. |

### Shared safety boundary

The installed package manifests reported Codex 0.177.4 and OpenCode 2.5.1.
Static adapter evidence, not authenticated provider results:

- Codex: `assistant_codex_native.rs` uses read-only exec and one bridge,
  disables cross-thread memories and web search, and only resumes a bound UUID.
- Claude: `assistant_claude_native.rs` restricts tool access to the bridge;
  `assistant_claude.rs` disables project-wide auto memory. A chat cursor is
  not permission to consult every project session. Neither adapter injects
  slash commands to force native compaction.
- Gemini via Antigravity: `assistant_agy_native.rs` negotiates ACP load and
  stages MCP per turn. `assistant_agy.rs` uses a separate tool-free worker,
  empty server list and a fresh session and model selection per prompt.
  The Gemini CLI package is not evidence of an AGY capability.
- OpenCode: `assistant_opencode.rs` runs an isolated envelope and retains
  bounded local history on resume. A server listener is not required.
- Direct OpenAI, Anthropic, DeepSeek and compatible/local rows use their
  request adapters. Do not infer a shared transcript, native checkpoint or
  account permission from a model name. See [the routing matrix](../aether-providers.md).

Native cursors are context shortcuts, not access grants. The local design
requires chat/provider/model/profile/target/workspace/permission scope to
match, a fresh revocable ticket and bridge for a turn, and cold handoff when
scope changes. Historical tool records are inert; do not replay a tool call,
approval, permission, or secret from a transcript. Unsupported, failed, or
unverifiable native resume must fall back to Aether's reconstructed local
context without silently switching the selected model. See
`docs/portable-conversation.md` for the broader context and privacy rules.

## Reproducible offline measurement

From the repository root, run:

```text
node --test scripts/universal-conversation-bench.test.mjs
node scripts/universal-conversation-bench.mjs
```

The script launches only the checked-in `src-tauri/src/aether/pilots/codex.cjs`
fixture under Node. It never launches a provider, CLI, service, or account.
Cold samples create a child for each synthetic turn; reused samples send ten
turns through one fixture process. Both use the same literal task and fixture
response. It reports elapsed protocol time, UTF-8 input/output bytes, exact
literal-response fidelity, and the benchmark Node parent's RSS delta. That RSS
is not child RSS, idle RSS, or provider RSS. The fixture's token counters are
synthetic protocol values, not consumption estimates. No native provider
consumption metric exists for this benchmark.

### Observed fixture run

One run on 2026-12-13, Windows, Node v24.12.0, default 10 iterations per
cohort. Nearest-rank p50 / p95; p95 with ten observations is only the maximum
order statistic. This is one environment/run and is not a real-provider or
candidate before/after comparison.

| Cohort | n | Protocol elapsed ms p50 / p95 | Harness-parent RSS delta bytes p50 / p95 | Input / output bytes p50 | Literal fidelity | Token values |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| Cold process per turn | 10 | 59.446 / 62.772 | 81,920 / 1,429,504 | 24 / 2 | 10/10 exact | Fixture only: 100 input, 40 cached, 2 output per isolated turn |
| Reused fixture process | 10 | 0.337 / 0.534 | 0 / 32,768 | 24 / 2 | 10/10 exact | Fixture snapshots rise cumulatively (100-step input); not per-turn metering evidence |

The protocol response wait is not model latency. The fixture's warm turn is
already an in-process scripted reply; the cold cohort includes Node startup.
The faster reused fixture therefore says only that this test responder avoids
repeated process startup. It does not demonstrate an Aether candidate gain,
safe permission reuse, provider memory, context retention, pricing, token
savings, or equal response quality. The exact-string check observes only the
fixture's literal `ok` reply, not semantic conversation fidelity.

## Mission launch is not the chat window

The terminal's initial task is capped at 2,000 characters. With a handoff
it points to a Markdown file. The six sanitized brief sections have no
per-field clipping. Attaching the exact user request checks **128 KiB for
the entire file**, rejecting overflow rather than sending a partial request.
Machine-supplied file and diff evidence has separate limits. A handoff is
not an automatic transcript transfer. See `aether/edit/handoff.rs` and
`assistant/actions.rs` in `src-tauri/src`.

## Pending evidence

- Parent-owned Aether integration and persistence tests remain pending.
- Real-provider latency, consumption, RSS, fidelity, restart, context limits,
  and authority renewal require provider-specific authorization and are not
  performed by this offline work.
- Cross-provider and direct-API comparisons need matching prompts, model and
  settings metadata, observable per-turn usage, and a defined fidelity rubric;
  synthetic fixture data cannot fill those fields.
- No claim is made about model availability or support beyond the local
  adapters and documentation cited above.
