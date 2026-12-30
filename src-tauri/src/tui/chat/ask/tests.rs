use super::*;
use crate::aether::questionnaire::Choice;
use crossterm::event::KeyModifiers;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn question(topic: &str, text: &str, labels: &[&str], several: bool) -> Question {
    let choices = labels.iter().map(|label| Choice { label: (*label).into(), detail: format!("Qué pasa con {label}") }).collect();
    Question { topic: topic.into(), text: text.into(), choices, several }
}

fn three() -> Form {
    Form { id: 1, questions: vec![
        question("Alcance", "¿Qué chats exporto?", &["Solo este chat", "Todos los de este proyecto", "Todos"], false),
        question("Formato", "¿En qué formato lo quieres?", &["Markdown", "PDF"], true),
        question("Destino", "¿Dónde lo dejo?", &["Escritorio", "Descargas"], false),
    ] }
}

fn one() -> Form { Form { id: 2, questions: vec![question("Alcance", "¿Qué chats exporto?", &["Solo este chat", "Todos"], false)] } }

fn press(ask: &mut Ask, code: KeyCode) -> Step { ask.key(KeyEvent::new(code, KeyModifiers::NONE)) }
fn write(ask: &mut Ask, text: &str) { for c in text.chars() { press(ask, KeyCode::Char(c)); } }

fn rows_of(ask: &Ask, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ask.render(frame, frame.area())).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_owned()).collect()
}
fn drawn(ask: &Ask, width: u16, height: u16) -> String { rows_of(ask, width, height).join("\n") }

/// Clicks the first cell of `text` as it is drawn.
fn click(ask: &mut Ask, text: &str) -> Option<Step> {
    let (width, height) = (100, 40);
    let area = Rect::new(0, 0, width, height);
    let rows = rows_of(ask, width, height);
    let (y, row) = rows.iter().enumerate().find(|(_, row)| row.contains(text)).unwrap_or_else(|| panic!("{text} is not drawn:\n{}", rows.join("\n")));
    let x = cells(&row[..row.find(text).unwrap()]) as u16;
    ask.click(area, Position::new(x, y as u16))
}

#[test]
fn the_keyboard_walks_the_path_and_sends_what_was_answered() {
    let mut ask = Ask::new(three());
    assert!(ask.replies().is_empty());
    assert_eq!(press(&mut ask, KeyCode::Down), Step::Redraw);
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Redraw);
    assert_eq!(ask.at, 1);
    // Several: Space marks, Enter goes on with what is marked.
    press(&mut ask, KeyCode::Char(' '));
    press(&mut ask, KeyCode::Char('2'));
    assert_eq!(ask.at, 1, "marking does not go on by itself");
    press(&mut ask, KeyCode::Enter);
    write(&mut ask, "en D:");
    press(&mut ask, KeyCode::Enter);
    assert_eq!(ask.at, 3, "all answered: «Enviar»");
    let all = drawn(&ask, 100, 40);
    assert!(all.contains("Enviar respuestas") && all.contains("Todos los de este proyecto") && all.contains("Markdown + PDF") && all.contains("en D:"), "{all}");
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Send);
    assert_eq!(ask.replies(), [Reply::Picked(vec![1]), Reply::Picked(vec![0, 1]), Reply::Own("en D:".into())]);
}

#[test]
fn a_single_question_has_no_path_and_enter_sends_it() {
    let mut ask = Ask::new(one());
    let all = drawn(&ask, 100, 40);
    assert!(all.contains("Aether te pregunta") && !all.contains("Enviar") && !all.contains("1 de 1") && all.contains("responder"), "{all}");
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Send);
    assert_eq!(ask.replies(), [Reply::Picked(vec![0])]);
    let mut ask = Ask::new(one());
    assert_eq!(press(&mut ask, KeyCode::Char('2')), Step::Send, "a digit chooses and answers");
    assert_eq!(ask.replies(), [Reply::Picked(vec![1])]);
    let mut ask = Ask::new(one());
    press(&mut ask, KeyCode::Up);
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Send);
    assert_eq!(ask.replies(), [Reply::Leave], "«Decide tú» is the last row");
}

#[test]
fn own_words_start_with_any_letter_and_a_blank_answer_answers_nothing() {
    let mut ask = Ask::new(one());
    write(&mut ask, "los de hoy, 2 o 3");
    assert!(drawn(&ask, 100, 40).contains("los de hoy, 2 o 3▏"), "digits and blanks are text once one writes");
    assert_eq!(press(&mut ask, KeyCode::Esc), Step::Redraw);
    assert!(!ask.hidden && ask.marks[0].draft.is_empty(), "Esc wipes what is written first");
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Redraw, "an empty answer is not sent");
    write(&mut ask, "   ");
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Redraw);
    assert!(ask.replies().is_empty());
    ask.paste("los de\nayer\n");
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Send);
    assert_eq!(ask.replies(), [Reply::Own("los de ayer".into())]);
}

#[test]
fn one_may_go_back_to_what_was_answered_but_not_ahead_of_it() {
    let mut ask = Ask::new(three());
    assert_eq!(press(&mut ask, KeyCode::Left), Step::Nothing);
    assert_eq!(press(&mut ask, KeyCode::Right), Step::Nothing, "the next one is still shut");
    press(&mut ask, KeyCode::Enter);
    assert_eq!(press(&mut ask, KeyCode::Left), Step::Redraw);
    assert_eq!(ask.at, 0);
    press(&mut ask, KeyCode::Char('3'));
    assert_eq!(ask.at, 1, "changed, it goes on to the first without an answer");
    assert_eq!(ask.marks[0].picked, BTreeSet::from([2]));
    // Unmarking all of an answered list of several asks for it again.
    press(&mut ask, KeyCode::Enter);
    press(&mut ask, KeyCode::Enter);
    assert_eq!(ask.at, 3);
    press(&mut ask, KeyCode::Left);
    press(&mut ask, KeyCode::Left);
    assert_eq!(ask.at, 1);
    press(&mut ask, KeyCode::Char('1'));
    assert!(!ask.marks[1].done && ask.replies().is_empty());
}

#[test]
fn hidden_it_leaves_one_row_and_keeps_what_was_answered() {
    let mut ask = Ask::new(three());
    press(&mut ask, KeyCode::Char('3'));
    assert_eq!(press(&mut ask, KeyCode::Esc), Step::Redraw);
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(ask.split(area).1.height, 1);
    assert!(drawn(&ask, 100, 40).contains("3 preguntas sin responder"));
    assert_eq!(ask.keys(), Keys::Hidden);
    assert_eq!(press(&mut ask, KeyCode::Char('1')), Step::Nothing);
    assert_eq!(press(&mut ask, KeyCode::Enter), Step::Redraw);
    assert_eq!((ask.hidden, ask.at), (false, 1));
    assert_eq!(ask.marks[0].picked, BTreeSet::from([2]));
}

#[test]
fn it_takes_no_key_until_it_has_been_on_screen_for_a_moment() {
    let ask = Ask::new(one());
    assert_eq!(ask.keys(), Keys::None);
    drawn(&ask, 100, 40);
    assert_eq!(ask.keys(), Keys::None, "what the user was typing was for the composer");
    ask.settled();
    assert_eq!(ask.keys(), Keys::Open);
    ask.unseen();
    assert_eq!(ask.keys(), Keys::None);
}

#[test]
fn everything_it_shows_can_be_clicked_and_a_click_gives_it_the_keys() {
    let mut ask = Ask::new(three());
    assert_eq!(ask.click(Rect::new(0, 0, 100, 40), Position::new(5, 0)), None, "over the form is the conversation");
    assert_eq!(click(&mut ask, "Aether te pregunta"), Some(Step::Redraw));
    assert_eq!(ask.keys(), Keys::Taken);
    click(&mut ask, "Todos los de este proyecto");
    assert_eq!((ask.at, &ask.marks[0].picked), (1, &BTreeSet::from([1])));
    click(&mut ask, "PDF");
    click(&mut ask, "Enter");
    assert_eq!((ask.at, &ask.marks[1].picked), (2, &BTreeSet::from([1])));
    click(&mut ask, "Decide tú");
    assert_eq!(ask.at, 3);
    click(&mut ask, "Formato");
    assert_eq!(ask.at, 1);
    click(&mut ask, "Enviar");
    assert_eq!(click(&mut ask, "Enviar respuestas"), Some(Step::Send));
    assert_eq!(ask.replies(), [Reply::Picked(vec![1]), Reply::Picked(vec![1]), Reply::Leave]);
    click(&mut ask, " Esc ");
    assert_eq!(ask.keys(), Keys::Hidden, "«ahora no» gives the keys back");
    click(&mut ask, "retomar");
    assert_eq!(ask.keys(), Keys::Taken);
}

#[test]
fn a_click_elsewhere_or_a_frame_without_it_takes_the_keys_back() {
    let mut ask = Ask::new(three());
    let area = Rect::new(0, 0, 100, 40);
    click(&mut ask, "Aether te pregunta");
    assert_eq!(ask.keys(), Keys::Taken);
    assert_eq!(ask.click(area, Position::new(5, 0)), None);
    ask.settled();
    assert_eq!(ask.keys(), Keys::Open, "open, but a message being written keeps its keys");
    click(&mut ask, "Aether te pregunta");
    ask.released();
    ask.settled();
    assert_eq!(ask.keys(), Keys::Open, "any press of the mouse gives them back first");
    click(&mut ask, "Aether te pregunta");
    ask.unseen();
    assert!(!ask.drawn());
    drawn(&ask, 100, 40);
    assert_eq!(ask.keys(), Keys::None, "back on screen it waits like the first time");
}

/// What an 80x24 terminal gives the conversation: the question and the choice one is on are read together.
#[test]
fn the_smallest_form_shows_the_question_and_its_first_choice() {
    let all = drawn(&Ask::new(three()), 78, 7);
    for text in ["Aether te pregunta", "¿Qué chats exporto?", "Solo este chat", "Enter", "Esc"] {
        assert!(all.contains(text), "{text}:\n{all}");
    }
}

#[test]
fn it_never_covers_the_conversation_nor_leaves_its_cells_at_any_size() {
    let long = "una respuesta bastante larga que no cabe entera en una terminal estrecha";
    let mut form = three();
    form.questions[0].text = "¿Qué chats exporto, contando los que archivaste el mes pasado y los que siguen abiertos en este proyecto?".into();
    form.questions[0].choices[1].label = long.into();
    form.questions[0].choices[1].detail = format!("{long}, y además su explicación");
    for hidden in [false, true] {
        for row in 0..5 {
            for (width, height) in [(200, 60), (100, 30), (80, 24), (60, 18), (78, 7), (78, 6), (46, 14), (30, 10), (24, 8)] {
                let mut ask = Ask::new(form.clone());
                for _ in 0..row { press(&mut ask, KeyCode::Down); }
                if hidden { press(&mut ask, KeyCode::Esc); }
                let area = Rect::new(0, 0, width, height);
                let (talk, own) = ask.split(area);
                let case = format!("{width}x{height}, row {row}, hidden {hidden}");
                let least = LEAST_TALK_ROWS.min(usize::from(height) - LEAST_ROWS);
                assert!(usize::from(talk.height) >= least && own.height > 0, "{case}");
                assert_eq!((talk.height + own.height, own.bottom()), (height, height), "{case}");
                for line in ask.rows(area) {
                    assert!(line.line.width() <= usize::from(width), "{case}: {:?}", line.line);
                }
                let all = drawn(&ask, width, height);
                if !hidden {
                    assert!(all.contains("Aether te") && all.contains("Enter") && all.contains("Esc"), "{case}:\n{all}");
                    assert!(ask.rows(area).iter().any(|row| row.here), "{case}: the cursor is in view");
                }
            }
        }
    }
    for (width, height) in [(23, 30), (80, 5), (0, 0)] {
        let ask = Ask::new(three());
        assert_eq!(ask.split(Rect::new(0, 0, width, height)).1.height, 0, "no room, no form");
    }
}

#[test]
fn the_first_choice_is_the_recommended_one_and_the_place_on_the_path_is_said() {
    let ask = Ask::new(three());
    let rows = rows_of(&ask, 100, 40);
    let line = |text: &str| rows.iter().find(|row| row.contains(text)).unwrap_or_else(|| panic!("{text}")).clone();
    assert!(line("Solo este chat").contains("recomendada") && !line("Todos los de este proyecto").contains("recomendada"));
    assert!(line("Aether te pregunta").contains("1 de 3"));
    assert!(line("Formato").contains('○') && line("Enviar").contains('○'), "the ones still to come");
}
