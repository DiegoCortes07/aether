# Measure the request DeepSeek actually receives

The desktop spend snapshot now includes diagnostics for the latest accepted direct DeepSeek request in the selected time window. They measure the exact JSON body and full HTTP response time without changing the request, the spend calculation, or the UI.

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

For any future display, label the sample **Last accepted request** and the timer **Full response time**. Render `null` or an absent field as `—` (unavailable) and preserve a reported `0` as `0`. Do not apply the cumulative accounting fallbacks to the sample or infer cache writes or TTFT. The desktop card still reads `calls` and `estUsd` (`ui/app.js:1396–1427`); TUI `/cost` still uses the original per-model totals (`src-tauri/src/tui/commands/conversation.rs:88–105`). Neither display is changed here.

The sample rides the same capped, in-memory 4,000-row spend log. Only accepted responses enter it. For historical compatibility, an accepted response without usage counts as a call but contributes zero to the missing totals; rejected, oversized, or malformed responses do not update spend. No prompt text, response text, or credentials are stored in the diagnostics.

## Streaming in chat

Aether chat requests `stream: true` and `stream_options.include_usage`. The client reads SSE events incrementally and forwards only `delta.content` to the existing `SayStreamExtractor`. JSON framing, reasoning and tool arguments do not go directly to the UI. Safe text can arrive before the answer is complete; only a `stop` followed by `[DONE]` completes the provider call. Errors, native tool attempts and cancellations do not become accepted provider responses. The final assembled answer still goes through Aether's normal JSON parsing, DSML retry and history handling. A provisional prefix already displayed before a later failure is not a completed answer. Legacy buffered `Provider::run` and public request helpers remain non-streaming.

## Cache controls by transport

- **Direct DeepSeek:** The [current context-caching guide](https://api-docs.deepseek.com/guides/kv_cache) describes automatic, best-effort caching, persistence in whole prefix units, and common-prefix detection. The [historical launch note](https://api-docs.deepseek.com/news/news0802) discusses 64-token blocks; do not treat that as a universal current minimum or target a guessed 1,024-token breakpoint. The direct request has no explicit breakpoint or Anthropic `cache_control`, and does not pad the prompt. Reported hit tokens tell us what the provider actually reused.
- **Anthropic / OpenAI:** These Aether adapters launch the Claude and Codex CLIs (`src-tauri/src/assistant_claude.rs:135`, `src-tauri/src/assistant_codex.rs:135`). Aether does not own the upstream API request or have a breakpoint surface on those paths. This does not establish whether the CLIs cache internally.

## Review and reproduce locally

1. Follow `src-tauri/src/assistant_deepseek.rs:289–318`: serialize once, count that exact string, measure the completed HTTP operation, and record only after parsing succeeds.
2. Follow `src-tauri/src/lib.rs:279–280` into `src-tauri/src/assistant_deepseek.rs:111–124`: the wrapper retains the five legacy fields and adds `lastRequest` to the desktop response only.
3. From `src-tauri`, run `cargo test --locked --lib assistant_deepseek::` and `cargo test --locked --lib deepseek_usage::`. A loopback fixture compares repeat transmissions to the frozen pre-change JSON body (including non-ASCII text and escaped characters), then compares their byte length to the snapshot. Other fixtures distinguish omitted usage from zero and verify rejected responses retain the previous snapshot. The live smoke is ignored; these tests do not establish live cache hit rates, representative production token counts, or a latency improvement.
