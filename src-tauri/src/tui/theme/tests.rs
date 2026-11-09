use super::*;

#[test]
fn every_agent_key_has_its_exact_icon_and_brand_colour() {
    let table: [(&str, &str, Color); 11] = [
        ("gentle-shell", "🌹", Color::Rgb(255, 46, 136)),
        ("claude", "✳", Color::Rgb(244, 140, 95)),
        ("agy", "✦", Color::Rgb(188, 150, 255)),
        ("gemini", "✦", Color::Rgb(188, 150, 255)),
        ("codex", "⬡", Color::Rgb(66, 214, 166)),
        ("openai", "⬡", Color::Rgb(66, 214, 166)),
        ("deepseek", "🐋", Color::Rgb(77, 107, 254)),
        ("opencode", "⚡", Color::Rgb(122, 166, 255)),
        ("", "🤖", Color::Cyan),
        ("something-new", "🤖", Color::Cyan),
        ("Claude", "🤖", Color::Cyan),
    ];
    for (key, icon, color) in table {
        assert_eq!(identity(key), Identity { icon, color }, "{key:?}");
    }
}

#[test]
fn the_identity_of_a_session_is_its_source_when_gentle_shell_else_its_agent() {
    // ui/app.js identityHue (:295): source gentle-shell wins over the agent hue; any other source keeps the agent.
    assert_eq!(identity_of("claude", Some("gentle-shell")).icon, "🌹");
    assert_eq!(identity_of("claude", None).icon, "✳");
    assert_eq!(identity_of("agy", Some("Antigravity CLI")).icon, "✦");
    assert_eq!(identity_of("deepseek", Some("other")).icon, "🐋");
    assert_eq!(identity_of("", None).icon, "🤖");
    assert_eq!(display_name("claude", Some("gentle-shell")), "gentle-shell");
    assert_eq!(display_name("codex", None), "codex");
}

#[test]
fn every_state_has_its_glyph_and_semantic_colour() {
    assert_eq!(state_glyph("working"), ("●", Color::Green));
    assert_eq!(state_glyph("running-tool"), ("⚙", Color::Cyan));
    assert_eq!(state_glyph("waiting-permission"), ("⏳", Color::Yellow));
    assert_eq!(state_glyph("error"), ("✕", Color::Red));
    assert_eq!(state_glyph("idle"), ("○", Color::DarkGray));
    assert_eq!(state_glyph("ended"), ("○", Color::DarkGray));
    assert_eq!(state_glyph("whatever"), ("○", Color::DarkGray));
}

#[test]
fn the_chosen_constants_are_the_documented_ones() {
    assert_eq!(BORDER, Color::Rgb(70, 75, 90));
    assert_eq!(SELECTED_BG, Color::Rgb(30, 38, 52));
    assert_eq!(TOOL, Color::Magenta);
    assert_eq!(TIME, Color::DarkGray);
}
