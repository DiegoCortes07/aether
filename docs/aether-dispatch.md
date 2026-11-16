# AETHER dispatch: agent recommendation and worktree missions

AETHER can now suggest which CLI agent fits a task, and it can hand a task on an existing repository to an agent in a worktree of its own. The agent works on its own branch, next to the repository, and AETHER reports what it changed. The user's tree, checked-out branch and terminals are never touched, and nothing is merged.

Tracker: `odd/tasks/aether-dispatch.md`. Plan context: `docs/aether-copilot-plan.md` (ADR-01, ADR-02, ADR-09, WKT-10, DSP-09).

## Tools

| Tool | What it does | Writes |
|------|--------------|--------|
| `recommend_agent {task}` | Suggests a program among the ones the host can start, with the reason | Nothing |
| `dispatch_mission {repo, task, program?, slug?}` | Plans the worktree, asks once, then creates the worktree, starts the agent there and types its task | Worktree and branch, after the user's yes |
| `mission_status {mission?}` | Each mission of this run (by id or slug): agent, branch, worktree, state and its diff, read now | Nothing |

## Which agent (router)

`src-tauri/src/aether/dispatch/router.rs` is a pure function over the task's words and the host's `programs()` list.

| Kind of task | Words (examples) | Order tried |
|--------------|------------------|-------------|
| Interface | ui, tui, frontend, css, pantalla, componente, diseño | Claude Code, OpenCode, Codex, Gentle Shell, agy |
| Rigorous backend | tdd, test, pruebas, rust, cargo, backend, api, servidor | Gentle Shell, Codex, Claude Code, OpenCode, agy |
| Docs or quick search | documenta, readme, busca, investiga, resume | agy, Claude Code, OpenCode, Codex, Gentle Shell |
| No signal | — | Claude Code first |

- Accents and case are ignored.
- Words that name the interface outright (ui, tui, frontend, interfaz) count twice, so "una TUI en Rust con tests" is interface work.
- Ties go to the interface, then to the backend.
- Only programs that are available and are not a bare shell are suggested. When the ideal one is missing, the reason says so.
- A `program` the user names always wins (ADR-02: the user chooses, Aether suggests). It still has to be startable.

## A mission, step by step

1. **Checks, before anything exists.** The task gets the same checks as `start_agent` (one clean line, no leading `!`, at most 800 characters, the danger classifier).
   - The repository must be strictly inside a working root, be its own git top level and have at least one commit.
   - The slug comes from the task when it is not given. It is `[a-z0-9-]`, at most 40 characters.
   - The target folder and branch must not exist yet.
   - `<repo>-worktrees` must be a real folder, not a link.
   - At most 3 missions are watched at once.
2. **One question.** The confirmation names all of these:
   - The worktree path and the branch.
   - The base commit, and that uncommitted changes in the user's tree are not included.
   - The agent and why it was picked.
   - The task.

   It needs the keyboard (not voice). A dangerous task needs the exact phrase.
3. **Worktree** (ADR-01): `git worktree add -b aether/<slug>-<id> <repo-parent>/<repo-name>-worktrees/<slug> <HEAD>`. It runs from the repository with git's hooks and fsmonitor pinned off (`workspace::Runner`).
4. **Agent.** The `term_spawn` gate starts it in the worktree: the program allowlist, the working-root check, the ConPTY host and its Job Object, and the audit row. The user's yes to the mission answers that gate's own question.
   - If the agent cannot start, the worktree and its branch, which has no commits yet, are removed.
5. **First instruction.** `deliver_later` types the task once the agent is quiet. It never types into something that looks like a question to the user, such as the folder-trust prompt a new worktree may show.
6. **Watch.** From the moment the agent starts, its terminal is polled until the mission settles:
   - the terminal exited or disappeared,
   - or, once the task was typed, it went quiet for 2 minutes after it was seen working,
   - or 4 hours passed.

   Quiet at what looks like a question (a permission prompt) is not "finished". AETHER says once that the agent seems to be waiting for an answer and keeps watching. Only "parar todo" ends the watch; cancelling a chat turn does not. A mission holds one of the 3 slots only while its terminal is still alive.
7. **Report.** AETHER says the diff, read inside the worktree only through `verify::git`: the commits since the base, plus uncommitted and untracked files. Nothing is merged. `mission_status` gives the same diff on demand.

## Decisions and limits

- **Interactive, not headless.** ADR-09 is open and recommends headless. This feature runs the interactive agent in the ConPTY host because that is what was asked for. As a result:
  - There is no exit code to mark the end, so "finished" is exit or idle after work.
  - A new folder may show the agent's trust prompt. AETHER then holds the task back and tells the user. It never pre-trusts the folder by editing the agent's configuration.
- **"Aislado en su rama", never "sandbox".** A worktree shares refs, stash, config and hooks with the repository, and the agent's process has the user's permissions.
- **Kept, not deleted.** A mission with commits or uncommitted work is never removed. Delivery, merge and cleanup of finished missions are the user's.
- **Cancelling a chat turn while the task is still waiting to be typed drops the task**, as it already did for `start_agent` (`deliver_later` listens to the turn epoch). The watch keeps running, and the user can send the task with `message_agent`.
- **Missions live in memory.** They are not persisted across restarts yet. Their worktrees and branches stay on disk.
- Not in this feature: headless mode, the `AETHER.md` briefing file (BRF-08), running checks in the worktree (VER-01), delivery (REV-08).
