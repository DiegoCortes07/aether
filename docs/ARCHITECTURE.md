# Arquitectura

```
 Claude Code ──hooks HTTP / tailer──┐
 Codex CLI ────rollouts JSONL───────┤
 OpenCode ─────CLI api polling──────┼──> aether-observer (colector + vigilantes) ──> SQLite (radar_memory.db)
 Antigravity ──transcripts──────────┤                     │
 Gentle Shell ─JSONL + /hooks/pi-live┘          canal local (named pipe / socket Unix, espejo)
                                                          │
                                                          ▼
                                             aether-tui (TUI en Rust, ratatui)
                                             ├── Radar, Detalle y Cuotas
                                             ├── Chat de AETHER (proveedores + herramientas)
                                             └── Cliente del host de terminales (ConPTY / pty)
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

- **Observador compartido (`aether-observer` / `aether-tui --observer`)**: proceso sin ventana (en Windows) o en segundo plano (en Linux) que posee el recolector HTTP (`127.0.0.1:47821`), los vigilantes nativos, los sondeos de cuota y el feed de digest (`src-tauri/src/observer/headless.rs`, `src-tauri/src/agent_feed/worker.rs`). Expone el estado en vivo a los clientes mediante un canal local autenticado por usuario: un *named pipe* en Windows y un socket de dominio Unix en Linux (ver «Capa de plataforma»).
- **Cliente de terminal (`aether-tui`)**: único cliente de interfaz (la anterior aplicación de escritorio Tauri en `ui/` fue eliminada; ver `odd/tasks/eliminar-ui-escritorio.md`). Lanza o se une al observador al iniciar, replica los eventos en memoria local (`EventStore`, anillo de 5 000 eventos) y presenta el radar, el panel de detalle, cuotas, el chat de AETHER y terminales embebidas.
- **Almacén y persistencia (`src-tauri/src/persistence.rs`)**: base de datos SQLite `radar_memory.db` en la carpeta de datos (`%APPDATA%\dev.diegocortes.agentradar\` en Windows, `$XDG_DATA_HOME/aether` en Linux; memoria de proyectos, sesiones, `action_audit_log`, conversaciones `aether_turns`, misiones, gasto de API, raíces de trabajo, ajustes de autonomía y sus anulaciones por proyecto en `project_autonomy_overrides`, el libro de uso por llamada `usage_ledger` —proyecto, misión, sesión, tokens y costo estimado o NULL sin tarifa— y los topes `budgets` que frenan los lanzamientos automáticos de AETHER). Los ajustes visuales y alias de la TUI viven en `tui-settings.json` en esa misma carpeta.
- **Utilidades CLI**: `agent-radar-history` (`src-tauri/src/bin/history.rs`) para lectura local sin iniciar la TUI y `aether-worktrees` (`crates/aether-worktrees/`) para estado, verificación e integración segura de ramas y worktrees git.

## Agentes observados

Los cinco entornos se conectan de forma pasiva desde `src-tauri/src/observer/headless.rs` y alimentan el digest de herramientas en `src-tauri/src/agent_feed/worker.rs`:

| Agente | Mecanismo de observación |
|---|---|
| **Claude Code** | Hooks HTTP hacia `POST http://127.0.0.1:47821/hooks/claude` (`collector.rs`, `adapters/claude.rs`) más lectura de transcripciones en `~/.claude/projects` (`tailer.rs`, override `CLAUDE_CONFIG_DIR`). Las sesiones `sdk-ts` propias de Gentle Shell se excluyen para no duplicarlas. Las cuotas llegan por OAuth y/o `POST /usage/claude` (`scripts/claude-statusline.mjs`). |
| **Codex CLI** | Sondeo de archivos de sesión en `~/.codex/sessions` (`codex_watcher.rs`, overrides `CODEX_HOME` / `AGENT_RADAR_CODEX_DIR`); cuotas desde su `app-server` (`codex_usage.rs`). |
| **OpenCode** | Sondeo mediante la CLI local `opencode` en `PATH` (`opencode_watcher.rs`, `opencode_process.rs`). |
| **Antigravity (`agy`)** | Sondeo de transcripciones bajo `~/.gemini/antigravity-cli` (`agy_watcher.rs`, override `AGENT_RADAR_AGY_DIR`); cuotas en `agy_usage.rs`, con el sondeo apagado (`agy_usage::ENABLED`): `agy usage` a veces abre una ventana de terminal en el escritorio del usuario. |
| **Gentle Shell (Pi)** | Sondeo de archivos JSONL en `~/.gentle-shell/agent/sessions` y `gentle-agents/sessions` (`pi_watcher.rs`, `pi_session.rs`, override `AGENT_RADAR_GENTLE_SHELL_DIR`) más eventos en vivo por `POST /hooks/pi-live` (`pi_live.rs`). |

Solo Claude dispone de un módulo dedicado bajo `src-tauri/src/adapters/`; el resto son vigilantes. La tabla declarativa `adapters/capabilities.rs` (`HarnessCapabilities`) es la fuente única de lo que se observa en vivo por arnés (señal de permiso, fin de turno, fuente de cuota, linaje); la usan el monitor, la hoja de sesión de la TUI y la herramienta `source_coverage`, y un test la mantiene igual a [docs/adapters.md](adapters.md). Gentle Shell informa sus esperas de aprobación por `POST /hooks/pi-live` (frames `permission`, desde los eventos `ui_prompt_*` de pi); cada `permission.request` lleva `confidence` (`native` o `inferred_pty`).

## Terminales alojadas (ConPTY en Windows, pty en Linux)

`aether-tui --terminal-host` (`aether-tui.exe` en Windows; `src-tauri/src/terminal/host.rs`) es un proceso sin ventana que posee las sesiones ConPTY (pseudoterminales Unix en Linux) para que sobrevivan al cierre de la TUI. Escucha en `127.0.0.1:<puerto aleatorio>` y exige el token guardado en `host.json` dentro de `terminal-host` (`%LOCALAPPDATA%\agent-radar\` en Windows, `$XDG_STATE_HOME/aether/` en Linux). El cliente copia el ejecutable a `agent-radar-host-<hash>[.exe]` (`src-tauri/src/terminal/client.rs`) antes de iniciarlo para no bloquear recompilaciones. El inicio y fin de agentes dentro de una consola se detecta mediante marcas de título (`ESC ] 0 ; radar|start|… BEL`) emitidas por un preludio de PowerShell en Windows o por funciones envolventes de Bash o Zsh en Linux (`src-tauri/src/terminal/console.rs`). Solo las terminales alojadas se pueden leer o escribir; las terminales externas del usuario no se tocan. Detalles en [docs/terminal-host.md](terminal-host.md).

## Capa de plataforma

Windows y Linux x64 comparten el código; lo que cambia vive en tres lugares pequeños, para que ningún módulo lea `LOCALAPPDATA` o una variable XDG por su cuenta:

- **`src-tauri/src/platform_paths.rs`** decide dónde viven los archivos de Aether.

  | Carpeta | Windows | Linux |
  |---|---|---|
  | `data_root()` | `%APPDATA%\dev.diegocortes.agentradar` | `$XDG_DATA_HOME/aether` (o `~/.local/share/aether`) |
  | `local_state_dir()` | `%LOCALAPPDATA%\agent-radar` | `$XDG_STATE_HOME/aether` (o `~/.local/state/aether`) |
  | `runtime_dir()` | `local_state_dir()` | `$XDG_RUNTIME_DIR/aether` (o `local_state_dir()` si falta o está vacía) |

  Una variable ausente, vacía o no absoluta cuenta como ausente. En Linux también está la lista de directorios del sistema (`/etc`, `/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`, `/var`, `/proc`, `/sys`, `/boot`, `/dev`, `/root`) que usan todos los guardias de rutas y raíces de trabajo. Para macOS, elegido en tiempo de ejecución por `std::env::consts::OS` y probado en Windows y Linux, `platform_paths` ya resuelve datos y caché en `~/Library/Application Support/aether` y `~/Library/Caches/aether` (o `$XDG_*` absolutos), y la misma lista rechaza `/System`, `/Library`, `/Applications`, `/cores`, `/private/etc` y `/private/var` salvo sus carpetas temporales (y `~/Library` del usuario en macOS, salvo las carpetas sincronizadas en `CloudStorage` e iCloud Drive); `/Volumes` y `/private/tmp` siguen disponibles; todavía no se compila ni se publica ningún binario de macOS.
- **`src-tauri/src/terminal/sys/`** (`win.rs`, `unix.rs`) ofrece el mismo conjunto de nombres para lo que necesitan el host de terminales y las ejecuciones contenidas (`verify`, `opencode_process`, `aether/edit/run`): `Job`, `InstanceLock`, números aleatorios, unidades remotas y arranque desacoplado. En Windows un `Job` es un *job object*; en Linux es un grupo de procesos: el hijo arranca con `setsid` o `process_group(0)` y se termina con `kill(-pgid, SIGKILL)`, y para una pty también alcanza al resto de la sesión del líder (leída de `/proc`), de modo que un trabajo en segundo plano no sobrevive a la consola. Límite: un descendiente que abandona su grupo a propósito escapa a la terminación. `InstanceLock` es un mutex con nombre en Windows y un bloqueo de archivo (`try_lock`) en `runtime_dir()` en Linux.
- **`src-tauri/src/observer/ipc.rs`** es la única interfaz que consumen el servidor, el espejo y el comando de parada del observador. En Windows delega en el *named pipe* privado (`windows_pipe.rs`, DACL del usuario); en Linux en un socket de dominio Unix `<runtime_dir>/observer-<etiqueta>.sock` (`unix_socket.rs`). Modelo de seguridad en Linux: la carpeta se crea `0700` y se rechaza si no es un directorio real (no un enlace) del usuario efectivo, el socket es `0600`, y ambos extremos comprueban con `SO_PEERCRED` que el proceso par tiene `uid == geteuid()` antes de intercambiar un solo byte del protocolo. Solo quien posee el bloqueo de propiedad del observador (`observer/ownership.rs`) puede reemplazar un socket que dejó un proceso muerto, y una ruta más larga que `sun_path` es un error claro, no un truncamiento. El protocolo encima es el mismo en ambas plataformas.

El instalador tiene la misma forma: el paquete `@diegocortes07/aether` solo contiene el lanzador (`npm/aether/bin/aether.js`) y el asistente; el paquete opcional de la plataforma (`@diegocortes07/aether-win32-x64` o `@diegocortes07/aether-linux-x64`, con `os` y `cpu`) trae los cinco binarios (el quinto, `aether-agy-statusline`, solo lo ejecuta `agy` si el usuario instala la lectura de cuota de Antigravity). No hay soporte para Linux arm64, macOS, `fish` ni `pwsh` en Linux.

## Asistente AETHER

`src-tauri/src/aether.rs` ejecuta cada turno del asistente: guarda el mensaje, construye el modelo del mundo (hasta 9 000 caracteres, con hasta 5 000 para el árbol de sesiones, `src-tauri/src/aether/world.rs`) y la evidencia inicial observada (hasta 16 000 caracteres, `src-tauri/src/aether/context.rs`), envía el turno al proveedor configurado (`auto`, `claude`, `openai`, `deepseek`, `agy`, `opencode`, `anthropic-api`, `openai-api`, `local`, `openrouter`, `groq`, `kimi`, `zai` o `gemini`; `opencode` y los seis últimos solo si se eligen, nunca desde `auto`) y ejecuta llamadas de herramientas acotadas detrás de frenos en Rust (máximo `MAX_STEPS = 20` pasos por turno y `MAX_CALLS_PER_STEP = 6` llamadas por paso).

Las acciones con efectos requieren confirmación explícita evaluada en Rust (y `AUTORIZO PELIGRO` para operaciones críticas), se auditan en `action_audit_log` y bloquean rutas de credenciales. Las microediciones in-place viven detrás de `/edits on|off` (apagado por defecto). La autonomía granular se gobierna con `/autonomy` (presets `strict`/`dev`, anulaciones por carpeta de proyecto bajo el interruptor maestro global, freno `/autonomy stop`); ninguna bandera alcanza las acciones con `AUTORIZO PELIGRO`. El despacho de misiones en worktrees aislados y los comandos directos (`/merge`, `/discard`, `/agents`, etc.) se describen en [docs/aether-dispatch.md](aether-dispatch.md) y [docs/aether-tui-commands.md](aether-tui-commands.md). Las misiones pueden encadenarse en pipelines (`dispatch_pipeline`, máx. 6 pasos, una sola tarjeta de confirmación con el grafo, avance reactivo al asentarse cada misión, pausa ante fallo, árbol sucio, verificación fallida o presupuesto agotado, persistidos en `pipelines`/`pipeline_steps`; ver [docs/aether-dispatch.md](aether-dispatch.md)). AETHER usa herramientas de servidores MCP stdio que configuras tú en `mcp-servers.json` (`mcp_list`, `mcp_describe_tool`, `mcp_call`: toda herramienta pide confirmación salvo `read_only_allowlist`, auditada como `mcp_call`, resultados no fiables; `/mcp` los gestiona y todos terminan al cerrar; ver [docs/aether-mcp.md](aether-mcp.md)). La observación de PRs y CI de GitHub es de solo lectura, pasa por plantillas cerradas de `gh` y se describe en [docs/aether-github-ci.md](aether-github-ci.md). Para trabajo fuera de Git, `create_project` acepta `git: false` (carpeta + README, sin `git init`) y `dispatch_mission` acepta `isolation: "folder"` para una carpeta autorizada sin Git: siempre pide confirmación con «Sin worktree Git: el agente trabaja directamente sobre esta carpeta (sin rama aislada)» y no se puede integrar ni descartar.
