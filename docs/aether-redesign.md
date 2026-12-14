# Aether conversation redesign · integration notes

Use `/interfaz riel`. The classic interface remains available. The left rail groups agents by project; the center gives the transcript the most room. The right rail contains the orbit, project, activity and reported quotas. Attention, activity, completion, failure, inactivity and missing observations have different symbols as well as colors. An idle terminal is **not** proof that a mission completed.

## Reading and acting

- **Your messages:** a compact right-aligned surface with no border, with its time beside it only when available. Click the fold label or press **Alt+U**. The count is based on wrapped rows, not input newlines.
- **Aether:** each turn is signed once, `✦ Aether` and the model the engine reported. Calls, sources, time and effort are one line under the signature; **Ctrl+O** opens it whole. **Alt+S** moves among headings; **Alt+O** toggles the marked one. See [reading a conversation](chat-reading.md).
- **Click a message, or press Alt+M,** to choose it and see what can be done with it. **Select text inside one completed answer** to show Copy, Quote and Regenerate for that passage. **Alt+Y** copies the answer, **Alt+C** quotes the selection, **Alt+R** requests a new wording of that answer. Without a selection Alt+R retains the integration shortcut. Regeneration is not a replay: it requests text only, never dispatches the returned text as actions, does not resend the original task or attachments, and does not replace persisted history. Resolve outstanding questions first.
- **Draft:** type `/` for commands, `@` for a file, **Alt+V** for a clipboard image, **Alt+Enter** for another line. **Enter** sends or queues through the ordinary input path. Use **↑** on an empty draft to recover a queued message. The bottom row fits controls to the available width. `/model`, `/effort` and `/context` remain available.
- **Review:** use **!** for Bandeja. A launch proposal keeps the existing keys **1** to confirm, **2** to cancel; **3** on a supported launch asks for a modification instead of approving it. Read the proposal before deciding. This is not automatic permission to act.

## Coverage of the eleven additions

This table describes code paths, not a declaration that all runtime checks passed.

| # | Implementation and how to inspect it | Limits / evidence still needed |
|---|---|---|
| 1 | A change of responding model adds a previous → new divider with the local context or resume status. A window cut can mark partial context. | A submitted window or a resume request is not proof that a provider retained everything. No reconstruction of receipts for old history. |
| 2 | A live plan distinguishes ✓ done, ◉ current and ○ pending when the engine supplied a plan. Completed activity groups show counts, subjects and measured duration. **Ctrl+O** exposes calls and repetitions. | Unknown times are not zero. File operations are not evidence of a verified file change. A distinct-file total is not available for all tools. |
| 3 | **F4** cycles General → Agente → Memoria. [Inspector fields](aether-orbit.md) come from the current selection and the active conversation. | The selected hosted mission supplies its managed branch and available commit counts. Clean/changed requires a complete worktree observation. Successful local `/compact` events are counted separately from cuts; neither supplies a provider percentage. A narrow screen uses the conversation region. |
| 4 | Auto-growing draft, Adjuntar, Enviar, command suggestions, model, effort, mode, context and queue. Attach starts the existing file completion path. | Images use the clipboard shortcut. Some controls require a supported provider or more width. Context opens the existing report, not an estimated percentage. |
| 5 | Drag either visible divider; the split is kept in memory during a drag and saved on release. **Alt+[** / **Alt+]** hide or restore a side. | A failed settings write is reported. Verify mouse capture and restoration in a real terminal. |
| 6 | **F7** opens and closes Concentración. **Alt+1…5** selects Conversación 18/64/18, Concentración 0/100/0, Supervisión 28/44/28, Lectura 0/75/25, Desarrollo 20/55/25. [Column details](aether-columns.md). | These are layout targets, not usage percentages. Gutters, integer cells, minimum widths and compact fallbacks constrain actual sizes. |
| 7 | Background `#0B0D12`, panels `#141720`, your messages `#192333`, selection `#1B2638`, text `#E8EAF0`, muted `#929BAD`, Aether `#A89BFF`, activity `#56D4DD`, success `#70D6A4`, warning `#E9B872`, error `#F08080`. | Terminal palette support varies. Validate motion and focus with an interactive terminal. |
| 8 | The orbit uses observed root sessions, status symbols and attention emphasis. Click a visible satellite to select its session and open detail. | Finished sessions leave the orbit; folded projects and terminal dimensions affect visibility. No observation is not a completion signal. |
| 9 | **F6** opens the [code reader](aether-code-reader.md). **Tab** changes block, **F2** numbers, **z** folds, **F11** enlarges, **Ctrl+C** copies, **Esc** closes. | Completed fenced blocks only; lightweight coloring, no external grammar service. |
| 10 | Mission cards show activity, observed commits/files and **Ver pregunta**. Click to open a unique pending item on the same hosted terminal. Launch decisions use the existing confirmation parts and routes. | Missing, dismissed or ambiguous questions require **!**. The link never answers. The card includes the six redacted brief fields when delegated, not checkpoint or file contents. Modification uses the draft rather than a field-by-field editor. |
| 11 | Quoted lines use a violet rule in the bubble. **Alt+G** goes to the current or most recent quoted response. | A missing or ambiguous source is reported rather than guessing. The shortcut does not reload a different chat. |

## Review boundaries

The universal-memory and continuation missions also touch conversation windows, response events and the panel loop. Reconcile those seams before integration. Preserve receipt identity across history replacement, window moves and eviction. Do not promote a chosen model into an observed answer model. The redesign does not grant new permissions, run a live provider probe or require changes to stored chat history.

## Evidence

- **Terminal captures**: [before](aether-redesign-before.md) at `55f6310` and [after](aether-redesign-after.md). Compare the two speakers, 140×44 folded and expanded tools, 110×40 single quota line, and 96×40 compact layout. The after gallery also includes 168×52 quoted and folded/expanded messages, Agente, Memoria and the 96×24 code reader.
- These are Rust TestBackend fixtures rendered by `tui::preview::write_the_preview_page`, not a live account. The preview contains 60 scenes (55 at baseline). Only selected frames are checked in. Text captures omit color; Rust assertions check RGB values, contrast, fade order and cell bounds.
- **Original proposals:** the first maps to Riel, its mission groups and attention order, the composer, orbit and inspector; the later one to speaker-specific rendering, user folds, response metadata, independent sources, selections and quote targets. Classic remains the fallback below 100 columns. At narrow widths use the commands and keyboard controls rather than looking for hidden dividers.
- **Controls and data boundaries tested:** mock provider receipts distinguish partial context from an unconfirmed resume; source folds preserve raw text with an attribution header; opening a unique pending question never answers it. A regeneration produces one text completion without history mutation or dispatch, and a pending question blocks it. The reader returns the unmodified code. Presets, widths, drag clamping, settings validation and the inspector cycle have direct tests. Scripted terminal tests exercise selection, keyboard/mouse actions, scrolling, streaming, search and history.

### Verification record

| Check | Observed result |
|---|---|
| Installed wrapper | `aether-worktrees verify --quick` and `--full` rejected the existing `build` key before executing any checks. Used the configured equivalents in `.aether/project.json`; did not edit the project configuration. |
| `node scripts/verify.mjs quick` | Both Rust checks passed. Node: 126 passed, 3 skipped. An earlier attempt was stopped in the admission queue before execution. |
| Focused Rust runs | Initial integrated run: 1,857 passed, 73 failed, 16 ignored. Subsequent focused passes reduced failures to 19, then 3, then **142 passed / 0 failed**. Fixed compile errors, layout clipping, cursor and caption placement, stale assertions, theme contrast and fold offsets. |
| Independent inspection | Found a hidden-left regression in Concentración and Lectura. Corrected the layout predicate and rechecked. No live permission test or external action. |
| First `node scripts/verify.mjs full` | 6,676 passed, 62 ignored, 1 failed: `observer::build_id::tests::the_build_id_is_the_digest_of_the_source_tree_it_was_built_from`. The script stopped before the other suites. The embedded hash stayed unchanged after source edits in a shared Cargo target. No hash check was bypassed. |
| Isolated Rust verification | **1,938 passed, 0 failed, 16 ignored**, including the original build digest, TUI, regeneration and handoff checks. Preview: 1 passed when explicitly enabled. The fixture regression now shows the agent count, disclosure, shared activity symbols and Aether at the center of the orbit. |
| Final configured runner | Run `node scripts/verify.mjs full` with a checkout-specific `CARGO_TARGET_DIR` on clean HEAD. Use the resulting receipt to check the current commit, `passed`, `completeRun` and `failedTests`. This document cannot certify its own commit. |

### Remaining checks and constraints

This is automated terminal evidence, not a manual drive of a real terminal, a live model switch, a real dispatch or a system clipboard interoperability trial. Verify those separately only with explicit permission. Check motion, focus, mouse capture and persistence on a fresh launch in the target terminal. Provider-specific availability governs model, effort, context and quota fields. No new CLI or persisted conversation format; no separate CLI differential run. Coordinate the conversation-window and continuation changes at integration. The canonical full-run result for a clean commit is the runner's worktree-local `aether-last-verify.json`, not a fabricated approval or a percentage in the UI.
