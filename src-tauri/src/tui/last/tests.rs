use super::*;
use crate::model::{Agent, AgentEvent, Kind};

fn msg(session: &str, ts: u64, text: Option<&str>) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, Kind::Message);
    e.text = text.map(str::to_owned);
    e
}
fn by_actor(mut e: AgentEvent, actor: &str, id: &str) -> AgentEvent {
    e.actor = Some(actor.into());
    e.actor_id = Some(id.into());
    e
}
fn found(events: &[AgentEvent], session: &str) -> Option<(u64, Option<String>, Option<String>)> {
    find(events, session).map(|l| (l.ts, l.actor, l.text))
}

// ---------- which message ----------

#[test]
fn the_last_message_with_text_in_the_mirrored_order_wins_and_the_scan_stops_there() {
    let events = vec![msg("s", 1_000, Some("first")), msg("s", 3_000, Some("third")), msg("s", 2_000, Some("second"))];
    assert_eq!(found(&events, "s"), Some((2_000, None, Some("second".into()))), "the mirror is in arrival order: scan backwards, first match");
}

#[test]
fn other_kinds_and_other_sessions_are_never_the_last_message() {
    let mut prompt = AgentEvent::new(Agent::Claude, "s", 9_000, Kind::Prompt);
    prompt.text = Some("what the user typed".into());
    let events = vec![msg("s", 1_000, Some("mine")), prompt, msg("t", 8_000, Some("someone else"))];
    assert_eq!(found(&events, "s"), Some((1_000, None, Some("mine".into()))));
    assert_eq!(found(&events, "nobody"), None);
}

#[test]
fn a_root_row_ignores_the_sub_agents_of_its_session_and_a_sub_agent_session_keeps_its_own() {
    // Claude: a sub-agent shares the session id and is told apart by actor/actor_id.
    let events = vec![msg("s", 1_000, Some("root says")), by_actor(msg("s", 2_000, Some("explorer says")), "Explore", "a1")];
    assert_eq!(found(&events, "s"), Some((1_000, None, Some("root says".into()))));
    let only_sub = vec![by_actor(msg("s", 2_000, Some("explorer says")), "Explore", "a1")];
    assert_eq!(found(&only_sub, "s"), None, "the root has said nothing itself");
    // Gentle Shell / Antigravity: the child has its own session id, so its row matches by that id (actor or not).
    let mut child = by_actor(msg("child", 3_000, Some("child says")), "subagent", "c1");
    child.source = Some("gentle-shell".into());
    let mut parent = msg("s", 1_000, Some("parent says"));
    parent.source = Some("gentle-shell".into());
    child.parent_session_id = Some("s".into());
    let events = vec![parent, child];
    assert_eq!(found(&events, "child"), Some((3_000, Some("subagent".into()), Some("child says".into()))));
    assert_eq!(found(&events, "s"), Some((1_000, None, Some("parent says".into()))), "the parent does not pick up the child's message");
}

#[test]
fn an_empty_text_is_skipped_and_a_message_without_text_is_reported_as_not_captured() {
    let events = vec![msg("s", 1_000, Some("older text")), msg("s", 2_000, Some("")), msg("s", 3_000, None)];
    assert_eq!(found(&events, "s"), Some((1_000, None, Some("older text".into()))), "the newest message WITH text");
    let capture_off = vec![msg("s", 1_000, None), msg("s", 2_000, Some("   \n"))];
    assert_eq!(found(&capture_off, "s"), Some((2_000, None, None)), "text absent: the newest message, no text");
}

// ---------- sanitizing ----------

#[test]
fn ansi_sequences_and_control_characters_never_reach_the_screen() {
    assert_eq!(sanitize("\x1b[31mred\x1b[0m text"), "red text");
    assert_eq!(sanitize("a\x1b]0;window title\x07b"), "ab", "OSC ended by BEL");
    assert_eq!(sanitize("a\x1b]8;;http://x\x1b\x5clink\x1b]8;;\x1b\x5cb"), "alinkb", "OSC ended by ST");
    assert_eq!(sanitize("x\x1bcy"), "xy", "a two-byte escape");
    assert_eq!(sanitize("bell\x07 nul\0 del\x7f c1\u{9b}31m"), "bell nul del c131m");
    assert_eq!(sanitize("one\ttwo"), "one two", "tabs become spaces");
    assert_eq!(sanitize("line1\r\nline2\nline3"), "line1\nline2\nline3", "newlines stay, CR goes");
    assert_eq!(sanitize("\x1b[31"), "", "an unterminated sequence is dropped, not printed");
    assert_eq!(sanitize("ñandú ✓ 日本"), "ñandú ✓ 日本", "plain text is untouched");
}

#[test]
fn a_long_message_keeps_its_end_up_to_the_cap() {
    let long: String = (0..5_000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    let out = sanitize(&long);
    assert_eq!(out.chars().count(), MAX_CHARS);
    assert!(long.ends_with(&out), "the newest words are kept");
    let exact = "x".repeat(MAX_CHARS);
    assert_eq!(sanitize(&exact), exact);
}

#[test]
fn the_found_text_is_already_sanitized() {
    let events = vec![msg("s", 1_000, Some("\x1b[1mhola\x1b[0m\x07"))];
    assert_eq!(found(&events, "s").unwrap().2.as_deref(), Some("hola"));
}

// ---------- what the panel shows ----------

#[test]
fn the_separator_uses_the_radar_age_words_and_the_placeholders_are_fixed() {
    let last = Last { ts: 1_000_000, actor: None, text: Some("hola".into()) };
    let s = shown(Some(&last), 1_000_000 + 3 * 60_000);
    assert_eq!((s.head.as_str(), s.body.as_str(), s.placeholder), ("── último mensaje · hace 3 min ──", "hola", false));
    assert_eq!(shown(Some(&last), 1_000_000 + 10_000).head, "── último mensaje · hace <1 min ──");
    assert_eq!(shown(Some(&last), 1_000_000 + 135 * 60_000).head, "── último mensaje · hace 2 h 15 min ──");
    assert_eq!(shown(Some(&last), 5).head, "── último mensaje · hace <1 min ──", "a clock behind the event never underflows");
    let none = shown(None, 1);
    assert_eq!((none.body.as_str(), none.placeholder), ("sin mensajes del agente todavía", true));
    let off = Last { ts: 1_000_000, actor: None, text: None };
    let s = shown(Some(&off), 1_000_000 + 60_000);
    assert_eq!((s.head.as_str(), s.body.as_str(), s.placeholder), ("── último mensaje · hace 1 min ──", "el texto no se capturó", true));
}

#[test]
fn a_sub_agent_actor_is_named_in_the_separator() {
    let last = Last { ts: 0, actor: Some("Explore".into()), text: Some("x".into()) };
    assert_eq!(shown(Some(&last), 0).head, "── último mensaje · Explore · hace <1 min ──");
}

// ---------- wrapping ----------

#[test]
fn wrap_breaks_at_spaces_keeps_newlines_and_splits_words_longer_than_the_width() {
    assert_eq!(wrap("hello brave new world", 11), vec!["hello brave", "new world"]);
    assert_eq!(wrap("a\n\nb", 10), vec!["a", "", "b"], "blank lines are kept");
    assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
    assert_eq!(wrap("", 10), Vec::<String>::new());
    assert_eq!(wrap("x", 0), Vec::<String>::new(), "no room, no rows");
}

#[test]
fn wrap_measures_display_cells_so_a_wide_glyph_never_overflows() {
    for line in wrap("日本語のテキストです ✓ 🌹🌹🌹 ok", 6) {
        assert!(ratatui::text::Line::from(line.as_str()).width() <= 6, "{line:?}");
    }
    assert_eq!(wrap("日本語", 4), vec!["日本", "語"]);
}
