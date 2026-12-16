# Aether

Aether es un centro de mando local en terminal (TUI) para observar, coordinar y ejecutar agentes de programación con IA desde un único panel en **Windows (x64)** y **Linux (x64)**. Supervisa sesiones, cuotas, terminales alojadas y *worktrees* de Git para **Claude Code**, **OpenAI Codex CLI**, **OpenCode**, **Antigravity CLI (`agy`)** y **Gentle Shell**, e incluye un asistente integrado llamado **AETHER**.


https://github.com/user-attachments/assets/5b6e4d8b-7919-4ce4-852f-79db60187d8c


## Instalación

Si ya tienes este repositorio, puedes [compilar Aether desde el código fuente](#desarrollo-desde-el-código-fuente) sin esperar una publicación. Para usarlo **sin compilar**, busca el paquete en npm o descarga los ejecutables de una versión de GitHub.

| Sistema compatible | Requisitos |
|---|---|
| Windows 10 u 11, x64 | La versión de 64 bits para procesadores Intel o AMD. |
| Linux x64, incluido WSL2 | glibc 2.35 o posterior (por ejemplo, Ubuntu 22.04+ o Debian 12+). |

No hay binarios para macOS ni ARM64. En Linux, **Bash y Zsh** son las consolas que puedes abrir *dentro de Aether*; esto no limita la terminal desde la que puedes instalar el paquete.

### Con npm

Necesitas Node.js 18 o posterior, pero no Rust ni compiladores. Comprueba si el paquete está publicado:

```sh
npm view @diegocortes07/aether version
```

Si devuelve un número de versión, instala el paquete y abre el asistente:

```sh
npm install -g @diegocortes07/aether
aether setup
```

npm elige el binario de tu sistema. El [asistente de configuración](docs/aether-setup.md) detecta tus agentes, te ayuda a conectar el proveedor que elijas y pide permiso antes de añadir los hooks de Claude Code. Después, escribe **`aether`** para abrir la interfaz o `aether --help` para ver los demás comandos.

### Sin npm: descarga los ejecutables

Si npm devuelve `E404` o prefieres no usarlo, abre [Releases de Aether](https://github.com/DiegoCortes07/aether/releases). Una versión de GitHub puede ofrecer ejecutables aunque no esté publicada en npm. Si no ves una versión con binarios para tu sistema, sigue los [pasos de compilación](#desarrollo-desde-el-código-fuente).

En **Assets**, descarga `aether-tui`, `aether-observer`, `agent-radar-history`, `aether-worktrees` y `aether-agy-statusline` de la misma versión. En Windows elige los cinco archivos con extensión `.exe`; en Linux, los cinco sin extensión. Guárdalos juntos y abre una terminal en esa carpeta:

| Sistema | Primera configuración | Para volver a abrir Aether |
|---|---|---|
| Windows (PowerShell) | `.\aether-tui.exe --setup` | `.\aether-tui.exe` |
| Linux | Primero `chmod +x aether-tui aether-observer agent-radar-history aether-worktrees aether-agy-statusline`, luego `./aether-tui --setup`. | `./aether-tui` |

### Actualizar

**Instalado con npm.** Al abrir Aether (`aether` o `aether setup`), una vez al día se comprueba en npm si hay una versión nueva. Si la hay, Aether pregunta antes de abrirse:

```text
Hay una versión nueva de Aether: v1.1.0 (tienes v1.0.0).
¿Actualizar a v1.1.0? (s/n)
```

Con `s` (o `si`, `y`, `yes`), Aether detiene el observador en segundo plano, instala esa versión con `npm install -g` y abre la versión nueva. Con cualquier otra respuesta, o con solo Enter, se abre la versión que tienes y no vuelve a preguntar hasta el día siguiente. Nunca se instala nada sin tu respuesta. Si la instalación falla (por ejemplo, porque npm necesita permisos de administrador en Linux), Aether muestra el comando para hacerlo a mano y abre tu versión actual. También puedes actualizar cuando quieras:

```sh
aether stop
npm install -g @diegocortes07/aether@latest
```

La pregunta solo aparece en una terminal interactiva. `AETHER_NO_UPDATE_CHECK=1` la desactiva, igual que `AETHER_OFFLINE=1`.

**Ejecutables descargados.** No se actualizan solos. Cierra Aether, descarga los cinco ejecutables de la [última versión](https://github.com/DiegoCortes07/aether/releases/latest) y reemplaza los anteriores en la misma carpeta.

### Linux: escritorio, SSH y WSL2

- **Opcional en escritorio:** `wl-clipboard` (`wl-copy`/`wl-paste`, Wayland) o `xclip`/`xsel` (X11) para el portapapeles del sistema, y un servicio de secretos (Secret Service: GNOME Keyring, KeePassXC, KWallet) para guardar claves con `/key`. Ninguno es obligatorio.
- **Claves de API:** si tienes un servicio de secretos, usa `/key`. Si no lo tienes (por ejemplo, por SSH o en WSL2 sin D-Bus), pasa la clave solo a la sesión que abrirá Aether. En Bash o Zsh ejecuta `read -rs DEEPSEEK_API_KEY`, pega la clave cuando la terminal espere y pulsa Intro: no se mostrará. Luego ejecuta `export DEEPSEEK_API_KEY` y abre Aether en esa misma terminal. Para otros proveedores sustituye el nombre por `ANTHROPIC_API_KEY` u `OPENAI_API_KEY`. No pegues la clave en `~/.bashrc` o `~/.zshrc`: quedaría en texto plano en disco.
- **Portapapeles sin herramientas gráficas:** copiar usa la secuencia OSC 52, que el emulador de terminal traduce al portapapeles de tu máquina (también a través de SSH si tu terminal la admite); pegar una imagen necesita una de las herramientas anteriores.
- Las carpetas del sistema (`/etc`, `/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`, `/var`, `/proc`, `/sys`, `/boot`, `/dev`, `/root`) nunca se aceptan como raíz de trabajo ni las leen o escriben las herramientas de AETHER.

## Desarrollo desde el código fuente

Para compilar Aether tú mismo necesitas Windows 10 u 11 de 64 bits o Linux x64, y estas herramientas:

- Rust y Cargo: el proyecto usa la edición 2021 y se ha probado con `rustc 1.99.1`. En Windows, con `rust-lld.exe` en el toolchain.
- En Windows, Visual Studio C++ Build Tools, con MSVC y Windows SDK. En Linux, un compilador de C (`build-essential` en Debian y Ubuntu) y `pkg-config`; `keyring` y SQLite se compilan incluidos, sin paquetes `-dev` del sistema.
- Git disponible en `PATH`.
- Node.js 18 o posterior, necesario para las comprobaciones, `npm test` y la barra de estado opcional de Claude.

Opcionalmente instala las CLI de los agentes que quieras usar (`claude`, `codex`, `opencode`, `agy` o `gentle-shell`). Para crear repositorios en GitHub necesitas también GitHub CLI (`gh`).

1. Abre PowerShell (o tu terminal en Linux), clona el repositorio e instala las dependencias de Node.js:

   ```sh
   git clone https://github.com/DiegoCortes07/aether.git aether
   cd aether
   npm install
   ```

2. Inicia la interfaz:

   ```powershell
   cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui
   ```

   Como alternativa, ejecuta `cd src-tauri` y después `cargo run`: desde ese directorio Cargo usa la configuración que selecciona `rust-lld.exe` para `x86_64-pc-windows-msvc` (en Linux no hace falta).

3. En la interfaz, pulsa `?` o `F1` para consultar la ayuda y escribe `/setup` para ver qué falta configurar. El asistente interactivo completo se abre con `cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui -- --setup`. Pulsa `q` para salir.

## Configuración inicial

La forma guiada es `aether setup` (o `aether-tui --setup`); dentro de la TUI, `/setup` muestra el diagnóstico y el comando exacto de cada paso. Si al arrancar no hay ningún proveedor listo, la TUI lo sugiere una sola vez. Los pasos a mano son estos:

### 1. Elige un proveedor para AETHER

**El chat se conserva automáticamente.** Puedes pasar de Claude Code a Codex, Antigravity, OpenCode o las API de Anthropic, OpenAI y DeepSeek sin empezar de cero. Al abrir Aether vuelves al último chat. El texto se guarda localmente y el proveedor elegido recibe el contexto pertinente, no los permisos del anterior. Los turnos con adjuntos no se guardan; las demás API compatibles mantienen sus mensajes solo en memoria. [Cómo se conserva el historial](docs/portable-conversation.md#persistent-chats).

Pulsa `m` o escribe `/provider <motor>`. Los motores son `auto`, `claude`, `openai`, `opencode`, `deepseek`, `agy`, `anthropic-api`, `openai-api`, `local`, `openrouter`, `groq`, `kimi`, `zai` y `gemini`. `auto` es el valor inicial: usa `deepseek` si tiene clave; si no, `agy` si su CLI está instalada; si tampoco, la primera lista de `claude` y luego `openai` (CLI instalada y sesión iniciada). Los motores `local`, `openrouter`, `groq`, `kimi`, `zai` y `gemini` solo se usan si los eliges: nunca entran en `auto`. La cabecera siempre dice qué motor responde.

- Para guardar una clave, usa `/key <motor>`: `/key deepseek`, `/key anthropic`, `/key openai`, `/key openrouter`, `/key groq`, `/key kimi` (o `/key moonshot`), `/key zai` o `/key gemini`; `local` no tiene clave. Las claves se guardan en el Administrador de credenciales de Windows o, en Linux, en el servicio de secretos (Secret Service), servicio `aether-radar`, con una cuenta por motor (`deepseek-api-key`, `anthropic-api-key`, `openai-api-key`, `openrouter-api-key`, `groq-api-key`, `kimi-api-key`, `zai-api-key`, `gemini-api-key`).
- Para Codex, selecciona `openai` y usa `/login openai`.
- Usa `/model <nombre>` y `/effort <nivel>` para ajustar modelo y esfuerzo.
- `local` habla con un servidor compatible con OpenAI en tu propio PC (Ollama por defecto), sin clave ni cobro: elige su modelo con `/model <nombre>`. `openrouter`, `groq`, `kimi`, `zai` y `gemini` son APIs compatibles con OpenAI que se facturan en tu cuenta. Detalle en [docs/aether-providers.md](docs/aether-providers.md), [docs/aether-local-engine.md](docs/aether-local-engine.md) y [docs/aether-openrouter.md](docs/aether-openrouter.md).
- Las API directas `anthropic-api` y `openai-api` buscan primero la clave guardada y después `ANTHROPIC_API_KEY` o `OPENAI_API_KEY`. Sus modelos por defecto son `claude-sonnet-5-5` y `gpt-6.1-sol`; puedes cambiarlos con `AETHER_ANTHROPIC_MODEL` y `AETHER_OPENAI_MODEL`. DeepSeek usa `deepseek-flash` por defecto; lee la clave guardada y, si no hay ninguna, `DEEPSEEK_API_KEY` (solo lectura: Aether nunca la escribe en disco). En Linux sin servicio de secretos esa variable es la única vía.
- Como respaldo opcional puedes configurar `AGENT_RADAR_ASSISTANT_FALLBACK=opencode` y `AGENT_RADAR_ASSISTANT_FALLBACK_MODEL`.

### 2. Prepara una carpeta de trabajo

La raíz predeterminada en Windows es la carpeta `GitHub` dentro de tu carpeta Documentos (la real, aunque OneDrive la haya movido o tenga otro nombre). En Linux es la primera que exista de `~/Documents/GitHub` y `~/projects`; si no existe ninguna, se muestra `~/Documents/GitHub` como inexistente, igual que en Windows, y tu carpeta personal nunca se usa como raíz. `aether setup` no pregunta por carpetas. `/roots` lista las raíces y dice si existen; `/roots add <ruta>` y `/roots remove <ruta>` las cambian con confirmación y quedan auditadas. Funcionan aunque aún no tengas ningún proveedor configurado.

No se aceptan el perfil completo, carpetas del sistema como `Windows`, `Program Files` o `AppData` (en Linux, `/etc`, `/usr`, `/var` y las demás de la lista anterior), carpetas de secretos como `.ssh`, `.aws`, `.claude` o `.gemini`, carpetas generales como `Documents`, `Desktop`, `Downloads` o `OneDrive*`, ni rutas de red/UNC. Elige una carpeta de proyectos más específica.

### 3. Conecta los agentes que necesites

- **Claude Code:** el observador lee pasivamente transcripciones en `~/.claude/projects` (puedes cambiar la ubicación con `CLAUDE_CONFIG_DIR`). Para eventos HTTP, deja que `aether setup` fusione los hooks (crea `settings.json.aether-backup-<fecha>` antes y nunca borra lo tuyo) o, a mano, haz una copia de seguridad de `~/.claude/settings.json` y añade el bloque de hooks de [docs/claude-code-hooks.json](docs/claude-code-hooks.json); envían eventos a `POST http://127.0.0.1:47821/hooks/claude` y usan `"timeout": 2`. Opcionalmente configura la barra de estado con [docs/claude-statusline.json](docs/claude-statusline.json) y `scripts/claude-statusline.mjs`: sustituye `<RUTA_AL_REPO>` por la ruta real del repositorio. Envía datos a `POST /usage/claude`.
- **Codex CLI:** no necesita configuración adicional; lee `~/.codex/sessions`. Puedes cambiar la ubicación con `CODEX_HOME` o `AGENT_RADAR_CODEX_DIR`.
- **OpenCode:** necesita `opencode` en `PATH` (en Linux, sin extensión).
- **OpenCode Go (cuota):** opcional. Guarda una clave de OpenCode (`oc_sk_…`, de la consola de OpenCode) con `/key opencode-go`; queda en el almacén de credenciales del sistema y Aether solo la usa para consultar `GET https://opencode.ai/inference/go/v1/usage`, el endpoint documentado de la suscripción. Muestra la ventana de 5 h, la semanal y la mensual tal como las informa OpenCode; sin clave dice «sin clave: /key opencode-go» y no inventa porcentajes.
- **Cuotas en pantalla:** `/cuotas` lista las que se ven y las ocultas; `/cuotas quitar <nombre>` y `/cuotas agregar <nombre>` (también `todas`) eligen cuáles se muestran en la columna derecha del chat y en el panel clásico. La elección se guarda en `tui-settings.json`.
- **Antigravity:** lee `~/.gemini/antigravity-cli`; puedes cambiar la ubicación con `AGENT_RADAR_AGY_DIR`. Su cuota es opcional: `aether agy-quota install` (pregunta antes, deja copia de seguridad y se deshace con `aether agy-quota uninstall`) conecta la línea de estado de `agy` con Aether, que entonces muestra la cuota con su antigüedad sin ejecutar `agy`. Detalle en [docs/aether-setup.md](docs/aether-setup.md).
- **Gentle Shell:** lee `~/.gentle-shell/agent/sessions` y `gentle-agents/sessions`; puedes cambiar la ubicación con `AGENT_RADAR_GENTLE_SHELL_DIR`. También recibe eventos en `POST /hooks/pi-live`.

### 4. Memoria opcional

Aether puede consultar un servidor HTTP local de Engram en `http://127.0.0.1:7437`. Es un cliente pasivo: no instala ni inicia Engram. Usa `/memory` en la TUI; `AETHER_OFFLINE=1` desactiva esta integración. `AETHER_ENGRAM_URL` cambia el puerto, pero solo acepta `http://127.0.0.1:<puerto>`.

## Uso y seguridad

| Control | Acción |
|---|---|
| `?` o `F1` | Ayuda |
| `i` | Chat |
| `/` o `:` | Comandos; hay 69 integrados |
| `m` | Proveedor y modelo |
| `Shift+Tab` o `/plan` | Modo plan |
| `Enter` | Abrir la terminal alojada del agente seleccionado (en la interfaz clásica: `o`, y `O` a pantalla completa) |
| `o` o `O` | Abrir el detalle del agente seleccionado; `Esc` lo cierra |
| `q` | Salir |

AETHER recibe un resumen de contexto de hasta 9 000 caracteres, con hasta 5 000 para el árbol, y hasta 16 000 caracteres de evidencia en el primer turno. Reserva el paso 64 para resumir el avance y preguntar si quieres continuar. El sobre acepta hasta 6 llamadas por paso; en el flujo nativo el punto de control se cuenta por llamadas. Un turno que sigue avanzando no se corta por su duración total.

Un pipeline encadena hasta 6 misiones (`dispatch_pipeline`, `pipeline_status`, `pipeline_resume`, `pipeline_cancel`, `/pipelines`): AETHER muestra el grafo completo en una única tarjeta, siempre pide tu confirmación, pausa ante cualquier fallo y nunca hace push ni merge (ver [docs/aether-dispatch.md](docs/aether-dispatch.md#pipelines-chains-of-missions)). Las confirmaciones sí/no se evalúan en Rust; las acciones críticas requieren `AUTORIZO PELIGRO`. Se bloquean rutas de credenciales como `.env`, `.git-credentials` y claves SSH, y las acciones se registran en `action_audit_log` en SQLite. Las microediciones están desactivadas por defecto y se controlan con `/edits on|off`. La autonomía granular (`enabled`, `auto_spawn`, `auto_kill`, `auto_create`, `edits`, `auto_verify`) está desactivada por defecto y se controla desde la TUI con `/autonomy`: estado, presets `strict`/`dev` con confirmación, interruptores sueltos, anulaciones por proyecto y `/autonomy stop` como freno de emergencia; la barra muestra `AUTO: <perfil>` cuando algo automático está encendido. Las acciones con `AUTORIZO PELIGRO` nunca son automáticas. `/budget` muestra el consumo de hoy y de la semana (global, proyecto y misión) y fija o quita topes de gasto (`/budget set mission 2.50`); `mission_status` y el cierre de una misión resumen sus tokens, cache hit y costo estimado («sin tarifa» cuando no hay precio). AETHER puede usar herramientas de servidores MCP (stdio) que configuras tú en `mcp-servers.json`: cada `mcp_call` pide tu confirmación salvo las de tu `read_only_allowlist`, queda auditada y su respuesta es dato no fiable; `/mcp` lista, habilita, deshabilita y reinicia servidores (ver [docs/aether-mcp.md](docs/aether-mcp.md)). AETHER también observa en solo lectura los PRs y el CI de GitHub con tu propio `gh` (`pr_status`, `ci_failure_log` y `/prs`, con semáforo verde/rojo/pendiente; sin red con `AETHER_OFFLINE=1`; nunca hace push; ver [docs/aether-github-ci.md](docs/aether-github-ci.md)).

## Compilación y utilidades

Desde la raíz del repositorio:

```sh
# Binarios en src-tauri/target/release/
cargo build --release --manifest-path src-tauri/Cargo.toml
# Utilidad de worktrees
cargo build --release --manifest-path crates/aether-worktrees/Cargo.toml
# Ayuda de historial y worktrees
cargo run --manifest-path src-tauri/Cargo.toml --bin agent-radar-history -- --help
cargo run --manifest-path crates/aether-worktrees/Cargo.toml -- --help
# Detener el observador compartido
cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui -- --observer-stop
# Prueba local del paquete npm (pack + install en una carpeta temporal; no publica nada)
node scripts/npm-e2e.mjs --bin-dir <carpeta con los cinco binarios de release> [--target win32-x64|linux-x64]
```

En Linux los cinco binarios se llaman `aether-tui`, `aether-observer`, `agent-radar-history`, `aether-worktrees` y `aether-agy-statusline` (sin `.exe`), y esa prueba también ejecuta `aether setup` (por una pseudoterminal, con `HOME` y las carpetas XDG dentro de una carpeta temporal), su segunda ejecución y `aether stop`, sin Rust ni Cargo en el `PATH`; necesita `script` (util-linux). Las demás órdenes de este bloque se escriben igual en `sh`.

El manifiesto de `src-tauri` produce `aether-tui`, `aether-observer`, `agent-radar-history` y `aether-agy-statusline` (el comando de línea de estado que `agy` ejecuta si instalas su cuota); el de `crates/aether-worktrees` produce `aether-worktrees`. `aether-tui` también admite `--observer`, `--observer-stop [--data-root <ruta>]`, `--agy-quota [status|install|uninstall|refresh]` y `--terminal-host`.

## Datos locales

| Qué | Windows | Linux |
|---|---|---|
| Datos (`radar_memory.db`, `tui-settings.json`, `prompts/`, `commands/`, `exports/`, `pastes/`), compartidos por TUI y observador | `%APPDATA%\dev.diegocortes.agentradar\` | `$XDG_DATA_HOME/aether` (por defecto `~/.local/share/aether`) |
| Estado: host de terminal (`terminal-host/host.json`), extensión de Gentle Shell, handoffs, espacios de trabajo del asistente | `%LOCALAPPDATA%\agent-radar\` | `$XDG_STATE_HOME/aether` (por defecto `~/.local/state/aether`) |
| Socket del observador y bloqueos de instancia | tubería con nombre (*named pipe*) | `$XDG_RUNTIME_DIR/aether` (por defecto, la carpeta de estado) |

- Las claves API se guardan en el Administrador de credenciales de Windows o en el Secret Service de Linux, no en esas carpetas; sin ese servicio solo se leen de las variables de entorno.
- Las rutas de macOS (`~/Library/Application Support/aether`, `~/Library/Caches/aether` o `$XDG_*`) y su lista de directorios del sistema ya están resueltas en el código y probadas, pero todavía no se compilan binarios de macOS.
- En Linux esas carpetas de runtime y estado se crean con modo `0700` y el socket del observador con `0600` (ver [arquitectura](docs/ARCHITECTURE.md)).

## Pruebas

En Windows, desde la raíz, usa las comprobaciones preparadas:

```powershell
node scripts/verify.mjs quick
node scripts/verify.mjs full
node scripts/verify.mjs build
npm test
```

No uses `cargo test` sin preparar el entorno en Windows: falla en decenas de pruebas porque `%TEMP%` suele estar dentro de `AppData`. `scripts/verify.mjs` redirige `TEMP`, `TMP` y `TMPDIR` a `../.aether-test-temp` y utiliza `sccache` y un semáforo de compilación.

En Linux no hace falta esa preparación (`/tmp` no es una carpeta protegida). Instala `zsh` (las pruebas de la consola Zsh se omiten sin él), ejecuta `npm ci` una vez y después:

```sh
cargo test --manifest-path crates/aether-worktrees/Cargo.toml
(cd src-tauri && cargo test)
npm test
```

En WSL2 usa un `PATH` fijo para `cargo test`: el `PATH` de Windows que WSL hereda (decenas de entradas en `/mnt/c`) ralentiza las pruebas y las vuelve inestables. La integración continua (`.github/workflows/ci.yml`) ejecuta estas tres órdenes en `ubuntu-latest` y las de Windows en `windows-latest`.

## Solución de problemas

- **`auto` no responde:** guarda una clave DeepSeek o instala y configura `agy`; también puedes elegir explícitamente otro proveedor con `/provider <motor>`.
- **Fallan pruebas con `cargo test`:** usa los comandos de verificación anteriores, que preparan las rutas temporales.
- **En Linux, `aether` dice que falta el paquete de binarios:** instala sin `--omit=optional` (`npm install -g @diegocortes07/aether`); en arm64, macOS u otro sistema no hay binarios.
- **En Linux, «no hay un servicio de secretos»:** es lo esperado por SSH, en servidores y en WSL2 sin D-Bus; usa `DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY` u `OPENAI_API_KEY`.
- **Puerto 47821 ocupado u observador obsoleto:** detén el observador compartido con el comando de la sección de utilidades y vuelve a iniciar la TUI; comprueba también qué proceso ocupa el puerto.
- **No llegan eventos o cuotas de Claude:** revisa los hooks y su destino local, y la configuración opcional de la barra de estado, incluida la sustitución de `<RUTA_AL_REPO>` y la disponibilidad de Node.js.
- **Falta o se rechaza la raíz:** crea la raíz predeterminada o solicita una carpeta específica permitida en el chat y confirma su adición.
- **Engram no está disponible:** comprueba que su servidor local esté funcionando y que `AETHER_OFFLINE` no sea `1`; la integración es opcional.

## Versión

El paquete npm toma la versión de `[package]` en `src-tauri/Cargo.toml` (`scripts/npm-stage.mjs`), igual para el paquete principal y los dos paquetes de binarios (`aether-win32-x64` y `aether-linux-x64`). La etiqueta de la TUI usa los componentes mayor y menor de `src-tauri/Cargo.toml`. El parche se calcula en `build.rs` como el número de commits menos `BASE_COMMITS`, definido en `src-tauri/src/version/label.rs`.

## Más documentación

Guías técnicas:

- [TUI](docs/aether-tui.md), [comandos](docs/aether-tui-commands.md) y [configuración inicial](docs/aether-setup.md).
- [Proveedores](docs/aether-providers.md), [API Anthropic](docs/aether-anthropic-api.md), [API OpenAI](docs/aether-openai-api.md), [motor local](docs/aether-local-engine.md) y [OpenRouter](docs/aether-openrouter.md).
- [Autonomía acotada](docs/aether-autonomy.md), [MCP](docs/aether-mcp.md), [PRs y CI de GitHub](docs/aether-github-ci.md), [investigación web](docs/aether-web-research.md) y [pruebas `/live`](docs/aether-live-test.md).
- [Visibilidad de agentes](docs/aether-agent-visibility.md) y [archivos modificados y editor de líneas](docs/aether-changes.md) (`c` o `/changes`).
- [Despacho y pipelines](docs/aether-dispatch.md), [encargos a los agentes](docs/aether-handoffs.md), [worktrees](docs/aether-worktrees.md) e [historial](docs/history-cli.md).
- [Arquitectura](docs/ARCHITECTURE.md), [host de terminal](docs/terminal-host.md) y [cobertura de observación](docs/adapters.md).
- [Rutas de agentes](docs/aether-agent-routing-decisions.md), [perfiles de Gentle Shell](docs/aether-gentle-shell-profiles.md) y [comparación con y sin Aether](docs/aether-compare.md).

Planes, auditorías y registro históricos:

- [Plan de diseño](docs/aether-design-plan.md), [plan de fixtures](docs/aether-provider-fixtures-plan.md) y [plan de evolución de 8 capacidades](docs/aether-evolution-architecture-plan.md).
- [Propuestas de diseño del chat](docs/chat-design-proposals.md), [plan y tareas del chat](docs/aether-chat-tasks-ux.md), [auditoría E2E del chat](docs/aether-chat-e2e-audit.md), [propuestas del panel de agentes](docs/aether-panel-agentes-propuestas.md) y [propuestas visuales de `/live`](docs/aether-live-visual-proposals.md).
- [Tarjetas de sesión](docs/session-cards.md) e [historial de sesión](docs/session-history.md): describen la interfaz de escritorio retirada.
- [Velocidad de compilación y pruebas](docs/build-speed.md): mediciones de 2026-11-23/24.

## Licencia

Creado por **Diego Cortés** ([@DiegoCortes07](https://github.com/DiegoCortes07)). Declarado bajo licencia **ISC** en [package.json](package.json).
