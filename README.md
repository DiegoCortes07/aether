# Aether

**Centro de mando local (escritorio Tauri 2 y TUI en terminal) para observar, coordinar y ejecutar agentes de programación con IA en Windows.**

Aether unifica en tiempo real la actividad de **Claude Code**, **OpenAI Codex CLI**, **OpenCode**, **Antigravity CLI (`agy`)** y **Gentle Shell**. Permite ver qué hace cada agente y su árbol de subagentes, vigilar cuotas de suscripción, alojar terminales Windows persistentes (`ConPTY`) y usar un asistente integrado (**AETHER**) con acceso controlado al estado del sistema para crear workspaces, lanzar agentes, despachar misiones en git worktrees aislados e inspeccionar fallos.

---

## Qué permite hacer Aether hoy

| Capacidad | Qué hace en la práctica | Interfaces |
|---|---|---|
| **Asistente AETHER** | Responde con contexto automático del estado actual, inspecciona archivos/diffs/terminales, crea workspaces y repositorios en GitHub (`gh`), lanza o detiene agentes con selector de modelo/esfuerzo/perfil, despacha misiones en worktrees aislados (`/merge`, `/discard`, `publish_branches`) y consulta/guarda memoria en Engram. | Escritorio (`data-view="aether"`) y TUI (`aether-tui`) |
| **Observación Multi-Agente (Hilo)** | Muestra una línea de tiempo estilo `git log --graph` con turnos, respuestas, llamadas a herramientas, archivos tocados, jerarquía padre-hijo de subagentes, panel de atención (últimos 30 min) y métricas de la sesión. | Escritorio y TUI |
| **Monitor de Cuotas** | Rastrea ventanas de uso de 5 horas y semanales para Claude Code y Codex, calcula previsión de agotamiento (alertas ámbar ≥ 70 % y rojo ≥ 90 %) y dibuja la línea de tiempo de reinicio de 24 horas. | Escritorio |
| **Terminales Persistentes (ConPTY)** | Ejecuta consolas Windows en un proceso host desacoplado (`--terminal-host`) que sobrevive al cierre o recarga de la interfaz, detectando automáticamente `claude`, `codex`, `opencode` y `agy` para vincularlos con su sesión. | Escritorio y TUI |

---

## Capacidades principales

### 1. Asistente AETHER: contexto automático, motores y herramientas

AETHER funciona tanto en la vista de escritorio (`data-view="aether"`) como en el cliente de terminal independiente (`aether-tui`):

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
- **Herramientas supervisadas (hasta 10 pasos por turno, máx. 3 llamadas por paso):**
  - **Workspaces y GitHub:** Crea carpetas dentro de raíces autorizadas (por defecto `Documents/GitHub`), inicializa repositorios (`git init`) y crea repositorios remotos en GitHub mediante `gh` CLI (privados por defecto).
  - **Gestión de agentes:** Recomienda (`recommend_agent`), inicia, detiene, oculta o elimina sesiones de `claude`, `codex`, `opencode`, `agy` y `gentle-shell`, con selección de modelo, nivel de esfuerzo y perfil.
  - **Misiones en worktrees y modo plan:** Despacha tareas en worktrees aislados (`dispatch_mission`, `mission_status`), gestiona integración o descarte (`/merge`, `/discard`), publica ramas (`publish_branches`) y soporta modo plan en TUI (`Shift+Tab` / `/plan`).
  - **Inspección y memoria:** Lee archivos, salidas de terminal y `git diff`, consulta recibos de verificación (`verification_status`) e interactúa con Engram (`memory_status`, `memory_projects`, `memory_search`, `memory_context`, `memory_observation`, `memory_save`).
- **Visualización y voz (solo escritorio):** La vista `data-view="aether"` incluye un lienzo 2D animado con órbitas de agentes activos (estilos `pixel`, `dither`, `poster` y `retro`) y entrada por voz (**Push-to-Talk** + síntesis de voz) cuando el runtime de WebView2 la soporta.
- **Frenos de seguridad en Rust:**
  - Interruptor maestro y permisos granulares de autonomía desactivados por defecto.
  - Confirmaciones «sí» / «no» evaluadas directamente en Rust (no por el LLM).
  - Acciones críticas (primer push, operaciones destructivas, etc.) exigen escribir literalmente `AUTORIZO PELIGRO` (en la TUI, pulsar el botón `1` «Autorizar» de su tarjeta la envía por ti; «sí» o `y` no bastan); **las acciones peligrosas, de GitHub, guardado de memoria, merge o descarte nunca pueden autorizarse por voz**.
  - Bloqueo de lectura y escritura sobre rutas de credenciales (`.env`, `.git-credentials`, claves SSH, tokens).
  - Registro de auditoría en SQLite (`action_audit_log`) para cada acción solicitada, ejecutada o rechazada.

### 2. Observación Multi-Agente (Vista Hilo)

| Agente | Canal de observación | Datos capturados |
|---|---|---|
| **Claude Code** | Hooks HTTP locales (`/hooks/claude`, `/usage/claude`) + transcripciones JSONL | Mensajes, bloques de pensamiento, llamadas a herramientas con duración, árbol completo de subagentes y esfuerzo reportado. |
| **OpenAI Codex CLI** | Lectura pasiva en disco (`~/.codex/sessions`) | Sesiones nativas, turnos de prompt y respuesta, modelo y esfuerzo sin hooks. |
| **OpenCode** | API local de sesión/contexto (`/api/session`) | Sesiones, modelo activo y tokens/costos reportados *(el sondeo periódico de estadísticas en `opencode_usage.rs` está desactivado actualmente).* |
| **Antigravity CLI (`agy`)** | Lectura pasiva JSONL (`~/.gemini/antigravity-cli/brain`) | Prompts, respuestas del planificador, herramientas y linaje de subagentes. |
| **Gentle Shell** | Sesiones JSONL (`~/.gentle-shell/agent/sessions`, `gentle-agents/sessions`) + `/hooks/pi-live` | Linaje recursivo de orquestadores y subagentes entre distintos proveedores. |

- **Jerarquía y control de densidad:** Ramifica subagentes bajo su orquestador padre (vinculando hijos huérfanos en cuanto aparece el padre) con secciones colapsables (`Enviado`, `Respuesta`, `Subagentes`, `Archivos`) y botones globales **Minimizar todo** / **Ampliar todo**.
- **Panel de Atención y métricas:** Resalta agentes esperando permiso, comandos bloqueados o herramientas con fallos en los últimos 30 minutos, junto con el resumen acumulado de turnos, tiempo activo, herramientas y tasa de éxito.

### 3. Monitor de Cuotas y Límites

- Seguimiento de ventanas de **5 horas** y **semanales** para **Claude Code** y **Codex**.
- Cálculo de ritmo de consumo (`forecastFor`) con alertas visuales en ámbar (≥ 70 %) y rojo (≥ 90 %) si la cuota proyecta agotarse antes del reinicio.
- Línea de tiempo de **24 horas** (`resetTimeline`) con la hora exacta de reinicio de cada ventana.

### 4. Terminales Alojadas Persistentes (`ConPTY`)

- Host nativo en Windows basado en `portable-pty` (`--terminal-host`) desacoplado de la ventana gráfica: las compilaciones y agentes siguen corriendo si cierras o recargas la UI.
- Detecta automáticamente procesos `claude`, `codex`, `opencode` y `agy` ejecutados dentro de la terminal alojada y los vincula con su tarjeta de sesión.

---

## Arquitectura y almacenamiento local

- **Binarios del workspace (`src-tauri/Cargo.toml`):**
  - `agent-radar` (binario por defecto): aplicación de escritorio en **Rust** + **Tauri 2** + frontend vanilla en `ui/`, con colector HTTP local en `127.0.0.1:47821`.
  - `aether-tui`: cliente de terminal independiente construido con `ratatui`, `crossterm` y `vt100` (comandos `/`, cielo de agentes, vista de terminal embebida y despacho en worktrees).
  - `aether-observer`: observador headless en segundo plano para Windows.
  - `agent-radar-history`: utilidad CLI para consultar historial local.
- **Datos y privacidad:** Toda la persistencia de conversaciones, memoria, auditoría y ajustes reside en SQLite local (`%APPDATA%\dev.diegocortes.agentradar\radar_memory.db`), y el estado del host ConPTY en `%LOCALAPPDATA%\agent-radar\terminal-host`. Las claves de API se guardan en el Administrador de credenciales de Windows (`keyring`) y solo se envían datos al proveedor del motor que elijas (`deepseek`, `anthropic-api`, `openai-api` o tu CLI local).
- **Sin proxies invasivos:** No intercepta tráfico de red de tus suscripciones; observa únicamente mediante hooks HTTP locales y lectura pasiva en disco.

---

## Requisitos del sistema

- **Sistema operativo:** Windows 10 o Windows 11 (64-bit).
- **Herramientas de compilación:**
  - [Rust](https://www.rust-lang.org/) (edition 2021; compilado y probado con Cargo/Rust 1.99.1)
  - [Node.js 18+](https://nodejs.org/)
  - MSVC Build Tools (Visual Studio C++ Build Tools con Windows SDK)
  - WebView2 Runtime (incluido en Windows 10/11)
  - `cargo install tauri-cli --locked` (para `cargo tauri dev` / `cargo tauri build`)

---

## Instalación, ejecución y compilación

```powershell
git clone https://github.com/DiegoCortes07/aether.git
cd aether
npm install
```

### Modo desarrollo (escritorio y TUI)

```powershell
# Aplicación de escritorio (backend Rust + WebView2 + colector en 127.0.0.1:47821)
cargo tauri dev

# Cliente de terminal independiente (TUI)
cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui
```

### Compilación de escritorio

```powershell
# Compila release (cargo build --release), copia agent-radar.exe a
# src-tauri/target/release-build/release/ y crea acceso directo en el Escritorio:
npm run build:desktop

# O para generar instaladores (.exe / .msi) en src-tauri/target/release/bundle/:
cargo tauri build
```

---

## Pruebas y verificación

```powershell
# Pruebas unitarias del frontend (Node.js test runner)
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
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): Arquitectura del colector y almacén de eventos.
- [docs/terminal-host.md](docs/terminal-host.md): Protocolo ConPTY, aislamiento y seguridad del terminal host.
- [docs/thread-hierarchy.md](docs/thread-hierarchy.md): Reglas de linaje y jerarquía de subagentes.
- [docs/history-cli.md](docs/history-cli.md): Uso de la CLI `agent-radar-history`.
- [design/system.md](design/system.md): Sistema de diseño visual, tokens y tipografías.
- [odd/tasks/aether.md](odd/tasks/aether.md): Registro de requerimientos y tareas de AETHER.

---

## Licencia

Declarado bajo licencia **ISC** en [package.json](package.json).
