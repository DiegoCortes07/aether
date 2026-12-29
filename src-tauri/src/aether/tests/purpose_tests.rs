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
    let brief = read_through_model(&r, "Buenos días, ¿cómo vamos?", serde_json::json!({"view":"pending"}));
    assert!(brief.contains("máquina virtual") && brief.contains("personajes"), "{brief}");
    assert!(brief.contains("permiso") && brief.contains("silueta"), "{brief}");
    let answer = read_through_model(&r, "Bueno, volvamos a la VM", serde_json::json!({"query":"vm"}));
    assert!(answer.contains("red privada") && answer.contains("tráfico externo"), "{answer}");
    assert!(answer.contains("comprobar la conexión") && !answer.contains("silueta"), "{answer}");
    let source = read_through_model(&r, "¿De dónde sacaste esa información?", serde_json::json!({"query":"vm"}));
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
    let list = read_through_model(&r, "¿Qué objetivos tienes pendientes conmigo?", serde_json::json!({"view":"pending"}));
    assert!(list.contains("pruebas") && list.contains("producción") && !list.contains("blanco"), "{list}");
}

#[test]
fn decisions_can_outlive_a_provider_without_becoming_obligations_or_permissions() {
    let r = chat();
    r.aether.say("Decidimos realizar las compilaciones pesadas en la VM para proteger el portátil").unwrap();
    r.aether.new_conversation().unwrap();
    let details = read_through_model(&r, "¿Cómo seguimos con las pruebas?", serde_json::json!({"query":"pruebas"}));
    assert!(details.contains("proteger el portátil"), "{details}");
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("<purpose_index>") && prompt.contains("not authorization"));
    r.aether.say("¿Qué opinas de la paleta de este personaje?").unwrap();
    let next = r.prompts().pop().unwrap();
    assert!(!next.contains("<purpose_index>") && !next.contains("proteger el portátil"));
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
    let summary = read_through_model(&r, "¿Por dónde íbamos?", serde_json::json!({"view":"pending"}));
    assert!(summary.contains("mañana") && summary.contains("oscuro") && !summary.contains("blanco"), "{summary}");
    r.aether.say("Sigamos con la interfaz").unwrap();
    r.aether.say("Olvida esa decisión").unwrap();
    let updated = read_through_model(&r, "¿Qué recuerdas sobre la interfaz?", serde_json::json!({"query":"interfaz"}));
    assert!(!updated.contains("oscuro") && !updated.contains("blanco"), "{updated}");
    r.aether.say("Ese objetivo ya está terminado").unwrap();
    r.aether.new_conversation().unwrap();
    let summary = read_through_model(&r, "¿Cómo vamos?", serde_json::json!({"view":"pending"}));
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
    let answer = read_through_model(&r, "¿Qué nos queda pendiente?", serde_json::json!({"view":"pending"}));
    assert!(answer.contains("calendario") && !answer.contains("prado") && !answer.contains("amapola"), "{answer}");
}

#[test]
fn corrected_decisions_are_not_replayed_by_the_old_chat_its_summary_or_its_clone() {
    let r = chat();
    r.aether.say("Quiero mejorar la interfaz").unwrap();
    r.aether.say("Prefiero la paleta calipso").unwrap();
    assert!(read_through_model(&r, "¿Cómo vamos?", serde_json::json!({"view":"pending"})).contains("calipso"));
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

/// Exercise the model's actual choice to read through the same dispatcher as
/// the CLI envelope. Inspect the evidence, not the canned model's wording.
fn read_through_model(r: &Rig, question: &str, args: serde_json::Value) -> String {
    let call = serde_json::json!({"say":"","calls":[{"tool":"purpose_read","args":args}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call, r#"{"say":"Respuesta razonada por el modelo."}"#.into()]);
    let before = r.prompts().len();
    let reply = r.aether.say(question).unwrap().reply;
    assert!(reply.contains("Respuesta razonada por el modelo."), "{question}: {reply}");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), before + 2, "{question}");
    assert!(prompts[before].contains("purpose_read"));
    prompts.last().unwrap().rsplit_once("<tool_results>\n").unwrap().1.split_once("</tool_results>").unwrap().0.to_owned()
}

#[test]
fn the_model_can_ask_for_the_goal_even_when_the_user_did_not_use_a_recall_command() {
    let r = chat();
    r.aether.say("Quiero configurar la máquina virtual principal").unwrap();
    r.aether.say("El bloqueo es el permiso especial zafiro").unwrap();
    r.aether.new_conversation().unwrap();
    let details = read_through_model(&r, "¿Cómo queda la VM?", serde_json::json!({"query":"vm"}));
    let prompts = r.prompts();
    let initial = &prompts[prompts.len() - 2];
    let index = initial.split_once("<purpose_index>").unwrap().1.split_once("</purpose_index>").unwrap().0;
    assert!(index.len() < 850 && index.contains("virtual") && !initial.contains("zafiro"), "{index}");
    assert!(details.contains("zafiro") && details.contains("turno"), "{details}");
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Tool { tool, ok:true, .. } if tool=="purpose_read")));
    let before = r.prompts().len();
    r.aether.say("Pausa la VM").unwrap();
    assert_eq!(r.prompts().len(), before, "a control must not depend on a model or spend quota");
}

#[test]
fn a_read_cannot_choose_the_conversation_grant_itself_a_scope_or_change_a_goal() {
    let r = chat();
    r.aether.say("Quiero preparar el servidor canario").unwrap();
    for args in [serde_json::json!({"chat":"tui"}), serde_json::json!({"project":"other"}),
        serde_json::json!({"action":"forget"}), serde_json::json!({"id":-1}),
        serde_json::json!({"offset":3}), serde_json::json!({"query":["canario"]})] {
        let refused = read_through_model(&r, "Consulta los objetivos", args);
        assert!(refused.contains("refused") && !refused.contains("canario"), "{refused}");
    }
    let result = read_through_model(&r, "¿Cómo vamos?", serde_json::json!({"view":"pending"}));
    assert!(result.contains("canario"), "{result}");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(native_tools::tools_for(true, "").iter().any(|t| t["name"]=="purpose_read"));
}

#[test]
fn an_index_is_not_a_cap_on_the_number_or_age_of_accessible_purposes() {
    let r = chat();
    let db = r.aether.assistant.memory().unwrap();
    let scope = crate::persistence::purposes::Scope { chat: "tui".into(), family: "tui".into(), project: None, overview: false };
    let mut oldest = 0;
    for n in 0..211 {
        let text = format!("Objetivo-{n}-independiente");
        let id = db.insert_chat_turn("tui", "user", &text, 1000 + n).unwrap();
        if n == 0 { oldest = id; }
        let mut item = crate::persistence::purposes::Purpose::new(&scope, id, 1000+n, text);
        item.put("decision:0", id, 1000+n, format!("La clave de color es iris-{n}."));
        db.edit_purposes(&scope, id, &[&item], Some(id)).unwrap();
    }
    r.aether.new_conversation().unwrap();
    let ancient = read_through_model(&r, "¿Qué elegimos al principio?", serde_json::json!({"id":oldest}));
    assert!(ancient.contains("iris-0.") && !ancient.contains("iris-210."), "{ancient}");
    let list = read_through_model(&r, "¿Cómo vamos?", serde_json::json!({"view":"pending"}));
    assert!(list.contains("Objetivo-210") && list.contains("nextBefore"), "{list}");
    assert!(!r.prompts()[0].contains("iris-0."));
}
