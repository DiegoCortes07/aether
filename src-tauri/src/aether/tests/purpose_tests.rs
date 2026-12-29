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

#[test]
fn project_purposes_are_visible_in_new_chats_match_second_prefix_and_allow_multi_project_reads() {
    let r = chat();
    let alpha = r.folder.join("alpha");
    let beta = r.folder.join("beta");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let db = r.aether.assistant.memory().unwrap();
    db.aether_add_root(alpha.to_str().unwrap(), 1).unwrap();
    db.aether_add_root(beta.to_str().unwrap(), 2).unwrap();

    // Create a non-restricted goal bound to project alpha, plus a restricted goal on alpha.
    r.aether.say("Quiero configurar la VM del proyecto alpha").unwrap();
    r.aether.say("El bloqueo es el permiso de IAM").unwrap();
    r.aether.say("Quiero migrar secretos del proyecto alpha").unwrap();
    r.aether.say("Esto solamente aplica a este proyecto, proyecto alpha").unwrap();

    // Brand-new chat without mentioning alpha: non-restricted goal is visible; restricted stays isolated.
    r.aether.new_conversation().unwrap();
    let vm = read_through_model(&r, "¿Cómo queda la VM?", serde_json::json!({"query":"vm"}));
    assert!(vm.contains("permiso de IAM") && !vm.contains("secretos"), "{vm}");
    let src = read_through_model(&r, "¿De dónde sacaste esa información?", serde_json::json!({"query":"vm"}));
    assert!(src.contains("turno") && src.contains("usuario"), "{src}");

    // Second occurrence of "proyecto " resolves alpha via match_indices, surfacing the restricted goal.
    let explicit = read_through_model(&r, "En este proyecto revisa el proyecto alpha", serde_json::json!({"query":"secretos"}));
    assert!(explicit.contains("secretos"), "second 'proyecto ' prefix must resolve alpha: {explicit}");

    // Mentioning two projects keeps read scope open (project=None) for non-restricted goals, while ProjectOnly rejects ambiguity.
    let multi = read_through_model(&r, "Compara el proyecto alpha con el proyecto beta", serde_json::json!({"query":"vm"}));
    assert!(multi.contains("permiso de IAM") && !multi.contains("secretos"), "{multi}");
    let ambig = r.aether.say("Esto solamente aplica a este proyecto, proyecto alpha y proyecto beta").unwrap().reply;
    assert!(ambig.contains("ámbito inequívoco"), "ProjectOnly must reject multi-project ambiguity: {ambig}");
}

#[test]
fn purpose_read_works_on_voice_long_technical_and_image_turns_and_empty_book_emits_no_index() {
    let r = chat();
    // Empty book must not emit an empty <purpose_index>.
    r.aether.say("¿Cómo vamos?").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("<purpose_index>"), "empty book must not inject <purpose_index>");

    r.aether.say("Quiero arreglar el login con OAuth en el servidor").unwrap();
    r.aether.new_conversation().unwrap();

    // Technical prose containing "password"/"token" still offers read-only purpose_read.
    let tech = read_through_model(&r, "Revisa si el fallo de password o token afecta el login", serde_json::json!({"query":"login"}));
    assert!(tech.contains("OAuth"), "{tech}");

    // Long turn (>2048B) still offers read-only purpose_read.
    let long = format!("Contexto extenso {} ¿qué teníamos del login?", "detalle ".repeat(300));
    assert!(long.len() > 2048);
    let long_res = read_through_model(&r, &long, serde_json::json!({"query":"login"}));
    assert!(long_res.contains("OAuth"), "{long_res}");

    // Voice turn still offers read-only purpose_read.
    let call = serde_json::json!({"say":"","calls":[{"tool":"purpose_read","args":{"query":"login"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call.clone(), r#"{"say":"Listo voz."}"#.into()]);
    let voice_reply = r.aether.say_with("cómo seguimos con el login", true).unwrap().reply;
    assert!(voice_reply.contains("Listo voz."), "{voice_reply}");
    assert!(r.prompts().pop().unwrap().contains("OAuth"));

    // Persisted image turn still offers read-only purpose_read.
    let img_path = r.folder.join("tiny.png");
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 1, 1);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0]).unwrap();
    }
    std::fs::write(&img_path, &png_bytes).unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call, r#"{"say":"Listo imagen."}"#.into()]);
    let img_reply = r.aether.say_with_images("mira esta captura del login", &[img_path.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(img_reply.contains("Listo imagen."), "{img_reply}");
    assert!(r.prompts().pop().unwrap().contains("OAuth"));
}

#[test]
fn chat_history_and_ask_provenance_do_not_leak_retracted_decisions() {
    let r = chat();
    r.aether.say("Quiero mejorar la interfaz").unwrap();
    r.aether.say("Prefiero la paleta calipso").unwrap();
    // Turn reads the purpose AND triggers ToolOutcome::Ask (confirmation card) via create_project.
    let ask_call = serde_json::json!({
        "say": "",
        "calls": [
            {"tool": "purpose_read", "args": {"view": "pending"}},
            {"tool": "create_project", "args": {"name": "demo-paleta-calipso"}}
        ]
    }).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([ask_call, r#"{"say":"Listo."}"#.into()]);
    let asked = r.aether.say("Crea el proyecto demo con la paleta actual").unwrap().reply;
    assert!(asked.contains("demo-paleta-calipso"), "{asked}");
    // Cancel the pending confirmation card so the next user message runs normally.
    r.aether.say("no").unwrap();

    // Retract calipso -> amatista; both the old decision turn and the Ask turn must be withheld.
    r.aether.say("He cambiado de opinión. Prefiero la paleta amatista").unwrap();

    let hist_call = serde_json::json!({"say":"","calls":[{"tool":"chat_history","args":{"before":0,"id":0}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([hist_call, r#"{"say":"Historial revisado."}"#.into()]);
    r.aether.say("Revisa el historial").unwrap();
    let tool_out = r.prompts().pop().unwrap();
    let results = tool_out.rsplit_once("<tool_results>\n").unwrap().1.split_once("</tool_results>").unwrap().0;
    assert!(!results.contains("calipso"), "chat_history must not leak withheld turns or Ask turns: {results}");
    assert!(results.contains("amatista"), "{results}");
}

#[test]
fn purpose_read_is_wired_for_taint_sources_plan_clarification_active_tools_and_portable_exclusion() {
    assert!(research::is_sensitive_local_tool(purpose::TOOL));

    let r = chat();
    r.aether.say("Quiero configurar la VM del servidor coral").unwrap();
    r.aether.new_conversation().unwrap();

    // Plan mode must still invoke view.clarification() (decoupled from !planning).
    r.aether.set_plan_mode(true);
    let view = visible_context::ChatView {
        conversation: r.aether.conversation_key(),
        busy: false,
        queued: 0,
        scrolled: false,
        error: Some("error visible".into()),
        banner: Some("aviso cabecera".into()),
        situation: None,
        clarification_needed: true,
        captured_at: std::time::Instant::now(),
    };
    let clarified = r.aether.say_with_visible_context("¿y esto?", &[], false, None, None, Some(&view)).unwrap().reply;
    assert!(clarified.contains("aviso de la cabecera") && clarified.contains("error del chat"), "{clarified}");

    // Normal turn reading purpose_read populates Sources footer, mentions purpose_read in Active tools,
    // and never stores purpose_read into Past reads / aether_session_records.
    r.aether.set_plan_mode(false);
    let call = serde_json::json!({"say":"","calls":[{"tool":"purpose_read","args":{"query":"coral"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call, r#"{"say":"Coral sigue pendiente."}"#.into()]);
    let reply = r.aether.say("¿Cómo queda el servidor coral?").unwrap().reply;
    assert!(reply.contains("Propósitos y decisiones guardadas"), "Sources footer must record purpose_read: {reply}");
    let prompt_with_active = r.prompts().into_iter().rev().nth(1).unwrap();
    assert!(prompt_with_active.contains("Active tools:") && prompt_with_active.contains("purpose_read"), "{prompt_with_active}");

    // Next turn must NOT replay purpose_read inside Past reads.
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Ok."}"#.into()]);
    r.aether.say("Gracias").unwrap();
    let follow_prompt = r.prompts().pop().unwrap();
    assert!(!follow_prompt.contains("call=purpose_read"), "purpose_read must never enter Past reads: {follow_prompt}");

    // ToolGate::Observations path keeps view and purpose context via think_with_context.
    let status_view = visible_context::ChatView {
        conversation: r.aether.conversation_key(),
        busy: false,
        queued: 0,
        scrolled: false,
        error: Some("Fallo visible en estado".into()),
        banner: None,
        situation: None,
        clarification_needed: false,
        captured_at: std::time::Instant::now(),
    };
    let ev_ts = crate::collector::now_ms();
    let mut ev = crate::model::AgentEvent::new(crate::model::Agent::Claude, "obs-session-1", ev_ts, crate::model::Kind::Prompt);
    ev.text = Some("trabajando en coral".into());
    ev.project = Some(r.folder.to_string_lossy().into_owned());
    r.store.push(ev);
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Veo el agente y el fallo."}"#.into()]);
    r.aether.say_with_visible_context("¿Qué están haciendo los agentes?", &[], false, None, None, Some(&status_view)).unwrap();
    let obs_prompt = r.prompts().pop().unwrap();
    assert!(obs_prompt.contains("<visible_ui>") && obs_prompt.contains("Fallo visible en estado"), "Observations gate must preserve view: {obs_prompt}");
}
