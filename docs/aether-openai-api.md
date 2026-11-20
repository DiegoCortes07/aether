# Direct OpenAI transport (T6)

`openai-api` is an opt-in Chat Completions engine billed to your OpenAI API key, not to your Codex session. Save your key in Windows Credential Manager with `/key openai` or in the desktop settings drawer (or set `OPENAI_API_KEY` in the process environment as fallback), then select `openai-api` in the desktop or with `/provider openai-api`. Default model is `gpt-6.1-sol`; change model or effort live with `/model` and `/effort`. See [provider selection and privacy](aether-providers.md#direct-apis-opt-in).

## Request and reply

- Each turn makes one streaming POST to `https://api.openai.com/v1/chat/completions`. Redirects are disabled; there is no release URL override. The caller supplies a `KeySource`; the provider does not discover or persist keys, prompts, or replies.
- The user message carries the original prompt exactly. No native tools, forced JSON mode, or reasoning override are sent. The caller still validates the `say`/`calls` protocol and applies the existing guards and DSML containment.
- Both provider methods require `finish_reason: "stop"`, nonblank text, and exactly one `[DONE]`. They validate through the end of the HTTP response body and reject any later SSE data. Live deltas are provisional: incomplete, filtered, malformed, or native-tool responses are not accepted.
- Cancellation stops delivery to the caller. An abandoned worker checks before sending and between reads, but cannot interrupt socket I/O already in progress.

## Usage

| OpenAI stream field | Unified count |
| --- | --- |
| `prompt_tokens` | Input, already including cached tokens |
| `prompt_tokens_details.cached_tokens` | Cache read |
| `completion_tokens` | Output |
| No cache-write field | Unknown |

`stream_options.include_usage` asks OpenAI for a usage-only chunk (`choices: []`) before `[DONE]`. Ordinary chunks can have `usage: null`, and an interrupted stream may not report usage. Non-null snapshots replace previous snapshots; they are not added. Unknown counts remain unknown, reported zero remains zero, and cache miss is derived only when input minus cache read is valid. The existing metering wrapper owns recording.

## Verify locally

From `src-tauri`, run `cargo test --locked --lib assistant_openai_api`. The tests use loopback HTTP and synthetic inputs only; they do not require a real key or model.

OpenAI reference: [Create chat completion](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) · [Streaming events](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events).
