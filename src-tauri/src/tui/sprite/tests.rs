use super::*;

fn text(spans: &[Span<'static>]) -> String {
    spans.iter().map(|span| span.content.as_ref()).collect()
}

#[test]
fn fauna_matches_the_local_and_cloud_portraits_in_both_sizes() {
    // The approved sheet: docs/prototipos/monitos-fauna.svg. Order: detail, cloud detail, list, cloud list.
    for (profile, local, remote, mini, small_remote) in [
        ("agy", ["⠐⢦⣀⡶⠰⣏⣹⡆⣾⣉⡷ ", "⣴⠿⣿⠿⣦⣰⡿⣿⣿⢷⣄ ", "⢿⣤⠿⣤⣿⢻⣧⣿⣿⣼⠟⠉", " ⠩⠟⠩⠗ ⠽⠋⠽⠂  "], ["⠐⢦⣠⡖⠐⢯⣝⣦⣺⡭⠓ ", "⣾⣉⣿⣉⣷⢾⣏⣿⣿⣹⡷⠤", "⠈⠑⠚⠋⣠⣶⣶⣄⠙⠋  ", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⢐⣄⣶⣰⡆", "⠣⡧⢿⠿⠓"], ["⡐⡤⣶⣴⣆", "⢴⣾⣿⣶⡤"]),
        ("codex", [" ⣴⠟⢻⣦⣀⣀⣴⡟⠻⣦ ", " ⣿⣶⢾⣯⣯⣽⣽⡷⣶⣿ ", " ⣈⠻⣷⣮⣭⣭⣵⣾⠟⣁ ", "⠾⣻⠥⣿⡁⠿⠿⢈⣿⠬⣟⠷"], [" ⣴⠟⢻⣦⣀⣀⣴⡟⠻⣦ ", " ⠻⣿⣵⣛⠷⠾⣛⣮⣿⠟ ", " ⠐⠛⠛⣠⣶⣶⣄⠛⠛⠂ ", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⡴⢦⣀⡴⢦", "⣙⡯⠭⢽⣋"], ["⡴⢦⣀⡴⢦", "⢴⣾⣿⣶⡤"]),
        ("claude", ["⣴⣿⣠⡆    ⢰⣄⣿⣦", "⠈⢻⣏⣤⠾⣷⣾⠷⣤⣹⡟⠁", "⢙⣲⣿⣿⢤⣿⣿⡤⣿⣿⣖⡋", "⠉⡴⠚⣫⠗⠒⠒⠺⣝⠓⢦⠉"], ["⢴⣿⣴⠆⣠⣄⣠⣄⠰⣦⣿⡦", "⣠⠼⣿⣿⡤⠿⠿⢤⣿⣿⠧⣄", "⠐⠋⠙⠛⣠⣶⣶⣄⠛⠋⠙⠂", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⢦⢆⣀⡰⡴", "⢚⠯⣶⠽⡓"], ["⢦⡆⣤⢰⡴", "⢴⣾⣿⣶⡤"]),
        ("opencode", [" ⢿⣶⣤⣀⣤⣤⣀⣤⣶⡿ ", " ⣾⡏⢹⣷⠘⠃⣾⡏⢹⣷ ", "⢸⣯⡛⣿⢯⡼⢧⡽⣿⢛⣽⡇", " ⠙⣧⣭⠓⠒⠒⠚⣭⣼⠋ "], [" ⢻⣷⣦⡤⠄⠠⢤⣴⣾⡟ ", "⢀⣿⣇⣸⣿⢰⡆⣿⣇⣸⣿⡀", "⠈⠓⠛⠉⣠⣶⣶⣄⠉⠛⠚⠁", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⢰⣤⣀⣤⡆", "⠸⣾⠭⣷⠇"], ["⢰⢤⣤⡤⡆", "⢴⣾⣿⣶⡤"]),
        ("gentle-shell", ["⠰⡶ ⢶⠆⣠⡴⢟⣛⡻⢦⣄", "⣠⠷⣶⠾⣄⣿⢰⡏⣭⣹⡆⣿", "⠻⣖⣛⣲⣿⠙⢮⣑⣒⣒⣲⠏", " ⠈⠻⠿⠿⠿⠿⠿⠿⠿⠿⠓"], ["⠐⡖ ⢲⠂⣴⠞⣫⣭⣝⠳⣦", "⣾⣉⣿⣉⣷⢿⡸⠇⠶⠼⣇⡿", "⠈⠓⠚⠛⣠⣶⣶⣄⠙⠛⠉ ", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⢄⠄⡔⣒⢢", "⢯⣧⣓⣚⣜"], ["⢄⣄⢶⣒⡄", "⢴⣾⣿⣶⡤"]),
        ("deepseek", ["  ⢀⣀⣠⣴⣾⣏    ", "⣠⣾⡟⢻⣿⣿⣿⣿⣧⡙⢲⡟", "⢿⣿⣛⣛⣿⡝⣿⠛⢿⡿⠋ ", " ⠙⠻⠿⠿⠗⠋     "], [" ⣀⣤⣴⣶⣾⣯⣀ ⠰⣦⡶", "⣾⣿⣧⣼⡿⢿⣿⣿⣿⠦⠼⠃", "⠙⠓⠒⠊⣠⣶⣶⣄⠉   ", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⢀⣠⣴⡂⣤", "⠻⢾⣭⠟⠁"], ["⣠⢤⣶⣠⠴", "⢴⣾⣿⣶⡤"]),
        ("mystery", [" ⣿⣦⣄⣀⣀⣠⣴⣿   ", "⢸⣿⠉⣿⣿⣿⣿⠉⣿⡇⢠⣄", "⠵⠺⢿⣍⣓⣚⣩⡿⠗⠮ ⣿", " ⢠⣿⣿⠒⠒⣿⣿⡴⠶⠾⠋"], ["⢀⣿⣶⣦⣤⣤⣴⣶⣿⡀ ⣀", "⢜⣻⣤⠿⣟⣻⠿⣤⣟⡣⢚⡭", "⠉⠈⠛⠋⣠⣶⣶⣄⠙⠛⠚⠁", "⠠⣾⣿⣓⣛⣿⣿⣿⣾⣿⣷⠄"],
            ["⣰⣄⣠⣆⢀", "⢻⡞⢳⡿⠼"], ["⣰⢄⡠⣆⣄", "⢴⣾⣿⣶⡤"]),
    ] {
        let here = portrait(profile, None, None);
        // The provider behind a cloud session need not be the program on the node.
        let there = portrait("codex", None, Some(profile));
        for (face, detail, small) in [(here, local, mini), (there, remote, small_remote)] {
            assert_eq!(face.who, theme::identity(profile));
            let lines = face.lines();
            assert_eq!(lines.len(), usize::from(ROWS));
            for (line, expected) in lines.iter().zip(detail) {
                assert_eq!(line.width(), COLS);
                assert_eq!(text(&line.spans), expected, "{profile}");
                for span in &line.spans {
                    assert_eq!(span.style.bg, None);
                    if span.content == " " {
                        assert_eq!(*span, Span::raw(" "));
                    } else {
                        assert!(span.style.fg.is_some());
                    }
                }
            }
            for (row, expected) in face.miniature().iter().zip(small) {
                assert_eq!(row.iter().map(Span::width).sum::<usize>(), MINI_COLS);
                assert_eq!(text(row), expected, "{profile}");
                assert!(row.iter().all(|span| span.style.fg.is_some() && span.style.bg.is_none()));
            }
        }
    }
}

#[test]
fn fauna_inks_are_defined_and_only_the_eyes_move_at_rest() {
    for profile in ["claude", "codex", "agy", "deepseek", "opencode", "gentle-shell", "other"] {
        for cloud in [None, Some(profile)] {
            let sprite = portrait(profile, None, cloud).sprite();
            for row in sprite.dots {
                assert!(row.iter().all(|dot| b".#e".contains(dot)));
            }
            for ink in sprite.inks.iter().flat_map(|row| row.iter())
                .chain(sprite.mini.iter().flat_map(|(_, row)| row.iter()))
            {
                assert!(sprite.colour(*ink, false).is_some(), "{profile}: {ink}");
                assert!(sprite.colour(*ink, true).is_some(), "{profile}: {ink}");
            }
            let awake = sprite.cells(false);
            let asleep = sprite.cells(true);
            assert_eq!(awake.len(), asleep.len());
            assert!(awake.iter().zip(&asleep).any(|(a, b)| a.glyph != b.glyph), "{profile}");
            for (a, b) in awake.iter().zip(&asleep) {
                assert_eq!((a.col, a.row, a.ink, a.share), (b.col, b.row, b.ink, b.share));
                assert!(a.share > 0.0 && a.share <= 1.0);
                if a.glyph != b.glyph {
                    let rows = &sprite.dots[4 * a.row..4 * a.row + 4];
                    assert!(rows.iter().any(|row| row[2 * a.col..2 * a.col + 2].contains(&b'e')));
                }
            }
        }
    }
}

#[test]
fn the_bee_keeps_its_wings_stripes_and_sting_when_the_theme_changes() {
    let bee = portrait("gemini", None, None);
    let original = theme::active_theme();
    assert!(theme::wear("medianoche"));
    let dark = bee.lines();
    let ink = |row: usize, col: usize| dark[row].spans[col].style.fg;
    assert_eq!(ink(0, 5), Some(Color::Rgb(0xf5, 0xef, 0xff)));
    assert_eq!(ink(2, 5), Some(Color::Rgb(0x65, 0x42, 0xab)));
    assert_eq!(ink(2, 7), Some(Color::Rgb(0xb1, 0x8a, 0xff)));
    assert_eq!(ink(2, 11), Some(Color::Rgb(0xff, 0xcf, 0x75)));
    let mini = bee.miniature();
    assert!(theme::wear("claro"));
    let pale = bee.lines();
    assert_eq!(text(&pale[0].spans), text(&dark[0].spans));
    assert_ne!(pale[0].spans[5].style.fg, ink(0, 5));
    assert_ne!(bee.miniature()[0][0].style.fg, mini[0][0].style.fg);
    assert!(theme::wear(original));
}

#[test]
fn the_brand_shades_remain_available_for_theme_repainting() {
    assert_eq!(shades(Color::Rgb(244, 140, 95), false), [Color::Rgb(250, 203, 183), Color::Rgb(122, 70, 48)]);
    let tone = Color::Rgb(96, 2, 202);
    assert_eq!(shades(tone, false), [Color::Rgb(183, 141, 231), Color::Rgb(48, 1, 101)]);
    assert_eq!(shades(tone, true), [Color::Rgb(128, 53, 213), Color::Rgb(48, 1, 101)]);
}

#[test]
fn the_sprite_follows_the_source_then_the_agent_with_its_aliases() {
    assert_eq!(kind_of("claude", Some("gentle-shell")), Kind::GentleShell);
    assert_eq!(kind_of("codex", Some("gentle-shell")), Kind::GentleShell);
    assert_eq!(kind_of("gentle-shell", None), Kind::GentleShell);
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
