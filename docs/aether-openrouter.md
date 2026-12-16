# AETHER OpenRouter engine (`openrouter`)

`openrouter` answers AETHER's turns through [OpenRouter](https://openrouter.ai), a hosted API that speaks the OpenAI Chat
Completions format and routes to many models. It is the first row of the generic OpenAI-compatible provider
(`src-tauri/src/assistant_compat.rs`); see "Adding another compatible API" in [aether-providers.md](aether-providers.md).

## Set up

1. Save your key with `/key openrouter` (hidden field, Windows Credential Manager account `openrouter-api-key`), or set
   `OPENROUTER_API_KEY` in AETHER's environment as a fallback. The key is sent only to the endpoint below, never logged.
2. `/provider openrouter`.
3. `/model <provider/model>`: free text, kept as typed. Example (unverified, check OpenRouter's model list): `openai/gpt-oss-20b:free`.
   `AETHER_OPENROUTER_MODEL` sets the model used when none is saved.

## Rules

- **Endpoint:** `https://openrouter.ai/api/v1/chat/completions`, fixed in the row. Redirects are not followed.
- **Request:** `model`, `messages`, `stream: true` and `stream_options.include_usage`; no `max_completion_tokens`, no reasoning
  fields, and no `HTTP-Referer` / `X-OpenRouter-Title` attribution headers. Tools go through the same MCP bridge as the other engines.
- **Billing:** goes to your OpenRouter account. AETHER shows **no spend estimate** for it yet: OpenRouter reports `usage.cost` in
  the stream, which AETHER parses past but does not use yet.
- **Only if you choose it:** it never enters `auto`.
- **Fallback:** like the other keyed APIs (`anthropic-api`, `openai-api`): with the fallback on, a failing turn may hop to ready
  DeepSeek or AGY and the hop is reported; with it off, the turn goes only to OpenRouter.
- **Chat history:** named chats save redacted text locally and support `/compact`. Switching engines can share this history with the next provider.
- **Errors** are fixed Spanish sentences naming OpenRouter (no key → «Sin API key de OpenRouter. Usa /key openrouter o /setup.»,
  401/403 key rejected, 402 no credit, 429 too many requests, 404 unknown model); the server's own words are never shown.

Source: https://openrouter.ai/docs/api-reference/chat-completion

## Live check (costs money, never run by default)

`cargo test --lib -- --ignored openrouter_answers_a_synthetic_prompt` with `OPENROUTER_API_KEY` and `AETHER_OPENROUTER_MODEL` set
(a `:free` model); without them it prints a skip message.
