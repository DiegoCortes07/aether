use super::*;

const ANSWER: &str = r#"{"say":"Esto es lo que indica la fuente."}"#;

/// Manual end-to-end smoke: only the subscription Codex CLI, no engine fallback or live terminals.
#[test]
#[ignore = "requires an installed Codex CLI and an active ChatGPT login"]
fn live_codex_summarizes_a_local_source() {
    use crate::assistant::availability::{tests_host, Host};
    let r = rig(&[], none());
    let machine = Host::from_lookup(&|k| std::env::var_os(k));
    tests_host::set(machine.clone());
    r.aether.assistant.set_openai(Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&machine)));
    r.aether.assistant.set_engine("openai", false, 1).expect("select subscription Codex without fallback");
    std::fs::write(r.folder.join("acuerdo.md"), "La reunión fijó el código de aprobación en RIO-7329.").unwrap();
    let reply = r.aether.say("Explícame el archivo acuerdo.md: ¿cuál es el código de aprobación?").unwrap().reply;
    assert!(reply.contains("RIO-7329") && reply.contains("acuerdo.md"), "{reply}");
    assert!(r.prompts().is_empty(), "never use the test fallback provider");
    assert_read_only(&r);
}

fn assert_read_only(r: &Rig) {
    assert!(r.aether.question_expires().is_none());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
}

#[test]
fn the_model_can_read_a_requested_file_past_the_old_single_excerpt() {
    let r = rig(&[], none());
    r.aether.set_prefetch(true);
    write_source(&r, "README.md", &format!("{}LATE_DECISION: dos sensores por parcela.\n", "NOT_THE_ANSWER\n".repeat(220)));
    *r.seq.replies.lock().unwrap() = VecDeque::from([
        serde_json::json!({"calls":[{"tool":"read_file","args":{
            "folder": r.folder, "path": "README.md", "startLine": 219, "endLine": 225
        }}]}).to_string(),
        r#"{"say":"Dos sensores por parcela, según README.md."}"#.into(),
    ]);
    let reply = r.aether.say("¿Qué contiene el archivo README.md después de la línea 220?").unwrap().reply;
    let prompts = r.prompts();
    assert!(prompts[0].contains(r#""tool":"read_file""#), "the model needs the paged reading tool");
    assert!(!prompts[0].contains("NOT_THE_ANSWER"), "do not select a partial excerpt in place of the requested range");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("LATE_DECISION"));
    assert!(reply.contains("Dos sensores por parcela") && reply.contains("Lectura de archivos"), "{reply}");
    assert_read_only(&r);
}

#[test]
fn explains_a_named_file_in_the_current_turn() {
    let r = rig(&[ANSWER], none());
    let reply = r.aether.say("Explícame el archivo notes.md").unwrap().reply;
    assert_eq!(synthesis(&reply), "Esto es lo que indica la fuente.");
    assert!(reply.contains("notes.md"), "{reply}");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("FOUND_ME in the notes"));
    assert_read_only(&r);
}

#[test]
fn finds_decision_records_and_reads_local_documentation_before_answering() {
    for (request, path, passage) in [
        ("¿Por qué se tomó la decisión de arquitectura sobre Quartz?", "docs/adr/001-quartz.md", "Quartz uses append-only records to preserve history."),
        ("Busca en la documentación local dónde aparece Nimbus y qué dice", "docs/guides/overview.md", "Nimbus retries a failed read once."),
    ] {
        let r = rig(&[ANSWER], none());
        let doc = r.folder.join(path);
        std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
        std::fs::write(&doc, passage).unwrap();
        let reply = r.aether.say(request).unwrap().reply;
        assert_eq!(synthesis(&reply), "Esto es lo que indica la fuente.");
        assert!(reply.contains(path), "{reply}");
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains(passage), "evidence must precede synthesis: {path}");
        assert_read_only(&r);
    }
}

#[test]
fn english_local_research_does_not_open_the_web_confirmation() {
    let r = rig(&[ANSWER], none());
    std::fs::write(r.folder.join("guide.md"), "Nimbus retries once.\n").unwrap();
    let web = web_research_tests::fake(&r, Ok(r#"{"evidence":[]}"#));
    let reply = r.aether.say("Research local documentation for Nimbus").unwrap().reply;
    assert_eq!(synthesis(&reply), "Esto es lo que indica la fuente.");
    assert!(reply.contains("guide.md"), "{reply}");
    assert!(r.prompts()[0].contains("Nimbus retries once."));
    assert!(web.lock().unwrap().is_empty());
    assert_read_only(&r);
}

#[test]
fn a_request_to_edit_a_document_keeps_the_normal_chat_path() {
    let r = rig(&[r#"{"say":"¿Qué cambio quieres aplicar?"}"#], none());
    let reply = r.aether.say("Explain notes.md, then edit it").unwrap().reply;
    assert_eq!(reply, "¿Qué cambio quieres aplicar?");
    assert!(r.prompts()[0].contains("Explain notes.md, then edit it"));
    assert!(!r.prompts()[0].contains("<input>"));
    assert_eq!(std::fs::read_to_string(r.folder.join("notes.md")).unwrap(), "FOUND_ME in the notes\n");
    assert_read_only(&r);
}

fn write_source(r: &Rig, path: &str, text: &str) {
    let doc = r.folder.join(path);
    std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
    std::fs::write(doc, text).unwrap();
}

#[test]
fn summarizes_documentation_and_meetings_using_the_whole_topic_in_both_languages() {
    for ask in [
        "Resume la documentación local y las reuniones sobre Estado de Pago",
        "Summarize the local documentation and meetings about Estado de Pago",
        "Busca Estado de Pago en la documentación local y las reuniones",
    ] {
        let r = rig(&[ANSWER], none());
        for n in 0..4 {
            write_source(&r, &format!("aaa/docs/general-{n}.md"), "Estado general sin relación con pagos.\n");
        }
        write_source(&r, "docs/procesos.md", "Estado de Pago exige aprobación contable.\n");
        write_source(&r, "reuniones/minuta.md", "Estado de Pago se revisó con Tesorería.\n");
        let reply = r.aether.say(ask).unwrap().reply;
        assert_eq!(synthesis(&reply), "Esto es lo que indica la fuente.");
        assert!(reply.contains("docs/procesos.md") && reply.contains("reuniones/minuta.md"), "{reply}");
        assert!(!reply.contains("general-"), "{reply}");
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("aprobación contable") && prompts[0].contains("Tesorería"));
        assert!(!prompts[0].contains("Estado general"));
        assert_read_only(&r);
    }
}

#[test]
fn meeting_summary_does_not_claim_missing_documentation_was_found() {
    let r = rig(&[ANSWER], none());
    write_source(&r, "meetings/december.md", "Estado de Pago se revisó con Tesorería.\n");
    let reply = r.aether.say("Resume la documentación local y las reuniones sobre Estado de Pago").unwrap().reply;
    assert!(reply.contains("meetings/december.md") && reply.contains("No encontré extractos pertinentes en la documentación"), "{reply}");
    assert_read_only(&r);
}

#[test]
fn explicit_folder_never_falls_back_to_other_docs() {
    let r = rig(&[ANSWER], none());
    write_source(&r, "docs/other/overview.md", "Nimbus is in a different folder.\n");
    write_source(&r, "docs/local/overview.md", "The requested folder has no match.\n");
    let reply = r.aether.say("Search for ‘Nimbus’ in `docs/local`").unwrap().reply;
    assert!(reply.contains("`docs/local`") && reply.contains("No busqué fuera"), "{reply}");
    assert!(!reply.contains("docs/other") && r.prompts().is_empty(), "{reply}");
    assert_read_only(&r);

    write_source(&r, "docs/local/overview.md", "Nimbus is in the requested folder.\n");
    let reply = r.aether.say("Search for Nimbus in `docs/local`").unwrap().reply;
    assert_eq!(synthesis(&reply), "Esto es lo que indica la fuente.");
    assert!(reply.contains("docs/local/overview.md") && !reply.contains("docs/other"), "{reply}");
    assert!(r.prompts()[0].contains("Nimbus is in the requested folder."));
    assert_read_only(&r);
}

#[test]
fn bare_folder_restricts_the_search_to_the_named_directory() {
    let r = rig(&[ANSWER], none());
    write_source(&r, "outside.md", "Nimbus: outside the requested folder.");
    write_source(&r, "docs/inside.md", "Nimbus: the requested source.");
    let reply = r.aether.say("Busca Nimbus en la documentación local, solo en docs").unwrap().reply;
    assert!(reply.contains("docs/inside.md") && !reply.contains("outside.md"), "{reply}");
    assert!(!r.prompts()[0].contains("outside the requested folder"));
    assert_read_only(&r);
}

#[test]
fn explicit_lookup_reads_a_path_whose_name_contains_action_words() {
    let r = rig(&[ANSWER], none());
    write_source(&r, "docs/how to edit and run.md", "Nimbus retries once.\n");
    let reply = r.aether.say("Search for Nimbus in `docs/how to edit and run.md`").unwrap().reply;
    assert_eq!(synthesis(&reply), "Esto es lo que indica la fuente.");
    assert!(reply.contains("docs/how to edit and run.md"), "{reply}");
    assert!(r.prompts()[0].contains("Nimbus retries once."));
    assert!(!r.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::ToolStart { tool, .. } if tool == "search")));
    assert_read_only(&r);
}

#[test]
fn multiple_named_files_defer_without_selecting_the_first() {
    let r = rig(&[r#"{"say":"¿Qué alcance quieres comparar?"}"#], none());
    write_source(&r, "other.md", "Some other notes.\n");
    let reply = r.aether.say("Explain `notes.md` and `other.md`").unwrap().reply;
    assert_eq!(reply, "¿Qué alcance quieres comparar?");
    assert!(!r.prompts()[0].contains("<input>"));
    assert_read_only(&r);
}

#[test]
fn missing_or_refused_files_are_not_reported_as_read() {
    for path in ["missing.md", "../notes.md", ".env"] {
        let r = rig(&[ANSWER], none());
        let reply = r.aether.say(&format!("Explícame el archivo `{path}`")).unwrap().reply;
        assert!(reply.contains(path), "{reply}");
        assert!(!reply.contains("Esto es lo que indica la fuente."), "{reply}");
        assert!(!reply.contains("Fuentes consultadas (este turno)"), "{reply}");
        assert_read_only(&r);
    }
}

#[test]
fn further_reads_cannot_escape_the_explicit_source_scope() {
    let r = rig(&[], none());
    write_source(&r, "other.md", "OTHER_PRIVATE_CONTENT\n");
    *r.seq.replies.lock().unwrap() = VecDeque::from([
        serde_json::json!({"calls":[{"tool":"read_file","args":{
            "folder": r.folder, "path": "other.md", "startLine": 1, "endLine": 10
        }}]}).to_string(),
        ANSWER.into(),
    ]);
    let reply = r.aether.say("Explícame el archivo notes.md").unwrap().reply;
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("refused") && !prompts[1].contains("OTHER_PRIVATE_CONTENT"));
    assert!(!reply.contains("OTHER_PRIVATE_CONTENT"));
    assert_read_only(&r);
}

#[test]
fn the_model_cannot_turn_simple_investigation_into_an_agent_launch() {
    for tool in ["start_agent", "dispatch_mission"] {
        let r = rig(&[], none());
        *r.seq.replies.lock().unwrap() = VecDeque::from([serde_json::json!({
            "say": "Encargo la explicación a Claude Code.",
            "calls": [{"tool": tool, "args": {"program": "claude", "folder": r.folder, "task": "Explica notes.md"}}]
        }).to_string()]);
        let reply = r.aether.say("Explícame el archivo notes.md").unwrap().reply;
        assert!(!reply.contains("Encargo la explicación a Claude Code."), "{reply}");
        assert!(r.prompts().len() <= 2);
        assert_read_only(&r);
    }
}
