# Console-first terminals

Objective: open a real console inside Agent Radar (with Tab completion for `cd` and friends); when the user runs `claude`, `codex`, `opencode` or `agy` in it, that agent runs inside the console and its card is linked to it.
Branch: fix/console-scroll-enter (resume baseline `1f944b2`, earlier Enter fix `7d52f76`). Delivery: reviewable work-unit commits on the feature branch; no push or PR. Forecast: approximately 300-400 new authored lines, excluding inherited work.
Test runners: `node --test ui/*.test.cjs` (repo root), `cargo test --offline` (in `src-tauri`).

## Specs
- S1. "me permita abrir una consola" — a new terminal program `shell` ("Consola") that starts Windows PowerShell in a chosen folder, from the existing terminal dock, as the default choice.
- S2. "OJALA si se pudiera, con autocompletado (no necesito mucho, solo cd (que te muestre las carpetas que se puede acceder, o otros que sean interesantes y plausibles))" — Tab shows a completion menu (PSReadLine `MenuComplete`); history prediction when the installed PSReadLine supports it.
- S3. "en el momento que yo haga (desde esta terminal creada en la app) una llamada a un agente como codex, claude code, agy, opencode, se cree aqui dentro esa terminal" — running `claude`, `codex`, `opencode` or `agy` in the console is reported to the host (marker in the window title: `radar|start|<agent>|<cwd>` and `radar|end|<agent>`); the host keeps the runs of each console; Radar links the card of the new agent session to the console only when the match is unique (same agent, started after the marker, same folder when the event has one, not linked elsewhere). Ambiguous = not linked.
- S4. A linked card gets the usual Terminal / Hablar / "Terminal" actions through the existing `linkedSessionId`; the link ends with the agent run (never write into a shell that no longer runs the agent).
- S5. "Por cierto, aun no se arregla del todo lo de darle a enter y que automaticamente se envie el mensaje, hay aun errores, me ha pasado 2 veces escribiendo mucho texto y luego al darle a enter, que no pase nada, arreglalo." — reopened: reproduce the remaining long-text submission failure; cover both card composer and Hablar, preserving Shift+Enter newlines and correct session routing. The earlier `7d52f76` fix is not accepted as proof of this report.
- S6. "Primero, ahora mismo la app tiene muchos errores al desplazar, se desplaza todo el tiempo hacia abajo por ninguna razon, y no me permite usar la app bien, QUITA POR COMPLETO EL DESPLAZARSE DE FORMA AUTOMATICA HACIA ABAJO." — first priority; remove automatic downward scrolling across app reading surfaces, including updates, histories and focus-driven paths. Keep manual scrolling available.
- S7. "te quiero pedir un favor, puedes implementar una funcionalidad para poder minimizar un proceso? ahora mismo, siento que deberia poder minimizar cuando por ejemplo, un terminal de claude code esta mostrando mucha informacion y estoy trabajando en otros procesos." — user selected `collapse_process_card`: "Plegar tarjeta del proceso (recomendado)". Collapse the process card to header/state without stopping its process, restore on explicit action, and preserve collapse across live redraws.
- Non-goals: custom completion engine in the UI; replacing Gentle Shell / Claude / Codex / OpenCode direct launch or "Continuar aquí"; matching by guesswork when ambiguous.

## Tasks
- T0 (S6) blocked on human desktop/browser confirmation: source changes implemented, RED/GREEN observed and 209 UI tests pass; Edge exited 0 before DevTools so browser proof unavailable. Delegated writer (context-backstop); commit pending.
- T1 (S1,S2,S3) done; inherited host `1f944b2` plus guarded run IDs, synthetic console native integration PASS; completion menu source verified, human Tab observation pending in T5; current corrections uncommitted.
- T2 (S3,S4) done; excludes earlier/direct-terminal sessions; guarded writes synchronized with observed host lifecycle; native suite and targeted independent probes PASS; current corrections uncommitted.
- T3 (S1,S2,S3,S4) done for UI scope; delegated writer (context-backstop): console-default UI, ended-run label, literal-label and unlink tests, docs; 212 UI tests PASS; commit pending, host proof in T5.
- T4 (S5) blocked on real-provider acceptance proof: timing mitigation and guarded routing implemented, 235 UI tests and independent13/13 PASS; 3-second minimum is not an input-acceptance acknowledgement. Needs isolated authorized provider test or human desktop reproduction; uncommitted.
- T5 (S1-S7) blocked only on human desktop/provider acceptance and unavailable native review assessment. Combined integration/build done: Gemini preserved, UI242/242; native256pass2ignored + integrations1+7; release build job-3 PASS in target/console-resume. Independent S7 focused158 + expanded-child baseline differential PASS. No app/host restart, review approval, commit or push claimed.
- T6 (S7) done for implementation/automated behavior; delegated writer (context-backstop): minimize/restore both views, independent cards, live status changes, Ask/composer drafts, focus via preventScroll; focused158/full242 and parent242 PASS; independent158 plus child-action/disclosure differential PASS; no terminal operations; visual proof pending with T5, uncommitted.

## Log
- L1 (2026-11-02, verbatim): "ahora mismo no me gusta la manera de crear terminales, me gustaria que sea este el flujo; me permita abrir una consola, y OJALA si se pudiera, con autocompletado (no necesito mucho, solo cd (que te muestre las carpetas que se puede acceder, o otros que sean interesantes  y plausibles)) y desde ahi, en el momento que yo haga (desde esta terminal creada en la app) una llamada a un agente como codex, claude code, agy, opencode, se cree aqui dentro esa terminal, me sigues?"
- Original route: all inline. Resume route: sequential bounded writers because runtime signaled context-backstop; no concurrent edits of ui/app.js. Risk: item 2 (new shell program through authenticated host), item 4 (terminal writes and session lifecycle); additive protocol fields alone are not a breaking contract.
- L2 (2026-11-02, user request verbatim):
quiero que arregles un error que tiene la app y luego continues con lo que dejo claude code.
Primero, ahora mismo la app tiene muchos errores al desplazar, se desplaza todo el tiempo hacia abajo por ninguna razon, y no me permite usar la app bien, QUITA POR COMPLETO EL DESPLAZARSE DE FORMA AUTOMATICA HACIA ABAJO.
Luego de eso,  continua con el trabajo de claude: la tarea que tienes tu es la siguiente: ahora mismo no me gusta la manera de crear terminales, me gustaria que sea este el flujo; me permita abrir una consola, y OJALA si se pudiera, con autocompletado (no necesito mucho, solo cd (que te muestre las carpetas que se puede acceder, o otros que sean interesantes  y plausibles)) y desde ahi, en el momento que yo haga (desde esta terminal creada en la app) una llamada a un agente como codex, claude code, agy, opencode, se cree aqui dentro esa terminal, me sigues?
Por cierto, aun no se arregla del todo lo de darle a enter y que automaticamente se envie el mensaje, hay aun errores, me ha pasado 2 veces escribiendo mucho texto y luego al darle a enter, que no pase nada, arreglalo.

(esto me estaba diciendo claude)
Aplico los cambios de Rust (campo idleMs aditivo).

A literal CR slipped into the string; I replace it with the escape built from char codes.

Arreglo del Enter listo y probado; lo cierro: limpio una constante sin uso, corro los tests de Rust, actualizo la documentación y commiteo. Después paso a la consola.

Estoy en el host: ya escribí el módulo de la consola (PowerShell con menú de Tab y marcadores cuando arranca un agente); ahora lo conecto al host y al protocolo.

Sigo con la consola: el host ya reporta cuándo arranca y termina un agente; ahora enchufo el método link al cliente y corro la prueba con un PowerShell real y un claude falso.

Voy por la mitad: el host ya reporta los agentes que corren dentro de la consola. Ahora escribo la parte de Radar que une, sin adivinar, cada tarjeta de agente con su consola.

Casi cerrado el lado Rust: queda una aserción de un test viejo que no conoce el programa nuevo de consola. La ajusto y sigo con la interfaz.

Estoy con la interfaz: la consola pasa a ser lo primero que ofrece el panel de terminales, con el botón «Abrir consola», y la lista muestra qué agente corre dentro de cada una.

Ahora los tests de interfaz del flujo nuevo.
- L6 T4/T5 final evidence: long-text modeled failure RED, both composer/Hablar minimum-wait and lifecycle regressions GREEN; separate guarded host RPC added after verifier reproduced check/write races. Run UUID plus host state lock rejects stale observed owners; legacy guarded op fails closed. Strict matcher excludes sessions preceding marker and already bound direct terminals. Parent `node --test ui/*.test.cjs`:235/235 PASS. Background job-2: `CARGO_TARGET_DIR=target/console-resume cargo test --offline` PASS (254 unit,2 live-provider tests ignored, integration1, terminalintegration7); offline release build PASS, executable `src-tauri/target/console-resume/release/agent-radar.exe`. Independent targeted recheck13/13 PASS, raw-input API114-byte differential identical; invalid preliminary empty cmp explicitly discarded. No physical provider acceptance ack or visual browser proof claimed.
- L7 Incident/stop: during verification, `src-tauri/src/pi_watcher.rs` acquired about100 test lines outside parent/all writer surfaces; `pi_session.rs` also became dirty (no textual diff in bounded snapshot). Preserved untouched; likely concurrent session, not attributed. Current live tree may differ from build snapshot. No commits or app/host restart while external edits and required proof unresolved. Native ASSESS unassessable due unrelated untracked scope; no native review START/approval. Remaining human decision: identify/pause concurrent editor, then confirm desktop/Tab/long-text behavior or authorize isolated real-provider probe. Needs your decision, not completion. Final `.md` quote trailing whitespace normalized for diff-check only.
- L5 T3 evidence: ended-agent chip regression RED then GREEN. Console-default/unlink regressions passed inherited implementation (no fabricated RED). Focused69/69, full212/212 UI PASS. Docs describe PowerShell Tab and wrapper limitations. Host matching/lifecycle proof deferred to T5. Native ASSESS cannot evaluate ambient scope because unrelated untracked Jarvis handoff needs declaration; concurrency escalation item4 requires one independent verifier after final implementation.
- L4 T0 evidence: initial Thread/Columns regression RED 4 unwanted jumps, then focused 75/75 GREEN; Ask/focus/terminal regressions RED then GREEN; final terminal Ask navigation RED 1 unwanted scrollIntoView then GREEN 42/42. Full UI suite 209/209 PASS. Parent spot check 76/76 PASS. Synthetic browser attempt `.tmp/console-resume/browser-scroll.cjs` failed before any case: `Error: Edge exited 0`; no retry. Browser proof is unavailable, not a pass; final result must request desktop confirmation. Node mocks cannot prove absence of transient xterm viewport movement. Proceed with independent console/Enter source work, without claiming T0 fully verified.
- L3 Resume evidence: HEAD `1f944b2`; inherited dirty ui/app.js (+16/-2), ui/style.css (+1), and unrelated untracked Jarvis handoff. Preserve all inherited changes; only finish authorized console behavior. No console-specific Engram mirror found in scoped or broad search. No model calls, credentials, real user histories or real agent launches authorized for tests. Use synthetic fixtures. RDD mode reports on. Scroll is first, not deferred behind console work.
- L8 (user stop, verbatim): "si, esta gemini 4 argon editando esos archivos para lograr incluir desde que se crea en el minuto 0 un subagente en gentle shell, dado que actualmente solo se puede ver en al app de agent radar cuando gentle shell los asigna como \"completados\". Asi que esperame un poco, cuando esa sesion de gemini termine, te digo para que sigas y juntes los 2 trabajos realizado"
- L9 (resume, user verbatim):
Dale, ya termino y me dijo esto:
 ### Qué se implementó

  1. Resolución inmediata de proveedor, modelo y linaje provisional en pi_session.rs:
agent_for_model() y PiParser::resolved_agent_with() permiten resolver el agente (Agent::Codex, Agent::Claude, Agent::Agy) antes de que
      el .jsonl del subagente tenga una línea model_change o el primer assistant.
PiParser::on_assistant() registra las llamadas subagent_run de la sesión padre (SpawnHint: rol agent, workspace_root/repository_root,
      estado activo) y on_tool_result() las cierra al terminar.
PiParser::set_provisional() y PiParser::enrich_lineage() enriquecen desde el primer evento (Prompt, ModelCall (Pending), ToolStart,
      ToolEnd) con el parent_session_id, el rol (explore, work, verify, etc.) y el modelo provisional mientras el subagente está corriendo.
  2. Vinculación en vivo Padre-Hijo antes de que exista tasks/<id>.json en pi_watcher.rs:
PiWatcher::follow_once() procesa primero las sesiones principales y luego las de gentle-agents/sessions, asociando cada subagente en
      ejecución mediante resolve_provisional() justo al leer su cabecera session, antes de procesar su línea user.
      • Cuando el subagente finaliza y Gentle Shell escribe tasks/<id>.json, attach_lineage() adjunta el linaje definitivo con un único evento
      SessionStart sin repetir mensajes.

  ──────

  ### Verificación

  • Tests focalizados (pi_session y pi_watcher): 33 passed, 0 failed (incluyendo
  subagent_without_model_change_emits_initial_prompt_via_provisional_lineage y
  running_subagent_streams_prompt_tools_and_parent_link_before_task_file_exists).
  • Suite completa (cargo test --lib): 256 passed, 0 failed.
  • Verificador independiente: PASS (sin regresiones en privacidad, sesiones principales ni rechazo de metadatos inválidos/en conflicto).


te quiero pedir un favor, puedes implementar una funcionalidad para poder minimizar un proceso? ahora mismo, siento que deberia poder minimizar cuando por ejemplo, un terminal de claude code esta mostrando mucha informacion y estoy trabajando en otros procesos.
- L10 Decision: existing terminal overlay has Minimize; user chose `collapse_process_card` rather than `hide_expanded_terminal`. Process keeps running. Parent explained header/state remain visible, content/subagents hide until Restore and incoming activity will not reopen the card. No dependency changes, real model calls or app/host restart authorized for tests. Integration now includes Gemini's existing432added/26removed Pi lines; preserve them and verify combined source, not an unperformed Git merge.
- L11 T6 evidence: initial absent-button tests RED; after correction, focus tests RED in both views then GREEN. One test assertion timed out formatting cyclic state; corrected test harness, not a browser retry. Focused158/full242 UI PASS, parent full242 PASS. Both views cover current status while folded, view switches, per-card independence, hidden child/Ask/composer activity and draft retention; buttons aria-expanded/native contract with preventScroll focus. No terminal operations in minimize tests. Gemini mapping confirms parent-first parsing/provisional lineage and independent console child exclusions; reported Gemini33/256 checks are not substituted for current native run. Combined offline tests/release job-3 started; no model or live host calls.
- L12 Integration result: job-3 exit0 (1m17s): `cargo test --offline`256unitPASS,2live-providerIGNORED, integration1PASS, terminalintegration7PASS; `cargo build --offline --release`PASS. Logs `.tmp/console-resume/{rust-tests-combined,release-build-combined,ui-tests-combined}.log`; executable `src-tauri/target/console-resume/release/agent-radar.exe`. New Gemini provisional-lineage and console exclusion/ambiguity tests PASS in combined suite. Risk for S7:item3 (shared cardHead subagent consumers), independent verifier mw058els-g-6ev2 ran158focusedPASS plus one public-event baseline1f944b2/current expanded-child header/action/disclosure differential in both views:PASS, no severe findings, unchanged Git status. No new implementation corrections from advisories. Native ASSESS remains unassessable due untracked-scope declaration; no review START or approval. Automated integration is complete; prior real-browser scroll/Tab/keyboard and real-provider long-text acceptance remain unverified. No app replacement/restart or commits while whole-feature acceptance remains open.
