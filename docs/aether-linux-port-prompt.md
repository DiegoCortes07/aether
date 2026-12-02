# Encargo para agente: soporte nativo de Aether en Linux e instalador simple por `npm`

> **Cómo usar este archivo:** entrega este documento completo como prompt inicial a un agente de programación (en una rama/worktree nueva creada desde `main`, una vez integrada la rama `aether/instalacion-npm-setup`). No incluye claves, tokens ni rutas personales.

> **Prerrequisito antes de empezar:** este encargo asume que la rama `aether/instalacion-npm-setup` (paquete `@diegocortes07/aether`, `aether setup` / `/setup`, `/roots`, respaldo `DEEPSEEK_API_KEY` y `.github/workflows/release.yml`) **ya está integrada en `main`**. Verifica primero que `npm/aether/package.json` y `.github/workflows/release.yml` existan en `main`; si faltan, detente e infórmalo antes de escribir código.

---

## 1. Objetivo

Conseguir que cualquier persona en **Linux x64** (tanto escritorio Wayland/X11 como servidores SSH/headless y WSL2) pueda:

1. **Instalar Aether con el mismo comando simple de Windows** (`npm install -g @diegocortes07/aether` + `aether setup`), sin instalar Rust, Cargo ni compiladores locales.
2. **Usar Aether con paridad funcional y de seguridad respecto a Windows:** observador persistente (`aether-observer`), TUI completa (`aether-tui`), terminales alojadas persistentes (`--terminal-host`), chat y herramientas de AETHER, verificación de misiones (`verify`) y los 5 agentes observados (`claude`, `codex`, `opencode`, `agy`, `gentle-shell`).
3. **Mantener 100% intacto Windows:** ningún cambio puede romper compilación, pruebas ni comportamiento en `windows-latest`.

---

## 2. Decisiones de producto cerradas (no volver a preguntar)

1. **Credenciales en Linux (especialmente SSH/headless):** usar `keyring` nativo de Linux (`secret-service`) cuando haya daemon de secretos disponible; cuando no exista (servidores sin escritorio / SSH / WSL sin D-Bus), hacer fallback solo a variables de entorno (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) con mensajes claros. **Nunca** escribir claves en archivos propios de Aether ni en disco en texto plano.
2. **Consolas soportadas en terminal embebida (`terminal/console.rs`):** soportar **Bash y Zsh** en esta entrega (cargando el `.bashrc`/`.zshrc` del usuario e inyectando envoltorios ligeros para las marcas OSC 0 de detección de agentes). `fish` y `pwsh` en Linux quedan fuera de alcance por ahora.
3. **Validación local + CI:** validar localmente en **WSL2 (Ubuntu)** si está disponible en la máquina (ejecutando `cargo test` y prueba real de `aether-tui` + `npm pack`), y habilitar CI obligatorio en GitHub Actions (`ubuntu-latest`) junto a `windows-latest`.
4. **Instalador simple para Linux:** extender el paquete `@diegocortes07/aether` con el paquete binario opcional `@diegocortes07/aether-linux-x64` (`os: ["linux"]`, `cpu: ["x64"]`), adaptar `npm/aether/bin/aether.js`, `scripts/npm-stage.mjs`, `aether setup` y `.github/workflows/release.yml` (compilando release en `ubuntu-22.04` por compatibilidad de glibc).

---

## 3. Contexto técnico verificado del repositorio

Antes de editar código, lee:
- `README.md`, `docs/ARCHITECTURE.md`, `docs/terminal-host.md`, `src-tauri/Cargo.toml`, `.github/workflows/ci.yml`, `.github/workflows/release.yml` y `npm/aether/bin/aether.js`.

### Lo que ya es multiplataforma (no reescribir)
- `crates/aether-worktrees/` (ya tiene soporte Unix en `semaphore.rs` y `verify.rs`), `persistence.rs` (`rusqlite` bundled), `collector.rs`, `store.rs`, `adapters/`, `tailer.rs`, `agy_watcher.rs`, `codex_watcher.rs`, `pi_watcher.rs`, `claude_oauth_usage.rs`, `engram.rs`, `observer/ownership.rs` (`File::try_lock`), `tui/shell.rs` (ya tiene `/bin/sh -c` + `process_group(0)`), `verify/git.rs`, `aether/edit/patch.rs`, `scripts/claude-statusline.mjs` y `scripts/verify.mjs`.

### Mapa exacto de acoplamientos a Windows que debes resolver

| Categoría | Archivos clave | Problema exacto en Linux |
|---|---|---|
| **Bloqueantes de compilación** | `src-tauri/src/terminal.rs`, `src-tauri/src/terminal/win.rs`, `src-tauri/src/terminal/host.rs`, `src-tauri/src/terminal/client.rs` | `mod win;` sin `#[cfg(windows)]`; FFI directo a `kernel32`/`bcrypt` (`Job`, `InstanceLock`, `random_bytes`, `is_remote_drive`, `spawn_detached`); uso de `portable_pty::Child::as_raw_handle()` (solo Windows). |
| **Bloqueantes de compilación** | `src-tauri/src/verify/exec.rs`, `src-tauri/src/verify/exec_tests.rs` | Imports incondicionales de `std::os::windows`, `NtResumeProcess`, `CREATE_NO_WINDOW`, `Job`. Además `location_problem()` exige letra de unidad `X:`, `PATH` se parte por `;`, busca solo `.exe`/`.cmd`, `ENV_ALLOW` omite `HOME`/`TMPDIR`/`XDG_*`, e `inside`/`good_dirs` hacen `.to_ascii_lowercase()` incondicional (también en `verify/snapshot.rs`). |
| **IPC del observador** | `src-tauri/src/observer.rs`, `windows_pipe.rs`, `windows_security.rs`, `observer/mirror.rs`, `observer/startup.rs`, `observer/cli.rs`, `observer/launch.rs`, `observer/exe_copy.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/bin/aether-observer.rs` | Todo el observador y el espejo están gateados a `#[cfg(windows)]` y stubbeados con exit 1 en Unix. `windows_pipe` usa `\\.\pipe\...` + DACL + `GetNamedPipeClientProcessId`. `cli.rs` usa `encode_wide()`. `exe_copy.rs` añade `.exe`. |
| **Subprocesos y proveedores** | `src-tauri/src/opencode_process.rs`, `src-tauri/src/aether/edit/run.rs`, `src-tauri/src/assistant_opencode.rs`, `src-tauri/src/assistant_agy.rs` | `opencode_process.rs` devuelve `Failure::Unsupported` en `not(windows)` (rompe `claude`, `codex`, `agy`, `opencode`, cuotas y transcripciones). `aether/edit/run.rs` devuelve `UnsupportedPlatform`. `assistant_opencode.rs` hace fallback a `"opencode.exe"`. |
| **TUI, rutas, zona horaria, keyring y portapapeles** | `src-tauri/src/tui.rs`, `tui/root.rs`, `tui/settings.rs`, `tui/observer.rs`, `tui/clipboard.rs`, `src-tauri/Cargo.toml`, `src-tauri/src/deepseek_balance.rs` | `tui.rs` cae en `Session = Detached` (`Panel::no_session()`) en Unix. `tui/root.rs` usa `SHGetKnownFolderPath`; `tui/settings.rs` devuelve `None`. `tui/observer.rs` usa `GetTimeZoneInformation`. `keyring` está solo bajo `cfg(windows)`. `tui/clipboard.rs` solo tiene `OSC 52` en `set()` y no lee texto ni imágenes en Linux. |
| **Trampas silenciosas de terminal** | `src-tauri/src/terminal/protocol.rs`, `terminal/console.rs`, `terminal/gentle_profiles.rs`, `terminal/gentle_extension.rs`, `terminal/gentle_extension/aether-profile.ts`, `terminal.rs`, `verify/runtime.rs`, `assistant/availability.rs` | `protocol.rs`: `CLI_PROGRAMS` hardcodea `.exe`/`.cmd`; `path_dirs()` parte por `;` y exige `X:\`; `validate_cwd()` exige `X:\` (rechaza todo `/...`); rutea `.cmd` por `cmd.exe`. `console.rs` hardcodea `powershell.exe -EncodedCommand`. `aether-profile.ts` y varios módulos solo leen `LOCALAPPDATA`. |
| **Guardias de rutas del sistema** | `assistant/lookups/local.rs`, `assistant/actions/folders.rs`, `aether/workspace.rs`, `aether/edit/paths.rs` | Las listas de directorios del sistema bloqueados solo cubren Windows (`windows`, `program files`, `appdata`) y omiten rutas críticas de Linux. |
| **Tests y CI** | `.github/workflows/ci.yml`, `src-tauri/tests/{terminal_host,observer_process,observer_app_args,tui_process,verify_fake_agent}.rs` | CI solo corre en `windows-latest`; los tests de integración principales tienen `#![cfg(windows)]`. |

---

## 4. Invariantes de seguridad y calidad (obligatorias)

1. **Paridad de seguridad en IPC Unix:** el socket del observador debe vivir en un directorio `0700` (socket `0600`) y verificar el usuario del proceso par mediante `SO_PEERCRED` (`ucred.uid == geteuid()`). Nunca aceptar conexiones de otros usuarios.
2. **Contención real de subprocesos:** todo subproceso lanzado por `terminal/host`, `opencode_process`, `verify/exec` y `aether/edit/run` debe ejecutarse en su propio grupo de procesos (`setpgid(0, 0)` / `setsid`) y terminarse por grupo (`kill(-pgid, SIGKILL)`) al cerrar o vencer timeout, sin dejar procesos huérfanos ni zombis.
3. **Cero secretos en archivos propios de Aether:** respetar estrictamente la política existente (`keyring` nativo o variables de entorno; nunca escribir tokens/API keys en JSON, SQLite, logs ni stdout).
4. **Protección de directorios del sistema Linux:** añadir `/etc`, `/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`, `/var`, `/proc`, `/sys`, `/boot`, `/dev`, `/root` a los guardias de rutas y raíces de trabajo.
5. **Sin publicación ni acciones destructivas:**
   - Trabajar en una rama/worktree aislada creada desde `main`.
   - **No** hacer `git push`, **no** publicar en npm (`npm publish`), **no** crear tags ni releases remotos, y **no** integrar en `main`.
6. **Disciplina de ingeniería:**
   - Aplicar desarrollo guiado por pruebas (*test-first*: observar fallo RED antes de implementar, luego GREEN).
   - Commits pequeños y revisables con Conventional Commits (aprox. <= 400 líneas por slice), con pruebas y documentación en el mismo commit.
   - Mantener Windows 100% verde (`node scripts/verify.mjs quick` y `full`) además de las pruebas Linux.

---

## 5. Plan de implementación por fases

### Fase 1 — Rutas multiplataforma (XDG) y CI inicial en Linux
- Crear un módulo central `src-tauri/src/platform_paths.rs`:
  - `data_root()`: Windows `%APPDATA%\dev.diegocortes.agentradar`; Linux `$XDG_DATA_HOME/aether` (fallback `~/.local/share/aether`).
  - `local_state_dir()`: Windows `%LOCALAPPDATA%\agent-radar`; Linux `$XDG_STATE_HOME/aether` (fallback `~/.local/state/aether`).
  - `runtime_dir()`: Linux `$XDG_RUNTIME_DIR/aether` (`0700`, fallback `local_state_dir()` si `XDG_RUNTIME_DIR` falta o es vacío).
- Migrar `tui/root.rs`, `tui/settings.rs`, `terminal.rs`, `verify/runtime.rs`, `assistant/availability.rs`, `assistant_agy.rs` y `assistant_opencode.rs` (usando `"opencode"` en Unix).
- Añadir job `test-linux` en `.github/workflows/ci.yml` sobre `ubuntu-latest`.

### Fase 2 — Capa de procesos Unix y compilación limpia en Linux
- Reemplazar `src-tauri/src/terminal/win.rs` por `src-tauri/src/terminal/sys/` (`win.rs` + `unix.rs` seleccionados por `#[cfg]`):
  - `Job` (grupo de procesos POSIX + `kill(-pgid, SIGKILL)`).
  - `InstanceLock` (`File::try_lock()` en `runtime_dir()`, sin `.to_ascii_lowercase()` sobre rutas en Unix en `terminal/host.rs`).
  - `random_bytes` (`/dev/urandom` o `getrandom`), `is_remote_drive` (`statfs` en Linux para NFS/CIFS/SMB2), `spawn_detached` y `spawn_detached_with_handle` (`setsid` + `Stdio::null()` + `try_wait()`).
  - En `terminal/host.rs`, sustituir `portable_pty::Child::as_raw_handle()` por `child.process_id()` en Unix.
- Implementar `#[cfg(unix)]` en `src-tauri/src/opencode_process.rs` (`run`, `run_with_input`, `PersistentChild::spawn` con `process_group(0)`, `poll()` con timeout y `kill(-pgid, SIGKILL)`).
- Portar `src-tauri/src/verify/exec.rs`, `src-tauri/src/verify/snapshot.rs` y `src-tauri/src/aether/edit/run.rs`:
  - `location_problem()` para rutas absolutas Unix `/...`, `std::env::split_paths` / `join_paths`, ejecutables sin `.exe`/`.cmd` verificando permiso `+x`, `ENV_ALLOW` extendido para Unix (`HOME`, `TMPDIR`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `LD_LIBRARY_PATH`, `TERM`, `LANG`, `LC_ALL`, `RUSTUP_HOME`, `CARGO_HOME`), y lowercase de rutas condicionado a `cfg!(windows)`.
- **Meta de la fase:** `cargo check --all-targets` y tests unitarios de `verify` y `opencode_process` en verde en Linux y Windows.

### Fase 3 — IPC del observador con Unix Domain Sockets
- Crear `src-tauri/src/observer/ipc.rs` exponiendo la interfaz común que consumen `observer/server.rs`, `observer/mirror/transport.rs` y `observer/control.rs` (`LocalPipeEndpoint`/`LocalIpcEndpoint`, `PipeStream`/`IpcStream`, `DEFAULT_TIMEOUT`):
  - Windows: delega en `windows_pipe.rs` sin cambios de protocolo.
  - Linux (`unix_socket.rs`): `UnixListener`/`UnixStream` en `<runtime_dir>/observer-<label>.sock` (`0700` dir / `0600` socket), `accept(timeout)` con `poll()`, `SO_RCVTIMEO`/`SO_SNDTIMEO`, `verify_peer_user()` con `SO_PEERCRED` (`uid == geteuid()`), y limpieza segura de sockets obsoletos coordinada con `observer/ownership.rs`.
- Desbloquear `observer.rs`, `observer/mirror.rs`, `observer/startup.rs`, `lib.rs` y `bin/aether-observer.rs` en Unix.
- En `observer/cli.rs`, mantener `encode_wide()` en Windows y usar `as_bytes()` en Unix para el hash del label.
- En `observer/exe_copy.rs` y `terminal/client.rs`, omitir `.exe` en Unix (y no copiar ejecutable innecesariamente o conservar `chmod 0755`).
- Habilitar y pasar `tests/observer_process.rs` y `tests/observer_app_args.rs` en Linux.

### Fase 4 — TUI completa, zona horaria, `keyring` y portapapeles
- Quitar el gate `#[cfg(windows)]` en `src-tauri/src/tui.rs` para conectar `Session`, `balance`, `observer` y `root` en Unix.
- Implementar `local_offset_min()` en `src-tauri/src/tui/observer.rs` en Unix usando `localtime_r` (`tm_gmtoff / 60`).
- Habilitar `keyring` en Linux en `src-tauri/Cargo.toml` (`sync-secret-service`) y en `src-tauri/src/deepseek_balance.rs`. Si no hay daemon de secretos (SSH/headless), devolver error claro sugiriendo las variables de entorno (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`).
- Implementar backend Linux en `src-tauri/src/tui/clipboard.rs`:
  - Texto (`set`/`get`): Wayland (`wl-copy`/`wl-paste`) o X11 (`xclip`/`xsel`), con fallback automático a `OSC 52` en `set()` si no hay entorno gráfico.
  - Imágenes (`image()`): `wl-paste --type image/png` o `xclip -selection clipboard -t image/png -o`, validando tamaño y guardando PNG en `data_root()/pastes/`.

### Fase 5 — Terminales embebidas en Bash/Zsh, Gentle Shell y guardias Linux
- Corregir `src-tauri/src/terminal/protocol.rs`:
  - `CLI_PROGRAMS` sin `.exe`/`.cmd` en Unix (`claude`, `codex`, `opencode`, `agy`).
  - `path_dirs()` usando `std::env::split_paths`, aceptando solo directorios absolutos que inicien con `/` y comprobando permiso ejecutable.
  - `validate_cwd()` aceptando rutas absolutas Linux `/...`.
  - Sin `cmd.exe /d /c` en Unix; localizar `gentle-shell` en `PATH` y `~/.local/bin/gentle-shell`.
- Implementar preludio POSIX en `src-tauri/src/terminal/console.rs`:
  - Detectar `$SHELL` (soportando **Bash** vía `--rcfile` y **Zsh** vía `ZDOTDIR`, cargando el rc real del usuario) con wrappers ligeros para los agentes que emitan `\x1b]0;radar|start|<agent>|<pwd>\x07` y `\x1b]0;radar|end|<agent>\x07`.
- Actualizar `terminal/gentle_profiles.rs`, `terminal/gentle_extension.rs` y `terminal/gentle_extension/aether-profile.ts` para resolver rutas con XDG/`HOME` cuando no exista `LOCALAPPDATA`, añadiendo pruebas Unix en `scripts/aether-profile-extension.test.cjs`.
- Añadir los directorios del sistema Linux (`/etc`, `/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`, `/var`, `/proc`, `/sys`, `/boot`, `/dev`, `/root`) a las denylists en `assistant/lookups/local.rs`, `assistant/actions/folders.rs`, `aether/workspace.rs` y `aether/edit/paths.rs`.
- Habilitar y pasar `tests/terminal_host.rs`, `tests/tui_process.rs` y `tests/verify_fake_agent.rs` en Linux (gateando con `#[cfg(windows)]` solo subtests intrínsecamente Win32 como nombres 8.3 o UNC).

### Fase 6 — Instalador simple npm para Linux, `aether setup` y release
- Crear el paquete binario `npm/aether-linux-x64/` (`@diegocortes07/aether-linux-x64`, `"os": ["linux"]`, `"cpu": ["x64"]`) para los 4 binarios sin `.exe` (`aether-tui`, `aether-observer`, `agent-radar-history`, `aether-worktrees`) con modo `0755`.
- Actualizar `npm/aether/package.json` añadiendo `@diegocortes07/aether-linux-x64` a `optionalDependencies` y actualizando la descripción a Windows x64 + Linux x64.
- Actualizar `npm/aether/bin/aether.js` para mapear `(process.platform, process.arch)` a `@diegocortes07/aether-win32-x64` o `@diegocortes07/aether-linux-x64`, omitir `.exe` en Linux y actualizar textos de ayuda/error.
- Extender `scripts/npm-stage.mjs` y `scripts/npm-wrapper.test.mjs` para cubrir staging y resolución en Windows x64 y Linux x64.
- Adaptar `aether setup` / `/setup` en Linux:
  - En el paso de variables de entorno, mostrar `export DEEPSEEK_API_KEY=...` (Bash/Zsh) en vez de sintaxis PowerShell.
  - En el paso de raíces de trabajo, usar `~/Documents/GitHub` (o `~/projects` / `~`) en Linux en lugar de `%USERPROFILE%\Documents\GitHub`.
  - Verificar la fusión con backup de `~/.claude/settings.json` usando la ruta Unix de `AETHER_STATUSLINE_SCRIPT`.
- Actualizar `.github/workflows/release.yml`:
  - Añadir job Linux sobre **`ubuntu-22.04`** (para enlazar contra glibc 2.35 y garantizar compatibilidad en Ubuntu 22.04+, Debian 12+, Fedora, Arch y WSL2), compilando los 4 binarios release con `chmod 0755`, generando `SHA256SUMS.txt` y empaquetando `@diegocortes07/aether-linux-x64`.
- Promover `test-linux` en `.github/workflows/ci.yml` a suite completa (`crates/aether-worktrees`, `src-tauri` y `npm test`).
- Actualizar `README.md`, `docs/ARCHITECTURE.md` y `docs/terminal-host.md` documentando Windows y Linux.

---

## 6. Criterios de aceptación

- [ ] `cargo test` en `crates/aether-worktrees`, `cargo test` en `src-tauri` y `npm test` pasan en verde en Linux (WSL2 Ubuntu / CI `ubuntu-latest`) y en Windows (`node scripts/verify.mjs full`).
- [ ] `aether-observer` usa Unix domain sockets `0700`/`0600` con verificación `SO_PEERCRED` y no deja sockets huérfanos ni procesos zombis.
- [ ] `aether-tui` abre sesión completa en Linux (radar, cuotas, balance, chat, ajustes, portapapeles con fallback `OSC 52` en headless).
- [ ] `aether-tui --terminal-host` abre consolas Bash y Zsh con detección de agentes por OSC 0 y sobrevive al cierre/reattach de la TUI.
- [ ] `keyring` funciona en Linux con escritorio y cae limpiamente a variables de entorno en headless/SSH sin guardar secretos en disco.
- [ ] `npm pack` + `npm install --prefix /tmp/...` de `@diegocortes07/aether` + `@diegocortes07/aether-linux-x64` en Linux ejecuta con éxito `aether --help`, `aether setup`, `aether history --help`, `aether worktrees --help` y `aether stop` sin Rust ni Cargo.
- [ ] `.github/workflows/ci.yml` y `.github/workflows/release.yml` son válidos (job release Linux en `ubuntu-22.04`) y no publican nada en PRs.
- [ ] Todos los cambios están en commits pequeños Conventional Commits en la rama de la misión, sin cambios sin commitear, sin `git push`, sin `npm publish` y sin merge en `main`.

---

## 7. Informe final esperado

Al terminar, entrega:
1. Resumen de commits por fase y archivos creados/modificados.
2. Comandos de verificación ejecutados en **Linux** (WSL2/CI) y **Windows** con resultados exactos (incluyendo prueba local de `npm pack` en Linux).
3. Qué quedó pendiente de verificar en vivo (ej. prueba en Linux de escritorio Wayland/X11 real o publicación en npm).
4. Línea final: `RAMA LISTA PARA INTEGRAR: sí` (o `no` con lo que falte).
