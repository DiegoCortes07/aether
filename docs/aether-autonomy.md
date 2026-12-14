# Autonomía acotada de AETHER

Contrato de ejecución acotada para AETHER: cambios micro seguros in-place bajo control en Rust y delegación explícita para cualquier trabajo mayor.

## Estado actual: Fase 2 (`run_command`, `Op::Run`, encadenamiento post-«sí» y verificación)

La **Fase 2** completa la ejecución y verificación acotada de AETHER detrás del interruptor `/edits on`:

- **Herramienta `edit_file { folder, path, edits: [{ old, new }] }`:** reemplazos atómicos sobre un archivo versionado existente (conserva UTF-8 BOM, fin de línea CRLF/LF y salto final). Falla sin escribir con `no_match`, `ambiguous_match`, solapamiento, `no_change` o `diff_too_large` (> 4000 caracteres).
- **Tarjeta única con diff completo (`Op::Edit`):** toda escritura pasa por `Pending::Op` / `ask_op` / `run_op`, requiere confirmación por teclado (nunca por voz), muestra el diff completo en `ConfirmPart::data` y recalcula el hash (`git hash-object --no-filters`) al «sí» para rechazar con `changed_since_proposal` si el archivo cambió entretanto.
- **Herramienta `run_command { folder, command }` y `Op::Run`:**
  - Sujeta al mismo interruptor `/edits on` y bloqueada en modo plan (`READ_ONLY_TOOLS` no la incluye).
  - Usa la allowlist ampliada solo para AETHER (`verify::allowlist::check_aether`: todo lo de `verify::allowlist::check` más `cargo check` y `cargo clippy` sin `--fix`; el verificador existente sigue rechazando `cargo check`).
  - Requiere confirmación explícita por teclado (`Op::Run`, `typed_only = true`), nunca por voz y nunca sin tarjeta.
  - Se audita como `aether_run` (estado `pending` antes de ejecutar y `ok`/`failed` al terminar); los rechazos de allowlist quedan auditados en `aether_autonomy_decision` con el comando enmascarado.
  - En Windows ejecuta vía `verify::exec` con `JobObject`, timeout acotado, `stop` y reutilización del directorio `target` del proyecto para Cargo; en otros targets compila y responde `sin verificar: run_command solo está disponible en Windows`.
- **Encadenamiento post-«sí» en 2 tarjetas (§4.3):** tras aprobar `Op::Edit`, Rust re-entra una vez en `think` inyectando el resultado de `edit_file` para que el modelo pueda pedir `run_command` (segunda tarjeta `Op::Run`). Si el modelo responde sin verificación, Rust añade `\n\nEstado: sin verificar`.
- **Pie de verificación y `verification_failed`:**
  - Si `Op::Run` pasa: resetea el contador de fallos seguidos (`failed_checks`) y termina con la línea en Rust `verificado: <comando>`.
  - Si `Op::Run` falla o agota tiempo: incrementa `failed_checks` para `(conversación, proyecto)` y añade `verificación fallida: <resumen>`. A partir de 2 fallos seguidos (o al intentar otro `edit_file` con `failed_checks >= 2`), audita `verification_failed` en `aether_autonomy_decision`. En el segundo fallo, reanuda el modelo durante un máximo de dos pasos que solo permiten proponer `dispatch_mission` con handoff en ese repositorio. Nunca autoriza ni lanza una misión automáticamente.
- **Checkpoint y `/undo`:** copia por turno en `%LOCALAPPDATA%\agent-radar\aether\checkpoints\<conversación>\<turno>\` con `manifest.json` (`path`, `hash_before`, `hash_after` vía `git hash-object --no-filters`), tope de 10 archivos / 5 MiB por turno y retención de 20 turnos. `/undo` restaura los archivos y elimina el intercambio si ningún archivo cambió externamente (auditado como `aether_undo`); si algún archivo cambió, no toca ni archivos ni conversación y los lista.
- **Ledger acumulativo y raíz Git:** reconstruido desde los manifiestos de checkpoint y `git status`, normalizando subdirectorios `cwd` hasta la raíz `.git` para que sesiones abiertas en subcarpetas vean el mismo ledger y agentes vivos.
- **Prompt y auditoría:** con `edits` apagado el prompt, herramientas y auditoría siguen siendo idénticos byte a byte a `main`. Con `edits` activo se inyectan `AUTONOMY CONTRACT`, `edit_file`, `run_command` y la línea de estado; se auditan `aether_edit`, `aether_run`, `aether_autonomy_decision` y `aether_undo`.
- **Fases pendientes de integración:**
  - **Fase 3:** la delegación con handoff requiere confirmación. La integración de checkpoint admite un único archivo pendiente con una cadena de hashes verificable; otras situaciones se rechazan.
  - **Fase 4:** bloques `Entry::Tool` enriquecidos, `Ctrl+O`, `/tools`, `/diff` sin argumento y pill `EDITA`.

## Fase 3: registro de herramientas, digest y base del handoff

- `aether_turn_tools` conserva hasta 64 registros por turno de usuario persistido. Los resúmenes son estados fijos; el detalle solo admite rutas relativas validadas del proyecto activo o el nombre y subcomando fijo de un verificador permitido. No guarda argumentos arbitrarios, salidas ni contenido de archivos. Al borrar el turno se borran sus registros.
- Con `/edits on` y un turno persistido, AETHER registra las consultas locales y el resultado de las ediciones y comprobaciones ejecutadas tras la aprobación. Las lecturas externas o rechazadas no guardan su ruta. El prompt del siguiente turno puede incluir los metadatos recientes de esa conversación como datos no confiables, con un máximo de 12 000 bytes y solo si caben en el contexto. Con el interruptor apagado no se registra ni se añade el digest.
- El borrador aporta `objective`, el único campo obligatorio (si falta, vale la `task` de la llamada), y solo cuando tiene algo real que decir `context`, `constraints`, `format`, `plan`, `acceptance` y `related_agents`. Una sección sin contenido no se escribe. AETHER añade con palabras fijas el marco inicial, dónde trabaja la misión (`project`), los agentes relacionados que reconoce en sus propios registros y el cierre (`finish`). Qué contiene el archivo, quién escribe cada parte y qué obliga al agente está en `docs/aether-handoffs.md`. Rust incorpora las lecturas correctas del turno (`files_read`) y admite el diff que aporte la integración con el checkpoint (`partial_diff`), cada uno solo cuando existe. El diff tiene un máximo de 4 KiB y esa evidencia de 8 KiB en total; los cortes se indican con `[truncado]`.
- El almacén usa la misma base local que verify: `%LOCALAPPDATA%\agent-radar\aether\handoffs\<mission-id>.md`, fuera del proyecto, sin sobrescribir un handoff existente. Con `/edits on`, el despacho del modelo siempre produce un handoff: basta `objective` (o la `task`). Se rechaza la llamada que no trae ninguno de los dos, y también la que trae un `handoff` que dice algo sin usar ninguno de sus nombres (prosa, u otros campos): lanzar solo con la `task` descartaría en silencio lo que escribió el modelo. Solo tras el «sí» y el registro en `aether_dispatch_mission` escribe el archivo y entrega `Lee primero el handoff: <ruta>` mediante el transporte existente. Las lecturas pertenecen al repo de la misión. OpenCode sigue disponible; L14 solo exime su prueba de acceso al handoff. Si hay una edición pendiente de AETHER en esa conversación y ese proyecto, la tarjeta indica que se revertirá por defecto. Escribe «sí, conserva» para aprobar sin revertir. Si la tarjeta exige la frase de seguridad, añade `, conserva` a esa frase para conservar. Rust deriva el diff del checkpoint, registra su hash sin filtros en la auditoría y vuelve a validar los hashes y el índice antes de auditar y antes de restaurar. Si el índice guarda LF y la copia guarda CRLF, comprueba esa equivalencia sin filtros y restaura los bytes originales, incluido el BOM. Cuando se usa el selector de modelo habitual, la elección conserva el handoff y el checkpoint exactos; sigue haciendo falta confirmar la tarjeta. `MissionRequest` solo gana `motive`: el objetivo y el contexto del handoff.
- Como el agente solo recibe `Lee primero el handoff: <ruta>` y el handoff no se vuelve a leer, al lanzar la misión AETHER registra en `aether_mission_briefs` su objetivo y su motivo (el contexto del handoff), acotados y enmascarados, sin la ruta del handoff. Así `agent_tree` y World dicen qué se le encargó, por qué y qué hace ahora, también tras reiniciar AETHER, y `mission_status` añade, para las misiones de esta ejecución, su fase según su sesión y su Git; lo que no saben lo dicen como «sin datos» (docs/aether-tui.md, **Missions**; handoff dc46ac).

## Declaración de fin de tarea

Al lanzar Claude, Codex, Gentle Shell, Antigravity u OpenCode con una tarea, AETHER le pide al asistente que, solo al terminar, deje `AETHER:TASK_DONE` como última línea de su respuesta, sin comillas ni formato. Las misiones con rama conservan su formato: la línea exacta `RAMA LISTA PARA INTEGRAR: sí` también declara fin; `RAMA LISTA PARA INTEGRAR: no` y `SIN CAMBIOS` no. El marcador declara el fin de la tarea, no que las pruebas hayan pasado. Si la instrucción no cabe junto a la tarea en el envío inicial, se conserva la tarea sin recortarla.

Radar solo reconoce la declaración en texto capturado del asistente raíz. Si la captura está apagada, el programa no entrega la respuesta, el texto disponible no permite verificar la última línea o el agente omite el marcador, no hay aviso de fin. No se deduce del silencio, del fin de turno, de cerrar la terminal ni del diff.

## Carriles (T0 / T1 / T3)

| Carril | Nombre | Alcance |
|---|---|---|
| **T0** | Solo lectura | Techo por defecto cuando `edits` está apagado o falta alguna precondición (`plan_mode`, `no_conversation`, `project_not_allowed`, `not_git`). |
| **T1** | Micro in-place | Hasta **1 archivo** ya existente y **≤ 20 líneas cambiadas** (añadidas + borradas), acumuladas por conversación en el `ImpactLedger`. |
| **T3** | Delegar | Todo lo que exceda T1, toque rutas escaladas o ocurra con un agente vivo en el proyecto. |

La función pura `aether::edit::check` es monotónica: nadie puede bajar de carril una propuesta ya escalada.

`no_conversation` limita solo la edición in-place (T1) y `run_command`: necesitan un turno guardado para su checkpoint. Delegar (T3) no lo exige. Con un motor de API directa (que no guarda el turno), `dispatch_mission` propone la delegación igual, con tu confirmación; el handoff sale sin la sección de archivos leídos.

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
  - scripts de build y configuración (`build.rs`, `*.config.{js,ts,mjs,cjs}`, `.cargo/`, `rust-toolchain*`);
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
| `no_conversation` | `Refuse` | Sin conversación activa |
| `path`, `secret`, `binary`, `dirty_tree` | `Refuse` | Guardas de ruta, contenido o árbol del usuario |
| `no_match`, `ambiguous_match`, `no_change`, `changed_since_proposal`, `diff_too_large` | `Refuse` | Errores de coincidencia o frescura de `edit_file` |

## Interruptor `/edits on|off` y congelado por turno (L2-2A)

- El campo `AutonomySettings.edits` (por defecto `false`) se persiste en `jarvis_settings` (`key = 'autonomy'`, JSON `camelCase`) y queda cubierto por `AutonomySettings::effective()`: cuando `enabled == false` (o tras `stop_all()`), `effective().edits` vale `false`.
- `/edits on` activa `edits = true` y `enabled = true` sin alterar `investigate`, `proactive`, `auto_message`, `auto_spawn`, `auto_kill` ni `auto_create`.
- `/edits off` pone `edits = false` sin modificar `enabled`.
- Todo cambio queda registrado en `action_audit_log` con `action_kind = 'autonomy_settings'`.
- Al iniciar cada turno en `Aether::say_scoped_with_origin`, `effective().edits` se congela una sola vez para ese turno (`turn_edits`), de modo que un cambio en la base de datos a mitad de turno no altera el permiso del turno en curso.

## Perfiles y control con `/autonomy` (C1)

- Perfiles: `strict` (por defecto) deja todo apagado; `dev` enciende `enabled`, `auto_create`, `auto_spawn` y `edits` y deja `auto_kill` apagado; `custom` es lo que resulta de mover interruptores sueltos con `/autonomy set` y no se aplica por nombre. El perfil mostrado es `Preset::of` de los interruptores efectivos.
- Ámbito: el global vive en `jarvis_settings`; cada proyecto puede tener una anulación propia (tabla `project_autonomy_overrides`) que rige para su carpeta y sus subcarpetas, y la anulación de la carpeta más cercana gana. Un proyecto sin anulación hereda los interruptores globales.
- Interruptor maestro: con `enabled` global apagado todo queda apagado, aunque un proyecto tenga anulación. `/autonomy preset` o `set` con `--project` avisa de ello.
- `/autonomy preset <strict|dev>` pide confirmación (la siguiente línea `sí` lo aplica; cualquier otra lo cancela). `/autonomy set <bandera> <on|off>` se aplica al instante. `auto_verify` se guarda, pero todavía nada lo usa.
- `/autonomy stop` (freno de emergencia, siempre sin confirmación) apaga `enabled` global, conserva los demás interruptores globales y borra todas las anulaciones de proyecto en un solo paso; cancela un preset pendiente.
- Auditoría: cada cambio hecho con `/autonomy` (`preset`, `set` y `stop`) escribe una fila `action_kind = 'autonomy_settings'` en `action_audit_log`, con origen, antes y después, en la misma transacción que el cambio. Mostrar el estado no escribe nada.
- Techo duro: las acciones que exigen `AUTORIZO PELIGRO` (push inicial, publicar ramas, repos públicos, borrar agentes, añadir raíces, borrados irreversibles) no son interruptores, así que ningún perfil ni bandera las automatiza.
- Límites de tasa que muestra `/autonomy`: `create_project` solo, como máximo 5 cada 5 minutos; acciones automáticas, como máximo 6 cada 5 minutos (3 paradas).
- La barra muestra `AUTO: <perfil>` cuando el proyecto de la sesión seleccionada tiene algún interruptor automático efectivo encendido (el maestro `enabled` solo no cuenta).

## Herramientas en el chat

- La fila de herramienta muestra el argumento cuando hay metadatos seguros y la duración cuando el motor observó el inicio y el fin. Si faltan los tiempos, no se estima la duración.
- Con el foco en el chat, Ctrl+O despliega o pliega la actividad en foco: cada llamada del turno, sobre qué actuó y cuánto tardó. Las teclas `o` y `O` conservan su función en navegación.
- Con `/edits on`, `/tools` consulta como máximo 64 registros del último turno de usuario de la conversación actual. No vuelca contenido de archivos, salida cruda ni credenciales.
- La barra muestra `EDITA` cuando el interruptor está activo, salvo en modo `PLAN`. `/status` y `/context` comparten el carril, los archivos y líneas pendientes, y el identificador del último checkpoint conservado de la conversación y el proyecto seleccionado. Si no hay ninguno o no se puede consultar, lo indican. Con `edits` apagado esas líneas no aparecen.
- Después de aplicar una edición, el diff aparece en el transcript: verde para adiciones, rojo para eliminaciones y atenuado para contexto. La vista ocupa hasta 200 filas y avisa si corta el diff. Esto no cambia la tarjeta de aprobación.
- El bloque de verificación muestra comando, directorio, código de salida cuando existe y duración observada. La salida se redacta, se acota y se muestra solo en el transcript en memoria de la consola, con aviso cuando se trunca.
