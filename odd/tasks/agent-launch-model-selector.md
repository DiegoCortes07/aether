# Agent launch model selector
TUI-only model selection for the agent being created; Aether's own /model setting and desktop behavior remain separate.
Branch: aether/unified-cache-direct-providers-477dd0. Preserve the existing Usage phase before optional direct HTTP providers.

## Specs
- S1: "Agregar un selector de modelo en pantalla en el flujo de creación de agentes de Aether (similar al comando actual /model) para elegir el modelo con el que se inicia el agente."
- S2: "Al pedir crear o iniciar un agente (por ejemplo: 'quiero un agente de gentle shell con el profile x'), debe aparecer en pantalla la lista de modelos disponibles para ese agente (incluyendo las opciones de Gentle Shell para elegir el modelo del orquestador, así como para Claude, AGY o Codex)."
- S3: "Mostrar siempre solo los modelos disponibles para ese agente específico."
- S4: "Integrarlo sin romper los guards de seguridad ni el flujo de las fases ya en curso."
- S5: "En la TUI (recomendado)" (selected by the user). Desktop unchanged.

- S6: "Sí, completar la integración con Gentle Shell" (selected by the user). Scope expansion approved in principle; the exact external repository path and edit scope must be established before external access.

## Tasks
- T1 | S2-S3,S6 | route: parent exploration + bounded writer | blocked: waiting for the human to identify and authorize the Gentle Shell repository path | CLI catalog portion verified in 51af7fb; Gentle source and its acceptance checks remain unavailable, not guessed.
- T2 | S1-S5 | route: bounded implementation + parent corrections | done for the selector mechanism and supported CLIs (Gentle catalog remains T1) | commits: 51af7fb, c26e8cd.
- T3 | S1-S5 | route: parent runtime + independent source verifier | done for implemented CLI scope: 55 focused tests, synthetic rendering, public differential, reviewable commits | external Gentle acceptance remains in T1 | commits: 51af7fb, c26e8cd.

## Log
### L1 — Original request (verbatim, repeated twice by user)
Objetivo: Agregar un selector de modelo en pantalla en el flujo de creación de agentes de Aether (similar al comando actual /model) para elegir el modelo con el que se inicia el agente. | Contexto: Al pedir crear o iniciar un agente (por ejemplo: 'quiero un agente de gentle shell con el profile x'), debe aparecer en pantalla la lista de modelos disponibles para ese agente (incluyendo las opciones de Gentle Shell para elegir el modelo del orquestador, así como para Claude, AGY o Codex). | Restricciones: Mostrar siempre solo los modelos disponibles para ese agente específico. Integrarlo sin romper los guards de seguridad ni el flujo de las fases ya en curso.

### L2 — Surface decision
Question: ¿Dónde quieres el selector de modelo al crear o iniciar un agente?
User selected: "En la TUI (recomendado)" (value: tui).

### L3 — Exploration evidence and route
Two read-only explorer passes found existing launch model validation and token-bound confirmations. /model controls Aether's assistant rather than launched agents. Aether::start_agent_with creates a pending action; the TUI receives Confirm; approval uses a one-shot token. A changed launch must be revalidated and approved, never only change displayed text.
Gentle profiles provide routing, not authenticated availability. Context7 sources confirm gentle-shell --list-models and Pi's configured-credentials-filtered --list-models command, which exits after listing. Do not read real user secrets or invoke real agent launches during tests; use synthetic fixtures.
Risk: item 2 (approval guards and controlled subprocess discovery), item 3 (shared launch/event surfaces), item 4 (stale pending selection versus cancellation/reset).

### L4 — Implementation and independent review
Worker mwp27yut-6-95mf implemented catalog staging and TUI picker. Independent source verifier mwp2we5n-7-ypad found Esc handoff and callback-under-lock defects plus unsafe Gentle launcher discovery. Runtime independent checks unavailable: preparer cannot handle linked worktrees, 0 tests. No native review/RDD.
Correction worker mwp34cdz-8-smxn observed RED launch_handoff: 0 passed, 3 failed (exit 101), then GREEN 4 passed. Reported focused checks total 54 passed; synthetic 80x24 and 180x50 rendering, no PNG or live CLI run. Unsafe discovery removed, request identity retained through approval, TUI reads live pending confirmation. Gentle catalog remains blocked, not fabricated. CLI catalogs are supported models, not verified account entitlements. Parent final checks pending.

### L5 — Scope expansion decision
Question: ¿Ampliamos el alcance para completar también el catálogo seguro de Gentle Shell?
User selected: "Sí, completar la integración con Gentle Shell" (value: extend-gentle-catalog).
No external path access has been authorized yet. Request the absolute repository path before reading/editing it; do not modify the installed runtime or bootstrap user configuration.

### L6 — Handoff ownership correction
Source follow-up mwp4p0gt-e-kox3 closed unsafe discovery, token cancellation, callback lock and effort findings, but identified a different busy-worker handoff gap. Worker mwp4sv4j-f-0z6p pinned it with a gated event sink: RED48pass/1fail exit101 (Esc lost after poll/sync), GREEN49pass exit0. Picker now owns Esc until worker joins; live confirmation published in same poll. Regression queues sí, cancels after polling, releases worker, observes drained queue and zero spawn/worktree/audit. Parent spot-checked tui.rs and panel.rs.
No live CLI, real agent, PNG or external repository accessed. Synthetic render assertions cover80x24 and180x50. Runtime independent verifier remains unavailable, not retried. Parent full suite and baseline failure names recorded in unified-cache-direct-providers.md; no new failure names in that comparison.
Gentle catalog remains unavailable. User authorized expanding integration, but absolute Gentle Shell repository path is still awaited; do not infer permission to modify installed runtime. TUI-only scope unchanged. No commits yet.

### L7 — Reconciled independent closure and API coexistence
Source follow-up mwp8xmsm-z-al24 closes the last busy-worker Esc handoff finding: picker retains Esc until worker join, approval is read live, identity/token cancellation survives queued sí, and event callbacks run outside pending lock.0independent runtime checks; no preparer retry. Gentle catalog is still explicitly unavailable; neither external repository nor installed runtime was accessed.
API integration was committed separately (through0eef056; tracking982f932). Its isolated archive passed412tests,0fail,3ignored without any uncommitted launch-selector code. Full combined candidate passed3937librarytests with50failures, all50 present by name in isolated baseline;15ignored. UI757pass0fail12skipped and publiccontract differential9275bytes identical/exit0. No global-green claim. API updates did not change the selector's TUI-only scope.
The visible plan now separates the runnable CLI-selector closure from the blocked external Gentle catalog. Parent job20 runs launch-selection, catalog, handoff, picker and existing action checks; commit slices will follow observed scope proof. No live agent/account entitlement/PNG check was added. Keep T1 blocked pending the exact authorized Gentle repository path.

### L8 — Verified CLI selector slices; Gentle remains blocked
Parent job20 passed55tests,0failed,0ignored: supported CLI catalogs, invalid-choice rejection, separate approval, agent/mission Esc, busy-worker handoff, callback-lock safety, reset/plan invalidation, task/worktree guards, unavailable Gentle catalog, profile preselection and synthetic picker rendering. Independent source recheck mwp8xmsm-z-al24 closes the busy handoff finding;0independent runtime tests. No live account entitlement or PNG proof is claimed.
Review slices:51af7fb guarded model-selection core/catalogs/actions plus tests/docs (486 changedlines, one natural approval-guard unit);c26e8cd TUI wiring plus cross-layer handoff/render tests/docs (336changedlines). APIs were committed separately; no push/PR. Whole branch since origin/main is larger than one review slice (harness reported4866authoredlines/20commits); choose a stacked or otherwise reviewable publication shape only if the human later authorizes publishing.
T2/T3 close only the implemented selector and supported CLI scope. T1 remains blocked for Gentle's real safe catalog and its acceptance tests. The user must provide the absolute repository path and authorized external access scope before any such read/edit; installed runtime and active terminals remain untouched. Final global limitations are recorded in odd/tasks/unified-cache-direct-providers.md (50 baseline-shared library failures,15ignored;UI12skipped;historicalbridge link failure;source-only independent review).
