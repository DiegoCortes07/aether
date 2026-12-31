# Iteración autónoma nocturna y por lotes en Aether

**Estado:** diseño técnico revisado tras auditoría adversarial del código en el commit `89e033b` (no implementado).

**Objetivo:** permitir que el usuario pida a Aether trabajar **toda la noche** o durante **X iteraciones** hasta entregar **resultados concretos**, **sin ninguna intervención humana durante el proceso**. El usuario autoriza una sola vez al inicio y, al final, revisa todo lo realizado para **aceptarlo o rechazarlo**.

---

## 1. Respuesta rápida: qué cambia respecto al plan inicial

Para lograr autonomía real sin intervención intermedia **no hace falta construir un tercer orquestador ni introducir T3 Code a ciegas**. La crítica del código actual (`89e033b`) mostró cuatro decisiones que simplifican y hacen viable el diseño:

| Decisión | Enfoque adoptado | Qué se evita |
| --- | --- | --- |
| **Motor de autonomía** | **Evolucionar [`aether/workbench/`](../src-tauri/src/aether/workbench.rs)** (que ya implementa confirmación única nocturna, wake JSON sin herramientas, auditoría transaccional e informes matutinos) para sustituir la idea de un módulo paralelo. | Crear un tercer orquestador (`aether/campaign/`) compitiendo con `workbench` y `pipelines` por las mismas frases del chat. |
| **Control de los 4 ejecutores** | **Protocolos estructurados no-PTY en Rust** reutilizando los drivers nativos que Aether ya tiene (`claude stream-json`, `codex app-server`/`exec --json`, `agy acp`) y adoptando `gentle-shell --mode rpc` con `GENTLE_SHELL_INTERACTIVE_HOST=1`. | Depender de tecleo simulado en PTY (`vt100`, scraping de prompts), de 4 `Symbol.for` privados en `aether-profile.ts`, o de T3 Code antes de demostrar compatibilidad real con Gentle Shell. |
| **Continuidad y recuperación** | **Extraer el coordinador a un daemon headless** (sobre `observer::backend::Backend`) y **persistir cada intento en SQLite antes del spawn** con clave de idempotencia y `commit_base`. | Morir al cerrar la TUI (`tui::run()`) y quedar varado al reiniciar porque `Aether::missions` hoy vive solo en RAM. |
| **Alcance inicial realista** | **Pistas independientes por worktree (`tracks`) sin merges multipadre nocturnos**, cubriendo 4 modos unificados (objetivo, mejora visual encadenada/variantes, múltiples funcionalidades abiertas e ideación autónoma), verificación mecánica obligatoria, crítica independiente sin debate tripartito y política honesta de `git-only`, benchmarks y verificación visual. | Sobrediseño prematuro (DAGs multipadre con merges cruzados nocturnos, debate con 3.º agente árbitro, 6 tablas paralelas, promesas de GUI interactiva en GitHub Actions). |

> [!IMPORTANT]
> **Invariantes que no se negocian:**
> 1. El coordinador de Aether **solo decide y delega**; la implementación, pruebas y crítica las hacen sesiones reales de **Claude Code, Codex, Antigravity CLI (AGY) y Gentle Shell completo** (con su launcher, perfiles y subagentes).
> 2. **Cero preguntas durante el encargo:** si algo requiere permiso fuera de alcance o decisión humana, el intento afectado se detiene limpiamente y queda en el informe final; nunca se auto-responde como si fuera el usuario.
> 3. **Cero promoción automática:** el encargo nunca hace `merge` a la rama base, nunca modifica `main` y nunca promueve en Cloud. Aceptar o rechazar ocurre siempre al final, con decisión explícita del usuario.

---

## 2. Los 4 modos soportados y el modelo de pistas (`tracks`)

Un mismo motor (`workbench` evolucionado) soporta los cuatro usos reales mediante **pistas independientes (`tracks`)**, donde cada pista parte de `base_branch` en su propio worktree y mantiene su propio `último candidato válido`, sin mezclar ramas entre sí durante la noche:

| Modo | Ejemplo de petición del usuario | Topología de worktrees | Qué exige para acreditar el resultado |
| --- | --- | --- | --- |
| **1. Objetivo concreto (`objetivo`)** | *"Construye X con estos criterios durante 8 horas o 6 iteraciones."* | **1 pista** encadenada sobre su último candidato válido. | Todos los criterios `C1..Cn` probados sobre el SHA final + checks en verde + 0 hallazgos bloqueantes. |
| **2. Mejora / aspecto visual (`mejora`)** | *"Itera 3 veces para mejorar el aspecto visual de X (un agente, luego otro y luego otro)"* o *"dame 3 propuestas visuales"*. | **`encadenado`** (Agente 1 → 2 → 3 acumulando mejoras en worktrees sucesivos) o **`variantes`** (3 pistas paralelas desde `base_branch` para elegir una). | Capturas reales **antes/después** del arnés visual (Playwright web o PTY→PNG TUI), checks en verde y checklist objetivo (contraste, jerarquía, cero recortes, estados vacíos/error). |
| **3. Múltiples funcionalidades o ideas abiertas (`pistas`)** | *"Implementa funcionalidades 1, 2 y 3 (aunque sean locas), cada una en su worktree, acercándose al máximo a mi idea."* | **1 pista por funcionalidad** (`F1`, `F2`, `F3`), cada una aislada desde `base_branch`. | **Acreditación previa** (mini-contrato verificable + prueba/demo real antes de editar) + checks sin regresiones + **crítica de fidelidad contra tu texto original** (rechaza cascarones vacíos o soluciones simuladas). |
| **4. Ideación + desarrollo autónomo (`descubrimiento`)** | *"Itera sobre el proyecto X, piensa 3 funcionalidades útiles o mejoras de rendimiento que probar y desarróllalas en su worktree."* | **Etapa 0 de exploración** (solo lectura) + filtro de calidad → **1 pista independiente por propuesta aprobada** (`P1..Px`). | Cada propuesta debe citar evidencia real (`archivo:línea`). En **rendimiento**, exige **benchmark reproducible `antes` (`base_branch`) vs `después` (SHA)** en el mismo entorno; si no supera el ruido, cierra como **`Experimento sin mejora`** en lugar de venderlo como éxito. |

> [!NOTE]
> **Por qué las pistas no se mezclan de noche:** si `F2` falla, se bloquea o resulta inviable, **no contamina ni detiene a `F1` ni a `F3`**. Al despertar revisas cada worktree por separado y eliges exactamente cuáles aceptas y cuáles descartas.

---

## 3. Flujo completo de punta a punta

```mermaid
flowchart TD
    U1["1. Usuario da objetivo, ideas o peticion de ideacion + limite"] --> P["2. Aether construye contrato (modo + pistas) y tarjeta de autorizacion unica"]
    P -->|"Usuario confirma UNA vez (escrito)"| D["3. Daemon headless inicia encargo en SQLite"]
    P -->|"Usuario ajusta o cancela"| U1

    D --> D0{"Modo descubrimiento?"}
    D0 -->|"Si"| EXP["Etapa 0: agente explorador propone X ideas con evidencia + filtro de calidad"]
    EXP --> TR["Crear pistas independientes (P1..Px) desde base_branch"]
    D0 -->|"No"| TR

    TR --> C{"4. Coordinador elige pista activa y siguiente paso (JSON validado por Rust)"}
    C -->|"Acreditacion previa (ideas abiertas)"| SPEC["Mini-contrato verificable + prueba/demo antes de editar (o descarte por inviabilidad)"]
    SPEC --> C
    C -->|"Lanzar iteracion en pista"| W["5. Preparar worktree desde ultimo candidato valido de la pista + brief en archivo"]
    W --> E["6. Ejecutar agente real por protocolo estructurado (no PTY)"]
    E --> S{"7. Entrega observable + 0 hijos activos + arbol limpio + commit?"}
    S -->|"Bloqueo / permiso / error"| R["Manejo automatico sin usuario (reintento acotado, cambio de proveedor o aislar pista)"]
    R --> L{"Queda presupuesto/tiempo/pistas abiertas?"}
    S -->|"Si: estado Entregado"| V["8. Verificacion mecanica sobre el SHA exacto (+ benchmark antes/despues si es rendimiento)"]
    V -->|"Falla checks o sin mejora real"| R
    V -->|"Pasa: estado Comprobado"| K["9. Critica independiente (tecnica + fidelidad a la idea + visual si hay arnes)"]
    K -->|"Hallazgos bloqueantes"| R
    K -->|"Sin bloqueantes: estado Revisado"| CK["10. Promover SHA como ultimo candidato valido de esa pista"]
    CK --> L

    L -->|"Si"| C
    L -->|"No (pistas cerradas, limite o bloqueo global)"| F["11. Cierre ordenado + informe final por pista + SHAs acreditados"]
    C -->|"Terminar (criterios cubiertos)"| F

    F --> U2["12. Revision final del usuario (pista por pista)"]
    U2 -->|"Aceptar seleccionadas (ej. F1 y F3)"| M["Integrar secuencialmente SHAs elegidos + re-verificar conjunto (/merge o Cloud)"]
    U2 -->|"Rechazar (ej. F2 o todo)"| X["Descartar pistas rechazadas y limpiar worktrees (/discard); base intacta"]
```

---

## 4. Fase 1 — Entrada del usuario y autorización única

El usuario escribe en lenguaje natural qué quiere lograr y durante cuánto tiempo o cuántas iteraciones, por ejemplo:

> *"Construye X en este proyecto con estos criterios. Itera toda la noche (o hasta 8 iteraciones) usando los agentes disponibles, verifica y critica el resultado, y déjamelo listo para revisar mañana."*
>
> O bien: *"Itera 3 veces para mejorar el aspecto visual de X (un agente, luego otro y luego otro)"*, *"Implementa las funcionalidades 1, 2 y 3, cada una en su worktree"*, o *"Piensa 3 mejoras de rendimiento o funcionalidades útiles en X y desarróllalas en su worktree"*.

### 4.1 Qué fija Aether antes de arrancar

Antes de ejecutar nada, Aether transforma la petición en un **contrato inmutable del encargo** guardado en SQLite y presenta **una única tarjeta de confirmación escrita** (nunca por voz) que cubre todo el proceso:

| Campo del contrato | Qué define | Por qué elimina preguntas posteriores |
| --- | --- | --- |
| **Modo y topología (`kind` / `mode`)** | `objetivo`, `mejora` (`encadenado` o `variantes`), `pistas` (múltiples funcionalidades independientes) o `descubrimiento` (ideación autónoma de funcionalidades o rendimiento). | Define si el trabajo acumula sobre 1 pista o abre `X` pistas aisladas desde `base_branch`. |
| **Criterios o interpretación inicial** | Lista numerada y versionada (`C1..Cn`), interpretación concreta de cada funcionalidad pedida (`F1..Fn`) o foco de búsqueda en `descubrimiento` (funcionalidades vs rendimiento + máximo de propuestas). | Evita que ideas abiertas o "locas" deriven en otra cosa; el usuario corrige la interpretación una sola vez antes del «sí». |
| **Alcance de repositorios** | Repo(s) dentro de raíces autorizadas, rama base exacta y política local (`standard` vs `git-only`). | Impide tocar repos no aprobados o ejecutar builds locales en repos `git-only`. |
| **Ejecutores y perfiles permitidos** | Lista explícita de ejecutores autorizados (`claude`, `codex`, `agy`, `gentle-shell`), modelos/perfiles permitidos (incluidos perfiles de Gentle Shell) y alternativas de respaldo. | Permite conmutar de proveedor si uno falla o agota cuota sin preguntar al usuario. |
| **Límites exigibles** | Límite elegido: `max_iterations` (X iteraciones) y/o `deadline` (hora exacta con zona horaria; `"toda la noche"` = 10 h por defecto con reserva de cierre configurable), tiempo máximo por intento y máximo de reintentos por fallo/hallazgo. | Garantiza parada acotada incluso si un proveedor no reporta cuota. |
| **Telemetría de cuota (honesta)** | Qué proveedores reportan cuota real hoy y cuáles quedan marcados como *"cuota no medible"* (por ejemplo `agy` en Windows mientras `agy_usage.rs` tenga `ENABLED = false`, o fan-out interno de subagentes de Gentle Shell). | Evita pausas sorpresa en el primer lanzamiento y falsas promesas de techo monetario. |
| **Concesión de acciones** | Qué queda preautorizado **solo para este encargo**: crear worktrees, lanzar/continuar/cancelar agentes, crear commits locales, ejecutar checks en el entorno autorizado y (si el usuario lo activa en modo Cloud) `Publish`/`Dispatch`/`Retry`/`Refresh` sobre ramas temporales `aether-cloud/<batch>`. | Sustituye las confirmaciones operación por operación sin desactivar las protecciones globales ni simular `"sí"` en tarjetas manuales. |
| **Fuera de permiso (siempre)** | `merge` a rama base, `push` a `main`/`develop`, `Promote` / `MainPr` en Cloud, cambiar credenciales, instalar paquetes globales o ampliar repositorios. | Garantiza que el usuario conserva el control total de aceptación o rechazo al final. |

### 4.2 Regla estricta para repositorios `git-only` (como Aether)

En repositorios con política `git-only` ([AGENTS.md](../AGENTS.md), [`cloud_policy.rs`](../src-tauri/src/aether/cloud_policy.rs)), el código actual solo bloquea herramientas del chat de Aether, **no** encierra a los CLIs despachados en el PC local.

Por ello, al validar la tarjeta inicial:
- Si el repo es `git-only` y el entorno de ejecución configurado es el **PC local**, Aether **rechaza iniciar en modo desatendido** (un prompt como `MISSION_INSTRUCTION` no garantiza que un agente no corra `cargo test` de noche).
- Un repo `git-only` solo admite iteración autónoma nocturna acreditada cuando los trabajadores y/o la etapa de verificación + benchmarks corren en un **host externo autorizado** (o en Aether Cloud una vez validado su piloto).
- **Caso específico de ideación o rendimiento sobre el propio Aether:** en el PC local solo sería posible explorar código, proponer ideas y editar worktrees (dejando todo como `Entregado — validación y benchmark remotos pendientes`); para acreditar compilación, tests y mejora real de rendimiento antes/después se requiere obligatoriamente la máquina externa de build.

---

## 5. Fase 2 — Continuidad sin TUI y persistencia resistente a caídas

Hoy `Aether` vive dentro de `tui::run()` ([`tui.rs`](../src-tauri/src/tui.rs#L125-L184)) y `Aether::missions` vive solo en RAM ([`aether.rs`](../src-tauri/src/aether.rs#L2338)). Si la TUI se cierra o el proceso reinicia, los hilos de seguimiento mueren y las misiones en curso quedan irrecuperables.

Para que "toda la noche" funcione sin intervención:

1. **Daemon coordinador desacoplado de la TUI:**
   - Extraer `observer::backend::Backend` y el coordinador del encargo a un proceso headless propio (o modo de `aether-observer` usando su IPC existente en [`observer/server.rs`](../src-tauri/src/observer/server.rs)), sin dependencia de `is_terminal()`.
   - La TUI pasa a ser un cliente que se conecta para autorizar, observar progreso (si el usuario mira) y revisar al final. Cerrar la terminal **no detiene el encargo**.
   - **Condición de infraestructura explícita:** el proceso solo puede decidir mientras el host donde corre permanezca encendido. Si corre en el portátil del usuario y este se suspende, el encargo se pausa y reconcilia al despertar; "toda la noche con el portátil cerrado" exige alojar el daemon y los ejecutores en una máquina encendida o servidor remoto.

2. **Persistencia de pistas e intentos antes del spawn (sin estado crítico en RAM):**
   - Extender [`persistence/workbenches.rs`](../src-tauri/src/persistence/workbenches.rs) (consolidando el seguimiento de misiones) con cuatro tablas mínimas vinculadas al encargo:
     - `workbench_tracks`: `track_id`, `mode` (`chained` | `independent`), `origin` (`user` | `discovered`), `category` (`goal` | `visual` | `feature` | `performance`), `title`, `original_prompt_ref`, `mini_spec_ref`, `base_sha`, `last_valid_candidate_id`, `budget_iterations`, `status` (`pending` | `active` | `ready` | `partial` | `no_gain` | `infeasible` | `blocked`).
     - `workbench_attempts`: `attempt_id`, `track_id`, `round`, `role` (`discover` | `specify` | `implement` | `fix` | `critic_tech` | `critic_visual`), `idempotency_key`, `executor`, `executor_version`, `profile_or_model`, `external_session_id`, `repo`, `worktree_path`, `branch`, `commit_base`, `commit_head`, `run_state`, `delivery_state`, `last_event_cursor`.
     - `workbench_candidates`: `candidate_id`, `track_id`, `sha`, `parent_candidate_id`, `stage` (`delivered` | `verified` | `reviewed` | `no_gain` | `rejected` | `accepted`), `is_last_valid`, `check_recipe_sha`, `bench_before_json`, `bench_after_json`, `created_ms`.
     - `workbench_findings`: `finding_id`, `track_id`, `candidate_id`, `criterion_id`, `kind` (`defect` | `fidelity` | `visual` | `performance`), `severity` (`blocker` | `major` | `minor`), `evidence_ref`, `status` (`open` | `fixed` | `disputed` | `deferred`), `resolved_by_candidate_id`.
   - **Regla de escritura previa:** antes de lanzar un proceso externo se graba el `attempt` en estado `launching` junto con la entrada de auditoría `pending` en la misma transacción SQLite. Si el daemon cae antes de recibir acuse, al reiniciar busca el `external_session_id` o marca el intento como `uncertain` sin relanzar trabajo duplicado a ciegas.

---

## 6. Fase 3 — Cómo se encadena cada iteración sin intervención

Cada iteración sigue un bucle determinista gobernado por código Rust, donde el modelo coordinador solo elige qué encargar y nunca ejecuta ni edita directamente.

### 6.1 Coordinador estrictamente limitado a decidir

Para cerrar las fugas encontradas en el código actual (`mcp_call` sin confirmación en un contexto de solo lectura, `git_status(fetch=true)`, `read_file` fuera de raíces, `integrate_agent_projects` generando código con el LLM, y Codex CLI conservando lecturas internas):

- El coordinador mantiene el patrón ya existente en [`workbench/coordinator.rs`](../src-tauri/src/aether/workbench/coordinator.rs#L3-L9): **una llamada acotada sin herramientas (o con allowlist positiva mínima de consulta de informes)** que devuelve **JSON estricto validado por Rust**.
- Se excluye explícitamente a **Codex CLI** como motor del coordinador mientras carezca de flag para deshabilitar sus herramientas internas de lectura ([`assistant_codex.rs`](../src-tauri/src/assistant_codex.rs#L8-L9)).
- Rust recibe únicamente evidencia observada de disco/Git/checks/crítico (nunca afirmaciones no verificadas del trabajador) y valida toda decisión contra los límites del encargo.

### 6.2 Qué ocurre dentro de una iteración (paso a paso)

0. **Etapa previa opcional — Descubrimiento y acreditación previa (modos `descubrimiento` y `pistas` abiertas/"locas"):**
   - En **`descubrimiento`**: un agente explorador en solo lectura inspecciona el repositorio y propone hasta `X` ideas concretas con evidencia (`archivo:línea`), impacto esperado y cómo se medirá su éxito. Un filtro/crítico de diseño descarta teatro de rendimiento, sobre-ingeniería o ideas duplicadas antes de crear las pistas `P1..Px`.
   - En **funcionalidades abiertas o "locas"**: antes de editar código a gran escala, la primera iteración de la pista (`role = specify`) produce un **mini-contrato verificable** guardado en archivo: qué arquitectura toca, qué invariantes preserva y **qué prueba automatizada o demo real demostrará que funciona de verdad**. Si existe una imposibilidad técnica dura (p. ej. dependencia externa o credencial no disponible), se acredita con evidencia y la pista cierra como `infeasible` sin inventar soluciones falsas.

1. **Selección de pista, objetivo y ejecutor:**
   - El coordinador inspecciona las pistas abiertas (`workbench_tracks`), sus criterios `C1..Cn`, el último candidato válido de cada pista y los hallazgos pendientes del crítico.
   - Emite una decisión tipada sobre una pista concreta:
     - `specify` (acreditación previa en ideas abiertas),
     - `implement` (avanzar criterios pendientes o la siguiente pasada visual),
     - `fix` (corregir hallazgos bloqueantes o fallos de verificación del candidato actual), o
     - `finish` (solo admitida por Rust si se cumplen las condiciones de la §7).
   - Selecciona ejecutor, modelo/perfil (incluyendo perfiles de Gentle Shell, ausentes hoy en `workbench/coordinator.rs:429`) dentro de la lista autorizada.

2. **Materialización del worktree y brief inmutable en archivo:**
   - Rust crea siempre un **worktree y rama nuevos** para la pista: en modo `encadenado` parte del **`último candidato válido` de esa pista** (o `base_branch` en la iteración 1 / rollback); en modo `variantes` o pistas independientes parte siempre de `base_branch`. Nunca reutiliza el árbol donde otro agente podría seguir vivo.
   - El encargo se escribe como archivo inmutable de handoff/brief (superando el recorte `TASK_CHARS = 1700` de `pipeline.rs`) con: el texto original literal de la idea del usuario, criterios `C1..Cn`, mini-contrato (si aplica), `commit_base` exacto, archivos/reglas del proyecto, capturas o hallazgos reproducibles previos y formato de entrega esperado.

3. **Ejecución por protocolo estructurado (no PTY):**
   - Cada trabajador corre mediante su protocolo estructurado con detección previa de `--version`:

   | Ejecutor | Canal de control estructurado | Identidad y continuación | Bloqueos, hijos y cancelación |
   | --- | --- | --- | --- |
   | **Claude Code** | `claude -p --input-format stream-json --output-format stream-json` (modo trabajador con sus herramientas activas, basado en [`assistant_claude_native.rs`](../src-tauri/src/assistant_claude_native.rs)) | `--session-id <uuid>` determinista desde el arranque; continuación por `--resume <uuid>` / stream. | Eventos estructurados de permiso/turno; terminación de árbol vía `Job::terminate`. |
   | **Codex** | `codex app-server` JSON-RPC (base ya usada en [`codex_usage.rs`](../src-tauri/src/codex_usage.rs)) o `codex exec --json` + `resume` | ID de hilo/sesión devuelto explícitamente por el protocolo (eliminando la correlación ambigua por `cwd + timestamp`). | Eventos estructurados de aprobación y fin de turno; cancelación RPC + `Job::terminate`. |
   | **Antigravity CLI (`agy`)** | `agy acp` JSON-RPC (base ya usada en [`assistant_agy_native.rs`](../src-tauri/src/assistant_agy_native.rs), sin `tools: []`) | ID de conversación/sesión ACP explícito. *(Ver nota de Windows: Credential Manager compartido impide multi-cuenta paralela.)* | `session/request_permission` estructurado; cancelación ACP + `Job::terminate`. |
   | **Gentle Shell completo** | `gentle-shell --mode rpc` con `GENTLE_SHELL_HOME` y `GENTLE_SHELL_INTERACTIVE_HOST=1` | `-- --session-id <uuid>` + selección de perfil por sesión sin mutar `profiles.json` global ni depender de 4 `Symbol.for` internos. | Stream `gentle-agents.activity/v1` para visibilidad inmediata de subagentes hijos, bloqueos y cancelación de todo el subárbol. |

4. **Detección fiable de fin de intento (sustituyendo el silencio de PTY):**
   - Se eliminan los timers de silencio del PTY (`dispatch/watch.rs`) como señal de finalización.
   - Un intento solo pasa a estado **`Entregado`** cuando concurren las **cuatro** condiciones verificadas por Rust:
     1. El protocolo estructurado reporta fin de ejecución del agente raíz (no un `TurnEnd` intermedio).
     2. **Cero subagentes o procesos hijos activos** en el árbol de sesión (incluidos hijos de Gentle Shell).
     3. **Árbol Git limpio** (`git status --porcelain --untracked-files=all` vacío) y al menos un commit nuevo sobre `commit_base` (o declaración explícita de *sin cambios* en roles de revisión).
     4. **Archivo/mensaje de entrega estructurado** parseable con resumen de cambios, criterios abordados y comprobaciones realizadas por el agente.

5. **Verificación técnica mecánica y benchmarks (independiente del agente):**
   - Rust ejecuta la receta de verificación del proyecto sobre el **SHA exacto** del candidato (nunca se fía de que el agente diga "pasaron los tests"):
     - **Repos estándar:** ejecuta la receta configurada en `.aether/project.json` (o comando declarado en el contrato) en el worktree del candidato.
     - **Repos `git-only` / Cloud:** usa la concesión de campaña sobre Aether Cloud (`Publish` a `aether-cloud/<batch>` → `Dispatch` → `Refresh` hasta completar) validando `bound()`, `checks()` y cobertura de plataformas sobre ese SHA exacto.
   - **Regla adicional para pistas de rendimiento:** se ejecuta el mismo benchmark reproducible sobre `base_branch` (`bench_before`) y sobre el SHA del candidato (`bench_after`) en el mismo entorno. Si la mejora no supera el umbral de ruido o empeora métricas, el candidato se marca `no_gain` y no se promueve como mejora válida.
   - Si pasa al 100%, el candidato asciende a estado **`Comprobado técnicamente`**. Si cambia un solo byte del commit después, ese estado se invalida automáticamente.

6. **Crítica independiente (técnica, de fidelidad a la idea y visual):**
   - Se lanza una **sesión distinta** (preferiblemente de otro ejecutor autorizado) en modo solo lectura sobre el candidato `Comprobado`.
   - Recibe **el texto original literal de la idea del usuario**, el mini-contrato (si existió), el diff real `base..SHA` y la evidencia de verificación/benchmarks — **no** solo el resumen del implementador.
   - **Auditoría de fidelidad:** en funcionalidades nuevas o ideas abiertas, el crítico comprueba explícitamente si el candidato implementa realmente la idea solicitada o si dejó un cascarón vacío / lógica simulada; un engaño o implementación hueca es automáticamente un hallazgo `blocker`.
   - **Crítica visual (cuando el proyecto tiene UI y entorno autorizado):** un arnés determinista versionado (Playwright headless para web; PTY con tamaños fijos → captura SVG/PNG para TUI) genera artefactos **antes/después** sobre el SHA exacto (pantallas, viewports, estados de error/scroll) y el crítico inspecciona esas imágenes y trazas; en cadenas visuales de `X` agentes, evita que el agente `k+1` deshaga mejoras previas o introduzca recortes. Si no existe entorno visual disponible, el estado visual queda explícitamente como **`Verificación visual pendiente`** (nunca aprobado por inferencia de código).
   - El crítico devuelve hallazgos estructurados (`finding_id`, `track_id`, `criterion_id`, `kind`, `severity`, `archivo:línea` o `captura/escenario`, `evidencia`, `corrección sugerida`).

7. **Encadenamiento a la siguiente iteración:**
   - **Si hay hallazgos `blocker`:** el candidato actual **no** reemplaza al último candidato válido de la pista; el siguiente intento se lanza en rol `fix` con esos hallazgos exactos, partiendo del commit fallido para corregirlos y repitiendo verificación + crítica del hallazgo.
   - **Si no hay hallazgos `blocker`:** el SHA actual se marca como **`Revisado`** y se promueve a **`último candidato válido` de esa pista**.
   - Si la pista aún tiene criterios abiertos o pasadas restantes (p. ej. pasada 2 de 3 en una cadena visual) y los límites lo permiten, la siguiente iteración se apila sobre ese último candidato válido; cuando la pista queda cerrada, el coordinador pasa a la siguiente pista pendiente (`F2`, `F3`, `P2`, etc.).

---

## 7. Cómo se decide que un resultado es concreto y está terminado

El modelo coordinador **no puede declarar terminado un encargo ni una pista por simple opinión**. Rust evalúa una puerta determinista por cada pista con cuatro estados separados:

| Estado | Quién lo acredita | Qué significa |
| --- | --- | --- |
| **1. Entregado** | Git + protocolo del ejecutor | Existe un SHA nuevo, árbol limpio, 0 hijos vivos y entrega estructurada. |
| **2. Comprobado técnicamente** | Ejecutor de checks (local o Cloud) | Toda la receta obligatoria pasó sobre ese SHA exacto (y, en rendimiento, benchmark `después` mejor que `antes`). |
| **3. Revisado** | Crítico independiente (técnico, fidelidad y visual si aplica) | 0 hallazgos `blocker` abiertos sobre ese SHA, fiel a la idea original y sin implementaciones simuladas. |
| **4. Aceptado / Promovido** | **Solo el usuario (al final, pista por pista)** | Integración local (`/merge`) o promoción Cloud con revisión independiente. |

### Reglas exactas de cierre automático (por pista y global)

Una pista cierra automáticamente en estado **`Listo para revisión`** cuando se cumple **todo** lo siguiente:

- **En `objetivo` y `pistas` de funcionalidades:**
  1. Todos los criterios obligatorios `C1..Cn` (o el mini-contrato de esa funcionalidad) tienen evidencia verificada asociada al **SHA del último candidato válido de la pista**.
  2. El candidato está en estado **`Revisado`** (estados 1, 2 y 3 completos sobre el mismo SHA, sin mutaciones posteriores).
  3. No existen hallazgos `blocker` abiertos (técnicos, visuales ni de fidelidad) ni verificación visual obligatoria omitida (si la visual quedó pendiente por falta de entorno, cierra como **`Parcial — verificación visual pendiente`**).
  4. Hay 0 intentos o subagentes en curso en esa pista.
- **En `mejora` (incluida cadena visual de `X` agentes) y `descubrimiento`:**
  1. Existe al menos un candidato en estado **`Revisado`** mejor que `base_branch` (con capturas antes/después en mejoras visuales y benchmark antes/después en rendimiento).
  2. Se completaron las `X` pasadas pedidas o se alcanzó el límite, **o** el coordinador declara que no quedan mejoras con impacto real (prohibido quemar tiempo restante en cambios cosméticos arbitrarios).
  3. En propuestas de rendimiento sin ganancia real sobre el ruido, la pista cierra explícitamente en **`Experimento sin mejora`** (preservando las mediciones como aprendizaje, sin recomendar integración).

El **encargo completo** termina cuando todas las pistas cerraron (`ready`, `no_gain`, `infeasible`, `partial` o `blocked`) o al vencer el límite global de tiempo/iteraciones.

### Regla de preservación del último candidato válido (por pista)

Si una pista llega al límite de tiempo o de iteraciones **en medio de una iteración que falló checks o crítica**, Aether **descarta esa iteración incompleta como entregable principal** y entrega al usuario el **`último candidato válido` de esa pista** (`is_last_valid = true`). Además, el fallo en una pista (p. ej. `F2`) **nunca altera el último candidato válido ni el worktree de las demás pistas** (`F1`, `F3`).

---

## 8. Qué pasa si algo falla, se bloquea o se interrumpe (sin intervención humana)

Durante toda la ejecución el usuario puede estar durmiendo. Ningún fallo debe quedarse colgado esperando una respuesta humana ni corromper lo ya logrado.

| Evento / fallo | Reacción automática determinista (sin preguntar al usuario) | Efecto sobre el encargo |
| --- | --- | --- |
| **Fallan las pruebas o el build** | Captura el fallo exacto (comando, salida, SHA) y lanza un intento `fix` acotado (máx. **2 reintentos** por el mismo fallo). | Si corrige y pasa, continúa. Si repite el mismo fallo 2 veces sin nueva evidencia, **descarta la rama rota**, vuelve al último candidato válido y pasa al siguiente objetivo o cierra en `Parcial`. |
| **El crítico detecta un hallazgo bloqueante** | Lanza un intento `fix` con la evidencia exacta del hallazgo; tras corregir, re-ejecuta verificación técnica y re-verifica el hallazgo (máx. **2 rondas de fix** por hallazgo). | Sin debate tripartito infinito: si tras 2 rondas el implementador refuta o el fallo persiste, marca el hallazgo como `disputed` para decisión humana final y no sigue quemando cuota en ese punto. |
| **El agente pide permiso, login, confianza de carpeta o pregunta de producto** | El protocolo estructurado detecta el evento de bloqueo (`PermissionRequest`, `request_permission`, `ui_prompt_start`). **Nunca** responde `"sí"` ni inventa decisiones de producto. Cancela el intento limpiamente (`Job::terminate` / RPC cancel) y registra la pregunta exacta en el informe. | Si existe otro criterio independiente que no depende de esa pregunta, continúa con él desde el último candidato válido. Si bloquea el objetivo completo, cierra en `Bloqueado` con el último candidato válido preservado. |
| **Cuota agotada o error de proveedor / API** | Conmuta únicamente a otro ejecutor/perfil ya autorizado en la concesión inicial (registrando el cambio en auditoría). Si no queda ninguno disponible, no cambia de cuenta ni usa APIs no aprobadas. | Si hay alternativa autorizada, continúa. Si todos se agotan, cierra ordenadamente en `Parcial` con el último candidato válido y detalla qué proveedor se agotó. |
| **Intento excede su tiempo máximo o cuelga sin progreso** | Al vencer `attempt_timeout`, solicita cancelación RPC; tras un periodo de gracia breve, mata el árbol de procesos (`Job::terminate`) y verifica que no queden procesos vivos. | Marca el intento como `timed_out`, conserva el último candidato válido y consume 1 reintento (o cambia de proveedor autorizado). |
| **Cierra la TUI o cae el daemon / se apaga el equipo** | Cerrar la TUI no afecta al daemon. Si cae el daemon o se suspende el equipo, al arrancar lee `workbench_attempts` en SQLite: reconcilia sesiones vivas por `external_session_id` o marca las irresolubles como `uncertain` **sin relanzarlas**. | Evita trabajo duplicado o escrituras concurrentes sobre el mismo worktree. Si el deadline ya venció, genera el informe de cierre; si sigue vigente y el estado es limpio, reanuda o deja diagnóstico exacto. |
| **Se vence `"toda la noche"` o `X iteraciones`** | Aplica **reserva de cierre** (p. ej. últimos 15–20 min): no inicia nuevas implementaciones si no da tiempo a verificar. Al vencer el plazo exacto, solicita cierre ordenado del intento activo, aplica gracia acotada y detiene el subárbol. | Nunca certifica un candidato que todavía puede cambiar. Cierra entregando el último candidato completamente acreditado. |
| **La rama base se movió externamente durante la noche** | Antes de cada nueva iteración (y en el informe final), compara `git rev-parse <base_branch>` contra el `base_sha` congelado al inicio. | No hace rebase ni merge automático sin permiso; marca `base_moved = true` en el informe final para que el usuario decida al revisar. |
| **Una idea abierta / "loca" resulta inviable o una mejora de rendimiento no acelera** | En acreditación previa (`specify`) o tras medir `bench_before` vs `bench_after`, Rust registra la evidencia concreta (bloqueo técnico real o ausencia de ganancia medible). | Cierra **solo esa pista** en estado `infeasible` o `no_gain` sin ensuciar la rama base y pasa automáticamente a las demás pistas (`F1`, `F3`, `P2`, etc.). |
| **El coordinador o un trabajador intenta salir del alcance** | Rust rechaza herramientas fuera de allowlist, rutas fuera de raíces, `push`/`merge` o ejecución local en `git-only`, y registra el rechazo en `action_audit_log`. | Si el coordinador falla dos respuestas JSON consecutivas (`MAX_WAKES = 2`), cierra en `Parcial` sin dejar procesos corriendo. |

---

## 9. Fase 4 — Revisión final del usuario: aceptar o rechazar (pista por pista)

Al despertar (o al completarse las `X` iteraciones), el usuario **no tiene que leer logs largos de chats entre modelos**. Recibe un **paquete de revisión final agrupado por pista** (en `<estado>/aether/encargos/<id>.md` y accesible desde el chat/TUI):

### 9.1 Qué muestra el paquete final

1. **Resumen global y por pista:** tabla con todas las pistas (`F1`, `F2`, `F3`, `variante-1..3` o `P1..Px`), su estado (`Listo para revisión`, `Parcial`, `Experimento sin mejora`, `Inviable`, `Bloqueado`), duración, iteraciones usadas y motivo de parada.
2. **Candidato final acreditado de cada pista:** repositorio, worktree/rama temporal, **SHA exacto**, diff resumido (`--stat` y enlace a `/diff <id>`) y aviso explícito si `base_branch` se movió mientras tanto.
3. **Matriz de resultados concretos (`C1..Cn` o mini-contrato por pista):** para cada criterio o idea, estado (`Cumplido`, `Parcial`, `Pendiente`, `Inviable`, `Bloqueado`) y enlace directo a la evidencia que lo prueba.
4. **Evidencia real separada por fuente:**
   - Checks técnicos ejecutados (receta, entorno/plataformas, resultado y artefactos).
   - **En rendimiento:** tabla comparativa `antes` (`base_branch`) vs `después` (SHA) con comando y entorno exactos.
   - **En visual / fidelidad:** capturas antes/después por iteración o variante, hallazgos bloqueantes corregidos, verificación de fidelidad contra tu idea original y hallazgos abiertos o `disputed` que requieren criterio humano.
   - Qué **no** pudo comprobarse (por ejemplo verificación visual pendiente o validación/benchmark remotos pendientes en `git-only`).
5. **Incidentes y descartes:** intentos fallidos o bloqueos ocurridos durante la noche (con su rama de diagnóstico separada) y consumo reportado frente a consumo no medible.

### 9.2 Decisiones finales del usuario (único punto de mutación sobre la rama base)

Cuando el encargo produjo varias pistas (p. ej. `F1`, `F2` y `F3`, o 3 variantes visuales), el usuario decide **de forma independiente por cada pista** (por ejemplo: *"Acepto F1 y F3, rechazo F2"*):

| Acción del usuario | Qué ocurre en repos estándar (local) | Qué ocurre en repos `git-only` / Cloud (p. ej. Aether) |
| --- | --- | --- |
| **Aceptar una o varias pistas** | El usuario confirma por escrito integrar los SHAs elegidos (`/merge`). Aether re-verifica que cada SHA coincida, que los árboles estén limpios y que `base_branch` no se haya movido; si se aceptan varias pistas (`F1` + `F3`), las integra **secuencialmente** y re-ejecuta la verificación del conjunto (si surge conflicto entre ambas, se detiene y delega resolución explícita con tu aprobación), luego registra auditoría y limpia worktrees temporales. | El usuario revisa la PR de la pista elegida (`aether-cloud/<batch>` -> `develop`, ya comprobada por Cloud). La promoción a `develop` sigue exigiendo **aprobación independiente en GitHub** ([`cloud/review.rs`](../src-tauri/src/aether/cloud/review.rs)) y confirmación escrita (`AUTORIZO PELIGRO`), manteniendo intacto el contrato actual. |
| **Aceptar un candidato intermedio o pedir una ronda extra** | El usuario inspecciona los candidatos guardados (`/diff`), elige un SHA anterior válido (p. ej. iteración 2 de una cadena visual de 3) o lanza una nueva ronda acotada sobre una pista concreta resolviendo manualmente la duda que quedó bloqueada. | Mismo flujo sobre el candidato elegido antes de promover. |
| **Rechazar una pista o todo el encargo** | El usuario descarta las pistas rechazadas (`/discard`): Aether elimina sus worktrees y ramas temporales, deja `base_branch` intacta byte a byte y conserva el informe final y la auditoría en SQLite. | Cierra la PR/borra la rama temporal `aether-cloud/<batch>` de las pistas rechazadas si se publicó, deja `develop` intacta y conserva el registro del encargo. |

---

## 10. Hoja de ruta pragmática (experimentos obligatorios antes de construir)

No se debe empezar implementando el orquestador completo ni UI nueva antes de resolver las incógnitas reales medidas en la auditoría.

### 10.1 Tres experimentos de validación previos (1–2 días cada uno, fuera del repo de Aether)

1. **Experimento 1 — Gentle Shell completo por RPC:** lanzar dos sesiones concurrentes de `gentle-shell --mode rpc` con `GENTLE_SHELL_INTERACTIVE_HOST=1` y perfiles distintos sobre un fixture; comprobar selección de perfil sin tocar `profiles.json`, visibilidad de subagentes vía `gentle-agents.activity/v1`, continuación, bloqueo y cancelación del subárbol. *(Descarta T3 de inmediato si `--mode rpc` cumple y T3 pierde fidelidad.)*
2. **Experimento 2 — Drivers estructurados no-PTY de Claude, Codex y AGY en Windows:** probar el mismo encargo + 1 continuación + 1 bloqueo + 1 caída simulada del controlador usando `claude stream-json`, `codex app-server`/`exec resume` y `agy acp`, verificando ID de sesión determinista, recuperación y comportamiento real de `agy` con el Credential Manager de Windows.
3. **Experimento 3 — Piloto Cloud + arnés visual por artefactos:** ejecutar de punta a punta el piloto actual de [`.github/workflows/aether-cloud.yml`](../.github/workflows/aether-cloud.yml) (hoy *prepared, not validated*) y probar en un fixture aparte un arnés visual determinista (Playwright o PTY→PNG) revisado por un crítico independiente sobre un defecto visual sembrado.

### 10.2 Fases mínimas de implementación (si los experimentos pasan)

| Fase | Entregable concreto | Criterio de salida verificable |
| --- | --- | --- |
| **M1. Control estructurado de los 4 ejecutores** | Adaptador unificado de trabajador sobre protocolos estructurados (`claude`, `codex`, `agy`, `gentle-shell --mode rpc`), detección de `--version` y persistencia de `workbench_tracks` y `workbench_attempts` antes del spawn. | 4/4 ejecutores pasan inicio, continuación, detección de bloqueo, cancelación de subárbol y reconciliación tras reinicio sin usar `vt100` scraping. |
| **M2. Daemon headless + consolidación de `workbench`** | Extraer coordinador a proceso headless sobre `observer::backend::Backend`; añadir selección de modelo/perfil y `gentle-shell` a `workbench`; cerrar fugas del coordinador (allowlist cerrada / JSON sin herramientas; excluir Codex CLI del rol coordinador). | Cerrar `aether-tui` no detiene el encargo; suite adversarial confirma 0 efectos locales no autorizados del coordinador. |
| **M3. Bucle completo y pistas independientes en proyecto estándar (primera entrega útil)** | Encadenamiento automático por pista (`encadenado` y `variantes`), acreditación previa + crítica de fidelidad contra el prompt original, verificación mecánica sobre SHA, máx. 2 fixes, último candidato válido por pista, informe matutino y aceptar/rechazar pista por pista (`/merge` / `/discard`). | Un encargo real con 1 objetivo o 3 pistas independientes entrega candidatos verificados y revisados sin intervención intermedia; aceptar `F1` y rechazar `F2` integra solo `F1` y deja limpia la base si se rechaza todo. |
| **M4. Ideación autónoma, benchmarks, `git-only` / Cloud y crítica visual por artefactos** | Etapa 0 de descubrimiento + filtro de propuestas; medición comparativa `antes` vs `después` para pistas de rendimiento (`no_gain` honesto); concesión de campaña acotada para Cloud (manteniendo `Promote` humano); arnés visual determinista (web/TUI) con estado `verificación visual pendiente` cuando no haya entorno. | Una propuesta de rendimiento sin ganancia real cierra como `Experimento sin mejora`; el piloto Cloud alimenta correcciones en ramas temporales sin tocar `develop`; un defecto visual sembrado es detectado, corregido y re-capturado. |
| **M5. Endurecimiento nocturno** | Reserva de cierre por deadline, manejo de cuotas agotadas con fallback autorizado, pruebas de corte/reinicio en puntos críticos y cola secuencial de múltiples proyectos. | Una ejecución acotada nocturna sobrevive fallos inyectados, respeta el deadline y entrega el último candidato válido de cada pista sin duplicar sesiones. |

---

## Referencias en el repositorio

- Mesa de trabajo existente: [docs/aether-workbench.md](aether-workbench.md), [workbench.rs](../src-tauri/src/aether/workbench.rs), [workbench/coordinator.rs](../src-tauri/src/aether/workbench/coordinator.rs), [workbench/tools.rs](../src-tauri/src/aether/workbench/tools.rs), [persistence/workbenches.rs](../src-tauri/src/persistence/workbenches.rs).
- Drivers nativos estructurados: [assistant_claude_native.rs](../src-tauri/src/assistant_claude_native.rs), [assistant_codex_native.rs](../src-tauri/src/assistant_codex_native.rs), [codex_usage.rs](../src-tauri/src/codex_usage.rs), [assistant_agy_native.rs](../src-tauri/src/assistant_agy_native.rs).
- Cloud, revisión y política `git-only`: [AGENTS.md](../AGENTS.md), [docs/cloud-integration.md](cloud-integration.md), [cloud/evidence.rs](../src-tauri/src/aether/cloud/evidence.rs), [cloud/review.rs](../src-tauri/src/aether/cloud/review.rs), [cloud_policy.rs](../src-tauri/src/aether/cloud_policy.rs).
- Host de terminales, observador y Gentle Shell: [terminal/host.rs](../src-tauri/src/terminal/host.rs), [terminal/gentle_extension/aether-profile.ts](../src-tauri/src/terminal/gentle_extension/aether-profile.ts), [observer/server.rs](../src-tauri/src/observer/server.rs).
