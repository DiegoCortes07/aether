use super::*;

fn row(id: &str, depth: usize, state: &'static str) -> RadarRow {
    RadarRow {
        id: id.into(), depth, agent: "claude".into(), source: None, cloud_profile: None, project: Some("/work/blog".into()), model: None, state,
        word: super::super::radar::state_word(state), age_ms: 0, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None,
    }
}

#[test]
fn a_root_session_going_from_working_to_idle_does_not_finish_a_task() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working")], 1_000, &[], &nothing);
    for now in [2_000, 3_000] {
        t.observe(&[row("a", 0, "idle")], now, &[], &nothing);
        assert!(t.take().is_empty() && !t.marked("a"));
    }
}

#[test]
fn every_working_state_counts_as_a_task_in_progress() {
    for state in ["working", "running-tool", "waiting-permission"] {
        let mut t = Tracker::default();
        t.observe(&[row("a", 0, state)], 1, &[], &nothing);
        t.observe(&[row("a", 0, "idle")], 2, &[], &nothing);
        assert!(t.take().is_empty() && !t.marked("a"), "{state}");
    }
}

#[test]
fn what_was_already_idle_when_first_seen_is_not_news() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "idle")], 1_000, &[done("a", 900)], &nothing);
    assert!(t.take().is_empty());
    assert!(!t.marked("a"));
}

#[test]
fn a_sub_agent_a_hosted_terminal_an_error_and_an_ended_session_never_count() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working"), row("k", 1, "working"), row("h", 0, "host-alive"), row("e", 0, "working"), row("z", 0, "working")], 1, &[], &nothing);
    t.observe(&[row("a", 0, "working"), row("k", 1, "idle"), row("h", 0, "host-exited"), row("e", 0, "error"), row("z", 0, "ended")], 2, &[done("k", 2), done("h", 2), done("e", 2), done("z", 2)], &nothing);
    assert!(t.take().is_empty());
    assert!(!t.marked("k") && !t.marked("h") && !t.marked("e") && !t.marked("z"));
}

#[test]
fn working_again_clears_the_mark_and_a_second_finish_is_news_again() {
    let mut t = Tracker::default();
    let mut events = vec![event("a", Kind::Prompt, 1)];
    t.observe(&[row("a", 0, "working")], 1, &events, &nothing);
    events.push(done("a", 2));
    t.observe(&[row("a", 0, "working")], 2, &events, &nothing);
    assert_eq!(t.take()[0].outcome, Outcome::Declared, "no observed turn end is needed");
    assert!(t.marked("a"));
    events.push(event("a", Kind::TurnEnd, 2));
    t.observe(&[row("a", 0, "idle")], 2, &events, &nothing);
    assert!(t.take().is_empty() && t.marked("a"), "the observed turn end does not announce it again");
    events.push(event("a", Kind::Prompt, 3));
    t.observe(&[row("a", 0, "working")], 3, &events, &nothing);
    assert!(!t.marked("a"));
    events.push(done("a", 4));
    t.observe(&[row("a", 0, "idle")], 4, &events, &nothing);
    assert_eq!(t.take().len(), 1);
}

#[test]
fn the_mark_goes_with_time_and_with_the_session() {
    let mut t = Tracker::default();
    let events = [done("a", 10), done("b", 10)];
    t.observe(&[row("a", 0, "working"), row("b", 0, "working")], 0, &[], &nothing);
    t.observe(&[row("a", 0, "idle"), row("b", 0, "idle")], 10, &events, &nothing);
    assert!(t.marked("a") && t.marked("b"));
    assert_eq!(t.take().len(), 2);
    t.observe(&[row("a", 0, "idle")], 20, &events, &nothing);
    assert!(!t.marked("b"), "it left the radar");
    t.observe(&[row("a", 0, "idle"), row("b", 0, "idle")], 10 + MARK_MS, &events, &nothing);
    assert!(!t.marked("a") && !t.marked("b") && t.take().is_empty(), "expired marks and returning history are not news");
}

fn nothing(_: &str) -> Waits {
    Waits::default()
}

fn paused(subagents: usize, processes: usize) -> News {
    News { agent: "claude".into(), source: None, project: Some("/work/blog".into()), outcome: Outcome::Paused(Waits { subagents, processes }) }
}

#[test]
fn a_declaration_while_a_child_works_is_not_promoted_when_the_child_rests() {
    let mut t = Tracker::default();
    let events = [done("a", 2)];
    t.observe(&[row("a", 0, "working"), row("k", 1, "working")], 1, &[], &nothing);
    t.observe(&[row("a", 0, "idle"), row("k", 1, "running-tool")], 2, &events, &nothing);
    assert_eq!(t.take(), vec![paused(1, 0)]);
    assert!(!t.marked("a"));
    for (now, child) in [(3, "working"), (4, "idle"), (5, "idle")] {
        t.observe(&[row("a", 0, "idle"), row("k", 1, child)], now, &events, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"));
    }
}

#[test]
fn background_process_and_inline_subagent_waits_are_not_promoted() {
    for left in [Waits { subagents: 1, processes: 0 }, Waits { subagents: 0, processes: 1 }] {
        let mut t = Tracker::default();
        let events = [done("a", 2)];
        t.observe(&[row("a", 0, "running-tool")], 1, &[], &nothing);
        t.observe(&[row("a", 0, "idle")], 2, &events, &|_| left);
        assert_eq!(t.take(), vec![paused(left.subagents, left.processes)]);
        assert!(!t.marked("a"));
        t.observe(&[row("a", 0, "idle")], 3, &events, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"));
    }
}

fn done(session: &str, ts: u64) -> AgentEvent {
    AgentEvent { text: Some("Listo.\nAETHER:TASK_DONE".into()), ..event(session, Kind::Message, ts) }
}

#[test]
fn a_late_historical_marker_and_a_subagent_marker_do_not_declare_the_root_done() {
    let mut t = Tracker::default();
    let rows = [row("a", 0, "idle")];
    let mut events = vec![event("a", Kind::TurnEnd, 10)];
    t.observe(&rows, 10, &events, &nothing);
    events.push(done("a", 9));
    t.observe(&rows, 10, &events, &nothing);
    assert!(t.take().is_empty() && !t.marked("a"), "late history is not fresh");
    events.push(AgentEvent { actor_id: Some("child".into()), ..done("a", 11) });
    t.observe(&rows, 11, &events, &nothing);
    assert!(t.take().is_empty() && !t.marked("a"));
}

#[test]
fn wait_events_block_declarations_even_when_the_same_snapshot_ends_idle() {
    for waiting in [event("a", Kind::PermissionRequest, 2), AgentEvent { asks: true, ..event("a", Kind::Message, 2) }] {
        let mut t = Tracker::default();
        let mut events = vec![event("a", Kind::Prompt, 1)];
        t.observe(&[row("a", 0, "working")], 1, &events, &nothing);
        events.extend([waiting, done("a", 3), event("a", Kind::TurnEnd, 4)]);
        t.observe(&[row("a", 0, "idle")], 4, &events, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"));
        events.extend([event("a", Kind::Prompt, 5), event("a", Kind::TurnEnd, 6)]);
        t.observe(&[row("a", 0, "idle")], 6, &events, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"));
    }
}

fn event(session: &str, kind: Kind, ts: u64) -> AgentEvent {
    AgentEvent::new(crate::model::Agent::Claude, session, ts, kind)
}

fn mark(kind: Kind, id: &str, ts: u64) -> AgentEvent {
    AgentEvent { call_id: Some(id.into()), ..event("a", kind, ts) }
}

fn tool(text: &str, ts: u64) -> AgentEvent {
    AgentEvent { tool: Some("Bash".into()), text: Some(text.into()), ..event("a", Kind::ToolStart, ts) }
}

const NOW: u64 = 10_000;
const BACKGROUND: &str = r#"{"command":"npm run build","description":"Build","run_in_background":true}"#;

/// S4a: a sub-agent inside the session is pending from its start mark to its end mark, whatever form its id takes.
#[test]
fn pending_counts_the_sub_agents_started_and_not_ended() {
    let mut events = vec![event("a", Kind::Prompt, 1), mark(Kind::SubagentStart, "agent-x1", 2), mark(Kind::SubagentStart, "x2", 3), event("a", Kind::TurnEnd, 4)];
    assert_eq!(pending(&events, "a", NOW), Waits { subagents: 2, processes: 0 });
    events.push(mark(Kind::SubagentEnd, "x1", 5));
    assert_eq!(pending(&events, "a", NOW), Waits { subagents: 1, processes: 0 });
    events.push(mark(Kind::SubagentEnd, "agent-x2", 6));
    // Both ended after the turn: the wake-up turn they cause is still awaited, then nothing is.
    assert_eq!(pending(&events, "a", NOW), Waits { subagents: 1, processes: 0 });
    events.push(event("a", Kind::TurnEnd, 7));
    assert_eq!(pending(&events, "a", NOW), Waits::default());
    // Another session's sub-agent is not this one's, and a start mark too old to be alive is not waited for.
    assert_eq!(pending(&[AgentEvent { session_id: "b".into(), ..mark(Kind::SubagentStart, "y", 2) }, event("a", Kind::TurnEnd, 3)], "a", NOW), Waits::default());
    let old = crate::assistant::LIVE_WINDOW_MS + NOW;
    assert_eq!(pending(&[mark(Kind::SubagentStart, "z", 1), event("a", Kind::TurnEnd, 2)], "a", old + 2), Waits::default());
}

/// A sub-agent that ended after the root's turn ended wakes the root for another turn: it is waited for until that turn
/// ends, so the root is not said finished at the end mark and again after the wake-up.
#[test]
fn a_sub_agent_that_ended_after_the_turn_keeps_the_root_waiting_for_its_wake_up_turn() {
    let mut events = vec![event("a", Kind::Prompt, 1), mark(Kind::SubagentStart, "x1", 2), event("a", Kind::TurnEnd, 3), mark(Kind::SubagentEnd, "x1", 5)];
    assert_eq!(pending(&events, "a", NOW), Waits { subagents: 1, processes: 0 });
    events.push(event("a", Kind::ModelCall, 6));
    events.push(event("a", Kind::TurnEnd, 7));
    assert_eq!(pending(&events, "a", NOW), Waits::default());
}

/// S4b: a background process counts when the root itself launched it in the turn that just ended, and only then.
#[test]
fn pending_counts_the_background_launches_of_the_turn_that_just_ended() {
    let turn = |launch: AgentEvent| vec![event("a", Kind::Prompt, 1), tool(r#"{"command":"ls"}"#, 2), launch, event("a", Kind::TurnEnd, 9)];
    assert_eq!(pending(&turn(tool(BACKGROUND, 3)), "a", NOW), Waits { subagents: 0, processes: 1 });
    assert_eq!(pending(&turn(tool(r#"{"command":"npm run build","run_in_background":false}"#, 3)), "a", NOW), Waits::default());
    // A sub-agent's own launch is the sub-agent's to wait for.
    assert_eq!(pending(&turn(AgentEvent { actor_id: Some("x1".into()), ..tool(BACKGROUND, 3) }), "a", NOW), Waits::default());
    // Launched in an earlier turn: the turn that just ended launched nothing.
    let mut later = turn(tool(BACKGROUND, 3));
    later.extend([tool(r#"{"command":"git status"}"#, 10), event("a", Kind::TurnEnd, 11)]);
    assert_eq!(pending(&later, "a", NOW), Waits::default());
    // Events out of order are read by their time.
    let mut shuffled = turn(tool(BACKGROUND, 3));
    shuffled.reverse();
    assert_eq!(pending(&shuffled, "a", NOW), Waits { subagents: 0, processes: 1 });
}

#[test]
fn pending_counts_pi_launches_without_text_and_matches_only_whole_tool_names() {
    for (name, expected) in [("Bash_background", 1), ("BASH_BACKGROUND", 1), ("Monitor", 1), ("monitor", 1),
        ("bash", 0), ("monitor_status", 0), ("plugin.monitor", 0)] {
        let launch = AgentEvent { tool: Some(name.into()), ..event("a", Kind::ToolStart, 2) };
        let end = AgentEvent { kind: Kind::ToolEnd, ..launch.clone() };
        let close = event("a", Kind::TurnEnd, 3);
        assert_eq!(pending(&[launch, close.clone()], "a", NOW).processes, expected, "{name}");
        assert_eq!(pending(&[end, close], "a", NOW), Waits::default(), "a tool result is not a launch: {name}");
    }
}

#[test]
fn pending_counts_pi_work_as_a_pause_even_with_an_explicit_declaration() {
    let mut tracker = Tracker::default();
    let mut events = vec![event("a", Kind::Prompt, 1)];
    tracker.observe(&[row("a", 0, "working")], 1, &events, &nothing);
    events.extend([AgentEvent { tool: Some("Bash_background".into()), ..event("a", Kind::ToolStart, 2) },
        done("a", 3), event("a", Kind::TurnEnd, 4)]);
    tracker.observe(&[row("a", 0, "idle")], 4, &events, &|id| pending(&events, id, 4));
    assert_eq!(tracker.take(), vec![paused(0, 1)]);
    assert!(!tracker.marked("a"));
}

#[test]
fn pending_counts_only_true_json_flags_and_keeps_the_clipped_capture_fallback() {
    for (input, expected) in [
        (r#"{"run_in_background": true}"#, 1),
        (r#"{"run_in_background":true,"#, 1),
        (r#"{"run_in_background":"true"}"#, 0),
        (r#"{"other":{"run_in_background":true}}"#, 0),
    ] {
        let events = [tool(input, 2), event("a", Kind::TurnEnd, 3)];
        assert_eq!(pending(&events, "a", NOW).processes, expected, "{input}");
    }
}

#[test]
fn pending_counts_do_not_override_the_declaration_age_limit() {
    let freshness = crate::notify::FRESH_MS;
    for (age, declared) in [(freshness, true), (freshness + 1, false)] {
        let mut tracker = Tracker::default();
        let mut events = vec![event("a", Kind::Prompt, 1)];
        tracker.observe(&[row("a", 0, "working")], 2, &events, &nothing);
        events.push(done("a", 3));
        let rows = [row("a", 0, "idle")];
        tracker.observe(&rows, 3 + age, &events, &nothing);
        assert_eq!(tracker.take().iter().map(|n| n.outcome).collect::<Vec<_>>(), if declared { vec![Outcome::Declared] } else { vec![] });
        assert_eq!(tracker.marked("a"), declared);
        tracker.observe(&rows, 4 + age, &events, &nothing);
        assert!(tracker.take().is_empty(), "reobserving the event never announces it");
        assert_eq!(tracker.marked("a"), declared, "the age gate does not shorten an issued mark's lifetime");
    }
}

/// A background sub-agent is launched with the same flag: it is the sub-agent its start mark says, not a process too.
#[test]
fn a_background_sub_agent_is_one_sub_agent_and_no_process() {
    let launch = AgentEvent { tool: Some("Agent".into()), ..tool(r#"{"description":"map","prompt":"…","run_in_background":true}"#, 2) };
    let events = [event("a", Kind::Prompt, 1), launch, mark(Kind::SubagentStart, "x1", 3), event("a", Kind::TurnEnd, 4)];
    assert_eq!(pending(&events, "a", NOW), Waits { subagents: 1, processes: 0 });
}

#[test]
fn what_a_root_waits_for_is_said_in_words() {
    assert_eq!(Waits { subagents: 1, processes: 0 }.words(), "espera 1 subagente");
    assert_eq!(Waits { subagents: 2, processes: 0 }.words(), "espera 2 subagentes");
    assert_eq!(Waits { subagents: 0, processes: 1 }.words(), "espera 1 proceso en segundo plano");
    assert_eq!(Waits { subagents: 2, processes: 3 }.words(), "espera 2 subagentes y 3 procesos en segundo plano");
    assert_eq!(Waits::default().words(), "");
}

#[test]
fn a_turn_that_ends_asking_or_interrupted_never_finished_a_task() {
    for state in ["waiting-answer", "waiting-permission", "interrupted"] {
        let mut t = Tracker::default();
        let events = [done("a", 2)];
        t.observe(&[row("a", 0, "working")], 1, &[], &nothing);
        t.observe(&[row("a", 0, state)], 2, &events, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"), "{state}");
        t.observe(&[row("a", 0, "idle")], 3, &events, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"), "clearing {state} cannot promote a declaration");
    }
}
