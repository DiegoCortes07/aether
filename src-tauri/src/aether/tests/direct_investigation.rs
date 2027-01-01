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
fn an_unpinned_file_question_can_find_the_source_in_a_second_project() {
    let (r, _beta) = u1_two_repos();
    *r.seq.replies.lock().unwrap() = VecDeque::from([ANSWER.into()]);
    let reply = r.aether.say("Explícame el archivo b-notes.md").unwrap().reply;
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1, "{reply}");
    assert!(prompts[0].contains("BETA_ONLY_MARKER") && !prompts[0].contains("FOUND_ME"));
    assert!(reply.contains("beta-repo") && reply.contains("b-notes.md"), "{reply}");
    assert!(reply.contains("fuentes localizadas en 1 de 2 proyectos"), "{reply}");
    assert!(u3_destination(&r).is_none() && offered(&r).is_empty());
    assert_read_only(&r);
}

#[test]
fn the_same_requested_file_in_two_named_projects_keeps_both_sources_distinct() {
    let (r, beta) = u1_two_repos();
    std::fs::write(beta.0.join("notes.md"), "BETA_NOTES_ONLY\n").unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([ANSWER.into()]);
    let reply = r.aether.say("Resume notes.md de alpha-repo y beta-repo").unwrap().reply;
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1, "{reply}");
    assert!(prompts[0].contains("FOUND_ME") && prompts[0].contains("BETA_NOTES_ONLY"));
    assert!(!prompts[0].contains("BETA_ONLY_MARKER"), "b-notes.md was not requested");
    assert!(reply.contains("alpha-repo") && reply.contains("beta-repo"), "{reply}");
    assert!(u3_destination(&r).is_none());
    assert_read_only(&r);
}

#[test]
fn a_direct_comparison_reports_the_source_limit_instead_of_claiming_every_project() {
    let (r, beta) = u1_two_repos();
    let tree = ScratchTree::new();
    for dir in [&beta.0, &tree.project("gamma-repo"), &tree.project("omega-repo")] {
        save_root(&r, dir);
        std::fs::write(dir.join("notes.md"), "A further source.\n").unwrap();
    }
    *r.seq.replies.lock().unwrap() = VecDeque::from([ANSWER.into()]);
    let reply = r.aether.say("Resume notes.md de alpha-repo, beta-repo, gamma-repo y omega-repo").unwrap().reply;
    assert!(reply.contains("fuentes localizadas en 3 de 4 proyectos") && reply.contains("Proyectos sin consultar: 1"), "{reply}");
    assert_eq!(reply.matches("`notes.md`").count(), 3);
    assert!(u3_destination(&r).is_none());
    assert_read_only(&r);
}

#[test]
fn a_scoped_file_request_in_one_named_project_does_not_fall_back_to_its_neighbor() {
    let (r, _beta) = u1_two_repos();
    let reply = r.aether.say("Explícame el archivo b-notes.md en alpha-repo").unwrap().reply;
    assert!(reply.contains("b-notes.md") && !reply.contains("BETA_ONLY_MARKER"), "{reply}");
    assert!(r.prompts().is_empty(), "the requested project has no such file");
    assert_eq!(u3_destination(&r).unwrap().label, "alpha-repo");
    assert_read_only(&r);
}

#[test]
fn a_multi_project_search_can_page_only_the_exact_folder_and_path_pairs_it_found() {
    let (r, beta) = u1_two_repos();
    write_source(&r, "docs/one.md", "Nimbus: ALPHA_SOURCE\n");
    std::fs::create_dir_all(beta.0.join("docs")).unwrap();
    std::fs::write(beta.0.join("docs/two.md"), "Nimbus: BETA_SOURCE\n").unwrap();
    std::fs::write(beta.0.join("docs/one.md"), "OTHER_PRIVATE_CONTENT\n").unwrap();
    std::fs::write(beta.0.join("outside.md"), "Nimbus: OUTSIDE_THE_REQUEST\n").unwrap();
    u1_script(&r, vec![u2_range(&beta.0, "docs/one.md", 1.into(), 10.into())], "Consulté ambas fuentes.");
    let reply = r.aether.say("Busca Nimbus en `docs` de alpha-repo y beta-repo").unwrap().reply;
    let p = r.prompts();
    assert_eq!(p.len(), 2, "{reply}");
    assert!(p[0].contains("ALPHA_SOURCE") && p[0].contains("BETA_SOURCE"));
    assert!(p[1].contains("refused"), "a filename in one root cannot be used in the other");
    assert!(!p.iter().any(|page| page.contains("OTHER_PRIVATE_CONTENT") || page.contains("OUTSIDE_THE_REQUEST")));
    assert!(reply.contains("docs/one.md") && reply.contains("docs/two.md"), "{reply}");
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
fn english_local_research_never_uses_public_search() {
    let r = rig(&[ANSWER], none());
    std::fs::write(r.folder.join("guide.md"), "Nimbus retries once.\n").unwrap();
    let web = web_research_tests::fake(&r, Err("unexpected web lookup"));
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

/// «de arriba a abajo» says how to read the file of the project already in hand, not which project to look for.
#[test]
fn a_manner_or_a_place_after_the_file_is_not_another_project() {
    for request in ["Explícame el archivo notes.md de arriba a abajo", "Lee notes.md de una vez", "Resume notes.md de la raíz",
        "Lee notes.md de corrido", "Read notes.md from top to bottom", "Resume notes.md de alpha", "Explícame notes.md de mi proyecto"] {
        let (r, _beta) = u1_two_repos();
        *r.seq.replies.lock().unwrap() = VecDeque::from([ANSWER.into(), ANSWER.into()]);
        r.aether.say("Explícame el archivo notes.md en alpha-repo").unwrap();
        let reply = r.aether.say(request).unwrap().reply;
        assert_eq!(r.prompts().len(), 2, "{request}: {reply}");
        assert!(r.prompts()[1].contains("FOUND_ME"), "{request}: {reply}");
    }
}


/// The file says what to do or where: what is asked is the work, and the turn needs every tool for it.
#[test]
fn a_file_to_read_and_then_act_on_is_an_ordinary_turn() {
    for request in [
        "lee notes.md y hazlo", "lee notes.md e instala lo que falta", "lee notes.md y termina lo que falta",
        "explica notes.md y corrigelo", "busca notes.md y borralo", "busca notes.md y cambiale el titulo",
    ] {
        let r = super::operations::interactive(&[r#"{"say":"Hecho."}"#]);
        write_source(&r, "notes.md", "# Pendiente\nCambiar el puerto a 4000 en servidor.js.\n");
        let reply = r.aether.say(request).unwrap().reply;
        let prompts = r.prompts();
        let first = prompts.first().unwrap_or_else(|| panic!("{request}: the turn ended without the model: {reply}"));
        assert!(!first.contains("Use only the requested sources below"), "{request}: the turn can only read that file");
    }
}

/// The name of a file is enough to look for it: where it is, the model finds out with its tools.
#[test]
fn a_file_that_is_not_in_the_root_still_reaches_the_model() {
    for request in ["donde esta viejo.txt?", "busca viejo.txt y borralo"] {
        let r = super::operations::interactive(&[r#"{"say":"Está en docs."}"#]);
        write_source(&r, "docs/viejo.txt", "nota vieja\n");
        let reply = r.aether.say(request).unwrap().reply;
        assert!(!r.prompts().is_empty(), "{request}: the turn ended without the model: {reply}");
    }
}
