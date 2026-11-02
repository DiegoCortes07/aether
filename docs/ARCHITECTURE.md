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

## Why no proxy

All agents are used with subscription logins (ChatGPT Plus, Claude Pro, Google AI Pro).
These flows do not reliably support overriding the API base URL, so a MITM/proxy approach is
fragile and may violate terms. Hooks, event streams and local files are used instead.

## Known limits

- Hooks report tool activity, not always the raw model request. `model.call` is best-effort.
- Subagent lifecycle visibility varies per agent (`agy` reportedly lacks subagent hooks).
- Gentle AI is not an agent; its orchestration shows up as subagent/tool events of the host agent.
