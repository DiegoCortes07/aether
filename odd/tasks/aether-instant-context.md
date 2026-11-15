# AETHER first-turn situational awareness
Provide fast, evidence-rich agent/project answers with a senior conversational voice.
Base: `435d4bd`; branch: `feat/aether-instant-context`; publication is not authorized.

## Specs

1. **S1 — Problem and outcome**

> Necesito resolver de raíz la lentitud, la falta de profundidad informativa y el tono de respuesta de AETHER al consultar sobre agentes activos y proyectos.
> 
>     ### 1. El Problema Actual
>     - **Latencia inaceptable:** Al preguntarle sobre un agente o proyecto, tarda demasiado en responder (suele quedarse atascado en bucles secuenciales de herramientas).
>     - **Respuestas vagas e incompletas:** Mientras que un agente externo (como AGY o Claude) puede ver de inmediato qué archivos se editaron, qué comandos corrieron y qué subagentes se
>     lanzaron, AETHER da respuestas genéricas y recortadas.
>     - **Tono desconectado:** O es demasiado robótico/seco, o se va por las ramas sin responder con naturalidad. Si Aether es nuestro centro de mando, debe ser omnisciente, rápido y
>     hablar con la solvencia de un colega senior.

2. **S2 — Immediate first-turn snapshot**

> 1. **Snapshot de Estado Instantáneo (Cero Latencia):**
>        - El estado de los agentes activos (`agent_status`, subagentes, últimos turnos, herramientas en curso, archivos modificados y errores) debe estar precalculado o disponible en
>        memoria de forma inmediata.
>        - Evita que el LLM tenga que hacer 3 o 4 llamadas secuenciales a herramientas solo para enterarse de qué está pasando. La telemetría clave debe inyectarse en el primer turno.

3. **S3 — Agent and project evidence**

> 2. **Visibilidad Omnisciente y Profunda:**
>        Cuando pregunte qué ocurre en mi PC o en un proyecto, AETHER debe conocer con precisión:
>        - **Objetivo actual:** La tarea o instrucción exacta que se le dio al agente.
>        - **Acción en vivo:** Herramienta exacta que está corriendo, comando en consola o si está esperando aprobación/permisos (`PermissionRequest`).
>        - **Impacto en código:** Archivos leídos, modificados o creados recientemente.
>        - **Linaje de subagentes:** Qué subagentes se invocaron, con qué misión y en qué estado están.
>        - **Estado del proyecto:** Si no hay agente activo, conocer el último commit, rama y cambios pendientes (`git status`).

4. **S4 — Senior conversational tone**

> ### 3. Personalidad y Tono de Respuesta (Estilo Gemini Senior)
> 
>     Configura el prompt del sistema y las instrucciones de AETHER para que su estilo de comunicación cumpla con lo siguiente:
> 
>     - **Conversacional y directo:** Habla como un colega de equipo brillante y cercano. No da rodeos ni introducciones vacías ("Claro, aquí tienes la información..."), va al grano con
>     naturalidad.
>     - **Personalidad simpática y empática:** Cercano, con buena onda y accesible. No suena como un robot ni como un log del sistema operativo.
>     - **Criterio de Staff / Senior Engineer:** Aterriza lo complejo sin perder rigor técnico. Si un agente está cometiendo un error, atrapado en un bucle o haciendo algo arriesgado,
>     AETHER no solo te lo describe: te explica el impacto con claridad y te sugiere qué hacer como un arquitecto senior.
>     - **Estructura digerible:** Explica lo que pasa en lenguaje humano y fluido, usando viñetas limpias para datos técnicos duros (archivos, errores, comandos) para que de un solo
>     vistazo se entienda todo.

5. **S5 — Acceptance checks**

> ### 4. Criterios de Aceptación
>     1. Consultar "¿Qué está haciendo el agente en X?" debe responder en un solo turno rápido y sin latencia perceptible.
>     2. La respuesta debe incluir el contexto real y detallado (prompt, archivos tocados, subagentes, bloqueos).
>     3. El tono debe sentirse natural, empático y técnicamente impecable (estilo Gemini Senior).
>     4. Asegurar que las pruebas en `src-tauri` (`cargo test --lib`) y frontend (`npm test`) pasen en verde.

## Tasks

- T1 [in_progress] (S1, S2, S5) Remove blocking host/session discovery from the turn path with an owned bounded snapshot and freshness; route: worker (context backstop), independent verify (risk 4); commit: pending.
- T2 [pending] (S1, S2, S3, S5) Include observed objectives, tool commands, file effects, subagent missions and blockers in the first provider request; route: worker after T1, independent verify (risk 2/3); commit: pending.
- T3 [pending] (S2, S3, S5) Prewarm guarded Git facts for inactive projects and report freshness/unavailability without query-time Git; route: worker after T1/T2, independent verify (risk 2/4); commit: pending.
- T4 [pending] (S1, S4, S5) Apply natural senior response guidance and prevent redundant discovery for snapshot-covered status questions without changing action semantics; route: worker after T1-T3, independent verify (risk 3); commit: pending.
- T5 [pending] (S1-S5) Run complete Rust/frontend acceptance, verify first-turn behavior and latency evidence independently, update docs and close tracking; route: parent + independent verify; commit: pending.

## Log

### L1 — Original request (verbatim)

Necesito resolver de raíz la lentitud, la falta de profundidad informativa y el tono de respuesta de AETHER al consultar sobre agentes activos y proyectos.

    ### 1. El Problema Actual
    - **Latencia inaceptable:** Al preguntarle sobre un agente o proyecto, tarda demasiado en responder (suele quedarse atascado en bucles secuenciales de herramientas).
    - **Respuestas vagas e incompletas:** Mientras que un agente externo (como AGY o Claude) puede ver de inmediato qué archivos se editaron, qué comandos corrieron y qué subagentes se
    lanzaron, AETHER da respuestas genéricas y recortadas.
    - **Tono desconectado:** O es demasiado robótico/seco, o se va por las ramas sin responder con naturalidad. Si Aether es nuestro centro de mando, debe ser omnisciente, rápido y
    hablar con la solvencia de un colega senior.

    ---

    ### 2. Requerimientos Técnicos y de Rendimiento

    1. **Snapshot de Estado Instantáneo (Cero Latencia):**
       - El estado de los agentes activos (`agent_status`, subagentes, últimos turnos, herramientas en curso, archivos modificados y errores) debe estar precalculado o disponible en
       memoria de forma inmediata.
       - Evita que el LLM tenga que hacer 3 o 4 llamadas secuenciales a herramientas solo para enterarse de qué está pasando. La telemetría clave debe inyectarse en el primer turno.

    2. **Visibilidad Omnisciente y Profunda:**
       Cuando pregunte qué ocurre en mi PC o en un proyecto, AETHER debe conocer con precisión:
       - **Objetivo actual:** La tarea o instrucción exacta que se le dio al agente.
       - **Acción en vivo:** Herramienta exacta que está corriendo, comando en consola o si está esperando aprobación/permisos (`PermissionRequest`).
       - **Impacto en código:** Archivos leídos, modificados o creados recientemente.
       - **Linaje de subagentes:** Qué subagentes se invocaron, con qué misión y en qué estado están.
       - **Estado del proyecto:** Si no hay agente activo, conocer el último commit, rama y cambios pendientes (`git status`).

    ---

    ### 3. Personalidad y Tono de Respuesta (Estilo Gemini Senior)

    Configura el prompt del sistema y las instrucciones de AETHER para que su estilo de comunicación cumpla con lo siguiente:

    - **Conversacional y directo:** Habla como un colega de equipo brillante y cercano. No da rodeos ni introducciones vacías ("Claro, aquí tienes la información..."), va al grano con
    naturalidad.
    - **Personalidad simpática y empática:** Cercano, con buena onda y accesible. No suena como un robot ni como un log del sistema operativo.
    - **Criterio de Staff / Senior Engineer:** Aterriza lo complejo sin perder rigor técnico. Si un agente está cometiendo un error, atrapado en un bucle o haciendo algo arriesgado,
    AETHER no solo te lo describe: te explica el impacto con claridad y te sugiere qué hacer como un arquitecto senior.
    - **Estructura digerible:** Explica lo que pasa en lenguaje humano y fluido, usando viñetas limpias para datos técnicos duros (archivos, errores, comandos) para que de un solo
    vistazo se entienda todo.

    ---

    ### 4. Criterios de Aceptación
    1. Consultar "¿Qué está haciendo el agente en X?" debe responder en un solo turno rápido y sin latencia perceptible.
    2. La respuesta debe incluir el contexto real y detallado (prompt, archivos tocados, subagentes, bloqueos).
    3. El tono debe sentirse natural, empático y técnicamente impecable (estilo Gemini Senior).
    4. Asegurar que las pruebas en `src-tauri` (`cargo test --lib`) y frontend (`npm test`) pasen en verde.

### L2 — Investigation and implementation boundaries

- AETHER's loop is separate from generic assistant lookups: `aether.rs:536-619` allows six model steps and three calls per step. Each step rebuilds world and enumerates selected-session transcript sources.
- `world::host_snapshot` synchronously asks the terminal host for sessions/programs; IPC connection/read timeouts can delay each model step. Persisted memory/project reads also occur in world assembly.
- Agent status already combines live events and derived digest evidence behind an explicit tool. Project-card cache validation still runs Git synchronously.
- Implement four reviewable behavioral slices, with tests/docs alongside each, aiming at about 400 authored lines per commit; report an honest overage instead of shrinking tests or formatting.
- Snapshot means bounded immediate telemetry plus owned background refresh for slow data, with observed time and missing/stale distinctions. Model/network latency is not claimed to be zero; instrument first-provider-call evidence and discovery-round counts.
- Preserve existing egress consent, redaction, root validation, user-control/confirmation and cancellation. Do not infer missing prompt text, permissions, file operations or subagents as observed facts.
- Do not stop the running Aether process or modify preexisting untracked `src-tauri/.tmp/`. Use a separate Cargo target: `.tmp/main-integration-check-435d4bd/src-tauri/target` is a previously populated isolated cache, not the locked original target.
- Run the requested `cargo test --lib`; run the `native_activity` integration fixture before `npm test` when needed. Existing ignored/live tests must remain explicit; do not weaken checks. RDD is off.
- Source edits will occur on the feature branch. No push, PR, merge to main, external model charges, or capture-policy expansion is authorized by this implementation request.
