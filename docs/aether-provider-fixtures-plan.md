# AETHER — Fixtures reales por proveedor

**Estado:** propuesta, no implementada. **Ámbito:** los parsers de transcripciones observadas (Codex, Antigravity, Pi/Gentle Shell, Claude, OpenCode) y sus pruebas. **Orden:** U1 → U5, una unidad revisable por vez. Este documento no autoriza cambios de producto ni acciones externas; las rutas de cada unidad son candidatas, no permisos de edición.

**Idea en una línea:** hoy cada parser se prueba con JSON que escribimos nosotros; hay que probarlo con **bytes capturados** de una instalación real, guardados en el repo, con su procedencia declarada.

**Línea base de las referencias:** `main` en `16d9929`, 2026-11-28. Las rutas `archivo:línea` se re-verifican al empezar cada unidad; si el código se movió, manda el código.

---

## 1. Problema

Todo parser de proveedor se prueba con entradas sintéticas escritas a mano, y el test comparte la suposición del parser. Si el proveedor cambia el formato, **ambos siguen de acuerdo y el test sigue verde**; el radar simplemente deja de mostrar sesiones.

Evidencia en el checkout del 2026-11-28:

| Lugar | Qué muestra |
|---|---|
| `src-tauri/tests/codex_activity.rs:18-22` | Constantes `META`, `CONTEXT`, `USER`, `REPLY`, `END` escritas a mano con el formato que el parser espera. |
| `src-tauri/src/agent_feed/worker_tests.rs:316` | Fixture de Pi construido con `json!()` inline en el propio test. |
| `src-tauri/src/session_timeline/tests.rs` | Índice de Codex/Pi/Claude construido con `json!()` inline. |

Segundo problema, relacionado: **el mismo formato está codificado dos veces** y nada detecta que divergen.

| Formato | Parser A | Parser B |
|---|---|---|
| Codex | `codex_watcher::Parser::parse` — `src-tauri/src/codex_watcher.rs:56`, lee `record.get("payload")` en `:59` | `session_timeline::Parser::codex` — `src-tauri/src/session_timeline.rs:587`, lee `raw["payload"]` en `:589` |
| Antigravity | `agy_session::AgyParser` — `src-tauri/src/agy_session.rs:31` | `session_timeline` (páginas de texto) |
| Pi / Gentle Shell | `pi_watcher` + `pi_session` | `session_timeline` |

Nada de esto es un bug: es la consecuencia de parsear formatos no documentados. El objetivo de este plan no es "más tests", es **convertir una rotura silenciosa en un test rojo que dice qué clave desapareció**.

### Lo que ya existe y se reutiliza

`src-tauri/tests/fixtures/agent_digest/` ya resuelve el problema para la salida de build/test: captura real, `provenance.json`, `README.md` que documenta el comando exacto, `.gitattributes` con `* -text`, normalización de rutas a `<SCRATCH>` y una nota explícita de que el escaneo de credenciales **no prueba** ausencia de secretos.

**No se inventa una convención nueva.** Este plan aplica esa misma convención a los transcripts de proveedores.

---

## 2. Qué cuenta como fixture

Un archivo `.jsonl` **capturado** de una instalación real, normalizado solo en rutas, con procedencia declarada y commiteado. No sintético, no "parecido al real", no generado en tiempo de test.

Registros mínimos por proveedor (los que el radar necesita para no mentir):

| Registro | Por qué |
|---|---|
| Inicio de sesión / metadatos | Prueba `session_id` y `cwd` → proyecto. Si cambia, el radar pierde la sesión entera. |
| Prompt del usuario | Prueba `Kind::Prompt` y el filtrado de contexto inyectado (`<environment_context>`, etc.). |
| Mensaje del asistente | Prueba `Kind::Message` y el texto retenido. |
| Razonamiento / planificador | Prueba que se muestra solo lo explícito y que `encrypted_content` nunca se lee. |
| Tool start | Prueba `tool`, `call_id`, `detail` (ruta del patch). |
| Tool end OK | Prueba emparejamiento por `call_id` y `Status::Ok`. |
| Tool end error | Prueba `Status::Error`; sin este caso, los fallos se ven como éxitos. |
| Subagente | Prueba el linaje (`parent_session_id` / `agent-<id>`). |
| Cierre de turno / sesión | Prueba `TurnEnd` / `SessionEnd` y que no se duplican eventos. |

Si un proveedor no emite uno de estos registros, se declara en su `README.md` de fixtures: **"no emitido por este proveedor"** ≠ "no capturado".

---

## 3. Contrato funcional

| ID | Regla observable |
|---|---|
| F1 — Captura | Un fixture son bytes capturados de un archivo real. Nunca se construye a mano ni se "embellece". |
| F2 — Procedencia | Cada fixture declara en `provenance.json`: proveedor, versión de la CLI, fecha de captura, SO, ruta de origen normalizada y el comando que lo produjo. Sin esto, el fixture no entra. |
| F3 — Normalización | Solo se permite sustituir rutas por marcadores (`<HOME>`, `<SCRATCH>`, `<PROJECT>`) y redactar secretos. Prohibido reordenar líneas, borrar registros, reformatear JSON o sintetizar texto. Si se recorta por tamaño, se declara el criterio. |
| F4 — Redacción | Todo texto libre pasa por `assistant::redact`. El `README.md` de cada proveedor repite que el escaneo no demuestra ausencia de secretos. |
| F5 — Commiteado | Los fixtures viven en el repo y se leen desde disco en el test. Ningún test los genera, los descarga ni depende de `~` del desarrollador. |
| F6 — Test semántico | Afirma el resultado que importa: `session_id`, `project`, secuencia de `Kind`, `tool`, `call_id`, `status`. No basta con "no entró en pánico". |
| F7 — Test de forma | Afirma que el fixture **todavía contiene las claves que el parser lee**, y falla nombrando la clave ausente y el `archivo:línea` de cada parser afectado. |
| F8 — Sin red ni CLI | Correr la suite no requiere red, ni las CLIs instaladas, ni leer carpetas del usuario. |
| F9 — Sin autoridad | Un fixture es dato no confiable. No autoriza permisos, no se usa para aprobar acciones ni para ejecutar comandos. |
| F10 — Discrepancia | Si un fixture revela que el parser está mal, se registra la discrepancia y se sigue. Arreglar el parser es otra unidad, con su propia revisión. |

---

## 4. Línea base

Auditoría estática del 2026-11-28 sobre `16d9929`. **Confirmar cada ruta en el código antes de capturar**; esta tabla no es una prueba de ejecución.

| Proveedor | Parser(es) | Origen en disco | Tests actuales | Fixture hoy |
|---|---|---|---|---|
| Codex | `codex_watcher::Parser::parse` (`src-tauri/src/codex_watcher.rs:56`), `session_timeline::Parser::codex` (`src-tauri/src/session_timeline.rs:587`) | `~/.codex/sessions` | `src-tauri/tests/codex_activity.rs`, `session_timeline/tests.rs` | Ninguno. Sintético. |
| Antigravity (`agy`) | `agy_session::AgyParser` (`src-tauri/src/agy_session.rs:31`) | `~/.gemini/antigravity-cli/brain` | `src-tauri/tests/agy_*.rs` | Ninguno. |
| Pi / Gentle Shell | `pi_watcher`, `pi_session`, `session_timeline` | `~/.gentle-shell/agent/sessions`, `gentle-agents/sessions` | `pi_watcher` inline, `agent_feed/worker_tests.rs` | Ninguno. |
| Claude Code | `native_transcript`, adaptadores y hooks | Transcripciones JSONL del proyecto (`~/.claude/projects`) | `src-tauri/tests/native_*.rs` | Ninguno. |
| OpenCode | `opencode_watcher`, `opencode_session` | API local / disco (verificar) | `opencode_*` inline y de integración | Ninguno. |

**Límites a respetar, no metas de producto.** Los parsers tienen cotas propias (`MAX_LINE`, `bounded()`, límites de texto retenido). Un fixture grande puede ser rechazado legítimamente: si eso ocurre, el test debe afirmar **el rechazo**, no relajar la cota.

---

## 5. Unidades

Cada unidad termina en un commit revisable con: fixture(s) + `provenance.json` + `README.md` + test semántico + test de forma. Nada más.

### U1 — Codex (dos parsers)

- **Fixtures:** `src-tauri/tests/fixtures/codex/` con 1 sesión completa que incluya `session_meta`, `turn_context`, prompt, respuesta, razonamiento, `function_call`, `custom_tool_call`, salida OK, salida con error y cierre de turno.
- **Tests:** uno por parser (`codex_watcher`, `session_timeline`), leyendo el mismo fixture.
- **Criterio de aceptación:** los dos parsers producen la misma sesión, el mismo proyecto y la misma secuencia de eventos sobre el mismo archivo; el test de forma nombra `payload` y apunta a `codex_watcher.rs:59` y `session_timeline.rs:589`.
- **Hallazgo esperado:** si divergen, **no se unifican aquí** (F10). Se documenta y se decide después.

### U2 — Antigravity

- **Fixtures:** `src-tauri/tests/fixtures/agy/`, una sesión con planificador, herramienta y subagente.
- **Criterio:** `AgyParser` obtiene el `session_id`, el `cwd` y el linaje del fixture real; los casos de archivo oculto (`hide`/`is_hidden`) siguen cubiertos por los tests existentes.

### U3 — Pi / Gentle Shell

- **Fixtures:** `src-tauri/tests/fixtures/pi/`, una sesión con `toolCall`/`toolResult` y un fallo (`isError: true`).
- **Criterio:** `pi_watcher` y el índice de `session_timeline` coinciden; el caso de línea partida entre escrituras sigue cubierto por el test existente.

### U4 — Claude Code

- **Fixtures:** `src-tauri/tests/fixtures/claude/`, una transcripción con bloque de pensamiento, `tool_use`/`tool_result` y un subagente `agent-<id>`.
- **Criterio:** el bloque de razonamiento se muestra solo cuando corresponde y `encrypted_content`/bloques opacos nunca se exponen.

### U5 — OpenCode, canario y verificación

- **Fixtures:** `src-tauri/tests/fixtures/opencode/` (si el formato es accesible sin la CLI; si no, se declara "sin fixture posible" y se explica por qué).
- **Canario:** `scripts/fixture-canary.mjs` (ver §7), no ejecutado en CI.
- **Verificación:** los tests de fixtures entran en `node scripts/verify.mjs quick` vía `cargo test` (no requieren nada extra).
- **Criterio:** un cambio de formato en cualquiera de los cinco produce, en menos de 5 minutos, un test rojo con la clave y el parser.

---

## 6. Procedimiento de captura

Script nuevo: `scripts/capture-fixtures.mjs`, ejecutado **a mano**, nunca en CI ni desde un agente.

Especificación:

1. Recibe un proveedor: `node scripts/capture-fixtures.mjs codex`.
2. Localiza la raíz de origen con la tabla de §4. Si no existe, termina con un mensaje claro (no crea nada).
3. Toma los archivos más recientes (por `mtime`) hasta un máximo declarado: propuesta **3 archivos, 400 líneas o 256 KiB por fixture**, lo que ocurra primero.
4. Sustituye rutas: el home del usuario → `<HOME>`, el directorio temporal → `<SCRATCH>`, la raíz del proyecto capturado → `<PROJECT>`. Conserva la forma de las rutas (barras, unidades) para no alterar el parseo.
5. Pasa el texto por la misma redacción que usa Aether (`assistant::redact`; si no es invocable desde Node, se replica la lista de patrones en el script **y se anota la duplicación**).
6. Escribe el `.jsonl`, un `provenance.json` y actualiza el `README.md` del proveedor con: versión de la CLI, fecha, SO y comando.
7. Imprime un resumen: qué capturó, cuántas líneas, qué sustituyó y cuántos bytes descartó por límite.

Reglas duras:

- **No modifica** nada del origen: no borra, no mueve, no toca configuración de las CLIs.
- **No lee** credenciales, `.env`, keyrings ni historiales de shell.
- El diff se revisa **antes** de commitear: un fixture con datos personales se recaptura, no se "limpia a mano".

---

## 7. Canario (opcional, U5)

Un test `#[ignore]` (o `scripts/fixture-canary.mjs`) que compara **las claves** del archivo vivo más reciente de cada proveedor contra las claves del fixture.

- No corre en CI.
- Se ejecuta a mano: una vez por semana, o cuando el radar "se vea raro".
- No afirma valores, solo forma: su trabajo es avisar **antes** de que el radar se quede mudo, no sustituir a los tests.

---

## 8. Diagnóstico: el entregable real

El valor de este plan no es el test, es el mensaje de fallo. Debe verse así:

```
Codex cambió su formato: falta la clave `payload`
  fixture: src-tauri/tests/fixtures/codex/codex-<ver>-<fecha>.jsonl, línea 1
  parser:  src-tauri/src/codex_watcher.rs:59
  parser:  src-tauri/src/session_timeline.rs:589
  capturado con: codex <ver> el <fecha>
  recapturar:    node scripts/capture-fixtures.mjs codex
```

Regla de estilo para estos tests: **el `assert!` lleva el diagnóstico dentro**, no solo la condición. Un `assert!(x)` sin mensaje es un test incompleto en este plan.

---

## 9. Fuera de alcance

- **No** refactorizar ni unificar los parsers de Codex en estas unidades (decisión aparte, documento aparte).
- **No** añadir dependencias nuevas de Rust ni de Node.
- **No** fixtures de más de 256 KiB por proveedor, ni capturas de sesiones completas de horas.
- **No** capturar sesiones con secretos "porque son más realistas".
- **No** hacer que la suite dependa de tener las CLIs instaladas.
- **No** tocar el formato de eventos (`AgentEvent`): el fixture se adapta al modelo, no al revés.

---

## 10. Verificación

```powershell
# Solo los tests del proveedor tocado
cargo test --manifest-path src-tauri/Cargo.toml --test codex_activity

# Suite completa (lo que corre CI)
cargo test --manifest-path src-tauri/Cargo.toml

# Comprobación del repo
node scripts/verify.mjs quick
```

Debe pasar sin red, sin CLIs instaladas y sin leer carpetas del usuario.

---

## 11. Preguntas abiertas (decidir antes de U1)

| # | Pregunta | Recomendación |
|---|---|---|
| Q1 | ¿Dónde viven los fixtures? | `src-tauri/tests/fixtures/<proveedor>/`, junto a `agent_digest`: son entrada de tests de integración, no datos del producto. |
| Q2 | ¿Cuánto texto real se conserva? | Conservar estructura y valores no personales (ids, tipos, rutas normalizadas). Sustituir texto libre con datos personales por `<PROMPT>`/`<REPLY>` y declararlo en `provenance.json`. El realismo que importa es el de las claves, no el de las frases. |
| Q3 | ¿Qué versión de CLI es "soportada"? | Definirlo en un `SUPPORT.md` aparte. Este plan no decide versiones; solo deja el mecanismo para detectar el cambio. |
| Q4 | ¿Un fixture por versión o se reemplaza? | Reemplazar, salvo que el parser deba aceptar dos versiones a la vez; en ese caso, conviven con nombre versionado. |
| Q5 | ¿El canario entra en `verify.mjs`? | No. Manual. Un canario que corre solo se convierte en ruido cuando la CLI no está instalada. |

---

## 12. Criterio de éxito

1. Un cambio de formato en cualquiera de los cinco proveedores produce un test rojo que nombra la clave y el parser, en menos de 5 minutos de diagnóstico.
2. Recapturar un proveedor cuesta menos de 30 minutos.
3. La suite sigue sin red, sin CLIs y sin depender de la máquina del desarrollador.
4. Los fixtures caben en el repo: presupuesto total sugerido, **1,5 MB**.

Si al terminar U5 ninguna de estas cuatro se cumple, el plan falló, no el código.
