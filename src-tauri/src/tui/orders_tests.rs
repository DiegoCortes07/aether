//! The list of orders of the chat (`chat::orders`) in the loop: a click on it and Ctrl+T, with what is under it and what
//! goes over it.
use super::*;
use crate::aether::AetherEvent;
use crate::tui::chat::orders::tests::two;
use crate::tui::interface::Interface;

const SIZE: (u16, u16) = (160, 50);

/// The loop over `script` with `panel` in an interface, as its last frame was.
fn played(which: Interface, panel: Panel, script: Vec<Event>) -> Terminal<TestBackend> {
    interface::set(which);
    // What the engine said is on screen before the first event.
    let mut queue: VecDeque<Option<Event>> = [None, None].into_iter().chain(script.into_iter().map(Some)).chain([None, Some(ctrl_c())]).collect();
    let mut terminal = Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).unwrap();
    run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front().flatten())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    interface::set(Interface::Classic);
    terminal
}

fn click((x, y): (u16, u16)) -> Vec<Event> {
    [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)].map(|kind| pointer_at(kind, x, y)).into()
}

fn ctrl(code: KeyCode) -> Event { Event::Key(key(code, KeyModifiers::CONTROL, KeyEventKind::Press)) }
fn ctrl_t() -> Event { ctrl(KeyCode::Char('t')) }

/// A chat longer than the screen with the two orders of the design, the list closed.
fn ordered() -> Panel { long_chat().with_orders(&two()) }

#[test]
fn a_click_on_its_header_and_ctrl_t_open_and_close_it_in_every_interface() {
    for which in Interface::ALL {
        let run = |script: Vec<Event>| played(which, ordered(), script);
        let closed = run(vec![]);
        let header = shown_at(&closed, "2 encargos");
        let closed = screen(&closed);
        assert!(closed.contains("de 10 ▾") && !closed.contains("▸ Buscar archivos"), "{which:?}\n{closed}");
        let opened = run(click(header));
        let again = shown_at(&opened, "2 encargos");
        let opened = screen(&opened);
        assert!(opened.contains("de 10 ▴") && opened.contains("▸ Buscar archivos más rápido"), "{which:?}\n{opened}");
        assert_eq!(screen(&run(vec![ctrl_t()])), opened, "{which:?}");
        // Closed again, all of the screen is as it was: the keys did not move and nothing under it heard the click.
        for twice in [[click(header), click(again)].concat(), vec![ctrl_t(), ctrl_t()]] {
            assert_eq!(screen(&run(twice)), closed, "{which:?}");
        }
    }
}

#[test]
fn whoever_writes_goes_on_writing() {
    let run = |script: Vec<Vec<Event>>| played(Interface::Rail, ordered(), script.concat());
    let write = vec![press(KeyCode::Char('i'))];
    let header = shown_at(&run(vec![write.clone(), chars("hola")]), "2 encargos");
    let frame = screen(&run(vec![write.clone(), chars("hola"), click(header), chars(" y")]));
    assert!(frame.contains("hola y") && frame.contains("de 10 ▴"), "{frame}");
    let frame = screen(&run(vec![write, chars("hola"), click(header), chars(" y"), vec![ctrl_t()], chars(" adiós")]));
    assert!(frame.contains("hola y adiós") && frame.contains("de 10 ▾"), "{frame}");
}

#[test]
fn a_click_on_another_order_shows_its_steps() {
    let run = |script: Vec<Vec<Event>>| played(Interface::Rail, ordered(), script.concat());
    let open = run(vec![vec![ctrl_t()]]);
    assert!(screen(&open).contains("✓ Arreglar las cuotas"), "{}", screen(&open));
    let frame = screen(&run(vec![vec![ctrl_t()], click(shown_at(&open, "▸ Buscar archivos"))]));
    for words in ["▾ Buscar archivos más rápido", "○ Pasar las pruebas", "▸ Cuotas, avisos y ajustes"] { assert!(frame.contains(words), "{words}\n{frame}"); }
    assert!(!frame.contains("Arreglar las cuotas"), "{frame}");
}

/// What the list covers takes neither the click nor the pointer, and the wheel there still moves the conversation.
#[test]
fn nothing_under_it_hears_the_pointer() {
    let run = |orders: bool, script: Vec<Vec<Event>>| {
        let engine = Arc::new(Asker { said: Default::default(), question: Default::default() });
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(AetherEvent::Say { text: "¿Cuándo publico?".into(), is_final: true }).unwrap();
        tx.send(AetherEvent::Options { options: ["Publicar ahora", "Esperar", "Mañana"].map(String::from).into() }).unwrap();
        for n in 0..40 { tx.send(AetherEvent::Say { text: format!("línea {n}"), is_final: true }).unwrap(); }
        let panel = Panel::new(engine.clone(), rx);
        let panel = if orders { panel.with_orders(&two()) } else { panel };
        let terminal = played(Interface::Rail, panel, script.concat());
        let said = engine.said.lock().unwrap().clone();
        (terminal, said)
    };
    let top = vec![ctrl(KeyCode::Home)];
    let (bare, _) = run(false, vec![top.clone()]);
    let button = shown_at(&bare, "Mañana");
    assert_eq!(run(false, vec![top.clone(), click(button)]).1, ["Mañana"]);
    // With the list open the oldest rows stop below it: so many notches of the wheel over it put them where they were.
    let under = vec![pointer_at(MouseEventKind::ScrollDown, button.0, button.1); 5];
    let (covered, _) = run(true, vec![vec![ctrl_t()], top.clone(), under.clone()]);
    let left = shown_at(&covered, "2 encargos").0 - 5;
    for (x, y) in (0..SIZE.1).flat_map(|y| (0..left).map(move |x| (x, y))) {
        assert_eq!(covered.backend().buffer()[(x, y)].symbol(), bare.backend().buffer()[(x, y)].symbol(), "the cell {x},{y} beside it");
    }
    assert!(!screen(&covered).contains("Mañana"), "{}", screen(&covered));
    let (pressed, said) = run(true, vec![vec![ctrl_t()], top, under, click(button)]);
    assert!(said.is_empty() && screen(&pressed).contains("NORMAL"), "{said:?}\n{}", screen(&pressed));

    // What can be done with the answer under the pointer is offered on what the list leaves of its row.
    let open = run(true, vec![vec![ctrl_t()]]).0;
    let (x, y) = shown_at(&open, "línea 32");
    let pointed = |x: u16| run(true, vec![vec![ctrl_t(), pointer_at(MouseEventKind::Moved, x, y)]]).0;
    let (on_answer, on_list) = (pointed(x), pointed(x + 60));
    assert!(screen(&on_answer).contains('⧉'), "{}", screen(&on_answer));
    for (x, y) in (4..19).flat_map(|y| (left..left + 61).map(move |x| (x, y))) {
        assert_eq!(on_answer.backend().buffer()[(x, y)].symbol(), open.backend().buffer()[(x, y)].symbol(), "the cell {x},{y} of the list");
    }
    assert_eq!(screen(&on_list), screen(&open), "over the list there is no answer to point at");
}

#[test]
fn a_press_on_it_selects_nothing() {
    let open = played(Interface::Rail, ordered(), vec![ctrl_t()]);
    let (x, y) = shown_at(&open, "Limpiar los ajustes");
    let drag = vec![ctrl_t(), pointer_at(MouseEventKind::Down(MouseButton::Left), x, y), pointer_at(MouseEventKind::Up(MouseButton::Left), x - 40, y + 2)];
    clipboard::set("antes").unwrap();
    played(Interface::Rail, ordered(), drag.clone());
    assert_eq!(clipboard::get().unwrap().as_deref(), Some("antes"));
    played(Interface::Rail, long_chat(), drag);
    assert_ne!(clipboard::get().unwrap().as_deref(), Some("antes"), "without the list the same gesture copies what it goes over");
}

/// Horizonte opens the list of agents over the right side of the chat: this one hangs beside it, and the click with it.
#[test]
fn beside_the_list_of_agents_it_takes_the_click_where_it_is_drawn() {
    let run = |script: Vec<Vec<Event>>| played(Interface::Horizon, ordered(), script.concat());
    let write = vec![press(KeyCode::Char('i'))];
    let (navigating, writing) = (shown_at(&run(vec![]), "2 encargos"), shown_at(&run(vec![write.clone()]), "2 encargos"));
    assert_eq!((writing.0 - navigating.0, writing.1), (39, navigating.1));
    for (before, header) in [(vec![], navigating), (write, writing)] {
        let frame = screen(&run(vec![before, click(header)]));
        assert!(frame.contains("de 10 ▴"), "{header:?}\n{frame}");
    }
}

/// Whatever opens over the chat is over the list too, and takes what is done on it.
#[test]
fn a_window_over_it_takes_the_click() {
    use crate::tui::detail::tests::{fleet, NOW};
    // The help.
    let header = shown_at(&played(Interface::Rail, ordered(), vec![]), "2 encargos");
    let frame = screen(&played(Interface::Rail, ordered(), [vec![press(KeyCode::Char('?'))], click(header), vec![press(KeyCode::Esc)]].concat()));
    assert!(frame.contains("de 10 ▾"), "{frame}");

    // The detail of an agent.
    interface::set(Interface::Rail);
    let run = |script: Vec<Event>| {
        let shift = crate::collector::now_ms() - NOW;
        let mut offered = Some(fleet().into_iter().map(|mut event| { event.ts += shift; event }).collect::<Vec<_>>());
        let mut queue: VecDeque<Event> = script.into();
        let mut terminal = Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).unwrap();
        run_loop_chat(
            &mut terminal, one_at_a_time(|| Ok(Some(queue.pop_front().unwrap_or_else(ctrl_c)))), || None,
            |_| Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: offered.take() }), Some(ordered()), || {}, || {},
        ).unwrap();
        terminal
    };
    let other = shown_at(&run(vec![ctrl_t()]), "▸ Buscar archivos");
    let detail = vec![ctrl_t(), press(KeyCode::Char('o'))];
    let frame = screen(&run(detail.clone()));
    assert!(frame.contains("╭ Detalle") && !frame.contains("▸ Buscar archivos") && frame.contains("de 10 ▴"), "it covers the lower part of the list\n{frame}");
    // The click opens one of its windows. Each Esc goes back one, and then does nothing.
    let frame = screen(&run([detail, click(other), vec![press(KeyCode::Esc); 4]].concat()));
    assert!(!frame.contains("╭ Detalle") && frame.contains("▸ Buscar archivos"), "{frame}");

    // The suggestions of a command, in a low chat.
    let area = Rect::new(0, 0, 100, 20);
    let mut state = State::default();
    for c in ['i', '/'] { state.handle(key(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Press)); }
    let panel = ordered();
    Terminal::new(TestBackend::new(area.width, area.height)).unwrap().draw(|f| render_board_chat(f, &state, None, None, &Picker::default(), Some(&panel))).unwrap();
    let Screen::Panels(p) = screen_for(area, &state) else { panic!("too small") };
    let list = panel.orders_area(chat_inside(&p)).unwrap();
    let preview = state.preview().unwrap();
    let both = list.intersection(layout::preview_area_with_width(&p, preview.rows(), preview.popup_width()).unwrap());
    assert!(!both.is_empty(), "{list:?}");
    assert!(!on_orders(&p, &state, None, &panel, both.as_position()) && on_orders(&p, &state, None, &panel, Position::new(list.right() - 2, list.y + 1)));
    interface::set(Interface::Classic);
}

/// With no room beside the chat the inspector covers the list. A window of the detail puts the chat in its place again.
#[test]
fn under_the_inspector_it_takes_neither_the_click_nor_its_key() {
    use crate::tui::{detail::tests::{board_of, fleet}, keys::{Pane, Win}};
    interface::set(Interface::Rail);
    // So high that the window is under the list.
    let area = Rect::new(0, 0, 120, 60);
    let (mut board, mut panel, mut state) = (board_of(fleet()), ordered(), State::default());
    state.inspector = inspector::View::Agent;
    let Screen::Panels(p) = screen_for(area, &state) else { panic!("too small") };
    // Whether it is on screen, whether a press there is on it and whether its key opens it.
    let mut look = |board: &Board| {
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal.draw(|f| render_board_chat(f, &state, None, board.content(), &Picker::default(), Some(&panel))).unwrap();
        let list = panel.orders_area(chat_inside(&p)).unwrap();
        let hit = on_orders(&p, &state, board.content(), &panel, Position::new(list.right() - 2, list.y + 1));
        panel.orders.toggle();
        (screen(&terminal).contains("2 encargos"), hit, panel.orders_area(chat_inside(&p)).unwrap().height > list.height)
    };
    assert_eq!(look(&board), (false, false, false));
    board.window(Win::Open(Pane::Session), (96, 26));
    assert!(board.window_open());
    assert_eq!(look(&board), (true, true, true));
    interface::set(Interface::Classic);
}

/// Nothing in it moves by itself: while the orders say the same the screen is drawn as often as without them.
#[test]
fn nothing_is_drawn_again_for_it() {
    let draws = |panel: Panel| {
        let (mut queue, mut draws) = (VecDeque::from(vec![None; 8]), 0);
        let mut terminal = Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).unwrap();
        run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.pop_front().unwrap_or_else(|| Some(ctrl_c())))), || None, |_| None, Some(panel), || {}, || draws += 1).unwrap();
        draws
    };
    assert_eq!(draws(ordered()), draws(long_chat()));
}
