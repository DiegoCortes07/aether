# TUI «Constelación» redesign
Objective: redraw `aether-tui` as the approved «Constelación v2» prototype: the radar becomes a night sky of constellations, and every panel follows one calm rule (the screen is quiet while things go well and marks only what needs the user).
Branch: `feat/tui-constelacion` (baseline `435d4bd`, `main`), in the separate worktree `C:\Users\diego\Aether-tui`. Delivery strategy: `ask-on-risk`; chain strategy not chosen (no pull request asked for; open choice of the user). Forecast: about 2,500 authored lines in eight work-unit commits.
Test runner: `cargo test --lib tui::` from `src-tauri` (whole library: `cargo test --lib`). Preview: `AETHER_TUI_PREVIEW=<file.html> cargo test --lib tui::preview -- --ignored`.

## Specs

User strings are quoted verbatim. The reference look is the prototype board «Constelación v2» the user approved (L2, L3): https://claude.ai/artifact/RA94N26Mhnenb15HSZ94z6, third row. Lines marked *Assumption* were not stated by the user.

General rules for every spec:
- Every value shown is observed data; a value that does not exist reads as the fixed quiet text the panel already uses («sin lectura», «sin subagentes»), never an invented one.
- The look reuses `theme` (the «Celestial Obsidian» palette, `pill`, `key`, halo colours) and the night sky of `universe`. Nothing is drawn on a colour outside the palette, and the contrast rules pinned by `theme/tests.rs` keep holding.
- Text is sanitized the way the panels already do (`radar::clean`, `last::sanitize`).
- The classification stays `assistant::session_rows` (S13 of the earlier documents): nothing here reads an event a second time.

### S1 — "solo intenta no llenar todo con estados, hay una sobresaturacion de "● trabajando ⚙ herramienta ◆ permiso ✕ error ○ reposo ∗ subagente""

The calm rule. A state is not drawn with its own glyph on every row. A session that works is bright, one that rests is dim, and only the two states that need the user carry colour: a permission wait (amber) and an error (ruby). The radar has no legend on its border.

### S2 — "al igual que en la parte de arriba " AETHER │ Observador ● conectado │ Engram ● disponible 127.0.0.1:7437 │ ● 3 activos ◆ 1 espera permiso ✕ 1 error ○ 1 en reposo ""

The HUD row.

```
 ✦ AETHER │ 6 sesiones · 3 trabajando   2 avisos                         ● en línea  v0.1.0
```

- Left: the brand, then one sentence: how many sessions are on the radar and how many of them work («trabajando» counts `working` and `running-tool`; a sub-agent is part of its session and is not counted). With no session the sentence is not drawn, and with none at work it is the count alone.
- One amber pill, «N avisos» («1 aviso»), counts what needs the user: a permission wait at any depth, and a session that ended in an error (a failed sub-agent is marked in the sky but is not an alert of its own). It is not drawn when the count is zero.
- Right: `● en línea` (one emerald dot, quiet text) while the observer is connected and Engram is available or absent, then the version.
- A service that is not well is named right after the brand, before the sentence: the observer's chip (its signal and, when it says more, its word) and Engram's chip with its address come back exactly as they were, in place of «en línea». An observer of another build is named too, with the stale-build warning as it was.
- What does not fit gives way in this order: the version, Engram's address, the sentence, the «en línea» reading; the avisos pill and a named service stay.

### S3 — "me gusta la idea 1" («Constelación — el radar es el cielo»), "dale, me gusta tu version de la constenlacion V2"

The radar panel is a night sky (the same night and stars as AETHER's panel) and every project is a constellation.

```
╭ Radar ───────────────────────────────────────────────────────────────╮
│  agent-radar                          hackamine2026                   │
│                                                                       │
│   ❯ ❀ gentle-shell                      ✻ claude ∗∗                   │
│      ·   ·                                 ·                          │
│    ∗ review-risk   ∗ scout                   ·  ⬡ codex               │
│          ·                                      espera permiso · 3 m  │
│            ∗ general-purpose                                          │
│                                                                       │
│        voybus                         notes                           │
│         ✦ agy                           ϟ opencode                    │
│         error · 4 m                                                   │
│            ·  ◈ deepseek 50 m                                         │
╰ 4 proyectos · 6 sesiones ─────────────────────────────────────────────╯
```

- A project is its name (bold; brighter while the selection is inside it) and, under it, its root sessions as stars: the brand glyph and the name, bold in the brand colour while the session is not idle, dim (muted, with its age) while it rests. No state glyph, no age on a working star. The stars of a project zigzag and each is joined to the one before it by a dot.
- A star that waits for a permission adds one amber line under it, «espera permiso · <age>»; one with an error adds one ruby line, «error · <age>». Nothing else in the sky is amber or ruby, except the satellite of a sub-agent in one of those states.
- Sub-agents are satellites: one `∗` per sub-agent right after the star's name (quiet; ruby when it has an error, amber when it waits for a permission; six at most, then a count). While the star or one of its sub-agents is selected the constellation opens: each sub-agent is drawn under the star, on its own line, with the role it was launched as («subagente» when nothing named it), brighter while it works, dim when it rests; a failed one adds «falló».
- No star of the background touches a mark: the cell before and the cell after every name are plain night.
- A Gentle Shell session keeps its rose identity; its provider and model are read in the detail panel, not in the sky.
- The selected line has the `❯` cursor and the tinted band; everything listed today stays selectable (project names and sub-agents included), in the same order, with the same keys and the same mouse rules (a click on a star or a name picks it; a click on a project name picks and folds it). A folded project is its name and how many sessions it hides.
- Constellations are placed side by side while they fit and wrap below, every second one a row lower; when the sky is taller than the panel it scrolls to keep the selection in view and the bottom border says «↑ más», «↓ más» or both. The bottom border counts projects and sessions.
- A click on a star, on the alert line under it, on its satellites or on a listed sub-agent picks that line; on a project name it picks and folds it; on the empty sky it does nothing (the cards' borders and mascots, which picked the project, are gone).
- Every project is in view at 140×44 with the sample fleet of the preview (four projects, six sessions, five sub-agents), where today only two fit.
- The incomplete-data notice of the radar stays on its first row.
- *Assumption*: the distinction between «trabajando» and «ejecutando herramienta» is read in the detail panel only (the user was told and did not object).

### S4 — quota panel («Cuotas»), from the approved board

- The filled part of a bar is what remains, the same share the «N% restante» beside it names; a window that has reset is full.
- A healthy window is quiet (a dim violet bar, the number in the text colour); a low one is amber and a nearly spent one ruby, at the thresholds the panel already uses. Money left in DeepSeek is plain text.
- Providers without a reading and with nothing to add share one quiet line (their names, «sin lectura» at the right edge) instead of a block each; a provider that says why it has no reading (Claude) keeps its block.

### S5 — detail panel («Detalle»), from the approved board

Only the overview of a selected session changes (what `detail::overview` draws: the header and the four windows, in the grid and in the compact layout). An open window, its lists and sheets, its keys, its clicks, the «Sesión» sheet and the project summary do not change.

```
╭ Detalle ─────────────────────────────────────────────────╮
│   ▄▄▄▄▄▄▄▄    ❀ gentle-shell · claude-opus-5-5 · esfuerzo high
│ ▄▀▀▀▀▀▀▀▀▀▄   ejecutando herramienta · hace <1 min
│ ▀▀▀▀▀▀▀▀▀▀▀   agent-radar · 3 subagentes
│   ▀ ▀  ▀ ▀     0  ficha de la sesión
│
│  1  Subagentes ─────────────    2  Actividad ──────────────
│ 2 corriendo · 1 terminado      Edit quota.rs          ahora
│ scout                          cargo test --lib tui::
│ review-risk                    cargo build
│ general-purpose      terminó
│
│  3  Archivos ───────────────    4  Mensaje ───── hace <1 min
│ 3 modificados                  …
╰──────────────────────────────────────────────────────────╯
```

- The header. In the grid layout, when the inside of the panel is at least 48 cells wide and 12 rows high, the header takes four rows and carries the mascot of the selected session at its left (`sprite::mascot`, the 12×4 sprite the cards drew), two blank cells, then four rows of text: who (unchanged: icon and name in the brand colour, bold, the model, the effort); the state; the project and how many sub-agents it has («agent-radar · 3 subagentes», the sub-agent part only when it has any; muted); and the key cap `0` with «ficha de la sesión» (muted). A smaller grid and the compact layout keep the two rows of today (who, state) with no mascot. A click anywhere on the header, mascot included, still opens the «Sesión» sheet.
- The state row says the state once, as its word (`radar::state_word`) in the colour of the state (`theme::state_glyph(state).1`), with no glyph; then the age («hace <1 min»). «● vivo» is not drawn; a mirror that is not live still adds «no en vivo» in amber at the end. A narrow row drops «hace», then the age, as today.
- A window of the grid is a titled section, not a rounded box: its first row is the key cap, the title and a hairline (`─`, `theme::BORDER`) to the end of the cell; its summary starts on the next row, flush with the key cap. The two columns are three cells apart and the upper row of windows leaves one blank row above the lower one. The title is neutral and bold, muted when the window is empty (its cap does not shine, as today) and ruby when a sub-agent failed; cyan is no longer used for «something is running». The click areas stay the cells `plan` returns.
- Summaries carry no state glyph (S1), in the grid and in the compact row:
  - Subagentes: one row of counts as text, «2 corriendo · 1 terminado» (quiet; a failed count in ruby, a lost one in amber; when the counts do not fit the row it reads «N subagentes» instead of being cut), then one row per sub-agent, its role in the text colour while it runs and muted otherwise, a finished one with «terminó», a failed one with «falló» in ruby, one without a result with «sin resultado» and a lost one with «perdido» against the right edge; when they do not all fit, the last row is «+N más». The compact row is the counts alone.
  - Actividad: each open tool as its name and detail with «ahora» in cyan against the right edge (no `⚙`); then the finished commands as their text, muted, a failed one with «falló» in ruby against the right edge (no `✓`, `✕`, `○`). «N abiertas ahora» is not drawn; «ninguna abierta ahora» stays when nothing is open. The compact row is the newest open tool followed by « · ahora» (and « · N abiertas» when more than one), else the newest command.
  - Archivos and Mensaje are unchanged, except that the age of the message moves to the end of its title row in the grid («4 Mensaje ── hace <1 min») and the rows under it are the message alone.
- `sprite` loses the `dead_code` allowance T4 gave it in `tui.rs`.

### S6 — AETHER's panel, from the approved board

Only the look of the chat panel changes (`chat.rs`, `chat/panel.rs`, `universe.rs`): what the panel says, what a turn does, the keys, the scroll and the confirmations do not.

```
╭ ✦ AETHER · claude · claude-sonnet-5-5 ───────────────────╮
│  esperando tu respuesta                         ▄▄████▄▄  │
│                                                ▀▀▀▀▀▀▀▀▀▀ │
│                                                  ▀████▀   │
│ ▎ No ha pedido ningún permiso todavía.                    │
│                                                           │
│ ❯ tú                                                      │
│   borra la rama vieja                                     │
│     git branch --merged                                   │
│     read_file  falló                                      │
│                                                           │
│ ▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞▞ │
│ ▌ Borrar la rama feat/old                                 │
│ ▌ git branch -D feat/old                                  │
│ ▌ peligro: no se puede deshacer                           │
│ ▌ escribe exactamente  AUTORIZO PELIGRO  o «no»           │
╰───────────────────────────────────────────────────────────╯
```

- The figure. A conversation with no message yet keeps today's rule (the large 24×8 planet when the panel has room, else the small one). Once there is a message, the figure is the small 12×4 planet whatever the size of the panel, so the header takes four rows instead of eight and the conversation gets the rest; a panel too small for the small planet draws none, as today. Drawing and the layout of the text go through the one function that decides the figure, so the text never runs under it.
- The header keeps what it says today, in the rows the figure leaves beside it; the state pill carries no glyph (its words and its colour are unchanged).
- A tool chip is quiet: the name and what it ran in neutral text on the pill colour (`theme::PILL_BG`), with no `⚙`. One that went well says nothing more (no «· OK»); a failed one is followed by «falló» in ruby; one still running keeps whatever marks it as running today, without a glyph of its own.
- The danger confirmation keeps every word. It has one stripe row (above) and a ruby bar on the left edge of each of its rows instead of a stripe row above and another below; its fill and its text colours stay.

### S7 — one-cell glyphs

The two-cell emoji leave the screen: Gentle Shell is `❀`, DeepSeek `◈`, OpenCode `ϟ`, an unknown agent `◇` and a permission wait `◆`, each in its own colour and one cell wide. None of them has an emoji form a console could swap in. The brand colours stay the desktop's.

### S8 — keys

- `!` in navigation (no modal, no detail window open, nothing typed) selects the next line that needs the user, the ones the avisos pill counts (`tree::needs_user`): the first one after the selected line in the radar's order, wrapping to the first. One inside a folded project unfolds that project first, so it can be selected. With nothing that needs the user the key does nothing and nothing is redrawn. In the input it is text, like every other shortcut letter.
- `?` in navigation (same condition) opens the legend of the sky as a floating window over the panels, centred like the provider modal and with the lavender halo; while it is open the mode badge reads «LEYENDA», every panel rests, any key or click closes it and does nothing else. In the input it is text.

```
╭ Leyenda ──────────────────────────────────────────────────╮
│  ✻ claude               una sesión que trabaja             │
│  ◈ deepseek 50 min      una en reposo, y hace cuánto       │
│  espera permiso · 3 min necesita tu respuesta              │
│  error · 4 min          terminó con un error               │
│  ∗                      un subagente (rubí: falló)         │
│  ·                      une las sesiones de un proyecto    │
│  proyecto · 2 sesiones  un proyecto plegado                │
╰ cualquier tecla cierra ───────────────────────────────────╯
```

- The legend draws its samples with the very styles the sky uses (the brand colour and bold for the working star, muted for the resting one, amber and ruby for the two alerts), its explanations in quiet text, and fits any terminal the panels fit (it is cut, never wrapped, in a narrow one).
- The input row's legend names them: `/` comando, `i` escribir, `m` proveedor, `j k` mover, `Tab` plegar, `!` avisos, `?` leyenda, `q` salir. In a terminal too narrow for all of it the legend is cut at the right, as today.

## Tasks

- [x] T1 — one-cell glyphs (S7). Route: inline. Commit: `9a57d76`. RED: 17 tests failed on the new glyphs before `theme.rs` changed; GREEN: `cargo test --lib tui::` 719 passed.
- [x] T2 — quota panel: the bar is what remains, quiet when healthy, one line for the providers without a reading (S4). Route: inline. Commit: `342e447`. RED: the quota tests did not compile without `theme::CALM` and the row expectations failed; GREEN: 719 passed.
- [x] T3 — HUD: sentence, avisos pill, «en línea», chips only for a failing service (S2). Route: inline. Commit: the one after `342e447` («feat(tui): keep the telemetry bar quiet»). RED: the new bar tests did not compile against the old `Stats`; GREEN: 721 passed.
- [x] T4 — the sky radar: layout model, drawing over the night sky, scroll, mouse, bottom border (S1, S3). Route: inline. Commit: the one after `5f098a3` («feat(tui): draw the radar as a night sky of constellations»). The card module and its tests are removed; `sky.rs` has 11 unit tests and the board, mouse and end-to-end suites were rewritten for the sky. GREEN: 724 passed. Seen: the real preview at 140×44 shows the four projects.
- [x] T5 — detail panel: mascot header, one state word, titled sections (S5). Route: delegated to one bounded writer (Writer trigger (b): the long-session context backstop; the parent session had already written T1–T4 inline). Commit: the one after `5b65548` («feat(tui): redraw the detail overview»). RED (writer): 10 of 23 detail tests failed on the old overview. GREEN: `cargo test --lib tui::` 727 passed (parent rerun). Seen: the real preview at 140×44.
- [x] T6 — AETHER's panel: small planet header, quiet tool chips, slimmer danger block (S6). Route: delegated to one bounded writer (context backstop). Commit: the one after `7ee7d8a` («feat(tui): give the conversation the room of AETHER's panel»). RED (writer): seven chat tests failed on the old look and the universe tests did not compile without `Figure`. GREEN: `cargo test --lib tui::` 731 passed (parent rerun). Seen: the real preview at 140×44.
- [x] T7 — keys `!` and `?`, input legend (S8). Route: delegated to one bounded writer (context backstop). Commit: the one after `ade772f` («feat(tui): jump to what needs the user with ! and explain the sky with ?»). RED (writer): 22 tests failed with only the new types in place (`left: None, right: NextAlert`, `left: None, right: OpenLegend`). GREEN: `cargo test --lib tui::` 755 passed (parent rerun). Seen: the legend scene of the real preview (`?s=15`).
- [x] T8 — preview scenes and documents that describe the screen. Route: inline. Commit: the one after T7's («docs(tui): describe the Constelación look»). The legend scene of the preview came with T7 (scene 15); `docs/aether-tui.md` gains the section «Constelación: the radar as a sky and the calm rule», which says which earlier sections it replaces. Passive documentation: structural readback only. Whole library: `cargo test --lib` result recorded in L12.

Route evidence: T1–T4 were written inline. The tasks share `theme.rs`, `tui.rs`, `tui/tests.rs` and `preview.rs`, so they are not units with disjoint edit surfaces and are never written in parallel; from T5 on a task may go to one bounded writer at a time, for the context backstop alone.

## Log

- L1 (2026-11-15, user, verbatim): "Quiero que trabajes en el rediseño de la TUI, pero como Gentle Shell está trabajando en esta carpeta, hazlo en un worktree separado (por ejemplo en ../Aether-tui) sobre main para no chocar."
- L2 (2026-11-15, user, verbatim, earlier in the same conversation): "me gusta la idea 1. me gustaria que; siguiendo el diseño que ya posee la tui, mejores el aspecto, que se podria mejorar?"
- L3 (2026-11-15, user, verbatim): "dale, me gusta tu version de la constenlacion V2. solo intenta no llenar todo con estados, hay una sobresaturacion de "● trabajando ⚙ herramienta ◆ permiso ✕ error ○ reposo ∗ subagente" al igual que en la parte de arriba " AETHER │ Observador ● conectado │ Engram ● disponible 127.0.0.1:7437 │ ● 3 activos ◆ 1 espera permiso ✕ 1 error ○ 1 en reposo " cambia el diseño con eso, intenta que se siga viendo bonito, pero no saturado."
- L4 (2026-11-15): worktree `C:\Users\diego\Aether-tui` created with `git worktree add ../Aether-tui -b feat/tui-constelacion main`; its own CodeGraph index initialized. Receipt-driven development reads off for this clone (`gentle-ai review mode status`: decided by clone_local), so no native review is started.
- L5 (2026-11-15): findings on the current screen that the specs answer, from the real preview at 140×44: only two of four projects fit in the radar (a 12×4 mascot per root session); the quota bar's length is what was used while its label says «% restante»; several bright borders at once; four nested rounded windows in the detail; the large planet leaves the chat header empty; two-cell emoji ignore the palette.
- L7 (2026-11-15): S4 as built. The bottom-border note «la barra es lo que queda» of the board is not drawn: the row already reads «N% restante» beside a bar of that share, so the note would only add words. The brand colour of DeepSeek is not lifted (S7): it measures 4.5:1 on the canvas and the brand colours are the desktop's.
- L8 (2026-11-15): T4 as built. The mascot leaves the radar with the cards; the detail header draws it from T5 on, so `sprite` carries a `dead_code` allowance for this one commit. The role names of an open constellation are the engine's reading the detail panel already shows (`detail::Model`), read for the selected star only. The sub-agents of an open constellation are not joined by dots (the board drew them so): each has its own line under the star, which keeps every one selectable and clickable. `tui::observer::tests::an_observer_without_a_feed_leaves_the_sessions_coverage_empty` timed out once in the full suite and once in three runs alone («timed out waiting for facts»); it does not touch the changed code and passes on rerun.
- L9 (2026-11-15): T5 as built by the writer and checked by the parent (diff inside the allowed surfaces, suite rerun, preview looked at). The «Sesión» sheet keeps its two header rows and no mascot; only its state row has the new wording. The blank rows and the gap between the columns belong to no window, so a click there does nothing. In the compact layout the window names are no longer cyan either. A lost sub-agent's «perdido» is muted in its row (S5 names a colour for «falló» only); the lost count stays amber. Parent change on top: counts that do not fit their row read «N subagentes» instead of «1 corriendo · 1 termina…», which the writer had left cut at 120×40. The writer's run was cut once by a server error (HTTP 529) after it had rewritten the tests and was resumed.
- L10 (2026-11-15): T6 as built by the writer and checked by the parent (diff inside the allowed surfaces, suite rerun, preview looked at). «Has a message» is any entry of the conversation except a notice or an error (`Log::started`): a panel without a chat, or one after `/clear`, keeps the large planet. The state pill loses its spinner glyph as well; the live row keeps it. The `⚠` of the confirmation title stays (the ordinary confirmation shares that title and S6 keeps every word). With a conversation the header note has three rows beside the planet instead of seven, so a long `/model` listing may be cut there. `universe::layout(area, Figure)` is now the one place that sizes the planet.
- L11 (2026-11-15): T7 as built by the writer and checked by the parent (diff inside the allowed surfaces, suite rerun, legend scene looked at). The legend has no shadow and does not dim what is behind it: the provider modal's helpers for that are private to `provider.rs`, which was outside the task's surface; it is a bordered window with the lavender halo. «Nothing typed» is read as navigation focus: a draft kept in the input does not disable `!` or `?`, like `q` and `m`. Under the legend the input row shows the badge alone and no shortcut works; the wheel does not close it (it is not a click). `!` searches the tree of every listed row (folded projects included) and unfolds only the project of the line it lands on.
- L12 (2026-11-15): closing evidence. `cargo test --lib` (whole library, parent run after T7): 3040 passed, 0 failed, 14 ignored. `cargo test --lib tui::`: 755 passed, 0 failed, 3 ignored. `cargo check --lib`: the six warnings of the baseline, none new. Commits on `feat/tui-constelacion`, in order: `9a57d76` (T1), `342e447` (T2), `5f098a3` (T3), `5b65548` (T4), `7ee7d8a` (T5), `ade772f` (T6), `62d9ca2` (T7), then the documentation commit (T8). About 2,900 authored lines in eight slices; nothing is pushed and no pull request is open (the chain strategy is the open choice of the user). Next step: the user tries the real terminal (`cargo run --bin aether-tui` in the worktree) and decides how to deliver the branch.
- L6 (2026-11-15): keys of the prototype that are not taken: `h j k l` «saltar de estrella» and `Tab` «siguiente constelación». `j k` keep moving through the lines in order and `Tab` keeps folding, so every existing key and click rule holds; a spatial move can be asked for later.
