use super::*;
use crate::model::Agent;

const NOW: u64 = 10_000_000;

fn monitor() -> (Monitor, Arc<Mutex<Vec<Alert>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    (Monitor::new(Arc::new(move |a: &Alert| sink.lock().unwrap().push(a.clone()))), seen)
}

fn ev(agent: Agent, session: &str, kind: Kind, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(agent, session, ts, kind);
    e.project = Some("/w/p".into());
    e
}

fn edit(agent: Agent, session: &str, path: &str, ts: u64) -> AgentEvent {
    let mut e = ev(agent, session, Kind::ToolStart, ts);
    e.tool = Some("Edit".into());
    e.detail = Some(path.into());
    e
}

fn bash(session: &str, kind: Kind, command: &str, call: &str, status: Option<Status>, ts: u64) -> AgentEvent {
    let mut e = ev(Agent::Claude, session, kind, ts);
    e.tool = Some("Bash".into());
    e.detail = Some(command.into());
    e.call_id = Some(call.into());
    e.status = status;
    e
}

fn kinds(seen: &Arc<Mutex<Vec<Alert>>>) -> Vec<(AlertKind, AlertState)> {
    seen.lock().unwrap().iter().map(|a| (a.kind, a.state)).collect()
}

#[test]
fn two_unrelated_sessions_editing_the_same_file_within_five_minutes_collide() {
    let (m, seen) = monitor();
    // The same file with the other slash; Windows also ignores the letter case, other systems do not.
    let spelled = if cfg!(windows) { "SRC\\lib.rs" } else { "src\\lib.rs" };
    m.observe_at(&edit(Agent::Claude, "claude-1", "src/lib.rs", NOW - 100_000), NOW - 100_000);
    assert!(kinds(&seen).is_empty(), "one editor is not a collision");
    m.observe_at(&edit(Agent::Codex, "codex-1", spelled, NOW - 10_000), NOW - 10_000);
    let alerts = seen.lock().unwrap().clone();
    assert_eq!(alerts.len(), 1);
    let a = &alerts[0];
    assert_eq!((a.kind, a.state), (AlertKind::FileCollision, AlertState::Open));
    assert_eq!(a.sessions, vec!["claude-1".to_string(), "codex-1".to_string()]);
    assert_eq!(a.subject, spelled);
    assert_eq!(a.project.as_deref(), Some("/w/p"));
    // The same pair on the same file does not alert again while the first one is open.
    m.observe_at(&edit(Agent::Claude, "claude-1", "src/lib.rs", NOW - 5_000), NOW - 5_000);
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert_eq!(m.open_alerts().len(), 1);
}

#[test]
fn relative_edits_are_scoped_to_the_checkout_and_match_absolute_paths() {
    let (m, seen) = monitor();
    m.observe_at(&edit(Agent::Claude, "one", "src/lib.rs", NOW - 2_000), NOW - 2_000);
    let mut other = edit(Agent::Codex, "other", "src/lib.rs", NOW - 1_000);
    other.project = Some("/w/other".into());
    m.observe_at(&other, NOW - 1_000);
    assert!(kinds(&seen).is_empty(), "same relative name in a different repository");
    m.observe_at(&edit(Agent::Codex, "same", "/w/p/src/lib.rs", NOW), NOW);
    let alerts = seen.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].sessions, ["one", "same"]);
}

#[cfg(unix)]
#[test]
fn files_whose_names_differ_only_in_case_are_different_files_on_unix() {
    let (m, seen) = monitor();
    m.observe_at(&edit(Agent::Claude, "claude-1", "src/lib.rs", NOW - 100_000), NOW - 100_000);
    m.observe_at(&edit(Agent::Codex, "codex-1", "SRC/lib.rs", NOW - 10_000), NOW - 10_000);
    assert!(kinds(&seen).is_empty(), "SRC/lib.rs is not src/lib.rs here");
}

#[test]
fn edits_further_apart_than_the_window_reads_and_the_same_session_never_collide() {
    let (m, seen) = monitor();
    m.observe_at(&edit(Agent::Claude, "a", "src/x.rs", NOW - 50_000), NOW - 50_000);
    let mut read = ev(Agent::Codex, "b", Kind::ToolStart, NOW - 40_000);
    read.tool = Some("Read".into());
    read.detail = Some("src/x.rs".into());
    m.observe_at(&read, NOW - 40_000);
    m.observe_at(&edit(Agent::Claude, "a", "src/x.rs", NOW - 30_000), NOW - 30_000);
    assert!(kinds(&seen).is_empty(), "a read is not an edit, and one session is not a collision");
    // Outside the window: the first edit has aged out when the second arrives.
    let (m, seen) = monitor();
    let t = NOW - COLLISION_WINDOW_MS - 1_000;
    m.observe_at(&edit(Agent::Claude, "a", "src/y.rs", t), t);
    m.tick_at(NOW);
    m.observe_at(&edit(Agent::Codex, "b", "src/y.rs", NOW - 100), NOW - 100);
    assert!(kinds(&seen).is_empty());
}

#[test]
fn a_caller_and_the_agent_it_started_share_files_without_a_collision() {
    let (m, seen) = monitor();
    m.observe_at(&edit(Agent::Claude, "parent", "src/z.rs", NOW - 2_000), NOW - 2_000);
    let mut child = edit(Agent::Codex, "child", "src/z.rs", NOW - 1_000);
    child.parent_session_id = Some("parent".into());
    m.observe_at(&child, NOW - 1_000);
    assert!(kinds(&seen).is_empty());
}

#[test]
fn a_collision_is_resolved_once_the_window_has_passed() {
    let (m, seen) = monitor();
    m.observe_at(&edit(Agent::Claude, "a", "src/w.rs", NOW - 2_000), NOW - 2_000);
    m.observe_at(&edit(Agent::Codex, "b", "src/w.rs", NOW - 1_000), NOW - 1_000);
    m.tick_at(NOW + COLLISION_WINDOW_MS - 2_000);
    assert_eq!(m.open_alerts().len(), 1, "still current");
    m.tick_at(NOW + COLLISION_WINDOW_MS + 1);
    assert!(m.open_alerts().is_empty());
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::FileCollision, AlertState::Resolved)));
}

#[test]
fn three_identical_failures_in_a_row_are_a_loop_and_a_success_ends_it() {
    let (m, seen) = monitor();
    let mut t = NOW - 30_000;
    for i in 0..3 {
        m.observe_at(&bash("s", Kind::ToolStart, "npm test", &format!("c{i}"), None, t), t);
        t += 1_000;
        m.observe_at(&bash("s", Kind::ToolEnd, "", &format!("c{i}"), Some(Status::Error), t), t);
        t += 1_000;
        assert_eq!(seen.lock().unwrap().len(), usize::from(i == 2), "the alert opens at the third failure, not before");
    }
    let a = seen.lock().unwrap()[0].clone();
    assert_eq!((a.kind, a.count, a.subject.as_str()), (AlertKind::ExecutionLoop, Some(3), "Bash"));
    assert_eq!(a.sessions, vec!["s".to_string()]);
    m.observe_at(&bash("s", Kind::ToolStart, "npm test", "ok", None, t), t);
    m.observe_at(&bash("s", Kind::ToolEnd, "npm test", "ok", Some(Status::Ok), t + 500), t + 500);
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::ExecutionLoop, AlertState::Resolved)));
    assert!(m.open_alerts().is_empty());
}

#[test]
fn failures_of_different_commands_or_broken_by_a_success_do_not_make_a_loop() {
    let (m, seen) = monitor();
    let mut t = NOW - 60_000;
    let mut fail = |m: &Monitor, cmd: &str, call: &str, status: Status| {
        m.observe_at(&bash("s", Kind::ToolStart, cmd, call, None, t), t);
        t += 500;
        m.observe_at(&bash("s", Kind::ToolEnd, cmd, call, Some(status), t), t);
        t += 500;
    };
    fail(&m, "npm test", "1", Status::Error);
    fail(&m, "npm run build", "2", Status::Error);
    fail(&m, "npm test", "3", Status::Error);
    fail(&m, "npm test", "4", Status::Error);
    fail(&m, "npm test", "5", Status::Ok);
    fail(&m, "npm test", "6", Status::Error);
    fail(&m, "npm test", "7", Status::Error);
    assert!(kinds(&seen).is_empty());
}

#[test]
fn an_open_tool_with_no_events_for_ten_minutes_is_stalled_and_any_event_clears_it() {
    let (m, seen) = monitor();
    m.observe_at(&bash("s", Kind::ToolStart, "cargo build", "c1", None, NOW - 1_000), NOW - 1_000);
    m.tick_at(NOW + STALL_MS - 2_000);
    assert!(kinds(&seen).is_empty(), "not yet");
    m.tick_at(NOW + STALL_MS + 1);
    let a = seen.lock().unwrap()[0].clone();
    assert_eq!((a.kind, a.subject.as_str(), a.sessions.clone()), (AlertKind::StalledSession, "Bash", vec!["s".to_string()]));
    m.tick_at(NOW + STALL_MS + 2);
    assert_eq!(seen.lock().unwrap().len(), 1, "announced once");
    let later = NOW + STALL_MS + 5_000;
    m.observe_at(&bash("s", Kind::ToolEnd, "cargo build", "c1", Some(Status::Ok), later), later);
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::StalledSession, AlertState::Resolved)));
}

#[test]
fn a_session_with_no_open_tool_is_never_stalled_however_quiet_it_is() {
    let (m, seen) = monitor();
    m.observe_at(&bash("s", Kind::ToolStart, "ls", "c1", None, NOW - 1_000), NOW - 1_000);
    m.observe_at(&bash("s", Kind::ToolEnd, "ls", "c1", Some(Status::Ok), NOW - 500), NOW - 500);
    m.tick_at(NOW + STALL_MS * 3);
    assert!(kinds(&seen).is_empty());
}

#[test]
fn a_permission_request_waiting_three_minutes_is_an_unattended_block_until_the_session_moves() {
    let (m, seen) = monitor();
    let mut ask = ev(Agent::Opencode, "s", Kind::PermissionRequest, NOW - 1_000);
    ask.tool = Some("Bash".into());
    m.observe_at(&ask, NOW - 1_000);
    m.tick_at(NOW + BLOCK_MS - 2_000);
    assert!(kinds(&seen).is_empty());
    m.tick_at(NOW + BLOCK_MS + 1);
    let a = seen.lock().unwrap()[0].clone();
    assert_eq!((a.kind, a.agent.as_str(), a.ts), (AlertKind::UnattendedBlock, "opencode", NOW - 1_000));
    let later = NOW + BLOCK_MS + 10;
    m.observe_at(&ev(Agent::Opencode, "s", Kind::ToolStart, later), later);
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::UnattendedBlock, AlertState::Resolved)));
    assert!(m.open_alerts().is_empty());
}

#[test]
fn a_blocked_session_is_reported_as_blocked_only_never_also_as_stalled() {
    let (m, seen) = monitor();
    m.observe_at(&bash("s", Kind::ToolStart, "rm -rf build", "c1", None, NOW - 1_000), NOW - 1_000);
    m.observe_at(&ev(Agent::Claude, "s", Kind::PermissionRequest, NOW - 900), NOW - 900);
    m.tick_at(NOW + STALL_MS + 1);
    assert_eq!(kinds(&seen), vec![(AlertKind::UnattendedBlock, AlertState::Open)]);
}

#[test]
fn replayed_history_and_radars_own_inference_sessions_never_raise_alerts() {
    let (m, seen) = monitor();
    // Old events (a watcher replaying a transcript) and backfill ids are history, not news.
    let old = NOW - FRESH_MS - 1;
    m.observe_at(&edit(Agent::Claude, "a", "src/h.rs", old), NOW);
    m.observe_at(&edit(Agent::Codex, "b", "src/h.rs", old - 10), NOW);
    let mut bf = edit(Agent::Codex, "c", "src/h.rs", NOW - 5);
    bf.id = format!("bf-{}", bf.id);
    m.observe_at(&bf, NOW);
    let mut ask = ev(Agent::Claude, "d", Kind::PermissionRequest, old);
    ask.tool = Some("Bash".into());
    m.observe_at(&ask, NOW);
    m.tick_at(NOW + BLOCK_MS * 10);
    assert!(kinds(&seen).is_empty(), "{:?}", seen.lock().unwrap());
    // Radar's own AGY run: an open tool in it must not be reported as a stalled agent.
    let mut own = ev(Agent::Agy, "agy:own", Kind::Prompt, NOW - 10);
    own.text = Some(format!("{INFERENCE_MARKER}\nsummarise"));
    m.observe_at(&own, NOW);
    m.observe_at(&bash("agy:own", Kind::ToolStart, "x", "c", None, NOW - 5), NOW);
    m.tick_at(NOW + STALL_MS * 2);
    assert!(kinds(&seen).is_empty());
}

#[test]
fn the_alert_wire_shape_is_stable_and_carries_structure_not_free_text() {
    let (m, seen) = monitor();
    m.observe_at(&edit(Agent::Claude, "a", "src/key.rs", NOW - 2_000), NOW - 2_000);
    m.observe_at(&edit(Agent::Codex, "b", "src/key.rs", NOW - 1_000), NOW - 1_000);
    let a = seen.lock().unwrap()[0].clone();
    let json = serde_json::to_value(&a).unwrap();
    assert_eq!(json["kind"], "file_collision");
    assert_eq!(json["state"], "open");
    assert!(json.get("count").is_none() && json["sessions"].as_array().unwrap().len() == 2);
}

#[test]
fn idle_sessions_are_forgotten_and_their_alerts_resolved() {
    let (m, seen) = monitor();
    m.observe_at(&bash("s", Kind::ToolStart, "x", "c", None, NOW), NOW);
    m.tick_at(NOW + STALL_MS + 1);
    assert_eq!(m.open_alerts().len(), 1);
    m.tick_at(NOW + IDLE_EVICT_MS + 1);
    assert!(m.open_alerts().is_empty());
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::StalledSession, AlertState::Resolved)));
    assert!(m.state.lock().unwrap().sessions.is_empty());
}

// odd/tasks/aether-c2-observability-parity.md S7: a stalled session of a harness with no live permission signal says so.
fn stalled_alert(agent: Agent, session: &str) -> Alert {
    let (m, seen) = monitor();
    let mut start = ev(agent, session, Kind::ToolStart, NOW - STALL_MS - 60_000);
    start.tool = Some("Bash".into());
    m.observe_at(&start, NOW - STALL_MS - 60_000);
    m.tick_at(NOW);
    let alerts = seen.lock().unwrap().clone();
    alerts.into_iter().find(|a| a.kind == AlertKind::StalledSession).expect("a stalled alert")
}

#[test]
fn a_screen_heuristic_cannot_rule_out_an_unseen_approval_on_a_stalled_session() {
    for agent in [Agent::Codex, Agent::Opencode, Agent::Agy] {
        let a = stalled_alert(agent, "s");
        let detail = a.detail().unwrap_or_else(|| panic!("{agent:?} has no native permission hook"));
        assert_eq!(detail, format!("no se puede descartar una aprobación pendiente: {} solo tiene heurística PTY en terminales alojadas", a.agent));
    }
}

#[test]
fn a_stalled_alert_of_claude_has_no_such_caveat_and_still_fires_the_same_way() {
    let a = stalled_alert(Agent::Claude, "s");
    assert_eq!((a.kind, a.state, a.subject.as_str(), a.agent.as_str()), (AlertKind::StalledSession, AlertState::Open, "Bash", "claude"));
    assert_eq!(a.detail(), None, "Claude's PermissionRequest hook would have blocked it instead");
}

#[test]
fn only_stalled_alerts_carry_the_caveat() {
    let mut a = stalled_alert(Agent::Codex, "s");
    a.kind = AlertKind::ExecutionLoop;
    assert_eq!(a.detail(), None);
}

/// odd/tasks/aether-c2-observability-parity.md S8: a Gentle Shell approval wait travels the collector's path (frame parse, then
/// `to_event`) and blocks exactly as Claude's does.
fn gentle_permission(phase: crate::pi_live::Phase, ts: u64) -> AgentEvent {
    let frame = crate::pi_live::parse(&format!(
        r#"{{"schema":"aether.pi-live/v1","observerId":"o","sessionId":"gs","cwd":"/w/p","streamId":"p","sequence":1,"kind":"permission","phase":"{}","text":"rm -rf build","toolName":"bash","toolCallId":"c1","truncated":false}}"#,
        if phase == crate::pi_live::Phase::Start { "start" } else { "end" })).unwrap();
    crate::pi_live::to_event(&frame, Agent::Codex, ts).unwrap()
}

#[test]
fn a_gentle_shell_permission_wait_is_an_unattended_block_like_claudes() {
    let (m, seen) = monitor();
    m.observe_at(&gentle_permission(crate::pi_live::Phase::Start, NOW - 1_000), NOW - 1_000);
    m.tick_at(NOW + BLOCK_MS - 2_000);
    assert!(kinds(&seen).is_empty());
    m.tick_at(NOW + BLOCK_MS + 1);
    assert_eq!(kinds(&seen), vec![(AlertKind::UnattendedBlock, AlertState::Open)]);
    let resolved = NOW + BLOCK_MS + 10;
    m.observe_at(&gentle_permission(crate::pi_live::Phase::End, resolved), resolved);
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::UnattendedBlock, AlertState::Resolved)));
    assert!(m.open_alerts().is_empty());
}

#[test]
fn a_gentle_shell_permission_resolved_before_the_limit_never_blocks() {
    let (m, seen) = monitor();
    m.observe_at(&gentle_permission(crate::pi_live::Phase::Start, NOW - 1_000), NOW - 1_000);
    m.observe_at(&gentle_permission(crate::pi_live::Phase::End, NOW + 5_000), NOW + 5_000);
    m.tick_at(NOW + BLOCK_MS * 3);
    assert!(kinds(&seen).iter().all(|(k, _)| *k != AlertKind::UnattendedBlock), "{:?}", kinds(&seen));
}

#[test]
fn an_inferred_terminal_block_is_worded_as_inferred_and_clears_on_its_resolution() {
    let (m, seen) = monitor();
    let mut ask = ev(Agent::Codex, "s", Kind::PermissionRequest, NOW - 1_000);
    ask.confidence = Some(crate::model::Confidence::InferredPty);
    m.observe_at(&ask, NOW - 1_000);
    m.tick_at(NOW + BLOCK_MS + 1);
    let a = seen.lock().unwrap()[0].clone();
    assert_eq!(a.kind, AlertKind::UnattendedBlock);
    assert!(a.subject.contains("inferido por la terminal"), "{}", a.subject);
    assert!(a.detail().unwrap().contains("inferido por la terminal"));
    let mut done = ev(Agent::Codex, "s", Kind::PermissionResolved, NOW + BLOCK_MS + 10);
    done.confidence = Some(crate::model::Confidence::InferredPty);
    m.observe_at(&done, NOW + BLOCK_MS + 10);
    assert_eq!(kinds(&seen).last(), Some(&(AlertKind::UnattendedBlock, AlertState::Resolved)));
}

#[test]
fn a_native_block_keeps_its_plain_wording() {
    let (m, seen) = monitor();
    let mut ask = ev(Agent::Claude, "s", Kind::PermissionRequest, NOW - 1_000);
    ask.confidence = Some(crate::model::Confidence::Native);
    m.observe_at(&ask, NOW - 1_000);
    m.tick_at(NOW + BLOCK_MS + 1);
    let a = seen.lock().unwrap()[0].clone();
    assert_eq!(a.subject, "");
    assert_eq!(a.detail(), None);
}

#[test]
fn a_late_tailed_tool_start_older_than_the_gentle_shell_approval_does_not_cancel_it() {
    let (m, seen) = monitor();
    m.observe_at(&gentle_permission(crate::pi_live::Phase::Start, NOW), NOW);
    for kind in [Kind::ModelCall, Kind::ToolStart] {
        let mut tailed = ev(Agent::Codex, "gs", kind, NOW - 300);
        tailed.source = Some(crate::pi_session::SOURCE.into());
        tailed.tool = Some("bash".into());
        tailed.call_id = Some("c1".into());
        m.observe_at(&tailed, NOW + 400);
    }
    m.tick_at(NOW + BLOCK_MS + 1);
    assert_eq!(kinds(&seen), vec![(AlertKind::UnattendedBlock, AlertState::Open)]);
}
