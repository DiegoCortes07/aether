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

// ---------- dual identity (S20): the provider behind a Gentle Shell session ----------

#[test]
fn the_provider_tag_is_the_real_model_in_the_providers_brand() {
    // SessionRow.agent of a Gentle Shell session is already the provider family (pi_session::agent_for_provider)
    // and SessionRow.model the model it reported; the tag only names them.
    let table = [
        ("claude", Some("claude-opus-5-5"), "✳", Color::Rgb(244, 140, 95), "claude-opus-5-5"),
        ("codex", Some("gpt-5.5"), "⬡", Color::Rgb(66, 214, 166), "gpt-5.5"),
        ("agy", Some("gemini-3-pro"), "✦", Color::Rgb(188, 150, 255), "gemini-3-pro"),
        ("deepseek", Some("deepseek-v4"), "🐋", Color::Rgb(77, 107, 254), "deepseek-v4"),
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
    let robot = Identity { icon: "🤖", color: Color::Cyan };
    assert_eq!(provider_tag("", Some("mystery-1")), (robot, "mystery-1".to_string()));
    assert_eq!(provider_tag("something-new", None), (robot, "something-new".to_string()));
    assert_eq!(provider_tag("", None), (robot, "desconocido".to_string()));
}
