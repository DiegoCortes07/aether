//! Cross the actual chat, bridge and keyboard boundary without granting a fake
//! adapter any ability to execute a process.
use super::*;
use crate::aether::native_turn::NativeSession;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use std::sync::atomic::AtomicUsize;

struct Command {
    attempts: AtomicUsize,
    approved: AtomicBool,
    fail_after_call: bool,
}

impl NativeRunner for Command {
    fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        panic!("ordinary chat must not fall through to a secondary provider");
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        let access = session.console.as_ref().expect("workspace not attached");
        assert!(session.resume.is_none());
        assert!(req.system.contains("BOTH Bash") && req.system.contains("mcp__aether__"));
        let mut mcp = Mcp::open(&req.mcp_config);
        let tools = mcp.names();
        assert!(tools.iter().any(|t| t == "git_status") && tools.iter().any(|t| t == "run_operation"));
        assert!(access.approve("Bash", "git status", &access.folder().join("elsewhere"), cancel).is_err());
        assert!(access.approve("Bash", "git status\nother", access.folder(), cancel).is_err());
        let read = "git config --file local.ini --get display.language";
        assert!(access.observed_provider_read(read, cancel));
        assert!(!access.observed_provider_read(&format!("{read}; git add -- ."), cancel));
        assert!(!access.observed_provider_read("git config --file ../local.ini --get display.language", cancel));
        assert!(!access.observed_provider_read("git config --file local.ini --get private.password", cancel));
        for query in ["git --version", "git rev-parse --is-inside-work-tree", "git rev-parse --show-toplevel"] {
            assert!(access.approve("Bash", query, access.folder(), cancel).is_ok(), "routine diagnostic: {query}");
        }
        let approved = access.approve("Bash", "git --version; git add -- example.txt", access.folder(), cancel).is_ok();
        self.approved.store(approved, Ordering::SeqCst);
        if self.fail_after_call { return Err(AssistantError::new("tool_use", "transport lost")); }
        let (status, error) = mcp.call("git_status", json!({"folder": access.folder()}));
        assert!(!error, "MCP git_status after provider decision: {status}");
        session.observe("10101010-0011-4111-8212-223344556677");
        answer(if approved { "Se autorizó el comando." } else { "No se autorizó el comando." })
    }
}

#[test]
fn native_console_approves_once_without_queueing_or_replaying_a_provider_call() {
    for decision in ["allow", "deny", "revoke", "disconnect", "fresh"] {
        let (r, _) = saved_chat();
        let chat = &r.aether;
        chat.assistant.set_terminals(Arc::new(NoTerminals));
        let fixture = dispatch::worktree_tests::temp_repo();
        let folder = workspace::real_path(&fixture.repo).unwrap();
        std::fs::write(folder.join("local.ini"), "[display]\nlanguage = es\n").unwrap();
        r.memory.aether_add_root(&fixture.root.to_string_lossy(), 1).unwrap();
        if decision != "fresh" { chat.set_edits_enabled(true).unwrap(); }
        let console = chat.console_events();
        let runner = Arc::new(Command { attempts: AtomicUsize::new(0), approved: AtomicBool::new(false), fail_after_call: decision == "disconnect" });
        let seen = runner.clone();
        chat.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));
        assert!(chat.say("/tools disponibles").unwrap().reply.contains("Envía un mensaje"));

        let result = std::thread::scope(|scope| {
            let task = scope.spawn(|| chat.say(&format!("Comprueba el estado de este repositorio: {}", folder.display())));
            let started = Instant::now();
            let card = loop {
                if let Some(body) = console.try_iter().find_map(|event| match event {
                    ConsoleMessage::ConsolePermission(body) => Some(body),
                    _ => None,
                }) { break body; }
                if task.is_finished() || started.elapsed() > Duration::from_secs(12) {
                    chat.cancel_turn();
                    panic!("no native command card: {decision}");
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            if !card.contains("Comando exacto:\ngit --version; git add -- example.txt\n") || !card.contains(&*folder.to_string_lossy()) {
                chat.cancel_turn();
                panic!("unexpected permission: {card}");
            }
            assert!(!card.contains("/consola") && card.contains(MAX_PHRASE));
            match decision {
                "revoke" => { chat.set_edits_enabled(false).unwrap(); }
                "deny" => { chat.say("no").unwrap(); }
                _ => { chat.say(MAX_PHRASE).unwrap(); }
            }
            assert!(chat.process_control(MAX_PHRASE).is_none(), "the keyboard answer cannot be reused");
            task.join().unwrap()
        });
        assert_eq!(seen.attempts.load(Ordering::SeqCst), 1);
        assert_eq!(seen.approved.load(Ordering::SeqCst), matches!(decision, "allow" | "disconnect" | "fresh"));
        if decision == "fresh" {
            assert_eq!(r.memory.settings(), crate::persistence::AutonomySettings::default(), "never change the global settings");
        }
        if matches!(decision, "allow" | "deny") {
            assert!(result.unwrap().reply.contains("autorizó"));
            let report = chat.say("/tools disponibles").unwrap().reply;
            assert!(report.contains("herramientas de Aether") && report.contains("Bash"), "{report}");
            assert!(report.contains("git_status") && report.contains("run_operation"), "{report}");
            let log = r.memory.audit_list(30);
            assert!(log.iter().any(|row| row.action_kind == "aether_console_permission"
                && row.payload.contains("command") && !row.payload.contains("git add")
                && row.approved_by_user == (decision == "allow")));
            assert_eq!(log.iter().filter(|row| row.action_kind == "aether_console_permission"
                && row.execution_status == "automatic" && !row.approved_by_user
                && row.payload.contains("diagnostic")).count(), 3);
            assert_eq!(log.iter().filter(|row| row.action_kind == "aether_console_permission"
                && row.execution_status == "automatic" && !row.approved_by_user
                && row.payload.contains("provider_read")).count(), 1);
        }
        assert!(chat.history().iter().all(|turn| !turn.text.contains(MAX_PHRASE)));
    }
}

#[test]
fn interactive_native_console_skips_extra_permission_but_refuses_terminal_control() {
    struct InteractiveProbe { local_build: bool }

    impl NativeRunner for InteractiveProbe {
        fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
            panic!("expected interactive chat session");
        }

        fn run_chat(&self, _: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
            let access = session.console.as_ref().expect("workspace not attached");
            assert!(access.approve("Bash", "git status", access.folder(), cancel).is_ok(),
                "the user's active interactive request must not need a second Aether prompt");
            assert_eq!(access.approve("Bash", "cargo build", access.folder(), cancel).is_ok(), self.local_build,
                "a native provider cannot silently move the requested build onto this PC");
            for command in ["aether stop example", "taskkill /PID 123"] {
                assert!(access.approve("Bash", command, access.folder(), cancel).is_err(),
                    "terminal deletion must stay on the dedicated Aether tools: {command}");
            }
            // Each one is read the way its own shell does: Claude's is Bash, and Codex gives its PowerShell as quoted words.
            let shell = r"'C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe' -NoProfile -Command";
            assert!(access.approve("Codex", &format!("{shell} 'git status'"), access.folder(), cancel).is_ok());
            for (tool, command) in [
                ("Bash", "CI=1 git push --force".to_owned()), ("Bash", r"git commit -m 'it'\''s' && git reset --hard && git commit -m 'it'\''s'".into()),
                ("Codex", format!("{shell} 'Stop-Process -Id 5'")), ("Codex", format!("{shell} 'git push --force'")), ("shell", "CI=1 git reset --hard".into()),
            ] { assert!(access.approve(tool, &command, access.folder(), cancel).is_err(), "{tool}: {command}"); }
            answer("ok")
        }
    }

    let provider = Envelope::new(&[]);
    let mut r = rig_with(false, provider.clone());
    Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = crate::aether::HostAccess::Interactive;
    let chat = &r.aether;
    chat.attach();
    chat.bind_conversation("tui");
    chat.assistant.set_claude(provider);
    chat.assistant.set_engine("claude", false, 1).unwrap();
    chat.assistant.set_terminals(Arc::new(NoTerminals));
    let fixture = dispatch::worktree_tests::temp_repo();
    let folder = workspace::real_path(&fixture.repo).unwrap();
    r.memory.aether_add_root(&fixture.root.to_string_lossy(), 1).unwrap();
    chat.set_edits_enabled(true).unwrap();
    let console = chat.console_events();
    for (destination, local_build) in [("en la VM", false), ("en mi PC", true)] {
        let runner: Arc<dyn NativeRunner> = Arc::new(InteractiveProbe { local_build });
        chat.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));
        let result = chat.say(&format!("Comprueba el estado y compila {destination}: {}", folder.display())).unwrap();
        assert!(result.reply.contains("ok"));
    }
    assert!(console.try_iter().all(|event| !matches!(event, ConsoleMessage::ConsolePermission(_))),
        "interactive terminal commands must not trigger Aether permission cards");
    let log = r.memory.audit_list(20);
    assert!(log.iter().any(|row| row.action_kind == "aether_console_permission"
        && row.payload.contains("interactive_request") && row.execution_status == "automatic"
        && !row.approved_by_user), "automatic authorization is not a user click");
}

/// A host with one agent, `t-gs1`, open in that folder.
pub(super) struct OneAgent(pub(super) String);
impl crate::assistant::actions::Terminals for OneAgent {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(vec![SessionInfo {
            id: "gs1".into(), program: "claude".into(), title: "t".into(), cwd: self.0.clone(), linked_session_id: Some("radar-1".into()),
            started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
        }])
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(TermError::not_found()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(TermError::io()) }
}

#[test]
fn a_card_typed_beside_the_turn_does_not_close_the_console_of_its_engine() {
    /// The user types `/stop t-gs1` before the engine runs a command of its own.
    struct Typed(Mutex<std::sync::Weak<Aether>>);
    impl NativeRunner for Typed {
        fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
            panic!("expected interactive chat session");
        }

        fn run_chat(&self, _: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
            let access = session.console.as_ref().expect("workspace not attached");
            let chat = self.0.lock().unwrap().upgrade().expect("the chat is open");
            let typed = chat.run_beside(&Call { tool: "stop_agent".into(), args: json!({"target": "t-gs1"}) });
            assert!(matches!(typed, Ok(crate::aether::direct::Direct::Asked(_))), "{typed:?}");
            assert!(access.approve("Bash", "git status", access.folder(), cancel).is_ok());
            assert!(access.observed_provider_read("git config --file local.ini --get display.language", cancel));
            answer("Revisado.")
        }
    }

    let provider = Envelope::new(&[]);
    let mut r = rig_with(false, provider.clone());
    Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = crate::aether::HostAccess::Interactive;
    let chat = &r.aether;
    chat.attach();
    chat.bind_conversation("tui");
    chat.assistant.set_claude(provider);
    chat.assistant.set_engine("claude", false, 1).unwrap();
    let fixture = dispatch::worktree_tests::temp_repo();
    let folder = workspace::real_path(&fixture.repo).unwrap();
    std::fs::write(folder.join("local.ini"), "[display]\nlanguage = es\n").unwrap();
    r.memory.aether_add_root(&fixture.root.to_string_lossy(), 1).unwrap();
    chat.assistant.set_terminals(Arc::new(OneAgent(r.folder())));
    chat.set_edits_enabled(true).unwrap();
    let _console = chat.console_events();
    let runner: Arc<dyn NativeRunner> = Arc::new(Typed(Mutex::new(Arc::downgrade(chat))));
    chat.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));
    let reply = chat.say(&format!("Comprueba el estado de este repositorio: {}", folder.display())).unwrap().reply;
    assert!(reply.contains("Revisado.") && chat.asks_beside(), "{reply}");
}

#[test]
fn work_in_the_provider_terminal_does_not_drop_the_steps_that_are_left() {
    #[derive(Default)]
    struct FirstStep(Mutex<Vec<String>>);
    impl NativeRunner for FirstStep {
        fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
            panic!("expected interactive chat session");
        }
        fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
            let _ = Mcp::open(&req.mcp_config).names();
            let turn = { let mut prompts = self.0.lock().unwrap(); prompts.push(req.prompt.to_owned()); prompts.len() };
            session.observe("10101010-0011-4111-8212-223344556677");
            if turn > 1 { return answer("El resumen ya está escrito en resumen.md, con el resultado de la compilación."); }
            let access = session.console.as_ref().expect("workspace not attached");
            assert!(access.approve("Bash", "git status", access.folder(), cancel).is_ok());
            access.opened("call-1");
            access.closed("call-1");
            answer("La compilación terminó bien.")
        }
    }

    let provider = Envelope::new(&[]);
    let mut r = rig_with(false, provider.clone());
    Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = crate::aether::HostAccess::Interactive;
    let chat = &r.aether;
    chat.attach();
    chat.bind_conversation("tui");
    chat.assistant.set_claude(provider);
    chat.assistant.set_engine("claude", false, 1).unwrap();
    chat.assistant.set_terminals(Arc::new(NoTerminals));
    let fixture = dispatch::worktree_tests::temp_repo();
    let folder = workspace::real_path(&fixture.repo).unwrap();
    r.memory.aether_add_root(&fixture.root.to_string_lossy(), 1).unwrap();
    chat.set_edits_enabled(true).unwrap();
    let _console = chat.console_events();
    let steps = Arc::new(FirstStep::default());
    let runner = steps.clone();
    chat.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));
    chat.say(&format!("Compila en mi PC el proyecto {}, y luego crea un archivo resumen.md con el resultado", folder.display())).unwrap();
    let prompts = steps.0.lock().unwrap();
    assert_eq!(prompts.len(), 2, "the second step of the order is still to do");
    assert!(prompts[1].contains("You also ran commands in your own terminal") && prompts[1].contains("resumen.md"), "{}", prompts[1]);
}

#[test]
fn native_console_first_use_never_overrides_a_saved_denial_or_enables_automation() {
    let (r, _) = saved_chat();
    let chat = &r.aether;
    let fixture = dispatch::worktree_tests::temp_repo();
    let project = workspace::real_path(&fixture.repo).unwrap();
    assert!(!chat.edits_enabled(), "a non-terminal host has no first-use grant");
    let _events = chat.console_events();
    assert!(chat.edits_enabled() && chat.project_edits_enabled(&project));
    assert!(!r.memory.effective_autonomy_for(Some(&project.to_string_lossy())).enabled);
    chat.set_edits_enabled(false).unwrap();
    assert!(!chat.edits_enabled() && !chat.project_edits_enabled(&project));
    chat.set_edits_enabled(true).unwrap();
    assert!(chat.edits_enabled() && chat.project_edits_enabled(&project));
    r.memory.autonomy_emergency_stop(5).unwrap();
    assert!(!chat.edits_enabled() && !chat.project_edits_enabled(&project));
}

#[test]
fn native_console_resumes_same_folder_cursor_and_isolates_other_folders_and_plain_turns() {
    struct ResumeProbe {
        resumes: Mutex<Vec<(Option<String>, bool, Option<PathBuf>)>>,
    }

    impl NativeRunner for ResumeProbe {
        fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
            panic!("expected chat session binding");
        }

        fn run_chat(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
            let _ = Mcp::open(&req.mcp_config).names();
            self.resumes.lock().unwrap().push((
                session.resume.clone(),
                session.console_resumable,
                session.console.as_ref().map(|a| a.folder().to_path_buf()),
            ));
            let next_id = session.resume.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            session.observe(&next_id);
            answer("ok")
        }
    }

    let (r, _) = saved_chat();
    let chat = &r.aether;
    chat.assistant.set_terminals(Arc::new(NoTerminals));
    let _console = chat.console_events();
    chat.set_edits_enabled(true).unwrap();

    let repo_a = dispatch::worktree_tests::temp_repo();
    let folder_a = workspace::real_path(&repo_a.repo).unwrap();
    let repo_b = dispatch::worktree_tests::temp_repo();
    let folder_b = workspace::real_path(&repo_b.repo).unwrap();
    r.memory.aether_add_root(&repo_a.root.to_string_lossy(), 1).unwrap();
    r.memory.aether_add_root(&repo_b.root.to_string_lossy(), 2).unwrap();

    let probe = Arc::new(ResumeProbe { resumes: Mutex::new(Vec::new()) });
    let runner: Arc<dyn NativeRunner> = probe.clone();
    chat.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));

    // Turn 1 plain turn before any folder is bound -> non-console session.
    chat.say("Hola, ¿cómo estás?").unwrap();
    // Turn 2 in folder A -> fresh console-resumable session (must not inherit plain cursor).
    chat.say(&format!("Revisa el estado en {}", folder_a.display())).unwrap();
    // Turn 3 in same folder A -> resumes Turn 2's console-scoped cursor.
    chat.say(&format!("Dime el commit actual en {}", folder_a.display())).unwrap();
    // Turn 4 in different folder B -> fresh cursor (never inherits folder A).
    chat.say(&format!("Revisa el estado en {}", folder_b.display())).unwrap();
    // Turn 5 plain turn after disabling edits -> non-console session (never inherits console cursor).
    chat.set_edits_enabled(false).unwrap();
    chat.say("Hola, resume lo anterior.").unwrap();

    let seen = probe.resumes.lock().unwrap().clone();
    assert_eq!(seen.len(), 5);
    assert!(seen[0].0.is_none() && !seen[0].1 && seen[0].2.is_none(),
        "initial plain turn must not attach console: {seen:?}");
    assert!(seen[1].0.is_none() && seen[1].1 && seen[1].2.as_deref() == Some(folder_a.as_path()),
        "first console turn in folder A must not inherit plain cursor: {seen:?}");
    assert!(seen[2].0.is_some() && seen[2].1 && seen[2].2.as_deref() == Some(folder_a.as_path()),
        "same console folder must resume its cursor: {seen:?}");
    assert!(seen[3].0.is_none() && seen[3].1 && seen[3].2.as_deref() == Some(folder_b.as_path()),
        "switching to another console folder must invalidate prior cursor: {seen:?}");
    assert!(seen[4].0.is_none() && !seen[4].1 && seen[4].2.is_none(),
        "plain turn without console grant must not inherit a console cursor: {seen:?}");
}
