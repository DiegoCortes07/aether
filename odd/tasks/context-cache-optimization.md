# Context cache optimization
Audit and optimize the Aether chat payload using measured local fixtures, with provider limitations explicit.
Branch: `perf/context-cache-optimization`; base: `b3b3fde`; worktree: `C:/Users/diego/aether-perf`; delivery: local review-ready work-unit commits, ask-on-risk for publishing; runner: `cargo test --locked --lib`.

## Specs
- S1: "Crea y trabaja en un git worktree dedicado (`git worktree add ../aether-perf -b perf/context-cache-optimization` desde `C:\Users\diego\Aether`)." Check: isolated branch/worktree, original edits preserved.
- S2: "No asumas nada a priori: analiza el código fuente real, mide los payloads y aplica las mejores prácticas de ingeniería de contexto y prompt caching." "¿Cuál es el tamaño típico en tokens de una llamada en el turno 1 vs. turno 10?" Check: reproducible local fixtures, exact bytes, explicitly approximate tokens and no invented production typicality.
- S3: "Traza en `src-tauri` (especialmente en `assistant_agy.rs`, clientes de API/LLM y manejadores de sesión) exactamente cómo se ensambla el payload de cada turno del chat." "Identifica qué compone el mensaje: ¿System prompt base? ¿Definición de herramientas (`tools`)? ¿Historial completo de mensajes? ¿Dumps de estado de terminales o agentes? ¿Rutas o archivos?" Check: file:line references and active transport map.
- S4: "¿Se envía todo el historial de la conversación en cada turno sin poda ni compresión?" "¿Se están inyectando logs masivos de terminal o salidas de herramientas crudas directamente al contexto sin resumir?" "Definir límites sanos de retención de turnos anteriores." "Truncamiento inteligente de salidas excesivas de terminales antes de enviarlas al modelo." Check: bounded history and tool results, current user preserved, no persistent data deletion.
- S5: "Revisa para los proveedores configurados (Anthropic, DeepSeek, OpenAI): ¿estamos aprovechando el Prompt Caching nativo? (por ejemplo, headers `cache_control` en Anthropic, o alineación de prefijos de al menos 1024 tokens en DeepSeek/OpenAI)." "Si aplica para el proveedor en uso (ej. Anthropic/DeepSeek), soporte explícito de breakpoints de caché." Check: primary documentation; only supported controls on actual transports.
- S6: "Reordenamiento del ensamblaje del prompt para garantizar prefijos 100% estables." "Tests unitarios que aseguren que el payload generado es determinista y no rompe el prefijo entre turnos." Check: byte-identical static prefix with changed world/IDs/timestamps; deterministic instructions/tool order; no padding to chase thresholds.
- S7: "`[Prefijo Estático 100% Cacheable]`: Instrucciones maestras de Aether + Definición estable de Tools." "`[Contexto Semidinámico Cacheable]`: Información del proyecto/workspace y reglas de usuario (siempre que no cambien turno a turno)." "`[Bloque Dinámico No Cacheable]`: Historial de la conversación reciente (sliding window o resumen) + último mensaje del usuario." Check: concrete architecture proposal grounded in current data boundaries.
- S8: "¿Aether reporta en algún lado los tokens de entrada, salida, `cache_read_tokens` y `cache_creation_tokens` devueltos por la API? Si no, diseña cómo capturar y mostrar esta telemetría." Check: existing telemetry traced, additive direct-provider diagnostics where observable, unknown distinguished from zero, TTFT never inferred from non-streaming duration.
- S9: "Documento de Diagnóstico (`docs/perf-context-audit.md`)" "Estructura exacta del payload actual." "Cuellos de botella y factores que actualmente rompen o impiden la caché." "Tabla comparativa de costos y latencia estimada antes vs. después." "Trabaja de manera autónoma, documenta tus hallazgos con referencias exactas a archivo:línea y entrega el PR/diff listo para revisión." Check: final audit with measured/estimated/unknown labels, test results and local review slices.

## Tasks
- T1 | S1-S3,S5 | route: parent + completed read-only explorer (evidence-budget trigger) | done | source map and provider evidence established; baseline observed: 3799 passed, 52 failed, 15 ignored (pre-existing, not a green suite) | commit: 0ef8379.
- T2 | S2,S4-S8 | route: two parallel bounded writers, then parent bounded correction | done | S4 RED observed, fixed, GREEN6 context tests; DeepSeek31pass/1ignored + report8pass; source-only blocker recheck resolved | commits: diagnostics 830394e; payload e05b997.
- T3 | S1-S9 | route: parent + independent verifier for named risk | blocked (verification partial) | audit and local diff delivered; runtime proof waits for an MSVC-ready independent environment and explicit authorization of a new attempt after the exhausted setup limit. Final library3810pass/50baselinefail/15ignored; UI755pass/12skipped. Independent source blocker resolved; zero independent runtime tests. Risk: items 2/3 | commit: 0ef8379.

## Log
### L1 — Original user request (verbatim)
Crea y trabaja en un git worktree dedicado (`git worktree add ../aether-perf -b perf/context-cache-optimization` desde `C:\Users\diego\Aether`). Tu misión es realizar una auditoría técnica profunda y optimizar el rendimiento, latencia (TTFT) y
    consumo de tokens del chat de Aether.

    No asumas nada a priori: analiza el código fuente real, mide los payloads y aplica las mejores prácticas de ingeniería de contexto y prompt caching.

    ---

    ### 1. Auditoría del Payload actual al Modelo (¿Qué le estamos enviando en cada turno?)
    - **Mapeo de la construcción del contexto**:
      - Traza en `src-tauri` (especialmente en `assistant_agy.rs`, clientes de API/LLM y manejadores de sesión) exactamente cómo se ensambla el payload de cada turno del chat.
      - Identifica qué compone el mensaje: ¿System prompt base? ¿Definición de herramientas (`tools`)? ¿Historial completo de mensajes? ¿Dumps de estado de terminales o agentes? ¿Rutas o archivos?
    - **Diagnóstico de sobrecoste e inflado de contexto (Context Bloat)**:
      - ¿Se envía todo el historial de la conversación en cada turno sin poda ni compresión?
      - ¿Se están inyectando logs masivos de terminal o salidas de herramientas crudas directamente al contexto sin resumir?
      - ¿Cuál es el tamaño típico en tokens de una llamada en el turno 1 vs. turno 10?

    ---

    ### 2. Análisis de Prompt Caching (Cache Hits y alineación de prefijos)
    - **Verificación de compatibilidad con Caching**:
      - Revisa para los proveedores configurados (Anthropic, DeepSeek, OpenAI): ¿estamos aprovechando el Prompt Caching nativo? (por ejemplo, headers `cache_control` en Anthropic, o alineación de prefijos de al menos 1024 tokens en DeepSeek/OpenAI).
    - **Inspección de la estabilidad del prefijo (Prefix Stability)**:
      - El Prompt Caching exige que el inicio del payload sea **estrictamente idéntico** byte a byte entre llamadas consecutivas.
      - Verifica si hay "anti-patrones" que rompan la caché antes de tiempo, tales como:
        - Fechas/horas dinámicas o timestamps inyectados al inicio del system prompt.
        - Session IDs o variables cambiantes al principio en vez de al final.
        - Orden no determinista de tools o funciones (si un HashMap serializa las herramientas en orden aleatorio).
        - Modificaciones continuas al system prompt a mitad de sesión.

    ---

    ### 3. Propuesta de Arquitectura y Buenas Prácticas
    Diseña una propuesta concreta para llevar el chat a un nivel de eficiencia óptimo:
    1. **Estructuración jerárquica para Maximizar Cache**:
       - `[Prefijo Estático 100% Cacheable]`: Instrucciones maestras de Aether + Definición estable de Tools.
       - `[Contexto Semidinámico Cacheable]`: Información del proyecto/workspace y reglas de usuario (siempre que no cambien turno a turno).
       - `[Bloque Dinámico No Cacheable]`: Historial de la conversación reciente (sliding window o resumen) + último mensaje del usuario.
    2. **Estrategia de compactación y poda de historial**:
       - Definir límites sanos de retención de turnos anteriores.
       - Truncamiento inteligente de salidas excesivas de terminales antes de enviarlas al modelo.
    3. **Métricas y Telemetría de Tokens**:
       - ¿Aether reporta en algún lado los tokens de entrada, salida, `cache_read_tokens` y `cache_creation_tokens` devueltos por la API? Si no, diseña cómo capturar y mostrar esta telemetría.

    ---

    ### 4. Entregables
    1. **Documento de Diagnóstico (`docs/perf-context-audit.md`)**:
       - Estructura exacta del payload actual.
       - Cuellos de botella y factores que actualmente rompen o impiden la caché.
       - Tabla comparativa de costos y latencia estimada antes vs. después.
    2. **Implementación de mejoras en el branch del worktree**:
       - Reordenamiento del ensamblaje del prompt para garantizar prefijos 100% estables.
       - Poda/sanitización del historial y salidas de herramientas para evitar explosión de tokens.
       - Si aplica para el proveedor en uso (ej. Anthropic/DeepSeek), soporte explícito de breakpoints de caché.
    3. **Tests**:
       - Tests unitarios que aseguren que el payload generado es determinista y no rompe el prefijo entre turnos.

    Trabaja de manera autónoma, documenta tus hallazgos con referencias exactas a archivo:línea y entrega el PR/diff listo para revisión.

### L2 — Initial evidence and route
- Main worktree contains unrelated unstaged changes; preserve them. Registered dedicated worktree based on b3b3fde.
- Source map: aether.rs builds a bounded 12-entry prompt, AGY uses fresh ACP sessions, DeepSeek uses direct HTTP; Claude/OpenAI use CLI adapters. No direct Anthropic/OpenAI cache-control surface exists.
- DeepSeek caching is automatic and best effort, not a universal 1024-token threshold. Historical news0802 mentions 64-token storage blocks; the current guide describes whole persisted prefix units and common-prefix detection that can require a third request. Anthropic cache_control is a JSON request/content property, not an arbitrary header.
- Baseline Rust library suite job-1 before source writes: exit 101; 3799 passed, 52 failed, 15 ignored; 130.33 seconds of tests, 6m15s including first build. Log: C:/Users/diego/AppData/Local/Temp/gpSHBl6k/gentle-jobs-Eurn03/job-1.log. Failures include direct mission/workspace/first_request fixtures, several TUI tests, and verify duration. These are observed baseline failures, not presumed caused by optimization. Do not fix unrelated failures or weaken guards. No live provider calls, credentials, production history or paid probes.
- Local review units: 830394e diagnostics (228 authored lines); e05b997 payload/tests/fixture (232); 0ef8379 audit and complete baseline/final failure lists (406, a coherent passive evidence slice). Feature logbook follows as its own small commit. Delivery strategy remains ask-on-risk; choose PR shape only if publishing is requested. No push/PR/merge performed.
- Risk: item 3 (shared provider parsing/accounting and desktop report); independent verifier required. Prompt truncation must never weaken action/permission guards or delete persisted history.

### L3 — Integration evidence and bounded recovery
- Final library suite job-2: exit101,3806passed/53failed/15ignored. 51 failures overlap baseline; newly failing untouched Engram socket test persists alone with Windows10035 WouldBlock, observer test passes alone. Baseline verify-duration failure did not recur. No unrelated source fixes.
- UI initial754pass/1fail/12skip due absent Rust-produced .tmp/native-activity/events.json. Running cargo test --locked --test native_activity produces actual fixture (3passed); npm test then755pass/0fail/12skip. Job-5 exit1 only because isolated Engram test fails.
- Differential job-3 failed before script execution because python resolves to Windows Store alias. Diagnosed interpreter: py -3 --version = Python3.14.2. No copy/build side effects occurred. Job-4 runs same comparison with verified py launcher, source copies and legacy public-helper/fixture probes in session scratch. No runtime/build dependencies changed.
- Exported baseline/current comparison job-4 exit0 reproduces exact fixture sizes; public legacy assistant parsing/request and /cost accounting probes have byte-identical stdout/stderr and exit codes. Fresh CPU batch averages 8.737ms before versus8.794ms after: do not claim CPU speedup.
- Diagnostics unit committed as 830394e (228 authored lines): exact request bytes/legacy fields preserved, focused31pass/1ignored and8pass. Independent source review found no item3 regression; independent runtime proof remains unavailable.
- Blocker-only source recheck mwoiahzu-9-uefe resolves S4 in context.rs:13–22 and context_tests.rs:62–70. No commands/run setup attempted; runtime verdict remains partial.
- Independent verifier mwohx82g-8-38kp found S4 blocker: stripping controls after escaping can synthesize </tool_results>. Parent regression job-6 observed RED: exit101,0passed/1failed; two closing delimiters rather than one. Applied the single correction batch: normalize controls first, then escape, then UTF8 clipping. Parent job-7: GREEN6context/31DeepSeek+1ignored/8report, all exit0; fullsuite3810pass/50fail/15ignored exit101, all50failures in baseline; example exit0 and same sizes. No live providers tested. All other findings citation advisories. Runtime verifier probes ran zero tests: GNU link.exe first, then MSVC missing stddef.h after one setup correction. Setup limit exhausted; no further independent runtime retries. Only one blocker-specific source recheck is permitted; it cannot claim runtime proof. Parent's applicable checks continue; independent runtime proof remains unavailable.
