use super::*;

#[test]
fn merge_activity_existing_left_editing_and_navigation_are_unchanged() {
    let mut empty = typing();
    assert_eq!(empty.handle(key(K::Left)), Action::None);
    assert_eq!((empty.input.as_str(), empty.cursor), ("", 0));
    let mut draft = typing();
    type_str(&mut draft, "voz é");
    assert_eq!(draft.handle(key(K::Left)), Action::Redraw);
    assert_eq!((draft.input.as_str(), draft.cursor), ("voz é", 4));
    assert_eq!(draft.handle(kev(K::Left, M::CONTROL)), Action::Redraw);
    assert_eq!(draft.cursor, 0);
    assert_eq!(State::default().handle(key(K::Left)), Action::None);
    let mut picker = with_modal();
    assert_eq!(picker.handle(key(K::Left)), Action::ModalTab(false));
}

#[test]
fn s4_ctrl_o_is_chat_only_and_does_not_open_a_terminal() {
    let mut s = State::default();
    assert_eq!(s.handle(key(K::Char('o'))), Action::OpenTerminal);
    assert_eq!(s.handle(kev(K::Char('O'), M::SHIFT)), Action::OpenRawTerminal);
    assert_eq!(s.handle(kev(K::Char('o'), M::CONTROL)), Action::None);
    s.focus = Focus::Input;
    assert_eq!(format!("{:?}", s.handle(kev(K::Char('o'), M::CONTROL))), "ToggleToolDetail");
    assert_eq!(s.handle(kev(K::Char('m'), M::ALT)), Action::None);
    assert_eq!(s.handle(kev(K::Char('r'), M::ALT)), Action::DraftMergeAction);
    assert_eq!(s.handle(ev(K::Char('o'), M::CONTROL, Kind::Repeat)), Action::None);
    s.modal = Some(Modal::Legend);
    assert_ne!(format!("{:?}", s.handle(kev(K::Char('o'), M::CONTROL))), "ToggleToolDetail");
}

#[test]
fn ctrl_t_opens_the_list_of_orders_from_both_focuses_and_moves_nothing() {
    let ctrl_t = kev(K::Char('t'), M::CONTROL);
    let mut s = State::default();
    assert_eq!((s.handle(ctrl_t), s.focus), (Action::ToggleOrders, Focus::Navigation));
    // Neither does a window of the detail take it.
    s.window = true;
    assert_eq!(s.handle(ctrl_t), Action::ToggleOrders);
    let mut s = typing();
    type_str(&mut s, "borrador");
    assert_eq!(s.handle(ctrl_t), Action::ToggleOrders);
    assert_eq!((s.focus, s.input.as_str(), s.cursor), (Focus::Input, "borrador", 8));
    assert_eq!(s.handle(ev(K::Char('t'), M::CONTROL, Kind::Repeat)), Action::None, "held, it does not blink");
    // The form of AETHER's questions and the history search leave it alone, and it them.
    s.input.clear();
    s.cursor = 0;
    s.form = FormKeys::Taken;
    assert_eq!(s.handle(ctrl_t), Action::ToggleOrders);
    s.form = FormKeys::default();
    s.handle(kev(K::Char('r'), M::CONTROL));
    assert!(s.search.is_some());
    assert_eq!((s.handle(ctrl_t), s.search.is_some()), (Action::ToggleOrders, true));
    // AltGr types, and so does the letter alone.
    let mut s = typing();
    assert_eq!(s.handle(kev(K::Char('t'), M::CONTROL | M::ALT)), Action::Redraw);
    assert_eq!((s.handle(ch('t')), s.input.as_str()), (Action::Redraw, "tt"));
    // Under a modal, the chat search and the secret entry nothing else happens.
    assert_eq!(with_modal().handle(ctrl_t), Action::None);
    let mut s = State { modal: Some(Modal::Legend), ..State::default() };
    assert_eq!(s.handle(ctrl_t), Action::None);
    let mut s = typing();
    s.handle(kev(K::Char('f'), M::CONTROL));
    assert!(s.find.is_some());
    assert_ne!(s.handle(ctrl_t), Action::ToggleOrders);
    let mut s = typing();
    type_str(&mut s, "/key deepseek");
    s.handle(key(K::Enter));
    assert!(s.secret.is_some());
    assert_eq!(s.handle(ctrl_t), Action::None);
}
use crossterm::event::{KeyCode as K, KeyEventKind as Kind, KeyModifiers as M};

fn ev(code: K, mods: M, kind: Kind) -> KeyEvent {
    KeyEvent::new_with_kind(code, mods, kind)
}
fn key(code: K) -> KeyEvent {
    ev(code, M::NONE, Kind::Press)
}
fn ch(c: char) -> KeyEvent {
    key(K::Char(c))
}
fn ctrl_c() -> KeyEvent {
    ev(K::Char('c'), M::CONTROL, Kind::Press)
}

#[test]
fn hosted_terminal_open_is_a_navigation_action_not_chat_text() {
    assert_ne!(State::default().handle(ch('o')), Action::None);
    let mut input = typing();
    assert_eq!(input.handle(ch('o')), Action::Redraw);
    assert_eq!(input.input, "o");
    assert_eq!(State::default().handle(ctrl_c()), Action::QuitArmed, "terminal-manager S7: the first press only arms the quit");
}

fn typing() -> State {
    let mut s = State::default();
    assert_eq!(s.handle(ch('i')), Action::FocusInput);
    s
}
fn type_str(s: &mut State, text: &str) {
    for c in text.chars() {
        s.handle(ch(c));
    }
}
#[test]
fn history_boundaries_restore_exact_draft_and_cursor_and_allow_reuse() {
    let mut s = typing();
    for text in ["primero", "último ñ", "último ñ"] {
        type_str(&mut s, text);
        assert_eq!(s.handle(key(K::Enter)), Action::Submit(text.into()));
        s.accepted_message(text);
    }
    type_str(&mut s, "draft é!");
    s.handle(key(K::Left));
    let cursor = s.cursor;
    assert_eq!(s.handle(key(K::Down)), Action::None);
    for expected in ["último ñ", "último ñ", "primero", "primero"] {
        s.handle(key(K::Up));
        assert_eq!(s.input, expected);
    }
    for _ in 0..4 { s.handle(key(K::Down)); }
    assert_eq!((&*s.input, s.cursor), ("draft é!", cursor));
    s.handle(key(K::Left)); // cross the multi-byte é
    s.handle(ch('X'));
    s.handle(key(K::Right));
    assert_eq!(s.input, "draft Xé!");
    s.handle(key(K::Up));
    s.handle(key(K::Backspace));
    type_str(&mut s, "ú");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("último ú".into()));
    s.accepted_message("último ú");
    s.handle(key(K::Up));
    assert_eq!(s.input, "último ú");
    for n in 0..101 { s.accepted_message(&n.to_string()); }
    for _ in 0..110 { s.handle(key(K::Up)); }
    assert_eq!(s.input, "1", "only the most recent 100 accepted messages remain");
}

#[test]
fn parked_history_draft_and_utf8_cursor_survive_command_submit_or_cancel() {
    for finish in [K::Enter, K::Esc] {
        let mut s = typing();
        type_str(&mut s, "prior");
        assert_eq!(s.handle(key(K::Enter)), Action::Submit("prior".into()));
        s.accepted_message("prior");
        type_str(&mut s, "é draft");
        s.handle(key(K::Home));
        s.handle(key(K::Right));
        s.handle(key(K::Up));
        assert_eq!(s.input, "prior");
        assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
        assert_eq!(s.handle(ch(':')), Action::FocusInput);
        type_str(&mut s, "zzz");
        let expected = if finish == K::Enter { Action::Command("zzz".into()) } else { Action::LeaveInput };
        assert_eq!(s.handle(key(finish)), expected);
        if finish == K::Esc { s.handle(ch('i')); }
        assert_eq!(s.handle(key(K::Down)), Action::Redraw);
        assert_eq!((&*s.input, s.cursor), ("é draft", "é".len()));
        s.handle(ch('X'));
        assert_eq!(s.input, "éX draft", "editing resumes at the restored UTF8 cursor");
    }
}

#[test]
fn commands_secrets_preview_and_scroll_never_enter_or_consume_history() {
    let mut s = typing();
    s.accepted_message("sent");
    type_str(&mut s, "/key deepseek synthetic-credential");
    assert_eq!(s.handle(key(K::Enter)), Action::KeyRefused);
    type_str(&mut s, "/key deepseek");
    assert_eq!(s.handle(key(K::Enter)), Action::SecretStart);
    type_str(&mut s, "synthetic-secret");
    assert_eq!(s.handle(key(K::Up)), Action::None);
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert_eq!(s.handle(key(K::Up)), Action::Move(Dir::Up));
    s.handle(ch('i'));
    s.handle(key(K::Up));
    assert_eq!(s.input, "sent");
    s.handle(key(K::Down));
    assert_eq!(s.input, "");
    assert_eq!(s.handle(key(K::Enter)), Action::None);
    type_str(&mut s, "/");
    s.handle(key(K::Down));
    assert_eq!(s.input, "/");
    assert_eq!(s.handle(ev(K::Up, M::CONTROL, Kind::Press)), Action::ChatScroll(Scroll::LineUp));
    assert_eq!(s.input, "/");
}

#[test]
fn ctrl_x_is_explicit_cancel_without_changing_drafts_and_is_protected_in_secret_or_modal() {
    let cancel = ev(K::Char('x'), M::CONTROL, Kind::Press);
    let mut s = typing();
    type_str(&mut s, "draft é");
    assert_eq!(s.handle(cancel), Action::CancelTurn);
    assert_eq!(s.input, "draft é");
    assert_eq!(s.handle(ev(K::Char('x'), M::CONTROL, Kind::Repeat)), Action::None);
    s.handle(key(K::Esc));
    assert_eq!(s.handle(cancel), Action::CancelTurn);
    s.handle(ch('m'));
    assert_eq!(s.handle(cancel), Action::None);
    s.handle(key(K::Esc));
    s.handle(ch('i'));
    s.input.clear(); s.cursor = 0;
    type_str(&mut s, "/key deepseek");
    s.handle(key(K::Enter));
    assert_eq!(s.handle(cancel), Action::None);
    assert!(s.secret.is_some());
}

fn commanding() -> State {
    let mut s = State::default();
    assert_eq!(s.handle(ch(':')), Action::FocusInput);
    s
}
fn with_modal() -> State {
    let mut s = State::default();
    assert_eq!(s.handle(ch('m')), Action::OpenProviderModal);
    s
}

#[test]
fn navigation_table() {
    let rows: [(KeyEvent, Action); 11] = [
        (ch('q'), Action::Quit),
        (ch('j'), Action::Move(Dir::Down)),
        (key(K::Down), Action::Move(Dir::Down)),
        (ch('k'), Action::Move(Dir::Up)),
        (key(K::Up), Action::Move(Dir::Up)),
        (key(K::Enter), Action::Select),
        (ch('i'), Action::FocusInput),
        (key(K::Tab), Action::ToggleGroup),
        (ch(' '), Action::ToggleGroup),
        // `x` closes the selected terminal since terminal-manager S8 (rule 21); `z` is still no key of the radar.
        (ch('z'), Action::None),
        (key(K::Esc), Action::None),
    ];
    for (k, want) in rows {
        assert_eq!(State::default().handle(k), want, "{k:?}");
    }
}

#[test]
fn m_opens_the_provider_modal() {
    let s = with_modal();
    assert_eq!(s.modal, Some(Modal::Provider));
    assert_eq!(s.focus, Focus::Navigation);
}

#[test]
fn colon_enters_command_mode_with_an_empty_input() {
    let s = commanding();
    assert_eq!((s.focus, s.command_mode, s.input.as_str(), s.cursor), (Focus::Input, true, "", 0));
}

#[test]
fn colon_typed_with_shift_still_enters_command_mode() {
    let mut s = State::default();
    assert_eq!(s.handle(ev(K::Char(':'), M::SHIFT, Kind::Press)), Action::FocusInput);
}

#[test]
fn shift_letters_are_not_navigation_shortcuts() {
    let mut s = State::default();
    assert_eq!(s.handle(ev(K::Char('Q'), M::SHIFT, Kind::Press)), Action::None);
}

#[test]
fn input_focus_types_every_printable_char_and_never_a_shortcut() {
    for c in ['q', 'j', 'k', 'm', ':', 'i', 'ñ', 'é', 'Q', '@', ' ', '😀'] {
        let mut s = typing();
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
        assert_eq!(s.input, c.to_string());
        assert_eq!(s.cursor, c.len_utf8());
        assert_eq!((s.focus, s.command_mode, s.modal), (Focus::Input, false, None), "{c}");
    }
}

#[test]
fn tab_in_input_focus_inserts_nothing() {
    let mut s = typing();
    assert_eq!(s.handle(key(K::Tab)), Action::None);
    assert_eq!(s.input, "");
}

#[test]
fn shift_letter_inserts_the_uppercase_char() {
    let mut s = typing();
    s.handle(ev(K::Char('Q'), M::SHIFT, Kind::Press));
    assert_eq!(s.input, "Q");
}

#[test]
fn ctrl_c_quits_from_every_focus_and_mode_on_the_second_press() {
    // terminal-manager S7 (it used to quit on the first press): with nothing typed and no turn running, the first press
    // arms the quit and the second quits.
    let upper = ev(K::Char('C'), M::CONTROL | M::SHIFT, Kind::Press);
    for k in [ctrl_c(), upper] {
        for mut s in [State::default(), typing(), commanding(), with_modal()] {
            assert_eq!(s.handle(k), Action::QuitArmed, "{k:?}");
            assert_eq!(s.quit_hint(), Some(QUIT_HINT));
            assert_eq!(s.handle(k), Action::Quit, "{k:?}");
        }
    }
    let mut s = typing();
    s.handle(ctrl_c());
    assert_eq!(s.input, "", "Ctrl+C must not type a c");
}

#[test]
fn release_does_nothing_anywhere() {
    for code in [K::Char('q'), K::Char('c'), K::Enter, K::Esc, K::Char('j')] {
        for mods in [M::NONE, M::CONTROL] {
            let k = ev(code, mods, Kind::Release);
            assert_eq!(State::default().handle(k), Action::None, "{k:?}");
            let mut t = typing();
            assert_eq!(t.handle(k), Action::None, "{k:?}");
            assert_eq!(t.input, "");
            assert_eq!(with_modal().handle(k), Action::None, "{k:?}");
        }
    }
}

#[test]
fn repeat_only_for_arrows_in_navigation_and_modal() {
    let rep = |c| ev(c, M::NONE, Kind::Repeat);
    let mut s = State::default();
    assert_eq!(s.handle(rep(K::Down)), Action::Move(Dir::Down));
    assert_eq!(s.handle(rep(K::Up)), Action::Move(Dir::Up));
    for c in [K::Char('q'), K::Char('j'), K::Enter, K::Tab, K::Char(' '), K::Char('m')] {
        assert_eq!(State::default().handle(rep(c)), Action::None, "{c:?}");
    }
    assert_eq!(State::default().handle(ev(K::Char('c'), M::CONTROL, Kind::Repeat)), Action::None);
    let mut m = with_modal();
    assert_eq!(m.handle(rep(K::Down)), Action::ModalMove(Dir::Down));
    assert_eq!(m.handle(rep(K::Esc)), Action::None);
    assert!(m.modal.is_some());
}

#[test]
fn repeat_types_and_edits_in_input_but_enter_and_esc_do_not_repeat() {
    let rep = |c| ev(c, M::NONE, Kind::Repeat);
    let mut s = typing();
    s.handle(rep(K::Char('a')));
    s.handle(rep(K::Char('a')));
    assert_eq!(s.input, "aa");
    assert_eq!(s.handle(rep(K::Backspace)), Action::Redraw);
    assert_eq!(s.input, "a");
    assert_eq!(s.handle(rep(K::Enter)), Action::None);
    assert_eq!(s.handle(rep(K::Esc)), Action::None);
    assert_eq!((s.focus, s.input.as_str()), (Focus::Input, "a"));
}

#[test]
fn alt_and_ctrl_combos_do_nothing_in_navigation_except_the_question_jump() {
    for mods in [M::ALT, M::CONTROL, M::ALT | M::SHIFT] {
        for c in ['q', 'j', 'm', 'i', ':'] {
            let expected = if (c, mods) == ('j', M::ALT) { Action::ChatScroll(Scroll::NextQuestion) } else { Action::None };
            assert_eq!(State::default().handle(ev(K::Char(c), mods, Kind::Press)), expected, "{c} {mods:?}");
        }
    }
}

#[test]
fn alt_and_ctrl_combos_insert_nothing_in_input() {
    for mods in [M::ALT, M::CONTROL, M::ALT | M::SHIFT] {
        let mut s = typing();
        assert_eq!(s.handle(ev(K::Char('q'), mods, Kind::Press)), Action::None, "{mods:?}");
        assert_eq!(s.input, "");
    }
    // A word jump with no word to jump over moves nothing; Alt+Enter is a line break now (terminal-manager S2, tested there).
    let mut s = typing();
    assert_eq!(s.handle(ev(K::Left, M::CONTROL, Kind::Press)), Action::None);
    assert_eq!(s.handle(ev(K::Char('q'), M::CONTROL | M::SHIFT, Kind::Press)), Action::None);
    assert_eq!(s.input, "");
}

#[test]
fn altgr_reported_as_ctrl_alt_types_the_character() {
    let mut s = typing();
    assert_eq!(s.handle(ev(K::Char('@'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw);
    assert_eq!(s.input, "@");
    // ...but it is still no shortcut in navigation.
    assert_eq!(State::default().handle(ev(K::Char('q'), M::CONTROL | M::ALT, Kind::Press)), Action::None);
}

#[test]
fn editing_keys_work_on_char_boundaries() {
    let mut s = typing();
    type_str(&mut s, "añé");
    assert_eq!(s.cursor, "añé".len());
    assert_eq!(s.handle(key(K::Left)), Action::Redraw);
    assert_eq!(s.cursor, "añ".len());
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("aé", 1));
    assert_eq!(s.handle(key(K::Delete)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("a", 1));
    assert_eq!(s.handle(key(K::Delete)), Action::None);
    assert_eq!(s.handle(key(K::Home)), Action::Redraw);
    assert_eq!(s.cursor, 0);
    assert_eq!(s.handle(key(K::Home)), Action::None);
    assert_eq!(s.handle(key(K::Backspace)), Action::None);
    s.handle(ch('ñ'));
    assert_eq!((s.input.as_str(), s.cursor), ("ña", 2));
    assert_eq!(s.handle(key(K::End)), Action::Redraw);
    assert_eq!(s.cursor, "ña".len());
    assert_eq!(s.handle(key(K::Right)), Action::None);
    s.handle(key(K::Home));
    assert_eq!(s.handle(key(K::Right)), Action::Redraw);
    assert_eq!(s.cursor, 2);
}

#[test]
fn enter_submits_clears_and_stays_in_input() {
    let mut s = typing();
    type_str(&mut s, "hola q");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("hola q".into()));
    assert_eq!((s.input.as_str(), s.cursor, s.focus), ("", 0, Focus::Input));
}

#[test]
fn enter_on_blank_input_sends_nothing() {
    let mut s = typing();
    assert_eq!(s.handle(key(K::Enter)), Action::None);
    type_str(&mut s, "  ");
    assert_eq!(s.handle(key(K::Enter)), Action::None);
    assert_eq!(s.input, "");
}

#[test]
fn command_mode_returns_the_text_without_the_colon_and_then_leaves_command_mode() {
    let mut s = commanding();
    type_str(&mut s, "provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
    assert_eq!((s.input.as_str(), s.command_mode, s.focus), ("", false, Focus::Input));
    type_str(&mut s, "x");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("x".into()));
}

#[test]
fn command_mode_types_shortcut_letters_too() {
    let mut s = commanding();
    type_str(&mut s, "q:jm");
    assert_eq!(s.input, "q:jm");
}

#[test]
fn esc_keeps_a_plain_draft_and_the_draft_survives_a_command() {
    let mut s = typing();
    type_str(&mut s, "borrador");
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert_eq!((s.focus, s.input.as_str()), (Focus::Navigation, "borrador"));
    assert_eq!(s.handle(ch(':')), Action::FocusInput);
    assert_eq!(s.input, "", "a command starts empty");
    type_str(&mut s, "x");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("x".into()));
    assert_eq!((s.input.as_str(), s.cursor), ("borrador", "borrador".len()));
}

#[test]
fn esc_in_command_mode_drops_the_command_and_restores_the_draft() {
    let mut s = typing();
    type_str(&mut s, "abc");
    s.handle(key(K::Esc));
    s.handle(ch(':'));
    type_str(&mut s, "cmd");
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert_eq!((s.focus, s.command_mode, s.input.as_str()), (Focus::Navigation, false, "abc"));
}

#[test]
fn leaving_input_makes_shortcuts_live_again() {
    let mut s = typing();
    s.handle(ch('q'));
    s.handle(key(K::Esc));
    assert_eq!(s.handle(ch('q')), Action::Quit);
}

#[test]
fn modal_table() {
    let rows = [
        (ch('j'), Action::ModalMove(Dir::Down)),
        (key(K::Down), Action::ModalMove(Dir::Down)),
        (ch('k'), Action::ModalMove(Dir::Up)),
        (key(K::Up), Action::ModalMove(Dir::Up)),
        (key(K::Right), Action::ModalTab(true)),
        (ch('l'), Action::ModalTab(true)),
        (key(K::Left), Action::ModalTab(false)),
        (ch('h'), Action::ModalTab(false)),
        (key(K::Enter), Action::ModalChoose),
        (ch('x'), Action::None),
        (key(K::Tab), Action::ModalGroup(true)),
        (KeyEvent::new(K::BackTab, M::SHIFT), Action::ModalGroup(false)),
        (key(K::BackTab), Action::ModalGroup(false)),
        (ch('m'), Action::ModalMode),
        (ch('M'), Action::ModalMode),
        (ch(':'), Action::None),
    ];
    for (k, want) in rows {
        let mut s = with_modal();
        assert_eq!(s.handle(k), want, "{k:?}");
        assert_eq!(s.modal, Some(Modal::Provider), "{k:?} keeps the modal open");
    }
}

#[test]
fn the_mode_shortcut_is_text_during_a_search_and_inert_in_the_chat_effort_picker() {
    let mut s = with_modal();
    assert_eq!(s.handle(ch('/')), Action::Redraw);
    assert_eq!(s.handle(ch('m')), Action::Redraw);
    assert_eq!(s.modal_query(), Some("m"));
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!(s.handle(ch('m')), Action::ModalMode);
    s.modal = Some(Modal::Effort);
    assert_eq!(s.handle(ch('m')), Action::None);
}

#[test]
fn q_and_esc_close_the_modal_without_quitting() {
    for k in [ch('q'), key(K::Esc)] {
        let mut s = with_modal();
        assert_eq!(s.handle(k), Action::ModalClose);
        assert_eq!(s.modal, None);
        assert_eq!(s.handle(ch('q')), Action::Quit, "closed: q quits again");
    }
}

#[test]
fn alt_keys_do_nothing_in_the_modal() {
    let mut s = with_modal();
    assert_eq!(s.handle(ev(K::Char('q'), M::ALT, Kind::Press)), Action::None);
    assert!(s.modal.is_some());
}

#[test]
fn paste_strips_control_characters_in_input_focus() {
    // terminal-manager S1 (supersedes the one-line flattening of tui-five-adjustments S5): three lines are a chip, whose
    // text keeps its line breaks (as `\n`) and tabs and loses every other control character.
    let mut s = typing();
    s.handle(ch('>'));
    assert_eq!(s.paste("\r\na\tb\r\n\r\nc\u{1b}[31m\u{7f}ñ\r\n"), Action::Redraw);
    assert_eq!(s.input.chars().count(), 2, "«>» and the chip");
    assert_eq!(s.text(), ">\na\tb\n\nc[31mñ\n");
    assert_eq!(s.cursor, s.input.len());
}

#[test]
fn paste_of_only_controls_changes_nothing() {
    let mut s = typing();
    assert_eq!(s.paste("\r\n\t"), Action::None);
    assert_eq!(s.input, "");
}

#[test]
fn paste_is_ignored_outside_input_focus_and_in_the_modal() {
    let mut s = State::default();
    assert_eq!(s.paste("hola"), Action::None);
    assert_eq!(s.input, "");
    let mut m = with_modal();
    assert_eq!(m.paste("hola"), Action::None);
    assert_eq!(m.input, "");
}

#[test]
fn paste_goes_into_a_command_too() {
    let mut s = commanding();
    s.paste("provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
}

#[test]
fn paste_inserts_at_the_cursor() {
    let mut s = typing();
    type_str(&mut s, "ac");
    s.handle(key(K::Left));
    s.paste("b");
    assert_eq!((s.input.as_str(), s.cursor), ("abc", 2));
}

// ---------- '/' as the primary command prefix (S10 updated) ----------

#[test]
fn slash_in_navigation_enters_command_mode_with_input_focus() {
    let mut s = State::default();
    assert_eq!(s.handle(ch('/')), Action::FocusInput);
    assert!(s.command_mode);
    assert_eq!(s.focus, Focus::Input);
    assert_eq!(s.command_prefix, '/');
    assert!(s.input.is_empty());
    // ':' stays as the secondary alias and remembers its own prefix.
    let mut s = State::default();
    assert_eq!(s.handle(ch(':')), Action::FocusInput);
    assert!(s.command_mode && s.focus == Focus::Input);
    assert_eq!(s.command_prefix, ':');
}

#[test]
fn slash_command_then_enter_is_a_command_without_the_prefix() {
    let mut s = State::default();
    s.handle(ch('/'));
    type_str(&mut s, "provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
    assert!(!s.command_mode);
    // A second slash typed inside command mode is not doubled up.
    let mut s = State::default();
    s.handle(ch('/'));
    type_str(&mut s, "/provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
}

#[test]
fn in_input_focus_slash_is_literal_text_mid_line() {
    let mut s = typing();
    type_str(&mut s, "a/b");
    assert_eq!(s.input, "a/b");
    assert!(!s.command_mode);
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("a/b".into()));
}

#[test]
fn a_submitted_line_starting_with_slash_is_a_command_not_a_chat_message() {
    let mut s = typing();
    type_str(&mut s, "/provider");
    assert_eq!(s.input, "/provider", "typed literally");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
    assert!(s.input.is_empty());
    assert_eq!(s.focus, Focus::Input, "focus is kept");
    type_str(&mut s, "/model x");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("model x".into()));
    for command in ["processes", "procesos", "processes p2", "kill p2"] {
        type_str(&mut s, &format!("/{command}"));
        assert_eq!(s.handle(key(K::Enter)), Action::Command(command.into()));
    }
}

#[test]
fn a_slash_that_is_not_the_first_character_stays_a_message() {
    let mut s = typing();
    type_str(&mut s, "hola /provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("hola /provider".into()));
    let mut s = typing();
    type_str(&mut s, " /provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit(" /provider".into()));
}

#[test]
fn a_bare_slash_line_sends_nothing() {
    // T1: with the list open Enter completes the first suggestion (nothing is sent); Esc hides the list and Enter then sends nothing.
    let mut s = typing();
    type_str(&mut s, "/");
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!(s.handle(key(K::Enter)), Action::None);
    assert!(s.input.is_empty());
}

// ---------- S20: Space and Tab fold the project group; Tab no longer focuses the input ----------

#[test]
fn space_and_tab_toggle_the_group_in_navigation_and_change_nothing_else() {
    for k in [ch(' '), key(K::Tab)] {
        let mut s = State::default();
        assert_eq!(s.handle(k), Action::ToggleGroup, "{k:?}");
        assert_eq!((s.focus, s.modal, s.command_mode, s.input.as_str()), (Focus::Navigation, None, false, ""), "{k:?}");
    }
    // `i` is still the way into the input.
    let mut s = State::default();
    assert_eq!(s.handle(ch('i')), Action::FocusInput);
    assert_eq!(s.focus, Focus::Input);
}

#[test]
fn space_and_tab_never_toggle_while_the_input_has_focus_or_a_modal_is_open() {
    let mut s = typing();
    assert_eq!(s.handle(ch(' ')), Action::Redraw, "Space is typed text");
    assert_eq!(s.input, " ");
    assert_eq!(s.handle(key(K::Tab)), Action::None, "Tab is ignored in the input");
    assert_eq!(s.input, " ");
    let mut c = commanding();
    assert_eq!(c.handle(ch(' ')), Action::Redraw);
    assert_eq!(c.handle(key(K::Tab)), Action::None);
    let mut m = with_modal();
    assert_eq!(m.handle(ch(' ')), Action::None);
    assert_eq!(m.handle(key(K::Tab)), Action::ModalGroup(true), "Tab is the picker's own key (the filter of a launch choice), never the radar's");
}

#[test]
fn space_with_a_modifier_other_than_shift_does_not_toggle() {
    let mut s = State::default();
    assert_eq!(s.handle(ev(K::Char(' '), M::CONTROL, Kind::Press)), Action::None);
    assert_eq!(s.handle(ev(K::Char(' '), M::ALT, Kind::Press)), Action::None);
}

// ---------- T18a (S25): chat scroll keys ----------

fn kev(code: K, mods: M) -> KeyEvent {
    ev(code, mods, Kind::Press)
}

#[test]
fn quote_selection_is_bounded_and_empty_enter_does_not_send_it() {
    let mut s = State::default();
    s.handle(ch('i'));
    s.set_quote(&format!("\x1b[31mtexto\n/clear\n{}", "界".repeat(1000)));
    assert_eq!(s.handle(key(K::Enter)), Action::None);
    assert!(!s.quote.as_ref().unwrap().contains('\x1b'));
    assert!(s.quote.as_ref().unwrap().chars().count() <= 512);
    s.handle(ch('a'));
    let Action::SubmitQuoted(text) = s.handle(key(K::Enter)) else { panic!("expected a quoted message") };
    assert!(text.starts_with("> texto\n> /clear\n> ") && text.ends_with("\n\na"));
    s.restore_submitted(&text);
    assert_eq!(s.text(), "a");
    assert!(s.quote.is_some());
}

#[test]
fn ctrl_c_dismisses_the_quote_without_losing_the_draft_or_quoting_the_next_message() {
    for draft in ["", "Sobre esto: "] {
        let mut s = typing();
        type_str(&mut s, draft);
        s.set_quote("Puedes reanudarlo aquí.");
        assert_eq!(s.handle(ctrl_c()), Action::Redraw);
        assert_eq!(s.quote, None);
        assert_eq!(s.text(), draft);
        type_str(&mut s, "¿Cómo?");
        assert_eq!(s.handle(key(K::Enter)), Action::Submit(format!("{draft}¿Cómo?")));
    }
}

#[test]
fn layered_answers_use_only_plain_alt_in_the_composer() {
    let mut s = State::default();
    s.handle(ch('i'));
    s.handle(ch('a'));
    assert_eq!(s.handle(kev(K::Char('s'), M::ALT)), Action::NextDetail);
    assert_eq!(s.handle(kev(K::Char('o'), M::ALT)), Action::ToggleDetail);
    assert_eq!(s.handle(kev(K::Char('o'), M::CONTROL)), Action::ToggleToolDetail);
    assert_eq!(s.text(), "a");
}

#[test]
fn page_keys_and_ctrl_arrows_scroll_the_chat_in_both_focuses_and_never_type() {
    for focus_input in [false, true] {
        let mut s = State::default();
        if focus_input {
            s.handle(ch('i'));
            for c in "abc".chars() {
                s.handle(ch(c));
            }
        }
        let before = (s.input.clone(), s.cursor);
        for (k, scroll) in [
            (kev(K::PageUp, M::NONE), Scroll::PageUp),
            (kev(K::PageDown, M::NONE), Scroll::PageDown),
            (kev(K::Up, M::CONTROL), Scroll::LineUp),
            (kev(K::Down, M::CONTROL), Scroll::LineDown),
            (kev(K::Home, M::CONTROL), Scroll::Top),
            (kev(K::End, M::CONTROL), Scroll::Bottom),
            (kev(K::Char('k'), M::ALT), Scroll::PreviousQuestion),
            (kev(K::Char('j'), M::ALT), Scroll::NextQuestion),
        ] {
            assert_eq!(s.handle(k), Action::ChatScroll(scroll), "input focus: {focus_input}, {k:?}");
        }
        assert_eq!((s.input.clone(), s.cursor), before, "scroll keys never touch the typed text (S14)");
    }
}

#[test]
fn home_and_end_jump_the_chat_only_in_navigation_and_still_move_the_cursor_while_typing() {
    let mut s = State::default();
    assert_eq!(s.handle(kev(K::Home, M::NONE)), Action::ChatScroll(Scroll::Top));
    assert_eq!(s.handle(kev(K::End, M::NONE)), Action::ChatScroll(Scroll::Bottom));
    s.handle(ch('i'));
    for c in "hola".chars() {
        s.handle(ch(c));
    }
    assert_eq!(s.handle(kev(K::Home, M::NONE)), Action::Redraw);
    assert_eq!(s.cursor, 0);
}

#[test]
fn radar_navigation_and_typed_text_are_unchanged_by_the_scroll_keys() {
    let mut s = State::default();
    assert_eq!(s.handle(ch('j')), Action::Move(Dir::Down));
    assert_eq!(s.handle(kev(K::Up, M::NONE)), Action::Move(Dir::Up));
    s.handle(ch('i'));
    for c in "jk/qPgUp".chars() {
        assert_eq!(s.handle(ch(c)), Action::Redraw);
    }
    assert_eq!(s.input, "jk/qPgUp");
}

/// 2026-12-15: after Esc the conversation is what Up and Down move, with no Ctrl; the radar gets them back when it is used.
#[test]
fn out_of_the_input_with_esc_the_arrows_scroll_the_chat_until_a_radar_key() {
    let (up, down) = (kev(K::Up, M::NONE), kev(K::Down, M::NONE));
    let left = || {
        let mut s = State { chat_scrolls: true, ..State::default() };
        assert_eq!(s.handle(up), Action::Move(Dir::Up), "before typing they are the radar's");
        s.handle(ch('i'));
        s.handle(ch('a'));
        assert_eq!(s.handle(kev(K::Esc, M::NONE)), Action::LeaveInput);
        s
    };
    let mut s = left();
    assert_eq!(s.handle(up), Action::ChatScroll(Scroll::LineUp));
    assert_eq!(s.handle(down), Action::ChatScroll(Scroll::LineDown));
    assert_eq!(s.handle(KeyEvent::new_with_kind(K::Up, M::NONE, KeyEventKind::Repeat)), Action::ChatScroll(Scroll::LineUp), "held, it goes on");
    assert_eq!(s.input, "a", "the draft stays");
    for key in [ch('j'), ch('k'), ch(' '), kev(K::Enter, M::NONE), kev(K::Tab, M::NONE), kev(K::Esc, M::NONE), ch('>')] {
        let mut s = left();
        s.handle(key);
        assert_eq!(s.handle(up), Action::Move(Dir::Up), "{key:?}");
    }
    // A conversation that fits has nothing to scroll: the arrows are the radar's.
    let mut s = left();
    s.chat_scrolls = false;
    assert_eq!(s.handle(down), Action::Move(Dir::Down));
    // A detail window on screen keeps them (rule 9).
    let mut s = left();
    s.window = true;
    assert_eq!(s.handle(down), Action::Window(Win::Step(Dir::Down)));
}

/// 2026-12-15: «si pulso las flechas, cambia el chat (hacia lo que escribí antes y después)», after a restart too.
#[test]
fn up_goes_back_to_the_messages_of_the_reopened_conversation() {
    let mut s = State::default();
    s.remember_messages(&["uno".to_owned(), "  ".to_owned(), "/clear".to_owned(), "dos\u{7}\nlíneas".to_owned()]);
    s.handle(ch('i'));
    s.handle(ch('x'));
    s.handle(kev(K::Up, M::NONE));
    assert_eq!(s.input, "dos\nlíneas", "cleaned of what is no text, its line break kept");
    s.handle(kev(K::Up, M::NONE));
    s.handle(kev(K::Up, M::NONE));
    assert_eq!(s.input, "uno", "a blank one and a command are not messages");
    s.handle(kev(K::Down, M::NONE));
    s.handle(kev(K::Down, M::NONE));
    assert_eq!(s.input, "x", "and down to the draft");
}

#[test]
fn a_modal_swallows_the_scroll_keys_and_a_held_page_key_repeats() {
    let mut s = State::default();
    s.handle(ch('m'));
    assert_eq!(s.handle(kev(K::PageUp, M::NONE)), Action::None);
    s.handle(kev(K::Esc, M::NONE));
    assert_eq!(s.handle(ev(K::PageUp, M::NONE, Kind::Repeat)), Action::ChatScroll(Scroll::PageUp));
    assert_eq!(s.handle(ev(K::PageUp, M::NONE, Kind::Release)), Action::None);
}

// ---- T10b: secret entry (`/key deepseek`) -----------------------------------------------------

use crate::tui::secret::tests::MARKER;

fn enter_key(s: &mut State, line: &str) -> Action {
    type_str(s, line);
    s.handle(key(K::Enter))
}

#[test]
fn key_deepseek_starts_secret_entry_and_is_never_a_command() {
    for line in ["/key deepseek", "/KEY  DeepSeek ", "/key deepseek"] {
        let mut s = typing();
        assert_eq!(enter_key(&mut s, line), Action::SecretStart, "{line:?}");
        assert!(s.secret.is_some() && s.input.is_empty() && !s.command_mode);
    }
    let mut s = commanding();
    assert_eq!(enter_key(&mut s, "key deepseek"), Action::SecretStart, ":key deepseek is the alias");
    assert!(s.secret.is_some());
}

#[test]
fn typed_characters_and_paste_go_to_the_secret_buffer_only() {
    let mut s = typing();
    enter_key(&mut s, "/key deepseek");
    let half = &MARKER[..10];
    for c in half.chars() {
        assert_eq!(s.handle(ch(c)), Action::Redraw);
    }
    assert_eq!(s.paste(&format!("{}\n", &MARKER[10..])), Action::Redraw);
    assert!(s.input.is_empty(), "nothing reaches the plain input");
    assert_eq!(s.secret.as_ref().unwrap().expose(), MARKER);
    assert!(!format!("{s:?}").contains("sk-"), "Debug of the state is redacted: {s:?}");
    // `/`, `q` and `i` are text here, never shortcuts or commands.
    assert_eq!(s.handle(ch('/')), Action::Redraw);
    assert_eq!(s.handle(ch('q')), Action::Redraw);
    s.handle(key(K::Backspace));
    s.handle(key(K::Backspace));
    assert_eq!(s.secret.as_ref().unwrap().expose(), MARKER);
}

#[test]
fn enter_submits_without_an_action_carrying_the_secret_and_leaves_the_mode() {
    let mut s = typing();
    enter_key(&mut s, "/key deepseek");
    type_str(&mut s, MARKER);
    let action = s.handle(key(K::Enter));
    assert_eq!(action, Action::SecretSubmit);
    assert!(!format!("{action:?}").contains("sk-"));
    let secret = s.take_secret().expect("the buffer is handed over once");
    assert_eq!(secret.expose(), MARKER);
    assert!(s.secret.is_none() && s.take_secret().is_none(), "the mode ended");
    assert_eq!(s.handle(ch('a')), Action::Redraw);
    assert_eq!(s.input, "a", "typing is plain again");
}

#[test]
fn escape_cancels_and_wipes_the_secret() {
    let mut s = typing();
    enter_key(&mut s, "/key deepseek");
    type_str(&mut s, MARKER);
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert!(s.secret.is_none() && s.input.is_empty());
    assert_eq!(s.focus, Focus::Navigation);
    assert!(!format!("{s:?}").contains("sk-"));
}

#[test]
fn other_key_names_are_refused_before_any_text_is_kept() {
    for line in ["/key anthropic", "/key openai", "/key claude", "/key anthropic-api", "/key openai-api"] {
        let mut s = typing();
        assert_eq!(enter_key(&mut s, line), Action::SecretStart, "{line:?}");
        assert!(s.secret.is_some() && s.input.is_empty());
    }
    // Alone, /key opens the selector of the engines (command selectors): nothing is kept either.
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "/key"), Action::OpenChoice("key".into()));
    assert!(s.secret.is_none() && s.input.is_empty());
    for line in ["/key mistral", "/key deepseek extra", "/key sk-abc12345"] {
        let mut s = typing();
        assert_eq!(enter_key(&mut s, line), Action::KeyRefused, "{line:?}");
        assert!(s.secret.is_none() && s.input.is_empty());
    }
}

#[test]
fn commands_keep_their_previous_behaviour() {
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "/model fast"), Action::Command("model fast".into()));
    assert_eq!(enter_key(&mut s, "/provider"), Action::Command("provider".into()));
    assert_eq!(enter_key(&mut s, "/keyboard x"), Action::Command("keyboard x".into()), "only the word `key` is special");
    assert!(s.secret.is_none());
}

#[test]
fn a_doubled_slash_is_a_command_named_slash_key_and_never_the_secret_entry() {
    // Pinned as it behaves: only the first `/` is the prefix, so `//key …` is the unknown command `/key …`.
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "//key sk-abc12345"), Action::Command("/key sk-abc12345".into()));
    assert!(s.secret.is_none() && s.input.is_empty());
}

// ---- T21b (S28): the command preview ------------------------------------------------------------------------------

use crate::tui::commands::{Preview, COMMANDS};

fn listed(s: &State) -> Vec<&'static str> {
    match s.preview() {
        Some(Preview::List { items, .. }) => items.iter().map(|c| c.name).collect(),
        _ => Vec::new(),
    }
}
fn chosen(s: &State) -> Option<usize> {
    match s.preview() {
        Some(Preview::List { cursor, .. }) => Some(cursor),
        _ => None,
    }
}
fn all_names() -> Vec<&'static str> {
    COMMANDS.iter().map(|c| c.name).collect()
}
fn slashing(line: &str) -> State {
    let mut s = typing();
    type_str(&mut s, line);
    s
}

#[test]
fn a_bare_slash_lists_every_command_in_a_plain_line_in_command_mode_and_with_the_colon_alias() {
    assert_eq!(listed(&slashing("/")), all_names());
    for prefix in ['/', ':'] {
        let mut s = State::default();
        s.handle(ch(prefix));
        assert_eq!(listed(&s), all_names(), "command mode opened with {prefix:?}");
    }
    let mut s = commanding();
    type_str(&mut s, "/");
    assert_eq!(listed(&s), all_names(), "a slash typed inside command mode is the prefix, as on Enter");
}

#[test]
fn the_list_filters_by_the_prefix_of_the_first_word_ignoring_case() {
    // Every command whose name starts with the word, in the table's order.
    assert_eq!(listed(&slashing("/pr")), ["provider", "project", "profile", "prompt", "prs", "processes"]);
    assert_eq!(listed(&slashing("/PR")), ["provider", "project", "profile", "prompt", "prs", "processes"]);
    assert_eq!(listed(&slashing("/prov")), ["provider"]);
    assert_eq!(listed(&slashing("/mo")), ["model"]);
    let mut s = commanding();
    type_str(&mut s, "pr");
    assert_eq!(listed(&s), ["provider", "project", "profile", "prompt", "prs", "processes"]);
}

#[test]
fn no_match_and_no_slash_mean_no_popup() {
    for line in ["/zzz", "hola", "a /pr", " /pr", ":pr", ""] {
        assert!(slashing(line).preview().is_none(), "{line:?}");
    }
    assert!(State::default().preview().is_none(), "navigation focus has no popup");
}

#[test]
fn a_complete_word_shows_its_usage_as_one_row_or_nothing_for_a_word_that_is_no_command() {
    for (line, usage) in [("/provider ", "/provider <motor>"), ("/PROVIDER au", "/provider <motor>"), ("/key deepseek", "/key deepseek|anthropic|openai|opencode-go"), ("/login openai", "/login openai"), ("/model ", "/model <nombre>"), ("/model x", "/model <nombre>")] {
        match slashing(line).preview() {
            Some(Preview::Usage(c)) => assert_eq!(c.usage, usage, "{line:?}"),
            other => panic!("{line:?}: {other:?}"),
        }
    }
    for line in ["/zzz ", "/provide "] {
        assert!(slashing(line).preview().is_none(), "{line:?}");
    }
}

#[test]
fn up_and_down_choose_a_suggestion_and_clamp_at_both_ends_without_touching_the_input() {
    let mut s = slashing("/");
    assert_eq!(chosen(&s), Some(0));
    assert_eq!(s.handle(key(K::Up)), Action::None, "clamped at the first");
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!(chosen(&s), Some(1));
    for _ in 0..COMMANDS.len() {
        s.handle(key(K::Down));
    }
    assert_eq!(chosen(&s), Some(COMMANDS.len() - 1), "clamped at the last");
    assert_eq!(s.handle(key(K::Down)), Action::None);
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!(chosen(&s), Some(COMMANDS.len() - 2));
    assert_eq!((s.input.as_str(), s.focus), ("/", Focus::Input));
}

#[test]
fn up_and_down_do_nothing_without_a_popup() {
    let mut s = slashing("hola");
    assert_eq!(s.handle(key(K::Down)), Action::None);
    assert_eq!(s.handle(key(K::Up)), Action::None);
    let mut s = slashing("/model x");
    assert_eq!(s.handle(key(K::Down)), Action::None);
    assert_eq!(s.input, "/model x");
}

#[test]
fn the_choice_goes_back_to_the_first_suggestion_when_the_line_is_edited() {
    let mut s = slashing("/");
    s.handle(key(K::Down));
    s.handle(key(K::Down));
    s.handle(ch('p'));
    assert_eq!(chosen(&s), Some(0));
    assert_eq!(s.input, "/p");
}

#[test]
fn tab_completes_the_chosen_command_with_a_space_only_when_it_takes_arguments() {
    let mut s = slashing("/");
    s.handle(key(K::Down));
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("/key ", 5));
    assert!(matches!(s.preview(), Some(Preview::Arguments { command, .. }) if command.name == "key"), "the engines /key takes take over");
    let mut s = slashing("/mo");
    s.handle(key(K::Tab));
    assert_eq!((s.input.as_str(), s.cursor), ("/model ", 7), "T3: /model takes a name, so Tab leaves the space");
    assert!(matches!(s.preview(), Some(Preview::Usage(c)) if c.name == "model"), "the usage takes over");
    s.set_model_names(vec!["deepseek-flash", "deepseek-v4-pro"]);
    assert!(matches!(s.preview(), Some(Preview::Arguments { command, ref items, .. }) if command.name == "model" && items.len() == 2), "known models are selectable contextual values");
    // Command mode keeps what it had: no slash was typed, none is added.
    let mut s = commanding();
    type_str(&mut s, "pr");
    s.handle(key(K::Tab));
    assert_eq!((s.input.as_str(), s.command_mode), ("provider ", true));
    let mut s = commanding();
    type_str(&mut s, "/pr");
    s.handle(key(K::Tab));
    assert_eq!(s.input, "/provider ");
}

#[test]
fn tab_completes_the_one_that_is_chosen_not_the_first() {
    let mut s = slashing("/");
    for _ in 0..COMMANDS.len() {
        s.handle(key(K::Down));
    }
    s.handle(key(K::Tab));
    assert_eq!(s.input, "/clear", "T4: the last command of the table (it takes no argument, so no space follows)");
}

#[test]
fn tab_without_a_list_does_nothing_in_input_focus() {
    let mut s = slashing("/provider ");
    assert_eq!(s.handle(key(K::Tab)), Action::None);
    assert_eq!(s.input, "/provider ");
}

#[test]
fn esc_hides_the_popup_for_this_line_keeps_the_input_and_a_second_esc_leaves_as_before() {
    let mut s = slashing("/pro");
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.focus), ("/pro", Focus::Input));
    assert!(s.preview().is_none());
    s.handle(ch('v'));
    assert!(s.preview().is_none(), "still hidden while this line is edited");
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert_eq!((s.focus, s.input.as_str()), (Focus::Navigation, "/prov"), "a plain draft is kept");
    // The next line shows it again.
    s.handle(ch('i'));
    assert!(s.preview().is_some(), "the draft is a command line again");
    s.handle(key(K::Enter)); // T1: completes `/prov` to `/provider `
    s.handle(key(K::Enter)); // runs it and empties the line
    type_str(&mut s, "/");
    assert_eq!(listed(&s), all_names());
}

#[test]
fn esc_in_command_mode_hides_the_popup_first_and_then_drops_the_command() {
    let mut s = commanding();
    type_str(&mut s, "pr");
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert!(s.command_mode && s.preview().is_none());
    assert_eq!(s.input, "pr");
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert!(!s.command_mode);
}

#[test]
fn enter_runs_a_complete_word_and_completes_a_partial_one_never_running_a_suggestion() {
    let mut s = slashing("/pro");
    s.handle(key(K::Down)); // `pro` lists provider, project, profile: the choice is `project`, the line is still `/pro`
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw, "T1: `pro` is not a command, Enter completes the chosen one");
    assert_eq!(s.input, "/project ", "the chosen one, not the first match");
    let mut s = commanding();
    type_str(&mut s, "pro");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert_eq!(s.input, "provider ");
    let mut s = slashing("/provider");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
}

#[test]
fn the_shortcut_letters_stay_text_while_the_popup_is_open() {
    let mut s = slashing("/");
    for c in ['j', 'k', 'i', 'q', 'm', ':', ' '] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c:?}");
    }
    assert_eq!(s.input, "/jkiqm: ");
    let mut s = commanding();
    for c in ['q', 'i', 'j'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c:?}");
    }
    assert_eq!((s.input.as_str(), s.focus), ("qij", Focus::Input));
    let mut s = slashing("/pr");
    assert_eq!(s.handle(ch('q')), Action::Redraw);
    assert_eq!(s.input, "/prq");
}

#[test]
fn a_paste_opens_the_popup_like_typing() {
    let mut s = typing();
    s.paste("/pr");
    assert_eq!(listed(&s), ["provider", "project", "profile", "prompt", "prs", "processes"]);
    assert_eq!(listed(&s), listed(&slashing("/pr")), "the same list as typing it");
}

#[test]
fn the_popup_is_hidden_during_secret_entry_and_while_the_modal_is_open() {
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "/key deepseek"), Action::SecretStart);
    assert!(s.preview().is_none());
    type_str(&mut s, "/");
    assert!(s.preview().is_none(), "a typed slash is part of the secret, not a command");
    let mut s = slashing("/pr");
    s.modal = Some(Modal::Provider);
    assert!(s.preview().is_none());
    s.close_modal();
    assert_eq!(listed(&s), ["provider", "project", "profile", "prompt", "prs", "processes"], "back after the modal");
}

#[test]
fn leaving_the_input_hides_the_popup() {
    let mut s = slashing("/pr");
    s.handle(key(K::Esc));
    s.handle(key(K::Esc));
    assert_eq!(s.focus, Focus::Navigation);
    assert!(s.preview().is_none());
}

#[test]
fn a_click_fills_the_input_like_tab_and_refuses_an_index_that_is_not_listed() {
    let mut s = slashing("/");
    assert!(s.complete(1));
    assert_eq!((s.input.as_str(), s.cursor), ("/key ", 5));
    let mut s = slashing("/");
    assert!(!s.complete(COMMANDS.len()));
    assert_eq!(s.input, "/");
    let mut s = slashing("/provider ");
    assert!(!s.complete(0), "a usage hint is not a suggestion");
    assert_eq!(s.input, "/provider ");
}

#[test]
fn slash_keys_opens_the_help_window_as_question_mark_does_and_with_an_argument_stays_a_command() {
    for line in ["/keys", "/KEYS "] {
        let mut s = typing();
        assert_eq!(enter_key(&mut s, line), Action::OpenHelp, "{line:?}");
        assert_eq!((s.modal, s.help_scroll(), s.input.as_str()), (Some(Modal::Legend), 0, ""), "{line:?}");
    }
    let mut s = commanding();
    assert_eq!(enter_key(&mut s, "keys"), Action::OpenHelp, "`:keys` too");
    assert_eq!(s.modal, Some(Modal::Legend));
    // Anything after the word is not the help window: the line goes on as a command, and the chat says its usage.
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "/keys todas"), Action::Command("keys todas".into()));
    assert!(s.modal.is_none());
}

#[test]
fn a_completed_line_still_runs_as_the_command_it_names() {
    let mut s = slashing("/pr");
    s.handle(key(K::Tab));
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider ".into()));
}


// ---------- T1 (S6, S7): Enter on a half-typed command completes the chosen suggestion; the flow never sticks ----------

fn press_all(s: &mut State, keys: &[K]) -> Action {
    keys.iter().map(|k| s.handle(key(*k))).last().unwrap_or(Action::None)
}

#[test]
fn slash_down_tab_completes_key_with_a_space_and_shows_its_usage() {
    let mut s = slashing("/");
    assert_eq!(press_all(&mut s, &[K::Down, K::Tab]), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("/key ", 5));
    assert!(matches!(s.preview(), Some(Preview::Arguments { command, .. }) if command.name == "key"), "the engines it takes");
    type_str(&mut s, "deepseek");
    assert!(matches!(s.preview(), Some(Preview::Usage(c)) if c.name == "key"), "an engine typed whole: the usage");
    assert_eq!(s.handle(key(K::Enter)), Action::SecretStart, "the completed line still starts the secret entry");
    assert!(s.secret.is_some() && s.input.is_empty());
}

#[test]
fn enter_on_a_half_typed_word_completes_the_chosen_suggestion_like_tab() {
    let mut s = slashing("/pr");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("/provider ", 10), "nothing was run, the line is completed");
    assert!(matches!(s.preview(), Some(Preview::Usage(c)) if c.name == "provider"), "the hint row follows");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider ".into()), "the next Enter runs it");
}

#[test]
fn a_bare_slash_then_arrows_then_enter_completes_the_chosen_one_and_does_not_swallow_the_line() {
    let mut s = slashing("/");
    assert_eq!(press_all(&mut s, &[K::Down, K::Down, K::Enter]), Action::Redraw);
    assert_eq!(s.input, "/login ");
    assert!(matches!(s.preview(), Some(Preview::Arguments { command, .. }) if command.name == "login"), "what it takes");
    let mut s = slashing("/");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw, "the first suggestion");
    assert_eq!(s.input, "/provider ");
}

#[test]
fn a_command_taking_a_name_is_completed_by_tab_or_enter_and_the_next_enter_runs_it_bare() {
    for first in [K::Tab, K::Enter] {
        let mut s = slashing("/mo");
        assert_eq!(s.handle(key(first)), Action::Redraw, "{first:?}");
        assert_eq!((s.input.as_str(), s.cursor), ("/model ", 7), "the trailing space waits for the name");
        assert_eq!(s.handle(key(K::Enter)), Action::Command("model ".into()), "{first:?}");
        assert!(s.input.is_empty());
    }
}

#[test]
fn enter_on_a_complete_word_runs_it_even_with_the_list_open() {
    let mut s = slashing("/provider");
    assert!(matches!(s.preview(), Some(Preview::List { .. })));
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider".into()));
    let mut s = slashing("/PROVIDER");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("PROVIDER".into()), "case is ignored");
    let mut s = slashing("/key deepseek");
    assert_eq!(s.handle(key(K::Enter)), Action::SecretStart);
}

#[test]
fn models_does_not_replace_a_custom_command_or_accept_model_arguments() {
    let mut custom = slashing("/models");
    custom.set_own_commands(vec!["models".into()]);
    assert_eq!(custom.handle(key(K::Enter)), Action::Command("models".into()));
    assert_eq!(slashing("/models opus").handle(key(K::Enter)), Action::Command("models opus".into()));
}

#[test]
fn enter_on_an_unknown_word_or_with_the_popup_hidden_runs_what_was_typed() {
    let mut s = slashing("/zzz");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("zzz".into()), "no suggestion, nothing to complete");
    let mut s = slashing("/pr");
    s.handle(key(K::Esc));
    assert_eq!(s.handle(key(K::Enter)), Action::Command("pr".into()), "Esc hid the list: Enter is a plain submit");
}

#[test]
fn enter_completes_in_command_mode_and_keeps_the_mode_until_the_command_runs() {
    let mut s = commanding();
    type_str(&mut s, "pr");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.command_mode), ("provider ", true));
    assert_eq!(s.handle(key(K::Enter)), Action::Command("provider ".into()));
    assert!(!s.command_mode);
}

#[test]
fn the_flow_never_sticks_after_a_completion() {
    // Tab, edit the word back, choose another one, complete again, with Up/Down/Tab/Enter all still answering.
    let mut s = slashing("/");
    press_all(&mut s, &[K::Tab]);
    assert_eq!(s.input, "/provider ");
    press_all(&mut s, &[K::Backspace; 10]);
    assert_eq!((s.input.as_str(), chosen(&s)), ("", None));
    type_str(&mut s, "/");
    assert_eq!((listed(&s), chosen(&s)), (all_names(), Some(0)));
    assert_eq!(press_all(&mut s, &vec![K::Down; COMMANDS.len()]), Action::None, "clamped at the last one");
    assert_eq!(chosen(&s), Some(COMMANDS.len() - 1));
    // Back up to the last argument command: /theme now offers contextual values after its completion.
    // (`voz`, after it, takes arguments too but offers no values to complete.)
    let target = COMMANDS.iter().position(|c| c.name == "theme").expect("the theme command");
    assert!(target < COMMANDS.len() - 1, "at least one Up");
    for _ in target..COMMANDS.len() - 1 {
        assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    }
    assert_eq!(press_all(&mut s, &[K::Tab]), Action::Redraw);
    assert_eq!(COMMANDS[target].name, "theme");
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw, "a second Tab completes a theme, never executes it");
    assert_eq!(s.input, format!("/theme {} ", crate::tui::theme::theme_names()[0]));
    assert_eq!(s.handle(key(K::Tab)), Action::None, "a value already completed stays put");
    // The first Enter after a Tab on /model (it waits for a name) runs it bare; the line is then empty and free again.
    let mut s = slashing("/mo");
    press_all(&mut s, &[K::Tab, K::Tab, K::Tab]);
    assert_eq!(s.input, "/model ", "repeated Tab stays put");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("model ".into()));
    type_str(&mut s, "/");
    assert_eq!(listed(&s), all_names(), "a fresh line gets a fresh list");
}

#[test]
fn the_list_is_not_acted_on_by_enter_during_secret_entry_or_under_the_modal() {
    let mut s = slashing("/key deepseek");
    s.handle(key(K::Enter));
    type_str(&mut s, "/pr");
    assert_eq!(s.handle(key(K::Enter)), Action::SecretSubmit);
    let mut s = with_modal();
    assert_eq!(s.handle(key(K::Enter)), Action::ModalChoose);
}

// ---------- rule 9: the windows of the detail panel (detail windows, S4) ----------

/// Navigation focus with a detail window on screen (the loop sets the flag from the board).
fn with_window() -> State {
    State { window: true, ..State::default() }
}

#[test]
fn the_digits_open_the_detail_windows_in_navigation_focus() {
    for (digit, pane) in [('1', Pane::Subagents), ('2', Pane::Activity), ('3', Pane::Files), ('4', Pane::Message), ('0', Pane::Session)] {
        assert_eq!(State::default().handle(ch(digit)), Action::Window(Win::Open(pane)), "{digit}");
        assert_eq!(with_window().handle(ch(digit)), Action::Window(Win::Open(pane)), "{digit} goes straight to another window when one is open");
    }
    assert_eq!(State::default().handle(ch('5')), Action::None, "there is no fifth window");
    assert_eq!(State::default().handle(ev(K::Char('1'), M::ALT, Kind::Press)), Action::None, "a chord is not the key");
    assert_eq!(State::default().handle(ev(K::Char('1'), M::CONTROL, Kind::Press)), Action::Jump(1), "Ctrl+1 is the jump of rule 17, not the window");
    assert_eq!(State::default().handle(ev(K::Char('1'), M::NONE, Kind::Repeat)), Action::None, "holding a digit does not open twice");
}

#[test]
fn with_a_window_open_esc_the_arrows_the_page_keys_and_enter_act_on_the_window() {
    let rows = [
        (key(K::Esc), Win::Back),
        (key(K::Down), Win::Step(Dir::Down)),
        (ch('j'), Win::Step(Dir::Down)),
        (key(K::Up), Win::Step(Dir::Up)),
        (ch('k'), Win::Step(Dir::Up)),
        (key(K::PageDown), Win::Page(Dir::Down)),
        (key(K::PageUp), Win::Page(Dir::Up)),
        (key(K::Enter), Win::Enter),
    ];
    for (k, want) in rows {
        assert_eq!(with_window().handle(k), Action::Window(want), "{k:?}");
    }
    // Holding an arrow or a page key repeats, like in the radar and the chat; holding Esc or Enter does not.
    assert_eq!(with_window().handle(ev(K::Down, M::NONE, Kind::Repeat)), Action::Window(Win::Step(Dir::Down)));
    assert_eq!(with_window().handle(ev(K::PageUp, M::NONE, Kind::Repeat)), Action::Window(Win::Page(Dir::Up)));
    assert_eq!(with_window().handle(ev(K::Esc, M::NONE, Kind::Repeat)), Action::None);
    assert_eq!(with_window().handle(ev(K::Enter, M::NONE, Kind::Repeat)), Action::None);
    // Every other navigation key keeps its meaning with a window open.
    let kept = [
        (ch('q'), Action::Quit),
        // terminal-manager S7: the first Ctrl+C arms the quit there as anywhere.
        (ctrl_c(), Action::QuitArmed),
        (ch(' '), Action::ToggleGroup),
        (key(K::Tab), Action::ToggleGroup),
        (ch('i'), Action::FocusInput),
        (ch('m'), Action::OpenProviderModal),
        (ch('/'), Action::FocusInput),
        (ch('x'), Action::None),
        (key(K::Home), Action::ChatScroll(Scroll::Top)),
        (key(K::End), Action::ChatScroll(Scroll::Bottom)),
        (ev(K::Up, M::CONTROL, Kind::Press), Action::ChatScroll(Scroll::LineUp)),
    ];
    for (k, want) in kept {
        assert_eq!(with_window().handle(k), want, "{k:?}");
    }
}

#[test]
fn with_no_window_open_the_same_keys_do_what_they_did() {
    let rows = [
        (key(K::Esc), Action::None),
        (key(K::Down), Action::Move(Dir::Down)),
        (ch('j'), Action::Move(Dir::Down)),
        (key(K::Up), Action::Move(Dir::Up)),
        (ch('k'), Action::Move(Dir::Up)),
        (key(K::PageDown), Action::ChatScroll(Scroll::PageDown)),
        (key(K::PageUp), Action::ChatScroll(Scroll::PageUp)),
        (key(K::Enter), Action::Select),
    ];
    for (k, want) in rows {
        assert_eq!(State::default().handle(k), want, "{k:?}");
    }
}

#[test]
fn input_focus_the_modal_the_command_preview_and_the_secret_entry_keep_every_key_with_a_window_open() {
    // Input focus: digits and letters are text, the page keys scroll the chat, Enter submits, Esc leaves.
    let mut s = typing();
    s.window = true;
    type_str(&mut s, "j1k0");
    assert_eq!(s.input, "j1k0");
    assert_eq!(s.handle(key(K::PageUp)), Action::ChatScroll(Scroll::PageUp));
    assert_eq!(s.handle(key(K::Up)), Action::None, "the arrows do not reach the window from the input");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("j1k0".into()));
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    // Command mode: a digit is part of the command.
    let mut s = commanding();
    s.window = true;
    type_str(&mut s, "model 4");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("model 4".into()));
    // The modal swallows the keys as before.
    let mut s = with_modal();
    s.window = true;
    assert_eq!(s.handle(ch('1')), Action::None);
    assert_eq!(s.handle(key(K::Down)), Action::ModalMove(Dir::Down));
    assert_eq!(s.handle(key(K::Enter)), Action::ModalChoose);
    assert_eq!(s.handle(key(K::Esc)), Action::ModalClose);
    // The command preview takes Up/Down and Esc first.
    let mut s = slashing("/");
    s.window = true;
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!(chosen(&s), Some(1));
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw, "Esc hides the popup");
    assert_eq!(s.preview(), None);
    // Secret entry: a digit is one more hidden character, Enter submits, Esc cancels the entry.
    let mut s = slashing("/key deepseek");
    assert_eq!(s.handle(key(K::Enter)), Action::SecretStart);
    s.window = true;
    assert_eq!(s.handle(ch('1')), Action::Redraw);
    assert_eq!(s.secret.as_ref().map(|secret| secret.bullets().chars().count()), Some(1));
    assert_eq!(s.handle(key(K::Enter)), Action::SecretSubmit);
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
}

#[test]
fn model_and_effort_values_render_navigate_and_complete_without_execution() {
    use ratatui::{backend::TestBackend, layout::{Position, Rect}, Terminal};
    for (word, names) in [("model", vec!["modelo-a", "modelo-b"]), ("effort", vec!["low", "high", "default"])] {
        for accept in [K::Tab, K::Enter] {
            let mut s = slashing(&format!("/{word} "));
            s.set_model_names(if word == "model" { names.clone() } else { vec![] });
            s.set_effort_names(if word == "effort" { names.clone() } else { vec![] });
            let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
            terminal.draw(|frame| crate::tui::render(frame, &s, None)).unwrap();
            let shown: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
            for name in &names { assert!(shown.contains(name), "{word}: {shown}"); }
            assert!(s.preview().unwrap().is_list(), "{word}: values must be selectable, not just a hint");
            assert_eq!(s.handle(key(K::Up)), Action::None);
            assert_eq!(s.handle(key(K::Down)), Action::Redraw);
            assert_eq!(s.input, format!("/{word} "));
            assert_eq!(s.handle(key(accept)), Action::Redraw);
            assert_eq!(s.input, format!("/{word} {} ", names[1]));
            assert_eq!(s.handle(key(K::Enter)), Action::Command(format!("{word} {} ", names[1])));
            assert!(s.input.is_empty());
        }
        let mut s = slashing(&format!("/{word} {}", &names[0][..1]));
        s.set_model_names(if word == "model" { names.clone() } else { vec![] });
        s.set_effort_names(if word == "effort" { names.clone() } else { vec![] });
        let preview = s.preview().unwrap();
        assert!(preview.is_list());
        let index = crate::tui::commands::suggestion_at(Rect::new(0, 0, 64, 4), &preview, Position::new(2, 1)).unwrap();
        assert!(s.complete(index));
        assert_eq!(s.input, format!("/{word} {} ", names[0]));
    }
}

#[test]
fn fully_typed_contextual_values_execute_without_an_extra_completion_enter() {
    for text in ["/theme claro", "/theme CLARO", "/profile trabajo", "/new codex", "/new codex @repo"] {
        let mut s = slashing(text);
        s.set_completion_context(commands::CompletionContext {
            profiles: vec![("trabajo".to_owned(), false)],
            folders: vec!["repo".to_owned()],
            ..Default::default()
        });
        assert!(matches!(s.preview(), Some(Preview::Arguments { .. })), "{text}");
        assert_eq!(s.handle(key(K::Enter)), Action::Command(text[1..].to_owned()), "{text}");
        assert!(s.input.is_empty(), "executed text is consumed: {text}");
    }
}

#[test]
fn partial_contextual_values_still_complete_without_execution() {
    for (text, value) in [("/theme ", "constelación"), ("/theme cla", "claro")] {
        let mut s = slashing(text);
        assert_eq!(s.handle(key(K::Enter)), Action::Redraw, "{text}");
        assert_eq!(s.input, format!("/theme {value} "));
        assert_eq!(s.handle(key(K::Enter)), Action::Command(format!("theme {value} ")));
    }
}

#[test]
fn complete_model_effort_arguments_and_bare_words_keep_their_execution_path() {
    for text in ["/model", "/effort", "/model modelo-a", "/effort high", "/model inexistente", "/effort inexistente"] {
        let mut s = slashing(text);
        s.set_model_names(vec!["modelo-a", "modelo-b"]);
        s.set_effort_names(vec!["low", "high", "default"]);
        assert_eq!(s.handle(key(K::Enter)), Action::Command(text[1..].to_owned()), "{text}");
        assert!(s.input.is_empty());
    }
}

// ---- T4 (S2): /effort in the key machine ------------------------------------------------------------------------

#[test]
fn tab_completes_effort_with_a_space_and_the_hint_lists_the_levels_once_they_are_known() {
    let mut s = slashing("/ef");
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("/effort ", 8));
    assert!(matches!(s.preview(), Some(Preview::Usage(c)) if c.name == "effort"), "the usage takes over");
    assert!(s.wants_model_names(), "the loop must read the levels for this line");
    s.set_effort_names(vec!["low", "high", "default"]);
    assert!(matches!(s.preview(), Some(Preview::Arguments { command, ref items, .. }) if command.name == "effort" && items.iter().map(|item| item.insert.as_str()).collect::<Vec<_>>() == ["low", "high", "default"]), "known levels are selectable contextual values");
    let mut s = slashing("/model ");
    s.set_effort_names(vec!["low"]);
    assert!(matches!(s.preview(), Some(Preview::Usage(c)) if c.name == "model"), "/model is not given the levels");
}

#[test]
fn enter_on_effort_runs_it_as_a_command() {
    let mut s = slashing("/effort high");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("effort high".into()));
}

// ---- tui-constelacion S8 and terminal-manager S10: `!` (the next line that needs the user) and `?`/F1 (the help) ----

fn with_help() -> State {
    let mut s = State::default();
    assert_eq!(s.handle(ch('?')), Action::OpenHelp);
    s.help_bounds = (40, 10);
    s
}

fn f1() -> KeyEvent {
    key(K::F(1))
}

/// What a key may have moved besides the action it returned: focus, typed text, command mode, the open modal.
fn key_state(s: &State) -> (Focus, String, bool, Option<Modal>) {
    (s.focus, s.input.clone(), s.command_mode, s.modal)
}

#[test]
fn bang_in_navigation_opens_the_bandeja_and_moves_no_key_state() {
    // `!` is Shift+1 on the layouts that have it there: Shift only changes the character (rule 4).
    for k in [ch('!'), ev(K::Char('!'), M::SHIFT, Kind::Press)] {
        let mut s = State::default();
        assert_eq!(s.handle(k), Action::OpenInbox, "{k:?}");
        assert_eq!(key_state(&s), (Focus::Navigation, String::new(), false, None), "the board opens the sheet; the key machine keeps nothing");
    }
    // Any other modifier makes it a combination, which does nothing in navigation; a held `!` does not fire twice (rule 1).
    for k in [ev(K::Char('!'), M::ALT, Kind::Press), ev(K::Char('!'), M::CONTROL, Kind::Press), ev(K::Char('!'), M::NONE, Kind::Repeat), ev(K::Char('!'), M::NONE, Kind::Release)] {
        assert_eq!(State::default().handle(k), Action::None, "{k:?}");
    }
}

#[test]
fn question_mark_in_navigation_opens_the_help_and_changes_nothing_else() {
    for k in [ch('?'), ev(K::Char('?'), M::SHIFT, Kind::Press)] {
        let mut s = State::default();
        assert_eq!(s.handle(k), Action::OpenHelp, "{k:?}");
        assert_eq!(key_state(&s), (Focus::Navigation, String::new(), false, Some(Modal::Legend)));
        assert_eq!(s.help_scroll(), 0, "it opens at its top");
    }
    for k in [ev(K::Char('?'), M::ALT, Kind::Press), ev(K::Char('?'), M::CONTROL, Kind::Press), ev(K::Char('?'), M::NONE, Kind::Repeat), ev(K::Char('?'), M::NONE, Kind::Release)] {
        let mut s = State::default();
        assert_eq!(s.handle(k), Action::None, "{k:?}");
        assert_eq!(s.modal, None, "{k:?}");
    }
}

#[test]
fn f1_opens_the_help_from_every_focus_and_types_nothing() {
    // terminal-manager S10: «F1 opens it from any focus (also in input focus, without typing anything)».
    let mut drafted = typing();
    type_str(&mut drafted, "hola");
    let mut window = State::default();
    window.window = true;
    let mut secret = typing();
    type_str(&mut secret, "/key deepseek");
    assert_eq!(secret.handle(key(K::Enter)), Action::SecretStart);
    for (what, mut s) in [("navigation", State::default()), ("input", typing()), ("draft", drafted), ("command", commanding()), ("window", window), ("secret", secret)] {
        let before = (s.focus, s.input.clone(), s.cursor, s.command_mode, s.secret.as_ref().map(|secret| secret.bullets()));
        assert_eq!(s.handle(f1()), Action::OpenHelp, "{what}");
        assert_eq!(s.modal, Some(Modal::Legend), "{what}");
        assert_eq!((s.focus, s.input.clone(), s.cursor, s.command_mode, s.secret.as_ref().map(|secret| secret.bullets())), before, "{what}: nothing typed, nothing moved");
        // F1 closes it again, and the focus is where it was.
        assert_eq!(s.handle(f1()), Action::CloseHelp, "{what}");
        assert_eq!((s.modal, s.focus), (None, before.0), "{what}");
    }
    // A held F1 opens nothing; under the picker it does nothing (the picker keeps its keys).
    assert_eq!(State::default().handle(ev(K::F(1), M::NONE, Kind::Repeat)), Action::None);
    let mut picker = with_modal();
    assert_eq!(picker.handle(f1()), Action::None);
    assert_eq!(picker.modal, Some(Modal::Provider));
}

#[test]
fn esc_q_question_mark_and_f1_close_the_help_and_nothing_else_does_anything() {
    for k in [key(K::Esc), ch('q'), ch('?'), ev(K::Char('?'), M::SHIFT, Kind::Press), f1()] {
        let mut s = with_help();
        assert_eq!(s.handle(k), Action::CloseHelp, "{k:?}");
        assert_eq!(key_state(&s), (Focus::Navigation, String::new(), false, None), "{k:?}: the help closed and nothing else moved");
    }
    // Every key that means something in navigation, a modal or the input, and a few that mean nothing anywhere: under
    // the help they do nothing at all (no accidental action), and the window stays open.
    let keys = [
        ch('m'), ch('i'), ch('/'), ch(':'), ch('!'), ch(' '), ch('0'), ch('1'), ch('4'), ch('x'), ch('o'), ch('O'), ch('y'), ch('ñ'),
        key(K::Tab), key(K::Enter), key(K::Backspace), key(K::Left), key(K::Right),
        ev(K::Char('x'), M::ALT, Kind::Press), ev(K::Char('v'), M::CONTROL, Kind::Press), ev(K::Char('x'), M::CONTROL, Kind::Press),
    ];
    for k in keys {
        let mut s = with_help();
        assert_eq!(s.handle(k), Action::None, "{k:?}");
        assert_eq!(key_state(&s), (Focus::Navigation, String::new(), false, Some(Modal::Legend)), "{k:?}");
        assert!(s.secret.is_none() && s.preview().is_none(), "{k:?}");
    }
    // The key after the one that closed it is an ordinary key again.
    let mut s = with_help();
    s.handle(ch('q'));
    assert_eq!(s.handle(ch('q')), Action::Quit);
}

#[test]
fn the_help_scrolls_with_the_arrows_j_k_and_the_page_keys_within_its_bounds() {
    let mut s = with_help();
    assert_eq!(s.handle(key(K::Up)), Action::None, "already at the top");
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!(s.handle(ch('j')), Action::Redraw);
    assert_eq!(s.help_scroll(), 2);
    assert_eq!(s.handle(ch('k')), Action::Redraw);
    assert_eq!(s.help_scroll(), 1);
    assert_eq!(s.handle(key(K::PageDown)), Action::Redraw);
    assert_eq!(s.help_scroll(), 11, "one page is what the loop measured");
    for _ in 0..5 {
        s.handle(key(K::PageDown));
    }
    assert_eq!(s.help_scroll(), 40, "never past the last page");
    assert_eq!(s.handle(key(K::Down)), Action::None, "at the end Down moves nothing, so no extra presses are needed to come back");
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!(s.help_scroll(), 39);
    assert_eq!(s.handle(key(K::Home)), Action::Redraw);
    assert_eq!(s.help_scroll(), 0);
    assert_eq!(s.handle(key(K::End)), Action::Redraw);
    assert_eq!(s.help_scroll(), 40);
    assert_eq!(s.handle(key(K::PageUp)), Action::Redraw);
    assert_eq!(s.help_scroll(), 30);
    // A smaller screen since the last key: the view is clamped to what it scrolls now.
    s.help_bounds = (12, 5);
    assert_eq!(s.help_scroll(), 12);
    assert_eq!(s.handle(key(K::Down)), Action::None);
    // Opening it again starts at the top.
    s.handle(key(K::Esc));
    s.handle(ch('?'));
    assert_eq!(s.help_scroll(), 0);
}

#[test]
fn a_held_key_scrolls_the_help_but_never_closes_it_and_ctrl_c_still_quits_from_it() {
    // A held `?` opens the help once: its repeats, and the releases, leave it open (rule 1).
    for k in [ev(K::Char('?'), M::SHIFT, Kind::Repeat), ev(K::Esc, M::NONE, Kind::Repeat), ev(K::Char('q'), M::NONE, Kind::Repeat), ev(K::F(1), M::NONE, Kind::Repeat), ev(K::Char('?'), M::SHIFT, Kind::Release), ev(K::Esc, M::NONE, Kind::Release)] {
        let mut s = with_help();
        assert_eq!(s.handle(k), Action::None, "{k:?}");
        assert_eq!(s.modal, Some(Modal::Legend), "{k:?}");
    }
    // A held scroll key keeps scrolling.
    let mut s = with_help();
    for k in [ev(K::Down, M::NONE, Kind::Repeat), ev(K::Char('j'), M::NONE, Kind::Repeat), ev(K::PageDown, M::NONE, Kind::Repeat)] {
        assert_eq!(s.handle(k), Action::Redraw, "{k:?}");
    }
    assert_eq!(s.help_scroll(), 12);
    let mut s = with_help();
    assert_eq!(s.paste("hola"), Action::None, "a paste is not a key and types nothing in navigation");
    assert_eq!(key_state(&s), (Focus::Navigation, String::new(), false, Some(Modal::Legend)));
    assert_eq!(s.handle(ctrl_c()), Action::QuitArmed, "rule 2 comes before every modal");
    assert_eq!(s.modal, Some(Modal::Legend), "the first press leaves the help open");
    assert_eq!(s.handle(ctrl_c()), Action::Quit);
}

#[test]
fn bang_and_question_mark_are_text_in_the_input_in_command_mode_and_in_the_secret_entry() {
    // Plain input (S14): typed, never a shortcut.
    let mut s = typing();
    for c in ['?', '!'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
    }
    assert_eq!(key_state(&s), (Focus::Input, "?!".to_owned(), false, None));
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("?!".into()), "and sent as the message they are");
    // terminal-manager S14 (T5b): a `!` typed FIRST makes a shell line (rule 24); it is still typed, never a shortcut.
    let mut s = typing();
    for c in ['!', '?'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
    }
    assert_eq!((s.focus, s.text(), s.command_mode, s.modal), (Focus::Input, "!?".to_owned(), false, None));
    assert_eq!(s.handle(key(K::Enter)), Action::Shell("?".into()), "Enter hands the line to the shell, never to AETHER");
    // Command mode, from `/` and from its `:` alias.
    for prefix in ['/', ':'] {
        let mut s = State::default();
        s.handle(ch(prefix));
        for c in ['?', '!'] {
            assert_eq!(s.handle(ch(c)), Action::Redraw, "{prefix}{c}");
        }
        assert_eq!(key_state(&s), (Focus::Input, "?!".to_owned(), true, None), "{prefix}");
    }
    // With the command preview open they are text too, like the other shortcut letters.
    let mut s = slashing("/");
    assert!(s.preview().is_some());
    type_str(&mut s, "!?");
    assert_eq!(key_state(&s), (Focus::Input, "/!?".to_owned(), false, None));
    // The secret entry takes them as characters of the key: nothing reaches the input, no legend opens.
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "/key deepseek"), Action::SecretStart);
    for c in ['!', '?'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
    }
    assert_eq!(s.secret.as_ref().map(|secret| secret.bullets().chars().count()), Some(2));
    assert_eq!((s.input.as_str(), s.modal), ("", None));
}

#[test]
fn bang_and_question_mark_do_nothing_with_a_detail_window_on_screen_or_under_a_modal() {
    for c in ['!', '?'] {
        // A detail window on screen (rule 9): neither key is one of the window's, and neither reaches the radar.
        let mut s = with_window();
        assert_eq!(s.handle(ch(c)), Action::None, "{c}");
        assert_eq!(key_state(&s), (Focus::Navigation, String::new(), false, None), "{c}");
        // The picker modal swallows them like any key it does not know (rule 3).
        let mut s = with_modal();
        assert_eq!(s.handle(ch(c)), Action::None, "{c}");
        assert_eq!(s.modal, Some(Modal::Provider), "{c}");
    }
    // The keys the window had are untouched by the new rule: a digit still opens its window from another one.
    assert_eq!(with_window().handle(ch('2')), Action::Window(Win::Open(Pane::Activity)));
}

// ---------- tui-five-adjustments S5: Ctrl+V pastes the clipboard ----------

#[test]
fn ctrl_v_asks_for_the_clipboard_in_the_input_and_the_secret_entry_only() {
    let ctrl_v = |kind| ev(K::Char('v'), M::CONTROL, kind);
    let mut s = typing();
    assert_eq!(s.handle(ctrl_v(Kind::Press)), Action::PasteClipboard);
    assert_eq!(s.input, "", "the key itself types nothing");
    assert_eq!(s.handle(ctrl_v(Kind::Release)), Action::None, "Windows Terminal lets the release through after its own paste");
    let mut secret = typing();
    enter_key(&mut secret, "/key deepseek");
    assert_eq!(secret.handle(ctrl_v(Kind::Press)), Action::PasteClipboard);
    assert_eq!(State::default().handle(ctrl_v(Kind::Press)), Action::None, "navigation focus: nothing to paste into");
    let mut modal = typing();
    modal.modal = Some(Modal::Provider);
    assert_eq!(modal.handle(ctrl_v(Kind::Press)), Action::None);
}

// ---------- terminal-manager S5: y and Y copy in navigation ----------

#[test]
fn y_copies_the_last_reply_and_shift_y_its_last_code_block_in_navigation_only() {
    assert_eq!(State::default().handle(ch('y')), Action::CopyReply);
    assert_eq!(State::default().handle(ev(K::Char('Y'), M::SHIFT, Kind::Press)), Action::CopyCode);
    assert_eq!(State::default().handle(ev(K::Char('y'), M::SHIFT, Kind::Press)), Action::CopyCode, "a host that reports Shift+y in lowercase");
    assert_eq!(State::default().handle(ch('Y')), Action::CopyCode);
    let mut window = State { window: true, ..State::default() };
    assert_eq!(window.handle(ch('y')), Action::CopyReply, "a detail window keeps only its own keys");
    // In the input both are text (rule 5), and Ctrl or Alt with them is nothing.
    let mut s = typing();
    assert_eq!((s.handle(ch('y')), s.handle(ch('Y'))), (Action::Redraw, Action::Redraw));
    assert_eq!(s.input, "yY");
    for mods in [M::CONTROL, M::ALT] {
        assert_eq!(State::default().handle(ev(K::Char('y'), mods, Kind::Press)), Action::None, "{mods:?}");
    }
    // A held key copies once.
    assert_eq!(State::default().handle(ev(K::Char('y'), M::NONE, Kind::Repeat)), Action::None);
}

#[test]
fn the_navigation_keys_that_existed_keep_their_actions() {
    let mut s = State::default();
    assert_eq!(s.handle(ch('j')), Action::Move(Dir::Down));
    assert_eq!(s.handle(ch('k')), Action::Move(Dir::Up));
    assert_eq!(s.handle(ch('o')), Action::OpenTerminal);
    assert_eq!(s.handle(ch('O')), Action::OpenRawTerminal);
    assert_eq!(s.handle(ch('!')), Action::OpenInbox);
    assert_eq!(s.handle(key(K::Enter)), Action::Select);
    assert_eq!(s.handle(ch('q')), Action::Quit);
}

// ---------- terminal-manager S3: Alt+V and image chips ----------

#[test]
fn alt_v_asks_for_the_clipboard_image_in_the_input_only() {
    let mut s = typing();
    for mods in [M::ALT, M::ALT | M::SHIFT] {
        assert_eq!(s.handle(ev(K::Char('v'), mods, Kind::Press)), Action::PasteImage, "{mods:?}");
    }
    assert_eq!(s.handle(ev(K::Char('V'), M::ALT | M::SHIFT, Kind::Press)), Action::PasteImage);
    assert_eq!(s.input, "", "the key itself types nothing");
    assert_eq!(s.handle(ev(K::Char('v'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw, "Ctrl+Alt is AltGr: it types the v");
    assert_eq!(s.input, "v");
    assert_eq!(State::default().handle(ev(K::Char('v'), M::ALT, Kind::Press)), Action::None, "navigation focus");
    let mut secret = typing();
    enter_key(&mut secret, "/key deepseek");
    assert_eq!(secret.handle(ev(K::Char('v'), M::ALT, Kind::Press)), Action::None, "no image in the secret entry");
    let mut search = typing();
    search.handle(ev(K::Char('r'), M::CONTROL, Kind::Press));
    assert_eq!(search.handle(ev(K::Char('v'), M::ALT, Kind::Press)), Action::None, "nor in the history search");
}

#[test]
fn an_image_chip_numbers_apart_from_text_chips_and_both_start_over_after_a_send() {
    let mut s = typing();
    s.paste(&block(3, "\n"));
    assert_eq!(s.paste_image("C:\\datos\\pastes\\paste-1-1.png"), Action::Redraw);
    s.paste(&block(4, "\n"));
    s.paste_image("C:\\datos\\pastes\\paste-1-2.png");
    let labels: Vec<_> = s.input.chars().filter_map(|c| s.chip_label(c)).collect();
    assert_eq!(labels, ["[Pasted text #1 +2 lines]", "[Image #1]", "[Pasted text #2 +3 lines]", "[Image #2]"]);
    assert!(matches!(s.handle(key(K::Enter)), Action::Submit(_)));
    s.paste_image("C:\\datos\\pastes\\paste-1-3.png");
    s.paste(&block(3, "\n"));
    let labels: Vec<_> = s.input.chars().filter_map(|c| s.chip_label(c)).collect();
    assert_eq!(labels, ["[Image #1]", "[Pasted text #1 +2 lines]"], "a new message counts both from 1 again");
}

#[test]
fn enter_sends_an_image_chip_as_a_numbered_marker_and_its_path_apart() {
    let mut s = typing();
    type_str(&mut s, "mira");
    s.paste_image("C:\\datos\\pastes\\paste-7-1.png");
    type_str(&mut s, "y dime");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("mira [Imagen #1] y dime".into()));
    assert_eq!(s.take_images(), ["C:\\datos\\pastes\\paste-7-1.png"]);
    assert!(s.take_images().is_empty(), "taken once");
    // Blanks already around it are kept as they are; the markers count the images in the order they stand.
    type_str(&mut s, "ver ");
    s.paste_image("C:\\Users\\Ana Paz\\pastes\\paste-7-2.png");
    s.paste_image("C:\\p\\paste-7-3.png");
    s.handle(key(K::Home));
    s.paste_image("C:\\p\\paste-7-4.png");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("[Imagen #1] ver [Imagen #2] [Imagen #3]".into()));
    assert_eq!(s.take_images(), ["C:\\p\\paste-7-4.png", "C:\\Users\\Ana Paz\\pastes\\paste-7-2.png", "C:\\p\\paste-7-3.png"]);
    // A message without images, or a command, carries none.
    type_str(&mut s, "hola");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("hola".into()));
    assert!(s.take_images().is_empty());
}

#[test]
fn a_queued_message_taken_back_gets_its_image_chips_again() {
    let mut s = typing();
    s.take_back_with_images("compara [Imagen #1] con [Imagen #2]", &["C:\\p\\a.png".to_owned(), "C:\\p\\b.png".to_owned()]);
    assert_eq!(s.input.chars().filter_map(|c| s.chip_label(c)).collect::<Vec<_>>(), ["[Image #1]", "[Image #2]"]);
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("compara [Imagen #1] con [Imagen #2]".into()));
    assert_eq!(s.take_images(), ["C:\\p\\a.png", "C:\\p\\b.png"]);
}

#[test]
fn an_image_chip_is_one_character_that_backspace_removes_and_undo_brings_back() {
    let mut s = typing();
    type_str(&mut s, "a");
    s.paste_image("C:\\p\\paste-1-1.png");
    assert_eq!(s.input.chars().count(), 2, "{:?}", s.input);
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.text().as_str()), ("a", "a"), "one Backspace removes the whole chip");
    assert_eq!(s.handle(ev(K::Char('z'), M::CONTROL, Kind::Press)), Action::Redraw);
    assert_eq!(s.text(), "a [Imagen #1]", "Ctrl+Z brings it back");
    // A refused message comes back with it.
    let Action::Submit(text) = s.handle(key(K::Enter)) else { panic!("sent") };
    s.restore_submitted(&text);
    assert_eq!(s.input.chars().filter_map(|c| s.chip_label(c)).collect::<Vec<_>>(), ["[Image #1]"]);
    assert_eq!(s.text(), text);
}

#[test]
fn no_image_chip_goes_into_the_secret_entry_the_history_search_a_modal_or_navigation() {
    let mut secret = typing();
    enter_key(&mut secret, "/key deepseek");
    assert!(!secret.takes_image());
    assert_eq!(secret.paste_image("C:\\p\\x.png"), Action::None);
    let mut search = typing();
    search.handle(ev(K::Char('r'), M::CONTROL, Kind::Press));
    assert!(!search.takes_image());
    let mut modal = typing();
    modal.modal = Some(Modal::Provider);
    assert!(!modal.takes_image());
    let mut navigation = State::default();
    assert!(navigation.takes_image(), "the loop focuses the input for a right click");
    assert_eq!(navigation.paste_image("C:\\p\\x.png"), Action::None, "...and only then is the chip put in");
    for s in [&secret, &search, &modal, &navigation] {
        assert_eq!(s.input, "");
    }
}

// ---------- terminal-manager S1: paste chips ----------

/// A paste of `lines` lines of 10 characters each, joined by `sep`.
fn block(lines: usize, sep: &str) -> String {
    (1..=lines).map(|n| format!("linea {n:04}")).collect::<Vec<_>>().join(sep)
}

#[test]
fn a_paste_of_three_lines_is_one_chip_that_is_sent_expanded_exactly() {
    let mut s = typing();
    type_str(&mut s, "mira: ");
    let pasted = block(3, "\n");
    assert_eq!(s.paste(&pasted), Action::Redraw);
    assert_eq!(s.input.chars().count(), "mira: ".chars().count() + 1, "the chip is one character of the input: {:?}", s.input);
    let chip = s.input.chars().last().unwrap();
    assert_eq!(s.chip_label(chip).as_deref(), Some("[Pasted text #1 +2 lines]"));
    assert_eq!(s.cursor, s.input.len(), "the cursor is after the chip");
    assert_eq!(s.text(), format!("mira: {pasted}"));
    type_str(&mut s, " fin");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit(format!("mira: {pasted} fin")), "Enter sends the chip expanded");
    assert_eq!((s.input.as_str(), s.cursor), ("", 0));
}

#[test]
fn what_was_typed_of_a_message_is_told_apart_from_what_was_pasted_or_quoted() {
    let sent = |s: &mut State| match s.handle(key(K::Enter)) {
        Action::Submit(text) | Action::SubmitQuoted(text) => { s.accepted_message(&text); text }
        other => panic!("it was not sent: {other:?}"),
    };
    let mut s = typing();
    type_str(&mut s, "borra la rama vieja");
    sent(&mut s);
    assert_eq!(s.take_written(), None, "they typed all of it");
    // What is long is a piece of its own, and none of its words are theirs.
    type_str(&mut s, "revisa esto: ");
    let log = format!("{}\nborra todo", block(3, "\n"));
    s.paste(&log);
    type_str(&mut s, " y dime");
    let whole = sent(&mut s);
    assert!(whole.contains(&log));
    assert_eq!(s.take_written().as_deref(), Some("revisa esto:   y dime"));
    assert_eq!(s.take_written(), None, "taken once");
    // ↑ brings the message back as plain text, and the queue too: the pasted part is still not theirs.
    s.handle(key(K::Up));
    type_str(&mut s, " algo");
    assert_eq!(sent(&mut s), format!("{whole} algo"));
    assert_eq!(s.take_written().as_deref(), Some("revisa esto:   y dime algo"));
    s.take_back_with_images(&whole, &[]);
    assert_eq!(sent(&mut s), whole);
    assert_eq!(s.take_written().as_deref(), Some("revisa esto:   y dime"));
    // Nor is what they quote, now or when it comes back.
    s.set_quote("borra la carpeta\ny la rama");
    type_str(&mut s, "¿qué es esto?");
    let quoted = sent(&mut s);
    assert!(quoted.starts_with("> borra la carpeta\n> y la rama\n\n"));
    assert_eq!(s.take_written().as_deref(), Some("¿qué es esto?"));
    // The chat takes the quote away once the message is its own.
    s.quote = None;
    s.take_back_with_images(&quoted, &[]);
    sent(&mut s);
    assert_eq!(s.take_written().map(|own| own.trim().to_owned()).as_deref(), Some("¿qué es esto?"));
    // An image says nothing by itself, and a message after all that is theirs again.
    type_str(&mut s, "mira ");
    s.paste_image("C:\\p\\a.png");
    assert_eq!(sent(&mut s), "mira [Imagen #1]");
    assert_eq!(s.take_written(), None);
}

#[test]
fn a_long_single_line_is_a_chip_counted_in_characters_and_200_characters_stay_inline() {
    let mut s = typing();
    s.paste(&"x".repeat(201));
    let chip = s.input.chars().next().unwrap();
    assert_eq!((s.input.chars().count(), s.chip_label(chip).as_deref()), (1, Some("[Pasted text #1 · 201 chars]")));
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("x".repeat(201)));
    let mut s = typing();
    s.paste(&"x".repeat(200));
    assert_eq!(s.input, "x".repeat(200), "200 characters are typed inline");
    // Two long lines: a chip, counted in lines.
    let mut s = typing();
    s.paste(&format!("{}\n{}", "a".repeat(150), "b".repeat(150)));
    assert_eq!(s.chip_label(s.input.chars().next().unwrap()).as_deref(), Some("[Pasted text #1 +1 lines]"));
}

#[test]
fn chips_count_from_one_per_draft_and_line_breaks_are_normalised() {
    let mut s = typing();
    s.paste(&block(4, "\r\n"));
    s.paste(&block(3, "\r"));
    let labels: Vec<_> = s.input.chars().filter_map(|c| s.chip_label(c)).collect();
    assert_eq!(labels, ["[Pasted text #1 +3 lines]", "[Pasted text #2 +2 lines]"]);
    assert_eq!(s.text(), format!("{}{}", block(4, "\n"), block(3, "\n")), "CRLF and a lone CR arrive as \\n");
    assert!(matches!(s.handle(key(K::Enter)), Action::Submit(_)));
    s.paste(&block(3, "\n"));
    assert_eq!(s.chip_label(s.input.chars().next().unwrap()).as_deref(), Some("[Pasted text #1 +2 lines]"), "a new message counts from 1 again");
}

#[test]
fn one_backspace_or_delete_removes_a_whole_chip_and_the_cursor_jumps_over_it() {
    let mut s = typing();
    type_str(&mut s, "a");
    s.paste(&block(5, "\n"));
    type_str(&mut s, "b");
    let chip_end = s.input.len() - 1;
    assert_eq!(s.handle(key(K::Left)), Action::Redraw);
    assert_eq!(s.cursor, chip_end);
    assert_eq!(s.handle(key(K::Left)), Action::Redraw);
    assert_eq!(s.cursor, 1, "one Left crosses the whole chip");
    assert_eq!(s.handle(key(K::Delete)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.text().as_str()), ("ab", "ab"), "one Delete removes the chip");
    s.paste(&block(5, "\n"));
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("ab", 1), "one Backspace removes the chip");
}

#[test]
fn a_short_paste_is_inline_and_keeps_its_line_breaks_and_tabs() {
    // Supersedes the flattening of tui-five-adjustments S5: the breaks at the ends go, the ones inside stay.
    let mut s = typing();
    s.handle(ch('>'));
    assert_eq!(s.paste("\r\na\tb\r\nc\u{1b}[31m\u{7f}ñ\r\n"), Action::Redraw);
    assert_eq!(s.input, ">a\tb\nc[31mñ");
    assert_eq!(s.cursor, s.input.len());
    assert_eq!(s.handle(key(K::Enter)), Action::Submit(">a\tb\nc[31mñ".into()));
}

#[test]
fn nothing_types_a_chip_sentinel_and_a_pasted_one_is_dropped() {
    let mut s = typing();
    let sentinel = char::from_u32(0xF0000).unwrap();
    assert_eq!(s.handle(ch(sentinel)), Action::None);
    assert_eq!(s.paste(&format!("a{sentinel}b")), Action::Redraw);
    assert_eq!((s.input.as_str(), s.text().as_str()), ("ab", "ab"));
}

#[test]
fn the_secret_entry_takes_a_long_multiline_paste_as_before_without_chips() {
    let mut s = typing();
    assert_eq!(enter_key(&mut s, "/key deepseek"), Action::SecretStart);
    // Long enough for a chip anywhere else (more than 200 characters, three lines), short enough for the buffer.
    assert_eq!(s.paste(&format!("sk-{}\nmás\r\notra", "x".repeat(220))), Action::Redraw);
    assert_eq!(s.input, "", "nothing reaches the input");
    assert_eq!(s.secret.as_ref().map(|secret| secret.bullets().chars().count()), Some(3 + 220 + 3 + 4), "the line breaks are dropped, no chip");
}

#[test]
fn a_refused_message_comes_back_with_its_chips_and_cursor() {
    let mut s = typing();
    type_str(&mut s, "ver ");
    s.paste(&block(3, "\n"));
    let (input, cursor) = (s.input.clone(), s.cursor);
    let Action::Submit(text) = s.handle(key(K::Enter)) else { panic!("sent") };
    s.restore_submitted(&text);
    assert_eq!((&s.input, s.cursor, s.text()), (&input, cursor, text.clone()));
    // Accepted, the next refusal of another line has nothing of it left to restore.
    assert!(matches!(s.handle(key(K::Enter)), Action::Submit(_)));
    s.accepted_message(&text);
    s.restore_submitted("otra");
    assert_eq!(s.input, "otra");
}

// ---------- terminal-manager S2: multiline input ----------

#[test]
fn shift_enter_alt_enter_ctrl_j_and_backslash_enter_break_the_line_and_send_nothing() {
    for (name, keys) in [
        ("Shift+Enter", vec![kev(K::Enter, M::SHIFT)]),
        ("Alt+Enter", vec![kev(K::Enter, M::ALT)]),
        ("Ctrl+J", vec![kev(K::Char('j'), M::CONTROL)]),
        ("\\ + Enter", vec![ch('\\'), key(K::Enter)]),
    ] {
        let mut s = typing();
        type_str(&mut s, "uno");
        for k in keys {
            assert_eq!(s.handle(k), Action::Redraw, "{name}");
        }
        type_str(&mut s, "dos");
        assert_eq!((s.input.as_str(), s.input_lines()), ("uno\ndos", 2), "{name}");
        assert_eq!(s.handle(key(K::Enter)), Action::Submit("uno\ndos".into()), "{name}: a plain Enter still sends");
    }
    // AltGr+J (Ctrl+Alt) types the letter, a backslash elsewhere is text.
    let mut s = typing();
    s.handle(ev(K::Char('j'), M::CONTROL | M::ALT, Kind::Press));
    type_str(&mut s, "\\x");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("j\\x".into()));
}

#[test]
fn up_and_down_move_between_lines_first_and_recall_history_only_from_the_edges() {
    let mut s = typing();
    s.accepted_message("anterior");
    type_str(&mut s, "primera");
    s.handle(kev(K::Enter, M::SHIFT));
    type_str(&mut s, "2ª");
    s.handle(kev(K::Enter, M::SHIFT));
    type_str(&mut s, "tercera");
    s.handle(key(K::Left));
    s.handle(key(K::Left));
    let column = |s: &State| s.input[s.input[..s.cursor].rfind('\n').map_or(0, |i| i + 1)..s.cursor].chars().count();
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!((s.input[..s.cursor].matches('\n').count(), column(&s)), (1, 2), "the same column, clamped to the shorter line");
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!((s.input[..s.cursor].matches('\n').count(), column(&s)), (0, 2));
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!(s.handle(key(K::Up)), Action::Redraw, "from the first line Up recalls the history");
    assert_eq!(s.input, "anterior");
    assert_eq!(s.handle(key(K::Down)), Action::Redraw, "and Down on its only line brings the draft back");
    assert_eq!(s.input, "primera\n2ª\ntercera");
}

#[test]
fn home_and_end_stay_on_the_current_line() {
    let mut s = typing();
    type_str(&mut s, "ab");
    s.handle(kev(K::Enter, M::SHIFT));
    type_str(&mut s, "cd");
    s.handle(key(K::Left));
    assert_eq!(s.handle(key(K::Home)), Action::Redraw);
    assert_eq!(s.cursor, 3);
    assert_eq!(s.handle(key(K::End)), Action::Redraw);
    assert_eq!(s.cursor, 5);
}

#[test]
fn the_command_preview_keeps_up_and_down_over_the_lines_and_the_history() {
    let mut s = slashing("/");
    s.accepted_message("anterior");
    assert_eq!(chosen(&s), Some(0));
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!((chosen(&s), s.input.as_str()), (Some(1), "/"), "the popup chose, the input and the history are untouched");
}

// ---------- terminal-manager S6: readline editing ----------

/// A typing state with `text` typed (a `\n` through Shift+Enter) and the cursor `back` characters before its end.
fn edited(text: &str, back: usize) -> State {
    let mut s = typing();
    for c in text.chars() {
        if c == '\n' { s.handle(kev(K::Enter, M::SHIFT)); } else { s.handle(ch(c)); }
    }
    for _ in 0..back {
        s.handle(key(K::Left));
    }
    s
}

#[test]
fn ctrl_a_and_ctrl_e_go_to_the_start_and_end_of_the_line() {
    let mut s = edited("uno\ndos tres", 4);
    assert_eq!(s.handle(kev(K::Char('a'), M::CONTROL)), Action::Redraw);
    assert_eq!(s.cursor, 4);
    assert_eq!(s.handle(kev(K::Char('a'), M::CONTROL)), Action::None);
    assert_eq!(s.handle(kev(K::Char('e'), M::CONTROL)), Action::Redraw);
    assert_eq!(s.cursor, s.input.len());
    assert_eq!(s.input, "uno\ndos tres", "nothing is typed");
}

#[test]
fn ctrl_w_and_alt_backspace_delete_the_previous_word_and_a_chip_is_one_word() {
    for delete in [kev(K::Char('w'), M::CONTROL), kev(K::Backspace, M::ALT)] {
        let mut s = edited("hola mundo  ", 0);
        assert_eq!(s.handle(delete), Action::Redraw, "{delete:?}");
        assert_eq!((s.input.as_str(), s.cursor), ("hola ", 5), "{delete:?}: the blanks and the word");
        s.paste(&block(3, "\n"));
        type_str(&mut s, "x");
        s.handle(key(K::Left));
        assert_eq!(s.handle(delete), Action::Redraw);
        assert_eq!((s.input.as_str(), s.cursor), ("hola x", 5), "{delete:?}: the chip alone, not the word before it");
        s.handle(delete);
        assert_eq!(s.input, "x");
        assert_eq!(s.handle(delete), Action::None);
    }
}

#[test]
fn ctrl_u_and_ctrl_k_delete_to_the_edges_of_the_line_then_its_line_break() {
    let mut s = edited("uno\ndos tres\ncuatro", "res\ncuatro".chars().count());
    assert_eq!(s.handle(kev(K::Char('k'), M::CONTROL)), Action::Redraw);
    assert_eq!(s.input, "uno\ndos t\ncuatro");
    assert_eq!(s.handle(kev(K::Char('k'), M::CONTROL)), Action::Redraw, "at the end of the line: its line break");
    assert_eq!(s.input, "uno\ndos tcuatro");
    assert_eq!(s.handle(kev(K::Char('u'), M::CONTROL)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("uno\ncuatro", 4));
    assert_eq!(s.handle(kev(K::Char('u'), M::CONTROL)), Action::Redraw, "at the start of the line: the line break before it");
    assert_eq!((s.input.as_str(), s.cursor), ("unocuatro", 3));
}

#[test]
fn ctrl_and_alt_arrows_and_alt_b_f_jump_words_and_over_a_chip() {
    let left = [kev(K::Left, M::CONTROL), kev(K::Left, M::ALT), kev(K::Char('b'), M::ALT)];
    let right = [kev(K::Right, M::CONTROL), kev(K::Right, M::ALT), kev(K::Char('f'), M::ALT)];
    for (l, r) in left.into_iter().zip(right) {
        let mut s = edited("uno  dós", 0);
        s.paste(&block(3, "\n"));
        type_str(&mut s, " tres");
        let after_chip = s.input.len() - " tres".len();
        assert_eq!(s.handle(l), Action::Redraw);
        assert_eq!(s.cursor, after_chip + 1, "{l:?}: the start of «tres»");
        s.handle(l);
        assert_eq!(s.cursor, "uno  dós".len(), "{l:?}: the chip is one word");
        s.handle(l);
        assert_eq!(s.cursor, "uno  ".len(), "{l:?}: «dós», multi-byte");
        s.handle(l);
        assert_eq!(s.cursor, 0);
        assert_eq!(s.handle(l), Action::None);
        s.handle(r);
        assert_eq!(s.cursor, "uno".len(), "{r:?}: the end of the word");
        s.handle(r);
        assert_eq!(s.cursor, "uno  dós".len());
        s.handle(r);
        assert_eq!(s.cursor, after_chip, "{r:?}: past the chip");
        s.handle(r);
        assert_eq!(s.cursor, s.input.len());
        assert_eq!(s.handle(r), Action::None);
        assert_eq!(s.text(), format!("uno  dós{} tres", block(3, "\n")), "nothing changed");
    }
}

#[test]
fn ctrl_z_undoes_edits_and_a_run_of_typed_characters_is_one_step() {
    let mut s = typing();
    type_str(&mut s, "hola");
    s.handle(key(K::Left));
    type_str(&mut s, "XY");
    s.handle(key(K::Backspace));
    s.paste(&block(3, "\n"));
    let undo = kev(K::Char('z'), M::CONTROL);
    assert_eq!(s.handle(undo), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("holXa", 4), "the paste");
    s.handle(undo);
    assert_eq!((s.input.as_str(), s.cursor), ("holXYa", 5), "the Backspace");
    s.handle(undo);
    assert_eq!((s.input.as_str(), s.cursor), ("hola", 3), "«XY», typed after a move, is one step");
    s.handle(undo);
    assert_eq!((s.input.as_str(), s.cursor), ("", 0), "«hola» is one step");
    assert_eq!(s.handle(undo), Action::None);
}

#[test]
fn the_undo_stack_is_bounded() {
    let mut s = typing();
    for _ in 0..UNDO_LIMIT + 20 {
        s.handle(ch('a'));
        s.handle(key(K::Left));
    }
    let undo = kev(K::Char('z'), M::CONTROL);
    let steps = std::iter::from_fn(|| (s.handle(undo) == Action::Redraw).then_some(())).count();
    assert_eq!(steps, UNDO_LIMIT);
}

#[test]
fn ctrl_r_searches_the_history_backwards_and_enter_or_right_puts_the_match_in_the_input_without_sending() {
    for accept in [K::Enter, K::Right] {
        let mut s = typing();
        for text in ["git status", "hola", "git log", "adiós"] {
            s.accepted_message(text);
        }
        type_str(&mut s, "borrador");
        let ctrl_r = kev(K::Char('r'), M::CONTROL);
        assert_eq!(s.handle(ctrl_r), Action::Redraw);
        assert_eq!(s.search_view(), Some(("", None)));
        type_str(&mut s, "GIT");
        assert_eq!(s.search_view(), Some(("GIT", Some("git log"))), "the newest match, ignoring case");
        assert_eq!(s.handle(ctrl_r), Action::Redraw);
        assert_eq!(s.search_view(), Some(("GIT", Some("git status"))), "Ctrl+R again: the next older one");
        assert_eq!(s.handle(ctrl_r), Action::None, "no older match: it stays");
        assert_eq!(s.input, "borrador", "the draft is untouched while searching");
        assert_eq!(s.handle(key(accept)), Action::Redraw, "{accept:?}");
        assert_eq!((s.input.as_str(), s.cursor, s.search_view()), ("git status", "git status".len(), None), "{accept:?}: in the input, not sent");
        assert_eq!(s.handle(kev(K::Char('z'), M::CONTROL)), Action::Redraw);
        assert_eq!(s.input, "borrador", "Ctrl+Z brings the draft back");
    }
}

#[test]
fn esc_leaves_the_search_with_the_draft_untouched_and_backspace_shortens_the_query() {
    let mut s = typing();
    s.accepted_message("primero");
    s.accepted_message("segundo");
    type_str(&mut s, "mi borrador");
    s.handle(kev(K::Char('r'), M::CONTROL));
    type_str(&mut s, "primx");
    assert_eq!(s.search_view(), Some(("primx", None)));
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!(s.search_view(), Some(("prim", Some("primero"))));
    assert_eq!(s.preview(), None);
    assert_eq!(s.handle(key(K::Up)), Action::None, "other keys do nothing while it is open");
    assert_eq!(s.paste("pegado"), Action::None, "nor does a paste");
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.search_view(), s.focus), ("mi borrador", None, Focus::Input));
    // Command mode has no history to search.
    let mut c = commanding();
    assert_eq!(c.handle(kev(K::Char('r'), M::CONTROL)), Action::None);
}

#[test]
fn ctrl_l_clears_the_conversation_as_the_clear_command_and_leaves_the_input() {
    let mut s = edited("borrador", 0);
    assert_eq!(s.handle(kev(K::Char('l'), M::CONTROL)), Action::Command("clear".into()));
    assert_eq!(s.input, "borrador");
    assert_eq!(State::default().handle(kev(K::Char('l'), M::CONTROL)), Action::None, "navigation: nothing");
}

#[test]
fn the_keys_that_already_had_a_meaning_keep_it_in_input_focus() {
    let mut s = edited("abc", 0);
    assert_eq!(s.handle(kev(K::Up, M::CONTROL)), Action::ChatScroll(Scroll::LineUp));
    assert_eq!(s.handle(kev(K::Home, M::CONTROL)), Action::ChatScroll(Scroll::Top));
    assert_eq!(s.handle(kev(K::Char('x'), M::CONTROL)), Action::CancelTurn);
    assert_eq!(s.handle(kev(K::Char('v'), M::CONTROL)), Action::PasteClipboard);
    assert_eq!(s.handle(ev(K::Char('@'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw, "AltGr still types");
    assert_eq!(s.input, "abc@");
}

// ---------- terminal-manager S7: Ctrl+C and Ctrl+D ----------

#[test]
fn ctrl_c_clears_a_non_empty_input_and_ctrl_z_brings_it_back_chips_included() {
    let mut s = typing();
    type_str(&mut s, "hola ");
    s.paste(&block(3, "\n"));
    let text = s.text();
    assert_eq!(s.handle(ctrl_c()), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor, s.quit_hint()), ("", 0, None), "cleared, nothing armed");
    assert_eq!(s.handle(kev(K::Char('z'), M::CONTROL)), Action::Redraw);
    assert_eq!(s.text(), text, "Ctrl+Z restores the cleared text");
    // In command mode too; the parked draft stays parked.
    let mut c = typing();
    type_str(&mut c, "borrador");
    c.handle(key(K::Esc));
    c.handle(ch(':'));
    type_str(&mut c, "prov");
    assert_eq!(c.handle(ctrl_c()), Action::Redraw);
    assert_eq!((c.input.as_str(), c.command_mode), ("", true));
    assert_eq!(c.handle(key(K::Esc)), Action::Redraw, "the empty command line lists every command: Esc hides the list");
    assert_eq!(c.handle(key(K::Esc)), Action::LeaveInput);
    assert_eq!(c.input, "borrador");
}

#[test]
fn ctrl_c_with_an_empty_input_or_in_navigation_cancels_a_running_turn() {
    let mut s = typing();
    s.busy = true;
    assert_eq!(s.handle(ctrl_c()), Action::CancelTurn);
    assert_eq!(s.quit_hint(), None, "a cancel arms nothing");
    let mut nav = typing();
    type_str(&mut nav, "borrador");
    nav.handle(key(K::Esc));
    nav.busy = true;
    assert_eq!(nav.handle(ctrl_c()), Action::CancelTurn, "navigation focus, even with a draft kept");
    assert_eq!(nav.input, "borrador");
    // Text in the input comes first: it is cleared, the turn keeps running.
    let mut t = typing();
    t.busy = true;
    type_str(&mut t, "x");
    assert_eq!(t.handle(ctrl_c()), Action::Redraw);
    assert_eq!(t.handle(ctrl_c()), Action::CancelTurn);
}

#[test]
fn the_second_press_quits_only_within_two_seconds_of_the_first() {
    let mut s = State { now_ms: 10_000, ..State::default() };
    assert_eq!(s.handle(ctrl_c()), Action::QuitArmed);
    s.now_ms += QUIT_WINDOW_MS;
    assert_eq!(s.handle(ctrl_c()), Action::Quit, "at two seconds");
    let mut late = State { now_ms: 10_000, ..State::default() };
    late.handle(ctrl_c());
    late.now_ms += QUIT_WINDOW_MS + 1;
    assert_eq!(late.handle(ctrl_c()), Action::QuitArmed, "too late: it arms again");
    late.now_ms += 500;
    assert_eq!(late.handle(ctrl_c()), Action::Quit);
}

#[test]
fn the_loop_clears_an_expired_arm_on_its_tick() {
    let mut s = State { now_ms: 1_000, ..State::default() };
    s.handle(ctrl_c());
    assert!(!s.expire_quit(1_000 + QUIT_WINDOW_MS), "still armed");
    assert_eq!(s.quit_hint(), Some(QUIT_HINT));
    assert!(s.expire_quit(1_001 + QUIT_WINDOW_MS));
    assert_eq!(s.quit_hint(), None);
    assert!(!s.expire_quit(9_999), "nothing left to expire");
}

#[test]
fn any_other_key_or_a_paste_disarms_but_a_release_or_a_held_ctrl_c_does_not() {
    for disarm in [ch('j'), key(K::Esc), ev(K::Down, M::NONE, Kind::Repeat), kev(K::Char('x'), M::ALT)] {
        let mut s = State::default();
        s.handle(ctrl_c());
        s.handle(disarm);
        assert_eq!(s.quit_hint(), None, "{disarm:?}");
        assert_eq!(s.handle(ctrl_c()), Action::QuitArmed, "{disarm:?}: armed again, not quit");
    }
    let mut s = typing();
    s.handle(ctrl_c());
    assert_eq!(s.paste("hola"), Action::Redraw);
    assert_eq!(s.quit_hint(), None, "a paste is typing");
    for keep in [ev(K::Char('c'), M::CONTROL, Kind::Release), ev(K::Char('c'), M::CONTROL, Kind::Repeat), ev(K::Char('j'), M::NONE, Kind::Release)] {
        let mut s = State::default();
        s.handle(ctrl_c());
        assert_eq!(s.handle(keep), Action::None, "{keep:?}");
        assert_eq!(s.handle(ctrl_c()), Action::Quit, "{keep:?} kept the quit armed");
    }
}

#[test]
fn ctrl_d_on_an_empty_input_arms_and_confirms_the_quit_like_ctrl_c() {
    let ctrl_d = kev(K::Char('d'), M::CONTROL);
    for mut s in [State::default(), typing()] {
        assert_eq!(s.handle(ctrl_d), Action::QuitArmed);
        assert_eq!(s.quit_hint(), Some(QUIT_HINT_D));
        assert_eq!(s.handle(ctrl_d), Action::Quit);
    }
    let mut mixed = typing();
    mixed.handle(ctrl_c());
    assert_eq!(mixed.handle(ctrl_d), Action::Quit, "a Ctrl+D confirms a Ctrl+C");
    let mut mixed = typing();
    mixed.handle(ctrl_d);
    assert_eq!(mixed.handle(ctrl_c()), Action::Quit, "and the other way round");
    let mut text = typing();
    type_str(&mut text, "ab");
    assert_eq!(text.handle(ctrl_d), Action::None, "with text it does nothing");
    assert_eq!((text.input.as_str(), text.quit_hint()), ("ab", None));
    let mut held = typing();
    held.handle(ctrl_d);
    assert_eq!(held.handle(ev(K::Char('d'), M::CONTROL, Kind::Repeat)), Action::None, "a held Ctrl+D never confirms");
    assert_eq!(with_modal().handle(ctrl_d), Action::None, "the modal does not take it");
}

#[test]
fn under_a_modal_in_the_secret_entry_or_the_search_ctrl_c_never_quits_on_the_first_press() {
    for mut s in [with_modal(), with_help()] {
        let modal = s.modal;
        assert_eq!(s.handle(ctrl_c()), Action::QuitArmed);
        assert_eq!(s.modal, modal, "the modal stays open");
        assert_eq!(s.handle(ctrl_c()), Action::Quit);
    }
    let mut secret = typing();
    enter_key(&mut secret, "/key deepseek");
    type_str(&mut secret, "sk-algo");
    assert_eq!(secret.handle(ctrl_c()), Action::QuitArmed, "the key typed so far is not a text to clear");
    assert!(secret.secret.as_ref().is_some_and(|k| !k.is_empty()));
    assert_eq!(secret.handle(ctrl_c()), Action::Quit);
    let mut search = typing();
    type_str(&mut search, "borrador");
    search.handle(kev(K::Char('r'), M::CONTROL));
    assert_eq!(search.handle(ctrl_c()), Action::Redraw, "it leaves the search");
    assert_eq!((search.search_view(), search.input.as_str()), (None, "borrador"));
}

#[test]
fn q_in_navigation_still_quits_at_once() {
    assert_eq!(State::default().handle(ch('q')), Action::Quit);
}

#[test]
fn paste_key_tells_text_from_line_breaks_and_from_keys_that_are_no_paste() {
    assert_eq!(paste_key(ch('a')), Some(PasteKey::Text('a')));
    assert_eq!(paste_key(ev(K::Char('a'), M::NONE, Kind::Repeat)), Some(PasteKey::Text('a')));
    assert_eq!(paste_key(ev(K::Char('@'), M::CONTROL | M::ALT, Kind::Press)), Some(PasteKey::Text('@')), "AltGr");
    assert_eq!(paste_key(key(K::Enter)), Some(PasteKey::Break('\n')));
    assert_eq!(paste_key(key(K::Tab)), Some(PasteKey::Break('\t')));
    for k in [ev(K::Char('a'), M::NONE, Kind::Release), kev(K::Char('v'), M::CONTROL), kev(K::Char('b'), M::ALT), kev(K::Enter, M::ALT), ev(K::Enter, M::NONE, Kind::Repeat), key(K::Left), key(K::Esc), key(K::Backspace)] {
        assert_eq!(paste_key(k), None, "{k:?}");
    }
}

// ---------- terminal-manager S8: the radar filter (rule 16) and the quick jumps (rule 17) ----------

fn filtering(text: &str) -> State {
    let mut s = State::default();
    assert_eq!(s.handle(ch('f')), Action::Redraw);
    type_str(&mut s, text);
    s
}

#[test]
fn f_opens_the_filter_and_every_character_types_its_query_none_a_shortcut() {
    let mut s = State::default();
    assert_eq!(s.handle(ch('f')), Action::Redraw);
    assert!(s.filter_typing());
    assert_eq!(s.filter_query(), Some(""), "open, waiting for its first letter");
    // `q`, `j`, `i`, `/`, `?`, `!`, `o`, a digit and a space are letters of the query, never their shortcuts.
    for c in ['q', 'j', 'i', '/', '?', '!', 'o', '1', ' ', 'ñ', 'É'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
    }
    assert_eq!(s.filter_query(), Some("qji/?!o1 ñÉ"));
    assert_eq!((s.focus, s.input.as_str(), s.modal, s.command_mode), (Focus::Navigation, "", None, false), "nothing else moved");
    // AltGr (reported as Ctrl+Alt) types too; Ctrl or Alt alone does not.
    assert_eq!(s.handle(ev(K::Char('@'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw);
    assert_eq!(s.handle(ev(K::Char('x'), M::CONTROL, Kind::Press)), Action::None);
    assert_eq!(s.handle(ev(K::Char('x'), M::ALT, Kind::Press)), Action::None);
    assert_eq!(s.filter_query(), Some("qji/?!o1 ñÉ@"));
    // A held letter repeats; Backspace takes the last one, and on an empty query it does nothing.
    assert_eq!(s.handle(ev(K::Char('z'), M::NONE, Kind::Repeat)), Action::Redraw);
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!(s.filter_query(), Some("qji/?!o1 ñÉ@"));
    let mut empty = filtering("");
    assert_eq!(empty.handle(key(K::Backspace)), Action::None);
    // In the input, command mode and the secret entry `f` is text (rule 5).
    let mut input = typing();
    assert_eq!(input.handle(ch('f')), Action::Redraw);
    assert_eq!((input.input.as_str(), input.filter_query()), ("f", None));
    // With a detail window on screen `f` does nothing.
    let mut window = State::default();
    window.window = true;
    assert_eq!(window.handle(ch('f')), Action::None);
    assert_eq!(window.filter_query(), None);
}

#[test]
fn enter_keeps_the_filter_esc_clears_it_and_the_arrows_move_the_selection() {
    let mut s = filtering("claude");
    assert_eq!(s.handle(key(K::Down)), Action::Move(Dir::Down), "the selection walks what is left");
    assert_eq!(s.handle(ev(K::Up, M::NONE, Kind::Repeat)), Action::Move(Dir::Up), "a held arrow too");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert!(!s.filter_typing());
    assert_eq!(s.filter_query(), Some("claude"), "kept on the radar");
    // Kept: the radar has its keys back, and Esc clears it.
    assert_eq!(s.handle(ch('j')), Action::Move(Dir::Down));
    assert_eq!(s.handle(ch('f')), Action::Redraw, "`f` opens it again with its query");
    assert_eq!((s.filter_typing(), s.filter_query()), (true, Some("claude")));
    s.handle(key(K::Enter));
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!(s.filter_query(), None);
    assert_eq!(s.handle(key(K::Esc)), Action::None, "with no filter Esc does nothing in navigation, as before");
    // Esc while typing clears it at once; Enter on an empty query is no filter.
    let mut s = filtering("abc");
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!(s.filter_query(), None);
    let mut s = filtering("  ");
    s.handle(key(K::Enter));
    assert_eq!(s.filter_query(), None);
    // Ctrl+C clears the query being typed, as it clears a typed line; then it arms the quit as before (rule 2).
    let mut s = filtering("abc");
    assert_eq!(s.handle(ctrl_c()), Action::Redraw);
    assert_eq!(s.filter_query(), None);
    assert_eq!(s.handle(ctrl_c()), Action::QuitArmed);
    // F1 opens the help over it and the query survives.
    let mut s = filtering("ab");
    assert_eq!(s.handle(key(K::F(1))), Action::OpenHelp);
    s.handle(key(K::Esc));
    assert_eq!((s.filter_typing(), s.filter_query()), (true, Some("ab")));
}

#[test]
fn ctrl_and_a_digit_jumps_from_navigation_and_the_input_and_altgr_still_types() {
    for n in 1..=9u8 {
        let digit = char::from(b'0' + n);
        let k = ev(K::Char(digit), M::CONTROL, Kind::Press);
        assert_eq!(State::default().handle(k), Action::Jump(usize::from(n)), "{digit}");
        let mut s = typing();
        type_str(&mut s, "hola");
        assert_eq!(s.handle(k), Action::Jump(usize::from(n)), "{digit} from the input");
        assert_eq!((s.focus, s.input.as_str()), (Focus::Input, "hola"), "nothing typed");
        assert_eq!(filtering("ab").handle(k), Action::Jump(usize::from(n)), "{digit} from the filter");
    }
    // Ctrl+0, a held or released Ctrl+1, and the modals and the secret entry: no jump.
    for k in [ev(K::Char('0'), M::CONTROL, Kind::Press), ev(K::Char('1'), M::CONTROL, Kind::Repeat), ev(K::Char('1'), M::CONTROL, Kind::Release)] {
        assert_ne!(State::default().handle(k), Action::Jump(1), "{k:?}");
    }
    let ctrl1 = ev(K::Char('1'), M::CONTROL, Kind::Press);
    assert_eq!(with_modal().handle(ctrl1), Action::None);
    assert_eq!(with_help().handle(ctrl1), Action::None);
    let mut secret = typing();
    enter_key(&mut secret, "/key deepseek");
    assert_eq!(secret.handle(ctrl1), Action::None);
    // AltGr (Ctrl+Alt) on a digit is a character of the layout: typed in the input, never a jump.
    let mut s = typing();
    assert_eq!(s.handle(ev(K::Char('2'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw);
    assert_eq!(s.input, "2");
    assert_eq!(State::default().handle(ev(K::Char('2'), M::CONTROL | M::ALT, Kind::Press)), Action::None);
    assert_eq!(jump_key(ctrl1), Some(1));
    // Ctrl+Shift+N is Windows Terminal's new tab; Alt+N, the old jump, and Shift+N (the layout's `!`, `"` …) are not it.
    for k in [ev(K::Char('1'), M::CONTROL | M::SHIFT, Kind::Press), ev(K::Char('1'), M::ALT, Kind::Press), ev(K::Char('!'), M::SHIFT, Kind::Press)] {
        assert_eq!(jump_key(k), None, "{k:?}");
    }
    let mut s = typing();
    type_str(&mut s, "hola");
    assert_eq!(s.handle(ev(K::Char('1'), M::ALT, Kind::Press)), Action::None, "Alt+1 jumps no more and types nothing");
    assert_eq!(s.handle(ev(K::Char('!'), M::SHIFT, Kind::Press)), Action::Redraw, "Shift+1 still types its symbol");
    assert_eq!(s.input, "hola!");
}

#[test]
fn greater_and_less_than_step_through_the_hosted_terminals_in_navigation_only() {
    // On the Spanish layout `<` is a key of its own and `>` its Shift: both plain keys (rule 4).
    for (k, dir) in [(ch('>'), Dir::Down), (ev(K::Char('>'), M::SHIFT, Kind::Press), Dir::Down), (ch('<'), Dir::Up)] {
        assert_eq!(State::default().handle(k), Action::CycleTerminal(dir), "{k:?}");
    }
    let mut s = typing();
    assert_eq!(s.handle(ch('>')), Action::Redraw);
    assert_eq!(s.input, ">", "text in the input");
    assert_eq!(State::default().handle(ev(K::Char('>'), M::NONE, Kind::Repeat)), Action::None, "a held one fires once");
}

// ---------- terminal-manager S14: the keys of AETHER's question (rule 18) and the queue (rule 19) ----------

#[test]
fn y_and_n_on_an_empty_input_answer_an_open_question_as_the_typed_words_would() {
    for (c, answer) in [('y', "sí"), ('n', "no")] {
        let mut s = typing();
        s.question = Question::Plain;
        assert_eq!(s.handle(ch(c)), Action::Submit(answer.into()), "{c}");
        assert!(s.input.is_empty(), "{c}: nothing was typed");
    }
    // `s` is typed: «sí», «sigue…» and «solo…» start with it, and typing «sí» + Enter answers as it always did.
    let mut s = typing();
    s.question = Question::Plain;
    assert_eq!(s.handle(ch('s')), Action::Redraw);
    assert_eq!(s.input, "s");
}

/// 2026-12-19: with a card open the user began «No envíes…» and its «N» answered «no» before the sentence existed.
#[test]
fn a_capital_y_or_n_starts_a_sentence_and_never_answers_the_question() {
    for question in [Question::Plain, Question::Danger] {
        // Caps Lock reports the capital alone, Shift reports it with its modifier, and some hosts report Shift as the
        // lowercase letter with the modifier.
        for key in [ch('N'), ev(K::Char('N'), M::SHIFT, Kind::Press), ev(K::Char('n'), M::SHIFT, Kind::Press),
            ch('Y'), ev(K::Char('Y'), M::SHIFT, Kind::Press), ev(K::Char('y'), M::SHIFT, Kind::Press)] {
            let mut s = typing();
            s.question = question;
            assert_eq!(s.handle(key), Action::Redraw, "{question:?} {key:?}");
            assert_eq!(s.input.chars().count(), 1, "{question:?} {key:?}: the letter is text");
        }
    }
    // The whole sentence stays in the input until Enter, which sends it as a message.
    let mut s = typing();
    s.question = Question::Plain;
    type_str(&mut s, "No envíes nada todavía");
    assert_eq!(s.input, "No envíes nada todavía");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("No envíes nada todavía".into()));
}

#[test]
fn after_choosing_otra_respuesta_every_key_is_typed_until_the_answer_goes() {
    // «Otra respuesta» by its digit in the input: the user said they would write, so `n`, `y` and the digits are text.
    let mut s = typing();
    (s.question, s.choices) = (Question::Plain, card_choices());
    assert_eq!(s.handle(ch('3')), Action::FocusInput);
    for (c, typed) in [('n', "n"), ('y', "y"), ('1', "1"), ('2', "2"), ('3', "3")] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
        assert_eq!(s.input, typed, "{c}");
        s.handle(key(K::Backspace));
        assert!(s.input.is_empty(), "{c}: the input is empty again, and the next key is still text");
    }
    type_str(&mut s, "no envíes la tarea aún");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("no envíes la tarea aún".into()));
    // The answer went: the next question's keys are its own again.
    assert_eq!(s.handle(ch('n')), Action::Submit("no".into()));
    assert_eq!(s.handle(ch('1')), Action::Submit("sí".into()));

    // By its digit from the radar, and by a click on it (the loop calls `writes_own_answer`).
    let mut s = State::default();
    (s.question, s.choices) = (Question::Plain, card_choices());
    assert_eq!(s.handle(ch('3')), Action::FocusInput);
    assert_eq!(s.handle(ch('n')), Action::Redraw);
    assert_eq!(s.input, "n");
    let mut s = typing();
    (s.question, s.choices) = (Question::Plain, card_choices());
    s.writes_own_answer();
    assert_eq!(s.handle(ch('y')), Action::Redraw);
    assert_eq!(s.input, "y");
}

#[test]
fn choosing_otra_respuesta_lasts_only_while_that_selector_is_open_and_the_user_is_in_the_input() {
    // The selector closed (answered elsewhere, expired): a later question takes its keys as before.
    let mut s = typing();
    (s.question, s.choices) = (Question::Plain, card_choices());
    assert_eq!(s.handle(ch('3')), Action::FocusInput);
    (s.question, s.choices) = (Question::None, Vec::new());
    assert_eq!(s.handle(ch('n')), Action::Redraw, "no question: typed, as always");
    s.handle(key(K::Backspace));
    assert!(s.input.is_empty());
    (s.question, s.choices) = (Question::Plain, card_choices());
    assert_eq!(s.handle(ch('n')), Action::Submit("no".into()));
    // Esc leaves the input: from the radar the question is answered where the user is, and back in the input too.
    let mut s = typing();
    (s.question, s.choices) = (Question::Plain, card_choices());
    assert_eq!(s.handle(ch('3')), Action::FocusInput);
    assert_eq!(s.handle(key(K::Esc)), Action::LeaveInput);
    assert_eq!(s.handle(ch('i')), Action::FocusInput);
    assert_eq!(s.handle(ch('y')), Action::Submit("sí".into()));
}

#[test]
fn a_dangerous_question_takes_only_n_and_y_or_s_is_typed() {
    let mut s = typing();
    s.question = Question::Danger;
    assert_eq!(s.handle(ch('y')), Action::Redraw);
    assert_eq!(s.input, "y", "the phrase is what authorizes it, so the letter is text");
    let mut s = typing();
    s.question = Question::Danger;
    assert_eq!(s.handle(ch('s')), Action::Redraw);
    let mut s = typing();
    s.question = Question::Danger;
    assert_eq!(s.handle(ch('n')), Action::Submit("no".into()));
}

#[test]
fn the_question_keys_are_text_once_something_is_typed_without_an_open_question_in_command_mode_and_with_altgr() {
    let mut s = typing();
    s.question = Question::Plain;
    type_str(&mut s, "ok");
    assert_eq!(s.handle(ch('n')), Action::Redraw);
    assert_eq!(s.input, "okn", "with text, every key is typed (rule 5)");
    let mut s = typing();
    assert_eq!(s.handle(ch('y')), Action::Redraw, "no question: typed");
    assert_eq!(s.input, "y");
    let mut s = State::default();
    s.question = Question::Plain;
    assert_eq!(s.handle(ch('/')), Action::FocusInput);
    assert_eq!(s.handle(ch('n')), Action::Redraw, "command mode: typed");
    assert_eq!(s.input, "n");
    let mut s = typing();
    s.question = Question::Plain;
    assert_eq!(s.handle(ev(K::Char('y'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw, "AltGr types");
    assert_eq!(s.input, "y");
    // In navigation the question is answered from the radar too (rule 18); `y` copies the last reply only without one.
    let mut s = State::default();
    s.question = Question::Plain;
    assert_eq!(s.handle(ch('y')), Action::Submit("sí".into()));
    assert_eq!(State::default().handle(ch('y')), Action::CopyReply);
}

#[test]
fn up_on_an_empty_input_takes_the_newest_queued_message_back_and_otherwise_keeps_its_meaning() {
    let mut s = typing();
    s.accepted_message("anterior");
    s.queued = 2;
    assert_eq!(s.handle(key(K::Up)), Action::Unqueue);
    assert!(s.input.is_empty(), "the loop puts the message in");
    s.take_back("en cola\nsegunda");
    assert_eq!((s.input.as_str(), s.cursor), ("en cola\nsegunda", "en cola\nsegunda".len()));
    // With text, Up moves between the lines and then browses the history, as before (rule 12).
    s.queued = 1;
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!(s.input, "en cola\nsegunda", "the line above");
    s.handle(key(K::Up));
    assert_eq!(s.input, "anterior", "then the history");
    // Ctrl+Z undoes the take-back.
    let mut s = typing();
    s.queued = 1;
    type_str(&mut s, "x");
    s.handle(key(K::Backspace));
    assert_eq!(s.handle(key(K::Up)), Action::Unqueue);
    s.take_back("vuelve");
    s.handle(ev(K::Char('z'), M::CONTROL, Kind::Press));
    assert_eq!(s.input, "");
    // Nothing queued: the history, as before.
    let mut s = typing();
    s.accepted_message("anterior");
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!(s.input, "anterior");
}

#[test]
fn shift_tab_does_not_toggle_a_chat_mode_or_hide_command_completion() {
    let mut s = typing();
    assert_eq!(s.handle(ev(K::BackTab, M::SHIFT, Kind::Press)), Action::None);
    type_str(&mut s, "/pl");
    assert_eq!(listed(&s), ["planet"], "plan was removed while the unrelated planet command remains");
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!(s.input, "/planet ");
    assert_eq!(State::default().handle(ev(K::BackTab, M::SHIFT, Kind::Press)), Action::None);
    assert_eq!(State::default().handle(key(K::Tab)), Action::ToggleGroup, "and Tab still folds a group there");
}

// ---------- terminal-manager S8: managing the hosted terminals from the radar (rule 21) ----------

#[test]
fn n_x_and_shift_r_ask_the_loop_to_manage_the_selected_terminal_in_navigation_only() {
    for (k, manage) in [
        (ch('n'), Manage::New), (ch('x'), Manage::Close), (ch('R'), Manage::Restart), (ev(K::Char('r'), M::SHIFT, Kind::Press), Manage::Restart),
        (ch('d'), Manage::Remove), (ch('r'), Manage::Rename), (ch('h'), Manage::Handoff),
        (ch('D'), Manage::ClearRadar), (ev(K::Char('d'), M::SHIFT, Kind::Press), Manage::ClearRadar),
    ] {
        assert_eq!(State::default().handle(k), Action::Manage(manage), "{k:?}");
    }
    // In the input they are text (rule 5), and a held key fires once.
    let mut s = typing();
    for c in ['n', 'x', 'R', 'd', 'r'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw);
    }
    assert_eq!(s.input, "nxRdr");
    assert_eq!(State::default().handle(ev(K::Char('x'), M::NONE, Kind::Repeat)), Action::None, "a held x closes nothing");
    // Like `f`, `!` and `?` they belong to the radar: with a detail window on screen, under a modal or in command mode
    // they do nothing, and AltGr (Ctrl+Alt) on them is no shortcut (Ctrl+Alt+D keeps being rule 2's Ctrl+D).
    let mut window = State::default();
    window.window = true;
    for c in ['n', 'x', 'R', 'd', 'r', 'h'] {
        assert_eq!(window.handle(ch(c)), Action::None, "{c} with a window open");
        // Under the picker `h` keeps moving to the previous agent tab (`ModalTab`): none of them manages anything there.
        let modal = with_modal().handle(ch(c));
        assert!(!matches!(modal, Action::Manage(_)) && (c == 'h' || modal == Action::None), "{c} under the picker: {modal:?}");
        let altgr = State::default().handle(ev(K::Char(c), M::CONTROL | M::ALT, Kind::Press));
        assert!(!matches!(altgr, Action::Manage(_)), "{c} with AltGr: {altgr:?}");
    }
}

#[test]
fn the_navigation_keys_that_were_there_keep_doing_what_they_did() {
    let cases = [
        (ch('q'), Action::Quit), (ch('o'), Action::OpenTerminal), (ch('O'), Action::OpenRawTerminal), (ch('j'), Action::Move(Dir::Down)),
        (ch('k'), Action::Move(Dir::Up)), (key(K::Enter), Action::Select), (ch(' '), Action::ToggleGroup), (key(K::Tab), Action::ToggleGroup),
        (ch('1'), Action::Window(Win::Open(Pane::Subagents))), (ch('0'), Action::Window(Win::Open(Pane::Session))), (ch('i'), Action::FocusInput),
        (ch('m'), Action::OpenProviderModal), (ch('y'), Action::CopyReply), (ch('Y'), Action::CopyCode), (ch('!'), Action::OpenInbox),
        (ch('c'), Action::OpenChanges), (ch('?'), Action::OpenHelp), (ch('f'), Action::Redraw), (ch('>'), Action::CycleTerminal(Dir::Down)), (ch('<'), Action::CycleTerminal(Dir::Up)),
        (ch('/'), Action::FocusInput), (ch(':'), Action::FocusInput),
    ];
    for (k, action) in cases {
        assert_eq!(State::default().handle(k), action, "{k:?}");
    }
}

// ---- terminal-manager S14: the chat search (rule 22) ----------------------------------------------------------------

fn ctrl(c: char) -> KeyEvent {
    ev(K::Char(c), M::CONTROL, Kind::Press)
}

#[test]
fn ctrl_f_opens_the_chat_search_and_its_keys_edit_the_query_never_the_input() {
    let mut s = typing();
    type_str(&mut s, "borrador ñ");
    s.handle(key(K::Left));
    let (input, cursor) = (s.input.clone(), s.cursor);
    assert_eq!(s.handle(ctrl('f')), Action::Redraw);
    assert_eq!(s.find_query(), Some(""));
    type_str(&mut s, "Hola");
    assert_eq!(s.find_query(), Some("Hola"));
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!(s.find_query(), Some("Hol"));
    // Enter and Up go to the older match, Shift+Enter and Down to the newer one; none is a line break or a send.
    assert_eq!(s.handle(key(K::Enter)), Action::FindStep(Dir::Up));
    assert_eq!(s.handle(key(K::Up)), Action::FindStep(Dir::Up));
    assert_eq!(s.handle(ev(K::Enter, M::SHIFT, Kind::Press)), Action::FindStep(Dir::Down));
    assert_eq!(s.handle(key(K::Down)), Action::FindStep(Dir::Down));
    // A paste goes to the query (its first line), and no keystroke paste or image chip may reach the input.
    assert_eq!(s.paste("a\nb"), Action::Redraw);
    assert_eq!(s.find_query(), Some("Hola"));
    assert!(!s.takes_paste_keys() && !s.takes_image() && s.preview().is_none());
    // The chat still scrolls and Ctrl+X still cancels.
    assert_eq!(s.handle(key(K::PageUp)), Action::ChatScroll(Scroll::PageUp));
    assert_eq!(s.handle(ctrl('x')), Action::CancelTurn);
    assert_eq!((s.input.as_str(), s.cursor), (input.as_str(), cursor), "nothing reached the input");
    // Esc closes it and the input is exactly as it was: text, cursor and the undo of what was typed.
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!(s.find_query(), None);
    assert_eq!((s.input.as_str(), s.cursor, s.focus), (input.as_str(), cursor, Focus::Input));
    s.handle(ctrl('z'));
    assert_eq!(s.input, "", "the undo step of the typing is the one it was");
}

#[test]
fn ctrl_c_closes_the_chat_search_first_and_then_keeps_its_old_rules() {
    let mut s = typing();
    type_str(&mut s, "texto");
    s.handle(ctrl('f'));
    assert_eq!(s.handle(ctrl_c()), Action::Redraw, "the search closes");
    assert_eq!((s.find_query(), s.input.as_str()), (None, "texto"), "the input is kept");
    // Unchanged (rule 2): with text, Ctrl+C clears it; then, empty and idle, it arms the quit.
    assert_eq!(s.handle(ctrl_c()), Action::Redraw);
    assert_eq!(s.input, "");
    assert_eq!(s.handle(ctrl_c()), Action::QuitArmed);
}

#[test]
fn ctrl_f_also_searches_from_the_radar_and_its_letters_never_reach_the_radar() {
    let mut s = State::default();
    assert_eq!(s.handle(ctrl('f')), Action::Redraw);
    assert_eq!(s.focus, Focus::Navigation, "the focus stays where it was");
    for c in ['q', 'j', 'f', 'n', 'x'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c} is a letter of the query");
    }
    assert_eq!(s.find_query(), Some("qjfnx"));
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!(s.handle(ch('q')), Action::Quit, "closed: the radar has its keys again");
}

#[test]
fn ctrl_f_does_nothing_in_command_mode_the_secret_entry_a_modal_or_the_history_search() {
    let mut s = commanding();
    s.handle(ctrl('f'));
    assert_eq!(s.find_query(), None, "command mode");
    let mut s = with_modal();
    s.handle(ctrl('f'));
    assert_eq!(s.find_query(), None, "modal");
    let mut s = typing();
    s.handle(ctrl('r'));
    s.handle(ctrl('f'));
    assert_eq!(s.find_query(), None, "history search");
    let mut s = typing();
    type_str(&mut s, "/key deepseek");
    assert_eq!(s.handle(key(K::Enter)), Action::SecretStart);
    s.handle(ctrl('f'));
    assert_eq!(s.find_query(), None, "secret entry");
}

#[test]
fn ctrl_r_keeps_searching_the_message_history_as_before() {
    let mut s = typing();
    type_str(&mut s, "uno");
    s.handle(key(K::Enter));
    s.accepted_message("uno");
    s.handle(ctrl('r'));
    type_str(&mut s, "un");
    assert_eq!(s.search_view(), Some(("un", Some("uno"))));
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert_eq!(s.input, "uno");
}

// ---- terminal-manager S14: `@` mentions (rule 23) --------------------------------------------------------------------

fn with_mentions() -> State {
    let mut s = typing();
    let terminals = vec![("1a2b".to_owned(), Some("revisor".to_owned()), "claude".to_owned(), "C:/p".to_owned())];
    let missions = vec![("C:/r-worktrees/arreglo-login".to_owned(), "C:/r".to_owned())];
    let files = vec!["src/main.rs".to_owned(), "notas varias/a b.txt".to_owned()];
    s.set_mentions(Arc::new(mention::candidates(&terminals, &missions, &files)));
    s
}

fn mentioned(s: &State) -> Vec<String> {
    match s.preview() {
        Some(Preview::Mentions { items, .. }) => items.iter().map(|m| m.insert.clone()).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn an_at_word_shows_its_mentions_and_tab_or_enter_completes_only_that_word() {
    let mut s = with_mentions();
    type_str(&mut s, "mira ");
    assert!(s.preview().is_none() && !s.wants_mentions());
    type_str(&mut s, "@");
    assert!(s.wants_mentions());
    assert_eq!(mentioned(&s), ["t-1a2b", "arreglo-login", "src/main.rs", "\"notas varias/a b.txt\""]);
    type_str(&mut s, "rev");
    assert_eq!(mentioned(&s), ["t-1a2b"], "the name /alias gave it finds it");
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor), ("mira @t-1a2b ", "mira @t-1a2b ".len()));
    assert!(s.preview().is_none(), "the word is done");
    type_str(&mut s, "y @not");
    // Enter on an `@` word completes it and sends nothing; the next Enter sends the line as the user's own text.
    s.handle(key(K::Backspace));
    s.handle(key(K::Backspace));
    s.handle(key(K::Backspace));
    type_str(&mut s, "notas");
    assert_eq!(mentioned(&s), ["\"notas varias/a b.txt\""]);
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert_eq!(s.input, "mira @t-1a2b y @\"notas varias/a b.txt\" ", "a path with blanks is quoted");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("mira @t-1a2b y @\"notas varias/a b.txt\" ".to_owned()));
}

#[test]
fn up_and_down_choose_a_mention_and_esc_hides_them_for_that_word_only() {
    let mut s = with_mentions();
    type_str(&mut s, "@");
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert!(matches!(s.preview(), Some(Preview::Mentions { cursor: 2, .. })));
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!(s.input, "@src/main.rs ");
    type_str(&mut s, "@ar");
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw, "Esc hides the popup, the input keeps the focus");
    assert_eq!((s.preview(), s.focus), (None, Focus::Input));
    type_str(&mut s, "r");
    assert!(s.preview().is_none(), "still hidden while that word is typed");
    type_str(&mut s, " @ar");
    assert_eq!(mentioned(&s), ["arreglo-login", "\"notas varias/a b.txt\""], "a new @ word shows its own");
    // Ctrl+Z undoes a completion in one step.
    s.handle(key(K::Tab));
    assert_eq!(s.input, "@src/main.rs @arr @arreglo-login ");
    s.handle(ev(K::Char('z'), M::CONTROL, Kind::Press));
    assert_eq!(s.input, "@src/main.rs @arr @ar");
}

#[test]
fn an_at_inside_a_word_a_command_or_command_mode_shows_no_mentions() {
    let mut s = with_mentions();
    type_str(&mut s, "ana@");
    assert!(s.preview().is_none(), "an e-mail-like word");
    let mut s = with_mentions();
    type_str(&mut s, "/send t-1 @");
    assert!(!matches!(s.preview(), Some(Preview::Mentions { .. })), "a command line keeps its own preview");
    let mut s = commanding();
    s.set_mentions(with_mentions().mentions.clone());
    type_str(&mut s, "@");
    assert!(s.preview().is_none());
    let mut s = typing();
    type_str(&mut s, "@");
    assert!(s.preview().is_none(), "nothing to mention: no popup");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("@".to_owned()), "and Enter sends as before");
}

#[test]
fn the_slash_preview_and_enter_on_a_message_keep_their_rules() {
    // Pinned as they were before mentions: `/pr` + Tab completes the first match with a space, Enter on a half word
    // completes it and runs nothing, Enter on a plain message sends it.
    let mut s = with_mentions();
    type_str(&mut s, "/pr");
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!(s.input, "/provider ");
    let mut s = with_mentions();
    type_str(&mut s, "/mo");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw);
    assert_eq!(s.input, "/model ", "the space waits for its name, as before");
    let mut s = with_mentions();
    type_str(&mut s, "hola");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("hola".to_owned()));
}

// ---- terminal-manager S14: own commands in the `/` preview, and `/prompt`'s fill --------------------------------------

// planet-ornaments: `/planet` remains an independent command.
#[test]
fn the_planet_command_remains_available() {
    let mut s = typing();
    type_str(&mut s, "/planet");
    // Alone, /planet opens its selector (command selectors): the ornaments, each on or off.
    assert_eq!(s.handle(key(K::Enter)), Action::OpenChoice("planet".to_owned()));
}

#[test]
fn own_commands_complete_after_the_built_ins_and_a_complete_one_runs_on_enter() {
    let mut s = typing();
    s.set_own_commands(vec!["deploy".to_owned(), "plantilla".to_owned()]);
    assert!(!s.wants_own_commands());
    type_str(&mut s, "/pl");
    assert!(s.wants_own_commands());
    assert_eq!(listed(&s), ["planet"], "the remaining built-ins first");
    assert!(matches!(s.preview(), Some(Preview::List { ref own, .. }) if own == &["plantilla".to_owned()]));
    s.handle(key(K::Down));
    s.handle(key(K::Down));
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!(s.input, "/plantilla ", "a space waits for its text");
    let mut s = typing();
    s.set_own_commands(vec!["deploy".to_owned()]);
    type_str(&mut s, "/dep");
    assert_eq!(s.handle(key(K::Enter)), Action::Redraw, "a half word completes");
    assert_eq!(s.input, "/deploy ");
    type_str(&mut s, "prod");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("deploy prod".to_owned()));
    let mut s = typing();
    s.set_own_commands(vec!["deploy".to_owned()]);
    type_str(&mut s, "/deploy");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("deploy".to_owned()), "a whole own command runs, as a built-in does");
}

#[test]
fn a_filled_prompt_is_cleaned_typed_at_the_cursor_undone_in_one_step_and_never_sent() {
    let mut s = State::default();
    s.fill("Revisa\r\neste\u{1b}[31m código\n");
    assert_eq!((s.input.as_str(), s.focus), ("Revisa\neste[31m código", Focus::Input), "line breaks kept, control characters gone, the input focused");
    let chip = char::from_u32(0xF0000).unwrap();
    let mut s = typing();
    type_str(&mut s, "ab");
    s.handle(key(K::Left));
    s.fill(&format!("X{chip}Y"));
    assert_eq!((s.input.as_str(), s.cursor), ("aXYb", 3), "at the cursor; a chip sentinel in a file is no chip");
    s.handle(ev(K::Char('z'), M::CONTROL, Kind::Press));
    assert_eq!(s.input, "ab", "one undo step");
}

#[test]
fn the_last_sent_line_is_the_newest_of_the_history() {
    let mut s = typing();
    assert_eq!(s.last_sent(), None);
    s.accepted_message("primero");
    s.accepted_message("segundo");
    assert_eq!(s.last_sent().as_deref(), Some("segundo"));
}

// ---- terminal-manager S14: the `!` prefix (rule 24) ------------------------------------------------------------------

#[test]
fn a_typed_bang_first_makes_a_shell_line_that_enter_hands_over_and_the_history_brings_back() {
    let mut s = typing();
    type_str(&mut s, "!git status");
    assert_eq!(s.input.chars().next(), Some(SHELL_BANG), "the typed `!` is the sentinel");
    assert_eq!(s.text(), "!git status", "drawn and expanded as a `!`");
    assert_eq!(s.handle(key(K::Enter)), Action::Shell("git status".to_owned()));
    assert_eq!(s.input, "", "the input is cleared");
    s.accepted_shell();
    assert_eq!(s.handle(key(K::Up)), Action::Redraw);
    assert_eq!(s.text(), "!git status", "Up brings it back");
    assert_eq!(s.handle(key(K::Enter)), Action::Shell("git status".to_owned()), "with its typed `!`");
    // `!` typed at the start of a line that already has text, after moving there, is typed too.
    let mut s = typing();
    type_str(&mut s, "dir");
    s.handle(key(K::Home));
    type_str(&mut s, "!");
    assert_eq!(s.handle(key(K::Enter)), Action::Shell("dir".to_owned()));
    // On a `!` line, Enter after a `\` sends: a path may end in one.
    let mut s = typing();
    type_str(&mut s, r"!dir C:\");
    assert_eq!(s.handle(key(K::Enter)), Action::Shell(r"dir C:\".to_owned()));
}

#[test]
fn an_empty_multiline_or_chip_bang_line_is_refused_and_left_as_it_was() {
    let mut s = typing();
    type_str(&mut s, "!  ");
    let before = (s.input.clone(), s.cursor);
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_EMPTY));
    assert_eq!((s.input.clone(), s.cursor), before, "nothing of the input changed");
    let mut s = typing();
    type_str(&mut s, "!echo a");
    s.handle(ev(K::Enter, M::SHIFT, Kind::Press));
    type_str(&mut s, "echo b");
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_LINES));
    assert!(s.input.contains('\n'));
    let mut s = typing();
    type_str(&mut s, "!cat ");
    s.paste(&"una línea larga ".repeat(20));
    assert!(s.input.chars().any(|c| chip_index(c).is_some()), "the paste is a chip");
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_CHIP));
}

#[test]
fn a_bang_that_was_not_typed_never_makes_a_shell_line() {
    // A paste (bracketed, the clipboard, or the keystrokes of one the loop reads as a paste).
    let mut s = typing();
    s.paste("!echo pegado");
    assert_eq!(s.input, "!echo pegado", "a plain `!`, no sentinel");
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_NOT_TYPED));
    assert_eq!(s.input, "!echo pegado", "left in the input");
    // A pasted sentinel is dropped like a chip's.
    let mut s = typing();
    s.paste(&format!("{SHELL_BANG}echo"));
    assert_eq!(s.input, "echo");
    // `/prompt`'s text.
    let mut s = typing();
    s.fill("!echo del prompt");
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_NOT_TYPED));
    // A queued message taken back, and the history of a message whose chip began with `!`.
    let mut s = typing();
    s.take_back("!echo en cola");
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_NOT_TYPED));
    let mut s = typing();
    s.accepted_message("!echo de un chip");
    s.handle(key(K::Up));
    assert_eq!(s.handle(key(K::Enter)), Action::ShellRefused(SHELL_NOT_TYPED));
    // A typed sentinel character (no key types it) is nothing.
    let mut s = typing();
    assert_eq!(s.handle(ch(SHELL_BANG)), Action::None);
    assert_eq!(s.input, "");
}

#[test]
fn a_bang_anywhere_else_is_text_as_before() {
    let mut s = typing();
    type_str(&mut s, "hola!");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("hola!".to_owned()));
    let mut s = commanding();
    type_str(&mut s, "!x");
    assert_eq!(s.handle(key(K::Enter)), Action::Command("!x".to_owned()), "command mode keeps it a command");
    let mut s = typing();
    type_str(&mut s, " !no");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit(" !no".to_owned()), "a blank first: a message");
    assert_eq!(State::default().handle(ch('!')), Action::OpenInbox, "in the radar `!` opens the Bandeja");
}

#[test]
fn ctrl_c_stops_a_running_bang_line_after_clearing_the_input_and_before_the_turn() {
    let mut s = typing();
    s.shell = true;
    s.busy = true;
    type_str(&mut s, "texto");
    assert_eq!(s.handle(ctrl_c()), Action::Redraw, "text first: it is cleared");
    assert_eq!(s.handle(ctrl_c()), Action::KillShell, "then the `!` line, before AETHER's turn");
    s.shell = false;
    assert_eq!(s.handle(ctrl_c()), Action::CancelTurn, "then the turn, as before");
    let mut s = State::default();
    s.shell = true;
    assert_eq!(s.handle(ctrl_c()), Action::KillShell, "from the radar too");
    s.shell = false;
    assert_eq!(s.handle(ctrl_c()), Action::QuitArmed, "nothing runs: the quit arms as before");
}

#[test]
fn y_and_n_answer_an_open_question_from_the_radar_too_and_keep_their_other_meaning_without_one() {
    let mut s = State::default();
    s.question = Question::Plain;
    assert_eq!(s.handle(ch('y')), Action::Submit("sí".into()), "navigation focus, plain question");
    assert_eq!(s.handle(ch('n')), Action::Submit("no".into()));
    assert_eq!(s.handle(ev(K::Char('Y'), M::SHIFT, Kind::Press)), Action::CopyCode, "Y still copies");
    // A dangerous question takes only n: its phrase is typed in the input, so y is not an answer.
    let mut s = State::default();
    s.question = Question::Danger;
    assert_eq!(s.handle(ch('y')), Action::CopyReply);
    assert_eq!(s.handle(ch('n')), Action::Submit("no".into()));
    // No question (or one that no longer applies): the keys are what they always were.
    let mut s = State::default();
    assert_eq!(s.handle(ch('y')), Action::CopyReply);
    assert_eq!(s.handle(ch('n')), Action::Manage(Manage::New));
    // With a detail window open the window owns the keys.
    let mut s = State::default();
    s.question = Question::Plain;
    s.window = true;
    assert_ne!(s.handle(ch('y')), Action::Submit("sí".into()));
}

// ---------- chat-suggested-replies: the suggested reply in the input (rule 26) ----------

#[test]
fn tab_on_an_empty_input_copies_the_suggested_reply_and_never_sends_it() {
    let mut s = typing();
    s.ghost = Some("Agrega pruebas para ese caso".into());
    assert_eq!(s.handle(key(K::Tab)), Action::Redraw);
    assert_eq!((s.input.as_str(), s.cursor, s.focus), ("Agrega pruebas para ese caso", "Agrega pruebas para ese caso".len(), Focus::Input));
    // It is a draft: the user edits it, and only their own Enter sends what the input then holds.
    assert_eq!(s.handle(ch('!')), Action::Redraw);
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("Agrega pruebas para ese caso!".into()));
}

#[test]
fn tab_without_a_suggestion_or_with_text_typed_is_what_it_was() {
    // No suggestion: nothing happens, as before.
    let mut s = typing();
    assert_eq!(s.handle(key(K::Tab)), Action::None);
    assert!(s.input.is_empty());
    // Something typed: the draft is the user's, never replaced or extended by the suggestion.
    let mut s = typing();
    s.ghost = Some("sugerencia".into());
    s.handle(ch('h'));
    assert_eq!(s.handle(key(K::Tab)), Action::None);
    assert_eq!(s.input, "h");
    // Command mode keeps its own keys.
    let mut s = typing();
    s.ghost = Some("sugerencia".into());
    s.command_mode = true;
    s.handle(key(K::Tab));
    assert!(!s.input.contains("sugerencia"), "{:?}", s.input);
}

#[test]
fn a_fill_button_chosen_by_digit_only_fills_the_input() {
    // The panel gives suggestions no digit, but a `Choice::Fill` never sends however it is reached.
    let mut s = typing();
    s.choices = vec![Some(Choice::Fill("Explícalo".into()))];
    assert_eq!(s.handle(ch('1')), Action::Redraw);
    assert_eq!(s.input, "Explícalo");
}

// ---------- chat-decision-selector S2a: the digits of the chat's open selector (rule 25) ----------

/// The buttons of an ordinary card: «Sí», «No», «Otra respuesta».
fn card_choices() -> Vec<Option<Choice>> {
    vec![Some(Choice::Send("sí".into())), Some(Choice::Send("no".into())), Some(Choice::Focus)]
}

#[test]
fn a_digit_on_an_empty_input_chooses_that_button_of_the_open_selector() {
    for (digit, sent) in [('1', "sí"), ('2', "no")] {
        let mut s = typing();
        s.choices = card_choices();
        assert_eq!(s.handle(ch(digit)), Action::Submit(sent.into()), "{digit}");
        assert!(s.input.is_empty() && s.focus == Focus::Input, "{digit}: nothing was typed");
    }
    // «Otra respuesta» only keeps the input focused: nothing is sent and nothing is typed.
    let mut s = typing();
    s.choices = card_choices();
    assert_eq!(s.handle(ch('3')), Action::FocusInput);
    assert!(s.input.is_empty() && s.focus == Focus::Input);
    // An option of the model's sends its label, word for word.
    let mut s = typing();
    s.choices = vec![Some(Choice::Send("Publicar ahora".into())), Some(Choice::Send("Esperar a las pruebas".into()))];
    assert_eq!(s.handle(ch('2')), Action::Submit("Esperar a las pruebas".into()));
    // A dangerous card: `1` («Autorizar») sends its phrase, as typing it and Enter would; `2` says «no»; `y`, the yes
    // of an ordinary card, authorizes nothing and is typed.
    let phrase = crate::assistant::policy::MAX_PHRASE;
    let mut s = typing();
    s.question = Question::Danger;
    s.choices = vec![Some(Choice::Send(phrase.into())), Some(Choice::Send("no".into()))];
    assert_eq!(s.handle(ch('1')), Action::Submit(phrase.into()));
    assert!(s.input.is_empty());
    assert_eq!(s.handle(ch('2')), Action::Submit("no".into()));
    assert!(!matches!(s.handle(ch('y')), Action::Submit(_)));
    assert_eq!(s.input, "y", "a dangerous card never takes `y` for a yes");
}

#[test]
fn a_digit_with_no_button_or_with_text_typed_is_typed_text_as_before() {
    // No button for it: a two-button selector leaves `3` alone, and `0` and `4` are never buttons.
    let mut s = typing();
    s.choices = vec![Some(Choice::Focus), Some(Choice::Send("no".into()))];
    for digit in ['3', '0', '4'] {
        assert_eq!(s.handle(ch(digit)), Action::Redraw, "{digit}");
    }
    assert_eq!(s.input, "304");
    // Text already typed: the digit joins it (rule 5).
    let mut s = typing();
    s.choices = card_choices();
    type_str(&mut s, "opción ");
    assert_eq!(s.handle(ch('1')), Action::Redraw);
    assert_eq!(s.input, "opción 1");
    // No selector open: digits are text, as always.
    let mut s = typing();
    type_str(&mut s, "123");
    assert_eq!(s.input, "123");
    // Command mode, AltGr and a held key never choose.
    let mut s = State::default();
    s.choices = card_choices();
    assert_eq!(s.handle(ch('/')), Action::FocusInput);
    assert_eq!(s.handle(ch('1')), Action::Redraw, "command mode: typed");
    assert_eq!(s.input, "1");
    let mut s = typing();
    s.choices = card_choices();
    assert_eq!(s.handle(ev(K::Char('1'), M::CONTROL | M::ALT, Kind::Press)), Action::Redraw, "AltGr types");
    assert_eq!(s.input, "1");
}

#[test]
fn the_digit_of_a_button_that_is_not_on_screen_is_typed_text() {
    // A digit chooses what a click could: a button the last frame showed (`None`: scrolled out of view).
    let mut s = typing();
    s.choices = vec![None, Some(Choice::Send("no".into())), None];
    assert_eq!(s.handle(ch('1')), Action::Redraw);
    assert_eq!(s.input, "1", "typed, nothing sent");
    let mut s = typing();
    s.choices = vec![None, Some(Choice::Send("no".into())), None];
    assert_eq!(s.handle(ch('2')), Action::Submit("no".into()), "the one in view is still chosen");
    // The card's own letters do not depend on the view (rule 18).
    let mut s = typing();
    s.choices = vec![None, None, None];
    s.question = Question::Plain;
    assert_eq!(s.handle(ch('y')), Action::Submit("sí".into()));
}

#[test]
fn the_digits_of_a_selector_on_screen_answer_from_the_radar_too_and_the_others_keep_the_detail_windows() {
    // An open question is answered where the user is (as `y` and `n` of rule 18): from the radar `1` and `2` send.
    for (digit, sent) in [('1', "sí"), ('2', "no")] {
        let mut s = State::default();
        s.choices = card_choices();
        assert_eq!(s.handle(ch(digit)), Action::Submit(sent.into()), "{digit}");
        assert_eq!(s.focus, Focus::Navigation, "{digit}: answering leaves the user in the radar");
    }
    // «Otra respuesta» sends nothing: it takes the user to the input, as `i` would.
    let mut s = State::default();
    s.choices = card_choices();
    assert_eq!(s.handle(ch('3')), Action::FocusInput);
    assert!(s.focus == Focus::Input && s.input.is_empty());
    // A dangerous card from the radar: `1` («Autorizar») sends its phrase, as a click on it would, and `2` says «no».
    let mut s = State::default();
    let phrase = crate::assistant::policy::MAX_PHRASE;
    s.choices = vec![Some(Choice::Send(phrase.into())), Some(Choice::Send("no".into()))];
    assert_eq!(s.handle(ch('1')), Action::Submit(phrase.into()));
    assert!(s.focus != Focus::Input && s.input.is_empty(), "the user stays in the radar and nothing is typed");
    let mut s = State::default();
    s.choices = vec![Some(Choice::Send(phrase.into())), Some(Choice::Send("no".into()))];
    assert_eq!(s.handle(ch('2')), Action::Submit("no".into()));
    // A digit with no button keeps its detail window (rule 9): `4` and `0` always, `3` of a two-button selector.
    for (digit, pane) in [('4', Pane::Message), ('0', Pane::Session)] {
        let mut s = State::default();
        s.choices = card_choices();
        assert_eq!(s.handle(ch(digit)), Action::Window(Win::Open(pane)), "{digit}");
    }
    let mut s = State::default();
    s.choices = vec![Some(Choice::Focus), Some(Choice::Send("no".into()))];
    assert_eq!(s.handle(ch('3')), Action::Window(Win::Open(Pane::Files)));
    // A button the last frame did not show is not chosen: a digit chooses only what a click could.
    let mut s = State::default();
    s.choices = vec![None, Some(Choice::Send("no".into())), None];
    assert_eq!(s.handle(ch('1')), Action::Window(Win::Open(Pane::Subagents)));
    assert_eq!(s.handle(ch('2')), Action::Submit("no".into()));
    // With a detail window open the window owns the digits, as it owns `y` and `n`.
    let mut s = State::default();
    s.choices = card_choices();
    s.window = true;
    assert_eq!(s.handle(ch('1')), State { window: true, ..State::default() }.handle(ch('1')));
    // No selector open: the radar's digits are the detail windows, as always.
    for (digit, pane) in [('1', Pane::Subagents), ('2', Pane::Activity), ('3', Pane::Files), ('4', Pane::Message), ('0', Pane::Session)] {
        assert_eq!(State::default().handle(ch(digit)), Action::Window(Win::Open(pane)), "{digit}");
    }
    // Ctrl+1 is the jump of rule 17 from the empty input too, and the card's own keys are what they were (rule 18).
    let mut s = typing();
    s.choices = card_choices();
    s.question = Question::Plain;
    assert_eq!(s.handle(ev(K::Char('1'), M::CONTROL, Kind::Press)), Action::Jump(1));
    assert_eq!(s.handle(ch('y')), Action::Submit("sí".into()));
    assert_eq!(s.handle(ch('n')), Action::Submit("no".into()));
    assert!(s.input.is_empty());
}

#[test]
fn slash_in_a_modal_starts_a_search_where_letters_are_text_and_esc_clears_it_before_closing() {
    let mut s = with_modal();
    assert_eq!(s.modal_query(), None);
    assert_eq!(s.handle(ch('/')), Action::Redraw);
    assert_eq!(s.modal_query(), Some(""));
    // The shortcut letters are typed into the search instead.
    for c in ['j', 'k', 'h', 'l', 'q'] {
        assert_eq!(s.handle(ch(c)), Action::Redraw, "{c}");
    }
    assert_eq!((s.modal_query(), s.modal), (Some("jkhlq"), Some(Modal::Provider)));
    assert_eq!(s.handle(key(K::Backspace)), Action::Redraw);
    assert_eq!(s.modal_query(), Some("jkhl"));
    // The arrows still move through what is left.
    assert_eq!(s.handle(key(K::Down)), Action::ModalMove(Dir::Down));
    assert_eq!(s.handle(key(K::Up)), Action::ModalMove(Dir::Up));
    // Tab still turns the filter of a launch choice, and the search stays: the two narrow together.
    assert_eq!(s.handle(key(K::Tab)), Action::ModalGroup(true));
    assert_eq!(s.handle(KeyEvent::new(K::BackTab, M::SHIFT)), Action::ModalGroup(false));
    assert_eq!(s.modal_query(), Some("jkhl"));
    // Esc clears the search and keeps the modal; a second Esc closes it.
    assert_eq!(s.handle(key(K::Esc)), Action::Redraw);
    assert_eq!((s.modal_query(), s.modal), (None, Some(Modal::Provider)));
    assert_eq!(s.handle(key(K::Esc)), Action::ModalClose);
    assert_eq!(s.modal, None);
}

#[test]
fn enter_or_another_tab_ends_the_search_and_closing_the_modal_forgets_it() {
    let mut s = with_modal();
    s.handle(ch('/'));
    s.handle(ch('o'));
    assert_eq!(s.handle(key(K::Enter)), Action::ModalChoose);
    assert_eq!(s.modal_query(), None, "the next step opens without the search");
    s.handle(ch('/'));
    s.handle(ch('o'));
    assert_eq!(s.handle(key(K::Right)), Action::ModalTab(true));
    assert_eq!(s.modal_query(), None);
    s.handle(ch('/'));
    s.end_modal_search();
    assert_eq!(s.modal_query(), None);
    s.handle(ch('/'));
    s.close_modal();
    assert_eq!(s.modal_query(), None, "a closed modal keeps no search");
}

#[test]
fn held_keys_keep_typing_and_erasing_the_modal_query() {
    let mut s = with_modal();
    for c in ['/', 'a', 'b'] { s.handle(ch(c)); }
    let mut repeat = ch('b');
    repeat.kind = Kind::Repeat;
    assert_eq!(s.handle(repeat), Action::Redraw);
    assert_eq!(s.modal_query(), Some("abb"));
    let mut erase = key(K::Backspace);
    s.handle(erase);
    erase.kind = Kind::Repeat;
    s.handle(erase);
    s.handle(erase);
    assert_eq!(s.modal_query(), Some(""));
}

/// «Riel · Órbita»: `o` and `O`, with or without Shift, open the detail of the selected agent (and bring an open window
/// back to its overview); Enter stays the selection's key, with which the loop opens the agent's terminal; Esc closes
/// the detail. Typing to AETHER the letter is text. The classic interface keeps `o` for the terminal, `O` for its raw
/// fallback, and an Esc that does nothing.
#[test]
fn with_the_rail_o_in_either_case_opens_the_detail_enter_selects_and_esc_closes_it() {
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    let mut s = State::default();
    let opened: Vec<Action> = [ch('o'), ch('O'), kev(K::Char('O'), M::SHIFT), kev(K::Char('o'), M::SHIFT)].into_iter().map(|key| s.handle(key)).collect();
    let enter = s.handle(key(K::Enter));
    let esc = s.handle(key(K::Esc));
    s.window = true;
    let from_a_window = s.handle(ch('o'));
    s.window = false;
    s.focus = Focus::Input;
    s.handle(ch('o'));
    crate::tui::interface::set(crate::tui::interface::Interface::Classic);
    assert!(opened.iter().all(|action| *action == Action::Window(Win::Overview)), "{opened:?}");
    assert_eq!(enter, Action::Select);
    assert_eq!(esc, Action::Window(Win::Back));
    assert_eq!(from_a_window, Action::Window(Win::Overview));
    assert_eq!(s.input, "o", "in the input the letter is typed");
    let mut classic = State::default();
    assert_eq!(classic.handle(ch('o')), Action::OpenTerminal);
    assert_eq!(classic.handle(kev(K::Char('O'), M::SHIFT)), Action::OpenRawTerminal);
    assert_eq!(classic.handle(key(K::Enter)), Action::Select);
    assert_eq!(classic.handle(key(K::Esc)), Action::None);
}

/// `h` (rule 21): the loop opens what AETHER sent the selected agent in the help window. It scrolls and closes as the
/// help does, and `?` afterwards opens the help itself, not the document left behind.
#[test]
fn a_document_opens_in_the_help_window_closes_like_it_and_never_outlives_it() {
    let mut s = State::default();
    s.open_doc(super::super::handoff::Doc::new("Handoff · x (abc123)".into(), "hola".into(), None));
    assert_eq!((s.modal, s.doc().map(|d| d.text.as_str())), (Some(Modal::Legend), Some("hola")));
    s.help_bounds = (5, 2);
    assert_eq!(s.handle(key(K::Down)), Action::Redraw);
    assert_eq!(s.help_scroll(), 1);
    assert!(!matches!(s.handle(key(K::Esc)), Action::Manage(_)));
    assert_eq!((s.modal, s.doc()), (None, None), "closed: no document is shown");
    assert_eq!(s.handle(ch('?')), Action::OpenHelp);
    assert_eq!((s.modal, s.doc(), s.help_scroll()), (Some(Modal::Legend), None, 0), "the help, at its top");
}

#[test]
fn f2_and_esc_are_the_voice_keys_only_pressed_and_without_modifiers() {
    let key = |code, modifiers, kind| KeyEvent { code, modifiers, kind, state: crossterm::event::KeyEventState::NONE };
    let press = KeyEventKind::Press;
    assert_eq!(voice_key(key(KeyCode::F(2), KeyModifiers::NONE, press)), Some(VoiceKey::Talk));
    assert_eq!(voice_key(key(KeyCode::Esc, KeyModifiers::NONE, press)), Some(VoiceKey::Stop));
    assert_eq!(voice_key(key(KeyCode::F(2), KeyModifiers::CONTROL, press)), None);
    assert_eq!(voice_key(key(KeyCode::F(2), KeyModifiers::NONE, KeyEventKind::Repeat)), None, "a held key does not retrigger");
    assert_eq!(voice_key(key(KeyCode::F(2), KeyModifiers::NONE, KeyEventKind::Release)), None);
    assert_eq!(voice_key(key(KeyCode::F(1), KeyModifiers::NONE, press)), None, "F1 stays the help key");
}

#[test]
fn merge_activity_left_opens_only_the_empty_ordinary_composer() {
    let mut state = typing();
    state.merge_activity = true;
    assert_eq!(state.handle(key(K::Left)), Action::ToggleMergeActivity);
    for event in [ev(K::Left, M::NONE, Kind::Repeat), ev(K::Left, M::NONE, Kind::Release), kev(K::Left, M::SHIFT), kev(K::Left, M::ALT), kev(K::Left, M::CONTROL)] {
        assert_ne!(state.handle(event), Action::ToggleMergeActivity, "{event:?}");
    }
    for text in ["voz é", " ", "/", "@"] {
        let mut draft = typing();
        draft.merge_activity = true;
        type_str(&mut draft, text);
        assert_eq!(draft.handle(key(K::Left)), Action::Redraw);
        assert_eq!(draft.cursor, text.char_indices().last().unwrap().0);
        assert_eq!(draft.input, text);
    }
    let mut command = commanding();
    let mut picker = with_modal();
    let mut help = with_help();
    let mut find = typing();
    find.handle(kev(K::Char('f'), M::CONTROL));
    let mut history = typing();
    history.handle(kev(K::Char('r'), M::CONTROL));
    let mut secret = typing();
    type_str(&mut secret, "/key deepseek");
    assert_eq!(secret.handle(key(K::Enter)), Action::SecretStart);
    let mut filter = State::default();
    filter.handle(ch('f'));
    for state in [&mut command, &mut picker, &mut help, &mut find, &mut history, &mut secret, &mut filter] {
        state.merge_activity = true;
        assert_ne!(state.handle(key(K::Left)), Action::ToggleMergeActivity);
    }
    let mut navigation = State::default();
    navigation.merge_activity = true;
    navigation.window = true;
    assert_ne!(navigation.handle(key(K::Left)), Action::ToggleMergeActivity);
    state.merge_activity = false;
    assert_eq!(state.handle(key(K::Left)), Action::None, "settled activity gives Left back");
    state.merge_activity = true;
    assert_eq!(state.handle(kev(K::Char('o'), M::CONTROL)), Action::ToggleToolDetail);
    assert_eq!(state.handle(kev(K::Char('r'), M::ALT)), Action::DraftMergeAction);
    assert_eq!(state.handle(kev(K::Char('m'), M::ALT)), Action::None);
}

// The person copies the last line of the installer from a browser terminal, which cuts it in several rows.
#[test]
fn the_line_of_a_machine_installer_is_a_command_and_not_a_message() {
    let connect = Action::Command("equipos conectar aether-vm1:abcdef.12345678:fin".into());
    for text in ["aether-vm1:abcdef.12345678:fin", "aether-vm1:abc\ndef.1234\n5678:fin\n", "/equipos conectar aether-vm1:abc def.12345678:fin"] {
        let mut s = typing();
        s.paste(text);
        assert_eq!(s.handle(key(K::Enter)), connect, "{text:?}");
        assert!(s.input.is_empty());
    }
    let mut s = typing();
    s.paste("¿qué hace aether-vm1:?");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("¿qué hace aether-vm1:?".into()));
}

// ---------- rule 27: the form of AETHER's questions ----------

fn answering(form: FormKeys) -> State {
    let mut s = typing();
    s.form = form;
    s
}

#[test]
fn an_open_form_takes_the_plain_keys_of_an_empty_input_and_leaves_the_rest() {
    for code in [K::Enter, K::Esc, K::Up, K::Down, K::Left, K::Right, K::Backspace, K::Char(' '), K::Char('2'), K::Char('q'), K::Char('/')] {
        assert_eq!(answering(FormKeys::Open).handle(key(code)), Action::Form(key(code)), "{code:?}");
    }
    let mut s = answering(FormKeys::Open);
    s.merge_activity = true;
    assert_eq!(s.handle(key(K::Left)), Action::Form(key(K::Left)), "before the pinned activity");
    s.question = Question::Plain;
    s.choices = vec![Some(Choice::Focus), Some(Choice::Focus)];
    assert_eq!(s.handle(ch('1')), Action::Form(ch('1')), "before the selector's digits");
    assert_eq!(answering(FormKeys::Open).handle(ev(K::Char('x'), M::CONTROL, Kind::Press)), Action::CancelTurn);
    assert!(!matches!(answering(FormKeys::Open).handle(key(K::F(1))), Action::Form(_)));
    assert!(!matches!(answering(FormKeys::Open).handle(ctrl_c()), Action::Form(_)));
    assert!(!matches!(answering(FormKeys::Open).handle(key(K::PageUp)), Action::Form(_)));
}

#[test]
fn a_message_being_written_goes_on_unless_the_form_was_clicked() {
    let mut s = typing();
    type_str(&mut s, "hola");
    s.form = FormKeys::Open;
    assert_eq!(s.handle(ch('!')), Action::Redraw);
    assert_eq!(s.input, "hola!");
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("hola!".into()));
    let mut s = typing();
    type_str(&mut s, "hola");
    s.form = FormKeys::Taken;
    assert_eq!(s.handle(ch('2')), Action::Form(ch('2')));
    assert_eq!(s.input, "hola", "the draft is still there");
}

#[test]
fn a_hidden_form_only_takes_enter_on_an_empty_line_and_one_not_seen_yet_takes_nothing() {
    assert_eq!(answering(FormKeys::Hidden).handle(key(K::Enter)), Action::Form(key(K::Enter)));
    let mut s = answering(FormKeys::Hidden);
    assert_eq!(s.handle(ch('a')), Action::Redraw);
    assert_eq!(s.handle(key(K::Enter)), Action::Submit("a".into()));
    let mut s = answering(FormKeys::None);
    assert_eq!(s.handle(ch('2')), Action::Redraw);
    assert_eq!(s.input, "2");
}

#[test]
fn the_form_takes_no_key_outside_the_input_and_no_line_break_of_a_paste() {
    let mut radar = State::default();
    radar.form = FormKeys::Open;
    assert!(!matches!(radar.handle(key(K::Down)), Action::Form(_)));
    let mut s = answering(FormKeys::Open);
    s.burst_break = true;
    assert_eq!(s.handle(key(K::Enter)), Action::None);
}

#[test]
fn codigo_command_opens_masked_cloud_auth_secret_and_wipe_submitted_clears_buffers() {
    for cmd in ["/codigo", "/código", "/CODIGO", "/CÓDIGO"] {
        let mut s = typing();
        type_str(&mut s, cmd);
        assert_eq!(s.handle(key(K::Enter)), Action::SecretStart, "{cmd}");
        assert_eq!(s.secret_target, Some(SecretTarget::CloudAuth), "{cmd}");
        assert!(s.secret_is_empty());
        assert_eq!(SecretTarget::CloudAuth.label(), "login en la nube");
    }
    assert_eq!(SecretTarget::from_arg("cloud-auth"), None);
    assert_eq!(SecretTarget::from_arg("codigo"), None);

    // Trailing argument after `/codigo` is refused without becoming a chat message or saving history.
    let mut refused = typing();
    type_str(&mut refused, "/codigo 4/0AX4SecretCode");
    assert!(matches!(refused.handle(key(K::Enter)), Action::ShellRefused(msg) if msg.contains("/codigo")));
    assert!(refused.secret.is_none());
    assert!(refused.undo.is_empty());

    // `wipe_submitted` clears retained submitted draft, chips, undo, and paste history.
    let mut submitted = typing();
    submitted.paste("4/0AX4XfWh_SecretVerificationCode99");
    assert_eq!(submitted.handle(key(K::Enter)), Action::Submit("4/0AX4XfWh_SecretVerificationCode99".into()));
    assert!(submitted.submitted.is_some());
    submitted.wipe_submitted();
    assert!(submitted.submitted.is_none());
    assert!(submitted.sent_written.is_none());
    assert!(submitted.undo.is_empty());
    assert!(submitted.pasted.is_empty());
    submitted.restore_submitted("");
    assert!(submitted.input.is_empty());
}
