# TUI agent visibility and remaining work
Scoped repair of Antigravity observation and equal visibility for root agents.
Existing feature: odd/tasks/aether-tui.md. No automatic completion of its remaining phases or remote publication.

## Specs
- S1 — "ahora mismo, por alguna razon, no se detecta a antigravity (gemini) en el aether cli. ni siquiera aparece."
- S2 — "hay un problema de visualizacion cuando en un mismo proyecto tenemos más de un agente (no subagente). necesito que si yo llamo a 2 agentes, y estos llaman a subagentes, los agentes se puedan ver bien, no \"opacados\" o volviendose pequeños."
- S3 — "quiero que veas en que etapa de desarrollo de la app quedaste, faltan tareas de la tui (terminal)"

## Tasks
- T1 | S1 | Reproduce missing observation with synthetic transcripts; fix proven capture gaps without inventing live activity | bounded writer (context backstop), independent verification if shared/privacy contracts change | status: implemented, awaiting independent verification (privacy regression fixed by withhold_capture; focused `cargo test --lib agy_` 33 passed/0 failed/2 ignored; broad observer/tui suites not rerun after the fix) | commit: none
- T2 | S2 | Equal-size identities for multiple root agents and readable children; preserve selection and mouse geometry; rendered evidence | bounded writer (context backstop) | status: done, RED observed (second root had no mascot) then GREEN; tui:: 471 passed/0 failed/2 ignored; aether-tui builds | commit: 21259d9
- T3 | S3 | Reconcile remaining terminal work and stale documentation; focused combined checks | bounded writer + parent synthesis | status: reconciled (read-only audit; nothing implemented, see L7) | commit: none

## Log
### L1 — User request (verbatim)
quiero que arregles lo siguiente; ahora mismo, por alguna razon, no se detecta a antigravity (gemini) en el aether cli. ni siquiera aparece.
otra cosa, hay un problema de visualizacion cuando en un mismo proyecto tenemos más de un agente (no subagente). necesito que si yo llamo a 2 agentes, y estos llaman a subagentes, los agentes se puedan ver bien, no "opacados" o volviendose pequeños. además de eso, quiero que veas en que etapa de desarrollo de la app quedaste, faltan tareas de la tui (terminal)

### L3 — Pause, resume and preparation failures
User paused all work: "necesito que no corras nada mas, esperame, tengo que correr un proceso mas pesado, no toques nada. cuando yo te diga sigues." Then resumed: "prosigue." Initial child cancelled with zero turns/tools. Resumed worker mwa147ak-3-axx6 requested artifacts/scratch authorization with zero writes/tests. Human explicitly approved generated src-tauri/target/** artifacts and one fresh runtime temp directory. Continuation mwa1a0xo-4-3yg0 added two regression tests in agy_watcher.rs and observer/headless/tests.rs but ran zero tests: Cargo home access outside project not authorized, broad tests also clean fixtures outside isolated scratch. git diff --check passed. No production repair, RED or GREEN. Do not treat this as completed, or retry automatically. T2 remains unstarted; S3 read-only audit available from explorer.

### L4 — Cargo permission
User: "te autorizo" in response to permission to use C:\Users\diego\.cargo exclusively as compilation/dependency cache, without changing credentials or global configuration, and the same worker's bounded continuation (up to two corrections per failing test). No child active at continuation. Ordinary generated test fixtures may be created/removed only when task-owned; unrelated existing fixtures are preserved. No publication.

### L5 — Partial implementation and resource pause
Worker mwa1qc1f-7-q4nj finished: timestamped replay, fallible session lookup, bounded snapshot and resumable eviction implemented. RED/GREEN observed for lookup/append/eviction. Final agy_watcher suite: exit 101, 9 passed/1 failed (capture disabled between events still exposes tool path in detail). observer suite 376 passed/3 ignored and tui suite 470 passed/2 ignored ran in isolated source copy before final privacy test addition; production unchanged after. Capture-to-TUI regression passed. Desktop EOF/privacy differential passed but does not establish new detail privacy. No delivery or completion. Independent verification not yet run. User: "cuanto le falta a tu worker? necesito que termine, para poder hacer otro proceso." Confirmed all children completed/cancelled and parent jobs ended; no new heavy work. Requires explicit bounded continuation for privacy fix and checks before closure; T2/T3 remain pending.

### L2 — Read-only map
Explorer mwa09xxp-1-qtnq: AGY watcher starts existing transcripts at EOF; only desktop invokes replay_history; tracking cap 150 has no eviction. These are code facts, not proof of the user's live-machine cause. Root card draws only first orchestrator; truncation and line-based scrolling obscure additional roots. Preserve assistant::session_rows, capture-text privacy, original event timestamps, and shared radar render/hit-test geometry. Do not access credentials or external personal transcripts. Base current branch feat/aether-terminal at b7b5163, clean; main already includes it via 02502f3. Previous CI failure: eight project-creation/root-authorization tests, not established harmless by mere unchanged test bodies. Prior independent T20f verification remains unavailable; own review does not replace it.

### L6 — Continuation
User: "prosigue con las tareas que habian quedado pendientes." Parent fixed the one failing privacy test inline: new `agy_session::withhold_capture` clears text and rewrites a tool request's detail to the generic form; used at the three capture-off sink sites in agy_watcher.rs. Cached build script pointed at a deleted scratch copy (CARGO_MANIFEST_DIR baked in); `touch build.rs` rebuilt it. Focused `cargo test --lib agy_`: 33 passed, 0 failed, 2 ignored. Privacy is high-risk item 2: independent verification still pending; no commit yet.

### L7 — T2 and T3
T2: card.rs now draws one 12×4 mascot per root session (groups: header+first root, then each later root with its sub-agents); border colour follows the focused group; mouse owners and `fit` truncation unchanged. New test every_root_agent_of_a_project_wears_its_own_full_size_mascot_beside_its_sub_agents: RED, then GREEN; tui:: suite 471 passed. docs/aether-tui.md updated. Committed alone.
T3 (S3, answer to "en que etapa quedaste"): per odd/tasks/aether-tui.md the open items are T6/T6c* (observer extraction/desktop client migration, in_progress), T9 (chat↔AETHER, in_progress), T10 (provider/model/login/key commands), T11–T12 (Engram transport, hybrid context tools), T13 (validation of phases 1–4), T14 (phase 5 latency/coverage + docs completion); T3/T4 (Claude/OpenAI providers) are deferred by decision L6; T20f awaits independent verification. None of these was started: the earlier scope excluded automatic completion of remaining phases.
