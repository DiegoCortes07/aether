# Aether

Aether es un centro de mando local en terminal (TUI) para observar, coordinar y ejecutar agentes de programación con IA desde un único panel. Supervisa sesiones, cuotas, terminales alojadas y *worktrees* de Git para **Claude Code**, **OpenAI Codex CLI**, **OpenCode**, **Antigravity CLI (`agy`)** y **Gentle Shell**, e incluye un asistente integrado llamado **AETHER**.

Actualmente funciona de forma nativa en **Windows (x64)**; el soporte nativo para **Linux (x64)** está en desarrollo activo.

## Instalación según tu sistema operativo

### Windows (10 u 11, 64 bits)

Hoy la forma real de instalar y usar Aether en Windows es **compilando desde el código fuente**. El paquete global de `npm` (`@diegocortes07/aether`) ya está preparado en el repositorio, pero todavía **no se ha publicado** ninguna versión etiquetada (`v*`) en el registro público de npm.

#### Opción 1: Desde el código fuente (disponible ahora)

Necesitas Windows 10 u 11 de 64 bits y estas herramientas:

- Rust y Cargo con `rust-lld.exe` en el toolchain: el proyecto usa la edición 2021 y se ha probado con `rustc 1.99.1`.
- Visual Studio C++ Build Tools, con MSVC y Windows SDK.
- Git disponible en `PATH`.
- Node.js 18 o posterior, necesario para `npm install`, las comprobaciones (`npm test`) y la barra de estado opcional de Claude.

Opcionalmente instala las CLI de los agentes que quieras usar (`claude`, `codex`, `opencode`, `agy` o `gentle-shell`). Para crear repositorios en GitHub necesitas también GitHub CLI (`gh`).

1. Abre PowerShell, clona el repositorio e instala las dependencias de Node.js:

   ```powershell
   git clone https://github.com/DiegoCortes07/aether.git aether
   cd aether
   npm install
   ```

2. Ejecuta el asistente de configuración inicial (recomendado la primera vez) o abre la TUI directamente:

   ```powershell
   # Asistente guiado de configuración inicial
   cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui -- --setup

   # Abrir la interfaz TUI
   cargo run --manifest-path src-tauri/Cargo.toml --bin aether-tui
   ```

   Como alternativa, ejecuta `cd src-tauri` y después `cargo run`: desde ese directorio Cargo usa `src-tauri/.cargo/config.toml`, que selecciona `rust-lld.exe` para `x86_64-pc-windows-msvc`.

3. En la interfaz, pulsa `?` o `F1` para consultar la ayuda, escribe `/setup` para ver qué falta configurar y pulsa `q` para salir.

Si prefieres generar los ejecutables `.exe` sueltos en `src-tauri/target/release/`, puedes compilar en modo *release* y, opcionalmente, probar el empaquetado local de `npm`:

```powershell
cargo build --release --manifest-path src-tauri/Cargo.toml
cargo build --release --manifest-path crates/aether-worktrees/Cargo.toml
```

#### Opción 2: Instalación rápida con `npm` (cuando se publique `v*`)

Una vez publicada la primera versión etiquetada (`v*`), bastará con Windows 10 u 11 de 64 bits y Node.js 18 o posterior (sin Rust, Cargo ni Visual Studio C++ Build Tools, ya que `@diegocortes07/aether-win32-x64` incluirá los binarios compilados):

```powershell
npm install -g @diegocortes07/aether
aether setup
```

`aether setup` es el asistente de configuración inicial: diagnostica qué CLI y sesiones tienes, te deja elegir el proveedor de AETHER, guía el inicio de sesión o la clave (sin guardar secretos en archivos de Aether) y, solo si lo confirmas, añade los hooks de Claude Code con copia de seguridad previa. Detalles en [docs/aether-setup.md](docs/aether-setup.md).

Después, `aether` abre la interfaz. Otros subcomandos: `aether stop` (detiene el observador compartido), `aether history <args>`, `aether worktrees <args>`, `aether --help` y `aether --version`.

### Linux (x64) — en desarrollo actualmente

El soporte nativo para Linux está **en desarrollo activo en este momento** y todavía no está listo para instalarse ni ejecutarse en `main`:

- **Paquete `npm`:** el wrapper actual (`npm/aether/bin/aether.js`) solo admite `win32-x64` (`@diegocortes07/aether-win32-x64`). Si se ejecuta en Linux hoy, termina indicando que requiere Windows 64-bit.
- **Compilación desde el código fuente:** la aplicación principal (`src-tauri`) aún depende de módulos y APIs de Windows (como el host de terminal, el observador, las rutas de datos y el almacén de credenciales), por lo que no compila ni funciona de forma completa en Linux todavía.
- **Lo que sí funciona hoy en Linux:** únicamente el crate independiente de *worktrees* (`crates/aether-worktrees`) es portable actualmente:

  ```bash
  git clone https://github.com/DiegoCortes07/aether.git aether
  cd aether
  cargo build --release --manifest-path crates/aether-worktrees/Cargo.toml
  cargo test --manifest-path crates/aether-worktrees/Cargo.toml
  ```

Cuando el port a Linux (`@diegocortes07/aether-linux-x64`) quede integrado y se publique una versión etiquetada (`v*`), la instalación en Linux x64 usará el mismo flujo con `npm install -g @diegocortes07/aether` y `aether setup`.

## Configuración inicial

La forma guiada es `aether setup` (o `aether-tui --setup`); dentro de la TUI, `/setup` muestra el diagnóstico y el comando exacto de cada paso. Si al arrancar no hay ningún proveedor listo, la TUI lo sugiere una sola vez. Los pasos a mano son estos:

### 1. Elige un proveedor para AETHER

Pulsa `m` o escribe `/provider <motor>`. Los motores son `auto`, `deepseek`, `agy`, `claude`, `openai`, `anthropic-api` y `openai-api`. `auto` es el valor inicial: usa `deepseek` si tiene clave; si no, `agy` si su CLI está instalada; si tampoco, la primera lista de `claude` y luego `openai` (CLI instalada y sesión iniciada). La cabecera siempre dice qué motor responde.

- Para guardar una clave, usa `/key deepseek`, `/key anthropic` o `/key openai`. Las claves se guardan en el Administrador de credenciales, servicio `aether-radar`, con las cuentas `deepseek-api-key`, `anthropic-api-key` y `openai-api-key`, respectivamente.
- Para Codex, selecciona `openai` y usa `/login openai`.
- Usa `/model <nombre>` y `/effort <nivel>` para ajustar modelo y esfuerzo.
- Las API directas `anthropic-api` y `openai-api` buscan primero la clave guardada y después `ANTHROPIC_API_KEY` o `OPENAI_API_KEY`. Sus modelos por defecto son `claude-sonnet-5-5` y `gpt-6.1-sol`; puedes cambiarlos con `AETHER_ANTHROPIC_MODEL` y `AETHER_OPENAI_MODEL`. DeepSeek usa `deepseek-flash` por defecto; lee la clave guardada y, si no hay ninguna, `DEEPSEEK_API_KEY` (solo lectura: Aether nunca la escribe en disco).
- Como respaldo opcional puedes configurar `AGENT_RADAR_ASSISTANT_FALLBACK=opencode` y `AGENT_RADAR_ASSISTANT_FALLBACK_MODEL`.

### 2. Prepara una carpeta de trabajo

La raíz predeterminada es la carpeta `GitHub` dentro de tu carpeta Documentos (la real, aunque OneDrive la haya movido o tenga otro nombre); `aether setup` no pregunta por carpetas. `/roots` lista las raíces y dice si existen; `/roots add <ruta>` y `/roots remove <ruta>` las cambian con confirmación y quedan auditadas. Funcionan aunque aún no tengas ningún proveedor configurado.

No se aceptan el perfil completo, carpetas del sistema como `Windows`, `Program Files` o `AppData`, carpetas de secretos como `.ssh`, `.aws`, `.claude` o `.gemini`, carpetas generales como `Documents`, `Desktop`, `Downloads` o `OneDrive*`, ni rutas de red/UNC. Elige una carpeta de proyectos más específica.

### 3. Conecta los agentes que necesites

- **Claude Code:** el observador lee pasivamente transcripciones en `~/.claude/projects` (puedes cambiar la ubicación con `CLAUDE_CONFIG_DIR`). Para eventos HTTP, deja que `aether setup` fusione los hooks (crea `settings.json.aether-backup-<fecha>` antes y nunca borra lo tuyo) o, a mano, haz una copia de seguridad de `~/.claude/settings.json` y añade el bloque de hooks de [docs/claude-code-hooks.json](docs/claude-code-hooks.json); envían eventos a `POST http://127.0.0.1:47821/hooks/claude` y usan `"timeout": 2`. Opcionalmente configura la barra de estado con [docs/claude-statusline.json](docs/claude-statusline.json) y `scripts/claude-statusline.mjs`: sustituye `<RUTA_AL_REPO>` por la ruta real del repositorio. Envía datos a `POST /usage/claude`.
- **Codex CLI:** no necesita configuración adicional; lee `~/.codex/sessions`. Puedes cambiar la ubicación con `CODEX_HOME` o `AGENT_RADAR_CODEX_DIR`.
- **OpenCode:** necesita `opencode` en `PATH`.
- **Antigravity:** lee `~/.gemini/antigravity-cli`; puedes cambiar la ubicación con `AGENT_RADAR_AGY_DIR`.
- **Gentle Shell:** lee `~/.gentle-shell/agent/sessions` y `gentle-agents/sessions`; puedes cambiar la ubicación con `AGENT_RADAR_GENTLE_SHELL_DIR`. También recibe eventos en `POST /hooks/pi-live`.

### 4. Memoria opcional

Aether puede consultar un servidor HTTP local de Engram en `http://127.0.0.1:7437`. Es un cliente pasivo: no instala ni inicia Engram. Usa `/memory` en la TUI; `AETHER_OFFLINE=1` desactiva esta integración. `AETHER_ENGRAM_URL` cambia el puerto, pero solo acepta `http://127.0.0.1:<puerto>`.

## Uso y seguridad

| Control | Acción |
|---|---|
| `?` o `F1` | Ayuda |
| `i` | Chat |
| `/` o `:` | Comandos; hay 59 integrados |
| `m` | Proveedor y modelo |
| `Shift+Tab` o `/plan` | Modo plan |
| `o` o `O` | Abrir terminal alojada |
| `q` | Salir |

AETHER recibe un resumen de contexto de hasta 9 000 caracteres, con hasta 5 000 para el árbol, y hasta 16 000 caracteres de evidencia en el primer turno. Puede realizar hasta 20 pasos por turno y 6 llamadas por paso.

Las confirmaciones sí/no se evalúan en Rust; las acciones críticas requieren `AUTORIZO PELIGRO`. Se bloquean rutas de credenciales como `.env`, `.git-credentials` y claves SSH, y las acciones se registran en `action_audit_log` en SQLite. Las microediciones están desactivadas por defecto y se controlan con `/edits on|off`. Existen otros interruptores granulares de autonomía en los valores predeterminados de SQLite, todos desactivados, sin control en la TUI por ahora.

## Compilación y utilidades

Desde la raíz del repositorio:

```powershell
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
node scripts/npm-e2e.mjs --bin-dir <carpeta con los cuatro .exe de release>
```

El manifiesto de `src-tauri` produce `aether-tui`, `aether-observer` y `agent-radar-history`; el de `crates/aether-worktrees` produce `aether-worktrees`. `aether-tui` también admite `--observer`, `--observer-stop [--data-root <ruta>]` y `--terminal-host`.

## Datos locales

- TUI y observador comparten `%APPDATA%\dev.diegocortes.agentradar\`: contiene `radar_memory.db`, `tui-settings.json`, `prompts/`, `commands/` y `exports/`.
- El host de terminal, la extensión de Gentle Shell, los handoffs y los espacios de trabajo del asistente usan `%LOCALAPPDATA%\agent-radar\`. El archivo del host es `%LOCALAPPDATA%\agent-radar\terminal-host\host.json`.
- Las claves API se guardan en el Administrador de credenciales de Windows, no en esas carpetas.

## Pruebas

Desde la raíz, usa las comprobaciones preparadas para Windows:

```powershell
node scripts/verify.mjs quick
node scripts/verify.mjs full
node scripts/verify.mjs build
npm test
```

No uses `cargo test` sin preparar el entorno en Windows: falla en decenas de pruebas porque `%TEMP%` suele estar dentro de `AppData`. `scripts/verify.mjs` redirige `TEMP`, `TMP` y `TMPDIR` a `../.aether-test-temp` y utiliza `sccache` y un semáforo de compilación.

## Solución de problemas

- **`auto` no responde:** guarda una clave DeepSeek o instala y configura `agy`; también puedes elegir explícitamente otro proveedor con `/provider <motor>`.
- **Fallan pruebas con `cargo test`:** usa los comandos de verificación anteriores, que preparan las rutas temporales.
- **Puerto 47821 ocupado u observador obsoleto:** detén el observador compartido con el comando de la sección de utilidades y vuelve a iniciar la TUI; comprueba también qué proceso ocupa el puerto.
- **No llegan eventos o cuotas de Claude:** revisa los hooks y su destino local, y la configuración opcional de la barra de estado, incluida la sustitución de `<RUTA_AL_REPO>` y la disponibilidad de Node.js.
- **Falta o se rechaza la raíz:** crea la raíz predeterminada o solicita una carpeta específica permitida en el chat y confirma su adición.
- **Engram no está disponible:** comprueba que su servidor local esté funcionando y que `AETHER_OFFLINE` no sea `1`; la integración es opcional.

## Versión

El paquete npm toma la versión de `[package]` en `src-tauri/Cargo.toml` (`scripts/npm-stage.mjs`), igual para el paquete principal y el binario. La etiqueta de la TUI usa los componentes mayor y menor de `src-tauri/Cargo.toml`. El parche se calcula en `build.rs` como el número de commits menos `BASE_COMMITS`, definido en `src-tauri/src/version/label.rs`.

## Más documentación

Guías técnicas:

- [TUI](docs/aether-tui.md), [comandos](docs/aether-tui-commands.md) y [configuración inicial](docs/aether-setup.md).
- [Proveedores](docs/aether-providers.md), [API Anthropic](docs/aether-anthropic-api.md) y [API OpenAI](docs/aether-openai-api.md).
- [Despacho](docs/aether-dispatch.md), [worktrees](docs/aether-worktrees.md) e [historial](docs/history-cli.md).
- [Arquitectura](docs/ARCHITECTURE.md), [host de terminal](docs/terminal-host.md) y [sistema de diseño](design/system.md).

Planes y registro históricos:

- [Plan de diseño](docs/aether-design-plan.md), [plan de fixtures](docs/aether-provider-fixtures-plan.md) y [registro de tareas](odd/tasks/aether.md).

## Licencia

Declarado bajo licencia **ISC** en [package.json](package.json).
