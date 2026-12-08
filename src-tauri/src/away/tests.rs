use super::*;
use crate::model::{Agent, Kind};
use crate::monitor::{AlertKind, AlertState};
use crate::notify::coverage;
use crate::persistence::{FileTouch, Memory};
use crate::usage::UsageWindow;

const T0: u64 = 10_000_000;
const MIN: u64 = 60_000;
const PROJECT: &str = "C:\\Users\\dev\\secret\\proj";

fn entry(id: &str, kind: RowKind, ts: u64) -> Entry {
    Entry { id: id.into(), kind, ts, agent: "claude".into(), project: Some(PROJECT.into()), subject: String::new(), count: None, session: None, resolved: false }
}

fn record(id: &str, parent: Option<&str>, turns: u64, files: &[(&str, &str)], closed_at: Option<u64>) -> SessionRecord {
    SessionRecord {
        session_id: id.into(),
        parent_session_id: parent.map(str::to_owned),
        agent: "claude".into(),
        source: "native".into(),
        project: Some(PROJECT.into()),
        model: None,
        turn_count: turns,
        touched_files: files.iter().map(|(p, k)| FileTouch { path: (*p).into(), kind: (*k).into(), delta: None }).collect(),
        status: if closed_at.is_some() { "closed".into() } else { "idle".into() },
        started_at: 1,
        closed_at,
    }
}

/// since = T0, now = T0 + 10 min, observed since the very beginning of time.
fn summary(entries: &[Entry]) -> AwaySummary {
    away_summary(Some(T0), T0 + 10 * MIN, 0, entries, &[], &[], &coverage())
}

fn ids(s: &AwaySummary) -> Vec<&str> { s.rows.iter().map(|r| r.id.as_str()).collect() }

fn alert(kind: AlertKind, state: AlertState, id: &str, ts: u64) -> Alert {
    Alert {
        id: id.into(), kind, state, ts, agent: "claude".into(), sessions: vec!["s1".into()],
        project: Some(PROJECT.into()), subject: "Bash".into(), count: Some(4),
    }
}

fn ev(session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.project = Some(PROJECT.into());
    e
}

fn tool(session: &str, ts: u64, name: &str) -> AgentEvent {
    let mut e = ev(session, ts, Kind::ToolStart);
    e.tool = Some(name.into());
    e
}

fn finish_a_turn(log: &AwayLog, session: &str, now: u64) {
    log.on_event(&ev(session, now - 5_000, Kind::Prompt), now);
    log.on_event(&tool(session, now - 3_000, "Edit"), now);
    let mut done = ev(session, now, Kind::Message);
    done.text = Some("AETHER:TASK_DONE".into());
    log.on_event(&done, now);
    log.on_event(&ev(session, now, Kind::TurnEnd), now);
}

#[test]
fn a_relevant_question_is_logged_as_blocked_not_finished() {
    let log = AwayLog::new(T0);
    log.on_event(&ev("s", T0, Kind::Prompt), T0);
    log.on_event(&tool("s", T0 + 1, "Edit"), T0 + 1);
    let mut question = ev("s", T0 + 2, Kind::TurnEnd);
    question.asks = true;
    log.on_event(&question, question.ts);
    log.on_event(&question, question.ts);
    assert_eq!(log.entries(), vec![Entry {
        id: format!("asks:s:{}", question.ts), kind: RowKind::Blocked, ts: question.ts,
        agent: "claude".into(), project: Some(PROJECT.into()), subject: String::new(),
        count: None, session: Some("s".into()), resolved: false,
    }]);
}

fn usage(percent: f64, resets: Option<u64>, updated: u64) -> PlanUsage {
    PlanUsage {
        agent: Agent::Claude,
        plan: None,
        windows: vec![UsageWindow { label: "5 hours".into(), used_percent: percent, window_mins: None, resets_at: resets }],
        updated_ms: updated,
        source: "test".into(),
    }
}

// ---- the pure summary ----------------------------------------------------------------------------------------

#[test]
fn the_first_time_there_is_no_summary_to_give() {
    let s = away_summary(None, T0, 0, &[entry("a", RowKind::Red, T0)], &[], &[], &coverage());
    assert!(s.first_run);
    assert!(s.rows.is_empty());
    assert_eq!(s.more, 0);
    assert_eq!(s.since, None);
}

#[test]
fn rows_go_red_then_blocked_then_finished_newest_first_and_stop_at_five_with_the_rest_counted() {
    let entries = [
        entry("f1", RowKind::Finished, T0 + 9 * MIN),
        entry("b1", RowKind::Blocked, T0 + 1 * MIN),
        entry("r1", RowKind::Red, T0 + 2 * MIN),
        entry("f2", RowKind::Finished, T0 + 3 * MIN),
        entry("r2", RowKind::Red, T0 + 5 * MIN),
        entry("b2", RowKind::Blocked, T0 + 4 * MIN),
        entry("r3", RowKind::Red, T0 + 1 * MIN),
    ];
    let s = summary(&entries);
    assert_eq!(ids(&s), vec!["r2", "r1", "r3", "b2", "b1"], "red, then blocked, newest first inside each");
    assert_eq!(s.more, 2, "the two finished ones are only counted");
    assert!(!s.first_run);
}

#[test]
fn exactly_five_rows_say_nothing_about_more_and_one_extra_says_one() {
    let five: Vec<Entry> = (0..5).map(|i| entry(&format!("e{i}"), RowKind::Finished, T0 + 1 + i)).collect();
    let s = summary(&five);
    assert_eq!((s.rows.len(), s.more), (5, 0));
    let mut six = five.clone();
    six.push(entry("e5", RowKind::Finished, T0 + 100));
    let s = summary(&six);
    assert_eq!((s.rows.len(), s.more), (5, 1));
}

#[test]
fn only_what_happened_after_the_last_look_and_up_to_now_counts() {
    let now = T0 + 10 * MIN;
    let entries = [
        entry("at-since", RowKind::Red, T0),
        entry("just-after", RowKind::Red, T0 + 1),
        entry("at-now", RowKind::Red, now),
        entry("future", RowKind::Red, now + 1),
        entry("before", RowKind::Red, T0 - 1),
    ];
    let s = away_summary(Some(T0), now, 0, &entries, &[], &[], &coverage());
    assert_eq!(ids(&s), vec!["at-now", "just-after"]);
}

#[test]
fn the_same_condition_is_one_row_with_its_latest_time_and_ties_are_ordered_by_id() {
    let s = summary(&[entry("x", RowKind::Blocked, T0 + 100), entry("x", RowKind::Blocked, T0 + 200)]);
    assert_eq!(ids(&s), vec!["x"]);
    assert_eq!(s.rows[0].ts, T0 + 200);
    let s = summary(&[entry("b", RowKind::Red, T0 + 5), entry("a", RowKind::Red, T0 + 5), entry("c", RowKind::Red, T0 + 5)]);
    assert_eq!(ids(&s), vec!["a", "b", "c"]);
}

#[test]
fn a_row_shows_only_the_folder_name_and_a_one_line_bounded_subject() {
    let mut e = entry("r", RowKind::Red, T0 + 1);
    e.subject = format!("line one\nline two\u{7}{}", "x".repeat(300));
    let s = summary(&[e]);
    let row = &s.rows[0];
    assert_eq!(row.folder, "proj", "never the full path");
    assert!(!row.subject.contains('\n') && !row.subject.contains('\u{7}'), "{:?}", row.subject);
    assert_eq!(row.subject.chars().count(), 120);
    assert!(row.subject.starts_with("line oneline two"));
    let mut none = entry("n", RowKind::Red, T0 + 1);
    none.project = None;
    assert_eq!(summary(&[none]).rows[0].folder, "");
}

#[test]
fn a_finished_row_carries_the_modified_file_count_and_turns_of_its_session_and_never_a_made_up_zero() {
    let mut with_record = entry("f1", RowKind::Finished, T0 + 1);
    with_record.session = Some("s1".into());
    let mut without = entry("f2", RowKind::Finished, T0 + 2);
    without.session = Some("unknown".into());
    let mut red = entry("r1", RowKind::Red, T0 + 3);
    red.session = Some("s1".into());
    let mut clean = entry("f3", RowKind::Finished, T0 + 4);
    clean.session = Some("s2".into());
    let sessions = [
        record("s1", None, 3, &[("a.rs", "modified"), ("b.rs", "modified"), ("c.rs", "read")], None),
        record("s2", None, 1, &[("c.rs", "read")], None),
    ];
    let s = away_summary(Some(T0), T0 + 10 * MIN, 0, &[with_record, without, red, clean], &sessions, &[], &coverage());
    let by = |id: &str| s.rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!((by("f1").files, by("f1").turns), (Some(2), Some(3)), "only modified files count");
    assert_eq!((by("f2").files, by("f2").turns), (None, None), "no record is not zero");
    assert_eq!((by("f3").files, by("f3").turns), (Some(0), Some(1)), "a record with nothing modified is a real zero");
    assert_eq!((by("r1").files, by("r1").turns), (None, None), "only finished rows carry them");
}

#[test]
fn after_a_restart_the_sessions_closed_while_nobody_watched_come_back_from_storage_and_say_so() {
    let observed_from = T0 + 6 * MIN;
    let mut in_log = entry("f-live", RowKind::Finished, T0 + 7 * MIN);
    in_log.session = Some("live".into());
    let closed = [
        record("old", None, 4, &[("a.rs", "modified")], Some(T0 + 2 * MIN)),
        record("before-since", None, 1, &[], Some(T0)),
        record("after-start", None, 1, &[], Some(observed_from + 1)),
        record("child", Some("old"), 1, &[], Some(T0 + 3 * MIN)),
        record("live", None, 2, &[], Some(T0 + 5 * MIN)),
        record("never-closed", None, 2, &[], None),
    ];
    let s = away_summary(Some(T0), T0 + 10 * MIN, observed_from, &[in_log], &[], &closed, &coverage());
    assert!(s.partial);
    assert_eq!(s.observed_from, observed_from);
    assert_eq!(ids(&s), vec!["f-live", "stored:old"]);
    let stored = &s.rows[1];
    assert!(stored.from_storage && !s.rows[0].from_storage);
    assert_eq!((stored.kind, stored.ts, stored.turns, stored.files), (RowKind::Finished, T0 + 2 * MIN, Some(4), Some(1)));
    assert_eq!(stored.agent, "claude");
    assert_eq!(stored.folder, "proj");
}

#[test]
fn when_the_whole_time_was_watched_nothing_is_rebuilt_from_storage() {
    let closed = [record("old", None, 4, &[], Some(T0 + 2 * MIN))];
    let s = away_summary(Some(T0), T0 + 10 * MIN, T0, &[], &[], &closed, &coverage());
    assert!(!s.partial);
    assert!(s.rows.is_empty());
    let s = away_summary(Some(T0), T0 + 10 * MIN, 0, &[], &[], &closed, &coverage());
    assert!(!s.partial);
    assert!(s.rows.is_empty());
}

#[test]
fn nothing_to_report_is_only_calm_when_something_was_actually_watched() {
    let now = T0 + 10 * MIN;
    let watched = away_summary(Some(T0), now, 0, &[], &[], &[], &coverage());
    assert!(watched.observed && !watched.partial && watched.rows.is_empty());
    let since_start = away_summary(Some(T0), now, T0 + 5 * MIN, &[], &[], &[], &coverage());
    assert!(since_start.observed && since_start.partial, "watched, but only part of the time");
    let before_the_start = away_summary(Some(T0), now, now, &[], &[], &[], &coverage());
    assert!(!before_the_start.observed, "the app started just now: it watched nothing yet");
    let in_the_future = away_summary(Some(now), now, T0, &[], &[], &[], &coverage());
    assert!(!in_the_future.observed, "looked at just now: no time went by");
}

#[test]
fn what_cannot_be_seen_is_listed_by_what_and_agent_in_a_fixed_order() {
    let s = summary(&[]);
    assert_eq!(
        s.not_observed,
        vec![
            NotObserved { what: "blocked", agents: vec!["Codex", "OpenCode", "Antigravity"] },
            NotObserved { what: "loops", agents: vec!["Codex", "OpenCode", "Antigravity"] },
            NotObserved { what: "quota", agents: vec!["OpenCode", "Antigravity"] },
        ]
    );
    let mut all = coverage();
    for c in all.iter_mut() { c.blocked = true; c.loops = crate::notify::Support::Yes; c.quota = true; }
    let s = away_summary(Some(T0), T0 + MIN, 0, &[], &[], &[], &all);
    assert!(s.not_observed.is_empty(), "an agent that reports everything adds no line");
    let s = away_summary(Some(T0), T0 + MIN, 0, &[], &[], &[], &[]);
    assert!(s.not_observed.is_empty(), "no coverage table, nothing to claim");
}

#[test]
fn the_summary_serializes_with_the_camel_case_names_the_window_reads() {
    let mut e = entry("quota:claude:5 hours:1", RowKind::Red, T0 + 1);
    e.project = None;
    let v = serde_json::to_value(summary(&[e])).unwrap();
    for key in ["since", "now", "firstRun", "observed", "partial", "observedFrom", "rows", "more", "notObserved"] {
        assert!(v.get(key).is_some(), "{key} missing in {v}");
    }
    let row = &v["rows"][0];
    for key in ["id", "kind", "ts", "agent", "folder", "subject", "count", "files", "turns", "resolved", "fromStorage"] {
        assert!(row.get(key).is_some(), "{key} missing in {row}");
    }
    assert_eq!(row["kind"], "red");
    assert_eq!(v["notObserved"][0]["what"], "blocked");
}

// ---- the log ------------------------------------------------------------------------------------------------

#[test]
fn a_block_and_a_loop_are_remembered_and_collisions_and_stalls_are_not() {
    let log = AwayLog::new(T0);
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, "blocked:s1", T0 + 1));
    log.on_alert(&alert(AlertKind::ExecutionLoop, AlertState::Open, "loop:s1", T0 + 2));
    log.on_alert(&alert(AlertKind::FileCollision, AlertState::Open, "collision:s1", T0 + 3));
    log.on_alert(&alert(AlertKind::StalledSession, AlertState::Open, "stalled:s1", T0 + 4));
    let got = log.entries();
    assert_eq!(got.iter().map(|e| (e.id.as_str(), e.kind)).collect::<Vec<_>>(), vec![("blocked:s1", RowKind::Blocked), ("loop:s1", RowKind::Red)]);
    assert_eq!((got[0].agent.as_str(), got[0].project.as_deref(), got[0].subject.as_str(), got[0].count), ("claude", Some(PROJECT), "Bash", Some(4)));
    assert!(!got[0].resolved);
}

#[test]
fn a_resolved_alert_stays_in_the_log_marked_and_a_new_occurrence_reopens_it() {
    let log = AwayLog::new(T0);
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, "blocked:s1", T0 + 1));
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Resolved, "blocked:s1", T0 + 5));
    let got = log.entries();
    assert_eq!(got.len(), 1);
    assert!(got[0].resolved);
    assert_eq!(got[0].ts, T0 + 1, "resolving does not move the time the block was found");
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, "blocked:s1", T0 + 9));
    let got = log.entries();
    assert_eq!(got.len(), 1, "same condition, same entry");
    assert!(!got[0].resolved);
    assert_eq!(got[0].ts, T0 + 9);
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Resolved, "never-seen", T0 + 10));
    assert_eq!(log.entries().len(), 1, "resolving something never seen adds nothing");
}

#[test]
fn a_relevant_root_turn_end_is_remembered_with_its_session_and_the_rest_is_not() {
    let log = AwayLog::new(T0);
    finish_a_turn(&log, "s1", T0 + 20 * MIN);
    let got = log.entries();
    assert_eq!(got.len(), 1);
    let e = &got[0];
    assert_eq!((e.id.as_str(), e.kind, e.ts, e.session.as_deref()), (format!("finished:s1:{}", T0 + 20 * MIN).as_str(), RowKind::Finished, T0 + 20 * MIN, Some("s1")));
    assert_eq!((e.agent.as_str(), e.project.as_deref()), ("claude", Some(PROJECT)));

    let quiet = AwayLog::new(T0);
    quiet.on_event(&ev("t", T0 + 100, Kind::Prompt), T0 + 100);
    quiet.on_event(&ev("t", T0 + 200, Kind::TurnEnd), T0 + 200);
    assert!(quiet.entries().is_empty(), "a trivial turn is not news");

    let sub = AwayLog::new(T0);
    sub.on_event(&ev("u", T0 + 100, Kind::Prompt), T0 + 100);
    sub.on_event(&tool("u", T0 + 150, "Edit"), T0 + 150);
    let mut end = ev("u", T0 + 200, Kind::TurnEnd);
    end.actor = Some("Explore".into());
    end.actor_id = Some("a1".into());
    sub.on_event(&end, T0 + 200);
    assert!(sub.entries().is_empty(), "a sub-agent turn end is not the session finishing");

    let replay = AwayLog::new(T0);
    replay.on_event(&ev("v", 1_000, Kind::Prompt), T0 + 20 * MIN);
    replay.on_event(&tool("v", 2_000, "Edit"), T0 + 20 * MIN);
    replay.on_event(&ev("v", 3_000, Kind::TurnEnd), T0 + 20 * MIN);
    assert!(replay.entries().is_empty(), "replayed history is not what happened while you were away");
}

#[test]
fn a_quota_nearly_spent_is_remembered_once_per_window_and_a_reset_or_low_one_is_not() {
    let log = AwayLog::new(T0);
    log.on_usage(&usage(95.0, Some(T0 + 60 * MIN), T0 + MIN), T0 + MIN);
    log.on_usage(&usage(97.0, Some(T0 + 60 * MIN), T0 + 2 * MIN), T0 + 2 * MIN);
    let got = log.entries();
    assert_eq!(got.len(), 1, "the same window is one entry");
    assert_eq!((got[0].kind, got[0].agent.as_str(), got[0].project.clone()), (RowKind::Red, "claude", None));
    assert!(got[0].id.starts_with("quota:claude:5 hours:"), "{}", got[0].id);
    assert_eq!(got[0].ts, T0 + MIN, "the first time it was seen over the line");

    log.on_usage(&usage(95.0, Some(T0 + 120 * MIN), T0 + 3 * MIN), T0 + 3 * MIN);
    assert_eq!(log.entries().len(), 2, "a new window is a new entry");

    let other = AwayLog::new(T0);
    other.on_usage(&usage(89.0, Some(T0 + 60 * MIN), T0 + MIN), T0 + MIN);
    other.on_usage(&usage(95.0, Some(T0), T0 + MIN), T0 + MIN);
    other.on_usage(&usage(95.0, Some(T0 + 60 * MIN), T0 - 30 * MIN), T0 + MIN);
    assert!(other.entries().is_empty(), "under the line, already reset or stale: nothing");
}

#[test]
fn the_log_keeps_the_newest_two_hundred_and_remembers_when_it_started() {
    let log = AwayLog::new(T0);
    assert_eq!(log.started_ms(), T0);
    for i in 0..250u64 {
        log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, &format!("blocked:s{i}"), T0 + i));
    }
    let got = log.entries();
    assert_eq!(got.len(), MAX_LOG);
    assert_eq!(got.first().unwrap().id, "blocked:s50");
    assert_eq!(got.last().unwrap().id, "blocked:s249");
    assert_eq!(log.started_ms(), T0);
}

// ---- composing the sources -----------------------------------------------------------------------------------

fn memory_with_closed(id: &str, closed_at: u64) -> Memory {
    let m = Memory::open_in_memory().unwrap();
    close(&m, id, closed_at);
    m
}

fn close(m: &Memory, id: &str, closed_at: u64) {
    m.observe(&ev(id, closed_at - 100, Kind::SessionStart));
    m.observe(&ev(id, closed_at - 50, Kind::TurnEnd));
    m.observe(&ev(id, closed_at, Kind::SessionEnd));
}

#[test]
fn without_a_database_or_a_first_look_there_is_nothing_to_summarise() {
    let log = AwayLog::new(T0);
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, "blocked:s1", T0 + 1));
    let none = current(None, &log, T0 + 10 * MIN);
    assert!(none.first_run && none.rows.is_empty() && none.since.is_none());
    let m = Memory::open_in_memory().unwrap();
    let first = current(Some(&m), &log, T0 + 10 * MIN);
    assert!(first.first_run && first.rows.is_empty(), "never looked: no baseline to compare with");
    assert_eq!(first.observed_from, T0);
}

#[test]
fn the_summary_is_what_the_log_saw_after_the_last_look_with_the_stored_facts_of_each_session() {
    let m = Memory::open_in_memory().unwrap();
    m.observe(&ev("s1", T0 + 19 * MIN, Kind::SessionStart));
    let mut edit = tool("s1", T0 + 19 * MIN + 1, "Edit");
    edit.detail = Some("src/lib.rs (+1/-0)".into());
    m.observe(&edit);
    m.observe(&ev("s1", T0 + 20 * MIN, Kind::TurnEnd));
    m.set_last_seen(T0 + MIN).unwrap();
    let log = AwayLog::new(T0);
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, "blocked:old", T0 - 5));
    log.on_alert(&alert(AlertKind::UnattendedBlock, AlertState::Open, "blocked:new", T0 + 2 * MIN));
    finish_a_turn(&log, "s1", T0 + 20 * MIN);
    let s = current(Some(&m), &log, T0 + 30 * MIN);
    assert!(!s.first_run && !s.partial && s.observed);
    assert_eq!(s.since, Some(T0 + MIN));
    assert_eq!(ids(&s), vec!["blocked:new", &format!("finished:s1:{}", T0 + 20 * MIN)]);
    let finished = &s.rows[1];
    assert_eq!((finished.files, finished.turns), (Some(1), Some(1)), "the stored record of that session");
    assert!(!s.not_observed.is_empty(), "what cannot be seen is always said");
}

#[test]
fn a_run_that_started_after_the_last_look_adds_the_sessions_closed_in_between_and_only_those() {
    let since = T0;
    let started = T0 + 10 * MIN;
    let m = memory_with_closed("gap", T0 + 5 * MIN);
    close(&m, "before", T0 - 5 * MIN);
    close(&m, "later", started + MIN);
    m.set_last_seen(since).unwrap();
    let log = AwayLog::new(started);
    let s = current(Some(&m), &log, started + 20 * MIN);
    assert!(s.partial);
    assert_eq!(ids(&s), vec!["stored:gap"]);
    assert!(s.rows[0].from_storage);

    let whole = AwayLog::new(since);
    let s = current(Some(&m), &whole, started + 20 * MIN);
    assert!(!s.partial);
    assert!(s.rows.is_empty(), "watched the whole time: stored sessions are not repeated as news");
}

#[test]
fn a_session_closed_at_the_very_instant_the_run_started_is_still_rebuilt_from_storage() {
    let observed_from = T0 + 6 * MIN;
    let closed = [record("edge", None, 2, &[], Some(observed_from))];
    let s = away_summary(Some(T0), T0 + 10 * MIN, observed_from, &[], &[], &closed, &coverage());
    assert_eq!(ids(&s), vec!["stored:edge"]);
}

#[test]
fn an_agent_that_cannot_detect_loops_is_listed_just_like_one_not_yet_measured() {
    let mut cov = coverage();
    for c in cov.iter_mut() { c.blocked = true; c.quota = true; c.loops = crate::notify::Support::Yes; }
    cov[0].loops = crate::notify::Support::No;
    cov[1].loops = crate::notify::Support::Unmeasured;
    let s = away_summary(Some(T0), T0 + MIN, 0, &[], &[], &[], &cov);
    assert_eq!(s.not_observed, vec![NotObserved { what: "loops", agents: vec![cov[0].label, cov[1].label] }]);
}

/// bandeja-riel-orbita S15, L18 («1, si»): a session that stopped with an error is told, worst first, once per session
/// with its latest error; a sub-agent's error and replayed history are not.
#[test]
fn a_root_session_that_stops_with_an_error_is_one_red_row_with_its_latest_error() {
    let log = AwayLog::new(T0);
    let mut first = ev("s1", T0 + MIN, Kind::Error);
    first.detail = Some("API Error: 529 overloaded".into());
    log.on_event(&first, T0 + MIN);
    let mut again = ev("s1", T0 + 2 * MIN, Kind::Error);
    again.detail = Some("API Error: 500".into());
    log.on_event(&again, T0 + 2 * MIN);
    let got = log.entries();
    assert_eq!(got.len(), 1, "one row per session: {got:?}");
    let e = &got[0];
    assert_eq!((e.id.as_str(), e.kind, e.ts, e.session.as_deref(), e.subject.as_str()), ("error:s1", RowKind::Red, T0 + 2 * MIN, Some("s1"), "API Error: 500"));

    let mut sub = ev("s2", T0 + MIN, Kind::Error);
    sub.parent_session_id = Some("s1".into());
    log.on_event(&sub, T0 + MIN);
    let mut agent = ev("s3", T0 + MIN, Kind::Error);
    agent.actor_id = Some("a1".into());
    log.on_event(&agent, T0 + MIN);
    log.on_event(&ev("s4", 1_000, Kind::Error), T0 + 20 * MIN);
    assert_eq!(log.entries().len(), 1, "a sub-agent's error and replayed history are not news");
}

/// bandeja-riel-orbita S15: what the observer answers a client that asks since when the user last looked: the rows of
/// the summary, how many more and whether part of the time was not watched; nothing to say says nothing.
#[test]
fn the_report_for_a_client_is_the_summary_since_the_given_look() {
    let log = AwayLog::new(T0);
    log.on_event(&ev("s1", T0 + 2 * MIN, Kind::Error), T0 + 2 * MIN);
    finish_a_turn(&log, "s2", T0 + 20 * MIN);
    let r = report(None, &log, T0 + MIN, T0 + 30 * MIN);
    assert_eq!(r.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["error:s1".to_string(), format!("finished:s2:{}", T0 + 20 * MIN)]);
    assert_eq!((r.more, r.partial), (0, false));
    assert!(report(None, &log, T0 + 25 * MIN, T0 + 30 * MIN).rows.is_empty(), "nothing after the look");
    let wire = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<AwayReport>(&wire).unwrap(), r, "it crosses the pipe whole");
}
