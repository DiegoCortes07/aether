use super::*;

const KINDS: [Kind; 6] = [Kind::Claude, Kind::Codex, Kind::Agy, Kind::Deepseek, Kind::Opencode, Kind::Rose];

/// `(symbol, fg, bg)` of one drawn cell.
fn cell(lines: &[Line<'static>], line: usize, col: usize) -> (String, Option<Color>, Option<Color>) {
    let s = &lines[line].spans[col];
    (s.content.to_string(), s.style.fg, s.style.bg)
}

#[test]
fn the_rose_palette_and_the_eye_colour_keep_their_values() {
    // The values the sprites were ported with; the TUI's table is now their only source.
    let ported: Vec<(char, String)> = ROSE_PALETTE.iter().map(|(c, (r, g, b))| (*c, format!("#{r:02x}{g:02x}{b:02x}"))).collect();
    let expected = [('r', "#c2185b"), ('p', "#ff1f7a"), ('c', "#880e4f"), ('g', "#3f9d5a"), ('s', "#2e7d46")];
    assert_eq!(ported, expected.map(|(c, v)| (c, v.to_owned())).to_vec());
    assert_eq!(EYE, (0x14, 0x18, 0x1e), "eye colour drifted");
}

#[test]
fn every_sprite_is_8_rows_of_12_known_cells() {
    for kind in KINDS {
        let sprite = kind.sprite();
        assert_eq!(sprite.len(), 8);
        let known = if kind == Kind::Rose { ".rpcgs" } else { ".#eam" };
        for row in sprite {
            assert_eq!(row.chars().count(), 12, "{kind:?}");
            assert!(row.chars().all(|c| known.contains(c)), "{kind:?}: {row}");
        }
    }
}

#[test]
fn sprite_lines_draw_every_transparency_case_with_exact_cells() {
    let (a, b) = (Color::Rgb(1, 2, 3), Color::Rgb(4, 5, 6));
    let pal = |c: char| match c {
        'a' => Some(a),
        'b' => Some(b),
        _ => None,
    };
    // line 0 columns: 0 both opaque (a over b), 1 top only, 2 bottom only, 3 none, 4 both opaque (b over a)
    let sprite: Sprite = ["aa..a.......", "b.b.a.......", "............", "............", "............", "............", "............", "............"];
    let lines = sprite_lines(&sprite, pal);
    assert_eq!(lines.len(), 4);
    assert_eq!(cell(&lines, 0, 0), ("▀".into(), Some(a), Some(b)), "both opaque");
    assert_eq!(cell(&lines, 0, 1), ("▀".into(), Some(a), None), "top opaque only: foreground alone");
    assert_eq!(cell(&lines, 0, 2), ("▄".into(), Some(b), None), "bottom opaque only: lower half, default background");
    assert_eq!(cell(&lines, 0, 3), (" ".into(), None, None), "both transparent");
    assert_eq!(lines[0].spans[3].style, Style::default());
    assert_eq!(cell(&lines, 0, 4), ("▀".into(), Some(a), Some(a)), "both opaque, same colour");
    assert_eq!(cell(&lines, 3, 11), (" ".into(), None, None));
}

#[test]
fn every_ported_sprite_renders_4_lines_of_12_cells() {
    for kind in KINDS {
        let lines = sprite_lines(kind.sprite(), palette(kind, Color::Rgb(244, 140, 95)));
        assert_eq!(lines.len(), 4);
        assert!(lines.iter().all(|l| l.spans.len() == 12 && l.width() == 12), "{kind:?}");
    }
}

#[test]
fn the_sprite_follows_the_source_then_the_agent_with_its_aliases() {
    assert_eq!(kind_of("claude", Some("gentle-shell")), Kind::Rose);
    assert_eq!(kind_of("codex", Some("gentle-shell")), Kind::Rose);
    assert_eq!(kind_of("claude", None), Kind::Claude);
    assert_eq!(kind_of("openai", None), Kind::Codex);
    assert_eq!(kind_of("codex", None), Kind::Codex);
    assert_eq!(kind_of("gemini", None), Kind::Agy);
    assert_eq!(kind_of("agy", None), Kind::Agy);
    assert_eq!(kind_of("deepseek", None), Kind::Deepseek);
    assert_eq!(kind_of("opencode", None), Kind::Opencode);
    assert_eq!(kind_of("mystery", None), Kind::Claude);
    assert_eq!(kind_of("", Some("other")), Kind::Claude);
}

#[test]
fn antigravity_has_a_floating_halo_and_two_dark_eyes() {
    let lines = mascot("agy", None);
    assert_eq!(lines, mascot("gemini", None));
    let ink = palette(Kind::Agy, theme::identity("agy").color);
    for x in 4..8 {
        assert_eq!(cell(&lines, 0, x), ("▀".into(), ink('a'), None));
    }
    for x in [3, 8] {
        assert_eq!(cell(&lines, 2, x), ("▀".into(), ink('e'), ink('e')));
    }
}

#[test]
fn the_palette_shades_the_brand_colour_towards_white_and_black() {
    let pal = palette(Kind::Claude, Color::Rgb(244, 140, 95));
    assert_eq!(pal('#'), Some(Color::Rgb(244, 140, 95)));
    assert_eq!(pal('a'), Some(Color::Rgb(250, 203, 183))); // towards white by 0.55
    assert_eq!(pal('m'), Some(Color::Rgb(122, 70, 48))); // towards black by 0.5 (47.5 rounds to 48)
    assert_eq!(pal('e'), Some(Color::Rgb(20, 24, 30)));
    assert_eq!(pal('.'), None);
    let rose = palette(Kind::Rose, Color::Rgb(255, 46, 136));
    assert_eq!(rose('p'), Some(Color::Rgb(255, 31, 122)));
    assert_eq!(rose('g'), Some(Color::Rgb(63, 157, 90)));
}

#[test]
fn by_day_the_light_part_of_a_mascot_is_closer_to_its_body_and_the_dark_one_is_the_same() {
    let tone = Color::Rgb(96, 2, 202);
    assert_eq!(shades(tone, false), [Color::Rgb(183, 141, 231), Color::Rgb(48, 1, 101)]);
    assert_eq!(shades(tone, true), [Color::Rgb(144, 78, 218), Color::Rgb(48, 1, 101)]);
}

#[test]
fn the_mascot_wears_the_s19_brand_colour_and_the_unknown_agent_the_claude_sprite() {
    // claude row 1 is `..########..`: column 2 is body over body
    assert_eq!(cell(&mascot("claude", None), 0, 2).1, Some(Color::Rgb(244, 140, 95)));
    assert_eq!(cell(&mascot("deepseek", None), 0, 2).1, Some(Color::Rgb(77, 107, 254)));
    let unknown = mascot("mystery", None);
    assert_eq!(unknown.len(), 4);
    assert_eq!(cell(&unknown, 0, 2).1, Some(Color::Rgb(0, 255, 255)));
    assert_eq!(unknown[1].spans[2].content, "▀"); // the claude sprite, not the rose
    assert_eq!(cell(&mascot("claude", Some("gentle-shell")), 0, 3).1, Some(Color::Rgb(0xc2, 0x18, 0x5b)));
}
