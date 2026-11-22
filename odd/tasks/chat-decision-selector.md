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
  because both units edit `tui.rs`, `shortcuts.rs` and the docs; parent context near the long-session backstop).
  Commit: `d643255`, merged at `b57efab` (evidence in L5).
- [x] T2. S4–S5. Route: inline. Commit: `2ccdf9f` (RED/GREEN in L4).
- [ ] T3. Seam: merge T1, full `cargo test --lib tui::` and `-- aether:: assistant::` once, compare with the baseline.
  Merges `b57efab` (observed green, L6) and `293ba2d` (corrections; proof incomplete, L7). **Needs your decision** (L7).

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
- L4 (2026-11-20, T2). Baseline `cargo test --lib tui::` on `cf793a2`: 1268 passed, 3 failed, all in
  `tui::mouse::tests` (`a_click_on_a_suggestion_picks_it…`, `in_a_scrolled_model_step…`,
  `the_popup_has_hit_test_priority…`), not caused by this work. RED: the three new tests failed on the old lists
  (`["t1","t2","t3"]` instead of `["t1","t3"]`; a ` 3:codex ` tab; `:dos ` in the strip). GREEN: `Board::switchable`
  (alive, hosted, listed by the radar, radar order) feeds `hosted_order`, the attached view's `key` and `render`;
  `Attached::tabs` leaves a terminal outside the list unnumbered. After: 1271 passed, the same 3 failed. A2 checked:
  `HostObservation::start` drops hidden ids before the board sees the list (`tui/assistant.rs:333-339`). Risk: none
  (the change is the requested one; the shared code is `hosted_order`, whose other callers are the jumps asked for).
- L5 (2026-11-20, T1, writer's report). `Reply.options` is read leniently and reaches the screen through
  `Reply::choices()` (ignored with calls, cleaned, 60 characters, empties dropped, first three); `Aether::think` emits
  `AetherEvent::Options` after the final `Say`; no engine file declares a reply schema, so none changed (the envelope
  is declared in `RULES`, `aether/protocol.rs` and the TUI's `lenient_say`). The selector is
  `tui/chat/selector.rs` (ringed planets `─●─`, a strip of sky from `universe::strip`); keys are rule 25 of `keys.rs`
  (`keys::Choice`, `State::choices`), clicks `mouse::act_choosing`; both end in the existing `Action::Submit`.
  Writer's suites: `tui::` 1297 passed, the 3 baseline failures; `aether:: assistant::` 996 passed, 0 failed (baseline
  990 / 0). Decisions the spec left open, taken by the writer and kept: a model label that `parse_answer` reads as
  «sí», «no» or the phrase is never a button, and no options are offered while the engine holds a question, so model
  text cannot answer a confirmation; a dangerous card keeps its phrase row above the selector; an answered card keeps
  its selector with the chosen button lit, a cancelled or expired one shows none; a typed answer lights its button
  too. Consequence of S2a to tell the user: with options open, a message that starts with `1`, `2` or `3` typed on the
  empty input chooses that option instead of typing the digit. Not proven by tests: that a real provider follows the
  new instruction; the desktop ignoring the new event (read in `ui/aether.js`, not run).
  Assessment (`gentle-ai review assess`, base `58104b6`): `high`, escalated by the parent with item 2 (a digit or a
  click can now answer a pending confirmation, and model-written labels reach the same submit path). RDD is off for
  this clone (`clone_local`), so no native review; one independent verifier runs on `b57efab`.
- L6 (2026-11-20, seam and verifier on `b57efab`). Parent's suites on the merge: `tui::` 1300 passed, the 3 baseline
  failures; `aether:: assistant::` 996 passed, 0 failed. Verifier (probes in clones outside the workspace): S1a, S1b,
  S2a, S2c, S2d, S3, S4, S5 PASS; a differential dump of 9 scenes × 4 sizes is byte-identical to `cf793a2` where
  nothing was asked to change; no key, click or model label answered a pending confirmation (91 tricky labels, 28
  offered, each sent to a pending plain and a pending dangerous action: nothing ran). S2b FAIL, blocker B1: the
  selector summed per-character widths while ratatui draws by grapheme, so joined emoji or variation selectors in a
  label moved the hit cells of the later buttons and a click on «Conservar» could send the label before it. B2
  (decision): a digit chose a button scrolled out of view. Advisories: the cap of three applied after dropping;
  «Cancelar», «Nada», «OK», «Vale» were dropped as answers; the chat offered whatever an `Options` event carried and
  drew options open under an open card.
- L7 (2026-11-20, one correction batch, commit `610d1f5`, merged at `293ba2d`). B1: hit cells are read off the drawn
  spans with ratatui's own cell width, a wrapped row is re-cut if still too wide, and labels lose zero-width joiners,
  variation selectors, zero-width spaces and direction marks (so `⚠️ Revisar` is sent as `⚠ Revisar`). B2, decided by
  the parent as a defect (S2a clarified): a digit chooses button N only while the last frame showed it, as a click
  does; `y` / `n` keep their baseline behaviour. Labels: only the first three of the list count, before dropping; a
  label read as «no» is offered, one read as yes or as the phrase never is; the chat applies the same
  `protocol::offered` and never opens options while a card waits. Writer's suites on `610d1f5`: `tui::` 1304 passed,
  the 3 baseline failures; `aether:: assistant::` 999 passed, 0 failed; `cargo build --bin aether-tui` exit 0.
  On the merge `293ba2d` the parent observed `tui::` 1306 passed, 4 failed: the 3 baseline ones and
  `tui::e2e::tests::the_terminal_shows_a_live_observer_then_says_so_when_it_goes_away`, which then passed 3 of 3 runs
  alone (the diff touches neither `tui/e2e` nor `tui/observer`; the machine was out of memory during the run).
  **Not observed, needs your decision:** the system stopped the remaining runs for low memory, and they were not
  restarted without being asked: (1) the verifier's recheck of B1 and B2 on `293ba2d` (probes ready in
  `C:\Users\diego\AppData\Local\Temp\tmp.HbEe0a9hIL\probe2`, command `cargo test --lib probe_ -- --nocapture
  --test-threads=1`); (2) `cargo test --lib -- aether:: assistant::` on `293ba2d`; (3) `cargo build --bin aether-tui`
  on `293ba2d`. Run them one after the other, not in parallel: three checkouts building this crate at once exhausted
  16 GB. Risk: item 2 (a digit or a click now answers a confirmation; model labels reach the submit path).
