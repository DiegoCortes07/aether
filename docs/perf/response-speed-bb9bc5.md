# Velocidad de respuesta de los modelos en Aether — Comparativa ANTES (`ededc676`) vs DESPUÉS (`a2dbd699`)

Este documento resume las optimizaciones de latencia, transporte, caché KV y eficiencia de contexto implementadas en la rama `aether/acelerar-un-80-las-respuestas-de-los-bb9bc5` (`ededc676..a2dbd699`, 15 commits de código/pruebas), junto con la comparativa empírica **ANTES vs. DESPUÉS** ejecutada en Windows (perfil `debug`, máquina sin carga concurrente, árbol limpio, mismos fixtures y modelos) sobre **4 motores CLI (`claude`, `openai`/Codex, `agy`, `opencode`) + 2 APIs directas (`anthropic-api`, `openai-api`)**, totalizando **148 turnos reales en vivo** más las suites deterministas offline.

En todos los casos **el modelo de IA redacta el 100 % de las respuestas** (cero respuestas prefabricadas) y se conserva la capacidad completa de observación y seguridad de Aether.

---

## 1. Resumen ejecutivo — ANTES (`ededc676`) vs DESPUÉS (`a2dbd699`)

| Escenario / Métrica | ANTES (`ededc676`) | DESPUÉS (`a2dbd699`) | Delta | Calidad / Verificación |
|---|---:|---:|---:|---|
| **Turno 2 interactivo `console`** (media 8 modelos CLI) | 4,153 ms | **1,658 ms** | **-60.1 %** | 8/8 `resume=true`, 100 % PASS (hasta **-83.7 %** OpenCode Haiku, **-80.5 %** OpenCode DeepSeek, **-66.7 %** Claude Haiku, **-58.1 %** Codex Astra, **-55.9 %** AGY Low) |
| **Turno 2 estándar reanudado** (media 8 modelos CLI) | 2,688 ms | **1,655 ms** | **-38.4 %** | 8/8 `resume=true`, 100 % PASS (Claude Haiku **643 ms**, **-53.2 %**; AGY Low **-53.1 %**; Codex Astra **-49.4 %**) |
| **Turno 3 interactivo `console` (observación de código)** (media 8 CLI) | 4,955 ms | **2,830 ms** | **-42.9 %** | 8/8 `resume=true`, 100 % PASS (OpenCode DeepSeek **-65.2 %**, Codex Astra/Luna **-55.7 %**, AGY Low **-50.5 %**) |
| **`t3_status_obs` (estado en vivo)** (media 10 modelos) | 4,183 ms | **2,603 ms** | **-37.8 %** | 10/10 PASS; **-76 % a -84 % tokens de entrada** (AGY Med **-68.8 %**, Codex Luna **-57.1 %** / TTFT **-74.4 %**, Anthropic API TTFT **653 ms**) |
| **Agentes activos + Codex (`openai/default`, 4 turnos)** | 85,095 ms | **37,255 ms** | **-56.2 %** | 4/4 PASS; **T1 `28,868 → 6,758 ms` (-76.6 %, 20→0 tools, -96.4 % tok)**; **T2 `20,233 → 3,292 ms` (-83.7 %, 9→0 tools)**; T3 TTFT **-68.6 %** (`1,979 ms`) |
| **Agentes activos — 3 modelos Codex (12 turnos)** | 193,926 ms | **132,018 ms** | **-31.9 %** | **12/12 PASS**; tools `95 → 29` (**-69.5 %**); input tokens `1.66M → 563k` (**-66.1 %**) |
| **Agentes activos — 7 modelos (28 turnos)** | 408,491 ms | **290,540 ms** | **-28.9 %** | **28/28 PASS** — los 7 modelos mejoraron (AGY Med **-47.6 %**, Claude Haiku **-20.5 %**); tools `166 → 43` (**-74.1 %**) |
| **Payload nativo `status_brief`** | 65,855 B | **11,594 B** | **-82.4 %** | `sysB` `42,896 → 1,933 B` (**-95.5 %**), tools `33 → 13` (**-62.8 %**) |
| **Streaming TTFT y caché KV en APIs directas** | `first_delta = null` (0/8), T2 `cacheRead = 0` | **653–5,979 ms** (8/8), T2 **`26,213 / 13,931`** | **Streaming vivo + 93 %+ caché** | 8/8 PASS (`anthropic-api` + `openai-api`) |
| **Offline: `git_status` (8 ramas) / `pre_turn_setup_5k` / `api_http_loop`** | 324.8 / 34.3 / 61.8 ms | **0.87 / 14.7 / 33.4 ms** | **-99.7 % / -57.1 % / -46.0 %** | `mind_latency_baseline_suite` corregido y en verde |
| **`live_pair` (4 CLI)** | 8/8 `proof=ok` | **8/8 `proof=ok`** | Codex T1 **-29.5 %** (`tool_ms -41.3 %`), T2 **-30.0 %** | Codex, AGY y OpenCode `reused_worker=true` (Claude verificado en `run_chat` T2 `643–1,122 ms`) |
| **`source_eval` (8 modelos × 6 casos = 48 turnos)** | **47/48 `found`** | **47/48 `found`** | 0 regresiones | Codex **11/12 → 12/12** (`11/12 reused_worker=true`, **-59.6 % / -51.2 % tokens**) |

---

## 2. Causas raíz resueltas (15 commits en `ededc676..a2dbd699`)

1. **Desacoplamiento de `console_access` y ciclo de vida del worker/sesión (`warm_slot.rs`, `chat_session.rs`, `native_turn.rs`)**: en `ededc676`, cada turno interactivo con proyecto local reemplazaba `chat.session` por `NativeSession::new(None)`, rompiendo `resume`, pools cálidos y caché KV (`0 % cacheRead` en Turno 2). Se extrajeron `TurnSlot`, `ConsoleSlot` (fail-closed `None` en `Drop`/unwind), `PersistentBridge` (TTL 300 s, 32 sesiones) y `console_resumable` acotado por carpeta canónica y huella de reglas.
2. **Pools persistentes en los 4 motores CLI + prewarm sin cuota**:
   - **Codex (`c7c3658a`, `565ebbe2`, `a2dbd699`)**: nuevo pool LRU `codex app-server --stdio` con `StagedCodexHome` (carpeta `sessions/` vacía en arranque para eliminar el bloqueo de 24–30 s de `initialize` → ~152 ms; staging bajo demanda de un único archivo `rollout-*.jsonl` en `thread/resume`; `thread/unsubscribe` en hilos efímeros), atajo en RAM `live_threads`, streaming real `item/agentMessage/delta`, resolución directa de `codex.exe` (sin shim `codex.cmd`), desactivación de 19 features de arranque de Codex 0.180.0, lista blanca auditada de `ServerNotification.json` (`remoteControl/status/changed`) y refresco de catálogo con `notifications/tools/list_changed`.
   - **Claude (`47ea9ed3`, `e6b1dd8f`)**: pool persistente multi-turno `stream-json` reutilizando el proceso vivo y `PersistentBridge` por stdin en Turno 2+, `CatalogAwareHost` (`list_changed`), reclamo de workers *standby* de 0 turnos sin re-aparcar, y caché en memoria de `shared_file`.
   - **AGY (`a0c5eb2d`, `c73e05a9`)**: pool LRU de 3 slots sobre `warm_slot`, atajo de sesión activa en RAM (omite `session/load` y `session/set_model`), `session/close` asíncrono (-250 ms), `--disable-telemetry`, `tools/list_changed` y hoisting en `req.system` limitado al prefijo estable de herramientas.
   - **OpenCode (`06cb379b`, `ce7febdd`)**: `attach_host` + `PersistentBridge` (elimina el respawn por turno de `--mcp-bridge` y `LISTING_GRACE = 5 s`), `console_resumable`, sesión activa en RAM y modo `radar-brief` de solo lectura sobre el mismo worker cálido para `status_brief`.
   - **Puente MCP multi-cliente (`ed720159`)**: soporte de hasta 8 relays autenticados simultáneos en `serve_watched` (`accept_concurrent` sobre `NtCreateNamedPipeFile` preservando `PIPE_ACCESS_MASK = 0x0012_0087` en Windows y sockets Unix) con `StopSignal` para cierre limpio sin bloqueos.
3. **Streaming real y caché KV en APIs directas + TUI (`5b28d4f5`, `c73e05a9`)**: reactivación de `SayDelta` en las 8 APIs `api::Engine` (separando `promote_before_ask` para no filtrar borradores en tarjetas de confirmación), `ToolTransport::Direct` en proceso sin Named Pipe ni `SecretFile`, anclaje de `cache_control: ephemeral` en la última herramienta estable + `prompt_cache_key` determinista en OpenAI, y `TURN_POLL = 10 ms` eliminando el freno de 250 ms con `!moving` en `tui.rs`.
4. **Observación en 1 ronda, caché KV de `<world>` y guía en 2 niveles (`89c3a3fd`, `31653c7e`, `5b28d4f5`)**:
   - `grounded_rules_for(engine)` (~1.9 KB) + lista enfocada `OBSERVATION_TOOLS` (13 herramientas) en `ToolGate::Observations` sin pisar el cursor principal del chat (**65.9 KB → 11.6 KB, -82.4 %**).
   - Guía en 2 niveles en `RULES` (flota/estado responde en 1 paso desde `<world>` + `## Background Git` multiproyecto + objetivos de misión inlined sin lanzar 20 herramientas; auditoría profunda en 1 lote paralelo), esquemas compactados (-39 % en catálogo filtrado), `conversation_recall` estable por sesión, orden estático → semiestable → cola volátil sin timestamps cada segundo, Delta-World en Turno 2+, `status_brief`/`grounded_followup` ampliados sin abortar por tarjeta seleccionada/`screen_waits`/`waiting-permission`, `prefetch` acotado a 350 ms / 16 KiB y esfuerzo adaptativo seguro (`low` en turnos rutinarios/Codex por defecto sin pisar `/effort`, `deep` ni revisiones).
5. **Eliminación de tormentas de herramientas y contención bajo agentes activos (`4aaa62b3`)**: `terminal_agents` enfocado al `target`/`targets` solicitado (sin barrer los 12 terminales ni lanzar 120 `git.exe`), `tail_lines` acotado a 64 KiB y cola RPC prioritaria frente a ráfagas PTY en `terminal/host.rs`, caché TTL de 5 s + timeout de 2 s y caché 120 s para `gh pr list` en `git_tools.rs`, conexión SQLite WAL de solo lectura + índice `agent_digest_session_recent` + `agent_digest_status_batch`, `Arc<SessionIndex>` cacheado y lookup O(1) + caché negativa de 5 s en `native_transcript.rs`.

---

## 3. Detalle por escenario — Agentes activos (`openai`, `claude`, `agy`, `opencode`)

Escenario con 4 agentes activos, 4 repositorios Git, 4 terminales alojados, transcripts en disco y flujo de eventos cada 250 ms (28/28 turnos PASS):

| Modelo | ANTES Total (Máx turno) | DESPUÉS Total (Máx turno) | Delta total | Tools (ANTES → DESPUÉS) | Tokens entrada (ANTES → DESPUÉS) | Destacado |
|---|---:|---:|---:|---:|---:|---|
| `openai / default` | 85,095 ms (28,868 ms) | **37,255 ms (19,290 ms)** | **-56.2 %** | 50 → **8** | 692,533 → **147,966** (-78.6 %) | T1 **-76.6 %** (`6.8 s`), T2 **-83.7 %** (`3.3 s`), T3 TTFT **-68.6 %** (`1.98 s`) |
| `openai / gpt-6.3-astra` | 52,926 ms (20,915 ms) | **44,614 ms (24,312 ms)** | **-15.7 %** | 16 → **9** | 409,072 → **172,316** (-57.9 %) | T2 **-74.7 %** (`20.9 → 5.3 s`, 8→0 tools) |
| `openai / gpt-6-luna` | 55,905 ms (22,628 ms) | **50,149 ms (18,319 ms)** | **-10.3 %** | 29 → **12** | 557,203 → **242,758** (-56.4 %) | T1 TTFT **-87.6 %** (`22.6 → 2.8 s`), T3 TTFT **-86.5 %** (`1.0 s`) |
| `claude / claude-sonnet-5-5` | 25,742 ms (7,689 ms) | **21,733 ms (6,509 ms)** | **-15.6 %** | 4 → **2** | 272,235 → **164,208** (-39.7 %) | T1 **-35.1 %**, T2 **-32.3 %** |
| `claude / claude-haiku-5-5` | 37,672 ms (13,845 ms) | **29,953 ms (11,198 ms)** | **-20.5 %** | 7 → **7** | 326,649 → **250,314** (-23.4 %) | T1 **-51.7 %**, T2 **-53.0 %** |
| `agy / gemini-4-hydrogen-medium` | 73,719 ms (26,871 ms) | **38,632 ms (11,635 ms)** | **-47.6 %** | 28 → **2** | — | T1 **-64.2 %**, T2 **-66.4 %**, máx turno **-56.7 %** |
| `opencode / deepseek-v4.1-flash` | 77,432 ms (23,904 ms) | **68,204 ms (30,560 ms)** | **-11.9 %** | 32 → **3** | 345,779 → **110,447** (-68.1 %) | T2 **-58.5 %**, T3 **-40.0 %** |

---

## 4. Comprobaciones ejecutadas y pendientes

- **Ejecutadas en local (autorizadas explícitamente por el usuario en Windows)**:
  - `cargo check --bin aether-tui --offline`: exit 0 en todas las olas.
  - Pruebas unitarias dirigidas por ola (0 fallos): Ola 1 (**1,419/1,419** + `mind_latency_bench` 2/2), Ola 2 (**3,061/3,061** incl. 2,389 tests TUI), Ola 3 (**578/578**), Ola 3b (**500/500** incl. `observer::`, `mcp_bridge::`, `warm_slot::`, `assistant_codex*`).
  - Auditoría de seguridad de aislamiento (`StagedCodexHome`, `StagedGeminiDir`, `TurnSlot`/`ConsoleSlot` fail-closed, `NtCreateNamedPipeFile` preservando `PIPE_ACCESS_MASK = 0x0012_0087`, `radar-brief` MCP-only, `prewarm` sin cuota): PASS.
  - Medición real ANTES (`ededc676`) vs DESPUÉS (`a2dbd699`): offline + `live_pair` (8/8) + `source_eval` (47/48, 0 errores) + E2E 64/64 PASS + Agentes activos 28/28 PASS.
  - `git diff --check ededc676..HEAD`: limpio.
- **Pendientes (validación externa / máquina de compilación)**:
  - Barrido completo de la suite `--lib` (~9,300+ tests) y compilación de binarios *release* en Windows/macOS/Linux según `AGENTS.md` / `docs/development.md`.
- **Oportunidades futuras detectadas en los logs**:
  - `aa_t4_console_with_fleet` aún emplea `2.75–3.72 s` de `pre_turn_ms` en 7–8 consultas locales síncronas de prefetch sobre repositorios de la flota; paralelizar/cachear esas lecturas locales recortaría otros 2.5–3 s adicionales.
  - En `aa_t3_followup_blockers`, Codex ya redujo el TTFT a `1.0–2.0 s` (`-68 %` a `-86 %`), pero en ocasiones sigue ejecutando 8–9 llamadas MCP de verificación adicionales antes de cerrar el resumen.
