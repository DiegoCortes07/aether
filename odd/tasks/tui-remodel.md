# TUI remodel

Objective: a calmer AETHER terminal: the radar as an aligned list, a status bar and key hints that say less, sessions that can be removed from the radar, and no project without an active session.
Branch: `feat/tui-remodel` from `main` @ `569a8a0`. Delivery: `ask-on-risk`, local work-unit commits only; no push/PR authorized.
Runner: `cargo test --lib tui::` (src-tauri), full `cargo test --lib` at the end; scratch TMP/TEMP `C:/Users/diego/Aether-test-temp`.

## Specs

- S1. "no me gusta como se ven los agentes en la parte del radar". Decision (L2): «Lista alineada»: one row per agent under
  its project, in columns (state glyph, agent, model, what it does, since when); the sub-agents summarised as `+N` and
  listed under their session while it, or one of them, is selected. The chosen sample:
  ```text
  ╭ Radar ──────────────────────────────────────────────╮
  │ agent-radar                                         │
  │ ❯ ● ✻ claude        opus-5.5      trabajando     2m │
  │     ├ Explore                     trabajando        │
  │     └ review-risk                 en reposo         │
  │   ◆ ⬡ codex         gpt-5.3    espera permiso    5m │
  │   ○ ❀ gentle-shell  «revisor»     en reposo     18m │
  │                                                     │
  │ voybus                                              │
  │   ● ✦ agy           gemini-3.8    trabajando    <1m │
  │   ○ ✻ claude  +2    sonnet-5.5    en reposo      9m │
  ╰ 2 proyectos · 5 sesiones ───────────────────────────╯
  ```
  Assumption: the keys, the selection, folding, the filter, the mouse and the detail panel keep working on the same lines.
- S2. "esto se ve con demasiada info: AETHER │ agy · gemini-3.8-flash-high │ 3 sesiones · 1 agente alojado   • 1 sin leer  │ Claude 28% · Codex 66% · Antigravity 100% · DeepSeek $2.55."
  Assumption: what another panel already says leaves the bar (the provider · model is the AETHER panel's title, the
  sessions are the radar's border, the quotas are the «Cuotas» panel); what needs the user stays (PLAN, a service that
  is not well, «avisos», «sin leer») and a quota only while it runs low.
- S3. "y tambien:    i  escribir  Esc  Radar  Ctrl+X  cancelar  PgUp/Dn  desplazar │ […]  INPUT  ❯ escribe a AETHER  Enter  envía   Shift+Enter  línea   ↑  historial   Ctrl+R  buscar   Esc  radar   F1  ayuda"
  Assumption: one row of key hints, not two, and fewer keys on it; every key still works and stays in the help window.
- S4. "permite borrar sesiones del radar, ahora mismo no veo ninguna accion para borrarlo."
  Assumption: `d` removes the selected row whatever it is: an observed session is hidden (AETHER's `hide_agent`: reversible,
  nothing erased, no process touched), an ended hosted terminal is forgotten as before (`/forget`), an alive hosted one
  is closed first (`/stop`, AETHER asks «sí»). The key is on the radar's key bar.
- S5. "Si un proyecto no tiene una sesion activa de cualquier agente, no tiene sentido mostrar el proyecto."
  Decision (L2): «Abierta o reciente»: "Activa = trabajando, ejecutando una herramienta, esperando tu permiso, con error
  sin atender, terminal alojada viva, o en reposo desde hace menos de 30 min. Un proyecto donde todo lleva más de 30 min
  en reposo o solo quedan terminales cerradas desaparece."

## Tasks

- [x] T1 | S5 | inline | done | A project is listed only while one of its sessions is active (`tree::in_active_projects`, `radar::keeps_project`). RED: the three new tests failed to compile before the code; three pinned tests of a closed terminal alone in its project changed with the rule (L4). tui:: 1198 passed | commit: 18308df
- [x] T2 | S1 | inline | done | The radar panel draws the aligned list (`roster.rs`) in place of the sky; legend, mouse and docs follow. 13 roster tests, 22 pinned tests of the sky's look rewritten for the list; rendered preview checked in a browser (L5). tui:: 1198 passed | commit: 5bceee6
- [x] T3 | S2 | inline | done | The status bar says less: no engine label, no hosted-agent count, a quota only from 30 % left down. tui:: 1199 passed | commit: aca5318
- [x] T4 | S3 | inline | done | One row of key hints, with fewer keys: the AETHER panel's footer lists none, `BAR_RADAR` and `BAR_ENTRADA` are short. tui:: 1199 passed | commit: 9662ecc
- [ ] T5 | S4 | inline | pending | `d` removes any row of the radar; `/hide`, `/unhide`.

Route evidence: one parent session, units that share `tui.rs`, `shortcuts.rs` and the pinned tests (not independent), so no
writer trigger holds. Forecast: about 1 100 authored changed lines (the sky and its tests are replaced), over the 400-line
budget: one commit per task on this branch.

## Log

- L1 (2026-11-17) user request, verbatim:
  "puedes remodelar el diseño de la tui? no me gusta como se ven los agentes en la parte del radar, además, esto se ve con
  demasiada info: AETHER │ agy · gemini-3.8-flash-high │ 3 sesiones · 1 agente alojado   • 1 sin leer  │ Claude 28% · Codex 66% · Antigravity 100% · DeepSeek $2.55.

  y tambien:    i  escribir  Esc  Radar  Ctrl+X  cancelar  PgUp/Dn  desplazar │
  ╰──────────────────────────────────────────────────────────╯╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
   INPUT  ❯ escribe a AETHER                                                                        Enter  envía   Shift+Enter  línea   ↑  historial   Ctrl+R  buscar   Esc  radar   F1  ayuda

  y además, permite borrar sesiones del radar, ahora mismo no veo ninguna accion para borrarlo. Si un proyecto no tiene una sesion activa de cualquier agente, no tiene sentido mostrar el proyecto."
- L2 (2026-11-17) the user's answers to two questions: the radar's look = «Lista alineada (Recomendado)» (sample in S1);
  what an active session is = «Abierta o reciente (Recomendado)» (wording in S5).
- L3 (2026-11-17) exploration: the radar is drawn by `tui/sky.rs` from `tree::TreeLine`; the bar by `hud::status_bar`; the
  hints by `chat::hints` (the AETHER panel's footer) and `shortcuts::BAR_*` (the input row). AETHER already has
  `hide_agent`/`unhide_agent`/`delete_agent` (`aether/visibility.rs`) and the TUI shares the store's hidden set, but no
  key or typed command reaches them; `d` only forgets an ended hosted terminal.
