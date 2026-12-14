//! Local-only, observed state for the chat's live mission card.

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct MissionCard {
    pub id: String,
    /// Local terminal identity for navigation only; never rendered as user text.
    pub hosted: String,
    pub branch: Option<String>,
    /// The last complete worktree observation, not the cumulative mission diff.
    pub clean: Option<bool>,
    pub name: String,
    pub program: String,
    pub chosen_model: Option<String>,
    pub chosen_effort: Option<String>,
    pub observed_model: Option<String>,
    pub observed_effort: Option<String>,
    pub phase: Phase,
    pub started_ms: u64,
    pub age_at_ms: u64,
    pub subagents: Option<usize>,
    pub commits: Option<usize>,
    pub files: Option<usize>,
    pub waiting: bool,
    pub warning: Option<String>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Phase { Launched, Started, Working, Verifying, Ready }

impl MissionCard {
    pub(super) fn observe(&mut self, activity: &super::agents::Observed) {
        self.subagents = Some(activity.subagents.len());
        if activity.commands.iter().any(|c| c.running && c.command.as_deref().is_some_and(check_command)) {
            self.phase = Phase::Verifying;
        } else if !activity.open.is_empty() || self.phase == Phase::Verifying {
            self.phase = Phase::Working;
        }
    }
}

// Only a running check, never the prompt asking for one or a stale receipt.
fn check_command(command: &str) -> bool {
    let mut words = command.split_whitespace();
    match (words.next(), words.next()) {
        (Some("aether-worktrees"), Some("verify")) | (Some("cargo"), Some("test" | "check" | "clippy"))
        | (Some("npm"), Some("test")) => true,
        (Some("node"), Some("scripts/verify.mjs")) => matches!(words.next(), Some("quick" | "full")),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_requires_an_observed_running_check() {
        use crate::aether::agents::{Command, Observed};
        let mut card = MissionCard {
            id: "id".into(), hosted: "host".into(), branch: None, clean: None,
            name: "pruebas".into(), program: "codex".into(), chosen_model: None,
            chosen_effort: None, observed_model: None, observed_effort: None, phase: Phase::Working,
            started_ms: 0, age_at_ms: 0, subagents: None, commits: None, files: None, waiting: false, warning: None,
        };
        let mut activity = Observed { open: vec![], subagents: vec![], commands: vec![
            Command { command: Some("node scripts/verify.mjs quick".into()), ok: None, running: true },
        ] };
        card.observe(&activity);
        assert_eq!(card.phase, Phase::Verifying);
        assert_eq!(card.subagents, Some(0));
        activity.commands[0].running = false;
        card.observe(&activity);
        assert_eq!(card.phase, Phase::Working);
        assert!(!check_command("echo cargo test"));
    }
}
