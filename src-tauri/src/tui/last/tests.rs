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
    // OpenCode: sub-agents are also child sessions and may carry an actor label (e.g. "general").
    let mut oc_child = AgentEvent::new(Agent::Opencode, "opencode:child", 4_000, Kind::Message);
    oc_child.source = Some("OpenCode CLI".into());
    oc_child.parent_session_id = Some("opencode:root".into());
    oc_child.actor = Some("general".into());
    oc_child.text = Some("opencode child says".into());
    assert_eq!(found(&[oc_child], "opencode:child"), Some((4_000, Some("general".into()), Some("opencode child says".into()))));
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
fn reply_limit_retains_a_utf8_prefix_and_marks_overflow_once() {
    let exact = format!("HEAD{}END", "é".repeat((REPLY_BYTES - 8) / 2)).replace("HEAD", "HEAD!");
    assert_eq!(exact.len(), REPLY_BYTES);
    assert!(sanitize_reply(&exact) == exact);
    let overflow = format!("{exact}éLOST_TAIL");
    let clipped = sanitize_reply(&overflow);
    assert!(clipped.strip_suffix(REPLY_LIMIT_NOTICE).and_then(|text| text.strip_suffix('\n')) == Some(exact.as_str()));
    let mut streamed = String::new();
    let mut filter = ReplyText::default();
    for chunk in [exact.as_str(), "é", "LOST_TAIL"] { filter.append(&mut streamed, chunk); }
    assert!(streamed == clipped);
}

#[test]
fn reply_filter_keeps_newlines_and_ignores_escapes_split_across_deltas() {
    let mut text = String::new();
    let mut cleaner = ReplyText::default();
    for chunk in ["one\n", "\x1b]0;hid", "den\x1b", "\\  two\x1b[", "31m!"] {
        cleaner.append(&mut text, chunk);
    }
    assert_eq!(text, "one\n  two!");
}

#[test]
fn the_found_text_is_already_sanitized() {
    let events = vec![msg("s", 1_000, Some("\x1b[1mhola\x1b[0m\x07"))];
    assert_eq!(found(&events, "s").unwrap().2.as_deref(), Some("hola"));
}

// ---------- what the panel shows ----------

#[test]
fn the_head_is_the_age_in_the_radar_words_and_the_placeholders_are_fixed() {
    let last = Last { ts: 1_000_000, actor: None, text: Some("hola".into()) };
    let s = shown(Some(&last), 1_000_000 + 3 * 60_000);
    assert_eq!((s.head.as_str(), s.body.as_str(), s.placeholder), ("hace 3 min", "hola", false));
    assert_eq!(shown(Some(&last), 1_000_000 + 10_000).head, "hace <1 min");
    assert_eq!(shown(Some(&last), 1_000_000 + 135 * 60_000).head, "hace 2 h 15 min");
    assert_eq!(shown(Some(&last), 5).head, "hace <1 min", "a clock behind the event never underflows");
    // No message has no age either; a message whose text was not captured still has one.
    let none = shown(None, 1);
    assert_eq!((none.head.as_str(), none.body.as_str(), none.placeholder), ("", "sin mensajes del agente todavía", true));
    let off = Last { ts: 1_000_000, actor: None, text: None };
    let s = shown(Some(&off), 1_000_000 + 60_000);
    assert_eq!((s.head.as_str(), s.body.as_str(), s.placeholder), ("hace 1 min", "el texto no se capturó", true));
}

#[test]
fn a_sub_agent_actor_is_named_before_the_age() {
    let last = Last { ts: 0, actor: Some("Explore".into()), text: Some("x".into()) };
    assert_eq!(shown(Some(&last), 0).head, "Explore · hace <1 min");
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

// ---------- T20e (S27): the files a session modified, briefly ----------

fn tool(session: &str, ts: u64, kind: Kind, name: &str, detail: Option<&str>) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.tool = Some(name.to_owned());
    e.detail = detail.map(str::to_owned);
    e
}

#[test]
fn the_files_a_session_modified_come_newest_first_each_once_as_base_names() {
    let events = vec![
        tool("s", 1_000, Kind::ToolStart, "Edit", Some("C:\\work\\app\\src\\main.rs (+3/-1)")),
        tool("s", 2_000, Kind::ToolStart, "Write", Some("C:\\work\\app\\README.md (+12)")),
        // Claude repeats the path on the start and on the end of the same call: one file, not two.
        tool("s", 2_100, Kind::ToolEnd, "Write", Some("C:\\work\\app\\README.md (+12)")),
        tool("s", 3_000, Kind::ToolStart, "apply_patch", Some("src/lib.rs")),
        // The same file again, written with the other separator and case: still one, and now the newest.
        tool("s", 4_000, Kind::ToolStart, "MultiEdit", Some("c:/work/app/src/MAIN.rs (+1/-1)")),
        tool("other", 5_000, Kind::ToolStart, "Edit", Some("C:\\elsewhere\\secret.rs")),
    ];
    assert_eq!(files(&events, "s"), ["MAIN.rs", "lib.rs", "README.md"]);
    assert_eq!(files(&events, "other"), ["secret.rs"]);
    assert!(files(&events, "nobody").is_empty());
}

#[test]
fn only_file_writing_tools_with_a_path_count_and_a_failed_one_does_not() {
    let mut failed = tool("s", 6_000, Kind::ToolEnd, "Edit", Some("C:\\work\\broken.rs"));
    failed.status = Some(crate::model::Status::Error);
    let events = vec![
        tool("s", 1_000, Kind::ToolStart, "Read", Some("C:\\work\\read-only.rs")),
        tool("s", 2_000, Kind::ToolStart, "Bash", Some("cargo test --lib")),
        tool("s", 3_000, Kind::ToolStart, "Edit", None),
        tool("s", 4_000, Kind::ToolStart, "Edit", Some("Tool request: Edit")),
        tool("s", 5_000, Kind::ToolStart, "mcp:write_file", Some("docs/notes.md")),
        failed,
        msg("s", 7_000, Some("edité C:\\work\\not-a-tool.rs")),
    ];
    assert_eq!(files(&events, "s"), ["notes.md"], "a read, a command, no detail, capture off, a failure and a message are not files");
}

#[test]
fn the_files_of_claude_sub_agents_count_for_their_session() {
    // Claude sub-agents share the session id and have no row of their own: what they wrote is the session's work.
    let events = vec![
        tool("s", 1_000, Kind::ToolStart, "Edit", Some("src/a.rs")),
        by_actor(tool("s", 2_000, Kind::ToolStart, "Write", Some("src/b.rs")), "Explore", "a1"),
    ];
    assert_eq!(files(&events, "s"), ["b.rs", "a.rs"]);
}

#[test]
fn two_files_with_one_name_say_their_folder_and_hostile_names_are_cleaned() {
    let events = vec![
        tool("s", 1_000, Kind::ToolStart, "Edit", Some("src/tui/tests.rs")),
        tool("s", 2_000, Kind::ToolStart, "Edit", Some("src/chat/tests.rs")),
        tool("s", 3_000, Kind::ToolStart, "Edit", Some("src/\u{1b}[31mred.rs")),
    ];
    assert_eq!(files(&events, "s"), ["red.rs", "chat/tests.rs", "tui/tests.rs"]);
}

#[test]
fn at_most_fifty_files_are_remembered() {
    let events: Vec<AgentEvent> = (0..80).map(|i| tool("s", 1_000 + i, Kind::ToolStart, "Write", Some(&format!("src/f{i}.rs")))).collect();
    let all = files(&events, "s");
    assert_eq!(all.len(), MAX_FILES);
    assert_eq!(all[0], "f79.rs", "the newest are the ones kept");
}

#[test]
fn a_modified_file_keeps_the_lines_of_its_newest_event_and_nothing_when_none_was_carried() {
    let events = vec![
        tool("s", 1_000, Kind::ToolStart, "Edit", Some("C:\\work\\app\\src\\main.rs (+3/-1)")),
        tool("s", 2_000, Kind::ToolStart, "Write", Some("C:\\work\\app\\README.md (+12)")),
        // The start and the end of one call repeat the path and its delta: it is one edit, never added up.
        tool("s", 2_100, Kind::ToolEnd, "Write", Some("C:\\work\\app\\README.md (+12)")),
        tool("s", 3_000, Kind::ToolStart, "apply_patch", Some("src/lib.rs")),
        tool("s", 4_000, Kind::ToolStart, "MultiEdit", Some("c:/work/app/src/MAIN.rs (+7/-2)")),
    ];
    let file = |name: &str, added, removed| Modified { name: name.into(), added, removed };
    assert_eq!(modified(&events, "s"), [file("MAIN.rs", Some(7), Some(2)), file("lib.rs", None, None), file("README.md", Some(12), None)]);
    // One file from a detail alone (what the engine lists for a sub-agent); text that is not a path stays text.
    assert_eq!(named("src/tui/theme.rs (+40/-12)"), file("theme.rs", Some(40), Some(12)));
    assert_eq!(named("C:\\work\\\u{1b}[31mred.rs (-3)"), file("red.rs", None, Some(3)));
    assert_eq!(named("Tool request: Edit"), file("Tool request: Edit", None, None));
}

#[test]
fn cells_matches_ratatui_line_width_for_ascii_unicode_and_control_chars() {
    let samples = (0u8..=127).map(char::from).chain(['á', 'ñ', 'ü', '界', '中', '✧', '▌', '🚀', '\u{0301}', '\u{200b}']);
    for c in samples {
        assert_eq!(cells(c), ratatui::text::Line::from(c.to_string()).width(), "char {c:?} (U+{:04X})", c as u32);
    }
}

#[test]
fn is_modified_tool_matches_assistant_classify_file_tool_across_variants() {
    let cases = [
        "Edit", "edit", "EDIT_FILE", "Write", "mcp:write_file", "server:ns:MultiEdit",
        "NotebookEdit", "apply_patch", "patch_file", "replace_file_content",
        "multi_replace_file_content", "str_replace_editor", "create_file", "delete_file",
        "remove_file", "Read", "read_file", "view_file", "Bash", "Grep", "mcp:read",
        "", ":", "édt", "Edit:Read", "Read:Edit",
    ];
    for name in cases {
        assert_eq!(
            is_modified_tool(name),
            crate::assistant::classify_file_tool(name) == Some("modified"),
            "mismatch for tool {name:?}"
        );
    }
}

#[test]
fn session_summary_matches_modified_find_and_find_prompt_identically() {
    let mut prompt1 = AgentEvent::new(Agent::Claude, "s", 1_000, Kind::Prompt);
    prompt1.text = Some("  first prompt  ".into());
    let mut prompt_sub = by_actor(AgentEvent::new(Agent::Claude, "s", 4_500, Kind::Prompt), "Explore", "a1");
    prompt_sub.text = Some("sub prompt ignored for root".into());
    let mut prompt_empty = AgentEvent::new(Agent::Claude, "s", 5_000, Kind::Prompt);
    prompt_empty.text = None;
    let mut failed = tool("s", 3_500, Kind::ToolEnd, "Edit", Some("src/failed.rs (+1/-1)"));
    failed.status = Some(crate::model::Status::Error);
    let events = vec![
        prompt1,
        tool("s", 1_500, Kind::ToolStart, "Edit", Some("C:\\work\\app\\src\\main.rs (+3/-1)")),
        msg("s", 2_000, Some("older \x1b[31mmessage\x1b[0m")),
        tool("s", 2_500, Kind::ToolStart, "Write", Some("src/tui/tests.rs (+5)")),
        tool("s", 2_600, Kind::ToolStart, "Write", Some("src/chat/tests.rs (+2)")),
        tool("s", 3_000, Kind::ToolStart, "MultiEdit", Some("c:/work/app/src/MAIN.rs (+7/-2)")),
        failed,
        by_actor(msg("s", 4_000, Some("sub says")), "Explore", "a1"),
        prompt_sub,
        prompt_empty,
        msg("s", 5_500, None),
        tool("other", 6_000, Kind::ToolStart, "Edit", Some("src/other.rs")),
    ];
    let summary = session_summary(&events, "s");
    assert_eq!(summary.files, modified(&events, "s"));
    assert_eq!(summary.message, find(&events, "s"));
    assert_eq!(summary.prompt, find_prompt(&events, "s"));
    assert_eq!(summary.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["MAIN.rs", "chat/tests.rs", "tui/tests.rs"]);
    assert_eq!(summary.message.as_ref().and_then(|m| m.text.as_deref()), Some("older message"));
    assert_eq!(summary.prompt.as_ref().and_then(|p| p.text.as_deref()), Some("first prompt"));
}

#[test]
fn sanitize_head_and_bounded_preserve_ascii_trim_and_utf8_truncation() {
    assert_eq!(sanitize_head("  plain ascii  ", 20), "plain ascii");
    assert_eq!(sanitize_head("  abcdef  ", 3), "abc\n… +3 caracteres más");
    assert_eq!(sanitize_head("a\tb\r\nc", 20), "a b\nc");
    assert_eq!(sanitize_bounded("  plain ascii  ", 20), "plain ascii");
    assert_eq!(sanitize_bounded("ñandú café", 4), "café");
}
