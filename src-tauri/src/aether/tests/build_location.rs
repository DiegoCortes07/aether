use super::*;

#[test]
fn only_the_exact_host_build_picker_turns_a_number_into_a_destination() {
    let options = crate::aether::build_location::CHOICE_OPTIONS.iter().map(|label| (*label).to_owned()).collect::<Vec<_>>();
    assert_eq!(crate::aether::build_location::selected_choice("2", &options), Some(crate::aether::build_location::Destination::Cloud));
    assert_eq!(crate::aether::build_location::selected_choice("Compila en la nube (VM)", &options), Some(crate::aether::build_location::Destination::Cloud));
    assert_eq!(crate::aether::build_location::selected_choice("2", &vec!["Review".into(), "Merge".into()]), None,
        "an option number from a model-defined menu must not invent a build destination");
    assert_eq!(crate::aether::build_location::selected_choice("2", &options[..2].to_vec()), None,
        "the exact host choice set is part of the binding");
}

#[test]
fn model_offered_options_cannot_claim_the_host_build_destination() {
    let deliver = r#"{"calls":[{"tool":"cloud_machine","args":{"action":"deliver","folder":"C:\\repo","target":"main"}}]}"#;
    let r = rig(&[deliver, r#"{"say":"No compilé."}"#], none());
    let options = crate::aether::build_location::CHOICE_OPTIONS.iter().map(|label| (*label).to_owned()).collect::<Vec<_>>();
    r.aether.remember_options(&options, Some("Compila el proyecto".into()));
    r.aether.record_offered_options(&options);
    r.aether.say("2").unwrap();
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, summary }
        if tool == "cloud_machine" && summary.contains("elegir el destino del build"))));
}

#[test]
fn ambiguous_build_turn_is_saved_before_the_picker_and_a_choice_does_not_reopen_it() {
    let r = rig(&[r#"{"say":"No se ejecutó ningún build."}"#], none());
    let outcome = r.aether.say("Compila el proyecto").unwrap();
    assert_eq!(outcome.reply, crate::aether::build_location::QUESTION);
    assert_eq!(offered(&r), vec![crate::aether::build_location::CHOICE_OPTIONS.iter().map(|s| s.to_string()).collect::<Vec<_>>()]);
    assert_eq!(r.aether.history().into_iter().map(|turn| turn.text).collect::<Vec<_>>(), vec![
        "Compila el proyecto".to_owned(), crate::aether::build_location::QUESTION.to_owned(),
    ]);

    r.aether.say("Compila en mi PC").unwrap();
    assert_eq!(offered(&r).len(), 1, "the selected destination is not mistaken for a new ambiguous request");
}

#[test]
fn an_invalid_picker_number_does_not_consume_the_original_build_order() {
    let deliver = r#"{"calls":[{"tool":"cloud_machine","args":{"action":"deliver","folder":"C:\\repo","target":"main"}}]}"#;
    let r = rig(&[deliver, r#"{"say":"No hay máquina."}"#], none());
    r.aether.say("Compila el proyecto").unwrap();
    let first = offered(&r);
    assert_eq!(first.len(), 1);
    let retry = r.aether.say("4").unwrap();
    assert_eq!(retry.reply, crate::aether::build_location::QUESTION);
    assert_eq!(offered(&r), [first[0].clone(), first[0].clone()]);
    assert!(r.prompts().is_empty(), "an invalid number is not a new order");
    r.aether.say("2").unwrap();
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Tool { tool, summary, .. }
        if tool == "cloud_machine" && !summary.contains("elegir el destino del build"))), "{:?}", r.events());
    assert_eq!(offered(&r).len(), 2);
}

#[test]
fn a_numbered_build_destination_is_applied_to_the_request_once() {
    let deliver = r#"{"calls":[{"tool":"cloud_machine","args":{"action":"deliver","folder":"C:\\repo","target":"main"}}]}"#;
    let r = rig(&[deliver, r#"{"say":"No hay máquina."}"#, deliver, r#"{"say":"No compilé."}"#], none());
    r.aether.say("Compila el proyecto").unwrap();
    assert_eq!(offered(&r).len(), 1);
    r.aether.say("2").unwrap();
    let blocked = || r.events().iter().filter(|event| matches!(event,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))).count();
    assert_eq!(blocked(), 0, "the user's choice already names the VM");
    assert_eq!(offered(&r).len(), 1);
    r.aether.say("Mira las ramas").unwrap();
    assert_eq!(blocked(), 1, "another request does not inherit that destination");
}

#[test]
fn cancelling_the_build_choice_does_not_reopen_the_picker_or_run_a_tool() {
    let r = rig(&[r#"{"say":"No se ejecutó ningún build."}"#], none());
    r.aether.say("compila el proyecto").unwrap();
    assert_eq!(r.aether.say("Cancelar (no compilar)").unwrap().reply, "Listo. No compilaré ahora.");
    assert_eq!(offered(&r).len(), 1);
    assert!(r.prompts().is_empty(), "cancellation is a no-op and does not call an agent");
    assert!(r.events().iter().all(|event| !matches!(event, AetherEvent::Tool { .. })), "cancellation must not launch tools");
}

#[test]
fn cloud_delivery_gate_allows_cloud_requests_and_blocks_local_or_question_turns() {
    let deliver_call = serde_json::json!({
        "calls": [{
            "tool": "cloud_machine",
            "args": {
                "action": "deliver",
                "folder": "C:\\repo",
                "target": "main",
                "platforms": ["windows", "linux"],
                "repair_agent": "claude",
                "max_repairs": 3
            }
        }]
    }).to_string();

    // Local build request must block cloud_machine(action="deliver") at the destination gate.
    let local = rig(&[&deliver_call, r#"{"say":"No lancé en la nube."}"#], none());
    local.aether.say("Compila en mi PC").unwrap();
    assert!(local.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))), "{:?}", local.events());

    // Question/hedged turn must also block cloud_machine(action="deliver") at the destination gate.
    let question = rig(&[&deliver_call, r#"{"say":"Primero dime dónde."}"#], none());
    question.aether.say("¿Compilo y mergeo en la VM?").unwrap();
    assert!(question.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))), "{:?}", question.events());

    // Unambiguous cloud delivery prompt with conditional repair + PC recipient passes the destination gate
    // and never opens the local/cloud destination picker.
    let cloud = rig(&[&deliver_call, r#"{"say":"Entendido."}"#], none());
    cloud.aether.say("Mergea las 3 ramas en main, compila en la VM para Windows y Linux, si hay un error que Claude lo arregle y deja los binarios en mi PC").unwrap();
    assert!(offered(&cloud).is_empty(), "cloud delivery prompt must not open destination picker");
    assert!(!cloud.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary }
            if tool == "cloud_machine" && summary.contains("elegir el destino del build"))), "{:?}", cloud.events());
}


/// To repair what does not compile, the turn has to see the error and check the result: that build is part of the repair
/// and asks for no place.
#[test]
fn a_repair_runs_the_build_it_needs_to_see_without_asking_where() {
    for order in ["la tienda no compila, arreglalo", "arregla el error de tipos de la tienda y comprueba que quede bien"] {
        let repo = dispatch::worktree_tests::temp_repo();
        let build = super::operations::operation(&repo.repo, "go build ./...");
        let r = super::operations::interactive(&[&build, r#"{"say":"Listo."}"#]);
        save_root(&r, &repo.root);
        r.aether.say(order).unwrap();
        let prompts = r.prompts();
        assert!(prompts.len() > 1, "{order}: the model never read how its build went");
        assert!(!prompts.iter().any(|prompt| prompt.contains("destino del build")), "{order}: {:?}", r.events());
    }
}

#[test]
fn choosing_this_pc_in_a_questionnaire_or_build_picker_permits_a_git_only_local_build() {
    let git_only_repo = |replies: &[&str]| {
        let repo = dispatch::worktree_tests::temp_repo();
        std::fs::create_dir_all(repo.repo.join(".aether")).unwrap();
        std::fs::write(
            repo.repo.join(".aether/project.json"),
            r#"{"build":{"steps":[{"run":"node build.mjs"}]}}"#,
        ).unwrap();
        let r = rig(replies, AutonomySettings { enabled: true, edits: true, ..none() });
        save_root(&r, &repo.root);
        r.aether.bind_conversation("git-only-local-build");
        r.memory.cloud_enable_for_test(&repo.repo);
        (repo, r)
    };
    let build_call = |folder: &std::path::Path| {
        serde_json::json!({"calls":[{"tool":"run_command","args":{"folder":folder,"command":"build"}}]}).to_string()
    };
    let place_questions = || {
        questionnaire::Question::list(&serde_json::json!({"questions":[{
            "question": "¿Dónde compilo Aether?",
            "header": "Destino",
            "options": [
                {"label": "En este PC", "description": "Compila localmente solo esta vez"},
                {"label": "En la nube (VM)", "description": "Usa la máquina virtual"}
            ]
        }]})).unwrap()
    };

    // 1. Selecting «En este PC» in an ask_user questionnaire opens the one-time git-only local build.
    let (repo, r) = git_only_repo(&[r#"{"say":"Listo."}"#]);
    *r.seq.replies.lock().unwrap() = VecDeque::from([build_call(&repo.repo), r#"{"say":"Listo."}"#.into()]);
    r.aether.open_form(place_questions(), "compila Aether");
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[questionnaire::Reply::Picked(vec![0])], None, None).unwrap();
    assert!(r.aether.question_expires().is_some(), "expected build confirmation card: {:?}", r.events());
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { title, .. } if title == "aether_run")), "{:?}", r.events());
    assert!(!r.events().iter().any(|e| matches!(e,
        AetherEvent::Tool { tool, ok: false, summary } if tool == "run_command" && summary.contains("validación externa"))), "{:?}", r.events());

    // 2. Delegating the questionnaire («Decide tú» / Reply::Leave) must still refuse the local build.
    let (repo, r) = git_only_repo(&[r#"{"say":"No compilé."}"#]);
    *r.seq.replies.lock().unwrap() = VecDeque::from([build_call(&repo.repo), r#"{"say":"No compilé."}"#.into()]);
    r.aether.open_form(place_questions(), "compila Aether");
    let form = r.aether.waiting_form().unwrap();
    r.aether.answer_form(form.id, &[questionnaire::Reply::Leave], None, None).unwrap();
    assert!(r.aether.question_expires().is_none(), "Reply::Leave must never propose a local build: {:?}", r.events());
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, .. } if tool == "run_command")), "{:?}", r.events());

    // 3. Selecting «1» (Compila en mi PC) in the host build picker also satisfies git-only local build consent.
    let (repo, r) = git_only_repo(&[r#"{"say":"Listo."}"#]);
    *r.seq.replies.lock().unwrap() = VecDeque::from([build_call(&repo.repo), r#"{"say":"Listo."}"#.into()]);
    let ask = r.aether.say("Compila el proyecto").unwrap();
    assert_eq!(ask.reply, build_location::QUESTION);
    r.aether.say("1").unwrap();
    assert!(r.aether.question_expires().is_some(), "expected build confirmation card after picker '1': {:?}", r.events());
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { title, .. } if title == "aether_run")), "{:?}", r.events());
}
