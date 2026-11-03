# Inline consoles and contextual AI
Design-only exploration for Agent Radar. Do not change application source or start terminals/models. Existing feature context: `odd/tasks/session-cards-terminals.md`.

## User request (verbatim)
"Necesito que le des vueltas a como podria quedar el diseño final de esto, ahora mismo me gusta, pero no me termina de convencer, sobre todo el hecho de como se muestran las terminales, yo lo imaginaba como una terminal dentro de los propios cuadrantes (del chat).

generame diseño sobre COMO podriamos implementar lo de las consolas, que me recomiendas, al igual que el diseño y como se implementa lo de preguntarle a la ia algo, ahora mismo, esa parte es la mas FEA, y poco intuitiva"

## Existing system and scope
Read `design/system.md` first. Existing source is `ui/style.css` (tokens/root, .scard, .as-*, .tv-*); existing current UI opens terminal and assistant as global panels, which is the pain point. The new proposals keep console and AI tied to the SAME visible session card. Keep recognizable Radar identity, sans controls, serif narrative, mono operations, agent accents. Artboards must be self-contained HTML with inline CSS/JS/SVG and SYSTEM FONT FALLBACKS ONLY; no links/imports/network/external assets/scripts, no real xterm/library dependency. Use only source-extracted colors and transparency/color-mix from system.md. Provide light/dark switch, keyboard focus, semantic markup, reduced-motion rule and responsive layout (1440x1000 intended, also 900 and390 wide). UI copy and artifacts in English per repository convention.

## Three deliberately different structures
1. `01-session-studio.html` — Session studio (recommended): central expanded session workspace with readable Activity on left and a REAL-LOOKING embedded console on right, inside ONE card boundary. A compact 'Ask about this session' discussion BELOW console/activity, with fixed visible scope and short prompt chips. Second session stays compact below. Main shell can include a restrained sessions rail and small activity/limits area but no global assistant drawer. Both views remain visible; focus mode widens console, collapse never stops host. Tradeoff: strongest context, higher width demand.
2. `02-card-tabs.html` — Focused card: multi-session Columns view, each bounded card has Activity / Console / Ask tabs, switching content in-place. Ask is the third session-local tab, with a short input and contextual prompts, not a settings form. Demonstrate first card console, second card AI answer, third card compact activity. Card can expand/focus without losing identity. Tradeoff: best density, switching hides simultaneous context.
3. `03-console-grid.html` — Console grid: two-by-two session tiles with terminal as primary surface. A clear top strip carries last prompt + state and subagent chips; footer 'Explain this session' expands an inline AI note INSIDE that tile. One tile AI note open, one waiting for input, one working, one completed. Tradeoff: best multiterminal monitoring, narrative history needs disclosure.

## Realistic example content
Project `agent-radar`; session title 'Persistent session terminals'; Gentle Shell · Codex; observed model metadata 'GPT 6.1 · High'; parent session id `7b29…e104`. Task 'Keep terminal sessions alive when Radar closes.' Subagents 'UI worker · Done' and 'Host verifier · Checking'. Files host.rs, client.rs, ui/app.js. Console shows Gentle Shell header, '/profile  /skills  /context', real-looking brief progress and tool lines, '209 Rust checks passed · 2 live checks skipped', and an input prompt. Other sessions 'Session card layout' (Claude), 'Usage collector' (OpenCode), 'History replay' (Gentle Shell); illustrative demo data explicitly marked, not live state.

## AI interaction: remove configuration theatre, not permission
- Strong scope title e.g. 'Ask about Persistent session terminals' + 'This session only · Gemini via AGY'. Distinguish read-only explanation from console commands.
- 3–4 short useful chips: 'Summarize', 'What changed?', 'Any risks?', 'Explain subagents'. Input 'Ask about this session…', primary 'Ask Gemini'. A click fills a question, does NOT auto-send.
- Visible compact context count '18 events · 3 files'; disclosure 'Review shared context' shows EXACT illustrative excerpt. Optional checkbox for terminal tail, OFF by default, update preview when toggled.
- Explicit unchecked permission checkbox 'Allow sharing this preview with Gemini for this question'. No remembered consent implied. Send disabled until a question + permission. Scope/terminal changes reset consent. No network request ever; response marked 'Simulated answer'. Do not pretend actual output.
- Show useful answer typography: concise synthesis, separate 'Observed', 'Interpretation', 'Not observed'; sources chips link to in-page evidence details (not dead buttons). Include stale-context hint/current context status where appropriate. Avoid giant amber permissions block, backend configuration lists or project picker when card already scopes question.
- Ready, loading (brief local timeout), answered/error/retry states where proportionate; live status aria-live polite. Do not indicate a model ran; label prototype simulation prominently.

## Console interaction and safety
- Embedded in its owner card, not global pop-up. Fake console is clearly 'Interactive prototype · no process connected'. Local input can append a harmless 'Demo input; nothing executed' echo with textContent, not command execution. Focus button/collapse/tab actions visibly work. Native resizing area or height controls optional.
- Hide/minimize is visually distinct from Stop. If Stop shown, local confirm and simulated stopped state required; do not introduce destructive real effects. Card says 'Host keeps running when view is collapsed' as intended production behavior, with simulation disclaimer.
- Never silently attach a terminal to observe-only sessions: show 'Observed externally · console unavailable' for one external session if it helps explain ownership.

## Definition of done for each artboard
High-fidelity standalone visual direction, not production implementation. Header names direction and tradeoff in an unobtrusive prototype banner. Main buttons and tabs work locally; no dead main actions. No external URLs/resources, no use of innerHTML for user input. Check token/font palette against system.md and JS syntax locally. Report file path, interaction features, structural checks, colors/fonts used, and limitations (no real browser pixel proof unless available). Do not write manifest/system/brief or feature task doc; parent owns them.
