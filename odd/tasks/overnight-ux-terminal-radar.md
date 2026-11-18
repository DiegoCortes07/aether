# Overnight UX, terminal delivery, and Radar reliability
Branch: `feat/overnight-ux-terminal-radar`; preserve pre-existing changes in baseline `ed0a199` (original HEAD `198775b`).
Delivery: local reviewable work-unit commits only, no push/merge; forecast 1200–2000 authored lines, separate behavior slices. Runner: `cd src-tauri && cargo check && cargo test`.

## Specs
### S1 — Permissions
> Ajustar las reglas de confirmación/política para que Aether **solo pida confirmación** ante acciones **realmente destructivas o peligrosas**:
> - Borrado irreversible (`rm -rf`, `git reset --hard`, `git clean -fd`, `/discard` cuando hay cambios sin commitear, etc.).
> - Comandos con impacto externo/red/admin (`git push --force`, `sudo`, modificación de sistema/registro, publicación, descarga+ejecución).
> - Exposición o envío de credenciales/secretos.
> - Eliminar confirmaciones redundantes cuando el usuario ya dio autorización o la operación ocurre dentro de raíces/worktrees permitidos (crear worktrees de misión, modificar archivos dentro del alcance autorizado, lanzar agentes y enviarles instrucciones de trabajo).
> - Mantener la seguridad de límites de workspace (`projects::guarded` / `mission_repo_allowed`), pero sin fricción absurda en el flujo normal.
> - Agregar o actualizar tests unitarios que verifiquen qué acciones pasan sin confirmación y cuáles siguen exigiendo confirmación.

### S2 — Terminal delivery and access
> Encontrar la causa raíz exacta de por qué el prompt inicial no llega a Claude, Codex ni Gentle Shell (revisar: timing/readiness de ConPTY, `write_guarded` / `ExpectedOwner`, condiciones de carrera entre `spawn` y `deliver_later`, detección de prompt listo en la TUI del agente, saltos de línea `\r` vs `\n` o bracketed paste en Windows ConPTY, o fallos silenciosos).
> - Implementar una entrega determinista y confiable del prompt inicial para Claude, Codex y Gentle Shell:
>   - Esperar de forma inteligente a que el agente esté realmente listo para recibir entrada (readiness señalizada por salida/idle/prompt o protocolo, no un `sleep` ciego frágil).
>   - Enviar el texto correctamente formateado y verificar que fue aceptado por la terminal; si falla por race condition transitoria, reintentar con backoff acotado y reportar estado real (nunca fingir entrega).
> - Optimizar el rendimiento del subsistema de terminales (reducir locks innecesarios, polling agresivo, copias/allocations excesivas en lectura/render de salida PTY).
> - Escribir tests que cubran la cola/entrega del prompt inicial y casos de arranque lento vs rápido.

### S3 — Session correlation and projects
> **Correlación única host <-> sesión de agente:** Asegurar que cuando Aether lanza un agente desde el chat, la terminal del host y la sesión de agente (Claude/Codex/Gentle Shell) se enlacen en **una sola entidad coherente** con su proyecto correcto y **siempre accesible/abrible** desde el Radar y el chat (sin duplicados fantasma en "sin proyecto").
> - **Detección universal de worktrees:** Implementar/unificar resolución de git worktrees (por ejemplo leyendo `.git` si es archivo `gitdir: ...` / `commondir` o `git rev-parse --git-common-dir` con caché/bounds para no bloquear) para que cualquier worktree —creado por Aether o externamente— se asocie a su proyecto raíz canónico conservando metadata de que es un worktree (rama/ruta del worktree).
> - **Estabilidad de proyecto en el Radar (bug de los 10 minutos):** Diagnosticar por qué una sesión viva de Claude Code pierde su proyecto y cae a "sin proyecto" (revisar: eventos de hook/transcript posteriores sin `cwd` que pisan `project` con `None`, ventanas de expiración como `GENTLE_LIVE_WINDOW_MS` / `LIVE_WINDOW_MS`, re-escaneo o normalización de rutas en Windows). Garantizar que una vez resuelto el `project` válido de una sesión activa, un evento sin `cwd` o un refresco de ventana nunca lo degrade a "sin proyecto".
> - Agregar tests de regresión específicos:
>   1. Sesión lanzada desde Aether correlacionada en una sola entrada abrible con su proyecto (sin duplicado en "sin proyecto").
>   2. Worktree externo detectado como worktree perteneciente al proyecto padre.
>   3. Sesión externa de Claude Code que tras >10 minutos y múltiples eventos (incluyendo eventos sin `cwd` o refrescos) mantiene intacto su proyecto en el Radar.

### S4 — Slash commands
> Hacer que al escribir `/` se muestren **siempre sugerencias visibles** con todos los comandos disponibles, su uso y descripción corta, filtrando en tiempo real según lo que el usuario escribe.
> - Cuando el usuario ya escribió un comando completo (por ejemplo `/theme `, `/new `, `/profile `, etc.) y pasa a escribir argumentos, mostrar **sugerencias contextuales de argumentos/valores disponibles**:
>   - Para `/theme`: listar los temas disponibles (y resaltar el activo).
>   - Para `/new`: sugerir programas disponibles (`claude`, `codex`, `gentle-shell`, etc.), rutas/proyectos conocidos (`@carpeta`) y el formato de la tarea.
>   - Para `/profile`: listar perfiles de Gentle Shell guardados.
>   - Para el resto de los comandos de la tabla (`commands.rs`): asegurar que cada uno muestre al menos su guía de uso, descripción y opciones/valores cuando aplique (y que se pueda navegar con flechas, aceptar con `Tab`/`Enter` o clic).
> - Verificar por qué actualmente no se está renderizando o activando el popup de sugerencias en la TUI y corregirlo.
> - Agregar tests de TUI que validen que escribir `/`, `/theme`, `/new`, etc. produce sugerencias visibles y seleccionables.

### S5 — Verification and delivery
> Ejecuta `cargo check` y `cargo test` completos en `src-tauri` (y tests de `ui` si aplica/toca algo de frontend) y asegúrate de que TODO compile y pase sin regresiones.
> Verifica `git status` y `git diff --stat` para confirmar que no dejaste archivos basura.
> Déjame un resumen ejecutivo claro en tu respuesta final con:
> - Qué causa raíz encontraste en cada uno de los 4 puntos.
> - Qué archivos modificaste y qué cambiaste exactamente.
> - Qué tests ejecutaste y sus resultados observados.
> - Rama/commits creados y cualquier detalle pendiente para revisar mañana.
> ÚNICA restricción: no hagas `git push` al remoto, no hagas merge directo a `main` sin dejarlo en una rama/worktree revisable, ni ejecutes comandos destructivos fuera del repositorio. Trabaja en una rama dedicada (por ejemplo `feat/overnight-ux-terminal-radar`) con commits incrementales y limpios.

## Tasks
- T1 | S1 | worker permissions; parallel independent substantial behavior | in_progress | commit pending | Risk: item 2 (permission guards)
- T2 | S2,S3 | worker terminal/session integration; coupled delivery and identity share host/dispatch | pending | commit pending | Risk: items 3,4 (shared contracts and concurrency)
- T3 | S4 | worker slash completion; independent TUI behavior | pending | commit pending | Risk: item 3 (shared command input)
- T4 | S1-S5 | parent integration, independent verifier, complete cargo check/test, local commits | pending | commit pending

## Log
### L1 — Original request
MODO AUTÓNOMO NOCTURNO — PERMISOS ABSOLUTOS

    Estás trabajando en el repositorio `C:\Users\diego\Aether` (Aether / Agent Radar).
    IMPORTANTE SOBRE AUTONOMÍA:
    - Tienes PERMISOS ABSOLUTOS durante toda esta sesión para leer archivos, crear y modificar worktrees o ramas locales, editar código, crear/actualizar tests y ejecutar compilaciones
    y suites de tests (`cargo test`, `cargo check`, etc.).
    - NO me pidas permiso ni confirmación para nada: estaré ausente toda la noche y no podré responder. Si encuentras una duda de implementación, elige la opción técnicamente más
    sólida, segura y consistente con la arquitectura del repo, documéntala y continúa.
    - ÚNICA restricción: no hagas `git push` al remoto, no hagas merge directo a `main` sin dejarlo en una rama/worktree revisable, ni ejecutes comandos destructivos fuera del
    repositorio. Trabaja en una rama dedicada (por ejemplo `feat/overnight-ux-terminal-radar`) con commits incrementales y limpios.

    Tu misión esta noche es diagnosticar la causa raíz, diseñar e implementar mejoras sólidas (con tests automatizados que demuestren cada fix) para estos 4 problemas críticos de
    Aether:

    ---

    ### 1. Rediseño del sistema de permisos y confirmaciones (cero fatiga de aprobaciones)
    **Problema actual:**
    Aether pide permiso constantemente por acciones rutinarias que el usuario ya autorizó explícitamente (por ejemplo, crear o modificar un git worktree, o editar/operar sobre archivos
    dentro de un proyecto/raíz autorizada).

    **Dónde investigar:**
    - `src-tauri/src/assistant/policy.rs`
    - `src-tauri/src/aether/direct/mission.rs` y `src-tauri/src/aether/direct/work.rs`
    - `src-tauri/src/aether/dispatch/tools.rs`, `control.rs`, `integrate.rs`
    - `src-tauri/src/tui/guard.rs`

    **Qué debes lograr:**
    - Ajustar las reglas de confirmación/política para que Aether **solo pida confirmación** ante acciones **realmente destructivas o peligrosas**:
      - Borrado irreversible (`rm -rf`, `git reset --hard`, `git clean -fd`, `/discard` cuando hay cambios sin commitear, etc.).
      - Comandos con impacto externo/red/admin (`git push --force`, `sudo`, modificación de sistema/registro, publicación, descarga+ejecución).
      - Exposición o envío de credenciales/secretos.
    - Eliminar confirmaciones redundantes cuando el usuario ya dio autorización o la operación ocurre dentro de raíces/worktrees permitidos (crear worktrees de misión, modificar
    archivos dentro del alcance autorizado, lanzar agentes y enviarles instrucciones de trabajo).
    - Mantener la seguridad de límites de workspace (`projects::guarded` / `mission_repo_allowed`), pero sin fricción absurda en el flujo normal.
    - Agregar o actualizar tests unitarios que verifiquen qué acciones pasan sin confirmación y cuáles siguen exigiendo confirmación.

    ---

    ### 2. Rendimiento de terminales de agentes, accesibilidad y entrega garantizada del prompt inicial
    **Problema actual:**
    1. Cuando Aether crea un worktree o lanza un agente para trabajar en un proyecto X, **crea la instancia de la terminal del agente pero NO le envía el prompt/mensaje inicial** y no
    lo deja trabajando.
    2. Esto NO ocurre solo por lentitud de arranque de Gentle Shell: **tampoco les llega el prompt a Claude Code ni a Codex**, a pesar de que inician muy rápido.
    3. Además, al crear una sesión desde el chat de Aether, a veces se crean/muestran **terminales inaccesibles** (no se pueden abrir/adjuntar) y el rendimiento general de las
    terminales de agentes necesita mejorar (latencia de spawn, flujo de E/S, buffering, refresco en UI/TUI y detección de estado).

    **Dónde investigar:**
    - `src-tauri/src/terminal/` (`host.rs`, `client.rs`, `commands.rs`, `console.rs`, `win.rs`, `gentle_extension.rs`, `gentle_profiles.rs`, `gentle_extension/aether-profile.ts`)
    - `src-tauri/src/assistant/actions/launch.rs`
    - `src-tauri/src/aether/dispatch/tools.rs` (`deliver_later`), `watch.rs` y `control.rs`
    - `src-tauri/src/tui/terminal_view/` (`attached.rs`, `pane.rs`)

    **Qué debes lograr:**
    - Encontrar la causa raíz exacta de por qué el prompt inicial no llega a Claude, Codex ni Gentle Shell (revisar: timing/readiness de ConPTY, `write_guarded` / `ExpectedOwner`,
    condiciones de carrera entre `spawn` y `deliver_later`, detección de prompt listo en la TUI del agente, saltos de línea `\r` vs `\n` o bracketed paste en Windows ConPTY, o fallos
    silenciosos).
    - Implementar una entrega determinista y confiable del prompt inicial para Claude, Codex y Gentle Shell:
      - Esperar de forma inteligente a que el agente esté realmente listo para recibir entrada (readiness señalizada por salida/idle/prompt o protocolo, no un `sleep` ciego frágil).
      - Enviar el texto correctamente formateado y verificar que fue aceptado por la terminal; si falla por race condition transitoria, reintentar con backoff acotado y reportar estado
      real (nunca fingir entrega).
    - Optimizar el rendimiento del subsistema de terminales (reducir locks innecesarios, polling agresivo, copias/allocations excesivas en lectura/render de salida PTY).
    - Escribir tests que cubran la cola/entrega del prompt inicial y casos de arranque lento vs rápido.

    ---

    ### 3. Correlación de sesiones, detección de worktrees y estabilidad del Radar
    **Problemas actuales (todos observados en producción):**
    1. **Sesión duplicada e inaccesible al crear desde el chat:** Al crear una sesión con ayuda de Aether en el chat (con un modelo específico), aparecen **2 terminales/sesiones
    iguales**:
       - Una dice el proyecto correcto (ej. `aether`), pero no se puede acceder a ella.
       - La otra sí tiene el modelo correcto y recibió el prompt, pero el sistema la muestra como **"sin proyecto"** y tampoco se puede abrir.
       Esto apunta a un fallo de correlación/deduplicación entre la terminal del host (`hosted_id` / `linked_session_id`), el origen (`claude_origin.rs`, `pi_live.rs`, `opencode`,
       `codex_watcher.rs`) y el Radar (`tui/radar.rs` / `monitor.rs`).
    2. **Worktrees vs proyecto padre:** Cuando existe un directorio que es un **git worktree** creado sobre otro proyecto, Aether/Radar debe detectar correctamente que **pertenece a ese
    proyecto padre, pero en calidad de worktree** (no como un proyecto separado sin relación ni como "sin proyecto").
    3. **Pérdida repentina de proyecto ("sin proyecto" tras 10 min):** Una sesión externa de **Claude Code** (NO creada dentro de Aether) estuvo ejecutándose perfectamente durante ~10
    minutos identificando bien su proyecto, y de repente en el Radar cambió su proyecto a **"sin proyecto"**, cuando 1 minuto antes estaba bien identificada.

    **Dónde investigar:**
    - `src-tauri/src/collector.rs`
    - `src-tauri/src/claude_origin.rs` y `src-tauri/src/adapters/claude.rs`
    - `src-tauri/src/aether/projects.rs` y `src-tauri/src/aether/workspace.rs`
    - `src-tauri/src/aether/dispatch/tools.rs` (`mission_project_groups`)
    - `src-tauri/src/monitor.rs`, `src-tauri/src/tui/radar.rs` y `src-tauri/src/tui/terminal_view/attached.rs`

    **Qué debes lograr:**
    - **Correlación única host <-> sesión de agente:** Asegurar que cuando Aether lanza un agente desde el chat, la terminal del host y la sesión de agente (Claude/Codex/Gentle Shell)
    se enlacen en **una sola entidad coherente** con su proyecto correcto y **siempre accesible/abrible** desde el Radar y el chat (sin duplicados fantasma en "sin proyecto").
    - **Detección universal de worktrees:** Implementar/unificar resolución de git worktrees (por ejemplo leyendo `.git` si es archivo `gitdir: ...` / `commondir` o `git rev-parse
    --git-common-dir` con caché/bounds para no bloquear) para que cualquier worktree —creado por Aether o externamente— se asocie a su proyecto raíz canónico conservando metadata de que
    es un worktree (rama/ruta del worktree).
    - **Estabilidad de proyecto en el Radar (bug de los 10 minutos):** Diagnosticar por qué una sesión viva de Claude Code pierde su proyecto y cae a "sin proyecto" (revisar: eventos de
    hook/transcript posteriores sin `cwd` que pisan `project` con `None`, ventanas de expiración como `GENTLE_LIVE_WINDOW_MS` / `LIVE_WINDOW_MS`, re-escaneo o normalización de rutas en
    Windows). Garantizar que una vez resuelto el `project` válido de una sesión activa, un evento sin `cwd` o un refresco de ventana nunca lo degrade a "sin proyecto".
    - Agregar tests de regresión específicos:
      1. Sesión lanzada desde Aether correlacionada en una sola entrada abrible con su proyecto (sin duplicado en "sin proyecto").
      2. Worktree externo detectado como worktree perteneciente al proyecto padre.
      3. Sesión externa de Claude Code que tras >10 minutos y múltiples eventos (incluyendo eventos sin `cwd` o refrescos) mantiene intacto su proyecto en el Radar.

    ---

    ### 4. Autocompletado y sugerencias visibles para todos los comandos `/`
    **Problema actual:**
    Al escribir comandos como `/theme`, `/new` o cualquier otro slash command en la barra de entrada, **no aparece nada** que guíe al usuario sobre qué comandos existen, su uso o qué
    opciones/argumentos aceptan. Todos los comandos deben tener sugerencias visibles e interactivas.

    **Dónde investigar:**
    - `src-tauri/src/tui/commands.rs` (tabla de comandos, `Preview`, `suggestion_at`, navegación/selección)
    - `src-tauri/src/tui/commands/direct.rs` y `src-tauri/src/tui/commands/conversation.rs`
    - `src-tauri/src/tui/chat/panel.rs` y `src-tauri/src/tui/chat/panel/prompt.rs`
    - `src-tauri/src/tui/theme.rs`, `src-tauri/src/tui/mention.rs`, `src-tauri/src/tui/prompts.rs`

    **Qué debes lograr:**
    - Hacer que al escribir `/` se muestren **siempre sugerencias visibles** con todos los comandos disponibles, su uso y descripción corta, filtrando en tiempo real según lo que el
    usuario escribe.
    - Cuando el usuario ya escribió un comando completo (por ejemplo `/theme `, `/new `, `/profile `, etc.) y pasa a escribir argumentos, mostrar **sugerencias contextuales de
    argumentos/valores disponibles**:
      - Para `/theme`: listar los temas disponibles (y resaltar el activo).
      - Para `/new`: sugerir programas disponibles (`claude`, `codex`, `gentle-shell`, etc.), rutas/proyectos conocidos (`@carpeta`) y el formato de la tarea.
      - Para `/profile`: listar perfiles de Gentle Shell guardados.
      - Para el resto de los comandos de la tabla (`commands.rs`): asegurar que cada uno muestre al menos su guía de uso, descripción y opciones/valores cuando aplique (y que se pueda
      navegar con flechas, aceptar con `Tab`/`Enter` o clic).
    - Verificar por qué actualmente no se está renderizando o activando el popup de sugerencias en la TUI y corregirlo.
    - Agregar tests de TUI que validen que escribir `/`, `/theme`, `/new`, etc. produce sugerencias visibles y seleccionables.

    ---

    ### Criterio de cierre y reporte final
    Antes de terminar:
    1. Ejecuta `cargo check` y `cargo test` completos en `src-tauri` (y tests de `ui` si aplica/toca algo de frontend) y asegúrate de que TODO compile y pase sin regresiones.
    2. Verifica `git status` y `git diff --stat` para confirmar que no dejaste archivos basura.
    3. Déjame un resumen ejecutivo claro en tu respuesta final con:
       - Qué causa raíz encontraste en cada uno de los 4 puntos.
       - Qué archivos modificaste y qué cambiaste exactamente.
       - Qué tests ejecutaste y sus resultados observados.
       - Rama/commits creados y cualquier detalle pendiente para revisar mañana.

### L2 — Initial routing and preservation
- Read-only explorer mapped existing Danger tiers, launch, origin dedupe, and command preview; precise causes remain for bounded writers to reproduce.
- Prior dirty changes preserved in baseline ed0a199, separately from overnight fixes; recovery patch is .git/overnight-baseline.patch. Never overwrite/remove this baseline behavior indiscriminately.
- Three substantial independent writer units: permissions (policy/direct gates), terminal/session integration (delivery and correlation are coupled), slash UI (preview/render/input). Parent alone integrates seams and commits. Exactly one visible task is in_progress; parallel units remain pending until integrated.
- Risk items 2/3/4 require one independent verification after self-checks. RDD is off, no native review lifecycle.
- Autonomous implementation decisions use conservative bounded behavior; no secrets/credentials read, no publishing, no main merge.
