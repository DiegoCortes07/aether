use super::*;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

const BODY: Rect = Rect::new(0, 0, 140, 34);

/// A handoff with every kind of section, as `edit::handoff` writes one.
pub(in crate::tui) fn sample() -> Doc {
    let text = "# AETHER handoff\n\nEste encargo dice qué se busca y por qué.\n\n\
        ## objective\n\nRediseñar la vista del **handoff** para que se lea sin esfuerzo, con `h` en el radar.\n\n\
        ## context\n\nEn la terminal de Aether se consulta el trabajo de un agente:\n- el handoff que recibió\n- los archivos que tocó\n\n```rust\nlet a = 1;\n```\n\n\
        ## project\n\n- Repositorio: Aether (`C:\\work\\aether`).\n- Tu rama `aether/vista` parte de `main`.\n\n\
        ## constraints\n\n- No añadir dependencias.\n\nEste encargo no amplía permisos.\n\n\
        ## plan\n\n\n\n\
        ## acceptance\n\n1. Se distingue cada sección.\n2. Las pruebas pasan.\n\n\
        ## finish\n\nDeja la rama lista para integrar:\n- Haz commit de todo.\n\n\
        ## files_read\n\n- src-tauri/src/tui/help.rs\n- README.md\n\n\
        ## partial_diff\n\n@@ -1 +1 @@\n-viejo\n+    nuevo\n\n\
        ## user_request\n\nPetición original del usuario. Conserva sus requisitos.\n\n~~~~\nmejora el handoff\n~~~\n## objective\nse ve **feo**\n~~~~\n";
    Doc::new("Handoff · vista (7fea55)".into(), text.into(), Some(Who { agent: "claude".into(), source: None, model: Some("claude-opus-5-5".into()), project: Some("Aether".into()) }))
}

fn drawn(doc: &Doc, body: Rect, scroll: usize, here: usize) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(body.width, body.height)).unwrap();
    terminal.draw(|f| render(f, f.area(), doc, scroll, here)).unwrap();
    terminal.backend().buffer().clone()
}

fn rows(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

fn text(page: &Page) -> Vec<String> {
    page.rows.iter().map(|row| row.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_owned()).collect()
}

/// The cell a word starts at.
fn find(buf: &Buffer, word: &str) -> (u16, u16) {
    let rows = rows(buf);
    let (y, row) = rows.iter().enumerate().find(|(_, row)| row.contains(word)).unwrap_or_else(|| panic!("no «{word}»\n{}", rows.join("\n")));
    (row[..row.find(word).unwrap()].chars().count() as u16, y as u16)
}

#[test]
fn every_section_has_its_name_an_empty_one_is_left_out_and_the_opening_comes_last() {
    let page = sample().page(100);
    let names: Vec<&str> = page.sections.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["Objetivo", "Contexto", "Proyecto", "Condiciones", "Aceptación", "Cierre", "Archivos leídos", "Diff parcial", "Petición original", "Encabezado"]);
    let rows = text(&page);
    for (name, start) in &page.sections {
        assert!(rows[*start].starts_with(&format!("{name} ─")), "{}", rows[*start]);
    }
    for (name, binds) in [("Objetivo", false), ("Condiciones", true), ("Cierre", true), ("Aceptación", false)] {
        let start = page.sections.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(rows[start].ends_with("obligatorio"), binds, "{name}");
    }
    // The raw names and marks of the file are not on screen, its words are.
    let all = rows.join("\n");
    for gone in ["# AETHER", "## objective\n\n", "**handoff**", "~~~~", "- README.md"] {
        assert!(!all.contains(gone), "«{gone}»\n{all}");
    }
    for word in ["Rediseñar la vista del handoff", "• los archivos que tocó", "let a = 1;", "• src-tauri/src/tui/help.rs", "• README.md", "+    nuevo", "Este encargo dice qué se busca"] {
        assert!(all.contains(word), "«{word}»\n{all}");
    }
}

#[test]
fn the_users_words_are_drawn_as_they_were_sent_before_what_aether_says_of_them() {
    let page = sample().page(100);
    let start = page.sections.iter().find(|(name, _)| *name == "Petición original").unwrap().1;
    let rows = text(&page);
    // Marks, a shorter fence and a line that reads as a heading are the user's: nothing is interpreted.
    assert_eq!(rows[start + 1..start + 7], ["▎mejora el handoff", "▎~~~", "▎## objective", "▎se ve **feo**", "", "Petición original del usuario. Conserva sus requisitos."]);
    assert!(page.rows[start + 1].spans.iter().all(|s| s.style.bg == Some(theme::USER_BG)));
}

#[test]
fn a_heading_out_of_its_order_stays_in_the_section_it_was_written_in() {
    let parts = split("# AETHER handoff\n\nx\n\n## context\n\nuno\n\n## objective\n\ndos\n\n## Skills to load\n\ntres\n\n## finish\n\nfin\n");
    assert_eq!(parts.iter().map(|(at, _)| at.map_or("", |at| SECTIONS[at].0)).collect::<Vec<_>>(), ["context", "finish", ""]);
    assert!(parts[0].1.contains("## objective\n\ndos") && parts[0].1.contains("## Skills to load\n\ntres"));
}

#[test]
fn a_text_that_is_no_handoff_is_one_body_without_index_and_a_cut_one_says_so() {
    let doc = Doc::new("Petición enviada · x (ab12)".into(), "Arregla el CSS\n\n## objective\n\nde la portada\n[truncado]".into(), None);
    let measure = measure(BODY, &doc);
    assert_eq!((measure.sections.len(), measure.bounds.0), (0, 0));
    let screen = rows(&drawn(&doc, BODY, 0, 0)).join("\n");
    assert!(screen.contains("Petición enviada · x (ab12)") && screen.contains("Arregla el CSS") && screen.contains("de la portada"), "{screen}");
    assert!(screen.contains("El texto sigue") && !screen.contains("[truncado]") && !screen.contains('┬'), "{screen}");
}

#[test]
fn the_sheet_names_the_agent_and_lights_the_section_on_screen() {
    let doc = sample();
    let at = measure(BODY, &doc);
    let (max, _) = at.bounds;
    assert!(max > 0 && at.sections.len() == 10);
    let buf = drawn(&doc, BODY, 0, 0);
    let screen = rows(&buf).join("\n");
    for part in ["Handoff · vista (7fea55)", "✻ claude   claude-opus-5-5   Aether", "▎Objetivo", "│  Objetivo ─", "┬", "┃"] {
        assert!(screen.contains(part), "«{part}»\n{screen}");
    }
    assert!(!screen.contains("▎Contexto"), "{screen}");
    let (x, y) = find(&buf, "▎Objetivo");
    assert!(buf[(x + 1, y)].fg == theme::TEXT && buf[(x + 1, y)].modifier.contains(Modifier::BOLD));
    assert_eq!(buf[(x + 1, y + 1)].fg, theme::MUTED, "the others rest");
    // A click on the index is a section, beside it nothing.
    assert_eq!(index_at(BODY, &doc, 0, Position::new(x + 3, y + 2)), Some(2));
    assert_eq!(index_at(BODY, &doc, 0, Position::new(x + 3, y + 10)), None);
    assert_eq!(index_at(BODY, &doc, 0, Position::new(x + 40, y)), None);
    // Scrolled past the end shows the end.
    assert_eq!(drawn(&doc, BODY, max + 9, 9), drawn(&doc, BODY, max, 9));
    assert!(rows(&drawn(&doc, BODY, max, 9)).join("\n").contains("Este encargo dice"));
}

#[test]
fn a_narrow_sheet_says_the_section_in_its_first_row() {
    let doc = sample();
    let body = Rect::new(0, 0, 70, 24);
    let buf = drawn(&doc, body, 0, 3);
    let screen = rows(&buf).join("\n");
    assert!(screen.contains("Condiciones  4/10") && !screen.contains('┬') && !screen.contains("▎Objetivo"), "{screen}");
    assert_eq!(index_at(body, &doc, 0, Position::new(4, 5)), None);
}

#[test]
fn the_section_on_screen_follows_the_scroll_to_the_last_one() {
    let starts = [0, 10, 14, 30];
    for (scroll, here) in [(0, 0), (9, 0), (10, 1), (13, 1), (15, 2), (19, 2), (20, 3)] {
        assert_eq!(section_at(&starts, scroll, 20), here, "{scroll}");
    }
    assert_eq!(section_at(&starts, 0, 0), 0, "everything fits");
    assert_eq!(section_at(&[], 5, 20), 0);
}

#[test]
fn every_row_fits_and_no_size_panics() {
    let doc = sample();
    for width in [1, 2, 5, 12, 30, 60, 100] {
        for row in &doc.page(width).rows {
            assert!(width < 30 || row.width() <= usize::from(width), "{width}: {row:?}");
        }
    }
    for (w, h) in [(1, 1), (3, 3), (5, 2), (20, 6), (40, 12), (92, 14), (93, 9), (300, 90)] {
        for scroll in [0, 7, 500] {
            drawn(&doc, Rect::new(0, 0, w, h), scroll, 99);
        }
    }
}

#[test]
fn every_colour_is_one_the_themes_know() {
    let buf = drawn(&sample(), Rect::new(0, 0, 140, 120), 0, 0);
    let brand = theme::identity("claude").color;
    for cell in &buf.content {
        for colour in [cell.fg, cell.bg] {
            assert!(colour == ratatui::style::Color::Reset || colour == brand || theme::themed(colour), "{colour:?} «{}»", cell.symbol());
        }
    }
}

#[test]
fn unindexed_requests_keep_their_full_width_page_between_frames() {
    let doc = Doc::new("Request".into(), "Plain text ".repeat(500), None);
    let (parts, first) = laid(BODY, &doc);
    assert!(parts.index.is_empty());
    assert_eq!(parts.text.x, parts.area.x + 2);
    measure(BODY, &doc);
    assert!(Rc::ptr_eq(&first, &laid(BODY, &doc).1), "measurement must not evict the page it draws");
    assert!(!Rc::ptr_eq(&first, &laid(Rect { width: 62, ..BODY }, &doc).1));
}

#[test]
fn reopening_the_same_handoff_reuses_layout_but_resets_scroll_and_checks_fresh_text() {
    use crossterm::event::{KeyCode, KeyEvent};
    let mut state = crate::tui::keys::State::default();
    state.open_doc(sample());
    let first = laid(BODY, state.doc().unwrap()).1;
    state.help_bounds = (40, 10);
    state.handle(KeyEvent::from(KeyCode::End));
    assert_ne!(state.help_scroll(), 0);
    state.handle(KeyEvent::from(KeyCode::Esc));
    state.open_doc(sample());
    assert_eq!(state.help_scroll(), 0);
    assert!(Rc::ptr_eq(&first, &laid(BODY, state.doc().unwrap()).1));
    let mut changed = sample();
    changed.text = "Updated request".into();
    state.open_doc(changed);
    assert_eq!(text(&laid(BODY, state.doc().unwrap()).1), ["Updated request"]);
}

/// A state with the sample open, measured as the loop does before each key.
fn opened(w: u16, h: u16) -> crate::tui::keys::State {
    let mut state = crate::tui::keys::State::default();
    state.open_doc(sample());
    crate::tui::measure_help(Rect::new(0, 0, w, h), &mut state, None);
    state
}

#[test]
fn tab_goes_by_sections_to_the_last_one_and_scrolling_takes_over() {
    use crate::tui::keys::Action;
    use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
    let mut state = opened(140, 44);
    let max = state.help_bounds.0;
    assert!(max > 0 && state.doc_section() == 0);
    assert_eq!(state.handle(KeyEvent::new(K::BackTab, M::SHIFT)), Action::None, "there is nothing before the first");
    for at in 1..10 {
        assert_eq!(state.handle(KeyEvent::from(K::Tab)), Action::Redraw, "{at}");
        assert_eq!((state.doc_section(), state.help_scroll()), (at, state.doc_sections[at].min(max)));
    }
    assert_eq!(state.handle(KeyEvent::from(K::Tab)), Action::None, "nor after the last");
    assert_eq!(state.handle(KeyEvent::new(K::BackTab, M::SHIFT)), Action::Redraw);
    assert_eq!(state.doc_section(), 8);
    // Near the end several sections share the view: once the user scrolls it is the top of the view that counts.
    state.handle(KeyEvent::from(K::Up));
    assert_eq!(state.doc_section(), section_at(&state.doc_sections, max - 1, max));
    state.handle(KeyEvent::from(K::Home));
    assert_eq!((state.doc_section(), state.help_scroll()), (0, 0));
    // In the help itself Tab does nothing.
    state.handle(KeyEvent::from(K::Esc));
    state.handle(KeyEvent::from(K::Char('?')));
    assert_eq!(state.handle(KeyEvent::from(K::Tab)), Action::None);
}

#[test]
fn a_click_on_the_index_goes_to_that_section_and_beside_the_sheet_is_not_its() {
    use crate::tui::keys::Action;
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    let state = opened(140, 44);
    let screen = crate::tui::screen_for(Rect::new(0, 0, 140, 44), &state);
    let crate::tui::Screen::Panels(panels) = screen else { panic!() };
    let (parts, _) = laid(crate::tui::modal_body(&panels), state.doc().unwrap());
    let click = |column, row| crate::tui::document_click(&state, screen, MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE });
    assert_eq!(click(parts.index.x + 2, parts.index.y + 3), Some(Action::HelpSection(3)));
    assert_eq!(click(parts.text.x + 2, parts.text.y), Some(Action::None));
    assert_eq!(click(parts.area.x - 1, parts.area.y), None, "the help's own rule closes it");
}
