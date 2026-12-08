use super::*;

fn row(id: &str, depth: usize, state: &'static str) -> RadarRow {
    RadarRow {
        id: id.into(), depth, agent: "claude".into(), source: None, project: Some("/work/blog".into()), model: None, state,
        word: super::super::radar::state_word(state), age_ms: 0, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None,
    }
}

#[test]
fn a_root_session_going_from_working_to_idle_finished_a_task_once() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working")], 1_000, &nothing);
    assert!(t.take().is_empty(), "working is not news");
    t.observe(&[row("a", 0, "idle")], 2_000, &nothing);
    assert_eq!(t.take(), vec![News { agent: "claude".into(), source: None, project: Some("/work/blog".into()), waits: Waits::default() }]);
    assert!(t.marked("a"));
    t.observe(&[row("a", 0, "idle")], 3_000, &nothing);
    assert!(t.take().is_empty(), "said once");
    assert!(t.marked("a"), "the mark stays");
}

#[test]
fn every_working_state_counts_as_a_task_in_progress() {
    for state in ["working", "running-tool", "waiting-permission"] {
        let mut t = Tracker::default();
        t.observe(&[row("a", 0, state)], 1, &nothing);
        t.observe(&[row("a", 0, "idle")], 2, &nothing);
        assert_eq!(t.take().len(), 1, "{state}");
    }
}

#[test]
fn what_was_already_idle_when_first_seen_is_not_news() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "idle")], 1_000, &nothing);
    assert!(t.take().is_empty());
    assert!(!t.marked("a"));
}

#[test]
fn a_sub_agent_a_hosted_terminal_an_error_and_an_ended_session_never_count() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working"), row("k", 1, "working"), row("h", 0, "host-alive"), row("e", 0, "working"), row("z", 0, "working")], 1, &nothing);
    t.observe(&[row("a", 0, "working"), row("k", 1, "idle"), row("h", 0, "host-exited"), row("e", 0, "error"), row("z", 0, "ended")], 2, &nothing);
    assert!(t.take().is_empty());
    assert!(!t.marked("k") && !t.marked("h") && !t.marked("e") && !t.marked("z"));
}

#[test]
fn working_again_clears_the_mark_and_a_second_finish_is_news_again() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working")], 1, &nothing);
    t.observe(&[row("a", 0, "idle")], 2, &nothing);
    t.take();
    t.observe(&[row("a", 0, "working")], 3, &nothing);
    assert!(!t.marked("a"));
    t.observe(&[row("a", 0, "idle")], 4, &nothing);
    assert_eq!(t.take().len(), 1);
}

#[test]
fn the_mark_goes_with_time_and_with_the_session() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working"), row("b", 0, "working")], 0, &nothing);
    t.observe(&[row("a", 0, "idle"), row("b", 0, "idle")], 10, &nothing);
    assert!(t.marked("a") && t.marked("b"));
    t.observe(&[row("a", 0, "idle")], 20, &nothing);
    assert!(!t.marked("b"), "it left the radar");
    t.observe(&[row("a", 0, "idle")], 10 + MARK_MS, &nothing);
    assert!(!t.marked("a"), "expired");
}

fn nothing(_: &str) -> Waits {
    Waits::default()
}

fn paused(subagents: usize, processes: usize) -> News {
    News { agent: "claude".into(), source: None, project: Some("/work/blog".into()), waits: Waits { subagents, processes } }
}

/// chat-prompts-y-estado S4a: a root whose turn ends while a child session still works only paused. It is said once,
/// it is not marked finished, and it finishes (once) when the child rests and the root has not worked again.
#[test]
fn a_root_that_goes_idle_while_a_child_session_still_works_is_paused_and_finishes_when_the_child_rests() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working"), row("k", 1, "working"), row("b", 0, "idle")], 1, &nothing);
    t.observe(&[row("a", 0, "idle"), row("k", 1, "running-tool"), row("b", 0, "idle")], 2, &nothing);
    assert_eq!(t.take(), vec![paused(1, 0)]);
    assert!(!t.marked("a"), "paused is not finished");
    t.observe(&[row("a", 0, "idle"), row("k", 1, "working"), row("b", 0, "idle")], 3, &nothing);
    assert!(t.take().is_empty(), "said once while it waits");
    t.observe(&[row("a", 0, "idle"), row("k", 1, "idle"), row("b", 0, "idle")], 4, &nothing);
    assert_eq!(t.take(), vec![paused(0, 0)], "nothing left to wait for: finished");
    assert!(t.marked("a"));
    t.observe(&[row("a", 0, "idle"), row("k", 1, "idle"), row("b", 0, "idle")], 5, &nothing);
    assert!(t.take().is_empty(), "finished is said once");
}

/// S4a, S4b: what the root's own events say it waits for (a sub-agent inside its session, a background process) pauses
/// it the same way; a root that works again and ends with nothing pending finishes then.
#[test]
fn a_root_that_goes_idle_with_a_sub_agent_or_a_process_pending_is_paused_until_it_ends_a_turn_with_nothing_pending() {
    let pending = std::cell::Cell::new(Waits { subagents: 1, processes: 1 });
    let waits = |id: &str| if id == "a" { pending.get() } else { Waits::default() };
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "running-tool")], 1, &waits);
    t.observe(&[row("a", 0, "idle")], 2, &waits);
    assert_eq!(t.take(), vec![paused(1, 1)]);
    assert!(!t.marked("a"));
    // The sub-agent's own events make the row work again; the wake-up turn ends with nothing pending.
    t.observe(&[row("a", 0, "running-tool")], 3, &waits);
    pending.set(Waits::default());
    t.observe(&[row("a", 0, "idle")], 4, &waits);
    assert_eq!(t.take(), vec![paused(0, 0)]);
    assert!(t.marked("a"));
}

/// S4a: a sub-agent that ends while its root stays idle (no wake-up turn) leaves the root finished.
#[test]
fn a_paused_root_whose_sub_agent_ends_without_a_new_turn_finishes_once() {
    let pending = std::cell::Cell::new(Waits { subagents: 2, processes: 0 });
    let waits = |_: &str| pending.get();
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working")], 1, &waits);
    t.observe(&[row("a", 0, "idle")], 2, &waits);
    assert_eq!(t.take(), vec![paused(2, 0)]);
    pending.set(Waits { subagents: 1, processes: 0 });
    t.observe(&[row("a", 0, "idle")], 3, &waits);
    assert!(t.take().is_empty(), "still waiting: not said again");
    pending.set(Waits::default());
    t.observe(&[row("a", 0, "idle")], 4, &waits);
    assert_eq!(t.take(), vec![paused(0, 0)]);
    assert!(t.marked("a"));
    t.observe(&[row("a", 0, "idle")], 5, &waits);
    assert!(t.take().is_empty());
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
    for state in ["waiting-answer", "interrupted"] {
        let mut t = Tracker::default();
        t.observe(&[row("a", 0, "working")], 1, &nothing);
        t.observe(&[row("a", 0, state)], 2, &nothing);
        assert!(t.take().is_empty() && !t.marked("a"), "{state}");
    }
}
