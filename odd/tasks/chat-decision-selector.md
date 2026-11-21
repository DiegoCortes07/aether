# Chat decision selector, and a terminal selector without gaps

Objective: AETHER TUI shows what needs the user's decision as a numbered selector inside the chat (planets and stars look), and the terminal selector lists and numbers only the terminals one can switch to.
Branch: `aether/objetivo-en-aether-tui-muestra-las-891b13` (Aether mission worktree); T1 is written on `feat/chat-decision-selector` (worktree `Aether-worktrees/chat-decision-selector`) and merged back. Delivery: local work-unit commits only; no push/PR authorized.
Runner: `cargo test --lib tui::` and `cargo test --lib -- aether:: assistant::` (src-tauri); scratch TMP/TEMP `C:/Users/diego/Aether-test-temp`.

## Specs

- S1. "muestra las preguntas y recomendaciones que requieren una decisión en un selector dentro del chat". The selector is
  part of the conversation (a block of the transcript that scrolls with it), not a floating modal. Two sources
  (assumption A1, L2):
  - S1a. A confirmation card (`AetherEvent::Confirm`) that is open. The card keeps every word it has today
    (tui-constelacion S6); the selector takes the place of its answer hint (`y sí · n no`). Plain card: `1` «Sí»,
    `2` «No», `3` «Otra respuesta». Dangerous card: `1` «Escribir la frase» (it only moves the focus to the input: the
    exact phrase is still typed, no key or click ever authorizes a dangerous action), `2` «No». `y` / `n`, Esc, Ctrl+X,
    expiry and voice rules stay as they are.
  - S1b. A final answer of the model that asks the user to decide or recommends alternatives. The reply protocol gets an
    optional `options` list next to `say` (at most 3 short labels, the recommended one first; ignored when the reply
    carries calls, when it is empty, and beyond the third). The instructions tell the model to use it only for "a
    decision that is genuinely theirs" (the rule the prompt already has), never for its own investigation steps. The
    question itself stays in `say`. A reply without `options` looks exactly as it does today.
- S2. "con botones 1, 2 y 3". Each option is a button with its number, at most three, numbered from 1 without gaps.
  - S2a. Keys: with a selector open, the chat input focused and empty, `1` / `2` / `3` choose that button; a digit with
    no button, or with text already typed, is typed text as today. In navigation focus the digits keep what they do
    today (detail windows): a key that sends a message is never taken from the radar.
  - S2b. Mouse: a left click on a button chooses it, whatever the focus.
  - S2c. Choosing «Sí» / «No» answers the card exactly as typing it does. Choosing a model option sends its label as the
    user's next message (it shows in the conversation as what the user said). «Otra respuesta» and «Escribir la frase»
    only focus the input.
  - S2d. A selector closes when it is answered (the chosen button stays lit, the others dim), when the user sends
    anything else, when a new turn starts, on `/clear`, and (cards) when the question expires or is cancelled. A closed
    selector takes no key and no click. Only the newest selector is ever open.
- S3. "y la estética de planetas y estrellas de Aether". The selector is drawn with the universe's own material: the star
  glyphs and colours of `universe.rs` (`·` `⋆` `✦`, `STAR_COLORS`, `BRIGHT_STAR`), a planet heading each button (one-cell
  glyphs, a ring where the width allows, a different palette colour per button), on the night ground. Constraints
  already in force: colours from `theme::SOURCE` or a `mix` of them (so `/theme` recolours it), one-cell glyphs with no
  emoji form (tui-constelacion S7), nothing drawn outside the chat's text width, the same picture every frame (no
  per-frame randomness), readable in a narrow panel (labels wrap, the buttons never overlap).
- S4. "Corrige el selector de terminales para mostrar solo sesiones activas y visibles, excluir las ocultas, inactivas o
  terminadas". One list of the terminals one can switch to, used by the tab strip of an open terminal, Ctrl+1–9,
  `<` / `>` and Ctrl+B n / p / %: a terminal the host lists (one it no longer vouches for, `host-stale`, is «inactiva»),
  that is alive (an ended one, `host-exited`, is «terminada»), that is not hidden (assumption A2: the hidden set is
  already removed before `Board::hosted`) and that the radar lists (its filter and its active projects), in the radar's
  order. The radar itself still shows an ended terminal so `d` can forget it (tui-remodel S4). A terminal that is on
  screen and left the list (it ended) stays in the tab strip, without a number.
- S5. "y renumerar sin huecos tanto la lista como los atajos para cambiar de sesión". The numbers of the tab strip are
  1..n over that list, and Ctrl+N goes to the terminal the strip shows as N.

## Tasks

- [ ] T1. S1–S3. Route: delegated (Writer trigger: two independent units launched together, T1 in its own worktree
  because both units edit `tui.rs`, `shortcuts.rs` and the docs; parent context near the long-session backstop). Commit: —
- [ ] T2. S4–S5. Route: inline. Commit: —
- [ ] T3. Seam: merge T1, full `cargo test --lib tui::` and `-- aether:: assistant::` once, compare with the baseline. Commit: —

## Log

- L1 (2026-11-20, user, verbatim): "Objetivo: En Aether TUI, muestra las preguntas y recomendaciones que requieren una
  decisión en un selector dentro del chat, con botones 1, 2 y 3 y la estética de planetas y estrellas de Aether. Corrige
  el selector de terminales para mostrar solo sesiones activas y visibles, excluir las ocultas, inactivas o terminadas, y
  renumerar sin huecos tanto la lista como los atajos para cambiar de sesión."
- L2 (2026-11-20, assumptions, not asked: the request came as a mission objective). A1: «preguntas» are the
  confirmation cards and «recomendaciones» the model's own alternatives, which today are free text with no structure
  (`Reply` is `{say, calls}`), so S1b adds the optional `options`. Digits choose only from an empty, focused input
  (S2a) because an option is a message to the model and navigation already uses 1–4. A2: «inactivas» maps to
  `host-stale`, «terminadas» to `host-exited`, «ocultas» to the store's hidden set (filtered in
  `tui/assistant.rs` `HostObservation::start`); an alive terminal is active however long it has been silent
  (tui-remodel S5). The `@` mention list is not numbered and is not a way to switch, so it is left alone.
- L3 (2026-11-20, map). Tabs number raw `board.hosted` in host order, ended included (`attached.rs` `tabs`); Ctrl+N and
  `<` `>` use `Board::hosted_order` (radar order, ended included); Ctrl+B n/p/% cycle raw `board.hosted`. So the number
  on a tab and the digit that reaches it disagree. Forecast: about 700 authored lines (T1 ≈ 500, T2 ≈ 200); no PR is
  authorized, so no chain is planned.
