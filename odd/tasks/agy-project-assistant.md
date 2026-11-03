# AGY project assistant
Objective: on-demand project assistant in Agent Radar that summarises a chosen project and its recent activity through the installed AGY CLI (tool-less, restricted), with optional explicit OpenCode fallback.
Branch: `feat/provider-metrics-agent-tree` (dirty tree with unrelated user work; see L2). Delivery: no commits, no push. Checks: `cargo test --lib` (offline), Node public-interface UI tests (`node --test ui/*.test.cjs`), one bounded real AGY run on authorized context, rebuilt exe + reopen.

## Specs
S1. "Usar el CLI oficial de AGY instalado, con la sesión existente del usuario. La automatización será transparente: sin extraer credenciales, suplantar clientes, rotar cuentas ni eludir restricciones."
S2. "No modificar los proyectos observados ni dar al asistente capacidades de programación."
S3. "Una instrucción como “no uses herramientas” no constituye una restricción técnica. Verificarla con datos sintéticos antes de transmitir contexto real." / "Si el CLI no permite imponer las restricciones necesarias, informar del límite y detener esa integración, sin sustituirla silenciosamente por ejecución irrestricta."
S4. "Seleccionar explícitamente el proyecto; no mezclar repositorios." / "No enviar automáticamente todos los archivos ni conversaciones completas." / "Excluir credenciales, archivos sensibles y datos innecesarios." / "Mostrar una vista previa del contexto compartido." / "Mantener separado el permiso de compartir con AGY de la captura local de texto." / "Conservar identificadores de eventos para respaldar las respuestas."
S5. "Radar almacena hasta 5.000 eventos en memoria: no tratar esa información como historial completo."
S6. "Ejecutable oficial, argumentos separados y sin interpolar prompts en comandos de shell." / "Una ejecución simultánea, cancelación y límites configurables de entrada, salida y duración." / "Respetar restricciones del proveedor; sin reintentos indefinidos." / "Éxito únicamente con respuesta final válida y no vacía: exit 0 no basta." / "Diferenciar catálogo inicial de herramientas de ejecuciones reales." / "No registrar prompts completos ni diagnósticos sensibles."
S7. "Añadir soporte compatible para entrada limitada sin bloquear tuberías, dejar procesos huérfanos ni cambiar el comportamiento de sus consumidores actuales." (opencode_process.rs)
S8. UI: "Selector de proyecto. Resumir proyecto. ¿Qué está pasando? Pregunta libre y botón Cancelar. Estado de generación, modelo utilizado y fecha del contexto."
S9. "Las respuestas deben distinguir: Hechos observados. Interpretaciones del modelo. Información no disponible." / "Cada resumen debe poder señalar los eventos o documentos que lo respaldan. Validar las referencias recibidas" / "Renderizar el resultado como contenido no confiable, reutilizando las protecciones existentes."
S10. "Caché por proyecto, contexto y modelo." / "Consultas bajo demanda en la primera versión" / "Invalidar o marcar respuestas antiguas al cambiar de proyecto, limpiar eventos o cancelar." / "Descartar respuestas tardías que pertenezcan a otra selección." / "Excluir las propias sesiones de inferencia de Radar para evitar autorresúmenes y ciclos."
S11. OpenCode backup (after AGY works): "Activación explícita y proveedor/modelo configurados." / "Agente resumidor con herramientas denegadas." / "Usar la sintaxis de permisos de OpenCode V2, no ejemplos V1." / "Mostrar cuándo se utilizó el respaldo y por qué." / "No cambiar silenciosamente a un servicio de pago."
S12. Tests: "Separación de proyectos y filtrado de información sensible. Restricciones de herramientas. Respuesta final ausente, inválida o con error aunque el proceso termine correctamente. Cancelación, timeout, salida excesiva y limpieza de descendientes. Caché, respuestas tardías y exclusión de consultas propias. Preservación del funcionamiento actual de Radar." Then a bounded real run with expressly authorised context.
S13. "recompilar la versión que utiliza el acceso directo, respaldar el ejecutable anterior y comprobar su reapertura. No basta con modificar ui/app.js."
S14. "Preservar todos los cambios actuales y no dar por resueltas las limitaciones anteriores del anidado en vivo."

## Tasks
T1 | S3 | inline | done | Feasibility with synthetic data: custom agent `.agents/agents/radar-summarizer.md` (`tools: []`, `excludeDefaultComponents`) gives zero tool steps; init.tools is a catalog only; Engram #111
T2 | S6,S7 | inline | done (uncommitted) | `run_with_input` + `Output{success}`; `run` now = `execute(None)`; RED = missing fn (compile), GREEN 9/9 process tests incl. old ones unchanged
T3 | S3-S6,S10 | inline | done (uncommitted) | assistant.rs + assistant_agy.rs + commands in lib.rs; 35 unit tests; live synthetic run with injection: valid answer, no tool step, no pwned file (ignored test `live_agy_assistant_*`)
T4 | S8-S10 | delegated writer (parallel disjoint surface: ui/*) | done (uncommitted) | writer: 24 RED->GREEN tests, full UI 69->93; parent added fallback checkbox + excerpt label (+1 test) -> 94; Edge-less browser check via Playwright with Tauri mock: renders, literal text, payload ok
T5 | S10 | inline | done (uncommitted) | marker `[agent-radar-assistant-inference]` dropped in agy_session.rs and opencode_session.rs (RED observed for both) and in context builder
T6 | S11 | inline | done, live behaviour unverified | assistant_opencode.rs: explicit env opt-in + per-request tick, v2 config shape verified via `opencode debug config`; live tool-denial NOT verified (free model quota exhausted, paid not authorised)
T7 | S12 | inline | partial | synthetic tests + independent verifier done (run differential PASS, 1 blocker: redaction, fixed); real-context run awaits user's explicit choice of context
T8 | S13 | inline | done | backup .tmp/radar-desktop-update/agent-radar.before-assistant.20261102-161653.exe (SHA256 B33541A5...); offline release build 42.8s; shortcut reopened PID 2732 responding, collector /health ok | docs, rebuild, backup, reopen

## Command contract (backend <-> UI)
- `assistant_status() -> {available, model, agentReady, reason?, fallback:{enabled,provider?,model?}}`
- `assistant_projects() -> [{project, events, lastTs}]` — only projects present in the in-memory store; events without `project` are not offered.
- `assistant_documents(project) -> [{name, bytes, sensitive:false}]` — fixed allowlist at the project root (README.md, package.json, Cargo.toml, pyproject.toml, go.mod).
- `assistant_preview(req) -> {contextHash, contextTs, bytes, text, eventCount, truncated, refs:[{ref, kind:"event"|"doc", label}]}`
- `assistant_ask(req) -> {requestId, contextHash, contextTs, model, provider, fallbackReason?, cached, observed:[{text, refs}], interpretation:[{text, refs}], unavailable:[string], droppedRefs}`; errors reject with `{code, message}`; `code` in busy|cancelled|timeout|consent|unsupported|no_context|invalid_response|tool_use|provider|oversize.
- `assistant_cancel()`; `clear_events` also clears the assistant cache.
- `req = {project, docs:[name], description, includeText, share, kind:"summary"|"activity"|"question", question?}`; `share:true` is mandatory (consent), independent of local text capture.

## Log
L1. User original request: pasted plan "Plan: asistente de proyecto en Agent Radar mediante AGY" (sections 1-8 plus starting points); quoted in S1-S14. Source plan derives from earlier S12 of odd/tasks/radar-motion-gentle-lineage.md.
L2. Working tree already holds unrelated user changes in 14 files (+3 untracked); per "Preservar todos los cambios actuales" no commits are made so those changes are not folded into feature commits.
L3. Assumption: event `project` is the cwd path (Claude, Pi). AGY/OpenCode events carry no project, so they cannot be attributed to a chosen project and are excluded from project contexts (documented limitation, not guessed).
L4. Assumption: no user-visible model picker in v1; default `gemini-3.8-flash-low`, override with `AGENT_RADAR_ASSISTANT_MODEL` (validated). `--json-schema` is not used because it conflicts with a tool-less agent (T1); JSON is requested in the prompt and validated strictly.
L5. Native `gentle-ai review assess` is unassessable (untracked declaration; tree also holds the user's unrelated edits), same as radar-motion L9/L26. Risk line: item 3 (shared `opencode_process::run` consumed by agy_usage/opencode_usage/opencode_watcher). Escalated to one independent verifier over the feature (spec + whole-feature, baseline HEAD for opencode_process.rs/lib.rs). No native START/approval.
L6. Pre-existing facts kept: AGY transcripts of Radar's own runs appear in the user's AGY history (documented); OpenCode MCP servers from the user's global config still start (documented).
L7. Verifier blocker (redaction leaks: `Authorization: token x`, URL userinfo, JSON values, `key = v`, `--password x`, `-u u:p`, `?access_token=`, AWS secret): RED tests added then rewrite of `redact` (token pass with lookahead); GREEN 43 assistant tests. Advisories fixed: ask bound to previewed hash (`expectedHash`, code `stale`), UNC paths not probed. Left as advisories: OpenCode does not confirm agent load; question edits during a run do not invalidate it; hardlinked README. Recheck limited to the blocker done by the author via the verifier's own repro strings (regression tests), not by a second verifier.
L8. Rust 170 pass (+2 ignored live), Node 95 pass. Desktop rebuilt and reopened; in-window assistant UI not clicked through in the real Tauri window (checked in a browser with a Tauri mock).
