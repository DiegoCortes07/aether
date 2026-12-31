//! Local-only, observed state for the chat's live mission card.
use super::agents::{launches_subagent, Activity, Observed, SubAgent};
use super::direct::deliver::Phase as Delivery;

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
    pub chosen_mode: Option<aether_run::agent::LaunchMode>,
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
    /// What its agent is at; `None` when nothing says it and once its result was told.
    pub doing: Option<Doing>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Phase { Launched, Started, Working, Verifying, Ready }

impl Phase {
    /// Continue an observed stage using only the bound terminal's own
    /// post-launch stream. Return the event time (not UI time) of the new
    /// evidence, if any. Old replay must not undo a later checkpoint.
    pub(crate) fn recovered(self, at: u64, row: Option<&crate::assistant::SessionRow>,
        stream: &[&crate::model::AgentEvent]) -> (Self, Option<u64>) {
        use crate::model::Kind;
        let saved = self.max(Self::Started);
        let Some(row) = row else { return (saved, None) };
        let evidence = stream.iter().rev().find(|e| e.ts > at && matches!(e.kind,
            Kind::Prompt | Kind::Message | Kind::Reasoning | Kind::ModelCall | Kind::ToolStart |
            Kind::ToolEnd | Kind::TurnEnd | Kind::PermissionRequest | Kind::PermissionResolved | Kind::Error)).map(|e| e.ts);
        if saved >= Self::Working && evidence.is_none() { return (saved, None); }
        if !matches!(row.state, "waiting-permission" | "waiting-answer") && !row.open_tools.is_empty() {
            let checking = row.open_tools.iter().any(|(_, tool, detail)| {
                super::agents::is_shell(tool) && detail.as_deref().is_some_and(check_command)
            }) || stream.iter().rev().filter(|e| e.kind == Kind::ToolStart).any(|e| {
                e.call_id.is_some() && row.open_tools.iter().any(|(id, _, _)| id == &e.call_id)
                    && super::agents::is_shell(e.tool.as_deref().unwrap_or(""))
                    && super::agents::activity_detail(e).as_deref().is_some_and(check_command)
            });
            if checking { return (Self::Verifying, evidence); }
        }
        if saved >= Self::Working || row.model.is_some() || stream.iter().any(|e| matches!(e.kind,
            Kind::Message | Kind::Reasoning | Kind::ModelCall | Kind::ToolStart | Kind::ToolEnd)) {
            (Self::Working, evidence)
        } else {
            (Self::Started, evidence)
        }
    }
}

/// What an agent is at, each from an observation: of the delivery of its task, or of its own events.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Doing {
    /// Its program opens: the task is typed once it is ready.
    Opening,
    /// The task is in its terminal and no call of it was seen yet.
    Given,
    /// It asked for the user's permission, in its terminal, and has none yet.
    Asks,
    Call(AgentCall),
}

/// A call of the agent or of one of its sub-agents.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct AgentCall {
    /// What the sub-agent that makes it was launched as, empty when nothing named it; `None` for the agent itself.
    pub by: Option<String>,
    pub tool: String,
    /// What it is about, short and masked: a command, a path, what is looked for.
    pub on: Option<String>,
    /// When it began or, once over, when it ended.
    pub ts: u64,
    pub over: bool,
    /// Its tool reported a failure.
    pub failed: bool,
}

/// Tools that only wait for sub-agents, besides the ones that launch them.
const WAITS: [&str; 3] = ["wait", "wait_agent", "spawn_agent"];

/// The call that says best what an agent is at: its own open one, unless that one only waits for its sub-agents, whose
/// newest open call says more. With nothing open, the last one it ended.
fn call_now(seen: &Observed) -> Option<AgentCall> {
    let of = |by: Option<String>, call: &Activity| AgentCall {
        by, tool: call.tool.clone(), on: call.detail.clone().filter(|on| !on.is_empty()), ts: call.ts, over: call.ended, failed: call.ok == Some(false),
    };
    let own = seen.at.as_ref();
    let waits = |tool: &str| launches_subagent(tool) || WAITS.iter().any(|wait| tool.eq_ignore_ascii_case(wait));
    let theirs = if own.is_none_or(|call| call.ended || waits(&call.tool)) { newest_open(&seen.subagents) } else { None };
    theirs.map(|(sub, call)| of(Some(sub.role.clone().unwrap_or_default()), call)).or_else(|| own.map(|call| of(None, call)))
}

/// The newest call open among `subagents` and the ones under them.
fn newest_open(subagents: &[SubAgent]) -> Option<(&SubAgent, &Activity)> {
    subagents.iter()
        .flat_map(|sub| sub.at.as_ref().filter(|call| !call.ended).map(|call| (sub, call)).into_iter().chain(newest_open(&sub.subagents)))
        .max_by_key(|(_, call)| call.ts)
}

impl MissionCard {
    /// Where its task is, until the agent shows what it does with it. A delivery that went wrong has a warning of its own.
    pub(super) fn delivered(&mut self, delivery: Option<Delivery>) {
        if matches!(self.doing, Some(Doing::Call(_))) { return; }
        self.doing = match delivery {
            Some(Delivery::Waiting) => Some(Doing::Opening),
            Some(Delivery::Sent) => Some(Doing::Given),
            Some(Delivery::Retryable | Delivery::PossiblyWritten) | None => None,
        };
    }

    /// When the call it says began or ended, while it says one.
    pub(crate) fn call_ms(&self) -> Option<u64> {
        match &self.doing {
            Some(Doing::Call(call)) if !self.waiting => Some(call.ts),
            _ => None,
        }
    }

    /// Whether it says a call that goes on.
    pub(super) fn mid_call(&self) -> bool { matches!(&self.doing, Some(Doing::Call(call)) if !call.over) }

    /// Its open call needs the user's permission: it did not begin, nor did the check it may be. Which call that is, by its
    /// time, for `allowed`.
    pub(super) fn asks(&mut self) -> Option<u64> {
        if self.phase == Phase::Verifying { self.phase = Phase::Working; }
        match self.doing.replace(Doing::Asks) {
            Some(Doing::Call(call)) if !call.over => Some(call.ts),
            _ => None,
        }
    }

    /// The call from `call` was still asking for permission at `until`: it began then, and not when it was asked for.
    pub(super) fn allowed(&mut self, call: u64, until: u64) {
        if let Some(Doing::Call(now)) = &mut self.doing {
            if !now.over && now.ts == call { now.ts = until; }
        }
    }

    /// Reads what its agent is at. A call from before `after` is part of a result that was already told.
    pub(super) fn observe(&mut self, activity: &Observed, after: u64) {
        // Whether it still asks is for whoever looks at its terminal to say again.
        if self.doing == Some(Doing::Asks) { self.doing = None; }
        if let Some(call) = call_now(activity).filter(|call| call.ts >= after) { self.doing = Some(Doing::Call(call)); }
        self.subagents = Some(activity.subagents.len());
        if activity.commands.iter().any(|c| c.running && c.command.as_deref().is_some_and(check_command))
            || activity.at.as_ref().is_some_and(|call| !call.ended && super::agents::is_shell(&call.tool)
                && call.detail.as_deref().is_some_and(check_command)) {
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
        use crate::aether::agents::Command;
        let mut card = card();
        let mut activity = Observed { open: vec![], at: None, subagents: vec![], commands: vec![
            Command { command: Some("node scripts/verify.mjs quick".into()), ok: None, running: true },
        ] };
        card.observe(&activity, 0);
        assert_eq!(card.phase, Phase::Verifying);
        assert_eq!(card.subagents, Some(0));
        activity.commands[0].running = false;
        card.observe(&activity, 0);
        assert_eq!(card.phase, Phase::Working);
        assert!(!check_command("echo cargo test"));
    }

    fn card() -> MissionCard {
        MissionCard {
            id: "id".into(), hosted: "host".into(), branch: None, clean: None,
            name: "pruebas".into(), program: "codex".into(), chosen_model: None,
            chosen_effort: None, chosen_mode: None, observed_model: None, observed_effort: None, phase: Phase::Working,
            started_ms: 0, age_at_ms: 0, subagents: None, commits: None, files: None, waiting: false, warning: None, doing: None,
        }
    }

    /// 2026-12-26: «quiero que […] el agente vaya mostrando un poco su proceso», also for what another agent does.
    #[test]
    fn a_card_says_where_its_task_is_and_then_the_call_its_agent_is_at() {
        let call = |tool: &str, on: &str, ts: u64, ok: Option<bool>| Activity { ts, tool: tool.into(), detail: Some(on.into()), ended: ok.is_some(), ok };
        let sub = |role: Option<&str>, at: Option<Activity>, subagents: Vec<SubAgent>| SubAgent {
            key: "s".into(), id: "s".into(), role: role.map(str::to_owned), model: None, state: "working", open: None, at, task: None, started_ms: None,
            ended_ms: None, last_ms: 0, files: vec![], commands: vec![], activity: vec![], messages: vec![], subagents,
        };
        let seen = |at: Option<Activity>, subagents: Vec<SubAgent>| Observed { open: vec![], at, commands: vec![], subagents };
        let said = |card: &MissionCard| match &card.doing {
            Some(Doing::Call(call)) => (call.by.clone(), call.tool.clone(), call.on.clone().unwrap_or_default(), call.ts, call.over, call.failed),
            other => panic!("{other:?}"),
        };
        let mut card = card();
        for (delivery, doing) in [
            (Some(Delivery::Waiting), Some(Doing::Opening)), (Some(Delivery::Sent), Some(Doing::Given)),
            (Some(Delivery::Retryable), None), (Some(Delivery::PossiblyWritten), None), (None, None),
        ] {
            card.delivered(delivery);
            assert_eq!(card.doing, doing, "{delivery:?}");
        }
        card.observe(&seen(None, vec![]), 0);
        assert_eq!((card.doing.clone(), card.call_ms()), (None, None), "nothing seen, nothing said");
        // Its own call, also with a sub-agent at work behind it.
        let explore = || sub(Some("Explore"), Some(call("Grep", "launch", 20, None)), vec![]);
        card.observe(&seen(Some(call("Bash", "cargo test", 10, None)), vec![explore()]), 0);
        assert_eq!(said(&card), (None, "Bash".into(), "cargo test".into(), 10, false, false));
        card.delivered(Some(Delivery::Sent));
        assert_eq!(card.call_ms(), Some(10), "the task is past: it works on it");
        // One that only waits for them gives way to the newest of theirs, however deep.
        let deep = sub(None, Some(call("Read", "a.rs", 15, None)), vec![sub(None, Some(call("Edit", "b.rs", 30, None)), vec![])]);
        for waits in ["Task", "wait"] {
            card.observe(&seen(Some(call(waits, "", 5, None)), vec![explore()]), 0);
            assert_eq!(said(&card), (Some("Explore".into()), "Grep".into(), "launch".into(), 20, false, false));
            card.observe(&seen(Some(call(waits, "", 5, None)), vec![explore(), deep.clone()]), 0);
            assert_eq!(said(&card), (Some(String::new()), "Edit".into(), "b.rs".into(), 30, false, false));
        }
        // With nothing open, the last one that ended; a sub-agent between two calls says nothing.
        let between = sub(Some("Plan"), Some(call("Read", "c.rs", 50, Some(true))), vec![]);
        card.observe(&seen(Some(call("Bash", "cargo test", 40, Some(false))), vec![between]), 0);
        assert_eq!(said(&card), (None, "Bash".into(), "cargo test".into(), 40, true, true));
        // What it did before its result was told is not news.
        card.doing = None;
        card.observe(&seen(Some(call("Bash", "git commit", 60, Some(true))), vec![]), 61);
        assert_eq!(card.doing, None);
        card.observe(&seen(Some(call("Read", "d.rs", 70, None)), vec![]), 61);
        assert_eq!(said(&card).1, "Read");
        // A permission it asked for is not said by itself again.
        card.doing = Some(Doing::Asks);
        assert_eq!(card.call_ms(), None);
        card.observe(&seen(None, vec![]), 61);
        assert_eq!(card.doing, None);
        card.observe(&seen(Some(call("Read", "d.rs", 70, None)), vec![]), 61);
        // While it asks for one its call did not begin, and neither did the check that call would be.
        card.phase = Phase::Verifying;
        assert!(card.mid_call());
        assert_eq!((card.asks(), card.phase, card.doing.clone()), (Some(70), Phase::Working, Some(Doing::Asks)));
        assert!(!card.mid_call());
        for (ts, began) in [(70, 95), (80, 80)] {
            card.observe(&seen(Some(call("Read", "d.rs", ts, None)), vec![]), 61);
            card.allowed(70, 95);
            assert_eq!(card.call_ms(), Some(began));
        }
        // It waits for the user: its clock has nothing to say.
        card.waiting = true;
        assert_eq!(card.call_ms(), None);
    }
}
