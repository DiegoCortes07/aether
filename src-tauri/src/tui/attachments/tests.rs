use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};
use std::path::PathBuf;

/// A folder of its own under the test temp, removed with the value.
struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("aether-attachments-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }
    fn png(&self, name: &str, width: u32, height: u32) -> String { self.file(name, &png(width, height)) }
}
impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn png(width: u32, height: u32) -> Vec<u8> {
    [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &width.to_be_bytes(), &height.to_be_bytes(), b"\x08\x02\0\0\0"].concat()
}

fn typing() -> State {
    let mut state = State::default();
    state.handle(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    state
}
fn press(state: &mut State, code: KeyCode) -> Action { state.handle(KeyEvent::new(code, KeyModifiers::NONE)) }
fn type_in(state: &mut State, text: &str) { for c in text.chars() { press(state, KeyCode::Char(c)); } }
/// What the composer says of the images, in rows of `width` cells.
fn said(state: &State, width: u16) -> Vec<String> { drawn(state, width).0.into_iter().skip(1).collect() }
fn eyes(sight: Sight, reader: Option<&str>) -> Option<Eyes> { Some(Eyes { model: "DeepSeek V4 Pro".into(), sight, reader: reader.map(Into::into) }) }

/// The rows drawn over the text, as words, and where they are.
fn drawn(state: &State, width: u16) -> (Vec<String>, Rect) {
    let area = split(state, Rect::new(0, 0, width, 6)).0;
    let mut terminal = Terminal::new(TestBackend::new(width, 6)).unwrap();
    terminal.draw(|frame| draw(frame, area, state)).unwrap();
    let buffer = terminal.backend().buffer();
    ((0..area.height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_owned()).collect(), area)
}

/// The cell where `what` starts in row `y`.
fn at(rows: &[String], y: u16, what: &str) -> Position {
    let row = &rows[usize::from(y)];
    Position::new(Line::from(&row[..row.find(what).unwrap_or_else(|| panic!("no «{what}»: {row}"))]).width() as u16, y)
}

#[test]
fn the_size_is_read_from_the_first_bytes_of_each_format() {
    assert_eq!(dimensions(&png(1920, 1080)), Some((1920, 1080)));
    assert_eq!(dimensions(b"GIF89a\x40\x01\xF0\0\0\0"), Some((320, 240)));
    // A JPEG whose first segment holds something else, then a fill byte, then the frame.
    let jpeg = [b"\xFF\xD8\xFF\xE1\0\x06ABCD".as_slice(), b"\xFF\xFF\xC2\0\x11\x08\x04\x38\x07\x80\x03"].concat();
    assert_eq!(dimensions(&jpeg), Some((1920, 1080)));
    let webp = |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP".as_slice(), kind, b"\0\0\0\0", rest].concat();
    assert_eq!(dimensions(&webp(b"VP8X", &[0, 0, 0, 0, 0x7F, 0x07, 0, 0x37, 0x04, 0])), Some((1920, 1080)));
    assert_eq!(dimensions(&webp(b"VP8L", &[0x2F, 0x7F, 0xC7, 0x0D, 0x01])), Some((1920, 1080)));
    assert_eq!(dimensions(&webp(b"VP8 ", &[0, 0, 0, 0x9D, 1, 0x2A, 0x80, 0x07, 0x38, 0x04])), Some((1920, 1080)));
    for cut in [&png(5, 5)[..18], b"\xFF\xD8\xFF\xE1\xFF\xFF", b"\xFF\xD8\xFF\xE0\0\x04ab\0\0", b"hola", b""] { assert_eq!(dimensions(cut), None, "{cut:?}"); }
}

#[test]
fn whole_paths_of_image_files_are_found_in_a_text_and_nothing_else_is() {
    let folder = Folder::new();
    let (plain, blanks) = (folder.png("a.png", 1, 1), folder.png("captura de pantalla.PNG", 1, 1));
    folder.file("notas.txt", b"x");
    let paths = |text: &str| written(text).into_iter().map(|(range, path)| { assert!(text[range].contains(&path)); path }).collect::<Vec<_>>();
    assert_eq!(paths(&format!("¿qué ves en {plain}? y en {blanks}, dime")), [plain.clone(), blanks.clone()], "blanks need no quotes");
    assert_eq!(written(&format!("«\"{plain}\"»"))[0].0, 2..plain.len() + 4, "the quotes go with the path");
    let missing = folder.0.join("no-esta.png").to_string_lossy().into_owned();
    let notes = folder.0.join("notas.txt").to_string_lossy().into_owned();
    for text in [missing.as_str(), &notes, "a.png", "https://example.com/a.png", "\\\\servidor\\fotos\\a.png", &format!("{plain}x"), &format!("x{plain}")] {
        assert!(paths(text).is_empty(), "{text}");
    }
    assert_eq!(only_images(&format!("\"{blanks}\" {plain}\n")), Some(vec![blanks.clone(), plain.clone()]), "a drag of several files");
    // Quotes that close one path and stick to the next: no path is read twice, and nothing breaks.
    for stuck in [format!("\"{plain}\"{blanks}"), format!("\"{plain}\"{blanks}\""), format!("\"{plain}\"\"{blanks}\"")] {
        let found = written(&stuck);
        assert!(found.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start), "{stuck}: {found:?}");
        let _ = only_images(&stuck);
    }
    assert_eq!(only_images(&format!("{plain} mira")), None);
    assert_eq!(only_images("hola"), None);
}

#[test]
fn a_path_typed_in_a_question_is_attached_once_and_stays_in_the_text() {
    let folder = Folder::new();
    let path = folder.png("captura.png", 800, 600);
    let mut state = typing();
    type_in(&mut state, &format!("¿qué ves en {path}"));
    assert!(state.attachments().is_empty(), "the name may go on");
    type_in(&mut state, " y");
    assert_eq!(state.attachments().len(), 1);
    // Taken out, it stays plain text: neither a blank nor Enter attaches it again.
    assert_eq!(state.detach(0), Action::Redraw);
    type_in(&mut state, " z ");
    assert!(state.attachments().is_empty());
    assert_eq!(press(&mut state, KeyCode::Enter), Action::Submit(format!("¿qué ves en {path} y z ")));
    assert!(state.take_images().is_empty());
    // With nothing after it, Enter attaches it; the cursor was at its end.
    type_in(&mut state, &format!("mira {path}"));
    assert_eq!(press(&mut state, KeyCode::Enter), Action::Submit(format!("mira {path} [Imagen #1]")));
    assert_eq!(state.take_images(), [path.clone()]);
    // A command and a shell line keep their paths as arguments.
    for start in ["/export ", "!type "] {
        let mut state = typing();
        type_in(&mut state, &format!("{start}{path} "));
        assert!(state.attachments().is_empty(), "{start}");
    }
}

/// Who reads an image is on screen before it goes: an Enter that attaches the path itself is not the one that sends it,
/// unless the model sees.
#[test]
fn enter_waits_for_another_one_when_it_attached_an_image_the_model_does_not_see() {
    let folder = Folder::new();
    let path = folder.png("captura.png", 8, 6);
    for (sight, waits) in [(Sight::No, true), (Sight::Unknown, true), (Sight::Yes, false)] {
        let mut state = typing();
        state.eyes = eyes(sight, Some("Claude Sonnet 5.5"));
        type_in(&mut state, &format!("mira {path}"));
        let first = press(&mut state, KeyCode::Enter);
        let sent = Action::Submit(format!("mira {path} [Imagen #1]"));
        if waits {
            assert_eq!((first, state.attachments().len()), (Action::Redraw, 1));
            let rows = said(&state, 120);
            assert!(rows[0].contains("la leerá Claude Sonnet 5.5. Enter envía."), "{rows:?}");
            assert_eq!(press(&mut state, KeyCode::Enter), sent);
        } else { assert_eq!(first, sent); }
        assert_eq!(state.take_images(), [path.clone()]);
    }
    // A paste attaches it too, and brings an Enter of its own: that one is not the user's either.
    let mut state = typing();
    state.eyes = eyes(Sight::No, Some("Claude Sonnet 5.5"));
    state.paste_image(&path);
    state.burst_break = true;
    assert_eq!((press(&mut state, KeyCode::Enter), state.attachments().len()), (Action::Redraw, 1));
    state.burst_break = false;
    assert_eq!(press(&mut state, KeyCode::Enter), Action::Submit("[Imagen #1]".into()));
    // Editing takes the hint away; an image that was already attached never waits.
    let mut state = typing();
    state.eyes = eyes(Sight::No, None);
    type_in(&mut state, &format!("mira {path}"));
    press(&mut state, KeyCode::Enter);
    type_in(&mut state, " bien");
    assert!(!said(&state, 120)[0].contains("Enter"), "{:?}", said(&state, 120));
    assert_eq!(press(&mut state, KeyCode::Enter), Action::Submit(format!("mira {path} [Imagen #1] bien")));
}

#[test]
fn a_message_from_the_history_gets_its_image_back_in_the_place_of_its_marker() {
    let folder = Folder::new();
    let (a, b) = (folder.png("a.png", 8, 6), folder.png("b.png", 8, 6));
    let mut state = typing();
    type_in(&mut state, &format!("compara {a} con {b}"));
    let sent = Action::Submit(format!("compara {a} [Imagen #1] con {b} [Imagen #2]"));
    assert_eq!(press(&mut state, KeyCode::Enter), sent);
    assert_eq!(state.take_images(), [a.clone(), b.clone()]);
    state.accepted_message(&format!("compara {a} [Imagen #1] con {b} [Imagen #2]"));
    press(&mut state, KeyCode::Up);
    assert!(state.input.contains("[Imagen #2]") && state.attachments().is_empty(), "it comes back as text: {}", state.input);
    assert_eq!(press(&mut state, KeyCode::Enter), sent);
    assert_eq!(state.take_images(), [a, b]);
}

#[test]
fn each_image_reads_its_name_size_and_weight_and_its_cross_takes_it_out() {
    let folder = Folder::new();
    let mut state = typing();
    assert_eq!((rows(&state), drawn(&state, 80).0.len()), (0, 0), "nothing attached, nothing over the text");
    type_in(&mut state, "compara ");
    state.paste_image(&folder.png("a.png", 1920, 1080));
    type_in(&mut state, "con ");
    state.paste_image(&folder.png("b.png", 64, 32));
    let (text, area) = drawn(&state, 80);
    assert_eq!(text, ["▎ #1 a.png 1920×1080 29 B ✕ #2 b.png 64×32 29 B ✕"]);
    assert_eq!(click(area, at(&text, 0, "a.png"), &mut state), None, "only the cross removes");
    let cross = at(&text, 0, "✕");
    assert_eq!(click(area, cross, &mut state), Some(Action::Redraw));
    assert_eq!(drawn(&state, 80).0, ["▎ #2 b.png 64×32 29 B ✕"]);
    assert_eq!(press(&mut state, KeyCode::Enter), Action::Submit("compara con [Imagen #1]".into()));
}

#[test]
fn narrow_rows_shorten_the_names_and_count_the_images_that_do_not_fit() {
    let folder = Folder::new();
    let mut state = typing();
    for name in ["captura de la pantalla principal.png", "captura de la pantalla secundaria.png", "otra.png"] { state.paste_image(&folder.png(name, 100, 100)); }
    for width in 8..140 {
        let (text, area) = drawn(&state, width);
        let (items, more) = items(area, &state);
        assert!(items.windows(2).all(|pair| pair[0].close.right() <= pair[1].name.x), "{width}");
        assert!(items.iter().all(|item| item.close.right() <= width) && Line::from(text[0].as_str()).width() <= usize::from(width), "{width}: {text:?}");
        let counted = more.map_or(0, |(_, text)| text[1..].parse::<usize>().unwrap());
        assert_eq!(items.len() + counted, 3, "{width}: {text:?}");
    }
    assert!(drawn(&state, 180).0[0].contains("100×100"));
}

#[test]
fn the_notice_says_what_happens_with_a_model_that_does_not_see_before_sending() {
    let folder = Folder::new();
    let mut state = typing();
    state.eyes = eyes(Sight::No, Some("Claude Sonnet 5.5"));
    assert_eq!(rows(&state), 0, "no notice without an image");
    state.paste_image(&folder.png("a.png", 10, 10));
    let (text, area) = drawn(&state, 100);
    assert_eq!(text[1], "▎ DeepSeek V4 Pro no ve imágenes: la leerá Claude Sonnet 5.5.  Cambiar modelo");
    assert_eq!(click(area, at(&text, 1, "Cambiar"), &mut state), Some(Action::Command("model".into())));
    assert_eq!(click(area, at(&text, 1, "imágenes"), &mut state), None);
    state.paste_image(&folder.png("b.png", 10, 10));
    for (now, said) in [
        (eyes(Sight::No, Some("Claude Sonnet 5.5")), "DeepSeek V4 Pro no ve imágenes: las leerá Claude Sonnet 5.5."),
        (eyes(Sight::No, None), "DeepSeek V4 Pro no ve imágenes y nadie las leerá (/vision)."),
        (eyes(Sight::Unknown, Some("Windows")), "DeepSeek V4 Pro quizá no vea imágenes; si no, las leerá Windows."),
        (eyes(Sight::Unknown, None), "DeepSeek V4 Pro quizá no vea imágenes."),
    ] {
        state.eyes = now;
        assert!(drawn(&state, 100).0[1].contains(said), "{:?}", drawn(&state, 100).0);
    }
    for sees in [eyes(Sight::Yes, None), None] {
        state.eyes = sees;
        assert_eq!(rows(&state), 1, "nothing to say");
    }
}

#[test]
fn an_image_that_would_not_be_sent_says_why_before_anything_else() {
    let folder = Folder::new();
    let mut state = typing();
    state.eyes = eyes(Sight::No, None);
    state.paste_image(&folder.png("a.png", 10, 10));
    state.paste_image(&folder.file("falsa.png", b"hola"));
    let text = drawn(&state, 100).0;
    assert_eq!(text[2], "▎ #2 no se enviará: no es una imagen PNG, JPEG, GIF ni WebP.");
    assert!(text[0].contains("#2 falsa.png ✕"), "{text:?}");
    assert!(text[1].contains("nadie la leerá"), "the one that does go still says who reads it: {text:?}");
    state.detach(0);
    assert_eq!(said(&state, 100), ["▎ #2 no se enviará: no es una imagen PNG, JPEG, GIF ni WebP."], "nothing goes: nobody reads");
    state.detach(0);
    state.paste_image(&folder.png("g.png", 1, 1));
    for name in ["b.png", "c.png", "d.png", "e.png", "f.png"] { state.paste_image(&folder.png(name, 1, 1)); }
    assert_eq!(said(&state, 100)[1], "▎ Un mensaje lleva como máximo 5 imágenes: las demás no se enviarán.");
}

/// Every provider an image may reach is said, and who reads is what a narrow composer keeps the longest.
#[test]
fn a_narrow_notice_keeps_the_readers_and_drops_the_button_and_the_model_first() {
    let folder = Folder::new();
    let mut state = typing();
    let readers = "Claude Sonnet 5.5 (si falla, AGY o Codex)";
    state.eyes = eyes(Sight::No, Some(readers));
    state.paste_image(&folder.png("a.png", 10, 10));
    let wide = said(&state, 110).remove(0);
    assert_eq!(wide, format!("▎ DeepSeek V4 Pro no ve imágenes: la leerá {readers}.  Cambiar modelo"));
    for width in 54..110 {
        let row = said(&state, width).remove(0);
        assert!(row.contains(readers) && Line::from(row.as_str()).width() <= usize::from(width), "{width}: {row}");
    }
    assert!(said(&state, 90)[0].starts_with("▎ No ve imágenes: la leerá") && said(&state, 90)[0].ends_with("Cambiar modelo"), "{:?}", said(&state, 90));
    assert!(!said(&state, 60)[0].contains("Cambiar"), "{:?}", said(&state, 60));
    // The same for a model that is only doubted, and the hint of Enter goes before the readers too.
    state.eyes = eyes(Sight::Unknown, Some(readers));
    for held in [false, true] {
        state.held = held;
        for width in 64..130 {
            let row = said(&state, width).remove(0);
            assert!(row.contains(readers) && Line::from(row.as_str()).width() <= usize::from(width), "{held} {width}: {row}");
        }
    }
}

#[test]
fn a_short_composer_keeps_a_row_for_the_text() {
    let folder = Folder::new();
    let mut state = typing();
    state.eyes = eyes(Sight::No, None);
    state.paste_image(&folder.png("a.png", 10, 10));
    let taken = |height: u16| { let (images, text) = split(&state, Rect::new(2, 3, 40, height)); assert_eq!((images.y, text.y, images.height + text.height), (3, 3 + images.height, height)); images.height };
    assert_eq!([taken(1), taken(2), taken(3), taken(6)], [0, 1, 2, 2]);
    assert!(notice_rows(Rect::new(0, 0, 80, 1), &state).is_empty(), "the notice goes first");
}
