//! One answer covers only the operations whose cards were prepared together.
//! Never replay model arguments on approval or promote the rest of the backlog.
use super::{Aether, AetherEvent, Call, ConfirmPart, Op, PartKind, Pending, ToolOutcome};
use std::{cell::RefCell, sync::atomic::Ordering};

pub(super) const TOOL: &str = "batch_actions";
const LIMIT: usize = 16;

// Only planners that stop at a confirmation boundary. Adding a command here
// requires checking its shortcuts (including unattended mode) and its cleanup.
pub(super) const TOOLS: &[&str] = &[
    "stop_agent", "message_agent", "hide_agent", "unhide_agent", "delete_agent",
    "start_agent", "dispatch_mission", "ask_mission_agent", "project_process",
    "dispatch_pipeline", "pipeline_resume", "pipeline_cancel",
    "create_project", "create_github_repo", "push_initial",
    "worktrees_integrate_apply", "resolve_worktree_conflicts", "publish_branches",
];

pub(super) struct Batch {
    pub(super) id: String,
    pub(super) summary: String,
    pub(super) danger: Vec<String>,
    pub(super) expires_at: u64,
    items: Vec<Item>,
}

enum Job {
    Pending(Pending),
    Visibility { hide: bool, sessions: Vec<String> },
}

struct Item {
    what: String,
    parts: Vec<ConfirmPart>,
    job: Job,
}

// A tool may ask for a prerequisite instead of preparing the requested effect
// (notably EditsOn for project_process). Never substitute that permission.
impl Job {
    fn answers(&self, tool: &str) -> bool {
        match self {
            Self::Visibility { hide, .. } => tool == if *hide { "hide_agent" } else { "unhide_agent" },
            Self::Pending(Pending::Action { proposal, .. }) => matches!((tool, proposal.action.as_str()),
                ("message_agent", "term_write") | ("stop_agent", "term_kill") | ("start_agent", "term_spawn")),
            Self::Pending(Pending::Op { op, .. }) => matches!((tool, op),
                ("dispatch_mission", Op::Dispatch(_) | Op::Delegate(_))
                | ("discard_mission", Op::DiscardMission(_))
                | ("ask_mission_agent", Op::MissionQuestion(_))
                | ("stop_agent" | "message_agent", Op::GlobalAgents(_))
                | ("delete_agent", Op::DeleteAgent(_))
                | ("project_process", Op::Process(_))
                | ("dispatch_pipeline" | "pipeline_resume" | "pipeline_cancel", Op::Pipeline(_))
                | ("create_project", Op::CreateProject { .. })
                | ("create_github_repo", Op::CreateRepo { .. })
                | ("push_initial", Op::PushInitial { .. })
                | ("worktrees_integrate_apply", Op::IntegrateWorktrees(_))
                | ("resolve_worktree_conflicts", Op::ResolveConflicts(_))
                | ("publish_branches", Op::Publish(_))),
            _ => false,
        }
    }
}

impl Batch {
    pub(super) fn pending(&self) -> impl Iterator<Item = &Pending> {
        self.items.iter().filter_map(|item| match &item.job {
            Job::Pending(pending) => Some(pending),
            _ => None,
        })
    }
}

thread_local! {
    // The same thread that calls dispatch_call builds the proposals. Another
    // turn, a watcher or an unrelated MCP call cannot contribute to this list.
    static COLLECT: RefCell<Option<Vec<Item>>> = const { RefCell::new(None) };
}

pub(super) fn collecting() -> bool { COLLECT.with_borrow(Option::is_some) }

fn hold(what: String, parts: Vec<ConfirmPart>, job: Job) -> ToolOutcome {
    COLLECT.with_borrow_mut(|items| items.as_mut().expect("inside batch").push(Item { what, parts, job }));
    ToolOutcome::Ask(String::new())
}

pub(super) fn prepare(what: String, parts: Vec<ConfirmPart>, pending: Pending) -> ToolOutcome {
    hold(what, parts, Job::Pending(pending))
}

pub(super) fn visibility(hide: bool, sessions: Vec<String>, what: String) -> ToolOutcome {
    let parts = vec![ConfirmPart::action(&what)];
    hold(what, parts, Job::Visibility { hide, sessions })
}

struct Collection<'a>(&'a Aether);

impl Drop for Collection<'_> {
    fn drop(&mut self) {
        if let Some(items) = COLLECT.take() {
            for item in items {
                if let Job::Pending(p) = item.job { self.0.discard_prepared(&p); }
            }
        }
    }
}

/// A model may supply a batch in either transport. An array of calls is not
/// blanket permission to run a command that is normally restricted to the UI.
pub(super) fn calls(call: &Call) -> Result<Vec<Call>, &'static str> {
    let invalid = "indica de 2 a 16 acciones independientes con tool y args, sin anidar lotes";
    let args = call.args.as_object().filter(|a| a.len() == 1).ok_or(invalid)?;
    let items = args.get("actions").and_then(|v| v.as_array()).filter(|v| (2..=LIMIT).contains(&v.len())).ok_or(invalid)?;
    let mut calls: Vec<Call> = Vec::new();
    for item in items {
        let fields = item.as_object().filter(|a| a.len() == 2).ok_or(invalid)?;
        let tool = fields.get("tool").and_then(|s| s.as_str()).filter(|s| TOOLS.contains(s)).ok_or(invalid)?;
        let args = fields.get("args").filter(|a| a.is_object()).ok_or(invalid)?;
        if calls.iter().any(|c| c.tool == tool && &c.args == args) { return Err("no repitas la misma acción en el lote"); }
        calls.push(Call { tool: tool.into(), args: args.clone() });
    }
    Ok(calls)
}

/// Preserve explicit sequences, independent confirmations and the existing
/// recovery flow. Coalesce sibling calls for a collective request, not a later
/// suggestion made after seeing a result.
pub(super) fn joint(user: &str) -> bool {
    let text = super::dispatch::router::fold(user);
    if ["por separado", "uno por uno", "una por una", "luego", "despues", "primero", "por turnos"]
        .iter().any(|s| text.contains(*s)) { return false; }
    text.contains("cada uno") || text.contains("cada una") || text.contains("cada proyecto") ||
    text.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w,
        "todos" | "todas" | "esos" | "esas" | "ambos" | "ambas" | "varios" | "varias" |
        "juntos" | "juntas" | "lote" | "conjunto"
    ))
}

pub(super) fn siblings(group: &[Call]) -> Option<Call> {
    let name = group.first()?.tool.as_str();
    if group.len() < 2 || !automatic(name) || group.iter().any(|c| !automatic(&c.tool)) { return None; }
    let actions: Vec<_> = group.iter().map(|c| serde_json::json!({"tool": c.tool, "args": c.args})).collect();
    Some(Call { tool: TOOL.into(), args: serde_json::json!({"actions": actions}) })
}

pub(super) fn automatic(name: &str) -> bool {
    matches!(name, "stop_agent" | "hide_agent" | "unhide_agent" | "delete_agent" | "start_agent" |
        "dispatch_mission" | "worktrees_integrate_apply")
}

impl Aether {
    pub(super) fn propose_batch(&self, outer: &Call, user: &str, profile: Option<&str>, budget: usize, original: Option<&str>) -> ToolOutcome {
        let calls = match calls(outer) { Ok(c) => c, Err(why) => return self.refuse(TOOL, why) };
        let order = super::dispatch::router::fold(&super::questionnaire::chosen(user));
        if ["por separado", "uno por uno", "una por una"].iter().any(|s| order.contains(*s)) {
            return self.refuse(TOOL, "el usuario pidió decisiones separadas");
        }
        if calls.iter().any(|c| c.tool == "message_agent" && !self.images_for_agent(c, &Self::call_image_context(c, original)).is_empty()) {
            return self.refuse(TOOL, "las imágenes adjuntas se envían a un agente por vez");
        }
        self.collect_actions(&calls, |call| {
            self.dispatch_call_with_origin(call, user, profile, None, budget, None, original)
        })
    }

    pub(super) fn collect_actions(&self, calls: &[Call], mut plan: impl FnMut(&Call) -> ToolOutcome) -> ToolOutcome {
        if collecting() || !(2..=LIMIT).contains(&calls.len()) {
            return self.refuse(TOOL, "usa un solo lote de 2 a 16 acciones");
        }
        self.drop_own_question();
        COLLECT.set(Some(Vec::new()));
        let _cleanup = Collection(self);
        for (i, call) in calls.iter().enumerate() {
            if self.stop.load(Ordering::SeqCst) || self.read_only_host() { return self.refuse(TOOL, "lote cancelado"); }
            let result = plan(call);
            let prepared = COLLECT.with_borrow(|rows| rows.as_ref()
                .is_some_and(|v| v.len() == i + 1 && v[i].job.answers(&call.tool)));
            if !prepared || !matches!(result, ToolOutcome::Ask(_)) {
                let why = match result {
                    ToolOutcome::Result(text) => text,
                    ToolOutcome::Ask(_) => "esta acción necesita una decisión independiente".into(),
                };
                let skipped = calls.iter().map(|c| c.tool.as_str()).collect::<Vec<_>>().join(", ");
                return self.refuse(TOOL, &format!("Acción {}: {why}. Lote sin ejecutar: {skipped}.", i + 1));
            }
        }
        let mut danger = Vec::new();
        let mut expires_at = crate::assistant::actions::NO_DEADLINE;
        let mut summary = format!("{} acciones en conjunto", calls.len());
        let mut parts = vec![ConfirmPart::action(&summary)];
        let ready = COLLECT.with_borrow_mut(|list| {
            for (i, item) in list.as_mut().unwrap().iter_mut().enumerate() {
                let n = i + 1;
                if let Job::Pending(p) = &item.job {
                    if matches!(p, Pending::Op { op: Op::Delegate(d), .. } if d.checkpoint.is_some() && !d.keep) {
                        return Err("una delegación con cambios previos requiere su propia decisión");
                    }
                    expires_at = expires_at.min(p.expires_at());
                    danger.extend(p.danger().iter().map(|risk| format!("{n}. {risk}")));
                }
                summary.push_str(&format!("\n{n}. {}", item.what));
                if let Some(first) = item.parts.first_mut().filter(|part| part.kind == PartKind::Action) {
                    first.text = format!("{n}. {}", first.text);
                } else {
                    parts.push(ConfirmPart::action(format!("{n}. {}", item.what)));
                }
                parts.append(&mut item.parts);
            }
            Ok(())
        });
        if let Err(why) = ready { return self.refuse(TOOL, why); }
        let question = if danger.is_empty() {
            format!("¿Apruebas el lote completo?\n\n{summary}\n\nSí para confirmar · No para cancelar")
        } else {
            self.ask_text(&format!("realizar estas {summary}"), &danger)
        };
        if question.chars().count() > 45_000 { return self.refuse(TOOL, "el lote no cabe completo; elige menos acciones"); }
        if self.stop.load(Ordering::SeqCst) || self.read_only_host() { return self.refuse(TOOL, "lote cancelado"); }
        let batch = Batch { id: uuid::Uuid::new_v4().to_string(), summary: summary.clone(), danger: danger.clone(),
            expires_at, items: COLLECT.take().unwrap() };
        let pending = Pending::Batch(batch);
        if self.direct_chat() && !pending.removes_terminal(&self.assistant) {
            return self.run_requested(pending);
        }
        let _asking = match self.ask_now() {
            Ok(asking) => asking,
            Err(refused) => { self.discard_prepared(&pending); return refused; }
        };
        self.open_question(pending);
        self.emit(AetherEvent::Confirm { title: "action_batch".into(), what: summary, danger: danger.clone(), parts,
            question: question.clone(), expires_at });
        self.state(if danger.is_empty() { "esperando" } else { "peligro" });
        ToolOutcome::Ask(question)
    }

    pub(super) fn discard_prepared(&self, pending: &Pending) {
        if let Pending::Batch(batch) = pending {
            for child in batch.pending() { self.discard_prepared(child); }
        } else {
            if let Some(token) = pending.action_token() { self.assistant.reject_action(token); }
            pending.release_shared_images();
        }
    }

    pub(super) fn run_batch(&self, batch: Batch, decision: super::request_policy::Decision<'_>, ran: &mut bool) -> String {
        let mut report = Vec::new();
        *ran = true;
        for (i, item) in batch.items.into_iter().enumerate() {
            let mut done = false;
            let result = if self.stop.load(Ordering::SeqCst) || self.read_only_host() {
                if let Job::Pending(p) = &item.job { self.discard_prepared(p); }
                "Omitida: se detuvo el lote.".into()
            } else {
                match item.job {
                    Job::Pending(p) => {
                        use super::request_policy::Decision;
                        let child = match decision {
                            Decision::Confirmed(_) if p.danger().is_empty() => Decision::Confirmed(None),
                            other => other,
                        };
                        self.execute_prepared(p, child, crate::collector::now_ms(), &mut done, &mut None)
                    }
                    Job::Visibility { hide, sessions } => match self.apply_visibility(hide, &sessions) {
                        Ok(text) => { done = true; text }
                        Err(why) => format!("No pude hacerlo: {why}"),
                    },
                }
            };
            *ran &= done;
            report.push(format!("{}. {}\n   {result}", i + 1, crate::assistant::clean(item.what.lines().next().unwrap_or_default(), 160)));
        }
        report.join("\n")
    }
}
