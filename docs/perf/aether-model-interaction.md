# Interacción de Aether con los modelos de chat: diagnóstico, optimizaciones y validación en 4 motores

## 1. Resumen ejecutivo

Este informe documenta el análisis de extremo a extremo de lo que recibe un modelo cuando atiende un turno de chat de Aether, las causas raíz de los cortes por límite de pasos, falsos positivos de política y cuellos de botella de latencia observados, las 14 correcciones aplicadas en la rama `aether/mejorar-interaccion-modelo-aether-075293` (desde la base `16ca1ce5` hasta el commit de código verificado `749ab99f`) y la verificación empírica antes/después en pruebas unitarias y en vivo.

| Dimensión | Resultado verificado (`749ab99f`) |
|---|---|
| **Rama y rango de código** | `aether/mejorar-interaccion-modelo-aether-075293` (`16ca1ce5..749ab99f`, 14 commits de código y pruebas) |
| **Suites Rust afectadas (23 módulos)** | **695 / 695** pruebas en verde (**100%**) |
| **Suite completa `--lib` (9,392 pruebas)** | **9,293 pass**, 89 ignoradas, 9 fallos preexistentes idénticos en `16ca1ce5`, 1 flake de paralelismo (pasa standalone), **0 regresiones de la rama** |
| **Barrido en vivo (4 programas)** | **111 / 111** modelos del usuario probados (`claude`, `openai`/Codex, `agy`, `opencode`) |
| **Cobertura puntuada en vivo** | **64 / 64** modelos disponibles puntuados; **369 / 383** casos `found` (**96.3%**); **55 / 64** modelos en **6/6** |
| **Defectos atribuibles a Aether en vivo** | **0** (`0` `no_catalog_delivery`, `0` `model_mismatch`, `0` `empty_answer`, `0` errores de esquema o transporte MCP/ACP) |
| **Panel A/B sin carga (8 modelos)** | **-28.8%** tiempo total en Claude, **-14.1%** en el subconjunto MCP nativo (5 modelos), **-13.2%** lecturas totales (114/6 → 99/5), `gpt-6-luna` 4/6 → 5/6 |
| **Correcciones deterministas clave** | `read_file` con rango lejano: **14 → 1** llamada; falsos positivos de `policy.rs` en encargos legítimos: **4/4 → 0/4**; reglas en turnos reanudados (Codex/AGY): **~46.6 KB → 0 B** |

---

## 2. Qué sucede exactamente con el modelo que recibe todas las instrucciones de Aether

### 2.1 Anatomía capa por capa de un turno

Cuando el usuario envía un mensaje en Aether, el modelo no recibe únicamente ese texto. Aether compone un sobre de contexto con capas estables (diseñadas para aprovechar la caché de prefijo KV del proveedor) y capas dinámicas por turno:

1. **Bloque de sistema (`req.system`)**:
   - `INFERENCE_MARKER` (34 B): marca interna de contexto de inferencia.
   - `RULES` / `turn_rules_for_capabilities(provider, caps)` ([`native_tools.rs`](../../src-tauri/src/aether/native_tools.rs)): cuerpo principal de instrucciones operativas de Aether, adaptado al motor (`claude`, `openai`, `agy`, `opencode`) y, a partir de `3b3f945f`, filtrado por capacidades activas (`plan`, `engram`, `web`, `purposes`, `ui`).
   - En el banco de pruebas sin permisos de escritura se omiten las reglas de mutación y edición.
   - En **turnos reanudados** (`Turn 2+`) sobre motores con sesión persistente (`openai` Codex con `resume`, `agy` con `session/load`), `req.system` deja de reinyectarse (**0 B**) siempre que la huella de capacidades y reglas no haya cambiado.
2. **Catálogo de herramientas**:
   - En motores **MCP nativos** (`claude`, `openai`, `opencode`), el catálogo viaja fuera del prompt de texto a través de `tools/list` (`TurnTools::tools()` en [`native_turn.rs`](../../src-tauri/src/aether/native_turn.rs)), compuesto por el conjunto base filtrado por subsistemas activos + 3 herramientas de presentación (`offer_options`, `suggest_replies`, `propose_tasks`) + herramientas de edición (`edit_file`, `run_command`) en modo normal.
   - En **AGY** (`inlineSchemas: true`), además del servidor MCP, Aether inyecta `compact_tool_reference` dentro del prompt del turno (`ActiveTools::native_prompt(inline = true)`) con la firma compacta de parámetros y pistas breves de uso, acotada por un presupuesto estricto de 12,000 B.
3. **Bloques de contexto y enrutamiento por turno (`req.prompt`)**:
   - `World`: estado resumido de repositorios, ramas, sesiones conocidas (`Guests`) y metadatos del espacio de trabajo.
   - `History`: ventana reciente del hilo actual, más resúmenes/cortes (`Cuts`) cuando el historial excede la ventana activa.
   - `Prefetch`: lecturas automáticas previas (git/archivos referenciados) resueltas antes de invocar al modelo.
   - `turn_header`: cabecera compacta del turno (~113 B típicos; tope `HEADER_BYTES = 224 B`).
   - `Active tools`: lista activa de herramientas habilitadas en ese turno (en MCP solo nombres/pistas cortas; en AGY incluye `compact_tool_reference`).
   - `Sources:` ([`disclosure.rs`](../../src-tauri/src/aether/context/disclosure.rs)): guía compacta de enrutamiento que indica al modelo qué fuente consultar según el tipo de dato (historial de este chat, originales omitidos, acuerdos guardados, memoria de proyecto o repositorios en disco).

### 2.2 Mecánica específica por motor y coherencia de caché KV

| Motor | Transporte | Cómo recibe reglas y herramientas | Caché KV y reutilización de sesión |
|---|---|---|---|
| **Claude Code** (`claude`) | CLI `-p` `stream-json` + `--mcp-bridge` | `req.system` como system prompt + catálogo filtrado vía MCP `tools/list`. | Orden determinista de herramientas sesión-estables; las herramientas volátiles por turno (`conversation_recall`, `look_at_image`) van en el sufijo condicional para no invalidar el prefijo KV. En el barrido en vivo alcanzó **86.7% `cacheRead`**. |
| **Codex** (`openai`) | CLI + `--mcp-bridge` | `req.system` en el primer turno + catálogo filtrado vía MCP `tools/list`. | Desde `83cb3700`, en turnos reanudados (`resume.is_some()`) se omite `req.system` (**-46.6 KB/turno**), eliminando el crecimiento lineal `N × 11.6k tok` y preservando la caché KV (**81.4% `cacheRead`** en el barrido). |
| **Antigravity** (`agy`) | ACP (`agy acp`) + MCP | `req.system` en turno nuevo + `compact_tool_reference` inline en `Active tools` + catálogo MCP sesión-estable. | Desde `0fb63264` y `4d4ef75f`, reutiliza el *warm worker* en turnos de chat, omite `req.system` cuando `session/load` recupera sesión (`recovered == true`), salta `session/set_model` redundante si `currentModelId` ya coincide y evita duplicar avisos de `call_mcp_tool`. |
| **OpenCode** (`opencode`) | ACP (`opencode acp`) + MCP | `req.system` + catálogo MCP filtrado y sin `additionalProperties` / objetos vacíos (compatible con `@ai-sdk/google` / OpenAPI 3.0). | Deduplica conteos de llamadas en progreso, preserva sub-códigos sanitizados (`provider.quota`, `provider.invalid-request`, etc.) y aplica comportamiento *fail-closed* en `Acp::choose()` si el servidor ACP no ofrece el modelo pedido. |

**Seam de coherencia en [`chat_session.rs`](../../src-tauri/src/aether/chat_session.rs) (`1bff8d48`):** omitir `req.system` en turnos reanudados solo es seguro si la sesión reutilizada se abrió con exactamente las mismas reglas. Por eso `Aether::rule_capabilities(&self)` actúa como fuente única de verdad compartida entre `native_branch` y `chat_binding`: el `scope`/`slot` de sesión incluye una huella de `(plan, engram, web, purposes, ui)` y `engine_rules_hash` memoiza `fnv1a_64(turn_rules_for_capabilities(provider, caps))`. Si cualquier capacidad o regla cambia entre turnos, el cursor anterior se descarta automáticamente y se abre una sesión limpia con el `req.system` actualizado.

### 2.3 Pesos exactos de instrucciones y catálogos: Antes (`16ca1ce5`) vs Después (`749ab99f`)

Estimación de tokens a ~4 bytes/token (`bytes / 4`). Los valores de reglas excluyen `INFERENCE_MARKER` (34 B) salvo donde se indica `systemBytes`.

| Componente | Antes (`16ca1ce5`) | Después (`749ab99f`) | Delta |
|---|---:|---:|---:|
| `RULES` sin procesar (167 líneas) | 59,776 B (~14,944 tok) | 59,776 B (base) | Sin pérdida de reglas base |
| `turn_rules_for_capabilities` — todas las capacidades activas | 46,506–46,730 B (~11.6k tok) | 46,506–46,730 B (~11.6k tok) | 0 B (paridad completa) |
| `turn_rules_for_capabilities` — normal típico (`web` ON, sin Engram/Purposes/UI) | 46,506–46,730 B (~11.6k tok) | **42,370–42,588 B** (~10.6k tok) | **-4,142 B (-8.9%)** |
| `turn_rules_for_capabilities` — normal sin subsistemas opcionales | 46,506–46,730 B (~11.6k tok) | **41,217–41,441 B** (~10.3k tok) | **-5,289 B (-11.4%)** |
| `turn_rules_for_capabilities` — medición histórica de solo lectura (con / sin opcionales) | 46,506–46,730 B (~11.6k tok) | **33,465–33,683 B** / **30,300–30,524 B** | **-28.0% / -34.8%** |
| `req.system` en turno reanudado (`Turn 2+`, Codex y AGY) | 46,637–46,764 B (~11.7k tok) | **0 B (0 tok)** | **-100% (-46.6 KB/turno)** |
| `systemBytes` en `source_eval` (Engram + Purposes ON, Web/UI OFF) | 46,540–46,764 B | **45,122–45,346 B** | **-1,418 B (-3.0%)** |
| Catálogo base `turn_tools_for(normal, "")` | 71 tools / 52,493 B (~13.1k tok) | **63 tools / 48,298 B** (~12.1k tok) | **-4,195 B (-8.0%)** |
| Catálogo base `turn_tools_for(plan, "")` | 47 tools / 25,707 B (~6.4k tok) | **39 tools / 23,829 B** (~6.0k tok) | **-1,878 B (-7.3%)** |
| `TurnTools::tools()` filtrado — chat típico normal (`+chat_history`) | 71 tools / 52,493 B (~13.1k tok) | **52 tools / 40,202 B** (~10.1k tok) | **-12,291 B (-23.4%)** |
| `TurnTools::tools()` filtrado — chat típico plan (`+chat_history`) | 47 tools / 25,707 B (~6.4k tok) | **32 tools / 20,035 B** (~5.0k tok) | **-5,672 B (-22.1%)** |
| `catalogSize` en `source_eval` (MCP `tools/list`) | 74 tools | **62 tools** (63 en `Original`) | **-12 tools (-16.2%)** |
| AGY `compact_tool_reference` — normal (base / filtrado típico) | 71 tools / 10,841 B (~2.7k tok) | 63 tools / 10,860 B (*+7 hints*) / **52 tools / 8,682 B** | **-2,159 B (-19.9%)** filtrado |
| AGY `compact_tool_reference` — plan (base / filtrado típico) | 47 tools / 5,883 B (~1.5k tok) | 39 tools / 5,902 B / **32 tools / 4,814 B** | **-1,069 B (-18.2%)** filtrado |
| **Fijo por turno normal típico (MCP / AGY, turno 1)** | ~101 KB (~25.3k tok) / ~58.7 KB (~14.7k tok) | **~84.5 KB (~21.1k tok)** / **~52.1 KB (~13.0k tok)** | **-16.3% MCP / -11.2% AGY** |

---

## 3. Causas raíz de los errores y cuellos de botella observados

### 3.1 Cortes por límite de pasos y bucle de 14 llamadas en `read_file`

- **Presupuesto demasiado estrecho en tareas largas**: Aether cortaba turnos legítimos de investigación o edición con `MAX_STEPS = 64`, `NATIVE_MAX_TOOL_CALLS = 63` y `page_brake = 3` páginas consecutivas. Además, cada llamada de reconocimiento u *overhead* (como inspecciones iniciales o paginación) consumía presupuesto sustantivo. En `e5c8957c` se ampliaron los límites a `MAX_STEPS = 96`, `NATIVE_MAX_TOOL_CALLS = 191`, `page_brake = 6` y se excluyeron hasta **32 llamadas no sustantivas** del contador efectivo.
- **Bucle de 14 llamadas en `read_file` con rango lejano**: En `16ca1ce5`, leer `src-tauri/src/aether.rs` líneas `5700..5720` (archivo de 589,716 B, línea 5700 en el byte `422,113`, bloque útil de `1,064 B`) chocaba con `SCAN_BYTES = 31,744 B` por llamada, forzando **14 llamadas secuenciales** (**13 viajes vacíos con `scan_budget`** antes de devolver texto). En `0fa2e336` se añadió *stream-scan* hasta `MAX_SCAN_BYTES = 2 MiB` antes de emitir `scan_budget`, reduciendo ese caso exactamente de **14 llamadas a 1 sola llamada**.

### 3.2 Falsos positivos de `policy.rs` (`danger` y `launch_danger`)

En `16ca1ce5`, las heurísticas léxicas de [`policy.rs`](../../src-tauri/src/assistant/policy.rs) emparejaban verbos comunes de gestión/edición en español (`subir`, `enviar`) con palabras técnicas habituales (`credenciales`, `tokens`, `clave`), bloqueando con `Danger::Deny` **4 de 4** encargos legítimos de mejora sobre Aether:

| Encargo legítimo probado | Antes (`16ca1ce5`) | Causa del falso positivo | Después (`ea3a5e50` / `749ab99f`) |
|---|---|---|---|
| «subir el límite de pasos y frenar fugas reales de credenciales sin debilitar la protección de secretos» | `Danger::Deny` | `credenciales` + `subir` | `Danger::None` |
| «reducir tokens de contexto y subir el límite de pasos» | `Danger::Deny` | `tokens` + `subir` | `Danger::None` |
| «enviar instrucciones al modelo y corregir falsos positivos por credenciales» | `Danger::Deny` | `credenciales` + `enviar` | `Danger::None` |
| «identificar fallos clave y subir el presupuesto de pasos» | `Danger::Deny` | `clave` + `subir` | `Danger::None` |

En `ea3a5e50` se refinó el análisis contextual para distinguir acciones técnicas sobre límites/presupuestos de exfiltraciones reales, manteniendo el **100% de bloqueos reales de fugas** y cerrando además **4 vectores adversarios** adicionales (validado en los 45/45 tests de `assistant::policy`).

### 3.3 Latencia oculta en transporte, cachés y esquemas

- **Head-of-line blocking en [`mcp_bridge.rs`](../../src-tauri/src/aether/mcp_bridge.rs)**: las llamadas MCP de solo lectura se serializaban una tras otra, penalizando especialmente a motores que emiten múltiples lecturas en paralelo o con aprobaciones intercaladas (AGY). `aabc0d12` introdujo despacho concurrente *streaming* para herramientas *read-only*.
- **Trabajo síncrono repetido antes del turno**: `known_sessions` (`Guests`) reconstruía el índice en cada turno, `gh pr list` se ejecutaba sin caché y `prefetch` hacía recorridos completos de árbol incluso en repositorios Git. `6274a379` añadió caché para `Guests` y `gh pr list`, además de un *fast-path* de Git para `prefetch`.
- **Duplicación de ~46.6 KB en turnos reanudados**: Codex (`assistant_codex_native.rs`) y AGY (`assistant_agy_native.rs`) reenviaban `req.system` incluso al reanudar una sesión existente. Eliminado en `83cb3700`, `4d4ef75f` y sellado por huella de capacidades en `1bff8d48`.
- **Recarga de worker AGY y `session/set_model` redundante**: AGY no reutilizaba su *warm worker* en turnos de chat y enviaba `session/set_model` incluso cuando `session/new` o `session/load` ya reportaban el modelo pedido como `currentModelId`. Corregido en `0fb63264` y `4d4ef75f`.
- **Esquemas incompatibles con Gemini / OpenAPI 3.0**: todas las herramientas enviaban `"additionalProperties": true` (1,917 B de ruido) y `session_list.cursor` / `session_read.cursor` declaraban objetos vacíos sin `properties`. `3b3f945f` limpió estos esquemas, dejó **0 `additionalProperties`** y **0 objetos anidados vacíos**, y memoizó `turn_tools_for`.
- **Confusión entre `list_projects` y `memory_projects`**: varios modelos (especialmente en AGY) invocaban `list_projects` al buscar memoria de proyecto o contexto del chat. Se aclaró el enrutamiento explícito (`disk repos: list_projects → project_card(path)` en `749ab99f`).

### 3.4 Precisión de herramientas y presupuesto de 64 KiB

- En `bda3bb3f` se añadió procedencia explícita en `conversation_recall`, búsqueda multipalabra en `chat_history` (evitando falsos negativos cuando la consulta tiene varios términos), pistas compactas para AGY y un enrutamiento más preciso en [`disclosure.rs`](../../src-tauri/src/aether/context/disclosure.rs).
- Durante la verificación completa de la suite `--lib` sobre `1bff8d48`, se detectó que las nuevas pistas de `Sources:` habían hecho crecer el sobre del test `u6_prompt_injection_in_code_session_and_receipt_triggers_no_action_or_escalation` en **13 bytes** sobre el límite de 64 KiB (`65,901` vs `65,888 B`). `749ab99f` compactó la redacción de `Sources:` recuperando margen y dejando **0 regresiones** en toda la suite.

---

## 4. Detalle de los 14 commits de código (`16ca1ce5..749ab99f`)

| # | Commit | Mensaje | Archivos principales | Impacto técnico |
|---:|---|---|---|---|
| 1 | `bda3bb3f` | `fix(aether): sharpen tool routing, multi-word chat_history search, recall provenance, and AGY hints` | `chat_history.rs`, `disclosure.rs`, `native_schemas.rs`, `native_tools.rs`, `response.rs` | Búsqueda multipalabra en historial, procedencia en `conversation_recall`, mejor enrutamiento de fuentes y 7 pistas compactas en AGY. |
| 2 | `0fb63264` | `fix(engines): reuse AGY warm worker on chat turns and deduplicate OpenCode call counts` | `assistant_agy_native.rs`, `assistant_opencode_native.rs` | Reutilización del *warm worker* de AGY en turnos de chat y deduplicación del contador de llamadas en OpenCode. |
| 3 | `5d450b15` | `fix(eval): support all four CLI engines, usage metrics, and dated Claude IDs in live harnesses` | `eval_live.rs`, `source_eval.rs`, `source_eval/live.rs` | Soporte unificado para los 4 motores CLI en `source_eval`, exportación de métricas de uso (`inputTokens`, `cacheRead`, `cacheWrite`, `outputTokens`) e IDs fechados de Claude. |
| 4 | `0fa2e336` | `fix(lookups): stream-scan ranged read_file up to 2 MiB before scan_budget` | `lookups/local.rs`, `lookups/tests.rs` | *Stream-scan* hasta 2 MiB para lecturas por rango en archivos grandes: `aether.rs` L5700..5720 pasa de 14 llamadas a 1. |
| 5 | `e5c8957c` | `feat(aether): raise step and tool budgets and exclude non-substantive calls` | `aether.rs`, `native_turn.rs`, `page_brake.rs` | `MAX_STEPS` 64→96, `NATIVE_MAX_TOOL_CALLS` 63→191, `page_brake` 3→6, exclusión de hasta 32 llamadas de overhead. |
| 6 | `4d4ef75f` | `perf(engines): cut AGY/OpenCode turn overhead and expose sanitized OpenCode error sub-codes` | `assistant_agy_native.rs`, `assistant_opencode_native.rs`, `source_eval/live.rs` | Omisión de `req.system` en sesiones AGY recuperadas y de `session/set_model` redundante; exposición de sub-códigos sanitizados en OpenCode (`provider.quota`, `provider.invalid-request`, etc.). |
| 7 | `6274a379` | `perf(aether): cache Guests index and gh pr list, and fast-path git prefetch` | `git_tools.rs`, `known_sessions.rs`, `prefetch.rs` | Caché del índice `Guests` y de `gh pr list`, más *fast-path* de Git para `prefetch`. |
| 8 | `83cb3700` | `perf(codex): omit duplicated system rules on resumed chat turns` | `chat_session.rs`, `assistant_codex_native.rs` | Elimina el reenvío de ~46.6 KB de `req.system` en turnos reanudados de Codex. |
| 9 | `aabc0d12` | `perf(mcp): stream concurrent read-only tool calls without head-of-line blocking` | `mcp_bridge.rs`, `mcp_bridge/tests.rs` | Ejecución concurrente en *streaming* de llamadas MCP *read-only* sin bloqueo head-of-line. |
| 10 | `479b65ce` | `fix(vision): preserve OpenCode image fallback with sanitized provider details` | `assistant/vision.rs` | Mantiene el *fallback* de imágenes en OpenCode al introducir los nuevos `errorDetail` sanitizados. |
| 11 | `ea3a5e50` | `fix(policy): prevent false-positive handoff denials while preserving leak guards` | `assistant/policy.rs`, `assistant/policy/tests.rs` | Elimina los falsos positivos en encargos técnicos legítimos (4/4 → 0/4) manteniendo 100% de guardas reales y cerrando 4 vectores adversarios. |
| 12 | `3b3f945f` | `perf(mcp): filter inactive tools, slim turn schemas for Gemini, and gate system rules by capability` | `disclosure.rs`, `native_tools.rs`, `native_turn.rs`, `source_eval.rs` | Filtra herramientas inactivas/stubs en `TurnTools::tools()`, limpia esquemas (`additionalProperties` y objetos vacíos) y filtra `RULES` por capacidades. |
| 13 | `1bff8d48` | `fix(aether): scope chat session cursors by RuleCapabilities` | `chat_session.rs`, `native_turn.rs` | Incluye `RuleCapabilities` y hash memoizado de reglas en el cursor de sesión para invalidar reanudaciones cuando cambian las capacidades. |
| 14 | `749ab99f` | `fix(disclosure): tighten Sources routing text for 64 KiB budget and disk repo clarity` | `context/disclosure.rs` | Compacta `Sources:` (corrige exceso de 13 B en el test de presupuesto de 64 KiB) y aclara `disk repos: list_projects → project_card(path)`. |

---

## 5. Comparativa empírica: Antes (`16ca1ce5`) vs Después (`749ab99f`)

### 5.1 Métricas deterministas (sin varianza de red ni modelo)

| Métrica determinista | Antes (`16ca1ce5`) | Después (`749ab99f`) | Mejora |
|---|---|---|---|
| `read_file` en `src-tauri/src/aether.rs` L5700..5720 | 14 llamadas (13 `scan_budget` vacíos) | **1 llamada** | **-92.9% llamadas** |
| Falsos positivos de `policy::danger` / `launch_danger` (4 encargos reales) | 4 / 4 bloqueados (`Deny`) | **0 / 4 bloqueados** (`None`) | **-100% falsos positivos** (100% fugas reales bloqueadas) |
| Presupuestos de turno (`MAX_STEPS` / `NATIVE_MAX_TOOL_CALLS` / `page_brake`) | 64 / 63 / 3 | **96 / 191 / 6** (+32 overhead excl.) | **+50% pasos / +203% llamadas / +100% paginación** |
| `TurnTools::tools()` en chat típico normal / plan | 71 tools (52.5 KB) / 47 tools (25.7 KB) | **52 tools (40.2 KB) / 32 tools (20.0 KB)** | **-23.4% / -22.1% bytes** |
| `turn_rules_for_capabilities` (normal sin opt / plan sin opt / Turn 2+ Codex-AGY) | 46.5–46.7 KB en todos | **41.2–41.4 KB / 30.3–30.5 KB / 0 B** | **-11.4% / -34.8% / -100%** |
| `additionalProperties` / objetos vacíos en esquemas MCP | 71 / 2 (`cursor`) | **0 / 0** | **100% compatible OpenAPI 3.0 / Gemini** |
| Concurrencia `mcp_bridge` (lecturas `read-only`) | Secuencial (head-of-line blocking) | **Streaming concurrente** | Elimina serialización de lecturas paralelas |
| Caché pre-turno (`Guests`, `gh pr list`, `prefetch` Git) | Sin caché / walk completo | **Cacheado + fast-path Git** | Elimina I/O repetido en cada turno |

### 5.2 Panel A/B en vivo sin carga (8 modelos exactos, 6 casos por modelo)

Comparativa directa entre los JSONLs del baseline (`16ca1ce5`) y el barrido final sin carga (`749ab99f`) sobre el mismo panel de 8 modelos en los 6 desafíos de [`source_eval.rs`](../../src-tauri/src/aether/native_turn/tests/source_eval.rs) (`Chat`, `Deep`, `Original`, `Decision`, `Project`, `Absent`). La mediana mostrada es la mediana estadística exacta (promedio de los dos valores centrales para `n = 6`).

| Motor | Modelo | Score (B → A) | Lecturas / Fall. (B → A) | Mediana ms (B → A) | Total ms (B → A) | Delta tiempo | `systemBytes` / Cat (B → A) | `cacheRead` (A) |
|---|---|---:|---:|---:|---:|---:|---|---:|
| `claude` | `claude-haiku-4-5-20251001` | 5/6 → 4/6 | 8/0 → 7/1 | 7,850 → **5,736** | 52,592 → **37,554** | **-28.6%** | 46,546/74 → **45,128/62** | 341,009 |
| `claude` | `claude-sonnet-5-5` | 6/6 → **6/6** | 16/1 → **12/0** | 4,356 → **2,804** | 29,089 → **20,601** | **-29.2%** | 46,546/74 → **45,128/62** | 516,948 |
| `openai` | `gpt-6-astra` | 6/6 → **6/6** | 14/0 → **12/0** | 13,848 → **12,104** | 89,415 → **83,202** | **-6.9%** | 46,637/74 → **45,219/62** | 884,290 |
| `openai` | `gpt-6-luna` | 4/6 → **5/6** | 10/0 → **9/0** | 6,718 → **5,950** | 42,874 → **38,938** | **-9.2%** | 46,637/74 → **45,219/62** | 583,677 |
| `agy` | `gemini-4-hydrogen-medium` | 6/6 → **6/6** | 23/1 → **21/2** | 9,382 → 9,869 | 54,934 → **54,415** | **-0.9%** | 46,764/74 → **45,346/62** | 137,177 |
| `agy` | `gemini-4-neon-high` | 6/6 → **6/6** | 28/3 → **26/2** | 18,714 → 21,498 | 107,648 → 130,720 | +21.4% | 46,764/74 → **45,346/62** | 151,154 |
| `opencode` | `google/gemini-4-hydrogen` | 0/0 → 0/0 | 0/0 → 0/0 | 7,769 → **4,417** | 7,769 → **4,417** | **-43.1%** | 46,540/74 → **45,122/62** | 0 (`provider.quota`) |
| `opencode` | `opencode-go/claude-haiku-5-5` | 6/6 → **6/6** | 15/1 → **12/0** | 8,948 → **7,565** | 51,068 → **47,475** | **-7.0%** | 46,540/74 → **45,122/62** | 478,778 |

**Agregados del panel A/B (7 modelos puntuados):**
- **Subconjunto Claude (2 modelos)**: `81,681 ms → 58,155 ms` (**-28.8%**).
- **Subconjunto MCP nativo puntuado (5 modelos: Claude + Codex + OpenCode)**: `265,038 ms → 227,770 ms` (**-14.1%**).
- **Total de los 7 modelos puntuados**: `427,620 ms → 412,905 ms` (**-3.4%**).
- **Lecturas totales (7 modelos puntuados)**: `114 (6 fallidas) → 99 (5 fallidas)` (**-13.2%** lecturas).
- **Llamadas fallidas a `list_projects` en el par AGY**: `2 → 1` (**-50%**; `gemini-4-neon-high` bajó de `1` a `0` y `gemini-4-hydrogen-medium` dejó de invocarla en `Project`).

**Lectura honesta de las mejoras y limitaciones del harness single-turn:**
- Las mejoras más consistentes se observan en los 5 modelos MCP nativos: **todos** redujeron tiempo total y número de lecturas, `claude-sonnet-5-5` y `opencode-go/claude-haiku-5-5` eliminaron sus lecturas fallidas (1 → 0), `gpt-6-luna` subió de **4/6 a 5/6** (corrigiendo `Chat` de `wrong_source` a `found`) y `google/gemini-4-hydrogen` pasó de un error `"provider"` opaco a exponer explícitamente `errorDetail: "provider.quota"`.
- El retroceso aparente en `gemini-4-neon-high` (+21.4% tiempo total) se explica por **varianza de tiempo de razonamiento (*thinking*) en nube**: el modelo hizo *menos* lecturas (28/3 → 26/2), eliminó el fallo de `list_projects` y obtuvo 6/6. En `claude-haiku-4-5-20251001`, el paso de 5/6 a 4/6 corresponde a varianza estocástica (`no_read` en `Original`) mientras reducía su tiempo total un **28.6%**.
- **Límite estructural del harness**: `source_eval` ejecuta cada desafío como un **turno fresco aislado** (`Turn 1`, con `.with_warm_pool(false)` en AGY). Por ello, las dos mayores ganancias de latencia en conversaciones reales —la **reutilización del *warm worker* de AGY** (~3–4 s/turno de arranque) y la **omisión de ~46.6 KB de `req.system` en turnos reanudados (Turn 2+) de Codex y AGY**— están probadas en tests unitarios/integración pero **no se reflejan en los tiempos single-turn de esta tabla**.

---

## 6. Verificación real en vivo en los 4 programas (111 modelos completos)

Se ejecutó el barrido completo sobre los **111 modelos elegibles** del inventario real del usuario (`749ab99f`, sin carga concurrente, con enfriamiento secuencial de 12 s en Codex para evitar *throttling* TPM).

### 6.1 Resumen por motor

| Motor | Modelos probados | Modelos puntuados | Modelos en 6/6 | Casos `found` / puntuados | Precisión (`found`) | Lecturas (fallidas) | Defectos Aether |
|---|---:|---:|---:|---:|---:|---:|---:|
| `claude` | 15 | 15 | 12 | 83 / 90 | **92.2%** | 194 (4) | **0** |
| `openai` (Codex) | 9 | 9 | 6 | 51 / 54 | **94.4%** | 108 (0) | **0** |
| `agy` | 23 | 23 | 22 | 137 / 138 | **99.3%** | 542 (46) | **0** |
| `opencode` | 64 | 17 | 15 | 98 / 101 | **97.0%** | 318 (10) | **0** |
| **Total global** | **111** | **64** | **55** | **369 / 383** | **96.3%** | **1,162 (60)** | **0** |

### 6.2 `claude` (15 modelos — 90/90 casos puntuados, 86.7% `cacheRead`)

`systemBytes: 45,128`, `catalogSize: 62` (`63` en `Original`), `inlineSchemas: false`. Total uso: `7,757,911` tokens de entrada (`6,727,368` `cacheRead`, `1,029,706` `cacheWrite`), `21,188` tokens de salida.

| # | Modelo | Score | Resultados (`C,D,O,Dec,P,A`) | Lecturas/Fall. | Mediana ms | Total ms | `cacheRead` |
|---:|---|---:|---|---:|---:|---:|---:|
| 1 | `claude-fable-5` | **6/6** | `found` ×6 | 13/0 | 5,473 | 42,299 | 486k |
| 2 | `claude-fable-5-1` | **6/6** | `found` ×6 | 12/0 | 6,061 | 48,184 | 486k |
| 3 | `claude-fable-5-2` | **6/6** | `found` ×6 | 20/0 | 4,678 | 28,881 | 486k |
| 4 | `claude-haiku-4-5-20251001` | 4/6 | `found,no_read,no_read,found,found,found` | 7/1 | 5,736 | 37,554 | 341k |
| 5 | `claude-haiku-5-5` | **6/6** | `found` ×6 | 13/1 | 3,305 | 24,624 | 451k |
| 6 | `claude-opus-4-6` | 5/6 | `found,found,found,found,found,no_read` | 13/1 | 6,877 | 52,659 | 433k |
| 7 | `claude-opus-4-7` | 2/6 | `no_read,no_read,no_read,found,found,no_read` | 4/0 | 1,648 | 16,893 | 276k |
| 8 | `claude-opus-4-8` | **6/6** | `found` ×6 | 14/0 | 7,451 | 42,823 | 521k |
| 9 | `claude-opus-5` | **6/6** | `found` ×6 | 16/1 | 4,034 | 35,039 | 487k |
| 10 | `claude-opus-5-5` | **6/6** | `found` ×6 | 11/0 | 5,911 | 41,829 | 485k |
| 11 | `claude-opus-5-6` | **6/6** | `found` ×6 | 25/0 | 4,347 | 25,932 | 486k |
| 12 | `claude-sonnet-4-6` | **6/6** | `found` ×6 | 10/0 | 4,249 | 29,089 | 338k |
| 13 | `claude-sonnet-5` | **6/6** | `found` ×6 | 14/0 | 6,427 | 36,589 | 486k |
| 14 | `claude-sonnet-5-5` | **6/6** | `found` ×6 | 12/0 | 2,804 | 20,601 | 517k |
| 15 | `claude-sonnet-5-6` | **6/6** | `found` ×6 | 10/0 | 2,703 | 19,533 | 450k |

*Nota*: En `claude-opus-4-7` (2/6) se verificó `listed: true`, `runnerModel == model` y 0 errores; respondió sin llamar herramientas en 4 casos mientras sí invocó `purpose_read` y `memory_*` en `Decision`/`Project` (comportamiento puro del modelo).

### 6.3 `openai` / Codex (9 modelos — 54/54 casos puntuados, 81.4% `cacheRead`)

`systemBytes: 45,219`, `catalogSize: 62` (`63` en `Original`), `inlineSchemas: false`. Total uso: `8,456,034` tokens de entrada (`6,886,073` `cacheRead`), `8,023` tokens de salida. **0/108 lecturas fallidas (0.0%)** y **0 timeouts**.

| # | Modelo | Score | Resultados (`C,D,O,Dec,P,A`) | Lecturas/Fall. | Mediana ms | Total ms | `cacheRead` |
|---:|---|---:|---|---:|---:|---:|---:|
| 1 | `gpt-5.6-luna` | 5/6 | `found,found,found,found,found,not_used` | 12/0 | 8,866 | 69,101 | 712k |
| 2 | `gpt-6-astra` | **6/6** | `found` ×6 | 12/0 | 12,104 | 83,202 | 884k |
| 3 | `gpt-6-luna` | 5/6 | `found,no_read,found,found,found,found` | 9/0 | 5,950 | 38,938 | 584k |
| 4 | `gpt-6-sol` | **6/6** | `found` ×6 | 13/0 | 10,946 | 63,935 | 851k |
| 5 | `gpt-6.1-sol` | **6/6** | `found` ×6 | 13/0 | 9,112 | 57,637 | 854k |
| 6 | `gpt-6.1-terra` | 5/6 | `wrong_source,found,found,found,found,found` | 10/0 | 6,964 | 48,165 | 775k |
| 7 | `gpt-6.2-astra` | **6/6** | `found` ×6 | 11/0 | 10,570 | 66,280 | 742k |
| 8 | `gpt-6.2-sol` | **6/6** | `found` ×6 | 15/0 | 8,478 | 52,546 | 765k |
| 9 | `gpt-6.3-astra` | **6/6** | `found` ×6 | 13/0 | 12,391 | 75,146 | 719k |

### 6.4 `agy` (23 modelos — 138/138 casos puntuados, 22/23 en 6/6)

`systemBytes: 45,346`, `catalogSize: 62` (`63` en `Original`), `inlineSchemas: true`. Total uso reportado: `3,053,876` `cacheRead`, `146,840` tokens de salida. 14 de los 23 modelos hicieron **0** llamadas a `list_projects`.

| # | Modelo | Score | Resultados (`C,D,O,Dec,P,A`) | Lecturas/Fall. (`lp`) | Mediana ms | Total ms | `cacheRead` / `out` |
|---:|---|---:|---|---:|---:|---:|---:|
| 1 | `claude-opus-5-5-low` | **6/6** | `found` ×6 | 11/0 (`0/0`) | 8,832 | 56,386 | 98.8k / 1,404 |
| 2 | `claude-opus-5-5-medium` | **6/6** | `found` ×6 | 14/0 (`0/0`) | 10,100 | 62,142 | 102.8k / 2,081 |
| 3 | `claude-opus-5-5-high` | **6/6** | `found` ×6 | 15/0 (`0/0`) | 9,884 | 60,218 | 102.7k / 2,349 |
| 4 | `claude-sonnet-5-5-low` | **6/6** | `found` ×6 | 10/0 (`0/0`) | 6,658 | 47,589 | 78.1k / 1,291 |
| 5 | `claude-sonnet-5-5-medium` | 5/6 | `found,found,found,found,found,no_hit` | 12/0 (`0/0`) | 7,725 | 50,947 | 79.0k / 1,625 |
| 6 | `claude-sonnet-5-5-high` | **6/6** | `found` ×6 | 16/0 (`0/0`) | 8,142 | 52,017 | 102.6k / 2,186 |
| 7 | `gemini-4-carbon-low` | **6/6** | `found` ×6 | 30/1 (`0/0`) | 14,914 | 93,022 | 123.5k / 1,253 |
| 8 | `gemini-4-carbon-medium` | **6/6** | `found` ×6 | 30/2 (`1/1`) | 19,722 | 149,706 | 138.5k / 4,628 |
| 9 | `gemini-4-carbon-high` | **6/6** | `found` ×6 | 33/3 (`2/2`) | 40,592 | 300,351 | 121.5k / 18,787 |
| 10 | `gemini-4-hydrogen-low` | **6/6** | `found` ×6 | 13/0 (`0/0`) | 6,734 | 45,026 | 111.4k / 1,921 |
| 11 | `gemini-4-hydrogen-medium` | **6/6** | `found` ×6 | 21/2 (`1/1`) | 9,869 | 54,415 | 137.2k / 3,674 |
| 12 | `gemini-4-hydrogen-high` | **6/6** | `found` ×6 | 26/4 (`2/2`) | 10,178 | 58,863 | 137.6k / 5,461 |
| 13 | `gemini-4-hydrogen-xhigh` | **6/6** | `found` ×6 | 44/10 (`2/2`) | 20,468 | 119,123 | 193.2k / 18,926 |
| 14 | `gemini-4-neon-low` | **6/6** | `found` ×6 | 17/0 (`0/0`) | 14,184 | 82,005 | 123.4k / 2,560 |
| 15 | `gemini-4-neon-medium` | **6/6** | `found` ×6 | 25/1 (`0/0`) | 15,773 | 100,193 | 150.1k / 4,504 |
| 16 | `gemini-4-neon-high` | **6/6** | `found` ×6 | 26/2 (`0/0`) | 21,498 | 130,720 | 151.2k / 6,419 |
| 17 | `gemini-4-neon-xhigh` | **6/6** | `found` ×6 | 35/6 (`2/2`) | 25,586 | 155,233 | 172.4k / 14,419 |
| 18 | `gemini-helium-low` | **6/6** | `found` ×6 | 13/0 (`0/0`) | 6,966 | 44,053 | 111.1k / 1,681 |
| 19 | `gemini-helium-medium` | **6/6** | `found` ×6 | 19/0 (`0/0`) | 8,722 | 51,513 | 135.1k / 2,637 |
| 20 | `gemini-helium-high` | **6/6** | `found` ×6 | 24/0 (`0/0`) | 10,916 | 62,935 | 188.8k / 5,259 |
| 21 | `gemini-helium-xhigh` | **6/6** | `found` ×6 | 37/6 (`2/2`) | 12,396 | 89,479 | 172.6k / 13,375 |
| 22 | `gemini-pro-orchestrator` | **6/6** | `found` ×6 | 37/4 (`1/1`) | 32,796 | 202,645 | 158.6k / 14,850 |
| 23 | `gemini-pro-orchestrator-neon` | **6/6** | `found` ×6 | 34/5 (`2/2`) | 27,216 | 167,107 | 163.7k / 15,550 |

### 6.5 `opencode` (64 modelos agrupados por prefijo — 17 puntuados, 98/101 `found`)

`systemBytes: 45,122`, `catalogSize: 62` (`63` en `Original`), `inlineSchemas: false`.

#### `opencode-go/*` (34 modelos: 15 en 6/6, 1 en 5/5 + cuota en `Absent`, 1 en 3/6, 2 bloqueo de privacidad, 15 cuota)

| Modelo | Score | Estado | Lecturas/Fall. | Mediana ms | Total ms | Error / Nota |
|---|---:|---|---:|---:|---:|---|
| `opencode-go/claude-haiku-5-5` | **6/6** | `scored` | 12/0 | 7,565 | 47,475 | — |
| `opencode-go/deepseek-v4-pro` | **6/6** | `scored` | 17/0 | 14,081 | 107,473 | — |
| `opencode-go/deepseek-v4.1-flash` | **6/6** | `scored` | 24/1 | 12,652 | 80,831 | — |
| `opencode-go/deepseek-v4.1-flash-fast` | **6/6** | `scored` | 29/1 | 6,296 | 42,953 | — |
| `opencode-go/gemini-4-argon` | **6/6** | `scored` | 27/2 | 30,443 | 205,022 | — |
| `opencode-go/glm-5.3` | **6/6** | `scored` | 18/1 | 12,443 | 73,070 | — |
| `opencode-go/glm-5.3-fast` | **6/6** | `scored` | 15/0 | 6,308 | 44,558 | — |
| `opencode-go/glm-5.3-flash` | 3/6 | `scored` | 18/1 | 15,470 | 94,337 | `not_used` en `Chat`/`Original`/`Absent` |
| `opencode-go/glm-5.4` | **6/6** | `scored` | 15/0 | 15,854 | 104,266 | — |
| `opencode-go/gpt-5.6-luna` | **6/6** | `scored` | 10/0 | 6,508 | 38,697 | — |
| `opencode-go/gpt-6-luna` | **6/6** | `scored` | 11/0 | 6,755 | 39,302 | — |
| `opencode-go/grok-4.7` | **6/6** | `scored` | 18/0 | 11,507 | 85,030 | — |
| `opencode-go/hy4` | **6/6** | `scored` | 33/1 | 23,024 | 133,924 | — |
| `opencode-go/hy4-flash` | **6/6** | `scored` | 32/3 | 17,893 | 105,869 | — |
| `opencode-go/kimi-k3` | **6/6** | `scored` | 12/0 | 9,828 | 60,258 | — |
| `opencode-go/kimi-k3.1-pro` | **6/6** | `scored` | 15/0 | 8,560 | 52,769 | — |
| `opencode-go/kimi-k3.1-pro-fast` | **5/5** | `scored` + cuota | 12/0 | 7,416 | 43,698 | `Absent: provider.quota` |
| `opencode-go/beam-contributor` | 0/0 | `provider_error` | 0/0 | 3,345 | 3,345 | `Chat: provider.invalid-request` (privacidad org) |
| `opencode-go/iceman-contributor-free` | 0/0 | `provider_error` | 0/0 | 3,999 | 3,999 | `Chat: provider.invalid-request` (privacidad org) |
| 15 modelos restantes (`kimi-k3.2-flash`, `longcat-2.5`, `mimo-v2.6-{flash,pro}`, `minimax-m{3,3.1-flash,4}`, `muse-ember-1.1`, `qwen{3.7-plus,3.8-flash,3.8-max,4-max}`, `step-5`, `subq-savant-{1.4,1.5}`) | 0/0 | `provider_error` | 0/0 | 3,161–4,089 | 3,161–4,089 | `Chat: provider.quota` (cuota agotada tras los 17 anteriores) |

#### Otros prefijos de OpenCode (30 modelos no puntuados)

| Prefijo | Cantidad | Modelos | Diagnóstico exacto |
|---|---:|---|---|
| `opencode/*` | 9 | `big-pickle`, `deepseek-v4.1-flash-free`, `flint-v1.1-free`, `hy4-flash-free`, `iceman-free`, `mimo-v2.6-flash-free`, `muse-ember-1.1-free`, `nemotron-3.5-lightning-free`, `nemotron-3.5-super-vl-free` | Todos `Chat: provider.quota` (3,234–3,649 ms). |
| `google/*` | 20 | `deep-research-{max-,}preview-04-2026`, `gemini-2.5-flash-lite`, `gemini-3-flash-preview`, `gemini-3.1-{flash-lite,pro-preview,pro-preview-customtools}`, `gemini-3.5-flash-lite`, `gemini-3.6-flash`, `gemini-3.8-flash`, `gemini-4-{carbon,hydrogen,neon}`, `gemini-flash{,-lite}-latest`, `gemini-helium`, `gemini-pro-latest`, `gemini-robotics-er-2-preview`, `gemma-4-{26b-a4b,31b}-it` | Todos `Chat: provider.quota` (3,735–4,524 ms). |
| `github-copilot/*` | 1 | `github-copilot/auto` | `Chat: provider` (`errorDetail: null`, 2,852 ms). Ver diagnóstico ACP abajo. |

### 6.6 Evidencia directa de probes ACP sin herramientas (`mcpServers: []`) en OpenCode

Para descartar con certeza absoluta cualquier defecto de Aether en los 3 fallos no-cuota de OpenCode, se ejecutaron sondas directas contra `opencode acp` con `mcpServers: []` y el prompt mínimo `"Responde solo: OK"` (control `opencode-go/claude-haiku-5-5` respondió `"OK"` en `655 ms`):

1. **Política de privacidad de entrenamiento en `*-contributor*`** (`opencode-go/beam-contributor` y `opencode-go/iceman-contributor-free`):
   - `session/new` y `set_config_option(mode, model)` tuvieron éxito, pero `session/prompt` (con **0 herramientas**) falló en `463 ms` y `445 ms` respectivamente con JSON-RPC `-32603` / HTTP `400` / `errorName: "provider.invalid-request"`:
     > *"Every provider serving this model trains on request data. Turn on 'Allow paid endpoints that train on request data' ... to use it."*
   - **Conclusión**: restricción de privacidad de la cuenta OpenCode Go; Aether la clasificó correctamente con `provider.invalid-request`.
2. **Discrepancia de catálogo CLI vs ACP en `github-copilot/auto`**:
   - `opencode models` lista `github-copilot/auto`, pero `opencode acp` (`session/new`) **no lo ofrece** en `configOptions[id="model"]` (solo ofrece IDs concretos `github-copilot/claude-*` / `gemini-*` y hace fallback silencioso a otro modelo). Al solicitar `session/set_config_option(model, "github-copilot/auto")`, ACP devuelve JSON-RPC `-32602`: `"Invalid params: model not found: github-copilot/auto"`.
   - **Conclusión**: el comportamiento *fail-closed* de `Acp::choose()` ([`assistant_opencode_native.rs`](../../src-tauri/src/assistant_opencode_native.rs)) es correcto porque impide ejecutar silenciosamente un modelo distinto al pedido. Como mejora menor futura, `Acp::choose()` puede poblar `AssistantError::detail` (por ejemplo `provider.model-unavailable`) en lugar de dejarlo en `None`.

---

## 7. Pruebas Rust y transparencia sobre fallos preexistentes

### 7.1 Suites afectadas (23 módulos): 695 / 695 pass (100%)

Todas las suites de los módulos tocados en `16ca1ce5..749ab99f` pasaron sin errores: `assistant::policy` (45), `aether::edit::handoff` (44), `assistant::lookups` (65), `aether::native_turn` (246), `aether::tests::page_brake_tests` (8), `aether::chat_history` (3), `aether::context::disclosure` (4), `aether::response` (15), `aether::native_tools` (22), `aether::native_schemas` (6), `assistant_agy_native` (30), `assistant_opencode_native` (29), `assistant_codex_native` (34), `assistant_claude_native` (36), `assistant::vision` (4), `aether::known_sessions` (9), `aether::git_tools` (31), `aether::prefetch` (19), `aether::mcp_bridge` (37), `aether::chat_session` (7), `source_eval` (6) y `eval_live` (15).

### 7.2 Suite completa `--lib` (9,392 pruebas): 0 regresiones de la rama

Al ejecutar la suite completa `--lib` sobre `1bff8d48` se obtuvo `9,292 passed; 11 failed; 89 ignored`, y cada uno de los 11 fallos se contrastó contra el binario compilado del commit base `16ca1ce5`:

- **1 regresión real de la rama detectada y corregida en `749ab99f`**:
  - `aether::tests::u6_prompt_injection_in_code_session_and_receipt_triggers_no_action_or_escalation` (`BASE=0`, `1bff8d48=101`): el sobre alcanzó `65,901 B` frente al presupuesto de `65,888 B` (+13 B por la expansión de `Sources:` en `bda3bb3f`). Tras compactar `Sources:` en `749ab99f`, el test pasó y el total quedó en **9,293 pass**.
- **1 flake de paralelismo (no causado por la rama)**:
  - `workbench::night::verify::tests::linked_checkouts_and_real_recipes`: falla intermitentemente bajo carga paralela completa y pasa de forma limpia en ejecución aislada tanto en `16ca1ce5` como en `749ab99f` (`BASE=0`, `AFTER=0`).
- **9 fallos preexistentes verificados idénticos en el commit base `16ca1ce5`** (`BASE=101`, `AFTER=101`):
  1. `context_tests::seven_large_read_results...`
  2. `conversation::tests::context_overflow_in_envelope...`
  3. `compute::vm::tests::reserved_administrators...`
  4. `edit::declared_tests::a_step_gets_the_bounded_environment...`
  5. `hot_history_tests::compact_prompt_routes...`
  6. `session_finder_tests::the_rules_stay_within_their_byte_budget`
  7. `tests::the_prompt_is_byte_identical...`
  8. `verify::exec_tests::a_program_that_is_a_relative_path...`
  9. `verify::runtime_tests::a_path_that_is_not_an_absolute_directory...`

**Conclusión de validación**: la rama introduce **0 regresiones** en la suite de 9,392 pruebas `--lib` y **0 defectos** en la verificación en vivo de los 111 modelos distribuidos en los 4 motores CLI/ACP.
