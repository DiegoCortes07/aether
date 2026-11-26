# AETHER TUI: slash commands

Every command of the input bar of the terminal UI (`aether-tui`). Type `/` (or `:` in navigation) to see the command list, filtered as you type. Each row describes its command; the popup title shows the selected command's usage. Up/Down choose; Tab, Enter on a partial command, or a click completes without executing. Enter on an already recognized command still runs that command. The list comes from one table, `src-tauri/src/tui/commands.rs` (`COMMANDS`): the popup, the «Comando desconocido» note, `/help` and the usage in every refusal all read it.

Tracker: `odd/tasks/aether-tui-terminal-manager.md` (S11, S12, S13, S14). How the agent commands reach AETHER's tools: `docs/aether-dispatch.md`, section "Running the tools from a typed command" (and "Work-control actions" for the keys and the restart, "Merging and discarding a mission" for `/merge` and `/discard`).

## Chat drafts and terminal history

- Chat drafts wrap at the available width and grow to six rows when there is room. Longer drafts scroll vertically to keep the cursor in view. Shift+Enter, Alt+Enter, or Ctrl+J inserts a line break; Enter sends. Large pastes still show as chips and expand when sent. User messages in the conversation keep their line breaks and indentation within the display limit.
- Over the cells of an attached terminal, the wheel scrolls local history in the normal screen. A child that requests mouse reports still receives them. In an alternate screen without mouse reporting, a plain wheel sends Page Up or Page Down to the application, which owns that screen and may implement its own paging.
- Live and final replies retain up to 2 MiB of terminal-safe UTF-8 text. Above that, the TUI keeps the beginning and appends a truncation warning. The on-screen log evicts its oldest entries once retained replies exceed 16 MiB; stored history is not changed. `/copy` takes the retained reply, subject to the terminal or system clipboard's own limits.

## Contextual suggestions

- `/theme ` lists themes and marks the active one («tema activo»).
- `/planet ` offers «corazón» and «nombre», each with its state («apagado: lo enciende», «encendido: lo apaga»).
- `/new ` lists the programs the host can start. After the program and a space, known project/worktree folders are offered as `@carpeta` (quoted when needed); then type the task. The usage remains visible when there are no known folders or you start writing the task.
- `/profile ` lists saved Gentle Shell profiles, filtered by prefix, with the saved active profile marked. Missing profiles leave the usage guide visible.
- Up/Down select these values; Tab, Enter on an empty or partial value, or a click inserts the value and a trailing space, never executing it. Enter on an explicitly typed complete value (for example `/theme claro`) executes that exact command even while suggestions remain visible. Once no next-stage value list remains, another Enter submits the completed line. Esc hides suggestions so you can execute the exact text instead.
- Every built-in keeps a usage/description guide after a space, including commands without arguments. Existing model/effort hints still list the active provider/model's available values. Unknown commands remain unknown; completion never changes command recognition or dispatch.

## Commands

| Usage | What it does | Asks for confirmation |
|-------|--------------|-----------------------|
| `/provider <id>` | Saves AETHER's provider. Bare, opens the picker. IDs: `auto`, `agy`, `deepseek`, `claude`, `openai`, `anthropic-api`, `openai-api` | No |
| `/key deepseek` | Saves the DeepSeek key in the OS credential store (typed in a hidden entry) | No |
| `/login openai` | Says how to sign in to Codex (`codex login`); starts nothing | No |
| `/model <nombre>` | Saves the model of the active provider; bare, opens the picker | No |
| `/effort <nivel>` | Saves the thinking effort of the active model; bare, opens the effort picker | No |
| `/help` | Prints every command with what it does, and where the keyboard shortcuts are (`?` in the radar) | No |
| `/status` | Prints provider, model and effort, the terminal host and its terminals (alive and ended), the missions of this session, whether a question is pending, whether a turn runs, whether plan mode is on, when `/edits` is active a concise autonomy line (tier, project, live agents and reason), and, when there are any, how many messages wait in the queue | No |
| `/agents` | Lists the agents of the terminal host: `t-` ref, program, title, state (alive, waiting for an answer, or ended with its exit code), folder, linked session and mission | No |
| `/tail <agente> [n]` | The agent's row and the last `n` lines of its output (20 by default, at most 60), masked | No |
| `/send <agente> <texto>` | Types the text into the agent's terminal and presses Enter | Yes, always |
| `/stop <agente>` | Stops the agent's terminal and everything it started | Yes, always |
| `/new <programa> [carpeta] [tarea]` | Starts the program in the folder and, once it is ready, types the task. The folder is the word after the program when it is `@carpeta` or a directory that exists (absolute, or inside the project of the session selected in the radar); otherwise the folder of that selected session. Without a task the agent opens idle, the card says so, and nothing is typed into it | Yes, always |
| `/open <agente>` | Opens the agent's terminal in the terminal view; writes nothing to it | No |
| `/mission <repo> <tarea>` | Dispatches a mission: a worktree of its own next to the repository, on a new `aether/` branch, with the recommended agent and the task | Yes, always |
| `/missions` | Lists the missions of this session: agent, terminal, branch, state and diff | No |
| `/diff <misión>` | The diff of one mission (by id or slug), read now inside its worktree | No |
| `/diff` | Con `/edits on`, muestra el diff pendiente de AETHER respaldado por un checkpoint en el proyecto de la sesión seleccionada. Incluye una edición de AETHER ya preparada en el índice; si el archivo tiene cambios externos, no los atribuye a AETHER. | No |
| `/merge <misión>` | Integrates the mission's committed branch into the branch it started from with `git merge --no-ff --no-edit`, in the source repository, which must be clean and on that branch; exactly the commit the card showed, aborted on conflict, never pushed; the mission's branch and worktree stay | Yes, always |
| `/discard <misión>` | Deletes the mission's worktree and branch (only those). Refused while any terminal runs in the worktree (its agent, a restarted one, or any other); the card says what would be deleted and lost, gitignored files included, and losing commits, uncommitted work or ignored files that no build makes again needs the exact dangerous-action phrase | Yes, always |
| `/recommend <tarea>` | Suggests the agent, model and effort for a task, with the reason: names the task and summarizes the prompt that would be sent, lists the models and efforts that can be chosen and, for Gentle Shell, the orchestrator's model and effort and every saved profile with the recommended one explained; only a suggestion | No |
| `/approve <agente>` | Answers the agent's permission prompt with Enter (its highlighted default, «Yes» in Claude Code and Codex). Only while the agent waits for permission; the card shows its last lines | Yes, always |
| `/deny <agente>` | Answers the agent's permission prompt with Esc. Only while the agent waits for permission | Yes, always |
| `/interrupt <agente>` | Presses Esc, the interrupt key of Claude Code and Codex (the host cannot pause a process, so this is the `/pause` of other terminals) | Yes, always |
| `/restart <agente>` | Stops the terminal if it still runs, and starts its program again in the same folder, resuming its linked session when it has one (else a new session, said on the card) | Yes, always |
| `/forget <agente>` | Drops an ended terminal from the host's list, with the output it kept (`d` in the radar, on a hosted terminal that ended; on one that is alive `d` asks to close it with `/stop` first). Typed for an alive one it is refused: «La terminal t-… está viva; ciérrala con x o /stop» | Yes, always |
| `/alias <agente> [nombre]` | Gives a hosted terminal a name on this computer (`tui-settings.json`), shown in the radar's detail and filter, the attached pane's tab and status bar, and `/agents`; without a name, takes it away (`r` in the radar). Changes nothing on the terminal | No |
| `/watch [off] [agente]` | `/watch <agente>`: tells you in the chat (and rings the bell) when it ends, starts waiting for permission or goes idle after working. Bare, lists the watched ones; `/watch off <agente>` stops. For this run only | No |
| `/alerts` | The sessions that need you now (waiting for permission, or in error), newest first, with their `t-` ref when a hosted terminal runs them | No |
| `/worktrees [repo]` | The missions' worktrees of this session (repository, branch, folder, agent alive or not) and `git worktree list` of the repository (or of the radar's selected session's project). Read-only | No |
| `/project [carpeta]` | The project card (stack, branches, recent commits, changed files) of the folder, or of the radar's selected session's project, under the same path guards as AETHER's `project_card` | No |
| `/memory [consulta]` | Engram's status and, for the radar's selected session's project, its recent context or a search. Only the Engram project mapped to that exact folder is read | No |
| `/profile [perfil]` | Bare, lists the saved Gentle Shell profiles and the default of this session; with a name, makes it the profile `/new gentle-shell` (and `/restart` of Gentle Shell) uses in this session. Never saved | No |
| `/reset` | Starts a new, empty conversation and clears the screen; the previous one stays stored and listed by `/resume`. Drops a question that was waiting | No |
| `/resume [n\|id]` | Bare, lists the stored conversations, most recently used first: number, title, id, date (UTC) and turns. With a number (as listed) or an id, goes back to that conversation and shows its last 50 turns | No |
| `/rename <título>` | Gives the current conversation a title (one line, at most 80 characters); only its metadata changes | No |
| `/undo` | Deletes the last exchange of the current conversation from storage and from the screen: your last message and everything AETHER said after it. If that turn has an AETHER edit checkpoint, restores those files from the checkpoint (audited as `aether_undo`) and names what was restored; if any file was modified externally since, refuses without changing files or conversation and lists the modified files | No (it says what went) |
| `/compact` | Summarizes the current conversation into a new one and keeps the old one. Refused with a direct API engine because API turns are not saved | No |
| `/export [archivo]` | Writes the current conversation (every stored turn, with a header: title, id, date, provider and model, turns) as Markdown to a new file and says its absolute path. Default: `aether-<título-o-id>-<fecha>.md` in the `exports` folder of Aether's data folder | No |
| `/copy [n\|código]` | Copies AETHER's last answer on screen, the `n`-th counting from the last, or (`código`) the last code block of the last answer | No |
| `/retry` | Sends your last message of this conversation again, as a new turn; never an answer you gave to a question («sí», «no», the dangerous-action phrase) | No |
| `/context` | What the model sees now: provider, model and effort, the conversation and how many of its turns a prompt carries, the radar's selected session, a waiting question and whether plan mode is on | No |
| `/plan [on|off]` | Plan mode (S14): \|off]` | Plan mode (S14): while on, AETHER's model may only use its read-only tools and is told to answer with a plan; any write, launch, message, stop, hide, delete, save or mission call of the model is refused before any question or audit row. Your own typed commands (`/send`, `/new`, `/stop`, `/mission`…) are not limited and still ask for your «sí». Bare, it switches (also Shift+Tab in the input); for this run only, never saved. `/status`, `/context` and the status bar («PLAN») say whether it is on | No |
| `/prompt [nombre \| guardar <nombre>]` | Saved prompts and your own commands (S14). Bare, lists the saved prompts and your own commands, each with its folder, and the files that are ignored and why. `/prompt <nombre>` puts that prompt's text into the input to be edited; nothing is sent until you press Enter. `/prompt guardar <nombre>` saves the last message you sent (the newest line of the input's history) as a new prompt and never overwrites one. Names: 1–40 of `a`–`z`, `0`–`9`, `-`, `_`, never a path or a Windows device name | No |
| `/cost`, `/usage` | One command, two names: tokens and time by provider and model, the estimated cost, and a per-provider rollup of calls, cache hit and cost | No |
| `/hide <agente>` | Takes an agent off the radar, the desktop and AETHER's lists until `/unhide` (AETHER's `hide_agent`; `d` in the radar on a session Radar only observes). A view flag: nothing is erased and no process or file is touched. The agent is a session id, a hosted terminal (`t-…`) or a mission's id or slug | No (reversible) |
| `/unhide <agente>` | Shows a hidden agent again (AETHER's `unhide_agent`). What `delete_agent` forgot of a deleted one is not recovered | No |
| `/hidden` | Lists the agents that are hidden or deleted, newest first, with how to show one again (AETHER's `hidden_agents`) | No |
| `/folders [forget <carpeta>]` | Bare, lists the approved launch folders: folders outside your working roots where you said yes to a start, so starting an agent there no longer asks (`docs/aether-dispatch.md`, "Approved launch folders"). `forget` with the folder's whole path (blanks allowed, quotes optional) revokes it at once, audited; the next start there asks again | No (it only narrows what starts without asking) |
| `/tools` | Con `/edits on`, muestra hasta las últimas 64 herramientas registradas del turno actual, con su estado y detalle acotado. No muestra salida cruda. En el foco de chat, Ctrl+O alterna el detalle de la última herramienta sin afectar `o`/`O` de navegación. | No |
| `/edits on\|off` | Enables or disables AETHER's bounded micro-edits (off by default). `/edits on` sets `edits` and `enabled` without touching other autonomy switches; `/edits off` turns off only `edits`. Audited as `autonomy_settings`. See [aether-autonomy.md](aether-autonomy.md) | No |
| `/planet [corazón\|nombre]` | Bare, says which ornaments of the AETHER figure are on (by default neither: the ringed planet alone); with `corazón` or `nombre` (case and accents do not matter), turns that one on when it is off and off when it is on, the other one untouched, from the next frame, and saves it for the next start (`tui-settings.json`). Any other word changes nothing and names the two | No |
| `/theme [nombre]` | Bare, lists the themes («constelación», «alto-contraste», «claro») with the one in use marked; with a name (case, accents and blanks do not matter), draws the screen in that theme from the next frame and saves it for the next start (`tui-settings.json`). An unknown name changes nothing and lists the valid ones | No |
| `/keys` | Opens the help window with the legend of the radar and every keyboard shortcut, the same as `?` in the radar or F1 anywhere | No |
| `/clear` | Clears the conversation on screen; what is stored stays as AETHER's context | No |

Con `/edits on`, `/status` y `/context` incluyen el carril, los archivos y líneas pendientes de AETHER y el identificador del último checkpoint de la conversación y el proyecto seleccionado. La barra muestra `EDITA` con el interruptor activo, excepto en modo plan.

## The agent commands

`/agents`, `/tail`, `/send`, `/stop`, `/new`, `/open`, `/mission`, `/missions`, `/diff` and `/recommend` run AETHER's own tools (`terminal_agents`, `message_agent`, `stop_agent`, `start_agent`, `dispatch_mission`, `mission_status`, `recommend_agent`) with no model call:

- They run on the chat's turn thread, because the terminal host is asked; the screen never waits. While a turn runs they are refused, like a second message.
- What they print lands in the conversation as a block with a title. It is shown, not stored with the conversation, and never sent to the model.
- A write (`/send`, `/stop`, `/new`, `/mission`) shows the same confirmation card the model's request would, and runs only after you answer «sí»; «no» cancels it. A dangerous text needs the exact phrase, as always. The question expires after a minute. It always asks, even when AETHER's autonomy switches would let it act alone.
- One question waits at a time. While one waits, a typed write (`/send`, `/stop`, `/new`, `/mission`, `/merge`, `/discard`, `/approve`, `/deny`, `/interrupt`, `/restart`, `/forget`) is refused at once with «Hay una pregunta pendiente: responde sí o no primero.», so it never replaces the question on screen; the read-only commands still run.
- **Launching from chat:** ask AETHER to start an agent or dispatch a mission. Once the task is known (or you explicitly request no task), use ↑/↓ and Enter to choose a launch model, then approve the separate card naming that model. Esc cancels without opening a terminal or saving anything. Claude, Codex and AGY show Radar’s supported models for the installed CLI; account access is not checked live. Gentle Shell is chosen in three steps of the same picker, Enter on each: `Perfil de inicio · Gentle Shell (1/3)` (your saved profiles, or `sin perfil`), `Modelo de inicio · Gentle Shell (2/3)` and `Esfuerzo de inicio · Gentle Shell (3/3)` (the levels of that model, or `por defecto`). What AETHER recommends for the task is marked ` (recomendado)`, what your request asked for ` (solicitado)`, and the cursor starts on what you asked for or, failing that, on the recommended row, so Enter three times launches that; the card that follows says the model, the effort and the profile that will launch, each against the recommended one. A picker with no catalog shows «Catálogo no disponible para este agente.» and does not guess a model when unavailable or empty. The picker has one tab per agent that can start for the task (★ on the one AETHER puts first), each saying what the agent is and why it is offered; ←/→ (or h/l) changes the tab, and choosing on another tab launches that agent instead. Once you choose, the chat shows the «Elección de inicio» card (agent, model and effort, profile, task). This is not `/model`, which changes AETHER itself; typed launch commands keep their existing flow.
- `/new` without a task opens the agent without one: the card says «sin tarea», and after «sí» the agent starts (same programs, model, effort and profile rules, same audit row) and nothing is typed into it. AETHER's own `start_agent` and `dispatch_mission` do that only when you explicitly ask for no task («solo créalo, yo le envío la tarea»), always after your «sí»; otherwise they still ask for the task first (`docs/aether-dispatch.md`, "A task is required before launch").
- `/new` (and the `n` picker) starts in any existing folder given by its full path: a project the radar saw, one outside every working root, a folder you type. It asks first like every typed write; where you do not already work (no Radar terminal started there, not inside a root, or a root itself) even AETHER's own start asks first (`docs/aether-dispatch.md`, "Where an agent may start"). Once you said yes to a start in a folder outside the roots, that folder is remembered and later `/new` there starts without asking, until `/folders forget` revokes it; protected, system, network and too broad folders are never remembered (`docs/aether-dispatch.md`, "Approved launch folders").
- Every gate and audit row is the tools' own: the working roots, the allowlisted programs, the owner check of a terminal, the `!` refusal, the audit log written before anything runs.

### Naming an agent

`<agente>` is any of:

- its ref `t-<id>` or its terminal id;
- a mission's id or slug (its terminal);
- the start of its program or title, in any case (`cod` for `codex`, `rev` for a terminal titled `review`).

A word that fits several terminals is refused with the candidates (`t-…` with program and title); for `/send` and `/stop` the alive ones count first. Nothing is chosen for you. A title with spaces can be quoted: `/tail "fix login"`. A folder or repository with spaces too: `/new claude "C:\Mis repos\app" revisa la UI` (or `@"C:\Mis repos\app"`). Without the `@`, the word after the program is the folder only when that directory exists; otherwise it is the first word of the task. Whether it exists is checked on the turn thread, never on the screen's.

### Refusals

A command that does not fit its usage answers in the chat header with `Uso: <usage> — <what it does>.`. A refusal from a tool or from the agent's name is one sentence in the conversation that ends with the usage, for example `No encuentro ningún agente «x»; /agents los lista. Uso: /send <agente> <texto>`.

## The work-control commands

`/merge`, `/discard`, `/approve`, `/deny`, `/interrupt`, `/restart`, `/forget`, `/alerts`, `/worktrees`, `/project`, `/memory`, `/profile` and `/folders` run on the turn thread too, with no model call, and only from a typed command: the model has no tool for them.

- **Merge and discard.** The only commands that change a mission's work in your repository; AETHER never does it on its own. `/merge` refuses, in one sentence and before asking anything, a mission with uncommitted changes in its worktree (only committed work is merged: ask the agent to commit), a branch with nothing new, and a source repository that is on another branch, has changed tracked files or has a merge or rebase half done; it never switches branches for you. Its card shows the repository and branch, the mission's branch, the number of commits and `git diff --stat`, and warns, naming the terminal, when the agent (or any terminal) still runs in the worktree. After «sí» everything is checked again (a commit made since the card stops it), then the merge runs with exactly the commit the card showed, so a commit that lands while it runs is never merged; a conflict is aborted and names the conflicting files, and the repository is left exactly as it was. `/discard` is refused while any terminal runs in the mission's worktree: its agent, the new terminal a `/restart` of it started (the mission follows its agent), or any other terminal whose folder is the worktree or inside it (`/stop` each one first; the refusal names them). Its card names the gitignored files and folders that would go too: build output and dependencies (`target/`, `node_modules/`, `dist/`, `build/`, `.venv/`, `__pycache__/`, `.next/`) as regenerable, anything else (a `secret.env`) as lost, which needs the exact phrase like lost commits or uncommitted work. After the answer it removes the worktree (`git worktree remove --force`) and the branch (`git branch -D`), only when the folder is the mission's own worktree. A spoken «sí» never merges or discards: type it. Both write an audit row, once the check after the answer passed, right before git runs: a yes that the check stops writes none. `/missions` and `/diff` say when a mission was merged or discarded, and `/worktrees` lists a discarded mission as «descartada». Details: `docs/aether-dispatch.md`, "Merging and discarding a mission".

- **Keys.** `/approve`, `/deny` and `/interrupt` press exactly one key in the agent's terminal (Enter, Esc, Esc), through the owner-checked write `/send` uses; nothing else can be sent. `/approve` and `/deny` need the agent to be waiting at its own permission prompt, as its session's events show it; any other state, or a terminal whose prompts Radar cannot see, is refused in one sentence. The card shows the agent and its last six lines (masked); after «sí» the key is pressed only if the agent still waits for permission (its events are read again) and those lines are still on its screen, otherwise nothing is sent and the audit row says `failed`.
- **Restart.** `/restart` checks the program and the folder first, then stops the terminal (if it runs) and starts the same program in the same folder, continuing its linked session when there is one. One card, one «sí», one audit row.
- **Forget.** `/forget` (terminal-manager S8, `term_forget`) takes an ended terminal off the host's list with the output it kept; the terminal's own records elsewhere (its sessions, the audit log) stay. Typed-only like the keys and the restart: the model has no tool for it and a model's proposal of the action is refused. An alive terminal is refused before any card; on «sí» the terminal must still be listed and still ended, or nothing is forgotten. A word that names several terminals does not prefer the alive ones here: it lists them. One card, one «sí», one audit row.
- **Names.** `/alias` is not one of AETHER's tools: the terminal client answers it itself, with no card, since a name only changes what this computer shows. The agent is a name a terminal already has, its `t-` ref, its id or a unique start of its program or title among the terminals the radar shows now (missions are not names here). Details: `docs/aether-tui.md`, "Managing terminals from the radar".
- **Watch.** `/watch` keeps a list for this run. It has no polling of its own: on each host listing the panel already receives, it compares the watched terminals with the last one and posts one line per change (ended with its exit code, waiting for permission, idle after working). An agent that ended leaves the list. The baseline (the first listing after `/watch`) says nothing.
- **Views.** `/alerts`, `/worktrees`, `/project`, `/memory` and `/profile` only read. `/worktrees` and `/project` take a typed folder or the radar's selected session's project, and pass the path guards of AETHER's project tools (working roots or projects already seen); git runs through the same runner as the missions. `/memory` reads Engram only for the project Engram maps to that exact folder (a project with the same name elsewhere is listed, not read); an unreachable Engram is one sentence.
- **Profile.** `/profile <perfil>` must be a saved Gentle Shell profile (an unknown one is refused naming the saved ones). It applies to `/new gentle-shell …` for the rest of this run; any other program starts without it.

## The conversation commands

The chat keeps several conversations, each with its own context. `tui` is the conversation of earlier builds and keeps its id and every turn; `/reset` starts new ones with ids `tui-<8 hex>`. AETHER sends the model the last 12 turns of the current conversation only, each cut to 800 characters.

- **Where they are stored.** The turns stay in `aether_conversation_turns`, in the format they always had. A new table, `aether_conversations`, holds only a title and two dates per conversation (created, last made current); the turn count and the last activity are read from the turns. Opening an existing database writes nothing: `tui` is listed from its turns alone until it is renamed or resumed.
- **Which one is current.** A start of the TUI goes on with the conversation made current last (by `/reset` or `/resume`), so the model keeps the context of a new conversation after a restart; a database that never switched stays on `tui`. The chat still opens empty: `/resume <n|id>` draws a conversation's turns.
- **Nothing is deleted, except by `/undo`.** `/reset`, `/resume` and `/rename` never delete a turn. They run on the chat's turn thread (they read and write the database), so they are refused while a turn runs; `/resume <n|id>` is also refused while a question waits for your answer, and `/reset` drops that question.
- **`/undo`** is the only command that deletes stored turns, and only the last exchange of the current conversation: its last user line and every line after it in that conversation (AETHER's answer, with its progress notes), in one transaction. Older turns, other conversations, the desktop's conversation and the metadata are never touched. It is refused while a turn runs, while a question waits (the exchange is still open) and when the conversation has no message of yours; a summary that starts a compacted conversation is never undone. What commands printed stays on screen. Run it again to undo the exchange before. It only forgets words: an action that exchange ran (a message to an agent, a started mission) is not reverted, and its audit row stays.
- **`/compact`** uses the model: one call with the provider and model you chose (the same engine a turn uses), marked as Radar's own run so it is never recorded as an agent session. The conversation goes to the model as data inside `<history>` (the newest turns that fit, 800 characters each), with the instruction to summarise it in Spanish in at most 600 characters. On success a new conversation starts whose first turn is `Resumen de la conversación anterior «título» (id): …` (at most 800 characters, the size of one turn in a prompt), and the screen shows it. A failed, cancelled (Ctrl+X) or empty summary changes nothing. Refused while a turn runs, while a question waits and when the conversation has no message of yours.
- **`/export [archivo]`** writes a new file and never overwrites one: the default name gets `-2`, `-3`… when it is taken; a typed name that exists is refused. A relative name is placed inside the `exports` folder (subfolders are created) and cannot leave it (`..` is refused); an absolute path is used as typed, in a folder that must exist. A name without an extension gets `.md`. Dates are UTC. The working directory is never used.
- **`/copy`** reads only what is on screen (after `/clear` there is nothing to copy until AETHER answers again) and hands the text to the loop (`Request::Copy`); nothing reaches the model.
- **`/retry`** resends the message the chat itself last sent in this conversation (not the input history), never an answer to a question: «sí», «no» or the dangerous-action phrase typed while a question waited are skipped (other words typed then are a message, and count); nothing is deleted, so the conversation then holds both exchanges (`/undo` first to replace the last one). It is refused while a turn runs or a question waits (the words would answer it), and after a switch of conversation.
- **`/cost` and `/usage`** show input, output, cache reads, cache writes, cache misses, and total measured time by provider and model, including DeepSeek. `sin datos` means unavailable, not zero; `parcial: n/m` means only `n` of `m` calls contributed to that field. The cache rate shows how many calls supplied a valid pair of input and read counts. The estimated cost (DeepSeek at peak rates, Anthropic API and OpenAI API at list rates; subscription CLIs show `plan`) is shown overall and per model. The last section, `RESUMEN POR PROVEEDOR`, sums each provider's models into one line: calls, cache hit weighted by tokens (not a mean of the models' rates) and estimated cost; it is hidden until a call is recorded. The known-quota section is no longer part of the card. The command reads in-memory totals for this process and makes no provider request.
- **`/copy`, `/retry`, `/context`, `/cost` and `/usage`** answer at once; the other conversation commands run on the turn thread.
- The desktop app keeps its own conversation (`aether_turns`) and never switches. Its "clear memory" wipe also removes the conversations' metadata.

## Saved prompts and your own commands (S14)

Both are Markdown files in Aether's data folder, the one `/export` writes its `exports` folder to (next to the database):
`prompts/<nombre>.md` and `commands/<nombre>.md`. The TUI only reads them and, for `/prompt guardar`, adds new prompts;
to change or delete one, edit or delete its file (there is no delete command).

- **Names.** 1 to 40 characters of `a`–`z`, `0`–`9`, `-` and `_`. Anything else, a path separator, `..`, an upper-case
  letter or an accent included, is refused with «Nombre no válido: …» before any file is touched, and so are the device
  names Windows reserves (`con`, `prn`, `aux`, `nul`, `com0`–`com9`, `lpt0`–`lpt9`). `/prompt` lists every other `.md`
  file of those folders as ignored («nombre no válido»). `guardar` is the word of the save, never a prompt's name.
- **Size and text.** A file is at most 32 KB and read as UTF-8 (a leading byte order mark is dropped); a bigger or
  non-text one is refused with one sentence. A prompt put into the input is cleaned like a paste: line breaks kept,
  control characters and chip markers dropped, never a chip, one undo step.
- **`/prompt guardar <nombre>`** saves the newest line of the input's history (the loop hands it over: it is what you
  sent last, a message or an answer, as it was sent). It writes a new file only (`create_new`): a prompt that exists is
  refused («no lo sobrescribo»), and so is a text over 32 KB.
- **Your own commands.** `commands/deploy.md` defines `/deploy [texto]`. Its text, every `$ARGUMENTS` replaced by what you
  typed after the command (nothing, when you typed nothing), is sent as your own message through the very path of Enter:
  with the radar row selected, waiting in the queue while a turn runs, under plan mode, shown in the conversation and
  resent by `/retry`. One level only: a text that starts with `/` or `!` is sent as plain text and never runs a command
  or a shell. A built-in command always wins: a file named like one (`help.md`) is never read, and `/prompt` lists it
  as ignored («se llama como un comando de Aether, que tiene prioridad»).
- **In the `/` preview** your own commands follow every built-in that matches the typed word, each with «comando propio»
  (Tab completes it with a space after it; Enter on its whole name runs it), so no own command ever takes the place a
  built-in had: every 1–3 letter prefix of the names of the table completes to the same built-in as before (pinned in the
  tests). The loop reads the `commands` folder while a command line is typed, at most once a second.

## Typed lines that are not commands (S14)

- `!<comando>` with the `!` typed first: runs the line in the system shell, in the radar-selected session's folder or
  Aether's, for at most 30 s; the output is shown in the chat and never reaches the model. Details: `docs/aether-tui.md`,
  «The `!` prefix».
- `@…` at the start of a word: a mention of a terminal, a mission or a file, completed from the preview and sent as plain
  text. Details: `docs/aether-tui.md`, «`@` mentions».
## For the run loop

The chat panel exposes these seams to the loop (`src-tauri/src/tui.rs`), which uses them as follows:

- `Panel::run_command_scoped(text, session)`: `run_command` with the radar row selected (`radar::host_row_id`). The loop runs every typed command this way, with the row selected in the radar, so `/new` without a folder, `/project`, `/worktrees`, `/memory` and `/context` see it; `y` and `Y` in the radar run `/copy` and `/copy código` the same way.
- `Panel::take_requests() -> Vec<Request>`: what commands asked of the loop. The loop takes them after every `poll` and answers them in order (`answer_requests`):
  - `Request::OpenTerminal(id)` from `/open`, with the exact host terminal id (no `t-`): the loop attaches that terminal in a pane the way `o` does (`open_pane`), whatever the radar has selected, and gives it the keys. A terminal the radar does not list is looked for once more in the host's newest snapshot (`/open` right after `/new` names a terminal the radar may not have taken yet); only then is it said in the note («La terminal t-… ya no está en el radar; no se abrió nada.»).
  - `Request::Bell` from `/watch`: a watched agent changed and its line is already in the log; the loop rings the terminal bell, one BEL byte through the backend's own writer between two frames. Nothing was written to any agent's terminal.
  - `Request::Copy(text)` from `/copy` (and `y`, `Y`): the loop puts `text` on the clipboard (native, or OSC 52 where there is none) and replaces the note with the outcome, as for a drag: «Copiado al portapapeles: N caracteres.» or why the clipboard refused it.
  - `Request::Fill(text)` from `/prompt <nombre>`: the loop puts the saved prompt's text into the input at the cursor (`keys::State::fill`), to be edited; nothing is sent.
- `Panel::prompt_command(arg, last_sent)`: `/prompt`. The loop calls it with the newest line of the input's history (`keys::State::last_sent`), which `/prompt guardar` saves; `run_command_scoped("prompt …")` passes none.
- `Panel::own_commands()`: the names of your own commands for the `/` preview (`keys::State::set_own_commands`).
- `Panel::show_current()`: draws the last 50 turns of the current conversation (one database read on the calling thread). Nothing calls it yet: the chat opens empty, as the earlier "empty chat on every start" requirement asks. Calling it once after `Panel::open` would open the chat where the user left off instead.
