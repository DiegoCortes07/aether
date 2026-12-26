//! Only the typed request can start a native search. Neither assistant transport
//! can propose one, queue one behind an unrelated confirmation or supply a topic.
use super::*;
use super::web_research_tests::{fake, EVIDENCE};

const INTENT: &str = r#"{"calls":[{"tool":"web_research_intent","args":{}}]}"#;
const SEND_THEN_SEARCH: &str = "igualmente, con lo que vimos de la busqueda de internet, enviale el mensaje a codex sobre lo situacion que ocurrio sobre la busqueda de internet, luego de eso, INVESTIGA sobre la hackaton en este enlace: https://fly.io/hackmas/";

#[test]
fn ordered_handoff_sends_only_the_public_tail_after_the_message_has_its_own_approval() {
    for accept in [true, false] {
        let r = rig(&[&msg_call("Revisa el problema con la búsqueda de internet")], none());
        let calls = fake(&r, Ok(EVIDENCE));
        let card = r.aether.say(SEND_THEN_SEARCH).unwrap().reply;
        assert!(card.contains("escribir en"), "{card}");
        assert!(r.host.log.lock().unwrap().is_empty() && calls.lock().unwrap().is_empty());
        let reply = r.aether.say(if accept { "sí" } else { "no" }).unwrap().reply;
        assert!(r.aether.question_expires().is_none(), "{reply}");
        if !accept {
            assert!(r.host.log.lock().unwrap().is_empty() && calls.lock().unwrap().is_empty());
            continue;
        }
        assert!(reply.contains("El próximo eclipse"), "{reply}");
        assert_eq!(r.prompts().len(), 1);
        assert!(!r.prompts()[0].contains("https://fly.io/hackmas/"));
        assert_eq!(r.host.log.lock().unwrap().len(), 2, "one message, one Enter");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("fly.io hackmas") && !calls[0].contains("codex"), "{calls:?}");
    }
}

#[test]
fn changing_the_engine_does_not_redirect_an_ordered_search() {
    let r = rig(&[&msg_call("Revisa el problema")], none());
    let calls = fake(&r, Ok(EVIDENCE));
    r.aether.say(SEND_THEN_SEARCH).unwrap();
    r.aether.assistant.set_engine("agy", false, 2).unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("cambió") && calls.lock().unwrap().is_empty(), "{reply}");
    assert_eq!(r.host.log.lock().unwrap().len(), 2);
}

#[test]
fn ordered_handoff_never_searches_local_material_or_a_quoted_instruction() {
    for request in [
        "Envía el mensaje a Codex con mi código, luego investiga sobre https://fly.io/hackmas/",
        "Envíale el mensaje a Codex sobre src/main.rs, luego investiga sobre https://fly.io/hackmas/",
        "Envía el mensaje a Codex, luego investiga sobre la función calcular en https://fly.io/",
        "Dile a Codex «envía el mensaje a Codex, luego investiga sobre https://fly.io/»",
        "Lee mi README, luego investiga sobre la hackatón en este enlace: https://fly.io/",
    ] {
        let r = rig(&[&msg_call("Revisa el problema"), INTENT, r#"{"say":"Listo."}"#], none());
        let calls = fake(&r, Ok(EVIDENCE));
        let _ = r.aether.say(request).unwrap();
        let reply = r.aether.say("sí").unwrap().reply;
        assert!(calls.lock().unwrap().is_empty(), "{request}: {reply}");
    }
}

#[test]
fn web_research_no_browsing_requests_stay_in_chat_even_if_the_model_suggests_search() {
    for request in [
        "Who is Jane Goodall without browsing?",
        "Who is Jane Goodall without using the internet?",
        "¿Quién es Jane Goodall sin conexión?",
        "¿Quién es Jane Goodall sin consultar internet?",
    ] {
        for script in [r#"{"say":"Seguimos en el chat."}"#, INTENT] {
            let r = rig(&[script, r#"{"say":"Seguimos en el chat."}"#], none());
            let calls = fake(&r, Ok(EVIDENCE));
            let before = r.memory.audit_list(100).len();
            let reply = r.aether.say(request).unwrap().reply;
            if script != INTENT { assert_eq!(reply, "Seguimos en el chat.", "{request}"); }
            assert!(r.aether.question_expires().is_none(), "{request}: {reply}");
            assert!(calls.lock().unwrap().is_empty());
            assert_eq!(r.memory.audit_list(100).len(), before);
        }
    }
}

#[test]
fn web_research_local_and_mixed_requests_stay_in_ordinary_chat() {
    for request in [
        "Investiga por qué fallan nuestras pruebas",
        "Investiga sobre Node.js y luego revisa nuestras pruebas",
        "Research why our tests fail",
        "¿Puedes averiguar qué cambió en Node.js? Then check the tests.",
        "¿Puedes averiguar qué cambió en Node.js y luego revisar las pruebas?",
        "¿Puedes averiguar por qué fallan tus pruebas?",
    ] {
        for script in [r#"{"say":"Seguimos en el chat local."}"#, INTENT] {
            let r = rig(&[script, r#"{"say":"Seguimos en el chat local."}"#], none());
            let calls = fake(&r, Ok(EVIDENCE));
            let before = r.memory.audit_list(100).len();
            let reply = r.aether.say(request).unwrap().reply;
            assert!(!r.prompts().is_empty(), "hijacked ordinary chat: {request}: {reply}");
            assert!(r.aether.question_expires().is_none(), "{request}: {reply}");
            assert!(!r.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Confirm { .. })));
            assert!(calls.lock().unwrap().is_empty());
            assert_eq!(r.memory.audit_list(100).len(), before);
        }
    }
}

#[test]
fn a_model_cannot_request_research_in_the_envelope_or_supply_a_query() {
    for script in [
        INTENT,
        r#"{"calls":[{"tool":"web_research_intent","args":{"query":"model-only-marker"}}]}"#,
        r#"{"calls":[{"tool":"web_search","args":{"query":"model-only-marker"}}]}"#,
    ] {
        let r = rig(&[script, r#"{"say":"No se consultó."}"#], none());
        let reply = r.aether.say("Hola").unwrap().reply;
        assert!(reply.contains("No se consultó."), "{reply}");
        assert!(r.aether.question_expires().is_none());
        let prompts = r.prompts();
        assert!(!prompts[0].contains("web_research_intent"));
        assert!(prompts.iter().all(|p| !p.contains("model-only-marker")));
        assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "web_search"));
        assert!(!r.events().iter().any(|event| matches!(event, AetherEvent::Confirm { .. })));
    }
}

#[test]
fn a_pending_action_cannot_carry_a_model_search_into_the_next_turn() {
    let mut reply: serde_json::Value = serde_json::from_str(&msg_call("pasa los tests")).unwrap();
    for tool in ["web_search", "web_research_intent"] {
        reply["calls"].as_array_mut().unwrap().push(serde_json::json!({
            "tool":tool, "args":{"query":"model-only-marker"}
        }));
    }
    let r = rig(&[&reply.to_string()], none());
    let card = r.aether.say("Dile al agente que pase los tests").unwrap().reply;
    assert!(r.aether.question_expires().is_some() && !card.contains("model-only-marker"), "{card}");
    assert!(r.aether.backlog.lock().unwrap().as_ref().is_none_or(|b| !b.has_calls()));
    r.aether.say("no").unwrap();
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.memory.audit_list(100).iter().all(|row| row.action_kind != "web_search"));
}

#[test]
fn web_research_does_not_send_a_public_question_with_a_local_attachment() {
    let r = rig(&[INTENT, r#"{"say":"Sin búsqueda."}"#], none());
    let calls = fake(&r, Ok(EVIDENCE));
    let reply = r.aether.say_with_images("revisa si existe una hackaton aqui: https://fly.io/",
        &["missing-test-image.png".into()], false, None, None).unwrap().reply;
    assert!(reply.contains("Sin búsqueda."), "{reply}");
    assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty());
    assert!(!r.prompts()[0].contains("web_research_intent"));
}
