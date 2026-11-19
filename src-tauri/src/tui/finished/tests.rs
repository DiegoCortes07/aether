use super::*;

fn row(id: &str, depth: usize, state: &'static str) -> RadarRow {
    RadarRow {
        id: id.into(), depth, agent: "claude".into(), source: None, project: Some("/work/blog".into()), model: None, state,
        word: super::super::radar::state_word(state), age_ms: 0, open_tools: 0, role: None, unread: false, alias: None, done: false,
    }
}

#[test]
fn a_root_session_going_from_working_to_idle_finished_a_task_once() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working")], 1_000);
    assert!(t.take().is_empty(), "working is not news");
    t.observe(&[row("a", 0, "idle")], 2_000);
    assert_eq!(t.take(), vec![News { agent: "claude".into(), source: None, project: Some("/work/blog".into()) }]);
    assert!(t.marked("a"));
    t.observe(&[row("a", 0, "idle")], 3_000);
    assert!(t.take().is_empty(), "said once");
    assert!(t.marked("a"), "the mark stays");
}

#[test]
fn every_working_state_counts_as_a_task_in_progress() {
    for state in ["working", "running-tool", "waiting-permission"] {
        let mut t = Tracker::default();
        t.observe(&[row("a", 0, state)], 1);
        t.observe(&[row("a", 0, "idle")], 2);
        assert_eq!(t.take().len(), 1, "{state}");
    }
}

#[test]
fn what_was_already_idle_when_first_seen_is_not_news() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "idle")], 1_000);
    assert!(t.take().is_empty());
    assert!(!t.marked("a"));
}

#[test]
fn a_sub_agent_a_hosted_terminal_an_error_and_an_ended_session_never_count() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working"), row("k", 1, "working"), row("h", 0, "host-alive"), row("e", 0, "working"), row("z", 0, "working")], 1);
    t.observe(&[row("a", 0, "working"), row("k", 1, "idle"), row("h", 0, "host-exited"), row("e", 0, "error"), row("z", 0, "ended")], 2);
    assert!(t.take().is_empty());
    assert!(!t.marked("k") && !t.marked("h") && !t.marked("e") && !t.marked("z"));
}

#[test]
fn working_again_clears_the_mark_and_a_second_finish_is_news_again() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working")], 1);
    t.observe(&[row("a", 0, "idle")], 2);
    t.take();
    t.observe(&[row("a", 0, "working")], 3);
    assert!(!t.marked("a"));
    t.observe(&[row("a", 0, "idle")], 4);
    assert_eq!(t.take().len(), 1);
}

#[test]
fn the_mark_goes_with_time_and_with_the_session() {
    let mut t = Tracker::default();
    t.observe(&[row("a", 0, "working"), row("b", 0, "working")], 0);
    t.observe(&[row("a", 0, "idle"), row("b", 0, "idle")], 10);
    assert!(t.marked("a") && t.marked("b"));
    t.observe(&[row("a", 0, "idle")], 20);
    assert!(!t.marked("b"), "it left the radar");
    t.observe(&[row("a", 0, "idle")], 10 + MARK_MS);
    assert!(!t.marked("a"), "expired");
}
