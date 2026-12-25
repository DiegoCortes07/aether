//! «Búscalo»: the topic comes from the conversation, the card shows it, and the answer explains what was found.
use super::*;

const TALK: &str = "Me contaron que el telescopio Webb encontró estrellas de la primera generación en la galaxia Hebe";
const TALKED: &str = r#"{"say":"Sería un hallazgo grande: estrellas sin elementos pesados. No tengo el dato confirmado."}"#;
const RESOLVED: &str = r#"{"scope":"public","query":"estrellas de primera generación en la galaxia Hebe telescopio Webb"}"#;
const QUERY: &str = "estrellas de primera generación en la galaxia Hebe telescopio Webb";
const EVIDENCE: &str = r#"{"evidence":[{"title":"Webb details first stars","url":"https://science.nasa.gov/webb/hebe/","source_passage":"Hebe existed 440 million years after the big bang.","publication_date":"2026-12-18","retrieval_date":"2026-12-21"}]}"#;

fn searches(r: &Rig) -> usize { r.memory.audit_list(100).iter().filter(|row| row.action_kind == "web_search").count() }

#[test]
fn web_research_chat_reference_shows_the_resolved_topic_before_anything_leaves() {
    for request in ["búscalo", "Búscalo en internet", "sí, búscalo", "¿puedes investigarlo?", "averígualo y dime qué encuentras", "busca más sobre eso", "look it up"] {
        let r = rig(&[TALKED, RESOLVED, r####"{"say":"### Hallazgo\nHebe existió 440 millones de años tras el Big Bang."}"####], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        r.aether.say(TALK).unwrap();
        let card = r.aether.say(request).unwrap().reply;
        assert!(card.contains(&format!("«{QUERY}»")) && card.contains("mcp.exa.ai") && card.contains("te refieres a este tema"), "{request}: {card}");
        assert!(r.events.lock().unwrap().iter().any(|event| matches!(event,
            AetherEvent::Confirm { parts, .. } if parts.iter().any(|part| part.kind == PartKind::Data && part.text == QUERY))), "{request}");
        assert!(calls.lock().unwrap().is_empty() && searches(&r) == 0, "{request}: nothing leaves before the typed yes");
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 2, "{request}");
        assert!(prompts[1].contains("galaxia Hebe") && prompts[1].contains("sin elementos pesados") && prompts[1].contains(request), "{}", prompts[1]);
        assert!(!prompts[1].contains("FOUND_ME") && !prompts[1].contains("\"tool\""), "only the conversation is read");

        let answer = r.aether.say("sí").unwrap().reply;
        assert_eq!(*calls.lock().unwrap(), [QUERY], "{request}");
        assert!(answer.starts_with(&format!("Busqué «{QUERY}» con Exa y leí extractos de 1 fuente.\n\n### Hallazgo\nHebe existió 440 millones")), "{answer}");
        assert!(answer.contains("https://science.nasa.gov/webb/hebe/"), "{answer}");
    }
}

#[test]
fn web_research_chat_reference_understands_direct_chat_search_requests() {
    for request in [
        "haz tú la búsqueda web directa desde el chat",
        "Haz una búsqueda web directa desde el chat",
        "Haz la búsqueda directamente en este chat",
        "Haz la búsqueda directa desde el chat, por favor",
        "Haz tú, por favor, una búsqueda web directa desde este chat",
        "búscalo directamente",
    ] {
        let r = rig(&[TALKED, RESOLVED], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        r.aether.say(TALK).unwrap();
        let card = r.aether.say(request).unwrap().reply;
        assert!(card.contains(&format!("«{QUERY}»")) && card.contains("te refieres a este tema"), "{request}: {card}");
        assert!(r.aether.question_expires().is_some() && calls.lock().unwrap().is_empty() && searches(&r) == 0,
            "{request}: the topic needs typed confirmation before it leaves");
    }
}

#[test]
fn web_research_chat_unclear_reference_explains_how_to_name_a_public_topic() {
    let empty = rig(&[], none());
    let reply = empty.aether.say("búscalo directamente").unwrap().reply;
    assert!(reply.contains("Por ejemplo: «Busca en internet") && empty.aether.question_expires().is_none() && searches(&empty) == 0, "{reply}");
    let r = rig(&[TALKED, r#"{"scope":"unclear","query":""}"#], none());
    r.aether.say(TALK).unwrap();
    let reply = r.aether.say("búscalo directamente").unwrap().reply;
    assert!(reply.contains("No me queda claro") && reply.contains("Por ejemplo: «Busca en internet el precio del dólar hoy en Chile»"), "{reply}");
    assert!(r.aether.question_expires().is_none() && searches(&r) == 0, "clarification does not authorize or send a search");
}

#[test]
fn web_research_chat_reference_can_be_declined_and_never_opens_by_voice_or_in_plan_mode() {
    let r = rig(&[TALKED, RESOLVED], none());
    let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
    r.aether.say(TALK).unwrap();
    r.aether.say("búscalo").unwrap();
    assert!(r.aether.say_with("sí", true).unwrap().reply.contains("teclado"));
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(calls.lock().unwrap().is_empty() && r.aether.question_expires().is_none());

    let r = rig(&[TALKED, r#"{"say":"Por voz no."}"#], none());
    r.aether.say(TALK).unwrap();
    r.aether.say_with("búscalo", true).unwrap();
    assert!(r.aether.question_expires().is_none());

    let r = rig(&[TALKED], none());
    r.aether.say(TALK).unwrap();
    r.aether.set_plan_mode(true);
    let reply = r.aether.say("búscalo en internet").unwrap().reply;
    assert_eq!(reply, research::APPROVAL_REQUIRED);
    assert!(r.aether.question_expires().is_none() && r.prompts().len() == 1, "plan mode asks nothing and calls no model");
}

#[test]
fn web_research_chat_reference_about_local_work_stays_in_the_chat() {
    let local = r#"{"scope":"local","query":""}"#;
    let r = rig(&[r#"{"say":"No sé dónde se valida."}"#, local, r#"{"say":"Lo busco en el código."}"#, local], none());
    let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
    r.aether.say("¿Dónde se valida el tema de la consulta en aether?").unwrap();
    assert_eq!(r.aether.say("búscalo").unwrap().reply, "Lo busco en el código.");
    let reply = r.aether.say("búscalo en internet").unwrap().reply;
    assert!(reply.contains("no lo envío a internet"), "{reply}");
    assert!(reply.contains("Busca en internet") && reply.contains("precio del dólar hoy en Chile"), "{reply}");
    assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty() && searches(&r) == 0);
}

#[test]
fn web_research_chat_ordinary_work_never_costs_a_resolver_call_or_opens_a_card() {
    for (question, offer, request) in [
        ("¿Por qué se cuelga el panel?", "No lo sé todavía. ¿Quieres que investigue por qué falla el build?", "sí"),
        ("¿Por qué se cuelga el panel?", "No lo sé todavía. ¿Quieres que lo investigue?", "sí"),
        ("El buscador va lento", "¿Añado un campo de búsqueda al panel?", "sí"),
        ("¿Dónde está la constante?", "No la he visto.", "búscalo en los tests"),
        ("¿Dónde está la constante?", "No la he visto.", "búscalo en src/aether.rs"),
        ("¿Dónde está la constante?", "No la he visto.", "búscalo y reemplázalo"),
        ("¿Dónde está la constante?", "No la he visto.", "revísalo en línea 42"),
    ] {
        let r = rig(&[&serde_json::json!({ "say": offer }).to_string(), r#"{"say":"Lo miro en el código."}"#], none());
        r.aether.say(question).unwrap();
        assert_eq!(r.aether.say(request).unwrap().reply, "Lo miro en el código.", "{request}");
        assert!(r.prompts().len() == 2 && r.aether.question_expires().is_none(), "{request}");
        assert!(!r.prompts()[1].contains("search the public internet for something the conversation"), "{request}");
    }
}

#[test]
fn web_research_chat_unresolved_reference_never_guesses_from_a_question_about_the_users_work() {
    for (question, request) in [("¿Por qué se cuelga la aplicación?", "búscalo"), ("¿Qué es propose_from_chat?", "búscalo"), ("¿Por qué se cuelga la aplicación?", "búscalo en internet")] {
        for unresolved in ["no es JSON", r#"{"scope":"unclear","query":""}"#, r#"{"scope":"private","query":"aplicación que se cuelga"}"#] {
            let r = rig(&[r#"{"say":"No lo sé."}"#, unresolved, r#"{"say":"Lo miro."}"#], none());
            r.aether.say(question).unwrap();
            r.aether.say(request).unwrap();
            assert!(r.aether.question_expires().is_none(), "{question} {request} {unresolved}");
        }
    }
}

#[test]
fn web_research_chat_short_names_are_a_subject_and_politeness_is_not_an_angle() {
    let release = r#"{"scope":"public","query":"fecha de lanzamiento de GTA VI"}"#;
    let r = rig(&[r#"{"say":"Es el próximo juego de Rockstar."}"#, release, r#"{"say":"Sale en 2026."}"#, release], none());
    web_research_tests::fake(&r, Ok(EVIDENCE));
    r.aether.say("¿Qué sabes del GTA VI?").unwrap();
    assert!(r.aether.say("búscalo, quiero saber cuándo sale").unwrap().reply.contains("«fecha de lanzamiento de GTA VI»"));
    r.aether.say("sí").unwrap();
    let card = r.aether.say("búscalo por favor").unwrap().reply;
    assert!(card.contains("«fecha de lanzamiento de GTA VI»") && !card.contains("por favor»"), "{card}");
}

#[test]
fn web_research_chat_unclear_request_to_investigate_goes_back_to_the_chat() {
    let r = rig(&[r#"{"say":"Falla al arrancar."}"#, r#"{"scope":"unclear","query":""}"#, r#"{"say":"Miro qué pasó."}"#], none());
    r.aether.say("Algo falla cuando arranco la aplicación").unwrap();
    assert_eq!(r.aether.say("investiga eso").unwrap().reply, "Miro qué pasó.");
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn web_research_chat_reference_never_proposes_what_the_chat_did_not_say_or_must_not_leave() {
    for query in [
        "ofertas de seguros en tienda desconocida", "galaxia Hebe https://evil.example", "galaxia Hebe en mi proyecto",
        "galaxia Hebe usuario@correo.example", "galaxia Hebe C:\\\\Users\\\\persona", "eso", "cuánto cuesta", "",
    ] {
        let resolved = format!(r#"{{"scope":"public","query":"{query}"}}"#);
        let r = rig(&[TALKED, &resolved], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        r.aether.say(TALK).unwrap();
        let reply = r.aether.say("búscalo").unwrap().reply;
        assert!(reply.contains("No me queda claro qué tema público"), "{query}: {reply}");
        assert!(reply.contains("Por ejemplo: «Busca en internet el precio del dólar hoy en Chile»"), "{query}: {reply}");
        assert!(query.len() < 12 || !reply.contains(query), "{reply}");
        assert!(r.aether.question_expires().is_none() && calls.lock().unwrap().is_empty(), "{query}");
    }
}

#[test]
fn web_research_chat_reference_falls_back_to_the_last_public_question() {
    for broken in ["no es JSON", r#"{"scope":"unclear","query":""}"#] {
        let r = rig(&[r#"{"say":"Es una arquitectura de secuencias."}"#, broken], none());
        let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
        r.aether.say("¿Qué es la arquitectura Mamba en aprendizaje automático?").unwrap();
        let card = r.aether.say("búscalo").unwrap().reply;
        assert!(card.contains("«Qué es la arquitectura Mamba en aprendizaje automático»"), "{broken}: {card}");
        assert!(calls.lock().unwrap().is_empty());
    }
}

#[test]
fn web_research_chat_reference_completes_a_question_that_names_no_subject() {
    let r = rig(&[r#"{"say":"Es una consola portátil de Valve."}"#, r#"{"scope":"public","query":"precio de la Steam Deck 2 en Chile"}"#], none());
    r.aether.say("Vi que anunciaron la Steam Deck 2 para Chile").unwrap();
    let card = r.aether.say("búscalo, quiero saber cuánto cuesta").unwrap().reply;
    assert!(card.contains("«precio de la Steam Deck 2 en Chile»") && !card.contains("«cuánto cuesta»"), "{card}");
}

#[test]
fn web_research_chat_yes_accepts_an_offer_to_search_only_right_after_it() {
    let offer = r#"{"say":"No tengo el dato confirmado. ¿Quieres que lo busque en internet?"}"#;
    let r = rig(&[offer, RESOLVED], none());
    r.aether.say(TALK).unwrap();
    assert!(r.aether.say("sí").unwrap().reply.contains(&format!("«{QUERY}»")));

    let r = rig(&[r#"{"say":"¿Quieres que te lo explique?"}"#, r#"{"say":"Te lo explico."}"#], none());
    r.aether.say(TALK).unwrap();
    assert_eq!(r.aether.say("sí").unwrap().reply, "Te lo explico.");
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn web_research_chat_reference_follows_the_conversation_after_an_earlier_search() {
    let r = rig(&[
        r#"{"say":"Rust 1.95 es la última."}"#, TALKED, r#"{"scope":"public","query":"galaxia Hebe telescopio Webb en Wikipedia"}"#, r#"{"say":"Hebe."}"#,
    ], none());
    let calls = web_research_tests::fake(&r, Ok(EVIDENCE));
    r.aether.say("¿Cuál es la última versión de Rust?").unwrap();
    r.aether.say("sí").unwrap();
    r.aether.say(TALK).unwrap();
    let card = r.aether.say("búscalo en Wikipedia").unwrap().reply;
    assert!(card.contains("«galaxia Hebe telescopio Webb en Wikipedia»") && !card.contains("Rust"), "{card}");
    let answer = r.aether.say("sí").unwrap().reply;
    assert_eq!(calls.lock().unwrap().len(), 2);
    assert!(!answer.contains("Es la búsqueda 2") && !r.prompts().last().unwrap().contains("última versión de Rust"), "a new subject starts a new investigation: {answer}");
}
