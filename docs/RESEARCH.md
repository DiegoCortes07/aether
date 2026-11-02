# Research notes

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
- TODO: confirm hooks engine availability on the installed version; locate session files under `~/.codex`.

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
