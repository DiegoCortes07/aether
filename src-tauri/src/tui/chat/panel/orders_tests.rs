//! The list of orders over the conversation (`chat::orders`): what is under it stays as it was, and whatever moves the
//! view leaves what it brings below it.
use super::*;
use crate::tui::chat::orders::tests::two;
use crate::tui::interface::{set, Interface};
use ratatui::buffer::Buffer;

const SIZE: (u16, u16) = (100, 40);

/// `test` with «Riel · Órbita», where the conversation has the whole chat but its first row.
fn rail<T>(test: impl FnOnce() -> T) -> T {
    set(Interface::Rail);
    let out = test();
    set(Interface::Classic);
    out
}

/// One frame of the chat alone in `w`×`h` cells, and the ones the list covers in it.
fn frame(panel: &Panel, (w, h): (u16, u16)) -> (Buffer, Option<Rect>) {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| crate::tui::chat::render(f, f.area(), panel)).unwrap();
    (terminal.backend().buffer().clone(), panel.orders_area(Rect::new(0, 0, w, h)))
}

/// The rows of the conversation in sight: the ones below the list, or all of them without it.
fn below(panel: &Panel) -> Vec<String> {
    let (buf, over) = frame(panel, SIZE);
    let area = panel.transcript_area(buf.area).unwrap();
    let top = over.map_or(area.y, |over| over.bottom().max(area.y));
    (top..area.bottom()).map(|y| (area.x..area.right()).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

/// `panel` with the two orders of the design and every step of the first one on screen.
fn open(panel: Panel) -> Panel {
    let mut panel = panel.with_orders(&two());
    panel.orders.toggle();
    panel
}

/// So many questions, each with an answer of some rows.
fn asked(turns: usize) -> Panel {
    let said = (0..turns).flat_map(|n| [turn("user", &format!("pregunta número {n}")), turn("aether", "uno\n\ndos\n\ntres\n\ncuatro")]);
    fixture(said.collect(), false).2
}

/// That the first rows in sight are the ones of question `n`.
fn leads(panel: &Panel, n: usize) {
    let rows = below(panel);
    assert!(rows[0].trim_start().starts_with('▄') && rows[1].contains(&format!("pregunta número {n} ")), "question {n}: {rows:#?}");
}

#[test]
fn the_conversation_under_it_keeps_its_rows_its_width_and_its_place() {
    for which in [Interface::Rail, Interface::Classic] {
        set(which);
        for (w, h) in [30, 44, 60, 120, 200].into_iter().flat_map(|w| [8, 20, 50].map(|h| (w, h))) {
            for (unfolded, up) in [(false, 0), (true, 0), (false, 7), (true, 7)] {
                let case = format!("{which:?} {w}x{h}, open: {unfolded}, {up} rows up");
                let mut bare = long_chat();
                let mut panel = long_chat().with_orders(&two());
                if unfolded { panel.orders.toggle(); }
                for panel in [&mut bare, &mut panel] {
                    // The first frame tells it how large its view is.
                    frame(panel, (w, h));
                    panel.scroll_by(up);
                }
                let ((before, none), (after, over)) = (frame(&bare, (w, h)), frame(&panel, (w, h)));
                assert!(none.is_none());
                assert_eq!(panel.scroll_offset(), bare.scroll_offset(), "{case}");
                assert!(panel.rendered_rows() == bare.rendered_rows(), "{case}: laid out as without it");
                // Scrolled up, the footer says which turn is the first one in sight, which is another one.
                let rows = if up > 0 { h - 1 } else { h };
                for (x, y) in (0..rows).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|at| !over.is_some_and(|over| over.contains((*at).into()))) {
                    assert_eq!(after[(x, y)], before[(x, y)], "{case}: the cell {x},{y}");
                }
                // The figure of the classic interface leaves no rows for it in the lowest one.
                assert_eq!(over.is_some(), w >= 44 && (which == Interface::Rail || h > 8), "{case}");
                let Some(over) = over else { continue };
                assert!(over.right() == w && over.bottom() < h, "{case}: {over:?} is in the corner and off the footer");
                let corner = |x: u16, y: u16| after[(x, y)].symbol();
                assert_eq!([corner(over.x + 1, over.y), corner(w - 1, over.y), corner(over.x + 1, over.bottom() - 1), corner(w - 1, over.bottom() - 1)], ["╭", "╮", "╰", "╯"], "{case}");
            }
        }
    }
    set(Interface::Classic);
}

#[test]
fn a_jump_between_questions_leaves_each_one_below_it() {
    rail(|| {
        let mut panel = open(asked(12));
        frame(&panel, SIZE);
        // At the last one it stays.
        for n in (0..=10).rev().chain([0, 0]) {
            panel.scroll(Scroll::PreviousQuestion);
            leads(&panel, n);
        }
        for n in 1..=10 {
            panel.scroll(Scroll::NextQuestion);
            leads(&panel, n);
            // The footer tells the turn that is being read, not the one that is under the list.
            let (buf, _) = frame(&panel, SIZE);
            let footer: String = (0..SIZE.0).map(|x| buf[(x, SIZE.1 - 1)].symbol()).collect();
            assert!(footer.contains(&format!("turno {} de 12", n + 1)), "{footer}");
        }
    });
}

/// The first message is often the one that made the order: it can be read with the list open too.
#[test]
fn the_oldest_row_can_be_brought_below_it() {
    rail(|| {
        let mut panel = open(asked(12));
        frame(&panel, SIZE);
        panel.scroll(Scroll::Top);
        leads(&panel, 0);
        // Once it closes or goes away the view goes back to where the conversation starts.
        panel.orders.toggle();
        leads(&panel, 0);
        panel.orders = Default::default();
        leads(&panel, 0);
        // A conversation that fits has nothing to scroll, unless the list covers part of it.
        for air in [0, 2] {
            let height = |panel: &Panel| panel.rendered_rows().len() as u16 + 2 + air;
            let (mut bare, mut panel) = (asked(2), open(asked(2)));
            frame(&bare, SIZE);
            let size = (SIZE.0, height(&bare));
            frame(&bare, size);
            bare.scroll(Scroll::Top);
            assert_eq!((bare.can_scroll(), bare.scroll_offset()), (false, 0), "{air}");
            let covered = usize::from(frame(&panel, size).1.unwrap().height);
            assert_eq!((panel.can_scroll(), panel.scroll_offset()), (true, 0), "{air}");
            panel.scroll(Scroll::Top);
            let (buf, over) = frame(&panel, size);
            assert_eq!(panel.scroll_offset(), covered - usize::from(air));
            let first: String = (0..size.0).map(|x| buf[(x, over.unwrap().bottom() + 1)].symbol()).collect();
            assert!(first.contains("pregunta número 0 "), "{air}: {first}");
        }
    });
}

#[test]
fn no_row_goes_by_unseen_page_after_page() {
    rail(|| {
        let mut panel = open(long_chat());
        let mut seen = below(&panel);
        while panel.scroll_offset() < panel.max_scroll() {
            panel.scroll(Scroll::PageUp);
            seen.extend(below(&panel));
        }
        for n in 0..30 { assert!(seen.iter().any(|row| row.contains(&format!("mensaje número {n} con"))), "{n}"); }
    });
}

#[test]
fn what_is_looked_for_is_brought_below_it() {
    rail(|| {
        let mut panel = open(long_chat());
        frame(&panel, SIZE);
        let has = |panel: &Panel, row: usize, n: usize| {
            let rows = below(panel);
            assert!(rows[row].contains(&format!("mensaje número {n} con")), "{n}: {rows:#?}");
        };
        // The search, and the passage that a quote came from.
        panel.set_find(Some("número 3 con"));
        has(&panel, 0, 3);
        panel.set_find(None);
        panel.scroll(Scroll::Bottom);
        panel.jump_quote(Some("mensaje número 5 con"));
        has(&panel, 0, 5);
        // The message chosen with Alt+M, one after another.
        panel.scroll(Scroll::Bottom);
        for n in (0..30).rev() {
            assert!(panel.pick_previous());
            let rows = below(&panel);
            assert!(rows.iter().any(|row| row.contains('▎') && row.contains(&format!("mensaje número {n} con"))), "{n}: {rows:#?}");
        }
        panel.unpick();
        // A title out of sight, and then again with it in sight, where it stays.
        panel.scroll(Scroll::Bottom);
        let oldest = panel.rendered_rows().len() - 1;
        panel.keep_row(oldest, 1, false, |_| {});
        has(&panel, 1, 0);
        let there = panel.scroll_offset();
        for toggle in [false, true] {
            panel.keep_row(oldest, 1, toggle, |_| {});
            assert_eq!(panel.scroll_offset(), there, "{toggle}");
        }
    });
}

#[test]
fn a_long_message_opens_and_closes_in_its_place() {
    rail(|| {
        let long = (0..40).map(|n| format!("línea {n}.")).collect::<Vec<_>>().join("\n");
        let answer = || turn("aether", "uno\n\ndos\n\ntres\n\ncuatro");
        let mut panel = open(fixture(vec![turn("user", &long), answer(), turn("user", "otra"), answer()], false).2);
        frame(&panel, SIZE);
        panel.scroll(Scroll::Top);
        let first = |panel: &Panel| assert!(below(panel)[1].contains("línea 0."), "{:#?}", below(panel));
        first(&panel);
        let rows = panel.rendered_rows().len();
        assert!(panel.fold_user(None));
        assert!(panel.rendered_rows().len() > rows, "it opened");
        first(&panel);
        assert!(panel.fold_user(None));
        assert_eq!(panel.rendered_rows().len(), rows, "and closed");
        first(&panel);
    });
}

/// A button under the list is not on the screen: no click is on it, and no digit chooses it.
#[test]
fn a_button_under_it_is_not_chosen() {
    rail(|| {
        let labels = ["Publicar ahora", "Esperar a las pruebas", "Dejarlo para mañana"];
        let (_fake, tx, mut panel) = fixture(vec![], false);
        offer(&tx, "¿Publico ya?", &labels);
        for n in 0..40 { tx.send(AetherEvent::Say { text: format!("línea {n}"), is_final: true }).unwrap(); }
        for _ in 0..10 { panel.poll(); }
        let inner = Rect::new(0, 0, SIZE.0, SIZE.1);
        let every = labels.map(|label| Some(sends(label)));
        frame(&panel, SIZE);
        panel.scroll(Scroll::Top);
        frame(&panel, SIZE);
        assert_eq!(panel.choices_on_screen(inner), every);
        // The same view, with the list open over its first rows: the last button is under it, and part of the second one.
        let mut panel = open(panel);
        let over = frame(&panel, SIZE).1.unwrap();
        assert_eq!(panel.choices_on_screen(inner), [every[0].clone(), every[1].clone(), None]);
        let buttons = panel.buttons(inner);
        assert!(buttons.len() == 2 && buttons.iter().all(|(cells, _)| !cells.intersects(over)), "{buttons:?} under {over:?}");
        // Below it, each one can be chosen again.
        panel.scroll(Scroll::Top);
        frame(&panel, SIZE);
        assert_eq!(panel.choices_on_screen(inner), every);
    });
}

/// An engine with the database of the orders.
struct Stored(Arc<Memory>);

impl Engine for Stored {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
    fn cancel(&self) {}
    fn live_memory(&self) -> Option<Arc<Memory>> { Some(self.0.clone()) }
}

#[test]
fn the_orders_of_the_database_come_by_themselves_and_their_thread_ends_with_the_chat() {
    let soon = |what: &str, done: &mut dyn FnMut() -> bool| {
        let since = Instant::now();
        while !done() {
            assert!(since.elapsed() < std::time::Duration::from_secs(20), "{what}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let (_tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(Stored(memory.clone())), rx);
    panel.watch_orders();
    assert!(frame(&panel, SIZE).1.is_none());
    memory.order_create(&two()[0], crate::collector::now_ms()).unwrap();
    let mut told = false;
    soon("the order was not shown", &mut || {
        told = panel.poll();
        frame(&panel, SIZE).1.is_some()
    });
    assert!(told, "the screen is drawn again for it");
    assert!(!panel.poll() && !panel.moving(), "once, and nothing in it goes on moving");
    drop(panel);
    soon("its thread outlived the chat", &mut || Arc::weak_count(&memory) == 0);
}
