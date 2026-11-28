# Aether with claude-haiku-5-5: latency, timeouts, code accuracy and live detection

Objective: close the four gaps measured with `claude-haiku-5-5` (Q4 timeout, repeated retries on a missing session, answers from `World` instead of code, `claude -p` sessions invisible without hooks) and re-measure. Branch: `fix/aether-haiku-latency-live-detection`. Delivery: `ask-on-risk`, work-unit commits. Test runner: `cargo test --lib` (TEMP redirected outside AppData), `node scripts/verify.mjs quick`.

## Specs

- **S1** Timeout on multi-step code questions (Q4). Question: "¿Por qué se eliminó la app de escritorio (web/Tauri) y por qué [lib] en src-tauri/Cargo.toml usa solo crate-type = ["rlib"]?". Aether failed at `120056 ms` with `"No pude pensar ahora: Claude Code no respondió dentro del límite de tiempo."` Acceptance: "Cero timeouts en Q4"; coverage in Q4 equal to or above the baseline.
- **S2** "Evitar reintentos repetidos en el mismo turno sobre un `session_id` que ya devolvió `session not found`, y optimizar el uso de herramientas de búsqueda/lectura para reducir rondas de `claude -p`." Acceptance: "Reducción clara de latencia en Q3 y Q8" (Q3: 53.7 s, Q8: 81.4 s); coverage in Q3 equal to or above the baseline.
- **S3** "Ajustar las reglas/guía del asistente para que, cuando se pregunte cómo está implementado un mecanismo del proyecto, consulte el código fuente aunque `World` ya mencione el concepto de alto nivel." Q2 ("¿Cómo funcionan los frenos de seguridad, permisos y auditoría de acciones del asistente AETHER?") expected `AUTORIZO PELIGRO`, `action_audit_log`, `keyring`, `radar_memory.db`. Acceptance: coverage in Q2 equal to or above the baseline.
- **S4** A real `claude -p ... --permission-mode dontAsk` started in `C:\Users\diego\Aether` outside `--terminal-host` and without HTTP hooks (`/hooks/claude`) must be detected by `Tailer` ("Live session detected by Tailer: false (after 30046ms)" today). Acceptance: "Detección en vivo de la sesión `claude -p` nueva por `Tailer` en Q7 y Q9."
- **S5** Acceptance checks: "`node scripts/verify.mjs quick` y los tests unitarios relevantes de `aether`, `assistant_claude` y `tailer` en verde." Re-evaluate Q1-Q6 and Q7-Q10 (with a real `claude -p` agent running in parallel) with `claude-haiku-5-5` and compare against `baseline.jsonl` / `scope3-baseline-live.jsonl` with `node scripts/aether-compare.mjs`.
- **S6** (2026-11-28, goal): "lograr que aether tenga un tiempo menor en todas las pruebas vs baseline, ademas de lograr que la cobertura de aether mantenga la calidad o la supere. integra todas las buenas practicas que consideres adecuadas para lograrlo." Also: "me gustaria que lo probaras no solo con claude, dentro de aether tambien tengo deepseek, y tambien la api key de claude!" Acceptance: for every question Q1-Q10, Aether time < baseline time and coverage >= baseline coverage; measured with the `claude`, `anthropic-api` and `deepseek` engines.
- Assumption: the capture harness used for the original Aether answers is not in the repository; a new ignored live test reproduces the run (T1).

## Tasks

| ID | Specs | Route | Status | Evidence |
| --- | --- | --- | --- | --- |
| T1 | S5 | inline | done | `aether/eval_live.rs` (ignored test), last commit of the branch |
| T2 | S4 | inline | done | b36a34d; tailer/transcript/claude_origin tests; live: detected after 6510 ms |
| T3 | S2 | inline | done | 564722c; RED on base, GREEN after; Q8 live 33.4 s |
| T4 | S3 | inline | done | 564722c; Q2 coverage 75% (baseline 50%) |
| T5 | S1 | inline | done | 564722c; Q4 0 timeouts in 4 runs, 100% coverage |
| T6 | S5 | inline | done | comparison in L7 |
| T7 | S6 | inline | in progress | rules as cached system prompt, Haiku low effort, prefetch, announce-only nudge, harness engines |

- T1: ignored live evaluation test that asks a battery to Aether with a chosen Claude model over an in-process observer, optionally with a real `claude -p` agent in parallel, and writes JSONL for `aether-compare`.
- T2: hook-free discovery of new Claude transcripts in `Tailer`; `sdk-cli` (`claude -p`) counted as native, not Gentle Shell (`sdk-ts`); tool use visible for a hook-free session.
- T3: a session id that came back not found is not read again in the same turn.
- T4: rules: implementation questions are answered from the code even when `World` names the concept, AETHER/Radar included.
- T5: Q4 root cause and fix (reproduce first with T1).
- T6: re-evaluation and comparison report.

Routes: inline (no writer reason: units depend on one shared harness and run sequentially on one machine where cargo builds cannot run in parallel).

## Log

- L1 (2026-11-28) User request, verbatim: see the mission "Mejorar latencia, timeouts, precisión de código y detección en vivo en Aether (evaluado con claude-haiku-5-5)" (pasted in full in the session; evidence files under `C:/Users/diego/.gemini/antigravity-cli/brain/7c165fdb-59f0-4c46-b5f5-efb017404035/scratch/`).
- L2 Mapping: `Tailer` only follows paths handed to `watch()` by `/hooks/claude` or backfill (tailer.rs:101, collector.rs:160); it never scans `~/.claude/projects`. Real transcripts in `C--Users-diego-Aether`: 34 `sdk-ts` (Gentle Shell), 28 `cli`, 1 `sdk-cli` (the scope-3 live `claude -p`). `ClaudeOrigin` drops any `sdk-*` in a cwd with a live Gentle Shell.
- L3 Mapping: `Limits.timeout` (120 s) is per `claude -p` call; the turn has no deadline; `claude -p` runs with `--tools ""`, so one call is one generation. "No pude pensar ahora" means no source had been recorded when the call timed out.
- L4 Mapping: `session_tool_routed` (aether.rs:2450) retries every store; `ReadProgress::record` ignores not-found results, so the same id can be asked every step.
- L5 Mapping: `RULES` (aether.rs:652) lets the first turn answer without tools when `<world>` covers the question (:656); the code rule (:676) is scoped to «en este proyecto».
- L6 Q4 could not be reproduced: four runs with the harness on the unchanged code answered in 20.7-44.7 s with 100% coverage; every `claude -p` call took 3-15 s and the final synthesis up to 28 s. The 120 s failure was one stalled call before any evidence (the message is only produced when no source was recorded). Fix: one fresh try for a call that times out before any evidence; plus fewer rounds. Latency is dominated by model rounds (5-7 s each): Q3 took 12 rounds before the fix, with one-word searches and the same file read page by page in consecutive rounds.
- L7 Re-evaluation (2026-11-28, `claude-haiku-5-5`, effort default, AETHER reading a clean worktree at 515c51d so its `git diff` matched the baseline's clean tree; outputs in `C:\Users\diego\Aether-worktrees\.aether-eval\`):
  - Q1-Q6 vs `baseline.jsonl`: coverage Q1 75/75, Q2 75/50, Q3 60/60, Q4 100/100, Q5 50/50, Q6 50/50 (mean 68% vs 64%; the original Aether run was 33%). Time Q1 12.3 s, Q2 90.1 s, Q3 38.3 s (was 53.7 s), Q4 41.3 s (was a 120 s timeout), Q5 24.1 s, Q6 28.8 s; baseline mean 18.7 s, Aether mean 39.1 s.
  - Q7-Q10 with a real `claude -p` in parallel: "Live session detected by Tailer: true (after 6510ms)", the session stayed visible for all four questions; Q7 names the agent's task and files, Q9 its tools (Read, Grep) and no subagents/worktree. Time Q7 38.1 s, Q8 33.4 s (was 81.4 s; 64.4 s in the live run), Q9 19.1 s, Q10 18.9 s.
  - An earlier live run in the main checkout (dirty tree) took 141.8 s on Q8: AETHER read the uncommitted diff of this very change. Not a product regression; the harness doc now says to point it at a clean checkout.
- L8 Checks: `node scripts/verify.mjs quick` ok (cargo check, worktrees crate, 48 node tests); `cargo test --lib` 4599 passed, 0 failed, 20 ignored (TEMP outside AppData). RED: with base `aether.rs`/`context.rs` the 8 new loop and rule tests fail, the 2 preservation tests pass. Not done: native review (RDD) and a second full evaluation pass to measure variance; Q2 got slower (11 s from World, wrong, to 90 s reading code, right).
- L9 (S6) Measured per `claude -p` call: 2.4 s fixed (1.3 s CLI start, ~1 s API) whatever the prompt size when cached; output ~200 tokens/s. In real turns `cacheRead` was 2438 on every call: the 57 KB rules rode inside the always-different message and were never cached. Planning steps produced 600-1150 output tokens for ~200 visible (hidden thinking); final answers 2700-4700 (14-23 s). Replayed final prompt of Q5 x3: CLI default effort ~13 s/2300 tokens, medium ~10 s, low ~5.6 s/720 tokens, same coverage 2/4.
- L10 (S6) Changes: the Claude CLI gets AETHER's stable prefix as `--system-prompt-file` (cached; also drops the CLI's agentic system prompt, which caused `<invoke:Read>` leaks); Haiku turns on `claude`/`anthropic-api` default to low effort (launch advice keeps the table default); reads the question names (files, README pages, a why-history, distinctive-name searches, git state for agent questions) run before the first step through the guarded dispatch; a final reply that only announces work is asked once more.
- L11 (S6) Q1-Q6 after the system prompt and low effort (seconds / coverage %), baseline 18.6/75, 26.1/50, 22.8/60, 17.1/100, 9.0/50, 18.3/50: claude CLI 27.8/100, 68.7/25, 33.7/40, 27.3/80, 20.2/50, 14.1/0; anthropic-api 6.9/75, 40.1/25, 25.1/100, 12.9/80, 5.2/50, 12.1/25; deepseek 2.7/75, 42.7/50, 29.8/100, 13.6/100, 4.8/50, 7.8/25.
