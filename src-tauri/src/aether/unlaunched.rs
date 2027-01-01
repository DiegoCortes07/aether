//! The launches of a request that did not start.
//!
//! A request can ask for several agents, and each one is its own call. The refusals of a turn are kept by tool, and a
//! security block is never something to go back to (`backlog.rs`), so a blocked mission used to vanish as soon as the
//! next one of its batch got its question (2026-12-24: three missions asked, the second blocked, two reported). Here each
//! one is kept by what it was for until it starts, the batch ends and the user reads it, or another message closes it.
//!
//! It authorizes nothing and calls nothing again: what is listed is only named, for the user and for the model.
use super::{backlog, batch, clean, processes, several, Aether, Call, ToolOutcome, LAUNCH_TOOLS};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

const WHY_CHARS: usize = 160;
/// Characters of the ledger note shared by the calls it names.
const NOTE_CHARS: usize = 700;
const SECURITY: &str = "Bloqueado por seguridad";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    No,
    /// In the reply being written.
    Now,
    /// In an earlier reply of the same batch.
    Before,
}

/// Where the call came from: in a turn the model may be correcting a launch it just read a refusal of; a queued call was
/// written before any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin { Turn, Queue }

#[derive(Clone, Debug)]
struct Unlaunched { call: Call, why: String, told: Told }

impl Unlaunched {
    fn blocked(&self) -> bool { self.why.starts_with(SECURITY) }

    fn reason(&self) -> &str { self.why.trim().trim_end_matches('.') }

    /// Whether `call` is this launch, made again.
    fn is(&self, call: &Call, origin: Origin) -> bool {
        match origin {
            Origin::Queue => self.call.tool == call.tool && self.call.args == call.args,
            // A refusal is often about the folder itself, so the corrected call may name another one.
            Origin::Turn => several::same_launch(&self.call, call, !self.blocked()),
        }
    }
}

#[derive(Default)]
pub(super) struct State(Mutex<Vec<Unlaunched>>, AtomicBool);

/// What hands work to an agent, new or already there.
const HANDS_OVER: [&str; 8] = [super::orders::chat::START, "start_agent", "dispatch_mission", "dispatch_pipeline", "workbench_start", "resume_agent", "message_agent", "ask_mission_agent"];

impl State {
    fn list(&self) -> MutexGuard<'_, Vec<Unlaunched>> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }

    fn keep(&self, call: &Call, why: &str, told: Told, origin: Origin) {
        let mut list = self.list();
        list.retain(|old| !old.is(call, origin));
        list.push(Unlaunched { call: call.clone(), why: clean(why, WHY_CHARS), told });
    }
}

/// What people know a launch by: the mission's own name, or the program and its folder.
fn name(call: &Call) -> String {
    let slug = clean(&call.text("slug"), 60);
    if !slug.is_empty() { return slug; }
    let path = ["repo", "folder"].iter().map(|key| call.text(key)).find(|path| !path.is_empty()).unwrap_or_default();
    let place = clean(path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(""), 40);
    let program = clean(&call.text("program"), 30);
    match (program.is_empty(), place.is_empty()) {
        (false, false) => format!("{program} en {place}"),
        (false, true) => program,
        (true, false) => place,
        (true, true) => clean(&call.tool, 40),
    }
}

/// A call as a refusal names it: a launch, with what it was for, since a batch has several of the same tool.
pub(super) fn label(call: &Call) -> String {
    let tool = clean(&call.tool, 40);
    if LAUNCH_TOOLS.contains(&call.tool.as_str()) { format!("{tool} «{}»", name(call)) } else { tool }
}

/// «, «endpool-ganar»»: which mission a question of the queue is about, when it has a name of its own.
pub(super) fn of_mission(call: &Call) -> String {
    if call.tool == "dispatch_mission" && !call.text("slug").is_empty() { format!(", «{}»", name(call)) } else { String::new() }
}

impl Aether {
    /// Whether `request` is only for agents and none of them has its work yet.
    pub(super) fn awaits_agent(&self, request: &str) -> bool {
        !self.unlaunched.1.load(Ordering::SeqCst) && processes::only_for_agents(request)
    }

    /// An agent got what the last message of the user asked for.
    pub(super) fn handed_over(&self, call: &Call) {
        let hands = |call: &Call| HANDS_OVER.contains(&call.tool.as_str());
        if hands(call) || (call.tool == batch::TOOL && batch::calls(call).is_ok_and(|calls| calls.iter().any(hands))) { self.unlaunched.1.store(true, Ordering::SeqCst); }
    }

    /// The user wrote: an agent of an earlier request is not the one of this one.
    pub(super) fn nothing_handed_over(&self) { self.unlaunched.1.store(false, Ordering::SeqCst); }

    /// What came of a launch call: refused, it is kept; asked or done, what was kept of it is behind it.
    pub(super) fn track_launch(&self, call: &Call, outcome: &ToolOutcome, origin: Origin) {
        if matches!(outcome, ToolOutcome::Result(text) if !text.starts_with("refused:") && !text.starts_with("failed:")) { self.handed_over(call); }
        if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return; }
        let refused = match outcome { ToolOutcome::Result(text) => super::refusal::why(text), ToolOutcome::Ask(_) => None };
        match refused {
            // The queue says each refusal as it happens.
            Some(why) => self.unlaunched.keep(call, why, if origin == Origin::Queue { Told::Now } else { Told::No }, origin),
            None => self.unlaunched.list().retain(|old| !old.is(call, origin)),
        }
    }

    /// A launch the user confirmed and that failed; `reply` already told them why.
    pub(super) fn launch_failed(&self, call: &Call, reply: &str) {
        if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return; }
        let why = reply.strip_prefix("No pude hacerlo: ").unwrap_or(reply).lines().next().unwrap_or_default();
        self.unlaunched.keep(call, why, Told::Now, Origin::Queue);
    }

    /// The turn ends on the question of `asking`: the launches it left refused, for the user to read before it. A refusal
    /// that another action may lift (the folder to add first) stays with the backlog, which goes back to it.
    pub(super) fn unlaunched_before(&self, asking: &Call) -> Option<String> {
        let launch = LAUNCH_TOOLS.contains(&asking.tool.as_str());
        let mut list = self.unlaunched.list();
        list.retain(|item| item.told != Told::No || item.blocked() || launch);
        let lines: Vec<String> = list.iter_mut().filter(|item| item.told == Told::No).map(|item| {
            item.told = Told::Now;
            format!("No se ejecutó: {} — {}.", label(&item.call), item.reason())
        }).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Adds to `unrun`, which keeps the last refusal of each tool, the other launches this turn left refused. Said
    /// together, each one goes by its name.
    pub(super) fn add_unlaunched(&self, unrun: &mut Vec<(String, String)>) {
        let list = self.unlaunched.list();
        let mut besides: Vec<(String, String)> = Vec::new();
        let mut known: Vec<(usize, String)> = Vec::new();
        for item in list.iter().rev().filter(|item| item.told == Told::No) {
            let at = unrun.iter().enumerate().position(|(at, (tool, why))| *tool == item.call.tool && *why == item.why && known.iter().all(|(taken, _)| *taken != at));
            match at {
                Some(at) => known.push((at, label(&item.call))),
                None => besides.insert(0, (label(&item.call), item.why.clone())),
            }
        }
        if besides.len() + known.len() > 1 {
            for (at, name) in known { unrun[at].0 = name; }
        }
        unrun.extend(besides);
    }

    /// The user answers a question: what the replies before it told is told again when the batch ends.
    pub(super) fn unlaunched_answering(&self) {
        for item in self.unlaunched.list().iter_mut().filter(|item| item.told == Told::Now) { item.told = Told::Before; }
    }

    /// With no question left open the batch is over: what earlier replies said did not start, to close this one with.
    pub(super) fn unlaunched_at_the_end(&self) -> Option<String> {
        if self.pending.lock().unwrap().is_some() && !self.question_is_beside() { return None; }
        let lines: Vec<String> = self.unlaunched.list().iter().filter(|item| item.told == Told::Before)
            .map(|item| format!("- «{}» — {}.", name(&item.call), item.reason())).collect();
        // The last question of a batch may have had no backlog behind it to take them out of the pending list.
        if !self.unlaunched.list().is_empty() { self.publish_tasks(Vec::new()); }
        self.set_unlaunched_aside();
        (!lines.is_empty()).then(|| format!("Falta por lanzar:\n{}\n\nDime si quieres que lo prepare de nuevo; te pediré confirmación antes de iniciarlo.", lines.join("\n")))
    }

    /// Nothing waits for them any more: they are noted for the model's next prompt, which offers them only if asked.
    pub(super) fn set_unlaunched_aside(&self) {
        let list = std::mem::take(&mut *self.unlaunched.list());
        if list.is_empty() { return; }
        let each = (NOTE_CHARS / list.len()).max(80);
        let items: Vec<String> = list.iter().map(|item| format!("{} ({}): {}", label(&item.call), item.reason(), backlog::call_text(&item.call, each))).collect();
        self.ledger.note(&format!("siguen SIN lanzar; dilo si el usuario pregunta por sus agentes, propónlas otra vez solo si lo pide y nunca para esquivar un bloqueo de seguridad: {}", items.join("; ")));
    }

    /// Forgets them in silence: «parar todo», `forget`, a new conversation.
    pub(super) fn drop_unlaunched(&self) { self.unlaunched.list().clear(); }

    /// `labels` and, after them, the launches that did not start: they stay in sight until the batch ends.
    pub(super) fn with_unlaunched(&self, mut labels: Vec<String>) -> Vec<String> {
        labels.extend(self.unlaunched.list().iter().filter(|item| item.told != Told::No).map(|item| {
            format!("Sin lanzar «{}»: {}", name(&item.call), if item.blocked() { SECURITY } else { item.reason() })
        }));
        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(program: &str, folder: &str, slug: &str, task: &str) -> Call {
        let tool = if slug.is_empty() { "start_agent" } else { "dispatch_mission" };
        Call { tool: tool.into(), args: serde_json::json!({"program": program, "folder": folder, "slug": slug, "task": task}) }
    }

    #[test]
    fn a_launch_is_known_again_by_its_name_or_by_its_program_folder_and_brief() {
        let same = several::same_launch;
        let (blocked, reworded) = ("mejora la demo para jueces con contraseña y publica el resultado", "mejora la demo para jueces y deja el resultado");
        assert!(same(&start("claude", "C:/a", "x", blocked), &start("claude", "C:/a", "x", "otra cosa"), false), "the same name");
        assert!(same(&start("claude", "C:/a", "x", blocked), &start("claude", "C:\\A\\", "x-2", reworded), false), "renamed, with much the same brief");
        assert!(same(&start("claude", "C:/a", "", blocked), &start("claude", "C:/a", "", reworded), false));
        for (other, what) in [
            (start("claude", "C:/b", "x", blocked), "another repository"),
            (start("claude", "C:/a", "y", "ordena los imports del módulo principal"), "another mission there"),
        ] { assert!(!same(&start("claude", "C:/a", "x", blocked), &other, false), "{what}"); }
        assert!(!same(&start("claude", "C:/a", "x", blocked), &start("claude", "C:/a", "y", blocked), false), "a blocked brief left as it was is another mission, not its correction");
        assert!(!same(&start("claude", "C:/a", "", blocked), &start("codex", "C:/a", "", blocked), false), "another program");
        // The refusal was about the folder: the corrected call names another one.
        assert!(same(&start("claude", "C:/mal", "", blocked), &start("claude", "C:/a", "", blocked), true));
        assert!(!same(&start("claude", "C:/mal", "x", blocked), &start("claude", "C:/a", "y", blocked), true), "two missions with a name each");
    }

    #[test]
    fn a_launch_is_named_as_people_know_it() {
        assert_eq!(label(&start("claude", "C:\\repos\\calc\\", "", "x")), "start_agent «claude en calc»");
        assert_eq!(label(&start("claude", "C:/repos/calc", "suma", "x")), "dispatch_mission «suma»");
        assert_eq!(label(&Call { tool: "stop_agent".into(), args: serde_json::json!({"target": "t-1"}) }), "stop_agent");
        assert_eq!(of_mission(&start("claude", "C:/a", "", "x")), "");
    }
}
