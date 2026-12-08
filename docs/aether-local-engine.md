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
- **Context window.** The request sets no token limit. Ollama's default context window may be smaller than AETHER's prompt (rules,
  world and tool results). Start the server with a larger one, for example `OLLAMA_CONTEXT_LENGTH=16384` or more (unverified: not
  measured against AETHER's real prompts yet). AETHER keeps its default input budget for `local` instead of the large one the cloud engines use.

## Errors

Every failure is a fixed Spanish sentence naming the local server; the server's own words are never shown: it cannot be reached
(«¿está abierto Ollama?»), the model is missing («ollama pull <modelo>»), it is busy, timed out or answered something unusable.
