# TUI detail windows
Objective: turn the «Detalle» panel of `aether-tui` into a fixed header plus four small windows that open on click or on keys 1–4, one of them for sub-agents, and draw the last message with format and colour.
Branch: `feat/aether-integrated` (baseline `3205ec5`). Delivery strategy: `ask-on-risk`; chain strategy not chosen (no pull request asked for; open choice of the user). Forecast: about 900 authored lines; delivered about 3,660 in six work-unit commits.
Test runner: `cargo test --lib tui::` from `src-tauri` (whole library: `cargo test --lib`). Preview: `AETHER_TUI_PREVIEW=<file.html> cargo test --lib tui::preview -- --ignored`.

## Specs

User strings are quoted verbatim. The design under each one is the proposal the user accepted in L2 («quiero que sea como lo has diseñado, me gustan tus recomendaciones»); its mockups are the reference look. Lines marked *Assumption* were not stated by the user.

General rules for every spec:
- Every value shown is observed data. A value that does not exist reads as a fixed quiet text («sin subagentes», «tarea no capturada», «sin lectura»), never an invented one. No tokens or cost per sub-agent are shown.
- Text is sanitized and redacted the way the panel already does (`radar::clean`, `last::sanitize`).
- The look reuses `theme` (palette, `pill`, `chip`, `key`, halo colours). Nothing is drawn on a colour outside the palette.
- While a project header is selected in the radar, the panel keeps today's project summary: no header, no windows.

### S1 — "quiero que mejores tambien en la sección a la izquierda, como se ve la data del detalle del agente, necesito que sea algo mas bonito y acotado"

The panel for a selected session is a two-row header and four windows, instead of ten `label: value` lines plus the message.

```
╭ Detalle ───────────────────────────────────────╮
│ ✻ claude · claude-opus-5-5 · esfuerzo high     │
│ ⚙ ejecutando herramienta · hace <1 min · ● vivo│
│ ╭ 1 Subagentes ──────╮ ╭ 2 Actividad ───────╮  │
│ │ ● 2 corriendo      │ │ ⚙ Bash cargo test  │  │
│ │ ✓ 1 terminado      │ │ ✓ Edit chat.rs     │  │
│ │ Explore · general… │ │ 3 abiertas ahora   │  │
│ ╰────────────────────╯ ╰────────────────────╯  │
│ ╭ 3 Archivos ────────╮ ╭ 4 Mensaje ─────────╮  │
│ │ 3 modificados      │ │ hace <1 min        │  │
│ │ quota.rs  +120 −80 │ │ Rediseñé las bate- │  │
│ │ theme.rs   +40 −12 │ │ rías de cuota con… │  │
│ ╰────────────────────╯ ╰────────────────────╯  │
╰────────────────────────────────────────────────╯
```

- Header, on top of the overview (grid or compact) and of the «Sesión» sheet; the other open windows take the whole panel, as the S3 mockup shows: row 1 is the agent with its mascot in its brand colour, the model and the effort when reported; row 2 is the state (glyph and colour of `theme::state_glyph`, word of `radar::state_word`), the age of the last activity and whether the observation is live (`● vivo` emerald, amber «no en vivo» otherwise).
- Each window shows a summary of two or three rows. Subagentes: counts by state, then the roles. Actividad: open tools, then the latest commands, then how many are open. Archivos: how many were modified, then the newest ones with their `+/−` when the data carries them. Mensaje: its age, then the end of the message.
- A window with something live wears a coloured border: Subagentes cyan while one runs and ruby when one failed, Actividad cyan while a tool is open. An empty window is dimmed and says so («sin subagentes», «sin actividad», «sin archivos»).
- A panel too small for the 2×2 grid shows one row per window (` 1  Subagentes  ● 2 corriendo · ✓ 1`, the number drawn as a key cap in place of the proposal's `▸`, so the key is visible there too), still clickable and still opened by its number. The thresholds are pinned by tests.
- Ages use the words the terminal already has (`<1 min`, `2 min`, `1 h 05 min`); the mockup's `40 s` is not a new unit.
- The old `archivos: …` row and the `── último mensaje · … ──` rule are replaced by the Archivos and Mensaje windows.

### S2 — "quisiera encapsularlo en varias ventanas dentro de ese cuadro, que al clickar en esas ventanas, pueda ver informacion interesante."

- A click on a window opens it: it takes the whole panel, the block title becomes `Detalle › <ventana>` and the top border ends with `Esc volver`. A click on that hint goes back.
- A click on the header opens the «Sesión» window: the facts the panel lists today (proyecto, inicio, última actividad, estado, terminada, herramientas abiertas, observación, motivo).
- Actividad open: the tools open now with their detail, then the latest commands with their result as the tool reported it: `✓ ok`, `✕ falló`, `○ sin resultado observado`. The terminal has no exit codes (they live in the desktop's digest store, L5), so none is shown.
- Archivos open: every modified file, newest first, with `+/−` when known.
- The mouse wheel over the panel scrolls the open window.
- The open window stays open when another session is selected in the radar; the cursor and scroll inside it start again. While a project header is selected the window is not drawn and its keys go back to the radar; it is shown again with the next session selected.
- An open window that does not fit shows a scroll thumb in its right margin.

### S3 — "una de esas ventanas debe ser relacionada para ver sus subagentes corriendo, ver sus roles y demas"

```
╭ Detalle › Subagentes ────────────── Esc volver ╮
│ ● 2 corriendo   ✓ 1 terminado   ✕ 0 fallidos   │
│                                                │
│ ❯ ● Explore · claude-haiku-5-5           2 min │
│     tarea: mapear cómo se dibuja el HUD        │
│     ahora: ejecutando Grep                     │
│   ● general-purpose · claude-opus-5-5     40 s │
│     tarea: escribir los tests del panel        │
│     ahora: ejecutando Bash · cargo test        │
│   ✓ review-risk · terminó hace 3 min           │
│     tarea no capturada                         │
│                                                │
│ ↑↓ mover · Enter abrir · clic en una fila      │
╰────────────────────────────────────────────────╯
```

- The list holds every sub-agent of the selected session: child sessions (`parent_session_id`) and sub-agents that live inside the session (`actor_id`, `SubagentStart`/`SubagentEnd`).
- Role: the type the sub-agent was launched as (`Explore`, `general-purpose`, `review-risk`, …; «subagente» when none was reported) and its model when reported.
- Task: what the parent asked of it, when it was captured; otherwise «tarea no capturada».
- State: running, ended ok, failed, ended with no observed result, observation lost; each with its glyph and colour, and for a running one what it is doing now: `ahora: ejecutando <herramienta> · <detalle>` while a tool is open, `ahora: sin herramienta abierta` otherwise. These are the facts of the engine's `doing`, worded for a narrow panel (its sentence for the model is not copied).
- Opening a sub-agent (Enter on the cursor row, or a click on any of its rows) shows its own sheet, title `Detalle › Subagentes › <rol>`: role, model, state, start and end, the whole task wrapped, its latest commands with their result, the files it modified and its own sub-agents.
- The same derivation the engine uses for `agent_status` decides state, task and «ahora» (`aether/agents.rs`: `act`, `state`, `doing`, `linked_brief`), so the terminal and AETHER never disagree about a sub-agent.

### S4 — "dale, quiero que sea como lo has diseñado, me gustan tus recomendaciones, y me parecen bien las teclas 1-4."

- In navigation focus `1`, `2`, `3`, `4` open Subagentes, Actividad, Archivos, Mensaje. The numbers are drawn in the window titles.
- With a window open in navigation focus, `Esc` goes back one level (sheet → list → overview) and does nothing else; with no window open `Esc` does what it does today.
- With a window open in navigation focus, `↑`/`↓` (and `j`/`k`), `PgUp`/`PgDn` and `Enter` act on the window instead of the radar: they move the cursor in Subagentes and scroll the other windows.
- A click on a radar row still selects that session while a window is open.
- While a window is open in navigation focus the Detalle panel wears the cyan halo and the radar rests, so it is clear where the keys go.
- Input focus, the provider modal, the command preview and the secret entry keep every key they have today.
- *Assumption:* `0` opens «Sesión» from the keyboard (the accepted design only names the click on the header).

### S5 — "quiero que el ultimo mensaje del agente se vea bonito, ahora mismo solo se ve en blanco, sin formato, diseño ni colores"

- The last message is drawn with the Markdown look of AETHER's answers (`chat::answer_body`): headings and bullets in the colour of their level, numbered items, quotes behind a bar, rules, bold in gold, inline code as a cyan chip, fenced code as a slot with its colours.
- It sits on the panel's own background, never on a rectangle of another colour; only code slots and chips keep their own.
- Mensaje window: a header with the agent's mark in its brand colour and the age of the message, then the whole message, pinned to its end and scrollable (wheel, `↑`/`↓`, `PgUp`/`PgDn`); the overview window shows its last rows with the same format.
- With no message, or with text capture off, the existing placeholder is shown, muted.

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 — Typed data of the selected session: sub-agents (role, model, task, state, now, times, commands, files), activity and files, reusing the engine's derivation | S1, S2, S3 | delegated (one writer for T1-T5 in sequence; reason: context backstop of a long parent session, the units depend on each other) | done | `830a420` (RED 3 failed, GREEN 21 engine / 648 TUI) |
| T2 — Overview: header, four windows, compact rows, borders and empty states | S1 | delegated (same writer) | done | `cfe62a3`, follow-up `afc4323` (RED 23 failed, GREEN 653; follow-up RED 2, GREEN 674) |
| T3 — Opening a window: Subagentes list and sheet, Actividad, Archivos, Sesión; keys, clicks, wheel, `Esc volver` | S2, S3, S4 | delegated (same writer) | done | `e653f38` (RED 17 failed, GREEN 673) |
| T4 — The last message with format and colour, in its window and in the overview | S5 | delegated (same writer) | done | `fa75bd4` (RED: heading in plain text colour, GREEN 644) |
| T5 — Preview scenes and `docs/aether-tui.md` | S1–S5 | delegated (same writer) | done | `959e8db` (no RED: docs and an ignored preview test) |

## Log

- L1 (2026-11-14, user, verbatim): "quiero que mejores tambien en la sección a la izquierda, como se ve la data del detalle del agente, necesito que sea algo mas bonito y acotado, quisiera encapsularlo en varias ventanas dentro de ese cuadro, que al clickar en esas ventanas, pueda ver informacion interesante. una de esas ventanas debe ser relacionada para ver sus subagentes corriendo, ver sus roles y demas, primero generame una propuesta de diseño"
- L2 (2026-11-14, user, verbatim, after the proposal whose mockups are in Specs): "dale, quiero que sea como lo has diseñado, me gustan tus recomendaciones, y me parecen bien las teclas 1-4. lo que si; quiero que el ultimo mensaje del agente se vea bonito, ahora mismo solo se ve en blanco, sin formato, diseño ni colores"
- L3 (2026-11-14, parent): the proposal offered windows that open on click (recommended) or fixed tabs; L2 accepts the recommendation, so windows. It listed Subagentes, Actividad, Archivos, Mensaje and the «Sesión» sheet behind the header, and keys 1–4 with Esc; all accepted in L2. The proposal said tokens and cost per sub-agent are not shown.
- L6 (2026-11-14, user, answer to the edit-surface question): "Aprobar (Recomendado)" — `src-tauri/src/aether.rs` may be edited for the one visibility line (`mod agents;` → `pub(crate) mod agents;`). Relayed to the writer.
- L5 (2026-11-14, parent): the writer stopped before any edit: `aether::agents` is a private module (`src-tauri/src/aether.rs:33`), so the terminal cannot name a typed accessor there; that one-line visibility change is outside the surfaces given and waits for the user's approval. Its eight reading questions were settled by the parent as detail of the accepted design and written into S1–S4: header on the overview and the «Sesión» sheet only; «ahora» worded for the panel from the engine's facts; command results without exit codes (the terminal has no digest store); the terminal's own age words; the number as a key cap in the compact row; one click opens a sub-agent; the `archivos:` row and the message rule retire; a selected project header suspends the window instead of closing it. Added: cyan halo on Detalle while a window is open, scroll thumb on overflow. Order changed while the approval is pending: everything that does not need the accessor first (T4, T2, T3 scaffolding), the sub-agent and command data last.
- L4 (2026-11-14, parent): the earlier chat and bar work of this session was committed first as `3205ec5`, so this feature starts from a clean tree. RDD is off for this clone (clone-local), so no native review runs. Risk expected: none (new panel state and additive accessors); `aether/agents.rs` may gain a typed accessor but the output of `agent_status` must not change.
- L7 (2026-11-14, parent, close): the writer delivered six commits on `feat/aether-integrated` over baseline `3205ec5` (`fa75bd4`, `830a420`, `cfe62a3`, `e653f38`, `afc4323`, `959e8db`): 18 files, 3354 insertions, 305 deletions, so about 3,660 authored lines against a forecast of 900; T1 (790), T2 (740) and T3 (1,402) are each one behaviour with its tests and were not split. Edit surfaces checked against the diff: only `src-tauri/src/aether.rs:33` outside the original list, the approved visibility line. Writer evidence: `cargo test --lib` 2903 passed, 0 failed, 13 ignored; `cargo test --lib aether::agents` 21 passed; `cargo build --bin aether-tui` built; `agent_status` JSON byte-identical to the base over 60 dumped answers (40,881 bytes, `cmp` equal). Parent spot check: `cargo test --lib tui::` 674 passed, 0 failed, 2 ignored. Native assessment over `3205ec5..HEAD` (untracked files excluded): `medium`, `review_due` false (`under_budget`), reason `executable_change`; RDD is off for this clone, no review started, no independent verifier (no high-risk item named). Preview rendered and the five new scenes (11–15) reviewed as screenshots: overview with a failed sub-agent, Subagentes list, sub-agent sheet, Mensaje with format, compact rows; they match the accepted mockups. Not checked: a real console (glyph widths of `✓` and `◌`, italics). Risk: none.
- L8 (2026-11-14, parent, known gaps reported to the user, none fixed): (1) the header's model and the «herramientas abiertas» fact come from `assistant::session_rows`, which counts the events of in-session sub-agents too, so the header can show a sub-agent's model and «Sesión» can count one more open tool than Actividad lists; the fix is in `src-tauri/src/assistant.rs`, outside this feature's surfaces. (2) A sub-agent's sheet lists its own sub-agents but cannot open them. (3) The legend of the input row does not name `1`–`4`; only the key caps on the windows do. (4) Space and Tab with a window open still fold the radar group. (5) A click opens a window while typing, but the keys stay with the input. (6) The engine keeps 8 commands and 8 files per stream for this view and caps a task at 300 characters. Delivery: the running count exceeds 400 lines; no pull request was asked for, so the chain strategy (`stacked-to-main` or `feature-branch-chain`) stays the user's open choice; nothing was pushed.
