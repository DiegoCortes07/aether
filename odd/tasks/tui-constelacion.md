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

- The header carries the mascot of the selected session (the 12×4 sprite the cards used to draw) at its left, when the panel has room for it.
- The header says the state once, as a word in its colour, with no glyph and no «● vivo»; a mirror that is not live still says so in amber.
- The four windows of the overview are titled sections (key cap, title, a hairline) instead of nested rounded boxes, and their rows carry no state glyph: counts and names as text, the running tool marked «ahora».
- Opening a window, its keys, its clicks and the «Sesión» sheet do not change.

### S6 — AETHER's panel, from the approved board

- The header shows the small planet at the right, with the state pill (no glyph) and the effort and memory line at its left; the large planet stays for a conversation with no message yet.
- A tool chip is quiet (neutral text on the pill colour) and says nothing when it went well; a failed one adds «falló» in ruby.
- The danger confirmation keeps its text and uses one stripe row and a ruby bar at its left instead of two stripe rows.

### S7 — one-cell glyphs

The two-cell emoji leave the screen: Gentle Shell is `❀`, DeepSeek `◈`, OpenCode `ϟ`, an unknown agent `◇` and a permission wait `◆`, each in its own colour and one cell wide. None of them has an emoji form a console could swap in. The brand colours stay the desktop's.

### S8 — keys

- `!` in navigation selects the next session that waits for a permission or has an error (it wraps; nothing happens when there is none).
- `?` in navigation opens the legend of the sky as a floating window; any key closes it.
- The input row's legend names them: `/` comando, `i` escribir, `m` proveedor, `j k` mover, `Tab` plegar, `!` avisos, `?` leyenda, `q` salir.

## Tasks

- [x] T1 — one-cell glyphs (S7). Route: inline. Commit: `9a57d76`. RED: 17 tests failed on the new glyphs before `theme.rs` changed; GREEN: `cargo test --lib tui::` 719 passed.
- [x] T2 — quota panel: the bar is what remains, quiet when healthy, one line for the providers without a reading (S4). Route: inline. Commit: `342e447`. RED: the quota tests did not compile without `theme::CALM` and the row expectations failed; GREEN: 719 passed.
- [x] T3 — HUD: sentence, avisos pill, «en línea», chips only for a failing service (S2). Route: inline. Commit: the one after `342e447` («feat(tui): keep the telemetry bar quiet»). RED: the new bar tests did not compile against the old `Stats`; GREEN: 721 passed.
- [x] T4 — the sky radar: layout model, drawing over the night sky, scroll, mouse, bottom border (S1, S3). Route: inline. Commit: the one after `5f098a3` («feat(tui): draw the radar as a night sky of constellations»). The card module and its tests are removed; `sky.rs` has 11 unit tests and the board, mouse and end-to-end suites were rewritten for the sky. GREEN: 724 passed. Seen: the real preview at 140×44 shows the four projects.
- [ ] T5 — detail panel: mascot header, one state word, titled sections (S5). Route: inline. Commit: —
- [ ] T6 — AETHER's panel: small planet header, quiet tool chips, slimmer danger block (S6). Route: inline. Commit: —
- [ ] T7 — keys `!` and `?`, input legend (S8). Route: inline. Commit: —
- [ ] T8 — preview scenes and documents that describe the screen. Route: inline. Commit: —

Route evidence: every task is written inline. The tasks share `theme.rs`, `tui.rs`, `tui/tests.rs` and `preview.rs`, so they are not units with disjoint edit surfaces; no writer trigger holds.

## Log

- L1 (2026-11-15, user, verbatim): "Quiero que trabajes en el rediseño de la TUI, pero como Gentle Shell está trabajando en esta carpeta, hazlo en un worktree separado (por ejemplo en ../Aether-tui) sobre main para no chocar."
- L2 (2026-11-15, user, verbatim, earlier in the same conversation): "me gusta la idea 1. me gustaria que; siguiendo el diseño que ya posee la tui, mejores el aspecto, que se podria mejorar?"
- L3 (2026-11-15, user, verbatim): "dale, me gusta tu version de la constenlacion V2. solo intenta no llenar todo con estados, hay una sobresaturacion de "● trabajando ⚙ herramienta ◆ permiso ✕ error ○ reposo ∗ subagente" al igual que en la parte de arriba " AETHER │ Observador ● conectado │ Engram ● disponible 127.0.0.1:7437 │ ● 3 activos ◆ 1 espera permiso ✕ 1 error ○ 1 en reposo " cambia el diseño con eso, intenta que se siga viendo bonito, pero no saturado."
- L4 (2026-11-15): worktree `C:\Users\diego\Aether-tui` created with `git worktree add ../Aether-tui -b feat/tui-constelacion main`; its own CodeGraph index initialized. Receipt-driven development reads off for this clone (`gentle-ai review mode status`: decided by clone_local), so no native review is started.
- L5 (2026-11-15): findings on the current screen that the specs answer, from the real preview at 140×44: only two of four projects fit in the radar (a 12×4 mascot per root session); the quota bar's length is what was used while its label says «% restante»; several bright borders at once; four nested rounded windows in the detail; the large planet leaves the chat header empty; two-cell emoji ignore the palette.
- L7 (2026-11-15): S4 as built. The bottom-border note «la barra es lo que queda» of the board is not drawn: the row already reads «N% restante» beside a bar of that share, so the note would only add words. The brand colour of DeepSeek is not lifted (S7): it measures 4.5:1 on the canvas and the brand colours are the desktop's.
- L8 (2026-11-15): T4 as built. The mascot leaves the radar with the cards; the detail header draws it from T5 on, so `sprite` carries a `dead_code` allowance for this one commit. The role names of an open constellation are the engine's reading the detail panel already shows (`detail::Model`), read for the selected star only. The sub-agents of an open constellation are not joined by dots (the board drew them so): each has its own line under the star, which keeps every one selectable and clickable. `tui::observer::tests::an_observer_without_a_feed_leaves_the_sessions_coverage_empty` timed out once in the full suite and once in three runs alone («timed out waiting for facts»); it does not touch the changed code and passes on rerun.
- L6 (2026-11-15): keys of the prototype that are not taken: `h j k l` «saltar de estrella» and `Tab` «siguiente constelación». `j k` keep moving through the lines in order and `Tab` keeps folding, so every existing key and click rule holds; a spatial move can be asked for later.
