//! Exercise the public chat route, not only the purpose interpreter.
use super::*;

fn chat() -> Rig {
    let r = rig(&[r#"{"say":"Preparé el entorno. Falta comprobar la conexión."}"#, r#"{"say":"Entendido."}"#], none());
    r.aether.bind_conversation("tui");
    r
}

#[test]
fn a_new_chat_can_resume_one_purpose_without_the_source_conversation() {
    let r = chat();
    r.aether.say("Quiero configurar una máquina virtual para los agentes").unwrap();
    r.aether.say("El bloqueo es el permiso de red").unwrap();
    r.aether.say("Decidimos usar la red privada porque no admite tráfico externo").unwrap();
    r.aether.say("Mientras tanto quiero mejorar los personajes").unwrap();
    r.aether.say("Prefiero conservar la silueta original").unwrap();
    r.aether.new_conversation().unwrap();
    let calls = r.prompts().len();
    let brief = r.aether.say("Buenos días, ¿cómo vamos?").unwrap().reply;
    assert!(brief.contains("máquina virtual") && brief.contains("personajes"), "{brief}");
    assert!(brief.contains("permiso") && brief.contains("silueta"), "{brief}");
    let answer = r.aether.say("Bueno, volvamos a la VM").unwrap().reply;
    assert!(answer.contains("red privada") && answer.contains("tráfico externo"), "{answer}");
    assert!(answer.contains("comprobar la conexión") && !answer.contains("silueta"), "{answer}");
    assert_eq!(r.prompts().len(), calls, "a recap should neither spend quota nor send a tool order");
    let source = r.aether.say("¿De dónde sacaste esa información?").unwrap().reply;
    assert!(source.contains("turno") && source.contains("usuario"), "{source}");
}

#[test]
fn ambiguous_and_tentative_topics_do_not_create_or_cancel_obligations() {
    let r = chat();
    r.aether.say("Quizás deberíamos cambiar todo a blanco").unwrap();
    r.aether.say("Quiero configurar la VM de pruebas").unwrap();
    r.aether.say("Quiero configurar la VM de producción").unwrap();
    r.aether.new_conversation().unwrap();
    let which = r.aether.say("Sigamos con la VM").unwrap().reply;
    assert!(which.contains('¿') && which.contains("pruebas") && which.contains("producción"), "{which}");
    let none = r.aether.say("Olvida el objetivo de la VM").unwrap().reply;
    assert!(none.contains('¿'), "ambiguous destructive control: {none}");
    let list = r.aether.say("¿Qué objetivos tienes pendientes conmigo?").unwrap().reply;
    assert!(list.contains("pruebas") && list.contains("producción") && !list.contains("blanco"), "{list}");
}

#[test]
fn decisions_can_outlive_a_provider_without_becoming_obligations_or_permissions() {
    let r = chat();
    r.aether.say("Decidimos realizar las compilaciones pesadas en la VM para proteger el portátil").unwrap();
    r.aether.new_conversation().unwrap();
    r.aether.say("¿Cómo seguimos con las pruebas?").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("<purpose_context>") && prompt.contains("proteger el portátil"), "{prompt}");
    assert!(prompt.contains("not authorization"), "{prompt}");
    r.aether.say("¿Qué opinas de la paleta de este personaje?").unwrap();
    let next = r.prompts().pop().unwrap();
    assert!(!next.contains("<purpose_context>"));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn pausing_is_not_closing_and_a_correction_replaces_instead_of_appending() {
    let r = chat();
    r.aether.say("Quiero mejorar la interfaz").unwrap();
    r.aether.say("Prefiero el diseño blanco").unwrap();
    r.aether.say("He cambiado de opinión. Prefiero conservar el diseño oscuro").unwrap();
    r.aether.say("Dejémoslo para mañana").unwrap();
    r.aether.new_conversation().unwrap();
    let summary = r.aether.say("¿Por dónde íbamos?").unwrap().reply;
    assert!(summary.contains("mañana") && summary.contains("oscuro") && !summary.contains("blanco"), "{summary}");
    r.aether.say("Sigamos con la interfaz").unwrap();
    r.aether.say("Olvida esa decisión").unwrap();
    let updated = r.aether.say("¿Qué recuerdas sobre la interfaz?").unwrap().reply;
    assert!(!updated.contains("oscuro") && !updated.contains("blanco"), "{updated}");
    r.aether.say("Ese objetivo ya está terminado").unwrap();
    r.aether.new_conversation().unwrap();
    let summary = r.aether.say("¿Cómo vamos?").unwrap().reply;
    assert!(!summary.contains("interfaz"), "{summary}");
}

#[test]
fn exclusion_removes_derived_state_and_does_not_erase_the_visible_transcript() {
    let r = chat();
    r.aether.say("Quiero configurar el servidor prado").unwrap();
    r.aether.say("No utilices esta conversación como contexto futuro").unwrap();
    r.aether.say("Quiero implementar el informe amapola").unwrap();
    assert!(r.aether.history().iter().any(|t| t.text.contains("prado")));
    r.aether.new_conversation().unwrap();
    r.aether.say("Quiero mejorar el calendario").unwrap();
    let answer = r.aether.say("¿Qué nos queda pendiente?").unwrap().reply;
    assert!(answer.contains("calendario") && !answer.contains("prado") && !answer.contains("amapola"), "{answer}");
}

#[test]
fn corrected_decisions_are_not_replayed_by_the_old_chat_its_summary_or_its_clone() {
    let r = chat();
    r.aether.say("Quiero mejorar la interfaz").unwrap();
    r.aether.say("Prefiero la paleta calipso").unwrap();
    assert!(r.aether.say("¿Cómo vamos?").unwrap().reply.contains("calipso"));
    r.aether.say("He cambiado de opinión. Prefiero la paleta amatista").unwrap();
    r.aether.say("Dime cómo seguir con la interfaz").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("amatista") && !prompt.contains("calipso"), "{prompt}");
    assert!(r.aether.history().iter().any(|row| row.text.contains("calipso")));
    r.aether.clone_conversation().unwrap();
    r.aether.say("Dime cómo seguir con la interfaz").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("calipso"));
}

#[test]
fn excluding_a_chat_stops_automatic_replay_even_after_reenabling() {
    let r = chat();
    r.aether.say("Quiero preparar el servidor arce").unwrap();
    r.aether.say("No utilices esta conversación como contexto futuro").unwrap();
    r.aether.say("Explícame el color cereza").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("servidor arce"));
    assert!(r.aether.compact_conversation().is_err());
    assert!(r.aether.clone_conversation().is_err());
    r.aether.say("Vuelve a usar esta conversación como contexto").unwrap();
    r.aether.say("Explícame el color rubí").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(!prompt.contains("servidor arce") && !prompt.contains("color cereza"), "{prompt}");
    assert!(r.aether.history().iter().any(|row| row.text.contains("servidor arce")));
}
