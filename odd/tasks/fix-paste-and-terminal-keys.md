# Paste that arrives whole, and Ctrl+1–9 between hosted terminals

Objective: long and multi-line pastes reach AETHER and the hosted terminals whole; terminal jumps move off Alt+1–9.
Branch: `aether/fix-paste-and-terminal-keys-4a7c78` (Aether mission worktree). Delivery: work-unit commits, no push/PR.
Tests: `cargo test --lib tui::`, `cargo test --lib -- aether:: assistant::` (src-tauri).

## Specs

- S1. "Arreglar el copiado y pegado tanto en Aether como en las terminales que aloja (cuando el texto tiene muchas
  palabras o saltos de línea no se envía bien)".
  - S1a (TUI chat input): a paste Windows Terminal types as keys stays one paste (one chip), its Enters line breaks.
  - S1b (attached pane): a paste typed as keys reaches the child in one write; a multi-line one as one paste (bracketed
    when the child asked for `?2004`, its breaks as `\r`, trailing breaks inside it).
  - S1c (raw view `O`): queued keys go in one write, so a paste no longer overflows its queue and separates the view.
  - S1d (AETHER engine): a message keeps its line breaks to the model; its length limit is by engine (user decision,
    L3) and a longer message is never cut silently.
- S2. "reemplazar el atajo Alt + número para cambiar entre terminales por una combinación más común (como Shift +
  número)". User decision (L2): Ctrl+1–9, replacing Alt+1–9.
- S3. "Validar el comportamiento de pegado multilínea/largo y el nuevo atajo de cambio de terminal sin romper otros
  atajos existentes."

## Tasks

- [x] T1 (S1a, S1b, S1c) keystroke paste grace, pane one-write/paste, raw-view batching, pane paste `\r`. Route: inline.
  Commit `78ee28f` (with T2).
- [x] T2 (S2) Ctrl+1–9 jump; help table, hint bar, docs. Route: inline. Commit `78ee28f`.
- [x] T3 (S1d) engine: `<message>` block, `user_chars` by budget, TUI note, `/context`, user bubble keeps its start.
  Route: inline. Risk: item 2 (the message now takes a new path through `redact`). Commit `4b5e102`.
- [x] T4 (S3) real Windows Terminal validation (data root and observer were NOT isolated, see L9). Route: inline.
- [x] T5 independent verifier over the whole diff (Risk items 2 and 3): one blocker (B1), fixed in `5d91576`.

## Log

- L1 (2026-11-20) request, verbatim: "Objetivo: Arreglar el copiado y pegado tanto en Aether como en las terminales que
  aloja (cuando el texto tiene muchas palabras o saltos de línea no se envía bien) y reemplazar el atajo Alt + número
  para cambiar entre terminales por una combinación más común (como Shift + número). | Contexto: El usuario reporta que
  al pegar textos largos o multilínea no se envían correctamente ni en Aether ni en sus terminales alojadas, y que Alt +
  número no le funciona para moverse entre terminales. | Restricciones: Validar el comportamiento de pegado
  multilínea/largo y el nuevo atajo de cambio de terminal sin romper otros atajos existentes."
- L2 (decision) Shift+N reaches the app as the layout's symbol (`!`, `"`, `/` …), indistinguishable from typing it and
  taken by `!` avisos and `/` comandos; the user chose "Ctrl+1–9 (Recomendado)" to replace Alt+1–9.
- L3 (decision) USER_CHARS = 2,000 was an implementation default (480a1a5). Prompt budget: RULES ≈ 33.6 KB, world ≤ 9 K,
  tool results ≤ 36 KB, 12 history turns; agy/Claude/Codex 64 KiB, DeepSeek 256 KiB. The user chose "Según el motor":
  12,000 characters with DeepSeek, 2,000 with the 64 KiB engines, same limit for user turns in history (7ea0405).
- L4 evidence (real Windows Terminal, crossterm event logger): a 10.8 KB, 150-line paste arrived as 10,641 key presses
  over ~1.5 s; the queue was empty 600 times mid-paste, always right after an Enter, gaps ≤ 1 ms. Smart quotes, dashes
  and accents arrived as normal presses. Ctrl+1 → `Char('1')` CONTROL, Alt+1 → `Char('1')` ALT (Alt+1 does reach the
  app in WT here), Shift+1 → `Char('!')` SHIFT.
- L5 RED/GREEN: chat gap test, pane multi-line/long tests, pane paste `\r`, Ctrl jump tests (RED against base keys.rs and
  shortcuts.rs), engine block/limit tests (compile-level RED, new API), panel note, user bubble, `/context` text.
  Baseline `tui::` 1240 pass / 5 fail (direct/new env tests); after: 1247 pass, same 5. `aether::`+`assistant::` 912/45
  before, 915/45 after, identical failure set.
- L6 real-UI (debug build, isolated APPDATA/LOCALAPPDATA/terminal host, WT): 150-line Ctrl+V in the chat input became one
  chip `[Pasted text #1 +149 lines]`; Ctrl+2/Ctrl+1 selected the 2nd/1st hosted test shell on the radar; Ctrl+2 inside the
  attached pane switched it (t-a1791bbb → t-e99d7b91); a 2,014-character line and 150 `rem` lines pasted into the pane
  arrived whole with no queue note. Not tried in a real terminal: a child that enables `?2004` (Claude Code).
- L7 incident: during L6 a chip left in the input was sent with `/new` by mistake: one turn with probe text went to the
  agy engine of the probe instance and was answered; it is stored in the user's real history (see L9). That answer
  exposed S1d.
- L8 scope: recognising a paste typed while the radar holds the keys (its first letters act as shortcuts) was built and
  reverted: every radar key would read ahead, and the loop tests' sources hand over the next key on any read (87 tests
  failed). Documented as a known limit in docs/aether-tui.md.
- L9 incident: APPDATA/LOCALAPPDATA did not isolate the probe TUI. The data root is a Windows known folder, so the probe
  used the user's real radar_memory.db (the L7 turn is in the real `tui` conversation) and, at start, replaced the user's
  shared observer with one built from this branch (still running as agent-radar-observer-ddd932b1a3be, env pointing at
  the scratchpad). Restarting the user's own Aether puts its observer back. Only the terminal host was isolated
  (AGENT_RADAR_TERMINAL_DIR). A `taskkill /T` on the probe TUI reached two codegraph node processes through a reused
  parent PID; they were gone afterwards (not proven whether by it).
- L10 final verifier: S1a, S1b, S2 pass; S1c pass at unit level; S3 pass at test level; S1d failed on the fallback path
  (B1: after a DeepSeek→agy hop, steps 2+ rebuilt the message at 2,000 with no note). Masking in the new block matches
  `clean` on 14 secret shapes; one-line prompts and history are byte-identical to the baseline. Correction `5d91576`:
  the limit is fixed per turn (RED `a_turn_that_falls_back_to_a_64_kib_engine_keeps_the_message_it_admitted_in_every_step`
  then GREEN), and PASTE_GRACE 50→20 ms (under the ~33 ms key repeat; advisory 1, a held key chaining into one paste).
  After: `tui::` 1247/5 (same 5), `aether::`+`assistant::` 916/45 (same 45; two others flaked once under load and pass
  alone). Open advisories: a real Enter within 20 ms after a 2-key burst can become a line break; `block()` escapes only
  the exact lowercase `</message`; history user turns stay one line; a burst over 64 KiB into a pane is refused whole;
  with several 12,000-character pastes in history the agy fallback can exceed 64 KiB and be refused.
