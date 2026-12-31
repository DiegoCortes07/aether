use super::*;

const REASON: &str = "REASON-MARKER: preserve replay order";
const PROGRESS: &str = "PROGRESS-MARKER: replay coverage remains to be checked";
const FOREIGN: &str = "FOREIGN-MARKER: unrelated agent decision";
const SECRET: &str = "sk-syntheticCredential987654321";
const ANSWER: &str = "Respuesta de prueba.";
const SCRIPT: &str = r#"{"say":"Respuesta de prueba."}"#;

fn fixture() -> (Rig, Arc<RecordingRunner>) {
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let runner = Arc::new(RecordingRunner::default());
    let r = rig_events_runner(seq.clone(), seq, none(), runner.clone(), |store, cwd| {
        let now = crate::collector::now_ms();
        for (session, project, text) in [
            ("radar-1", cwd, format!("{PROGRESS}. api_key={SECRET}")),
            ("foreign-session", "another-project", FOREIGN.to_owned()),
        ] {
            let mut event = AgentEvent::new(Agent::Claude, session, now, Kind::Message);
            event.project = Some(project.to_owned());
            event.text = Some(text);
            store.push(event);
        }
    });
    early_exit_mission(&r, "different-terminal");
    {
        let mut missions = r.aether.missions.lock().unwrap();
        missions[0].request.id = "foreign-mission".into();
        missions[0].request.plan.slug = "foreign-mission".into();
        missions[0].request.plan.path = r.folder.join("foreign-worktree");
        missions[0].request.reason = FOREIGN.to_owned();
    }
    early_exit_mission(&r, "gs1");
    r.aether.missions.lock().unwrap()[1].request.reason = REASON.to_owned();
    (r, runner)
}

#[test]
fn a_selected_agent_question_allows_a_model_read_without_automatically_exposing_other_sessions() {
    let (r, _) = fixture();
    *r.seq.replies.lock().unwrap() = [
        r#"{"calls":[{"tool":"agent_status","args":{"limit":1}}]}"#.to_owned(),
        r#"{"say":"El agente informó del progreso."}"#.to_owned(),
    ].into();
    let reply = r.aether.say_scoped("¿En qué anda el agente?", false, Some("radar-1")).unwrap().reply;
    let prompts = r.prompts();
    assert!(!prompts[0].contains(FOREIGN) && !prompts[0].contains(SECRET));
    assert!(prompts[0].contains(r#""tool":"agent_status""#));
    assert!(reply.starts_with("El agente informó del progreso."), "{reply}");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("[1.1] agent_status ->"));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn standalone_followups_expose_scoped_context_and_leave_the_read_choice_to_the_model() {
    for (question, fact, excluded) in [
        ("¿Por qué estamos haciendo esto así?", REASON, Some(PROGRESS)),
        ("Why are we doing it this way?", REASON, Some(PROGRESS)),
        ("¿Qué otras opciones había?", REASON, None),
        ("What other options were there?", REASON, None),
        ("¿Es una buena forma?", REASON, None),
        ("¿Te parece una buena forma de hacerlo?", REASON, None),
        ("Is this a good approach?", REASON, None),
        ("¿En qué anda el agente?", PROGRESS, None),
        ("What is the agent working on?", PROGRESS, None),
        ("¿Cuánto le falta para terminar?", PROGRESS, None),
        ("¿Cuánto le falta para terminar? Intenta estimar el tiempo.", PROGRESS, None),
        ("How much longer will it take?", PROGRESS, None),
    ] {
        let (r, runner) = fixture();
        let audit = r.memory.audit_list(100);
        assert_eq!(r.aether.say_scoped(question, false, Some("radar-1")).unwrap().reply, ANSWER);
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1, "{question}");
        let prompt = &prompts[0];
        assert!(prompt.contains(question) && prompt.contains(fact), "{question}: missing scoped evidence");
        assert!(!prompt.contains(FOREIGN) && !prompt.contains(SECRET), "{question}: leaked evidence");
        assert!(prompt.contains("\"tool\":\"session_list\""), "{question}: missing session tools");
        if let Some(excluded) = excluded {
            assert!(!prompt.contains(excluded), "{question}: unrelated progress in rationale");
        }
        assert_eq!(r.says(), [ANSWER]);
        assert!(r.aether.question_expires().is_none());
        assert_eq!(r.memory.audit_list(100), audit);
        assert!(runner.0.lock().unwrap().is_empty());
        assert!(r.host.log.lock().unwrap().is_empty());
        assert!(r.host.tail_calls().is_empty());
        assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Tool { .. } | AetherEvent::Confirm { .. })));
    }
}

#[test]
fn why_keeps_one_approach_and_omits_unrelated_progress() {
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, cwd| {
        let now = crate::collector::now_ms();
        for (offset, text) in [
            (0, format!("RATIONALE-MARKER: I chose to batch the redraws to avoid flicker. api_key={SECRET}")),
            (1, PROGRESS.to_owned()),
        ] {
            let mut event = AgentEvent::new(Agent::Claude, "radar-1", now + offset, Kind::Message);
            event.project = Some(cwd.into());
            event.text = Some(text);
            store.push(event);
        }
    });
    assert_eq!(r.aether.say_scoped("Why are we doing it this way?", false, Some("radar-1")).unwrap().reply, ANSWER);
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("RATIONALE-MARKER") && !prompts[0].contains(PROGRESS) && !prompts[0].contains(SECRET));
    assert!(prompts[0].contains("\"tool\":\"session_list\""));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn uncued_spanish_explanation_reaches_the_model_as_an_attributed_claim() {
    const CLAIM: &str = "Opté por agrupar los redibujados para evitar el parpadeo";
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, cwd| {
        let mut e = AgentEvent::new(Agent::Claude, "radar-1", crate::collector::now_ms(), Kind::Message);
        e.project = Some(cwd.into());
        e.text = Some(CLAIM.into());
        let mut status = AgentEvent::new(Agent::Claude, "radar-1", e.ts + 1, Kind::Message);
        status.project = Some(cwd.into());
        status.text = Some(format!("{PROGRESS}. api_key={SECRET}"));
        store.push(e);
        store.push(status);
    });
    early_exit_mission(&r, "gs1");
    assert_eq!(r.aether.say_scoped("¿Por qué lo hacemos así?", false, Some("radar-1")).unwrap().reply, ANSWER);
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1);
    assert_eq!(followup_input(&prompts[0])["captured_agent_approach_claim"], CLAIM);
    assert!(!prompts[0].contains(PROGRESS) && !prompts[0].contains(SECRET));
    assert!(prompts[0].contains("\"tool\":\"session_list\""));
}

#[test]
fn a_newer_progress_note_does_not_displace_an_uncued_rationale() {
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, cwd| {
        let at = crate::collector::now_ms();
        for (offset, text) in ["Opté por preservar el orden de reproducción", "Estoy comprobando el resultado"].into_iter().enumerate() {
            let mut e = AgentEvent::new(Agent::Claude, "radar-1", at + offset as u64, Kind::Message);
            e.project = Some(cwd.into());
            e.text = Some(text.into());
            store.push(e);
        }
    });
    early_exit_mission(&r, "gs1");
    assert_eq!(r.aether.say_scoped("¿Por qué lo hacemos así?", false, Some("radar-1")).unwrap().reply, ANSWER);
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("Opté por preservar el orden de reproducción"));
}

#[test]
fn status_and_eta_anchor_recency_to_the_selected_action_not_foreign_activity() {
    for (question, future) in [("¿En qué anda el agente?", false), ("¿Cuánto le falta para terminar?", false), ("¿En qué anda el agente?", true)] {
        let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
        let r = rig_events(seq.clone(), seq, none(), |store, cwd| {
            let now = crate::collector::now_ms();
            for (id, ts) in [("selected-eta", if future { now + 86_400_000 } else { now - 95_000 }), ("not-selected", now)] {
                let mut e = AgentEvent::new(Agent::Claude, id, ts, Kind::ToolEnd);
                e.project = Some(cwd.into());
                e.tool = Some("Edit".into());
                e.detail = Some("ui/redraw.rs".into());
                store.push(e);
            }
        });
        assert_eq!(r.aether.say_scoped(question, false, Some("selected-eta")).unwrap().reply, ANSWER);
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1);
        let input = followup_input(&prompts[0]);
        let last = &input["observed_activity_newest_first"][0];
        assert_eq!(last["edit_path"], "ui/redraw.rs");
        let age = last.get("seconds_ago").and_then(serde_json::Value::as_u64);
        if future { assert_eq!(age, None); } else { assert!(age.is_some_and(|s| (95..120).contains(&s)), "{last}"); }
    }
}

fn followup_input(prompt: &str) -> serde_json::Value {
    let (_, input) = prompt.split_once("\n<input>").unwrap();
    serde_json::from_str(input.split_once("</input>").unwrap().0).unwrap()
}

#[test]
fn scoped_status_and_eta_include_only_fresh_exact_saved_git_signal() {
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let runner = Arc::new(RecordingRunner::default());
    let id = uuid::Uuid::new_v4();
    let folder = std::env::temp_dir().join(format!("aether-grounded-git-{id}"));
    // Synthetic project identity outside the test observer's candidate directories.
    let project = std::env::current_dir().unwrap().join(format!("synthetic-project-{id}"));
    let key = project.to_str().unwrap();
    let r = rig_events_runner_in(seq.clone(), seq, none(), runner.clone(), folder, |store, _| {
        let mut event = AgentEvent::new(Agent::Claude, "git-session", crate::collector::now_ms(), Kind::Message);
        event.project = Some(key.to_owned());
        event.text = Some("I chose to batch redraws to avoid flicker".into());
        store.push(event);
    });
    let state = &r.aether.project_state;
    let turn = |question: &str| {
        let audit = r.memory.audit_list(100);
        let before = r.prompts().len();
        assert_eq!(r.aether.say_scoped(question, false, Some("git-session")).unwrap().reply, ANSWER);
        assert_eq!(r.prompts().len(), before + 1);
        assert_eq!(r.memory.audit_list(100), audit);
        let prompts = r.prompts();
        let prompt = prompts.last().unwrap();
        for excluded in ["fixture initial commit", "fixture-branch", "verified.txt", "new.txt", "notes.md", key] {
            assert!(!prompt.contains(excluded), "unexpected Git detail: {excluded}");
        }
        followup_input(prompt)["cached_git_observation"].clone()
    };
    const STATUS: &str = "What is the agent working on?";
    r.memory.aether_add_root(key, 1).unwrap();
    assert!(turn(STATUS).is_null(), "a saved root without a cached observation has no Git signal");
    state.seed_observation_for_test(key, false);
    assert!(turn(STATUS).is_null(), "event-only observations are not authorized");
    state.seed_observation_for_test(key, true);
    let status = turn(STATUS);
    assert!(status["observed_at_ms"].as_u64().is_some_and(|ts| ts > 0));
    assert_eq!(status["status_limited"], true);
    assert_eq!(status["observed_change_entries"], 3);
    assert_eq!(status.as_object().unwrap().len(), 3);
    assert_eq!(turn("How much longer will it take?"), status);
    assert!(turn("Why are we doing it this way?").is_null());
    let alias = format!("{key}/");
    r.memory.aether_add_root(&alias, 2).unwrap();
    assert!(turn(STATUS).is_null(), "ambiguous saved spellings must not select Git");
    r.memory.aether_remove_root(&alias, 3).unwrap();
    r.memory.aether_remove_root(key, 4).unwrap();
    assert!(turn(STATUS).is_null(), "a revoked cached observation is not authorized");
    r.memory.aether_add_root(&alias, 5).unwrap();
    assert!(turn(STATUS).is_null(), "an alias is not an exact saved key");
    r.memory.aether_remove_root(&alias, 6).unwrap();
    r.memory.aether_add_root(key, 7).unwrap();
    assert!(state.age_observation_for_test(key, Duration::from_secs(30)));
    assert!(turn(STATUS).is_null(), "stale observations are omitted");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.host.tail_calls().is_empty());
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Tool { .. } | AetherEvent::Confirm { .. })));
    assert!(runner.0.lock().unwrap().is_empty());
}

#[test]
fn unrelated_tool_end_does_not_clear_the_pi_waiting_answer_gate() {
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, cwd| {
        let now = crate::collector::now_ms();
        for (offset, kind, tool, call_id) in [
            (0, Kind::ToolStart, "read", "read-1"),
            (1, Kind::ToolStart, "ask_user", "ask-1"),
            (2, Kind::ToolEnd, "read", "read-1"),
        ] {
            let mut event = AgentEvent::new(Agent::Claude, "pi-scope", now + offset, kind);
            event.project = Some(cwd.into());
            event.source = Some("gentle-shell".into());
            event.tool = Some(tool.into());
            event.call_id = Some(call_id.into());
            store.push(event);
        }
    });
    assert_eq!(r.aether.say_scoped("¿En qué anda el agente?", false, Some("pi-scope")).unwrap().reply, ANSWER);
    assert!(r.prompts()[0].contains("\"tool\":\"session_list\""));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn deictic_engram_question_does_not_guess_a_project_or_use_unrelated_facts() {
    let (r, runner) = fixture();
    for (scope, expects_reason) in [(Some("radar-1"), true), (Some("missing"), false)] {
        let reply = r.aether.say_scoped("¿Qué dice Engram sobre esta decisión?", false, scope).unwrap().reply;
        assert!(reply.contains("No consulté Engram") && reply.contains("proyecto exacto"));
        assert_eq!(reply.contains(REASON), expects_reason);
        assert!(!reply.contains(FOREIGN));
    }
    assert!(r.prompts().is_empty());
    assert!(runner.0.lock().unwrap().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn persisted_handoff_facts_require_the_selected_stream_and_matching_worktree() {
    use crate::assistant::usage::{Metered, UsageLog};
    struct ReportUsage(Arc<Seq>);
    impl Provider for ReportUsage {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "grounded-test".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
            let mut reply = self.0.run(prompt, stop, limits)?;
            reply.usage = Some(crate::assistant::usage::Usage { output: Some(11), ..Default::default() });
            Ok(reply)
        }
    }

    for matching in [true, false] {
        let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
        let log = Arc::new(UsageLog::default());
        let provider = Metered::wrap(Arc::new(ReportUsage(seq.clone())), log.clone());
        let r = rig_events(provider, seq, none(), |store, cwd| {
            let now = crate::collector::now_ms();
            for (kind, ts, text) in [
                (Kind::Prompt, now, "Lee primero el handoff: handoffs/a1b2c3.md"),
                (Kind::Message, now + 1, "PLAN-MARKER: keep the final repaint immediate."),
            ] {
                let mut event = AgentEvent::new(Agent::Claude, "radar-1", ts, kind);
                event.project = Some(cwd.to_owned());
                event.text = Some(text.to_owned());
                store.push(event);
            }
        });
        let worktree = if matching { r.folder.clone() } else { r.folder.join("another-worktree") };
        r.memory.mission_brief_save(&crate::persistence::MissionBrief {
            id: "a1b2c3".into(), created_ms: 1, slug: "bounded".into(), branch: "aether/bounded".into(),
            worktree: worktree.to_string_lossy().into_owned(), objective: "OBJ-MARKER: avoid flicker.".into(), why: Some(REASON.into()),
        }).unwrap();
        assert_eq!(r.aether.say_scoped("¿Te parece una buena forma de resolverlo?", false, Some("radar-1")).unwrap().reply, ANSWER);
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("\"tool\":\"session_list\""));
        assert_eq!(prompts[0].contains("recorded_launch_rationale"), matching);
        if matching {
            assert!(prompts[0].contains("OBJ-MARKER") && prompts[0].contains(REASON) && prompts[0].contains("PLAN-MARKER"));
            assert!(!prompts[0].contains("handoffs/a1b2c3.md"));
            let rows = log.by_provider(0);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].totals.calls, 1);
            assert_eq!(rows[0].totals.usage.output, Some(11));
        }
    }
}

#[test]
fn an_action_in_a_selected_status_answer_is_not_run_or_retried() {
    let (r, runner) = fixture();
    *r.seq.replies.lock().unwrap() = [r#"{"say":"I will act.","calls":[{"tool":"stop_agent","args":{"target":"t-gs1"}}]}"#.to_owned()].into();
    assert!(r.aether.say_scoped("¿En qué anda el agente?", false, Some("radar-1")).is_err());
    assert_eq!(r.prompts().len(), 1);
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(runner.0.lock().unwrap().is_empty());
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Tool { .. } | AetherEvent::Confirm { .. })));
}

#[test]
fn ambiguous_compound_and_continuation_turns_keep_the_regular_route() {
    for (question, scope) in [
        ("Why are we doing it this way?", None),
        ("Why are we doing it this way?", Some("unknown-session")),
        ("Is this a good approach? What other options were there?", Some("radar-1")),
        ("What is the agent working on, and tell it to stop?", Some("radar-1")),
        ("Sigue", Some("radar-1")),
    ] {
        let (r, _) = fixture();
        assert_eq!(r.aether.say_scoped(question, false, scope).unwrap().reply, ANSWER);
        assert!(r.prompts()[0].contains("\"tool\":\"session_list\""), "{question}: skipped regular route");
    }
}

#[test]
fn a_question_in_place_of_an_action_approval_is_not_a_standalone_lookup() {
    let (r, _) = fixture();
    let calls = web_research_tests::fake(&r, Ok(web_research_tests::sample()));
    r.seq.replies.lock().unwrap().push_front(msg_call("pasa los tests"));
    r.aether.say("Pide al agente que pase los tests").unwrap();
    assert!(r.aether.question_expires().is_some());
    let reply = r.aether.say_scoped(web_research_tests::REQUEST, false, Some("radar-1")).unwrap().reply;
    assert_eq!(reply, ANSWER);
    assert!(r.aether.question_expires().is_none());
    assert!(calls.lock().unwrap().is_empty() && r.host.log.lock().unwrap().is_empty());
    assert_eq!(r.prompts().len(), 2);
}

#[test]
fn read_only_host_keeps_the_existing_gate_for_standalone_followups() {
    let (r, _) = fixture();
    r.aether.restrict_fixture(true);
    assert_eq!(r.aether.say_scoped("What other options were there?", false, Some("radar-1")).unwrap().reply, ANSWER);
    assert!(r.prompts()[0].contains("Read-only service:"));
}

#[test]
fn waiting_permission_and_waiting_answer_surface_directly_in_one_roundtrip_without_leaking_command_args() {
    let seq = Arc::new(Seq { replies: Mutex::new([SCRIPT.to_owned(), SCRIPT.to_owned()].into()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, cwd| {
        let now = crate::collector::now_ms();
        let mut perm = AgentEvent::new(Agent::Codex, "perm-scope", now, Kind::PermissionRequest);
        perm.project = Some(cwd.into());
        perm.tool = Some("Bash".into());
        perm.detail = Some("PRIVATE_COMMAND_ARG".into());
        perm.text = Some("PRIVATE_PERMISSION_TEXT".into());
        store.push(perm);

        for (offset, kind, tool, call_id) in [
            (0, Kind::ToolStart, "read", "read-1"),
            (1, Kind::ToolStart, "ask_user", "ask-1"),
            (2, Kind::ToolEnd, "read", "read-1"),
        ] {
            let mut event = AgentEvent::new(Agent::Claude, "ask-scope", now + offset, kind);
            event.project = Some(cwd.into());
            event.source = Some("gentle-shell".into());
            event.tool = Some(tool.into());
            event.call_id = Some(call_id.into());
            store.push(event);
        }
    });

    assert_eq!(r.aether.say_scoped("Por favor, dime ¿está esperando permiso el agente ahora mismo?", false, Some("perm-scope")).unwrap().reply, ANSWER);
    assert_eq!(r.aether.say_scoped("Please tell me, what is the agent waiting for right now?", false, Some("ask-scope")).unwrap().reply, ANSWER);

    let prompts = r.prompts();
    assert_eq!(prompts.len(), 2);
    let perm_input = followup_input(&prompts[0]);
    assert_eq!(perm_input["waiting_state"], "waiting-permission");
    assert_eq!(perm_input["waiting_tool"], "Bash");
    assert!(perm_input.get("waiting_edit_path").is_none());
    assert!(!prompts[0].contains("PRIVATE_COMMAND_ARG") && !prompts[0].contains("PRIVATE_PERMISSION_TEXT"));

    let ask_input = followup_input(&prompts[1]);
    assert_eq!(ask_input["waiting_state"], "waiting-answer");
    assert_eq!(ask_input["waiting_tool"], "ask_user");
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn broadened_spanish_and_english_followups_strip_fillers_and_reject_compound_actions() {
    for (question, expected_fact) in [
        ("Por favor dime, ¿cómo va el agente ahora mismo?", PROGRESS),
        ("Hey, can you tell me how is the agent doing right now?", PROGRESS),
        ("Oye, ¿por qué eligió este enfoque?", REASON),
        ("Please tell me, were there other alternatives?", REASON),
        ("A ver, ¿te parece un buen enfoque?", REASON),
        ("¿Cuánto le queda para terminar por favor?", PROGRESS),
    ] {
        let (r, _) = fixture();
        assert_eq!(r.aether.say_scoped(question, false, Some("radar-1")).unwrap().reply, ANSWER, "{question}");
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1, "{question}");
        assert!(prompts[0].contains(expected_fact), "{question}: missing fact");
        assert!(!prompts[0].contains(FOREIGN) && !prompts[0].contains(SECRET), "{question}: leaked data");
    }
}
