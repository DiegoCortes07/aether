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

- T1 [done] (S1, S2, S5) Remove blocking host/session discovery from the turn path with an owned bounded snapshot and freshness; route: worker (context backstop), independent verify (risk 4); commit: pending.
- T2 [in_progress] (S1, S2, S3, S5) Include observed objectives, tool commands, file effects, subagent missions and blockers in the first provider request; route: worker after T1, independent verify (risk 2/3); commit: pending.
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

### L3 — T1 verification preparation

- No source edits or tests have run yet. Worker preflight found that generated-artifact scope must name the Cargo target and existing tests' unique fixture directories explicitly.
- Preserve all preexisting `src-tauri/.tmp/` entries. Authorize only new UUID fixture directories owned by the test run; redirect `TMP`, `TEMP`, and `TMPDIR` to the task-owned in-project runtime-temp directory, rather than allowing external temporary writes.
- T1 remains in progress; T2-T5 remain pending. These preparation stops are not RED results or implementation/test failures.

### L4 — Reproduced first-provider latency

- Added `aether::tests::first_provider_request_does_not_wait_for_host_discovery`, exercising public `say` with a gated fake terminal host and releasing the gate before assertions.
- RED observed: exit 101, 0 passed / 1 failed / 3018 filtered, exact assertion `provider waited for blocked host discovery`. Full log: `.tmp/aether-instant-context/T1/red.log`.
- Production code remains unchanged at this point; no GREEN or acceptance claim. The finished writer reported partial progress, not an exhausted correction budget; continued the same bounded T1 from this RED without resetting limits.

### L5 — Partial T1 and bounded-stop evidence

- Added initial `aether/snapshot.rs`, per-turn cached world/session context, and a missing-host wording adjustment. No implementation commit; docs and lifecycle/bounds coverage remain incomplete.
- Focused GREEN: first-provider slow-host regression passed 1/1 (`green-focused.log`).
- Focused aether suite timed out after 600 seconds without totals (`green-suite.log`); no automatic timeout retry. Reported failures: `the_prompt_is_byte_identical_for_the_same_world_and_history_whatever_the_conversation` and `a_working_root_must_be_absolute_local_and_not_the_system_or_the_whole_home`; `saved_selection_and_replaced_provider_apply_only_to_the_next_turn` remained waiting for a second world build.
- Fixture incident: `project_refuses_an_approved_root_replaced_by_a_symlink` wrote a test junction under original `src-tauri/target/ws-drift-<UUID>`, outside the declared generated surfaces. Parent did not clean or remove anything. Read-only incident check found no remaining `ws-drift-*` entries and no matching live Cargo/test processes; all children completed.
- T1 was incomplete and blocked pending explicit bounded continuation after the timeout/fixture incident. T2-T5 remain pending; no full `cargo test --lib`, frontend acceptance, independent verification or publication claim.

### L6 — Human-authorized bounded continuation

- User selected verbatim: `Continuar con la corrección acotada` (`authorize-t1-bounded-correction-two-rounds`).
- Authorized scope: same gentle-ai-worker corrects T1 and isolates its fixtures, at most two correction rounds, reruns checks and receives independent verification before T2-T5 resume automatically within the original scope. No reset of prior history, no publishing or weakening checks.
- All prior child tasks were completed and the read-only incident check found no remaining matching test processes before continuation.

### L7 — T1 corrected GREEN, independent verification pending

- Same worker completed T1 implementation using one of the two explicitly authorized correction rounds. Remaining allowance in this cycle: one round; never reset it.
- Added owned bounded snapshot with freshness, per-turn reuse, nonblocking cold query path and controlled worker shutdown; fixtures now remain in the authorized temp arrangement.
- Focused aether suite passed: exit 0, 398 passed, 1 ignored, 2622 filtered (`.tmp/aether-instant-context/T1/correction-1-final.log`). Former prompt/provider/root/junction failures passed individually; `git diff --check` passed.
- New bounds/freshness tests have GREEN evidence but no separate RED; preserve that limitation. Initial slow-host RED and GREEN are retained.
- T1 remains incomplete until independent risk-4 verification. Worker shutdown can wait for an in-flight host/filesystem call; this limitation is documented. T2-T5 and full acceptance remain pending.

### L8 — Independent inspection and required scratch permission

- Independent verifier found no concrete production defect and confirmed lifecycle/bounds/turn-context structure and GREEN evidence, but could not execute its required isolated quick check.
- Its mandatory preparer requires a fresh empty scratch directory under system temp outside the source repository, conflicting with the in-project-only permission supplied. No scratch, tests, or writes were attempted; this is unavailable proof, not a code failure.
- One scoped independent test remains unrun: `cargo test --lib aether::tests::first_provider_request_does_not_wait_for_host_discovery -- --exact` against the prepared candidate. No correction round consumed; one remains from L6.
- T1 was blocked awaiting the human's explicit permission for one named external temporary directory. Do not bypass the helper or claim independent clearance. T2-T5 remain pending.

### L9 — Session-scoped external verifier directory authorization

- User selected verbatim: `Autorizar esa carpeta temporal y continuar` (`authorize-external-t1-verify-directory`).
- Exact permitted target for this session only: `C:\Users\diego\AppData\Local\Temp\aether-instant-context-t1-verify-01a1dfe0`. Create/use that task-owned directory for the prepared candidate and required checks; no access to or alteration of unrelated temporary files. No overwriting an existing directory or blanket cleanup.
- Resumed the same independent verifier for the one pending quick check. Source code did not change after inspection; no implementation-correction round was consumed by this permission.

### L10 — Independent environment recovery and bounded stop

- The harness gives each subprocess a run-specific native temp root. The mandatory helper checks strict containment beneath `realpath(os.tmpdir())`, not merely Windows' physical Temp folder. Read-only diagnosis confirmed that standard TMP/TEMP/TMPDIR configuration to the granted task directory is supported without disabling any check.
- Corrected preparation succeeded: 653 files, 17,585,382 bytes; candidate at `C:/Users/diego/AppData/Local/Temp/aether-instant-context-t1-verify-01a1dfe0/p-6GGNK9/work`, base `01b4054`, with intended uncommitted source and new files. Input hashes and original source preservation matched.
- Independent Cargo attempt exited 101 BEFORE tests: clean PATH selected GNU `link.exe` while compiling proc-macro build scripts. Microsoft Visual Studio 2022 BuildTools is installed; no installation is needed or authorized.
- Subsequent verifier launch construction failed first through JavaScript escaping, then a quoted PowerShell pipeline (`ConvertTo-Json` not recognized). The parent wrote a tiny task-owned `msvc-quick-check.cmd` in the already-granted external directory to use installed VsDevCmd, verify the selected Microsoft linker and propagate the exact Cargo result without modifying source/guards.
- The final independent adapter launch exited 1 in 114 ms: `La sintaxis del comando no es correcta.` No MSVC confirmation or Cargo output; ZERO independent tests executed. Full log `.tmp/aether-instant-context/T1/verify/independent-01a1dfe0-adapter-slow-host.log`; receipt `independent-01a1dfe0-adapter-receipt.json`.
- No new production defect found; 398 writer tests pass (1 ignored), but independent runtime proof is unavailable. T1 is NOT cleared for commit or completion. T2-T5 have not begun. No feature source commit, push, or main merge occurred.
- All child tasks completed. Original HEAD/index/source candidate hashes and preexisting fixture entries were preserved by the verifier. No cleanup was attempted. Source-correction budget remains one of the two authorized rounds; do not reset it in a future continuation.
- Terminal result: Needs human decision for a new bounded continuation of the same verifier's Windows launch (without altering guards), or stop preserving the partial branch. Do not repeat checks automatically or claim the original feature is delivered.


### L11 — Explicit Windows-launch continuation

- User request verbatim: `si, continua`.
- Accepted the immediately preceding proposal: same independent verifier, at most TWO corrections of its Windows invocation, the one pending isolated quick check, then resume T2-T5 automatically. Existing T1 source-correction allowance remains one; this does not reset it or authorize publication.
- Parent confirmed all children completed and reconciled memory with the task file/current feature branch before continuing.
- Launch correction 1 removes parenthesized batch error-reporting (which interpolates tool paths containing parentheses) without weakening the exact-linker check. Native command invocation must use a Windows-normalized backslash script path, not forward slashes. No test result is assumed.


### L12 — T1 verified; T2 begins

- Independent T1 quick check passed in the prepared candidate: exit 0, 1 passed, 0 failed, 3020 filtered; 2.01s test time. Writer suite remains 398 passed / 1 ignored.
- Windows-launch continuation used 2/2 authorized corrections: native script path, then native backslash `ComSpec`. Official MSVC linker validated; no guards changed, no installs/network. Source correction allowance remains one.
- Receipt/log: `.tmp/aether-instant-context/T1/verify/independent-01a1dfe0-L11-round2-{receipt.json,slow-host.log}`. Verifier found no concrete T1 defect and confirmed source/fixture preservation; only tracker bookkeeping differed from prepared input.
- T1 is complete for its bounded portion of S1/S2/S5, not the entire feature. Record its commit immediately after creation. T2 now starts; T3-T5 remain pending.
