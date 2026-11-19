# AETHER Staff Engineer audit, DSML leak containment, TUI selection + wheel
Objective: raise AETHER's audit of other agents to Staff Engineer level (RULES), stop DeepSeek native tool-call markup (`DSML`) from reaching the chat, and fix mouse selection + wheel in the TUI when an attached terminal sits next to the chat.
Branch: `feat/staff-dsml-tui-selection` from `main` @ `506d83e`, worktree `C:\Users\diego\Aether-worktrees\staff-dsml-tui-selection`. Delivery: local work-unit commits only (no push/PR authorized; forecast ~550 authored lines, chain strategy asked only if a PR is requested). Runner: `cargo test --lib aether::` and `cargo test --lib tui::` in `src-tauri` (TMP/TEMP `C:/Users/diego/Aether-test-temp`).

## Specs

User's words quoted verbatim from L1. `A:` marks an orchestrator assumption.

S1. No-tools shortcut (RULES): "Permitir responder sin invocar herramientas en el primer turno **únicamente** para saludos, presencia básica o cuando `<world>` conteste inequívocamente todo lo solicitado." and "Declarar explícitamente: si el usuario pregunta **qué hace un agente, cuál es su objetivo, qué entregó o cuánto le falta**, `<world>` solo aporta el pulso inmediato y **no es suficiente**: es obligatorio triangular con Git y los artefactos del workspace."
S2. Staff Engineer diagnostic protocol (RULES): "**Trayectoria y entregables primero:** En 1–2 pasos paralelos (máximo 3 llamadas por paso), consultar `git_status` en el repo/worktree del agente y `git` (`log -n 5 --stat`, `diff --stat`, y `worktree list` si hay frentes paralelos). Si existe un documento de tarea o módulo clave recién creado, leer su cabecera con `read_file`." / "**Pulso vivo como complemento:** Cruzar la evidencia de Git con `<world>`, `mission_status` y `terminal_agents` solo para situar el sub-paso actual y detectar bloqueos (esperando confirmación, input o bucles de error). Modificar la regla de la línea 247 para que `terminal_agents` no sea la fuente exclusiva de *"cómo va"* o *"qué está haciendo"*." / "**Lectura arquitectónica:** Antes de advertir sobre desvíos de alcance, analizar si los archivos editados corresponden a capas complementarias de una misma feature (ej. Web UI + TUI Rust, código + tests, o worktrees hermanos). Un fallo de compilación o test rojo mientras se cierra un hito es fricción operativa normal, no un desvío." / "**Estimación de avance ("¿cuánto le falta?"):** Sin inventar porcentajes ficticios ni asumir tests no observados, reportar la **fase real del ciclo de entrega** basada en Git y código (exploración/diseño, implementación activa, verificación/cierre de tests, o árbol limpio/listo), distinguiendo naturalmente entre lo verificado y la estimación de fase."
S3. Response structure (RULES): "**Objetivo real y panorama:** Problema que resuelve y rama/worktree activa (sin abrir con comandos de bash)." / "**Qué ya quedó entregado:** Commits concretos (hash corto y aporte de valor) o documentos/módulos cerrados." / "**Qué está haciendo ahora (intención):** Hito en curso; citar comandos literales solo si hay bloqueo o fallo recurrente." / "**Estado del árbol y siguiente paso:** Árbol limpio/sucio, si requiere acción del usuario o va en camino al cierre."
S4. Anti-patterns (RULES): "Prohibido narrar micro-comandos de fontanería (`sed`, scripts temporales, escapes) como si fueran el objetivo del agente." / "Prohibido usar plantillas burocráticas o secciones defensivas (*"Lo que no puedo afirmar:"*, *"Lectura de ingeniero (inferencia, no observación):"*, *"No puedo dártelo con honestidad:"*). Comunicar cualquier incertidumbre técnica en español directo y natural." A: the existing sentences that ask to "label" inferences or to "Distingue explícitamente Observado/Recordado/Inferido" are reworded to distinguish them in natural prose, without labelled sections, so the rules do not contradict S4.
S5. Preserved: "Conserva intactas las reglas de seguridad, el catálogo de herramientas, las guardas de Engram/misiones y la prohibición de inventar tests en verde."
S6. DSML detection and retry (`aether.rs` think loop, `protocol.rs`): "Interceptar cuando una respuesta `Ok(r)` contenga marcadores nativos en texto plano (`<｜DSML｜`, `<｜｜DSML｜｜`, `<|DSML|`, `<tool_call>`, `<function_calls>`, o un JSON malformado que comience con argumentos de herramientas en vez de `"say"`/`"calls"`)." / "Tratar dicha condición de forma análoga a `Err(e.code == "tool_use")`: disparar **un único reintento** con `NO_NATIVE_TOOLS` en lugar de propagar texto crudo hacia `parse_reply`." / "Si tras el reintento persiste la fuga de markup, degradar de forma limpia a `fallback_say` explicando el problema (como en la línea 802). **Bajo ninguna circunstancia emitir tokens crudos al chat.**" A: DSML markers count anywhere; `<tool_call>`/`<function_calls>` count only outside a clean `{"say"|"calls"...}` envelope, so a valid answer that mentions those tags is not discarded; prose answers without markers keep passing through `parse_reply` unchanged.
S7. Streaming: "Asegurar que `SayStreamExtractor` bloquee cualquier delta que contenga tokens `DSML` o fragmentos JSON cuya clave raíz no sea `"say"`."
S8. TUI wheel with an active selection: "**Coordenadas en Windows Terminal:** Windows Terminal no emite eventos continuos de `Drag` … Al procesar `Action::ChatWheel`, no asumir que `self.head` está actualizado. Actualizar con las coordenadas reales del evento `(event.column, event.row)`." / "**Desfase de Layout (`panel.transcript_top()`):** … Sincronizar el cálculo con la geometría efectiva dibujada." / "**Aislamiento de selección entre paneles:** Si la selección pertenece a la terminal adjunta (`logical_bound() == false`, `bounds = Some(...)`) y la rueda gira sobre el chat (o sobre la terminal …), aislar los estados: limpiar la selección o evitar que se proyecte sobre celdas ajenas o desplazadas."
S9. TUI focus: "Al hacer clic inicial (`Down(Left)`) en el chat mientras el foco estaba en la terminal adjunta, se crea `selection` …, pero `mouse::act_with` genera `Action::FocusInput`. … resetean `selection = None` porque `FocusInput` no está en la lista de excepciones permitidas, arruinando el primer intento de selección." / "Preservar la inicialización de la selección cuando el layout del chat conserve su geometría al cambiar el foco."
S10. TUI expected behaviour: "La selección en la terminal adjunta debe ser inmune al scroll en el chat." / "El scroll en la terminal adjunta con selección activa en esa misma terminal debe mantenerse coherente o limpiarse de forma segura sin artefactos visuales." / "La selección en el chat debe funcionar al primer intento (incluso viniendo de foco en terminal adjunta) y responder con precisión a la rueda del mouse sin desfases de fila ni selecciones fantasma."
S11. Tests and acceptance: RULES "Mantener invariantes de seguridad y la disponibilidad de herramientas." / "Ajustar las aserciones de `delivered_status_guidance` para validar la triangulación obligatoria con Git." / "Agregar pruebas unitarias para las nuevas directivas de diagnóstico Staff Engineer y estructura de respuesta."; DSML "Verificar que una respuesta con `<｜DSML｜invoke ...>` invoque reintento con `NO_NATIVE_TOOLS` y ejecute `calls` si el reintento devuelve JSON válido." / "Verificar degradación a `fallback_say` sin fuga de tokens crudos si la respuesta persiste con markup corrupto." / "Probar que `SayStreamExtractor` descarte tokens `DSML` y JSON ajenos a `"say"`."; TUI "Reproducir en test (RED) antes de parchar: Selección en terminal adjunta + rueda en chat. Selección en terminal adjunta + rueda en terminal. Primer clic de selección en chat con foco inicial en terminal adjunta. Rueda en chat durante selección con coordenadas reales." / "Validar que todos los tests pasen a GREEN tras los cambios."; general "Ejecutar `cargo test` para los módulos `aether::` y `tui::`." / "El código debe compilar sin advertencias nuevas y con el 100% de la suite en verde."

## Tasks
Routes: T1 and T2 share `aether.rs` and `aether/tests.rs`, so the parent writes them inline in this worktree. T3 owns only `src-tauri/src/tui.rs` and `src-tauri/src/tui/**`; it runs in parallel with T1/T2 (Writer trigger (a): two independent units, disjoint edit surfaces, each several hundred lines with tests) in the isolated worktree `C:\Users\diego\Aether-worktrees\staff-dsml-tui-selection-tui` on `feat/staff-dsml-tui-selection-tui`, because the crate compiles as one unit and a half-edited `aether.rs` would break the writer's `cargo test tui::`. The parent merges it back (T4).
- T1 | S1, S2, S3, S4, S5, S11 (RULES) | inline | done | RULES Staff Engineer protocol + tests. RED: 6 new assertions failed before the RULES edit; GREEN: 12 RULES/guard tests pass, full `aether::` 656 passed + the Engram guard test (which caught "Observado/Recordado/Inferido" losing their capitals; restored) | commit: 9d221a1.
- T2 | S6, S7, S11 (DSML) | inline | done | Leak predicate, single retry, clean fallback, stream guard + tests. RED (with a `false` stub): 5 behaviour tests failed, the 4 previous-behaviour tests passed; GREEN: 63 targeted tests pass, full `aether::` 666 passed, 18 warnings as at baseline | commit: 2e5c784.
- T3 | S8, S9, S10, S11 (TUI) | delegated writer, isolated worktree | done | Wheel head from the event's cell, pane selection cleared by a pane wheel, first chat click kept when AETHER's panel rect is unchanged. Writer baseline `tui::` 1222 passed; RED: (b) pane wheel, (c) first click, (d) wheel head; (a) pane selection + chat wheel did NOT reproduce at baseline (kept as a guard test); (e) already pinned by `a_press_that_opens_the_chat_layout_starts_no_selection`. S8 "Desfase de Layout" did not reproduce (the scroll cannot change the transcript rect; `transcript_top()` is read after `scroll_by`), so nothing was changed for it. Writer GREEN `tui::` 1226 passed, `selection` 44 passed | commit: f571676 (lane branch), e71f4c0 (cherry-picked here).
- T4 | S11 (general) | inline | done | Seam check on the integrated tree. First run: `aether::` 666 passed; `tui::` 1238 passed, 1 failed: `the_first_drag_on_the_chat_beside_a_focused_attached_terminal_selects_and_copies` asserted AETHER's column starts at x≥96, a layout constant the merged main moved (the chat row was copied and focused correctly). The assertion now checks the exact dragged cells, layout-independent. Rerun: `tui::` 1239 passed, 0 failed; lib test build 18 warnings and `cargo build --lib` 15 warnings, none in a touched file (same as baseline) | commit: see L4.

## Log
L1 (2026-11-19, user, verbatim):
realiza esto en un worktree:
 # Objetivo de la Tarea

    Implementar tres mejoras y correcciones críticas en Aether:
    1. Elevar el criterio y calidad de respuesta del agente AETHER al nivel de un **Staff Engineer** al auditar el trabajo de otros agentes.
    2. Contener la **fuga de tokens nativos de tool-calling (`DSML`)** y respuestas rotas cuando el motor es DeepSeek.
    3. Corregir el bug de **selección de texto y scroll con rueda del mouse en la TUI** cuando hay una terminal adjunta visible junto al chat.

    ---

    ## 1. Protocolo Staff Engineer en `RULES` (`src-tauri/src/aether.rs`, aprox. líneas 232–264)

    ### Diagnóstico actual
    AETHER actúa como un narrador superficial de logs de terminal (`<world>` y `terminal_agents`). Cae en falsos alarmismos (ej. calificar de "desvío de alcance" un trabajo legítimo de paridad Web UI + TUI) y añade descargos defensivos burocráticos
    (*"Lo que no puedo afirmar:"*, *"Lectura de ingeniero (inferencia, no observación):"*).

    ### Cambios requeridos en `RULES`
    Conserva intactas las reglas de seguridad, el catálogo de herramientas, las guardas de Engram/misiones y la prohibición de inventar tests en verde. Ajusta los siguientes puntos:

    1. **Acotar el atajo "sin tools" (línea 236):**
       - Permitir responder sin invocar herramientas en el primer turno **únicamente** para saludos, presencia básica o cuando `<world>` conteste inequívocamente todo lo solicitado.
       - Declarar explícitamente: si el usuario pregunta **qué hace un agente, cuál es su objetivo, qué entregó o cuánto le falta**, `<world>` solo aporta el pulso inmediato y **no es suficiente**: es obligatorio triangular con Git y los artefactos
       del workspace.

    2. **Protocolo de Diagnóstico Staff Engineer (líneas 235–236, 247 y 263):**
       - **Trayectoria y entregables primero:** En 1–2 pasos paralelos (máximo 3 llamadas por paso), consultar `git_status` en el repo/worktree del agente y `git` (`log -n 5 --stat`, `diff --stat`, y `worktree list` si hay frentes paralelos). Si
       existe un documento de tarea o módulo clave recién creado, leer su cabecera con `read_file`.
       - **Pulso vivo como complemento:** Cruzar la evidencia de Git con `<world>`, `mission_status` y `terminal_agents` solo para situar el sub-paso actual y detectar bloqueos (esperando confirmación, input o bucles de error). Modificar la regla de
       la línea 247 para que `terminal_agents` no sea la fuente exclusiva de *"cómo va"* o *"qué está haciendo"*.
       - **Lectura arquitectónica:** Antes de advertir sobre desvíos de alcance, analizar si los archivos editados corresponden a capas complementarias de una misma feature (ej. Web UI + TUI Rust, código + tests, o worktrees hermanos). Un fallo de
       compilación o test rojo mientras se cierra un hito es fricción operativa normal, no un desvío.
       - **Estimación de avance ("¿cuánto le falta?"):** Sin inventar porcentajes ficticios ni asumir tests no observados, reportar la **fase real del ciclo de entrega** basada en Git y código (exploración/diseño, implementación activa,
       verificación/cierre de tests, o árbol limpio/listo), distinguiendo naturalmente entre lo verificado y la estimación de fase.

    3. **Estructura obligatoria de respuesta (de Producto a Detalle):**
       - **Objetivo real y panorama:** Problema que resuelve y rama/worktree activa (sin abrir con comandos de bash).
       - **Qué ya quedó entregado:** Commits concretos (hash corto y aporte de valor) o documentos/módulos cerrados.
       - **Qué está haciendo ahora (intención):** Hito en curso; citar comandos literales solo si hay bloqueo o fallo recurrente.
       - **Estado del árbol y siguiente paso:** Árbol limpio/sucio, si requiere acción del usuario o va en camino al cierre.

    4. **Anti-patrones estrictamente prohibidos:**
       - Prohibido narrar micro-comandos de fontanería (`sed`, scripts temporales, escapes) como si fueran el objetivo del agente.
       - Prohibido usar plantillas burocráticas o secciones defensivas (*"Lo que no puedo afirmar:"*, *"Lectura de ingeniero (inferencia, no observación):"*, *"No puedo dártelo con honestidad:"*). Comunicar cualquier incertidumbre técnica en español
       directo y natural.

    ---

    ## 2. Parche contra Fuga de Tokens Nativos `DSML` (`src-tauri/src/aether.rs` y `src-tauri/src/aether/protocol.rs`)

    ### Diagnóstico actual
    Cuando el proveedor es DeepSeek (o en fallbacks hacia DeepSeek), el modelo a veces emite tokens de tool-calling nativo en texto plano en lugar del sobre esperado `{"say":"...","calls":[...]}`, filtrando fragmentos como:
    `{"folder":"...","fetch":false}} <｜｜DSML｜｜ invoke name="git","args":{...}}`

    ### Cambios requeridos
    1. **Detección y recuperación (`aether.rs:784–806` y `protocol.rs:27–33`):**
       - Interceptar cuando una respuesta `Ok(r)` contenga marcadores nativos en texto plano (`<｜DSML｜`, `<｜｜DSML｜｜`, `<|DSML|`, `<tool_call>`, `<function_calls>`, o un JSON malformado que comience con argumentos de herramientas en vez de
       `"say"`/`"calls"`).
       - Tratar dicha condición de forma análoga a `Err(e.code == "tool_use")`: disparar **un único reintento** con `NO_NATIVE_TOOLS` en lugar de propagar texto crudo hacia `parse_reply`.
       - Si tras el reintento persiste la fuga de markup, degradar de forma limpia a `fallback_say` explicando el problema (como en la línea 802). **Bajo ninguna circunstancia emitir tokens crudos al chat.**

    2. **Limpieza en Streaming (`protocol.rs:68–180` - `SayStreamExtractor`):**
       - Asegurar que `SayStreamExtractor` bloquee cualquier delta que contenga tokens `DSML` o fragmentos JSON cuya clave raíz no sea `"say"`.

    ---

    ## 3. Corrección de Selección y Rueda del Mouse en TUI (`src-tauri/src/tui.rs` y `src-tauri/src/tui/selection.rs`)

    ### Síntoma
    Al seleccionar texto para copiar en Windows Terminal teniendo una terminal adjunta junto al chat, mover la rueda del mouse sobre el chat hace que la selección salte, se mueva erráticamente o quede colgada.

    ### Causa raíz identificada y correcciones requeridas

    1. **Rueda del mouse con selección activa (`tui.rs:2194–2204`, `selection.rs:73–79`):**
       - **Coordenadas en Windows Terminal:** Windows Terminal no emite eventos continuos de `Drag` (`tui.rs:2136`). Al procesar `Action::ChatWheel`, no asumir que `self.head` está actualizado. Actualizar con las coordenadas reales del evento
       `(event.column, event.row)`.
       - **Desfase de Layout (`panel.transcript_top()`):** En `tui.rs:2199`, el cálculo se hace antes del `draw` (`tui.rs:1817`). Si el scroll altera elementos como el indicador de mensajes nuevos o la altura del área visible, el `top` queda
       desfasado respecto al frame dibujado. Sincronizar el cálculo con la geometría efectiva dibujada.
       - **Aislamiento de selección entre paneles:** Si la selección pertenece a la terminal adjunta (`logical_bound() == false`, `bounds = Some(...)`) y la rueda gira sobre el chat (o sobre la terminal en `tui.rs:1894–1903`), aislar los estados:
       limpiar la selección o evitar que se proyecte sobre celdas ajenas o desplazadas.

    2. **Pérdida de selección al enfocar el chat (`tui.rs:2169–2189` y `2228–2231`):**
       - Al hacer clic inicial (`Down(Left)`) en el chat mientras el foco estaba en la terminal adjunta, se crea `selection` (l. 2170), pero `mouse::act_with` genera `Action::FocusInput`. Las líneas 2228–2231 resetean `selection = None` porque
       `FocusInput` no está en la lista de excepciones permitidas, arruinando el primer intento de selección.
       - Preservar la inicialización de la selección cuando el layout del chat conserve su geometría al cambiar el foco.

    3. **Comportamiento esperado:**
       - La selección en la terminal adjunta debe ser inmune al scroll en el chat.
       - El scroll en la terminal adjunta con selección activa en esa misma terminal debe mantenerse coherente o limpiarse de forma segura sin artefactos visuales.
       - La selección en el chat debe funcionar al primer intento (incluso viniendo de foco en terminal adjunta) y responder con precisión a la rueda del mouse sin desfases de fila ni selecciones fantasma.

    ---

    ## 4. Tests y Criterios de Aceptación

    1. **Tests de `RULES` (`src-tauri/src/aether/tests.rs`):**
       - Mantener invariantes de seguridad y la disponibilidad de herramientas.
       - Ajustar las aserciones de `delivered_status_guidance` para validar la triangulación obligatoria con Git.
       - Agregar pruebas unitarias para las nuevas directivas de diagnóstico Staff Engineer y estructura de respuesta.

    2. **Tests de contención DSML (`src-tauri/src/aether/protocol.rs` y `src-tauri/src/aether/tests.rs`):**
       - Verificar que una respuesta con `<｜DSML｜invoke ...>` invoque reintento con `NO_NATIVE_TOOLS` y ejecute `calls` si el reintento devuelve JSON válido.
       - Verificar degradación a `fallback_say` sin fuga de tokens crudos si la respuesta persiste con markup corrupto.
       - Probar que `SayStreamExtractor` descarte tokens `DSML` y JSON ajenos a `"say"`.

    3. **Tests de TUI (`src-tauri/src/tui/selection/tests.rs` y `src-tauri/src/tui/tests.rs`):**
       - Reproducir en test (RED) antes de parchar:
         - Selección en terminal adjunta + rueda en chat.
         - Selección en terminal adjunta + rueda en terminal.
         - Primer clic de selección en chat con foco inicial en terminal adjunta.
         - Rueda en chat durante selección con coordenadas reales.
       - Validar que todos los tests pasen a GREEN tras los cambios.

    4. **Compilación y verificación general:**
       - Ejecutar `cargo test` para los módulos `aether::` y `tui::`.
       - El código debe compilar sin advertencias nuevas y con el 100% de la suite en verde.
    ```***
L2 (2026-11-19, parent): explored. Spec line numbers are ~20 lines off at `506d83e` (ChatWheel `tui.rs:2173`, Down(Left) reset `:2207`, pane mouse block `:1863`, retry `aether.rs:784`). The defensive templates of S4 are not in code (model-generated), so RULES alone changes them. The `git` tool already accepts `log -n 5 --stat`, `diff --stat` and `worktree list` (`aether/git_tools.rs::read_only_args`). Only `first_request_guidance_stops_snapshot_covered_discovery` pins the old :236 sentences. RDD is off for this clone (clone-local), so no native review runs. Next: T1/T2 inline, T3 writer in parallel.
L3 (2026-11-19, parent): an external actor (not this session, no git hook) merged `main` @ b3b3fde into this branch at 19:59:18 as 91afff5, five seconds after the doc commit. It brought 29 files from main (chat-ui-confirmaciones: `tui/layout.rs` input bar at the foot of AETHER's column, `tui.rs`, `tui/chat*`, `ui/*`). T1/T2 were written and tested on top of it; the T3 lane was based on 5bb3119 without it, so the seam check runs on the integrated tree. Accepted design notes for T3: the S9 keep rule compares AETHER's panel rect from `screen_of` before and after the action (not `transcript_area`, whose height comes from the last draw); a pane wheel that moves the pane's history clears every selection not bound to chat rows (S10 "limpiarse de forma segura"), which also ends a selection in the other split pane or the HUD (untested sub-case, safe direction). Writer saw `tui::observer::tests::an_observer_without_a_feed_leaves_the_sessions_coverage_empty` fail intermittently (≈13 s against a 10 s wait), outside this change.
L4 (2026-11-19, parent): closed. Commits on `feat/staff-dsml-tui-selection`: 9d221a1 (T1), 2e5c784 (T2), e71f4c0 (T3), then the T4 seam fix and this document in one commit. Risk: none for T1/T2 (prompt text and the reply/stream path, each behaviour pinned by tests, previous behaviour pinned by tests that passed at baseline). T3: the writer flagged item 6 because the broader clear of non-chat selections on a pane wheel (other split pane, HUD) has no test of its own; the parent judged it none: every changed behaviour has a loop test, and that sub-case only fails safe (a selection disappears). Open manual check: real Windows Terminal wheel + selection beside an attached terminal. Not done (not requested): DeepSeek's other native token family (`<｜tool▁calls▁begin｜>`) is not in the marker list. The lane worktree `C:\Users\diego\Aether-worktrees\staff-dsml-tui-selection-tui` (branch `feat/staff-dsml-tui-selection-tui`, clean) is left for the user to remove. No push or PR.
L5 (2026-11-19, parent): full `cargo test --lib` on ec03702: 3867 passed, 1 failed, 15 ignored. The failure is `tui::observer::tests::an_observer_without_a_feed_leaves_the_sessions_coverage_empty` (`timed out waiting for …`, a 10 s `wait_until` in a test that takes ≈13 s). It passed alone 3/3 here and in both `tui::` runs; no file under `tui/observer` changed since 91afff5. Treated as a pre-existing load-dependent flake, not a regression of this feature.
L6 (2026-11-19, user, verbatim): "si, borralo y ademas haz la compilacion de aether tui para probarlo (utilizando el comando aether)"
L7 (2026-11-19, parent): lane worktree removed and `feat/staff-dsml-tui-selection-tui` deleted (`git cherry` showed f571676 already applied as e71f4c0). `aether` (`~/bin/aether{,.cmd,.ps1}`) runs the newest `aether-tui.exe` under the main checkout's `src-tauri/target/{release,debug}`, so the release build of this branch (`cargo build --release --bin aether-tui`, 5m05s, 15 pre-existing lib warnings) was installed as `target/release/aether-tui.exe` there (sha256 29622f87…), with main's previous binary moved aside as `target/release/aether-tui.main-backup.exe` (sha256 55b84ff9…; moved, not overwritten, so cargo's hard-linked artifact stays intact). Manual check in Windows Terminal is the user's.
