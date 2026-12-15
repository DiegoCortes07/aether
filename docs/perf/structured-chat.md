# Structured chat: provider handoffs

Validation on Windows, 2026-12-15 UTC. This is a functional check, not a
latency benchmark, an assurance of future model availability, or a claim
of identical behavior to Pi. See [the persistence policy](../portable-conversation.md).

## Repeat without an account

From `src-tauri`, with the locked dependencies already present:

```text
cargo test --locked --offline --lib -- persistent_chat universal_history native_session_ agent_journal context_overflow persistent_media auto_compaction automatic_compaction chat_branch fork_ clone_copies
```

The ordinary tests do not require any provider credentials. The switching
test walks all 42 ordered pairs of seven engines in 43 turns. It creates a
new engine and opens SQLite again on each step. It checks the current chat,
the exact last exchange in the request, that the new question is not also
in history and the exact count and content of newly stored rows. Responses
are scripted; this is not 42 external requests.

Separate tests cover the production HTTP encoders, loopback streams and
the local bridge for Anthropic, OpenAI and DeepSeek. They exercise paired
tool results, missing tools, image roles, input rejection and one smaller
request. A recognized input rejection after output, a local call or
cancellation does not replay the turn.

## What actually went over the network

The guarded, ignored `live_reopen_one_synthetic_turn` test starts a fresh
process for each message. Each step opens an isolated checkpoint of the
previous step's SQLite database. The test adapter rejects any non-fixture
line and passes only exact synthetic lines from the real prompt projection
to Aether's tool-free production CLI adapters. It accepts only the allowed
short answer, wrapping it as speech, never as a tool instruction. Aether's
system, project context, MCP bridge and local files are not part of that
payload. The test does not check a CLI's behavior with active project tools.

| CLI | Live turns | Observed result |
| --- | ---: | --- |
| Codex 0.177.4 | 9 | Set and corrected the label, read the latest value, reopened a fork, returned to its parent, isolated a new chat and checked undo after a restart. |
| Claude Code 2.1.347 | 2 | Retrieved the initial value and later the replacement from OpenCode. |
| Antigravity 1.5.30 | 2 | Retrieved the first correction, then the original value from a fork created before either correction. |
| OpenCode 2.5.1, Go GLM 5.3 Flash | 2 | Retrieved the corrected value and supplied the next update. |

All 15 turns returned the expected answer and stored exactly one user row
and one reply. The recall prompt contained no answer. A new chat returned
`MISSING`. Undo was exercised on a separate checkpoint directly after
the last correction, not by rewriting the other test histories.

A separate `live_codex_resumes_its_own_cursor_and_receives_only_missing_turns`
probe added **three live Codex turns**. The production Aether native chat
binding and Codex event decoder saw one new thread and two returns to that
same UUID. On the first return no history lines were sent; the model still
recovered the value. After an intervening scripted OpenCode exchange, the
second return got just the two missing lines and recovered the correction.
The test-only launcher used read-only `codex exec` with tool features off.
Only the local harness listed the bridge catalog; the CLI received neither
the catalog nor a bridge token. No tool ran on behalf of a live model.

There were no live direct-API requests or live DeepSeek tests. Those wires have
local evidence only. CLI-managed usage and retention are independent of
the local transcript. Reported input includes provider framing and may
include cached tokens; it is not a billing measure. These probes are opt-in
and require separate authorization before another live run.
