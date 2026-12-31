use crate::aether::build_prompt;
use crate::aether::context::Budget;

#[test]
fn automatic_compaction_keeps_early_instructions_and_a_recent_whole_suffix() {
    let db = crate::persistence::Memory::open_in_memory().unwrap();
    let mut history: Vec<(String, String)> = vec![("user".into(), "Important instruction: preserve the public API.".into()),
        ("aether".into(), "Understood; I will preserve it.".into())];
    for n in 0..18 { history.extend([("user".into(), format!("question-{n} {}", "q".repeat(40))), ("aether".into(), format!("answer-{n} {}", "a".repeat(40)))]); }
    for (i, (role, text)) in history.iter().enumerate() { db.conversation_add_turn("chat-a", role, text, i as u64).unwrap(); }
    db.conversation_add_turn("chat-a", "user", "incoming", 100).unwrap();
    let current_turn = db.conversation_turns("chat-a", 1)[0].id;
    let budget = Budget::for_model(800, "local", "small", 0);
    let compacted = budget.compact_session(&db, "chat-a", 7, current_turn, 10, &history, None).expect("over budget history compacts");
    assert!(compacted[0].0 == "memory");
    assert!(compacted[0].1.contains("Important instruction"));
    assert_eq!(compacted.last().unwrap(), history.last().unwrap());
    assert!(compacted.iter().map(|(_, text)| text.len()).sum::<usize>() <= 800);
    let reopened = db.compaction_prefix("chat-a", 7, current_turn, compacted.len() - 1).unwrap().previous;
    assert!(reopened.contains("Important instruction"), "rolling context survives reopening: {reopened}");
    history.insert(0, ("memory".into(), "Pinned facts (user-saved):\nkeep-azul".into()));
    let high_bit = budget.compact_session(&db, "chat-a", u64::MAX, current_turn, 10, &history, None)
        .expect("scope is a full-width hash, not a positive database ID");
    assert!(high_bit[0].1.contains("keep-azul"));
}

#[test]
fn automatic_compaction_is_a_noop_for_short_and_explicit_recall_history() {
    let db = crate::persistence::Memory::open_in_memory().unwrap();
    let budget = Budget::for_model(100_000, "local", "small", 0);
    let short = vec![("user".into(), "hello".into())];
    assert!(budget.compact_session(&db, "chat", 1, 1, 1, &short, None).is_none());
    let recall = vec![("recall".into(), "exactly this".into()), ("user".into(), "hello".into())];
    assert!(budget.compact_session(&db, "chat", 1, 2, 100_000, &recall, None).is_none());
}

#[test]
fn automatic_compaction_keeps_memory_scoped_and_rejects_undone_anchors() {
    let db = crate::persistence::Memory::open_in_memory().unwrap();
    db.conversation_add_turn("chat", "user", "earlier context", 1).unwrap();
    let through = db.conversation_turns("chat", 1)[0].id;
    db.conversation_add_turn("chat", "user", "saved user", 2).unwrap();
    let anchor = db.conversation_turns("chat", 1)[0].id;
    assert!(db.store_compaction("chat", 0, anchor, through, "Earlier excerpt"));
    assert_eq!(db.compaction_prefix("chat", 0, anchor, 0).unwrap().previous, "Earlier excerpt");
    assert!(db.compaction_prefix("chat", 9, anchor, 0).unwrap().previous.is_empty());
    db.conversation_undo("chat").unwrap();
    assert!(!db.store_compaction("chat", 0, anchor, through, "Stale"));
    assert!(db.compaction_prefix("chat", 0, anchor, 0).is_none());
    db.conversation_add_turn("chat", "user", "replacement", 3).unwrap();
    let current = db.conversation_turns("chat", 1)[0].id;
    assert_eq!(db.compaction_prefix("chat", 0, current, 0).unwrap().previous.is_empty(), true);
}

#[test]
fn pre_compaction_resume_is_skipped_when_purpose_index_is_already_injected() {
    let db = crate::persistence::Memory::open_in_memory().unwrap();
    let history: Vec<(String, String)> = vec![
        ("user".into(), "Quiero configurar la VM en GCP para compilar.".into()),
        ("aether".into(), "Entendido; falta revisar IAM de la VM.".into()),
        ("user".into(), "Mientras tanto revisemos la tipografía.".into()),
        ("aether".into(), "Probemos una fuente monoespaciada.".into()),
    ];
    for (i, (role, text)) in history.iter().enumerate() {
        db.conversation_add_turn("chat-resume", role, text, i as u64 + 1).unwrap();
    }
    db.conversation_add_turn("chat-resume", "user", "Volvamos a la VM", 10).unwrap();
    let current_turn = db.conversation_turns("chat-resume", 1)[0].id;
    let base = Budget::for_model(100_000, "openai", "gpt-5.4", 0);
    let injected = base.compact_session(&db, "chat-resume", 1, current_turn, 16, &history, None);
    assert!(injected.is_some(), "without <purpose_index>, pre-compaction WorkState::Resume still injects");
    let skipped = base.with_purpose_index(true).compact_session(&db, "chat-resume", 1, current_turn, 16, &history, None);
    assert!(skipped.is_none(), "with <purpose_index> already injected, skip redundant pre-compaction WorkState::Resume");
}

#[path = "tests/continuity.rs"]
mod continuity;

pub(super) fn section<'a>(prompt: &'a str, tag: &str) -> &'a str {
    prompt.split_once(&format!("<{tag}>\n")).unwrap().1
        .split_once(&format!("</{tag}>\n")).unwrap().0
}

#[test]
fn context_prefix_reuses_rules_and_unchanged_history_before_live_state() {
    let first = vec![("user".into(), "review the build".into()), ("aether".into(), "reviewed".into())];
    let mut second = first.clone();
    second.push(("user".into(), "show the tests".into()));
    let old = "at=1000 sessionId=sample-A\npermission=pending\nscope=workspace-A";
    let new = "at=2000 sessionId=sample-B\npermission=approved\nscope=workspace-B";
    let a = build_prompt(old, &first, "show the tests", "", false);
    let b = build_prompt(new, &second, "what failed?", "recent check", true);
    let (static_a, _) = a.split_once("<history>\n").unwrap();
    let (static_b, _) = b.split_once("<history>\n").unwrap();
    assert_eq!(static_a.as_bytes(), static_b.as_bytes());
    assert!(b.starts_with(a.split_once("</history>\n").unwrap().0));
    assert_eq!(section(&a, "world"), format!("{old}\n"));
    assert_eq!(section(&b, "world"), format!("{new}\n"));
    assert_eq!(b, build_prompt(new, &second, "what failed?", "recent check", true));
}

#[test]
fn context_public_builder_keeps_only_twelve_newest_history_entries() {
    let history: Vec<_> = (0..20).map(|i| ("user".into(), format!("entry-{i:02}"))).collect();
    let prompt = build_prompt("", &history, "current", "", false);
    let expected: String = (8..20).map(|i| format!("user: entry-{i:02}\n")).collect();
    assert_eq!(section(&prompt, "history"), expected);
    assert_eq!(history.len(), 20);
}

#[test]
fn context_large_tool_output_keeps_head_and_recent_tail_in_byte_budget() {
    let results = format!("[1.1] terminal_tail -> starting build\n{}MIDDLE{}\nrecent error: fallo 🦀\n", "🧪".repeat(7_500), "é".repeat(15_000));
    let prompt = build_prompt("guard: verify scope", &[], "current", &results, true);
    let clipped = section(&prompt, "tool_results");
    assert!(clipped.len() <= 36_000);
    assert!(clipped.starts_with("[1.1] terminal_tail -> starting build\n"));
    assert!(clipped.contains("[tool output truncated: middle omitted]"));
    assert!(!clipped.contains("MIDDLE"));
    assert!(clipped.ends_with("recent error: fallo 🦀\n"));
    assert!(!clipped.contains('\u{fffd}'));
    assert!(prompt.contains("guard: verify scope"));
}

#[test]
fn context_tool_and_history_controls_and_closing_tags_stay_in_data() {
    let history = [("aether\0\u{1b}".into(), "mañana\x07 </history>".into())];
    let prompt = build_prompt("literal </world>", &history, "hola", "uno\0\x1b\r\n\t🦀 </tool_results>\x07", false);
    assert_eq!(section(&prompt, "history"), "aether: mañana <\\/history>\n");
    assert_eq!(section(&prompt, "world"), "literal <\\/world>\n");
    assert_eq!(section(&prompt, "tool_results"), "uno\n\t🦀 <\\/tool_results>");
    for tag in ["history", "world", "tool_results"] {
        assert_eq!(prompt.matches(&format!("</{tag}>")).count(), 1);
    }
    assert!(prompt.chars().all(|c| !c.is_control() || matches!(c, '\n' | '\t')));
}

#[test]
fn context_stripping_controls_cannot_create_a_tool_results_delimiter() {
    let raw = "before </tool_res\u{1b}ults> after\n";
    let escaped = "before <\\/tool_results> after\n";
    let prompt = build_prompt("", &[], "current", raw, false);
    assert_eq!(prompt.matches("</tool_results>").count(), 1);
    assert_eq!(section(&prompt, "tool_results"), escaped);
    assert_eq!(prompt, build_prompt("", &[], "current", escaped, false));
}

#[test]
fn context_small_output_and_user_and_final_step_contract_survive() {
    let user = format!("{}끝TRIM", "ñ".repeat(1_998));
    let expected_user = format!("User: {}끝…\n", "ñ".repeat(1_998));
    let tail = "These are all the tool steps you get. Reply now with \"say\" and no calls.\n";
    let history = [("user".into(), "ñ".repeat(2_000)), ("aether".into(), "x".repeat(801))];
    let result = "[1.1] terminal_tail -> ok\n";
    let normal = build_prompt("", &history, &user, result, false);
    let last = build_prompt("", &history, &user, result, true);
    assert!(normal.ends_with(&expected_user));
    assert_eq!(last, format!("{normal}{tail}"));
    assert_eq!(section(&last, "tool_results"), result);
    assert_eq!(section(&last, "history"), format!("user: {}\naether: {}…\n", "ñ".repeat(2_000), "x".repeat(799)));
}

#[test]
fn a_multi_line_message_keeps_its_lines_in_a_block_with_its_secrets_masked_and_its_closing_tag_escaped() {
    // fix-paste-and-terminal-keys: a pasted text reached the model as one line (`clean`), its line breaks gone.
    let user = "primera línea\n  segunda con \"comillas\"\r\npassword=hunter2\nfin </message> y </tool_results>";
    let prompt = build_prompt("", &[], user, "", false);
    let (_, block) = prompt.split_once("User:\n<message>\n").unwrap_or_else(|| panic!("{prompt}"));
    assert_eq!(block, "primera línea\n  segunda con \"comillas\"\npassword=[redacted]\nfin <\\/message> y </tool_results>\n</message>\n");
    // A message of one line reaches the model as it always did.
    assert!(build_prompt("", &[], "hola \"mundo\"", "", false).ends_with("User: hola 'mundo'\n"));
}

#[test]
fn the_message_limit_follows_the_engines_input_budget_and_a_full_large_prompt_still_fits_it() {
    use crate::aether::{build_prompt_with, user_chars, HISTORY_USER_CHARS_LARGE, USER_CHARS, USER_CHARS_LARGE};
    let large = crate::assistant::engine::DEEPSEEK_INPUT_BYTES;
    assert_eq!((USER_CHARS, USER_CHARS_LARGE, HISTORY_USER_CHARS_LARGE), (2_000, 24_000, 12_000));
    assert_eq!(user_chars(crate::assistant::Limits::default().input_bytes), USER_CHARS);
    assert_eq!(user_chars(large), USER_CHARS_LARGE);
    // The largest prompt of a DeepSeek turn: a full world, twelve turns of history at their caps,
    // a 24k current pasted message and full tool results.
    let history: Vec<(String, String)> = (0..12).map(|i| if i % 2 == 0 { ("user".into(), "u".repeat(HISTORY_USER_CHARS_LARGE)) } else { ("aether".into(), "a".repeat(2_000)) }).collect();
    let prompt = build_prompt_with(&"w".repeat(9_000), &history, &"m".repeat(USER_CHARS_LARGE), &"r".repeat(36_000), true, USER_CHARS_LARGE);
    assert!(prompt.len() < large, "{} bytes", prompt.len());
    assert_eq!(section(&prompt, "history").matches(&"u".repeat(HISTORY_USER_CHARS_LARGE)).count(), 6, "each history user turn kept up to HISTORY_USER_CHARS_LARGE");
    assert!(prompt.contains(&"m".repeat(USER_CHARS_LARGE)), "current long paste kept whole up to USER_CHARS_LARGE");
}

#[test]
fn fit_prompt_drops_oldest_history_and_truncates_world_when_base_exceeds_limit() {
    use crate::aether::{fit_prompt, USER_CHARS};
    let limit = crate::assistant::Limits::default().input_bytes; // 64 KiB tight budget
    let history: Vec<(String, String)> = (0..12)
        .map(|i| {
            let tag = format!("turn-{i:02} ");
            if i % 2 == 0 { ("user".into(), format!("{tag}{}", "u".repeat(1_500))) } else { ("aether".into(), format!("{tag}{}", "a".repeat(700))) }
        })
        .collect();
    // Sized so the rules, this world and the newest turn just fit the 64 KiB cap: the rules grow, the order is what counts.
    let world = format!("HEAD-WORLD {}", "w".repeat(4_000));
    let user = "quiero 3 agentes mas en aether";
    let (mut results, mut omitted, mut shortened) = (Vec::new(), false, false);
    let (prompt, _, kept) = fit_prompt(&world, &history, user, &mut results, &mut omitted, &mut shortened, false, USER_CHARS, limit, "", "", &crate::aether::known_sessions::Guests::none());
    assert_eq!(kept, section(&prompt, "history").matches("turn-").count());
    assert!(prompt.len() <= limit, "prompt {} must fit inside {limit}", prompt.len());
    assert!(prompt.contains(user), "current user message is preserved");
    assert!(section(&prompt, "history").contains("turn-11"), "newest history turn is kept");
    assert!(!section(&prompt, "history").contains("turn-00"), "oldest history turns are dropped first");

    // Even with empty history and an oversized world (e.g. 20 KB world on a 64 KiB cap), world is truncated to fit.
    let huge_world = format!("WORLD-START {}", "é".repeat(15_000));
    let (mut results, mut omitted, mut shortened) = (Vec::new(), false, false);
    let (prompt, _, _) = fit_prompt(&huge_world, &[], user, &mut results, &mut omitted, &mut shortened, false, USER_CHARS, limit, "", "", &crate::aether::known_sessions::Guests::none());
    assert!(prompt.len() <= limit, "prompt {} must fit inside {limit}", prompt.len());
    assert!(prompt.contains(user));
    assert!(section(&prompt, "world").starts_with("WORLD-START"));
    assert!(section(&prompt, "world").contains("[world truncated due to context limit]"));

    // Safety: a synthetic limit smaller than RULES alone must still terminate cleanly.
    let (mut results, mut omitted, mut shortened) = (Vec::new(), false, false);
    let (prompt, _, _) = fit_prompt("small world", &history, user, &mut results, &mut omitted, &mut shortened, false, USER_CHARS, 100, "", "", &crate::aether::known_sessions::Guests::none());
    assert!(section(&prompt, "history").is_empty());
    assert!(section(&prompt, "world").trim().is_empty());
}

#[test]
fn small_model_protects_current_tool_pair_before_fitting_history() {
    use crate::aether::{fit_prompt, known_sessions::Guests, USER_CHARS};
    let limit = crate::assistant::Limits::default().input_bytes;
    let history = vec![("user".to_owned(), "x".repeat(USER_CHARS)); 12];
    let pair = format!("[1.1] read_file -> evidence {} END\n", "y".repeat(1100));
    let mut results = vec![pair.clone()];
    let (mut omitted, mut shortened) = (false, false);
    let (prompt, _, kept) = fit_prompt("state", &history, "now", &mut results, &mut omitted,
        &mut shortened, false, USER_CHARS, limit, "policy", "", &Guests::none());
    assert!(prompt.contains(&pair) && !omitted && !shortened);
    assert!(prompt.len() + limit / 16 <= limit, "room for response and margin");
    assert!(kept < 12 && prompt.ends_with("policy"));
}

#[test]
fn model_profile_changes_history_on_the_same_transport_without_losing_evidence() {
    use crate::aether::{context::Budget, fit_prompt, known_sessions::Guests, USER_CHARS_LARGE};
    let limit = crate::assistant::engine::DEEPSEEK_INPUT_BYTES;
    let history = vec![("user".to_owned(), "short".to_owned()); 30];
    for (model, expected) in [("gpt-6-luna", 12), ("generic", 30)] {
        let budget = Budget::for_model(limit, "openai", model, 1024);
        let mut results = vec!["[1.1] read_file -> newest evidence\n".to_owned()];
        let (prompt, _, kept) = fit_prompt("world", &history, "now", &mut results,
            &mut false, &mut false, false, USER_CHARS_LARGE, budget, "policy", "digest", &Guests::none());
        assert_eq!(kept, expected);
        assert!(prompt.contains(&results[0]) && prompt.ends_with("policydigest"));
        assert!(prompt.len() + budget.reply + budget.margin + budget.catalog <= limit);
    }
}

#[test]
fn adaptive_history_reserves_live_tool_evidence_before_older_turns() {
    use crate::aether::{fit_prompt, known_sessions::Guests, USER_CHARS_LARGE};
    let limit = crate::assistant::engine::DEEPSEEK_INPUT_BYTES;
    let history = vec![("user".to_owned(), "🦀".repeat(12_000)); 48];
    let mut results = vec![format!("fresh evidence {}", "z".repeat(20_000))];
    let (mut omitted, mut shortened) = (false, false);
    let (prompt, _, kept) = fit_prompt("state", &history, "now", &mut results, &mut omitted,
        &mut shortened, false, USER_CHARS_LARGE, limit, "rules", "digest", &Guests::none());
    assert!(prompt.len() <= limit && kept > 0 && kept < history.len());
    assert!(prompt.contains("fresh evidence") && !omitted && !shortened);
    assert!(prompt.ends_with("rulesdigest"));
}

#[test]
fn persistent_chat_keeps_a_complete_recent_reply_when_prompt_space_is_available() {
    use crate::aether::{context::Budget, fit_prompt, known_sessions::Guests, USER_CHARS};
    let reply = format!("{}END-OF-LONG-REPLY", "visible answer ".repeat(350));
    let mut history = vec![];
    for n in 0..4 {
        history.push(("user".to_owned(), format!("earlier question {n}")));
        history.push(("aether".to_owned(), format!("earlier answer {n}")));
    }
    history.push(("user".to_owned(), "question".to_owned()));
    history.push(("aether".to_owned(), reply.clone()));
    let limit = crate::assistant::engine::DEEPSEEK_INPUT_BYTES;
    let budget = Budget::from(limit).with_persistent_chat(true);
    let (prompt, _, _) = fit_prompt("world", &history, "follow up", &mut vec![], &mut false,
        &mut false, false, USER_CHARS, budget, "", "", &Guests::none());
    assert!(prompt.contains(&reply), "the full visible reply tail must reach a persistent follow-up");
    assert!(prompt.contains("earlier question 0"), "the extension must not evict history that already fit");
    let (ordinary, _, _) = fit_prompt("world", &history, "follow up", &mut vec![], &mut false,
        &mut false, false, USER_CHARS, Budget::from(limit), "", "", &Guests::none());
    assert!(ordinary.contains("END-OF-LONG-REPLY") && !ordinary.contains(&reply));
    let excerpt = section(&ordinary, "history").lines().last().unwrap().strip_prefix("aether: ").unwrap();
    assert!(excerpt.chars().count() <= crate::aether::MAX_HISTORY_TURN_CHARS, "the normal prompt cap stays unchanged");
    assert!(prompt.len() + limit / 16 <= limit, "the bounded extension leaves the normal byte reserve");
}

#[test]
fn fit_prompt_uses_larger_engine_budget_for_older_turns_and_long_options() {
    use crate::aether::{fit_prompt, USER_CHARS, USER_CHARS_LARGE};

    let proposal = format!(
        "{}\n1. Primera opción breve.\n{}\n2. SEGUNDA-OPCION-COMPLETA\n{}\n3. Tercera opción breve.\n{}\n4. CUARTA-OPCION-COMPLETA\n5. Quinta opción breve.",
        "contexto ".repeat(90), "detalle ".repeat(20), "detalle ".repeat(20), "detalle ".repeat(20),
    );
    assert!(proposal.find("2. SEGUNDA").unwrap() > 800);
    assert!(proposal.find("4. CUARTA").unwrap() > 800);
    let history: Vec<(String, String)> = (0..16)
        .map(|i| if i == 15 { ("aether".into(), proposal.clone()) }
            else if i % 2 == 0 { ("user".into(), format!("user-turn-{i:02}")) }
            else { ("aether".into(), format!("assistant-turn-{i:02}")) })
        .collect();

    let (mut small_results, mut small_omitted, mut small_shortened) = (Vec::new(), false, false);
    let (small, _, small_kept) = fit_prompt(
        "", &history, "pregunta", &mut small_results, &mut small_omitted, &mut small_shortened,
        false, USER_CHARS, crate::assistant::Limits::default().input_bytes, "", "", &crate::aether::known_sessions::Guests::none(),
    );
    assert!(!small.contains("2. SEGUNDA-OPCION-COMPLETA"), "the middle is still clipped");
    assert!(small.contains("4. CUARTA-OPCION-COMPLETA"));
    assert!(small.contains("aether: contexto ") && small.contains(" … ") && !small.contains(&proposal),
        "the short window keeps the last options, not all the lead-in");
    assert_eq!(small_kept, crate::aether::HISTORY_TURNS);

    let (mut large_results, mut large_omitted, mut large_shortened) = (Vec::new(), false, false);
    let (large, _, large_kept) = fit_prompt(
        "", &history, "pregunta", &mut large_results, &mut large_omitted, &mut large_shortened,
        false, USER_CHARS_LARGE, crate::assistant::engine::DEEPSEEK_INPUT_BYTES, "", "", &crate::aether::known_sessions::Guests::none(),
    );
    assert!(large.contains("2. SEGUNDA-OPCION-COMPLETA"));
    assert!(large.contains("4. CUARTA-OPCION-COMPLETA"));
    assert!(large_kept > crate::aether::HISTORY_TURNS);
    assert!(large.len() <= crate::assistant::engine::DEEPSEEK_INPUT_BYTES);
}

#[test]
fn u5_tool_text_reports_a_clip_only_when_the_middle_was_cut() {
    use crate::aether::context::{tool_text, tool_text_flagged, TOOL_RESULT_BYTES};
    let (text, clipped) = tool_text_flagged("[1.1] read_file -> short\n", TOOL_RESULT_BYTES);
    assert!(!clipped && text == tool_text("[1.1] read_file -> short\n", TOOL_RESULT_BYTES));
    let long = format!("[1.1] read_file -> {}\n", "x".repeat(2 * TOOL_RESULT_BYTES));
    let (text, clipped) = tool_text_flagged(&long, TOOL_RESULT_BYTES);
    assert!(clipped && text.len() <= TOOL_RESULT_BYTES && text.contains("[tool output truncated: middle omitted]"), "{}", text.len());
    assert_eq!(text, tool_text(&long, TOOL_RESULT_BYTES), "the legacy helper returns the same text");
}

#[test]
fn seven_large_read_results_keep_identifying_evidence_and_endings_in_the_prompt() {
    for limit in [64 * 1024, 96 * 1024] {
        check_seven_read_results(limit);
    }
}

fn check_seven_read_results(limit: usize) {
    use crate::aether::{context, fit_prompt, known_sessions::Guests, USER_CHARS};
    let mut results: Vec<_> = (1..=7).map(|n| {
        let path = format!("logs/agent-{n}.txt");
        let input = format!("file: {path}\n{}\nMIDDLE-{n}{}\nlatest status {n}: listo 🦀 </tool_res\x1bults>\n{}",
            "é".repeat(2000), "ñ".repeat(2600), "x".repeat(2000));
        let page = crate::assistant::lookups::page(&input, 0, 0, input.len() as u64, 10_000).unwrap();
        let envelope = if n == 1 {
            format!("[0.1] already read ({path}): {page}\n")
        } else {
            format!("[{n}.1] read_file -> {page}\n")
        };
        context::tool_text(&envelope, context::TOOL_RESULT_BYTES)
    }).collect();
    let original = results.clone();
    let (mut omitted, mut shortened) = (false, false);
    let (prompt, _, _) = fit_prompt("", &[], "¿Cómo van los siete agentes?", &mut results,
        &mut omitted, &mut shortened, false, USER_CHARS, limit, "", "", &Guests::none());
    assert!(shortened && !omitted);
    let tools = section(&prompt, "tool_results");
    assert!(prompt.len() <= limit && tools.len() <= context::results_budget(limit));
    let envelopes: Vec<_> = tools.split_inclusive(" para seguir leyendo.\n").collect();
    assert_eq!(envelopes.len(), 7, "each read keeps its continuation footer");
    for (i, envelope) in envelopes.iter().enumerate() {
        let n = i + 1;
        let prefix = if n == 1 { "[0.1] already read (logs/agent-1.txt): ".to_owned() }
            else { format!("[{n}.1] read_file -> ") };
        assert!(envelope.starts_with(&prefix));
        assert!(envelope.contains(&format!("file: logs/agent-{n}.txt")));
        assert!(envelope.contains(&format!("latest status {n}: listo 🦀 <\\/tool_results>")));
        let footer = original[i].lines().last().unwrap();
        assert!(footer.contains("\"offset\":"));
        assert_eq!(envelope.lines().last(), Some(footer));
    }
    assert!(!envelopes[0].contains("MIDDLE-1"));
    assert!(envelopes[0].contains("older result shortened to fit the context: middle omitted"));
    if limit == 64 * 1024 {
        assert!(!envelopes[6].contains("MIDDLE-7"), "only excerpts fit in the smallest window");
    } else {
        assert_eq!(envelopes[6], original[6], "keep the newest result whole when it fits");
    }
    assert_eq!(prompt.matches("</tool_results>").count(), 1);
    assert!(!tools.contains(['\x1b', '\u{fffd}']));
    let notice = prompt.lines().find(|line| line.starts_with("[AETHER cuts:")).unwrap();
    assert!(notice.contains("tool_results: older results shortened"));
    assert!(notice.contains("use retained evidence first"));
    let (refitted, _, _) = fit_prompt("", &[], "¿Cómo van los siete agentes?", &mut results,
        &mut omitted, &mut shortened, false, USER_CHARS, limit, "", "", &Guests::none());
    assert_eq!(refitted, prompt, "refitting must not shorten the same excerpts again");
}

#[test]
fn turn_disclosure_distinguishes_omitted_history_from_shortened_tool_evidence() {
    use crate::aether::{fit_prompt, known_sessions::Guests, USER_CHARS};
    let history = (0..100).map(|i| ("user".to_owned(), format!("note {i}"))).collect::<Vec<_>>();
    let mut results = vec!["[6.2] read_file -> latest evidence\n".to_string()];
    let limit = 64 * 1024usize;
    let (text, _, kept) = fit_prompt("world", &history, "current", &mut results, &mut true, &mut true,
        false, USER_CHARS, limit, "", "", &Guests::none());
    assert!(kept < history.len() && text.len() <= limit);
    let notice = text.lines().find(|s| s.starts_with("[AETHER cuts:")).expect("explicit omissions");
    for field in ["history: older messages", "tool_results: older", "shortened", "chat_history"] {
        assert!(notice.contains(field), "missing {field}: {notice}");
    }
    assert!(!notice.contains("world:"), "an intact world must not be flagged");
    let (clean, _, _) = fit_prompt("world", &history[..1], "current", &mut vec![], &mut false, &mut false,
        false, USER_CHARS, limit, "", "", &Guests::none());
    assert!(!clean.contains("[AETHER cuts:"));
}

#[test]
fn turn_disclosure_reports_only_real_cuts_after_restoring_a_saved_reply() {
    use crate::aether::{context::Budget, fit_prompt, known_sessions::Guests, USER_CHARS, MAX_HISTORY_TURN_CHARS};
    // Leave spare bytes beyond the fixed rules, response and evidence reserves.
    let limit = crate::assistant::engine::DEEPSEEK_INPUT_BYTES;
    let history = [("aether".to_owned(), "x".repeat(MAX_HISTORY_TURN_CHARS + 32))];
    for persistent in [false, true] {
        let budget = Budget::from(limit).with_persistent_chat(persistent);
        let (prompt, _, kept) = fit_prompt("w", &history, "current", &mut vec![], &mut false, &mut false,
            false, USER_CHARS, budget, "", "", &Guests::none());
        assert_eq!(kept, 1);
        assert_eq!(prompt.contains("history: message tails shortened"), !persistent);
        assert_eq!(prompt.contains(&history[0].1), persistent);
    }
}

#[test]
fn omitted_notice_counts_toward_the_tool_result_budget() {
    use crate::aether::{context, fit_prompt, known_sessions::Guests, USER_CHARS};
    // Isolate the tool budget: allow enough room for the whole prompt including its fixed instructions.
    let limit = 128 * 1024usize;
    let newest = "[2.1] recent: café\n";
    let notice = "[tool results omitted due to context limit]\n";
    for extra in [0, 1] {
        let oldest = "a".repeat(context::results_budget(limit) - notice.len() - newest.len() + extra);
        let mut results = vec![oldest.clone(), newest.into()];
        let (mut omitted, mut shortened) = (true, false);
        let (prompt, _, kept) = fit_prompt("w", &[], "request", &mut results, &mut omitted, &mut shortened,
            false, USER_CHARS, limit, "", "", &Guests::none());
        assert_eq!(shortened, extra == 1);
        assert!(omitted && kept == 0);
        assert_eq!(results.len(), 2);
        assert_eq!(results[1], newest);
        assert_eq!(results[0] == oldest, extra == 0);
        let (body, cuts) = prompt.split_once("\n[AETHER cuts: ").unwrap();
        assert_eq!(body, build_prompt("w", &[], "request", &format!("{notice}{}", results.concat()), false));
        assert!(cuts.contains("tool_results: older"));
        assert_eq!(cuts.contains("shortened"), shortened);
    }
}

#[test]
#[ignore = "offline timing probe for repeated tool-result fitting"]
fn fit_many_tool_results() {
    use crate::aether::{fit_prompt, known_sessions::Guests, USER_CHARS};
    let limit = crate::assistant::Limits::default().input_bytes;
    let payloads: Vec<_> = (1..=24).map(|n| format!("[{n}.1] read_file -> {}\n", "é".repeat(5_000))).collect();
    let mut times = Vec::new();
    for _ in 0..60 {
        let mut results = payloads.clone();
        let (mut omitted, mut shortened) = (false, false);
        let start = std::time::Instant::now();
        let (prompt, _, _) = fit_prompt("w", &[], "request", &mut results, &mut omitted, &mut shortened,
            false, USER_CHARS, limit, "", "", &Guests::none());
        times.push(start.elapsed());
        assert!(shortened && prompt.contains("[24.1] read_file") && prompt.len() <= limit);
    }
    times.sort();
    println!("payload probe: median {:?}, p95 {:?}", times[29], times[56]);
}

#[test]
fn u5_a_small_budget_trims_whole_results_and_a_large_one_keeps_them_all() {
    use crate::aether::{fit_prompt, USER_CHARS, USER_CHARS_LARGE};
    let envelope = |n: usize| format!("[{n}.1] read_file -> {}\n", "x".repeat(10_000));
    for (limit, user_chars, trims) in [(crate::assistant::Limits::default().input_bytes, USER_CHARS, true), (crate::assistant::engine::DEEPSEEK_INPUT_BYTES, USER_CHARS_LARGE, false)] {
        let mut results: Vec<String> = (1..=9).map(envelope).collect();
        let (mut omitted, mut shortened) = (false, false);
        let (prompt, _, _) = fit_prompt("w", &[], "pregunta", &mut results, &mut omitted, &mut shortened, false, user_chars, limit, "", "", &crate::aether::known_sessions::Guests::none());
        assert!(prompt.len() <= limit, "{} > {limit}", prompt.len());
        assert_eq!(omitted || shortened, trims, "limit {limit}");
        if !trims { assert_eq!((1..=9).filter(|n| prompt.contains(&format!("[{n}.1] read_file"))).count(), 9); }
    }
}

#[test]
fn evidence_with_rows_is_compact_and_deduplicated_against_world_tree() {
    use crate::model::{Agent, AgentEvent, Kind};
    let now = 30_000;
    let mut events = Vec::new();
    for i in 0..4u64 {
        let sid = format!("ctx-agent-{i}");
        let mut p = AgentEvent::new(Agent::Claude, &sid, now - 1_000 + i * 10, Kind::Prompt);
        p.text = Some(format!("task-{i}"));
        p.model = Some("claude-sonnet".into());
        let mut t = AgentEvent::new(Agent::Claude, &sid, now - 500 + i * 10, Kind::ToolStart);
        t.tool = Some("Bash".into());
        t.detail = Some("cargo check".into());
        events.push(p);
        events.push(t);
    }
    let rows = crate::assistant::session_rows(&events);
    let snap = crate::aether::snapshot::Data::default();
    let scope = crate::aether::ambient::Ambient::Overview;
    let raw = crate::aether::context::evidence_with_rows(&events, &rows, &snap, None, "¿cómo van todos?", now, &[], &scope);
    let json_str = raw.trim().strip_prefix("## First-turn observed agent evidence\n").unwrap();
    let parsed: serde_json::Value = serde_json::from_str(json_str).unwrap();
    assert!(json_str.len() < 2_500, "compact evidence without recent dumps should stay small: {}", json_str.len());
    for row in parsed["live"].as_array().unwrap() {
        assert!(row.get("recent").is_none());
        assert!(row["actorId"].is_null());
        assert_eq!(row["model"], "claude-sonnet");
    }
}
