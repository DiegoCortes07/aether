# Arquitectura

```
 Claude Code ──hooks HTTP / tailer──┐
 Codex CLI ────rollouts JSONL───────┤
 OpenCode ─────CLI api polling──────┼──> aether-observer (colector + vigilantes) ──> SQLite (radar_memory.db)
 Antigravity ──transcripts──────────┤                     │
 Gentle Shell ─JSONL + /hooks/pi-live┘          named pipe local (espejo)
                                                          │
                                                          ▼
                                             aether-tui (TUI en Rust, ratatui)
                                             ├── Radar, Detalle y Cuotas
                                             ├── Chat de AETHER (proveedores + herramientas)
                                             └── Cliente del host de terminales ConPTY
```

## Modelo unificado de eventos

Definido en `src-tauri/src/model.rs` (`AgentEvent`):

- `id`: identificador único del evento.
- `agent`: `claude`, `codex`, `opencode` o `agy` (los eventos de Pi / Gentle Shell se atribuyen al proveedor subyacente mediante `agent_for_provider` en `src-tauri/src/pi_session.rs`).
- `sessionId` y `parentSessionId`: sesión y linaje de subagentes.
- `project`: carpeta o workspace detectado.
- `ts`: marca temporal en milisegundos epoch.
- `kind`: ciclo de sesión (`session.start`, `session.end`), `prompt`, `model.call`, `tool.start`, `tool.end`, `subagent.start`, `subagent.end`, `permission.request`, `turn.end`, `error`.
- Metadatos opcionales: `model`, `tool`, `status`, `durationMs`, `tokens`, `detail`.

## Componentes principales

- **Observador compartido (`aether-observer` / `aether-tui --observer`)**: proceso sin ventana en Windows que posee el recolector HTTP (`127.0.0.1:47821`), los vigilantes nativos, los sondeos de cuota y el feed de digest (`src-tauri/src/observer/headless.rs`, `src-tauri/src/agent_feed/worker.rs`). Expone el estado en vivo a los clientes mediante un *named pipe* autenticado por usuario de Windows.
- **Cliente de terminal (`aether-tui`)**: único cliente de interfaz (la anterior aplicación de escritorio Tauri en `ui/` fue eliminada; ver `odd/tasks/eliminar-ui-escritorio.md`). Lanza o se une al observador al iniciar, replica los eventos en memoria local (`EventStore`, anillo de 5 000 eventos) y presenta el radar, el panel de detalle, cuotas, el chat de AETHER y terminales embebidas.
- **Almacén y persistencia (`src-tauri/src/persistence.rs`)**: base de datos SQLite `radar_memory.db` en `%APPDATA%\dev.diegocortes.agentradar\` (memoria de proyectos, sesiones, `action_audit_log`, conversaciones `aether_turns`, misiones, gasto de API, raíces de trabajo y ajustes de autonomía). Los ajustes visuales y alias de la TUI viven en `tui-settings.json` en esa misma carpeta.
- **Utilidades CLI**: `agent-radar-history` (`src-tauri/src/bin/history.rs`) para lectura local sin iniciar la TUI y `aether-worktrees` (`crates/aether-worktrees/`) para estado, verificación e integración segura de ramas y worktrees git.

## Agentes observados

Los cinco entornos se conectan de forma pasiva desde `src-tauri/src/observer/headless.rs` y alimentan el digest de herramientas en `src-tauri/src/agent_feed/worker.rs`:

| Agente | Mecanismo de observación |
|---|---|
| **Claude Code** | Hooks HTTP hacia `POST http://127.0.0.1:47821/hooks/claude` (`collector.rs`, `adapters/claude.rs`) más lectura de transcripciones en `~/.claude/projects` (`tailer.rs`, override `CLAUDE_CONFIG_DIR`). Las sesiones `sdk-ts` propias de Gentle Shell se excluyen para no duplicarlas. Las cuotas llegan por OAuth y/o `POST /usage/claude` (`scripts/claude-statusline.mjs`). |
| **Codex CLI** | Sondeo de archivos de sesión en `~/.codex/sessions` (`codex_watcher.rs`, overrides `CODEX_HOME` / `AGENT_RADAR_CODEX_DIR`); cuotas desde su `app-server` (`codex_usage.rs`). |
| **OpenCode** | Sondeo mediante la CLI local `opencode` en `PATH` (`opencode_watcher.rs`, `opencode_process.rs`). |
| **Antigravity (`agy`)** | Sondeo de transcripciones bajo `~/.gemini/antigravity-cli` (`agy_watcher.rs`, override `AGENT_RADAR_AGY_DIR`); cuotas en `agy_usage.rs`. |
| **Gentle Shell (Pi)** | Sondeo de archivos JSONL en `~/.gentle-shell/agent/sessions` y `gentle-agents/sessions` (`pi_watcher.rs`, `pi_session.rs`, override `AGENT_RADAR_GENTLE_SHELL_DIR`) más eventos en vivo por `POST /hooks/pi-live` (`pi_live.rs`). |

Solo Claude dispone de un módulo dedicado bajo `src-tauri/src/adapters/`; el resto son vigilantes. Cobertura y límites detallados en [docs/adapters.md](adapters.md).

## Terminales alojadas (ConPTY)

`aether-tui.exe --terminal-host` (`src-tauri/src/terminal/host.rs`) es un proceso sin ventana que posee las sesiones ConPTY para que sobrevivan al cierre de la TUI. Escucha en `127.0.0.1:<puerto aleatorio>` y exige el token guardado en `%LOCALAPPDATA%\agent-radar\terminal-host\host.json`. El cliente copia el ejecutable a `agent-radar-host-<hash>.exe` (`src-tauri/src/terminal/client.rs`) antes de iniciarlo para no bloquear recompilaciones. El inicio y fin de agentes dentro de una consola se detecta mediante marcas de título emitidas por un preludio de PowerShell (`src-tauri/src/terminal/console.rs`). Solo las terminales alojadas se pueden leer o escribir; las terminales externas del usuario no se tocan. Detalles en [docs/terminal-host.md](terminal-host.md).

## Asistente AETHER

`src-tauri/src/aether.rs` ejecuta cada turno del asistente: guarda el mensaje, construye el modelo del mundo (hasta 9 000 caracteres, con hasta 5 000 para el árbol de sesiones, `src-tauri/src/aether/world.rs`) y la evidencia inicial de prelectura (hasta 16 000 caracteres, `src-tauri/src/aether/prefetch.rs`), envía el turno al proveedor configurado (`auto`, `deepseek`, `agy`, `claude`, `openai`, `anthropic-api`, `openai-api`) y ejecuta llamadas de herramientas acotadas detrás de frenos en Rust (máximo `MAX_STEPS = 20` pasos por turno y `MAX_CALLS_PER_STEP = 6` llamadas por paso).

Las acciones con efectos requieren confirmación explícita evaluada en Rust (y `AUTORIZO PELIGRO` para operaciones críticas), se auditan en `action_audit_log` y bloquean rutas de credenciales. Las microediciones in-place viven detrás de `/edits on|off` (apagado por defecto). El despacho de misiones en worktrees aislados y los comandos directos (`/merge`, `/discard`, `/agents`, etc.) se describen en [docs/aether-dispatch.md](aether-dispatch.md) y [docs/aether-tui-commands.md](aether-tui-commands.md).
