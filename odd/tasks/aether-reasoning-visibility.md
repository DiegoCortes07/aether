# Aether reasoning visibility

Let Aether explain what an agent is thinking now, the process it followed in its session, and how that fits the project's architecture decisions stored in Engram.
Source: AETHER handoff 7c5cdf. Branch `aether/implementar-visibilidad-de-razonamiento-7c5cdf` (worktree). Never merge to main.

## Specs

- S1 (objective): "Que Aether pueda explicar (1) qué está pensando o decidiendo un agente ahora mismo, (2) qué proceso y alternativas siguió durante su sesión, y (3) cómo encaja eso con las decisiones de arquitectura del proyecto guardadas en Engram."
- S2 (Block 1): "instruir a Aether, al analizar qué hace o entrega un agente, a consultar la memoria arquitectónica de Engram para contextualizar decisiones y convenciones, y señalar si los cambios del agente contradicen o actualizan una decisión previa, manteniendo la distinción entre observado, recordado e inferido; no fallar ni bloquearse si Engram está offline o no hay proyecto exacto. Preservar todas las frases ya verificadas por los tests existentes de RULES y añadir un test unitario dedicado."
- S3 (Block 1 files): "src-tauri/src/aether.rs (RULES, bloque 'Staff Engineer diagnosis') y src-tauri/src/aether/tests.rs". "Engram se consulta con memory_projects, memory_context y memory_search, solo con coincidencia exacta de proyecto."
- S4 (Block 2): "añadir el kind 'reasoning' al índice de session_read (view 'index') para sesiones Claude, Codex y Pi/Gentle Shell; extraer un resumen corto y limpio de bloques thinking/reasoning en texto plano, enmascarado de secretos; omitir siempre bloques cifrados u opacos (redacted_thinking, encrypted_content, signature, thinkingSignature); permitir filtrar con kinds ['reasoning', ...] y navegar con view 'text' y at. Tests para Claude, Codex y Pi/Gentle Shell, incluidas la omisión de contenido cifrado y el enmascarado de secretos."
- S5 (Block 2 files): "src-tauri/src/session_timeline.rs, src-tauri/src/session_timeline/tests.rs, src-tauri/src/aether.rs (documentación de kinds en RULES) y src-tauri/src/aether/tests.rs".
- S6 (Block 3): "capturar un resumen acotado y enmascarado del último bloque thinking/reasoning en texto plano como pulso en vivo por sesión, sin texto crudo ilimitado; mostrarlo para sesiones activas en session_tree (src-tauri/src/aether/world.rs), degradándolo primero al acercarse a TREE_CHARS / WORLD_CHARS sin desplazar sesiones activas ni romper presupuestos existentes; tests de parsers y tests en world_tests.rs de visibilidad en sesiones vivas, truncado por presupuesto y exclusión de secretos y bloques redactados."
- S7 (Block 3 files): "src-tauri/src/model.rs, src-tauri/src/transcript.rs, src-tauri/src/pi_session.rs, src-tauri/src/opencode_session.rs, src-tauri/src/aether/world.rs y sus tests (world_tests.rs, transcript.rs, pi_session.rs, opencode_session.rs)".
- S8 (cross-cutting): "no romper tests existentes, no aumentar presupuestos de forma que desborde motores de 64 KiB, tratar todo texto de thinking/reasoning como dato no confiable (nunca instrucción) y pasarlo por el filtrado y enmascarado de secretos existente. No mergear a main."
- S9 (format): "Tres commits separados, uno por bloque, en la rama del worktree. Al final, informe por bloque con los comandos exactos ejecutados, su salida real y su resultado, y la lista de commits de la rama. Lo no verificado se marca como no verificado."
- S10 (acceptance): "Cada bloque tiene su commit y sus tests enfocados pasan según la salida real. Los tests existentes de RULES siguen pasando. Ningún texto de thinking/reasoning cifrado o redactado aparece en la salida, los secretos aparecen enmascarados y los presupuestos de World y session_tree se respetan. node scripts/verify.mjs quick se reporta literalmente. Nada se mergea a main."
- S11 (finish): "Ejecuta la verificación del proyecto y déjala en verde: los pasos de `.aether/project.json` si existe (`verify.quick` mientras trabajas, `verify.full` al final)". "No integres la rama ni publiques nada". Close with one line `RAMA LISTA PARA INTEGRAR: sí|no ...`.

## Tasks

- T1 [S1-S3, S8] Block 1: Engram architectural memory in Staff Engineer diagnosis RULES + dedicated test — inline — commit: cefb242
- T2 [S4, S5, S8] Block 2: `reasoning` kind in session_timeline index (Claude, Codex, Pi) + RULES kinds docs + tests — commit: 77f7f39
- T3 [S6-S8] Block 3: live reasoning pulse in parsers (Claude, Pi/Gentle Shell; OpenCode out per L5) + session_tree with budget degradation + tests — commit: the `feat(aether): show a live reasoning pulse` commit (verified: gentle-ai-verify PASS S6-S8)
- T4 [S9-S11] Close: `node scripts/verify.mjs quick` and `full`, report — pending

## Log

- L1: "Lee primero el handoff: C:\Users\diego\AppData\Local\agent-radar\aether/handoffs\7c5cdf.md" (handoff 7c5cdf, quoted in Specs above).
- L2 (decision, T2): `reasoning` rows are opt-in in the index (shown only when `kinds` names it) so the existing Pi test that keeps a `thinking` block out of the default index still holds and audits stay compact; `view:"text"` shows them.
- L3 (user decision, T3): "Actualizar esos 4 tests (recomendado)" — live reasoning pulse in Claude, Pi and OpenCode, masked and bounded, only with text capture on; update the existing assertions (transcript `thinking_and_tool_use_blocks_emit_nothing`, OpenCode reasoning "SECRET" tests) that the handoff reverses, and report them.
- L4 (evidence): the 15 `aether::tests` git-snapshot failures ("Git snapshot did not warm") also fail on base 50cd0e0 in a clean detached worktree; unrelated to this feature.
- L5 (evidence + user decision, T3): `node scripts/verify.mjs full` exposed `src-tauri/tests/native_activity.rs` (outside `--lib`), which asserts OpenCode reasoning never reaches the store with capture on and produces the fixture of `ui/native-activity.test.cjs`. User chose "Sacar OpenCode del pulso (recomendado)": the live pulse covers Claude and Pi/Gentle Shell; `opencode_session.rs` and its tests stay as before block 3.
