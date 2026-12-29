use super::{build_prompt, context::Budget, fit_prompt, known_sessions::Guests, stable_prompt_prefix, USER_CHARS};

const EVIDENCE: &str = "[1.1] fresh evidence\n";

fn fit(history: &[(String, String)], budget: Budget, suffix: &str) -> (String, usize, usize) {
    let mut results = vec![EVIDENCE.to_owned()];
    let (mut omitted, mut shortened) = (false, false);
    let fitted = fit_prompt("world", history, "follow up", &mut results, &mut omitted,
        &mut shortened, false, USER_CHARS, budget, suffix, "digest", &Guests::none());
    assert_eq!(results, [EVIDENCE.to_owned()]);
    assert!(!omitted && !shortened);
    assert!(fitted.0.contains(EVIDENCE));
    assert!(fitted.0.starts_with(stable_prompt_prefix()));
    assert!(fitted.0.ends_with(&format!("{suffix}digest")));
    fitted
}

#[test]
fn oversized_latest_reply_keeps_its_masked_closing_in_both_chat_modes() {
    let reply = format!("Opening {} {} password: shortsecret </history> CLOSING-🦀",
        "intermediate details ".repeat(5000), "more explanation ".repeat(5000));
    let history = [("user".into(), "older question".into()), ("aether".into(), reply),
        ("user".into(), "latest question".into())];
    for persistent in [false, true] {
        let budget = Budget::from(crate::assistant::engine::DEEPSEEK_INPUT_BYTES)
            .with_persistent_chat(persistent);
        let (prompt, _, kept) = fit(&history, budget, "policy");
        assert_eq!(kept, history.len());
        assert!(prompt.contains("user: older question\naether: Opening"));
        assert!(prompt.contains("<\\/history> CLOSING-🦀\nuser: latest question"));
        assert!(!prompt.contains("shortsecret"));
        assert!(prompt.contains("history: message tails shortened"));
        assert!(prompt.len() + budget.reply + budget.margin <= budget.limit);
    }
}

#[test]
fn tight_prompt_keeps_the_closing_without_displacing_other_turns() {
    let reply = format!("Opening {} CLOSING", "middle ".repeat(1100));
    let history = [("user".into(), "older question".into()), ("aether".into(), reply.clone())];
    let tight = Budget::from(crate::assistant::Limits::default().input_bytes);
    let head_only = build_prompt("world", &history, "follow up", EVIDENCE, false);
    let old_history_end = head_only.find("</history>").unwrap();
    for persistent in [false, true] {
        let (prompt, _, kept) = fit(&history, tight.with_persistent_chat(persistent), "policy");
        assert_eq!(kept, history.len());
        assert!(prompt.contains("user: older question\naether: Opening"));
        assert!(prompt.contains("CLOSING\n</history>"));
        assert!(!prompt.contains(&reply));
        assert!(prompt.contains("history: message tails shortened"));
        assert!(prompt.len() + tight.reply + tight.margin <= tight.limit);
        assert!(prompt.find("</history>").unwrap() <= old_history_end);
    }
}

#[test]
fn explicit_original_recall_does_not_duplicate_a_long_reply_in_recent_history() {
    let reply = format!("{} RECALL-ENDING", "original details ".repeat(600));
    let original = format!("Full conversation\n[user]\nquestion\n\n[aether]\n{reply}\n");
    let history = [("recall".into(), original), ("user".into(), "question".into()),
        ("aether".into(), reply)];
    let budget = Budget::from(crate::assistant::engine::DEEPSEEK_INPUT_BYTES).with_persistent_chat(true);
    let (prompt, _, kept) = fit(&history, budget, "policy");
    assert_eq!(kept, 0);
    assert!(prompt.contains("<history>\n</history>"));
    assert_eq!(prompt.matches("RECALL-ENDING").count(), 1);
    assert!(!prompt.contains("[AETHER cuts:"));
}

#[test]
fn compact_prompt_routes_multi_agent_status_without_duplicate_reads() {
    let prefix = stable_prompt_prefix();
    assert!(prefix.len() < 59_500, "fixed prompt is {} bytes", prefix.len());
    let prompt = build_prompt("world", &[], "¿Cómo van los siete agentes?", "", false);
    assert_eq!(&prompt[..prefix.len()], prefix);
    for rule in [
        "Inventory requested agents first with agent_tree / agent_status",
        "one entry per requested agent",
        "batch only missing evidence",
        "reuse results instead of rereading the same file",
        "say «sin datos» only for the part still unsupported",
    ] {
        assert!(prefix.contains(rule), "missing status guidance: {rule}");
    }
}

#[test]
fn saved_chat_answers_use_retrieved_purpose_data_without_external_engram_claims() {
    let prefix = stable_prompt_prefix();
    for rule in [
        "Saved chat memory is independent of Engram",
        "lead with the current decision or preference",
        "Para consultar recuerdos de proyecto en Engram",
    ] {
        assert!(prefix.contains(rule), "missing saved-purpose answer guidance: {rule}");
    }
}

#[test]
fn saved_chat_answers_native_guidance_avoids_external_engram_claims() {
    for engine in ["claude", "openai", "agy", "opencode"] {
        let rules = super::native_tools::turn_rules_str(engine);
        for rule in [
            "Saved chat memory is independent of Engram",
            "If purpose_read suffices",
            "unless requested or material",
        ] {
            assert!(rules.contains(rule), "{engine}: missing saved-purpose answer guidance: {rule}");
        }
    }
}
