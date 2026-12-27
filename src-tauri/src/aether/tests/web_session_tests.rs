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
fn weak_native_sources_offer_a_choice_without_resending_the_question() {
    use crate::web_research::{native_evidence, NativeSearch};
    let question = "¿Qué se sabe de la Hackmas de fly.io?";
    let r = rig(&[r#"{"say":"El evento de Sprites."}"#], none());
    let unrelated = native_evidence("No pude confirmar el evento.", vec![
        ("Blog".into(), "https://fly.io/articles/".into()),
        ("Hack-mas".into(), "https://community.fly.io/t/123".into()),
    ], None).unwrap();
    let primary = fake(&r, Ok(unrelated));
    let direct = native_evidence("El evento de Sprites.", vec![
        ("Hack-mas".into(), "https://fly.io/events/".into()),
    ], None).unwrap();
    let retried = Arc::new(Mutex::new(Vec::new()));
    let (calls, answer) = (retried.clone(), direct.clone());
    *r.aether.test_web_fallback.lock().unwrap() = Some(NativeSearch::new(
        "Exa", "Exa MCP", move |query, _| {
            calls.lock().unwrap().push(query.to_owned());
            Ok(answer.clone())
        },
    ));
    let preview = r.aether.say(question).unwrap().reply;
    assert!(preview.contains("Claude Code") && primary.lock().unwrap().is_empty());
    let first = r.aether.say("Buscar en internet").unwrap().reply;
    assert!(first.contains("Fuentes de Claude Code") && first.contains("https://fly.io/articles/"));
    assert!(first.contains("Exa") && first.contains("«Cambiar de proveedor»"), "{first}");
    assert!(r.aether.web_decision().contains("contrastar"));
    assert_eq!(r.aether.say("muéstrame lo que encontraste").unwrap().reply, first);
    assert!(retried.lock().unwrap().is_empty());
    let second = r.aether.say("Cambiar de proveedor").unwrap().reply;
    assert!(second.contains("Fuentes de Exa") && second.contains("https://fly.io/events/"), "{second}");
    assert_eq!(*primary.lock().unwrap(), [question]);
    assert_eq!(*retried.lock().unwrap(), [question]);

    let matched = fake(&r, Ok(direct));
    assert!(r.aether.say(question).unwrap().reply.contains("¿Buscar en internet"));
    let third = r.aether.say("Buscar en internet").unwrap().reply;
    assert!(third.contains("Fuentes de Claude Code") && !third.contains("«Cambiar de proveedor»"), "{third}");
    assert_eq!(*matched.lock().unwrap(), [question]);
}

#[test]
fn an_official_page_can_still_leave_the_requested_detail_unanswered() {
    let query = "proyectos de participantes en la hackmas de fly.io";
    let r = rig(&[], none());
    let partial = crate::web_research::native_evidence(
        "⚠ El resultado explica las bases del evento, no los proyectos presentados.",
        vec![("Hack-mas".into(), "https://fly.io/hackmas/".into())], None,
    ).unwrap();
    let calls = fake(&r, Ok(partial));
    assert!(r.aether.say(query).unwrap().reply.contains("¿Buscar en internet"));
    let reply = r.aether.say("Buscar en internet").unwrap().reply;
    assert!(reply.contains("https://fly.io/hackmas/") && reply.contains("no los proyectos"));
    assert!(reply.contains("Exa") && reply.contains("«Cambiar de proveedor»"), "{reply}");
    assert_eq!(*calls.lock().unwrap(), [query]);
    assert_eq!(r.memory.audit_list(10).iter().filter(|a| a.action_kind == "web_search").count(), 1);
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

#[test]
fn asking_again_goes_to_the_engine_that_searched_not_to_the_one_selected_since() {
    let r = rig(&[], none());
    let quoted = "busca en internet las bases de la hackaton \"hackmas\" de fly.io";
    let claude = fake(&r, Ok(sample()));
    r.aether.say(quoted).unwrap();
    // The user picks another engine: a retry or a variant is still the same search. Only an explicit change moves it.
    let codex = super::web_research_tests::provider(&r, Ok(sample()));
    r.aether.assistant.set_openai(codex.clone());
    r.aether.assistant.set_engine("openai", false, 1).unwrap();
    for (again, sent) in [("Reintentar búsqueda", quoted.to_owned()), ("Buscar en internet", quoted.to_owned()), ("sin comillas", quoted.replace('"', ""))] {
        let before = claude.lock().unwrap().len();
        r.aether.say(again).unwrap();
        assert_eq!(claude.lock().unwrap()[before..], [sent], "{again}");
        assert!(codex.calls.lock().unwrap().is_empty(), "{again} changed the provider in silence");
    }
    // A new question is asked to the engine selected now.
    let other = "Busca en internet fuentes públicas sobre volcanes";
    r.aether.say(other).unwrap();
    assert_eq!(*codex.calls.lock().unwrap(), [other]);
}

#[test]
fn an_accepted_offer_and_its_retry_keep_the_engine_that_made_the_offer() {
    let r = rig(&[], none());
    let question = "¿Qué se sabe de la Hackmas de fly.io?";
    let claude = fake(&r, Ok(sample()));
    assert!(r.aether.say(question).unwrap().reply.contains("Claude Code"));
    let codex = super::web_research_tests::provider(&r, Ok(sample()));
    r.aether.assistant.set_openai(codex.clone());
    r.aether.assistant.set_engine("openai", false, 1).unwrap();
    for (step, count) in [("Buscar en internet", 1), ("Reintentar búsqueda", 2)] {
        r.aether.say(step).unwrap();
        assert_eq!(*claude.lock().unwrap(), vec![question; count], "{step}");
    }
    assert!(codex.calls.lock().unwrap().is_empty());
}
