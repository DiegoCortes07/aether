use super::*;

const KINDS: [Kind; 7] = [Kind::Claude, Kind::Codex, Kind::Agy, Kind::Deepseek, Kind::Opencode, Kind::Rose, Kind::Other];

/// The rows of a sprite as text, a blank where it draws nothing.
fn drawn(kind: Kind, asleep: bool) -> [String; 4] {
    let mut rows: [Vec<char>; 4] = std::array::from_fn(|_| vec![' '; COLS]);
    for cell in kind.sprite().cells(asleep) { rows[cell.row][cell.col] = cell.glyph; }
    rows.map(|row| row.into_iter().collect())
}

fn text(spans: &[Span<'static>]) -> String {
    spans.iter().map(|span| span.content.as_ref()).collect()
}

#[test]
fn every_cloud_rider_has_its_own_face_in_both_sizes_and_the_same_cloud() {
    let mut faces = std::collections::HashSet::new();
    let mut heads = std::collections::HashSet::new();
    for profile in ["claude", "codex", "agy", "deepseek", "opencode", "gentle-shell", "other"] {
        let rider = portrait("codex", None, Some(profile));
        let large = rider.lines();
        let [head, feet] = rider.miniature();
        assert_eq!(rider.who, theme::identity(profile));
        assert_eq!(large.len(), usize::from(ROWS));
        assert!(large.iter().all(|line| line.width() == COLS));
        assert!(faces.insert((text(&large[0].spans), text(&large[1].spans))), "{profile}");
        assert_eq!(text(&large[2].spans), " ⣀⣀⣴⠞⠛⠛⢶⣄⣠⣤⡀");
        assert_eq!(text(&large[3].spans), "⠺⣯⣥⣤⣤⣤⣤⣤⣭⣤⣬⠟");
        assert_eq!(text(&head).chars().count(), MINI_COLS);
        assert!(heads.insert(text(&head)), "{profile}");
        assert_eq!(text(&feet), "⢤⣊⣉⣒⡦");
        assert_ne!(large, mascot(profile, None));

        let sprite = rider.sprite();
        assert!(sprite.dots.iter().all(|row| row.len() == 2 * COLS));
        assert!(sprite.inks.iter().all(|row| row.len() == COLS));
        let glyphs = |asleep| sprite.cells(asleep).into_iter().map(|c| c.glyph).collect::<String>();
        assert_eq!(glyphs(false) == glyphs(true), profile == "gentle-shell");
    }
}

#[test]
fn every_sprite_is_24_by_16_dots_in_known_inks() {
    for kind in KINDS {
        let sprite = kind.sprite();
        for row in sprite.dots {
            assert_eq!(row.len(), 2 * COLS, "{kind:?}: {row}");
            assert!(row.chars().all(|dot| ".#eo".contains(dot)), "{kind:?}: {row}");
        }
        let known = if kind == Kind::Rose { "prgs" } else { "#am" };
        for row in sprite.inks {
            assert_eq!(row.len(), COLS, "{kind:?}: {row}");
            assert!(row.chars().all(|part| known.contains(part)), "{kind:?}: {row}");
        }
    }
}

#[test]
fn every_mascot_is_4_lines_of_12_cells_drawn_in_dots() {
    for (agent, source) in [("claude", None), ("codex", None), ("agy", None), ("deepseek", None), ("opencode", None), ("claude", Some("gentle-shell")), ("mystery", None)] {
        let lines = mascot(agent, source);
        assert_eq!(lines.len(), 4);
        for line in &lines {
            assert!(line.spans.len() == COLS && line.width() == COLS, "{agent}: {line}");
            for span in &line.spans {
                let dots = span.content.chars().all(|c| ('\u{2801}'..='\u{28ff}').contains(&c));
                // A cell with no dots leaves alone what is under it.
                assert!(dots && span.style.fg.is_some() || *span == Span::raw(" "), "{agent}: {span:?}");
                assert_eq!(span.style.bg, None, "{agent}: {span:?}");
            }
        }
    }
}

#[test]
fn the_sprite_of_claude_has_its_eyes_open_awake_and_two_slits_asleep() {
    assert_eq!(drawn(Kind::Claude, false), ["  ⣠⣤⣤⣤⣤⣤⣤⣄  ", "  ⣿⣿⠛⣿⣿⠛⣿⣿  ", " ⣿⣿⣿⣤⣿⣿⣤⣿⣿⣿ ", "  ⣿⠛⣿⠛⠛⣿⠛⣿  "]);
    assert_eq!(drawn(Kind::Claude, true), ["  ⣠⣤⣤⣤⣤⣤⣤⣄  ", "  ⣿⣿⣿⣿⣿⣿⣿⣿  ", " ⣿⣿⣿⣭⣿⣿⣭⣿⣿⣿ ", "  ⣿⠛⣿⠛⠛⣿⠛⣿  "]);
}

#[test]
fn asleep_every_eye_closes_and_nothing_else_moves() {
    for kind in KINDS {
        let (awake, asleep) = (drawn(kind, false), drawn(kind, true));
        // The rose has no eyes.
        assert_eq!(awake == asleep, kind == Kind::Rose, "{kind:?}");
        let has_eyes = |row: usize, col: usize| kind.sprite().dots[4 * row..4 * row + 4].iter().any(|dots| dots[2 * col..2 * col + 2].contains(['e', 'o']));
        for (row, (open, closed)) in awake.iter().zip(&asleep).enumerate() {
            for (col, (a, b)) in open.chars().zip(closed.chars()).enumerate() {
                assert!(a == b || has_eyes(row, col), "{kind:?} {row},{col}: {a} {b}");
            }
        }
    }
    // The eyes of a screen are lit: closed, only their last row stays.
    assert_eq!((drawn(Kind::Opencode, false)[1].as_str(), drawn(Kind::Opencode, true)[1].as_str()), (" ⣿  ⣿  ⣿  ⣿ ", " ⣿  ⣀  ⣀  ⣿ "));
}

#[test]
fn a_cell_says_how_much_of_it_the_creature_takes_with_its_eyes_in_it() {
    let cells = Kind::Claude.sprite().cells(false);
    let share = |col: usize, row: usize| cells.iter().find(|cell| (cell.col, cell.row) == (col, row)).map(|cell| cell.share);
    assert_eq!([share(0, 0), share(2, 0), share(3, 0), share(4, 1)], [None, Some(0.375), Some(0.5), Some(1.0)]);
    assert!(KINDS.iter().flat_map(|kind| kind.sprite().cells(true)).all(|cell| cell.share > 0.0 && cell.share <= 1.0));
}

#[test]
fn the_sprite_follows_the_source_then_the_agent_with_its_aliases() {
    assert_eq!(kind_of("claude", Some("gentle-shell")), Kind::Rose);
    assert_eq!(kind_of("codex", Some("gentle-shell")), Kind::Rose);
    assert_eq!(kind_of("gentle-shell", None), Kind::Rose);
    assert_eq!(kind_of("claude", None), Kind::Claude);
    assert_eq!(kind_of("openai", None), Kind::Codex);
    assert_eq!(kind_of("codex", None), Kind::Codex);
    assert_eq!(kind_of("gemini", None), Kind::Agy);
    assert_eq!(kind_of("agy", None), Kind::Agy);
    assert_eq!(kind_of("deepseek", None), Kind::Deepseek);
    assert_eq!(kind_of("opencode", None), Kind::Opencode);
    assert_eq!(kind_of("opencode-go", None), Kind::Opencode);
    assert_eq!(kind_of("mystery", None), Kind::Other);
    assert_eq!(kind_of("", Some("other")), Kind::Other);
}

#[test]
fn every_portrait_is_two_rows_of_five_cells_in_the_ink_of_its_agent() {
    let ink = Color::Rgb(1, 2, 3);
    for (name, head, feet) in [
        ("claude", "⢰⡶⣶⢶⡆", "⢻⢷⠿⡾⡟"),
        ("codex", "⢐⣤⣤⣤⡂", "⠿⣼⠿⣧⠿"),
        ("openai", "⢐⣤⣤⣤⡂", "⠿⣼⠿⣧⠿"),
        ("agy", "⢠⡴⣶⢦⡄", "⠘⣓⣛⣚⠃"),
        ("gemini", "⢠⡴⣶⢦⡄", "⠘⣓⣛⣚⠃"),
        ("deepseek", "⠠⡠⠀⠰⡴", "⢾⣹⣿⣷⡷"),
        ("opencode", "⣴⢒⠒⡒⣦", "⠻⣬⠤⣥⠟"),
        ("opencode-go", "⣴⢒⠒⡒⣦", "⠻⣬⠤⣥⠟"),
        ("mystery", "⣀⡤⣶⢤⣀", "⠙⠷⣿⠾⠋"),
    ] {
        let rows = miniature(kind_of(name, None), ink);
        assert_eq!([text(&rows[0]), text(&rows[1])], [head, feet], "{name}");
        assert!(rows.iter().flatten().all(|span| span.style == Style::new().fg(ink)), "{name}");
        assert!(rows.iter().all(|row| row.iter().map(Span::width).sum::<usize>() == MINI_COLS), "{name}");
    }
}

#[test]
fn the_rose_of_a_list_has_green_leaves() {
    let pink = theme::identity("gentle-shell").color;
    let [head, feet] = portrait("codex", Some("gentle-shell"), None).miniature();
    assert_eq!([text(&head), text(&feet)], ["⢰⣞⠭⢷⡆", "⠲⣌⣿⣡⠖"]);
    assert!(head.iter().all(|span| span.style.fg == Some(pink)));
    assert_eq!(feet.iter().map(|span| (span.width(), span.style.fg)).collect::<Vec<_>>(), [(2, Some(LEAF)), (1, Some(pink)), (2, Some(LEAF))]);
}

#[test]
fn the_palette_shades_the_brand_colour_towards_white_and_black() {
    let tone = Color::Rgb(244, 140, 95);
    let ink = palette(tone, false);
    assert_eq!(ink('#'), tone);
    assert_eq!(ink('a'), Color::Rgb(250, 203, 183)); // towards white by 0.55
    assert_eq!(ink('m'), Color::Rgb(122, 70, 48)); // towards black by 0.5 (47.5 rounds to 48)
    // The rose has its own, whatever the tone.
    assert_eq!(['p', 'r', 'g', 's'].map(ink), [Color::Rgb(0xff, 0x1f, 0x7a), Color::Rgb(0xc2, 0x18, 0x5b), LEAF, Color::Rgb(0x2e, 0x7d, 0x46)]);
}

#[test]
fn on_a_light_ground_the_light_part_of_a_mascot_is_closer_to_its_body_and_the_dark_one_is_the_same() {
    let tone = Color::Rgb(96, 2, 202);
    assert_eq!(shades(tone, false), [Color::Rgb(183, 141, 231), Color::Rgb(48, 1, 101)]);
    assert_eq!(shades(tone, true), [Color::Rgb(128, 53, 213), Color::Rgb(48, 1, 101)]);
}

#[test]
fn the_mascot_wears_the_s19_brand_colour_and_the_parts_of_its_own() {
    let ink = |agent: &str, source: Option<&str>, row: usize, col: usize| mascot(agent, source)[row].spans[col].style.fg;
    for agent in ["claude", "codex", "agy", "deepseek", "opencode"] {
        assert_eq!(ink(agent, None, 2, 2), Some(theme::identity(agent).color), "{agent}");
    }
    assert_eq!(ink("mystery", None, 2, 2), Some(Color::Cyan));
    let part = |agent: &str, at: usize| Some(shades(theme::identity(agent).color, false)[at]);
    assert_eq!(ink("codex", None, 0, 2), part("codex", 0), "its antennae are lit");
    assert_eq!(ink("agy", None, 3, 5), part("agy", 1), "it hovers over its shadow");
    assert_eq!(ink("deepseek", None, 3, 3), part("deepseek", 0), "its belly is pale");
    assert_eq!(ink("opencode", None, 1, 4), part("opencode", 0), "its eyes shine");
    assert_eq!(ink("claude", Some("gentle-shell"), 0, 3), Some(Color::Rgb(0xff, 0x1f, 0x7a)));
    assert_eq!(ink("claude", Some("gentle-shell"), 2, 1), Some(LEAF));
}
