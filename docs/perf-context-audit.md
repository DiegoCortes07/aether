# Aether chat: context, cache eligibility and latency audit

Follow-up from merged main: [backend chat latency observations](perf-chat-latency.md).

Aether already bounded history and most tool output. Its static instructions were
already deterministic. This change strengthens the **final prompt boundary**,
places retained history before volatile world state, and exposes truthful
DeepSeek request diagnostics. It does not claim a measured provider cache hit or
TTFT improvement. The oversized-builder fixture shrinks 32.8%; the first-turn
fixture does not shrink.

Worktree: `C:/Users/diego/aether-perf`; branch: `perf/context-cache-optimization`;
baseline: `b3b3fde`. References and measurements below describe audit commit
`0ef8379`, not later `main` changes, unless marked **baseline**. The original
worktree's uncommitted changes were excluded.

## 1. What is actually sent

### Active call chain

| Stage | Source | Payload and limits |
|---|---|---|
| Admit chat | `src-tauri/src/aether.rs:629–641` | Read up to 12 recent stored entries before storing the current user; current request capped at 2,000 characters |
| Stored history | `src-tauri/src/persistence.rs:43–45` | Storage retention of 500 entries is not the prompt window; entries are messages, not user/assistant pairs |
| Assemble a turn | `src-tauri/src/aether.rs:753–789` | One world snapshot, then up to 10 model/tool steps; at most three calls per step |
| Assemble each prompt | `src-tauri/src/aether.rs:397–408` | Constant marker/rules, retained history, world, tool results, current user, optional last-step instruction |
| Routing | `src-tauri/src/assistant/engine.rs:278–345` | Selected provider and optional fallback; DeepSeek input limit 256 KiB, default 64 KiB (`assistant.rs:56–58`, `assistant/engine.rs:17`) |
| AGY ACP | `src-tauri/src/assistant_agy.rs:180–185,254–284,305–308` | Warm process; new isolated session per inference; `session/new`, `session/set_model`, `session/prompt`, close session |
| DeepSeek HTTP | `src-tauri/src/assistant_deepseek.rs:172–184,287–318` | Compact JSON with one user message containing the entire prompt; no native `tools` array |
| Claude / OpenAI | `src-tauri/src/observer/backend.rs:44–49` | Claude and Codex CLI adapters, not direct Anthropic Messages or OpenAI Responses clients |
| Separate assistant | `src-tauri/src/assistant.rs:863` | Separate project-assistant prompt, not rewritten by the Aether builder change |

Baseline order (`b3b3fde:src-tauri/src/aether.rs:395–406`):

```text
INFERENCE_MARKER + RULES
<world>...</world>
<history>...</history>
<tool_results>...</tool_results>
User: current request
[final-step instruction]
[plan-mode rules, when enabled]
```

Updated order moves only history ahead of world. `RULES` remains byte-identical
(`aether.rs:234`, regression at `aether/tests.rs:3285–3291`). The tool catalog and
JSON action protocol are textual instructions inside those rules, **not** an
unordered runtime map of native function definitions. There is no provider-level
system message in the direct DeepSeek envelope:

```json
{
  "model": "deepseek-flash",
  "messages": [{"role": "user", "content": "<complete Aether prompt>"}],
  "stream": false,
  "thinking": {"type": "disabled"},
  "max_tokens": 4096,
  "response_format": {"type": "json_object"}
}
```

JSON mode is conditional on the prompt containing `json`; Aether rules do.
Configured reasoning effort changes `thinking`, adds `reasoning_effort`, and
removes `max_tokens` (`assistant_deepseek.rs:165–184`). These settings are not
changed here and must match when interpreting cache measurements.

AGY receives JSON-RPC `session/prompt` parameters
`{"sessionId":"...","prompt":[{"type":"text","text":"<complete prompt>"}]}`.
RPC IDs/session IDs vary in the transport envelope, but they are **not proven to
be upstream model tokens**. The upstream system prompt, tokenizer and tools
behind ACP/CLI cannot be audited from Aether's text boundary alone.

### World, logs and files: not an unrestricted dump

- `aether/world.rs:14,50,226–291`: up to 9,000 characters of timestamp, settings,
  roots, programs, quota, session tree, terminals, alerts, six audit entries and
  three project memories. The session tree has its own 5,000-character budget.
- `aether/snapshot.rs:8–12,58–112`: background host/program/link/digest snapshot
  refreshed every two seconds. `aether.rs:760–762` captures world once per user
  turn, not once per tool step. It may become stale during a long tool loop.
- `aether/project_state.rs:8–12,84–154,249`: background observations of at most
  16 candidate projects; uniquely request-selected project facts, with a
  10-second freshness policy. No automatic ingestion of every project file.
- `aether/context.rs:56–128`: selected-session/project evidence includes recent
  event excerpts, objective, timestamps and derived history. It drops rows to
  target 16,000 encoded bytes; the one-live-row fallback is not an unconditional
  hard 16,000-byte guarantee. Derived file claims are filtered before inclusion.
- Raw terminal/tool output can appear as evidence, but many tool families already
  budget or paginate it (`aether/memory.rs:157`, `aether/git_tools.rs:312–326`,
  `aether/projects.rs:45`). File contents enter through requested tools, not a
  blanket repository upload. A metadata/project card is not a code read.

Thus: **no full unpruned conversation replay and no unconditional massive log
injection** were found on this path. The public builder itself previously trusted
callers to apply history/result bounds; that gap is now closed.

## 2. Cache eligibility and actual bottlenecks

| Finding | Consequence / decision |
|---|---|
| Large constant rules already precede dynamic content | Static cache eligibility already existed; do not attribute all potential savings to this change or pad the prompt |
| Timestamps, selected session, freshness and state enter world | Baseline reuse stopped at the first changed world byte; history-first can extend reuse when history is unchanged or append-only |
| Sliding window removes oldest entries | Prefix reuse after the rules can still reset; history-first is not a universal hit-rate improvement |
| World plus rules/history crowds the 64 KiB default | Less room for results; the engine may reject an oversized base prompt even with no tools. Scope/permission observations are not blindly clipped |
| AGY isolates each inference session but reuses its process | Session/model/close protocol round trips remain; fresh session does not prove absence of upstream caching |
| DeepSeek uses `stream:false` | No first-token event exists locally; total completion time is not TTFT |
| AGY streams JSON through `SayStreamExtractor` | First model chunk is not first visible text; `aether/protocol.rs:45–108` waits for parsable `say` text |
| Up to ten sequential inference steps and optional fallback | End-to-end latency includes more than prefill; output generation, tools, queue/network time and retries must be measured separately |

### Provider-specific controls

- **DeepSeek:** [current caching guide](https://api-docs.deepseek.com/guides/kv_cache)
  says automatic, best-effort cache using persisted complete prefix units. A+B,
  then A+C can require detection/persistence of A before A+D reuses it. The
  [historical launch note](https://api-docs.deepseek.com/news/news0802/) described
  64-token blocks; neither that nor 1,024 is a universal current hit threshold.
  There is no applicable explicit breakpoint option to add to this request.
- **Anthropic:** [`cache_control`](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
  is a JSON request/content property, not a generic HTTP header. Model/platform
  minimums vary. A future direct adapter could put breakpoints after stable tools
  and system/project blocks; this CLI adapter cannot implement that HTTP contract.
- **OpenAI:** [current caching guide](https://developers.openai.com/api/docs/guides/prompt-caching)
  makes thresholds, retention, usage and explicit controls model/API-dependent.
  The Codex CLI does not expose an Aether-owned request to annotate. Do not send
  DeepSeek or Anthropic options through a guessed OpenAI payload.

Exact application bytes are testable; actual prefix token reuse also depends on
model/settings, provider serialization, cache routing/persistence and expiry.
**100% byte stability of the static block is guaranteed locally, not a 100% hit
rate or a provider-independent latency reduction.**

## 3. Implemented context architecture

1. **Static:** unchanged marker + master instructions + fixed textual tool
   definitions. No dates, session IDs, random map order or user state added here.
2. **Reusable history:** newest 12 entries in chronological order, prior user
   text 2,000 characters, other entries 800, sanitized role labels 32. The live
   caller already selected 12; the public builder now enforces it too.
3. **Dynamic:** intact scoped world, then bounded tool evidence, current user
   and final-step/plan instructions. Permission/scope state is not promoted to
   supposedly stable project context.

The proposed semi-dynamic project layer must be extracted from typed roots and
stable user rules **before** world rendering, invalidated when they change. The
current world also contains request-selected evidence and freshness, so parsing
its rendered text to label it cacheable would be unsafe. That structural split
is documented, not falsely claimed as implemented.

`aether/context.rs:7–25` normalizes controls, escapes delimiters, then clips safely at UTF-8 boundaries:
**12,000 bytes per live envelope; 36,000 bytes for the public result block**.
Old complete envelopes are dropped first to meet aggregate/engine budgets
(`aether.rs:770–784,831–834`). For oversized free text, retain roughly 1/4 head
and 3/4 tail with `[tool output truncated: middle omitted]`; preserve LF/tab,
remove other controls. This is explicitly lossy clipping, not semantic summarization.

Persisted history and action guards are unchanged. Existing `/compact` remains
available (`aether/conversation.rs:165–205,227–245`); automatic summarization would
add cost, latency and potential loss of decisions, so it is not silently enabled.

## 4. Reproducible measurements, costs and latency model

Run `cd src-tauri && cargo run --locked --example context_payload`.
[Fixture details and baseline reproduction](perf-context-payload.md) use the real
public builder and real pure DeepSeek envelope serializer. No app/session,
credentials or provider calls are initialized.

| Synthetic request | Prompt bytes before → after | JSON bytes before → after | Estimated prompt tokens, chars/4 |
|---|---:|---:|---:|
| Turn 1 initial | 27,866 → 27,866 | 28,809 → 28,809 | 6,941.25 → 6,941.25 |
| Turn 10 initial | 28,987 → 28,606 | 29,948 → 29,561 | 7,217.00 → 7,123.25 |
| Turn 10 oversized tool follow-up | 96,264 → 64,605 | 98,827 → 66,419 | 23,635.25 → 15,908.50 |

**These are synthetic builder probes, not production averages.** The fixture
passes 18 previous entries and a 67 KB raw log; the real loop already requested
12 entries and budgeted tool results. Thus the initial-turn-10 reduction mainly
measures defense in depth for over-budget callers, not a demonstrated saving in
the normal live path. The oversized baseline is not a captured production call.
Actual model tokenization, message overhead and AGY/CLI internal payloads are not
measured by chars/4. No representative production “typical turn” is established.

Common prompt-prefix bytes were 27,664 → 27,655 for turn1/turn10 and
28,940 → 28,559 for initial/tool-follow-up. Those pairs did **not** gain prefix
bytes; reduction of earlier content also shifts the boundary. A separate test
checks extension across changing world with retained/append-only history.

### Explicitly hypothetical input cost and TTFT sensitivity

Use the app's existing `deepseek-flash` rate table as an **illustrative assumption**
(`assistant_deepseek.rs:76–80`): $0.30/M cold input and $0.006/M cached input,
not a newly verified provider quote. Output cost is excluded, since generated
output was not measured. Let T be the chars/4 proxy and H actual cache reads:
`input_USD = ((T-H)*0.30 + H*0.006)/1,000,000`.

For a sensitivity calculation only, assume fixed overhead L=0.2 seconds, cold
prefill R=10,000 tokens/second, no cached tokens, and identical output behavior:
`TTFT_model = L + T/R`. **Neither L nor R was measured on these providers.**

| Fixture | Cold input USD before → after | Hypothetical TTFT seconds before → after |
|---|---:|---:|
| Turn 1 | 0.002082 → 0.002082 | 0.894 → 0.894 |
| Turn 10 initial | 0.002165 → 0.002137 | 0.922 → 0.912 |
| Oversized follow-up | 0.007091 → 0.004773 | 2.564 → 1.791 |

Warm cost can use measured H in that formula, but no H was observed here. Cache
construction/write pricing is provider-specific and not inferred from a miss.
The original debug fixture run's local assembly/serialization average was
8.748 → 7.601 ms over 32 batches; a later optimized rerun was 7.760 ms. A fresh
exported-tree comparison instead measured **8.737 → 8.794 ms**, so no local CPU
speedup is established either. These noisy CPU timings are **not network latency,
inference time or TTFT**.

## 5. Token telemetry and how to display it

DeepSeek already recorded cumulative input/output/cache-hit cost in memory and
exposed desktop totals plus TUI `/cost`. New `aether.lastRequest` in
`get_deepseek_usage` adds exact transmitted body bytes, prompt UTF-8 bytes,
full-response duration and optional API-reported usage
(`assistant_deepseek.rs:35–70,111–124,190–215,287–318`, `lib.rs:279–280`).
[Field contract and display proposal](perf-deepseek-diagnostics.md):

- Label the sample **Last accepted request**, the timer **Full response time**.
- Display absent/null as `—`, a reported zero as `0`. TTFT and cache creation are
  null because this transport does not observe them. A cache miss is not a write.
- Keep cumulative totals separate from the latest sample; no prompt/response
  bodies or credentials are stored. Bounded 4,000-row in-memory retention remains.
- Existing five JSON fields and TUI accounting are preserved; no UI redesign.
- Future AGY streaming instrumentation should record request-start → first text
  chunk and request-start → first emitted `say` separately, with engine/model,
  fallback and tool-step labels. Instrument before attempting ACP session reuse.
- Future direct Anthropic input totals must sum ordinary input + cache creation
  + cache read. OpenAI mappings depend on Responses versus Chat Completions.
  Unknown API usage must remain unknown, never synthesized from byte estimates.

## 6. Verification and review boundaries

- Context RED: four new failures, then GREEN 30 passed / 1 ignored and nine
  existing prompt preservation tests passed. One fixture placement was corrected.
- DeepSeek RED: three diagnostics failures; report RED: one missing-field failure.
  GREEN: 31 passed / 1 ignored, plus 8 report tests passed. One compile correction
  supplied wrapper traits already required by the report.
- Loopback tests freeze and compare exact unchanged wire bytes, verify optional
  usage, and ensure rejected/malformed replies leave diagnostics/counters intact.
- Base library suite: **3,799 passed / 52 failed / 15 ignored**. Exact baseline
  failure names: [perf-context-baseline.json](perf-context-baseline.json).
- Final post-correction library suite: **3,810 passed / 50 failed / 15 ignored**;
  all 50 failing names are in the 52-failure baseline. No new failing names in
  this final run. Both lists are recorded in `perf-context-baseline.json`.
  An earlier integration run had 53 failures, including intermittent untouched
  Engram/observer tests; Engram also reproduced Windows socket 10035 alone.
  Those passed in the final run, so the suite is demonstrably variable.
  **The 50 baseline failures still prevent a green full-suite claim.**
- Initial UI suite: 754 passed / 1 failed / 12 skipped; its required Rust-produced
  `.tmp/native-activity/events.json` was absent. After `cargo test --locked --test
  native_activity` (3 passed), `npm test` passes: **755 passed / 12 skipped**.
  No hand-authored replacement fixture or weakened assertion was used.
- Offline example and fresh exported baseline/current comparison: passed; exact
  sizes reproduced. The public assistant parsing/request-configuration and legacy
  spend (`since`/`by_model`, including row cap) probes have identical stdout,
  stderr and exit codes. Scratch probes are not committed history-dependent tests.
- Independent source review found one S4 blocker: stripping controls after
  escaping can reconstruct a closing tool delimiter. The new regression observed
  RED (two closing tags instead of one); normalization now precedes escaping.
  Post-correction GREEN: **6 context tests passed**, DeepSeek **31 passed /
  1 ignored**, report **8 passed**; example sizes unchanged. The independent
  blocker-only source recheck resolved S4 without another runtime setup attempt.
  Citation advisories have been applied.
- Independent runtime verification is **unavailable**: zero tests executed.
  Initial GNU `link.exe` mismatch, then missing MSVC `stddef.h` after the single
  setup correction; no further setup retry is authorized. Parent tests are
  separate evidence, not a substitute claim that the independent probes passed.
- Live providers, actual cache hit rate, billable cost and TTFT: not run/measured.

Review in units: (1) prompt bounds/order + tests + fixture, (2) additive DeepSeek
report + tests, (3) audit/evidence. Risk: item 3 — shared provider parsing/accounting
and desktop report; existing consumers need compatibility proof. No dependencies,
permissions, stored data, API request parameters or remote publishing are changed.

Next measurement: with explicit approval for real provider calls, sample the
same model/settings, cold versus warmed prefixes, ordinary and large-tool turns,
and report token-weighted hit rate plus p50/p95 first-chunk/first-visible/completion
latency. Do not use the hypothetical table as a performance acceptance result.
