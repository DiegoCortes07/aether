use super::*;

#[test]
fn aether_palette_matches_the_hex_theme_specification() {
    assert_eq!(CANVAS, Color::Rgb(0x0b, 0x0d, 0x12));
    assert_eq!(SURFACE, Color::Rgb(0x14, 0x17, 0x20));
    assert_eq!(SELECTED_BG, Color::Rgb(0x1b, 0x26, 0x38));
    assert_eq!(TEXT, Color::Rgb(0xe8, 0xea, 0xf0));
    assert_eq!(MUTED, Color::Rgb(0x92, 0x9b, 0xad));
    assert_eq!(LAVENDER, Color::Rgb(0xa8, 0x9b, 0xff));
    assert_eq!(CYAN, Color::Rgb(0x56, 0xd4, 0xdd));
    assert_eq!(EMERALD, Color::Rgb(0x70, 0xd6, 0xa4));
    assert_eq!(AMBER, Color::Rgb(0xe9, 0xb8, 0x72));
    assert_eq!(RUBY, Color::Rgb(0xf0, 0x80, 0x80));
}

#[test]
fn every_agent_key_has_its_exact_icon_and_brand_colour() {
    let table: [(&str, &str, Color); 11] = [
        ("gentle-shell", "❀", Color::Rgb(255, 46, 136)),
        ("claude", "✻", Color::Rgb(244, 140, 95)),
        ("agy", "✦", Color::Rgb(187, 150, 255)),
        ("gemini", "✦", Color::Rgb(187, 150, 255)),
        ("codex", "⬡", Color::Rgb(66, 214, 166)),
        ("openai", "⬡", Color::Rgb(66, 214, 166)),
        ("deepseek", "◈", Color::Rgb(77, 107, 254)),
        ("opencode", "ϟ", Color::Rgb(122, 166, 255)),
        ("", "◇", Color::Cyan),
        ("something-new", "◇", Color::Cyan),
        ("Claude", "◇", Color::Cyan),
    ];
    for (key, icon, color) in table {
        assert_eq!(identity(key), Identity { icon, color }, "{key:?}");
    }
}

#[test]
fn the_identity_of_a_session_is_its_source_when_gentle_shell_else_its_agent() {
    // The identity: source gentle-shell wins over the agent hue; any other source keeps the agent.
    assert_eq!(identity_of("claude", Some("gentle-shell")).icon, "❀");
    assert_eq!(identity_of("claude", None).icon, "✻");
    assert_eq!(identity_of("agy", Some("Antigravity CLI")).icon, "✦");
    assert_eq!(identity_of("deepseek", Some("other")).icon, "◈");
    assert_eq!(identity_of("", None).icon, "◇");
    assert_eq!(display_name("claude", Some("gentle-shell")), "gentle-shell");
    assert_eq!(display_name("codex", None), "codex");
}

#[test]
fn every_state_has_its_glyph_and_semantic_colour() {
    // S26: «● trabajando» with an emerald glyph, «⚙ herramienta» in bright cyan; amber waits, ruby fails, rest is muted.
    assert_eq!(state_glyph("working"), ("●", EMERALD));
    assert_eq!(state_glyph("running-tool"), ("⚙", CYAN));
    assert_eq!(state_glyph("waiting-permission"), ("◆", AMBER));
    assert_eq!(state_glyph("error"), ("✕", RUBY));
    assert_eq!(state_glyph("idle"), ("○", MUTED));
    assert_eq!(state_glyph("ended"), ("○", MUTED));
    assert_eq!(state_glyph("whatever"), ("○", MUTED));
}

#[test]
fn the_palette_is_the_one_s26_names() {
    assert_eq!([CANVAS, SURFACE], [Color::Rgb(0x0b, 0x0d, 0x12), Color::Rgb(0x14, 0x17, 0x20)]);
    assert_eq!([BORDER, FOCUS, CYAN], [Color::Rgb(48, 54, 74), Color::Rgb(188, 150, 255), Color::Rgb(0x56, 0xd4, 0xdd)]);
    assert_eq!([EMERALD, AMBER, RUBY, LAVENDER], [Color::Rgb(0x70, 0xd6, 0xa4), Color::Rgb(0xe9, 0xb8, 0x72), Color::Rgb(0xf0, 0x80, 0x80), Color::Rgb(0xa8, 0x9b, 0xff)]);
    assert_eq!([TEXT, MUTED], [Color::Rgb(0xe8, 0xea, 0xf0), Color::Rgb(0x92, 0x9b, 0xad)]);
    assert_eq!([SELECTED_BG, USER_BG], [Color::Rgb(0x1b, 0x26, 0x38), Color::Rgb(0x19, 0x23, 0x33)]);
    assert_eq!(NIGHT, CANVAS, "the orbit shares the conversation canvas");
}

/// WCAG 2.x relative luminance of an `Rgb` colour.
fn luminance(color: Color) -> f64 {
    let Color::Rgb(r, g, b) = color else { panic!("{color:?} is not an Rgb colour") };
    let channel = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// WCAG contrast ratio of a text colour on a background.
pub(super) fn contrast(text: Color, on: Color) -> f64 {
    let (a, b) = (luminance(text), luminance(on));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The night sky of the AETHER panel (`universe::NIGHT`).
const NIGHT: Color = super::super::universe::NIGHT;
const AAA: f64 = 7.0;
const AA: f64 = 4.5;

#[test]
fn text_is_aaa_on_every_background_a_row_can_have() {
    for text in [TEXT, NEUTRAL] {
        for on in [CANVAS, SURFACE, SELECTED_BG, USER_BG, PILL_BG, NIGHT] {
            assert!(contrast(text, on) >= AAA, "{text:?} on {on:?}: {:.2}", contrast(text, on));
        }
    }
}

#[test]
fn state_accents_are_aaa_where_they_are_read_and_ruby_is_at_least_aa() {
    for accent in [EMERALD, AMBER, CYAN, LAVENDER] {
        for on in [CANVAS, SURFACE, SELECTED_BG, NIGHT] {
            let minimum = if accent == LAVENDER { AA } else { AAA };
            assert!(contrast(accent, on) >= minimum, "{accent:?} on {on:?}: {:.2}", contrast(accent, on));
        }
    }
    // The halo colour is drawn on the canvas and on the floating window only.
    assert!(contrast(FOCUS, CANVAS) >= AAA && contrast(FOCUS, SURFACE) >= AAA);
    assert!(contrast(RUBY, CANVAS) >= AAA, "{:.2}", contrast(RUBY, CANVAS));
    for on in [SURFACE, SELECTED_BG, NIGHT] {
        assert!(contrast(RUBY, on) >= AA, "ruby on {on:?}: {:.2}", contrast(RUBY, on));
    }
}

#[test]
fn the_muted_grey_of_s26_is_aa_on_the_plain_backgrounds_and_not_meant_for_tinted_rows() {
    // The requested muted grey may exceed AAA on these dark surfaces; it remains visibly quieter than primary text.
    for on in [CANVAS, SURFACE, NIGHT] {
        let ratio = contrast(MUTED, on);
        assert!(ratio >= AA && ratio < contrast(TEXT, on), "muted on {on:?}: {ratio:.2}");
    }
    // The exact secondary colour stays readable on the selected row; NEUTRAL still gives it more emphasis.
    assert!(contrast(MUTED, SELECTED_BG) >= AA && contrast(NEUTRAL, SELECTED_BG) > contrast(MUTED, SELECTED_BG));
}

#[test]
fn pills_and_badges_keep_their_words_readable() {
    for accent in [EMERALD, AMBER, CYAN, RUBY, LAVENDER, NEUTRAL] {
        let ratio = contrast(accent, tint(accent));
        assert!(ratio >= AA, "pill {accent:?}: {ratio:.2}");
        assert_eq!(pill("x", accent).style, Style::new().fg(accent).bg(tint(accent)).add_modifier(Modifier::BOLD));
    }
    for accent in [CYAN, LAVENDER, AMBER, FOCUS] {
        assert!(contrast(CANVAS, accent) >= AAA, "badge {accent:?}: {:.2}", contrast(CANVAS, accent));
        assert_eq!(badge("X", accent).style, Style::new().fg(CANVAS).bg(accent).add_modifier(Modifier::BOLD));
    }
    assert_eq!(pill("● LIVE", EMERALD).content, " ● LIVE ");
    assert!(contrast(CYAN, PILL_BG) >= AAA, "a key cap");
    // A status chip: its label on the neutral pill colour, joined to its reading as a pill.
    let [label, reading] = chip("Observador", "● conectado", EMERALD);
    assert_eq!((label.content.as_ref(), label.style), (" Observador ", Style::new().fg(NEUTRAL).bg(PILL_BG)));
    assert_eq!(reading, pill("● conectado", EMERALD));
    assert!(contrast(NEUTRAL, PILL_BG) >= AAA, "a chip label: {:.2}", contrast(NEUTRAL, PILL_BG));
}

#[test]
fn a_panel_wears_its_halo_and_mixing_moves_between_two_colours() {
    assert_eq!([Halo::Idle.color(), Halo::Cyan.color(), Halo::Lavender.color()], [BORDER, CYAN, FOCUS]);
    assert_eq!(mix(Color::Rgb(0, 0, 0), Color::Rgb(100, 200, 50), 0.5), Color::Rgb(50, 100, 25));
    assert_eq!(mix(CANVAS, EMERALD, 0.0), CANVAS);
    assert_eq!(mix(CANVAS, EMERALD, 1.0), EMERALD);
    // A named colour has no channels to mix: it is returned as it is.
    assert_eq!(mix(Color::Cyan, EMERALD, 0.5), Color::Cyan);
}

// ---------- dual identity (S20): the provider behind a Gentle Shell session ----------

#[test]
fn the_provider_tag_is_the_real_model_in_the_providers_brand() {
    // SessionRow.agent of a Gentle Shell session is already the provider family (pi_session::agent_for_provider)
    // and SessionRow.model the model it reported; the tag only names them.
    let table = [
        ("claude", Some("claude-opus-5-5"), "✻", Color::Rgb(244, 140, 95), "claude-opus-5-5"),
        ("codex", Some("gpt-5.5"), "⬡", Color::Rgb(66, 214, 166), "gpt-5.5"),
        ("agy", Some("gemini-3-pro"), "✦", Color::Rgb(187, 150, 255), "gemini-3-pro"),
        ("deepseek", Some("deepseek-v4"), "◈", Color::Rgb(77, 107, 254), "deepseek-v4"),
    ];
    for (agent, model, icon, color, label) in table {
        assert_eq!(provider_tag(agent, model), (Identity { icon, color }, label.to_string()), "{agent}");
    }
}

#[test]
fn an_unknown_model_shows_the_provider_alone() {
    assert_eq!(provider_tag("claude", None).1, "claude");
    assert_eq!(provider_tag("codex", Some("")).1, "codex");
    assert_eq!(provider_tag("deepseek", Some("  \n ")).1, "deepseek");
}

#[test]
fn an_unknown_provider_wears_the_unknown_identity() {
    let robot = Identity { icon: "◇", color: Color::Cyan };
    assert_eq!(provider_tag("", Some("mystery-1")), (robot, "mystery-1".to_string()));
    assert_eq!(provider_tag("something-new", None), (robot, "something-new".to_string()));
    assert_eq!(provider_tag("", None), (robot, "desconocido".to_string()));
}

#[test]
fn the_claude_icon_is_a_text_glyph_that_no_console_swaps_for_an_emoji() {
    // S27: U+2733, U+2734 and U+2747 have an emoji form, which Windows Terminal draws as a green tile whatever the colour
    // asked. U+273B (the teardrop-spoked asterisk) has none, so it wears the terracotta of the brand.
    let icon = identity("claude").icon;
    assert_eq!(icon, "\u{273B}");
    for emoji in ['\u{2733}', '\u{2734}', '\u{2747}', '\u{FE0F}'] {
        assert!(!icon.contains(emoji), "{emoji:?}");
    }
    assert_eq!(identity_of("claude", None).icon, icon);
    assert_eq!(provider_tag("claude", Some("claude-opus-5-5")).0.icon, icon, "the provider tag of a Gentle Shell session too");
}

#[test]
fn every_icon_and_state_glyph_is_one_cell_wide_and_has_no_emoji_form() {
    // S7 (tui-constelacion): a two-cell emoji is drawn by the console's emoji font in its own colours, whatever the colour
    // asked, so none is left: the rose, the whale, the robot, the bolt and the hourglass are text glyphs now.
    let emoji = ['\u{1F339}', '\u{1F40B}', '\u{1F916}', '\u{26A1}', '\u{23F3}', '\u{FE0F}'];
    let icons = ["gentle-shell", "claude", "agy", "codex", "deepseek", "opencode", "something-new"].map(|key| identity(key).icon);
    let glyphs = ["working", "running-tool", "waiting-permission", "error", "idle"].map(|state| state_glyph(state).0);
    for glyph in icons.into_iter().chain(glyphs) {
        assert_eq!(Span::raw(glyph).width(), 1, "{glyph:?}");
        assert!(!glyph.chars().any(|c| emoji.contains(&c)), "{glyph:?}");
    }
    assert_eq!(["gentle-shell", "deepseek", "opencode", "something-new"].map(|key| identity(key).icon), ["❀", "◈", "ϟ", "◇"]);
    assert_eq!(super::super::quota::TITLE, "Cuotas", "the panel title carries no emoji either");
}

// ---------- terminal-manager S12: the theme engine ----------

/// A fresh settings folder for this thread; removed by the caller.
fn settings_root() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-tui-theme-{}", uuid::Uuid::new_v4()));
    super::super::settings::set_root(Some(dir.clone()));
    dir
}

/// `colour` in the palette called `name`.
pub(super) fn under(name: &str, colour: Color) -> Color {
    remap_in(find(name).unwrap(), colour, false)
}

/// The palettes built from semantic inks, in selector order.
const DRESSED: [&str; 12] = [
    "nebulosa", "medianoche", "eclipse", "aurora", "marte", "cobalto", "selene", "alba",
    "nácar", "duna", "manglar", "prisma",
];

#[test]
fn the_terminals_three_themes_come_first_and_the_default_one_is_the_palette_as_it_was() {
    assert_eq!(theme_names()[..3], ["constelación", "alto-contraste", "claro"]);
    assert_eq!(theme_names()[3..], DRESSED);
    assert_eq!(PALETTES[0].colours, SOURCE, "«constelación» changes nothing");
    assert_eq!(active_theme(), "constelación");
    // The table holds every distinct colour once; the night sky intentionally shares the canvas background.
    for colour in SOURCE {
        let count = SOURCE.iter().filter(|candidate| **candidate == colour).count();
        let expected = if colour == CANVAS { 2 } else { 1 };
        assert_eq!(count, expected, "{colour:?}");
    }
    for colour in [CANVAS, CALM, super::super::chat::CODE_BG, super::super::universe::NIGHT, super::super::universe::BODY, super::super::universe::RING, super::super::universe::BRIGHT_STAR] {
        assert!(SOURCE.contains(&colour), "{colour:?}");
    }
    assert!(super::super::universe::STAR_COLORS.iter().all(|star| SOURCE.contains(star)));
    // Every other palette gives every entry a colour of its own kind.
    for palette in &PALETTES[1..] {
        assert!(palette.colours.iter().all(|c| matches!(c, Color::Rgb(..))), "{}", palette.name);
    }
}

/// The contrast rules of the default palette (the tests above), checked for `name` on the colours as they are drawn there.
/// The palettes of the prototype keep its very colours: their words are AAA as everywhere, and their accents, a single
/// one among them that says «here», AA at least on every ground they are read on.
fn contrast_holds(name: &str) {
    const AAA: f64 = 7.0;
    let accents = if DRESSED.contains(&name) { AA } else { AAA };
    let neutral = if DRESSED.contains(&name) { 6.0 } else { AAA };
    let p = |c: Color| under(name, c);
    for text in [TEXT, NEUTRAL] {
        for on in [CANVAS, SURFACE, SELECTED_BG, USER_BG, PILL_BG, NIGHT] {
            let minimum = if text == NEUTRAL { neutral } else { AAA };
            assert!(contrast(p(text), p(on)) >= minimum, "{name}: {text:?} on {on:?}: {:.2}", contrast(p(text), p(on)));
        }
    }
    for accent in [EMERALD, AMBER, CYAN, LAVENDER] {
        for on in [CANVAS, SURFACE, SELECTED_BG, NIGHT] {
            let minimum = if accent == LAVENDER { AA } else { accents };
            assert!(contrast(p(accent), p(on)) >= minimum, "{name}: {accent:?} on {on:?}: {:.2}", contrast(p(accent), p(on)));
        }
    }
    assert!(contrast(p(FOCUS), p(CANVAS)) >= accents && contrast(p(FOCUS), p(SURFACE)) >= accents, "{name}: the halo");
    assert!(contrast(p(RUBY), p(CANVAS)) >= accents, "{name}: ruby on the canvas");
    for on in [SURFACE, SELECTED_BG, NIGHT] {
        assert!(contrast(p(RUBY), p(on)) >= AA, "{name}: ruby on {on:?}: {:.2}", contrast(p(RUBY), p(on)));
    }
    for on in [CANVAS, SURFACE, NIGHT] {
        assert!(contrast(p(MUTED), p(on)) >= AA, "{name}: muted on {on:?}: {:.2}", contrast(p(MUTED), p(on)));
    }
    // A pill as drawn: its accent on its tint, the tint taken to the palette as the mix it is.
    for accent in [EMERALD, AMBER, CYAN, RUBY, LAVENDER, NEUTRAL] {
        let ratio = contrast(p(accent), p(tint(accent)));
        assert!(ratio >= AA, "{name}: pill {accent:?}: {ratio:.2}");
    }
    for accent in [CYAN, LAVENDER, AMBER, FOCUS] {
        assert!(contrast(p(CANVAS), p(accent)) >= accents, "{name}: badge {accent:?}: {:.2}", contrast(p(CANVAS), p(accent)));
    }
    assert!(contrast(p(CYAN), p(PILL_BG)) >= accents && contrast(p(NEUTRAL), p(PILL_BG)) >= neutral, "{name}: a key cap and a chip label");
}

/// What the scenes are painted with is readable where the designs write with it, in every theme.
#[test]
fn the_tones_of_every_theme_are_readable_on_its_grounds() {
    for palette in PALETTES.iter() {
        let (name, t) = (palette.name, &palette.tones);
        for ground in [t.bg, t.plate, t.sunk] {
            for (what, ink, minimum) in [("text", t.text, AAA), ("soft", t.soft, 6.0), ("mute", t.mute, AA), ("accent", t.accent, AA), ("ok", t.ok, AA), ("warn", t.warn, AA)] {
                assert!(contrast(ink, ground) >= minimum, "{name}: {what} on {ground:?}: {:.2}", contrast(ink, ground));
            }
        }
        assert_eq!(luminance(t.bg) > 0.5, t.light, "{name}");
        assert_eq!(t.sky[0], t.bg, "{name}: the sky starts at the background");
        assert_eq!(under(name, CANVAS), t.bg, "{name}: and the background is the canvas as the theme draws it");
    }
}

/// A palette of the prototype dresses the agents: their names, and the tints of their brands, wear its own colours.
#[test]
fn the_palettes_of_the_prototype_have_a_colour_of_their_own_for_each_agent() {
    let keys = ["claude", "codex", "gentle-shell", "agy", "opencode", "deepseek"];
    assert_eq!(keys.map(|key| identity(key).color), BRANDS);
    for name in DRESSED {
        let palette = &PALETTES[find(name).unwrap()];
        for (at, key) in keys.into_iter().enumerate() {
            let ink = under(name, identity(key).color);
            assert_eq!(ink, palette.tones.agents[at], "{name}: {key}");
            for on in [CANVAS, SURFACE] {
                assert!(contrast(ink, under(name, on)) >= AA, "{name}: {key} on {on:?}: {:.2}", contrast(ink, under(name, on)));
            }
            if key == "agy" { continue; }
            let trail = under(name, mix(CANVAS, identity(key).color, 0.6));
            assert!(contrast(trail, mix(palette.tones.bg, palette.tones.agents[at], 0.6)) < 1.05, "{name}: a tint of {key}: {trail:?}");
        }
        // The halo and Antigravity share a hue only where the palette says so.
        assert_eq!(under(name, FOCUS), palette.tones.accent, "{name}");
    }
    activate(find("marte").unwrap());
    assert_eq!((agent_tone("codex"), agent_tone("openai"), agent_tone("nobody")), (tones().agents[1], tones().agents[1], tones().accent));
    assert_eq!(identity_ink("claude"), identity("claude").color, "the frame is recoloured later, as everywhere");
    activate(0);
}

/// A scene is painted with final colours: what is left of it at the end of the frame stays, and whatever was drawn over
/// it is recoloured as always. The note lasts one frame.
#[test]
fn a_scene_keeps_its_own_colours_and_what_is_drawn_over_it_does_not() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    activate(find("marte").unwrap());
    let area = Rect::new(0, 0, 4, 1);
    let mut buf = Buffer::empty(area);
    // By chance the final colours of this scene are ones of the table.
    let paint = |buf: &mut Buffer| for x in 0..4 {
        buf[(x, 0)].fg = AMBER;
        buf[(x, 0)].bg = CYAN;
        keep(x, 0, Some(AMBER), Some(CYAN));
    };
    begin_frame(area);
    paint(&mut buf);
    buf[(1, 0)].fg = TEXT;
    buf[(2, 0)].fg = TEXT;
    buf[(2, 0)].bg = CANVAS;
    assert_eq!([0, 1, 2].map(|x| kept(x, 0, &buf[(x, 0)])), [(true, true), (false, true), (false, false)]);
    repaint(&mut buf, Rect::default());
    assert_eq!((buf[(0, 0)].fg, buf[(0, 0)].bg), (AMBER, CYAN), "the scene");
    assert_eq!((buf[(1, 0)].fg, buf[(1, 0)].bg), (tones().text, CYAN), "a word over it");
    assert_eq!((buf[(2, 0)].fg, buf[(2, 0)].bg), (tones().text, tones().bg), "a window over it");
    // The next frame knows nothing of it.
    let mut next = Buffer::empty(area);
    next[(0, 0)].fg = AMBER;
    begin_frame(area);
    repaint(&mut next, Rect::default());
    assert_eq!(next[(0, 0)].fg, tones().warn);
    activate(0);
}

/// An interface's own palette is worn only while the user has chosen none, and it is no choice.
#[test]
fn an_interface_brings_its_palette_until_the_user_chooses_a_theme() {
    let dir = settings_root();
    load_saved();
    assert!(wear("nebulosa"));
    assert_eq!(active_theme(), "nebulosa");
    assert_eq!(super::super::settings::saved_theme(), None, "nothing is saved");
    assert!(wear("marte"));
    set_theme("alba").unwrap();
    assert!(!wear("nebulosa"));
    assert_eq!(active_theme(), "alba");
    load_saved();
    assert!(!wear("nebulosa") && active_theme() == "alba", "the next start keeps it too");
    activate(0);
    choose(false);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_theme_keeps_the_contrast_rules_of_the_default_one() {
    for name in theme_names() {
        contrast_holds(name);
    }
}

#[test]
fn chat_emphasis_keeps_a_distinct_readable_warm_ink_in_every_theme() {
    let strong = super::super::chat::STRONG;
    for name in theme_names() {
        let ink = under(name, strong);
        assert_ne!(ink, under(name, TEXT), "{name}: emphasis must remain distinct from prose");
        for ground in [NIGHT, CANVAS, USER_BG] {
            assert!(contrast(ink, under(name, ground)) >= AA, "{name}: emphasis on {ground:?}");
        }
    }
}

/// The grounds of the chat's cards (a finished task's gold, a question's amber, a danger's ruby): their own accent and
/// both tones of their words are readable on them in every theme, and gold is a colour of its own in each.
#[test]
fn the_words_of_a_card_are_readable_on_its_tint_in_every_theme() {
    for name in theme_names() {
        for accent in [GOLD, AMBER, RUBY] {
            let ground = mix(NIGHT, accent, 0.14);
            for text in [accent, TEXT, NEUTRAL] {
                let ratio = contrast(under(name, text), under(name, ground));
                assert!(ratio >= AA, "{name}: {text:?} on the tint of {accent:?}: {ratio:.2}");
            }
        }
        assert!(contrast(under(name, GOLD), under(name, CANVAS)) >= AA && contrast(under(name, GOLD), under(name, SURFACE)) >= AA, "{name}: gold on the plain grounds");
        assert_ne!(under(name, GOLD), under(name, AMBER), "{name}: news and a question are told apart");
    }
    assert!(luminance(under("claro", GOLD)) < 0.2 && luminance(under("alto-contraste", GOLD)) > 0.7, "recoloured, not kept");
}

#[test]
fn the_light_theme_has_a_light_background_and_dark_text() {
    assert!(luminance(under("claro", CANVAS)) > 0.9 && luminance(under("claro", SURFACE)) > 0.85 && luminance(under("claro", NIGHT)) > 0.85);
    assert!(luminance(under("claro", TEXT)) < 0.05);
    assert_eq!(under("alto-contraste", CANVAS), Color::Rgb(0, 0, 0));
    assert_eq!(under("alto-contraste", TEXT), Color::Rgb(255, 255, 255));
}

#[test]
fn a_mix_of_two_palette_colours_becomes_the_same_mix_of_theirs_and_any_other_colour_is_kept() {
    // The pill under the light theme: a light tint of its accent, not the dark one of the default.
    let pill = under("claro", tint(AMBER));
    let want = mix(under("claro", CANVAS), under("claro", AMBER), 0.2);
    let close = |a: Color, b: Color| matches!((a, b), (Color::Rgb(r, g, b1), Color::Rgb(x, y, z)) if r.abs_diff(x) <= 1 && g.abs_diff(y) <= 1 && b1.abs_diff(z) <= 1);
    assert!(close(pill, want), "{pill:?} vs {want:?}");
    assert!(luminance(pill) > 0.5, "light: {pill:?}");
    // A quota bar's shade: a mix with an accent, found exactly.
    assert!(close(under("claro", mix(EMERALD, CANVAS, 0.45)), mix(under("claro", EMERALD), under("claro", CANVAS), 0.45)));
    // A code block's label: lavender over the code background, which sits next to the canvas, so the dark end may be
    // either; the colour is that mix's within a few units.
    let near = |a: Color, b: Color| matches!((a, b), (Color::Rgb(r, g, b1), Color::Rgb(x, y, z)) if r.abs_diff(x) <= 8 && g.abs_diff(y) <= 8 && b1.abs_diff(z) <= 8);
    let label = under("claro", mix(super::super::chat::CODE_BG, LAVENDER, 0.85));
    assert!(near(label, mix(under("claro", super::super::chat::CODE_BG), under("claro", LAVENDER), 0.85)), "a code block's label: {label:?}");
    // The dark colours sit close together: a mix of two of them (the picker's shadow over a bar) may be found between
    // other dark neighbours, but on the light theme it is always light, and on the dark ones always dark.
    let dark: Vec<Color> = SOURCE.iter().copied().filter(|c| luminance(*c) < 0.025).collect();
    for (i, a) in dark.iter().enumerate() {
        for b in &dark[i + 1..] {
            for t in [0.12, 0.3, 0.5, 0.7] {
                let shade = mix(*a, *b, t);
                assert!(luminance(under("claro", shade)) > 0.4, "{a:?} {b:?} {t}: {:?}", under("claro", shade));
                assert!(luminance(under("alto-contraste", shade)) < 0.1, "{a:?} {b:?} {t}: {:?}", under("alto-contraste", shade));
            }
        }
    }
    // A terminal's own defaults are not palette tokens.
    for kept in [Color::Cyan, Color::Reset, Color::Indexed(17)] {
        assert_eq!(under("claro", kept), kept, "{kept:?}");
    }
    // Exact only (inside an attached terminal's pane): the table's colours change, nothing else does.
    let claro = find("claro").unwrap();
    assert_eq!(remap_in(claro, CANVAS, true), under("claro", CANVAS));
    assert_eq!(remap_in(claro, tint(AMBER), true), tint(AMBER));
    // The default palette is the identity, for every colour.
    for colour in [CANVAS, tint(AMBER), Color::Rgb(1, 2, 3)] {
        assert_eq!(remap_in(0, colour, false), colour);
    }
}

#[test]
fn light_frames_resolve_terminal_defaults_and_bright_brands_without_recolouring_a_pty() {
    use ratatui::{buffer::Buffer, layout::Rect};
    let area = Rect::new(0, 0, 12, 1);
    for palette in PALETTES.iter().filter(|p| p.tones.light) {
        assert!(preview_theme(palette.name));
        begin_frame(area);
        let mut buf = Buffer::empty(area);
        for (cell, brand) in buf.content.iter_mut().zip(BRANDS) {
            cell.set_symbol("A").set_style(Style::new().fg(brand).bg(SELECTED_BG));
        }
        buf[(6, 0)].set_symbol(">").fg = Color::Cyan;
        buf[(7, 0)].set_symbol("é").bg = SURFACE;
        buf[(8, 0)].set_symbol("1").fg = TEXT;
        buf[(9, 0)].set_symbol("A").fg = BRANDS[1];
        buf[(10, 0)].set_symbol("b").fg = Color::Cyan;
        buf[(11, 0)].set_symbol("x").fg = Color::Indexed(17);
        let before = buf.clone();
        repaint(&mut buf, Rect::new(9, 0, 3, 1));
        for (at, cell) in buf.content[..9].iter().enumerate() {
            assert!(contrast(cell.fg, cell.bg) >= AA, "{}: {at} {cell:?}", palette.name);
        }
        for (brand, ink) in BRANDS.into_iter().zip(palette.tones.agents) {
            assert_eq!(under(palette.name, brand), ink);
        }
        assert_eq!(buf[(7, 0)].fg, palette.tones.text);
        assert_eq!(buf[(8, 0)].bg, palette.tones.bg);
        assert_eq!(&buf.content[9..], &before.content[9..]);
    }
    activate(0);
}

#[test]
fn contrast_is_checked_on_composed_words_not_on_pixels_or_individual_tokens() {
    use ratatui::{buffer::Buffer, layout::Rect};
    let area = Rect::new(0, 0, 6, 1);
    for palette in PALETTES.iter().filter(|p| p.tones.light) {
        let t = &palette.tones;
        assert!(preview_theme(palette.name));
        begin_frame(area);
        let mut buf = Buffer::empty(area);
        for (x, symbol) in ["ñ", "?", "界", "▀", "⠄", "─"].into_iter().enumerate() {
            let cell = &mut buf[(x as u16, 0)];
            cell.set_symbol(symbol).set_style(Style::new().fg(t.accent).bg(t.sky[5]));
            keep(x as u16, 0, Some(cell.fg), Some(cell.bg));
        }
        // Muted text on a light panel and a dark badge over a bright scene can each lose contrast.
        buf[(0, 0)].fg = FAINT;
        buf[(0, 0)].bg = PILL_BG;
        buf[(1, 0)].bg = t.accent;
        keep(1, 0, None, Some(t.accent));
        let before = buf.clone();
        repaint(&mut buf, Rect::default());
        for cell in &buf.content[..3] {
            assert!(contrast(cell.fg, cell.bg) >= AA, "{}: {cell:?}", palette.name);
        }
        assert_eq!(&buf.content[3..], &before.content[3..]);
    }
    activate(0);
}

// ---------- by day: the light themes made from their planet ----------

/// The palettes with a `Tones::day`, in selector order.
const DAY: [&str; 4] = ["selene", "alba", "nácar", "duna"];

/// The ink, the ground and the glyph of one cell, and the ink and the ground it is shown in.
type Shown = (&'static str, (Color, Color), (Color, Color));

/// Repaints a row of cells in the theme in use and checks how each is shown.
fn shows(cells: &[Shown]) {
    use ratatui::{buffer::Buffer, layout::Rect};
    let area = Rect::new(0, 0, cells.len() as u16, 1);
    begin_frame(area);
    let mut buf = Buffer::empty(area);
    for (cell, (symbol, (ink, ground), _)) in buf.content.iter_mut().zip(cells) {
        cell.set_symbol(symbol).set_style(Style::new().fg(*ink).bg(*ground));
    }
    repaint(&mut buf, Rect::default());
    for (cell, (symbol, drawn, shown)) in buf.content.iter().zip(cells) {
        assert_eq!((cell.fg, cell.bg), *shown, "{}: {symbol} in {drawn:?}", active_theme());
    }
}

/// A drawing has to be seen, not read. Every other palette has one tone of each colour for both.
#[test]
fn only_the_themes_made_from_a_planet_have_a_livelier_tone_to_draw_with() {
    for palette in PALETTES.iter() {
        let (name, t) = (palette.name, &palette.tones);
        assert_eq!(t.day.is_some(), DAY.contains(&name), "{name}");
        if t.day.is_none() {
            assert_eq!(t.fills, Accents { accent: t.accent, accent2: t.accent2, ok: t.ok, warn: t.warn, err: t.err }, "{name}");
            assert_eq!(t.agent_fills, t.agents, "{name}");
            continue;
        }
        let fills = [t.fills.accent, t.fills.accent2, t.fills.ok, t.fills.warn, t.fills.err].into_iter().chain(t.agent_fills);
        for (fill, ink) in fills.zip([t.accent, t.accent2, t.ok, t.warn, t.err].into_iter().chain(t.agents)) {
            let (seen, read) = (contrast(fill, t.bg), contrast(ink, t.bg));
            assert!(seen >= 3.0 && seen < AA && read >= AA, "{name}: {fill:?} {seen:.2}, {ink:?} {read:.2}");
        }
        assert!(luminance(t.sky[5]) > luminance(t.bg), "{name}: its sun is light, not ink");
        // An accent gave up some contrast for its colour. What is read for long did not.
        for ground in [t.bg, t.plate] {
            assert!(contrast(t.text, ground) >= 15.0, "{name}: plain text on {ground:?}: {:.2}", contrast(t.text, ground));
        }
    }
}

#[test]
fn by_day_a_cell_draws_or_writes_with_its_colour_by_its_glyph() {
    let card = mix(CANVAS, AMBER, 0.14);
    for name in DAY {
        assert!(preview_theme(name));
        let t = tones();
        let veils = t.day.expect("a day").veils;
        shows(&[
            // Words, frames and the marks beside a word.
            ("a", (EMERALD, CANVAS), (t.ok, t.bg)),
            ("✻", (BRANDS[0], CANVAS), (t.agents[0], t.bg)),
            ("─", (CYAN, CANVAS), (t.accent, t.bg)),
            ("─", (FAINT, CANVAS), (t.faint, t.bg)),
            ("▎", (LAVENDER, CANVAS), (t.accent, t.bg)),
            ("█", (CYAN, CANVAS), (t.accent, t.bg)),
            ("▌", (RUBY, SURFACE), (t.err, t.plate)),
            // Bars, the edge of a question and the rule in an agent's colour.
            ("━", (EMERALD, CANVAS), (t.fills.ok, t.bg)),
            ("━", (FAINT, CANVAS), (t.line, t.bg)),
            ("▃", (LAVENDER, CANVAS), (t.fills.accent, t.bg)),
            ("▄", (LAVENDER, CANVAS), (t.fills.accent, t.bg)),
            ("█", (CYAN, TRACK), (t.fills.accent, t.line)),
            ("▌", (AMBER, SURFACE), (t.fills.warn, t.plate)),
            ("─", (BRANDS[0], CANVAS), (t.agent_fills[0], t.bg)),
            // Pixels, on both sides of their cell; what is behind them on a card is the card.
            ("▀", (EMERALD, RUBY), (t.fills.ok, t.fills.err)),
            ("▄", (BRANDS[3], card), (t.agent_fills[3], veils.warn)),
        ]);
    }
    // At night there is one tone for all of it.
    assert!(preview_theme("marte"));
    let t = tones();
    shows(&[("a", (EMERALD, CANVAS), (t.ok, t.bg)), ("━", (EMERALD, CANVAS), (t.ok, t.bg)), ("▀", (EMERALD, BRANDS[0]), (t.ok, t.agents[0]))]);
    activate(0);
}

/// The one of a list, of a detail or of a notice, which is drawn in its brand and recoloured. Its dots are as thin as a
/// letter, so they take the ink of one, and its light and its dark part are shades of that ink.
#[test]
fn the_parts_of_a_mascot_out_of_a_scene_follow_the_ink_its_theme_gives_the_agent() {
    use super::super::sprite::shades;
    for name in DAY.into_iter().chain(["claro", "marte"]) {
        assert!(preview_theme(name));
        let (bg, pale) = (tones().bg, tones().light);
        assert_eq!(pale, name != "marte");
        for (brand, ink) in BRANDS.into_iter().zip(tones().agents) {
            let ([light, dark], [lit, shaded]) = (shades(brand, false), shades(ink, pale));
            shows(&[("⣿", (brand, CANVAS), (ink, bg)), ("⠙", (light, CANVAS), (lit, bg)), ("⠤", (dark, CANVAS), (shaded, bg))]);
            // The antennae of one and the belly of another are seen on every ground.
            assert!(contrast(lit, bg) >= 3.0, "{name}: {ink:?} lit is {:.2}", contrast(lit, bg));
        }
    }
    activate(0);
}

/// `colour` as the pixel of a picture in the theme called `name`.
fn pixel(name: &str, colour: Color) -> Color {
    remap_with(&mut Derived::default(), find(name).unwrap(), colour, Part::Pixel, false)
}

/// The small planet of the rail and of the windows (`universe::figure`), from its lit core to its shadow, and its glow.
#[test]
fn by_day_the_small_planet_goes_from_light_to_shadow_and_has_a_sky_round_it() {
    use super::super::universe::{orbit::TRACK, BODY, RING};
    let ball = [Color::Rgb(0xff, 0xf6, 0xff), Color::Rgb(0xdc, 0xc8, 0xff), BODY, Color::Rgb(0x8f, 0x72, 0xd6), Color::Rgb(0x62, 0x4c, 0xa6)];
    let glow = [Color::Rgb(0x2e, 0x27, 0x62), Color::Rgb(0x1c, 0x1a, 0x40)];
    for name in DAY {
        let t = &PALETTES[find(name).unwrap()].tones;
        let ball = ball.map(|colour| luminance(pixel(name, colour)));
        assert!(ball.windows(2).all(|pair| pair[0] > pair[1]), "{name}: {ball:?}");
        let [inner, outer] = glow.map(|colour| luminance(pixel(name, colour)));
        assert!(ball[3] < inner && inner < outer && outer < luminance(t.bg), "{name}: a sky and not a shadow: {inner:.2} {outer:.2}");
        assert_eq!(pixel(name, TRACK), t.line, "{name}: its orbit is a line");
        assert!(contrast(pixel(name, BODY), t.bg) >= 3.0, "{name}: the pixel letters have the colour of the body");
        let [near, far] = [RING, Color::Rgb(0x9a, 0x5a, 0x86)].map(|colour| contrast(pixel(name, colour), t.bg));
        assert!(near >= 3.0 && near > far, "{name}: the near half of the ring {near:.2}, the far one {far:.2}");
    }
}

/// The name over the rail goes from LAVENDER to RING, and its lit edge half way to RING from white (`wordmark_ink`).
#[test]
fn by_day_the_name_over_the_rail_goes_through_the_three_colours_of_the_theme() {
    use super::super::universe::{BRIGHT_STAR, RING};
    let close = |a: Color, b: Color| match (a, b) {
        (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => r.abs_diff(x).max(g.abs_diff(y)).max(b.abs_diff(z)) <= 4,
        other => panic!("{other:?}"),
    };
    for name in DAY {
        let logo = PALETTES[find(name).unwrap()].tones.day.expect("a day").logo;
        for (at, along) in [0.0, 0.5, 0.95].into_iter().enumerate() {
            let expected = if at == 2 { mix(logo[1], logo[2], 0.9) } else { logo[at] };
            for drawn in [mix(LAVENDER, RING, along), mix(BRIGHT_STAR, RING, along / 2.0)] {
                assert!(close(pixel(name, drawn), expected), "{name} {along}: {drawn:?} is {:?}, not {expected:?}", pixel(name, drawn));
            }
        }
    }
}

#[test]
fn by_day_what_is_said_in_an_accent_stands_on_a_clean_tint() {
    let ring = super::super::universe::RING;
    for name in DAY {
        let t = &PALETTES[find(name).unwrap()].tones;
        let veils = t.day.expect("a day").veils;
        for (accent, veil) in [(LAVENDER, veils.accent), (CYAN, veils.accent), (ring, veils.accent2), (EMERALD, veils.ok), (AMBER, veils.warn), (RUBY, veils.err), (GOLD, veils.warn)] {
            assert_eq!(under(name, tint(accent)), veil, "{name}: the pill of {accent:?}");
        }
        for (accent, veil) in [(EMERALD, veils.ok), (AMBER, veils.warn), (RUBY, veils.err), (GOLD, veils.warn)] {
            assert_eq!(under(name, mix(NIGHT, accent, 0.14)), veil, "{name}: the card of {accent:?}");
        }
        assert_eq!(under(name, SELECTED_BG), veils.accent, "{name}: the selected row");
        assert_eq!(under(name, mix(NIGHT, RUBY, 0.07)), veils.err, "{name}: an error");
        assert_eq!(under(name, mix(NIGHT, AMBER, 0.07)), mix(t.bg, veils.warn, 0.5), "{name}: an answered question is quieter");
        // The words that changed in a line stand on a deeper tint than the line, and are read on it.
        let deeper = under(name, mix(NIGHT, EMERALD, 0.3));
        assert!(luminance(deeper) < luminance(veils.ok) && contrast(t.text, deeper) >= AA, "{name}: {deeper:?}");
        // The same blend written with is an ink thinned, as in every theme: a tint would not be seen.
        let ink = remap_with(&mut Derived::default(), find(name).unwrap(), tint(LAVENDER), Part::Ink, false);
        assert_eq!(ink, mix(t.bg, t.accent, 0.2), "{name}");
    }
}

/// A shape is seen and not read: by day it keeps a tone that is too light to read a letter in.
#[test]
fn by_day_a_moon_and_an_icon_keep_the_tone_a_letter_would_lose() {
    use ratatui::{buffer::Buffer, layout::Rect};
    let area = Rect::new(0, 0, 3, 1);
    for name in DAY {
        assert!(preview_theme(name));
        let t = tones();
        begin_frame(area);
        let mut buf = Buffer::empty(area);
        for (x, symbol) in ["●", "a"].into_iter().enumerate() {
            buf[(x as u16, 0)].set_symbol(symbol).set_style(Style::new().fg(t.fills.warn).bg(t.bg));
            keep(x as u16, 0, Some(t.fills.warn), Some(t.bg));
        }
        buf[(2, 0)].set_symbol("●").set_style(Style::new().fg(AMBER).bg(CANVAS));
        repaint(&mut buf, Rect::default());
        assert_eq!(buf[(0, 0)].fg, t.fills.warn, "{name}: a moon");
        assert!(contrast(buf[(1, 0)].fg, t.bg) >= AA, "{name}: a letter: {:?}", buf[(1, 0)]);
        assert_eq!(buf[(2, 0)].fg, t.warn, "{name}: a mark that is no scene's says its state in ink");
        // On the selected row the icon of an agent has the colour it has on every other row.
        let selected = t.day.expect("a day").veils.accent;
        for (at, key) in ["claude", "codex", GENTLE_SHELL, "agy", "opencode", "deepseek"].into_iter().enumerate() {
            shows(&[(identity(key).icon, (BRANDS[at], SELECTED_BG), (t.agents[at], selected))]);
        }
    }
    activate(0);
}

/// The key of a button that was not chosen, and any other word that is dimmed on purpose.
#[test]
fn by_day_a_dimmed_word_can_be_read_and_is_quieter_than_the_ones_beside_it() {
    use ratatui::{buffer::Buffer, layout::Rect};
    let area = Rect::new(0, 0, 2, 1);
    for name in DAY {
        assert!(preview_theme(name));
        let t = tones();
        begin_frame(area);
        let mut buf = Buffer::empty(area);
        for (cell, ink) in buf.content.iter_mut().zip([mix(CANVAS, CYAN, 0.5), NEUTRAL]) {
            cell.set_symbol("2").set_style(Style::new().fg(ink).bg(CANVAS));
        }
        repaint(&mut buf, Rect::default());
        let (dimmed, beside) = (contrast(buf.content[0].fg, t.bg), contrast(buf.content[1].fg, t.bg));
        assert!((AA..beside).contains(&dimmed), "{name}: {dimmed:.2} beside {beside:.2}");
    }
    activate(0);
}

/// The star of a running turn (`chat::breathing_star`) and the dimmed marks: quieter is paler, never a dark ink.
#[test]
fn by_day_a_star_breathes_without_a_jump_and_a_dimmed_mark_is_quieter_than_a_lit_one() {
    use ratatui::{buffer::Buffer, layout::Rect};
    let area = Rect::new(0, 0, 11, 1);
    for name in DAY {
        assert!(preview_theme(name));
        let t = tones();
        begin_frame(area);
        let mut buf = Buffer::empty(area);
        for x in 0..9u16 {
            buf[(x, 0)].set_symbol("✦").set_style(Style::new().fg(mix(LAVENDER, CALM, f32::from(x) / 8.0)).bg(CANVAS));
        }
        for (x, colour) in [(9u16, LAVENDER), (10, mix(CANVAS, LAVENDER, 0.4))] {
            buf[(x, 0)].set_symbol("●").set_style(Style::new().fg(colour).bg(CANVAS));
        }
        repaint(&mut buf, Rect::default());
        let seen: Vec<f64> = buf.content.iter().map(|cell| contrast(cell.fg, t.bg)).collect();
        assert!(seen[..9].windows(2).all(|pair| pair[1] < pair[0]) && seen[8] >= 3.0, "{name}: {:.2?}", &seen[..9]);
        assert!((3.0..seen[9]).contains(&seen[10]), "{name}: lit {:.2}, dimmed {:.2}", seen[9], seen[10]);
    }
    activate(0);
}

#[test]
fn a_frame_is_repainted_in_the_active_theme_and_the_default_leaves_it_untouched() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    let mut buf = Buffer::empty(Rect::new(0, 0, 6, 2));
    for (i, cell) in buf.content.iter_mut().enumerate() {
        cell.fg = if i % 2 == 0 { TEXT } else { tint(CYAN) };
        cell.bg = CANVAS;
    }
    let before = buf.clone();
    activate(0);
    repaint(&mut buf, Rect::default());
    assert_eq!(buf, before, "«constelación» changes nothing");
    activate(find("claro").unwrap());
    let raw = Rect::new(4, 0, 2, 2);
    repaint(&mut buf, raw);
    for y in 0..2 {
        for x in 0..6 {
            let (cell, was) = (&buf[(x, y)], &before[(x, y)]);
            assert_eq!(cell.bg, under("claro", CANVAS), "({x},{y})");
            let inside = raw.contains(ratatui::layout::Position::new(x, y));
            let want = if was.fg == TEXT || !inside { under("claro", was.fg) } else { was.fg };
            assert_eq!(cell.fg, want, "({x},{y}) inside the pane: {inside}");
        }
    }
    activate(0);
}

#[test]
fn set_theme_takes_a_name_however_it_is_written_applies_it_and_saves_it() {
    let dir = settings_root();
    let applied = set_theme("Claro").unwrap();
    assert_eq!(applied, Applied { name: "claro", saved: true });
    assert_eq!(applied.sentence(), "Tema «claro» activado.");
    assert_eq!(active_theme(), "claro");
    assert_eq!(super::super::settings::saved_theme().as_deref(), Some("claro"));
    for (typed, name) in [("alto contraste", "alto-contraste"), ("ALTO_CONTRASTE", "alto-contraste"), (" constelacion ", "constelación"), ("Constelación", "constelación")] {
        assert_eq!(set_theme(typed).map(|a| a.name), Ok(name), "{typed:?}");
        assert_eq!(active_theme(), name);
    }
    // An unknown name changes nothing, on screen or in the file, and says which there are.
    set_theme("claro").unwrap();
    assert_eq!(set_theme("rosa"), Err(format!("No hay ningún tema «rosa». Temas: {}.", theme_names().join(", "))));
    assert_eq!(active_theme(), "claro");
    assert_eq!(super::super::settings::saved_theme().as_deref(), Some("claro"));
    // The next start reads it back.
    activate(0);
    load_saved();
    assert_eq!(active_theme(), "claro");
    activate(0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn new_themes_can_be_previewed_and_restored_by_name() {
    let dir = settings_root();
    for (typed, name, light) in [("NACAR", "nácar", true), ("duna", "duna", true), ("manglar", "manglar", false), ("prisma", "prisma", false)] {
        let saved = super::super::settings::saved_theme();
        assert!(preview_theme(typed));
        assert_eq!((active_theme(), tones().light), (name, light));
        assert_eq!(super::super::settings::saved_theme(), saved);
        assert_eq!(set_theme(typed), Ok(Applied { name, saved: true }));
        activate(0);
        load_saved();
        assert_eq!(active_theme(), name);
    }
    activate(0);
    choose(false);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn without_a_place_to_save_the_theme_applies_for_this_session_and_says_so() {
    super::super::settings::set_root(None);
    let applied = set_theme("alto-contraste").unwrap();
    assert_eq!(applied, Applied { name: "alto-contraste", saved: false });
    assert_eq!(applied.sentence(), "Tema «alto-contraste» activado solo en esta sesión: no se pudo guardar la elección.");
    assert_eq!(active_theme(), "alto-contraste");
    activate(0);
}

#[test]
fn a_missing_corrupt_or_unknown_saved_theme_starts_with_the_default() {
    let dir = settings_root();
    activate(2);
    load_saved();
    assert_eq!(active_theme(), "constelación", "no file");
    std::fs::create_dir_all(&dir).unwrap();
    for text in ["{ roto", r#"{"theme": "rosa"}"#, r#"{"theme": 7}"#] {
        activate(2);
        std::fs::write(dir.join(super::super::settings::FILE), text).unwrap();
        load_saved();
        assert_eq!(active_theme(), "constelación", "{text:?}");
    }
    std::fs::write(dir.join(super::super::settings::FILE), r#"{"theme": "alto-contraste"}"#).unwrap();
    load_saved();
    assert_eq!(active_theme(), "alto-contraste");
    activate(0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn thread_local_derived_cache_produces_identical_repaints_across_threads_and_palettes() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    let build = || {
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 2));
        for (i, cell) in buf.content.iter_mut().enumerate() {
            cell.fg = match i % 4 {
                0 => TEXT,
                1 => tint(CYAN),
                2 => mix(CANVAS, AMBER, 0.35),
                _ => mix(CANVAS, CALM, 0.25),
            };
            cell.bg = if i % 2 == 0 { CANVAS } else { tint(EMERALD) };
        }
        buf
    };
    let claro = find("claro").unwrap();
    let marte = find("marte").unwrap();
    let expected_claro = {
        let mut b = build();
        activate(claro);
        repaint(&mut b, Rect::default());
        activate(0);
        b
    };
    let expected_marte = {
        let mut b = build();
        activate(marte);
        repaint(&mut b, Rect::default());
        activate(0);
        b
    };
    std::thread::scope(|s| {
        let h1 = s.spawn(|| {
            let mut b = build();
            activate(claro);
            repaint(&mut b, Rect::default());
            activate(0);
            b
        });
        let h2 = s.spawn(|| {
            let mut b = build();
            activate(marte);
            repaint(&mut b, Rect::default());
            activate(0);
            b
        });
        assert_eq!(h1.join().unwrap(), expected_claro);
        assert_eq!(h2.join().unwrap(), expected_marte);
    });
}

#[test]
fn kept_reuses_capacity_across_frames_and_clears_previous_frame_marks() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    let area = Rect::new(0, 0, 20, 6);
    let claro = find("claro").unwrap();
    let final_ink = Color::Rgb(12, 34, 56);
    // Frame 1 marks (2, 1) as kept so repaint leaves it untouched.
    begin_frame(area);
    keep(2, 1, Some(final_ink), None);
    let mut frame1 = Buffer::empty(area);
    frame1[(2, 1)].set_symbol("A").set_fg(final_ink);
    frame1[(3, 1)].set_symbol("B").set_fg(TEXT);
    assert_eq!(kept(2, 1, &frame1[(2, 1)]), (true, false));
    activate(claro);
    repaint(&mut frame1, Rect::default());
    // Frame 2 marks nothing; (2, 1) from frame 1 must not stay kept.
    begin_frame(area);
    let mut frame2 = Buffer::empty(area);
    frame2[(2, 1)].set_symbol("A").set_fg(final_ink);
    assert_eq!(kept(2, 1, &frame2[(2, 1)]), (false, false));
    // Raw rect inside light theme keeps non-table colors exact and skips light readable_pair override.
    let raw = Rect::new(4, 2, 5, 2);
    frame2[(5, 2)].set_symbol("X").set_fg(final_ink).set_bg(Color::Rgb(1, 2, 3));
    repaint(&mut frame2, raw);
    activate(0);
    assert_eq!(frame2[(5, 2)].fg, final_ink);
    assert_eq!(frame2[(5, 2)].bg, Color::Rgb(1, 2, 3));
    // Reusing KEPT across frames keeps allocated capacity instead of freeing it every repaint.
    let cap = KEPT.with_borrow(|k| k.cells.capacity());
    assert!(cap >= usize::from(area.width) * usize::from(area.height));
}
