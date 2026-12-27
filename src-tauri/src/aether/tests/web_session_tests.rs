use super::*;
use super::web_research_tests::{fake, sample, REQUEST};

#[test]
fn a_public_subject_and_a_question_are_not_lost_to_the_text_filter() {
    for text in [
        "busca en internet proyectos de participantes sobre la hackaton de Hackmas fly.io",
        "proyectos de participantes en la hackmas de fly.io",
        "¿Qué se sabe de la Hackmas de fly.io?",
    ] {
        let r = rig(&[], none());
        let sent = fake(&r, Ok(sample()));
        let mut reply = r.aether.say(text).unwrap().reply;
        if reply.contains("¿Buscar en internet") {
            assert!(sent.lock().unwrap().is_empty());
            reply = r.aether.say("Buscar en internet").unwrap().reply;
        }
        assert_eq!(*sent.lock().unwrap(), [text]);
        assert!(reply.contains("https://science.nasa.gov/eclipses/"), "{reply}");
    }
}

#[test]
fn an_envelope_can_propose_a_literal_question_in_any_language_but_cannot_consent() {
    let question = "Quels projets ont participé ? Je voudrais les sources.";
    let call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":question}}]}).to_string();
    let r = rig(&[&call, r#"{"say":"En attente."}"#], none());
    let sent = fake(&r, Ok(sample()));
    let reply = r.aether.say(question).unwrap().reply;
    assert!(reply.contains("Buscar en internet") && reply.contains(question), "{reply}");
    assert!(sent.lock().unwrap().is_empty());
    assert!(r.aether.say("Buscar en internet").unwrap().reply.contains("NASA"));
    assert_eq!(*sent.lock().unwrap(), [question]);
}

#[test]
fn show_reuses_evidence_and_unquoting_creates_a_variant_not_a_literal_search() {
    let r = rig(&[], none());
    let sent = fake(&r, Ok(sample()));
    let request = "busca las bases de la hackaton \"hackmas\" de fly.io";
    let first = r.aether.say(request).unwrap().reply;
    assert!(first.contains("NASA"), "{first}");
    assert_eq!(r.aether.say("muéstrame lo que encontraste").unwrap().reply, first);
    assert_eq!(sent.lock().unwrap().len(), 1);
    r.aether.say("quita las comillas y busca otra vez").unwrap();
    assert_eq!(*sent.lock().unwrap(), [request.to_owned(), request.replace('"', "")]);
    r.aether.forget();
    let reply = r.aether.say("muéstrame lo que encontraste").unwrap().reply;
    assert!(!reply.contains("NASA"));
    assert_eq!(sent.lock().unwrap().len(), 2);
}

#[test]
fn show_after_a_failed_new_question_never_replays_the_previous_answer() {
    let r = rig(&[], none());
    let first = fake(&r, Ok(sample()));
    assert!(r.aether.say(REQUEST).unwrap().reply.contains("NASA"));
    let second = fake(&r, Err("private transport details"));
    let other = "Busca en internet fuentes públicas sobre volcanes";
    let failure = r.aether.say(other).unwrap().reply;
    let shown = r.aether.say("muéstrame lo que encontraste").unwrap().reply;
    assert_eq!(shown, failure);
    assert!(!shown.contains("NASA") && !shown.contains("private transport details"));
    assert_eq!(*first.lock().unwrap(), [REQUEST]);
    assert_eq!(*second.lock().unwrap(), [other]);
}

#[test]
fn followups_report_provider_changes_and_recheck_plan_before_sending() {
    let r = rig(&[r#"{"say":"Resultados de Exa."}"#], none());
    let sent = fake(&r, Ok(sample()));
    let retried = Arc::new(Mutex::new(Vec::new()));
    let calls = retried.clone();
    *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
        "Exa", "Exa MCP", move |query, _| {
            calls.lock().unwrap().push(query.to_owned());
            Ok(sample())
        },
    ));
    r.aether.say(REQUEST).unwrap();
    let reply = r.aether.say("búscalo en Exa").unwrap().reply;
    assert!(reply.contains("Exa") && reply.contains("NASA"), "{reply}");
    assert_eq!(*retried.lock().unwrap(), [REQUEST]);
    r.aether.set_plan_mode(true);
    let blocked = r.aether.say("Reintentar búsqueda").unwrap().reply;
    assert!(blocked.contains("modo plan"), "{blocked}");
    assert_eq!(*sent.lock().unwrap(), [REQUEST]);
    assert_eq!(retried.lock().unwrap().len(), 1);
}

#[test]
fn fetch_requires_the_exact_public_url_and_a_user_decision_before_dns() {
    let url = "https://fly.io/hackmas/";
    let call = serde_json::json!({"calls":[{"tool":"web_fetch","args":{"url":url}}]}).to_string();
    let r = rig(&[&call, r#"{"say":"Falta permiso."}"#], none());
    let sent = fake(&r, Ok(sample()));
    let reply = r.aether.say("Lee la página https://fly.io/hackmas/").unwrap().reply;
    assert!(reply.contains(url) && reply.contains("Buscar en internet"), "{reply}");
    assert!(sent.lock().unwrap().is_empty());
    assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "web_fetch"));
}
