use super::*;
use crate::tui::hud::hud_model;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::layout::Position;

/// A disposable work root outside Windows' AppData, where AETHER refuses project operations.
/// The calling rig owns and removes this unique directory.
pub(super) fn work_root_fixture(prefix: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("{prefix}-{}", uuid::Uuid::new_v4()))
}

fn key(code: KeyCode, mods: KeyModifiers, kind: KeyEventKind) -> KeyEvent {
    KeyEvent::new_with_kind(code, mods, kind)
}
fn press(code: KeyCode) -> Event {
    Event::Key(key(code, KeyModifiers::NONE, KeyEventKind::Press))
}
fn chars(text: &str) -> Vec<Event> {
    text.chars().map(|c| press(KeyCode::Char(c))).collect()
}
fn ctrl_c() -> Event {
    Event::Key(key(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Press))
}

fn screen(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where the input bar starts on row `y`: wide, the bar is the foot of AETHER's column, so the row begins with the border
/// of the panel on its left (the detail's foot); stacked, the bar is the whole row.
fn bar_x(buf: &ratatui::buffer::Buffer, y: u16) -> u16 {
    if buf[(0, y)].symbol() != "╰" { return 0; }
    (0..buf.area.width).find(|&x| buf[(x, y)].symbol() == "╯").map_or(0, |x| x + 1)
}

/// The input bar's text on row `y` of a `w`-column buffer, without what is left of it.
fn bar_row(buf: &ratatui::buffer::Buffer, w: u16, y: u16) -> String {
    (bar_x(buf, y)..w).map(|x| buf[(x, y)].symbol()).collect()
}

/// Where the input bar starts at 120 columns while typing: the left edge of AETHER's column (the width of the left
/// column, 42 % of the screen: chat-libre-segundo-plano S3).
const BAR_X: u16 = 50;

/// The input bar's part of a screen's last row. Wide, the bar sits under AETHER's panel (its column), so the row starts with
/// the border of the panel on its left (the detail's foot); stacked, it is the whole row.
fn input_part(row: &str) -> &str {
    if row.starts_with('╰') { row.split_once('╯').map_or(row, |(_, rest)| rest) } else { row }
}

fn drawn(w: u16, h: u16, state: &State) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, state, None)).unwrap();
    terminal
}

#[test]
fn key_hints_keep_their_caps_and_share_the_surface_across_the_full_strip() {
    let mut terminal = Terminal::new(TestBackend::new(80, 1)).unwrap();
    terminal.draw(|frame| render_key_hints(frame, frame.area(), None, shortcuts::BAR_ENTRADA)).unwrap();
    let buffer = terminal.backend().buffer();
    let row: String = (0..80).map(|x| buffer[(x, 0)].symbol()).collect();
    assert!(row.contains("Enter"), "{row}");
    assert!(buffer.content.iter().all(|cell| [theme::SURFACE, theme::PILL_BG].contains(&cell.bg)), "strip and keycaps stay on their shared surfaces");
    assert!(buffer.content.iter().any(|cell| cell.bg == theme::PILL_BG), "keycaps keep their distinct tint");
}

/// Runs the loop over `events` (then a `q` press to stop), returning the draw count and final state
/// reached through the same routing; `Err` from running out of events is a test bug.
fn run(events: Vec<Event>) -> (usize, usize) {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    let (mut reads, mut draws) = (0, 0);
    run_loop(
        &mut terminal,
        || {
            reads += 1;
            Ok(Some(queue.pop_front().expect("loop read past the scripted events without quitting")))
        },
        || None,
        || draws += 1,
    )
    .unwrap();
    (reads, draws)
}

#[test]
fn edita_pill_tracks_the_edits_permission() {
    struct Edits(bool);
    impl chat::Engine for Edits {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
        fn edits_enabled(&self) -> bool { self.0 }
    }
    for edits in [false, true] {
        let (_tx, rx) = std::sync::mpsc::channel();
        let panel = Panel::new(std::sync::Arc::new(Edits(edits)), rx);
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|f| render_hud(f, None, &Content::default(), Some(&panel), Rect::new(0, 0, 120, 1))).unwrap();
        let buffer = screen(&terminal);
        assert_eq!(buffer.contains("EDITA"), edits, "{buffer}");
        assert!(!buffer.contains("PLAN"), "{buffer}");
    }
}

#[test]
fn s8_auto_pill_shows_the_effective_profile_of_the_selected_project_and_is_absent_when_all_off() {
    use crate::persistence::autonomy::{Preset, Scope};
    use crate::persistence::{AutonomySettings, Memory};
    struct Auto(std::sync::Arc<Memory>);
    impl chat::Engine for Auto {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
        fn live_memory(&self) -> Option<std::sync::Arc<Memory>> { Some(self.0.clone()) }
        fn session_folder(&self, row: &str) -> Option<String> { (row == "s1").then(|| "C:/work/proj/sub".to_owned()) }
    }
    let bar = |panel: &Panel| {
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|f| render_hud(f, None, &Content::default(), Some(panel), Rect::new(0, 0, 120, 1))).unwrap();
        screen(&terminal)
    };
    let memory = std::sync::Arc::new(Memory::open_in_memory().unwrap());
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut panel = Panel::new(std::sync::Arc::new(Auto(memory.clone())), rx);
    assert!(!bar(&panel).contains("AUTO"), "all off: no badge");

    memory.set_autonomy(&Scope::Global, Preset::Dev.flags(), "test", 1).unwrap();
    panel.run_command_scoped("help", None);
    assert!(bar(&panel).contains("AUTO: dev"), "{}", bar(&panel));

    // The selected session's project has its own, all-off switches: its badge is gone while another selection keeps it.
    memory.set_autonomy(&Scope::Project("C:/work/proj".into()), AutonomySettings { enabled: true, ..Default::default() }, "test", 2).unwrap();
    panel.select_session(Some("s1"));
    assert!(!bar(&panel).contains("AUTO"), "{}", bar(&panel));
    memory.set_autonomy(&Scope::Project("C:/work/proj".into()), AutonomySettings { enabled: true, auto_kill: true, ..Default::default() }, "test", 3).unwrap();
    panel.run_command_scoped("help", Some("s1"));
    assert!(bar(&panel).contains("AUTO: custom"), "{}", bar(&panel));
    panel.select_session(None);
    assert!(bar(&panel).contains("AUTO: dev"), "{}", bar(&panel));

    panel.run_command_scoped("autonomy stop", None);
    assert!(!bar(&panel).contains("AUTO"), "after the emergency stop: {}", bar(&panel));
}

#[test]
fn wide_frame_shows_hud_four_titled_panels_and_sin_lectura_in_each() {
    let text = screen(&drawn(120, 30, &State::default()));
    // The telemetry bar (S26): the brand, a neutral pill and «sin lectura», never a state nobody reported.
    let hud = text.lines().next().unwrap();
    assert!(hud.starts_with(" ✦ AETHER │  Observador  ○ sin señal  sin lectura") && !hud.contains("conectado"), "{text}");
    assert!(hud.trim_end().ends_with(crate::version::VERSION), "the version sits at the right edge: {hud:?}");
    // AETHER is the right column of the whole body; the left column stacks the radar, the quota panel and the detail
    // (chat-libre-segundo-plano S3): the radar and AETHER share the row under the HUD, the other two titles have rows of their own.
    let Screen::Panels(p) = layout::layout_for(Rect::new(0, 0, 120, 30), false) else { panic!("120x30 has panels") };
    let title_row = |at: u16| text.lines().nth(usize::from(at)).unwrap();
    assert_eq!((p.radar.y, p.aether.y, p.radar.x, p.quota.x, p.detail.x), (1, 1, 0, 0, 0));
    for title in ["Radar", "✦ AETHER"] {
        assert!(title_row(p.radar.y).contains(title), "{}", title_row(p.radar.y));
    }
    assert!(p.radar.y < p.quota.y && p.quota.y < p.detail.y);
    assert!(title_row(p.quota.y).starts_with("╭ Cuotas") && !title_row(p.quota.y).contains("Detalle"), "{}", title_row(p.quota.y));
    assert!(title_row(p.detail.y).starts_with("╭ Detalle") && !title_row(p.detail.y).contains("Cuotas"), "{}", title_row(p.detail.y));
    assert_eq!(text.matches(SIN_LECTURA).count(), 6, "HUD, one per panel, Claude's own and the row the other providers share\n{text}");
    let last = text.lines().last().map(input_part).unwrap();
    assert!(last.starts_with(" NORMAL ") && last.contains(" q  salir"), "{text}");
}

/// The words of a row, single-spaced: what it says, whatever the padding of its pills and key caps.
fn words(row: &str) -> String {
    row.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn stacked_frame_below_100_columns_puts_titles_on_separate_rows() {
    let text = screen(&drawn(80, 40, &State::default()));
    let rows_with = |t: &str| text.lines().enumerate().filter(|(_, l)| l.contains(t)).map(|(i, _)| i).collect::<Vec<_>>();
    assert_eq!(rows_with("Radar"), [1]);
    assert!(!text.contains("Hilo"), "the thread panel is gone");
    // The radar as tall as its list (the default fit, 6 rows and its borders), the quota band, then the detail and AETHER
    // share what is left, AETHER the larger part (chat-libre-segundo-plano S3).
    assert_eq!(rows_with("Cuotas"), [9]);
    assert_eq!(rows_with("Detalle"), [14]);
    assert_eq!(rows_with("✦ AETHER"), [0, 25], "the brand of the telemetry bar and the panel title");
}

#[test]
fn no_data_is_never_a_bar_or_a_number() {
    let text = screen(&drawn(120, 30, &State::default()));
    for glyph in ['█', '▉', '▊', '▋', '▌', '▍', '▎', '▏', '░', '▒', '▓', '%'] {
        assert!(!text.contains(glyph), "{glyph}");
    }
    // A bar is also its track: no cell of the screen has the track's background.
    let terminal = drawn(120, 30, &State::default());
    assert!(terminal.backend().buffer().content().iter().all(|c| c.bg != theme::TRACK));
}

#[test]
fn tiny_terminal_shows_the_notice_and_never_panics() {
    let text = screen(&drawn(20, 5, &State::default()));
    assert!(text.contains("terminal"), "{text}");
    for (w, h) in [(0, 0), (1, 1), (3, 1), (10, 2), (19, 6), (20, 6), (30, 8), (99, 7), (100, 6)] {
        drawn(w, h, &State::default());
    }
}

#[test]
fn input_line_shows_prompt_cursor_only_in_input_focus() {
    let mut state = State::default();
    let mut nav = drawn(120, 30, &state);
    assert_eq!(nav.get_cursor_position().unwrap(), Position::new(0, 0), "navigation draws no cursor");
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.paste("añ");
    let mut typing = drawn(120, 30, &state);
    // S26: the mode badge, then the `❯ ` prompt; the cursor sits after the typed text.
    assert!(screen(&typing).lines().last().map(input_part).unwrap().starts_with(" INPUT  ❯ añ"));
    assert_eq!(typing.get_cursor_position().unwrap(), Position::new(12 + BAR_X, 29));
}

#[test]
fn what_is_typed_to_aether_is_in_the_chat_column_not_in_a_bar_across_the_whole_screen() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.paste("hola");
    let terminal = drawn(120, 30, &state);
    let buf = terminal.backend().buffer();
    let row: Vec<String> = (0..120).map(|x| buf[(x, 29)].symbol().to_owned()).collect();
    let left: String = row[..BAR_X as usize].concat();
    let column: String = row[BAR_X as usize..].concat();
    assert!(left.starts_with('╰') && left.ends_with('╯') && !left.contains("INPUT"), "the foot of the detail panel is on the left: {left:?}");
    assert!(column.starts_with(" INPUT  ❯ hola"), "the bar is the foot of AETHER's column: {column:?}");
    // Navigation keeps the radar's keys across the whole row: they need it.
    let nav = drawn(120, 30, &State::default());
    let nav_row: String = (0..120).map(|x| nav.backend().buffer()[(x, 29)].symbol().to_owned()).collect::<Vec<_>>().concat();
    assert!(nav_row.starts_with(" NORMAL "), "{nav_row:?}");
}

#[test]
fn the_mode_badge_says_what_the_keys_do() {
    let badge = |state: &State| words(screen(&drawn(120, 30, state)).lines().last().map(input_part).unwrap()).split(' ').next().unwrap().to_owned();
    let mut state = State::default();
    assert_eq!(badge(&state), "NORMAL");
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    assert_eq!(badge(&state), "INPUT");
    // A plain line that starts with `/` is a command (keys rule 5), and so is command mode.
    state.paste("/provider");
    assert_eq!(badge(&state), "CMD");
    let mut command = State::default();
    command.handle(KeyEvent::from(KeyCode::Char('/')));
    assert_eq!(badge(&command), "CMD");
    let mut modal = State::default();
    modal.handle(KeyEvent::from(KeyCode::Char('m')));
    assert_eq!(badge(&modal), "SELECTOR");
}

#[test]
fn an_empty_input_with_focus_says_what_to_do_and_typing_replaces_it() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    let mut empty = drawn(120, 30, &state);
    let row = screen(&empty).lines().last().map(input_part).unwrap().to_owned();
    assert!(row.starts_with(" INPUT  ❯ escribe a AETHER"), "{row:?}");
    assert_eq!(empty.get_cursor_position().unwrap(), Position::new(10 + BAR_X, 29), "the cursor is where the text will start");
    state.paste("x");
    let row = screen(&drawn(120, 30, &state)).lines().last().map(input_part).unwrap().to_owned();
    // The placeholder is gone; the keys of the input stay at the right end of the row (terminal-manager S10).
    assert!(row.starts_with(" INPUT  ❯ x ") && !row.contains("escribe a AETHER"), "{row:?}");
    assert_eq!(words(&row), "INPUT ❯ x Enter envía Esc radar F1 ayuda");
}

#[test]
fn command_mode_shows_a_colon_prefix() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char(':')));
    state.paste("provider");
    let mut t = drawn(120, 30, &state);
    assert!(screen(&t).lines().last().map(input_part).unwrap().starts_with(" CMD  :provider"));
    assert_eq!(t.get_cursor_position().unwrap(), Position::new(15, 29));
}

#[test]
fn long_input_wraps_so_the_cursor_stays_on_screen() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.paste(&"x".repeat(200));
    let mut t = drawn(40, 10, &state);
    assert_eq!(t.get_cursor_position().unwrap(), Position::new(36, 9));
    assert!(screen(&t).lines().filter(|line| line.contains("xxxxxxxx")).count() > 1,
        "the draft must occupy multiple visible rows, not scroll horizontally");
}

#[test]
fn open_modal_shows_its_keys_on_the_input_line() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('m')));
    let hint = screen(&drawn(120, 30, &state)).lines().last().map(input_part).unwrap().trim_end().to_owned();
    assert_eq!(words(&hint), "SELECTOR j k mover Enter elegir Esc cerrar");
}

#[test]
fn loop_redraws_on_resize_ignores_noise_and_quits_on_q() {
    let (reads, draws) = run(vec![
        Event::Resize(30, 4),
        press(KeyCode::Char('x')),
        Event::Key(key(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Release)),
        press(KeyCode::Char('q')),
    ]);
    assert_eq!(reads, 4);
    // Initial frame plus the resize redraw; ignored keys never redraw.
    assert_eq!(draws, 2);
}

#[test]
fn typing_q_in_the_input_does_not_quit_and_ctrl_c_clears_then_arms_then_quits() {
    // terminal-manager S7 (Ctrl+C used to quit at once): with text it clears the input, with nothing typed it arms the quit
    // and says so, and the next press quits. `scripted` panics if the loop reads on after the last press.
    let mut typing = vec![Some(press(KeyCode::Char('i'))), None];
    for c in "qqj:m".chars() {
        typing.extend([Some(press(KeyCode::Char(c))), None]);
    }
    let last_row = |script: Vec<Option<Event>>| {
        let frame = live_run(script);
        frame.lines().last().map(input_part).unwrap().to_owned()
    };
    assert!(last_row([typing.clone(), vec![Some(scripted_quit())]].concat()).contains("❯ qqj:m"));
    let once = [typing.clone(), vec![Some(ctrl_c()), None]].concat();
    let row = last_row([once.clone(), vec![Some(scripted_quit())]].concat());
    assert!(row.contains("❯ escribe a AETHER"), "the first press cleared the input: {row:?}");
    let twice = [once, vec![Some(ctrl_c()), None]].concat();
    let row = last_row([twice.clone(), vec![Some(scripted_quit())]].concat());
    assert_eq!(words(&row), "INPUT Pulsa Ctrl+C otra vez para salir", "the second armed the quit");
    let row = last_row([twice, vec![Some(ctrl_c())]].concat());
    assert_eq!(words(&row), "INPUT Pulsa Ctrl+C otra vez para salir", "the third quit, drawing nothing more");
}

#[test]
fn esc_then_q_quits_after_typing() {
    let (reads, _) = run(vec![press(KeyCode::Char('i')), press(KeyCode::Char('q')), press(KeyCode::Esc), press(KeyCode::Char('q'))]);
    assert_eq!(reads, 4);
}

#[test]
fn q_closes_the_modal_instead_of_quitting() {
    let (reads, _) = run(vec![press(KeyCode::Char('m')), press(KeyCode::Char('q')), press(KeyCode::Char('q'))]);
    assert_eq!(reads, 3);
}

#[test]
fn paste_events_are_routed_into_the_input_only() {
    let (_, draws) = run(vec![Event::Paste("hola".into()), press(KeyCode::Char('i')), Event::Paste("hola".into()), ctrl_c()]);
    assert_eq!(draws, 1 + 2, "the first paste is ignored (navigation focus)");
}

#[test]
fn loop_propagates_read_errors() {
    let mut terminal = Terminal::new(TestBackend::new(40, 5)).unwrap();
    let err = run_loop(&mut terminal, || Err(io::Error::other("read")), || None, || {}).err().unwrap();
    assert_eq!(err.to_string(), "read");
}

mod finish_tests {
    use super::super::guard::{Guard, Term};
    use super::super::{finish, Exit};
    use std::io;

    /// Terminal whose restore fails at `raw_off`.
    struct BadRestore;
    impl Term for BadRestore {
        fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
        fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn mouse_on(&mut self) -> io::Result<()> { Ok(()) }
        fn mouse_off(&mut self) -> io::Result<()> { Ok(()) }
        fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
        fn raw_off(&mut self) -> io::Result<()> { Err(io::Error::other("raw_off")) }
    }

    #[test]
    fn a_failed_restore_on_the_normal_path_is_reported_not_swallowed() {
        let guard = Guard::enter_unhooked(BadRestore).unwrap();
        assert!(matches!(finish(guard, || Ok(())), Exit::RestoreFailed(None)));
    }

    #[test]
    fn a_failed_restore_wins_over_a_body_error_while_preserving_the_root_cause() {
        let guard = Guard::enter_unhooked(BadRestore).unwrap();
        match finish(guard, || Err(io::Error::other("x"))) {
            Exit::RestoreFailed(Some(err)) => assert_eq!(err.to_string(), "x"),
            other => panic!("expected RestoreFailed(Some(\"x\")), got {other:?}"),
        }
    }

    #[test]
    fn clean_restore_reports_quit_or_the_body_error() {
        struct Ok_;
        impl Term for Ok_ {
            fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
            fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
            fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
            fn mouse_on(&mut self) -> io::Result<()> { Ok(()) }
            fn mouse_off(&mut self) -> io::Result<()> { Ok(()) }
            fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
            fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
            fn raw_off(&mut self) -> io::Result<()> { Ok(()) }
        }
        let g = Guard::enter_unhooked(Ok_).unwrap();
        assert!(matches!(finish(g, || Ok(())), Exit::Quit));
        let g = Guard::enter_unhooked(Ok_).unwrap();
        match finish(g, || Err(io::Error::other("boom"))) {
            Exit::Failed(e) => assert_eq!(e.to_string(), "boom"),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn the_hud_shows_the_observer_word_and_the_quota_panel_the_providers_without_reading() {
    let area = Rect::new(0, 0, 120, 30);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    let model = hud_model("Observador conectado", &[], None, 0);
    // As the loop draws it: the quota panel as tall as what it shows (`sync_fit`).
    let mut state = State::default();
    sync_fit(&mut state, area, None, Some(&model.quota));
    terminal.draw(|f| render(f, &state, Some(&model))).unwrap();
    let text = screen(&terminal);
    let rows: Vec<&str> = text.lines().collect();
    assert!(rows[0].starts_with(" ✦ AETHER ") && rows[0].contains("● en línea") && !rows[0].contains("Observador"), "a connected observer is not named\n{text}");
    assert!(!rows[0].contains("Claude"), "the usage strip left the HUD\n{text}");
    assert!(!rows[0].contains("sesi") && !rows[0].contains("aviso"), "no sentence without sessions\n{text}");
    assert!(rows[1].contains("Radar") && rows[1].contains("✦ AETHER"), "the HUD takes exactly one row\n{text}");
    // The quota panel: its own box under the radar, Claude with its reason (S13, S23) and the providers with nothing to
    // add on one shared row (tui-constelacion S4).
    let Screen::Panels(p) = screen_for(area, &state) else { panic!("120x30 has panels") };
    let q = p.quota;
    let panel = text.lines().skip(usize::from(q.y)).take(usize::from(q.height)).map(|l| l.chars().skip(usize::from(q.x)).take(usize::from(q.width)).collect::<String>()).collect::<Vec<_>>().join("\n");
    assert!(panel.starts_with("╭ Cuotas"), "{panel}");
    for line in ["✻ Claude", "(Esperando la línea de estado)", "Codex · Antigravity"] {
        assert!(panel.contains(line), "{line}\n{text}");
    }
    assert_eq!(panel.matches(SIN_LECTURA).count(), 2, "Claude's and the shared row\n{text}");
}

#[test]
fn the_quota_panel_draws_batteries_that_never_wrap_in_a_narrow_box() {
    use crate::model::Agent;
    use crate::usage::{PlanUsage, UsageWindow};
    let now = 10_000_000;
    let w = |label: &str, mins: u64, used: f64, resets: u64| UsageWindow { label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(now + resets) };
    let usage = [PlanUsage { agent: Agent::Claude, plan: None, windows: vec![w("5 hours", 300, 42.4, 125 * 60_000), w("Weekly", 10_080, 95.0, 5_000 * 60_000)], updated_ms: now, source: "t".into() }];
    let model = hud_model("Observador conectado", &usage, None, now);
    // 100 columns: the left column, and so the quota box, is at its 42-column floor (chat-libre-segundo-plano S3), 40
    // inside. A battery is one row, never wrapped: the words give way (the reset time shortens to `↻`) so that the bar
    // keeps its cells; the narrower ladder is quota.rs's own tests. The box is as tall as its rows, as the loop measures
    // it (`sync_fit`).
    let area = Rect::new(0, 0, 100, 30);
    let mut state = State::default();
    sync_fit(&mut state, area, None, Some(&model.quota));
    let Screen::Panels(p) = screen_for(area, &state) else { panic!("100x30 has panels") };
    let (q, top) = (p.quota.x..p.quota.x + p.quota.width, p.quota.y);
    assert_eq!((p.quota.x, p.quota.width), (0, 42));
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal.draw(|f| render(f, &state, Some(&model))).unwrap();
    let text = screen(&terminal);
    let buf = terminal.backend().buffer();
    let row = |y: u16| q.clone().map(|x| buf[(x, y)].symbol()).collect::<String>();
    assert!(row(top).starts_with("╭ Cuotas") && row(top).ends_with("╮"), "{}", row(top));
    assert_eq!(row(top + 1), "│✻ Claude                                │");
    // A clock's value (and whether the 5h reset is tomorrow) depends on the local zone.
    for (y, prefix, percent, weekly) in [(top + 2, "│ 5h  █████████▎", "58%", false), (top + 3, "│ Sem ▊", "5%", true)] {
        let line = row(y);
        let (battery, clock) = line.strip_suffix('│').unwrap().split_once("↻ ").expect("visible reset clock");
        assert!(battery.starts_with(prefix) && battery.trim_end().ends_with(percent), "{line}");
        let shape: String = clock.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        assert!(shape == "00/00 00:00" || (!weekly && shape == "00:00"), "{line}");
    }
    assert!(!text.contains("reinicia en"), "no room for the words of the reset time in 40 cells\n{text}");
    // The fill is what is left and its tip wears its hue: quiet for the healthy 5h, ruby for the 5 % of the week.
    let tip = |y: u16| q.clone().map(|x| &buf[(x, y)]).filter(|c| "█▉▊▋▌▍▎▏".contains(c.symbol())).last().unwrap();
    assert_eq!(tip(top + 2).fg, theme::CALM);
    assert_eq!(tip(top + 3).fg, theme::RUBY);
    // The bar is the same cells of track in both rows, from the same column.
    let track = |y: u16| q.clone().filter(|x| buf[(*x, y)].bg == theme::TRACK || "█▉▊▋▌▍▎▏".contains(buf[(*x, y)].symbol())).collect::<Vec<u16>>();
    assert_eq!((track(top + 2).first(), track(top + 2).len()), (track(top + 3).first(), track(top + 3).len()), "{:?} {:?}", track(top + 2), track(top + 3));
    assert!(track(top + 2).len() >= 11, "{:?}", track(top + 2));
}

#[test]
fn an_idle_tick_redraws_only_when_the_hud_text_changed() {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut script: std::collections::VecDeque<Option<Event>> = vec![None, None, None, Some(ctrl_c())].into();
    // One reading per draw or tick: the first draw, then three ticks.
    let mut hud = ["Conectando…", "Conectando…", "Observador conectado", "Observador conectado"].into_iter();
    let mut draws = 0;
    run_loop(
        &mut terminal,
        || Ok(script.pop_front().expect("read past the script")),
        || hud.next().map(|word| hud_model(word, &[], None, 0)),
        || draws += 1,
    )
    .unwrap();
    assert_eq!(draws, 1 + 1, "only the tick whose text differs from the one on screen redraws");
    let bar = screen(&terminal).lines().next().unwrap().to_owned();
    assert!(bar.starts_with(" ✦ AETHER ") && bar.contains("● en línea") && !bar.contains("Observador"), "{bar}");
}

/// Input that changes nothing on screen (a key going up, the mouse moving) used to restart the wait for the idle tick:
/// a steady stream of it kept the HUD, the radar and the chat from being read until it stopped
/// (tui-performance-five-agents S1).
#[test]
fn input_that_changes_nothing_does_not_postpone_the_idle_tick() {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let started = std::time::Instant::now();
    // A key goes up every 10 ms, without a pause, for longer than four ticks; then the user quits.
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        if wait.is_zero() {
            return Ok(None);
        }
        if started.elapsed() > TICK * 4 {
            return Ok(Some(scripted_quit()));
        }
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        Ok(Some(Event::Key(key(KeyCode::Char('x'), KeyModifiers::NONE, KeyEventKind::Release))))
    };
    // The observer connects while the keys keep coming.
    let hud = || Some(hud_model(if started.elapsed() < TICK { "Conectando…" } else { "Observador conectado" }, &[], None, 0));
    let mut draws = 0;
    run_loop_chat(&mut terminal, source, hud, |_| None, None, || {}, || draws += 1).unwrap();
    let bar = screen(&terminal).lines().next().unwrap().to_owned();
    assert!(bar.contains("● en línea"), "the tick read the HUD while the input kept coming: {bar}");
    assert_eq!(draws, 1 + 1, "one frame for the one change; the ticks that found nothing new drew nothing");
}

#[test]
fn the_unattached_radar_accepts_input_before_applying_a_large_periodic_snapshot() {
    use std::cell::Cell;
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut event = AgentEvent::new(crate::model::Agent::Claude, "scene", crate::collector::now_ms(), crate::model::Kind::Prompt);
    event.project = Some("C:/work/scene-project".into());
    let mut snapshots = [vec![], vec![event; 5000]].into_iter().enumerate();
    let draws = Cell::new(0);
    let mut reads = 0;
    let started = std::time::Instant::now();
    run_loop_chat(
        &mut terminal,
        |wait| {
            reads += 1;
            Ok(match reads {
                1 => None, // Periodic refresh, no terminal attached.
                2 => {
                    assert_eq!(draws.get(), 1, "input gets a turn before the large radar update");
                    assert!(wait <= PANE_TICK, "check the prepared result before the next HUD tick");
                    Some(press(KeyCode::Char('i')))
                }
                3 => Some(Event::Paste("draft survives".into())),
                _ if draws.get() >= 3 || started.elapsed() > Duration::from_secs(5) => Some(scripted_quit()),
                _ => { std::thread::sleep(wait.min(Duration::from_millis(5))); None }
            })
        },
        || None,
        |_| snapshots.next().map(|(n, events)| Mirror {
            key: [n as u64 + 1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events),
        }),
        None, || {}, || draws.set(draws.get() + 1),
    ).unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains("draft survives") && frame.contains("scene-project"), "{frame}");
}

#[test]
fn periodic_rows_are_prepared_off_loop_and_cannot_undo_an_explicit_visibility_refresh() {
    let now = crate::collector::now_ms();
    let mut board = Board::default();
    let mut pace = MirrorPace::new();
    let mirror = |n, events| Some(Mirror { key: [n, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) });
    board.sync(mirror(1, vec![]), now);
    let event = AgentEvent::new(crate::model::Agent::Claude, "private", now, crate::model::Kind::Prompt);
    pace.sync(&mut board, &mut |_| mirror(2, vec![event.clone(); 5000]));
    assert_eq!(board.key(), Some(&[1, 0, 0]), "the input loop must not build all rows before returning");
    pace.refresh(&mut board, &mut |last| {
        assert!(last.is_none(), "visibility changes require a fresh read");
        mirror(2, vec![])
    });
    assert_eq!(board.key(), Some(&[2, 0, 0]));
    assert!(board.events.is_empty());
    assert!(!pace.finish(&mut board, &mut |_| unreachable!()));
    assert!(board.events.is_empty() && board.rows.is_empty(), "old rows cannot reappear after hiding a session");
    pace.after = std::time::Instant::now();
    pace.sync(&mut board, &mut |_| mirror(3, vec![event.clone(); 5000]));
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !pace.ready() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(pace.ready());
    assert_eq!(pace.poll_after(), Some(Duration::ZERO), "already prepared rows must not wait another pane interval");
    assert!(pace.finish(&mut board, &mut |_| unreachable!()));
    assert_eq!(pace.poll_after(), None, "no wakeups for an idle radar");
    assert_eq!(board.key(), Some(&[3, 0, 0]));
    assert_eq!(board.events.len(), 5000);
    assert!(board.rows.iter().any(|row| row.id == "private"));
}

#[test]
fn a_fresh_echo_can_defer_one_pane_interval_but_not_move_the_next_deadline() {
    let start = std::time::Instant::now();
    let mut last = start;
    assert!(!pane_tick_due(&mut last, start + TICK, true));
    assert!(pane_tick_due(&mut last, start + TICK + PANE_TICK, true));
    assert!(pane_tick_due(&mut last, start + TICK * 2, false));
    assert!(pane_tick_due(&mut last, start + TICK * 20, true));
    assert!(!pane_tick_due(&mut last, start + TICK * 20, false));
}

#[test]
fn an_already_waiting_key_gets_one_turn_before_overdue_idle_work() {
    use std::cell::Cell;
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let hud_reads = Cell::new(0);
    let mut calls = 0;
    let mut draws = Vec::new();
    run_loop_chat(
        &mut terminal,
        |_| {
            calls += 1;
            Ok(match calls {
                1 => {
                    // A release leaves no pending redraw. The following key is already queued.
                    std::thread::sleep(TICK);
                    Some(Event::Key(key(KeyCode::Char('x'), KeyModifiers::NONE, KeyEventKind::Release)))
                }
                2 => Some(press(KeyCode::Char('i'))),
                3 => None,
                _ => Some(scripted_quit()),
            })
        },
        || { hud_reads.set(hud_reads.get() + 1); None },
        |_| None, None, || {}, || draws.push(hud_reads.get()),
    ).unwrap();
    assert_eq!(draws.get(1), Some(&1), "draw the input before the next HUD poll");
    assert!(hud_reads.get() >= 2, "the overdue tick still ran");
}

#[test]
fn interactive_refresh_shows_the_draft_before_reading_the_mirror() {
    use std::cell::Cell;

    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let reads = Cell::new(0);
    let mut reads_at_draw = Vec::new();
    let mut script = [
        Some(press(KeyCode::Char('i'))),
        Some(Event::Paste("visible draft".into())),
        None,
        Some(scripted_quit()),
    ].into_iter();
    let mut first = true;
    run_loop_chat(
        &mut terminal,
        |_| {
            // Make the periodic refresh due as the first input arrives, not before the loop reads it.
            if std::mem::take(&mut first) {
                std::thread::sleep(TICK);
            }
            Ok(script.next().expect("read past the script"))
        },
        || None,
        |_| {
            reads.set(reads.get() + 1);
            None
        },
        None,
        || {},
        || reads_at_draw.push(reads.get()),
    ).unwrap();
    let text = screen(&terminal);
    assert!(text.contains("visible draft"), "the input frame must show the draft: {text}");
    assert_eq!(reads_at_draw.get(..2), Some(&[1, 1][..]), "the initial and first input frames must use the same mirror read");
}

#[test]
fn a_slow_wheel_queue_shows_the_draft_and_scroll_before_the_queue_empties() {
    use std::cell::Cell;
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    let wheel = || Some(pointer_at(MouseEventKind::ScrollUp, 20, 39));
    let mut events = [
        Some(press(KeyCode::Char('i'))), None,
        Some(press(KeyCode::Char('Ж'))), wheel(), wheel(), wheel(), None,
        Some(scripted_quit()),
    ].into_iter();
    let reads = Cell::new(0);
    let mut drawn_at = Vec::new();
    run_loop_chat(
        &mut terminal,
        |_| {
            reads.set(reads.get() + 1);
            // A long slice away from the loop while handling already queued wheel input.
            if reads.get() == 5 { std::thread::sleep(Duration::from_millis(20)); }
            Ok(events.next().unwrap())
        },
        || None, |_| None, Some(long_chat()), || {}, || drawn_at.push(reads.get()),
    ).unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains('Ж') && frame.contains("↑ historial"), "{frame}");
    assert!(drawn_at.iter().any(|&n| (4..=5).contains(&n)), "input stayed hidden until the queue drained: {drawn_at:?}");
}

#[test]
fn interactive_refresh_polls_during_a_continuously_ready_dirty_queue() {
    use std::cell::Cell;

    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mirror_reads = Cell::new(0);
    let mut started = None::<std::time::Instant>;
    let mut hud_reads = 0;
    run_loop_chat(
        &mut terminal,
        |_| {
            let start = *started.get_or_insert_with(std::time::Instant::now);
            if mirror_reads.get() > 1 || start.elapsed() >= TICK * 3 {
                return Ok(Some(scripted_quit()));
            }
            // Every event dirties the frame and the source never returns an empty queue.
            std::thread::sleep(Duration::from_millis(10));
            Ok(Some(Event::Resize(120, 30)))
        },
        || {
            hud_reads += 1;
            Some(hud_model(if hud_reads == 1 { "Conectando…" } else { "Observador conectado" }, &[], None, 0))
        },
        |_| {
            mirror_reads.set(mirror_reads.get() + 1);
            None
        },
        None,
        || {},
        || {},
    ).unwrap();
    assert!(mirror_reads.get() > 1, "the periodic mirror refresh must not wait for the queue to empty");
    let text = screen(&terminal);
    assert!(text.lines().next().unwrap().contains("● en línea"), "the refreshed HUD must reach the screen: {text}");
}

mod shutdown_tests {
    use super::super::guard::{Guard, Term};
    use super::super::{shutdown, Exit, Stop};
    use std::io;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<&'static str>>>;

    struct Console(Log);
    impl Term for Console {
        fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
        fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn mouse_on(&mut self) -> io::Result<()> { Ok(()) }
        fn mouse_off(&mut self) -> io::Result<()> { Ok(()) }
        fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
        fn raw_off(&mut self) -> io::Result<()> { self.0.lock().unwrap().push("restore"); Ok(()) }
    }

    struct Fake(Log);
    impl Stop for Fake {
        fn stop(&mut self) -> bool { self.0.lock().unwrap().push("stop"); true }
        fn hud(&self) -> Option<super::super::hud::HudModel> { None }
    }
    impl Drop for Fake {
        fn drop(&mut self) { self.0.lock().unwrap().push("drop"); }
    }

    fn run(body: impl FnOnce(&mut Fake) -> io::Result<()>) -> (Exit, Vec<&'static str>) {
        let log: Log = Arc::default();
        let guard = Guard::enter_unhooked(Console(log.clone())).unwrap();
        let exit = shutdown(Fake(log.clone()), guard, body);
        let seen = log.lock().unwrap().clone();
        (exit, seen)
    }

    #[test]
    fn the_session_is_stopped_before_the_terminal_is_restored() {
        let (exit, order) = run(|_| Ok(()));
        assert!(matches!(exit, Exit::Quit));
        assert_eq!(&order[..2], ["stop", "restore"], "{order:?}");
    }

    #[test]
    fn a_body_error_still_stops_first_and_is_reported() {
        let (exit, order) = run(|_| Err(io::Error::other("boom")));
        assert!(matches!(exit, Exit::Failed(e) if e.to_string() == "boom"));
        assert_eq!(&order[..2], ["stop", "restore"], "{order:?}");
    }

    #[test]
    fn the_session_is_consumed_so_it_is_gone_when_shutdown_returns() {
        // Taken by value: its Drop has run by the time the call returns, never later.
        let (_, order) = run(|_| Ok(()));
        assert_eq!(order.last(), Some(&"drop"), "{order:?}");
        assert_eq!(order.iter().filter(|e| **e == "drop").count(), 1);
    }
}

mod board_tests {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind};
    use std::collections::VecDeque;

    const NOW: u64 = 10_000_000_000;

    fn ev(session: &str, kind: Kind, ts: u64) -> AgentEvent {
        AgentEvent::new(Agent::Claude, session, ts, kind)
    }

    fn feed(events: Vec<AgentEvent>, counter: u64, coverage: Coverage) -> Mirror {
        Mirror { key: [counter, 0, 0], coverage, offset_min: 0, events: Some(events) }
    }

    /// The same counter with no events: what the session answers when nothing changed.
    fn quiet(counter: u64, coverage: Coverage) -> Mirror {
        Mirror { key: [counter, 0, 0], coverage, offset_min: 0, events: None }
    }

    fn two_sessions() -> Vec<AgentEvent> {
        sessions_at(NOW)
    }

    fn sessions_at(now: u64) -> Vec<AgentEvent> {
        let mut a = ev("alpha", Kind::Prompt, now - 30_000);
        a.project = Some("C:\\work\\one".into());
        let mut t = ev("alpha", Kind::ToolStart, now - 20_000);
        t.tool = Some("Bash".into());
        t.detail = Some("cargo test".into());
        t.call_id = Some("c".into());
        let mut b = ev("beta", Kind::Prompt, now - 70_000);
        b.project = Some("C:\\work\\two".into());
        vec![b, a, t]
    }

    /// chat-prompts-y-estado S4: a root that closes its turn while the sub-agent it launched still works, or after
    /// launching a process in the background, is reported as paused and not marked. A wake-up turn does not declare finish.
    #[test]
    fn a_root_session_whose_turn_ends_while_it_waits_for_a_sub_agent_or_a_process_is_paused_without_promotion() {
        let done = |board: &Board| board.content().expect("content").tree.iter().find_map(|l| match l { tree::TreeLine::Session { row, .. } if row.id == "alpha" => Some(row.done), _ => None });
        let mut events = sessions_at(NOW);
        let mut board = Board::default();
        board.sync(Some(feed(events.clone(), 1, Coverage::Live)), NOW);
        // alpha launches a sub-agent and a build in the background, then closes its turn to wait for them.
        let mut launch = ev("alpha", Kind::ToolStart, NOW + 100);
        launch.tool = Some("Bash".into());
        launch.text = Some(r#"{"command":"cargo build","run_in_background":true}"#.into());
        let mut start = ev("alpha", Kind::SubagentStart, NOW + 200);
        start.call_id = Some("agent-k1".into());
        events.extend([launch, start, ev("alpha", Kind::TurnEnd, NOW + 1_000)]);
        board.sync(Some(feed(events.clone(), 2, Coverage::Live)), NOW + 1_000);
        let news = board.take_finished();
        assert_eq!(news.len(), 1, "{news:?}");
        let finished::Outcome::Paused(waits) = news[0].outcome else { panic!("expected a pause: {news:?}") };
        assert_eq!(waits, finished::Waits { subagents: 1, processes: 1 });
        assert_eq!(waits.words(), "espera 1 subagente y 1 proceso en segundo plano");
        assert_eq!(done(&board), Some(false), "paused wears no check");
        // The sub-agent works on (its events carry the root's session) and ends; the root wakes up and ends its turn.
        let mut inside = ev("alpha", Kind::ToolStart, NOW + 2_000);
        inside.actor_id = Some("k1".into());
        let mut end = ev("alpha", Kind::SubagentEnd, NOW + 3_000);
        end.call_id = Some("k1".into());
        events.extend([inside, end]);
        board.sync(Some(feed(events.clone(), 3, Coverage::Live)), NOW + 3_000);
        assert!(board.take_finished().is_empty(), "the sub-agent ending is not the root finishing");
        events.push(ev("alpha", Kind::TurnEnd, NOW + 4_000));
        board.sync(Some(feed(events, 4, Coverage::Live)), NOW + 4_000);
        assert!(board.take_finished().is_empty(), "the wake-up turn is not a declaration");
        assert_eq!(done(&board), Some(false));
    }

    #[test]
    fn only_a_fresh_declaration_is_marked_and_reported_once_even_if_the_whole_turn_arrives_in_one_snapshot() {
        let mut working = sessions_at(NOW);
        let mut board = Board::default();
        board.sync(Some(feed(working.clone(), 1, Coverage::Live)), NOW);
        assert!(board.take_finished().is_empty(), "first sight: nothing finished");
        assert_eq!(board.content().expect("content").tree.iter().find_map(|l| match l { tree::TreeLine::Session { row, .. } if row.id == "alpha" => Some(row.done), _ => None }), Some(false));
        // alpha's turn ends: it goes from running a tool to idle.
        working.push(ev("alpha", Kind::TurnEnd, NOW + 1_000));
        board.sync(Some(feed(working.clone(), 2, Coverage::Live)), NOW + 1_000);
        assert!(board.take_finished().is_empty(), "a plain turn end is not news");
        let mut done = ev("alpha", Kind::Message, NOW + 2_100);
        done.text = Some("Listo.\nAETHER:TASK_DONE".into());
        working.extend([ev("alpha", Kind::Prompt, NOW + 2_000), done, ev("alpha", Kind::TurnEnd, NOW + 2_200)]);
        board.sync(Some(feed(working.clone(), 3, Coverage::Live)), NOW + 2_200);
        let news = board.take_finished();
        assert_eq!(news.len(), 1, "{news:?}");
        assert_eq!(news[0].outcome, finished::Outcome::Declared);
        // Windows folds the case of a project path into its key; Linux keeps it.
        assert_eq!(news[0].project.as_deref(), Some(if cfg!(windows) { "c:/work/one" } else { "C:/work/one" }));
        assert_eq!(board.content().expect("content").tree.iter().find_map(|l| match l { tree::TreeLine::Session { row, .. } if row.id == "alpha" => Some(row.done), _ => None }), Some(true), "the radar row wears the mark");
        assert_eq!(board.content().expect("content").tree.iter().find_map(|l| match l { tree::TreeLine::Session { row, .. } if row.id == "beta" => Some(row.done), _ => None }), Some(false));
        board.sync(Some(feed(working.clone(), 4, Coverage::Live)), NOW + 2_300);
        assert!(board.take_finished().is_empty(), "same declaration is said once");
        working.extend([ev("alpha", Kind::Prompt, NOW + 3_000), ev("alpha", Kind::TurnEnd, NOW + 3_200)]);
        board.sync(Some(feed(working, 5, Coverage::Live)), NOW + 3_200);
        assert!(board.take_finished().is_empty());
        assert_eq!(board.content().expect("content").tree.iter().find_map(|l| match l { tree::TreeLine::Session { row, .. } if row.id == "alpha" => Some(row.done), _ => None }), Some(false), "activity clears the mark even if the row stays idle across snapshots");
    }

    fn drawn_board(board: &Board, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
        screen(&terminal)
    }

    #[test]
    fn radar_and_detail_are_drawn_from_the_mirrored_events() {
        let mut board = Board::default();
        assert!(board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW));
        let text = drawn_board(&board, 260, 30);
        // The radar: both projects by name, the selected session with the cursor and the other one without it. The tree text
        // (`Content::radar`) is still the model the board compares; the screen no longer spells it out.
        assert!(text.contains("  one ") && text.contains("  two "), "{text}");
        assert!(text.contains("❯ ⚙ ✻ claude ") && text.contains("  ● ✻ claude "), "{text}");
        assert_eq!(lines_of(&board)[1], "  ✻ claude · ⚙ ejecutando herramienta · <1 min · 1 herramienta abierta");
        // The detail panel: the header of the selected session and its windows.
        assert!(text.contains("ejecutando herramienta · hace <1 min") && text.contains("Bash cargo test") && text.contains(" ahora"), "{text}");
        assert!(!text.contains("● vivo") && !text.contains("abierta ahora"), "the overview says a state in words (tui-constelacion S1, S5)\n{text}");
        assert!(!text.contains("datos posiblemente incompletos"), "{text}");
    }

    #[test]
    fn without_data_every_panel_reads_sin_lectura() {
        let board = Board::default();
        let text = drawn_board(&board, 120, 30);
        // Radar, detail and AETHER, plus Claude's block and the shared row of the quota panel.
        let below_hud: String = text.lines().skip(1).collect::<Vec<_>>().join("\n");
        assert_eq!(below_hud.matches(SIN_LECTURA).count(), 5, "{text}");
        // A board that read the mirror and lists nothing says so in the radar (tui-remodel S5): the other four still
        // have nothing to read.
        let mut empty = Board::default();
        empty.sync(Some(feed(vec![], 0, Coverage::Live)), NOW);
        let below_hud: String = drawn_board(&empty, 120, 30).lines().skip(1).collect::<Vec<_>>().join("\n");
        assert_eq!(below_hud.matches(SIN_LECTURA).count(), 4);
        assert!(below_hud.contains(NO_SESSIONS), "{below_hud}");
    }

    #[test]
    fn a_non_live_mirror_announces_incomplete_data_in_the_radar_and_the_detail() {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Incomplete)), NOW);
        let text = drawn_board(&board, 260, 30);
        assert!(text.contains("datos posiblemente incompletos: el observador no está en vivo"), "{text}");
        // (Beside the mascot the state row has 48 cells: it gives up the word «hace» to keep «no en vivo» whole.)
        assert!(text.contains("ejecutando herramienta · <1 min · no en vivo"), "the header of the detail says it too\n{text}");
        assert!(board.content().unwrap().detail.iter().any(|l| l.starts_with("motivo: observación perdida")), "and the «Sesión» facts say why");
        // Even with nothing to list the warning is not lost, and no row is invented.
        let mut empty = Board::default();
        empty.sync(Some(feed(vec![], 0, Coverage::Incomplete)), NOW);
        let text = drawn_board(&empty, 260, 30);
        assert!(text.contains("datos posiblemente incompletos"), "{text}");
        assert!(text.contains(SIN_LECTURA));
    }

    #[test]
    fn an_unchanged_mirror_changes_nothing_until_the_age_bucket_turns() {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW);
        assert!(!board.sync(Some(quiet(3, Coverage::Live)), NOW + 1_000), "same token, same bucket");
        assert!(!board.sync(None, NOW + 2_000));
        // 10 s later the ages are rebuilt from the cached events; only a changed text counts as a change.
        assert!(!board.sync(Some(quiet(3, Coverage::Live)), NOW + 10_000), "<1 min stays <1 min");
        assert!(board.sync(Some(quiet(3, Coverage::Live)), NOW + 60_000), "the radar row now reads 1 min");
        assert!(drawn_board(&board, 260, 30).contains("ejecutando herramienta · hace 1 min"));
    }

    #[test]
    fn new_events_and_a_coverage_change_are_changes() {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW);
        let mut more = two_sessions();
        more.push(ev("gamma", Kind::Prompt, NOW - 1_000));
        assert!(board.sync(Some(feed(more, 4, Coverage::Live)), NOW));
        assert!(board.sync(Some(quiet(4, Coverage::Incomplete)), NOW), "losing the mirror alone changes the header");
    }

    fn said(session: &str, ts: u64, text: Option<&str>) -> AgentEvent {
        let mut e = ev(session, Kind::Message, ts);
        e.text = text.map(str::to_owned);
        e
    }

    #[test]
    fn the_message_window_shows_the_last_message_of_the_selected_session_under_its_age() {
        let mut events = two_sessions();
        events.push(said("alpha", NOW - 180_000, Some("viejo")));
        events.push(said("alpha", NOW - 125_000, Some("Listo: las pruebas pasan.")));
        events.push(said("beta", NOW - 100_000, Some("mensaje de beta")));
        let mut board = Board::default();
        board.sync(Some(feed(events, 6, Coverage::Live)), NOW);
        let c = board.content().unwrap();
        let last = &c.session.as_ref().expect("a session is selected").message;
        assert_eq!((last.head.as_str(), last.body.as_str(), last.placeholder), ("hace 2 min", "Listo: las pruebas pasan.", false));
        let text = drawn_board(&board, 260, 40);
        let (window, age, msg) = (text.find("4  Mensaje").unwrap(), text.find("hace 2 min").unwrap(), text.find("Listo: las pruebas pasan.").unwrap());
        assert!(window < age && age < msg, "the window, then the age, then the message\n{text}");
        assert!(!text.contains("viejo") && !text.contains("mensaje de beta"), "only the newest of the selected session\n{text}");
    }

    #[test]
    fn the_detail_says_so_when_there_is_no_message_or_its_text_was_not_captured() {
        let board = two_projects();
        assert_eq!(board.content().unwrap().session.as_ref().unwrap().message.body, "sin mensajes del agente todavía");
        // The window of the message is 30 cells at 260×40: the placeholder wraps, «todavía» on the row under the rest.
        let text = drawn_board(&board, 260, 40);
        let (x, y) = text.lines().enumerate().find_map(|(y, l)| l.find("sin mensajes del agente").map(|at| (l[..at].chars().count(), y))).unwrap_or_else(|| panic!("{text}"));
        let under: String = text.lines().nth(y + 1).unwrap().chars().skip(x).collect();
        assert!(under.starts_with("todavía"), "{text}");
        let mut events = two_sessions();
        events.push(said("alpha", NOW - 10_000, None));
        let mut board = Board::default();
        board.sync(Some(feed(events, 4, Coverage::Live)), NOW);
        assert!(drawn_board(&board, 260, 40).contains("el texto no se capturó"));
    }

    #[test]
    fn the_message_follows_the_selection_and_a_new_one_is_a_change() {
        let mut events = two_sessions();
        events.push(said("alpha", NOW - 5_000, Some("dice alpha")));
        events.push(said("beta", NOW - 6_000, Some("dice beta")));
        let mut board = Board::default();
        board.sync(Some(feed(events.clone(), 5, Coverage::Live)), NOW);
        assert!(drawn_board(&board, 260, 40).contains("dice alpha"));
        board.act(&Action::Move(keys::Dir::Down), NOW); // header two
        board.act(&Action::Move(keys::Dir::Down), NOW); // beta
        let text = drawn_board(&board, 260, 40);
        assert!(text.contains("dice beta") && !text.contains("dice alpha"), "{text}");
        events.push(said("beta", NOW - 1_000, Some("y ahora otra cosa")));
        assert!(board.sync(Some(feed(events, 6, Coverage::Live)), NOW), "the text changed, so the screen did");
        assert!(drawn_board(&board, 260, 40).contains("y ahora otra cosa"));
    }

    #[test]
    fn a_long_message_is_wrapped_and_shows_its_end_when_it_does_not_fit() {
        let words: Vec<String> = (0..300).map(|i| format!("w{i:03}")).collect();
        let mut events = two_sessions();
        events.push(said("alpha", NOW - 5_000, Some(&words.join(" "))));
        let mut board = Board::default();
        board.sync(Some(feed(events, 4, Coverage::Live)), NOW);
        let text = drawn_board(&board, 120, 30);
        assert!(text.contains("w299"), "the end of what was said\n{text}");
        assert!(!text.contains("w000"), "the beginning was cut\n{text}");
        // (Its window is 23 cells at 120×30: the title row keeps the age without the word «hace».)
        let title = text.lines().find(|l| l.contains("4  Mensaje")).unwrap_or_else(|| panic!("its window stays\n{text}"));
        assert!(title.split_once("4  Mensaje").unwrap().1.contains(" <1 min"), "its window and its age stay\n{text}");
        // Even a panel too short for the windows keeps the age and the end of the message on its Mensaje row.
        let text = drawn_board(&board, 80, 40);
        assert!(text.contains("4  Mensaje     hace <1 min · ") && text.contains("w299") && !text.contains("w000"), "{text}");
    }

    #[test]
    fn hostile_text_never_reaches_the_screen_as_control_characters() {
        let mut events = two_sessions();
        events.push(said("alpha", NOW - 5_000, Some("\x1b[2Jlimpio\x1b]0;titulo\x07\x07 fin")));
        let mut board = Board::default();
        board.sync(Some(feed(events, 4, Coverage::Live)), NOW);
        let text = drawn_board(&board, 260, 40);
        assert!(text.contains("limpio fin"), "{text}");
        assert!(!text.contains('\x1b') && !text.contains('\x07') && !text.contains("titulo"), "{text}");
    }

    #[test]
    fn a_long_radar_scrolls_to_keep_the_selection_in_view() {
        let events: Vec<AgentEvent> = (0..30).map(|i| ev(&format!("s{i:02}"), Kind::Prompt, NOW - 1_000 - i as u64 * 100)).collect();
        let mut board = Board::default();
        board.sync(Some(feed(events, 30, Coverage::Live)), NOW);
        for _ in 0..25 {
            board.act(&Action::Move(keys::Dir::Down), NOW);
        }
        let text = drawn_board(&board, 260, 14);
        let selected: Vec<&str> = text.lines().filter(|l| l.contains("❯ ● ✻ claude")).collect();
        assert_eq!(selected.len(), 1, "{text}");
    }

    #[test]
    fn the_selected_session_is_the_full_id_of_the_row_and_a_project_header_is_none() {
        assert_eq!(Board::default().selected_session(), None, "nothing mirrored yet");
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW);
        let first = board.selected_session().expect("the first session is selected").to_owned();
        assert!(["alpha", "beta"].contains(&first.as_str()), "the row's own session id, not its short tag: {first}");
        board.act(&Action::Move(keys::Dir::Up), NOW);
        assert!(board.selection.selected_is_header(), "moved onto the project header");
        assert_eq!(board.selected_session(), None, "a header is not a session");
        board.act(&Action::Move(keys::Dir::Down), NOW);
        assert_eq!(board.selected_session(), Some(first.as_str()));
    }

    // ---------- S20: the project tree on the board ----------

    fn lines_of(board: &Board) -> Vec<String> {
        board.content().unwrap().radar.clone()
    }

    fn selected_text(board: &Board) -> String {
        let c = board.content().unwrap();
        c.radar[c.selected.unwrap()].clone()
    }

    fn two_projects() -> Board {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW);
        board
    }

    #[test]
    fn the_radar_lists_headers_and_sessions_and_selects_the_first_session() {
        let board = two_projects();
        assert_eq!(
            lines_of(&board),
            vec!["▼ one (1 activo)", "  ✻ claude · ⚙ ejecutando herramienta · <1 min · 1 herramienta abierta", "▼ two (1 activo)", "  ✻ claude · ● trabajando · 1 min"]
        );
        assert_eq!(board.content().unwrap().selected, Some(1));
        assert!(board.content().unwrap().detail.iter().any(|l| l == "agente: claude"), "the detail follows the selected session");
    }

    #[test]
    fn toggle_on_a_header_collapses_it_and_again_expands_it_keeping_the_selection_on_the_header() {
        let mut board = two_projects();
        board.act(&Action::Move(keys::Dir::Up), NOW);
        assert_eq!(selected_text(&board), "▼ one (1 activo)");
        assert!(board.act(&Action::ToggleGroup, NOW));
        assert_eq!(lines_of(&board), vec!["▶ one (1 activo)", "▼ two (1 activo)", "  ✻ claude · ● trabajando · 1 min"]);
        assert_eq!(selected_text(&board), "▶ one (1 activo)");
        assert!(board.act(&Action::ToggleGroup, NOW));
        assert_eq!(lines_of(&board).len(), 4);
        assert_eq!(selected_text(&board), "▼ one (1 activo)");
    }

    #[test]
    fn toggling_with_a_session_selected_collapses_its_group_and_selects_the_header() {
        let mut board = two_projects();
        assert!(board.act(&Action::ToggleGroup, NOW));
        assert_eq!(lines_of(&board)[0], "▶ one (1 activo)");
        assert_eq!(selected_text(&board), "▶ one (1 activo)", "the hidden session is replaced by its header");
        assert_eq!(board.content().unwrap().selected, Some(0));
    }

    #[test]
    fn enter_on_a_header_toggles_it_and_enter_on_a_session_folds_nothing() {
        let mut board = two_projects();
        board.act(&Action::Move(keys::Dir::Down), NOW); // header two
        board.act(&Action::Move(keys::Dir::Down), NOW); // beta
        board.act(&Action::Select, NOW);
        assert_eq!(lines_of(&board).len(), 4, "Enter on a session does not fold anything");
        board.act(&Action::Move(keys::Dir::Up), NOW); // header two
        assert!(board.act(&Action::Select, NOW));
        assert_eq!(lines_of(&board), vec!["▼ one (1 activo)", "  ✻ claude · ⚙ ejecutando herramienta · <1 min · 1 herramienta abierta", "▶ two (1 activo)"]);
        assert!(board.content().unwrap().detail.iter().any(|l| l == "proyecto: two"), "the header's summary");
    }

    #[test]
    fn a_header_selected_shows_the_project_summary_and_no_message() {
        let mut board = two_projects();
        board.act(&Action::Move(keys::Dir::Up), NOW);
        let c = board.content().unwrap();
        assert_eq!(c.detail, vec!["proyecto: one", "sesiones: 1", "activos: 1", "selecciona una sesión para ver su detalle"]);
        assert_eq!(c.session, None, "a project has no session panel and no last message of its own");
    }

    #[test]
    fn work_updates_do_not_reshuffle_the_rail_or_its_selection() {
        interface::set(interface::Interface::Rail);
        let mut board = two_projects();
        let before = board.ids.clone();
        let selected = board.selected_session().unwrap().to_owned();
        let mut events = two_sessions();
        let mut update = ev("beta", Kind::Prompt, NOW - 1);
        update.project = Some("C:\\work\\two".into());
        events.push(update);
        board.sync(Some(feed(events, 4, Coverage::Live)), NOW);
        interface::set(interface::Interface::Classic);
        assert_eq!(board.ids, before);
        assert_eq!(board.selected_session(), Some(selected.as_str()));
        assert_eq!(board.rows.iter().find(|r| r.id == "beta").unwrap().age_ms, 1);
    }

    #[test]
    fn the_selection_survives_a_refresh_and_a_collapse_by_id() {
        let mut board = two_projects();
        board.act(&Action::Move(keys::Dir::Down), NOW);
        board.act(&Action::Move(keys::Dir::Down), NOW); // beta
        assert_eq!(selected_text(&board), "  ✻ claude · ● trabajando · 1 min");
        // A newer project appears above everything: beta keeps the selection although its index moved.
        let mut more = two_sessions();
        let mut g = ev("gamma", Kind::Prompt, NOW - 1_000);
        g.project = Some("C:\\work\\three".into());
        more.push(g);
        board.sync(Some(feed(more, 4, Coverage::Live)), NOW);
        assert_eq!(lines_of(&board)[0], "▼ three (1 activo)");
        assert_eq!(board.content().unwrap().selected, Some(5));
        assert_eq!(selected_text(&board), "  ✻ claude · ● trabajando · 1 min");
        // Collapsing another group does not move it off its session either.
        board.act(&Action::Move(keys::Dir::Up), NOW);
        board.act(&Action::Move(keys::Dir::Up), NOW);
        board.act(&Action::Move(keys::Dir::Up), NOW);
        board.act(&Action::Move(keys::Dir::Up), NOW);
        board.act(&Action::Move(keys::Dir::Up), NOW); // header three
        assert!(board.act(&Action::ToggleGroup, NOW));
        assert_eq!(selected_text(&board), "▶ three (1 activo)");
    }

    #[test]
    fn moves_clamp_over_the_visible_tree_lines() {
        let mut board = two_projects();
        for _ in 0..10 {
            board.act(&Action::Move(keys::Dir::Down), NOW);
        }
        assert_eq!(board.content().unwrap().selected, Some(3));
        for _ in 0..10 {
            board.act(&Action::Move(keys::Dir::Up), NOW);
        }
        assert_eq!(board.content().unwrap().selected, Some(0));
    }

    #[test]
    fn space_and_tab_fold_the_group_through_the_loop_in_navigation() {
        for fold in [KeyCode::Char(' '), KeyCode::Tab] {
            let mut seen = Vec::new();
            let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
            mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
            let (_, text) = run_with(vec![Some(press(fold)), Some(ctrl_c())], mirrors, &mut seen);
            assert!(text.contains("❯ one · 1 sesión") && !text.contains("ejecutando herramienta"), "{fold:?}\n{text}");
        }
    }

    #[test]
    fn space_and_tab_in_the_input_never_fold_anything() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        let script = vec![Some(press(KeyCode::Char('i'))), Some(press(KeyCode::Char(' '))), Some(press(KeyCode::Tab)), Some(press(KeyCode::Char('x'))), Some(ctrl_c())];
        let (_, text) = run_with(script, mirrors, &mut seen);
        assert!(text.contains("  one ") && !text.contains("1 sesión") && text.contains("ejecutando herramienta"), "nothing folded\n{text}");
        assert!(text.contains("❯  x"), "Space was typed, Tab ignored, and the input kept the focus\n{text}");
    }

    fn run_with(script: Vec<Option<Event>>, mirrors: VecDeque<Option<Mirror>>, seen: &mut Vec<Option<FeedKey>>) -> (usize, String) {
        run_with_height(30, script, mirrors, seen)
    }

    /// `run_with` on a terminal of 260 columns and `height` rows.
    fn run_with_height(height: u16, script: Vec<Option<Event>>, mut mirrors: VecDeque<Option<Mirror>>, seen: &mut Vec<Option<FeedKey>>) -> (usize, String) {
        let mut terminal = Terminal::new(TestBackend::new(260, height)).unwrap();
        let mut script: VecDeque<Option<Event>> = script.into();
        let mut draws = 0;
        run_loop_with(
            &mut terminal,
            || Ok(script.pop_front().expect("read past the script")),
            || None,
            |last| {
                seen.push(last.copied());
                mirrors.pop_front().flatten()
            },
            || draws += 1,
        )
        .unwrap();
        (draws, screen(&terminal))
    }

    #[test]
    fn the_loop_moves_the_selection_with_j_and_enter_keeps_it() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        let script = vec![Some(press(KeyCode::Char('j'))), Some(press(KeyCode::Char('j'))), Some(press(KeyCode::Enter)), Some(ctrl_c())];
        let (draws, text) = run_with(script, mirrors, &mut seen);
        assert_eq!(draws, 4);
        assert!(text.contains("❯ ● ✻ claude ") && text.contains("  one ") && text.contains("  two "), "j j moved past the name of two to its session\n{text}");
        assert!(text.contains("trabajando · hace 1 min"), "the detail shows the session of two\n{text}");
        assert_eq!(seen[0], None, "the first ask carries no token");
    }

    #[test]
    fn idle_ticks_over_an_unchanged_mirror_never_repaint_or_request_another_snapshot() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        mirrors.push_back(Some(quiet(3, Coverage::Live)));
        let script = vec![None, None, Some(ctrl_c())];
        let (draws, _) = run_with(script, mirrors, &mut seen);
        assert_eq!(draws, 1, "idle ticks over an unchanged mirror never repaint");
        assert_eq!(seen.first(), Some(&None), "the first mirror request has no held token");
        assert!(seen.iter().skip(1).all(|last| *last == Some([3, 0, 0])), "every repeat request holds the same token: {seen:?}");
        let mut board = Board::default();
        board.sync(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)), NOW);
        let snapshot = Arc::clone(&board.events);
        assert!(!board.sync(Some(quiet(3, Coverage::Live)), NOW));
        assert!(Arc::ptr_eq(&snapshot, &board.events), "a quiet mirror keeps the existing event allocation");
    }

    #[test]
    fn navigation_reuses_the_projection_and_matches_a_fresh_board() {
        let now = crate::collector::now_ms();
        let mut board = Board::default();
        board.sync(Some(feed(sessions_at(now), 3, Coverage::Live)), now);
        let rows = board.session_rows.as_ptr();
        let original = board.selection.index();
        assert!(board.act(&Action::Move(keys::Dir::Down), now));
        assert_ne!(board.selection.index(), original);
        assert_eq!(board.session_rows.as_ptr(), rows);
        assert!(!board.rebuild(now), "a full rebuild should paint the same selection and detail");
    }

    #[test]
    fn mouse_move_bursts_keep_the_last_position_without_reordering_the_next_input() {
        let moved = |column| Event::Mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Moved, column, row: 4, modifiers: KeyModifiers::NONE,
        });
        let mut ahead = VecDeque::from([moved(10), moved(20), Event::Resize(80, 24), moved(30)]);
        let mut source = |_wait| Ok(None);
        let latest = coalesce_mouse_moves(Some(moved(1)), &mut ahead, &mut source).unwrap().unwrap();
        let Event::Mouse(latest) = latest else { panic!("expected latest pointer position") };
        assert_eq!(latest.column, 20);
        assert!(matches!(ahead.front(), Some(Event::Resize(80, 24))), "the first non-move event remains next");
        assert!(matches!(ahead.get(1), Some(Event::Mouse(mouse)) if mouse.column == 30), "later motion stays behind input");
    }

    #[test]
    fn typing_j_and_k_in_the_input_never_moves_the_selection() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        let mut script = vec![Some(press(KeyCode::Char('i')))];
        script.extend(chars("jjkk").into_iter().map(Some));
        script.push(Some(press(KeyCode::Down)));
        script.push(Some(ctrl_c()));
        let (_, text) = run_with(script, mirrors, &mut seen);
        assert!(text.contains("❯ ⚙ ✻ claude ") && text.contains("ejecutando herramienta"), "the first session is still selected\n{text}");
        assert!(text.contains("❯ jjkk"), "the keys were typed\n{text}");
    }

    fn mouse_event(kind: crossterm::event::MouseEventKind, (column, row): (u16, u16)) -> Option<Event> {
        Some(Event::Mouse(crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }))
    }
    fn left_click(at: (u16, u16)) -> Option<Event> {
        mouse_event(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), at)
    }

    /// The first frame of the two-project board, 260x30 as `run_with` draws it.
    fn first_frame() -> String {
        let now = crate::collector::now_ms();
        let mut b = Board::default();
        b.sync(Some(feed(sessions_at(now), 3, Coverage::Live)), now);
        drawn_board(&b, 260, 30)
    }

    /// Column and row of the `nth` (from 0) occurrence of a row containing `needle` on the first frame.
    fn spot(needle: &str, nth: usize) -> (u16, u16) {
        let text = first_frame();
        let (y, row) = text.lines().enumerate().filter(|(_, r)| r.contains(needle)).nth(nth).unwrap_or_else(|| panic!("{needle}\n{text}"));
        (row[..row.find(needle).unwrap()].chars().count() as u16, y as u16)
    }

    fn one_board() -> VecDeque<Option<Mirror>> {
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        mirrors
    }

    #[test]
    fn a_click_on_a_project_header_selects_and_folds_it_through_the_loop() {
        let mut seen = Vec::new();
        // The two cells before a name are its gutter, part of what a click picks (`sesiones` in the bar also holds «one»).
        let (draws, text) = run_with(vec![left_click(spot("  one", 0)), Some(ctrl_c())], one_board(), &mut seen);
        assert_eq!(draws, 2);
        assert!(text.contains("❯ one · 1 sesión") && text.contains("  two ") && !text.contains("two ·"), "{text}");
        assert!(!text.contains("ejecutando herramienta"), "the folded session is gone\n{text}");
        // The folded project is its name on the first row of the radar: a click on it unfolds it again and its session is back.
        let (_, text) = run_with(vec![left_click(spot("  one", 0)), left_click((4, 2)), Some(ctrl_c())], one_board(), &mut seen);
        assert!(text.contains("❯ one ") && !text.contains("1 sesión") && text.matches("✻ claude").count() == 2, "{text}");
    }

    #[test]
    fn a_click_on_a_session_row_selects_it_and_never_folds() {
        let mut seen = Vec::new();
        // The `claude` that works is project two's session (project one's has a tool open).
        let (_, text) = run_with(vec![left_click(spot("● ✻ claude", 0)), Some(ctrl_c())], one_board(), &mut seen);
        assert!(text.contains("trabajando · hace 1 min"), "the detail follows the clicked session\n{text}");
        assert!(text.contains("  one ") && text.contains("  two ") && !text.contains("1 sesión"), "nothing folded\n{text}");
    }

    #[test]
    fn a_click_on_the_aether_panel_focuses_the_input_and_typing_q_is_text_not_quit() {
        let mut seen = Vec::new();
        let script = vec![left_click((200, 20)), Some(press(KeyCode::Char('q'))), Some(press(KeyCode::Char('j'))), Some(ctrl_c())];
        let (_, text) = run_with(script, one_board(), &mut seen);
        assert!(text.contains("❯ qj"), "the click focused the input; nothing was injected by it\n{text}");
        assert!(text.contains("❯ ⚙ ✻ claude ") && text.contains("ejecutando herramienta"), "j was typed, the selection stayed\n{text}");
    }

    #[test]
    fn a_click_on_the_input_row_focuses_the_input() {
        let mut seen = Vec::new();
        let (_, text) = run_with(vec![left_click((150, 29)), Some(press(KeyCode::Char('x'))), Some(ctrl_c())], one_board(), &mut seen);
        assert!(text.lines().last().map(input_part).unwrap().starts_with(" INPUT  ❯ x"), "{text}");
    }

    #[test]
    fn mouse_moves_drags_other_buttons_and_the_panels_that_ignore_it_never_redraw() {
        use crossterm::event::{MouseButton, MouseEventKind};
        let mut seen = Vec::new();
        let script = vec![
            mouse_event(MouseEventKind::Moved, (200, 20)),
            mouse_event(MouseEventKind::Drag(MouseButton::Left), (200, 20)),
            mouse_event(MouseEventKind::Up(MouseButton::Left), (200, 20)),
            mouse_event(MouseEventKind::Down(MouseButton::Right), (200, 20)),
            left_click((0, 0)),                                           // the HUD row
            left_click((50, 28)),                                         // the border of the detail panel
            mouse_event(MouseEventKind::ScrollDown, (50, 20)),            // the detail panel, no window open
            mouse_event(MouseEventKind::ScrollDown, (200, 5)),            // the quota panel
            mouse_event(MouseEventKind::ScrollDown, (200, 20)),           // the AETHER panel, no chat
            Some(ctrl_c()),
        ];
        let (draws, _) = run_with(script, one_board(), &mut seen);
        assert_eq!(draws, 1, "only the first draw: none of these changes anything on screen");
    }

    #[test]
    fn the_wheel_over_the_radar_moves_the_selection() {
        use crossterm::event::MouseEventKind;
        let mut seen = Vec::new();
        let script = vec![mouse_event(MouseEventKind::ScrollDown, (3, 5)), mouse_event(MouseEventKind::ScrollDown, (3, 5)), Some(ctrl_c())];
        let (draws, text) = run_with(script, one_board(), &mut seen);
        assert_eq!(draws, 3);
        assert!(text.contains("trabajando · hace 1 min"), "alpha, then header two, then beta: one line per notch\n{text}");
    }

    #[test]
    fn the_provider_modal_takes_clicks_and_the_wheel() {
        use crossterm::event::MouseEventKind;
        let mut seen = Vec::new();
        let (_, text) = run_with(vec![Some(press(KeyCode::Char('m'))), mouse_event(MouseEventKind::ScrollDown, (3, 5)), mouse_event(MouseEventKind::ScrollDown, (3, 5)), Some(ctrl_c())], one_board(), &mut seen);
        assert!(text.lines().any(|l| l.contains('❯') && l.contains(" openai ")), "the wheel moved the cursor two engines down\n{text}");
        // A click on a row selects it; a click outside closes the modal without touching the focus.
        let mut terminal = Terminal::new(TestBackend::new(260, 30)).unwrap();
        let mut open = State::default();
        open.modal = Some(Modal::Provider);
        terminal.draw(|f| render(f, &open, None)).unwrap();
        let text = screen(&terminal);
        let (x, y) = {
            let (y, row) = text.lines().enumerate().find(|(_, r)| r.contains(" deepseek ")).unwrap();
            (row[..row.find(" deepseek ").unwrap()].chars().count() as u16, y as u16)
        };
        let (_, text) = run_with(vec![Some(press(KeyCode::Char('m'))), left_click((x, y)), Some(ctrl_c())], one_board(), &mut seen);
        assert!(text.lines().any(|l| l.contains('❯') && l.contains(" deepseek ")), "{text}");
        let (_, text) = run_with(vec![Some(press(KeyCode::Char('m'))), left_click((200, 20)), Some(ctrl_c())], one_board(), &mut seen);
        assert!(!text.contains("Proveedor"), "a click outside closed the modal\n{text}");
        assert!(text.lines().last().map(input_part).unwrap().starts_with(" NORMAL "), "and did not focus the input\n{text}");
    }

    // ---------- bandeja S1–S3: `!` opens the Bandeja (it replaced tui-constelacion S8's jump to the next alert) ----------

    /// Three projects, newest first: `one` (alpha, at work), `two` (beta, waiting for a permission) and `three` (gamma,
    /// ended in an error, then delta, at work).
    fn alerts_at(now: u64) -> Vec<AgentEvent> {
        let session = |id: &str, kind: Kind, age: u64, project: &str| {
            let mut e = ev(id, kind, now - age);
            e.project = Some(format!("C:\\work\\{project}"));
            e
        };
        vec![
            session("alpha", Kind::Prompt, 10_000, "one"),
            session("beta", Kind::PermissionRequest, 20_000, "two"),
            session("gamma", Kind::Error, 30_000, "three"),
            session("delta", Kind::Prompt, 40_000, "three"),
        ]
    }

    fn alert_board() -> VecDeque<Option<Mirror>> {
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(alerts_at(crate::collector::now_ms()), 3, Coverage::Live)));
        mirrors
    }

    fn bang() -> Option<Event> {
        Some(press(KeyCode::Char('!')))
    }

    #[test]
    fn bang_opens_the_bandeja_over_the_board_with_the_permission_first_and_esc_closes_it() {
        let mut seen = Vec::new();
        let (draws, text) = run_with(vec![bang(), Some(ctrl_c())], alert_board(), &mut seen);
        assert_eq!(draws, 2, "the first frame and the one of the key");
        assert!(text.contains("Bandeja  2 te esperan"), "{text}");
        let permission = text.find("pide permiso").expect(&text);
        let error = text.find("se detuvo · con error").expect(&text);
        assert!(permission < error, "what blocks an agent first\n{text}");
        assert!(text.contains("Quiere ejecutar"), "the first one is selected and previewed\n{text}");
        assert!(text.contains("Aether solo observa esta sesión"), "an observed session is never answered from here\n{text}");
        let (draws, text) = run_with(vec![bang(), Some(press(KeyCode::Esc)), Some(ctrl_c())], alert_board(), &mut seen);
        assert_eq!(draws, 3);
        assert!(!text.contains("Bandeja"), "Esc closed it\n{text}");
        assert!(text.contains("trabajando"), "and the selection stayed where it was: alpha at work\n{text}");
    }

    #[test]
    fn the_bandeja_moves_dismisses_and_undoes_through_the_loop() {
        let mut seen = Vec::new();
        let (_, text) = run_with(vec![bang(), Some(press(KeyCode::Char('j'))), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(text.contains("Se detuvo") && !text.contains("Quiere ejecutar"), "j selected the error\n{text}");
        let (_, text) = run_with(vec![bang(), Some(press(KeyCode::Char('x'))), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(text.contains("1 te espera") && text.contains("descartado") && text.contains("u deshacer"), "{text}");
        assert!(text.contains("Se detuvo"), "on to the next one by itself\n{text}");
        let (_, text) = run_with(vec![bang(), Some(press(KeyCode::Char('x'))), Some(press(KeyCode::Char('u'))), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(text.contains("2 te esperan") && !text.contains("descartado"), "{text}");
        let script = vec![bang(), Some(press(KeyCode::Char('x'))), Some(press(KeyCode::Esc)), bang(), Some(ctrl_c())];
        let (_, text) = run_with(script, alert_board(), &mut seen);
        assert!(text.contains("1 te espera") && !text.contains("descartado") && !text.contains("pide permiso"), "a dismissal outlives the sheet\n{text}");
    }

    #[test]
    fn under_the_bandeja_the_radars_keys_do_nothing_and_a_click_outside_closes_it() {
        let mut seen = Vec::new();
        let (_, base) = run_with(vec![bang(), Some(ctrl_c())], alert_board(), &mut seen);
        let (draws, text) = run_with(vec![bang(), Some(press(KeyCode::Char('i'))), Some(press(KeyCode::Char('q'))), Some(ctrl_c())], alert_board(), &mut seen);
        assert_eq!(draws, 2, "i and q did nothing under the sheet");
        assert_eq!(text, base);
        let (_, text) = run_with(vec![bang(), left_click((2, 2)), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(!text.contains("Bandeja"), "{text}");
    }

    #[test]
    fn o_on_an_observed_session_closes_the_bandeja_and_selects_it_in_the_radar() {
        let mut seen = Vec::new();
        let (_, text) = run_with(vec![bang(), Some(press(KeyCode::Char('o'))), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(!text.contains("Bandeja"), "{text}");
        assert!(text.contains("esperando permiso · hace <1 min"), "the detail shows the session that waits\n{text}");
    }

    #[test]
    fn bang_with_nothing_waiting_shows_the_planet_and_nada_te_espera() {
        let mut seen = Vec::new();
        let (draws, text) = run_with(vec![bang(), Some(ctrl_c())], one_board(), &mut seen);
        assert_eq!(draws, 2);
        assert!(text.contains("Bandeja  nada te espera") && text.contains("Nada te espera."), "{text}");
    }

    #[test]
    fn bang_and_question_mark_typed_in_the_input_or_in_command_mode_are_text_through_the_loop() {
        let mut seen = Vec::new();
        let mut script = vec![Some(press(KeyCode::Char('i')))];
        script.extend(chars("!?").into_iter().map(Some));
        script.push(Some(ctrl_c()));
        let (draws, text) = run_with(script, alert_board(), &mut seen);
        assert_eq!(draws, 4, "the first frame, the focus and one per character");
        // terminal-manager S14 (T5b): a `!` typed first makes a shell line, which the badge says; the keys are still text.
        assert!(text.lines().last().map(input_part).unwrap().starts_with(" SHELL  ❯ !?"), "{text}");
        assert!(!text.contains("Leyenda") && !text.contains("esperando permiso") && text.contains("trabajando"), "no legend, and the selection stayed on alpha\n{text}");
        let mut script = vec![Some(press(KeyCode::Char('/')))];
        script.extend(chars("?!").into_iter().map(Some));
        script.push(Some(ctrl_c()));
        let (_, text) = run_with(script, alert_board(), &mut seen);
        assert!(text.lines().last().map(input_part).unwrap().starts_with(" CMD  /?!"), "{text}");
        assert!(!text.contains("Leyenda") && !text.contains("esperando permiso"), "{text}");
    }

    // ---------- tui-constelacion S8, terminal-manager S10: `?` opens the help window ----------

    #[test]
    fn question_mark_opens_the_help_esc_q_or_question_mark_close_it_and_no_other_key_or_click_on_it_does_anything() {
        use crossterm::event::MouseEventKind;
        let open = || Some(press(KeyCode::Char('?')));
        let mut seen = Vec::new();
        let (_, base) = run_with(vec![Some(ctrl_c())], alert_board(), &mut seen);
        let (draws, text) = run_with(vec![open(), Some(ctrl_c())], alert_board(), &mut seen);
        assert_eq!(draws, 2);
        assert!(text.contains("╭ Ayuda ─") && text.contains("Leyenda del radar") && text.contains("una sesión que trabaja") && text.contains("Esc, q o ? cierra"), "{text}");
        // The legend grew with the nickname and the chips (panel-agentes-apodos), so the shortcuts need a taller window.
        let (_, tall) = run_with_height(120, vec![open(), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(tall.contains("abrir la terminal seleccionada en un panel"), "the shortcuts of the radar follow the legend\n{tall}");
        assert_eq!(words(text.lines().last().map(input_part).unwrap()), "AYUDA ↑ ↓ desplazar PgUp PgDn página Esc cerrar", "the badge and the keys of the window\n{text}");
        // Esc, `q` and `?` close it and that is all they do: the screen is the one before `?` (`q` did not quit).
        for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('?')] {
            let (draws, text) = run_with(vec![open(), Some(press(code)), Some(ctrl_c())], alert_board(), &mut seen);
            assert_eq!(draws, 3, "{code:?}: one frame to open, one to close");
            assert_eq!(text, base, "{code:?}");
        }
        // Any other key does nothing under it: no frame, and once Esc closes it the screen is the one before `?`. `j`
        // did not move the radar, `i` and `/` did not focus the input, `m` opened no picker, Space folded nothing, `1`
        // opened no window and `!` selected nothing.
        let keys = [
            KeyCode::Char('i'), KeyCode::Char('m'), KeyCode::Char('/'), KeyCode::Char(' '), KeyCode::Tab, KeyCode::Enter, KeyCode::Char('1'),
            KeyCode::Char('!'), KeyCode::Char('x'), KeyCode::Char('o'), KeyCode::Up,
        ];
        for code in keys {
            let (draws, text) = run_with(vec![open(), Some(press(code)), Some(ctrl_c())], alert_board(), &mut seen);
            assert_eq!(draws, 2, "{code:?}: nothing to redraw");
            assert!(text.contains("╭ Ayuda ─"), "{code:?}: still open");
            let (_, text) = run_with(vec![open(), Some(press(code)), Some(press(KeyCode::Esc)), Some(ctrl_c())], alert_board(), &mut seen);
            assert_eq!(text, base, "{code:?}");
        }
        // `j` and Down scroll it, nothing else.
        for code in [KeyCode::Char('j'), KeyCode::Down, KeyCode::PageDown] {
            let (draws, text) = run_with(vec![open(), Some(press(code)), Some(ctrl_c())], alert_board(), &mut seen);
            assert_eq!(draws, 3, "{code:?}: the scrolled window");
            assert!(text.contains("╭ Ayuda ─") && !text.contains("Leyenda del radar"), "{code:?}: its first row scrolled out\n{text}");
            let (_, text) = run_with(vec![open(), Some(press(code)), Some(press(KeyCode::Esc)), Some(ctrl_c())], alert_board(), &mut seen);
            assert_eq!(text, base, "{code:?}");
        }
        // The key after the one that closed it is an ordinary key again.
        let (_, text) = run_with(vec![open(), Some(press(KeyCode::Esc)), Some(press(KeyCode::Char('!'))), Some(ctrl_c())], alert_board(), &mut seen);
        assert!(text.contains("Bandeja  2 te esperan") && !text.contains("Ayuda"), "`!` opened the Bandeja
{text}");
        // A click outside it closes it and reaches nothing under it: no session picked, no input focused. The window is
        // 104 cells wide in the middle of the 260 columns, rows 2 to 27.
        let on = |needle: &str, nth: usize| {
            let (y, row) = base.lines().enumerate().filter(|(_, r)| r.contains(needle)).nth(nth).unwrap_or_else(|| panic!("{needle}\n{base}"));
            (row[..row.find(needle).unwrap()].chars().count() as u16, y as u16)
        };
        for at in [on("✻ claude", 0), (5, 29), (0, 0), (250, 15)] {
            assert!(at.0 < 78 || at.0 >= 182 || at.1 < 2 || at.1 > 27, "{at:?} is outside the window");
            let (draws, text) = run_with(vec![open(), left_click(at), Some(ctrl_c())], alert_board(), &mut seen);
            assert_eq!(draws, 3, "{at:?}");
            assert_eq!(text, base, "{at:?}");
        }
        // A click on it does nothing; the wheel scrolls it; a mouse move is nothing.
        let (draws, text) = run_with(vec![open(), left_click((130, 15)), mouse_event(MouseEventKind::Moved, (200, 20)), Some(ctrl_c())], alert_board(), &mut seen);
        assert_eq!(draws, 2);
        assert!(text.contains("Leyenda del radar") && text.contains("trabajando · hace <1 min"), "still open, the selection where it was\n{text}");
        let (draws, text) = run_with(vec![open(), mouse_event(MouseEventKind::ScrollDown, (3, 5)), Some(ctrl_c())], alert_board(), &mut seen);
        assert_eq!(draws, 3);
        assert!(text.contains("╭ Ayuda ─") && !text.contains("Leyenda del radar"), "scrolled by the wheel\n{text}");
    }

    #[test]
    fn f1_opens_the_help_while_typing_and_the_draft_is_where_it_was_once_it_closes() {
        let mut seen = Vec::new();
        let mut script = vec![Some(press(KeyCode::Char('i')))];
        script.extend(chars("hola").into_iter().map(Some));
        let (_, typed) = run_with(script.iter().cloned().chain([Some(ctrl_c())]).collect(), alert_board(), &mut seen);
        let f1 = || Some(press(KeyCode::F(1)));
        let (draws, text) = run_with(script.iter().cloned().chain([f1(), Some(ctrl_c())]).collect(), alert_board(), &mut seen);
        assert_eq!(draws, 7, "the first frame, the focus, four characters and the help");
        assert!(text.contains("╭ Ayuda ─") && text.lines().last().map(input_part).unwrap().starts_with(" AYUDA "), "{text}");
        let (_, text) = run_with(script.iter().cloned().chain([f1(), Some(press(KeyCode::Char('x'))), f1(), Some(ctrl_c())]).collect(), alert_board(), &mut seen);
        assert_eq!(text, typed, "F1 typed nothing, `x` under the help typed nothing, and F1 closed it");
    }

    fn prompted(session: &str, project: &str, ts: u64, text: Option<&str>) -> AgentEvent {
        let mut e = ev(session, Kind::Prompt, ts);
        e.project = Some(project.into());
        e.text = text.map(str::to_owned);
        e
    }

    fn nicks(board: &Board) -> Vec<(String, Option<String>)> {
        let mut all: Vec<_> = board.rows.iter().map(|r| (r.id.clone(), r.nick.clone())).collect();
        all.sort();
        all
    }

    #[test]
    fn a_hosted_mission_without_prompt_capture_needs_a_real_launch_match_not_just_the_same_folder() {
        use crate::persistence::MissionBrief;
        let mut board = Board::default();
        let mut host = hosted("launcher");
        host.started_ms = NOW - 2_000;
        host.title = "Asistente".into();
        board.mission_briefs = vec![MissionBrief {
            id: "abc123".into(), created_ms: NOW - 1_000, slug: "confirmaciones-agentes".into(), branch: "aether/confirmaciones-abc123".into(),
            worktree: host.cwd.clone(), objective: "Mejorar confirmaciones y encargos".into(), why: None,
        }];
        board.sync_hosted(vec![host.clone()], NOW);
        assert_eq!(board.rows[0].task.as_deref(), Some("Mejorar confirmaciones y encargos"));
        host.started_ms = NOW;
        board.sync_hosted(vec![host], NOW);
        assert_eq!(board.rows[0].task, None, "the title must not follow a different launch in the same folder");
    }

    #[test]
    fn handoff_nicknames_follow_the_recorded_objective_then_slug() {
        use crate::persistence::{Memory, MissionBrief};
        use std::sync::Arc;
        struct Missions(Arc<Memory>);
        impl chat::Engine for Missions {
            fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
            fn cancel(&self) {}
            fn live_memory(&self) -> Option<Arc<Memory>> { Some(self.0.clone()) }
        }
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        let (_, rx) = std::sync::mpsc::channel();
        let panel = Panel::new(Arc::new(Missions(memory.clone())), rx);
        let mut board = Board::default();
        let prompts = [
            ("a", r"Lee primero el handoff: C:\private\handoffs\abc123.md"),
            ("b", "Lee primero el handoff: /private/handoffs/def456.md"),
            ("c", "Ordenar panel"),
            ("d", "Lee primero el handoff: /private/handoffs/123456.md"),
        ];
        let events = prompts.iter().map(|(id, text)| prompted(id, "/repo", NOW, Some(text))).collect();
        board.sync(Some(feed(events, 1, Coverage::Live)), NOW);
        let fallback = board.rows.iter().find(|r| r.id == "d").unwrap().nick.clone();
        for (id, objective, slug) in [
            ("abc123", "Pulir filtros /private/customer", "unused"),
            ("def456", "", "reparar-chat"),
        ] {
            memory.mission_brief_save(&MissionBrief {
                id: id.into(), created_ms: NOW, slug: slug.into(), branch: String::new(),
                worktree: String::new(), objective: objective.into(), why: None,
            }).unwrap();
        }
        assert!(board.sync_missions(Some(&panel), NOW), "new labels need a redraw even when project groups are unchanged");
        let nick = |id: &str| board.rows.iter().find(|r| r.id == id).unwrap().nick.as_deref();
        assert_eq!(nick("a"), Some("pulir filtros"));
        assert_eq!(nick("b"), Some("reparar chat"));
        assert_eq!(nick("c"), Some("ordenar panel"));
        assert_eq!(nick("d"), fallback.as_deref());
        let task = |id: &str| board.rows.iter().find(|r| r.id == id).unwrap().task.as_deref();
        assert_eq!(task("a"), Some("Pulir filtros"));
        assert_eq!(task("b"), Some("reparar chat"));
        assert_eq!(task("c"), None, "a personal session uses only its nickname, never the full prompt");
        assert_eq!(task("d"), None, "a missing handoff must not be displayed as a task");
        assert_eq!(board.first_prompt("a"), Some(prompts[0].1));
        assert!(!board.sync_missions(Some(&panel), NOW), "unchanged briefs keep the screen stable");
    }

    /// panel-agentes-apodos S2, S4: the nickname is fixed by the first prompt with text and never changes after it.
    #[test]
    fn a_root_session_keeps_the_nickname_of_its_first_prompt_with_text() {
        let mut board = Board::default();
        let mut events = vec![prompted("a", "/work/one", NOW - 3_000, Some("Arregla los tests del login"))];
        board.sync(Some(feed(events.clone(), 1, Coverage::Live)), NOW);
        assert_eq!(nicks(&board), vec![("a".to_owned(), Some("arregla tests".to_owned()))]);
        events.push(prompted("a", "/work/one", NOW - 1_000, Some("ahora migrar database")));
        board.sync(Some(feed(events, 2, Coverage::Live)), NOW);
        assert_eq!(nicks(&board), vec![("a".to_owned(), Some("arregla tests".to_owned()))], "later prompts never rename it");
    }

    /// S5: no captured text, no nickname; one that appears later is taken then (and only then).
    #[test]
    fn a_session_without_captured_text_has_no_nickname_until_a_prompt_with_text_arrives() {
        let mut board = Board::default();
        let mut events = vec![prompted("a", "/work/one", NOW - 3_000, None)];
        board.sync(Some(feed(events.clone(), 1, Coverage::Live)), NOW);
        assert_eq!(nicks(&board), vec![("a".to_owned(), None)]);
        events.push(prompted("a", "/work/one", NOW - 1_000, Some("documentar api")));
        board.sync(Some(feed(events, 2, Coverage::Live)), NOW);
        assert_eq!(nicks(&board), vec![("a".to_owned(), Some("documentar api".to_owned()))]);
    }

    /// S4: the same goal in the same project and program gets `·2`; another project or program does not.
    #[test]
    fn the_same_goal_in_the_same_project_and_program_gets_a_numeric_suffix() {
        let mut board = Board::default();
        let mut other_program = prompted("c", "/work/one", NOW - 1_000, Some("Run the tests"));
        other_program.agent = Agent::Codex;
        let events = vec![
            prompted("a", "/work/one", NOW - 3_000, Some("Run the tests")),
            prompted("b", "/work/one", NOW - 2_000, Some("run the TESTS please")),
            other_program,
            prompted("d", "/work/two", NOW - 500, Some("Run the tests")),
        ];
        board.sync(Some(feed(events, 1, Coverage::Live)), NOW);
        let got = nicks(&board);
        let nick = |id: &str| got.iter().find(|(i, _)| i == id).unwrap().1.clone().unwrap();
        let mut same = [nick("a"), nick("b")];
        same.sort();
        assert_eq!(same, ["run tests".to_owned(), "run tests·2".to_owned()]);
        assert_eq!(nick("c"), "run tests");
        assert_eq!(nick("d"), "run tests");
        // A later rebuild changes nothing.
        let before = got.clone();
        board.rebuild(NOW + 1_000);
        assert_eq!(nicks(&board), before);
    }

    /// D4: a sub-agent keeps its role, never a nickname.
    #[test]
    fn a_sub_agent_row_gets_no_nickname() {
        let mut board = Board::default();
        let mut kid = prompted("kid", "/work/one", NOW - 1_000, Some("Explorar la caché"));
        kid.parent_session_id = Some("a".into());
        let events = vec![prompted("a", "/work/one", NOW - 3_000, Some("Arregla login")), kid];
        board.sync(Some(feed(events, 1, Coverage::Live)), NOW);
        let got = nicks(&board);
        assert_eq!(got.iter().find(|(i, _)| i == "a").unwrap().1.as_deref(), Some("arregla login"));
        assert_eq!(got.iter().find(|(i, _)| i == "kid").unwrap().1, None);
    }
}

/// Runs the loop over `events` and returns the last frame drawn (the events must end with Ctrl+C, which draws nothing).
fn last_screen(w: u16, h: u16, events: Vec<Event>) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop(&mut terminal, || Ok(Some(queue.pop_front().expect("loop read past the scripted events"))), || None, || {}).unwrap();
    screen(&terminal)
}

fn cursor_row(screen: &str) -> Vec<&str> {
    screen.lines().filter(|l| l.contains("❯ ") && ["auto", "claude", "openai", "deepseek", "agy", "opencode"].iter().any(|e| l.contains(e))).collect()
}

#[test]
fn m_opens_the_provider_modal_with_every_engine() {
    let text = last_screen(80, 24, vec![press(KeyCode::Char('m')), ctrl_c()]);
    for engine in ["auto", "claude", "openai", "deepseek", "agy", "opencode"] {
        assert!(text.contains(engine), "{text}");
    }
    assert!(text.contains("Disponibilidad no comprobada.") && !text.contains("deshabilitado"), "{text}");
    assert!(text.contains("Selección actual: no disponible en la terminal"), "{text}");
    assert!(!text.contains("Sin clave"), "{text}");
}

#[test]
fn colon_provider_enter_opens_the_same_modal() {
    let mut events = vec![press(KeyCode::Char(':'))];
    events.extend(chars("provider"));
    events.extend([press(KeyCode::Enter), ctrl_c()]);
    let text = last_screen(80, 24, events);
    assert!(text.contains("Proveedor") && text.contains("deepseek"), "{text}");
    let last = text.lines().last().map(input_part).unwrap();
    assert!(last.starts_with(" SELECTOR ") && last.contains("cerrar"), "{text}");
}

#[test]
fn other_commands_and_provider_with_arguments_do_not_open_the_modal() {
    for command in ["model x", "provider openai", "login openai"] {
        let mut events = vec![press(KeyCode::Char(':'))];
        events.extend(chars(command));
        events.extend([press(KeyCode::Enter), ctrl_c()]);
        let text = last_screen(80, 24, events);
        assert!(!text.contains("╭ Proveedor ─"), "{command}\n{text}");
    }
}

#[test]
fn j_and_k_move_the_cursor_and_clamp() {
    let mut events = vec![press(KeyCode::Char('m'))];
    events.extend(std::iter::repeat_with(|| press(KeyCode::Char('j'))).take(9));
    events.push(ctrl_c());
    let screen = last_screen(80, 24, events);
    assert_eq!(cursor_row(&screen).len(), 1, "{screen}");
    assert!(cursor_row(&screen)[0].contains("opencode"), "the cursor clamps on the last row\n{screen}");
    let down = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Down), press(KeyCode::Char('j')), ctrl_c()]);
    assert!(cursor_row(&down)[0].contains("openai"), "{down}");
    let up = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Up), press(KeyCode::Char('k')), ctrl_c()]);
    assert!(cursor_row(&up)[0].contains("auto"), "{up}");
}

#[test]
fn enter_shows_the_fixed_footer_and_keeps_the_modal_open() {
    let before = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Char('j')), ctrl_c()]);
    assert!(!before.contains(provider::CHOOSE_LATER));
    let after = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Char('j')), press(KeyCode::Enter), ctrl_c()]);
    assert!(after.contains(provider::CHOOSE_LATER), "{after}");
    assert!(cursor_row(&after)[0].contains("claude"), "nothing is chosen, the cursor stays\n{after}");
    // The footer is gone when the modal is reopened.
    let again = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Enter), press(KeyCode::Esc), press(KeyCode::Char('m')), ctrl_c()]);
    assert!(!again.contains(provider::CHOOSE_LATER), "{again}");
}

#[test]
fn esc_and_q_close_the_modal_and_ctrl_c_quits_from_it_with_a_second_press() {
    for close in [KeyCode::Esc, KeyCode::Char('q')] {
        let text = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(close), ctrl_c()]);
        assert!(!text.contains("╭ Proveedor ─") && text.contains("Radar"), "{text}");
    }
    // terminal-manager S7: under the modal the first Ctrl+C only arms the quit, the modal stays; the second quits.
    let armed = live_run(vec![Some(press(KeyCode::Char('m'))), None, Some(ctrl_c()), None, Some(scripted_quit())]);
    assert!(armed.contains("Selección actual"), "{armed}");
    assert_eq!(words(armed.lines().last().map(input_part).unwrap()), "SELECTOR Pulsa Ctrl+C otra vez para salir");
    live_run(vec![Some(press(KeyCode::Char('m'))), None, Some(ctrl_c()), None, Some(ctrl_c())]);
}

#[test]
fn the_modal_fits_the_narrow_terminals() {
    for (w, h) in [(80, 24), (40, 12)] {
        let text = last_screen(w, h, vec![press(KeyCode::Char('m')), press(KeyCode::Enter), ctrl_c()]);
        assert_eq!(text.lines().count(), usize::from(h));
        assert!(text.lines().all(|l| l.chars().count() == usize::from(w)));
        assert!(text.contains("claude") && text.contains("agy"), "{text}");
        assert!(text.lines().last().map(input_part).unwrap().starts_with(" SELECTOR "), "the input row keeps its modal badge\n{text}");
    }
}

/// S19: the look. Styles are read from the cells of a `TestBackend` buffer.
mod visual {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind};
    use ratatui::buffer::{Buffer, Cell};
    use ratatui::style::Color;

    const NOW: u64 = 10_000_000_000;
    const ROSE: Color = Color::Rgb(255, 46, 136);
    const TERRACOTTA: Color = Color::Rgb(244, 140, 95);
    const SELECTED: Color = theme::SELECTED_BG;

    fn session(agent: Agent, source: Option<&str>, id: &str, kind: Kind, age_ms: u64, project: &str) -> AgentEvent {
        let mut e = AgentEvent::new(agent, id, NOW - age_ms, kind);
        e.source = source.map(str::to_owned);
        e.project = Some(project.to_owned());
        e
    }

    /// One session per agent identity and per state, newest first (so the rose one is selected).
    fn fleet() -> Vec<AgentEvent> {
        let mut tool = session(Agent::Claude, None, "c", Kind::ToolStart, 2_000, "p-c");
        tool.tool = Some("Bash".into());
        tool.call_id = Some("t".into());
        vec![
            session(Agent::Claude, Some("gentle-shell"), "g", Kind::Prompt, 1_000, "p-rose"),
            tool,
            session(Agent::Codex, None, "x", Kind::PermissionRequest, 3_000, "p-x"),
            session(Agent::Agy, None, "a", Kind::Error, 4_000, "p-a"),
            session(Agent::Deepseek, None, "d", Kind::TurnEnd, 5_000, "p-deep"),
            session(Agent::Opencode, None, "o", Kind::Prompt, 6_000, "p-open"),
        ]
    }

    fn board_of(events: Vec<AgentEvent>) -> Board {
        let mut board = Board::default();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW);
        board
    }

    fn buffer(w: u16, h: u16, state: &State, board: &Board, picker: &Picker) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render_board_with(f, state, None, board.content(), picker)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn panels(w: u16, h: u16) -> layout::Panels {
        match layout(Rect::new(0, 0, w, h)) {
            Screen::Panels(p) => p,
            Screen::TooSmall(_) => panic!("too small"),
        }
    }

    /// The everyday state of a `w`×`h` screen showing `board` as the loop draws it: the radar as tall as its list
    /// (`sync_fit`, no quota reading), with the panels it puts on screen.
    fn fitted(w: u16, h: u16, board: &Board) -> (State, layout::Panels) {
        let mut state = State::default();
        sync_fit(&mut state, Rect::new(0, 0, w, h), board.content(), None);
        match screen_for(Rect::new(0, 0, w, h), &state) {
            Screen::Panels(p) => (state, p),
            Screen::TooSmall(_) => panic!("too small"),
        }
    }

    /// The cells of the first `needle` inside `area` (the needle must be made of one-cell characters).
    fn cells<'a>(buf: &'a Buffer, area: Rect, needle: &str) -> Vec<&'a Cell> {
        let n = needle.chars().count() as u16;
        for y in area.y..area.y + area.height {
            let row: Vec<&Cell> = (area.x..area.x + area.width).map(|x| &buf[(x, y)]).collect();
            let joined: String = row.iter().map(|c| c.symbol()).collect();
            if let Some(at) = joined.find(needle) {
                let start = joined[..at].chars().count();
                if row[start..start + usize::from(n)].iter().map(|c| c.symbol()).collect::<String>() == needle {
                    return row[start..start + usize::from(n)].to_vec();
                }
            }
        }
        panic!("{needle:?} not found in {area:?}");
    }

    fn assert_fg(cells: &[&Cell], color: Color, what: &str) {
        for c in cells {
            assert_eq!(c.fg, color, "{what}: {:?}", c.symbol());
        }
    }

    fn assert_bold(cells: &[&Cell], what: &str) {
        assert!(cells.iter().all(|c| c.modifier.contains(Modifier::BOLD)), "{what} is bold");
    }

    #[test]
    fn sessions_at_work_are_bold_in_the_brand_colour_with_their_icon_and_a_resting_one_is_quiet() {
        // The radar as tall as the six projects need, as the loop sizes it.
        let board = board_of(fleet());
        let (state, p) = fitted(260, 100, &board);
        let buf = buffer(260, 100, &state, &board, &Picker::default());
        // The icon sits right before the name, in the same colour. A session that is not idle is bright, whatever it
        // does: working, a tool open, waiting for a permission or ended in an error.
        let brand = [
            ("❀ gentle-shell", ROSE),
            ("✻ claude", TERRACOTTA),
            ("⬡ codex", Color::Rgb(66, 214, 166)),
            ("✦ agy", Color::Rgb(187, 150, 255)),
            ("ϟ opencode", Color::Rgb(122, 166, 255)),
        ];
        for (session, color) in brand {
            let session_cells = cells(&buf, p.radar, session);
            assert_fg(&session_cells, color, session);
            assert_bold(&session_cells, session);
        }
        // DeepSeek ended its turn: it rests. Its glyph keeps its colour; its name and what it does are quiet, not bold.
        assert_fg(&cells(&buf, p.radar, "◈"), Color::Rgb(77, 107, 254), "the resting glyph");
        let resting = cells(&buf, p.radar, " deepseek");
        assert_fg(&resting, theme::MUTED, "the resting name");
        assert!(resting.iter().all(|c| !c.modifier.contains(Modifier::BOLD)), "the resting name is not bold");
        assert_fg(&cells(&buf, p.radar, "en reposo"), theme::MUTED, "what it does");
    }

    #[test]
    fn the_selected_row_has_a_cyan_cursor_and_a_band_across_it_and_nothing_is_reversed() {
        let p = panels(260, 100);
        let buf = buffer(260, 100, &State::default(), &board_of(fleet()), &Picker::default());
        let marker = cells(&buf, p.radar, "❯ ");
        assert_eq!((marker[0].fg, marker[0].bg), (theme::CYAN, SELECTED));
        // S26 asked for a soft tint with no cuts: it covers the selected row, from its cursor to the cell after its
        // age, and stops there.
        let at = |x: u16, y: u16| buf[(x, y)].symbol().to_owned();
        let right = p.radar.x + p.radar.width - 1;
        let (mx, y) = (p.radar.y..p.radar.y + p.radar.height)
            .find_map(|y| (p.radar.x..right).find(|&x| at(x, y) == "❯" && at(x + 1, y) == " " && buf[(x, y)].fg == theme::CYAN).map(|x| (x, y)))
            .unwrap();
        let band: Vec<u16> = (p.radar.x + 1..right).filter(|&x| buf[(x, y)].bg == SELECTED).collect();
        let text: String = band.iter().map(|&x| at(x, y)).collect();
        assert_eq!(band.first(), Some(&mx), "the band starts at the cursor");
        assert!(band.windows(2).all(|pair| pair[1] == pair[0] + 1), "the band has no cuts: {band:?}");
        assert!(text.starts_with("❯ ● ❀ gentle-shell ") && text.ends_with("trabajando  <1m "), "from the cursor to one cell past the age: {text:?}");
        // Every other cell inside the radar keeps the canvas of the panels beside it.
        for row in p.radar.y + 1..p.radar.y + p.radar.height - 1 {
            for x in p.radar.x + 1..right {
                assert!(buf[(x, row)].bg == theme::CANVAS || (row == y && band.contains(&x)), "({x}, {row}) {:?}", buf[(x, row)].bg);
            }
        }
        assert!(buf.content().iter().all(|c| !c.modifier.contains(Modifier::REVERSED)), "no REVERSED anywhere");
    }

    #[test]
    fn the_whole_frame_sits_on_the_obsidian_canvas_and_the_two_bars_on_the_surface() {
        // S26: «Fondo ultra-oscuro obsidian (`Rgb(10, 12, 22)` y `Rgb(14, 16, 30)`)»: no cell keeps the terminal's own colours.
        for (w, h) in [(120, 40), (80, 40), (20, 5)] {
            let buf = buffer(w, h, &State::default(), &board_of(fleet()), &Picker::default());
            for y in 0..h {
                for x in 0..w {
                    // The cell after a two-cell glyph is its other half: it is never written, the glyph covers it.
                    if x > 0 && Line::from(buf[(x - 1, y)].symbol()).width() == 2 {
                        continue;
                    }
                    assert!(buf[(x, y)].bg != Color::Reset && buf[(x, y)].fg != Color::Reset, "{w}x{h} ({x},{y}) {:?}", buf[(x, y)].symbol());
                }
            }
        }
        let p = panels(120, 40);
        let buf = buffer(120, 40, &State::default(), &board_of(vec![]), &Picker::default());
        assert_eq!(buf[(p.radar.x + 1, p.radar.y + 2)].bg, theme::CANVAS, "the radar sits on the canvas, with or without sessions");
        assert_eq!(buf[(p.radar.x + 2, p.radar.y + 1)].fg, theme::MUTED, "what an empty radar says is quiet");
        for bar in [p.hud, p.input] {
            // Past the last pill of the bar there is only the surface (the key bar of the input row keeps whole keys only).
            assert_eq!(buf[(bar.x + bar.width - 2, bar.y)].bg, theme::SURFACE);
        }
    }

    #[test]
    fn the_header_wears_the_agent_colour_and_the_latest_message_line_is_highlighted() {
        let mut said = session(Agent::Codex, None, "x", Kind::Message, 20_000, "p");
        said.text = Some("todo listo".into());
        let board = board_of(vec![session(Agent::Codex, None, "x", Kind::Prompt, 30_000, "p"), said]);
        let p = panels(260, 30);
        let buf = buffer(260, 30, &State::default(), &board, &Picker::default());
        let name = cells(&buf, p.detail, "⬡ codex");
        assert_fg(&name, Color::Rgb(66, 214, 166), "the mascot and the name of the header");
        assert_bold(&name, "the name of the header");
        let message = cells(&buf, p.detail, "todo listo");
        assert_fg(&message, theme::CYAN, "latest message line");
        assert!(message.iter().all(|c| c.modifier == Modifier::BOLD && c.bg == theme::CANVAS), "latest line: only the intended emphasis, on the same ground");
    }

    #[test]
    fn the_last_message_is_drawn_with_the_markdown_colours_on_the_panels_own_background() {
        // S5: «quiero que el ultimo mensaje del agente se vea bonito, ahora mismo solo se ve en blanco, sin formato, diseño ni colores».
        let mut said = session(Agent::Codex, None, "x", Kind::Message, 20_000, "p");
        said.text = Some("# Hecho\n- cambié **tres** archivos\n- corre `cargo test`".into());
        let board = board_of(vec![session(Agent::Codex, None, "x", Kind::Prompt, 30_000, "p"), said]);
        let p = panels(260, 30);
        let buf = buffer(260, 30, &State::default(), &board, &Picker::default());
        let heading = cells(&buf, p.detail, "Hecho");
        assert_fg(&heading, theme::LAVENDER, "a heading wears the colour of its level");
        assert_bold(&heading, "heading");
        assert_fg(&cells(&buf, p.detail, "•"), theme::LAVENDER, "a bullet wears the colour of its depth");
        let strong = cells(&buf, p.detail, "tres");
        assert_fg(&strong, chat::STRONG, "bold keeps the chat's emphasis colour");
        assert_bold(&strong, "what the agent stressed");
        let chip = cells(&buf, p.detail, "cargo test");
        assert!(chip.iter().all(|c| c.fg == Color::Rgb(137, 221, 255) && c.bg == Color::Rgb(28, 33, 62)), "inline code is a cyan chip");
        // Marks are drawn, never shown raw. Only the title band and code chip leave the panel's ground.
        let text: String = (0..inner(p.detail).height).map(|row| row_text(&buf, p.detail, row)).collect::<Vec<_>>().join("\n");
        assert!(!text.contains('#') && !text.contains("**") && !text.contains('`'), "{text}");
        let window = detail::plan(detail::inner(p.detail)).windows[3];
        let i = Rect::new(window.x, window.y + 1, window.width, window.height - 1); // under its title row
        let title = cells(&buf, i, "Hecho");
        assert_fg(&title, theme::LAVENDER, "the message is the one inside the Mensaje window");
        for y in i.y..i.y + i.height {
            for x in i.x..i.x + i.width {
                let cell = &buf[(x, y)];
                let expected = if title.iter().any(|c| std::ptr::eq(*c, cell)) { theme::PILL_BG }
                    else if chip.iter().any(|c| std::ptr::eq(*c, cell)) { Color::Rgb(28, 33, 62) }
                    else { theme::CANVAS };
                assert_eq!(cell.bg, expected, "({x},{y}) {:?} sits on the expected surface", cell.symbol());
            }
        }
    }

    #[test]
    fn a_placeholder_in_place_of_the_message_stays_muted() {
        let board = board_of(vec![session(Agent::Codex, None, "x", Kind::Prompt, 30_000, "p")]);
        let buf = buffer(260, 30, &State::default(), &board, &Picker::default());
        assert_fg(&cells(&buf, panels(260, 30).detail, "sin mensajes del agente"), theme::MUTED, "placeholder");
    }

    #[test]
    fn every_block_is_rounded_and_the_panel_in_use_wears_the_halo() {
        // S26: «Bordes sutiles en reposo (`Rgb(48, 54, 74)` …), pero con halo de foco activo (… lavanda etéreo … o cian
        // brillante …)». Navigation moves in the radar (cyan); the input writes to AETHER (lavender); under the modal
        // every panel rests.
        let typing = {
            let mut state = State::default();
            state.focus = Focus::Input;
            state
        };
        let rest = (theme::BORDER, theme::NEUTRAL);
        let cyan = (theme::CYAN, theme::CYAN);
        let lavender = (chat::ink(theme::FOCUS), chat::ink(theme::FOCUS));
        for (state, radar, aether) in [(State::default(), cyan, rest), (typing, rest, lavender)] {
            // While typing, the chat layout is on screen (T20c): AETHER is the tall column.
            let p = match layout::layout_for(Rect::new(0, 0, 120, 40), chatting(&state)) {
                Screen::Panels(p) => p,
                other => panic!("{other:?}"),
            };
            let buf = buffer(120, 40, &state, &board_of(vec![]), &Picker::default());
            for (title, area, (border, name)) in [("Radar", p.radar, radar), ("Cuotas", p.quota, rest), ("Detalle", p.detail, rest), ("✦ AETHER", p.aether, aether)] {
                let (r, b) = (area.x + area.width - 1, area.y + area.height - 1);
                for ((x, y), symbol) in [((area.x, area.y), "╭"), ((r, area.y), "╮"), ((area.x, b), "╰"), ((r, b), "╯")] {
                    assert_eq!(buf[(x, y)].symbol(), symbol, "{title} corner");
                    assert_eq!(buf[(x, y)].fg, border, "{title} border colour in {:?}", state.focus);
                }
                let t = cells(&buf, Rect::new(area.x, area.y, area.width, 1), title);
                assert_fg(&t, name, title);
                assert_bold(&t, title);
            }
            let corners = ["┌", "┐", "└", "┘"];
            assert!(buf.content().iter().all(|c| !corners.contains(&c.symbol())), "no square corners");
        }
        // Under the modal no panel has the halo: they all rest, dimmed, and the window alone is bright.
        let mut modal = State::default();
        modal.modal = Some(Modal::Provider);
        let p = panels(120, 40);
        let buf = buffer(120, 40, &modal, &board_of(vec![]), &Picker::default());
        // A corner of each panel that the centred window does not cover: the top of the upper band, the bottom of the lower one.
        for (x, y) in [(p.radar.x, p.radar.y), (p.quota.x + p.quota.width - 1, p.quota.y), (p.detail.x, p.detail.y + p.detail.height - 1), (p.aether.x, p.aether.y + p.aether.height - 1)] {
            assert_eq!(buf[(x, y)].fg, theme::mix(theme::BORDER, theme::CANVAS, 0.62), "a resting border, dimmed, at ({x},{y})");
        }
    }

    #[test]
    fn the_provider_modal_is_rounded_with_the_lavender_halo_and_a_bold_title() {
        let mut state = State::default();
        state.handle(KeyEvent::from(KeyCode::Char('m')));
        let p = panels(120, 40);
        let top = p.hud.y + p.hud.height;
        let body = Rect::new(p.hud.x, top, p.hud.width, p.input.y - top);
        let area = provider::modal_area(body, &Picker::default());
        let buf = buffer(120, 40, &state, &board_of(vec![]), &Picker::default());
        assert_eq!(buf[(area.x, area.y)].symbol(), "╭");
        assert_eq!(buf[(area.x + area.width - 1, area.y)].symbol(), "╮");
        assert_eq!(buf[(area.x, area.y + area.height - 1)].symbol(), "╰");
        assert_eq!(buf[(area.x + area.width - 1, area.y + area.height - 1)].symbol(), "╯");
        assert_eq!(buf[(area.x, area.y)].fg, theme::FOCUS);
        let t = cells(&buf, area, "Proveedor");
        assert_fg(&t, theme::FOCUS, "title");
        assert_bold(&t, "title");
    }

    #[test]
    fn the_shortcut_bar_has_a_mode_badge_and_its_keys_in_caps() {
        // S26: «badge visual `[NORMAL]`» and «teclas resaltadas en mini-cajas»; terminal-manager S10: the keys are the
        // radar's bar of the shortcut table, the most useful first.
        let p = panels(180, 30);
        let buf = buffer(180, 30, &State::default(), &board_of(vec![]), &Picker::default());
        let row: String = bar_row(&buf, 180, p.input.y);
        assert_eq!(words(&row), "NORMAL i escribir o abrir n nueva d quitar f filtrar ? ayuda q salir");
        let badge = cells(&buf, p.input, "NORMAL");
        assert!(badge.iter().all(|c| c.fg == theme::CANVAS && c.bg == theme::CYAN), "a solid badge");
        assert_bold(&badge, "badge");
        for (key, word) in [("i", "escribir"), ("o", "abrir"), ("n", "nueva"), ("d", "quitar"), ("f", "filtrar"), ("?", "ayuda"), ("q", "salir")] {
            let cap = format!(" {key}  {word}");
            let at = row[..row.find(&cap).unwrap_or_else(|| panic!("{cap:?} in {row:?}"))].chars().count() as u16;
            // The cap is three cells on the pill background, its key bright and bold.
            for x in at..at + 3 {
                assert_eq!(buf[(x, p.input.y)].bg, theme::PILL_BG, "{key} cap at {x}");
            }
            assert_eq!(buf[(at + 1, p.input.y)].fg, theme::CYAN, "{key}");
            assert!(buf[(at + 1, p.input.y)].modifier.contains(Modifier::BOLD), "{key}");
            // The word after the key is quiet, on the bar itself.
            let first = &buf[(at + 4, p.input.y)];
            assert_eq!((first.fg, first.bg), (theme::MUTED, theme::SURFACE), "{word}");
        }
    }

    #[test]
    fn a_terminal_too_narrow_for_the_whole_shortcut_row_keeps_the_first_keys_whole() {
        // terminal-manager S10: «Clip gracefully on narrow screens». The keys keep their order, the row never wraps onto
        // the panels, and a key that does not fit is not drawn at all rather than cut in the middle of its word.
        for (w, kept) in [
            (100, "NORMAL i escribir o abrir n nueva d quitar f filtrar ? ayuda q salir"),
            (60, "NORMAL i escribir o abrir n nueva d quitar"),
            (40, "NORMAL i escribir o abrir"),
            (22, "NORMAL i escribir"),
        ] {
            let p = panels(w, 30);
            let buf = buffer(w, 30, &State::default(), &board_of(vec![]), &Picker::default());
            let row: String = bar_row(&buf, w, p.input.y);
            assert_eq!(words(&row), kept, "{w}: {row:?}");
            assert_eq!(p.input.height, 1, "{w}: the row stays one row");
        }
    }

    #[test]
    fn the_key_bar_follows_the_context_of_the_input_row() {
        // terminal-manager S10: «showing the most useful keys for the CURRENT context».
        let row = |state: &State, w: u16| {
            let p = panels(w, 30);
            let buf = buffer(w, 30, state, &board_of(vec![]), &Picker::default());
            bar_row(&buf, w, p.input.y)
        };
        // Typing: the draft at the left, the keys of the input at the right end of the row.
        let mut typing = State::default();
        typing.handle(KeyEvent::from(KeyCode::Char('i')));
        typing.paste("hola");
        let text = row(&typing, 160);
        assert!(text.starts_with(" INPUT  ❯ hola "), "{text:?}");
        assert!(words(&text).ends_with("hola Enter envía Esc radar F1 ayuda"), "{text:?}");
        assert!(text.ends_with("F1  ayuda"), "flush with the right edge: {text:?}");
        // The empty input: the placeholder, then the keys.
        let mut empty = State::default();
        empty.handle(KeyEvent::from(KeyCode::Char('i')));
        assert_eq!(words(&row(&empty, 160)), "INPUT ❯ escribe a AETHER Enter envía Esc radar F1 ayuda");
        // A draft long enough to need the room takes it: the keys give way first, the end of the list first (the bar is
        // the 96 cells of AETHER's column at 160 columns, wide enough for every key of every context).
        let mut long = State::default();
        long.handle(KeyEvent::from(KeyCode::Char('i')));
        long.paste(&"x".repeat(50));
        let text = row(&long, 160);
        assert!(words(&text).ends_with("x Enter envía Esc radar"), "{text:?}");
        long.paste(&"x".repeat(25));
        assert!(!row(&long, 160).contains("Enter"), "no room left");
        // A command with its suggestions, the history search, the help window and the picker have keys of their own.
        let mut command = State::default();
        command.handle(KeyEvent::from(KeyCode::Char('i')));
        command.paste("/pro");
        assert!(words(&row(&command, 160)).ends_with("↑ ↓ elegir Tab completar Enter ejecutar Esc ocultar F1 ayuda"), "{}", row(&command, 160));
        let mut search = State::default();
        search.handle(KeyEvent::from(KeyCode::Char('i')));
        search.handle(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert!(words(&row(&search, 160)).ends_with("Ctrl+R anterior Enter usar Esc salir"), "{}", row(&search, 160));
        let mut help = State::default();
        help.handle(KeyEvent::from(KeyCode::F(1)));
        assert_eq!(words(&row(&help, 160)), "AYUDA ↑ ↓ desplazar PgUp PgDn página Esc cerrar");
        // The secret entry offers nothing: every key there is the key's own.
        let mut secret = State::default();
        secret.handle(KeyEvent::from(KeyCode::Char('i')));
        secret.paste("/key deepseek");
        secret.handle(KeyEvent::from(KeyCode::Enter));
        assert_eq!(words(&row(&secret, 160)), "CLAVE clave de DeepSeek (oculta) ❯");
    }

    // ---- tui-constelacion S8, terminal-manager S10: the help window ----

    fn help_open() -> State {
        let mut state = State::default();
        assert_eq!(state.handle(KeyEvent::from(KeyCode::Char('?'))), Action::OpenHelp);
        state
    }

    #[test]
    fn the_help_floats_centred_with_the_lavender_halo_over_panels_at_rest_and_the_badge_says_ayuda() {
        let p = panels(140, 64);
        let body = modal_body(&p);
        let area = help::area(body);
        assert_eq!(area, Rect::new(body.x + (body.width - 104) / 2, body.y + 1, 104, body.height - 2), "centred in the body, one row free above and below");
        let board = board_of(fleet());
        let buf = buffer(140, 64, &help_open(), &board, &Picker::default());
        // The window: rounded, the lavender halo, a bold title, and how to close it on its bottom border, quietly.
        let (r, b) = (area.x + area.width - 1, area.y + area.height - 1);
        for ((x, y), symbol) in [((area.x, area.y), "╭"), ((r, area.y), "╮"), ((area.x, b), "╰"), ((r, b), "╯")] {
            assert_eq!((buf[(x, y)].symbol(), buf[(x, y)].fg), (symbol, theme::FOCUS), "corner at ({x},{y})");
        }
        let title = cells(&buf, Rect::new(area.x, area.y, area.width, 1), "Ayuda");
        assert_fg(&title, theme::FOCUS, "title");
        assert_bold(&title, "title");
        assert_fg(&cells(&buf, Rect::new(area.x, b, area.width, 1), "Esc, q o ? cierra · ↑ ↓ desplaza"), theme::MUTED, "the hint");
        assert_fg(&cells(&buf, Rect::new(area.x, b, area.width, 1), "↓ más"), theme::MUTED, "there is more below");
        assert!((area.y..=b).all(|y| (area.x..=r).all(|x| [theme::SURFACE, theme::PILL_BG].contains(&buf[(x, y)].bg))), "the lifted surface has only heading bands and key caps");
        // The headings in AETHER's hue, bold, on their own band.
        for heading in ["Leyenda del radar", "En cualquier sitio", "Radar"] {
            let cells = cells(&buf, area, heading);
            assert_fg(&cells, theme::LAVENDER, heading);
            assert_bold(&cells, heading);
            assert!(cells.iter().all(|cell| cell.bg == theme::PILL_BG), "{heading}: heading band");
        }
        // The samples of the legend wear the list's own styles: bright in the brand colour, quiet, amber, ruby.
        let working = cells(&buf, area, "✻ claude");
        assert_fg(&working, TERRACOTTA, "the session at work");
        assert_bold(&working, "the session at work");
        let resting = cells(&buf, area, " deepseek");
        assert_fg(&resting, theme::MUTED, "the resting session");
        assert!(resting.iter().all(|c| !c.modifier.contains(Modifier::BOLD)), "the resting session is not bold");
        assert_fg(&cells(&buf, area, "espera permiso"), theme::AMBER, "the permission wait");
        assert_fg(&cells(&buf, area, "con error"), theme::RUBY, "the error");
        let name = cells(&buf, Rect::new(area.x, area.y + 19, area.width, 1), "proyecto");
        assert_fg(&name, theme::NEUTRAL, "the folded project");
        assert_bold(&name, "the folded project");
        for what in ["una sesión que trabaja", "un proyecto plegado"] {
            assert_fg(&cells(&buf, area, what), theme::MUTED, what);
        }
        // A shortcut: its key bright and bold, what it does in readable quiet text.
        assert_fg(&cells(&buf, area, "abrir la terminal seleccionada en un panel"), theme::NEUTRAL, "what it does");
        let row = (area.y..area.y + area.height).find(|&y| (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect::<String>().contains("abrir la terminal seleccionada en un panel")).unwrap();
        let cap = cells(&buf, Rect::new(area.x, row, area.width, 1), "o");
        assert_fg(&cap, theme::CYAN, "its key");
        assert_bold(&cap, "its key");
        assert!(cap.iter().all(|cell| cell.bg == theme::PILL_BG), "shortcut key cap has its own ground");
        // Every panel rests: no halo on a border nor on a title, the radar included (a corner the window does not cover).
        for (title, (x, y)) in [
            ("Radar", (p.radar.x, p.radar.y)),
            ("Cuotas", (p.quota.x, p.quota.y + p.quota.height - 1)),
            ("Detalle", (p.detail.x, p.detail.y + p.detail.height - 1)),
            ("✦ AETHER", (p.aether.x + p.aether.width - 1, p.aether.y + p.aether.height - 1)),
        ] {
            assert!(!area.contains(Position::new(x, y)), "{title}");
            assert_eq!(buf[(x, y)].fg, theme::BORDER, "{title} border");
        }
        assert_fg(&cells(&buf, Rect::new(p.radar.x, p.radar.y, p.radar.width, 1), "Radar"), theme::NEUTRAL, "Radar");
        // The input row: the mode badge, solid lavender like the window's halo, and the keys of the window.
        let row: String = bar_row(&buf, 140, p.input.y);
        assert_eq!(words(&row), "AYUDA ↑ ↓ desplazar PgUp PgDn página Esc cerrar");
        let badge = cells(&buf, p.input, "AYUDA");
        assert!(badge.iter().all(|c| c.fg == theme::CANVAS && c.bg == theme::FOCUS), "a solid badge");
        assert_bold(&badge, "badge");
    }

    #[test]
    fn the_help_lists_every_shortcut_under_its_context_and_scrolls_to_the_last_one() {
        let p = panels(120, 40);
        let body = modal_body(&p);
        let area = help::area(body);
        let (max, page) = help::bounds(body);
        assert_eq!(page, usize::from(area.height) - 2);
        let mut state = help_open();
        state.help_bounds = (max, page);
        let mut seen = String::new();
        loop {
            let buf = buffer(120, 40, &state, &board_of(vec![]), &Picker::default());
            for y in area.y + 1..area.y + area.height - 1 {
                seen.push_str(&(area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect::<String>());
                seen.push('\n');
            }
            if state.handle(KeyEvent::from(KeyCode::PageDown)) == Action::None {
                let bottom: String = (area.x..area.x + area.width).map(|x| buf[(x, area.y + area.height - 1)].symbol()).collect();
                assert!(bottom.contains("↑ más") && !bottom.contains("↓ más"), "at the end: {bottom}");
                break;
            }
        }
        let flat = words(&seen);
        for shortcut in shortcuts::SHORTCUTS {
            assert!(flat.contains(&words(shortcut.keys)), "{shortcut:?}");
            // An explanation wraps in the window, so it is found word by word.
            assert!(words(shortcut.about).split(' ').all(|word| flat.contains(word)), "{shortcut:?}");
        }
        for context in help::contexts() {
            let mut chars = context.chars();
            let heading: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
            assert!(seen.contains(&heading), "{heading}");
        }
    }

    #[test]
    fn the_help_stays_inside_the_body_of_every_terminal_the_panels_fit_and_is_not_drawn_in_a_smaller_one() {
        for (w, h) in [(140, 44), (100, 32), (80, 24), (62, 11), (40, 12), (20, 6)] {
            let p = panels(w, h);
            let body = modal_body(&p);
            let area = help::area(body);
            assert_eq!(area.intersection(body), area, "{w}×{h}: {area:?} in {body:?}");
            let buf = buffer(w, h, &help_open(), &board_of(fleet()), &Picker::default());
            assert_eq!(buf[(area.x, area.y)].symbol(), "╭", "{w}×{h}");
            // Its first row is the heading of the legend (cut at the edge of a narrow window, never wrapped).
            let first: String = (area.x..area.x + area.width).map(|x| buf[(x, area.y + 1)].symbol()).collect();
            assert!(first.contains("Leyenda"), "{w}×{h}: {first:?}");
            let hud: String = (0..w).map(|x| buf[(x, p.hud.y)].symbol()).collect();
            assert!(hud.contains("AETHER"), "{w}×{h}: the telemetry bar is not covered");
        }
        // Too small for panels: the notice, and no window.
        for (w, h) in [(19, 6), (20, 5), (3, 1), (0, 0)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|f| render(f, &help_open(), None)).unwrap();
            assert!(!screen(&terminal).contains('╭'), "{w}×{h}");
        }
    }

    #[test]
    fn a_slash_command_is_drawn_with_its_badge_and_a_slash_prefix() {
        let mut state = State::default();
        state.handle(KeyEvent::from(KeyCode::Char('/')));
        state.paste("provider");
        let p = panels(120, 30);
        let buf = buffer(120, 30, &state, &board_of(vec![]), &Picker::default());
        let row: String = bar_row(&buf, 120, p.input.y);
        assert!(row.starts_with(" CMD  /provider"), "{row:?}");
        assert_eq!(buf[(bar_x(&buf, p.input.y) + 1, p.input.y)].bg, theme::AMBER, "the badge");
        assert_eq!(buf[(bar_x(&buf, p.input.y) + 6, p.input.y)].fg, theme::AMBER, "the prefix");
        assert_eq!(buf[(bar_x(&buf, p.input.y) + 7, p.input.y)].fg, theme::TEXT, "the typed text");
    }

    #[test]
    fn the_prompt_is_a_lavender_chevron_while_typing() {
        // S26: «Prompt chevron elegante `❯ ` con color acentuado».
        let mut state = State::default();
        state.handle(KeyEvent::from(KeyCode::Char('i')));
        state.paste("hola");
        let p = panels(120, 30);
        let buf = buffer(120, 30, &state, &board_of(vec![]), &Picker::default());
        let row: String = bar_row(&buf, 120, p.input.y);
        assert!(row.starts_with(" INPUT  ❯ hola"), "{row:?}");
        assert_eq!(buf[(bar_x(&buf, p.input.y) + 1, p.input.y)].bg, theme::LAVENDER, "the badge");
        assert_eq!(buf[(bar_x(&buf, p.input.y) + 8, p.input.y)].fg, theme::LAVENDER, "the chevron");
        assert!(buf[(bar_x(&buf, p.input.y) + 8, p.input.y)].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn wide_glyphs_never_push_a_panel_edge_out_of_place() {
        for (w, h) in [(120, 40), (80, 40), (40, 12)] {
            let p = panels(w, h);
            let buf = buffer(w, h, &State::default(), &board_of(fleet()), &Picker::default());
            for area in [p.radar, p.detail, p.aether] {
                for y in area.y..area.y + area.height {
                    let (first, last) = (y == area.y, y == area.y + area.height - 1);
                    let (l, r) = if first { ("╭", "╮") } else if last { ("╰", "╯") } else { ("│", "│") };
                    assert_eq!(buf[(area.x, y)].symbol(), l, "{w}x{h} left edge at y={y}");
                    assert_eq!(buf[(area.x + area.width - 1, y)].symbol(), r, "{w}x{h} right edge at y={y}");
                }
            }
        }
    }

    // ---- tui-remodel S1: the radar is an aligned list, every project a heading and every session a row (the cards, their mascots and the night sky are gone) ----

    fn inner(area: Rect) -> Rect {
        Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 2)
    }

    fn row_text(buf: &Buffer, area: Rect, row: u16) -> String {
        let i = inner(area);
        (i.x..i.x + i.width).map(|x| buf[(x, i.y + row)].symbol()).collect()
    }

    /// The bottom border of a panel, corner to corner.
    fn bottom_border(buf: &Buffer, area: Rect) -> String {
        (area.x..area.x + area.width).map(|x| buf[(x, area.y + area.height - 1)].symbol()).collect()
    }

    #[test]
    fn the_radar_is_a_list_on_the_canvas_and_a_session_is_a_row_that_says_what_it_does() {
        let board = board_of(vec![session(Agent::Claude, None, "c", Kind::Prompt, 1_000, "proj")]);
        let buf = buffer(120, 40, &State::default(), &board, &Picker::default());
        let area = panels(120, 40).radar;
        let i = inner(area);
        // The canvas of the panels beside it on every cell; only the band of the selected row is another background.
        assert!((i.y..i.y + i.height).all(|y| (i.x..i.x + i.width).all(|x| [theme::CANVAS, theme::SELECTED_BG].contains(&buf[(x, y)].bg))));
        // Nothing is drawn behind the rows: past the two the radar has, every cell is blank.
        assert!((2..i.height).all(|row| row_text(&buf, area, row).trim().is_empty()), "no star of a night sky is left");
        // The project name, then its session: the cursor, the state glyph, the brand glyph and the name, then what it
        // does and since when.
        assert!(row_text(&buf, area, 0).starts_with("   proj "), "{:?}", row_text(&buf, area, 0));
        let row = row_text(&buf, area, 1);
        assert!(row.starts_with(" ❯ ● ✻ claude ") && row.trim_end().ends_with("trabajando  <1m"), "{row:?}");
        let name = cells(&buf, area, "✻ claude");
        assert_fg(&name, TERRACOTTA, "the session");
        assert_bold(&name, "the session");
        assert_fg(&cells(&buf, area, "●"), theme::EMERALD, "the state glyph");
        assert_fg(&cells(&buf, area, "trabajando"), theme::EMERALD, "what it does, in the state's colour");
        // No card and no mascot: nothing of a frame or of a sprite inside the panel.
        let drawing = |symbol: &str| symbol.contains(|c: char| matches!(c, '╭' | '╰' | '│' | '▀' | '▄' | '█' | '\u{2800}'..='\u{28ff}'));
        assert!((i.y..i.y + i.height).all(|y| (i.x..i.x + i.width).all(|x| !drawing(buf[(x, y)].symbol()))));
        // The bottom border counts what is on the radar; the list fits, so nothing says there is more.
        assert!(bottom_border(&buf, area).starts_with("╰ 1 proyecto · 1 sesión ─"), "{:?}", bottom_border(&buf, area));
        assert!(!bottom_border(&buf, area).contains("más"));
    }

    #[test]
    fn the_detail_header_draws_the_mascot_of_the_selected_session_and_nothing_else_is_a_drawing() {
        // tui-constelacion S5: the mascot the cards drew is back, at the left of the detail header.
        let board = board_of(vec![session(Agent::Claude, None, "c", Kind::Prompt, 1_000, "proj")]);
        let buf = buffer(120, 40, &State::default(), &board, &Picker::default());
        let area = panels(120, 40).detail;
        assert!(row_text(&buf, area, 0).starts_with("⣴⣿⣠⡆    ⢰⣄⣿⣦  ✻ claude · modelo sin lectura"), "{:?}", row_text(&buf, area, 0));
        let i = inner(area);
        let crab = crate::tui::sprite::mascot("claude", None);
        assert_eq!(Some(buf[(i.x + 2, i.y)].fg), crab[0].spans[2].style.fg, "the claw keeps its highlight");
        let sprite = Rect::new(i.x, i.y, 12, 4);
        let drawing = |symbol: &str| symbol.contains(|c: char| matches!(c, '▀' | '▄' | '\u{2800}'..='\u{28ff}'));
        assert!((i.y..i.y + i.height).all(|y| (i.x..i.x + i.width).all(|x| sprite.contains(ratatui::layout::Position::new(x, y)) || !drawing(buf[(x, y)].symbol()))));
    }

    #[test]
    fn a_gentle_shell_session_is_a_rose_row_and_its_model_says_who_answers() {
        let mut event = session(Agent::Claude, Some("gentle-shell"), "g", Kind::Prompt, 1_000, "proj");
        event.model = Some("claude-opus-5-5".into());
        let board = board_of(vec![event]);
        // 140 columns: the 56 cells of the radar hold every column of the row whole (at 120 the model gives way first).
        let buf = buffer(140, 40, &State::default(), &board, &Picker::default());
        let area = panels(140, 40).radar;
        let row = row_text(&buf, area, 1);
        assert!(row.starts_with(" ❯ ● ❀ gentle-shell "), "{row:?}");
        assert_fg(&cells(&buf, area, "❀ gentle-shell"), ROSE, "the rose");
        // Its provider is not a second name on the row: the model column says whose model it runs, whole.
        assert!(row.contains("  claude-opus-5-5  ") && !row.contains('✻'), "{row:?}");
        assert_fg(&cells(&buf, area, "claude-opus-5-5"), theme::NEUTRAL, "the model, quiet on the band of the selected row");
    }

    #[test]
    fn every_agent_is_a_row_with_its_own_glyph_and_colour() {
        for (agent, name) in [(Agent::Codex, "codex"), (Agent::Agy, "agy"), (Agent::Deepseek, "deepseek"), (Agent::Opencode, "opencode")] {
            let board = board_of(vec![session(agent, None, "s", Kind::Prompt, 1_000, "proj")]);
            let buf = buffer(120, 40, &State::default(), &board, &Picker::default());
            let who = theme::identity(name);
            let named = format!("{} {name}", who.icon);
            assert_fg(&cells(&buf, panels(120, 40).radar, &named), who.color, name);
        }
    }

    #[test]
    fn the_whole_fleet_is_in_view_when_the_body_gives_its_list_room_and_what_needs_the_user_is_amber_or_ruby() {
        // tui-constelacion S3 asked for every project in view at 140×44; chat-libre-segundo-plano S3 («el radar ocupa
        // demasiado espacio… pero no tanto espacio como ahora») caps the radar at 3/10 of the body, so at 140×44 the six
        // projects (17 rows) scroll and the border says so, and the whole fleet is in view from 140×70. The fleet: six
        // projects, one session each (the preview's own fleet, with its sub-agents, is drawn by `preview.rs`). The radar
        // as tall as its list, as the loop sizes it (`sync_fit`).
        let board = board_of(fleet());
        let (state, p) = fitted(140, 44, &board);
        let buf = buffer(140, 44, &state, &board, &Picker::default());
        assert_eq!(p.radar.height, 12, "3/10 of the 42 body rows");
        assert!(bottom_border(&buf, p.radar).contains("↓ más"), "{:?}", bottom_border(&buf, p.radar));
        assert!(row_text(&buf, p.radar, 0).contains("p-rose"), "the list starts at the top");
        let (state, p) = fitted(140, 70, &board);
        let buf = buffer(140, 70, &state, &board, &Picker::default());
        let area = p.radar;
        let list: String = (0..inner(area).height).map(|row| row_text(&buf, area, row)).collect::<Vec<_>>().join("\n");
        for project in ["p-rose", "p-c", "p-x", "p-a", "p-deep", "p-open"] {
            assert!(list.contains(project), "{project}\n{list}");
        }
        for session in ["❀ gentle-shell", "✻ claude", "⬡ codex", "✦ agy", "◈ deepseek", "ϟ opencode"] {
            assert!(list.contains(session), "{session}\n{list}");
        }
        assert!(bottom_border(&buf, area).starts_with("╰ 6 proyectos · 6 sesiones ─") && !bottom_border(&buf, area).contains("más"), "{:?}", bottom_border(&buf, area));
        // Codex waits for a permission and Antigravity ended in an error: each says so with its glyph and its word, in
        // amber and in ruby, and nothing else on the radar wears those colours.
        assert_fg(&cells(&buf, area, "espera permiso"), theme::AMBER, "the wait");
        assert_fg(&cells(&buf, area, "con error"), theme::RUBY, "the error");
        assert_fg(&cells(&buf, area, "◆"), theme::AMBER, "the glyph of the wait");
        assert_fg(&cells(&buf, area, "✕"), theme::RUBY, "the glyph of the error");
        let i = inner(area);
        let accents = |colour: Color| (i.y..i.y + i.height).flat_map(|y| (i.x..i.x + i.width).map(move |x| (x, y))).filter(|&(x, y)| buf[(x, y)].fg == colour && buf[(x, y)].symbol() != " ").count();
        assert_eq!(accents(theme::AMBER), "◆esperapermiso".chars().count());
        assert_eq!(accents(theme::RUBY), "✕conerror".chars().count());
        // What works says so in emerald (Gentle Shell and OpenCode); the one that rests is quiet and says for how long.
        assert_eq!(accents(theme::EMERALD), 2 * "●trabajando".chars().count());
        assert_fg(&cells(&buf, area, "en reposo"), theme::MUTED, "the resting session");
    }

    #[test]
    fn stacked_80_columns_and_a_narrow_radar_keep_the_list() {
        let board = board_of(vec![session(Agent::Claude, None, "c", Kind::Prompt, 1_000, "proj")]);
        for (w, h) in [(80, 40), (60, 24)] {
            let buf = buffer(w, h, &State::default(), &board, &Picker::default());
            let area = panels(w, h).radar;
            assert!(row_text(&buf, area, 0).starts_with("   proj "), "{w}x{h}: {:?}", row_text(&buf, area, 0));
            assert!(row_text(&buf, area, 1).starts_with(" ❯ ● ✻ claude "), "{w}x{h}: {:?}", row_text(&buf, area, 1));
        }
    }

    #[test]
    fn the_radar_scrolls_its_list_to_keep_the_selection_visible_and_says_there_is_more() {
        let events = (0..6).map(|n| session(Agent::Claude, None, &format!("s{n}"), Kind::Prompt, 1_000 + n * 1_000, &format!("p{n}"))).collect();
        let mut board = board_of(events);
        // 40 columns: six projects of one session are taller than the panel.
        let area = panels(40, 30).radar;
        let on_screen = |board: &Board| {
            let buf = buffer(40, 30, &State::default(), board, &Picker::default());
            let rows: Vec<String> = (0..inner(area).height).map(|row| row_text(&buf, area, row)).collect();
            (rows, bottom_border(&buf, area))
        };
        let (rows, border) = on_screen(&board);
        assert!(rows.iter().any(|r| r.contains("❯ ")) && border.contains("↓ más") && !border.contains('↑'), "{rows:#?}\n{border}");
        for _ in 0..20 {
            board.act(&Action::Move(keys::Dir::Down), NOW);
        }
        let (rows, border) = on_screen(&board);
        assert!(rows.iter().any(|r| r.contains("❯ ")), "the selected session is on screen: {rows:#?}");
        assert!(border.contains("↑ más") && !border.contains('↓'), "{border}");
        assert!(border.starts_with("╰ 6 proyectos · 6 sesiones ─"), "{border}");
    }

    /// T16a (S22), T19a (S26): a stale observer adds its restart hint to the telemetry bar in bold amber; the matching
    /// build shows no warning at all.
    #[test]
    fn a_stale_observer_adds_an_amber_warning_to_the_status_row() {
        let facts = |build: &str| crate::observer::status_view::ObserverFacts { capture_enabled: true, write_failures: None, build: Some(build.to_owned()) };
        let drawn = |build: &str| {
            let hud = hud::hud_model("Observador conectado", &[], None, NOW).with_build(Some(&facts(build)), "own");
            let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
            terminal.draw(|f| render_board_with(f, &State::default(), Some(&hud), None, &Picker::default())).unwrap();
            terminal.backend().buffer().clone()
        };
        let hud_row = Rect::new(0, 0, 160, 1);
        let old = drawn("old");
        let warning = cells(&old, hud_row, hud::STALE_BUILD);
        assert_fg(&warning, theme::AMBER, "the restart hint");
        assert_bold(&warning, "the restart hint");
        // The observer is still connected: its pill stays, the warning is beside it.
        assert_fg(&cells(&old, hud_row, "● conectado"), theme::EMERALD, "chip");
        let own = drawn("own");
        let row: String = (0..160).map(|x| own[(x, 0)].symbol()).collect();
        assert!(!row.contains("otra versión") && !row.contains('⚠'), "{row:?}");
    }

    #[test]
    fn the_telemetry_bar_has_the_brand_a_status_pill_the_radar_counters_and_the_version() {
        // S26: «barra de telemetría estilo cabina aeroespacial», «`[ ● LIVE ]` con glifo nítido, indicador de
        // latencia/versión y un divisor sutil (`│` o `·`)». No latency is measured anywhere, so the version is shown.
        // The pill is now the reading half of a status chip (` Observador ` + ` ● conectado `), which says what is live.
        let hud = hud::hud_model("Observador conectado", &[], None, NOW);
        let board = board_of(fleet());
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|f| render_board_with(f, &State::default(), Some(&hud), board.content(), &Picker::default())).unwrap();
        let buf = terminal.backend().buffer();
        let bar = Rect::new(0, 0, 140, 1);
        let row: String = (0..140).map(|x| buf[(x, 0)].symbol()).collect();
        // tui-constelacion S2: the fleet is six sessions, three of them at work (Gentle Shell, Claude with a tool open,
        // OpenCode) and two that need the user (Codex waits for a permission, Antigravity ended in an error). A connected
        // observer is not named: the bar reads «en línea».
        assert_eq!(words(&row), format!("✦ AETHER │ 6 sesiones · 3 trabajando 2 avisos ● en línea {}", crate::version::VERSION));
        assert_fg(&cells(buf, bar, "✦ AETHER"), theme::LAVENDER, "brand");
        assert_fg(&cells(buf, bar, "│"), theme::FAINT, "divider");
        let sessions = cells(buf, bar, "6 sesiones");
        assert_fg(&sessions, theme::NEUTRAL, "the sessions");
        assert_bold(&sessions, "session count");
        let working = cells(buf, bar, " 3 ");
        assert!(working.iter().all(|c| c.fg == theme::EMERALD && c.bg == theme::tint(theme::EMERALD) && c.modifier.contains(Modifier::BOLD)), "working count gets the green pill");
        assert_fg(&cells(buf, bar, "trabajando"), theme::MUTED, "the working label stays quiet");
        let pill = cells(buf, bar, " 2 avisos ");
        assert!(pill.iter().all(|c| c.fg == theme::AMBER && c.bg == theme::tint(theme::AMBER)), "what needs the user is amber on its own tint");
        assert_fg(&cells(buf, bar, "●"), theme::EMERALD, "the one emerald dot");
        assert_fg(&cells(buf, bar, "en línea"), theme::MUTED, "the reading is quiet");
        // The version ends at the right edge, one cell in.
        assert_eq!(row.trim_end().chars().count(), 139, "{row:?}");
        for cell in &buf.content()[..140] {
            let expected = if working.iter().any(|c| std::ptr::eq(*c, cell)) { theme::tint(theme::EMERALD) }
                else if pill.iter().any(|c| std::ptr::eq(*c, cell)) { theme::tint(theme::AMBER) }
                else { theme::SURFACE };
            assert_eq!(cell.bg, expected, "one bar with only its two pills tinted");
        }
        // A folded project still counts what it hides.
        let mut folded = board_of(fleet());
        let ids = folded.ids.clone();
        for id in ids.iter().filter(|id| tree::is_header_id(id)) {
            folded.collapsed.insert(id.clone());
        }
        folded.rebuild(NOW);
        assert_eq!(folded.content().unwrap().stats, hud::Stats { sessions: 6, working: 3, alerts: 2, unread: 0 });
    }

    #[test]
    fn a_header_selected_shows_the_project_summary_in_the_detail() {
        let mut board = board_of(vec![session(Agent::Claude, None, "c", Kind::Prompt, 1_000, "proj")]);
        board.act(&Action::Move(keys::Dir::Up), NOW);
        let buf = buffer(120, 40, &State::default(), &board, &Picker::default());
        assert!(row_text(&buf, panels(120, 40).detail, 0).starts_with("proyecto: proj"));
    }

    #[test]
    fn the_detail_text_is_the_models_text() {
        let board = board_of(vec![session(Agent::Claude, None, "c", Kind::Prompt, 1_000, "proj")]);
        let c = board.content().unwrap();
        assert!(c.detail.iter().all(|l| !l.contains(|c: char| matches!(c, '▀' | '▄' | '\u{2800}'..='\u{28ff}'))), "the model text carries no sprite");
        let plain = panel_rows("Detalle", &Content { detail: c.detail.clone(), ..Content::default() }, 20);
        assert_eq!(plain.iter().map(|l| l.to_string()).collect::<Vec<_>>(), c.detail, "the detail rows are the model's text");
    }
}

#[test]
fn slash_provider_enter_opens_the_same_modal_from_navigation_and_from_the_chat_input() {
    // Navigation: `/` enters command mode, `provider`, Enter.
    let mut events = vec![press(KeyCode::Char('/'))];
    events.extend(chars("provider"));
    events.extend([press(KeyCode::Enter), ctrl_c()]);
    let from_navigation = last_screen(80, 24, events);
    assert!(from_navigation.contains("Proveedor") && from_navigation.contains("deepseek"), "{from_navigation}");
    assert!(from_navigation.lines().last().map(input_part).unwrap().starts_with(" SELECTOR "), "{from_navigation}");
    // Input focus: the typed line `/provider` is a command, not a chat message.
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/provider"));
    events.extend([press(KeyCode::Enter), ctrl_c()]);
    let from_input = last_screen(80, 24, events);
    assert!(from_input.contains("Proveedor") && from_input.contains("deepseek"), "{from_input}");
}

#[test]
fn a_line_that_merely_contains_slash_provider_is_not_a_command() {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("hola /provider"));
    events.extend([press(KeyCode::Enter), ctrl_c()]);
    let text = last_screen(80, 24, events);
    assert!(!text.contains("╭ Proveedor ─"), "{text}");
}

// ---------- helper dispatch: --observer-stop (S22) ----------

fn argv(items: &[&str]) -> Vec<std::ffi::OsString> {
    std::iter::once("aether-tui").chain(items.iter().copied()).map(Into::into).collect()
}

#[test]
fn the_stop_helper_is_dispatched_before_any_terminal_work() {
    // A usage error proves the flag reached the helper (2) without touching any real observer.
    assert_eq!(crate::dispatch_helper(&argv(&["--observer-stop", "--bogus"])), Some(2));
    assert_eq!(crate::dispatch_helper(&argv(&["--observer-stop", "--data-root", "relative"])), Some(2));
}

#[test]
fn the_stop_helper_reports_nothing_to_stop_for_a_root_without_an_observer() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("tui-stop-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let code = crate::dispatch_helper(&argv(&["--observer-stop", "--data-root", root.to_str().unwrap()]));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(code, Some(1));
}

#[test]
fn other_arguments_are_not_a_helper() {
    assert_eq!(crate::dispatch_helper(&argv(&[])), None);
    assert_eq!(crate::dispatch_helper(&argv(&["--observer-stopx"])), None);
}

// ---------- T20e (S27): the detail shows the files the selected session modified, briefly ----------

#[test]
fn the_detail_lists_the_files_of_the_selected_session_in_its_files_window() {
    use crate::model::{Agent, AgentEvent, Kind};
    const NOW: u64 = 10_000_000_000;
    let event = |kind: Kind, age: u64| {
        let mut e = AgentEvent::new(Agent::Claude, "s", NOW - age, kind);
        e.project = Some("proj".into());
        e
    };
    let edit = |age: u64, path: &str| {
        let mut e = event(Kind::ToolStart, age);
        e.tool = Some("Edit".into());
        e.detail = Some(path.into());
        e
    };
    let mut said = event(Kind::Message, 1_000);
    said.text = Some("listo".into());
    let events = vec![event(Kind::Prompt, 9_000), edit(8_000, "src/theme.rs (+4/-2)"), edit(7_000, "src/quota.rs"), said];
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), NOW);
    let names = |board: &Board| board.content().unwrap().session.as_ref().map(|s| s.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>());
    assert_eq!(names(&board).unwrap(), ["quota.rs", "theme.rs"]);
    let drawn = |board: &Board, w: u16, h: u16| {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
        screen(&terminal)
    };
    let text = drawn(&board, 120, 40);
    // From its title down (the open edits are named in the Actividad window above it too).
    let window = &text[text.find("3  Archivos").unwrap()..];
    let (count, newest, older) = (window.find("2 modificados").unwrap(), window.find("quota.rs").unwrap(), window.find("theme.rs").unwrap());
    assert!(count < newest && newest < older, "how many, then the newest first\n{text}");
    assert!(window.contains("+4 −2"), "the lines the event carried\n{text}");
    // A panel too short for the windows keeps the files on one row.
    assert!(drawn(&board, 80, 24).contains(" 3  Archivos    2 modificados · quota.rs, theme.rs"));
    // A project header has no files of its own.
    board.act(&Action::Move(keys::Dir::Up), NOW);
    assert_eq!(names(&board), None);
    assert!(!drawn(&board, 120, 40).contains("Archivos"));
}

// ---- T10b: `/key deepseek` in the loop ----------------------------------------------------------

use crate::tui::secret::tests::{FakeStore, MARKER};
use std::sync::Arc;

struct KeyDir(std::path::PathBuf);
impl Drop for KeyDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

pub(super) struct Silent;
impl crate::assistant::Provider for Silent {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "silent".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &crate::assistant::Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
        Ok(crate::assistant::ProviderReply { response: r#"{"say":"ok"}"#.into(), model: "silent".into(), usage: None })
    }
}

/// A panel over a fresh database with the fake credential store; the directory lives as long as the guard.
fn key_chat(store: &Arc<FakeStore>) -> (KeyDir, std::path::PathBuf, Panel) {
    key_chat_with(store, Arc::new(Silent))
}

fn key_chat_with(store: &Arc<FakeStore>, primary: Arc<dyn crate::assistant::Provider>) -> (KeyDir, std::path::PathBuf, Panel) {
    key_chat_keyed(store, primary, false)
}

/// `key_chat_with`, where DeepSeek's stored key is there (`keyed`) or not.
fn key_chat_keyed(store: &Arc<FakeStore>, primary: Arc<dyn crate::assistant::Provider>, keyed: bool) -> (KeyDir, std::path::PathBuf, Panel) {
    key_chat_reader(store, primary, Arc::new(move || keyed.then(|| "sk-synthetic".to_owned())))
}

/// `key_chat_keyed` with any DeepSeek key reader (a counting one, for the tests that watch the credential store).
fn key_chat_reader(store: &Arc<FakeStore>, primary: Arc<dyn crate::assistant::Provider>, key_reader: crate::assistant_deepseek::KeySource) -> (KeyDir, std::path::PathBuf, Panel) {
    use crate::model::{Agent, AgentEvent, Kind};
    let dir = KeyDir(std::env::temp_dir().join(format!("agent-radar-tui-key-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let db = dir.0.join(crate::persistence::DB_FILE);
    drop(crate::persistence::Memory::open(&db).unwrap());
    let events = Arc::new(crate::store::EventStore::new(8));
    events.push(AgentEvent::new(Agent::Claude, "s1", crate::collector::now_ms(), Kind::Prompt));
    let parts = assistant::Parts { store: events, usage: Arc::new(Vec::new), claude: Arc::new(crate::usage::ClaudeUsageStatus::default) };
    let chat = assistant::assemble(&db, parts, || assistant::Providers {
        primary,
        fallback: None,
        limits: crate::assistant::Limits::default(),
        key_reader,
    })
    .ok()
    .expect("assembles");
    (dir, db, Panel::open_with_keys(chat, Box::new(store.clone())))
}

/// Runs the loop over `events` with `panel`, then quits; returns the last frame drawn.
fn run_chat(panel: Panel, mut events: Vec<Event>) -> String {
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    screen(&terminal)
}

fn command(line: &str) -> Vec<Event> {
    let mut events = vec![press(KeyCode::Char('/'))];
    events.extend(chars(line));
    events.push(press(KeyCode::Enter));
    events
}

#[test]
fn key_deepseek_in_the_loop_stores_the_key_and_reports_it_without_ever_drawing_it() {
    let store = Arc::new(FakeStore::default());
    let (_dir, db, panel) = key_chat(&store);
    let mut events = command("key deepseek");
    events.push(Event::Paste(MARKER.to_owned()));
    events.push(press(KeyCode::Enter));
    let frame = run_chat(panel, events);
    assert!(frame.contains("Clave de DeepSeek guardada"), "the note is in the redraw of the Enter:\n{frame}");
    assert!(!frame.contains(MARKER), "{frame}");
    assert_eq!(store.saved().as_deref(), Some(MARKER));
    let audit = crate::persistence::Memory::open(&db).unwrap().audit_list(50);
    assert!(audit.iter().any(|e| e.action_kind == "deepseek_key" && e.payload == "set" && e.execution_status == "ok"));
    assert!(!format!("{audit:?}").contains(MARKER));
}

#[test]
fn escaping_the_secret_entry_in_the_loop_stores_nothing() {
    let store = Arc::new(FakeStore::default());
    let (_dir, db, panel) = key_chat(&store);
    let mut events = command("key deepseek");
    events.extend(chars(MARKER));
    events.push(press(KeyCode::Esc));
    let frame = run_chat(panel, events);
    assert!(!frame.contains(MARKER) && !frame.contains("guardada"), "{frame}");
    assert_eq!(store.saved(), None);
    assert!(crate::persistence::Memory::open(&db).unwrap().audit_list(50).iter().all(|e| e.action_kind != "deepseek_key"));
}

#[test]
fn key_with_another_name_is_refused_in_the_note() {
    let store = Arc::new(FakeStore::default());
    let (_dir, _db, panel) = key_chat(&store);
    let frame = run_chat(panel, command("key unknown"));
    assert!(aether_note(&frame).contains("/key deepseek"), "{frame}");
    assert_eq!(store.saved(), None);
}

#[test]
fn the_secret_bar_shows_the_prompt_and_bullets_never_the_characters() {
    let mut state = State::default();
    state.handle(key(KeyCode::Char('i'), KeyModifiers::NONE, KeyEventKind::Press));
    for c in "/key deepseek".chars() {
        state.handle(key(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Press));
    }
    assert_eq!(state.handle(key(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Press)), Action::SecretStart);
    for c in MARKER.chars() {
        state.handle(key(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Press));
        let text = screen(&drawn(120, 30, &state));
        assert!(!text.contains("sk-") && !text.contains("Marker"), "{text}");
    }
    let text = screen(&drawn(120, 30, &state));
    assert!(text.contains("DeepSeek") && text.contains(&"•".repeat(MARKER.len())), "{text}");
    assert_eq!(state.handle(key(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Press)), Action::LeaveInput);
    assert!(!screen(&drawn(120, 30, &state)).contains('•'));
}

#[test]
fn a_provider_command_in_the_loop_still_reports_in_the_note() {
    let store = Arc::new(FakeStore::default());
    let (_dir, _db, panel) = key_chat(&store);
    let frame = run_chat(panel, command("provider auto"));
    assert!(frame.contains("Proveedor: auto"), "{frame}");
    assert_eq!(store.saved(), None);
}

/// Like `run_chat`, counting how many times the loop asked for the DeepSeek balance to be re-read.
fn run_counting_refreshes(panel: Panel, mut events: Vec<Event>) -> usize {
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    let mut refreshes = 0;
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(panel), || refreshes += 1, || {}).unwrap();
    refreshes
}

#[test]
fn a_saved_key_refreshes_the_balance_once_and_a_failed_or_cancelled_one_never_does() {
    let submit = |key: &str| {
        let mut events = command("key deepseek");
        events.push(Event::Paste(key.to_owned()));
        events.push(press(KeyCode::Enter));
        events
    };
    let store = Arc::new(FakeStore::default());
    let (_d, _db, panel) = key_chat(&store);
    assert_eq!(run_counting_refreshes(panel, submit(MARKER)), 1, "saved");
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    assert_eq!(run_counting_refreshes(panel, submit("short")), 0, "rejected format");
    let (_d, _db, panel) = key_chat(&FakeStore::failing());
    assert_eq!(run_counting_refreshes(panel, submit(MARKER)), 0, "failed write");
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut cancelled = command("key deepseek");
    cancelled.extend(chars(MARKER));
    cancelled.push(press(KeyCode::Esc));
    assert_eq!(run_counting_refreshes(panel, cancelled), 0, "cancelled");
}

/// A provider whose turn lasts until `release` is set (it ignores the stop flag), so a turn is running while keys are sent.
struct Held(Arc<std::sync::atomic::AtomicBool>);
impl crate::assistant::Provider for Held {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "held".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &crate::assistant::Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
        let start = std::time::Instant::now();
        while !self.0.load(std::sync::atomic::Ordering::SeqCst) && start.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Ok(crate::assistant::ProviderReply { response: r#"{"say":"ok"}"#.into(), model: "held".into(), usage: None })
    }
}

#[test]
fn a_busy_enter_queues_the_message_into_the_history_and_up_takes_it_back_with_its_utf8_cursor() {
    // terminal-manager S14 (a busy Enter used to be refused and kept in the input): the line waits in the chat's queue,
    // is in the history like any accepted message, and Up on the empty input takes it back to be edited.
    for take_back in [false, true] {
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (_d, _db, panel) = key_chat_with(&Arc::new(FakeStore::default()), Arc::new(Held(release.clone())));
        let mut events = vec![press(KeyCode::Char('i'))];
        events.extend(chars("enviado ñ"));
        events.push(press(KeyCode::Enter));
        events.extend(chars("borrador é!"));
        events.push(press(KeyCode::Enter)); // a turn runs: queued, and in the history
        if take_back {
            events.extend([press(KeyCode::Up), press(KeyCode::Left), press(KeyCode::Char('X'))]);
        } else {
            events.extend(chars("otra"));
            events.extend([press(KeyCode::Up), press(KeyCode::Up)]);
        }
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        let mut queue: std::collections::VecDeque<_> = events.into();
        run_loop_chat(&mut terminal, one_at_a_time(|| {
            Ok(Some(queue.pop_front().unwrap_or_else(|| {
                release.store(true, std::sync::atomic::Ordering::SeqCst);
                ctrl_c()
            })))
        }), || None, |_| None, Some(panel), || {}, || {}).unwrap();
        let frame = screen(&terminal);
        let input = frame.lines().last().map(input_part).unwrap();
        if take_back {
            assert!(input.contains("borrador éX!"), "taken back, cursor kept before the multi-byte end: {frame}");
            assert!(!frame.contains("en cola"), "it left the queue: {frame}");
        } else {
            assert!(input.contains("enviado ñ"), "the history holds the queued message too, then the sent one: {frame}");
            assert!(frame.contains("en cola (1)") && frame.contains("› borrador é!"), "{frame}");
        }
    }
}

/// An engine that keeps what it is sent and answers at once; it holds a question until `question` (ms), and an
/// answer takes it, as `Aether::answer_pending` does.
struct Asker {
    said: std::sync::Mutex<Vec<String>>,
    question: std::sync::Mutex<Option<u64>>,
}
impl chat::Engine for Asker {
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
        self.said.lock().unwrap().push(text.to_owned());
        *self.question.lock().unwrap() = None;
        Ok(())
    }
    fn cancel(&self) {}
    fn question_expires(&self) -> Option<u64> {
        let now = crate::collector::now_ms();
        self.question.lock().unwrap().filter(|at| *at >= now)
    }
}

/// The loop over `script` with a chat whose engine announced a question expiring at `at` (and holds it when `held`):
/// the last frame and what the engine was sent.
fn asked_run(at: u64, held: bool, danger: bool, script: Vec<Option<Event>>) -> (String, Vec<String>) {
    let engine = Arc::new(Asker { said: Default::default(), question: std::sync::Mutex::new(held.then_some(at)) });
    let (tx, rx) = std::sync::mpsc::channel();
    let danger = if danger { vec!["borra archivos".to_owned()] } else { vec![] };
    tx.send(crate::aether::AetherEvent::Confirm { title: "Crear repo".into(), what: "crear el repo demo".into(), danger, parts: vec![], question: String::new(), expires_at: at }).unwrap();
    let panel = Panel::new(engine.clone(), rx);
    let script = [vec![Some(press(KeyCode::Char('i'))), None], script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let said = engine.said.lock().unwrap().clone();
    (screen(&terminal), said)
}

#[test]
fn y_on_the_empty_input_answers_an_open_question_through_the_loop_and_an_expired_one_takes_it_as_text() {
    // terminal-manager S14: «Tarjetas de confirmación legibles … atajos y/n».
    let later = crate::collector::now_ms() + 60_000;
    let (frame, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('y')))]);
    assert_eq!(said, ["sí"], "exactly as typing «sí» and Enter: {frame}");
    let (_, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('n')))]);
    assert_eq!(said, ["no"]);
    // Expired: the card says so, and `y` is a letter in the input; nothing is sent.
    let (frame, said) = asked_run(crate::collector::now_ms().saturating_sub(1), false, false, vec![Some(press(KeyCode::Char('y')))]);
    assert!(said.is_empty(), "{said:?}");
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ y") && frame.contains("la pregunta venció"), "{frame}");
    // Dangerous: `y` is typed (the phrase authorizes it), `n` still answers «no».
    let (frame, said) = asked_run(later, true, true, vec![Some(press(KeyCode::Char('y')))]);
    assert!(said.is_empty() && frame.lines().last().map(input_part).unwrap().contains("❯ y"), "{said:?}\n{frame}");
    let (_, said) = asked_run(later, true, true, vec![Some(press(KeyCode::Char('n')))]);
    assert_eq!(said, ["no"]);
    // An engine that holds no question (answered elsewhere): the letter is text.
    let (_, said) = asked_run(later, false, false, vec![Some(press(KeyCode::Char('y'))), None, Some(press(KeyCode::Enter))]);
    assert_eq!(said, ["y"], "typed, then sent as a message");
}

#[test]
fn the_bandejas_s_and_n_answer_aethers_question_as_y_and_n_do_and_a_dangerous_one_takes_only_n() {
    // bandeja S4: «pregunta de AETHER» answered from the sheet, through the chat's own answer.
    let later = crate::collector::now_ms() + 60_000;
    let bandeja = |key: char| vec![Some(press(KeyCode::Esc)), None, Some(press(KeyCode::Char('!'))), None, Some(press(KeyCode::Char(key))), None];
    let (frame, said) = asked_run(later, true, false, bandeja('s'));
    assert_eq!(said, ["sí"], "{frame}");
    assert!(frame.contains("Bandeja") && frame.contains("nada te espera"), "answered, nothing else waits\n{frame}");
    let (_, said) = asked_run(later, true, false, bandeja('n'));
    assert_eq!(said, ["no"]);
    let (frame, said) = asked_run(later, true, true, bandeja('s'));
    assert!(said.is_empty(), "the danger phrase is typed in the chat: {said:?}\n{frame}");
    let (_, said) = asked_run(later, true, true, bandeja('n'));
    assert_eq!(said, ["no"]);
}

// ---- chat-decision-selector S2: the selector's digits and clicks through the loop --------------------------------

/// The loop over `script` with a chat that received `events` (its engine holds a question until `held`), starting on
/// the radar: the last frame and what the engine was sent.
fn selector_run(events: Vec<crate::aether::AetherEvent>, held: Option<u64>, script: Vec<Option<Event>>) -> (String, Vec<String>) {
    let (terminal, said) = selector_terminal(events, held, script, (120, 30));
    (screen(&terminal), said)
}

/// `selector_run` on a screen of `size`, with the terminal itself: its buffer says which cell shows what, whatever
/// the width of a glyph.
fn selector_terminal(events: Vec<crate::aether::AetherEvent>, held: Option<u64>, script: Vec<Option<Event>>, size: (u16, u16)) -> (Terminal<TestBackend>, Vec<String>) {
    let engine = Arc::new(Asker { said: Default::default(), question: std::sync::Mutex::new(held) });
    let (tx, rx) = std::sync::mpsc::channel();
    for event in events {
        tx.send(event).unwrap();
    }
    let panel = Panel::new(engine.clone(), rx);
    let script = [vec![None], script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(size.0, size.1)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let said = engine.said.lock().unwrap().clone();
    (terminal, said)
}

/// The cell of the last frame where `needle` starts: the cells from it show its characters, one each.
fn shown_at(terminal: &Terminal<TestBackend>, needle: &str) -> (u16, u16) {
    let buf = terminal.backend().buffer();
    let wanted: Vec<String> = needle.chars().map(String::from).collect();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width.saturating_sub(wanted.len() as u16 - 1) {
            if wanted.iter().enumerate().all(|(i, symbol)| buf[(x + i as u16, y)].symbol() == symbol) {
                return (x, y);
            }
        }
    }
    panic!("{needle:?} not drawn:\n{}", screen(terminal));
}

/// The column and row where `needle` starts on `frame`.
fn frame_cell(frame: &str, needle: &str) -> (u16, u16) {
    frame.lines().enumerate().find_map(|(y, row)| row.find(needle).map(|at| (row[..at].chars().count() as u16, y as u16))).unwrap_or_else(|| panic!("{needle:?} not drawn:\n{frame}"))
}

fn left_press(at: (u16, u16)) -> Option<Event> {
    Some(Event::Mouse(crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), column: at.0, row: at.1, modifiers: KeyModifiers::NONE }))
}

#[test]
fn the_digits_of_an_open_card_answer_it_through_the_loop_and_only_1_authorizes_a_dangerous_one() {
    let later = crate::collector::now_ms() + 60_000;
    let (frame, said) = asked_run(later, true, false, vec![]);
    assert!(frame.contains(" 1  Sí    2  No    3  Otra respuesta") && said.is_empty(), "{frame}");
    let (_, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('1')))]);
    assert_eq!(said, ["sí"], "exactly as typing «sí» and Enter");
    let (_, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('2')))]);
    assert_eq!(said, ["no"]);
    // «Otra respuesta»: nothing is sent and nothing is typed; the card still waits.
    let (frame, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('3')))]);
    assert!(said.is_empty() && !frame.lines().last().map(input_part).unwrap().contains("❯ 3") && frame.contains("3  Otra respuesta"), "{said:?}\n{frame}");
    // With text typed the digit is text, and a digit with no button is text too.
    let (frame, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('a'))), Some(press(KeyCode::Char('1')))]);
    assert!(said.is_empty() && frame.lines().last().map(input_part).unwrap().contains("❯ a1"), "{said:?}\n{frame}");
    let (frame, said) = asked_run(later, true, false, vec![Some(press(KeyCode::Char('4')))]);
    assert!(said.is_empty() && frame.lines().last().map(input_part).unwrap().contains("❯ 4"), "{said:?}\n{frame}");
    // Dangerous: `1` («Autorizar») sends the card's phrase and types nothing; `y` is not a yes there; `2` says «no».
    let (frame, said) = asked_run(later, true, true, vec![Some(press(KeyCode::Char('1')))]);
    assert_eq!(said, [crate::assistant::policy::MAX_PHRASE], "{frame}");
    assert!(!frame.lines().last().map(input_part).unwrap().contains("❯ 1"), "{frame}");
    let (frame, said) = asked_run(later, true, true, vec![]);
    assert!(said.is_empty() && frame.contains(" 1  Autorizar    2  No"), "an open dangerous card sends nothing by itself: {said:?}\n{frame}");
    let (_, said) = asked_run(later, true, true, vec![Some(press(KeyCode::Char('y')))]);
    assert!(said.is_empty(), "`y` never authorizes a dangerous card: {said:?}");
    let (_, said) = asked_run(later, true, true, vec![Some(press(KeyCode::Char('2')))]);
    assert_eq!(said, ["no"]);
    // Expired, or no longer held by the engine: the digit is a character of the input.
    for (at, what) in [(crate::collector::now_ms().saturating_sub(1), "expired"), (later, "answered elsewhere")] {
        let (frame, said) = asked_run(at, false, false, vec![Some(press(KeyCode::Char('1')))]);
        assert!(said.is_empty() && frame.lines().last().map(input_part).unwrap().contains("❯ 1"), "{what}: {said:?}\n{frame}");
    }
}

#[test]
fn a_click_on_a_button_of_a_card_chooses_it_through_the_loop_and_a_click_beside_it_does_not() {
    let later = crate::collector::now_ms() + 60_000;
    let card = |danger: bool| {
        let danger = if danger { vec!["borra archivos".to_owned()] } else { vec![] };
        vec![crate::aether::AetherEvent::Confirm { title: "Crear repo".into(), what: "crear el repo demo".into(), danger, parts: vec![], question: String::new(), expires_at: later }]
    };
    // From the radar, with the input not focused: «whatever the focus».
    let (frame, said) = selector_run(card(false), Some(later), vec![]);
    assert!(said.is_empty(), "{said:?}");
    for (needle, sent) in [(" 1  Sí", vec!["sí"]), ("2  No", vec!["no"]), ("No   ", vec!["no"]), ("Otra respuesta", vec![]), ("Crear repo", vec![]), ("crear el repo demo", vec![])] {
        let (_, said) = selector_run(card(false), Some(later), vec![left_press(frame_cell(&frame, needle))]);
        assert_eq!(said, sent, "a click on {needle:?}");
    }
    // With the input focused the buttons are where that frame drew them.
    let focus = Some(press(KeyCode::Char('i')));
    let (frame, _) = selector_run(card(false), Some(later), vec![focus.clone()]);
    let (_, said) = selector_run(card(false), Some(later), vec![focus.clone(), None, left_press(frame_cell(&frame, "1  Sí"))]);
    assert_eq!(said, ["sí"]);
    // Dangerous: only a click on its first button authorizes it, by sending the phrase; one on the row that names the
    // phrase or on its danger sends nothing; «No» still cancels.
    let (frame, said) = selector_run(card(true), Some(later), vec![]);
    assert!(said.is_empty(), "{said:?}");
    let phrase = crate::assistant::policy::MAX_PHRASE;
    for (needle, sent) in [(" 1  Autorizar", vec![phrase]), ("Autorizar", vec![phrase]), ("AUTORIZO PELIGRO", vec![]), ("borra archivos", vec![]), ("2  No", vec!["no"])] {
        let (_, said) = selector_run(card(true), Some(later), vec![left_press(frame_cell(&frame, needle))]);
        assert_eq!(said, sent, "a click on {needle:?}");
    }
    // A card the engine no longer holds takes no click.
    let (frame, _) = selector_run(card(false), None, vec![]);
    assert!(frame.contains("crear el repo demo") && !frame.contains(" 1  Sí"), "a card nobody holds open has no buttons: {frame}");
}

/// Types `/integrations` and Enter, with a frame drawn after it.
fn open_integrations() -> Vec<Option<Event>> {
    let mut script = vec![Some(press(KeyCode::Char('i')))];
    script.extend("/integrations".chars().map(|c| Some(press(KeyCode::Char(c)))));
    script.extend([Some(press(KeyCode::Enter)), None]);
    script
}

#[test]
fn the_integrations_view_never_hides_a_question_that_still_takes_clicks_and_keys() {
    let later = crate::collector::now_ms() + 60_000;
    let card = vec![crate::aether::AetherEvent::Confirm { title: "Crear repo".into(), what: "crear el repo demo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: later }];
    let (frame, said) = selector_run(card.clone(), Some(later), open_integrations());
    assert!(said.is_empty(), "{said:?}");
    assert!(frame.contains(" 1  Sí") && frame.contains("crear el repo demo") && !frame.contains("INTEGRATIONS"), "{frame}");
    let answer = [open_integrations(), vec![left_press(frame_cell(&frame, "2  No"))]].concat();
    assert_eq!(selector_run(card, Some(later), answer).1, ["no"], "the card that is seen is the one that answers");
}

#[test]
fn what_the_integrations_view_covers_takes_no_click_and_its_keys_are_its_own_only_while_it_is_seen() {
    let events = || vec![
        crate::aether::AetherEvent::Say { text: "¿Cuál?".into(), is_final: true },
        crate::aether::AetherEvent::Options { options: vec!["Primera".into(), "Segunda".into()] },
    ];
    let (before, _) = selector_run(events(), None, vec![Some(press(KeyCode::Char('i'))), None]);
    let option = left_press(frame_cell(&before, "Segunda"));
    assert_eq!(selector_run(events(), None, vec![option.clone()]).1, ["Segunda"]);
    let (frame, said) = selector_run(events(), None, [open_integrations(), vec![option, Some(press(KeyCode::Char('2')))]].concat());
    assert!(said.is_empty() && frame.contains("INTEGRATIONS") && !frame.contains("Segunda"), "{said:?}\n{frame}");
    let (frame, _) = selector_run(events(), None, [open_integrations(), vec![Some(press(KeyCode::Esc))]].concat());
    assert!(frame.contains("Segunda") && !frame.contains("INTEGRATIONS"), "{frame}");
    // The inspector (F4) has no room beside this chat: it gives way to the view that takes the keys.
    let (frame, _) = selector_run(events(), None, vec![Some(press(KeyCode::F(4)))]);
    assert!(!frame.contains("Segunda"), "the inspector covers the chat on this screen: {frame}");
    let (frame, _) = selector_run(events(), None, [vec![Some(press(KeyCode::F(4)))], open_integrations()].concat());
    assert!(frame.contains("INTEGRATIONS"), "{frame}");
}

#[test]
fn an_option_of_the_models_is_sent_by_its_digit_or_a_click_and_shows_as_what_the_user_said() {
    let events = || vec![
        crate::aether::AetherEvent::Say { text: "¿Publico ya o espero a las pruebas?".into(), is_final: true },
        crate::aether::AetherEvent::Options { options: vec!["Publicar ahora".into(), "Esperar a las pruebas".into()] },
    ];
    let focus = Some(press(KeyCode::Char('i')));
    let (frame, said) = selector_run(events(), None, vec![focus.clone()]);
    assert!(frame.contains("─●─  1  Publicar ahora   ─●─  2  Esperar a las pruebas") && said.is_empty(), "{frame}");
    let (frame, said) = selector_run(events(), None, vec![focus.clone(), None, Some(press(KeyCode::Char('2')))]);
    assert_eq!(said, ["Esperar a las pruebas"]);
    let rows: Vec<_> = frame.lines().collect();
    assert!(rows.windows(3).any(|block| block[0].contains("▄▄▄")
        && block[1].contains("  Esperar a las pruebas  ") && block[2].contains("▀▀▀")),
        "the selected label appears in the user's bubble: {frame}");
    assert_eq!(frame.matches("Esperar a las pruebas").count(), 2, "{frame}");
    // With text typed, and for a digit with no button, the digit is text.
    let (frame, said) = selector_run(events(), None, vec![focus.clone(), None, Some(press(KeyCode::Char('3')))]);
    assert!(said.is_empty() && frame.lines().last().map(input_part).unwrap().contains("❯ 3"), "{said:?}\n{frame}");
    // From the radar the digit of a button on screen sends it too (keys rule 25), and one with no button sends nothing.
    let (frame, said) = selector_run(events(), None, vec![]);
    assert!(said.is_empty());
    let (_, said) = selector_run(events(), None, vec![None, Some(press(KeyCode::Char('1')))]);
    assert_eq!(said, ["Publicar ahora"]);
    let (_, said) = selector_run(events(), None, vec![None, Some(press(KeyCode::Char('3')))]);
    assert!(said.is_empty(), "{said:?}");
    // A click chooses, once: the answered selector takes no second one.
    let first = frame_cell(&frame, "1  Publicar ahora");
    let (after, said) = selector_run(events(), None, vec![left_press(first), None, None]);
    assert_eq!(said, ["Publicar ahora"]);
    let again = frame_cell(&after, "2  Esperar a las pruebas");
    let (_, said) = selector_run(events(), None, vec![left_press(first), None, None, left_press(again), None]);
    assert_eq!(said, ["Publicar ahora"], "a closed selector takes no click");
}

// ---- chat-suggested-replies: the suggestions and the ghost through the loop ----------------------------------------

#[test]
fn a_suggested_reply_is_the_ghost_of_the_empty_input_and_tab_or_a_click_only_fills_it() {
    let events = || vec![
        crate::aether::AetherEvent::Say { text: "Listo, quedó hecho.".into(), is_final: true },
        crate::aether::AetherEvent::Suggestions { suggestions: vec!["Agrega pruebas para ese caso".into(), "¿Qué falta para cerrarlo?".into()] },
    ];
    let focus = Some(press(KeyCode::Char('i')));
    // Shown under the answer, and the first one dimmed in the empty input with the key that copies it.
    let (frame, said) = selector_run(events(), None, vec![focus.clone()]);
    assert!(frame.contains("↳ Agrega pruebas para ese caso") && frame.contains("↳ ¿Qué falta para cerrarlo?"), "{frame}");
    let bar = frame.lines().last().map(input_part).unwrap();
    assert!(bar.contains("❯ Agrega pruebas para ese caso") && bar.contains("Tab la copia") && !bar.contains("escribe a AETHER"), "{bar}\n{frame}");
    assert!(said.is_empty());
    // Tab copies it into the input: a draft the user may edit; nothing is sent.
    let (frame, said) = selector_run(events(), None, vec![focus.clone(), None, Some(press(KeyCode::Tab)), None, None]);
    let bar = frame.lines().last().map(input_part).unwrap();
    assert!(bar.contains("❯ Agrega pruebas para ese caso") && !bar.contains("Tab la copia"), "{bar}\n{frame}");
    assert!(said.is_empty(), "Tab never sends: {said:?}");
    // Only the user's own Enter sends what the input holds.
    let (_, said) = selector_run(events(), None, vec![focus.clone(), None, Some(press(KeyCode::Tab)), None, Some(press(KeyCode::Enter)), None, None]);
    assert_eq!(said, ["Agrega pruebas para ese caso"]);
    // A click on the second one copies that one, from the radar too; nothing is sent.
    let frame = selector_run(events(), None, vec![]).0;
    let second = frame_cell(&frame, "↳ ¿Qué falta para cerrarlo?");
    let (frame, said) = selector_run(events(), None, vec![left_press(second), None, None]);
    let bar = frame.lines().last().map(input_part).unwrap();
    assert!(bar.contains("❯ ¿Qué falta para cerrarlo?") && !bar.contains("Tab la copia"), "{bar}\n{frame}");
    assert!(said.is_empty(), "a click never sends: {said:?}");
}

#[test]
fn a_click_on_a_button_sends_that_button_whatever_glyphs_the_labels_before_it_hold() {
    // A label of emoji joined by zero-width joiners is drawn narrower than its characters add up to: the cells of every
    // button after it must still be the cells it is drawn on, or a click on one button sends another.
    let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
    let events = || vec![
        crate::aether::AetherEvent::Say { text: "¿Borro o conservo?".into(), is_final: true },
        crate::aether::AetherEvent::Options { options: vec![format!("{family}{family} Borrar todo"), "Conservar".into()] },
    ];
    let (terminal, said) = selector_terminal(events(), None, vec![], (140, 40));
    assert!(said.is_empty(), "{said:?}");
    let (x, y) = shown_at(&terminal, "Conservar");
    let symbol = |column: u16| terminal.backend().buffer()[(column, y)].symbol().to_owned();
    assert_eq!((symbol(x - 8), symbol(x - 7), symbol(x - 3)), ("─".to_owned(), "●".to_owned(), "2".to_owned()), "its ringed planet and its digit head it\n{}", screen(&terminal));
    for (what, column) in [("its label", x), ("the end of its label", x + 8), ("its digit", x - 3), ("its planet", x - 7), ("its ring", x - 8)] {
        let (_, said) = selector_terminal(events(), None, vec![left_press((column, y))], (140, 40));
        assert_eq!(said, ["Conservar"], "a click on {what}");
    }
    // The cells between two buttons are no button, and the first one's own words send the first one.
    for column in [x - 9, x + 9] {
        let (_, said) = selector_terminal(events(), None, vec![left_press((column, y))], (140, 40));
        assert!(said.is_empty(), "a click beside it, at column {column}: {said:?}");
    }
    let (_, said) = selector_terminal(events(), None, vec![left_press(shown_at(&terminal, "Borrar todo"))], (140, 40));
    assert!(said.len() == 1 && said[0].ends_with(" Borrar todo"), "{said:?}");
}

#[test]
fn a_digit_chooses_only_a_button_the_last_frame_showed() {
    // A click only finds a button that is on screen; its digit follows the same rule (S2a, as the verifier's B2 settled
    // it). Scrolled out of view, the digit is typed text.
    let long = |last: Vec<crate::aether::AetherEvent>| -> Vec<crate::aether::AetherEvent> {
        (0..40).map(|i| crate::aether::AetherEvent::Say { text: format!("línea {i}"), is_final: true }).chain(last).collect()
    };
    let options = || long(vec![
        crate::aether::AetherEvent::Say { text: "¿Publico ya o espero?".into(), is_final: true },
        crate::aether::AetherEvent::Options { options: vec!["Publicar ahora".into(), "Esperar".into()] },
    ]);
    let ctrl = |code: KeyCode| Some(Event::Key(key(code, KeyModifiers::CONTROL, KeyEventKind::Press)));
    // Every event drawn, then the input focused; `top` scrolls to the oldest message, where the selector is not.
    let start: Vec<Option<Event>> = vec![None, None, None, Some(press(KeyCode::Char('i'))), None];
    let top = vec![ctrl(KeyCode::Home), None];
    let one = Some(press(KeyCode::Char('1')));
    let (frame, said) = selector_run(options(), None, [start.clone(), vec![one.clone()]].concat());
    assert_eq!(said, ["Publicar ahora"], "on screen, `1` chooses: {frame}");
    let (frame, said) = selector_run(options(), None, [start.clone(), top.clone(), vec![one.clone()]].concat());
    assert!(said.is_empty(), "out of view, `1` sends nothing: {said:?}\n{frame}");
    assert!(!frame.contains("─●─") && frame.contains("línea 0"), "the selector is scrolled out of view: {frame}");
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ 1"), "it is a character of the input: {frame}");
    // Back at the newest message, with the input emptied again, `1` chooses.
    let back = vec![None, Some(press(KeyCode::Backspace)), ctrl(KeyCode::End), None, one.clone()];
    let (frame, said) = selector_run(options(), None, [start.clone(), top.clone(), vec![one.clone()], back].concat());
    assert_eq!(said, ["Publicar ahora"], "{frame}");
    // A card follows the same rule for its digits; `y` answers it wherever the view is, as it always did.
    let later = crate::collector::now_ms() + 60_000;
    let card = || long(vec![crate::aether::AetherEvent::Confirm { title: "Crear repo".into(), what: "crear el repo demo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: later }]);
    let (frame, said) = selector_run(card(), Some(later), [start.clone(), top.clone(), vec![one.clone()]].concat());
    assert!(said.is_empty() && frame.lines().last().map(input_part).unwrap().contains("❯ 1"), "{said:?}\n{frame}");
    let (_, said) = selector_run(card(), Some(later), [start.clone(), top.clone(), vec![Some(press(KeyCode::Char('y')))]].concat());
    assert_eq!(said, ["sí"]);
    let (_, said) = selector_run(card(), Some(later), [start.clone(), vec![one.clone()]].concat());
    assert_eq!(said, ["sí"], "on screen, `1` answers the card");
}

#[test]
fn ctrl_c_cancels_the_turn_of_a_queued_message_that_started_after_a_cancelled_one() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Turn n runs until the n-th cancel.
    struct Turns {
        said: std::sync::Mutex<Vec<String>>,
        cancels: AtomicUsize,
        done: AtomicUsize,
    }
    impl chat::Engine for Turns {
        fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
            let n = {
                let mut said = self.said.lock().unwrap();
                said.push(text.to_owned());
                said.len()
            };
            let start = std::time::Instant::now();
            while self.cancels.load(Ordering::SeqCst) < n && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(2));
            }
            self.done.fetch_add(1, Ordering::SeqCst);
            Err("turno cancelado".into())
        }
        fn cancel(&self) {
            self.cancels.fetch_add(1, Ordering::SeqCst);
        }
    }
    let engine = Arc::new(Turns { said: Default::default(), cancels: AtomicUsize::new(0), done: AtomicUsize::new(0) });
    let (_events, rx) = std::sync::mpsc::channel();
    let ctrl = |c: char| Event::Key(key(KeyCode::Char(c), KeyModifiers::CONTROL, KeyEventKind::Press));
    let mut first: std::collections::VecDeque<Event> = [vec![press(KeyCode::Char('i'))], chars("uno"), vec![press(KeyCode::Enter)], chars("dos"), vec![press(KeyCode::Enter), ctrl('x')]].concat().into();
    let (seen, mut phase, mut ticks, mut cancels_when_second_ended) = (engine.clone(), 0, 0, None);
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, |wait: Duration| {
        if wait.is_zero() {
            return Ok(None);
        }
        if let Some(event) = first.pop_front() {
            return Ok(Some(event));
        }
        std::thread::sleep(Duration::from_millis(3));
        ticks += 1;
        assert!(ticks < 3_000, "the queued turn never ended");
        Ok(match phase {
            // The queued «dos» started once the cancelled «uno» ended: Ctrl+C on the empty input cancels it.
            0 if seen.said.lock().unwrap().len() == 2 => {
                phase = 1;
                Some(ctrl_c())
            }
            1 if seen.done.load(Ordering::SeqCst) == 2 => {
                cancels_when_second_ended = Some(seen.cancels.load(Ordering::SeqCst));
                phase = 2;
                None
            }
            2 => Some(scripted_quit()),
            _ => None,
        })
    }, || None, |_| None, Some(Panel::new(engine.clone(), rx)), || {}, || {}).unwrap();
    assert_eq!(*engine.said.lock().unwrap(), ["uno", "dos"]);
    assert_eq!(cancels_when_second_ended, Some(2), "Ctrl+X cancelled the first turn and Ctrl+C the queued one, not a quit");
    assert!(!screen(&terminal).contains("Pulsa Ctrl+C otra vez"), "{}", screen(&terminal));
}

#[test]
fn esc_dispatch_preserves_active_turn_to_completion_and_ctrl_x_explicitly_cancels() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    struct Synthetic {
        release: AtomicBool,
        cancels: AtomicUsize,
        events: std::sync::mpsc::Sender<crate::aether::AetherEvent>,
    }
    impl chat::Engine for Synthetic {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
            while !self.release.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            if self.cancels.load(Ordering::SeqCst) == 0 {
                self.events.send(crate::aether::AetherEvent::Say { text: "synthetic completed reply".into(), is_final: true }).unwrap();
            }
            Ok(())
        }
        fn cancel(&self) {
            self.cancels.fetch_add(1, Ordering::SeqCst);
            self.release.store(true, Ordering::SeqCst);
        }
    }
    for cancel in [false, true] {
        let (tx, rx) = std::sync::mpsc::channel();
        let engine = Arc::new(Synthetic { release: AtomicBool::new(false), cancels: AtomicUsize::new(0), events: tx });
        let panel = Panel::new(engine.clone(), rx);
        let mut events = vec![press(KeyCode::Char('i'))];
        events.extend(chars("hello"));
        events.push(press(KeyCode::Enter));
        events.extend(chars("draft ñ"));
        events.push(press(KeyCode::Esc));
        if cancel { events.push(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL))); }
        let mut queue: std::collections::VecDeque<_> = events.into();
        let mut ticks = 0;
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        run_loop_chat(&mut terminal, one_at_a_time(|| {
            if let Some(event) = queue.pop_front() { return Ok(Some(event)); }
            if ticks == 0 {
                assert_eq!(engine.cancels.load(Ordering::SeqCst), usize::from(cancel));
                if !cancel {
                    assert!(!engine.release.load(Ordering::SeqCst), "Esc left active work running");
                    engine.release.store(true, Ordering::SeqCst);
                }
            }
            ticks += 1;
            std::thread::sleep(std::time::Duration::from_millis(5));
            Ok(if ticks > 30 { Some(ctrl_c()) } else { None })
        }), || None, |_| None, Some(panel), || {}, || {}).unwrap();
        assert_eq!(engine.cancels.load(Ordering::SeqCst), usize::from(cancel), "finished turn was not cancelled on shutdown");
        let frame = screen(&terminal);
        assert!(frame.lines().last().map(input_part).unwrap().contains("NORMAL") && frame.lines().last().map(input_part).unwrap().contains("draft ñ"), "Radar focus and draft: {frame}");
        assert_eq!(frame.contains("synthetic completed reply"), !cancel, "{frame}");
    }
}

/// Starts a turn that stays running, opens the secret entry, sends `after`, and returns the last frame drawn before quitting.
fn frame_with_a_running_turn_after(after: &[KeyCode]) -> String {
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (_d, _db, panel) = key_chat_with(&Arc::new(FakeStore::default()), Arc::new(Held(release.clone())));
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("hola"));
    events.push(press(KeyCode::Enter)); // the turn starts and keeps running
    events.extend(chars("/key deepseek"));
    events.push(press(KeyCode::Enter)); // secret entry
    events.extend(after.iter().map(|c| press(*c)));
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| {
        Ok(Some(queue.pop_front().unwrap_or_else(|| {
            release.store(true, std::sync::atomic::Ordering::SeqCst); // everything was drawn: let the turn end
            ctrl_c()
        })))
    }), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    screen(&terminal)
}

#[test]
fn esc_in_secret_entry_wipes_only_the_entry_and_later_esc_keeps_the_turn() {
    let once = frame_with_a_running_turn_after(&[KeyCode::Esc]);
    assert!(!once.contains('•') && !once.contains("cancelando"), "the entry ended and the turn was not cancelled:\n{once}");
    assert!(once.contains("hola"), "the turn was sent (the second Esc below proves it still ran):\n{once}");
    let twice = frame_with_a_running_turn_after(&[KeyCode::Esc, KeyCode::Esc]);
    assert!(!twice.contains("cancelando"), "the second Esc leaves the turn running:\n{twice}");
}

// ---- T21a: the provider modal shows the real capabilities and Enter applies the row (S10, S11, S28) ----

fn engine_rows(db: &std::path::Path) -> (String, usize) {
    let memory = crate::persistence::Memory::open(db).unwrap();
    (memory.engine_settings().engine, memory.audit_list(50).iter().filter(|e| e.action_kind == "engine_settings").count())
}

/// The row of provider `label` in step 1: its name after its icon, then its columns.
fn row_of<'a>(frame: &'a str, label: &str) -> &'a str {
    frame.lines().find(|l| l.contains(&format!(" {label}  ")) && (l.contains('●') || l.contains('○') || l.contains('✕'))).unwrap_or_else(|| panic!("no {label} row in\n{frame}"))
}

/// `m`, then `down` presses of `j`, then Enter.
fn pick_row(down: usize) -> Vec<Event> {
    let mut events = vec![press(KeyCode::Char('m'))];
    events.extend(std::iter::repeat_with(|| press(KeyCode::Char('j'))).take(down));
    events.push(press(KeyCode::Enter));
    events
}

#[test]
fn the_modal_shows_the_real_capabilities_and_the_saved_engine_when_there_is_a_chat() {
    let (_dir, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let frame = run_chat(panel, vec![press(KeyCode::Char('m'))]);
    assert!(row_of(&frame, "auto").contains("✓ actual"), "{frame}");
    assert!(row_of(&frame, "deepseek").contains("Sin clave."), "{frame}");
    assert!(row_of(&frame, "agy").contains("CLI no encontrada."), "{frame}");
    for engine in ["claude", "openai"] {
        assert!(row_of(&frame, engine).contains("CLI no encontrada.") && !frame.contains("deshabilitado"), "{frame}");
    }
    assert!(!frame.contains("Selección actual: no disponible"), "the selection is known here\n{frame}");

    let (_dir, _db, panel) = key_chat_keyed(&Arc::new(FakeStore::default()), Arc::new(Silent), true);
    let frame = run_chat(panel, vec![press(KeyCode::Char('m'))]);
    assert!(row_of(&frame, "deepseek").contains("Disponible"), "{frame}");
    assert!(row_of(&frame, "auto").contains("Disponible"), "{frame}");
}

#[test]
fn the_slash_provider_command_opens_the_same_real_modal() {
    let (_dir, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let frame = run_chat(panel, command("provider"));
    assert!(row_of(&frame, "deepseek").contains("Sin clave."), "{frame}");
    assert!(row_of(&frame, "auto").contains("✓ actual"), "{frame}");
}

#[test]
fn enter_on_agy_then_its_default_model_and_on_deepseek_saves_one_audited_row_each_and_auto_saves_at_once() {
    // T9: Enter on a provider only opens its model step; the second Enter (on the default model) saves provider and model together.
    let (_dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    assert_eq!(engine_rows(&db), ("auto".into(), 0));
    let frame = run_chat(panel, pick_row(4));
    assert_eq!(engine_rows(&db), ("auto".into(), 0), "step 1 saves nothing\n{frame}");
    let mut events = pick_row(4);
    events.push(press(KeyCode::Enter));
    let (_dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let frame = run_chat(panel, events);
    assert_eq!(engine_rows(&db), ("agy".into(), 1));
    assert!(frame.contains("Proveedor: agy") && header_row(&frame).contains("agy · gemini-4-hydrogen-medium"), "the result is on screen in that redraw\n{frame}");

    let (_dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = pick_row(3);
    events.push(press(KeyCode::Enter));
    let frame = run_chat(panel, events);
    assert_eq!(engine_rows(&db), ("deepseek".into(), 1));
    assert!(header_row(&frame).contains("deepseek · deepseek-flash"), "{frame}");

    // From agy back to auto: a second change is a second audited row, and auto closes the picker at once.
    let (_dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = pick_row(4);
    events.push(press(KeyCode::Enter));
    events.extend([press(KeyCode::Char('m')), press(KeyCode::Enter)]);
    let frame = run_chat(panel, events);
    assert_eq!(engine_rows(&db), ("auto".into(), 2));
    assert!(frame.contains("Proveedor: auto") && !frame.contains("╭ Proveedor ─"), "{frame}");
}

#[test]
fn enter_on_claude_or_openai_then_a_model_saves_one_audited_row_and_the_header_follows_in_the_same_redraw() {
    for (down, engine, default) in [(1, "claude", "claude-sonnet-5-5"), (2, "openai", "default")] {
        let (_dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let mut events = pick_row(down);
        events.push(press(KeyCode::Enter));
        let frame = run_chat(panel, events);
        assert_eq!(engine_rows(&db), (engine.into(), 1), "row {down}");
        assert!(frame.contains(&format!("Proveedor: {engine}")), "the result is on screen in that redraw\n{frame}");
        assert!(header_row(&frame).contains(&format!("{engine} · {default}")), "{frame}");
    }
}

#[test]
fn without_a_chat_the_modal_keeps_the_unchecked_picker_and_enter_only_shows_the_footer() {
    let text = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Enter), ctrl_c()]);
    assert!(text.contains("Selección actual: no disponible en la terminal") && text.contains(provider::CHOOSE_LATER), "{text}");
    assert!(!text.contains("✓ actual") && !text.contains("Sin clave"), "{text}");
}

// ---- T21b: the command preview (S28) -----------------------------------------------------------------------------

/// The screen after typing `line` in the input of the chat layout (`i`, then the text), at `w`×`h`.
fn typed_screen(w: u16, h: u16, line: &str) -> String {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars(line));
    events.push(ctrl_c());
    last_screen(w, h, events)
}

const ABOUTS: [&str; 6] = ["abre el selector de proveedor", "guarda una API key con entrada oculta", "inicia sesión con OpenAI", "elige la mente de AETHER: proveedor y modelo", "elige el esfuerzo de pensamiento del modelo", "limpia el chat y oculta el radar"];

/// The rows inside the command popup of `text` (a 24-row screen), between its top border and the one right above the
/// input row.
fn popup_rows(text: &str) -> Vec<&str> {
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(rows.len(), 24);
    let top = rows.iter().position(|r| r.contains("Comandos")).expect(text);
    assert!(rows[top].contains('╭') && rows[23 - 1].contains('╰'), "framed, bottom border right above the input row:\n{text}");
    let inside = rows[top + 1..23 - 1].to_vec();
    assert!(inside.iter().all(|r| r.contains('│')), "{text}");
    inside
}

#[test]
fn a_bare_slash_draws_the_first_commands_just_above_the_input_bar_at_80x24_and_the_window_follows_the_choice() {
    let names: Vec<&str> = crate::tui::commands::COMMANDS.iter().map(|c| c.name).collect();
    let text = typed_screen(80, 24, "/");
    let inside = popup_rows(&text);
    assert!(inside.len() >= 3 && inside.len() < names.len(), "as many rows as fit, not the whole table:\n{text}");
    for (row, name) in inside.iter().zip(&names) {
        assert!(row.contains(&format!("/{name} ")), "the table from its first row, in order: /{name}\n{text}");
    }
    assert!(inside[0].contains('❯') && inside[0].contains("/provider"), "the first one is chosen:\n{text}");
    assert!(text.contains(ABOUTS[0]), "with what it does:\n{text}");
    let input = text.lines().last().map(input_part).unwrap();
    assert!(input.starts_with(" CMD ") && !input.contains("Comandos"), "{input}");
    // Down to the last entry: the window follows the cursor, so `/clear` is in view on the bottom row, chosen, under the
    // rows that come right before it in the table.
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/"));
    events.extend(std::iter::repeat_with(|| press(KeyCode::Down)).take(names.len()));
    events.push(ctrl_c());
    let text = last_screen(80, 24, events);
    let scrolled = popup_rows(&text);
    assert_eq!(scrolled.len(), inside.len(), "the popup keeps its height:\n{text}");
    let last = scrolled.last().unwrap();
    assert!(last.contains('❯') && last.contains("/clear") && last.contains(ABOUTS[5]), "the last one is in view and chosen:\n{text}");
    for (row, name) in scrolled.iter().zip(&names[names.len() - scrolled.len()..]) {
        assert!(row.contains(&format!("/{name} ")), "the table's last rows, in order: /{name}\n{text}");
    }
    assert!(!text.contains("/provider "), "the first rows scrolled out:\n{text}");
}

#[test]
fn slash_popup_shares_the_composers_left_edge_and_ends_above_it() {
    use interface::Interface::{Classic, Rail};

    let mut state = State::default();
    for event in [KeyCode::Char('i'), KeyCode::Char('/')] {
        state.handle(KeyEvent::new(event, KeyModifiers::NONE));
    }
    for (mode, w, h, x, composer_y) in [
        (Classic, 120, 30, BAR_X, 29),
        (Classic, 80, 24, 0, 23),
        (Rail, 120, 30, 28, 25),
        (Rail, 140, 30, 28, 25),
    ] {
        interface::set(mode);
        let terminal = drawn(w, h, &state);
        interface::set(Classic);
        let buf = terminal.backend().buffer();
        let bottom = composer_y - 1;
        let top = bottom - 7; // Six suggestions plus the two border rows.
        let title: String = (x..x + 12).map(|col| buf[(col, top)].symbol()).collect();
        assert!(title.starts_with("╭ Comandos"), "{mode:?} {w}x{h}, expected popup at ({x}, {top}):\n{}", screen(&terminal));
        assert_eq!(buf[(x, bottom)].symbol(), "╰", "{mode:?} {w}x{h}");
        if mode == Rail {
            assert_eq!(buf[(x, composer_y)].symbol(), "╭", "the composer's top border stays visible");
        }
    }
}

#[test]
fn the_same_popup_opens_in_command_mode_and_follows_the_typed_word() {
    let mut events = vec![press(KeyCode::Char('/'))];
    events.extend(chars("pr"));
    events.push(ctrl_c());
    let text = last_screen(80, 24, events);
    assert!(text.contains("/provider") && text.contains(ABOUTS[0]), "{text}");
    for about in &ABOUTS[1..] {
        assert!(!text.contains(about), "not a match of /pr: {about}\n{text}");
    }
    assert!(text.lines().last().map(input_part).unwrap().contains("/pr"), "{text}");
}

#[test]
fn an_unknown_word_draws_no_popup_and_the_line_stays_a_normal_one() {
    for line in ["/zzz", "hola /pr", "plain text"] {
        let text = typed_screen(80, 24, line);
        assert!(!text.contains("Comandos"), "{line}\n{text}");
    }
}

#[test]
fn a_complete_word_shows_its_usage_in_one_row_and_a_command_without_arguments_shows_nothing() {
    let text = typed_screen(80, 24, "/provider ");
    assert!(text.contains("Comandos") && text.contains("/provider <motor>"), "{text}");
    assert!(!text.contains(ABOUTS[1]), "one row only:\n{text}");
    assert!(typed_screen(80, 24, "/model ").contains("/model <nombre>"), "T3: /model takes a name now");
}

#[test]
fn the_popup_is_not_drawn_during_secret_entry_nor_under_the_modal() {
    // Without a chat the secret entry is refused up front, so the state is built by hand for the drawn frame.
    let mut state = State::default();
    (state.focus, state.input, state.cursor) = (Focus::Input, "/pr".into(), 3);
    state.secret = Some(crate::tui::secret::Secret::default());
    state.secret.as_mut().unwrap().push('/');
    assert!(!screen(&drawn(80, 24, &state)).contains("Comandos"));
    let mut state = State::default();
    (state.focus, state.input, state.cursor) = (Focus::Input, "/pr".into(), 3);
    assert!(screen(&drawn(80, 24, &state)).contains("Comandos"), "control: it is there without the modal");
    state.modal = Some(Modal::Provider);
    let text = screen(&drawn(80, 24, &state));
    assert!(!text.contains("Comandos") && text.contains("Proveedor"), "{text}");
}

#[test]
fn narrow_and_short_terminals_draw_fewer_rows_or_none_and_never_panic() {
    for (w, h) in [(20, 6), (24, 6), (28, 8), (39, 10), (40, 7), (60, 12), (200, 60)] {
        let text = typed_screen(w, h, "/");
        assert_eq!(text.lines().count(), usize::from(h), "{w}x{h}");
        assert!(text.lines().all(|r| r.chars().count() <= usize::from(w) + 1), "{w}x{h}\n{text}");
        if w >= 24 && h >= 8 {
            assert!(text.contains("Comandos"), "{w}x{h} has room for a frame and a row:\n{text}");
        }
    }
    let small = typed_screen(28, 8, "/");
    assert!(small.contains('…'), "rows are cut with an ellipsis:\n{small}");
    assert!(small.lines().last().map(input_part).unwrap().starts_with(" CMD "), "{small}");
}

#[test]
fn up_down_and_tab_in_the_loop_move_the_cursor_and_complete_the_line() {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/"));
    events.extend([press(KeyCode::Down), press(KeyCode::Down), ctrl_c()]);
    let text = last_screen(80, 24, events);
    let chosen: Vec<&str> = text.lines().filter(|l| l.contains("│ ❯ /")).collect();
    assert!(chosen.len() == 1 && chosen[0].contains("/login"), "{text}");
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/pr"));
    events.extend([press(KeyCode::Tab), ctrl_c()]);
    let text = last_screen(80, 24, events);
    assert!(text.lines().last().map(input_part).unwrap().contains("/provider "), "{text}");
    assert!(text.contains("/provider <motor>"), "the usage takes the list's place:\n{text}");
}

#[test]
fn shortcut_letters_are_text_with_the_popup_open() {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/qjkim"));
    events.push(ctrl_c());
    let text = last_screen(80, 24, events);
    assert!(text.lines().last().map(input_part).unwrap().contains("/qjkim"), "nothing quit, nothing moved:\n{text}");
}

#[test]
fn enter_on_a_partial_word_completes_it_in_the_loop_and_runs_nothing() {
    // T1 (S7): `/pro` + Enter used to answer «Comando desconocido»; now it completes the chosen suggestion and runs nothing.
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/pro"));
    events.push(press(KeyCode::Enter));
    let text = bare_chat_screen(events);
    assert!(!text.contains("Comando desconocido") && !text.contains("╭ Proveedor ─"), "nothing ran:
{text}");
    assert!(text.lines().last().map(input_part).unwrap().contains("/provider "), "the line was completed:
{text}");
    assert!(text.contains("/provider <motor>"), "and the hint row follows:
{text}");
}

/// The last frame after `events` with a panel that has no chat (notes are still answered and drawn).
fn bare_chat_screen(mut events: Vec<Event>) -> String {
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(Panel::no_session()), || {}, || {}).unwrap();
    screen(&terminal)
}

#[test]
fn every_command_of_the_table_is_answered_by_something_other_than_the_unknown_note() {
    let control = bare_chat_screen(command("zzz"));
    assert!(control.contains("Comando desconocido"), "the note is drawn, so its absence below means something:\n{control}");
    for c in &crate::tui::commands::COMMANDS {
        let text = bare_chat_screen(command(c.name));
        assert!(!text.contains("Comando desconocido"), "/{} is in the table but nothing answers it:\n{text}", c.name);
        let text = bare_chat_screen(command(&format!("{} deepseek", c.name)));
        assert!(!text.contains("Comando desconocido"), "/{} with an argument:\n{text}", c.name);
    }
}

/// terminal-manager S10, S12: `/keys` typed in the input opens the help window, as `?` and F1 do.
#[test]
fn slash_keys_in_the_loop_opens_the_help_window() {
    let title = format!(" {} ", help::TITLE);
    assert!(!bare_chat_screen(vec![]).contains(&title), "no help window before");
    let text = bare_chat_screen(command("keys"));
    assert!(text.contains(&title), "{text}");
    assert!(!text.contains("Comando desconocido") && !text.contains("Uso: /keys"), "{text}");
}

/// terminal-manager S12: `/theme <nombre>` typed in the input paints the next frame in that palette and says so.
#[test]
fn slash_theme_in_the_loop_repaints_the_next_frame_in_that_palette() {
    let mut events = command("theme claro");
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(Panel::no_session()), || {}, || {}).unwrap();
    let cells = &terminal.backend().buffer().content;
    assert!(!cells.iter().any(|cell| cell.bg == theme::CANVAS), "nothing is left on the dark canvas");
    assert!(cells.iter().any(|cell| cell.bg == ratatui::style::Color::Rgb(250, 250, 252)), "the light canvas of «claro»");
    assert!(aether_note(&screen(&terminal)).contains("Tema «claro» activado"), "{}", screen(&terminal));
}

#[test]
fn tab_then_enter_runs_the_completed_command() {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/pr"));
    events.extend([press(KeyCode::Tab), press(KeyCode::Enter)]);
    let text = bare_chat_screen(events);
    assert!(text.contains("Selección actual"), "the completed `/provider ` opens the picker:\n{text}");
}

#[test]
fn esc_hides_the_popup_then_leaves_focus_without_cancelling_a_running_turn() {
    let run = |after: &[KeyCode]| {
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (_d, _db, panel) = key_chat_with(&Arc::new(FakeStore::default()), Arc::new(Held(release.clone())));
        let mut events = vec![press(KeyCode::Char('i'))];
        events.extend(chars("hola"));
        events.push(press(KeyCode::Enter)); // the turn starts and keeps running
        events.extend(chars("/pr"));
        events.extend(after.iter().map(|c| press(*c)));
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        let mut queue: std::collections::VecDeque<_> = events.into();
        run_loop_chat(&mut terminal, one_at_a_time(|| {
            Ok(Some(queue.pop_front().unwrap_or_else(|| {
                release.store(true, std::sync::atomic::Ordering::SeqCst);
                ctrl_c()
            })))
        }), || None, |_| None, Some(panel), || {}, || {}).unwrap();
        screen(&terminal)
    };
    let once = run(&[KeyCode::Esc]);
    assert!(!once.contains("Comandos") && !once.contains("cancelando"), "the popup went, the turn was not cancelled:\n{once}");
    assert!(once.lines().last().map(input_part).unwrap().contains("/pr"), "the input is kept:\n{once}");
    let twice = run(&[KeyCode::Esc, KeyCode::Esc]);
    assert!(!twice.contains("cancelando"), "with no popup Esc leaves focus without cancelling:\n{twice}");
}

// ---- detail windows in the loop (S2, S4): the number keys, Esc and the clicks ----

/// The loop over `events` with the sample fleet of the detail tests mirrored (its orchestrator is the selected session),
/// at 120×40: how many frames were drawn and the last one.
fn run_with_fleet(events: Vec<Event>) -> (usize, String) {
    run_with_fleet_at(120, 40, events)
}

/// `run_with_fleet` on a `w`×`h` terminal.
fn run_with_fleet_at(w: u16, h: u16, events: Vec<Event>) -> (usize, String) {
    use crate::tui::detail::tests::{fleet, NOW};
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut queue: std::collections::VecDeque<Event> = events.into();
    // The sample events sit at a fixed clock; the loop reads the real one, so they are moved to now.
    let shift = crate::collector::now_ms() - NOW;
    let events: Vec<crate::model::AgentEvent> = fleet().into_iter().map(|mut e| { e.ts += shift; e }).collect();
    let mut offered = Some(events);
    let mut draws = 0;
    run_loop_with(
        &mut terminal,
        || Ok(Some(queue.pop_front().unwrap_or_else(ctrl_c))),
        || None,
        |_| Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: offered.take() }),
        || draws += 1,
    )
    .unwrap();
    (draws, screen(&terminal))
}

#[test]
fn the_number_keys_open_the_detail_windows_and_esc_goes_back_one_level_through_the_loop() {
    let (draws, text) = run_with_fleet(vec![press(KeyCode::Char('1'))]);
    assert_eq!(draws, 2, "the first frame and the one of the key");
    assert!(text.contains("╭ Detalle › Subagentes ─") && text.contains("❯ ● Explore · claude-haiku-5-5"), "{text}");
    for (digit, title) in [('2', "Detalle › Actividad"), ('3', "Detalle › Archivos"), ('4', "Detalle › Mensaje"), ('0', "Detalle › Sesión")] {
        let (_, text) = run_with_fleet(vec![press(KeyCode::Char(digit))]);
        assert!(text.contains(title), "{digit}\n{text}");
    }
    // In the list the arrows move its cursor, not the radar's; Enter opens the sheet; Esc goes back level by level.
    let keys = |codes: &[KeyCode]| run_with_fleet(codes.iter().map(|c| press(*c)).collect());
    // 140 columns: the 58 of the detail hold the whole path of the sheet in its top border.
    let (draws, text) = run_with_fleet_at(140, 40, [KeyCode::Char('1'), KeyCode::Down, KeyCode::Char('j'), KeyCode::Enter].map(press).to_vec());
    assert_eq!(draws, 4, "the second down is clamped: a key that changes nothing draws nothing");
    assert!(text.contains("╭ Detalle › Subagentes › review-risk ─"), "{text}");
    assert!(text.contains("❯ ⚙ ✻ claude "), "the radar's selection never moved\n{text}");
    let (_, text) = keys(&[KeyCode::Char('1'), KeyCode::Down, KeyCode::Enter, KeyCode::Esc]);
    assert!(text.contains("╭ Detalle › Subagentes ─") && text.contains("❯ ✓ review-risk"), "back in the list, the cursor where it was\n{text}");
    let (draws, text) = keys(&[KeyCode::Char('1'), KeyCode::Down, KeyCode::Enter, KeyCode::Esc, KeyCode::Esc, KeyCode::Esc]);
    assert!(text.contains("╭ Detalle ─") && text.contains("1  Subagentes"), "the overview again\n{text}");
    assert_eq!(draws, 6, "the third Esc has nothing to go back from and, with no turn running, draws nothing");
    // With no window open the same keys are the radar's, as before: up moves the selection onto the project header.
    let (_, text) = keys(&[KeyCode::Up]);
    assert!(text.contains("proyecto: one") && text.contains("╭ Detalle ─"), "{text}");
    // Typing: a digit is text and opens nothing.
    let (_, text) = keys(&[KeyCode::Char('i'), KeyCode::Char('1')]);
    assert!(text.contains("╭ Detalle ─") && text.lines().last().map(input_part).unwrap().contains("❯ 1"), "{text}");
}

#[test]
fn a_click_on_a_window_opens_it_a_click_on_the_hint_goes_back_and_the_radar_still_selects_through_the_loop() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let click = |text: &str, needle: &str| {
        let (y, row) = text.lines().enumerate().find(|(_, l)| l.contains(needle)).unwrap_or_else(|| panic!("{needle}\n{text}"));
        let x = row[..row.find(needle).unwrap()].chars().count() as u16;
        Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y as u16, modifiers: KeyModifiers::NONE })
    };
    let (_, overview) = run_with_fleet(vec![]);
    let (draws, open) = run_with_fleet(vec![click(&overview, "Archivos")]);
    assert_eq!(draws, 2);
    assert!(open.contains("╭ Detalle › Archivos ─") && open.contains("2 modificados"), "{open}");
    let (_, back) = run_with_fleet(vec![click(&overview, "Archivos"), click(&open, "Esc  volver")]);
    assert!(back.contains("╭ Detalle ─") && back.contains("3  Archivos"), "{back}");
    // The header opens the «Sesión» sheet; the wheel scrolls nothing in a window that fits, so it draws nothing.
    let (_, sheet) = run_with_fleet(vec![click(&overview, "claude-opus-5-5")]);
    assert!(sheet.contains("╭ Detalle › Sesión ─") && sheet.contains("proyecto: one"), "{sheet}");
    let wheel = |text: &str| match click(text, "2 modificados") {
        Event::Mouse(m) => Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollDown, ..m }),
        other => other,
    };
    let (draws, _) = run_with_fleet(vec![click(&overview, "Archivos"), wheel(&open)]);
    assert_eq!(draws, 2, "nothing to scroll");
    // A click on a radar row still selects it with a window open: the window stays, for the project header's summary.
    let (_, text) = run_with_fleet(vec![click(&overview, "Archivos"), click(&open, "  one")]);
    assert!(text.contains("❯ one · 1 sesión") && text.contains("proyecto: one") && text.contains("╭ Detalle ─"), "the project was selected and folded\n{text}");
}

/// A running turn that Esc did not cancel yet, in navigation focus: the turn starts from the input and the secret entry
/// is left with Esc, the one way out of the input that cancels nothing. Then `after`, with the sample fleet mirrored.
fn frame_with_a_running_turn_and_the_fleet_after(after: &[KeyCode]) -> String {
    use crate::tui::detail::tests::{fleet, NOW};
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (_d, _db, panel) = key_chat_with(&Arc::new(FakeStore::default()), Arc::new(Held(release.clone())));
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("hola"));
    events.push(press(KeyCode::Enter)); // the turn starts and keeps running
    events.extend(chars("/key deepseek"));
    events.push(press(KeyCode::Enter)); // secret entry
    events.push(press(KeyCode::Esc)); // out of it, into navigation focus: the turn is still running
    events.extend(after.iter().map(|c| press(*c)));
    let shift = crate::collector::now_ms() - NOW;
    let mut offered = Some(fleet().into_iter().map(|mut e| { e.ts += shift; e }).collect::<Vec<_>>());
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| {
        Ok(Some(queue.pop_front().unwrap_or_else(|| {
            release.store(true, std::sync::atomic::Ordering::SeqCst); // everything was drawn: let the turn end
            ctrl_c()
        })))
    }), || None, |_| Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: offered.take() }), Some(panel), || {}, || {}).unwrap();
    screen(&terminal)
}

#[test]
fn esc_with_a_detail_window_open_goes_back_and_never_cancels_the_running_turn() {
    let open = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Char('1')]);
    assert!(open.contains("╭ Detalle › Subagentes ─") && !open.contains("cancelando"), "the window is open and the turn runs:\n{open}");
    // Esc: one level back, and nothing else.
    let back = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Char('1'), KeyCode::Enter, KeyCode::Esc, KeyCode::Esc]);
    assert!(back.contains("╭ Detalle ─") && back.contains("1  Subagentes"), "sheet, list, overview:\n{back}");
    assert!(!back.contains("cancelando"), "the turn was not cancelled:\n{back}");
    // With no window open Esc still leaves the running response alone.
    let cancelled = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Char('1'), KeyCode::Esc, KeyCode::Esc]);
    assert!(!cancelled.contains("cancelando"), "the second Esc leaves work running:\n{cancelled}");
    let plain = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Esc]);
    assert!(!plain.contains("cancelando"), "{plain}");
}

#[test]
fn clicking_a_suggestion_in_the_loop_fills_the_input() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let before = typed_screen(80, 24, "/");
    let (y, row) = before.lines().enumerate().find(|(_, l)| l.contains(ABOUTS[1])).expect(&before);
    let x = row.chars().take_while(|c| *c != 'g').count() as u16;
    let click = Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y as u16, modifiers: KeyModifiers::NONE });
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/"));
    events.extend([click, ctrl_c()]);
    let text = last_screen(80, 24, events);
    assert!(text.lines().last().map(input_part).unwrap().contains("/key "), "{text}");
    assert!(text.contains("deepseek") && text.contains("anthropic"), "the engines it takes follow:\n{text}");
}


#[test]
fn typing_a_slash_during_the_real_secret_entry_draws_no_popup() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("key deepseek");
    events.extend(chars("/pr"));
    let frame = run_chat(panel, events);
    assert!(frame.contains("clave de DeepSeek"), "the secret entry is on:\n{frame}");
    assert!(!frame.contains("Comandos"), "{frame}");
}

// ---- T1 (S6, S7): the whole `/` + arrows + Tab + Enter flow through the real loop ---------------------------------

/// `i`, the typed `line`, then `keys`; the last frame with a panel that has no chat.
fn flow(line: &str, keys: &[KeyCode]) -> String {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars(line));
    events.extend(keys.iter().map(|k| press(*k)));
    bare_chat_screen(events)
}

#[test]
fn slash_down_tab_completes_key_and_shows_its_hint_in_the_loop() {
    let text = flow("/", &[KeyCode::Down, KeyCode::Tab]);
    assert!(text.lines().last().map(input_part).unwrap().contains("/key "), "{text}");
    // The engines /key takes replace the list of commands (command selectors: the preview lists the same words).
    assert!(text.contains("deepseek") && text.contains("anthropic") && !text.contains(ABOUTS[0]), "the engines replaced the list:\n{text}");
}

#[test]
fn slash_down_down_enter_completes_login_and_the_next_enter_its_value() {
    let text = flow("/", &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    assert!(text.lines().last().map(input_part).unwrap().contains("/login "), "{text}");
    assert!(text.contains("/login openai") && !text.contains("Comando desconocido"), "completed, nothing run yet:\n{text}");
    let text = flow("/", &[KeyCode::Down, KeyCode::Down, KeyCode::Enter, KeyCode::Enter]);
    assert!(text.lines().last().map(input_part).unwrap().contains("/login openai "), "its one value is suggested, as /key does:\n{text}");
}

#[test]
fn a_partial_provider_is_completed_by_enter_and_then_opens_the_modal() {
    let text = flow("/pr", &[KeyCode::Enter]);
    assert!(!text.contains("╭ Proveedor ─") && text.lines().last().map(input_part).unwrap().contains("/provider "), "{text}");
    let text = flow("/pr", &[KeyCode::Enter, KeyCode::Enter]);
    assert!(text.contains("Selección actual"), "{text}");
}

#[test]
fn model_is_completed_by_tab_and_the_following_enter_runs_it() {
    let text = flow("/model", &[KeyCode::Tab]);
    assert!(text.lines().last().map(input_part).unwrap().contains("/model") && !text.contains("Sin chat"), "completed, not run:\n{text}");
    // T9: a bare `/model` opens the two-step picker (here without a chat: the unchecked one).
    let text = flow("/mo", &[KeyCode::Tab, KeyCode::Enter]);
    assert!(text.contains("Selección actual: no disponible en la terminal"), "{text}");
    let text = flow("/mo", &[KeyCode::Enter, KeyCode::Enter]);
    assert!(text.contains("Selección actual: no disponible en la terminal"), "Enter completes, Enter runs:\n{text}");
}

#[test]
fn enter_on_a_complete_word_runs_it_and_the_loop_keeps_answering_afterwards() {
    let text = flow("/provider", &[KeyCode::Enter]);
    assert!(text.contains("Selección actual"), "{text}");
    // After a completion the popup keeps working: a second round on the same line.
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/hel"));
    events.extend([press(KeyCode::Tab), press(KeyCode::Enter)]);
    events.extend(chars("/"));
    events.extend([press(KeyCode::Down), press(KeyCode::Tab)]);
    let text = bare_chat_screen(events);
    assert!(text.lines().last().map(input_part).unwrap().contains("/key ") && text.contains("deepseek"), "{text}");
}

#[test]
fn key_completed_by_tab_then_deepseek_starts_the_real_secret_entry() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("/"));
    events.extend([press(KeyCode::Down), press(KeyCode::Tab)]);
    events.extend(chars("deepseek"));
    events.push(press(KeyCode::Enter));
    let frame = run_chat(panel, events);
    assert!(frame.contains("clave de DeepSeek") && !frame.contains("Comandos"), "the secret entry is on and the popup is gone:\n{frame}");
}

#[test]
fn the_modal_shows_the_real_availability_of_each_cli_and_writes_nothing_while_opening() {
    use crate::assistant::availability::{tests::Tmp, tests_host, Host};
    let home = Tmp::new();
    let touch = |rel: &str| { let p = home.0.join(rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); };
    let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_owned() };
    touch(&format!("local/agy/bin/{}", exe("agy")));
    touch(&format!("home/.local/bin/{}", exe("claude")));
    touch("home/.claude/.credentials.json");
    tests_host::set(Host { home: Some(home.0.join("home")), local_app_data: Some(home.0.join("local")), app_data: Some(home.0.join("roaming")), ..Host::default() });
    let listing = |root: &std::path::Path| {
        fn walk(p: &std::path::Path, out: &mut Vec<(std::path::PathBuf, u64)>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let m = e.metadata().unwrap();
                out.push((e.path(), m.len()));
                if m.is_dir() { walk(&e.path(), out); }
            }
        }
        let mut out = vec![];
        walk(root, &mut out);
        out.sort();
        out
    };
    let before = listing(&home.0);
    let (_dir, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let frame = run_chat(panel, vec![press(KeyCode::Char('m'))]);
    assert_eq!(listing(&home.0), before, "opening /provider must not create or change any file under the profile");
    assert!(row_of(&frame, "agy").contains("Disponible"), "{frame}");
    assert!(row_of(&frame, "auto").contains("✓ actual"), "{frame}");
    assert!(row_of(&frame, "claude").contains("Disponible"), "{frame}");
    assert!(row_of(&frame, "openai").contains("CLI no encontrada."), "{frame}");
    assert!(row_of(&frame, "deepseek").contains("Sin clave."), "{frame}");
}

/// A primary provider that counts every `readiness()` (AGY's writes files, so the modal must never call it).
struct CountingReadiness(Arc<std::sync::atomic::AtomicUsize>);
impl crate::assistant::Provider for CountingReadiness {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "counting".into() }
    fn readiness(&self) -> Result<(), String> { self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Ok(()) }
    fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &crate::assistant::Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
        Ok(crate::assistant::ProviderReply { response: r#"{"say":"ok"}"#.into(), model: "counting".into(), usage: None })
    }
}

#[test]
fn opening_the_provider_modal_never_calls_the_primary_providers_readiness() {
    for events in [vec![press(KeyCode::Char('m'))], command("provider"), { let mut e = vec![press(KeyCode::Char('m'))]; e.extend([press(KeyCode::Char('j')), press(KeyCode::Char('j')), press(KeyCode::Enter)]); e }] {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (_dir, _db, panel) = key_chat_with(&Arc::new(FakeStore::default()), Arc::new(CountingReadiness(calls.clone())));
        let before = calls.load(std::sync::atomic::Ordering::SeqCst);
        let frame = run_chat(panel, events);
        assert!(frame.contains("Proveedor") || frame.contains("Enter guarda"), "the provider step, or the model step the last sequence reaches\n{frame}");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), before, "the modal must not call readiness()");
    }
}

// ---- T3 (S10, S11): the provider and the model on the AETHER header, in the redraw of the change ------------------

/// The row of the frame that carries the AETHER panel's title (the HUD brand above it says AETHER too, without a border).
/// The words of the AETHER header beside the figure (the state pill and the note), its rows (twelve at most) joined by one space:
/// a note reads the same wherever the panel's width wraps it.
fn aether_note(frame: &str) -> String {
    let lines: Vec<Vec<char>> = frame.lines().map(|l| l.chars().collect()).collect();
    let corner = |l: &Vec<char>| l.windows(3).position(|w| w == ['╭', ' ', '✦']);
    let top = lines.iter().position(|l| corner(l).is_some()).unwrap_or_else(|| panic!("no AETHER header:\n{frame}"));
    let row = &lines[top];
    let left = corner(row).unwrap() + 1;
    let right = row.iter().rposition(|c| *c == '╮').unwrap();
    // The header is the rows beside the figure, where `universe::layout` puts them inside the panel.
    let bottom = (top + 1..lines.len()).find(|y| lines[*y].get(left - 1) == Some(&'╰')).unwrap_or(lines.len());
    let head = super::universe::layout(Rect::new(0, 0, (right - left) as u16, (bottom - top - 1) as u16)).head;
    let words = left + usize::from(head.width);
    let rows: Vec<String> = lines[top + 1..(top + 1 + usize::from(head.height)).min(lines.len())].iter().map(|l| l[left.min(l.len())..words.min(l.len())].iter().collect::<String>()).collect();
    rows.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn header_row(frame: &str) -> &str {
    frame.lines().find(|l| l.contains("✦ AETHER") && l.contains('╭')).unwrap_or_else(|| panic!("no AETHER header:\n{frame}"))
}

#[test]
fn without_a_chat_the_header_is_the_plain_title() {
    let frame = bare_chat_screen(vec![]);
    let row = header_row(&frame);
    assert!(!row.contains(" · ") && !row.contains("auto"), "{row}");
}

#[test]
fn the_header_shows_the_engine_and_the_real_model_of_the_provider() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let frame = run_chat(panel, vec![]);
    assert!(header_row(&frame).contains("✦ AETHER · auto→agy · silent"), "{frame}");
}

#[test]
fn a_provider_command_changes_the_header_in_the_same_redraw() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let frame = run_chat(panel, command("provider deepseek"));
    assert!(frame.contains("Proveedor: deepseek"), "{frame}");
    assert!(header_row(&frame).contains("✦ AETHER · deepseek · deepseek-flash"), "the note and the header agree:\n{frame}");
}

#[test]
fn a_model_command_changes_the_header_in_the_same_redraw_and_audits_the_change() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider deepseek");
    events.extend(command("model deepseek-v4-pro"));
    let frame = run_chat(panel, events);
    assert!(header_row(&frame).contains("✦ AETHER · deepseek · deepseek-v4-pro"), "{frame}");
    assert!(frame.contains("deepseek-v4-pro") && frame.contains("próximo turno"), "{frame}");
    let memory = crate::persistence::Memory::open(&db).unwrap();
    assert_eq!(memory.engine_models().get("deepseek").map(String::as_str), Some("deepseek-v4-pro"));
}

#[test]
fn a_refused_model_leaves_the_header_and_the_store_alone() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider deepseek");
    events.extend(command("model gpt-9"));
    let frame = run_chat(panel, events);
    assert!(header_row(&frame).contains("deepseek · deepseek-flash"), "{frame}");
    assert!(frame.contains("deepseek-v4-pro") && !frame.contains("gpt-9"), "the note lists the valid names:\n{frame}");
    assert!(crate::persistence::Memory::open(&db).unwrap().engine_models().is_empty());
}

#[test]
fn the_provider_picker_changes_the_header_in_the_same_redraw() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider");
    events.extend(std::iter::repeat_with(|| press(KeyCode::Down)).take(3));
    events.extend([press(KeyCode::Enter), press(KeyCode::Enter)]); // the provider, then its default model (T9)
    let frame = run_chat(panel, events);
    assert!(header_row(&frame).contains("✦ AETHER · deepseek · deepseek-flash"), "{frame}");
}

#[test]
fn the_model_hint_row_lists_the_models_of_the_active_provider() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider deepseek");
    events.push(press(KeyCode::Char('/')));
    events.extend(chars("model "));
    let frame = run_chat(panel, events);
    assert!(frame.contains("Comandos · /model <nombre>") && frame.contains("Tab/Enter completa"), "{frame}");
    assert!(frame.lines().any(|line| line.contains("❯ deepseek-flash")), "{frame}");
    assert!(frame.lines().any(|line| line.contains("  deepseek-v4-pro")), "{frame}");
    assert!(!frame.contains("claude-sonnet") && !frame.contains("gpt-"), "only the active provider's models: {frame}");
}

#[test]
fn a_narrow_header_is_cut_with_an_ellipsis_and_keeps_its_border() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut full = None;
    for width in [120u16, 90, 70, 60, 50, 40] {
        let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
        terminal.draw(|f| render_board_chat(f, &State::default(), None, None, &Picker::default(), Some(&panel))).unwrap();
        let frame = screen(&terminal);
        let row = header_row(&frame);
        assert_eq!(row.chars().count(), usize::from(width), "never wider than the terminal: {row}");
        assert!(row.trim_end().ends_with('╮'), "the corner survives at {width}: {row}");
        match full {
            None => { assert!(row.contains("auto→agy · silent"), "{row}"); full = Some(width); }
            Some(_) if row.contains("auto→agy · silent") => {}
            Some(_) => assert!(row.contains('…'), "cut, not silently dropped at {width}: {row}"),
        }
    }
}

// ---- T3 verification D1: the header and the hint never read the credential store on every frame --------------------

#[test]
fn typing_redraws_without_reading_the_credential_store_on_every_frame() {
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = reads.clone();
    let reader: crate::assistant_deepseek::KeySource = Arc::new(move || { counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Some("sk-synthetic".to_owned()) });
    let (_d, _db, panel) = key_chat_reader(&Arc::new(FakeStore::default()), Arc::new(Silent), reader);
    let mut events = vec![press(KeyCode::Char('/'))];
    events.extend(chars("model deepseek-flash 1234"));
    let draws = events.len();
    let frame = run_chat(panel, events);
    assert!(draws >= 20, "{draws}");
    assert!(reads.load(std::sync::atomic::Ordering::SeqCst) <= 4, "{} credential reads for {draws} frames", reads.load(std::sync::atomic::Ordering::SeqCst));
    assert!(frame.contains("✦ AETHER · "), "the header is still drawn:\n{frame}");
}

#[test]
fn the_cached_header_follows_the_key_being_stored_in_the_same_redraw() {
    let store = Arc::new(FakeStore::default());
    let (_d, _db, panel) = key_chat(&store);
    let mut events = command("key deepseek");
    events.push(Event::Paste(MARKER.to_owned()));
    events.push(press(KeyCode::Enter));
    events.extend(command("provider auto"));
    let frame = run_chat(panel, events);
    assert!(header_row(&frame).contains("auto→"), "{frame}");
}

// ---- T9 (S17): `/model` opens a two-step picker: providers, then every model of the one chosen --------------------------

fn stored_pair(db: &std::path::Path) -> (String, std::collections::BTreeMap<String, String>, usize) {
    let memory = crate::persistence::Memory::open(db).unwrap();
    (memory.engine_settings().engine, memory.engine_models(), memory.audit_list(50).iter().filter(|e| e.action_kind == "engine_settings").count())
}

/// Keys that put the step-1 cursor on `engine` (the order of the rows: auto, claude, openai, deepseek, agy).
fn down_to(engine: &str) -> Vec<Event> {
    let rows = ["auto", "claude", "openai", "deepseek", "agy"];
    vec![press(KeyCode::Char('j')); rows.iter().position(|r| *r == engine).unwrap()]
}

/// `/model`, the cursor on `engine`, Enter: step 2 of that provider is open.
fn open_models_of(engine: &str) -> Vec<Event> {
    let mut events = command("model");
    events.extend(down_to(engine));
    events.push(press(KeyCode::Enter));
    events
}

#[test]
fn model_m_and_provider_without_arguments_open_the_same_provider_step() {
    for events in [command("model"), vec![press(KeyCode::Char('m'))], command("provider")] {
        let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let frame = run_chat(panel, events);
        for engine in ["auto", "claude", "openai", "deepseek", "agy"] {
            row_of(&frame, engine);
        }
        assert!(row_of(&frame, "auto").contains("✓ actual") && row_of(&frame, "deepseek").contains("Sin clave."), "real availability in step 1\n{frame}");
        assert!(!frame.contains("Comando desconocido") && !frame.contains("Modelo de "), "{frame}");
        assert_eq!(stored_pair(&db).2, 0, "opening saves nothing");
    }
}

#[test]
fn enter_on_a_provider_closes_step_one_and_opens_that_providers_models_saving_nothing() {
    for (engine, first, last) in [("agy", "Gemini 4 Hydrogen (Low)", "claude-sonnet-5-5-high"), ("claude", "Claude Sonnet 5.5", "claude-haiku-5-5"), ("openai", "Predeterminado de Codex", "gpt-5.6-luna"), ("deepseek", "DeepSeek V4.1 Flash", "deepseek-v4-pro")] {
        let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let frame = run_chat(panel, open_models_of(engine));
        assert!(frame.contains(first) && frame.contains(last), "{engine}: every model is listed\n{frame}");
        assert!(!frame.contains("╭ Proveedor ─") && !frame.contains("Sin clave."), "{engine}: step 1 is closed\n{frame}");
        assert!(frame.contains("predeterminado") && frame.contains("Enter guarda"), "{engine}\n{frame}");
        assert_eq!(stored_pair(&db), ("auto".into(), Default::default(), 0), "{engine}: nothing is saved until a model is chosen");
    }
}

#[test]
fn enter_in_the_model_step_saves_provider_and_model_together_closes_and_shows_both_in_that_redraw() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = open_models_of("agy");
    events.extend([press(KeyCode::Char('j')), press(KeyCode::Char('j')), press(KeyCode::Enter)]);
    let frame = run_chat(panel, events);
    let (engine, models, audits) = stored_pair(&db);
    assert_eq!((engine.as_str(), models.get("agy").map(String::as_str), audits), ("agy", Some("gemini-4-hydrogen-high"), 1), "one audited change");
    assert!(!frame.contains("Enter guarda") && !frame.contains("╭ Proveedor ─"), "the picker closed\n{frame}");
    assert!(header_row(&frame).contains("✦ AETHER · agy · gemini-4-hydrogen-high"), "{frame}");
    assert!(frame.contains("Proveedor: agy") && frame.contains("próximo turno"), "the note and the header agree in the same redraw\n{frame}");
}

#[test]
fn the_model_step_starts_on_the_saved_model_and_marks_it_actual() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider deepseek");
    events.extend(command("model deepseek-v4-pro"));
    events.extend(open_models_of("deepseek"));
    let frame = run_chat(panel, events);
    let cursor = frame.lines().find(|l| l.contains('❯') && l.contains("deepseek-v4-pro")).unwrap_or_else(|| panic!("the cursor starts on the saved model\n{frame}"));
    assert!(cursor.contains("✓ actual"), "{cursor}");
    assert!(frame.lines().any(|l| l.contains("deepseek-flash") && l.contains("predeterminado") && !l.contains("✓ actual")), "{frame}");
}

#[test]
fn esc_in_the_model_step_goes_back_to_the_providers_on_the_one_opened_and_a_second_esc_closes() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = open_models_of("deepseek");
    events.push(press(KeyCode::Esc));
    let back = run_chat(panel, events.clone());
    assert!(back.lines().any(|l| l.contains('❯') && l.contains(" deepseek ")), "step 1 again, cursor on deepseek\n{back}");
    assert!(!back.contains("Enter guarda"), "{back}");
    assert_eq!(stored_pair(&db).2, 0, "backing out saves nothing");
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    events.push(press(KeyCode::Esc));
    let closed = run_chat(panel, events);
    assert!(!closed.contains("Enter guarda") && !closed.contains("╭ Proveedor ─") && !closed.contains("Sin clave."), "Esc in step 1 closes\n{closed}");
    assert_eq!(stored_pair(&db).2, 0);
}

#[test]
fn choosing_auto_saves_at_once_and_closes_without_a_model_step() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider deepseek");
    events.extend(command("model"));
    events.extend(down_to("auto")); // the cursor starts on the saved engine (deepseek, row 3): go back up to auto
    events.extend(vec![press(KeyCode::Char('k')); 3]);
    events.push(press(KeyCode::Enter));
    let frame = run_chat(panel, events);
    assert_eq!(stored_pair(&db).0, "auto");
    assert!(frame.contains("Proveedor: auto") && !frame.contains("Enter guarda") && !frame.contains("╭ Proveedor ─"), "{frame}");
    assert!(header_row(&frame).contains("auto→"), "{frame}");
}

#[test]
fn the_unavailable_providers_can_still_be_chosen_and_step_one_shows_why() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = open_models_of("claude");
    events.push(press(KeyCode::Enter));
    let frame = run_chat(panel, events);
    assert_eq!(stored_pair(&db).0, "claude", "no CLI found: still chosen, its turn fails with its fixed reason");
    assert!(header_row(&frame).contains("claude · claude-sonnet-5-5"), "{frame}");
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let step_one = run_chat(panel, command("model"));
    assert!(row_of(&step_one, "claude").contains("CLI no encontrada.") && row_of(&step_one, "deepseek").contains("Sin clave."), "{step_one}");
}

#[test]
fn the_text_forms_keep_working() {
    let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider claude");
    events.extend(command("model opus"));
    let frame = run_chat(panel, events);
    assert!(header_row(&frame).contains("claude · claude-opus-5-6"), "an alias typed by the user is still accepted, shown by its full name\n{frame}");
    assert_eq!(stored_pair(&db).1.get("claude").map(String::as_str), Some("opus"));
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider deepseek");
    events.extend(command("model default"));
    assert!(header_row(&run_chat(panel, events)).contains("deepseek · deepseek-flash"));
}

#[test]
fn models_opens_the_same_picker_as_model_and_provider() {
    for word in ["model", "provider", "models"] {
        let open = bare_chat_screen(command(word));
        assert!(open.contains("Selección actual: no disponible en la terminal"), "/{word}: {open}");
        let closed = bare_chat_screen([command(word), vec![press(KeyCode::Esc)]].concat());
        assert!(!closed.contains("Selección actual: no disponible en la terminal"), "/{word}: {closed}");
    }
}

#[test]
fn without_a_chat_model_opens_the_unchecked_picker_and_enter_only_shows_the_footer() {
    let text = bare_chat_screen(command("model"));
    assert!(text.contains("Selección actual: no disponible en la terminal"), "{text}");
    let mut events = command("model");
    events.push(press(KeyCode::Enter));
    let text = bare_chat_screen(events);
    assert!(text.contains(provider::CHOOSE_LATER) && !text.contains("Enter guarda"), "no chat, no model step: nothing can be saved\n{text}");
}

#[test]
fn the_model_step_fits_a_narrow_terminal_with_a_long_list() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = open_models_of("agy");
    events.extend(vec![press(KeyCode::Char('j')); 17]);
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(50, 14)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let frame = screen(&terminal);
    assert!(frame.lines().any(|l| l.contains('❯') && (l.contains("gpt-oss") || l.contains('…'))), "the cursor on the last model stays visible\n{frame}");
    assert!(frame.lines().all(|l| l.chars().count() <= 50), "{frame}");
}

#[test]
fn the_input_row_legend_says_volver_in_the_model_step_and_cerrar_in_the_provider_step() {
    let last = |frame: String| words(frame.lines().last().map(input_part).unwrap());
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let step1 = last(run_chat(panel, command("model")));
    assert!(step1.contains("Esc cerrar") && !step1.contains("volver"), "{step1}");
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let step2 = last(run_chat(panel, open_models_of("claude")));
    assert!(step2.contains("Esc volver") && !step2.contains("cerrar"), "{step2}");
}

#[test]
fn a_stored_claude_alias_starts_step_two_on_its_full_name_marked_actual_and_the_header_shows_it() {
    for (alias, full) in [("sonnet", "claude-sonnet-5-5"), ("opus", "claude-opus-5-6"), ("fable", "claude-fable-5-2")] {
        let (_d, db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let mut events = command("provider claude");
        events.extend(command(&format!("model {alias}")));
        events.extend(open_models_of("claude"));
        let frame = run_chat(panel, events);
        let cursor = frame.lines().find(|l| l.contains('❯') && l.contains(full)).unwrap_or_else(|| panic!("{alias}: cursor on {full}\n{frame}"));
        assert!(cursor.contains("✓ actual"), "{cursor}");
        assert_eq!(frame.matches("✓ actual").count(), 1, "{frame}");
        assert!(header_row(&frame).contains(&format!("claude · {full}")), "{frame}");
        assert_eq!(stored_pair(&db).1.get("claude").map(String::as_str), Some(alias), "opening the picker keeps the stored row");
    }
}

#[test]
fn without_a_chat_effort_answers_in_the_chat_and_opens_no_picker() {
    for line in ["effort", "effort high"] {
        let text = bare_chat_screen(command(line));
        assert!(text.contains("Sin chat no hay modelo que cambiar."), "{line}: with no engine it says what /model says\n{text}");
        assert!(!text.contains("╭ Proveedor ─") && !text.contains("Enter guarda"), "{line}: no modal\n{text}");
    }
}

#[test]
fn an_unknown_command_gets_the_one_it_looks_like_or_where_they_all_are() {
    for (typed, said) in [("zzz", "Comando desconocido. Escribe / para ver los que hay."), ("modle", "Comando desconocido. ¿Querías /model? Escribe / para verlos todos.")] {
        let frame = bare_chat_screen(command(typed));
        // The note as its words: where a line of it wraps depends on the width the figure leaves the header.
        assert!(aether_note(&frame).contains(said), "{typed}:\n{frame}");
    }
}

// ---- T6 (S2, S6): bare `/effort` opens a picker modal, the text forms stay -----------------------------------------

/// What a chat holds after `events`: the last frame, the stored efforts and models, and the audit rows beyond the ones `setup` itself
/// writes (a run of `setup` alone is the baseline).
struct EffortRun {
    frame: String,
    efforts: std::collections::BTreeMap<String, String>,
    models: std::collections::BTreeMap<String, String>,
    audits: usize,
}

fn effort_run(setup: &[&str], events: Vec<Event>) -> EffortRun {
    let stored = |db: &std::path::Path| {
        let memory = crate::persistence::Memory::open(db).unwrap();
        (memory.engine_efforts(), memory.engine_models(), memory.audit_list(100).iter().filter(|e| e.action_kind == "engine_settings").count())
    };
    let start = |setup: &[&str]| {
        let (dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let mut events = Vec::new();
        for line in setup {
            events.extend(command(line));
        }
        (dir, db, panel, events)
    };
    let baseline = {
        let (_d, db, panel, events) = start(setup);
        run_chat(panel, events);
        stored(&db).2
    };
    let (_d, db, panel, mut all) = start(setup);
    all.extend(events);
    let frame = run_chat(panel, all);
    let (efforts, models, audits) = stored(&db);
    EffortRun { frame, efforts, models, audits: audits - baseline }
}

/// The line of the modal that holds `text` a free cell after its left border (`│`), so the radar and the chat beside it never match.
fn modal_row<'a>(frame: &'a str, text: &str) -> &'a str {
    frame.lines().find(|l| l.contains(&format!("│ {text}"))).unwrap_or_else(|| panic!("no modal row «{text}» in\n{frame}"))
}

fn the_modal_is_closed(frame: &str) {
    assert!(!frame.contains("Esfuerzo ·") && !frame.contains("Enter guarda"), "no effort modal:\n{frame}");
}

fn downs(n: usize) -> Vec<Event> {
    vec![press(KeyCode::Down); n]
}

#[test]
fn bare_effort_opens_a_picker_with_the_levels_marks_and_the_cursor_on_the_current_effort_saving_nothing() {
    let run = effort_run(&["provider claude"], command("effort"));
    assert!(run.frame.contains("Esfuerzo · claude · Claude Sonnet 5.5"), "{}", run.frame);
    let rows: Vec<usize> = ["  low ", "  medium ", "❯ high ", "  xhigh ", "  max ", "  default "]
        .iter()
        .map(|text| run.frame.lines().position(|l| l.contains(&format!("│ {text}"))).unwrap_or_else(|| panic!("no row «{text}»\n{}", run.frame)))
        .collect();
    assert!(rows.windows(2).all(|w| w[1] == w[0] + 1), "the levels in table order, then default, one per line: {rows:?}\n{}", run.frame);
    assert!(modal_row(&run.frame, "❯ high ").contains("predeterminado  ✓ actual"), "{}", run.frame);
    assert_eq!(run.frame.matches("✓ actual").count(), 1, "{}", run.frame);
    assert!(modal_row(&run.frame, "  default").contains("predeterminado del modelo"), "{}", run.frame);
    assert!(run.frame.contains("Enter guarda · Esc cierra"), "the keys of the modal:\n{}", run.frame);
    assert!(!run.frame.contains("Esfuerzo de claude") && !run.frame.contains("╭ Proveedor ─"), "the levels are rows, not a chat line:\n{}", run.frame);
    assert!(run.efforts.is_empty() && run.audits == 0, "opening saves nothing");
}

#[test]
fn the_picker_starts_on_the_saved_effort_and_the_default_mark_stays_on_the_table_default() {
    let run = effort_run(&["provider claude", "effort max"], command("effort"));
    assert!(modal_row(&run.frame, "❯ max ").contains("✓ actual"), "{}", run.frame);
    assert!(modal_row(&run.frame, "  high ").contains("predeterminado"), "{}", run.frame);
    assert_eq!(run.frame.matches("✓ actual").count(), 1, "{}", run.frame);
}

#[test]
fn enter_on_a_level_saves_it_like_the_text_form_closes_the_picker_and_the_chat_answers() {
    let run = effort_run(&["provider claude"], [command("effort"), downs(1), vec![press(KeyCode::Enter)]].concat());
    the_modal_is_closed(&run.frame);
    assert_eq!(run.efforts.get("claude").map(String::as_str), Some("xhigh"));
    assert_eq!(run.audits, 1, "one audited change");
    assert!(aether_note(&run.frame).contains("Esfuerzo de claude: xhigh (desde el próximo turno)"), "the answer is the text form's:\n{}", run.frame);
    assert!(header_row(&run.frame).contains("claude · claude-sonnet-5-5 · xhigh"), "{}", run.frame);
    let typed = effort_run(&["provider claude"], command("effort xhigh"));
    assert_eq!((typed.efforts, typed.audits), (run.efforts, run.audits), "same stored value and audit as the typed form");
}

#[test]
fn enter_on_the_default_row_forgets_the_saved_level_like_effort_default() {
    // The cursor starts on max (saved); default is the row right below it.
    let run = effort_run(&["provider claude", "effort max"], [command("effort"), downs(1), vec![press(KeyCode::Enter)]].concat());
    the_modal_is_closed(&run.frame);
    assert!(run.efforts.is_empty(), "{:?}", run.efforts);
    assert_eq!(run.audits, 1, "the default is one more audited change");
    assert!(aether_note(&run.frame).contains("Esfuerzo de claude: high (predeterminado, desde el próximo turno)"), "{}", run.frame);
}

#[test]
fn esc_closes_the_effort_picker_saving_nothing_and_never_returns_to_the_providers() {
    let run = effort_run(&["provider claude"], [command("effort"), downs(1), vec![press(KeyCode::Esc)]].concat());
    the_modal_is_closed(&run.frame);
    assert!(!run.frame.contains("╭ Proveedor ─"), "Esc is a close here, not a step back:\n{}", run.frame);
    assert!(run.efforts.is_empty() && run.audits == 0);
    assert!(!run.frame.contains("Esfuerzo de claude"), "{}", run.frame);
}

#[test]
fn a_model_without_efforts_and_a_chat_that_does_not_exist_open_no_picker_and_answer_in_the_chat() {
    let run = effort_run(&["provider agy", "model gemini-pro-orchestrator-neon"], command("effort"));
    the_modal_is_closed(&run.frame);
    assert!(aether_note(&run.frame).contains("Orchestrator (Neon): este modelo no tiene niveles de esfuerzo."), "{}", run.frame);
    assert!(run.efforts.is_empty());
    let text = bare_chat_screen(command("effort"));
    the_modal_is_closed(&text);
    assert!(text.contains("Sin chat no hay modelo que cambiar."), "{text}");
}

#[test]
fn on_agy_the_rows_are_the_levels_without_a_default_row_and_enter_switches_the_model() {
    let setup = ["provider agy", "model gemini-4-hydrogen-medium"];
    let run = effort_run(&setup, command("effort"));
    assert!(run.frame.contains("Esfuerzo · agy · Gemini 4 Hydrogen (Medium)"), "{}", run.frame);
    for (text, mark) in [("  low ", ""), ("❯ medium ", "✓ actual"), ("  high ", ""), ("  xhigh ", "")] {
        let row = modal_row(&run.frame, text).split('│').find(|cell| cell.starts_with(&format!(" {text}"))).unwrap();
        assert_eq!(row.trim_start_matches(&format!(" {text}")).trim_matches(|c| c == ' ' || c == '━'), mark, "only the level, its meter and its mark:\n{row}");
    }
    assert!(!run.frame.contains("│   default") && !run.frame.contains("│ ❯ default"), "AGY has no default row:\n{}", run.frame);
    let run = effort_run(&setup, [command("effort"), downs(1), vec![press(KeyCode::Enter)]].concat());
    the_modal_is_closed(&run.frame);
    assert_eq!(run.models.get("agy").map(String::as_str), Some("gemini-4-hydrogen-high"));
    assert!(run.efforts.is_empty(), "AGY keeps no separate effort");
    assert!(run.frame.contains("Esfuerzo de agy: high") && run.frame.contains("gemini-4-hydrogen-high"), "the text form's answer
{}", run.frame);
}

#[test]
fn up_down_j_k_the_wheel_and_a_click_move_the_effort_cursor_and_nothing_is_saved() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let moved = |keys: Vec<Event>| effort_run(&["provider claude"], [command("effort"), keys].concat());
    let cursor = |run: &EffortRun| modal_row(&run.frame, "❯ ").split("│ ❯ ").nth(1).unwrap().split_whitespace().next().unwrap().to_owned();
    assert_eq!(cursor(&moved(vec![])), "high");
    assert_eq!(cursor(&moved(vec![press(KeyCode::Up)])), "medium");
    assert_eq!(cursor(&moved(vec![press(KeyCode::Char('k')), press(KeyCode::Char('k')), press(KeyCode::Up)])), "low", "it clamps at the first row");
    assert_eq!(cursor(&moved(vec![press(KeyCode::Char('j')), press(KeyCode::Down)])), "max");
    assert_eq!(cursor(&moved(downs(9))), "default", "it clamps at the last row");
    let first = moved(vec![]).frame;
    let at = |needle: &str, kind: MouseEventKind| {
        let (y, row) = first.lines().enumerate().find(|(_, l)| l.contains(&format!("│ {needle}"))).unwrap();
        let column = row[..row.find(&format!("│ {needle}")).unwrap()].chars().count() as u16 + 2;
        Event::Mouse(MouseEvent { kind, column, row: y as u16, modifiers: KeyModifiers::NONE })
    };
    let clicked = moved(vec![at("  max", MouseEventKind::Down(MouseButton::Left))]);
    assert_eq!(cursor(&clicked), "max", "a click moves the cursor without choosing");
    assert!(clicked.efforts.is_empty() && clicked.audits == 0);
    assert_eq!(cursor(&moved(vec![at("❯ high", MouseEventKind::ScrollDown)])), "xhigh", "a wheel notch is one row");
    assert_eq!(cursor(&moved(vec![at("❯ high", MouseEventKind::ScrollUp)])), "medium");
    let outside = moved(vec![Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 0, row: 0, modifiers: KeyModifiers::NONE })]);
    the_modal_is_closed(&outside.frame);
}

#[test]
fn the_effort_picker_in_a_short_terminal_clips_keeps_the_cursor_and_says_what_is_hidden() {
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = command("provider claude");
    events.extend(command("effort"));
    events.extend(downs(3)); // xhigh, max, default
    events.push(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(50, 8)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let frame = screen(&terminal);
    assert!(frame.lines().any(|l| l.contains("❯ default")), "the cursor on the last row stays visible\n{frame}");
    assert!(frame.contains(" 6/6 ") && frame.contains('┃'), "where the window is in the list\n{frame}");
    assert!(frame.lines().all(|l| l.chars().count() <= 50), "{frame}");
}

#[test]
fn effort_opens_from_the_popup_and_from_a_trailing_space_and_the_text_forms_still_answer_in_the_chat() {
    // `/` + four Downs picks «effort»; Enter fills the command, then its first contextual level.
    let mut events = vec![press(KeyCode::Char('/'))];
    events.extend(downs(4));
    events.extend([press(KeyCode::Enter), press(KeyCode::Enter)]);
    let run = effort_run(&["provider claude"], events.clone());
    the_modal_is_closed(&run.frame);
    assert!(run.frame.contains("/effort low"), "from the popup:\n{}", run.frame);
    assert!(run.efforts.is_empty() && run.audits == 0, "completion saves nothing");
    events.push(press(KeyCode::Enter));
    let run = effort_run(&["provider claude"], events);
    assert_eq!((run.efforts.get("claude").map(String::as_str), run.audits), (Some("low"), 1), "the next Enter executes the filled value");
    let run = effort_run(&["provider claude"], command("effort "));
    the_modal_is_closed(&run.frame);
    assert!(run.frame.contains("/effort low"), "with a trailing space:\n{}", run.frame);
    assert!(run.efforts.is_empty() && run.audits == 0, "a trailing space offers completion without saving");
    for line in ["effort high", "effort default"] {
        let run = effort_run(&["provider claude"], command(line));
        the_modal_is_closed(&run.frame);
        assert!(run.frame.contains("Esfuerzo de claude:"), "{line}: the answer is a chat line\n{}", run.frame);
    }
    let run = effort_run(&["provider claude"], command("effort max"));
    assert_eq!((run.efforts.get("claude").map(String::as_str), run.audits), (Some("max"), 1), "the typed level is saved as before");
}

#[test]
fn the_provider_and_model_pickers_behave_as_before_around_the_effort_picker() {
    let run = effort_run(&["provider claude"], [command("effort"), vec![press(KeyCode::Esc)], command("model")].concat());
    assert!(run.frame.contains("Proveedor") && run.frame.contains("╭ Proveedor ─") && !run.frame.contains("Esfuerzo ·"), "{}", run.frame);
    let mut events = open_models_of("claude");
    events.push(press(KeyCode::Esc));
    let run = effort_run(&[], events);
    assert!(run.frame.contains("Proveedor") && run.frame.contains("╭ Proveedor ─"), "Esc in the model step still goes back to the providers\n{}", run.frame);
    assert!(run.efforts.is_empty());
}

// ---- tui-constelacion S8, terminal-manager S10: closing the help does nothing else, with a chat behind it ----

#[test]
fn esc_on_the_help_closes_it_and_never_cancels_the_running_turn() {
    let open = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Char('?')]);
    assert!(open.contains("╭ Ayuda ─") && !open.contains("cancelando"), "the help is open and the turn runs:\n{open}");
    let closed = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Char('?'), KeyCode::Esc]);
    assert!(!closed.contains("╭ Ayuda ─") && !closed.contains("cancelando"), "Esc closed the help and that is all it did:\n{closed}");
    // With the help gone Esc still leaves the running response alone.
    let cancelled = frame_with_a_running_turn_and_the_fleet_after(&[KeyCode::Char('?'), KeyCode::Esc, KeyCode::Esc]);
    assert!(!cancelled.contains("cancelando"), "{cancelled}");
}

#[test]
fn closing_the_help_never_reopens_the_picker_a_saved_model_left_in_its_second_step() {
    // `m`, AGY, its first model: saved, and the picker closes while it still remembers the model step it was in.
    let chosen = || {
        let mut events = vec![press(KeyCode::Char('m'))];
        events.extend(down_to("agy"));
        events.extend([press(KeyCode::Enter), press(KeyCode::Enter)]);
        events
    };
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let mut events = chosen();
    events.push(press(KeyCode::Char('?')));
    let open = run_chat(panel, events);
    assert!(open.contains("╭ Ayuda ─") && !open.contains("Enter guarda"), "the help opens from navigation, alone\n{open}");
    for close in [KeyCode::Char('q'), KeyCode::Esc] {
        let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let mut events = chosen();
        events.extend([press(KeyCode::Char('?')), press(close)]);
        let closed = run_chat(panel, events);
        assert!(!closed.contains("╭ Ayuda ─") && !closed.contains("Enter guarda") && !closed.contains("╭ Proveedor ─"), "{close:?}: no window is left on screen\n{closed}");
        assert!(closed.lines().last().map(input_part).unwrap().starts_with(" NORMAL "), "{close:?}\n{closed}");
        assert!(header_row(&closed).contains("✦ AETHER · agy"), "{close:?}: the model had been saved, so the picker was left in its model step\n{closed}");
    }
}

// ---------- tui-five-adjustments S2: the quota panel draws the same before and after the chat opens ----------

#[test]
fn the_quota_panel_draws_the_same_lines_before_and_after_the_chat_opens() {
    for (w, h) in [(100, 30), (120, 34), (131, 40), (160, 48), (80, 24)] {
        let day = last_screen(w, h, vec![ctrl_c()]);
        let chat = last_screen(w, h, vec![press(KeyCode::Char('i')), ctrl_c()]);
        // Where the loop draws the quota panel: the radar and the quota panel as tall as what they show (`sync_fit`, with
        // no board and no reading here).
        let quota = |chat: bool| {
            let mut state = State::default();
            if chat {
                state.handle(KeyEvent::from(KeyCode::Char('i')));
            }
            sync_fit(&mut state, Rect::new(0, 0, w, h), None, None);
            match screen_for(Rect::new(0, 0, w, h), &state) {
                Screen::Panels(p) => p.quota,
                other => panic!("{other:?}"),
            }
        };
        let cut = |text: &str, r: Rect| -> Vec<String> {
            text.lines().skip(usize::from(r.y)).take(usize::from(r.height)).map(|l| l.chars().skip(usize::from(r.x)).take(usize::from(r.width)).collect()).collect()
        };
        assert!(day.contains("Cuotas") && chat.contains("Cuotas"));
        assert_eq!(cut(&day, quota(false)), cut(&chat, quota(true)), "{w}x{h}\n{day}\n{chat}");
    }
}

// ---------- tui-five-adjustments S4: every queued key is typed, and a burst is drawn once ----------

fn release(code: KeyCode) -> Event {
    Event::Key(key(code, KeyModifiers::NONE, KeyEventKind::Release))
}

/// An event source over a script where `None` is the moment the input queue is empty (an idle tick, or the end of a
/// burst of queued events). The queue stays empty for every zero-wait read after it, as a real one does until the loop
/// waits again: a look ahead (`keystroke_paste`) that finds it empty leaves the loop the same empty queue to draw on.
/// A `None` is a pause: it outlasts a paste's wait for more (`PASTE_GRACE`), as a person's next key does. A `gap()` is
/// the moment Windows Terminal leaves the queue empty inside a paste: that wait reads the event after it.
/// Keys are handed over as they are (a Ctrl+C is the real key, terminal-manager S7); a loop that waits for more after the
/// script ends panics instead of hanging.
fn scripted(script: Vec<Option<Event>>) -> impl FnMut(Duration) -> io::Result<Option<Event>> {
    let mut queue: VecDeque<Option<Event>> = script.into();
    // The last read found nothing, and that nothing is a pause rather than a gap.
    let (mut empty, mut pause) = (false, false);
    move |wait: Duration| {
        if empty && (wait.is_zero() || (pause && wait == PASTE_GRACE)) {
            return Ok(None);
        }
        assert!(!queue.is_empty() || wait.is_zero(), "the loop waited past the end of the script without quitting");
        let item = queue.pop_front().flatten();
        let gap = item == gap();
        let event = item.filter(|_| !gap);
        empty = event.is_none();
        pause = empty && !gap;
        Ok(event)
    }
}

/// In a `scripted` script: the queue empty for a moment inside a paste, shorter than `PASTE_GRACE` (an event the loop
/// never sees: `scripted` hands over nothing for it).
fn gap() -> Option<Event> {
    Some(Event::Resize(0, 0))
}

/// Runs the loop over a `scripted` script and returns the last frame and how many frames were drawn.
fn burst_run(script: Vec<Option<Event>>) -> (String, usize) {
    // A last quiet moment, so the last burst is drawn before the quit (which draws nothing).
    let script = [script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut draws = 0;
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, None, || {}, || draws += 1).unwrap();
    (screen(&terminal), draws)
}

/// Each character as a keyboard sends it: a press, then its release.
fn typed(text: &str) -> Vec<Option<Event>> {
    text.chars().flat_map(|c| [Some(press(KeyCode::Char(c))), Some(release(KeyCode::Char(c)))]).collect()
}

#[test]
fn keys_that_queue_up_while_a_frame_is_drawn_are_all_typed_and_drawn_once() {
    let text = "el veloz murciélago hindú comía feliz cardillo y kiwi";
    let script = [vec![Some(press(KeyCode::Char('i'))), None], typed(text), vec![None]].concat();
    let (frame, draws) = burst_run(script);
    assert!(frame.lines().last().map(input_part).unwrap().contains(&format!("❯ {text}")), "every character is in the input:\n{frame}");
    assert_eq!(draws, 3, "the first frame, the focus, then one frame for the whole burst");
}

#[test]
fn an_enter_inside_a_pasted_burst_is_a_line_break_and_sends_nothing() {
    // Windows Terminal pastes as keystrokes: a line break arrives as Enter with the rest of the text already queued.
    // terminal-manager S2: the break is kept (it was a space, tui-five-adjustments S4), and the bar grows a row for it.
    let script = [vec![Some(press(KeyCode::Char('i'))), None], typed("linea uno"), vec![Some(press(KeyCode::Enter)), Some(release(KeyCode::Enter))], typed("linea dos"), vec![None]].concat();
    let (frame, _) = burst_run(script);
    let rows: Vec<&str> = frame.lines().collect();
    assert!(rows[28].contains("❯ linea uno") && rows[29].contains("  linea dos") && !rows[29].contains('❯'), "{frame}");
}

#[test]
fn an_enter_with_nothing_typed_behind_it_still_sends_the_line() {
    for tail in [vec![None], vec![Some(release(KeyCode::Enter)), None]] {
        let script = [vec![Some(press(KeyCode::Char('i'))), None], typed("hola"), vec![None, Some(press(KeyCode::Enter))], tail].concat();
        let (frame, _) = burst_run(script);
        assert!(!frame.lines().last().map(input_part).unwrap().contains("hola"), "the line was sent and the input is empty again:\n{frame}");
    }
}

/// A line of a paste as Windows Terminal types it: its keys, its Enter, then a moment with nothing queued.
fn pasted_line(text: &str) -> Vec<Option<Event>> {
    [typed(text), vec![Some(press(KeyCode::Enter)), Some(release(KeyCode::Enter)), gap()]].concat()
}

#[test]
fn a_paste_with_the_queue_empty_after_each_line_stays_one_paste_and_sends_nothing() {
    // Measured in Windows Terminal: a 10.8 KB paste arrived as keys over 1.5 s, the queue empty for a moment (1 ms at
    // most) right after every line's Enter. That moment ended the paste there and its Enter sent the first line.
    let script = [vec![Some(press(KeyCode::Char('i'))), None], pasted_line("linea uno"), typed("linea dos"), vec![None]].concat();
    let (frame, _) = burst_run(script);
    let rows: Vec<&str> = frame.lines().collect();
    assert!(rows[28].contains("❯ linea uno") && rows[29].contains("  linea dos") && !rows[29].contains('❯'), "both lines wait in the input:\n{frame}");
}

/// An engine whose launch choice is open, which keeps the models chosen on it and starts nothing.
#[derive(Default)]
struct Launching {
    chosen: std::sync::Mutex<Vec<String>>,
    cloud_available: bool,
    /// When the choice was first seen on the screen.
    shown: std::sync::OnceLock<std::time::Instant>,
}
impl chat::Engine for Launching {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {}
    fn launch_selection(&self) -> Option<crate::aether::LaunchSelection> {
        let models = ["gpt-6.2-astra", "gpt-6.2-sol"].map(str::to_owned).to_vec();
        Some(crate::aether::LaunchSelection { id: "launch".into(), program: "codex".into(), models, catalog_available: true, cloud_available: self.cloud_available, ..Default::default() })
    }
    fn hold_launch_selection(&self, _: &str) { self.shown.get_or_init(std::time::Instant::now); }
    fn choose_launch_for(&self, _: &str, launch: &provider::Launch) -> Result<crate::aether::ChosenLaunch, String> {
        self.chosen.lock().unwrap().push(launch.model.clone());
        Err("aquí no se inicia nada".into())
    }
}

/// 2026-12-26: Enter on the launch choice starts the agent and nothing is asked after it. The choice opens by itself, so a
/// text pasted for the chat, which Windows Terminal types as keys, must not answer it with its line breaks.
#[test]
fn a_text_pasted_over_a_launch_choice_launches_nothing_and_the_keys_of_the_user_still_do() {
    let enter = || vec![None, Some(press(KeyCode::Enter)), None, None];
    let pasted = |lines: &[&str]| lines.iter().flat_map(|line| pasted_line(line)).collect::<Vec<_>>();
    for (cloud_available, keys, chosen) in [
        (false, [pasted(&["corrige el pie"]), enter()].concat(), &["gpt-6.2-astra"][..]),
        (false, pasted(&["corrige el pie", "y el buscador"]), &[]),
        (false, [pasted(&["corrige el pie"]), typed("y el buscador")].concat(), &[]),
        // One that begins with empty lines: each has its moment with nothing behind it, as the user's own Enter.
        (false, pasted(&["", "corrige el pie"]), &[]),
        (false, [pasted(&["", ""]), typed("corrige el pie")].concat(), &[]),
        // What was typed while the loop was busy comes together too, and is still the keys it was.
        (false, [vec![Some(press(KeyCode::Char('/'))), None], typed("sol"), enter()].concat(), &["gpt-6.2-sol"]),
        (false, [typed("jj"), enter()].concat(), &["gpt-6.2-sol"]),
        // A paste stays inert on the location step; the next explicit Enter only chooses local, never the model.
        (true, [pasted(&["corrige el pie"]), enter()].concat(), &[]),
        // Two explicit Enters then exercise location followed by the unchanged local model step.
        (true, [enter(), enter()].concat(), &["gpt-6.2-astra"]),
    ] {
        let engine = Arc::new(Launching { cloud_available, ..Launching::default() });
        let (_events, rx) = std::sync::mpsc::channel();
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let start = std::time::Instant::now();
        let mut rest = scripted([keys, vec![None, None, Some(scripted_quit())]].concat());
        let source = |wait: Duration| {
            // The choice takes no key until it has been on the screen for a while (`Picker::takes_key`).
            if engine.shown.get().is_some_and(|at| at.elapsed() >= Duration::from_millis(600)) { return rest(wait); }
            assert!(start.elapsed() < Duration::from_secs(20), "the choice never opened");
            std::thread::sleep(wait.min(Duration::from_millis(10)));
            Ok(None)
        };
        run_loop_chat(&mut terminal, source, || None, |_| None, Some(Panel::new(engine.clone(), rx)), || {}, || {}).unwrap();
        assert_eq!(*engine.chosen.lock().unwrap(), chosen, "{}", screen(&terminal));
    }
}

/// The pane attached on the hosted terminal showing `snapshot`; once it shows it, the loop reads `script` as `scripted`
/// hands it over, a run of keys on zero-wait reads included (a paste Windows Terminal types). Returns the host.
fn attached_burst_run(snapshot: &[u8], script: Vec<Option<Event>>) -> terminal_view::FakeHost {
    let host = terminal_view::FakeHost::start(vec![hosted("exact-host-id")], &[("exact-host-id", snapshot)]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("exact-host-id")], crate::collector::now_ms());
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    let mut opened = false;
    let mut rest = scripted([script, vec![None, Some(scripted_quit())]].concat());
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(10), "stuck: {:?}", host.ops());
        if !std::mem::replace(&mut opened, true) {
            return Ok(Some(press(KeyCode::Char('o'))));
        }
        // The client hands the snapshot to the pane before the attach's reply, and the worker lists again only after
        // that reply: a second `list` proves the pane shows it and takes keys.
        if host.count("list") < 2 {
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            return Ok(None);
        }
        let event = rest(wait)?;
        // The pane's worker writes on its own thread: the quit waits until the host has seen no new write for a while.
        if event.as_ref() == Some(&scripted_quit()) {
            let mut seen = host.writes().len();
            loop {
                std::thread::sleep(Duration::from_millis(60));
                let now = host.writes().len();
                if std::mem::replace(&mut seen, now) == now {
                    break;
                }
            }
        }
        Ok(event)
    };
    let (_events, rx) = std::sync::mpsc::channel();
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(Panel::new(std::sync::Arc::new(Quiet), rx)), || {}, || {}, board, host.config()).unwrap();
    host
}

#[test]
fn a_multi_line_paste_typed_into_an_attached_terminal_reaches_the_child_as_one_paste_its_enters_included() {
    // One key at a time, every Enter of the paste reached the child: a hosted agent sent the first line on its own.
    let script = [pasted_line("linea uno"), pasted_line("linea dos")].concat();
    let host = attached_burst_run(b"prompt> \x1b[?2004h", script.clone());
    assert_eq!(host.writes(), vec![b"\x1b[200~linea uno\rlinea dos\r\x1b[201~".to_vec()], "one write, bracketed as the child asked");
    // A child that never asked for bracketed paste gets it unbracketed, still in one write, as a terminal pastes it.
    let host = attached_burst_run(b"prompt> ", script);
    assert_eq!(host.writes(), vec![b"linea uno\rlinea dos\r".to_vec()]);
}

#[test]
fn a_long_one_line_paste_typed_into_an_attached_terminal_is_one_write_and_its_last_enter_stays_a_key() {
    // 320 keys one at a time overflowed the pane's queue (64), and the keys past it were refused.
    let text = "palabra ".repeat(40);
    let script = [typed(&text), vec![Some(press(KeyCode::Enter)), Some(release(KeyCode::Enter))]].concat();
    let host = attached_burst_run(b"prompt> \x1b[?2004h", script);
    assert_eq!(host.writes(), vec![text.as_bytes().to_vec(), b"\r".to_vec()], "the text as typed, unbracketed, then the Enter it ended with");
}

#[test]
fn keys_queued_in_an_attached_terminals_history_mode_move_through_it_and_never_reach_the_child() {
    let script = [vec![Some(ctrl('b')), None, Some(press(KeyCode::Char('['))), None], typed("kkjjq"), vec![None]].concat();
    let host = attached_burst_run(b"prompt> \x1b[?2004h", script);
    assert!(host.writes().is_empty(), "{:?}", host.writes());
}

// ---------- tui-five-adjustments S5: select, copy and paste inside the app ----------

fn mouse_at(kind: crossterm::event::MouseEventKind, column: u16, row: u16) -> Option<Event> {
    Some(Event::Mouse(crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }))
}

/// `burst_run` with a chat panel that has no chat (its notes are drawn), keeping the terminal for the cells' styles.
fn clip_run(script: Vec<Option<Event>>) -> Terminal<TestBackend> {
    let script = [script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(Panel::no_session()), || {}, || {}).unwrap();
    terminal
}

#[test]
fn a_drag_copies_the_text_under_it_to_the_clipboard_and_leaves_it_highlighted() {
    use crossterm::event::{MouseButton, MouseEventKind};
    clipboard::set("antes").unwrap();
    // Row 0 is the telemetry bar: « ✦ AETHER │ …», so columns 3 to 8 hold «AETHER». Windows Terminal sends no drag
    // events, only the press and the release, so these two are the whole gesture.
    let terminal = clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Left), 3, 0), mouse_at(MouseEventKind::Up(MouseButton::Left), 8, 0)]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("AETHER"));
    let buf = terminal.backend().buffer();
    let reversed: Vec<u16> = (0..20).filter(|x| buf[(*x, 0)].modifier.contains(ratatui::style::Modifier::REVERSED)).collect();
    assert_eq!(reversed, (3..=8).collect::<Vec<u16>>(), "the selection stays highlighted");
    let frame = screen(&terminal);
    assert!(aether_note(&frame).contains("Copiado al portapapeles"), "{frame}");
    // A drag event, where the host sends one, moves the free end the same way; the selection spans rows in reading order.
    clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Left), 3, 0), mouse_at(MouseEventKind::Drag(MouseButton::Left), 5, 0), mouse_at(MouseEventKind::Up(MouseButton::Left), 5, 0)]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("AET"));
}

#[test]
fn a_click_copies_nothing_and_a_key_clears_the_highlight() {
    use crossterm::event::{MouseButton, MouseEventKind};
    clipboard::set("antes").unwrap();
    clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Left), 3, 0), mouse_at(MouseEventKind::Up(MouseButton::Left), 3, 0)]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("antes"), "a click is not a selection");
    let terminal = clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Left), 3, 0), mouse_at(MouseEventKind::Up(MouseButton::Left), 8, 0), None, Some(press(KeyCode::Char('j')))]);
    let buf = terminal.backend().buffer();
    assert!((0..120).all(|x| !buf[(x, 0)].modifier.contains(ratatui::style::Modifier::REVERSED)), "the next key ends the selection");
}

#[test]
fn a_right_click_and_ctrl_v_paste_the_clipboard_into_the_input() {
    use crossterm::event::{MouseButton, MouseEventKind};
    clipboard::set("hola\r\nmundo\r\n").unwrap();
    // From navigation focus: the right click focuses the input, like a click on AETHER, and types the text, its line break
    // kept and the one at its end dropped (terminal-manager S2).
    let two_rows = |frame: &str| {
        let rows: Vec<&str> = frame.lines().collect();
        rows[28].contains("❯ hola") && rows[29].trim_end().ends_with("  mundo")
    };
    let frame = screen(&clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Right), 60, 12)]));
    assert!(two_rows(&frame), "{frame}");
    let ctrl_v = Some(Event::Key(key(KeyCode::Char('v'), KeyModifiers::CONTROL, KeyEventKind::Press)));
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, ctrl_v]));
    assert!(two_rows(&frame), "{frame}");
    // A right click ends a selection on screen, the highlight included.
    let terminal = clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Left), 3, 0), mouse_at(MouseEventKind::Up(MouseButton::Left), 8, 0), None, mouse_at(MouseEventKind::Down(MouseButton::Right), 60, 12)]);
    let buf = terminal.backend().buffer();
    assert!((0..120).all(|x| !buf[(x, 0)].modifier.contains(ratatui::style::Modifier::REVERSED)), "the right click ends the selection");
    // An empty clipboard pastes nothing and a right click then changes nothing.
    clipboard::set("").unwrap();
    let frame = screen(&clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Right), 60, 12)]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("NORMAL"), "{frame}");
}

// ---------- terminal-manager S3: an image on the clipboard becomes an [Image #N] chip ----------

/// A 2×2 24-bit bottom-up DIB, as Windows hands a copied picture over.
fn tiny_dib() -> Vec<u8> {
    let mut dib = vec![0u8; 40];
    dib[0] = 40;
    dib[4] = 2;
    dib[8] = 2;
    dib[12] = 1;
    dib[14] = 24;
    dib.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0]);
    dib
}

/// A data root of its own under the test temp for `save_image`, removed with the value.
struct PasteRoot(std::path::PathBuf);
impl PasteRoot {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aether-tui-pastes-{}", uuid::Uuid::new_v4()));
        clipboard::set_pastes_root(Some(root.clone()));
        PasteRoot(root)
    }
    /// The images saved so far, by name.
    fn saved(&self) -> Vec<std::path::PathBuf> {
        let mut files: Vec<_> = std::fs::read_dir(self.0.join(clipboard::PASTES)).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default();
        files.sort();
        files
    }
}
impl Drop for PasteRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn alt_v() -> Option<Event> {
    Some(Event::Key(key(KeyCode::Char('v'), KeyModifiers::ALT, KeyEventKind::Press)))
}

#[test]
fn alt_v_saves_the_clipboard_image_as_a_png_and_enter_sends_its_marker_with_the_absolute_path_apart() {
    let root = PasteRoot::new();
    clipboard::set("").unwrap();
    clipboard::set_image(tiny_dib());
    let script = vec![Some(press(KeyCode::Char('i'))), None, alt_v()];
    let (frame, said) = said_run(script.clone());
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ [Image #1]") && said.is_empty(), "{frame}");
    let saved = root.saved();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(saved[0].starts_with(root.0.join(clipboard::PASTES)) && saved[0].is_absolute());
    assert_eq!(&std::fs::read(&saved[0]).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    let (frame, said, images) = said_images_run([script, vec![None, Some(press(KeyCode::Enter))]].concat());
    let second = root.saved().into_iter().find(|p| *p != saved[0]).expect("a second paste is a second file");
    // The words carry the marker; the engine gets the saved file's path apart (keys rule 14).
    assert_eq!(said, ["[Imagen #1]"]);
    assert_eq!(images, [vec![second.to_string_lossy().into_owned()]], "the chip's file goes to the engine");
    assert!(!frame.contains("No adjunté"), "a good PNG is not refused:\n{frame}");
}

#[test]
fn a_pasted_or_dropped_image_path_becomes_a_chip_and_other_paths_stay_text() {
    let root = PasteRoot::new();
    let dir = root.0.join("dropped");
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("captura de pantalla.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let notes = dir.join("notas.txt");
    std::fs::write(&notes, "hola").unwrap();
    let path = png.to_string_lossy().into_owned();
    // Windows Terminal quotes a dropped path that holds a blank.
    let (frame, said, images) = said_images_run(vec![
        Some(press(KeyCode::Char('i'))), None, Some(Event::Paste(format!("\"{path}\""))), None, Some(press(KeyCode::Enter)),
    ]);
    assert_eq!((said, images), (vec!["[Imagen #1]".to_owned()], vec![vec![path.clone()]]), "{frame}");
    // A path among other words is attached too, and stays where it was written.
    let (_, said, images) = said_images_run(vec![Some(press(KeyCode::Char('i'))), None, Some(Event::Paste(format!("mira {path}"))), None, Some(press(KeyCode::Enter))]);
    assert_eq!((said, images), (vec![format!("mira {path} [Imagen #1]")], vec![vec![path.clone()]]));
    // Several files dropped at once are as many chips.
    let other = dir.join("b.webp");
    std::fs::write(&other, b"RIFF0000WEBPrest").unwrap();
    let other = other.to_string_lossy().into_owned();
    let (_, said, images) = said_images_run(vec![Some(press(KeyCode::Char('i'))), None, Some(Event::Paste(format!("\"{path}\" {other}"))), None, Some(press(KeyCode::Enter))]);
    assert_eq!((said, images), (vec!["[Imagen #1] [Imagen #2]".to_owned()], vec![vec![path.clone(), other]]));
    // A text file, or a relative or missing path, is text (prefix avoids `/` being parsed as a slash command on Unix).
    for path in [notes.to_string_lossy().into_owned(), "captura.png".to_owned(), dir.join("no-esta.png").to_string_lossy().into_owned()] {
        let paste = format!("ver {path}");
        let (_, said, images) = said_images_run(vec![Some(press(KeyCode::Char('i'))), None, Some(Event::Paste(paste.clone())), None, Some(press(KeyCode::Enter))]);
        assert_eq!((said, images), (vec![paste.clone()], vec![Vec::<String>::new()]), "{paste}");
    }
}

#[test]
fn ctrl_v_and_a_right_click_paste_an_image_when_the_clipboard_has_no_text() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let root = PasteRoot::new();
    clipboard::set_image(tiny_dib());
    // From navigation focus a right click focuses the input, as it does for text.
    let frame = screen(&clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Right), 60, 12)]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ [Image #1]"), "{frame}");
    clipboard::set_image(tiny_dib());
    let ctrl_v = Some(Event::Key(key(KeyCode::Char('v'), KeyModifiers::CONTROL, KeyEventKind::Press)));
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, ctrl_v]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ [Image #1]"), "{frame}");
    assert_eq!(root.saved().len(), 2);
}

/// Windows Terminal takes the press of Ctrl+V for its own paste, which does nothing with a picture: only the release gets here.
#[test]
fn the_release_of_a_ctrl_v_the_terminal_kept_pastes_an_image_and_nothing_else() {
    let root = PasteRoot::new();
    let v = |modifiers, kind| Some(Event::Key(key(KeyCode::Char('v'), modifiers, kind)));
    let chips = |script: Vec<Option<Event>>| screen(&clip_run([vec![Some(press(KeyCode::Char('i'))), None], script].concat())).matches("[Image #").count();
    clipboard::set_image(tiny_dib());
    assert_eq!(chips(vec![v(KeyModifiers::CONTROL, KeyEventKind::Release)]), 1);
    assert_eq!(chips(vec![v(KeyModifiers::NONE, KeyEventKind::Release)]), 1, "Ctrl was let go first");
    // A press that did arrive is the paste, or the letter, and its release is nothing.
    assert_eq!(chips(vec![v(KeyModifiers::CONTROL, KeyEventKind::Press), v(KeyModifiers::CONTROL, KeyEventKind::Release)]), 1);
    assert_eq!(chips(typed("vivo")), 0);
    assert_eq!(root.saved().len(), 3);
    // With text on the clipboard the terminal already pasted it.
    clipboard::set("hola").unwrap();
    clipboard::set_image(tiny_dib());
    assert_eq!(chips(vec![v(KeyModifiers::CONTROL, KeyEventKind::Release)]), 0);
    // Nothing is pasted while the radar has the keys.
    clipboard::set("").unwrap();
    clipboard::set_image(tiny_dib());
    assert!(!screen(&clip_run(vec![v(KeyModifiers::CONTROL, KeyEventKind::Release)])).contains("[Image"));
    assert_eq!(root.saved().len(), 3);
}

/// docs/aether-images.md: `/adjuntar` alone (what «+ Adjuntar» runs) opens the picker and its files are the message's; with
/// a path, that file. The line being written stays.
#[test]
fn adjuntar_attaches_the_files_of_the_picker_or_the_one_named() {
    use attachments::dialog::choose;
    let root = PasteRoot::new();
    std::fs::create_dir_all(&root.0).unwrap();
    let file = |name: &str| { let path = root.0.join(name); std::fs::write(&path, b"\x89PNG\r\n\x1a\nrest").unwrap(); path.to_string_lossy().into_owned() };
    let (a, b) = (file("a.png"), file("dos palabras.png"));
    let wait = || vec![None, None];
    let typed_command = |line: &str| [vec![Some(press(KeyCode::Char('i')))], command(line).into_iter().map(Some).collect(), vec![None]].concat();
    choose(Ok(vec![a.clone(), b.clone()]));
    let (frame, _, images) = said_images_run([typed_command("adjuntar"), wait(), chars("mira").into_iter().map(Some).collect(), vec![None, Some(press(KeyCode::Enter))]].concat());
    assert_eq!(images, [vec![a.clone(), b.clone()]], "{frame}");
    let (frame, said, images) = said_images_run([typed_command(&format!("adjuntar \"{b}\"")), vec![Some(press(KeyCode::Enter))]].concat());
    assert_eq!((said, images), (vec!["[Imagen #1]".to_owned()], vec![vec![b.clone()]]), "{frame}");
    // Dragged into the command: the paths are its arguments, one or several.
    let pasted = |paste: String| [vec![Some(press(KeyCode::Char('i')))], chars("/adjuntar ").into_iter().map(Some).collect(), vec![None, Some(Event::Paste(paste)), None, Some(press(KeyCode::Enter)), None, None, Some(press(KeyCode::Enter))]].concat();
    for (paste, files) in [(format!("\"{b}\""), vec![b.clone()]), (format!("\"{b}\" {a}"), vec![b.clone(), a.clone()])] {
        let (frame, _, images) = said_images_run(pasted(paste));
        assert_eq!(images, [files], "{frame}");
    }
    let frame = said_run(typed_command("adjuntar nada.png")).0;
    assert!(aether_note(&frame).contains("No encontré esa imagen"), "{frame}");
    // Cancelled: nothing. It could not open: what else works.
    choose(Ok(Vec::new()));
    let frame = said_run([typed_command("adjuntar"), wait()].concat()).0;
    assert!(!frame.contains("[Image") && !frame.contains("No se pudo"), "{frame}");
    choose(Err(()));
    let frame = said_run([typed_command("adjuntar"), wait()].concat()).0;
    assert!(aether_note(&frame).contains("arrastra la imagen"), "{frame}");
}

/// The images of the line are listed over it, and a click on the ✕ takes one out.
#[test]
fn the_composer_lists_the_images_over_the_text_and_a_click_removes_one() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let root = PasteRoot::new();
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("captura.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let script = vec![Some(press(KeyCode::Char('i'))), None, Some(Event::Paste(path.to_string_lossy().into_owned())), None];
    let frame = said_run(script.clone()).0;
    let rows: Vec<&str> = frame.lines().collect();
    let y = rows.iter().position(|row| row.contains("#1 captura.png") && row.contains('✕')).unwrap_or_else(|| panic!("{frame}"));
    assert!(rows[y + 1].contains("[Image #1]"), "right over the text: {frame}");
    let x = rows[y].chars().position(|c| c == '✕').unwrap();
    let frame = said_run([script, vec![mouse_at(MouseEventKind::Down(MouseButton::Left), x as u16, y as u16)]].concat()).0;
    assert!(!frame.contains("captura.png") && !frame.contains("[Image #1]"), "{frame}");
}

#[test]
fn a_right_click_pastes_text_before_an_image_and_alt_v_the_image_before_text() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let root = PasteRoot::new();
    // Excel and Word copy a picture of their text with it: the right click keeps pasting the text, as it did.
    clipboard::set("hola").unwrap();
    clipboard::set_image(tiny_dib());
    let frame = screen(&clip_run(vec![mouse_at(MouseEventKind::Down(MouseButton::Right), 60, 12)]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ hola"), "{frame}");
    assert!(root.saved().is_empty(), "nothing is saved for a text paste");
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, alt_v()]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ [Image #1]"), "{frame}");
}

#[test]
fn alt_v_pastes_text_as_ctrl_v_does_and_says_so_when_there_is_nothing() {
    clipboard::set("hola\r\nmundo").unwrap();
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, alt_v()]));
    let rows: Vec<&str> = frame.lines().collect();
    assert!(rows[28].contains("❯ hola") && rows[29].trim_end().ends_with("  mundo"), "{frame}");
    clipboard::set("").unwrap();
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, alt_v()]));
    assert!(aether_note(&frame).contains("El portapapeles no tiene ninguna imagen ni texto"), "{frame}");
}

#[test]
fn an_image_that_cannot_be_pasted_inserts_nothing_and_the_note_says_why() {
    let root = PasteRoot::new();
    // An 8-bit paletted picture: a layout the paste does not read.
    let mut paletted = tiny_dib();
    paletted[14] = 8;
    clipboard::set_image(paletted);
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, alt_v()]));
    assert!(aether_note(&frame).contains("formato que no se puede pegar"), "{frame}");
    assert!(!frame.contains("[Image"), "{frame}");
    assert!(root.saved().is_empty());
    // With no data root to write to, the image is not pasted either.
    clipboard::set_pastes_root(None);
    clipboard::set_image(tiny_dib());
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, alt_v()]));
    assert!(aether_note(&frame).contains("No se pudo guardar la imagen pegada"), "{frame}");
    assert!(!frame.contains("[Image"), "{frame}");
}

// ---------- terminal-manager S1, S2, S6: keystroke pastes, chips, the multiline bar and readline in the loop ----------

/// An engine that keeps every line it is sent, and the image paths of each, and answers at once.
#[derive(Default)]
struct Said(std::sync::Mutex<Vec<String>>, std::sync::Mutex<Vec<Vec<String>>>);
impl chat::Engine for Said {
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
        self.0.lock().unwrap().push(text.to_owned());
        self.1.lock().unwrap().push(Vec::new());
        Ok(())
    }
    fn say_with_images(&self, text: &str, images: &[String], _: Option<&str>, _: Option<&std::sync::OnceLock<bool>>) -> Result<(), String> {
        self.0.lock().unwrap().push(text.to_owned());
        self.1.lock().unwrap().push(images.to_vec());
        Ok(())
    }
    fn cancel(&self) {}
}

/// `burst_run` with a chat that keeps what it is sent: the last frame and the lines AETHER got.
fn said_run(script: Vec<Option<Event>>) -> (String, Vec<String>) {
    let (frame, said, _) = said_images_run(script);
    (frame, said)
}

/// `said_run` with the image paths each line carried.
fn said_images_run(script: Vec<Option<Event>>) -> (String, Vec<String>, Vec<Vec<String>>) {
    let engine = Arc::new(Said::default());
    let (_events, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(engine.clone(), rx);
    let script = [script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let said = engine.0.lock().unwrap().clone();
    let images = engine.1.lock().unwrap().clone();
    (screen(&terminal), said, images)
}

/// The keys of a paste as Windows Terminal types it: every character pressed and released, a line break as Enter.
fn typed_paste(text: &str) -> Vec<Option<Event>> {
    text.split('\n').enumerate().flat_map(|(i, line)| {
        let enter = if i == 0 { vec![] } else { vec![Some(press(KeyCode::Enter)), Some(release(KeyCode::Enter))] };
        [enter, typed(line)].concat()
    }).collect()
}

#[test]
fn a_keystroke_paste_of_three_lines_is_one_chip_and_enter_sends_it_expanded() {
    let pasted = "primera linea\nsegunda linea\ntercera linea";
    let script = [vec![Some(press(KeyCode::Char('i'))), None], typed_paste(pasted), vec![None]].concat();
    let (frame, said) = said_run(script.clone());
    let last = frame.lines().last().map(input_part).unwrap();
    assert!(last.contains("❯ [Pasted text #1 +2 lines]") && !frame.contains("segunda"), "one chip, never the text:\n{frame}");
    assert!(said.is_empty(), "no Enter of the paste sent anything: {said:?}");
    let (frame, said) = said_run([script, vec![Some(press(KeyCode::Enter))]].concat());
    assert_eq!(said, [pasted], "the chip went out as the exact pasted text");
    assert!(!frame.lines().last().map(input_part).unwrap().contains("Pasted"), "{frame}");
}

#[test]
fn a_trailing_enter_of_a_typed_burst_sends_it_and_a_lone_enter_still_sends() {
    // The user typed «hola» and Enter faster than a frame: the Enter has no text behind it, so it is the user's.
    let (_, said) = said_run([vec![Some(press(KeyCode::Char('i'))), None], typed("hola"), vec![Some(press(KeyCode::Enter)), Some(release(KeyCode::Enter))]].concat());
    assert_eq!(said, ["hola"]);
    let (_, said) = said_run([vec![Some(press(KeyCode::Char('i'))), None], typed("hola"), vec![None, Some(press(KeyCode::Enter))]].concat());
    assert_eq!(said, ["hola"]);
}

#[test]
fn a_bracketed_paste_and_the_clipboard_follow_the_same_chip_rule() {
    let pasted = "uno\ndos\ntres\ncuatro";
    let (frame, said) = said_run(vec![Some(press(KeyCode::Char('i'))), None, Some(Event::Paste(pasted.into())), None, Some(press(KeyCode::Enter))]);
    assert_eq!(said, [pasted], "{frame}");
    clipboard::set(pasted).unwrap();
    let ctrl_v = Some(Event::Key(key(KeyCode::Char('v'), KeyModifiers::CONTROL, KeyEventKind::Press)));
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, ctrl_v]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ [Pasted text #1 +3 lines]"), "{frame}");
}

#[test]
fn a_refused_message_comes_back_to_the_input_with_its_chip() {
    // No chat: the panel refuses the line, which comes back as it was typed.
    let script = [vec![Some(press(KeyCode::Char('i'))), None, Some(Event::Paste("a\nb\nc".into())), None], typed("!"), vec![None, Some(press(KeyCode::Enter))]].concat();
    let frame = screen(&clip_run(script));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ [Pasted text #1 +2 lines]!"), "{frame}");
}

#[test]
fn the_input_bar_grows_with_the_lines_up_to_six_rows_and_shrinks_after_sending() {
    let shift_enter = || Some(Event::Key(key(KeyCode::Enter, KeyModifiers::SHIFT, KeyEventKind::Press)));
    let mut script = vec![Some(press(KeyCode::Char('i'))), None];
    for n in 1..=8 {
        if n > 1 {
            script.extend([shift_enter(), None]);
        }
        script.extend([Some(press(KeyCode::Char('L'))), None, Some(press(KeyCode::Char(char::from(b'0' + n)))), None]);
    }
    let (frame, said) = said_run(script.clone());
    let rows: Vec<&str> = frame.lines().collect();
    assert!(said.is_empty());
    for (row, line) in (24..30).zip(3..=8) {
        assert!(rows[row].trim_end().ends_with(&format!("L{line}")), "row {row} shows line {line}:\n{frame}");
    }
    assert!(rows[24].contains(" INPUT ") && !rows[23].contains("L2") && !frame.contains("L1"), "six rows, the cursor's line in view:\n{frame}");
    assert!(!rows[29].contains('❯'), "a later line is indented under the prompt: {:?}", rows[29]);
    let (frame, said) = said_run([script, vec![Some(press(KeyCode::Enter))]].concat());
    assert_eq!(said, [(1..=8).map(|n| format!("L{n}")).collect::<Vec<_>>().join("\n")]);
    let rows: Vec<&str> = frame.lines().collect();
    assert!(rows[29].contains(" INPUT ") && rows[29].contains("escribe a AETHER"), "back to one row:\n{frame}");
}

#[test]
fn the_chip_is_drawn_highlighted_and_the_cursor_sits_after_its_label() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.paste("a");
    state.paste("x\ny\nz");
    state.paste("b");
    let mut terminal = drawn(120, 30, &state);
    let row = screen(&terminal).lines().last().map(input_part).unwrap().to_owned();
    assert!(row.starts_with(" INPUT  ❯ a[Pasted text #1 +2 lines]b"), "{row:?}");
    let buf = terminal.backend().buffer();
    let label_at = bar_x(buf, 29) + row.chars().position(|c| c == '[').unwrap() as u16;
    assert_eq!(buf[(label_at, 29)].bg, theme::PILL_BG, "the chip has its own background");
    assert_ne!(buf[(label_at - 1, 29)].bg, theme::PILL_BG, "the text before it does not");
    let end = label_at + "[Pasted text #1 +2 lines]b".chars().count() as u16;
    assert_eq!(terminal.get_cursor_position().unwrap(), Position::new(end, 29));
}

#[test]
fn the_history_search_shows_its_query_and_the_match_in_the_input_bar() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.accepted_message("git log --oneline");
    state.handle(key(KeyCode::Char('r'), KeyModifiers::CONTROL, KeyEventKind::Press));
    for c in "log".chars() {
        state.handle(KeyEvent::from(KeyCode::Char(c)));
    }
    // The keys of the search at the right end of the row (terminal-manager S10). At 134 columns the bar is the 78 cells of
    // AETHER's column: room for two of the keys (at 120 it is 70 and only the first stays).
    let row = words(screen(&drawn(134, 30, &state)).lines().last().map(input_part).unwrap());
    assert_eq!(row, "BUSCAR historial ❯ log git log --oneline Ctrl+R anterior Enter usar");
    assert_eq!(words(screen(&drawn(120, 30, &state)).lines().last().map(input_part).unwrap()), "BUSCAR historial ❯ log git log --oneline Ctrl+R anterior");
    state.handle(KeyEvent::from(KeyCode::Char('z')));
    let row = words(screen(&drawn(134, 30, &state)).lines().last().map(input_part).unwrap());
    assert_eq!(row, "BUSCAR historial ❯ logz sin coincidencias Ctrl+R anterior Enter usar");
}

#[test]
fn ctrl_l_clears_the_conversation_like_the_clear_command() {
    let store = Arc::new(FakeStore::default());
    let (_d, _db, panel) = key_chat(&store);
    let by_key = run_chat(panel, vec![press(KeyCode::Char('i')), Event::Key(key(KeyCode::Char('l'), KeyModifiers::CONTROL, KeyEventKind::Press))]);
    let (_d, _db, panel) = key_chat(&store);
    let typed = run_chat(panel, command("clear"));
    assert!(!aether_note(&typed).is_empty(), "{typed}");
    assert_eq!(aether_note(&by_key), aether_note(&typed), "{by_key}");
}

// ---------- terminal-manager S7: Ctrl+C clears, cancels, then quits on a second press; Ctrl+D quits on an empty input ----------

/// Runs the loop with no chat over a `scripted` script as it is, with no quit added (the script ends the loop itself),
/// and returns the last frame.
fn live_run(script: Vec<Option<Event>>) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, None, || {}, || {}).unwrap();
    screen(&terminal)
}

#[test]
fn ctrl_d_on_an_empty_input_arms_the_quit_and_a_second_ctrl_d_or_ctrl_c_quits() {
    let ctrl_d = || Some(Event::Key(key(KeyCode::Char('d'), KeyModifiers::CONTROL, KeyEventKind::Press)));
    let start = vec![Some(press(KeyCode::Char('i'))), None, ctrl_d(), None];
    let armed = live_run([start.clone(), vec![Some(scripted_quit())]].concat());
    assert_eq!(words(armed.lines().last().map(input_part).unwrap()), "INPUT Pulsa Ctrl+D otra vez para salir");
    live_run([start.clone(), vec![ctrl_d()]].concat());
    live_run([start, vec![Some(ctrl_c())]].concat());
    // With text, Ctrl+D does nothing, and the text stays.
    let kept = live_run(vec![Some(press(KeyCode::Char('i'))), None, Some(press(KeyCode::Char('a'))), None, ctrl_d(), None, Some(scripted_quit())]);
    assert!(kept.lines().last().map(input_part).unwrap().contains("❯ a"), "{kept}");
}

#[test]
fn another_key_between_the_two_presses_disarms_the_quit() {
    let script = vec![Some(press(KeyCode::Char('j'))), None, Some(ctrl_c()), None, Some(press(KeyCode::Char('j'))), None, Some(ctrl_c()), None, Some(scripted_quit())];
    let frame = live_run(script);
    assert_eq!(words(frame.lines().last().map(input_part).unwrap()), "NORMAL Pulsa Ctrl+C otra vez para salir", "armed again, not quit: {frame}");
    // A release of the key between them disarms nothing.
    live_run(vec![Some(ctrl_c()), Some(Event::Key(key(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Release))), None, Some(ctrl_c())]);
}

#[test]
fn ctrl_c_cancels_a_running_turn_and_the_next_presses_arm_and_quit_even_when_the_turn_ignores_the_stop() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    /// A turn that ignores the first stop: only a second cancel (the quit's) ends it.
    struct Stubborn {
        release: AtomicBool,
        cancels: AtomicUsize,
    }
    impl chat::Engine for Stubborn {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
            let start = std::time::Instant::now();
            while !self.release.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(())
        }
        fn cancel(&self) {
            if self.cancels.fetch_add(1, Ordering::SeqCst) >= 1 {
                self.release.store(true, Ordering::SeqCst);
            }
        }
    }
    let send = [vec![Some(press(KeyCode::Char('i'))), None], typed("hola"), vec![None, Some(press(KeyCode::Enter)), None]].concat();
    let run = |script: Vec<Option<Event>>| {
        let engine = Arc::new(Stubborn { release: AtomicBool::new(false), cancels: AtomicUsize::new(0) });
        let (_events, rx) = std::sync::mpsc::channel();
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(Panel::new(engine.clone(), rx)), || {}, || {}).unwrap();
        (screen(&terminal), engine.cancels.load(Ordering::SeqCst))
    };
    // The first press cancels (the panel says so), the second arms the quit although the turn still runs.
    let (frame, cancels) = run([send.clone(), vec![Some(ctrl_c()), None, Some(ctrl_c()), None, Some(scripted_quit())]].concat());
    assert!(frame.contains("cancelando") && words(frame.lines().last().map(input_part).unwrap()) == "INPUT Pulsa Ctrl+C otra vez para salir", "{frame}");
    assert_eq!(cancels, 2, "one from Ctrl+C, one from quitting");
    // The third press quits: exactly three presses, and the turn was cancelled once by the key and once by the quit.
    let (_, cancels) = run([send, vec![Some(ctrl_c()), None, Some(ctrl_c()), None, Some(ctrl_c())]].concat());
    assert_eq!(cancels, 2);
}

/// A hosted terminal the loop tests attach (terminal-manager S9).
fn hosted(id: &str) -> crate::terminal::protocol::SessionInfo {
    crate::terminal::protocol::SessionInfo {
        id: id.into(), program: "test-shell".into(), title: "fixture".into(), cwd: r"C:\fixture".into(), linked_session_id: None,
        started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    }
}

#[test]
fn remote_tabs_follow_the_picker_to_the_exact_pane_before_the_radar_refreshes() {
    use crate::aether::compute::CloudTab;
    use crate::terminal::protocol::SessionInfo;
    struct Remote(CloudTab, SessionInfo);
    impl chat::Engine for Remote {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { panic!("no model") }
        fn cancel(&self) { panic!("no cancellation") }
        fn cloud_tabs(&self) -> Result<Vec<CloudTab>, String> { Ok(vec![self.0.clone()]) }
        fn open_cloud_tab(&self, tab: &CloudTab) -> Result<SessionInfo, String> {
            assert_eq!(tab, &self.0);
            Ok(self.1.clone())
        }
    }

    let tab = CloudTab { agent: "Claude".into(), root: "proyecto".into(), machine: "nube".into(), run: "a".repeat(32) };
    let mut target = hosted("exact-host-id");
    target.program = "cloud".into();
    target.linked_session_id = Some(format!("cloud-{}", tab.run));
    let host = terminal_view::FakeHost::start(vec![hosted("local"), target.clone()], &[]);
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut panel = Panel::new(std::sync::Arc::new(Remote(tab, target)), rx);
    let mut board = Board::default();
    board.programs = Some(vec![]);
    assert!(manage_terminal(keys::Manage::New, &mut board, Some(&mut panel)));
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let (mut state, mut attached, mut leaving, mut selection) = (State::default(), None, Vec::new(), None);
    for _ in 0..2 {
        let outcome = board.manage.as_mut().unwrap().key(key(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Press));
        managed(outcome, &mut board, Some(&mut panel));
        assert!(host.wait(|_| answer_requests(&mut terminal, &mut panel, &mut board, &mut state,
            &mut attached, &mut leaving, &mut selection, &host.config()).unwrap()));
    }
    assert!(board.manage.is_none());
    let mut view = attached.unwrap();
    assert_eq!(view.current().id, "exact-host-id");
    assert_eq!(view.focus, terminal_view::Focus::Terminal);
    assert_eq!(state.focus, Focus::Navigation);
    assert!(host.wait(|h| h.count("attach") == 1));
    view.paste("solo teclado");
    assert!(host.wait(|h| h.writes().concat() == b"solo teclado"));
    for worker in view.close() { worker.join().unwrap(); }
    assert!(host.only_views());
}

#[test]
fn opening_a_fresh_cloud_radar_row_attaches_the_exact_run_without_input() {
    use crate::aether::compute::CloudTab;
    use crate::terminal::protocol::SessionInfo;
    struct Remote(CloudTab, SessionInfo);
    impl chat::Engine for Remote {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { panic!("no model") }
        fn cancel(&self) { panic!("no cancellation") }
        fn cloud_tabs(&self) -> Result<Vec<CloudTab>, String> { panic!("no search for a similar job") }
        fn open_cloud_tab(&self, tab: &CloudTab) -> Result<SessionInfo, String> {
            assert_eq!(tab, &self.0);
            Ok(self.1.clone())
        }
    }

    let expected = CloudTab { agent: "OpenCode".into(), root: "Proyecto".into(), machine: "nube".into(), run: "b".repeat(32) };
    let selected = format!("cloud-{}", expected.run);
    let now = crate::collector::now_ms();
    let mut board = Board::default();
    board.events = Arc::new(["a", "b"].into_iter().map(|key| {
        let mut e = AgentEvent::new(crate::model::Agent::Opencode, format!("cloud-{}", key.repeat(32)), now, crate::model::Kind::SessionStart);
        e.project = Some("Proyecto".into());
        e.source = Some("cloud:OpenCode@nube".into());
        e
    }).collect());
    board.rebuild(now);
    board.reveal(&selected);
    assert_eq!(board.selected_session(), Some(selected.as_str()));
    assert!(board.selected_terminal().is_none());
    assert_eq!(board.selected_cloud_tab(), Some(expected.clone()));

    let mut target = hosted("cloud-host-exact");
    target.program = crate::terminal::protocol::PROGRAM_CLOUD.into();
    target.linked_session_id = Some(selected);
    let mut previous = target.clone();
    previous.id = "closed-view".into();
    previous.alive = false;
    board.sync_hosted(vec![previous], now);
    assert!(board.selected_terminal().is_none(), "a closed view must not prevent reopening the remote job");
    let host = terminal_view::FakeHost::start(vec![hosted("other"), target.clone()], &[]);
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut panel = Panel::new(Arc::new(Remote(expected, target)), rx);
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let (mut state, mut attached, mut leaving, mut selection) = (State::default(), None, Vec::new(), None);
    board.open_cloud_row(&mut panel);
    assert!(host.wait(|_| answer_requests(&mut terminal, &mut panel, &mut board, &mut state,
        &mut attached, &mut leaving, &mut selection, &host.config()).unwrap()));
    assert!(board.manage.is_none());
    let view = attached.unwrap();
    assert_eq!(view.current().id, "cloud-host-exact");
    assert!(host.wait(|h| h.count("attach") == 1));
    assert!(host.writes().is_empty());
    for handle in view.close() { handle.join().unwrap(); }
}

/// An engine that answers nothing: the chat's events come from the test.
struct Quiet;
impl chat::Engine for Quiet {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {}
}

/// terminal-manager S9 (agent-lifecycle S7: "no puedo hacer scroll, no puedo hacer nada mas que escribir"): `o` attaches
/// the selected hosted terminal inside the screen and the loop keeps running. The host's snapshot and live output are
/// drawn in the pane while AETHER's chat still takes its events, a real Ctrl+C goes to the child as a byte, and quitting
/// detaches without stopping the terminal.
#[test]
fn an_attached_terminal_draws_its_output_inside_the_screen_while_the_chat_still_answers() {
    let host = terminal_view::FakeHost::start(vec![hosted("exact-host-id")], &[("exact-host-id", b"snapshot-line\r\n")]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("exact-host-id")], crate::collector::now_ms());
    assert!(board.selected_terminal().is_some(), "the hosted row is selected");
    let (events, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(std::sync::Arc::new(Quiet), rx);
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    let (mut step, mut idle, mut said) = (0, 0, None::<std::time::Instant>);
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(10), "stuck at step {step}: {:?}", host.ops());
        if wait.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        let event = match step {
            0 => Some(press(KeyCode::Char('o'))),
            // Idle while the pane attaches and draws its snapshot: the loop is not blocked by it.
            1 if host.count("attach") == 1 && { idle += 1; idle > 10 } => Some(ctrl_c()),
            2 if host.writes() == vec![vec![3]] && host.ops().iter().filter(|op| *op == "write").count() == 1 => {
                events.send(crate::aether::AetherEvent::Say { text: "respuesta con la terminal abierta".into(), is_final: true }).unwrap();
                said = Some(std::time::Instant::now());
                None
            }
            // The chat polls its events on the loop's tick, as it always did.
            3 if said.is_some_and(|at| at.elapsed() > Duration::from_millis(600)) => Some(scripted_quit()),
            _ => return Ok(None),
        };
        step += 1;
        Ok(event)
    };
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(panel), || {}, || {}, board, host.config()).unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains("snapshot-line"), "the snapshot is drawn in the pane\n{frame}");
    assert!(frame.contains("^C"), "the child got Ctrl+C and its echo is drawn\n{frame}");
    assert!(frame.contains("respuesta con la terminal abierta"), "the chat took its event while attached\n{frame}");
    assert!(frame.contains("foco: terminal") && frame.contains("TERMINAL"), "{frame}");
    assert_eq!(host.writes(), vec![vec![3]], "Ctrl+C is the child's byte, never Aether's quit");
    assert_eq!((host.count("attach"), host.count("detach")), (1, 1), "quitting detaches: {:?}", host.ops());
    assert!(host.only_views(), "the view never kills, forgets or spawns: {:?}", host.ops());
}

/// Reading the mirror costs what copying the agents' events and rebuilding the panels from them costs, and every frame
/// that followed a key used to pay it again: with busy agents the loop spent most of its time there. It now rests four
/// times what its last reading took before the next one (tui-performance-five-agents S1), whatever asks for the frame.
#[test]
fn a_costly_reading_of_the_mirror_is_not_repeated_on_every_frame() {
    const COST: Duration = Duration::from_millis(30);
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let started = std::time::Instant::now();
    let mut keys = 0;
    let readings = std::cell::Cell::new(0u32);
    // The user types into the chat's input, a key every 5 ms, until the mirror was read four times; then quits. (The
    // count ends the run, not a clock: a loaded machine only stretches it.)
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(20), "the mirror is still read while the user types: {} readings", readings.get());
        if wait.is_zero() {
            return Ok(None);
        }
        if readings.get() >= 4 {
            return Ok(Some(scripted_quit()));
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        keys += 1;
        Ok(Some(press(KeyCode::Char(if keys == 1 { 'i' } else { 'x' }))))
    };
    // The agents never stop: every reading finds new events, and takes `COST`.
    let mirror = |_: Option<&FeedKey>| {
        readings.set(readings.get() + 1);
        std::thread::sleep(COST);
        Some(Mirror { key: [u64::from(readings.get()), 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(Vec::new()) })
    };
    run_loop_chat(&mut terminal, source, || None, mirror, None, || {}, || {}).unwrap();
    let (wall, readings) = (started.elapsed(), readings.get());
    assert!(COST * readings <= wall / 3, "the readings leave the loop to its input: {readings} readings of {COST:?} in {wall:?}");
    let frame = screen(&terminal);
    assert!(frame.contains("xxxx"), "the keys typed meanwhile are in the input\n{frame}");
}

/// Keys typed into the attached terminal change nothing on Aether's screen and used to restart the wait for its output:
/// typed without a pause (a held key, a fast typist) they kept what the terminal printed off the screen until the
/// typing stopped (tui-performance-five-agents S1).
#[test]
fn keys_typed_without_a_pause_do_not_postpone_the_output_of_the_attached_terminal() {
    let host = terminal_view::FakeHost::start(vec![hosted("exact-host-id")], &[("exact-host-id", b"snapshot-line\r\n")]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("exact-host-id")], crate::collector::now_ms());
    let (_events, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(std::sync::Arc::new(Quiet), rx);
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    let (mut opened, mut typing) = (false, None::<std::time::Instant>);
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(10), "stuck: {:?}", host.ops());
        if wait.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        if !std::mem::replace(&mut opened, true) {
            return Ok(Some(press(KeyCode::Char('o'))));
        }
        Ok(match typing {
            // Quiet until the snapshot is on the pane's screen (a second `list` proves it, see `attached_terminal`);
            // then the terminal prints and the user starts typing.
            None if host.count("list") >= 2 => {
                host.output("exact-host-id", b"late-output\r\n");
                typing = Some(std::time::Instant::now());
                Some(press(KeyCode::Char('x')))
            }
            None => None,
            // A key every 5 ms, never a pause, for as long as twelve looks at the pane; then the user quits.
            Some(at) if at.elapsed() < PANE_TICK * 12 => Some(press(KeyCode::Char('x'))),
            Some(_) => Some(scripted_quit()),
        })
    };
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(panel), || {}, || {}, board, host.config()).unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains("late-output"), "what the terminal printed is drawn while the keys keep coming\n{frame}");
    assert!(host.writes().iter().all(|bytes| bytes == b"x") && host.writes().len() > 12, "every key reached the child, in order: {:?}", host.writes().len());
}

/// The deadline of the idle work counts from the end of that work: a frame that takes longer than a look at the pane (a
/// slow console) while the terminal prints without a pause must not make the next look due before the input was read,
/// or no key, not even the way out, would be taken until the terminal went quiet (found by the independent verifier of
/// tui-performance-five-agents).
#[test]
fn the_input_is_read_between_the_frames_of_a_terminal_that_prints_without_a_pause_on_a_slow_console() {
    use std::cell::Cell;
    let host = terminal_view::FakeHost::start(vec![hosted("exact-host-id")], &[("exact-host-id", b"snapshot-line\r\n")]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("exact-host-id")], crate::collector::now_ms());
    let (_events, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(std::sync::Arc::new(Quiet), rx);
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    let opened = Cell::new(false);
    let printing = Cell::new(None::<std::time::Instant>);
    // Frames drawn since the loop last looked at its input (a wait that is not zero), and the most there ever were.
    let (frames, since_look, worst) = (Cell::new(0u32), Cell::new(0u32), Cell::new(0u32));
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(20), "stuck: {:?}", host.ops());
        if wait.is_zero() {
            return Ok(None);
        }
        since_look.set(0);
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        if !opened.replace(true) {
            return Ok(Some(press(KeyCode::Char('o'))));
        }
        Ok(match printing.get() {
            // Quiet until the snapshot is on the pane's screen (a second `list` proves it); then the terminal prints.
            None if host.count("list") >= 2 => {
                host.output("exact-host-id", b"line\r\n");
                printing.set(Some(std::time::Instant::now()));
                None
            }
            None => None,
            // The user presses nothing for half a second, then quits.
            Some(at) if at.elapsed() < Duration::from_millis(500) => None,
            Some(_) => Some(scripted_quit()),
        })
    };
    let after_draw = || {
        if printing.get().is_some() {
            // The terminal printed again meanwhile, and the console took longer than a look at the pane to take the frame.
            host.output("exact-host-id", b"line\r\n");
            std::thread::sleep(PANE_TICK + Duration::from_millis(10));
            frames.set(frames.get() + 1);
            since_look.set(since_look.get() + 1);
            worst.set(worst.get().max(since_look.get()));
            assert!(since_look.get() < 8, "{} frames in a row without one look at the input", since_look.get());
        }
    };
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(panel), || {}, after_draw, board, host.config()).unwrap();
    assert!(frames.get() >= 3, "the terminal's output kept being drawn: {} frames", frames.get());
    assert_eq!(worst.get(), 1, "the input is looked at after every frame");
}

/// Runs the loop over `keys` after `o` attached `exact-host-id` (once its snapshot is drawn), each key followed by a quiet
/// moment, and quits; returns the last frame, drawn while attached, and the host.
fn attached_run(keys: Vec<Event>) -> (String, terminal_view::FakeHost) {
    attached_run_with(b"snapshot-line\r\n", keys)
}

/// `attached_run` with `snapshot` as what the terminal shows when it is attached.
fn attached_run_with(snapshot: &[u8], keys: Vec<Event>) -> (String, terminal_view::FakeHost) {
    let (_events, rx) = std::sync::mpsc::channel();
    let (terminal, host) = attached_terminal(snapshot, keys, Panel::new(std::sync::Arc::new(Quiet), rx));
    (screen(&terminal), host)
}

/// `attached_run_with` beside `panel` as AETHER's chat, keeping the terminal for the cells' styles.
fn attached_terminal(snapshot: &[u8], keys: Vec<Event>, panel: Panel) -> (Terminal<TestBackend>, terminal_view::FakeHost) {
    attached_terminal_with_idle(snapshot, keys, panel, Duration::ZERO)
}

fn attached_terminal_with_idle(snapshot: &[u8], keys: Vec<Event>, panel: Panel, idle_before_quit: Duration) -> (Terminal<TestBackend>, terminal_view::FakeHost) {
    let host = terminal_view::FakeHost::start(vec![hosted("exact-host-id")], &[("exact-host-id", snapshot)]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("exact-host-id")], crate::collector::now_ms());
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    // The key that opens the selected terminal: `o`, or Enter with «Riel · Órbita».
    let open = press(if interface::rail() { KeyCode::Enter } else { KeyCode::Char('o') });
    let mut keys: VecDeque<Event> = [vec![open.clone()], keys, vec![scripted_quit()]].concat().into();
    let mut last_key = started;
    let mut quiet = 0;
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(30), "stuck: {:?}", host.ops());
        if wait.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        // The first key is `o`; the others wait until the snapshot is on the pane's screen, and each for a few quiet
        // moments after the one before. The client hands the snapshot to the pane before the attach's reply, and the
        // worker lists again (its alive check) only after that reply: a second `list` proves the snapshot is there.
        let first = keys.front() == Some(&open);
        quiet += 1;
        if (first || host.count("list") >= 2) && quiet > 4 {
            if keys.front() == Some(&scripted_quit()) && last_key.elapsed() < idle_before_quit {
                return Ok(None);
            }
            quiet = 0;
            last_key = std::time::Instant::now();
            return Ok(keys.pop_front());
        }
        Ok(None)
    };
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(panel), || {}, || {}, board, host.config()).unwrap();
    (terminal, host)
}

fn pointer_at(kind: MouseEventKind, column: u16, row: u16) -> Event {
    Event::Mouse(crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
}

/// terminal-manager S9: a left drag over the attached pane selects the cells drawn there, never past the pane, and
/// copies them as the chat's drag does (same note); a click on AETHER then gives the chat the keys. A child that asked
/// for no mouse gets none.
#[test]
fn a_drag_over_the_attached_pane_copies_only_its_cells_and_a_click_on_aether_gives_the_chat_the_keys() {
    // At 140×30 the pane is columns 0–95 (its cells: columns 1–94 from row 3); AETHER is the 44 columns on the right.
    let keys = vec![
        pointer_at(MouseEventKind::Down(MouseButton::Left), 1, 3),
        pointer_at(MouseEventKind::Drag(MouseButton::Left), 120, 4),
        pointer_at(MouseEventKind::Up(MouseButton::Left), 120, 4),
        pointer_at(MouseEventKind::Down(MouseButton::Left), 120, 10),
    ];
    let (frame, host) = attached_run(keys);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("snapshot-line\n"), "the pane's two rows, nothing of AETHER\n{frame}");
    assert!(frame.contains("Copiado al portapapeles:"), "the chat says so, as for its own drag\n{frame}");
    assert!(frame.contains("foco: chat"), "{frame}");
    assert!(host.writes().is_empty(), "{:?}", host.writes());
}

/// terminal-manager S9 (agent-lifecycle S7: "no puedo hacer scroll"): the wheel over the attached pane of a child that
/// asked for no mouse reads the pane's own history and says how far back; a key goes back to the live screen and is sent.
#[test]
fn the_wheel_over_the_attached_pane_reads_its_history_and_a_key_returns_to_the_live_screen() {
    let lines: String = (0..60).map(|i| format!("linea {i}\r\n")).collect();
    let wheel = || pointer_at(MouseEventKind::ScrollUp, 10, 10);
    let (frame, host) = attached_run_with(lines.as_bytes(), vec![wheel(), wheel()]);
    assert!(frame.contains("historial −6") && frame.contains("linea 30"), "two notches back\n{frame}");
    assert!(!frame.contains("linea 59"), "the live rows are below the view\n{frame}");
    assert!(host.writes().is_empty(), "{:?}", host.writes());
    let (frame, host) = attached_run_with(lines.as_bytes(), vec![wheel(), press(KeyCode::Char('x'))]);
    assert!(!frame.contains("historial −") && frame.contains("linea 59"), "back on the live screen\n{frame}");
    assert!(host.wait(|h| h.writes() == vec![b"x".to_vec()]), "{:?}", host.writes());
}

/// Where `needle` starts on the last frame: the column of its first character and its row.
fn cell_of(terminal: &Terminal<TestBackend>, needle: &str) -> (u16, u16) {
    let frame = screen(terminal);
    frame.lines().enumerate()
        .find_map(|(y, row)| row.find(needle).map(|byte| (row[..byte].chars().count() as u16, y as u16)))
        .unwrap_or_else(|| panic!("{needle} is not on screen\n{frame}"))
}

/// The highlighted cells of the last frame and the text under them, row by row (the blank end of each row dropped).
fn highlighted(terminal: &Terminal<TestBackend>) -> (String, Vec<(u16, u16)>) {
    let buf = terminal.backend().buffer();
    let (mut rows, mut cells) = (Vec::new(), Vec::new());
    for y in 0..buf.area.height {
        let row: String = (0..buf.area.width)
            .filter(|&x| buf[(x, y)].modifier.contains(ratatui::style::Modifier::REVERSED))
            .map(|x| { cells.push((x, y)); buf[(x, y)].symbol() })
            .collect();
        if !row.is_empty() { rows.push(row.trim_end().to_owned()); }
    }
    (rows.join("\n"), cells)
}

/// AETHER's chat beside the attached terminal: 90 rows, more than its view holds, so the wheel over it scrolls.
fn long_chat() -> Panel {
    Panel::unavailable(&(0..90).map(|i| format!("row{i:02}")).collect::<Vec<_>>().join("\n"))
}

/// staff-dsml-tui-selection S8/S10 ("La selección en la terminal adjunta debe ser inmune al scroll en el chat"): a
/// selection over the attached pane is read from the pane's cells, so the wheel over AETHER scrolls the chat and leaves
/// the selection where it was, never painted over the chat, whether the release came before the wheel or after it
/// (Windows Terminal sends no drag events: the release carries the free end).
#[test]
fn a_selection_on_the_attached_pane_is_immune_to_the_wheel_over_the_chat() {
    let (shown, _) = attached_terminal(b"snapshot-line\r\n", vec![], long_chat());
    let (x, y) = cell_of(&shown, "snapshot-line");
    let down = || pointer_at(MouseEventKind::Down(MouseButton::Left), x, y);
    let up = || pointer_at(MouseEventKind::Up(MouseButton::Left), x + 12, y);
    let wheel = || pointer_at(MouseEventKind::ScrollUp, 120, 10);
    for keys in [vec![down(), up(), wheel(), wheel()], vec![down(), wheel(), wheel(), up()]] {
        clipboard::set("antes").unwrap();
        let (terminal, host) = attached_terminal(b"snapshot-line\r\n", keys, long_chat());
        let frame = screen(&terminal);
        assert!(frame.contains("↑ historial"), "the chat scrolled\n{frame}");
        assert_eq!(clipboard::get().unwrap().as_deref(), Some("snapshot-line"), "{frame}");
        let (text, cells) = highlighted(&terminal);
        assert_eq!(text, "snapshot-line", "{frame}");
        assert_eq!(cells, (x..=x + 12).map(|c| (c, y)).collect::<Vec<_>>(), "the pane's cells only, none of AETHER's");
        assert!(host.writes().is_empty(), "{:?}", host.writes());
    }
}

/// staff-dsml-tui-selection S8/S10 ("El scroll en la terminal adjunta con selección activa en esa misma terminal debe
/// mantenerse coherente o limpiarse de forma segura sin artefactos visuales"): the wheel that moves the pane's history
/// puts other text under the cells a selection of the screen highlights, so it ends that selection: no highlight is left
/// over the moved text and a release after the wheel copies nothing. The chat's selection reads the chat's rows, which
/// did not move, so it stays.
#[test]
fn the_wheel_over_the_attached_pane_ends_a_selection_of_its_cells_and_keeps_the_chats() {
    let lines: String = (0..60).map(|i| format!("linea {i}\r\n")).collect();
    let (shown, _) = attached_terminal(lines.as_bytes(), vec![], long_chat());
    let (x, y) = cell_of(&shown, "linea 50");
    let down = || pointer_at(MouseEventKind::Down(MouseButton::Left), x, y);
    let up = || pointer_at(MouseEventKind::Up(MouseButton::Left), x + 7, y);
    let wheel = || pointer_at(MouseEventKind::ScrollUp, 10, 10);
    for (keys, copied) in [(vec![down(), up(), wheel()], "linea 50"), (vec![down(), wheel(), up()], "antes")] {
        clipboard::set("antes").unwrap();
        let (terminal, host) = attached_terminal(lines.as_bytes(), keys, long_chat());
        let frame = screen(&terminal);
        assert!(frame.contains("historial −3"), "the pane went back in its history\n{frame}");
        assert_eq!(clipboard::get().unwrap().as_deref(), Some(copied), "{frame}");
        assert_eq!(highlighted(&terminal), (String::new(), vec![]), "no highlight over the moved text\n{frame}");
        assert!(host.writes().is_empty(), "{:?}", host.writes());
    }
    // A selection in the chat (its keys given with Ctrl+B c) is not on the pane's cells: the pane's wheel leaves it.
    let (cx, cy) = cell_of(&shown, "row89");
    clipboard::set("antes").unwrap();
    let keys = vec![ctrl('b'), press(KeyCode::Char('c')), pointer_at(MouseEventKind::Down(MouseButton::Left), cx, cy), pointer_at(MouseEventKind::Up(MouseButton::Left), cx + 4, cy), wheel()];
    let (terminal, _) = attached_terminal(lines.as_bytes(), keys, long_chat());
    let frame = screen(&terminal);
    assert!(frame.contains("historial −3"), "{frame}");
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("row89"), "{frame}");
    assert_eq!(highlighted(&terminal).0, "row89", "{frame}");
}

/// staff-dsml-tui-selection S9/S10 ("La selección en el chat debe funcionar al primer intento (incluso viniendo de foco
/// en terminal adjunta)"): with the attached terminal holding the keys, the first press on the chat's text gives the chat
/// the keys and, AETHER's panel staying where it was, anchors a selection there, so the first drag copies.
#[test]
fn the_first_drag_on_the_chat_beside_a_focused_attached_terminal_selects_and_copies() {
    let (shown, _) = attached_terminal(b"snapshot-line\r\n", vec![], long_chat());
    assert!(screen(&shown).contains("foco: terminal"), "{}", screen(&shown));
    let (x, y) = cell_of(&shown, "row89");
    clipboard::set("antes").unwrap();
    let keys = vec![pointer_at(MouseEventKind::Down(MouseButton::Left), x, y), pointer_at(MouseEventKind::Up(MouseButton::Left), x + 4, y)];
    let (terminal, host) = attached_terminal(b"snapshot-line\r\n", keys, long_chat());
    let frame = screen(&terminal);
    assert!(frame.contains("foco: chat"), "the press gave the chat the keys\n{frame}");
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("row89"), "{frame}");
    let (text, cells) = highlighted(&terminal);
    assert_eq!(text, "row89", "{frame}");
    // Exactly the dragged cells of the chat's row, wherever the layout puts AETHER's column: none of the pane's.
    assert_eq!(cells, (x..=x + 4).map(|column| (column, y)).collect::<Vec<_>>(), "AETHER's cells only");
    assert!(host.writes().is_empty(), "{:?}", host.writes());
}

fn ctrl(c: char) -> Event {
    Event::Key(key(KeyCode::Char(c), KeyModifiers::CONTROL, KeyEventKind::Press))
}

// ---------- terminal-manager S5: Ctrl+B y copies what the attached pane shows ----------

#[test]
fn ctrl_b_y_copies_the_text_the_attached_pane_shows_and_never_sends_it_to_the_child() {
    clipboard::set("antes").unwrap();
    let (frame, host) = attached_run_with(b"linea A\r\n  linea B  \r\n", vec![ctrl('b'), press(KeyCode::Char('y'))]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("linea A\n  linea B"), "the rows on screen, blank ends and rows dropped\n{frame}");
    let status = frame.lines().last().map(input_part).unwrap();
    assert!(status.contains("Copiado al portapapeles: 17"), "the status bar says it, in view even when the pane is zoomed\n{frame}");
    assert!(frame.lines().filter(|row| row.contains("Copiado al portapapeles: 17")).count() == 2, "so does the chat's note, as for a drag\n{frame}");
    assert!(host.writes().is_empty(), "the prefix and its y never reach the child: {:?}", host.writes());
    // A pane with nothing on it copies nothing and says so.
    clipboard::set("antes").unwrap();
    let (frame, _) = attached_run_with(b"", vec![ctrl('b'), press(KeyCode::Char('y'))]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("antes"));
    assert!(frame.contains("La terminal no muestra texto"), "{frame}");
}

#[test]
fn the_attached_copy_status_expires_without_another_key_or_terminal_output() {
    clipboard::set("antes").unwrap();
    let (_events, panel) = chat_with_reply(None);
    let (terminal, host) = attached_terminal_with_idle(
        b"linea A\r\n  linea B  \r\n",
        vec![ctrl('b'), press(KeyCode::Char('y'))],
        panel,
        Duration::from_secs(4),
    );
    let frame = screen(&terminal);
    let status = frame.lines().find(|row| row.contains("foco: terminal")).unwrap_or_else(|| panic!("the terminal is still attached when the notice expires\n{frame}"));
    assert!(!status.contains("Copiado al portapapeles"), "an idle tick must remove the status notice\n{frame}");
    assert!(!frame.contains("Copiado al portapapeles"), "the chat copy notice also expires\n{frame}");
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("linea A\n  linea B"));
    assert!(host.writes().is_empty(), "the copy keys never reach the child: {:?}", host.writes());
}

#[test]
fn ctrl_b_y_in_the_history_copies_the_rows_in_view_not_the_live_screen() {
    let lines: String = (0..60).map(|i| format!("linea {i}\r\n")).collect();
    let wheel = || pointer_at(MouseEventKind::ScrollUp, 10, 10);
    let (frame, _) = attached_run_with(lines.as_bytes(), vec![wheel(), wheel(), ctrl('b'), press(KeyCode::Char('y'))]);
    let copied = clipboard::get().unwrap().unwrap_or_default();
    // The scroll thumb (┃) replaces the right border (│), not a cell of terminal output.
    let shown: Vec<&str> = frame.lines().filter_map(|row| row.split(['│', '┃']).nth(1)).map(str::trim).filter(|cell| cell.starts_with("linea ")).collect();
    assert_eq!(copied.lines().collect::<Vec<_>>(), shown, "exactly the rows the pane shows\n{frame}");
    assert!(copied.contains("linea 30") && !copied.contains("linea 59"), "{copied}");
    // The history mode (Ctrl+B [) copies what it shows the same way.
    let up = || press(KeyCode::Up);
    attached_run_with(lines.as_bytes(), vec![ctrl('b'), press(KeyCode::Char('[')), up(), up(), ctrl('b'), press(KeyCode::Char('y'))]);
    let copied = clipboard::get().unwrap().unwrap_or_default();
    assert_eq!(copied.lines().last(), Some("linea 58"), "two rows back: the blank live row and «linea 59» are below the view\n{copied}");
}

// ---------- terminal-manager S5: y and Y copy AETHER's last reply or its last code block ----------

/// A chat whose engine answers nothing, with `reply` already sent as AETHER's last answer (the loop's first poll
/// draws it). The sender is returned so the chat's channel stays open.
fn chat_with_reply(reply: Option<&str>) -> (std::sync::mpsc::Sender<crate::aether::AetherEvent>, Panel) {
    let (events, rx) = std::sync::mpsc::channel();
    if let Some(reply) = reply {
        events.send(crate::aether::AetherEvent::Say { text: reply.into(), is_final: true }).unwrap();
    }
    (events, Panel::new(std::sync::Arc::new(Quiet), rx))
}

/// The loop over `script` (`scripted`: a quiet moment first, so the chat takes what it was sent, and a quiet moment and
/// the quit last) with `panel` over `board`, at 120×30; the last frame.
fn panel_run(panel: Panel, board: Board, script: Vec<Option<Event>>) -> String {
    let script = [vec![None], script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_hosted(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}, board, crate::terminal::client::ClientConfig::for_app()).unwrap();
    screen(&terminal)
}

/// terminal-manager S5 at the merge: `y` and `Y` are the chat's own `/copy` and `/copy código` (one extraction of the
/// reply and its code block), and the clipboard and the note are the loop's, as for a drag.
#[test]
fn y_and_shift_y_copy_the_last_reply_or_its_last_code_block_through_the_chats_copy() {
    let reply = "Prueba esto:\n```sh\ncargo test --lib\n```\ny esto:\n```rust\nfn main() {}\n```";
    clipboard::set("antes").unwrap();
    let (_events, panel) = chat_with_reply(Some(reply));
    let frame = panel_run(panel, Board::default(), vec![Some(press(KeyCode::Char('y')))]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some(reply), "y: the whole reply, fences included");
    assert!(aether_note(&frame).contains(&format!("Copiado al portapapeles: {} caracteres.", reply.chars().count())), "{frame}");
    let (_events, panel) = chat_with_reply(Some(reply));
    let frame = panel_run(panel, Board::default(), vec![Some(press(KeyCode::Char('Y')))]);
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("fn main() {}"), "Y: the last block's content only");
    assert!(aether_note(&frame).contains("Copiado al portapapeles: 12 caracteres."), "{frame}");
    // A reply without a code block: `Y` copies nothing and the chat says why.
    clipboard::set("antes").unwrap();
    let (_events, panel) = chat_with_reply(Some("sin bloques de código"));
    let frame = panel_run(panel, Board::default(), vec![Some(press(KeyCode::Char('Y')))]);
    assert!(aether_note(&frame).contains("no tiene ningún bloque de código"), "{frame}");
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("antes"));
}

/// The panel's `Request::Copy` that the clipboard refuses: the note says why, as a drag's copy does (`copy_failed`), and
/// the clipboard keeps what it had.
#[test]
fn a_copy_request_the_clipboard_refuses_says_why_in_the_note() {
    clipboard::set("antes").unwrap();
    for (kind, reason, note) in [(io::ErrorKind::InvalidInput, clipboard::OSC52_TOO_LONG, clipboard::OSC52_TOO_LONG), (io::ErrorKind::Other, "acceso denegado", COPY_FAILED)] {
        let (_events, mut panel) = chat_with_reply(None);
        panel.push_request(chat::Request::Copy("texto".into()));
        clipboard::refuse_next_set(kind, reason);
        let frame = panel_run(panel, Board::default(), vec![]);
        assert!(aether_note(&frame).contains(note), "{reason}: {frame}");
        assert_eq!(clipboard::get().unwrap().as_deref(), Some("antes"));
    }
}

/// S13 `/watch` at the merge: each `Request::Bell` rings the terminal's bell once, through the backend, between frames.
#[test]
fn a_bell_request_rings_the_terminal_once_per_request() {
    let before = rings();
    let (_events, mut panel) = chat_with_reply(None);
    panel.push_request(chat::Request::Bell);
    panel.push_request(chat::Request::Bell);
    let frame = panel_run(panel, Board::default(), vec![]);
    assert_eq!(rings() - before, 2, "{frame}");
    assert!(frame.contains("✦ AETHER"), "the frame is drawn as ever:\n{frame}");
}

/// The bell of the real backend: one BEL byte through its own writer, flushed.
#[test]
fn the_crossterm_backend_rings_with_one_bel_byte_through_its_writer() {
    #[derive(Clone, Default)]
    struct Shared(std::rc::Rc<std::cell::RefCell<(Vec<u8>, usize)>>);
    impl io::Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.borrow_mut().1 += 1;
            Ok(())
        }
    }
    let out = Shared::default();
    let mut backend = CrosstermBackend::new(out.clone());
    backend.ring().unwrap();
    assert_eq!(*out.0.borrow(), (b"\x07".to_vec(), 1));
}

/// S11 `/open` at the merge: the panel's `Request::OpenTerminal` attaches that exact host terminal in a pane, the way
/// `o` does, whatever the radar has selected, and gives it the keys even when the command was typed in the input.
#[test]
fn an_open_request_attaches_that_exact_terminal_and_gives_it_the_keys() {
    let host = terminal_view::FakeHost::start(vec![hosted("first-id"), hosted("second-id")], &[("first-id", b"primera-pantalla\r\n"), ("second-id", b"segunda-pantalla\r\n")]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("first-id"), hosted("second-id")], crate::collector::now_ms());
    assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("first-id"));
    let (_events, mut panel) = chat_with_reply(None);
    panel.push_request(chat::Request::OpenTerminal("second-id".into()));
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    let (mut step, mut quiet) = (0, 0);
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(10), "stuck at step {step}: {:?}", host.ops());
        if wait.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        quiet += 1;
        let ready = quiet > 6;
        let event = match step {
            // AETHER's input has the keys, as a typed `/open` leaves it; the request is answered on the next poll.
            0 => Some(press(KeyCode::Char('i'))),
            1 if ready && host.count("attach") == 1 && host.count("list") >= 2 => Some(press(KeyCode::Char('x'))),
            2 if ready => Some(press(KeyCode::Char('z'))),
            3 if ready && host.writes().len() == 2 => Some(scripted_quit()),
            _ => return Ok(None),
        };
        step += 1;
        quiet = 0;
        Ok(event)
    };
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(panel), || {}, || {}, board, host.config()).unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains("segunda-pantalla") && !frame.contains("primera-pantalla"), "the requested terminal, not the selected one\n{frame}");
    assert!(frame.contains("foco: terminal"), "{frame}");
    assert_eq!(host.writes(), vec![b"x".to_vec(), b"z".to_vec()], "every key after it went to the child");
    assert_eq!(host.count("attach"), 1, "{:?}", host.ops());
    assert!(host.only_views(), "the view never kills, forgets or spawns: {:?}", host.ops());
}

/// A `Request::OpenTerminal` for a terminal the radar does not host (it ended and was forgotten since): the note says so
/// and nothing is attached.
#[test]
fn an_open_request_for_a_terminal_the_radar_does_not_host_says_so_and_attaches_nothing() {
    let (_events, mut panel) = chat_with_reply(None);
    panel.push_request(chat::Request::OpenTerminal("gone-id".into()));
    let frame = panel_run(panel, Board::default(), vec![]);
    assert!(aether_note(&frame).contains("t-gone-id"), "{frame}");
    assert!(!frame.contains("foco: terminal"), "{frame}");
}

/// terminal-manager A1: `/open` right after `/new` names a terminal the host already lists but the radar has not taken
/// yet. The request reads the host's newest snapshot before calling it gone, so the pane opens.
#[test]
fn an_open_request_for_a_terminal_only_the_newest_snapshot_has_reads_it_and_attaches_it() {
    struct Late(std::sync::atomic::AtomicUsize);
    impl crate::assistant::actions::Terminals for Late {
        fn list(&self) -> Result<Vec<crate::terminal::protocol::SessionInfo>, crate::terminal::protocol::TermError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![hosted("late-id")])
        }
        fn programs(&self) -> Result<Vec<crate::terminal::protocol::ProgramInfo>, crate::terminal::protocol::TermError> { Ok(vec![]) }
        fn write_guarded(&self, _: &str, _: &[u8], _: &crate::terminal::protocol::ExpectedOwner) -> Result<(), crate::terminal::protocol::TermError> { Ok(()) }
        fn kill(&self, _: &str) -> Result<(), crate::terminal::protocol::TermError> { Ok(()) }
        fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, crate::terminal::protocol::TermError> { Ok(vec![]) }
        fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, crate::terminal::protocol::TermError> { Ok(String::new()) }
    }
    let host = terminal_view::FakeHost::start(vec![hosted("late-id")], &[("late-id", b"recien-iniciada\r\n")]);
    let late = std::sync::Arc::new(Late(std::sync::atomic::AtomicUsize::new(0)));
    let (_events, panel) = chat_with_reply(None);
    let mut panel = panel.observe_host_with(late.clone(), crate::persistence::Hidden::default());
    // The observation listed the terminal (a second listing means the first one was handed over), the radar did not.
    let started = std::time::Instant::now();
    while late.0.load(std::sync::atomic::Ordering::SeqCst) < 2 {
        assert!(started.elapsed() < Duration::from_secs(5), "the observation never listed");
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut board = Board::default();
    assert!(board.hosted.is_empty());
    panel.push_request(chat::Request::OpenTerminal("late-id".into()));
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let (mut state, mut attached, mut leaving, mut selection) = (State::default(), None, Vec::new(), None);
    let changed = answer_requests(&mut terminal, &mut panel, &mut board, &mut state, &mut attached, &mut leaving, &mut selection, &host.config()).unwrap();
    assert!(changed);
    assert_eq!(attached.as_ref().map(|view| view.current().id.clone()), Some("late-id".to_owned()), "the pane opened on it");
    assert!(panel.note().is_none_or(|note| !note.contains("ya no está en el radar")), "{:?}", panel.note());
    leaving.extend(attached.take().map(terminal_view::Attached::close).unwrap_or_default());
    for worker in leaving {
        let _ = worker.join();
    }
}

/// S11–S13 at the merge: a typed command sees the session selected in the radar (`/context` names it), the same row
/// `/new` without a folder, `/project`, `/worktrees` and `/memory` start from.
#[test]
fn a_typed_command_sees_the_session_selected_in_the_radar() {
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("ctx-host-id")], crate::collector::now_ms());
    let typed = |line: &str| command(line).into_iter().map(Some).collect::<Vec<_>>();
    let (_events, panel) = chat_with_reply(None);
    let frame = panel_run(panel, board, typed("context"));
    assert!(frame.contains("Sesión seleccionada en el radar: t-ctx-host-id"), "{frame}");
    let (_events, panel) = chat_with_reply(None);
    let frame = panel_run(panel, Board::default(), typed("context"));
    assert!(frame.contains("Sesión seleccionada en el radar: ninguna"), "{frame}");
}

#[test]
fn a_copy_the_clipboard_refuses_says_why_and_a_system_failure_stays_generic() {
    let too_long = io::Error::new(io::ErrorKind::InvalidInput, clipboard::OSC52_TOO_LONG);
    assert_eq!(copy_failed(&too_long), clipboard::OSC52_TOO_LONG, "S4: the OSC 52 bound is said word for word");
    assert_eq!(copy_failed(&io::Error::from(io::ErrorKind::InvalidInput)), COPY_FAILED, "a system error is never shown raw");
    assert_eq!(copy_failed(&io::Error::other("acceso denegado")), COPY_FAILED);
}

#[test]
fn y_in_navigation_says_in_the_note_what_it_copied_and_types_in_the_input() {
    // A chat with nothing said yet: `y` copies nothing and says so (the chat's own `/copy` refusal); in the input it is
    // a letter.
    clipboard::set("antes").unwrap();
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('y')))]));
    assert!(aether_note(&frame).contains("No hay ninguna respuesta de AETHER en pantalla que copiar"), "{frame}");
    let frame = screen(&clip_run(vec![Some(press(KeyCode::Char('i'))), None, Some(press(KeyCode::Char('y')))]));
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ y"), "{frame}");
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("antes"));
}

/// terminal-manager S9: `Ctrl+B c` gives AETHER's input the keys while the terminal stays on screen, typing there is
/// the chat's (nothing reaches the child), `Ctrl+B` in the chat gives the keys back, the draft is kept, and `Tab` after
/// the prefix is `c` too.
#[test]
fn ctrl_b_c_gives_the_chat_the_keys_and_ctrl_b_gives_them_back_to_the_terminal_keeping_the_draft() {
    let keys = [vec![ctrl('b'), press(KeyCode::Char('c'))], chars("hola"), vec![ctrl('b'), press(KeyCode::Char('x'))]].concat();
    let (frame, host) = attached_run(keys);
    assert!(host.wait(|h| h.writes() == vec![b"x".to_vec()]), "only `x` reached the child: {:?}", host.writes());
    assert!(frame.contains("foco: terminal") && frame.contains("TERMINAL"), "{frame}");
    let keys = [vec![ctrl('b'), press(KeyCode::Char('c'))], chars("hola"), vec![press(KeyCode::Esc), ctrl('b'), press(KeyCode::Tab)]].concat();
    let (frame, host) = attached_run(keys);
    assert!(frame.contains("foco: chat") && frame.contains("hola"), "Esc gave the keys back, Ctrl+B Tab took them again with the draft\n{frame}");
    assert!(host.writes().is_empty(), "{:?}", host.writes());
}

/// terminal-manager S9 (T3f A2): Ctrl+] detaches from the chat too, as the status bar offers it there; nothing typed
/// in the chat reached the child.
#[test]
fn ctrl_close_bracket_in_the_chat_detaches_the_attached_terminal_too() {
    let keys = [vec![ctrl('b'), press(KeyCode::Char('c'))], chars("hola"), vec![ctrl(']')]].concat();
    let (frame, host) = attached_run(keys);
    assert!(!frame.contains("foco:"), "the view is gone: back on the radar\n{frame}");
    assert!(frame.contains("Terminal separada"), "the chat says so\n{frame}");
    assert_eq!(host.count("detach"), 1, "{:?}", host.ops());
    assert!(host.writes().is_empty() && host.only_views(), "{:?} {:?}", host.writes(), host.ops());
    // AltGr (reported as Ctrl+Alt) types `]` on many layouts: in the chat that is a character, never the way out.
    let altgr = Event::Key(key(KeyCode::Char(']'), KeyModifiers::CONTROL | KeyModifiers::ALT, KeyEventKind::Press));
    let keys = [vec![ctrl('b'), press(KeyCode::Char('c'))], chars("lista[0"), vec![altgr]].concat();
    let (frame, host) = attached_run(keys);
    assert!(frame.contains("foco: chat") && frame.contains("lista[0]"), "still attached, `]` typed in the draft\n{frame}");
    assert!(host.writes().is_empty(), "{:?}", host.writes());
}

/// `o` and `O` without a hosted terminal selected say so in the chat and open nothing.
#[test]
fn open_and_raw_open_without_a_hosted_terminal_say_so() {
    for key in ['o', 'O'] {
        let script = vec![Some(press(KeyCode::Char(key))), None, Some(scripted_quit())];
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(Panel::no_session()), || {}, || {}).unwrap();
        let frame = screen(&terminal);
        assert!(frame.contains("Selecciona una terminal alojada"), "{key}\n{frame}");
    }
}

// ---------- terminal-manager S8: the radar filter, the quick jumps, the badges and the unread dots ----------

mod radar_management {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind};

    const NOW: u64 = 10_000_000_000;

    fn at(agent: Agent, session: &str, kind: Kind, ts: u64, project: &str) -> AgentEvent {
        let mut e = AgentEvent::new(agent, session, ts, kind);
        e.project = Some(format!("C:\\work\\{project}"));
        e
    }

    /// A claude at work in «one»; a codex that waits for a permission and an opencode at rest in «two».
    fn fleet(now: u64) -> Vec<AgentEvent> {
        vec![
            at(Agent::Claude, "alpha", Kind::Prompt, now - 10_000, "one"),
            at(Agent::Codex, "beta", Kind::PermissionRequest, now - 20_000, "two"),
            at(Agent::Opencode, "gamma", Kind::Prompt, now - 40_000, "two"),
            at(Agent::Opencode, "gamma", Kind::TurnEnd, now - 30_000, "two"),
        ]
    }

    fn mirror(events: Vec<AgentEvent>, counter: u64) -> Mirror {
        Mirror { key: [counter, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }
    }

    fn board_with(events: Vec<AgentEvent>) -> Board {
        let mut board = Board::default();
        board.sync(Some(mirror(events, 1)), NOW);
        board
    }

    fn ids(board: &Board) -> Vec<String> {
        board.content().unwrap().tree.iter().map(|line| if line.is_header() { line.line() } else { line.id().to_owned() }).collect()
    }

    fn drawn(board: &Board, state: &State, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render_board(f, state, None, board.content())).unwrap();
        screen(&terminal)
    }

    #[test]
    fn the_filter_keeps_what_matches_with_its_project_and_the_radar_says_how_much_it_left() {
        let mut board = board_with(fleet(NOW));
        assert_eq!(ids(&board), ["▼ one (1 activo)", "alpha", "▼ two (1 activo · 1 en reposo)", "beta", "gamma"]);
        // By agent: the project header stays with the session it keeps.
        assert!(board.set_filter(Some("codex"), NOW));
        assert_eq!(ids(&board), ["▼ two (1 activo)", "beta"]);
        assert_eq!(board.content().unwrap().filter, Some(FilterView { query: "codex".into(), shown: 1, total: 3 }));
        // By project, case-insensitive; by state word, accents folded.
        board.set_filter(Some("TWO"), NOW);
        assert_eq!(ids(&board), ["▼ two (1 activo · 1 en reposo)", "beta", "gamma"]);
        board.set_filter(Some("reposo"), NOW);
        assert_eq!(ids(&board), ["▼ two (1 en reposo)", "gamma"]);
        board.set_filter(Some("ESPERANDO permiso"), NOW);
        assert_eq!(ids(&board), ["▼ two (1 activo)", "beta"]);
        // The telemetry bar still counts the whole radar: the filter hides, it does not forget.
        assert_eq!(board.content().unwrap().stats, hud::Stats { sessions: 3, working: 1, alerts: 1, unread: 0 });
        // The same query is no change; no filter brings everything back.
        assert!(!board.set_filter(Some("ESPERANDO permiso"), NOW));
        assert!(board.set_filter(None, NOW));
        assert_eq!(ids(&board).len(), 5);
        assert_eq!(board.content().unwrap().filter, None);
    }

    #[test]
    fn the_selection_stays_on_a_row_the_filter_shows() {
        let mut board = board_with(fleet(NOW));
        assert_eq!(board.selected_session(), Some("alpha"));
        board.set_filter(Some("opencode"), NOW);
        let selected = board.selection.selected().unwrap().to_owned();
        assert!(board.ids.contains(&selected), "{selected:?} is on the radar: {:?}", board.ids);
        board.act(&Action::Move(keys::Dir::Down), NOW);
        assert_eq!(board.selected_session(), Some("gamma"));
        // Nothing matches: no row, nothing selected, and the radar says so.
        board.set_filter(Some("nadie"), NOW);
        assert!(board.ids.is_empty() && board.selected_session().is_none());
        let text = drawn(&board, &State::default(), 120, 30);
        assert!(text.contains("sin coincidencias") && text.contains("filtro «nadie» · 0 de 3"), "{text}");
    }

    #[test]
    fn a_hosted_terminal_is_found_by_its_title_and_its_program() {
        let mut board = board_with(fleet(NOW));
        let mut server = hosted("srv-id");
        server.title = "Mi servidor".into();
        server.program = "pwsh".into();
        board.sync_hosted(vec![server], NOW);
        board.set_filter(Some("servidor"), NOW);
        assert_eq!(ids(&board).len(), 2, "its project and its row: {:?}", ids(&board));
        assert_eq!(board.content().unwrap().filter.as_ref().map(|f| (f.shown, f.total)), Some((1, 4)));
        board.set_filter(Some("pwsh"), NOW);
        assert_eq!(ids(&board).len(), 2);
    }

    #[test]
    fn the_radar_border_names_the_filter_and_its_count_in_the_colour_of_the_keys() {
        let mut board = board_with(fleet(NOW));
        board.set_filter(Some("codex"), NOW);
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
        let text = screen(&terminal);
        let top = text.lines().nth(1).unwrap();
        assert!(top.starts_with("╭ Radar ") && top.contains(" filtro «codex» · 1 de 3 "), "{top}");
        let x = top[..top.find("filtro").unwrap()].chars().count() as u16;
        assert_eq!(terminal.backend().buffer()[(x, 1)].fg, theme::CYAN);
        // Its bottom border counts what the filter left.
        assert!(text.contains("1 proyecto · 1 sesión"), "{text}");
    }

    /// Runs the loop with the fleet over `script` (keys, each drawn on its own frame) and returns the last frame.
    fn run(script: Vec<Event>) -> String {
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        let mut queue: VecDeque<Event> = [script, vec![ctrl_c()]].concat().into();
        let mut offered = Some(mirror(fleet(crate::collector::now_ms()), 1));
        run_loop_with(&mut terminal, || Ok(queue.pop_front()), || None, |_| offered.take(), || {}).unwrap();
        screen(&terminal)
    }

    #[test]
    fn typed_in_the_loop_the_filter_narrows_the_radar_q_is_a_letter_and_esc_brings_everything_back() {
        let typed = run([vec![press(KeyCode::Char('f'))], chars("codex")].concat());
        assert!(typed.contains("filtro «codex» · 1 de 3") && !typed.contains("✻ claude"), "{typed}");
        let row = typed.lines().last().map(input_part).unwrap();
        assert!(row.starts_with(" FILTRO  filtro ❯ codex") && words(row).ends_with("Enter mantener Esc borrar ↑ ↓ mover"), "{row:?}");
        // `q` is a letter of the query: the loop did not quit, the query has it (and nothing matches).
        let q = run([vec![press(KeyCode::Char('f'))], chars("qx")].concat());
        assert!(q.contains("filtro «qx» · 0 de 3") && q.contains("sin coincidencias"), "{q}");
        // Enter keeps it and gives the keys back to the radar: the bar offers to take it away.
        let kept = run([vec![press(KeyCode::Char('f'))], chars("codex"), vec![press(KeyCode::Enter)]].concat());
        assert!(kept.contains("filtro «codex» · 1 de 3"), "{kept}");
        assert!(words(kept.lines().last().map(input_part).unwrap()).starts_with("NORMAL Esc quitar f filtro o abrir"), "{kept}");
        // Esc clears it: the whole radar again.
        let cleared = run([vec![press(KeyCode::Char('f'))], chars("codex"), vec![press(KeyCode::Enter), press(KeyCode::Esc)]].concat());
        assert!(!cleared.contains("filtro «") && cleared.contains("✻ claude") && cleared.contains("⬡ codex"), "{cleared}");
    }

    #[test]
    fn alt_and_a_number_selects_that_hosted_terminal_and_the_angle_brackets_step_through_them() {
        let mut board = board_with(fleet(NOW));
        board.sync_hosted(vec![hosted("t1"), hosted("t2"), hosted("t3")], NOW);
        let order = board.hosted_order();
        assert_eq!(order, ["t-t1", "t-t2", "t-t3"], "the radar's order");
        assert!(board.act(&Action::Jump(2), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t2"));
        assert!(!board.act(&Action::Jump(2), NOW), "already there: nothing changes");
        assert!(!board.act(&Action::Jump(4), NOW), "there is no fourth terminal");
        assert!(!board.act(&Action::Jump(0), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t2"));
        // `>` and `<`: the next and the previous one, wrapping.
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Down), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t3"));
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Down), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t1"));
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Up), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t3"));
        // From a session that is not a terminal, `>` goes to the first one.
        let ids = board.ids.clone();
        board.selection.select_id("alpha", &ids);
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Down), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t1"));
        // A terminal in a folded project is found too: its project unfolds.
        let header = board.content().unwrap().tree.iter().find(|l| l.is_header() && l.line().contains("fixture")).unwrap().id().to_owned();
        board.collapsed.insert(header.clone());
        let ids = board.ids.clone();
        board.selection.select_id(&header, &ids);
        board.rebuild(NOW);
        assert!(board.act(&Action::Jump(3), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t3"));
        assert!(!board.collapsed.contains(&header));
        // The filter decides what the radar lists, the jumps included.
        board.set_filter(Some("codex"), NOW);
        assert!(board.hosted_order().is_empty() && !board.act(&Action::Jump(1), NOW));
    }

    /// chat-decision-selector S4–S5: the terminals one can switch to are the alive ones the radar lists, numbered
    /// without gaps; an ended one keeps its row on the radar (tui-remodel S4) and takes no number.
    #[test]
    fn an_ended_terminal_takes_no_number_so_the_jumps_and_the_steps_skip_it() {
        let mut board = board_with(fleet(NOW));
        let ended = crate::terminal::protocol::SessionInfo { alive: false, exit_code: Some(0), ..hosted("t2") };
        board.sync_hosted(vec![hosted("t1"), ended, hosted("t3")], NOW);
        let switchable: Vec<String> = board.switchable().iter().map(|s| s.id.clone()).collect();
        assert_eq!(switchable, ["t1", "t3"], "the alive ones only, in the radar's order");
        assert!(board.ids.iter().any(|id| id == "t-t2"), "the ended one is still a row of the radar: {:?}", board.ids);
        assert!(board.act(&Action::Jump(2), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t3"), "Ctrl+2 is the second tab, not the ended terminal");
        assert!(!board.act(&Action::Jump(3), NOW), "two terminals to switch to: there is no third");
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Down), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t1"), "`>` wraps over the alive ones");
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Up), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t3"));
        // From the row of the ended terminal, `>` goes to the first one.
        let ids = board.ids.clone();
        board.selection.select_id("t-t2", &ids);
        assert!(board.act(&Action::CycleTerminal(keys::Dir::Down), NOW));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("t1"));
    }

    #[test]
    fn a_session_whose_activity_moved_unseen_is_unread_until_it_is_selected() {
        let mut board = board_with(fleet(NOW));
        assert!(board.unread.is_empty(), "what is on the radar when the TUI starts is read");
        assert_eq!(board.selected_session(), Some("alpha"));
        // gamma (at rest) starts a new turn and beta gets its answer: both moved while alpha was selected.
        let mut events = fleet(NOW);
        events.push(at(Agent::Opencode, "gamma", Kind::Prompt, NOW + 1_000, "two"));
        events.push(at(Agent::Codex, "beta", Kind::Prompt, NOW + 1_000, "two"));
        events.push(at(Agent::Claude, "alpha", Kind::Message, NOW + 1_000, "one"));
        assert!(board.sync(Some(mirror(events.clone(), 2)), NOW + 2_000), "the dots are worth a frame");
        let unread: Vec<String> = board.content().unwrap().tree.iter().filter_map(|l| match l { tree::TreeLine::Session { row, .. } if row.unread => Some(row.id.clone()), _ => None }).collect();
        assert_eq!(unread, ["beta", "gamma"], "the selected one is the one being looked at");
        assert_eq!(board.content().unwrap().stats.unread, 2);
        let text = drawn(&board, &State::default(), 120, 30);
        assert!(text.contains("• 2 sin leer") && text.contains("ϟ opencode •"), "{text}");
        // Selecting one reads it; the other stays unread.
        board.act(&Action::Move(keys::Dir::Down), NOW + 2_000);
        board.act(&Action::Move(keys::Dir::Down), NOW + 2_000);
        assert_eq!(board.selected_session(), Some("beta"));
        assert_eq!(board.unread.iter().cloned().collect::<Vec<_>>(), ["gamma"]);
        assert_eq!(board.content().unwrap().stats.unread, 1);
        // Nothing new: the age ticking alone is no activity.
        board.sync(Some(mirror(events, 3)), NOW + 50_000);
        assert_eq!(board.content().unwrap().stats.unread, 1);
    }

    #[test]
    fn the_attached_terminal_is_never_unread_and_a_host_that_stalls_marks_nothing() {
        let mut board = board_with(fleet(NOW));
        board.sync_hosted(vec![hosted("t1"), hosted("t2")], NOW);
        board.watch(Some("t2"));
        let mut dead = hosted("t2");
        dead.alive = false;
        let mut also = hosted("t1");
        also.alive = false;
        board.sync_hosted(vec![also, dead], NOW + 1_000);
        assert!(board.unread.contains("t-t1") && !board.unread.contains("t-t2"), "t2 is attached, so its exit was seen: {:?}", board.unread);
        // A host that stops answering turns every terminal «host sin observación actual»: that is no activity of theirs.
        let mut board = board_with(fleet(NOW));
        board.sync_hosted(vec![hosted("t1")], NOW);
        board.host_seen = Some(std::time::Instant::now() - Duration::from_secs(5));
        board.sync_missions(None, NOW + 1_000);
        assert!(!board.host_current && board.unread.is_empty(), "{:?}", board.unread);
    }

    #[test]
    fn the_radar_marks_what_needs_the_user_and_the_avisos_pill_counts_it() {
        let board = board_with(fleet(NOW));
        let text = drawn(&board, &State::default(), 120, 30);
        assert!(text.contains("◆ ⬡ codex") && text.contains("espera permiso"), "{text}");
        assert!(text.lines().next().unwrap().contains("1 aviso"), "{text}");
    }
}

/// terminal-manager S8 and S10 with a terminal attached: F1 opens the help over the pane and its keys stay out of the
/// child; Ctrl+2 (keys rule 17) switches the pane to the second hosted terminal, whose snapshot it then shows; the next
/// key goes there, and Alt+1, the old jump, is the child's now.
#[test]
fn ctrl_and_a_number_switches_the_attached_pane_and_f1_reaches_the_help_not_the_child() {
    let host = terminal_view::FakeHost::start(vec![hosted("first-id"), hosted("second-id")], &[("first-id", b"primera-pantalla\r\n"), ("second-id", b"segunda-pantalla\r\n")]);
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("first-id"), hosted("second-id")], crate::collector::now_ms());
    assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("first-id"));
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let started = std::time::Instant::now();
    let ctrl2 = Event::Key(key(KeyCode::Char('2'), KeyModifiers::CONTROL, KeyEventKind::Press));
    let alt1 = Event::Key(key(KeyCode::Char('1'), KeyModifiers::ALT, KeyEventKind::Press));
    let (mut step, mut quiet) = (0, 0);
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        assert!(started.elapsed() < Duration::from_secs(10), "stuck at step {step}: {:?}", host.ops());
        if wait.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        quiet += 1;
        let ready = quiet > 6;
        let event = match step {
            0 => Some(press(KeyCode::Char('o'))),
            1 if ready && host.count("list") >= 2 => Some(press(KeyCode::F(1))),
            2 if ready => Some(press(KeyCode::Char('x'))),
            3 if ready => Some(press(KeyCode::Esc)),
            4 if ready => Some(ctrl2.clone()),
            5 if ready && host.count("attach") == 2 && host.count("list") >= 4 => Some(press(KeyCode::Char('y'))),
            6 if ready && host.writes() == vec![b"y".to_vec()] => Some(alt1.clone()),
            7 if ready && host.writes().len() == 2 => Some(scripted_quit()),
            _ => return Ok(None),
        };
        step += 1;
        quiet = 0;
        Ok(event)
    };
    let (_events, rx) = std::sync::mpsc::channel();
    run_loop_hosted(&mut terminal, source, || None, |_| None, Some(Panel::new(std::sync::Arc::new(Quiet), rx)), || {}, || {}, board, host.config()).unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains("segunda-pantalla") && !frame.contains("primera-pantalla"), "the pane shows the second terminal\n{frame}");
    assert_eq!(host.writes(), vec![b"y".to_vec(), b"\x1b1".to_vec()], "F1, the `x` under the help and its Esc never reached a child: {:?}", host.writes());
    assert_eq!(host.count("attach"), 2, "Alt+1 switched nothing: {:?}", host.ops());
    assert!(host.count("detach") >= 1 && host.only_views(), "the first one was detached, never stopped: {:?}", host.ops());
}

/// An engine that counts the cancels it is asked for (a pending confirmation dismissed by Esc is one).
struct Cancels(Arc<std::sync::atomic::AtomicUsize>);
impl chat::Engine for Cancels {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// terminal-manager S8: Esc on the radar filter clears the filter and never dismisses AETHER's pending confirmation; with
/// no filter Esc leaves it alone too: only the explicit cancel (Ctrl+X) discards a live proposal.
#[test]
fn esc_never_dismisses_a_pending_confirmation_and_ctrl_x_still_does() {
    let run = |keys: Vec<Event>| {
        let cancels = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(crate::aether::AetherEvent::Confirm { title: "Crear".into(), what: "algo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: u64::MAX }).unwrap();
        let panel = Panel::new(Arc::new(Cancels(cancels.clone())), rx);
        let mut script = vec![None];
        script.extend(keys.into_iter().flat_map(|key| [Some(key), None]));
        script.push(Some(scripted_quit()));
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
        (cancels.load(std::sync::atomic::Ordering::SeqCst), screen(&terminal))
    };
    let (cancels, frame) = run(vec![press(KeyCode::Char('f')), press(KeyCode::Char('x')), press(KeyCode::Esc)]);
    assert_eq!(cancels, 0, "the typed filter took the Esc\n{frame}");
    assert!(!frame.contains("filtro «") && frame.lines().last().map(input_part).unwrap().starts_with(" NORMAL "), "{frame}");
    let (cancels, _) = run(vec![press(KeyCode::Char('f')), press(KeyCode::Char('x')), press(KeyCode::Enter), press(KeyCode::Esc)]);
    assert_eq!(cancels, 0, "a kept filter took it too");
    let (cancels, _) = run(vec![press(KeyCode::Esc)]);
    assert_eq!(cancels, 0, "with no filter Esc leaves the live proposal alone");
    let (cancels, _) = run(vec![press(KeyCode::Esc), press(KeyCode::Esc)]);
    assert_eq!(cancels, 0, "and so does a second Esc");
    let (cancels, _) = run(vec![Event::Key(key(KeyCode::Char('x'), KeyModifiers::CONTROL, KeyEventKind::Press))]);
    assert_eq!(cancels, 1, "Ctrl+X is the explicit cancel and keeps discarding it");
}

/// terminal-manager S12: the loop sends every frame in the active theme; the default one is the frame as drawn.
#[test]
fn the_loop_draws_every_frame_in_the_active_theme() {
    let frame = |theme: &str| {
        settings::set_root(None);
        theme::set_theme(theme).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        let mut events: VecDeque<Event> = vec![press(KeyCode::Char('?')), ctrl_c()].into();
        run_loop(&mut terminal, || Ok(events.pop_front()), || None, || {}).unwrap();
        theme::set_theme("constelación").unwrap();
        terminal.backend().buffer().clone()
    };
    let default = frame("constelación");
    let light = frame("claro");
    assert_eq!(default.area, light.area);
    // Same symbols, other colours: the canvas, the bars, the help window and its halo.
    assert_eq!(default.content.iter().map(|c| c.symbol()).collect::<String>(), light.content.iter().map(|c| c.symbol()).collect::<String>());
    let corner = |buf: &ratatui::buffer::Buffer| (buf[(0, 0)].bg, buf[(99, 23)].bg);
    assert_eq!(corner(&default), (theme::SURFACE, theme::SURFACE), "the HUD and the input bar");
    assert_eq!(corner(&light), (ratatui::style::Color::Rgb(242, 243, 248), ratatui::style::Color::Rgb(242, 243, 248)));
    let changed = default.content.iter().zip(&light.content).filter(|(a, b)| a.bg != b.bg).count();
    assert!(changed > default.content.len() * 9 / 10, "{changed} of {} cells", default.content.len());
    assert!(light.content.iter().all(|cell| cell.bg != theme::CANVAS && cell.bg != theme::SURFACE), "no dark canvas is left");
}

/// tui-remodel S2: the status bar the loop draws does not repeat what the panels say. The chat's provider · model ·
/// effort is the AETHER panel's title, and the hosted agents are rows of the radar, counted with its sessions.
#[test]
fn the_drawn_status_bar_leaves_the_chats_engine_to_the_aether_panel_and_the_hosted_agents_to_the_radar() {
    let mut board = Board::default();
    let mut dead = hosted("dead-one");
    (dead.alive, dead.exit_code) = (false, Some(0));
    board.sync_hosted(vec![hosted("alive-one"), hosted("alive-two"), dead], crate::collector::now_ms());
    let (_d, _db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let label = panel.engine_label().expect("a chat has a label");
    let mut terminal = Terminal::new(TestBackend::new(220, 30)).unwrap();
    terminal.draw(|f| render_board_chat(f, &State::default(), None, board.content(), &Picker::default(), Some(&panel))).unwrap();
    let text = screen(&terminal);
    let hud = text.lines().next().unwrap().to_owned();
    assert!(!hud.contains(&label) && !hud.contains("alojado"), "{hud:?}");
    assert!(hud.contains("3 sesiones") && !hud.contains("PLAN"), "the radar's sessions, and no mode pill is shown: {hud:?}");
    assert!(text.lines().skip(1).any(|row| row.contains(&format!("✦ AETHER · {label}"))), "the AETHER panel is where the engine is named\n{text}");
}

/// terminal-manager S8: the radar's keys manage its hosted terminals through the typed commands (`/new`, `/stop`,
/// `/restart`), over the real engine: a fake host, a temporary database and a model that counts its calls, so a test
/// proves AETHER asks before anything runs and the model is never reached.
mod terminal_management {
    use super::*;
    use crate::assistant::actions::Terminals;
    use crate::assistant::{AssistantError, Provider, ProviderReply};
    use crate::terminal::protocol::{native_launch_run, ExpectedOwner, ProgramInfo, SessionInfo, TermError};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct Counting(Arc<AtomicUsize>);
    impl Provider for Counting {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "counting".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &crate::assistant::Limits) -> Result<ProviderReply, AssistantError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(ProviderReply { response: r#"{"say":"respuesta del modelo"}"#.into(), model: "counting".into(), usage: None })
        }
    }

    /// The host: what the test says it holds; writes, kills and starts are logged, never run. `lists` counts every
    /// listing, `asked` the ones a command made on the chat's turn thread (`aether-turn`), which its question follows.
    pub(super) struct Host { pub(super) sessions: Mutex<Vec<SessionInfo>>, pub(super) log: Mutex<Vec<String>>, lists: AtomicUsize, asked: AtomicUsize }
    impl Terminals for Host {
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
            self.lists.fetch_add(1, Ordering::SeqCst);
            if std::thread::current().name() == Some("aether-turn") {
                self.asked.fetch_add(1, Ordering::SeqCst);
            }
            Ok(self.sessions.lock().unwrap().clone())
        }
        fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
            Ok(vec![ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true }])
        }
        fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
            self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
            Ok(())
        }
        fn kill(&self, id: &str) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("kill {id}")); Ok(()) }
        fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec!["listo".into()]) }
        fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
            self.log.lock().unwrap().push(format!("spawn {program} {cwd}"));
            Ok("n1".into())
        }
        fn forget(&self, id: &str) -> Result<(), TermError> {
            self.log.lock().unwrap().push(format!("forget {id}"));
            self.sessions.lock().unwrap().retain(|s| s.id != id);
            Ok(())
        }
    }
    impl Host {
        pub(super) fn log(&self) -> Vec<String> { self.log.lock().unwrap().clone() }
    }

    pub(super) fn agent(id: &str, title: &str, cwd: &str, alive: bool) -> SessionInfo {
        SessionInfo {
            id: id.into(), program: "codex".into(), title: title.into(), cwd: cwd.into(), linked_session_id: None, started_ms: 1,
            alive, exit_code: (!alive).then_some(0), idle_ms: Some(5_000), agents: native_launch_run(id, "codex", cwd, 1).into_iter().collect(),
        }
    }

    /// A temporary data folder with a working root (`proj` inside it), removed when the test ends.
    pub(super) struct Rig { pub(super) dir: std::path::PathBuf, pub(super) host: Arc<Host>, pub(super) model: Arc<AtomicUsize>, pub(super) store: Arc<crate::store::EventStore> }
    impl Drop for Rig {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
    }
    impl Rig {
        pub(super) fn new(sessions: impl FnOnce(&str) -> Vec<SessionInfo>) -> (Rig, Panel) {
            let dir = super::work_root_fixture("aether-tui-manage");
            std::fs::create_dir_all(dir.join("proj")).unwrap();
            let folder = dir.join("proj").to_string_lossy().into_owned();
            let db = dir.join(crate::persistence::DB_FILE);
            crate::persistence::Memory::open(&db).unwrap().aether_add_root(&dir.to_string_lossy(), 1).unwrap();
            let host = Arc::new(Host { sessions: Mutex::new(sessions(&folder)), log: Mutex::new(vec![]), lists: AtomicUsize::new(0), asked: AtomicUsize::new(0) });
            let model = Arc::new(AtomicUsize::new(0));
            let counting = model.clone();
            let store = Arc::new(crate::store::EventStore::new(32));
            let parts = assistant::Parts { store: store.clone(), usage: Arc::new(Vec::new), claude: Arc::new(crate::usage::ClaudeUsageStatus::default) };
            let chat = assistant::assemble_with(&db, parts, move || assistant::Providers {
                primary: Arc::new(Counting(counting)), fallback: None, limits: crate::assistant::Limits::default(), key_reader: Arc::new(|| None),
            }, host.clone()).ok().expect("assembles over an existing database");
            // The host observation reads the store's hidden set, as the real client wires it (`tui::run`).
            let panel = Panel::open(chat).observe_host_with(host.clone(), store.hidden());
            (Rig { dir, host, model, store }, panel)
        }
        pub(super) fn folder(&self) -> String { self.dir.join("proj").to_string_lossy().into_owned() }
        pub(super) fn listed(&self) -> usize { self.host.lists.load(Ordering::SeqCst) }
        /// Listings a command made: once its tool checked the host, its question is out.
        pub(super) fn asked(&self) -> usize { self.host.asked.load(Ordering::SeqCst) }
        /// Whether AETHER has persisted a reply containing `needle` (waiting past host side-effects and SQLite commit).
        pub(super) fn replied(&self, needle: &str) -> bool {
            crate::persistence::Memory::open(&self.dir.join(crate::persistence::DB_FILE)).ok().is_some_and(|m| {
                m.conversation_turns("tui", 20).into_iter().chain(m.aether_turns(20))
                    .any(|t| t.role == "aether" && t.text.contains(needle))
            })
        }
    }

    /// One step of a run: the event, sent once `ready` holds and the loop has been quiet for a few polls.
    pub(super) type Step<'a> = (Box<dyn Fn() -> bool + 'a>, Event);

    /// Runs the loop over `steps` with `panel` and `board` at 140×60 (room for AETHER's question and its answer), then
    /// quits; the last frame.
    pub(super) fn drive(panel: Panel, board: Board, steps: Vec<Step<'_>>) -> String {
        drive_on(panel, board, steps, crate::terminal::client::ClientConfig::for_app())
    }

    /// `drive` with the terminals a pane attaches to behind `config`.
    fn drive_on(panel: Panel, board: Board, steps: Vec<Step<'_>>, config: crate::terminal::client::ClientConfig) -> String {
        let mut steps: VecDeque<Step> = steps.into();
        steps.push_back((Box::new(|| true), scripted_quit()));
        let mut terminal = Terminal::new(TestBackend::new(140, 60)).unwrap();
        let started = std::time::Instant::now();
        let mut quiet = 0;
        let source = |wait: Duration| -> io::Result<Option<Event>> {
            assert!(started.elapsed() < Duration::from_secs(20), "stuck with {} steps left", steps.len());
            if wait.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(wait.min(Duration::from_millis(10)));
            quiet += 1;
            if quiet > 12 && steps.front().is_some_and(|(ready, _)| ready()) {
                quiet = 0;
                return Ok(steps.pop_front().map(|(_, event)| event));
            }
            Ok(None)
        };
        run_loop_hosted(&mut terminal, source, || None, |_| None, Some(panel), || {}, || {}, board, config).unwrap();
        screen(&terminal)
    }

    pub(super) fn now() -> Box<dyn Fn() -> bool> { Box::new(|| true) }

    /// The board the runs start from: the host's programs as the loop would read them.
    pub(super) fn board() -> Board {
        Board { programs: Some(vec![ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true }]), ..Board::default() }
    }

    pub(super) fn says(frame: &str, text: &str) -> bool {
        frame.split_whitespace().collect::<Vec<_>>().join(" ").contains(text)
    }

    fn radar_rows(frame: &str) -> String {
        let mut lines = frame.lines();
        let top = lines.find(|line| line.starts_with("╭ Radar ")).expect("visible radar");
        let right = top.chars().position(|ch| ch == '╮').expect("radar right border");
        lines.take_while(|line| line.starts_with('│'))
            .map(|line| line.chars().skip(1).take(right - 1).collect::<String>())
            .collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn n_picks_a_program_and_the_selected_sessions_folder_and_aether_asks_before_starting_it() {
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let folder = rig.folder();
        let steps: Vec<Step> = vec![
            // The radar has the host's terminal (its row is selected) once the observation listed it.
            (Box::new(|| rig.listed() >= 2), press(KeyCode::Char('n'))),
            (now(), press(KeyCode::Enter)),
            (now(), press(KeyCode::Enter)),
            // The selected folder is a saved authorized root: no redundant approval is needed.
            (Box::new(|| !rig.host.log().is_empty()), press(KeyCode::Esc)),
        ];
        let frame = drive(panel, board(), steps);
        assert_eq!(rig.host.log(), [format!("spawn codex {folder}")], "exactly one launch in the selected authorized folder\n{frame}");
        assert!(says(&frame, "Agente iniciado"), "the launch completed\n{frame}");
        assert!(!says(&frame, "voy a iniciar codex"), "no redundant approval for the saved root\n{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0, "the command never reached the model");
    }

    #[test]
    fn the_picker_is_drawn_over_the_radar_and_esc_closes_it_without_running_anything() {
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let frame = drive(panel, board(), vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('n')))]);
        assert!(frame.contains("Nueva terminal · programa") && frame.lines().any(|l| l.contains("│ ❯ ") && l.contains(" Codex ")) && frame.contains(picker::ASKS), "{frame}");
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('n'))), (now(), press(KeyCode::Enter))];
        let frame = drive(panel, board(), steps);
        // A long folder keeps its end in view, and why it is offered beside it.
        let row = frame.lines().find(|l| l.contains(&format!("{}proj  ", std::path::MAIN_SEPARATOR))).unwrap_or_else(|| panic!("{frame}"));
        assert!(frame.contains("Nueva terminal · carpeta para codex") && row.contains(picker::SESSION_PROJECT) && row.contains('❯'), "{frame}");
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('n'))), (now(), press(KeyCode::Esc)), (now(), press(KeyCode::Char('j')))];
        let frame = drive(panel, board(), steps);
        assert!(!frame.contains("Nueva terminal"), "Esc closed it, and the next key is the radar's again\n{frame}");
        assert!(rig.host.log().is_empty() && rig.asked() == 0, "nothing ran, nothing was asked");
    }

    #[test]
    fn x_and_shift_r_stop_and_restart_the_selected_hosted_terminal_only_after_aethers_question() {
        for (key, question) in [('x', "detener codex · proj"), ('R', "volver a iniciar Codex")] {
            let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
            let steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char(key))), (Box::new(|| rig.asked() >= 1), press(KeyCode::Char('j')))];
            let frame = drive(panel, board(), steps);
            assert!(says(&frame, question), "{key}: AETHER asks first\n{frame}");
            assert!(rig.host.log().is_empty(), "{key}: nothing stopped or started before the yes");
            assert_eq!(rig.model.load(Ordering::SeqCst), 0);
        }
        // An ended terminal has nothing to close: the chat says so and nothing is asked.
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, false), agent("a2", "docs", folder, true)]);
        let frame = drive(panel, board(), vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('x')))]);
        assert!(says(&aether_note(&frame), "t-a1 ya terminó"), "{frame}");
        assert!(!says(&frame, "voy a detener") && rig.host.log().is_empty(), "{frame}");
    }

    /// A radar whose one session no terminal of the host runs: an agent Radar only observes.
    fn foreign_board() -> Board {
        let now = crate::collector::now_ms();
        let mut board = board();
        let mut event = AgentEvent::new(crate::model::Agent::Claude, "s-ajena", now - 1_000, crate::model::Kind::Prompt);
        event.project = Some(r"C:\ajeno\proyecto".into());
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(vec![event]) }), now);
        assert_eq!(board.selected_session(), Some("s-ajena"));
        board
    }

    #[test]
    fn on_a_row_radar_does_not_host_x_and_shift_r_say_they_cannot_and_n_still_offers_its_project() {
        for (key, note) in [('x', NOT_HOSTED_CLOSE), ('R', NOT_HOSTED_RESTART)] {
            let (_events, panel) = chat_with_reply(None);
            let frame = panel_run(panel, foreign_board(), vec![Some(press(KeyCode::Char(key)))]);
            assert!(says(&aether_note(&frame), note), "{key}\n{frame}");
        }
        let (_events, panel) = chat_with_reply(None);
        let frame = panel_run(panel, foreign_board(), vec![Some(press(KeyCode::Char('n'))), Some(press(KeyCode::Enter))]);
        assert!(frame.contains(r"❯ C:\ajeno\proyecto") && frame.contains(picker::SESSION_PROJECT), "{frame}");
    }

    #[test]
    fn d_forgets_an_ended_hosted_terminal_only_after_aethers_question_and_says_an_alive_one_must_be_closed_first() {
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, false), agent("a2", "docs", folder, true)]);
        let before_yes = Mutex::new(None);
        let steps: Vec<Step> = vec![
            (Box::new(|| rig.listed() >= 2), press(KeyCode::Char('d'))),
            (Box::new(|| rig.asked() >= 1), press(KeyCode::Char('i'))),
            (Box::new(|| { *before_yes.lock().unwrap() = Some(rig.host.log()); true }), press(KeyCode::Char('s'))),
            (now(), press(KeyCode::Char('í'))),
            (now(), press(KeyCode::Enter)),
            (Box::new(|| !rig.host.log().is_empty() && rig.replied("Terminal olvidada.")), press(KeyCode::Esc)),
        ];
        let frame = drive(panel, board(), steps);
        assert_eq!(before_yes.lock().unwrap().clone(), Some(vec![]), "nothing was forgotten before the yes\n{frame}");
        assert_eq!(rig.host.log(), ["forget a1"]);
        assert!(says(&frame, "olvidar t-a1 (codex · proj)") && !says(&frame, "Para esto necesito tu OK") && says(&frame, "Terminal olvidada."), "{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0);
        // Alive (tui-remodel S4): it has to be closed to leave the radar, so `d` asks what `x` asks; nothing is stopped
        // before the yes.
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('d'))), (Box::new(|| rig.asked() >= 1), press(KeyCode::Char('j')))];
        let frame = drive(panel, board(), steps);
        assert!(says(&frame, "detener codex · proj"), "{frame}");
        assert!(rig.host.log().is_empty(), "nothing stopped before the yes\n{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn d_hides_a_session_radar_only_observes_at_once_and_says_how_to_bring_it_back() {
        // tui-remodel S4: «permite borrar sesiones del radar, ahora mismo no veo ninguna accion para borrarlo.»
        let (rig, panel) = Rig::new(|_| vec![]);
        let now = crate::collector::now_ms();
        let mut event = AgentEvent::new(crate::model::Agent::Claude, "s-ajena", now - 1_000, crate::model::Kind::Prompt);
        event.project = Some(rig.folder());
        rig.store.push(event.clone());
        let mut board = board();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(vec![event]) }), now);
        assert_eq!(board.selected_session(), Some("s-ajena"));
        let steps: Vec<Step> = vec![(Box::new(|| true), press(KeyCode::Char('d'))), (Box::new(|| rig.store.hidden().contains("s-ajena")), press(KeyCode::Char('j')))];
        let frame = drive(panel, board, steps);
        // The flag every view reads: what the radar reads next no longer lists the session. Nothing is erased (the
        // event is still in the store), no process is touched, and nothing was asked or sent to the model.
        assert!(rig.store.hidden().contains("s-ajena") && rig.store.snapshot().is_empty(), "{frame}");
        assert!(says(&frame, "Agente oculto") && says(&frame, "Oculté") && says(&frame, "/unhide s-ajena"), "{frame}");
        assert!(!says(&frame, "voy a") && rig.host.log().is_empty(), "{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0);
        rig.store.hidden().replace_ids(Default::default());
        assert_eq!(rig.store.snapshot().len(), 1, "shown again, the session is all there");
        // With a project header selected there is no session to take away: the chat says what to select.
        let (_events, panel) = chat_with_reply(None);
        let mut on_header = foreign_board();
        on_header.act(&Action::Move(keys::Dir::Up), crate::collector::now_ms());
        assert_eq!(on_header.selected_session(), None);
        let frame = panel_run(panel, on_header, vec![Some(press(KeyCode::Char('d')))]);
        assert!(says(&aether_note(&frame), NOTHING_TO_REMOVE), "{frame}");
    }

    #[test]
    fn an_open_request_rechecks_a_cached_terminal_against_the_pending_host_snapshot() {
        let (rig, mut panel) = Rig::new(|_| vec![]);
        let target = hosted("removed-id");
        let host = terminal_view::FakeHost::start(vec![target.clone()], &[]);
        let mut board = Board::default();
        board.sync_hosted(vec![target], crate::collector::now_ms());
        assert_eq!(board.hosted[0].id, "removed-id");
        // The observation publishes the empty first listing before starting its second. The board still holds the
        // old row, and no one has drained the pending host snapshot.
        let started = std::time::Instant::now();
        while rig.listed() < 2 {
            assert!(started.elapsed() < Duration::from_secs(5), "the observation never published");
            std::thread::sleep(Duration::from_millis(10));
        }
        panel.push_request(chat::Request::OpenTerminal("removed-id".into()));
        let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
        let (mut state, mut attached, mut leaving, mut selection) = (State::default(), None, Vec::new(), None);
        let changed = answer_requests(&mut terminal, &mut panel, &mut board, &mut state, &mut attached, &mut leaving, &mut selection, &host.config()).unwrap();
        let opened = attached.is_some();
        leaving.extend(attached.take().map(terminal_view::Attached::close).unwrap_or_default());
        for worker in leaving {
            let _ = worker.join();
        }
        assert!(changed);
        assert!(!opened, "a cached hit must not attach after the host removed it");
        assert_eq!(panel.note(), Some("La terminal t-removed-id ya no está en el radar; no se abrió nada."));
        assert_eq!(host.count("attach"), 0);
    }

    #[test]
    fn d_shows_the_completed_hide_on_the_first_input_frame() {
        use std::cell::Cell;

        let (rig, panel) = Rig::new(|_| vec![]);
        let mut event = AgentEvent::new(crate::model::Agent::Claude, "s-ajena", crate::collector::now_ms() - 1_000, crate::model::Kind::Prompt);
        event.project = Some(r"C:\ajeno\first-frame-radar".into());
        rig.store.push(event);
        let mut terminal = Terminal::new(TestBackend::new(140, 60)).unwrap();
        let frames = Cell::new(0);
        let mut step = 0;
        let source = |_| -> io::Result<Option<Event>> {
            step += 1;
            match step {
                1 => Ok(Some(press(KeyCode::Char('d')))),
                2 => {
                    let started = std::time::Instant::now();
                    while !rig.store.hidden().contains("s-ajena") {
                        assert!(started.elapsed() < Duration::from_secs(5), "the hide command never completed");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(None)
                }
                3 => Ok(Some(scripted_quit())),
                _ => panic!("read past the script"),
            }
        };
        let mirror = |last: Option<&FeedKey>| {
            // Make the changed visibility available for the first input frame only, so a later periodic read
            // cannot mask a stale frame. Unchanged visibility does not produce another event snapshot.
            (frames.get() < 2).then(|| {
                let key = [u64::from(rig.store.hidden().contains("s-ajena")), 0, 0];
                Mirror { key, coverage: Coverage::Live, offset_min: 0, events: (last != Some(&key)).then(|| rig.store.snapshot()) }
            })
        };
        run_loop_hosted(&mut terminal, source, || None, mirror, Some(panel), || {}, || frames.set(frames.get() + 1), board(), crate::terminal::client::ClientConfig::for_app()).unwrap();
        let frame = screen(&terminal);
        assert!(frames.get() >= 2, "the action must draw a frame");
        let rows = radar_rows(&frame);
        assert!(rows.contains("sin sesiones activas"), "the first input frame must show an empty radar:\n{rows}");
        assert!(rig.store.hidden().contains("s-ajena"));
        assert!(rig.store.snapshot().is_empty() && rig.host.log().is_empty());
    }

    /// A rig whose radar has a session Radar only observes (`s-ajena`) and a live hosted terminal (`t-a1`), and the
    /// board that lists the session.
    fn crowded_radar() -> (Rig, Panel, Board) {
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let now = crate::collector::now_ms();
        let mut event = AgentEvent::new(crate::model::Agent::Claude, "s-ajena", now - 1_000, crate::model::Kind::Prompt);
        event.project = Some(rig.folder());
        rig.store.push(event.clone());
        let mut board = board();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(vec![event]) }), now);
        (rig, panel, board)
    }

    #[test]
    fn shift_d_hides_every_radar_row_at_once_without_asking_or_stopping_anything() {
        let (rig, panel, board) = crowded_radar();
        let hidden = || rig.store.hidden().contains("s-ajena") && rig.store.hidden().contains("t-a1");
        let steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('D'))), (Box::new(hidden), press(KeyCode::Char('j')))];
        let frame = drive(panel, board, steps);
        assert!(hidden(), "both rows carry the /hide flag\n{frame}");
        assert!(says(&frame, "Oculté 2 filas del radar") && says(&frame, "/unhide"), "{frame}");
        assert!(!frame.contains("t-a1") && !frame.contains("s-ajena"), "neither row is on the radar any more\n{frame}");
        assert!(rig.host.log().is_empty() && rig.asked() == 0, "nothing stopped, nothing asked\n{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0);
        // Reversible: shown again, the session is all there.
        rig.store.hidden().replace_ids(Default::default());
        assert_eq!(rig.store.snapshot().len(), 1);
    }

    #[test]
    fn the_clear_command_hides_the_radar_and_clears_the_conversation_and_an_argument_does_neither() {
        let (rig, panel, board) = crowded_radar();
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('i')))];
        steps.extend(command("clear").into_iter().map(|event| (now(), event)));
        let frame = drive(panel, board, steps);
        assert!(rig.store.hidden().contains("s-ajena") && rig.store.hidden().contains("t-a1"), "{frame}");
        let note = aether_note(&frame);
        assert!(says(&note, "Oculté 2 filas del radar") && says(&note, "Conversación limpiada"), "{frame}");
        let rows = radar_rows(&frame);
        assert!(rows.contains("sin sesiones activas"), "no cleared row may reappear on the radar:\n{rows}");
        assert!(rig.host.log().is_empty() && rig.asked() == 0, "nothing stopped, nothing asked\n{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0);
        let (rig, panel, board) = crowded_radar();
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('i')))];
        steps.extend(command("clear todo").into_iter().map(|event| (now(), event)));
        let frame = drive(panel, board, steps);
        assert!(rig.store.hidden().is_empty(), "an argument hides nothing\n{frame}");
        assert!(says(&aether_note(&frame), "Uso: /clear"), "{frame}");
    }

    /// `/clear` and then `line`, both typed.
    fn clear_then<'a>(rig: &'a Rig, line: &str) -> Vec<Step<'a>> {
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('i')))];
        steps.extend(command("clear").into_iter().map(|event| (now(), event)));
        let mut typed = command(line).into_iter();
        steps.extend(typed.next().map(|event| -> Step { (Box::new(|| rig.store.hidden().contains("t-a1")), event) }));
        steps.extend(typed.map(|event| (now(), event)));
        steps
    }

    #[test]
    fn after_clear_open_lists_the_hidden_agents_and_enter_brings_one_back_and_opens_it() {
        let (rig, panel, board) = crowded_radar();
        let frame = drive(panel, board, clear_then(&rig, "open"));
        let row = frame.lines().find(|l| l.contains("❯") && l.contains("Codex")).unwrap_or_else(|| panic!("the hidden agent is listed\n{frame}"));
        assert!(row.contains("proj") && row.contains("build") && row.contains("oculto · activo") && row.contains("t-a1"), "{row}");
        assert!(frame.contains("más ocultos") && frame.contains("Lo devuelve al radar y abre su terminal"), "{frame}");
        assert!(rig.store.hidden().contains("t-a1"), "looking changes nothing");

        let (rig, panel, board) = crowded_radar();
        let host = terminal_view::FakeHost::start(vec![hosted("a1")], &[("a1", b"pantalla-de-build\r\n")]);
        let mut steps = clear_then(&rig, "open");
        steps.push((now(), press(KeyCode::Enter)));
        steps.push((Box::new(|| host.count("attach") == 1), press(KeyCode::Char('z'))));
        let frame = drive_on(panel, board, steps, host.config());
        assert!(!rig.store.hidden().contains("t-a1"), "it is back on the radar\n{frame}");
        assert!(rig.store.hidden().contains("s-ajena"), "only the chosen one\n{frame}");
        assert!(frame.contains("pantalla-de-build") && frame.contains("foco: terminal"), "{frame}");
        assert_eq!(rig.model.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn after_clear_unhide_names_each_agent_and_enter_shows_the_chosen_one() {
        let (rig, panel, board) = crowded_radar();
        let frame = drive(panel, board, clear_then(&rig, "unhide"));
        let row = |text: &str| frame.lines().find(|l| l.contains(text) && l.contains("oculto ahora")).unwrap_or_else(|| panic!("no {text}\n{frame}"));
        assert!(row("Codex").contains("❯") && row("Codex").contains("proj") && row("Codex").contains("sigue activo"), "{frame}");
        assert!(row("Claude Code").contains("proj") && row("Claude Code").contains("s-ajena"), "{frame}");
        let (rig, panel, board) = crowded_radar();
        let mut steps = clear_then(&rig, "unhide");
        steps.extend([(now(), press(KeyCode::Down)), (now(), press(KeyCode::Enter)), (Box::new(|| !rig.store.hidden().contains("s-ajena")) as Box<dyn Fn() -> bool>, press(KeyCode::Esc))]);
        let frame = drive(panel, board, steps);
        assert!(!rig.store.hidden().contains("s-ajena") && rig.store.hidden().contains("t-a1"), "{frame}");
        assert!(says(&frame, "Volví a mostrar a «claude"), "{frame}");
    }

    #[test]
    fn a_command_with_no_agent_to_choose_says_why_and_the_popup_lists_the_hidden_ones_too() {
        let (rig, panel) = Rig::new(|_| vec![]);
        let steps = std::iter::once((Box::new(|| rig.listed() >= 2) as Box<dyn Fn() -> bool>, press(KeyCode::Char('i'))))
            .chain(command("stop").into_iter().map(|event| (now(), event))).collect();
        let frame = drive(panel, board(), steps);
        assert!(says(&aether_note(&frame), "No hay agentes activos. /new inicia uno.") && !frame.contains("Uso: /stop"), "{frame}");
        let (rig, panel, board) = crowded_radar();
        let mut steps = clear_then(&rig, "open ");
        steps.pop();
        let frame = drive(panel, board, steps);
        assert!(frame.lines().any(|l| l.contains("❯ Codex") && l.contains("oculto · activo · t-a1")), "{frame}");
    }

    /// Each character of `text` as a step of its own.
    fn typing(text: &str) -> Vec<Step<'static>> {
        chars(text).into_iter().map(|event| (now(), event)).collect()
    }

    #[test]
    fn r_names_the_selected_hosted_terminal_on_this_computer_and_the_detail_and_the_settings_keep_it() {
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        settings::set_root(Some(rig.dir.clone()));
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('r')))];
        steps.extend(typing("mi revisor"));
        let frame = drive(panel, board(), steps);
        assert!(frame.contains("Nombre de t-a1") && frame.contains("nombre ❯ mi revisor"), "the prompt, while it is typed\n{frame}");
        assert!(settings::saved_aliases().is_empty(), "nothing is saved before Enter");
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        settings::set_root(Some(rig.dir.clone()));
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('r')))];
        steps.extend(typing("mi revisor"));
        steps.push((now(), press(KeyCode::Enter)));
        let frame = drive(panel, board(), steps);
        assert_eq!(settings::saved_aliases(), settings::Aliases::from([("a1".to_owned(), "mi revisor".to_owned())]));
        assert!(frame.contains("terminal: t-a1 «mi revisor» · codex"), "the radar's detail names it\n{frame}");
        assert!(says(&aether_note(&frame), "t-a1 se llama ahora «mi revisor» en este equipo."), "{frame}");
        assert!(rig.host.log().is_empty() && rig.asked() == 0, "a name is this computer's: the host and AETHER are not asked");
        // The prompt starts from the name it has; an empty one takes it away, Esc keeps it.
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        settings::set_root(Some(rig.dir.clone()));
        settings::save_alias("a1", Some("viejo")).unwrap();
        let named = || Board { aliases: settings::saved_aliases(), ..board() };
        let steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('r'))), (now(), press(KeyCode::Char('x'))), (now(), press(KeyCode::Esc))];
        let frame = drive(panel, named(), steps);
        assert_eq!(settings::saved_aliases().get("a1").map(String::as_str), Some("viejo"), "Esc changed nothing\n{frame}");
        let (rig2, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true)]);
        let mut steps: Vec<Step> = vec![(Box::new(|| rig2.listed() >= 2), press(KeyCode::Char('r')))];
        steps.extend((0..5).map(|_| (now(), press(KeyCode::Backspace))));
        steps.push((now(), press(KeyCode::Enter)));
        let frame = drive(panel, named(), steps);
        assert!(settings::saved_aliases().is_empty(), "{frame}");
        assert!(frame.contains("terminal: t-a1 · codex") && says(&aether_note(&frame), "t-a1 ya no tiene nombre propio."), "{frame}");
        settings::set_root(None);
        drop(rig);
        // A row the host does not run gets no name.
        let (_events, panel) = chat_with_reply(None);
        let frame = panel_run(panel, foreign_board(), vec![Some(press(KeyCode::Char('r')))]);
        assert!(says(&aether_note(&frame), NOT_HOSTED_RENAME) && !frame.contains("Nombre de"), "{frame}");
    }

    #[test]
    fn slash_alias_names_a_terminal_by_its_ref_prefix_or_name_and_without_a_name_takes_it_away() {
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true), agent("a2", "docs", folder, true)]);
        settings::set_root(Some(rig.dir.clone()));
        let typed = |line: &str| -> Vec<Step<'static>> { command(line).into_iter().map(|event| (now(), event)).collect() };
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('j')))];
        steps.extend(typed("alias docs escritor"));
        let frame = drive(panel, board(), steps);
        assert_eq!(settings::saved_aliases(), settings::Aliases::from([("a2".to_owned(), "escritor".to_owned())]), "{frame}");
        assert!(says(&aether_note(&frame), "t-a2 se llama ahora «escritor» en este equipo."), "{frame}");
        // An ambiguous word names no one; the usage; and its own name finds it, to take the name away.
        for (line, note) in [("alias codex x", "puede ser varios agentes"), ("alias nadie x", "No encuentro ningún agente «nadie»")] {
            let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true), agent("a2", "docs", folder, true)]);
            let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('j')))];
            steps.extend(typed(line));
            let frame = drive(panel, board(), steps);
            assert!(says(&aether_note(&frame), note), "{line}\n{frame}");
        }
        assert_eq!(settings::saved_aliases().len(), 1, "a refused /alias changes nothing");
        // Alone, it opens the selector of the agents on the radar (command selectors); a row is finished by hand.
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true), agent("a2", "docs", folder, true)]);
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('j')))];
        steps.extend(typed("alias"));
        let frame = drive(panel, board(), steps);
        assert!(frame.contains("/alias ") && frame.contains("t-a1") && frame.contains("t-a2"), "{frame}");
        let (rig, panel) = Rig::new(|folder| vec![agent("a1", "build", folder, true), agent("a2", "docs", folder, true)]);
        let mut steps: Vec<Step> = vec![(Box::new(|| rig.listed() >= 2), press(KeyCode::Char('j')))];
        steps.extend(typed("alias escritor"));
        let frame = drive(panel, Board { aliases: settings::saved_aliases(), ..board() }, steps);
        assert!(settings::saved_aliases().is_empty() && says(&aether_note(&frame), "t-a2 ya no tiene nombre propio."), "{frame}");
        settings::set_root(None);
    }

    #[test]
    fn alias_targets_an_exact_ref_before_any_name_and_lists_the_terminals_that_share_a_name() {
        // T6b verifier A-1, A-2: a name never hides another terminal's ref, and a shared name is never a guess.
        let now = crate::collector::now_ms();
        let names = settings::Aliases::from([("a1".to_owned(), "t-a2".to_owned()), ("a2".to_owned(), "rev".to_owned()), ("a3".to_owned(), "REV".to_owned())]);
        let mut board = Board { aliases: names, ..Board::default() };
        board.sync_hosted(vec![agent("a1", "build", r"C:\p", true), agent("a2", "docs", r"C:\p", true), agent("a3", "api", r"C:\p", true)], now);
        assert_eq!(board.alias_target("t-a2"), Ok("a2".to_owned()), "the exact ref wins over a1's name «t-a2»");
        assert_eq!(board.alias_target("a3"), Ok("a3".to_owned()));
        let why = board.alias_target(" rev ").unwrap_err();
        assert!(why.contains("«rev» es el nombre de varias terminales: t-a2, t-a3"), "{why}");
        // A name one terminal has still names it; the program prefix rules come after.
        let mut board = Board { aliases: settings::Aliases::from([("a2".to_owned(), "escritor".to_owned())]), ..Board::default() };
        board.sync_hosted(vec![agent("a1", "build", r"C:\p", true), agent("a2", "docs", r"C:\p", true)], now);
        assert_eq!(board.alias_target("Escritor"), Ok("a2".to_owned()));
        assert_eq!(board.alias_target("bu"), Ok("a1".to_owned()), "the start of its title, as every typed command");
    }

    #[test]
    fn the_radar_filter_finds_a_terminal_by_its_name() {
        let now = crate::collector::now_ms();
        let mut board = Board { aliases: settings::Aliases::from([("a2".to_owned(), "escritor".to_owned())]), ..Board::default() };
        board.sync_hosted(vec![agent("a1", "build", r"C:\p", true), agent("a2", "docs", r"C:\p", true)], now);
        assert!(board.set_filter(Some("escrit"), now));
        let filter = board.content().unwrap().filter.clone().unwrap();
        assert_eq!((filter.shown, filter.total), (1, 2));
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("a2"));
        assert!(board.content().unwrap().radar.iter().any(|line| line.contains("«escritor»")), "the radar's text names it too");
        // The list draws the row from the tree's: the named terminal carries its name there, the other none.
        assert!(board.set_filter(None, now));
        let names: Vec<(String, Option<String>)> = board.content().unwrap().tree.iter()
            .filter_map(|line| match line { tree::TreeLine::Session { row, .. } => Some((row.id.clone(), row.alias.clone())), _ => None })
            .collect();
        assert!(names.contains(&("t-a2".to_owned(), Some("escritor".to_owned()))) && names.contains(&("t-a1".to_owned(), None)), "{names:?}");
    }

    #[test]
    fn an_attached_terminal_wears_its_name_in_the_status_bar_and_the_tab_strip() {
        let host = terminal_view::FakeHost::start(vec![hosted("exact-host-id")], &[("exact-host-id", b"snapshot-line\r\n")]);
        let mut board = Board { aliases: settings::Aliases::from([("exact-host-id".to_owned(), "revisor".to_owned())]), ..Board::default() };
        board.sync_hosted(vec![hosted("exact-host-id")], crate::collector::now_ms());
        let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
        let mut keys: VecDeque<Event> = vec![press(KeyCode::Char('o')), scripted_quit()].into();
        let mut quiet = 0;
        let source = |wait: Duration| -> io::Result<Option<Event>> {
            if wait.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            quiet += 1;
            let first = keys.front() == Some(&press(KeyCode::Char('o')));
            if (first || host.count("list") >= 2) && quiet > 4 {
                quiet = 0;
                return Ok(keys.pop_front());
            }
            Ok(None)
        };
        let (_events, rx) = std::sync::mpsc::channel();
        run_loop_hosted(&mut terminal, source, || None, |_| None, Some(Panel::new(std::sync::Arc::new(Quiet), rx)), || {}, || {}, board, host.config()).unwrap();
        let frame = screen(&terminal);
        assert!(frame.contains(" revisor · test-shell · fixture ") && frame.contains(" 1:revisor "), "{frame}");
    }

    /// chat-decision-selector S4–S5 in the loop: the tab strip of an open terminal numbers the terminals Ctrl+N reaches,
    /// so an ended terminal between two alive ones is no tab and leaves no gap in the numbers.
    #[test]
    fn the_tab_strip_numbers_only_the_terminals_one_can_switch_to() {
        let ended = crate::terminal::protocol::SessionInfo { alive: false, exit_code: Some(0), ..hosted("b") };
        let sessions = vec![hosted("a"), ended, hosted("c")];
        let host = terminal_view::FakeHost::start(sessions.clone(), &[("a", b"snapshot-line\r\n")]);
        let aliases = [("a", "uno"), ("b", "dos"), ("c", "tres")].map(|(id, name)| (id.to_owned(), name.to_owned()));
        let mut board = Board { aliases: settings::Aliases::from(aliases), ..Board::default() };
        board.sync_hosted(sessions, crate::collector::now_ms());
        assert_eq!(board.selected_terminal().map(|s| s.id.as_str()), Some("a"));
        let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
        let mut keys: VecDeque<Event> = vec![press(KeyCode::Char('o')), scripted_quit()].into();
        let mut quiet = 0;
        let source = |wait: Duration| -> io::Result<Option<Event>> {
            if wait.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            quiet += 1;
            let first = keys.front() == Some(&press(KeyCode::Char('o')));
            if (first || host.count("list") >= 2) && quiet > 4 {
                quiet = 0;
                return Ok(keys.pop_front());
            }
            Ok(None)
        };
        let (_events, rx) = std::sync::mpsc::channel();
        run_loop_hosted(&mut terminal, source, || None, |_| None, Some(Panel::new(std::sync::Arc::new(Quiet), rx)), || {}, || {}, board, host.config()).unwrap();
        let frame = screen(&terminal);
        assert!(frame.contains(" 1:uno ") && frame.contains(" 2:tres "), "{frame}");
        assert!(!frame.contains(":dos "), "an ended terminal that is not on screen is no tab: {frame}");
    }
}

// ---- terminal-manager S14: the chat search (Ctrl+F) in the loop ------------------------------------------------------

fn ctrl_key(c: char) -> Event {
    Event::Key(key(KeyCode::Char(c), KeyModifiers::CONTROL, KeyEventKind::Press))
}

/// The loop over a chat that says «hola» twice: `i`, the draft «borrador», Ctrl+F and «hola», then `after`. The last
/// frame and what the engine was sent.
fn find_run(after: Vec<Option<Event>>) -> (String, Vec<String>) {
    let engine = Arc::new(Asker { said: Default::default(), question: Default::default() });
    let (_tx, rx) = std::sync::mpsc::channel();
    let turn = |role: &str, text: &str| crate::persistence::AetherTurn { id: 0, ts: 0, role: role.into(), text: text.into() };
    let panel = Panel::new(engine.clone(), rx).seeded(&[turn("user", "hola uno"), turn("aether", "dos"), turn("user", "Hola tres")]);
    let mut script = vec![Some(press(KeyCode::Char('i'))), None];
    script.extend(chars("borrador").into_iter().map(Some));
    script.extend([None, Some(ctrl_key('f'))]);
    script.extend(chars("hola").into_iter().map(Some));
    script.push(None);
    script.extend(after);
    script.extend([None, Some(scripted_quit())]);
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let said = engine.said.lock().unwrap().clone();
    (screen(&terminal), said)
}

#[test]
fn ctrl_f_in_the_loop_counts_the_matches_moves_between_them_and_esc_gives_the_draft_back() {
    let (frame, said) = find_run(vec![]);
    let input = frame.lines().last().map(input_part).unwrap().to_owned();
    assert!(input.contains("BUSCAR") && input.contains("buscar en el chat ❯ hola  2 de 2"), "the newest of two: {frame}");
    assert!(said.is_empty(), "{said:?}");
    let (frame, _) = find_run(vec![Some(press(KeyCode::Enter))]);
    assert!(frame.lines().last().map(input_part).unwrap().contains("hola  1 de 2"), "Enter: the older one, and nothing sent: {frame}");
    let shift_enter = Event::Key(key(KeyCode::Enter, KeyModifiers::SHIFT, KeyEventKind::Press));
    let (frame, _) = find_run(vec![Some(press(KeyCode::Enter)), None, Some(shift_enter)]);
    assert!(frame.lines().last().map(input_part).unwrap().contains("hola  2 de 2"), "Shift+Enter: the newer one again: {frame}");
    let (frame, said) = find_run(vec![Some(press(KeyCode::Down)), None, Some(press(KeyCode::Esc))]);
    let input = frame.lines().last().map(input_part).unwrap();
    assert!(input.contains("❯ borrador") && !input.contains("buscar en el chat"), "Esc: the draft as it was: {frame}");
    assert!(said.is_empty(), "the search never sends: {said:?}");
    let (frame, _) = find_run(vec![Some(press(KeyCode::Esc)), None, Some(press(KeyCode::Enter))]);
    assert!(frame.contains("borrador") && !frame.lines().last().map(input_part).unwrap().contains("borrador"), "the kept draft is what Enter sends next: {frame}");
}

#[test]
fn esc_closing_the_chat_search_never_cancels_the_open_question() {
    let later = crate::collector::now_ms() + 60_000;
    let (frame, said) = asked_run(later, true, false, vec![Some(ctrl_key('f')), Some(press(KeyCode::Char('x'))), None, Some(press(KeyCode::Esc)), None]);
    assert!(said.is_empty(), "{said:?}");
    assert!(!frame.contains("confirmación cancelada") && frame.contains(" 1  Sí    2  No"), "the card still takes its keys: {frame}");
    let (_, said) = asked_run(later, true, false, vec![Some(ctrl_key('f')), Some(press(KeyCode::Esc)), None, Some(press(KeyCode::Char('y')))]);
    assert_eq!(said, ["sí"], "and `y` still answers it");
}

// ---- terminal-manager S14: `@` mentions in the loop ----------------------------------------------------------------

/// A board with one hosted terminal named «revisor» (selected), whose files are listed by a fake that records the
/// folder it was asked for.
fn mention_board(asked: Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>, warm: bool) -> Board {
    let mut board = Board::default();
    board.sync_hosted(vec![hosted("1a2b")], crate::collector::now_ms());
    board.aliases.insert("1a2b".into(), "revisor".into());
    board.mention_files = mention::Files::with_lister(Arc::new(move |folder: &std::path::Path| {
        asked.lock().unwrap().push(folder.to_path_buf());
        vec!["src/main.rs".to_owned()]
    }));
    // `warm`: the listing already came in, as it has once the user has typed for a moment.
    let started = std::time::Instant::now();
    while warm && !board.mention_files.get(std::path::Path::new(r"C:\fixture")).1 {
        assert!(started.elapsed() < Duration::from_secs(5), "the fake listing never came in");
        std::thread::sleep(Duration::from_millis(5));
    }
    board
}

/// The loop with a recording chat over `mention_board`: `i`, then `script`; the last frame, what the engine was sent and
/// the folders the files were listed for.
fn mention_run(script: Vec<Option<Event>>, warm: bool) -> (String, Vec<String>, Vec<std::path::PathBuf>) {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let engine = Arc::new(Asker { said: Default::default(), question: Default::default() });
    let (_tx, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(engine.clone(), rx);
    let script = [vec![None, Some(press(KeyCode::Char('i'))), None], script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_hosted(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}, mention_board(asked.clone(), warm), crate::terminal::client::ClientConfig::for_app()).unwrap();
    let said = engine.said.lock().unwrap().clone();
    // The listing runs on its own thread: wait for it to have been asked.
    let started = std::time::Instant::now();
    while asked.lock().unwrap().is_empty() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let folders = asked.lock().unwrap().clone();
    (screen(&terminal), said, folders)
}

#[test]
fn an_at_word_in_the_loop_offers_the_terminals_and_the_selected_folders_files_and_the_mention_goes_as_text() {
    let typed = |text: &str| chars(text).into_iter().map(Some).collect::<Vec<_>>();
    let (frame, said, folders) = mention_run(typed("mira @rev"), false);
    assert!(frame.contains("Menciones") && frame.contains("@t-1a2b") && frame.contains("terminal «revisor» · test-shell"), "{frame}");
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(folders, [std::path::PathBuf::from(r"C:\fixture")], "the files of the selected terminal's folder, listed once");
    // The files arrive on a later frame and match by their name.
    let (frame, _, _) = mention_run([typed("mira @"), vec![None], typed("ma")].concat(), true);
    assert!(frame.contains("@src/main.rs") && frame.contains("archivo"), "{frame}");
    // Tab completes, Enter sends the line as the user's own words, nothing else is added.
    let (_, said, _) = mention_run([typed("mira @rev"), vec![Some(press(KeyCode::Tab)), None], typed("y @t-1"), vec![Some(press(KeyCode::Enter)), None, Some(press(KeyCode::Enter))]].concat(), false);
    assert_eq!(said, ["mira @t-1a2b y @t-1a2b"]);
}

// ---- terminal-manager S14: `/prompt` and own commands in the loop ---------------------------------------------------

/// The loop over `script` (after `i`) with a recording chat whose data root is `root`; the last frame and what the
/// engine was sent.
fn rooted_run(root: &std::path::Path, script: Vec<Option<Event>>) -> (String, Vec<String>) {
    let engine = Arc::new(Asker { said: Default::default(), question: Default::default() });
    let (_tx, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(engine.clone(), rx).with_data_root(root);
    let script = [vec![None, Some(press(KeyCode::Char('i'))), None], script, vec![None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let said = engine.said.lock().unwrap().clone();
    (screen(&terminal), said)
}

fn typed_line(text: &str) -> Vec<Option<Event>> {
    let mut events: Vec<Option<Event>> = chars(text).into_iter().map(Some).collect();
    events.extend([Some(press(KeyCode::Enter)), None]);
    events
}

#[test]
fn prompt_guardar_saves_the_last_line_of_the_input_history_and_prompt_name_puts_it_back_in_the_input() {
    let root = KeyDir(std::env::temp_dir().join(format!("aether-tui-prompt-loop-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&root.0).unwrap();
    let (frame, said) = rooted_run(&root.0, [typed_line("hola mundo"), typed_line("/prompt guardar saludo")].concat());
    assert_eq!(said, ["hola mundo"], "only the message went to AETHER");
    assert_eq!(std::fs::read_to_string(root.0.join("prompts").join("saludo.md")).unwrap(), "hola mundo");
    // (The note itself is pinned by the panel tests: here the turn of «hola mundo» may end after it and clear it.)
    drop(frame);
    let (frame, said) = rooted_run(&root.0, typed_line("/prompt saludo"));
    assert!(said.is_empty(), "nothing is sent: {said:?}");
    assert!(frame.lines().last().map(input_part).unwrap().contains("❯ hola mundo"), "the prompt is in the input: {frame}");
}

#[test]
fn direct_api_prompt_policy_preserves_saved_shell_lines() {
    for after_api in [false, true] {
        let (root, db, panel) = key_chat(&Arc::new(FakeStore::default()));
        let runner = Arc::new(LoopShell { calls: Default::default(), hold: false });
        let panel = panel.with_shell(runner.clone(), shell::TIMEOUT);
        let mut script = vec![None, Some(press(KeyCode::Char('i'))), None];
        if after_api {
            script.extend(typed_line("/provider openai-api"));
            script.extend(typed_line("saved synthetic input"));
        }
        script.extend(typed_bang("echo fixture"));
        script.extend(typed_line("/prompt guardar local"));
        script.extend([None, Some(scripted_quit())]);
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        run_loop_chat(&mut terminal, slow_scripted(script), || None, |_| None,
            Some(panel), || {}, || {}).unwrap();
        assert_eq!(std::fs::read_to_string(root.0.join("prompts/local.md")).unwrap(), "!echo fixture");
        assert_eq!(runner.calls.lock().unwrap().len(), 1);
        assert_eq!(stored_turns(&db), (0, if after_api { 2 } else { 0 }));
    }
}

#[test]
fn direct_api_prompt_save_cannot_be_enabled_by_switching_to_agy() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Observed(Arc<AtomicUsize>);
    impl crate::assistant::Provider for Observed {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "silent".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, prompt: &str, stop: &std::sync::atomic::AtomicBool, limits: &crate::assistant::Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            crate::assistant::Provider::run(&Silent, prompt, stop, limits)
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let (root, db, panel) = key_chat_with(&Arc::new(FakeStore::default()), Arc::new(Observed(calls.clone())));
    // Each next phase waits for actual dispatch, after the turn's origin receipt is set.
    // Fixed sleeps can race a queued turn under the full parallel suite.
    let mut phases: Vec<std::collections::VecDeque<Option<Event>>> = vec![
        [vec![Some(press(KeyCode::Char('i'))), None], typed_line("/provider openai-api"), typed_line("saved API fixture message")].concat().into(),
        [typed_line("/provider agy"), typed_line("/prompt guardar privado"), typed_line("fresh legacy fixture message")].concat().into(),
        [typed_line("/prompt guardar publico"), vec![Some(scripted_quit())]].concat().into(),
    ];
    let mut phase = 0;
    let mut empty = false;
    let started = std::time::Instant::now();
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    run_loop_chat(&mut terminal, |wait: Duration| {
        assert!(started.elapsed() < Duration::from_secs(15), "synthetic turn did not dispatch: phase={phase}, calls={}", calls.load(Ordering::SeqCst));
        // Match scripted(): look-ahead and paste-grace reads must not consume the next keyboard burst.
        if empty && (wait.is_zero() || wait == PASTE_GRACE) { return Ok(None); }
        if phases[phase].is_empty() && phase < 2 {
            if calls.load(Ordering::SeqCst) < phase + 1 {
                empty = true;
                std::thread::yield_now();
                return Ok(None);
            }
            phase += 1;
        }
        let event = phases[phase].pop_front().unwrap_or(None);
        empty = event.is_none();
        Ok(event)
    }, || None, |_| None, Some(panel), || {}, || {}).unwrap();
    let prompts = root.0.join("prompts");
    assert!(!prompts.join("privado.md").exists());
    assert_eq!(std::fs::read_to_string(prompts.join("publico.md")).unwrap(), "fresh legacy fixture message");
    let memory = crate::persistence::Memory::open(&db).unwrap();
    assert_eq!(memory.audit_list(100).iter().map(|entry| entry.action_kind.as_str()).collect::<Vec<_>>(), ["engine_settings", "engine_settings"]);
    let turns = memory.conversation_turns("tui", 20);
    assert_eq!(turns.iter().filter(|turn| turn.text == "saved API fixture message").count(), 1);
    assert!(turns.iter().any(|turn| turn.text == "fresh legacy fixture message"));
}

#[test]
fn own_commands_show_in_the_slash_preview_after_the_built_ins_and_run_as_the_users_message() {
    let root = KeyDir(std::env::temp_dir().join(format!("aether-tui-own-loop-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(root.0.join("commands")).unwrap();
    std::fs::write(root.0.join("commands").join("deploy.md"), "Despliega $ARGUMENTS ahora").unwrap();
    let (frame, said) = rooted_run(&root.0, chars("/de").into_iter().map(Some).collect());
    assert!(said.is_empty());
    let row = frame.lines().find(|row| row.contains("/deploy")).unwrap_or_default();
    assert!(row.contains("comando propio"), "{frame}");
    assert!(frame.find("/deny").is_some_and(|deny| frame.find("/deploy").is_some_and(|own| deny < own)), "the built-in /deny comes first: {frame}");
    let (_, said) = rooted_run(&root.0, typed_line("/deploy prod"));
    assert_eq!(said, ["Despliega prod ahora"]);
}

// ---- terminal-manager S14: the `!` prefix in the loop -----------------------------------------------------------------

/// A shell for the loop's tests: it records each line and folder, and answers `ended` at once (or, `hold`, runs until
/// it is stopped).
struct LoopShell {
    calls: std::sync::Mutex<Vec<(String, std::path::PathBuf)>>,
    hold: bool,
}
impl shell::Runner for LoopShell {
    fn run(&self, line: &str, folder: &std::path::Path, _: Duration, stop: &std::sync::atomic::AtomicBool) -> shell::Ran {
        self.calls.lock().unwrap().push((line.to_owned(), folder.to_path_buf()));
        let start = std::time::Instant::now();
        while self.hold && !stop.load(std::sync::atomic::Ordering::SeqCst) && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let ended = if self.hold { shell::Ended::Killed } else { shell::Ended::Exited(0) };
        shell::Ran { ended, output: format!("salida de {line}"), cut: false }
    }
}

/// The turns stored in `db`: the legacy `aether_turns` and the TUI's conversation.
fn stored_turns(db: &std::path::Path) -> (usize, usize) {
    let memory = crate::persistence::Memory::open(db).unwrap();
    (memory.aether_turns(1000).len(), memory.conversation_turns("tui", 1000).len())
}

/// The loop over `script` (after `i`) with a real chat over a fresh database whose `!` lines `runner` runs; the last
/// frame, and the stored turns before and after.
fn bang_run(runner: Arc<LoopShell>, script: Vec<Option<Event>>) -> (String, (usize, usize), (usize, usize)) {
    let (_dir, db, panel) = key_chat(&Arc::new(FakeStore::default()));
    let panel = panel.with_shell(runner, shell::TIMEOUT);
    let before = stored_turns(&db);
    let script = [vec![None, Some(press(KeyCode::Char('i'))), None], script, vec![None, None, Some(scripted_quit())]].concat();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    run_loop_chat(&mut terminal, slow_scripted(script), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    (screen(&terminal), before, stored_turns(&db))
}

/// `!` typed as a key of its own, then `rest` (which the loop may read as a paste) and, after a quiet moment, the user's
/// own Enter: an Enter in the same burst as `rest` would be the paste's, which never runs the line.
fn typed_bang(rest: &str) -> Vec<Option<Event>> {
    let mut events = vec![Some(press(KeyCode::Char('!'))), None];
    events.extend(chars(rest).into_iter().map(Some));
    events.extend([None, Some(press(KeyCode::Enter)), None]);
    events
}

#[test]
fn the_enter_a_keystroke_paste_ends_with_never_runs_a_typed_bang_line_and_the_users_own_enter_does() {
    // Final verifier B1: `!` typed alone, then a Ctrl+V the terminal types as keys, ending in a line break.
    let runner = Arc::new(LoopShell { calls: Default::default(), hold: false });
    let mut burst = vec![Some(press(KeyCode::Char('!'))), None];
    burst.extend(chars("echo burst").into_iter().map(Some));
    burst.extend([Some(press(KeyCode::Enter)), None, None]);
    let (frame, before, after) = bang_run(runner.clone(), burst.clone());
    std::thread::sleep(Duration::from_millis(100));
    assert!(runner.calls.lock().unwrap().is_empty(), "the paste's Enter ran nothing: {frame}");
    assert!(frame.lines().last().map(input_part).unwrap().contains("!echo burst"), "the line waits in the input: {frame}");
    assert_eq!(after, before);
    // The user's own Enter, read on its own, runs it.
    burst.extend([Some(press(KeyCode::Enter)), None, None]);
    let (_frame, _, _) = bang_run(runner.clone(), burst);
    assert_eq!(ran_times(&runner, 1).len(), 1);
    assert_eq!(runner.calls.lock().unwrap()[0].0, "echo burst");
}

/// Polls nothing: waits until the runner was called `n` times (the line runs on its own thread), at most five seconds.
fn ran_times(runner: &LoopShell, n: usize) -> Vec<(String, std::path::PathBuf)> {
    let start = std::time::Instant::now();
    while runner.calls.lock().unwrap().len() < n && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    runner.calls.lock().unwrap().clone()
}

#[test]
fn a_typed_bang_line_runs_in_aethers_folder_shows_its_output_and_stores_no_turn() {
    let runner = Arc::new(LoopShell { calls: Default::default(), hold: false });
    // A quiet moment after Enter lets the line end and its output be drawn.
    let (frame, before, after) = bang_run(runner.clone(), [typed_bang("echo hola"), vec![None, None]].concat());
    assert_eq!(ran_times(&runner, 1), [("echo hola".to_owned(), std::env::current_dir().unwrap())], "nothing selected: Aether's folder");
    assert!(frame.contains("!echo hola · terminó con código 0") && frame.contains("salida de echo hola"), "{frame}");
    assert_eq!(after, before, "no turn was recorded, in either conversation");
    assert!(frame.lines().last().map(input_part).unwrap().contains("escribe a AETHER"), "the input is empty again: {frame}");
}

#[test]
fn a_pasted_or_empty_bang_line_runs_nothing_and_stays_in_the_input() {
    let runner = Arc::new(LoopShell { calls: Default::default(), hold: false });
    // The keys of a paste the terminal types arrive together: one paste, so its `!` is no typed one.
    let mut pasted: Vec<Option<Event>> = chars("!echo pegado").into_iter().map(Some).collect();
    pasted.extend([Some(press(KeyCode::Enter)), None]);
    let (frame, before, after) = bang_run(runner.clone(), pasted);
    assert!(frame.contains("Ese «!» no lo escribiste tú"), "{frame}");
    assert!(frame.lines().last().map(input_part).unwrap().contains("!echo pegado"), "still in the input: {frame}");
    let (frame, _, _) = bang_run(runner.clone(), [vec![Some(press(KeyCode::Char('!'))), None], vec![Some(press(KeyCode::Enter)), None]].concat());
    assert!(frame.contains("Escribe el comando después de «!»"), "{frame}");
    std::thread::sleep(Duration::from_millis(100));
    assert!(runner.calls.lock().unwrap().is_empty(), "nothing ran");
    assert_eq!(after, before);
}

#[test]
fn ctrl_c_in_the_loop_stops_a_running_bang_line_and_says_so() {
    let runner = Arc::new(LoopShell { calls: Default::default(), hold: true });
    let script = [typed_bang("sleep"), vec![None, Some(ctrl_c()), None, None]].concat();
    let (frame, _, _) = bang_run(runner.clone(), script);
    assert_eq!(ran_times(&runner, 1).len(), 1);
    assert!(frame.contains("!sleep · detenido con Ctrl+C") || frame.contains("deteniendo el comando"), "{frame}");
}

/// `scripted`, where each quiet moment lasts 30 ms of real time, so what runs on a thread of its own (a `!` line) can end
/// between two frames.
fn slow_scripted(script: Vec<Option<Event>>) -> impl FnMut(Duration) -> io::Result<Option<Event>> {
    let mut inner = scripted(script);
    move |wait: Duration| {
        let event = inner(wait)?;
        if event.is_none() && !wait.is_zero() {
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(event)
    }
}

#[test]
fn the_stored_turn_count_of_the_bang_test_does_move_for_a_plain_message() {
    // The control of `a_typed_bang_line_runs_in_aethers_folder_shows_its_output_and_stores_no_turn`: in the same harness a
    // plain message IS stored, so «no turn was recorded» there is measured, not assumed.
    let runner = Arc::new(LoopShell { calls: Default::default(), hold: false });
    let mut script: Vec<Option<Event>> = chars("hola").into_iter().map(Some).collect();
    script.extend([Some(press(KeyCode::Enter))]);
    script.extend(std::iter::repeat_n(None, 40));
    let (_, before, after) = bang_run(runner.clone(), script);
    assert!(after.0 + after.1 > before.0 + before.1, "a message is stored: {before:?} -> {after:?}");
    assert!(runner.calls.lock().unwrap().is_empty());
}

// ---- the session is the observer's on every platform (linux-port S16) ----

#[test]
fn the_session_is_the_observer_connection_on_every_platform() {
    // Unix used to build a `Detached` shell with no status; it now joins the observer like Windows does.
    assert!(std::any::type_name::<Session>().ends_with("observer::Session"), "{}", std::any::type_name::<Session>());
}

#[test]
fn a_paste_with_no_system_clipboard_says_so_and_any_other_failure_keeps_its_words() {
    let none = io::Error::new(io::ErrorKind::Unsupported, "sin portapapeles");
    assert_eq!(paste_failed(&none), NO_CLIPBOARD);
    assert!(NO_CLIPBOARD.contains("No hay portapapeles") && !NO_CLIPBOARD.contains("leer"));
    assert_eq!(paste_failed(&io::Error::other("tool")), PASTE_FAILED);
    assert_eq!(paste_failed(&io::Error::new(io::ErrorKind::TimedOut, "slow")), PASTE_FAILED);
}

/// bandeja-riel-orbita S7, S8: «/interfaz riel» draws one sheet with no boxes but the input's: no status bar, the brand
/// over the rail, and nothing of the observer over the chat (the classic bar says it); under 100 columns,
/// and with the classic interface, the screen is the one of today.
#[test]
fn the_rail_interface_draws_no_hud_row_and_no_box_but_the_inputs_and_says_nothing_of_the_observer() {
    let classic = screen(&drawn(140, 44, &State::default()));
    interface::set(interface::Interface::Rail);
    let rail = screen(&drawn(140, 44, &State::default()));
    let narrow = screen(&drawn(96, 40, &State::default()));
    interface::set(interface::Interface::Classic);
    let rows: Vec<&str> = rail.lines().collect();
    assert_eq!(rail.matches('╭').count(), 1, "one box, the input's: {rail}");
    assert!(rows[39].contains('╭') && rows[41].contains('╰'), "the input box sits over the hints: {rail}");
    assert!(rows[1].starts_with("  ▀▀▀ ▀▀▀ ▀▀▀"), "AETHER in pixels over the rail: {rail}");
    assert!(!rail.contains(crate::version::VERSION), "no status bar: {rail}");
    assert!(rows[0].contains("AGENTES · sin lectura"), "a missing observation is not a count of zero: {rail}");
    // The right column (S10): the planet in its orbit at the top, the quotas from row 16 on.
    let right = |row: &str| row.chars().skip(111).collect::<String>();
    assert!(rows[1..14].iter().filter(|row| right(row).contains('▀') || right(row).contains('▄')).count() >= 10, "{rail}");
    assert!(rows[16..].iter().any(|row| right(row).contains("Claude")), "{rail}");
    assert!(!rail.contains("Observador") && !rail.contains("sin señal"), "the observer's state is the classic bar's: {rail}");
    assert!(rows[42].contains(" i  escribir"), "the key hints under the box, each key in its cap: {:?}", rows[42]);
    for screen in [&classic, &narrow] {
        let hud = screen.lines().next().unwrap();
        assert!(hud.starts_with(" ✦ AETHER │  Observador"), "{screen}");
    }
    assert_eq!(classic, screen(&drawn(140, 44, &State::default())), "switching back draws today's screen again");
}

#[test]
fn orbit_marks_and_clicks_agree_when_children_and_finished_sessions_are_skipped() {
    let session = |id: &str, state, depth, done| {
        let mut line = orbit_session(state);
        if let tree::TreeLine::Session { row, .. } = &mut line {
            row.id = id.to_owned();
            row.depth = depth;
            row.done = done;
        }
        line
    };
    let mut content = Content {
        tree: vec![
            session("busy", "working", 0, false),
            session("child", "idle", 1, false),
            session("finished", "idle", 0, true),
            session("waiting", "waiting-answer", 0, false),
        ],
        selected: Some(1),
        phase: Some(7),
        ..Content::default()
    };
    content.travel.note(["busy", "waiting"]);
    let area = Rect::new(0, 0, 44, 50);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal.draw(|frame| render_right(frame, area, &Quota::empty(), &content, None)).unwrap();
    let hits = orbit_hit_map(area, &content.tree, content.selected, &content.travel);
    assert_eq!(hits.iter().map(|(_, id)| id.as_str()).collect::<Vec<_>>(), ["busy", "waiting"]);
    for ((rect, _), expected) in hits.iter().zip(["●", "◆"]) {
        assert_eq!(terminal.backend().buffer()[(rect.x, rect.y)].symbol(), expected);
    }
}

#[test]
fn rail_skips_classic_panel_measurement_until_the_screen_needs_it_again() {
    let mut state = State::default();
    let previous = layout::Fit { radar: 7, quota: 4 };
    let wide = Rect::new(0, 0, 140, 44);
    for small in [Rect::new(0, 0, 96, 40), Rect::new(0, 0, 140, 12)] {
        state.fit = previous;
        interface::set(interface::Interface::Rail);
        sync_fit(&mut state, wide, None, None);
        assert_eq!(state.fit, previous, "the rail does not consume classic panel heights");
        sync_fit(&mut state, small, None, None);
        assert_eq!(state.fit.radar, 1, "the narrow or short fallback needs a fresh measurement");
    }
    interface::set(interface::Interface::Classic);
    state.fit = previous;
    sync_fit(&mut state, wide, None, None);
    assert_eq!(state.fit.radar, 1);
}

/// The rail hides the observer and Engram even when the classic bar would show each with a chip.
#[test]
fn over_the_chat_the_rail_says_the_mode_in_force_and_nothing_of_the_observer_or_engram() {
    struct Plain;
    impl chat::Engine for Plain {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
    }
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut panel = Panel::new(std::sync::Arc::new(Plain), rx).with_memory_state("offline");
    let draw = |panel: &Panel| {
        interface::set(interface::Interface::Rail);
        let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
        terminal.draw(|f| render_board_chat(f, &State::default(), None, None, &Picker::default(), Some(panel))).unwrap();
        interface::set(interface::Interface::Classic);
        screen(&terminal).lines().nth(1).unwrap().chars().skip(27).take(83).collect::<String>()
    };
    assert_eq!(draw(&panel).trim(), "", "nothing to say when no engine is configured: each answer is signed, the row is not");
    panel.run_command_scoped("plan on", None);
    assert!(draw(&panel).trim().is_empty(), "obsolete commands never add a badge");
}

/// Plain typing has no badge in «Riel · Órbita»: the prompt starts the row. One is drawn when the keys do something else.
#[test]
fn the_rail_composer_has_no_badge_while_typing_and_says_any_other_mode() {
    let mut state = State::default();
    state.focus = Focus::Input;
    let shown = |state: &State| { interface::set(interface::Interface::Rail); let text = screen(&drawn(140, 44, state)); interface::set(interface::Interface::Classic); text };
    let typing = shown(&state);
    assert!(!typing.contains("INPUT") && typing.contains("│ ❯ Pregúntale a Aether…"), "{typing}");
    state.focus = Focus::Navigation;
    assert!(shown(&state).contains(" NORMAL "), "with the keys elsewhere the composer says so");
}

/// F8 and a click on the names over the quotas put the person's machines in their place and take them away again. Where
/// the screen has no such corner it says so, and no machine is asked behind it.
#[test]
fn f8_and_a_click_on_its_name_turn_the_corner_of_the_quotas() {
    use interface::Interface;
    struct Plain;
    impl chat::Engine for Plain {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
    }
    let play = |which: Interface, mut events: Vec<Event>| {
        interface::set(which);
        quota::fleet::show(false);
        events.push(ctrl_c());
        let mut queue: std::collections::VecDeque<_> = events.into();
        let (_tx, rx) = std::sync::mpsc::channel();
        let panel = Panel::new(std::sync::Arc::new(Plain), rx).with_memory_state("offline");
        let hud = || Some(hud_model("Observador conectado", &[], None, 0).with_machines(quota::fleet::showing().then(quota::fleet::tests::sample)));
        let mut terminal = Terminal::new(TestBackend::new(160, 50)).unwrap();
        run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front())), hud, |_| None, Some(panel), || {}, || {}).unwrap();
        interface::set(Interface::Classic);
        screen(&terminal)
    };
    let f8 = || press(KeyCode::F(8));
    for (which, name) in [(Interface::Classic, "Cuotas"), (Interface::Rail, "EQUIPOS"), (Interface::Orbit, "EQUIPOS")] {
        let quotas = play(which, vec![]);
        assert!(!quotas.contains("aether-lab"), "Aether opens with the quotas:\n{quotas}");
        let machines = play(which, vec![f8()]);
        assert!(machines.contains("aether-lab") && machines.contains("Este PC") && quota::fleet::showing(), "{which:?}:\n{machines}");
        assert!(!play(which, vec![f8(), f8()]).contains("aether-lab"), "{which:?}: the same key brings the quotas back");
        let clicked = play(which, vec![left_press(frame_cell(&quotas, name)).unwrap()]);
        assert!(clicked.contains("aether-lab"), "{which:?}: a click on «{name}»:\n{clicked}");
    }
    let _ = layout::columns::select(layout::columns::Preset::Focus);
    let hidden = play(Interface::Rail, vec![f8()]);
    let _ = layout::columns::select(layout::columns::Preset::Conversation);
    assert!(hidden.contains("Las cuotas y los equipos") && !quota::fleet::showing(), "{hidden}");
    quota::fleet::show(false);
}

/// Concentration (F7, `layout::columns::focused`) is the conversation and its composer on the whole screen: no rail, no quotas, no
/// line and no name over them, and one hint, the way out. A mode in force is still said over the chat.
#[test]
fn concentration_draws_the_conversation_and_its_composer_and_nothing_else() {
    struct Plain;
    impl chat::Engine for Plain {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
    }
    let (_tx, rx) = std::sync::mpsc::channel();
    let panel = Panel::new(std::sync::Arc::new(Plain), rx).with_memory_state("offline");
    interface::set(interface::Interface::Rail);
    let _ = layout::columns::select(layout::columns::Preset::Focus);
    let draw = |focus: Focus| {
        let mut state = State::default();
        state.focus = focus;
        let mut terminal = Terminal::new(TestBackend::new(156, 41)).unwrap();
        terminal.draw(|f| render_board_chat(f, &state, None, None, &Picker::default(), Some(&panel))).unwrap();
        screen(&terminal)
    };
    let (typing, navigating) = (draw(Focus::Input), draw(Focus::Navigation));
    let _ = layout::columns::select(layout::columns::Preset::Conversation);
    interface::set(interface::Interface::Classic);
    for hidden in ["AGENTES", "CUOTAS", "✦ Aether", "Enter  envía"] {
        assert!(!typing.contains(hidden), "{hidden} is hidden: {typing}");
    }
    // The welcome's little constellation is sky, not a line of the screen.
    let bare = typing.replace("✧──╱✦", "");
    assert!(!bare.lines().take(30).any(|row| row.contains('│') || row.contains('─')), "no line but the composer's: {typing}");
    assert!(typing.contains(" F7  columnas"), "{typing}");
    let top = typing.lines().find(|row| row.contains('╭')).unwrap();
    let (left, right) = (top.chars().take_while(|c| *c != '╭').count(), top.chars().skip_while(|c| *c != '╮').skip(1).count());
    assert_eq!((left, right), (1, 1), "the composer takes the screen: {left} and {right} columns beside it");
    assert!(!typing.lines().next().unwrap().contains("PLAN"));
    assert!(navigating.contains(" i  escribir"), "with the keys out of the composer, their hints are there: {navigating}");
}

/// 2026-12-14: «el aspecto del chat ahora mismo esta fijo, aether no utiliza todo el espacio que se le da para el chat».
/// On the screen, what is said and the composer's box reach both edges of the chat, and one panel follows the terminal
/// as it is resized: every size wraps its words again in the room it has.
#[test]
fn the_chat_fills_its_width_and_follows_the_terminal_when_it_is_resized() {
    let panel = Panel::unavailable(&vec!["palabra"; 600].join(" "));
    let mut state = State::default();
    state.focus = Focus::Input;
    let mut terminal = Terminal::new(TestBackend::new(255, 62)).unwrap();
    let mut widths = Vec::new();
    for (w, h) in [(255, 62), (156, 41), (110, 40), (210, 57), (320, 70)] {
        terminal.backend_mut().resize(w, h);
        interface::set(interface::Interface::Rail);
        terminal.draw(|f| render_board_chat(f, &state, None, None, &Picker::default(), Some(&panel))).unwrap();
        let Screen::Panels(p) = layout_for(Rect::new(0, 0, w, h), true) else { panic!("panels") };
        interface::set(interface::Interface::Classic);
        let (left, right) = (p.aether.x + 1, p.aether.right() - 2);
        let buf = terminal.backend().buffer();
        let said = |x: u16| (p.aether.y + 1..p.aether.bottom() - 1).any(|y| buf[(x, y)].symbol().chars().all(char::is_alphabetic));
        let (first, last) = ((left..=right).find(|x| said(*x)).unwrap(), (left..=right).rev().find(|x| said(*x)).unwrap());
        assert!(first - left <= 4, "{w}x{h}: the words start {} columns into the chat", first - left);
        assert!(right - last <= "palabra ".len() as u16, "{w}x{h}: {} columns at the right of the widest row are not used", right - last);
        let top = p.input.y - 1;
        assert_eq!((buf[(left, top)].symbol(), buf[(right, top)].symbol()), ("╭", "╮"), "{w}x{h}: the composer's box is as wide as the chat");
        widths.push(last - first);
    }
    assert!(widths[2] < widths[1] && widths[1] < widths[3] && widths[3] < widths[0] && widths[0] < widths[4], "a wider terminal is wider rows: {widths:?}");
}

/// «Riel · Órbita» marks its three zones with a constellation, not with boxes: under the row over the chat a rule joins
/// two stars, and from each star a trail goes down between the chat and its neighbour and fades out by the key hints.
/// The trail beside the zone the keys are in wears its colour (cyan while navigating the rail, lavender on both sides of
/// the chat while typing), and every colour is one the themes know, so `/theme` recolours the lines too. Without the
/// right column there is one star and one trail, and the rule fades out where the chat ends.
#[test]
fn the_rail_frames_the_chat_with_a_constellation_whose_colours_follow_the_focus_and_the_theme() {
    interface::set(interface::Interface::Rail);
    let navigating = drawn(140, 44, &State::default());
    let mut input = State::default();
    input.focus = Focus::Input;
    let typing = drawn(140, 44, &input);
    let narrow = drawn(110, 40, &State::default());
    interface::set(interface::Interface::Classic);
    let cell = |terminal: &Terminal<TestBackend>, x: u16, y: u16| {
        let cell = &terminal.backend().buffer()[(x, y)];
        (cell.symbol().to_owned(), cell.fg)
    };
    let night = |colour: ratatui::style::Color, t: f32| theme::mix(colour, universe::NIGHT, t);
    // The shape: the stars on the row between the header and the chat, the rule between them, a trail under each.
    for terminal in [&navigating, &typing] {
        assert_eq!((cell(terminal, 26, 2).0.as_str(), cell(terminal, 110, 2).0.as_str()), ("✦", "✦"), "{}", screen(terminal));
        assert!((27..110).all(|x| cell(terminal, x, 2).0 == "─"), "the rule joins them: {}", screen(terminal));
        for x in [26, 110] {
            assert!((3..=39).all(|y| cell(terminal, x, y).0 == "│"), "a trail under the star at {x}: {}", screen(terminal));
            assert_eq!([40, 41, 42].map(|y| cell(terminal, x, y).0), ["╎", "┊", "·"], "it thins out by the hints");
        }
        assert_eq!(screen(terminal).lines().nth(2).unwrap().matches('✦').count(), 2);
        let lines = [26, 110].into_iter().flat_map(|x| (2..=42).map(move |y| (x, y))).chain((27..110).map(|x| (x, 2)));
        for (x, y) in lines {
            assert!(theme::themed(cell(terminal, x, y).1), "({x}, {y}) is drawn in {:?}, which no theme knows", cell(terminal, x, y).1);
        }
    }
    // Navigating: the rail's side is cyan, the rest is at rest.
    assert_eq!((cell(&navigating, 26, 2).1, cell(&navigating, 26, 3).1), (theme::CYAN, night(theme::CYAN, 0.55)));
    assert_eq!((cell(&navigating, 110, 2).1, cell(&navigating, 110, 3).1, cell(&navigating, 60, 2).1), (theme::CALM, theme::FAINT, theme::FAINT));
    // Typing: both sides of the chat and its rule are a quiet lavender.
    for x in [26, 110] {
        assert_eq!((cell(&typing, x, 2).1, cell(&typing, x, 3).1), (night(theme::FOCUS, 0.25), night(theme::FOCUS, 0.7)));
    }
    assert_eq!(cell(&typing, 60, 2).1, night(theme::FOCUS, 0.7));
    // Every trail fades into the night as it goes down.
    assert_eq!([40, 41, 42].map(|y| cell(&navigating, 110, y).1), [0.35, 0.6, 0.8].map(|t| night(theme::FAINT, t)));
    // No right column: the quotas are a line at the top, so the header, the rule and the chat are a row lower; one
    // star, one trail, and the rule fades out at the chat's last columns.
    assert_eq!((cell(&narrow, 26, 3).0.as_str(), screen(&narrow).lines().nth(3).unwrap().matches('✦').count()), ("✦", 1), "{}", screen(&narrow));
    assert!((27..109).all(|x| cell(&narrow, x, 3).0 == "─") && cell(&narrow, 109, 3).0 == " ", "{}", screen(&narrow));
    assert!((4..=35).all(|y| cell(&narrow, 26, y).0 == "│") && (4..=38).all(|y| cell(&narrow, 109, y).0 == " "), "{}", screen(&narrow));
    assert_eq!((cell(&narrow, 27, 3).1, cell(&narrow, 108, 3).1), (theme::FAINT, night(theme::FAINT, 0.8)), "the rule fades out");
}

/// The crystal look of the rail: «AETHER» is lit glass. Its letters are the ones it had; the top pixel row is a lit
/// edge (the bright star's white, half way to the ring's pink at the last column), the body goes from lavender to the
/// ring's pink along a slanted light, and under the word is its reflection, each half row further into the night. Every
/// colour is one the themes know, so `/theme` recolours the word.
#[test]
fn the_wordmark_is_lit_glass_over_its_reflection_in_colours_the_themes_know() {
    let (plain, mirrored) = (wordmark(false), wordmark(true));
    let text = |line: &Line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>();
    // The shapes: the same three rows of letters, and the reflection repeats the letters' last row.
    assert_eq!(plain.iter().map(text).collect::<Vec<_>>(), ["▀▀▀ ▀▀▀ ▀▀▀ ▀ ▀ ▀▀▀ ▀▀▄", "▀▀▀ ▀▀   ▀  ▀▀▀ ▀▀  ▀▀▄", "▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀"]);
    assert_eq!((mirrored.len(), &mirrored[..3]), (4, &plain[..]), "the reflection is a fourth row under the same word");
    assert_eq!(text(&mirrored[3]), text(&plain[2]));
    assert!(mirrored.iter().all(|line| line.width() == usize::from(WORDMARK_COLS)));
    let style = |line: usize, col: usize| mirrored[line].spans[col].style;
    let night = |colour: ratatui::style::Color, t: f32| theme::mix(colour, universe::NIGHT, t);
    // The lit edge over the body, at the first letter and at the last.
    assert_eq!((style(0, 0).fg, style(0, 0).bg), (Some(universe::BRIGHT_STAR), Some(theme::LAVENDER)));
    assert_eq!(style(0, 20).fg, Some(theme::mix(universe::BRIGHT_STAR, universe::RING, 0.5 * 20.0 / 22.0)));
    // The body: lavender where the light comes in, the ring's pink at the last pixel, and a row lower is a step on.
    assert_eq!(style(2, 22).fg, Some(universe::RING));
    assert_eq!((style(1, 0).fg, style(1, 0).bg), (Some(theme::mix(theme::LAVENDER, universe::RING, 2.0 / 28.0)), Some(theme::mix(theme::LAVENDER, universe::RING, 4.0 / 28.0))));
    // The reflection: the night sky's violet, the further half row deeper in the night, and nothing of it brighter
    // than the dimmest pixel of the word.
    assert_eq!((style(3, 0).fg, style(3, 0).bg), (Some(night(theme::CALM, 0.45)), Some(night(theme::CALM, 0.75))));
    let light = |colour: ratatui::style::Color| match colour {
        ratatui::style::Color::Rgb(r, g, b) => u32::from(r) + u32::from(g) + u32::from(b),
        _ => 0,
    };
    let colours = |lines: &[Line]| lines.iter().flat_map(|line| &line.spans).flat_map(|span| [span.style.fg, span.style.bg]).flatten().collect::<Vec<_>>();
    let (word, reflection) = (colours(&mirrored[..3]), colours(&mirrored[3..]));
    assert!(reflection.iter().map(|c| light(*c)).max() < word.iter().map(|c| light(*c)).min(), "{reflection:?}");
    for colour in word.into_iter().chain(reflection) {
        assert!(theme::themed(colour), "{colour:?} is a colour no theme knows");
    }
}

/// The reflection is drawn on the row of air between the word and the rail's list; the filter is written on that row,
/// so while there is one the reflection is not drawn. The word itself is on the same rows either way.
#[test]
fn the_wordmarks_reflection_gives_its_row_to_the_filter() {
    let row = |frame: &str, y: usize| frame.lines().nth(y).unwrap().chars().take(25).collect::<String>();
    let open = rail_run(vec![]);
    assert_eq!(row(&open, 3), "  ▀ ▀ ▀▀▀  ▀  ▀ ▀ ▀▀▀ ▀ ▀", "{open}");
    assert_eq!(row(&open, 4), row(&open, 3), "the reflection, under the word: {open}");
    let filtered = rail_run([vec![press(KeyCode::Char('f'))], chars("codex"), vec![press(KeyCode::Enter)]].concat());
    assert_eq!(row(&filtered, 3), row(&open, 3), "{filtered}");
    assert!(row(&filtered, 4).contains("filtro «codex»") && !row(&filtered, 4).contains('▀'), "{filtered}");
}

/// What a session last said, under the rail (bandeja-riel-orbita S9), breaks between words; a word longer than a row
/// is cut.
#[test]
fn the_peek_wraps_between_words_and_cuts_only_a_word_longer_than_its_row() {
    assert_eq!(peek_wrap("«Lancé dos subagentes: uno busca el cálculo»", 22), ["«Lancé dos subagentes:", "uno busca el cálculo»"]);
    assert_eq!(peek_wrap("a abcdefghij", 4), ["a", "abcd", "efgh", "ij"]);
}

/// bandeja-riel-orbita S11: «Terminal: pantalla completa con una fila de pestañas». With «Riel · Órbita», Enter on a
/// hosted terminal (`attached_run` presses it there) opens it over the whole screen: no HUD row and no input under it,
/// one row of tabs (with the way back at its right), the child's screen under it with no border, and the host terminal
/// sized to all of it.
#[test]
fn with_the_rail_enter_opens_the_hosted_terminal_full_screen_under_one_row_of_tabs() {
    interface::set(interface::Interface::Rail);
    let (frame, host) = attached_run(vec![]);
    interface::set(interface::Interface::Classic);
    let rows: Vec<&str> = frame.lines().collect();
    assert!(rows[0].contains("1:") && rows[0].trim_end().ends_with("✦ AETHER"), "{frame}");
    assert!(rows[1].starts_with("snapshot-line"), "no HUD row and no border: {frame}");
    assert!(!frame.contains('╭') && !frame.contains("INPUT") && !frame.contains(crate::version::VERSION), "{frame}");
    assert!(host.ops().iter().any(|op| op == "resize"), "{:?}", host.ops());
}

#[test]
fn the_rail_keeps_moons_and_click_targets_still_across_chat_frames_and_agent_states() {
    let right = |state, phase| {
        let mut content = Content { tree: vec![orbit_session(state)], phase: Some(phase), ..Content::default() };
        content.travel.note(["session-1"]);
        let area = Rect::new(0, 0, 28, 14);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal.draw(|f| render_right(f, area, &Quota::empty(), &content, None)).unwrap();
        let hits = orbit_hit_map(area, &content.tree, content.selected, &content.travel);
        (terminal.backend().buffer().clone(), hits)
    };
    let (working, target) = right("working", 0);
    assert_eq!(target.len(), 1);
    for state in ["working", "running-tool", "idle", "waiting-answer", "error"] {
        let (before, hits) = right(state, 0);
        assert_eq!(hits, target, "{state} must not relocate the agent");
        assert_eq!(right(state, 400).0, before, "chat frames must not animate {state}");
        if matches!(state, "idle" | "waiting-answer" | "error") {
            assert_ne!(before, working, "{state} must stay visually distinct from work");
        }
    }
}

/// bandeja-riel-orbita S13: «Las pruebas en vivo aparecen como fila del riel; el arco cian muestra los pasos hechos».
/// While a run goes on, a row under the agents says `▷ pruebas` and the step it is on of all of them (its dot beating
/// with the animations' frame), and the orbit of the right column is cyan along the steps done; with no run, neither.
#[test]
fn a_live_run_is_a_row_of_the_rail_with_the_step_it_is_on_and_a_cyan_arc_of_the_orbit() {
    let progress = crate::live_test::Progress { done: 3, total: 7 };
    let text = |line: &Line| line.spans.iter().map(|s| s.content.as_ref()).collect::<String>();
    assert_eq!(text(&live_row(progress, 24, None)), format!("  ● ▷ pruebas{}4/7", " ".repeat(7)));
    let dot = |phase| live_row(progress, 24, phase).spans[1].style.fg;
    assert_eq!((dot(None), dot(Some(0)), dot(Some(8))), (Some(theme::CYAN), Some(theme::CYAN), Some(theme::mix(theme::CYAN, universe::NIGHT, 0.5))));
    let draw = |running: bool| {
        let (_tx, rx) = std::sync::mpsc::channel();
        let mut panel = Panel::new(std::sync::Arc::new(Quiet), rx);
        panel.live_test.track(|| running.then_some(progress));
        interface::set(interface::Interface::Rail);
        let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
        terminal.draw(|f| render_board_chat(f, &State::default(), None, Board::default().content(), &Picker::default(), Some(&panel))).unwrap();
        interface::set(interface::Interface::Classic);
        terminal
    };
    let arc = |terminal: &Terminal<TestBackend>| {
        let buf = terminal.backend().buffer();
        (0..13).flat_map(|y| (111..140).map(move |x| (x, y))).filter(|&(x, y)| [buf[(x, y)].fg, buf[(x, y)].bg].contains(&universe::orbit::ARC)).count()
    };
    let running = draw(true);
    let frame = screen(&running);
    let row = frame.lines().find(|line| line.contains("▷ pruebas")).unwrap_or_else(|| panic!("{frame}"));
    assert!(row[..row.find("▷").unwrap()].chars().count() < 24 && row.contains("4/7"), "{row}");
    assert!(arc(&running) > 0, "the steps done light the orbit");
    let idle = draw(false);
    assert!(!screen(&idle).contains("pruebas") && arc(&idle) == 0);
}

/// bandeja-riel-orbita S13: «al abrirla ocupa toda la pantalla, con los pasos a la izquierda y la pantalla que se prueba
/// como protagonista. Los subcomandos de `/live` siguen igual». With «Riel · Órbita», `/live` open draws the run over
/// the whole screen but the input: a row of tabs with the way back, the steps at the left with their marks and a bar of
/// those done, the screen under test at the right; nothing of the rail or the chat, and a click reaches only the input.
#[test]
fn with_the_rail_an_open_live_run_takes_the_whole_screen_with_its_steps_at_the_left_and_its_screen_at_the_right() {
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut panel = Panel::new(std::sync::Arc::new(Quiet), rx);
    panel.live_test.show(crate::live_test::Snapshot {
        summary: "Isolated Aether TUI\nCurrent: 3/4\n1. [Passed] abrir Aether — launch\n2. [Failed: no vino] preguntar — type\n3. [Running] ir al riel — key\n4. [Pending] volver — key".into(),
        screen: "AETHER · pantalla de prueba\n> hola".into(),
        url: None,
    });
    interface::set(interface::Interface::Rail);
    let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
    let state = State::default();
    terminal.draw(|f| render_board_chat(f, &state, None, Board::default().content(), &Picker::default(), Some(&panel))).unwrap();
    let screen_for_clicks = live_screen(screen_for(Rect::new(0, 0, 140, 44), &state), Some(&panel));
    interface::set(interface::Interface::Classic);
    let frame = screen(&terminal);
    let rows: Vec<&str> = frame.lines().collect();
    assert!(rows[0].contains("▷ pruebas") && rows[0].trim_end().ends_with("/live close vuelve   ✦ AETHER"), "{frame}");
    assert!(rows[2].contains("▷ Pruebas en vivo") && rows[3].contains("Isolated Aether TUI") && rows[5].contains("Paso 3 de 4 · corriendo"), "{frame}");
    assert!(rows[6].trim_start().starts_with(&"━".repeat(18)), "two of four steps done: half the bar: {}", rows[6]);
    for (row, text) in [(8, "✓ abrir Aether"), (9, "✕ preguntar"), (10, "● ir al riel"), (11, "○ volver")] {
        assert!(rows[row].trim_start().starts_with(text), "{row}: {}", rows[row]);
    }
    assert!(frame.contains("pantalla en vivo") && frame.contains("AETHER · pantalla de prueba"), "{frame}");
    assert!(!frame.contains("▀▀▀") && !frame.contains("Claude"), "nothing of the rail or the right column: {frame}");
    assert!(frame.contains('╭') && frame.contains("NORMAL"), "the input stays: {frame}");
    let Screen::Panels(p) = screen_for_clicks else { panic!() };
    assert!(p.radar.is_empty() && p.aether.is_empty() && p.quota.is_empty() && !p.input.is_empty(), "{p:?}");
}

/// bandeja-riel-orbita S15, L18 («3, solo en riel»): Aether started thirty minutes after the last look is a return:
/// with «Riel · Órbita» AETHER's chat says what happened meanwhile, titled «Mientras no estabas»; the classic interface
/// says nothing.
#[test]
fn with_the_rail_a_return_after_ten_minutes_tells_what_happened_and_the_classic_interface_does_not() {
    for (chosen, told) in [(interface::Interface::Rail, true), (interface::Interface::Classic, false)] {
        let now = crate::collector::now_ms();
        away::set_saved(Some(now - 30 * 60_000));
        let row = crate::away::Row {
            id: "error:s1".into(), kind: crate::away::RowKind::Red, ts: now - 5 * 60_000, agent: "claude".into(), folder: "web".into(),
            subject: String::new(), count: None, files: None, turns: None, resolved: false, from_storage: false,
        };
        away::answer_next(crate::away::AwayReport { rows: vec![row], more: 0, partial: false });
        interface::set(chosen);
        let (_tx, rx) = std::sync::mpsc::channel();
        let panel = Panel::new(std::sync::Arc::new(Quiet), rx);
        let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
        let mut queue: std::collections::VecDeque<Option<Event>> = [None, None, Some(ctrl_c())].into();
        run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front().flatten())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
        interface::set(interface::Interface::Classic);
        let frame = screen(&terminal);
        assert_eq!(frame.contains("Mientras no estabas") && frame.contains("web se detuvo con un error"), told, "{chosen:?}: {frame}");
    }
}

/// The cells of the floating detail of a 140×44 «Riel · Órbita» frame, as rows of text.
fn sheet_of(frame: &str) -> Vec<String> {
    let sheet = layout::sheet(Rect::new(0, 0, 140, 44));
    frame.lines().skip(usize::from(sheet.y)).take(usize::from(sheet.height)).map(|row| row.chars().skip(usize::from(sheet.x)).take(usize::from(sheet.width)).collect()).collect()
}

/// The last frame of the loop over `keys` with «Riel · Órbita» at 140×44, the sample fleet mirrored.
fn rail_run(keys: Vec<Event>) -> String {
    interface::set(interface::Interface::Rail);
    let (_, frame) = run_with_fleet_at(140, 44, keys);
    interface::set(interface::Interface::Classic);
    frame
}

/// With «Riel · Órbita», `o` and `O` (with or without Shift) open the detail of the selected agent as the floating
/// sheet, on its overview: the header and the four windows. It follows the selection, a number opens one of its windows,
/// Esc goes back to the overview and then closes it; `o` attaches no terminal.
#[test]
fn with_the_rail_o_in_either_case_opens_the_detail_overview_which_follows_the_selection_and_esc_closes() {
    let closed = rail_run(vec![]);
    assert!(!closed.contains("╭ Detalle"), "not on screen until asked: {closed}");
    let shifted = |c: char| Event::Key(key(KeyCode::Char(c), KeyModifiers::SHIFT, KeyEventKind::Press));
    let open = rail_run(vec![press(KeyCode::Char('o'))]);
    for same in [press(KeyCode::Char('O')), shifted('O'), shifted('o')] {
        assert_eq!(rail_run(vec![same.clone()]), open, "{same:?}");
    }
    let sheet = sheet_of(&open);
    assert!(sheet[0].starts_with("╭ Detalle ─") && !sheet[0].contains("Esc"), "the overview, in its box: {open}");
    assert!(sheet.iter().any(|row| row.contains(" 1  Subagentes ─")) && sheet.iter().any(|row| row.contains(" 4  Mensaje")), "{open}");
    assert!(sheet.iter().any(|row| row.contains("claude-opus-5-5")), "the selected agent's header: {open}");
    assert!(!open.contains("snapshot") && !open.contains("Selecciona una terminal"), "no terminal was asked for: {open}");
    // A number opens a window of it; Esc returns to the overview, and Esc again closes the detail.
    let window = rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Char('4'))]);
    assert!(sheet_of(&window)[0].starts_with("╭ Detalle › Mensaje ─"), "{window}");
    assert_eq!(rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Char('4')), press(KeyCode::Esc)]), open, "Esc on a window: the overview");
    assert_eq!(rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Esc)]), closed, "Esc on the overview closes it");
    assert_eq!(rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Char('4')), press(KeyCode::Char('o'))]), open, "`o` on a window: the overview");
    // The selection still moves under it: on the project there is no agent to show, and back on the agent it is its
    // detail again; Esc on the project lets go of it.
    let away = rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Up)]);
    assert!(!away.contains("╭ Detalle"), "a project has no detail: {away}");
    assert_eq!(rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Up), press(KeyCode::Down)]), open, "the detail follows the selection");
    assert_eq!(rail_run(vec![press(KeyCode::Char('o')), press(KeyCode::Up), press(KeyCode::Esc), press(KeyCode::Down)]), closed, "Esc on the project closed it");
}

/// With «Riel · Órbita», Enter on a project still folds it (and unfolds it): only on an agent is it the terminal's
/// key, and there, with no hosted terminal selected, the chat says which key opens one.
#[test]
fn with_the_rail_enter_on_a_project_still_folds_it_and_on_an_agent_asks_for_its_terminal() {
    let rail = |keys: Vec<Event>| rail_run(keys).lines().map(|row| row.chars().take(27).collect::<String>()).collect::<Vec<_>>().join("\n");
    let open = rail(vec![press(KeyCode::Up)]);
    let folded = rail(vec![press(KeyCode::Up), press(KeyCode::Enter)]);
    assert_ne!(folded, open, "Enter folded the project: {folded}");
    assert_eq!(rail(vec![press(KeyCode::Up), press(KeyCode::Enter), press(KeyCode::Enter)]), open, "and Enter again unfolds it");
    assert_eq!(no_terminal(), "Selecciona una terminal alojada en Radar para abrirla (o).");
    interface::set(interface::Interface::Rail);
    let note = no_terminal();
    interface::set(interface::Interface::Classic);
    assert_eq!(note, "Selecciona una terminal alojada en Radar para abrirla (Enter).");
}

/// With «Riel · Órbita», Enter with no hosted terminal selected says so in the chat, naming Enter, and opens nothing.
#[test]
fn with_the_rail_enter_without_a_hosted_terminal_says_so() {
    interface::set(interface::Interface::Rail);
    let script = vec![Some(press(KeyCode::Enter)), None, Some(scripted_quit())];
    let mut terminal = Terminal::new(TestBackend::new(140, 44)).unwrap();
    let result = run_loop_chat(&mut terminal, scripted(script), || None, |_| None, Some(Panel::no_session()), || {}, || {});
    interface::set(interface::Interface::Classic);
    result.unwrap();
    let frame = screen(&terminal);
    assert!(frame.contains("Selecciona una terminal alojada") && frame.contains("(Enter)"), "{frame}");
}

/// With «Riel · órbita», the composer controls drawn on its bottom edge are hit-tested where they are drawn: a click on
/// `+ Adjuntar` puts the attachment mention in the input and a click on the model opens the provider picker.
#[test]
fn in_the_rail_the_composer_attach_and_model_controls_respond_to_clicks() {
    let click = |x, y| pointer_at(MouseEventKind::Down(MouseButton::Left), x, y);
    let root = PasteRoot::new();
    std::fs::create_dir_all(&root.0).unwrap();
    let picture = root.0.join("a.png");
    std::fs::write(&picture, b"\x89PNG\r\n\x1a\nrest").unwrap();
    interface::set(interface::Interface::Rail);
    for (w, h) in [(140, 44), (120, 30), (100, 24), (160, 50), (220, 60)] {
        let (_tx, rx) = std::sync::mpsc::channel();
        let panel = Panel::new(std::sync::Arc::new(Quiet), rx);
        let mut state = State::default();
        state.focus = Focus::Input;
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render_board_chat(f, &state, None, None, &Picker::default(), Some(&panel))).unwrap();
        let text = screen(&terminal);
        let spot = |needle: &str| {
            let (y, row) = text.lines().enumerate().find(|(_, line)| line.contains(needle)).unwrap_or_else(|| panic!("{w}x{h} {needle}\n{text}"));
            (row[..row.find(needle).unwrap()].chars().count() as u16, y as u16)
        };
        let run_script = |event: Event| -> String {
            let mut queue: std::collections::VecDeque<Option<Event>> = [Some(event), None, None].into();
            let (_tx, rx) = std::sync::mpsc::channel();
            let panel = Panel::new(std::sync::Arc::new(Quiet), rx);
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front().unwrap_or_else(|| Some(ctrl_c())))), || None, |_| None, Some(panel), || {}, || {}).unwrap();
            screen(&terminal)
        };
        let (ax, ay) = spot("+  Adjuntar");
        attachments::dialog::choose(Ok(vec![picture.to_string_lossy().into_owned()]));
        let attached = run_script(click(ax, ay));
        assert!(attached.contains("[Image #1]"), "{w}x{h}: clicking + Adjuntar attaches the file chosen\n{attached}");
        let (mx, my) = spot("Modelo ▾");
        let models = run_script(click(mx, my));
        assert!(models.contains("Proveedor"), "{w}x{h}: clicking the model opens the provider picker\n{models}");
    }
    interface::set(interface::Interface::Classic);
}

/// 2026-12-15, through the loop: typing, the wheel over the input scrolls the chat; after Esc the arrows do, the key bar
/// says so, and `j` gives them back to the radar. Up recalls what was sent before this start.
#[test]
fn the_chat_scrolls_from_the_input_with_the_wheel_and_after_esc_with_the_arrows() {
    let run = |events: Vec<Event>| {
        let mut queue: std::collections::VecDeque<Event> = events.into();
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        run_loop_chat(&mut terminal, one_at_a_time(|| Ok(Some(queue.pop_front().unwrap_or_else(ctrl_c)))), || None, |_| None, Some(long_chat()), || {}, || {}).unwrap();
        screen(&terminal)
    };
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let scrolled = |frame: &str| frame.contains("↑ historial");
    let (write, leave) = (key(KeyCode::Char('i')), key(KeyCode::Esc));
    let wheel = pointer_at(MouseEventKind::ScrollUp, 20, 39);
    assert!(scrolled(&run(vec![write.clone(), wheel.clone(), ctrl_c()])), "over the input row while typing");
    assert!(!scrolled(&run(vec![wheel, ctrl_c()])), "out of the input that cell takes no wheel");
    let read = run(vec![write.clone(), leave.clone(), key(KeyCode::Up), ctrl_c()]);
    assert!(scrolled(&read), "{read}");
    let radar = run(vec![write, leave, key(KeyCode::Char('j')), key(KeyCode::Up), ctrl_c()]);
    assert!(!scrolled(&radar), "{radar}");
}

/// With «Riel · órbita», the wheel scrolls the chat and, with a hosted terminal opened full screen, reads that pane's
/// history too.
#[test]
fn in_the_rail_the_wheel_scrolls_the_chat_and_the_full_screen_terminal() {
    interface::set(interface::Interface::Rail);
    for (w, h) in [(140, 44), (120, 30), (100, 24), (160, 50), (220, 60)] {
        let wheel = pointer_at(MouseEventKind::ScrollUp, w / 2, h / 2);
        let mut queue: std::collections::VecDeque<Event> = [wheel, ctrl_c()].into();
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        run_loop_chat(&mut terminal, one_at_a_time(|| Ok(Some(queue.pop_front().unwrap_or_else(ctrl_c)))), || None, |_| None, Some(long_chat()), || {}, || {}).unwrap();
        let frame = screen(&terminal);
        assert!(frame.contains("↑ historial"), "{w}x{h}: the chat wheel scrolled\n{frame}");
    }
    let lines: String = (0..60).map(|i| format!("linea {i}\r\n")).collect();
    let wheel = || pointer_at(MouseEventKind::ScrollUp, 10, 10);
    let (frame, _host) = attached_run_with(lines.as_bytes(), vec![wheel(), wheel()]);
    interface::set(interface::Interface::Classic);
    assert!(frame.contains("linea 30"), "the rail terminal wheel shows older lines\n{frame}");
}

#[test]
fn clicking_in_composer_moves_cursor_while_focused_and_from_navigation() {
    let run_script = |events: Vec<Event>| -> Terminal<TestBackend> {
        let mut queue: std::collections::VecDeque<Event> = events.into();
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        run_loop_chat(
            &mut terminal,
            one_at_a_time(|| Ok(Some(queue.pop_front().unwrap_or_else(scripted_quit)))),
            || None,
            |_| None,
            None,
            || {},
            || {},
        )
        .unwrap();
        terminal
    };
    let locate = |terminal: &Terminal<TestBackend>, needle: &str| -> (u16, u16) {
        let buf = terminal.backend().buffer();
        for y in (0..buf.area.height).rev() {
            let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            if let Some(byte) = row.find(needle) {
                let col = row[..byte].chars().count() as u16;
                return (col, y);
            }
        }
        panic!("{needle:?} not found in:\n{}", screen(terminal));
    };
    let left_click = |col: u16, row: u16| {
        vec![
            pointer_at(MouseEventKind::Down(MouseButton::Left), col, row),
            pointer_at(MouseEventKind::Up(MouseButton::Left), col, row),
        ]
    };

    // 1. Already focused in the composer: click on 'm' of "hola mundo" and type "gran ".
    let mut base = vec![press(KeyCode::Char('i'))];
    base.extend(chars("hola mundo"));
    let before = run_script(base.clone());
    let (mx, my) = locate(&before, "mundo");

    let mut focused_click = base.clone();
    focused_click.extend(left_click(mx, my));
    focused_click.extend(chars("gran "));
    let after = screen(&run_script(focused_click));
    assert!(after.contains("hola gran mundo"), "focused click moves cursor before 'mundo':\n{after}");

    // 2. From Navigation with a parked draft: click directly on 'm' of "hola mundo" and type "buen ".
    let mut parked = base;
    parked.push(press(KeyCode::Esc));
    let parked_term = run_script(parked.clone());
    let (px, py) = locate(&parked_term, "mundo");

    let mut nav_click = parked;
    nav_click.extend(left_click(px, py));
    nav_click.extend(chars("buen "));
    let after_nav = screen(&run_script(nav_click));
    assert!(after_nav.contains("hola buen mundo"), "navigation click focuses and moves cursor:\n{after_nav}");
}

#[test]
fn dragging_in_composer_copies_soft_wrapped_text_without_prompt_and_ctrl_c_preserves_draft() {
    let draft = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma";
    let locate = |terminal: &Terminal<TestBackend>, needle: &str| -> (u16, u16) {
        let buf = terminal.backend().buffer();
        for y in (0..buf.area.height).rev() {
            let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            if let Some(byte) = row.find(needle) {
                let col = row[..byte].chars().count() as u16;
                return (col, y);
            }
        }
        panic!("{needle:?} not found in:\n{}", screen(terminal));
    };
    let run_burst = |events: Vec<Event>| -> Terminal<TestBackend> {
        let mut queue: std::collections::VecDeque<Event> = events.into();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        run_loop_chat(
            &mut terminal,
            |wait: Duration| {
                if queue.is_empty() {
                    return Ok(if wait.is_zero() { None } else { Some(scripted_quit()) });
                }
                Ok(queue.pop_front())
            },
            || None,
            |_| None,
            None,
            || {},
            || {},
        )
        .unwrap();
        terminal
    };

    // Draw the wrapped draft first to read the exact screen cells of row 0 ("beta") and row 1 ("omicron").
    let base = vec![press(KeyCode::Char('i')), Event::Paste(draft.to_owned())];
    let before = run_burst(base.clone());
    let (bx, by) = locate(&before, "beta");
    let (ox, oy) = locate(&before, "omicron");
    assert_eq!(oy, by + 1, "draft wraps across two rows at 80 columns:\n{}", screen(&before));

    // Drag across the soft wrap, release, then immediately press Ctrl+C in the same event stream.
    let mut drag_and_ctrl_c = base.clone();
    drag_and_ctrl_c.extend([
        pointer_at(MouseEventKind::Down(MouseButton::Left), bx, by),
        pointer_at(MouseEventKind::Drag(MouseButton::Left), ox + 6, oy),
        pointer_at(MouseEventKind::Up(MouseButton::Left), ox + 6, oy),
        ctrl_c(),
    ]);
    clipboard::set("before").unwrap();
    let after_ctrl_c = screen(&run_burst(drag_and_ctrl_c.clone()));
    assert_eq!(
        clipboard::get().unwrap().as_deref(),
        Some("beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron"),
        "soft-wrapped composer copy joins rows cleanly with no newline, indent, or prompt"
    );
    assert!(
        after_ctrl_c.contains("alpha beta") && after_ctrl_c.contains("omicron"),
        "Ctrl+C with an active selection preserves the draft instead of clearing it:\n{after_ctrl_c}"
    );

    // A second Ctrl+C (now with no selection on screen) clears the draft as usual.
    let mut second_ctrl_c = drag_and_ctrl_c;
    second_ctrl_c.push(ctrl_c());
    let after_second = screen(&run_burst(second_ctrl_c));
    assert!(
        !after_second.contains("omicron"),
        "second Ctrl+C clears the draft once the selection is gone:\n{after_second}"
    );
}

#[path = "choices_tests.rs"]
mod choices_tests;
#[path = "orders_tests.rs"]
mod orders_tests;

/// Keys rule 27: while the form of AETHER's questions has the keys, a paste is its own and the bar says its keys.
#[test]
fn an_open_form_takes_the_paste_and_the_key_bar() {
    let mut state = State::default();
    state.focus = Focus::Input;
    state.form = chat::FormKeys::Open;
    assert_eq!(paste_text(&mut state, "los de ayer"), Action::FormPaste("los de ayer".into()));
    assert_eq!(bar_for(&state, false, false), shortcuts::BAR_CUESTIONARIO);
    state.form = chat::FormKeys::Hidden;
    assert!(!matches!(paste_text(&mut state, "los de ayer"), Action::FormPaste(_)));
    assert_ne!(bar_for(&state, false, false), shortcuts::BAR_CUESTIONARIO);
}
