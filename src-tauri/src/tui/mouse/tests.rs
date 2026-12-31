//! Hit-testing against what the last frame drew (T18b, S25): every expectation is found on the drawn screen, never hardcoded.

use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::tui::keys::{Dir, Modal, State};
use crate::tui::layout::{layout, Panels, Screen};
use crate::tui::radar::Coverage;
use crate::tui::{render_board_chat, Board, Mirror};
use crossterm::event::{KeyModifiers, MouseButton, MouseEventKind};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

const NOW: u64 = 10_000_000_000;

fn ev(session: &str, ts: u64, project: &str) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, Kind::Prompt);
    e.project = Some(project.into());
    e
}

/// Projects `one` and `two` with one session each, then `extra` more projects (a radar that has to scroll).
fn board(extra: usize) -> Board {
    let mut events = vec![ev("alpha", NOW - 30_000, "C:\\work\\one"), ev("beta", NOW - 70_000, "C:\\work\\two")];
    for i in 0..extra {
        events.push(ev(&format!("s{i}"), NOW - 100_000 - i as u64 * 1_000, &format!("C:\\work\\extra{i}")));
    }
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW);
    board
}

fn area(w: u16, h: u16) -> Rect {
    Rect::new(0, 0, w, h)
}

fn panels(w: u16, h: u16) -> Panels {
    match layout(area(w, h)) {
        Screen::Panels(p) => p,
        Screen::TooSmall(_) => panic!("too small"),
    }
}

/// The frame the loop would draw for `board`, one string per row.
fn frame(board: &Board, w: u16, h: u16, modal: bool) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut state = State::default();
    state.modal = modal.then_some(Modal::Provider);
    terminal.draw(|f| render_board_chat(f, &state, None, board.content(), &Picker::default(), None)).unwrap();
    let buf = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect()
}

/// Column and row of the first cell of `needle` on the drawn screen.
fn find(rows: &[String], needle: &str) -> (u16, u16) {
    for (y, row) in rows.iter().enumerate() {
        if let Some(at) = row.find(needle) {
            return (row[..at].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle:?} not drawn:\n{}", rows.join("\n"));
}

/// Like `find`, from the bottom: a word the radar list on the left also says (a sub-agent's role) is found in the detail.
fn find_last(rows: &[String], needle: &str) -> (u16, u16) {
    for (y, row) in rows.iter().enumerate().rev() {
        if let Some(at) = row.rfind(needle) {
            return (row[..at].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle:?} not drawn:
{}", rows.join("
"));
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }
}
fn click(column: u16, row: u16) -> MouseEvent {
    mouse(MouseEventKind::Down(MouseButton::Left), column, row)
}

fn act_on(board: &Board, w: u16, h: u16, modal: bool, ev: MouseEvent) -> Action {
    let picker = Picker::default();
    act(&View { area: area(w, h), content: board.content(), modal, help: false, chat: false, picker: &picker, preview: None, input_rows: 1, typing: false }, ev)
}

fn line_of(board: &Board, text: &str) -> usize {
    board.content().unwrap().tree.iter().position(|l| l.line().contains(text)).unwrap_or_else(|| panic!("{text}"))
}

#[test]
fn a_click_on_a_session_row_picks_that_line_without_folding() {
    let b = board(0);
    let rows = frame(&b, 120, 30, false);
    // The session of project `two` is the row under its name, from the same cell on (project `one` may stand beside it).
    let (hx, hy) = find(&rows, "two");
    let under: String = rows[usize::from(hy) + 1].chars().skip(usize::from(hx)).collect();
    let (dx, _) = find(std::slice::from_ref(&under), "✻ claude");
    let expected = line_of(&b, "two") + 1;
    assert_eq!(act_on(&b, 120, 30, false, click(hx + dx, hy + 1)), Action::Pick { line: expected, fold: false });
}

#[test]
fn a_click_on_a_project_name_picks_it_and_folds() {
    let b = board(0);
    let rows = frame(&b, 120, 30, false);
    let (x, y) = find(&rows, "two");
    assert_eq!(act_on(&b, 120, 30, false, click(x, y)), Action::Pick { line: line_of(&b, "two"), fold: true });
    // The two cells of its gutter are part of it.
    assert_eq!(act_on(&b, 120, 30, false, click(x - 2, y)), Action::Pick { line: line_of(&b, "two"), fold: true });
    assert_eq!(act_on(&b, 120, 30, false, click(x + 2, y)), Action::Pick { line: line_of(&b, "two"), fold: true });
    assert_eq!(act_on(&b, 120, 30, false, click(x + 5, y)), Action::None, "past the name");
}

#[test]
fn a_click_on_a_folded_project_unfolds_it_too() {
    let mut b = board(0);
    b.act(&Action::Pick { line: line_of(&b, "two"), fold: true }, NOW);
    let rows = frame(&b, 120, 30, false);
    let (x, y) = find(&rows, "two · 1 sesión");
    assert_eq!(act_on(&b, 120, 30, false, click(x, y)), Action::Pick { line: line_of(&b, "two"), fold: true });
    assert_eq!(act_on(&b, 120, 30, false, click(x + 8, y)), Action::Pick { line: line_of(&b, "two"), fold: true }, "what it hides is part of the name");
}

#[test]
fn a_click_anywhere_on_a_row_picks_its_session_a_listed_sub_agent_its_own_and_an_empty_cell_nothing() {
    // Project `one`: `alpha` and `gamma`, which waits for a permission. Project `two`: `beta` with a sub-agent.
    let mut wait = AgentEvent::new(Agent::Codex, "gamma", NOW - 60_000, Kind::PermissionRequest);
    wait.project = Some("C:/work/one".into());
    let mut kid = ev("kid", NOW - 20_000, "C:/work/two");
    kid.parent_session_id = Some("beta".into());
    let events = vec![ev("alpha", NOW - 30_000, "C:/work/one"), ev("beta", NOW - 70_000, "C:/work/two"), wait, kid];
    let mut b = Board::default();
    b.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW);
    let line = |b: &Board, id: &str| b.ids.iter().position(|x| x == id).unwrap_or_else(|| panic!("{id}"));
    // With `alpha` selected the session `beta` is closed: its sub-agent is a count after its name.
    b.act(&Action::Pick { line: line(&b, "alpha"), fold: false }, NOW);
    let rows = frame(&b, 160, 30, false);
    let (x, y) = find(&rows, "✻ claude +1");
    // The whole row is the session's: its state glyph, its name, its count, what it does and since when.
    let (state, _) = find(std::slice::from_ref(&rows[usize::from(y)]), "trabajando");
    let (age, _) = find(std::slice::from_ref(&rows[usize::from(y)]), "1m");
    for at in [x - 2, x, x + 2, x + 10, state + 3, age + 1] {
        assert_eq!(act_on(&b, 160, 30, false, click(at, y)), Action::Pick { line: line(&b, "beta"), fold: false }, "cell {at} of the row");
    }
    // What `gamma` waits for is said on its own row, in the column every state is said in.
    let (wx, wy) = find(&rows, "espera permiso");
    assert_eq!(act_on(&b, 160, 30, false, click(wx + 3, wy)), Action::Pick { line: line(&b, "gamma"), fold: false });
    assert_eq!(find(&rows, "⬡ codex").1, wy);
    assert_eq!(wx + "espera permiso".chars().count() as u16, state + "trabajando".chars().count() as u16, "the words end at the same cell");
    // Past the end of a row the panel is empty, and so is the rest of a project's row after its name (160 columns: the
    // radar is wider than the widest row it stretches, so there are cells past its end).
    let p = panels(160, 30);
    assert_eq!(act_on(&b, 160, 30, false, click(p.radar.x + p.radar.width - 2, y)), Action::None);
    assert_eq!(act_on(&b, 160, 30, false, click(p.radar.x + p.radar.width - 2, p.radar.y + 1)), Action::None);
    // Selecting `beta` lists its sub-agent under it: it has its own row and its own click.
    b.act(&Action::Pick { line: line(&b, "beta"), fold: false }, NOW);
    let rows = frame(&b, 160, 30, false);
    let (x, y) = find(&rows, "└ subagente");
    assert_eq!(act_on(&b, 160, 30, false, click(x, y)), Action::Pick { line: line(&b, "kid"), fold: false });
    assert_eq!(act_on(&b, 160, 30, false, click(x + 30, y)), Action::Pick { line: line(&b, "kid"), fold: false }, "its state word too");
}

#[test]
fn the_click_uses_the_scroll_the_radar_drew() {
    let mut b = board(6);
    for _ in 0..20 {
        b.act(&Action::Move(Dir::Down), NOW);
    }
    // A narrow terminal: the list is taller than the panel (the radar takes at most a quarter of the stacked body), so it
    // scrolls to keep the selection in view.
    let (w, h) = (40, 36);
    let rows = frame(&b, w, h, false);
    let p = panels(w, h);
    let tree = &b.content().unwrap().tree;
    let radar: Vec<(u16, &String)> = (p.radar.y + 1..p.radar.y + p.radar.height - 1).map(|y| (y, &rows[usize::from(y)])).collect();
    let mut drawn = 0;
    let mut headers = 0;
    for (line, entry) in tree.iter().enumerate() {
        let crate::tui::tree::TreeLine::Header { name, .. } = entry else { continue };
        headers += 1;
        // The name with the space after it: `extra1` is not found inside another name.
        let Some((y, row)) = radar.iter().find(|(_, row)| row.contains(&format!(" {name} "))) else { continue };
        let (x, _) = find(std::slice::from_ref(*row), &format!(" {name} "));
        assert_eq!(act_on(&b, w, h, false, click(x + 1, *y)), Action::Pick { line, fold: true }, "{name} is what row {y} shows");
        drawn += 1;
    }
    assert!(drawn >= 1 && drawn < headers, "the list scrolled: {drawn} of {headers} projects are drawn\n{}", rows.join("\n"));
    assert!(!radar.iter().any(|(_, row)| row.contains(" one ")), "the first project scrolled out\n{}", rows.join("\n"));
}

#[test]
fn the_radar_header_row_and_empty_cells_pick_nothing() {
    let mut b = Board::default();
    b.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Incomplete, offset_min: 0, events: Some(vec![]) }), NOW);
    let p = panels(120, 30);
    assert_eq!(act_on(&b, 120, 30, false, click(p.radar.x + 2, p.radar.y + 1)), Action::None, "the incomplete-data header row");
    assert_eq!(act_on(&b, 120, 30, false, click(p.radar.x + 2, p.radar.y + 5)), Action::None, "below the last row");
    assert_eq!(act_on(&Board::default(), 120, 30, false, click(p.radar.x + 2, p.radar.y + 1)), Action::None, "no content yet");
    // The radar frame itself is not a row.
    assert_eq!(act_on(&board(0), 120, 30, false, click(p.radar.x, p.radar.y)), Action::None);
}

#[test]
fn a_click_anywhere_in_the_aether_panel_focuses_the_input() {
    let b = board(0);
    for (w, h) in [(120, 30), (80, 30)] {
        let p = panels(w, h);
        for (x, y) in [(p.aether.x, p.aether.y), (p.aether.x + p.aether.width / 2, p.aether.y + p.aether.height / 2), (p.aether.x + p.aether.width - 1, p.aether.y + p.aether.height - 1)] {
            assert_eq!(act_on(&b, w, h, false, click(x, y)), Action::FocusInput, "{w}x{h} at {x},{y}");
        }
    }
}

#[test]
fn a_click_on_the_input_row_focuses_the_input() {
    let p = panels(120, 30);
    assert_eq!(act_on(&board(0), 120, 30, false, click(p.input.x + 4, p.input.y)), Action::FocusInput);
}

#[test]
fn the_wheel_over_the_aether_panel_scrolls_the_chat_three_lines_per_notch() {
    let b = board(0);
    let p = panels(120, 30);
    let (x, y) = (p.aether.x + 3, p.aether.y + 3);
    assert_eq!(act_on(&b, 120, 30, false, mouse(MouseEventKind::ScrollUp, x, y)), Action::ChatWheel(3));
    assert_eq!(act_on(&b, 120, 30, false, mouse(MouseEventKind::ScrollDown, x, y)), Action::ChatWheel(-3));
}

/// 2026-12-15: «si estoy escribiendo, al moverme con la rueda del ratón, debe moverse el chat».
#[test]
fn while_typing_the_wheel_scrolls_the_chat_wherever_the_pointer_rests() {
    let b = board(0);
    let p = panels(120, 30);
    let picker = Picker::default();
    let over = |modal: bool, typing: bool, rect: Rect| act(&View { area: area(120, 30), content: b.content(), modal, help: false, chat: false, picker: &picker, preview: None, input_rows: 1, typing },
        mouse(MouseEventKind::ScrollUp, rect.x + rect.width / 2, rect.y + rect.height / 2));
    for rect in [p.aether, p.input, p.radar, p.quota, p.detail, p.hud] {
        assert_eq!(over(false, true, rect), Action::ChatWheel(3), "{rect:?}");
        assert_eq!(over(true, true, rect), Action::ModalMove(Dir::Up), "a modal keeps it: {rect:?}");
    }
    assert_eq!(over(false, false, p.radar), Action::Move(Dir::Up), "out of the input the radar has its wheel");
    assert_eq!(over(false, false, p.input), Action::None);
}

#[test]
fn the_wheel_over_the_radar_moves_the_selection_one_line() {
    let b = board(0);
    let p = panels(120, 30);
    let (x, y) = (p.radar.x + 3, p.radar.y + 3);
    assert_eq!(act_on(&b, 120, 30, false, mouse(MouseEventKind::ScrollUp, x, y)), Action::Move(Dir::Up));
    assert_eq!(act_on(&b, 120, 30, false, mouse(MouseEventKind::ScrollDown, x, y)), Action::Move(Dir::Down));
}

#[test]
fn quota_and_hud_ignore_clicks_and_the_wheel_and_the_detail_ignores_the_wheel_with_no_window_open() {
    let b = board(0);
    for (w, h) in [(120, 30), (80, 30)] {
        let p = panels(w, h);
        for rect in [p.quota, p.hud] {
            let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
            for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::ScrollUp, MouseEventKind::ScrollDown] {
                assert_eq!(act_on(&b, w, h, false, mouse(kind, x, y)), Action::None, "{w}x{h} {rect:?} {kind:?}");
            }
        }
        // The overview has nothing to scroll, and the border of the panel is not a window.
        let (x, y) = (p.detail.x + p.detail.width / 2, p.detail.y + p.detail.height / 2);
        for kind in [MouseEventKind::ScrollUp, MouseEventKind::ScrollDown] {
            assert_eq!(act_on(&b, w, h, false, mouse(kind, x, y)), Action::None, "{w}x{h} {kind:?}");
        }
        assert_eq!(act_on(&b, w, h, false, click(p.detail.x, p.detail.y)), Action::None, "{w}x{h} the corner of the panel");
    }
}

// ---------- the windows of the detail panel (detail windows, S2–S4) ----------

use crate::tui::detail::tests::{board_of, fleet};
use crate::tui::keys::{Pane, Win};

fn opened(wins: &[Win], w: u16, h: u16) -> Board {
    let mut board = board_of(fleet());
    for win in wins {
        board.window(*win, crate::tui::detail_size(area(w, h), false));
    }
    board
}

#[test]
fn a_click_on_a_window_of_the_overview_opens_it_and_a_click_on_the_header_opens_the_session_sheet() {
    let b = board_of(fleet());
    // 80×28: the stacked detail has the five rows of its compact layout (a header row and the four windows).
    for (w, h) in [(120, 40), (80, 28)] {
        let rows = frame(&b, w, h, false);
        for (needle, pane) in [("Subagentes", Pane::Subagents), ("Actividad", Pane::Activity), ("Archivos", Pane::Files), ("Mensaje", Pane::Message)] {
            let (x, y) = find(&rows, needle);
            assert_eq!(act_on(&b, w, h, false, click(x, y)), Action::Window(Win::Open(pane)), "{w}x{h} the title of {needle}");
        }
        // Anywhere inside a window, its summary included; the grid and the one-row layout alike.
        // The grid lists the sub-agents by role under their count; the one-row layout says the counts alone.
        let sub = if w == 120 { "Explore" } else { "1 corriendo" };
        for (needle, pane) in [(sub, Pane::Subagents), ("2 modificados", Pane::Files), ("corre cargo", Pane::Message)] {
            let (x, y) = find_last(&rows, needle);
            assert_eq!(act_on(&b, w, h, false, click(x + 2, y)), Action::Window(Win::Open(pane)), "{w}x{h} {needle}");
        }
        let (x, y) = find(&rows, "✻ claude · claude-opus-5-5");
        assert_eq!(act_on(&b, w, h, false, click(x + 30, y)), Action::Window(Win::Open(Pane::Session)), "{w}x{h} the header");
    }
    // The other header rows open it too, and so does the mascot at their left; the blank cells between the two columns
    // of windows and the blank row under the header open nothing.
    let rows = frame(&b, 120, 40, false);
    // (Beside the mascot the 48 cells of the panel leave the state row 34: it says «<1 min», without «hace».)
    for needle in ["ejecutando herramienta · <1 min", "one · 2 subagentes", "ficha de la sesión"] {
        let (x, y) = find(&rows, needle);
        assert_eq!(act_on(&b, 120, 40, false, click(x, y)), Action::Window(Win::Open(Pane::Session)), "{needle}");
    }
    let p = panels(120, 40);
    assert_eq!(act_on(&b, 120, 40, false, click(p.detail.x + 1, p.detail.y + 4)), Action::Window(Win::Open(Pane::Session)), "the last row of the mascot");
    let (x, y) = find(&rows, "    2  Actividad");
    assert_eq!(act_on(&b, 120, 40, false, click(x + 1, y + 1)), Action::None, "between the windows");
    assert_eq!(act_on(&b, 120, 40, false, click(x + 5, y - 1)), Action::None, "between the header and the windows");
    // A project header selected: the summary is not clickable.
    let mut on_header = board_of(fleet());
    on_header.act(&Action::Move(Dir::Up), NOW);
    let p = panels(120, 40);
    assert_eq!(act_on(&on_header, 120, 40, false, click(p.detail.x + 3, p.detail.y + 1)), Action::None);
}

#[test]
fn with_a_window_open_a_click_on_the_hint_goes_back_and_the_wheel_scrolls_it() {
    let b = opened(&[Win::Open(Pane::Message)], 120, 40);
    let rows = frame(&b, 120, 40, false);
    let (x, y) = find(&rows, " Esc  volver ");
    for dx in [1, 6, 11] {
        assert_eq!(act_on(&b, 120, 40, false, click(x + dx, y)), Action::Window(Win::Back), "the hint, cell {dx}");
    }
    assert_eq!(act_on(&b, 120, 40, false, click(x - 2, y)), Action::None, "the border beside the hint");
    let (tx, ty) = find(&rows, "Detalle › Mensaje");
    assert_eq!(act_on(&b, 120, 40, false, click(tx, ty)), Action::None, "the title is not a button");
    // The wheel anywhere over the panel scrolls the open window; a click inside the text does nothing.
    let p = panels(120, 40);
    let (cx, cy) = (p.detail.x + p.detail.width / 2, p.detail.y + p.detail.height / 2);
    assert_eq!(act_on(&b, 120, 40, false, mouse(MouseEventKind::ScrollUp, cx, cy)), Action::Window(Win::Wheel(Dir::Up)));
    assert_eq!(act_on(&b, 120, 40, false, mouse(MouseEventKind::ScrollDown, cx, cy)), Action::Window(Win::Wheel(Dir::Down)));
    assert_eq!(act_on(&b, 120, 40, false, click(cx, cy)), Action::None);
    // The radar keeps its clicks and its wheel while a window is open.
    let (x, y) = find(&rows, "one");
    assert_eq!(act_on(&b, 120, 40, false, click(x, y)), Action::Pick { line: line_of(&b, "one"), fold: true });
    assert_eq!(act_on(&b, 120, 40, false, mouse(MouseEventKind::ScrollDown, x, y)), Action::Move(Dir::Down));
}

#[test]
fn a_click_on_any_row_of_a_subagent_opens_its_sheet() {
    let b = opened(&[Win::Open(Pane::Subagents)], 120, 40);
    let rows = frame(&b, 120, 40, false);
    // Its own row, its task and what it does now: all three are the first sub-agent.
    for needle in ["● Explore", "tarea: mapear", "ahora: ejecutando Grep"] {
        let (x, y) = find(&rows, needle);
        assert_eq!(act_on(&b, 120, 40, false, click(x, y)), Action::Window(Win::Sub(0)), "{needle}");
    }
    for needle in ["✓ review-risk", "tarea no capturada"] {
        let (x, y) = find(&rows, needle);
        assert_eq!(act_on(&b, 120, 40, false, click(x, y)), Action::Window(Win::Sub(1)), "{needle}");
    }
    // The counts above the list, the blank rows and the legend under it are not sub-agents.
    for needle in ["● 1 corriendo", "clic en una fila"] {
        let (x, y) = find(&rows, needle);
        assert_eq!(act_on(&b, 120, 40, false, click(x, y)), Action::None, "{needle}");
    }
    let (x, y) = find(&rows, "tarea no capturada");
    assert_eq!(act_on(&b, 120, 40, false, click(x, y + 2)), Action::None, "under the last sub-agent");
    // Inside a sheet a click on its rows opens nothing; the hint still goes back.
    let sheet = opened(&[Win::Open(Pane::Subagents), Win::Enter], 120, 40);
    let rows = frame(&sheet, 120, 40, false);
    let (x, y) = find(&rows, "tarea");
    assert_eq!(act_on(&sheet, 120, 40, false, click(x, y)), Action::None);
    let (x, y) = find(&rows, " Esc  volver ");
    assert_eq!(act_on(&sheet, 120, 40, false, click(x + 2, y)), Action::Window(Win::Back));
}

#[test]
fn only_a_left_press_and_the_vertical_wheel_count() {
    let b = board(0);
    let p = panels(120, 30);
    let (x, y) = (p.aether.x + 3, p.aether.y + 3);
    for kind in [
        MouseEventKind::Moved,
        MouseEventKind::Drag(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
        MouseEventKind::Down(MouseButton::Right),
        MouseEventKind::Down(MouseButton::Middle),
        MouseEventKind::ScrollLeft,
        MouseEventKind::ScrollRight,
    ] {
        assert_eq!(act_on(&b, 120, 30, false, mouse(kind, x, y)), Action::None, "{kind:?}");
    }
}

#[test]
fn a_terminal_too_small_for_panels_ignores_the_mouse() {
    assert_eq!(act_on(&board(0), 10, 4, false, click(2, 2)), Action::None);
}

/// `act` with the help window open over `board` (terminal-manager S10), as the loop builds the view.
fn act_under_the_help(board: &Board, w: u16, h: u16, ev: MouseEvent) -> Action {
    let picker = Picker::default();
    act(&View { area: area(w, h), content: board.content(), modal: true, help: true, chat: false, picker: &picker, preview: None, input_rows: 1, typing: false }, ev)
}

#[test]
fn with_the_help_open_a_click_outside_it_closes_it_a_click_on_it_does_nothing_and_nothing_under_it_is_reached() {
    let b = board(0);
    let p = panels(120, 30);
    let window = crate::tui::help::area(crate::tui::modal_body(&p));
    let outside = [
        ("the input row", (p.input.x + 2, p.input.y)),
        ("the telemetry bar", (p.hud.x + 2, p.hud.y)),
        ("the left of the window", (window.x - 1, window.y + 3)),
        ("the right of the window", (window.x + window.width, window.y + 3)),
        ("the row above the window", (window.x + 5, window.y - 1)),
    ];
    for (what, (x, y)) in outside {
        assert!(!window.contains(Position::new(x, y)), "{what}");
        assert_eq!(act_under_the_help(&b, 120, 30, click(x, y)), Action::CloseHelp, "{what}");
    }
    let inside = [("a row of the window", (window.x + 4, window.y + 2)), ("its border", (window.x, window.y)), ("its middle", (window.x + window.width / 2, window.y + window.height / 2))];
    for (what, (x, y)) in inside {
        assert_eq!(act_under_the_help(&b, 120, 30, click(x, y)), Action::None, "{what}");
    }
    // Without the help the clicks under it keep their meaning: the rule is the help's alone.
    let rows = frame(&b, 120, 30, false);
    let (row_x, row_y) = find(&rows, "✻ claude");
    assert!(matches!(act_on(&b, 120, 30, false, click(row_x, row_y)), Action::Pick { fold: false, .. }));
    assert_eq!(act_under_the_help(&b, 120, 30, click(row_x, row_y)), if window.contains(Position::new(row_x, row_y)) { Action::None } else { Action::CloseHelp });
    assert_eq!(act_on(&b, 120, 30, false, click(p.aether.x + 3, p.aether.y + 3)), Action::FocusInput);
}

#[test]
fn with_the_help_open_the_wheel_scrolls_it_and_every_other_button_does_nothing() {
    let b = board(0);
    let p = panels(120, 30);
    for (x, y) in [(p.radar.x + 3, p.radar.y + 3), (p.aether.x + 3, p.aether.y + 3), (p.detail.x + 3, p.detail.y + 3), (p.hud.x + 1, p.hud.y)] {
        assert_eq!(act_under_the_help(&b, 120, 30, mouse(MouseEventKind::ScrollUp, x, y)), Action::HelpWheel(Dir::Up), "({x},{y})");
        assert_eq!(act_under_the_help(&b, 120, 30, mouse(MouseEventKind::ScrollDown, x, y)), Action::HelpWheel(Dir::Down), "({x},{y})");
        for kind in [MouseEventKind::Moved, MouseEventKind::Drag(MouseButton::Left), MouseEventKind::Up(MouseButton::Left), MouseEventKind::Down(MouseButton::Right), MouseEventKind::Down(MouseButton::Middle)] {
            assert_eq!(act_under_the_help(&b, 120, 30, mouse(kind, x, y)), Action::None, "{kind:?} at ({x},{y})");
        }
    }
    // A terminal too small for panels draws no help window and ignores the mouse, as it always did.
    assert_eq!(act_under_the_help(&b, 10, 4, click(2, 2)), Action::None);
}

fn modal_rect(w: u16, h: u16) -> Rect {
    provider::modal_area(crate::tui::modal_body(&panels(w, h)), &Picker::default())
}

#[test]
fn with_the_modal_open_a_click_on_a_provider_row_selects_it() {
    let b = board(0);
    let rows = frame(&b, 120, 30, true);
    let m = modal_rect(120, 30);
    for (i, engine) in ["auto", "claude", "openai"].iter().enumerate() {
        // Inside the modal: the radar under it names the same engines.
        let inside = |y: &u16| rows[usize::from(*y)].chars().skip(m.x.into()).take(m.width.into()).collect::<String>().contains(&format!(" {engine} "));
        let y = (m.y + 1..m.bottom()).find(inside).unwrap_or_else(|| panic!("no {engine}\n{}", rows.join("\n")));
        assert_eq!(act_on(&b, 120, 30, true, click(m.x + 6, y)), Action::ModalPick(i), "{engine}");
    }
}

#[test]
fn with_the_modal_open_a_click_outside_closes_it_and_a_click_on_its_frame_does_nothing() {
    let b = board(0);
    let m = modal_rect(120, 30);
    let p = panels(120, 30);
    assert_eq!(act_on(&b, 120, 30, true, click(m.x + m.width, m.y + 2)), Action::ModalClose, "right of the modal");
    let (far_x, far_y) = (p.aether.x + p.aether.width - 2, p.aether.y + p.aether.height - 2);
    assert_eq!(act_on(&b, 120, 30, true, click(far_x, far_y)), Action::ModalClose, "the panel beside the modal is not reached");
    assert_eq!(act_on(&b, 120, 30, true, click(p.radar.x + 1, p.radar.y + 2)), Action::ModalClose, "nor the radar");
    assert_eq!(act_on(&b, 120, 30, true, click(p.input.x, p.input.y)), Action::ModalClose, "the input row too");
    assert_eq!(act_on(&b, 120, 30, true, click(m.x, m.y + 1)), Action::None, "its own border");
    assert_eq!(act_on(&b, 120, 30, true, click(m.x + 2, m.y + m.height - 2)), Action::None, "its selection footer");
}

#[test]
fn with_the_modal_open_the_wheel_moves_the_provider_selection_anywhere() {
    let b = board(0);
    let p = panels(120, 30);
    for (x, y) in [(p.radar.x + 3, p.radar.y + 3), (p.aether.x + 3, p.aether.y + 3)] {
        assert_eq!(act_on(&b, 120, 30, true, mouse(MouseEventKind::ScrollUp, x, y)), Action::ModalMove(Dir::Up));
        assert_eq!(act_on(&b, 120, 30, true, mouse(MouseEventKind::ScrollDown, x, y)), Action::ModalMove(Dir::Down));
    }
}

// ---------- the chat layout (T20c, S27) ----------

#[test]
fn clicks_follow_the_chat_layout_while_it_is_on_screen() {
    // 120×40. AETHER is the right column of the whole body in both layouts: a click there focuses the input and the
    // wheel scrolls the chat, chatting or not. What changes is the bottom row: everyday it is the input bar across the
    // whole screen; chatting the bar is the foot of AETHER's column and the detail runs to the bottom row beside it.
    let board = board(0);
    let picker = Picker::default();
    let view = |chat: bool| View { area: area(120, 40), content: board.content(), modal: false, help: false, chat, picker: &picker, preview: None, input_rows: 1, typing: false };
    let screen = |chat: bool| match crate::tui::layout::layout_for(area(120, 40), chat) {
        Screen::Panels(p) => p,
        Screen::TooSmall(_) => panic!("too small"),
    };
    let (everyday, chatting) = (screen(false), screen(true));
    assert_eq!(everyday.aether, chatting.aether, "opening the chat moves no panel");
    let (cx, cy) = (chatting.aether.x + chatting.aether.width / 2, chatting.aether.y + 4);
    for chat in [false, true] {
        assert_eq!(act(&view(chat), click(cx, cy)), Action::FocusInput, "chat {chat}");
        assert_eq!(act(&view(chat), mouse(MouseEventKind::ScrollUp, cx, cy)), Action::ChatWheel(3), "chat {chat}");
        // The radar is the top of the left column: the wheel over it moves the selection.
        assert_eq!(act(&view(chat), mouse(MouseEventKind::ScrollDown, 10, chatting.radar.y + 2)), Action::Move(Dir::Down), "chat {chat}");
    }
    let bottom = everyday.input.y;
    assert_eq!((everyday.input.x, everyday.input.width, chatting.input), (0, 120, Rect::new(chatting.aether.x, bottom, chatting.aether.width, 1)));
    assert_eq!(act(&view(false), click(10, bottom)), Action::FocusInput, "everyday the bottom row is the input bar");
    assert!(chatting.detail.contains(Position::new(10, bottom)), "{chatting:?}");
    assert_eq!(act(&view(true), click(10, bottom)), Action::None, "chatting the same cell is the detail's bottom border");
    assert_eq!(act(&view(true), click(chatting.input.x + 2, bottom)), Action::FocusInput, "and the chat's input bar is beside it");
}

// ---- T21b: the command preview takes the clicks it covers ----

fn typed(line: &str) -> State {
    let mut state = State::default();
    (state.focus, state.input, state.cursor) = (crate::tui::keys::Focus::Input, line.to_owned(), line.len());
    state
}

fn preview_frame(state: &State, w: u16, h: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render_board_chat(f, state, None, None, &Picker::default(), None)).unwrap();
    let buf = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect()
}

/// What the loop would give `act` for `state`: the preview it draws and the layout it hit-tests.
fn act_over(state: &State, w: u16, h: u16, ev: MouseEvent) -> Action {
    let (picker, preview) = (Picker::default(), state.preview());
    act(&View { area: area(w, h), content: None, modal: state.modal.is_some(), help: false, chat: crate::tui::chatting(state), picker: &picker, preview: preview.as_ref(), input_rows: 1, typing: state.focus == crate::tui::keys::Focus::Input }, ev)
}

#[test]
fn a_click_on_a_suggestion_picks_it_and_a_click_on_its_frame_does_nothing() {
    for (w, h) in [(120, 30), (80, 24)] {
        let state = typed("/");
        let rows = preview_frame(&state, w, h);
        for (i, command) in ["/provider", "/key", "/login", "/model"].iter().enumerate() {
            // The padded command column identifies a suggestion, not a mention in the title or footer.
            let (x, y) = find(&rows, &format!("{command}  "));
            assert_eq!(act_over(&state, w, h, click(x, y)), Action::PreviewPick(i), "{w}x{h} {command}");
        }
        let (x, y) = find(&rows, "Comandos");
        assert_eq!(act_over(&state, w, h, click(x, y)), Action::None, "{w}x{h}: its border does not fall through to the panel below");
    }
}

#[test]
fn the_popup_covers_the_chat_for_clicks_and_the_wheel_over_it_still_scrolls_the_chat() {
    let state = typed("/");
    let rows = preview_frame(&state, 80, 24);
    let (x, y) = find(&rows, "/key  ");
    // Without the popup the same cell is inside AETHER: a click focuses the input and the wheel scrolls the chat.
    let bare = |ev| act(&View { area: area(80, 24), content: None, modal: false, help: false, chat: true, picker: &Picker::default(), preview: None, input_rows: 1, typing: false }, ev);
    assert_eq!(bare(mouse(MouseEventKind::ScrollUp, x, y)), Action::ChatWheel(3), "the cell is over the chat");
    // The popup is only there while the user types, and then the wheel is the chat's over it too (rule 8).
    assert_eq!(act_over(&state, 80, 24, mouse(MouseEventKind::ScrollUp, x, y)), Action::ChatWheel(3));
    assert_eq!(act_over(&state, 80, 24, mouse(MouseEventKind::ScrollDown, x, y)), Action::ChatWheel(-3));
}

#[test]
fn outside_the_popup_the_clicks_keep_their_meaning_and_a_usage_hint_is_not_clickable() {
    let state = typed("/");
    assert_eq!(act_over(&state, 80, 24, click(2, 23)), Action::FocusInput, "the input row is below the popup");
    let hint = typed("/provider ");
    let rows = preview_frame(&hint, 80, 24);
    let (x, y) = find(&rows, "/provider <motor>");
    assert_eq!(act_over(&hint, 80, 24, click(x, y)), Action::None);
    assert!(hint.preview().is_some());
}

#[test]
fn without_a_popup_nothing_changes() {
    let plain = typed("hola");
    assert!(plain.preview().is_none());
    assert_eq!(act_over(&plain, 80, 24, click(2, 20)), Action::FocusInput);
}

// ---- T9 (S17): the model step takes the clicks like the provider step, through its scroll window ----

fn models_picker(engine: &'static str, down: usize) -> Picker {
    let mut picker = Picker::new(&crate::assistant::engine::capabilities(None), None);
    assert!(picker.open_models(engine, None));
    for _ in 0..down {
        picker.step(Dir::Down);
    }
    picker
}

/// The frame the loop would draw with the model step open, one string per row (this also lets the picker place its window).
fn models_frame(picker: &Picker, w: u16, h: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut state = State::default();
    state.modal = Some(Modal::Provider);
    terminal.draw(|f| render_board_chat(f, &state, None, None, picker, None)).unwrap();
    let buf = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect()
}

fn act_models(picker: &Picker, w: u16, h: u16, ev: MouseEvent) -> Action {
    act(&View { area: area(w, h), content: None, modal: true, help: false, chat: true, picker, preview: None, input_rows: 1, typing: false }, ev)
}

#[test]
fn in_the_model_step_a_click_on_a_row_picks_that_model_and_the_frame_and_the_outside_keep_their_meaning() {
    let picker = models_picker("claude", 0);
    let rows = models_frame(&picker, 120, 30);
    for (i, id) in ["claude-sonnet-5-5", "claude-opus-5-6", "claude-opus-5-5", "claude-fable-5-2", "claude-haiku-5-5"].iter().enumerate() {
        let (x, y) = find(&rows, id);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalPick(i), "{id}");
    }
    let (x, y) = find(&rows, "claude-sonnet-5-5");
    assert_eq!(act_models(&picker, 120, 30, mouse(MouseEventKind::ScrollDown, x, y)), Action::ModalMove(Dir::Down));
    let (bx, by) = find(&rows, "╭ Modelo · claude");
    assert_eq!(act_models(&picker, 120, 30, click(bx, by)), Action::None, "the frame");
    assert_eq!(act_models(&picker, 120, 30, click(0, 29)), Action::ModalClose, "outside closes the whole picker");
}

fn launch_picker() -> Picker {
    Picker::for_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "gentle-shell".into(), models: vec!["a/first".into(), "b/second".into()],
        preferred: Some("b/second".into()), catalog_available: true, ..Default::default()
    })
}

#[test]
fn with_the_launch_picker_open_a_click_outside_keeps_it_open_and_a_row_still_picks() {
    let picker = launch_picker();
    let rows = models_frame(&picker, 120, 30);
    let p = panels(120, 30);
    assert_eq!(act_models(&picker, 120, 30, click(0, 29)), Action::None, "outside the picker");
    assert_eq!(act_models(&picker, 120, 30, click(p.aether.x + p.aether.width - 2, p.aether.y + p.aether.height - 2)), Action::None, "the panel beside it");
    for (i, id) in ["a/first", "b/second"].iter().enumerate() {
        let (x, y) = find(&rows, id);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalPick(i), "{id}");
    }
    let (x, y) = find(&rows, "a/first");
    assert_eq!(act_models(&picker, 120, 30, mouse(MouseEventKind::ScrollDown, x, y)), Action::ModalMove(Dir::Down));
    let (bx, by) = find(&rows, "╭ Modelo");
    assert_eq!(act_models(&picker, 120, 30, click(bx, by)), Action::None, "the frame");
}

#[test]
fn the_provider_modal_and_the_model_step_of_a_provider_still_close_on_a_click_outside() {
    let b = board(0);
    assert_eq!(act_on(&b, 120, 30, true, click(0, 29)), Action::ModalClose, "provider list");
    assert_eq!(act_models(&models_picker("claude", 0), 120, 30, click(0, 29)), Action::ModalClose, "model step");
}

#[test]
fn in_a_scrolled_model_step_a_click_lands_on_the_model_that_was_drawn_there() {
    let catalog = crate::assistant::models::models_for("agy");
    let last = catalog.len() - 1;
    let mut picker = models_picker("agy", last);
    let (w, h) = (120, 16);
    let rows = models_frame(&picker, w, h);
    assert!(!rows.join("\n").contains(catalog[0].name), "the first model scrolled out\n{}", rows.join("\n"));
    for i in [last, last - 1] {
        let (x, y) = find(&rows, catalog[i].name);
        assert_eq!(act_models(&picker, w, h, click(x, y)), Action::ModalPick(i), "{}", catalog[i].name);
    }
    assert!(picker.pick(last - 1));
    assert_eq!(picker.cursor_model().unwrap().1, catalog[last - 1].name);
}

// ---------- terminal-manager S2: the input bar grows with a multiline draft ----------

#[test]
fn a_click_on_a_grown_input_bar_focuses_the_input_where_the_one_row_bar_left_a_panel() {
    // The bar is hit-tested with the rows the last frame drew it with (`View::input_rows`).
    let picker = Picker::default();
    let view = |input_rows| View { area: area(120, 40), content: None, modal: false, help: false, chat: false, picker: &picker, preview: None, input_rows, typing: false };
    assert_eq!(act(&view(1), click(5, 37)), Action::None, "the detail panel of the one-row layout");
    assert_eq!(act(&view(3), click(5, 37)), Action::FocusInput, "the first row of a three-row bar");
    assert_eq!(act(&view(3), click(5, 36)), Action::None, "the row above it is the panel again");
    // Chatting, the bar is the foot of AETHER's column: a click on it (or on the panel above it) focuses the input; the detail beside it does not.
    let chatting = |input_rows| View { area: area(120, 40), content: None, modal: false, help: false, chat: true, picker: &picker, preview: None, input_rows, typing: false };
    assert_eq!(act(&chatting(3), click(60, 37)), Action::FocusInput, "the first row of the three-row bar, in AETHER's column");
    assert_eq!(act(&chatting(3), click(5, 37)), Action::None, "the detail beside the bar, whatever its height");
}

// ---------- chat-decision-selector S2b: a click on a button of the chat's selector ----------

#[test]
fn a_click_on_a_button_of_the_selector_chooses_it_and_the_rest_of_the_chat_still_focuses_the_input() {
    let picker = Picker::default();
    let inner = theme::block("AETHER").inner(panels(120, 40).aether);
    let (x, y) = (inner.x + 3, inner.y + 10);
    // Two buttons as a frame drew them, three cells apart: one sends its words, the other only focuses the input.
    let buttons = [(Rect::new(x, y, 10, 1), Choice::Send("sí".into())), (Rect::new(x + 13, y, 22, 1), Choice::Focus)];
    // What the loop asks: `act_choosing` over the screen the frame was drawn with.
    let choose = |modal: bool, help: bool, ev: MouseEvent| {
        let view = View { area: area(120, 40), content: None, modal, help, chat: false, picker: &picker, preview: None, input_rows: 1, typing: false };
        act_choosing(&view, layout(view.area), ev, &buttons)
    };
    assert_eq!(choose(false, false, click(x, y)), Action::Submit("sí".into()), "the first cell of the button");
    assert_eq!(choose(false, false, click(x + 9, y)), Action::Submit("sí".into()), "its last cell");
    assert_eq!(choose(false, false, click(x + 13, y)), Action::FocusInput, "a button that only focuses the input sends nothing");
    // Off the buttons the chat is what it was: the gap between two of them, the row above, the row below.
    for (column, row) in [(x + 10, y), (x + 12, y), (x, y - 1), (x, y + 1), (x - 1, y)] {
        assert_eq!(choose(false, false, click(column, row)), Action::FocusInput, "({column}, {row})");
    }
    // Only a left press chooses: the wheel over a button scrolls the chat, and no other event does anything.
    assert_eq!(choose(false, false, mouse(MouseEventKind::ScrollUp, x, y)), Action::ChatWheel(WHEEL_LINES));
    for kind in [MouseEventKind::Up(MouseButton::Left), MouseEventKind::Drag(MouseButton::Left), MouseEventKind::Down(MouseButton::Right), MouseEventKind::Moved] {
        assert_eq!(choose(false, false, mouse(kind, x, y)), Action::None, "{kind:?}");
    }
    // A modal or the help window takes every click: no button under them is reached.
    for (modal, help) in [(true, false), (true, true)] {
        assert!(!matches!(choose(modal, help, click(x, y)), Action::Submit(_) | Action::FocusInput), "modal {modal}, help {help}");
    }
    // No selector open: every click is what `act_with` says.
    let view = View { area: area(120, 40), content: None, modal: false, help: false, chat: false, picker: &picker, preview: None, input_rows: 1, typing: false };
    assert_eq!(act_choosing(&view, layout(view.area), click(x, y), &[]), Action::FocusInput);
}

/// 2026-12-19: after «Otra respuesta» the first letter of the user's sentence answered the card. The loop asks this
/// to tell the keys the user is writing (`keys::State::writes_own_answer`).
#[test]
fn only_a_left_press_on_otra_respuesta_says_the_user_will_write_their_own_answer() {
    let (x, y) = (20, 10);
    let buttons = [(Rect::new(x, y, 10, 1), Choice::Send("sí".into())), (Rect::new(x + 13, y, 22, 1), Choice::Focus),
        (Rect::new(x + 40, y, 12, 1), Choice::Fill("Explícalo".into()))];
    assert!(on_own_answer(click(x + 13, y), &buttons), "its first cell");
    assert!(on_own_answer(click(x + 34, y), &buttons), "its last cell");
    for (column, row) in [(x, y), (x + 12, y), (x + 35, y), (x + 40, y), (x + 13, y + 1)] {
        assert!(!on_own_answer(click(column, row), &buttons), "({column}, {row}): another button or the chat itself");
    }
    for kind in [MouseEventKind::Up(MouseButton::Left), MouseEventKind::Down(MouseButton::Right), MouseEventKind::ScrollUp, MouseEventKind::Moved] {
        assert!(!on_own_answer(mouse(kind, x + 13, y), &buttons), "{kind:?}");
    }
    assert!(!on_own_answer(click(x + 13, y), &[]), "no selector open");
}

#[test]
fn a_click_on_a_suggested_reply_fills_the_input_and_never_submits() {
    // chat-suggested-replies (keys rule 26): the click copies the text into the input; nothing is sent.
    let picker = Picker::default();
    let inner = theme::block("AETHER").inner(panels(120, 40).aether);
    let (x, y) = (inner.x + 3, inner.y + 10);
    let buttons = [(Rect::new(x, y, 30, 1), Choice::Fill("Agrega pruebas para ese caso".into()))];
    let view = View { area: area(120, 40), content: None, modal: false, help: false, chat: false, picker: &picker, preview: None, input_rows: 1, typing: false };
    assert_eq!(act_choosing(&view, layout(view.area), click(x + 5, y), &buttons), Action::Fill("Agrega pruebas para ese caso".into()));
    assert_eq!(act_choosing(&view, layout(view.area), click(x, y + 1), &buttons), Action::FocusInput, "off the row it is the chat as before");
}

#[test]
fn a_click_on_swarm_toggles_the_mode_without_picking_a_model_or_launching() {
    let picker = Picker::for_local_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "agy".into(), models: vec!["gemini-4-neon-high".into()],
        catalog_available: true, swarm_available: true, ..Default::default()
    });
    let rows = models_frame(&picker, 120, 30);
    let (x, y) = find(&rows, "/swarm");
    assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalMode);
    let (x, y) = find(&rows, "gemini-4-neon-high");
    assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalPick(0));
}

#[test]
fn in_a_gentle_shell_launch_choice_a_click_lands_on_the_row_drawn_under_its_head_lines() {
    use crate::terminal::gentle_profiles::ProfileInfo;
    let profile = |name: &str| ProfileInfo { name: name.into(), orchestrator_model: None, orchestrator_thinking: None, worker_model: None, active: false };
    let mut picker = Picker::for_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "gentle-shell".into(), models: vec!["a/first".into(), "b/second".into()], catalog_available: true,
        note: Some("el perfil «nope» no existe en Gentle Shell".into()),
        gentle: Some(crate::aether::GentleLaunchChoice {
            profiles: vec![profile("alfa-uno"), profile("beta-dos")], efforts: vec![vec!["low".into()], vec!["high".into()]],
            recommended: crate::assistant::actions::launch::Recommended { profile: Some("beta-dos".into()), reason: "perfil beta-dos: trabajo normal".into(), ..Default::default() },
            ..Default::default()
        }),
        ..Default::default()
    });
    // The first step is the profile: every profile is listed, no provider chosen first.
    let rows = models_frame(&picker, 120, 30);
    for (i, row) in ["alfa-uno", "beta-dos", "sin perfil"].iter().enumerate() {
        let (x, y) = find(&rows, row);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalPick(i), "{row}");
    }
    // The providers above the rows are buttons of a filter, never rows: none of these profiles' models says a
    // provider, so they are one group after «todos». A click on a button turns it on and chooses nothing.
    for (i, button) in [" todos ", "★ sin proveedor identificado"].iter().enumerate() {
        let (x, y) = find(&rows, button);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalChip(i), "{button}");
    }
    // The note, the steps and the word before the buttons are neither; outside the picker a click neither chooses nor cancels.
    for head in ["el perfil «nope»", "● Perfil › ○ Modelo", "Proveedor   todos "] {
        let (x, y) = find(&rows, head);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::None, "{head}");
    }
    assert_eq!(act_models(&picker, 120, 30, click(0, 29)), Action::None);
    // With the filter on the rows it leaves still map to themselves.
    assert!(picker.toggle_group(1));
    let rows = models_frame(&picker, 120, 30);
    for (i, row) in ["alfa-uno", "beta-dos", "sin perfil"].iter().enumerate() {
        let (x, y) = find(&rows, row);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalPick(i), "{row}");
    }
    let (x, y) = find(&rows, "★ sin proveedor identificado");
    assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalChip(1), "the button that is on: a click turns it off");
    // The next step maps its own rows.
    assert_eq!(picker.launch_enter(), None);
    let rows = models_frame(&picker, 120, 30);
    for (i, row) in ["a/first", "b/second"].iter().enumerate() {
        let (x, y) = find(&rows, row);
        assert_eq!(act_models(&picker, 120, 30, click(x, y)), Action::ModalPick(i), "{row}");
    }
}

/// chat-libre-segundo-plano S3: «el radar ocupa demasiado espacio, cuando no es necesario, hay que tener lo necesario para
/// que se vea bien». The loop measures the radar's list right before the frame (`sync_fit`): the radar is as tall as that
/// list, a click on its last session lands on it, the detail takes what the radar does not, and a long list stops at
/// 3/10 of the body and scrolls.
#[test]
fn the_radar_is_as_tall_as_its_list_a_click_lands_on_it_and_a_long_list_stops_at_its_cap() {
    let area = area(120, 40);
    let short = board(0);
    let mut state = State::default();
    crate::tui::sync_fit(&mut state, area, short.content(), None);
    let content = short.content().unwrap();
    let list = crate::tui::roster::roster(&content.tree, content.selected, 48).height;
    assert!(list >= 2 && list < 9, "two projects of one session each: {list}");
    assert_eq!(usize::from(state.fit.radar), list);
    let Screen::Panels(p) = crate::tui::screen_for(area, &state) else { panic!() };
    assert_eq!(usize::from(p.radar.height), list + 2, "the list and its borders");
    // What the frame drew is what the click is tested against: the row of `beta` (the session under the name of project
    // `two`; a row names its agent, not its id) is inside the radar and selects it.
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| render_board_chat(f, &state, None, short.content(), &Picker::default(), None)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let text = |y: u16| (p.radar.x..p.radar.x + p.radar.width).map(|x| buf[(x, y)].symbol()).collect::<String>();
    let two = (p.radar.y..p.radar.y + p.radar.height).find(|&y| text(y).contains(" two ")).expect("project two is drawn in the radar");
    let row = two + 1;
    assert!(row < p.radar.y + p.radar.height - 1 && text(row).contains("✻ claude"), "beta's row is drawn inside the radar: {:?}", text(row));
    let view = View { area, content: short.content(), modal: false, help: false, chat: false, picker: &Picker::default(), preview: None, input_rows: 1, typing: false };
    let screen = crate::tui::screen_for(area, &state);
    let beta = short.ids.iter().position(|x| x == "beta").unwrap();
    assert_eq!(act_with(&view, screen, click(p.radar.x + 6, row)), Action::Pick { line: beta, fold: false }, "a click on beta's row picks it");
    // A long list: the radar stops at 3/10 of the body (11 of 38 rows) and the detail keeps the rest.
    let long = board(30);
    crate::tui::sync_fit(&mut state, area, long.content(), None);
    let Screen::Panels(q) = crate::tui::screen_for(area, &state) else { panic!() };
    assert_eq!(q.radar.height, 11);
    assert_eq!(q.detail.height, 38 - 11 - q.quota.height);
    assert!(q.detail.height < p.detail.height && q.aether == p.aether, "the chat does not move");
}

/// «Riel · Órbita» on for this test thread, back to classic when dropped.
struct Rail;
impl Rail {
    fn on() -> Self {
        crate::tui::interface::set(crate::tui::interface::Interface::Rail);
        Rail
    }
}
impl Drop for Rail {
    fn drop(&mut self) {
        crate::tui::interface::set(crate::tui::interface::Interface::Classic);
    }
}

/// bandeja-riel-orbita S14: «Ratón, selección y scroll siguen como hoy; las zonas nuevas usan el mismo mecanismo». A
/// click on a row of the rail picks the line it draws, through the rail's own list.
#[test]
fn a_click_on_a_row_of_the_rail_picks_the_line_it_draws() {
    let _rail = Rail::on();
    let b = board(0);
    let rows = frame(&b, 140, 44, false);
    let (x, y) = find(&rows, "two");
    assert!(x < 26, "the projects are on the rail: {}", rows.join("\n"));
    assert_eq!(act_on(&b, 140, 44, false, click(x, y)), Action::Pick { line: line_of(&b, "two"), fold: true });
    let under: String = rows[usize::from(y) + 1].chars().take(26).collect();
    let (dx, _) = find(std::slice::from_ref(&under), "claude");
    assert_eq!(act_on(&b, 140, 44, false, click(dx, y + 1)), Action::Pick { line: line_of(&b, "two") + 1, fold: false });
}

/// The floating detail takes the wheel and the click while one of its windows is open, before the chat under it; closed,
/// the same cells are the chat's.
#[test]
fn the_floating_detail_takes_the_wheel_while_a_window_is_open_and_is_not_there_when_it_is_closed() {
    let _rail = Rail::on();
    let mut b = board(0);
    b.act(&Action::Pick { line: line_of(&b, "two") + 1, fold: false }, NOW);
    let sheet = crate::tui::layout::sheet(area(140, 44));
    let (x, y) = (sheet.x + sheet.width / 2, sheet.y + sheet.height / 2);
    assert!(matches!(act_on(&b, 140, 44, false, mouse(MouseEventKind::ScrollDown, x, y)), Action::ChatWheel(_)), "closed: the chat's");
    assert_eq!(act_on(&b, 140, 44, false, click(x, y)), Action::FocusInput);
    b.window(Win::Open(Pane::Session), (96, 26));
    assert!(b.content().unwrap().window_open());
    assert_eq!(act_on(&b, 140, 44, false, mouse(MouseEventKind::ScrollDown, x, y)), Action::Window(Win::Wheel(Dir::Down)));
    assert!(!matches!(act_on(&b, 140, 44, false, click(x, y)), Action::FocusInput), "the sheet's, not the chat's");
    let rows = frame(&b, 140, 44, false);
    assert!(rows[usize::from(sheet.y)].contains('╭'), "the sheet is drawn where it takes the clicks: {}", rows.join("\n"));
}

/// S9: «al pasar se ve lo esencial»: standing on a session of the rail draws, under its rows, a rule, its mascot, who it
/// is and the keys that go further; typing to AETHER hides it, and the classic radar never draws it.
#[test]
fn standing_on_a_session_of_the_rail_shows_its_essentials_under_the_rows_and_typing_hides_them() {
    let _rail = Rail::on();
    let mut b = board(0);
    b.act(&Action::Pick { line: line_of(&b, "two") + 1, fold: false }, NOW);
    let rail = |rows: &[String]| rows.iter().map(|row| row.chars().take(27).collect::<String>()).collect::<Vec<_>>().join("\n");
    let rows = frame(&b, 140, 44, false);
    let (_, y) = find(&rows, "Enter terminal o detalle");
    let (_, rule) = find(&rows, "──────");
    assert!(rule < y && rows[usize::from(rule) + 1..usize::from(y)].iter().any(|row| row.contains(|c: char| ('\u{2801}'..='\u{28ff}').contains(&c))), "the mascot under the rule: {}", rail(&rows));
    let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
    let mut state = State::default();
    state.focus = crate::tui::keys::Focus::Input;
    terminal.draw(|f| render_board_chat(f, &state, None, b.content(), &Picker::default(), None)).unwrap();
    let buf = terminal.backend().buffer();
    let typing: Vec<String> = (0..44).map(|y| (0..140).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect();
    assert!(!rail(&typing).contains("o detalle"), "{}", rail(&typing));
    drop(_rail);
    assert!(!frame(&b, 140, 44, false).join("\n").contains("o detalle"), "the classic radar has its detail panel instead");
}
