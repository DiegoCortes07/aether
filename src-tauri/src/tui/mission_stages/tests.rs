use super::*;
use crate::model::{Agent, Kind};
use crate::persistence::Memory;

fn host() -> SessionInfo {
    SessionInfo { id: "terminal".into(), cwd: "C:/w/repo-worktrees/task".into(), program: "codex".into(),
        title: "Asistente".into(), linked_session_id: Some("agent".into()), started_ms: 90,
        alive: true, exit_code: None, idle_ms: Some(50), agents: vec![] }
}

fn brief() -> MissionBrief {
    MissionBrief { id: "abc123".into(), created_ms: 100, slug: "task".into(), branch: "aether/task-abc123".into(),
        worktree: host().cwd, objective: "Fix the retry".into(), why: None }
}

fn event(kind: Kind, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Codex, "agent", ts, kind);
    e.project = Some(host().cwd);
    if matches!(kind, Kind::ToolStart | Kind::ToolEnd) {
        e.tool = Some("Bash".into());
        e.call_id = Some("test".into());
        e.detail = Some("cargo test".into());
    }
    e
}

fn saved(phase: Phase) -> Sources {
    Sources { live: vec![], saved: vec![MissionStage {
        id: brief().id, created_ms: 100, hosted: host().id, program: host().program,
        host_started_ms: Some(90), phase, observed_ms: 200,
    }] }
}

fn stages(sources: &Sources, hosted: &[SessionInfo], events: &[AgentEvent]) -> Vec<(String, Stage)> {
    sources.project(hosted, &[brief()], events, &crate::assistant::session_rows_with_actors(events), None)
}

#[test]
fn a_reopened_panel_projects_only_the_current_host_dialog_and_removes_it_without_a_new_event() {
    use crate::aether::live_wait::Signal;
    use crate::tui::{chat, Board, Panel};
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct Reopened(Mutex<Vec<Signal>>);
    impl chat::Engine for Reopened {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { panic!("no input") }
        fn cancel(&self) {}
        fn screen_waits(&self) -> Vec<Signal> { self.0.lock().unwrap().clone() }
    }
    let engine = Arc::new(Reopened::default());
    let (_tx, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(engine.clone(), rx);
    let mut board = Board::default();
    let host = SessionInfo { idle_ms: Some(30_000), linked_session_id: None, ..host() };
    let wait = Signal::for_test(&host, &["Allow once   Reject".into()]);
    let now = 40_000;
    board.sync_hosted(vec![host.clone()], now);
    *engine.0.lock().unwrap() = vec![wait.clone()];
    board.sync_missions(Some(&panel), now);
    assert_eq!((board.rows[0].state, board.rows[0].word), ("waiting-permission", "permiso · PTY"));
    assert!(board.events.is_empty());
    engine.0.lock().unwrap().clear();
    board.sync_missions(Some(&panel), now);
    assert_eq!(board.rows[0].state, "host-alive");
    assert!(!board.finished.marked(&board.rows[0].id));
    *engine.0.lock().unwrap() = vec![wait];
    board.sync_missions(Some(&panel), now);
    board.host_unavailable(now);
    assert_eq!(board.rows[0].state, "host-stale");
    board.sync_hosted(vec![SessionInfo { started_ms: 99, ..host }], now);
    assert_eq!(board.rows[0].state, "host-alive");
}

#[test]
fn reopening_with_an_empty_chat_recovers_the_stage_and_follows_new_calls() {
    use crate::tui::{chat, Board, Panel};
    use std::sync::Arc;
    struct Reopened(Arc<Memory>, StageUpdates);
    impl chat::Engine for Reopened {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { panic!("recovery must not deliver a task") }
        fn cancel(&self) {}
        fn live_memory(&self) -> Option<Arc<Memory>> { Some(self.0.clone()) }
        fn stage_updates(&self) -> Option<StageUpdates> { Some(self.1.clone()) }
    }
    let dir = std::env::temp_dir().join(format!("aether-stage-{}", uuid::Uuid::new_v4()));
    let path = dir.join("test.db");
    {
        let memory = Memory::open(&path).unwrap();
        memory.mission_launch_save(&brief(), &host().id, &host().program).unwrap();
        memory.mission_stage_save(&saved(Phase::Working).saved[0]).unwrap();
    }
    let memory = Arc::new(Memory::open(&path).unwrap());
    let (_tx, rx) = std::sync::mpsc::channel();
    let updates = StageUpdates::default();
    let panel = Panel::new(Arc::new(Reopened(memory.clone(), updates.clone())), rx);
    assert!(panel.mission_stages().is_empty());
    let mut board = Board::default();
    let now = 1_000;
    board.sync_missions(Some(&panel), now);
    board.sync_hosted(vec![host()], now);
    let shown = |board: &Board| board.content().unwrap().stages.clone();
    assert_eq!(shown(&board), vec![("agent".into(), Stage::from_phase(Phase::Working, true))]);
    board.events = std::sync::Arc::new(vec![event(Kind::ToolStart, 300)]);
    board.rebuild(now);
    assert_eq!(shown(&board)[0].1, Stage::from_phase(Phase::Verifying, true));
    assert_eq!(memory.mission_roster().1[0].phase, Phase::Working, "drawing never writes SQLite");
    updates.flush(&memory);
    // A second process has no old chat or retained events to reconstruct the running check.
    {
        let reopened = Arc::new(Memory::open(&path).unwrap());
        let (_tx, rx) = std::sync::mpsc::channel();
        let empty = Panel::new(Arc::new(Reopened(reopened.clone(), StageUpdates::default())), rx);
        let mut next = Board::default();
        next.sync_missions(Some(&empty), now);
        next.sync_hosted(vec![host()], now);
        assert_eq!(shown(&next), shown(&board));
        assert_eq!(reopened.mission_roster().1[0].observed_ms, 300);
    }
    board.sync_missions(Some(&panel), now);
    std::sync::Arc::make_mut(&mut board.events).push(event(Kind::ToolEnd, 400));
    board.rebuild(now);
    assert_eq!(shown(&board)[0].1, Stage::from_phase(Phase::Working, true));
    updates.flush(&memory);
    assert_eq!(memory.mission_roster().1[0].phase, Phase::Working);
    board.host_unavailable(now);
    assert!(shown(&board).is_empty());
    board.sync_hosted(vec![host()], now);
    assert_eq!(shown(&board).len(), 1);
    board.sync_hosted(vec![SessionInfo { alive: false, exit_code: Some(0), ..host() }], now);
    assert!(shown(&board).is_empty());
    drop(panel);
    drop(memory);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_quick_check_without_a_call_id_does_not_leave_a_verifying_checkpoint_after_it_ends() {
    let memory = Memory::open_in_memory().unwrap();
    memory.mission_launch_save(&brief(), &host().id, &host().program).unwrap();
    memory.mission_stage_save(&saved(Phase::Working).saved[0]).unwrap();
    let updates = StageUpdates::default();
    let source = saved(Phase::Working);
    let project = |events: &[AgentEvent]| source.project(&[host()], &[brief()], events,
        &crate::assistant::session_rows_with_actors(events), Some((&updates, 1_000)));
    let mut start = event(Kind::ToolStart, 300);
    start.call_id = None;
    assert_eq!(project(&[start.clone()])[0].1, Stage::from_phase(Phase::Verifying, true));
    let mut end = event(Kind::ToolEnd, 400);
    end.call_id = None;
    assert_eq!(project(&[start, end])[0].1, Stage::from_phase(Phase::Working, true));
    updates.flush(&memory);
    let saved = &memory.mission_roster().1[0];
    assert_eq!((saved.phase, saved.observed_ms), (Phase::Working, 400));
}

#[test]
fn a_stage_follows_the_host_alias_but_not_a_reused_or_ambiguous_target() {
    let source = saved(Phase::Verifying);
    assert_eq!(stages(&source, &[host()], &[event(Kind::SessionEnd, 350)]),
        vec![("agent".into(), Stage::from_phase(Phase::Verifying, true))], "the host, not a closed event stream, owns process life");
    let unlinked = SessionInfo { linked_session_id: None, ..host() };
    assert_eq!(stages(&source, &[unlinked], &[]),
        vec![("t-terminal".into(), Stage::from_phase(Phase::Verifying, true))]);
    for invalid in [
        SessionInfo { id: "other".into(), ..host() },
        SessionInfo { program: "claude".into(), ..host() },
        SessionInfo { started_ms: 91, ..host() },
        SessionInfo { cwd: "C:/w/another".into(), ..host() },
        SessionInfo { alive: false, ..host() },
    ] {
        assert!(stages(&source, &[invalid], &[]).is_empty());
    }
    assert!(stages(&source, &[host(), host()], &[]).is_empty());
    assert!(stages(&source, &[host(), SessionInfo { id: "other".into(), ..host() }], &[]).is_empty());
    let mut conflict = saved(Phase::Working);
    conflict.saved.push(MissionStage { id: "other".into(), ..conflict.saved[0].clone() });
    assert!(stages(&conflict, &[host()], &[]).is_empty());
}

#[test]
fn chat_wins_and_new_work_revokes_a_previous_ready_stage() {
    let old = stages(&saved(Phase::Working), &[host()], &[event(Kind::ToolStart, 190)]);
    assert_eq!(old[0].1, Stage::from_phase(Phase::Working, true), "old replay cannot revert a newer checkpoint");
    let mut source = saved(Phase::Ready);
    let before = stages(&source, &[host()], &[event(Kind::TurnEnd, 190)]);
    assert_eq!(before[0].1, Stage::from_phase(Phase::Ready, true));
    let after = stages(&source, &[host()], &[event(Kind::Prompt, 300)]);
    assert_eq!(after[0].1, Stage::from_phase(Phase::Working, true));
    let current = Stage::from_phase(Phase::Verifying, false);
    source.live.push((host().id, Some(current)));
    assert_eq!(stages(&source, &[host()], &[]), vec![("agent".into(), current)]);
    source.live[0].1 = None;
    assert!(stages(&source, &[host()], &[]).is_empty(), "conflicting chat cards must not fall back");
}

#[test]
fn an_observed_legacy_handoff_survives_another_reopen_after_its_events_roll_out() {
    let memory = Memory::open_in_memory().unwrap();
    memory.mission_brief_save(&brief()).unwrap();
    let updates = StageUpdates::default();
    let project = |events: &[AgentEvent]| Sources::default().project(&[host()], &[brief()], events,
        &crate::assistant::session_rows_with_actors(events), Some((&updates, 1_000)));
    let check = event(Kind::ToolStart, 300);
    let verifying = Stage::from_phase(Phase::Verifying, true);
    assert_eq!(project(&[check.clone()])[0].1, verifying);
    updates.flush(&memory);
    assert!(memory.mission_roster().1.is_empty(), "a title is not a permanent binding");

    let mut prompt = event(Kind::Prompt, 200);
    prompt.text = Some("Lee primero el handoff: C:/local/handoffs/abc123.md".into());
    let observed = vec![prompt, check];
    assert_eq!(project(&observed)[0].1, verifying);
    updates.flush(&memory);
    let reopened = Sources { live: vec![], saved: memory.mission_roster().1 };
    let mut expected = saved(Phase::Verifying).saved;
    expected[0].observed_ms = 300;
    assert_eq!(reopened.saved, expected);
    let renamed = SessionInfo { title: "renamed".into(), ..host() };
    assert_eq!(stages(&reopened, &[renamed], &[])[0].1, verifying);

    // A still-queued reading cannot attach itself to a later use of this mission id.
    let _ = project(&observed);
    memory.clear().unwrap();
    memory.mission_brief_save(&MissionBrief { created_ms: 500, ..brief() }).unwrap();
    updates.flush(&memory);
    assert!(memory.mission_roster().1.is_empty());
}

#[test]
fn a_legacy_brief_needs_launch_evidence_not_just_a_directory() {
    let source = Sources::default();
    let other = SessionInfo { title: "interactive".into(), ..host() };
    assert!(stages(&source, &[other.clone()], &[]).is_empty());
    let mut request = event(Kind::Prompt, 200);
    request.text = Some("Lee primero el handoff: C:/local/handoffs/abc123.md".into());
    let live = stages(&source, &[other], &[request.clone(), event(Kind::ToolStart, 300)]);
    assert_eq!(live[0].1, Stage::from_phase(Phase::Verifying, true));
    request.text = Some("Lee primero el handoff: C:/local/handoffs/000fff.md".into());
    assert!(stages(&source, &[host()], &[request]).is_empty());
    assert!(stages(&source, &[SessionInfo { started_ms: 301, ..host() }], &[]).is_empty());
    let second = SessionInfo { id: "second".into(), linked_session_id: None, ..host() };
    assert!(stages(&source, &[host(), second], &[]).is_empty(), "one legacy brief cannot name two terminals");
    assert_eq!(stages(&source, &[host()], &[])[0].1, Stage::from_phase(Phase::Started, true));
}
