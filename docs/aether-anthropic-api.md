# Direct Anthropic Messages (optional)

`anthropic-api` is an opt-in Messages API engine billed to your Anthropic API key, not to your Claude Code session. Save your key in Windows Credential Manager with `/key anthropic` (or set `ANTHROPIC_API_KEY` in the process environment as fallback), then select it with `/provider anthropic-api`. Default model is `claude-sonnet-5-5` (default effort `high`); change model or effort live with `/model` and `/effort`. See [provider selection and privacy](aether-providers.md#direct-apis-opt-in).

The transport is stateless. The terminal automatically saves redacted chat
text locally and uses it when you reopen the chat or switch to another model.
See [persistent chats](portable-conversation.md#persistent-chats) for limits.

## Request and cache boundary

- Each call makes one streaming POST to `https://api.anthropic.com/v1/messages`, with redirects disabled. The [Messages API](https://platform.claude.com/docs/en/api/messages/create) takes `x-api-key` and `anthropic-version: 2023-06-01`.
- **Native tools:** when Aether can project completed exchanges as Messages, it marks the last historical assistant text block for [ephemeral caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching). The current snapshot follows this boundary. Earlier answers retain the same block shape without accumulating markers. With the last tool definition, system prompt and latest user content block in a tool loop, this uses at most four breakpoints.
- **JSON envelope:** only an exact match of the configured, nonempty trusted RULES prefix puts that prefix in an ephemeral-cache system block. The remaining bytes become one user message unchanged. Other prompts go entirely in the user message; XML delimiters and history text never select system content.
- This is an immutable cacheable prefix plus stateless dynamic snapshot assembly. Append construction never edits input history bytes. Cache hits are not guaranteed across requests, especially when history is pruned or changes. This is not persistent session reuse. The transport does not retain prompts or responses between calls or persist any prompts, responses, or keys.

## Completion and accounting

For the native Aether tool loop, Anthropic API and DeepSeek get one short, cancellation-aware retry for a transport failure or silently cut stream, only before any text from that request was shown. It reuses the same request body and original deadline; completed tool calls and their results are not replayed. HTTP errors, explicit generation limits, invalid replies, cancellation, and partial visible text are not retried. An exhausted connection reports a fixed provider-specific message without transport data.

The JSON envelope request lists no native tools. `say`/`calls` are still enforced by the existing prompt and caller. Streaming text is a preview, not an accepted reply: the transport requires a complete text response, `end_turn`, one `message_stop`, and the end of the HTTP response body. Blank lines and SSE comments may follow `message_stop`, but another data event invalidates the reply. The same byte budget and deadline apply through the end of the body. A native tool attempt or an incomplete stream discards the reply and its usage. Errors expose neither response bodies nor transport diagnostics.

Claude 5.x models think before they answer, so the stream opens with `thinking` (or `redacted_thinking`) blocks. The transport reads past any block that is not text: it is never shown, kept, or sent back, and its tokens are still counted as output. A reply with no text block is still rejected. `max_tokens` is 32000, because thinking counts against it.

In Aether's native tool loop, Claude can [end a turn without visible text](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons#empty-responses-with-end-turn) after a tool result. Aether uses the answer already written alongside a presentation tool if available. Otherwise it asks once for a final answer in a new user message, keeping the tool results and omitting the empty reply. This extra request counts toward usage and shares the original deadline. It disables tools (`tool_choice: none`), and Aether also rejects any attempted call locally.

If the continuation is blank, Aether suggests asking for a summary before repeating an action. An empty first reply prompts the user to rephrase. Neither case starts another request. A silently cut native request may be retried once before visible text; malformed replies are not continued.

A refused request is reported with a fixed sentence chosen from the HTTP status: no balance (402, or a 400 whose error names the credit balance), rejected request (other 400), rejected key (401, 403), unknown model (404), rate limit (429), provider unavailable (5xx). The error body is read only to tell the two 400 cases apart. Cancellation rejects the turn and abandons its private channel; it cannot immediately interrupt a blocked socket, which is bounded by the request timeout.

[Anthropic's message type](https://github.com/anthropics/anthropic-sdk-python/blob/main/src/anthropic/types/message.py) defines total input as `input_tokens + cache_creation_input_tokens + cache_read_input_tokens`. Total input is unknown unless all three are known; cache misses are uncached input plus cache writes when both are known. [Anthropic's stream accumulator](https://github.com/anthropics/anthropic-sdk-python/blob/main/src/anthropic/lib/streaming/_messages.py) treats `message_delta` usage as cumulative: non-null fields replace earlier values, not add to them. Missing or null fields leave earlier counts unchanged; a field never reported as a number stays unknown. An explicit zero replaces the prior count. The reply carries usage and elapsed time; the transport does not write a spend row.

On Windows, verify from the repository root with `node scripts/verify.mjs full -- --lib assistant_anthropic_api`. Fixtures use loopback and synthetic credentials, never the live API.
