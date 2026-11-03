# Recommendation: a session is the workspace
Design proposal only. No production UI, host commands, terminal processes or model requests were changed for these artboards.

## Recommended direction
Use **01 Session studio** for an expanded Thread card. Keep the existing session boundary and visual identity, but put the console **inside** it. Use the compact **02 Card tabs** pattern when Columns has insufficient horizontal room. Keep **03 Console grid** as a possible dedicated monitoring view, not the default way to read a conversation.

These alternatives test different information hierarchies; choosing a direction is not authorization to implement all three views.

| Direction | Best use | Tradeoff |
|---|---|---|
| Session studio | Read what happened and interact with the same session | Needs more width; fewer expanded cards fit |
| Card tabs | Several sessions in Columns or a narrow window | Console and activity cannot both be read at once |
| Console grid | Watch several terminal sessions | More raw output; conversation needs an extra disclosure |

## What should change conceptually
The current app makes you navigate from a card to global Terminal and Assistant panels. The scope is implicit, so you have to remember which session you were inspecting. The proposal makes **ownership visible before interaction**:

1. One session header: task name, provider, project, model, state and hosted/observe-only status.
2. One bounded work area: readable activity, subagents and files, plus its console.
3. One contextual question area: clear session title, suggested questions, one input and an inspectable sharing preview.

Do not turn the card into a configuration dashboard. Program installation, fallback setup and global project analysis belong in settings or a separate global workflow, not in every session question.

## Console behavior
- The embedded console is the real existing PTY session, not a reconstructed transcript. The readable activity alongside it remains an observation view, not a second terminal input.
- The default card is compact. Opening Console reveals it in place; Focus expands the same console inside the selected workspace and preserves session identity. On narrow cards use tabs; do not squash a full-screen TUI into a tiny preview.
- Collapse/hide only changes presentation and subscriptions. It **never** stops the host process. Stop is separate, labelled, and confirmed.
- A hosted terminal can be opened before the first prompt creates a transcript/card. Show a provisional session workspace from `term_spawn` and its `linkedSessionId`, then reconcile the observed card by that exact ID instead of creating a second card.
- Sessions observed outside Radar are read-only. Show 'Observed externally' and no fake input; do not imply that an external terminal can be adopted.
- A finished console remains inspectable while retained by the host; exited input is disabled. Missing host/reboot state says 'Terminal no longer available', not 'reconnecting' forever.
- Keep the card stable under focus/typing. Defer visual completion reordering while a user is interacting with its input, or preserve focus without moving content under their pointer; this is a product choice to validate before implementation.

## How to implement without rebuilding the backend
The existing host is already separate from the window. Reuse the current `term_*` commands and `term-output`/`term-exit`/`term-list` events. Most work is frontend ownership and lifecycle, not a new process architecture.

1. Maintain a session-workspace map keyed by canonical card identity and terminal ID. Do not key by display name, project or provider alone; Gentle Shell children can use a different provider from their parent.
2. Give the console a stable DOM mount within its card. The feed renderer must not destroy/recreate that mount on each event or timer redraw. Move or reuse the same mount when entering Focus rather than cloning its terminal instance.
3. Keep one xterm owner per terminal view. Subscribe only when a console is visible; serialize attach/detach and preserve the existing callback-driven output/reset queue. Fit/resize only after layout is measurable, using ResizeObserver and hidden-panel guards.
4. On collapse or viewport removal, detach the view, not the process. On return, restore the snapshot, then live output. Keep transport state outside replaceable card markup.
5. Route keystrokes only from the focused console; keep the FIFO write path. Respect IME composition and native copy/paste; do not let app shortcuts consume console keys. Provide a keyboard-visible exit/focus control.
6. Preserve reconnect and historical replay fixes: old conversation must not clear a live tool, change current model/state, inflate counters or duplicate subagent cards.

The exact renderer extraction and thresholds should be determined after selecting a board; no new API or backend contract is proposed here.

## Asking the AI: one local conversation, explicit context
The main action should say **Ask about this session**, not just Assistant. Its scope stays visible while typing and while reading an answer.

### Happy path
1. Choose a useful preset or type a question. Presets fill the input; they do not send automatically.
2. Review a compact context summary ('18 observed events · 3 referenced files'). Expand **Review shared context** for the exact preview. Terminal tail is an explicit additional source and is off by default.
3. Allow sharing that preview for this question, then press **Ask Gemini**. Permission remains explicit, local and unchecked by default; simplifying the layout does not eliminate it.
4. Read the answer within the same card. Show a short direct explanation first, followed by Observed / Interpretation / Not observed and source links back to evidence.

### Existing backend integration
Reuse the session-scoped `assistant_preview` and `assistant_ask` requests. Supply the exact session identity, and `actorId` where Claude subagents share a caller session. Do not substitute project-wide scope if a card cannot be resolved. Gentle Shell children keep their own session IDs.

Bind preview, consent and response to the selected scope/context hash. Changing the question, session or terminal inclusion resets consent; a changed scope cancels or discards in-flight output. Do not silently send a newer preview than the one approved. The exact source snapshot should be reviewed against existing backend hash validation before implementation.

Keep Gemini/AGY provenance and any configured fallback visible. Do not activate fallback because a pretty UI hides an unavailable primary. A read-only explanation cannot issue terminal commands or apply fixes; separate those actions even if the input fields sit next to each other.

### Essential states
| State | Display/action |
|---|---|
| Ready | Presets, local scope, small preview summary; no automatic send |
| Waiting for permission | Inline explanation of what will be shared, not a large alarm panel |
| Loading | Pending question, provider, cancel; no frozen terminal input |
| Answered | Synthesis, source-backed facts, labelled interpretations, missing evidence |
| Stale context | Keep answer readable with its snapshot timestamp; offer explicit refresh |
| No observed events | Say what is missing; do not invent project knowledge |
| Provider unavailable / error | Preserve question; explain briefly and allow explicit retry |
| External terminal | Ask can use observed events; terminal-tail option is unavailable |

All model, event and terminal metadata stays text-rendered; never interpolate it as HTML. Context excerpts may contain instructions from logs: they are evidence to explain, not authority to follow.

## Acceptance before production rollout
- Compare studio and tabs at desktop and narrow widths; verify no horizontal page overflow.
- Work in a real Gentle Shell TUI: `/profile`, `/skills`, `/context`, typing, IME, copy/paste, focus and resize.
- Open/collapse/switch/focus repeatedly while output streams; ensure no duplicate input, lost snapshot or hidden subscription.
- Confirm close/reopen preserves the real process and links its single card correctly.
- Verify question scope/actor, exact sharing preview, default-off terminal tail, consent reset, stale-answer behavior and source navigation.
- Check both themes, keyboard navigation, readable contrast and reduced motion.

## Prototype limitations
Artboards use illustrative sessions and local simulated terminal/AI interactions only. No process is executed and nothing is sent to Gemini. They are not proof of WebView rendering, true PTY lifecycle or model correctness. No production implementation is authorized by this design-only request.
