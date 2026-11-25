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

- [ ] T1 (S2) Measurement harness `tui::perf` and baseline with 1 and 5 agents. Route: inline. Commit: pending.
- [ ] T2 (S1, S4) Apply the optimizations the baseline points at, each with its before/after. Route: inline. Commit: pending.
- [ ] T3 (S5, S7) `verify.mjs full` green, final report. Route: inline. Commit: pending.

## Log

- L1 (2026-11-25) Original request, verbatim: «Lee primero el handoff: C:\Users\diego\AppData\Local\agent-radar\aether/handoffs\269558.md». The handoff's objective, context, constraints, plan, acceptance and finish sections are quoted in S1–S7.
- L2 (2026-11-25) Prior evidence checked: no perf harness or profile of the TUI loop exists in the repository. Engram #783 (2026-11-17) is a read-only probe of pane redraw starvation under continuous input; nothing was changed then.
- L3 (2026-11-25) Map of the loop (`src-tauri/src/tui.rs`, `run_loop_hosted`): one thread reads input, syncs and draws. Suspects found by reading, to be measured in T1: (a) `observer::Session::mirror` clones the whole event store (up to 5000 events) and `Board::rebuild` re-derives every panel whenever the mirror key moves, which with busy agents is every 250 ms tick and every keystroke's frame; (b) the chat lays the whole conversation out again (`chat::drawn`) after every chat event, on top of the per-frame `chat::window`; (c) every frame redraws every panel; with an attached pane a frame is drawn for every 30 ms poll that saw output.
