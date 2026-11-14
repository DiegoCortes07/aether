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
    board.act(&Action::Move(Dir::Up), NOW);
    assert_eq!(board.content().unwrap().session, None, "a project is not a session");
}

// ---------- T2: the overview (header, four windows, compact rows, borders, empty states) ----------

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

/// What the inside of window `pane` reads, row by row (the grid layout: inside its border and its padding).
fn window_rows(buf: &Buffer, panel: Rect, pane: usize) -> Vec<String> {
    let w = plan(panel).windows[pane];
    rows(buf, Rect::new(w.x + 2, w.y + 1, w.width - 4, w.height - 2)).into_iter().filter(|row| !row.is_empty()).collect()
}

#[test]
fn the_header_names_the_agent_its_model_and_effort_then_its_state_its_age_and_whether_it_is_live() {
    let (buf, panel) = drawn(&board_of(fleet()), 120, 40, &State::default());
    let text = rows(&buf, panel);
    assert_eq!(text[0], "✻ claude · claude-opus-5-5 · esfuerzo high");
    assert_eq!(text[1], "⚙ ejecutando herramienta · hace <1 min · ● vivo");
    let name = cells(&buf, panel, "✻ claude");
    assert!(all_fg(&name, theme::identity("claude").color) && name.iter().all(|c| c.modifier.contains(Modifier::BOLD)), "the mascot and the name wear the brand colour");
    assert!(all_fg(&cells(&buf, panel, "claude-opus-5-5"), theme::TEXT) && all_fg(&cells(&buf, panel, "esfuerzo high"), theme::MUTED));
    assert!(all_fg(&cells(&buf, panel, "⚙ ejecutando herramienta"), theme::CYAN), "the glyph and the colour of the state");
    assert!(all_fg(&cells(&buf, panel, "hace <1 min"), theme::MUTED) && all_fg(&cells(&buf, panel, "● vivo"), theme::EMERALD));
    // A mirror that is not live says so in amber; a model nobody reported is said, never guessed.
    let mut lost = Board::default();
    lost.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Incomplete, offset_min: 0, events: Some(quiet()) }), NOW);
    let (buf, panel) = drawn(&lost, 120, 40, &State::default());
    let text = rows(&buf, panel);
    assert_eq!(text[0], "✻ claude · modelo sin lectura");
    assert_eq!(text[1], "● trabajando · hace <1 min · no en vivo");
    assert!(all_fg(&cells(&buf, panel, "no en vivo"), theme::AMBER) && all_fg(&cells(&buf, panel, "modelo sin lectura"), theme::MUTED));
    // A panel too narrow for the whole state row drops the word «hace», never the live flag at its end.
    let (buf, panel) = drawn(&board_of(fleet()), 100, 32, &State::default());
    assert_eq!((panel.width, rows(&buf, panel)[1].as_str()), (43, "⚙ ejecutando herramienta · <1 min · ● vivo"));
}

#[test]
fn the_four_windows_wear_their_number_and_each_shows_a_summary_of_its_own() {
    let (buf, panel) = drawn(&board_of(fleet()), 120, 40, &State::default());
    let text = rows(&buf, panel).join("\n");
    for title in ["╭ 1  Subagentes ─", "╭ 2  Actividad ─", "╭ 3  Archivos ─", "╭ 4  Mensaje ─"] {
        assert!(text.contains(title), "{title}\n{text}");
    }
    // The number is a key cap, like the keys of every legend.
    let cap = cells(&buf, panel, " 1 ");
    assert!(cap.iter().all(|c| c.fg == theme::CYAN && c.bg == theme::PILL_BG && c.modifier.contains(Modifier::BOLD)));
    // Subagentes: counts by state, then the roles.
    assert_eq!(window_rows(&buf, panel, 0), ["● 1 corriendo", "✓ 1 terminado", "Explore · review-risk"]);
    // Actividad: the open tools (newest first), the latest commands, how many are open.
    assert_eq!(window_rows(&buf, panel, 1), ["⚙ Bash cargo test --l…", "⚙ Edit quota.rs", "✕ cargo fmt --check", "✓ cargo build", "2 abiertas ahora"]);
    // Archivos: how many, then the newest with the lines the data carried.
    assert_eq!(window_rows(&buf, panel, 2), ["2 modificados", "quota.rs     +120 −80", "theme.rs      +40 −12"]);
    // Mensaje: its age, then the end of the message.
    assert_eq!(window_rows(&buf, panel, 3), ["hace <1 min", "Hecho", "Rediseñé las baterías", "de cuota.", "• cambié dos", "  archivos", "• corre cargo test"]);
    let window = plan(panel).windows;
    assert!(all_fg(&cells(&buf, window[0], "● 1"), theme::EMERALD) && all_fg(&cells(&buf, window[1], "✕"), theme::RUBY));
    assert!(all_fg(&cells(&buf, window[2], "+120"), theme::EMERALD) && all_fg(&cells(&buf, window[2], "−80"), theme::RUBY));
    assert!(all_fg(&cells(&buf, window[3], "hace <1 min"), theme::MUTED));
}

#[test]
fn a_window_with_something_live_wears_a_coloured_border_and_the_others_rest() {
    let border = |buf: &Buffer, panel: Rect, pane: usize| {
        let w = plan(panel).windows[pane];
        (buf[(w.x, w.y)].symbol().to_owned(), buf[(w.x, w.y)].fg)
    };
    let (buf, panel) = drawn(&board_of(fleet()), 120, 40, &State::default());
    assert_eq!(border(&buf, panel, 0), ("╭".to_owned(), theme::CYAN), "a sub-agent is running");
    assert_eq!(border(&buf, panel, 1), ("╭".to_owned(), theme::CYAN), "a tool is open");
    assert_eq!((border(&buf, panel, 2).1, border(&buf, panel, 3).1), (theme::BORDER, theme::BORDER), "nothing live in the files or the message");
    assert!(all_fg(&cells(&buf, panel, "Subagentes"), theme::CYAN) && all_fg(&cells(&buf, panel, "Archivos"), theme::NEUTRAL));
    // One failed: ruby wins over the running ones, it needs a look.
    let mut events = fleet();
    let mut failed = by(ev("orch", Kind::ToolStart, 9_000), "general-purpose", "ag2");
    failed.tool = Some("Read".into());
    let mut end = tool("orch", Kind::SubagentEnd, 8_000, "general-purpose", None, "ag2");
    end.status = Some(Status::Error);
    events.extend([failed, end]);
    let (buf, panel) = drawn(&board_of(events), 120, 40, &State::default());
    assert_eq!(border(&buf, panel, 0).1, theme::RUBY);
    assert_eq!(window_rows(&buf, panel, 0)[..3], ["● 1 corriendo", "✓ 1 terminado", "✕ 1 fallido"]);
}

#[test]
fn an_empty_window_is_dimmed_and_says_so() {
    let (buf, panel) = drawn(&board_of(quiet()), 120, 40, &State::default());
    assert_eq!(window_rows(&buf, panel, 0), ["sin subagentes"]);
    assert_eq!(window_rows(&buf, panel, 1), ["sin actividad"]);
    assert_eq!(window_rows(&buf, panel, 2), ["sin archivos"]);
    assert_eq!(window_rows(&buf, panel, 3), ["sin mensajes del", "agente todavía"], "the existing placeholder");
    for words in ["sin subagentes", "sin actividad", "sin archivos", "agente todavía", "Subagentes", "Mensaje"] {
        assert!(all_fg(&cells(&buf, panel, words), theme::MUTED), "{words} is quiet");
    }
    let cap = cells(&buf, panel, " 1 ");
    assert!(cap.iter().all(|c| c.fg == theme::NEUTRAL && !c.modifier.contains(Modifier::BOLD)), "the number of an empty window does not shine");
    let w = plan(panel).windows[0];
    assert_ne!(buf[(w.x, w.y)].fg, theme::CYAN);
}

#[test]
fn the_grid_needs_forty_columns_and_ten_rows_and_a_smaller_panel_gets_one_row_per_window() {
    let at = |w: u16, h: u16| plan(Rect::new(3, 5, w, h));
    assert_eq!((GRID_MIN_WIDTH, GRID_MIN_HEIGHT), (40, 10));
    // The grid: two header rows, then two rows of two windows that share the rest (the lower row takes the odd one).
    let p = at(40, 10);
    assert!(p.grid && !at(39, 10).grid && !at(40, 9).grid);
    assert_eq!(p.header, Rect::new(3, 5, 40, 2));
    assert_eq!(p.windows, [Rect::new(3, 7, 19, 4), Rect::new(23, 7, 20, 4), Rect::new(3, 11, 19, 4), Rect::new(23, 11, 20, 4)]);
    assert_eq!(at(53, 19).windows.map(|w| w.height), [8, 8, 9, 9]);
    // Compact: one row per window under the header; a short panel keeps the windows and gives up the header rows.
    let p = at(39, 10);
    assert_eq!((p.header, p.windows), (Rect::new(3, 5, 39, 2), [Rect::new(3, 7, 39, 1), Rect::new(3, 8, 39, 1), Rect::new(3, 9, 39, 1), Rect::new(3, 10, 39, 1)]));
    assert_eq!([6, 5, 4, 3, 0].map(|h| at(60, h).header.height), [2, 1, 0, 0, 0]);
    assert_eq!(at(60, 3).windows.map(|w| w.height), [1, 1, 1, 0], "what does not fit is not drawn");
    // The stacked 80×24 terminal leaves the panel five rows: one of header and the four windows, each with its key cap.
    let (buf, panel) = drawn(&board_of(fleet()), 80, 24, &State::default());
    assert_eq!((panel.width, panel.height), (78, 5));
    assert_eq!(
        rows(&buf, panel),
        [
            "✻ claude · claude-opus-5-5 · esfuerzo high",
            " 1  Subagentes  ● 1 corriendo · ✓ 1",
            " 2  Actividad   ⚙ Bash cargo test --lib · 2 abiertas",
            " 3  Archivos    2 modificados · quota.rs, theme.rs",
            " 4  Mensaje     hace <1 min · • corre cargo test",
        ]
    );
    let cap = cells(&buf, panel, " 3 ");
    assert!(cap.iter().all(|c| c.fg == theme::CYAN && c.bg == theme::PILL_BG), "the number is a key cap there too");
    assert!(all_fg(&cells(&buf, panel, "Subagentes"), theme::CYAN) && all_fg(&cells(&buf, panel, "Archivos"), theme::NEUTRAL), "the live accent is kept on the name");
    // The chat layout at 100×32 is compact too, with both header rows.
    let mut typing = State::default();
    typing.focus = Focus::Input;
    let (buf, panel) = drawn(&board_of(fleet()), 100, 32, &typing);
    assert!(!plan(panel).grid && plan(panel).header.height == 2, "{panel:?}");
    assert!(rows(&buf, panel)[2].starts_with(" 1  Subagentes  ● 1 corriendo"), "{:?}", rows(&buf, panel));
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
    assert_eq!(text[..4], ["proyecto: one", "sesiones: 1", "activos: 1", "selecciona una sesión para ver su detalle"]);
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
