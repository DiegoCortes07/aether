# /live v2 — sequential overnight acceptance
Base 6223a18 · feat/live-test-view · local commits only. One lab worker/scenario at a time, jobs=2, test-threads=2; preflight RAM ≥2.5 GiB and reap lab descendants between scenarios.
Strategy: local-only work units, no branch chain or publication. Regressions follow observed RED then GREEN.

## Specs
### S1: Bloque 1 — 3 apps web reales en navegador visible (Playwright/Chrome)
    1. **Mini Dashboard de métricas:** crea (con Codex) un dashboard interactivo (filtros, buscador, formulario de alta y tabla) en
    `http://127.0.0.1:<puerto>` con **3 bugs intencionales** (1 funcional en el formulario, 1 de filtrado y 1 de texto/UI). Corre `/live` en navegador
    visible (`goto`, `fill`, `click`, `expect_text`, captura), anota hallazgos en vivo (`/live note` y desde chat), confirma que un paso fallido no
    detiene los siguientes, usa el puente de recomendación/corrección con Codex para arreglar los 3 bugs y vuelve a correr `/live` hasta que pase 100% en
    verde.
    2. **SPA multipágina con estados de carga y validación:** crea una mini app de 3 vistas (`/`, `/detalle`, `/ajustes`) con estados vacíos,
    validaciones y una navegación con delay. Prueba un plan de 12–15 pasos, registra notas en pasos distintos, revisa persistencia en `/live show <id>`,
    corrige 2 detalles con Codex y re-verifica.
    3. **Caos web y seguridad:** prueba servidor lento, servidor que se cae a mitad de la corrida (verificar que marca los pasos restantes como fallidos
    con motivo claro, nunca como pasados), redirección cross-origin rechazada, intento de saltar de `localhost` a `127.0.0.1` o a otro puerto rechazado,
    y fallback limpio a modo HTTP cuando falta `AETHER_LIVE_PLAYWRIGHT`.

### S2: Bloque 2 — Documentos y archivos locales (3 rondas)
    1. **Informe `.html` + documento `.md`:** créalos con errores concretos de contenido y formato; ejecuta el flujo `document` de `/live`, registra
    notas desde `/live note` y lenguaje natural en el chat, manda a Codex a corregirlos usando la bitácora y verifica los cambios.
    2. **Archivos visuales/binarios (`.png` y `.pdf` válidos generados en el lab):** prueba elegibilidad, notas múltiples y qué ocurre si el archivo se
    modifica o reemplaza después de aprobarlo (debe rechazar abrirlo hasta re-aprobar).
    3. **Seguridad de documentos:** verifica rechazo limpio de rutas fuera de raíces aprobadas, traversal (`..`), symlinks/junctions y archivos sensibles
    (`.env`, `.git-credentials`, claves en `.ssh`).

### S3: Bloque 3 — TUI aislada en PTY y terminal alojada (varias rondas)
    1. Corre un plan largo (15–20 pasos) sobre la TUI aislada con 2 fallos intencionales en pasos intermedios; confirma que ejecuta todos en orden, que
    el chat sigue respondiendo preguntas en paralelo y que `/live close` oculta sin cancelar.
    2. Prueba `/live terminal <t-ID>` en modo solo lectura sobre una terminal alojada y verifica que no envía teclas, no redimensiona y rechaza IDs
    inexistentes o protegidos.

### S4: Bloque 4 — Estrés de persistencia SQLite, historial y notas (25 corridas)
    1. Ejecuta 25 corridas cortas consecutivas mezclando TUI, HTTP y documentos para validar el límite de `/live history` (últimas 20), consulta con
    `/live show <id>`, notas antes/durante/después de un paso, y notas extremas (emojis, comillas dobles/simples, saltos de línea, textos largos).
    2. Reinicia el proceso de Aether en medio y confirma que todo el historial y todas las notas sobreviven intactos en SQLite, y que una corrida
    interrumpida nunca se marca como exitosa.

### S5: Bloque 5 — Ciclo de recomendación y agente corrector (seguridad + UX)
    1. Verifica que al pedirle a AETHER revisar una corrida fallida con notas, resume claramente en español simple qué falló, propone qué corregir y arma
    el handoff con objetivo + fallos + notas.
    2. Verifica que **negar** la confirmación no lanza ningún agente ni toca archivos, y que **aprobar** ejecuta la corrección real y permite confirmar
    el arreglo en una nueva corrida `/live`.

## Tasks
- T1 S1: actual Chrome, dashboard #2 (3 intended failures) → #41 (9/9); SPA #3 (2 intended failures) → #42 (14/14). Local copies corrected by this Codex using the staged briefs, not a nested CLI. Server loss #4 → #5; slow, rejected redirect, invalid origin/port, missing Playwright and separate HTTP approval. Inline. 41aa1f6, 531736a, 06e06dc.
- T2 S2: HTML/MD/PDF/PNG reviewed with notes, corrected text copies #43–44; real fixture edits and replacements refused until reapproval; recording opener, not an external viewer. Windows guards include a junction and protected mock names. Inline. 24864da.
- T3 S3: actual ConPTY #10 completed 16 ordered steps including two intentional failures; chat replied during run and closing the viewer did not cancel it. Actual isolated hosted shell read, protected and absent IDs rejected; instrumented host recorded no write or resize. Inline.
- T4 S4: two consecutive 25-run series (#15–39 and #45–69) with fresh processes and one persistent SQLite. The second passed exact readback for quotes, emoji, newline and 240-character note. Forced exits #40, #70 never marked successful on reopening; 20 returned by history, old run still available. Inline. 3458e0d.
- T5 S5: recommend → start_agent card read back from actual journal, written denial for #2/#3/#11/#12 produced zero terminals, writes or changed fixture files. Confirmed payload delivered once in a guarded-host test, excluding a later note. Actual nested authenticated Codex correction not established. Inline. e489061, 3458e0d.
- T6 S1–S5: independent Windows check found a timestamp collision on 52089e5. Deterministic RED, local SHA-256 over checked file handles in e7af1ae, then final independent Windows quick (86/86) and affected Rust suites (183/183). Ubuntu recheck of 20e3e40: clean patch, 14 matching hashes, native Node 12/12. Linux Rust suites unexecuted: no usable Rust toolchain, exit 21; Linux scratch removed. Authenticated Codex proof and Windows lab removal remain pending. See `docs/aether-live-night-report.md`.

## Log
L1 (verbatim):
GOAL NOCTURNO: Quiero que dejes el sistema de pruebas en vivo (`/live` v2 en esta rama `feat/live-test-view`) probado hasta el agotamiento y sin    ningún bug real. Tienes autorización completa para trabajar de forma autónoma toda la noche en ciclos de prueba → hallazgo → fix → regresión →
    re-prueba, commiteando en esta rama local (sin `git push`, sin PR, sin merge y sin tocar `main`, `linux-port` ni el `radar_memory.db` real del
    usuario).

    ### Reglas de hierro de hardware (OBLIGATORIAS en todo momento)
    El PC tiene 16 GB de RAM y puede haber otro agente en WSL2. Nunca satures ni sobrecalientes el equipo:
    1. **Estrictamente secuencial (1 cosa a la vez):** nunca corras dos compilaciones, dos navegadores, dos servidores ni dos agentes en paralelo.
    2. **Límite de hilos:** usa siempre `cargo build --jobs 2` y `cargo test ... -- --test-threads=2`.
    3. **Respiro de RAM:** antes de iniciar cada escenario pesado (navegador o `cargo test`), verifica que haya al menos ~2.5 GB de RAM libre; si hay
    menos, espera 20 segundos y asegúrate de cerrar procesos sobrantes del laboratorio.
    4. **Cero procesos huérfanos:** al terminar cada escenario, cierra explícitamente el servidor HTTP local, el navegador Chromium/Chrome y cualquier
    proceso hijo antes de pasar al siguiente.
    5. **Solo Codex:** cualquier agente que lances para crear o corregir proyectos de prueba debe ser `codex` (ninguna API externa de pago).
    6. **Laboratorio aislado:** crea todo en `%TEMP%\aether-live-lab` con su propia base de datos temporal de Aether, y borra esa carpeta completa al
    finalizar.

    ### Compatibilidad Windows + Linux (obligatoria)
    - Cada fix y test de regresión que agregues debe mantenerse 100% portable entre Windows y Linux (sin acoplamientos Win32 ni rutas `C:\` hardcodeadas
    en tests compartidos).
    - **No modifiques** el worktree hermano `linux-port`.
    - Al final de la batería (una sola vez, de forma secuencial y solo si hay >= 2.5 GB de RAM libre para no chocar con Gentle Shell en WSL2), valida que
    tu diff final sigue aplicando limpio y pasando las pruebas enfocadas de `live_test` + `live_journal` + `document` en una copia temporal en Ubuntu
    (WSL2), y luego borra esa copia temporal.

    ---

    ### Batería nocturna de escenarios reales (ejecutar bloque por bloque, iterando hasta 0 bugs)

    #### Bloque 1 — 3 apps web reales en navegador visible (Playwright/Chrome)
    1. **Mini Dashboard de métricas:** crea (con Codex) un dashboard interactivo (filtros, buscador, formulario de alta y tabla) en
    `http://127.0.0.1:<puerto>` con **3 bugs intencionales** (1 funcional en el formulario, 1 de filtrado y 1 de texto/UI). Corre `/live` en navegador
    visible (`goto`, `fill`, `click`, `expect_text`, captura), anota hallazgos en vivo (`/live note` y desde chat), confirma que un paso fallido no
    detiene los siguientes, usa el puente de recomendación/corrección con Codex para arreglar los 3 bugs y vuelve a correr `/live` hasta que pase 100% en
    verde.
    2. **SPA multipágina con estados de carga y validación:** crea una mini app de 3 vistas (`/`, `/detalle`, `/ajustes`) con estados vacíos,
    validaciones y una navegación con delay. Prueba un plan de 12–15 pasos, registra notas en pasos distintos, revisa persistencia en `/live show <id>`,
    corrige 2 detalles con Codex y re-verifica.
    3. **Caos web y seguridad:** prueba servidor lento, servidor que se cae a mitad de la corrida (verificar que marca los pasos restantes como fallidos
    con motivo claro, nunca como pasados), redirección cross-origin rechazada, intento de saltar de `localhost` a `127.0.0.1` o a otro puerto rechazado,
    y fallback limpio a modo HTTP cuando falta `AETHER_LIVE_PLAYWRIGHT`.

    #### Bloque 2 — Documentos y archivos locales (3 rondas)
    1. **Informe `.html` + documento `.md`:** créalos con errores concretos de contenido y formato; ejecuta el flujo `document` de `/live`, registra
    notas desde `/live note` y lenguaje natural en el chat, manda a Codex a corregirlos usando la bitácora y verifica los cambios.
    2. **Archivos visuales/binarios (`.png` y `.pdf` válidos generados en el lab):** prueba elegibilidad, notas múltiples y qué ocurre si el archivo se
    modifica o reemplaza después de aprobarlo (debe rechazar abrirlo hasta re-aprobar).
    3. **Seguridad de documentos:** verifica rechazo limpio de rutas fuera de raíces aprobadas, traversal (`..`), symlinks/junctions y archivos sensibles
    (`.env`, `.git-credentials`, claves en `.ssh`).

    #### Bloque 3 — TUI aislada en PTY y terminal alojada (varias rondas)
    1. Corre un plan largo (15–20 pasos) sobre la TUI aislada con 2 fallos intencionales en pasos intermedios; confirma que ejecuta todos en orden, que
    el chat sigue respondiendo preguntas en paralelo y que `/live close` oculta sin cancelar.
    2. Prueba `/live terminal <t-ID>` en modo solo lectura sobre una terminal alojada y verifica que no envía teclas, no redimensiona y rechaza IDs
    inexistentes o protegidos.

    #### Bloque 4 — Estrés de persistencia SQLite, historial y notas (25 corridas)
    1. Ejecuta 25 corridas cortas consecutivas mezclando TUI, HTTP y documentos para validar el límite de `/live history` (últimas 20), consulta con
    `/live show <id>`, notas antes/durante/después de un paso, y notas extremas (emojis, comillas dobles/simples, saltos de línea, textos largos).
    2. Reinicia el proceso de Aether en medio y confirma que todo el historial y todas las notas sobreviven intactos en SQLite, y que una corrida
    interrumpida nunca se marca como exitosa.

    #### Bloque 5 — Ciclo de recomendación y agente corrector (seguridad + UX)
    1. Verifica que al pedirle a AETHER revisar una corrida fallida con notas, resume claramente en español simple qué falló, propone qué corregir y arma
    el handoff con objetivo + fallos + notas.
    2. Verifica que **negar** la confirmación no lanza ningún agente ni toca archivos, y que **aprobar** ejecuta la corrección real y permite confirmar
    el arreglo en una nueva corrida `/live`.

    ---

    ### Bucle de calidad y criterio de cierre
    - Cada vez que un escenario revele un bug real (funcional, de UX, de concurrencia, de persistencia o de seguridad):
      1. Escribe primero un test de regresión enfocado que reproduzca el fallo (RED).
      2. Corrige la causa raíz en `feat/live-test-view` (GREEN).
      3. Haz un commit limpio con Conventional Commits y repite el escenario completo hasta que quede en verde.
    - Al terminar todos los bloques con 0 fallos pendientes:
      1. Corre `node scripts/verify.mjs quick` y las suites Rust afectadas (`--test-threads=2`).
      2. Realiza la validación final en copia temporal de Ubuntu (WSL2) y bórrala al terminar.
      3. Borra `%TEMP%\aether-live-lab` y verifica que no quede ningún proceso huérfano (`chrome`, `node`, `aether-tui`).
      4. Deja el reporte final en español con: total de escenarios y corridas ejecutadas, lista de bugs encontrados y arreglados (con hashes de commit),
      resultados exactos de verificación en Windows y Linux, y confirmación de limpieza de recursos.

L2: “si” — one temporary lab under the user's .tmp directory, TEMP/TMP only for lab processes; one application server plus the browser's mandatory internal loopback proxy. No exception for concurrency, external paid APIs, production data or approval guards.

L3 (2026-12-03): “dale, sigue con las pruebas de ubuntu” — repeated the Ubuntu validation only, offline; no additional permission for installation or agent authentication.
