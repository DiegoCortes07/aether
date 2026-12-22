# Instalar y actualizar Aether

Si quieres **usar** Aether, elige npm o los ejecutables. Si quieres probar el código que tienes delante, usa el repositorio: la última versión publicada puede tener otras funciones. Las tres vías abren la misma TUI, pero no instalan los mismos comandos.

| Vía | Qué necesitas | Cómo comprobarla |
|---|---|---|
| [npm](#con-npm) | Node.js ≥18 de la arquitectura admitida, npm y acceso al registro | `aether --version` y `aether --help` |
| [Ejecutables](#ejecutables-de-github) | Una versión con los cinco archivos de tu plataforma | Comprueba las sumas y abre `aether-tui --setup` desde su carpeta |
| [Código fuente](#desde-el-repositorio) | Rust, herramientas nativas, Git y Node para los scripts | Inicia `aether-tui` desde `src-tauri` |

## Sistemas y componentes

- **Windows 10/11 x64** con una terminal interactiva. Para las consolas alojadas se utiliza ConPTY. [Control de ventanas](aether-computer-use.md) y [voz](aether-voz.md) tienen requisitos propios.
- **Linux x64 con glibc ≥2.35**: por ejemplo, Ubuntu 22.04 o Debian 12, también dentro de WSL2. Comprueba `uname -m` y `getconf GNU_LIBC_VERSION`. Instala y ejecuta las herramientas de Linux dentro de la distribución; no mezcles el Node de Windows con sus ejecutables.
- En los [manifiestos de distribución](../npm/aether/package.json) solo hay destinos `win32-x64` y `linux-x64`. No hay paquete de estas versiones para ARM64, macOS ni musl. Que existan rutas en el código para otro sistema no implica que esté disponible una compilación.

Un radar sin sesiones puede estar vacío y funcionar normalmente. **Aether no instala los agentes**: descubre `claude`, `codex`, `opencode`, `agy` y `gentle-shell` si están disponibles. Para misiones con ramas necesitas Git. Algunas integraciones con GitHub dependen de `gh` y de la sesión que hayas autorizado. El servidor local de Engram es opcional.

## Con npm

Desde la terminal en la que vas a usar Aether, comprueba plataforma y disponibilidad del paquete:

```sh
node -p "process.platform + '-' + process.arch + ' ' + process.version"
npm view @diegocortes07/aether version
```

El primer comando debe mostrar `win32-x64` o `linux-x64` y una versión de Node admitida. Si el segundo devuelve una versión, instala:

```sh
npm install -g @diegocortes07/aether
aether --version
aether setup
```

El [lanzador](../npm/aether/bin/aether.js) selecciona `@diegocortes07/aether-win32-x64` o `@diegocortes07/aether-linux-x64` **de la misma versión**. npm los considera dependencias opcionales porque necesitas uno, no ambos. No uses `--omit=optional`. El paquete raíz del repositorio es privado: `npm ci` allí prepara los scripts de desarrollo y **no** instala el comando global.

**Si falta el paquete.** `E404` puede indicar que esa versión aún no está publicada o que usas otro registro. Si falta el binario, comprueba la arquitectura de **Node**, no solo la del equipo, y que npm no haya omitido dependencias opcionales. Si el shell no encuentra `aether`, vuelve a abrirlo y revisa el directorio de ejecutables de tu instalación global de npm. En PowerShell puedes localizarlo con `Get-Command aether` y en Linux con `command -v aether`. No necesitas permisos de administrador para ejecutar la TUI.

## Ejecutables de GitHub

1. Abre [Releases](https://github.com/DiegoCortes07/aether/releases). Elige una versión que incluya archivos para tu sistema. Los archivos de **código fuente** y los paquetes `.tgz` no son los ejecutables sueltos.
2. Guarda estos cinco archivos juntos, sin renombrarlos. Usa la columna correspondiente:

| Windows | Linux | Para qué sirve |
|---|---|---|
| `aether-tui.exe` | `aether-tui` | Interfaz, configuración y modos auxiliares |
| `aether-observer.exe` | `aether-observer` | Observador independiente; el inicio normal lo gestiona la TUI |
| `agent-radar-history.exe` | `agent-radar-history` | Consultas a los historiales locales de las CLI |
| `aether-worktrees.exe` | `aether-worktrees` | Inspección de Git, verificación, compilación, coordinación e integración |
| `aether-agy-statusline.exe` | `aether-agy-statusline` | Conector opcional de cuotas de Antigravity |

3. Si la versión incluye el manifiesto de sumas, descárgalo de esa misma publicación. Comprueba que las cinco coincidan **antes** de ejecutar nada. Si difieren, no uses la descarga.

**Windows — PowerShell**, desde la carpeta de los archivos. Contrasta cada hash SHA-256 con el del mismo nombre en `SHA256SUMS.txt`; las mayúsculas del hash no importan.

```powershell
Get-Content .\SHA256SUMS.txt
Get-FileHash -Algorithm SHA256 .\aether-tui.exe, .\aether-observer.exe, .\agent-radar-history.exe, .\aether-worktrees.exe, .\aether-agy-statusline.exe
```

Para configurar, ejecuta `.\aether-tui.exe --setup`. Para volver a abrir, `.\aether-tui.exe`.

**Linux**, desde la misma carpeta:

```sh
sha256sum -c SHA256SUMS-linux-x64.txt
```

Si las cinco sumas coinciden:

```sh
chmod +x aether-tui aether-observer agent-radar-history aether-worktrees aether-agy-statusline
./aether-tui --setup
```

En adelante usa `./aether-tui`. Los binarios no requieren Rust ni npm para el uso básico. La barra de estado de Claude, en cambio, necesita Node y el [script correspondiente](../scripts/claude-statusline.mjs); no lo reemplaza el binario de AGY.

## Equivalencias de comandos

Los ejemplos de la documentación usan el nombre del ejecutable sin ruta. Si no está en tu `PATH`, antepón `.\` y agrega `.exe` en PowerShell, o antepón `./` en Linux. **Dentro del chat** se escriben comandos con barra, por ejemplo `/setup`; no son órdenes del shell.

| Con npm | Sin npm |
|---|---|
| `aether` | `aether-tui` |
| `aether setup` | `aether-tui --setup` |
| `aether stop` | `aether-tui --observer-stop` |
| `aether history --help` | `agent-radar-history --help` |
| `aether worktrees status` | `aether-worktrees status` |
| `aether agy-quota status` | `aether-tui --agy-quota status` |
| `aether --version` y `aether --help` | Los atiende el lanzador npm; no son una traducción de argumentos de la TUI |

La ruta normal no requiere iniciar el observador manualmente. `stop` actúa sobre el observador, no sobre los agentes alojados. Para cambiar el estado de estos últimos, revisa [terminales y reconexión](terminal-host.md).

## Desde el repositorio

Usa Git, Rust estable con Cargo y Node.js con npm. La automatización del repositorio usa Node 24; el mínimo 18 del paquete distribuido no es una garantía sobre todas las herramientas de desarrollo.

- **Windows:** toolchain `x86_64-pc-windows-msvc`, MSVC Build Tools para C++ y Windows SDK. [La configuración de Cargo](../src-tauri/.cargo/config.toml) usa `rust-lld.exe` desde `src-tauri/`.
- **Linux:** compilador y herramientas de desarrollo de C, incluido `pkg-config` (en Debian/Ubuntu: `build-essential` y `pkg-config`). El [manifiesto](../src-tauri/Cargo.toml) usa SQLite incluido y compila la dependencia de D-Bus de Secret Service sin exigir el paquete de desarrollo de D-Bus. Zsh permite ejercitar las consolas de ese tipo.

Si ya estás en una copia del proyecto, empieza en `npm ci`. Los siguientes pasos **sí** descargan dependencias y compilan:

```sh
git clone https://github.com/DiegoCortes07/aether.git aether
cd aether
npm ci
cd src-tauri
cargo run --bin aether-tui -- --setup
```

En `src-tauri/`, `cargo run` inicia la TUI sin el asistente. Para obtener los cinco ejecutables optimizados, parte de la **raíz del repositorio**:

```sh
cd src-tauri
cargo build --release --bin aether-tui --bin aether-observer --bin agent-radar-history --bin aether-agy-statusline
cd ..
cargo build --release --manifest-path crates/aether-worktrees/Cargo.toml
```

Con las rutas predeterminadas, los cuatro primeros quedan en `src-tauri/target/release/` y el quinto en `crates/aether-worktrees/target/release/`. Si configuraste `CARGO_TARGET_DIR` la salida puede estar en otro directorio. `node scripts/verify.mjs release` ejecuta los dos comandos, espera su turno de compilación y funciona aunque Aether esté abierto desde uno de esos ejecutables. Una compilación local no instala el lanzador npm ni actualiza un ejecutable global anterior.

## Linux: escritorio, SSH y WSL

- **Consolas:** Bash y Zsh son opciones del host de Aether, no un requisito para la terminal desde la que lo instalas.
- **Copiar y pegar:** con Wayland se buscan `wl-copy` y `wl-paste` (`wl-clipboard`); en X11, `xclip` o `xsel` para texto. Para copiar texto sin herramienta gráfica se intenta OSC 52 si el emulador lo permite. Eso no habilita leer una imagen del portapapeles; también puedes usar `/adjuntar <ruta>`.
- **Credenciales:** `/key` utiliza Secret Service. En una sesión sin D-Bus o sin almacén de secretos disponible, usa la [variable del motor](aether-providers.md) solo en la sesión que inicia Aether. Ejemplo para Bash, sin poner el valor en el historial:

```bash
read -rs -p 'Clave de DeepSeek: ' DEEPSEEK_API_KEY
printf '\n'
export DEEPSEEK_API_KEY
aether
unset DEEPSEEK_API_KEY
```

Las variables de entorno llegan a procesos que las hereden. No escribas secretos en el repositorio ni en archivos de inicio del shell. La [guía de configuración](aether-setup.md) detalla qué queda en el equipo.

## Actualizar o retirar

**Con npm.** En una terminal interactiva, `aether` y `aether setup` comprueban si hay una versión posterior, con una caché de 24 horas (`update-check.json` en la carpeta de estado). Si la hay, el lanzador pregunta. Aceptar intenta detener el observador, instala globalmente esa versión y vuelve a abrir el comando. Enter sin respuesta u otra negativa mantienen tu versión. Si la instalación falla, el lanzador informa cómo actualizar a mano e intenta abrir la actual.

Para evitar esa consulta usa `AETHER_NO_UPDATE_CHECK=1`. `AETHER_OFFLINE=1` también la desactiva, igual que la lectura diaria de [resultados públicos de modelos](aether-agent-routing-decisions.md#de-dónde-salen-los-resultados). Para actualizar a mano, revisa antes los trabajos activos, sal de la TUI y ejecuta:

```sh
aether stop
npm install -g @diegocortes07/aether@latest
aether --version
```

**Con archivos sueltos.** No hay actualización automática. Sal de la TUI, detén el observador con el ejecutable anterior, revisa las terminales activas y reemplaza el conjunto completo por una versión comprobada. Si cambiaste las rutas, revisa las referencias de Claude y de AGY.

**Para desinstalar**, deshaz primero los [conectores opcionales](aether-setup.md#deshacer-la-configuración) que apunten al paquete. Revisa los trabajos, cierra la interfaz y detén el observador. Después, `npm uninstall -g @diegocortes07/aether` retira el paquete global; para archivos sueltos, retira solo los ejecutables que instalaste. Esto no es un borrado del [historial, las preferencias o las credenciales](ARCHITECTURE.md#datos-locales).

[Siguiente: configura tu primera sesión](aether-setup.md) · [Índice](README.md)
