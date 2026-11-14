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
    // Narrower still (the chat layout): the age goes, then the effort; the state, the live flag and the model stay whole.
    let mut typing = State::default();
    typing.focus = Focus::Input;
    let (buf, panel) = drawn(&board_of(fleet()), 100, 32, &typing);
    assert_eq!((panel.width, rows(&buf, panel)[..2].to_vec()), (40, vec!["✻ claude · claude-opus-5-5".to_owned(), "⚙ ejecutando herramienta · ● vivo".to_owned()]));
}

#[test]
fn the_one_row_summary_of_the_message_keeps_the_end_of_its_last_line() {
    let last = "y termina con una frase bastante larga que no cabe en la fila compacta del panel: se ve su final.";
    let mut events = fleet();
    let mut said = ev("orch", Kind::Message, 4_000);
    said.text = Some(format!("primera línea\n\n{last}"));
    events.push(said);
    let (buf, panel) = drawn(&board_of(events), 80, 24, &State::default());
    // The row has 78 cells: the cap and the name take 16, the age and its dot 14, the «…» one; the rest is the tail,
    // which starts on a word.
    let tail: String = last.chars().skip(last.chars().count() - 47).collect();
    let tail = tail.trim_start();
    assert_eq!(rows(&buf, panel)[4], format!(" 4  Mensaje     hace <1 min · …{tail}"));
    assert!(all_fg(&cells(&buf, panel, "…"), theme::MUTED));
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
    assert_eq!(text[..4], ["2 modificados".to_owned(), String::new(), format!("{:<43}+120 −80", "quota.rs"), format!("{:<44}+40 −12", "theme.rs")]);
    assert!(!text.join("\n").contains("claude-opus") && !text.join("\n").contains("Actividad") && !text.join("\n").contains('╭'), "{text:?}");
    // Another number goes straight to another window; back returns to the overview, and there is nothing behind it.
    assert!(board.window(Win::Open(Pane::Activity), size(120, 40)));
    assert!(top_border(&drawn(&board, 120, 40, &State::default()).0, panel).starts_with("╭ Detalle › Actividad ─"));
    assert!(board.window(Win::Back, size(120, 40)));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle ─") && !top_border(&buf, panel).contains("Esc"), "{}", top_border(&buf, panel));
    assert!(rows(&buf, panel)[2].starts_with("╭ 1  Subagentes"), "the overview is back");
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
            format!("{:<45}<1 min", "❯ ● Explore · claude-haiku-5-5"),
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
    let (buf, panel) = drawn(&board, 120, 44, &State::default());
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
    // Down moves the cursor (clamped at both ends); it never leaves the list.
    assert!(!board.window(Win::Step(Dir::Up), size(120, 40)), "already on the first");
    assert!(board.window(Win::Step(Dir::Down), size(120, 40)));
    assert!(!board.window(Win::Step(Dir::Down), size(120, 40)), "already on the last");
    assert!(!board.window(Win::Page(Dir::Down), size(120, 40)));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(rows(&buf, panel)[5].starts_with("❯ ✓ review-risk") && rows(&buf, panel)[2].starts_with("  ● Explore"), "{:?}", rows(&buf, panel));
    // Enter: the sheet of the one under the cursor, with what was and was not observed of it.
    assert!(board.window(Win::Enter, size(120, 40)));
    assert_eq!(nav(&board).sub.as_deref(), Some("kid"));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Subagentes › review-risk ─") && top_border(&buf, panel).ends_with("─ Esc  volver ╮"), "{}", top_border(&buf, panel));
    let started = format!("inicio: {}", radar::local(NOW - 40_000, 0));
    let ended = format!("fin: {}", radar::local(NOW - 30_000, 0));
    assert_eq!(
        rows(&buf, panel)[..16],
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
            "  sin archivos",
            "",
            "subagentes",
            "  ● scout · corriendo · <1 min",
        ]
    );
    // Esc goes back to the list, with the cursor where it was; the first sub-agent's sheet has its task, tool and command.
    assert!(board.window(Win::Back, size(120, 40)));
    assert_eq!((nav(&board).pane, nav(&board).sub.clone(), nav(&board).cursor), (Some(Pane::Subagents), None, 1));
    assert!(board.window(Win::Page(Dir::Up), size(120, 40)) && board.window(Win::Enter, size(120, 40)));
    let (buf, panel) = drawn(&board, 120, 40, &State::default());
    assert!(top_border(&buf, panel).starts_with("╭ Detalle › Subagentes › Explore ─"));
    let text = rows(&buf, panel);
    assert_eq!(text[..3], ["● Explore · claude-haiku-5-5", "corriendo · <1 min", "ahora: ejecutando Grep · fn hud"]);
    assert_eq!(text[5..7], ["tarea", "  mapear cómo se dibuja el HUD"]);
    assert_eq!(text[8..10], ["comandos".to_owned(), format!("  {:<45}✓ ok", "rg hud src")]);
    assert!(all_fg(&cells(&buf, panel, "✓ ok"), theme::EMERALD) && all_fg(&cells(&buf, panel, "comandos"), theme::NEUTRAL));
    // Enter inside a sheet does nothing; Esc twice returns to the overview.
    assert!(!board.window(Win::Enter, size(120, 40)));
    assert!(board.window(Win::Back, size(120, 40)) && board.window(Win::Back, size(120, 40)));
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
            format!("  {:<42}✕ falló", "cargo fmt --check"),
            format!("  {:<45}✓ ok", "cargo build"),
            format!("  {:<24}○ sin resultado observado", "git status"),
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
    assert_eq!(text[..3], ["✻ claude · claude-opus-5-5 · esfuerzo high", "⚙ ejecutando herramienta · hace <1 min · ● vivo", ""], "the header stays on top of its own sheet");
    let labels: Vec<&str> = text[3..].iter().filter(|row| !row.starts_with(' ') && !row.is_empty()).map(|row| row.split(": ").next().unwrap()).collect();
    assert_eq!(labels, ["proyecto", "inicio", "última actividad", "estado", "terminada", "herramientas abiertas", "observación", "motivo"]);
    assert!(text.contains(&"proyecto: one".to_owned()) && text.contains(&"observación: en vivo".to_owned()) && text.contains(&"motivo: en curso".to_owned()), "{text:?}");
    assert!(all_fg(&cells(&buf, panel, "proyecto:"), theme::MUTED) && all_fg(&cells(&buf, panel, "one"), theme::TEXT) && all_fg(&cells(&buf, panel, "en vivo"), theme::EMERALD));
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
    assert!(all_fg(&cells(&buf, panel, "énfasis"), Color::Rgb(255, 214, 140)) && !text.join("\n").contains("Informe") && !text.join("\n").contains("**"));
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
    let mut board = after(board, &[Win::Step(Dir::Down), Win::Enter]);
    assert_eq!((nav(&board).cursor, nav(&board).sub.as_deref()), (1, Some("kid")));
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
