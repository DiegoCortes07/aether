use super::*;
use crate::tui::keys::{Action, State};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};

fn input(text: &str) -> State {
    let mut state = State::default();
    state.handle(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    for character in text.chars() {
        state.handle(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
    }
    state
}
fn key(state: &mut State, code: KeyCode) -> Action {
    state.handle(KeyEvent::new(code, KeyModifiers::NONE))
}
fn visible(state: &State) -> String {
    let mut terminal = Terminal::new(TestBackend::new(180, 50)).unwrap();
    terminal.draw(|frame| crate::tui::render(frame, state, None)).unwrap();
    terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect()
}

#[test]
fn slash_and_filtered_prefix_render_real_popup() {
    for (text, expected) in [("/", "/provider"), ("/the", "/theme"), ("/theme", "/theme")] {
        let state = input(text);
        let shown = visible(&state);
        assert!(shown.contains("Comandos") && shown.contains(expected), "{text}: {shown}");
        assert!(state.preview().unwrap().is_list());
    }
}

#[test]
fn theme_arguments_render_values_and_accept_without_execution() {
    for accept in [KeyCode::Tab, KeyCode::Enter] {
        let mut state = input("/theme ");
        let shown = visible(&state);
        for name in theme::theme_names() { assert!(shown.contains(name), "missing {name}: {shown}"); }
        assert!(shown.contains("activo"));
        assert_eq!(key(&mut state, KeyCode::Down), Action::Redraw);
        assert_eq!(key(&mut state, accept), Action::Redraw);
        assert_eq!(state.input, format!("/theme {} ", theme::theme_names()[1]));
        assert!(matches!(key(&mut state, KeyCode::Enter), Action::Command(_)));
    }
}

#[test]
fn new_arguments_render_programs_then_task_guidance() {
    let mut state = input("/new ");
    let shown = visible(&state);
    for name in ["claude", "codex", "gentle-shell"] { assert!(shown.contains(name), "{shown}"); }
    assert_eq!(key(&mut state, KeyCode::Enter), Action::Redraw);
    assert_eq!(state.input, "/new claude ");
    assert!(visible(&state).contains("tarea"));
}

#[test]
fn every_command_has_visible_description_and_usage_when_selected() {
    for (index, command) in COMMANDS.iter().enumerate() {
        let preview = Preview::for_line("", index).unwrap();
        let rows = super::tests::drawn(240, 60, ratatui::layout::Rect::new(0, 0, 240, 60), &preview).join("\n");
        assert!(rows.contains(command.usage) && rows.contains(command.about), "{}", command.name);
        let state = input(&format!("/{} ", command.name));
        assert!(visible(&state).contains(command.usage), "{}", command.name);
    }
}

#[test]
fn profiles_and_projects_render_filter_and_complete_by_click_or_keys() {
    for (text, expected, label) in [
        ("/profile tr", "/profile trabajo ", "trabajo"),
        ("/new codex @C:/pro", "/new codex @C:/proyecto ", "@C:/proyecto"),
    ] {
        for accept in [0, 1, 2] {
            let mut state = input(text);
            state.set_completion_context(CompletionContext {
                folders: vec!["C:/proyecto".to_owned()],
                profiles: vec![("trabajo".to_owned(), true), ("otro".to_owned(), false)],
                ..CompletionContext::default()
            });
            let shown = visible(&state);
            assert!(shown.contains(label), "{shown}");
            if text.starts_with("/profile") { assert!(shown.contains("perfil activo") && !shown.contains("otro")); }
            let preview = state.preview().unwrap();
            let area = ratatui::layout::Rect::new(0, 0, 64, 3);
            if accept == 0 {
                let at = suggestion_at(area, &preview, ratatui::layout::Position::new(2, 1)).unwrap();
                assert!(state.complete(at));
            } else {
                assert_eq!(key(&mut state, if accept == 1 { KeyCode::Enter } else { KeyCode::Tab }), Action::Redraw);
            }
            assert_eq!(state.input, expected);
        }
    }
}

#[test]
fn argument_navigation_clamps_filters_and_does_not_change_input_until_acceptance() {
    let mut state = input("/theme ");
    assert_eq!(key(&mut state, KeyCode::Up), Action::None);
    key(&mut state, KeyCode::Down);
    key(&mut state, KeyCode::Down);
    assert_eq!(key(&mut state, KeyCode::Down), Action::None);
    assert_eq!(state.input, "/theme ");
    assert!(state.complete(2));
    assert_eq!(state.input, format!("/theme {} ", theme::theme_names()[2]));
    let mut state = input("/new co");
    assert_eq!(key(&mut state, KeyCode::Tab), Action::Redraw);
    assert_eq!(state.input, "/new codex ");
}

#[test]
fn real_mouse_routing_and_buffers_work_at_wide_breakpoint_and_narrow_sizes() {
    use crate::tui::{interface::{self, Interface::*}, layout, mouse, provider, screen_for};
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    for (mode, width, height) in [(Classic, 180, 50), (Classic, 140, 40), (Classic, 80, 24), (Rail, 140, 40), (Rail, 120, 30)] {
        interface::set(mode);
        for text in ["/", "/theme ", "/new "] {
            let mut state = input(text);
            let area = ratatui::layout::Rect::new(0, 0, width, height);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| crate::tui::render(frame, &state, None)).unwrap();
            let shown: String = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
            assert!(shown.contains("Comandos") && shown.contains('❯'), "{width}x{height}: {text}");
            let preview = state.preview().unwrap();
            let screen = screen_for(area, &state);
            let layout::Screen::Panels(panels) = screen else { panic!("panels must fit") };
            let popup = layout::preview_area(&panels, preview.rows()).unwrap();
            assert_eq!(terminal.backend().buffer()[(popup.x + 2, popup.y + 1)].symbol(), "❯", "the click targets the rendered first suggestion");
            let picker = provider::Picker::default();
            let view = mouse::View { area, content: None, modal: false, help: false, chat: true, picker: &picker, preview: Some(&preview), input_rows: 1, typing: false };
            let action = mouse::act_with(&view, screen, MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: popup.x + 2, row: popup.y + 1, modifiers: KeyModifiers::NONE });
            assert_eq!(action, Action::PreviewPick(0));
            let Action::PreviewPick(index) = action else { unreachable!() };
            assert!(state.complete(index));
            assert!(state.input.ends_with(' '));
        }
    }
    interface::set(Classic);
}

#[test]
fn known_folder_with_spaces_completes_as_the_existing_parser_accepts_it() {
    let mut state = input("/new codex @\"C:/mi pro");
    state.set_completion_context(CompletionContext { folders: vec!["C:/mi proyecto".to_owned()], ..CompletionContext::default() });
    assert!(state.complete(0));
    assert_eq!(state.input, "/new codex @\"C:/mi proyecto\" ");
    assert!(matches!(direct::Direct::parse("new", &state.input[5..]), Some(Ok(direct::Direct::New { folder: Some(folder), .. })) if folder == "C:/mi proyecto"));
}

#[test]
fn existing_commands_still_execute_exactly_as_typed_and_unknown_input_is_not_completed() {
    for line in ["/help", "/clear", "/theme inexistente", "/profile inexistente", "/new codex @repo tarea", "/zzz"] {
        let mut state = input(line);
        assert_eq!(key(&mut state, KeyCode::Enter), Action::Command(line[1..].to_owned()), "{line}");
        assert!(state.input.is_empty());
    }
}
