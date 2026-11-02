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
- S8: User: "yo quiero ver mientras ESTÁ ejecutandose, casi que no me sirve cuando terminó (que si es importante, pero quiero ver cuando se ejecutan)". Show live: what is running now (with elapsed timer), when the model is generating, and what each agent writes as soon as each block completes.
- S9: Message text is shown only when the user turns on "Show message text" (default off, text filtered in Rust before reaching the UI). Transcript paths from hook payloads are only read if they are .jsonl files under the Claude projects dir.
- S10 (limit, stated to user): Claude Code interactive sessions expose no token-by-token stream; transcript blocks appear when each block completes. True typing-level streaming needs an embedded terminal (PTY) or OpenCode SSE.
- S11: User: "Me gusta la opcion que me dejaste recomendada, pero las demas no se veian mal, podrias dejarlas como opciones para cambiar como veo el accionar?" Four switchable views, default C: (C) one column per agent: serif = what the model says, mono = what it does, running item pinned at the bottom, idle columns shrink; (A) time lanes: one lane per agent, running bars grow live, click a bar for detail; (B) departures board: one big row per agent with a big "now" sentence, timer and 5-minute activity sparkline, history in a drawer; (D) compact always-on-top mini panel, one line per agent. View choice is remembered.
- S12 (assumptions): light theme by default with a dark variant; fonts bundled locally (no CDN); colour identifies the agent, state is shown by shape/motion. Compact mode expands by click, not by hover.
- S13: User: "sii, me encanta el 05 y 06, están muy bonitas". Add Thread (design 05, default view) and Glass (design 06, replaces Compact: floating always-on-top panel in its own window, hover to expand, notice when an agent needs you). Columns, Lanes and Board stay.
- S14 (limit, stated to user): no native desktop blur (Windows only blurs rectangular windows); the glass is a translucent surface drawn by the page.

## Tasks
- T1 (S1,S3): Tauri scaffold + event model + ring buffer — inline — done (store tests green)
- T2 (S2,S4): collector HTTP server + Claude adapter with tests — inline — done (RED: 9 failed/7 passed; GREEN: 16 passed)
- T3 (S5): live UI (cards + timeline) wired to Tauri events — inline — done (verified in isolated browser with mocked Tauri API: states, pause, filters, dedupe, 0 console errors)
- T4 (S6): docs for hook snippet + end-to-end check with simulated hook POSTs — inline — done (real app collector answered 200 to 5 simulated hooks; 400 on invalid JSON)
- T5 (S8,S9): transcript tailer + parser (api-request => model.call, assistant text => message), path allowlist, capture-text flag — inline — done (parser RED: 5 failed/2 passed, then GREEN; 33 tests pass; parser run on a real 907-line transcript: 78 model calls, 38 messages, counts only)
- T6 (S8,S9): live UI: running-now timers per card, thinking state, message rows, Show-message-text toggle — inline — done (verified in isolated browser with mocked Tauri API; 0 console errors)
- T7 (S11,S12): design system + bundled fonts + view switcher + view C (columns) — inline — done (verified in isolated browser, light+dark, 0 console errors)
- T8 (S11): views A (lanes), B (board), D (compact, Rust set_compact command) — inline — done (UI verified with mocked Tauri API; Rust command compiles, window behaviour NOT verified on the real window)
- T9 (S13): Thread view + Glass window (Rust set_compact/fit_glass, transparent always-on-top window, window-event handler) — inline — done (35 tests; UI verified in isolated browser; Glass verified in the REAL app: window 440x76 topmost, 440x418 expanded, 440x155 with notice, auto-hide, close restores main)

Route declaration: all inline; no Writer trigger (units are sequential and dependent).

## Log
- L1 (2026-11-01, user): "Empieza" — after: "Siguiente paso: crear el proyecto Tauri dentro del repo, con una ventana, el colector local y la línea de tiempo en vivo. Después haría el adaptador de Claude Code."
- L2: Verified from Claude Code docs that `type: "http"` hooks POST the event JSON to a URL, so no hook script is needed. Failure is non-blocking by default (`onFailure: "continue"`).
- L3: Engram mirror pending: mem_save failed with ambiguous_project (server cwd is C:Usersdiego with several repos); local file is the source of truth.
- L4: Not verified: the real Tauri window rendering (a native-window screenshot was not taken), and real Claude Code hooks (snippet not installed into ~/.claude/settings.json by design, S6).
- L5 (2026-11-02, user): "dale, comienza con claude, pero lo que no me queda del todo claro aún, yo quiero ver mientras ESTÁ ejecutandose, casi que no me sirve cuando terminó (que si es importante, pero quiero ver cuando se ejecutan)"
- L6: Verified on installed Claude Code 2.1.316 (structure only): transcript JSONL writes one line per content block as it completes (thinking/text/tool_use, separate timestamps) and an `api-request` line (params.model, querySource) when a model call starts. api-request is an internal line and may change between versions: best-effort.
- L7: Not verified: the real Tauri window with real hooks firing (needs a new Claude Code session while the app runs). Tailer/collector flow is covered in-process by tests. Tailer tests were written together with the implementation, not RED-first.
- L8 (2026-11-02, user): "Me gusta la opcion que me dejaste recomendada, pero las demas no se veian mal, podrias dejarlas como opciones para cambiar como veo el accionar?"
- L9: Found while testing: redraw scheduled with requestAnimationFrame stalled when the window was hidden (rAF pauses), leaving a stale flag; replaced by a 40ms timer. Not verified: real Tauri window, set_compact resizing/always-on-top, and the layout with real events.
- L10 (2026-11-02, user): asked for design ideas as images with different palettes and ways to show information, because there is too much on screen. Six mockups in docs/design-ideas (HTML + PNG), published as a private artifact gallery. No app code changed. Note: no skill named claude-design exists; used frontend-design.
- L11 (2026-11-02, user): "sii, me encanta el 05 y 06, están muy bonitas"
- L12: Real-window check done with a temporary local debug port on the app WebView2 (removed afterwards) plus read-only window enumeration; no screen captures. Not verified: Thread with real events in the real window, native look of the transparent window (only sizes/flags checked), dragging the borderless window (permission added, not exercised).
