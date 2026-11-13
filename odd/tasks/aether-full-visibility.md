# AETHER full visibility, command preview fix, real providers and models
Five requested areas: project and agent visibility for AETHER, the `/` preview fix, real `/provider` availability, `/model`, and Claude/OpenAI providers.
Branch `feat/aether-full-visibility` from `fix/tui-agent-visibility` (bd71b88). Prior history: odd/tasks/aether-tui.md (T10d `/model` and T3/T4 providers move here).

## Specs
- S1 — "Haz que AETHER pueda inspeccionar y responder sobre cualquier proyecto autorizado sin limitarse solo a sesiones activas (`known_projects`), manteniendo la lista dorada de protección de secretos (`.claude`, `.gemini`, `appdata`, credenciales)."
- S2 — "Enriquece `project_card` y la exploración de archivos/estructura/git para que entienda stack, dependencias, ramas, últimos commits, archivos modificados y arquitectura del proyecto de forma rápida y fiable."
- S3 — "Verifica y asegura que la integración de lectura con **Engram** (`src-tauri/src/engram.rs`, `memory_search` / `memory_context`) funcione de extremo a punta en turnos reales combinando memoria persistente + estado actual del proyecto."
- S4 — "Conecta `digestCoverage` y el estado real del feed en `src-tauri/src/tui/assistant.rs` (actualmente pasa `feed: None`) para que desde `aether-tui` también tenga visibilidad completa de cobertura y digest."
- S5 — "Asegúrate de que AETHER pueda responder con precisión: qué está haciendo cada agente ahora, qué archivos modificó, qué comandos corrió y con qué resultado, **qué subagentes invocó cada orquestador, por qué los llamó (su prompt/objetivo) y en qué estado están o terminaron** (cubriendo Claude, Codex, Antigravity, OpenCode y Gentle Shell / Pi, incluyendo el seguimiento de hijos vivos en Pi/Gentle Shell)."
- S6 — "Actualmente al escribir `/` en el chat, si pulso `Tab` o `Enter` sobre una sugerencia del popup, el autocompletado se queda pegado / no completa ni ejecuta correctamente lo seleccionado."
- S7 — "`Up` / `Down` navegan la lista de sugerencias." "`Tab` debe autocompletar el comando seleccionado en el input (con un espacio si espera argumentos, o listo para enviar si no lleva argumentos) y actualizar el preview sin trabarse." "`Enter` cuando hay una sugerencia seleccionada en `Preview::List` y el usuario aún está completando el comando (o cuando ya está completo) debe comportarse de forma natural e intuitiva: autocompletar/ejecutar sin quedarse atascado." "Agrega pruebas unitarias e integradas en `tui/keys/tests.rs` y `tui/commands/tests.rs` cubriendo el flujo completo con `/` + flechas + `Tab` + `Enter`."
- S8 — "Actualmente, al abrir `/provider`, **Antigravity (`agy`)** figura como no disponible / sin comprobar (`ready: None` en `capabilities()`) aunque sí esté instalado y funcional."
- S9 — "Haz que `/provider` refleje la **disponibilidad real** de cada proveedor (detectando correctamente `agy`, `deepseek`, `openai` y `claude` de forma pasiva y segura, sin disparar flujos interactivos ni escribir archivos innecesarios al solo abrir el modal)." "Muestra con claridad el estado real de cada uno (`Disponible`, motivo específico si falta clave/sesión/CLI, y cuál está seleccionado actualmente)."
- S10 — "Permite elegir el modelo deseado para el proveedor activo mediante `/model <nombre>` (y/o selector interactivo en el modal o autocompletado cuando aplique), validando los modelos soportados de cada proveedor y persistiendo la selección de forma auditada junto a la configuración del motor."
- S11 — "**Muestra en pantalla el proveedor y el modelo activo actualmente** (en el HUD superior y/o en la cabecera del panel `✦ AETHER`), actualizándose en el mismo tick cuando se cambie con `/provider` o `/model`."
- S12 — "Implementa `ClaudeProvider` (Anthropic) y `OpenAiProvider` (OpenAI / Codex) siguiendo el contrato de aislamiento y seguridad del repositorio (sin permitir ejecución de herramientas no autorizadas dentro del turno del proveedor; si se usa CLI local con flags estrictos de solo-respuesta o el contrato seguro correspondiente, documéntalo y pruébalo con procesos falsos/tests deterministas antes de habilitarlo)."
- S13 — "Habilita ambos en el selector `/provider` (y en `assistant::engine::capabilities`) junto a `auto`, `deepseek` y `agy`, incluyendo soporte para elegir sus modelos con `/model` y ver su estado real de sesión/disponibilidad."
- S14 — "Mantén intactas las guardas de privacidad/redacción, el flujo de confirmación de acciones peligrosas (`AUTORIZO PELIGRO`) y la separación entre evidencia observada, memoria de Engram e inferencias."
- S15 — "Escribe pruebas deterministas (RED → GREEN) para cada nuevo comportamiento y bugfix."
- S16 — "Al finalizar, ejecuta `cargo test --lib` y `cargo build --bin aether-tui --bin agent-radar` asegurando 0 fallos (si `CARGO_BUILD_JOBS=3` está activo, respétalo), y preséntame un resumen claro de los cambios, archivos tocados y resultados de las pruebas."

## Tasks
- T1 | S6,S7,S15 | Fix the `/` preview state machine: Up/Down, Tab completes, Enter on a selected suggestion completes or runs; unit + loop tests | bounded writer | status: done (worker mwfbe0nv-e-xmx7; cause: Enter always ran submit() with the typed word, never the suggestion; RED 5 new tests then GREEN; tui:: 568 passed; Tab already worked; a completion never runs by itself, the next Enter runs) | commit: c85d373 | Risk: none expected (input routing).
- T2 | S8,S9,S14,S15 | Passive real availability in `/provider` for agy, deepseek, claude, openai (CLI present, session/credential present) without spawning interactive flows or writing files; specific reasons; current selection | explorer map + bounded writer + independent verification | status: done (worker mwfckduy-h-eoat; verifier mwfd9dov-j-6k1m: no blocker, D1 agy shim false positive + docs fixed in mwfdki5r-l-n8p9 with RED; only is_file() checks, never readiness()/spawn/write; claude/openai still supported:false until T4) | commit: 4bcfa01 | Risk: item 2 (reads credential/session presence; must never read secrets' contents or start a login).
- T3 | S10,S11,S15 | `/model <name>` per provider, validated against each provider's supported list, persisted audited with the engine settings (additive, backward-compatible field), autocomplete; provider + model shown in the HUD/AETHER header in the same tick | bounded writer + independent verification | status: done (worker mwfdv9jb-n-x40c; verifier mwfetwxb-q-hntc: BLOCKER 8 credential-store reads per redraw, fixed with a cached header label in mwffesnc-s-s6cz, RED 129 reads/26 frames then ≤4; deepseek-v4-pro verified on api-docs.deepseek.com pricing page 2026-11-13 and priced per model in SpendLog; IMMEDIATE transactions; /model default) | commit: f9c1816 | Risk: item 1/3 (stored settings format: additive optional field, old rows must keep loading).
- T4 | S12,S13,S14,S15 | ClaudeProvider (claude CLI) and OpenAiProvider (Codex CLI) with a verified answer-only isolation contract, fake-process tests, then enabled in capabilities and `/provider`/`/model` | research + bounded writer + independent verification | status: done (worker mwfglf56-w-8994; verifier mwfh3p8b-y-g62v: no blocker; desktop picker, auxiliary model, Codex default-deny and Claude error order fixed in mwfhe50j-z-a30f with RED; LIVE: one synthetic turn each — Claude LISTO num_turns 1 in 2.0 s; Codex first FAILED on deprecation error items of web_search_cached/request, removed, then LISTO in 4.7 s) | commit: 6b1f745 | Risk: item 2 (a provider turn must not run unauthorized tools).
- T5 | S1,S2,S14,S15 | Projects: inspect any authorized project (not only active sessions), keep the secret deny-list; richer project card (stack, deps, branches, recent commits, modified files, architecture) | explorer map + bounded writer + independent verification | status: done (worker mwfckdv2-i-zy6q in worktree feat/afv-projects; verifier mwfd9dre-k-wapy found a BLOCKER: substring secretish deny-list refused token-service/history-app; fixed with exact component match in mwfdki5x-m-ekqu, RED then GREEN; .git/HEAD in cache key; merged) | commit: 76ec9b3 | Risk: item 2 (filesystem reach beyond current projects).
- T6 | S4,S5,S14,S15 | TUI feed wiring (`feed: None` → real feed, digestCoverage) and agent/sub-agent visibility: what each agent does, files, commands and results, sub-agents per orchestrator with their prompt/objective and state, across Claude, Codex, Antigravity, OpenCode, Gentle Shell/Pi | explorer map + bounded writer + independent verification | status: done (T6a feed over the observer channel 262fdb5; T6b agent_tree 657cc89, verifier mwfetx00-r-d8zg found a broken TUI test + 3 defects, fixed; re-verifier mwffx0je-u-o1x9 found 3 blockers in the Pi live wiring (poorer live events kept, agent hardcoded Claude, id collisions), fixed in mwfgbnii-v-p37v by feeding only Pi lifecycle, keyed per session, agent only from tailed events; Codex has no observable sub-agents) | commit: 262fdb5,657cc89,79ddeef | Risk: item 2 (prompt text of sub-agents is captured text: capture/privacy flags apply).
- T7 | S3,S14,S15 | Engram end to end in AETHER turns: memory + current project state, through the real `Aether::say` path with a scripted provider, plus a live read-only check | bounded writer + parent live check | status: done (worker mwfglf5b-x-mu44; 4 deterministic e2e turn tests passed on arrival (no defect, no RED); live adapter test and live e2e turn against engram serve both passed) | commit: 4116002 | Risk: none beyond T12 of aether-tui (read only).
- T8 | S16 | Final `cargo test --lib`, `cargo build --bin aether-tui --bin agent-radar` (CARGO_BUILD_JOBS=3), summary | parent | status: done (cargo test --lib 2767 passed/0 failed/13 ignored; cargo build --bin aether-tui --bin agent-radar exit 0 with CARGO_BUILD_JOBS=3 in CARGO_TARGET_DIR ~/.cache/agent-radar-t8-target because the running aether-tui.exe locks target/debug; 4 pre-existing warnings; npm test 731 pass/0 fail/12 skipped) | commit: this record | Risk: none.

## Log
### L1 — User request (verbatim)
### 1. AETHER como conocedor total de los proyectos y de la actividad de cada agente
    Quiero que al chatear con AETHER tenga visibilidad completa, rápida y precisa tanto de mis proyectos como de lo que hace cada agente:
    - **Contexto completo de proyectos (`src-tauri/src/aether/projects.rs`, `project_card.rs`, `aether.rs`):**
      - Haz que AETHER pueda inspeccionar y responder sobre cualquier proyecto autorizado sin limitarse solo a sesiones activas (`known_projects`), manteniendo la lista dorada de
      protección de secretos (`.claude`, `.gemini`, `appdata`, credenciales).
      - Enriquece `project_card` y la exploración de archivos/estructura/git para que entienda stack, dependencias, ramas, últimos commits, archivos modificados y arquitectura del
      proyecto de forma rápida y fiable.
      - Verifica y asegura que la integración de lectura con **Engram** (`src-tauri/src/engram.rs`, `memory_search` / `memory_context`) funcione de extremo a punta en turnos reales
      combinando memoria persistente + estado actual del proyecto.
    - **Visibilidad total de agentes y subagentes (`agent_status`, `session_read`, `world.rs`, `tui/assistant.rs`, `agent_feed`):**
      - Conecta `digestCoverage` y el estado real del feed en `src-tauri/src/tui/assistant.rs` (actualmente pasa `feed: None`) para que desde `aether-tui` también tenga visibilidad
      completa de cobertura y digest.
      - Asegúrate de que AETHER pueda responder con precisión: qué está haciendo cada agente ahora, qué archivos modificó, qué comandos corrió y con qué resultado, **qué subagentes
      invocó cada orquestador, por qué los llamó (su prompt/objetivo) y en qué estado están o terminaron** (cubriendo Claude, Codex, Antigravity, OpenCode y Gentle Shell / Pi,
      incluyendo el seguimiento de hijos vivos en Pi/Gentle Shell).

    ### 2. Arreglar el autocompletado de `/` en el chat de la TUI
    En `src-tauri/src/tui/keys.rs`, `src-tauri/src/tui/commands.rs` y `src-tauri/src/tui.rs`:
    - Actualmente al escribir `/` en el chat, si pulso `Tab` o `Enter` sobre una sugerencia del popup, el autocompletado se queda pegado / no completa ni ejecuta correctamente lo
    seleccionado.
    - Arregla la máquina de estados del preview (`State::preview`, `complete`, manejo de `Tab` y `Enter` en `Focus::Input`):
      - `Up` / `Down` navegan la lista de sugerencias.
      - `Tab` debe autocompletar el comando seleccionado en el input (con un espacio si espera argumentos, o listo para enviar si no lleva argumentos) y actualizar el preview sin
      trabarse.
      - `Enter` cuando hay una sugerencia seleccionada en `Preview::List` y el usuario aún está completando el comando (o cuando ya está completo) debe comportarse de forma natural e
      intuitiva: autocompletar/ejecutar sin quedarse atascado.
      - Agrega pruebas unitarias e integradas en `tui/keys/tests.rs` y `tui/commands/tests.rs` cubriendo el flujo completo con `/` + flechas + `Tab` + `Enter`.

    ### 3. Corregir la disponibilidad real en `/provider` (Antigravity aparecía no disponible)
    En `src-tauri/src/tui/provider.rs` y `src-tauri/src/assistant/engine.rs`:
    - Actualmente, al abrir `/provider`, **Antigravity (`agy`)** figura como no disponible / sin comprobar (`ready: None` en `capabilities()`) aunque sí esté instalado y funcional.
    - Haz que `/provider` refleje la **disponibilidad real** de cada proveedor (detectando correctamente `agy`, `deepseek`, `openai` y `claude` de forma pasiva y segura, sin disparar
    flujos interactivos ni escribir archivos innecesarios al solo abrir el modal).
    - Muestra con claridad el estado real de cada uno (`Disponible`, motivo específico si falta clave/sesión/CLI, y cuál está seleccionado actualmente).

    ### 4. Selector de modelo por proveedor (`/model`) y visualización en pantalla
    Implementa la tarea pendiente `/model` (`T10d`):
    - Permite elegir el modelo deseado para el proveedor activo mediante `/model <nombre>` (y/o selector interactivo en el modal o autocompletado cuando aplique), validando los modelos
    soportados de cada proveedor y persistiendo la selección de forma auditada junto a la configuración del motor.
    - **Muestra en pantalla el proveedor y el modelo activo actualmente** (en el HUD superior y/o en la cabecera del panel `✦ AETHER`), actualizándose en el mismo tick cuando se cambie
    con `/provider` o `/model`.

    ### 5. Implementar y habilitar proveedores de OpenAI (Codex) y Anthropic (Claude)
    En `src-tauri/src/assistant/engine.rs`, `src-tauri/src/assistant.rs` y sus módulos de proveedor:
    - Implementa `ClaudeProvider` (Anthropic) y `OpenAiProvider` (OpenAI / Codex) siguiendo el contrato de aislamiento y seguridad del repositorio (sin permitir ejecución de
    herramientas no autorizadas dentro del turno del proveedor; si se usa CLI local con flags estrictos de solo-respuesta o el contrato seguro correspondiente, documéntalo y pruébalo
    con procesos falsos/tests deterministas antes de habilitarlo).
    - Habilita ambos en el selector `/provider` (y en `assistant::engine::capabilities`) junto a `auto`, `deepseek` y `agy`, incluyendo soporte para elegir sus modelos con `/model` y
    ver su estado real de sesión/disponibilidad.

    ### Criterios de cierre y verificación
    1. Mantén intactas las guardas de privacidad/redacción, el flujo de confirmación de acciones peligrosas (`AUTORIZO PELIGRO`) y la separación entre evidencia observada, memoria de
    Engram e inferencias.
    2. Escribe pruebas deterministas (RED → GREEN) para cada nuevo comportamiento y bugfix.
    3. Al finalizar, ejecuta `cargo test --lib` y `cargo build --bin aether-tui --bin agent-radar` asegurando 0 fallos (si `CARGO_BUILD_JOBS=3` está activo, respétalo), y preséntame un
    resumen claro de los cambios, archivos tocados y resultados de las pruebas.

### L2 — Context at start
The previous decision L6 of odd/tasks/aether-tui.md deferred Claude/OpenAI ("aislamiento no verificado"); this request (S12, S13) explicitly asks to implement and enable them under an isolation contract, which supersedes that deferral. T10d (`/model`) moves here (S10). `aether-tui.exe` (PID 30920) and an observer are running: `cargo build --bin aether-tui` in the workspace target will fail with os error 5 while the TUI is open.

### L3 — Maps and decisions (2026-11-13)
T1 done (c85d373). Explorers mwfbe0nz-f-ga8w (providers) and mwfbe0o4-g-uqkr (projects, agents, feed). Local CLI help, read only: Claude Code 2.1.323 has `-p`, `--tools ""` ("Use "" to disable all tools"), `--restricted`, `--bare` (skip hooks/plugins), `--strict-mcp-config`, `--disable-slash-commands`, `--no-session-persistence`, `--permission-mode`, `--output-format`, `--model`: an answer-only invocation is proven by the CLI's own help. Codex CLI 0.167.0: `exec`, `-s/--sandbox`, `--ephemeral`, `--ignore-user-config`, `--ignore-rules`, `-c key=value`, `--json`, `-m`; `codex features list` shows browser_use, computer_use, apps, image_generation on; no flag disables shell/tool execution: read-only sandbox blocks writes, not reads or read commands. AGY `readiness()` writes `.agents/agents/radar-summarizer.md` in Radar's workspace (why `capabilities` never calls it); `find_agy()` is a passive stat.
Diego's answers (ask_user_question):
1. Codex: "Habilitarlo en solo lectura asumiendo el riesgo" (`codex exec --sandbox read-only --ephemeral --ignore-user-config` and the known features turned off; it can read files and run read commands during the turn).
2. Projects: "Raíces + vistos, lista dorada estricta (recomendado)" — scan and card under saved roots; projects seen in sessions or memory: card only; `.claude`, `.gemini`, `appdata` rejected anywhere in the path.
3. Feed in the TUI: "Enviarla por el canal del observador (recomendado)" — new optional field in the mirror protocol.
4. Sub-agent prompts: "Respetar la captura (recomendado)" — with capture off AETHER says a brief existed, not its content; with capture on, redacted.
Parent design choices (not asked): `/model` validates against a fixed per-provider list (exact names unverified for Claude/Codex aliases are taken from each CLI's help/docs at implementation time); a model change applies from the next turn (the turn snapshot is frozen); run order T2 ‖ T5, then T3, T4, T6, T7.

### L4 — T2 and T5 delivered (2026-11-13)
T2 4bcfa01, T5 76ec9b3 (worktree branch feat/afv-projects, merged). Combined `cargo test --lib`: 2635 passed, 0 failed, 10 ignored. Residuals: availability only stats files, so a session kept in the OS keyring (Codex keyring mode, Claude on macOS) reads «sin sesión»; Windows 8.3 short names and trailing spaces on real folders untested for the deny-list. Next: T3 in the main tree in parallel with T6a (feed coverage over the observer mirror) in the worktree.

### L5 — T3 and T6 delivered (2026-11-13)
T3 f9c1816; T6 262fdb5 (feed), 657cc89 (agent_tree), 79ddeef (Pi lifecycle fix), merged from feat/afv-projects. `cargo test --lib` on the merged tree before 79ddeef: 2731 passed, 0 failed. Commits f9c1816 (1209 lines incl. tests) and 657cc89 (1138) exceed the ~400-line target; they were not split after the fact. Residuals: Pi live lifecycle only appears once tailed events have taught the session's agent; the live frame sessionId == tailed id assumption is unverified on real Gentle Shell traffic (the failure mode is silent absence); Claude objective link depends on `agentId` in the Task response (unverified on real transcripts, fallback «sin vínculo observado»); Codex has no observable sub-agents in Radar's parser.

### L6 — T4 and T7 delivered (2026-11-13)
T4 6b1f745: Claude `claude -p --output-format json --tools "" --restricted --safe-mode --strict-mcp-config --disable-slash-commands --no-session-persistence --no-chrome --permission-mode dontAsk --permission-prompts none --model <m>` (answer accepted only with num_turns == 1, no tool content, no permission denials); Codex `codex exec --sandbox read-only --ephemeral --ignore-user-config --ignore-rules --skip-git-repo-check -C <empty ws> --json --disable <15 features> -c web_search=disabled [-m <m>] -` with a default-deny event allow-list. Live synthetic turns (parent, 2026-11-13): Claude "LISTO" 2.0 s (claude-sonnet-5-5); Codex first failed because `--disable web_search_cached/web_search_request` makes Codex 0.167.0 emit deprecation `error` items, which the fail-closed parser refused — both removed (web search stays off through `-c web_search=disabled`), then "LISTO" 4.7 s. Codex residual risk (Diego's decision 1): with tool features disabled no command ran in the live turn, but there is no flag that removes every read capability; Radar discards any answer whose stream shows tool use. T7 4116002: memory + project card in the same turn, contradiction rule in the prompt, Engram down → turn continues; live checks against engram serve passed. Commit 6b1f745 is 1142 lines (over the ~400 target).

### L7 — Final independent verification (2026-11-13)
Verifier mwfhrsux-10-5dyh over bd71b88..HEAD, focused on the deltas no verifier had reviewed (T4 corrections in 6b1f745, Pi lifecycle 79ddeef, T3 header cache, the three merges): no blockers; items (1)–(4) met; S9, S12, S13, S14, S16 met (S12 with Codex read risk accepted, decision 1). Workspace filters: assistant 283, pi_ 104, observer 401, tui:: 596, aether 367, all 0 failed; merges have empty remerge diffs. Advisories left open: Claude's tool-block scan is a deny-list (safety rests on num_turns == 1 and the denials check; an allow-list of text/thinking would be stricter); a row whose parent equals its own id now counts as a child; aether project tests fail when the checkout lives under AppData (the deny-list refuses `appdata` in the test scratch path).
