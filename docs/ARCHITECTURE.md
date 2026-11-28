# Architecture

```
 Claude Code ──hook──┐
 Codex ────notify────┤
 OpenCode ──SSE──────┼──> Adapters ──> Collector (Rust, Tauri core) ──> SQLite
 agy ──hook/JSONL────┘        (normalize)        │
                                                   └──Tauri events──> Frontend (live timeline, agent cards)
```

## Unified event model

```ts
interface AgentEvent {
  id: string;            // uuid
  agent: 'claude' | 'codex' | 'opencode' | 'agy';
  sessionId: string;
  project?: string;      // cwd / workspace
  ts: number;            // epoch ms
  kind:
    | 'session.start' | 'session.end'
    | 'prompt'           // opt-in text
    | 'model.call'       // when the agent exposes it
    | 'tool.start' | 'tool.end'
    | 'subagent.start' | 'subagent.end'
    | 'permission.request'
    | 'turn.end' | 'error';
  model?: string;
  tool?: string;
  status?: 'ok' | 'error' | 'pending';
  durationMs?: number;
  tokens?: { input?: number; output?: number; cached?: number };
  raw?: unknown;         // original payload, for debugging
}
```

## Components

- **Collector**: local HTTP/WebSocket server bound to `127.0.0.1` only. Hook scripts POST events to it.
- **Adapters**: one module per agent. Two kinds:
  - *Push*: the agent calls us (Claude hooks, Codex `notify`, `agy` hooks).
  - *Pull*: we subscribe or watch (OpenCode SSE, transcript file watchers).
- **Store**: SQLite for history; in-memory ring buffer for the live view.
- **UI**: timeline, one card per agent, filters by agent/project/session.

## Harnesses and how each is observed

Five harnesses are observed, all passively (`src-tauri/src/lib.rs` wires them in `setup`). The diagram above predates Pi.

| Harness | Observed through |
|---|---|
| Claude Code | `type: "http"` hooks POSTed to the collector (`POST /hooks/claude`, `collector.rs:5`, normalized in `adapters/claude.rs`) plus a transcript tailer over its projects folder (`tailer.rs`). The tailer follows a transcript a hook names, and once a second scans the projects folder for transcripts created after it started that no hook named (an interactive session or a `claude -p` without hooks, entrypoint `cli` or `sdk-cli`): those are read from their first line, and their prompt, tool calls and turn end come from the transcript, shaped by the same adapter. `sdk-ts` transcripts (Gentle Shell's own Agent SDK sessions) are never taken; Gentle Shell shows them. `PermissionRequest` exists only here. |
| Codex | Polling of rollout files (`codex_watcher.rs`); plan usage from its app-server (`codex_usage.rs`). |
| OpenCode | Polling of its local `GET /api/session` (`opencode_watcher.rs`); SSE is announced by its schema but not connected. |
| Antigravity (`agy`) | Polling of transcripts under `~/.gemini/antigravity-cli/brain` (`agy_watcher.rs`). |
| Pi / Gentle Shell | Scan of its session JSONL files (`pi_watcher.rs`, `pi_session.rs`) plus live frames over the collector (`pi_live.rs`). The event model has no `pi` agent: events land on the card of the underlying provider (`agent_for_provider`, `pi_session.rs:24`). |

Only Claude has an adapter module under `adapters/`; the rest are watchers. Per-capability coverage and its gaps: `docs/adapters.md`.

## Hosted terminals (ConPTY)

`agent-radar.exe --terminal-host` (`terminal/host.rs`) is a windowless process that owns every ConPTY session, so they survive closing the window. It listens on `127.0.0.1:<random>` and accepts only clients with the token from `host.json`. The app copies it to `agent-radar-host-<hash>.exe` (`terminal/client.rs:450`). Agent starts and ends are learned from window-title markers written by a PowerShell prelude (`terminal/console.rs`). Only hosted terminals can be read or written; an external terminal's buffer is not reachable. Details: `docs/terminal-host.md`.

## AETHER

`aether.rs` runs one turn: save the user's words, send world model + conversation to the model, run its tool calls through Rust gates, repeat at most `MAX_STEPS` (20, `aether.rs`). Before the first step, the reads the question itself names run through the same gates (`aether/prefetch.rs`: a file it names, the README of the resolved project, a why-question's commit history, a distinctive name's search, and for a question about an agent its git state and session), so the first step starts from that evidence; a question that has only read for 10 s gets its answer on the next step (`READING_BUDGET`). A reply that is a broken envelope, a line of placeholders, or only announces work is asked once more. No call is dropped in silence: the ones past the six a step runs are named to the model, and an action among them, or one called on the last step, is named in the answer unless it runs later («No se ejecutó: …»). A launch is a call, never a sentence: an answer that announces one (or follows `recommend_agent`) with no `start_agent`/`dispatch_mission` call is not shown; the model is asked once more, and if it still only announces it the answer says no agent was launched. Gates live in `assistant/`: keyword `policy.rs` (a heuristic, not a boundary), per-kind autonomy switches that start off, rationing, audit before every action, and a pending confirmation answered in the user's own words, never decided by the model. Read-only lookups are confined to known folders and exclude a secret-name list (`assistant/lookups.rs`). The engine is `auto` (default), `deepseek` or `agy`, with a one-hop fallback (`assistant/engine.rs:69`). DeepSeek uses the user's key from Windows Credential Manager (`deepseek_balance.rs`); the prompt, including project content AETHER read, leaves the machine to `api.deepseek.com`. AGY uses the local Antigravity session.

## Digest and local store

The digest turns filtered transcripts into masked, bounded evidence (command head, exit code, error excerpt, files modified) via `agent_digest*` and a low-priority feeder (`agent_feed/worker.rs`). **Today it feeds only Claude and Codex** (`worker.rs:79`); Pi, OpenCode and Antigravity are not fed, so `agent_status` has no rows for them ("no data", not zero).

The store is SQLite, `radar_memory.db` (`persistence.rs`). Tables: `project_memory`, `session_records`, `action_audit_log`, `jarvis_settings`, `aether_turns`, `aether_roots`, `agent_digest`, `agent_feed_cursor`. Observation keeps metadata only; AETHER's conversation lives in `aether_turns` until cleared.

## Why no proxy

All agents are used with subscription logins (ChatGPT Plus, Claude Pro, Google AI Pro).
These flows do not reliably support overriding the API base URL, so a MITM/proxy approach is
fragile and may violate terms. Hooks, event streams and local files are used instead.

## Known limits

- Hooks report tool activity, not always the raw model request. `model.call` is best-effort.
- Subagent lifecycle visibility varies per agent (`agy` reportedly lacks subagent hooks).
- Gentle AI is not an agent; its orchestration shows up as subagent/tool events of the host agent.
