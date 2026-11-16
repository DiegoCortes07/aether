# TUI five adjustments

Objective: five fixes to the AETHER terminal (planet, quota panel, `/clear`, typing, copy/paste), each verified in the real UI.
Branch: `fix/tui-five-adjustments`. Delivery: one work-unit commit per item, single branch. Tests: `cargo test --lib tui::` (src-tauri).

## Specs

- S1. "Restaura la definición y el renderizado original del planeta en la TUI. Usa una versión anterior como referencia."
  Reference: `ade772f^` (the large planet whenever the panel has room, whatever the conversation holds); the sprite definition
  is `326c4b5`'s `LARGE`. `ade772f` (tui-constelacion S6) switched to the 12×4 planet once the log had a message; the user
  overrides that here.
- S1b. "asegurate de que el planeta arriba a la derecha se vea realmente bien. ahora es feisimo." Polish on top of the
  restored sprite: same 24×16 size, palette, composition (lavender sphere lit from the upper left, ring tilted up to the
  right, two-tone halo, sparkles); round body, thin halo, smooth ring.
- S2. "Ajusta el panel de cuotas para que no se comprima ni se deforme al abrir o desplegar el chat." Acceptance: for the
  wide layout the quota panel draws the same lines (`quota.lines(w, h)`) before and after the chat layout takes over.
- S3. "Implementa /clear para limpiar el historial visible del chat en la sesión activa." Visible history only: stored
  turns are not deleted (assumption: `Aether::forget` is not used).
- S4. "Corrige el manejo de eventos del teclado para que no se pierdan caracteres al escribir rápido."
- S5. "Habilita la selección, copia y pegado de texto directamente en la terminal de la aplicación."
- S6. "Prueba los cinco cambios desde la interfaz y resume qué modificaste y cómo lo verificaste."

## Tasks

- [x] T1 (S1, S1b) restore the large planet after a message; polish the LARGE sprite. Route: inline. Commit `11f06a6`.
- [x] T2 (S2) quota panel keeps its geometry when the chat layout opens. Route: inline. Commit `849734b`.
- [x] T3 (S3) `/clear`. Route: inline. Commit `4bfdcd3`.
- [x] T4 (S4) drain queued events before one draw; Enter inside a pasted burst is a space. Route: inline. Commit `3105334`.
- [x] T5 (S5) in-app selection + copy to the clipboard, Ctrl+V and right-click paste. Route: inline. Commits `79fc9f1`, `23727c8`.
- [x] T6 (S6) real-UI verification in Windows Terminal (scripted SendInput/mouse + screenshots). Route: inline.

## Log

- L1 (2026-11-16) user request, verbatim:
  "Implementa y verifica estos cinco ajustes en Aether, en una rama aislada: 1. Restaura la definición y el renderizado
  original del planeta en la TUI. Usa una versión anterior como referencia. 2. Ajusta el panel de cuotas para que no se
  comprima ni se deforme al abrir o desplegar el chat. 3. Implementa /clear para limpiar el historial visible del chat en
  la sesión activa. 4. Corrige el manejo de eventos del teclado para que no se pierdan caracteres al escribir rápido.
  5. Habilita la selección, copia y pegado de texto directamente en la terminal de la aplicación. Prueba los cinco cambios
  desde la interfaz y resume qué modificaste y cómo lo verificaste." + "además, asegurate de que el planeta arriba a la
  derecha se vea realmente bien. ahora es feisimo."
- L2 baseline in Windows Terminal (120×34, debug build of `527aba5`): a 63-character SendInput burst landed complete;
  the quota panel goes from 32 % × 9/20 to 42 % × 1/3 of the body when `i` opens the chat and reflows its bars; no
  clipboard code, no bracketed paste, mouse handles only left press and wheel.
- L3 (2026-11-16) another session switched the shared checkout to `feat/aether-agent-control` mid-task; this work moved
  to the worktree `Aether-worktrees/tui-five-adjustments` and nothing of the other session's tree was touched.
- L4 RED/GREEN: T1 planet tests green with the restored layout; T3 three `/clear` tests RED (unknown command) then
  GREEN; T2 two size/lines tests RED then GREEN (11 tests that pinned the old geometry or a note's wrap point updated);
  T4 three burst tests RED (compile: the loop took no wait) then GREEN; T5 selection, Ctrl+V, right-click and paste
  tests RED then GREEN. `cargo test --lib tui::` 770 pass; `tui::e2e` and `tui::observer` are timing-sensitive
  under the parallel run and pass alone.
- L5 S4 evidence: with a crossterm event logger in Windows Terminal, rollover typing, Shift, ñ, dead-key accents
  (á é í ó ú ü), AltGr and a 60 ms/event slow consumer lost no character; the base build typed a 63-char burst complete
  (of a 110-char rollover sentence only the visible tail was checked). Conhost was not tested. No loss was reproduced at the event layer. What was broken and reproducible: a
  frame per key, and a multi-line paste (WT delivers it as keystrokes with Enter) sending its first line.
- L6 S6 real-UI runs (debug build, WT 120×34): everyday and chat layouts draw identical quota lines; the planet stays
  large after a real one-line exchange with AETHER («ok»); `/clear` empties the view with its note; a drag over
  «✦ AETHER │ 3» copied those 12 characters and highlighted them; a right click pasted a two-line clipboard as one line;
  WT Ctrl+V pasted one line; a two-line WT paste (after WT's own warning) stayed in the input as «linea uno linea dos».
  The harness saved the clipboard only after the paste probes had overwritten it: the user's original clipboard
  content was lost (what was «restored» was the probe text). A first scenario-A run, before the harness checked the
  foreground window, lost focus to activity on the machine; its keystrokes may have reached another window.
- L7 review of S5: a drag that starts with a press that changes the screen (from navigation over AETHER) copied cells of
  the new layout. Fixed: such a press anchors nothing; tests drag over a seeded message in both focuses.
