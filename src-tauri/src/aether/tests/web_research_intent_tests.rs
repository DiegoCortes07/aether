use super::*;

const REFUSED: &str = "No se consultó.

No se ejecutó: web_research_intent — la búsqueda solo se propone desde una petición escrita de investigación pública, con un tema de ese mismo mensaje.";
const ASK: &str = "¿Qué cambió en Node.js?";
const QUERY: &str = "Qué cambió en Node.js";
const INTENT: &str = r#"{"calls":[{"tool":"web_research_intent","args":{}}]}"#;
const EVIDENCE: &str = r#"{"evidence":[{"title":"Node.js releases","url":"https://nodejs.org/en/blog/release/","source_passage":"The Node.js 24.2.1 release.","publication_date":"2026-12-01T14:05:22+01:00","retrieval_date":"2027-01-02T09:00:00Z"}]}"#;

#[test]
fn web_research_radar_model_suggestion_is_an_exact_slice_of_the_current_public_topic() {
    let r = rig(&[r#"{"calls":[{"tool":"web_research_intent","args":{"query":"Node.js"}}]}"#], none());
    let calls = web_research_tests::fake(&r, Ok(r#"{"evidence":[]}"#));
    let before = r.memory.audit_list(100).len();
    let proposed = r.aether.say(ASK).unwrap().reply;
    assert!(proposed.contains("«Node.js»") && proposed.contains("https://api.tavily.com/search"), "{proposed}");
    assert!(r.events.lock().unwrap().iter().any(|event| matches!(event,
        AetherEvent::Confirm { parts, .. } if parts.iter().any(|p| p.kind == PartKind::Data && p.text == "Node.js"))));
    assert_eq!(r.memory.audit_list(100).len(), before);
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(r.aether.say("sí").unwrap().reply, web_research_tests::EMPTY);
    assert_eq!(calls.lock().unwrap().as_slice(), ["Node.js"]);
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn web_research_radar_model_cannot_carve_public_slice_out_of_local_config_request() {
    for (request, diagnostic) in [
        ("¿Qué cambió en Node.js y qué dice el fichero de configuración?", "Contiene datos locales o no aptos para enviar; quítalos o edítalos."),
        ("¿Qué cambió en Node.js y qué contiene C:\\demo\\settings.toml?", "Contiene una ruta local; quítala o edítala."),
    ] {
        let r = rig(&[r#"{"calls":[{"tool":"web_research_intent","args":{"query":"Node.js"}}]}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let before = r.memory.audit_list(100).len();
        assert_eq!(r.aether.say(request).unwrap().reply, format!("La consulta sería: «[oculta]». {diagnostic}"));
        assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty());
        assert_eq!(r.memory.audit_list(100).len(), before);
        assert!(!r.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Confirm { .. })));
    }
}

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
fn web_research_local_and_mixed_requests_never_open_an_egress_proposal() {
    for request in [
        "Investiga por qué fallan nuestras pruebas",
        "Investiga sobre Node.js y luego revisa nuestras pruebas",
        "Research why our tests fail",
        "¿Puedes averiguar qué cambió en Node.js? Then check the tests.",
        "¿Puedes averiguar qué cambió en Node.js y luego revisar las pruebas?",
        "¿Puedes averiguar por qué fallan tus pruebas?",
    ] {
        for script in [r#"{"say":"Seguimos en el chat local."}"#, INTENT] {
            let r = rig(&[script], none());
            let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
            let before = r.memory.audit_list(100).len();
            let reply = r.aether.say(request).unwrap().reply;
            assert!(!r.prompts().is_empty(), "hijacked ordinary chat: {request}: {reply}");
            assert!(r.aether.question_expires().is_none(), "{request}: {reply}");
            assert!(reply.contains("chat local") || reply.contains("Contiene datos locales"), "{request}: {reply}");
            assert!(!r.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Confirm { .. })));
            assert!(calls.lock().unwrap().is_empty());
            assert_eq!(r.memory.audit_list(100).len(), before);
        }
    }
}

#[test]
fn web_research_intent_for_a_clean_topic_can_be_denied_without_transport() {
    let r = rig(&[INTENT], none());
    let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
    let before = r.memory.audit_list(100).len();
    assert!(r.aether.say(ASK).unwrap().reply.contains(&format!("«{QUERY}»")));
    assert_eq!(r.prompts().len(), 1);
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.aether.question_expires().is_none());
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(r.memory.audit_list(100).len(), before);
}

#[test]
fn web_research_intent_cannot_carry_data_or_turn_voice_into_a_proposal() {
    let invalid = r#"{"calls":[{"tool":"web_research_intent","args":{"query":"model-only-marker"}}]}"#;
    for (intent, voice) in [(invalid, false), (INTENT, true)] {
        let r = rig(&[intent, r#"{"say":"No se consultó."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let before = r.memory.audit_list(100).len();
        let reply = r.aether.say_with(ASK, voice).unwrap().reply;
        assert_eq!(reply, if voice { REFUSED } else { "No hay un tema público para buscar. Indica qué quieres investigar." });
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
fn web_research_radar_model_cannot_use_history_or_extra_arguments() {
    for (args, diagnostic) in [
        (r#"{"query":"synthetic-history-marker"}"#, "No hay un tema público para buscar. Indica qué quieres investigar."),
        (r#"{"query":"Node.js","extra":"synthetic-model-marker"}"#, REFUSED),
        (r#"{"query":123}"#, REFUSED),
    ] {
        let intent = format!(r#"{{"calls":[{{"tool":"web_research_intent","args":{args}}}]}}"#);
        let r = rig(&[r#"{"say":"Anotado."}"#, &intent, r#"{"say":"No se consultó."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let before = r.memory.audit_list(100).len();
        assert_eq!(r.aether.say("Recuerda el dato synthetic-history-marker").unwrap().reply, "Anotado.");
        assert_eq!(r.aether.say(ASK).unwrap().reply, diagnostic);
        assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty());
        assert!(!r.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Confirm { .. })));
        assert_eq!(r.memory.audit_list(100).len(), before);
    }
}

#[test]
fn web_research_intent_will_not_resolve_a_deictic_topic_or_promote_local_results() {
    for (request, script) in [
        ("¿Puedes averiguar más sobre esto?", vec![]),
        ("¿Qué cambió en esto?", vec![INTENT]),
        (ASK, vec![r#"{"calls":[{"tool":"read_file","args":{"path":"notes.md"}}]}"#, INTENT, r#"{"say":"No se consultó."}"#]),
    ] {
        let r = rig(&script, none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let before = r.memory.audit_list(100).len();
        let reply = r.aether.say(request).unwrap().reply;
        if script.len() <= 1 {
            assert_eq!(reply, "No hay un tema público para buscar. Indica qué quieres investigar.");
            assert_eq!(r.prompts().len(), script.len());
        } else {
            assert!(reply.contains("No se consultó."), "{reply}");
        }
        assert!(r.aether.question_expires().is_none());
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(r.memory.audit_list(100).iter().filter(|a| a.action_kind == "web_search").count(), 0);
        assert!(r.memory.audit_list(100).len() >= before);
    }
}
