# Aether chat reliability
Complete profile fidelity, mediated delegation, provider stability, terminal scrolling and chat composition while preserving prior work.
Starting branch: main; local work-unit branch: fix/aether-chat-reliability. Delivery: ask-on-risk; no publishing. Checks: Cargo, Node, frontend structural/build checks.

## Specs
S1. "Asegura que el parser de intenciones/herramientas en el chat extraiga de forma fiable el parámetro `profile` cuando el usuario lo mencione en lenguaje natural (ej. *\"crea un agente de gentle shell con profile codex-only\"* o mediante comandos `/new gentle-shell`, `/profile <name>`)." "Traza la ruta de este parámetro de extremo a extremo: desde el chat/dispatch tools (`aether.rs`, `aether/protocol.rs`, `aether/dispatch/tools.rs`) hasta `assistant/actions/launch.rs` y la capa de `terminal` / `gentle_extension`." "El profile solicitado debe validarse, persistirse y aplicarse efectivamente al lanzar el proceso, **sin ser descartado ni sobreescrito por valores por defecto**." "Si el profile no existe o no es válido, debe avisar al usuario con un mensaje de error claro en vez de cambiarlo silenciosamente."
S2. "Implementa/ajusta la capa de mediación para que Aether **refine y estructure** la instrucción antes de enviarla al agente destino." "El mensaje resultante debe ser un prompt limpio, profesional y bien formulado (con contexto, objetivo claro, restricciones y formato adecuado para el agente que lo recibe), en lugar de volcar el chat informal del usuario sin procesar." "Permite enviar tareas adicionales o mensajes de seguimiento a un agente ya activo sin necesidad de destruir o crear una nueva sesión de terminal si no es requerido."
S3. "Retoma la investigación (`src-tauri/src/assistant_agy.rs` y flujo DeepSeek/asistente)." "Corrige el fallo donde AGY intenta invocar herramientas inexistentes o cuando el asistente no tiene ninguna disponible (`\"AGY ejecutó una herramienta aunque el asistente no...\"`)." "Resuelve y rompe el bucle infinito de `session_read`." "Amplía el límite de tokens de salida (`max_tokens` / buffer de streaming) de Aether. Actualmente se le cortan las respuestas a mitad de frase en el chat; debe poder generar respuestas largas y explicativas sin truncamientos."
S4. "Investiga y soluciona el fallo en el componente de terminal (especialmente la de Gentle Shell) donde la rueda del mouse no permite scrollear por el historial/buffer de salida." "Asegura que los eventos de scroll del mouse funcionen de forma fluida y natural dentro del viewport de la terminal."
S5. "Corrige el input de texto del chat: actualmente no realiza saltos de línea automáticos (`word-wrap` / `auto-grow`), el texto se desplaza horizontalmente y el usuario pierde la visibilidad de lo que escribió." "Asegura que la caja de texto crezca verticalmente o cuente con scroll interno cómodo para poder redactar y revisar prompts extensos." "Muestra el mensaje del usuario dentro del contenedor/flujo del chat con el mismo nivel de detalle visual, legibilidad y contraste que las salidas de la terminal/agentes."
S6. "Ejecuta los tests unitarios pertinentes (`cargo test` en `src-tauri` para `direct/tests.rs` y `dispatch/tools_tests.rs`)." "Actualiza la documentación en `docs/aether-dispatch.md` y `docs/aether-tui-commands.md`." "Verifica que el frontend compile sin errores de TypeScript/CSS y que no haya regresiones de UI." "Entrega un informe conciso con la causa raíz de cada error y la lista de archivos modificados."

## Tasks
T1 | S1,S2,S6 | worker: launch/dispatch profile and mediation, independent of providers | done | 8d1eb4f; final Rust suite 3876 pass / 15 ignored; Risk: item 2 (profile validation), item 3 (shared chat dispatch)
T2 | S3,S6 | worker: AGY/DeepSeek provider limits and tools; parent integrates session_read loop in aether.rs after T1 | done | 8d1eb4f, be7243e, 2dee764; final Rust suite 3876 pass / 15 ignored; Risk: item 2 (tool boundaries), item 3 (shared providers)
T3 | S4,S5,S6 | worker: TUI terminal scrolling and composition; desktop checked too | done | 2dee764; visual/synthetic checks pass, real Gentle scroll unverified; Risk: item 3 (shared input routing)
T4 | S1-S6 | parent: integration, docs, suites and independent verifier | blocked | 8d1eb4f, be7243e, 2dee764; backend differential unavailable: setup correction budget exhausted; live-provider/Gentle session not exercised

## Log
L1. Original user request:
Trabaja en `C:\Users\diego\Aether` (rama `main`). Existen cambios sin commitear en el árbol de trabajo (`docs/aether-dispatch.md`, `docs/aether-tui-commands.md`, `src-tauri/src/aether.rs`, `src-tauri/src/aether/direct/tests.rs`,
    `src-tauri/src/aether/dispatch/tools.rs`, `src-tauri/src/aether/dispatch/tools_tests.rs`, `src-tauri/src/aether/protocol.rs`) y una investigación abierta sobre fallos del asistente.

    Completa, corrige y verifica los siguientes frentes en orden de prioridad, sin detenerte a preguntar salvo bloqueo insalvable:

    ---

    ### 1. Extracción y respeto estricto del `profile` para Gentle Shell desde el Chat
    - **Problema detectado**: Al pedirle a Aether en lenguaje natural por chat que cree un agente de Gentle Shell con el profile `codex-only`, ignoró el profile pedido y creó la sesión con otro profile por defecto.
    - **Corrección requerida**:
      - Asegura que el parser de intenciones/herramientas en el chat extraiga de forma fiable el parámetro `profile` cuando el usuario lo mencione en lenguaje natural (ej. *"crea un agente de gentle shell con profile codex-only"* o mediante comandos
      `/new gentle-shell`, `/profile <name>`).
      - Traza la ruta de este parámetro de extremo a extremo: desde el chat/dispatch tools (`aether.rs`, `aether/protocol.rs`, `aether/dispatch/tools.rs`) hasta `assistant/actions/launch.rs` y la capa de `terminal` / `gentle_extension`.
      - El profile solicitado debe validarse, persistirse y aplicarse efectivamente al lanzar el proceso, **sin ser descartado ni sobreescrito por valores por defecto**.
      - Si el profile no existe o no es válido, debe avisar al usuario con un mensaje de error claro en vez de cambiarlo silenciosamente.

    ---

    ### 2. Formateo y orquestación inteligente de mensajes hacia otros agentes
    - **Problema detectado**: Cuando se le pide a Aether por chat que le hable, delegue o responda a otro agente, Aether actualmente reenvía el texto del usuario de forma literal ("copia y pega" crudo), sin estructura ni contexto.
    - **Corrección requerida**:
      - Implementa/ajusta la capa de mediación para que Aether **refine y estructure** la instrucción antes de enviarla al agente destino.
      - El mensaje resultante debe ser un prompt limpio, profesional y bien formulado (con contexto, objetivo claro, restricciones y formato adecuado para el agente que lo recibe), en lugar de volcar el chat informal del usuario sin procesar.
      - Permite enviar tareas adicionales o mensajes de seguimiento a un agente ya activo sin necesidad de destruir o crear una nueva sesión de terminal si no es requerido.

    ---

    ### 3. Estabilidad de AGY / DeepSeek y límite de respuesta del Asistente
    - **Diagnóstico de herramientas en AGY**:
      - Retoma la investigación (`src-tauri/src/assistant_agy.rs` y flujo DeepSeek/asistente).
      - Corrige el fallo donde AGY intenta invocar herramientas inexistentes o cuando el asistente no tiene ninguna disponible (`"AGY ejecutó una herramienta aunque el asistente no..."`).
      - Resuelve y rompe el bucle infinito de `session_read`.
    - **Límite de longitud de respuesta (Token truncation)**:
      - Amplía el límite de tokens de salida (`max_tokens` / buffer de streaming) de Aether. Actualmente se le cortan las respuestas a mitad de frase en el chat; debe poder generar respuestas largas y explicativas sin truncamientos.

    ---

    ### 4. Corrección de scroll con el Mouse en Terminales
    - **Scrollback con rueda del mouse**:
      - Investiga y soluciona el fallo en el componente de terminal (especialmente la de Gentle Shell) donde la rueda del mouse no permite scrollear por el historial/buffer de salida.
      - Asegura que los eventos de scroll del mouse funcionen de forma fluida y natural dentro del viewport de la terminal.

    ---

    ### 5. Rediseño del Input del Usuario y Experiencia en el Chat (UX)
    - **Caja de texto multilínea y visibilidad**:
      - Corrige el input de texto del chat: actualmente no realiza saltos de línea automáticos (`word-wrap` / `auto-grow`), el texto se desplaza horizontalmente y el usuario pierde la visibilidad de lo que escribió.
      - Asegura que la caja de texto crezca verticalmente o cuente con scroll interno cómodo para poder redactar y revisar prompts extensos.
      - Muestra el mensaje del usuario dentro del contenedor/flujo del chat con el mismo nivel de detalle visual, legibilidad y contraste que las salidas de la terminal/agentes.

    ---

    ### Verificación requerida
    - Ejecuta los tests unitarios pertinentes (`cargo test` en `src-tauri` para `direct/tests.rs` y `dispatch/tools_tests.rs`).
    - Actualiza la documentación en `docs/aether-dispatch.md` y `docs/aether-tui-commands.md`.
    - Verifica que el frontend compile sin errores de TypeScript/CSS y que no haya regresiones de UI.
    - Entrega un informe conciso con la causa raíz de cada error y la lista de archivos modificados.

L6. Local work-unit commits: 8d1eb4f dispatch/profile/mediation/read-progress/final-answer integration (834 authored lines, including prior authorized uncommitted no-task work; coupled shared dispatch/test contract kept together); be7243e providers (224 lines); 2dee764 UI (476 lines). Accumulated1534 authored lines; these are local slice boundaries, not authorization to publish. No push/PR/merge. Final correction2 static independent check resolved upstream long reply. Old final-cap expectation updated while memory approval snapshot unchanged. Final Rust suite job5 and desktop/TUI debug build job6 running. Backend differential remains unavailable (verifier preparation budget exhausted); TUI differential passed. Visual proof synthetic and desktop stub, not a real provider session. Stale build-id cache invalidated by touching build.rs mtime only, no content change.

L5. Correction batch1 recheck resolved quoted profile, raw relay, invalid-read recovery. Same long-output blocker remained upstream in Aether::speak (2000-char final/history cut); correction2 added public say/event/history test, observed RED then GREEN; one old memory-save test still expects obsolete cap and needs targeted update. No new full verifier sweep; differential unavailable after exhausted setup. T1 functional evidence666pass/2ignore and three resolved blockers; pending final integrated check/commit. T3 visual/synthetic evidence passes, actual Gentle session not exercised.

L4. Independent verifier found blockers: quoted Gentle Shell program evades profile extraction; shortened legacy relay bypasses instruction mediation; TUI retains last 4000 chars despite provider budget increase; invalid tail read poisons progress guard. One correction batch authorized for all four, then blocker-only recheck. S4 remains synthetic-only paging proof. S5 available visual/browser tests pass. Verifier differential setup exhausted after correction (zero probes); do not retry that setup. Parent full suite after fixture Git ceiling: 3866 pass, 1 build-id mismatch, 15 ignored. Frontend full suite756pass/12skip, profile extension12pass, host8pass. No completion claims.

L3. Candidate T1 implemented; parent Cargo dispatch observed 64 pass / 1 failure in routine_model_mission_uses_saved_autonomy_but_not_unknown_destination_scope (root gate symptoms to classify). T2 provider changes unverified; loop guard pending. T3 fixes implemented with observed RED and focused GREEN, desktop 246 pass; final Rust suite and after visual remain pending. No task marked done. Generated build and isolated test scratch explicitly authorized to workers; pending handoff-format repair is agent-owned, not a human decision.

L2. Initial dirty diff preserved at /tmp/aether-initial-changes.patch (140 additions, 14 deletions across seven named files); pre-existing report directories must remain untouched. Explorer mapped TUI and provider paths. New tracking identity because this request combines reopened historical investigations with new requirements. Forecast 800-1200 authored lines; local slices by behavioral unit, publishing not authorized. Parallel writer trigger: independent substantial dispatch/profile vs provider fixes; no overlap. TUI runs after higher-priority backend units. Profile configuration outside repository is not authorized to edit; synthetic fixtures only. No live agent spawning/messages unless required and safe proof with isolated fixtures suffices.

L7. Final observed verification (2026-11-20): Cargo library3876 passed,0 failed,15 ignored; terminal_host8 passed; npm test756 passed,12 skipped; profile extension12 passed; targeted Aether dispatch/direct suites included in full run. Desktop and TUI debug build exit0 with15 existing compiler warnings. Frontend is static JavaScript/CSS, no standalone TypeScript build exists; node syntax tests and actual JS/CSS Chromium stub capture passed. User-input rendering checked at180x50,140x44,80x24 and100-column breakpoint. Source build-id failure was stale generated cache; touching build.rs mtime (no content change) refreshed it and the final full suite passed. Earlier failures and correction evidence are retained above and in job logs, not erased.

L8. Disposition: S1/S2 deterministic profile/launch/mediation checks pass and independent blocker recheck resolved. S3 provider mocks, duplicate-read recovery and public long-answer return/event/history + TUI/copy checks pass. S4 normal scrollback, native mouse forwarding and alternate-screen wheel->paging->visible synthetic viewport pass; actual Gentle Shell session behavior NOT observed. S5 desktop/TUI wrapping and history readability pass synthetic/browser checks. S6 required suites/build/docs pass, but full verification remains partial because backend baseline/candidate differential setup exhausted its correction budget before running any probes. TUI differential did run and preserved /status, Shift+Enter and submission behavior. No claim that live AGY native-tool failure was reproduced or that live profile binding/paging was tested. A new bounded backend differential attempt requires an explicit later request; do not silently retry the exhausted setup. No installation, live process termination, push, PR or merge occurred. Three pre-existing untracked reports directories remain untouched.

L9. Root causes and outcome:
- Profile: model-controlled tool arguments could omit/substitute the requested value; deterministic extraction/validation/binding now preserves explicit and quoted Gentle Shell/profile names and immediate task clarification. Existing validated launch/host handoff and ACK gate are retained.
- Delegation: model instructions required literal forwarding; semantic instruction fields now create objective/context/constraints/deliverable, legacy shortened relays are refused, and active terminal writes do not respawn sessions.
- Providers/read loops/output: unvalidated native-call/finish metadata and session updates; duplicate successful pages had no progress guard; DeepSeek4096 tokens plus backend2000/TUI4000 character cuts. Native attempts/incomplete finishes now refused, session-scoped text validated, repeated pages bounded, DeepSeek8192 non-thinking tokens and2MiB complete final retention with explicit overflow warning.
- Wheel: alternate screen has no parser scrollback; when mouse reporting is off, wheel now uses the existing PageUp/PageDown encoder. Native mouse reports retain priority.
- Composer: the real TUI path counted only explicit newlines and horizontally scrolled, while desktop used a one-line input. Shared wrapped TUI layout and bounded desktop textarea now preserve readable multiline content.

L10. Changed source/docs/test files (plus this task document):
```
docs/aether-dispatch.md
docs/aether-provider-stability.md
docs/aether-tui-commands.md
src-tauri/src/aether.rs
src-tauri/src/aether/direct/tests.rs
src-tauri/src/aether/dispatch/control.rs
src-tauri/src/aether/dispatch/tools.rs
src-tauri/src/aether/dispatch/tools_tests.rs
src-tauri/src/aether/mediation.rs
src-tauri/src/aether/memory/save_tests.rs
src-tauri/src/aether/profile_intent.rs
src-tauri/src/aether/protocol.rs
src-tauri/src/aether/read_progress.rs
src-tauri/src/aether/tests.rs
src-tauri/src/assistant.rs
src-tauri/src/assistant_agy.rs
src-tauri/src/assistant_agy_tests.rs
src-tauri/src/assistant_deepseek.rs
src-tauri/src/tui.rs
src-tauri/src/tui/chat.rs
src-tauri/src/tui/chat/tests.rs
src-tauri/src/tui/last.rs
src-tauri/src/tui/last/tests.rs
src-tauri/src/tui/layout.rs
src-tauri/src/tui/layout/tests.rs
src-tauri/src/tui/terminal_view/attached.rs
src-tauri/src/tui/terminal_view/attached/tests.rs
src-tauri/src/tui/tests.rs
ui/aether-chat.test.cjs
ui/aether.js
ui/style.css
```

