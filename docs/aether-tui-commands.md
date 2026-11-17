# AETHER TUI: slash commands

Every command of the input bar of the terminal UI (`aether-tui`). Type `/` (or `:` in navigation) to see them with their usage; Tab completes, Enter runs. The list comes from one table, `src-tauri/src/tui/commands.rs` (`COMMANDS`): the popup, the «Comando desconocido» note, `/help` and the usage in every refusal all read it.

Tracker: `odd/tasks/aether-tui-terminal-manager.md` (S11, S12). How the agent commands reach AETHER's tools: `docs/aether-dispatch.md`, section "Running the tools from a typed command".

## Commands

| Usage | What it does | Asks for confirmation |
|-------|--------------|-----------------------|
| `/provider <deepseek\|auto\|agy\|claude\|openai>` | Saves AETHER's provider; bare, opens the provider and model picker | No |
| `/key deepseek` | Saves the DeepSeek key in the OS credential store (typed in a hidden entry) | No |
| `/login openai` | Says how to sign in to Codex (`codex login`); starts nothing | No |
| `/model <nombre>` | Saves the model of the active provider; bare, opens the picker | No |
| `/effort <nivel>` | Saves the thinking effort of the active model; bare, opens the effort picker | No |
| `/help` | Prints every command with what it does, and where the keyboard shortcuts are (`?` in the radar) | No |
| `/status` | Prints provider, model and effort, the terminal host and its terminals (alive and ended), the missions of this session, whether a question is pending and whether a turn runs | No |
| `/agents` | Lists the agents of the terminal host: `t-` ref, program, title, state (alive, waiting for an answer, or ended with its exit code), folder, linked session and mission | No |
| `/tail <agente> [n]` | The agent's row and the last `n` lines of its output (20 by default, at most 60), masked | No |
| `/send <agente> <texto>` | Types the text into the agent's terminal and presses Enter | Yes, always |
| `/stop <agente>` | Stops the agent's terminal and everything it started | Yes, always |
| `/new <programa> [@carpeta] <tarea>` | Starts the program in the folder and, once it is ready, types the task. Without `@carpeta`, the folder of the session selected in the radar | Yes, always |
| `/open <agente>` | Opens the agent's terminal in the terminal view; writes nothing to it | No |
| `/mission <repo> <tarea>` | Dispatches a mission: a worktree of its own next to the repository, on a new `aether/` branch, with the recommended agent and the task | Yes, always |
| `/missions` | Lists the missions of this session: agent, terminal, branch, state and diff | No |
| `/diff <misión>` | The diff of one mission (by id or slug), read now inside its worktree | No |
| `/recommend <tarea>` | Suggests the agent and model for a task, with the reason; only a suggestion | No |
| `/clear` | Clears the conversation on screen; what is stored stays as AETHER's context | No |

## The agent commands

`/agents`, `/tail`, `/send`, `/stop`, `/new`, `/open`, `/mission`, `/missions`, `/diff` and `/recommend` run AETHER's own tools (`terminal_agents`, `message_agent`, `stop_agent`, `start_agent`, `dispatch_mission`, `mission_status`, `recommend_agent`) with no model call:

- They run on the chat's turn thread, because the terminal host is asked; the screen never waits. While a turn runs they are refused, like a second message.
- What they print lands in the conversation as a block with a title. It is shown, not stored with the conversation, and never sent to the model.
- A write (`/send`, `/stop`, `/new`, `/mission`) shows the same confirmation card the model's request would, and runs only after you answer «sí»; «no» cancels it. A dangerous text needs the exact phrase, as always. The question expires after a minute. It always asks, even when AETHER's autonomy switches would let it act alone.
- Every gate and audit row is the tools' own: the working roots, the allowlisted programs, the owner check of a terminal, the `!` refusal, the audit log written before anything runs.

### Naming an agent

`<agente>` is any of:

- its ref `t-<id>` or its terminal id;
- a mission's id or slug (its terminal);
- the start of its program or title, in any case (`cod` for `codex`, `rev` for a terminal titled `review`).

A word that fits several terminals is refused with the candidates (`t-…` with program and title); for `/send` and `/stop` the alive ones count first. Nothing is chosen for you. A title with spaces can be quoted: `/tail "fix login"`. A folder or repository with spaces too: `/new claude @"C:\Mis repos\app" revisa la UI`.

### Refusals

A command that does not fit its usage answers in the chat header with `Uso: <usage> — <what it does>.`. A refusal from a tool or from the agent's name is one sentence in the conversation that ends with the usage, for example `No encuentro ningún agente «x»; /agents los lista. Uso: /send <agente> <texto>`.

## For the run loop

The chat panel exposes two seams the loop (`src-tauri/src/tui.rs`) uses:

- `Panel::run_command_scoped(text, session)`: `run_command` with the radar row selected (`radar::host_row_id`); only `/new` uses it.
- `Panel::take_requests() -> Vec<Request>`: what commands asked of the loop, taken after `poll`. Today one kind: `Request::OpenTerminal(id)` from `/open`, with the exact host terminal id (no `t-`).
