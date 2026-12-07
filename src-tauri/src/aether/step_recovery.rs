//! Bounded, process-local recovery policy. Only recipe names and keyed fingerprints are kept, never tool output or approvals.
use super::{Call, CodeTarget, TurnTarget, READ_ONLY_TOOLS};
use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub(super) const NAMED_STEPS: usize = 3;
pub(super) const FINAL_SLOT: &str = "[Radar: final step. Reply with say, or propose at most one of dispatch_mission, start_agent, message_agent if the user asked for it. No other call will run, and a proposal is not approval or execution.]\n";
pub(super) const REPEAT_REFUSAL: &str = "esa acción ya se ejecutó para la misma petición; no la repetí";
const MAX_AGE: Duration = Duration::from_secs(120);
const RECIPES: &[&str] = &["read_file", "list_dir", "search", "git_status", "list_workspaces", "verification_status"];

pub(super) fn final_action(tool: &str) -> bool {
    matches!(tool, "dispatch_mission" | "start_agent" | "message_agent")
}

fn fingerprint(input: impl std::hash::Hash) -> u64 {
    static HASH: OnceLock<RandomState> = OnceLock::new();
    HASH.get_or_init(RandomState::new).hash_one(input)
}

pub(super) struct Plan {
    scope: u64,
    started: Instant,
    recipes: Vec<&'static str>,
    effects: Vec<u64>,
    prior_effects: usize,
    proposed: Option<(u64, u64)>,
}

impl Plan {
    pub(super) fn new(conversation: Option<String>, session: Option<&str>, profile: Option<&str>, user: &str, target: &TurnTarget) -> Self {
        let destination = match &target.target {
            CodeTarget::Resolved { target, actor, .. } => fingerprint((0, target, actor.as_ref().map(|focus| (&focus.source, &focus.session_id, &focus.actor)))),
            CodeTarget::Ambiguous { candidates, reason } => fingerprint((1, candidates, reason)),
            CodeTarget::Unresolved => 2,
        };
        Self {
            scope: fingerprint((conversation, session, profile, user, destination)),
            started: Instant::now(),
            recipes: Vec::new(),
            effects: Vec::new(),
            prior_effects: 0,
            proposed: None,
        }
    }

    pub(super) fn resume(&mut self, previous: Self) -> bool {
        if previous.started.elapsed() > MAX_AGE || previous.scope != self.scope
            || (previous.recipes.is_empty() && previous.effects.is_empty())
        {
            return false;
        }
        self.started = previous.started;
        self.recipes = previous.recipes;
        self.effects = previous.effects;
        self.prior_effects = self.effects.len();
        true
    }

    pub(super) fn remember_read(&mut self, tool: &str, result: &str) {
        if result.starts_with("refused: ") || (tool == "verification_status"
            && !result.contains("\"state\":\"verification_receipts\"")) { return; }
        if let Some(&name) = RECIPES.iter().find(|&&name| name == tool && !self.recipes.contains(&name)) {
            self.recipes.push(name);
        }
    }

    pub(super) fn effect(call: &Call) -> Option<u64> {
        (!READ_ONLY_TOOLS.contains(&call.tool.as_str())).then(|| fingerprint((&call.tool, call.args.to_string())))
    }

    pub(super) fn already_ran(&self, effect: u64) -> bool {
        self.effects[..self.prior_effects].contains(&effect)
    }

    pub(super) fn has_prior_effects(&self) -> bool { self.prior_effects != 0 }

    pub(super) fn record_effect(&mut self, effect: u64) {
        if !self.effects.contains(&effect) { self.effects.push(effect); }
    }

    pub(super) fn propose(&mut self, effect: u64, question: &str) {
        self.proposed = Some((effect, fingerprint(question)));
    }

    pub(super) fn resolve(&mut self, question: Option<&str>, ran: bool) {
        if let Some((effect, identity)) = self.proposed.take() {
            if ran && question.is_some_and(|question| fingerprint(question) == identity) {
                self.record_effect(effect);
            }
        }
    }

    pub(super) fn prompt(&self) -> String {
        let reads = if self.recipes.is_empty() { String::new() } else {
            format!("Resume the previous read-only plan: {}. Refresh the evidence you need. ", self.recipes.join(", "))
        };
        format!("[Radar: repeated request. {reads}Do not replay completed actions. Any new proposal is subject to the usual guards.]\n")
    }
}
