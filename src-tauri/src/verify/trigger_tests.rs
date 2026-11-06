use super::trigger::*;
use super::*;
use crate::model::{Agent, Kind};
use std::sync::Arc;

const T0: u64 = 10_000_000;
const PROJECT: &str = "C:\\work\\proj";

fn on() -> Enabled { Arc::new(|_| true) }
fn trigger() -> Trigger { Trigger::new(on()) }

fn ev(agent: Agent, session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(agent, session, ts, kind);
    e.project = Some(PROJECT.into());
    e
}

fn tool(agent: Agent, session: &str, ts: u64) -> AgentEvent {
    let mut e = ev(agent, session, ts, Kind::ToolStart);
    e.tool = Some("Edit".into());
    e
}

/// A whole turn: it starts, edits, ends. Returns the time of the end.
fn turn(t: &mut Trigger, agent: Agent, session: &str, start: u64) -> u64 {
    let end = start + 2_000;
    t.on_event(&ev(agent, session, start, Kind::Prompt), start);
    t.on_event(&tool(agent, session, start + 1_000), start + 1_000);
    t.on_event(&ev(agent, session, end, Kind::TurnEnd), end);
    end
}

fn fire(agent: Agent, session: &str, ts: u64) -> Fire {
    Fire { session_id: session.into(), agent, project: PROJECT.into(), turn_end_ts: ts }
}

// ---- one fire for the end of a turn of each harness -----------------------------------------------------------

#[test]
fn every_harness_turn_end_fires_exactly_once_after_the_debounce() {
    // Claude `Stop`, Codex `task_complete` and `turn_aborted`, OpenCode idle, AGY final answer, Pi `stop` and `aborted`:
    // all of them reach the app as a root `TurnEnd` of their agent (Pi sessions are labelled by their provider).
    let flows: [(&str, Agent, Option<&str>); 7] = [
        ("claude stop", Agent::Claude, None),
        ("codex task_complete", Agent::Codex, None),
        ("codex turn_aborted", Agent::Codex, None),
        ("opencode idle", Agent::Opencode, None),
        ("agy final answer", Agent::Agy, None),
        ("pi stop", Agent::Deepseek, Some("gentle-shell")),
        ("pi aborted", Agent::Claude, Some("gentle-shell")),
    ];
    for (name, agent, source) in flows {
        let mut t = trigger();
        let session = format!("s-{name}");
        t.on_event(&{ let mut e = ev(agent, &session, T0, Kind::Prompt); e.source = source.map(str::to_owned); e }, T0);
        t.on_event(&tool(agent, &session, T0 + 1_000), T0 + 1_000);
        let mut end = ev(agent, &session, T0 + 2_000, Kind::TurnEnd);
        end.source = source.map(str::to_owned);
        t.on_event(&end, T0 + 2_000);
        assert!(t.due(T0 + 2_000 + DEBOUNCE_MS - 1).is_empty(), "{name}: not before the debounce");
        assert_eq!(t.due(T0 + 2_000 + DEBOUNCE_MS), vec![fire(agent, &session, T0 + 2_000)], "{name}: exactly once");
        assert!(t.due(T0 + 2_000 + 10 * DEBOUNCE_MS).is_empty(), "{name}: never twice");
        assert_eq!(t.len(), 0, "{name}");
    }
}

#[test]
fn sub_agents_and_child_sessions_never_fire() {
    for (actor, actor_id, parent) in [(Some("Explore"), None, None), (None, Some("a1"), None), (None, None, Some("parent")), (Some("Explore"), Some("a1"), Some("parent"))] {
        let mut t = trigger();
        let mut end = ev(Agent::Claude, "s1", T0, Kind::TurnEnd);
        end.actor = actor.map(str::to_owned);
        end.actor_id = actor_id.map(str::to_owned);
        end.parent_session_id = parent.map(str::to_owned);
        t.on_event(&end, T0);
        assert!(t.due(T0 + 10 * DEBOUNCE_MS).is_empty(), "{actor:?} {actor_id:?} {parent:?}");
        assert_eq!(t.len(), 0);
    }
}

// ---- resuming cancels ------------------------------------------------------------------------------------------

#[test]
fn work_after_the_turn_end_cancels_the_fire_and_a_mere_transcript_line_does_not() {
    for (name, kind, cancels) in [
        ("prompt", Kind::Prompt, true),
        ("tool start", Kind::ToolStart, true),
        ("sub-agent start", Kind::SubagentStart, true),
        ("permission request", Kind::PermissionRequest, true),
        ("message", Kind::Message, false),
        ("model call", Kind::ModelCall, false),
        ("observation", Kind::Observation, false),
        ("tool end", Kind::ToolEnd, false),
        ("session end", Kind::SessionEnd, false),
        ("sub-agent end", Kind::SubagentEnd, false),
        ("error", Kind::Error, false),
    ] {
        let mut t = trigger();
        let end = turn(&mut t, Agent::Claude, "s1", T0);
        let later = end + DEBOUNCE_MS - 100;
        t.on_event(&ev(Agent::Claude, "s1", later, kind), later);
        let got = t.due(end + DEBOUNCE_MS);
        assert_eq!(got.is_empty(), cancels, "{name}");
    }
}

#[test]
fn only_activity_after_the_end_counts_and_only_from_the_same_session() {
    let mut t = trigger();
    let end = turn(&mut t, Agent::Claude, "s1", T0);
    t.on_event(&tool(Agent::Claude, "s1", end), end + 5);
    t.on_event(&tool(Agent::Claude, "s1", end - 500), end + 6);
    t.on_event(&tool(Agent::Claude, "other", end + 500), end + 500);
    assert_eq!(t.due(end + DEBOUNCE_MS).len(), 1, "same instant, earlier, or another session: no cancel");
    let mut t = trigger();
    let end = turn(&mut t, Agent::Claude, "s1", T0);
    t.on_event(&tool(Agent::Claude, "s1", end + 1), end + 1);
    assert!(t.due(end + DEBOUNCE_MS).is_empty(), "one millisecond after the end is already activity");
}

#[test]
fn a_new_prompt_cancels_the_pending_fire_of_that_session_and_the_next_turn_fires_by_itself() {
    let mut t = trigger();
    let end = turn(&mut t, Agent::Claude, "s1", T0);
    let again = end + 3_000;
    t.on_event(&ev(Agent::Claude, "s1", again, Kind::Prompt), again);
    assert!(t.due(end + DEBOUNCE_MS).is_empty());
    let second_end = again + 4_000;
    t.on_event(&ev(Agent::Claude, "s1", second_end, Kind::TurnEnd), second_end);
    assert_eq!(t.due(second_end + DEBOUNCE_MS), vec![fire(Agent::Claude, "s1", second_end)]);
}

#[test]
fn two_turn_ends_in_a_burst_are_one_fire_with_the_later_time() {
    let mut t = trigger();
    let end = turn(&mut t, Agent::Claude, "s1", T0);
    let second = end + 3_000;
    t.on_event(&ev(Agent::Claude, "s1", second, Kind::TurnEnd), second);
    assert_eq!(t.len(), 1);
    assert!(t.due(end + DEBOUNCE_MS).is_empty(), "the debounce restarted at the second end");
    assert_eq!(t.due(second + DEBOUNCE_MS), vec![fire(Agent::Claude, "s1", second)]);
}

#[test]
fn due_fires_come_oldest_first_and_only_the_due_ones() {
    let mut t = trigger();
    let late = turn(&mut t, Agent::Codex, "late", T0 + 20_000);
    let early = turn(&mut t, Agent::Claude, "early", T0);
    let got = t.due(late + DEBOUNCE_MS);
    assert_eq!(got.iter().map(|f| f.session_id.as_str()).collect::<Vec<_>>(), vec!["early", "late"]);
    assert_eq!(got[0].turn_end_ts, early);
    let mut t = trigger();
    turn(&mut t, Agent::Codex, "late", T0 + 20_000);
    let early = turn(&mut t, Agent::Claude, "early", T0);
    assert_eq!(t.due(early + DEBOUNCE_MS).iter().map(|f| f.session_id.as_str()).collect::<Vec<_>>(), vec!["early"]);
    assert_eq!(t.len(), 1);
}

// ---- what is never verified ------------------------------------------------------------------------------------

#[test]
fn replayed_history_and_events_without_a_project_never_fire() {
    let mut t = trigger();
    let now = T0 + 5 * 60_000;
    t.on_event(&ev(Agent::Claude, "old", T0, Kind::TurnEnd), now);
    assert_eq!(t.len(), 0, "a turn end from minutes ago is history");
    let edge = now - 60_000;
    t.on_event(&ev(Agent::Claude, "edge", edge, Kind::TurnEnd), now);
    assert_eq!(t.len(), 1, "exactly sixty seconds old still counts");
    let too_old = now - 60_001;
    t.on_event(&ev(Agent::Claude, "just-too-old", too_old, Kind::TurnEnd), now);
    assert_eq!(t.len(), 1);
    for project in [None, Some(""), Some("   ")] {
        let mut e = ev(Agent::Claude, "nop", now, Kind::TurnEnd);
        e.project = project.map(str::to_owned);
        t.on_event(&e, now);
    }
    assert_eq!(t.len(), 1, "no project, no directory to verify");
}

#[test]
fn a_project_that_is_not_enabled_never_fires_and_is_asked_about_by_its_exact_name() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    let mut t = Trigger::new(Arc::new(move |p: &str| { log.lock().unwrap().push(p.to_string()); false }));
    turn(&mut t, Agent::Claude, "s1", T0);
    assert_eq!(t.len(), 0);
    assert!(t.due(T0 + 10 * DEBOUNCE_MS).is_empty());
    assert!(seen.lock().unwrap().iter().all(|p| p == PROJECT), "{:?}", seen.lock().unwrap());
    assert!(!seen.lock().unwrap().is_empty());
}

#[test]
fn disabling_the_project_while_a_turn_waits_drops_the_fire() {
    let enabled = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let flag = enabled.clone();
    let mut t = Trigger::new(Arc::new(move |_| flag.load(std::sync::atomic::Ordering::SeqCst)));
    let end = turn(&mut t, Agent::Claude, "s1", T0);
    enabled.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(t.due(end + DEBOUNCE_MS).is_empty());
    assert_eq!(t.len(), 0, "and it is forgotten, not kept for later");
}

// ---- the baseline request --------------------------------------------------------------------------------------

#[test]
fn a_root_prompt_in_an_enabled_project_asks_for_a_baseline_and_nothing_else_does() {
    let mut t = trigger();
    let got = t.on_event(&ev(Agent::Claude, "s1", T0, Kind::Prompt), T0);
    assert_eq!(got, Some(Request { session_id: "s1".into(), project: PROJECT.into() }));
    for kind in [Kind::ToolStart, Kind::TurnEnd, Kind::Message, Kind::SessionStart] {
        assert_eq!(t.on_event(&ev(Agent::Claude, "s1", T0 + 1, kind), T0 + 1), None, "{kind:?}");
    }
    let mut sub = ev(Agent::Claude, "s1", T0 + 2, Kind::Prompt);
    sub.actor = Some("Explore".into());
    assert_eq!(t.on_event(&sub, T0 + 2), None, "a sub-agent prompt is not a turn start");
    let mut child = ev(Agent::Claude, "c1", T0 + 2, Kind::Prompt);
    child.parent_session_id = Some("s1".into());
    assert_eq!(t.on_event(&child, T0 + 2), None);
    let mut none = ev(Agent::Claude, "s2", T0 + 3, Kind::Prompt);
    none.project = None;
    assert_eq!(t.on_event(&none, T0 + 3), None);
    assert_eq!(t.on_event(&ev(Agent::Claude, "old", T0 - 120_000, Kind::Prompt), T0 + 3), None, "replayed history");
    let mut off = Trigger::new(Arc::new(|_| false));
    assert_eq!(off.on_event(&ev(Agent::Claude, "s1", T0, Kind::Prompt), T0), None, "not enabled: no request, so no git");
}

#[test]
fn the_waiting_turn_ends_are_bounded_and_the_oldest_is_dropped() {
    let mut t = trigger();
    for i in 0..(MAX_PENDING + 10) {
        let ts = T0 + (i as u64) * 10;
        t.on_event(&ev(Agent::Claude, &format!("s{i}"), ts, Kind::TurnEnd), ts);
    }
    assert_eq!(t.len(), MAX_PENDING);
    let got = t.due(T0 + 10 * DEBOUNCE_MS);
    assert_eq!(got.len(), MAX_PENDING);
    assert!(got.iter().all(|f| f.session_id != "s0" && f.session_id != "s9"), "the ten oldest are gone");
    assert!(got.iter().any(|f| f.session_id == format!("s{}", MAX_PENDING + 9)));
}

#[test]
fn the_numbers_the_design_fixes_are_these() {
    assert_eq!(DEBOUNCE_MS, 10_000, "debounce of 10 s");
    assert_eq!(FRESH_MS, 60_000, "an event older than a minute is history");
    assert_eq!(MAX_PENDING, 64);
}

#[test]
fn a_turn_end_in_a_project_that_was_disabled_forgets_the_older_wait_even_if_it_is_enabled_again() {
    let enabled = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let flag = enabled.clone();
    let mut t = Trigger::new(Arc::new(move |_| flag.load(std::sync::atomic::Ordering::SeqCst)));
    let first = turn(&mut t, Agent::Claude, "s1", T0);
    enabled.store(false, std::sync::atomic::Ordering::SeqCst);
    let second = first + 3_000;
    t.on_event(&ev(Agent::Claude, "s1", second, Kind::TurnEnd), second);
    assert_eq!(t.len(), 0, "the session has nothing waiting while the project is off");
    enabled.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(t.due(second + 10 * DEBOUNCE_MS).is_empty(), "and switching it on again does not revive an old turn");
}
