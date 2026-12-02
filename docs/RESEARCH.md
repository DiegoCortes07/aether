# Research notes

> **Nota histórica:** Notas de investigación iniciales sobre observación de agentes; las referencias a apps de escritorio externas son comparativas y el cliente actual de Aether es la TUI (`aether-tui`).

Findings come from web searches (Nov 2026) and are **not yet verified against the installed
versions**. Items marked TODO must be checked on the real machine before building the adapter.

## Existing projects worth reusing or studying

- AI Observer: single-binary OTel backend with live dashboard for Claude Code, Gemini CLI, Codex CLI.
- disler/claude-code-hooks-multi-agent-observability: hooks + server + Vue dashboard.
- simple10/agents-observe: Docker + SQLite + React UI over Claude hooks.
- OpenLIT: normalizes vendor hook events to OTel `gen_ai` conventions.
- SigNoz Antigravity CLI monitoring guide; Entire (transcript capture for `agy`).
- agy-reader: reads `agy` conversations through its local daemon.

## Per-agent notes

### Claude Code
- Hooks: PreToolUse, PostToolUse, SubagentStart/Stop, Stop, etc. Native OTel also available.
- Verified on Claude Code 2.1.316 (structure only): transcripts live in `~/.claude/projects/<project>/<session>.jsonl`;
  an assistant message is split into one line per content block (thinking/text/tool_use), each written
  when that block completes; an `api-request` line (`params.model`, `querySource`) is written when a
  model call starts. `api-request` is internal and may change between versions.
- Not available: token-by-token streaming for interactive sessions.

### Codex CLI
- `notify` in `~/.codex/config.toml` runs a command after each turn.
- `[otel]` block with OTLP exporter; prompt text redacted unless `log_user_prompt = true`.
- Verified on codex-cli 0.163.0 (this machine): the CLI/desktop app now runs an app-server daemon and keeps
  state in SQLite (`~/.codex/logs_2.sqlite`); plain rollout files in `~/.codex/sessions` are few, old and
  zstd-compressed. So there is no simple live file to follow for the Codex app itself.
- Plan usage: `codex app-server generate-json-schema` shows the official method `account/rateLimits/read`
  and the `account/rateLimits/updated` notification. Result: `rateLimits.primary|secondary` with
  `usedPercent`, `windowDurationMins` (300 = 5 hours, 10080 = weekly) and `resetsAt` (epoch seconds),
  plus `planType`. A real call returned plan "plus" with both windows.

### OpenCode
- Local server exposes SSE at `GET /event` and `/global/event`.
- Known bug reported on 1.14.46: stream closes right after `server.connected`.
- TODO: check installed version, whether the server is running during normal TUI use, plugin hook API.

### Antigravity CLI (`agy`)
- No built-in OTel. Hooks plus JSONL transcript.
- Sources disagree on hook config path: `.agents/hooks.json`, `~/.gemini/config/hooks.json`, `~/.gemini/settings.json`.
- Conversations stored encrypted under `~/.gemini/antigravity-cli/conversations/`.
- TODO: determine which hook path the installed build reads.

### Gentle AI / Gentle Shell
- Gentle AI is an ecosystem configurator (Engram memory, skills, MCP, orchestration), not an agent.
- Gentle Shell is the workspace layer of gentle-pi (Pi).
- TODO: check whether gentle-shell exposes any event stream.

## Gentle Shell (verified on this machine, structure only)
- Sessions: `~/.gentle-shell/agent/sessions/--<project>--/<timestamp>_<id>.jsonl`, sub-agents in
  `gentle-agents/sessions/`. One JSON object per line: `session`, `model_change` (provider, modelId),
  `message` (roles user / assistant / toolResult), `custom*`.
- An assistant message is appended when the response is complete: `provider`, `model`, `durationMs`,
  `usage` (input, output, cacheRead, ...), blocks `thinking` / `text` / `toolCall` (id, name, arguments).
  A `toolResult` has `toolCallId`, `toolName`, `isError`, `durationMs`.
- Providers seen: `openai-codex` (gpt-6.x), `claude-bridge`, `google`. The sessions hold no plan-limit fields.

## Plan usage by agent
- **Claude Code**: official status line input has `rate_limits.five_hour` / `seven_day`
  (`used_percentage`, `resets_at` epoch seconds) for claude.ai Pro, Max and Ultra, only after the first
  API response; each window may be absent and is dropped after its reset time.
- **Codex**: see above (app-server).
- **Antigravity**: no supported route found. Community tools read it either from the local language
  server (RPC found through a CSRF token in the process arguments; only while agy/IDE runs) or from Google
  endpoints with the user's OAuth token. Both are reverse-engineered and touch credentials or process
  internals, so they are not built. The Antigravity UI shows it under Settings, Models and usage.
