# AETHER providers: CLI sessions and direct APIs

`ClaudeProvider` (`src-tauri/src/assistant_claude.rs`, engine `claude`) and `OpenAiProvider` (`src-tauri/src/assistant_codex.rs`,
engine `openai`) answer AETHER's turns through the user's own installed CLIs and sessions. Radar never reads a credential, never
starts a login and never calls an API of its own for them. `auto` chooses DeepSeek when configured, otherwise AGY when its CLI is
installed, otherwise the ready one of Claude then OpenAI (see rule 7).

## Conversation continuity by provider

Resuming a chat can reuse a provider and model-specific session. It does **not** grant access to a provider's other chats, nor does it prove that the provider retained the exact words after compaction. AETHER can supply local summaries, pins, requested originals or a paging notice even on consecutive native turns. Compatible cursors receive a checked delta; otherwise a bounded local handoff is available. The session ID must come from the transport and match the chat scope. Set `AETHER_NATIVE_CHAT_MEMORY=off` to disable scoped resume. A failed run is not retried automatically: the next turn can rebuild from local history without replaying actions. See [portable conversation](portable-conversation.md) for privacy, paging and worker limits.

| CLI inspected | Resume and recall | Context compaction and limits |
| --- | --- | --- |
| Claude Code 2.1.346 | Explicit UUID only. Project [auto memory](https://code.claude.com/docs/en/memory) spans chats, so the child disables it. [Message lookup](https://code.claude.com/docs/en/agent-sdk/sessions) uses the Agent SDK, not the restricted print transport. | Leave [automatic compaction](https://code.claude.com/docs/en/context-window) to the CLI and its settings. No slash-command injection. |
| Codex 0.177.3 | `exec resume` with the bound UUID. Child configuration disables [cross-thread memories](https://developers.openai.com/codex/memories/). Paged retrieval and explicit compaction belong to the [App Server](https://developers.openai.com/codex/app-server/), not this transport. | Preserve [model-specific automatic thresholds](https://developers.openai.com/codex/config-reference/); no additional server or access to the user's session files. |
| Antigravity CLI 1.5.30 | Use [ACP](https://antigravity.google/docs/ide/extensions/acp/) load only when advertised. For a consecutive turn, omit duplicate history only after successful load and matching answer replay. Historical text and tools are never treated as live responses or calls. A rejected load gets the local handoff before the first prompt. | [Automatic checkpointing](https://antigravity.google/docs/commands/compact/) belongs to AGY. Do not invoke interactive commands or confuse these checkpoints with database maintenance. |
| OpenCode 2.5.1 | Native turns continue with ACP `session/load`, which refuses an unknown ID; the local handoff is kept for that case. [Session export](https://opencode.ai/docs/cli/commands/) is a transcript/file export, not an isolated message query; do not import it into another prompt. | Enable [automatic session compaction](https://opencode.ai/docs/compaction/) in AETHER's private v2 configuration. Actual timing depends on model limits. Tool permissions remain denied. |

**Evidence and limits.** Versions and CLI help were checked locally. Tests use synthetic transports and captured prompts, not live accounts. No real provider compaction threshold, provider-side retention, or answer quality was verified. Direct API turns do not create a saved CLI binding. See [persistent chats](portable-conversation.md#persistent-chats).

## Direct APIs (opt-in)

Save your API key in Windows Credential Manager (via `/key anthropic` or `/key openai` — the same secure OS store DeepSeek uses), or set `ANTHROPIC_API_KEY` / `OPENAI_API_KEY` in AETHER's process environment as a fallback. DeepSeek reads `DEEPSEEK_API_KEY` the same way when its store has no key; the value is never written anywhere. Select the API engine with `/provider <id>` in the TUI; `m` opens the model picker. API calls are billed to the key, not your CLI session. Having a key never changes the selected engine or `auto`.

| Engine ID | Default model & effort | Credential store account (env fallback) | Optional initial model env |
| --- | --- | --- | --- |
| [`anthropic-api`](aether-anthropic-api.md) | `claude-sonnet-5-5` (`high`) | `aether-radar` / `anthropic-api-key` (`ANTHROPIC_API_KEY`) | `AETHER_ANTHROPIC_MODEL` |
| [`openai-api`](aether-openai-api.md) | `gpt-6.1-sol` (`low`) | `aether-radar` / `openai-api-key` (`OPENAI_API_KEY`) | `AETHER_OPENAI_MODEL` |
| [`local`](aether-local-engine.md) | none: `/model <name>` or `AETHER_LOCAL_MODEL` (no effort) | none: keyless, loopback server (`AETHER_LOCAL_URL`) | `AETHER_LOCAL_MODEL` |

`local` is the one direct engine without a key, a price or a fallback: it talks to a server on your own machine (Ollama by default), never enters `auto`, never falls back to a cloud engine and records no spend. See [aether-local-engine.md](aether-local-engine.md).

`openrouter` is a keyed OpenAI-compatible API: explicit only, never in `auto`, falls back like the other keyed APIs when the fallback is on, billed to your OpenRouter account and not priced by AETHER yet. See [aether-openrouter.md](aether-openrouter.md).

### Compatible API rows (Groq, Kimi, Z.ai, Gemini)

Each is one `compat_engine!` row with the default quirks (no token cap sent, `stream_options.include_usage` sent, role `system`); explicit only, never in `auto`, not priced. Endpoints and variables were checked against each provider's own documentation; what could not be confirmed is marked *no verificado*.

| Engine ID | Endpoint | Key variable (store account) | Model variable | Official doc | Unverified |
| --- | --- | --- | --- | --- | --- |
| `groq` | `https://api.groq.com/openai/v1/chat/completions` | `GROQ_API_KEY` (`groq-api-key`) | `AETHER_GROQ_MODEL` | https://console.groq.com/docs/openai | whether `stream_options` is accepted |
| `kimi` | `https://api.moonshot.ai/v1/chat/completions` | `MOONSHOT_API_KEY` (`kimi-api-key`); `/key kimi` or `/key moonshot` | `AETHER_KIMI_MODEL` | https://platform.kimi.ai/docs/api/chat | none |
| `zai` | `https://api.z.ai/api/paas/v4/chat/completions` | `ZAI_API_KEY` (`zai-api-key`) | `AETHER_ZAI_MODEL` | https://docs.z.ai/api-reference/llm/chat-completion | whether `stream_options` is accepted; the variable name (taken from pi-ai) |
| `gemini` | `https://generativelanguage.googleapis.com/v1beta/openai/chat/completions` | `GEMINI_API_KEY` (`gemini-api-key`) | `AETHER_GEMINI_MODEL` | https://ai.google.dev/gemini-api/docs/openai | the token-cap field and the developer role (neither is sent) |

Kimi Code's coding endpoint (`https://api.kimi.com/coding/v1`) and Z.ai's coding plan endpoint (`https://api.z.ai/api/coding/paas/v4`) are separate products with their own keys; these rows do not use them. Thinking text from these APIs (`reasoning`, `reasoning_content`) is ignored, never shown.

### Adding another compatible API

An API that speaks OpenAI Chat Completions is one line in `ROWS` of `src-tauri/src/assistant/registry.rs`, after the last compat row (`gemini`); the Groq row, for example:

```rust
compat_engine!("groq", "Groq", "https://api.groq.com/openai/v1/chat/completions", "groq-api-key", "GROQ_API_KEY", "AETHER_GROQ_MODEL"),
```

A provider that differs from the plain request adds `; quirks = Quirks { … }` to the call (defaults are the plain request, so a row without it is unchanged). The set follows pi-ai's `compat` options and stays minimal:

- `max_tokens_field: MaxTokensField::MaxTokens(n)` / `MaxCompletionTokens(n)` sends `max_tokens` / `max_completion_tokens` with `n` (default `None`: no cap, the server decides). Set it when the API requires a cap or only honors one of the two names.
- `usage_in_streaming: false` omits `stream_options` (default `true` sends `include_usage`). Set it when the API rejects that field; the reply then has no token counts (unknown, never 0).
- `developer_role: true` sends the system prompt of a native turn as role `developer` instead of `system` (default `false`). Set it only for an API that documents it; a plain turn has no system message.

Thinking text (`reasoning` / `reasoning_content`) is already ignored by the stream parser for every row, so there is no quirk for it.

Then: raise the `ROWS` length; update the pins that list engine ids (`registry/tests.rs` `IDS` and the guidance lines, `engine.rs` capabilities order, `native_turn/tests.rs` `NATIVE_ENGINES`/`ALL_IDS`, `setup/tests.rs` menu count, `PROVIDER_USAGE` / `API_HELP` in `tui/commands.rs` and its test); add the row's tests in `assistant_compat/tests.rs` (bearer, exact body, no key, 401/402, `/key <id>` in `tui/keys.rs`, fallback) and an `#[ignore]` live test; add `docs/aether-<id>.md` and a row here and in `aether-tui-commands.md`. Fixed endpoints must be https and non-loopback (a test checks the table). Anthropic-style APIs need a different wire and are out of scope.

`/model` and `/effort` select models and reasoning effort live from the verified Claude and OpenAI catalogs and persist your choice in AETHER's engine settings (applied on the next turn without restarting). Agent-launch catalogs are unchanged.

- **Fallback:** If enabled, AETHER can fall back to ready DeepSeek or otherwise AGY and reports the hop. That target stays fixed throughout the turn; if it fails on a later step, AETHER does not switch again. It never substitutes Claude Code, Codex, or the other direct API. Disable fallback if you want the turn to go only to the selected provider.
- **Spend:** Neither Anthropic nor OpenAI lets a standard API key read its balance, so AETHER shows what it spent instead. Each answered call is priced from the token counts the provider reported and the list prices in `assistant/pricing.rs`, then added to the `api_spend` table of `radar_memory.db` by local day (provider, model, calls, calls without a price, millionths of a dollar; no prompt, answer or key). The terminal's Cuotas panel shows `Gasto hoy ≈$… · mes ≈$…` for each key that has been charged, re-read at most every two seconds with no network call; the terminal writes to that table. Where the panel is too short for a header and a row per key, each key takes one row (the label, then the word «API», give way before an amount), and in a three-row band every money reading shares one row under its brand's mark: `◈ $5.00  ✻ hoy ≈$0.12 · mes ≈$3.40  ⬡ …`. A band that three subscription providers already fill has no row left for it. It is an estimate at list prices and covers only calls made through AETHER: use of the same key elsewhere is not in it. A model outside the price table is counted as `sin precio`, never as free. To refresh the prices, read https://platform.claude.com/docs/en/about-claude/pricing and https://developers.openai.com/api/docs/pricing and edit the two arrays (a test fails if a model offered by `/model` has no price).
- **Local retention:** Every named chat retains redacted text in local SQLite across engines, including `local`, `openrouter`, `groq`, `kimi`, `zai` and `gemini`. Switching providers may send prior context to the newly selected engine. Start a new chat to isolate it. Unbound direct API turns remain in memory; `/prompt guardar` still excludes direct APIs. Redaction is not encryption.
- **Unchanged boundaries:** Direct API mode still withholds provisional streaming text and refuses `/prompt guardar` even after switching providers. Existing saved context can be sent to the chosen model. The usage log holds counts and elapsed time by provider/model; tool actions retain their confirmation and audit rules. Remote retention is governed by the provider.

## CLI contract

### Local conversation memory

Both native and envelope requests start from one [portable conversation projection](portable-conversation.md).
It is local to Aether and does not require a provider thread or a Pi installation.

Continuous memory is maintained locally with no model call or additional dependency. Before extracting excerpts or semantic candidates, AETHER redacts the complete turn. When a turn contains a numbered list item or a short English/Spanish goal, decision, agreement, constraint, or next-step cue, the bounded summary can retain up to eight verbatim candidates per turn (190 characters each) alongside the opening exchange and recent excerpts. Candidate scanning is capped at the first 16,000 characters; the complete stored summary remains capped at 2,400 characters and 12 lines. This is conservative keyword-based extraction, not a general-purpose summarizer: paraphrases without recognized cues may fall back to ordinary excerpts, and a very large turn may have important content beyond the scan limit.

**Credential boundary.** Claude Code, Codex, AGY and OpenCode inference children do not inherit `ANTHROPIC_API_KEY` or `OPENAI_API_KEY`, regardless of how the provider was selected. A CLI that relies on one of these environment variables for authentication may stop working. AETHER's direct API engines still read their keys from the parent process. Existing provider-specific scrubs are unchanged; all other variables continue to be inherited.

**Terminal hosts require the updated binary.** The updated launcher also removes both keys from the detached host environment, and the updated host removes them again before each PTY child starts. Already-running older hosts are not upgraded in place: reopening Radar may reconnect to one, and it may still pass inherited keys to new terminals. Let active sessions finish, close connected clients, allow the old host to exit when idle, then launch from the updated binary. The current handshake does not enforce this host-build change; do not assume reopening the window applies it. These tests validate environment construction, not a live ConPTY session or an upgrade of running hosts.

1. **Answer only.** The turn must not run a tool. Each CLI is started with every flag its `--help` offers to remove tools, MCP,
   hooks, plugins and persistence (below).
2. **Fail closed.** The output is checked after the run, and the answer is returned only when the output proves a turn with no tool
   use. Any sign of one discards the answer with a fixed error (`tool_use`): the text of the answer is never returned, logged or
   echoed. A flag that did not take effect therefore turns into «no answer», not into «an answer after a tool ran».
3. **Bounded.** Prompt on stdin (never in the command line), at most `Limits.input_bytes` in (64 KiB), `output_bytes` out (1 MiB),
   default non-chat `timeout` (120 s), the stop flag honoured. Chat envelope calls instead allow up to 90 seconds
   **without progress** (or the shorter configured timeout). Streamed text renews that window; a non-streaming
   process must answer within it. A stalled partial answer is not silently replaced by a fallback provider.
   The process runs in a job object (`opencode_process::run_with_input`): a timeout, a
   cancel or an oversize output kills the whole process tree.
4. **Isolated cwd.** The CLI starts in an empty Radar-owned folder (`<AGENT_RADAR_ASSISTANT_DIR or %LOCALAPPDATA%\agent-radar\assistant>\claude`
   or `\codex`), never in a project.
5. **Fixed errors.** CLI diagnostics (stdout text of an error, stderr) are never passed through: they are mapped to short fixed
   Spanish sentences (quota, no session, generic error, timeout, oversize).
6. **Passive readiness.** `readiness()` is `assistant::availability` (T2): the CLI file is found (`claude.exe|claude.cmd`,
   `codex.cmd|codex.exe`, the same finder the modal uses) and the session file exists (`is_file` only; contents never opened).
   Reasons: «CLI no encontrada.» / «Sin sesión.». Nothing is spawned or written.
7. **Last in `auto`.** `auto` resolves to ready DeepSeek, otherwise AGY when its CLI is found. Only when neither can answer does it
   go on to Claude, then OpenAI, each only when its CLI and session are ready (`availability`, passive) and the client wired it
   (`engine.rs` `auto_chain`). On that chain a failing Claude hops once to a ready OpenAI and never to an engine known not to be
   ready. Chosen explicitly (`/provider`, the picker), Claude/OpenAI keep their single hop to the legacy target, announced as
   «Claude Code no respondió … Respondió DeepSeek.». The header and `EngineUse` always name the engine that answered.

**`auto` is a fixed rule; changing it is an open product decision.** Today `auto` is DeepSeek → AGY → Claude → OpenAI as rule 7 describes. It does not look at the discovered model catalogues, at remaining quota or at `opencode`. Whether `auto` should weigh catalogue availability or quota, and whether `opencode` should ever join it, has not been decided, so the order stays as it is until that decision is made.

## OpenCode as AETHER's engine (`opencode`)

`opencode` answers AETHER's own turns through the user's installed OpenCode CLI, with native tools over the turn's MCP bridge (`assistant_opencode_native.rs`, `opencode acp`; see [Native tools](#opencode-assistant_opencode_nativers)). The turns that keep the JSON envelope by design, and the optional fallback, use the text-only provider (`assistant_opencode.rs`): `opencode run --standalone --agent radar-summarizer --model <provider/model> --format json`, the prompt on stdin, run in AETHER's own folder with an agent that denies every tool; a reply that shows a tool part is discarded. Its models are whatever `opencode models` lists (OpenCode Go's `opencode-go/…` included), read through the discovery cache like the other command sources (background thread, at most every 12 hours, last list kept on failure). The `/model` picker lists them without a «predeterminado» row, and any valid `provider/model` is accepted, listed or not. AETHER never picks an OpenCode model on its own: until one is saved with `/model` or the picker, the engine is not ready («Configura el modelo de OpenCode con /model <proveedor/modelo>.»). Readiness is passive (the executable is found on `PATH`; nothing is spawned). Chosen explicitly, it keeps the same single hop as Claude and OpenAI (ready DeepSeek, otherwise AGY, only with the fallback on). It is never part of `auto`.

## Claude Code (`claude` 2.1.323)

```
claude -p --output-format json --tools "" --restricted --safe-mode --strict-mcp-config --disable-slash-commands
       --no-session-persistence --no-chrome --permission-mode dontAsk --permission-prompts none --model <m>
```
cwd = the empty workspace; the prompt is on stdin. `<m>` is the chosen Claude Code model from the shared catalog (seed default: `claude-sonnet-5-5`); the old aliases `sonnet`, `opus`, `fable` are still accepted from a stored row or `/model <name>` but are no longer listed.

| Flag | Source (`claude --help`) | Why |
| --- | --- | --- |
| `-p` / `--print` | «Print response and exit» | non-interactive |
| `--output-format json` | «"json" (single result)» | one parseable result with `num_turns`, `permission_denials`, `modelUsage` |
| `--tools ""` | «Use "" to disable all tools» | no built-in tool at all |
| `--restricted` | «removes the built-in tools that run commands or code … ignores user, project and local settings files … confines the file tools to the working directories … refuses bypassPermissions» | second line behind `--tools ""`; user settings cannot re-enable anything |
| `--safe-mode` | «all customizations (CLAUDE.md, skills, installed plugins, hooks, MCP servers, custom commands and agents …) disabled … Auth, model selection, built-in tools and plugins, and permissions work normally» | hooks, plugins and MCP off while the user's login keeps working |
| `--strict-mcp-config` | «Only use MCP servers from --mcp-config» (none is given) | no MCP server |
| `--disable-slash-commands` | «Disable all skills and commands» | |
| `--no-session-persistence` | «sessions will not be saved to disk» | the turn leaves no transcript |
| `--no-chrome` | «Disable Claude in Chrome integration» | no browser tool |
| `--permission-mode dontAsk` | choices of `--permission-mode` | anything that would need approval is not approved |
| `--permission-prompts none` | «nobody: anything that would prompt is denied automatically» | no prompt can be answered by anyone |
| `--model <m>` | «an alias … ('fable', 'opus', or 'sonnet') or a model's full name» | the model chosen with `/model` (one `--model`) |
| `--effort <e>` | «Effort level for the current session (low, medium, high, xhigh, max)» | the saved `/effort`; with none saved, `low` for Haiku 5.5 (AETHER only: its answers kept their coverage at half the time; the launch advice keeps the model table default) and nothing for the other models |
| `--system-prompt-file <f>` | «System prompt to use for the session» | AETHER's rules (`aether::stable_prompt_prefix`), the same bytes on every step: as the system prompt the API caches them between calls (inside the message, which changes every step, they were never cached), and the CLI's own agentic system prompt, which made Haiku print native tool markup, is gone. The file lives in the workspace, named by its content; only the rest of the prompt goes through stdin. Any other prompt keeps everything on stdin |

**Not used: `--bare`.** Its help says «Anthropic auth is strictly ANTHROPIC_API_KEY or apiKeyHelper (OAuth and keychain are never
read)». That would stop the user's own login (the session T2 checks) from working, or silently require an API key. `--safe-mode` +
`--restricted` give the same "no hooks/plugins/MCP/settings" result without it. There is no `--max-turns` in this version; `num_turns`
is checked afterwards instead.

**Environment scrub.** Removed before the spawn, because each would switch the credential, billing, endpoint or model of the user's
login: `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`, `ANTHROPIC_MODEL`, `ANTHROPIC_CUSTOM_HEADERS`,
`CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`, `CLAUDE_CODE_USE_FOUNDRY`, `ANTHROPIC_BEDROCK_BASE_URL`,
`ANTHROPIC_VERTEX_BASE_URL`, `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_CODE_SIMPLE`. `CLAUDE_CONFIG_DIR` is kept (where the session lives).

**Output check (`parse_output`).** Errors are read first (`is_error`/`subtype`: a run that failed before any turn, e.g. not logged in, has `num_turns: 0` and is the fixed session error, not tool use). Accepted only when: the JSON is a `result` object (or the array of the run's messages ending
in one); no message carries `tool_use`/`tool_result`/`server_tool_use` content; `permission_denials` is null or empty (a non-empty value of any shape is `tool_use`); `num_turns` is
present and exactly 1; `is_error` is false and `subtype` is `success`; the `result` text is not empty. A missing `num_turns` or any
other shape is `unsupported` (not proven, so not accepted); more than one turn, a denial or a tool message is `tool_use`
(«Claude Code intentó usar herramientas; respuesta descartada.»).

**Residual risk (Claude).** What is proven is what the help text says; the invocation was parsed by the real CLI with `--help`
(never a turn was run). Not covered by any flag: admin-managed (policy) settings still apply (`--safe-mode` says so), so an
enterprise policy could add behaviour; `--tools ""` travels as an empty argument, which cmd.exe handles through the `claude.cmd`
shim differently from the native `claude.exe` (if the empty argument were lost, the tools would be on and the `num_turns`/
`tool_use` check would discard such a turn, but a tool could already have run before the discard); a CLI version that renames a flag
fails to start (an error, not a weaker run). Not verified in this task: a real turn.

## Codex CLI (`codex` 0.167.0)

```
codex exec --sandbox read-only --ephemeral --ignore-user-config --ignore-rules --skip-git-repo-check -C <workspace> --json
      --disable shell_tool --disable unified_exec --disable apps --disable browser_use --disable browser_use_external
      --disable browser_use_full_cdp_access --disable computer_use --disable image_generation --disable in_app_browser
      --disable multi_agent --disable hooks --disable plugins --disable view_image --disable skill_search --disable tool_suggest
      -c web_search=disabled  [-m <m>]  -
```
cwd = the same empty workspace; the prompt is on stdin (`-`). `-m` is omitted for the model `default` (Codex picks); an explicit model adds `-m <model>`. Use the exact visible ID, not a partial name.

### Model discovery

Open `/model` to see the source and state of a provider's catalog. Native Codex, Claude Code and AGY dispatch use the same lists as the `openai`, `claude` and `agy` engines respectively. DeepSeek uses its own API. Gentle Shell lists its own provider-qualified IDs: a model available through Codex is not necessarily available through Gentle Shell.

Opening the model step rechecks local CLI files in the background, even inside the normal interval. An open picker follows the shared result and requests another check when due. This does not launch Codex or Claude, start a login, or poll APIs every second. A successful refresh replaces the list, including when it returns no usable models. Newly announced IDs need no seed edit. A listed name does not prove access, chat support or reasoning support.

| Connection | Source | On-demand interval |
| --- | --- | --- |
| Codex CLI | `$CODEX_HOME/models_cache.json` (default `~/.codex`), visible models and declared efforts | 5 minutes |
| Claude Code | Newest `*-cc.json` in `$CLAUDE_CONFIG_DIR/cache/model-catalog` (default `~/.claude`) | 5 minutes |
| AGY, OpenCode, Gentle Shell (launch) | `agy models`, `opencode models`, `gentle-shell -- --list-models` | 12 hours |
| Anthropic API | [Native model list](https://platform.claude.com/docs/en/api/models/list), `GET /v1/models` with its own API key and version header; never the Claude Code file | 6 hours |
| OpenAI API, DeepSeek, OpenRouter, Groq, Kimi, Z.ai, Gemini | Provider's OpenAI-shaped `GET /models` with bearer authentication | 6 hours |
| Local | Configured loopback server's `/models`, without a key | 6 hours |

The registry declares each source independently of the seed. A compatible engine registered with `compat_engine!` uses its own endpoint, credentials and cache. A non-enumerable connection uses an explicitly labeled fallback when available. Previously accepted seed names and aliases still load. Codex's virtual `default` means **omit the model argument**, not another provider ID.

- **Empty:** “La fuente no informa de modelos disponibles” also covers a recognized list emptied by filtering. The previous rows are not offered. Free-text integrations still allow `/model <nombre>`; manual input is not a verified result.
- **Failed or unrecognized:** “Última lista conocida · no se pudo actualizar” identifies a retained list. Without a usable copy the picker labels the seed as a fallback. Retry on demand after 30 minutes.
- **Freshness:** saved snapshots in `model-catalog` separate the last attempt, successful check and list change (Unix milliseconds) from any timestamp the source reports. Re-reading a CLI file does not mean the CLI refreshed it. API cache names include a fingerprint of the connection, not the key or address. Older unscoped copies are not assigned to a connection.

Commands and HTTP requests run in the background. Keyed APIs use the credential store then the environment and make no request without a key. Requests reject redirects and cap responses at 4 MiB; incomplete Anthropic pagination does not replace the last list. The OpenAI-compatible name filter is a heuristic, not a capability test. Only known configuration or declared levels supply reasoning choices, and every declared level is kept without a fixed vocabulary: Codex `supported_reasoning_levels` (for example `persistent` on GPT-6.3-Astra), Claude Code `runtime.effort_levels`/`thinking.effort_options`, any API model shape with declared levels or `capabilities.effort` flags, and AGY levels read from each model's display and sibling IDs. Gentle Shell models whose `thinking` column is `yes` inherit Pi's levels, while `no` offers `off`; AGY has no separate effort flag. Every accepted level is validated as a safe argv token (lowercase letters, digits, `_ - .`, no path escapes) rather than matched against a fixed list of names.

**Seed effort reference (2026-11-14).** These examples describe the seed, not a fixed list of available models. Each model records its reasoning levels (lowest first) and its default:
- OpenAI: `codex debug models` → `supported_reasoning_levels` and the default level of each `list` model (low … max, plus `ultra` on gpt-6.2-sol, gpt-6.2-astra (both default `low`), gpt-6.1-sol, gpt-6-astra, gpt-6.1-terra, gpt-6-sol, gpt-5.6-sol, gpt-5.6-terra). The hidden entries (`gpt-reserve`, `codex-auto-review`) are not listed: they are not offered by Codex itself. The `default` model (no `-m`) lists the levels every listed model has. Passed as `-c model_reasoning_effort=<level>`.
- Anthropic: `claude --help` (2.1.325) `--effort low|medium|high|xhigh|max`, and the Anthropic effort page for which model takes which level (`xhigh` is not supported by Opus 4.6 and Sonnet 4.6; default `high`, `medium` on Opus 5.5 and Haiku 5.5). The Mythos models are NOT listed: they are limited availability, not selectable by every account. Passed as `--effort <level>`.
- DeepSeek: the `thinking_mode` page. `reasoning_effort` is `low|high|max` and only counts with `thinking` enabled; AETHER's own level `none` is thinking off (what it always sent) and stays the default. With any level other than `none` the fixed `max_tokens` cap (4096) is not sent: the API default is 64K in thinking mode (128K with `max`) and the reasoning counts toward it, so the cap would cut the answer.
- AGY: there is no separate field; `agy models` ids end in `-low|-medium|-high|-xhigh` and the levels of a family are those ids. `/effort high` saves the sibling id (`gemini-4-hydrogen-medium` → `gemini-4-hydrogen-high`, `gemini-4-neon-medium` → `gemini-4-neon-high`). Refreshed on 2026-12-06 from the `session/new` list of agy 1.5.25: 18 rows: `gemini-4-{hydrogen,neon}-{low,medium,high,xhigh}`, `gemini-4-carbon-{low,medium,high}` (the CLI lists no Carbon xhigh), `gemini-pro-orchestrator-neon` and `claude-{opus,sonnet}-5-5-{low,medium,high}` (Hydrogen first: `gemini-4-hydrogen-medium` is the default; it replaced `gemini-4-hydrogen-low` after the T22 blind-graded tier probe (2/2/0 and 0 of 8 model calls in tool_use, against 0/3/1 and 5 of 13 for low), and `gemini-3.8-flash-low` before that, which the CLI now refuses with `-32602 Unknown model ID`). The rows the CLI no longer lists are gone (Gemini 3.8 Flash, Argon, `gemini-pro-orchestrator-g1-pro`, GPT-OSS); `gemini-pro-orchestrator` and `-argon`, which it lists, are not offered. When `session/set_model` is refused as an unknown model, the chat says «AGY no conoce el modelo `<id>`: elige otro con /model.» with AETHER's own id, never the provider's text; any other AGY error keeps «AGY informó un error».
Models gained by the 2026-11-14 refresh: `claude-fable-5-2` (now the third Claude row; the `fable` alias resolves to it) and the previous generations (13 Claude rows in all).

| Flag | Source | Why |
| --- | --- | --- |
| `exec` | `codex exec --help`: «Run Codex non-interactively» | |
| `--sandbox read-only` | «Select the sandbox policy to use when executing model-generated shell commands» (`read-only`, `workspace-write`, `danger-full-access`) | decision 1 of the task: enabled read-only |
| `--ephemeral` | «Run without persisting session files to disk» | no transcript |
| `--ignore-user-config` | «Do not load $CODEX_HOME/config.toml; auth still uses CODEX_HOME» | user MCP servers, profiles and tool settings cannot leak in; the login still works |
| `--ignore-rules` | «Do not load user or project execpolicy .rules files» | |
| `--skip-git-repo-check` | «Allow running Codex outside a Git repository» | the workspace is not a repo |
| `-C <workspace>` | «Tell the agent to use the specified directory as its working root» | the empty Radar folder |
| `--json` | «Print events to stdout as JSONL» | the stream Radar checks |
| `--disable <f>` (×15) | «Disable a feature (repeatable). Equivalent to -c features.<name>=false»; every `<f>` is listed by `codex features list` (checked) | turns off the shell and every other tool feature the CLI lists (see below) |
| `-c web_search=disabled` | `-c key=value`, «parsed as TOML; if it fails … the raw string is used as a literal» | web search off. Unquoted on purpose: a `"` in an argument is not safe through the `codex.cmd` shim. The key name is from Codex's config, not from `--help`: not proven by the help |
| `-m <m>` | «Model the agent should use» | the model of `/model`, only when not `default` |
| `-` | «if `-` is used, instructions are read from stdin» | prompt on stdin |

Features turned off: `shell_tool`, `unified_exec` (the shell), `apps`, `browser_use`, `browser_use_external`,
`browser_use_full_cdp_access`, `computer_use`, `image_generation`, `in_app_browser` (browser and computer use), `multi_agent`,
`hooks`, `plugins`, `view_image`, `skill_search`, `tool_suggest`. A unit test pins this
list; adding or renaming one is a reviewed edit.

**Environment scrub.** `OPENAI_API_KEY`, `CODEX_API_KEY`, `OPENAI_BASE_URL`, `OPENAI_API_BASE`, `OPENAI_ORG_ID`, `OPENAI_PROJECT_ID`
(credential, billing or endpoint switches). `CODEX_HOME` is kept (where `auth.json` lives).

**Event check (`parse_stream`).** Default-deny. Allowed top-level events: `thread.started`, `turn.started`, `turn.completed`, `turn.failed`, `error` (a reconnect/stream notice, judged harmless: it carries no tool and does not complete a turn) and `item.started|updated|completed` whose item is `agent_message`, `reasoning` or `error`. Any other event type (for example `exec_command_begin`), an item event with no item or a null item, is `tool_use`. An item is accepted only when it is
`agent_message` or `reasoning`. `command_execution`, `file_change`, `mcp_tool_call`, `web_search`, sub-agent calls and any item type
this code does not know are `tool_use`, even when the turn completed afterwards: the answer is discarded with
«Codex intentó usar herramientas; respuesta descartada.». The answer is the last completed `agent_message` of a stream that has a
`turn.completed`; `turn.failed` and `error` items map to fixed sentences.

**Residual risk (Codex), accepted by Diego (decision 1: «Habilitarlo en solo lectura asumiendo el riesgo»).** Codex has no flag
that removes its read tools. The tool features are switched off above, but if one of them still works (a feature name this version
does not honour, a built-in read tool, a future version), the model may **read files and run read-only commands inside the
read-only sandbox before Radar sees the event and discards the answer**. Radar turns «read-only» into «answer-only or nothing» at
its own boundary: nothing the model read is ever shown or returned. The read itself cannot be undone, and the sandbox does not stop
reads outside the workspace on a platform where it allows them. Also unverified: that Codex 0.167.0 still starts when its shell tool
is disabled (if it does not, the turn fails with a fixed error and nothing runs); `web_search=disabled` is not proven by `--help`. A
real turn was never run for this task.

**Model reported (Claude).** `modelUsage` can list auxiliary models and its keys come out alphabetically, so only a single entry names the model; with several, the model the turn was asked for (`--model`) is reported.

## Native tools (default transport)

Native tools over the turn's MCP bridge are the default and sole transport for `claude`, `openai`, `agy`, `opencode`, `anthropic-api`, `openai-api`, `deepseek`, `local` and the compatible API rows (`openrouter`, `groq`, `kimi`, `zai`, `gemini`). The CLI engines and `deepseek` use it both when selected explicitly and when `auto` resolves to them; `opencode`, `local` and the compatible rows are explicit only, so `auto` never picks them (see [aether-native-tools.md](aether-native-tools.md)). There is no `/native` toggle; legacy saved state is ignored on startup. Every call still reaches `Aether::dispatch_call`, the only gate. Model and effort are the ones the envelope would use for that engine. There is no silent fallback to the JSON envelope: a native run that fails before its first tool call, or whose host never received `tools/list`, fails with a clear actionable error instead of retrying on the envelope.

### Claude Code (`assistant_claude_native.rs`)

```
claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages
  --tools "" --restricted --strict-mcp-config --allowedTools mcp__aether
  --disable-slash-commands --no-session-persistence --no-chrome --permission-mode dontAsk --permission-prompts none
  --mcp-config <json file> --model <model> [--effort <effort>] --system-prompt-file <rules file>
```

The prompt goes through stdin as one stream-json message; the CLI starts `aether-tui --mcp-bridge --pipe <label> --token <token>` itself. Isolation, checked with real runs on `claude` 2.1.337: `--restricted` keeps `CLAUDE.md` (parent, cwd, `~/.claude`), project and user hooks, skills and user plugins out (init: 4 built-in plugins, 0 skills, 0 slash commands); the run without it loaded all of them. There is **no `--safe-mode`** (it disables MCP servers) and **no `--max-turns`** (the flag does not exist in 2.1.337): the runner counts the model's assistant messages and stops the CLI past `NATIVE_MAX_TURNS`, with a 90 s inactivity timeout. Managed policy settings cannot be isolated.

Fail-closed stream rules: the run fails with `tool_use` unless the init event reports the `aether` server `connected`, every listed tool starts with `mcp__aether__`, and no skill, slash command or non-built-in plugin is listed; an assistant message with a tool name outside `mcp__aether__*`, a `tool_result` or a `server_tool_use` block ends the run. Built-in tools are refused by the CLI itself, so `permission_denials` stays empty and the stream check is what fails the run. Lines over 1 MiB are a protocol error.

### Codex CLI (`assistant_codex_native.rs`)

```
codex exec --sandbox read-only --ephemeral --ignore-user-config --ignore-rules --skip-git-repo-check -C <workspace> --json
  --disable <each of DISABLED_FEATURES> -c web_search=disabled
  -c mcp_servers.aether.command='<aether-tui>'
  -c "mcp_servers.aether.args=['--mcp-bridge','--pipe','<label>','--token','<token>']"
  -c mcp_servers.aether.startup_timeout_sec=30 -c mcp_servers.aether.tool_timeout_sec=<idle timeout s>
  -c mcp_servers.aether.default_tools_approval_mode=approve
  [-c model_reasoning_effort=<effort>] [-m <model>] -
```

Values are single-quoted TOML literals because the `codex.cmd` shim of Windows cannot carry a double quote inside an argument. `--ignore-user-config` ignores `config.toml`, so the one MCP server can only come from this command line. `default_tools_approval_mode=approve` is scoped to the `aether` server: `codex exec` has nobody to ask, and the tools behind that server are guarded by `dispatch_call` (plan mode, policy, mediation, the user's confirmations in the chat); the read-only sandbox is not widened. `codex exec -` needs stdin closed after the prompt (`PersistentChild::close_stdin`). Codex has no `--max-turns`, and its stream has no turn marker (live, codex-cli 0.174: three parallel calls and a fourth alone came as four started/completed pairs with no reasoning or message item between them), so the runner cannot count model responses like the other runners. It counts distinct tool calls against `max_turns` x 3 (192 for the default 64; the host stops accepting calls earlier to reserve a summary), instead of one turn per call (which cost Codex answers at 22-24 calls). Anything that is not an allowed item still stops the run.

**The user's global `~/.codex/AGENTS.md` still reaches Codex (checked 2026-12-06, codex-cli 0.174, not fixable from the command line).** `--ignore-user-config` skips `config.toml` only. The one key that touches instruction files, `project_doc_max_bytes`, applies to project files only: with `-c project_doc_max_bytes=0` the size warning (an `error` item, "Combined user instructions use N bytes") disappears, but the input tokens of the same prompt stay identical (41146 vs 41146), so the file is still sent. `codex exec --help`, `codex --help` and `codex features list` offer no switch for it, and the config keys the binary knows (`project_doc_fallback_filenames`, `model_instructions_file`, `instructions`, `include_*_instructions`) do not drop it. Repointing `CODEX_HOME` would need a copy of `auth.json`, which a token refresh could invalidate in the user's real login, so it is not done. The native rules the model receives stay the only AETHER instructions; the global file is still the user's own.

Fail-closed stream rules (the envelope's deny-by-default): only thread/turn events, reasoning, error notices, agent messages and `mcp_tool_call` items of the `aether` server are allowed; any other item type, any other server or an unknown event stops the CLI with `tool_use`. A turn with no answer is an error, never an empty reply.

**Answering after a rejected Codex stream.** If a text question already has read-only evidence, AETHER discards the rejected output, closes the bridge and gives the same Codex provider one chance to answer from those readings within the remaining time. This fresh request has no MCP bridge or session resume. It cannot dispatch calls, switch providers or repeat an action. A pending confirmation or a stop takes priority. If the second response is also unusable, the chat reports the limitation with the sources consulted, not unrelated agent activity.

### AGY (`assistant_agy_native.rs`)

```
agy acp --agent radar-native --include-default-customizations=false --gemini-dir <per-turn temp dir>
```

Each native turn creates an isolated `--gemini-dir` containing `config/mcp_config.json` with ONLY the `aether` stdio bridge relay (`aether-tui --mcp-bridge --pipe <label> --token <token>`) plus read-only links/copies of `~/.gemini` auth files (never modifying `~/.gemini` or `~/.agents`), and deletes the temp dir when the turn finishes. The restricted agent `.agents/agents/radar-native.md` (`tools: []`, `excludeDefaultComponents: true`, `inheritMcp: true`, leaving `radar-summarizer.md` untouched) removes every built-in AGY tool (`read_file`, `write_file`, `edit_file`, `run_command`, `search_web`, subagents) and every user MCP server.

Fail-closed ACP rules: `session/request_permission` and `session/update` (`tool_call`/`tool_call_update`) allow ONLY `call_mcp_tool` targeting `ServerName == "aether"` (or `mcp_aether_<tool>`) with a valid lowercase ASCII snake_case tool name and a JSON object `Arguments`. Any built-in tool, other server, malformed name/args, or unknown server-to-client RPC cancels the session and fails closed with `tool_use`. Call budget is `NATIVE_MAX_TURNS * 3` (192; AETHER asks for a summary after 63 calls), the inactivity window is 90 s, and `usage` (`outputTokens`, `cachedReadTokens`, `cachedWriteTokens`) is metered once on the AGY provider via `Metered::meter_native_turn`. See [perf/agy-native-spike.md](perf/agy-native-spike.md).

### OpenCode (`assistant_opencode_native.rs`)

```
OPENCODE_CONFIG_DIR=<per-turn private folder> OPENCODE_CONFIG_PROJECT_DISABLE=1 OPENCODE_DISABLE_CLAUDE_CODE=1 opencode acp
```

Each native turn starts its own `opencode acp` in Radar's OpenCode folder with a config folder that takes the place of the user's global one, so their MCP servers, plugins, skills, agents and `AGENTS.md` do not load and nothing of theirs is written. Only the providers they defined there (`provider`/`providers` in `opencode.json` or `opencode.jsonc`) are copied to the private folder, in a file of their own, since the chosen model may be one of them; a provider that needs a user plugin is not available. No other `OPENCODE_*` variable is inherited except `OPENCODE_API_KEY` (the others can carry config), nor are `ANTHROPIC_API_KEY` and `OPENAI_API_KEY`. The config denies every tool but `aether_*` and every MCP server but `aether`, plus every plugin and skill (the config an organisation serves at `opencode auth login <url>` still loads, and only its instructions reach the model), globally and on the turn's own agent (`radar-native`). The relay is given to the session (`mcpServers`), so the turn's token goes by stdin and never to disk. The folder is deleted when the turn ends.

Order of a turn: `initialize`; `session/load` (a saved chat) or `session/new`; `session/set_config_option` for the mode and the model, each checked against what OpenCode confirms, because it silently uses another model when it does not know the configured one; the check that the host served `tools/list` (up to 5 s); only then `session/prompt`. A failure before the last step spends no quota. A turn that keeps no conversation, or that fails or is stopped, deletes its session.

Fail-closed ACP rules: a `tool_call` must name `aether_<tool>` in lowercase ASCII snake_case, a `tool_call_update` must refer to an announced call, and `session/request_permission` or any other request of the agent ends the turn with `tool_use` (the turn's rules never ask). The call budget is `NATIVE_MAX_TURNS * 3` (192; AETHER asks for a summary after 63 calls) and the inactivity window 90 s. Provider errors are said in fixed words, never relayed; an explicit input-window rejection, or a compaction of OpenCode's own that failed on one, is `context_overflow`. See [perf/opencode-native-spike.md](perf/opencode-native-spike.md).

### Anthropic API, OpenAI API and DeepSeek (`assistant/native_api.rs`)

There is no CLI to start the bridge relay, so AETHER is the MCP client: the runner connects to the engine's bridge with the turn's token, lists the tools (again before every request, so a plan-mode toggle shows), converts them to the provider's format and loops request → tool calls over the bridge → results until a reply has no calls. Endpoints: `https://api.anthropic.com/v1/messages` (Messages: `tool_use`/`tool_result`), `https://api.openai.com/v1/chat/completions` and DeepSeek's `/chat/completions` (`tool_calls`/`tool` messages). Key, endpoint, model and effort rules are the provider's own, taken from the provider the turn's snapshot built; DeepSeek is native only with an allowed base. A tool name the bridge did not list, a server-side tool or a non-function call ends the run with `tool_use` before anything is called.

Accounting lands where the envelope's calls of the same engine land, once per answered request: `anthropic-api`/`openai-api` through `Metered` (usage log, `api_spend`, ledger row; the turn adds no row of its own), DeepSeek in its spend log and the usage log. The Claude and Codex CLIs have no per-call path: the native turn is counted once, when it answers, in the same in-memory usage log an envelope call of that engine goes through (`Provider::meter_native_turn` on the snapshot's `Metered` provider: provider, configured model, the usage the run summed, the turn's wall time). It writes no ledger row and no `api_spend`, as the envelope writes none for these engines.

### Residual risks (reported by the workers)

- **Codex**: the stream carries no proof that the bridge connected; this is now covered by the `tools/list` rule above (a run whose host never listed fails with a clear error; it no longer falls back to the envelope). Codex text arrives per message, not per token.
- **OpenAI API**: the wire is not proven live; the stored key was rejected with HTTP 401, so only the scripted server tests cover it.
- **DeepSeek**: thinking together with tools is not proven live.

## Images in a message

A chat message can carry images (aether-documents-and-images S4) with every engine. Whether a model sees them is read from its
provider's own catalogue (`assistant::vision`), model by model. One that sees gets the images: Claude Code (stream-json image
blocks), Codex (`--image=<file>` per image), AGY and OpenCode (ACP image blocks when their `initialize` advertises them), the
direct APIs (their own image blocks). One that does not gets a reading made by a model that does, which `/vision` chooses.
Formats, limits and privacy:
[docs/aether-images.md](aether-images.md).

## Usage and turn isolation

Usage records successful, non-cancelled provider calls before AETHER validates the chat envelope. It keeps counts and time by configured model, never prompt text, answer text, or credentials. Unknown counts stay unknown; an explicit zero stays zero.

| Provider | Counts used by Radar |
| --- | --- |
| DeepSeek | Whole prompt, output, cache hits and misses when known. A miss is not a cache write. |
| Claude Code | Whole input requires uncached input, cache reads, and cache writes. Misses require uncached input plus writes. Output, reads, and writes are retained independently. |
| Codex | Input includes cached tokens. Fresh runs count the turn once; [scoped exec metering](perf/codex-continuity.md) differences thread snapshots per metric. A resume without a trusted baseline cannot charge the thread's history as new usage. |
| AGY/ACP | Output, cached reads, and cached writes when reported. Radar leaves whole input and misses unknown because the inclusion of cached tokens in `inputTokens` is not established. |
| OpenCode | Native turns: whole input (OpenCode counts the cached part apart, so Radar adds it), output with reasoning, and cached reads and writes when reported; an absent cache figure stays unknown. Envelope runs: no token counts are read. |

One-shot envelope and stateless native runs keep Claude and Codex ephemeral (`--no-session-persistence` and `--ephemeral`), while named saved terminal chats can persist and resume provider cursors (`aether/chat_session.rs`) across Claude, Codex, AGY and OpenCode. In both ephemeral and persistent chat modes, AETHER's own engine sessions are identified by the `[agent-radar-assistant-inference]` marker and/or Radar's own assistant workspaces (`assistant/`, `assistant/claude`, `assistant/codex`, `assistant-opencode`) and excluded from live watchers, hooks, backfill, retained transcript stores (`session_list`/`agent_status`), World, `agent_tree`, and TUI Radar so the engine never appears as an independent agent. AGY reuses the warm `agy acp` process; `/reset` starts fresh AETHER history without restarting a healthy worker; cancellation, timeout, or oversized output replaces the worker.

**AGY and native tool attempts (envelope path, T22).** The restricted agent definition (`tools: []`) does not stop the model from reaching for functions: live, `gemini-4-hydrogen-low` ended 13 of 25 model calls in ACP `tool_call`. The ACP update names the tool (`name`, `kind: other`) and carries its arguments (`rawInput`). They are Aether's own catalogue tools (`search`, `session_read`: agy answers them itself with «unknown tool», nothing runs) and `manage_task`, an agy built-in that `tools: []` and `disabledTools` did not remove. The provider still cancels the session at the first one and drops the reply. What it keeps: the tool's name and kind (cleaned, bounded, never arguments or content) in `AssistantError.detail`, which only the eval trace (`errorDetail`) reads; the user-facing text of `tool_use` stays fixed. A call of a catalogue tool with an object of arguments is turned into the same envelope call (`{"say":"","calls":[…]}`) and goes through `parse_reply` and `dispatch_call`, so confirmations, plan mode and every guard are unchanged. Any other tool is not run: the reminder retry names it and says the answer is the JSON object starting with `{`.

## Live checks (real turn, the user's own session; ignored by default)

```
cd src-tauri
cargo test --lib claude_answers_a_synthetic_prompt_without_any_tool -- --ignored --nocapture
cargo test --lib codex_answers_a_synthetic_prompt_without_any_tool -- --ignored --nocapture
```
Each builds the real provider (real finder, real argv, isolated workspace), runs ONE turn with «Responde únicamente con la palabra LISTO.» and prints the model and the duration. For Claude, `Ok` implies `num_turns == 1`.

## Tests (all deterministic, fake `node` processes; no real CLI)

On Windows, run `node scripts/verify.mjs full -- --lib <module>` from the repository root.

`assistant_claude/tests.rs` and `assistant_codex/tests.rs`: exact argv (every isolation flag, written out by hand in the test),
prompt on stdin and not in the command line, cwd is the empty workspace, env scrub, JSON/JSONL parsing, every tool-use shape →
fixed error with the answer absent from the error, exit-code/empty/garbage output, timeout and stop kill, output cap, input cap
before any spawn, missing CLI, readiness reasons from T2, `with_model` (one `--model`/`-m`, an unsafe name refused).
`assistant/engine.rs`: enabled capabilities with real readiness, `auto` unchanged, one hop, sticky engine, the saved model reaching
the provider from the next turn.
