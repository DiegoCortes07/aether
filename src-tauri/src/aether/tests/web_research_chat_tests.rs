//! The model gets the standalone public question, not an Aether-generated
//! keyword query, a local chat prompt or an assistant-authored continuation.
use super::*;
use super::web_research_tests::{fake, sample, REQUEST};

#[test]
fn native_search_accepts_natural_public_requests_without_a_fixed_command() {
    for request in [
        "Investiga el calendario de eclipses",
        "¿Puedes investigar qué cambió en Node.js?",
        "Quiero que busques las últimas noticias de astronomía",
        "Ve si hay una hackatón de Fly.io",
        "Detállame los últimos avances del telescopio Webb",
        "Quiero que veas en internet qué cambió en Rust",
        "Quiero que me detalles el calendario de eclipses",
        "¿Qué novedades hay en Rust?",
        "¿Qué tiempo hace hoy en Santiago?",
        "Por favor, mira en internet cuándo sale la próxima versión de Rust",
        "Revisa si existe una hackatón",
        "Revisa si existen hackatones de Fly.io",
        "Verifica si existe una hackatón",
        "¿Puedes revisar si hay una hackatón en Chile?",
        "Comprueba si hay una hackatón",
        "Quiero que veas si existen convocatorias de astronomía",
        "échale un ojo afuera a ver qué hace UCN Prime",
        "me puedes buscar a Diego Cortés y su trayectoria en UCN Prime",
        "Averigua en la web sobre los volcanes activos de Chile",
        "¿Cuál es la última versión de Node.js?",
        "¿Quién es Jane Goodall?",
        "¿Cuánto cuesta el dólar hoy en Chile?",
        "qué se sabe de Artemis II",
        "Por favor, búscame a Marie Curie",
        "puedes buscar información sobre el telescopio Webb",
        "Busca en internet: volcanes activos de Chile",
        "¿puedes buscarme en LinkedIn a Diego Cortés?",
        "quiero salir a internet y ver quién es Diego Cortés",
        "What is the latest release of Rust?",
        "search the web for marine biodiversity",
        "Research the history of Mount Everest",
        "Busca las últimas noticias de Spider-Man",
    ] {
        let r = rig(&[], none());
        let calls = fake(&r, Ok(sample()));
        let reply = accept_public_offer(&r, request);
        assert!(reply.contains("El próximo eclipse"), "{request}: {reply}");
        assert_eq!(calls.lock().unwrap().as_slice(), [request]);
        assert!(r.aether.question_expires().is_none() && r.prompts().is_empty());
    }
}

fn accept_public_offer(r: &Rig, request: &str) -> String {
    let reply = r.aether.say(request).unwrap().reply;
    if reply.contains("¿Buscar en internet") {
        r.aether.say("Buscar en internet").unwrap().reply
    } else { reply }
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
        let r = rig(&[], none());
        let calls = fake(&r, Ok(sample()));
        let reply = accept_public_offer(&r, request);
        assert!(reply.contains("El próximo eclipse"), "{request}: {reply}");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "{request}");
        assert!(calls[0].ends_with(terms) && !calls[0].contains('/'), "{calls:?}");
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
fn an_unsafe_public_destination_is_not_sent_to_the_ordinary_model_as_a_fallback() {
    for request in [
        "Investiga https://private.example/synthetic-marker",
        "Busca en internet https://fly.io/?token=synthetic-marker",
        "Busca en la web sk-synthetic-marker-123456789",
    ] {
        let r = rig(&[], none());
        let calls = fake(&r, Ok(sample()));
        let reply = r.aether.say(request).unwrap().reply;
        assert!(reply.contains("tema público") && !reply.contains("synthetic-marker"), "{reply}");
        assert!(r.prompts().is_empty() && calls.lock().unwrap().is_empty());
        assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "web_search"));
    }
}

#[test]
fn native_search_sends_no_history_suggestions_or_local_context() {
    let r = rig(&[r#"{"say":"assistant-marker. ¿Lo busco en la web?"}"#], none());
    let calls = fake(&r, Ok(sample()));
    r.aether.say("Hola, user-marker").unwrap();
    r.aether.say("sí").unwrap();
    assert!(calls.lock().unwrap().is_empty());
    r.aether.say(REQUEST).unwrap();
    assert_eq!(*calls.lock().unwrap(), [REQUEST]);
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn a_reference_with_no_public_topic_is_not_resolved_from_private_history() {
    for reference in ["búscalo", "búscalo en internet", "busca eso en la web", "look it up"] {
        let r = rig(&[r#"{"say":"assistant-marker"}"#], none());
        let calls = fake(&r, Ok(sample()));
        r.aether.say("Revisa mi proyecto private-marker").unwrap();
        let reply = r.aether.say(reference).unwrap().reply;
        assert!(reply.contains("tema público"), "{reference}: {reply}");
        assert!(calls.lock().unwrap().is_empty() && r.aether.question_expires().is_none());
    }
}

#[test]
fn voice_plan_and_selected_agent_context_cannot_trigger_public_search() {
    let r = rig(&[r#"{"say":"Respuesta local."}"#], none());
    let calls = fake(&r, Ok(sample()));
    r.aether.say_with(REQUEST, true).unwrap();
    r.aether.say_scoped("¿Quién es Jane Goodall?", false, Some("radar-1")).unwrap();
    r.aether.set_plan_mode(true);
    assert!(r.aether.say(REQUEST).unwrap().reply.contains("modo plan"));
    assert!(calls.lock().unwrap().is_empty() && r.aether.question_expires().is_none());
    assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "web_search"));
}
