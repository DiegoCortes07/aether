# Brief de mantenimiento para un agente

> Prompt de traspaso, autocontenido, para que un agente (Claude Code, Codex, OpenCode o Gentle Shell) investigue e implemente la reducción de deuda de Aether. Contexto verificado contra el repo el 2026-12-05.

**Cómo usarlo**

- Pega el bloque de abajo completo como primer mensaje del agente.
- Si quieres limitar el alcance, añade al final: `Implementa solo hasta WU-04` (o la unidad que elijas).
- Las puertas de aprobación impiden que el agente renombre el proyecto, reformatee 232.000 líneas o borre tests sin permiso.

---

````markdown
# MISIÓN

Trabajas en el repositorio Aether, en `C:\Users\diego\Aether` (Windows, PowerShell).
Tu objetivo es reducir el coste de mantenimiento en dos frentes y dejar el repo mejor de como lo encontraste, **sin cambiar comportamiento observable**:

1. **Transports de proveedor**: hoy hay tres transports HTTP/SSE y tres CLI/ACP que repiten el mismo esqueleto, y la identidad de motor se resuelve con strings en ~30 sitios. Quiero que añadir un proveedor sea una variante de enum + un códec + una fila de tabla + pasar una suite de conformidad.
2. **Suite de tests**: 5.893 tests sin tiers, sin presupuesto de tiempo, sin harness compartido y con dobles de test duplicados en ~20 módulos. Quiero tests con señal medible, gate rápido y e2e fuera del gate.

Trabaja de forma incremental, verificando en cada paso. No hagas un big-bang.

---

# CONTEXTO VERIFICADO (2026-12-05)

Trátalo como punto de partida, no como verdad eterna: vuelve a medir antes de actuar y, si algo difiere, actualiza el baseline y sigue.

## Stack y tamaño
- Rust edición 2021. Crate `agent-radar` v1.0.1 en `src-tauri/`. TUI con ratatui 0.30 + crossterm 0.29.
- 645 archivos `.rs`, ~232.600 líneas, ~13,8 MB.
- Sin `[dev-dependencies]` en `src-tauri/Cargo.toml`. Sin workspace raíz. Sin `cargo-nextest`.
- `package.json` declara `license: ISC`, pero **no existe archivo LICENSE**; `Cargo.toml` no declara licencia.
- CI en `.github/workflows/ci.yml`: `cargo test` en Windows (timeout 45 min) y Linux (60 min), más `npm test`. Sin sharding, sin JUnit, sin presupuesto de tiempo.

## Estado de compilación (medido)
- `cargo check --manifest-path src-tauri\Cargo.toml` termina en ~47 s con **24 warnings**, de los cuales 19 son `never used`.
- Lista exacta de warnings a resolver (verifica con `cargo check` antes de tocar):
  - `src\aether\pipeline\coordinator.rs:156` variable `epoch` sin usar
  - `src\native_transcript.rs:456,458` `PrefixHash` más privado que campos `pub(crate)`
  - `src\aether.rs:513` `launch_note`; `:1537` `with_checkpoints`
  - `src\aether\dispatch\models.rs:260` `advise`
  - `src\aether\prefetch.rs:191` `terminal_seed`
  - `src\aether\console_queue.rs:67` `try_iter`
  - `src\aether\launch_selection.rs:487` `text`
  - `src\aether\project_state\adapter.rs:197` variante `None`
  - `src\assistant\lookups\local.rs:301` `len`
  - `src\assistant\engine.rs:336` `set_reviewer`
  - `src\assistant\api.rs:17` `from_key_target`, `configure`
  - `src\tui\chat.rs:381` `from_history`; `:1594` `total_rows`
  - `src\tui\chat\panel.rs:112` `direct_api`; `:269` `current_turns`; `:582` `observe_host`, `has_direct_api_model`, `submit`, `note_done`
  - `src\tui\chat\panel\conversation.rs:207` `show_current`
  - `src\tui\commands.rs:198` `for_line_with`, `for_line_with_hints`
  - `src\tui\hud.rs:281` `status_bar`
  - `src\tui\keys.rs:1502` `take_secret`
  - `src\tui\quota.rs:181` `text`

## Arquitectura actual del asistente (NO la reinventes)
- **Un solo bucle de agente**: `MAX_STEPS` y `MAX_CALLS_PER_STEP` en `src-tauri/src/aether.rs`.
- **Un solo contrato**: `trait Provider` en `src-tauri/src/assistant.rs` (`name`, `model`, `readiness`, `with_model`, `effort`, `with_effort`, `run`, `run_streaming`).
- **Un solo router**: `EngineSnapshot` en `src-tauri/src/assistant/engine.rs` (90 KB, incluye 57 tests).
- **Proveedores** (son transports, no bucles):
  - HTTP + SSE: `assistant_deepseek.rs` (56 KB), `assistant_openai_api.rs`, `assistant_anthropic_api.rs`.
  - CLI/ACP: `assistant_agy.rs` (ACP por stdio), `assistant_claude.rs`, `assistant_codex.rs`, `assistant_opencode.rs`.
- **Catálogo estático de modelos**: `src-tauri/src/assistant/models.rs`, con `verified`, `source` y fecha ("refrescado 2026-11-14"). `assistant/api.rs` ya tiene un `enum Engine` para las APIs directas: ese es el patrón a generalizar.

## Deuda estructural medida
- `src-tauri/src/aether.rs`: 5.265 líneas.
- `src-tauri/src/aether/tests.rs`: 7.183 líneas / 335 tests.
- `src-tauri/src/tui.rs`: 4.029 líneas.
- `src-tauri/src/tui/tests.rs`: 6.622 líneas / 305 tests.
- `src-tauri/src/aether/dispatch/tools_tests.rs`: 3.215 líneas / 150 tests.
- 222 archivos con `#[cfg(test)]`, 79 archivos `*_tests.rs`, 15 archivos en `src-tauri/tests/`.
- 34 `#[ignore]` sin política visible.
- Dobles de test duplicados: servidores `tiny_http` en `assistant_deepseek`, `assistant_openai_api`, `assistant_anthropic_api`; `Fake`/`Counting`/`Held`/`PausedNative` repartidos por ~20 módulos.
- 70 documentos en `docs/`, ~13.000 líneas, 11 marcados como históricos.

## Repo y higiene
- 1.312 commits, 226 ramas, esencialmente un autor. Autoría muy asistida por IA.
- Archivos scratch en raíz no rastreados (`compile2.log`, `LatMon.Report.2026.12.03-13.09.00`).
- `.gitignore` ya ignora `target/`, `.tmp/`, `reports/`, `odd/`, `design/`, `research_notes/`.
- Existe `.codegraph/` indexado.

---

# REGLAS DURAS (obligatorias)

1. **Un cambio de comportamiento por PR.** Los refactors deben ser observacionalmente equivalentes. Si descubres un bug, no lo arregles dentro del refactor: ábrelo aparte con un test que lo demuestre.
2. **Unidad de trabajo ≤ 400 líneas de autoría.** Si algo es mayor, justifícalo en el commit y divide en PRs encadenados.
3. **Código + test + doc en el mismo commit/PR.** Nunca separar el test de lo que protege.
4. **No toques CI para saltarte tests.** No añadas `#[ignore]` nuevos sin motivo y referencia a issue.
5. **No añadas dependencias de producción.** `dev-dependencies` solo si aportan mucho y lo justificas (`cargo-nextest`, `proptest`, `insta`, `cargo-mutants` como herramienta externa). Nada que viaje al binario.
6. **Usa CodeGraph antes de explorar.** Llama a `codegraph_explore` con la pregunta o los nombres de símbolos antes de hacer `grep`/`Read` masivo. Si no está disponible, usa `rg`/`Read` y explica la caída. Nunca ejecutes `codegraph init`, `uninstall`, `upgrade` ni `uninit`. Antes de lecturas por CLI, `codegraph sync -q C:\Users\diego\Aether`.
7. **Worktrees**: si creas uno, que viva en `<padre-del-repo>/<repo>-worktrees/<nombre>`, nunca en `%TEMP%` ni `/tmp`, y con su propio `.codegraph/`. No copies ni enlaces índices de otro checkout.
8. **Verifica localmente antes de declarar "hecho"**: compila y ejecuta los comandos exactos de la sección VERIFICACIÓN.
9. **No borres tests sin declarar el invariante que protegían.** Si no puedes nombrar el comportamiento irreversible que cubrían, fusiónalo o bórralo, pero dilo explícitamente en el PR.
10. **No mezcles un rename masivo con un refactor.** Van en PRs distintos.
11. **Si un test falla y no entiendes por qué, para y reporta.** No lo ajustes para que pase.
12. **Documenta decisiones**, no solo cambios. Cada unidad deja una entrada breve en `docs/perf/maintenance-log.md` (créalo): qué, por qué, métricas antes/después.
13. **Idioma**: código, comentarios, tests y commits en inglés (es la convención del repo). Documentos de usuario pueden ir en español. El log de mantenimiento puede ir en español.
14. **Shell**: PowerShell. Usa `--manifest-path src-tauri\Cargo.toml`; no asumas workspace raíz.

---

# PUERTAS DE APROBACIÓN

Pide confirmación al usuario **solo** antes de:
- Renombrar crate/carpeta/DB/variables de entorno (`src-tauri`, `agent-radar`, `radar_memory.db`, `AGENT_RADAR_*`).
- Reformatear masivamente con `rustfmt` (genera un diff enorme).
- Borrar o fusionar archivos de test completos.
- Añadir cualquier `dev-dependency`.
- Cambiar comportamiento observable (mensajes, códigos de error, orden de fallback, prompts).

Todo lo demás, ejecútalo por defecto eligiendo la opción que preserve comportamiento y anótalo en el log.

---

# VERIFICACIÓN (comandos base)

Ejecuta y guarda salida en `.tmp/` (ignorado por git):

```powershell
# Compilación con warnings
cargo check --manifest-path src-tauri\Cargo.toml --message-format short 2>&1 |
  Tee-Object -FilePath .tmp\check.txt

# Tests del crate principal (puede tardar; usa timeout amplio)
cargo test --manifest-path src-tauri\Cargo.toml 2>&1 |
  Tee-Object -FilePath .tmp\test.txt

# Tests del crate de worktrees
cargo test --manifest-path crates\aether-worktrees\Cargo.toml

# Tests de scripts
npm test

# Formato (solo tras el PR de rustfmt)
cargo fmt --manifest-path src-tauri\Cargo.toml --check
```

Instala `cargo-nextest` para medir y ejecutar por tier:

```powershell
cargo install cargo-nextest --locked
cargo nextest list --manifest-path src-tauri\Cargo.toml
cargo nextest run  --manifest-path src-tauri\Cargo.toml --no-fail-fast
```

`cargo test` en Windows y Linux debe seguir verde al final de cada unidad. Si una unidad toca código `#[cfg(windows)]` o `#[cfg(unix)]`, dilo: solo puedes verificar tu plataforma localmente y el CI cubrirá la otra.

---

# FASE 0 — BASELINE (0,5 día)

## WU-00 · Medir antes de tocar
**Objetivo:** tener números reproducibles y un documento base.

Pasos:
1. Ejecuta los comandos de VERIFICACIÓN y guarda salidas.
2. Instala/usa `cargo-nextest` y obtén:
   - número de tests,
   - top 50 tests por duración,
   - duración total.
3. Cuenta: warnings, `#[ignore]`, archivos `*_tests.rs`, líneas por archivo (P50/P95/máx), tests por archivo.
4. Crea `docs/perf/maintenance-baseline.md` con:
   - fecha, commit, comandos exactos,
   - tabla de métricas,
   - top 20 archivos más grandes,
   - top 50 tests más lentos,
   - lista de warnings con archivo:línea,
   - riesgos observados.
5. Crea `docs/perf/maintenance-log.md` con el formato de reporte de abajo.

**Aceptación:** el documento existe, los comandos son reproducibles y las cifras coinciden con una segunda ejecución.

**Reporta y espera confirmación breve antes de seguir.**

---

# FASE 1 — QUICK WINS (2–3 días)

Objetivo: quitar ruido barato antes de refactors grandes.

## WU-01 · Licencia y metadatos
- Añade `LICENSE` con el texto ISC (coherente con `package.json`).
- Añade `license = "ISC"` en `src-tauri/Cargo.toml` y en `crates/aether-worktrees/Cargo.toml`.
- Verifica coherencia con `package.json`.
- Borra/ignora los scratch de raíz (`compile2.log`, `LatMon.Report.*`) sin tocar `.gitignore` salvo que falte el patrón.

**Aceptación:** `cargo metadata` no se queja; no hay archivos scratch rastreados.

## WU-02 · Cero warnings
- Resuelve los 24 warnings. Para cada `never used`: **cablea o borra**. No pongas `#[allow(dead_code)]` salvo que el ítem sea usado solo en `cfg(test)`/eval; en ese caso, anota por qué.
- Arregla la visibilidad de `PrefixHash` (`native_transcript.rs`).
- En CI, añade un job/paso `cargo check --manifest-path src-tauri\Cargo.toml -- -D warnings` para lib y bins (no necesariamente para tests en el primer paso).
- Verifica que `cargo check` y `cargo test` siguen verdes.

**Aceptación:** 0 warnings; CI falla si reaparecen.

## WU-03 · Acelerar el perfil de test
- Prueba en `src-tauri/Cargo.toml`:

```toml
[profile.test]
opt-level = 1
debug = 0

[profile.test.package."*"]
opt-level = 2
```

- Mide `cargo nextest run` antes y después (misma máquina, misma carga aproximada).
- Si mejora ≥ 20 % sin fallos nuevos, consérvalo. Si no, revierte y documenta.

**Aceptación:** métrica antes/después en el log; decisión justificada.

## WU-04 · `enum Engine`
**Objetivo:** eliminar la identidad por strings y los brazos `_ =>` del router.

Pasos:
1. Generaliza el patrón de `assistant/api.rs::Engine` a todos los motores:

```rust
pub enum Engine {
    Deepseek, Agy, Claude, OpenAi, AnthropicApi, OpenAiApi,
}
```

2. Implementa `id() -> &'static str`, `from_id()`, `display_name()` y lo que haga falta.
3. Cambia `Provider::name()`, `EngineSnapshot`, `EngineUse`, `limits_for`, `provider_for`, `order`, `engine_info`, `set_*` y `aether.rs` para usar `Engine`.
4. Elimina los `matches!(engine, "claude" | ...)` y los `_ => "Motor desconocido"`.
5. No cambies mensajes de error ni orden de fallback. Los ids externos siguen siendo `"deepseek"`, `"agy"`, `"claude"`, `"openai"`, `"anthropic-api"`, `"openai-api"`.
6. Añade un test de que cada variante tiene `id` estable y `from_id(id()) == Some(variant)`.

**Aceptación:**
- `rg '"deepseek"' src-tauri\src\assistant\engine.rs` es ~0 (solo tests si acaso).
- Añadir una variante produce errores de compilación en todos los sitios a tocar.
- Todos los tests de `engine.rs` y `aether` siguen pasando sin cambios de expectativas.

**Puerta:** reporta y espera confirmación antes de la fase 2.

---

# FASE 2 — TRANSPORTS DE PROVEEDOR (2–3 semanas)

Objetivo: un `send` HTTP/SSE, un runner CLI/ACP, una tabla de proveedores, una suite de conformidad.

**Orden obligatorio:** primero el testkit y la suite de conformidad; después migrar proveedores de uno en uno, empezando por el más pequeño. Así cada migración se valida contra el contrato, no contra mocks nuevos.

## WU-05 · `testkit` HTTP
- Crea `src-tauri/src/testkit/` bajo `#[cfg(test)]` (o `#[cfg(any(test, feature = "testkit"))]` si lo necesitas desde integración).
- Extrae **un** servidor HTTP SSE falso de los tres existentes:
  - respuestas guionizadas,
  - registro de método/URL/headers/body,
  - respuesta chunked con corte a mitad de codepoint,
  - redirect 302, non-200, `[DONE]` duplicado,
  - cierre del servidor en `Drop`.
- Migra `assistant_openai_api/tests.rs` para usarlo. No cambies asserts.

**Aceptación:** el testkit pasa sus propios tests; OpenAI API sigue verde usando el testkit; no queda `tiny_http` en ese módulo de tests.

## WU-06 · `assistant/http.rs` (transport HTTP/SSE único)
Diseño objetivo (ajusta nombres si el repo pide otra cosa):

```rust
pub(crate) struct HttpRequest<'a> {
    pub endpoint: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: String,
}

pub(crate) fn post_json_stream(
    req: HttpRequest<'_>,
    limits: &Limits,
    stop: &AtomicBool,
    on_event: &mut dyn FnMut(SseEvent<'_>, &mut SseAcc) -> Result<(), AssistantError>,
) -> Result<ProviderReply, AssistantError>;
```

Debe cubrir, en un solo sitio:
- `ureq::AgentBuilder::new().redirects(0).timeout(...).user_agent("aether-radar")`;
- mapeo status → `AssistantError` con **redacción** (nunca filtrar la clave ni el body);
- cancelación (`AtomicBool`) antes de enviar y durante la lectura;
- framing SSE con cortes a mitad de UTF-8, `data:` multilínea, `[DONE]`;
- cap de bytes de entrada/salida;
- acumulación de `usage` (solo el último snapshot);
- timeout.

Cada proveedor conserva solo:
- constructor y `readiness`,
- constructor del body,
- decodificador de eventos,
- finalizador del `ProviderReply`.

Migra en este orden, un PR cada uno, con tests verdes en cada paso:
1. `assistant_openai_api.rs` (el más pequeño).
2. `assistant_anthropic_api.rs`.
3. `assistant_deepseek.rs` (conserva `thinking`, `reasoning_effort`, `response_format` bajo `JSON_MODE_MAX_PROMPT`, precios de caché y `assistant_deepseek/sse.rs` si aporta; si el SSE compartido lo cubre, elimina el duplicado).

**Técnica de seguridad para el refactor:** antes de migrar, captura fixtures de los request bodies actuales y de secuencias SSE reales (sin claves) y añade tests de paridad: el nuevo transport debe producir el mismo body byte a byte y el mismo `ProviderReply` para la misma secuencia. Si hay diferencia, es un bug del refactor.

**Aceptación por proveedor:**
- Una sola implementación de `send`/`consume` en el repo (cuenta con `rg`).
- Sin `tiny_http` en tests del proveedor.
- Fixtures de paridad pasan.
- Tests de redirect, non-200, corte UTF-8, `[DONE]` duplicado, abort y oversize pasan.

## WU-07 · `assistant/cli.rs` (runner CLI/ACP único)
Extrae el esqueleto común de `assistant_codex`, `assistant_claude`, `assistant_agy` (y `assistant_opencode` si encaja):
- comprobación de `input_bytes` **antes** de arrancar,
- spawn con Job Object (Windows) / grupo de procesos (`setsid`/`process_group(0)`) en Linux,
- lectura de stdout con framing por líneas,
- cancelación y timeout con kill del grupo,
- límite de salida,
- `ProviderReply` con el modelo real.

Migra primero `assistant_codex.rs` (el más simple), luego `assistant_claude.rs`, luego `assistant_agy.rs` (ACP, el más delicado).

**Aceptación:**
- Un solo helper de spawn/kill reutilizado (cuenta con `rg`).
- Tests de: input oversize no arranca proceso, cancelación mata el grupo, timeout mata el grupo, proceso hijo no sobrevive al padre.
- `assistant_agy` conserva ACP y su manejo de `ensure_agent_file`.

## WU-08 · Tabla de proveedores
Crea una tabla declarativa (puede vivir en `assistant/models.rs` o en `assistant/providers.rs`) con:

```rust
struct ProviderSpec {
    engine: Engine,
    transport: Transport,          // Http | Cli | Acp
    endpoint: Option<&'static str>,
    default_model: &'static str,
    key_env: Option<&'static str>,
    model_env: Option<&'static str>,
    supports_tools: bool,
}
```

- El router y la UI leen de aquí; no hay `set_*` nuevos.
- Añade un test que verifique que toda variante de `Engine` tiene exactamente una fila y que los `id` son únicos.

**Aceptación:** `Engine` y `ProviderSpec` están 1:1; añadir un motor sin fila falla en test.

## WU-09 · Suite de conformidad de proveedores
Una suite parametrizada que **todo** `Provider` debe pasar, contra el testkit HTTP y un CLI falso:
- no sigue redirects,
- non-200 se redacta,
- SSE partido a mitad de codepoint,
- `[DONE]` duplicado invalida,
- abort antes de enviar ⇒ 0 requests,
- oversize no arranca proceso,
- timeout mata el hijo/grupo,
- `usage` solo del último snapshot,
- `readiness` no expone la clave.

Elimina los tests duplicados que la suite cubra, dejando solo los específicos del códec.

**Aceptación:** cada proveedor declara qué suite corre; los tests duplicados borrados se listan en el PR con el invariante que ahora cubre la suite.

## WU-10 · Frescura del catálogo de modelos
- Añade `AETHER_MODELS_MAX_AGE_DAYS` (por defecto 90).
- Aviso en `/model` y en el header cuando el catálogo esté viejo.
- Test que falla si una entrada no tiene `source` o fecha parseable.

**Aceptación:** el aviso aparece con un catálogo simulado viejo; no cambia nada con el catálogo actual.

## WU-10b · Spike e integración MCP nativo para AGY (`agy acp`)
**Objetivo:** evaluar e integrar herramientas nativas por MCP para `agy` (hoy queda en el sobre JSON), reutilizando el runner común de `WU-07` y el puente MCP del turno (`feat/aether-mcp-native`). El detalle completo de preguntas y criterios está en `docs/agy-native-mcp-brief.md`.

1. **Spike (máx. ~0,5 día, sin tocar producción):** probar contra `agy acp` real `agentCapabilities.mcpCapabilities`, `mcpServers` por sesión en `session/new` (stdio vs HTTP local con token, como ya hace `pi-antigravity-bridge`), visibilidad de herramientas bajo el agente restringido (`tools: []`, `inheritMcp: false`) sin reactivar herramientas integradas de AGY, `session/request_permission`, `session/cancel` y `usage`. Entregable: `docs/perf/agy-mcp-spike.md` con veredicto **GO / NO-GO**.
2. **Integración (solo con GO):** implementar `AgyNativeRunner` sobre `WU-07`, cablear `"agy"` en `native_engine()` como **opt-in** (no entra en el valor por defecto), garantizar fallo cerrado ante herramientas integradas de AGY y `/native off` byte a byte idéntico, mantener paridad contable con el sobre de AGY, y correr `eval_live` (`AETHER_EVAL_NATIVE=1 AETHER_EVAL_ENGINE=agy`) con calificación a ciegas en `docs/perf/agy-native-eval.md`.

**Aceptación:** veredicto documentado en `docs/perf/agy-mcp-spike.md`; si es NO-GO, `agy` sigue en el sobre y se cierra con el informe; si es GO, `agy` funciona con `/native on`, todas las pruebas de seguridad fallan cerradas y el verificador independiente aprueba.

## WU-10c · Reactivar y verificar cuotas de AGY (`agy usage`)
**Contexto:** `src-tauri/src/agy_usage.rs` ya tiene implementados `parse`, `collect` (`agy usage`) y `spawn`, pero está apagado con `pub const ENABLED: bool = false;` (L106) porque se sospechaba que en Windows abría una ventana de consola en negro (como ocurría al pasar `/usage` por stdin al `agy` interactivo).

Pasos:
1. Revisar `agy_usage::command()` en Windows: preferir el ejecutable `agy` resuelto directamente (como `find_agy` en `assistant_agy.rs`, pasando por `cmd.exe` solo si es `.cmd`) bajo `opencode_process::run` (`CREATE_NO_WINDOW` / Job Object).
2. Probar en Windows real (≥ 10 ejecuciones seguidas con `aether-tui` abierto) que `agy usage` no abre ninguna ventana de consola visible ni roba foco.
3. Si no abre consola: activar `ENABLED = true`, verificar que las ventanas de cuota de AGY se muestran correctamente en la TUI y añadir/actualizar tests del comando y del parseo. Si algún proceso hijo sigue abriendo ventana, parar y reportar qué binario la provoca.

**Aceptación:** 0 ventanas de consola al sondear `agy usage` en Windows; cuotas visibles en la TUI cuando `agy` está autenticado; tests de `agy_usage` verdes.

**Puerta:** reporta el resultado de la fase 2 con métricas antes/después (líneas por proveedor, nº de `send`/`consume`, tests duplicados eliminados).

---

# FASE 3 — TESTS CON SEÑAL (2–3 semanas, paralelizable tras WU-05)

## WU-11 · Política de tiers
Crea `docs/testing.md`:

| Tier | Contenido | Gate |
|---|---|---|
| `unit` | política pura, parsers, guards, `valid_model`, envelope | cada PR, < 3 min |
| `contract` | conformidad de proveedores, IPC, capacidades, SSE | cada PR, < 10 min |
| `e2e` | ConPTY/pty real, observer headless, CLIs reales, eval live | nightly/manual |

Define cómo se ejecuta cada tier (`--features`, variables de entorno o `nextest` filtersets) y prohíbe que e2e corra en el gate por defecto.

**Aceptación:** un comando documentado por tier; el gate de PR no ejecuta e2e.

## WU-12 · Sacar e2e del gate
- Identifica los tests que levantan PTY, observer headless, procesos reales o eval live.
- Márcalos con un filtro/feature (`#[cfg(feature = "e2e")]` o `#[ignore = "e2e: ..."]` con job nightly).
- No borres cobertura: muévela a nightly.
- Añade un job nightly en CI que los ejecute en Windows y Linux.

**Aceptación:** `cargo nextest run` del gate baja de forma medible; nightly ejecuta los e2e.

## WU-13 · `testkit` completo
Extrae y unifica:
- `testkit::tmp` (directorio temporal con limpieza),
- `testkit::provider` (`Fake`, `Counting`, `Held`, `PausedNative`),
- `testkit::pty`,
- `testkit::git` (repo desechable con commits controlados).

Regla: ningún módulo define su propio doble de test. Migra por tandas; cada tanda con tests verdes.

**Aceptación:** `rg 'struct (Fake|Counting|Held|PausedNative)' src-tauri\src` devuelve solo el testkit; el resto compila.

## WU-14 · Partir los dos gigantes de test
- `aether/tests.rs` (7.183 líneas) → una carpeta por área (`aether/tests/prefetch.rs`, `aether/tests/dispatch.rs`, …) junto al módulo que prueban.
- `tui/tests.rs` (6.622 líneas) → ídem.
- Sin cambiar asserts; solo mover y ajustar `mod`.
- Un PR por archivo gigante.

**Aceptación:** ningún archivo de test supera ~1.500 líneas; el conteo de tests es el mismo antes/después.

## WU-15 · Colapsar permutaciones en tablas
- Localiza grupos de tests que solo cambian un parámetro.
- Conviértelos en un test table-driven con nombre de caso en el assert.
- No reduzcas casos; reduce funciones.
- Hazlo por módulo, con tests verdes.

**Aceptación:** menos funciones, mismos o más casos cubiertos, tiempo de suite igual o menor.

## WU-16 · CI: nextest, sharding, JUnit, presupuesto
- Usa `cargo-nextest` con perfil `ci`.
- Particiona Linux en 3–4 jobs (`--partition count:i/4`); Windows uno.
- Salida JUnit como artefacto.
- `--no-fail-fast`.
- Presupuesto: si el gate supera 15 min, falla o emite aviso (elige y documenta).
- Política de flaky: `#[ignore = "flaky: motivo #issue"]` + job semanal que ejecute ignorados.

**Aceptación:** gate ≤ 15 min en Linux; todos los fallos visibles en una ejecución; artefacto JUnit descargable.

## WU-17 · Mutation testing en módulos críticos
- Configura `cargo-mutants` (herramienta, no dependencia) para:
  `assistant/policy.rs`, `aether/push_safety.rs`, guards de rutas, `aether/protocol.rs`, `platform_paths.rs`.
- Ejecución semanal en CI o manual documentada.
- Objetivo: mutantes supervivientes < 10 % en esos módulos.
- Los supervivientes se convierten en tests nuevos, no en `#[ignore]`.

**Aceptación:** informe de mutantes en el log; primeros tests añadidos a partir de supervivientes reales.

## WU-18 · Declarar invariantes
- Añade a cada `*_tests.rs` una primera línea: `// Protege: <comportamiento irreversible>`.
- Donde no puedas nombrarlo, marca el archivo para fusión/borrado y propónlo en el PR.

**Aceptación:** el 100 % de los `*_tests.rs` tiene la línea; hay una lista de candidatos a poda revisada por el usuario.

---

# FASE 4 — ESTRUCTURA (después de fase 2 y 3; PRs separados)

## WU-19 · Partir `aether.rs`
- Extrae por feature a módulos de 800–1.200 líneas (`aether/turn.rs`, `aether/prompt.rs`, etc.).
- Sin cambio de comportamiento; tests existentes como red.
- Un PR por extracción.

## WU-20 · Partir `tui.rs` y `assistant/engine.rs`
- Mismo criterio. `engine.rs` separa router, snapshot y tests.

## WU-21 · Rename del proyecto (requiere aprobación)
- `src-tauri` → `crates/aether` (o el nombre acordado), crate `agent-radar` → `aether`.
- Mantén compatibilidad: variables `AGENT_RADAR_*` se siguen leyendo; `radar_memory.db` se migra a `aether.db` si el nuevo no existe.
- Actualiza README, CI, scripts npm y docs.
- Un solo PR, sin refactors mezclados.

## WU-22 · ADRs y contribución
- `CONTRIBUTING.md` con flujo, tiers de test, comandos y reglas de PR.
- `docs/adr/` con 10 decisiones: bucle único, `Provider`, router, SQLite, worktrees, seguridad de push, tiers de test, transports compartidos, autonomía, plataforma.
- README por módulo crítico (`aether/`, `terminal/`, `observer/`).

## WU-23 · `rustfmt` (requiere aprobación)
- Añade `rustfmt.toml` y ejecuta `cargo fmt` en **un commit dedicado**.
- Añade ese commit a `.git-blame-ignore-revs`.
- Activa `cargo fmt --check` en CI después.

---

# ORDEN Y DEPENDENCIAS

| Orden | Unidad | Depende de |
|---|---|---|
| 1 | WU-00 baseline | — |
| 2 | WU-01 licencia | — |
| 3 | WU-02 warnings | — |
| 4 | WU-03 profile.test | WU-00 |
| 5 | WU-04 enum Engine | WU-02 |
| 6 | WU-05 testkit HTTP | WU-04 |
| 7 | WU-06 http.rs (3 PRs) | WU-05 |
| 8 | WU-07 cli.rs (3 PRs) | WU-05 |
| 9 | WU-08 tabla | WU-04, WU-06, WU-07 |
| 10 | WU-09 conformidad | WU-05, WU-08 |
| 11 | WU-10 frescura modelos | WU-08 |
| 11b | WU-10b AGY MCP nativo | WU-07 (y `feat/aether-mcp-native`) |
| 11c | WU-10c cuotas AGY (`agy usage`) | — |
| 12 | WU-11/12 tiers | WU-00 |
| 13 | WU-13 testkit completo | WU-05 |
| 14 | WU-14 partir tests | WU-13 |
| 15 | WU-15 tablas | WU-14 |
| 16 | WU-16 CI | WU-11, WU-12 |
| 17 | WU-17 mutantes | WU-12 |
| 18 | WU-18 invariantes | WU-14 |
| 19 | WU-19/20 partir producción | WU-04, WU-09 |
| 20 | WU-21 rename | todo lo anterior |
| 21 | WU-22 ADRs | — |
| 22 | WU-23 rustfmt | todo lo anterior |

---

# DEFINICIÓN DE TERMINADO GLOBAL

Al terminar, debe cumplirse:

- `cargo check --manifest-path src-tauri\Cargo.toml -- -D warnings` pasa.
- `cargo test` (Windows y Linux) y `npm test` pasan.
- Gate de PR ≤ 15 min en Linux, estable.
- Un solo `send`/`consume` HTTP/SSE y un solo runner CLI/ACP en el repo.
- Añadir un proveedor = variante `Engine` + códec + fila `ProviderSpec` + suite de conformidad.
- P95 de líneas por archivo < 1.000 (excluyendo fixtures generados).
- 0 `#[ignore]` sin motivo e issue.
- `LICENSE` presente y coherente en `package.json` y `Cargo.toml`.
- `docs/testing.md`, `docs/perf/maintenance-baseline.md`, `docs/perf/maintenance-log.md` y `docs/adr/` existen.
- Mutantes supervivientes < 10 % en los cinco módulos críticos.

# KPIs A REPORTAR

| Métrica | Baseline | Objetivo |
|---|---|---|
| Tiempo de añadir un proveedor | ~1 semana | ≤ 1 día |
| Gate de PR (Linux) | medir en WU-00 | ≤ 15 min |
| Warnings | 24 | 0 |
| Implementaciones `send`/`consume` HTTP | 3 | 1 |
| Runners CLI/ACP | 3–4 | 1 |
| P95 líneas/archivo | medir | < 1.000 |
| Tests duplicados eliminados | 0 | ≥ 30 % de los dobles |
| Flaky rate | medir | < 1 % |
| Mutantes supervivientes (críticos) | medir | < 10 % |

---

# FORMATO DE REPORTE (después de cada unidad)

```markdown
## WU-XX — <título>

**Cambios**
- ...

**Archivos**
- `ruta`: qué y por qué

**Verificación**
- `comando` → resultado (verde/rojo, duración)
- Tests añadidos/eliminados y qué invariante cubren

**Métricas antes/después**
- ...

**Decisiones y riesgos**
- ...

**Pendiente / siguiente unidad**
- ...
```

Si una unidad no se puede completar, entrega el reporte con el bloqueo, lo que probaste y la hipótesis. No dejes el repo en rojo.

---

# CRITERIOS DE PARADA

Detente y pregunta si:
- Un refactor exige cambiar expectativas de tests existentes (puede ser un bug latente: investígalo antes).
- Un test falla de forma intermitente y no puedes reproducirlo 3 veces.
- Necesitas tocar una API pública, el formato de la DB o los ids de motor visibles al usuario.
- El diff de una unidad supera 400 líneas sin forma natural de dividirlo.
- Descubres que la arquitectura descrita arriba ya no coincide con el repo (mide y reporta).

# EMPIEZA POR

1. Leer `README.md`, `docs/ARCHITECTURE.md` y `src-tauri/src/assistant/engine.rs` (usa CodeGraph).
2. Ejecutar WU-00 y entregar el baseline.
3. Esperar confirmación breve.
4. Seguir con WU-01 y WU-02.
````
