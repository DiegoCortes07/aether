# Fallback progress fragment, old terminal host launch, calls JSON as text

Objective: fix three AETHER bugs with regression tests: a progress fragment shown as the final answer after a provider fallback, a launch aborted by an older terminal host, and model `calls` JSON shown as plain text without running.
Branch: `aether/fix-fallback-progress-final-a07139` (worktree `C:\Users\diego\Aether-worktrees\fix-fallback-progress-final`, base `main`). Small Conventional Commits; never push; never touch the main checkout's uncommitted changes; keep Radar's confirmation guards. Verify: `node scripts/verify.mjs quick` while working, `node scripts/verify.mjs full` at the end.

## Specs

- **S1.** "cuando el proveedor principal falla o agota el tiempo a mitad de un turno y responde un proveedor de respaldo, la respuesta final que ve el usuario es solo un fragmento de progreso (ej. «Ya tengo lo necesario… Cierro la respuesta») en vez de la síntesis completa."
- **S2.** "tras un fallback la respuesta final es siempre la síntesis completa (si el respaldo devuelve un fragmento de progreso, con o sin calls, continuar el bucle)"
- **S3.** "al lanzar un agente con dispatch_mission falla con «El host de terminales es de una versión anterior y no admite el directorio de Cargo compartido. Cierra sus terminales y vuelve a pedir el inicio.» y se deshace el worktree; no debe ocurrir: o se ofrece la opción al usuario (por ejemplo cerrar/reiniciar terminales desde el propio flujo) o se ejecuta sin más, degradando sin el directorio de Cargo compartido."
- **S4.** "Con un host de terminales de versión anterior el lanzamiento no falla con ese mensaje ni deshace el worktree sin ofrecer alternativa."
- **S5.** "una respuesta del modelo con forma {"say":..., "calls":[...]} (incluso con comillas simples o dentro de un say) se mostró al usuario como texto plano y las llamadas (stop_agent, dispatch_mission) no se ejecutaron, aunque el texto decía que se hacía; el motor debe parsear/validar esa salida, ejecutar las llamadas o reintentar, y nunca mostrar JSON de llamadas como respuesta ni afirmar acciones no ejecutadas."
- **S6.** "un JSON de calls mal formado o con comillas simples se normaliza y ejecuta o se reintenta, nunca se muestra como respuesta."
- **S7.** "Añadir pruebas de regresión para los tres bugs y ejecutarlas." / "Con proveedor principal en timeout y respaldo respondiendo, el usuario recibe la síntesis completa y no un fragmento de progreso, verificado con codex, claude y antigravity como modelos del motor."

## Tasks

- T1 — S1, S2, S7 — fallback continues the loop to a full synthesis; regression test — inline — commit: pending
- T2 — S3, S4, S7 — launch degrades without the shared Cargo dir on an older terminal host; regression test — inline — commit: pending
- T3 — S5, S6, S7 — calls JSON (single quotes, embedded in say, fenced) is normalized and run or retried, never shown; regression tests — inline — commit: pending
- T4 — S7 — run `node scripts/verify.mjs full` and the live engine check with codex, claude and antigravity; final report — inline — commit: pending

## Log

- **L1.** User request (handoff `C:\Users\diego\AppData\Local\agent-radar\aether\handoffs\a07139.md`): "Reproducir, corregir y dejar con pruebas de regresión tres bugs de AETHER. Bug 1: cuando el proveedor principal falla o agota el tiempo a mitad de un turno y responde un proveedor de respaldo, la respuesta final que ve el usuario es solo un fragmento de progreso (ej. «Ya tengo lo necesario… Cierro la respuesta») en vez de la síntesis completa. Bug 2: al lanzar un agente con dispatch_mission falla con «El host de terminales es de una versión anterior y no admite el directorio de Cargo compartido. Cierra sus terminales y vuelve a pedir el inicio.» y se deshace el worktree; no debe ocurrir: o se ofrece la opción al usuario (por ejemplo cerrar/reiniciar terminales desde el propio flujo) o se ejecuta sin más, degradando sin el directorio de Cargo compartido. Bug 3: una respuesta del modelo con forma {"say":..., "calls":[...]} (incluso con comillas simples o dentro de un say) se mostró al usuario como texto plano y las llamadas (stop_agent, dispatch_mission) no se ejecutaron, aunque el texto decía que se hacía; el motor debe parsear/validar esa salida, ejecutar las llamadas o reintentar, y nunca mostrar JSON de llamadas como respuesta ni afirmar acciones no ejecutadas."
