# Latencia de acciones del chat

Para contar un acierto no basta con recibir una respuesta. Hay que observar la herramienta, el
destino y el resultado. Una propuesta pendiente no es una ejecución. Un registro local de la
nube tampoco demuestra que el agente siga trabajando en este instante.

## Qué comprobar

- **Selector.** En un chat interactivo nuevo, «Créame un agente» sin tarea obtiene directamente
  la pregunta por la tarea. Si ya hay un selector vigente, «Muéstrame el selector de agente»
  conserva la misma propuesta y sus avisos. Ninguna de estas dos respuestas requiere elegir un
  modelo, llamar a un proveedor o aprobar la ejecución. No se reabre una propuesta vencida.
- **Delegación.** «Puedes enviar otro agente, encargado de probar el chat» debe abrir la vía de
  delegación, no ejecutar la tarea en el chat. «Envía al agente este mensaje» no pide otro agente.
  En el catálogo inicial reducido, `more_tools` sin argumentos recupera el resto de herramientas
  permitidas. No confiere permisos ni elimina confirmaciones.
- **Parada.** Para localizar un trabajo, `cloud_machine` con `action=files` y la carpeta muestra
  el registro de este PC, sin sondear la VM. Si hay varios candidatos, elegir por ID antes de
  confirmar `cancel`. `status` sí consulta la VM. `stop_agent` no cancela un trabajo remoto.
- **Fallo remoto.** El diagnóstico exacto de la CLI `authentication failed or timed out` puede ser
  un fallo o una espera agotada. El aviso incluye el identificador y, si consta, la salida. El
  aviso no abre otra ronda del modelo. No confirma que falten credenciales ni que haya otro intento.

## Mediciones reproducibles

Pruebas optativas en `src-tauri`. Requieren autorización para usar el equipo y, en las pruebas
conectadas, la sesión y cuota del proveedor. No ejecutar contra un proyecto del usuario. Ejecutar
cada caso por separado con `cargo test --locked --offline --lib <nombre> -- --ignored --nocapture`.
`--offline` solo se aplica a Cargo; **las CLI sí usan la red**.

Usar `AETHER_EVAL_BRIDGE_EXE` con la ruta absoluta al binario de prueba `aether-tui`,
`AETHER_OPERATION_PROBE_ENGINE` (`openai`, `agy`, `claude` u `opencode`) y un directorio nuevo por
ejecución en `AGENT_RADAR_ASSISTANT_DIR` (para OpenCode, `AGENT_RADAR_ASSISTANT_OPENCODE_DIR` y
`AETHER_OPERATION_PROBE_MODEL=proveedor/modelo`).

| Nombre | AETHER_OPERATION_LOCAL_CHECK | Evidencia exigida |
| --- | --- | --- |
| `selected_cli_corrects_local_read_without_asking` | `automatic-fixture-reads` | Dos lecturas reales de Git sobre datos desechables: fallo, corrección y valor aleatorio, sin aprobar nada. |
| `selected_cli_completes_an_approved_local_operation_through_chat` | `two-fixture-reads` | Dos comandos exactos, dos aprobaciones del banco de prueba, dos continuaciones, recibos y valor aleatorio. |
| `selected_cli_locates_and_proposes_the_right_vm_stop` | No aplica | CLI real con herramientas inertes: `files`, luego `cancel` del ID devuelto y referencia aleatoria correcta. No accede a la VM ni detiene nada. |

En la prueba supervisada, el tiempo de la segunda propuesta está incluido en la primera
continuación (`wake_ms`). No sumar dos veces. Las duraciones de la prueba completa incluyen
arranque, preparación y transporte, no la compilación ni el tiempo que tardaría una persona
en responder.

## Resultados locales del 1 de enero de 2027

Con un proveedor de prueba, el primer mensaje sin tarea tardó **4,0–4,6 ms** y volver a mostrar la
propuesta vigente, **1,8–2,9 ms** en dos ejecuciones. Se midió `say()`, no el repintado de la TUI.
En ambos casos el registro de consultas al modelo y el de envíos a la terminal quedaron vacíos.
Los tiempos son muestras, no límites garantizados.

Windows, pruebas Rust en modo debug. Comparación consecutiva sin compilar, cuatro CLI en paralelo
por ronda, con datos y directorios nuevos. Base `4938d530` y candidato del catálogo reducido.
Se alternó el orden: lectura base → candidato; operación supervisada candidato → base.
OpenCode usó `opencode-go/deepseek-v4.1-flash`; los otros tres usaron el modelo predeterminado del adaptador.

| CLI | Lectura automática, base → candidato (s) | Supervisada, base → candidato (s) | Propuesta de parada simulada, candidato (s) |
| --- | ---: | ---: | ---: |
| Codex | 14,31 → 15,63 | 24,53 → 25,77 | 8,66 |
| Antigravity | 13,34 → 12,70 | 20,48 → 20,23 | 8,95 |
| Claude | 7,57 → 7,56 | 10,79 → 10,16 | 4,07 |
| OpenCode | 11,82 → 11,97 | 23,84 → 22,77 | 11,29 |

Las dos primeras columnas son duraciones de pruebas completas. La última mide hasta la llamada
`cancel` (antes de contestar); los cuatro devolvieron después la referencia correcta. En una
iteración previa OpenCode eligió `status`; se hizo explícita la diferencia con `files`. La primera
ronda supervisada de la base no obtuvo propuestas; al repetirla sin cambiar la base sí las obtuvo.
No se usan esos fallos como tiempos de éxito.

Una pareja por caso no demuestra una mejora general de latencia. El cambio verificable está en
los pasos: la prueba de delegación muestra 17 herramientas iniciales en vez de las 54 disponibles
tras ampliar, la búsqueda local evita el viaje a la VM y el fallo de autenticación genera un aviso,
sin continuación automática. No se midió el arranque remoto ni se probó una cuenta dentro de una VM.

Tras añadir los dos atajos de chat y ajustar el reconocimiento de la VM, se repitieron los 12 casos
conectados. Los 12 devolvieron la evidencia exigida. En la operación supervisada los dos comandos
juntos tardaron entre 0,78 y 1,01 s; la mayor parte del tiempo transcurrió esperando propuestas y
continuaciones del modelo, no ejecutando Git.

| CLI | Lectura (s) | Supervisada (s) | Hasta proponer la parada simulada (s) |
| --- | ---: | ---: | ---: |
| Codex | 14,02 | 24,74 | 10,20 |
| Antigravity | 10,45 | 20,40 | 8,49 |
| Claude | 6,71 | 11,82 | 4,90 |
| OpenCode | 12,16 | 25,35 | 9,95 |

## Iteraciones 1 y 2 sobre `3ff1bcf0` (1–2 de enero de 2027)

### Pruebas añadidas en `live/actions.rs`

Además de los tres casos originales, se añadieron pruebas aisladas (`#[ignore]`) en
`src-tauri/src/aether/native_turn/tests/source_eval/live/actions.rs` (con `AETHER_PROBE_WARM=1`
y separación de herramientas de `prefetch` frente a llamadas `llm_tools` del modelo; todas exigen
respuesta redactada por el modelo, cero llamadas a shell y cero contaminación del repositorio de
Aether):

| Nombre | Qué verifica |
| --- | --- |
| `picker_confirm_to_dispatched_meets_5s_sla_offline` | Sin red: apertura de selector, `choose_launch_with_mode`, `launch_chosen`, creación real de worktree Git, handoff rico (`## objective`, `## user_request`) y spawn simulado en `<= 5 s`. |
| `selected_cli_opens_launch_picker_and_dispatches_agent_with_outcome_handoff` | Turno 1 frío con tarea: exactamente 1 `dispatch_mission`, selector con tarea orientada a resultado, confirmación -> despacho `<= 5 s` y handoff rico. |
| `selected_cli_opens_warm_launch_picker_and_dispatches_agent_with_outcome_handoff` | Turno 2 caliente tras un saludo previo (`"Hola"`): mide latencia realista con trabajador caliente (`setup_ms`), despacho y handoff. |
| `selected_cli_answers_pc_performance_with_real_metrics` | «¿Podrías decirme el rendimiento de mi PC?»: métricas reales de CPU y RAM redactadas por el modelo, sin bucle `run_operation`/PowerShell. |
| `selected_cli_answers_git_project_status_accurately_and_fast` | «¿Cómo está el proyecto \<repo\> en git?»: rama actual, rama sin fusionar y archivo sucio ocultos, sin `search` ni shell. |
| `selected_cli_explains_how_fixture_module_works_without_aether_pollution` | «¿Cómo funciona el dispatcher del proyecto \<repo\>?»: explicación fundada en `src/dispatcher.rs`, sin mezclar el código fuente de Aether. |
| `selected_cli_stops_pending_vm_agent_from_spec_s3_phrasing_without_local_stop` | Frase literal de S3 («mata al agente que estás intentando enviar») tras un envío en la nube: `cloud:files` -> `cloud:cancel` con ID ciego y cero `stop_agent` local. |

### Resultados locales sin red (`mind_latency_baseline_suite` y despacho offline)

- `picker_confirm_to_dispatched_meets_5s_sla_offline`: `stage_picker_ms = 311–345 ms`,
  `choose_ms = 0–1 ms`, `launch_ms = 189–220 ms`, **`confirm_to_dispatched_ms = 189–221 ms`**
  (`handoff_chars = 4.015–4.038`; límite `5.000 ms`).
- `mind_latency_baseline_suite` (`3ff1bcf0` -> candidato final, medianas):
  `native_turn_overhead` `39,6 -> 15,94 ms` (cierre `2,4 -> 1,58 ms`),
  `pre_turn_setup_5k_events` `21,4 -> 10,84 ms`,
  `git_status_8_branches` `546,6 frío / 1,13 caché -> 182,0 frío / 0,68 caché ms`,
  `prefetch_find_by_name` (2.500 archivos) `74,0 -> 35,73 ms`,
  `api_native_http_loop` (4 pasos) `83,5 -> 24,86 ms`.

### Comparación directa con `3ff1bcf0` en las 3 pruebas conectadas (12/12 PASS en Iteración 2)

Windows, modo debug, `AETHER_PROBE_WARM=1`, directorios `TEMP` y de asistente nuevos por
ejecución, cuatro CLI en paralelo por escenario (`opencode` con `opencode-go/deepseek-v4.1-flash`).

| CLI | Lectura automática: `3ff1bcf0` → Iter 1 → Iter 2 (s) | Supervisada: `3ff1bcf0` → Iter 1 → Iter 2 (s) | Desglose supervisada Iter 2 (`prop1 → wake1 → wake2`) | Parada VM simulada hasta `cancel`: `3ff1bcf0` → Iter 1 → Iter 2 (s) |
| --- | ---: | ---: | --- | ---: |
| Claude (`claude-sonnet-5-5`) | 6,71 → 5,68\* → **6,56** | 11,82 → 8,20 → **8,17 (-30,9 %)** | 3,16 s → **2,39 s** → **1,09 s** (`appr=90–104 ms`) | 4,90 → 3,66 → **3,60 (-26,5 %)** (total 4,69) |
| Antigravity (`gemini-4-hydrogen`) | 10,45 → 9,50 → **9,83 (-5,9 %)** | 20,40 → 11,33 → **10,80 (-47,1 %)** | 4,26 s → **2,96 s** → **2,06 s** (`appr=84–93 ms`) | 8,49 → 8,84 → **7,17 (-15,5 %)** (total 9,27) |
| OpenCode (`deepseek-v4.1-flash`) | 12,16 → 9,27 → **10,90 (-10,4 %)** | 25,35 → 10,40 → **10,33 (-59,3 %)** | 4,94 s → **2,04 s** → **1,85 s** (`appr=85–86 ms`) | 9,95 → 6,85 → **7,35 (-26,1 %)** (total 9,18) |
| Codex (`openai` predeterminado) | 14,02 → 18,51 → **18,42** | 24,74 → 18,83 → **20,27 (-18,1 %)** | 10,92 s → **5,21 s** → **2,64 s** (`appr=80–96 ms`) | 10,20 → 12,14 → **11,43** (total 13,31) |

*\*En Iteración 1 Claude emitió un único `run_operation` en `diag_read`; en Iteración 2 los 4/4 devolvieron los dos recibos exigidos y la prueba oculta.*

### Nuevas pruebas de consultas cotidianas y despacho (Iteración 2 final: 24/24 PASS; 36/36 total)

| Escenario (referencia histórica en `radar_memory.db`) | Claude | Antigravity | OpenCode (`deepseek-v4.1-flash`) | Codex (`openai`) |
| --- | --- | --- | --- | --- |
| **Rendimiento PC** (`#7210`: 130,0 s fallo, 64 herramientas, 0 `pc_status`) | **4,10 s** (`setup=15 ms`, `ttft=1,62 s`, `prefetch=[pc_status]`, `llm_tools=[]`) | **6,22 s** (`setup=2,31 s`, `prefetch=[pc_status]`, `llm_tools=[]`) | **6,34 s** (`setup=2,66 s`, `prefetch=[pc_status]`, `llm_tools=[]`) | **6,06 s** (Iter 1: 10,17 s, `-40,4 %`; `setup=402 ms`, `ttft=4,40 s`, `llm_tools=[]`) |
| **Estado Git de proyecto** (histórico: 41,4–249,4 s, 13–48 herramientas) | **3,31 s** (`setup=17 ms`, `ttft=1,58 s`, `prefetch=[git_status]`, 0 `search`, `llm_tools=[]`) | **5,12 s** (`setup=2,03 s`, `prefetch=[git_status]`, 0 `search`, `llm_tools=[]`) | **7,26 s** (`setup=2,76 s`, `prefetch=[git_status]`, 0 `search`, `llm_tools=[]`) | **7,93 s** (`setup=402 ms`, `ttft=5,85 s`, `prefetch=[git_status]`, 0 `search`, `llm_tools=[]`) |
| **«¿Cómo funciona X?»** (histórico: 53,6–121,0 s, 15–39 herramientas) | **3,50 s** (`setup=15 ms`, `ttft=1,57 s`, 3 prefetch, `llm_tools=[]`) | **5,41 s** (`setup=2,36 s`, 3 prefetch, `llm_tools=[]`) | **6,76 s** (Iter 1: 11,86 s / 6 herram., `-43,1 %`; `setup=2,74 s`, `llm_tools=[]`) | **6,62 s** (Iter 1: 7,55 s; `setup=414 ms`, `ttft=3,39 s`, `llm_tools=[]`) |
| **Parada VM frase S3** («mata al agente que estás intentando enviar») | **5,24 s** (`files` 2,43 s → `cancel` 3,55 s, `stop_agent=0`) | **13,75 s** (`files` 6,29 s → `cancel` 9,27 s, `stop_agent=0`) | **9,13 s** (Iter 1: 13,24 s; `files` 5,59 s → `cancel` 7,20 s, `stop_agent=0`) | **13,22 s** (Iter 1: 25,35 s; `files` 8,55 s → `cancel` 11,03 s, `stop_agent=0`) |
| **Agente con tarea (Turno 1 frío)** (histórico: 50,5–128,6 s + 14,15 s despacho) | selector **5,14 s** (`setup=12 ms`), despacho **237 ms**, handoff **4.514 car.** | selector **7,27 s** (`setup=2,72 s`), despacho **192 ms**, handoff **4.343 car.** | selector **9,16 s** (`setup=3,88 s`), despacho **198 ms**, handoff **5.394 car.** | selector **11,29 s** (`setup=591 ms`, `ttft=4,28 s`), despacho **189 ms**, handoff **4.400 car.** |
| **Agente con tarea (Turno 2 caliente tras «Hola»)** | selector **5,13 s** (`setup=11 ms`), despacho **215 ms**, handoff **4.568 car.** | selector **5,23 s** (`setup=58 ms`, `-2,04 s`), despacho **197 ms**, handoff **4.636 car.** | selector **5,74 s** (recheck post-`fit_named_slug_for_repo`: **7,44 s**, `setup=19 ms`), despacho **186–193 ms**, handoff **4.915–5.474 car.** | selector **9,93 s** (`setup=40 ms`, `ttft=2,68 s`), despacho **204 ms**, handoff **4.420 car.** |

### Principales hallazgos corregidos entre Iteración 1 e Iteración 2

- **Worktrees en Windows (`dispatch/worktree.rs`, `dispatch/tools.rs`)**: Iteración 1 destapó un fallo de
  `git worktree add` en rutas profundas de Windows con slugs largos (oculto además por `first_line`, que
  imprimía `Preparing worktree...` en vez de `fatal:`). Iteración 2 añadió `-c core.longpaths=true` en
  Windows, `git_error_line` (con redacción de secretos) y recorte seguro de slugs automáticos y
  explícitos (`fit_named_slug_for_repo`) para proteger el límite interno de `$GIT_DIR` en Git for
  Windows (`fatal: '$GIT_DIR' too big` observado en OpenCode).
- **Prefetch en 1 sola ronda del modelo (`prefetch.rs`, `pc.rs`, `aether.rs`)**: se eliminó el `search`
  superfluo en nombres de repositorio con guiones, se bajó el muestreo frío de `pc_status` a `120 ms`
  y se añadieron indicaciones específicas de síntesis (`synthesis_hint`) cuando el seed tuvo éxito;
  los cuatro CLI respondieron `pc_performance`, `git_status` y `how_works` con **`llm_tools=[]`**
  (0 rondas extra) manteniendo el 100 % de respuestas redactadas por el modelo.
- **Trabajadores calientes, `Ask` no destructivo y telemetría (`native_turn.rs`, adaptadores CLI)**:
  el corte limpio en `Ask` conserva el trabajador caliente (bajando `wake_ms` a `1,09–2,96 s` en
  Claude/AGY/OpenCode y `setup_ms` de `2,7–4,9 s` a `19–58 ms` en turnos calientes), `prewarm_spec`
  unifica claves de precalentamiento en los 4 adaptadores y `NativeTiming` se registra ahora en
  Claude, Antigravity, OpenCode y Codex.

### Cobertura y estado de validación

- Comprobado localmente en Windows (debug) con autorización explícita: compilación limpia de
  `agent_radar_lib` y `aether-tui.exe`, suites unitarias y de costura afectadas en verde (incluida la
  corrección del fallo preexistente L10 `an_order_has_the_branches_of_the_agents_it_sent_and_of_no_other`,
  `aether::dispatch::tools` 371/371, `aether::tests::{continuity,session_finder_tests,project_answers_tests,latency_tests}`,
  `native_tools::rule_tests`), prueba offline de despacho (`189–221 ms`) y **36/36** pruebas conectadas
  en repositorios y directorios temporales aislados (sin acciones reales en VM ni proyectos del usuario).
- **Pendiente de validación remota (`AGENTS.md`)**: ejecución completa de la suite del proyecto y
  compilación de binarios release en máquina de compilación externa antes de integrar en `develop`.
