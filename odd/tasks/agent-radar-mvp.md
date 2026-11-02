# agent-radar-mvp
Objective: Tauri 2 desktop app (collector + live timeline) with a Claude Code adapter.
Branch: main (new repo, no PRs yet). Delivery: ask-on-risk. Test runner: `cargo test` (src-tauri).

## Specs
- S1: Desktop app built with Tauri 2 (Rust backend, static web UI, no bundler). User: "prefiero algo totalmente del escritorio", "seria mas eficiente en rust verdad? instalame lo necesario".
- S2: Local collector bound to 127.0.0.1 only; no proxy (user uses subscriptions only: ChatGPT Plus, Claude Pro, Google AI Pro).
- S3: Unified event model `AgentEvent` per docs/ARCHITECTURE.md (agent, sessionId, project, ts, kind, model, tool, status, durationMs, tokens, raw).
- S4: Claude Code adapter: normalizes Claude hook JSON (HTTP hooks POST to the collector) into `AgentEvent`. Prompt text is NOT stored by default (opt-in).
- S5: Live UI: one status card per agent (active / idle / waiting for permission) and a real-time timeline of events; shows what ran, when, and the outcome.
- S6: The app never edits agent config files automatically; a documented opt-in snippet is provided for `~/.claude/settings.json`.
- S7 (assumption): later slices add OpenCode (SSE), Codex (notify/OTel), agy (hooks/JSONL), SQLite history, tray. Not in this slice.

## Tasks
- T1 (S1,S3): Tauri scaffold + event model + ring buffer — inline — done (store tests green)
- T2 (S2,S4): collector HTTP server + Claude adapter with tests — inline — done (RED: 9 failed/7 passed; GREEN: 16 passed)
- T3 (S5): live UI (cards + timeline) wired to Tauri events — inline — done (verified in isolated browser with mocked Tauri API: states, pause, filters, dedupe, 0 console errors)
- T4 (S6): docs for hook snippet + end-to-end check with simulated hook POSTs — inline — done (real app collector answered 200 to 5 simulated hooks; 400 on invalid JSON)

Route declaration: all inline; no Writer trigger (units are sequential and dependent).

## Log
- L1 (2026-11-01, user): "Empieza" — after: "Siguiente paso: crear el proyecto Tauri dentro del repo, con una ventana, el colector local y la línea de tiempo en vivo. Después haría el adaptador de Claude Code."
- L2: Verified from Claude Code docs that `type: "http"` hooks POST the event JSON to a URL, so no hook script is needed. Failure is non-blocking by default (`onFailure: "continue"`).
- L3: Engram mirror pending: mem_save failed with ambiguous_project (server cwd is C:Usersdiego with several repos); local file is the source of truth.
- L4: Not verified: the real Tauri window rendering (a native-window screenshot was not taken), and real Claude Code hooks (snippet not installed into ~/.claude/settings.json by design, S6).
