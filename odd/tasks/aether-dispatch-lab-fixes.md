# Aether dispatch lab fixes (campaign 2026-11-30)

Branch `fix/aether-dispatch-lab-fixes` from `main` a752401. Source request: `C:\Users\diego\Aether-dispatch-lab\PROMPT-fixes.md`; evidence in `C:\Users\diego\Aether-dispatch-lab\REPORT.md`, `evidence\`, `runs\tui1\screens.log` (read-only, never modify the lab except new test repos under `repos\`).

## Specs

Quoted verbatim from the request (Spanish kept as written).


S1. Resolución de conflictos con un agente de Aether.
Hoy, cuando `/merge <misión>` encuentra conflictos, aborta bien, pero solo dice «pídele al agente que integre main en su rama y resuelva los conflictos». Ya existe `resolve_worktree_conflicts` (src-tauri/src/aether/worktree_tools.rs:621, `run_resolve_conflicts` :761), que crea un worktree aislado, deja allí los marcadores y lanza un agente, pero solo es herramienta del modelo y `/merge` no la ofrece. Quiero:
  a) Que el rechazo por conflicto de `/merge` ofrezca, además del camino actual, lanzar un agente de Aether para resolverlo, con un comando escrito (p. ej. `/resolve <misión>`) que pase por `run_direct`, muestre tarjeta y pida «sí» como `/merge`.
  b) Que el agente reciba una tarea fija de Aether: conservar la intención de ambos lados; si no puede combinarlas sin perder trabajo, no elegir un lado, dejar la rama sin commit de merge y explicar qué decisión necesita del usuario. Al terminar debe ejecutar la verificación del proyecto (.aether/project.json) y hacer commit.
  c) Que antes de ofrecer integrar la rama resuelta, Aether compruebe por sí mismo (no por lo que diga el agente): que el commit de resolución tiene como padres la punta de la misión y la base; que no quedan marcadores de conflicto; y que cada archivo que estaba en conflicto contiene las líneas añadidas por ambos lados o el agente declaró explícitamente cuál se descarta. La tarjeta debe mostrar el diff de los archivos en conflicto.
  d) Que la rama resuelta se pueda integrar con `/merge` (o que el integrador ofrezca ese `/merge` al terminar) y que `/missions` y `mission_status` relacionen la misión original con su resolución.
  e) El agente que resuelve (el «integrador») es un trabajo interno de Aether, no un agente más del usuario:
     - No aparece en el radar, ni en la lista de agentes (`/agents`, la tecla `n`, el filtro, la vista de escritorio), ni cuenta en «N sesiones · M trabajando». Tampoco se le puede escribir con `/send` ni abrir con `/open` por error. Sus sesiones no se mezclan con las del usuario en la ficha de proyecto ni en las alertas.
     - Corre en segundo plano, como las operaciones de `background::Jobs` (src-tauri/src/aether/background.rs, chat-libre-segundo-plano): tras el «sí», Aether responde enseguida y el chat queda libre. El usuario puede seguir pidiendo cosas (otras misiones, `/missions`, preguntas) sin esperar.
     - En el chat aparece una única tarjeta de estado viva del integrador (misión, archivos en conflicto, programa y modelo, fase: preparando worktree → resolviendo → verificando → comprobación de Aether → listo / necesita tu decisión / falló, y el tiempo transcurrido) que se actualiza en su sitio, sin llenar el chat de mensajes. Al terminar deja un mensaje final con el resultado y el siguiente paso (`/merge …`).
     - Si el usuario pregunta a Aether «¿qué tal todo?» o «¿cómo va el integrador?», el modelo responde con datos reales: el estado del integrador (en el mundo del modelo, como hace `Jobs::world_text`) y el de las demás misiones y agentes visibles, sin inventar progreso. El «ahora» del integrador sale de lo observado (fase, commits, verificación), nunca de lo que el agente dice que hizo.
     - Un comando escrito (p. ej. `/integrador` o `/resolve` sin argumentos) muestra su estado y las últimas líneas de su terminal (enmascaradas). Otro permite detenerlo con tarjeta y «sí». «Parar todo» también lo detiene. Detenerlo nunca toca main ni la rama de la misión original.
     - Si el integrador se queda en un aviso de confianza o de permisos, Aether lo dice en la tarjeta («necesita tu respuesta») y ofrece cómo responder; no lo responde por su cuenta.
     - Los límites siguen valiendo: como mucho un integrador por repositorio a la vez (mismo criterio de `Jobs::start`), y cuenta para el máximo de 3 misiones activas. Si está lleno, se rechaza con el motivo antes de cualquier tarjeta.
     - Auditoría: filas propias de inicio, fin y parada, aunque el agente no se vea en el radar.

S2. Entrega de la tarea tras un aviso de confianza.
Claude Code, Codex y agy muestran «trust this folder» al arrancar en un worktree nuevo. `deliver_then` (src-tauri/src/aether.rs:3414) espera `task_wait` = 60 s (aether.rs:1318), no escribe sobre la pregunta (correcto) y se rinde con «parece estar preguntándote algo… dime cuando quieras que le pase la tarea». Al responder el aviso más tarde, la tarea solo llega con un turno nuevo del modelo, que parafrasea la tarea aprobada. Quiero:
  - mientras la pantalla sea una pregunta, que la espera no consuma el plazo de 60 s (con un tope total, p. ej. 10 min, y «parar todo» la sigue cancelando);
  - que al desaparecer la pregunta se entregue automáticamente el texto aprobado exacto, sin pasar por el modelo;
  - si aun así se rinde, que un comando escrito (p. ej. `/deliver <misión>`) reenvíe el texto aprobado exacto, con tarjeta, sin pedir al modelo que lo reescriba.

S3. Archivos de herramientas no deben bloquear `/merge`.
Un hook de Gentle AI crea `.atl/` sin seguimiento en cada worktree, y `/merge` lo rechaza como «2 cambios sin commitear… pídele al agente que haga commit», lo que llevaría basura de herramientas a la rama. `merge_ready` y la lectura de diff de `mission_status` deben ignorar las rutas sin seguimiento listadas en `integrate.regenerable` de .aether/project.json (como ya hace aether-worktrees integrate). Además, el mensaje debe distinguir «sin seguimiento» de «modificado» y no sugerir commitear archivos sin seguimiento que parezcan de herramientas.

S4. Falso negativo de eco en agy.
Con Antigravity CLI 1.5.20, Aether dijo «Escribí la tarea… pero no apareció en su entrada y no pulsé Enter», y el texto sí estaba en la línea `> ` de agy, bajo el banner «Introducing Gemini 4 Neon / esc to dismiss». Corrige la detección de eco (src-tauri/src/aether/first_task.rs y assistant/actions/echo.rs) para la entrada de agy, sin relajar la regla de no pulsar Enter sobre un diálogo.

S5. «sí» huérfano en la cola.
Un «sí» escrito mientras la tarjeta de `message_agent` aún se estaba generando quedó «en cola · espera a que respondas la pregunta» y, tras responder la pregunta con otro «sí», llegó al modelo como mensaje suelto. Una respuesta sí/no en cola nunca debe enviarse sola al modelo ni aplicarse a una pregunta distinta de la que había en pantalla al escribirla: descártala avisando.

S6. Slug cambiado sin preguntar.
Con `dispatch_mission slug=lab-h-dup` y la carpeta ya existente, Rust rechazó bien («ya existe»), pero el modelo reintentó por su cuenta con `lab-h-dup-2`. Si el usuario pidió un slug concreto y está ocupado, el modelo debe preguntar en vez de cambiarlo (instrucciones del modelo y, si se puede, que el rechazo de Rust lo diga).

S7. Ruta con `..` en `/mission`.
`/mission "C:\...\repos\calc\..\calc" tarea` llegó a la tarjeta, mientras que las carpetas de inicio rechazan `..` («Indica la carpeta por su ruta completa, sin «..»…»). Aplica la misma regla al repositorio de `dispatch_mission` y de `/mission`.

S8. Informe tras `/stop`.
Tras `/stop` de una misión, el informe dice «el agente terminó (código 1)». Si la terminal la detuvo el usuario con `/stop` (o stop_agent), el informe debe decirlo.


S9. Fuera de alcance (verbatim):
- El sandbox de Codex que bloquea `git commit` en worktrees (pide permiso porque los metadatos están en <repo>/.git/worktrees). Solo documenta en docs/aether-dispatch.md que las misiones de Codex necesitan esa aprobación.
- No cambies las garantías actuales de `/merge`: commit exacto de la tarjeta, `--no-ff`, abortar en conflicto, nunca push ni cambio de rama.


S10. Pruebas y aceptación (verbatim):
- Por cada requisito, una prueba RED que reproduzca el fallo descrito, luego el arreglo y la prueba en verde. Para S1, S2 y S3, además, una prueba por la interfaz pública (`run_direct` / comando escrito) que compruebe salida, filas de auditoría y estado de git.
- S1 de punta a punta: dos misiones que cambian la misma línea de README; `/merge` de la segunda ofrece `/resolve`; el integrador resuelve en segundo plano; `/merge` de la rama resuelta deja ambos cambios en main; y un caso en que la resolución borra un lado debe ser rechazado por la comprobación de Aether (S1c).
- S1e: mientras el integrador trabaja, (1) no aparece en el radar, `/agents` ni el recuento de sesiones; (2) el chat acepta y responde otro mensaje y otro comando (p. ej. `/missions` y una pregunta) antes de que termine; (3) «¿qué tal todo?» devuelve la fase real del integrador y el estado de las demás misiones; (4) la tarjeta de estado cambia de fase en su sitio, sin mensajes nuevos por cada paso; (5) detenerlo deja main y la rama original con el mismo commit y el mismo estado.
- Ejecuta la verificación del proyecto (.aether/project.json, verify.quick mientras trabajas y verify.full al final; recuerda TEMP fuera de AppData).
- Actualiza docs/aether-dispatch.md y docs/aether-tui-commands.md con los comandos nuevos y los mensajes cambiados.
- Commits pequeños Conventional Commits en una rama propia; no hagas push ni merge a main.
- Cierra con: qué S# quedaron hechos, cómo los verificaste y lo pendiente.

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S3, S10 | inline | done (RED 3 fail → GREEN 294 pass direct+dispatch+deferred_integrate) | cbe8f6c |
| T2 | S7, S10 | writer W1 worktree lab-small-dispatch (context backstop) | done (W1: RED/GREEN 4 focused; modules 727 pass, only u6 prompt-size env failure) | e863f6b |
| T3 | S8, S10 | writer W1 | done (W1: typed /stop, chat stop_agent, failed-kill rollback) | e863f6b |
| T4 | S6, S10 | writer W1 | done (W1: explicit-slug refusal + RULES line) | e863f6b |
| T5 | S4, S10 | writer W2 worktree lab-echo-queue | done (W2: split-repaint mechanism reproduced; lab host transcript unavailable) | c2d52bf |
| T6 | S5, S10 | writer W2 | done (W2: 332 pass first_task/actions/tui::chat) | c2d52bf |
| T7 | S2, S10 | writer W3 worktree lab-deliver | done (W3: 5 focused pass, /deliver) | 18878e9 |
| T8 | S1a-S1d, S10 | writer W4 worktree lab-resolve | done (7a4da41; verify blockers fixed 06eb9d0; 17 S1 tests pass) | 7a4da41, 06eb9d0 |
| T9 | S1e, S10 | writer W4 (same unit) | done (7a4da41 + 06eb9d0) | 7a4da41, 06eb9d0 |
| T10 | S9 docs (Codex sandbox note), S10 docs | inline | done | 73503a7 |
| T11 | S10 verify.full, end-to-end checks, close | inline + verify | done (verify.full #3 at 06eb9d0: lib 4680 pass/0 fail/20 ignored, worktrees crate ok, npm 64/64) | a125c12, 34b9483 |

Delivery: forecast well above 400 authored lines (S1 alone is a new feature); strategy `ask-on-risk`; work-unit commits per task on this branch, no push/merge.

## Log

L1 (user, 2026-11-30): «necesito que implementes lo siguiente, lee el archivo C:\Users\diego\Aether-dispatch-lab\PROMPT-fixes.md» — the file content is the Specs above.
L2 (explore mx3yh6b0): stop_all does not cancel background::Jobs; approved task text lives only in memory (MissionRequest.task); dispatch/integrate.rs `regenerable` ignores project config; no agy fixtures; echo matcher is substring on whitespace-stripped text.
L3 (parent): context backstop at 150k tokens fired after T1; T2-T9 go to four parallel writers in linked worktrees C:/Users/diego/Aether-worktrees/lab-{small-dispatch,echo-queue,deliver,resolve} (branches fix/lab-*, base cbe8f6c); parent merges them into fix/aether-dispatch-lab-fixes and runs the seam check.
L4 (parent): u6_prompt_injection prompt-size test passes on base cbe8f6c with TEMP=C:\Users\diego\.aether-test-temp; workers failed it with longer TEMP subpaths (the temp path is part of the prompt) -> environment, recheck in seam/full run.
L5 (parent): units committed in worktrees and cherry-picked: e863f6b (W1), c2d52bf (W2), 18878e9 (W3, conflicts resolved by union), 69fab9a (W4) in progress with 8 conflicted files resolved by a worker; W4 unit is ~1,100 lines (whole S1 feature, one commit).

L6 (parent): seam: S5 made launch_handoff_esc_after_poll_while_choose_worker_is_busy (asserted a queued sí reaches the model) fail; test updated to S5 rule in a125c12.
L7 (parent): verify.full #1 failed only u6 (prompt 65,696 > 65,536 bytes; base ~65,531). S6/S7 model text moved/condensed in 34b9483 -> 65,527 bytes.
L8 (verify mx43i0qs): S1 blockers: failed kill orphaned integrator; both-sides check fooled by pre-existing duplicate and broad Aether-Drop; markers only in conflicted files and lone ======= false reject. One correction by W4 -> 06eb9d0 (6 regression tests). Independent re-verify mx44jgqz timed out (asked for access outside its worktree): unavailable, not retried; parent ran the 17 S1 tests: all pass.
L9 (parent): verify.full #2: 4678 pass, 2 project-card tests failed under concurrent load (status partial vs available); 3/3 pass in isolation; no unit touched project_card.
L10 (parent): final verify.full #3 at 06eb9d0, no concurrent load: EXIT 0 (lib 4680 passed, 0 failed, 20 ignored; npm test 64/64). Not done: real end-to-end run with real agents through tools/ptydrv (automated run_direct tests with a fake host cover S1/S2/S3); no push/merge. Lab worktrees C:/Users/diego/Aether-worktrees/lab-* and branches fix/lab-* kept for the user to remove.