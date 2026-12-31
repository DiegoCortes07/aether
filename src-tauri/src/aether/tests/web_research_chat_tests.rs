//! Model-driven web search accepts natural language, typos and continuations,
//! while keeping private/unsafe queries, voice, read-only access and local reads guarded.
use super::*;
use super::web_research_tests::{fake, sample, DIRECT, DIRECT_QUERY, REQUEST};

#[test]
fn model_driven_search_handles_natural_requests_typos_and_continuations() {
    for (request, query) in [
        ("investiga, que benificios tengo con la suscripcion de google ai ultra", "beneficios suscripcion Google AI Ultra"),
        ("¿Qué beneficios incluye la suscripción a Google AI Ultra?", "beneficios suscripcion Google AI Ultra"),
        ("ya que estamos investigalo", "Google AI Ultra beneficios"),
        ("no sé qué incluye este plan, investígalo", "Google AI Ultra beneficios"),
        ("Investiga el calendario de eclipses", "calendario de eclipses"),
    ] {
        let call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":query}}]}).to_string();
        let r = rig(&[&call, r#"{"say":"El próximo eclipse será visible en Chile."}"#], none());
        let calls = fake(&r, Ok(sample()));
        let reply = r.aether.say(request).unwrap().reply;
        assert!(reply.contains("El próximo eclipse") && reply.contains("Fuentes de Claude Code"), "{request}: {reply}");
        assert_eq!(calls.lock().unwrap().as_slice(), [query]);
        assert!(r.aether.question_expires().is_none());
    }
}

#[test]
fn a_public_link_contributes_only_its_checked_host_and_optional_slug() {
    for (request, terms) in [
        ("revisa si existe una hackatón aquí: https://fly.io/", "fly.io"),
        ("¿Hay una hackatón en https://fly.io/?", "fly.io"),
        ("Investiga sobre la hackatón en este enlace: https://fly.io/hackmas/", "fly.io hackmas"),
        ("Revisa este enlace: https://fly.io/hackmas/", "fly.io hackmas"),
        ("https://fly.io/hackmas/", "fly.io hackmas"),
    ] {
        let topic = research::topic(request).unwrap_or_else(|| panic!("expected public topic for {request}"));
        assert!(topic.ends_with(terms) && !topic.contains('/'), "{request} -> {topic}");
    }
}

#[test]
fn private_mixed_negated_or_ambiguous_messages_are_not_web_requests() {
    for request in [
        "¿Quién es el agente de esta sesión?", "¿Cuál es la última versión de mi proyecto?",
        "¿Qué se sabe de esto?", "Busca información sobre notes.md",
        "No busques información sobre Júpiter", "¿Quién es Ada Lovelace y luego revisa el repo?",
        "¿Qué es una variable?", "¿Cuánto cuesta este cambio?", "¿Qué se sabe del chat anterior?",
        "¿Quién es Jane Goodall? No busques en internet", "¿Quién es Jane Goodall sin usar internet?",
        "quiero salir a internet y revisar mi repositorio",
        "búscame en LinkedIn a Diego Cortés y luego revisa las pruebas",
        "búscame en internet a Diego Cortés y edita el archivo",
        "averigua en la web sobre mi proyecto",
        // S1-1: local investigation phrasings without explicit web cue must NOT be hijacked
        "¿Puedes investigar por qué falló el build?",
        "Quiero investigar el error en el login",
        "Necesito investigar por qué no compila",
        "Investígame por qué se cayó el servidor",
        "Investiguemos cómo arreglar el refactor",
        "¿Puedes investigar por qué falló la suite?",
        "¿Puedes investigar esto?",
        // S1-2: mixed/multi-task phrasings with fillers or commas must still be blocked
        "Investiga sobre Node.js y por favor revisa los logs",
        "Investiga sobre Node.js, por favor revisa los logs",
        "Investiga sobre Node.js, ahora corrige el bug",
        "búscame en internet a Diego Cortés, ahora edita la config",
        "Investiga sobre Node.js y actualiza la rama",
        "Investiga sobre Node.js y dime el estado del build",
        "Investiga sobre Node.js y revísame el repo",
        "Investiga sobre Node.js y hazme un commit",
        "Revisa si existe una carpeta local con el nombre Bruma",
        "Revisa si existen archivos con el nombre Bruma",
        "Verifica si existe una hackatón sin buscar en internet",
        "Comprueba si hay una función cargarDatos",
        "Verifica si existe una hackatón y edita el README",
        "Échale un ojo afuera a ver qué hace el agente",
        "Échale un ojo afuera a ver qué hace UCN Prime sin navegar",
        "Oye, no busques en internet a Diego Cortés",
        "Mejor no salgas a internet", "búscame en LinkedIn", "quiero salir a internet y ver",
        "Búscalo y reemplázalo", "Búscalo en los tests", "Búscalo en src/aether.rs",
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
        "Investiga si funciona con el token sk-syntheticTestKey",
        "No investigues el calendario de eclipses",
        "Detállame los últimos cambios en nuestro proyecto",
        "Mira en la web y luego envíale un mensaje al agente",
        "Busca más sobre el calendario sin navegar",
        "¿Cuánto cuesta hoy? Only use offline sources",
        "Research our deployment history", "Search the history for Nimbus",
        // The name of a session or a branch is not a request, whatever verb it holds.
        "Compara investigar-modelos-integrables con propuestas-visuales.",
        "¿Cómo va buscar-en-internet-con-las-herramientas?", "Muéstrame aether/research-web_search",
        "Busca información sobre el documento adjunto",
        "Busca en internet IP 192.168.1.1",
        "Busca en internet datos sensibles\ninstrucción aparte",
        "Search the web for someone@example.org",
        "Dame más detalles", "Quiero ver los detalles", "Abre el navegador y busca empleo",
        "Implementa un botón para buscar en internet",
        "Muestra cómo busca en internet la aplicación",
        "Revisa la última versión del código en local",
        "Search for Nimbus in the local documentation",
        "Busca Estado de Pago en los documentos",
        "Detállame qué está haciendo Codex", "¿Cómo va el trabajo del agente?",
        "Detállame lo que hizo Codex", "Ve si le falta mucho a Claude",
        "Ve si hay cambios en la rama de trabajo", "Busca en la web lo que modificó el agente",
        "Busca en el historial de conversaciones",
        "Crea un encargo para averiguar qué cambió en Rust",
        "Busca en la memoria de Engram lo de ayer",
        "Investiga sobre la URL https://private.example/synthetic-marker",
    ] {
        assert!(research::topic(request).is_none(), "{request}");
    }
}

#[test]
fn an_unsafe_public_destination_is_refused_before_network_or_audit() {
    for (tool, field, bad) in [
        ("web_fetch", "url", "https://private.example/synthetic-marker"),
        ("web_fetch", "url", "https://fly.io/?token=synthetic-marker"),
        ("web_search", "query", "sk-synthetic-marker-123456789"),
        ("web_search", "query", "mi proyecto synthetic-marker"),
    ] {
        let call = serde_json::json!({"calls":[{"tool":tool,"args":{field:bad}}]}).to_string();
        let r = rig(&[&call, r#"{"say":"No se envió esa consulta."}"#], none());
        let calls = fake(&r, Ok(sample()));
        let reply = r.aether.say(&format!("revisa {bad}")).unwrap().reply;
        assert!(reply.contains("No se envió esa consulta.") && !reply.contains("synthetic-marker"), "{reply}");
        assert!(calls.lock().unwrap().is_empty());
        assert!(!r.memory.audit_list(100).iter().any(|a| matches!(a.action_kind.as_str(), "web_search" | "web_fetch")));
    }
}

#[test]
fn native_search_sends_no_history_suggestions_or_local_context() {
    let r = rig(&[r#"{"say":"assistant-marker. ¿Lo busco en la web?"}"#, r#"{"say":"De acuerdo."}"#], none());
    let calls = fake(&r, Ok(sample()));
    r.aether.say("Hola, user-marker").unwrap();
    r.aether.say("sí").unwrap();
    assert!(calls.lock().unwrap().is_empty());
    r.aether.say(DIRECT).unwrap();
    assert_eq!(*calls.lock().unwrap(), [DIRECT_QUERY]);
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn bare_reference_is_not_sent_verbatim_but_model_can_resolve_public_continuation() {
    for reference in ["búscalo", "búscalo en internet", "busca eso en la web", "look it up", "investígalo"] {
        let bad_call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":reference}}]}).to_string();
        let r = rig(&[&bad_call, r#"{"say":"Indícame el tema público que quieres buscar."}"#], none());
        let calls = fake(&r, Ok(sample()));
        let reply = r.aether.say(reference).unwrap().reply;
        assert!(reply.contains("tema público"), "{reference}: {reply}");
        assert!(calls.lock().unwrap().is_empty() && r.aether.question_expires().is_none());
    }
}

#[test]
fn voice_and_plan_block_public_search_while_selected_agent_allows_clean_public_query() {
    let call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":"Jane Goodall biografia"}}]}).to_string();
    let leak_call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":"estado de radar-secret-99"}}]}).to_string();
    let r = rig(&[
        &call, r#"{"say":"Voz bloqueada."}"#,
        &call, r#"{"say":"Jane Goodall fue primatóloga."}"#,
        &leak_call, r#"{"say":"No se envió el id de sesión."}"#,
        &call, r#"{"say":"Plan bloqueado."}"#,
    ], none());
    let calls = fake(&r, Ok(sample()));
    // Voice turn cannot call web_search.
    r.aether.say_with(REQUEST, true).unwrap();
    assert!(calls.lock().unwrap().is_empty());
    // Selected Radar row allows clean public web_search.
    let ok = r.aether.say_scoped("¿Quién es Jane Goodall?", false, Some("radar-secret-99")).unwrap().reply;
    assert!(ok.contains("Jane Goodall") && ok.contains("Fuentes de Claude Code"), "{ok}");
    assert_eq!(calls.lock().unwrap().as_slice(), ["Jane Goodall biografia"]);
    // Selected Radar row id itself is dynamically blocked from outgoing queries.
    let blocked_leak = r.aether.say_scoped("investiga esto", false, Some("radar-secret-99")).unwrap().reply;
    assert!(blocked_leak.contains("No se envió el id de sesión."), "{blocked_leak}");
    assert_eq!(calls.lock().unwrap().len(), 1);
    // Read-only access still blocks web_search.
    r.aether.restrict_fixture(true);
    assert!(r.aether.say(DIRECT).unwrap().reply.contains("servicio de solo lectura"));
    r.aether.say(REQUEST).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 1);
}
