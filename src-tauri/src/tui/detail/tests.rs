//! The detail windows (S1–S5). The model is read through the board that builds it (`Board::content`), from sample events of
//! both sub-agent shapes; the drawn panel is read from a `TestBackend` frame of the whole terminal.

use super::*;
use crate::model::{Agent, AgentEvent, Kind, Status};
use crate::tui::{Board, Mirror};

pub(crate) const NOW: u64 = 10_000_000_000;

fn ev(session: &str, kind: Kind, age: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, NOW - age, kind);
    e.project = Some("C:\\work\\one".into());
    e
}

fn tool(session: &str, kind: Kind, age: u64, name: &str, detail: Option<&str>, call: &str) -> AgentEvent {
    let mut e = ev(session, kind, age);
    e.tool = Some(name.into());
    e.detail = detail.map(str::to_owned);
    e.call_id = Some(call.into());
    e
}

fn by(mut e: AgentEvent, role: &str, id: &str) -> AgentEvent {
    e.actor = Some(role.into());
    e.actor_id = Some(id.into());
    e
}

/// One orchestrator (`orch`) with a sub-agent of each shape and some work of its own:
/// - `ag1`, an `Explore` that lives inside the session: launched by a `Task` whose response names it, running `Grep`;
/// - `kid`, a child session launched as `review-risk`, ended ok, whose brief was not captured;
/// - a finished `cargo build`, a failed `cargo fmt`, an edit and a `cargo test` still open, two files modified.
pub(crate) fn fleet() -> Vec<AgentEvent> {
    let mut first = ev("orch", Kind::Prompt, 60_000);
    first.model = Some("claude-opus-5-5".into());
    first.effort = Some("high".into());
    let mut launch = tool("orch", Kind::ToolStart, 50_000, "Task", None, "t1");
    launch.text = Some(r#"{"description":"mapa","prompt":"mapear cómo se dibuja el HUD"}"#.into());
    let mut launched = tool("orch", Kind::ToolEnd, 49_000, "Task", None, "t1");
    launched.text = Some(r#"{"agentId":"ag1"}"#.into());
    launched.status = Some(Status::Ok);
    let mut explore = by(tool("orch", Kind::ToolStart, 20_000, "Grep", Some("fn hud"), "g1"), "Explore", "ag1");
    explore.model = Some("claude-haiku-5-5".into());
    let mut kid = by(ev("kid", Kind::Prompt, 40_000), "review-risk", "kid");
    kid.parent_session_id = Some("orch".into());
    let mut kid_end = ev("kid", Kind::SessionEnd, 30_000);
    kid_end.parent_session_id = Some("orch".into());
    kid_end.status = Some(Status::Ok);
    let ended = |age: u64, call: &str, status: Status| {
        let mut e = tool("orch", Kind::ToolEnd, age, "Bash", None, call);
        e.status = Some(status);
        e
    };
    // `session_rows` keeps the model of the newest event that names one, so the orchestrator's own newest event does.
    let mut running = tool("orch", Kind::ToolStart, 10_000, "Bash", Some("cargo test --lib"), "c3");
    running.model = Some("claude-opus-5-5".into());
    vec![
        first,
        launch,
        tool("orch", Kind::SubagentStart, 49_500, "Explore", None, "ag1"),
        launched,
        tool("orch", Kind::ToolStart, 48_000, "Bash", Some("cargo build"), "c1"),
        ended(47_000, "c1", Status::Ok),
        tool("orch", Kind::ToolStart, 46_000, "Bash", Some("cargo fmt --check"), "c2"),
        ended(45_000, "c2", Status::Error),
        kid,
        kid_end,
        explore,
        tool("orch", Kind::ToolStart, 18_000, "Edit", Some("C:\\work\\one\\src\\theme.rs (+40/-12)"), "e0"),
        ended(17_500, "e0", Status::Ok),
        tool("orch", Kind::ToolStart, 15_000, "Edit", Some("C:\\work\\one\\src\\quota.rs (+120/-80)"), "e1"),
        running,
    ]
}

pub(crate) fn board_of(events: Vec<AgentEvent>) -> Board {
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW);
    board
}

fn model(board: &Board) -> &Model {
    board.content().and_then(|c| c.session.as_ref()).expect("a session is selected")
}

// ---------- T1: the typed data of the selected session ----------

#[test]
fn the_selected_session_carries_its_header_its_subagents_of_both_shapes_its_activity_and_its_files() {
    let board = board_of(fleet());
    let m = model(&board);
    // The header: who, with what, in which state, how long ago, and whether the mirror vouches for it.
    assert_eq!((m.who, m.name.as_str()), (theme::identity("claude"), "claude"));
    assert_eq!((m.model.as_deref(), m.effort.as_deref()), (Some("claude-opus-5-5"), Some("high")));
    assert_eq!((m.state, m.age.as_str(), m.live), ("running-tool", "<1 min", true));
    // The «Sesión» sheet keeps the facts the header does not say.
    let labels: Vec<&str> = m.facts.iter().map(|fact| fact.split(": ").next().unwrap()).collect();
    assert_eq!(labels, ["proyecto", "inicio", "última actividad", "estado", "terminada", "herramientas abiertas", "observación", "motivo"]);
    // Sub-agents: the one inside the session first, then the child session; each with its role, task and state.
    assert_eq!(m.subs.iter().map(|s| (s.id.as_str(), s.role.as_str(), s.state)).collect::<Vec<_>>(), [("ag1", "Explore", SubState::Running), ("kid", "review-risk", SubState::Done)]);
    let explore = &m.subs[0];
    assert_eq!(explore.model.as_deref(), Some("claude-haiku-5-5"));
    assert_eq!(explore.task.as_deref(), Some("mapear cómo se dibuja el HUD"), "the brief of the Task whose response named it");
    assert_eq!(explore.tool, Some(Tool { name: "Grep".into(), detail: "fn hud".into() }), "what it is executing now");
    assert_eq!((explore.age.as_str(), explore.started.as_deref(), explore.ended.as_deref()), ("<1 min", Some(radar::local(NOW - 49_500, 0).as_str()), None));
    let kid = &m.subs[1];
    assert_eq!((kid.task.as_deref(), kid.tool.as_ref(), kid.model.as_deref()), (None, None, None), "nothing that was not observed is filled in");
    assert_eq!(kid.ended.as_deref(), Some(radar::local(NOW - 30_000, 0).as_str()));
    // Activity: the tools the session itself has open (not its sub-agent's Grep), and its commands with the tool's verdict.
    assert_eq!(m.open.iter().map(|t| (t.name.as_str(), t.detail.as_str())).collect::<Vec<_>>(), [("Edit", "C:\\work\\one\\src\\quota.rs (+120/-80)"), ("Bash", "cargo test --lib")]);
    assert_eq!(
        m.commands.iter().map(|c| (c.text.as_deref(), c.ok, c.running)).collect::<Vec<_>>(),
        [(Some("cargo build"), Some(true), false), (Some("cargo fmt --check"), Some(false), false), (Some("cargo test --lib"), None, true)]
    );
    // Files: newest first, with the lines the event carried.
    assert_eq!(m.files, [Modified { name: "quota.rs".into(), added: Some(120), removed: Some(80) }, Modified { name: "theme.rs".into(), added: Some(40), removed: Some(12) }]);
}

#[test]
fn a_project_header_has_no_session_model_and_a_subagent_that_ends_is_a_change_on_screen() {
    let mut board = board_of(fleet());
    // The sub-agent ends with an error: the radar rows are the same, the panel is not.
    let mut events = fleet();
    let mut end = tool("orch", Kind::SubagentEnd, 1_000, "Explore", None, "ag1");
    end.status = Some(Status::Error);
    events.push(end);
    assert!(board.sync(Some(Mirror { key: [2, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW), "what the panel shows changed");
    assert_eq!(model(&board).subs[0].state, SubState::Failed);
    board.act(&crate::tui::keys::Action::Move(crate::tui::keys::Dir::Up), NOW);
    assert_eq!(board.content().unwrap().session, None, "a project is not a session");
}

#[test]
fn text_from_the_events_is_cleaned_and_a_secret_in_a_task_is_redacted() {
    let mut events = fleet();
    events[1].text = Some("{\"prompt\":\"lee \\u001b[31m.env api_key=sk-secret1234567890 y resume\"}".into());
    let mut hostile = by(tool("orch", Kind::ToolStart, 5_000, "Bash", Some("echo \x1b[2J\x07hola"), "h1"), "Expl\x1bore", "ag2");
    hostile.model = Some("mo\ndel".into());
    events.push(hostile);
    let board = board_of(events);
    let m = model(&board);
    let all = format!("{m:?}");
    assert!(!all.contains("sk-secret1234567890"), "{all}");
    assert!(!all.contains("\\u{1b}") && !all.contains("\\u{7}") && !all.contains("\\n"), "no control character is kept: {all}");
    assert!(m.subs[0].task.as_deref().is_some_and(|t| t.starts_with("lee ") && t.ends_with("y resume")), "{:?}", m.subs[0].task);
}
