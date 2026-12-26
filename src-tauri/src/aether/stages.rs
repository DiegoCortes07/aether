//! What a long action is at, told to the chat while it runs, so that it shows a process and not only a clock. The code
//! that is about to do a part says so right before it does: nothing here is planned, timed or guessed. The next part, the
//! result or the end of the turn means that it is over, and it went well when another one follows. Only the console hears
//! of it; it is never saved nor sent to a model.
use super::{clean, ActingOn, Aether, ConsoleMessage, Op, Pending, ACTS_ON};
use crate::assistant::actions::{launch, ACTION_SPAWN};
use crate::persistence::autonomy_tools::{check_label, metadata_path};

/// A part of a call, or of what the user approved, that can take long enough to be seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// What the user approved, whole. It is no call of the model's, so nothing else says that it began. By the name its
    /// result will have, with what it acts on (empty when nothing names it).
    Action { tool: String, acts_on: String },
    /// The assignment of a delegated agent, saved where the agent reads it.
    Brief,
    /// The worktree of a mission, with its branch: its name.
    Worktree(String),
    /// An agent opening in a terminal of its own: its program.
    Terminal(String),
    /// One of several agents that are written to, or stopped, one after another: which one, and its place among them.
    Agent { label: String, stops: bool, nth: usize, of: usize },
    /// The changes of a mission, read by a model before they are integrated: the mission and the engine that reads them.
    Review { mission: String, engine: String },
    /// A question that goes to the web: its words and who looks for them.
    Web { query: String, provider: String },
    /// What that search found, for the provider to put in words.
    Results { provider: String, count: usize },
}

impl Stage {
    /// Whether the result of `tool` is the end of this part.
    pub(crate) fn ends_with(&self, tool: &str) -> bool {
        match self {
            Stage::Action { tool: acting, .. } => acting == tool,
            Stage::Terminal(_) => tool == ACTION_SPAWN,
            Stage::Web { .. } => tool == super::research::TOOL,
            _ => false,
        }
    }
}

/// The program that `action` opens, as a person knows it; nothing for any other action.
pub(super) fn opens(action: &str, payload: &str) -> Option<String> {
    (action == ACTION_SPAWN).then(|| clean(launch::label(payload), 40))
}

/// What one of AETHER's own operations acts on, only from the words that are safe on any row: a file inside its project
/// or an allowed program.
fn acts_on(op: &Op) -> Option<String> {
    match op {
        Op::Edit(edit) => metadata_path(&edit.project, &edit.rel_path).ok(),
        Op::Run(run) => check_label(&run.command).ok(),
        _ => None,
    }
}

impl Aether {
    /// Tells that what the user approved begins. What it returns is kept while it runs. Nothing is told of what goes on in
    /// the background: that has a row of its own, and it outlives the turn.
    pub(super) fn acting(&self, pending: &Pending) -> Option<ActingOn> {
        let (tool, acts_on) = match pending {
            Pending::Action { proposal, .. } => (proposal.action.as_str(), opens(&proposal.action, &proposal.payload)),
            Pending::Op { op, .. } if !op.runs_in_background() => (op.kind(), acts_on(op)),
            _ => return None,
        };
        let acts_on = acts_on.unwrap_or_default();
        let acting = ActingOn::new(&acts_on);
        self.stage(Stage::Action { tool: clean(tool, 40), acts_on });
        Some(acting)
    }

    /// Tells the part that this thread is about to do. Only of a call or an action of the turn: the agents that a chain of
    /// missions launches in the background go through the same code, and they are no part of what is on the screen.
    pub(super) fn stage(&self, stage: Stage) {
        if ACTS_ON.with_borrow(Option::is_none) { return; }
        self.emit_console_block(|| ConsoleMessage::Stage { stage, at: std::time::Instant::now() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_ends_with_the_result_that_reports_it_and_with_no_other() {
        let action = Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() };
        assert!(action.ends_with("aether_dispatch_mission") && !action.ends_with("term_spawn"));
        assert!(Stage::Terminal("Codex".into()).ends_with("term_spawn"));
        assert!(Stage::Web { query: "eclipses".into(), provider: "Codex".into() }.ends_with("web_search"));
        for silent in [Stage::Brief, Stage::Worktree("parser".into()), Stage::Results { provider: "Codex".into(), count: 3 }] {
            assert!(!["aether_dispatch_mission", "term_spawn", "web_search"].iter().any(|tool| silent.ends_with(tool)), "{silent:?}");
        }
    }

    #[test]
    fn only_a_start_says_the_program_it_opens() {
        assert_eq!(opens("term_spawn", "claude").as_deref(), Some("Claude Code"));
        assert_eq!(opens("term_spawn", "agy").as_deref(), Some("Antigravity CLI"));
        assert_eq!(opens("term_write", "claude"), None, "what is typed to an agent is never shown");
    }
}
