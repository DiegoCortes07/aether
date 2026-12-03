use super::*;

const ASK: &str = "¿Puedes averiguar qué cambió en Node.js?";
const QUERY: &str = "Puedes averiguar qué cambió en Node.js";
const INTENT: &str = r#"{"calls":[{"tool":"web_research_intent","args":{}}]}"#;
const EVIDENCE: &str = r#"{"evidence":[{"title":"Node.js releases","url":"https://nodejs.org/en/blog/release/","source_passage":"The Node.js 24.2.1 release.","publication_date":"2026-12-01T14:05:22+01:00","retrieval_date":"2027-01-02T09:00:00Z"}]}"#;

#[test]
fn web_research_intent_from_ordinary_chat_uses_only_current_text_and_renders_technical_prose() {
    let r = rig(&[INTENT, r#"{"say":"Node.js 24.2.1 es la versión citada."}"#], none());
    let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
    let proposed = r.aether.say(ASK).unwrap().reply;
    assert!(proposed.contains(QUERY) && proposed.contains("https://api.tavily.com/search"), "{proposed}");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains(research::INTENT_CATALOGUE));
    assert!(calls.lock().unwrap().is_empty());
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Node.js 24.2.1 es la versión citada."), "{reply}");
    assert!(reply.contains("publicación: 2026-12-01; consulta: 2027-01-02"), "{reply}");
    assert!(reply.contains("https://nodejs.org/en/blog/release/"), "{reply}");
    assert_eq!(calls.lock().unwrap().as_slice(), [QUERY]);
}

#[test]
fn web_research_intent_cannot_carry_data_or_turn_voice_into_a_proposal() {
    let invalid = r#"{"calls":[{"tool":"web_research_intent","args":{"query":"model-only-marker"}}]}"#;
    for (intent, voice) in [(invalid, false), (INTENT, true)] {
        let r = rig(&[intent, r#"{"say":"No se consultó."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let before = r.memory.audit_list(100).len();
        let reply = r.aether.say_with(ASK, voice).unwrap().reply;
        assert!(reply.contains("No se consultó."), "{reply}");
        assert!(!reply.contains("model-only-marker"));
        assert!(r.aether.question_expires().is_none());
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(r.memory.audit_list(100).len(), before);
        let prompts = r.prompts();
        assert!(prompts.iter().all(|p| !p.contains("model-only-marker")));
        assert_eq!(prompts[0].contains(research::INTENT_CATALOGUE), !voice);
        assert!(prompts[1..].iter().all(|p| !p.contains(research::INTENT_CATALOGUE)));
    }
}

#[test]
fn web_research_intent_will_not_resolve_a_deictic_topic_or_promote_local_results() {
    for (request, script) in [
        ("¿Puedes averiguar más sobre esto?", vec![INTENT]),
        (ASK, vec![r#"{"calls":[{"tool":"read_file","args":{"path":"notes.md"}}]}"#, INTENT, r#"{"say":"No se consultó."}"#]),
    ] {
        let r = rig(&script, none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let before = r.memory.audit_list(100).len();
        let reply = r.aether.say(request).unwrap().reply;
        if script.len() == 1 { assert!(reply.contains("tema público"), "{reply}"); }
        else { assert!(reply.contains("No se consultó."), "{reply}"); }
        assert!(r.aether.question_expires().is_none());
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(r.memory.audit_list(100).iter().filter(|a| a.action_kind == "web_search").count(), 0);
        assert!(r.memory.audit_list(100).len() >= before);
    }
}
