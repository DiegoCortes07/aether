# AETHER agent control: dispatch with chosen model/profile, chat control, hide/delete

Objective: AETHER delegates work to agents on the model the user chooses (or AETHER recommends), launches Gentle Shell under a chosen profile, and the whole agent lifecycle (create, query, reply, hide, delete) is controllable from the AETHER chat.
Branch: `feat/aether-agent-control` (from `main` 527aba5). Delivery: work-unit commits on the branch; push/PR/merge are the user's.
Test runner: `cd src-tauri && cargo test --lib <filter>` (test-first: RED, then GREEN).

## Specs

- **S1 — Dispatch fix.** "necesito arreglar el "dispatch" que tiene ahora mismo aether, cuando intenté que delegara trabajo a un agente, falló."
  - The exact failure was not captured. Every refusal path of `dispatch_mission` must name its cause in plain words and what to do, and the likely causes found by exploration (program detection, TUI host refusing spawn) are fixed or reported clearly.
- **S2 — Choose the model.** "Necesito que sea capaz de delegar el trabajo a agentes, a los modelos que yo quiera (o me recomiende), con la version que yo quiera; opus,astra, gemini hydrogen EL QUE SEA SEGUN EL PROVEEDOR y lo que dejamos establecido en recomendaciones."
  - A launch can carry a model and an effort, mapped to each program's own flags (Claude Code, Codex, OpenCode, AGY for the Gemini models, Gentle Shell). Values are validated against a safe character set; the user never supplies a path or free arguments.
  - `recommend_agent` also recommends a model per provider, following `docs/aether-providers.md` and `docs/aether-gentle-shell-profiles.md`.
- **S3 — Gentle Shell profile.** "en gentle shell, que permita eligir el profile con el que se inicializa la terminal, de esa manera, con el profile, tenemos con que modelos va a trabajar"
  - Profiles are read (read-only) from `%LOCALAPPDATA%\gentle-shell\config\gentle-ai\profiles.json`; a launch of Gentle Shell can name one. The profile's orchestrator model and thinking level are passed to that launch only (pi flags); no global Gentle Shell file is written.
- **S4 — Everything from the chat.** "se debe poder contestar todo desde el chat de aether, crear sesiones de agentes, consultar sobre sus estados, contestarles atravez de aether, (con el chat o directamente hablarle)."
  - Chat tools to create an agent session (program, model, effort, profile), to query the state of agents, and to answer an agent (chat text, or talking directly to the agent's terminal).
- **S5 — Hide and delete.** "ademas, de poder borrar agentes (externos (creados en otro lado del pc) o internos (creados en aether)), como tambien ocultarlos, de manera que ya no aparezcan en la vista."
  - Hide: a persisted flag; hidden agents do not appear in the TUI nor the desktop view until shown again.
  - Delete: internal agents are stopped and forgotten by AETHER; external agents are removed from AETHER's stored data and hidden. Delete never removes another tool's files (transcripts, configuration) and never kills a process AETHER did not start without the user's confirmation. (Interpretation of "borrar" for external agents; to be confirmed by the user.)

## Tasks

- [x] **T1** (S2) — Launch spec: model/effort per program in the terminal protocol (Gemini models run through AGY, which already lists them). New host operation `spawn_launch`, so an older host rejects (reported as `host_outdated`) instead of ignoring the choice. Inline. Commit: see log.
- [x] **T2** (S3) — Gentle Shell profile reader and launch with a profile (`LaunchOptions.profile`, resolved by the host from profiles.json). Worker. Commit: pending.
- [x] **T3b** (S1, S4) — The TUI chat hosts agents: its `Terminals` talks to the shared terminal host through `TerminalClient` instead of refusing with `NO_HOST` (agents are driven from the chat: list, tail, write, stop, start). Worker. Commit: pending.
- [x] **T3** (S1, S2) — `start_agent`/`dispatch_mission`/`recommend_agent` accept model/profile, recommend a model, name every refusal cause. Inline, test-first. Commit: pending.
- [x] **T4** (S4) — Chat tools: create session, agent states, answer an agent; prompt + docs. Inline, test-first. Commit: pending.
- [x] **T5** (S5) — Hide/delete agents: data layer + TUI/UI filters (worker); chat tools for them are wired inline in T4. Commit: pending.
- [x] **T7** (S3) — Per-launch Gentle Shell extension (`-e`) that binds the FULL saved profile to that session only, so subagents follow it. AETHER writes a one-shot handoff keyed by session id and ships the extension embedded. Worker. Commit: pending.
- [x] **T6** (all) — Docs, full test run, closing report. Commit: pending.

## Log

- L1 (user, verbatim): "trabaja en una rama aparte, necesito arreglar el "dispatch" que tiene ahora mismo aether, cuando intenté que delegara trabajo a un agente, falló. Necesito que sea capaz de delegar el trabajo a agentes, a los modelos que yo quiera (o me recomiende), con la version que yo quiera; opus,astra, gemini hydrogen EL QUE SEA SEGUN EL PROVEEDOR y lo que dejamos establecido en recomendaciones. Y, importante; en gentle shell, que permita eligir el profile con el que se inicializa la terminal, de esa manera, con el profile, tenemos con que modelos va a trabajar, considera eso tambien; considera que se debe poder contestar todo desde el chat de aether, crear sesiones de agentes, consultar sobre sus estados, contestarles atravez de aether, (con el chat o directamente hablarle). ademas, de poder borrar agentes (externos (creados en otro lado del pc) o internos (creados en aether)), como tambien ocultarlos, de manera que ya no aparezcan en la vista."
- L2 (finding): the TUI chat cannot start agents at all (`tui/assistant.rs` `PathTerminals::spawn_refusal` -> "Esta terminal no aloja agentes: inícialos desde Radar de escritorio"). Probable cause of the failed dispatch (S1); new task T3b below.
- L3 (T5 report, open gaps): `ui/app.js` must re-fetch/drop the session after `hide_agent`; no delete button or "show hidden" list in the desktop UI; the TUI chat should call `memory.attach_hidden(&events.hidden())`; chat tools for hide/unhide/delete/list-hidden are wired in T4 after T3 (same file `aether.rs`). Delete of an internal agent = `term_kill` + `term_forget` + `Memory::delete_agent`.
- L4: `aether::workspace` and `aether::tests::first_request_*` failures (17) are environmental: the sandbox redirects TEMP into AppData, which the workspace-root test forbids; no `src/aether` change in T1-T5.
- L5 (user, verbatim): "vale, eso es lo que quiero, poder utilizar mis profiles con los subagentes, sino, no tiene sentido, habrá alguna manera de integrar una extension dentro de gentle shell para hacer esto?" — S3 is reinterpreted: the profile must govern the subagents too, not only the orchestrator. Exploration: no `/gentle:profiles use`; the viable route is appending the documented `gentle-pi.session-profile/v1` record from a per-launch extension (`-e`). T7.
- L6 (closing): commits T1 d87358e, T2 23c55dd (+516ebdc), T3b b29aabf, T5 d4bdacf, T3 8c6729e/a5fb7bd, T7 2464d0b, T4 ac7dddf/8d641a3, T6 (hidden-agent leaks) last commit. Final run: `cargo test --lib` 3189 passed, 18 failed = the 17 environmental ones (TEMP redirected into AppData) + `observer::build_id`, which passes (5/5) after `touch build.rs` (stale compile-time id). `node --test ui/*.test.cjs scripts/aether-profile-extension.test.cjs`: 756 tests, 744 pass, 0 fail, 12 skipped. `cargo check --all-targets` clean. NOT verified: a real dispatch from the TUI chat, a real `gentle-shell -e` start, and a real subagent running on the profile's models (user to try). `cargo test --test tui_process` did not run (aether-tui.exe locked).
