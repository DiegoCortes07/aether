# Handoff to Codex: session cards, Ask-about-card and persistent terminals

Read this file fully, then `odd/tasks/session-cards-terminals.md` (specs S1-S7 with the user's exact words, contracts C1-C3, tasks, log), `docs/session-cards.md` and `docs/terminal-host.md`. Answer the user in Spanish; code, comments, docs and UI copy in English.

## Ground rules (do not skip)
- Repo: `C:\Users\diego\agent-radar`, branch `feat/provider-metrics-agent-tree`. The working tree has ~40 uncommitted entries: the user's own earlier unfinished work (README, model.rs, pi_*.rs, app.js, tests...) mixed with this feature. **Nothing of this feature is committed.** Never run `git checkout/stash/reset/clean`, never reformat whole files, never commit unless the user explicitly asks how to slice commits.
- Builds are offline after the one-time portable-pty fetch: `cargo test --offline` (in `src-tauri`) and `node --test ui/*.test.cjs` (repo root). Do not add crates without asking.
- Test-first for every behaviour change (observe RED, then GREEN). Keep test scratch in the system temp dir, never in the repo. Never launch a model, Gentle Shell or a real host against the user's real `%LOCALAPPDATA%\agent-radar\terminal-host` from tests (use `AGENT_RADAR_TERMINAL_DIR`).
- Untrusted text (model answers, terminal metadata, event text) reaches the DOM only through `textContent` / the `el()` helper in `ui/app.js`.
- Desktop delivery: the shortcut `C:\Users\diego\OneDrive\Escritorio\Agent Radar.lnk` points to `src-tauri\target\release-build\release\agent-radar.exe`. Procedure used so far: back up the exe to `.tmp/radar-desktop-update/agent-radar.before-<tag>.<timestamp>.exe` (record SHA256), close Radar gracefully (`CloseMainWindow`), run `cargo tauri build --no-bundle --ci -- --offline` with `CARGO_TARGET_DIR=C:/Users/diego/agent-radar/src-tauri/target/release-build`, reopen through the shortcut and check the process responds and `http://127.0.0.1:47821/health` says `ok`.

## State at handoff (verified 2026-11-02)
- UI suite 117/117 pass. Rust: 207 lib (2 ignored live tests) + 1 native_activity + 2 terminal_host integration tests pass. No warnings.
- Done, uncommitted:
  - T1 session cards in Thread and Columns (`.scard`, zones Sent / Response / Sub-agents / Files, finished cards move down, C3 `registerCardAction`).
  - T2 terminal host (`src-tauri/src/terminal/*`, `agent-radar.exe --terminal-host` run from a copied exe, 127.0.0.1 + token in `host.json`, portable-pty 0.9 ConPTY, per-session job object, 1 MiB scrollback, sessions survive Radar closing).
  - T3 Ask about a card (assistant `session` / `actorId` / `includeTerminal`, presets, card mode in the Assistant).
  - T4 terminal inside the app (`#terminals` dock, "New Gentle Shell", `#term-view` with vendored xterm.js 6.0.0 in `ui/vendor/xterm`, "Terminal" card action, `.as-term` checkbox, `term_host_running`, `term_sessions`).
  - T5 history replay of hosted Gentle Shell sessions after Radar restarts (`PiWatcher::replay_history`, wired in lib.rs).
- Earlier feature already delivered in the current desktop exe: AGY project assistant (`docs/assistant.md`, `odd/tasks/agy-project-assistant.md`).

## What is left, in order
1. **Independent verification (T6).** Risk items: 2 security (host token, allowlist, cwd checks, the new token-less TCP probe in `term_host_running`), 3 contracts (new commands `term_sessions`/`term_host_running`, request field `includeTerminal`, C3 card fields `source`/`actorId`), 4 concurrency (host threads/locks, ordered terminal writes), 5 dependency + detached background process. Use a fresh reviewer that reads the whole feature doc, probes in a `mktemp -d` scratch copy, and reports blockers vs advisories. One correction batch for blockers, then one recheck limited to them.
2. **Fix the known gaps found so far:**
   - History replay only covers session files the Pi watcher follows (modified within its 30-minute active window, `ACTIVE_WINDOW_MS` in `pi_watcher.rs`). A hosted session idle for longer gets no history back. Fix: always follow files whose session id is in the replay set, regardless of the window.
   - Assumption not yet verified live: with `gentle-shell -- --session-id <uuid>` the Pi session file is `<timestamp>_<uuid>.jsonl` and its header id equals `<uuid>` (the linkage between a terminal and its card depends on it). Verify after the first real prompt; if Pi names the file differently, `stem_session` in `pi_watcher.rs` and the card link need adjusting.
   - Stale `host.json` whose port was taken by another program makes `term_host_running` report true (rare); the next call fails auth and starts a new host.
   - A process started by the child in the instant before job assignment could escape the job (child not created suspended).
   - Claude `subagent.start` events without `actorId` produce an extra "Identity unavailable" sub-agent card next to the real one (pre-existing grouping by actor key; seen in tests).
   - Gentle Shell children on another provider appear in their own Columns column and inside the parent card (writer note).
3. **Real-window checks (only possible in the running app):** xterm rendering/fonts, focus, copy/paste, IME, whether the resize nudge makes Gentle Shell redraw, the default 120x32 spawn size, both themes, cards layout in Thread and Columns.
4. **Rebuild and deliver** (procedure above), then an end-to-end check with the user: start a Gentle Shell from the dock, send a prompt, see its card (prompt, response, sub-agents), use Ask (with "Include the last lines of its terminal"), close Radar, reopen, confirm the session is still alive in the dock, the terminal snapshot comes back and the card history is replayed.
5. **Commit strategy:** ask the user how to separate this feature from their earlier uncommitted work before any commit.
6. **Later (S7, not started):** create tasks for Codex, Claude Code, Antigravity and OpenCode from Radar using the same host: add allowlist entries in `src-tauri/src/terminal/` with a session-id link per CLI (Claude supports `--session-id <uuid>`; check the others), plus their cards.

## Facts that save time
- Gentle Shell inside ConPTY takes ~30-50 s to show its UI; ConPTY's first `ESC[6n` must be answered (the host does it).
- Tauri 2: two `#[tauri::command]` functions with the same name anywhere in the crate fail to compile (crate-level macro names).
- UI test fake DOMs only support `.class` selectors and `className`; `classList.add` is a no-op in some harnesses; `scrollIntoView/scrollTo/focus` throw in thread-tree tests.
- Git Bash rewrites `/d /c` style arguments: set `MSYS_NO_PATHCONV=1` when testing CLIs by hand.
- `agy` restricted assistant: custom agent with `tools: []` in the Radar-owned folder; `--json-schema` must not be used with it.
