//! The selector's picture alone (chat-decision-selector S2, S2d, S3): its rows, its colours and the cells of its buttons.
use super::*;
use crate::tui::universe::{BRIGHT_STAR, RING, STAR_COLORS};

fn labels(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn text(row: &[Span]) -> String {
    row.iter().map(|span| span.content.as_ref()).collect()
}

fn cells(row: &[Span]) -> usize {
    row.iter().map(Span::width).sum()
}

/// The cells of `row` from column `x`, `width` of them (every glyph of a selector is one cell wide).
fn cut(row: &[Span], x: usize, width: usize) -> String {
    text(row).chars().skip(x).take(width).collect()
}

/// The span of `row` whose text is `content`.
fn span<'a>(row: &'a [Span<'static>], content: &str) -> &'a Span<'static> {
    row.iter().find(|span| span.content == content).unwrap_or_else(|| panic!("{content:?} not in {:?}", text(row)))
}

const CARD: [&str; 3] = ["Sí", "No", "Otra respuesta"];

#[test]
fn the_buttons_are_numbered_from_one_behind_a_ringed_planet_each_under_a_strip_of_sky() {
    let drawn = draw(&labels(&CARD), Pick::Open, 95, NIGHT);
    assert_eq!(drawn.rows.len(), 2, "a strip of sky and one row of buttons");
    assert_eq!(text(&drawn.rows[1]), "─●─  1  Sí   ─●─  2  No   ─●─  3  Otra respuesta");
    // The sky: the universe's own glyphs and colours, nothing else, and no wider than the buttons under it.
    let sky = &drawn.rows[0];
    assert!(cells(sky) <= cells(&drawn.rows[1]), "{:?}", text(sky));
    let stars: Vec<&Span> = sky.iter().filter(|span| span.content.trim() != "").collect();
    assert!(stars.len() >= 4, "{:?}", text(sky));
    for star in stars {
        assert!(["·", "⋆", "✦"].contains(&star.content.as_ref()), "{:?}", star.content);
        let colour = star.style.fg.unwrap();
        assert!(colour == BRIGHT_STAR || STAR_COLORS.contains(&colour), "{colour:?}");
    }
    // A planet heads each button, each in a palette colour of its own, its ring in a dimmer shade of it.
    let planets: Vec<Color> = drawn.rows[1].iter().filter(|span| span.content == "●").map(|span| span.style.fg.unwrap()).collect();
    assert_eq!(planets, [theme::LAVENDER, theme::CYAN, RING]);
    let rings: Vec<Color> = drawn.rows[1].iter().filter(|span| span.content == "─").map(|span| span.style.fg.unwrap()).collect();
    assert_eq!(rings.len(), 6, "a ring on both sides of every planet");
    assert!(rings.iter().zip([0, 0, 1, 1, 2, 2]).all(|(ring, planet)| *ring == theme::mix(NIGHT, planets[planet], 0.5)), "{rings:?}");
    // The digit is a key cap in its planet's colour.
    for (digit, planet) in [" 1 ", " 2 ", " 3 "].into_iter().zip(&planets) {
        let cap = span(&drawn.rows[1], digit);
        assert_eq!((cap.style.fg, cap.style.bg), (Some(*planet), Some(theme::mix(NIGHT, *planet, 0.2))), "{digit}");
        assert!(cap.style.add_modifier.contains(Modifier::BOLD));
    }
    // Two labels number 1 and 2 with no gap, and a fourth label has no button.
    assert_eq!(text(&draw(&labels(&["Autorizar", "No"]), Pick::Open, 95, NIGHT).rows[1]), "─●─  1  Autorizar   ─●─  2  No");
    let four = draw(&labels(&["a", "b", "c", "d"]), Pick::Open, 95, NIGHT);
    assert_eq!(text(&four.rows[1]), "─●─  1  a   ─●─  2  b   ─●─  3  c");
    assert!(draw(&labels(&[]), Pick::Open, 95, NIGHT).rows.is_empty(), "nothing to choose, nothing drawn");
}

#[test]
fn every_colour_is_the_palettes_and_the_picture_is_the_same_every_frame() {
    let card = theme::mix(NIGHT, theme::AMBER, 0.14);
    for ground in [NIGHT, card] {
        for pick in [Pick::Open, Pick::Chosen(1), Pick::Closed] {
            for room in [95, 29, 14, 4] {
                let drawn = draw(&labels(&CARD), pick, room, ground);
                assert_eq!(drawn, draw(&labels(&CARD), pick, room, ground), "no chance in it: {pick:?} {room}");
                for span in drawn.rows.iter().flatten() {
                    let (fg, bg) = (span.style.fg.expect("explicit"), span.style.bg.expect("explicit"));
                    assert!(theme::themed(fg) && (theme::themed(bg) || bg == card), "{:?} {fg:?} on {bg:?} ({pick:?}, {room})", span.content);
                    assert_eq!(span.width(), span.content.chars().count(), "one cell a glyph: {:?}", span.content);
                    assert!(!span.content.contains('\u{FE0F}'), "no emoji form: {:?}", span.content);
                }
            }
        }
    }
}

#[test]
fn no_row_is_wider_than_the_room_and_two_buttons_never_share_a_cell() {
    let sets = [labels(&CARD), labels(&["Autorizar", "No"]), labels(&["Publicar la rama ahora mismo", "Esperar a que terminen todas las pruebas", "Cancelar"]), labels(&["x"])];
    for set in &sets {
        for room in 0..=120 {
            let drawn = draw(set, Pick::Open, room, NIGHT);
            for row in &drawn.rows {
                assert!(cells(row) <= room, "room {room}: {:?}", text(row));
            }
            for (i, hit) in drawn.hits.iter().enumerate() {
                assert!(hit.width > 0 && hit.x + hit.width <= room && hit.row < drawn.rows.len(), "room {room}: {hit:?}");
                for other in &drawn.hits[i + 1..] {
                    let apart = hit.row != other.row || hit.x + hit.width <= other.x || other.x + other.width <= hit.x;
                    assert!(apart || hit.button == other.button, "room {room}: {hit:?} over {other:?}");
                }
            }
            if room >= 3 {
                // Every button is there, and every character of its label, in order (a wrapped label keeps its words).
                for (n, label) in set.iter().enumerate() {
                    let own: String = drawn.hits.iter().filter(|hit| hit.button == n).map(|hit| cut(&drawn.rows[hit.row], hit.x, hit.width)).collect();
                    let squeezed = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
                    assert!(squeezed(&own).ends_with(&squeezed(label)), "room {room}: {own:?} lost {label:?}");
                    assert!(own.contains(&(n + 1).to_string()), "room {room}: button {} lost its number: {own:?}", n + 1);
                }
            } else {
                assert!(drawn.rows.is_empty() && drawn.hits.is_empty(), "room {room}: no room, no selector");
            }
        }
    }
}

#[test]
fn a_narrow_room_stacks_the_buttons_wraps_their_labels_and_drops_the_ring_then_the_planet() {
    // Not enough for one row: a button a row, still ringed.
    let stacked = draw(&labels(&CARD), Pick::Open, 29, NIGHT);
    let rows: Vec<String> = stacked.rows.iter().map(|row| text(row)).collect();
    assert_eq!(rows[1..], ["─●─  1  Sí", "─●─  2  No", "─●─  3  Otra respuesta"], "{rows:?}");
    assert!(rows[0].chars().any(|c| "·⋆✦".contains(c)) && rows[0].chars().all(|c| " ·⋆✦".contains(c)), "the sky is still over them: {rows:?}");
    // Narrower: the planet without its ring, and a label that does not fit wraps under itself.
    let bare = draw(&labels(&CARD), Pick::Open, 14, NIGHT);
    let rows: Vec<String> = bare.rows.iter().map(|row| text(row)).collect();
    assert_eq!(rows[1..], ["●  1  Sí", "●  2  No", "●  3  Otra", "      respuest", "      a"], "{rows:?}");
    assert_eq!(bare.hits.iter().filter(|hit| hit.button == 2).count(), 3, "every row of a wrapped button is that button");
    // Narrower still: the digit and the words.
    let tiny = draw(&labels(&["Sí", "No"]), Pick::Open, 6, NIGHT);
    let rows: Vec<String> = tiny.rows.iter().map(|row| text(row)).collect();
    assert_eq!(rows[1..], ["1 Sí", "2 No"], "{rows:?}");
}

#[test]
fn a_hit_is_the_cells_of_its_button_from_its_planet_to_the_end_of_its_label() {
    let drawn = draw(&labels(&CARD), Pick::Open, 95, NIGHT);
    let cuts: Vec<(usize, String)> = drawn.hits.iter().map(|hit| (hit.button, cut(&drawn.rows[hit.row], hit.x, hit.width))).collect();
    assert_eq!(cuts, [(0, "─●─  1  Sí".to_owned()), (1, "─●─  2  No".to_owned()), (2, "─●─  3  Otra respuesta".to_owned())]);
    assert!(drawn.hits.iter().all(|hit| hit.row == 1), "the sky is no button");
}

#[test]
fn an_answered_selector_keeps_its_chosen_button_lit_and_dims_the_others() {
    let lit = |row: &[Span<'static>], digit: &str, label: &str, planet: Color| {
        let (cap, words) = (span(row, digit).clone(), span(row, label).clone());
        (cap.style.bg == Some(planet) && cap.style.fg == Some(NIGHT), words.style.add_modifier.contains(Modifier::BOLD), words.style.fg)
    };
    let open = draw(&labels(&CARD), Pick::Open, 95, NIGHT);
    for (digit, label, planet) in [(" 1 ", "Sí", theme::LAVENDER), (" 2 ", "No", theme::CYAN), (" 3 ", "Otra respuesta", RING)] {
        assert_eq!(lit(&open.rows[1], digit, label, planet), (false, false, Some(theme::TEXT)), "open: every label reads as text");
    }
    let chosen = draw(&labels(&CARD), Pick::Chosen(1), 95, NIGHT);
    assert_eq!(text(&chosen.rows[1]), text(&open.rows[1]), "closing changes no word");
    assert_eq!(lit(&chosen.rows[1], " 2 ", "No", theme::CYAN), (true, true, Some(theme::TEXT)), "the chosen one: a filled cap and a bold label");
    assert_eq!(lit(&chosen.rows[1], " 1 ", "Sí", theme::LAVENDER), (false, false, Some(theme::MUTED)));
    assert_eq!(lit(&chosen.rows[1], " 3 ", "Otra respuesta", RING), (false, false, Some(theme::MUTED)));
    let planets = |drawn: &Drawn| drawn.rows[1].iter().filter(|span| span.content == "●").map(|span| span.style.fg.unwrap()).collect::<Vec<_>>();
    assert_eq!(planets(&chosen), [theme::mix(NIGHT, theme::LAVENDER, 0.4), theme::CYAN, theme::mix(NIGHT, RING, 0.4)], "its planet stays lit, the others dim");
    // Closed without an answer: all of them dim. On a card's tint the quiet labels keep the readable neutral.
    let closed = draw(&labels(&CARD), Pick::Closed, 95, NIGHT);
    assert!(planets(&closed).iter().zip([theme::LAVENDER, theme::CYAN, RING]).all(|(dim, planet)| *dim == theme::mix(NIGHT, planet, 0.4)));
    let card = theme::mix(NIGHT, theme::AMBER, 0.14);
    assert_eq!(span(&draw(&labels(&CARD), Pick::Chosen(0), 95, card).rows[1], "No").style.fg, Some(theme::NEUTRAL));
}

/// `drawn` as the chat draws it, a `Paragraph` of its rows, in a buffer a few cells wider than `room`.
fn painted(drawn: &Drawn, room: usize) -> ratatui::buffer::Buffer {
    use ratatui::widgets::Widget;
    let area = ratatui::layout::Rect::new(0, 0, room as u16 + 4, drawn.rows.len() as u16);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    let lines: Vec<ratatui::text::Line> = drawn.rows.iter().cloned().map(ratatui::text::Line::from).collect();
    ratatui::widgets::Paragraph::new(lines).render(area, &mut buf);
    buf
}

/// The cells of `buf` that show button `n`, read from the buffer alone: `buf` is the selector painted with that button
/// chosen, so it is the only one whose planet, ring, cap and label are lit. From its first lit cell to the last cell
/// of its last lit glyph, on every row it has one.
fn shown(buf: &ratatui::buffer::Buffer, n: usize) -> Vec<(usize, usize)> {
    use ratatui::buffer::CellWidth;
    let colour = [theme::LAVENDER, theme::CYAN, RING][n];
    let mut cells = Vec::new();
    for y in 0..buf.area.height {
        let lit: Vec<(u16, u16)> = (0..buf.area.width).filter_map(|x| {
            let cell = &buf[(x, y)];
            let bold = cell.modifier.contains(Modifier::BOLD);
            let head = (cell.symbol() == "●" && cell.fg == colour) || (cell.symbol() == "─" && cell.fg == theme::mix(NIGHT, colour, 0.5)) || cell.bg == colour || (bold && cell.fg == colour);
            let label = bold && cell.fg == theme::TEXT;
            (head || label).then(|| (x, x + cell.symbol().cell_width().max(1) - 1))
        }).collect();
        if let (Some((first, _)), Some(last)) = (lit.first(), lit.iter().map(|(_, end)| *end).max()) {
            cells.extend((*first..=last).map(|x| (usize::from(x), usize::from(y))));
        }
    }
    cells
}

#[test]
fn every_cell_that_shows_a_button_hits_it_and_no_other_cell_does_whatever_the_label_holds() {
    // A label is the model's text: emoji joined by zero-width joiners, emoji made by a variation selector, wide CJK
    // glyphs, letters with combining accents. Whatever cells the frame draws a button on are the cells that hit it.
    use ratatui::buffer::CellWidth;
    let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
    let sets = [
        labels(&[&format!("{family}{family} Borrar todo"), "Conservar"]),
        labels(&[&format!("{family} Uno"), "Dos", "Tres"]),
        labels(&["⚠\u{fe0f} Revisar", "🛠\u{fe0f} Arreglar ahora", "1\u{fe0f}\u{20e3} Primero"]),
        labels(&["保存して続ける", "キャンセル", "日本語のラベル"]),
        labels(&["Si\u{301}, publi\u{301}calo", "Cafe\u{301} despue\u{301}s", "No"]),
        labels(&["🏳\u{fe0f}\u{200d}🌈 Bandera", "👍🏽 Vale", "🇪🇸 España"]),
        labels(&["⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}", "\u{200d}\u{fe0f}x"]),
        labels(&CARD),
    ];
    for set in &sets {
        for room in [140, 60, 31, 24, 17, 12, 9, 5, 3] {
            let open = draw(set, Pick::Open, room, NIGHT);
            let mut owner = std::collections::HashMap::new();
            for n in 0..set.len() {
                let lit = draw(set, Pick::Chosen(n), room, NIGHT);
                assert_eq!(lit.hits, open.hits, "{set:?}, room {room}: lighting a button moves no cell");
                let buf = painted(&lit, room);
                for y in 0..buf.area.height {
                    for x in 0..buf.area.width {
                        let cell = &buf[(x, y)];
                        let end = usize::from(x) + usize::from(cell.symbol().cell_width().max(1));
                        assert!(cell.symbol() == " " || end <= room, "{set:?}, room {room}: {:?} at ({x}, {y}) is drawn past the room", cell.symbol());
                    }
                }
                let cells = shown(&buf, n);
                assert!(!cells.is_empty(), "{set:?}, room {room}: button {} is not drawn", n + 1);
                for cell in cells {
                    assert_eq!(owner.insert(cell, n), None, "{set:?}, room {room}: two buttons are drawn on {cell:?}");
                }
            }
            for y in 0..open.rows.len() {
                for x in 0..room + 4 {
                    let hit: Vec<usize> = open.hits.iter().filter(|hit| hit.row == y && (hit.x..hit.x + hit.width).contains(&x)).map(|hit| hit.button).collect();
                    let drawn: Vec<usize> = owner.get(&(x, y)).into_iter().copied().collect();
                    assert_eq!(hit, drawn, "{set:?}, room {room}: cell ({x}, {y}) hits {hit:?} and shows {drawn:?}");
                }
            }
        }
    }
}

/// chat-mejoras S7: a card's buttons are key caps alone, with no strip of sky and no planets, and their cells are the
/// ones drawn, the first row of buttons being row 0.
#[test]
fn the_buttons_of_a_card_are_key_caps_alone_and_their_cells_are_the_ones_drawn() {
    let ground = theme::mix(NIGHT, theme::AMBER, 0.14);
    let drawn = draw_caps(&labels(&CARD), Pick::Open, 95, ground);
    assert_eq!(drawn.rows.len(), 1, "one row of buttons and nothing over it");
    assert_eq!(text(&drawn.rows[0]), " 1  Sí    2  No    3  Otra respuesta");
    assert!(drawn.rows[0].iter().all(|span| !["●", "─", "·", "⋆", "✦"].contains(&span.content.trim())), "{:?}", text(&drawn.rows[0]));
    assert_eq!(drawn.hits, [Hit { row: 0, x: 0, width: 6, button: 0 }, Hit { row: 0, x: 9, width: 6, button: 1 }, Hit { row: 0, x: 18, width: 18, button: 2 }]);
    for hit in &drawn.hits { assert!(cut(&drawn.rows[hit.row], hit.x, hit.width).starts_with(&format!(" {} ", hit.button + 1))); }
    // The caps keep the colours of the buttons of `draw`, on the card's ground between them.
    assert_eq!(span(&drawn.rows[0], " 1 ").style, span(&draw(&labels(&CARD), Pick::Open, 95, ground).rows[1], " 1 ").style);
    // Too narrow for one row: a row for each, its label wrapped under itself; under three cells, nothing.
    let narrow = draw_caps(&labels(&CARD), Pick::Open, 14, ground);
    assert_eq!(narrow.rows.iter().map(|row| text(row)).collect::<Vec<_>>(), [" 1  Sí", " 2  No", " 3  Otra", "    respuesta"]);
    assert!(narrow.rows.iter().all(|row| cells(row) <= 14));
    assert_eq!(narrow.hits.iter().map(|hit| (hit.row, hit.button)).collect::<Vec<_>>(), [(0, 0), (1, 1), (2, 2), (3, 2)]);
    assert!(draw_caps(&labels(&CARD), Pick::Open, 2, ground).rows.is_empty());
    // The chosen one stays lit once the card is answered.
    let answered = draw_caps(&labels(&CARD), Pick::Chosen(1), 95, ground);
    assert_eq!(span(&answered.rows[0], " 2 ").style.bg, Some(theme::CYAN));
}
