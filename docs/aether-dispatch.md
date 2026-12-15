# AETHER dispatch: agent recommendation and worktree missions

AETHER can now suggest which CLI agent fits a task, and it can hand a task on an existing repository to an agent in a worktree of its own. The agent works on its own branch, next to the repository, and AETHER reports what it changed. AETHER itself never touches the user's tree, checked-out branch or terminals, and never merges or deletes a mission's work: only the user's own typed merge request (`/merge` or a comparison choice) integrates a mission's committed branch (into the clean branch it started from, never pushed), and only the user's typed discard request (`/discard` or **descarta la otra**) deletes its worktree and branch, each after the user's confirmation (see "Merging and discarding a mission").

Tracker: `odd/tasks/aether-dispatch.md`. Plan context: `docs/aether-copilot-plan.md` (ADR-01, ADR-02, ADR-09, WKT-10, DSP-09).

## Compare two agents on one assignment

Try a direct typed request: **Quiero hacer un diseño visual de la pantalla de inicio.
Manda dos agentes para ver quién lo hace mejor.** Aether separates the task from
the comparison instruction. If the project is unclear, reply with its full Git
repository path. No agent starts until you see both models and approve the pair.

Reply **Ver modelos**, **Cambia el segundo por sonnet** or **Usa opus y gpt-6.2-astra**
to revise the proposal. The previous approval is withdrawn; the new pair is checked
again. Reply **Dale** to a normal proposal, or **no** to cancel. Danger warnings
still require the exact phrase shown. Questions expire after a minute.

To specify the repository, models and acceptance criteria up front, use either form:

```text
/compare "C:\work\project" opus gpt-6.2-astra Fix the menu | Enter opens the menu
compara agentes en "C:\work\project" opus gpt-6.2-astra Fix the menu | Enter opens the menu
```

The optional ` | ` separates acceptance criteria from the task. This is an explicit local
request: AETHER does not pick a second model. Both choices must resolve to distinct,
concrete models. Review **one** confirmation naming A and B, the common assignment and
the two branches. Even a trusted folder never skips this question. Both worktrees start
at the same committed revision, not from any uncommitted edits in your checkout.

1. Ask **¿Qué agentes tienen la misma tarea?** or type **mis comparaciones**.
   AETHER lists recorded pairs, never guessed matches between similar prompts. The group
   key is A's mission ID. Both entries carry that key and an A/B label.
2. Ask **Muéstrame la comparación** in the same conversation, or run `/compare <id-or-slug>` with **either** mission to see the
   [patch excerpts and evidence](aether-comparison.md). Run it again to refresh.
   Missing criteria, a missing receipt and an unobserved diff are not proof of success.
3. Decide whether to keep one. For example, type **Elegir A** or `/merge <A-id>` and confirm.
   Check the result before separately typing `/discard <B-id>` and confirming deletion.
   Reverse the IDs to keep B. Comparing never integrates, discards or pushes anything.

If B cannot start after A has launched, A stays intact. Check `/missions` rather than
assuming both started. The assignment link survives restarts within the retained
mission history. Historical entries do not grant access to the old worktree: their
live status and patches remain unverified and they cannot be acted on from this view.

## Tools

| Tool | What it does | Writes |
|------|--------------|--------|
| `recommend_agent {task, program?}` | Suggests a program among the ones the host can start, with the reason, plus a model and effort (or Gentle Shell profile) for it; names the task and lists every model, effort and profile the user may choose instead | Nothing |
| `dispatch_mission {repo, task or no_task, program?, model?, effort?, profile?, slug?}` | Plans the worktree, asks once, then creates the worktree, starts the agent there (with the chosen model) and types its task | Worktree and branch, after the user's yes |
| `mission_status {mission?}` | Each mission of this run (by id or slug): agent, branch, worktree, state and its diff, read now; what it was asked and why (`objective`, `why`), what its agent does now (`session`, `now`) and how far it got (`phase`); `usage`: tokens, cache hit % and estimated cost of the mission from the usage ledger («costo estimado: sin tarifa» or «al menos US$X» when prices are missing, never an invented 0; «sin datos de uso» without rows). The mission's closing report adds «Uso: …» when the ledger has rows for it | Nothing |
| `start_agent {program, folder, task or no_task, model?, effort?, profile?}` | Starts an agent in any existing local folder named by its full path (see "Where an agent may start"), after the user's yes | A terminal, after the user's yes |
| `terminal_agents {target?, lines?}` | The agents the terminal host runs: id, program, title, folder, alive or exit code, linked session, mission; with `target` (or `mission`) also the last `lines` (default 20, at most 60) plain lines of its output, masked | Nothing |
| `message_agent {target, instruction}` | Sends a refined task to a running agent; `target` is a `t-` ref, terminal id, or mission id or slug. A short answer to the agent's own question uses `text` instead. Not for questions about mission history. | Subject to the existing write gates; chat proposals to a mission's terminal always confirm |
| `ask_mission_agent {mission, question}` | Proposes a specific history question to the uniquely identified agent bound to the exact mission id or slug. | The exact question is sent only after user confirmation, even in unattended mode |
| `mission_followups {mission}` | Reads dated later explanations from the confirmed exchange in the bound session. | Nothing |
| `stop_agent {target}` | Stops that terminal and what it started; same kinds of `target` | After the user's yes |

## Asking about a mission without interrupting its agent

`mission_status` includes a bounded chronological `history`: `entries` are dated observations with their sources; `gaps` names what was not verified. A successful targeted test is not evidence for the whole suite. A worktree diff describes the files at query time, not who edited them or when. `lastActivityMs` is the latest observation of the agent, not the time the query read Git. A retained mission can be queried by its id after a restart without reading a potentially reused worktree.

`mission_status` separates delivery evidence, verification and acceptance under `completion`. A Git diff shows changed files, not whether the changes satisfy the request. A clean committed diff and a matching, successful `full` receipt with `completeRun: true` show a recorded full verification pass for that revision. A passing legacy or filtered `full` receipt is `full_incomplete`; a `quick` pass, a stale receipt, a single observed command, an agent's claim and an exit status cannot establish full verification. The receipt is not an independently rerun check. `acceptance` is separate: compare the actual deliverables against the original criteria, and name any specific gaps that cannot be verified. `next` identifies the missing check or a pending permission on the mission's bound terminal; it does not run a command, send anything or grant permission.

What a handoff file holds, who writes each part and which parts bind the agent is in `docs/aether-handoffs.md`: it says what is wanted and why and gathers what helps, never how, unless the user asked for steps.

In chat (native and envelope), an isolated dispatch with a handoff brief includes a separate `user_request` section from the original turn. Other agents named next to a bare task (`related_agents`) are a brief too: only the handoff can mention them, or say on the card why it will not. A multiline request or a one-line assignment with explicit constraints or an omitted follow-on deliverable can also take this route with the ordinary `task` argument alone, even if the proposed task is only a summary. It retains line breaks, spacing, literal snippets and acceptance criteria, and is shown in the approval card. The handoff is written only after approval. Automatic launch and messaging may still handle routine inline tasks; approval of a short summary is not permission to send a longer handoff. When local edits are off this confirmation neither reads nor restores checkpoints; routine launches without a handoff, typed launches, folder launches, validated `instruction.verbatim` and explicit `no_task` keep their existing routes. The brief and generic finish instructions do not override the user's limits. If the request would need redaction, contains unsafe control characters or would exceed the handoff limit, the exact-request flow refuses it rather than silently handing over a different task.

A mission history query never sends anything to the agent. Cite a recorded reason with its source; if it was not recorded, the chat offers: «Veo qué cambió, pero no quedó registrado por qué. ¿Quieres que se lo pregunte al agente de esta misión?»

If the user wants to ask, Aether shows the exact question and its recipient in a confirmation card. A model argument cannot approve it. Aether refuses unknown, ambiguous or unlinked recipients rather than substituting another terminal from the same folder. The outgoing message starts with `[Aether: pregunta posterior de la misión <id>]` and includes a reference to distinguish repeated questions. A change of recipient before confirmation cancels the send. Aether must observe an empty input before typing and the entire approved message before pressing Enter. A draft, unrecognized input, incomplete echo or intervening permission dialog prevents submission; Aether does not erase a draft or retry blindly.

`mission_followups` quotes the first dated report in the retained session's matching exchange, before any intervening user prompt. It labels the quote `explicación posterior` and provides its UTC date and source session; it is not evidence of what the agent thought when making the change. An empty result means no matching explanation was observed in the available evidence, not that the agent did not answer. This lookup requires a retained, linked Pi/Gentle Shell, Claude Code, Codex or Antigravity timeline.

## Where an agent may start

The `term_spawn` gate (`start_folder` in `src-tauri/src/assistant/actions.rs`) takes the folder the user named, by `/new`, the `n` picker or the chat, and sorts it in two:

- **Where the user already works**: a folder a Radar terminal was started in (its own folder, chosen by the user, even when no event names it), a project the events name where an agent of a Radar console ran, or a folder strictly inside a working root. A start there may run alone when the user switched `auto_spawn` on.
- **Any other existing local folder**, given by its full path: a project the radar only saw through events, a folder only a console's run marker names, a working root itself (an agent there would see every project at once), a folder the user just typed. It is accepted, but it always waits for the user's yes, whatever the switches say: events and a console's run markers can be printed by any local program, and the model's words prove nothing about a folder.

### Approved launch folders

A folder of the second kind stops asking once the user said yes to a start there (`src-tauri/src/assistant/actions/folders.rs`). The first start asks as above, and its card adds «y recordar esta carpeta para no volver a preguntar». Only the user's own yes on that card saves it: the chat's «sí» or the window's "Autorizar" (`Assistant::execute_user_approved`), and only when the agent did start. An automatic start, a mission, or a typed command the code authorized never saves a folder. The folder is saved by its real path in `aether_launch_folders` (not in `aether_roots`: it is no working root, and AETHER creates no project and reads no file there because of it), with an `aether_launch_folder_add` audit row; the reply says «Guardé … como carpeta aprobada: los próximos arranques ahí no te pedirán permiso (/folders forget <carpeta> lo revoca).».

From then on a start in that same folder, however it is spelled, counts as a start inside a root: a typed `/new` (and the `n` picker) no longer asks, and a model's start runs alone only when `auto_spawn` is on. Only that folder counts, never one below it, and missions do not use it.

A folder is never saved, and every start there keeps asking, when it is (or lies below) a folder with keys, configuration or agent data (`.ssh`, `.aws`, `.claude`, `.codex`, `.gentle-shell`, `.git`, `.config`…, the deny-list of `lookups::denied_anywhere`), AppData, a system folder (`Windows`, `Program Files`, `ProgramData`…), a network share or mapped network drive, a whole drive or the home folder (or one that holds it), or a working root itself or a folder that holds one. Those checks run again on every start, and a saved entry is compared as it was saved (its real path), never resolved again, so a saved folder that became one of them (a root was added inside it) or was replaced by a link (to anywhere) asks again, there and wherever the link leads. The reply to a yes in such a folder outside the roots says «No guardé esta carpeta (…): cada arranque ahí te seguirá pidiendo permiso.». A start in a working root itself keeps its card and its reply exactly as before: nothing is said about saving.

`/folders` lists the approved folders; `/folders forget <carpeta>` revokes one at once, with an `aether_launch_folder_remove` audit row, and the next start there asks again (`docs/aether-tui-commands.md`). Nothing but the path is stored.

A relative path, a path with `..` or with control or invisible characters is refused with «Indica la carpeta por su ruta completa, sin «..», para iniciar el agente ahí»; a network or device path or a folder this computer does not have with «La carpeta del proyecto no está disponible en este equipo», followed by the path that was checked and why («: no existe «…»» or «: «…» es una ruta de red o de dispositivo»), so a misspelled folder (`Documents` for `Documentos`) shows instead of reading as a fault of the folder that exists. A local folder named with the `\\?\` prefix (`\\?\C:\...`) is refused too, since the terminal host takes only `C:\...`, with «Indica la carpeta sin el prefijo «`\\?\`», así: «`C:\...`», para iniciar el agente ahí». These refusals repeat the path without invisible characters. The card shows the path the agent starts in (cut with «…» past 200 characters, as every card). The folders offered to the model's context stay the ones where a Radar terminal works. `/restart` follows the same rule with the terminal's own folder.

## Hosted targets before telemetry

`terminal_agents` can list and tail an unlinked hosted agent by its id or `t-<id>`;
Radar no longer requires its first feed event to display it. New hosts advertise
native-agent launch ownership through one record in the backward-compatible
`agents` metadata: runId is the host-minted terminal UUID, sessionId is
`host:<uuid>`, and agent/cwd/start time identify that launch. This is input ownership,
not a fabricated feed session. Before linking, `message_agent` can address such a
launch, always after the user's confirmation—even with automatic messaging enabled,
since no feed can establish whether it is at a trust/permission prompt. Radar never
autoanswers those prompts.

Legacy hosts without this metadata keep `canReceiveText=false`. Execution rechecks
the current live host target and identity, then uses only `write_guarded`; the host
validates again under the process/run-state lock held through the write. Dead,
replaced or newly linked identities fail closed. A bare shell is never a native
agent: consoles still require the exact current active AgentRun session/run pair.
Linked-agent ownership and confirmation policy remain unchanged. A visible process
does not prove task delivery or requested-profile acknowledgement.

A message is two guarded writes: the text, then Enter. Enter does not follow the text
in the same burst, because an agent's input reads that as one paste, where Enter is a
line break and nothing is sent (the text stayed typed in Claude Code's input). The
run watches the terminal for the text (`assistant/actions/echo.rs`, up to 3 s) and
presses Enter 300 ms after it shows, or after the whole watch when it never shows (a
menu that takes one key). Both writes keep their owner check, and nothing is typed
twice. `assistant/actions/message_live.rs` runs this against a real agent
(`AETHER_LIVE_AGENT=claude|codex|gentle-shell|agy`, ignored by default).

## A task is required before launch

This applies to AETHER's own launches: the model's `start_agent` and `dispatch_mission` calls require the user's task. If the user only asks for a worktree or an agent, AETHER must ask **«¿Qué tarea quieres que haga el agente?»**, wait, and never invent a task or use setup itself as the assignment. Missing, empty or whitespace-only tool tasks return that same clarification before any launch confirmation, worktree, terminal, task delivery or launch audit entry exists. There is no pending launch for a later “sí” to approve. After the user supplies the task, the normal tool and confirmation flow applies.

The Rust gate deterministically rejects absent/cleaned-empty tasks in every model call. Recognizing that a nonempty model-supplied task was invented relies on the model following the prompt; this is not a semantic guarantee of the gate.

### Explicit launch with no task (`no_task`)

The one exception for the model: when the user asks, in their own words, to open the agent with no task (for example «solo créalo, yo le envío la tarea»), AETHER calls `start_agent` or `dispatch_mission` with `no_task: true` and no `task`. The prompt forbids setting it on the model's own initiative, because a request was vague or the task question went unanswered; «inicia un agente» alone still gets the task question. The Rust gate enforces what it can check: only a literal JSON `true` counts (`"true"`, `1`, `false` or `null` keep the task question), `no_task` together with a task is refused («no_task y task son excluyentes»), and the launch **always asks for the user's yes**, even when the autonomy switches would let it act alone. Folder, program, model, effort, profile, worktree and mission-slot guards are unchanged. After the yes the agent (or the mission's worktree plus agent) starts and **nothing is typed into it**: no first instruction, no `aether_task` row, and the mission watch never treats silence as completion. The result says «sin tarea». That the user really asked for it relies on the model following the prompt; the gate cannot judge intent.

A user's typed `/new` may open an agent without a task: `run_direct` sends `start_agent` with no `task` argument at all, and `start_agent_with` (with `always_ask`) then proposes the start with a card that says «sin tarea»; after «sí» the agent starts with no follow-up, so nothing is typed into it. An empty or whitespace-only `task` from a typed command still gets the clarification, and `/mission` still needs its task.

## Choosing the model, effort and profile

A sequence marker inside a feature description does not ask for another agent. For example, «poder seleccionar la familia y luego seleccionar el modelo» and «y luego al darle a Claude…» stay in the same task. Independent commands such as «elimina X, luego haz Y, luego mergea Z, luego crea un agente» still form a chain. Once a launch succeeds in a turn, an automatic reminder about pending steps cannot start another agent unless the user explicitly listed separate launch commands (for example, «lanza un agente…, luego lanza otro agente…»). A refused launch is named in the reply. Normal approval rules still apply.

**TUI chat:** `start_agent` and `dispatch_mission` pause for a model choice (the model, with its family as an optional filter of the list; for Gentle Shell: profile, model and effort, with the provider as an optional filter of the profiles) before any launch approval, even with autonomy enabled. Selection is scoped to that request; no worktree or terminal is created until the separate approval. A new conversation, reset, cancellation or expiry invalidates the choice. Desktop and typed launch commands do not opt in.

The user chooses; AETHER only suggests (ADR-02). `start_agent` and `dispatch_mission` accept three optional arguments, checked **before** the user is asked anything (`assistant/actions/launch.rs`):

| Program | `model` | `effort` | `profile` |
|---------|---------|----------|-----------|
| `claude` | A name of the Claude catalog (`opus` and `sonnet` work as aliases) | One of the model's levels (`low`..`max`) | Not allowed |
| `codex` | A name of the Codex catalog (`gpt-6.2-astra`, `gpt-6.2-sol`, `gpt-6-astra`, `gpt-6.1-terra`, `gpt-6-luna`...; `default` means no `-m`) | One of the model's levels (up to `ultra` on some) | Not allowed |
| `agy` (Gemini 4 Hydrogen and Argon, and the Claude models it serves) | A catalog id, which carries the effort (`gemini-4-hydrogen-high`) | Refused: it is part of the id | Not allowed |
| `opencode` | Any safe name (`[A-Za-z0-9._:/@+-]`, 1 to 100 characters) | Refused | Not allowed |
| `gentle-shell` | Any safe name | Any known level | A saved profile (read from `profiles.json`); its orchestrator model and thinking level apply to that terminal only, and an explicit `model` or `effort` wins over the profile's |

- The catalogs are not fixed lists: what Claude Code, Codex, Antigravity, Gentle Shell and OpenCode list on this machine is read on demand (cached, with the last known list kept when a read fails), and the built-in names are the seed. A new model appears without a code change; a seed model Gentle Shell no longer lists is not offered. OpenCode's list is only offered as names (its efforts are unknown); any safe name still launches. With no requested model, the picker starts on **Sin elegir modelo**. New agents use `opencode mini`: its editor accepts literal task text such as `Hola!`. Confirming **Sin elegir modelo** leaves model selection to OpenCode; selecting a model adds `--model`. Neither path runs `opencode run`, which would exit after one message. The host sets `PWD` to the requested folder so OpenCode does not inherit another project's directory. AETHER uses the directory OpenCode reports for that session when linking it to the terminal.
- A word that only one catalog name contains ("haiku", "6.2-astra") is that model; several matches are listed, never guessed ("hydrogen" lists the four ids; "astra" lists `gpt-6.2-astra` and `gpt-6-astra`).
- A model with no `program` picks the program that serves it: "opus" starts Claude Code, "6.2-astra" Codex, "gemini-4-hydrogen-high" Antigravity.
- The confirmation names the program, model, effort and profile. The audit row of the start repeats them. For Gentle Shell the confirmation always says the three, against what is recommended (next section).
- Execution goes through the host's `spawn_launch`. With no choice it is the plain `spawn` it always was.
- A host built before `spawn_launch` answers `host_outdated`: AETHER says so instead of starting the agent on another model. OpenCode requires a host from the current build even without a model. An idle stale host can be replaced; a busy one is left running.
- For OpenCode, the host checks for an immediate exit before acknowledging the launch. If the process exits before the first task, AETHER reports the exit code instead of a readiness timeout. The terminal retains the full diagnostic; arbitrary terminal output is not copied into chat. A launch acknowledgement is not a delivery receipt.

### Gentle Shell: the launch carries the recommendation, and the user chooses the three

A Gentle Shell launch (`dispatch_mission`, its handoff delegation, and `start_agent` where the launch choice is on) computes in Rust the advice `recommend_agent` gives for the same task and program, and carries it with the request (`launch::Recommended`: the recommended profile, its orchestrator's model and thinking, and the one-line reason). The model does not have to pass it along. Nothing is recommended at launch for any other program: their choice and their card are unchanged.

**The launch choice (TUI).** Three steps of the same picker; Enter keeps the row under the cursor and opens the next, Esc cancels the whole request at any step, and one confirmation card follows the third:

| Step | Title | Rows |
|------|-------|------|
| 1 | `Perfil de inicio · Gentle Shell (1/3)` | Every saved profile once (its name, the model of its orchestrator and its thinking, in columns), then `sin perfil`. The buttons above them filter the list by provider (below); none has to be chosen. |
| 2 | `Modelo de inicio · Gentle Shell (2/3)` | The launch catalog. |
| 3 | `Esfuerzo de inicio · Gentle Shell (3/3)` | The levels the chosen model accepts, then `por defecto` (with `el del perfil: <thinking>` beside it when the chosen profile has a thinking level: with a profile and no effort the host starts with the profile's). |

- **The provider is a filter, not a step (2026-11-28).** Above the profiles one line of buttons, `Proveedor   todos   Claude   Codex   Gemini (Antigravity)   DeepSeek`, narrows the list to the profiles that use one provider: Tab and Shift+Tab turn the next and the previous button on, wrapping through `todos`; a click turns a button on, and a click on the one that is on turns it off. Nothing has to be chosen: `todos` is on when the choice opens, every profile is listed, and Enter goes on with the one under the cursor. The buttons are the providers the saved profiles use: Claude, Codex, Gemini (Antigravity) and DeepSeek first, each in its brand colour, then any other provider by its own name, then `sin proveedor identificado` for the profiles whose models say none. ★ is drawn on each button that holds the recommended profile. `sin perfil` stays listed under every provider. When a filter hides the row under the cursor, the cursor goes to the profile the request asked for, else to the recommended one, else to the first row left; the filter and the search (`/`) narrow together.
- The providers of a profile are what the models of its roles say (`GentleLaunchChoice::providers`, from `gentle_profiles::role_models`: the orchestrator, the worker and every other role of its entry in `profiles.json`, or of the built-in profile), never its name: `claude-bridge/…` is Claude, `openai-codex/…` Codex, `antigravity/…` Gemini, `deepseek/…` DeepSeek, and any other `provider/` prefix is that provider. A profile is left by the button of each provider it uses; one whose models say none only by `sin proveedor identificado`. A profile that is only remembered (its file is gone) says its orchestrator's and its worker's.
- Without saved profiles there is no provider to filter by: the profile step has no buttons and its only row is `sin perfil`.
- **What explains the choice (2026-11-27).** Above the rows there is one line of steps and the provider buttons of the profile step. The line says what the steps already passed chose, the one that is open and the ones to come (`● Perfil › ○ Modelo › ○ Esfuerzo`, `✓ opus-sonnet-deepseek › ✓ antigravity/gemini-4-neon › ● Esfuerzo`); the agent is the open tab and the title. The recommended row of each step ends with a star and a few words: the profile says what the recommendation is for (`★ para código`, `★ para revisión de un diff · cuota baja en Claude`: `Advice::brief`, the kind of work the task is and the providers whose quota changed the pick, never a model, so it is true of whatever profile was picked), a model and an effort only `★ recomendado`. When the reason does not fit on the row the star stays there and the reason takes a line of its own under it; in a list that scrolls it stays on the row, cut. The row the request itself asked for is marked `✓ solicitado`, before the star when it is both. The long reason (`Recommended::reason`, with the quota percentages) is no longer drawn in the choice: the card that follows and `recommend_agent` still say it.
- Preselection: what the request asked for; where it asked for nothing, what the profile just chosen brings (its orchestrator's model and thinking, only when the request named no model); else the recommended value; else the first profile or model / `por defecto`. So Enter through the three steps launches what was asked for, completed with the recommendation.
- Why the request's own choice was dropped (`View.note`: an unknown model, a profile that is not saved) is drawn above the rows of every step, also in the picker of the other programs.

**Every other program: one list, and the family as a filter (2026-11-28).** Claude Code, Codex and Antigravity choose in one step, `Modelo de inicio · <program>`: every model of the launch catalog, in the catalog's order. Above the rows one line of buttons, `Familia   todas   sonnet   opus   fable   haiku`, narrows the list to one family (Claude: `sonnet`, `opus`, `fable`, `haiku`; Codex: `sol`, `astra`, `terra`, `luna`; Antigravity: each model without its level, `Gemini 4 Hydrogen`, `Gemini 4 Neon`, `Gemini 4 Carbon`, `Orchestrator` and the Claude models it serves): Tab and Shift+Tab turn the next and the previous button on, wrapping through `todas`; a click turns a button on, and a click on the one that is on turns it off. The filter is optional: `todas` is on when the choice opens, nothing has to be chosen, and Enter launches the model under the cursor whatever the buttons say. The families are read from the catalog itself (`assistant::models::family`), in the order their first model is listed: a model joins its family by being added to the table. The model the request asked for (`✓ solicitado`), else the recommended one (which ends with `★ para interfaz`: the same few words as above; ★ is also drawn on the button of its family), starts under the cursor, so one Enter launches it. When a filter hides the row under the cursor, the cursor goes to the model asked for, else to the recommended one, else to the first row left; the filter and the search (`/`) narrow together. Buttons that do not fit in one line wrap to the next. The models that name no family are left by the last button, `sin familia`; a catalog none of whose models names one has no buttons.
- While the Gentle Shell choice is open the chat says «Elige el perfil, el modelo y el esfuerzo del agente antes de confirmar su inicio.» (Claude Code and Codex, whose catalog confirms efforts, say «Elige el modelo y el esfuerzo del agente antes de confirmar su inicio.» since 2026-12-04; a program without levels apart, such as Antigravity, keeps «Elige el modelo del agente antes de confirmar su inicio.»).
- Agent tabs (every program, 2026-11-24): the choice holds one tab per agent the host can start for the task (`router::ranked`, the task kind's chain then anything else that starts), ★ on the first. Choosing on another tab (`choose_launch_for`) switches the request to that agent (`Request::switch_to`): its catalog validates the model, the request's own model, effort, profile and note are dropped, and a mission takes the tab's `reason` and, for Gentle Shell, its recommendation. Once chosen, the chat shows the «Elección de inicio» card (`launch_selection::Chosen`) instead of the sentence «Escogiste el modelo…» (still `Chosen::text`).

**The engine API.** `Aether::choose_launch(id, model, effort, profile)`: for `effort` and `profile`, `None` keeps the request's own value, `Some("")` is none and `Some(x)` sets it. `choose_launch_model(id, model)` is `choose_launch(id, model, None, None)` and behaves as before. Validation is the request's own: the model against the catalog («El modelo no está disponible para este agente.»), the effort against the levels the catalog confirms for that model («El catálogo no confirma que ese modelo admita el esfuerzo solicitado.»), the profile against the saved ones (`check_profile`), then `launch::validate`. **What the user chose is what the card says and what the host is asked to launch.**

**The confirmation card.** A Gentle Shell card always says the model, the effort and the profile that will launch, each marked when it is the recommended value, or naming the recommended one when it differs, then why that is recommended:

```text
… y lanzar Gentle Shell con modelo antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5), esfuerzo medium (recomendado), perfil opus-sonnet-deepseek (recomendado) allí (<why this agent>; recomendación: perfil opus-sonnet-deepseek: trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan) con la tarea «…»
```

A value nobody chose is said, never left out: `sin perfil`, `modelo por defecto`, `esfuerzo por defecto`; with a profile and no model or effort, `modelo del perfil` and `esfuerzo del perfil` (the host fills them from the profile's orchestrator), marked ` (recomendado)` when that profile is the recommended one.

Where there is no launch choice (the desktop, a typed command that still asks), the card of `dispatch_mission` is the only place the recommendation is seen: it shows what the request asked for against the recommended values and ends its reason with «si prefieres otro modelo, esfuerzo o perfil, dímelo con palabras en vez de confirmar». The recommendation is said, never applied by itself: a «sí» launches exactly what the card says will launch, and an answer in words makes the model call `dispatch_mission` again with the `model`, `effort` and `profile` the user named. The plain (no choice) card of `start_agent` is unchanged.

### Requested profile versus confirmed binding

In chat, an explicit launch clause such as «crea un agente de Gentle Shell con profile codex-only» checks the exact name against the saved profiles before the model runs. Radar fills a missing choice on `start_agent` or `dispatch_mission` and refuses a conflicting program or profile. This also works through an immediate task clarification; unrelated turns do not get a new profile default.

The requested name is never replaced (`codex-only` is not silently changed to a recommended profile).
The host validates every routing entry before starting the process. Profile names follow the extension's
1–64 character grammar, excluding reserved object keys. Explicit supported `model`/`effort` overrides
still control the orchestrator flags; they do not rewrite the saved profile or its subagent routing.

A per-launch acknowledgement records the exact host launch UUID, Pi session id, requested name and
normalized whole-profile routing snapshot. The extension acknowledges `bound` only after `appendEntry`
and readback of the same `gentle-pi.session-profile/v1` entry from the active session branch. A mismatch
or append failure produces `failed`; missing, malformed, stale or mismatched acknowledgements never
permit supervised task input. The host keeps the terminal alive for inspection and raw human input
(e.g. answering a trust prompt). AETHER never answers that prompt automatically.

This confirms **the session binding record**, not provider execution or successful subagent routing.
Pi may keep the record in memory until the first user message; the existing gentle-pi disk-authority
caveat remains. There is no fabricated startup message or task to force persistence. A Gentle Shell can look ready
(quiet) well before its extension acknowledges the profile: a real launch was quiet at 4 s and bound at
44 s. A refusal for an unconfirmed profile types nothing, so when only the binding is unconfirmed,
the first task waits up to 5× the task wait (5 min in production), with its one audit row pending;
only then is it held back, with that row marked `failed`. The acknowledgement must be published within
the 5 min launch window, but the first guarded input may come any time after it, so a task held back
or a later message is sent once the binding is confirmed. A message the profile guard holds back says so («Gentle Shell no confirmó el enlace
del perfil…»), not that the agent refused it. A successful write reports text sent, not
acceptance by the agent, work performed or task completion. The status/diff tools likewise treat output
and idle time as observations, not execution evidence.

### Approved model versus effective model

What a launch was approved with is not what the session runs on: Gentle Shell 4.9.0 and later switches a new
session to its default profile's orchestrator at start (`docs/aether-gentle-shell-profiles.md`). So the reply to a
mission launch is one sentence and a line for each fact (folder, branch, and «Por comprobar: que la sesión responda y en
qué modelo corre de verdad» when a model, effort or profile was chosen). The terminal chat leaves the reply out when the
mission's live card already says it; it stays when the agent runs without the shared Cargo directory. The
mission watch then reports what the session itself says:

| Evidence, in order | Where it comes from |
| --- | --- |
| The model and effort the session's own events name (a model that answered) | the radar feed, through the terminal's linked session |
| What AETHER's extension read from the live session after putting the approved orchestrator back | `<session-id>.ack.json`, field `orchestrator` (Gentle Shell only) |

- Said once, as soon as it is known: «Misión «slug» con Gentle Shell: Modelo efectivo de la sesión: … ; es lo aprobado.»
- A difference is a warning that names both sides and, when the extension gave one, the reason: «⚠ La sesión NO
  corre en lo aprobado: aprobaste X y corre en Y. Motivo: …». It is said again only if the answer changes (the
  extension applied the model and another one then answered).
- The mission's final report repeats the sentence; when nothing was ever observed it says «Aún no pude comprobar en
  qué modelo corre la sesión (aprobado: X).»
- A profile launch is compared with that profile's orchestrator; `opus` matches any Opus version; a missing provider
  prefix or the `antigravity-bridge/` spelling is not a difference.
- Scope: missions (`dispatch_mission`). A plain `start_agent` launch still reports only what was requested.

Both sources are the agent's own word, not proof of what a provider served.

## Which model (recommendation table)

`recommend_agent` also suggests a model for the program it picked (`dispatch/models.rs`, pure; only names the catalog lists). The role comes from the task's words: "arquitectura", "orquesta", "planifica" mean design; "explora", "inspecciona" mean exploration; otherwise the kind of task decides.

| Program | Design / orchestration | Code (backend rigorous) | Code (UI, general) | Docs / search | Exploration |
|---------|------------------------|--------------------------|--------------------|---------------|-------------|
| Claude Code | Opus 5.5 | Opus 5.5 | Opus 5.5 | Opus 5.5 | Haiku 5.5 |
| Codex | Astra | Astra | Terra | Luna | Luna |
| Antigravity | Gemini 4 Neon (high) | Neon (high) | Neon (high) | Hydrogen (medium) | Hydrogen (low) |
| OpenCode | no catalog to check against: its configured model | | | | |
| Gentle Shell | profile `opus-sonnet-deepseek` | `opus-sonnet-deepseek` | `opus-sonnet-deepseek` | `opus-deepseek-fleet` | `opus-deepseek-fleet`, then `deepseek-only` |

Three more roles come from the kind of task (`dispatch/router.rs`) and its words (decisions of 2026-11-23, `docs/aether-agent-routing-decisions.md`):

| Role | When | Claude Code | Codex | Antigravity | Gentle Shell profile |
|------|------|-------------|-------|-------------|----------------------|
| Diff review | review words (revisa, review, diff, juzga) | Opus 5.5 | Astra | Neon (xhigh) | `gemini-anthropic-mix` |
| High risk | backend work or a refactor that names concurrency, persisted data (migración, persistencia) or security (seguridad, permisos, credenciales) | Opus 5.5 | Astra | Neon (high) | `gemini-anthropic-mix` |
| Long session | a refactor with none of those words; documentation also uses the fleet profile | Opus 5.5 | Astra | Neon (high) | `opus-deepseek-fleet` |

Quick search (a `Search` kind) is the exploration role: Claude Code with Haiku, or agy with Hydrogen (low).

### Gentle Shell profile by remaining quota

The profile is the first one of its list that is saved and whose providers all have quota left (`models::preferred_profiles`, `advise_with_quota`). A provider with 15 % or less remaining is low (`quota::LOW_QUOTA_PERCENT`) and rules a profile out, except for the cheap profiles that keep working while it is only low: `opus-terra-deepseek` and `opus-terra-economy` with Anthropic, `sol-deepseek-economy` with OpenAI. Those are ruled out only when the provider is out (0 %). A provider with no reading is never ruled out.

| Work | Order tried |
|------|-------------|
| Normal (code) | `opus-sonnet-deepseek`, `opus-terra-deepseek`, `astra-deepseek-hybrid`, `sol-deepseek-economy`, `opus-sonnet-balanced`, `opus-terra-economy`, `astra-terra-balanced`, `deepseek-only`, `gemini-only` |
| High risk and diff review | `gemini-anthropic-mix`, `openai-anthropic-latest`, `opus-sol-cross`, `gemini-openai-mix`, `gemini-deepseek-mix`, `gemini-only` |
| Long session and docs | `opus-deepseek-fleet`, then the order of normal work from `astra-deepseek-hybrid` on |

The two rows of the decisions that need Anthropic and OpenAI without Gemini (`openai-anthropic-latest` when Gemini is low, `opus-sol-cross` when there is no Gemini or DeepSeek) cannot be told apart by quota, so the first one that is saved wins. Not done: low-usage mode (only when the user asks for it explicitly) and the checks of `profiles.json` for the `astra-*` profiles (pending task 4 of the decisions).

Gentle Shell only gets a profile that is really saved on this machine (`gentle_profiles`); with none saved, or none of the preferred ones, no profile is suggested and the reason lists what exists. The result also carries `validModels`, the model's `efforts` and, for Gentle Shell, the saved profiles with their orchestrator model.

### What the recommendation shows, and what the user may choose

A recommendation never launches anything; it is what the user reads before choosing. Each answer carries:

| Field | Meaning |
|-------|---------|
| `task` | The request this recommendation answers, on one line of at most 60 characters. With several requests at once, `recommend_agent` is called once per request and each answer is shown under its own task. |
| `promptSummary` | A summary (at most 200 characters, cut at a word) of the prompt a launch would send the agent. |
| `model`, `effort` | The suggested model and its own default effort. Suggestions only: the user's choice wins. |
| `validModels`, `modelEfforts` | Every model the launch accepts by name, and the efforts each one accepts. Antigravity carries the effort in the model id, so its lists are empty; OpenCode is not listed here: it takes any safe name, so no model is refused. |
| `orchestrator` | Gentle Shell only: the `profile`, `model` and `effort` of the orchestrator of the recommended profile (of the active one when none is recommended). |
| `profiles` | Gentle Shell only: every saved profile (orchestrator, thinking, worker, active). The recommended one has `recommended: true` and a short `reason`, also given as `profileReason`. |

Every listed model, effort and profile is one `start_agent` and `dispatch_mission` accept (`launch::validate`); `/recommend` prints the same fields as text.

`recommend_agent` itself still launches nothing. A Gentle Shell launch carries the same advice with it (`orchestrator.model`, `effort`, `profile` and `modelReason` of this answer, computed again by the launch for its own task): the launch choice and the confirmation card show it marked «recomendado», and the user picks another model, effort or profile there. See "Gentle Shell: the launch carries the recommendation, and the user chooses the three".

## A launch that waits is not a launch that failed

A tool call has three ends, and a screen shows each differently:

| End | Event | TUI row | Desktop step |
| --- | --- | --- | --- |
| Result | `tool` with `ok: true` | `dispatch_mission ok · 361 ms` | `✓ …` |
| Refusal or error | `tool` with `ok: false` | `dispatch_mission falló · 361 ms` (ruby) | `✕ …` |
| A question only the user can answer | `toolWaiting` | `dispatch_mission esperando confirmación` (amber, no duration) | `⏳ dispatch_mission: esperando confirmación` |

The waiting row says what it waits for: «esperando confirmación» (a card follows), «esperando tu elección» (the
launch choice opens) or «esperando tu respuesta» (a plain question). It is emitted once per call, before the card,
and only for a call of the model: a typed command asks with its card alone.

Where the user chooses the model before confirming (the TUI), a `dispatch_mission` whose model, effort or profile
cannot be used as asked no longer fails: the choice opens with nothing preselected and its reason on top («No conozco
el modelo …», «el perfil … no existe …»). A model named with no program resolves its program first, including a
`provider/model` of Gentle Shell's catalog (`antigravity/gemini-4-neon` is a Gentle Shell launch). Without the choice
(the desktop) the same request is still refused with its reason: nothing is launched on a guess.

**After launch.** A folder-trust or permission question in the agent's own terminal pauses the 60-second readiness
budget, up to 10 minutes total waiting. Answer the question in that terminal: once it clears and the agent is ready,
AETHER sends the original approved text automatically, without consulting the model. It presses Enter only after
observing the task in the input and no question. «Parar todo» cancels the wait. If a mission's wait gives up on a
question, the message ends with «Respóndele en su terminal y usa /deliver <slug> para pasarle la tarea aprobada.»

## What a reply leaves behind a question (the queue)

One question is open at a time, so a model turn ends on the first call that asks. What that reply still had to do is
kept behind the question (`src-tauri/src/aether/backlog.rs`), not dropped:

- **What it keeps.** The user's request of that turn and the profile it was bound to; the action calls that came after
  the call that asked, in the reply's order (read-only calls are not kept; at most 8 are queued, and the ones past
  them are named to the model when it goes on with the request); and the actions the turn had left refused (a launch
  refused for its folder before `add_root` asked), never a security block.
- **When it runs.** Once the question is answered and gone: by a «no» (it cancels only the task it answers), or by a
  yes or the exact phrase that went through, whether the action ran or failed. Not after the question ran out (60 s): a
  late answer does nothing, the queue is dropped with it and the model reads what was left. Not while
  the question stays open (a plain yes to a dangerous one, a spoken yes that is not accepted, a launch choice still to
  make). Each queued call then goes through the same path as a call of a turn: plan mode, the bound profile, the
  mediation against the original request, its live row, its own confirmation and its audit row. A call that returns a
  result adds one line to the reply; the first one that asks stops the queue, its question is added as «Siguiente
  encargo (N de M): …» and the rest waits behind it. Being queued authorizes nothing.
- **Going back to a refused action.** When nothing is queued any more, the answer was a yes whose action ran, and the
  turn had left something undone, the model gets one continuation of the original request (three steps at most), with
  what was confirmed and what stood refused in front of it. That is how «crea un agente en esa carpeta» goes on after
  the yes to `add_root`. A «no», an expiry or a failed action gives no continuation. After a confirmed edit the model's
  own step already follows: what waited goes to that step as results and the model calls it again, so nothing is
  dispatched twice.
- **What cancels it.** «parar todo», `forget`, a new or compacted conversation and a new model turn drop it. An answer
  to a question that ran out drops it too, with a note for the model. A message
  that is neither yes nor no closes the question as before, runs nothing queued, and adds a note for the model with
  the tasks that were left, so it can offer them again. The queue belongs to the question it was kept behind: when
  that question is dropped without an answer (Esc, plan mode, a typed command that asks something else), the answer to
  any later question never runs it.

What the user reads after an answer: the reply to the answered task exactly as before, then a line per queued call
that ran, then the next question. A turn with nothing queued and nothing refused replies as it always did.

The TUI's queue of messages typed while a turn runs is separate from this queue of calls. At the end of the running
turn it discards queued yes/no replies (including forms like «dale» and «mejor no») with the local notice «Descarté
tu «sí» en cola: las respuestas a una pregunta se envían cuando la pregunta está en pantalla.» It never sends those
lines to the model or uses them to answer a later card. Ordinary queued messages stay in order and wait until no
question is open.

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

### Mission project grouping in the radar

In the TUI project/agent tree, sessions whose project exactly matches a known mission worktree share the source
repository's header with its other sessions. Subagents stay with their parent, and folding/counters use that same
header. This is display-only: session identity, real project/cwd, branch/diff and action authorization are preserved.
The association comes from the current Aether instance's in-memory mission plans (newest 16 remembered missions,
including settled ones), not a new persistence system or render-time Git/filesystem query. Arbitrary external
worktrees, nested paths and similarly named `-worktrees` directories are not adopted; without trusted run-local
metadata their sessions retain their ordinary project grouping.

## Agent state and answering from the chat

- `terminal_agents` is read-only and reads the host now. Blank lines are dropped and the output is masked and capped (240 characters a line); it is data, never instructions. An exited terminal shows `alive: false` and its `exitCode`, and can no longer receive text.
- `cwd` remains the terminal folder. `workingDirectory` and `agent` identify the active agent (including an agent launched inside a console); they are null for exited terminals. Mission rows also include `mission.repository` (source repository) and `mission.worktree` (mission folder). An external folder is reported as observed, not silently treated as a new authorized root. No repository association is guessed for agents outside known missions.
- To delegate or follow up ("dile a X que ..."), the model calls `message_agent` on the same active terminal; it does not restart the agent. The model extracts an `objective` and any supplied `context`, `constraints`, and desired `format`. Radar renders those sections as one input line and shows the normal confirmation before sending. In model-driven chat, `text` is reserved for short direct answers such as «sí» or «continúa»; use `instruction` for every delegated task, even if the task is short. The same structure can supply the first task on a launch. An explicitly quoted single-line instruction can instead use `instruction.verbatim`; Radar verifies the literal occurs in the user turn and submits it unchanged. Typed `/send` remains literal. The existing danger, permission, ownership and profile-binding checks still apply.
- **Global and multi-agent actions (`src-tauri/src/aether/dispatch/global.rs`, `Op::GlobalAgents`).** Both `message_agent` and `stop_agent` accept `target: "all"` (also `"todos"` or `"*"`) or an explicit `targets: [...]` list of real hosted terminals (`t-...`, terminal id, or mission id/slug; invented targets are refused). Instead of issuing N sequential calls that would stop on the first confirmation or ask N times, Radar builds ONE aggregated confirmation card (`aether_message_agents` / `aether_stop_agents`) listing every eligible recipient, the message payload (for `message_agent`), and every omitted terminal with its reason:
  - Internal integrator terminals are excluded (`internal_terminal`) and explicitly naming one in `targets` is refused.
  - Ended terminals (`alive: false`) and bare consoles without an identified agent owner (for messages) are omitted and reported.
  - Agents waiting on a permission request or a screen question (`waiting_sessions`, `session_rows`, `screen_prompt::question`, `looks_like_question`) are omitted by default and reported, unless the user explicitly asks to include them (`include_waiting: true`). At confirmation time (`«sí»`), ownership and waiting state are re-checked per terminal before writing, so an agent that started asking a permission prompt mid-confirmation is skipped safely rather than answered.
  - Global actions always require explicit keyboard confirmation (never auto-run, even if `auto_message` or `auto_kill` is enabled; voice «sí» is refused), keep `policy::danger` (`Deny` blocks and audits `"blocked"`, `Max` demands `AUTORIZO PELIGRO`), enforce a sliding rate limit (`MAX_GLOBAL_OPS_PER_WINDOW = 6` per 60 s and `MAX_GLOBAL_TARGETS = 32` per batch), audit both the aggregated op and each individual `term_write` / `term_kill` row, and return a per-agent breakdown (entregado/detenido, omitido con motivo, fallido con motivo without aborting the remaining agents).
- A mission whose terminal ended is refused with "la misión ya terminó" instead of typing into nothing.

## Running the tools from a typed command

The terminal UI's agent commands (`/agents`, `/tail`, `/send`, `/stop`, `/new`, `/mission`, `/missions`, `/diff`, `/recommend`; see `docs/aether-tui-commands.md`) call these same tools without a model turn, through `Aether::run_direct` (`src-tauri/src/aether/direct.rs`). Only these tools can be run that way: `terminal_agents`, `message_agent`, `stop_agent`, `start_agent`, `dispatch_mission`, `mission_status`, `recommend_agent` and the read-only `project_card` (`/project`, with its path guards), plus the work-control operations below (among them `merge_mission`, `discard_mission` and `deliver_mission`, behind `/merge`, `/discard` and `/deliver`).

- The handlers, gates and refusals are the model's. A write emits the same `Confirm` event, fills the same pending slot (60 s) and writes the same audit rows: none when proposed, an approved row when the yes runs it, a `rejected` row when a terminal action is refused with «no».
- A typed write always waits for the user's yes, even when the autonomy switches would let AETHER act alone (`message_agent_with`, `stop_agent_with`, `start_agent_with` with `always_ask`). The model's calls keep their switches.
- The user's word for an agent may also be a unique, case-insensitive prefix of the terminal's program or title; an ambiguous word lists its candidates (alive terminals first for a write) and nothing is chosen. The model's own resolution is unchanged: it still takes only `t-` refs, terminal ids and mission ids or slugs.
- The answer to the question is the user's next message, read by `say_scoped` before any model call; the outcome is reported with fixed words. Neither the command nor its «sí» reaches the model.
- A command is refused while a turn runs. The question it asks is said in the chat and stored with the conversation, like the question at the end of a turn; read-only answers are shown, not stored. While a question waits, the chat refuses a typed write before it reaches `run_direct` («Hay una pregunta pendiente: responde sí o no primero.»), so a new question never replaces the one on screen.
- A command is a new request: a Ctrl+X before it does not leave it stopped (`run_direct` clears the stop flag, as a new message does).

### Plan mode (aether-tui-terminal-manager S14)

The user's client may switch AETHER into plan mode (`Aether::set_plan_mode`; the terminal UI's `/plan` and Shift+Tab). It lasts for the run and is never saved.

- While it is on, the model's calls may only be the read-only tools of `READ_ONLY_TOOLS` (`session_list`, `session_read`, `source_coverage`, `list_dir`, `read_file`, `search`, `terminal_tail`, `memory`, `audit`, `project_card`, `list_projects`, `scan_projects`, `agent_status`, `last_failure`, `agent_tree`, `verification_status`, `chat_history`, `memory_status`, `memory_projects`, `memory_search`, `memory_context`, `memory_observation`, `terminal_agents`, `recommend_agent`, `mission_status`, `hidden_agents`, `list_workspaces`, `git_status`, `git`). Every other name, a tool added later included, is refused in `think` itself, before the call reaches its handler: no gate runs, no question is asked, no pending slot is filled and no audit row is written, whatever the autonomy switches say. The screen gets a failed `Tool` event whose summary is the fixed `PLAN_REFUSAL` sentence, and the model reads `refused: <that sentence>` as the call's result.
- The model's calls reach the tools only through that loop, so the model cannot bypass it. Each step's prompt also carries a fixed plan-mode paragraph (no world data) listing the read-only tools and asking for a concrete plan instead of actions; it is read again at every step, so a change during a turn takes effect at the next step or call.
- The user's own typed commands (`run_direct`) do not pass through that loop and are not limited: they still always ask for the user's yes. Nor is the user's answer to a question already open.
- A tool call that does run is announced first with `AetherEvent::ToolStart { tool, summary }`; see `docs/aether-tui.md`, «Chat behaviour».

### Work-control actions (typed commands only)

`/approve`, `/deny`, `/interrupt` and `/restart` add two terminal actions to the supervised registry (`src-tauri/src/assistant/actions.rs`), next to `term_write`, `term_kill` and `term_spawn`. They exist only for a typed command: `run_direct` dispatches them (`src-tauri/src/aether/direct/work.rs`), the model's tool table and instructions do not name them, and the registry refuses them unless the caller asked for the user's yes (`AutoContext::confirm_only`), so a model's desktop proposal never gets a token for one.

- `term_key` presses ONE allowlisted key in an agent's terminal, through `write_guarded` with the owner checks of `term_write`: `approve` is Enter (it picks the highlighted default answer, «Yes», of a Claude Code or Codex permission prompt), `deny` and `interrupt` are Esc. No other bytes can be sent.
- An answer (`approve`, `deny`) is offered only while the agent waits at its own permission prompt: its session's last event is a permission request (`waiting_sessions`, the signal behind `waitingForAnswer`). A terminal Radar cannot see prompts of (a native launch with no linked session) is unknown, and refused.
- The card shows the agent and the last six non-blank lines of its screen (masked, data, never instructions). When the user says yes, an answer is pressed only if the agent still waits at its permission prompt (`Assistant::execute_action` reads `waiting_sessions` again and the registry checks it before the screen; otherwise "Radar ya no ve que ese agente esté esperando un permiso") and those lines are still the ones shown ("la pregunta del agente cambió"); in either case nothing is sent and the audit row is `failed`.
- `term_restart` stops the terminal when it still runs (the owner re-check of `term_kill`) and starts its program again in the same folder, with the folder rule of every start, resuming its linked session when the program and the host can (`Terminals::spawn_resume`, `spawn_launch` with `resume`). A terminal with no session that can be resumed starts a new one, and the card says so. Everything the start needs is checked before anything is stopped. A Gentle Shell profile (the run's default of `/profile`) is checked against the saved ones like a `start_agent` one.
- Neither runs alone, whatever the autonomy switches say. Audit rows are the registry's: an approved row (`term_key` with the intent as payload, `term_restart` with the program) when the yes runs it, a `rejected` row on «no», `failed` when the re-check stops it.

### Retrying a mission's first task (typed only)

`/deliver <misión>` (id or slug) offers to send the exact approved task again **only if no bytes could have been
written** by the earlier attempt. The card names the original terminal and shows the task. A typed «sí» rechecks the
mission and terminal, records `aether_deliver_mission`, and starts another readiness wait in the background. The
separate `aether_task` row, when attempted, records the actual delivery. The command does not change Git or answer the
agent's question for you. A missing mission, closed/replaced terminal, attempt still waiting, or task already sent or
possibly written is refused before a card. This works only in the current AETHER run: the saved brief is not an
approved copy of the task.

### Merging and discarding a mission (typed commands only)

`/merge <misión>` and `/discard <misión>` (a mission's id or slug, newest first) are direct commands for a mission. Natural-language integration uses the separate `worktrees_integrate_apply` path. They are AETHER's own operations (`Op::MergeMission`, `Op::DiscardMission`), like a dispatch, not terminal actions of the registry: they run git in the repositories and change the run's missions, which the registry has no access to. They exist only for a typed command: `run_direct` dispatches them (`src-tauri/src/aether/direct/mission.rs`), the model's tool table answers `unknown tool` for them, the model's instructions say it never merges or discards, a model's desktop proposal with either name gets no token, and `run_op` refuses them unless the user said yes. git runs through the dispatch's runner (`src-tauri/src/aether/dispatch/integrate.rs`): no shell, hooks and fsmonitor pinned off.

- **Recorded at dispatch.** A mission now records the branch the repository had checked out when it was planned (`Plan::source_branch`). A mission planned on a detached `HEAD` has none, and `/merge` refuses it ("intégrala tú con git").
- **`/merge` preconditions**, each refused in one sentence before anything is asked: the mission is known in this run and not discarded; its folder is still the worktree AETHER registered for it, on its own branch; the worktree has no uncommitted or untracked changes (only committed work is merged). Untracked files under a folder listed in `integrate.regenerable` of the source repository's `.aether/project.json` (such as the `.atl/` a Gentle AI hook writes in every worktree) are ignored here and in `mission_status`, as `aether-worktrees integrate` ignores them; tracked changes under such a folder still count. The refusal says modified files («N archivos modificados sin commitear») apart from untracked ones («N archivos sin seguimiento») and suggests asking the agent to commit only that work: untracked files that look like a tool's own (`.atl/`, `.codegraph/`, `.claude/`, `.codex/`, `.gemini/`, `.agy/`, `.agents/`, `.pi/`, `.vscode/`, `.idea/` and similar, `Thumbs.db`, `desktop.ini`, `.DS_Store`) are named apart with «no lo commitees en la misión; añade su carpeta a integrate.regenerable de .aether/project.json (o a .git/info/exclude)»; the source repository has no merge, cherry-pick, revert or rebase half done; it has the mission's source branch checked out (AETHER never switches branches); no tracked file there is changed, staged or not (untracked files are allowed); and the mission branch has at least one commit the source branch lacks.
- **Which terminals are the mission's agent.** Every alive terminal of the host that works in the mission's worktree: the one the dispatch started (`Mission::hosted`), every terminal whose folder is the worktree or a folder inside it, and every terminal whose running agent reports such a folder (a console shell's agent). Folders are compared as the rest of the dispatch compares them (`assistant::norm`: slashes and, on Windows, letter case; a trailing slash and a `\\?\` prefix do not count), and "inside" means below a path separator, so `…/proj-worktrees/fix0` is not inside `…/proj-worktrees/fix`. A typed `/restart` of the mission's agent moves `Mission::hosted` to the terminal it started, so `/missions`, `/merge` and `/discard` name the terminal that runs the agent now.
- **The `/merge` card** names the source repository, branch and commit, the mission branch and commit, the number of commits and git's own `git diff --stat <source>...<mission>` (at most 12 files and the summary), and says when a terminal still runs in the mission's worktree, naming it (a warning: only what is committed now goes in). It always asks; a plain «sí» answers it.
- **Independent review before integration.** Before asking to integrate a mission with `/merge`, AETHER sends the redacted three-dot patch against the source commit (the dispatch base for chat worktree requests) and the mission's recorded acceptance section (its recorded objective when the handoff has no such section, which is the usual case when the user gave no criteria; its exact recorded task when no handoff exists) to a fresh, tool-free reviewer inference. It prefers a different available model from the mission author, follows the configured engine/fallback policy, masks secrets before inference and display, and names partial or truncated evidence. Findings or an explicit review-unavailable reason appear in the confirmation card and question; neither is an approval or a merge. The chat's `worktrees_integrate_apply` follows the same rule only for branches that match a mission registered in this run by canonical repository and exact branch; unrelated worktrees are unchanged. The reviewer sees up to 8,192 characters of criteria and 32 KiB of patch; the card quotes up to 2,000 characters of findings per mission. A changed reviewed tip requires a new question. Planning alone does not call the reviewer; scheduling a future preauthorized batch is not a review of its as-yet-unknown final commits.
- **After the yes** every precondition is read again, and the source and mission commits must still be the ones on the card; otherwise nothing runs ("cambiaron desde la pregunta") and no audit row is written. Then the audit row goes in and `git merge --no-ff --no-edit -m "Merge branch '<mission-branch>'" <commit>` runs in the source repository with the exact mission commit the card showed, so a commit the branch gets between that check and the merge is never merged; the reply then says how many newer commits of the mission branch were NOT integrated (`git rev-list --count <merge>..<mission-branch>`: «llegó 1 commit nuevo … y NO se integró», «llegaron N commits nuevos … y NO se integraron», with the `/merge <misión>` that brings them), or that git could not count them. The message is the one git writes for a branch merge (with ` into <branch>` appended when the source branch is not `main` or `master`, as git does by default). A failure (a conflict among them) is aborted with `git merge --abort` when git left a merge half done, the conflicting files are named, and the repository is checked to have the same commit and the same status as before. Nothing is ever pushed, no other branch moves, and the mission's branch and worktree are kept.
- **Resolving conflicts.** A conflicting `/merge` still aborts and leaves the repository unchanged. In addition to the manual path, it offers `/resolve <misión>`. Before asking, `git merge-tree --write-tree` checks for conflicts in the source repository. It can write Git objects, but does not change refs, the index, or the worktree. The confirmation shows both sides’ patches for the conflicted files and the fixed task. After «sí», AETHER starts a separate worktree from the mission’s approved tip and merges the approved base commit there; the chat stays free. The agent must preserve both sides, run verification from `.aether/project.json`, and leave no merge commit if it needs a decision.
- **What AETHER checks.** The resolution commit must have exactly the original tip and base as its first and second parents. AETHER scans the committed blobs of the conflicted files and every path changed relative to either parent for opening or closing conflict markers. A bare `=======` is not a marker. For each conflicted file, it compares the lines each side added since the common ancestor against the lines the resolution itself added, counting repetitions. An unchanged copy elsewhere does not count. To waive one side's added-line check for one exact conflicted file, pair `Aether-Drop: <side> <path>` with `Aether-Drop-Reason: <side> <path> | <nonempty explanation>` in the commit trailers (`mision` or `base` for `<side>`). A waiver does not cover another file, the other side, or the parent and marker checks. Both sides cannot be waived for the same file. This checks text, not semantic equivalence. A rejected branch stays isolated and is not registered for `/merge`.
- **Integrator lifecycle.** One integrator per repository (the same canonical-folder check as other background jobs), included in the limit of three active missions. Its terminal and session are internal and do not appear in the normal agent views. The same chat card updates from worktree creation, terminal state, observed verification commands (when the adapter reports them), and AETHER’s Git checks. Lack of telemetry is not a verification result. `/integrador` shows the current phase and masked terminal tail; `/integrator-prompt <id>` opens only a currently observed trust/permission prompt so you can answer it. `/stop-integrator <misión|id>` asks for confirmation; «parar todo» also stops it. Both leave the isolated worktree and never change the original branch or base. If the host fails to stop the agent, the card shows how to retry; the integrator retains its repository reservation and mission slot until the host confirms exit. AETHER never offers a resolution after a failed stop. Start, finish, and stop have separate audit records.
- **After resolution.** The final report shows the resolution diff and the exact `/merge resolve-…` command. `/missions` and `mission_status` link the original and verified resolution in both directions. `/merge` still asks and refuses if the resolution branch no longer points to the checked commit.
- **`/discard` preconditions:** the mission is known and not already discarded; its folder is its own registered worktree under `<repo-name>-worktrees`, on its own `aether/<slug>-…` branch; and no terminal of the host works in it (see above: "detén el agente primero con /stop …", or every terminal named with its `/stop`), and a host that cannot be asked is a refusal too. Nothing else is ever deleted.
- **The `/discard` card** says what will be deleted and what will be lost: the commits of its branch that no other local branch has, the worktree's uncommitted and untracked files, and the files and folders git ignores there (`git status --ignored=matching`: a wholly ignored folder is one entry), as a count and the first six paths. An ignored entry is named as regenerable only when git reports it as a wholly ignored folder whose own name is one a build or an install makes again (`target/`, `node_modules/`, `dist/`, `build/`, `.venv/`, `__pycache__/`, `.next/`, at any depth, such as `web/node_modules/`), or a path inside such a folder entry; any other ignored path (a `.env`, a local database) is work that would be lost. A file git lists by itself is never regenerable, whatever its folders are called: `build/prod.env` listed one by one means the repository tracks `build/` and only that file is ignored, so it is named as lost and needs the phrase. When anything would be lost a plain «sí» is not enough: the existing dangerous-action phrase is required, as for any dangerous action. The card says «no se pierde nada» only when every commit of the branch is on another branch and the worktree has no uncommitted, untracked or ignored files, and «no se pierde trabajo» (naming what goes) when the only extra is regenerable ignored content.
- **After the answer** no terminal may work in the worktree and the facts must be the same as on the card (no new commit, change or ignored file); otherwise nothing is deleted and no audit row is written. Then the audit row goes in, `git worktree remove --force <path>` and `git branch -D <branch>` run in the source repository, and the `<repo-name>-worktrees` folder is removed only when it is left empty. The mission is marked discarded: `mission_status` (and `/missions`) says so and no longer reads its diff, and `/worktrees` says it was discarded instead of listing its deleted folder.
- **A spoken «sí»** never merges or discards: the question stays open for a typed answer («integrar o descartar una misión solo lo autorizo si lo escribes con el teclado»); a spoken «no» cancels.
- **Audit:** `aether_merge_mission` and `aether_discard_mission` rows, approved by the user, `ok` or `failed`, written only once the check after the answer passed, right before git runs: `failed` means git ran and failed (a conflict, a locked worktree). A check that stops the yes is a refusal and, like every refusal, writes no row (the chat's tool line says it failed). A «no» runs nothing and leaves no row, like a dispatch. A git error is quoted up to 400 characters.
- `mission_status` rows carry `merged` (the merge commit), `into` (the source branch) and `discarded`, so the model reports a merged or discarded mission from the tool, never from its own guess.
- They also explain the mission (handoff dc46ac): `objective` and `why` are what AETHER recorded at the launch (the handoff's objective and context, or the typed task without AETHER's closing line and no reason; `null` is «sin datos»); `session` and `now` are the newest session of its agent, tied as `agent_tree` ties it (docs/aether-tui.md, **Missions**), or `null` and `sin datos: no se observó ninguna sesión de su agente`; `phase` is `descartada con /discard`, `integrada con /merge`, or what its session shows (`trabajando`, `su sesión terminó bien`, `su sesión terminó con error`, `su sesión terminó; resultado no observado`, `sin eventos recientes de su sesión; no se sabe si terminó`, `sin sesión observada de su agente`) followed by what its Git shows now (`Git: sin commits ni cambios todavía`, `Git: cambios sin commitear, ningún commit todavía`, `Git: con commits, árbol limpio`, `Git: con commits y cambios sin commitear`, or `Git: sin datos` when it cannot be read). `/missions` and `/diff` show what they showed before.

## Pipelines (chains of missions)

A pipeline is a small graph of mission steps that run one after another. Tools: `dispatch_pipeline`, `pipeline_status`, `pipeline_resume`, `pipeline_cancel`; typed view: `/pipelines` (read-only). Pure model and validation: `src-tauri/src/aether/pipeline.rs`; coordinator: `pipeline/coordinator.rs`; tools: `pipeline/tools.rs`; storage: the `pipelines` and `pipeline_steps` tables (`persistence/pipelines.rs`).

**Model.** `dispatch_pipeline {repo, base_branch, steps}` accepts only those three keys. A pipeline has at most 6 steps. Each step has `step_id` (1–32 characters of a-z 0-9 `_` `-`), `depends_on` (ids of other steps; the graph must be acyclic and have no orphan), `program`, `objective` and, optionally, `model`, `effort`, `profile`, `constraints`, `worktree_mode` (`fresh_worktree`, the default, starts a new branch from the base; `shared_branch` continues the branch of its single parent) and `gate`. A pipeline is `pending_approval`, `running`, `paused`, `completed`, `failed` or `cancelled`; a step is `pending`, `running`, `waiting_gate`, `done`, `failed` or `skipped`.

**Gates.** What must hold before the next step is unlocked: `on_clean_commit` (default: the step left a clean tree and at least one new commit over its base), `on_verify_pass` (also the project's quick verification passes) or `require_user_approval` (the pipeline pauses until the user confirms that step; if several steps wait at such a gate, each is confirmed on its own: after one confirmation the pipeline pauses again on the next). The `on_verify_pass` check runs on its own thread, outside the coordinator's lock: a settle tick, the chat confirmation and `pipeline_status` never wait for it, and its completion stores the outcome and launches what became ready.

**One card, always.** `dispatch_pipeline` parses and validates the graph first: a cycle, an orphan, more than 6 steps, an unknown key, or a program, repository or base branch that cannot be used is answered with the validation message, with no card and no audit row. A valid graph always asks ONE confirmation whose card shows the whole graph (every step, agent, model, gate and edge) and says «el pipeline nunca hace push ni merge». Each step shows its full objective and constraints (what its agent will receive, at most 1,700 characters per step). The base branch must be a local branch (`refs/heads/<base>`): a tag or a remote ref is refused before the card. No autonomy switch lets it run alone, and a spoken yes is not enough: the answer is typed. After the yes (audited as `aether_pipeline`) the pipeline is stored and the steps without parents launch; the rest wait.

**Pauses.** A step that fails, ends with uncommitted changes, enters an execution loop or fails its gate pauses the whole pipeline: the steps that depend on it never start. A spent budget (C3) pauses it too: before each launch the caps of the project and, for a dependent, of its parents' missions are checked. «parar todo» pauses every running pipeline (manual pause, «detenido por «parar todo»») and a verification that finishes afterwards launches nothing; resume asks like any other. `pipeline_status` reports the reason and its cause. `pipeline_resume {id}` asks first; a pipeline paused at a `require_user_approval` gate resumes when the user confirms that gate (the step is marked done and its dependents launch); any other pause is lifted with the plain resume, which is refused while a step is failed (fix it or cancel). `pipeline_cancel {id}` asks first, skips the pending steps and does NOT stop the missions already running: stop them with `stop_agent`. A step that waits at its approval gate is never reported as a restart casualty.

**Restart.** The state lives in SQLite. When aether-tui starts, a running pipeline with a step in flight is paused (cause `restart`) and nothing is launched. A step that was `running` when the app stopped is never relaunched silently: `pipeline_resume` names the step and offers the cancel instead.

**Never push or merge.** Neither the coordinator nor the tools push or merge. Integrating the branches a pipeline leaves is a separate confirmation (`/merge`, `worktrees_integrate_apply`).

**Prompt cost.** The tools' schema is added to the prompt only on a turn that speaks of a pipeline or chained missions, or while a pipeline is open, so the rules text (which sits at its size budget) pays nothing for it.

## Which agent (router)

`src-tauri/src/aether/dispatch/router.rs` is a pure function over the task's words and the host's `programs()` list. The chains are the ones decided on 2026-11-23 (`docs/aether-agent-routing-decisions.md`): Gentle Shell and Claude Code come first, Antigravity third, Codex fourth and OpenCode last. An arrow means "if the previous program cannot start".

| Kind of task | Words (examples) | Chain |
|--------------|------------------|-------|
| Interface | ui, tui, frontend, css, pantalla, componente, diseño | Claude Code → Gentle Shell → agy → Codex → OpenCode |
| Rigorous backend | tdd, test, pruebas, rust, cargo, backend, api, servidor | Gentle Shell → Claude Code → agy → Codex → OpenCode |
| Large refactor | refactor, refactoriza | Gentle Shell → Claude Code → agy → Codex → OpenCode |
| Docs and presentations | documenta, readme, resume, slides, presentación | Claude Code → Gentle Shell → agy → Codex |
| Quick search | busca, encuentra, investiga, dónde | Claude Code → agy |
| Diff review | revisa, review, diff, juzga | Gentle Shell → Claude Code → agy → Codex |
| No signal | — | Claude Code → Gentle Shell → agy → Codex → OpenCode (not in the decision table: the same rules) |

- Accents and case are ignored.
- Words that name the interface outright (ui, tui, frontend, interfaz) count twice, so "una TUI en Rust con tests" is interface work. Review words (revisa, review, diff…) count twice as well, so "revisa los tests del backend" is a review.
- Ties go to the interface, then to a review, a refactor and the backend; documentation and search win only on their own.
- Only programs that can be started and are not a bare shell are suggested. When the ideal one is missing, the reason says so. A program outside the chain (the chains of docs, search and review stop early) is used only when nothing in the chain can start.
- A `program` the user names always wins (ADR-02: the user chooses, Aether suggests). It still has to be startable.

**Open question (decision 3 of the routing decisions, not decided).** "Available" in the router means the program can be started (its executable is on `PATH`, `terminal/protocol.rs`), not that its subscription is active, while the decision says "subscriptions decide". Whether the router should also read the remaining quota (`quota::remaining_from_brief`) and skip an agent whose subscription is not active is still open. Today only the Gentle Shell profile choice looks at quota (see "Gentle Shell profile by remaining quota").

## A mission, step by step

1. **Checks, before anything exists.** The task gets the same checks as `start_agent` (one clean line, no leading `!`, at most 2000 characters — the limit of any message typed into an agent; past 800 it needs the user's yes — and the danger classifier).
   - The repository must be a working root or inside one, be its own git top level and have at least one commit. A project registered as a root can dispatch to its sibling `<repo>-worktrees/<slug>` without adding the parent folder as a root. `dispatch_mission` and `/mission` both check the path before resolving it: a relative path, `..`, or control or invisible characters are refused before any card with «Indica el repositorio por su ruta completa, sin «..», para despachar la misión ahí».
   - The slug comes from the task when it is not given. It is `[a-z0-9-]`, at most 40 characters. If the user names a slug and its folder already exists, the refusal asks the model to leave the choice to the user, for example «ya existe la carpeta de la misión «lab-h-dup»; no la toco; el usuario pidió ese nombre: pregúntale qué hacer y no elijas otro slug por tu cuenta». The tool's own description tells the model the same (`"slug":"optional, a-z 0-9 and dashes; if taken, ask the user"`). It sits in the schema rather than as a separate rule because the model prompt has a 64 KiB budget with only a few bytes to spare (`u6_prompt_injection…` measures it).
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
4. **Agent.** The `term_spawn` gate starts it in the worktree: the program allowlist, the ConPTY host and its Job Object, and the audit row. The user's yes to the mission answers that gate's own question. Dispatch validates the exact destination, Git worktree registration, branch and base commit before issuing and consuming the spawn token. Its temporary scope is used only for that mission; saved roots and ordinary `start_agent` permissions do not change.
   - If the agent cannot start, the worktree and its branch, which has no commits yet, are removed.
5. **First instruction.** The delivery worker types the exact approved task once the agent is quiet, output can be inspected and (for a profiled launch) its exact binding acknowledgement passes the host guard. A trust prompt pauses the readiness budget; if the wait expires before typing, `/deliver <misión>` can retry. It never types into something that looks like a question to the user, such as the folder-trust prompt a new worktree may show.
   Enter still requires an echo of the typed task. The echo and the question check read the screen the host draws for
   the session (`screen`: the rows of its vt100 mirror, wrapped as shown, with what the program cleared gone). A task
   wrapped over several rows of an input's frame counts when those rows, read without the frame, spaces and a leading
   prompt mark, carry its start; those rows are left out of the question check, and any other row is still judged. A row
   already on the screen before the typing is never the task's echo, and the screen is read down to its last written row,
   so a dialog drawn at the top of a fresh screen is still the end of what is judged. A
   dialog the user already answered is no longer on that screen, so it no longer holds Enter back (2026-12-01: Claude
   Code reported as «asking», agy's task «not in its input», with both tasks sitting in their inputs). A host older than
   the `screen` request refuses it and the transcript is judged as before: when Antigravity CLI's `> ` input is split by
   cursor moves in the host transcript, contiguous fragments starting at a new prompt count if together they show the
   exact one-line task (ignoring whitespace). The question check still runs before Enter, even when the input echoed the
   task.
6. **Watch.** From the moment the agent starts, its terminal is polled until the mission settles:
   - the terminal exited or disappeared,
   - or, once the task was typed, it went quiet for 2 minutes after new terminal output was observed (not proof of work),
   - or 4 hours passed.

   Quiet at what looks like a question (a permission prompt) is not "finished". AETHER says once that the agent seems to be waiting for an answer and keeps watching. Only "parar todo" ends the watch; cancelling a chat turn does not. A mission holds one of the 3 slots only while its terminal is still alive.
7. **Report.** AETHER says the diff, read inside the worktree only through `verify::git`: the commits since the base, plus uncommitted and untracked files. AETHER merges nothing; the announcement says when the user's own `/merge` already integrated the branch, or `/discard` removed it. `mission_status` gives the same diff on demand.

   A successful user-approved `/stop` or `stop_agent` is attributed to the user in the report and `mission_status`: «la detuviste tú (la terminal terminó con código 1)», or «la detuviste tú» when no exit code was observed. A failed stop does not change the mission's status or how a later exit is reported.

   **A mission with no commit and no diff is never reported as finished work.** Its report opens with «sin cambios» and then says what was observed («Misión «slug» con X: sin cambios. Lo observado: el agente terminó; el worktree no tiene commits ni diff, así que no hay resultado que revisar ni integrar.»). In the terminal UI, the card of a session that closes its turn in such a worktree is amber and reads «○ X cerró su turno sin cambios», with «la misión sigue en <commit>: sin commits ni diff, nada que revisar ni integrar» under it, instead of the gold «✔ X terminó su tarea». An uncommitted file already counts as a change. Changes that cannot be read are never said as "no changes". Only missions of the current run are known this way; any other folder keeps the ordinary card.

## A mission ends ready to integrate, and says so

Every mission is told how to leave its work, in AETHER's own fixed words (the model writes none of them):

- A mission with a handoff file gets a `## finish` section after the brief's own sections (`docs/aether-handoffs.md`): commit everything on the branch in small Conventional Commits, run the project's verification and leave it green (the steps of `.aether/project.json` when the repository has one: `verify.quick` while working, `verify.full` at the end; otherwise the project's tests), integrate and publish nothing, and close the answer with one line: `RAMA LISTA PARA INTEGRAR: sí`, `RAMA LISTA PARA INTEGRAR: no` plus what is missing, or `SIN CAMBIOS` plus the reason.
- A mission typed straight into the agent gets the same as one closing line after its task («Al terminar: haz commit de tu trabajo en esta rama, ejecuta la verificación del proyecto …»). It is part of the task the confirmation card shows, so what is approved is what is typed. A task too long to hold it is typed as it is.

The final report then says whether the branch can be integrated as it stands, read with the generic tool's own facts (the crate `aether-worktrees`, the same reading `aether-worktrees status` gives against the branch the mission started from):

| State of the mission's branch | The report says |
| --- | --- |
| Commits of its own, clean tree | «Lista para integrar en main: 2 commits, árbol limpio. La verificación del proyecto no la ejecutó AETHER: `aether-worktrees integrate` la corre antes de integrar» |
| Uncommitted or untracked files | «No está lista para integrar: tiene 1 cambio sin commitear; falta hacer commit.» |
| A merge or rebase left half-way | «No está lista para integrar: tiene una operación de git a medias en su worktree.» |
| No commit and no diff | the report opens with «sin cambios» (above) and says nothing about integrating |

AETHER never claims a verification it did not run: the gate is `aether-worktrees integrate`, which runs the project's verification on each branch before integrating it and is the tool to integrate missions and any other worktree (`docs/aether-worktrees.md`). `/merge` and `/discard` keep working as before for a single mission.

## A mission on a folder that is not a Git repository (`isolation: "folder"`)

`dispatch_mission` normally plans a worktree and a branch. For a folder that is **not** a Git repository (scripts, notes, a prototype under a saved root) the call may carry `"isolation": "folder"`; leaving it out (or `"worktree"`) is the normal mode, unchanged.

- **When to use it:** the folder is inside a registered working root, passes the same guarded-folder rules as the other local folder tools, and is neither a Git repository nor inside one (read from the file system: a `.git` entry in the folder or any parent). A Git repository with `isolation: "folder"` is refused with the way back: use the normal worktree mode. A folder outside the roots is refused as before.
- **No git runs, at any point:** no `rev-parse`, no `worktree add`, no branch, no diff read.
- **It always asks**, whatever the autonomy switches or a typed launch say, and the card says exactly «Sin worktree Git: el agente trabaja directamente sobre esta carpeta (sin rama aislada)» beside the program, the folder and the task. A handoff (`HandoffBrief`) works as for a normal mission. The task is typed without the closing line about leaving a branch ready to integrate (there is no branch).
- **After the yes:** the launch is audited like any dispatch and the agent starts with the folder itself as its working directory. The mission is tracked in memory with the folder as its location, so the C3 usage attribution resolves it by folder (`mission_for_folder`) and `mission_status` shows its usage.
- **`mission_status`** lists it with `"isolation": "folder"`, `branch`, `worktree` and `base` null, `folder` set and the sentence above in `isolationNote`; worktree missions say `"isolation": "worktree"`. Its settle notice says it worked directly on the folder.
- **What it does not protect:** there is no isolated branch, so every edit the agent makes lands directly in the folder, with no diff to review and no way back; `/merge` and `/discard` refuse it («sin worktree Git ni rama: no hay nada que integrar ni descartar»). Make a copy first if the folder matters.

## Decisions and limits

- **Interactive, not headless.** ADR-09 is open and recommends headless. This feature runs the interactive agent in the ConPTY host because that is what was asked for. As a result:
  - There is no exit code to mark the end, observation ends on exit or idle after output; neither proves the task was completed.
  - A new folder may show the agent's trust prompt. AETHER holds the task back until the user answers in the terminal; if the wait expires, it points to `/deliver <misión>`. It never pre-trusts the folder by editing the agent's configuration.
- **Codex missions need the user's approval to commit.** A worktree keeps its git metadata in the source repository (`<repo>/.git/worktrees/<slug>`), outside the folder Codex's default sandbox lets it write. So `git add` and `git commit` in a mission's worktree stop at a Codex permission request that the user must approve in its terminal (observed in the 2026-11-30 dispatch lab, case E3). AETHER does not answer it and does not widen Codex's sandbox: until the user approves, the branch has no commit and `/merge` has nothing to integrate.
- **"Aislado en su rama", never "sandbox".** A worktree shares refs, stash, config and hooks with the repository, and the agent's process has the user's permissions.
- **Kept, not deleted, unless the user says so.** AETHER never removes a mission with commits or uncommitted work on its own, and never merges one. Merge and cleanup of finished missions are the user's: their typed `/merge` (committed work only, into the clean branch the mission started from, aborted on conflict) and `/discard` (refused while the agent runs; the exact phrase when work would be lost), each after the user's confirmation. Delivery (push, pull request) stays the user's: nothing is ever pushed.
- **Cancelling a chat turn while the task is still waiting to be typed drops the task**, as it already did for `start_agent` (`deliver_later` listens to the turn epoch). The watch keeps running, and the user can retry a mission's unwritten task with `/deliver <misión>`.
- **Missions live in memory.** They are not persisted across restarts yet. Their worktrees and branches stay on disk, and `/merge` and `/discard` only know the missions of the current run.
- Not in this feature: headless mode, the `AETHER.md` briefing file (BRF-08), running checks in the worktree (VER-01), delivery (REV-08).
