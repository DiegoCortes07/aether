# Console-first terminals

Objective: open a real console inside Agent Radar (with Tab completion for `cd` and friends); when the user runs `claude`, `codex`, `opencode` or `agy` in it, that agent runs inside the console and its card is linked to it.
Branch: main (pushed baseline `bb0b2af`, Enter fix `7d52f76`). Delivery: work-unit commits on main as the user asked for commits there; push only when asked.
Test runners: `node --test ui/*.test.cjs` (repo root), `cargo test --offline` (in `src-tauri`).

## Specs
- S1. "me permita abrir una consola" — a new terminal program `shell` ("Consola") that starts Windows PowerShell in a chosen folder, from the existing terminal dock, as the default choice.
- S2. "OJALA si se pudiera, con autocompletado (no necesito mucho, solo cd (que te muestre las carpetas que se puede acceder, o otros que sean interesantes y plausibles))" — Tab shows a completion menu (PSReadLine `MenuComplete`); history prediction when the installed PSReadLine supports it.
- S3. "en el momento que yo haga (desde esta terminal creada en la app) una llamada a un agente como codex, claude code, agy, opencode, se cree aqui dentro esa terminal" — running `claude`, `codex`, `opencode` or `agy` in the console is reported to the host (marker in the window title: `radar|start|<agent>|<cwd>` and `radar|end|<agent>`); the host keeps the runs of each console; Radar links the card of the new agent session to the console only when the match is unique (same agent, started after the marker, same folder when the event has one, not linked elsewhere). Ambiguous = not linked.
- S4. A linked card gets the usual Terminal / Hablar / "Terminal" actions through the existing `linkedSessionId`; the link ends with the agent run (never write into a shell that no longer runs the agent).
- S5. "aun no se arregla del todo lo de darle a enter y que automaticamente se envie el mensaje ... escribiendo mucho texto y luego al darle a enter, que no pase nada" — done in `7d52f76` (Enter waits for the terminal to absorb the text; host reports `idleMs`).
- Non-goals: custom completion engine in the UI; replacing Gentle Shell / Claude / Codex / OpenCode direct launch or "Continuar aquí"; matching by guesswork when ambiguous.

## Tasks
- T1 (S1,S2,S3) host: `shell` program, prelude, title-marker scanner, runs in `SessionInfo.agents`, `link` op, derived `linkedSessionId`. inline. —
- T2 (S3,S4) Radar: periodic unique-match linking (`term_link` via client), pure matcher with tests. inline. —
- T3 (S1,S2) UI: "Abrir una consola" default, running-agent chip in the dock, tests, docs. inline. —

## Log
- L1 (2026-11-02, verbatim): "ahora mismo no me gusta la manera de crear terminales, me gustaria que sea este el flujo; me permita abrir una consola, y OJALA si se pudiera, con autocompletado (no necesito mucho, solo cd (que te muestre las carpetas que se puede acceder, o otros que sean interesantes  y plausibles)) y desde ahi, en el momento que yo haga (desde esta terminal creada en la app) una llamada a un agente como codex, claude code, agy, opencode, se cree aqui dentro esa terminal, me sigues?"
- Route: all inline (no Writer trigger: units depend on each other). Risk: item 2 (new shell program reachable through the token-protected host) and item 3 (new host op/field, additive).
