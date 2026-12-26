use super::*;

#[test]
fn every_standalone_greeting_is_answered_by_the_configured_model() {
    let phrases = ["hola", "hola aether", "buenas", "buenos dias", "BUENOS DÍAS", "buenas tardes", "buenas noches", "gracias", "muchas gracias"];
    let replies: Vec<String> = phrases.iter().map(|phrase| format!(r#"{{"say":"respuesta del modelo: {phrase}"}}"#)).collect();
    let scripted: Vec<&str> = replies.iter().map(String::as_str).collect();
    let r = rig(&scripted, none());
    r.aether.set_prefetch(true);

    for (i, phrase) in phrases.iter().enumerate() {
        let reply = r.aether.say(phrase).unwrap().reply;
        assert_eq!(&reply, &format!("respuesta del modelo: {phrase}"));
        assert_eq!(r.aether.history().last().unwrap().text, reply);
        let prompts = r.prompts();
        assert_eq!(prompts.len(), i + 1);
        assert!(prompts[i].contains(phrase));
        assert_catalog(&prompts[i]);
    }
}

fn assert_catalog(prompt: &str) {
    for tool in ["list_projects", "git_status", "git", "agent_tree", "terminal_agents", "session_list", "session_read", "search", "read_file", "message_agent"] {
        assert!(prompt.contains(&format!(r#""tool":"{tool}""#)), "missing {tool}");
    }
}

#[test]
fn the_model_can_choose_a_deep_project_read_before_answering_a_natural_question() {
    for (question, path) in [("¿Qué hace este repositorio?", "README.md"), ("¿Quién es Inés Lagos?", "equipo.md")] {
        let r = rig(&[], none());
        let lead = "# Bruma\n\nBrief introduction about a different topic that cannot answer this question.\n";
        std::fs::write(r.folder.join("README.md"), lead).unwrap();
        std::fs::write(r.folder.join(path), format!("{lead}{}Inés Lagos valida los sensores de Bruma.\n", "texto intermedio\n".repeat(65))).unwrap();
        r.memory.aether_add_root(&r.folder.to_string_lossy(), 1).unwrap();
        r.aether.set_prefetch(true);
        *r.seq.replies.lock().unwrap() = VecDeque::from([
            serde_json::json!({"calls":[{"tool":"read_file","args":{"folder":r.folder,"path":path}}]}).to_string(),
            r#"{"say":"Inés Lagos valida los sensores de Bruma."}"#.into(),
        ]);

        let reply = r.aether.say(question).unwrap().reply;
        let prompts = r.prompts();
        assert_catalog(&prompts[0]);
        assert!(prompts[0].contains(question));
        assert!(prompts[0].contains("discovery-only") && prompts[0].contains("parallel"),
            "the model should be invited to avoid serial discovery, not handed a fixed excerpt");
        assert!(!prompts[0].contains("Brief introduction") && !prompts[0].contains("texto intermedio"), "no automatic excerpts");
        assert_eq!(prompts.len(), 2, "{question}: {reply}");
        assert!(prompts[1].contains("[1.1] read_file ->") && prompts[1].contains("Inés Lagos valida los sensores de Bruma."));
        assert!(reply.starts_with("Inés Lagos") && reply.contains("Lectura de archivos"), "{question}: {reply}");
        assert!(r.aether.question_expires().is_none());
    }
}

#[test]
fn greeting_prefix_does_not_swallow_a_following_task() {
    let r = rig(&[r#"{"say":"provider answer"}"#], none());
    r.aether.set_prefetch(true);

    let reply = r.aether.say("hola, revisa los errores del proyecto").unwrap().reply;

    assert_eq!(reply, "provider answer");
    assert_eq!(r.prompts().len(), 1, "a task after a greeting still goes through the ordinary route");
}
