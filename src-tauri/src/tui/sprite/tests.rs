use super::*;

/// The desktop source, read at compile time (this file is src-tauri/src/tui/sprite/tests.rs).
const JS: &str = include_str!("../../../../ui/aether-render.js");

const KINDS: [Kind; 6] = [Kind::Claude, Kind::Codex, Kind::Agy, Kind::Deepseek, Kind::Opencode, Kind::Rose];

/// The text between `start` and the first `end` after it.
fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let from = text.find(start).unwrap_or_else(|| panic!("{start:?} not in the desktop source")) + start.len();
    &text[from..from + text[from..].find(end).expect("end marker")]
}

/// The quoted strings of one line: `name: ['...', '...'],`.
fn quoted(line: &str) -> Vec<String> {
    line.split('\'').skip(1).step_by(2).map(str::to_owned).collect()
}

/// `(symbol, fg, bg)` of one drawn cell.
fn cell(lines: &[Line<'static>], line: usize, col: usize) -> (String, Option<Color>, Option<Color>) {
    let s = &lines[line].spans[col];
    (s.content.to_string(), s.style.fg, s.style.bg)
}

#[test]
fn every_ported_sprite_equals_the_desktop_entry_cell_for_cell() {
    let block = between(JS, "const SPRITES = {", "};");
    let ported: [(&str, &Sprite); 6] = [("claude", &CLAUDE), ("codex", &CODEX), ("agy", &AGY), ("deepseek", &DEEPSEEK), ("opencode", &OPENCODE), ("rose", &ROSE)];
    for (name, sprite) in ported {
        let prefix = format!("{name}: [");
        let line = block.lines().find(|l| l.trim_start().starts_with(&prefix)).unwrap_or_else(|| panic!("{name} missing in SPRITES"));
        let expected: Vec<String> = sprite.iter().map(|r| r.to_string()).collect();
        assert_eq!(quoted(line), expected, "sprite {name} drifted from ui/aether-render.js");
    }
    assert_eq!(block.lines().filter(|l| l.contains(": [")).count(), ported.len(), "SPRITES has an entry the TUI does not port");
}

#[test]
fn the_rose_palette_and_the_eye_colour_equal_the_desktop() {
    let line = JS.lines().find(|l| l.trim_start().starts_with("const ROSE = {")).expect("ROSE palette");
    let desktop: Vec<(char, String)> = line
        .split(['{', '}'])
        .nth(1)
        .unwrap()
        .split(',')
        .map(|p| {
            let (k, v) = p.split_once(':').unwrap();
            (k.trim().chars().next().unwrap(), v.trim().trim_matches('\'').to_owned())
        })
        .collect();
    let ported: Vec<(char, String)> = ROSE_PALETTE.iter().map(|(c, (r, g, b))| (*c, format!("#{r:02x}{g:02x}{b:02x}"))).collect();
    assert_eq!(ported, desktop);
    assert!(JS.contains(&format!("'#{:02x}{:02x}{:02x}'", EYE.0, EYE.1, EYE.2)), "eye colour drifted");
    assert!(JS.contains("a: shade(color, 0.55), m: shade(color, -0.5)"), "accent/mouth shading drifted");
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
fn the_sprite_follows_the_desktop_mapping() {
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
fn the_palette_shades_the_brand_colour_like_the_desktop() {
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
