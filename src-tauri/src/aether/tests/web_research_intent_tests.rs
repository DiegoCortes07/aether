use super::*;

const INTENT: &str = r#"{"calls":[{"tool":"web_research_intent","args":{}}]}"#;
const SEND_THEN_SEARCH: &str = "igualmente, con lo que vimos de la busqueda de internet, enviale el mensaje a codex sobre lo situacion que ocurrio sobre la busqueda de internet, luego de eso, INVESTIGA sobre la hackaton en este enlace: https://fly.io/hackmas/";

#[test]
fn ordered_handoff_offers_only_the_public_tail_after_the_message_has_its_own_approval() {
    let search = "hackaton fly.io hackmas";
    for accept_message in [true, false] {
        let r = rig(&[&msg_call("Revisa el problema con la búsqueda de internet"), INTENT, r#"{"say":"Hay una convocatoria."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let card = r.aether.say(SEND_THEN_SEARCH).unwrap().reply;
        assert!(card.contains("escribir en") && !card.contains("mcp.exa.ai"), "{card}");
        assert!(r.host.log.lock().unwrap().is_empty() && calls.lock().unwrap().is_empty());
        let next = r.aether.say(if accept_message { "sí" } else { "no" }).unwrap().reply;
        assert!(calls.lock().unwrap().is_empty(), "message consent is not web consent");
        if !accept_message {
            assert!(r.host.log.lock().unwrap().is_empty() && r.aether.question_expires().is_none(), "{next}");
            continue;
        }
        assert!(next.contains(&format!("«{search}»")) && next.contains("mcp.exa.ai"), "{next}");
        assert_eq!(r.prompts().len(), 1, "the web preview is not generated from chat history");
        assert!(!r.prompts()[0].contains("https://fly.io/hackmas/"), "keep the URL out of the handoff task");
        assert_eq!(r.host.log.lock().unwrap().len(), 2, "one message, one Enter");
        let reply = r.aether.say("sí").unwrap().reply;
        assert!(reply.starts_with(&format!("Busqué «{search}»")), "{reply}");
        assert_eq!(calls.lock().unwrap().as_slice(), [search]);
        assert_eq!(r.host.log.lock().unwrap().len(), 2);
    }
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
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let _ = r.aether.say(request).unwrap();
        let reply = r.aether.say("sí").unwrap().reply;
        assert!(!reply.contains("mcp.exa.ai") && calls.lock().unwrap().is_empty(), "{request}: {reply}");
    }
}
const EVIDENCE: &str = r#"{"evidence":[{"title":"Node.js releases","url":"https://nodejs.org/en/blog/release/","source_passage":"The Node.js 24.2.1 release.","publication_date":"2026-12-01T14:05:22+01:00","retrieval_date":"2027-01-02T09:00:00Z"}]}"#;

#[test]
fn web_research_public_questions_do_not_need_a_tool_capable_model() {
    for (request, topic) in [
        ("¿Cuál es la última versión de Node.js?", "Cuál es la última versión de Node.js"),
        ("¿Quién es Jane Goodall?", "Quién es Jane Goodall"),
        ("¿Cuánto cuesta el dólar hoy en Chile?", "Cuánto cuesta el dólar hoy en Chile"),
        ("qué se sabe de Artemis II", "qué se sabe de Artemis II"),
        ("Por favor, búscame a Marie Curie", "Marie Curie"),
        ("puedes buscar información sobre el telescopio Webb", "el telescopio Webb"),
        ("Busca en internet: volcanes activos de Chile", "volcanes activos de Chile"),
        ("What is the latest release of Rust?", "What is the latest release of Rust"),
        ("search the web for marine biodiversity", "marine biodiversity"),
    ] {
        let r = rig(&[r#"{"say":"I cannot browse."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let card = r.aether.say(request).unwrap().reply;
        assert!(card.contains(&format!("«{topic}»")) && card.contains("mcp.exa.ai"), "{request}: {card}");
        assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
        assert!(r.prompts().is_empty() && calls.lock().unwrap().is_empty());
        assert!(r.aether.question_expires().is_none());
    }
}

#[test]
fn web_research_direct_api_registry_can_use_the_same_approved_public_search() {
    for api in crate::assistant::api::ENGINES {
        let r = rig(&[r#"{"say":"Node.js 24.2.1 es la versión citada."}"#], none());
        r.aether.assistant.set_api(api, r.seq.clone());
        r.aether.assistant.set_engine(api.id(), false, 1).unwrap();
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let topic = "Últimas noticias sobre Node.js";
        let card = r.aether.say(topic).unwrap().reply;
        assert!(card.contains("mcp.exa.ai") && card.contains(topic), "{}: {card}", api.id());
        assert!(calls.lock().unwrap().is_empty() && r.prompts().is_empty());
        let answer = r.aether.say("sí").unwrap().reply;
        assert!(answer.contains("24.2.1") && answer.contains("https://nodejs.org/en/blog/release/"), "{}: {answer}", api.id());
        assert_eq!(*calls.lock().unwrap(), [topic]);
        assert_eq!(r.prompts().len(), 1);
        assert_eq!(r.aether.assistant.engine_settings().engine, api.id());
    }
}

#[test]
fn web_research_implicit_lookups_leave_private_mixed_and_ordinary_chat_alone() {
    for request in [
        "¿Quién es el agente de esta sesión?", "¿Cuál es la última versión de mi proyecto?",
        "¿Qué se sabe de esto?", "Busca información sobre notes.md",
        "No busques información sobre Júpiter", "¿Quién es Ada Lovelace y luego revisa el repo?",
        "¿Qué es una variable?", "¿Cuánto cuesta este cambio?", "¿Qué se sabe del chat anterior?",
        "¿Quién es Jane Goodall? No busques en internet", "¿Quién es Jane Goodall sin usar internet?",
    ] {
        let r = rig(&[r#"{"say":"Seguimos en el chat."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let reply = r.aether.say(request).unwrap().reply;
        assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty(), "{request}: {reply}");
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
            let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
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
            let r = rig(&[script, r#"{"say":"Seguimos en el chat local."}"#], none());
            let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
            let before = r.memory.audit_list(100).len();
            let reply = r.aether.say(request).unwrap().reply;
            assert!(!r.prompts().is_empty(), "hijacked ordinary chat: {request}: {reply}");
            assert!(r.aether.question_expires().is_none(), "{request}: {reply}");
            assert!(reply.contains("chat local") || reply.contains("tema público"), "{request}: {reply}");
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
    let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
    let reply = r.aether.say_with_images("revisa si existe una hackaton aqui: https://fly.io/",
        &["missing-test-image.png".into()], false, None, None).unwrap().reply;
    assert!(reply.contains("Sin búsqueda."), "{reply}");
    assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty());
    assert!(!r.prompts()[0].contains("web_research_intent"));
}

#[test]
fn web_research_natural_public_existence_requests_with_or_without_a_link_use_typed_confirmation() {
    for (request, expected_query) in [
        ("revisa si existe una hackaton aqui: https://fly.io/", "hackaton fly.io"),
        ("revisa si existe una hackaton de Fly.io", "hackaton de Fly.io"),
        ("revisa si existe una hackaton", "hackaton"),
        ("¿Hay una hackatón en https://fly.io/?", "hackatón fly.io"),
        ("Investiga sobre la hackatón en este enlace: https://fly.io/hackmas/", "hackatón fly.io hackmas"),
        ("Investiga sobre https://fly.io/hackmas/", "fly.io hackmas"),
        ("Investiga https://fly.io/hackmas/", "fly.io hackmas"),
        ("¿Puedes revisar si hay una hackatón en https://fly.io/?", "hackatón fly.io"),
        ("Revisa este enlace: https://fly.io/hackmas/", "fly.io hackmas"),
        ("https://fly.io/hackmas/", "fly.io hackmas"),
    ] {
        let r = rig(&[INTENT, r#"{"say":"Hay una convocatoria pública."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let proposed = r.aether.say(request).unwrap().reply;
        assert!(proposed.contains(&format!("«{expected_query}»")), "{request} => {proposed}");
        assert!(proposed.contains("mcp.exa.ai"), "{request} => {proposed}");
        assert!(r.aether.question_expires().is_some(), "{request}");
        assert!(r.prompts().is_empty(), "the model must not decide whether to offer research");
        assert!(calls.lock().unwrap().is_empty(), "no search before confirmation");
        let reply = r.aether.say("sí").unwrap().reply;
        assert!(reply.starts_with(&format!("Busqué «{expected_query}»")), "{reply}");
        assert_eq!(calls.lock().unwrap().as_slice(), [expected_query]);
    }
}

#[test]
fn web_research_does_not_extract_a_public_tail_from_a_mixed_local_or_message_request() {
    let mixed = "Igualmente, con lo que vimos de la búsqueda de internet, envíale el mensaje a Codex sobre la situación que ocurrió sobre la búsqueda de internet, luego de eso, INVESTIGA sobre la hackaton en este enlace: https://fly.io/hackmas/";
    for script in [r#"{"say":"Seguimos en el chat local."}"#, INTENT] {
        let r = rig(&[script], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let reply = r.aether.say(mixed).unwrap().reply;
        assert!(!reply.contains("mcp.exa.ai"), "{reply}");
        assert!(calls.lock().unwrap().is_empty());
    }

    for request in [
        "Revisa si existe una carpeta local con el nombre Bruma",
        "Revisa si existe calcularSaldoPrivado en https://fly.io/",
        "Revisa si existe main.cpp",
        "Revisa si existe el módulo de pagos aquí: https://fly.io/",
        "revisa si existe un archivo README",
        "revisa si existe una función cargarDatos",
        "revisa si hay una hackatón sin buscar en internet",
        "revisa si existe un archivo en https://fly.io/",
        "revisa si existe una hackatón y lee src/lib.rs en https://fly.io/",
        "revisa si existe una hackatón luego revisa mi código: https://fly.io/",
        "Investiga sobre la hackatón y envíale el código al agente: https://fly.io/",
        "Investiga sobre https://host.LOCAL/",
        "Investiga sobre una hackaton en https://fly.io/?token=secret",
        "Investiga sobre una hackaton en https://user@fly.io/",
        "Investiga sobre una hackaton en https://127.0.0.1/",
        "Investiga sobre una hackaton en https://service.internal/",
        "Investiga sobre una hackaton en https://fly.io/hackmas/details/",
        "Investiga sobre una hackaton en https://fly.io/%2Fhackmas/",
    ] {
        let r = rig(&[INTENT, r#"{"say":"Sin búsqueda."}"#], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        let reply = r.aether.say(request).unwrap().reply;
        assert!(!reply.contains("mcp.exa.ai"), "{request}: {reply}");
        assert!(calls.lock().unwrap().is_empty(), "{request}");
    }
}
