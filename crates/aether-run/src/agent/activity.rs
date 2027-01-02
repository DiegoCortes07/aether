//! Bounded Codex activity is observational only, not an execution receipt.
use serde::{Deserialize, Serialize};

pub const MAX_EVENTS: usize = 32;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub seq: u64,
    pub at_ms: u64,
    pub state: String,
    pub reason: Option<String>,
    pub exit_code: Option<i32>,
}

pub fn valid_state(state: &str, reason: Option<&str>, code: Option<i32>) -> bool {
    matches!((state, reason, code),
        ("accepted" | "running" | "attended" | "stopping", None, None)
        | ("waiting", Some("quota"), Some(1..=255))
        | ("suspended", Some("quota_checkpoint"), Some(1..=255))
        | ("ended", Some("completed"), Some(0))
        | ("ended", Some("agent_failed"), None | Some(1..=255))
        | ("ended", Some("permit_elapsed"), None)
        | ("ended", Some("cancelled"), None)
        | ("ended", Some("quota_stopped_by_user"), Some(1..=255)))
}

fn follows(previous: &Event, current: &Event, complete: bool) -> bool {
    if previous.at_ms > current.at_ms { return false; }
    match (previous.state.as_str(), current.state.as_str(), current.reason.as_deref()) {
        ("accepted", "running", _) | ("accepted", "ended", Some("cancelled")) => true,
        ("accepted", "ended", Some("agent_failed" | "permit_elapsed")) if current.exit_code.is_none() => true,
        ("running", "waiting" | "stopping" | "attended", _) => true,
        ("ended", "attended", _) => previous.reason.as_deref() == Some("completed"),
        ("attended", "stopping", _) | ("attended", "ended", Some("completed" | "agent_failed" | "permit_elapsed")) => true,
        ("running", "ended", Some("agent_failed" | "completed" | "permit_elapsed")) => true,
        ("waiting", "ended", Some("quota_stopped_by_user"))
        | ("waiting", "suspended", Some("quota_checkpoint")) => previous.exit_code == current.exit_code,
        ("stopping", "ended", Some("cancelled")) => true,
        // Missing sidecar writes can skip intermediate transitions, never
        // resurrect the agent or permit a different outcome after a stop.
        ("accepted", "waiting" | "stopping" | "ended" | "suspended", _)
        | ("running", "ended" | "suspended", _) => !complete,
        _ => false,
    }
}

/// Validate a whole prefix, not an unanchored suffix. The PC requests the
/// small full history to detect changed or missing previously observed events.
pub fn valid_history(events: &[Event], complete: bool) -> bool {
    events.len() <= MAX_EVENTS
        && (!complete || events.first().is_some_and(|event| event.state == "accepted"))
        && events.iter().enumerate().all(|(index, event)| {
            event.seq == index as u64 + 1 && event.at_ms > 0
                && valid_state(&event.state, event.reason.as_deref(), event.exit_code)
                && (index == 0 || follows(&events[index - 1], event, complete))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: u64, state: &str, reason: Option<&str>, code: Option<i32>) -> Event {
        Event { seq, at_ms: seq * 100, state: state.into(), reason: reason.map(str::to_owned), exit_code: code }
    }

    #[test]
    fn consecutive_history_cannot_skip_running_or_resume_after_quota() {
        let accepted = event(1, "accepted", None, None);
        let running = event(2, "running", None, None);
        let quota = event(3, "waiting", Some("quota"), Some(1));
        let end = event(4, "ended", Some("quota_stopped_by_user"), Some(1));
        let mut all = [accepted, running, quota, end];
        assert!(valid_history(&all, true));
        for other in [event(4, "running", None, None), event(4, "ended", Some("completed"), Some(0)),
                      event(4, "ended", Some("quota_stopped_by_user"), Some(2))] {
            all[3] = other;
            assert!(!valid_history(&all, true));
            assert!(!valid_history(&all, false));
        }
        let skipped = [all[0].clone(), event(2, "waiting", Some("quota"), Some(1))];
        assert!(!valid_history(&skipped, true));
        assert!(valid_history(&skipped, false));
    }

    #[test]
    fn failed_before_spawn_has_no_process_exit_or_running_event() {
        let accepted = event(1, "accepted", None, None);
        assert!(valid_history(&[accepted.clone(), event(2, "ended", Some("agent_failed"), None)], true));
        assert!(!valid_history(&[accepted.clone(), event(2, "ended", Some("agent_failed"), Some(1))], true));
        assert!(!valid_history(&[accepted, event(2, "ended", Some("completed"), Some(0))], true));
    }

    #[test]
    fn a_checkpoint_preserves_the_quota_exit_and_never_resumes_an_attempt() {
        let mut events = vec![
            event(1, "accepted", None, None),
            event(2, "running", None, None),
            event(3, "waiting", Some("quota"), Some(73)),
            event(4, "suspended", Some("quota_checkpoint"), Some(73)),
        ];
        assert!(valid_history(&events, true));
        events.push(event(5, "running", None, None));
        assert!(!valid_history(&events, false));
        events.truncate(4);
        for code in [None, Some(0), Some(1), Some(256)] {
            events[3].exit_code = code;
            assert!(!valid_history(&events, true));
        }
        events[2] = event(3, "suspended", Some("quota_checkpoint"), Some(73));
        assert!(!valid_history(&events[..3], true));
        assert!(!valid_state("ended", Some("quota_checkpoint"), Some(73)));
    }

    #[test]
    fn reject_gaps_invalid_shapes_and_backwards_clocks_but_allow_early_cancel() {
        let accepted = event(1, "accepted", None, None);
        let cancelled = event(2, "ended", Some("cancelled"), None);
        assert!(valid_history(&[accepted.clone(),cancelled.clone()], true));
        let mut older = cancelled;
        older.at_ms = 1;
        for bad in [event(3,"running",None,None), event(2,"waiting",Some("quota"),Some(-1)),
                    event(2,"ended",Some("other"),None), older] {
            assert!(!valid_history(&[accepted.clone(),bad], false));
        }
        assert!(!valid_history(&[], true));
        assert!(valid_history(&[], false));
    }
}

#[test]
fn attended_visits_require_a_running_or_successful_predecessor() {
    let event = |seq, state: &str, reason: Option<&str>, exit_code| Event {
        seq, at_ms: seq, state: state.into(), reason: reason.map(String::from), exit_code,
    };
    let accepted = event(1, "accepted", None, None);
    let running = event(2, "running", None, None);
    let visit = event(3, "attended", None, None);
    let done = event(4, "ended", Some("completed"), Some(0));
    assert!(valid_history(&[accepted.clone(),running.clone(),visit.clone(),done,
        event(5,"attended",None,None),event(6,"stopping",None,None),event(7,"ended",Some("cancelled"),None)], true));
    for reason in ["cancelled", "agent_failed", "permit_elapsed"] {
        assert!(!valid_history(&[accepted.clone(),running.clone(),event(3,"ended",Some(reason),None),
            event(4,"attended",None,None)], false));
    }
}

#[test]
fn permit_elapsed_closes_active_and_attended_runs_without_exit_code_or_reopen() {
    let event = |seq, state: &str, reason: Option<&str>, exit_code| Event {
        seq, at_ms: seq * 100, state: state.into(), reason: reason.map(String::from), exit_code,
    };
    let accepted = event(1, "accepted", None, None);
    let running = event(2, "running", None, None);
    let attended = event(3, "attended", None, None);
    assert!(valid_history(&[accepted.clone(), event(2, "ended", Some("permit_elapsed"), None)], true));
    assert!(valid_history(&[accepted.clone(), running.clone(), event(3, "ended", Some("permit_elapsed"), None)], true));
    assert!(valid_history(&[accepted.clone(), running.clone(), attended.clone(), event(4, "ended", Some("permit_elapsed"), None)], true));
    // Reopening a completed run into a terminal visit and timing out on the 4h permit is valid.
    let completed = event(3, "ended", Some("completed"), Some(0));
    assert!(valid_history(&[
        accepted.clone(), running.clone(), completed,
        event(4, "attended", None, None), event(5, "ended", Some("permit_elapsed"), None),
    ], true));
    // permit_elapsed must never carry an exit_code and never reopen or resume.
    assert!(!valid_state("ended", Some("permit_elapsed"), Some(0)));
    assert!(!valid_state("ended", Some("permit_elapsed"), Some(1)));
    assert!(!valid_history(&[
        accepted, running, event(3, "ended", Some("permit_elapsed"), None), event(4, "running", None, None),
    ], false));
}
