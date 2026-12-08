# AETHER local engine (`local`)

`local` answers AETHER's turns through any OpenAI-compatible Chat Completions server running on your own machine: Ollama by
default, also LM Studio or llama.cpp's server. Nothing leaves the computer, there is no key and nothing is billed.

## Set up with Ollama

```
ollama pull qwen3:4b
```

Then, inside the TUI: `/provider local` and `/model qwen3:4b` (or set `AETHER_LOCAL_MODEL=qwen3:4b` before starting AETHER).
The choice applies from the next turn.

| Variable | Meaning | Default |
| --- | --- | --- |
| `AETHER_LOCAL_URL` | Base URL of the server | `http://127.0.0.1:11434/v1` (Ollama) |
| `AETHER_LOCAL_MODEL` | Model used when none is saved with `/model` | none |

## Rules

- **Loopback only.** The URL must be `http`, with host `127.0.0.1`, `[::1]` or `localhost` (mapped to `127.0.0.1` without a DNS
  lookup), an optional port, no user info, query or fragment. Anything else leaves the engine "not ready" with a fixed reason and
  no request is ever sent.
- **No key.** No `Authorization` header is sent and there is no `/key local`. A server that asks for a key fails the turn with a fixed sentence.
- **Only if you choose it.** `local` is selected with `/provider local`; it never enters `auto` and is never a fallback target.
  A failing `local` turn does **not** fall back to DeepSeek or AGY even when the fallback is on: a prompt meant to stay on your
  machine is never sent to a cloud.
- **No transcripts.** Like the direct APIs, a `local` turn adds no transcript rows and `/compact` is refused.
- **No spend.** It costs nothing: no `api_spend` row and no «sin precio». Call counts and token counts still go to the usage log.
- **Model: free text.** `/model <name>` accepts any name the server knows (`qwen3:4b`, `llama3.2:3b`...), saved per engine. The
  picker never queries the server; with no model set it says how to set one. A missing model fails the turn with
  «Configura el modelo local con /model <nombre> o AETHER_LOCAL_MODEL.»
- **Tools.** Native tools run over the same MCP bridge as the other API engines; every call still goes through `Aether::dispatch_call`.
- **Thinking models.** No reasoning-effort field is sent (there is no `/effort` for `local`): some models then print their chain
  of thought inside the answer. A separate `reasoning` stream from the server is ignored, never shown.
- **Context window.** The request sets no token limit, so the server's default applies. Ollama's default is `n_ctx = 4096` tokens,
  far smaller than AETHER's native prompt: Ollama then drops part of the prompt **without an error**, and the model answers
  without seeing AETHER's rules or some tools. AETHER keeps its default input budget for `local` instead of the large one the
  cloud engines use. Start the server with a larger window, for example `OLLAMA_CONTEXT_LENGTH=32768` (see the measurement below).

### Measured (2026-12-08, Ollama 0.40.21, `qwen3:4b`, default `n_ctx = 4096`)

Live tests (`#[ignore]`; run with `-- --ignored --nocapture`; the `local_*` tests of `assistant_local/tests.rs` and `assistant/native_api/tests.rs`):

| What | Result |
| --- | --- |
| Synthetic prompt «Responde únicamente con la palabra LISTO.» | Answer `LISTO`, no chain of thought, 6.5 s, usage 21 in / 136 out |
| One native tool call over the bridge (`get_secret_word` → `MANZANA`) | Called exactly once, answer `MANZANA`, 2 requests, 103 s in total (the first one spent ~1600 output tokens, mostly the model's reasoning) |
| AETHER's native prompt: `INFERENCE_MARKER` + `turn_rules()` = 45 199 bytes, plus 55 tools = 28 629 bytes as sent; 74 341 bytes in the request body | The server reported `prompt_tokens = 2050` for the first request (answered `LISTO`, 17.7 s) |

Reading: 74 KB is roughly 18 000-21 000 tokens (an **estimate** at 3.5-4 bytes per token: the server only reports what it kept), yet
the server reported 2050. That is the 4096 window silently truncating the prompt: the reported number is what survived, not the
size of the prompt. So with the default window AETHER's rules and tool list do not reach the model. Size the window from the
estimate plus room for the world, the history and tool results: **`OLLAMA_CONTEXT_LENGTH=32768`**. On a 4 GB GPU a window that
large spills the KV cache into RAM and slows every turn (the tiny prompts above already took 6-100 s on that laptop). The exact
token count with a larger window is not measured yet.

## Errors

Every failure is a fixed Spanish sentence naming the local server; the server's own words are never shown: it cannot be reached
(«¿está abierto Ollama?»), the model is missing («ollama pull <modelo>»), it is busy, timed out or answered something unusable.
