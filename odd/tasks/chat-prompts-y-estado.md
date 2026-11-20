# Chat: prompts, permission cards and status notices that read apart; no false «terminó su tarea»

Objective: in AETHER's chat a confirmation shows what will be done, the prompt that will be sent and how to answer as
separate parts; status notices read as their own family; a root agent that only paused (waiting for a sub-agent or a
background process) is no longer announced as finished.
Branch: `aether/chat-prompts-y-estado-e27272` (Aether mission worktree). Delivery: work-unit commits, no push/PR.
Tests: `cargo test --lib tui::` and `cargo test --lib aether::` (in `src-tauri`), `node --test ui/*.test.cjs` (root).

## Specs

- S1. "Mejorar en el chat de Aether la presentación visual de los prompts enviados a agentes". Context, verbatim:
  "Actualmente en el chat de Aether se muestra todo junto (el mensaje al agente, el permiso y el prompt que se va a
  enviar)".
  - S1a (engine): a confirmation event also carries its parts apart — the action, the prompt that will be sent or typed
    (with who receives it) and quoted agent data (its screen, a diff stat) — and the sentence AETHER says for it. `what`
    and the spoken question keep their exact text.
  - S1b (TUI chat) and S1c (desktop chat): the card draws those parts as separate blocks, the prompt in a block of its
    own, labelled with its recipient. A confirmation without parts is drawn as before.
- S2. "las solicitudes de permiso/confirmación". The question AETHER says right after a card repeats the whole card
  (action, prompt and how to answer): the chat shows the card once, not the card and then the same text as a reply.
  How to answer stays on the card (words, keys, expired), as today.
- S3. "los avisos de estado". Context, verbatim: "la visualización actual de estos estados en el chat es poco clara".
  A paused agent and a finished agent read differently at a glance: finished keeps its card; paused is one quiet status
  row saying what it waits for, updated in place instead of repeated.
- S4. "corregir los avisos falsos de «una tarea se terminó» cuando el agente solo está en pausa esperando un proceso o
  un subagente". Context, verbatim: "se dispara constantemente el aviso de que una tarea terminó cuando el agente está
  esperando un proceso o un subagente".
  - S4a: a root whose turn ends while a sub-agent it launched is still working is «en pausa», not finished.
  - S4b: a root whose turn ends after launching a background process in that turn is «en pausa», not finished.
  - S4c: a root whose turn ends with neither is announced as finished, exactly once, as today.
- S5. "Trabajar únicamente en el worktree aislado de la misión."

Assumptions (mine, not the user's): «el chat de Aether» covers both chats that draw these events, the terminal UI
(`src-tauri/src/tui`) and the desktop (`ui/`), as the earlier done-card work did (`f7e760b`, `f19e5c6`). A background
process is recognised only by what the event stream records (L3); it is best effort.

## Tasks

- [ ] T1 (S1a) engine: `AetherEvent::Confirm` gains `parts` and `question` (additive, omitted when empty); built for
  terminal actions, launches, missions and merges. Route: inline.
- [ ] T2 (S1b, S2) TUI card: parts as blocks, the repeated question folded. Route: inline.
- [ ] T3 (S3, S4) TUI: `finished` tells paused from done; quiet «en pausa» row in the chat; radar mark only when done.
  Route: inline.
- [ ] T4 (S1c, S2, S3, S4) desktop: card with parts, folded question, paused vs done. Route: delegated (Writer trigger
  a: independent of T2/T3, disjoint surface `ui/`, several files and 100+ lines, launched while T2/T3 are written).
- [ ] T5 seam check: full `cargo test --lib tui:: aether::` and `node --test ui/*.test.cjs`, docs.

## Log

- L1 (2026-11-20) request, verbatim: "Objetivo: Mejorar en el chat de Aether la presentación visual de los prompts
  enviados a agentes, las solicitudes de permiso/confirmación y los avisos de estado, y corregir los avisos falsos de
  «una tarea se terminó» cuando el agente solo está en pausa esperando un proceso o un subagente. | Contexto:
  Actualmente en el chat de Aether se muestra todo junto (el mensaje al agente, el permiso y el prompt que se va a
  enviar), y se dispara constantemente el aviso de que una tarea terminó cuando el agente está esperando un proceso o
  un subagente; la visualización actual de estos estados en el chat es poco clara. | Restricciones: Trabajar únicamente
  en el worktree aislado de la misión."
- L2 (analysis) why everything reads together: a confirmation is one `what` string (`what_it_does` + « y pasarle esta
  tarea: «…»» + the screen block), drawn as one paragraph; then the turn ends by saying `ask_text(what)`, the same text
  again as AETHER's reply (`aether.rs` `act_noted`, `ask_op`).
- L3 (analysis) why «terminó» is false: a Claude Code sub-agent's hooks keep the parent's `session_id` (only
  `actor_id` tells them apart, `adapters/claude.rs`), so the root's `Stop` while a background sub-agent runs is a
  `turn.end` on the root row: `tui/finished.rs` sees working → idle, and `ui/app.js` `notifyLive` a root `turn.end`.
  The wake-up turn ends with another `Stop`: a second notice. Signals that exist: `subagent.start` without its
  `subagent.end` (same `call_id`), and child sessions (`parent_session_id`) still working. Nothing records a background
  process; the only trace is the `tool.start` text (the tool input, cut at 4000 characters), which holds
  `"run_in_background":true`. So S4b counts those launches in the turn that just ended, and nothing else.
- L4 (baseline, before any change) `node --test ui/*.test.cjs`: 756 pass, 1 fails (`native-activity.test.cjs`, needs a
  `.tmp` fixture). `cargo test --lib tui::chat`: 196 pass, 4 fail
  (`panel::direct::tests::new_starts_in_the_folder_typed_or_the_radar_row_and_otherwise_refuses_with_the_usage`,
  `…::new_takes_an_existing_folder_without_the_at_and_opens_the_agent_without_a_task_when_none_is_typed`,
  `…::work::alerts_worktrees_project_and_memory_print_what_aether_reads_without_writing`,
  `…::work::profile_chooses_the_gentle_shell_profile_of_new_for_this_run_and_never_for_another_program`).
  `cargo test --lib tui::finished`: 6 pass. Receipt-driven development is off for this clone (`clone_local`).
- L5 (forecast) about 1100 authored lines over four units; delivered as work-unit commits on the mission branch, which
  AETHER merges itself, so no pull-request chain is planned.
