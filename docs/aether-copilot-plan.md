# AETHER el Copiloto — Plan de producto, arquitectura e implementación

> **Documento histórico:** Plan de producto redactado sobre la arquitectura anterior con Tauri 2 / WebView2 (`ui/`). La interfaz de escritorio fue eliminada (`odd/tasks/eliminar-ui-escritorio.md`); consulta [README.md](../README.md) y [docs/ARCHITECTURE.md](ARCHITECTURE.md) para el estado vigente en `aether-tui`.

**Versión:** 1.1 — revisión de diseño aplicada (qué cambió y por qué: §14).
**Ámbito:** Windows 10/11 · Rust + Tauri 2 · SQLite · WebView2
**Documentos que este plan asume leídos:** `docs/ARCHITECTURE.md`, `docs/aether-design-plan.md`, `docs/adapters.md`, `odd/tasks/aether.md`, `odd/tasks/aether-observation.md`, `reports/Herramientas similares a Aether.md`.
**Documento hermano:** `odd/tasks/aether-copilot.md` (tracker de avance y evidencias).
**Sin calendario:** este plan ordena el trabajo por dependencias y puertas de salida, nunca por duración. No contiene estimaciones de esfuerzo ni fechas. Los únicos valores con unidades de tiempo son **umbrales técnicos** (latencia, timeouts, caducidad de un silencio de alertas) y valores que la UI calcula en cada caso; son criterios de aceptación del producto, no plazos.

> **Resumen de la versión 1.1.** Primero se toman con datos las decisiones que bloquean el despacho (F0). Después se construye **una misión mínima de punta a punta** (F1): estrecha en alcance (un agente, una misión a la vez, sin merge en la app) pero completa en rigor (snapshot, verificación, integridad, frontera y entrega). Luego viene la observación, que es la ventaja real del producto (F2), y después se amplía lo que ya funciona (F3–F6). Se corrigió la máquina de estados y la previsualización de merge, que tocaba el árbol del usuario. Se añadieron la integridad del almacén git compartido y la de la propia verificación. Los leases se sustituyeron por detección de solapamientos con evidencia, y se fusionaron los requisitos duplicados.

---

## 0. Cómo debe usar este documento un modelo implementador

Este documento no es una idea: es un contrato de trabajo. Define **qué** se construye, **en qué orden**, **cómo se demuestra que está construido** y **qué señales indican que se está fingiendo el avance**.

### 0.1 Reglas de lectura

1. **Léelo entero antes de escribir una línea de código.** Si una decisión no está aquí, no la inventes: escribe una nota corta de decisión (contexto, opciones, elección, consecuencias) en `odd/tasks/aether-copilot.md` y consúltala antes de implementar.
2. **No empieces por la fase que más te guste.** El orden F0 → F6 existe porque cada fase desbloquea la siguiente. Las únicas excepciones están escritas en §12.1.
3. **Una fase no se salta porque "ya casi funciona".** Se cierra cuando todos sus requisitos tienen evidencia reproducible.
4. **No cambies una invariante de seguridad para que una demo funcione.** Si una fase la necesita, se detiene y se decide con el usuario.
5. **Mide antes de decidir.** F0 existe para obtener datos reales sobre worktrees, el modo headless de cada agente, sus permisos y el coste de verificar. No supongas: mide.
6. **El estado de partida se verifica, no se copia.** Antes de empezar una fase, comprueba en el código las filas de §3 que esa fase usa. Si alguna está desactualizada, corrige §3 en la misma unidad de trabajo.

### 0.2 Reglas de entrega

- **Una unidad de trabajo = un comportamiento coherente**: uno o varios requisitos de la misma fase, con su código, sus tests y su documentación en el mismo commit. Nunca se separan en un commit posterior "de limpieza".
- El mensaje del commit y el PR citan los IDs (`MSN-03`, `VER-09`, `ISO-01`…).
- Cada unidad actualiza `odd/tasks/aether-copilot.md` con: estado, evidencia (comando, salida, captura, ruta de test) y riesgos residuales.
- Si un requisito se aplaza, se recorta o se fusiona con otro, conserva su ID con estado `recortado`, el motivo y el ID que lo absorbe (§5.9). No se borra del documento.

### 0.3 Definición de "hecho" (Definition of Done)

Un requisito solo pasa a `verificado` si cumple **las siete condiciones que le aplican**. Si alguna no aplica (por ejemplo, UI en una función pura), el tracker lo escribe así: `no aplica: <motivo>`. Nunca se omite en silencio.

1. **Código** implementado en la ruta indicada.
2. **Tests automáticos** que fallan si se rompe el comportamiento (no tests de humo que pasan siempre).
3. **Ruta de fallo probada**: qué ocurre con datos ausentes, timeout, permiso denegado, proceso muerto, base de datos bloqueada.
4. **Auditoría**: toda acción con efecto externo queda registrada con quién, qué, cuándo, resultado y motivo.
5. **UI**: si el requisito afecta a lo que ve el usuario, existe estado visible para `desconocido` / `error` / `vacío`; no solo para el camino feliz.
6. **Documentación**: la sección correspondiente de `docs/` describe el comportamiento real, no el deseado.
7. **Evidencia reproducible**: un comando que cualquiera puede ejecutar y obtener el mismo resultado, o una captura con pasos para reproducirla.

### 0.4 Señales de alarma (si ves esto, el requisito NO está hecho)

- El requisito dice "worktree" pero el código solo crea una carpeta con `git init`.
- El requisito dice "verificación independiente" pero el test lo ejecuta el propio agente y Aether solo lee su salida.
- La verificación pasa, pero el diff modificó tests, scripts de test, manifiestos o `build.rs` y nadie lo marcó.
- La verificación se ejecutó mientras el agente seguía vivo, o sobre un árbol distinto del snapshot registrado.
- El requisito dice "cuota" pero el dato se inventa o se muestra un número sin fuente ni marca de tiempo.
- El requisito dice "estado de misión" pero el estado se deduce del último mensaje del agente, no de evidencia.
- El requisito dice "aislado" pero el agente corre con las mismas credenciales, la misma red y la misma base de datos, y la UI no lo dice.
- Una misión movió una rama distinta de la suya, tocó el stash, la config o los hooks, y nadie lo marcó.
- La previsualización de un merge modificó el árbol de trabajo, el índice o el stash del usuario.
- `AETHER.md` o `AETHER_REPORT.md` aparecen en la rama entregada.
- El requisito dice "en segundo plano" pero el turno de Aether sigue bloqueado esperando al agente.
- Una transición de la máquina de estados no está en la tabla de §4.2, o una transición inválida no tiene test.
- La UI muestra `0` o `—` donde debería decir `sin datos`.
- Un test nuevo solo comprueba que una función devuelve `Ok`.

### 0.5 Cómo revisar el avance (para el usuario o para un modelo revisor)

1. Abre `odd/tasks/aether-copilot.md` y comprueba que cada requisito tiene evidencia, no solo un check.
2. Ejecuta el **protocolo de verificación** de la sección 9 completo. No aceptes capturas sin comando.
3. Elige **tres requisitos al azar** y busca en el código la ruta de fallo. Si no existe, el requisito está a medias.
4. Rompe algo a propósito (renombra un evento, desactiva un guard, devuelve `None` en un dato) y comprueba que un test se pone rojo. Si nada se pone rojo, los tests son decorativos.
5. Comprueba que la UI distingue `desconocido` de `cero`. Es el indicador más fiable de honestidad del sistema.

---

## 1. Resumen ejecutivo

### 1.1 Qué es Aether hoy

Aether es una aplicación de escritorio que ya hace tres cosas reales:

1. **Observa** sesiones de agentes de programación (Claude Code, Codex, OpenCode, Antigravity, Gentle Shell) mediante hooks, JSONL, SSE, GET acotados y watchers locales, y las muestra como eventos vivos. La cobertura por capacidad está documentada en `docs/adapters.md` y el modelo la consulta con la herramienta `source_coverage`.
2. **Aloja** terminales persistentes ConPTY que sobreviven al cierre de la UI, con detección del agente que corre dentro, escritura protegida al dueño de la sesión y un Job Object por sesión que permite matar su árbol de procesos.
3. **Conversa y actúa** mediante AETHER, un asistente residente con un modelo del mundo reconstruido en cada turno (incluida la cuota que reporta cada proveedor, con fuente y confianza), herramientas acotadas, confirmaciones decididas en Rust, cancelación por turno y auditoría.

Lo que **no** hace hoy, y este plan resuelve: no tiene concepto de **misión**, no crea **worktrees**, no ejecuta agentes en **modo headless**, no prepara **briefings** (la primera tarea de `start_agent` es una línea de 2000 caracteres como máximo), no **verifica** el resultado de forma independiente, no **revisa ni entrega** ramas, no guarda **histórico ni pronóstico** de cuota, no **correlaciona** sesiones entre sí más allá de colisiones de archivos y no tiene un **protocolo de fracaso** para misiones que se cuelgan.

### 1.2 Qué debe llegar a ser

**AETHER el Copiloto** es el asistente residente que vigila todo lo que corre en tu PC y despacha trabajo en segundo plano sin secuestrar tu terminal. Su ciclo es de tres verbos:

> **Radar → Correlaciona → Despacha**

- **Radar:** ve las sesiones que tú abriste y las que él lanzó. Sabe cuándo no puede ver algo y lo dice.
- **Correlaciona:** une los puntos entre sesiones: dos agentes tocando el mismo archivo, un subagente esperando permiso mientras el padre cree avanzar, una sesión gastando cuota sin producir diff, una tarea que parece terminada pero nunca se verificó.
- **Despacha:** convierte una petición en una misión aislada en su propio worktree, con briefing, verificación independiente y un diff listo para que **tú** decidas si se integra.

### 1.3 Las tres promesas que el producto debe poder sostener

1. **"Veo todo lo que puedo ver, y te digo lo que no."**
   No "veo todo". Ve lo que los adapters pueden leer, y el estado `sin datos` es de primera clase.
2. **"Trabaja en segundo plano sin tocarte el árbol."**
   Worktree + rama propia + briefing acotado. La terminal del usuario no se secuestra. Lo que el worktree comparte con tu repo (refs, stash, config, hooks) se vigila y se te enseña.
3. **"No te digo que está listo: te lo demuestro."**
   Aether congela el resultado en un snapshot, ejecuta la verificación sobre él, compara el diff con la frontera permitida, te avisa si el agente tocó la propia verificación y te entrega evidencia. La integración la decides tú.

### 1.4 Qué NO es Aether (no-objetivos)

- **No es un sandbox de seguridad.** Aísla la carpeta de trabajo y la rama. No aísla proceso, credenciales, red, puertos, base de datos ni cachés, y **comparte el almacén git** (refs, stash, config, hooks) con el repo del usuario. Aether vigila esa parte compartida (ISO), pero no la impide. Esto se dice explícitamente en la UI y en la documentación.
- **No es otro cockpit de worktrees.** Despachar agentes en worktrees ya lo hacen Conductor, Vibe Kanban, Nimbalyst o la app de Codex (ver `reports/Herramientas similares a Aether.md`). El despacho existe para cerrar el ciclo con observación y verificación; la ventaja de Aether está en ver y correlacionar también lo que no lanzó.
- **No es un orquestador de agentes construidos con API.** No compite con LangGraph, CrewAI ni el SDK de OpenAI. Orquesta **agentes CLI nativos** que ya existen en la máquina del usuario.
- **No es un auto-merger.** Nunca integra sin aprobación humana explícita. Ni siquiera en modo autónomo.
- **No es un proveedor de modelos.** Usa el que el usuario tenga; no vende cuota.
- **No es un cockpit que crea su propio entorno cerrado.** Su ventaja es observar también lo que no lanzó.
- **No es una plataforma multi-tenant.** Es local-first, un usuario, una máquina.

### 1.5 Las siete piezas que hay que construir

| # | Pieza | Qué resuelve | Fase |
|---|---|---|---|
| 1 | **Decisiones con datos** | Saber si los worktrees, el modo headless, los permisos y la prevención de frontera funcionan en esta máquina, antes de prometer nada | F0 |
| 2 | **Misión mínima de punta a punta** | Una misión real recorre el ciclo completo con evidencia: briefing, worktree, agente, snapshot, verificación, integridad, diff y entrega | F1 |
| 3 | **Radar honesto y correlación** | Ver lo ajeno, decir lo que no se ve y unir sesiones con evidencia | F2 |
| 4 | **Misión completa** | Cola, varias misiones, pausa, reintento, rondas de corrección y solapamientos entre misiones | F3 |
| 5 | **Merge en la app** | Integrar con aprobación, sobre un árbol limpio y con reversión | F4 |
| 6 | **Cuota y planificación** | Histórico, pronóstico con fuente y confianza y aviso previo | F5 |
| 7 | **Recuperación y autonomía supervisada** | Protocolo de fracaso completo y autonomía acotada por política | F6 |

### 1.6 Fases y criterio de salida

| Fase | Nombre | Criterio de salida (resumen) |
|---|---|---|
| F0 | Decisiones con datos | `docs/worktree-feasibility.md` y `docs/headless-agents.md` publicados con scripts reproducibles; ADR-01, ADR-02, ADR-03, ADR-09, ADR-10 y ADR-11 decididos con datos |
| F1 | Misión mínima de punta a punta | Una misión real llega de la petición a la rama entregada con snapshot, verificación, integridad y frontera comprobadas; cancelar y reiniciar no mienten; al menos cinco misiones reales del usuario completadas y medidas |
| F2 | Radar honesto y correlación | Cobertura en runtime visible por harness; `sin datos` de primera clase; alertas correlacionadas con evidencia entre sesiones |
| F3 | Misión completa | Varias misiones con cola visible, pausa y reanudación, reintento enlazado, rondas de corrección y solapamientos con evidencia |
| F4 | Merge en la app | Merge aprobado sobre árbol limpio, con previsualización sin efectos, estrategia explícita y reversión |
| F5 | Cuota y planificación | Pronóstico con fuente, confianza y aviso previo; decisión del usuario registrada |
| F6 | Recuperación y autonomía supervisada | Protocolo de fracaso completo; autonomía acotada por política, con freno y auditoría |

La **pista transversal (TR)** agrupa requisitos que no desbloquean ni bloquean ninguna fase (la medición de latencia del turno de AETHER). Se implementa cuando convenga, sin adelantar requisitos de otras fases.

---

## 2. Principios e invariantes

Estas reglas no son aspiraciones. Son restricciones que cualquier implementación debe respetar, y que un revisor puede usar para rechazar un PR.

### 2.1 Principios de producto

**P1. Local-first por defecto.**
Los datos viven en la máquina del usuario. La app funciona sin cuenta y sin red. Cualquier llamada a un servicio externo es explícita, visible y desactivable. La nube es una función opcional, nunca un requisito.

**P2. El usuario es la autoridad.**
Aether propone, el usuario decide. Las acciones destructivas requieren confirmación. Integrar siempre requiere aprobación. La autonomía es un permiso acotado que se puede revocar en un clic y que se audita.

**P3. Honestidad del dato.**
`desconocido` es un estado de primera clase, distinto de `cero`, `vacío` y `error`. Si un proveedor no reporta cuota, la UI lo dice. Si un adapter no puede leer una sesión, la UI lo dice. Si un test no existe, la verificación lo dice. Si Aether no puede atribuir un cambio a una misión, lo dice en lugar de culpar o absolver.

**P4. Nada se afirma sin evidencia.**
"El agente terminó" no es evidencia. "El proceso del agente terminó con código 0, el snapshot `<commit>` existe y el comando de verificación terminó con código 0 sobre ese snapshot" sí lo es. "Los tests pasan" no es evidencia si los ejecutó el agente que escribió el código, ni es evidencia completa si ese agente modificó los tests.

**P5. Observar antes que orquestar.**
La ventaja competitiva es ver la flota nativa. Toda función de despacho debe construirse **sobre** la capa de observación, no en paralelo. Si una decisión obliga a elegir, gana la observación.

**P6. Aislar el árbol no es aislar el sistema.**
Un worktree separa carpeta y rama. No separa procesos, credenciales, red, puertos, bases de datos ni cachés, y comparte refs, stash, config y hooks con el repo. La UI debe decir "aislado en su rama", nunca "sandbox" ni "seguro".

**P7. Fallo ruidoso, no silencioso.**
Un adapter que deja de reportar, un worktree que no se crea, un proceso que no entra en su Job Object, una cuota que no se puede leer, un test que no corre: todo produce un estado visible y, si aplica, una alerta. Nada se degrada en silencio.

**P8. Un producto, un nombre.**
El producto se llama **Aether**. El repositorio, el paquete y la base de datos pueden conservar `agent-radar` por compatibilidad, pero ninguna superficie de usuario dice "Agent Radar" ni "Radar" como nombre del producto. "Radar" es una capacidad, no la marca.

**P9. Latencia percibida primero.**
El primer acuse de recibo de un turno debe llegar en menos de 2 segundos. El trabajo en segundo plano no arregla un "pensando…" largo. Si el modelo tarda, la UI muestra progreso real (paso, herramienta, agente), no una animación infinita.

**P10. Todo lo que actúa, se audita.**
Cada acción con efecto externo (lanzar, escribir, parar, crear, mover, entregar, integrar) produce una entrada de auditoría con actor, objetivo, acción, parámetros relevantes, resultado, motivo y marca de tiempo. La auditoría es consultable y exportable.

### 2.2 Invariantes técnicas

Estas ya existen total o parcialmente. **No se pueden romper.**

| ID | Invariante | Dónde vive hoy |
|---|---|---|
| I1 | La UI no escribe directamente en una sesión: pide al host de terminales y este valida el dueño | `src-tauri/src/terminal/commands.rs`, `client.rs` |
| I2 | Las sesiones sobreviven al cierre de la UI | host ConPTY |
| I3 | Las confirmaciones peligrosas se deciden en Rust, no en el prompt ni en la UI | `aether.rs`, `assistant/actions.rs` |
| I4 | Toda propuesta pasa por `action_execute` / `action_reject` y queda auditada | `assistant/actions.rs`, `persistence.rs` |
| I5 | El modelo del mundo se reconstruye cada turno; el historial enviado es acotado | `aether/world.rs`, `aether.rs` |
| I6 | El texto del usuario y las respuestas no se escriben en la base de memoria | `persistence.rs` (contrato documentado) |
| I7 | Los eventos en vivo son la fuente de verdad de la UI; la base de datos es memoria, no estado en tiempo real | `collector.rs`, `app.js` |
| I8 | Un proceso que no está en el allowlist de programas no se lanza desde Aether | `terminal/` + `start_agent` |
| I9 | Cada sesión alojada vive en un Job Object con `KILL_ON_JOB_CLOSE`; matarla termina su árbol de procesos | `terminal/host.rs` (asignación tras el arranque y `terminate` al matar), `terminal/win.rs` |
| I10 | La cobertura describe capacidades, no disponibilidad; la ausencia de observación es `sin datos`, nunca actividad cero | `aether.rs` (reglas de `source_coverage`), `aether/world.rs` ("Observation limits") |

**Deuda conocida de I9:** si la asignación al Job Object falla, la sesión arranca igual y sin aviso (`terminal/host.rs`, `Job::new().ok().filter(...)`). Eso choca con P7. Se corrige en DSP-07.

### 2.3 Invariantes nuevas que este plan introduce

| ID | Invariante | Se verifica en |
|---|---|---|
| N1 | Ninguna misión trabaja en el árbol principal del usuario: siempre en un worktree propio. Cualquier cambio en el árbol principal durante la misión se registra y se muestra (ISO-02) | F1 |
| N2 | Ninguna misión llega a `review` sin verificación registrada sobre su snapshot (checks ejecutados o `Unavailable` explícito) | F1 |
| N3 | Nada se integra sin aprobación humana explícita y sin diff revisado. En F1 no existe código de merge; en F4, el merge exige aprobación registrada | F1, F4 |
| N4 | Ningún solapamiento entre misiones se afirma ni se descarta sin evidencia: fronteras declaradas que se cruzan (aviso) o `git merge-tree` (conflicto real). No se usan locks del sistema operativo | F3 |
| N5 | Ningún dato de cuota se muestra sin fuente, ventana temporal y confianza | F5 |
| N6 | Ninguna misión queda huérfana: toda misión tiene un estado terminal o una alerta activa | F1 (reconciliación), F6 (protocolo completo) |
| N7 | El trabajo en segundo plano nunca bloquea el turno de conversación de Aether | F1 |
| N8 | Ninguna misión se acepta si cambió refs distintas de su rama, la config o los hooks del repo de forma atribuible, sin aprobación explícita del usuario | F1 |
| N9 | Toda verificación se ejecuta sobre un snapshot inmutable (commit creado por Aether con el agente detenido) y se invalida si el árbol cambia | F1 |
| N10 | Ninguna operación de Aether modifica el árbol de trabajo, el índice ni el stash del usuario. La única excepción es el merge aprobado sobre un árbol limpio (MRG-08) | F1, F4 |

### 2.4 Lo que se puede romper y lo que no

- **Se puede cambiar** el esquema de la base de datos con migraciones versionadas y reversibles (el mecanismo de versión se introduce en MSN-01).
- **Se puede cambiar** el formato de los eventos si se actualizan emisor, consumidor y tests en el mismo PR.
- **Se puede cambiar** el prompt del sistema, pero solo con un test que demuestre que las herramientas siguen siendo las mismas y que el modelo no puede inventar acciones.
- **No se puede cambiar** el hecho de que las decisiones peligrosas se toman en Rust.
- **No se puede cambiar** el hecho de que integrar requiere humano.
- **No se puede cambiar** el hecho de que `desconocido` se muestra como `desconocido`.

---

## 3. Estado actual verificado (punto de partida)

Esta sección describe lo que el repositorio **ya tiene**, con nombres reales. Se verificó contra el código en la revisión 1.1 (rama `feat/gentle-session-observer`, commit `d6c3946` más los cambios locales de UI). Un implementador debe leerla antes de crear nada: buena parte de lo que este plan necesita ya existe y solo hay que conectarlo. Un revisor debe usarla para detectar duplicación. **Regla 0.1.6:** antes de empezar una fase, se vuelven a comprobar las filas que esa fase usa.

### 3.1 Backend: módulos y responsabilidades

| Módulo | Ruta | Qué hace hoy | Qué le falta para el copiloto |
|---|---|---|---|
| Cerebro de AETHER | `src-tauri/src/aether.rs` | Turno, historial, modelo del mundo, catálogo de herramientas, confirmaciones en Rust, `stop_all`, `cancel_turn` (cancelación por turno), voz. `start_agent` lanza un agente **interactivo** y le teclea la primera tarea (una línea, 2000 caracteres como máximo) desde un hilo aparte (`deliver_later`), así que el turno no espera al agente | Concepto de misión, ejecución headless, briefing estructurado, verificación, seguimiento del resultado |
| Modelo del mundo | `src-tauri/src/aether/world.rs` | Eventos, terminales, programas, alertas, ajustes, raíces, auditoría, memoria, **cuota reportada por proveedor** (`quota`, con fuente y confianza) y **límites de observación** | Misiones, estado de verificación, cobertura en runtime |
| Cuota para el mundo | `src-tauri/src/aether/quota.rs` | Resume la cuota de cada proveedor con fuente y confianza; la ausencia queda `sin datos` | Histórico y pronóstico |
| Workspace | `src-tauri/src/aether/workspace.rs` | `create_project` (README, `.gitignore`, `git init`, primer commit), repo GitHub, push inicial, `Runner` endurecido | `worktree add`, rama por misión, snapshot, limpieza, comprobación de commit base |
| Protocolo | `src-tauri/src/aether/protocol.rs` | `parse_reply`, `parse_answer`, `Answer` | Nada crítico; el formato de misión puede vivir en su propio módulo |
| Asistente heredado | `src-tauri/src/assistant.rs` | Búsqueda, lectura, previews, clasificación de archivos, `lookup`, `redact`, `waiting_sessions` | Reutilizable para briefing, verificación y redacción de salidas |
| Colector | `src-tauri/src/collector.rs` | Ingesta HTTP local de eventos de agentes, `LiveSink`; los hooks de Claude Code ya capturan argumentos y resultados de herramientas | Base para atribuir escrituras a la sesión de una misión (ISO-02) |
| Monitor | `src-tauri/src/monitor.rs` | Alertas `FileCollision`, `ExecutionLoop`, `StalledSession`, `UnattendedBlock` | Correlación entre sesiones, alertas ligadas a misión, `AdapterSilent` |
| Persistencia | `src-tauri/src/persistence.rs` | `radar_memory.db`, tablas `project_memory`, `session_records`, `action_audit_log`, `jarvis_settings`, `aether_turns`, `aether_roots`; memoria de proyecto visible y borrable por proyecto | **No hay migraciones versionadas**: todo es `CREATE TABLE IF NOT EXISTS`. Faltan el mecanismo de versión y las tablas de misión |
| Terminales | `src-tauri/src/terminal/` | Host ConPTY persistente, protocolo, cliente, consola, allowlist; **Job Object por sesión** y `term_kill` que termina el job | Procesos sin PTY para headless (HDL-04), asociar sesión a misión, avisar si la asignación al job falla |
| Watchers y uso | `pi_watcher`, `agy_watcher`, `codex_watcher`, `opencode_watcher`, `usage`, `codex_usage`, `agy_usage`, `opencode_usage` | Lectura de sesiones nativas y uso por proveedor | Estado de cobertura en runtime y `sin datos` por fuente |
| Transcripciones | `pi_transcript.rs`, `native_transcript.rs`, `opencode_transcript.rs`, `transcript.rs` | Lectura paginada y acotada de sesiones retenidas | Metadatos de misión |

### 3.2 Backend: comandos Tauri existentes

Estos comandos ya están registrados en `src-tauri/src/lib.rs`. **Reutilízalos antes de crear nuevos.**

```
get_recent, pi_session_list, pi_session_read, backfill_session, clear_events
get_usage, get_claude_usage_status, get_opencode_usage
collector_address, monitor_alerts, jarvis_notes
aether_say, aether_stop, aether_cancel, aether_history, aether_forget
action_execute, action_reject, action_audit
jarvis_settings_get, jarvis_settings_set
memory_get_project, memory_projects, memory_forget_project, memory_clear
assistant_status, assistant_projects, assistant_documents, assistant_preview, assistant_ask, assistant_cancel
term_programs, term_host_running, term_sessions, term_list, term_spawn, term_write,
term_resize, term_kill, term_forget, term_attach, term_detach, term_tail
```

### 3.3 Backend: eventos emitidos a la UI

| Evento | Emisor | Contenido |
|---|---|---|
| `agent-event` | `lib.rs` | `AgentEvent` normalizado |
| `pi-live-event` | `lib.rs` | Evento en vivo de Gentle Shell / Pi |
| `usage-update` | `lib.rs` | `PlanUsage` |
| `claude-usage-status` | `lib.rs` | Estado de uso de Claude |
| `opencode-usage` | `lib.rs` | `opencode_usage::Report` |
| `radar://alert` | `lib.rs` | `monitor::Alert` |
| `radar://jarvis` | `lib.rs` | `jarvis::Note` |
| `aether://event` | `lib.rs` | `AetherEvent` (estado, say, tool, confirm, cleared) |
| eventos de terminal | `terminal/commands.rs` | Salida, estado y sesiones |

**Regla:** cualquier evento nuevo debe tener un consumidor en la UI y un test que demuestre que la UI reacciona. Un evento sin consumidor es deuda.

### 3.4 Catálogo de herramientas de AETHER

Hoy el modelo puede llamar exactamente a estas herramientas:

```
session_list, session_read, source_coverage
list_dir, read_file, search, terminal_tail, memory, audit
message_agent, stop_agent, start_agent
create_project, create_github_repo, push_initial
add_root, list_workspaces
```

Cualquier herramienta nueva debe añadirse en **tres sitios a la vez**: el texto de `RULES`, el despacho de `run_tool` y el test que verifica que una herramienta desconocida se rechaza.

### 3.5 Frontend: estructura

| Archivo | Responsabilidad |
|---|---|
| `ui/app.js` | Estado global, sesiones, tarjetas, hilo, eventos, `aetherSessions()` |
| `ui/aether.js` | Pantalla de AETHER: hilo por intercambios, voz, stop, cancelación por turno, ajustes, roster |
| `ui/aether-identity.js` | Etiqueta única por agente y sesión (`AetherIdentity.label`), usada por `aetherSessions()` |
| `ui/aether-render.js` | Escena canvas, sprites, HUD, hit testing, transiciones |
| `ui/aether-settings.js` | Autonomía, auditoría, borrado de memoria |
| `ui/index.html`, `ui/style.css` | Estructura y estilos |

Tests de UI: `node --test ui/*.test.cjs`. Línea base medida en esta revisión: **330 tests, 318 pasan, 12 saltados, 0 fallan**.

### 3.6 Base de datos actual

```
project_memory      memoria por proyecto (archivos, dificultades, aprendizajes)
session_records     histórico de sesiones
action_audit_log    auditoría de acciones
jarvis_settings     ajustes de autonomía
aether_turns        últimos 500 turnos de AETHER
aether_roots        raíces de workspace
```

No existe versión de esquema. La primera migración del plan (MSN-01) introduce `PRAGMA user_version`: la versión 1 declara las seis tablas actuales tal como están, y las tablas de misión llegan en versiones posteriores.

### 3.7 Huecos (lo que falta de verdad)

Esta tabla es el corazón del plan. Cada hueco tiene ID, estado comprobado en esta revisión y fase.

| ID | Hueco | Estado hoy y evidencia | Fase |
|---|---|---|---|
| G-01 | No existe entidad `Mission` | Abierto: no hay tabla, struct ni comando con ese nombre | F1 |
| G-02 | El estado de una sesión se deduce del último evento, no de evidencia de misión | Abierto: `monitor.rs` y `world.rs` no tienen concepto de misión | F1 |
| G-03 | No se crean worktrees | Abierto: `workspace.rs` solo tiene `create_project`, repo y push | F1 |
| G-04 | No se prepara briefing estructurado | Abierto: `start_agent` envía una tarea de una línea y 2000 caracteres como máximo | F1 |
| G-05 | Nadie sigue el resultado de un trabajo despachado | Parcial: el turno ya no espera al agente (`deliver_later` corre en un hilo aparte), pero no existe una unidad de trabajo con estado y resultado. `aether_cancel` corta un turno; no resuelve este hueco | F1 |
| G-06 | No hay verificación independiente | Abierto: el resultado del agente es la única fuente | F1 |
| G-07 | No hay diff ni entrega | Abierto: no existe comando de diff, de entrega ni de merge | F1 (entrega), F4 (merge) |
| G-08 | No hay frontera de archivos comprobada | Abierto: el briefing no existe; el prompt no se valida | F1 |
| G-09 | No se detectan solapamientos entre misiones | Abierto: solo `FileCollision` reactivo del monitor entre sesiones | F3 |
| G-10 | No hay estado de cobertura en runtime por adapter | Parcial: `docs/adapters.md` y `source_coverage` describen capacidades estáticas; no hay estado vivo (activo, silencioso, con error) ni UI | F2 |
| G-11 | El modelo del mundo no incluye cuota | Resuelto (T8, `2a3a1e4`): `WorldInput.quota` con fuente y confianza; test `quota_provider_reaches_the_world_and_missing_stays_sin_datos` | — |
| G-12 | No hay histórico ni pronóstico de consumo | Abierto: no hay muestras persistidas ni proyección | F5 |
| G-13 | No hay protocolo de fracaso de misión | Abierto: no hay reintento, aborto ni escalado | F6 |
| G-14 | Matar una sesión podía dejar procesos hijos | Parcial: cada sesión entra en un Job Object y `term_kill` lo termina; falta un test con proceso hijo y avisar cuando la asignación al job falla | F1 (DSP-07) |
| G-15 | "Parar todo" desactiva autonomía y el copy dice "Jarvis" | Resuelto (T7, `b6a2ef5`): el copy ya no dice "Jarvis" y la cancelación por turno no toca la autonomía | — |
| G-16 | Las etiquetas de la escena usan el proyecto, no el agente | Resuelto para sesiones (T7): `AetherIdentity.label` en `ui/app.js`. Falta la etiqueta `agente · misión` (MSN-21) | F3 |
| G-17 | La cabecera recorta el uso (`ANTIG…`) | Sin verificar en esta revisión (requiere la app viva) | F5 |
| G-18 | No hay memoria de misión reutilizable | Abierto: `aether_turns` guarda turnos, no aprendizajes de misión. La memoria de proyecto ya es visible y borrable (T9, `d3658f9`) | F6 |
| G-19 | No hay migraciones versionadas | Abierto: `persistence.rs` crea tablas con `CREATE TABLE IF NOT EXISTS`, sin versión | F1 (MSN-01) |
| G-20 | No hay ejecución headless | Abierto: `start_agent` solo lanza TUIs interactivas y teclea la tarea; cada carpeta nueva puede abrir el diálogo de confianza del agente (`deliver_later` ya lo detecta y se detiene) | F0 (HDL), F1 (DSP-09) |
| G-21 | No hay prevención de frontera | Abierto: los hooks de Claude Code solo observan | F0 (HDL-03), F1 (DSP-10) |
| G-22 | No se vigila el almacén git compartido | Abierto: nada compara refs, stash, config ni hooks antes y después de un trabajo | F1 (ISO) |

### 3.8 Lo que NO hay que reconstruir

- El host de terminales, su protocolo y sus Job Objects.
- El sistema de confirmaciones y auditoría.
- El colector de eventos, los watchers y los lectores de transcripciones acotados.
- La capa de observación pasiva entregada en `odd/tasks/aether-observation.md` (Fases 0–3) y su matriz `docs/adapters.md`.
- El monitor de bucles, atascos y colisiones (se amplía, no se reemplaza).
- La escena y el lenguaje visual.
- El sistema de tests de UI.

---

## 4. Modelo de dominio

Esta sección define las entidades que el resto del plan usa. Los nombres son vinculantes: si el código usa otros, la documentación y la UI deben coincidir con estos.

### 4.1 Mission

Una **misión** es una unidad de trabajo que Aether puede despachar, observar, verificar y entregar. No es una sesión, no es una tarea de un agente y no es un turno de conversación.

```rust
pub struct Mission {
    pub id: MissionId,                 // "msn_" + uuid v4
    pub title: String,                 // 3-80 chars, visible en UI
    pub intent: String,                // la petición original del usuario, sin editar
    pub project: ProjectRef,           // raíz + commit base + rama destino
    pub workspace: MissionWorkspace,   // ruta del worktree + rama de la misión
    pub briefing: Briefing,            // versión vigente; las anteriores viven en mission_events
    pub exec: ExecMode,                // Headless | Interactive (ADR-09)
    pub status: MissionStatus,
    pub created_at: u64,
    pub updated_at: u64,
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    pub session_id: Option<String>,    // ejecución en el host de terminales
    pub harness_session: Option<String>, // id de sesión del propio agente, si HDL-01 permite reanudar
    pub agent: Option<AgentRef>,       // programa y modelo elegidos
    pub round: u32,                    // ronda del agente dentro de la misión (1 = primera)
    pub attempt: u32,                  // intento dentro de la cadena de reintentos (1 = original)
    pub retry_of: Option<MissionId>,   // misión fallida que esta reintenta
    pub baseline: Option<GitBaseline>, // foto del repo antes de lanzar (§4.9)
    pub snapshot: Option<Snapshot>,    // commit y tree creados por Aether al terminar el agente
    pub checks: Vec<MissionCheck>,     // verificaciones ejecutadas sobre el snapshot
    pub integrity: Option<IntegrityReport>,
    pub diff: Option<DiffSummary>,     // resumen del diff base..snapshot
    pub outcome: Option<MissionOutcome>,
    pub correlation: CorrelationState, // solapamientos y alertas
}
```

**Reglas de la entidad:**

- `intent` es inmutable. Si el usuario cambia de idea, se crea otra misión o se añade una enmienda versionada al briefing; no se reescribe la historia.
- `project.commit_base` es el commit desde el que se creó el worktree. Sin él, el diff no es reproducible.
- `project.target_branch` es la rama a la que se propone integrar. Se registra al preparar y se muestra en la revisión.
- `session_id` es la única referencia válida a la ejecución. **Nunca PIDs**: se reciclan y no identifican un proceso de forma estable.
- `snapshot` lo crea Aether, nunca el agente. Sin snapshot no hay verificación.
- `outcome` solo existe si `status` es terminal. No se rellena "por si acaso".

### 4.2 MissionStatus (máquina de estados)

**Estados:** `draft`, `queued`, `preparing`, `running`, `blocked`, `paused`, `verifying`, `review`, `delivered`, `merged`, `rejected`, `failed`, `cancelled`.

**Terminales:** `delivered`, `merged`, `rejected`, `failed`, `cancelled`. Un estado terminal no tiene transiciones de salida. Reintentar crea **otra misión** enlazada (`retry_of`, MSN-14).

```
Camino principal:  draft → queued → preparing → running → verifying → review → delivered
                                                                          → merged    (F4)
                                                                          → rejected
Desvíos (F3):      running ⇄ blocked
                   running | blocked → paused → running
                   review → verifying          (re-verificar)
                   review → running            (ronda de corrección)
Cancelar:          cualquier estado no terminal salvo review → cancelled
Fallar:            preparing | running | blocked | verifying → failed
```

**Transiciones permitidas (y solo estas):**

| Desde | Hacia | Condición (evidencia requerida) | Fase |
|---|---|---|---|
| `draft` | `queued` | Briefing válido (BRF-01..04) y repo válido (WKT-11) | F1 |
| `draft` | `cancelled` | El usuario cancela | F1 |
| `queued` | `preparing` | Hay hueco de concurrencia (en F1, ninguna otra misión activa; desde F5, además cuota aceptable o decisión del usuario) | F1 |
| `queued` | `cancelled` | El usuario cancela o la política lo descarta | F1 |
| `preparing` | `running` | Worktree creado, baseline registrada, briefing escrito y proceso del agente vivo con `session_id` registrado | F1 |
| `preparing` | `failed` | El worktree, el briefing o el proceso no se pudieron crear; el error queda como evidencia | F1 |
| `preparing` | `cancelled` | El usuario cancela; se deshace lo creado (WKT-13) | F1 |
| `running` | `verifying` | El proceso del agente terminó con la señal de éxito de su harness (HDL-01), el Job Object está vacío y el snapshot existe (VER-09) | F1 |
| `running` | `blocked` | Evidencia de bloqueo: permiso pendiente observable (HDL-02), `StalledSession` o `ExecutionLoop` | F3 |
| `running` | `paused` | El usuario pausa: el proceso se detiene conservando worktree y `harness_session` | F3 |
| `running` | `failed` | El proceso terminó sin éxito o murió, o se agotó `budget.max_duration`; el worktree se conserva para post-mortem | F1 |
| `running` | `cancelled` | El usuario cancela: se termina el Job Object (DSP-07) | F1 |
| `blocked` | `running` | Evidencia de desbloqueo | F3 |
| `blocked` | `paused` | El usuario pausa | F3 |
| `blocked` | `failed` | Venció el timeout de bloqueo | F3 |
| `blocked` | `cancelled` | El usuario cancela | F3 |
| `paused` | `running` | El usuario reanuda y hay un proceso vivo (reanudado por `harness_session` si HDL-01 lo permite; si no, relanzado con el briefing y una enmienda que lo dice) | F3 |
| `paused` | `cancelled` | El usuario cancela | F3 |
| `verifying` | `review` | Todos los checks terminaron (`Passed` o `Unavailable` explícito) sobre `snapshot.tree`; frontera, integridad y conflicto previsto evaluados | F1 |
| `verifying` | `failed` | Un check terminó `Failed` (incluido timeout) | F1 |
| `verifying` | `cancelled` | El usuario cancela; se terminan los checks en curso | F1 |
| `review` | `verifying` | El árbol cambió después de verificar (VER-07) o el usuario pide re-verificar | F3 |
| `review` | `running` | El usuario pide una corrección: enmienda versionada al briefing, nueva ronda en el mismo worktree, dentro de `budget.max_rounds` (REV-10) | F3 |
| `review` | `delivered` | El usuario acepta la rama sin merge de Aether; la puerta de revisión está abierta (§4.4) | F1 |
| `review` | `merged` | Aprobación explícita registrada + merge correcto sobre árbol limpio (MRG) | F4 |
| `review` | `rejected` | El usuario rechaza | F1 |

**Reglas:**

- Ninguna transición ocurre sin escribir un `mission_event` con `from`, `to`, `reason`, `evidence` y `ts`, en la **misma transacción** que actualiza `missions.status`. La UI y la auditoría leen de ahí, no del estado en memoria.
- La función de transición es pura (MSN-03) y conoce todas las filas de esta tabla desde F1. La columna "Fase" indica cuándo existe la funcionalidad que **dispara** la transición, no cuándo existe la transición.
- Cancelar está permitido desde cualquier estado no terminal salvo `review`, donde la salida equivalente es `rejected`.
- `running → verifying` nunca se dispara por un mensaje del agente ("he terminado"): solo por el fin del proceso con su código de salida.
- Tras reiniciar la app (MSN-06): `preparing` pasa a `failed` deshaciendo lo creado; `running` y `blocked` se reconcilian con el host (proceso vivo: sigue; proceso terminado con resultado registrado: se aplica la transición que corresponda; perdido: `failed` con motivo `proceso perdido durante el reinicio`); `verifying` relanza sus checks sobre el mismo snapshot y lo registra como evento, sin cambiar de estado.

### 4.3 Briefing

El briefing es el contrato entre Aether y el agente. No es un prompt largo: es una estructura.

```rust
pub struct Briefing {
    pub version: u32,                   // sube con cada enmienda; las anteriores quedan en mission_events
    pub objective: String,              // qué debe funcionar al terminar
    pub acceptance: Vec<String>,        // criterios comprobables
    pub allowed_paths: Vec<PathGlob>,   // frontera de edición
    pub read_only_paths: Vec<PathGlob>, // se puede leer, no escribir
    pub verification: Vec<VerifyStep>,  // comandos que Aether ejecutará después
    pub constraints: Vec<String>,       // dependencias, estilo, no tocar X
    pub contracts: Vec<String>,         // tipos/interfaces acordados con otras misiones
    pub report_path: String,            // "AETHER_REPORT.md": dónde escribe el agente su informe
    pub budget: Budget,
}

pub struct Budget {
    pub max_duration_s: u64,            // límite de la ronda del agente; al vencer, running → failed
    pub max_rounds: u32,                // rondas del agente dentro de la misión (incluida la primera)
    pub max_attempts: u32,              // intentos en la cadena de reintentos (incluida la misión original)
    pub est_cost: Option<String>,       // estimación con fuente, o None = sin datos
}
```

**Reglas:**

- `acceptance` debe ser **verificable**. "Que quede bonito" no vale; "el endpoint `/login` devuelve 200 con credenciales válidas" sí.
- `allowed_paths` es una **restricción comprobada en el diff** (REV-02) y, donde el harness lo permite, **impuesta antes de escribir** (DSP-10). Nunca es solo una sugerencia en el prompt.
- `verification` lo ejecuta **Aether**, no el agente. Si un paso no se puede ejecutar, la misión no pasa a `review`.
- `contracts` existe para misiones paralelas que comparten tipos. Si no hay contratos, se declara vacío explícitamente.
- `budget` es obligatorio. Sin presupuesto, una misión puede vivir para siempre.
- Los ficheros del briefing y del informe (`AETHER.md`, `AETHER_REPORT.md`) nunca entran en la rama entregada (ISO-03).

### 4.4 MissionCheck, IntegrityReport y puerta de revisión

```rust
pub struct MissionCheck {
    pub id: String,
    pub kind: CheckKind,          // Tests, Build, Lint, Typecheck, Custom, Manual
    pub command: String,          // exacto, reproducible
    pub cwd: PathBuf,             // dentro del worktree
    pub tree: String,             // hash del tree verificado (= snapshot.tree)
    pub status: CheckStatus,      // Pending, Running, Passed, Failed, Skipped, Unavailable
    pub exit_code: Option<i32>,
    pub started_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub test_count: Option<u32>,  // tests ejecutados si la salida del runner lo permite; None = sin datos
    pub output_excerpt: String,   // acotado, sin secretos
    pub reason: Option<String>,   // por qué se saltó, falló o no se pudo ejecutar
}

pub struct IntegrityReport {
    pub boundary_violations: Vec<String>,          // rutas del diff fuera de allowed_paths
    pub verification_added: Vec<String>,           // tests o ficheros de verificación nuevos (informativo)
    pub verification_modified: Vec<String>,        // tests, scripts, manifiestos o build.rs modificados o borrados
    pub test_count_base: Option<u32>,              // conteo en commit_base, si se midió
    pub test_count_snapshot: Option<u32>,          // conteo en el snapshot
    pub refs_changed: Vec<RefChange>,              // refs distintas de la rama de la misión, con atribución
    pub config_changed: bool,                      // .git/config o config de worktree
    pub hooks_changed: Vec<String>,                // ficheros de .git/hooks añadidos, cambiados o borrados
    pub main_tree_changes: Vec<PathChange>,        // cambios en el árbol principal durante la misión, con atribución
    pub aether_files_removed: Vec<String>,         // AETHER.md / AETHER_REPORT.md que el agente commiteó y el snapshot quitó
    pub merge_conflicts: Option<Vec<String>>,      // REV-09; None = no evaluado o Unavailable
}

pub enum Attribution { Mission(Evidence), Unattributed } // Evidence = ids de eventos de la sesión de la misión

pub struct RefChange { pub refname: String, pub before: Option<String>, pub after: Option<String>, pub attribution: Attribution }
pub struct PathChange { pub path: String, pub attribution: Attribution }

pub struct GitBaseline {
    pub refs: Vec<(String, String)>,         // refname, objectname
    pub config_hash: String,
    pub hooks: Vec<(String, String)>,        // fichero, hash
    pub main_tree_status: Vec<String>,       // salida de git status --porcelain=v1 -z, por entrada
    pub test_count_base: Option<u32>,
}

pub struct Snapshot { pub round: u32, pub commit: String, pub tree: String, pub created_at: u64 }
```

**Regla de `Passed`:** requiere `exit_code == 0`, que el comando se haya ejecutado dentro del worktree de la misión y que `tree` sea el `snapshot.tree` vigente. `Unavailable` es un estado legítimo y visible ("no hay comando de test configurado"), nunca un `Passed` silencioso.

**Puerta de revisión.** Una misión en `review` se puede **ver siempre**, pero solo se puede **aceptar** (`delivered`) o **integrar** (`merged`) si se cumple todo lo siguiente, o si el usuario aprueba explícitamente cada excepción y queda auditado:

1. `boundary_violations` vacío (o escalada aprobada, REV-03).
2. Ningún `refs_changed`, `main_tree_changes` atribuido a la misión, ningún `hooks_changed` y `config_changed == false`.
3. Para `merged` (F4): `merge_conflicts` vacío y árbol destino limpio (MRG-08).

Lo **no atribuible** (por ejemplo, la rama `main` cambió durante la misión y Aether no puede saber si fue el usuario) se muestra como aviso con el copy de §7.2 y no bloquea. `verification_modified` y un conteo de tests menor que el de la base no bloquean, pero el resumen nunca dice "verificado" sin matiz (REV-06).

### 4.5 Overlap (solapamiento entre misiones)

Sustituye a `PathLease` (los leases con TTL se recortaron, §5.9). Con worktrees, dos misiones no se pisan los archivos en disco; lo que importa es si sus ramas chocarán al integrarse. Eso se demuestra con evidencia, no con reservas.

```rust
pub struct Overlap {
    pub id: String,
    pub mission_id: MissionId,
    pub with: OverlapWith,        // Mission(MissionId) | TargetBranch(String) | Session(String)
    pub kind: OverlapKind,        // Declared (fronteras que se cruzan) | Touched (rutas de diff comunes) | Conflict (merge-tree)
    pub paths: Vec<String>,
    pub evidence: String,         // globs que se cruzan, o comando git y salida acotada
    pub evaluated_at: u64,
    pub overridden: Option<String>, // id de auditoría si el usuario lo aceptó
}
```

**Reglas:**

- `Declared` y `Touched` avisan y nunca bloquean.
- `Conflict` bloquea la integración (F4) y se muestra en la revisión desde F1 frente a la rama destino (REV-09). Se puede aceptar con override auditado (OVL-03).
- Se recalcula al entrar en `review`, cuando la rama destino avanza y cuando otra misión activa crea un snapshot nuevo.
- No hay TTL, ni locks, ni deadlocks posibles: nada se reserva.

### 4.6 UsageSample y UsageForecast

```rust
pub struct UsageSample {
    pub provider: Provider,        // Claude, Codex, OpenCode, Antigravity, Local
    pub window: UsageWindow,       // Session5h, Weekly, Monthly, Unknown
    pub used: Option<f64>,         // 0.0–1.0, None = desconocido
    pub limit: Option<f64>,
    pub source: UsageSource,       // ProviderApi, LocalEstimate, Manual, Unknown
    pub confidence: Confidence,    // High, Medium, Low, None
    pub sampled_at: u64,
    pub resets_at: Option<u64>,
    pub note: Option<String>,      // "el proveedor no reporta esta ventana"
}

pub struct UsageForecast {
    pub provider: Provider,
    pub window: UsageWindow,
    pub remaining: Option<f64>,
    pub burn_rate_per_hour: Option<f64>,
    pub projected_exhaustion: Option<u64>,
    pub confidence: Confidence,
    pub basis: String,             // "3 muestras en la ventana" o "sin histórico"
}
```

**Regla:** ningún `f64` de uso se muestra sin `source`, `confidence` y `sampled_at`. Un `None` se muestra como `sin datos`, nunca como `0`.

### 4.7 Correlación

```rust
pub struct CorrelationState {
    pub related_missions: Vec<MissionId>,
    pub overlaps: Vec<Overlap>,         // §4.5
    pub alerts: Vec<AlertRef>,          // alertas del monitor ligadas a esta misión
    pub last_evaluated_at: u64,
}
```

**Regla:** la correlación se evalúa en dos momentos: al planificar (fronteras declaradas) y al verificar (diff real y `git merge-tree`). Nunca se afirma una colisión sin diff o sin conflicto calculado.

### 4.8 Relación entre entidades

```
Project (raíz git)
  └── Mission (N)
        ├── Workspace (1)       → worktree + rama + commit base + rama destino
        ├── Briefing (1..N)     → versiones; la vigente en la misión
        ├── Session (0..1)      → proceso del agente en el host (headless o ConPTY)
        ├── GitBaseline (0..1)  → foto del repo antes de lanzar
        ├── Snapshot (0..N)     → uno por ronda; el vigente en la misión
        ├── Check (0..N)        → ligados a un snapshot
        ├── IntegrityReport (0..1)
        ├── Overlap (0..N)
        ├── Correlation (1)
        └── MissionEvent (0..N) → historial inmutable
```

**Regla de oro:** si un dato no se puede reconstruir desde `MissionEvent` + `Check` + `Snapshot` + `DiffSummary`, entonces no es un hecho: es una interpretación. Las interpretaciones se etiquetan como tales.

### 4.9 Baseline, snapshot e integridad (procedimiento)

Este es el procedimiento exacto que implementan WKT-10, VER-09, VER-10, ISO-01..04 y REV-09. Todas las órdenes git se ejecutan con el `Runner` endurecido de `workspace.rs`, sin shell, con argumentos separados.

**1. Baseline (al preparar, antes de lanzar el agente).** Aether registra en `mission_events`:

- `commit_base` y `target_branch`.
- Refs: `git for-each-ref --format=%(refname) %(objectname)` (incluye `refs/stash`, ramas, tags y remotas).
- Hash del contenido de `.git/config` y, si existe, de la config del worktree.
- Lista de `.git/hooks` (sin `*.sample`) con el hash de cada fichero.
- Estado del árbol principal: `git status --porcelain=v1 -z` ejecutado en la raíz del usuario.
- Conteo de tests en `commit_base`, si ya se conoce para el proyecto (MEM-01) o si el usuario pidió medirlo; si no, `sin datos`.

**2. Snapshot (al terminar el agente).** Solo cuando el proceso terminó **y** el Job Object de la misión no tiene procesos vivos (si quedan, Aether termina el job y lo registra):

1. En el worktree, quitar del índice los ficheros de Aether si el agente los commiteó o los añadió: `git rm --cached --ignore-unmatch -- AETHER.md AETHER_REPORT.md`. Si estaban en algún commit del agente, se anota en `aether_files_removed`.
2. Añadir el resto: `git add -A -- . ":(exclude)AETHER.md" ":(exclude)AETHER_REPORT.md"`.
3. Si hay cambios, commitear con la identidad git del usuario (WKT-01 garantiza que existe; Aether nunca inventa una) y el trailer `Aether-Mission: <id>`. Si no hay cambios y el agente tampoco commiteó nada, la misión pasa a `failed` con motivo `sin cambios`.
4. Registrar `snapshot.commit` y `snapshot.tree` (`git rev-parse HEAD` y `HEAD^{tree}`).

**3. Verificación (VER-01, VER-09).** Cada check se ejecuta con `cwd = worktree`, dentro de un Job Object propio, con timeout. Antes y después de cada check se comprueba que `HEAD == snapshot.commit` y que el árbol rastreado está limpio. Si un check modifica ficheros rastreados, queda `Failed` con motivo `el check modificó el árbol`. Los artefactos ignorados por `.gitignore` no cuentan.

**4. Integridad (VER-10, ISO-01..04).** Se repite la foto del paso 1 y se compara:

- Refs: cualquier ref distinta de `refs/heads/aether/<slug>` que cambió, apareció o desapareció entra en `refs_changed`. Es **atribuible** a la misión si los eventos de la propia sesión (hooks o transcripción del harness, por `harness_session`) muestran la orden git que la cambió; si no, es `Unattributed`.
- Árbol principal: rutas que cambiaron respecto al estado registrado. Son atribuibles si los eventos de la sesión de la misión muestran una escritura en esa ruta absoluta.
- Config y hooks: cualquier diferencia de hash.
- Verificación: las rutas del diff `commit_base..snapshot` se clasifican con la lista de rutas de verificación de VER-10.

**5. Conflicto previsto (REV-09).** `git merge-tree --write-tree --name-only --messages <target_branch> <snapshot.commit>`. Código 0: limpio. Código 1: conflicto, con la lista de ficheros. Esta orden no toca ningún árbol de trabajo, índice ni stash. Requiere git ≥ 2.38; si la versión es menor, el resultado es `Unavailable` con ese motivo.

### 4.10 Modo de ejecución del agente

```rust
pub enum ExecMode {
    Headless,     // proceso sin PTY, salida estructurada, termina solo; por defecto si ADR-09 lo confirma
    Interactive,  // TUI en ConPTY; el usuario puede adjuntarse; el fin se detecta por evidencia del harness
}
```

**Por qué headless es la opción recomendada (a confirmar en F0 con HDL-01..05):** da salida estructurada para el progreso (DSP-02), un código de salida como evidencia de fin (§4.2), el uso reportado por el propio harness (QTA-16) y no abre diálogos interactivos (confianza en carpeta nueva, preguntas de permiso). Lo que exige: decidir el modo de permisos de cada harness (HDL-02), lanzarlo desde el host persistente para que sobreviva al cierre de la UI (HDL-04) y aceptar que no hay terminal a la que adjuntarse. `Interactive` queda como opción por misión si F0 demuestra que un harness no tiene modo headless usable.

---

## 5. Requisitos por fase

Cada requisito tiene: **ID**, **qué**, **criterio de aceptación**, **evidencia** y **trampa** (la forma más común de fingir que está hecho). Los IDs son estables: un requisito que cambia de fase conserva su ID; uno nuevo recibe el siguiente libre de su familia. Los recortados y fusionados están en §5.9.

---

### F0 — Decisiones con datos

**Objetivo:** decidir con evidencia lo que F1 necesita: dónde y cómo viven los worktrees en Windows, qué cuesta construir y verificar en ellos, qué comparten con el repo y cómo se ejecuta cada agente sin intervención.

**Por qué primero:** sin estos datos, el despacho se diseña sobre suposiciones. Lo que no bloquea a F1 salió de esta fase: el inventario de cuota va a F5 y la latencia del turno a la pista transversal. `docs/adapters.md` ya existe gracias a la capa de observación.

#### WKT — Viabilidad de worktrees

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **WKT-00** | Prueba de `git worktree` en Windows | Un script crea worktree, rama y commit, y lo elimina, en este repo (`agent-radar`) y en un repo de prueba, en la ubicación de ADR-01; funciona con rutas con espacios y con rutas largas; documenta si hace falta `core.longpaths` y comprueba que git es ≥ 2.38 (lo exige REV-09) | Script + salida | Probarlo solo en un repo limpio |
| **WKT-01** | Requisito de commit base e identidad | Se documenta y prueba qué pasa si el repo no tiene commit o no hay identidad de git (el snapshot de §4.9 la necesita) | Test de fallo + mensaje de UI | Asumir que siempre hay commit |
| **WKT-02** | Coste de crear, construir, verificar y limpiar | En este repo: duración de `git worktree add`, del primer `cargo test` y de `node --test`, de la limpieza, y disco ocupado; con `CARGO_TARGET_DIR` propio por worktree y compartido por repo; con dos builds a la vez sobre el target compartido (deben esperar por el lock de Cargo, no corromperse) | Números + script en el informe | Medir solo `git worktree add` |
| **WKT-03** | Worktree en unidad distinta | Probar worktree en otra unidad o ruta con permisos restringidos | Resultado documentado | Ignorar el caso |
| **WKT-04** | Limpieza con archivos abiertos | `git worktree remove` mientras un proceso mantiene abierto un fichero del worktree (también con antivirus o indexador activos). Se documenta el error y la estrategia: terminar el Job Object, reintentar y, si sigue fallando, limpieza diferida registrada y visible. `--force` solo si no hay cambios sin entregar | Script + salida | Probar solo con el árbol cerrado |
| **WKT-05** | Inventario de lo compartido | Un script demuestra qué operaciones hechas dentro de un worktree afectan al repo principal (mover otra rama, `stash`, `git config`, ficheros en `.git/hooks`, tags, `push`) y cuáles fallan (checkout de una rama activa en otro worktree). Es la entrada de ISO-01..04 y DSP-10 | Script + tabla | Suponer que el worktree aísla el `.git` |

**Salida WKT:** `docs/worktree-feasibility.md` con la decisión escrita "viable / viable con condiciones / no viable" y sus condiciones; confirma ADR-01 y decide ADR-11.

#### HDL — Modo de ejecución del agente

**Precondición:** lanzar un agente real consume cuota y requiere autorización explícita del usuario para cada harness. Sin autorización, el requisito queda `bloqueado` con ese motivo; no se sustituye por flags copiados de memoria.

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **HDL-01** | Inventario headless por harness | Para Claude Code, Codex, OpenCode, Gentle Shell/Pi y Antigravity: orden no interactiva, formato de salida estructurada, semántica del código de salida, cómo reporta uso o coste, cómo recibe el briefing (argumento, stdin o fichero), si permite reanudar una sesión por id y qué versión se probó. Un harness sin modo headless usable se declara `no disponible` | `docs/headless-agents.md` + salida real por harness | Copiar flags de memoria sin ejecutarlos |
| **HDL-02** | Permisos en headless | Qué modo de permisos permite trabajar dentro del worktree sin preguntas, y qué pasa cuando el agente necesita un permiso no concedido (falla, se cuelga o sale con código). Decide si `blocked` por permiso es observable en headless (MSN-11) | Tabla + salida | Usar el modo que salta todos los permisos sin documentarlo ni decidirlo con el usuario |
| **HDL-03** | Prevención de frontera | Por harness: si puede impedir **antes de que ocurran** las escrituras fuera de `allowed_paths` y las órdenes git peligrosas (Claude Code: hook `PreToolUse` que deniega; otros: sandbox o reglas de permisos, si existen), mediante configuración **por invocación** y sin tocar la configuración global del usuario. Resultado por harness: `prevención` o `solo detección` | Prueba con una escritura fuera de frontera denegada | Declarar prevención sin la prueba |
| **HDL-04** | Integración con el host persistente | El host de terminales lanza un proceso sin PTY (tuberías), dentro de un Job Object, que sobrevive al cierre de la UI (I2), y la app reabierta puede leer su salida estructurada y su código de salida | Prueba con un agente falso + cierre de UI | Lanzar el proceso como hijo de la app Tauri, que muere al cerrar la UI |
| **HDL-05** | Diálogos de primera ejecución | Por harness: si al abrir una carpeta nueva (cada worktree lo es) pide confianza, login o actualización, y cómo se evita en headless sin cambiar en silencio la configuración del usuario. Hoy `deliver_later` (`aether.rs`) ya detecta este tipo de pregunta en modo interactivo y se detiene | Tabla + salida | Aceptar la confianza editando la config del usuario sin decírselo |
| **MET-05** | Medir el arranque de agente | Tiempo desde el lanzamiento hasta la primera salida del agente, en headless y en interactivo | Log + informe | Medir solo el `spawn` |

**Salida HDL:** `docs/headless-agents.md` con HDL-01..05 y MET-05; decide ADR-02, ADR-09 y ADR-10.

#### F0 — Entregables y puerta de salida

- `docs/worktree-feasibility.md` (WKT-00..05).
- `docs/headless-agents.md` (HDL-01..05, MET-05).
- Scripts reproducibles en `scripts/` para cada prueba.
- ADR-01, ADR-02, ADR-03, ADR-09, ADR-10 y ADR-11 decididos y registrados en el tracker (§11.3).

**No se pasa a F1 hasta que los dos documentos existan, estén enlazados desde el tracker y esas seis decisiones estén escritas.**

---

### F1 — Misión mínima de punta a punta

**Objetivo:** que una misión real recorra el ciclo completo con evidencia real.

- **Alcance estrecho:** un harness (ADR-02), una misión activa a la vez, ejecución según ADR-09, sin cola visible, sin pausa, sin reintentos ni rondas de corrección, sin merge en la app. La salida es una **rama entregada**.
- **Rigor completo:** máquina de estados entera, snapshot, verificación independiente, integridad de la verificación y del almacén git, frontera, conflicto previsto, reconciliación tras reinicio y cancelación desde cualquier estado.

**Por qué ahora:** valida la hipótesis de despacho con el menor alcance posible. Cada fase posterior amplía una pieza que ya funciona, en vez de construir piezas que nunca se probaron juntas.

**Camino feliz que F1 debe cumplir:**

1. El usuario pide algo en el chat → AETHER crea una misión `draft` con un briefing propuesto (MSN-07).
2. El usuario ve y edita el briefing (BRF-07) y confirma → `queued` → `preparing`.
3. Aether crea worktree y rama (WKT-10), registra la baseline (§4.9), escribe `AETHER.md` (BRF-08) y lanza el agente (DSP-09) con prevención de frontera donde exista (DSP-10) → `running`.
4. El agente termina → Aether crea el snapshot (VER-09) → `verifying`.
5. Aether ejecuta los checks sobre el snapshot (VER-01..06) y calcula la integridad (VER-10, ISO-01..04), el diff y la frontera (REV-01, REV-02) y el conflicto previsto (REV-09) → `review`.
6. El usuario revisa el diff (REV-04) y acepta → `delivered` (REV-08), o rechaza → `rejected` (MRG-06).

#### MSN — Entidad, ciclo de vida y UI mínima

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **MSN-01** | Tabla `missions` y versión de esquema | Se introduce el mecanismo de migraciones versionadas (`PRAGMA user_version`; la versión 1 declara las seis tablas actuales sin cambios) y una migración crea `missions` con los campos de §6.3 e índices por `status` y `project_root` | Migración + test de esquema + test sobre una base existente sin versión | Guardar la misión como JSON en `aether_turns` |
| **MSN-02** | Tabla `mission_events` | Cada transición escribe una fila inmutable con `from`, `to`, `reason`, `evidence` y `ts`, en la misma transacción que actualiza el estado | Test: una transición inválida se rechaza y no escribe fila | Actualizar solo `missions.status` |
| **MSN-03** | Máquina de estados | Función pura con la tabla completa de §4.2 (todas las fases); las transiciones inválidas devuelven error tipado | Tests de todas las transiciones válidas e inválidas | `match` disperso por el código |
| **MSN-04** | Crear misión | Comando `mission_create` valida título, intención, proyecto y briefing mínimo | Test de creación + errores | Crear desde la UI sin validar |
| **MSN-05** | Cancelar | `mission_cancel` desde cualquier estado no terminal salvo `review`: termina el Job Object, deja worktree y rama en estado conocido (WKT-13), audita y escribe evento | Un test por estado de origen | Cancelar solo en `running` |
| **MSN-06** | Recuperación tras reinicio | Al arrancar, las misiones no terminales se reconcilian según las reglas de §4.2 | Test de arranque con base sembrada, un caso por estado | Dejar todo en `running` para siempre |
| **MSN-07** | Misión desde una petición | `aether_say` puede producir una misión `draft` con un briefing propuesto cuando la intención es ejecutable, sin lanzarla. La herramienta nueva se añade en los tres sitios de §3.4 | Test de intención → draft + test de herramienta desconocida | Lanzar directamente sin confirmación |
| **MSN-10** | Estado derivado de evidencia | `running` requiere proceso vivo registrado; `verifying` requiere snapshot; `review` requiere checks terminados y diff | Tests por estado con datos incompletos | Deducir del último mensaje del agente |
| **MSN-20** | Panel de misiones (mínimo) | Una tarjeta por misión: título, proyecto, rama, estado, checks, integridad y acciones (ver briefing, cancelar, revisar, aceptar, rechazar) | Captura + test DOM | Una lista de texto sin estado |
| **MSN-23** | Estado vacío | Sin misiones, la vista explica qué es una misión y cómo crear una | Captura | Una pantalla en blanco |
| **MSN-24** | Accesibilidad | Cada estado tiene texto, no solo color; `aria-live` anuncia cambios de estado | Test de atributos | Solo un punto de color |

#### WKT — Worktree y rama

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **WKT-10** | Crear worktree por misión | `mission_prepare` crea el worktree en la ubicación de ADR-01 (`<repo-parent>/<repo-name>-worktrees/<slug>`, salvo configuración), con rama `aether/<slug>-<shortid>` desde `commit_base`, y registra la baseline de §4.9 | Test de integración con repo temporal | Crear una carpeta y llamarla worktree |
| **WKT-11** | Validar repo | Si no es repo o no hay commit, error claro y la misión no pasa de `draft`. Si el árbol principal tiene cambios sin commitear, se avisa de que la misión parte de `commit_base` sin ellos | Tests de cada caso | Fallar con un error genérico de git |
| **WKT-12** | Nombre seguro | El slug se sanea: sin espacios, sin caracteres inválidos en Windows, sin colisiones, longitud acotada | Tests de nombres adversos | Usar el título tal cual |
| **WKT-13** | Registro y limpieza | El worktree se registra en la misión; al cancelar, rechazar o entregar se elimina con `git worktree remove` aplicando la estrategia de WKT-04. La rama se borra sola solo si no tiene commits propios; con commits, solo con confirmación explícita (§8.2) | Test de limpieza + test con fichero abierto | Dejar worktrees para siempre |
| **WKT-16** | Aislamiento declarado | La UI y el briefing dicen "aislado en su rama", nunca "sandbox"; un texto explica qué NO aísla, incluido el almacén git compartido | Test de copy | Prometer seguridad que no existe |

#### BRF — Briefing

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **BRF-01** | Estructura de briefing | Existe `Briefing` serializable con todos los campos de §4.3, versionado y con validación | Tests de validación | Un string concatenado |
| **BRF-02** | Objetivo y criterios | La misión exige al menos un criterio de aceptación verificable; sin él, no pasa de `draft` | Test de briefing vacío | Aceptar "hazlo bien" |
| **BRF-03** | Frontera de rutas | `allowed_paths` y `read_only_paths` se validan contra el repo y se escriben en el briefing | Test con rutas fuera del repo | Aceptar `../` |
| **BRF-04** | Verificación declarada | El briefing incluye los comandos que Aether ejecutará después; se validan contra el allowlist de ADR-03 | Test de comando no permitido | Dejar que el agente elija el comando |
| **BRF-05** | Presupuesto | `budget` incluye `max_duration_s`, `max_rounds` y `max_attempts`. En F1 se aplica `max_duration_s` (al vencer, `running → failed`); los otros dos se aplican desde F3 | Test de timeout con agente falso | Ignorar el presupuesto |
| **BRF-07** | Briefing visible | El usuario puede ver y editar el briefing antes de lanzar; cada edición sube `version` y queda en `mission_events` | Test de edición + auditoría | Lanzar con un briefing invisible |
| **BRF-08** | Briefing ejecutable | El briefing se escribe como `AETHER.md` en la raíz del worktree (§6.4) y se pasa al agente según HDL-01; nunca llega a la rama entregada (ISO-03) | Test de fichero generado | Solo pasarlo por stdin y perderlo |

#### DSP — Despacho sin bloqueo

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **DSP-01** | Lanzamiento asíncrono | `mission_start` devuelve en < 500 ms con `mission_id`; el trabajo continúa en segundo plano | Test de latencia con agente falso lento | Bloquear el comando hasta que termine |
| **DSP-02** | Progreso en vivo | La UI recibe `mission://event` y `mission://output` con estado, paso y salida resumida de la salida estructurada del agente | Test de eventos | Solo un spinner |
| **DSP-03** | Primer acuse | El usuario ve "misión creada" en < 2 s aunque el agente tarde en arrancar | Medición + test | Esperar al primer output |
| **DSP-05** | Asociación sesión-misión | La ejecución se vincula a la misión y sobrevive al reinicio de la UI | Test de reconciliación | Solo en memoria |
| **DSP-07** | Cancelación real | Cancelar termina el Job Object de la misión y se comprueba que no queda ningún proceso. Si la asignación al job falla al lanzar, la misión no arranca (`preparing → failed`) y la UI lo dice; para sesiones normales, el host deja de ocultar ese fallo y la sesión muestra un aviso (I9). Absorbe REC-07 | Test con proceso hijo + test de asignación fallida | `kill` al padre y dejar huérfanos; arrancar sin job en silencio |
| **DSP-08** | Sin secuestro | La terminal del usuario no se bloquea ni se limpia al despachar | Prueba manual + test de UI | Reutilizar la terminal activa |
| **DSP-09** | Ejecución según ADR-09 | El agente corre en el modo de ADR-09 a través del host persistente (HDL-04), con `cwd` = worktree, dentro de un Job Object, con el briefing según HDL-01 y el modo de permisos de HDL-02. El entorno del proceso no incluye credenciales propias de AETHER. El resultado final del harness (código de salida, uso reportado) queda como evidencia en `mission_events` | Test con agente falso headless + test del entorno | Lanzar el TUI y teclear el briefing como hace hoy `start_agent` |
| **DSP-10** | Prevención de frontera | Donde HDL-03 confirmó prevención, la invocación de la misión deniega antes de que ocurran: escrituras fuera de `allowed_paths` o dentro de `.git/**`, y órdenes git que cambian de rama, mueven o borran otras ramas o tocan stash, config, hooks o remotos (incluido `push`). Cada denegación es un `mission_event`. Donde no hay prevención, la tarjeta de la misión dice `solo detección` | Test con una escritura y una orden git denegadas | Confiar en que el agente lea `AETHER.md` |

#### VER — Verificación independiente

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **VER-01** | Ejecutar checks en el worktree | Aether ejecuta cada `VerifyStep` con `cwd` = worktree sobre el snapshot vigente (VER-09), dentro de un Job Object, y captura código de salida, duración y extracto de salida | Test de integración con repo temporal | Leer la salida que el agente dice que produjo |
| **VER-02** | Allowlist de comandos | Solo se ejecutan comandos declarados y permitidos por ADR-03; nada de shell libre desde el briefing | Test de comando inyectado | `sh -c` con el briefing entero |
| **VER-03** | Timeout por check | Cada check tiene timeout; al vencer, `Failed` con motivo `timeout`, no `Pending` eterno | Test con comando que duerme | Esperar indefinidamente |
| **VER-04** | Salida acotada y sin secretos | El extracto se trunca y se redactan variables de entorno y tokens (reutiliza `assistant::redact`) | Test de redacción | Guardar la salida completa |
| **VER-05** | Estado `Unavailable` | Si no hay comando de test, el check es `Unavailable` y la misión puede ir a `review` con advertencia explícita | Test sin tests | Marcar `Passed` sin ejecutar |
| **VER-06** | Verificación reproducible | Se guardan el comando exacto, el commit y el tree verificados y la duración, para poder repetirla | Test de reproducibilidad | Guardar solo "tests ok" |
| **VER-09** | Snapshot | Aplica los pasos 2 y 3 de §4.9: el snapshot solo existe con el agente terminado y su Job Object vacío; los checks comprueban `HEAD` y el árbol antes y después | Tests con agente falso que deja cambios sin commitear (entran), que commitea `AETHER.md` (sale) y que deja un proceso hijo vivo (el job se termina antes del snapshot) | Verificar el árbol vivo mientras el agente sigue corriendo |
| **VER-10** | Integridad de la verificación | Las rutas del diff se clasifican contra la lista de verificación: tests (`tests/**`, `**/*.test.*`, `**/*_test.*`, `**/test_*.py`), manifiestos y scripts (`package.json`, `Cargo.toml`, `build.rs`, `pyproject.toml`, `pytest.ini`, `.cargo/config.toml`), configuración de CI y cualquier fichero que los comandos del briefing referencien. Añadidos → `verification_added`; modificados o borrados → `verification_modified`. Si la salida del runner lo permite, se compara el número de tests con la base. Todo se muestra en la revisión con el copy de §7.2 | Tests con agente falso que borra un test y otro que cambia el script `test` | Mirar solo el código de salida |

#### REV — Revisión, frontera y entrega

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **REV-01** | Diff estructurado | `mission_diff` devuelve, para `commit_base..snapshot`, ficheros añadidos, eliminados, renombrados y binarios, con un resumen por fichero | Test con diff sintético | Devolver `git diff` en crudo |
| **REV-02** | Frontera comprobada | Se comparan las rutas del diff con `allowed_paths`; cualquier violación cierra la puerta de revisión (§4.4) hasta que el usuario la apruebe explícitamente con auditoría (`mission_override`) | Test con fichero fuera de frontera | Confiar en el prompt |
| **REV-04** | Diff legible | La UI muestra el diff por fichero con contexto, sin volcar miles de líneas | Captura + test DOM | Un `<pre>` gigante |
| **REV-05** | Archivos sensibles | `.env`, claves, tokens y binarios grandes se marcan y no se muestran por defecto | Test de detección | Mostrarlos tal cual |
| **REV-06** | Resumen honesto | El resumen distingue "hecho y verificado", "hecho y verificado con tests modificados por el agente", "hecho sin verificar" y "no hecho" | Test de copy | Decir "completado" siempre |
| **REV-07** | Revisión del usuario | Se registra quién aceptó o rechazó, cuándo y sobre qué snapshot | Auditoría | Aprobar sin dejar rastro |
| **REV-08** | Entrega de rama | `review → delivered`: con la puerta abierta, el usuario acepta; Aether conserva la rama, elimina el worktree (WKT-13), registra la aprobación (REV-07) y muestra la orden de integración sugerida. No ejecuta ningún merge ni toca el árbol del usuario | Test de entrega + comprobación de que el árbol principal no cambió | Mergear "para ahorrar un paso" |
| **REV-09** | Conflicto previsto | Paso 5 de §4.9 contra la rama destino. En F1 informa en la revisión (la integración la hace el usuario); en F4 bloquea el merge. Se recalcula si la rama destino avanza antes de aceptar. Sustituye a MRG-03 | Test con conflicto sintético + comprobación de que árbol, índice y stash siguen intactos | `git merge --no-commit` en el árbol del usuario |
| **MRG-06** | Rechazo | Rechazar deja la rama y el worktree en un estado conocido; el usuario decide si se conservan o se borran | Test de rechazo | Borrar sin preguntar |

#### ISO — Integridad del almacén git compartido

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **ISO-01** | Refs | Foto de refs antes y después (§4.9, incluye `refs/stash`); todo cambio fuera de la rama de la misión se registra con atribución. Atribuible → cierra la puerta; no atribuible → aviso | Tests con agente falso que mueve otra rama y otro que hace `git stash` | Comparar solo la rama de la misión |
| **ISO-02** | Árbol principal | Estado del árbol principal antes y después, más escrituras atribuibles por eventos de la sesión de la misión. Atribuible → cierra la puerta; no atribuible → aviso | Test con agente falso que escribe en una ruta absoluta del árbol principal | Asumir que nada cambió porque el agente corría en otra carpeta |
| **ISO-03** | Ficheros de Aether fuera de la entrega | `AETHER.md` y `AETHER_REPORT.md` nunca están en `snapshot.tree` ni en el diff entregado; si el agente los commiteó, el snapshot los quita y queda un evento | Test con agente falso que hace `git add -A` y commitea | Confiar en que el agente no los commitee |
| **ISO-04** | Config y hooks | Hash de config y lista de hooks antes y después; cualquier cambio cierra la puerta hasta aprobación explícita, porque un hook nuevo se ejecutaría en el próximo commit del usuario | Test con agente falso que instala un hook | Ignorar `.git/hooks` porque "no es código del proyecto" |

#### MET — Medición de la misión

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **MET-06** | Duraciones por estado | Las duraciones de `preparing`, `running`, `verifying` y `review` se derivan de `mission_events` y se muestran en el resumen de la misión | Test con eventos sintéticos | Cronometrar en la UI y perderlo |

#### F1 — Puerta de salida

- Una misión real, sobre un repo del usuario, recorre `draft → queued → preparing → running → verifying → review → delivered`, y cada transición está en `mission_events`.
- Un check rojo lleva a `failed`. Un archivo fuera de frontera, un hook nuevo o una ref ajena atribuible cierran la puerta. Un test modificado por el agente queda marcado. `AETHER.md` no está en la rama entregada. Ni el árbol principal ni el stash del usuario cambiaron por Aether.
- Cancelar desde cada estado no terminal deja proceso, worktree y rama en estado conocido.
- Reiniciar la app con misiones en cada estado no hace mentir a ninguna.
- **Uso real:** el usuario completó al menos cinco misiones reales en sus propios repos. El tracker registra por misión: resultado, motivo si falló, integridad marcada y las duraciones de MET-06. Con esos datos se revisa el orden de F2–F6 antes de seguir.

---

### F2 — Radar honesto y correlación

**Objetivo:** que Aether vea también lo que no lanzó, que diga cuándo no ve, y que una los puntos entre sesiones. Esta es la ventaja que ningún cockpit nativo puede copiar (P5).

**Por qué ahora:** la capa pasiva ya existe (`odd/tasks/aether-observation.md`, `docs/adapters.md`, `source_coverage`). Falta hacerla visible en runtime, decir lo que no se ve y correlacionar. Va justo después de F1 porque la hipótesis de despacho ya está validada y el resto del producto se apoya en esta capa.

#### OBS / RAD — Radar honesto

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **OBS-01** | Inventario de adapters | `docs/adapters.md` tiene una fila por harness y capacidad, con mecanismo, qué no puede leer y qué requiere del usuario. **Punto de partida:** la matriz ya existe (Fases 0–3 de `aether-observation`); falta comprobarla contra este criterio | Documento + tabla de cobertura | Listar solo los que funcionan y omitir los que no |
| **OBS-03** | Detección de adapter silencioso | Si un adapter que reportaba deja de hacerlo por encima de un umbral configurable, se emite una alerta `AdapterSilent` | Alerta + test con reloj simulado | Solo loguear en consola |
| **OBS-05** | Errores de lectura visibles | Un JSONL corrupto, un SSE cortado o un fichero bloqueado produce un estado visible, no una sesión vacía | Test de fichero corrupto | Ignorar el error y devolver `[]` |
| **RAD-01** | Cobertura por harness en runtime y UI | `session_list`, `source_coverage` y el modelo del mundo incluyen, por harness, `coverage: Full \| Partial \| Unavailable` con motivo y estado vivo (activo, silencioso, con error); la UI lo muestra como `completo`, `parcial` o `no disponible`. Absorbe OBS-02 | Tipo en Rust + campo en la UI + test | Devolver `Full` por defecto |
| **RAD-02** | Sesiones no observables | Si el usuario abre Cursor y no hay adapter, Aether lo dice explícitamente en el panel de cobertura | Copy + test | Silencio |
| **RAD-03** | Detección de sesión nueva | Una sesión nativa nueva aparece en < 5 s con su agente, proyecto y estado | Test de watcher | Esperar a que el usuario refresque |
| **RAD-04** | Clasificación de estado | Cada sesión tiene `working`, `waiting_permission`, `idle`, `stalled`, `done` o `unknown`, derivado de evidencia | Tests por estado | Un solo estado "activo" |
| **RAD-05** | Latido y obsolescencia | Cada sesión y cada muestra de uso llevan `last_seen_at`; la UI muestra hace cuánto se vio y pasa a `stale` por encima de un umbral. Absorbe OBS-04 | Test de reloj | Mantener "activo" para siempre |
| **RAD-06** | Alertas con contexto | Cada alerta incluye sesión, proyecto, evidencia y acción sugerida | Test de alerta | Un mensaje genérico |
| **RAD-07** | Silencio controlado | El usuario puede silenciar un tipo de alerta por sesión, con caducidad | Test de silencio | Silenciar todo globalmente |

#### COR — Correlación entre sesiones

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **COR-01** | Solapamiento de archivos | Dos sesiones activas que tocan el mismo archivo generan una alerta con evidencia (evento y ruta). Si la ruta sale de git y no de eventos, la atribución puede ser ambigua con agentes concurrentes y se dice | Test con dos sesiones | Comparar solo nombres de proyecto |
| **COR-03** | Subagente bloqueado | Un subagente esperando permiso mientras el padre cree avanzar genera alerta | Test con jerarquía | Tratar subagentes como sesiones sueltas |
| **COR-04** | Cuota sin progreso | Una sesión que consume cuota sin producir eventos de archivo ni diff por encima de un umbral genera alerta | Test con reloj simulado | Esperar a que el usuario lo note |
| **COR-05** | Falso "terminado" | Una sesión que dice terminar pero no tiene check ni diff se marca como "terminada sin verificar" | Test | Creer al agente |
| **COR-06** | Cadena de evidencia | Cada alerta de correlación enlaza a los eventos y sesiones que la justifican | Test de enlaces | Alerta sin fuente |
| **COR-07** | Sin duplicados | La misma correlación no genera diez alertas; se agrupa y se cuenta | Test de agrupación | Spam de alertas |

#### F2 — Puerta de salida

- El panel de cobertura dice la verdad por harness, incluido lo que no se puede ver, con estado vivo.
- Una sesión nueva aparece en < 5 s con estado clasificado.
- Dos sesiones tocando el mismo archivo generan una alerta con evidencia.
- Desconectar un adapter produce `AdapterSilent` y la cobertura se actualiza.
- `sin datos` se muestra donde no hay dato.

---

### F3 — Misión completa

**Objetivo:** pasar de una misión a varias, y del ciclo lineal al ciclo completo: cola, pausa, bloqueo, reintento, rondas de corrección, re-verificación, solapamientos entre misiones y huérfanos.

**Por qué ahora:** F1 demostró el ciclo con una misión y F2 dio la capa de observación sobre la que se apoya el bloqueo (`blocked`) y la correlación entre misiones.

#### MSN — Ciclo de vida completo

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **MSN-08** | Límite y cola | Máximo configurable de misiones activas; las demás quedan `queued` con posición y motivo visibles. Absorbe DSP-04 | Test de límite + test de cola + copy | Cola invisible; lanzar todas y tumbar la máquina |
| **MSN-09** | Pausar y reanudar | `mission_pause` y `mission_resume` según §4.2: pausar detiene el proceso conservando worktree y `harness_session`; reanudar relanza con reanudación por id si HDL-01 la ofrece, o con el briefing y una enmienda que lo dice. Comandos separados y auditados | Tests de cada uno | Un único `mission_update` genérico |
| **MSN-11** | Estado `blocked` | Se entra por permiso pendiente observable (HDL-02), atasco o bucle, y se sale solo con evidencia de desbloqueo o por timeout | Test con `PermissionRequest` | Marcar `blocked` y no salir nunca |
| **MSN-12** | Historial legible | La UI muestra la línea de tiempo de la misión: creada, preparada, lanzada, bloqueada, verificada, en revisión, con cada ronda y enmienda | Captura + test DOM | Mostrar solo el estado actual |
| **MSN-13** | Misión en el modelo del mundo | `WorldInput` incluye las misiones activas con estado, proyecto, rama, integridad y tiempo transcurrido | Test del prompt generado | Incluir solo el título |
| **MSN-14** | Reintento enlazado | `mission_retry` crea una misión nueva con `retry_of`, el mismo `intent` y el briefing copiado con una enmienda; se rechaza si supera `budget.max_attempts` | Test de cadena + test de agotamiento | Reabrir la misión fallida |
| **MSN-21** | Etiqueta de agente en la escena | Cada cuerpo de la galaxia se etiqueta con el **agente** y la **misión**. **Punto de partida:** las sesiones ya usan `AetherIdentity.label` (T7); falta la misión | Test de `aetherSessions()` | Tres agentes con la misma etiqueta |

#### BRF, DSP, VER y REV — Ampliaciones

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **BRF-06** | Contratos entre misiones | Si hay misiones paralelas, el briefing puede incluir contratos; si no, se declara `contracts: []` | Test de serialización | Inventar contratos |
| **DSP-06** | Escritura dirigida | En misiones `Interactive`, Aether escribe al agente solo si la sesión pertenece a la misión y sigue viva | Test de sesión ajena | Escribir a cualquier sesión |
| **VER-07** | Re-verificación | Si el árbol del worktree cambia después de verificar (`tree` distinto de `snapshot.tree`), los checks se invalidan y la misión vuelve a `verifying` con un snapshot nuevo | Test de cambio posterior | Reutilizar un resultado viejo |
| **VER-08** | Checks del proyecto | Detección de comandos por ecosistema (npm/pnpm/yarn, cargo, go, pytest, gradle, dotnet) con confirmación del usuario | Tests de detección | Asumir `npm test` siempre |
| **REV-03** | Escalada de frontera | Durante la ejecución, el agente puede pedir tocar fuera de la frontera; el usuario aprueba, queda auditado y la frontera ampliada es una enmienda versionada del briefing | Test de solicitud + aprobación | Permitir todo para no molestar |
| **REV-10** | Ronda de corrección | Desde `review`, el usuario pide una corrección con texto: enmienda versionada, `review → running` en el mismo worktree, `round + 1`, checks anteriores invalidados; se rechaza si supera `budget.max_rounds` | Test de ronda + test de agotamiento | Lanzar otra misión y perder el contexto |

#### OVL — Solapamientos entre misiones (sustituye a LEA)

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **OVL-01** | Solapamiento declarado | Al pasar a `queued`, se cruzan las `allowed_paths` con las de las misiones activas; si se cruzan, aviso visible con los globs. No bloquea | Test con dos misiones | Bloquear por globs amplios |
| **OVL-02** | Solapamiento real | Al entrar en `review`: rutas del diff que otras misiones activas también tocaron (`Touched`, aviso) y `git merge-tree` contra la rama destino y contra el snapshot de cada misión activa (`Conflict`). Absorbe COR-02 | Test con dos misiones que chocan y dos que no | Confiar solo en eventos |
| **OVL-03** | Override auditado | El usuario puede aceptar un `Conflict`; queda auditado y la misión muestra la advertencia. Absorbe LEA-07 | Test de override | Bloquear sin salida |
| **OVL-04** | Alcance documentado | La documentación y la UI dicen que un solapamiento no impide escribir: avisa y, si es un conflicto, cierra la puerta de integración. Absorbe LEA-08 | Test de copy | Prometer una exclusión que no existe |

#### WKT y REC — Recursos

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **WKT-15** | Límite de disco | Si el disco está por debajo de un umbral, o la suma de worktrees y targets supera un tamaño, se avisa antes de crear | Test con umbral simulado | Descubrirlo cuando falla el build |
| **REC-08** | Reconciliación de huérfanos | Al arrancar, los worktrees de Aether sin misión viva y las sesiones vivas sin misión se listan para limpiar o adoptar. Absorbe WKT-14 | Test con worktree huérfano y sesión huérfana | Ignorarlos |

#### F3 — Puerta de salida

- Dos misiones simultáneas, una tercera en cola con posición y motivo.
- Pausar y reanudar una misión sin perder worktree ni contexto.
- Un permiso pendiente lleva a `blocked` y sale con evidencia.
- Una ronda de corrección y un reintento enlazado respetan el presupuesto.
- Dos misiones que chocan muestran `Conflict` con ficheros; dos que no chocan, ninguno.
- Un worktree huérfano aparece al arrancar.

---

### F4 — Merge en la app

**Objetivo:** que integrar una misión desde Aether sea una acción aprobada, previsualizada sin efectos, sobre un árbol limpio y reversible.

**Por qué ahora:** en F1–F3 el usuario integra por su cuenta la rama entregada. Esto ya produce valor y da datos reales sobre cómo integra. El merge dentro de la app se construye con esos datos.

#### MRG — Merge gate

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **MRG-01** | Nunca auto-merge | No existe ruta de código que mergee sin una aprobación explícita registrada | Test que intenta mergear sin aprobación y falla | Un flag `auto_merge` oculto |
| **MRG-02** | Previsualización de merge | Antes de mergear se muestran la rama destino, el commit base, los conflictos de REV-09 y OVL-02 recalculados en ese momento, los checks y la integridad | Captura + test | Mergear a ciegas |
| **MRG-04** | Estrategia explícita | El usuario elige merge commit o squash; se registra la elección. Rebase queda fuera de alcance | Test por estrategia | Imponer una |
| **MRG-05** | Post-merge | Tras mergear: estado `merged`, solapamientos cerrados, worktree limpiado y auditoría | Test de limpieza | Dejar todo a medias |
| **MRG-07** | Reversión | Si el merge falla a mitad, se vuelve al estado anterior | Test de fallo inducido | Dejar el repo en conflicto |
| **MRG-08** | Árbol destino limpio | Si la rama destino está activa en el árbol principal, solo se mergea con ese árbol limpio (`git status --porcelain` vacío) y en esa rama. Si no está activa en ningún worktree, el merge se construye sin tocar árboles: `git merge-tree --write-tree`, `git commit-tree` y `git update-ref <ref> <nuevo> <anterior>`. Nunca se hace stash de los cambios del usuario | Test con árbol sucio rechazado + test de merge sin árbol | Hacer stash "temporal" de lo del usuario |

#### F4 — Puerta de salida

- Un merge sin aprobación es rechazado por el código.
- Un árbol destino sucio impide mergear y lo dice.
- La previsualización no cambia árbol, índice ni stash.
- Un merge fallido a mitad se revierte.

---

### F5 — Cuota y planificación

**Objetivo:** que Aether sepa cuánta cuota queda, con qué confianza, y avise antes de que una misión agote la ventana. Sin inventar datos.

**Por qué ahora:** el gobernador de cuotas es la idea más atractiva y la más fácil de convertir en mentira. Se construye cuando ya se sabe cuánto cuesta una misión real (QTA-16 usa el uso que reporta el harness desde F1) y cuando existe la cola (F3).

#### QTA — Fuentes y visibilidad

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **QTA-00** | Inventario de fuentes | Para cada proveedor: qué ventana reporta, con qué API o fichero, con qué retraso y qué no reporta | `docs/usage-sources.md` | Asumir que todos reportan lo mismo |
| **QTA-01** | Prueba de lectura real | Capturar muestras reales de Claude, Codex, OpenCode y Antigravity; comparar con lo que muestra su propia app | Tabla comparativa | Inventar el dato que falta |
| **QTA-10** | Muestras persistentes | Tabla `usage_samples` con proveedor, ventana, uso, fuente, confianza, `sampled_at` y `resets_at` | Migración + test | Calcular al vuelo y no guardar |
| **QTA-11** | Ingesta por proveedor | Un ingestor por proveedor escribe muestras cuando hay dato; si no, no escribe nada | Tests con fixtures | Escribir `0` cuando falla |
| **QTA-12** | Modelo del mundo | `WorldInput` incluye uso resumido con fuente y confianza. **Punto de partida:** hecho para la lectura actual (T8, `world.rs`); falta el resumen del histórico | Test del prompt | Incluir solo el porcentaje |
| **QTA-13** | UI de uso | La cabecera muestra proveedor, ventana, porcentaje, reset y confianza, y `sin datos` cuando no hay dato, distinto de `0`. Absorbe QTA-02. **Punto de partida:** test de UI `ui/usage-status.test.cjs` (lectura con fuente y confianza, agente ausente nunca es cero); falta resolver el recorte G-17 | Captura + test DOM | Recortar el nombre (`ANTIG…`) o mostrar `0%` |
| **QTA-14** | Aether se incluye | El consumo estimado del propio Aether se mide, aparece separado y se suma al total. Absorbe QTA-03 | Campo + UI + test | Ocultarlo porque "es poco" |
| **QTA-15** | Histórico | Se puede ver la evolución de uso por proveedor y ventana | Captura + consulta | Solo el instante actual |
| **QTA-16** | Consumo por misión | El uso que reporta el harness al terminar (DSP-09) se guarda en la misión con su fuente; si el harness no lo reporta, `sin datos` | Test con salida de harness con y sin uso | Estimar por el tamaño del prompt |

#### QTA — Pronóstico y política

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **QTA-20** | Burn rate | Con ≥ 3 muestras en una ventana, se calcula el ritmo y se proyecta el agotamiento con confianza | Test con serie sintética | Extrapolar con una muestra |
| **QTA-21** | Aviso previo | Si una misión probablemente agota la ventana antes del reset, se avisa antes de lanzar, con la base del cálculo | Test de umbral | Avisar siempre o nunca |
| **QTA-22** | Decisión del usuario | El aviso ofrece lanzar igual, encolar o cambiar de agente; la elección se registra | Test de flujo | Decidir solo |
| **QTA-23** | Encolado por cuota | Una misión en `queued` por cuota muestra motivo, previsión y posición | Test + copy | Cola opaca |
| **QTA-24** | Re-evaluación | Al resetear la ventana, la cola se re-evalúa y las misiones elegibles pasan a `preparing` | Test de reset | Quedarse atascadas |
| **QTA-25** | Sin routing automático | Aether **no** cambia de modelo ni de proveedor por su cuenta; sugiere y el usuario decide | Test que verifica la ausencia de cambio automático | Routing silencioso |
| **QTA-26** | Estimación por misión | Tras N misiones, se muestra un rango de coste por tipo de tarea con confianza, a partir de QTA-16 | Informe + UI | Un número exacto inventado |

#### F5 — Puerta de salida

- Cada proveedor muestra su estado real, incluido `sin datos`.
- El pronóstico solo aparece con base suficiente y confianza declarada.
- El usuario decide ante un riesgo de cuota; nada se cambia en silencio.
- La cabecera no recorta nombres ni oculta la confianza.

---

### F6 — Recuperación y autonomía supervisada

**Objetivo:** que "tú no esperas" sea verdad incluso cuando algo falla. Protocolo de fracaso completo y autonomía acotada por política.

**Por qué al final:** la recuperación necesita que existan misiones, verificación, correlación y cuota. Construirla antes produce reinicios ciegos. La cancelación real (DSP-07), la reconciliación tras reinicio (MSN-06) y los huérfanos (REC-08) ya llegaron antes porque F1 y F3 los necesitan.

#### REC — Protocolo de fracaso

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **REC-01** | Catálogo de fallos | Existe una tabla de fallos: proceso muerto, atasco, bucle, permiso pendiente, test rojo, timeout, conflicto, disco lleno, adapter caído, integridad comprometida | Documento + enum en Rust | Un `Err(String)` genérico |
| **REC-02** | Detección | Cada fallo tiene un detector con evidencia y umbral | Tests por detector | Detectar solo por tiempo |
| **REC-03** | Acción por fallo | Cada fallo tiene una acción por defecto: reintentar (MSN-14), pausar, abortar o escalar al usuario | Test de política | Reintentar todo |
| **REC-04** | Límite de reintentos | `budget.max_attempts` y `budget.max_rounds` limitan reintentos y rondas; al agotarse, `failed` con motivo | Test de agotamiento | Bucle infinito de reintentos |
| **REC-05** | Escalado | Cuando se necesita al usuario, la alerta dice qué pasa, qué se intentó y qué opciones hay | Captura + test | "Algo falló" |
| **REC-06** | Presupuesto de interrupciones | Máximo de avisos por misión y por hora; el resto se agrupa en un resumen | Test de agrupación | Notificar cada paso |
| **REC-09** | Estado consistente | Tras cualquier fallo, la misión tiene estado terminal o alerta activa; nunca `running` zombi | Test de reconciliación | Dejar `running` |
| **REC-10** | Post-mortem | Cada misión fallida guarda un resumen con causa, evidencia y qué haría falta para reintentar | Test + UI | Perder el contexto |

#### AUT — Autonomía supervisada

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **AUT-01** | Niveles de autonomía | `manual`, `assisted`, `supervised`, `bounded`; cada uno define qué puede hacer Aether sin preguntar | Enum + test de política | Un booleano |
| **AUT-02** | Política explícita | La política se guarda en `jarvis_settings` y se muestra en la UI con ejemplos de lo que permite y prohíbe | Test + captura | Configuración invisible |
| **AUT-03** | Freno global | "Parar todo" detiene misiones, agentes y autonomía, y dice exactamente qué hizo; el copy no menciona "Jarvis". Absorbe MSN-22. **Punto de partida:** el copy y la separación entre cancelar un turno y parar todo ya existen (T7, T10) | Test + copy | Parar a medias |
| **AUT-04** | Confirmaciones que no expiran en silencio | Una confirmación pendiente se mantiene visible; si caduca, se dice y se puede reintentar | Test de caducidad | Rechazo silencioso |
| **AUT-05** | Frase de peligro | Las acciones destructivas siguen exigiendo confirmación explícita, también en `bounded` | Test | Saltarla por autonomía |
| **AUT-06** | Auditoría de autonomía | Cada decisión automática registra política, regla aplicada y resultado | Test de auditoría | Solo el resultado |
| **AUT-07** | Revocación inmediata | Cambiar de nivel a `manual` detiene las acciones automáticas en curso en < 1 s | Test de latencia | Esperar al siguiente turno |

#### MEM — Memoria de misión

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **MEM-01** | Aprendizajes por proyecto | Al cerrar una misión, se guardan aprendizajes estructurados (comando de test, conteo de tests, ruta sensible, duración típica) | Test de escritura | Guardar texto libre |
| **MEM-02** | Reutilización | El briefing de una nueva misión incluye aprendizajes relevantes del proyecto | Test de recuperación | Ignorarlos |
| **MEM-03** | Sin fugas | No se guardan prompts, respuestas ni contenido de archivos; solo metadatos | Test de contrato | Guardar todo "para mejorar" |
| **MEM-04** | Borrado | El usuario puede borrar la memoria de un proyecto y la de misiones. **Punto de partida:** la memoria de proyecto ya se borra por proyecto (T9) | Test de borrado | Borrado parcial |
| **MEM-05** | Visible | El usuario puede ver qué recuerda Aether de un proyecto. **Punto de partida:** visible para la memoria de proyecto (T9); falta la de misiones | Captura | Caja negra |

#### F6 — Puerta de salida

- Todo fallo del catálogo tiene detector, acción y prueba.
- "Parar todo" es completo y su copy es exacto.
- La autonomía tiene niveles, política visible, freno y auditoría.
- La memoria de misión es útil, limitada y borrable.

---

### TR — Pista transversal: latencia del turno de AETHER

Estos requisitos no desbloquean ni bloquean ninguna fase. Miden y mejoran el turno de conversación (P9) y se implementan cuando convenga.

| ID | Qué | Criterio de aceptación | Evidencia | Trampa |
|---|---|---|---|---|
| **MET-01** | Medir el turno completo | Cada turno registra `t_first_feedback_ms`, `t_first_token_ms`, `t_first_tool_ms` y `t_done_ms` | Tabla o log estructurado + script de resumen | Medir solo el tiempo del modelo |
| **MET-02** | Medir por modelo y tamaño de mundo | El informe separa por modelo, número de sesiones y tamaño del historial | `docs/perf-baseline.md` | Un único promedio global |
| **MET-03** | Objetivo de latencia | El primer acuse de recibo es < 2 s en el 95 % de los turnos con ≤ 10 sesiones | Test de integración con modelo falso + medición real | Cambiar el objetivo para que pase |
| **MET-04** | Coste de reconstruir el mundo | Duración de `world.rs` y tamaño en caracteres del prompt, por turno | Log + informe | Ignorarlo porque "es rápido" |

**Salida TR:** `docs/perf-baseline.md` con percentiles p50/p95 por modelo y los tres mayores costes.

---

### 5.9 Requisitos recortados o fusionados

Ningún ID se borra. Estos quedan en el tracker con estado `recortado`, el motivo y el ID que los absorbe.

| ID | Estaba en (v1.0) | Ahora | Motivo |
|---|---|---|---|
| OBS-02 | F0 | Fusionado en **RAD-01** | Pedían lo mismo: cobertura por harness en runtime y UI |
| OBS-04 | F0 | Fusionado en **RAD-05** | Pedían lo mismo: `last_seen_at` y obsolescencia |
| QTA-02 | F0 | Fusionado en **QTA-13** | `sin datos` en la UI de uso es parte de la UI de uso |
| QTA-03 | F0 | Fusionado en **QTA-14** | Pedían lo mismo: consumo del propio Aether |
| MSN-22 | F1 | Fusionado en **AUT-03** | Pedían lo mismo: copy exacto de "Parar todo" (la parte de "Jarvis" ya se resolvió en T7) |
| DSP-04 | F2 | Fusionado en **MSN-08** | Pedían lo mismo: límite de misiones y cola visible |
| WKT-14 | F2 | Fusionado en **REC-08** | Un único paso de reconciliación al arrancar cubre worktrees y sesiones huérfanas |
| MRG-03 | F3 | Sustituido por **REV-09** | `git merge --no-commit --no-ff` toca el árbol y el índice del usuario (contradice N10); `git merge-tree --write-tree` calcula lo mismo sin tocar nada |
| COR-02 | F4 | Fusionado en **OVL-02** | El solapamiento entre diffs de misiones es la parte `Touched` de OVL-02 |
| REC-07 | F6 | Fusionado en **DSP-07** | Pedían lo mismo: matar el árbol de procesos; el Job Object ya existe en el host |
| LEA-01 | F4 | Recortado | Sin leases no hay tabla `path_leases`; los solapamientos se guardan en `mission_overlaps` (§6.3) |
| LEA-02 | F4 | Recortado; lo cubre **OVL-01** | No se reserva nada al preparar; se avisa si las fronteras se cruzan |
| LEA-03 | F4 | Recortado | Encolar por solapamiento declarado serializa sin evidencia de conflicto; el conflicto real lo detecta OVL-02 |
| LEA-04 | F4 | Recortado | Sin reservas no hay TTL que vencer |
| LEA-05 | F4 | Recortado; lo cubre **MRG-05** | Cerrar solapamientos al integrar |
| LEA-06 | F4 | Recortado | Sin reservas no puede haber deadlock |
| LEA-07 | F4 | Fusionado en **OVL-03** | Override auditado |
| LEA-08 | F4 | Fusionado en **OVL-04** | Alcance documentado |

**Por qué se recortaron los leases:** con worktrees, dos misiones nunca escriben en la misma carpeta. Lo que importa es si sus ramas chocarán al integrarse, y eso se calcula con evidencia (`git merge-tree`), sin reservas, TTL ni prevención de deadlocks. Para un solo usuario con pocas misiones a la vez, el mecanismo de leases añadía complejidad sin añadir verdad.

---

## 6. Contratos técnicos

Esta sección define los nombres y formas que la implementación debe respetar para que las fases encajen. Si un implementador necesita cambiarlos, debe actualizar este documento en el mismo PR.

### 6.1 Comandos Tauri nuevos

| Comando | Fase | Entrada | Salida | Notas |
|---|---|---|---|---|
| `mission_create` | F1 | `{ title, intent, project, briefing? }` | `Mission` | Valida y deja en `draft` |
| `mission_list` | F1 | `{ status?, project?, limit? }` | `Vec<MissionSummary>` | Para el panel |
| `mission_get` | F1 | `{ id }` | `Mission` | Incluye eventos, checks e integridad |
| `mission_update_briefing` | F1 | `{ id, briefing }` | `Mission` | Solo en `draft`; sube `briefing.version` y audita |
| `mission_prepare` | F1 | `{ id }` | `MissionWorkspace` | Crea worktree, baseline y `AETHER.md` |
| `mission_start` | F1 | `{ id }` | `{ mission_id }` | Devuelve rápido (DSP-01) |
| `mission_cancel` | F1 | `{ id, reason }` | `Mission` | Termina el Job Object y limpia (MSN-05) |
| `mission_diff` | F1 | `{ id }` | `DiffSummary` | `commit_base..snapshot`, estructurado |
| `mission_verify` | F1 | `{ id }` | `Vec<MissionCheck>` | Ejecuta checks sobre el snapshot |
| `mission_review` | F1 | `{ id, decision }` | `Mission` | `decision`: `accept` (→ `delivered`) o `reject`; desde F3 también `correct { text }` (REV-10) |
| `mission_override` | F1 | `{ id, item, reason }` | `Mission` | Aprueba una excepción de la puerta de revisión (frontera, integridad, conflicto); auditado |
| `mission_pause` | F3 | `{ id, reason }` | `Mission` | Audita |
| `mission_resume` | F3 | `{ id }` | `Mission` | Revalida |
| `mission_retry` | F3 | `{ id }` | `Mission` | Crea la misión enlazada (MSN-14) |
| `mission_merge` | F4 | `{ id, strategy, confirmation }` | `Mission` | Requiere aprobación y árbol destino limpio |
| `coverage_report` | F2 | `{}` | `Vec<AdapterCoverage>` | Honestidad del radar |
| `usage_forecast` | F5 | `{ provider, window }` | `UsageForecast` | Puede ser `None` |

### 6.2 Eventos nuevos

| Evento | Payload | Cuándo |
|---|---|---|
| `mission://event` | `{ mission_id, kind, status, detail, ts }` | Cada transición y cada hito (snapshot, denegación de frontera, integridad calculada) |
| `mission://output` | `{ mission_id, session_id, chunk }` | Salida resumida del agente |
| `mission://check` | `{ mission_id, check }` | Inicio y fin de un check |
| `radar://coverage` | `{ adapter, coverage, reason }` | Cambio de cobertura |
| `radar://correlation` | `{ alert }` | Nueva correlación |
| `usage://forecast` | `{ forecast }` | Pronóstico actualizado |

**Regla:** cada evento nuevo necesita un test de UI que compruebe que un cambio de estado se refleja en el DOM. No vale emitir y confiar.

### 6.3 Esquema de base de datos (mínimo)

Las migraciones se numeran con `PRAGMA user_version`. La versión 1 declara las seis tablas actuales sin cambios (§3.6). Las tablas de abajo llegan en versiones posteriores, cada una en la unidad de trabajo del requisito que la necesita.

```sql
CREATE TABLE IF NOT EXISTS missions (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  intent TEXT NOT NULL,
  project_root TEXT NOT NULL,
  commit_base TEXT,
  target_branch TEXT,
  worktree_path TEXT,
  branch TEXT,
  exec_mode TEXT NOT NULL,           -- 'headless' | 'interactive'
  status TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  started_at INTEGER,
  finished_at INTEGER,
  session_id TEXT,
  harness_session TEXT,
  agent TEXT,
  round INTEGER NOT NULL DEFAULT 1,
  attempt INTEGER NOT NULL DEFAULT 1,
  retry_of TEXT,
  briefing_json TEXT NOT NULL,       -- versión vigente
  baseline_json TEXT,
  snapshot_commit TEXT,
  snapshot_tree TEXT,
  integrity_json TEXT,
  outcome_json TEXT
);
CREATE INDEX IF NOT EXISTS missions_status ON missions(status);
CREATE INDEX IF NOT EXISTS missions_project ON missions(project_root);

CREATE TABLE IF NOT EXISTS mission_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  mission_id TEXT NOT NULL,
  ts INTEGER NOT NULL,
  from_status TEXT,
  to_status TEXT,
  kind TEXT NOT NULL,                -- transition, snapshot, briefing_version, denial, integrity, override…
  reason TEXT,
  evidence_json TEXT
);
CREATE INDEX IF NOT EXISTS mission_events_by_mission ON mission_events(mission_id, ts);

CREATE TABLE IF NOT EXISTS mission_checks (
  id TEXT PRIMARY KEY,
  mission_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  command TEXT NOT NULL,
  cwd TEXT NOT NULL,
  tree TEXT NOT NULL,                -- snapshot.tree verificado
  status TEXT NOT NULL,
  exit_code INTEGER,
  started_at INTEGER,
  duration_ms INTEGER,
  test_count INTEGER,
  output_excerpt TEXT,
  reason TEXT
);

CREATE TABLE IF NOT EXISTS mission_overlaps (
  id TEXT PRIMARY KEY,
  mission_id TEXT NOT NULL,
  with_kind TEXT NOT NULL,           -- 'mission' | 'target_branch' | 'session'
  with_ref TEXT NOT NULL,
  kind TEXT NOT NULL,                -- 'declared' | 'touched' | 'conflict'
  paths_json TEXT NOT NULL,
  evidence TEXT NOT NULL,
  evaluated_at INTEGER NOT NULL,
  override_audit_id TEXT
);

CREATE TABLE IF NOT EXISTS usage_samples (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  provider TEXT NOT NULL,
  window TEXT NOT NULL,
  used REAL,
  limit_value REAL,
  source TEXT NOT NULL,
  confidence TEXT NOT NULL,
  sampled_at INTEGER NOT NULL,
  resets_at INTEGER,
  note TEXT
);
```

**Reglas de migración:**

- Toda migración es idempotente y versionada.
- Nunca se borra una columna con datos sin copia.
- Un fallo de migración no impide arrancar en modo seguro: la app avisa y deshabilita las funciones que dependen de la tabla.
- Los tests usan una base temporal, nunca la del usuario.
- La actualización de `missions.status` y la inserción en `mission_events` van en la misma transacción.

### 6.4 Contrato del briefing en disco

El briefing se escribe en la raíz del worktree como `AETHER.md`, con esta forma:

```markdown
# Misión <id>: <título>

## Objetivo
<objective>

## Criterios de aceptación
- [ ] <criterio 1>
- [ ] <criterio 2>

## Frontera de archivos
- Puedes editar: `src/modules/auth/**`, `tests/auth/**`
- Solo lectura: `src/shared/**`
- Prohibido: `.env`, `package-lock.json` (sin pedir permiso), `.git/**` y cualquier ruta fuera de esta carpeta

## Git
- Trabaja solo en la rama actual. No cambies de rama, no muevas ni borres otras ramas, no uses stash, no cambies la config ni los hooks y no hagas push.
- No hace falta que commitees: Aether congela el resultado cuando terminas.

## Verificación (la ejecuta Aether, no tú)
- `npm test -- auth`
- `npm run typecheck`

## Restricciones
- No añadas dependencias sin pedir permiso.
- Sigue el estilo existente.

## Contratos compartidos
<ninguno>

## Presupuesto
- Duración máxima: <budget.max_duration_s>
- Rondas: <budget.max_rounds>

## Reporte
Al terminar, escribe un resumen en `AETHER_REPORT.md` con: qué cambiaste, qué verificaste, qué quedó pendiente y qué necesitas. No lo commitees.
```

**Reglas:**

- El agente puede leer este fichero, pero la frontera se comprueba contra el **diff real** y, donde se puede, se impone antes de escribir (DSP-10). Nunca se confía en lo que el agente diga que hizo.
- `AETHER.md` y `AETHER_REPORT.md` nunca entran en el snapshot ni en la rama entregada (ISO-03, §4.9).

### 6.5 Contrato del informe de misión

`AETHER_REPORT.md` es una **pista**, no una prueba. Se usa para el resumen y para detectar contradicciones con el diff, los checks y la integridad. Si el informe dice "tests en verde" y el check dice `Failed`, gana el check y se marca la contradicción en la UI.

### 6.6 Integración con la UI

- `ui/app.js` mantiene el estado de sesiones y ahora también el de misiones.
- `ui/aether.js` muestra misiones en el roster y en el hilo, y el panel de misiones (MSN-20).
- `ui/aether-render.js` dibuja cada misión como un cuerpo con etiqueta `agente · misión` y estado (MSN-21, F3).
- La revisión de una misión muestra, en este orden: puerta de revisión (qué la cierra), checks, integridad, conflicto previsto y diff.
- La cabecera de uso se rediseña para no recortar nombres: icono + porcentaje + confianza, con detalle al hacer hover.
- Un estado `desconocido` usa un glifo propio y texto, no un color ambiguo.

### 6.7 Contrato de ejecución del agente

- El proceso del agente lo lanza el **host persistente**, nunca la app Tauri (I2, HDL-04).
- `cwd` = worktree de la misión. Job Object propio con `KILL_ON_JOB_CLOSE` (I9). Si la asignación falla, la misión no arranca (DSP-07).
- Entorno: el del usuario, **sin** las credenciales propias de AETHER (por ejemplo, la clave de su proveedor de modelo).
- Modo de permisos y forma de pasar el briefing: los de HDL-01 y HDL-02 para ese harness, fijados en `docs/headless-agents.md`.
- Prevención de frontera: la configuración por invocación de HDL-03 y DSP-10, limitada a esa invocación.
- Salida estructurada → `mission://output` resumido. Resultado final (código de salida, uso reportado, id de sesión del harness) → `mission_events`.
- Fin de la ejecución: fin del proceso con su código de salida. Nunca un mensaje del agente.

---

## 7. UX y copy

La interfaz es donde el producto dice la verdad o la disimula. Estas reglas son verificables y un revisor puede rechazar un PR que las incumpla.

### 7.1 Principios de interfaz

1. **Un estado, una palabra, un color.** `trabajando`, `esperando permiso`, `atascado`, `bloqueado`, `en pausa`, `verificando`, `en revisión`, `entregada`, `integrada`, `rechazada`, `fallida`, `cancelada`, `sin datos`. Sin sinónimos creativos.
2. **El color nunca va solo.** Cada estado lleva texto o glifo además de color.
3. **El número siempre lleva fuente.** Un porcentaje de cuota muestra proveedor, ventana y confianza; si no hay dato, `sin datos`.
4. **Lo que no se sabe, se dice.** `desconocido` no es un fallo de diseño: es información. Lo mismo para un cambio que Aether no puede atribuir.
5. **Nada de barras de progreso infinitas.** Si no hay progreso medible, se muestra el último paso con su hora.
6. **El detalle se abre a demanda.** La pantalla principal responde "¿qué está pasando?" de un vistazo.

### 7.2 Copy exacto (vinculante)

| Situación | Copy correcto | Copy prohibido |
|---|---|---|
| Sin cuota disponible | `Sin datos de cuota de Claude. Tu proveedor no reporta esta ventana.` | `0%` / `—` |
| Cobertura parcial | `Cursor: no observado. Aether no puede leer sus sesiones.` | `Cursor: 0 sesiones` |
| Worktree creado | `Aislado en la rama aether/login-3f2a. Tu árbol principal no se toca.` | `Sandbox seguro` |
| Límites del aislamiento | `Aísla carpeta y rama. No aísla procesos, credenciales, red ni base de datos, y comparte con tu repo las ramas, el stash, la config y los hooks.` | `Totalmente aislado` |
| Solo detección | `Este agente no permite bloquear escrituras antes de que ocurran. Aether las detecta en el diff.` | (silencio) |
| Verificación no disponible | `No hay comando de test configurado. Revisa el diff antes de integrar.` | `Tests OK` |
| Verificación roja | `La verificación falló (exit 1). La misión no está lista.` | `Completado con observaciones` |
| Verificación tocada por el agente | `El agente modificó 3 archivos de tests o de verificación. El verde no basta: revísalos.` | `Tests OK` |
| Menos tests que en la base | `La verificación ejecutó 41 tests; en la base había 57.` | (silencio) |
| Frontera violada | `El agente modificó 2 archivos fuera de la frontera. No se puede aceptar sin tu aprobación.` | `Pequeños cambios extra` |
| Ref ajena, atribuible | `El agente de la misión movió la rama main. No se puede aceptar sin tu aprobación.` | (silencio) |
| Ref ajena, no atribuible | `La rama main cambió durante la misión (a1b2c3 → d4e5f6). Aether no puede saber si fuiste tú.` | `El agente movió main` |
| Árbol principal cambiado | `Tu árbol principal cambió durante la misión (4 archivos). Si no fuiste tú, revísalo.` | (silencio) |
| Hook o config cambiados | `La misión cambió un hook de git (pre-commit). Se ejecutaría en tu próximo commit. No se puede aceptar sin tu aprobación.` | (silencio) |
| Conflicto previsto | `La rama choca con main en 2 archivos. Resuélvelo al integrar o pide una corrección.` | `Listo para mergear` |
| Lista para revisar | `Lista para revisar. La integración la decides tú.` | `Merge automático en 3…` |
| Entregada | `Rama aether/login-3f2a entregada. Para integrarla: git merge aether/login-3f2a` | `Mergeado` |
| Parar todo | `Detener misiones, agentes y autonomía.` | `Parar a Jarvis` |
| Confirmación caducada | `La confirmación caducó hace 2 min. Puedes volver a pedirla.` | (silencio) |
| Misión en cola | `En cola: 2 delante, esperando cuota de Claude (se libera en 40 min).` | `Esperando…` |
| Misión fallida | `Se detuvo: el proceso murió sin escribir diff. Último paso: ejecutar tests.` | `Error` |

Los números de los ejemplos (archivos, tests, minutos) son valores que la UI calcula en cada caso, no constantes.

**Regla:** estos textos viven en un solo sitio (constantes de UI o i18n), no repartidos por el código. Un test comprueba que el copy prohibido no aparece.

### 7.3 La pantalla principal

Debe responder, en este orden:

1. **¿Qué está pasando ahora?** Misiones activas, sesiones observadas, alertas.
2. **¿Necesito hacer algo?** Confirmaciones pendientes, revisiones, puertas cerradas, bloqueos, cuota en riesgo.
3. **¿Qué terminó?** Misiones en `review`, con evidencia y botón de revisar.
4. **¿Qué no se ve?** Cobertura por harness y sesiones no observadas.

Si el usuario tiene que abrir tres paneles para responder la primera pregunta, la pantalla falla.

### 7.4 La galaxia

- Cada cuerpo = una **sesión o misión**, etiquetado con `agente · misión` (máximo dos líneas, truncado con elipsis y tooltip completo).
- El estado se refleja en el cuerpo (color, glifo, órbita) y en texto accesible.
- Las alertas son perturbaciones visuales, pero siempre acompañadas de una entrada en la lista.
- Con "reducir movimiento", no hay animación continua; el estado se lee por forma y texto.
- La escena no sustituye al panel: es una vista más. Todo lo que se ve en la galaxia se puede encontrar en una lista.

### 7.5 Onboarding

Al primer arranque, Aether debe explicar en una pantalla:

- Qué agentes puede observar y cuáles no.
- Que las sesiones sobreviven al cierre de la app.
- Que las acciones peligrosas piden confirmación.
- Que las misiones se ejecutan en worktrees, que comparten con tu repo las ramas, el stash, la config y los hooks, y qué vigila Aether de eso.
- Que la integración la decide el usuario.
- Dónde está la auditoría y cómo borrar la memoria.

Sin onboarding, el usuario descubre los límites por accidente, que es la peor forma.

---

## 8. Seguridad y confianza

### 8.1 Modelo de amenazas

| Amenaza | Vector | Mitigación | Fase |
|---|---|---|---|
| Inyección de prompt desde la salida del agente | El agente imprime instrucciones que Aether lee como contexto | Todo texto de sesión se marca como dato no confiable; el modelo del mundo lo delimita; las herramientas peligrosas siguen requiriendo confirmación | F1 |
| Inyección desde el briefing | El usuario o un agente escribe rutas maliciosas | Validación de rutas contra el repo, sin `..`, sin absolutos fuera de la raíz | F1 |
| Inyección de comandos en verificación | Un `VerifyStep` malicioso | Allowlist de comandos y argumentos (ADR-03); nunca `shell -c` con texto libre | F1 |
| Código del agente ejecutado por la verificación | `cargo test`, `npm test`, `build.rs` y los scripts de `package.json` son código que el agente pudo escribir, y Aether lo ejecuta con los permisos del usuario | Se declara (no es un sandbox, P6); los checks corren en el worktree, dentro de un Job Object, con timeout y sin credenciales propias de AETHER; VER-10 marca los cambios en tests y configuración de verificación | F1 |
| Manipulación de la verificación | El agente borra o ignora tests, o cambia el script de test, para que el check salga verde | VER-10 (rutas de verificación y conteo de tests contra la base); REV-06 nunca dice "verificado" sin matiz | F1 |
| Mutación del almacén git compartido | Desde el worktree se puede mover otra rama, tocar stash, config o hooks, o hacer push | Prevención donde se puede (DSP-10); detección siempre (ISO-01, ISO-04); lo atribuible cierra la puerta de revisión | F1 |
| Escritura fuera del worktree | El agente escribe con rutas absolutas en el árbol principal u otras carpetas | Prevención donde se puede (DSP-10); ISO-02 compara el árbol principal; fuera del repo no se vigila y se dice | F1 |
| Previsualización que toca el árbol del usuario | `git merge --no-commit` para detectar conflictos | REV-09 con `git merge-tree --write-tree`, que no toca árbol, índice ni stash (N10) | F1 |
| Ficheros de Aether en la entrega | El agente commitea `AETHER.md` o `AETHER_REPORT.md` | ISO-03: el snapshot los excluye y los quita | F1 |
| Escritura en sesión ajena | Un bug de la UI o un evento falso | El host valida dueño y `run_id`; el backend no confía en la UI | Ya existe (I1) |
| Fuga de credenciales en logs | Salida del agente o del check | Redacción de variables de entorno, tokens y rutas de credenciales; salida truncada | F1 |
| Acción destructiva silenciosa | Autonomía mal configurada | Frase de peligro, auditoría, freno global, niveles | F6 |
| Ruta del worktree manipulada | Slug o ruta que escapa de la carpeta de worktrees de ADR-01 | Ruta calculada por Aether, validada con canonicalización | F1 |
| Borrado accidental de trabajo del usuario | Limpieza de worktree o rama | Nunca borrar ramas con commits no integrados sin confirmación explícita | F1 |
| Suplantación de misión | IDs adivinables | UUID v4, validación de pertenencia, sin confianza en el cliente | F1 |

### 8.2 Reglas de oro de seguridad

1. **El texto de un agente es dato, no instrucción.** Nunca se interpola en el prompt del sistema como si fuera una orden.
2. **La UI no es de confianza.** Toda validación se repite en Rust.
3. **Ningún comando se ejecuta desde una cadena libre.** Allowlist + argumentos.
4. **Ningún secreto se escribe en la base de datos ni en los logs.**
5. **Ninguna limpieza borra trabajo sin confirmación.** Worktree sí, rama con commits no.
6. **Ninguna autonomía salta la frase de peligro.**
7. **Ninguna operación de Aether toca el árbol de trabajo, el índice ni el stash del usuario**, salvo el merge aprobado sobre un árbol limpio (MRG-08).
8. **Todo lo anterior tiene un test.** Una regla sin test es una intención.

### 8.3 Auditoría

Cada entrada de auditoría debe responder:

- **Quién:** usuario, Aether (con política) o sistema.
- **Qué:** acción concreta y parámetros relevantes (sin secretos).
- **Sobre qué:** misión, sesión, proyecto, ruta.
- **Cuándo:** timestamp con zona.
- **Resultado:** ok, fallo, cancelado.
- **Por qué:** motivo declarado o regla aplicada.

La auditoría se puede filtrar, exportar y borrar. Borrar la auditoría es en sí una acción auditada.

---

## 9. Protocolo de verificación

Esta sección es la respuesta a "¿cómo sé que esto se está haciendo de verdad?". Cualquier modelo revisor debe poder ejecutarla sin preguntar nada.

### 9.1 Comandos base

```powershell
# Backend
cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast

# UI
node --test ui/*.test.cjs

# Compilación de release (detecta warnings y features rotas)
cargo build --manifest-path src-tauri/Cargo.toml --release

# Formato y lints (si el repo los tiene configurados)
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
```

**Regla:** un PR no se aprueba si alguno de estos comandos falla. No hay "falla solo en mi máquina" sin evidencia.

**Agentes falsos:** los tests de F1 en adelante usan un agente falso (un ejecutable de test controlado por argumentos) que puede dejar cambios sin commitear, commitear `AETHER.md`, mover otra rama, hacer `git stash`, instalar un hook, escribir fuera del worktree, borrar un test, dejar un proceso hijo vivo o terminar con un código dado. Ningún test automático lanza un agente real ni consume cuota.

### 9.2 Verificación por fase

#### F0

```powershell
# Deben existir y estar enlazados desde el tracker
Test-Path docs/worktree-feasibility.md
Test-Path docs/headless-agents.md
```

Comprobación manual:

- Cada documento tiene método, versión de cada herramienta probada y resultados.
- Los scripts de `scripts/` se pueden ejecutar y reproducen los mismos resultados en orden de magnitud.
- `docs/headless-agents.md` declara, por harness, `disponible` o `no disponible` en modo headless (con motivo) y `prevención` o `solo detección` para la frontera.
- ADR-01, ADR-02, ADR-03, ADR-09, ADR-10 y ADR-11 están decididos en el tracker.

#### F1

```powershell
cargo test --manifest-path src-tauri/Cargo.toml mission
node --test ui/*.test.cjs
```

Comprobación manual con un repo de prueba:

1. Pedir una misión desde el chat; verla en `draft` con su briefing; editarlo.
2. Lanzarla; comprobar `git worktree list` con la rama `aether/...` en la carpeta de ADR-01 y que existe `AETHER.md`.
3. Comprobar que el árbol principal no tiene cambios (`git status` limpio) y que el stash no cambió.
4. Al terminar el agente: el snapshot existe, los checks se ejecutaron sobre él y la revisión muestra puerta, checks, integridad, conflicto previsto y diff.
5. Aceptar: la rama sigue, el worktree ya no está y `AETHER.md` no aparece en `git show --stat` de la rama.
6. Provocar con el agente falso: un test rojo (→ `failed`), un fichero fuera de frontera (puerta cerrada), un test borrado (integridad marcada), una rama ajena movida y un hook instalado (puerta cerrada).
7. Cancelar desde cada estado no terminal y comprobar que no quedan procesos ni worktrees desconocidos.
8. Reiniciar la app con misiones en cada estado y comprobar que ninguna miente.
9. Consultar `mission_events`: hay una fila por transición.

#### F2

1. Abrir una sesión nativa nueva y ver que aparece en < 5 s.
2. Abrir dos sesiones que toquen el mismo archivo y ver la alerta con evidencia.
3. Desconectar un adapter y ver `AdapterSilent` y la cobertura actualizada.
4. Comprobar que `sin datos` se muestra donde no hay dato.

#### F3

1. Lanzar tres misiones con un límite de dos: la tercera queda en cola con posición y motivo.
2. Pausar y reanudar una misión; el worktree y el contexto siguen.
3. Pedir una ronda de corrección y un reintento hasta agotar el presupuesto.
4. Dos misiones que chocan muestran `Conflict` con los ficheros; dos que no, ninguno.
5. Dejar un worktree huérfano y comprobar que aparece al arrancar.

#### F4

1. Intentar mergear sin aprobación y comprobar que el código lo rechaza.
2. Intentar mergear con el árbol destino sucio y comprobar que lo rechaza sin tocar nada.
3. Comprobar que la previsualización no cambia árbol, índice ni stash.
4. Inducir un fallo a mitad de merge y comprobar la reversión.

#### F5

1. Comparar la cuota mostrada con la app oficial del proveedor.
2. Comprobar que sin muestras suficientes no hay pronóstico.
3. Comprobar que el aviso de agotamiento incluye la base del cálculo.
4. Comprobar que Aether no cambia de modelo sin decisión del usuario.

#### F6

1. Matar un proceso de agente a mitad y comprobar que la misión no queda `running`.
2. Provocar un bucle y comprobar el escalado y el límite de avisos.
3. Pulsar "Parar todo" y comprobar que para misiones, agentes y autonomía.
4. Comprobar que una confirmación caducada se explica y se puede repetir.

#### TR

1. `docs/perf-baseline.md` existe con p50/p95 por modelo.
2. El test de integración con modelo falso demuestra el primer acuse bajo el umbral de MET-03.

### 9.3 Prueba de mutación (obligatoria para requisitos críticos)

Requisitos críticos: MSN-03, MSN-10, WKT-10, BRF-03, DSP-07, DSP-10, VER-01, VER-05, VER-09, VER-10, REV-02, REV-09, ISO-01, ISO-03, ISO-04, MRG-01, MRG-08, QTA-13, AUT-05.

1. Introduce una mutación deliberada que rompa el comportamiento. En Rust, usa `cargo mutants` acotado a los ficheros del requisito (`cargo mutants --file <ruta>`) cuando esté disponible; si no, una mutación manual.
2. Ejecuta los tests.
3. **Deben fallar.** Si pasan, el test no prueba lo que dice.
4. Revierte la mutación y confirma verde.

Documenta la mutación en el tracker: qué cambiaste (o qué mutantes sobrevivieron) y qué test se puso rojo.

### 9.4 Evidencia aceptable

| Tipo | Aceptable | No aceptable |
|---|---|---|
| Test | Ruta + nombre + comando + salida | "Añadí tests" |
| Captura | Imagen + pasos para reproducir + fecha | Imagen sin contexto |
| Log | Extracto con timestamp y comando | Texto pegado sin fuente |
| Medición | Script + entrada + salida + máquina | "Va rápido" |
| Revisión manual | Guion + resultado esperado + resultado observado | "Lo probé y funciona" |

### 9.5 Guion de demo por fase (para el usuario)

Cada fase debe poder demostrarse con un guion corto y reproducible:

- **F0:** abrir los dos documentos y mostrar una decisión tomada con datos.
- **F1:** pedir una misión, verla trabajar en su worktree, enseñar la revisión con un check, una marca de integridad y el conflicto previsto, y entregar la rama.
- **F2:** enseñar una sesión no observada, una colisión y una alerta con evidencia.
- **F3:** enseñar la cola, una pausa, una ronda de corrección y un conflicto entre misiones.
- **F4:** enseñar un merge bloqueado por árbol sucio y uno aprobado.
- **F5:** enseñar `sin datos`, un pronóstico con confianza y una decisión del usuario.
- **F6:** matar un agente, ver la recuperación y pulsar "Parar todo".

Si una fase no se puede demostrar así, no está terminada.

---

## 10. Métricas de éxito

Sin métricas, "funciona" es una opinión. Estas se miden en producción local (con consentimiento) o en un banco de pruebas reproducible.

### 10.1 Métricas de producto

| Métrica | Definición | Objetivo | Fase |
|---|---|---|---|
| Tiempo hasta primer acuse | Desde que el usuario envía hasta que ve respuesta | p95 < 2 s | TR |
| Misiones terminadas sin intervención | % de misiones que llegan a `review` sin que el usuario desbloquee | > 50 % de las últimas 20 misiones | F1 |
| Verificación engañosa | % de misiones en `review` cuyo check real falla después | 0 | F1 |
| Misiones con integridad marcada | % de misiones con `IntegrityReport` no vacío | Se mide sin objetivo; sirve para calibrar VER-10 e ISO | F1 |
| Cobertura observada | % de sesiones del usuario que Aether ve | > 80 % de las que declara | F2 |
| Tasa de conflicto al integrar | % de misiones con conflicto previsto o real | < 15 % | F3 |
| Merge success rate | % de merges aprobados que no se revierten | > 95 % | F4 |
| Precisión del pronóstico | Error entre pronóstico y agotamiento real | < 20 % con confianza alta | F5 |
| Cuota desperdiciada | Tokens o duración en misiones canceladas o fallidas por bucle | < 10 % | F6 |
| Interrupciones por hora | Avisos que requieren al usuario | < 3/h | F6 |

### 10.2 Métricas de ingeniería

| Métrica | Objetivo |
|---|---|
| Tests de backend | 0 fallos, y cada requisito crítico con mutación probada |
| Tests de UI | 0 fallos, y cada estado nuevo con test DOM |
| Cobertura de la máquina de estados | 100 % de transiciones válidas e inválidas de §4.2 |
| Arranque de la app | < 3 s hasta UI usable |
| Memoria en reposo | < 250 MB con 10 sesiones |
| Procesos huérfanos tras cancelar o cerrar | 0 |

### 10.3 Cómo se recogen

- Backend: contadores en `persistence` con muestras agregadas, sin texto de usuario; las de misión se derivan de `mission_events`.
- UI: eventos de interacción anonimizados, solo si el usuario lo activa.
- Banco de pruebas: repos sintéticos con tareas conocidas y el agente falso de §9.1, para medir de forma reproducible.

---

## 11. Riesgos, supuestos y decisiones abiertas

### 11.1 Riesgos

| Riesgo | Probabilidad | Impacto | Mitigación |
|---|---|---|---|
| Los worktrees no son viables en Windows con el flujo real (rutas largas, archivos abiertos, coste de build) | Media | Alto | F0 decide con WKT-00..05 antes de construir F1 |
| Los harness no ofrecen un modo headless estable, o cambian sus flags | Media | Alto | HDL-01 registra la versión probada; un adapter por harness con test de contrato; `Interactive` como alternativa por misión |
| El agente ignora la frontera de archivos | Alta | Alto | Prevención donde se puede (DSP-10) y comprobación en el diff siempre (REV-02) |
| El agente manipula la verificación | Alta | Alto | VER-10 y REV-06: integridad visible, nunca "verificado" sin matiz |
| El agente toca el almacén git compartido | Media | Alto | DSP-10 + ISO-01..04; lo atribuible cierra la puerta |
| Atribución ambigua de cambios con el usuario trabajando a la vez | Alta | Medio | Atribuir solo con eventos de la propia sesión; lo demás es aviso, nunca culpa |
| Los proveedores no reportan cuota fiable | Alta | Medio | `sin datos` de primera clase; pronóstico solo con base |
| La latencia del modelo hace injugable el copiloto | Media | Alto | Pista TR: acuse temprano, progreso real, modelo rápido para pasos simples |
| Complejidad de correlación produce falsos positivos | Alta | Medio | Evidencia obligatoria, agrupación, silencio con caducidad |
| El usuario no confía en la integración | Media | Alto | Entrega de rama primero (F1), merge en la app después (F4), diff claro y reversión |
| El producto se convierte en otro cockpit | Alta | Alto | F1 mínima; la observación y la correlación (F2) van justo después |
| Las apps nativas absorben la categoría | Alta | Alto | Foso en observación multi-harness y correlación, no en el panel ni en el despacho |
| Deuda de tests por prisa | Alta | Alto | DoD de siete puntos, agente falso y mutación en críticos |

### 11.2 Supuestos

- El usuario tiene al menos un agente CLI instalado y usa git ≥ 2.38 (si no, REV-09 queda `Unavailable`).
- Windows es la plataforma principal; macOS y Linux son secundarios.
- El usuario acepta que las sesiones sobrevivan al cierre de la UI.
- El usuario prefiere revisar un diff a integrar automáticamente.
- El coste de mantener cinco adapters es asumible; treinta no.

### 11.3 Decisiones (ADR)

| ID | Decisión | Estado | Resolución o recomendación | Antes de |
|---|---|---|---|---|
| ADR-01 | ¿Dónde viven los worktrees? | **Decidida** (a confirmar con WKT-00..04) | Carpeta hermana del repo: `<repo-parent>/<repo-name>-worktrees/<slug>`, configurable. Dentro del repo (`<repo>/.aether/worktrees`) los verían los watchers de Aether, los indexadores (CodeGraph, `rg`, el IDE) y las búsquedas; además alarga las rutas y se arriesga a commitearlos por accidente | F1 |
| ADR-02 | ¿Cómo se elige el agente de una misión? | Abierta | Recomendación: el usuario elige y Aether sugiere. F1 soporta un solo harness: el que F0 mida mejor en HDL-01..05 | F1 |
| ADR-03 | ¿Verificación con allowlist fija o detectada? | Abierta | Recomendación: fija por proyecto y confirmada por el usuario en F1; la detección por ecosistema (VER-08) llega en F3 | F1 |
| ADR-04 | ¿Merge con `git` o con API del proveedor? | **Decidida** | `git` local (F4). Abrir un PR con la rama entregada queda como opción futura, no como requisito | F4 |
| ADR-05 | ¿Leases con glob o por archivo? | **Cancelada** | Los leases se recortaron (§5.9); los solapamientos se calculan con evidencia (§4.5) | — |
| ADR-06 | ¿Cuota estimada o solo reportada? | Abierta | — | F5 |
| ADR-07 | ¿Autonomía por defecto? | Abierta | Opciones: `assisted`, `manual` | F6 |
| ADR-08 | ¿Nombre del binario y de la base de datos? | Abierta | Mantener `agent-radar` por compatibilidad, o renombrar con migración | F1 |
| ADR-09 | ¿Headless o interactivo? | Abierta | Recomendación: headless por defecto (§4.10) con `Interactive` como opción por misión si un harness no tiene headless usable; se decide con HDL-01..05 | F1 |
| ADR-10 | ¿Qué prevención de frontera por harness? | Abierta | Se decide con HDL-03: `prevención` donde exista una prueba, `solo detección` en el resto | F1 |
| ADR-11 | ¿`target/` de Cargo por worktree o compartido? | Abierta | Recomendación a confirmar con WKT-02: `CARGO_TARGET_DIR` compartido por repo, fuera de ambos árboles; las dependencias se compilan una vez y los builds concurrentes esperan por el lock de Cargo. Excluir esa carpeta del antivirus es decisión del usuario | F1 |

Cada decisión se documenta con contexto, opciones, elección y consecuencias. No se decide en un comentario de PR.

---

## 12. Hoja de ruta y tracker

### 12.1 Orden de construcción

```
F0  Decisiones con datos
 └─► F1  Misión mínima de punta a punta      (puerta: uso real)
      └─► F2  Radar honesto y correlación
           └─► F3  Misión completa
                └─► F4  Merge en la app
                     └─► F5  Cuota y planificación
                          └─► F6  Recuperación y autonomía

TR  Latencia del turno de AETHER: en cualquier momento, sin adelantar requisitos de otras fases
```

**Excepciones permitidas:**

- La parte de F2 que no depende de misiones (OBS, RAD, COR) puede avanzar en paralelo a F1, sin retrasar el cierre de F1.
- QTA-00 y QTA-01 (inventario y prueba de fuentes de cuota) pueden adelantarse si el usuario lo pide; no desbloquean nada antes de F5.
- La puerta "uso real" de F1 puede reordenar F2–F6: si los datos lo justifican, el cambio se escribe aquí y en el tracker antes de seguir.

### 12.2 Qué construir primero dentro de cada fase

1. El **modelo de datos** y su migración.
2. La **función pura** de lógica (máquina de estados, validación, cálculo).
3. Los **tests** de esa función.
4. El **comando Tauri**.
5. El **evento**.
6. La **UI**.
7. La **documentación** y la **evidencia**.

Nunca al revés. La UI primero produce demos que no se pueden verificar.

### 12.3 Plantilla del tracker

`odd/tasks/aether-copilot.md` sigue esta forma:

```markdown
# AETHER el Copiloto — tracker

Objetivo: <una frase>
Fuente de verdad: docs/aether-copilot-plan.md
Runner backend: cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast
Runner UI: node --test ui/*.test.cjs

## Estado por fase

| Fase | Estado | Requisitos verificados | Evidencia | Riesgo |
|---|---|---|---|---|
| F0 | pendiente | 0/12 | — | — |

## Decisiones (ADR)

| ID | Estado | Resolución | Evidencia |
|---|---|---|---|

## Requisitos

### F1 — Misión mínima de punta a punta

| ID | Requisito | Estado | Evidencia |
|---|---|---|---|
| MSN-01 | Tabla `missions` y versión de esquema | pendiente | — |

Para un requisito verificado, la evidencia incluye: ruta del código, test, comando + salida, mutación (si es crítico) y riesgo residual.

## Recortados y fusionados

| ID | Ahora | Motivo |
|---|---|---|

## Log

- L1: decisión / hallazgo / bloqueo.
```

### 12.4 Ritmo de revisión

El ritmo lo marcan los eventos del trabajo, no el calendario:

- **Al tocar un requisito:** el implementador actualiza su estado y añade evidencia.
- **Al cerrar una unidad de trabajo:** se ejecutan los comandos de §9.1 y la verificación de la fase afectada.
- **Al cerrar una fase:** demo con guion + checklist completo + decisión de pasar a la siguiente, escrita en el log.

---

## 13. Glosario y checklist final

### 13.1 Glosario

| Término | Definición |
|---|---|
| **Misión** | Unidad de trabajo despachada por Aether, con estado, worktree, briefing, snapshot y verificación |
| **Briefing** | Contrato estructurado y versionado entre Aether y el agente |
| **Worktree** | Árbol de trabajo de git enlazado a un repo, con su propia rama. Comparte con el repo las refs, el stash, la config y los hooks |
| **Baseline** | Foto del repo (refs, config, hooks, árbol principal) tomada antes de lanzar el agente |
| **Snapshot** | Commit creado por Aether con el agente detenido; lo único que se verifica y se entrega |
| **Verificación** | Comandos ejecutados por Aether, no por el agente, sobre el snapshot |
| **Integridad** | Lo que la misión cambió fuera de su diff esperado (refs, config, hooks, árbol principal) y lo que tocó de la propia verificación |
| **Atribución** | Si un cambio se puede ligar a la misión con eventos de su propia sesión, o no |
| **Puerta de revisión** | Condiciones para aceptar o integrar una misión; se cierra con evidencia y solo se abre con evidencia o aprobación auditada |
| **Entrega** | Aceptar una misión como rama para que el usuario la integre (`delivered`) |
| **Frontera** | Conjunto de rutas que una misión puede editar |
| **Solapamiento** | Relación entre misiones (o con la rama destino) por fronteras, rutas tocadas o conflictos reales; sustituye a los leases |
| **Ronda** | Una ejecución del agente dentro de la misma misión (la primera o una corrección) |
| **Intento** | Una misión dentro de una cadena de reintentos (`retry_of`) |
| **Headless** | Ejecución del agente sin terminal interactiva, con salida estructurada y fin por código de salida |
| **Correlación** | Relación entre sesiones o misiones por archivos, permisos, cuota o dependencias |
| **Cobertura** | Qué puede observar Aether de cada harness, y qué no |
| **Confianza** | Calificación de la calidad de un dato (alta, media, baja, ninguna) |
| **Gate** | Punto de control que impide avanzar sin evidencia o aprobación |
| **Sin datos** | Estado explícito que indica ausencia de información, distinto de cero |

### 13.2 Checklist final de revisión (para cualquier fase)

- [ ] El requisito tiene ID y aparece en el tracker.
- [ ] El código está en la ruta prevista o se documentó el cambio.
- [ ] Hay tests que fallan sin el cambio (mutación probada en críticos).
- [ ] La ruta de fallo está probada.
- [ ] La acción queda auditada.
- [ ] La UI distingue `desconocido`, `vacío` y `error`.
- [ ] El copy es el vinculante de la sección 7.2.
- [ ] La documentación describe el comportamiento real.
- [ ] La evidencia es reproducible por otra persona.
- [ ] Los comandos de la sección 9.1 pasan.
- [ ] No se rompió ninguna invariante de la sección 2.
- [ ] Ninguna operación tocó el árbol, el índice ni el stash del usuario (N10).
- [ ] Si el cambio toca verificación o git, la integridad se evalúa y se muestra.
- [ ] No se introdujo una promesa que el producto no cumple.

### 13.3 La frase que resume el producto

> **AETHER es el copiloto residente de tu PC. Ve lo que corre —también lo que no lanzó—, une los puntos entre agentes y despacha trabajo en su propio worktree. Tú no esperas; revisas.**
>
> **Radar → Correlaciona → Despacha. Y todo lo que afirma, lo demuestra.**

---

## 14. Registro de cambios

### 1.0 → 1.1 (revisión de diseño)

| Cambio | Antes | Ahora | Por qué |
|---|---|---|---|
| Calendario | Duraciones por fase y metas con plazo | Sin estimaciones; orden por dependencias y puertas | Decisión del usuario: el plan ordena por dependencias, no por tiempo |
| Orden de fases | F0 medición amplia → F1 misión → F2 despacho → F3 verificación → F4 radar → F5 cuota → F6 recuperación | F0 decisiones → F1 misión mínima de punta a punta → F2 radar → F3 misión completa → F4 merge → F5 cuota → F6 recuperación, más TR | El primer valor llegaba al cerrar F3 y la ventaja (P5) iba quinta; el despacho en worktrees es la capa más comoditizada |
| F0 | 18 requisitos (OBS, MET, WKT, QTA) | 12 requisitos (WKT-00..05, HDL-01..05, MET-05) | Solo lo que bloquea a F1; `docs/adapters.md` ya existía; cuota a F5; latencia a TR |
| Modo de ejecución | Sin decidir; implícitamente la TUI en ConPTY | HDL-01..05, ADR-09 y §4.10, con headless recomendado | La TUI no da fin por código de salida, abre diálogos de confianza por carpeta y obliga a leer la salida de la terminal |
| Máquina de estados | Sin `paused` (pese a MSN-05); sin cancelar desde `preparing`, `blocked`, `verifying`; sin reintento ni re-verificación; `running → verifying` por "el agente reportó fin" | Tabla completa (§4.2) con `paused` y `delivered`; cancelar desde todo estado no terminal salvo `review`; reintento como misión enlazada; ronda de corrección; fin por código de salida | Con cobertura exigida al 100 %, los tests habrían fijado los huecos |
| Snapshot | Verificación sobre el árbol vivo | Snapshot creado por Aether con el agente detenido; checks ligados a su tree (§4.9, VER-09) | Sin un objeto inmutable, "verificado" no se puede reproducir ni invalidar |
| Integridad de la verificación | Allowlist de comandos | Más VER-10: tests, scripts y manifiestos tocados, conteo de tests contra la base | El agente controla lo que ejecuta `npm test` o `cargo test` |
| Almacén git compartido | No contemplado | ISO-01..04, N8, DSP-10 | Un worktree comparte refs, stash, config y hooks con el repo |
| Previsualización de merge | `git merge --no-commit --no-ff` (MRG-03) | `git merge-tree --write-tree` (REV-09) | La orden antigua toca el árbol y el índice del usuario |
| Ficheros de Aether | `AETHER.md` en el worktree, sin regla de exclusión | ISO-03: el snapshot los excluye y los quita | Los agentes hacen `git add -A` |
| Frontera | Solo detección en el diff | Prevención donde el harness lo permite (DSP-10) + detección siempre | Impedir una escritura es mejor que descubrirla |
| Leases | Tabla con TTL, deadlocks y overrides (LEA-01..08) | Solapamientos con evidencia (OVL-01..04) | Con worktrees no hay escritura compartida; lo que importa es el conflicto al integrar |
| Merge | Dentro de F3 | Entrega de rama en F1; merge en la app en F4, con árbol limpio (MRG-08) | La entrega ya produce valor; el merge exige más garantías |
| Duplicados | OBS-02/RAD-01, OBS-04/RAD-05, DSP-04/MSN-08, DSP-07/REC-07, MSN-22/AUT-03, WKT-14/REC-08, QTA-02/QTA-13, QTA-03/QTA-14 | Fusionados (§5.9) | Contaban dos veces el mismo trabajo |
| Estado de partida (§3) | Desactualizado (cuota, copy, etiquetas, cancelación y Job Objects ya existían) | Verificado contra el código, con evidencia y estado por hueco; nuevos G-19..G-22 | P4 aplicado al propio plan |
| Entrega | "Un PR = un requisito" | Unidades de trabajo coherentes; DoD de las condiciones que aplican | Menos ceremonia sin perder evidencia |
| Mutación | Manual | `cargo mutants` acotado cuando esté disponible | Reproducible y más barato |
| Ubicación de worktrees (ADR-01) | Abierta | Carpeta hermana del repo | Watchers, indexadores, rutas largas y commits accidentales |

El detalle de cada cambio está en las secciones citadas.

---

*Fin del documento. La versión viva es este archivo; cualquier cambio de alcance se refleja aquí antes de implementarse.*
