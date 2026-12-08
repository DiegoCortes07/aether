use super::*;
use crate::model::Kind;
use crate::notify::NoticeKind;
use crate::usage::UsageWindow;

const T0: u64 = 10_000_000;
const HOUR: u64 = 3_600_000;
const PROJECT: &str = "C:\\Users\\dev\\secret\\proj";

fn ev(session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.project = Some(PROJECT.into());
    e
}

fn done(session: &str, ts: u64) -> AgentEvent {
    let mut e = ev(session, ts, Kind::Message);
    e.text = Some("AETHER:TASK_DONE".into());
    e
}

fn tool(session: &str, ts: u64, name: &str) -> AgentEvent {
    let mut e = ev(session, ts, Kind::ToolStart);
    e.tool = Some(name.into());
    e
}

fn sub(mut e: AgentEvent) -> AgentEvent {
    e.actor = Some("Explore".into());
    e.actor_id = Some("a1".into());
    e
}

fn child(mut e: AgentEvent) -> AgentEvent {
    e.parent_session_id = Some("parent".into());
    e
}

fn finished_id(session: &str, ts: u64) -> String { format!("finished:{session}:{ts}") }

// ---- the turn tracker --------------------------------------------------------------------------------------

#[test]
fn a_root_turn_with_a_file_change_finishes_with_the_exact_notice() {
    for name in ["Edit", "Write", "apply_patch"] {
        let mut t = TurnTracker::default();
        assert_eq!(t.observe(&ev("s1", T0, Kind::Prompt), T0), None);
        assert_eq!(t.observe(&tool("s1", T0 + 1_000, name), T0 + 1_000), None);
        let n = t.observe(&done("s1", T0 + 5_000), T0 + 5_000).unwrap_or_else(|| panic!("{name}: no notice"));
        assert_eq!(t.observe(&ev("s1", T0 + 5_000, Kind::TurnEnd), T0 + 5_000), None);
        assert_eq!(n.id, finished_id("s1", T0 + 5_000), "{name}");
        assert_eq!(n.kind, NoticeKind::Finished, "{name}");
        assert_eq!(n.agent, "claude", "{name}");
        assert_eq!(n.folder, "proj", "{name}");
        assert_eq!(t.len(), 0, "{name}: the turn is gone");
    }
}

#[test]
fn a_short_turn_that_only_reads_is_not_news() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s1", T0, Kind::Prompt), T0);
    for (i, name) in ["Read", "Bash", "Grep"].into_iter().enumerate() {
        let ts = T0 + 1_000 * (i as u64 + 1);
        assert_eq!(t.observe(&tool("s1", ts, name), ts), None);
    }
    assert_eq!(t.observe(&ev("s1", T0 + 10_000, Kind::TurnEnd), T0 + 10_000), None);
    assert_eq!(t.len(), 0, "the turn is closed even when it is silent");
}

#[test]
fn duration_does_not_make_a_turn_complete_with_or_without_file_changes() {
    for (elapsed, edits) in [(RELEVANT_MS - 1, false), (RELEVANT_MS, false), (RELEVANT_MS + 1, true)] {
        let mut t = TurnTracker::default();
        t.observe(&ev("s1", T0, Kind::Prompt), T0);
        if edits { t.observe(&tool("s1", T0 + 1, "Edit"), T0 + 1); }
        let at = T0 + elapsed;
        assert_eq!(t.observe(&ev("s1", at, Kind::TurnEnd), at), None, "{elapsed} {edits}");
    }
}

#[test]
fn a_turn_end_without_an_open_turn_is_ignored() {
    let mut t = TurnTracker::default();
    assert_eq!(t.observe(&ev("s1", T0, Kind::TurnEnd), T0), None);
    assert_eq!(t.len(), 0);
}

#[test]
fn a_sub_agent_turn_end_never_closes_or_announces_the_root_turn() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s1", T0, Kind::Prompt), T0);
    t.observe(&tool("s1", T0 + 1_000, "Edit"), T0 + 1_000);
    assert_eq!(t.observe(&sub(ev("s1", T0 + 2_000, Kind::TurnEnd)), T0 + 2_000), None, "sub-agent end");
    assert_eq!(t.len(), 1, "the root turn is still open");
    let mut only_actor_id = ev("s1", T0 + 2_500, Kind::TurnEnd);
    only_actor_id.actor_id = Some("a1".into());
    assert_eq!(t.observe(&only_actor_id, T0 + 2_500), None, "an actor id alone is not a root event");
    assert_eq!(t.len(), 1);
    assert_eq!(t.observe(&sub(done("s1", T0 + 2_600)), T0 + 2_600), None);
    let n = t.observe(&done("s1", T0 + 3_000), T0 + 3_000);
    assert_eq!(n.map(|n| n.id), Some(finished_id("s1", T0 + 3_000)), "the root declaration still announces");
}

#[test]
fn a_child_session_turn_end_is_ignored() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s1", T0, Kind::Prompt), T0);
    t.observe(&tool("s1", T0 + 1_000, "Edit"), T0 + 1_000);
    assert_eq!(t.observe(&child(ev("s1", T0 + 2_000, Kind::TurnEnd)), T0 + 2_000), None);
    assert_eq!(t.len(), 1, "the root turn is untouched");
    assert_eq!(t.observe(&child(ev("c1", T0 + 2_000, Kind::TurnEnd)), T0 + 2_000), None, "a child with no turn of its own");
    assert_eq!(t.len(), 1);
}

#[test]
fn a_subagent_or_child_edit_is_not_a_root_completion() {
    for edit in [sub(tool("s1", T0 + 1, "Edit")), child(tool("s2", T0 + 1, "Edit"))] {
        let mut t = TurnTracker::default();
        t.observe(&ev("s1", T0, Kind::Prompt), T0);
        t.observe(&edit, edit.ts);
        assert_eq!(t.observe(&ev("s1", T0 + 2, Kind::TurnEnd), T0 + 2), None);
    }
}

#[test]
fn a_sub_agent_prompt_does_not_start_a_turn() {
    let mut t = TurnTracker::default();
    t.observe(&sub(ev("s1", T0, Kind::Prompt)), T0);
    t.observe(&child(ev("s2", T0, Kind::Prompt)), T0);
    assert_eq!(t.len(), 0);
}

#[test]
fn replayed_history_is_ignored_and_leaves_no_state() {
    let mut t = TurnTracker::default();
    let now = T0 + FRESH_MS + 1;
    assert_eq!(t.observe(&ev("s1", T0, Kind::Prompt), now), None);
    assert_eq!(t.len(), 0, "a stale prompt opens nothing");

    // a fresh turn is not closed by a stale end
    let mut t = TurnTracker::default();
    t.observe(&ev("s2", now, Kind::Prompt), now);
    t.observe(&tool("s2", now + 1, "Edit"), now + 1);
    assert_eq!(t.observe(&ev("s2", T0, Kind::TurnEnd), now + 2), None);
    assert_eq!(t.len(), 1);

    // exactly FRESH_MS old is still fresh
    let mut t = TurnTracker::default();
    t.observe(&ev("s3", T0, Kind::Prompt), T0 + FRESH_MS);
    assert_eq!(t.len(), 1);
}

#[test]
fn two_relevant_turns_in_one_session_give_two_different_notices() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s1", T0, Kind::Prompt), T0);
    t.observe(&tool("s1", T0 + 1_000, "Write"), T0 + 1_000);
    let first = t.observe(&done("s1", T0 + 2_000), T0 + 2_000).unwrap();
    assert_eq!(t.observe(&done("s1", T0 + 3_000), T0 + 3_000), None, "no work since the last declaration");

    t.observe(&ev("s1", T0 + 4_000, Kind::Prompt), T0 + 4_000);
    t.observe(&tool("s1", T0 + 5_000, "Edit"), T0 + 5_000);
    let second = t.observe(&done("s1", T0 + 6_000), T0 + 6_000).unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(second.id, finished_id("s1", T0 + 6_000));
}

#[test]
fn a_new_prompt_restarts_the_turn_with_no_modifications() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s1", T0, Kind::Prompt), T0);
    t.observe(&tool("s1", T0 + 1_000, "Edit"), T0 + 1_000);
    t.observe(&ev("s1", T0 + 2_000, Kind::Prompt), T0 + 2_000);
    assert_eq!(t.len(), 1, "restarted, not duplicated");
    assert_eq!(t.observe(&ev("s1", T0 + 3_000, Kind::TurnEnd), T0 + 3_000), None, "short and no change since the restart");
}

#[test]
fn a_file_change_with_no_open_turn_leaves_nothing_behind() {
    let mut t = TurnTracker::default();
    assert_eq!(t.observe(&tool("s1", T0, "Edit"), T0), None);
    assert_eq!(t.len(), 0);
    assert_eq!(t.observe(&ev("s1", T0 + 1_000, Kind::TurnEnd), T0 + 1_000), None);
}

#[test]
fn the_tracker_never_holds_more_than_five_hundred_turns() {
    let mut t = TurnTracker::default();
    for i in 0..1_000u64 {
        let ts = T0 + i;
        t.observe(&ev(&format!("s{i}"), ts, Kind::Prompt), ts);
        assert!(t.len() <= 500, "{} after {i}", t.len());
    }
    assert_eq!(t.len(), 500);
    // the oldest were evicted, the newest survive
    let last = T0 + 999;
    t.observe(&tool("s999", last, "Edit"), last);
    assert!(t.observe(&done("s999", last + 1), last + 1).is_some(), "the newest turn can declare completion");
    assert_eq!(t.observe(&ev("s0", last + 1, Kind::TurnEnd), last + 1), None, "the oldest was evicted");
}

#[test]
fn kinds_that_are_not_turn_events_change_nothing() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s1", T0, Kind::Prompt), T0);
    for (i, kind) in [Kind::Message, Kind::ModelCall, Kind::ToolEnd, Kind::PermissionRequest, Kind::SessionStart].into_iter().enumerate() {
        let ts = T0 + 1_000 * (i as u64 + 1);
        let mut e = ev("s1", ts, kind);
        e.tool = Some("Edit".into());
        assert_eq!(t.observe(&e, ts), None, "{kind:?}");
        assert_eq!(t.len(), 1, "{kind:?}");
    }
    let mut idle = TurnTracker::default();
    assert_eq!(idle.observe(&ev("s2", T0, Kind::SessionStart), T0), None);
    assert_eq!(idle.len(), 0, "they open no turn either");
    // none of them counted as a change: a short turn is still not news
    assert_eq!(t.observe(&ev("s1", T0 + 10_000, Kind::TurnEnd), T0 + 10_000), None);
}

#[test]
fn the_turn_is_attributed_to_the_agent_of_its_event() {
    let mut t = TurnTracker::default();
    let mut p = ev("s1", T0, Kind::Prompt);
    p.agent = Agent::Codex;
    t.observe(&p, T0);
    let mut edit = tool("s1", T0 + 1, "apply_patch");
    edit.agent = Agent::Codex;
    t.observe(&edit, T0 + 1);
    let mut end = done("s1", T0 + 2);
    end.agent = Agent::Codex;
    end.project = None;
    let n = t.observe(&end, T0 + 2).unwrap();
    assert_eq!((n.agent.as_str(), n.folder.as_str()), ("codex", ""));
}

// ---- quota ---------------------------------------------------------------------------------------------------

fn window(label: &str, used: f64, resets: Option<u64>) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent: used, window_mins: None, resets_at: resets }
}

fn usage(agent: Agent, windows: Vec<UsageWindow>, updated_ms: u64) -> PlanUsage {
    PlanUsage { agent, plan: None, windows, updated_ms, source: "test".into() }
}

#[test]
fn a_window_at_ninety_percent_gives_one_red_notice_with_the_exact_id() {
    let u = usage(Agent::Claude, vec![window("5 hours", 90.0, Some(T0 + 777))], T0);
    let ns = quota_notices(&u, T0);
    assert_eq!(ns.len(), 1, "{ns:?}");
    assert_eq!(ns[0].id, format!("quota:claude:5 hours:{}", T0 + 777));
    assert_eq!(ns[0].kind, NoticeKind::Red);
    assert_eq!(ns[0].agent, "claude");
    assert_eq!(ns[0].folder, "", "a quota belongs to no project");
}

#[test]
fn a_missing_reset_time_is_zero_in_the_id() {
    let u = usage(Agent::Codex, vec![window("Weekly", 99.0, None)], T0);
    assert_eq!(quota_notices(&u, T0)[0].id, "quota:codex:Weekly:0");
}

#[test]
fn windows_under_the_threshold_or_without_a_real_reading_give_nothing() {
    for used in [89.9, 70.0, 0.0, f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
        let u = usage(Agent::Claude, vec![window("5 hours", used, Some(T0 + 1))], T0);
        assert!(quota_notices(&u, T0).is_empty(), "{used}");
    }
    assert!(quota_notices(&usage(Agent::Claude, vec![], T0), T0).is_empty(), "no windows is not a red quota");
}

#[test]
fn a_snapshot_is_fresh_for_exactly_fifteen_minutes() {
    let u = usage(Agent::Claude, vec![window("5 hours", 95.0, Some(T0 + 10 * QUOTA_FRESH_MS))], T0);
    assert_eq!(quota_notices(&u, T0 + QUOTA_FRESH_MS).len(), 1, "exactly 15 min is fresh");
    assert!(quota_notices(&u, T0 + QUOTA_FRESH_MS + 1).is_empty(), "1 ms later it is stale");
    assert_eq!(quota_notices(&u, T0 - 1).len(), 1, "a reading from the future is not stale");
}

#[test]
fn only_the_windows_over_the_threshold_give_notices() {
    let u = usage(Agent::Claude, vec![window("5 hours", 95.0, Some(T0 + 1)), window("Weekly", 91.0, Some(T0 + 2)), window("Opus", 40.0, Some(T0 + 3))], T0);
    let ids: Vec<String> = quota_notices(&u, T0).into_iter().map(|n| n.id).collect();
    assert_eq!(ids, vec![format!("quota:claude:5 hours:{}", T0 + 1), format!("quota:claude:Weekly:{}", T0 + 2)]);
}

#[test]
fn the_same_snapshot_gives_the_same_ids_and_a_new_reset_gives_a_new_one() {
    let a = usage(Agent::Claude, vec![window("5 hours", 95.0, Some(T0 + HOUR))], T0);
    let b = usage(Agent::Claude, vec![window("5 hours", 97.0, Some(T0 + HOUR))], T0 + 60_000);
    let c = usage(Agent::Claude, vec![window("5 hours", 95.0, Some(T0 + 2 * HOUR))], T0);
    assert_eq!(quota_notices(&a, T0)[0].id, quota_notices(&a, T0)[0].id);
    assert_eq!(quota_notices(&a, T0)[0].id, quota_notices(&b, T0 + 60_000)[0].id, "the same period, whatever the percentage");
    assert_ne!(quota_notices(&a, T0)[0].id, quota_notices(&c, T0)[0].id);
}

#[test]
fn quota_notices_name_the_agent_of_the_snapshot() {
    for (agent, key) in [(Agent::Claude, "claude"), (Agent::Codex, "codex"), (Agent::Agy, "agy")] {
        let u = usage(agent, vec![window("5 hours", 95.0, Some(T0 + 1))], T0);
        let ns = quota_notices(&u, T0);
        assert_eq!(ns.len(), 1, "{key}");
        assert_eq!((ns[0].agent.as_str(), ns[0].id.as_str()), (key, format!("quota:{key}:5 hours:{}", T0 + 1).as_str()));
    }
}

// ---- coverage and keys -----------------------------------------------------------------------------------------

#[test]
fn coverage_has_the_four_agents_in_order_with_what_is_really_wired() {
    let rows = coverage();
    let got: Vec<(&str, &str, bool, bool, Support, bool)> = rows.iter().map(|c| (c.agent, c.label, c.blocked, c.finished, c.loops, c.quota)).collect();
    assert_eq!(
        got,
        vec![
            ("claude", "Claude Code", true, true, Support::Yes, true),
            ("codex", "Codex", false, true, Support::Unmeasured, true),
            ("opencode", "OpenCode", false, true, Support::Unmeasured, false),
            // The AGY quota poll is off (agy_usage::ENABLED): its quota is not measured.
            ("agy", "Antigravity", false, true, Support::Unmeasured, false),
        ]
    );
}

#[test]
fn the_coverage_rows_serialise_in_camel_case_with_lowercase_support() {
    let rows = coverage();
    let claude = rows.first().expect("a claude row");
    assert_eq!(
        serde_json::to_string(claude).unwrap(),
        r#"{"agent":"claude","label":"Claude Code","blocked":true,"finished":true,"loops":"yes","quota":true}"#
    );
    assert_eq!(serde_json::to_string(&Support::Unmeasured).unwrap(), "\"unmeasured\"");
    assert_eq!(serde_json::to_string(&Support::No).unwrap(), "\"no\"");
}

#[test]
fn every_agent_has_its_key() {
    for (agent, key) in [(Agent::Claude, "claude"), (Agent::Codex, "codex"), (Agent::Opencode, "opencode"), (Agent::Agy, "agy"), (Agent::Deepseek, "deepseek")] {
        assert_eq!(agent_key(agent), key);
    }
}

#[test]
fn the_thresholds_are_the_agreed_ones() {
    assert_eq!((FRESH_MS, RELEVANT_MS, QUOTA_FRESH_MS), (60_000, 60_000, 900_000));
    assert_eq!(QUOTA_RED_PERCENT, 90.0);
}

#[test]
fn a_window_whose_reset_has_passed_gives_no_notice() {
    // updated_ms is the arrival time, so freshness alone proves nothing: the window itself may already have reset
    for resets in [T0 - 1, T0] {
        let u = usage(Agent::Claude, vec![window("5 hours", 95.0, Some(resets))], T0);
        assert!(quota_notices(&u, T0).is_empty(), "reset at {resets}, now {T0}");
    }
    let future = usage(Agent::Claude, vec![window("5 hours", 95.0, Some(T0 + 1))], T0);
    assert_eq!(quota_notices(&future, T0).len(), 1, "still open one millisecond before it resets");
    let unknown = usage(Agent::Claude, vec![window("5 hours", 95.0, None)], T0);
    assert_eq!(quota_notices(&unknown, T0).len(), 1, "no reset time is not a reset window");
}

// ---- a turn that asks or was interrupted (odd/tasks/subagents-and-attention-states.md S2, S3) ----------------

#[test]
fn a_root_turn_that_ends_asking_waits_for_the_user_instead_of_finishing() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s", T0, Kind::Prompt), T0);
    t.observe(&tool("s", T0 + 1, "Edit"), T0);
    let mut answer = ev("s", T0 + 2, Kind::Message);
    answer.asks = true;
    t.observe(&answer, T0);
    assert_eq!(t.observe(&done("s", T0 + 3), T0), None);
    let notice = t.observe(&ev("s", T0 + 4, Kind::TurnEnd), T0).expect("a relevant question is news");
    assert_eq!((notice.id.as_str(), notice.kind), (format!("asks:s:{}", T0 + 4).as_str(), NoticeKind::Blocked));
    // The hook's copy of the answer says it alone.
    t.observe(&ev("h", T0, Kind::Prompt), T0);
    t.observe(&tool("h", T0 + 1, "Write"), T0);
    let mut stop = ev("h", T0 + 2, Kind::TurnEnd);
    stop.asks = true;
    assert_eq!(t.observe(&stop, T0).map(|n| n.kind), Some(NoticeKind::Blocked));
    assert_eq!(t.observe(&done("h", T0 + 3), T0), None);
    // A question followed by more work does not veto a new declaration.
    t.observe(&ev("w", T0, Kind::Prompt), T0);
    t.observe(&answer_of("w", T0 + 1), T0);
    t.observe(&sub(answer_of("w", T0 + 2)), T0);
    t.observe(&tool("w", T0 + 3, "Edit"), T0);
    assert_eq!(t.observe(&done("w", T0 + 4), T0).map(|n| n.kind), Some(NoticeKind::Finished));
}

#[test]
fn a_question_without_edits_is_relevant_from_exactly_the_duration_threshold() {
    for (elapsed, expected) in [(RELEVANT_MS - 1, None), (RELEVANT_MS, Some(NoticeKind::Blocked))] {
        let mut t = TurnTracker::default();
        t.observe(&ev("s", T0, Kind::Prompt), T0);
        let mut question = ev("s", T0 + elapsed, Kind::TurnEnd);
        question.asks = true;
        assert_eq!(t.observe(&question, question.ts).map(|n| n.kind), expected);
        assert_eq!(t.observe(&question, question.ts), None, "repeated stop is not a new question");
    }
}

fn answer_of(session: &str, ts: u64) -> AgentEvent {
    let mut e = ev(session, ts, Kind::Message);
    e.asks = true;
    e
}

#[test]
fn an_interrupted_root_turn_gives_no_notice() {
    let mut t = TurnTracker::default();
    t.observe(&ev("s", T0, Kind::Prompt), T0);
    t.observe(&tool("s", T0 + 1, "Edit"), T0);
    let mut end = ev("s", T0 + 2, Kind::TurnEnd);
    end.detail = Some(crate::model::TURN_ABORTED.into());
    assert_eq!(t.observe(&end, T0), None);
    assert_eq!(t.len(), 0, "the turn is closed");
}
