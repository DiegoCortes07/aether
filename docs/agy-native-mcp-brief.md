# Brief: herramientas nativas por MCP para AGY

> Prompt de traspaso, autocontenido, para el agente de Gentle Shell (o cualquier otro) **después** de que cierre `feat/aether-mcp-native`. Contexto verificado contra el repo el 2026-12-06.

**Cómo usarlo**

- Pega el bloque de abajo completo como primer mensaje del agente.
- Si solo quieres el spike, añade al final: `Haz solo la fase 1 y para`.
- La fase 2 arranca sola únicamente si el spike da GO; si da NO-GO, el agente entrega el informe y para.

---

````markdown
# MISIÓN

Trabajas en el repositorio Aether, en `C:\Users\diego\Aether` (Windows, PowerShell).
Objetivo: que un turno del chat respondido por **AGY** (`agy acp`) llame a las herramientas de AETHER de forma nativa,
por el mismo puente MCP del turno que ya usan Claude Code, Codex y las APIs, en vez del sobre JSON + RULES.
`Aether::dispatch_call` sigue siendo la única puerta. Con `/native off` todo debe quedar byte a byte como hoy.

Trabaja en dos fases: primero un **spike** que responda preguntas con AGY real; después, solo si da GO, la integración.

---

# CONTEXTO VERIFICADO (2026-12-06)

Vuelve a medir antes de actuar; si algo difiere, anótalo y sigue.

## Lo que ya existe (feature `feat/aether-mcp-native`, NO lo reinventes)
- Documento de la feature: `odd/tasks/aether-mcp-native.md` en el worktree `Aether-worktrees/aether-mcp-native` (léelo
  hasta `## Log`; L11, L16, L17, L18, L19 son obligatorios). Docs de usuario: `docs/aether-native-tools.md`,
  sección de herramientas nativas de `docs/aether-providers.md`. Plan original: `docs/perf/aether-mcp-spike.md`.
- Puente del turno: `src-tauri/src/aether/mcp_bridge.rs` (sesión MCP del lado del motor sobre el IPC autenticado +
  relay stdio `aether-tui --mcp-bridge` con token por turno). JSON-RPC compartido en `aether/mcp_rpc.rs`; registro de
  herramientas en `aether/native_tools.rs` y `aether/mcp_tools.rs`.
- Turno nativo: `src-tauri/src/aether/native_turn.rs`.
  - `native_engine()` (~L486) mapea `claude`, `openai`, `anthropic-api`, `openai-api`, `deepseek` a su runner;
    `agy`, `auto` y el resto devuelven `None` (sobre JSON). Aquí entra `agy`.
  - `engine_label()` (~L416) y `bridge_exe()` (~L409, con el seam `AETHER_EVAL_BRIDGE_EXE` solo en tests).
  - `native_covers()`: sin elección guardada solo cubre `claude`; `/native on` cubre todos los soportados.
- Runners de referencia: `assistant_claude_native.rs` (316 líneas, el más parecido: CLI + MCP stdio + cortar al ver
  herramientas no permitidas) y `assistant_codex_native.rs` (262). Contabilidad: `Metered` / `record_native_run`.
- Evaluación real: `eval_live` con `AETHER_EVAL_NATIVE=1` y la batería `docs/perf/aether-native-battery.json`
  (15 preguntas). Informe de referencia: `docs/perf/aether-native-eval.md`.

## AGY hoy (`src-tauri/src/assistant_agy.rs`, 412 líneas)
- Proceso persistente `agy acp` por stdio (`PersistentChild`), en un workspace propio de Radar
  (`AGENT_RADAR_ASSISTANT_DIR` o `local_state_dir/assistant`).
- Agente restringido `radar-summarizer` escrito por `ensure_agent_file` en `.agents/agents/`:
  `excludeDefaultComponents: true`, `inheritMcp: false`, `tools: []`.
- Cada turno: `session/new` → `session/set_model` → `session/prompt` → `session/close`, sobre el proceso caliente
  (evita 3-4 s de arranque en frío).
- **Pista clave:** `session/new` ya envía `"mcpServers": []` (~L306). ACP define ese campo para pasar servidores MCP
  **por sesión**; si AGY lo respeta, el proceso caliente no es un problema.
- Hoy cualquier actividad de herramienta nativa descarta la respuesta (`tool_use()`).

## Evidencia externa
- Gentle Shell ya conecta MCP a AGY escribiendo `<carpeta>/.agents/mcp_config.json` con
  `{"mcpServers": {"<nombre>": {"serverUrl": "http://127.0.0.1:<puerto>/mcp", "headers": {"x-bridge-token": "..."}}}}`
  y lanzando AGY con esa carpeta como raíz (ver `~/.gentle-shell/agent/antigravity-bridge/agy-mcp-<pid>/`).
  Es la vía de respaldo si `mcpServers` por sesión no funciona. **Nunca copies ni registres el token de ese archivo.**
- Más fuerte aún: en su motor ACP, Gentle Shell (extensión `@estebanforge/pi-antigravity-bridge` 1.13.0, en
  `~/.gentle-shell/agent/npm/node_modules/@estebanforge/pi-antigravity-bridge/`) **ya usa `mcpServers` por sesión** en
  `session/new` y `session/load`, verificado contra agy 1.5.3 (`src/acp/connection.ts`, cabecera y L25-30, L287, L307).
  Forma aceptada: `{name, type: "http", url, headers: [{name, value}]}` (headers es una **lista**; una URL muerta se
  acepta y conecta en diferido). Allí también: `session/cancel` es notificación, `session/request_permission` se
  responde con la primera opción allow/reject, y la sesión aislada filtra el MCP global (`src/acp/home.ts`). Úsalo como
  punto de partida de Q1-Q6: lo que queda por probar es si `type: "stdio"` existe, y si el agente restringido
  (`inheritMcp: false`, `tools: []`) deja ver las herramientas de la sesión.

---

# REGLAS DURAS

1. **Nunca mates procesos por nombre de imagen** (`taskkill /IM cargo.exe`, `rustc.exe`, `agy.exe`…). Solo PIDs propios.
   Hay otras sesiones de Aether compilando en esta máquina (incidente L17).
2. Worktree nuevo en `C:\Users\diego\Aether-worktrees\<nombre>`, rama desde `main` si `feat/aether-mcp-native` ya se
   integró; si no, desde `feat/aether-mcp-native`. Nunca en `%TEMP%`. Tests con `TEMP`/`TMP`/`TMPDIR` fuera de AppData.
3. `/native off` byte a byte idéntico para los 7 ids de motor (claude, openai, anthropic-api, openai-api, deepseek, agy, auto).
4. Ningún token, clave ni contenido de sesión en logs, docs, commits o fixtures. Las corridas crudas no se versionan.
5. AGY sigue **opt-in**: no entra en el valor por defecto (solo `claude` lo tiene). Cambiarlo requiere el OK del usuario.
6. Ninguna herramienta propia de AGY (archivos, terminal, web, subagentes) puede ejecutarse: si aparece, el turno
   falla cerrado y cae al sobre solo si todavía no se ejecutó ninguna llamada del puente (`host.calls == 0`).
7. Código, tests y commits en inglés; docs de usuario en español. Unidades de ≤ 400 líneas con código + test + doc juntos.
8. Usa CodeGraph (`codegraph_explore`) antes de lecturas masivas; si no está, `rg` y explica la caída.

---

# FASE 1 — SPIKE (máx. ~0,5 día, sin tocar producción)

Prueba con `agy acp` real (la versión instalada; anota `agy --version`) y responde cada pregunta con evidencia
(petición/respuesta ACP redactada, sin tokens):

- **Q1 Capacidades.** ¿Qué devuelve `initialize` en `agentCapabilities.mcpCapabilities` (stdio / http / sse)?
- **Q2 MCP por sesión.** ¿`session/new` con `mcpServers: [{name, command, args, env}]` (stdio, apuntando al relay
  `aether-tui --mcp-bridge`) hace que AGY llame `initialize` + `tools/list` al puente? ¿Y con transporte http?
  ¿Dos sesiones seguidas en el mismo proceso ven cada una solo su propio servidor?
- **Q3 Agente restringido.** Con `inheritMcp: false` y `tools: []`, ¿se ven las herramientas del puente? Si no, ¿qué
  ajuste mínimo del agente las habilita **sin** reactivar las herramientas integradas ni el MCP del usuario?
- **Q4 Herramientas integradas.** Pide algo que tiente a usar archivos/terminal/web: ¿AGY lo intenta? ¿Cómo se ve en
  `session/update` (`tool_call`) para distinguir una llamada del puente de una integrada?
- **Q5 Permisos.** ¿AGY manda `session/request_permission` antes de llamar una herramienta MCP? Qué respuesta da el
  cliente sin saltarse `dispatch_call` (las confirmaciones reales siguen siendo las tarjetas de AETHER).
- **Q6 Control.** `session/cancel` a mitad de una llamada: ¿se detiene? ¿Hay forma de acotar turnos del modelo, o el
  runner los cuenta como hace el de Claude? ¿Llega `usage` útil para la contabilidad?
- **Q7 Respaldo.** Solo si Q2 falla: ¿funciona `.agents/mcp_config.json` en el workspace (vía Gentle Shell)? ¿Exige
  reiniciar el proceso caliente por turno, y cuánto cuesta ese arranque en frío (mide 5 veces)?

**Entregable:** `docs/perf/agy-mcp-spike.md` con cada Qn → respuesta + evidencia, el diseño elegido
(`mcpServers` por sesión o archivo de config) y un veredicto **GO / NO-GO**. NO-GO si no hay forma de impedir que corran
herramientas integradas de AGY o si el puente no puede ser exclusivo de la sesión. Commit del informe y de cualquier
prueba descartable bajo `#[ignore]` con motivo.

**Si es NO-GO: reporta y para.** Si es GO, sigue.

---

# FASE 2 — INTEGRACIÓN (solo con GO)

Crea `odd/tasks/agy-native-mcp.md` (specs con las frases de este brief, tareas, log) antes del primer cambio de código.

- **T1 Runner.** `src-tauri/src/assistant_agy_native.rs`: `AgyNativeRunner` que implementa el trait de runner nativo
  igual que `ClaudeNativeRunner`. Reutiliza el `PersistentChild` y el workspace de `assistant_agy.rs` (no dupliques
  `find_agy`, `ensure_agent_file` ni `provider_error`; extrae lo compartido si hace falta). Si el diseño exige otro
  archivo de agente, que sea un segundo agente restringido, sin tocar `radar-summarizer`.
- **T2 Cableado.** `native_engine()` mapea `"agy"` (con su chequeo de disponibilidad), `engine_label()` lo reconoce,
  `/native` lo lista. `auto` sigue en el sobre. Modelo y esfuerzo = los que usaría el sobre (`-low|-medium|-high` en el id).
- **T3 Seguridad.** Fallo cerrado ante herramientas integradas, nombres de herramienta trampa (mayúsculas, espacios,
  invisibles, NUL), argumentos no-objeto, stop del usuario antes de cada llamada, repliegue al sobre solo con
  `host.calls == 0`. Tests de regresión para cada caso, por la interfaz pública.
- **T4 Contabilidad.** Un turno nativo de AGY se anota donde se anota una llamada del sobre de AGY, una sola vez
  (paridad estricta, como H4 hizo con Claude/Codex). Documenta qué campos de `usage` llegan.
- **T5 Docs.** `docs/aether-native-tools.md` (tabla de motores, quitar "AGY hasta comprobar…") y `docs/aether-providers.md`.
- **T6 Evaluación.** `eval_live` con `AETHER_EVAL_NATIVE=1 AETHER_EVAL_ENGINE=agy` sobre la misma batería, y
  `docs/perf/agy-native-eval.md` con la misma tabla que el informe de Claude (nativo vs sobre: latencia, fallos de
  formato, repliegues, tokens, guardas). Calificación a ciegas por un verificador independiente.
- **T7 Verificación independiente** (riesgo: seguridad/sandbox): un verificador sin contexto del escritor repite los
  tests, ataca T3 y confirma `/native off` byte a byte para los 7 ids.

**Verificación base:**

```powershell
cargo test --manifest-path src-tauri\Cargo.toml --lib
cargo check --manifest-path src-tauri\Cargo.toml --message-format short
```

---

# DEFINICIÓN DE TERMINADO

- `agy` con `/native on` responde por el puente; `/native off` y el valor por defecto no cambian nada para AGY.
- Ninguna herramienta integrada de AGY puede ejecutarse; todos los ataques de T3 fallan cerrados con test.
- Suite completa verde; informe de evaluación con calificación a ciegas; docs al día.
- Informe final al usuario: resultado, números nativo vs sobre, riesgos abiertos y recomendación (sin activarlo por defecto).

# CRITERIOS DE PARADA

Detente y pregunta si: AGY necesita credenciales o configuración global del usuario; hay que tocar
`~/.gemini`/`~/.agents` del usuario; el diseño exige reiniciar `agy acp` por turno con más de ~3 s de coste; o un test
existente tiene que cambiar de expectativa.
````
