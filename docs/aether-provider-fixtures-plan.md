# AETHER — Fixtures reales por proveedor

**Estado:** propuesta, no implementada. **Ámbito:** los parsers de transcripciones observadas (Codex, Antigravity, Pi/Gentle Shell, Claude Code, OpenCode) y sus pruebas. **Orden:** U0 → U5, una unidad revisable por vez. Este documento no autoriza cambios de producto ni acciones externas; las rutas de cada unidad son candidatas, no permisos de edición.

**Idea en una línea:** hoy cada parser se prueba con JSON que escribimos nosotros; hay que probarlo con **bytes capturados** de una instalación real, guardados en el repo, con su procedencia declarada.

**Línea base de las referencias:** `main` en `16d9929`, 2026-11-28. Las rutas `archivo:línea` se re-verifican al empezar cada unidad; si el código se movió, manda el código.

**Quién hace qué:** un agente puede escribir el script de captura (U0) y los tests (U1–U5). La **captura** la ejecuta siempre una persona, a mano, sobre su propia instalación (§6). Ninguna unidad se da por empezada hasta que su fixture capturado existe.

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
| Claude Code | `native_transcript` — `src-tauri/src/native_transcript.rs` | `session_timeline::Parser::claude` — `src-tauri/src/session_timeline.rs:505` |
| Pi / Gentle Shell | `pi_watcher` + `pi_session` | `session_timeline::Parser::pi` — `src-tauri/src/session_timeline.rs:548` |
| Antigravity | `agy_session::AgyParser` — `src-tauri/src/agy_session.rs:31` | No se encontró un segundo parser en `session_timeline` en la auditoría estática; U2 lo confirma antes de afirmar que hay uno o ninguno. |

Nada de esto es un bug: es la consecuencia de parsear formatos no documentados. El objetivo de este plan no es "más tests", es **convertir una rotura silenciosa en un test rojo que dice qué clave desapareció**.

### Lo que ya existe y se reutiliza

`src-tauri/tests/fixtures/agent_digest/` ya resuelve el problema para la salida de build/test: captura real, `provenance.json`, `README.md` que documenta el comando exacto, `.gitattributes` con `* -text`, normalización de rutas a `<SCRATCH>` y una nota explícita de que el escaneo de credenciales **no prueba** ausencia de secretos.

**No se inventa una convención nueva.** Este plan aplica esa misma convención a los transcripts de proveedores, incluido el `.gitattributes` con `* -text` en cada carpeta de proveedor para que git no altere finales de línea.

---

## 2. Qué cuenta como fixture

Un archivo `.jsonl` **capturado** de una instalación real, normalizado solo según F3, con procedencia declarada y commiteado. No sintético, no "parecido al real", no generado en tiempo de test.

Registros mínimos por proveedor (los que el radar necesita para no mentir):

| Registro | Por qué |
|---|---|
| Inicio de sesión / metadatos | Prueba `session_id` y `cwd` → proyecto. Si cambia, el radar pierde la sesión entera. |
| Prompt del usuario | Prueba `Kind::Prompt` y el filtrado de contexto inyectado (`<environment_context>`, etc.). |
| Mensaje del asistente | Prueba `Kind::Message` y el texto retenido. |
| Razonamiento / planificador | Prueba que se muestra solo lo explícito y que el contenido cifrado u opaco (`encrypted_content` en Codex, `redacted_thinking` y firmas en Claude Code) nunca se expone. |
| Tool start | Prueba `tool`, `call_id`, `detail` (ruta del patch). |
| Tool end OK | Prueba emparejamiento por `call_id` y `Status::Ok`. |
| Tool end error | Prueba `Status::Error`; sin este caso, los fallos se ven como éxitos. |
| Subagente | Prueba el linaje (`parent_session_id` / `agent-<id>`). |
| Cierre de turno / sesión | Prueba `TurnEnd` / `SessionEnd` y que no se duplican eventos. |

Si un proveedor no emite uno de estos registros, se declara en su `README.md` de fixtures: **"no emitido por este proveedor"** ≠ "no capturado". Un registro que el proveedor sí emite pero que la sesión capturada no contiene se declara **"no capturado"** y la unidad no se cierra hasta capturarlo o justificar por qué no se puede.

---

## 3. Contrato funcional

| ID | Regla observable |
|---|---|
| F1 — Captura | Un fixture son bytes capturados de un archivo real. Nunca se construye a mano ni se "embellece". |
| F2 — Procedencia | Cada fixture declara en `provenance.json`: proveedor, versión de la CLI, fecha de captura, SO, ruta de origen normalizada, el comando que lo produjo, las sustituciones aplicadas (F3) y, si se recortó, el criterio de recorte. Sin esto, el fixture no entra. |
| F3 — Normalización | Solo se permiten tres operaciones: (a) sustituir rutas por marcadores (`<HOME>`, `<SCRATCH>`, `<PROJECT>`); (b) redactar secretos (F4); (c) sustituir texto libre con datos personales por un marcador declarado (`<PROMPT>`, `<REPLY>`), conservando la clave y el tipo JSON del valor. Prohibido reordenar líneas, borrar registros sueltos, reformatear JSON, cambiar claves o inventar texto. Si se recorta por tamaño, se corta solo en límite de línea, desde el final, y se declara el criterio. |
| F4 — Redacción | Todo texto libre pasa por la misma redacción que usa Aether (`assistant::redact`, `src-tauri/src/assistant.rs:240`). El `README.md` de cada proveedor repite que el escaneo no demuestra ausencia de secretos. |
| F5 — Commiteado | Los fixtures viven en el repo y se leen desde disco en el test. Ningún test los genera, los descarga ni depende de `~` del desarrollador. |
| F6 — Test semántico | Afirma el resultado que importa: `session_id`, `project`, secuencia de `Kind`, `tool`, `call_id`, `status`. No basta con "no entró en pánico". |
| F7 — Test de forma | Afirma que el fixture **todavía contiene las claves que el parser lee**, y falla nombrando la clave ausente, la línea del fixture y la función de cada parser afectado (`módulo::función`, más el archivo). El `archivo:línea` del parser es orientativo y se actualiza en la misma unidad que mueva el código. |
| F8 — Sin red ni CLI | Correr la suite no requiere red, ni las CLIs instaladas, ni leer carpetas del usuario. El canario (§7) queda fuera de la suite y es la única pieza que lee carpetas reales. |
| F9 — Sin autoridad | Un fixture es dato no confiable. No autoriza permisos, no se usa para aprobar acciones ni para ejecutar comandos. |
| F10 — Discrepancia | Si un fixture revela que el parser está mal, se registra la discrepancia y se sigue. Arreglar el parser es otra unidad, con su propia revisión. |

### Cómo se aplica F10 en un commit

Una unidad nunca se commitea con la suite en rojo. Si una afirmación de F6 falla porque el parser está mal:

1. Se anota en el `README.md` del proveedor, sección **Discrepancias**: `D<n>`, qué espera el fixture, qué produce el parser, qué parser y qué función.
2. Esa afirmación concreta va en un test aparte con `#[ignore = "D<n>: <resumen>"]`. El resto del test semántico y el test de forma siguen activos.
3. La unidad que arregle el parser quita el `#[ignore]`; no lo hace esta.

No se ajusta la afirmación al comportamiento incorrecto para que pase: eso fijaría el bug como contrato.

### Notas de la revisión sobre F1–F10

- **F3** amplía la lista de operaciones permitidas con (c). Hacía falta: la recomendación de Q2 (sustituir texto personal por `<PROMPT>`/`<REPLY>`) contradecía la prohibición de "sintetizar texto". Ahora es una operación declarada en `provenance.json`, no una excepción tácita. El recorte queda restringido a límite de línea para que no aparezca una línea JSON partida que el fixture real no tenía.
- **F2** pide además declarar sustituciones y recorte, porque F3 ya los exigía pero no decía dónde.
- **F7** cambia "apuntar a `archivo:línea`" por "nombrar la función del parser": un número de línea fijado dentro de un `assert!` se queda viejo sin que ningún test lo note.
- **F8** aclara que el canario no forma parte de la suite.
- **F4**, **F10**: sin cambio de regla; se añade dónde está `redact` y cómo se materializa la discrepancia en un commit.

---

## 4. Línea base

Auditoría estática del 2026-11-28 sobre `16d9929`. **Confirmar cada ruta en el código antes de capturar**; esta tabla no es una prueba de ejecución.

| Proveedor | Parser(es) | Origen en disco | Tests actuales | Fixture hoy |
|---|---|---|---|---|
| Codex | `codex_watcher::Parser::parse` (`src-tauri/src/codex_watcher.rs:56`), `session_timeline::Parser::codex` (`src-tauri/src/session_timeline.rs:587`) | `~/.codex/sessions` | `src-tauri/tests/codex_activity.rs`, `src-tauri/src/session_timeline/tests.rs` | Ninguno. Sintético. |
| Antigravity (`agy`) | `agy_session::AgyParser` (`src-tauri/src/agy_session.rs:31`) | `~/.gemini/antigravity-cli/brain` | `src-tauri/tests/agy_*.rs` | Ninguno. |
| Pi / Gentle Shell | `pi_watcher`, `pi_session`, `session_timeline::Parser::pi` (`src-tauri/src/session_timeline.rs:548`) | `~/.gentle-shell/agent/sessions`, `gentle-agents/sessions` | `pi_watcher` inline, `src-tauri/src/agent_feed/worker_tests.rs` | Ninguno. |
| Claude Code | `native_transcript` (`src-tauri/src/native_transcript.rs`), `session_timeline::Parser::claude` (`src-tauri/src/session_timeline.rs:505`) | Transcripciones JSONL del proyecto (`~/.claude/projects`) | `src-tauri/tests/native_*.rs` | Ninguno. |
| OpenCode | `opencode_watcher`, `opencode_session`, `opencode_transcript` | API local / disco (verificar en U5) | `src-tauri/tests/opencode_*.rs` e inline | Ninguno. |

**Límites a respetar, no metas de producto.** Los parsers tienen cotas propias (`MAX_LINE`, `bounded()`, límites de texto retenido). Un fixture grande puede ser rechazado legítimamente: si eso ocurre, el test debe afirmar **el rechazo**, no relajar la cota.

**Modos de lectura.** Algunos parsers no emiten lo mismo al leer historia que en vivo: `codex_watcher::Parser::parse` solo emite eventos de herramienta con `live = true` (`src-tauri/src/codex_watcher.rs:97`). El test de cada unidad declara en qué modo alimenta el fixture y, si el parser tiene dos modos, cubre los dos.

---

## 5. Unidades

**Forma de una unidad.** U0 entrega solo la herramienta de captura. U1–U5 entregan, cada una en **un commit**: fixture(s) + `provenance.json` + `README.md` + `.gitattributes` + test semántico + test de forma. Nada más: ni cambios en parsers (F10), ni cambios en `AgentEvent`, ni cambios en el script de captura. Si una unidad descubre que el script no sirve para su proveedor, el arreglo del script va en un commit previo y separado, revisado antes de capturar.

**Secuencia dentro de U1–U5:** (1) confirmar las referencias de §4 para el proveedor; (2) la persona captura con el script (§6) y revisa el diff; (3) se escriben los tests contra el fixture ya capturado; (4) se commitea.

**Criterios comunes de aceptación (U1–U5).** Además de los propios de cada unidad:

- `provenance.json` completo según F2; el `README.md` del proveedor marca cada registro de §2 como capturado, "no emitido" o "no capturado" (con motivo).
- El fixture cabe en el presupuesto de §9 y el diff se revisó a mano buscando datos personales antes del commit.
- Prueba de mutación manual, no commiteada: borrar una clave leída por el parser en una copia local del fixture produce un test de forma rojo con el mensaje de §8. El resultado se pega en la descripción del PR.
- `node scripts/verify.mjs full` en verde, sin red y sin las CLIs en el `PATH` del test.
- Toda discrepancia sigue §3 "Cómo se aplica F10".

### U0 — Herramienta de captura

- **Entrega:** `scripts/capture-fixtures.mjs` según §6, con las raíces de origen de §4 para Codex, Antigravity, Pi y Claude Code. OpenCode queda como "no soportado todavía" hasta U5.
- **Tests:** tests de Node para las funciones puras del script (sustitución de rutas, marcadores de texto, recorte en límite de línea, cota de tamaño), con entradas en un directorio temporal, sin leer carpetas reales.
- **Criterio de aceptación:** el script no tiene modo de escritura fuera de `src-tauri/tests/fixtures/<proveedor>/`; con un proveedor desconocido o una raíz inexistente termina con un mensaje claro y sin crear archivos; los tests del script corren en `node scripts/verify.mjs quick` y en `npm test`. Las dos listas de tests de scripts son explícitas (`steps()` en `scripts/verify.mjs` y `"test"` en `package.json`), así que U0 añade su archivo de test a ambas; es el único cambio de U0 fuera del script y sus tests.
- **No incluye:** ningún fixture capturado ni ningún test de Rust.

### U1 — Codex (dos parsers)

- **Fixtures:** `src-tauri/tests/fixtures/codex/` con 1 sesión completa que incluya `session_meta`, `turn_context`, prompt, respuesta, razonamiento, `function_call`, `custom_tool_call`, salida OK, salida con error y cierre de turno.
- **Tests:** uno por parser (`codex_watcher`, `session_timeline`), leyendo el mismo fixture; `codex_watcher` en modo historia y en modo vivo (§4, modos de lectura).
- **Criterio de aceptación:** los dos parsers producen la misma sesión, el mismo proyecto y la misma secuencia de eventos sobre el mismo archivo, en lo que ambos modelan; el test de forma nombra `payload` y las funciones `codex_watcher::Parser::parse` y `session_timeline::Parser::codex`.
- **Hallazgo esperado:** si divergen, **no se unifican aquí** (F10). Se documenta como discrepancia y se decide después.

### U2 — Antigravity

- **Fixtures:** `src-tauri/tests/fixtures/agy/`, una sesión con planificador, herramienta y subagente.
- **Criterio de aceptación:** `AgyParser` obtiene el `session_id`, el `cwd` y el linaje del fixture real; el test de forma nombra las claves que lee `AgyParser`; el `README.md` deja dicho si existe o no un segundo parser de Antigravity (§1); los casos de archivo oculto (`hide`/`is_hidden`) siguen cubiertos por los tests existentes, que no se tocan.

### U3 — Pi / Gentle Shell

- **Fixtures:** `src-tauri/tests/fixtures/pi/`, una sesión con `toolCall`/`toolResult` y un fallo (`isError: true`).
- **Criterio de aceptación:** `pi_watcher` y `session_timeline::Parser::pi` coinciden en sesión, proyecto y secuencia de eventos sobre el mismo fixture; el fallo produce `Status::Error`; el caso de línea partida entre escrituras sigue cubierto por el test existente, que no se toca.

### U4 — Claude Code

- **Fixtures:** `src-tauri/tests/fixtures/claude/`, una transcripción con bloque de pensamiento, `tool_use`/`tool_result` y un subagente `agent-<id>`.
- **Criterio de aceptación:** `native_transcript` y `session_timeline::Parser::claude` coinciden en sesión y proyecto; el razonamiento se muestra solo cuando corresponde; `redacted_thinking`, firmas y contenido cifrado nunca se exponen (`native_transcript.rs` ya los omite; el test lo afirma sobre bytes reales); el linaje `agent-<id>` queda afirmado.

### U5 — OpenCode, canario y verificación

- **Fixtures:** `src-tauri/tests/fixtures/opencode/` si el formato es accesible sin la CLI; si no, el `README.md` declara "sin fixture posible" y explica por qué. Añadir OpenCode al script es un commit previo y separado (forma de una unidad).
- **Canario:** `scripts/fixture-canary.mjs` según §7, no ejecutado en CI ni en `verify.mjs`.
- **Criterio de aceptación:** los criterios comunes para OpenCode (o la declaración "sin fixture posible"); el canario, ejecutado a mano sobre una copia de un fixture con una clave borrada, informa la clave y el proveedor; la prueba de mutación de los cinco proveedores está registrada en sus PRs.

---

## 6. Procedimiento de captura

Script nuevo (U0): `scripts/capture-fixtures.mjs`, ejecutado **a mano por una persona**, nunca en CI ni desde un agente.

Especificación:

1. Recibe un proveedor y, opcionalmente, el archivo de sesión a capturar: `node scripts/capture-fixtures.mjs codex [--file <ruta>]`.
2. Localiza la raíz de origen con la tabla de §4. Si no existe, termina con un mensaje claro (no crea nada).
3. Sin `--file`, propone la sesión más reciente **ya cerrada** (no la que se está escribiendo) y pide confirmación. Cota por captura: **3 archivos y 400 líneas por archivo**, y como máximo el presupuesto por proveedor de §9; lo que ocurra primero. El recorte cumple F3.
4. Sustituye rutas: el home del usuario → `<HOME>`, el directorio temporal → `<SCRATCH>`, la raíz del proyecto capturado → `<PROJECT>`. Reconoce las grafías habituales en Windows (`C:\\Users\\…` escapado en JSON, `C:/Users/…`, `/c/Users/…`) y conserva la forma de las rutas (barras, unidades) para no alterar el parseo. Ver Q6.
5. Pasa el texto por la misma redacción que usa Aether (`assistant::redact`; si no es invocable desde Node, se replica la lista de patrones en el script **y se anota la duplicación** en el `README.md` del proveedor).
6. Escribe el `.jsonl`, un `provenance.json` y actualiza el `README.md` del proveedor con: versión de la CLI, fecha, SO y comando.
7. Imprime un resumen: qué capturó, cuántas líneas, qué sustituyó, cuántos bytes descartó por límite y **qué registros de §2 están presentes y cuáles faltan**.

Reglas duras:

- **No modifica** nada del origen: no borra, no mueve, no toca configuración de las CLIs.
- **No lee** credenciales, `.env`, keyrings ni historiales de shell.
- **Solo escribe** en `src-tauri/tests/fixtures/<proveedor>/`.
- El diff se revisa **antes** de commitear: un fixture con datos personales se recaptura, no se "limpia a mano".

---

## 7. Canario (U5)

`scripts/fixture-canary.mjs` compara **las claves** del archivo vivo más reciente de cada proveedor contra las claves del fixture commiteado. Se elige un script de Node y no un test `#[ignore]` porque lee carpetas del usuario y F8 deja eso fuera de la suite de Rust.

- No corre en CI ni en `verify.mjs`.
- Se ejecuta a mano: una vez por semana, o cuando el radar "se vea raro".
- No afirma valores, solo forma: su trabajo es avisar **antes** de que el radar se quede mudo, no sustituir a los tests.
- Si un proveedor no está instalado, lo informa y sigue con el resto; no es un fallo.

---

## 8. Diagnóstico: el entregable real

El valor de este plan no es el test, es el mensaje de fallo. Debe verse así:

```
Codex cambió su formato: falta la clave `payload`
  fixture: src-tauri/tests/fixtures/codex/codex-<ver>-<fecha>.jsonl, línea 1
  parser:  codex_watcher::Parser::parse (src-tauri/src/codex_watcher.rs)
  parser:  session_timeline::Parser::codex (src-tauri/src/session_timeline.rs)
  capturado con: codex <ver> el <fecha>
  recapturar:    node scripts/capture-fixtures.mjs codex
```

Regla de estilo para estos tests: **el `assert!` lleva el diagnóstico dentro**, no solo la condición. Un `assert!(x)` sin mensaje es un test incompleto en este plan.

---

## 9. Fuera de alcance y presupuesto

- **No** refactorizar ni unificar los parsers de Codex en estas unidades (decisión aparte, documento aparte).
- **No** arreglar parsers dentro de U0–U5 (F10).
- **No** añadir dependencias nuevas de Rust ni de Node.
- **No** más de 256 KiB de fixtures por proveedor (suma de sus archivos), ni capturas de sesiones completas de horas. Presupuesto total: 1,5 MB (§12).
- **No** capturar sesiones con secretos "porque son más realistas".
- **No** hacer que la suite dependa de tener las CLIs instaladas.
- **No** tocar el formato de eventos (`AgentEvent`): el fixture se adapta al modelo, no al revés.

---

## 10. Verificación

`cargo test` directo falla decenas de tests en Windows si `TEMP` queda dentro de `AppData`; `scripts/verify.mjs` redirige `TEMP` antes de lanzar cargo. Por eso los comandos pasan por el script.

```powershell
# Solo el test de Rust del proveedor tocado: los argumentos tras -- van a cargo test
# (los pasos de aether-worktrees y npm test de full se ejecutan igual)
node scripts/verify.mjs full -- --test codex_activity

# Comprobación rápida mientras se trabaja: compila los tests de Rust, no los ejecuta,
# y corre los tests de los scripts de Node (incluidos los de U0)
node scripts/verify.mjs quick

# Antes de cerrar la unidad: ejecuta la suite completa (lo que corre CI)
node scripts/verify.mjs full
```

Debe pasar sin red, sin CLIs instaladas y sin leer carpetas del usuario.

---

## 11. Preguntas abiertas (decidir antes de U0)

| # | Pregunta | Recomendación |
|---|---|---|
| Q1 | ¿Dónde viven los fixtures? | `src-tauri/tests/fixtures/<proveedor>/`, junto a `agent_digest`: son entrada de tests de integración, no datos del producto. |
| Q2 | ¿Cuánto texto real se conserva? | Conservar estructura y valores no personales (ids, tipos, rutas normalizadas). Sustituir texto libre con datos personales por `<PROMPT>`/`<REPLY>` (F3 c) y declararlo en `provenance.json`. El realismo que importa es el de las claves, no el de las frases. |
| Q3 | ¿Qué versión de CLI es "soportada"? | Definirlo en un `SUPPORT.md` aparte. Este plan no decide versiones; solo deja el mecanismo para detectar el cambio. |
| Q4 | ¿Un fixture por versión o se reemplaza? | Reemplazar, salvo que el parser deba aceptar dos versiones a la vez; en ese caso, conviven con nombre versionado. |
| Q5 | ¿El canario entra en `verify.mjs`? | No. Manual. Un canario que corre solo se convierte en ruido cuando la CLI no está instalada. |
| Q6 | ¿Los marcadores de ruta rompen la derivación de proyecto? | Comprobar en U0, leyendo cómo cada parser pasa de `cwd` a proyecto, si exige una ruta absoluta o usa su último segmento. Si la exige, el marcador conserva el prefijo absoluto (por ejemplo `C:\Users\<USER>\<PROJECT>`) en lugar de sustituir la ruta entera. Se decide una vez, en U0, y vale para los cinco. |

---

## 12. Criterio de éxito

1. Un cambio de formato en cualquiera de los cinco proveedores produce un test rojo que nombra la clave y el parser, en menos de 5 minutos de diagnóstico.
2. Recapturar un proveedor cuesta menos de 30 minutos.
3. La suite sigue sin red, sin CLIs y sin depender de la máquina del desarrollador.
4. Los fixtures caben en el repo: presupuesto total sugerido, **1,5 MB** (256 KiB por proveedor como máximo, §9).

Si al terminar U5 ninguna de estas cuatro se cumple, el plan falló, no el código.
