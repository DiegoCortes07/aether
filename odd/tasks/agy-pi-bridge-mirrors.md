# agy-pi-bridge-mirrors

Objective: stop Gentle Shell sessions that run on Antigravity models from showing up twice (as pi sessions and as loose Antigravity agents), and fix the AETHER chat failures seen in the same transcript.
Branch: `fix/agy-pi-bridge-mirrors` (worktree `C:\Users\diego\Aether-worktrees\agy-pi-bridge-mirrors`, from `main` at a601aae). Delivery: ask-on-risk. Test runner: `cargo test --lib` in `src-tauri`.

## Specs

- **S1** — User request (verbatim): "si yo utilizo gentle shell, llamando a subagentes que sean de antigravity (gemin y demas), el sistema de aether no detecta al padre, o lo hace 2 veces, puesto que si aparecen los procesos dentro de aether, que son sus subagentes, pero tambien aparecen duplicados, como sin proyectos, y como agentes independientes. quiero eliminar esos errores para siempre."
  - Evidence (2026-11-22, on disk): the pi Antigravity bridge opens one native agy conversation per pi session that runs a Gemini model, for the parent and for each subagent. Each conversation's step 0 `USER_REQUEST` starts with `[The following is the system prompt of the pi session that spawned this conversation: ...]`. `~/.gentle-shell/agent/antigravity-bridge/sessions.json` maps `sid:<pi-session-id>@acp` to `conversationId`: 8 mirrors, the parent `01a2052b…` → `585db9eb…` and 7 subagents. `AgyWatcher` emitted each one as its own `agy:<conversation>` session with no project, because `history.jsonl` has no workspace for it.
  - Acceptance: an agy conversation that is a pi-bridge mirror (step-0 request starting with the bridge marker, or its `conversationId` listed in a bridge `sessions.json` next to a watched Gentle Shell root) produces no events at all: live, on startup snapshot, in `replay_history`, in ancestor replay, and in headless `replay_recent_history`. The pi session (already observed by `PiWatcher`, with its parent/subagent lineage and project) becomes the only record of that work. Ordinary agy conversations, Radar's own inference conversations, and native agy subagents keep their current behavior.
  - Assumption: native agy subagents spawned *inside* a mirror (discouraged by the bridge prompt) stay visible; their parent is the hidden mirror, so they show "Padre no observado".
  - Assumption: stored session records from before the fix are left as they are (no deletion of stored data).
- **S2** — User request (verbatim): "aqui hay varios errores, quiero que los identifiques, crees un worktree y comiences a iterar para eliminar tales errores". The errors seen in the transcript, besides S1:
  - S2a: the turn ran 8 exploration rounds with near-identical narration ("Voy a mirar ...") and ended with "No pude pensar ahora: DeepSeek devolvió una respuesta que no se pudo usar."
    - Root cause (mapped, `aether.rs` `think`): the model's own progress notes (`reply.say` of earlier steps) never reach later prompts, and no prompt says which step it is, so every step re-announces the plan. One provider error with code `invalid` (DeepSeek's generic bad response: empty JSON-mode content, odd finish reason, stream error, HTTP 400/422) ends the turn at once through `fallback_say`, with no retry, discarding all gathered evidence.
    - Acceptance: from step 2 on, each prompt carries a bounded `<progress>` block with "Step N of 10" and the notes already given this turn; step 1's prompt is unchanged. A step whose model call fails with `invalid` is retried once; a second failure still ends in the existing fallback (bounded, no loop).
  - S2b: "dispatch_mission  falló", yet the reply said "La tarea anterior era demasiado larga para lanzarla, así que se la mando resumida a un agente en su propia rama aislada. Radar te pedirá confirmarlo antes de crearla." with no successful dispatch behind it.
    - Root cause (mapped): `first_task` refuses tasks over 800 characters with "la tarea inicial es demasiado larga (máximo 800 caracteres)", which does not say how to recover. A reply without calls is published as-is, and nothing compares it with the action tools refused in the same turn.
    - Acceptance: the length refusal tells the model to call again with a task of at most 800 characters. When an action tool (one not in `READ_ONLY_TOOLS`) was refused in the turn and no later call of that tool got past its gates, the final answer ends with a factual line naming the tool and why it did not run. This changes the final text of turns with a refused action (accepted consequence of S2b).
  - S2c: the fallback list showed bridge-injected text as the user's own words: "tu último mensaje: «[The following is the system prompt of the pi session that spawned this conversation: ope…»" and "tu último mensaje: «Antigravity background task watcher: no writer observed on task-44, task-39 for a while (…»". Both come from mirror conversations; covered by S1.

## Tasks

| ID | Specs | Route | Status | Evidence |
|----|-------|-------|--------|----------|
| T1 | S1, S2c | inline | done | RED: `pi_bridge_mirrors_are_never_emitted_on_any_path` failed ("only the ordinary conversation replays") with the map unused; GREEN: `cargo test --lib agy` 80 passed. Full suite: same 53 failures as `main` baseline (+2 `engram::save` timing flakes that pass 3/3 in isolation). |
| T2 | S2a | inline | pending | |
| T3 | S2b | inline | pending | |

## Log

- **L1** (2026-11-22, user, verbatim): "aqui hay varios errores, quiero que los identifiques, crees un worktree y comiences a iterar para eliminar tales errores, ademas de cumplir lo que estaba solicitando en el chat de aether:" followed by a pasted AETHER chat transcript, whose request is S1.
- L2: Root cause for S1 confirmed on disk (see S1 evidence). The marker is the immediate signal (present when the bridge config has `systemPrompt: true`, the current setting); the `sessions.json` mapping covers `systemPrompt: false` and transcripts over the 16 MiB replay bound, where step 0 is never read.
- L3: a read-only explorer mapped the AETHER tool loop, the "No pude pensar ahora" fallback, and `dispatch_mission` failure handling; root causes are recorded under S2a/S2b. The real failure envelope is not on disk: `radar_memory.db` keeps only role and text of chat turns.
- L4: Baseline `cargo test --lib` on `main` a601aae has 53 failing tests (TUI mouse/terminal, aether::tests, workspace, persistence, direct panel); they are environmental on this machine and unchanged by this branch. List: scratch `base.txt`, not committed.
