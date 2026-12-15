# Deuda técnica de Aether — inventario y mapa

> Fecha: 2026-12-14 · Base: `3db87e7` (`main`, rama `aether/detallar-la-deuda-tecnica-de-aether-361fe7`).
> Propósito: inventariar cada partida de deuda con su ubicación en el código actual y explicar por qué es deuda, para poder priorizar y atacar. No se ha cambiado código de producción en esta misión.

## Cómo se hizo y qué límites tiene

- Se leyeron como fuentes: `docs/agent-maintenance-brief.md`, `docs/aether-copilot-plan.md`, `docs/aether-refocused-roadmap.md`, `odd/tasks/aether-refocused.md`, `docs/auditoria-mejoras-2026-11-19.md` (estos tres últimos solo existen en el árbol de trabajo del checkout principal, no están versionados en esta rama), `docs/perf/maintenance-baseline.md` y `docs/ARCHITECTURE.md`.
- Todo lo documentado se contrastó con el código de esta rama. Las referencias `archivo:línea` son las de `3db87e7`; si el código se mueve, sirven para localizar el símbolo por nombre.
- Este worktree no tiene `.codegraph/`, así que la exploración se hizo con `rg`, `git grep` y lectura directa. No se ejecutó la TUI ni pruebas manuales; las mediciones son estáticas más `cargo check`.
- Las estimaciones de **Impacto** y **Esfuerzo** son orientativas para priorizar, no una decisión de producto.

## Resumen por bloques

1. **Procesos y contención (DT-01 a DT-04).** El fallo del Job Object en el host de terminales sigue siendo silencioso y la lógica de Job/suspensión está repetida en varios módulos. `verify::exec` ya falla cerrado, pero `join_within` puede abandonar un hilo lector.
2. **Proveedores y transporte (DT-05 a DT-08).** Hay una tabla de motores y un runner CLI común (avances reales), pero la identidad de motor sigue siendo por strings en el router, los transportes HTTP/SSE siguen duplicados y la cuota de AGY sigue desactivada.
3. **Persistencia (DT-09 y DT-10).** No hay migraciones versionadas y SQLite sigue en journal por defecto con escrituras diferidas que pueden perderse al expulsar sesiones.
4. **Tests, CI, higiene y documentación (DT-11 a DT-20).** La suite creció mucho desde la línea base: archivos de test gigantes, dobles duplicados, sin tiers ni testkit, 45 warnings, sin licencia, CI sin `fmt`/`clippy`, documentación desfasada y un archivo de test huérfano.
5. **Observación, rendimiento y TUI (DT-21 a DT-33).** Siguen activos los `lock().unwrap()` en rutas vivas, el coste del watcher de OpenCode, el lock del tailer durante la entrega, varias debilidades de concurrencia/rendimiento de la TUI y los complejos pendientes de refactor.
6. **Seguridad y política del agente (DT-34 a DT-42).** El endurecimiento de git es incompleto, la política de egreso solo existe compilada en tests, git no es cancelable, y quedan decisiones abiertas sobre autonomía, confirmaciones y heurísticas textuales.

### Tabla de partidas

| ID | Partida | Estado | Impacto | Esfuerzo |
|---|---|---|---|---|
| DT-01 | Fallo del Job Object silenciado en el host de terminales | Vigente | Alto | S |
| DT-02 | Job Object / `NtResumeProcess` / arranque suspendido duplicados | Vigente | Medio-alto | M |
| DT-03 | `join_within` abandona el hilo lector si una tubería sigue abierta | Vigente | Medio | S-M |
| DT-04 | `verify::exec::run` no comprueba la ubicación del programa | Vigente | Bajo | S |
| DT-05 | Transportes HTTP/SSE duplicados y sin testkit | Vigente | Alto | L |
| DT-06 | Identidad de motor por strings; `enum Engine` parcial | Parcial | Medio-alto | M-L |
| DT-07 | Sondeo de cuota de AGY desactivado (`ENABLED = false`) | Vigente | Medio | M |
| DT-08 | Scrub de entorno y errores de proveedor repetidos | Parcial | Medio | M |
| DT-09 | Persistencia sin migraciones versionadas y esquema disperso | Vigente | Medio-alto | M |
| DT-10 | SQLite sin WAL; escrituras diferidas descartables | Vigente | Medio | S-M |
| DT-11 | Archivos de test gigantes | Vigente | Medio-alto | M-L |
| DT-12 | Dobles de test y `scratch` duplicados; sin `testkit` | Vigente | Medio | M-L |
| DT-13 | Suite sin tiers, presupuesto de tiempo ni nextest/JUnit | Vigente | Alto | M |
| DT-14 | Tests dependientes de reloj y del entorno real | Parcial | Medio | S-M |
| DT-15 | Directorios temporales de test sin limpieza | Vigente | Bajo | S-M |
| DT-16 | 45 warnings de `cargo check` | Vigente | Medio | S-M |
| DT-17 | CI sin `fmt`, `clippy` ni `-D warnings` | Vigente | Medio | S-M |
| DT-18 | Falta `LICENSE` y metadatos de licencia | Vigente | Bajo | S |
| DT-19 | Línea base y documentación desfasadas; sin ADR/CONTRIBUTING | Vigente | Bajo-medio | S-M |
| DT-20 | Código muerto: `tray/tests.rs` huérfano, `allow(dead_code)`, `DEFAULT_TIMEOUT` duplicado | Vigente | Bajo | S |
| DT-21 | `lock().unwrap()` en rutas vivas | Vigente | Medio-alto | S-M |
| DT-22 | `opencode_watcher` lanza `cmd.exe`/CLI en cada sondeo | Vigente | Alto | M |
| DT-23 | `Tailer::is_allowed` no resuelve enlaces/junctions | Vigente | Bajo-medio | S |
| DT-24 | Colector sin secreto compartido | Vigente | Medio | M |
| DT-25 | Entrega al sink bajo lock y colector estrictamente serial | Vigente | Medio | M |
| DT-26 | Codificación y fan-out bajo el lock de sesión del host | Vigente | Medio | S-M |
| DT-27 | `Board::rebuild` recalcula el mundo en cada tecla/acción | Vigente | Medio | M |
| DT-28 | Invalidación manual de la caché de filas del chat | Vigente | Medio | S-M |
| DT-29 | Medida de ancho con `chars().count()` mezclada con celdas | Vigente | Medio | S |
| DT-30 | Imagen del portapapeles y PNG en el hilo de la UI | Vigente | Medio | M |
| DT-31 | Un error en modo terminal crudo (`O`) cierra la TUI | Vigente | Medio | S |
| DT-32 | Cuatro implementaciones de cursor JSONL | Vigente | Bajo-medio | M |
| DT-33 | `run_loop_hosted` y archivos de producción gigantes | Vigente | Alto (largo plazo) | L |
| DT-34 | Endurecimiento de configuración de git incompleto (POL-1) | Vigente | Alto | S |
| DT-35 | Política de egreso solo en tests; `fetch`/`gh` sin gate (POL-5) | Vigente | Medio | S-M |
| DT-36 | Git no cancelable; espera hasta 90 s (POL-6) | Vigente | Bajo-medio | S |
| DT-37 | `delete_agent` irreversible con un «sí» simple (POL-8) | Vigente | Bajo | S |
| DT-38 | `message_agent` hacia agente bloqueado en permiso (POL-4) | Parcial | Medio | S |
| DT-39 | `looks_like_question` por lista de palabras (POL-12) | Vigente | Bajo | S |
| DT-40 | Filtro de contenido por palabras clave (POL-10) | Vigente | Medio | M |
| DT-41 | Escaneo de push por prefijos conocidos (POL-11) | Vigente | Bajo | M |
| DT-42 | `dispatch_mission` rutinario sin confirmación con autonomía (POL-7) | Vigente | Medio | S-M |

## Métricas de contraste

La línea base `docs/perf/maintenance-baseline.md` se midió en `db6d0c6` (registrada en `4132782`), 400 commits por detrás de `3db87e7`. Los números actuales son de este árbol:

| Métrica | Línea base (`db6d0c6`) | Actual (`3db87e7`) |
|---|---:|---:|
| Archivos `.rs` rastreados | 595 | 750 |
| Líneas `.rs` | 235.577 | 282.683 |
| Líneas por archivo P50 / P95 / máx. | 241 / 1.131 / 7.635 | 221 / 1.115 / 7.902 |
| Archivos `.rs` de más de 1.000 líneas | 39 | 43 |
| Atributos de test (`#[test]`) | 5.892 | 7.368 |
| Atributos `#[ignore]` | 32 | 64 (63 en `src-tauri` + 1 en `crates`; 4 sin motivo) |
| Archivos de test (`*tests*.rs`, `tests.rs`, `tests/`) | 78 `*_tests.rs` | 97 módulos/archivos de test |
| Structs dobles `Fake*`/`Counting*`/`Held*`/`PausedNative*` | 50 en 39 archivos | 56 en 45 archivos |
| Archivos que usan `tiny_http` en `src-tauri/src` | 6 | 13 |
| `[dev-dependencies]` | ninguna | ninguna |
| Warnings de `cargo check` | 24 | 45 |
| Documentos rastreados en `docs/` | 30 (9.599 líneas) | 75 (14.625 líneas) |
| Archivo `LICENSE` | no existe | no existe |

Comando de warnings y recuentos: los comandos están en la línea base; para esta revisión se ejecutó `cargo check --manifest-path src-tauri/Cargo.toml --message-format short` (exit 0, 45 warnings) y recuentos con `git ls-files`/`git grep`/`rg`.

---

## A. Procesos, contención y ejecución

#### DT-01 — El fallo del Job Object en el host de terminales sigue siendo silencioso
- **Estado:** Vigente (deuda I9/P7/DSP-07).
- **Ubicación:** `src-tauri/src/terminal/host.rs:697` (`Job::new().ok().filter(|job| sys::pty_ref(&*child).map_or(false, |h| job.assign(h).is_ok()))`), `Session.job: Option<Job>` en `host.rs:259`, terminación de respaldo en `host.rs:568-570` y `897-898`/`916-917`.
- **Por qué es deuda:** si `CreateJobObjectW`, `SetInformationJobObject` o `AssignProcessToJobObject` fallan, la sesión arranca igualmente sin job y sin aviso en el protocolo/TUI. Al matar o cerrar solo queda el killer del hijo directo, que en Windows no garantiza terminar el árbol de procesos. Contradice la regla P7 («fallo ruidoso») y el invariante I9 de `docs/aether-copilot-plan.md:167-196`.
- **Contraste:** el roadmap (`docs/aether-refocused-roadmap.md:220`, criterio 5) sí quedó implementado en `verify::exec`: `verify/exec.rs:536-538` devuelve `NotRun` si no se crea el contenedor y `570-577` si falla la asignación. Sigue pendiente en sesiones normales del host.
- **Impacto / esfuerzo:** Alto / S (marcar el fallo en `SessionInfo`/evento y no ocultar `Option`).

#### DT-02 — Lógica de Job Object, `NtResumeProcess` y arranque suspendido duplicada
- **Estado:** Vigente (nota L20 j de `odd/tasks/aether-refocused.md`, ampliada: hay más copias que las dos anotadas).
- **Ubicación:**
  - Implementación canónica de plataforma: `src-tauri/src/terminal/sys/win.rs:139-182` y `terminal/sys/unix.rs:22-55`.
  - `src-tauri/src/opencode_process.rs:95-193`: en Windows define su propio `Job`, `NtResumeProcess`, `CREATE_SUSPENDED`, asignación y reanudación para `execute` y `PersistentChild`.
  - `src-tauri/src/verify/exec.rs:31-36,553-584`: usa `terminal::sys::Job` envuelto en `JobContainment` (`122-130`) pero repite el `extern NtResumeProcess`, `CREATE_SUSPENDED` y la secuencia crear-suspender-asignar-reanudar.
  - `src-tauri/src/mcp/client.rs:27-34,96-112`: usa `terminal::sys::Job` pero repite flags, `NtResumeProcess` y la secuencia de asignación.
  - `src-tauri/src/voice/whisper.rs:113-155`: `kill_on_close::Job` propio para `whisper-server`.
  - `crates/aether-worktrees/src/shim/windows_job.rs:1-80`: otro Job Object del crate auxiliar (autocontenido a propósito, pero con la misma semántica).
  - `src-tauri/src/tui/shell.rs:207-222` ya reutiliza `verify::exec::job_containment`.
- **Por qué es deuda:** cualquier corrección de contención, cierre o reanudación hay que aplicarla en cinco sitios con representaciones distintas; además `verify/exec.rs` y `opencode_process.rs` tienen comentarios y garantías divergentes. Un único helper «spawn contenido» evitaría que un módulo nuevo vuelva a copiar el patrón. El runner CLI común de `opencode_process` sí es un avance real sobre WU-07.
- **Impacto / esfuerzo:** Medio-alto / M.

#### DT-03 — `join_within` puede dejar fugado el hilo lector
- **Estado:** Vigente (nota L20 f/k).
- **Ubicación:** `src-tauri/src/verify/exec.rs:498-506` (sondeo de `is_finished()` con espera máxima; si vence no hace `join` ni cancela el lector), llamadas en `614-616` con `DRAIN_WAIT = 5 s` (`:29`).
- **Por qué es deuda:** si un proceso fuera del Job mantiene abierta la tubería, el hilo lector queda bloqueado en `read`, conserva el `Arc<Mutex<Buf>>` y el `JoinHandle` se descarta (detach). `stop` no se observa mientras se espera el drenaje (hasta ~10 s por los dos lectores en serie). No hay prueba de que el hilo se detenga cuando un proceso externo retiene la tubería.
- **Impacto / esfuerzo:** Medio / S-M (lectura no bloqueante o hilo con señal de parada + test con tubería retenida).

#### DT-04 — `verify::exec::run` no valida la ubicación del programa
- **Estado:** Vigente (nota L20 i).
- **Ubicación:** `src-tauri/src/verify/exec.rs:521-535` (solo comprueba absoluto y archivo existente); la resolución en carpeta confiable solo ocurre en `execute` (`:633-643` vía `resolve_program`).
- **Por qué es deuda:** `run` es público dentro del crate y `aether::edit::run` lo usa con `spec_from`; un llamador futuro que construya un `Spec` directamente puede saltarse la comprobación de ubicación confiable. Es una defensa en profundidad fácil de centralizar.
- **Impacto / esfuerzo:** Bajo / S.

## B. Proveedores y transporte del asistente

#### DT-05 — Transportes HTTP/SSE duplicados y sin testkit
- **Estado:** Vigente (WU-05/WU-06 no ejecutados).
- **Ubicación:**
  - OpenAI-compatible compartido: `src-tauri/src/assistant_openai_api.rs:187-193` (`http_agent`), `197-245` (`post_with`), `255-300` (`consume_with`), `62-95` (`stream_complete`); lo reutiliza `assistant_compat.rs:2-9,70-82`.
  - Anthropic: `src-tauri/src/assistant_anthropic_api.rs:87-126` (`refused`, `io_error`, `http_agent`, `send`) y `assistant_anthropic_api/sse.rs:104` (consumidor SSE propio).
  - DeepSeek: `src-tauri/src/assistant_deepseek.rs:278-294` (`http_agent`, `send_request`, mapeo de errores) y `assistant_deepseek/sse.rs:6` (consumidor SSE propio).
  - Native API: `src-tauri/src/assistant/native_api.rs` + `assistant/native_api/stream.rs` tienen otro parser de frames SSE por `Wire`.
  - Discovery: `src-tauri/src/assistant/discovery/api.rs:106-119` crea su propio agente/lectura acotada.
  - No existe `src-tauri/src/testkit/`; `tiny_http` se usa en 13 archivos de `src-tauri/src` (incluidos los tres proveedores HTTP y `assistant_deepseek/sse_tests.rs`), y `src-tauri/Cargo.toml` no tiene `[dev-dependencies]` (`tiny_http` es dependencia de producción por `collector.rs`).
- **Por qué es deuda:** cada transporte mantiene su propia copia de agente sin redirects, timeout, redacción de status/clave, límites de bytes, cancelación, framing SSE, `[DONE]` duplicado y corte UTF-8. Un fallo de seguridad o de protocolo exige recordar todas las copias y sus tests; además los servidores falsos `tiny_http` se repiten en los tests. El objetivo de WU-06/WU-09 (un `send`/`consume` y una suite de conformidad) no se cumple todavía.
- **Impacto / esfuerzo:** Alto / L.

#### DT-06 — La identidad de motor sigue siendo por strings; `enum Engine` solo cubre las APIs directas
- **Estado:** Parcial: existe la tabla `registry::EngineInfo` (14 filas) y `api::Engine` para Anthropic/OpenAI/compat, pero no un enum único para todos los motores.
- **Ubicación:** `src-tauri/src/assistant/registry.rs:1-5,161-236` (tabla); `assistant/api.rs:11` (`enum Engine { Anthropic, OpenAi, Compat(&'static str) }`); router por strings en `assistant/engine.rs:367` (`matches!(settings.engine.as_str(), "auto" | "deepseek")`), `379-390` (match de reviewer), `467-475` (`provider_for`), `478-490` (`limits_for`), `514-522` (`chosen_order` con `_ => ...` y `"unknown"`), y gran cantidad de literales `"deepseek"`, `"agy"`, `"claude"`, `"openai"`, `"opencode"` en `engine.rs`, `aether.rs`, `tui` y tests.
- **Por qué es deuda:** añadir una variante no da errores de compilación en todos los puntos de enrutado; los motores siguen resueltos por cadenas (`provider_for` y `chosen_order`) y la tabla declara hechos pero no la exhaustividad del router. La aceptación de WU-04 (un `Engine` total, `id`/`from_id` estables y sin brazos `_ =>`) está pendiente. Es progreso real respecto al brief original que solo tenía `api::Engine`.
- **Impacto / esfuerzo:** Medio-alto / M-L (migración incremental con tests de paridad).

#### DT-07 — El sondeo de cuota de AGY sigue apagado
- **Estado:** Vigente (WU-10c).
- **Ubicación:** `src-tauri/src/agy_usage.rs:110` (`pub const ENABLED: bool = false;`), `observer/capture.rs:116-126` (spawn condicionado a `agy_usage::ENABLED`), tests que fijan el apagado en `agy_usage.rs:449` y `observer/capture/tests.rs:160-164`; `docs/ARCHITECTURE.md:45` lo documenta («a veces abre una ventana de terminal»).
- **Por qué es deuda:** hay parser, runner y UI de cuota implementados pero la función queda inaccesible en producción; el usuario no tiene cuota de AGY salvo por la línea de estado opcional. O se resuelve el arranque sin ventana (ejecutable directo, `CREATE_NO_WINDOW`, Job Object) con prueba en Windows real, o se poda el código apagado.
- **Impacto / esfuerzo:** Medio / M.

#### DT-08 — Scrub de entorno y errores de proveedor disperso (POL-9)
- **Estado:** Parcial: el lanzamiento está centralizado en `opencode_process::run_with_input`/`PersistentChild` (usado por Claude, Codex, OpenCode, AGY y runners nativos), pero las listas de variables y los mapeos de error siguen por proveedor.
- **Ubicación:** `assistant_claude.rs:30-37,214` (`SCRUBBED_ENV`), `assistant_codex.rs:27,177`, `assistant_agy.rs:278-279`, `assistant_opencode.rs:165`, `opencode_process.rs:44` (`TAVILY_API_KEY_FILE`), y `provider_error`/`fail`/`status_error` en `assistant_claude.rs:105`, `assistant_codex.rs:87`, `assistant_agy.rs:105`, `assistant_deepseek.rs:268`, `assistant_openai_api.rs`, `assistant_anthropic_api.rs:65`.
- **Por qué es deuda:** cada motor nuevo reabre la auditoría de qué credenciales se filtran al CLI hijo y cómo se redactan diagnósticos. La parte de ejecución compartida ya está resuelta; falta una tabla/helper de entorno y errores compartido o una suite de conformidad que lo verifique.
- **Impacto / esfuerzo:** Medio / M.

## C. Persistencia

#### DT-09 — Sin migraciones versionadas y esquema repartido
- **Estado:** Vigente (señalado en `docs/aether-copilot-plan.md:240`).
- **Ubicación:** `src-tauri/src/persistence.rs:88-301` define tablas con `CREATE TABLE IF NOT EXISTS`; el esquema también vive en `persistence/usage_ledger.rs:22-40`, `persistence/pipelines.rs:25-55`, `persistence/budgets.rs:29`, `persistence/engine_failures.rs:12`, `persistence/live_journal.rs:9-36`, `persistence/audit_transport_tests.rs`; la única migración es ad hoc: `persistence.rs:547-570` (`migrate_audit_transport` con `ALTER TABLE ... ADD COLUMN` y captura de error duplicado), invocada en `:587`. No hay `PRAGMA user_version` ni tabla de migraciones.
- **Por qué es deuda:** no hay orden, versión, rollback ni prueba de actualización de una base vieja a nueva; añadir una columna o cambiar una tabla depende de recordar un `ALTER TABLE` manual y de que las bases existentes no queden desalineadas. El esquema está disperso en siete archivos.
- **Impacto / esfuerzo:** Medio-alto / M.

#### DT-10 — SQLite sin WAL y escrituras diferidas que pueden perderse
- **Estado:** Vigente (BE-5; el código actual mitiga parcialmente el descarte silencioso).
- **Ubicación:** `src-tauri/src/persistence.rs:584` (`PRAGMA secure_delete = ON; PRAGMA busy_timeout = 2000;`; no hay `journal_mode` ni `synchronous`), `476-479` (`pending` de escrituras fallidas), `575-576` (`write_failures`), `641-661` (reintento y `pending.retain(...)` al expulsar sesiones; la expulsión descarta la escritura pendiente, comentario «documented limit» en `:641`), `persistence/tests.rs:641` (prueba de busy timeout).
- **Por qué es deuda:** con dos procesos escritores (TUI/observador u otro cliente) el journal por defecto y `busy_timeout=2000` pueden agotar el timeout; el fallo se cuenta y queda pendiente, pero si la sesión se expulsa antes de reintentar se pierde el registro. WAL + `synchronous=NORMAL` es la propuesta de la auditoría, pero cambia semántica y requiere prueba con dos procesos. El contador `write_failures` mejora la observabilidad respecto a la auditoría de 2026-11-19.
- **Impacto / esfuerzo:** Medio / S-M.

## D. Tests, CI, higiene y documentación

#### DT-11 — Archivos de test gigantes
- **Estado:** Vigente (WU-14).
- **Ubicación:** los mayores: `src-tauri/src/aether/tests.rs` 7.902 líneas / ~374 tests; `src-tauri/src/tui/tests.rs` 7.216 / ~326; `src-tauri/src/tui/chat/panel/tests.rs` 4.318 / ~191; `src-tauri/src/aether/dispatch/tools_tests.rs` 4.057 / ~179; `src-tauri/src/tui/keys/tests.rs` 3.130 / ~192; `src-tauri/src/aether/native_turn/tests.rs` 2.567 / ~111; `src-tauri/src/tui/chat/tests.rs` 2.198 / ~110; y 43 archivos `.rs` superan 1.000 líneas en total.
- **Por qué es deuda:** hacen lento localizar y atribuir fallos, aumentan conflictos de merge y mezclan áreas distintas en un módulo. WU-14 propone partirlos por área sin cambiar asserts.
- **Impacto / esfuerzo:** Medio-alto / M-L.

#### DT-12 — Dobles de test y `scratch` duplicados; no hay `testkit`
- **Estado:** Vigente (WU-05/WU-13).
- **Ubicación:** 56 structs `Fake`/`Counting`/`Held`/`PausedNative` en 45 archivos de `src-tauri/src` (p. ej. `assistant/engine.rs:621`, `assistant/tests.rs:319`, `tui/tests.rs:684`, `verify/scheduler_tests.rs:94`, `agent_feed/schedule_tests.rs:38`, `assistant_agy/tests.rs`, `notify/tests.rs`); 35 helpers `scratch`/`struct Scratch` repartidos (p. ej. `assistant/tests.rs:16`, `assistant_agy/tests.rs:99`, `persistence/tests.rs:56`, `verify/tests.rs:10`, `aether/workspace/tests.rs:55`); `tiny_http` en 13 archivos de `src-tauri/src`; no existe `src-tauri/src/testkit/`. `src-tauri/Cargo.toml` no tiene `[dev-dependencies]` y `tiny_http` es dependencia de producción por el colector.
- **Por qué es deuda:** un fallo del servidor HTTP falso o del `Scratch` se arregla en muchos módulos; los tests de proveedor duplican infraestructura que la suite de conformidad y el testkit deberían unificar. WU-13 exige que ningún módulo defina su propio doble.
- **Impacto / esfuerzo:** Medio / M-L.

#### DT-13 — Suite sin tiers, presupuesto de tiempo ni nextest/JUnit
- **Estado:** Vigente (WU-11/WU-12/WU-16).
- **Ubicación:** `.github/workflows/ci.yml` ejecuta `cargo test` del crate principal (Windows timeout 45 min, Linux 60 min), `cargo test` de `aether-worktrees` y `npm test`; no usa `cargo-nextest`, sharding, JUnit ni presupuesto de tiempo. No existe `docs/testing.md` ni `#[cfg(feature = "e2e")]`. Hay 64 atributos `#[ignore]` (63 en `src-tauri` + 1 en `crates`), 4 sin motivo: `agy_usage.rs:183`, `assistant/discovery/tests.rs:545`, `assistant_agy/tests.rs:493`, `assistant_deepseek/live_tests.rs:112`. La prueba base documentó varios tests intermitentes y dos que fallan solo bajo nextest (`docs/perf/maintenance-baseline.md:81-96,209-217`).
- **Por qué es deuda:** los tests unitarios comparten ejecución con tests lentos, live/medición y procesos/PTY; el gate tarda demasiado, no hay política de flaky/ignorados y no se puede medir ni particionar la suite sin trabajo previo.
- **Impacto / esfuerzo:** Alto / M.

#### DT-14 — Tests dependientes de reloj y del entorno real
- **Estado:** Parcial (TD-7/TD-8): `std::env::set_var` ya casi no se usa en tests (solo quedan `aether/eval_live.rs:852` y `terminal/host/echo_measure.rs:36`, ambos en código de test/medición), pero muchos tests siguen dependiendo del reloj o del perfil real.
- **Ubicación:** ~785 líneas con `sleep(`, `elapsed()` o `Instant::now()` en archivos de test de `src-tauri/src`; tests que leen `USERPROFILE`/`HOME` real en `assistant/actions/tests/folder_tests.rs:84,196`, `assistant/lookups/tests.rs:239`, `aether/workspace/tests.rs:305,486,568`, `aether/tests.rs:1715`; los fallos intermitentes documentados en la línea base (`assistant::lookups::tests::files_and_folders_inside_the_project_can_be_listed_and_read` por longitud de ruta temporal, tests de `aether::tests` y `e2e_memory_tests`, y dos tests de `tui` solo bajo nextest).
- **Por qué es deuda:** los tests dependen de la máquina, de la ruta del worktree o de la carga de CPU; un fallo no siempre indica regresión y complica llevar nextest al gate.
- **Impacto / esfuerzo:** Medio / S-M.

#### DT-15 — Directorios temporales de test sin limpieza sistemática
- **Estado:** Vigente (TD-12).
- **Ubicación:** 298 referencias a `temp_dir()` en `src-tauri/src` (143 archivos), muchas con `format!("...-{}", uuid::Uuid::new_v4())` sin `Drop` de limpieza; ejemplos en `agy_watcher.rs:553` y siguientes, `aether/background.rs:153`, `assistant_agy_native.rs:683`, `tui/tests.rs`; sí existen patrones correctos con `Drop` (`assistant/discovery/tests.rs:14`, `tui/clipboard/tests.rs:107`), pero no son la norma.
- **Por qué es deuda:** acumulación local en `%TEMP%`/`target` y tests que dejan basura si fallan antes de limpiar; un `Scratch` compartido con `Drop` en `testkit` lo resolvería (se solapa con DT-12).
- **Impacto / esfuerzo:** Bajo / S-M.

#### DT-16 — 45 warnings de `cargo check`
- **Estado:** Vigente (WU-02; empeoró respecto a los 24 de la línea base).
- **Ubicación:** salida de `cargo check --manifest-path src-tauri/Cargo.toml --message-format short` sobre `3db87e7`; el detalle completo está en el [Anexo A](#anexo-a-warnings-actuales-de-cargo-check).
- **Por qué es deuda:** 35 de los 45 son elementos muertos o sin uso (`never used`/`never read`/`never constructed`/`never used`) que ocultan código muerto o wiring pendiente; el resto son visibilidades, imports y una variable sin usar. Sin `-D warnings` en CI la cifra deriva. WU-02 pide cablear o borrar, no añadir `#[allow(dead_code)]`. Con `cargo check --lib --tests` (verify quick) aparecen además warnings en objetivos de test (por ejemplo `valid_read_cursor` en `opencode_transcript`, asignaciones muertas en `tests/opencode_retained_independent.rs` y `tests/native_retained_independent.rs`, y helpers sin usar en módulos de test), lo que confirma que la deuda de warnings también alcanza a los tests.
- **Impacto / esfuerzo:** Medio / S-M.

#### DT-17 — CI sin `fmt`, `clippy` ni gate de warnings
- **Estado:** Vigente (TD-9; WU-23 pendiente).
- **Ubicación:** `.github/workflows/ci.yml` solo ejecuta las tres suites; no existe `rustfmt.toml`, `clippy.toml` ni `deny.toml`; el brief pide `cargo fmt --check` solo tras un commit dedicado de rustfmt (WU-23) y hoy no hay gate de `clippy -D warnings`. La única configuración de Cargo es el linker en `src-tauri/.cargo/config.toml`.
- **Por qué es deuda:** la deriva de estilo/lint no tiene control automático y los warnings de rustc no bloquean PRs. Empezar por `clippy -D warnings` y warnings de rustc es bajo riesgo; `rustfmt` requiere aprobación por el diff masivo.
- **Impacto / esfuerzo:** Medio / S-M.

#### DT-18 — Falta `LICENSE` y metadatos coherentes
- **Estado:** Vigente (WU-01).
- **Ubicación:** `package.json:26` declara `"license": "ISC"`; no existe `LICENSE` en la raíz; `src-tauri/Cargo.toml` y `crates/aether-worktrees/Cargo.toml` no declaran `license` (solo `publish = false` en el segundo).
- **Por qué es deuda:** ambigüedad legal entre npm y los crates, y el brief exige coherencia. El arreglo es pequeño y de bajo riesgo.
- **Impacto / esfuerzo:** Bajo / S.

#### DT-19 — Línea base y documentación desfasadas; sin ADR/CONTRIBUTING
- **Estado:** Vigente (TD-11 parcial; WU-22).
- **Ubicación:**
  - `docs/perf/maintenance-baseline.md` está medido en `db6d0c6`, 400 commits por detrás; los recuentos de warnings, archivos, líneas, tests y documentos ya no coinciden (ver tabla anterior). `docs/perf/maintenance-log.md` solo contiene WU-00.
  - `docs/agent-maintenance-brief.md` arrastra cifras y descripciones anteriores (645 archivos, 232.600 líneas, `ui/` de Tauri, etc.).
  - `docs/aether-tui.md:1488-1491` conserva la sección «Today it does only this» de la TUI temprana (dice que no hay observador, AETHER ni paneles), contradiciendo la TUI actual; la fila `/plan` de `docs/aether-tui-commands.md:114` sí está corregida.
  - No existe `CONTRIBUTING.md` ni `docs/adr/`; el brief los pide en WU-22. `src-tauri/src/aether/edit/paths.rs:211,230` y `aether/edit/tests.rs:378-379` conservan referencias a `tauri.conf.json`/`capabilities` de la app de escritorio eliminada (guardas legadas, no dañinas pero confusas).
  - Falta el aviso de frescura del catálogo de modelos (WU-10): no existe `AETHER_MODELS_MAX_AGE_DAYS` ni aviso de catálogo viejo; la tabla semilla está fechada el 2026-12-06 y `models_for` ya usa discovery, lo que reduce el riesgo pero no elimina la política pedida.
- **Por qué es deuda:** quien lea la documentación para mantener el repo parte de cifras y secciones falsas; además el propio inventario y la línea base pierden valor si no se actualizan.
- **Impacto / esfuerzo:** Bajo-medio / S-M.

#### DT-20 — Código muerto y duplicaciones menores de mantenimiento
- **Estado:** Vigente (TD-10).
- **Ubicación:**
  - `src-tauri/src/tray/tests.rs` está rastreado por git pero no hay `src-tauri/src/tray.rs` ni `mod tray` en `lib.rs`: el archivo no se compila (usa `super::*` de un módulo inexistente).
  - `#[allow(dead_code)]` sigue siendo frecuente y varios comentarios están obsoletos: `aether.rs:28`, `aether/edit/mod.rs:2` («Phase 0 ... T0b/Phase 1 wire callers in aether.rs»), `persistence.rs:31` («later slices»), `persistence/verify_config.rs:4`, `persistence/verify_receipts.rs:5`, `verify/runtime.rs:23,27,43,71,76,82,89,98,102,110,141,197` («No production caller until the wiring in lib.rs»), etc.
  - `DEFAULT_TIMEOUT` duplicado: `verify/exec.rs:39` y `verify/runtime.rs:24`, ambos 600 s y ambos fijados por tests (`verify/exec_tests.rs:164`, `verify/runtime_tests.rs:180`).
- **Por qué es deuda:** el archivo huérfano puede pasar por cobertura de tests inexistente; los `allow(dead_code)` y comentarios obsoletos tapan código realmente muerto y hacen perder tiempo en auditorías.
- **Impacto / esfuerzo:** Bajo / S.

## E. Observación, rendimiento y TUI

#### DT-21 — `lock().unwrap()` en rutas vivas
- **Estado:** Vigente (BE-7/TUI-4).
- **Ubicación:** hay 3.140 coincidencias de `lock().unwrap()` en `src-tauri/src` (incluye tests); en archivos de producción: `terminal/host.rs` 47, `terminal/client.rs` 31, `persistence.rs` 54, `collector.rs` 40, `adapters/claude.rs` 2, `tui.rs` 2, y se repite en muchos módulos más. Existe ya el patrón tolerante `unwrap_or_else(PoisonError::into_inner)` en algunos sitios (`collector.rs:92`, `persistence` en varias lecturas).
- **Por qué es deuda:** un pánico con el mutex tomado lo envenena y los accesos posteriores del hilo del colector, host o persistencia vuelven a entrar en pánico; no hay un helper compartido ni supervisión de la muerte del hilo del colector. La auditoría proponía un `lock()` tolerante compartido y exponer «collector caído» en `observer/status_view`.
- **Impacto / esfuerzo:** Medio-alto / S-M.

#### DT-22 — `opencode_watcher` lanza `cmd.exe`/CLI y procesos por cada sondeo (BE-2)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/opencode_watcher.rs:152-172` (`poll` llama a `opencode_process::run` por cada ruta; `api_command` usa `cmd.exe` en Windows y `opencode` en otros, `:179-193`; el bucle espera 20×100 ms = ~2 s entre pasadas); hasta 8 contextos por pasada (`:111-146` y tests `:280-292`). `observer/capture.rs:82` lo arranca si está habilitado.
- **Por qué es deuda:** en reposo son decenas de procesos por minuto y hasta cientos con muchas sesiones; coste de CPU/arranque y latencia. La propia auditoría propone backoff tras fallo, menos `context` por tick y a largo plazo un hijo persistente (`PersistentChild` ya existe).
- **Impacto / esfuerzo:** Alto / M.

#### DT-23 — `Tailer::is_allowed` es solo léxico (BE-11)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tailer.rs:211-222`: comprueba extensión `.jsonl`, ausencia de `..` y prefijo normalizado del `allowed_root`; no resuelve enlaces simbólicos/junctions ni comprueba el objeto real. Contraste con `codex_watcher.rs:28,241,308`, que sí usa `symlink_metadata`/`no_links`.
- **Por qué es deuda:** un enlace o junction dentro de `~/.claude/projects` podría apuntar fuera de la raíz permitida y el tailer lo seguiría; la explotación es improbable pero el invariante de confinamiento es débil frente al resto de guardas de rutas.
- **Impacto / esfuerzo:** Bajo-medio / S.

#### DT-24 — El colector no tiene secreto compartido (BE-6)
- **Estado:** Vigente (posible decisión de diseño).
- **Ubicación:** `src-tauri/src/collector.rs:179-199` (`guarded_body`: loopback, sin `Origin`, `Host` exacto, `Content-Type` JSON, cuerpo máximo) y `handle`/`handle_live` (`:210-260`); no hay token en headers. `GET /health` está abierto a cualquier llamada loopback (`:179` y test `:447`).
- **Por qué es deuda:** cualquier proceso del mismo usuario puede publicar hooks/eventos o cuota falsos en el colector; no exfiltra datos, pero compromete integridad de sesiones/veredictos. La auditoría lo marca como riesgo de integridad, no de confidencialidad.
- **Impacto / esfuerzo:** Medio / M.

#### DT-25 — Entrega al sink bajo el lock del tailer y colector serial (BE-4/BE-8)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tailer.rs:330-360`: `poll_once` mantiene `self.watched.lock()` (y `self.names.lock()`) mientras recorre líneas y llama a `(self.sink)(ev)`; `discover_once` hace lo mismo en `:366-420`. En `collector.rs:136-165` el servidor atiende un request cada vez en un único hilo y llama a `handle`/`apply` de forma síncrona antes de responder.
- **Por qué es deuda:** un POST de hook puede esperar a que termine el parseo/entrega de un lote y la cola de peticiones se serializa; el sink puede bloquear el lock de seguimiento. La propuesta es recolectar bajo lock, soltar y entregar, o un canal acotado con consumidor y responder antes de entregar.
- **Impacto / esfuerzo:** Medio / M.

#### DT-26 — Codificación y fan-out bajo el lock de sesión del host (TUI-7)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/terminal/host.rs:790-865`: `pump_output` mantiene `session.state.lock()` y llama a `flush_locked`; `flush_locked` (`:856-864`) toma `pending`, hace `base64`/JSON por trozo y llama a `self.send(client, &line)` para cada cliente mientras el lock de estado sigue tomado. `send` a su vez toma el lock de `clients` (`:350-358`).
- **Por qué es deuda:** una salida abundante retiene el lock de la sesión mientras codifica y encola a todos los clientes; `list`/`tail`/`resize` de esa sesión esperan detrás. La auditoría proponía copiar los datos bajo lock y codificar/enviar fuera.
- **Impacto / esfuerzo:** Medio / S-M.

#### DT-27 — `Board::rebuild` recalcula el mundo en cada tecla/acción (TUI-5)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tui.rs:987-1050` (`rebuild` llama a `session_rows_with_actors(&self.events)` y reconstruye radar/árbol/filtro/notas) y múltiples llamadas por acción/tecla en `tui.rs` (`:492,500,507,555,592,687-712,794,1152,1169,1179,1239,1269,1318,1336-1347,1372,1391,1421,1469,1835,3027`); no hay clave de memoización por `(events.len(), last_ts, filtros, ...)`.
- **Por qué es deuda:** coste lineal con el historial en la ruta de interacción; la auditoría lo cuantifica en 2-3× por tecla. Memoizar por entrada o dividir el cálculo en partes puras reduciría latencia de teclado.
- **Impacto / esfuerzo:** Medio / M.

#### DT-28 — Invalidación manual de la caché de filas del chat (TUI-10)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tui/chat/panel.rs:960,1061,1068,1261,1283,1553,1731,1871,2128,2189,2196,2357,2387,2403,2435,2699` (llamadas `self.rendered.take()`); caché en `panel.rs:1910-1917`.
- **Por qué es deuda:** cualquier punto de entrada nuevo que modifique el log y olvide invalidar deja filas obsoletas y clics mal ubicados; la auditoría propone un contador de generación en `Log`.
- **Impacto / esfuerzo:** Medio / S-M.

#### DT-29 — Medida de ancho con `chars().count()` mezclada con celdas (TUI-6)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tui/provider.rs:285,289,1036,1070-1072,1145-1199,1250-1259,1376-1378,1404-1406,1444,1465,1482,1491,1516-1518`; `tui/commands.rs:394-426`; `tui.rs:3956,4322,4339-4341,5111`; `tui/chat.rs:991,1010,2234-2237,2532,3116-3121`; en otros sitios se usan celdas reales (`tui/quota.rs:913`, `tui/chat.rs:346,2076`). `quota.rs` ya tiene helpers de células que no se usaron aquí.
- **Por qué es deuda:** texto CJK/emoji se recorta tarde o empuja pistas fuera del margen y desplaza el hit-testing una celda. Promover `cells`/`clip` a un módulo de texto TUI y usarlo en todas las rutas.
- **Impacto / esfuerzo:** Medio / S.

#### DT-30 — Imagen del portapapeles y codificación PNG en el hilo de la UI (TUI-1)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tui.rs:1963-1971` (`paste_image` llama síncrono a `clipboard::save_image()`), `tui.rs:1940-1943` (`clipboard::image_path`), `tui/clipboard.rs:94-155` (lectura/PNG), ventana Win32 con reintentos de 15 ms en `clipboard.rs:214-225`; en Unix se ejecutan herramientas externas (`tui/clipboard/unix.rs`).
- **Por qué es deuda:** pegar una captura grande o con el portapapeles ocupado congela el bucle de la TUI hasta ~150 ms o más (no medido en esta revisión); la auditoría propone moverlo a un hilo corto y devolver por mensaje, como `/copy`.
- **Impacto / esfuerzo:** Medio / M.

#### DT-31 — Un error en modo terminal crudo (`O`) cierra la TUI (TUI-2)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/tui.rs:3204-3213`, en `run_loop_hosted`: `let note = terminal_view::run_raw(&target.id)?; terminal.clear().map_err(io::Error::other)?;` propaga el error fuera del bucle; el resto de fallos del bucle suelen mostrarse como nota de chat.
- **Por qué es deuda:** un fallo transitorio de IO/terminal en modo `O` termina toda la sesión de la TUI en vez de volver con una nota; la auditoría marca Q8 como quick win.
- **Impacto / esfuerzo:** Medio / S.

#### DT-32 — Cuatro implementaciones de cursor JSONL (BE-10)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/linefeed.rs:11-70` (`Cursor` con offset/partial), `agy_watcher.rs:23-56` (otro `Cursor` propio con `MAX_READ_PER_TICK`), `opencode_transcript.rs:15-17` y `pi_transcript.rs:23` (cursores con offset/prefix_hash); cada uno reimplementa truncado, crecimiento y lectura acotada.
- **Por qué es deuda:** un arreglo de crecimiento/truncado/lectura grande se queda en una sola copia; la auditoría propone promover `linefeed::Cursor` con cota y política de truncado.
- **Impacto / esfuerzo:** Bajo-medio / M.

#### DT-33 — `run_loop_hosted` y archivos de producción gigantes
- **Estado:** Vigente (TUI-3; WU-19/WU-20).
- **Ubicación:** `src-tauri/src/tui.rs:2230-3429` (`run_loop_hosted`, ~1.200 líneas con muchos locales mutables), `tui.rs` 5.008 líneas en total; `src-tauri/src/aether.rs` 6.210; `src-tauri/src/tui/chat.rs` 3.217; `tui/chat/panel.rs` 2.638; `aether/worktree_tools.rs` 2.099; `assistant.rs` 2.018; `terminal/protocol.rs` 1.855; `assistant/engine.rs` 1.651. En total 43 archivos `.rs` superan 1.000 líneas.
- **Por qué es deuda:** dificulta pruebas unitarias, atribución de fallos y cambios seguros; el bucle gigante con estado mutable tiene guardas de orden crítico. El brief propone extraer por feature a módulos de 800-1.200 líneas sin cambio de comportamiento (WU-19/WU-20) y la auditoría propone un `Loop` + `enum Mode`.
- **Impacto / esfuerzo:** Alto (largo plazo) / L.

## F. Seguridad y política del agente

#### DT-34 — Endurecimiento de configuración de git incompleto (POL-1)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/aether/workspace.rs:80-89` (`pin_git_env` fija solo `core.hooksPath`, `core.fsmonitor`, `core.sshCommand` y limpia cinco `GIT_*`; no fija `credential.helper`, `core.askPass`, `url.*.insteadOf` ni aisla configuración global/sistema); lo usan `SystemRunner` (`workspace.rs:138`), `verify/git.rs:89` y `git_tools.rs`/`publish.rs` a través del runner.
- **Por qué es deuda:** un repositorio con `.git/config` controlado por un agente/tercero podría ejecutar un helper de credenciales o reescribir URLs durante `fetch`/`push`/`ls-remote`; ver `docs/auditoria-mejoras-2026-11-19.md` P1 POL-1. Requiere decisión para no romper el helper global legítimo del usuario en push.
- **Impacto / esfuerzo:** Alto / S.

#### DT-35 — La política de egreso solo se compila en tests; `fetch`/`gh` sin gate (POL-5)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/aether.rs:27`: `#[cfg(test)] mod egress; // pure egress policy seam (G-05/G-06); W-02 (web_fetch) drops the cfg when it calls it`. `aether/egress.rs` y `aether/egress/tests.rs` existen, pero `git_tools.rs:75-135,187-198` (`fetch`, `gh pr list`), `publish.rs` y `git_tools/publish` no consultan esa política en producción.
- **Por qué es deuda:** hay una política de destinos/redacción documentada y probada que no protege las rutas reales de red; una URL/remoto decidido por la config del repo puede conectarse sin confirmación ni filtro de egreso.
- **Impacto / esfuerzo:** Medio / S-M.

#### DT-36 — Git no cancelable; espera hasta 90 s (POL-6)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/aether/workspace.rs:96-104` (`trait Runner` sin token de parada; `TIME_LIMIT = 90 s`), `SystemRunner::exec_up_to` (`:117-205`) solo mata al vencer el límite; `git_tools.rs:28-32` (`Bounded`) comprueba `stop` entre comandos, no dentro del que ya está corriendo.
- **Por qué es deuda:** tras cancelar un turno, un `git` en curso puede retener hasta 90 s; la propuesta es pasar el `AtomicBool` al runner para matar el proceso al cancelar.
- **Impacto / esfuerzo:** Bajo-medio / S.

#### DT-37 — `delete_agent` irreversible con un «sí» simple (POL-8)
- **Estado:** Vigente.
- **Ubicación:** `src-tauri/src/aether/visibility.rs:77-90`: `delete_agent` llama a `ask_op(..., Vec::new())` —sin motivos de peligro— aunque borra registros, resúmenes y recibos y detiene una terminal; el prompt (`aether.rs:989`) lo describe como irreversible.
- **Por qué es deuda:** desajuste entre la gravedad real y la confirmación; la auditoría propone exigir `AUTORIZO PELIGRO` para el borrado (la parada de terminal puede seguir con «sí»).
- **Impacto / esfuerzo:** Bajo / S.

#### DT-38 — `message_agent` hacia un agente esperando permiso (POL-4)
- **Estado:** Parcial.
- **Ubicación:** `src-tauri/src/assistant/actions.rs:417-419,667-675` (`within`: una acción automática `Plan::Write` se rechaza si el dueño está en `waiting`), `control.rs:128-136` (`local_instruction` devuelve `None` si el agente espera o la pantalla parece pregunta), `dispatch/global.rs:231` (rechaza preguntas en difusión); pero `actions.rs:872-886` (`Plan::Write` confirmado por el usuario) escribe texto + Enter sin volver a mirar `waiting` ni exigir frase si el texto parece aprobación (`sí`, `1`).
- **Por qué es deuda:** el modelo todavía puede proponer un texto que, al confirmarlo el usuario en la tarjeta, responda un permiso pendiente; la mitigación automática ya existe, pero la ruta confirmada no tiene la guarda adicional propuesta por POL-4.
- **Impacto / esfuerzo:** Medio / S.

#### DT-39 — `looks_like_question` por lista de palabras (POL-12)
- **Estado:** Vigente (mitigado: se combina con `waiting_sessions` en varios sitios).
- **Ubicación:** `src-tauri/src/aether.rs:1857-1878` (lista de frases y versión sin espacios; usada en `aether/dispatch/control.rs:136`, `aether/resolve.rs:256,288`, `aether/resolve/live.rs:197`, `aether/dispatch/global.rs:231`, `aether/first_task.rs:54`).
- **Por qué es deuda:** detectar preguntas/prompts de permiso por palabras es una última barrera textual; un prompt nuevo o en otro idioma puede colarse y recibir texto como si fuera tarea. Endurecer con patrones de menú/`?`/listas numeradas o mantener la lista bajo test puede reducir el riesgo.
- **Impacto / esfuerzo:** Bajo / S.

#### DT-40 — Filtro de contenido por palabras clave (POL-10)
- **Estado:** Vigente como heurística aceptada con mitigaciones.
- **Ubicación:** `src-tauri/src/assistant/policy.rs:1-15` (el propio módulo advierte «Plain keyword rules, no model, and so a heuristic, not a boundary»), listas `CREDENTIAL_WORDS`, `SEND_WORDS`, `DESTRUCTIVE_PHRASES`, etc. en `:29-100`; `aether.rs:1240-1262` y `dispatch/global.rs:250` la usan para clasificar tareas.
- **Por qué es deuda:** una reformulación puede evitar que una tarea con palabras de credencial pida máximo permiso; las mitigaciones (switches apagados, auditoría, nada peligroso automático) acotan el daño. La auditoría proponía marcar tareas con palabra de credencial sin «enviar»; decisión de producto.
- **Impacto / esfuerzo:** Medio / M.

#### DT-41 — Escaneo de push por prefijos conocidos (POL-11)
- **Estado:** Vigente como límite documentado.
- **Ubicación:** `src-tauri/src/aether/push_safety.rs:85-140` (`secret_pattern` por prefijos de tokens conocidos + PEM/PGP; `inspect_outgoing` escanea commits salientes).
- **Por qué es deuda:** reduce accidentes, no exfiltración deliberada; la auditoría sugiere entropía en líneas añadidas. Bajo impacto y documentado en el propio módulo.
- **Impacto / esfuerzo:** Bajo / M.

#### DT-42 — `dispatch_mission` rutinario salta la confirmación con los interruptores de autonomía (POL-7)
- **Estado:** Vigente (decisión de producto pendiente).
- **Ubicación:** `src-tauri/src/aether/dispatch/tools.rs:770-790`: `settings_allow = auto_spawn && auto_message` (autonomía efectiva por proyecto); `routine` exige misión no-folder, sin `live_run_id`, no explícita, sin peligro, tarea simple y carpeta local guardada; si `routine && (typed || (settings_allow && budget.exceeded.is_none()))` ejecuta `run_op` sin `ask_op`.
- **Por qué es deuda:** con `auto_spawn` y `auto_message` activos, el modelo puede crear rama/worktree, lanzar agente y escribir hasta 800 caracteres sin clic, un permiso mayor que el nombre de los ajustes; el prompt todavía promete que Radar pregunta. La auditoría proponía condicionarlo a `auto_spawn` solo y dejar constancia visible/auditada de que se ejecutó sin preguntar.
- **Impacto / esfuerzo:** Medio / S-M.

---

## Contraste: documentado que quedó resuelto, parcial o ya no aplica

| Fuente / item | Estado actual | Evidencia |
|---|---|---|
| `aether-copilot-plan.md`: capacidades de Tauri no limitan comandos propios (L13) | **No aplica**: la app de escritorio Tauri fue eliminada | `docs/ARCHITECTURE.md:32`; `src-tauri/Cargo.toml` sin dependencias Tauri y `crate-type = ["rlib"]`; no existen `tauri.conf.json`, `capabilities/` ni `invoke_handler` en el código. Quedan guardas legadas en `aether/edit/paths.rs:211,230` y tests (`DT-19`). |
| `aether-copilot-plan.md`: evento sin consumidor en la UI ni test es deuda | **No aplica al literal de la UI Tauri**; la regla sigue siendo buena práctica para eventos nuevos | La UI web ya no existe; en la TUI actual `AetherEvent` se consume en `tui/chat.rs`, `tui/chat/panel.rs`, `tui/chat/constellation/plan.rs`, `tui/chat/panel/voice.rs` y tiene tests. No se identificó un evento `AetherEvent` sin consumidor. |
| `aether-refocused-roadmap.md:220` criterio 5: fallo del Job Object impide ejecutar el check | **Implementado en `verify::exec`**; no en el host de terminales | `verify/exec.rs:536-538,570-577`; contraste con `DT-01`. |
| `odd/tasks/aether-refocused.md` L20 (j): `exec.rs` duplica Job + `NtResumeProcess` | **Parcial**: `exec` usa `terminal::sys::Job`, pero duplica `NtResumeProcess`; además hay más copias | `DT-02`. |
| `odd/tasks/aether-refocused.md` L20 (k): hilo lector fugado en `join_within` | **Vigente** | `DT-03`. |
| `odd/tasks/aether-refocused.md` L20 (a,b,c,e,g,h,l): límites conocidos del ejecutor (Job solo contiene descendientes; no es sandbox; opciones que ejecutan código; redacción heurística; enlaces SMB; asignación fallida probada con dobles; reloj) | **Límites declarados** | Se mantienen documentados en `odd/tasks/aether-refocused.md` L20 y en `docs/aether-refocused-roadmap.md:220-222`; no se listan como deuda accionable salvo `DT-03`/`DT-04` y tests temporales (`DT-14`). |
| Auditoría BE-1 (`agy_watcher` relee defaults/history cada 500 ms sin caché) | **Resuelto** | `agy_watcher.rs:248-256` (`defaults_memo`, `mirrors_memo`, `remembered`) |
| Auditoría BE-9 (`pi_watcher` reconstruye linaje cada 2 s) | **Resuelto** | `pi_watcher.rs:126-190` (`TaskRead` con caché por `len`/`modified` y `task_reads`) |
| Auditoría BE-12 (`codex_watcher` recorre todo el árbol cada ~1 s bajo lock) | **Resuelto** | `codex_watcher.rs:215-285` (`Listing` con caché por mtime y `RELIST_EVERY = 30 s`) |
| Auditoría TUI-9 (`help_bounds` obsoleto tras redimensionar) | **Resuelto** | `tui.rs:4750-4761` (`measure_help` actualiza `help_bounds` y `doc_sections` en cada render) |
| Auditoría TUI-12 (`sync_mentions`/`sync_own_commands` por tecla con lectura de disco) | **Parcial** | `sync_own_commands` ahora está limitado a `OWN_COMMANDS_EVERY = 1 s` (`tui.rs:1854-1868`); `sync_mentions` recalcula candidatos por llamada (`tui.rs:1882-1900`) pero la lista de archivos se sirve de `board.mention_files` fuera del hilo. |
| Auditoría UX-9 (raíces solo por chat) | **Resuelto** | Comando `/roots` en la TUI (`tui/commands.rs:96`, `tui/commands/direct.rs:534-545`, docs `aether-tui-commands.md:121`) |
| Auditoría TD-2 (`npm test` dependía de un `.tmp/native-activity` escrito por `cargo test`) | **No aplica** | La UI fue eliminada; `package.json:5` ejecuta solo pruebas de `scripts/` con directorios propios (`mkdtemp`/`tmpdir`). |
| Auditoría TD-3 (tests de UI con DOM falso) | **No aplica** | No existe `ui/` ni los `*.test.cjs` de UI citados; las pruebas JS actuales son de `scripts/`. |
| Auditoría TD-4 (tests que buscan texto en CSS/fuentes) | **No aplica en los sitios citados**; queda la variante de tests de estilo/prompt en la TUI | No hay `ui/`; sí hay tests de estilo de la TUI (`tui/chat/tests.rs`, `tui/detail/tests.rs`) y aserciones de texto de estilo de prompt (`aether/tests.rs:3415-3420`), que son de otra naturaleza. |
| Auditoría TD-6/TD-12 (tests monolíticos, scratch duplicado, temporales sin limpiar) | **Vigente** | `DT-11`, `DT-12`, `DT-15`. |
| Auditoría TD-7/TD-8 (reloj real, `USERPROFILE` real, `set_var` global) | **Parcial** | `DT-14`. |
| Auditoría TD-10 (`allow(dead_code)` obsoleto y `DEFAULT_TIMEOUT` duplicado) | **Vigente** | `DT-20`. |
| Auditoría TD-11 (~37 HTML de prototipos en `scripts/` y `design/`) | **No aplica** | 0 `.html`/`.htm` en `scripts/`; `design/` no existe. |
| Auditoría UX-10/UX-12, UX-1..4, UX-7, etc. de la UI de escritorio | **No aplica** a la UI eliminada | Solo queda el archivo huérfano `src-tauri/src/tray/tests.rs` (`DT-20`). |
| Auditoría BE-3 (`notify.rs` aviso descartado no se reofrece) | **Decisión de producto documentada** | El docstring de `offer` (`notify.rs:147-148`) declara el comportamiento intencional; no se cuenta como deuda salvo que producto decida reprogramarlo. |

## Cobertura del brief de mantenimiento (WU-01 a WU-23)

- **WU-01 licencia:** pendiente (`DT-18`).
- **WU-02 warnings:** pendiente; empeoró de 24 a 45 (`DT-16`).
- **WU-03 perfil de test / WU-04 `enum Engine`:** WU-04 parcial (tabla `registry` y `api::Engine`, sin enum total ni router exhaustivo: `DT-06`); WU-03 no se midió aquí.
- **WU-05 testkit / WU-06 HTTP / WU-07 CLI / WU-08 tabla / WU-09 conformidad:** WU-07 tiene avance real con el runner común `opencode_process`; WU-08 tiene la tabla `registry::EngineInfo`; WU-05, WU-06, WU-09 pendientes (`DT-05`, `DT-08`, `DT-12`).
- **WU-10 frescura de modelos:** pendiente el aviso/`AETHER_MODELS_MAX_AGE_DAYS`; el catálogo ya tiene `source`/fecha y discovery (`DT-19`). WU-10b (MCP nativo AGY): existe `assistant_agy_native.rs` y runners nativos, pero no `docs/perf/agy-mcp-spike.md` en esta rama; revisar si el entregable documental se perdió. WU-10c cuota AGY: pendiente (`DT-07`).
- **WU-11/WU-12/WU-13/WU-14/WU-15/WU-16/WU-17/WU-18:** pendientes sus equivalentes de tiers/testkit/partición/CI/mutación/invariantes (`DT-11` a `DT-15`, `DT-17`). No se encontró `cargo-mutants` ni `docs/testing.md`.
- **WU-19/WU-20 partir producción:** pendiente (`DT-33`).
- **WU-21 rename del proyecto:** no ejecutado (`src-tauri`, `agent-radar`, `radar_memory.db` siguen igual; decisión del usuario).
- **WU-22 ADR/CONTRIBUTING:** pendiente (`DT-19`).
- **WU-23 rustfmt/clippy:** pendiente (`DT-17`; no hay `rustfmt.toml` ni `fmt --check` en CI).

## Mapa de ataque sugerido (propuesta, no vinculante)

Sin cambiar el orden que decida el usuario, los bloques con mejor relación impacto/esfuerzo para empezar serían:

1. **Cierres rápidos y baratos:** `DT-01` (avisar fallo de Job), `DT-18` (licencia), `DT-31` (modo `O` no debe cerrar la TUI), `DT-20` (borrar `tray/tests.rs`, deduplicar `DEFAULT_TIMEOUT`), `DT-23`/`DT-36`/`DT-37` (guardas acotadas), `DT-19` (actualizar línea base y docs obsoletas).
2. **Contención y fiabilidad:** `DT-02` (un solo helper de Job/suspensión), `DT-03` (lector acotado con parada), `DT-09`/`DT-10` (migraciones + WAL con prueba multi-proceso), `DT-21` (helper de lock tolerante).
3. **Proveedores y tests:** `DT-06` (enum total), `DT-05` (transporte HTTP/SSE único y testkit), `DT-11`/`DT-12`/`DT-13` (partir tests, testkit, tiers/nextest), `DT-16`/`DT-17` (warnings + clippy/fmt).
4. **Seguridad y autonomía (requieren decisión de producto):** `DT-34` (git config), `DT-35` (egresos), `DT-42` (confirmación de misiones rutinarias), `DT-38`/`DT-39`/`DT-40`/`DT-41` (heurísticas y confirmaciones).
5. **Rendimiento y estructura:** `DT-22` (watcher OpenCode), `DT-25`/`DT-26` (locks fuera de entrega/fan-out), `DT-27`/`DT-28` (caché de la TUI), `DT-33` (partir `aether.rs`/`tui.rs`/`run_loop_hosted`).

---

## Anexo A — Warnings actuales de `cargo check`

Salida de `cargo check --manifest-path src-tauri/Cargo.toml --message-format short` en `3db87e7` (exit 0; 45 warnings del crate `agent-radar` lib):

| # | Ubicación | Warning |
|---:|---|---|
| 1 | `src-tauri/src/engram.rs:24` | unused import `ProjectIdentity` |
| 2 | `src-tauri/src/setup/provider.rs:7` | unused import `Provider` |
| 3 | `src-tauri/src/aether/pipeline/coordinator.rs:156` | unused variable `epoch` |
| 4 | `src-tauri/src/aether.rs:1328` | type `Guests<'_>` is more private than `fit_prompt` (`pub(crate)`) |
| 5 | `src-tauri/src/assistant_compat.rs:33` | type `registry::EngineInfo` more private than `CompatProvider::for_row` (`pub`) |
| 6 | `src-tauri/src/assistant_compat.rs:38` | type `registry::EngineInfo` more private than `CompatProvider::new` (`pub`) |
| 7 | `src-tauri/src/native_transcript.rs:810` | `PrefixHash` more private than `Resumed::hash` (`pub(crate)`) |
| 8 | `src-tauri/src/native_transcript.rs:812` | `PrefixHash` more private than `Stopped::hash` (`pub(crate)`) |
| 9 | `src-tauri/src/tui.rs:4102` | `TreeLine` more private than `orbit_hit_map` (`pub(crate)`) |
| 10 | `src-tauri/src/tui.rs:4102` | `Travel` more private than `orbit_hit_map` (`pub(crate)`) |
| 11 | `src-tauri/src/aether.rs:608` | field `launch_note` never read |
| 12 | `src-tauri/src/aether.rs:1917` | methods `with_checkpoints` and `take_skips` never used |
| 13 | `src-tauri/src/aether/native_tools.rs:111` | function `native_rules` never used |
| 14 | `src-tauri/src/aether/native_turn.rs:569` | methods `native_turn` and `native_turn_within` never used |
| 15 | `src-tauri/src/aether/conversation.rs:136` | method `new_persistent_conversation` never used |
| 16 | `src-tauri/src/aether/dispatch/comparison_verdict.rs:19` | variant `Mixed` never constructed |
| 17 | `src-tauri/src/aether/dispatch/models.rs:334` | function `advise` never used |
| 18 | `src-tauri/src/aether/dispatch/tools.rs:326` | method `mission_unchanged` never used |
| 19 | `src-tauri/src/aether/dispatch/tools.rs:366` | function `mission_changes` never used |
| 20 | `src-tauri/src/aether/prefetch.rs:191` | function `terminal_seed` never used |
| 21 | `src-tauri/src/aether/console_queue.rs:68` | method `try_iter` never used |
| 22 | `src-tauri/src/aether/launch_selection.rs:522` | method `text` never used |
| 23 | `src-tauri/src/aether/project_state/adapter.rs:197` | variant `None` never constructed |
| 24 | `src-tauri/src/assistant/lookups/local.rs:315` | method `len` never used |
| 25 | `src-tauri/src/assistant/engine.rs:397` | method `set_reviewer` never used |
| 26 | `src-tauri/src/assistant/registry.rs:101` | variants `MaxTokens` and `MaxCompletionTokens` never constructed |
| 27 | `src-tauri/src/assistant/api.rs:26` | associated function `from_key_target` never used |
| 28 | `src-tauri/src/tui/chat.rs:674` | associated function `from_history` never used |
| 29 | `src-tauri/src/tui/chat.rs:2965` | function `user_fold_spots` never used |
| 30 | `src-tauri/src/tui/chat.rs:2976` | function `total_rows` never used |
| 31 | `src-tauri/src/tui/chat/panel.rs:118` | field `direct_api` never read |
| 32 | `src-tauri/src/tui/chat/panel.rs:294` | method `current_turns` never used |
| 33 | `src-tauri/src/tui/chat/panel.rs:676` | methods `observe_host`, `has_direct_api_model`, `with_memory_state` and `submit` never used |
| 34 | `src-tauri/src/tui/chat/panel/conversation.rs:225` | method `show_current` never used |
| 35 | `src-tauri/src/tui/chat/code_view.rs:97` | associated items `new` and `line_numbers` never used |
| 36 | `src-tauri/src/tui/commands.rs:207` | associated functions `for_line_with` and `for_line_with_hints` never used |
| 37 | `src-tauri/src/tui/hud.rs:312` | function `status_bar` never used |
| 38 | `src-tauri/src/tui/keys.rs:1680` | method `take_secret` never used |
| 39 | `src-tauri/src/tui/layout.rs:240` | constant `RAIL_SHARE` never used |
| 40 | `src-tauri/src/tui/layout.rs:241` | constant `CHAT_SHARE` never used |
| 41 | `src-tauri/src/tui/layout.rs:242` | constant `RIGHT_SHARE` never used |
| 42 | `src-tauri/src/tui/layout/columns.rs:93` | method `ratios` never used |
| 43 | `src-tauri/src/tui/quota.rs:238` | method `text` never used |
| 44 | `src-tauri/src/tui/roster.rs:737` | function `rail_gutter` never used |
| 45 | `src-tauri/src/tui/tree.rs:175` | method `project_id` never used |
