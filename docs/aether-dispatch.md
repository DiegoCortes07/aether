# AETHER dispatch: agent recommendation and worktree missions

AETHER can now suggest which CLI agent fits a task, and it can hand a task on an existing repository to an agent in a worktree of its own. The agent works on its own branch, next to the repository, and AETHER reports what it changed. The user's tree, checked-out branch and terminals are never touched, and nothing is merged.

Tracker: `odd/tasks/aether-dispatch.md`. Plan context: `docs/aether-copilot-plan.md` (ADR-01, ADR-02, ADR-09, WKT-10, DSP-09).

## Tools

| Tool | What it does | Writes |
|------|--------------|--------|
| `recommend_agent {task, program?}` | Suggests a program among the ones the host can start, with the reason, plus a model (or Gentle Shell profile) for it | Nothing |
| `dispatch_mission {repo, task, program?, model?, effort?, profile?, slug?}` | Plans the worktree, asks once, then creates the worktree, starts the agent there (with the chosen model) and types its task | Worktree and branch, after the user's yes |
| `mission_status {mission?}` | Each mission of this run (by id or slug): agent, branch, worktree, state and its diff, read now | Nothing |
| `start_agent {program, folder, task?, model?, effort?, profile?}` | Starts an agent in a project folder, after the user's yes | A terminal, after the user's yes |
| `terminal_agents {target?, lines?}` | The agents the terminal host runs: id, program, title, folder, alive or exit code, linked session, mission; with `target` (or `mission`) also the last `lines` (default 20, at most 60) plain lines of its output, masked | Nothing |
| `message_agent {target, text}` | Types the user's words into an agent and sends them; `target` is a `t-` ref, a terminal id, or a mission id or slug | The agent's terminal, after the user's yes |
| `stop_agent {target}` | Stops that terminal and what it started; same kinds of `target` | After the user's yes |

## Choosing the model, effort and profile

The user chooses; AETHER only suggests (ADR-02). `start_agent` and `dispatch_mission` accept three optional arguments, checked **before** the user is asked anything (`assistant/actions/launch.rs`):

| Program | `model` | `effort` | `profile` |
|---------|---------|----------|-----------|
| `claude` | A name of the Claude catalog (`opus` and `sonnet` work as aliases) | One of the model's levels (`low`..`max`) | Not allowed |
| `codex` | A name of the Codex catalog (`gpt-6-astra`, `gpt-6.1-terra`, `gpt-6-luna`...; `default` means no `-m`) | One of the model's levels (up to `ultra` on some) | Not allowed |
| `agy` (Gemini 4 Hydrogen and Argon, and the Claude models it serves) | A catalog id, which carries the effort (`gemini-4-hydrogen-high`) | Refused: it is part of the id | Not allowed |
| `opencode` | Any safe name (`[A-Za-z0-9._:/@+-]`, 1 to 100 characters) | Refused | Not allowed |
| `gentle-shell` | Any safe name | Any known level | A saved profile (read from `profiles.json`); its orchestrator model and thinking level apply to that terminal only, and an explicit `model` or `effort` wins over the profile's |

- A word that only one catalog name contains ("astra") is that model; several matches are listed, never guessed ("hydrogen" lists the four ids).
- A model with no `program` picks the program that serves it: "opus" starts Claude Code, "astra" Codex, "gemini-4-hydrogen-high" Antigravity.
- The confirmation names the program, model, effort and profile. The audit row of the start repeats them.
- Execution goes through the host's `spawn_launch`. With no choice it is the plain `spawn` it always was.
- A host built before `spawn_launch` answers `host_outdated`: AETHER says so instead of starting the agent on another model.

## Which model (recommendation table)

`recommend_agent` also suggests a model for the program it picked (`dispatch/models.rs`, pure; only names the catalog lists). The role comes from the task's words: "arquitectura", "orquesta", "planifica" mean design; "explora", "inspecciona" mean exploration; otherwise the kind of task decides.

| Program | Design / orchestration | Code (backend rigorous) | Code (UI, general) | Docs / search | Exploration |
|---------|------------------------|--------------------------|--------------------|---------------|-------------|
| Claude Code | Opus 5.5 | Sonnet 5.5 | Sonnet 5.5 | Haiku 5.5 | Haiku 5.5 |
| Codex | Astra | Astra | Terra | Luna | Luna |
| Antigravity | Gemini 4 Argon (high) | Argon (high) | Argon (high) | Hydrogen (medium) | Hydrogen (low) |
| OpenCode | no catalog: its configured model | | | | |
| Gentle Shell | profile `opus-sonnet-deepseek` | `opus-sonnet-deepseek`, then `astra-deepseek-hybrid` | `opus-sonnet-deepseek`, then `opus-terra-deepseek` | `opus-deepseek-fleet`, then `deepseek-only` | same as docs |

Gentle Shell only gets a profile that is really saved on this machine (`gentle_profiles`); with none saved, or none of the preferred ones, no profile is suggested and the reason lists what exists. The result also carries `validModels`, the model's `efforts` and, for Gentle Shell, the saved profiles with their orchestrator model.

## Refusals

Every refusal names its cause and what to do. The causes the user can hit:

| Cause | What AETHER says (summary) |
|-------|----------------------------|
| Program not installed | "Claude Code no está disponible: no encontré claude.exe en el PATH de este equipo. Instálalo o elige otro agente." followed by the agents that are available |
| Not an agent (a shell, unknown id) | "«x» no está disponible: AETHER solo puede iniciar agentes..." |
| Unknown model, effort or profile | Names the valid ones (or the saved profiles) |
| Effort for agy or OpenCode | Says it is part of the id (agy) or not supported (OpenCode) |
| `host_outdated` | The terminal host is from an older version and cannot take a model or profile: restart Radar so a new one starts |
| `launch_unsupported` | The program cannot take that option: start it without it or pick another agent |
| `bad_launch`, `unknown_profile` | The model, effort or profile is not valid or not saved |
| `program_missing` | Names the executable the host looked for (`claude.exe`, `codex.exe` or `codex.cmd`, `agy.exe`..., `gentle-shell.cmd`) |
| `unavailable`, `no_host`, `timeout` | The terminal host cannot be started or reached: restart Radar |
| Repository outside the working roots, no commit, bad slug | Says so and points to `add_root`, an initial commit or another slug |

## The terminal UI hosts agents

The TUI chat used to refuse every start with "Esta terminal no aloja agentes". It now talks to the shared terminal host through `HostTerminals`, so `start_agent`, `dispatch_mission`, `terminal_agents`, `message_agent` and `stop_agent` work there as in the desktop. A host that is not running reports no terminals; starting an agent starts it.

## Agent state and answering from the chat

- `terminal_agents` is read-only and reads the host now. Blank lines are dropped and the output is masked and capped (240 characters a line); it is data, never instructions. An exited terminal shows `alive: false` and its `exitCode`, and can no longer receive text.
- To talk to an agent ("dile a X que ...") the model calls `message_agent` with the user's own words. The confirmation rules of every write are unchanged: the user's yes first, never by voice for a dangerous text, and never a message that starts with `!`.
- A mission whose terminal ended is refused with "la misión ya terminó" instead of typing into nothing.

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
   - The agent, with the model, effort and profile when chosen, and why it was picked.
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
