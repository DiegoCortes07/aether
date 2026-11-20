# Measure the request DeepSeek actually receives

Use `aether.lastRequest` for one DeepSeek request, or `providers` for usage totals across successful provider calls. Both respect the selected time window. Neither changes legacy spend or pricing.

## Read the snapshot

`get_deepseek_usage({ sinceMs })` still returns the Gentle Shell session totals and a separate `aether` object. Its existing `calls`, `input`, `output`, `cacheHit`, and `estUsd` remain cumulative within the window. The new `aether.lastRequest` is one sample, not an aggregate; it is `null` if the window has no measured accepted request.

| Field under `aether.lastRequest` | Meaning |
| --- | --- |
| `requestBodyBytes` | Bytes of the serialized JSON string passed to HTTP, including JSON escapes and the request envelope. Excludes headers and TLS. |
| `promptBytes` | UTF-8 bytes of the prompt before JSON serialization. Neither byte count is a tokenizer measurement. |
| `elapsedMs` | Client-observed milliseconds for the request through completion on the HTTP worker, including connection, reading and decoding. SSE completes at `[DONE]`, not when the socket closes. Excludes prompt serialization. Not TTFT. |
| `ttftMs` | `null`: the API does not provide a first-token timestamp. For client-observed first content and first readable event, use `aether_latency`. |
| `usage.inputTokens`, `usage.outputTokens` | DeepSeek's `prompt_tokens` and `completion_tokens`, if reported. |
| `usage.cacheReadTokens`, `usage.cacheMissTokens` | DeepSeek's `prompt_cache_hit_tokens` and `prompt_cache_miss_tokens`, if reported. |
| `usage.cacheCreationTokens` | `null`: a cache miss is not a cache write count. |

Label this sample **Last successful provider request** and its timer **Full response time**. A `null` or absent field is unavailable; a reported `0` is zero. Do not apply legacy billing fallbacks to the sample or infer cache writes or TTFT. Provider success precedes AETHER's JSON/DSML validation.

## Read the provider totals

The additive `providers` array groups this process's successful calls at or after `sinceMs` by provider and configured model, including DeepSeek. `elapsedMs` here is the **sum** of measured times, not the latest response time. Each of the six usage fields has a contributing-call count in `coverage`:

| Coverage and value | Meaning |
| --- | --- |
| Coverage equals `calls`, numeric value | All calls contributed, including any reported zeroes. |
| Positive coverage below `calls`, numeric value | Partial total; missing calls contribute nothing. |
| Zero coverage, `null` | No data for the field. |
| Positive coverage, `null` | The sum overflowed; no numeric total is shown. |

`cacheHitCalls` counts valid input/read pairs. `/cost` divides only those paired token totals, shows the pair coverage, and lists DeepSeek's peak-rate monetary estimate separately. The legacy `aether` fields still use their original billing fallbacks; legacy-only spend entries do not create provider rows. Each log is capped at 4,000 rows in memory. Diagnostics and usage contain no prompts, answers, or credentials.

## Streaming in chat

Aether chat requests `stream: true` and `stream_options.include_usage`. The client reads SSE events incrementally and forwards only `delta.content` to the existing `SayStreamExtractor`. JSON framing, reasoning and tool arguments do not go directly to the UI. Safe text can arrive before the answer is complete; only a `stop` followed by `[DONE]` completes the provider call. Errors, native tool attempts and cancellations do not become accepted provider responses. The final assembled answer still goes through Aether's normal JSON parsing, DSML retry and history handling. A provisional prefix already displayed before a later failure is not a completed answer. Legacy buffered `Provider::run` and public request helpers remain non-streaming.

## Cache controls by transport

- **Direct DeepSeek:** The [current context-caching guide](https://api-docs.deepseek.com/guides/kv_cache) describes automatic, best-effort caching, persistence in whole prefix units, and common-prefix detection. The [historical launch note](https://api-docs.deepseek.com/news/news0802) discusses 64-token blocks; do not treat that as a universal current minimum or target a guessed 1,024-token breakpoint. The direct request has no explicit breakpoint or Anthropic `cache_control`, and does not pad the prompt. Reported hit tokens tell us what the provider actually reused.
- **Anthropic / OpenAI:** These Aether adapters launch the Claude and Codex CLIs (`src-tauri/src/assistant_claude.rs:135`, `src-tauri/src/assistant_codex.rs:135`). Aether does not own the upstream API request or have a breakpoint surface on those paths. This does not establish whether the CLIs cache internally.

## Review and reproduce locally

1. In `assistant_deepseek.rs`, follow `complete`: it counts the exact serialized request, measures the HTTP operation, and records spend and unified usage at the same timestamp after provider success.
2. In `lib.rs`, follow `get_deepseek_usage`: it reads the legacy fields, the latest sample, and the additive provider totals with the same time cut.
3. From `src-tauri`, run `cargo test --locked --lib assistant_deepseek::` and `cargo test --locked --lib deepseek_usage::`. A loopback fixture compares repeat transmissions to the frozen pre-change JSON body (including non-ASCII text and escaped characters), then compares their byte length to the snapshot. Other fixtures distinguish omitted usage from zero and verify rejected responses retain the previous snapshot. The live smoke is ignored; these tests do not establish live cache hit rates, representative production token counts, or a latency improvement.
