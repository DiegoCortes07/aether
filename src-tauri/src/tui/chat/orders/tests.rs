use super::*;
use ratatui::buffer::Cell;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// An order as the database gives it. Of each step, its title, its state and its note.
pub(in crate::tui) fn order(id: &str, title: &str, status: &str, steps: &[(&str, &str, &str)]) -> Order {
    let steps: Vec<Value> = steps.iter().enumerate()
        .map(|(n, (title, state, note))| json!({ "id": format!("p{n}"), "title": title, "state": state, "note": note, "work": { "kind": "join" } })).collect();
    serde_json::from_value(json!({
        "id": id, "title": title, "repo": "C:/repos/app", "grant": { "words": "", "land": "apart", "build": false },
        "steps": steps, "status": status, "createdMs": 1,
    })).unwrap()
}

/// The two orders of the approved design (docs/prototipos/lista-de-encargos.html), half way.
pub(in crate::tui) fn two() -> Vec<Order> {
    vec![
        order("cuotas", "Cuotas, avisos y ajustes", "working", &[
            ("Arreglar las cuotas", "done", "4 archivos cambiados"), ("Avisar cuando termine una tarea", "done", ""),
            ("Limpiar los ajustes", "done", ""), ("Juntar las tres ramas", "done", ""),
            ("Compilar y probar en la nube", "working", "1.204 de 3.100 pruebas"),
            ("Dejarlo en develop", "pending", ""), ("Traer el programa a este PC", "pending", ""),
        ]),
        order("buscar", "Buscar archivos más rápido", "working", &[
            ("Buscar archivos más rápido", "working", "2 archivos cambiados"), ("Pasar las pruebas", "pending", ""), ("Dejarlo en la rama buscador", "pending", ""),
        ]),
    ]
}

/// The first of them when it begins, with an agent on each of its tasks.
pub(in crate::tui) fn begun() -> Order {
    let mut order = order("cuotas", "Cuotas, avisos y ajustes", "working", &[
        ("Arreglar las cuotas", "working", "leyendo el código"), ("Avisar cuando termine una tarea", "working", "leyendo el código"),
        ("Limpiar los ajustes", "working", "leyendo el código"), ("Juntar las tres ramas", "pending", ""), ("Compilar y probar en la nube", "pending", ""),
        ("Dejarlo en develop", "pending", ""), ("Traer el programa a este PC", "pending", ""),
    ]);
    for (step, program) in order.steps.iter_mut().zip(["claude", "codex", "gentle-shell"]) { works(step, program); }
    order
}

/// An agent of that program is at work on the step.
fn works(step: &mut Step, program: &str) {
    step.runs.push(serde_json::from_value(json!({
        "mission": "m", "errand": { "kind": "task" }, "program": program, "tree": { "branch": "b", "path": "p", "base": "c" }, "phase": "working", "sinceMs": 1,
    })).unwrap());
}

/// The same with the first one waiting for the user.
pub(in crate::tui) fn asking() -> Vec<Order> {
    let mut orders = two();
    asks(&mut orders[0].steps[4], "3 intentos; necesito que elijas", "**No pasan las pruebas.** ¿Qué hago?");
    orders
}

fn asks(step: &mut Step, note: &str, text: &str) {
    (step.state, step.note) = (State::Asking, note.into());
    step.question = serde_json::from_value(json!({ "asks": "trouble", "text": text, "options": [], "askedMs": 5 })).unwrap();
}

/// An order with every step done, or left out, at that moment.
fn ended(mut order: Order, status: Status, at: u64) -> Order {
    for step in order.steps.iter_mut().filter(|step| !step.state.is_over()) {
        (step.state, step.note) = if status == Status::Done { (State::Done, String::new()) } else { (State::Dropped, "cancelado".into()) };
    }
    (order.status, order.ended_ms) = (status, Some(at));
    order
}

fn open(orders: &[Order]) -> List {
    let mut list = List::of(orders);
    list.toggle();
    list
}

/// Where the conversation is: not in the corner of the screen.
fn body(width: u16, height: u16) -> Rect { Rect::new(3, 2, width, height) }

/// A conversation full of marked letters with the box over it.
fn over(list: &List, body: Rect) -> Buffer {
    let mut buf = Buffer::filled(Rect::new(0, 0, body.right() + 2, body.bottom() + 2), Cell::new("x"));
    buf.set_style(buf.area, Style::new().add_modifier(Modifier::UNDERLINED));
    if let Some(look) = list.place(body, 0) { look.render(&mut buf); }
    buf
}

/// The rows of the box, from border to border. None when it is not there.
fn shown(list: &List, body: Rect) -> Vec<String> {
    let buf = over(list, body);
    let Some(area) = list.area(body) else { return Vec::new() };
    (area.y..area.bottom()).map(|y| (area.x + 1..area.right()).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

/// What its rows say, without the border nor the blanks at their end.
fn said(list: &List, body: Rect) -> Vec<String> {
    let rows = shown(list, body);
    rows.get(1..rows.len().max(1) - 1).unwrap_or_default().iter().map(|row| row.trim_matches('│')[1..].trim_end().to_owned()).collect()
}

/// The cell where `text` starts.
fn at(buf: &Buffer, text: &str) -> Position {
    let wanted: Vec<String> = text.chars().map(String::from).collect();
    buf.area.rows().flat_map(|row| row.columns()).map(|cell| Position::new(cell.x, cell.y))
        .find(|at| wanted.iter().enumerate().all(|(n, c)| buf.cell((at.x + n as u16, at.y)).is_some_and(|cell| cell.symbol() == c)))
        .unwrap_or_else(|| panic!("{text:?} is not in {buf:?}"))
}

/// The colour and the modifiers `text` starts with.
fn ink(buf: &Buffer, text: &str) -> (Color, Modifier) {
    let cell = &buf[at(buf, text)];
    (cell.fg, cell.modifier)
}

fn press(list: &mut List, body: Rect, text: &str) -> bool {
    let at = at(&over(list, body), text);
    list.click(body, at)
}

/// The thread read these.
fn reads(list: &List, orders: &[Order]) { *list.read.lock().unwrap() = Some(orders.iter().map(Item::of).collect()); }

#[test]
fn closed_it_says_how_many_orders_there_are_how_far_they_got_and_what_goes_on() {
    assert_eq!(shown(&List::of(&two()), body(100, 30)), [
        "╭──────────────────────────────────────╮",
        "│ ◐ 2 encargos               4 de 10 ▾ │",
        "│   Compilar y probar en la nube       │",
        "╰──────────────────────────────────────╯",
    ]);
    // One alone is called by its title.
    assert_eq!(said(&List::of(&two()[..1]), body(100, 30)), ["◐ Cuotas, avisos y ajustes  4 de 7 ▾", "  Compilar y probar en la nube"]);
    // Between two steps, the next one.
    let mut between = two();
    between[0].steps[4].state = State::Done;
    assert_eq!(said(&List::of(&between[..1]), body(100, 30))[1], "  Dejarlo en develop");
}

const STEPS: [&str; 4] = ["Revisar el chat de hoy", "Dibujar tres propuestas", "Guardar el prototipo", "Comprobarlo"];

/// The steps of the chat, the first `done` of them behind.
fn plan(done: usize) -> constellation::plan::Plan {
    let mut plan = constellation::plan::Plan::default();
    plan.declare(&STEPS.map(String::from), done);
    plan
}

/// What its rows say, with one blank wherever there are more.
fn words(list: &List, body: Rect) -> Vec<String> {
    said(list, body).iter().map(|row| row.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

/// 2027-01-02: «debe aparecer arriba a la derecha, y ver las tareas que tiene aether».
#[test]
fn the_steps_of_the_chat_are_open_from_the_start_with_the_one_in_course_lit() {
    let (mut list, b) = (List::default(), body(100, 40));
    assert!(list.tell(Some(&plan(1)), false, true, 0));
    assert!(!list.tell(Some(&plan(1)), false, true, 1), "the same is no news");
    assert_eq!(words(&list, b), ["◐ Tareas de Aether 1 de 4 ▴", "✓ Revisar el chat de hoy", "◐ Dibujar tres propuestas", "○ Guardar el prototipo", "○ Comprobarlo"]);
    let buf = over(&list, b);
    let ground = |text: &str| buf[at(&buf, text)].bg;
    assert_eq!((ground("Revisar"), ground("Guardar")), (theme::SURFACE, theme::SURFACE));
    assert_ne!(ground("Dibujar"), theme::SURFACE);
    assert!(ink(&buf, "Revisar").1.contains(Modifier::CROSSED_OUT));
    // A quarter of the border under them.
    let border = shown(&list, b).pop().unwrap();
    assert_eq!((border.matches('━').count(), border.matches('─').count()), (12, 36), "{border}");
    // The user closes it, and it says the one in course.
    assert!(press(&mut list, b, "Tareas"));
    assert_eq!(words(&list, b), ["◐ Tareas de Aether 1 de 4 ▾", "Dibujar tres propuestas"]);
    assert!(list.tell(Some(&plan(2)), false, true, 2));
    assert_eq!(words(&list, b)[1], "Guardar el prototipo", "closed it stays, and it goes on");
}

#[test]
fn the_steps_of_the_chat_say_why_they_stand_still_and_go_away_once_they_are_done() {
    let (mut list, b) = (List::default(), body(100, 40));
    list.tell(Some(&plan(2)), true, false, 0);
    let asking = words(&list, b);
    assert!(asking[0].contains("Te necesita") && asking.contains(&"espera tu respuesta".to_owned()), "{asking:?}");
    list.tell(Some(&plan(2)), false, false, 0);
    let paused = words(&list, b);
    assert!(paused[0].contains("Tareas de Aether en pausa · 2 de 4"), "{paused:?}");
    // With all of them behind, it waits for the turn to end and then for a moment.
    list.tell(Some(&plan(4)), false, true, 0);
    assert!(!list.poll(STAYS_MS * 2));
    list.tell(Some(&plan(4)), false, false, 100);
    assert!(!list.poll(100 + STAYS_MS - 1) && list.poll(100 + STAYS_MS));
    assert!(shown(&list, b).is_empty() && !list.tell(Some(&plan(4)), false, false, 200 + STAYS_MS), "they do not come back");
    assert!(list.tell(Some(&plan(0)), false, true, 300 + STAYS_MS) && list.tell(None, false, true, 400 + STAYS_MS));
    assert!(shown(&list, b).is_empty(), "the next message closes what was left");
}

#[test]
fn the_steps_of_the_chat_go_before_the_orders_and_no_reading_of_these_takes_them_away() {
    let (mut list, b) = (List::of(&two()), body(100, 40));
    list.tell(Some(&plan(1)), false, true, 0);
    assert_eq!(words(&list, b), ["◐ Tareas y 2 encargos 5 de 14 ▾", "Dibujar tres propuestas"]);
    reads(&list, &two()[..1]);
    assert!(list.poll(0));
    assert_eq!(words(&list, b)[0], "◐ Tareas y 1 encargo 5 de 11 ▾");
}

/// A short order is often called like its first step.
#[test]
fn closed_it_does_not_say_the_same_title_twice() {
    let mut orders = two();
    orders.remove(0);
    assert_eq!(said(&List::of(&orders), body(100, 30)), ["◐ Buscar archivos más ráp…  0 de 3 ▾", "  2 archivos cambiados"]);
    orders[0].steps[0].note.clear();
    assert_eq!(said(&List::of(&orders), body(100, 30))[1], "  En curso");
    // Of two, the header says how many: the title is said once.
    orders.insert(0, order("otro", "Otro", "paused", &[("Uno", "pending", "")]));
    assert_eq!(said(&List::of(&orders), body(100, 30)), ["◐ 2 encargos                0 de 4 ▾", "  Buscar archivos más rápido"]);
}

#[test]
fn open_it_lists_every_step_and_strikes_what_is_done() {
    let list = open(&two());
    assert_eq!(shown(&list, body(100, 30)), [
        "╭──────────────────────────────────────────────────────────╮",
        "│ ◐ 2 encargos                                   4 de 10 ▴ │",
        "│                                                          │",
        "│ ▾ Cuotas, avisos y ajustes                        4 de 7 │",
        "│ ✓ Arreglar las cuotas                                    │",
        "│ ✓ Avisar cuando termine una tarea                        │",
        "│ ✓ Limpiar los ajustes                                    │",
        "│ ✓ Juntar las tres ramas                                  │",
        "│ ◐ Compilar y probar en la nube                           │",
        "│   1.204 de 3.100 pruebas                                 │",
        "│ ○ Dejarlo en develop                                     │",
        "│ ○ Traer el programa a este PC                            │",
        "│                                                          │",
        "│ ▸ Buscar archivos más rápido                      0 de 3 │",
        "╰──────────────────────────────────────────────────────────╯",
    ]);
    let (buf, bold) = (over(&list, body(100, 30)), Modifier::BOLD);
    assert_eq!((ink(&buf, "✓ Arreglar").0, ink(&buf, "Arreglar las cuotas")), (theme::EMERALD, (MUTED, Modifier::CROSSED_OUT)));
    // Its words are struck, not the rest of its row.
    let after = at(&buf, "Arreglar las cuotas") + ratatui::layout::Offset::new(19, 0);
    assert_eq!((buf[after].symbol(), buf[after].modifier), (" ", Modifier::empty()));
    assert_eq!((ink(&buf, "◐ Compilar"), ink(&buf, "Compilar y"), ink(&buf, "1.204")), ((LAVENDER, bold), (TEXT, bold), (MUTED, Modifier::empty())));
    assert_eq!((ink(&buf, "○ Dejarlo").0, ink(&buf, "Dejarlo en develop")), (MUTED, (theme::NEUTRAL, Modifier::empty())));
    assert_eq!((ink(&buf, "╭").0, buf[at(&buf, "╭")].bg), (theme::mix(theme::SURFACE, LAVENDER, 0.45), theme::SURFACE));
}

#[test]
fn one_alone_has_no_header_of_its_own() {
    assert_eq!(said(&open(&two()[1..]), body(100, 30)), [
        "◐ Buscar archivos más rápido                    0 de 3 ▴", "◐ Buscar archivos más rápido", "  2 archivos cambiados", "○ Pasar las pruebas", "○ Dejarlo en la rama buscador",
    ]);
}

/// As the approved design has it (docs/prototipos/lista-de-encargos.html, at 12:02).
#[test]
fn the_agent_of_a_step_is_beside_its_title_while_it_works() {
    let mut order = begun();
    let list = open(&[order.clone()]);
    assert_eq!(shown(&list, body(100, 30)), [
        "╭──────────────────────────────────────────────────────────╮",
        "│ ◐ Cuotas, avisos y ajustes                      0 de 7 ▴ │",
        "│ ◐ Arreglar las cuotas  ✻ Claude                          │",
        "│   leyendo el código                                      │",
        "│ ◐ Avisar cuando termine una tarea  ⬡ Codex               │",
        "│   leyendo el código                                      │",
        "│ ◐ Limpiar los ajustes  ❀ Gentle Shell                    │",
        "│   leyendo el código                                      │",
        "│ ○ Juntar las tres ramas                                  │",
        "│ ○ Compilar y probar en la nube                           │",
        "│ ○ Dejarlo en develop                                     │",
        "│ ○ Traer el programa a este PC                            │",
        "╰──────────────────────────────────────────────────────────╯",
    ]);
    for (words, program) in [("✻ Claude", "claude"), ("⬡ Codex", "codex"), ("❀ Gentle Shell", "gentle-shell")] {
        assert_eq!(ink(&over(&list, body(100, 30)), words), (theme::identity_ink(program), Modifier::empty()));
    }
    // The title goes first: where the name does not fit its icon stays, and then not even that one.
    for (width, row) in [(60, "◐ Avisar cuando termine una tarea"), (74, "◐ Avisar cuando termine una tarea  ⬡"), (75, "◐ Avisar cuando termine una tarea  ⬡ Codex")] {
        assert!(said(&list, body(width, 30)).iter().any(|said| said == row), "{width}: {:#?}", said(&list, body(width, 30)));
    }
    // Closed it is not said, and once its step is done it is no news.
    assert_eq!(said(&List::of(&[order.clone()]), body(100, 30))[1], "  Arreglar las cuotas");
    order.steps[0].done("4 archivos cambiados");
    asks(&mut order.steps[1], "te pregunta algo", "¿Por dónde?");
    assert_eq!(said(&open(&[order]), body(100, 30))[1..4], ["✓ Arreglar las cuotas", "⊘ Avisar cuando termine una tarea  ⬡ Codex", "  te pregunta algo"]);
}

#[test]
fn what_needs_the_user_is_in_amber_and_says_what_for() {
    let list = List::of(&asking());
    assert_eq!(said(&list, body(100, 30)), ["⊘ Te necesita              4 de 10 ▾", "  3 intentos; necesito que elijas"]);
    for list in [list, open(&asking())] {
        let buf = over(&list, body(100, 30));
        for words in ["╭", "╯", "⊘ Te", "Te necesita", "4 de 10"] { assert_eq!(ink(&buf, words).0, theme::AMBER, "{words}"); }
    }
    let list = open(&asking());
    let (rows, buf) = (said(&list, body(100, 30)), over(&list, body(100, 30)));
    assert_eq!(rows[7..9], ["⊘ Compilar y probar en la nube", "  3 intentos; necesito que elijas"]);
    for words in ["⊘ Compilar", "3 intentos", "4 de 7"] { assert_eq!(ink(&buf, words).0, theme::AMBER, "{words}"); }
    // What is asked from the start has no note: the head of the question, which the chat tells whole.
    let mut orders = two();
    asks(&mut orders[0].steps[5], "", "**¿En qué rama lo dejo?** Los agentes ya están trabajando.");
    assert_eq!(said(&List::of(&orders), body(100, 30))[1], "  ¿En qué rama lo dejo?");
    // Nor is there always a question: its agent asks in its own terminal, or the user has to do something.
    let mut orders = two();
    orders[0].steps[4].waits = Some("Guarda lo que tienes sin guardar en `develop`".into());
    orders[0].steps[4].note.clear();
    assert_eq!(said(&List::of(&orders), body(200, 30)), ["⊘ Te necesita              4 de 10 ▾", "  Guarda lo que tienes sin guardar…"]);
}

#[test]
fn the_one_open_needs_the_user_or_is_the_oldest_until_they_open_another() {
    let body = body(100, 40);
    let opened = |list: &List| said(list, body).iter().find_map(|row| row.strip_prefix("▾ ").map(|row| row.split("  ").next().unwrap().to_owned())).unwrap();
    let (first, second) = ("Cuotas, avisos y ajustes", "Buscar archivos más rápido");
    let mut orders = two();
    let mut list = open(&orders);
    assert_eq!(opened(&list), first, "the oldest");
    assert_eq!(opened(&open(&[ended(orders[0].clone(), Status::Done, now_ms()), orders[1].clone()])), second, "the oldest that is not over");
    // A press on another one opens it, and it stays while things go on.
    assert!(press(&mut list, body, "▸ Buscar"));
    assert_eq!(opened(&list), second);
    orders[0].steps[4].note = "2.240 de 3.100 pruebas".into();
    reads(&list, &orders);
    assert!(list.poll(now_ms()));
    assert_eq!(opened(&list), second);
    // Until another one needs them.
    asks(&mut orders[0].steps[4], "necesito que elijas", "¿Qué hago?");
    reads(&list, &orders);
    assert!(list.poll(now_ms()));
    assert_eq!(opened(&list), first);
    // They may look at the other one anyway, and it stays open when it comes to need them too.
    assert!(press(&mut list, body, "▸ Buscar"));
    asks(&mut orders[1].steps[0], "te pregunta algo", "¿Por dónde?");
    reads(&list, &orders);
    assert!(list.poll(now_ms()));
    assert_eq!(opened(&list), second);
    // Gone, it is as if they had opened none.
    reads(&list, &orders[..1]);
    assert!(list.poll(now_ms()));
    reads(&list, &orders);
    assert!(list.poll(now_ms()));
    assert_eq!(opened(&list), first);
}

/// The steps that are done fold first, and what goes on and what waits for the user is what stays.
#[test]
fn what_does_not_fit_folds() {
    let (list, wide) = (open(&two()), 100);
    let whole = said(&list, body(wide, 19)).len();
    assert_eq!(whole, 13);
    let counted = ["◐ 2 encargos                                   4 de 10 ▴", "", "▾ Cuotas, avisos y ajustes                        4 de 7", "✓ 4 hechas", "◐ Compilar y probar en la nube", "  1.204 de 3.100 pruebas",
        "○ Dejarlo en develop", "○ Traer el programa a este PC", "", "▸ Buscar archivos más rápido                      0 de 3"];
    for height in [15, 18] { assert_eq!(said(&list, body(wide, height)), counted, "{height}"); }
    let packed: Vec<&str> = counted.into_iter().filter(|row| !row.is_empty()).collect();
    assert_eq!(said(&list, body(wide, 14)), packed);
    let tighter = [&packed[..5], &["○ 2 por hacer"], &packed[7..]].concat();
    assert_eq!(said(&list, body(wide, 12)), tighter);
    let tightest: Vec<&str> = tighter.into_iter().filter(|row| !row.contains("1.204")).collect();
    for height in [10, 11] { assert_eq!(said(&list, body(wide, height)), tightest, "{height}"); }
    // What waits for the user is the last one to lose its note.
    let mut asked = order("uno", "Uno", "working", &[("Primero", "working", "a"), ("Segundo", "working", "b"), ("Tercero", "working", "c")]);
    asks(&mut asked.steps[1], "necesito que elijas", "¿Qué hago?");
    assert_eq!(said(&open(&[asked]), body(wide, 10))[1..], ["◐ Primero", "⊘ Segundo", "  necesito que elijas", "◐ Tercero"]);
    // With less room still, only what matters most is left of it: how far it got is in the header.
    let busy = order("uno", "Uno", "working", &[("Uno", "done", ""), ("Dos", "done", ""), ("Tres", "working", "a"), ("Cuatro", "working", "b"), ("Cinco", "working", "c"), ("Seis", "working", "d"), ("Siete", "pending", ""), ("Ocho", "pending", "")]);
    assert_eq!(said(&open(&[busy]), body(wide, 10))[1..], ["◐ Tres", "◐ Cuatro", "◐ Cinco", "◐ Seis"]);
    // One step alone is not counted: it takes the same row with its title.
    let one = order("uno", "Uno", "working", &[("Primero", "done", ""), ("Segundo", "working", "a"), ("Tercero", "working", "b"), ("Cuarto", "working", "c")]);
    assert_eq!(said(&open(&[one]), body(wide, 10))[1], "✓ Primero");
}

/// What does not fit even folded is cut where it says so, and never what the user opened or has to answer.
#[test]
fn the_order_with_its_steps_on_screen_is_the_last_one_to_be_cut() {
    let (low, mut many) = (body(100, 10), (0..9).map(|n| order(&n.to_string(), &format!("Encargo {n}"), "working", &[("Hacerlo", "working", "nota"), ("Dejarlo", "pending", "")])).collect::<Vec<_>>());
    let rows = |list: &List, body: Rect| said(list, body).iter().map(|row| row.split("  ").next().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(rows(&open(&many), low), ["◐ 9 encargos", "▾ Encargo 0", "◐ Hacerlo", "▸ Encargo 1", "▸ Encargo 2", "…"]);
    asks(&mut many[4].steps[1], "necesito que elijas", "¿Qué hago?");
    let mut list = open(&many);
    assert_eq!(said(&list, low)[1..], ["…", "▾ Encargo 4                                       0 de 2", "⊘ Dejarlo", "  necesito que elijas", "…"]);
    asks(&mut many[8].steps[1], "te pregunta algo", "¿Por dónde?");
    reads(&list, &many);
    // Another one that is opened is in sight too, and a press on each row is still its own.
    assert!(list.poll(now_ms()) && press(&mut list, body(100, 40), "▸ Encargo 8"));
    assert_eq!(rows(&list, low), ["⊘ Te necesita", "…", "▸ Encargo 7", "▾ Encargo 8", "⊘ Dejarlo", ""]);
    assert!(press(&mut list, low, "▸ Encargo 7"));
    assert_eq!(rows(&list, low), ["⊘ Te necesita", "…", "▸ Encargo 6", "▾ Encargo 7", "◐ Hacerlo", "▸ Encargo 8"]);
    // One with more at once than what fits says that there is more.
    for step in &mut many[4].steps { asks(step, "te pregunta algo", "¿Por dónde?"); }
    assert_eq!(rows(&open(&many), low), ["⊘ Te necesita", "…", "▾ Encargo 4", "⊘ Hacerlo", "", "…"]);
}

#[test]
fn it_is_in_the_corner_and_takes_no_more_than_its_part() {
    let many: Vec<Order> = (0..6).map(|n| order(&n.to_string(), &format!("Encargo número {n}"), "working", &[("Uno", "done", ""), ("Dos", "done", ""), ("Tres", "working", "nota"), ("Cuatro", "working", "nota"), ("Cinco", "pending", "")])).collect();
    for (orders, unfolded) in [(two(), false), (two(), true), (asking()[..1].to_vec(), true), (many, true)] {
        let list = if unfolded { open(&orders) } else { List::of(&orders) };
        for (width, height) in (34..=130).step_by(7).flat_map(|width| (5..=60).step_by(5).map(move |height| (width, height))) {
            let body = body(width, height);
            let frame = list.look(body).unwrap().frame;
            let widest = if unfolded && width >= 44 && height >= 10 { 60.min(width * 62 / 100) } else { 40.min(width / 2) };
            assert_eq!((frame.width, frame.right(), frame.y), (widest, body.right(), body.y), "{body:?}");
            assert!(u32::from(frame.height) * 100 <= u32::from(height) * 80, "{frame:?} over {body:?}");
            assert_eq!(list.area(body), Some(Rect { x: frame.x - 1, width: frame.width + 1, ..frame }));
            assert!(list.area(body).unwrap().x > body.x, "the text goes on at its left");
            // Every row ends inside the border.
            assert!(shown(&list, body).iter().all(|row| row.ends_with(['╮', '│', '╯'])), "{body:?}\n{:#?}", shown(&list, body));
        }
    }
}

#[test]
fn in_a_narrow_conversation_only_the_closed_one_fits_and_then_nothing() {
    let mut list = open(&two());
    for (width, height, rows) in [
        (43, 30, ["◐ 2 encargos", "  Compilar y pro…"]),
        (100, 9, ["◐ 2 encargos                 4 de 10", "  Compilar y probar en la nube"]),
    ] {
        let body = body(width, height);
        assert_eq!(said(&list, body), rows, "without the arrow");
        // It does not open, and the press still does not go through. The key changes nothing either: they would not see it.
        assert!(press(&mut list, body, "2 encargos") && list.open);
        list.toggle();
        assert!(list.open);
    }
    assert_eq!(said(&list, body(44, 10)).len(), 6, "with room again it is open, as it was");
    // Nor does the key do anything in a frame without the conversation.
    list.unseen();
    list.toggle();
    assert!(list.open);
    over(&list, body(44, 10));
    list.toggle();
    assert!(!list.open, "on screen again, the key is its own");
    list.toggle();
    // That it needs the user is the last thing to go.
    assert_eq!(said(&List::of(&asking()), body(34, 5)), ["⊘ Te necesita", "  3 intentos…"]);
    for (width, height) in [(33, 30), (100, 4), (0, 0)] {
        let body = body(width, height);
        assert_eq!((list.area(body), list.click(body, Position::new(body.right().saturating_sub(2), body.y + 1))), (None, false));
        let bare = over(&List::default(), body);
        assert_eq!(over(&list, body), bare);
    }
}

#[test]
fn a_press_on_its_header_or_on_another_order_is_its_own() {
    let body = body(100, 30);
    let mut list = List::of(&two());
    // Closed, all of it opens it: its two rows and its border.
    for words in ["2 encargos", "Compilar y probar", "╭", "╯"] {
        assert!(press(&mut list, body, words) && list.open, "{words}");
        list.toggle();
    }
    // Open, its header closes it, also from the border over it.
    for words in ["2 encargos", "4 de 10", "▴", "╮"] {
        list.toggle();
        assert!(press(&mut list, body, words) && !list.open, "{words}");
    }
    list.toggle();
    // A step does nothing, and nothing gets the press either.
    let before = shown(&list, body);
    assert!(press(&mut list, body, "Limpiar los ajustes"));
    assert!(press(&mut list, body, "▾ Cuotas"), "nor does the one that is open");
    assert_eq!(shown(&list, body), before);
    // The blank column beside its border is not the text's either.
    let area = list.area(body).unwrap();
    assert!(list.click(body, Position::new(area.x, area.y + 3)));
    for outside in [Position::new(area.x - 1, area.y), Position::new(area.x + 5, area.bottom()), Position::new(area.right(), area.y), Position::new(area.x + 5, area.y - 1)] {
        assert!(!list.click(body, outside), "{outside:?}");
    }
    assert_eq!(shown(&list, body), before);
    assert!(press(&mut list, body, "0 de 3"), "anywhere on its row");
    assert!(said(&list, body).iter().any(|row| row == "○ Pasar las pruebas"));
    assert!(!List::default().click(body, Position::new(area.x + 2, area.y + 1)), "without orders there is nothing to press");
}

/// Horizonte and Colonia open the list of agents over the right side of the chat.
#[test]
fn it_hangs_beside_the_list_of_agents_while_that_one_is_over_the_chat() {
    let (body, mut list) = (body(160, 30), List::of(&two()));
    let drawn = |list: &List, taken: u16| {
        let mut buf = Buffer::filled(Rect::new(0, 0, body.right() + 2, body.bottom() + 2), Cell::new("x"));
        if let Some(look) = list.place(body, taken) { look.render(&mut buf); }
        buf
    };
    let alone = list.area(body).unwrap();
    for unfolded in [false, true] {
        let buf = drawn(&list, 39);
        let area = list.area(body).unwrap();
        assert_eq!((area.right(), buf[(area.right() - 1, area.y)].symbol(), buf[(area.right(), area.y)].symbol()), (body.right() - 39, "╮", "x"));
        assert_eq!(area.width, if unfolded { 61 } else { 41 }, "the same box");
        // The press is where it was drawn.
        assert!(!list.click(body, Position::new(body.right() - 2, body.y + 1)));
        assert!(list.click(body, Position::new(area.right() - 2, body.y + 1)) && list.open != unfolded);
    }
    drawn(&list, 0);
    assert_eq!(list.area(body).unwrap(), alone, "back in the corner once the other one goes");
    // With what is left it is as in a narrower conversation, and without room there is none.
    drawn(&list, 110);
    assert_eq!(list.area(body).unwrap().width, 26);
    drawn(&list, 130);
    assert_eq!((list.area(body), list.covered()), (None, 0));
}

/// For the jumps, which leave what they look for below it, and for the buttons that it covers.
#[test]
fn it_says_what_it_covers() {
    let (body, mut list) = (body(100, 30), List::of(&two()));
    assert_eq!(list.covered(), 0, "not drawn yet");
    for height in [4, 15] {
        over(&list, body);
        assert_eq!((list.covered(), list.area(body).unwrap().height), (height.into(), height));
        list.toggle();
    }
    let covers = list.area(body);
    let row = |x: u16, y: u16, width: u16| beside(Rect::new(x, y, width, 1), covers);
    let (left, top) = covers.map(|covers| (covers.x, covers.y)).unwrap();
    assert_eq!(row(5, top, 200), Rect::new(5, top, left - 5, 1), "what is left of it");
    assert_eq!(row(5, top, 10), Rect::new(5, top, 10, 1), "it does not get there");
    assert!(row(left + 3, top + 3, 10).is_empty(), "all of it is under the box");
    assert_eq!(row(left + 3, top + 4, 10).width, 10, "under its last row");
    assert_eq!(beside(Rect::new(left, top, 9, 1), None).width, 9);
    reads(&list, &[]);
    assert!(list.poll(now_ms()));
    over(&list, body);
    assert_eq!(list.covered(), 0);
}

#[test]
fn a_paused_one_says_so_and_its_mark_stands_still() {
    let mut orders = two();
    orders[0].status = Status::Paused;
    assert_eq!(said(&List::of(&orders[..1]), body(100, 30)), ["‖ Cuotas, avisos y ajustes  4 de 7 ▾", "  En pausa"]);
    let rows = said(&open(&orders[..1]), body(100, 30));
    assert_eq!((rows[0].as_str(), rows[5].as_str()), ("‖ Cuotas, avisos y ajustes           en pausa · 4 de 7 ▴", "‖ Compilar y probar en la nube"));
    // In a narrow one, the title goes before how far it got.
    assert_eq!(said(&open(&orders), body(50, 30))[2], "▾ Cuotas, avisos…  en pausa");
    // Another one goes on: that is what the box tells.
    assert_eq!(said(&List::of(&orders), body(100, 30)), ["◐ 2 encargos               4 de 10 ▾", "  Buscar archivos más rápido"]);
    assert!(said(&open(&orders), body(100, 30)).iter().any(|row| row == "▾ Cuotas, avisos y ajustes             en pausa · 4 de 7"));
    // What it had asked can wait: the user stopped it.
    asks(&mut orders[0].steps[4], "necesito que elijas", "¿Qué hago?");
    assert_eq!(said(&List::of(&orders[..1]), body(100, 30))[1], "  En pausa");
}

#[test]
fn a_step_that_was_left_out_is_dim_and_says_why() {
    let left = order("uno", "Uno", "working", &[("Hacerlo", "working", ""), ("Dejarlo en develop", "dropped", "se queda en su rama")]);
    let list = open(&[left]);
    assert_eq!(said(&list, body(100, 30)), ["◐ Uno                                           0 de 1 ▴", "◐ Hacerlo", "✕ Dejarlo en develop", "  se queda en su rama"]);
    let buf = over(&list, body(100, 30));
    for words in ["✕ Dejarlo", "Dejarlo en develop", "se queda"] { assert_eq!(ink(&buf, words), (MUTED, Modifier::empty()), "{words}: struck is only what was done"); }
}

#[test]
fn it_stays_a_moment_when_the_last_one_ends_and_then_goes_away() {
    let end = 1_000_000;
    let orders = [ended(two().remove(0), Status::Done, end)];
    let mut list = List::of(&orders);
    assert_eq!(said(&list, body(100, 30)), ["✓ Cuotas, avisos y ajustes  7 de 7 ▾", "  Terminado"]);
    list.toggle();
    let (rows, buf) = (said(&list, body(100, 30)), over(&list, body(100, 30)));
    assert_eq!((rows.len(), rows[7].as_str(), ink(&buf, "Traer el programa").1), (8, "✓ Traer el programa a este PC", Modifier::CROSSED_OUT), "the last step is seen struck");
    assert!(!list.poll(end + STAYS_MS - 1) && list.area(body(100, 30)).is_some());
    assert!(list.poll(end + STAYS_MS) && list.area(body(100, 30)).is_none(), "nobody has to read it again for it to go");
    assert!(!list.poll(end + STAYS_MS + 1), "once");
    // Nothing is left to open: the key does nothing, and the next order finds it as the user left it.
    list.toggle();
    reads(&list, &two());
    assert!(list.poll(end) && list.open);
    // While another one goes on, the one that ended goes alone.
    let mut list = open(&[orders[0].clone(), two().remove(1)]);
    assert!(said(&list, body(100, 30)).iter().any(|row| row.starts_with("▸ Cuotas, avisos y ajustes") && row.ends_with("7 de 7")));
    assert_eq!(ink(&over(&list, body(100, 30)), "Cuotas, avisos").1, Modifier::CROSSED_OUT);
    assert!(list.poll(end + STAYS_MS));
    assert!(said(&list, body(100, 30))[0].starts_with("◐ Buscar archivos"));
    // And of two that ended, the last one to do it shows its steps.
    for (first, second, shown) in [(end, end + 5, "▾ Buscar archivos"), (end + 5, end, "▾ Cuotas, avisos")] {
        let orders = [ended(two().remove(0), Status::Done, first), ended(two().remove(1), Status::Done, second)];
        assert!(said(&open(&orders), body(100, 40)).iter().any(|row| row.starts_with(shown)), "{shown}");
    }
}

#[test]
fn a_cancelled_one_says_so_and_is_not_counted() {
    let orders = [ended(two().remove(0), Status::Cancelled, 1), two().remove(1)];
    assert_eq!(said(&List::of(&orders[..1]), body(100, 30)), ["✕ Cuotas, avisos y ajustes         ▾", "  Cancelado"]);
    let rows = said(&open(&orders), body(100, 30));
    assert_eq!((rows[0].as_str(), rows[2].as_str()), ("◐ 2 encargos                                    0 de 3 ▴", "▸ Cuotas, avisos y ajustes                     cancelado"));
    assert_eq!(ink(&over(&open(&orders), body(100, 30)), "Cuotas, avisos"), (MUTED, Modifier::empty()));
    // Its steps do not say it again, one after another. What was left out before says why, as always.
    let mut order = two().remove(0);
    order.steps[5].drop_it("se queda en su rama");
    assert!(order.obey(&crate::aether::orders::Command::Cancel, 1));
    let rows = said(&open(&[order]), body(100, 30));
    assert!(rows[0].starts_with("✕ Cuotas, avisos y ajustes") && rows[0].ends_with("cancelado ▴"), "{rows:#?}");
    assert_eq!(rows[5..], ["✕ Compilar y probar en la nube", "✕ Dejarlo en develop", "  se queda en su rama", "✕ Traer el programa a este PC"]);
}

#[test]
fn nothing_outside_it_changes_and_nothing_under_it_shows() {
    let body = body(100, 30);
    for list in [List::of(&two()), open(&asking())] {
        let (bare, buf, area) = (over(&List::default(), body), over(&list, body), list.area(body).unwrap());
        for at in buf.area.rows().flat_map(|row| row.columns()).map(|cell| Position::new(cell.x, cell.y)) {
            if !area.contains(at) { assert_eq!(buf[at], bare[at], "{at:?}"); continue; }
            assert!(buf[at].symbol() != "x" && !buf[at].modifier.contains(Modifier::UNDERLINED), "{at:?}");
            // A blank column of the night, and then the plate.
            assert_eq!(buf[at].bg, if at.x == area.x { NIGHT } else { theme::SURFACE }, "{at:?}");
        }
    }
}

#[test]
fn every_theme_knows_its_colours_and_every_word_can_be_read() {
    let mut orders = asking();
    orders.extend([ended(two().remove(1), Status::Done, 1), ended(two().remove(1), Status::Cancelled, 1)]);
    orders[2].id = "otro".into();
    orders[1].status = Status::Paused;
    let programs = ["claude", "codex", "gentle-shell", "opencode", "agy"];
    let mut agents = order("agentes", "Agentes", "working", &programs.map(|program| (program, "working", "")));
    for (step, program) in agents.steps.iter_mut().zip(programs) { works(step, program); }
    for list in [open(&orders), open(&[agents])] {
        let body = body(100, 40);
        let (buf, area) = (over(&list, body), list.area(body).unwrap());
        for at in area.rows().flat_map(|row| row.columns()).map(|cell| Position::new(cell.x, cell.y)) {
            let cell = &buf[at];
            let agent = programs.iter().any(|program| theme::identity_ink(program) == cell.fg);
            assert!((agent || theme::themed(cell.fg)) && theme::themed(cell.bg), "{at:?}: {:?} on {:?}", cell.fg, cell.bg);
            if "─│╭╮╰╯ ".contains(cell.symbol()) { continue; }
            for name in theme::theme_names() {
                let contrast = theme::contrast_under(name, cell.fg, cell.bg);
                assert!(contrast >= 4.5, "«{}» in {name}: {contrast:.2}", cell.symbol());
            }
        }
    }
}

#[test]
fn every_mark_is_one_cell_and_strange_words_do_not_break_a_row() {
    for at in [At::Out, At::Done, At::ToCome, At::Paused, At::Going, At::Stuck] { assert_eq!(at.mark().width(), 2, "{at:?}: the mark and its blank"); }
    let strange = order("raro", "Uno\x1b[31m\r\ndos\ttres", "working", &[("日本語のタイトルがとても長いので切られます、本当に長い、まだ続く", "working", &"larga ".repeat(40))]);
    for width in 34..=100 {
        let (list, body) = (open(&[strange.clone()]), body(width, 30));
        let (buf, area) = (over(&list, body), list.area(body).unwrap());
        // The border is whole on every row: nothing wide went over it.
        for y in area.y + 1..area.bottom() - 1 { assert_eq!((buf[(area.x + 1, y)].symbol(), buf[(area.right() - 1, y)].symbol()), ("│", "│"), "{width}"); }
        assert!(!buf.content.iter().any(|cell| cell.symbol().chars().any(char::is_control)));
    }
}

/// «⚠️» is wider than its two characters one by one, and «👨‍👩‍👧» is narrower.
#[test]
fn an_emoji_does_not_push_the_end_of_a_row_out_of_the_box() {
    for title in ["⚠️ Arreglar las cuotas, los avisos y los ajustes del panel", "1️⃣ Uno 2️⃣ Dos 3️⃣ Tres 4️⃣ Cuatro 5️⃣ Cinco 6️⃣ Seis 7️⃣ Siete 8️⃣ Ocho", "👨‍👩‍👧 Arreglar la familia de avisos del panel de la derecha"] {
        for width in 0..60 { assert!(cells(&tool_cell_clip(title, width)) <= width, "{title}: {width}"); }
        let orders = [order("a", title, "working", &[(title, "working", title)]), order("b", title, "working", &[(title, "pending", "")])];
        for width in 50..=110 {
            let (closed, open) = (shown(&List::of(&orders[..1]), body(width, 40)), shown(&open(&orders), body(width, 40)));
            assert!(closed[1].ends_with(" ▾ │") && open[1].ends_with("0 de 2 ▴ │"), "{width}: {closed:#?} {open:#?}");
            assert_eq!(open.iter().filter(|row| row.ends_with(" 0 de 1 │")).count(), 2, "{width}: {open:#?}");
        }
    }
}

/// Waits for the thread, which looks every few milliseconds in a test.
fn soon(what: &str, mut done: impl FnMut() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_thread_reads_the_orders_and_wakes_the_screen_only_for_what_it_shows() {
    let looks = Arc::new(AtomicUsize::new(0));
    let (memory, each) = (Arc::new(Memory::open_in_memory().unwrap()), looks.clone());
    let looked = || looks.load(Ordering::SeqCst);
    let mut list = List::watch(&memory, move || { each.fetch_add(1, Ordering::SeqCst); });
    // What the orders need of an open window may not be in the list: it is called on every look.
    soon("it does not look", || looked() > 3);
    assert!(!list.poll(now_ms()) && list.area(body(100, 30)).is_none());

    memory.order_create(&two()[0], now_ms()).unwrap();
    soon("the order was not read", || list.poll(now_ms()));
    assert_eq!(said(&list, body(100, 30))[1], "  Compilar y probar en la nube");
    // It goes on looking, but nothing changed: nobody is told.
    let before = looked();
    soon("it stopped looking", || looked() > before + 3);
    assert!(list.read.lock().unwrap().is_none() && !list.poll(now_ms()));

    // A save with nothing that the box says is read, and the screen is not drawn again.
    let mut order = memory.order_load("cuotas").unwrap().unwrap();
    order.record(now_ms(), "sigue");
    memory.order_save(&mut order, &[], now_ms()).unwrap();
    soon("the save was not read", || list.read.lock().unwrap().is_some());
    assert!(!list.poll(now_ms()));

    // Paused, nothing goes on without the user.
    order.status = Status::Paused;
    memory.order_save(&mut order, &[], now_ms()).unwrap();
    soon("the pause was not read", || list.poll(now_ms()));
    assert_eq!(said(&list, body(100, 30))[1], "  En pausa");

    // One that ended a while ago is not in it: what came out of it was told already.
    memory.order_create(&ended(two().remove(1), Status::Done, 1), 1).unwrap();
    std::thread::sleep(EVERY * 5);
    assert!(!list.poll(now_ms()));

    drop(list);
    soon("the thread outlived the list", || Arc::weak_count(&memory) == 0);
}
