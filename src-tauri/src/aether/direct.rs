//! AETHER's agent tools run by a slash command the user typed in the terminal client (aether-tui-terminal-manager S11),
//! with no model turn.
//!
//! The same handlers the model's calls reach (`message_agent`, `stop_agent`, `start_agent`, `dispatch_mission`, and the
//! read-only `terminal_agents`, `mission_status`, `recommend_agent`), so every gate, every refusal, the question with its
//! `Confirm` event and pending slot, and the audit rows are the ones a model call gets. Two things differ, both on the
//! user's side and both stricter or equal:
//! * A plain explicit instruction to an observed agent inside a canonical saved workspace needs no second yes.
//!   `local_instruction` retains confirmations for danger, permission prompts, unobserved owners and other folders.
//!   Typed safe launches/missions likewise carry explicit authorization through guarded saved roots; other writes
//!   still ask exactly what the confirmation card says, and nothing runs before «sí».
//! * What the user calls an agent (`resolve_reference`) also accepts a unique, case-insensitive prefix of the program or
//!   title, and an ambiguous word lists its candidates instead of guessing. The model's own resolution
//!   (`resolve_agent`, `resolve_selected`) is untouched: this one only turns the user's word into the exact `t-` ref the
//!   tool then receives.
//!
//! The answer to the question is the user's next message, which `say_scoped` reads before any model call
//! (`answer_pending`); `run_pending` reports the outcome with fixed words. So a command and its «sí» never reach the model.
//!
//! The work-control commands of S13 (`work`: approve, deny, interrupt, restart, alerts, worktrees, memory, profiles;
//! `mission`: merge and discard; `deliver`: retry a first task; `resolve`: manage the integrator) run here too, and only here.
use crate::aether::protocol::Call;
use crate::aether::{Aether, ToolOutcome};
use crate::assistant::clean;
use crate::terminal::protocol::SessionInfo;

pub(in crate::aether) mod mission;
mod choice;
pub(in crate::aether) mod mission_review;
pub(in crate::aether) mod deliver;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod mission_review_tests;
mod roots;
mod work;

/// The tools a command may run: the agent and mission tools of S11, the read-only `project_card`, and the work-control
/// operations in `work`, `mission`, `deliver`, and `resolve`. Those operations exist only here: the model's
/// tool table (`run_tool_recorded`, `RULES`) does not know them.
const TOOLS: [&str; 37] = [
    super::mission_question::ASK, super::mission_question::READ,
    super::comparison::LAUNCH, super::comparison::SHOW,
    "terminal_agents", "message_agent", "stop_agent", "start_agent", "dispatch_mission", "mission_status", "recommend_agent",
    "project_card", work::KEY, work::RESTART, work::FORGET, work::ALERTS, work::WORKTREES, work::MEMORY, work::PROFILES, mission::MERGE, mission::DISCARD,
    // tui-remodel S4 (`/hide`, `/unhide`, `/hidden`): the model's own tools, with their own audit; a view flag, never asked.
    "hide_agent", "unhide_agent", "hidden_agents",
    // `/folders` and `/folders forget`: the approved launch folders (`assistant::actions::folders`), typed-only.
    work::FOLDERS, work::FORGET_FOLDER, "cloud_integration",
    // `/nube`: the machines of the user and their jobs, as the model reads them.
    super::compute::auto::chat::TOOL,
    // `/roots`: the list, the model's `add_root` as a typed command, and the typed-only removal.
    roots::LIST, roots::ADD, roots::REMOVE,
    // `/prs`: the model's read-only `pr_status` (C5), through the same client, cache and offline rules.
    super::github_ci::PR_TOOL,
    deliver::DELIVER, super::resolve::TOOL, super::resolve::STATUS, super::resolve::STOP, super::resolve::PROMPT,
];
/// The ones that do not wait for a running turn: seeing the agents, writing to one, interrupting it and stopping it.
const BESIDE: [&str; 4] = ["terminal_agents", "message_agent", "stop_agent", work::KEY];
/// Characters a read tool may answer with (the model's per-result budget is about the same).
const BUDGET: usize = 16_000;
/// Candidates an ambiguous word lists.
const CANDIDATES: usize = 8;
const BUSY: &str = "AETHER sigue con un turno: espera a que termine o cancélalo con Ctrl+X";
const CLOSED: &str = "Esa pregunta ya se cerró: no hice nada.";
const NO_HOST: &str = "no hay conexión con las terminales de Radar: el host de terminales no está activo; ábrelo desde Radar y vuelve a intentarlo";

/// What a command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Direct {
    /// A read tool's answer, exactly what the model would get (JSON).
    Answer(String),
    /// A write now waits for the user's yes: the `Confirm` event went out, the question was said in the chat as at the
    /// end of a turn, and the pending slot holds the action.
    Asked(String),
    /// The tool (or the reference) was refused: one sentence of why, nothing was done.
    Refused(String),
}

impl Aether {
    /// Runs one of the S11 tools for a command. Blocking (the host is asked), so the caller runs it off the UI thread.
    /// Refused while a turn runs, like a second message. `target` is resolved with `resolve_reference` first (alive
    /// terminals preferred for a write) and the tool receives its exact `t-` ref.
    pub(crate) fn run_direct(&self, call: &Call) -> Result<Direct, String> {
        if !TOOLS.contains(&call.tool.as_str()) {
            return Err(format!("«{}» no se puede ejecutar como comando", clean(&call.tool, 40)));
        }
        let Ok(_turn) = self.turn.try_lock() else { return Err(BUSY.to_owned()) };
        if matches!(call.tool.as_str(), "dispatch_mission" | "start_agent") && super::recall::Range::parse(&call.text("task")).is_some() {
            return Err("Pide la delegación desde el chat para recuperar y confirmar los mensajes originales.".into());
        }
        // A new command is a new request, as a new message is (`say_scoped`): a cancel before it does not stop it.
        self.stop.store(false, std::sync::atomic::Ordering::SeqCst);
        let _request = self.enter_request(None);
        self.run_typed(call)
    }

    /// `run_direct` while a turn runs, without touching it: for the tools of `BESIDE`, in the interactive chat. Closing a
    /// terminal still asks; that card is answered with `answer_beside` while the turn goes on, or like any other after it.
    pub(crate) fn run_beside(&self, call: &Call) -> Result<Direct, String> {
        if !self.direct_chat() || !BESIDE.contains(&call.tool.as_str()) { return Err(BUSY.to_owned()); }
        let _beside = super::request_policy::run_beside();
        self.run_typed(call)
    }

    /// The typed answer to the card a command left beside the turn. `Err`: what the chat says instead of an outcome.
    pub(crate) fn answer_beside(&self, text: &str) -> Result<String, String> {
        use super::protocol::{parse_answer, Answer};
        use crate::assistant::policy::MAX_PHRASE;
        let _beside = super::request_policy::run_beside();
        let answer = parse_answer(text);
        let mut slot = self.pending.lock().unwrap();
        if !self.question_is_beside() || answer == Answer::Other { return Err(CLOSED.to_owned()); }
        let Some(pending) = slot.take() else { return Err(CLOSED.to_owned()) };
        if answer == Answer::Yes && !pending.danger().is_empty() {
            let why = pending.danger().join("; ");
            *slot = Some(pending);
            return Err(format!("Esto es peligroso ({why}). Para autorizarlo escribe exactamente {MAX_PHRASE}; o «no» para cancelar."));
        }
        drop(slot);
        self.question_gone();
        if answer == Answer::No {
            self.discard_prepared(&pending);
            self.note_closed("el usuario dijo «no»", &pending);
            return Ok("Cancelado. No hice nada.".to_owned());
        }
        self.note_closed("el usuario confirmó y se ejecutó", &pending);
        let phrase = (!pending.danger().is_empty()).then_some(MAX_PHRASE);
        let (mut ran, mut receipt) = (false, None);
        Ok(self.run_pending_observed(pending, phrase, crate::collector::now_ms(), &mut ran, &mut receipt))
    }

    fn run_typed(&self, call: &Call) -> Result<Direct, String> {
        let mut call = call.clone();
        if call.tool != super::compute::auto::chat::TOOL {
            if let Some(raw) = call.args.get("target").and_then(|v| v.as_str()).map(str::to_owned) {
                let global_target = matches!(call.tool.as_str(), "message_agent" | "stop_agent")
                    && super::dispatch::global::is_global_selector(&raw);
                if !global_target {
                    // A write prefers the alive terminals a word could name; reading, or forgetting an ended one, does not.
                    match self.resolve_reference(&raw, call.tool != "terminal_agents" && call.tool != work::FORGET) {
                        Ok(id) => call.args["target"] = serde_json::json!(format!("t-{id}")),
                        Err(why) => {
                            let _ = self.refuse(&call.tool, &why);
                            self.state("reposo");
                            return Ok(Direct::Refused(why));
                        }
                    }
                }
            }
        }
        let outcome = match call.tool.as_str() {
            "message_agent" => self.local_instruction(&call).unwrap_or_else(|| self.message_agent_with(&call, true)),
            "stop_agent" => self.stop_agent_with(&call, true),
            "start_agent" => self.start_agent_with(&call, super::LaunchAuthorization::Typed),
            "dispatch_mission" => self.dispatch_mission_with(&call, super::LaunchAuthorization::Typed),
            super::comparison::LAUNCH => self.propose_comparison(&call),
            super::comparison::SHOW => self.show_comparison(&call),
            work::KEY => self.agent_key(&call),
            work::RESTART => self.restart_agent(&call),
            work::FORGET => self.forget_terminal(&call),
            work::ALERTS => self.work_alerts(BUDGET),
            work::WORKTREES => self.work_worktrees(&call, BUDGET),
            work::MEMORY => self.work_memory(&call, BUDGET),
            work::PROFILES => self.work_profiles(&call),
            work::FOLDERS => self.work_launch_folders(BUDGET),
            work::FORGET_FOLDER => self.forget_launch_folder(&call),
            roots::LIST => self.list_roots(),
            roots::ADD => self.add_root_typed(&call),
            roots::REMOVE => self.remove_root(&call),
            mission::MERGE | mission::DISCARD | "mission_status" if call.text("mission").contains(':') => self.night_decision(&call.text("mission"), &call.tool),
            mission::DISCARD if call.text("mission").contains(',') => self.discard_many(&call.text("mission")),
            mission::MERGE => self.merge_mission(&call),
            mission::DISCARD => self.discard_mission(&call),
            deliver::DELIVER => self.deliver_mission(&call),
            super::resolve::TOOL => self.resolve_mission(&call),
            super::resolve::STATUS => self.integrator_status(),
            super::resolve::STOP => self.ask_integrator_stop(&call.text("mission")),
            super::resolve::PROMPT => self.integrator_prompt(&call.text("mission")),
            // Read tools never write; launch authorization is carried explicitly above.
            _ => self.run_tool_recorded(&call, BUDGET, None),
        };
        let direct = match outcome {
            // What a turn does with a question: say it (it is stored with the conversation, so the «sí» reads in context).
            // Beside a turn the card says it alone: the conversation is the turn's now.
            ToolOutcome::Ask(question) if super::request_policy::beside() => Direct::Asked(question),
            ToolOutcome::Ask(question) => Direct::Asked(self.finish(&question)),
            ToolOutcome::Result(text) => match super::refusal::why(&text) {
                Some(why) => Direct::Refused(why.to_owned()),
                None => Direct::Answer(text),
            },
        };
        self.state("reposo");
        Ok(direct)
    }

    /// The exact host terminal id (without `t-`) the user's word names, for `/open` and `/tail`: any terminal of the
    /// host, alive or not. Blocking (the host is asked).
    pub(crate) fn resolve_terminal(&self, raw: &str) -> Result<String, String> {
        self.resolve_reference(raw, false)
    }

    /// What the user calls an agent: a `t-` ref or a terminal id, a mission's id or slug (its terminal), or a unique,
    /// case-insensitive prefix of a terminal's program or title. With `alive_first`, a prefix shared by several
    /// terminals is narrowed to the alive ones before it is called ambiguous. Never a guess: several candidates are
    /// listed, none is chosen.
    fn resolve_reference(&self, raw: &str, alive_first: bool) -> Result<String, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(NO_AGENT.into());
        }
        let Some(term) = self.assistant.terminals() else { return Err(NO_HOST.into()) };
        let mut list = term.list().map_err(|e| format!("no pude consultar las terminales: {}", clean(&e.message, 120)))?;
        if list.iter().any(|s| (s.id == raw.strip_prefix("t-").unwrap_or(raw)) && self.assistant.internal_terminal(s)) {
            return Err("esa terminal pertenece a un integrador de Aether; consulta /integrador".into());
        }
        list.retain(|s| !self.assistant.internal_terminal(s));
        if let Some(id) = exact_terminal(&list, raw) {
            return Ok(id);
        }
        let mission = self.missions.lock().unwrap().iter().rev().find(|m| m.request.id == raw || m.request.plan.slug == raw).cloned();
        if let Some(m) = mission {
            return if list.iter().any(|s| s.id == m.hosted) { Ok(m.hosted) } else { Err(format!("la terminal de la misión «{}» ya no está en el host", clean(&m.request.plan.slug, 40))) };
        }
        terminal_by_prefix(&list, raw, alive_first)
    }

    /// The folder of a radar row (`tui::radar::host_row_id`: a linked session id, or `t-<id>` for a terminal with
    /// none): that terminal's active agent folder or its own, else the newest project the session's events name, else
    /// the folder of a terminal linked to it. `None` when nothing says. Blocking (the host may be asked).
    pub(crate) fn session_folder(&self, row: &str) -> Option<String> {
        let row = row.trim();
        if row.is_empty() {
            return None;
        }
        let list = || self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let folder = |s: &SessionInfo| {
            let active = crate::assistant::actions::targets(std::slice::from_ref(s)).into_iter().next().map(|t| t.cwd);
            active.filter(|c| !c.trim().is_empty()).unwrap_or_else(|| s.cwd.clone())
        };
        if let Some(id) = row.strip_prefix("t-") {
            return list().iter().find(|s| s.id == id).map(folder).filter(|c| !c.trim().is_empty());
        }
        let project = self.assistant.events_arc().iter().rev().find(|e| e.session_id == row && e.project.as_deref().is_some_and(|p| !p.trim().is_empty())).and_then(|e| e.project.clone());
        project.or_else(|| list().iter().find(|s| s.linked_session_id.as_deref() == Some(row)).map(folder).filter(|c| !c.trim().is_empty()))
    }

    /// When the open question expires (ms since the epoch), if one is open and still answerable. Reads one slot.
    pub(crate) fn question_expires(&self) -> Option<u64> {
        let now = crate::collector::now_ms();
        self.pending.lock().unwrap().as_ref().map(|p| p.expires_at()).filter(|at| *at >= now)
    }

    /// The state each session's events last showed (`assistant::session_rows`: working, running-tool,
    /// waiting-permission, idle, error, ended), `None` for a session with no events (`/watch`). Reads the in-memory
    /// event store only: no host, no file.
    pub(crate) fn session_states(&self, sessions: &[String]) -> Vec<Option<&'static str>> {
        if sessions.is_empty() {
            return Vec::new();
        }
        let rows = crate::assistant::session_rows(&self.assistant.events_arc());
        sessions.iter().map(|id| rows.iter().find(|r| r.id == *id).map(|r| r.state)).collect()
    }
}

const NO_AGENT: &str = "falta decir qué agente: su ref t-…, el id de su terminal, su misión o el principio de su programa o título";

/// The terminal of `list` that `raw` names exactly: its `t-` ref or its id.
pub(crate) fn exact_terminal(list: &[SessionInfo], raw: &str) -> Option<String> {
    let id = raw.strip_prefix("t-").unwrap_or(raw);
    list.iter().any(|s| s.id == id).then(|| id.to_owned())
}

/// The one terminal of `list` whose program or title starts with `raw` (case-insensitive). With `alive_first`, a prefix
/// shared by several is narrowed to the alive ones before it is called ambiguous. Several candidates are listed, never
/// chosen.
fn terminal_by_prefix(list: &[SessionInfo], raw: &str, alive_first: bool) -> Result<String, String> {
    let word = raw.to_lowercase();
    let mut found: Vec<&SessionInfo> = list.iter().filter(|s| s.program.to_lowercase().starts_with(&word) || s.title.to_lowercase().starts_with(&word)).collect();
    if alive_first && found.len() > 1 && found.iter().any(|s| s.alive) {
        found.retain(|s| s.alive);
    }
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => Err(format!("no encuentro ningún agente «{}»; /agents los lista", clean(raw, 40))),
        many => {
            let named: Vec<String> = many.iter().take(CANDIDATES).map(|s| format!("t-{} ({} · {})", s.id, clean(&s.program, 20), clean(&s.title, 30))).collect();
            let more = if many.len() > CANDIDATES { format!(" y {} más", many.len() - CANDIDATES) } else { String::new() };
            Err(format!("«{}» puede ser varios agentes: {}{more}; escribe su ref t-…", clean(raw, 40), named.join(", ")))
        }
    }
}

/// What the user calls a terminal of an already listed `list` (the radar's own snapshot, for a command the terminal
/// client answers itself, `/alias`): the rules of `resolve_reference` without the missions, which only AETHER knows,
/// and without asking the host. The exact host id, or one sentence of why not.
pub(crate) fn pick_terminal(list: &[SessionInfo], raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(NO_AGENT.into());
    }
    exact_terminal(list, raw).map_or_else(|| terminal_by_prefix(list, raw, false), Ok)
}
