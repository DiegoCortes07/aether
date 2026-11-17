//! The agent commands of the input bar (aether-tui-terminal-manager S11): what the user typed, as one of AETHER's
//! tool calls, and the tool's answer as lines a person reads. Parsing and wording only: the call runs through
//! `aether::Aether::run_direct` (same gates, confirmation and audit as the model's calls), on the chat panel's turn thread.
//!
//! Every refusal is one sentence that ends with the command's usage, taken from `COMMANDS` like everything else.
use super::{find, COMMANDS};
use crate::aether::protocol::Call;
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

/// Lines `/tail` shows when no count is given, and the most it shows.
pub(crate) const TAIL_DEFAULT: usize = 20;
pub(crate) const TAIL_MAX: usize = 60;
/// Agents listed by `/agents` (the tool's own cap is lower; this only bounds the text).
const ROWS: usize = 24;
/// Characters of one shown field (a title, a folder).
const FIELD: usize = 120;

/// One agent command, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Direct {
    Agents,
    Tail { agent: String, lines: usize },
    Send { agent: String, text: String },
    Stop { agent: String },
    /// `folder` is `None` when not typed: the radar's selected session gives it.
    New { program: String, folder: Option<String>, task: String },
    Open { agent: String },
    Mission { repo: String, task: String },
    Missions,
    Diff { mission: String },
    Recommend { task: String },
}

/// `Uso: <usage> — <about>.` for the command `name` of the table.
pub(crate) fn usage_note(name: &str) -> String {
    match find(name) {
        Some(c) => format!("Uso: {} — {}.", c.usage, c.about),
        None => super::unknown_note(),
    }
}

/// A refusal (from a tool or from the resolution of an agent) as one sentence with the usage of `name`. The model-facing
/// tool names some refusals mention are given as the commands that do the same here.
pub(crate) fn refusal(why: &str, name: &str) -> String {
    let why = why.trim().trim_end_matches(['.', ';', ' ']);
    let why = why.replace("terminal_agents", "/agents").replace("stop_agent", "/stop").replace("mission_status", "/missions");
    let mut chars = why.chars();
    let why: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    let usage = find(name).map(|c| c.usage).unwrap_or_default();
    format!("{why}. Uso: {usage}")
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
            "recommend" => rest(arg).map(|task| Direct::Recommend { task }),
            "new" => word(arg).and_then(|(program, after)| match word(after) {
                Some((at, task)) if at.starts_with('@') => {
                    let folder = Some(at[1..].trim().to_owned()).filter(|f| !f.is_empty());
                    folder.and_then(|folder| rest(task).map(|task| Direct::New { program: program.clone(), folder: Some(folder), task }))
                }
                _ => rest(after).map(|task| Direct::New { program, folder: None, task }),
            }),
            "mission" => word(arg).and_then(|(repo, after)| {
                let repo = repo.strip_prefix('@').unwrap_or(&repo).to_owned();
                rest(after).filter(|_| !repo.is_empty()).map(|task| Direct::Mission { repo, task })
            }),
            _ => return None,
        };
        Some(parsed.ok_or_else(usage))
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
            Direct::Recommend { .. } => "recommend",
        }
    }

    /// The tool call this command makes; `None` for `/open` (it only resolves the agent) and for a `/new` without a
    /// folder. `folder` is the radar's when none was typed.
    pub(crate) fn call(&self, folder: Option<&str>) -> Option<Call> {
        let (tool, args) = match self {
            Direct::Agents => ("terminal_agents", json!({})),
            Direct::Tail { agent, lines } => ("terminal_agents", json!({ "target": agent, "lines": lines })),
            Direct::Send { agent, text } => ("message_agent", json!({ "target": agent, "text": text })),
            Direct::Stop { agent } => ("stop_agent", json!({ "target": agent })),
            Direct::New { program, folder: typed, task } => ("start_agent", json!({ "program": program, "folder": typed.as_deref().or(folder)?, "task": task })),
            Direct::Open { .. } => return None,
            Direct::Mission { repo, task } => ("dispatch_mission", json!({ "repo": repo, "task": task })),
            Direct::Missions => ("mission_status", json!({})),
            Direct::Diff { mission } => ("mission_status", json!({ "mission": mission })),
            Direct::Recommend { task } => ("recommend_agent", json!({ "task": task })),
        };
        Some(Call { tool: tool.into(), args })
    }

    /// A read tool's JSON answer as a title and readable lines. A write's answer (rare: a write always asks first) is
    /// shown as it came. `Err` is a refusal sentence with the usage.
    pub(crate) fn present(&self, answer: &str) -> Result<(String, String), String> {
        let value: Value = match serde_json::from_str(answer) {
            Ok(value) => value,
            Err(_) => return Ok((format!("/{}", self.name()), answer.trim().to_owned())),
        };
        match self {
            Direct::Agents => Ok(agents_text(&value)),
            Direct::Tail { .. } => tail_text(&value).ok_or_else(|| refusal("el host no devolvió la salida de ese agente", "tail")),
            Direct::Missions => Ok(missions_text(&value)),
            Direct::Diff { mission } => diff_text(&value).ok_or_else(|| refusal(&format!("no hay ninguna misión «{}» en esta sesión; /missions las lista", text(mission, 40)), "diff")),
            Direct::Recommend { .. } => Ok(recommend_text(&value)),
            _ => Ok((format!("/{}", self.name()), answer.trim().to_owned())),
        }
    }
}

/// `text` on one line, at most `max` characters.
fn text(raw: &str, max: usize) -> String {
    let one: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max { one } else { one.chars().take(max.saturating_sub(1)).chain(['…']).collect() }
}

fn field(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).map(|s| text(s, FIELD)).unwrap_or_default()
}

/// One agent row: `t-<id> · <program> · «title» · <state> · <folder>` and, when known, its session and mission.
fn agent_line(row: &Value) -> String {
    let state = if row["alive"].as_bool() == Some(true) {
        if row["waitingForAnswer"].as_bool() == Some(true) { "activa, espera una respuesta".to_owned() } else { "activa".to_owned() }
    } else {
        match row["exitCode"].as_i64() { Some(code) => format!("terminó (código {code})"), None => "terminó".to_owned() }
    };
    let folder = Some(field(row, "workingDirectory")).filter(|f| !f.is_empty()).unwrap_or_else(|| field(row, "cwd"));
    let mut line = format!("{} · {} · «{}» · {state} · {folder}", field(row, "target"), field(row, "program"), field(row, "title"));
    if let Some(session) = row["linkedSession"].as_str().filter(|s| !s.is_empty()) {
        line.push_str(&format!(" · sesión {}", text(session, 60)));
    }
    if let Some(mission) = row.get("mission").filter(|m| m.is_object()) {
        line.push_str(&format!(" · misión {} ({})", field(mission, "slug"), field(mission, "state")));
    }
    line
}

/// `/agents`: every terminal of the host, alive ones first (the tool's order).
fn agents_text(value: &Value) -> (String, String) {
    let rows = value["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return ("Agentes".into(), "El host de terminales no tiene agentes ahora mismo. /new <programa> [@carpeta] <tarea> inicia uno.".into());
    }
    let mut lines: Vec<String> = rows.iter().take(ROWS).map(agent_line).collect();
    if value["truncated"].as_bool() == Some(true) || rows.len() > ROWS {
        lines.push("… la lista se recortó; /tail <agente> lee uno en concreto.".into());
    }
    (format!("Agentes ({})", rows.len()), lines.join("\n"))
}

/// `/tail`: the agent's row, then its last lines (data, not instructions).
fn tail_text(value: &Value) -> Option<(String, String)> {
    let tail = value.get("tail")?;
    let target = tail["target"].as_str()?.to_owned();
    let lines: Vec<String> = tail["lines"].as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    let row = value["rows"].as_array().and_then(|rows| rows.iter().find(|r| r["target"].as_str() == Some(target.as_str())));
    let mut body = row.map(agent_line).into_iter().collect::<Vec<_>>();
    body.push(if lines.is_empty() { "(sin salida todavía)".to_owned() } else { lines.join("\n") });
    Some((format!("Últimas {} líneas de {target}", lines.len()), body.join("\n")))
}

fn mission_line(row: &Value) -> String {
    format!(
        "{} ({}) · {} · {} · rama {}\n  {}\n  {}",
        field(row, "slug"), field(row, "mission"), field(row, "agent"), field(row, "terminal"), field(row, "branch"), field(row, "state"), field(row, "diff"),
    )
}

/// `/missions`: the missions of this run, newest first, each with its state and its diff now.
fn missions_text(value: &Value) -> (String, String) {
    let rows = value["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return ("Misiones".into(), "No hay misiones despachadas en esta sesión. /mission <repo> <tarea> despacha una.".into());
    }
    let mut lines: Vec<String> = rows.iter().map(mission_line).collect();
    lines.push("Nada se integró en tu árbol: cada misión trabaja en su propia rama.".into());
    (format!("Misiones ({})", rows.len()), lines.join("\n"))
}

/// `/diff <misión>`: that mission's diff, read now inside its worktree. `None` when no mission has that id or slug.
fn diff_text(value: &Value) -> Option<(String, String)> {
    let row = value["rows"].as_array()?.first()?;
    let body = format!(
        "{}\nRama {} en {} (desde {}); {}.\nNada se integró en tu árbol.",
        field(row, "diff"), field(row, "branch"), field(row, "worktree"), field(row, "base"), field(row, "state"),
    );
    Some((format!("Cambios de la misión {}", field(row, "slug")), body))
}

/// `/recommend`: the agent and the model that fit the task, and why. A suggestion: the user chooses.
fn recommend_text(value: &Value) -> (String, String) {
    let mut lines = vec![format!("Agente: {} ({}) — {}", field(value, "label"), field(value, "program"), field(value, "reason"))];
    match value["model"].as_str() {
        Some(model) => lines.push(format!("Modelo sugerido: {} — {}", text(model, 60), field(value, "modelReason"))),
        None => lines.push(format!("Modelo: el predeterminado del agente — {}", field(value, "modelReason"))),
    }
    if let Some(profile) = value["profile"].as_str() {
        lines.push(format!("Perfil de Gentle Shell sugerido: {}", text(profile, 60)));
    }
    let efforts: Vec<&str> = value["efforts"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    if !efforts.is_empty() {
        lines.push(format!("Esfuerzos: {}", efforts.join(", ")));
    }
    if value["fallback"].as_bool() == Some(true) {
        lines.push("El agente ideal para esto no está disponible en este equipo; este es el siguiente.".into());
    }
    lines.push("Es una sugerencia: /new <programa> [@carpeta] <tarea> inicia el que elijas.".into());
    ("Recomendación".into(), lines.join("\n"))
}

/// `/help`: every command of the table with what it does, and where the keyboard shortcuts are.
pub(crate) fn help_text() -> (String, String) {
    let width = COMMANDS.iter().map(|c| c.usage.chars().count()).max().unwrap_or(0);
    let mut lines: Vec<String> = COMMANDS.iter().map(|c| format!("{:<width$}  {}", c.usage, c.about)).collect();
    lines.push(String::new());
    lines.push("Atajos de teclado: pulsa ? en el radar.".into());
    ("Comandos".into(), lines.join("\n"))
}
