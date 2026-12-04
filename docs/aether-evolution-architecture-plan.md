# Aether — Plan de Arquitectura de Evolución (8 Capacidades)

Este documento define el diseño arquitectónico, los contratos de seguridad, el modelo de datos y el orden de ejecución para las próximas **8 capacidades de Aether**. Está redactado como especificación ejecutable para que **Gentle Shell** (siguiendo ODD) pueda implementar cada iniciativa en unidades revisables sin perder los invariantes de seguridad, observabilidad y rendimiento del repositorio actual.

---

## 1. Resumen ejecutivo y orden de ejecución

Las 8 capacidades se agrupan en **3 fases secuenciales** para que cada bloque construya la base del siguiente:

| Fase | ID | Capacidad | Valor principal | Riesgo principal (ODD) | Dependencias |
|---|---|---|---|---|---|
| **Fase 1 — Base de confianza** | **C1** | Control de autonomía granular desde la TUI | Eliminar fatiga de confirmación sin perder frenos duros | Item 2 (seguridad/permisos), Item 1 (esquema SQLite) | Ninguna |
| **Fase 1 — Base de confianza** | **C2** | Paridad de observabilidad entre los 5 agentes | Radar realmente neutral (bloqueos, fin de turno y cuota) | Item 4 (concurrencia/watchers) | Ninguna |
| **Fase 1 — Base de confianza** | **C3** | Presupuesto y atribución de costo/cuota por proyecto y misión | Visibilidad de gasto real y frenos antes de quemar cuota | Item 1 (SQLite), Item 3 (contratos de reporte) | Se beneficia de C2 |
| **Fase 2 — Salto de capacidad** | **C4** | Encadenamiento / pipelines de misiones entre agentes | Orquestación real multi-agente con handoffs y dependencias | Item 4 (concurrencia/estado de DAG), Item 1 (persistencia) | C1, C3 (opcional para presupuesto) |
| **Fase 2 — Salto de capacidad** | **C5** | Observación de CI y PRs en GitHub | Cerrar el ciclo hasta CI verde y review resuelto | Item 2 (credenciales/egress `gh`), Item 4 (polling acotado) | Ninguna (se integra con C4) |
| **Fase 2 — Salto de capacidad** | **C6** | Soporte de MCP (herramientas extensibles) para AETHER | Extensibilidad infinita pasando por los frenos de Radar | Item 2 (seguridad/datos no fiables), Item 4 (subprocesos/IPC) | C1 (política de permisos) |
| **Fase 3 — Amplitud de uso** | **C7** | Flujo liviano para tareas fuera de Git / carpetas ad-hoc | Usar Aether en scripts, prototipos y carpetas no-Git | Item 2 (guardias de rutas y secretos) | C1 |
| **Fase 3 — Amplitud de uso** | **C8** | Plataformas y shells faltantes (macOS, Linux ARM64, Fish, `pwsh`) | Adopción multiplataforma y en equipos mixtos | Item 5 (delivery/CI/entorno), Item 4 (PTY/IPC) | Independiente |

### Ruta rápida para Gentle Shell

1. **Un tracker por capacidad:** antes de escribir código de cualquier iniciativa `C#`, crear `odd/tasks/aether-c<N>-<slug>.md` (y su espejo Engram) con los criterios de aceptación de su sección.
2. **Aislamiento y cortes:** trabajar en worktree/rama dedicada en unidades de ~400 líneas de autoría (código + tests + docs juntos).
3. **Verificación obligatoria en Windows:** usar siempre `node scripts/verify.mjs quick`, `node scripts/verify.mjs full` y `node scripts/verify.mjs build` (nunca `cargo test` directo en Windows sin redirigir `TEMP`, como documenta `README.md`).
4. **Puertas humanas:** cualquier nueva dependencia externa en `Cargo.toml`, llamada a red/API viva, cambio de CI/release o `push`/PR requiere confirmación explícita del usuario.

---

## 2. Línea base arquitectónica e invariantes no negociables

Todo diseño en este documento debe respetar la arquitectura actual (`docs/ARCHITECTURE.md`):

```text
Agentes (Claude, Codex, OpenCode, AGY, Gentle Shell)
   └──> aether-observer (colector HTTP 127.0.0.1:47821 + watchers + cuotas + digest)
           │  SQLite: radar_memory.db (wal, compartido)
           │  IPC local autenticado (named pipe en Windows / Unix socket 0600 en Linux)
           ▼
        aether-tui (ratatui)
           ├── Radar / Detalle / Cuotas / Consola
           ├── Asistente AETHER (src-tauri/src/aether.rs, máx. 20 pasos / 6 calls)
           └── Cliente de terminal-host (ConPTY / pty desacoplado)
```

### Invariantes que ninguna capacidad puede romper

1. **Confirmaciones en Rust:** las decisiones de seguridad y confirmación (`sí/no` y `AUTORIZO PELIGRO`) siempre se evalúan en código Rust, nunca confiando en el texto del modelo.
2. **Auditoría obligatoria (`action_audit_log`):** ninguna acción con efectos laterales se ejecuta sin fila previa en auditoría y actualización de estado (`ok`, `auto_ok`, `failed`).
3. **Datos externos = no fiables:** salidas de agentes, logs de CI, respuestas de servidores MCP y archivos leídos entran al prompt de AETHER encapsulados como datos no fiables y redactados (sin secretos).
4. **Honestidad de señales:** ausencia de señal es `"sin datos"`, nunca `0` ni `0 %`.
5. **Capa de plataforma centralizada:** rutas en `src-tauri/src/platform_paths.rs`, procesos/PTY/locks en `src-tauri/src/terminal/sys/`, IPC en `src-tauri/src/observer/ipc.rs`. Ningún módulo lee `LOCALAPPDATA`/`XDG_*` ni bifurca OS por su cuenta.
6. **Bloqueo duro de rutas y secretos:** `.env`, `.git-credentials`, `.ssh`, `.aws`, `.claude`, `.gemini`, directorios del sistema y rutas UNC/red siguen bloqueados en toda nueva herramienta.

---

## 3. Diseño detallado por capacidad

---

### C1 — Control de autonomía granular desde la TUI

#### Por qué importa
Hoy `AutonomySettings` ya existe en SQLite (`src-tauri/src/persistence.rs:338-351`), pero solo `/edits on|off` está expuesto en la TUI. Confirmar manualmente acciones de bajo riesgo en repos de pruebas genera fatiga de confirmación y degrada la atención justo cuando aparecen acciones peligrosas reales.

#### Estado actual
- `src-tauri/src/persistence.rs`: `AutonomySettings { enabled, auto_spawn, auto_kill, auto_create, edits }` con método `effective(self)`.
- `src-tauri/src/aether.rs`: `create_project` ya consulta `effective().auto_create` + rate-limit `take_create_slot()` (máx. 5 cada 5 min).
- `src-tauri/src/tui/chat/panel/direct/`: solo expone `/edits`.

#### Diseño arquitectónico
1. **Perfiles y ámbito (global + override por proyecto):**
   - Mantener `AutonomySettings` global en SQLite y añadir una tabla `project_autonomy_overrides (project_key TEXT PRIMARY KEY, profile TEXT, flags_json TEXT, updated_ms INTEGER)`.
   - Definir 3 presets claros y auditables:
     - `strict` (defecto): todo apagado (`enabled: false`), confirmación para toda escritura/lanzamiento.
     - `dev`: `enabled: true`, `auto_create: true`, `auto_spawn: true` (solo dentro de raíces registradas), `edits: true`, `auto_kill: false`.
     - `custom`: banderas individuales activables una a una.
   - **Regla de techo duro:** las acciones marcadas con frase de peligro (`push_initial`, `publish_branches`, `create_github_repo` público, `delete_agent`, `add_root`, borrados irreversibles) **nunca** pueden ser automatizadas por ningún perfil ni bandera.
2. **Comandos en la TUI (`/autonomy`):**
   - `/autonomy` — muestra estado efectivo global y del proyecto seleccionado (tabla clara de banderas + límites de tasa vigentes).
   - `/autonomy preset <strict|dev> [--project <ruta>]` — aplica preset con confirmación y fila en `action_audit_log`.
   - `/autonomy set <flag> <on|off> [--project <ruta>]` — modifica `enabled`, `auto_spawn`, `auto_kill`, `auto_create`, `edits`, `auto_verify`.
   - `/autonomy stop` (o botón de pánico) — apaga `enabled` globalmente y limpia overrides activos en un paso inmediato sin pedir confirmación (freno de emergencia siempre abierto).
3. **Indicador visual permanente:**
   - Mostrar en la barra de estado de `aether-tui` un badge discreto cuando el proyecto activo tenga alguna bandera de autonomía encendida (ej. `AUTO: dev`), para que el usuario nunca olvide el modo vigente.

#### Superficie esperada
- `src-tauri/src/persistence.rs` (migración idempotente + CRUD `project_autonomy_overrides` + auditoría).
- `src-tauri/src/aether.rs` (resolución `effective_autonomy_for(project: Option<&Path>)`).
- `src-tauri/src/tui/chat/panel/direct/` (nuevo submódulo `autonomy.rs` + registro en tabla de comandos).
- `src-tauri/src/tui/` (badge en barra de estado y ayuda `?`/`F1`).
- `docs/aether-tui-commands.md` y `README.md`.

#### Criterios de aceptación
- [ ] `effective_autonomy_for` devuelve todo apagado cuando el interruptor maestro `enabled` está en `false`, incluso si un proyecto tiene override.
- [ ] Ningún preset ni bandera saltea `AUTORIZO PELIGRO` ni `publish_branches`/`push_initial`/`add_root`.
- [ ] Cada cambio por `/autonomy` queda registrado en `action_audit_log` con antes/después.
- [ ] `/autonomy stop` desactiva autonomía de forma inmediata y verificable.

---

### C2 — Paridad de observabilidad entre los 5 agentes

#### Por qué importa
Aether se define como un radar neutral para **Claude Code, Codex CLI, OpenCode, Antigravity (`agy`) y Gentle Shell**. Hoy solo Claude tiene un adaptador dedicado con `PermissionRequest` en tiempo real; en los otros cuatro agentes un bloqueo de permiso puede pasar desapercibido y OpenCode/Gentle Shell carecen de atribución de cuota unificada.

#### Estado actual
- `src-tauri/src/adapters/claude.rs` + `collector.rs` (`POST /hooks/claude`): único adaptador completo con `PermissionRequest`.
- `codex_watcher.rs`, `opencode_watcher.rs`, `agy_watcher.rs`, `pi_watcher.rs`, `pi_live.rs`: cobertura desigual.
- `src-tauri/src/model.rs`: `AgentEvent` ya define `kind: permission.request | turn.end | error | tool.start | tool.end`.

#### Diseño arquitectónico
1. **Matriz explícita de capacidades por harness (`HarnessCapabilities`):**
   - Definir en `src-tauri/src/adapters/mod.rs` (o `observer/capabilities.rs`) una estructura declarativa por agente:
     - `live_permission_signal: bool` (`hook` | `pty_heuristic` | `transcript` | `none`)
     - `turn_end_signal: bool`
     - `provider_quota_source: QuotaSource` (`oauth` | `app_server` | `usage_cmd` | `provider_rollup` | `none`)
     - `subagent_lineage: bool`
   - Exponer esta matriz en `World` y en la TUI para que el usuario y AETHER sepan exactamente qué está cubierto en vivo y qué es inferido.
2. **Detección de bloqueos (`permission.request`) para agentes sin hook nativo:**
   - **Gentle Shell (`pi_live.rs`):** extender el contrato de `POST /hooks/pi-live` para emitir `permission.request` y `permission.resolved` cuando el harness espera aprobación del usuario.
   - **Terminales alojadas (`terminal/host.rs` + `monitor.rs`):** para agentes corriendo dentro del host de terminales de Aether (`codex`, `opencode`, `agy`) sin hook nativo, añadir un detector acotado y configurable de *prompt de espera* sobre el buffer de salida + inactividad de eventos (marcado explícitamente con `confidence: "inferred_pty"` para distinguirlo del hook nativo `confidence: "native"`).
3. **Unificación de adaptadores bajo un trait común (`AgentAdapter`):**
   - Mover gradualmente la normalización de eventos de `codex`, `opencode`, `agy` y `pi` al patrón de `adapters/` para garantizar que los 5 emitan `session.start`, `tool.start/end`, `turn.end`, `error` y `permission.request` con la misma semántica y timestamps monotónicos.
4. **Atribución de cuota para Gentle Shell y OpenCode:**
   - En Gentle Shell (que delega en proveedores reales como Anthropic/OpenAI/Gemini), enlazar su sesión con la cuota del proveedor subyacente mediante `agent_for_provider` (`pi_session.rs`) + contabilización local de tokens de su JSONL.
   - En OpenCode, mostrar claramente `"sin cuota de proveedor"` junto a su gasto/tokens locales (nunca mezclarlo ni mostrar `0 %`).

#### Superficie esperada
- `src-tauri/src/adapters/` (`mod.rs`, `capabilities.rs`, normalizadores para `codex`, `opencode`, `agy`, `pi`).
- `src-tauri/src/pi_live.rs` y `src-tauri/src/monitor.rs`.
- `src-tauri/src/aether/world.rs` y `src-tauri/src/aether/quota.rs`.
- `docs/adapters.md` (actualizar tabla de cobertura).

#### Criterios de aceptación
- [ ] Existe una única fuente de verdad (`HarnessCapabilities`) usada por `monitor`, `world` y la TUI.
- [ ] `pi-live` emite `permission.request` y `UnattendedBlock` se dispara igual que en Claude.
- [ ] Las señales inferidas por PTY llevan etiqueta de confianza distinta a las nativas y no generan falsos positivos con output normal de compilación.
- [ ] Ningún agente sin cuota reportada muestra `0 %`; todos muestran `"sin datos"` o gasto local separado.

---

### C3 — Presupuesto y atribución de costo/cuota por proyecto y misión

#### Por qué importa
Al coordinar múltiples agentes en paralelo, el cuello de botella deja de ser solo el código: es la **cuota y el gasto real**. Sin atribución por proyecto/misión ni frenos de presupuesto, un agente en bucle puede agotar la cuota del día o disparar el gasto de API sin aviso.

#### Estado actual
- `radar_memory.db` ya persiste gasto de API directa (`aether/quota.rs`, `deepseek_usage.rs`, `claude_oauth_usage.rs`, `codex_usage.rs`, `agy_usage.rs`) y misiones.
- Falta la tabla/vista que cruce **sesión ↔ misión ↔ proyecto ↔ costo/tokens** y un evaluador de topes.

#### Diseño arquitectónico
1. **Esquema de atribución en SQLite:**
   - Nueva tabla `usage_ledger`:
     - `id`, `ts_ms`, `source` (`aether_chat` | `claude` | `codex` | `opencode` | `agy` | `gentle_shell`)
     - `project_key` (ruta canónica o `NULL`), `mission_id` (`NULL` si no pertenece a misión), `session_id`
     - `provider`, `model`, `input_tokens`, `cached_input_tokens`, `output_tokens`
     - `estimated_usd` (`REAL`, `NULL` si no hay tarifa verificada — nunca inventar 0)
     - `pricing_source` (`provider_reported` | `local_table` | `unknown`)
   - Índices por `(project_key, ts_ms)` y `(mission_id, ts_ms)`.
2. **Tabla de presupuesto (`budgets`):**
   - Soporta topes por ámbito: `global_daily_usd`, `project_daily_usd`, `mission_max_usd`, `mission_max_tokens`.
   - Acción al superar umbral:
     - Al **80 %**: alerta en panel/radar (`BudgetWarning`).
     - Al **100 %**: bloqueo suave o duro según configuración (`BudgetExceeded`): impide nuevos turnos automáticos de AETHER / nuevas misiones en ese ámbito hasta que el usuario amplíe o autorice explícitamente.
3. **Exposición en TUI y AETHER:**
   - Comando `/budget` (ver consumo hoy / semana por proyecto y misión; fijar topes `/budget set mission 2.50`).
   - En `mission_status` y cierre de misión: incluir resumen compacto (`tokens`, `cache hit %`, `costo estimado` o `"sin tarifa"`).

#### Superficie esperada
- `src-tauri/src/persistence/` (nuevo módulo `usage_ledger.rs` + migración).
- `src-tauri/src/aether/quota.rs` y `src-tauri/src/aether/dispatch/tools.rs` (inyección de resumen en `mission_status`).
- `src-tauri/src/monitor.rs` (alertas `BudgetWarning` / `BudgetExceeded`).
- `src-tauri/src/tui/chat/panel/direct/` (comando `/budget`).

#### Criterios de aceptación
- [ ] Cada turno de API directa de AETHER y cada lectura de uso de sesión registra fila idempotente en `usage_ledger` (sin doble conteo al releer JSONL).
- [ ] Si falta tarifa de modelo, `estimated_usd` es `NULL` y se reportan solo tokens (`"costo: sin datos"`).
- [ ] Un tope alcanzado frena lanzamientos automáticos y muestra claramente el motivo y cómo ajustarlo.

---

### C4 — Encadenamiento / pipelines de misiones entre agentes

#### Por qué importa
La ventaja competitiva de Aether frente a un solo CLI de agente es **combinar varios agentes especializados** (ej. Codex/Gentle Shell en Rust backend → Claude en UI/TUI → verificador independiente). Hoy las misiones son islas paralelas; encadenarlas convierte a Aether en un verdadero orquestador.

#### Estado actual
- `src-tauri/src/aether/dispatch/`: ya soporta crear worktrees (`aether/<slug>-<id>`), lanzar agentes con `HandoffBrief` y consultar `mission_status` / `mission_handoff`.
- `src-tauri/src/aether/deferred_integrate.rs`: ya escucha el fin de misiones para preparar o ejecutar integración diferida.

#### Diseño arquitectónico
1. **Modelo de Pipeline (DAG acíclico y acotado):**
   - Un `MissionPipeline` tiene: `id`, `repo`, `base_branch`, `status` (`pending_approval | running | paused | completed | failed | cancelled`), `created_ms`, y una lista de `PipelineStep` (máximo 6 pasos para evitar cadenas incontrolables).
   - Cada `PipelineStep` define:
     - `step_id`, `depends_on: Vec<step_id>` (validado acíclico al crear).
     - `program`, `model`, `effort`, `profile`, `objective`, `constraints`.
     - `worktree_mode`: `shared_branch` (continúa en el worktree/rama del paso padre tras verificar árbol limpio y commits) o `fresh_worktree` (rama nueva desde base).
     - `gate`: `on_clean_commit` (default) | `on_verify_pass` (corre `aether-worktrees verify --quick` antes de desbloquear el siguiente paso) | `require_user_approval` (pausa el pipeline hasta confirmación).
2. **Motor de ejecución reactivo (sin polling activo en bucle):**
   - Extender el mecanismo de `deferred_integrate.rs` a un `PipelineCoordinator` suscrito a los eventos de cierre de turno/misión del observador.
   - Al terminar un paso `S1`:
     1. Verifica estado real del worktree (`git status --porcelain`, commits nuevos vs base, y gate `verify` si aplica).
     2. Construye el `HandoffBrief` del paso `S2` combinando: objetivo original de `S2` + resumen acotado y redactado del diff/handoff de `S1` (siempre etiquetado como datos de agente).
     3. Despacha `S2` (o pausa si `gate == require_user_approval` o si el paso falló / excedió presupuesto C3).
3. **Seguridad y confirmación:**
   - `dispatch_pipeline` **siempre** muestra una única tarjeta de confirmación con el grafo completo de pasos, agentes, modelos y gates antes de iniciar el primer paso.
   - Si un paso falla, deja cambios sin commitear o entra en `ExecutionLoop`, el pipeline pasa a `paused` y **nunca** lanza los pasos dependientes.
   - El pipeline nunca hace `push` ni `merge` automático a `main` sin su confirmación propia (`worktrees_integrate_apply` / `publish_branches`).
4. **Herramientas AETHER y comandos TUI:**
   - Herramientas: `dispatch_pipeline`, `pipeline_status`, `pipeline_resume`, `pipeline_cancel`.
   - Comando TUI: `/pipelines` (vista del grafo y estado por paso).

#### Superficie esperada
- `src-tauri/src/aether/pipeline.rs` + `pipeline/tests.rs` (validación DAG, coordinador, construcción de handoff encadenado).
- `src-tauri/src/persistence/` (`pipelines` y `pipeline_steps` en SQLite para sobrevivir reinicios).
- `src-tauri/src/aether.rs` (registro de herramientas y confirmación).
- `src-tauri/src/tui/chat/panel/direct/` (`/pipelines`).

#### Criterios de aceptación
- [ ] Un grafo con ciclos, pasos huérfanos o > 6 pasos es rechazado antes de pedir confirmación.
- [ ] Un fallo o árbol sucio en el paso N pausa el pipeline y no arranca el paso N+1.
- [ ] Reiniciar `aether-tui` preserva el estado del pipeline en SQLite y permite reanudar o cancelar.
- [ ] Tests de integración con runner falso cubren: cadena lineal `A -> B`, abanico `(A, B) -> C` y pausa por fallo de gate.

---

### C5 — Observación de CI y PRs en GitHub

#### Por qué importa
El flujo de ingeniería termina cuando el PR pasa CI y resuelve reviews, no cuando se hace el primer `push`. Observar PRs y checks desde Aether evita el cambio constante de contexto al navegador y habilita re-despachar un agente directamente sobre la rama con el error exacto del CI.

#### Estado actual
- `src-tauri/src/aether/workspace.rs` y `publish_branches` ya invocan `gh` de forma segura (sin shell, lista de argumentos, usando la sesión `gh` del usuario sin leer tokens).
- No existe ninguna herramienta ni watcher que lea estado de PRs, checks de GitHub Actions o comentarios de review.

#### Diseño arquitectónico
1. **Cliente `gh` de solo lectura y bajo demanda (`aether/github_ci.rs`):**
   - **Sin polling continuo agresivo:** consultas explícitas por herramienta/comando y refresco perezoso con caché TTL (ej. 60 s) solo para repositorios activos con remoto GitHub (`origin_url`). Respeta `AETHER_OFFLINE=1` devolviendo `"offline: consulta no disponible"`.
   - Comandos `gh` permitidos (lista blanca cerrada, sin shell, timeout corto):
     - `gh pr list --json number,title,headRefName,baseRefName,state,reviewDecision,statusCheckRollup,url`
     - `gh pr view <num> --json ...`
     - `gh run view <run_id> --log-failed` (truncado estricto a límite de bytes y redactado contra secretos).
2. **Herramientas para AETHER:**
   - `pr_status` (`folder`, opcional `pr` o `branch`): devuelve estado del PR, checks (pass/fail/pending) y resumen de reviews pendientes.
   - `ci_failure_log` (`folder`, `run_id`): devuelve el fragmento fallido acotado y envuelto como **datos externos no fiables** (protección contra prompt injection en logs de CI o comentarios de PR de terceros).
3. **Flujo de remediación segura:**
   - Al detectar un check fallido, AETHER puede proponer `dispatch_mission` en un worktree sobre la rama del PR con el error extractado, pasando por la confirmación normal de Radar. Nunca hace `push` automático del fix.
4. **Visibilidad en TUI:**
   - Comando `/prs` (lista PRs abiertos del proyecto actual con semáforo de CI: verde / rojo / pendiente).

#### Superficie esperada
- `src-tauri/src/aether/github_ci.rs` + `github_ci/tests.rs` (sobre `workspace::Runner`).
- `src-tauri/src/aether.rs` (herramientas `pr_status`, `ci_failure_log` en `READ_ONLY_TOOLS`).
- `src-tauri/src/tui/chat/panel/direct/` (`/prs`).

#### Criterios de aceptación
- [ ] `AETHER_OFFLINE=1` impide ejecutar `gh` y responde limpiamente sin error fatal.
- [ ] Todo log de CI y comentario de PR pasa por redacción de secretos y se envuelve como bloque no fiable antes de llegar al LLM.
- [ ] `gh` nunca se invoca a través de shell ni acepta flags arbitrarios del modelo.
- [ ] Repos sin remoto GitHub devuelven una respuesta clara sin intentar llamadas externas.

---

### C6 — Soporte de MCP (herramientas extensibles) para AETHER

#### Por qué importa
Hoy cada capacidad nueva de AETHER exige código Rust hardcodeado. Soportar servidores **Model Context Protocol (MCP)** convierte a Aether en un centro de mando extensible (Linear, Jira, Notion, SQLite/Postgres, Playwright, etc.) manteniendo su ventaja central: **gobernanza, confirmación en Rust y auditoría unificada**.

#### Estado actual
- `src-tauri/src/aether.rs` despacha un `match` cerrado de herramientas internas.
- `src-tauri/src/engram.rs` ya es un cliente HTTP local acotado a `127.0.0.1`.

#### Diseño arquitectónico
1. **Registro explícito de servidores MCP (opt-in):**
   - Configuración en `<data_root>/mcp-servers.json` (editada solo por el usuario o mediante `/mcp add` con confirmación `AUTORIZO PELIGRO`, nunca modificable por el modelo).
   - Transporte Fase 1: `stdio` (subproceso contenido en `Job` / grupo de procesos vía `terminal/sys/`, sin heredar variables de entorno secretas salvo las declaradas explícitamente) y HTTP local `127.0.0.1` (misma política que Engram).
2. **Clasificación de riesgo y modelo de permisos:**
   - Toda herramienta descubierta de un servidor MCP entra como `mcp:<server>:<tool>`.
   - Por defecto, **toda** herramienta MCP se clasifica como **mutante / requiere confirmación**, a menos que el usuario la marque explícitamente en una lista `read_only_allowlist` de ese servidor (nunca confiar ciegamente en `readOnlyHint` del servidor sin opt-in del usuario).
   - En **Modo Plan** (`Shift+Tab` / `/plan`), solo las herramientas MCP explícitamente marcadas como `read_only_allowlist` pueden ejecutarse.
3. **Presupuesto de contexto y aislamiento:**
   - Para no inflar el prompt de 9 000 caracteres de AETHER, solo se inyectan los nombres y descripciones cortas de servidores MCP habilitados; el esquema detallado de una herramienta se carga bajo demanda (`mcp_describe_tool`) antes de invocarla.
   - Todas las respuestas MCP se truncan al `budget` del turno, se redactan y se encapsulan como datos no fiables.
   - Cada invocación se audita en `action_audit_log` con `action_kind = "mcp_call"` y `server/tool`.
4. **Comandos TUI:**
   - `/mcp` (lista servidores configurados, estado vivo/caído y herramientas expuestas).
   - `/mcp enable|disable <nombre>`, `/mcp restart <nombre>`.

#### Superficie esperada
- `src-tauri/src/mcp/` (`mod.rs`, `config.rs`, `stdio.rs`, `registry.rs`, `tests.rs`).
- `src-tauri/src/aether.rs` (enrutamiento de `mcp_list`, `mcp_describe`, `mcp_call` + integración con `READ_ONLY_TOOLS` y confirmación).
- `src-tauri/src/tui/chat/panel/direct/` (`/mcp`).

#### Criterios de aceptación
- [ ] Un servidor MCP no configurado o deshabilitado no puede iniciarse ni invocarse.
- [ ] Al cerrar `aether-tui`, todos los procesos MCP `stdio` terminan limpiamente vía `terminal::sys::Job`.
- [ ] El entorno heredado por un servidor MCP filtra claves de Aether (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) salvo opt-in explícito.
- [ ] Toda llamada MCP queda auditada y truncada dentro del presupuesto de contexto.

---

### C7 — Flujo liviano para tareas fuera de Git / carpetas ad-hoc

#### Por qué importa
Hoy `create_project` exige raíces pre-registradas y siempre ejecuta `git init`, y `dispatch_mission` exige `is_repo_root`. Esto deja fuera trabajos cotidianos (prototipos descartables, scripts sueltos, análisis de documentos/CSVs) o carpetas fuera de `Documents\GitHub`.

#### Estado actual
- `src-tauri/src/aether/workspace.rs`: `root_is_acceptable` rechaza `Desktop`, `Documents`, `Downloads`, `OneDrive*`, `HOME` y carpetas de secretos; `create_project` exige `pick_root` + `git init`.
- `src-tauri/src/aether.rs`: `start_agent` ya permite cualquier carpeta local existente con confirmación, pero sin gestión de proyecto liviano ni scratch.

#### Diseño arquitectónico
1. **Separar "proyecto Git" de "espacio de trabajo liviano" (`create_workspace` / flag `git: false`):**
   - Mantener `root_is_acceptable` intacto para proteger `Desktop`/`Documents`/`HOME` completos (esa regla de seguridad es correcta y debe conservarse).
   - Añadir un concepto de **carpeta scratch gestionada** opcional (ej. `<root>/_scratch/` o una raíz dedicada configurada por el usuario) y permitir `create_project` con `"git": false` (crea carpeta + `README.md` sin `git init`, ideal para scripts, notas o prototipos).
2. **Misiones sin worktree (`dispatch_task` o modo `isolation: "folder"`):**
   - Para carpetas autorizadas que **no** son repos Git, permitir lanzar una tarea estructurada (con `HandoffBrief`, seguimiento en `mission_status`, atribución de costo C3 y aviso al finalizar) directamente sobre la carpeta autorizada, dejando explícito en la tarjeta de confirmación: *"Sin worktree Git: el agente trabaja directamente sobre esta carpeta (sin rama aislada)"*.
3. **Flujo guiado cuando el usuario nombra una carpeta amplia (ej. "en mi escritorio"):**
   - Cuando `root_is_acceptable` rechaza `Desktop` o `Documents`, devolver un mensaje estructurado con una propuesta concreta (ej. ofrecer crear/registrar `Desktop\Aether-Proyectos` como subcarpeta segura con un solo paso de confirmación), en lugar de un rechazo seco.

#### Superficie esperada
- `src-tauri/src/aether/workspace.rs` (soporte `init_git: bool` en `create_project` y sugerencia estructurada en `root_is_acceptable`).
- `src-tauri/src/aether/dispatch/` (modo `folder` sin worktree para carpetas no-Git autorizadas, con etiqueta clara de ausencia de aislamiento Git).
- `src-tauri/src/aether.rs` (actualización de esquema de herramientas y prompt).

#### Criterios de aceptación
- [ ] `Desktop`, `Documents`, `HOME`, rutas de secretos y rutas UNC siguen bloqueadas como raíces directas (sin regresiones de seguridad).
- [ ] `create_project` con `git: false` crea una carpeta funcional dentro de una raíz válida sin requerir ni inicializar Git.
- [ ] Una tarea despachada en modo `folder` aparece en `mission_status` y declara explícitamente que no usa worktree Git.

---

### C8 — Plataformas y shells faltantes (macOS, Linux ARM64, Fish, `pwsh` en Linux)

#### Por qué importa
Hoy Aether solo distribuye binarios para `win32-x64` y `linux-x64` (con envoltorios para PowerShell en Windows y Bash/Zsh en Linux). Sumar **macOS (ARM64 + x64)**, **Linux ARM64**, **Fish** y **`pwsh` en Linux** abre Aether al resto del ecosistema de desarrollo moderno.

#### Estado actual
- La capa de plataforma ya está muy bien aislada en 3 módulos (`docs/ARCHITECTURE.md`):
  1. `src-tauri/src/platform_paths.rs`
  2. `src-tauri/src/terminal/sys/` (`win.rs`, `unix.rs`)
  3. `src-tauri/src/observer/ipc.rs` (`windows_pipe.rs`, `unix_socket.rs`)
- `npm/` distribuye `@diegocortes07/aether` + paquetes opcionales por `os`/`cpu`.

#### Diseño arquitectónico
1. **macOS (`darwin-arm64`, `darwin-x64`):**
   - `platform_paths.rs`: usar rutas nativas (`~/Library/Application Support/aether`, `~/Library/Caches/aether` o `$XDG_*` si están definidos) y añadir directorios del sistema macOS (`/System`, `/Library`, `/private/etc`, `/Applications`) a la lista de bloqueo.
   - `terminal/sys/unix.rs`: adaptar inspección de descendientes de sesión PTY y detección de rutas remotas/red (en Linux se lee `/proc`; en macOS usar `sysctl`/`libproc` y `statfs` sin depender de `/proc`).
   - `observer/ipc.rs`: en macOS comprobar identidad del par con `getpeereid()` en lugar de `SO_PEERCRED` (Linux).
   - Secretos: verificar `keyring` con **macOS Keychain** y portapapeles con `pbcopy`/`pbpaste` + OSC 52.
2. **Linux ARM64 (`linux-arm64`):**
   - El código Rust Unix ya es mayormente compatible; el trabajo principal es añadir el target `aarch64-unknown-linux-gnu` a la matriz de build/release en `.github/workflows/release.yml` y el paquete npm opcional `@diegocortes07/aether-linux-arm64`.
3. **Shells adicionales (`fish` y `pwsh` en Linux/macOS):**
   - `src-tauri/src/terminal/console.rs`: añadir generadores de preludio/wrappers para emitir las mismas marcas de título (`ESC ] 0 ; radar|start|… BEL`) en:
     - **Fish:** usando `--init-command` / funciones envolventes sin modificar `~/.config/fish/config.fish` del usuario.
     - **`pwsh` en Linux/macOS:** reutilizar el preludio PowerShell ya probado en Windows ajustando detección de binario y rutas POSIX.
4. **Distribución npm y CI:**
   - Añadir `@diegocortes07/aether-darwin-arm64`, `@diegocortes07/aether-darwin-x64` y `@diegocortes07/aether-linux-arm64` a `optionalDependencies` en `npm/aether/package.json` y actualizar el lanzador `npm/aether/bin/aether.js`.

#### Superficie esperada
- `src-tauri/src/platform_paths.rs`
- `src-tauri/src/terminal/sys/unix.rs` (o dividir en `linux.rs` / `macos.rs`)
- `src-tauri/src/observer/unix_socket.rs`
- `src-tauri/src/terminal/console.rs`
- `npm/aether/` y `.github/workflows/release.yml`
- `README.md` y `docs/ARCHITECTURE.md`

#### Criterios de aceptación
- [ ] Compilación y tests en CI verde para `win32-x64`, `linux-x64`, `linux-arm64`, `darwin-arm64` y `darwin-x64`.
- [ ] `observer/ipc` verifica UID del par en macOS (`getpeereid`) y Linux (`SO_PEERCRED`) con pruebas unitarias reales.
- [ ] Pruebas PTY de consola verifican marcas `radar|start|...` en `fish` y `pwsh` (omitiendo limpiamente si el shell no está instalado en el runner).
- [ ] `scripts/npm-e2e.mjs` valida resolución del paquete opcional para cada nuevo target.

---

## 4. Guía operativa para Gentle Shell

Para ejecutar este plan sin saturar contexto ni romper `main`:

1. **Trabajar una capacidad a la vez** siguiendo el orden de la tabla de la Sección 1 (`C1 → C2 → C3 → C4 → C5 → C6 → C7 → C8`), salvo que el usuario reordene prioridades.
2. **Tracker obligatorio por capacidad:** crear `odd/tasks/aether-c<N>-<slug>.md` con Specs literales, Tasks, rutas y evidencia de commits antes de la primera escritura de código.
3. **Test primero (RED → GREEN):** cada regla de seguridad, parser, migración SQLite y máquina de estados debe tener su prueba unitaria/integración antes de la implementación.
4. **Verificador independiente en tareas de alto riesgo:** toda unidad que toque seguridad/permisos (C1, C5, C6, C7), migraciones SQLite (C1, C3, C4), concurrencia/watchers/DAG (C2, C4) o CI/release (C8) debe pasar verificación independiente sobre el commit de la unidad.
5. **No acumular cambios no verificados:** al cerrar cada capacidad, correr `node scripts/verify.mjs full`, actualizar `docs/ARCHITECTURE.md` y `README.md` solo con lo realmente implementado y reportar al usuario para decidir `push`/PR.
