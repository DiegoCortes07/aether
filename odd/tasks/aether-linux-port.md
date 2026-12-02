# Aether: native Linux x64 support and the same one-command npm install
Objective: anyone on Linux x64 (Wayland/X11 desktop, SSH/headless, WSL2) installs Aether with `npm install -g @diegocortes07/aether` + `aether setup` and uses it with functional and security parity with Windows, while Windows stays 100% intact.
Branch: aether/linux-port (from main 86198b8) · Worktree: C:\Users\diego\Aether-worktrees\linux-port · Delivery: commits only (no push, no npm publish, no tags, no merge into main) · Runner: `node scripts/verify.mjs quick|full` (Windows) + the Linux environment recorded in the Log.

## Specs

Source: `docs/aether-linux-port-prompt.md` (quoted verbatim; that file is the full brief and wins over any summary here).

- S1 (§1): "Instalar Aether con el mismo comando simple de Windows (`npm install -g @diegocortes07/aether` + `aether setup`), sin instalar Rust, Cargo ni compiladores locales." "Usar Aether con paridad funcional y de seguridad respecto a Windows: observador persistente (`aether-observer`), TUI completa (`aether-tui`), terminales alojadas persistentes (`--terminal-host`), chat y herramientas de AETHER, verificación de misiones (`verify`) y los 5 agentes observados (`claude`, `codex`, `opencode`, `agy`, `gentle-shell`)." "Mantener 100% intacto Windows: ningún cambio puede romper compilación, pruebas ni comportamiento en `windows-latest`."
- S2 (§2.1 credentials): "usar `keyring` nativo de Linux (`secret-service`) cuando haya daemon de secretos disponible; cuando no exista (servidores sin escritorio / SSH / WSL sin D-Bus), hacer fallback solo a variables de entorno (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) con mensajes claros. **Nunca** escribir claves en archivos propios de Aether ni en disco en texto plano."
- S3 (§2.2 shells): "soportar **Bash y Zsh** en esta entrega (cargando el `.bashrc`/`.zshrc` del usuario e inyectando envoltorios ligeros para las marcas OSC 0 de detección de agentes). `fish` y `pwsh` en Linux quedan fuera de alcance por ahora."
- S4 (§2.3 validation): "validar localmente en **WSL2 (Ubuntu)** si está disponible en la máquina (ejecutando `cargo test` y prueba real de `aether-tui` + `npm pack`), y habilitar CI obligatorio en GitHub Actions (`ubuntu-latest`) junto a `windows-latest`."
- S5 (§2.4 installer): "extender el paquete `@diegocortes07/aether` con el paquete binario opcional `@diegocortes07/aether-linux-x64` (`os: ["linux"]`, `cpu: ["x64"]`), adaptar `npm/aether/bin/aether.js`, `scripts/npm-stage.mjs`, `aether setup` y `.github/workflows/release.yml` (compilando release en `ubuntu-22.04` por compatibilidad de glibc)."
- S6 (§3): the "Lo que ya es multiplataforma (no reescribir)" list and the "Mapa exacto de acoplamientos a Windows que debes resolver" table of the brief, row by row.
- S7 (§4.1): "el socket del observador debe vivir en un directorio `0700` (socket `0600`) y verificar el usuario del proceso par mediante `SO_PEERCRED` (`ucred.uid == geteuid()`). Nunca aceptar conexiones de otros usuarios."
- S8 (§4.2): "todo subproceso lanzado por `terminal/host`, `opencode_process`, `verify/exec` y `aether/edit/run` debe ejecutarse en su propio grupo de procesos (`setpgid(0, 0)` / `setsid`) y terminarse por grupo (`kill(-pgid, SIGKILL)`) al cerrar o vencer timeout, sin dejar procesos huérfanos ni zombis."
- S9 (§4.3): "respetar estrictamente la política existente (`keyring` nativo o variables de entorno; nunca escribir tokens/API keys en JSON, SQLite, logs ni stdout)."
- S10 (§4.4): "añadir `/etc`, `/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`, `/var`, `/proc`, `/sys`, `/boot`, `/dev`, `/root` a los guardias de rutas y raíces de trabajo."
- S11 (§4.5): "Trabajar en una rama/worktree aislada creada desde `main`." "**No** hacer `git push`, **no** publicar en npm (`npm publish`), **no** crear tags ni releases remotos, y **no** integrar en `main`."
- S12 (§4.6): "Aplicar desarrollo guiado por pruebas (*test-first*: observar fallo RED antes de implementar, luego GREEN)." "Commits pequeños y revisables con Conventional Commits (aprox. <= 400 líneas por slice), con pruebas y documentación en el mismo commit." "Mantener Windows 100% verde (`node scripts/verify.mjs quick` y `full`) además de las pruebas Linux."
- S13 (§5 Fase 1): `src-tauri/src/platform_paths.rs` with "`data_root()`: Windows `%APPDATA%\dev.diegocortes.agentradar`; Linux `$XDG_DATA_HOME/aether` (fallback `~/.local/share/aether`)", "`local_state_dir()`: Windows `%LOCALAPPDATA%\agent-radar`; Linux `$XDG_STATE_HOME/aether` (fallback `~/.local/state/aether`)", "`runtime_dir()`: Linux `$XDG_RUNTIME_DIR/aether` (`0700`, fallback `local_state_dir()` si `XDG_RUNTIME_DIR` falta o es vacío)"; migrate "`tui/root.rs`, `tui/settings.rs`, `terminal.rs`, `verify/runtime.rs`, `assistant/availability.rs`, `assistant_agy.rs` y `assistant_opencode.rs` (usando `"opencode"` en Unix)"; "Añadir job `test-linux` en `.github/workflows/ci.yml` sobre `ubuntu-latest`."
- S14 (§5 Fase 2): the whole "Fase 2 — Capa de procesos Unix y compilación limpia en Linux" section. "**Meta de la fase:** `cargo check --all-targets` y tests unitarios de `verify` y `opencode_process` en verde en Linux y Windows."
- S15 (§5 Fase 3): the whole "Fase 3 — IPC del observador con Unix Domain Sockets" section, ending in "Habilitar y pasar `tests/observer_process.rs` y `tests/observer_app_args.rs` en Linux."
- S16 (§5 Fase 4): the whole "Fase 4 — TUI completa, zona horaria, `keyring` y portapapeles" section.
- S17 (§5 Fase 5): the whole "Fase 5 — Terminales embebidas en Bash/Zsh, Gentle Shell y guardias Linux" section, ending in "Habilitar y pasar `tests/terminal_host.rs`, `tests/tui_process.rs` y `tests/verify_fake_agent.rs` en Linux (gateando con `#[cfg(windows)]` solo subtests intrínsecamente Win32 como nombres 8.3 o UNC)."
- S18 (§5 Fase 6): the whole "Fase 6 — Instalador simple npm para Linux, `aether setup` y release" section.
- S19 (§6): the eight acceptance checkboxes of the brief, verbatim there.
- S20 (§7): final report with "Resumen de commits por fase y archivos creados/modificados", "Comandos de verificación ejecutados en **Linux** (WSL2/CI) y **Windows** con resultados exactos (incluyendo prueba local de `npm pack` en Linux)", "Qué quedó pendiente de verificar en vivo", and the closing line "`RAMA LISTA PARA INTEGRAR: sí` (o `no` con lo que falte)".

## Tasks

- T0 [S4, S12] inline — Windows baseline on the fresh worktree (`verify quick`) and a working Linux build/test environment. Status: pending.
- T1 [S13, S6] inline — Phase 1: `platform_paths.rs`, migrate callers, `test-linux` CI job. Status: pending.
- T2 [S14, S8, S6] inline — Phase 2: `terminal/sys/{win,unix}.rs`, Unix `opencode_process`, `verify/exec`, `verify/snapshot`, `aether/edit/run`; crate compiles on Linux. Risk: item 2, 4. Status: pending.
- T3 [S15, S7, S6] inline — Phase 3: observer IPC over Unix domain sockets with `SO_PEERCRED`; observer tests on Linux. Risk: item 2, 4. Status: pending.
- T4 [S16, S2, S9, S6] inline — Phase 4: full TUI session, timezone offset, Linux keyring with env fallback, clipboard backend. Risk: item 2. Status: pending.
- T5 [S17, S3, S10, S6] inline — Phase 5: Bash/Zsh hosted consoles with OSC 0 marks, Unix `terminal/protocol`, Gentle Shell paths, Linux system-directory guards; terminal/tui/verify integration tests on Linux. Risk: item 2. Status: pending.
- T6 [S18, S5, S1] inline — Phase 6: `npm/aether-linux-x64`, wrapper, staging, `aether setup` on Linux, release workflow (`ubuntu-22.04`), full `test-linux`, docs. Risk: item 5. Status: pending.
- T7 [S19, S20, S11, S12] verify + inline — independent verification of the high-risk units, full suites on Linux and Windows, npm pack e2e on Linux, final report. Status: pending.

## Log

- L1 (2026-12-02): "necesito que en un nuevo worktreee, trabajes sobre esto: docs/aether-linux-port-prompt.md"
- L2 (2026-12-02): prerequisite checked — `aether/instalacion-npm-setup` is merged into main (86198b8); `npm/aether/package.json` and `.github/workflows/release.yml` exist on main.
- L3 (2026-12-02): environment facts — host is Windows with only the `x86_64-pc-windows-msvc` Rust target; WSL2 is installed but its only distribution is `docker-desktop` (no Ubuntu); Docker Desktop 29.1.3 is installed but its daemon is stopped. The crate no longer depends on Tauri (plain rlib + bins), so a Linux build needs only a C toolchain (rusqlite bundled) plus whatever the Linux keyring backend requires.
