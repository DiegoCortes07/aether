# Integrated workspace: preserve Radar's strengths
Design proposal only; no production changes authorized.

## Updated recommendation
Prefer `04-radar-workspace.html` over the previous terminal-forward directions. The user explicitly values remaining quota, estimated exhaustion, model-aware subagents and styled agent replies. Keep these simultaneous; the console is a secondary interaction surface inside its session, not the primary reading experience.

## Information hierarchy
1. Persistent account usage: remaining percentage, window/reset, timestamp/source, conditional exhaustion estimate.
2. Session conversation: prompt and richly rendered response, preserving the existing serif narrative and compact operation chips.
3. Visible child work: parent-owned subagent cards with observed model, effort when available, actual current task/tool and state.
4. Embedded console: expand for real interactive control, hide without stopping the process.
5. Contextual AI explanation: local to the session or explicitly selected child; never confused with a terminal command.

## Reuse rather than replace
- Keep existing usage model and `forecastFor` semantics in `ui/app.js`. Quota is account-wide: parent and child calls may share one pool; do not sum model percentages or infer per-session remaining quota.
- Reuse observed lineage and session models for children. Display provider/model/effort only when present. A model's label is not evidence of subscription quota or cost.
- Keep styled agent messages from transcript observation separate from raw PTY stream. Console output is not automatically an agent reply; do not scrape and prettify ANSI output as authoritative narrative. Some replies arrive only when the agent writes a completed block.
- Preserve stable console mounts and asynchronous queues from the prior implementation recommendation. Opening it must not replace the conversation or cover usage.
- If later exposing 'Ask about this child', bind child session identity (and Claude actorId where required), preview and consent. Never silently fall back to a broader parent/project scope.

## Forecast rules
A remaining-time estimate requires sufficiently fresh measurements and a positive observed rate. Distinguish **reset time** from **estimated time to exhaust**. The prototype example42% remaining at28percentagepoints/hour yields1.5hours; reset in2h10m means possible exhaustion before reset. Label this approximate and pace-dependent.

Waiting/no limits/expired/stale states are not zero quota. A stale reading can remain visible with its original timestamp, but its exhaustion forecast should not be presented as current. If a provider does not report quota, show 'Not reported', even when its activity is visible.

## Responsive and accessibility intent
Desktop: readable main session plus sticky usage rail. Narrow window: compact usage summary remains available above the conversation, with details in place. Do not require leaving the session or opening a detached global modal to see remaining usage. Nested roles/states have text labels; color supports rather than replaces meaning. Keyboard focus and reduced motion remain supported.

## Tradeoff to validate
More context is visible at once, but density increases. Use subagent disclosures and a collapsed console to reduce noise, not hide usage or flatten child identity. User selection and browser validation remain required before production implementation.
