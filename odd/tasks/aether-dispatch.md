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
| T1 | S1 | inline | pending | — |
| T2 | S2 (worktree create/remove), S3 (diff) | inline | pending | — |
| T3 | S3 (settle predicate + watcher) | inline | pending | — |
| T4 | S1, S2, S3, S4 (tools in Aether, prompt, docs) | inline | pending | — |

Route evidence: one feature, units depend on each other (T4 needs T1-T3), so no Writer trigger; all inline.

## Log

- **L1 (2026-11-16, user request, verbatim excerpt):** "Desarrollar la capacidad de **Despacho y Recomendación de Agentes** de AETHER en `src-tauri`: 1. **Recomendador de agentes (Router):** Que Aether evalúe un encargo y sugiera el agente CLI ideal (Claude Code para UI/TUI/frontend; Gentle Shell/Codex para TDD/Rust backend riguroso; AGY para documentación/búsqueda rápida). 2. **Despacho en Worktrees (Misiones automáticas):** Un flujo que permita crear un worktree hermano aislado (`<repo>-worktrees/<slug>`), lanzar al agente allí mediante el ConPTY host nativo con su primer briefing (`start_agent`), y vigilar su diff al terminar sin tocar la terminal ni el árbol activo del usuario." Constraints: work only in `C:\Users\diego\Aether-dispatch`; no `git push`, no `git merge main`; git in tests only in temp dirs; atomic conventional commits; `cargo test --lib` green.
- **L2 (setup):** `C:\Users\diego\Aether-dispatch` and `feat/aether-dispatch` did not exist. Created them with `git worktree add ../Aether-dispatch -b feat/aether-dispatch main` (base 435d4bd). The only effect on `C:\Users\diego\Aether` is git metadata (`.git/worktrees/Aether-dispatch` and the new branch ref); its working tree was not touched.
- **L3 (decision, user override of ADR-09):** ADR-09 is open and recommends headless; DSP-09's anti-criterion is "Lanzar el TUI y teclear el briefing como hace hoy `start_agent`". The user explicitly asked for the ConPTY host and `start_agent`, so missions run **interactive**. Known costs: each new worktree may show the agent's folder-trust dialog (`deliver_later` already holds back and tells the user); there is no exit code as an end signal, so "finished" is exit-or-idle-after-activity. The folder is never pre-trusted by editing the user's agent config (HDL-05).
- **L4 (decision, router):** `gentle-shell` comes before `codex` for TDD/Rust backend work; both only when reported spawnable by the host. Default when nothing matches: Claude Code.
