# Aether: launch that runs, task delivered with Enter, purpose per agent, clearer chat

Branch `fix/aether-launch-delivery-purpose-chat` from `main` d8b5301. Delivery: `ask-on-risk`. Runner: `cargo test --lib` in `src-tauri` with TEMP/TMP/TMPDIR set to `C:\Users\diego\Aether-worktrees\.aether-test-temp-dl`.

## Specs

S1. «aether no envia mi peticion por un error, arreglalo» — the chat showed `dispatch_mission  falló · 419 ms`, then «No se ejecutó: dispatch_mission — Bloqueado por seguridad: pide enviar, subir o exponer credenciales o claves», and the model's retry printed as text (`<invoke name="dispatch_mission"><parameter name="repo">…`) instead of running.
  a) A reply that carries a bare `<invoke name=…>` / `<parameter name=…>` tool call is leaked tool markup: it is never shown as the answer and the model is asked again, like the other leaked forms.
  b) Ordinary Spanish that uses «clave» as "important" («punto clave», «archivos clave», «es clave») is not a credential. A refusal names the words that triggered it, so the model can reword. Credentials with a way out stay refused.
S2. «al momento de que yo le digo a aether: "crea un agente para x, y un agente para y", si los crea, pero no les termina de enviar la peticion, por lo que debo yo entrar en los terminales para darle a ENTER, hay que arreglar eso». Observed messages: «Escribí la tarea en la terminal del agente nuevo (claude), pero ahora parece estar preguntándote algo y no pulsé Enter…» and «Escribí la tarea en la terminal del agente nuevo (agy), pero no apareció en su entrada y no pulsé Enter…». Enter still never answers a real dialog.
S3. «cada agente que se cree, deberia tener un apartado para permitirte ver PARA QUE es ese agente, tipo, poner un resumen del prompt que envia (el handoff) aether en esa parte para guiarme, o poner el mensaje que solicita ESE AGENTE en especifico».
S4. «quisiera que me ayudaras a reestructurar la vista del chat, que se sienta mejor al usuario, hay informacion referente a las acciones que puede realizar aether que podriamos mostrar al usuario.»

## Tasks

- [x] T1 S1a — inline — leaked `<invoke>` markup re-asks the model — ba7403f (RED observed: 1 test failed on base)
- [x] T2 S1b — inline — «clave» as an adjective; refusal names its words — 712c953 (RED observed: 2 failed on base). Risk: item 2 (guard)
- [x] T3 S2 — inline — first-task delivery judges the host's rendered screen (vt100 mirror), transcript as fallback — d2b4e41 (RED observed: 2 e2e tests failed with the screen read disabled). Risk: item 2 (never answer a dialog with Enter)
- [x] T4 S3 — inline — «Para qué» on the launch picker, the choice box, a delegation's card; recommend row names its request — 8ca97dc, b5a4861
- [x] T5 S4 — inline — chat welcome guide with what AETHER can do; repeated tool rows fold — ff8b635
- [x] Independent verifier for T2 and T3 (high-risk item 2): 2 blockers found, fixed in da95e0d, recheck: both fixed

## Log

L1 (2026-12-01, user): «necesito que arregles lo siguiente, ademas de realizar la peticion original que le habia enviado a aether, en este chat, aether no envia mi peticion por un error, arreglalo y luego cumple todo lo que le pedi, ademas, quisiera que me ayudaras a reestructurar la vista del chat, que se sienta mejor al usuario, hay informacion referente a las acciones que puede realizar aether que podriamos mostrar al usuario.» Pasted: the original request to AETHER (S2, S3) and its transcript (S1).
L2: the second brief the model wrote does not trip the guard by itself (probe: `Max` for «push» only); with edits off the handoff is not built, so the refusal came from the first attempt, whose text is not stored anywhere. The retry was never run: it was printed as `<invoke>` text, which `leaked_native_tools` does not detect.
L3: explorer map of delivery: `tail` is `strip_ansi` of the byte ring, not the vt100 mirror the host keeps (terminal/host.rs:484, terminal/mirror.rs). Echo = 24-char needle on one transcript line; question = keywords over the last 15 lines after removing echo lines, which slides the window onto an old trust dialog.
L4: T1–T5 implemented inline (each a small understood change; no writer reason). RDD is off for this clone (`gentle-ai review mode status`: clone_local off), so no native review. The terminal host is a long-lived process: a host started by an older build refuses `screen` and the transcript is judged as before until it restarts.
L5: open, not done: two launches in one model reply still share the single `Pending` slot (`stage_launch` replaces the first); the user reported both agents were created, so their path did not hit it. The exact first brief refused on 2026-12-01 is not stored anywhere; T2 fixes the likeliest reading («clave» as "key") and makes any future refusal name its words.
L6: full suite `cargo test --lib --no-fail-fast` on ff8b635: 4691 passed, 3 failed (windows_timeout_kills_process_tree_and_grandchild, owned_health_stop_join_releases_port, the_terminal_shows_a_live_observer…); each passed alone (load flakiness, two already recorded as such).
L7: independent verifier: BLOCKER «palabra clave del banco» + «envía» passed as `None` («palabra» was a key-point noun); BLOCKER `Mirror::rows()` kept the blank bottom rows, so a dialog at the top of a 30-row screen fell outside the 15 rows `looks_like_question` reads, and a task starting with a dialog's words already on screen counted as its echo (Enter into the dialog). Fixed in da95e0d (rows end at the last written row, `drawn_end`; rows on screen before the typing never count as the echo; «clave» followed by a service/place stays a credential); recheck by the same verifier: both fixed, positive control still delivers. Affected suites after the fix: 207 passed.
