//! What a «sí» carries besides the action it answers.
//!
//! - A question can be only a means: the permission to read a folder, a folder to add, a result the answer needed. The
//!   user asked for something else, so once it ran the request goes on with what it gave, instead of ending on «Hecho»
//!   or on a tool's raw output.
//! - A message can ask for several agents. The card of the first one lists the ones queued behind it, with the agent, the
//!   model and the brief of each, and that same «sí» launches them. Its launch screen lists them the same way
//!   (`batch_preview`), so the choice made there launches them too. Whatever is not listed, or turns out to need the exact
//!   phrase, is asked on its own as always.
//!
//! Neither widens what runs: every call still goes through the gates of its turn (`Aether::dispatch_call`), and a listed
//! launch is staged, checked, audited and run as if the user had answered its own card.
use super::{backlog::Backlog, clean, launch_selection::Queued, Aether, Call, Op, Pending, FIRST_TASK_CHARS};
use crate::assistant::actions::launch;
use crate::assistant::policy::{launch_danger, Danger};
use crate::terminal::protocol::LaunchOptions;
use std::sync::atomic::{AtomicBool, Ordering};

/// While it lives, the launch being staged is one the user already answered: no screen offers its choice.
pub(super) struct Accepting<'a>(&'a AtomicBool);

impl<'a> Accepting<'a> {
    pub(super) fn new(flag: &'a AtomicBool) -> Self { flag.store(true, Ordering::SeqCst); Self(flag) }
}

impl Drop for Accepting<'_> {
    fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
}

/// Words that ask for the very action confirmed: then it was the end, not the means.
const ADD_FOLDER: [&str; 7] = ["añad", "anad", "agreg", "guarda", "autoriz", "permit", "add "];
const RUN_CHECK: [&str; 9] = ["prueba", "test", "verific", "compil", "corre", "ejecut", "check", "lint", "build"];

/// Words that ask for something to be put right: the check is then how it is known, not what was asked for.
const FIX: [&str; 7] = ["arregl", "corrig", "correg", "repar", "soluc", "fix", "que pase"];

/// Whether `op` only served to answer `request`.
fn is_means(op: &Op, request: &str) -> bool {
    let request = request.to_lowercase();
    let asks_for = |words: &[&str]| words.iter().any(|w| request.contains(w));
    match op {
        Op::WorktreeRead { .. } | Op::McpCall(_) | Op::Edit(_) | Op::EditsOn | Op::Operation(_) => true,
        Op::AddRoot { .. } => !asks_for(&ADD_FOLDER),
        Op::Run(_) => asks_for(&FIX) || !asks_for(&RUN_CHECK) || super::processes::delegate_on_failure(&request),
        _ => false,
    }
}

/// What the chat says of a means that ran, when its result is for the model to read and not for the screen.
pub(super) fn said_instead(pending: &Pending) -> Option<&'static str> {
    match pending {
        Pending::Op { op: Op::WorktreeRead { .. }, .. } => Some("Hecho: ya puedo leer ese worktree. Sigo con lo que me pediste."),
        Pending::Op { op: Op::McpCall(_), .. } => Some("Hecho. Sigo con lo que me pediste."),
        _ => None,
    }
}

/// Whether a turn ended without an answer of its own: the model gave none, or it was stopped before one.
pub(super) fn stopped_short(reply: &str) -> bool {
    [super::CANNOT_THINK, "Me quedé sin tiempo antes de concluir", "Llegué al límite de pasos antes de concluir",
        "Me detuve porque las llamadas se repetían", "Se interrumpió la conexión antes de concluir"].iter().any(|opening| reply.starts_with(opening))
}

/// A launch on the card of the first one, and what it starts with.
#[derive(Clone)]
pub(super) struct Listed { call: Call, launch: LaunchOptions }

impl Listed {
    pub(super) fn is(&self, call: &Call) -> bool { self.call.tool == call.tool && self.call.args == call.args }
}

/// The folder of a path as the card says it, with the one it is in: two repositories may have the same name.
fn place(path: &str) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|part| !part.is_empty()).collect();
    clean(&parts[parts.len().saturating_sub(2)..].join("/"), 80)
}

/// Everything the brief of `call` says, as the card shows it. `None`: it does not fit whole, so it is not listed.
fn brief(call: &Call) -> Option<String> {
    let mut parts = vec![call.text("task")];
    if let Some(handoff) = call.args.get("handoff").and_then(|h| h.as_object()) {
        for (key, value) in handoff {
            let text = match value {
                serde_json::Value::String(text) => text.clone(),
                serde_json::Value::Array(items) => items.iter().map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_owned)).collect::<Vec<_>>().join("; "),
                serde_json::Value::Null => continue,
                other => other.to_string(),
            };
            if !text.trim().is_empty() && text.trim() != parts[0].trim() { parts.push(format!("{}: {text}", key.replace('_', " "))); }
        }
    }
    parts.retain(|p| !p.trim().is_empty());
    let text = parts.join(" · ");
    (!text.is_empty() && text.chars().count() <= 2 * FIRST_TASK_CHARS).then(|| clean(&text, 2 * FIRST_TASK_CHARS))
}

/// Characters of a queued launch's brief on the launch screen of the first one; its card has it whole.
const PREVIEW_CHARS: usize = 160;

/// A queued launch the confirmation of the first one can also answer: all it starts with is known, except a model it does
/// not name (`own`), which is then the one chosen for that same agent.
struct Waiting { call: Call, slug: String, agent: String, place: String, brief: String, own: Option<LaunchOptions> }

fn waiting(backlog: &Backlog) -> Vec<Waiting> {
    // Shared images are shown on the card of the launch that carries them.
    if backlog.has_images() { return Vec::new(); }
    backlog.queued().iter().filter_map(|call| {
        let isolated = matches!(call.text("isolation").trim(), "" | "worktree");
        let (slug, agent) = (clean(&call.text("slug"), 60), clean(&call.text("program"), 30));
        if call.tool != "dispatch_mission" || !isolated || slug.is_empty() || agent.is_empty() || call.flag("no_task") || call.args.get("live_run_id").is_some() { return None; }
        let brief = brief(call).filter(|brief| launch_danger(brief) == Danger::None)?;
        let said = |key: &str| Some(call.text(key).trim().to_owned()).filter(|v| !v.is_empty());
        let own = match said("model") {
            Some(model) => Some(LaunchOptions { model: Some(model), effort: said("effort"), profile: said("profile"), ..LaunchOptions::default() }),
            None if said("profile").is_none() && said("effort").is_none() => None,
            // An effort or a profile without its model: the user chooses it.
            None => return None,
        };
        Some(Waiting { slug, agent, place: place(&call.text("repo")), brief, own, call: call.clone() })
    }).collect()
}

impl Aether {
    /// Whether the question open now is only a means for `request`.
    pub(super) fn open_question_is_means(&self, request: &str) -> bool {
        matches!(self.pending.lock().unwrap().as_ref(), Some(Pending::Op { op, .. }) if is_means(op, request))
    }

    /// The launches queued behind the launch `id`, for its card: each with the program and options the card shows. The one
    /// just chosen (`program`, `launch`) is what a queued launch of the same agent starts with when it names no model.
    /// Empty when there is none to list; the backlog keeps what was listed, which is all a «sí» covers.
    pub(super) fn list_batch(&self, id: &str, program: &str, launch: &LaunchOptions) -> Option<String> {
        let mut slot = self.backlog.lock().unwrap();
        let backlog = slot.as_mut().filter(|b| b.is_behind(&format!("launch:{id}")))?;
        backlog.listed.clear();
        let (mut lines, mut listed) = (Vec::new(), Vec::new());
        for Waiting { call, slug, agent, place, brief, own } in waiting(backlog) {
            let options = match own {
                Some(own) => own,
                None if agent == program => LaunchOptions { model: launch.model.clone(), effort: launch.effort.clone(), mode: launch.mode, profile: launch.profile.clone(), ..LaunchOptions::default() },
                // Another agent without a model of its own: the user chooses it.
                None => continue,
            };
            lines.push(format!("- «{slug}» · {agent}{} · en {place}: {brief}", launch::describe(&options)));
            listed.push(Listed { call, launch: options });
        }
        if lines.is_empty() { return None; }
        backlog.listed = listed;
        backlog.listed_first();
        Some(lines.join("\n"))
    }

    /// The same launches for the screen where the first one is chosen, before anything is: the ones `list_batch` will list
    /// with the choice made there. One that follows that choice says so, as its model is not known yet.
    pub(super) fn batch_preview(&self, id: &str) -> Vec<Queued> {
        let slot = self.backlog.lock().unwrap();
        let Some(backlog) = slot.as_ref().filter(|b| b.is_behind(&format!("launch:{id}"))) else { return Vec::new() };
        waiting(backlog).into_iter().map(|Waiting { slug, agent, place, brief, own, .. }| {
            let with = own.as_ref().map_or_else(|| " con lo que elijas aquí".to_owned(), launch::describe);
            Queued { text: format!("«{slug}» · {}{with} · en {place}: {}", launch::label(&agent), super::dispatch::router::brief(&brief, PREVIEW_CHARS)), follows: own.is_none().then_some(agent) }
        }).collect()
    }

    /// The question `listed` just opened, answered with the «sí» its card already got. `None`: it needs an answer of its
    /// own (its model is not on offer, it asks for the phrase, or it takes back an edit of AETHER, which the list did not
    /// say) and stays open, asked as always.
    pub(super) fn accept_listed(&self, listed: &Listed) -> Option<(String, bool)> {
        let selection = match self.pending.lock().unwrap().as_ref()? {
            Pending::Selection(s) => Some(s.id().to_owned()),
            Pending::Op { op: Op::Dispatch(_) | Op::Delegate(_), .. } if listed.launch.mode.is_none() => None,
            _ => return None,
        };
        if let Some(id) = selection {
            let or_none = |value: &Option<String>| value.clone().unwrap_or_default();
            let (effort, profile) = (or_none(&listed.launch.effort), or_none(&listed.launch.profile));
            self.choose_launch_held(&id, None, &or_none(&listed.launch.model), Some(&effort), Some(&profile), listed.launch.mode).ok()?;
        }
        let covered = |op: &Op| match op { Op::Dispatch(_) => true, Op::Delegate(d) => d.checkpoint.is_none(), _ => false };
        let pending = {
            let mut slot = self.pending.lock().unwrap();
            let ready = match slot.as_ref()? {
                Pending::LaunchApproval(_, inner) => matches!(&**inner, Pending::Op { op, .. } if covered(op)),
                Pending::Op { op, .. } => covered(op),
                _ => false,
            };
            if !ready || !slot.as_ref()?.danger().is_empty() || self.stop.load(Ordering::SeqCst) { return None; }
            slot.take()?
        };
        self.note_closed("el usuario la confirmó en la lista de la primera y se ejecutó", &pending);
        let mut ran = false;
        let said = self.run_pending(pending, None, crate::collector::now_ms(), &mut ran);
        Some((said, ran))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_to_add_is_the_end_when_the_user_asked_for_that_and_a_step_otherwise() {
        let add = Op::AddRoot { path: "C:/x".into() };
        for asked in ["añade C:/x a tus carpetas", "agrega esa carpeta", "guarda C:/x como raíz"] { assert!(!is_means(&add, asked), "{asked}"); }
        for asked in ["¿qué hace el proyecto de C:/x?", "mira cómo va la app"] { assert!(is_means(&add, asked), "{asked}"); }
    }

    #[test]
    fn a_turn_with_no_answer_is_told_from_one_that_has_it() {
        for cut in ["No pude pensar ahora: sin conexión.", "Me detuve porque las llamadas se repetían sin progreso.\n\n### Avance", "Llegué al límite de pasos antes de concluir."] { assert!(stopped_short(cut), "{cut}"); }
        for answer in ["Listo: x vale 42.", "El agente dijo «No pude pensar ahora»."] { assert!(!stopped_short(answer), "{answer}"); }
    }
}
