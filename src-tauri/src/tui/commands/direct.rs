//! The agent commands of the input bar (aether-tui-terminal-manager S11) and the work-control ones (S13, `/merge` and
//! `/discard` among them): what the user
//! typed, as one of AETHER's tool calls, and the tool's answer as lines a person reads. Parsing and wording only: the
//! call runs through `aether::Aether::run_direct` (same gates, confirmation and audit as the model's calls), on the chat
//! panel's turn thread. `/watch` alone and `/watch off` only read the panel's own list.
//!
//! Every refusal is one sentence that ends with the command's usage, taken from `COMMANDS` like everything else.
use super::{find, COMMANDS};
use crate::aether::protocol::Call;
pub(crate) use crate::tui::settings::Aliases;
use serde_json::{json, Value};
use std::path::Path;

#[cfg(test)]
mod tests;

/// Lines `/tail` shows when no count is given, and the most it shows.
pub(crate) const TAIL_DEFAULT: usize = 20;
pub(crate) const TAIL_MAX: usize = 60;
/// Agents listed by `/agents` (the tool's own cap is lower; this only bounds the text).
const ROWS: usize = 24;
/// Characters of one shown field (a title, a folder).
const FIELD: usize = 120;
/// Characters of the summary of the prompt a recommendation says would be sent (what `recommend_agent` cuts it to).
const PROMPT_SUMMARY: usize = 200;

/// One agent command, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Direct {
    Agents,
    Tail { agent: String, lines: usize },
    Send { agent: String, text: String },
    Stop { agent: String },
    /// `/new <programa> [carpeta] [tarea]`. `folder` is `Some` when typed as `@carpeta`; otherwise the first word of
    /// `task` may still be the folder (an existing directory: `with_typed_folder`, on the turn thread) and, when it is
    /// none, the radar's selected session gives it. `task` is `None` when nothing follows: the agent opens without one.
    New { program: String, folder: Option<String>, task: Option<String> },
    Open { agent: String },
    Mission { repo: String, task: String },
    Missions,
    Diff { mission: String },
    /// Launch two isolated missions with the same task and separate model choices.
    Compare { repo: String, model: String, other_model: String, task: String },
    /// Read the paired diff and evidence for either member of a comparison group.
    Comparison { mission: String },
    /// Typed-only operations. Discard also accepts a comma-separated list of mission IDs or slugs.
    Merge { mission: String },
    Resolve { mission: String },
    Integrator,
    StopIntegrator { mission: String },
    IntegratorPrompt { mission: String },
    Discard { mission: String },
    /// Retry the exact, unwritten first task of an existing mission.
    Deliver { mission: String },
    Recommend { task: String },
    /// S13 `/approve`, `/deny`, `/interrupt`: one allowlisted key to that agent (`key` is the intent the registry knows).
    Key { key: Key, agent: String },
    Restart { agent: String },
    /// terminal-manager S8 `/forget`: an ended terminal leaves the host's list (typed-only, always asks).
    Forget { agent: String },
    /// tui-remodel S4 `/hide`, `/unhide`, `/hidden`: AETHER's `hide_agent`, `unhide_agent` and `hidden_agents`. An agent is
    /// a session id, a hosted terminal (`t-…`) or a mission; hiding is a reversible view flag, so nothing is asked.
    Hide { agent: String },
    Unhide { agent: String },
    Hidden,
    /// `/watch <agente>`: resolved on the turn thread, then watched by the panel.
    Watch { agent: String },
    /// `/watch` alone and `/watch off <agente>`: the panel's own list, answered at once.
    WatchList,
    Unwatch { agent: String },
    Alerts,
    /// `repo`/`folder` are `None` when not typed: the radar's selected session gives them.
    Worktrees { repo: Option<String> },
    Project { folder: Option<String> },
    Memory { query: Option<String> },
    Profile { name: Option<String> },
    /// `/folders`: the approved launch folders (`assistant::actions::folders`), outside the roots, where starting an agent
    /// no longer asks. `/folders forget <carpeta>` revokes one at once: it only narrows what starts without a yes.
    Folders,
    ForgetFolder { folder: String },
    /// `/roots`: the working roots in use (aether-install-setup S3); `/roots add <ruta>` and `/roots remove <ruta>` save or
    /// forget one with an audit row. Typed-only and with no model, so they work with no provider configured.
    Roots,
    AddRoot { path: String },
    RemoveRoot { path: String },
    /// C5 `/prs`: the open PRs of the radar's selected project with a CI traffic light (the read-only `pr_status` tool).
    Prs,
    /// `/integrations`: local cross-project Cloud Integration status, or a confirmed refresh/cancel of one root.
    Integrations { action: Option<CloudAction>, folder: Option<String> },
    /// `/nube`: the machines of the user and the jobs of a project in them.
    Machines { folder: Option<String> },
    /// `/nube auth [máquina]`: verifies real provider authentication on paired VM agent accounts.
    MachinesAuth { machine: Option<String> },
    /// A typed Compute request. It is intentionally not an agent-tool `Call`.
    Compute { command: &'static str, args: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloudAction { Refresh, Cancel }

/// What `/approve`, `/deny` and `/interrupt` press, by intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Approve,
    Deny,
    Interrupt,
}

impl Key {
    fn intent(self) -> &'static str {
        match self {
            Key::Approve => "approve",
            Key::Deny => "deny",
            Key::Interrupt => "interrupt",
        }
    }
}

/// `Uso: <usage> — <about>.` for the command `name` of the table.
pub(crate) fn usage_note(name: &str) -> String {
    match find(name) {
        Some(c) => format!("Uso: {} — {}.", c.usage, c.about),
        None => super::unknown_note(name),
    }
}

/// A refusal (from a tool or from the resolution of an agent) as one sentence with the usage of `name`. The model-facing
/// tool names some refusals mention are given as the commands that do the same here.
pub(crate) fn refusal(why: &str, name: &str) -> String {
    let why = in_commands(why.trim().trim_end_matches(['.', ';', ' ']));
    let mut chars = why.chars();
    let why: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    let usage = find(name).map(|c| c.usage).unwrap_or_default();
    format!("{why}. Uso: {usage}")
}

/// What a tool said, with the model-facing tool names it mentions given as the commands that do the same here.
fn in_commands(said: &str) -> String {
    said.replace("terminal_agents", "/agents")
        .replace("stop_agent", "/stop")
        .replace("mission_status", "/missions")
        .replace("unhide_agent", "/unhide")
        .replace("hidden_agents", "/hidden")
        .replace("de agent_tree", "del radar")
}

/// One word of `arg`, and the rest. A word that starts with `"` (or `@"`) runs to the next `"`, so a folder with spaces
/// can be typed; the quotes are not part of it.
fn word(arg: &str) -> Option<(String, &str)> {
    let s = arg.trim_start();
    if s.is_empty() {
        return None;
    }
    let (at, body) = match s.strip_prefix('@') { Some(body) => ("@", body), None => ("", s) };
    if let Some(quoted) = body.strip_prefix('"') {
        let end = quoted.find('"')?;
        return Some((format!("{at}{}", &quoted[..end]), &quoted[end + 1..]));
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    Some((s[..end].to_owned(), &s[end..]))
}

/// Exactly one word and nothing after it.
fn only_word(arg: &str) -> Option<String> {
    let (one, rest) = word(arg)?;
    rest.trim().is_empty().then_some(one)
}

/// Nothing (`Some(None)`: the radar's selection gives it) or exactly one folder, quoted when it has spaces and with an
/// optional `@`; `None` when more than one word was typed.
fn optional_folder(arg: &str) -> Option<Option<String>> {
    if arg.trim().is_empty() {
        return Some(None);
    }
    let folder = only_word(arg)?;
    let folder = folder.strip_prefix('@').unwrap_or(&folder).trim().to_owned();
    (!folder.is_empty()).then_some(Some(folder))
}

impl Direct {
    /// The command `word` with what was typed after it. `None` when `word` is not an agent command; `Some(Err(note))`
    /// when it is one and its arguments do not fit (the note is the usage).
    pub(crate) fn parse(word_typed: &str, arg: &str) -> Option<Result<Direct, String>> {
        let usage = || usage_note(word_typed);
        let rest = |s: &str| Some(s.trim().to_owned()).filter(|t| !t.is_empty());
        let parsed = match word_typed {
            "agents" => arg.trim().is_empty().then_some(Direct::Agents),
            "missions" => arg.trim().is_empty().then_some(Direct::Missions),
            "tail" => word(arg).and_then(|(agent, after)| match only_word(after) {
                None if after.trim().is_empty() => Some(Direct::Tail { agent, lines: TAIL_DEFAULT }),
                None => None,
                Some(n) => n.parse::<usize>().ok().filter(|n| *n > 0).map(|n| Direct::Tail { agent, lines: n.min(TAIL_MAX) }),
            }),
            "send" => word(arg).and_then(|(agent, after)| rest(after).map(|text| Direct::Send { agent, text })),
            "stop" => only_word(arg).map(|agent| Direct::Stop { agent }),
            "open" => only_word(arg).map(|agent| Direct::Open { agent }),
            "diff" => only_word(arg).map(|mission| Direct::Diff { mission }),
            "compare" => match word(arg) {
                Some((mission, after)) if after.trim().is_empty() => Some(Direct::Comparison { mission }),
                Some((repo, after)) => word(after).and_then(|(model, after)| word(after).and_then(|(other_model, task)| {
                    rest(task).map(|task| Direct::Compare { repo: repo.strip_prefix('@').unwrap_or(&repo).to_owned(), model, other_model, task })
                })),
                None => None,
            },
            "merge" => only_word(arg).map(|mission| Direct::Merge { mission }),
            "resolve" => only_word(arg).map(|mission| Direct::Resolve { mission }),
            "integrador" => arg.trim().is_empty().then_some(Direct::Integrator),
            "stop-integrator" => only_word(arg).map(|mission| Direct::StopIntegrator { mission }),
            "integrator-prompt" => only_word(arg).map(|mission| Direct::IntegratorPrompt { mission }),
            "discard" => arg.split(',').map(|name| only_word(name.trim()))
                .collect::<Option<Vec<_>>>().map(|names| Direct::Discard { mission: names.join(",") }),
            "deliver" => only_word(arg).map(|mission| Direct::Deliver { mission }),
            "recommend" => rest(arg).map(|task| Direct::Recommend { task }),
            "new" => word(arg).and_then(|(program, after)| match word(after) {
                Some((at, task)) if at.starts_with('@') => {
                    let folder = Some(at[1..].trim().to_owned()).filter(|f| !f.is_empty());
                    folder.map(|folder| Direct::New { program: program.clone(), folder: Some(folder), task: rest(task) })
                }
                _ => Some(Direct::New { program, folder: None, task: rest(after) }),
            }),
            "mission" => word(arg).and_then(|(repo, after)| {
                let repo = repo.strip_prefix('@').unwrap_or(&repo).to_owned();
                rest(after).filter(|_| !repo.is_empty()).map(|task| Direct::Mission { repo, task })
            }),
            "approve" => only_word(arg).map(|agent| Direct::Key { key: Key::Approve, agent }),
            "deny" => only_word(arg).map(|agent| Direct::Key { key: Key::Deny, agent }),
            "interrupt" => only_word(arg).map(|agent| Direct::Key { key: Key::Interrupt, agent }),
            "restart" => only_word(arg).map(|agent| Direct::Restart { agent }),
            "forget" => only_word(arg).map(|agent| Direct::Forget { agent }),
            "hide" => only_word(arg).map(|agent| Direct::Hide { agent }),
            "unhide" => only_word(arg).map(|agent| Direct::Unhide { agent }),
            "hidden" => arg.trim().is_empty().then_some(Direct::Hidden),
            "watch" => match word(arg) {
                None => Some(Direct::WatchList),
                Some((first, after)) if first.eq_ignore_ascii_case("off") => only_word(after).map(|agent| Direct::Unwatch { agent }),
                Some(_) => only_word(arg).map(|agent| Direct::Watch { agent }),
            },
            "alerts" => arg.trim().is_empty().then_some(Direct::Alerts),
            "worktrees" => optional_folder(arg).map(|repo| Direct::Worktrees { repo }),
            "project" => optional_folder(arg).map(|folder| Direct::Project { folder }),
            "prs" => arg.trim().is_empty().then_some(Direct::Prs),
            "integrations" => match word(arg) {
                None if arg.trim().is_empty() => Some(Direct::Integrations { action: None, folder: None }),
                Some((verb, after)) => optional_folder(after).flatten().and_then(|path| {
                    let action = match verb.to_ascii_lowercase().as_str() {
                        "show" => None,
                        "refresh" => Some(CloudAction::Refresh),
                        "cancel" => Some(CloudAction::Cancel),
                        _ => return None,
                    };
                    Some(Direct::Integrations { action, folder: Some(path) })
                }),
                None => None,
            },
            "compilar" | "equipos" | "gasto" | "ausencia" | "llevar" =>
                Some(Direct::Compute { command: find(word_typed)?.name, args: arg.trim().to_owned() }),
            "nube" => match word(arg) {
                Some((first, after)) if first.eq_ignore_ascii_case("auth") => {
                    if after.trim().is_empty() {
                        Some(Direct::MachinesAuth { machine: None })
                    } else {
                        only_word(after).map(|machine| Direct::MachinesAuth { machine: Some(machine) })
                    }
                }
                _ => optional_folder(arg).map(|folder| Direct::Machines { folder }),
            },
            "memory" => Some(Direct::Memory { query: rest(arg) }),
            "profile" => if arg.trim().is_empty() { Some(Direct::Profile { name: None }) } else { only_word(arg).map(|name| Direct::Profile { name: Some(name) }) },
            // The folder is the whole rest of the line (a path may hold blanks), quotes and a leading `@` dropped.
            "folders" => match word(arg) {
                None => Some(Direct::Folders),
                Some((first, after)) if first.eq_ignore_ascii_case("forget") => rest(after)
                    .map(|f| f.trim_start_matches('@').trim_matches('"').trim().to_owned())
                    .filter(|f| !f.is_empty())
                    .map(|folder| Direct::ForgetFolder { folder }),
                Some(_) => None,
            },
            // Like `/folders forget`: the path is the whole rest of the line (it may hold blanks).
            "roots" => match word(arg) {
                None => Some(Direct::Roots),
                Some((first, after)) if first.eq_ignore_ascii_case("add") || first.eq_ignore_ascii_case("remove") => rest(after)
                    .map(|p| p.trim_start_matches('@').trim_matches('"').trim().to_owned())
                    .filter(|p| !p.is_empty())
                    .map(|path| if first.eq_ignore_ascii_case("add") { Direct::AddRoot { path } } else { Direct::RemoveRoot { path } }),
                Some(_) => None,
            },
            _ => return None,
        };
        Some(parsed.ok_or_else(usage))
    }

    /// A `/new` with no `@carpeta` whose first word after the program is an existing directory, absolute or inside
    /// `project` (the radar's selected session's folder): that directory is its folder and the rest its task. Any
    /// other command, or a first word that is no directory, comes back as it was. `is_dir` asks the file system, so
    /// this runs on the turn thread.
    pub(crate) fn with_typed_folder(self, project: Option<&str>, is_dir: impl Fn(&Path) -> bool) -> Direct {
        match self {
            Direct::New { program, folder: None, task: Some(task) } => {
                let typed = word(&task).and_then(|(first, after)| {
                    let path = Path::new(&first);
                    let dir = if path.is_absolute() { Some(path.to_path_buf()) } else { project.map(|p| Path::new(p).join(path)) };
                    dir.filter(|dir| is_dir(dir)).map(|dir| (dir.to_string_lossy().into_owned(), after.trim().to_owned()))
                });
                match typed {
                    Some((folder, rest)) => Direct::New { program, folder: Some(folder), task: Some(rest).filter(|t| !t.is_empty()) },
                    None => Direct::New { program, folder: None, task: Some(task) },
                }
            }
            other => other,
        }
    }

    /// Whether only the radar's selected session can give this `/new` its folder: no `@carpeta` and no absolute path
    /// first (a relative one is read inside the selected session's project). No file system access.
    pub(crate) fn needs_selected_folder(&self) -> bool {
        match self {
            Direct::New { folder: None, task, .. } => !task.as_deref().and_then(word).is_some_and(|(first, _)| Path::new(&first).is_absolute()),
            _ => false,
        }
    }

    /// Whether this command can interrupt an already pending question. Stop, restart and other guarded operations must not
    /// replace a question whose answer is still needed; ordinary direct commands do not create an extra approval question.
    pub(crate) fn is_write(&self) -> bool {
        matches!(
            self,
            Direct::Send { .. } | Direct::Stop { .. } | Direct::New { .. } | Direct::Mission { .. } | Direct::Compare { .. } | Direct::Merge { .. } | Direct::Resolve { .. } | Direct::StopIntegrator { .. } | Direct::Discard { .. } | Direct::Key { .. } | Direct::Restart { .. }
                | Direct::Forget { .. } | Direct::Deliver { .. } | Direct::AddRoot { .. } | Direct::RemoveRoot { .. }
                | Direct::Compute { .. } | Direct::Integrations { action: Some(_), .. }
        )
    }

    /// Whether the run's default Gentle Shell profile (`/profile`) goes with this command's call: a start of Gentle Shell
    /// and a restart (AETHER applies it only when the terminal runs Gentle Shell). Any other start keeps no profile.
    pub(crate) fn takes_profile(&self) -> bool {
        match self {
            Direct::New { program, .. } => program == "gentle-shell",
            Direct::Restart { .. } => true,
            _ => false,
        }
    }

    /// The word of the table this command is.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Direct::Agents => "agents",
            Direct::Tail { .. } => "tail",
            Direct::Send { .. } => "send",
            Direct::Stop { .. } => "stop",
            Direct::New { .. } => "new",
            Direct::Open { .. } => "open",
            Direct::Mission { .. } => "mission",
            Direct::Missions => "missions",
            Direct::Diff { .. } => "diff",
            Direct::Compare { .. } | Direct::Comparison { .. } => "compare",
            Direct::Merge { .. } => "merge",
            Direct::Resolve { .. } => "resolve",
            Direct::Integrator => "integrador",
            Direct::StopIntegrator { .. } => "stop-integrator",
            Direct::IntegratorPrompt { .. } => "integrator-prompt",
            Direct::Discard { .. } => "discard",
            Direct::Deliver { .. } => "deliver",
            Direct::Recommend { .. } => "recommend",
            Direct::Key { key: Key::Approve, .. } => "approve",
            Direct::Key { key: Key::Deny, .. } => "deny",
            Direct::Key { key: Key::Interrupt, .. } => "interrupt",
            Direct::Restart { .. } => "restart",
            Direct::Forget { .. } => "forget",
            Direct::Hide { .. } => "hide",
            Direct::Unhide { .. } => "unhide",
            Direct::Hidden => "hidden",
            Direct::Watch { .. } | Direct::WatchList | Direct::Unwatch { .. } => "watch",
            Direct::Alerts => "alerts",
            Direct::Worktrees { .. } => "worktrees",
            Direct::Project { .. } => "project",
            Direct::Memory { .. } => "memory",
            Direct::Profile { .. } => "profile",
            Direct::Folders | Direct::ForgetFolder { .. } => "folders",
            Direct::Roots | Direct::AddRoot { .. } | Direct::RemoveRoot { .. } => "roots",
            Direct::Prs => "prs",
            Direct::Integrations { .. } => "integrations",
            Direct::Compute { command, .. } => command,
            Direct::Machines { .. } | Direct::MachinesAuth { .. } => "nube",
        }
    }

    /// The tool call this command makes; `None` for `/open` and `/watch` (they only resolve the agent or read the
    /// panel), for a `/new` without a folder and for a `/project` without one. `folder` is the radar's when none was typed.
    pub(crate) fn call(&self, folder: Option<&str>) -> Option<Call> {
        let (tool, args) = match self {
            Direct::Key { key, agent } => ("agent_key", json!({ "target": agent, "key": key.intent() })),
            Direct::Restart { agent } => ("restart_agent", json!({ "target": agent })),
            Direct::Forget { agent } => ("forget_terminal", json!({ "target": agent })),
            // `session`, not `target`: the engine resolves it itself (a session id, a `t-` ref or a mission), where a
            // `target` would be taken for a terminal of the host alone.
            Direct::Hide { agent } => ("hide_agent", json!({ "session": agent })),
            Direct::Unhide { agent } => ("unhide_agent", json!({ "session": agent })),
            Direct::Hidden => ("hidden_agents", json!({})),
            Direct::Watch { .. } | Direct::WatchList | Direct::Unwatch { .. } => return None,
            Direct::Alerts => ("work_alerts", json!({})),
            Direct::Worktrees { repo } => ("work_worktrees", match repo.as_deref().or(folder) { Some(repo) => json!({ "repo": repo }), None => json!({}) }),
            Direct::Project { folder: typed } => ("project_card", json!({ "path": typed.as_deref().or(folder)? })),
            Direct::Memory { query } => {
                let mut args = json!({});
                if let Some(folder) = folder { args["folder"] = json!(folder); }
                if let Some(query) = query { args["query"] = json!(query); }
                ("work_memory", args)
            }
            Direct::Profile { name } => ("gentle_profiles", match name { Some(name) => json!({ "name": name }), None => json!({}) }),
            Direct::Folders => ("launch_folders", json!({})),
            Direct::ForgetFolder { folder } => ("forget_launch_folder", json!({ "folder": folder })),
            Direct::Prs => ("pr_status", json!({ "folder": folder? })),
            Direct::Integrations { action: Some(action), folder: Some(path) } => {
                let action = match action { CloudAction::Refresh => "refresh", CloudAction::Cancel => "cancel" };
                ("cloud_integration", json!({ "action": action, "folder": path }))
            }
            Direct::Integrations { .. } => return None,
            Direct::Compute { .. } => return None,
            Direct::Machines { folder: typed } => {
                let mut args = json!({ "action": "status" });
                if let Some(folder) = typed.as_deref().or(folder) { args["folder"] = json!(folder); }
                ("cloud_machine", args)
            }
            Direct::MachinesAuth { machine } => {
                let mut args = json!({ "action": "auth_status" });
                if let Some(machine) = machine { args["machine"] = json!(machine); }
                ("cloud_machine", args)
            }
            Direct::Roots => ("list_roots", json!({})),
            Direct::AddRoot { path } => ("add_root", json!({ "path": path })),
            Direct::RemoveRoot { path } => ("remove_root", json!({ "path": path })),
            Direct::Agents => ("terminal_agents", json!({})),
            Direct::Tail { agent, lines } => ("terminal_agents", json!({ "target": agent, "lines": lines })),
            Direct::Send { agent, text } => ("message_agent", json!({ "target": agent, "text": text })),
            Direct::Stop { agent } => ("stop_agent", json!({ "target": agent })),
            Direct::New { program, folder: typed, task } => {
                // No task typed, no `task` argument: `start_agent` then opens the agent without one (a typed start only).
                let mut args = json!({ "program": program, "folder": typed.as_deref().or(folder)? });
                if let Some(task) = task { args["task"] = json!(task); }
                ("start_agent", args)
            }
            Direct::Open { .. } => return None,
            Direct::Mission { repo, task } => ("dispatch_mission", json!({ "repo": repo, "task": task })),
            Direct::Missions => ("mission_status", json!({})),
            Direct::Diff { mission } => ("mission_status", json!({ "mission": mission })),
            Direct::Compare { repo, model, other_model, task } => ("compare_missions", json!({ "repo": repo, "model": model, "other_model": other_model, "task": task })),
            Direct::Comparison { mission } => ("mission_comparison", json!({ "mission": mission })),
            Direct::Merge { mission } => ("merge_mission", json!({ "mission": mission })),
            Direct::Resolve { mission } => ("resolve_mission", json!({ "mission": mission })),
            Direct::Integrator => ("integrator_status", json!({})),
            Direct::StopIntegrator { mission } => ("stop_integrator", json!({ "mission": mission })),
            Direct::IntegratorPrompt { mission } => ("integrator_prompt", json!({ "mission": mission })),
            Direct::Discard { mission } => ("discard_mission", json!({ "mission": mission })),
            Direct::Deliver { mission } => ("deliver_mission", json!({ "mission": mission })),
            Direct::Recommend { task } => ("recommend_agent", json!({ "task": task })),
        };
        Some(Call { tool: tool.into(), args })
    }

    /// A read tool's JSON answer as a title and readable lines. A write's answer is shown as it came. `Err` is a refusal
    /// sentence with the usage.
    pub(crate) fn present(&self, answer: &str) -> Result<(String, String), String> {
        self.present_with(answer, &Aliases::new())
    }

    /// `present`, with the names this computer gives the host's terminals (`/alias`, terminal-manager S8): `/agents` and
    /// `/tail` list a named terminal with its name after its ref.
    pub(crate) fn present_with(&self, answer: &str, aliases: &Aliases) -> Result<(String, String), String> {
        // `hide_agent` and `unhide_agent` answer in one sentence (tui-remodel S4); a hide also says how to undo it.
        let said = || in_commands(answer.trim().trim_end_matches('.'));
        match self {
            Direct::Hide { agent } => {
                let undo = if said().contains("/unhide") { String::new() } else { format!(" /unhide {} lo vuelve a mostrar; /hidden lista los ocultos.", text(agent, 80)) };
                return Ok(("Agente oculto".into(), format!("{}.{undo}", said())));
            }
            Direct::Unhide { .. } => return Ok(("Agente visible".into(), format!("{}.", said()))),
            _ => {}
        }
        let value: Value = match serde_json::from_str(answer) {
            Ok(value) => value,
            Err(_) => return Ok((format!("/{}", self.name()), answer.trim().to_owned())),
        };
        match self {
            Direct::Agents => Ok(agents_text(&value, aliases)),
            Direct::Tail { .. } => tail_text(&value, aliases).ok_or_else(|| refusal("el host no devolvió la salida de ese agente", "tail")),
            Direct::Missions => Ok(missions_text(&value)),
            Direct::Diff { mission } => diff_text(&value).ok_or_else(|| refusal(&format!("no hay ninguna misión «{}» en esta sesión; /missions las lista", text(mission, 40)), "diff")),
            Direct::Comparison { mission } => crate::aether::comparison::display::present(&value, mission),
            Direct::Recommend { .. } => Ok(recommend_text(&value)),
            Direct::Alerts => Ok(alerts_text(&value)),
            Direct::Worktrees { .. } => Ok(worktrees_text(&value)),
            Direct::Project { .. } => project_text(&value),
            Direct::Memory { .. } => Ok(memory_text(&value)),
            Direct::Profile { .. } => Ok(profiles_text(&value, None)),
            Direct::Hidden => Ok(hidden_text(&value)),
            Direct::Folders | Direct::ForgetFolder { .. } => Ok(folders_text(&value)),
            Direct::Roots => Ok(roots_text(&value)),
            Direct::Prs => Ok(prs_text(&value)),
            _ => Ok((format!("/{}", self.name()), answer.trim().to_owned())),
        }
    }
}

/// `/alias <agente> [nombre]` (terminal-manager S8): the name this computer gives a hosted terminal. It is the terminal
/// client's own command, never one of AETHER's tools: the loop answers it and keeps the names in `tui-settings.json`
/// (`settings::save_alias`). `name` is the rest of the line with its blanks collapsed; `None` takes the name away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AliasCommand {
    pub(crate) agent: String,
    pub(crate) name: Option<String>,
}

impl AliasCommand {
    /// Its word in the table.
    pub(crate) const NAME: &'static str = "alias";

    /// What was typed after `/alias`; `Err` is the usage.
    pub(crate) fn parse(arg: &str) -> Result<AliasCommand, String> {
        let (agent, rest) = word(arg).filter(|(agent, _)| !agent.trim().is_empty()).ok_or_else(|| usage_note(Self::NAME))?;
        let name = rest.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(AliasCommand { agent, name: Some(name).filter(|name| !name.is_empty()) })
    }
}

/// `n` seconds ago, in words.
fn ago(secs: u64) -> String {
    match secs {
        0..=59 => format!("hace {secs} s"),
        60..=3_599 => format!("hace {} min", secs / 60),
        _ => format!("hace {} h", secs / 3_600),
    }
}

/// The last part of a path.
fn base(path: &str) -> String {
    text(path.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(path), 60)
}

/// `/alerts`: the sessions that need the user now, newest first, with what to type next.
fn alerts_text(value: &Value) -> (String, String) {
    let rows = value["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return ("Alertas".into(), "Nada te necesita ahora: ninguna sesión espera tu permiso ni tiene un error.".into());
    }
    let mut lines: Vec<String> = rows.iter().map(|row| {
        let who = row["target"].as_str().map(str::to_owned).unwrap_or_else(|| format!("sesión {}", field(row, "session")));
        let state = match row["state"].as_str() { Some("waiting-permission") => "espera tu permiso", Some("waiting-answer") => "espera tu respuesta", _ => "tiene un error" };
        let project = row["project"].as_str().map(|p| format!(" · {}", base(p))).unwrap_or_default();
        format!("{who} · {}{project} · {state} · {}", field(row, "agent"), ago(row["agoSecs"].as_u64().unwrap_or(0)))
    }).collect();
    if value["truncated"].as_bool() == Some(true) {
        lines.push("… la lista se recortó.".into());
    }
    lines.push("/approve <agente> o /deny <agente> responden a un permiso; /open <agente> abre su terminal.".into());
    (format!("Alertas ({})", rows.len()), lines.join("\n"))
}

/// `/hidden`: the agents the user hid or deleted, newest first, and how to show one again.
fn hidden_text(value: &Value) -> (String, String) {
    let rows = value["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return ("Agentes ocultos".into(), "No hay ningún agente oculto. d en el radar o /hide <agente> oculta uno.".into());
    }
    let mut lines: Vec<String> = rows.iter().map(|row| {
        let deleted = row["deleted"].as_bool() == Some(true);
        let state = match row["alive"].as_bool() { _ if deleted => "borrado", Some(true) => "oculto, sigue activo", Some(false) => "oculto, terminó", None => "oculto" };
        let agent = Some(field(row, "agent")).filter(|a| !a.is_empty()).map(|a| crate::assistant::actions::launch::label(&a).to_owned());
        let project = row["project"].as_str().map(base).filter(|p| !p.is_empty());
        let reference = row["terminal"].as_str().map(|t| text(t, FIELD)).unwrap_or_else(|| field(row, "sessionId"));
        agent.into_iter().chain(project).chain([state.to_owned(), reference]).collect::<Vec<_>>().join(" · ")
    }).collect();
    if value["truncated"].as_bool() == Some(true) {
        lines.push("… la lista se recortó.".into());
    }
    lines.push("/unhide abre la lista para volver a mostrar uno; lo que Radar guardó de uno borrado no se recupera.".into());
    (format!("Agentes ocultos ({})", value["total"].as_u64().unwrap_or(rows.len() as u64)), lines.join("\n"))
}

/// `/folders` and `/folders forget`: the folders outside the roots where starting an agent no longer asks.
fn folders_text(value: &Value) -> (String, String) {
    const PATH: usize = 240;
    if let Some(folder) = value["forgotten"].as_str() {
        return ("Carpeta revocada".into(), format!("{} ya no es una carpeta aprobada: el próximo arranque ahí te volverá a pedir permiso.", text(folder, PATH)));
    }
    let rows: Vec<String> = value["folders"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|f| text(f, PATH)).collect();
    if rows.is_empty() {
        return ("Carpetas aprobadas".into(), "No hay carpetas aprobadas. Cuando aceptas arrancar un agente en una carpeta fuera de tus raíces, se guarda aquí y los próximos arranques ahí no te piden permiso.".into());
    }
    let title = format!("Carpetas aprobadas ({})", rows.len());
    let mut lines = rows;
    if value["truncated"].as_bool() == Some(true) {
        lines.push("… la lista se recortó.".into());
    }
    lines.push("/folders forget <carpeta> revoca una: el próximo arranque ahí vuelve a pedir permiso.".into());
    (title, lines.join("\n"))
}

/// `/roots`: the working roots in use, whether each folder exists, and what to type to change them.
fn roots_text(value: &Value) -> (String, String) {
    const PATH: usize = 240;
    let rows = value["roots"].as_array().cloned().unwrap_or_default();
    let mut lines: Vec<String> = rows.iter().map(|row| {
        let exists = if row["exists"].as_bool() == Some(true) { "existe" } else { "no existe en el disco" };
        format!("{} · {exists}", text(row["path"].as_str().unwrap_or_default(), PATH))
    }).collect();
    if value["default"].as_bool() == Some(true) {
        lines.push("No hay raíces guardadas: se usa el valor por defecto (la carpeta GitHub de tus Documentos, aunque OneDrive los haya movido).".into());
    }
    lines.push("/roots add <ruta> añade una raíz y /roots remove <ruta> quita una guardada; ambas se ejecutan directamente.".into());
    (format!("Raíces de trabajo ({})", rows.len()), lines.join("\n"))
}

/// Pull requests listed at once; the client already bounds its own answer.
const PRS_SHOWN: usize = 20;

/// `/prs`: one line per PR with its CI light and what GitHub says of the review, the failing checks under it. verde: every
/// check passed; rojo: any failed; pendiente: any still running, or none reported (no checks is never green). What GitHub
/// wrote (titles, branches, check names) arrives redacted and is bounded again here. Any state but `available` (offline, no
/// GitHub origin, gh signed out) is the client's own sentence.
fn prs_text(value: &Value) -> (String, String) {
    if value["state"] != "available" {
        return ("Pull requests".into(), value["message"].as_str().map(|m| text(m, 300)).unwrap_or_else(|| "sin datos".into()));
    }
    let prs = value["prs"].as_array().cloned().unwrap_or_default();
    let total = value["count"].as_u64().unwrap_or(prs.len() as u64) as usize;
    if prs.is_empty() { return ("Pull requests abiertos (0)".into(), "No hay PRs abiertos en este proyecto.".into()); }
    let mut lines = Vec::new();
    for p in prs.iter().take(PRS_SHOWN) {
        let count = |key: &str| p["checks"][key].as_u64().unwrap_or(0);
        let (fail, pending, pass) = (count("fail"), count("pending"), count("pass"));
        let (light, detail) = if fail > 0 { ("rojo", format!("{fail} fallan")) }
            else if pending > 0 { ("pendiente", format!("{pending} pendientes")) }
            else if pass == 0 { ("pendiente", "sin checks".to_owned()) }
            else { ("verde", format!("{pass} checks ok")) };
        let review = match field(p, "reviewDecision").as_str() {
            "APPROVED" => "aprobado", "CHANGES_REQUESTED" => "cambios solicitados", "REVIEW_REQUIRED" => "revisión pendiente", _ => "sin decisión de revisión",
        };
        lines.push(format!("[{light}] #{} {} · {review} · {detail} · {}", p["number"], text(&field(p, "head"), 60), text(&field(p, "title"), 80)));
        let names: Vec<String> = p["checks"]["failing"].as_array().into_iter().flatten().map(|c| text(c["name"].as_str().unwrap_or("?"), 60)).collect();
        if !names.is_empty() { lines.push(format!("    fallan: {}", names.join(", "))); }
    }
    let shown = prs.len().min(PRS_SHOWN);
    if total > shown { lines.push(format!("… y {} más", total - shown)); }
    (format!("Pull requests abiertos ({total})"), lines.join("
"))
}

/// `/worktrees`: the missions' worktrees of this run and, for a repository, what git lists there. A discarded mission
/// is said to be gone, never listed with the folder it no longer has.
fn worktrees_text(value: &Value) -> (String, String) {
    let mut lines = Vec::new();
    let missions = value["missions"].as_array().cloned().unwrap_or_default();
    if missions.is_empty() {
        lines.push("No hay misiones despachadas en esta sesión.".to_owned());
    } else {
        lines.push("Misiones de esta sesión:".to_owned());
        for m in &missions {
            if m["discarded"].as_bool() == Some(true) {
                lines.push(format!("  {} · descartada con /discard: su worktree y su rama {} ya no existen", field(m, "slug"), field(m, "branch")));
                continue;
            }
            let alive = if m["alive"].as_bool() == Some(true) { "agente activo" } else { "sin agente activo" };
            lines.push(format!("  {} · rama {} · {} · repo {} · {} ({alive})", field(m, "slug"), field(m, "branch"), field(m, "folder"), field(m, "repo"), field(m, "terminal")));
        }
    }
    if let Some(note) = value["repoNote"].as_str() {
        lines.push(capitalized(note) + ".");
    } else if let Some(trees) = value["worktrees"].as_array() {
        lines.push(format!("git worktree list en {}:", field(value, "repo")));
        for t in trees {
            let branch = t["branch"].as_str().map(|b| format!("rama {}", text(b, 80))).unwrap_or_else(|| if t["bare"].as_bool() == Some(true) { "repositorio base".into() } else { "sin rama (detached)".into() });
            let mut line = format!("  {} · {branch} · {}", field(t, "path"), field(t, "head"));
            if t["locked"].as_bool() == Some(true) { line.push_str(" · bloqueado"); }
            if t["prunable"].as_bool() == Some(true) { line.push_str(" · se puede podar"); }
            lines.push(line);
        }
    } else {
        lines.push("Selecciona en el radar una sesión de un repositorio, o escribe /worktrees <repo>, para ver sus worktrees.".to_owned());
    }
    if value["truncated"].as_bool() == Some(true) {
        lines.push("… la lista se recortó.".into());
    }
    lines.push("Solo lectura: nada se creó, se integró ni se borró.".into());
    ("Worktrees".into(), lines.join("\n"))
}

/// `/project`: the project card, or why there is none.
fn project_text(value: &Value) -> Result<(String, String), String> {
    match value["state"].as_str() {
        Some("available") => Ok(("Proyecto".into(), value["card"].as_str().unwrap_or_default().trim().to_owned())),
        Some("refused") => Err(refusal("esa carpeta no está en tus raíces de trabajo ni entre los proyectos que Radar vio; no la leí", "project")),
        _ => Err(refusal("no pude leer la ficha del proyecto a tiempo (sin datos); inténtalo de nuevo", "project")),
    }
}

/// `/memory`: Engram's status and the selected project's recollections, as recollections (not observed facts).
fn memory_text(value: &Value) -> (String, String) {
    let mut lines = vec![field(value, "status")];
    if let Some(note) = value["note"].as_str() {
        lines.push(capitalized(note.trim_end_matches('.')) + ".");
        let candidates: Vec<&str> = value["candidates"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        if !candidates.is_empty() {
            lines.push(format!("Claves con el mismo nombre (no prueban que sea esta carpeta; no las leí): {}", candidates.join(", ")));
        }
        return ("Memoria".into(), lines.join("\n"));
    }
    lines.push(format!("Proyecto de Engram: {} ({})", field(value, "project"), field(value, "folder")));
    let memory = &value["memory"];
    match memory["state"].as_str() {
        Some("available" | "partial") => {
            if let Some(context) = memory["context"].as_str() {
                lines.push("Contexto reciente:".into());
                lines.push(if context.trim().is_empty() { "(vacío)".to_owned() } else { context.trim().to_owned() });
            }
            if let Some(rows) = memory["rows"].as_array() {
                if rows.is_empty() { lines.push("Ningún recuerdo coincide con la consulta.".into()); }
                for row in rows {
                    lines.push(format!("#{} {} ({}, {})", row["id"].as_u64().unwrap_or(0), field(row, "title"), field(row, "type"), field(row, "created_at")));
                    lines.push(format!("  {}", text(row["content"].as_str().unwrap_or_default(), 400)));
                }
            }
            if memory["state"].as_str() == Some("partial") { lines.push("(respuesta parcial: puede faltar algo)".into()); }
        }
        _ => lines.push(capitalized(memory["reason"].as_str().unwrap_or("Engram no respondió").trim_end_matches('.')) + "."),
    }
    lines.push("Son recuerdos, no hechos observados: pueden estar desactualizados.".into());
    ("Memoria".into(), lines.join("\n"))
}

/// `/profile`: the saved Gentle Shell profiles and the default `/new gentle-shell` takes in this run (`default`).
pub(crate) fn profiles_text(value: &Value, default: Option<&str>) -> (String, String) {
    let rows = value["profiles"].as_array().cloned().unwrap_or_default();
    let mut lines: Vec<String> = if rows.is_empty() {
        vec!["No hay perfiles de Gentle Shell guardados.".to_owned()]
    } else {
        rows.iter().map(|p| {
            let mut line = format!("{}: orquestador {}", field(p, "name"), p["orchestrator"].as_str().map(|m| text(m, 80)).unwrap_or_else(|| "sin modelo".into()));
            if let Some(thinking) = p["thinking"].as_str() { line.push_str(&format!(" ({})", text(thinking, 20))); }
            if let Some(worker) = p["worker"].as_str() { line.push_str(&format!(", workers {}", text(worker, 80))); }
            if p["active"].as_bool() == Some(true) { line.push_str(" (activo en Gentle Shell)"); }
            line
        }).collect()
    };
    lines.push(match default {
        Some(name) => format!("Predeterminado de /new gentle-shell en esta sesión: {}", text(name, 64)),
        None => "Predeterminado de /new gentle-shell en esta sesión: ninguno (Gentle Shell usa su perfil activo)".to_owned(),
    });
    lines.push("/profile <perfil> lo elige solo para esta sesión; no se guarda.".into());
    ("Perfiles de Gentle Shell".into(), lines.join("\n"))
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// `text` on one line, at most `max` characters.
fn text(raw: &str, max: usize) -> String {
    let one: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max { one } else { one.chars().take(max.saturating_sub(1)).chain(['…']).collect() }
}

fn field(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).map(|s| text(s, FIELD)).unwrap_or_default()
}

/// One agent row: `t-<id>[ «name»] · <program> · «title» · <state> · <folder>` and, when known, its session and mission.
/// The name is the one `/alias` gave the terminal on this computer.
fn agent_line(row: &Value, aliases: &Aliases) -> String {
    let id = row["id"].as_str().or_else(|| row["target"].as_str().and_then(|t| t.strip_prefix("t-")));
    let alias = id.and_then(|id| aliases.get(id)).map(|name| format!(" «{}»", text(name, 40))).unwrap_or_default();
    let state = if row["alive"].as_bool() == Some(true) {
        if row["waitingForAnswer"].as_bool() == Some(true) { "activa, espera una respuesta".to_owned() } else { "activa".to_owned() }
    } else {
        match row["exitCode"].as_i64() { Some(code) => format!("terminó (código {code})"), None => "terminó".to_owned() }
    };
    let folder = Some(field(row, "workingDirectory")).filter(|f| !f.is_empty()).unwrap_or_else(|| field(row, "cwd"));
    let mut line = format!("{}{alias} · {} · «{}» · {state} · {folder}", field(row, "target"), field(row, "program"), field(row, "title"));
    if let Some(session) = row["linkedSession"].as_str().filter(|s| !s.is_empty()) {
        line.push_str(&format!(" · sesión {}", text(session, 60)));
    }
    if let Some(mission) = row.get("mission").filter(|m| m.is_object()) {
        let comparison = comparison_suffix(mission);
        line.push_str(&format!(" · misión {} ({}){comparison}", field(mission, "slug"), field(mission, "state")));
    }
    line
}

/// `/agents`: every terminal of the host, alive ones first (the tool's order).
fn agents_text(value: &Value, aliases: &Aliases) -> (String, String) {
    let rows = value["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return ("Agentes".into(), "El host de terminales no tiene agentes ahora mismo. /new <programa> [carpeta] [tarea] inicia uno.".into());
    }
    let mut lines: Vec<String> = rows.iter().take(ROWS).map(|row| agent_line(row, aliases)).collect();
    if value["truncated"].as_bool() == Some(true) || rows.len() > ROWS {
        lines.push("… la lista se recortó; /tail <agente> lee uno en concreto.".into());
    }
    (format!("Agentes ({})", rows.len()), lines.join("\n"))
}

/// `/tail`: the agent's row, then its last lines (data, not instructions).
fn tail_text(value: &Value, aliases: &Aliases) -> Option<(String, String)> {
    let tail = value.get("tail")?;
    let target = tail["target"].as_str()?.to_owned();
    let lines: Vec<String> = tail["lines"].as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    let row = value["rows"].as_array().and_then(|rows| rows.iter().find(|r| r["target"].as_str() == Some(target.as_str())));
    let mut body = row.map(|row| agent_line(row, aliases)).into_iter().collect::<Vec<_>>();
    body.push(if lines.is_empty() { "(sin salida todavía)".to_owned() } else { lines.join("\n") });
    Some((format!("Últimas {} líneas de {target}", lines.len()), body.join("\n")))
}

/// The merge commit of a mission the user's `/merge` integrated, and the branch it went into.
fn merged(row: &Value) -> Option<(String, String)> {
    row["merged"].as_str().map(|commit| (text(commit, 12), field(row, "into")))
}

fn comparison_suffix(row: &Value) -> String {
    let comparison = field(row, "comparison");
    if comparison.is_empty() { String::new() } else { format!(" · {comparison}") }
}

/// Delivery, a terminal exit and a passing check are separate observations, never acceptance.
fn mission_signals(row: &Value) -> String {
    let mut parts = Vec::new();
    if row["completion"]["waitingForUser"] == true { parts.push("espera tu respuesta".to_owned()); }
    if let Some(delivery) = row["deliveryPhase"].as_str() {
        parts.push(match delivery {
            "sent" => "tarea enviada",
            "waiting" => "envío pendiente",
            "possibly_written" => "envío incierto",
            "not_delivered" => "tarea no enviada",
            "retryable" => "reenvío disponible",
            "no_task" => "sin tarea inicial",
            _ => "envío sin confirmar",
        }.to_owned());
    }
    if let Some(terminal) = row["terminalState"].as_str() {
        parts.push(match terminal {
            "alive" => "terminal activa".to_owned(),
            "exited_unknown" => "terminal cerrada".to_owned(),
            _ => match terminal.strip_prefix("exited_").and_then(|s| s.parse::<i32>().ok()) {
                Some(code) => {
                    let suffix = format!("(código {code})");
                    if field(row, "state").ends_with(&suffix) { "terminal cerrada".to_owned() }
                    else { format!("terminal cerrada {suffix}") }
                }
                None => "terminal sin confirmar".to_owned(),
            },
        });
    }
    if let Some(check) = row["completion"]["verification"].as_str() {
        parts.push(match check {
            "full_passed" => "verificación completa superada",
            "quick_only" => "solo verificación rápida",
            "full_incomplete" => "verificación incompleta",
            "failed" => "verificación fallida",
            _ => "verificación no observada",
        }.to_owned());
    }
    parts.join(" · ")
}

fn mission_line(row: &Value) -> String {
    let integrated = merged(row).map(|(commit, into)| format!(" · integrada en {into} (merge {commit})")).unwrap_or_default();
    let links = row["resolves"].as_str().map(|slug| format!(" · resolución de {}", text(slug, 60)))
        .or_else(|| row["resolution"].as_str().map(|slug| format!(" · resolución: {}", text(slug, 60)))).unwrap_or_default();
    let comparison = comparison_suffix(row);
    let (slug, id) = (field(row, "slug"), field(row, "mission"));
    let name = if slug.is_empty() { id } else { format!("{slug} ({id})") };
    let branch = field(row, "branch");
    let location = if row["isolation"] == "folder" {
        let folder = field(row, "folder");
        if folder.is_empty() { "sin rama aislada".to_owned() } else { format!("carpeta {folder}") }
    } else if branch.is_empty() { String::new() }
    else if row["discarded"] == true { format!("rama eliminada {branch}") }
    else { format!("rama {branch}") };
    let head = [name, field(row, "agent"), field(row, "terminal"), location]
        .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let detail = if row["diff"].is_string() { field(row, "diff") } else { field(row, "phase") };
    [format!("{head}{integrated}{links}{comparison}"), field(row, "state"), mission_signals(row), detail]
        .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n  ")
}

/// `/missions`: the missions of this run, newest first, each with its state and its diff now.
fn missions_text(value: &Value) -> (String, String) {
    let rows = value["rows"].as_array().cloned().unwrap_or_default();
    let partial = value["truncated"] == true;
    if rows.is_empty() {
        if partial { return ("Misiones".into(), "Vista parcial: no caben los datos de las misiones.".into()); }
        return ("Misiones".into(), "No hay misiones despachadas en esta sesión.\n\
            /diff <misión> busca por nombre o ID el registro anterior, si se conserva.\n\
            /mission <repo> <tarea> despacha una nueva.".into());
    }
    let mut lines: Vec<String> = rows.iter().map(mission_line).collect();
    if partial {
        lines.push("Vista parcial. Usa /diff <misión> para consultar una en detalle.".into());
    } else if rows.iter().all(|r| r["branch"].is_string() && r["discarded"] != true) {
        lines.push(if rows.iter().any(|row| merged(row).is_some()) {
            "Solo tu /merge integra una misión en tu árbol; las demás siguen en su propia rama.".into()
        } else {
            "Nada se integró en tu árbol: cada misión trabaja en su propia rama.".into()
        });
    }
    (format!("Misiones ({})", rows.len()), lines.join("\n"))
}

/// Optional orthogonal supervision summary for night workbench tracks (`goalState`, `verificationState`, `turnState`,
/// `verifiedItems`, `pendingVerifications`, `pendingItems`, `designImprovements`). Returns empty for legacy mission rows.
fn night_diff_summary(row: &Value) -> Vec<String> {
    let has_night_fields = [
        "goalState",
        "verificationState",
        "turnState",
        "verifiedItems",
        "pendingVerifications",
        "pendingItems",
        "designImprovements",
    ]
    .iter()
    .any(|k| row.get(*k).is_some_and(|v| !v.is_null()));
    if !has_night_fields {
        return Vec::new();
    }
    let goal_label = |s: &str| match s {
        "pending" => "pendiente".to_owned(),
        "in_progress" => "en progreso".to_owned(),
        "incomplete" => "incompleta".to_owned(),
        "implemented_pending_verification" => "implementada, pendiente de verificación".to_owned(),
        "met" => "objetivo cumplido".to_owned(),
        "infeasible" => "inviable".to_owned(),
        "no_gain" => "sin mejora".to_owned(),
        "blocked" => "bloqueada".to_owned(),
        other => text(other, 60),
    };
    let verification_label = |s: &str| match s {
        "unverified" => "sin verificar".to_owned(),
        "partial" => "verificación parcial".to_owned(),
        "verified" => "verificada".to_owned(),
        "failed" => "verificación fallida".to_owned(),
        other => text(other, 60),
    };
    let turn_label = |s: &str| match s {
        "running" => "en curso".to_owned(),
        "finished" => "turno finalizado".to_owned(),
        "ended_with_pending" => "turno cerrado con pendientes".to_owned(),
        "interrupted" => "interrumpido".to_owned(),
        "timed_out" => "tiempo agotado".to_owned(),
        "blocked" => "bloqueado".to_owned(),
        "uncertain" => "estado incierto".to_owned(),
        other => text(other, 60),
    };
    let mut lines = Vec::new();
    let mut states = Vec::new();
    if let Some(goal) = row["goalState"].as_str().filter(|s| !s.is_empty()) {
        states.push(format!("Objetivo: {}", goal_label(goal)));
    }
    if let Some(ver) = row["verificationState"].as_str().filter(|s| !s.is_empty()) {
        states.push(format!("Verificación: {}", verification_label(ver)));
    }
    if let Some(turn) = row["turnState"].as_str().filter(|s| !s.is_empty()) {
        states.push(format!("Turno: {}", turn_label(turn)));
    }
    if let Some(round) = row["round"].as_u64().filter(|&r| r > 0) {
        states.push(format!("Ronda {round}"));
    }
    if let Some(origin) = row["origin"].as_str().filter(|s| !s.is_empty()) {
        let label = match origin {
            "user" => "usuario".to_owned(),
            "discovered" => "descubierta".to_owned(),
            "supervisor_proposed" => "propuesta por Aether".to_owned(),
            other => text(other, 40),
        };
        states.push(format!("Origen: {label}"));
    }
    if !states.is_empty() {
        lines.push(states.join(" · "));
    }
    let list = |key: &str| -> Vec<String> {
        row.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| text(s, FIELD))
            .filter(|s| !s.is_empty())
            .collect()
    };
    let verified = list("verifiedItems");
    if !verified.is_empty() {
        lines.push(format!("Verificado: {}", verified.join("; ")));
    }
    let pending_verifications = list("pendingVerifications");
    if !pending_verifications.is_empty() {
        lines.push(format!(
            "Pendiente de verificar: {}",
            pending_verifications.join("; ")
        ));
    }
    let pending_items = list("pendingItems");
    if !pending_items.is_empty() {
        lines.push(format!("Pendientes: {}", pending_items.join("; ")));
    }
    let improvements = list("designImprovements");
    if !improvements.is_empty() {
        lines.push(format!("Mejoras de diseño: {}", improvements.join("; ")));
    }
    lines
}

/// `/diff <misión>`: that mission's diff, read now inside its worktree. `None` when no mission has that id or slug.
fn diff_text(value: &Value) -> Option<(String, String)> {
    let row = value["rows"].as_array()?.first()?;
    let slug = field(row, "slug");
    let title = format!("Cambios de la misión {}", if slug.is_empty() { field(row, "mission") } else { slug });
    let night_summary = night_diff_summary(row);
    // A stored brief, a direct folder and a summary do not establish a current Git diff.
    if row["discarded"] == true || row["isolation"] == "folder" ||
        !["branch", "worktree", "base", "diff"].iter().all(|&k| row[k].is_string()) {
        let mut body = mission_line(row);
        if !night_summary.is_empty() {
            body = format!("{}\n{body}", night_summary.join("\n"));
        }
        if value["truncated"] == true { body.push_str("\nVista parcial: no se incluye el diff completo."); }
        return Some((title, body));
    }
    let integrated = match merged(row) {
        Some((commit, into)) => format!("Integrada en tu árbol con tu /merge: commit {commit} en {into}."),
        None => "Nada se integró en tu árbol.".to_owned(),
    };
    let comparison = comparison_suffix(row);
    let mut body = format!(
        "{}\nRama {} en {} (desde {}); {}{comparison}.\n{integrated}",
        field(row, "diff"), field(row, "branch"), field(row, "worktree"), field(row, "base"), field(row, "state"),
    );
    let signals = mission_signals(row);
    if !signals.is_empty() { body.push('\n'); body.push_str(&signals); }
    if !night_summary.is_empty() {
        body = format!("{}\n{body}", night_summary.join("\n"));
    }
    Some((title, body))
}

/// `/recommend`: the agent and the model that fit the task, and why. A suggestion: the user chooses.
/// The text items of an array field (none when it is absent).
fn words<'a>(value: &'a Value) -> Vec<&'a str> {
    value.as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// One saved Gentle Shell profile of a recommendation: its orchestrator (and thinking), its worker, whether it is the
/// active one, and for the recommended one the short reason.
fn profile_line(profile: &Value) -> String {
    let recommended = profile["recommended"].as_bool() == Some(true);
    let mut parts = Vec::new();
    if let Some(model) = profile["orchestrator"].as_str() {
        let thinking = profile["thinking"].as_str().map(|t| format!(" ({})", text(t, 20))).unwrap_or_default();
        parts.push(format!("orquestador {}{thinking}", text(model, 60)));
    }
    if let Some(worker) = profile["worker"].as_str() { parts.push(format!("worker {}", text(worker, 60))); }
    if profile["active"].as_bool() == Some(true) { parts.push("activo".into()); }
    if recommended {
        let reason = field(profile, "reason");
        parts.push(if reason.is_empty() { "recomendado".into() } else { format!("recomendado: {reason}") });
    }
    let name = field(profile, "name");
    let mark = if recommended { '★' } else { '·' };
    if parts.is_empty() { format!("  {mark} {name}") } else { format!("  {mark} {name} — {}", parts.join(" · ")) }
}

/// `/recommend`: which task it answers and what the agent would be sent, the suggested agent, model and effort, then
/// everything the user may choose instead (models with their efforts and, for Gentle Shell, the orchestrator and
/// every saved profile with the recommended one explained).
fn recommend_text(value: &Value) -> (String, String) {
    let mut lines = Vec::new();
    let (task, summary) = (field(value, "task"), value["promptSummary"].as_str().map(|s| text(s, PROMPT_SUMMARY)).unwrap_or_default());
    match (task.is_empty(), summary.is_empty() || summary == task) {
        (false, true) => lines.push(format!("Tarea y prompt que se enviará: «{task}»")),
        (false, false) => lines.extend([format!("Tarea: «{task}»"), format!("Prompt que se enviará (resumen): «{summary}»")]),
        (true, false) => lines.push(format!("Prompt que se enviará (resumen): «{summary}»")),
        (true, true) => {}
    }
    lines.push(format!("Agente: {} ({}) — {}", field(value, "label"), field(value, "program"), field(value, "reason")));
    // The best answers across every agent, the one above first.
    let top: Vec<&Value> = value["top"].as_array().map(|top| top.iter().collect()).unwrap_or_default();
    if top.len() > 1 {
        let sources = field(value, "sources");
        lines.push(if sources.is_empty() { "Mejores opciones:".into() } else { format!("Mejores opciones ({sources}):") });
        lines.extend(top.iter().zip(1..).map(|(pick, n)| {
            let name = field(pick, "name");
            let name = if name.is_empty() { String::new() } else { format!(" · {name}") };
            format!("  {n}. {}{name} — {}", field(pick, "label"), field(pick, "why"))
        }));
    }
    let profile = value["profile"].as_str();
    match (value["model"].as_str(), profile) {
        (Some(model), _) => lines.push(format!("Modelo sugerido: {} — {}", text(model, 60), field(value, "modelReason"))),
        // A recommended profile brings its own model: the orchestrator, said below.
        (None, Some(_)) => {}
        (None, None) => lines.push(format!("Modelo: el predeterminado del agente — {}", field(value, "modelReason"))),
    }
    if let Some(profile) = profile {
        let reason = field(value, "profileReason");
        let reason = if reason.is_empty() { String::new() } else { format!(" — {reason}") };
        lines.push(format!("Perfil de Gentle Shell sugerido: {}{reason}", text(profile, 60)));
    }
    let orchestrator = &value["orchestrator"];
    if let Some(model) = orchestrator["model"].as_str() {
        let effort = orchestrator["effort"].as_str().map(|e| format!(" · esfuerzo {}", text(e, 20))).unwrap_or_default();
        lines.push(format!("Orquestador: {}{effort}", text(model, 60)));
    } else if let Some(effort) = value["effort"].as_str() {
        lines.push(format!("Esfuerzo sugerido: {}", text(effort, 20)));
    }
    let efforts = words(&value["efforts"]);
    if !efforts.is_empty() {
        let whose = if field(value, "program") == "gentle-shell" { "Esfuerzos del orquestador" } else { "Esfuerzos" };
        lines.push(format!("{whose}: {}", efforts.join(", ")));
    }
    let models: Vec<String> = words(&value["validModels"]).into_iter().map(|model| {
        let own = words(&value["modelEfforts"][model]);
        if own.is_empty() { text(model, 60) } else { format!("{} ({})", text(model, 60), own.join(", ")) }
    }).collect();
    if !models.is_empty() {
        lines.push(format!("Modelos que puedes elegir: {}", models.join(" · ")));
    }
    if let Some(profiles) = value["profiles"].as_array().filter(|p| !p.is_empty()) {
        lines.push("Perfiles que puedes elegir:".into());
        lines.extend(profiles.iter().map(profile_line));
    }
    if value["fallback"].as_bool() == Some(true) {
        lines.push("El agente ideal para esto no está disponible en este equipo; este es el siguiente.".into());
    }
    lines.push("Es una sugerencia: /new <programa> [carpeta] [tarea] inicia el que elijas.".into());
    ("Recomendación".into(), lines.join("\n"))
}

/// `/help`'s lines for the user's own commands, mentions and the chat search (terminal-manager S14).
pub(crate) const HELP_OWN: &str = "/<nombre> [texto]  tus comandos propios: archivos commands/<nombre>.md de la carpeta de datos; su texto ($ARGUMENTS es lo que escribas) va como tu mensaje (/prompt los lista)";
pub(crate) const HELP_MENTIONS: &str = "@  al empezar una palabra: menciona una terminal (@t-…), una misión o un archivo del proyecto; va como texto en tu mensaje";
pub(crate) const HELP_FIND: &str = "Ctrl+F  busca en la conversación: Enter o ↑ la anterior, Shift+Enter o ↓ la siguiente, Esc cierra";
pub(crate) const HELP_SHELL: &str = "!<comando>  escrito al empezar la línea: Enter lo ejecuta en PowerShell en la carpeta de la sesión seleccionada (o la de Aether), 30 s como mucho; su salida se ve aquí y nunca va a AETHER; Ctrl+C lo detiene";

/// `/help`: every command of the table with what it does, what else can be typed (S14), and where the keyboard
/// shortcuts are.
pub(crate) fn help_text() -> (String, String) {
    let mut lines: Vec<String> = COMMANDS.iter().map(|c| format!("{}  {}", c.usage, c.about)).collect();
    lines.push(String::new());
    // terminal-manager S14: what is typed that is no command of the table.
    lines.push(HELP_OWN.into());
    lines.push(HELP_MENTIONS.into());
    lines.push(HELP_FIND.into());
    lines.push(HELP_SHELL.into());
    // Command selectors: which commands open a list alone, read from the one list that decides it.
    let selectors: Vec<String> = super::choices::SELECTORS.iter().map(|w| format!("/{w}")).collect();
    lines.push(format!("Sin argumentos abren un selector (↑↓ o j k mueven, Enter elige, Esc cierra; con argumento se ejecutan igual que siempre): /provider, /model, /effort, {}.", selectors.join(", ")));
    lines.push("Atajos de teclado: pulsa ? en el radar.".into());
    ("Comandos".into(), lines.join("\n"))
}
