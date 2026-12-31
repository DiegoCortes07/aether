//! The detail windows (S1–S5). The model is read through the board that builds it (`Board::content`), from sample events of
//! both sub-agent shapes; the drawn panel is read from a `TestBackend` frame of the whole terminal.

use super::*;
use crate::model::{Agent, AgentEvent, Kind, Status};
use crate::tui::keys::{Action, Dir, Focus, State};
use crate::tui::layout::{layout_for, Screen};
use crate::tui::provider::Picker;
use crate::tui::{chatting, render_board_chat, Board, Mirror};
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

pub(crate) const NOW: u64 = 10_000_000_000;

fn ev(session: &str, kind: Kind, age: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, NOW - age, kind);
    e.project = Some("C:\\work\\one".into());
    e
}

#[test]
fn a_cloud_run_keeps_its_own_portrait_when_the_preview_shrinks() {
    let id = "cloud-0123456789abcdef0123456789abcdef";
    let mut event = ev(id, Kind::Prompt, 0);
    event.source = Some("cloud:Gentle Shell@vm-2".into());
    let events = [event];
    let rows = crate::assistant::session_rows(&events);
    let model = Model::build(&events, &rows, id, NOW, Coverage::Live, 0).unwrap();
    assert_eq!(model.name, "Gentle Shell @vm-2");
    assert_eq!(model.who, theme::identity("gentle-shell"));
    assert_eq!(model.mascot, sprite::portrait("gentle-shell", None, Some("gentle-shell")).lines());
    let compact = peek_header(&model, 48, 4);
    assert!(compact[0].to_string().starts_with("⡀⢖⣶⡤⢀"));
    assert!(compact[1].to_string().starts_with("⢤⣊⣉⣒⡦"));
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
/// - a finished `cargo build`, a failed `cargo fmt`, an edit and a `cargo test` still open, two files modified, and a
///   last message written in Markdown.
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
    let mut said = ev("orch", Kind::Message, 12_000);
    said.text = Some("## Hecho\nRediseñé las baterías de cuota.\n- cambié **dos** archivos\n- corre `cargo test`".into());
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
        said,
        running,
    ]
}

/// One session that only received a prompt: no sub-agent, no tool, no file, no message, no model reported.
pub(crate) fn quiet() -> Vec<AgentEvent> {
    vec![ev("solo", Kind::Prompt, 30_000)]
}

pub(crate) fn board_of(events: Vec<AgentEvent>) -> Board {
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW);
    board
}

fn model(board: &Board) -> &Model {
    board.content().and_then(|c| c.session.as_ref()).expect("a session is selected")
}

#[test]
fn the_agent_peek_keeps_the_age_and_model_visible_beside_a_long_project() {
    let mut events = quiet();
    events[0].agent = Agent::Codex;
    let mut session = model(&board_of(events)).clone();
    session.project = "corregir-simetria-y-espaciado".into();
    session.model = Some("gpt-6.3-astra".into());
    session.state = "running-tool";
    let draw = |height| {
        let area = Rect::new(0, 0, 24, height);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal.draw(|frame| crate::tui::render_peek(frame, area, &session)).unwrap();
        rows(terminal.backend().buffer(), area)
    };
    let full = draw(18);
    assert!(full.iter().any(|row| row.contains("codex") && row.contains('⣿')), "{full:#?}");
    assert!(full.iter().any(|row| row.ends_with("<1 min")));
    assert!(full.iter().any(|row| row == "ejecutando herramienta"));
    assert!(full.iter().any(|row| row == "corregir-simetria-y-esp…"));
    assert!(full.iter().any(|row| row == "gpt-6.3-astra"));
    assert!(full.iter().any(|row| row == "Enter terminal o detalle"));
    // Opening a branch can leave just enough rows for the portrait and the facts.
    let tight = draw(8);
    assert!(tight.iter().any(|row| row.contains("codex") && row.contains('⣿')), "{tight:#?}");
    assert!(tight.iter().any(|row| row == "gpt-6.3-astra"));
    let mini = draw(6);
    assert!(mini[1].starts_with("⢐⣤⣤⣤⡂ ") && mini[1].contains("codex"), "{mini:#?}");
    assert_eq!(mini[2], "⠿⣼⠿⣧⠿ <1 min");
    assert_eq!(mini[5], "gpt-6.3-astra");
    let short = draw(5);
    assert!(short.iter().any(|row| row.contains("codex") && row.ends_with("<1 min")), "{short:#?}");
    assert!(short.iter().any(|row| row == "ejecutando herramienta"));
    assert!(short.iter().any(|row| row == "gpt-6.3-astra"));
}

#[test]
fn observed_subagent_history_messages_and_files_are_readable_and_scroll_at_narrow_widths() {
    for (agent, source) in [(Agent::Claude, None), (Agent::Claude, Some("gentle-shell")), (Agent::Codex, None)] {
        let mut events = vec![ev("orch", Kind::Prompt, 60_000)];
        for i in 0..30 {
            let mut e = tool("orch", Kind::ToolStart, 40_000 - i, "Read", Some(&format!("src/observed-{i}.rs")), &format!("r{i}"));
            e.actor = Some("worker".into()); e.actor_id = Some("worker".into());
            events.push(e);
        }
        events.push(by(tool("orch", Kind::ToolStart, 2_000, "Edit", Some("src/changed.rs"), "edit"), "worker", "worker"));
        let mut said = by(ev("orch", Kind::Message, 1_000), "worker", "worker");
        said.text = Some("Observed report api_key=sk-secret1234567890".into());
        events.push(said);
        events.push(by(ev("orch", Kind::Message, 500), "worker", "worker"));
        for e in &mut events {
            e.agent = agent; e.source = source.map(str::to_owned);
            // Gentle Shell and native Codex identify child sessions; Claude hooks identify actors.
            if e.actor_id.is_some() && (source.is_some() || agent == Agent::Codex) {
                e.session_id = "worker-session".into(); e.parent_session_id = Some("orch".into());
            }
        }
        let mut board = board_of(events.clone());
        let m = model(&board).clone();
        let sub = &m.subs[0];
        for width in [19, 39, 79] {
            let lines = sub_sheet(sub, width);
            assert!(lines.iter().all(|l| l.width() <= width), "overflow at {width}");
            let text = lines.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            for fact in ["actividad observada", "Read", "changed.rs", "mensajes", "Observed", "el texto no se capturó"] {
                assert!(text.contains(fact), "missing {fact}: {text}");
            }
            assert!(!text.contains("sk-secret1234567890"));
        }
        assert!(board.nav.apply(Win::Open(Pane::Subagents), &m, 40, 12));
        assert!(board.nav.apply(Win::Enter, &m, 40, 12));
        let before = sheet(&m, &board.nav, 39).body.len();
        assert!(before > 12);
        assert!(board.nav.apply(Win::Page(Dir::Down), &m, 40, 12));
        assert!(board.nav.scroll > 0);
        // Read the actual terminal output, including content beyond the initial viewport.
        for (w, h) in [(180, 50), (140, 40), (80, 24)] {
            let mut board = board_of(events.clone());
            assert!(board.window(Win::Open(Pane::Subagents), size(w, h)));
            assert!(board.window(Win::Enter, size(w, h)));
            let mut output = String::new();
            loop {
                let (buf, panel) = drawn(&board, w, h, &State::default());
                output.push_str(&rows(&buf, panel).join(" "));
                if !board.window(Win::Step(Dir::Down), size(w, h)) { break; }
            }
            for fact in ["Read", "changed.rs", "Observed", "mensajes"] { assert!(output.contains(fact), "missing {fact} at {w}x{h}"); }
            assert!(!output.contains("sk-secret1234567890"));
        }
    }
}

#[test]
fn subagent_unavailable_evidence_does_not_claim_no_work() {
    let board = board_of(fleet());
    let sub = &model(&board).subs[1];
    let text = sub_sheet(sub, 79).iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    for fact in ["sin actividad observada", "sin mensajes observados", "sin archivos observados"] {
        assert!(text.contains(fact), "missing {fact}: {text}");
    }
}

#[test]
fn coordinator_monitor_shows_observed_headroom_and_queue_without_paths() {
    let snapshot = crate::tui::coordinator::Snapshot::parse(serde_json::json!({
        "profile": "Equilibrado", "capacity": 2, "jobs": 4, "cpu": 35,
        "availableMb": 5500, "diskFreeMb": 12345, "active": false,
        "queue": [
            {"agent": "alpha", "project": "C:/private/repo", "kind": "heavy", "state": "waiting", "waitMs": 350},
            {"agent": "worker-2", "project": "example", "kind": "light", "state": "running", "waitMs": null},
            {"agent": "C:/secret/token", "project": "hidden", "kind": "light", "state": "running"}
        ]
    }));
    let lines = coordinator::lines(&snapshot, 60, 6).into_iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
    for observed in ["Equilibrado", "1/2 trabajos", "CPU 35%", "RAM libre 5 GiB", "alpha · en espera · pesada", "worker-2 · ejecutando · ligera"] {
        assert!(lines.contains(observed), "missing {observed}: {lines}");
    }
    assert!(!lines.contains("private"));
    assert!(!lines.contains("secret"));
    assert!(!lines.contains("C:/"));
}

#[test]
fn coordinator_monitor_is_quiet_when_inactive_and_fits_small_rects() {
    let inactive = crate::tui::coordinator::Snapshot::default();
    let lines = coordinator::lines(&inactive, 20, 2);
    assert_eq!(lines.iter().map(|line| line.to_string()).collect::<Vec<_>>(), vec!["Sin actividad".to_owned()]);
    assert!(coordinator::lines(&inactive, 0, 4).is_empty());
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
    assert_eq!(labels, ["proyecto", "inicio", "última actividad", "estado", "terminada", "herramientas abiertas", "observación", "motivo", "cobertura"]);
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
    board.act(&Action::Move(Dir::Up), NOW);
    assert_eq!(board.content().unwrap().session, None, "a project is not a session");
}

// ---------- T2: the overview (header and its mascot, four titled sections, compact rows, empty states) ----------

/// The frame of the whole terminal for `state`, and the inside of its «Detalle» panel.
fn drawn(board: &Board, w: u16, h: u16, state: &State) -> (Buffer, Rect) {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render_board_chat(f, state, None, board.content(), &Picker::default(), None)).unwrap();
    let Screen::Panels(p) = layout_for(Rect::new(0, 0, w, h), chatting(state)) else { panic!("{w}x{h} is too small") };
    (terminal.backend().buffer().clone(), inner(p.detail))
}

/// The text of every row of `area`, without the blanks at its end.
fn rows(buf: &Buffer, area: Rect) -> Vec<String> {
    (area.y..area.y + area.height).map(|y| (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_owned()).collect()
}

/// The cells of the first `needle` inside `area` (the needle must be made of one-cell characters).
fn cells<'a>(buf: &'a Buffer, area: Rect, needle: &str) -> Vec<&'a Cell> {
    let n = needle.chars().count();
    for y in area.y..area.y + area.height {
        let row: Vec<&Cell> = (area.x..area.x + area.width).map(|x| &buf[(x, y)]).collect();
        let joined: String = row.iter().map(|c| c.symbol()).collect();
        if let Some(at) = joined.find(needle) {
            let start = joined[..at].chars().count();
            return row[start..start + n].to_vec();
        }
    }
    panic!("{needle:?} is not drawn in {area:?}:\n{}", rows(buf, area).join("\n"));
}

fn all_fg(cells: &[&Cell], colour: Color) -> bool {
    cells.iter().all(|c| c.fg == colour)
}

/// What window `pane` reads under its title row, row by row (the grid layout).
fn window_rows(buf: &Buffer, panel: Rect, pane: usize) -> Vec<String> {
    let w = plan(panel).windows[pane];
    rows(buf, Rect::new(w.x, w.y + 1, w.width, w.height - 1)).into_iter().filter(|row| !row.is_empty()).collect()
}

/// The title row of window `pane` (the grid layout): the whole first row of its cell.
fn title_of(buf: &Buffer, panel: Rect, pane: usize) -> String {
    rows(buf, Rect { height: 1, ..plan(panel).windows[pane] }).remove(0)
}

/// A board whose mirror does not vouch for what it holds.
fn stale(events: Vec<AgentEvent>) -> Board {
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Incomplete, offset_min: 0, events: Some(events) }), NOW);
    board
}

/// `quiet` after two shell commands of its own, none open: a `cargo build` that went well, then a `cargo fmt` that failed.
fn rested() -> Vec<AgentEvent> {
    let ended = |age: u64, call: &str, status: Status| {
        let mut e = tool("solo", Kind::ToolEnd, age, "Bash", None, call);
        e.status = Some(status);
        e
    };
    let mut events = quiet();
    events.extend([
        tool("solo", Kind::ToolStart, 20_000, "Bash", Some("cargo build"), "c1"),
        ended(19_000, "c1", Status::Ok),
        tool("solo", Kind::ToolStart, 18_000, "Bash", Some("cargo fmt --check"), "c2"),
        ended(17_000, "c2", Status::Error),
    ]);
    events
}

/// `fleet` with a sub-agent in every other state: one running with no tool, one failed, one that ended with no result
/// and a child session nobody has heard of for three hours.
fn every_fate() -> Vec<AgentEvent> {
    let mark = |kind: Kind, age: u64, id: &str, status: Option<Status>| {
        let mut e = tool("orch", kind, age, "general-purpose", None, id);
        e.status = status;
        e
    };
    let mut events = fleet();
    events.extend([
        mark(Kind::SubagentStart, 9_000, "idle", None),
        mark(Kind::SubagentStart, 9_000, "bad", None),
        mark(Kind::SubagentEnd, 8_000, "bad", Some(Status::Error)),
        mark(Kind::SubagentStart, 9_000, "mute", None),
        mark(Kind::SubagentEnd, 8_000, "mute", None),
    ]);
    let mut lost = ev("gone", Kind::Prompt, 3 * 3_600_000);
    lost.parent_session_id = Some("orch".into());
    events.insert(0, lost);
    events
}

#[test]
fn the_header_names_the_agent_its_model_and_effort_then_its_state_as_one_word_and_its_age() {
    // 119×32 leaves the panel 47 cells: a grid one cell too narrow for the mascot, so the header is its two rows.
    let (buf, panel) = drawn(&board_of(fleet()), 119, 32, &State::default());
    let text = rows(&buf, panel);
    assert_eq!((panel.width, text[0].as_str(), text[1].as_str()), (47, "✻ claude · claude-opus-5-5 · esfuerzo high", "ejecutando herramienta · hace <1 min"));
    let name = cells(&buf, panel, "✻ claude");
    assert!(all_fg(&name, theme::identity("claude").color) && name.iter().all(|c| c.modifier.contains(Modifier::BOLD)), "the icon and the name wear the brand colour");
    assert!(all_fg(&cells(&buf, panel, "claude-opus-5-5"), theme::TEXT) && all_fg(&cells(&buf, panel, "esfuerzo high"), theme::MUTED));
    // The state is said once, as its word in its colour: no glyph before it, and nothing after the age while the mirror is live.
    assert!(all_fg(&cells(&buf, panel, "ejecutando herramienta"), theme::state_glyph("running-tool").1) && all_fg(&cells(&buf, panel, "hace <1 min"), theme::MUTED));
    let head = text[..2].join("\n");
    assert!(!head.contains(['⚙', '●']) && !head.contains("vivo"), "{head}");
    // A mirror that is not live says so in amber at the end; a model nobody reported is said, never guessed.
    let (buf, panel) = drawn(&stale(quiet()), 119, 32, &State::default());
    assert_eq!(rows(&buf, panel)[..2], ["✻ claude · modelo sin lectura", "trabajando · hace <1 min · no en vivo"]);
    assert!(all_fg(&cells(&buf, panel, "trabajando"), theme::state_glyph("working").1) && all_fg(&cells(&buf, panel, "no en vivo"), theme::AMBER) && all_fg(&cells(&buf, panel, "modelo sin lectura"), theme::MUTED));
    // A row too narrow for all of it drops the word «hace», then the age: the state and the «no en vivo» at its end stay whole.
    let (buf, panel) = drawn(&stale(fleet()), 119, 32, &State::default());
    assert_eq!(rows(&buf, panel)[1], "ejecutando herramienta · <1 min · no en vivo");
    let (buf, panel) = drawn(&stale(fleet()), 100, 32, &State::default());
    assert_eq!((panel.width, rows(&buf, panel)[1].as_str()), (40, "ejecutando herramienta · no en vivo"));
    // The compact layout (the chat layout at 100×23, too short for the grid) keeps the two rows too; its first one gives
    // up the effort.
    let mut typing = State::default();
    typing.focus = Focus::Input;
    let (buf, panel) = drawn(&board_of(fleet()), 100, 23, &typing);
    assert!(!plan(panel).grid, "{panel:?}");
    assert_eq!((panel.width, rows(&buf, panel)[..2].to_vec()), (40, vec!["✻ claude · claude-opus-5-5".to_owned(), "ejecutando herramienta · hace <1 min".to_owned()]));
}

#[test]
fn a_roomy_grid_draws_the_mascot_beside_four_header_rows_and_a_click_on_any_of_them_opens_the_session_sheet() {
    let board = board_of(fleet());
    let (buf, panel) = drawn(&board, 140, 44, &State::default());
    let header = plan(panel).header;
    assert_eq!((panel.width, panel.height, header), (56, 27, Rect { height: sprite::ROWS, ..panel }));
    // The 12×4 sprite of the session at the left edge, cell for cell.
    let mascot = sprite::mascot("claude", None);
    assert_eq!((mascot.len(), mascot[0].spans.len()), (4, sprite::COLS));
    for (y, line) in mascot.iter().enumerate() {
        for (x, span) in line.spans.iter().enumerate() {
            let cell = &buf[(panel.x + x as u16, panel.y + y as u16)];
            assert_eq!((cell.symbol(), span.style.fg.unwrap_or(cell.fg), span.style.bg.unwrap_or(cell.bg)), (span.content.as_ref(), cell.fg, cell.bg), "the cell {x},{y} of the mascot");
        }
    }
    assert!(buf[(panel.x + 2, panel.y + 1)].symbol() == "⣿" && buf[(panel.x + 2, panel.y + 1)].fg == theme::identity("claude").color, "the sprite wears the brand colour");
    // Two blank cells, then the four rows of text: who, the state, the project with its sub-agents, the key of the sheet.
    assert!((0..4).all(|y| (12..14).all(|x| buf[(panel.x + x, panel.y + y)].symbol() == " ")));
    let words = Rect { x: panel.x + 14, width: panel.width - 14, ..header };
    assert_eq!(rows(&buf, words), ["✻ claude · claude-opus-5-5 · esfuerzo high", "ejecutando herramienta · hace <1 min", "one · 2 subagentes", " 0  ficha de la sesión"]);
    assert!(all_fg(&cells(&buf, words, "one · 2 subagentes"), theme::MUTED) && all_fg(&cells(&buf, words, "ficha de la sesión"), theme::MUTED));
    let cap = cells(&buf, words, " 0 ");
    assert!(cap.iter().all(|c| c.fg == theme::CYAN && c.bg == theme::PILL_BG && c.modifier.contains(Modifier::BOLD)), "the key that opens the sheet is a key cap");
    // One blank row, then the windows.
    assert!(rows(&buf, panel)[4].is_empty() && rows(&buf, panel)[5].starts_with(" 1  Subagentes ─"), "{:?}", rows(&buf, panel));
    // A click anywhere on the header, the mascot and the fourth row included, opens the «Sesión» sheet.
    let outer = Rect::new(panel.x - 1, panel.y - 1, panel.width + 2, panel.height + 2);
    for (x, y) in [(0, 0), (11, 3), (13, 2), (panel.width - 1, 3)] {
        assert_eq!(click(model(&board), &Nav::default(), outer, Position::new(panel.x + x, panel.y + y)), Some(Win::Open(Pane::Session)), "{x},{y}");
    }
    assert_eq!(click(model(&board), &Nav::default(), outer, Position::new(panel.x, panel.y + 4)), None, "the blank row under the header is nobody's");
    // A session with one sub-agent counts it in the singular; one with none names its project alone.
    let alone: Vec<AgentEvent> = fleet().into_iter().filter(|e| e.session_id == "orch").collect();
    let (buf, _) = drawn(&board_of(alone), 140, 44, &State::default());
    assert_eq!(rows(&buf, words)[2], "one · 1 subagente");
    let (buf, _) = drawn(&board_of(quiet()), 140, 44, &State::default());
    assert_eq!(rows(&buf, words)[2..], ["one", " 0  ficha de la sesión"]);
    // The mascot needs 48 columns and 12 rows inside the panel, which the left column of a 120-column screen has exactly
    // in width (chat-libre-segundo-plano S3): in the chat layout at 120×28 the rows of text are 34 cells and give up what
    // a narrow header gives up.
    let mut typing = State::default();
    typing.focus = Focus::Input;
    let (buf, panel) = drawn(&board, 120, 28, &typing);
    assert_eq!((panel.width, panel.height, plan(panel).header.height), (48, 13, 4)); // 13: chatting, the detail runs to the bottom beside the chat's input bar (one row more)
    assert_eq!(buf[(panel.x + 2, panel.y + 1)].symbol(), "⣿");
    assert_eq!(rows(&buf, Rect { x: panel.x + 14, width: 34, height: 4, ..panel }), ["✻ claude · claude-opus-5-5", "ejecutando herramienta · <1 min", "one · 2 subagentes", " 0  ficha de la sesión"]);
    // One column or one row less (47×15, 48×11): the grid keeps the two rows of text, with no mascot.
    for (w, h, inside) in [(119, 32, (47, 15)), (120, 27, (48, 11))] {
        let (buf, panel) = drawn(&board, w, h, &State::default());
        let text = rows(&buf, panel);
        assert_eq!(((panel.width, panel.height), plan(panel).grid, plan(panel).header.height), (inside, true, 2));
        assert_eq!(text[..3], ["✻ claude · claude-opus-5-5 · esfuerzo high", "ejecutando herramienta · hace <1 min", ""]);
        assert!(!text.join("\n").contains(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c)) && !text.join("\n").contains("ficha de la sesión"), "{text:?}");
    }
}

#[test]
fn the_one_row_summary_of_the_message_keeps_the_end_of_its_last_line() {
    let last = "y termina con una frase bastante larga que no cabe en la fila compacta del panel: se ve su final.";
    let mut events = fleet();
    let mut said = ev("orch", Kind::Message, 4_000);
    said.text = Some(format!("primera línea\n\n{last}"));
    events.push(said);
    let (buf, panel) = drawn(&board_of(events), 80, 28, &State::default());
    // The row has 78 cells: the cap and the name take 16, the age and its dot 14, the «…» one; the rest is the tail,
    // which starts on a word.
    let tail: String = last.chars().skip(last.chars().count() - 47).collect();
    let tail = tail.trim_start();
    assert_eq!(rows(&buf, panel)[4], format!(" 4  Mensaje     hace <1 min · …{tail}"));
    assert!(all_fg(&cells(&buf, panel, "…"), theme::MUTED));
}

#[test]
fn the_four_windows_are_titled_sections_with_their_key_cap_and_a_hairline_instead_of_a_box() {
    let (buf, panel) = drawn(&board_of(fleet()), 120, 40, &State::default());
    let window = plan(panel).windows;
    assert_eq!((panel.width, panel.height, window.map(|w| w.width)), (48, 23, [22, 23, 22, 23]));
    // The first row of each: its key cap, its title and a hairline to the end of its cell.
    assert_eq!([0, 1, 2].map(|pane| title_of(&buf, panel, pane)), [format!(" 1  Subagentes {}", "─".repeat(7)), format!(" 2  Actividad {}", "─".repeat(9)), format!(" 3  Archivos {}", "─".repeat(9))]);
    assert!(title_of(&buf, panel, 3).starts_with(" 4  Mensaje ─"));
    assert!(window.iter().all(|w| all_fg(&cells(&buf, Rect { height: 1, ..*w }, "─"), theme::BORDER)), "the hairline is the colour of a border at rest");
    // No box is drawn anywhere inside the panel.
    let text = rows(&buf, panel).join("\n");
    assert!(!text.contains(['╭', '╮', '╰', '╯', '│']), "{text}");
    // The number is a key cap, like the keys of every legend. The title is quiet and bold: a running sub-agent or an
    // open tool no longer turns it cyan.
    let cap = cells(&buf, window[0], " 1 ");
    assert!(cap.iter().all(|c| c.fg == theme::CYAN && c.bg == theme::PILL_BG && c.modifier.contains(Modifier::BOLD)));
    for title in ["Subagentes", "Actividad", "Archivos", "Mensaje"] {
        let name = cells(&buf, panel, title);
        assert!(all_fg(&name, theme::NEUTRAL) && name.iter().all(|c| c.modifier.contains(Modifier::BOLD)), "{title}");
    }
    // The summary starts on the next row, flush with the key cap.
    assert_eq!([0, 1, 2, 3].map(|pane| buf[(window[pane].x, window[pane].y + 1)].symbol().to_owned()), ["2", "B", "2", "H"], "{text}");
    // The two columns are three cells apart, and one blank row separates the upper windows from the lower ones.
    assert_eq!((window[1].x - (window[0].x + window[0].width), window[2].y - (window[0].y + window[0].height)), (3, 1));
    let gap = Rect::new(window[0].x + window[0].width, window[0].y, 3, panel.y + panel.height - window[0].y);
    assert!(rows(&buf, gap).iter().all(String::is_empty) && rows(&buf, panel)[usize::from(window[2].y - panel.y) - 1].is_empty(), "{text}");
    // One sub-agent failed: the title of its window is ruby (it needs a look) and nothing else changes colour.
    let mut events = fleet();
    let mut failed = by(ev("orch", Kind::ToolStart, 9_000), "general-purpose", "ag2");
    failed.tool = Some("Read".into());
    let mut end = tool("orch", Kind::SubagentEnd, 8_000, "general-purpose", None, "ag2");
    end.status = Some(Status::Error);
    events.extend([failed, end]);
    let (buf, panel) = drawn(&board_of(events), 120, 40, &State::default());
    let name = cells(&buf, panel, "Subagentes");
    assert!(all_fg(&name, theme::RUBY) && name.iter().all(|c| c.modifier.contains(Modifier::BOLD)));
    assert!(all_fg(&cells(&buf, panel, "Actividad"), theme::NEUTRAL) && all_fg(&cells(&buf, window[0], "─"), theme::BORDER));
}

#[test]
fn the_subagents_summary_counts_in_words_and_lists_every_subagent_with_its_fate() {
    // 140×44 leaves the left window 26 cells and nine rows under its title.
    let (buf, panel) = drawn(&board_of(fleet()), 140, 44, &State::default());
    let area = plan(panel).windows[0];
    assert_eq!((area.width, area.height), (26, 10));
    // One row of counts, as text; then one row per sub-agent: a running one is its role alone, a finished one says so
    // against the right edge.
    assert_eq!(window_rows(&buf, panel, 0), ["1 corriendo · 1 terminado".to_owned(), "Explore".to_owned(), format!("{:<19}terminó", "review-risk")]);
    assert!(all_fg(&cells(&buf, area, "1 corriendo"), theme::NEUTRAL) && all_fg(&cells(&buf, area, "1 terminado"), theme::NEUTRAL), "the counts are quiet");
    assert!(all_fg(&cells(&buf, area, "Explore"), theme::TEXT), "a running one is read first");
    assert!(all_fg(&cells(&buf, area, "review-risk"), theme::MUTED) && all_fg(&cells(&buf, area, "terminó"), theme::MUTED));
    // Every fate, each with its words against the right edge; only «falló» carries colour. Counts that do not fit
    // their row are never cut in the middle of a word: the row says how many sub-agents there are, and the rows under
    // it say the fate of each.
    let (buf, panel) = drawn(&board_of(every_fate()), 140, 44, &State::default());
    assert_eq!(
        window_rows(&buf, panel, 0),
        [
            "6 subagentes".to_owned(),
            "Explore".to_owned(),
            "general-purpose".to_owned(),
            format!("{:<21}falló", "general-purpose"),
            // The role gives up its end so the fate stays whole.
            "general-pur… sin resultado".to_owned(),
            format!("{:<19}terminó", "review-risk"),
            format!("{:<19}perdido", "subagente"),
        ]
    );
    assert!(all_fg(&cells(&buf, area, "falló"), theme::RUBY) && all_fg(&cells(&buf, area, "sin resultado"), theme::MUTED) && all_fg(&cells(&buf, area, "perdido"), theme::MUTED));
    // (The needle ends in a blank so it is the role «subagente» of the lost one, not the «6 subagentes» of the count.)
    assert!(all_fg(&cells(&buf, area, "subagente ")[..9], theme::MUTED), "one that does not run is dim");
    // No state glyph anywhere in the window (S1).
    let text = rows(&buf, area).join("\n");
    assert!(!text.contains(['●', '✓', '✕', '○', '◌']), "{text}");
    // When they do not all fit (120×36 leaves four rows under the counts), the last row says how many are left out.
    let (buf, panel) = drawn(&board_of(every_fate()), 120, 36, &State::default());
    let area = plan(panel).windows[0];
    assert_eq!((area.height, window_rows(&buf, panel, 0)[1..].to_vec()), (6, vec!["Explore".to_owned(), "general-purpose".to_owned(), format!("{:<17}falló", "general-purpose"), "+3 más".to_owned()]));
    assert!(all_fg(&cells(&buf, area, "+3 más"), theme::MUTED));
    // The compact row is the counts alone, whole in the 96 cells of the stacked 98×32 (two header rows above it): a
    // failed count is ruby, a lost one amber, the others quiet.
    let (buf, panel) = drawn(&board_of(every_fate()), 98, 32, &State::default());
    assert_eq!((plan(panel).grid, panel.width, rows(&buf, panel)[2].as_str()), (false, 96, " 1  Subagentes  2 corriendo · 1 terminado · 1 fallido · 1 sin resultado · 1 perdido"));
    assert!(all_fg(&cells(&buf, panel, "1 fallido"), theme::RUBY) && all_fg(&cells(&buf, panel, "1 perdido"), theme::AMBER));
    assert!(all_fg(&cells(&buf, panel, "2 corriendo"), theme::NEUTRAL) && all_fg(&cells(&buf, panel, "1 terminado"), theme::NEUTRAL) && all_fg(&cells(&buf, panel, "1 sin resultado"), theme::NEUTRAL));
}

#[test]
fn the_activity_summary_marks_an_open_tool_with_ahora_and_a_failed_command_with_fallo() {
    let (buf, panel) = drawn(&board_of(fleet()), 140, 44, &State::default());
    let area = plan(panel).windows[1];
    assert_eq!(area.width, 27);
    // The open tools (newest first), each with «ahora» against the right edge; then the finished commands, newest
    // first, a failed one with «falló» there. Nothing counts the open ones.
    assert_eq!(window_rows(&buf, panel, 1), [format!("{:<22}ahora", "Bash cargo test --lib"), format!("{:<22}ahora", "Edit quota.rs"), format!("{:<22}falló", "cargo fmt --check"), "cargo build".to_owned()]);
    assert!(all_fg(&cells(&buf, area, "Bash"), theme::TEXT) && all_fg(&cells(&buf, area, "cargo test --lib"), theme::NEUTRAL) && all_fg(&cells(&buf, area, "ahora"), theme::CYAN));
    assert!(all_fg(&cells(&buf, area, "cargo fmt --check"), theme::MUTED) && all_fg(&cells(&buf, area, "falló"), theme::RUBY) && all_fg(&cells(&buf, area, "cargo build"), theme::MUTED));
    let text = rows(&buf, area).join("\n");
    assert!(!text.contains(['⚙', '✓', '✕', '○']) && !text.contains("abierta"), "no state glyph (S1) and no count of what is open\n{text}");
    // A tool whose row is too narrow is cut, never its «ahora» (120×40 leaves the window 23 cells).
    let (buf, panel) = drawn(&board_of(fleet()), 120, 40, &State::default());
    assert_eq!((plan(panel).windows[1].width, window_rows(&buf, panel, 1)[0].as_str()), (23, "Bash cargo test … ahora"));
    // The compact row: the newest open tool, «ahora», and how many are open when it is more than one.
    let (buf, panel) = drawn(&board_of(fleet()), 80, 28, &State::default());
    assert_eq!(rows(&buf, panel)[2], " 2  Actividad   Bash cargo test --lib · ahora · 2 abiertas");
    assert!(all_fg(&cells(&buf, panel, "ahora"), theme::CYAN) && all_fg(&cells(&buf, panel, "2 abiertas"), theme::MUTED));
    let mut one = fleet();
    one.retain(|e| e.call_id.as_deref() != Some("e1"));
    let (buf, panel) = drawn(&board_of(one), 80, 28, &State::default());
    assert_eq!(rows(&buf, panel)[2], " 2  Actividad   Bash cargo test --lib · ahora");
    // Nothing open: the commands, then the quiet «ninguna abierta ahora» that was there; the compact row is the newest command.
    let (buf, panel) = drawn(&board_of(rested()), 140, 44, &State::default());
    let area = plan(panel).windows[1];
    assert_eq!(window_rows(&buf, panel, 1), [format!("{:<22}falló", "cargo fmt --check"), "cargo build".to_owned(), "ninguna abierta ahora".to_owned()]);
    assert!(all_fg(&cells(&buf, area, "ninguna abierta ahora"), theme::MUTED));
    let (buf, panel) = drawn(&board_of(rested()), 80, 28, &State::default());
    assert_eq!(rows(&buf, panel)[2], " 2  Actividad   cargo fmt --check · falló");
    assert!(all_fg(&cells(&buf, panel, "cargo fmt --check"), theme::MUTED) && all_fg(&cells(&buf, panel, "falló"), theme::RUBY));
}

#[test]
fn the_files_summary_is_as_it_was_and_the_age_of_the_message_ends_its_title_row() {
    // 140×44 leaves the windows 26 and 27 cells: the whole «hace <1 min» fits the title row of the message.
    let (buf, panel) = drawn(&board_of(fleet()), 140, 44, &State::default());
    let window = plan(panel).windows;
    // Archivos: how many, then the newest with the lines the data carried.
    assert_eq!(window_rows(&buf, panel, 2), ["2 modificados".to_owned(), format!("{:<18}+120 −80", "quota.rs"), format!("{:<19}+40 −12", "theme.rs")]);
    assert!(all_fg(&cells(&buf, window[2], "2 modificados"), theme::NEUTRAL) && all_fg(&cells(&buf, window[2], "+120"), theme::EMERALD) && all_fg(&cells(&buf, window[2], "−80"), theme::RUBY));
    // Mensaje: its age after the hairline, against the right edge of its title row; under it, the message alone.
    assert_eq!(title_of(&buf, panel, 3), format!(" 4  Mensaje {} hace <1 min", "─".repeat(3)));
    assert!(all_fg(&cells(&buf, window[3], "hace <1 min"), theme::MUTED) && all_fg(&cells(&buf, window[3], "─"), theme::BORDER));
    assert_eq!(window_rows(&buf, panel, 3), ["Hecho", "Rediseñé las baterías de", "cuota.", "• cambié dos archivos", "• corre cargo test"]);
    // A narrower title row drops the word «hace» (108×32 leaves the window 20 cells), then the age: the title stays whole.
    let (buf, panel) = drawn(&board_of(fleet()), 108, 32, &State::default());
    assert_eq!((plan(panel).windows[3].width, title_of(&buf, panel, 3).as_str()), (20, " 4  Mensaje ─ <1 min"));
    let mut old = fleet();
    old.iter_mut().filter(|e| e.kind == Kind::Message).for_each(|e| e.ts = NOW - 3 * 3_600_000);
    let (buf, panel) = drawn(&board_of(old), 108, 32, &State::default());
    assert_eq!(title_of(&buf, panel, 3), format!(" 4  Mensaje {}", "─".repeat(8)));
    // No message yet: the hairline runs to the end of the cell (120×40 leaves it 23 cells).
    let (buf, panel) = drawn(&board_of(quiet()), 120, 40, &State::default());
    assert_eq!(title_of(&buf, panel, 3), format!(" 4  Mensaje {}", "─".repeat(11)));
}

#[test]
fn an_empty_window_is_dimmed_and_says_so() {
    let (buf, panel) = drawn(&board_of(quiet()), 120, 40, &State::default());
    assert_eq!(window_rows(&buf, panel, 0), ["sin subagentes"]);
    assert_eq!(window_rows(&buf, panel, 1), ["sin actividad"]);
    assert_eq!(window_rows(&buf, panel, 2), ["sin archivos"]);
    assert_eq!(window_rows(&buf, panel, 3), ["sin mensajes del agente", "todavía"], "the existing placeholder");
    for words in ["sin subagentes", "sin actividad", "sin archivos", "todavía", "Subagentes", "Mensaje"] {
        assert!(all_fg(&cells(&buf, panel, words), theme::MUTED), "{words} is quiet");
    }
    let cap = cells(&buf, plan(panel).windows[0], " 1 ");
    assert!(cap.iter().all(|c| c.fg == theme::NEUTRAL && c.bg == theme::PILL_BG && !c.modifier.contains(Modifier::BOLD)), "the number of an empty window does not shine");
    assert!(all_fg(&cells(&buf, plan(panel).windows[0], "─"), theme::BORDER), "its hairline is the one of every window");
}

#[test]
fn the_grid_needs_forty_columns_and_ten_rows_and_a_smaller_panel_gets_one_row_per_window() {
    let at = |w: u16, h: u16| plan(Rect::new(3, 5, w, h));
    assert_eq!((GRID_MIN_WIDTH, GRID_MIN_HEIGHT, MASCOT_MIN_WIDTH, MASCOT_MIN_HEIGHT), (40, 10, 48, 12));
    // The grid: two header rows and a blank one, then two rows of two windows that share the rest: three cells between
    // the columns (the right one takes the odd cell), a blank row between the rows (the lower one takes the odd row).
    let p = at(40, 10);
    assert!(p.grid && !at(39, 10).grid && !at(40, 9).grid);
    assert_eq!(p.header, Rect::new(3, 5, 40, 2));
    assert_eq!(p.windows, [Rect::new(3, 8, 18, 3), Rect::new(24, 8, 19, 3), Rect::new(3, 12, 18, 3), Rect::new(24, 12, 19, 3)]);
    assert_eq!(at(47, 15).windows.map(|w| w.height), [5, 5, 6, 6]);
    // From 48 columns and 12 rows on the header takes the four rows of the mascot, and each window still has its title
    // and two rows.
    assert_eq!([at(48, 12), at(47, 12), at(48, 11)].map(|p| p.header.height), [sprite::ROWS, 2, 2]);
    assert_eq!(at(48, 12).windows, [Rect::new(3, 10, 22, 3), Rect::new(28, 10, 23, 3), Rect::new(3, 14, 22, 3), Rect::new(28, 14, 23, 3)]);
    assert_eq!(at(53, 19).windows.map(|w| w.height), [6, 6, 7, 7]);
    // Compact: one row per window under the header; a short panel keeps the windows and gives up the header rows.
    let p = at(39, 10);
    assert_eq!((p.header, p.windows), (Rect::new(3, 5, 39, 2), [Rect::new(3, 7, 39, 1), Rect::new(3, 8, 39, 1), Rect::new(3, 9, 39, 1), Rect::new(3, 10, 39, 1)]));
    assert_eq!([6, 5, 4, 3, 0].map(|h| at(60, h).header.height), [2, 1, 0, 0, 0]);
    assert_eq!(at(60, 3).windows.map(|w| w.height), [1, 1, 1, 0], "what does not fit is not drawn");
    // The stacked 80×28 terminal leaves the panel five rows: one of header and the four windows, each with its key cap.
    let (buf, panel) = drawn(&board_of(fleet()), 80, 28, &State::default());
    assert_eq!((panel.width, panel.height), (78, 5));
    assert_eq!(
        rows(&buf, panel),
        [
            "✻ claude · claude-opus-5-5 · esfuerzo high",
            " 1  Subagentes  1 corriendo · 1 terminado",
            " 2  Actividad   Bash cargo test --lib · ahora · 2 abiertas",
            " 3  Archivos    2 modificados · quota.rs, theme.rs",
            " 4  Mensaje     hace <1 min · • corre cargo test",
        ]
    );
    let cap = cells(&buf, panel, " 3 ");
    assert!(cap.iter().all(|c| c.fg == theme::CYAN && c.bg == theme::PILL_BG), "the number is a key cap there too");
    assert!(all_fg(&cells(&buf, panel, "Subagentes"), theme::NEUTRAL) && all_fg(&cells(&buf, panel, "Archivos"), theme::NEUTRAL), "a name is quiet there too: nothing is cyan because something runs");
    // The chat layout at 100×23 is compact too, with both header rows.
    let mut typing = State::default();
    typing.focus = Focus::Input;
    let (buf, panel) = drawn(&board_of(fleet()), 100, 23, &typing);
    assert!(!plan(panel).grid && plan(panel).header.height == 2, "{panel:?}");
    assert!(rows(&buf, panel)[2].starts_with(" 1  Subagentes  1 corriendo"), "{:?}", rows(&buf, panel));
}

#[test]
fn the_old_fact_lines_the_files_row_and_the_message_rule_are_gone_and_a_project_header_keeps_its_summary() {
    let mut board = board_of(fleet());
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    let text = rows(&buf, panel).join("\n");
    for old in ["agente:", "modelo:", "motivo:", "archivos:", "── último mensaje"] {
        assert!(!text.contains(old), "{old}\n{text}");
    }
    // A project header selected: the summary of today, no header of a session and no windows.
    board.act(&Action::Move(Dir::Up), NOW);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    let text = rows(&buf, panel);
    // Its sub-agent inside the session (Explore) is listed under it and counted, as every other sub-agent is.
    assert_eq!(text[..4], ["proyecto: one", "sesiones: 2", "activos: 2", "selecciona una sesión para ver su detalle"]);
    assert!(!text.join("\n").contains("Subagentes") && !text.join("\n").contains('╭'), "{text:?}");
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
    assert!(!all.contains("\\u{1b}") && !all.contains("\\u{7}"), "no control character is kept: {all}");
    assert_eq!(m.subs[1].model.as_deref(), Some("mo del"), "a line break in a one-line field is a space");
    assert!(m.subs[0].task.as_deref().is_some_and(|t| t.starts_with("lee ") && t.ends_with("y resume")), "{:?}", m.subs[0].task);
}

// ---------- T3: opening a window (Subagentes and its sheet, Actividad, Archivos, Sesión, Mensaje) ----------

/// The inside of the detail panel of a `w`×`h` terminal in the everyday layout, as the loop hands it to the board.
fn size(w: u16, h: u16) -> (usize, usize) {
    crate::tui::detail_size(Rect::new(0, 0, w, h), false)
}

/// `board` after `wins`, each applied as a key or a click of a 120×40 terminal would.
fn after(mut board: Board, wins: &[Win]) -> Board {
    for win in wins {
        board.window(*win, size(120, 40));
    }
    board
}

/// The top border of the panel: its title and what its right end says.
fn top_border(buf: &Buffer, panel: Rect) -> String {
    rows(buf, Rect::new(panel.x - 1, panel.y - 1, panel.width + 2, 1)).remove(0)
}

fn nav(board: &Board) -> &Nav {
    &board.content().unwrap().nav
}

#[test]
fn a_window_opens_over_the_whole_panel_with_its_path_in_the_title_and_the_way_back_on_the_border() {
    let mut board = board_of(fleet());
    assert!(board.window(Win::Open(Pane::Files), size(120, 40)), "opening is a change on screen");
    assert_eq!(nav(&board).pane, Some(Pane::Files));
    assert!(!board.window(Win::Open(Pane::Files), size(120, 40)), "the same window again changes nothing");
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    let border = top_border(&buf, panel);
    assert!(border.starts_with("╭ Detalle › Archivos ─") && border.ends_with("─ Esc  volver ╮"), "{border}");
    let esc = cells(&buf, Rect::new(panel.x, panel.y - 1, panel.width, 1), " Esc ");
    assert!(esc.iter().all(|c| c.fg == theme::CYAN && c.bg == theme::PILL_BG), "the way back is a key cap");
    // The whole inside is the window: no header, no other window.
    let text = rows(&buf, panel);
    // Every file, newest first, its `+/−` against the right edge (one cell of margin is kept for the scroll thumb).
    assert_eq!(text[..4], ["2 modificados".to_owned(), String::new(), format!("{:<39}+120 −80", "quota.rs"), format!("{:<40}+40 −12", "theme.rs")]);
    assert!(!text.join("\n").contains("claude-opus") && !text.join("\n").contains("Actividad") && !text.join("\n").contains('╭'), "{text:?}");
    // Another number goes straight to another window; back returns to the overview, and there is nothing behind it.
    assert!(board.window(Win::Open(Pane::Activity), size(120, 40)));
    assert!(top_border(&drawn(&board, 120, 40, &State::default()).0, panel).starts_with("╭ Detalle › Actividad ─"));
    assert!(board.window(Win::Back, size(120, 40)));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle ─") && !top_border(&buf, panel).contains("Esc"), "{}", top_border(&buf, panel));
    assert!(rows(&buf, panel)[5].starts_with(" 1  Subagentes ─"), "the overview is back");
    assert!(!board.window(Win::Back, size(120, 40)), "with no window open there is nothing to go back from");
}

#[test]
fn the_subagents_window_lists_every_subagent_with_its_role_its_task_its_state_and_what_it_does_now() {
    let board = after(board_of(fleet()), &[Win::Open(Pane::Subagents)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Subagentes ─"));
    let text = rows(&buf, panel);
    assert_eq!(
        text[..7],
        [
            "● 1 corriendo   ✓ 1 terminado   ✕ 0 fallidos".to_owned(),
            String::new(),
            // How long it has been running, against the right edge.
            format!("{:<41}<1 min", "❯ ● Explore · claude-haiku-5-5"),
            "    tarea: mapear cómo se dibuja el HUD".to_owned(),
            "    ahora: ejecutando Grep · fn hud".to_owned(),
            "  ✓ review-risk · terminó hace <1 min".to_owned(),
            "    tarea no capturada".to_owned(),
        ]
    );
    assert_eq!(text[panel.height as usize - 1], " ↑↓  mover ·  Enter  abrir · clic en una fila");
    // The cursor, the glyph of each state, and the quiet text of what was not observed.
    assert!(all_fg(&cells(&buf, panel, "❯"), theme::CYAN) && all_fg(&cells(&buf, panel, "● Explore")[..1], theme::EMERALD));
    assert!(cells(&buf, panel, "Explore").iter().all(|c| c.fg == theme::TEXT && c.modifier.contains(Modifier::BOLD)), "the role is what is read first");
    assert!(all_fg(&cells(&buf, panel, "✓ review-risk")[..1], theme::EMERALD) && all_fg(&cells(&buf, panel, "tarea no capturada"), theme::MUTED));
    // The sub-agent under the cursor sits on the selection tint, all its rows, where the quiet words are the readable grey.
    assert!(all_fg(&cells(&buf, panel, "tarea:"), theme::NEUTRAL) && all_fg(&cells(&buf, panel, "mapear"), theme::TEXT) && all_fg(&cells(&buf, panel, "<1 min"), theme::NEUTRAL));
    for (row, tinted) in [(2, true), (3, true), (4, true), (5, false), (6, false)] {
        assert_eq!(buf[(panel.x + 10, panel.y + row)].bg == theme::SELECTED_BG, tinted, "row {row}");
    }
    // A running one with no tool open says so; the other states say what was observed, never more.
    let mut events = fleet();
    let mark = |kind: Kind, age: u64, id: &str, status: Option<Status>| {
        let mut e = tool("orch", kind, age, "general-purpose", None, id);
        e.status = status;
        e
    };
    events.extend([
        mark(Kind::SubagentStart, 9_000, "idle", None),
        mark(Kind::SubagentStart, 9_000, "bad", None),
        mark(Kind::SubagentEnd, 8_000, "bad", Some(Status::Error)),
        mark(Kind::SubagentStart, 9_000, "mute", None),
        mark(Kind::SubagentEnd, 8_000, "mute", None),
    ]);
    let mut lost = ev("gone", Kind::Prompt, 3 * 3_600_000);
    lost.parent_session_id = Some("orch".into());
    events.insert(0, lost);
    let board = after(board_of(events), &[Win::Open(Pane::Subagents)]);
    // 140 columns: the longest of these rows (the one with no result) fits the 56 cells of the panel whole.
    let (buf, panel) = drawn(&board, 140, 44, &State::default());
    let text = rows(&buf, panel);
    // Every state that has someone is counted; what does not fit the first row goes to the next one.
    assert_eq!(text[..3], ["● 2 corriendo   ✓ 1 terminado   ✕ 1 fallido", "○ 1 sin resultado   ◌ 1 perdido", ""]);
    let text = text.join("\n");
    for row in ["    ahora: sin herramienta abierta", "✕ general-purpose · falló hace <1 min", "○ general-purpose · sin resultado · hace <1 min", "◌ subagente · sin eventos hace 3 h 00 min"] {
        assert!(text.contains(row), "{row}\n{text}");
    }
    assert!(all_fg(&cells(&buf, panel, "✕ general-purpose")[..1], theme::RUBY) && all_fg(&cells(&buf, panel, "◌ subagente")[..1], theme::AMBER));
    // No sub-agent at all: the window says so and offers no keys.
    let board = after(board_of(quiet()), &[Win::Open(Pane::Subagents)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    let text: Vec<String> = rows(&buf, panel).into_iter().filter(|row| !row.is_empty()).collect();
    assert_eq!(text, ["● 0 corriendo   ✓ 0 terminados   ✕ 0 fallidos", "sin subagentes"]);
}

#[test]
fn the_cursor_moves_in_the_list_and_enter_opens_the_sheet_of_a_subagent() {
    let mut events = fleet();
    // The Explore ran a command of its own, and the child session launched a child of its own.
    let mut ran = by(tool("orch", Kind::ToolStart, 26_000, "Bash", Some("rg hud src"), "b9"), "Explore", "ag1");
    ran.model = Some("claude-haiku-5-5".into());
    let mut ran_end = by(tool("orch", Kind::ToolEnd, 25_000, "Bash", None, "b9"), "Explore", "ag1");
    ran_end.status = Some(Status::Ok);
    let mut grandkid = by(ev("grandkid", Kind::Prompt, 35_000), "scout", "grandkid");
    grandkid.parent_session_id = Some("kid".into());
    grandkid.text = Some("busca los tests".into());
    events.splice(4..4, [ran, ran_end, grandkid]);
    let mut board = after(board_of(events), &[Win::Open(Pane::Subagents)]);
    // A 140×40 terminal: the 58 columns of the detail hold the whole path of a sheet in its top border.
    // Down moves the cursor (clamped at both ends); it never leaves the list.
    assert!(!board.window(Win::Step(Dir::Up), size(140, 40)), "already on the first");
    assert!(board.window(Win::Step(Dir::Down), size(140, 40)));
    assert!(!board.window(Win::Step(Dir::Down), size(140, 40)), "already on the last");
    assert!(!board.window(Win::Page(Dir::Down), size(140, 40)));
    let (buf, panel) = drawn(&board, 140, 40, &State::default());
    assert!(rows(&buf, panel)[5].starts_with("❯ ✓ review-risk") && rows(&buf, panel)[2].starts_with("  ● Explore"), "{:?}", rows(&buf, panel));
    // Enter: the sheet of the one under the cursor, with what was and was not observed of it.
    assert!(board.window(Win::Enter, size(140, 40)));
    assert_eq!(nav(&board).sub.as_deref(), Some("kid"));
    let (buf, panel) = drawn(&board, 140, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Subagentes › review-risk ─") && top_border(&buf, panel).ends_with("─ Esc  volver ╮"), "{}", top_border(&buf, panel));
    let started = format!("inicio: {}", radar::local(NOW - 40_000, 0));
    let ended = format!("fin: {}", radar::local(NOW - 30_000, 0));
    assert_eq!(
        rows(&buf, panel).iter().take(16).map(|s| s.trim_end_matches('┃').trim_end().to_owned()).collect::<Vec<_>>(),
        [
            "✓ review-risk · modelo sin lectura",
            "terminado · hace <1 min",
            started.as_str(),
            ended.as_str(),
            "",
            "tarea",
            "  tarea no capturada",
            "",
            "comandos",
            "  sin comandos",
            "",
            "archivos",
            "  sin archivos observados",
            "",
            "subagentes",
            "  ● scout · corriendo · <1 min",
        ]
    );
    // Esc goes back to the list, with the cursor where it was; the first sub-agent's sheet has its task, tool and command.
    assert!(board.window(Win::Back, size(140, 40)));
    assert_eq!((nav(&board).pane, nav(&board).sub.clone(), nav(&board).cursor), (Some(Pane::Subagents), None, 1));
    assert!(board.window(Win::Page(Dir::Up), size(140, 40)) && board.window(Win::Enter, size(140, 40)));
    let (buf, panel) = drawn(&board, 140, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Subagentes › Explore ─"));
    let text: Vec<String> = rows(&buf, panel).iter().map(|s| s.trim_end_matches('┃').trim_end().to_owned()).collect();
    assert_eq!(text[..3], ["● Explore · claude-haiku-5-5", "corriendo · <1 min", "ahora: ejecutando Grep · fn hud"]);
    assert_eq!(text[5..7], ["tarea", "  mapear cómo se dibuja el HUD"]);
    assert_eq!(text[8..10], ["comandos".to_owned(), format!("  {:<49}✓ ok", "rg hud src")]);
    assert!(all_fg(&cells(&buf, panel, "✓ ok"), theme::EMERALD) && all_fg(&cells(&buf, panel, "comandos"), theme::NEUTRAL));
    // Enter inside a sheet does nothing; Esc twice returns to the overview.
    assert!(!board.window(Win::Enter, size(140, 40)));
    assert!(board.window(Win::Back, size(140, 40)) && board.window(Win::Back, size(140, 40)));
    assert_eq!(nav(&board), &Nav::default());
}

#[test]
fn the_activity_window_lists_the_open_tools_with_their_detail_and_the_commands_with_what_the_tool_reported() {
    let mut events = fleet();
    // A command whose end was seen without a verdict.
    events.splice(4..4, [tool("orch", Kind::ToolStart, 49_000, "Bash", Some("git status"), "c0"), tool("orch", Kind::ToolEnd, 48_500, "Bash", None, "c0")]);
    let board = after(board_of(events), &[Win::Open(Pane::Activity)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert_eq!(
        rows(&buf, panel)[..9],
        [
            "abiertas ahora".to_owned(),
            "  ⚙ Bash cargo test --lib".to_owned(),
            "  ⚙ Edit C:\\work\\one\\src\\quota.rs (+120/-80)".to_owned(),
            String::new(),
            "últimos comandos".to_owned(),
            // Newest first, what the tool reported against the right edge.
            format!("  {:<38}✕ falló", "cargo fmt --check"),
            format!("  {:<41}✓ ok", "cargo build"),
            format!("  {:<20}○ sin resultado observado", "git status"),
            String::new(),
        ]
    );
    assert!(all_fg(&cells(&buf, panel, "✕ falló"), theme::RUBY) && all_fg(&cells(&buf, panel, "✓ ok"), theme::EMERALD) && all_fg(&cells(&buf, panel, "○ sin resultado observado"), theme::MUTED));
    assert!(all_fg(&cells(&buf, panel, "⚙"), theme::CYAN));
    let text = rows(&buf, panel).join("\n");
    assert!(!text.contains("código de salida"), "the terminal has no exit codes, so it shows none\n{text}");
    // Nothing open and nothing run.
    let board = after(board_of(quiet()), &[Win::Open(Pane::Activity)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert_eq!(rows(&buf, panel)[0], "sin actividad");
}

#[test]
fn the_header_opens_the_session_sheet_with_the_facts_the_panel_listed() {
    let board = after(board_of(fleet()), &[Win::Open(Pane::Session)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Sesión ─"));
    let text = rows(&buf, panel);
    // Its two rows, with no mascot (that is the overview's), and the state as the overview words it.
    assert_eq!(text[..3], ["✻ claude · claude-opus-5-5 · esfuerzo high", "ejecutando herramienta · hace <1 min", ""], "the header stays on top of its own sheet");
    let labels: Vec<&str> = text[3..].iter().filter(|row| !row.starts_with(' ') && !row.is_empty()).map(|row| row.split(": ").next().unwrap()).collect();
    assert_eq!(labels, ["proyecto", "inicio", "última actividad", "estado", "terminada", "herramientas abiertas", "observación", "motivo", "cobertura", "último prompt"]);
    assert!(text.contains(&"proyecto: one".to_owned()) && text.contains(&"observación: en vivo".to_owned()) && text.contains(&"motivo: en curso".to_owned()), "{text:?}");
    assert!(all_fg(&cells(&buf, panel, "proyecto:"), theme::MUTED) && all_fg(&cells(&buf, panel, "one"), theme::TEXT) && all_fg(&cells(&buf, panel, "en vivo"), theme::EMERALD));
}

// odd/tasks/chat-envelope-direct-apis-spend-prompt.md S4: the prompt the agent received last, in its session sheet.
#[test]
fn the_session_sheet_ends_with_the_last_prompt_the_agent_received_cleaned_and_whole() {
    let mut events = fleet();
    let mut older = ev("orch", Kind::Prompt, 55_000);
    older.text = Some("primer encargo".into());
    let mut newest = ev("orch", Kind::Prompt, 9_000);
    newest.text = Some("Objetivo: arregla el HUD.\nContexto: \u{1b}[31mrojo\u{1b}[0m en 80 columnas.".into());
    // A sub-agent that lives inside the session got its own brief after that: it is not the row's prompt.
    let mut brief = by(ev("orch", Kind::Prompt, 8_000), "Explore", "ag1");
    brief.text = Some("brief del subagente".into());
    events.extend([older, newest, brief]);
    let board = after(board_of(events), &[Win::Open(Pane::Session)]);
    let prompt = model(&board).prompt.clone().expect("an observed session has a prompt entry");
    assert_eq!((prompt.head.as_str(), prompt.placeholder), ("hace <1 min", false));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    let text = rows(&buf, panel);
    let at = text.iter().position(|row| row.starts_with("último prompt: ")).unwrap_or_else(|| panic!("{text:#?}"));
    assert_eq!(text[at - 1], "", "a blank row sets it apart from the facts");
    assert_eq!(text[at..at + 3], ["último prompt: hace <1 min", "  Objetivo: arregla el HUD.", "  Contexto: rojo en 80 columnas."], "no escape sequence reaches the terminal");
    let all = text.join("\n");
    assert!(!all.contains("primer encargo") && !all.contains("brief del subagente"), "{all}");
    assert!(all_fg(&cells(&buf, panel, "último prompt:"), theme::MUTED) && all_fg(&cells(&buf, panel, "Objetivo: arregla el HUD."), theme::TEXT));
}

#[test]
fn a_prompt_without_captured_text_or_no_prompt_at_all_says_so() {
    // `fleet`'s only prompt of the orchestrator carries no text.
    let board = after(board_of(fleet()), &[Win::Open(Pane::Session)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    let text = rows(&buf, panel);
    let at = text.iter().position(|row| row.starts_with("último prompt: ")).unwrap_or_else(|| panic!("{text:#?}"));
    assert_eq!(text[at..at + 2], ["último prompt: hace 1 min", "  el texto no se capturó"]);
    assert!(all_fg(&cells(&buf, panel, "el texto no se capturó"), theme::MUTED));
    // A session that was never seen receiving one.
    let mut said = ev("mute", Kind::Message, 5_000);
    said.text = Some("hola".into());
    let board = after(board_of(vec![said]), &[Win::Open(Pane::Session)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(rows(&buf, panel).contains(&"último prompt: sin prompts observados".to_owned()), "{:#?}", rows(&buf, panel));
}

/// A message of forty numbered paragraphs under a heading: far more rows than the panel has.
fn long_message() -> Vec<AgentEvent> {
    let mut events = fleet();
    let mut said = ev("orch", Kind::Message, 4_000);
    said.text = Some(std::iter::once("# Informe".to_owned()).chain((1..=40).map(|i| format!("párrafo {i:02} con **énfasis**"))).collect::<Vec<_>>().join("\n\n"));
    events.push(said);
    events
}

#[test]
fn the_message_window_has_the_agents_mark_and_the_age_and_is_pinned_to_the_end_and_scrolls() {
    let mut board = after(board_of(long_message()), &[Win::Open(Pane::Message)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Mensaje ─"));
    // The text of the window without its right margin (the cell of the scroll thumb).
    let words = Rect { width: panel.width - 1, ..panel };
    let text = rows(&buf, words);
    assert_eq!(text[..2], ["✻ claude · hace <1 min", ""]);
    let mark = cells(&buf, panel, "✻ claude");
    assert!(all_fg(&mark, theme::identity("claude").color) && mark.iter().all(|c| c.modifier.contains(Modifier::BOLD)), "the agent's mark in its brand colour");
    // Pinned to its end, with the format of the chat: the last paragraph is on the last row, the heading is far above.
    assert_eq!(text[panel.height as usize - 1], "párrafo 40 con énfasis");
    assert!(all_fg(&cells(&buf, panel, "énfasis"), crate::tui::chat::STRONG) && !text.join("\n").contains("Informe") && !text.join("\n").contains("**"));
    // It does not fit, so the right margin shows where the view is: the thumb sits at the bottom.
    let margin = |buf: &Buffer| -> String { (panel.y + 2..panel.y + panel.height).map(|y| buf[(panel.x + panel.width - 1, y)].symbol().to_owned()).collect() };
    assert!(margin(&buf).ends_with('┃') && margin(&buf).starts_with('│'), "{}", margin(&buf));
    // Up scrolls towards the older rows, a page at a time too, and stops at the first row.
    assert!(!board.window(Win::Step(Dir::Down), size(120, 40)), "already at the end");
    assert!(board.window(Win::Step(Dir::Up), size(120, 40)));
    assert_eq!(nav(&board).scroll, 1);
    let (buf, _) = drawn(&board, 120, 40, &State::default());
    let last_two = rows(&buf, words)[panel.height as usize - 2..].to_vec();
    assert_eq!(last_two, ["párrafo 39 con énfasis", ""], "one row up: the last paragraph left, the blank row above it is now the last");
    assert!(board.window(Win::Wheel(Dir::Up), size(120, 40)));
    assert_eq!(nav(&board).scroll, 4, "a wheel notch is three rows");
    for _ in 0..20 {
        board.window(Win::Page(Dir::Up), size(120, 40));
    }
    assert!(!board.window(Win::Page(Dir::Up), size(120, 40)) && !board.window(Win::Step(Dir::Up), size(120, 40)), "clamped at the top");
    let (buf, _) = drawn(&board, 120, 40, &State::default());
    assert_eq!(rows(&buf, words)[..3], ["✻ claude · hace <1 min", "", "Informe"], "the head stays, the body starts at its first row");
    assert!(margin(&buf).starts_with('┃') && margin(&buf).ends_with('│'));
    assert!(board.window(Win::Page(Dir::Down), size(120, 40)), "and back down");
    // A message that fits has no thumb; no message is the muted placeholder under the mark alone.
    let board = after(board_of(fleet()), &[Win::Open(Pane::Message)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(!rows(&buf, panel).join("\n").contains('┃') && rows(&buf, panel).contains(&"• corre cargo test".to_owned()));
    let board = after(board_of(quiet()), &[Win::Open(Pane::Message)]);
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert_eq!(rows(&buf, panel)[..3], ["✻ claude", "", "sin mensajes del agente todavía"]);
    assert!(all_fg(&cells(&buf, panel, "sin mensajes del agente todavía"), theme::MUTED));
}

#[test]
fn the_window_stays_open_for_another_session_and_starts_again_and_a_project_header_suspends_it() {
    // Two sessions in two projects; the first one has sub-agents and a long message.
    let mut events = long_message();
    let mut other = ev("solo", Kind::Prompt, 90_000);
    other.project = Some("C:\\work\\two".into());
    events.insert(0, other);
    let mut board = after(board_of(events), &[Win::Open(Pane::Message), Win::Step(Dir::Up), Win::Step(Dir::Up)]);
    assert_eq!((nav(&board).pane, nav(&board).scroll), (Some(Pane::Message), 2));
    assert!(board.window_open());
    // Its sub-agent inside the session is the next line, a session of its own: the window stays open.
    board.act(&Action::Move(Dir::Down), NOW);
    assert!(board.window_open());
    // A project header: the summary is drawn, the keys go back to the radar, and the window is only suspended.
    board.act(&Action::Move(Dir::Down), NOW);
    assert!(!board.window_open(), "nothing to show a window for");
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert_eq!(rows(&buf, panel)[0], "proyecto: two");
    assert!(top_border(&buf, panel).starts_with("╭ Detalle ─") && !top_border(&buf, panel).contains("Esc"), "{}", top_border(&buf, panel));
    assert!(!board.window(Win::Step(Dir::Up), size(120, 40)) && !board.window(Win::Open(Pane::Files), size(120, 40)), "no window acts while a header is selected");
    // The next session: the same window, shown again, from its start.
    board.act(&Action::Move(Dir::Down), NOW);
    assert!(board.window_open());
    assert_eq!((nav(&board).pane, nav(&board).scroll), (Some(Pane::Message), 0));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Mensaje ─"));
    assert_eq!(rows(&buf, panel)[2], "sin mensajes del agente todavía", "the other session's own message");
    // The cursor and the sheet of the sub-agent list start again too.
    let mut board = after(board, &[Win::Open(Pane::Subagents)]);
    board.act(&Action::Move(Dir::Up), NOW);
    board.act(&Action::Move(Dir::Up), NOW);
    board.act(&Action::Move(Dir::Up), NOW);
    let mut board = after(board, &[Win::Step(Dir::Down), Win::Enter]);
    assert_eq!((nav(&board).cursor, nav(&board).sub.as_deref()), (1, Some("kid")));
    board.act(&Action::Move(Dir::Down), NOW);
    board.act(&Action::Move(Dir::Down), NOW);
    board.act(&Action::Move(Dir::Down), NOW);
    assert_eq!((nav(&board).pane, nav(&board).cursor, nav(&board).sub.clone()), (Some(Pane::Subagents), 0, None));
}

#[test]
fn a_subagent_that_leaves_closes_its_sheet_and_the_cursor_stays_on_one_that_exists() {
    let mut board = after(board_of(fleet()), &[Win::Open(Pane::Subagents), Win::Step(Dir::Down), Win::Enter]);
    assert_eq!(nav(&board).sub.as_deref(), Some("kid"));
    // The mirror now holds the orchestrator's own events only (the child session fell out of it).
    let events: Vec<AgentEvent> = fleet().into_iter().filter(|e| e.session_id == "orch").collect();
    assert!(board.sync(Some(Mirror { key: [2, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW));
    assert_eq!((nav(&board).pane, nav(&board).sub.clone(), nav(&board).cursor), (Some(Pane::Subagents), None, 0));
}

#[test]
fn the_detail_wears_the_cyan_halo_and_the_radar_rests_while_a_window_is_open_in_navigation_focus() {
    let corner = |buf: &Buffer, area: Rect| buf[(area.x, area.y)].fg;
    let panels = |state: &State| match layout_for(Rect::new(0, 0, 120, 40), chatting(state)) {
        Screen::Panels(p) => p,
        Screen::TooSmall(_) => panic!("too small"),
    };
    let open = after(board_of(fleet()), &[Win::Open(Pane::Subagents)]);
    let p = panels(&State::default());
    let (buf, _) = drawn(&open, 120, 40, &State::default());
    assert_eq!((corner(&buf, p.detail), corner(&buf, p.radar)), (theme::CYAN, theme::BORDER), "the keys go to the window");
    assert!(all_fg(&cells(&buf, p.detail, "Detalle › Subagentes"), theme::CYAN));
    // No window open: the radar has the keys, as before.
    let (buf, _) = drawn(&board_of(fleet()), 120, 40, &State::default());
    assert_eq!((corner(&buf, p.detail), corner(&buf, p.radar)), (theme::BORDER, theme::CYAN));
    // Typing to AETHER: the window is still drawn, but the keys are the input's, so it rests.
    let mut typing = State::default();
    typing.focus = Focus::Input;
    let (buf, _) = drawn(&open, 120, 40, &typing);
    let p = panels(&typing);
    assert_eq!((corner(&buf, p.detail), corner(&buf, p.radar), corner(&buf, p.aether)), (theme::BORDER, theme::BORDER, theme::FOCUS));
    assert!(all_fg(&cells(&buf, p.detail, "Detalle › Subagentes"), theme::NEUTRAL));
}

#[test]
fn no_size_of_the_panel_breaks_any_window() {
    // Every window, the sheet of a sub-agent included, drawn and scrolled in terminals from the smallest that has panels up.
    let wins = [vec![], vec![Win::Open(Pane::Session)], vec![Win::Open(Pane::Subagents)], vec![Win::Open(Pane::Subagents), Win::Enter], vec![Win::Open(Pane::Activity)], vec![Win::Open(Pane::Files)], vec![Win::Open(Pane::Message)]];
    for (w, h) in [(20, 6), (21, 7), (24, 9), (33, 12), (40, 14), (61, 20), (80, 24), (100, 32), (200, 60)] {
        for open in &wins {
            for events in [long_message(), quiet()] {
                let mut board = board_of(events);
                for win in open.iter().chain(&[Win::Step(Dir::Up), Win::Page(Dir::Up), Win::Wheel(Dir::Down), Win::Page(Dir::Down), Win::Step(Dir::Down)]) {
                    board.window(*win, size(w, h));
                    for focus in [Focus::Navigation, Focus::Input] {
                        let mut state = State::default();
                        state.focus = focus;
                        let (buf, panel) = drawn(&board, w, h, &state);
                        assert!(rows(&buf, panel).iter().all(|row| ratatui::text::Line::from(row.as_str()).width() <= usize::from(panel.width)), "{w}x{h} {open:?}");
                    }
                }
            }
        }
    }
}

/// Child sessions of a real agent are named by UUIDs. `clean` masks a hash-like token (32+ characters of letters and digits)
/// as a possible secret, so the id the engine reports for every one of them is the same mask: the sheet must still be the
/// one of the sub-agent the cursor is on.
#[test]
fn enter_opens_the_subagent_under_the_cursor_even_when_the_engine_masks_their_ids_alike() {
    let ids = ["3f2b8c1e-9d4a-4e7b-a1c6-5d8e2f0b7a91", "7a6d1c0f-2b3e-4f58-9c1d-8e4b6a2f3d05", "c91e5b7d-4a2f-4d36-8b0e-1f7a9c3d6e28"];
    let mut events = vec![ev("orch", Kind::Prompt, 60_000)];
    for (i, id) in ids.into_iter().enumerate() {
        let mut p = by(ev(id, Kind::Prompt, 40_000 - i as u64 * 1_000), &format!("rol-{i}"), id);
        p.parent_session_id = Some("orch".into());
        events.push(p);
    }
    let board = board_of(events.clone());
    let roles: Vec<String> = model(&board).subs.iter().map(|s| s.role.clone()).collect();
    assert_eq!(roles.len(), 3, "three sub-agents are listed: {roles:?}");
    for cursor in 0..roles.len() {
        let mut wins = vec![Win::Open(Pane::Subagents)];
        wins.extend(std::iter::repeat_n(Win::Step(Dir::Down), cursor));
        wins.push(Win::Enter);
        let board = after(board_of(events.clone()), &wins);
        let (buf, panel) = drawn(&board, 120, 40, &State::default());
        let title = top_border(&buf, panel);
        assert!(title.contains(&format!("Detalle › Subagentes › {}", roles[cursor])), "cursor {cursor} opens {}: {title}", roles[cursor]);
    }
}

// odd/tasks/aether-c2-observability-parity.md S2/S7: the session sheet says what is covered live for the session's harness.
#[test]
fn the_session_sheet_says_what_the_harness_of_the_session_is_covered_for_from_the_capabilities_table() {
    use crate::adapters::capabilities::{for_agent, for_harness};
    let board = board_of(fleet());
    let want = for_agent(Agent::Claude, None).unwrap().short();
    assert!(model(&board).facts.contains(&want), "{:?}", model(&board).facts);
    for (agent, source, harness) in [(Agent::Codex, None, "codex"), (Agent::Agy, None, "agy"), (Agent::Opencode, None, "opencode"), (Agent::Claude, Some("gentle-shell"), "gentle-shell")] {
        let mut events = quiet();
        for e in &mut events { e.agent = agent; e.source = source.map(str::to_owned); }
        let board = board_of(events);
        let want = for_harness(harness).unwrap().short();
        assert!(model(&board).facts.contains(&want), "{harness}: {:?}", model(&board).facts);
    }
    let (buf, panel) = drawn(&after(board_of(fleet()), &[Win::Open(Pane::Session)]), 160, 40, &State::default());
    assert!(rows(&buf, panel).iter().any(|row| row.starts_with("cobertura: permiso en vivo hook")), "the sheet draws the line (wrapped to the panel): {:#?}", rows(&buf, panel));
}

/// «Riel · Órbita», `o`: the overview is held on screen as the floating detail. A window opened from it goes back to
/// it and Esc on it closes it; a window opened by its number alone closes on Esc, as before.
#[test]
fn the_held_overview_takes_its_windows_back_and_closes_on_the_last_back() {
    let mut board = board_of(fleet());
    assert!(!board.content().unwrap().sheet_open(), "closed until asked");
    assert!(board.window(Win::Overview, size(120, 40)), "opening it is a change on screen");
    assert!(nav(&board).overview && nav(&board).pane.is_none());
    assert!(board.content().unwrap().sheet_open() && !board.window_open(), "the sheet is on screen and no window takes the radar's keys");
    assert!(!board.window(Win::Overview, size(120, 40)), "again: nothing changes");
    assert!(board.window(Win::Open(Pane::Subagents), size(120, 40)));
    assert!(nav(&board).overview && board.window_open(), "a window keeps the overview behind it");
    assert!(board.window(Win::Overview, size(120, 40)), "`o` on a window: back to the overview");
    assert!(nav(&board).pane.is_none() && nav(&board).overview);
    assert!(board.window(Win::Open(Pane::Message), size(120, 40)));
    assert!(board.window(Win::Back, size(120, 40)));
    assert!(nav(&board).pane.is_none() && nav(&board).overview, "Esc on a window: the overview");
    assert!(board.window(Win::Back, size(120, 40)));
    assert_eq!(nav(&board), &Nav::default(), "Esc on the overview closes it");
    assert!(!board.content().unwrap().sheet_open());
    assert!(board.window(Win::Open(Pane::Files), size(120, 40)));
    assert!(board.content().unwrap().sheet_open());
    assert!(board.window(Win::Back, size(120, 40)));
    assert!(!board.content().unwrap().sheet_open(), "a window opened by its number alone closes on Esc");
}

#[test]
fn a_blocked_agent_state_has_a_high_contrast_status_chip_in_default_and_light_themes() {
    let mut session = model(&board_of(quiet())).clone();
    session.state = "waiting-permission";
    let original = theme::active_theme();
    for palette in ["constelación", "alba"] {
        assert!(theme::preview_theme(palette), "{palette} exists");
        let status = header(&session, 80).remove(1);
        let state = status.spans.iter().find(|span| span.content == radar::state_word("waiting-permission")).unwrap();
        assert_eq!(state.style.fg, Some(theme::NEUTRAL), "status text stays readable on its tint in {palette}");
        assert_eq!(state.style.bg, Some(theme::tint(theme::AMBER)), "the blocked state has a semantic amber ground in {palette}");
        assert!(state.style.add_modifier.contains(Modifier::BOLD), "the blockage reads before secondary detail");
    }
    assert!(theme::preview_theme(original));
}

#[test]
fn the_latest_message_line_has_weight_without_losing_text_or_promoting_placeholders() {
    let message = last::Shown { head: "hace <1 min".into(), body: "Progreso anterior\nÚltimo avance".into(), placeholder: false };
    let rows = message_rows(&message, 40);
    let last = rows.last().unwrap();
    assert_eq!(last.spans[0].content, "Último avance");
    assert_eq!(last.spans[0].style.fg, Some(theme::CYAN));
    assert!(last.spans[0].style.add_modifier.contains(Modifier::BOLD));
    let placeholder = last::Shown { body: "Todavía sin mensaje".into(), placeholder: true, ..message };
    assert!(!message_rows(&placeholder, 40).iter().any(|line| line.spans.iter().any(|span| span.style.add_modifier.contains(Modifier::BOLD))));
}

#[test]
fn agy_uuid_subagents_show_real_roles_in_radar_tree_and_align_peek_after_turn_end() {
    let parent_id = "agy:11111111-2222-4333-8444-555555555555";
    let running_id = "agy:83f29dd8-f10e-4abc-b364-a80cd73f0e5a";
    let recent_done_id = "agy:7a6d1c0f-2b3e-4f58-9c1d-8e4b6a2f3d05";
    let old_done_id = "agy:c91e5b7d-4a2f-4d36-8b0e-1f7a9c3d6e28";

    let agy = |session: &str, kind: Kind, age: u64| {
        let mut e = ev(session, kind, age);
        e.agent = Agent::Agy;
        e
    };
    let agy_kid = |session: &str, kind: Kind, age: u64, role: &str| {
        let mut e = by(agy(session, kind, age), role, session.strip_prefix("agy:").unwrap());
        e.parent_session_id = Some(parent_id.into());
        e
    };

    let mut parent_end = agy(parent_id, Kind::TurnEnd, 60_000);
    parent_end.status = Some(Status::Ok);

    let mut recent_end = agy_kid(recent_done_id, Kind::TurnEnd, 120_000, "Independent Diff Verifier");
    recent_end.status = Some(Status::Ok);

    let mut old_end = agy_kid(old_done_id, Kind::TurnEnd, 900_000, "Web Search Security Auditor");
    old_end.status = Some(Status::Ok);

    let events = vec![
        agy(parent_id, Kind::Prompt, 1_000_000),
        parent_end,
        agy_kid(running_id, Kind::Prompt, 40_000, "subagent"),
        agy_kid(running_id, Kind::SessionStart, 35_000, "Direct API Search Worker"),
        agy_kid(running_id, Kind::ModelCall, 30_000, "Direct API Search Worker"),
        agy_kid(recent_done_id, Kind::Prompt, 150_000, "Independent Diff Verifier"),
        recent_end,
        agy_kid(old_done_id, Kind::Prompt, 960_000, "Web Search Security Auditor"),
        old_end,
    ];

    let board = board_of(events);
    let content = board.content().expect("board content");

    let mut tree_kids: Vec<(&str, Option<&str>, &str)> = content.tree.iter().filter_map(|line| match line {
        crate::tui::tree::TreeLine::Session { row, .. } if row.depth > 0 => {
            Some((row.id.as_str(), row.role.as_deref(), row.state))
        }
        _ => None,
    }).collect();
    tree_kids.sort_by_key(|(id, _, _)| *id);
    assert_eq!(
        tree_kids,
        vec![
            (recent_done_id, Some("Independent Diff Verifier"), "idle"),
            (running_id, Some("Direct API Search Worker"), "working"),
        ],
        "UUID AGY subagents resolve real roles in the radar tree and prune idle ones older than SUBAGENT_REST_MS"
    );

    let listed = crate::tui::roster::roster(&content.tree, content.selected, 70);
    let rendered: Vec<String> = listed.marks.iter()
        .map(|m| m.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
        .collect();
    assert!(rendered.iter().any(|r| r.contains("Direct API Search Worker")), "{rendered:#?}");
    assert!(rendered.iter().any(|r| r.contains("Independent Diff Verifier")), "{rendered:#?}");
    assert!(!rendered.iter().any(|r| r.contains("subagente")), "must not fall back to generic subagente: {rendered:#?}");

    let session = model(&board);
    let by_key = |k: &str| session.subs.iter().find(|s| s.key == k).unwrap_or_else(|| panic!("missing {k}: {:?}", session.subs));
    assert_eq!((by_key(running_id).role.as_str(), by_key(running_id).state), ("Direct API Search Worker", SubState::Running));
    assert_eq!((by_key(recent_done_id).role.as_str(), by_key(recent_done_id).state), ("Independent Diff Verifier", SubState::Done));
    assert_eq!((by_key(old_done_id).role.as_str(), by_key(old_done_id).state), ("Web Search Security Auditor", SubState::Done));

    let area = Rect::new(0, 0, 36, 20);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal.draw(|frame| crate::tui::render_peek(frame, area, session)).unwrap();
    let peek = rows(terminal.backend().buffer(), area);
    assert!(peek.iter().any(|r| r.contains("● Direct API Search Worker")), "{peek:#?}");
    assert!(peek.iter().any(|r| r.contains("✓ 2 terminados")), "{peek:#?}");
    assert!(!peek.iter().any(|r| r.contains("● Independent Diff Verifier") || r.contains("● Web Search Security Auditor")), "{peek:#?}");
}
