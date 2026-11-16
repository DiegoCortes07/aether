# AETHER dispatch: agent recommendation and isolated worktree missions

Objective: AETHER suggests the right CLI agent for a task and dispatches it into an isolated sibling worktree, then reports the diff.
Branch: `feat/aether-dispatch` (worktree `C:\Users\diego\Aether-dispatch`, created from `main` 435d4bd). Delivery: ask-on-risk; push/PR/merge are the user's.
Test runner: `cd src-tauri && cargo test --lib` (TDD: RED by a wrong-value stub, then GREEN).

## Specs

- **S1 — Router.** "Que Aether evalúe un encargo y sugiera el agente CLI ideal (Claude Code para UI/TUI/frontend; Gentle Shell/Codex para TDD/Rust backend riguroso; AGY para documentación/búsqueda rápida)."
  - Pure function over the task text and the host's `programs()` list; returns program id, label and a reason.
  - Only spawnable programs (available, not a bare shell) are suggested; when the ideal one is missing, the next in its fallback order is used and the reason says so.
  - An explicit `program` from the user always wins (ADR-02: "el usuario elige y Aether sugiere").
  - Read-only tool `recommend_agent {task}`.
- **S2 — Worktree mission.** "Un flujo que permita crear un worktree hermano aislado (`<repo>-worktrees/<slug>`), lanzar al agente allí mediante el ConPTY host nativo con su primer briefing (`start_agent`), y vigilar su diff al terminar sin tocar la terminal ni el árbol activo del usuario."
  - Location per ADR-01: `<repo-parent>/<repo-name>-worktrees/<slug>`; branch `aether/<slug>-<shortid>` from the repo's `HEAD` (`commit_base`).
  - The repo must be a git top level with a commit, strictly inside a working root; slug is `[a-z0-9-]`, 1..40; an existing target folder is refused; a pre-existing link at `<repo>-worktrees` cannot redirect the worktree out of the root.
  - Everything is validated before anything is created. One keyboard/voice-free confirmation covers worktree + spawn + first instruction; the task gets the same checks as `start_agent` (shared helper).
  - Spawn goes through the existing `term_spawn` gate and audit; the first instruction through `deliver_later`. If the spawn fails, the worktree and the (commit-less) branch just created are removed.
  - Uncommitted changes in the user's tree are not part of the mission (stated in the confirmation).
- **S3 — Diff watch.** Read-only: every git command runs with `cwd` = the mission worktree, through `verify::git` (pinned, bounded). The diff = committed `commit_base..HEAD` + uncommitted/untracked status.
  - "Al terminar": the agent's terminal exited, or it went idle after observed activity; hard lifetime cap; cancelled by "parar todo". Then AETHER says the summary.
  - Read-only tool `mission_status {mission?}` returns the same summary on demand.
- **S4 — Docs and prompt.** New tools are in `RULES` and in `docs/aether-dispatch.md`.

Non-goals (this feature): headless mode, `AETHER.md` briefing file (BRF-08), verification checks in the worktree (VER-01), delivery/merge, multi-mission queue, deleting a branch with commits.

## Tasks

| ID | Specs | Route | Status | Commit |
|----|-------|-------|--------|--------|
| T1 | S1 | inline | done (RED 8/8 → GREEN) | 2e8b180 |
| T2 | S2 (worktree plan/create/remove), S3 (diff) | inline | done (RED 8/8 → GREEN) | 952c2ad |
| T3 | S3 (settle predicate) | inline | done (RED 3/4 → GREEN) | 489fb41 |
| T4 | S1, S2, S3, S4 (tools in Aether, watcher, prompt, docs) | inline | done (RED 5/6 by disabling routing → GREEN) | 1b8e8d3 |
| T5 | S2, S3 (review fixes: slot leak, cancel_turn, waiting-at-question, watch from spawn) | inline | done (RED 3/9 against 1b8e8d3 → GREEN) | see Log L9 |

Route evidence: one feature, units depend on each other (T4 needs T1-T3), so no Writer trigger; all inline.

## Log

- **L1 (2026-11-16, user request, verbatim excerpt):** "Desarrollar la capacidad de **Despacho y Recomendación de Agentes** de AETHER en `src-tauri`: 1. **Recomendador de agentes (Router):** Que Aether evalúe un encargo y sugiera el agente CLI ideal (Claude Code para UI/TUI/frontend; Gentle Shell/Codex para TDD/Rust backend riguroso; AGY para documentación/búsqueda rápida). 2. **Despacho en Worktrees (Misiones automáticas):** Un flujo que permita crear un worktree hermano aislado (`<repo>-worktrees/<slug>`), lanzar al agente allí mediante el ConPTY host nativo con su primer briefing (`start_agent`), y vigilar su diff al terminar sin tocar la terminal ni el árbol activo del usuario." Constraints: work only in `C:\Users\diego\Aether-dispatch`; no `git push`, no `git merge main`; git in tests only in temp dirs; atomic conventional commits; `cargo test --lib` green.
- **L2 (setup):** `C:\Users\diego\Aether-dispatch` and `feat/aether-dispatch` did not exist. Created them with `git worktree add ../Aether-dispatch -b feat/aether-dispatch main` (base 435d4bd). The only effect on `C:\Users\diego\Aether` is git metadata (`.git/worktrees/Aether-dispatch` and the new branch ref); its working tree was not touched.
- **L3 (decision, user override of ADR-09):** ADR-09 is open and recommends headless; DSP-09's anti-criterion is "Lanzar el TUI y teclear el briefing como hace hoy `start_agent`". The user explicitly asked for the ConPTY host and `start_agent`, so missions run **interactive**. Known costs: each new worktree may show the agent's folder-trust dialog (`deliver_later` already holds back and tells the user); there is no exit code as an end signal, so "finished" is exit-or-idle-after-activity. The folder is never pre-trusted by editing the user's agent config (HDL-05).
- **L4 (decision, router):** `gentle-shell` comes before `codex` for TDD/Rust backend work; both only when reported spawnable by the host. Default when nothing matches: Claude Code. Words that name the interface outright (ui, tui, frontend, interfaz) count twice so "una TUI en Rust con tests" routes to Claude Code, as S1 says for TUI work.
- **L5 (decision, worktree):** folder `<slug>` as ADR-01 says (refused if it exists) and branch `aether/<slug>-<6 hex>` as WKT-10 says. The worktree path is computed from the canonical repo path; a `<repo>-worktrees` that resolves elsewhere (junction/symlink) is refused. `remove` only undoes a clean worktree whose branch is still at `commit_base` (`branch -D` is safe then: no unique commits).
- **L6 (decision, one confirmation):** `dispatch_mission` always asks (`ask_op`, keyboard only because `voice_ok` only admits `CreateProject`). On yes, `run_op` writes the audit row, creates the worktree, then issues the `term_spawn` proposal with `confirm_only` and executes it with the same yes, so the spawn is audited as user-approved and still passes the allowlist and root checks. The first instruction goes through `deliver_then` (new: `deliver_later` plus a continuation) with `automatic=false`; the watcher starts only after the instruction was typed.
- **L7 (decision, settle):** settled = terminal exited or gone, or idle ≥ 120 s after output was seen within 5 s, or 4 h cap; "parar todo" (epoch) ends the watch. A failed `list()` is not "gone". If the trust prompt holds the task back, no watcher starts; `mission_status` still reads the diff.
- **L8 (T4 evidence):** T4 code was written before its integration tests (`dispatch/tools_tests.rs`); RED was then checked by renaming the three `run_tool` arms (5 of 6 tests failed; the RULES one is independent) and GREEN restored. Shared task checks were extracted into `Aether::first_task` and reused by `start_agent` (existing `start_agent` tests are the regression guard).
- **L9 (review fixes, supersedes part of L7):** an advisory review found four defects in 1b8e8d3, now fixed with tests:
  - (a) A mission whose task was held back (the trust prompt in the new folder) never settled and held one of the 3 slots until a restart. Now a mission is active only while its terminal is listed and alive.
  - (b) `cancel_turn` bumped the shared `epoch` and silently ended every watch. Watches now use `mission_epoch`, which only `stop_all` bumps.
  - (c) Quiet at a permission prompt was reported as finished. Now `looks_like_question(tail)` or `waiting_sessions` re-arms the watch, and AETHER says it once.
  - (d) The watch started only after delivery, so with a trust prompt the end was never reported. It now starts at spawn, and silence counts only after the task was typed.
  - The dead `self.stop` check in `run_dispatch` was removed: `say_scoped` resets `stop` before answering.
  - Independent verifier (Risk item 2, guards): S1-S4 pass, no blockers. Its probe for the dangerous-task phrase is committed as `a_dangerous_mission_task_needs_the_exact_typed_phrase`. Its advisories were accepted without change: the TOCTOU window between the link check and `worktree add` needs a racing local process, and `term_spawn` re-checks the canonical path; a turn cancel drops a not-yet-typed task, as `start_agent` already did (documented). RDD is off for this clone (`clone-local: off`), so no native review was started. `review assess` tier: high.
  - RED was observed by stashing the fix: 3 of 9 tool tests failed. The cancel test was first racy: cancel and exit fell inside one poll, so it passed on the old code. A 300 ms pause after `cancel_turn` fixed the race.
