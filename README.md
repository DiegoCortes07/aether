# Agent Radar

A desktop app that shows, in real time, what every AI coding agent on your machine is doing:
which agent is active, when it ran, which tool or model call it made, and how it ended.

Target agents (all used through **subscriptions**, not API keys):

| Agent | Subscription | Observation channel |
|---|---|---|
| Claude Code | Claude Pro | Hooks + local transcripts |
| Codex CLI | ChatGPT Plus | `notify` / hooks / OTel + local session files |
| OpenCode | any | Native v2 session/context API through the installed CLI |
| Antigravity CLI (`agy`) | Google AI Pro | Passive native JSONL transcripts |
| Gentle AI / Gentle Shell | n/a (configurator / Pi workspace) | Visible through the agents it configures |

## Status

Native request/response observation is wired into Thread alongside hooks and local sessions.
Synthetic integration checks pass; live desktop acceptance remains pending.
See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and
[docs/RESEARCH.md](docs/RESEARCH.md) for what is known (and not yet verified) about each agent.

## Run it

Requirements: Rust 1.99+, `cargo install tauri-cli --locked`, MSVC Build Tools, WebView2.

```powershell
cargo tauri dev        # run in development
cargo tauri build      # produce the installer
cd src-tauri; cargo test
```

The app starts a collector on `127.0.0.1:47821` (loopback only).

## Connect Claude Code (opt-in)

Agent Radar never edits your agent configuration. To connect Claude Code, merge the `hooks`
block from [docs/claude-code-hooks.json](docs/claude-code-hooks.json) into
`~/.claude/settings.json` (back the file up first). It uses Claude Code's `type: "http"` hooks,
so no script is needed. If Agent Radar is closed the hook fails non-blocking and Claude Code
carries on normally (default `onFailure: "continue"`).

Prompt text is never stored; tool rows show only the tool name plus a short detail
(shell command or file path), truncated to 160 characters.

## Gentle Shell (Codex, Claude and Gemini models)

Gentle Shell writes every session as a JSONL file under `~/.gentle-shell/agent/sessions` (and
`gentle-agents/sessions` for sub-agents). Agent Radar watches those folders, so nothing needs to be
installed or configured. The model provider decides which card an event goes to:

| Provider in the session | Card |
|---|---|
| `openai-codex` | Codex |
| `claude-bridge` | Claude Code |
| `google` | Antigravity |

Events carry "via Gentle Shell" in the Thread view. Prompt text and tool output are never stored;
assistant text only appears with **Show text**. Gentle Shell writes an assistant message when
the response is complete, so a model call shows as "thinking" from your prompt (or the last tool
result) until the reply lands, and a tool shows as running from the moment its call is written.
Set `AGENT_RADAR_GENTLE_SHELL_DIR` to watch a different folder.

## Native OpenCode and Antigravity activity

Start Radar, then use your normal CLI sessions; no app-owned launcher or hooks are needed.
Existing history is baselined, not replayed. Newly observed prompts and completed replies reach
Thread through the same in-memory store and `agent-event` channel as Claude/Codex.
**Show text** is off by default and gates prompt/reply text in Rust on every emission;
thinking/system text is never forwarded. Turning it off does not erase previously captured text.

- **OpenCode 2.0.32**: polls native session/context records, preserving provider/model IDs and
  available tokens. Aggregate reported costs remain separate, never added to activity totals.
  See [OpenCode activity](docs/opencode-activity.md) for polling bounds and reconnect losses.
- **agy 1.4.12**: follows native transcripts under `~/.gemini/antigravity-cli/brain`.
  Shows prompts, completed planner replies and tool **requests**, not verified tool completions.
  This schema has no model IDs, costs, quota or parent links; none are guessed.
  See [Antigravity activity](docs/agy-activity.md) for overrides and limits.

## What the Thread screen adds up

- **Today** (strip on top): turns, time the agents spent working, tools run and how many failed, plus
  how the working time splits between agents. Counters are kept by the app since it opened ("since 00:28"),
  not stored on disk.
- **Attention** (right column): the things worth a look, newest first and with "needs you" on top.
  Tools that failed in the last 30 minutes, agents waiting for you, and commands still running after
  2 minutes. Click one to jump to its chat; a failed tool unfolds so you see which one it was.
- **Limits** (right column): each window with a forecast. Short windows use the burn rate of the last
  30 minutes of readings; otherwise the average pace since the window started. It says either
  "On pace for ~63% by reset" or "At this pace you hit 100% in 1h 33m". The first reading after startup has no history, so it uses the average pace.

## Orchestrators and sub-agents

Thread nests Claude sub-agents under their observed session, keeping the orchestrator's model
separate from each child's model. Each child has a labeled, collapsible branch (open by default);
parallel children keep separate identities. This is session ownership, not a guessed parent turn.
See [Thread hierarchy](docs/thread-hierarchy.md) for evidence boundaries and checks.

- **Claude Code**: hooks that fire inside a sub-agent carry its id and kind, and the app follows the
  sub-agent transcripts (`<session>/subagents/agent-<id>.jsonl`), so you see each sub-agent model, its
  "thinking" state and its text. Parallel sub-agents are kept apart by id.
- **Gentle Shell**: every session under `gentle-agents/sessions` is a sub-agent. The files do not name
  their orchestrator, so they remain separate branches labeled **Parent not observed**, identified
  by their own session IDs. Claude children with no observed root receive the same warning.
  Missing Claude child IDs are labeled **Identity unavailable** and never merged into the root.
- **Today** adds **Model time**: how long each model spent generating. Exact for Gentle Shell (the
  session reports it); approximate for Claude Code (from "call started" to the first thing it produced).
- **Attention** does not flag a sub-agent that is simply taking long; failures and "needs you" still count.

## Plan usage (5-hour and weekly limits)

Open **Usage** in the header; the Thread view also lists it under the agents. Windows near the limit
turn amber from 70 % and red with "!" from 90 %.

| Source | How | Needs |
|---|---|---|
| **Codex** | Asks your own `codex app-server` (`account/rateLimits/read`), once a minute, over one long-lived process that is stopped when the app closes. | Nothing: it uses the Codex login you already have. |
| **Claude Code** | Claude Code passes `rate_limits` to a status line command. | Opt-in, see below. Limits may appear after an API response; some payloads contain none. |
| **OpenCode** | Local `opencode stats --json --cost --models --days 0 --limit 5` at startup and every minute: daily totals, model steps/tokens and reported cost, not subscription billing. Quota not exposed. | OpenCode CLI on PATH; verified with 2.0.32. See [OpenCode statistics](docs/opencode-usage.md). |
| **Antigravity** | Passive request/reply activity is available; quota and cost remain unavailable, not zero. | Native agy transcripts; see [activity](docs/agy-activity.md). |

Agent Radar never reads or stores credentials. Codex usage is the account total, so it includes what
you send through Gentle Shell as long as it uses the same ChatGPT account.

### Connect Claude usage (opt-in)

Add [docs/claude-statusline.json](docs/claude-statusline.json) to `~/.claude/settings.json` (back it
up first; adjust the path if you moved the repo). It runs `scripts/claude-statusline.mjs`, which forwards
Claude Code's status line JSON to the local collector and prints a short line such as
`5h 37% · wk 12%` in Claude Code. A custom status line replaces some footer hints in Claude Code.
The script never fails: with Agent Radar closed it just prints the line.

The Usage popup and Thread Limits rail distinguish waiting for a status line from
receiving one without quota limits. Received quota shows used/remaining percentages
and its report timestamp; later payloads without limits retain that snapshot, not a
fresh quota estimate. Starting Radar alone cannot fetch Claude limits. See
[Claude usage](docs/claude-usage.md) for connection states and checks.

## Views

Switch from the header; your choice is remembered. Light and dark themes are available.

| View | What it is for |
|---|---|
| **Thread** (default) | One conversation mixing every agent. What the model says is set in serif; tools are folded into a chip such as "4 tools · 38 s" (click to unfold). Running work shows as a live chip with a timer, a permission request as an amber block, and a rail on the right keeps each agent's state. |
| **Columns** | One column per agent. Serif for what the model says, mono for what it does, the running item pinned at the bottom. Agents with no signal shrink. |
| **Glass** | A small floating panel in its own window: transparent, borderless and always on top, in the top-right corner. A pill shows one dot per agent and the most relevant sentence; hover (or click) opens the full list. A short notice appears when an agent needs you. "Open full view" closes it and brings the main window back. |

The Glass look is a translucent surface drawn by the page. Windows can only blur behind rectangular windows, so there is no real desktop blur behind the rounded pill.

Fonts are bundled in `ui/fonts` (Instrument Sans, Source Serif 4, Geist Mono;
all SIL Open Font License) so the app works offline.

## What you see live

- **Running now**: each agent card lists the tools and subagents currently running, with a live
  elapsed timer, plus a "thinking" line while a model call is in progress.
- **What you asked and what the model writes**: each turn can show your prompt as one short line
  (click it to read the whole text, capped at 4000 characters) and the assistant text as soon as each
  block is completed. Off by default; turn on **Show text** in the header. The text is filtered in the Rust backend, so
  it never reaches the UI while the switch is off. It stays in memory and is never written to disk.
- **Limit**: Claude Code does not expose a token-by-token stream for interactive sessions, so text
  shows up block by block (as written to its transcript), not character by character.
  Typing-level streaming would need an embedded terminal (PTY) or OpenCode's event stream.

How it works: hook payloads carry a `transcript_path`; the app follows that file as it grows
(`src-tauri/src/tailer.rs`) and reads `api-request` lines (a model call started) and assistant
`text` blocks. Only `.jsonl` files under `~/.claude/projects` (or `$CLAUDE_CONFIG_DIR/projects`) are
ever opened, because the path comes from a payload any local process could send.

## Design constraints

- **Desktop app** built with Tauri 2 (Rust backend, web UI in the system WebView2). Chosen over
  Electron for lower idle memory and disk footprint, since the app stays open all day.
  Toolchain: Rust 1.99+, `tauri-cli` 2.x, MSVC Build Tools, Node for the UI.
- **No traffic proxy.** Subscription logins generally cannot be redirected to a custom base URL,
  so observation relies on hooks, event streams and local files instead.
- **Local only.** No telemetry leaves the machine. Prompt text is opt-in.
- **Read-only adapters.** The app observes agents; it never changes how they run, except for
  installing opt-in hook entries in their config files (with backup).

## Key Learnings

- Native activity and aggregate usage are distinct evidence; neither establishes subscription quota.
- Synthetic Rust-watcher → shared store/emitter → public Thread tests cover privacy and isolation;
  they do not substitute for live CLI/WebView acceptance.

## Roadmap

1. MVP: collector + unified event model + live timeline UI.
2. Adapters in this order: Claude Code, OpenCode, Codex, then `agy`.
3. Per-agent status cards (active / idle / waiting for permission), durations, token usage when available.
4. Tray icon + notifications when an agent finishes or needs input.
5. Session history (SQLite).
