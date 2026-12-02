# Encargo para agente: instalación en un comando (`npm install`) y menú de configuración inicial de Aether

> **Cómo usar este archivo:** entrega este documento completo como prompt inicial a un agente de programación (en una rama/worktree nueva creada desde `main`, una vez integrada la documentación actual). No incluye claves, tokens ni datos personales.

---

## 1. Objetivo

Conseguir que cualquier persona en Windows pueda:

1. **Instalar Aether con un solo comando de npm** (`npm install -g <PAQUETE_NPM>`), sin necesidad de instalar Rust, Cargo ni Visual Studio C++ Build Tools.
2. **Completar toda la configuración inicial desde un menú guiado** (`aether setup` desde terminal y `/setup` dentro de la TUI) que detecte su entorno y configure proveedores, sesiones CLI, API keys, raíces de trabajo y hooks opcionales de Claude Code **sin que Aether almacene secretos en archivos propios**.

---

## 2. Contexto real del repositorio (verificado)

Antes de diseñar o escribir código, lee:

- `README.md`, `docs/ARCHITECTURE.md`, `docs/aether-providers.md`, `docs/aether-tui-commands.md` y `.aether/project.json`.
- `package.json`, `src-tauri/Cargo.toml`, `crates/aether-worktrees/Cargo.toml`, `.github/workflows/ci.yml` y `scripts/verify.mjs`.

Hechos actuales del código que debes respetar y corregir donde corresponda:

| Área | Estado actual en el código | Archivos clave |
|---|---|---|
| Binarios Rust | `aether-tui`, `aether-observer`, `agent-radar-history` (`src-tauri`) y `aether-worktrees` (`crates/aether-worktrees`). `aether-tui` también despacha `--observer`, `--observer-stop` y `--terminal-host`. | `src-tauri/src/bin/aether-tui.rs`, `src-tauri/src/lib.rs` |
| Motor `auto` | Por defecto `auto` solo intenta `deepseek` (si hay clave) y, si no, `agy`. **No** selecciona `claude` ni `openai` aunque estén listos. | `src-tauri/src/assistant/engine.rs` |
| Claves API | `anthropic-api` y `openai-api` leen Windows Credential Manager (`aether-radar`) y hacen fallback a `ANTHROPIC_API_KEY` / `OPENAI_API_KEY`. DeepSeek solo lee Windows Credential Manager (`deepseek-api-key`) sin fallback de entorno. | `src-tauri/src/assistant/api.rs`, `src-tauri/src/deepseek_balance.rs`, `src-tauri/src/assistant_deepseek.rs` |
| Mensajes heredados | `api.rs` aún muestra `"Usa /key anthropic o los ajustes."` / `"o los ajustes."` pese a que ya no existe pantalla de ajustes de escritorio. | `src-tauri/src/assistant/api.rs` |
| Raíces de trabajo | Por defecto usa `%USERPROFILE%\Documents\GitHub`. Añadir raíces solo es posible vía herramienta `add_root` en el chat (requiere un LLM ya funcionando); no existe `/roots`. | `src-tauri/src/aether.rs`, `src-tauri/src/aether/workspace.rs`, `src-tauri/src/persistence.rs` |
| Hooks de Claude | Plantillas manuales en `docs/claude-code-hooks.json` y `docs/claude-statusline.json` (usa `scripts/claude-statusline.mjs` con marcador `<RUTA_AL_REPO>`). | `docs/claude-code-hooks.json`, `docs/claude-statusline.json`, `scripts/claude-statusline.mjs` |
| Memoria Engram | Cliente HTTP pasivo contra `http://127.0.0.1:7437` sin variable de override. | `src-tauri/src/engram.rs` |
| Verificación Windows | En Windows `cargo test` a secas falla por `TEMP` dentro de `AppData`. Se debe usar `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`. | `scripts/verify.mjs`, `.aether/project.json` |

---

## 3. Reglas e invariantes de seguridad (obligatorias)

1. **Cero secretos en archivos propios de Aether:** Aether **nunca** debe escribir API keys ni tokens en `tui-settings.json`, `radar_memory.db`, archivos `.env`, logs, stdout ni el repositorio.
   - Para sesiones CLI (`claude`, `codex`, `gh`, `opencode`, `agy`), Aether solo detecta si la CLI está instalada/autenticada o delega al comando oficial de login del proveedor (`codex login`, `gh auth login`, etc.).
   - Para API keys (`deepseek`, `anthropic-api`, `openai-api`), el menú solo ofrece: (a) guardarlas en el **Administrador de credenciales de Windows** (`keyring`, servicio `aether-radar`, con entrada enmascarada) o (b) usar **variables de entorno** del proceso/usuario (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `DEEPSEEK_API_KEY`) sin persistirlas en ningún archivo de Aether.
2. **Modificaciones externas siempre explícitas y reversibles:**
   - Antes de tocar `~/.claude/settings.json`, mostrar exactamente qué bloque se va a fusionar, pedir confirmación explícita y crear una copia de seguridad (`settings.json.aether-backup-<timestamp>`). Nunca sobrescribir ajustes ajenos del usuario.
   - Toda carpeta registrada como raíz de trabajo debe pasar por `root_is_acceptable` (`src-tauri/src/aether/workspace.rs`) y auditarse en `action_audit_log`.
3. **Sin publicación automática ni acciones destructivas:**
   - Trabajar en una rama aislada creada desde `main`.
   - **No** hacer `git push`, **no** publicar en npm (`npm publish`), **no** crear tags ni releases remotos, y **no** integrar en `main`.
4. **Disciplina de ingeniería:**
   - Aplicar desarrollo guiado por pruebas (*test-first*: observar fallo RED antes de implementar, luego GREEN) para toda lógica nueva.
   - Dividir la implementación en commits pequeños con mensajes Conventional Commits (aprox. <= 400 líneas por slice), manteniendo pruebas y documentación junto a cada cambio.

---

## 4. Plan por fases

> **Antes de tocar código en la Fase 2**, pregunta al usuario en una sola consulta corta qué nombre/scope quiere para el paquete npm (p. ej. `@<usuario>/aether` o `aether-cli`, porque `aether` sin scope suele estar ocupado en npm) y si desea también distribución futura por `winget`. Mientras tanto, puedes avanzar la Fase 1 sin bloquear nada.

### Fase 1 — Menú de configuración inicial y eliminación de fricciones en `aether-tui`

#### 1.1 Selección automática inteligente (`auto`)
- Actualizar `src-tauri/src/assistant/engine.rs` para que `auto` conserve el orden actual (`deepseek` con clave disponible -> `agy` disponible) y, si ninguno está listo, continúe con `claude` y luego `openai` cuando su CLI y sesión estén disponibles según la comprobación pasiva de `availability`.
- Mantener la garantía existente: nunca cambiar en silencio; `EngineUse` y la cabecera/estado siempre informan qué motor respondió.
- Añadir pruebas unitarias cubriendo todas las combinaciones de disponibilidad.

#### 1.2 Respaldo por variable de entorno para DeepSeek y limpieza de textos
- En `src-tauri/src/assistant_deepseek.rs` / `src-tauri/src/deepseek_balance.rs` (y ensamblado en `tui`/`assistant`), leer la clave de DeepSeek desde Windows Credential Manager primero y, si no existe entrada, aceptar `DEEPSEEK_API_KEY` desde el entorno del proceso (solo lectura, nunca persistida en disco ni devuelta en errores/logs).
- Actualizar los mensajes obsoletos en `src-tauri/src/assistant/api.rs` para quitar `"o los ajustes"` y dirigir al usuario a `/key <proveedor>` o `/setup`.
- Opcional acotado: permitir `AETHER_ENGRAM_URL` en `src-tauri/src/engram.rs` validando estrictamente que sea `http://127.0.0.1:<puerto>` (rechazar cualquier host distinto de loopback).

#### 1.3 Comando `/roots` en la TUI
- Añadir `/roots` a `src-tauri/src/tui/commands.rs` (y actualizar `docs/aether-tui-commands.md`):
  - `/roots`: lista las raíces actuales (indicando si está usando el valor por defecto `%USERPROFILE%\Documents\GitHub` y si la carpeta existe en disco).
  - `/roots add <ruta>`: valida con `root_is_acceptable`, pide confirmación en la tarjeta estándar de la TUI y guarda en `aether_roots` con fila de auditoría `aether_root_add`.
  - `/roots remove <ruta>`: pide confirmación y elimina la raíz con fila de auditoría `aether_root_remove`.
- Debe funcionar aunque el usuario todavía no tenga ningún proveedor LLM configurado.

#### 1.4 Asistente interactivo `aether-tui --setup` y `/setup`
Diseñar e implementar un flujo guiado reutilizable (lanzable como `aether-tui --setup` desde la terminal y como `/setup` dentro de la TUI; además, si en el primer arranque no hay ningún proveedor listo, ofrecer abrirlo una sola vez sin bloquear la salida ni el uso pasivo del radar):

1. **Paso 1 — Diagnóstico del entorno (solo lectura):**
   - Muestra una tabla clara de lo detectado: `claude`, `codex`, `opencode`, `agy`, `gentle-shell`, `gh` y Engram (`127.0.0.1:7437`).
2. **Paso 2 — Proveedor principal de AETHER:**
   - Selector interactivo con los 7 motores (`auto`, `claude`, `openai`, `deepseek`, `agy`, `anthropic-api`, `openai-api`), indicando cuáles ya están listos y cuáles requieren login o clave.
   - Permite elegir modelo (`/model`) y esfuerzo (`/effort`) iniciales.
3. **Paso 3 — Credenciales (sin guardar secretos en archivos de Aether):**
   - Si eligió CLI (`claude`, `openai`/`codex`): muestra estado de sesión y ofrece lanzar el comando oficial de login (`codex login` / instrucciones oficiales de `claude`) sin leer ni copiar tokens.
   - Si eligió API (`deepseek`, `anthropic-api`, `openai-api`): ofrece elegir entre:
     - Guardar en el Administrador de credenciales de Windows (campo oculto tipo contraseña, mismo mecanismo de `/key`).
     - Usar variable de entorno (`DEEPSEEK_API_KEY` / `ANTHROPIC_API_KEY` / `OPENAI_API_KEY`), comprobando si ya está presente en el entorno actual y mostrando el comando PowerShell exacto si falta (sin escribir archivos).
4. **Paso 4 — Raíces de trabajo:**
   - Comprueba si `%USERPROFILE%\Documents\GitHub` existe; ofrece crearla (con confirmación) o añadir otra ruta validada por `root_is_acceptable`.
5. **Paso 5 — Integración opcional con Claude Code:**
   - Muestra si `~/.claude/settings.json` ya tiene los hooks HTTP (`http://127.0.0.1:47821/hooks/claude`) y el `statusLine`.
   - Con confirmación explícita del usuario, crea backup en `~/.claude/settings.json.aether-backup-<timestamp>` y fusiona los hooks y/o el `statusLine` apuntando a la ruta real de `claude-statusline.mjs` (nunca borra hooks ni claves existentes del usuario).
6. **Paso 6 — Resumen final:**
   - Muestra proveedor activo, raíces configuradas, agentes listos y un botón/tecla para entrar directo a `aether-tui`.

> **Pruebas obligatorias de la Fase 1:** pruebas herméticas con directorios temporales y *mocks* de credenciales/entorno/hooks (nunca tocar el `%APPDATA%`, `~/.claude/settings.json` ni el Credential Manager real del usuario durante los tests).

---

### Fase 2 — Empaquetado npm y distribución sin Rust ni MSVC

#### 2.1 Arquitectura de paquetes npm (patrón *wrapper* + binario por plataforma)
Crear la estructura para publicar Aether en npm sin compilación local del usuario:

- **Paquete principal (`<PAQUETE_NPM>`):**
  - `bin`: `{ "aether": "bin/aether.js" }`.
  - `optionalDependencies`: paquete binario de Windows (`<PAQUETE_NPM>-win32-x64` con `os: ["win32"]`, `cpu: ["x64"]`).
  - Incluye `scripts/claude-statusline.mjs` y plantillas de configuración (`docs/claude-code-hooks.json`) en una ruta estable dentro del paquete para que `aether setup` conozca su ruta exacta al instalar el `statusLine`.
- **Subcomandos del *wrapper* `bin/aether.js`:**
  - `aether` -> ejecuta `aether-tui.exe` heredando `stdio` y código de salida.
  - `aether setup` -> ejecuta `aether-tui.exe --setup`.
  - `aether stop` -> ejecuta `aether-tui.exe --observer-stop`.
  - `aether history <args...>` -> ejecuta `agent-radar-history.exe`.
  - `aether worktrees <args...>` -> ejecuta `aether-worktrees.exe`.
  - `aether --help` / `aether --version` -> ayuda clara y versión sin errores.
  - Si falta el binario de plataforma (por ejemplo en un sistema no soportado aún), mostrar un mensaje claro en español explicando que Aether requiere Windows 64-bit y cómo instalarlo o compilarlo.

#### 2.2 Workflow de release (`.github/workflows/release.yml`)
- Disparado solo por tags `v*` o `workflow_dispatch` (nunca en pushes normales ni PRs).
- En `windows-latest`:
  1. Ejecuta `node scripts/verify.mjs full`.
  2. Compila en release `src-tauri` (`aether-tui.exe`, `aether-observer.exe`, `agent-radar-history.exe`) y `crates/aether-worktrees` (`aether-worktrees.exe`).
  3. Genera `SHA256SUMS.txt` de los binarios.
  4. Empaqueta el paquete binario `win32-x64` y el paquete *wrapper* principal (verificando sincronización de versión).
  5. Adjunta los artefactos a GitHub Release; la publicación en npm queda protegida detrás de un input/condición explícita y secreto `NPM_TOKEN` (con `provenance` si aplica).

#### 2.3 Verificación local end-to-end (sin publicar nada)
- Script o prueba automatizada que:
  1. Empaqueta ambos paquetes con `npm pack` en un directorio temporal (fuera del repo).
  2. Instala los `.tgz` locales en un prefijo aislado (`npm install --prefix <TEMP>`).
  3. Ejecuta el comando `aether` instalado para verificar `aether --help`, `aether history --help`, `aether worktrees --help` y la resolución de `claude-statusline.mjs`.
- Actualizar `README.md` poniendo arriba la instalación rápida con `npm install -g <PAQUETE_NPM>` + `aether setup`, y dejando la compilación desde código fuente en una sección «Desarrollo desde el código fuente».

---

## 5. Criterios de aceptación

- [ ] `auto` selecciona `claude` u `openai` cuando no hay DeepSeek ni `agy` disponibles, con pruebas unitarias en verde.
- [ ] `DEEPSEEK_API_KEY` funciona como respaldo de entorno sin escribir la clave en disco; desaparecen los textos heredados `"o los ajustes"`.
- [ ] `/roots`, `/roots add <ruta>` y `/roots remove <ruta>` funcionan en la TUI sin depender de un proveedor LLM y pasan validación + auditoría.
- [ ] `aether-tui --setup` y `/setup` permiten diagnosticar el entorno, elegir proveedor, configurar credenciales sin guardar secretos en archivos de Aether, preparar raíces y fusionar hooks de Claude con copia de seguridad previa.
- [ ] El paquete npm *wrapper* + paquete binario `win32-x64` se empaquetan e instalan localmente con `npm pack` en un prefijo temporal y ejecutan `aether --help`, `aether history --help` y `aether worktrees --help` con éxito.
- [ ] `.github/workflows/release.yml` es válido y no publica nada automáticamente en PRs.
- [ ] `README.md` y `docs/aether-tui-commands.md` reflejan el flujo nuevo sin enlaces rotos ni rutas personales.
- [ ] `node scripts/verify.mjs quick` y `node scripts/verify.mjs full` pasan en verde.
- [ ] Todos los cambios están en commits pequeños Conventional Commits en la rama de la misión, sin cambios sin commitear, sin `git push` y sin `npm publish`.

---

## 6. Formato del informe final esperado del agente

Al terminar, entrega:

1. Resumen de commits realizados (Fase 1 y Fase 2) y archivos creados/modificados.
2. Comandos de verificación ejecutados y sus resultados exactos (`verify.mjs quick`, `verify.mjs full`, prueba local de `npm pack`).
3. Qué quedó pendiente de verificar en vivo (por ejemplo, publicación real en el registro npm con `NPM_TOKEN` o prueba en un Windows limpio sin Rust).
4. Línea final: `RAMA LISTA PARA INTEGRAR: sí` (o `no` con lo que falte).
