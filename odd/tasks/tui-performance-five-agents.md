# TUI performance with five agents

Objective: the Rust TUI stays responsive (no freezes) while it shows and controls up to 5 simultaneous agents.
Branch: `aether/optimizar-el-rendimiento-de-la-tui-de-269558` (base `main`). Delivery: `single-pr` (the user integrates).
Test runner: `node scripts/verify.mjs quick|full`; measurements: `cargo test --lib tui::perf -- --ignored --nocapture --test-threads=1` (from `src-tauri`, TEMP redirected as `verify.mjs` does).

## Specs

- S1. «Mejorar al máximo el rendimiento de la TUI de Aether (Rust) para que no se congele y pueda mostrar y controlar hasta 5 agentes simultáneos sin degradarse.»
- S2. «Hay que perfilar primero el render y el bucle de eventos de la TUI, y localizar dónde se gasta tiempo al redibujar, al procesar eventos y al leer la salida de los agentes. No hay evidencia previa de este trabajo en el repositorio: comprobarlo antes de asumir nada.»
- S3. «No commitear, stashear, descartar ni mover el trabajo sin commitear del usuario. No tocar la rama base directamente. No relajar protecciones de rutas, permisos ni validaciones existentes. No añadir dependencias sin necesidad justificada. Cambios acotados y revisables.»
- S4. «Proponer y aplicar las optimizaciones con mayor impacto (reducir redibujados, evitar trabajo repetido, limitar el procesamiento de salida).»
- S5. Acceptance: «La TUI responde sin bloqueos con 5 agentes simulados o reales. Las pruebas y el build del proyecto pasan, con su salida mostrada. Cada mejora de rendimiento va respaldada por una medición o queda marcada como no medida.»
- S6. Report: «Informe final con: cambios hechos por archivo, mediciones antes y después (si se pudieron tomar), comandos de verificación ejecutados con su salida real y lo que queda sin verificar.»
- S7. Finish: «Haz commit de todo tu trabajo en esta rama, en commits pequeños con mensajes Conventional Commits. No dejes cambios sin commitear.» «Ejecuta la verificación del proyecto y déjala en verde: los pasos de `.aether/project.json` si existe (`verify.quick` mientras trabajas, `verify.full` al final)». «No integres la rama ni publiques nada: de eso se encarga el usuario.»

## Tasks

- [x] T1 (S2) Measurement harness `tui::perf` and baseline with 1 and 5 agents. Route: inline (no writer reason). Commit: 580d1c4.
- [x] T2a (S1, S4) A reading of a session cleans only what it keeps (`aether::agents::act`, `Actors`, `last::modified`). Route: inline. Commit: 33fe524. Risk: item 3 (shared with `agent_status`); differential check L6.
- [x] T2b (S1, S4) The chat keeps the rows of its entries between frames (`chat::Laid`). Route: inline. Commits: 52cdb88, 57f6542 (fix found by its own test).
- [x] T2c (S1, S4) The idle work has its own deadline, and the mirror is read at a pace (`idle_at`, `MirrorPace`). Route: inline. Commit: f34afdc. RED/GREEN: L5.
- [ ] T3 (S5, S6, S7) Docs, `verify.mjs full`, independent verification (item 3), final report. Route: inline; verifier delegated (Verification trigger). Commit: pending.

## Log

- L1 (2026-11-25) Original request, verbatim: «Lee primero el handoff: C:\Users\diego\AppData\Local\agent-radar\aether/handoffs\269558.md». The handoff's objective, context, constraints, plan, acceptance and finish sections are quoted in S1–S7.
- L2 (2026-11-25) Prior evidence checked: no perf harness or profile of the TUI loop exists in the repository. Engram #783 (2026-11-17) is a read-only probe of pane redraw starvation under continuous input; nothing was changed then.
- L3 (2026-11-25) Map of the loop (`src-tauri/src/tui.rs`, `run_loop_hosted`): one thread reads input, syncs and draws. Suspects found by reading: (a) `observer::Session::mirror` clones the whole event store (up to 5000 events) and `Board::rebuild` re-derives every panel whenever the mirror key moves, which with busy agents is every 250 ms tick and every keystroke's frame; (b) the chat lays the whole conversation out again (`chat::drawn`) after every chat event, on top of the per-frame `chat::window`; (c) every frame redraws every panel; with an attached pane a frame is drawn for every 30 ms poll that saw output.
- L4 (2026-11-25) Baseline (debug build, 200×50, `tui::perf` on the base code f1d6657): the cost was not the copy (4.5 ms) nor the frame at rest (5.5 ms) but `detail::Model::build` → `aether::agents::observed`, which redacted the text of every event of the selected session: 535 ms with one session of 5000 events, 106 ms with five sessions of 1000. The loop with a session selected stayed 620–640 ms away from its input on every tick (1 agent; 86 % of the run) and 200–250 ms (5 agents; 94 %). A frame after a chat event cost 62 ms (whole conversation laid out again).
- L5 (2026-11-25) RED/GREEN of T2c, tests in `tui/tests.rs`: `input_that_changes_nothing_does_not_postpone_the_idle_tick`, `keys_typed_without_a_pause_do_not_postpone_the_output_of_the_attached_terminal`, `a_costly_reading_of_the_mirror_is_not_repeated_on_every_frame` (17 readings of 30 ms in 628 ms before). All three fail on the base code and pass on the change. T2a and T2b have no deterministic RED (their outcome is time); T2b's `the_rows_kept_between_frames_are_the_rows_a_first_layout_draws` pins the cache to a first layout and found a real bound defect (57f6542).
- L6 (2026-11-25) Differential check of T2a: a temporary probe (not committed) dumped `agents::tree` (with and without a digest store) and `agents::observed` for the ten test fixtures and a generated fleet of 3000 events with secrets, repeated call ids, sub-agents of both shapes, cut at six lengths. Base and change: the same 714106 bytes.
- L7 (2026-11-25) After (same harness, same machine, run right after the baseline): loop away from its input at most 73 ms (1 agent) and 63 ms (5 agents), 27 % and 22 % of the run; with a terminal attached p95 26 ms (was 80 ms); mirror reading with new events 51 ms / 26 ms (was 571 / 122); frame after a chat event 9.5 ms (was 62). Table in `docs/aether-tui.md`, «Performance with five agents».
- L8 (2026-11-25) Not measured: the time a real console takes to write a frame (the harness draws into a `TestBackend`), the release build, real agents. Known failing on the base too, unrelated: `tui::chat::panel::conversation::tests::context_says_what_the_model_sees_now` (expects a 2000-character limit, this machine's engine says 12000).
- L9 (2026-11-25) Receipt-driven development is off for this clone (`gentle-ai review mode status`: off, decided by clone_local): no native review was started.
