# Gentle Shell launch profile/model and agent tabs in the launch picker

Objective: a Gentle Shell launch from AETHER runs with the chosen profile and model; the launch picker explains its recommendation itself, one tab per recommended agent; the chat shows the chosen model clearly.
Branch: `aether/corregir-en-aether-que-gentle-shell-810399`. Delivery: work-unit commits on this branch, no push. Tests: `cargo test --lib` (src-tauri, TEMP outside AppData), `node --test scripts/aether-profile-extension.test.cjs`; final `node scripts/verify.mjs full`.

## Specs

- S1. "Que al lanzar Gentle Shell desde Aether se aplique el perfil y el modelo que el usuario eligió, en lugar de quedarse en el perfil por defecto claude-only y en Opus."
- S2. "Que el perfil solo se actualice al usar /profile, sin que el lanzamiento lo establezca." Read with the context ("el perfil enviado desde Aether a Gentle Shell nunca se aplica; solo cambia tras entrar al comando /profile") as the symptom to remove: the launch itself sets the session profile, without opening /profile. Assumption: the launch never changes Gentle Shell's global default profile (only /profile "Make default" does).
- S3. "Rediseñar el popup de recomendación de agentes: la explicación de la recomendación debe verse dentro del propio popup, no en el chat, y el modelo elegido debe mostrarse en el chat de forma más clara."
- S4. (objective 4 truncated in the handoff) Plan: "añadir las pestañas por agente con sus descripciones". Acceptance: "Las pestañas de todos los agentes recomendados aparecen y muestran su descripción."
- S5. Design chosen by the user (2026-11-24) for the popup: "Pestañas por agente (Recomendado)": "Una pestaña por cada agente disponible para la tarea, el recomendado primero con ★. La pestaña activa muestra la descripción del agente, por qué encaja y sus modelos. ←/→ cambia de pestaña y con ello el agente que se inicia; Gentle Shell mantiene sus pasos perfil → modelo → esfuerzo."
- S6. Design chosen by the user for the chat: "Tarjeta de elección (Recomendado)": "Un recuadro compacto con una fila por dato (agente, modelo y esfuerzo, perfil, tarea) y el aviso de confirmación en el borde. El modelo va destacado."
- S7. Acceptance: "Un lanzamiento de Gentle Shell con perfil y modelo elegidos deja la sesión con ese perfil y ese modelo, verificado por una prueba o por el registro de la sesión." "Las pruebas relevantes pasan y su salida se reporta tal cual; si alguna no se ejecuta, se indica explícitamente."

## Tasks

- [x] T1 (S1, S2, S7) stale terminal host replaced before a launch (`build` in `hello`, `host_stale`). Route: inline. Commit `e13e7af`.
- [x] T2 (S1, S2, S7) extension binds the profile through gentle-pi's attachment and publishes it. Route: inline. Commit `7cc71df`.
- [ ] T3 (S3, S4, S5) launch picker: one tab per startable agent of the task's chain, ★ on the router's pick, description and "Por qué" inside the popup, ←/→ switches the agent that launches; the chat no longer says "Por qué se recomienda". Route: inline (one behaviour across launch_selection.rs, provider.rs, keys.rs, tui.rs, panel.rs: shared files, no parallel writer reason).
- [ ] T4 (S3, S6) chat choice card «Elección de inicio» replacing the one-line «Escogiste el modelo…». Route: inline.
- [ ] T5 (S7) full verification (`node scripts/verify.mjs full`) and report.

## Log

- L1 (2026-11-24, handoff `810399.md`): "1) Que al lanzar Gentle Shell desde Aether se aplique el perfil y el modelo que el usuario eligió, en lugar de quedarse en el perfil por defecto claude-only y en Opus. 2) Que el perfil solo se actualice al usar /profile, sin que el lanzamiento lo establezca. 3) Rediseñar el popup de recomendación de agentes: la explicación de la recomendación debe verse dentro del propio popup, no en el chat, y el modelo elegido debe mostrarse en el chat de forma más clara. 4 [truncado]" Context: "el usuario pide ver prototipos de diseño para ambos cambios."
- L2 Root causes (evidence): session `00f0870b…` log shows `model_change antigravity/gemini-4-neon`, then `claude-bridge/claude-sonnet-5-5` 230 ms later (Gentle Shell's own-start switch), then AETHER's `bind solo-gemini`, and no switch back. The running terminal host (pid 44552) started 2026-11-23 18:44, before `24d7811` (23:34), and kept writing its old extension. gentle-pi 5's status card reads an in-process store that a bare `appendEntry` never fills (checked with the real gentle-pi 5.0.0 modules: label `claude-only-balanced` → `solo-gemini (session)` with the fix).
- L3 (2026-11-24) User picked "Pestañas por agente (Recomendado)" and "Tarjeta de elección (Recomendado)" from the prototypes.
- L4 T1/T2 checks: `cargo test --lib -- terminal:: observer::build_id assistant::actions` 161 passed; `cargo test --test terminal_host` 11 passed; extension tests 24 passed (4 fail on the base source).
