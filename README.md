# Aether

**Centro de mando local en terminal (TUI) para observar, coordinar y ejecutar agentes de programación con IA en Windows.**

Aether unifica en tiempo real la actividad de **Claude Code**, **OpenAI Codex CLI**, **OpenCode**, **Antigravity CLI (`agy`)** y **Gentle Shell**. Permite ver qué hace cada agente y su árbol de subagentes, vigilar cuotas de suscripción, alojar terminales Windows persistentes (`ConPTY`) y usar un asistente integrado (**AETHER**) con acceso controlado al estado del sistema para crear workspaces, lanzar agentes, despachar misiones en git worktrees aislados e inspeccionar fallos.

---

## Qué permite hacer Aether hoy

| Capacidad | Qué hace en la práctica |
|---|---|
| **Asistente AETHER** | Responde con contexto automático del estado actual, inspecciona archivos/diffs/terminales, crea workspaces y repositorios en GitHub (`gh`), lanza o detiene agentes con selector de modelo/esfuerzo/perfil, despacha misiones en worktrees aislados (`/merge`, `/discard`, `publish_branches`) y consulta/guarda memoria en Engram. |
| **Observación Multi-Agente** | Un observador en segundo plano (`aether-observer`) captura la actividad de cada agente; el radar de la TUI lista las sesiones vivas con sus subagentes y el panel «Detalle» muestra subagentes, actividad, archivos y el último mensaje de la sesión elegida. |
| **Monitor de Cuotas** | Muestra lo que queda de cada ventana de uso de Claude Code, Codex y Antigravity como una batería con su porcentaje y la cuenta atrás hasta el reinicio (ámbar desde el 30 % restante y rojo por debajo del 10 %), y el saldo de DeepSeek cuando hay una clave guardada. |
| **Terminales Persistentes (ConPTY)** | Ejecuta consolas Windows en un proceso host desacoplado (`--terminal-host`) que sobrevive al cierre de la TUI, detectando automáticamente `claude`, `codex`, `opencode` y `agy` para vincularlos con su sesión. |

---

## Capacidades principales

### 1. Asistente AETHER: contexto automático, motores y herramientas

AETHER vive en el panel de chat del cliente de terminal (`aether-tui`):

- **Contexto intrínseco en cada turno:** Construye un resumen actualizado del estado del mundo de hasta **9 000 caracteres** (incluyendo hasta **5 000 caracteres** de árbol de sesiones/subagentes) más hasta **16 000 caracteres** de evidencia en el primer turno, encapsulando salidas externas bajo delimitadores de datos no confiables.
- **Motores de inferencia y streaming:** Soporta streaming de respuestas (`SayDelta` / SSE) y siete modos de motor configurables desde ajustes:
  - `auto` (selección automática según credenciales/sesión disponible)
  - `deepseek` (API de DeepSeek por SSE)
  - `agy` (sesión local de Antigravity CLI)
  - `claude` (Claude Code CLI)
  - `openai` (Codex CLI)
  - `anthropic-api` (`ANTHROPIC_API_KEY` + `AETHER_ANTHROPIC_MODEL`, SSE)
  - `openai-api` (`OPENAI_API_KEY` + `AETHER_OPENAI_MODEL`, SSE)
  - Además admite respaldo configurable (incluyendo `AGENT_RADAR_ASSISTANT_FALLBACK=opencode`).
- **Herramientas supervisadas (hasta 20 pasos por turno, máx. 6 llamadas por paso):**
  - **Workspaces y GitHub:** Crea carpetas dentro de raíces autorizadas (por defecto `Documents/GitHub`), inicializa repositorios (`git init`) y crea repositorios remotos en GitHub mediante `gh` CLI (privados por defecto).
  - **Gestión de agentes:** Recomienda (`recommend_agent`), inicia, detiene, oculta o elimina sesiones de `claude`, `codex`, `opencode`, `agy` y `gentle-shell`, con selección de modelo, nivel de esfuerzo y perfil.
  - **Misiones en worktrees y modo plan:** Despacha tareas en worktrees aislados (`dispatch_mission`, `mission_status`), gestiona integración o descarte (`/merge`, `/discard`), publica ramas (`publish_branches`) y soporta modo plan (`Shift+Tab` / `/plan`).
  - **Inspección y memoria:** Lee archivos, salidas de terminal y `git diff`, consulta recibos de verificación (`verification_status`) e interactúa con Engram (`memory_status`, `memory_projects`, `memory_search`, `memory_context`, `memory_observation`, `memory_save`).
- **Frenos de seguridad en Rust:**
  - Interruptor maestro y permisos granulares de autonomía desactivados por defecto.
  - Confirmaciones «sí» / «no» evaluadas directamente en Rust (no por el LLM).
  - Acciones críticas (primer push, operaciones destructivas, etc.) exigen escribir literalmente `AUTORIZO PELIGRO` (pulsar el botón `1` «Autorizar» de su tarjeta la envía por ti; «sí» o `y` no bastan).
  - Bloqueo de lectura y escritura sobre rutas de credenciales (`.env`, `.git-credentials`, claves SSH, tokens).
  - Registro de auditoría en SQLite (`action_audit_log`) para cada acción solicitada, ejecutada o rechazada.

### 2. Observación Multi-Agente

| Agente | Canal de observación | Datos capturados |
|---|---|---|
| **Claude Code** | Hooks HTTP locales (`/hooks/claude`, `/usage/claude`) + transcripciones JSONL | Mensajes, bloques de pensamiento, llamadas a herramientas con duración, árbol completo de subagentes y esfuerzo reportado. |
| **OpenAI Codex CLI** | Lectura pasiva en disco (`~/.codex/sessions`) | Sesiones nativas, turnos de prompt y respuesta, modelo y esfuerzo sin hooks. |
| **OpenCode** | API local de sesión/contexto (`/api/session`) | Sesiones, modelo activo y tokens/costos reportados *(el sondeo periódico de estadísticas en `opencode_usage.rs` está desactivado actualmente).* |
| **Antigravity CLI (`agy`)** | Lectura pasiva JSONL (`~/.gemini/antigravity-cli/brain`) | Prompts, respuestas del planificador, herramientas y linaje de subagentes. |
| **Gentle Shell** | Sesiones JSONL (`~/.gentle-shell/agent/sessions`, `gentle-agents/sessions`) + `/hooks/pi-live` | Linaje recursivo de orquestadores y subagentes entre distintos proveedores. |

- **Un observador compartido:** `aether-tui` lanza el observador (o se une al que ya corre) y refleja lo que este captura; el observador es el único que escucha en `127.0.0.1:47821`, lee las transcripciones y guarda en la base de datos.
- **Jerarquía:** El radar agrupa los subagentes bajo su orquestador padre; el panel «Detalle» de una sesión abre sus ventanas de Subagentes, Actividad, Archivos y Mensaje.

### 3. Monitor de Cuotas y Límites

- Una batería por ventana de uso (**5 horas**, **semanal** y las que informe cada proveedor) para **Claude Code**, **Codex** y **Antigravity**, que se llena con lo que queda.
- Ámbar desde el 30 % restante hasta el 10 % y rojo por debajo del 10 %; una ventana cuyo reinicio ya pasó se lee «reiniciado».
- Cuenta atrás hasta el reinicio de cada ventana y, para DeepSeek, el saldo disponible de la cuenta.

### 4. Terminales Alojadas Persistentes (`ConPTY`)

- Host nativo en Windows basado en `portable-pty` (`--terminal-host`) desacoplado del cliente: las compilaciones y agentes siguen corriendo si cierras la TUI.
- Detecta automáticamente procesos `claude`, `codex`, `opencode` y `agy` ejecutados dentro de la terminal alojada y los vincula con su sesión.

---

## Arquitectura y almacenamiento local

- **Binarios del workspace (`src-tauri/Cargo.toml`):**
  - `aether-tui` (binario por defecto de `cargo run`): cliente de terminal independiente construido con `ratatui`, `crossterm` y `vt100` (comandos `/`, cielo de agentes, vista de terminal embebida y despacho en worktrees).
  - `aether-observer`: observador headless en segundo plano para Windows, con el colector HTTP local en `127.0.0.1:47821`.
  - `agent-radar-history`: utilidad CLI para consultar historial local.
- **Datos y privacidad:** Toda la persistencia de conversaciones, memoria, auditoría y ajustes reside en SQLite local (`%APPDATA%\dev.diegocortes.agentradar\radar_memory.db`), y el estado del host ConPTY en `%LOCALAPPDATA%\agent-radar\terminal-host`. Las claves de API se guardan en el Administrador de credenciales de Windows (`keyring`) y solo se envían datos al proveedor del motor que elijas (`deepseek`, `anthropic-api`, `openai-api` o tu CLI local).
- **Sin proxies invasivos:** No intercepta tráfico de red de tus suscripciones; observa únicamente mediante hooks HTTP locales y lectura pasiva en disco.

---

## Requisitos del sistema

- **Sistema operativo:** Windows 10 o Windows 11 (64-bit).
- **Herramientas de compilación:**
  - [Rust](https://www.rust-lang.org/) (edition 2021; compilado y probado con Cargo/Rust 1.99.1)
  - MSVC Build Tools (Visual Studio C++ Build Tools con Windows SDK)
  - [Node.js 18+](https://nodejs.org/) (solo para las pruebas de los scripts, `npm test`)

---

## Instalación, ejecución y compilación

```powershell
git clone https://github.com/DiegoCortes07/aether.git
cd aether
npm install
```

### Ejecución

```powershell
# Cliente de terminal (TUI); lanza el observador si no está corriendo
cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui

# Detener el observador compartido
cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui -- --observer-stop

# Consultar el historial local (ver docs/history-cli.md)
cargo run --manifest-path src-tauri/Cargo.toml --bin agent-radar-history -- --help
```

### Compilación

```powershell
# Compila los binarios en src-tauri/target/release/
cargo build --release --manifest-path src-tauri/Cargo.toml
```

### Versión

La cabecera muestra arriba a la derecha `v<mayor>.<menor>.<parche>`. Mayor y menor salen de `src-tauri/Cargo.toml` y se suben a mano. El parche cuenta los commits posteriores al que inició el contador: `build.rs` ejecuta `git rev-list --count HEAD` y le resta `BASE_COMMITS` (`src-tauri/src/version/label.rs`). Cada commit nuevo lo sube en uno, sin editar nada. Sin git ni historial, la compilación usa la versión de `Cargo.toml`. Al subir mayor o menor, pon en `BASE_COMMITS` el recuento de ese commit para que el parche vuelva a 0.

---

## Pruebas y verificación

```powershell
# Todas las comprobaciones con el entorno que necesitan (carpeta temporal fuera de AppData)
node scripts/verify.mjs quick
node scripts/verify.mjs full

# Pruebas unitarias de los scripts (Node.js test runner)
npm test

# Pruebas unitarias y de integración en Rust
cargo test --manifest-path src-tauri/Cargo.toml
```

---

## Configuración opcional de agentes

### Claude Code (Hooks HTTP)

Aether no modifica tus archivos de configuración automáticamente. Para conectar Claude Code:

1. Haz una copia de seguridad de `~/.claude/settings.json`.
2. Añade el bloque de hooks definido en [docs/claude-code-hooks.json](docs/claude-code-hooks.json).
3. *(Opcional para cuotas)* Configura la barra de estado con [docs/claude-statusline.json](docs/claude-statusline.json) ejecutando [scripts/claude-statusline.mjs](scripts/claude-statusline.mjs).

Si Aether está cerrado, los hooks usan `onFailure: "continue"` para no bloquear a Claude Code.

### Codex CLI, OpenCode, Antigravity y Gentle Shell

- **Codex CLI:** Cero configuración; descubre sesiones en `~/.codex/sessions`.
- **OpenCode:** Requiere la CLI en tu `PATH` para consultar sesiones locales.
- **Antigravity (`agy`):** Lee de forma pasiva las transcripciones en `~/.gemini/antigravity-cli/brain`.
- **Gentle Shell:** Lee sesiones en `~/.gentle-shell/agent/sessions` (o `gentle-agents/sessions`) y eventos en `/hooks/pi-live`.

---

## Documentación técnica adicional

- [docs/aether-design-plan.md](docs/aether-design-plan.md): Especificación y diseño de AETHER.
- [docs/aether-tui.md](docs/aether-tui.md) y [docs/aether-tui-commands.md](docs/aether-tui-commands.md): Cliente TUI y referencia de comandos `/`.
- [docs/aether-dispatch.md](docs/aether-dispatch.md): Despacho de misiones en worktrees aislados y flujo de integración.
- [docs/aether-providers.md](docs/aether-providers.md), [docs/aether-anthropic-api.md](docs/aether-anthropic-api.md) y [docs/aether-openai-api.md](docs/aether-openai-api.md): Motores y APIs directas soportadas.
- [docs/aether-provider-fixtures-plan.md](docs/aether-provider-fixtures-plan.md): Fixtures reales por proveedor para detectar cambios de formato en los transcripts (propuesta, no implementada).
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): Arquitectura del colector y almacén de eventos.
- [docs/terminal-host.md](docs/terminal-host.md): Protocolo ConPTY, aislamiento y seguridad del terminal host.
- [docs/thread-hierarchy.md](docs/thread-hierarchy.md): Reglas de linaje y jerarquía de subagentes.
- [docs/history-cli.md](docs/history-cli.md): Uso de la CLI `agent-radar-history`.
- [docs/aether-compare.md](docs/aether-compare.md): Comparar respuestas ya capturadas con y sin Aether (tiempo, detalle, cobertura).
- [design/system.md](design/system.md): Sistema de diseño visual, tokens y tipografías.
- [odd/tasks/aether.md](odd/tasks/aether.md): Registro de requerimientos y tareas de AETHER.

---

## Licencia

Declarado bajo licencia **ISC** en [package.json](package.json).
