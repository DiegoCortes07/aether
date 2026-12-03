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

Último alcance autorizado (L7): «Repite una única vez la prueba real con `codex` CLI autenticado» con un perfil temporal y confianza solo para el dashboard. No repetir Ubuntu antes de integrar `aether/linux-port` ni borrar el laboratorio de Windows (L4–L5).

## Tasks
- T1 S1: actual Chrome, dashboard #2 (3 intended failures) → #41 (9/9); SPA #3 (2 intended failures) → #42 (14/14). Local copies corrected by this Codex using the staged briefs, not a nested CLI. Server loss #4 → #5; slow, rejected redirect, invalid origin/port, missing Playwright and separate HTTP approval. Inline. 41aa1f6, 531736a, 06e06dc.
- T2 S2: HTML/MD/PDF/PNG reviewed with notes, corrected text copies #43–44; real fixture edits and replacements refused until reapproval; recording opener, not an external viewer. Windows guards include a junction and protected mock names. Inline. 24864da.
- T3 S3: actual ConPTY #10 completed 16 ordered steps including two intentional failures; chat replied during run and closing the viewer did not cancel it. Actual isolated hosted shell read, protected and absent IDs rejected; instrumented host recorded no write or resize. Inline.
- T4 S4: two consecutive 25-run series (#15–39 and #45–69) with fresh processes and one persistent SQLite. The second passed exact readback for quotes, emoji, newline and 240-character note. Forced exits #40, #70 never marked successful on reopening; 20 returned by history, old run still available. Inline. 3458e0d.
- T5 S5: recomendación y tarjeta verificadas con la bitácora; cuatro denegaciones sin lanzamientos ni cambios, entrega confirmada una vez con un doble (e489061, 3458e0d). Prueba real, Windows: #73 pasó 6/9, con dos notas; se comprobó que la tarjeta incluía el objetivo, los tres fallos y las notas. El «sí» de Radar lanzó un único Codex autenticado con ChatGPT. Tras 360 s en su aviso de confianza en la carpeta: 0 escrituras, ningún encargo enviado, host cerrado. El SHA-256 del fixture no cambió. La re-prueba #74 pasó 6/9; fallaron de nuevo los pasos 2, 4 y 7. **No se verificó una corrección en verde.** Sin segundo intento. Inline.
- T5b S5 (inline, L7–L9): #75 pasó 6/9, con dos notas. Tras el login oficial en el perfil privado, Radar recomendó Codex, mostró el encargo con los tres fallos y las notas y recibió «sí». Un solo lanzamiento; la terminal recibió el encargo y Enter, sin aviso de confianza. El daemon de Codex registró `Error: path must be shorter than SUN_LEN` y el agente no editó `index.html`. SHA-256 idéntico antes y después; **#76 pasó 6/9**, con los mismos fallos (2, 4 y 7). Se agotó el intento autorizado; la corrección **no pasó**. Cero procesos del laboratorio, sin cambios de configuración personal.
- T6 S1–S5: Windows: colisión de metadatos reproducida en 52089e5 y corregida con SHA-256 en e7af1ae; quick 86/86 y Rust 183/183. Ubuntu: Node 12/12 en 20e3e40. Pasada Rust final como `aether` en 689dcf8: 14/14 huellas, Rust/Cargo 1.100.1, salida 101, 20 errores y 10 advertencias en la compilación de libtest; cero errores en módulos de `/live`, cero casos ejecutados. Los siete archivos con errores son idénticos a e88d0ee. Validación Rust diferida hasta integrar el port; copia de Ubuntu eliminada. Cero procesos del laboratorio Windows al cierre; el usuario se encarga de borrar su carpeta. [Informe y evidencias](../../docs/aether-live-night-report.md).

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

L4 (2026-12-03, usuario):

> Te autorizo a completar los dos pendientes de /live v2 en esta rama (`feat/live-test-view`), siguiendo estas indicaciones exactas:
>
> 1. **Validación Rust en Ubuntu (WSL2):**
>    - Usa la distro `Ubuntu` con el usuario `aether`, donde ya está instalado `rustup`/`cargo` (no instales nada):
>      `wsl -d Ubuntu -u aether -- bash -lc 'export PATH="$HOME/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"; ...'`
>    - Usa una carpeta temporal aislada bajo `/tmp` (NO toques `/home/aether/linux-port` ni ningún archivo del otro worktree).
>    - Aplica el diff limpio de `feat/live-test-view` (con el `canonical-base.tar` corregido), verifica RAM libre >= 2.5 GiB y corre en modo secuencial
>      (`--jobs 2` y `-- --test-threads=2`) las suites enfocadas de `live_test`, `live_journal` y `document`.
>    - Al terminar, borra tu carpeta temporal en `/tmp`.
>
> 2. **Prueba real con Codex CLI autenticado:**
>    - Te autorizo explícitamente a lanzar una única corrida sintética de corrección usando `codex` CLI autenticado con mi sesión de ChatGPT sobre el
>      laboratorio aislado (`C:\Users\diego\.tmp\aether-live-lab`), validando el flujo real de handoff → corrección → re-prueba `/live` en verde,
>      cerrando cualquier proceso hijo al terminar.
>
> 3. **Cierre:**
>    - No reintentes borrar `C:\Users\diego\.tmp\aether-live-lab` en Windows; yo lo borro manualmente al final.
>    - Actualiza `docs/aether-live-night-report.md` y `odd/tasks/live-test-v2-night.md` con los resultados exactos en un commit local (sin `git push`,
>      sin PR, sin merge y sin tocar `main`, `linux-port` ni el `radar_memory.db` real).

L5 (2026-12-03, usuario):

> Entendido el bloqueo de Ubuntu: es esperado porque `feat/live-test-view` parte de `main` antes de integrar `aether/linux-port`, y ninguno de los 20
> errores es de `/live`. No hace falta repetir Ubuntu ahora (esa validación Rust en Linux se hará después de integrar `aether/linux-port`).
>
> Continúa ahora con el único punto pendiente en Windows:
> 1. Lanza una única corrida sintética de corrección usando `codex` CLI autenticado con mi sesión de ChatGPT sobre el laboratorio aislado
>    (`C:\Users\diego\.tmp\aether-live-lab`), verificando el flujo real completo: corrida `/live` con fallo + nota → recomendación y confirmación →
>    ejecución real de `codex` corrigiendo el fixture → nueva corrida `/live` en verde.
> 2. Verifica que no quede ningún proceso hijo abierto al terminar (no reintentes borrar `C:\Users\diego\.tmp\aether-live-lab`, yo lo borro
>    manualmente).
> 3. Actualiza `docs/aether-live-night-report.md` y `odd/tasks/live-test-v2-night.md` registrando:
>    - El resultado exacto de la pasada Ubuntu como `aether` (bloqueada por el código base pre-`linux-port`, cero errores en módulos de `/live`).
>    - El resultado exacto de esta prueba real con `codex` CLI autenticado.
> 4. Haz el commit local de cierre en `feat/live-test-view` (sin `git push`, sin PR, sin merge y sin tocar `main`, `linux-port` ni `radar_memory.db`) y
>    dame el resumen final.

L6 (2026-12-03): T5 y T6 reflejan las dos pruebas nativas. Los 9/9 de #41 corresponden a una copia corregida aparte, no a la re-prueba de #73. El laboratorio cerró con 74 corridas, 163 pasos y 60 notas en SQLite.

L7 (2026-12-03, usuario):

> Repite una única vez la prueba real con `codex` CLI autenticado evitando el bloqueo del aviso de confianza (*trust prompt*), de forma segura y sin
> modificar mi `~/.codex/config.toml` real:
>
> 1. Prepara un `CODEX_HOME` aislado dentro de `C:\Users\diego\.tmp\aether-live-lab` que reutilice mi sesión autenticada actual de ChatGPT y tenga un
>    `config.toml` temporal que marque únicamente la carpeta sintética del dashboard como `trust_level = "trusted"`.
> 2. Ejecuta el flujo real completo en el laboratorio aislado:
>    - Corrida `/live` sobre el dashboard con los 3 bugs (verificando fallos + notas).
>    - `recommend_agent` → `start_agent` → confirmación `"sí"` en Radar lanzando `codex` con ese `CODEX_HOME` aislado.
>    - Verifica que Radar entrega el encargo, que `codex` edita realmente `index.html` (SHA-256 distinto antes y después) y termina limpiamente.
>    - Corre una nueva `/live` sobre ese mismo archivo ya corregido y confirma si pasa **9/9 en verde**.
> 3. Cierra cualquier proceso hijo al terminar (sin intentar borrar `C:\Users\diego\.tmp\aether-live-lab`).
> 4. Actualiza `docs/aether-live-night-report.md` y `odd/tasks/live-test-v2-night.md` con la evidencia exacta en un commit local en
>    `feat/live-test-view` (sin push, PR ni merge) y dame el resumen final.

L8 (2026-12-03): verificación directa de T5b: SQLite contiene 75 corridas, 172 pasos y 62 notas. La copia de la sesión no llegó a ejecutarse; sin cambios de huella en `index.html`, sin agente ni veredicto posterior para #75. Se solicitó inicio de sesión oficial en el perfil privado sin transferir credenciales.

L9 (2026-12-03, usuario): «listo». Se verificó la sesión ChatGPT (`codex login status`, salida 0) y se consumió el único lanzamiento de L7 para #75. Dos escrituras confirmadas por el host no equivalen a una corrección: Codex terminó durante el arranque del socket y faltó el marcador. La prueba de aceptación falló en 361,85 s; el host se cerró. #76 reabrió el mismo archivo, sin marcador ni cambio de SHA-256. SQLite: 76 corridas, 181 pasos y 62 notas. Evidencia: `evidence/native-codex-75.jsonl`, `evidence/trusted-75-result.json` y el [informe](../../docs/aether-live-night-report.md).
