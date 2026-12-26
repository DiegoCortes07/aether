//! What the running turn is at, only as the engine announced it: the calls that have not ended and the parts of a long
//! action. It is live: a call that ended is an entry of the log, and a part leaves nothing behind.
use crate::aether::stages::Stage;
use std::mem::discriminant;
use std::time::Instant;

/// A call of the model's that has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui::chat) struct Call {
    pub(in crate::tui::chat) tool: String,
    /// What it acts on (`AetherEvent::ToolStart`); empty when it names nothing.
    pub(in crate::tui::chat) hint: String,
    /// When it started, for an engine that says it.
    pub(super) at: Option<Instant>,
    /// It returned with no result of its own before (`Running::returned`).
    returned: bool,
}

impl Call {
    pub(in crate::tui::chat) fn secs(&self) -> u64 { self.at.map_or(0, |at| at.elapsed().as_secs()) }
}

#[derive(Debug, Default)]
pub(in crate::tui::chat) struct Running {
    /// Oldest first. More than one only while the first reads of a turn run at the same time.
    pub(in crate::tui::chat) calls: Vec<Call>,
    /// The parts of a long action, each with when it began. The last one is in course and the ones before went well: the
    /// engine only goes on to the next part after them.
    pub(in crate::tui::chat) stages: Vec<(Stage, Instant)>,
    /// The calls, by name and what they act on, whose result came in and whose return did not yet.
    told: Vec<(String, String)>,
}

impl Running {
    pub(in crate::tui::chat) fn is_empty(&self) -> bool { self.calls.is_empty() && self.stages.is_empty() }

    /// Nothing runs any more. Whether something did.
    pub(super) fn clear(&mut self) -> bool {
        let ran = !self.is_empty();
        self.calls.clear();
        self.stages.clear();
        self.told.clear();
        ran
    }

    /// A call starts. An engine that does not say when runs them one by one, and a start is then the end of the one before.
    pub(super) fn start(&mut self, tool: String, hint: String, at: Option<Instant>) {
        if at.is_none() { self.calls.clear(); }
        self.calls.push(Call { tool, hint, at, returned: false });
    }

    /// A part of a long action begins. The action is the whole, so nothing from before it is a part of it. One more of the
    /// same kind takes the row of the one before (agents that are written to one by one): how that one went is not known
    /// until the result says it.
    pub(super) fn begin(&mut self, stage: Stage, at: Instant) {
        if matches!(stage, Stage::Action { .. }) { self.stages.clear(); }
        if self.stages.last().is_some_and(|(last, _)| discriminant(last) == discriminant(&stage)) { self.stages.pop(); }
        self.stages.push((stage, at));
    }

    /// A call returned (`ConsoleMessage::ToolReturned`): whether that is how it ended, with no result before it. Every call
    /// returns, so the return of one whose result was told says nothing new, not even of another one just like it that
    /// still runs.
    pub(super) fn returned(&mut self, tool: &str, hint: &str) -> bool {
        if let Some(at) = self.told.iter().position(|(name, acts_on)| name == tool && acts_on == hint) {
            self.told.remove(at);
            return false;
        }
        let Some(call) = self.calls.iter_mut().find(|call| call.tool == tool && call.hint == hint) else { return false };
        call.returned = true;
        true
    }

    /// A result of `tool` came in. `call` is what the call, or the approved action, that it is of acts on; none when the
    /// engine says no such thing, as it does of what goes on in the background. What it ends runs no more; the return is
    /// when that began.
    pub(super) fn end(&mut self, tool: &str, call: Option<&str>) -> Option<Instant> {
        let ended = self.which(tool, call).map(|at| self.calls.remove(at));
        if let Some(ended) = ended.as_ref().filter(|ended| call.is_some() && !ended.returned) { self.told.push((ended.tool.clone(), ended.hint.clone())); }
        // Only the console tells the parts, and it also says whose a result is.
        let part = call.and_then(|_| self.stages.iter().rposition(|(stage, _)| stage.ends_with(tool)));
        let began = part.map(|at| self.stages[at].1);
        if call.is_some() {
            // The parts before it are over too. The action they are of is not, until its own result.
            let acting = matches!(self.stages.first(), Some((Stage::Action { .. }, _)));
            self.stages.truncate(usize::from(acting && part != Some(0)));
        }
        began.or_else(|| ended?.at)
    }

    /// The running call a result is of: by its name and what it acts on, or by what it acts on alone when only one does (a
    /// message to an agent reports itself as what was typed). A doubtful one ends none: the return of its call says it
    /// (`ConsoleMessage::ToolReturned`). An engine that says nothing of that runs them one by one: it is of that one.
    fn which(&self, tool: &str, call: Option<&str>) -> Option<usize> {
        let of = |same: &dyn Fn(&Call) -> bool| self.calls.iter().position(same);
        match call {
            Some(hint) => of(&|call| call.tool == tool && call.hint == hint).or_else(|| {
                let one = of(&|call| call.hint == hint)?;
                (!self.calls[one + 1..].iter().any(|call| call.hint == hint)).then_some(one)
            }),
            None => of(&|call| call.tool == tool || call.at.is_none()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn later(from: Instant, ms: u64) -> Instant { from + Duration::from_millis(ms) }

    fn names(running: &Running) -> Vec<&str> { running.calls.iter().map(|call| call.hint.as_str()).collect() }

    #[test]
    fn a_result_ends_only_its_own_call_of_the_ones_that_run_at_the_same_time() {
        let t = Instant::now();
        let mut running = Running::default();
        running.start("read_file".into(), "a.rs".into(), Some(t));
        running.start("read_file".into(), "b.rs".into(), Some(later(t, 5)));
        running.start("message_agent".into(), "t-gs1".into(), Some(later(t, 9)));
        assert_eq!(running.end("read_file", Some("b.rs")), Some(later(t, 5)));
        assert_eq!(names(&running), ["a.rs", "t-gs1"]);
        assert_eq!(running.end("term_write", Some("t-gs1")), Some(later(t, 9)), "sent under another name");
        // Of something in the background: it ends nothing, not even the only one there is.
        assert_eq!((running.end("term_spawn", None), names(&running)), (None, vec!["a.rs"]));
        // Two that name nothing: a result under another name may be of either.
        for tool in ["memory_status", "list_projects"] { running.start(tool.into(), String::new(), Some(later(t, 20))); }
        assert_eq!((running.end("mcp_bridge", Some("")), names(&running)), (None, vec!["a.rs", "", ""]));
        assert!(running.returned("read_file", "a.rs") && !running.returned("read_file", "b.rs"));
        assert!(running.clear() && running.is_empty() && !running.clear());
    }

    /// The first reads of a turn may ask git for the log of the same folder twice at once, for two reasons.
    #[test]
    fn two_equal_calls_at_once_are_two_and_the_return_of_one_does_not_end_the_other() {
        const LOG: &str = "log en aether";
        let t = Instant::now();
        let mut running = Running::default();
        for ms in [0, 5] { running.start("git".into(), LOG.into(), Some(later(t, ms))); }
        assert_eq!(running.end("git", Some(LOG)), Some(t));
        assert!(!running.returned("git", LOG), "its result was told");
        assert_eq!(names(&running), [LOG]);
        // The other one has no result of its own: its return is how it ended, once.
        assert!(running.returned("git", LOG));
        assert_eq!((running.end("git", Some(LOG)), running.is_empty()), (Some(later(t, 5)), true));
        assert!(!running.returned("git", LOG));
        // What a turn left untold is not of the next one.
        running.start("git".into(), LOG.into(), Some(t));
        running.end("git", Some(LOG));
        running.clear();
        running.start("git".into(), LOG.into(), Some(t));
        assert!(running.returned("git", LOG));
    }

    #[test]
    fn an_engine_that_does_not_say_when_a_call_starts_runs_them_one_by_one() {
        let mut running = Running::default();
        running.start("terminal_agents".into(), "t-gs1".into(), None);
        running.start("read_file".into(), "notas.md".into(), None);
        assert_eq!(names(&running), ["notas.md"]);
        assert_eq!(running.end("git_status", None), None, "the only one there is ends, and nobody knows how long it took");
        assert!(running.is_empty());
    }

    #[test]
    fn the_result_of_a_part_leaves_the_action_running_until_its_own() {
        let t = Instant::now();
        let mut running = Running::default();
        running.begin(Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() }, t);
        running.begin(Stage::Worktree("parser".into()), later(t, 10));
        running.begin(Stage::Terminal("Codex".into()), later(t, 900));
        assert_eq!((running.end("term_write", None), running.stages.len()), (None, 3), "typed to another agent, in the background");
        assert_eq!(running.end("term_spawn", Some("")), Some(later(t, 900)));
        assert!(matches!(running.stages.as_slice(), [(Stage::Action { .. }, _)]), "{running:?}");
        assert_eq!(running.end("aether_dispatch_mission", Some("")), Some(t));
        assert!(running.is_empty());
        // A launch that the user typed is a call: with it over there is nothing left.
        running.start("dispatch_mission".into(), "C:/x".into(), Some(t));
        running.begin(Stage::Worktree("parser".into()), later(t, 10));
        running.begin(Stage::Terminal("Codex".into()), later(t, 900));
        assert_eq!(running.end("term_spawn", Some("C:/x")), Some(later(t, 900)));
        assert!(running.is_empty());
    }

    #[test]
    fn one_more_of_the_same_kind_takes_the_row_of_the_one_before() {
        let t = Instant::now();
        let mut running = Running::default();
        let agent = |nth| Stage::Agent { label: format!("a{nth}"), stops: false, nth, of: 3 };
        running.begin(Stage::Action { tool: "aether_message_agents".into(), acts_on: String::new() }, t);
        for nth in 1..=3 { running.begin(agent(nth), later(t, nth as u64)); }
        assert_eq!(running.stages.iter().skip(1).map(|(stage, _)| stage.clone()).collect::<Vec<_>>(), [agent(3)]);
        // Another action starts over.
        running.begin(Stage::Action { tool: "term_spawn".into(), acts_on: "Codex".into() }, later(t, 9));
        assert_eq!(running.stages.len(), 1);
    }
}
