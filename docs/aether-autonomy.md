# Autonomía acotada de AETHER

Contrato de ejecución acotada para AETHER: cambios micro seguros in-place bajo control en Rust y delegación explícita para cualquier trabajo mayor.

## Estado actual: Fase 1 (micro in-place, checkpoint, ledger y `/undo`)

La **Fase 1** habilita las ediciones micro acotadas de AETHER detrás del interruptor `/edits on`:

- **Herramienta `edit_file { folder, path, edits: [{ old, new }] }`:** reemplazos atómicos sobre un archivo versionado existente (conserva UTF-8 BOM, fin de línea CRLF/LF y salto final). Falla sin escribir con `no_match`, `ambiguous_match`, solapamiento, `no_change` o `diff_too_large` (> 4000 caracteres).
- **Tarjeta única con diff completo (`Op::Edit`):** toda escritura pasa por `Pending::Op` / `ask_op` / `run_op`, requiere confirmación por teclado (nunca por voz), muestra el diff completo en `ConfirmPart::data` y recalcula el hash (`git hash-object --no-filters`) al «sí» para rechazar con `changed_since_proposal` si el archivo cambió entretanto.
- **Escritura atómica y estado en Rust:** escribe en archivo temporal en la misma carpeta y reemplaza atómicamente. Al finalizar una edición aprobada, Rust añade `Estado: sin verificar` (la verificación con `run_command` llega en Fase 2).
- **Checkpoint y `/undo`:** copia por turno en `%LOCALAPPDATA%\agent-radar\aether\checkpoints\<conversación>\<turno>\` con `manifest.json` (`path`, `hash_before`, `hash_after` vía `git hash-object --no-filters`), tope de 10 archivos / 5 MiB por turno y retención de 20 turnos. `/undo` restaura los archivos y elimina el intercambio si ningún archivo cambió externamente (auditado como `aether_undo`); si algún archivo cambió, no toca ni archivos ni conversación y los lista.
- **Ledger acumulativo:** reconstruido desde los manifiestos de checkpoint y `git status`, cuenta los archivos de AETHER todavía modificados respecto de `HEAD` (sin duplicar líneas de un mismo archivo y limpiándose automáticamente tras commit, descarte o `/undo`).
- **Prompt y auditoría:** con `edits` apagado el prompt, herramientas y auditoría siguen siendo idénticos byte a byte a `main`. Con `edits` activo se inyectan el bloque `AUTONOMY CONTRACT`, `edit_file` y la línea de estado; se auditan `aether_edit` (antes de escribir), `aether_autonomy_decision` (en cada `Escalate`/`Refuse` real, sin guardar rutas secretas) y `aether_undo`.
- **Fases pendientes (no implementadas aún):**
  - **Fase 2:** `run_command` acotado (`cargo check`, `cargo clippy`), `Op::Run`, `verification_failed`, encadenamiento post-«sí» (§4.3) y pie de verificación en Rust.
  - **Fase 3:** escalado a T3 con tarjeta de delegación y archivo de handoff fuera del repo.
  - **Fase 4:** bloques `Entry::Tool` enriquecidos, `Ctrl+O`, `/tools`, `/diff` sin argumento y pill `EDITA`.

## Carriles (T0 / T1 / T3)

| Carril | Nombre | Alcance |
|---|---|---|
| **T0** | Solo lectura | Techo por defecto cuando `edits` está apagado o falta alguna precondición (`plan_mode`, `no_conversation`, `project_not_allowed`, `not_git`). |
| **T1** | Micro in-place | Hasta **1 archivo** ya existente y **≤ 20 líneas cambiadas** (añadidas + borradas), acumuladas por conversación en el `ImpactLedger`. |
| **T3** | Delegar | Todo lo que exceda T1, toque rutas escaladas o ocurra con un agente vivo en el proyecto. |

La función pura `aether::edit::check` es monotónica: nadie puede bajar de carril una propuesta ya escalada.

## Guardas de ruta y categorías

### Negativas duras (`Refuse`, §3.1)

- **Rutas inválidas o fuera del proyecto (`path`):** `..`, rutas absolutas externas, UNC, nombres de dispositivo de Windows (`CON`, `NUL`, `PRN`, `AUX`, `COM1..9`, `LPT1..9`), ADS (`:` en un componente), nombres cortos 8.3 (`~<dígito>`), componentes terminados en `.` o espacio, symlinks/junctions que escapan del proyecto (comparación sin distinguir mayúsculas en Windows).
- **Secretos (`secret`):** `.git/`, `.ssh/`, `.aws/`, `.gnupg/`, `.kube/`, `.docker/`, `.azure/`, `.gcloud/`, `.gemini/`, `.claude/`, `.config/`, `.terraform/`, `.password-store/`, `appdata/`, `.codex/`, `.gentle-shell/` y nombres detectados por `lookups::secretish` (`.env*`, claves, tokens, credenciales).
- **Binarios (`binary`):** archivos binarios o no UTF-8.
- **Árbol sucio del usuario (`dirty_tree`):** archivos con cambios locales del usuario sin confirmar en esa ruta.

> Nota de plataforma (Windows): los hardlinks sobre un mismo archivo no tienen una detección estable y portable en Phase 0 y quedan documentados como riesgo conocido.

### Escalado obligatorio a T3 (`Escalate(Delegate)`, §3.2)

- **Presupuesto (`budget`):** más de 1 archivo o más de 20 líneas cambiadas contando el `ImpactLedger` acumulado de la conversación más la propuesta.
- **Categoría (`category`):**
  - dependencias y lockfiles (`Cargo.toml`, `Cargo.lock`, `package.json`, `pnpm-lock.yaml`, `package-lock.json`, `yarn.lock`, `pyproject.toml`, `requirements*.txt`, `go.mod`, `go.sum`, `*.csproj`, `*.sln`);
  - CI, infra y despliegue (`.github/`, `Dockerfile*`, `docker-compose*`, `*.tf`, `*.yml`, `*.yaml`);
  - migraciones y esquema (`migrations/`, `migration/`, `*.sql`, `schema.prisma`, `schema.rb`);
  - scripts de build y configuración (`build.rs`, `*.config.{js,ts,mjs,cjs}`, `.cargo/`, `rust-toolchain*`, `tauri.conf.json`, `src-tauri/capabilities/`);
  - instrucciones de agentes (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, `.cursorrules`, `.cursor/`);
  - configuración de Git (`.gitattributes`, `.gitmodules`);
  - directorios de artefactos o dependencias (`vendor/`, `node_modules/`, `target/`, `dist/`, `build/`) y archivos generados (`@generated` o `DO NOT EDIT` en las primeras 5 líneas);
  - operaciones `Create`, `Delete` o `Rename`.
- **Agente vivo (`live_agent`, decisión L2-1A):** hay un terminal vivo en el proyecto según la semántica de `assistant::actions::targets`:
  - `alive == false` → no cuenta como vivo;
  - `program == PROGRAM_SHELL` → vivo si algún `AgentRun` en `agents` sigue ejecutándose (`ended_ms.is_none()`) con `cwd` canonicalizado dentro del proyecto;
  - `program != PROGRAM_SHELL && program != PROGRAM_TEST_SHELL` → vivo si el `cwd` canonicalizado de la sesión está dentro del proyecto, incluso cuando `agents` se vació tras enlazar el feed.
- **Verificación (`verification_failed`):** dos checks seguidos fallidos tras una edición (`failed_checks >= 2`).
- **Petición explícita (`user_asked`):** el usuario solicita delegar.

## Motivos (`Reason`, §3.4)

| Código | Veredicto | Significado |
|---|---|---|
| `budget` | `Escalate(Delegate)` | Supera 1 archivo o 20 líneas cambiadas |
| `category` | `Escalate(Delegate)` | Ruta o tipo de cambio reservado a delegación |
| `live_agent` | `Escalate(Delegate)` | Hay un agente vivo trabajando en el proyecto |
| `verification_failed` | `Escalate(Delegate)` | Dos comprobaciones seguidas fallaron |
| `user_asked` | `Escalate(Delegate)` | El usuario pidió delegar |
| `switch_off` | `Refuse` | `/edits` apagado |
| `plan_mode` | `Refuse` | Modo plan activo (prevalece sobre `/edits`) |
| `project_not_allowed` | `Refuse` | Proyecto fuera de raíces o proyectos conocidos |
| `not_git` | `Refuse` | La carpeta no es un repositorio Git |
| `no_conversation` | `Refuse` | Sin conversación activa (p. ej. escritorio) |
| `path`, `secret`, `binary`, `dirty_tree` | `Refuse` | Guardas de ruta, contenido o árbol del usuario |
| `no_match`, `ambiguous_match`, `no_change`, `changed_since_proposal`, `diff_too_large` | `Refuse` | Errores de coincidencia o frescura de `edit_file` |

## Interruptor `/edits on|off` y congelado por turno (L2-2A)

- El campo `AutonomySettings.edits` (por defecto `false`) se persiste en `jarvis_settings` (`key = 'autonomy'`, JSON `camelCase`) y queda cubierto por `AutonomySettings::effective()`: cuando `enabled == false` (o tras `stop_all()`), `effective().edits` vale `false`.
- `/edits on` activa `edits = true` y `enabled = true` sin alterar `investigate`, `proactive`, `auto_message`, `auto_spawn`, `auto_kill` ni `auto_create`.
- `/edits off` pone `edits = false` sin modificar `enabled`.
- Todo cambio queda registrado en `action_audit_log` con `action_kind = 'autonomy_settings'`.
- Al iniciar cada turno en `Aether::say_scoped_with_origin`, `effective().edits` se congela una sola vez para ese turno (`turn_edits`), de modo que un cambio en la base de datos a mitad de turno no altera el permiso del turno en curso.
