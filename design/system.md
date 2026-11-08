# Agent Radar visual system
Extracted from `ui/style.css` and `ui/index.html`. These are existing application values, not a new brand. Artboards are standalone proposals, not production changes.

## Colors
Source: `ui/style.css`, `:root` and `:root[data-theme="dark"]`.

| Token | Light | Dark | Use |
|---|---|---|---|
| --paper | #e8ecf0 | #11171e | App canvas |
| --sheet | #f4f6f8 | #19212a | Cards and surfaces |
| --ink | #17202b | #e6ebf1 | Main text |
| --muted | #5b6776 | #909cab | Secondary text |
| --rule | #c9d1da | #2b3643 | Dividers |
| --wash | #dde3ea | #222c37 | Recessed surfaces |
| --amber | #a8650a | #f0b44c | Waiting, attention |
| --amber-bg | #f6e7c8 | #3a2f17 | Attention background |
| --red | #b3261e | #ff8a80 | Failure, destructive action |
| --claude | #b8501f | #ee8a5e | Claude identity |
| --codex | #1b8265 | #45c9a0 | Codex identity |
| --opencode | #2a5cc4 | #78a2ff | OpenCode identity, focus |
| --agy | #7448bc | #b794ff | AGY / AI explanation identity |
| --gentle-rose | #d98da5 | #efacc1 | Gentle Shell source edge and rail (`ui/style.css`) |
| --k-run | #b45309 | #f2b25a | Shell operations |
| --k-read | #1d6bb8 | #7db4ff | Reads |
| --k-write | #17803f | #58d68d | Writes |
| --k-agent | #7a3fc0 | #c9a6ff | Subagents |
| --k-mem | #0e7c86 | #5fd3dc | Memory |
| --k-other | #5b6776 | #909cab | Other operations |
| --ok | #17803f | #58d68d | Success |
| --on-hue | #ffffff | #0e141b | Text on agent color |

Use --ink/--sheet for important copy. Agent colors identify, never replace a textual state. Borders are decorative, not the only control affordance. Transparent is allowed; derived color-mix surfaces must use these tokens only.

## Typography
Source: `ui/style.css`, font declarations and root variables.
- Product sans: `"Instrument Sans", "Segoe UI", system-ui, sans-serif`.
- Narrative serif: `"Source Serif 4", Georgia, serif`.
- Operations mono: `"Geist Mono", ui-monospace, Consolas, monospace`.
- Pixel face (labels, counters, brand only): `"Silkscreen", "Segoe UI", system-ui, sans-serif`, bundled in `ui/fonts` (SIL OFL, `silkscreen-OFL.txt`). It is the one font exception for the retro layer; body text never uses it.
- Standalone artboards must use **system-only fallbacks**: `"Segoe UI", system-ui, sans-serif`; `Georgia, serif`; `ui-monospace, Consolas, monospace`. No font loading.
- Existing sizes: body 14px/1.45; topbar brand 15px/600; card identity 13px/600; section label 10px/600 uppercase; metadata 11–12.5px; narrative14.5px/1.55; terminal13px; assistant13px.

## Geometry and spacing
Source: `ui/style.css`, `.topbar`, `.btn`, `.scard`, `.sc-zone`, `.as-*`, `.tv-*`.
- Observed spacing values: 2,3,4,5,6,7,8,9,10,12,14,16,18px. Use these as building blocks, not a newly invented token scale.
- Radius: 5px inline code;6px tools;8px buttons/inputs;9px nested cards;10px messages;12px dialogs/compact cards;14px session cards;999px pills.
- Card:1px rule,3px agent identity edge,12px16px14px padding; max-width820px in existing Thread (proposals may explore wider workspaces).
- Assistant shadow: `0 18px 44px rgba(10,16,28,0.28)`.
- Terminal shadow: `0 22px 60px rgba(10,16,28,0.34)`.
- Card shadow: `0 1px 2px rgba(10,20,30,0.06)` plus agent-tinted ambient shadow.

## Components and interaction rules
Source: `ui/style.css` `.sc-*`, `.as-*`, `.tv-*`; `ui/index.html` topbar.
- Header: brand, Thread/Columns navigation, global status/utilities.
- Session is the ownership boundary: provider, project, state, model, subagents, touched files.
- Sans for controls; serif for explanations; mono for raw console, file paths and metadata.
- Console is hosted separately from its UI; hiding or collapsing a view must not imply stopping its process.
- AI answers distinguish observed facts, interpretation and missing evidence. Explicit sharing permission and inspectable context must remain; making them clearer must not silently authorize sending.
- Keyboard focus:2px solid --opencode with2px offset. Text-labelled controls. Native details/summary and buttons preferred.
- Reduced motion: disable animations and smooth scrolling. Designs use no essential animation.

## Code metaphors (the design language)
Radar is an interface for watching models work, so every visual decision should be explainable with something a developer already reads. Prototype: `design/thread-graph.html`.

| Element | Metaphor | Rendering |
|---|---|---|
| Session | A thread in `git log --graph` | One vertical rail per session in the agent colour; a node per step (Sent filled, others hollow) |
| Sub-agent | A branch | Forks off the parent rail with a rounded elbow; shown as one collapsed line (`<details>`), opens to editor-like tabs (`⑂ Respuesta`, `● Enviado n`, `⎇ Subagentes n`, `± Archivos n`) showing one section at a time in a box that scrolls on its own; the chosen tab survives redraws; `merged 0` when it finishes |
| Earlier turn | A `git log --oneline` line | Inside `N turnos anteriores`, one `<details>` per turn: `#2 14:02 prompt… · 3 herramientas` and the last reply under it; each opens on its own |
| State | An exit code | Glyph + word, always: `…` working, `?` needs you, `–` idle, `0` finished, `1` failed |
| Quota window | A CLI progress bar | 20 segments, ink for used, rule for left, hatched amber up to the forecast, `▲ forecast: runs out before reset`, `resets in <b>2h 14m</b>` |
| Quota reset | A cron tick | `↻` marker on a 24 h line with a "now" cursor; only resets that fall inside the day |
| Question to Antigravity | A prompt | `?>` input inside the card, anchored by a chip (`ask → claude → writer-ui`) |
| Agent actions | Log lines | `$ run`, `← read`, `→ write`, `⑂ agent`, `◆ mem`, coloured by `--k-*` |

A Gentle Shell child that continues in another provider keeps one rail: the line shows a gradient from the parent colour to the child colour, with a text line naming both.

## Colour in three layers
Never mix layers. Neutral paper and ink carry everything else.
1. **Identity** (`--claude --codex --opencode --agy`): who it is. Only the 3px card edge, the rail, the agent name and the character.
2. **State** (`--amber --red --ok`, `--muted` for idle): how it is going. Always paired with a glyph and a word.
3. **Operation** (`--k-*`): what it did. Only the tool glyph, like syntax highlighting.
Meters and surfaces are ink and rule, not an identity colour; amber only means attention or forecast.

## Character contract
Gentle Shell source sessions use a 12×12 crisp rose sprite with fixed petal and leaf colours in `ui/style.css`; source identity takes precedence over the provider sprite without changing provider metadata. Native aggregate Columns headers remain provider identities. State labels and operation colours remain independent.

Characters are decorative (`aria-hidden`) and redundant with the state text.
- **Grid**: 12×8 pixels, drawn crisp. Sizes: `lg` 6px/pixel (card header), `md` 4px (columns, matrix), `sm` 3px (sub-agent). Existing app sprites use 3/2/4px; the prototype scales are proposals.
- **Family**: one shared body (8 wide, 2 feet). Only the crest on row 0 identifies the agent: Claude twin ears, Codex flat cap, OpenCode wide ears, Antigravity antenna.
- **Sub-agents** use the same sprite in the parent's colour at `sm`, so lineage reads without text.
- **Poses express state through shape, not only colour**:

| State | Eyes | Mouth | Extra | Motion |
|---|---|---|---|---|
| working | open | neutral | none | bob, slow blink |
| needs you | open | neutral | raised arm (accent) | wiggle |
| idle | closed (thin line) | neutral | none | breathe |
| finished | open | smile | sparkle (accent) | none |
| failed | red | frown | none | two short shakes |

- Eyes and mouth use `--sheet` so they contrast with the agent body in both themes.
- Implemented in the app (`ui/style.css`, "Character poses"): the poses above are painted by `::after` on the real 12×8 sprites, per agent, driven by `data-state` on the card head (`.sc-head`), the sub-agent title (`.thread-child-title`) and the Columns header (`.col`). Eyes and mouths sit at each sprite's own coordinates, so the generated rules are per agent; regenerate them if a sprite changes.
- Open follow-up: the app's sprites (`.mascot`, `ui/style.css`) use their own brighter hues (`--mc`); decide whether to fold them into the identity tokens above.

## Agent text blocks
Three block kinds, so the output reads like a log with comments, not a chat:
- **Narrative** (the agent explaining): serif 14.5px/1.55, no box.
- **Action** (a tool call): one mono line, 12.5px, glyph coloured by `--k-*`, target truncated with an ellipsis.
- **Finding** (a conclusion or error): serif, 3px left edge in the agent colour on `--wash`.

## Asking Antigravity
- Always anchored to one session or sub-agent; the chip names the target. No project-wide mode in the card.
- Answers split into three tagged blocks, each with its own glyph so colour is not the only cue: `● observed`, `◐ interpretation`, `○ not known`.
- Sharing stays explicit: the checkbox lists what would be sent and nothing is sent until ticked.
- `?` on a focused session card opens Ask for it.

## Retro layer (subtle)
Prototype: `design/retro-branches/01-retro-thread.html`. Implemented at the end of `ui/style.css` and in `ui/app.js`; tests in `ui/retro.test.cjs`. It changes shape and rhythm, never colour or meaning.
- **Frame**: session cards, buttons and the view selector use a one-step notched corner (2px for controls, 4px for cards) instead of a radius; buttons have a 2px lower lip that disappears when pressed. Clipping removes outer glows.
- **Pixel face**: Silkscreen 9–14px for zone labels, side-panel titles, brand and the counters. Never for sentences.
- **Git in the card**: `HEAD → project` in the header (identity colour only), a 7-hex hash at the end of each turn header, and a decorative `+++--` diff bar per touched file (the numbers stay in the chip).
- **Status strip**: `… working · ? needs you · 0 finished · 1 failed` counters (glyph + word + number) and a 5-line `git log --graph` minimap under the top bar.
- **Motion in steps**: entrances, branch elbow, meter fill and the view wipe use `steps()`; a finished branch merges back once (character runs to the rail). Everything stops under reduced motion; none of it carries information.
- **Colour layers unchanged**: HEAD and rail use identity; counters use state; the `+` of the diff uses operation (`--k-write`); the `-` is ink at reduced opacity, not red, because red means failure.

## Artboard self-check
Every artboard must contain only the color tokens above, their transparent/color-mix derivations, and system font families above. No external assets or network/model calls. Check light/dark palettes, keyboard focus, labels, reduced-motion handling, and visible prototype disclosure.

## AETHER screen
Implemented in `ui/aether.js` (DOM) and `ui/aether-render.js` (canvas); tests in `ui/aether.test.cjs` and `ui/aether-cabin.test.cjs`. A game HUD over a code universe, inside the same rules as the rest of the app.
- **Agents are their characters**: the canvas paints the same 12×8 sprites as `.mascot` (crest per agent, Gentle Shell rose) on a spawn pad, with the pose rules above (idle closes the eyes, failed turns them red, finished adds a sparkle). Sub-agents orbit as the same character, small, in the parent's colour.
- **State as exit code** on every tag and in the party: `… trabajando`, `? esperándote`, `– en reposo`, `0 terminado`, `1 fallido`. The header counters use the same glyphs.
- **Code layer**: dot matrix, retro floor, target brackets with `sys://aether` readouts, orbit rings labelled as comments (`// trabajando`), and a ring of source around the entity (`aether.estado = "pensando"; …`) whose cursor sweeps it. All of it stops under reduced motion.
- **Party** (left): one member per agent; one opens at a time (facts, sub-agents as a `├─` tree, "Preguntar a AETHER" fills the bar and sends nothing). Opening a member or clicking its body on the canvas puts the same target lock on it.
- **Console** (left, `aside.ae-console`, ≈404px; ≈340px under 1100px; above the chat under 820px): opens when an agent is selected (click its body on the canvas, its party member, or the Thread card's "Preguntar a AETHER") and replaces the party until it closes. Head: sprite, `name · role`, `HEAD → project · model`, the exit-code state and `×`. Then the question it waits on (amber banner, only if known), the last 40 lines of its activity, the sub-agents as a `├─`/`└─` tree and a foot with `seguir en vivo` plus `solo lectura · cerrar no detiene el proceso`. Lines are `HH:MM`, a glyph per kind coloured by `--k-*` (`$` run, `←` read, `→` write, `⑂` agent, `◆` memory, `0`/`1` exit), and the target in mono; what the agent says is serif; a finding is a block on `--wash` with a 3px identity edge. A blinking caret closes the list only while the agent works. It updates in place: with `seguir en vivo` off, or scrolled up, the scroll holds and a `↓ N líneas nuevas` pill counts what arrived. The screen is always dark, so the console carries the dark values of `--wash` and `--k-*`. Caret, slide-in and fresh-line flash run only without reduced motion.
- **Scope**: selecting an agent scopes the chat to its session: the chip reads `→ name · role ×` (`data-scope="session"`, `×` named "Volver a AETHER general"), the input asks `Pregúntale a AETHER sobre <name>…`, and `aether_say` carries its `sessionId`. `×` on the console or the chip, `Esc` inside the AETHER view, or a click on empty canvas goes back to general: console closed, party back, chip `→ todos · N agentes`, keyboard in the input. Selecting the same agent again also goes back.
- **Chat** (right, always visible, ≈464px; ≈400px under 1100px; a bottom sheet under 820px): a notched glass `aside` with the header (`AETHER` in mono caps plus the scope chip `→ todos · N agentes`), the thread and the composer under it (scope note, quick answers, `aether>` bar, send, chips). The settings drawer takes its place while open, so the two never overlap; the universe re-centres in the width the party (or the console) and the chat leave free.
- **Answer card** (`.ae-ans`, only for what AETHER says as its final answer): `--ae-glass`-family surface, `--notch-4`, a 3px `--aether-soft` edge on the left; meta line (`◈ AETHER`, time, 7-hex hash) in mono, the first paragraph as a 16px serif lead, then paragraphs and lists in 14px serif; `code` in mono, **bold** in the serif bold; `● Observado`, `◐ Interpretación` and `○ No se sabe` as dashed-top sections with a mono uppercase label (the unknown one dimmed). All text goes in with `textContent`. Steps fold under `N pasos · M fallaron`, closed unless the user opens them.
- **Pending card** (`.ae-pending-turn`, `aria-busy`): while a turn is busy it is the only thing the turn shows besides its folded steps: `AETHER está investigando · N pasos`, the latest tool line, a static skeleton (it shimmers only without reduced motion) and `La respuesta aparece completa cuando termine.` Text said on the way is a folded step, never the answer.
- **Frame**: notched glass panels (`--notch-2`/`--notch-4`), Silkscreen for labels and counters only, mono for anything that reads as code, serif for what AETHER says.
