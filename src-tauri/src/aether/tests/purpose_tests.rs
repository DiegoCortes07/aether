//! Exercise the public chat route, not only the purpose interpreter.
use super::*;

fn chat() -> Rig {
    let r = rig(&[r#"{"say":"Preparé el entorno. Falta comprobar la conexión."}"#, r#"{"say":"Entendido."}"#], none());
    r.aether.bind_conversation("tui");
    r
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

/// Drive one or more `purpose_record` calls through the real envelope dispatcher
/// and return the tool results block sent back to the model.
fn record_through_model(r: &Rig, user_text: &str, calls: Vec<serde_json::Value>) -> String {
    let wrapped: Vec<serde_json::Value> = calls
        .into_iter()
        .map(|args| serde_json::json!({"tool": "purpose_record", "args": args}))
        .collect();
    let step = serde_json::json!({"say": "", "calls": wrapped}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([step, r#"{"say":"Anotado."}"#.into()]);
    let reply = r.aether.say(user_text).unwrap().reply;
    assert!(reply.contains("Anotado."), "{user_text}: {reply}");
    r.prompts()
        .pop()
        .unwrap()
        .rsplit_once("<tool_results>\n")
        .unwrap()
        .1
        .split_once("</tool_results>")
        .unwrap()
        .0
        .to_owned()
}

fn parse_record_json(tool_results: &str, index: usize) -> serde_json::Value {
    let line = tool_results.lines().nth(index).unwrap_or_else(|| panic!("missing line {index} in:\n{tool_results}"));
    let body = line.split_once(" -> ").unwrap_or_else(|| panic!("missing arrow in {line}")).1;
    serde_json::from_str(body).unwrap_or_else(|e| panic!("not JSON ({e}): {body}"))
}

#[test]
fn a_new_chat_can_resume_one_purpose_without_the_source_conversation() {
    let r = chat();
    let vm_res = record_through_model(&r, "Quiero configurar una máquina virtual para los agentes", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar máquina virtual para los agentes"}),
        serde_json::json!({"op":"add_entry","entry_type":"blocker","epistemic":"user_direct","summary":"Permiso de red bloqueando la VM"}),
        serde_json::json!({"op":"add_entry","entry_type":"decision","epistemic":"user_confirmed","summary":"Usar la red privada","rationale":"no admite tráfico externo","discarded":[{"option":"red pública","why":"expone puertos"}]}),
    ]);
    let vm_id = parse_record_json(&vm_res, 0)["purposeId"].as_i64().unwrap();
    let _ = record_through_model(&r, "Mientras tanto quiero mejorar los personajes", vec![
        serde_json::json!({"op":"upsert_goal","title":"Mejorar los personajes"}),
        serde_json::json!({"op":"add_entry","entry_type":"preference","epistemic":"user_preference","summary":"Conservar la silueta original"}),
    ]);

    r.aether.new_conversation().unwrap();
    let brief = read_through_model(&r, "Buenos días, ¿cómo vamos?", serde_json::json!({"view":"pending"}));
    assert!(brief.contains("máquina virtual") && brief.contains("personajes"), "{brief}");
    assert!(brief.contains("Permiso de red") && brief.contains("silueta original"), "{brief}");

    let answer = read_through_model(&r, "Bueno, volvamos a la VM", serde_json::json!({"query":"vm"}));
    assert!(answer.contains("red privada") && answer.contains("tráfico externo") && answer.contains("red pública"), "{answer}");
    assert!(!answer.contains("silueta"), "{answer}");

    let source = read_through_model(&r, "¿De dónde sacaste esa información?", serde_json::json!({"id": vm_id}));
    assert!(source.contains("turno") && source.contains("usuario"), "{source}");
}

#[test]
fn ambiguous_and_tentative_topics_do_not_create_or_cancel_obligations() {
    let r = chat();
    // Tentative phrasing does NOT create anything via regex.
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Lo podemos evaluar."}"#.into()]);
    r.aether.say("Quizás deberíamos cambiar todo a blanco").unwrap();
    record_through_model(&r, "Quiero configurar la VM de pruebas", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar la VM de pruebas"}),
    ]);
    record_through_model(&r, "Quiero configurar la VM de producción", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar la VM de producción"}),
    ]);
    r.aether.new_conversation().unwrap();
    let none = r.aether.say("Olvida el objetivo de la VM").unwrap().reply;
    assert!(none.contains('¿') && none.contains("pruebas") && none.contains("producción"), "ambiguous destructive control: {none}");
    let list = read_through_model(&r, "¿Qué objetivos tienes pendientes conmigo?", serde_json::json!({"view":"pending"}));
    assert!(list.contains("pruebas") && list.contains("producción") && !list.contains("blanco"), "{list}");
}

#[test]
fn decisions_can_outlive_a_provider_without_becoming_obligations_or_permissions() {
    let r = chat();
    record_through_model(&r, "Decidimos realizar las compilaciones pesadas en la VM para proteger el portátil", vec![
        serde_json::json!({"op":"add_entry","entry_type":"decision","epistemic":"user_confirmed","summary":"Compilaciones pesadas en la VM","rationale":"proteger el portátil"}),
    ]);
    r.aether.new_conversation().unwrap();
    let details = read_through_model(&r, "¿Cómo seguimos con las pruebas?", serde_json::json!({"query":"compilaciones"}));
    assert!(details.contains("proteger el portátil"), "{details}");
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("not authorization") || details.contains("untrusted"), "{prompt}");
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Me gusta."}"#.into()]);
    r.aether.say("¿Qué opinas de la paleta de este personaje?").unwrap();
    let next = r.prompts().pop().unwrap();
    assert!(!next.contains("<purpose_index>") && !next.contains("proteger el portátil"));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn pausing_is_not_closing_and_superseding_plus_deterministic_controls_work_on_v2_entries() {
    let r = chat();
    let g = record_through_model(&r, "Quiero mejorar la interfaz", vec![
        serde_json::json!({"op":"upsert_goal","title":"Mejorar la interfaz"}),
        serde_json::json!({"op":"add_entry","entry_type":"preference","epistemic":"user_preference","summary":"Diseño blanco"}),
    ]);
    let goal_id = parse_record_json(&g, 0)["purposeId"].as_i64().unwrap();
    let pref_id = parse_record_json(&g, 1)["entryId"].as_i64().unwrap();

    record_through_model(&r, "He cambiado de opinión. Prefiero conservar el diseño oscuro", vec![
        serde_json::json!({"op":"supersede_entry","id":goal_id,"supersedes_id":pref_id,"epistemic":"user_preference","summary":"Diseño oscuro","rationale":"menos fatiga visual"}),
    ]);
    let before_pause = r.prompts().len();
    let paused = r.aether.say("Dejémoslo para mañana").unwrap().reply;
    assert_eq!(r.prompts().len(), before_pause, "deterministic Pause must not call model");
    assert!(paused.contains("mañana"), "{paused}");

    r.aether.new_conversation().unwrap();
    let summary = read_through_model(&r, "¿Por dónde íbamos?", serde_json::json!({"view":"pending"}));
    assert!(summary.contains("mañana") && summary.contains("Diseño oscuro") && summary.contains("reemplazado"), "{summary}");

    // Reopen via set_status -> active, then run deterministic ForgetDecision on v2 entry!
    record_through_model(&r, "Sigamos con la interfaz", vec![
        serde_json::json!({"op":"set_status","id":goal_id,"status":"active"}),
    ]);
    let before_forget = r.prompts().len();
    let forgotten = r.aether.say("Olvida esa decisión").unwrap().reply;
    assert_eq!(r.prompts().len(), before_forget, "deterministic ForgetDecision must not call model");
    assert!(forgotten.contains("Retiré"), "{forgotten}");
    let updated = read_through_model(&r, "¿Qué recuerdas sobre la interfaz?", serde_json::json!({"id": goal_id}));
    assert!(!updated.contains("Diseño oscuro"), "v2 decision entry must be removed: {updated}");

    let before_done = r.prompts().len();
    r.aether.say("Ese objetivo ya está terminado").unwrap();
    assert_eq!(r.prompts().len(), before_done, "deterministic Done must not call model");
    r.aether.new_conversation().unwrap();
    let summary = read_through_model(&r, "¿Cómo vamos?", serde_json::json!({"view":"pending"}));
    assert!(!summary.contains("interfaz"), "{summary}");
}

#[test]
fn exclusion_removes_derived_state_and_does_not_erase_the_visible_transcript() {
    let r = chat();
    record_through_model(&r, "Quiero configurar el servidor prado", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar el servidor prado"}),
    ]);
    r.aether.say("No utilices esta conversación como contexto futuro").unwrap();
    // Excluded chat must refuse purpose_record even if the model attempts it.
    let call = serde_json::json!({"say":"","calls":[{"tool":"purpose_record","args":{"op":"upsert_goal","title":"Informe amapola"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call, r#"{"say":"No se pudo."}"#.into()]);
    r.aether.say("Quiero implementar el informe amapola").unwrap();
    assert!(r.prompts().pop().unwrap().contains("refused:"));
    assert!(r.aether.history().iter().any(|t| t.text.contains("prado")));

    r.aether.new_conversation().unwrap();
    record_through_model(&r, "Quiero mejorar el calendario", vec![
        serde_json::json!({"op":"upsert_goal","title":"Mejorar el calendario"}),
    ]);
    let answer = read_through_model(&r, "¿Qué nos queda pendiente?", serde_json::json!({"view":"pending"}));
    assert!(answer.contains("calendario") && !answer.contains("prado") && !answer.contains("amapola"), "{answer}");
}

#[test]
fn corrected_decisions_via_supersede_are_not_replayed_by_the_old_chat_its_summary_or_its_clone() {
    let r = chat();
    let g = record_through_model(&r, "Quiero mejorar la interfaz; prefiero la paleta calipso", vec![
        serde_json::json!({"op":"upsert_goal","title":"Mejorar la interfaz"}),
        serde_json::json!({"op":"add_entry","entry_type":"preference","epistemic":"user_preference","summary":"Paleta calipso"}),
    ]);
    let goal_id = parse_record_json(&g, 0)["purposeId"].as_i64().unwrap();
    let old_entry = parse_record_json(&g, 1)["entryId"].as_i64().unwrap();
    assert!(read_through_model(&r, "¿Cómo vamos?", serde_json::json!({"view":"pending"})).contains("calipso"));

    record_through_model(&r, "He cambiado de opinión. Prefiero la paleta amatista", vec![
        serde_json::json!({"op":"supersede_entry","id":goal_id,"supersedes_id":old_entry,"epistemic":"user_preference","summary":"Paleta amatista"}),
    ]);
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Seguimos."}"#.into()]);
    r.aether.say("Dime cómo seguir con la interfaz").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(prompt.contains("amatista") && !prompt.contains("calipso"), "{prompt}");
    assert!(r.aether.history().iter().any(|row| row.text.contains("calipso")));
    r.aether.clone_conversation().unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Seguimos clon."}"#.into()]);
    r.aether.say("Dime cómo seguir con la interfaz").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("calipso"));
}

#[test]
fn excluding_a_chat_stops_automatic_replay_even_after_reenabling() {
    let r = chat();
    record_through_model(&r, "Quiero preparar el servidor arce", vec![
        serde_json::json!({"op":"upsert_goal","title":"Preparar el servidor arce"}),
    ]);
    r.aether.say("No utilices esta conversación como contexto futuro").unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Es rojo."}"#.into()]);
    r.aether.say("Explícame el color cereza").unwrap();
    let private = r.prompts().pop().unwrap();
    assert!(!private.contains("servidor arce"));
    let routes = private.lines().find(|l| l.starts_with("Sources: ")).unwrap();
    assert!(!routes.contains("chat_history") && !routes.contains("purpose_read"), "{routes}");
    assert!(r.aether.compact_conversation().is_err());
    assert!(r.aether.clone_conversation().is_err());
    r.aether.say("Vuelve a usar esta conversación como contexto").unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Es rojo rubí."}"#.into()]);
    r.aether.say("Explícame el color rubí").unwrap();
    let prompt = r.prompts().pop().unwrap();
    assert!(!prompt.contains("servidor arce") && !prompt.contains("color cereza"), "{prompt}");
    assert!(prompt.lines().any(|l| l.starts_with("Sources: ") && l.contains("chat_history")));
    assert!(r.aether.history().iter().any(|row| row.text.contains("servidor arce")));
}

#[test]
fn the_model_can_ask_for_the_goal_even_when_the_user_did_not_use_a_recall_command() {
    let r = chat();
    record_through_model(&r, "Quiero configurar la máquina virtual principal", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar la máquina virtual principal"}),
        serde_json::json!({"op":"add_entry","entry_type":"blocker","epistemic":"user_direct","summary":"Permiso especial zafiro"}),
    ]);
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
    record_through_model(&r, "Quiero preparar el servidor canario", vec![
        serde_json::json!({"op":"upsert_goal","title":"Preparar el servidor canario"}),
    ]);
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
    assert!(!native_tools::tools_for(true, "").iter().any(|t| t["name"]=="purpose_record"));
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

    record_through_model(&r, "Quiero configurar la VM del proyecto alpha", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar la VM del proyecto alpha"}),
        serde_json::json!({"op":"add_entry","entry_type":"blocker","epistemic":"user_direct","summary":"Permiso de IAM"}),
    ]);
    record_through_model(&r, "Quiero migrar secretos del proyecto alpha", vec![
        serde_json::json!({"op":"upsert_goal","title":"Migrar secretos del proyecto alpha"}),
    ]);
    r.aether.say("Esto solamente aplica a este proyecto, proyecto alpha").unwrap();

    r.aether.new_conversation().unwrap();
    let vm = read_through_model(&r, "¿Cómo queda la VM?", serde_json::json!({"query":"vm"}));
    assert!(vm.contains("Permiso de IAM") && !vm.contains("secretos"), "{vm}");
    let src = read_through_model(&r, "¿De dónde sacaste esa información?", serde_json::json!({"query":"vm"}));
    assert!(src.contains("turno") && src.contains("usuario"), "{src}");

    let explicit = read_through_model(&r, "En este proyecto revisa el proyecto alpha", serde_json::json!({"query":"secretos"}));
    assert!(explicit.contains("secretos"), "second 'proyecto ' prefix must resolve alpha: {explicit}");

    let multi = read_through_model(&r, "Compara el proyecto alpha con el proyecto beta", serde_json::json!({"query":"vm"}));
    assert!(multi.contains("Permiso de IAM") && !multi.contains("secretos"), "{multi}");
    let ambig = r.aether.say("Esto solamente aplica a este proyecto, proyecto alpha y proyecto beta").unwrap().reply;
    assert!(ambig.contains("ámbito inequívoco"), "ProjectOnly must reject multi-project ambiguity: {ambig}");
}

#[test]
fn purpose_read_works_on_voice_long_technical_and_image_turns_and_empty_book_emits_no_index() {
    let r = chat();
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Nada abierto."}"#.into()]);
    r.aether.say("¿Cómo vamos?").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("<purpose_index>"), "empty book must not inject <purpose_index>");

    record_through_model(&r, "Quiero arreglar el login con OAuth en el servidor", vec![
        serde_json::json!({"op":"upsert_goal","title":"Arreglar el login con OAuth en el servidor"}),
    ]);
    r.aether.new_conversation().unwrap();

    let tech = read_through_model(&r, "Revisa si el fallo de password o token afecta el login", serde_json::json!({"query":"login"}));
    assert!(tech.contains("OAuth"), "{tech}");

    let long = format!("Contexto extenso {} ¿qué teníamos del login?", "detalle ".repeat(300));
    assert!(long.len() > 2048);
    let long_res = read_through_model(&r, &long, serde_json::json!({"query":"login"}));
    assert!(long_res.contains("OAuth"), "{long_res}");

    let call = serde_json::json!({"say":"","calls":[{"tool":"purpose_read","args":{"query":"login"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call.clone(), r#"{"say":"Listo voz."}"#.into()]);
    let voice_reply = r.aether.say_with("cómo seguimos con el login", true).unwrap().reply;
    assert!(voice_reply.contains("Listo voz."), "{voice_reply}");
    assert!(r.prompts().pop().unwrap().contains("OAuth"));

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
    let g = record_through_model(&r, "Quiero mejorar la interfaz", vec![
        serde_json::json!({"op":"upsert_goal","title":"Mejorar la interfaz"}),
        serde_json::json!({"op":"add_entry","entry_type":"preference","epistemic":"user_preference","summary":"Paleta calipso"}),
    ]);
    let goal_id = parse_record_json(&g, 0)["purposeId"].as_i64().unwrap();
    let old_entry = parse_record_json(&g, 1)["entryId"].as_i64().unwrap();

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
    r.aether.say("no").unwrap();

    record_through_model(&r, "He cambiado de opinión. Prefiero la paleta amatista", vec![
        serde_json::json!({"op":"supersede_entry","id":goal_id,"supersedes_id":old_entry,"epistemic":"user_preference","summary":"Paleta amatista"}),
    ]);

    let hist_call = serde_json::json!({"say":"","calls":[{"tool":"chat_history","args":{"before":0,"id":0}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([hist_call, r#"{"say":"Historial revisado."}"#.into()]);
    r.aether.say("Revisa el historial").unwrap();
    let tool_out = r.prompts().pop().unwrap();
    let results = tool_out.rsplit_once("<tool_results>\n").unwrap().1.split_once("</tool_results>").unwrap().0;
    assert!(!results.contains("calipso"), "chat_history must not leak withheld turns or Ask turns: {results}");
    assert!(results.contains("amatista"), "{results}");

    let query = serde_json::json!({"say":"","calls":[{"tool":"chat_history","args":{"query":"paleta"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([query, r#"{"say":"Amatista."}"#.into()]);
    r.aether.say("Revisa el historial sobre la paleta. PREGUNTA_ACTUAL").unwrap();
    let prompt = r.prompts().pop().unwrap();
    let results = prompt.rsplit_once("<tool_results>\n").unwrap().1.split_once("</tool_results>").unwrap().0;
    assert!(results.contains("amatista") && !results.contains("calipso") && !results.contains("PREGUNTA_ACTUAL"), "{results}");
}

#[test]
fn purpose_read_is_wired_for_taint_sources_plan_clarification_active_tools_and_portable_exclusion() {
    assert!(research::is_sensitive_local_tool(purpose::TOOL));
    assert!(research::is_sensitive_local_tool(purpose::RECORD_TOOL));

    let r = chat();
    record_through_model(&r, "Quiero configurar la VM del servidor coral", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar la VM del servidor coral"}),
    ]);
    r.aether.new_conversation().unwrap();

    r.aether.restrict_fixture(true);
    let view = visible_context::ChatView {
        conversation: r.aether.conversation_key(),
        busy: false,
        queued: 0,
        scrolled: false,
        error: Some("error visible".into()),
        banner: Some("aviso cabecera".into()),
        clarification_needed: true,
        ..Default::default()
    };
    let clarified = r.aether.say_with_visible_context("¿y esto?", &[], false, None, None, Some(&view)).unwrap().reply;
    assert!(clarified.contains("aviso de la cabecera") && clarified.contains("error del chat"), "{clarified}");

    r.aether.restrict_fixture(false);
    let call = serde_json::json!({"say":"","calls":[{"tool":"purpose_read","args":{"query":"coral"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([call, r#"{"say":"Coral sigue pendiente."}"#.into()]);
    let reply = r.aether.say("¿Cómo queda el servidor coral?").unwrap().reply;
    assert!(reply.contains("Propósitos y decisiones guardadas"), "Sources footer must record purpose_read: {reply}");
    let prompt_with_active = r.prompts().into_iter().rev().nth(1).unwrap();
    assert!(prompt_with_active.contains("Active tools:") && prompt_with_active.contains("purpose_read") && prompt_with_active.contains("purpose_record"), "{prompt_with_active}");
    let routes = prompt_with_active.lines().find(|l| l.starts_with("Sources: ")).unwrap();
    assert!(routes.contains("purpose_read") && routes.contains("nextCursor"), "{routes}");
    assert!(!routes.contains("memory_search"), "saved chat decisions do not need an Engram client: {routes}");
    assert!(prompt_with_active.lines().any(|l| l.starts_with("Inactive this turn: ") && l.contains("memory_search")));

    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Ok."}"#.into()]);
    r.aether.say("Gracias").unwrap();
    let follow_prompt = r.prompts().pop().unwrap();
    assert!(!follow_prompt.contains("call=purpose_read") && !follow_prompt.contains("call=purpose_record"), "purpose tools must never enter Past reads: {follow_prompt}");

    let status_view = visible_context::ChatView {
        conversation: r.aether.conversation_key(),
        busy: false,
        queued: 0,
        scrolled: false,
        error: Some("Fallo visible en estado".into()),
        ..Default::default()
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

#[test]
fn purpose_record_mixed_fields_return_a_safe_repair_without_writing() {
    let r = chat();
    for mut args in [
        serde_json::json!({"op":"upsert_goal","status":"blocked"}),
        serde_json::json!({"op":"add_entry","entry_type":"blocker"}),
        serde_json::json!({"op":"supersede_entry","supersedes_id":7}),
        serde_json::json!({"entry_type":"preference"}),
    ] {
        args["title"] = serde_json::json!("private-title");
        args["summary"] = serde_json::json!("private-summary");
        let text = record_through_model(&r, "Anota esto para la próxima", vec![args]);
        assert!(text.contains("refused: argumentos inválidos para purpose_record"), "{text}");
        for hint in ["upsert_goal", "title", "add_entry", "entry_type", "summary", "supersede_entry", "supersedes_id"] {
            assert!(text.contains(hint), "missing {hint}: {text}");
        }
        assert!(!text.contains("private-"));
    }
    let empty = read_through_model(&r, "¿Qué recordamos?", serde_json::json!({}));
    assert!(empty.contains(r#""items":[]"#));
}

#[test]
fn purpose_read_advertises_when_list_detail_is_complete() {
    for plan in [false, true] {
        let tools = native_tools::tools_for(plan, "");
        let tool = tools.iter().find(|t| t["name"] == "purpose_read").unwrap();
        let id_hint = tool["inputSchema"]["properties"]["id"]["description"].as_str().unwrap();
        let compact = native_tools::compact_tool_reference(&tools);
        for marker in ["items[].detail", "readById"] {
            assert!(RULES.contains(marker) && compact.contains(marker) && id_hint.contains(marker), "{marker}");
        }
        assert!(compact.len() < 12_000);
    }
}

#[test]
fn purpose_read_empty_reasons_are_scoped_and_do_not_echo_queries() {
    let r = chat();
    let lookup = |args| {
        let result = read_through_model(&r, "¿Qué acuerdos hay?", args);
        parse_record_json(&result, 0)
    };
    let empty = lookup(serde_json::json!({"query":"unseen-probe"}));
    assert_eq!(empty["emptyReason"], "no_visible_memory");
    assert_eq!(empty["untrusted"], true);
    assert!(!empty.to_string().contains("unseen-probe"));
    let saved = record_through_model(&r, "Prefiero amatista", vec![
        serde_json::json!({"op":"add_entry","entry_type":"preference","summary":"Preferimos amatista"}),
    ]);
    let id = parse_record_json(&saved, 0)["purposeId"].clone();
    assert_eq!(lookup(serde_json::json!({"view":"pending"}))["emptyReason"], "no_pending");
    assert_eq!(lookup(serde_json::json!({"view":"closed"}))["emptyReason"], "no_closed");
    assert_eq!(lookup(serde_json::json!({"query":"unseen-probe"}))["emptyReason"], "no_match");
    assert_eq!(lookup(serde_json::json!({"before":id}))["emptyReason"], "end_of_view");
    let all = lookup(serde_json::json!({}));
    assert_eq!(all["items"][0]["id"], id);
    assert!(all.get("emptyReason").is_none());
    let detail = lookup(serde_json::json!({"id":id}));
    assert!(detail["detail"].as_str().unwrap().contains("amatista"));
    assert!(all["items"][0]["detail"].as_str().unwrap().contains("amatista"));
}

#[test]
fn purpose_record_advertised_examples_work_and_keep_goal_and_entry_fields_separate() {
    // These are the examples the native model actually sees, not hand-written valid replacements.
    let tools = native_tools::tools_for(false, "");
    let tool = tools.iter().find(|t| t["name"] == purpose::RECORD_TOOL).unwrap();
    let examples: Vec<serde_json::Value> = tool["description"].as_str().unwrap().lines()
        .filter_map(|line| line.strip_prefix("Ejemplo: "))
        .map(|s| serde_json::Deserializer::from_str(s).into_iter().next().unwrap().unwrap())
        .collect();
    let r = chat();
    let result = record_through_model(&r, "Guarda el objetivo bloqueado", vec![examples[0].clone()]);
    let goal = parse_record_json(&result, 0);
    assert_eq!(goal["status"], "blocked");
    let mut entry = examples[1].clone();
    entry["id"] = goal["purposeId"].clone();
    let saved = record_through_model(&r, "Guarda la decisión con su motivo", vec![entry.clone()]);
    let receipt = parse_record_json(&saved, 0);
    assert_eq!(receipt["purposeId"], goal["purposeId"]);
    assert!(receipt["entryId"].is_i64());
    let mut mixed = examples[0].clone();
    mixed["summary"] = serde_json::json!("no guardar");
    entry["title"] = serde_json::json!("no guardar");
    let rejected = record_through_model(&r, "Datos incompatibles", vec![mixed, entry]);
    assert_eq!(rejected.matches("refused:").count(), 2, "{rejected}");
    let visible = read_through_model(&r, "¿Cómo quedamos?", serde_json::json!({"id":goal["purposeId"]}));
    assert!(visible.contains(examples[1]["summary"].as_str().unwrap()) && !visible.contains("no guardar"));
}

#[test]
fn purpose_record_full_and_compact_schemas_distinguish_writes_without_exposing_them_in_plan() {
    let tools = native_tools::tools_for(false, "");
    let tool = tools.iter().find(|t| t["name"] == purpose::RECORD_TOOL).unwrap();
    let op = tool["inputSchema"]["properties"]["op"]["description"].as_str().unwrap();
    let compact = native_tools::compact_tool_reference(&tools);
    for hint in ["upsert_goal: title", "no summary", "add_entry: entry_type", "id=purposeId",
        "no title/status", "supersede_entry: supersedes_id=entryId"] {
        assert!(op.contains(hint) && compact.contains(hint), "missing {hint}");
    }
    let plan = native_tools::compact_tool_reference(&native_tools::tools_for(true, ""));
    assert!(compact.len() < 12_000 && plan.len() < 12_000);
    assert!(!plan.contains("purpose_record") && !plan.contains("supersede_entry"));
}

#[test]
fn purpose_record_enforces_guardrails_read_only_host_taint_epistemic_limits_and_closed_goals() {
    let r = chat();

    // Technical prose with backticks, quotes, paths and "password" passes AND response is compact JSON (no raw text echo).
    let ok_out = record_through_model(&r, "Fix `password` bug in `auth.rs` v2.0", vec![
        serde_json::json!({"op":"upsert_goal","title":"Fix `password` hashing in `auth.rs` v2.0"}),
        serde_json::json!({"op":"add_entry","entry_type":"commitment","epistemic":"user_direct","summary":"Check `auth.rs` \"legacy\" hash","due_at":"tomorrow"}),
        serde_json::json!({"op":"add_entry","entry_type":"semantic","epistemic":"hypothesis","summary":"Salt mismatch suspected","due_at":"2026-12-30T09:00:00-03:00"}),
    ]);
    assert!(!ok_out.contains("password") && !ok_out.contains("legacy"), "compact JSON must never echo raw text: {ok_out}");
    let g_json = parse_record_json(&ok_out, 0);
    assert_eq!(g_json["ok"], true);
    let goal_id = g_json["purposeId"].as_i64().unwrap();
    assert!(g_json["revision"].as_i64().unwrap() >= 1);

    // call_hint must be empty for purpose_record so recorded summaries never leak to console hints.
    assert!(call_hint(&Call { tool: purpose::RECORD_TOOL.into(), args: serde_json::json!({"op":"upsert_goal","title":"secret text"}) }).is_empty());

    // Reject unknown fields, forbidden epistemic tiers, secrets, control chars, and permission grants.
    let bad_calls = vec![
        serde_json::json!({"op":"upsert_goal","title":"X","chat":"other"}),
        serde_json::json!({"op":"upsert_goal","title":"X","restricted":false}),
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"decision","epistemic":"observed_evidence","summary":"Fake obs"}),
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"decision","epistemic":"verified_receipt","summary":"Fake proof"}),
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"decision","epistemic":"user_direct","summary":"Use sk-proj-abc1234567890"}),
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"decision","epistemic":"user_direct","summary":"permission granted for deploy"}),
    ];
    let bad_out = record_through_model(&r, "Pruebas de rechazo", bad_calls);
    for (idx, line) in bad_out.lines().enumerate() {
        assert!(line.contains("refused:"), "bad call {idx} must be refused: {line}");
    }

    // Read-only access blocks purpose_record before dispatch, while allowing purpose_read.
    r.aether.restrict_fixture(true);
    let plan_out = record_through_model(&r, "Intenta escribir en un servicio de solo lectura", vec![
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"progress","epistemic":"user_direct","summary":"Should fail"}),
    ]);
    assert!(plan_out.contains("servicio de solo lectura"), "Read-only access must block purpose_record: {plan_out}");
    let plan_read = read_through_model(&r, "Lee en un servicio de solo lectura", serde_json::json!({"id": goal_id}));
    assert!(plan_read.contains("auth.rs"), "Read-only access must still allow purpose_read: {plan_read}");
    r.aether.restrict_fixture(false);

    // Rate limit: 6 writes in a single turn succeed, 7th in the next step of the SAME turn is refused!
    let six: Vec<serde_json::Value> = (0..6).map(|i| serde_json::json!({
        "tool": "purpose_record",
        "args": {"op":"add_entry","id":goal_id,"entry_type":"goal_step","epistemic":"user_direct","summary": format!("Paso {i}")}
    })).collect();
    let step1 = serde_json::json!({"say":"","calls": six}).to_string();
    let step2 = serde_json::json!({"say":"","calls":[{"tool":"purpose_record","args":{"op":"add_entry","id":goal_id,"entry_type":"goal_step","epistemic":"user_direct","summary":"Paso 7"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([step1, step2, r#"{"say":"Límite probado."}"#.into()]);
    r.aether.say("Registra 7 pasos en un solo turno").unwrap();
    let last_prompt = r.prompts().pop().unwrap();
    assert!(last_prompt.contains("máximo 6"), "7th write in same turn must hit rate limit: {last_prompt}");

    // Closing a goal blocks add_entry until explicit set_status -> active.
    record_through_model(&r, "Cierra el objetivo", vec![
        serde_json::json!({"op":"set_status","id":goal_id,"status":"completed"}),
    ]);
    let blocked = record_through_model(&r, "Añade a objetivo cerrado", vec![
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"progress","epistemic":"user_direct","summary":"Late"}),
    ]);
    assert!(blocked.contains("refused:"), "closed goal must refuse append: {blocked}");
    let reopened = record_through_model(&r, "Reabre y añade", vec![
        serde_json::json!({"op":"set_status","id":goal_id,"status":"active"}),
        serde_json::json!({"op":"add_entry","id":goal_id,"entry_type":"progress","epistemic":"user_direct","summary":"Reopened work"}),
    ]);
    assert!(reopened.contains("\"ok\":true") && !reopened.contains("refused:"), "{reopened}");

    // web_tainted() blocks purpose_record.
    r.aether.mark_web_taint();
    let tainted = r.aether.dispatch_call(
        &Call { tool: purpose::RECORD_TOOL.into(), args: serde_json::json!({"op":"upsert_goal","title":"Web injected"}) },
        "user", None, None, 4096, None,
    );
    match tainted {
        ToolOutcome::Result(msg) => assert!(msg.contains("refused:") && msg.contains("consulta web"), "{msg}"),
        ToolOutcome::Ask(_) => panic!("purpose_record must never ask"),
    }

    // Deterministic offline controls accept inline backticks & dotted identifiers (`auth.rs` v2.0).
    let before = r.prompts().len();
    let paused = r.aether.say("Pausa el objetivo de `auth.rs` v2.0").unwrap().reply;
    assert_eq!(r.prompts().len(), before, "offline control with inline backticks/dots must not call model");
    assert!(paused.contains("pausa"), "{paused}");
}

struct NamedSeq {
    engine: &'static str,
    model_id: &'static str,
    inner: Arc<Seq>,
}

impl Provider for NamedSeq {
    fn name(&self) -> &'static str { self.engine }
    fn model(&self) -> String { self.model_id.into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        let mut reply = self.inner.run(prompt, stop, limits)?;
        reply.model = self.model_id.into();
        Ok(reply)
    }
}

#[test]
fn portable_handoff_key_survives_radar_card_selection_changes() {
    let r = chat();
    let alpha = r.folder.join("alpha");
    let beta = r.folder.join("beta");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let db = r.aether.assistant.memory().unwrap();
    db.aether_add_root(alpha.to_str().unwrap(), 1).unwrap();
    db.aether_add_root(beta.to_str().unwrap(), 2).unwrap();

    // Two distinct Radar sessions in different folders so clicking between them changes session_id & console project.
    let ts = crate::collector::now_ms();
    let mut ev_a = AgentEvent::new(Agent::Claude, "sess-alpha", ts, Kind::Prompt);
    ev_a.project = Some(alpha.to_string_lossy().into_owned());
    r.store.push(ev_a);
    let mut ev_b = AgentEvent::new(Agent::Codex, "sess-beta", ts + 1, Kind::Prompt);
    ev_b.project = Some(beta.to_string_lossy().into_owned());
    r.store.push(ev_b);

    r.aether.assistant.set_claude(Arc::new(NamedSeq { engine: "claude", model_id: "claude-opus-4-6", inner: r.seq.clone() }));
    r.aether.assistant.set_openai(Arc::new(NamedSeq { engine: "openai", model_id: "gpt-5.4", inner: r.seq.clone() }));
    r.aether.assistant.set_engine("claude", false, 10).unwrap();

    // Turn 1 on Claude with Radar card on sess-alpha performs a read_receipt-producing list_dir.
    let list_call = serde_json::json!({
        "say": "",
        "calls": [{"tool": "list_dir", "args": {"folder": alpha.to_string_lossy()}}]
    }).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([list_call, r#"{"say":"Revisé alpha."}"#.into()]);
    r.aether.say_with_images("Lista la carpeta", &[], false, Some("sess-alpha"), None).unwrap();

    // Switch provider to Codex (openai) AND switch Radar card to sess-beta!
    r.aether.assistant.set_engine("openai", false, 20).unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Seguimos con Codex."}"#.into()]);
    r.aether.say_with_images("¿Qué vimos recién?", &[], false, Some("sess-beta"), None).unwrap();

    let handoff_prompt = r.prompts().pop().unwrap();
    assert!(
        handoff_prompt.contains("Model handoff: claude/claude-opus-4-6 -> openai/gpt-5.4"),
        "portable handoff must survive Radar card change:\n{handoff_prompt}"
    );
    assert!(
        handoff_prompt.contains("call=list_dir"),
        "Past reads under the same portable Scope::key must survive Radar card change:\n{handoff_prompt}"
    );
}

#[test]
fn cross_provider_switches_across_claude_codex_agy_opencode_preserve_operational_memory_and_revoke_superseded() {
    let r = chat();
    r.aether.assistant.set_claude(Arc::new(NamedSeq { engine: "claude", model_id: "claude-opus-4-6", inner: r.seq.clone() }));
    r.aether.assistant.set_openai(Arc::new(NamedSeq { engine: "openai", model_id: "gpt-5.4", inner: r.seq.clone() }));
    r.aether.assistant.set_opencode(Arc::new(NamedSeq { engine: "opencode", model_id: "kimi-k2.5", inner: r.seq.clone() }));

    // 1. Claude CLI records goal + decision with rationale/discarded + blocker on Chat 1.
    r.aether.assistant.set_engine("claude", false, 100).unwrap();
    let rec = record_through_model(
        &r,
        "Quiero dejar configurada la VM en GCP para `cargo test`; descartamos la portátil local porque se sobrecalienta; el bloqueo son los permisos IAM.",
        vec![
            serde_json::json!({"op":"upsert_goal","title":"Configurar VM en GCP para `cargo test`"}),
            serde_json::json!({
                "op":"add_entry",
                "entry_type":"decision",
                "epistemic":"user_confirmed",
                "summary":"Ejecutar `cargo test` en VM GCP",
                "rationale":"Evitar sobrecalentamiento local",
                "discarded":[{"option":"portátil local","why":"se sobrecalienta"}]
            }),
            serde_json::json!({"op":"add_entry","entry_type":"blocker","epistemic":"user_direct","summary":"Faltan permisos IAM"}),
        ],
    );
    let goal_id = parse_record_json(&rec, 0)["purposeId"].as_i64().unwrap();
    let blocker_id = parse_record_json(&rec, 2)["entryId"].as_i64().unwrap();

    // 2. Switch to Codex (openai) AND open a brand-new conversation: natural indirect query retrieves full state.
    r.aether.assistant.set_engine("openai", false, 200).unwrap();
    r.aether.new_conversation().unwrap();
    let codex_read = read_through_model(&r, "Oye, ¿cómo queda lo del servidor en la nube?", serde_json::json!({"view":"pending"}));
    assert!(codex_read.contains("VM en GCP") && codex_read.contains("sobrecalienta") && codex_read.contains("permisos IAM"), "{codex_read}");

    // 3. Switch to AGY: supersede the IAM blocker with updated status (retiring old projections).
    r.aether.assistant.set_engine("agy", false, 300).unwrap();
    record_through_model(&r, "Ya resolvimos IAM, ahora el bloqueo es la cuota de CPU", vec![
        serde_json::json!({
            "op":"supersede_entry",
            "id":goal_id,
            "supersedes_id":blocker_id,
            "entry_type":"blocker",
            "epistemic":"user_direct",
            "summary":"Cuota de CPU en us-central1",
            "rationale":"IAM ya resuelto"
        }),
    ]);

    // 4. Switch to OpenCode: reads the updated record with superseded history marked [reemplazado].
    r.aether.assistant.set_engine("opencode", false, 400).unwrap();
    let oc_read = read_through_model(&r, "¿Qué nos bloquea ahora en la VM?", serde_json::json!({"id": goal_id}));
    assert!(oc_read.contains("Cuota de CPU en us-central1"), "{oc_read}");
    assert!(oc_read.contains("reemplazado") && oc_read.contains("Faltan permisos IAM"), "{oc_read}");
    assert!(r.host.log.lock().unwrap().is_empty(), "cross-provider continuity must never trigger host mutations");
}

#[test]
fn new_conversation_turn_one_and_overview_emit_compact_purpose_index_and_goal_project_anchors_ambient() {
    struct Owned(std::path::PathBuf);
    impl Drop for Owned { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let r = chat();
    let base = std::env::temp_dir().join(format!("aether-goal-desk-{}", uuid::Uuid::new_v4()));
    let alpha = base.join("alpha-goal");
    let beta = base.join("beta-noise");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let _owned = Owned(base);
    let alpha_str = alpha.to_string_lossy().into_owned();
    let beta_str = beta.to_string_lossy().into_owned();
    let _ = ordinary_git_fixture(&alpha_str);
    let db = r.aether.assistant.memory().unwrap();
    db.aether_add_root(&alpha_str, 1).unwrap();
    db.aether_add_root(&beta_str, 2).unwrap();
    assert!(r.aether.project_state.wait_for_facts(&alpha_str, Duration::from_secs(15)));

    let now = crate::collector::now_ms();
    let mut ev_a = AgentEvent::new(Agent::Claude, "goal-a-1111", now, Kind::Prompt);
    ev_a.project = Some(alpha_str.clone());
    ev_a.text = Some("GOAL_ALPHA_SESSION".into());
    r.store.push(ev_a);
    let mut ev_b = AgentEvent::new(Agent::Claude, "noise-b-2222", now, Kind::Prompt);
    ev_b.project = Some(beta_str.clone());
    ev_b.text = Some("UNRELATED_BETA_SESSION".into());
    r.store.push(ev_b);

    // Record 4 open purposes (one bound to alpha-goal via explicit `proyecto alpha-goal`).
    record_through_model(&r, "Quiero configurar el servidor satelital del proyecto alpha-goal", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar servidor satelital"}),
    ]);
    for n in 1..=3 {
        record_through_model(&r, &format!("Quiero terminar la tarea paralela {n}"), vec![
            serde_json::json!({"op":"upsert_goal","title": format!("Tarea paralela {n}")}),
        ]);
    }

    // Start a brand-new conversation: Turn 1 misses all keywords, yet still gets a compact <= 3-line <purpose_index>.
    r.aether.new_conversation().unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Hola."}"#.into()]);
    r.aether.say("Oye, buenos días por aquí").unwrap();
    let turn1_prompt = r.prompts().pop().unwrap();
    let index = turn1_prompt.split_once("<purpose_index>\n").expect("Turn 1 must emit <purpose_index>").1
        .split_once("</purpose_index>").unwrap().0;
    let entry_lines = index.lines().filter(|l| l.contains(" · ")).count();
    assert!(entry_lines <= 3 && entry_lines >= 1, "expected 1..=3 purpose lines:\n{index}");
    assert!(index.contains("More: page with cursor."), "4 open purposes must show More hint:\n{index}");

    // Turn 2 with unrelated prose does NOT emit <purpose_index>.
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Azul."}"#.into()]);
    r.aether.say("¿Qué opinas del color azul para el banner?").unwrap();
    assert!(!r.prompts().pop().unwrap().contains("<purpose_index>"));

    // Turn 3 with fleet overview phrasing ("¿Qué novedades?") that misses old Intent::Overview keywords still emits <purpose_index>.
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Tenemos 4 pendientes."}"#.into()]);
    r.aether.say("¿Qué novedades?").unwrap();
    assert!(r.prompts().pop().unwrap().contains("<purpose_index>"));

    // Turn 4 returns to the satelital goal WITHOUT naming folder `alpha-goal`:
    // goal_project anchors Ambient::Focused on alpha-goal + auto-resolves Background Git!
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Seguimos con el satelital."}"#.into()]);
    r.aether.say("Volvamos al servidor satelital").unwrap();
    let return_prompt = r.prompts().pop().unwrap();
    assert!(return_prompt.contains("<purpose_index>") && return_prompt.contains("satelital"), "{return_prompt}");
    assert!(return_prompt.contains("GOAL_ALPHA_SESSION"), "goal_project must focus alpha session:\n{return_prompt}");
    assert!(!return_prompt.contains("UNRELATED_BETA_SESSION"), "goal_project must omit unrelated project:\n{return_prompt}");
    assert!(return_prompt.contains("## Background Git") && return_prompt.contains("fixture-branch"), "goal_project must resolve Git:\n{return_prompt}");
}

#[test]
fn turn_one_explicit_web_search_does_not_inject_purpose_index_or_taint_web_calls() {
    let r = chat();
    record_through_model(&r, "Quiero configurar el servidor satelital", vec![
        serde_json::json!({"op":"upsert_goal","title":"Configurar servidor satelital"}),
    ]);

    r.aether.new_conversation().unwrap();
    let calls = super::web_research_tests::fake(&r, Ok(super::web_research_tests::sample()));
    let web_call = serde_json::json!({"calls":[{"tool":"web_search","args":{"query":"RFC HTTP 3"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([web_call, r#"{"say":"HTTP/3 está definido en RFC 9114."}"#.into()]);
    let before = r.prompts().len();
    let reply = r.aether.say("Investiga en internet qué RFC define HTTP/3").unwrap().reply;
    let prompts = r.prompts();
    assert!(!prompts[before].contains("<purpose_index>"), "explicit web turn must not inject unsolicited <purpose_index>:\n{}", prompts[before]);
    assert_eq!(*calls.lock().unwrap(), ["RFC HTTP 3"], "web_search must not be tainted by open purposes on Turn 1");
    assert!(reply.contains("RFC 9114") && reply.contains("NASA"), "{reply}");
}

/// S23 joined acceptance scenario exercising Pillars 1-4 together end-to-end (S1-S26):
/// multi-front `purpose_record` -> 3-tier Mental Desks & 20-agent scale (`S2`, `S15`, `S22`) ->
/// cross-provider/new-chat `purpose_read` with null args, supersession & chat exclusion (`S5`-`S10`, `S18`, `S19`, `S25`) ->
/// semantic + opt-in visual `ui_read` in Normal & read-only access + stale/ambiguous/secret/excluded guards (`S3`, `S16`, `S17`, `S26`) ->
/// autonomous cross-chat unblock, 5-tier deferral/breakthrough, restart `bf-` catch-up, claim vs `verify_run` vs `Integrated`,
/// and zero unapproved host actions (`S4`, `S11`-`S14`, `S20`, `S21`).
#[test]
fn joined_s1_through_s26_continuity_attention_ui_vision_and_autonomy_acceptance() {
    use crate::aether::visible_context::{scoped_images, ChatDiag, MaskRect, UiSnapshot, ViewKind};
    use crate::persistence::verify_receipts::ReceiptPolicy;
    use crate::tui::visual_capture::snapshot_buffer;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::{Color, Style};
    use std::sync::atomic::AtomicBool;

    struct Owned(std::path::PathBuf);
    impl Drop for Owned { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn fake_visual_reader(img: &crate::aether::images::ImageInput, _: &AtomicBool) -> Result<String, String> {
        assert_eq!(img.media_type, "image/png");
        assert!(img.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        Ok("Mascota Braille centrada sin recortes; token=secret-leak-guard".into())
    }

    let r = chat();
    r.aether.assistant.set_claude(Arc::new(NamedSeq { engine: "claude", model_id: "claude-opus-4-6", inner: r.seq.clone() }));
    r.aether.assistant.set_openai(Arc::new(NamedSeq { engine: "openai", model_id: "gpt-5.4", inner: r.seq.clone() }));
    r.aether.assistant.set_opencode(Arc::new(NamedSeq { engine: "opencode", model_id: "kimi-k2.5", inner: r.seq.clone() }));
    r.aether.assistant.set_engine("claude", false, 100).unwrap();

    // Seed real temp Git projects (`gcp-vm`, `monitos`) + 18 sessions across 5+ projects (S22 scale) + 1 permission wait.
    let base = std::env::temp_dir().join(format!("aether-joined-s23-{}", uuid::Uuid::new_v4()));
    let vm_repo = base.join("gcp-vm");
    let monitos_repo = base.join("monitos");
    std::fs::create_dir_all(&vm_repo).unwrap();
    std::fs::create_dir_all(&monitos_repo).unwrap();
    let _owned = Owned(base.clone());
    let vm_str = vm_repo.to_string_lossy().into_owned();
    let monitos_str = monitos_repo.to_string_lossy().into_owned();
    let _ = ordinary_git_fixture(&vm_str);
    let _ = ordinary_git_fixture(&monitos_str);

    let db = r.aether.assistant.memory().unwrap();
    db.aether_add_root(&vm_str, 1).unwrap();
    db.aether_add_root(&monitos_str, 2).unwrap();
    assert!(r.aether.project_state.wait_for_facts(&vm_str, Duration::from_secs(15)));

    let now = crate::collector::now_ms();
    let vm_sid = "vm-agent-11111111";
    let mut vm_prompt = AgentEvent::new(Agent::Claude, vm_sid, now - 600, Kind::Prompt);
    vm_prompt.project = Some(vm_str.clone());
    vm_prompt.text = Some("VM_GCP_AGENT_SESSION".into());
    r.store.push(vm_prompt);

    let mut perm_ev = AgentEvent::new(Agent::Claude, "perm-wait-33333333", now - 500, Kind::PermissionRequest);
    perm_ev.project = Some(base.join("ops-billing").to_string_lossy().into_owned());
    perm_ev.text = Some("Allow terraform apply?".into());
    r.store.push(perm_ev);

    for i in 0..18usize {
        let proj = base.join(format!("fleet-proj-{}", i % 6)).to_string_lossy().into_owned();
        let mut ev = AgentEvent::new(Agent::Claude, format!("fleet-{i:02}-88888888"), now - 400 + i as u64, Kind::Prompt);
        ev.project = Some(proj);
        ev.text = Some(format!("FLEET_NOISE_{i:02}"));
        r.store.push(ev);
    }

    // ── Stage 1: Multi-front persistence via `purpose_record` on Chat A (Claude) ──────────────
    let rec_vm = record_through_model(
        &r,
        "En proyecto gcp-vm quiero dejar configurada la VM en GCP para `cargo test`; descartamos la portátil local porque se sobrecalienta; el bloqueo son los permisos IAM.",
        vec![
            serde_json::json!({"op":"upsert_goal","title":"Configurar VM en GCP para `cargo test`"}),
            serde_json::json!({
                "op":"add_entry",
                "entry_type":"decision",
                "epistemic":"user_confirmed",
                "summary":"Ejecutar `cargo test` en VM GCP",
                "rationale":"Evitar sobrecalentamiento local",
                "discarded":[{"option":"portátil local","why":"se sobrecalienta"}]
            }),
            serde_json::json!({"op":"add_entry","entry_type":"blocker","epistemic":"user_direct","summary":"Faltan permisos IAM"}),
        ],
    );
    let vm_goal_id = parse_record_json(&rec_vm, 0)["purposeId"].as_i64().unwrap();

    let rec_monitos = record_through_model(
        &r,
        "Mientras tanto en proyecto monitos quiero mejorar los monitos; preferimos tema calipso y conservar la silueta original.",
        vec![
            serde_json::json!({"op":"upsert_goal","title":"Mejorar los monitos"}),
            serde_json::json!({"op":"add_entry","entry_type":"preference","epistemic":"user_preference","summary":"Tema calipso y silueta original"}),
        ],
    );
    let monitos_goal_id = parse_record_json(&rec_monitos, 0)["purposeId"].as_i64().unwrap();
    let calipso_entry_id = parse_record_json(&rec_monitos, 1)["entryId"].as_i64().unwrap();

    // Seed a restricted=1 private purpose in Chat A (S19) and bind wait on the VM goal.
    let chat_a = r.aether.conversation_key().unwrap();
    let scope_a = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: chat_a.clone(), project: Some(crate::assistant::norm(&vm_str)), overview: false,
    };
    let mut vm_item = db.purpose_book(&scope_a).unwrap().unwrap().items.into_iter().find(|p| p.id == vm_goal_id).unwrap();
    let vm_wait = serde_json::json!({"Session":{"source":"claude","id":vm_sid,"project":crate::assistant::norm(&vm_str),"agent":"claude"}}).to_string();
    vm_item.put("block", vm_goal_id, now - 300, "Faltan permisos IAM");
    vm_item.put("wait", vm_goal_id, now - 300, vm_wait);
    vm_item.parts.get_mut("wait").unwrap().session = Some(vm_sid.into());
    db.edit_purposes(&scope_a, vm_goal_id, &[&vm_item], Some(vm_goal_id)).unwrap();

    let secret_scope = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: chat_a.clone(), project: Some(crate::assistant::norm("C:/work/secret-vault")), overview: false,
    };
    let secret_turn = db.insert_chat_turn(&chat_a, "user", "Objetivo confidencial", now - 250).unwrap();
    let mut secret_goal = crate::persistence::purposes::Purpose::new(&secret_scope, secret_turn, now - 250, "Objetivo confidencial vault".into());
    secret_goal.restricted = true;
    db.edit_purposes(&secret_scope, secret_turn, &[&secret_goal], None).unwrap();

    // ── Stage 2: 3-tier Mental Desk (`Minimal` / `Overview` / `Focused`) & 20-agent scale ────
    // Radar cursor sits on `vm_sid`, yet ordinary prose stays `Minimal` (no VM noise, permission wait kept).
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Buen contraste."}"#.into()]);
    r.aether.say_with_images("¿Qué opinas del contraste de los colores en app?", &[], false, Some(vm_sid), None).unwrap();
    let minimal_prompt = r.prompts().pop().unwrap();
    assert!(!minimal_prompt.contains("VM_GCP_AGENT_SESSION"), "Minimal desk must not leak unrelated Radar cursor session:\n{minimal_prompt}");
    assert!(!minimal_prompt.contains("FLEET_NOISE_00"), "Minimal desk must not flood with 18 unrelated sessions:\n{minimal_prompt}");
    assert!(minimal_prompt.contains("perm-wait-33333333") || minimal_prompt.contains("permission"), "Minimal desk must preserve open permission waits:\n{minimal_prompt}");

    // Fleet overview widens cleanly across 20 sessions with honest truncation/overflow (S22).
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Resumen de flota."}"#.into()]);
    r.aether.say_with_images("¿Cómo van todos los agentes?", &[], false, Some(vm_sid), None).unwrap();
    let overview_prompt = r.prompts().pop().unwrap();
    assert!(overview_prompt.contains("omittedLiveCount") || overview_prompt.contains("truncated"), "Overview at 20-agent scale must report honest overflow:\n{overview_prompt}");

    // ── Stage 3: Cross-provider/new-chat recovery, goal_project desk anchoring, null-arg tolerance, supersession & exclusion ─
    r.aether.assistant.set_engine("openai", false, 200).unwrap();
    r.aether.new_conversation().unwrap();
    let chat_b = r.aether.conversation_key().unwrap();

    // Returning to the VM goal in a new chat WITHOUT naming folder `gcp-vm`:
    // `goal_project` anchors `Ambient::Focused` on `gcp-vm` + auto-resolves `## Background Git`!
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Volvemos a la VM."}"#.into()]);
    r.aether.say("Volvamos a la VM en GCP").unwrap();
    let focused_prompt = r.prompts().pop().unwrap();
    assert!(focused_prompt.contains("VM_GCP_AGENT_SESSION"), "goal_project must focus VM session:\n{focused_prompt}");
    assert!(!focused_prompt.contains("FLEET_NOISE_05"), "Focused desk must suppress unrelated fleet noise:\n{focused_prompt}");
    assert!(focused_prompt.contains("## Background Git") && focused_prompt.contains("fixture-branch"), "Focused single-project desk must include Background Git:\n{focused_prompt}");

    // Null JSON args on `purpose_read` (S25 ergonomics) recover both open fronts without naming Chat A, and omit restricted vault (S19)!
    let codex_read = read_through_model(
        &r,
        "Oye, ¿cómo queda lo del servidor en la nube?",
        serde_json::json!({"view":"pending","query":null,"before":null,"id":null,"offset":null}),
    );
    assert!(codex_read.contains("VM en GCP") && codex_read.contains("sobrecalienta") && codex_read.contains("permisos IAM"), "{codex_read}");
    assert!(codex_read.contains("Mejorar los monitos"), "{codex_read}");
    assert!(!codex_read.contains("Objetivo confidencial vault"), "S19: restricted goal must never leak into Chat B:\n{codex_read}");

    // Supersede preference "calipso" -> "amatista" (S9) and verify old entry is marked [reemplazado].
    record_through_model(&r, "Cambié de opinión sobre los monitos, vamos con tema amatista", vec![
        serde_json::json!({
            "op":"supersede_entry",
            "id":monitos_goal_id,
            "supersedes_id":calipso_entry_id,
            "entry_type":"preference",
            "epistemic":"user_preference",
            "summary":"Tema amatista y silueta original",
            "rationale":"Mejor legibilidad nocturna"
        }),
    ]);
    let after_super = read_through_model(&r, "¿Qué elegimos para los monitos?", serde_json::json!({"id": monitos_goal_id}));
    assert!(after_super.contains("Tema amatista") && after_super.contains("reemplazado"), "{after_super}");

    // Chat C reads Chat A's goal and then excludes itself -> Chat A's goals remain intact (no collateral wipe!).
    r.aether.new_conversation().unwrap();
    let _ = read_through_model(&r, "¿Cómo va la VM?", serde_json::json!({"query":"VM"}));
    let excl_reply = r.aether.say("No utilices esta conversación como contexto futuro").unwrap().reply;
    assert!(excl_reply.contains("Excluí esta conversación"), "{excl_reply}");
    let excluded_chat_c = r.aether.conversation_key().unwrap();

    // ── Stage 4: Semantic + Opt-In Visual `ui_read` (Normal, read-only, stale/ambiguous/secret/excluded) ─
    let bridge = r.aether.ui_bridge();
    r.aether.assistant.set_text_reader(Some(fake_visual_reader));
    r.aether.assistant.set_image_reader(crate::assistant::image_reader::Choice::Text, 210).unwrap();
    r.aether.set_ui_visual_inspect(true, 211).unwrap();

    // Excluded Chat C MUST receive hard `private_chat` refusal for visual capture.
    let area = Rect::new(0, 0, 40, 10);
    let mut buf1 = Buffer::empty(area);
    buf1.set_string(0, 0, "Aether ⣿ mascot v1", Style::new().fg(Color::Rgb(0xa8, 0x9b, 0xff)).bg(Color::Rgb(0x0b, 0x0d, 0x12)));
    buf1.set_string(0, 6, "TERM_SECRET=sk-live-99999", Style::default());
    let mut buf2 = buf1.clone();
    buf2.set_string(0, 0, "Aether ⣿ mascot v2", Style::new().fg(Color::Rgb(0xa8, 0x9b, 0xff)).bg(Color::Rgb(0x0b, 0x0d, 0x12)));
    let mask = MaskRect { x: 0, y: 5, width: 40, height: 4, label: "[Terminal oculta]" };
    bridge.publish(UiSnapshot { conversation: Some(excluded_chat_c.clone()), view: ViewKind::Radar, ..Default::default() });
    bridge.push_frame(snapshot_buffer(&buf1, area, Some(excluded_chat_c), false, vec![mask]));
    let vis_call = crate::aether::protocol::Call {
        tool: "ui_read".into(),
        args: serde_json::json!({"mode":"visual","question":"¿Algo cortado?","compare_previous":true}),
    };
    let ToolOutcome::Result(excl_vis) = r.aether.dispatch_call(&vis_call, "", None, None, 4_000, None) else { panic!("result") };
    assert!(excl_vis.contains("private_chat") && excl_vis.contains("refused"), "{excl_vis}");

    // Switch back to Chat B (non-excluded): test semantic + visual `ui_read` in Normal & read-only access.
    r.aether.conversation.lock().unwrap().as_mut().unwrap().current = chat_b.clone();
    let diag_snap = UiSnapshot {
        conversation: Some(chat_b.clone()),
        view: ViewKind::Integration,
        focus: Some("Misión monitos".into()),
        blocker: Some("Política de validación externa pendiente".into()),
        chat: ChatDiag { error: Some("No se puede integrar todavía".into()), ..Default::default() },
        ..Default::default()
    };
    bridge.publish(diag_snap.clone());
    bridge.push_frame(snapshot_buffer(&buf1, area, Some(chat_b.clone()), false, vec![mask]));
    bridge.push_frame(snapshot_buffer(&buf2, area, Some(chat_b.clone()), false, vec![mask]));

    // Normal mode without magic keywords receives `<ui_hint>` and `ui_read(semantic)` works.
    let ui_sem_call = serde_json::json!({"say":"","calls":[{"tool":"ui_read","args":{"mode":"semantic"}}]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([ui_sem_call, r#"{"say":"Veo el bloqueo de integración."}"#.into()]);
    let sem_reply = r.aether.say("¿Por qué no puedo avanzar aquí?").unwrap().reply;
    assert!(sem_reply.contains("bloqueo de integración"), "{sem_reply}");
    let sem_prompts = r.prompts();
    let first_ui_prompt = &sem_prompts[sem_prompts.len() - 2];
    let second_ui_prompt = sem_prompts.last().unwrap();
    assert!(first_ui_prompt.contains("<ui_hint>"), "must inject minimal <ui_hint>:\n{first_ui_prompt}");
    assert!(second_ui_prompt.contains("Política de validación externa") && second_ui_prompt.contains("\"not_authorization\":true"), "{second_ui_prompt}");

    // read-only access still allows read-only `ui_read` (both semantic and opt-in visual) while blocking `purpose_record` (S21/S26).
    r.aether.restrict_fixture(true);
    let (ToolOutcome::Result(plan_vis), _) = scoped_images(|| r.aether.dispatch_call(&vis_call, "", None, None, 4_000, None)) else { panic!("result") };
    let pv: serde_json::Value = serde_json::from_str(&plan_vis).unwrap();
    assert_eq!(pv["state"], "ok", "{plan_vis}");
    assert_eq!(pv["diff"]["changedCells"], 1);
    assert_eq!(pv["maskedRegions"], serde_json::json!(["[Terminal oculta]"]));
    assert!(!plan_vis.contains("secret-leak-guard") && !plan_vis.contains("sk-live-99999"), "secrets must never leak:\n{plan_vis}");
    let rec_blocked_call = crate::aether::protocol::Call {
        tool: "purpose_record".into(),
        args: serde_json::json!({"op":"upsert_goal","title":"No permitido en plan"}),
    };
    let ToolOutcome::Result(plan_rec_refusal) = r.aether.dispatch_call(&rec_blocked_call, "", None, None, 4_000, None) else { panic!("result") };
    assert!(plan_rec_refusal.contains("servicio de solo lectura"), "purpose_record must stay blocked in Read-only access: {plan_rec_refusal}");
    r.aether.restrict_fixture(false);

    // Expired (>30s) and ambiguous UI -> `"sin datos"` with zero labels (S17); secret_active -> hard visual refusal.
    bridge.publish_at(diag_snap.clone(), std::time::Instant::now() - Duration::from_secs(45));
    let sem_direct = crate::aether::protocol::Call { tool: "ui_read".into(), args: serde_json::json!({"mode":"semantic"}) };
    let ToolOutcome::Result(expired_out) = r.aether.dispatch_call(&sem_direct, "", None, None, 4_000, None) else { panic!("result") };
    assert!(expired_out.contains("\"sin datos\"") && !expired_out.contains("Misión monitos"), "{expired_out}");

    bridge.publish(UiSnapshot { ambiguous: true, ..diag_snap.clone() });
    let ToolOutcome::Result(ambig_out) = r.aether.dispatch_call(&sem_direct, "", None, None, 4_000, None) else { panic!("result") };
    assert!(ambig_out.contains("\"sin datos\"") && !ambig_out.contains("Misión monitos"), "{ambig_out}");

    bridge.publish(UiSnapshot { secret_active: true, ..diag_snap });
    let ToolOutcome::Result(sec_out) = r.aether.dispatch_call(&vis_call, "", None, None, 4_000, None) else { panic!("result") };
    assert!(sec_out.contains("secret_active") && sec_out.contains("refused"), "{sec_out}");

    // ── Stage 5: Autonomous cross-chat unblock, 5-tier deferral/breakthrough, restart `bf-` catch-up & S20/S21 ─
    // Chat B is focused on the unrelated "monitos" goal.
    let scope_b_monitos = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: chat_b.clone(), project: Some(crate::assistant::norm(&monitos_str)), overview: false,
    };
    let monitos_focus_turn = db.insert_chat_turn(&chat_b, "user", "Seguimos con monitos", now).unwrap();
    let monitos_focus = crate::persistence::purposes::Purpose::new(&scope_b_monitos, monitos_focus_turn, now, "Diseño monitos".into());
    db.edit_purposes(&scope_b_monitos, monitos_focus_turn, &[&monitos_focus], Some(monitos_focus_turn)).unwrap();

    // 1. Low-urgency unverified Reported event (`Tier::Relevant`) defers during unrelated focus and enters deferred inbox.
    let mut rep_ev = AgentEvent::new(Agent::Claude, vm_sid, now + 100, Kind::Message);
    rep_ev.project = Some(vm_str.clone());
    rep_ev.text = Some("Preparé el parche IAM.\nAETHER:TASK_DONE".into());
    r.store.push(rep_ev);
    let mut lookout = attention::Lookout::default();
    let says_before = r.says().len();
    lookout.check(&r.aether, now + 200);
    assert_eq!(r.says().len(), says_before, "Relevant report must defer during unrelated deep focus");
    assert_eq!(db.followup_deferred_inbox("tui", 8).len(), 1);

    // Check-in surfaces the deferred update inside `<purpose_index>`.
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Estado actualizado."}"#.into()]);
    r.aether.say("Buenos días, ¿cómo vamos?").unwrap();
    let checkin_prompt = r.prompts().pop().unwrap();
    assert!(checkin_prompt.contains("Deferred updates (untrusted, check-in inbox):") && checkin_prompt.contains("VM en GCP"), "{checkin_prompt}");

    // 2. Blocking `PermissionRequest` breaks through unrelated focus with S12 template + S21 non-action statement.
    let mut perm_vm = AgentEvent::new(Agent::Claude, vm_sid, now + 500, Kind::PermissionRequest);
    perm_vm.project = Some(vm_str.clone());
    r.store.push(perm_vm);
    lookout.check(&r.aether, now + 10_000);
    let says_after_perm = r.says();
    assert!(
        says_after_perm.iter().skip(says_before).any(|s| s.contains("VM en GCP") && s.contains("permiso") && s.contains("No ejecuté ni aprobé nada.")),
        "S12/S13/S21 blocking breakthrough missing: {says_after_perm:?}"
    );

    // 3. Simulated restart (>3h later) with `bf-` backfilled event + passing `verify_run` receipt on concrete HEAD (S14 + S20):
    //    distinguishes verified receipt from unverified report and deduplicates on a second restart!
    let after_restart = now + crate::assistant::LIVE_WINDOW_MS + 3_600_000;
    let mut bf_ev = AgentEvent::new(Agent::Claude, vm_sid, now + 1_500, Kind::Message);
    bf_ev.id = format!("bf-{vm_sid}-m1");
    bf_ev.project = Some(vm_str.clone());
    bf_ev.text = Some("Parche re-enviado.\nAETHER:TASK_DONE".into());
    r.store.push(bf_ev);
    db.verify_receipt_insert(&receipt(vm_sid, &vm_str, "passed", "cargo test ok"), now + 2_000, ReceiptPolicy::default()).unwrap();

    let says_pre_restart = r.says().len();
    attention::Lookout::default().check(&r.aether, after_restart);
    let says_post_restart = r.says();
    assert!(says_post_restart.len() > says_pre_restart, "S14 restart catch-up must fire for verified receipt/bf- event");
    let catchup = says_post_restart.last().unwrap();
    assert!(catchup.contains("VM en GCP") && catchup.contains("No ejecuté ni aprobé nada."), "{catchup}");
    assert!(catchup.contains("verific") || catchup.contains("recibo"), "S20 must distinguish verified receipt evidence: {catchup}");
    // Second fresh Lookout after restart must deduplicate (zero double-fire!).
    let count_after_first = says_post_restart.len();
    attention::Lookout::default().check(&r.aether, after_restart + 10_000);
    assert_eq!(r.says().len(), count_after_first, "S14 catch-up must never double-fire on repeat tick");

    // S21 invariant across the entire S1-S26 journey: ZERO unapproved host mutations!
    assert!(r.host.log.lock().unwrap().is_empty(), "S21 violation: unexpected host mutations: {:?}", *r.host.log.lock().unwrap());
}
