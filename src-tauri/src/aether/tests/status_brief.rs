use super::*;

fn roster() -> Rig {
    let seq = Arc::new(Seq {
        replies: Mutex::new(VecDeque::from([r#"{"say":"Mi síntesis: Luna necesita permiso."}"#.to_owned()])),
        prompts: Mutex::new(vec![]),
    });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        let mut edit = ev(Agent::Codex, "editing", Kind::ToolStart, now - 4_000, Some("C:/demo/Atlas"), None);
        edit.tool = Some("Edit".into());
        edit.detail = Some("PRIVATE_ARGUMENT".into());
        store.push(edit);
        store.push(ev(Agent::Opencode, "waiting", Kind::PermissionRequest, now - 8_000, Some("C:/demo/Luna"), Some("PRIVATE_REQUEST")));
        store.push(ev(Agent::Claude, "old", Kind::Prompt, now - crate::assistant::LIVE_WINDOW_MS - 1, Some("Ancient"), None));
        store.push(ev(Agent::Claude, "future", Kind::Prompt, now + 60_000, Some("Future"), None));
        store.push(ev(Agent::Claude, "done", Kind::SessionEnd, now, Some("Over"), None));
        store.push(ev(Agent::Codex, "invisible", Kind::Prompt, now, Some("Hidden"), None));
        let mut child = ev(Agent::Claude, "child", Kind::Prompt, now, Some("Child"), None);
        child.parent_session_id = Some("editing".into());
        store.push(child);
        store.push(ev(Agent::Opencode, "unknown", Kind::Prompt, now, None, None));
    });
    r.memory.hide_agent("invisible", 5).unwrap();
    r
}

#[test]
fn a_status_question_can_use_the_same_guarded_read_tools_as_a_project_question() {
    let r = roster();
    *r.seq.replies.lock().unwrap() = [
        r#"{"calls":[{"tool":"agent_tree","args":{"limit":6}}]}"#.to_owned(),
        r#"{"say":"El agente de Luna espera permiso."}"#.to_owned(),
    ].into();
    let reply = r.aether.say("¿Qué agentes están activos y en qué proyectos?").unwrap().reply;
    assert!(reply.starts_with("El agente de Luna espera permiso."), "{reply}");
    let prompts = r.prompts();
    assert!(prompts[0].contains(r#""tool":"session_read""#));
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("[1.1] agent_tree ->"));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn the_model_can_answer_from_scoped_observations_without_extra_reads() {
    let r = roster();
    r.aether.set_prefetch(true);
    let question = "¿Qué agentes están activos y en qué proyectos?";
    let answer = r.aether.say(question).unwrap().reply;
    assert_eq!(answer, "Mi síntesis: Luna necesita permiso.");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1);
    let prompt = &prompts[0];
    assert!(prompt.contains(r#""tool":"session_read""#) && prompt.contains(r#""tool":"agent_tree""#));
    let observation = prompt.split_once("<input>").unwrap().1.split_once("</input>").unwrap().0;
    assert!(observation.len() < 2_500);
    for fact in [question, "OpenCode", "Luna", "waiting-permission", "Codex", "Atlas", "Edit", "seconds_ago", "Claude Code"] {
        assert!(prompt.contains(fact), "{fact}: {prompt}");
    }
    assert!(prompt.contains(r#""project":null"#) && prompt.contains("not a duration"), "{prompt}");
    for excluded in ["Ancient", "Future", "Over", "Hidden", "Child", "PRIVATE_", "C:/demo", r#""omitted":0"#] {
        assert!(!observation.contains(excluded), "{observation}");
    }
    assert!(!prompt.contains("PRIVATE_") && !prompt.contains("C:/demo"));
    assert_eq!(r.says(), [answer.clone()]);
    assert_eq!(r.aether.history().last().unwrap().text, answer);
    let timing = r.aether.latency().unwrap();
    assert_eq!(timing.call_chains.len(), 1);
    assert!(!timing.call_chains[0].retry && timing.first_visible_event_ms.is_some());
    assert!(r.host.tail_calls().is_empty());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Tool { .. })));
}

#[test]
fn same_named_projects_keep_the_full_context_even_if_only_one_needs_attention() {
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([r#"{"say":"El permiso corresponde al segundo Atlas."}"#.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        store.push(ev(Agent::Codex, "team-a", Kind::Prompt, now - 4_000, Some("C:/team-a/Atlas"), None));
        store.push(ev(Agent::Codex, "team-b", Kind::PermissionRequest, now - 8_000, Some("C:/team-b/Atlas"), None));
    });
    for question in ["que agentes estan activos y en que proyectos", "¿Qué agentes esperan mi permiso?"] {
        r.aether.say(question).unwrap();
    }
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 2);
    for prompt in prompts {
        assert!(prompt.starts_with(stable_prompt_prefix()));
        assert!(prompt.contains("team-a") && prompt.contains("team-b"));
    }
}

#[test]
fn a_large_inventory_discloses_the_cut_and_keeps_permission_requests_first() {
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([r#"{"say":"Modelo: prioridad Luna"}"#.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        for i in 0..16 {
            store.push(ev(Agent::Codex, &format!("worker-{i}"), Kind::Prompt, now, Some("Atlas"), None));
        }
        store.push(ev(Agent::Claude, "waiting", Kind::PermissionRequest, now - 8_000, Some("Luna"), None));
    });
    assert_eq!(r.aether.say("¿Cómo van mis agentes?").unwrap().reply, "Modelo: prioridad Luna");
    let prompt = &r.prompts()[0];
    assert!(prompt.contains(r#""total":18"#) && prompt.contains(r#""omitted":2"#), "{prompt}");
    assert!(prompt.find("Luna").unwrap() < prompt.find("Atlas").unwrap());
}

#[test]
fn current_edit_names_only_a_safe_observed_file_not_the_command_or_folder() {
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([r#"{"say":"Modelo: index.md"}"#.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        for (id, tool, detail) in [("edit", "Edit", "drafts/index.md"), ("hidden", "Write", ".private/note.md"),
            ("shell", "Bash", "release.sh"), ("absolute", "Edit", "C:/private/config.rs")] {
            let mut e = ev(Agent::Claude, id, Kind::ToolStart, crate::collector::now_ms(), Some("Atlas"), None);
            e.tool = Some(tool.into());
            e.detail = Some(detail.into());
            e.source = Some("gentle-shell".into());
            store.push(e);
        }
        for kind in [Kind::ToolStart, Kind::ToolEnd] {
            let mut e = ev(Agent::Claude, "closed", kind, crate::collector::now_ms(), Some("Atlas"), None);
            e.tool = Some("Edit".into());
            e.detail = Some("finished.rs".into());
            e.call_id = Some("edit-done".into());
            store.push(e);
        }
    });
    assert_eq!(r.aether.say("¿Cómo van mis agentes?").unwrap().reply, "Modelo: index.md");
    let prompt = &r.prompts()[0];
    assert!(prompt.contains("Gentle Shell (Claude)") && prompt.contains("Atlas") && prompt.contains("index.md"), "{prompt}");
    assert!(["drafts", "note.md", "release.sh", "config.rs", "finished.rs"].iter().all(|s| !prompt.contains(s)), "{prompt}");
}

#[test]
fn permission_and_work_questions_select_different_observations() {
    let r = roster();
    r.aether.say("Que agentes esperan mi permiso?").unwrap();
    r.aether.say("¿En qué proyectos están trabajando mis agentes?").unwrap();
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("Luna") && !prompts[0].contains("Atlas"));
    assert!(prompts[1].contains("Atlas") && !prompts[1].contains("Luna"));
}

#[test]
fn only_a_fresh_host_snapshot_is_sufficient_for_compact_terminal_synthesis() {
    let r = rig(&[r#"{"say":"El modelo ve una terminal."}"#, r#"{"say":"full turn"}"#], none());
    assert!(r.aether.freeze_snapshot_for_test(Duration::from_secs(5)));
    let question = "¿Qué terminales tengo abiertas en Aether?";
    let mut data = r.aether.snapshot.get();
    data.host_observed = Some((crate::collector::now_ms(), std::time::Instant::now()));
    let mut hidden = data.terminals[0].clone();
    hidden.id = "hidden".into();
    hidden.linked_session_id = Some("invisible".into());
    r.memory.hide_agent("invisible", 7).unwrap();
    data.terminals.push(hidden);
    r.aether.snapshot.set_for_test(data.clone());
    assert_eq!(r.aether.say(question).unwrap().reply, "El modelo ve una terminal.");
    let prompt = &r.prompts()[0];
    assert!(prompt.contains("t-gs1") && prompt.contains("gentle-shell") && prompt.contains("Aether"), "{prompt}");
    assert!(!prompt.contains("t-hidden") && prompt.contains(r#""tool":"terminal_agents""#) && r.host.tail_calls().is_empty());
    data.host_failed = true;
    r.aether.snapshot.set_for_test(data.clone());
    assert_eq!(r.aether.say(question).unwrap().reply, "full turn");
    data.host_failed = false;
    data.host_observed = Some((1, std::time::Instant::now() - Duration::from_secs(30)));
    r.aether.snapshot.set_for_test(data);
    assert_eq!(r.aether.say(question).unwrap().reply, "full turn");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 3);
    assert!(prompts[1..].iter().all(|p| p.starts_with(stable_prompt_prefix())));
}

#[test]
fn terminals_in_different_projects_with_the_same_name_keep_the_full_context() {
    let r = rig(&[r#"{"say":"Dos terminales en carpetas distintas."}"#], none());
    assert!(r.aether.freeze_snapshot_for_test(Duration::from_secs(5)));
    let mut data = r.aether.snapshot.get();
    data.host_observed = Some((crate::collector::now_ms(), std::time::Instant::now()));
    data.terminals[0].cwd = "C:/team-a/Atlas".into();
    let mut another = data.terminals[0].clone();
    another.cwd = "C:/team-b/Atlas".into();
    another.id = "other".into();
    another.linked_session_id = None;
    data.terminals.push(another);
    r.aether.snapshot.set_for_test(data);
    r.aether.say("¿Qué terminales tengo abiertas en Aether?").unwrap();
    assert!(r.prompts()[0].starts_with(stable_prompt_prefix()));
}

#[test]
fn missing_evidence_modifiers_actions_and_scoped_questions_keep_the_full_turn() {
    let r = rig(&[r#"{"say":"full turn"}"#], none());
    for question in ["¿Qué agentes esperan mi permiso?", "¿Cómo van mis agentes desde ayer?",
        "¿Cómo van mis agentes? Detén a Codex.", "¿Cómo van mis agentes en Atlas?"] {
        assert_eq!(r.aether.say(question).unwrap().reply, "full turn", "{question}");
    }
    let q = "¿Cómo van mis agentes?";
    assert_eq!(r.aether.say_scoped(q, false, Some("radar-1")).unwrap().reply, "full turn");
    assert_eq!(r.aether.say_with(q, true).unwrap().reply, "full turn");
    r.aether.restrict_fixture(true);
    assert_eq!(r.aether.say(q).unwrap().reply, "full turn");
    assert_eq!(r.prompts().len(), 7);
    assert!(r.prompts().iter().all(|p| p.starts_with(stable_prompt_prefix())));
}

#[test]
fn an_inventory_never_dispatches_a_model_action_or_substitutes_a_local_answer() {
    let r = rig(&[r#"{"say":"Done","calls":[{"tool":"stop_agent","args":{"target":"t-gs1"}}]}"#], none());
    let before = serde_json::to_value(r.memory.settings()).unwrap();
    assert!(r.aether.say("que agentes estan activos y en que proyectos").is_err());
    assert_eq!(r.prompts().len(), 1);
    assert_eq!(before, serde_json::to_value(r.memory.settings()).unwrap());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.says().is_empty() && r.host.tail_calls().is_empty());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Tool { .. } | AetherEvent::Confirm { .. })));
}

#[test]
fn plural_fleet_and_blocker_queries_run_with_selected_card_and_strip_polite_fillers() {
    for question in [
        "¿Qué están haciendo los agentes activos ahora mismo y cómo va cada proyecto?",
        "Por favor dime, ¿qué agentes están bloqueados o esperando permiso?",
        "Please tell me, what are my active agents doing right now?",
        "Which agents are blocked or waiting for permission?",
    ] {
        let r = roster();
        let reply = r.aether.say_scoped(question, false, Some("radar-1")).unwrap().reply;
        assert_eq!(reply, "Mi síntesis: Luna necesita permiso.", "{question}");
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1, "{question}");
        assert!(prompts[0].contains("<input>") && prompts[0].contains("Luna"), "{question}: {}", prompts[0]);
        assert!(!prompts[0].contains("## Background discovery"), "{question}: should use scoped status_brief");
    }

    // Mutating / diff / deep-audit phrasings still stay on the full turn.
    let r = rig(&[r#"{"say":"full turn"}"#; 4], none());
    for full_q in [
        "¿Qué archivos tocó cada agente?",
        "Revisa el código y el diff de los agentes activos",
        "Por favor corrige lo que hacen los agentes activos",
        "¿Qué están haciendo los agentes activos? Haz merge ahora.",
    ] {
        assert_eq!(r.aether.say(full_q).unwrap().reply, "full turn", "{full_q}");
    }
    assert!(r.prompts().iter().all(|p| !p.contains("<input>") && p.contains("## Background discovery")));
}

#[test]
fn linked_screen_waits_surface_as_inferred_pty_and_unlinked_modals_fall_back_to_world() {
    let seq = Arc::new(Seq {
        replies: Mutex::new(VecDeque::from([
            r#"{"say":"Atlas espera permiso por PTY."}"#.to_owned(),
            r#"{"say":"full turn"}"#.to_owned(),
        ])),
        prompts: Mutex::new(vec![]),
    });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        store.push(ev(Agent::Codex, "codex-live", Kind::Prompt, now - 4_000, Some("C:/demo/Atlas"), Some("Refrescar autenticacion")));
    });
    assert!(r.aether.freeze_snapshot_for_test(Duration::from_secs(5)));
    let mut data = r.aether.snapshot.get();
    data.host_observed = Some((crate::collector::now_ms(), std::time::Instant::now()));
    let mut hosted = data.terminals[0].clone();
    hosted.id = "codex1".into();
    hosted.program = "codex".into();
    hosted.cwd = "C:/demo/Atlas".into();
    hosted.linked_session_id = Some("codex-live".into());
    hosted.idle_ms = Some(30_000);
    let signal = crate::aether::live_wait::Signal::for_test(&hosted, &["Allow? (y/n)".into()]);
    data.terminals.push(hosted.clone());
    data.waits = vec![signal];
    r.aether.snapshot.set_for_test(data.clone());

    assert_eq!(r.aether.say_scoped("¿Qué agentes están bloqueados o esperando permiso?", false, Some("radar-1")).unwrap().reply, "Atlas espera permiso por PTY.");
    let p0 = &r.prompts()[0];
    assert!(p0.contains("waiting-permission (inferred_pty)") && p0.contains("Atlas") && p0.contains("Refrescar autenticacion"), "{p0}");

    // Unlinked modal on a hosted terminal cannot be represented in session-only inventory -> falls back to full turn.
    let mut unlinked = hosted;
    unlinked.id = "unlinked1".into();
    unlinked.linked_session_id = None;
    let unlinked_signal = crate::aether::live_wait::Signal::for_test(&unlinked, &["Allow? (y/n)".into()]);
    data.terminals.push(unlinked);
    data.waits = vec![unlinked_signal];
    r.aether.snapshot.set_for_test(data);

    assert_eq!(r.aether.say("¿Qué agentes están bloqueados o esperando permiso?").unwrap().reply, "full turn");
    assert!(r.prompts()[1].starts_with(stable_prompt_prefix()));
}

#[test]
fn status_brief_enriches_ram_git_alerts_edited_files_and_background_jobs() {
    let seq = Arc::new(Seq {
        replies: Mutex::new(VecDeque::from([
            r#"{"say":"Resumen enriquecido."}"#.to_owned(),
            r#"{"say":"Trabajos en segundo plano."}"#.to_owned(),
        ])),
        prompts: Mutex::new(vec![]),
    });
    let id = uuid::Uuid::new_v4();
    let project = std::env::current_dir().unwrap().join(format!("status-git-{id}")).join("Aurora");
    let key = project.to_str().unwrap().to_owned();
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        store.push(ev(Agent::Claude, "aurora-1", Kind::Prompt, now - 5_000, Some(&key), Some("Implementar token refresh")));
        let mut edit1 = ev(Agent::Claude, "aurora-1", Kind::ToolStart, now - 3_000, Some(&key), None);
        edit1.tool = Some("Edit".into());
        edit1.detail = Some("src/auth.rs".into());
        edit1.call_id = Some("e1".into());
        store.push(edit1);
        let mut edit1_end = ev(Agent::Claude, "aurora-1", Kind::ToolEnd, now - 2_000, Some(&key), None);
        edit1_end.tool = Some("Edit".into());
        edit1_end.detail = Some("src/auth.rs".into());
        edit1_end.call_id = Some("e1".into());
        store.push(edit1_end);
        let mut edit2 = ev(Agent::Claude, "aurora-1", Kind::ToolStart, now - 1_000, Some(&key), None);
        edit2.tool = Some("Edit".into());
        edit2.detail = Some("src/session.rs".into());
        edit2.call_id = Some("e2".into());
        store.push(edit2);
    });
    r.memory.aether_add_root(&key, 1).unwrap();
    r.aether.project_state.seed_observation_for_test(&key, true);
    let now = crate::collector::now_ms();
    let alert_ev = ev(Agent::Claude, "aurora-1", Kind::PermissionRequest, now - crate::monitor::BLOCK_MS - 500, Some(&key), None);
    r.aether.monitor.observe_at(&alert_ev, now - crate::monitor::BLOCK_MS - 500);
    r.aether.monitor.tick_at(now);
    let _ticket = r.aether.background.start("aether_worktrees_integrate", &key, "integrar aurora", now - 4_000, 1).unwrap();

    assert_eq!(r.aether.say("¿Qué están haciendo los agentes activos ahora mismo y cómo va cada proyecto?").unwrap().reply, "Resumen enriquecido.");
    let p0 = &r.prompts()[0];
    for expected in ["Implementar token refresh", "session.rs", "auth.rs", "fixture-branch", "observed_change_entries", "open_alerts", "background_jobs", "integrar aurora"] {
        assert!(p0.contains(expected), "missing {expected} in {p0}");
    }

    assert_eq!(r.aether.say("¿Qué trabajos en segundo plano hay?").unwrap().reply, "Trabajos en segundo plano.");
    let p1 = &r.prompts()[1];
    assert!(p1.contains("aether_worktrees_integrate") && p1.contains("integrar aurora"), "{p1}");
}
