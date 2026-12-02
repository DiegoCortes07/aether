# Auditoría de mejoras de Aether

> **Documento histórico:** Auditoría puntual del 2026-11-19 previa a la eliminación de la interfaz de escritorio (`ui/`) y a la migración completa a `aether-tui`.

Fecha: 2026-11-19 · Rama: `aether/aether-auditoria-mejoras-6b4d6e` · Alcance: todo el repo, **solo lectura** (no se modificó código ni se hicieron commits; este documento es el único archivo añadido).

## 1. Cómo se hizo y qué valor tiene cada afirmación

Cinco subagentes de exploración (solo lectura) trabajaron en paralelo, cada uno con un área acotada. Yo consolidé y re-verifiqué por mi cuenta los hallazgos más llamativos.

| Área | Prefijo | Hallazgos |
|---|---|---|
| Backend Rust (collector, watchers, persistencia, verify, notify) | BE | 12 |
| TUI y terminal (ConPTY) | TUI | 12 |
| Herramientas y política del agente (`aether/`, `assistant*`) | POL | 12 |
| Tests y deuda técnica | TD | 12 |
| Ergonomía de la app (UI, tray, README, tooling) | UX | 12 |

**Convención de confianza** (columna «Conf.» y etiquetas en cada ficha):

- **V** = verificado por mí releyendo el código citado tras el informe del subagente.
- **S** = leído por el subagente con archivo:línea, no re-verificado por mí.
- En cada ficha, **Observado** es lo que el código hace literalmente; **Inferido** es una conclusión o suposición sobre el comportamiento en ejecución. Ninguna inferencia se midió: **no se compiló ni se ejecutó nada** (ni `cargo test`, ni `npm test`, ni perfiles de CPU/IO). Las cifras de coste (MiB/s, procesos/min) son estimaciones a partir de la estructura del bucle.

**Límites del alcance.** No se leyó en profundidad: `aether/conversation.rs`, `context.rs`, `world.rs`, `snapshot.rs`, `coverage.rs`, `first_task*.rs`, `project_card.rs` (internos), `assistant/actions/launch.rs`, `bin/aether-observer.rs`, submódulos `observer/` y `root`, `engram/`, `offline/` y `verify/scheduler.rs` (solo hojeados). La ausencia de hallazgos ahí no significa ausencia de problemas.

**Hallazgos descartados por revisión mía:** BE-3 (`notify.rs`) se rebaja a «posible diseño intencional»: el docstring de `offer` (`notify.rs:147-148`) dice explícitamente que un aviso ya mostrado/descartado y no resuelto no se vuelve a ofrecer. Queda en P2 como decisión de producto, no como bug.

## 2. Resumen ejecutivo

La base es sólida: los guardas del collector (loopback, sin `Origin`, `Host` exacto, 1 MiB), la tabla cerrada de herramientas del modelo, la frase `AUTHORIZO PELIGRO` para operaciones peligrosas y la CSP/capabilities mínimas están bien resueltos, y casi todos los módulos tienen su módulo de tests. Las mejoras se concentran en cinco temas:

1. **Un bug funcional probable y barato** (UX-1): cuatro comandos Tauri que la UI invoca no están registrados.
2. **Coste de fondo innecesario**: tres watchers (agy, Pi, Codex) y el de OpenCode releen o relanzan procesos en bucle sin caché (BE-1, BE-2, BE-9, BE-12).
3. **Red de seguridad de tests incompleta**: 4 de 5 suites JS no se ejecutan en `npm test`/CI, y una test depende de un efecto lateral de `cargo test` (TD-1, TD-2).
4. **Endurecimiento de la política del agente**: un vector real vía configuración de git (POL-1), un escape de inyección trivial de corregir (POL-3) y una vía indirecta para aprobar permisos (POL-4).
5. **Deriva de documentación y copy** (README, «Radar» vs «Aether»), de bajo riesgo y alto retorno de confianza.

## 3. Quick wins propuestos (triviales; no aplicados)

Dejados como propuesta, no aplicados por ser una auditoría.

| # | Cambio | Dónde | Conf. |
|---|---|---|---|
| Q1 | Añadir `hide_agent`, `unhide_agent`, `delete_agent`, `list_hidden_agents` a `generate_handler!` | `src-tauri/src/lib.rs:1084` (definiciones en `:427-449`) | V |
| Q2 | `const SCRATCH = path.join(os.tmpdir(), 'aether-profile-ext-')` en lugar de `C:/Users/<usuario>/Aether-test-temp` | `scripts/aether-profile-extension.test.cjs:4` | V |
| Q3 | Ampliar el script de test: `node --test ui/*.test.cjs scripts/*.test.cjs scripts/*.test.mjs` (hacer Q2 antes) | `package.json:11` | V |
| Q4 | Normalizar mayúsculas/espacios en el cierre de etiqueta: hoy solo neutraliza `</tag` exacto en minúsculas | `src-tauri/src/aether.rs:392` | V |
| Q5 | Borrar los 12 `#[allow(dead_code)] // No production caller until the wiring in lib.rs` ya obsoletos (`lib.rs:536,848` los usan) y reexportar `DEFAULT_TIMEOUT` desde `exec.rs` | `verify/runtime.rs:23-197`, `verify/exec.rs:29` | V (parcial) |
| Q6 | README: «Máximo 6 pasos» → 10 (`MAX_STEPS`); ruta de persistencia `agent-radar` ↔ identificador real | `README.md:39,83`; `aether.rs:45`; `tauri.conf.json:5` | V |
| Q7 | Sustituir «Radar» por «Aether» en cadenas de UI | `ui/index.html:23`, `ui/app.js:1102,1594,3489,3557,3794,3945`, `ui/diff-view.js:21-22`, `ui/aether-settings.js:16-17` | S |
| Q8 | `run_raw(...)?` → `match` que convierta el error en nota de chat (hoy un error de terminal cierra la TUI) | `src-tauri/src/tui.rs:2260` | S |
| Q9 | Recalcular `help_bounds` en el brazo de resize con la ayuda abierta | `tui.rs:2215-2218` | S |
| Q10 | Reparar fila rota `/plan` y sección «Today it does only this» obsoleta | `docs/aether-tui-commands.md`, `docs/aether-tui.md:1396-1398` | S |

## 4. Mejoras priorizadas

Escalas: **Impacto** alto/medio/bajo · **Esfuerzo** S (<½ día) / M (1-3 días) / L (>3 días) · **Riesgo** del cambio.

### P0 — Hacer primero (alto retorno, bajo esfuerzo y riesgo)

#### UX-1 · «Ocultar / Borrar / Ocultos (n)» invocan comandos no registrados — Conf. V
- **Observado:** `lib.rs:427-449` define los cuatro `#[tauri::command]`; en todo `lib.rs` no aparecen en `generate_handler!` (`:1084-1155`). La UI los invoca en `ui/app.js:1084,1100,1122,1135` y traga el error (`:1086` `catch { list = [] }`, `:1092` `console.error`).
- **Inferido:** en ejecución `invoke` falla con «command not found» y el usuario no ve nada (la tarjeta no cambia). No lo ejecuté.
- **Impacto** alto · **Esfuerzo** S · **Riesgo** bajo.
- **Propuesta:** Q1 + mostrar el fallo en la UI en vez de `console.error`; añadir un test que compare los `invoke('…')` del frontend con la lista del handler.

#### TD-1 + TD-5 · Solo se ejecuta 1 de 5 grupos de tests JS; uno tiene una ruta de tu máquina — Conf. V
- **Observado:** `package.json:11` es `node --test ui/*.test.cjs`; CI (`.github/workflows/ci.yml`) ejecuta `npm ci`, `cargo test`, `npm test` y nada más. Quedan fuera `scripts/aether-observer.test.cjs`, `aether-profile-extension.test.cjs`, `claude-statusline.test.mjs`, `smoke-app.test.mjs`. El segundo usa `C:/Users/<usuario>/Aether-test-temp` (`:4`).
- **Inferido:** esos archivos pueden estar rotos hoy sin que nada avise; al activarlos, el que fija una ruta de usuario local fallará en cualquier otra máquina.
- **Impacto** alto · **Esfuerzo** S · **Riesgo** bajo (puede destapar fallos latentes: es el propósito).
- **Propuesta:** Q2 → Q3, y un paso de CI para `test:smoke` o documentar por qué queda manual.

#### BE-1 · `agy_watcher` relee y parsea ajustes e historial cada 500 ms, siempre — Conf. V (call sites) / S (costes)
- **Observado:** `agy_watcher.rs:397-404` hace `scan(); follow_once(); sleep(500ms)`; `scan`/`follow_once` llaman `read_agy_defaults` (`:219`, `:284`; también `:175`), que lee `settings.json` y hasta 512 KiB de `history.jsonl` y parsea cada línea (`:68-135`). No hay caché.
- **Inferido:** ~1 MiB/s de lectura y miles de parseos JSON por minuto, incluso sin Antigravity activo; coste de batería/CPU sin información nueva.
- **Impacto** alto · **Esfuerzo** S · **Riesgo** bajo.
- **Propuesta:** cachear `(default_model, workspaces)` con clave `(mtime, len)` de ambos archivos, calcular una vez por `scan()` y pasarlo a `follow_once`.

#### POL-3 · El neutralizador de etiquetas de prompt es sensible a mayúsculas/espacios — Conf. V
- **Observado:** `aether.rs:392` solo reemplaza `</{tag}` literal en minúsculas; se usa para `world`, `history` y `tool_results` (`:395-407`).
- **Inferido:** salida de herramientas o transcripts no confiables con `</Tool_Results>` o `</tool_results >` pueden cerrar el bloque de datos antes de tiempo y colocar texto en posición de instrucción.
- **Impacto** medio · **Esfuerzo** S · **Riesgo** bajo.
- **Propuesta:** Q4 (comparación sin distinguir mayúsculas y tolerando `\s*>`), o escapar `<`/`>` en los campos no confiables; test con las variantes.

#### BE-7 + TUI-4 · `lock().unwrap()` en rutas vivas: un pánico mata el listener o el host de terminales — Conf. S
- **Observado:** `persistence.rs:397,399,435,450,458`, `adapters/claude.rs:96,110` y ~40 sitios en `terminal/host.rs` (p. ej. `:265-266`, `:398-436`, `:657-690`) y `terminal/client.rs:113-135,246-334` hacen `lock().unwrap()`. En el repo ya existe el patrón tolerante `unwrap_or_else(PoisonError::into_inner)` (`observer/capture.rs:181`, `lib.rs:1032`). Nada supervisa la muerte del hilo del collector.
- **Inferido:** un pánico con un mutex tomado lo envenena y cada acceso posterior entra en pánico: el puerto del collector se cierra con la ventana aparentemente viva, o el host ConPTY muere dejando sesiones huérfanas.
- **Impacto** medio-alto · **Esfuerzo** S/M · **Riesgo** bajo.
- **Propuesta:** helper `lock()` tolerante compartido y uso en las rutas vivas; exponer «collector caído» en `observer/status_view`.

#### UX-6 / UX-7 · Deriva de README y cadenas «Radar» — Conf. V (UX-6) / S (UX-7)
- **Observado:** `README.md:39` dice 6 pasos, `MAX_STEPS = 10` (`aether.rs:45`); `README.md:83` cita `%LOCALAPPDATA%\agent-radar` mientras `tauri.conf.json:5` usa `dev.diegocortes.agentradar` y `lib.rs:813` usa `app_data_dir()`. La UI aún dice «Radar» en varios textos; `ARCHITECTURE.md` omite el origen Pi/`gentle-shell` en el modelo de eventos.
- **Inferido:** la ruta real del README es distinta (no ejecutado).
- **Impacto** medio · **Esfuerzo** S · **Riesgo** bajo.
- **Propuesta:** Q6, Q7, Q10 y refrescar el bloque del modelo de eventos de `ARCHITECTURE.md`.

#### TUI-2 · Un error en el modo `O` (terminal a pantalla completa) cierra toda la TUI — Conf. S
- **Observado:** `tui.rs:2260` usa `?` sobre `run_raw`, que devuelve `io::Result<String>`; el resto de fallos del bucle se muestran como nota de chat.
- **Inferido:** un error transitorio termina la sesión con `aether-tui: <io error>`.
- **Impacto** medio · **Esfuerzo** S · **Riesgo** bajo. **Propuesta:** Q8.

### P1 — Siguiente ciclo (impacto alto o medio-alto, esfuerzo M o riesgo moderado)

| ID | Hallazgo | Observado (evidencia) | Inferido | Imp. | Esf. | Riesgo | Propuesta | Conf. |
|---|---|---|---|---|---|---|---|---|
| POL-1 | Config de git del repo puede ejecutar un programa | `workspace.rs:80-86` fija solo `core.hooksPath`, `core.fsmonitor`, `core.sshCommand`; no `credential.helper`, `core.askPass`, `url.*.insteadOf`; sin `env_clear` (contraste `project_state/adapter.rs:207`). Usado por `git_tools.rs:82`, `publish.rs:78,202`, `workspace.rs:397` | Un repo con `.git/config` controlado por un atacante/agente podría ejecutar su helper cuando haya `fetch`/`push`/`ls-remote` con credenciales. Precondición: raíz aprobada con config hostil + operación que pida credenciales. No probado | Alto | S | Medio | `-c credential.helper= -c core.askPass=` en inspecciones; `GIT_CONFIG_NOSYSTEM`/`GIT_CONFIG_GLOBAL` aislados; en push, leer el helper global del usuario explícitamente | S |
| POL-4 | `message_agent` propuesto por el modelo puede contestar un permiso | `assistant/actions.rs:676-687` escribe texto + Enter; `term_key` (typed-only) exige que el agente esté esperando (`:455-470`); `execute_confirmed` no revisa `waiting` | El modelo tiene una vía indirecta de aprobar («y», «1») tras un «sí» del usuario; la tarjeta muestra el texto exacto | Medio | S | Bajo | Rechazar `Plan::Write` si el dueño está `waiting`, o exigir la frase si el texto «parece aprobación» | S |
| POL-7 | `dispatch_mission` salta la confirmación con ambos interruptores de autonomía | `dispatch/tools.rs:190-196`; `aether.rs:1260`; `RULES` (`:245,250-251`) prometen que Radar pregunta | Con `auto_spawn && auto_message` el modelo crea rama+worktree, lanza agente y escribe hasta 800 caracteres sin clic (máx. 3 activos): permiso mayor que el nombre del ajuste | Medio | S-M | Medio (decisión de producto) | Condicionar a `auto_spawn` solo y marcar en la tarjeta/auditoría que se ejecutó sin preguntar | S |
| POL-2 | Lecturas fuera de raíces solo filtradas por heurística de nombre | `assistant/lookups/local.rs:9-21,30-40,62-70,138-150`; diseño documentado en `aether-superagent-plan.md:180-183` | Un secreto en `config.yaml`/`notes.txt`/volcado es legible y llega al proveedor si datos no confiables dirigen al modelo a esa ruta | Alto | M | Medio | Ámbito de lectura por turno (solo raíces por defecto) + tarjeta de confirmación la primera vez fuera de raíces | S |
| BE-5 | SQLite compartido en modo rollback-journal con ≥2 procesos escritores | Único `PRAGMA` en `persistence.rs:385` (`secure_delete`, `busy_timeout=2000`); ningún `journal_mode` en el árbol (grep V); escritura fallida se cuenta y descarta (`:449-453`) | Bajo carga, el timeout de 2 s se agota y se pierde un registro de sesión | Medio | S | Medio (archivos `-wal/-shm`, otra semántica ante cortes) | `journal_mode=WAL; synchronous=NORMAL` y prueba con dos procesos | V (ausencia) / S |
| BE-2 | OpenCode: `cmd.exe` + Node cada 2 s, hasta 9 veces por pasada | `opencode_watcher.rs:137-175` | ~30 spawns/min en reposo y hasta ~270/min con 8 sesiones | Alto | M | Medio | Backoff tras fallo, menos fetches de `/context` por tick; a largo plazo hijo persistente (`PersistentChild` ya existe) | S |
| BE-4 / BE-8 | Locks retenidos al entregar al sink y collector estrictamente serial | `tailer.rs:135,168-179` entrega bajo el lock de `Tailer`; `collector.rs:145-165,242-243` atiende un request a la vez y llama `tailer.watch` con el mismo mutex | Un POST de hook de Claude puede esperar a un lote de parseo+SQLite; añade latencia al bucle del propio agente | Medio | M | Medio | Recolectar bajo lock, soltar y entregar; canal acotado con un consumidor y responder antes de entregar | S |
| TD-2 | `npm test` depende de un efecto lateral de `cargo test` | `ui/native-activity.test.cjs:32` lee `.tmp/native-activity/events.json` (24 eventos) escrito por `src-tauri/tests/native_activity.rs:57`; CI lo admite en un comentario | En un clon limpio `npm test` solo falla con ENOENT | Alto | S-M | Bajo | Fixture sintético comprometido o `skip` con motivo si falta el artefacto; que el test Rust escriba en `target/` | S |
| TD-7 | Aserciones de reloj real y `sleep` largos | `aether/tests.rs:1730` (`elapsed < 3s` contra runner de 4 s) y `:1746` (2,3 s); `direct/tests.rs:269`; `dispatch/tools_tests.rs:144,1205-1225`; `observer/exe_copy/tests.rs:188` (30 s) | Candidatos a intermitencia en CI cargado (no medido) | Medio-alto | M | Medio | Reloj inyectado o señal de finalización; un único `wait_until(timeout)` | S |
| TD-9 | CI sin `fmt` ni `clippy` | `ci.yml` termina en `cargo test` + `npm test`; no existen `rustfmt.toml`/`clippy.toml`/`deny.toml` | Deriva de estilo/lint sin control | Medio | S | Medio (`fmt` genera diff enorme) | Empezar por `clippy -D warnings`; `rustfmt` en un commit aparte | S |
| UX-3 | Sin entrada a Ajustes en la vista Hilo | Único engranaje en `ui/aether.js:937`; topbar `ui/index.html:11-27` sin ajustes | Quien vive en Hilo no descubre residencia, límites de notificación, clave DeepSeek | Medio-alto | S | Bajo | Botón «Ajustes» en la topbar que abra el cajón | S |
| UX-4 | Popovers `role="dialog"` sin Escape ni gestión de foco | `ui/index.html:50-54`; Escape solo en `diff-view.js:161`, `aether.js:494-497`, inputs de tarjeta | Usuario de teclado atrapado en Uso/Terminales | Medio | S | Bajo | `keydown` Escape global, foco al abrir y al cerrar, `aria-modal` | S |
| UX-11 | No se recuerda tamaño/posición de ventana | `tauri.conf.json:16-22` fija 1180×760; sin `tauri-plugin-window-state`; además el setup bloquea en el observer hasta ~10 s (`lib.rs:794-797`) | Cada arranque reabre pequeño; ventana tardía | Medio | S | Bajo | Plugin de estado de ventana; mostrar la ventana antes de lanzar la captura | S |
| UX-2 | Historial de ejecuciones anteriores inaccesible | `ui/app.js:644,749` limita a 40 familias; no hay comando que liste sesiones persistidas (`lib.rs:1084-1155`); backfill solo Claude (`app.js:3657-3661`) | Sesiones de ayer de Codex/OpenCode/agy/Pi existen en SQLite pero no se pueden abrir; las >40 desaparecen sin aviso | Alto | L | Medio | `sessions_list`/`session_detail` + vista «Historial» con búsqueda; mensaje «+N anteriores» | S |
| UX-5 | Claude Code requiere editar JSON a mano y no hay diagnóstico | `README.md:148-160`; ningún comando escribe configs de agentes | Primer arranque vacío sin explicar si faltan hooks o no hay agentes | Medio | M | Medio | Panel «Conectar Claude Code» con detección y copia/merge con backup | S |
| TUI-1 | Portapapeles y codificación PNG en el hilo de la UI | `tui/clipboard.rs:177-186` (10 reintentos × 15 ms), `:87-93`; `tui.rs:1596-1650` | Congelaciones de hasta ~150 ms o más al pegar una captura grande (no medido) | Alto | M | Bajo | Mover a un hilo corto y devolver por mensaje, como ya hace `/copy` | S |
| TUI-8 | Ventana `n`/`r` abierta pero invisible e inalcanzable | `tui.rs:1929-1936` vs render `:1786-1789` | Modal fantasma cuando hay un pane acoplado; solo se sale con Ctrl+] sin pista | Medio | S | Bajo | Cerrar `board.manage` al abrir un pane (o dibujarlo encima) | S |
| TUI-6 | Ancho medido en `chars()` en la mitad de la UI | `commands.rs:308-313`, `provider.rs:288-294`, `chat.rs:984-990` vs `quota.rs:608-626` (celdas reales) | Texto CJK/emoji se recorta tarde, empuja la pista fuera del margen y desplaza el hit-testing 1 celda | Medio | S | Bajo | Promover `quota::cells/clip` a `tui/text.rs` y usarlo en las cuatro rutas | S |

### P2 — Planificar / deuda de mantenimiento

| ID | Hallazgo (evidencia) | Inferido | Imp. | Esf. | Riesgo | Propuesta |
|---|---|---|---|---|---|---|
| TUI-3 | `run_loop_hosted` ≈660 líneas con 8 locales mutables (`tui.rs:1751-2408`) | Difícil de probar por unidades; guardas con orden crítico | Alto (largo plazo) | L | Medio | Struct `Loop` + `enum Mode` resuelto una vez por iteración |
| POL-9 | Cinco proveedores, cinco copias de scrub de entorno/errores/parsers (`assistant_claude.rs:22-38`, `assistant_codex.rs:29-31`, `assistant_agy.rs:155-160`, `assistant_opencode.rs:16-42`, `assistant_deepseek.rs:133-143`) | Cada motor nuevo reabre la auditoría de seguridad | Medio | M-L | Bajo | Helper común `provider::Cli` |
| BE-10 | Cuatro implementaciones de cursor JSONL (`linefeed.rs`, `agy_watcher.rs:20-56`, `opencode_transcript.rs:13-23`, `pi_transcript.rs:23`) | Un arreglo se queda en una sola copia | Bajo-medio | M | Bajo | Promover `linefeed::Cursor` con cota y política de truncado |
| BE-6 | Collector sin secreto compartido (`collector.rs:190-215`) | Cualquier proceso del mismo usuario puede falsear sesiones/cuota (integridad, no exfiltración) | Medio | M | Medio | Token aleatorio en header, expuesto a los hooks |
| BE-9 | Pi: reconstruye índice de linaje (hasta 32 MiB) cada 2 s (`pi_watcher.rs:208-240,316-318,474-481`) | Lecturas/parseos innecesarios mientras Gentle Shell está activo | Medio | S/M | Bajo | Caché por `(len, mtime)` |
| BE-12 | Codex: recorre todo el árbol cada ~1 s bajo lock (`codex_watcher.rs:171-230,257-267`) | Miles de syscalls/min y contención | Bajo-medio | M | Bajo | mtime por directorio |
| BE-11 | `Tailer::is_allowed` no revisa enlaces/junctions (`tailer.rs:87-101`) frente a `codex_watcher.rs:29-33` | Invariante lexical, no sobre el objeto real; explotación improbable | Bajo | S | Bajo | Reutilizar el chequeo de ancestros |
| BE-3 | `notify.rs:208-226`: aviso descartado con ventana en vista o silenciado no se reofrece | Posible pérdida de aviso; **el docstring (`:147-148`) sugiere que es intencional** | Medio-bajo | S | Bajo | Decidir producto: reprogramar con `now+GRACE_MS` o documentarlo |
| TUI-5 | `Board::rebuild` recalcula el mundo 2-3× por tecla (`tui.rs:741-844`) | Coste lineal con el historial | Medio | M | Bajo | Memoizar por `(events.len(), last_ts, filtros)` |
| TUI-7 | Codificación y fan-out bajo el lock de sesión (`host.rs:657-671`) | Cola de `list`/`tail`/`resize` tras una salida abundante | Medio | S | Bajo | Tomar datos bajo lock y codificar/enviar fuera |
| TUI-10 | Caché de filas invalidada a mano en ~12 sitios (`chat/panel.rs:591…1368`, `bang.rs`, `conversation.rs`) | Un futuro punto de entrada que olvide `take()` da filas obsoletas y clics mal ubicados | Medio | S | Bajo | Contador de generación en `Log` |
| TUI-12 | `sync_mentions`/`sync_own_commands` por tecla y por frame, con lectura de disco (`tui.rs:1536-1553,2055-2056,1877-1878`) | Contradice `aether-tui.md:12`; latencia con carpetas grandes | Bajo-medio | S | Bajo | Solo en el camino de frame y con clave de cambio |
| POL-5 | `fetch:true`/`gh` sin gate de egreso (`git_tools.rs:78-86,214-219`, `publish.rs:78,209`); `egress.rs` documenta un filtro que no existe | Conexión a una URL decidida por la config del repo, sin confirmar | Medio-bajo | S | Bajo | Exigir que el remoto coincida con el URL mostrado o preguntar una vez por turno |
| POL-6 | Git no cancelable; solo espera el límite de 90 s (`workspace.rs:94,103-152`) | Un turno puede seguir bloqueado ~90 s tras cancelar | Bajo-medio | S | Bajo | Pasar el `AtomicBool` al runner |
| POL-8 | `delete_agent` irreversible con un simple «sí» (`visibility.rs:78-85`, `aether.rs:691-694`) | Desajuste con el prompt, que lo llama irreversible | Bajo | S | Bajo | Darle razón de peligro y exigir la frase |
| POL-10 | Filtro de contenido de tareas por palabras clave (`policy.rs:1-15`, `aether.rs:1240-1262`) | Última barrera textual débil si se combina con POL-2/5/7 | Medio | M | Medio | Marcar tareas con palabra de credencial sin «enviar» |
| POL-11 | Escaneo de push por prefijos conocidos (`push_safety.rs:97-140`) | Reduce accidentes, no exfiltración deliberada | Bajo (documentado) | M | Medio | Entropía en líneas añadidas |
| POL-12 | `local_instruction` usa lista de palabras para detectar preguntas (`dispatch/control.rs:55-88`, `aether.rs:473-488`) | Hermano débil de POL-4 | Bajo | S | Bajo | Detectar `?`/`[y/N]`/menús numerados |
| TD-3 | 29 tests de UI reimplementan el DOM falso; dos extraen el harness cortando texto de otro test (`ui/rose-overlay.test.cjs:5`, `gentle-shell-rose.test.cjs:7`) | Un fallo del shim se arregla en ~30 sitios | Alto | L | Medio | Migrar a `ui/app-harness.cjs` poco a poco |
| TD-4 | Tests que buscan texto en CSS/fuentes (`aether-console.test.cjs:361-387`, `aether/tests.rs:1726`, `observer/capture/tests.rs:140,158`) | Pasan en refactors vacíos y fallan por reformateo | Alto | M | Bajo | Conservar ≤5 contratos de diseño y pasar el resto a aserciones de comportamiento |
| TD-6 | Tests monolíticos (`tui/tests.rs` 5745 líneas, `aether/tests.rs` 4586) y `scratch()` duplicado en 20+ módulos | Localizar/atribuir fallos es lento | Medio | M | Bajo | `testkit` `#[cfg(test)]` con `Scratch` que limpia en `Drop`; dividir por costuras existentes |
| TD-8 | Tests leen `USERPROFILE` real y usan `std::env::set_var` global (`aether/workspace/tests.rs:305`, `assistant_*/tests.rs`) | Carreras entre tests y dependencia de la máquina | Medio | S-M | Medio | Pasar rutas explícitas; serializar los que mutan entorno |
| TD-10 | `allow(dead_code)` obsoletos y `DEFAULT_TIMEOUT` duplicado | Ocultan una futura regresión de código muerto | Bajo | S | Bajo | Q5 |
| TD-11 | ~37 HTML de prototipos en `scripts/` (`.v1`, `.opt`) más otro juego en `design/` | Ruido y clones más pesados; son artefactos deliberados (`odd/tasks/aether-design-ideas.md:153`) | Bajo | M | Bajo | Decisión tuya: mover a `design/prototypes/` |
| TD-12 | Fixtures dejan directorios en `%TEMP%` y en `target/` (40+ sitios) | Acumulación local | Bajo | S-M | Bajo | `Scratch` con `Drop` (TD-6) |
| UX-8 | Errores en inglés mezclados con español y cadenas crudas en la UI (`lib.rs:202,430,436,442,596`; `ui/pi-sessions.js:39,46`) | Experiencia inconsistente | Medio | S | Bajo | Códigos en Rust y mapeo a español en la UI |
| UX-9 | Raíces autorizadas solo se añaden por chat; sin UI (`assistant.rs:1077-1080`, `aether.rs:387-389,1582`) | Quien tenga repos fuera de `~/Documents/GitHub` no sabe cómo | Medio | M | Bajo | `aether_roots_get/set` + sección «Carpetas de trabajo» |
| UX-10 | Tray sin información; «Silenciar 1 h» invisible e irreversible (`tray.rs:150-165`) | Tras silenciar no hay forma de volver ni de ver pendientes | Medio | M | Bajo | Tooltip con pendientes y elemento marcable «Silenciado hasta HH:MM» |
| UX-12 | Sin búsqueda en el hilo, panel JSONL crudo como control primario, «Limpiar» sin confirmar (`ui/index.html:21`, `app.js:4386`, `lib.rs:400-405`) | Encontrar una sesión implica desplazarse | Bajo-medio | L (búsqueda) / S (confirmar) | Medio | Filtro en topbar; mover el panel a Diagnóstico; confirmación inline |
| TUI-9 | `help_bounds` obsoletos tras redimensionar (`tui.rs:2038,2198,2215-2218`) | Scroll de ayuda incorrecto hasta la siguiente tecla | Bajo | S | Bajo | Q9 |
| TUI-11 | Fila `/plan` rota y sección obsoleta en docs de TUI | Documentación errónea | Bajo | S | Nulo | Q10 |

## 5. Orden de ataque sugerido

1. **Lote «verde» (un PR pequeño, ~½ día):** Q1, Q2+Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10. Todo de bajo riesgo; Q3 puede destapar fallos de suites hoy fuera de CI, así que conviene aislarlo en su propio commit.
2. **Rendimiento en reposo:** BE-1 (primero), luego BE-9, BE-12, BE-2.
3. **Robustez:** BE-7/TUI-4 (helper de lock), BE-5 (WAL con prueba de dos procesos), BE-4/BE-8.
4. **Seguridad de la política del agente:** POL-1, POL-4, POL-7, luego POL-2 (requiere decisión de producto sobre el ámbito de lectura).
5. **Calidad de tests:** TD-2, TD-7, TD-9, y después TD-3/4/6 como refactor continuo.
6. **Ergonomía:** UX-3, UX-4, UX-11, y después UX-2/UX-5/UX-9 como funcionalidades.

## 6. Qué no se ha hecho y qué verificaría cada punto

- Ningún hallazgo de rendimiento (BE-1, BE-2, BE-9, BE-12, TUI-1, TUI-5, TUI-7) está medido; antes de priorizar por coste real conviene un perfil corto (Process Monitor/contador de spawns durante 5 min en reposo).
- BE-5 necesita una prueba con dos procesos escribiendo a la vez; BE-4/BE-8 necesitan medir si el timeout de hooks de Claude Code se ve afectado.
- POL-1 no se ejecutó con un flujo de credenciales real; POL-4 y POL-7 son exactas en el código pero su gravedad depende de cómo se use Aether en la práctica.
- UX-1 está verificado a nivel de código (definición presente, registro ausente en `lib.rs`); falta confirmarlo ejecutando la app y pulsando «Ocultar».
- Los puntos marcados **S** no fueron re-leídos por mí; léelos con ese matiz.
