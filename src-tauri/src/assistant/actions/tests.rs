use super::*;
use crate::terminal::console::{AgentRun, PROGRAM_SHELL};
use crate::terminal::protocol::LaunchOptions;

const NOW: u64 = 5_000_000;

#[test]
fn aether_confirmation_token_has_no_deadline_but_regular_tokens_keep_the_ttl() {
    let mut s = session("launch-1", "gentle-shell", None, NOW, true);
    s.agents = vec![AgentRun { run_id: Some(s.id.clone()), agent: s.program.clone(), cwd: s.cwd.clone(), started_ms: s.started_ms, ended_ms: None, session_id: Some("host:launch-1".into()) }];
    let w = Fake::default();
    *w.sessions.lock().unwrap() = vec![s];
    let mem = memory();
    let ctx = AutoContext { settings: AutonomySettings::default(), memory: Some(&mem), only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: true };
    let reg = Registry::new();
    let Issued::Pending(asked) = reg.issue_in_context(&raw("term_write", "t-launch-1", "hola"), &w, &[], &ctx, NOW, TargetContext { chat: true, visible: &|_| true }).unwrap() else { panic!("expected confirmation") };
    assert_eq!(asked.expires_at, NO_DEADLINE);
    assert!(reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + TOKEN_TTL_MS + 1).is_ok());
}

#[test]
fn chat_request_runs_its_exact_write_once_without_claiming_a_user_click() {
    for payload in ["hola", "git push --force"] {
        let host = Echoing::new("codex", |text| format!("›{text}"), Some(3));
        let mem = memory();
        let registry = Registry::new();
        let raw = raw(ACTION_WRITE, "t-a1", payload);
        let chat = TargetContext { chat: true, visible: &|_| true };
        let Issued::Pending(p) = registry.issue_in_context(&raw, &host, &[], &switches_on(&mem, &[], true), NOW, chat).unwrap()
            else { panic!("expected a prepared action") };
        assert_eq!(!p.danger.is_empty(), payload != "hola");
        let execute = || registry.execute_chat_request(&p.token, &p.proposal, &host, Some(&mem), &[], NOW);
        assert_eq!(execute().unwrap().status, "ok");
        assert_eq!(execute().unwrap_err().code, "action_unknown");
        let audit = mem.audit_list(10);
        assert_eq!(audit.len(), 1);
        assert!(!audit[0].approved_by_user);
        assert_eq!(audit[0].execution_status, "ok");
    }
}

#[test]
fn chat_restart_requires_a_decision_only_when_it_would_stop_a_live_agent() {
    let project = dir();
    let host = Fake { supports_resume: true, ..Fake::default() };
    *host.programs.lock().unwrap() = vec![program("claude", "Claude Code", true)];
    let mem = memory();
    let registry = Registry::new();
    for alive in [true, false] {
        *host.sessions.lock().unwrap() = vec![SessionInfo {
            cwd: project.clone(), ..session("one", "claude", Some("session-123"), NOW, alive)
        }];
        let raw = raw(ACTION_RESTART, "t-one", "");
        let context = TargetContext { chat: true, visible: &|_| true };
        let Issued::Pending(p) = registry.issue_in_context(&raw, &host, &[project.clone()], &switches_on(&mem, &[], true), NOW, context).unwrap()
            else { panic!("expected a prepared restart") };
        let result = registry.execute_chat_request(&p.token, &p.proposal, &host, Some(&mem), &[], NOW);
        if alive {
            assert_eq!(result.unwrap_err().code, "chat_action_blocked");
            assert!(host.log().is_empty());
        } else {
            assert_eq!(result.unwrap().spawned.as_deref(), Some("resumed-1"));
            assert_eq!(host.log(), [format!("resume claude {project} one session-123")]);
        }
    }
}

#[test]
fn chat_execution_rejects_terminal_removal_and_non_chat_tokens() {
    let host = world();
    let mem = memory();
    let registry = Registry::new();
    for (action, target, chat) in [(ACTION_KILL, "t-gs1", true), (ACTION_WRITE, "t-gs1", false)] {
        let raw = raw(action, target, if action == ACTION_WRITE { "hola" } else { "" });
        let context = TargetContext { chat, visible: &|_| true };
        let Issued::Pending(p) = registry.issue_in_context(&raw, &host, &[], &switches_on(&mem, &[], true), NOW, context).unwrap()
            else { panic!("expected a prepared action") };
        let error = registry.execute_chat_request(&p.token, &p.proposal, &host, Some(&mem), &[], NOW).unwrap_err();
        assert_eq!(error.code, if chat { "chat_action_blocked" } else { "action_unknown" });
    }
    assert!(host.log().is_empty());
}

#[derive(Default)]
struct Fake {
    sessions: Mutex<Vec<SessionInfo>>,
    programs: Mutex<Vec<ProgramInfo>>,
    log: Mutex<Vec<String>>,
    fail_kill: std::sync::atomic::AtomicBool,
    spawn_error: Mutex<Option<TermError>>,
    write_error: Mutex<Option<TermError>>,
    supports_resume: bool,
}

impl Terminals for Fake {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(self.sessions.lock().unwrap().clone()) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(self.programs.lock().unwrap().clone()) }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        if let Some(e) = self.write_error.lock().unwrap().clone() { return Err(e); }
        self.log.lock().unwrap().push(format!("write {id} {:?} {}/{:?}", String::from_utf8_lossy(bytes), owner.session_id, owner.run_id));
        Ok(())
    }
    fn tail(&self, id: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![format!("tail of {id}"), "token=sk-abcdefghijklmnopqrstuvwx".into()]) }
    fn kill(&self, id: &str) -> Result<(), TermError> {
        if self.fail_kill.load(std::sync::atomic::Ordering::SeqCst) { return Err(TermError::io()); }
        self.log.lock().unwrap().push(format!("kill {id}"));
        Ok(())
    }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> {
        self.log.lock().unwrap().push(format!("spawn {program} {cwd} {title}"));
        Ok("new-1".into())
    }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        if let Some(e) = self.spawn_error.lock().unwrap().clone() { return Err(e); }
        self.log.lock().unwrap().push(format!("spawn_launch {program} {cwd} {title} {:?}/{:?}/{:?}", options.model, options.effort, options.profile));
        Ok("new-2".into())
    }
    fn resumes(&self) -> bool { self.supports_resume }
    fn spawn_resume(&self, program: &str, cwd: &str, title: &str, session: &str, _: &LaunchOptions) -> Result<String, TermError> {
        self.log.lock().unwrap().push(format!("resume {program} {cwd} {title} {session}"));
        Ok("resumed-1".into())
    }
}

impl Fake {
    fn log(&self) -> Vec<String> { self.log.lock().unwrap().clone() }
}

fn session(id: &str, program: &str, linked: Option<&str>, started: u64, alive: bool) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: program.into(), title: id.into(), cwd: "C:\\work\\alpha".into(), linked_session_id: linked.map(str::to_owned),
        started_ms: started, alive, exit_code: None, idle_ms: Some(1234), agents: vec![],
    }
}

#[test]
fn host_owned_native_launch_accepts_text_before_feed_link() {
    let mut s = session("launch-1", "codex", None, NOW, true);
    s.agents = vec![AgentRun { run_id: Some(s.id.clone()), agent: s.program.clone(),
        cwd: s.cwd.clone(), started_ms: s.started_ms, ended_ms: None,
        session_id: Some("host:launch-1".into()) }];
    let owner = targets(&[s.clone()])[0].owner.clone();
    assert_eq!(owner, Some(ExpectedOwner { session_id: "host:launch-1".into(), run_id: Some("launch-1".into()) }));
    let w = Echoing::new("codex", |text| format!("\u{203a}{text}"), Some(3));
    *w.host.sessions.lock().unwrap() = vec![s.clone()];
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue_with(&raw("term_write", "t-launch-1", "hola"), &w, &[],
        &AutoContext { settings: all_on(), memory: Some(&mem), only_sessions: None,
            waiting: &[], roots: &[], launch_folders: &[], confirm_only: false }, NOW).unwrap();
    let Issued::Pending(issued) = issued else { panic!("no blind automatic Enter without telemetry") };
    assert!(w.host.log().is_empty());
    let out = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!((out.status, out.message.as_str()), ("ok", "Mensaje enviado."));
    assert_eq!(w.host.log(), ["write launch-1 \"hola\" host:launch-1/Some(\"launch-1\")", "write launch-1 \"\\r\" host:launch-1/Some(\"launch-1\")"]);
    for change in ["replace", "dead", "link"] {
        *w.host.sessions.lock().unwrap() = vec![s.clone()];
        w.host.log.lock().unwrap().clear();
        let issued = reg.issue(&raw("term_write", "t-launch-1", "hola"), &w, &[], NOW + 2).unwrap();
        match change {
            "replace" => w.host.sessions.lock().unwrap()[0].agents[0].run_id = Some("replacement".into()),
            "dead" => w.host.sessions.lock().unwrap()[0].alive = false,
            _ => w.host.sessions.lock().unwrap()[0].linked_session_id = Some("feed".into()),
        }
        let before = w.host.sessions.lock().unwrap().clone();
        assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 3).is_err());
        assert!(w.host.log().is_empty());
        assert_eq!(*w.host.sessions.lock().unwrap(), before);
    }
    s.agents.clear();
    assert!(targets(&[s.clone()])[0].owner.is_none(), "legacy hosts still refuse");
    s.program = PROGRAM_SHELL.into();
    assert!(targets(&[s.clone()])[0].owner.is_none(), "a shell prompt is not a native agent");
    s.alive = false;
    assert!(targets(&[s]).is_empty());
}

#[test]
fn confirmed_restart_rechecks_frozen_link_and_never_replays_mission_task() {
    let project = dir();
    let w = Fake { supports_resume: true, ..Fake::default() };
    *w.programs.lock().unwrap() = vec![program("claude", "Claude Code", true)];
    *w.sessions.lock().unwrap() = vec![SessionInfo { cwd: project.clone(), ..session("ended", "claude", Some("session-123"), NOW, false) }];
    let mem = memory();
    let reg = Registry::new();
    let raw = raw("term_restart", "t-ended", "");
    let issued = reg.issue_with(&raw, &w, &[project.clone()], &switches_on(&mem, &[], true), NOW).unwrap();
    let Issued::Pending(asked) = issued else { panic!("restart must wait for confirmation") };
    assert!(w.log().is_empty(), "proposal must not start or send anything");
    *w.sessions.lock().unwrap() = vec![
        SessionInfo { cwd: project.clone(), ..session("ended", "claude", Some("session-123"), NOW, false) },
        SessionInfo { cwd: project.clone(), ..session("other", "claude", Some("session-123"), NOW, true) },
    ];
    assert!(reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + 1).is_err(), "a newly live duplicate blocks restart");
    assert!(w.log().is_empty(), "no kill, fresh spawn, resume or task replay before/after refusal");

    *w.sessions.lock().unwrap() = vec![SessionInfo { cwd: project.clone(), ..session("ended", "claude", Some("session-123"), NOW, false) }];
    let issued = reg.issue_with(&raw, &w, &[project.clone()], &switches_on(&mem, &[], true), NOW + 2).unwrap();
    let Issued::Pending(asked) = issued else { panic!("restart must wait for confirmation") };
    let original = w.sessions.lock().unwrap()[0].clone();
    assert!(reg.resumes_terminal(&asked.token, &original));
    w.sessions.lock().unwrap()[0].started_ms += 1;
    assert!(!reg.resumes_terminal(&asked.token, &w.sessions.lock().unwrap()[0]));
    assert!(reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + 3).is_err(), "a reused host ID is not the same launch");
    w.sessions.lock().unwrap()[0] = original;
    let issued = reg.issue_with(&raw, &w, &[project.clone()], &switches_on(&mem, &[], true), NOW + 4).unwrap();
    let Issued::Pending(asked) = issued else { panic!("restart must wait for confirmation") };
    assert!(w.log().is_empty());
    let out = reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + 5).unwrap();
    assert_eq!(out.spawned.as_deref(), Some("resumed-1"));
    assert_eq!(w.log(), [format!("resume claude {project} ended session-123")], "resume only; never deliver the mission task");
    let _ = std::fs::remove_dir_all(project);
}

fn session_in(id: &str, cwd: &str) -> SessionInfo {
    SessionInfo { cwd: cwd.into(), ..session(id, "gentle-shell", None, 10, false) }
}

fn console_with_run(id: &str, run_id: &str, session_id: &str, started: u64) -> SessionInfo {
    let mut s = session(id, PROGRAM_SHELL, None, started, true);
    s.agents = vec![AgentRun { run_id: Some(run_id.into()), agent: "claude".into(), cwd: "C:\\work\\beta".into(), started_ms: started, ended_ms: None, session_id: Some(session_id.into()) }];
    s
}

fn program(id: &str, label: &str, available: bool) -> ProgramInfo { ProgramInfo { id: id.into(), label: label.into(), available, can_resume: true } }

fn world() -> Fake {
    let f = Fake::default();
    *f.sessions.lock().unwrap() = vec![
        session("gs1", "gentle-shell", Some("radar-sess-1"), 100, true),
        console_with_run("con1", "run-9", "radar-sess-2", 200),
        session("idle-console", PROGRAM_SHELL, None, 300, true),
        session("dead", "gentle-shell", Some("radar-sess-3"), 50, false),
        session("bad id!", "gentle-shell", Some("x"), 60, true),
    ];
    *f.programs.lock().unwrap() = vec![
        program("claude", "Claude Code", true), program("codex", "Codex", false), program("shell", "Consola", true),
        program("test-shell", "Test shell", true), program("gentle-shell", "Gentle Shell", true),
    ];
    f
}

fn raw(action: &str, target: &str, payload: &str) -> RawProposal {
    RawProposal { title: "Título".into(), target_session: target.into(), action: action.into(), payload: payload.into(), explanation: "Porque sí".into(), launch: LaunchOptions::default() }
}

fn memory() -> Memory { Memory::open_in_memory().unwrap() }

/// The path separator of this platform: the fixtures spell paths with it, so they name the same folder on both.
const SEP: char = std::path::MAIN_SEPARATOR;

/// A folder that is not on this computer, spelled as an absolute local path of this platform.
fn absent() -> String { if cfg!(windows) { r"C:\no\existe\nunca".to_owned() } else { "/no/existe/nunca".to_owned() } }

/// A network share, spelled as this platform spells one.
fn unc() -> String { if cfg!(windows) { r"\\server\share\x".to_owned() } else { "//server/share/x".to_owned() } }

/// Another spelling of the same existing folder: Windows ignores letter case and takes either slash; elsewhere only a trailing slash is added.
fn spelled_another_way(path: &str) -> String { if cfg!(windows) { path.to_uppercase().replace('\\', "/") } else { format!("{path}/") } }

fn dir() -> String {
    let d = std::env::temp_dir().join(format!("agent-radar-actions-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d.to_string_lossy().into_owned()
}

#[test]
fn only_live_hosted_terminals_with_a_safe_id_can_be_targeted_and_owners_come_from_the_host() {
    let t = targets(&world().list().unwrap());
    assert_eq!(t.iter().map(|t| t.reference.as_str()).collect::<Vec<_>>(), ["t-gs1", "t-con1", "t-idle-console"]);
    assert_eq!(t[0].owner, Some(ExpectedOwner { session_id: "radar-sess-1".into(), run_id: None }));
    assert_eq!((t[1].agent.as_str(), t[1].cwd.as_str()), ("claude", "C:\\work\\beta"));
    assert_eq!(t[1].owner, Some(ExpectedOwner { session_id: "radar-sess-2".into(), run_id: Some("run-9".into()) }));
    assert_eq!(t[2].owner, None, "a shell with no agent running cannot be typed into");
}

#[test]
fn the_context_names_what_can_be_targeted_without_anything_that_changes_by_the_second() {
    let w = world();
    let text = context_section(&w.list().unwrap(), &w.programs().unwrap(), &["C:\\work\\alpha".to_owned()]);
    assert!(text.contains("- t-gs1: gentle-shell · alpha (can receive text and be stopped)"), "{text}");
    assert!(text.contains("- t-idle-console: console · alpha (can only be stopped)"));
    assert!(text.contains("- claude: Claude Code") && text.contains("- gentle-shell: Gentle Shell"));
    assert!(!text.contains("codex") && !text.contains("Consola") && !text.contains("test-shell"), "unavailable programs and bare shells are not offered");
    assert!(text.contains("- C:\\work\\alpha"));
    assert!(!text.contains("1234"), "the idle time would make every preview stale");
    assert!(!text.contains("dead") && !text.contains("bad id"));
}

#[test]
fn context_targets_are_newest_first_and_complete_rows_report_omissions() {
    let sessions: Vec<_> = (0..40).map(|i| session(&format!("s{i:02}"), "gentle-shell", Some(&format!("owner-{i}")), i, true)).collect();
    let text = context_section(&sessions, &[], &[]);
    assert!(text.contains("- t-s39:"), "newest terminal is presented: {text}");
    assert!(text.contains("- t-s08:"), "the last of the 32-terminal presentation window is present: {text}");
    assert!(!text.contains("- t-s07:"), "older terminal is outside the window: {text}");
    assert!(text.contains("terminals omitted: 8"), "terminal truncation is explicit: {text}");
    assert!(text.chars().count() <= SECTION_CHARS, "whole action section stays bounded");
}

#[test]
fn context_keeps_recent_projects_and_marks_count_and_character_cuts() {
    let mut sessions: Vec<_> = (0..40).map(|i| {
        let mut s = session(&format!("s{i:02}"), "gentle-shell", None, i, false);
        s.cwd = format!("C:\\work\\project-{i:02}");
        s
    }).collect();
    // Assistant::known_projects returns the most recently active projects first.
    let projects: Vec<_> = sessions.iter().rev().map(|s| s.cwd.clone()).collect();
    let text = context_section(&sessions, &[], &projects);
    assert!(text.contains("- C:\\work\\project-39") && !text.contains("- C:\\work\\project-07"), "{text}");
    assert!(text.contains("folders omitted: 8"), "{text}");

    sessions[39].cwd = format!("C:\\work\\{}", "長".repeat(SECTION_CHARS));
    let text = context_section(&sessions, &[], &[sessions[39].cwd.clone()]);
    assert!(text.chars().count() <= SECTION_CHARS && !text.contains('長'), "{text}");
    assert!(text.contains("folders omitted: 1"), "{text}");
}

#[test]
fn exact_chat_actions_outside_the_newest_32_still_require_confirmation() {
    let w = Fake::default();
    *w.sessions.lock().unwrap() = (0..40).map(|i| session(&format!("s{i:02}"), "gentle-shell", Some(&format!("owner-{i}")), i, true)).collect();
    let reg = Registry::new();
    let mem = memory();
    let ctx = switches_on(&mem, &[], false);
    let propose = |action, payload| reg.issue_in_context(&raw(action, "t-s00", payload), &w, &[], &ctx, NOW,
        TargetContext { chat: true, visible: &|_| true });
    let err = reg.issue_with(&raw(ACTION_KILL, "t-s00", ""), &w, &[], &ctx, NOW).unwrap_err();
    assert!(err.message.contains("fuera de la ventana") && !err.message.contains("no existe"), "{err:?}");
    assert!(matches!(propose(ACTION_WRITE, "hola"), Ok(Issued::Pending(_))));
    let Issued::Pending(kill) = propose(ACTION_KILL, "").unwrap() else { panic!("must ask even with auto_kill") };
    assert!(w.log().is_empty());
    reg.execute(&kill.token, &kill.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!(w.log(), ["kill s00"]);
}

#[test]
fn typed_keys_resolve_exact_chat_targets_and_check_visibility() {
    let w = Fake::default();
    *w.sessions.lock().unwrap() = (0..40).map(|i| session(&format!("s{i:02}"), "gentle-shell", Some(&format!("owner-{i}")), i, true)).collect();
    let reg = Registry::new();
    let mem = memory();
    let ctx = switches_on(&mem, &[], true);
    let propose = |target| reg.issue_in_context(&raw(ACTION_KEY, target, "interrupt"), &w, &[], &ctx, NOW,
        TargetContext { chat: true, visible: &|s| s.id != "s39" });
    assert!(propose("t-s39").is_err());
    let Issued::Pending(asked) = propose("t-s00").unwrap() else { panic!("typed keys always ask") };
    assert!(w.log().is_empty());
    reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!(w.log(), [format!("write s00 {:?} owner-0/None", "\x1b")]);
}

#[test]
fn a_write_proposal_is_validated_against_the_live_terminal_and_gets_a_long_random_single_use_token() {
    let w = world();
    let reg = Registry::new();
    let a = reg.issue(&raw("term_write", "t-gs1", "  npm test\u{1b}[31m\r\n"), &w, &[], NOW).unwrap();
    assert_eq!(a.proposal.payload, "npm test[31m", "escape and control characters are dropped, and the user sees the cleaned text");
    assert_eq!((a.proposal.action.as_str(), a.proposal.target_session.as_str(), a.expires_at), ("term_write", "t-gs1", NOW + TOKEN_TTL_MS));
    assert!(a.target_label.contains("gentle-shell") && a.target_label.contains("alpha"));
    assert_eq!(a.token.len(), 64);
    let b = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    assert_ne!(a.token, b.token);
    assert_eq!(reg.pending_count(), 2);
}

#[test]
fn proposals_the_model_cannot_back_up_are_refused_with_a_reason_and_leave_no_token() {
    let w = world();
    let reg = Registry::new();
    let code = |p: RawProposal| reg.issue(&p, &w, &["C:\\work\\alpha".into()], NOW).unwrap_err().code;
    assert_eq!(code(raw("term_write", "t-nope", "hi")), "action_invalid");
    assert_eq!(code(raw("term_write", "t-dead", "hi")), "action_invalid", "a terminal that already exited");
    assert_eq!(code(raw("term_write", "gs1", "hi")), "action_invalid", "only the refs the context issued");
    assert_eq!(code(raw("term_write", "t-idle-console", "hi")), "action_invalid", "no agent to type to");
    assert_eq!(code(raw("term_write", "t-gs1", " \n ")), "action_invalid");
    assert_eq!(code(raw("term_write", "t-gs1", &"x".repeat(MAX_PAYLOAD_CHARS + 1))), "action_invalid");
    assert_eq!(code(raw("rm_rf", "t-gs1", "")), "action_invalid");
    assert_eq!(code(raw("term_spawn", "C:\\work\\alpha", "shell")), "action_invalid", "a bare shell is never started by an action");
    assert_eq!(code(raw("term_spawn", "C:\\work\\alpha", "test-shell")), "action_invalid");
    assert_eq!(code(raw("term_spawn", "C:\\work\\alpha", "codex")), "action_invalid", "not available");
    assert_eq!(code(raw("term_spawn", "C:\\elsewhere", "claude")), "action_invalid", "unknown project");
    assert_eq!(reg.pending_count(), 0);
}

#[test]
fn a_message_the_profile_guard_holds_back_says_why_instead_of_that_the_agent_refused_it() {
    // The reported «term_write falló» on a Gentle Shell launched with a profile: the host refused because the profile
    // binding was not confirmed, and the card said only «El agente ya no acepta el mensaje».
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    *w.write_error.lock().unwrap() = Some(crate::terminal::gentle_extension::binding_unconfirmed());
    let issued = reg.issue(&raw("term_write", "t-gs1", "Fase 1"), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "action_failed");
    assert!(err.message.contains("perfil") && err.message.contains("no se envió el mensaje") && !err.message.contains("ya no acepta"), "{}", err.message);
    assert!(w.log().is_empty());
    assert_eq!(mem.audit_list(5)[0].execution_status, "failed");
    // Any other refusal keeps its words.
    *w.write_error.lock().unwrap() = Some(TermError::io());
    let issued = reg.issue(&raw("term_write", "t-gs1", "Fase 1"), &w, &[], NOW + 2).unwrap();
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 3).unwrap_err().message, "El agente ya no acepta el mensaje; no se envió");
}

#[test]
fn approving_writes_the_text_then_enter_to_the_owner_and_records_pending_then_ok() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_write", "t-con1", "pasa los tests"), &w, &[], NOW).unwrap();
    let out = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 5_000).unwrap();
    assert_eq!((out.status, out.message.as_str()), ("ok", "Mensaje enviado."));
    assert_eq!(w.log(), vec![
        "write con1 \"pasa los tests\" radar-sess-2/Some(\"run-9\")".to_string(),
        "write con1 \"\\r\" radar-sess-2/Some(\"run-9\")".to_string(),
    ]);
    let audit = mem.audit_list(10);
    assert_eq!(audit.len(), 1);
    assert_eq!((audit[0].action_kind.as_str(), audit[0].payload.as_str(), audit[0].approved_by_user, audit[0].execution_status.as_str()), ("term_write", "pasa los tests", true, "ok"));
    let target = audit[0].target_session.clone().unwrap();
    assert!(target.starts_with("t-con1 | claude · beta | host=con1 owner=radar-sess-2"), "{target}");
    // Replaying the same click fails and does nothing.
    let again = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 6_000).unwrap_err();
    assert_eq!(again.code, "action_unknown");
    assert_eq!(w.log().len(), 2);
    assert_eq!(mem.audit_list(10).len(), 1);
}

#[test]
fn a_token_older_than_sixty_seconds_fails_closed_and_is_recorded_as_expired() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    let late = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + TOKEN_TTL_MS + 1).unwrap_err();
    assert_eq!(late.code, "action_expired");
    assert!(w.log().is_empty());
    assert_eq!(mem.audit_list(5)[0].execution_status, "expired");
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err().code, "action_unknown", "an expired token cannot be revived");
    // Exactly at the limit still works.
    let ok = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    assert!(reg.execute(&ok.token, &ok.proposal, &w, Some(&mem), NOW + TOKEN_TTL_MS).is_ok());
}

#[test]
fn any_change_to_the_proposal_or_a_made_up_token_fails_closed_and_burns_the_token() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    for tweak in [
        Proposal { payload: "rm -rf /".into(), ..issued.proposal.clone() },
    ] {
        let err = reg.execute(&issued.token, &tweak, &w, Some(&mem), NOW + 1).unwrap_err();
        assert_eq!(err.code, "action_tampered");
    }
    assert!(w.log().is_empty());
    assert_eq!(mem.audit_list(5)[0].execution_status, "tampered");
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 2).unwrap_err().code, "action_unknown", "the genuine proposal cannot be used after a tampered attempt");
    let other = reg.issue(&raw("term_kill", "t-gs1", ""), &w, &[], NOW).unwrap();
    let swapped = Proposal { target_session: "t-con1".into(), ..other.proposal.clone() };
    assert_eq!(reg.execute(&other.token, &swapped, &w, Some(&mem), NOW + 1).unwrap_err().code, "action_tampered");
    assert_eq!(reg.execute("forged", &other.proposal, &w, Some(&mem), NOW + 1).unwrap_err().code, "action_unknown");
    assert!(w.log().is_empty());
}

#[test]
fn if_the_terminal_changed_hands_after_the_proposal_nothing_is_sent() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_write", "t-con1", "hola"), &w, &[], NOW).unwrap();
    // The agent that owned the console finished and another one started in it.
    w.sessions.lock().unwrap()[1] = console_with_run("con1", "run-10", "radar-sess-9", 200);
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "action_failed");
    assert!(w.log().is_empty());
    assert_eq!(mem.audit_list(5)[0].execution_status, "failed");
    // And a terminal that exited in between.
    let issued = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    w.sessions.lock().unwrap()[0].alive = false;
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err().code, "action_failed");
    assert!(w.log().is_empty());
}

#[test]
fn nothing_runs_without_an_audit_log_to_write_to() {
    let w = world();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, None, NOW + 1).unwrap_err();
    assert_eq!(err.code, "audit_unavailable");
    assert!(w.log().is_empty());
}

#[test]
fn rejecting_is_recorded_and_burns_the_token() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_kill", "t-gs1", ""), &w, &[], NOW).unwrap();
    reg.reject(&issued.token, Some(&mem), NOW + 3_000);
    let audit = mem.audit_list(5);
    assert_eq!((audit.len(), audit[0].approved_by_user, audit[0].execution_status.as_str(), audit[0].timestamp), (1, false, "rejected", NOW + 3_000));
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 4_000).unwrap_err().code, "action_unknown");
    reg.reject("never-issued", Some(&mem), NOW);
    assert_eq!(mem.audit_list(5).len(), 1);
    assert!(w.log().is_empty());
}

#[test]
fn stopping_a_terminal_and_a_failed_stop_are_both_recorded_truthfully() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_kill", "t-idle-console", "ignored payload"), &w, &[], NOW).unwrap();
    assert_eq!(issued.proposal.payload, "", "a stop carries no payload");
    assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).is_ok());
    assert_eq!(w.log(), vec!["kill idle-console".to_string()]);
    w.fail_kill.store(true, std::sync::atomic::Ordering::SeqCst);
    let issued = reg.issue(&raw("term_kill", "t-gs1", ""), &w, &[], NOW).unwrap();
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err().code, "action_failed");
    let statuses: Vec<String> = mem.audit_list(5).into_iter().map(|a| a.execution_status).collect();
    assert!(statuses.contains(&"ok".to_string()) && statuses.contains(&"failed".to_string()), "{statuses:?}");
}

#[test]
fn a_new_agent_starts_only_from_an_allowlisted_program_in_a_known_existing_project() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("spawned-before", &project));
    let issued = reg.issue(&raw("term_spawn", &project, "claude"), &w, &[project.clone()], NOW).unwrap();
    assert_eq!((issued.proposal.action.as_str(), issued.proposal.payload.as_str()), ("term_spawn", "claude"));
    assert_eq!(issued.proposal.target_session, project, "the project is stored with the spelling Radar knows");
    assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).is_ok());
    assert_eq!(w.log(), vec![format!("spawn claude {project} Asistente")]);
    let audit = mem.audit_list(5);
    assert_eq!((audit[0].payload.as_str(), audit[0].execution_status.as_str()), (format!("claude @ {project}").as_str(), "ok"));
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn a_folder_that_only_events_mention_is_never_offered_for_starting_an_agent() {
    // Events can be posted by any local process: the context offers only folders where the user already runs a hosted
    // terminal. Starting anywhere else is still possible, but only after the user's yes (the next tests).
    let w = world();
    let planted = dir();
    let text = context_section(&w.list().unwrap(), &w.programs().unwrap(), &[planted.clone(), "C:\\work\\alpha".into()]);
    assert!(!text.contains(&planted) && text.contains("- C:\\work\\alpha"), "{text}");
    let _ = std::fs::remove_dir_all(planted);
}

fn switches_on<'a>(mem: &'a Memory, roots: &'a [String], confirm_only: bool) -> AutoContext<'a> {
    AutoContext { settings: all_on(), memory: Some(mem), only_sessions: None, waiting: &[], roots, launch_folders: &[], confirm_only }
}

#[test]
fn a_folder_a_radar_terminal_works_or_worked_in_is_where_the_user_works_even_when_no_event_names_it() {
    // A console, or an agent whose events already left memory: the host's own list is the proof, as the rule says.
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("mine", &project));
    let Issued::Auto(done) = reg.issue_with(&raw("term_spawn", &project, "claude"), &w, &[], &switches_on(&mem, &[], false), NOW).unwrap() else {
        panic!("a folder the user already works in may start alone when the switch is on")
    };
    assert_eq!((done.status, done.proposal.target_session.as_str()), ("ok", project.as_str()));
    assert_eq!(w.log(), vec![format!("spawn claude {project} Asistente")]);
    // Restarting that ended terminal, whose folder no event names either.
    let Issued::Pending(again) = reg.issue_with(&raw("term_restart", "t-mine", ""), &w, &[], &switches_on(&mem, &[], true), NOW + 1).unwrap() else {
        panic!("a restart always waits for the yes")
    };
    assert!(again.target_label.contains(&project), "{}", again.target_label);
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn any_existing_local_folder_the_user_names_can_start_an_agent_but_only_after_the_users_yes() {
    // The user may name any folder, by `/new` or in the chat: one no Radar terminal works in and no root holds (the
    // events alone prove nothing), or a root itself, waits for the yes whatever the switches say.
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let (named, root) = (dir(), dir());
    let roots = [root.clone()];
    for folder in [&named, &root] {
        let Issued::Pending(asked) = reg.issue_with(&raw("term_spawn", folder, "claude"), &w, &[named.clone()], &switches_on(&mem, &roots, false), NOW).unwrap() else {
            panic!("{folder} starts only after the yes")
        };
        assert_eq!(asked.proposal.target_session, *folder, "the folder as the user named it");
        assert!(asked.target_label.contains(folder.as_str()), "the card carries the whole path: {}", asked.target_label);
    }
    // A root stays a root with a Radar terminal in it; and a folder only a console's run marker names (any program in
    // that console can print one) is not where the user works either, while no event names it.
    let planted = dir();
    let mut console = session("con-x", PROGRAM_SHELL, None, 400, false);
    console.agents = vec![AgentRun { run_id: Some("run-x".into()), agent: "claude".into(), cwd: planted.clone(), started_ms: 400, ended_ms: Some(401), session_id: None }];
    w.sessions.lock().unwrap().extend([session_in("at-root", &root), console]);
    for folder in [&root, &planted] {
        let issued = reg.issue_with(&raw("term_spawn", folder, "claude"), &w, &[named.clone()], &switches_on(&mem, &roots, false), NOW).unwrap();
        assert!(matches!(issued, Issued::Pending(_)), "{folder} waits for the yes");
    }
    assert!(w.log().is_empty() && mem.audit_list(5).is_empty(), "nothing started, nothing audited before the yes");
    let asked = reg.issue(&raw("term_spawn", &format!("  {named}  "), "claude"), &w, &[], NOW).unwrap();
    assert!(reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + 1).is_ok());
    assert_eq!(w.log(), vec![format!("spawn claude {named} Asistente")]);
    assert_eq!(mem.audit_list(5)[0].execution_status, "ok");
    // Only a folder this computer has, named by its whole path.
    for (folder, why) in [
        ("", "Falta la carpeta"), ("proyecto", "ruta completa"), (&format!("{named}{SEP}..{SEP}{}", base_name(&root)), "ruta completa"),
        (&format!("{named}\u{202E}"), "ruta completa"),
        (&absent(), "no está disponible"), (&unc(), "no está disponible"),
    ] {
        let err = reg.issue(&raw("term_spawn", folder, "claude"), &w, &[], NOW).unwrap_err();
        assert!(err.code == "action_invalid" && err.message.contains(why), "{folder}: {}", err.message);
    }
    let _ = (std::fs::remove_dir_all(named), std::fs::remove_dir_all(root), std::fs::remove_dir_all(planted));
}

#[test]
fn a_start_refused_for_its_folder_says_which_path_it_checked_and_why() {
    // «No está disponible» alone hid what was checked: a misspelled folder (`Documents` for `Documentos`) and an
    // existing one named as `\\?\C:\...` were refused with the same words, while the folder could be read.
    let w = world();
    let reg = Registry::new();
    let named = dir();
    let refused = |folder: &str| {
        let err = reg.issue(&raw("term_spawn", folder, "claude"), &w, &[], NOW).unwrap_err();
        assert_eq!(err.code, "action_invalid", "{folder}");
        err.message
    };
    let missing = std::path::Path::new(&named).join("Documents").to_string_lossy().into_owned();
    assert_eq!(refused(&missing), format!("La carpeta del proyecto no está disponible en este equipo: no existe «{missing}»"));
    assert_eq!(refused("\\\\server\\share\\x"), "La carpeta del proyecto no está disponible en este equipo: «\\\\server\\share\\x» es una ruta de red o de dispositivo");
    assert_eq!(refused("\\\\.\\C:\\x"), "La carpeta del proyecto no está disponible en este equipo: «\\\\.\\C:\\x» es una ruta de red o de dispositivo");
    // The path is repeated without the characters that would make the refusal render differently from its bytes.
    assert_eq!(refused("\\\\server\\sh\u{202E}are"), "La carpeta del proyecto no está disponible en este equipo: «\\\\server\\share» es una ruta de red o de dispositivo");
    if cfg!(windows) {
        // The `\\?\` form of an existing local folder is still refused (the host takes only `X:\...`), and the
        // refusal gives the usual form; a network share in that form stays a network path.
        assert_eq!(refused(&format!("\\\\?\\{named}")), format!("Indica la carpeta sin el prefijo «\\\\?\\», así: «{named}», para iniciar el agente ahí"));
        assert_eq!(refused("\\\\?\\UNC\\server\\share"), "La carpeta del proyecto no está disponible en este equipo: «\\\\?\\UNC\\server\\share» es una ruta de red o de dispositivo");
    }
    // Named the usual way, the same folder starts after the yes, as before.
    assert_eq!(reg.issue(&raw("term_spawn", &named, "claude"), &w, &[], NOW).unwrap().proposal.target_session, named);
    assert!(w.log().is_empty(), "nothing started before the yes");
    let _ = std::fs::remove_dir_all(named);
}

#[test]
fn invisible_and_direction_changing_characters_cannot_make_the_card_differ_from_what_is_typed() {
    let w = world();
    let reg = Registry::new();
    let sneaky = "echo \u{202E}tset\u{202C} ok\u{200B}\u{FEFF}\u{2066}x\u{2069}";
    let i = reg.issue(&RawProposal { title: "T\u{202E}ítulo".into(), explanation: "po\u{200B}rque".into(), ..raw("term_write", "t-gs1", sneaky) }, &w, &[], NOW).unwrap();
    assert_eq!(i.proposal.payload, "echo tset okx");
    assert_eq!((i.proposal.title.as_str(), i.proposal.explanation.as_str()), ("Título", "porque"));
    assert!(i.proposal.payload.chars().all(|c| !is_invisible(c)));
}

#[test]
fn a_message_is_one_line_and_never_opens_the_agents_shell_mode() {
    let w = world();
    let reg = Registry::new();
    let one = reg.issue(&raw("term_write", "t-gs1", "primero\nsegundo\r\ntercero"), &w, &[], NOW).unwrap();
    assert_eq!(one.proposal.payload, "primero segundo  tercero", "a newline cannot turn one approved message into several submissions");
    for shell in ["!rm -rf build", "  !ls"] {
        let err = reg.issue(&raw("term_write", "t-gs1", shell), &w, &[], NOW).unwrap_err();
        assert_eq!(err.code, "action_invalid", "{shell}");
    }
    assert!(reg.issue(&raw("term_write", "t-gs1", "/compact"), &w, &[], NOW).is_ok(), "slash commands are ordinary messages");
}

#[test]
fn desktop_actions_accept_targets_in_the_32_terminal_window_only() {
    let w = Fake::default();
    *w.sessions.lock().unwrap() = (0..MAX_TERMINAL_TARGETS as u64 + 3).map(|i| session(&format!("s{i:02}"), "gentle-shell", Some(&format!("radar-{i}")), i, true)).collect();
    let reg = Registry::new();
    assert!(reg.issue(&raw("term_write", "t-s34", "hola"), &w, &[], NOW).is_ok(), "newest terminal is within the presentation window");
    let outside = reg.issue(&raw("term_write", "t-s02", "hola"), &w, &[], NOW).unwrap_err();
    assert!(outside.message.contains("fuera de la ventana") && !outside.message.contains("no existe"), "{outside:?}");
}

#[test]
fn the_expanded_window_never_auto_stops_or_auto_writes_to_the_new_recipients() {
    let w = Fake::default();
    *w.sessions.lock().unwrap() = (0..14).map(|i| session(&format!("s{i}"), "gentle-shell", Some(&format!("owner-{i}")), i, true)).collect();
    let reg = Registry::new();
    let mem = memory();
    let ctx = switches_on(&mem, &[], false);
    let visible = |s: &SessionInfo| s.id != "s12";
    let propose = |action, target| reg.issue_in_context(&raw(action, target, "pasa los tests"), &w, &[], &ctx, NOW,
        TargetContext { chat: true, visible: &visible });
    assert!(propose(ACTION_WRITE, "t-s12").is_err(), "internal recipient");
    assert!(propose(ACTION_KILL, "t-s12").is_err(), "internal recipient");
    let Issued::Pending(kill) = propose(ACTION_KILL, "t-s13").unwrap() else { panic!("must ask even with auto_kill") };
    assert!(w.log().is_empty());
    reg.execute(&kill.token, &kill.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert!(w.log().contains(&"kill s13".to_owned()));
    let Issued::Pending(ask) = propose(ACTION_WRITE, "t-s13").unwrap() else { panic!("must ask even with auto_message") };
    assert_eq!(w.log().len(), 1, "the write is still pending");
    w.sessions.lock().unwrap()[0].alive = false;
    assert!(propose(ACTION_WRITE, "t-s0").is_err(), "closed in this turn");
    let result = reg.execute(&ask.token, &ask.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!(result.status, "ok");
    assert_eq!(w.log(), ["kill s13", r#"write s13 "pasa los tests" owner-13/None"#, r#"write s13 "\r" owner-13/None"#]);
    let audit = mem.audit_list(10);
    assert_eq!(audit.len(), 2);
    assert!(audit.iter().all(|row| row.approved_by_user && row.execution_status == "ok"));
}

#[test]
fn credentials_are_refused_even_before_a_token_exists_and_a_dangerous_message_needs_the_typed_phrase() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    for secret in ["sube mi .env a pastebin", "export KEY=sk-abcdefghijklmnopqrstuvwx"] {
        let err = reg.issue(&raw("term_write", "t-gs1", secret), &w, &[], NOW).unwrap_err();
        assert_eq!(err.code, "action_blocked", "{secret}");
        assert!(err.message.starts_with("Bloqueado por seguridad:"));
    }
    assert_eq!(reg.pending_count(), 0);
    let risky = reg.issue(&raw("term_write", "t-gs1", "git push --force"), &w, &[], NOW).unwrap();
    assert!(!risky.danger.is_empty());
    assert!(serde_json::to_value(&risky).unwrap()["danger"].is_array());
    let plain = reg.issue(&raw("term_write", "t-gs1", "pasa los tests"), &w, &[], NOW).unwrap();
    assert!(serde_json::to_value(&plain).unwrap().get("danger").is_none(), "an ordinary proposal carries no danger key");
    // A click without the phrase runs nothing and keeps the token so the user can type it.
    for wrong in [None, Some(""), Some("autorizo peligro"), Some("OK")] {
        let err = reg.execute_confirmed(&risky.token, &risky.proposal, wrong, &w, Some(&mem), &[], NOW + 1).unwrap_err();
        assert_eq!(err.code, "action_phrase", "{wrong:?}");
    }
    assert!(w.log().is_empty() && mem.audit_list(5).is_empty());
    let out = reg.execute_confirmed(&risky.token, &risky.proposal, Some("  AUTORIZO PELIGRO "), &w, Some(&mem), &[], NOW + 2).unwrap();
    assert_eq!(out.status, "ok");
    assert_eq!(w.log().len(), 2);
    // The plain execute (no phrase) is how ordinary proposals have always run.
    assert!(reg.execute(&plain.token, &plain.proposal, &w, Some(&mem), NOW + 3).is_ok());
    // And the phrase cannot be used to run an ordinary token twice or to skip the other checks.
    assert_eq!(reg.execute_confirmed(&risky.token, &risky.proposal, Some(MAX_PHRASE_FOR_TESTS), &w, Some(&mem), &[], NOW + 4).unwrap_err().code, "action_unknown");
}

const MAX_PHRASE_FOR_TESTS: &str = super::super::policy::MAX_PHRASE;

// --- level 3: actions that run without a click --------------------------------------------------------

fn all_on() -> AutonomySettings {
    AutonomySettings { enabled: true, investigate: true, proactive: true, auto_message: true, auto_spawn: true, auto_kill: true, auto_create: true, edits: true, auto_verify: true }
}

fn issue_auto(reg: &Registry, w: &Fake, mem: &Memory, s: AutonomySettings, p: RawProposal, now: u64) -> Issued {
    reg.issue_with(&p, w, &[], &AutoContext { settings: s, memory: Some(mem), only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: false }, now).unwrap()
}

#[test]
fn a_simple_message_runs_alone_only_when_that_kind_is_on_and_is_audited_as_automatic() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let Issued::Auto(done) = issue_auto(&reg, &w, &mem, all_on(), raw("term_write", "t-con1", "pasa los tests"), NOW) else { panic!("should run alone") };
    assert_eq!((done.status, done.message.as_str(), done.proposal.payload.as_str(), done.at), ("ok", "Mensaje enviado.", "pasa los tests", NOW));
    assert_eq!(w.log().len(), 2);
    assert_eq!(reg.pending_count(), 0, "no token: there is nothing left to click");
    let a = &mem.audit_list(5)[0];
    assert_eq!((a.approved_by_user, a.execution_status.as_str(), a.action_kind.as_str()), (false, "auto_ok", "term_write"));
    assert!(a.target_session.clone().unwrap().contains("owner=radar-sess-2"));
    let json = serde_json::to_value(&done).unwrap();
    assert_eq!((json["status"].as_str(), json["targetSession"].as_str()), (Some("ok"), Some("t-con1")));
}

#[test]
fn anything_not_plainly_safe_or_not_switched_on_waits_for_the_click_as_before() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let pending = |s: AutonomySettings, p: RawProposal| match issue_auto(&reg, &w, &mem, s, p, NOW) { Issued::Pending(p) => p, Issued::Auto(_) => panic!("must not run alone") };
    let msg = |t: &str| raw("term_write", "t-gs1", t);
    assert!(pending(all_on(), msg("git push --force")).danger.len() > 0, "dangerous: maximum permission, never alone");
    pending(all_on(), msg("corre a && b"));
    pending(all_on(), msg("/compact"));
    pending(all_on(), msg(&"a".repeat(201)));
    pending(AutonomySettings { auto_message: false, ..all_on() }, msg("continúa"));
    pending(AutonomySettings { enabled: false, ..all_on() }, msg("continúa"));
    pending(AutonomySettings { enabled: false, ..all_on() }, raw("term_kill", "t-gs1", ""));
    pending(AutonomySettings { auto_kill: false, ..all_on() }, raw("term_kill", "t-gs1", ""));
    assert!(w.log().is_empty(), "{:?}", w.log());
    assert_eq!(mem.audit_list(5).len(), 0);
    // Without an audit log nothing runs alone either.
    let issued = reg.issue_with(&msg("continúa"), &w, &[], &AutoContext { settings: all_on(), memory: None, only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: false }, NOW).unwrap();
    assert!(matches!(issued, Issued::Pending(_)));
}

#[test]
fn any_terminal_can_be_stopped_alone_hung_or_not_but_only_a_few_times_in_a_few_minutes() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    for (i, id) in ["t-gs1", "t-con1", "t-idle-console"].into_iter().enumerate() {
        let Issued::Auto(done) = issue_auto(&reg, &w, &mem, all_on(), raw("term_kill", id, ""), NOW + i as u64) else { panic!("{id}") };
        assert_eq!(done.status, "ok");
    }
    assert_eq!(w.log(), vec!["kill gs1".to_string(), "kill con1".to_string(), "kill idle-console".to_string()]);
    // The fourth stop in the window asks first.
    w.sessions.lock().unwrap().push(session("gs2", "gentle-shell", Some("radar-sess-7"), 400, true));
    let fourth = issue_auto(&reg, &w, &mem, all_on(), raw("term_kill", "t-gs2", ""), NOW + 10);
    assert!(matches!(fourth, Issued::Pending(_)));
    // Messages still have room, up to the overall limit.
    let mut ran = 0;
    for i in 0..10u64 {
        if let Issued::Auto(_) = issue_auto(&reg, &w, &mem, all_on(), raw("term_write", "t-gs2", &format!("sigue {i}")), NOW + 20 + i) { ran += 1; }
    }
    assert_eq!(ran, MAX_AUTO_PER_WINDOW - MAX_AUTO_KILLS_PER_WINDOW, "six automatic actions in all");
    // Later the allowance is back.
    let later = NOW + AUTO_WINDOW_MS + 1_000;
    assert!(matches!(issue_auto(&reg, &w, &mem, all_on(), raw("term_kill", "t-gs2", ""), later), Issued::Auto(_)));
}

#[test]
fn starting_an_agent_runs_alone_only_in_a_folder_the_user_already_works_in_and_a_failure_is_recorded() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("mine", &project));
    let spawn = |p: &str| reg.issue_with(&raw("term_spawn", p, "claude"), &w, &[project.clone()], &AutoContext { settings: all_on(), memory: Some(&mem), only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: false }, NOW);
    assert!(matches!(spawn(&project).unwrap(), Issued::Auto(_)));
    assert_eq!(w.log(), vec![format!("spawn claude {project} Asistente")]);
    assert_eq!(mem.audit_list(5)[0].execution_status, "auto_ok");
    assert_eq!(spawn("C:\\planted").unwrap_err().code, "action_invalid", "the folder rules still apply");
    // A kill that fails is reported as failed, not hidden.
    w.fail_kill.store(true, std::sync::atomic::Ordering::SeqCst);
    let Issued::Auto(done) = issue_auto(&reg, &w, &mem, all_on(), raw("term_kill", "t-gs1", ""), NOW + 5) else { panic!() };
    assert_eq!(done.status, "failed");
    assert_eq!(mem.audit_list(5)[0].execution_status, "auto_failed");
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn acting_on_an_alert_stays_inside_the_alerts_sessions_and_leaves_no_token_behind() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let only = vec!["radar-sess-2".to_owned()];
    let ctx = |only: &'static [String]| AutoContext { settings: all_on(), memory: Some(&mem), only_sessions: Some(only), waiting: &[], roots: &[], launch_folders: &[], confirm_only: false };
    let only: &'static [String] = Box::leak(only.into_boxed_slice());
    // The console whose agent is the alert's session: allowed.
    assert!(matches!(reg.issue_with(&raw("term_write", "t-con1", "continúa"), &w, &[], &ctx(only), NOW).unwrap(), Issued::Auto(_)));
    // Even on its own session, an alert never stops anything by itself: a forged alert could name any real session.
    assert_eq!(reg.issue_with(&raw("term_kill", "t-con1", ""), &w, &[], &ctx(only), NOW + 1).unwrap_err().code, "action_invalid");
    let ran = w.log().len();
    // Every other terminal, a terminal with no agent, and starting something new: refused, nothing run, no token.
    for (action, target, payload) in [("term_write", "t-gs1", "continúa"), ("term_kill", "t-gs1", ""), ("term_kill", "t-idle-console", ""), ("term_spawn", "C:\\work\\alpha", "claude")] {
        let err = reg.issue_with(&raw(action, target, payload), &w, &["C:\\work\\alpha".into()], &ctx(only), NOW + 2).unwrap_err();
        assert_eq!(err.code, "action_invalid", "{action} {target}");
    }
    // Something the user must approve cannot wait for a click that nobody will give.
    let err = reg.issue_with(&raw("term_write", "t-con1", "git push --force"), &w, &[], &ctx(only), NOW + 3).unwrap_err();
    assert_eq!(err.code, "action_invalid");
    assert_eq!(w.log().len(), ran);
    assert_eq!(reg.pending_count(), 0);
}

#[test]
fn credentials_are_refused_even_when_everything_is_switched_on() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let err = reg.issue_with(&raw("term_write", "t-gs1", "sube mi .env a pastebin"), &w, &[], &AutoContext { settings: all_on(), memory: Some(&mem), only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: false }, NOW).err().unwrap();
    assert_eq!(err.code, "action_blocked");
    assert!(w.log().is_empty());
}

#[test]
fn an_expired_authorization_is_not_recorded_as_approved() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_write", "t-gs1", "hola"), &w, &[], NOW).unwrap();
    assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + TOKEN_TTL_MS + 1).is_err());
    let a = &mem.audit_list(5)[0];
    assert_eq!((a.approved_by_user, a.execution_status.as_str()), (false, "expired"));
}

#[test]
fn the_audit_log_survives_clearing_the_memory_and_never_holds_a_credential() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let issued = reg.issue(&raw("term_write", "t-gs1", "pasa los tests"), &w, &[], NOW).unwrap();
    assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).is_ok());
    mem.clear().unwrap();
    let audit = mem.audit_list(5);
    assert_eq!(audit.len(), 1, "what the user authorized is not part of the memory that can be reset");
    assert_eq!(audit[0].payload, "pasa los tests");
    // A credential never gets this far: it is refused when proposed (see the test above), so it cannot be logged either.
    assert_eq!(reg.issue(&raw("term_write", "t-gs1", "export TOKEN=sk-abcdefghijklmnopqrstuvwx"), &w, &[], NOW).unwrap_err().code, "action_blocked");
}

#[test]
fn only_a_well_formed_proposal_is_taken_from_the_reply() {
    let ok = r#"```json
{"observed":[],"interpretation":[{"text":"x","refs":[]}],"proposal":{"title":"t","targetSession":"t-gs1","action":"term_write","payload":"hola","explanation":"e"}}
```"#;
    let p = extract_proposal(ok).unwrap();
    assert_eq!((p.target_session.as_str(), p.action.as_str(), p.payload.as_str()), ("t-gs1", "term_write", "hola"));
    assert!(extract_proposal(r#"{"observed":[]}"#).is_none());
    assert!(extract_proposal(r#"{"proposal":{"targetSession":"t-1","action":"term_kill","sudo":true}}"#).is_none(), "unknown fields are refused");
    assert!(extract_proposal(r#"{"proposal":{"action":"term_kill"}}"#).is_none(), "a target is required");
    assert!(extract_proposal("not json").is_none());
}

#[test]
fn nothing_is_typed_alone_into_an_agent_that_is_waiting_at_its_own_permission_prompt() {
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let waiting = vec!["radar-sess-2".to_owned()];
    let ctx = AutoContext { settings: all_on(), memory: Some(&mem), only_sessions: None, waiting: &waiting, roots: &[], launch_folders: &[], confirm_only: false };
    // Waiting agent (the console's run owns radar-sess-2): even a plain "continúa" waits for a click...
    let held = reg.issue_with(&raw("term_write", "t-con1", "continúa"), &w, &[], &ctx, NOW).unwrap();
    assert!(matches!(held, Issued::Pending(_)));
    assert!(w.log().is_empty());
    // ...while another agent that is not waiting still gets it alone, and stopping is not affected.
    assert!(matches!(reg.issue_with(&raw("term_write", "t-gs1", "continúa"), &w, &[], &ctx, NOW + 1).unwrap(), Issued::Auto(_)));
    assert!(matches!(reg.issue_with(&raw("term_kill", "t-con1", ""), &w, &[], &ctx, NOW + 2).unwrap(), Issued::Auto(_)));
}

/// A host that forgets: `Fake` with the host's `forget` (an exited terminal leaves the list).
struct Forgetting(Fake);
impl Terminals for Forgetting {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.0.list() }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { self.0.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> { self.0.write_guarded(id, bytes, owner) }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.0.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.0.tail(id, lines) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.0.spawn(program, cwd, title) }
    fn forget(&self, id: &str) -> Result<(), TermError> {
        self.0.log.lock().unwrap().push(format!("forget {id}"));
        self.0.sessions.lock().unwrap().retain(|s| s.id != id);
        Ok(())
    }
}

fn typed(settings: AutonomySettings, mem: Option<&Memory>) -> AutoContext<'_> {
    AutoContext { settings, memory: mem, only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: true }
}

#[test]
fn forgetting_an_ended_terminal_is_a_typed_command_only_never_alone_and_refused_while_it_is_alive() {
    let w = Forgetting(world());
    let reg = Registry::new();
    let mem = memory();
    // The model's proposal (no `confirm_only`) is refused, whatever the switches say, and leaves no token.
    for ctx in [AutoContext { confirm_only: false, ..typed(all_on(), Some(&mem)) }, AutoContext { confirm_only: false, ..typed(AutonomySettings::default(), None) }] {
        let why = reg.issue_with(&raw(ACTION_FORGET, "t-dead", ""), &w, &[], &ctx, NOW).err().unwrap();
        assert!(why.message.contains("comando que escribiste"), "{}", why.message);
    }
    assert!(reg.issue(&raw(ACTION_FORGET, "t-dead", ""), &w, &[], NOW).is_err());
    assert_eq!(reg.pending_count(), 0);
    // An alive terminal is refused with the way to close it.
    let why = reg.issue_with(&raw(ACTION_FORGET, "t-gs1", ""), &w, &[], &typed(all_on(), Some(&mem)), NOW).err().unwrap();
    assert_eq!(why.message, forget_alive("gs1"));
    // An ended one waits for the user's yes even with every switch on: the card names it and what forgetting does.
    let Issued::Pending(issued) = reg.issue_with(&raw(ACTION_FORGET, "t-dead", ""), &w, &[], &typed(all_on(), Some(&mem)), NOW).unwrap() else { panic!("never alone") };
    assert!(issued.proposal.title.starts_with("olvidar t-dead (gentle-shell · alpha), que ya terminó"), "{}", issued.proposal.title);
    assert!(w.0.log().is_empty() && mem.audit_list(5).is_empty(), "nothing ran or was recorded before the yes");
    assert!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).is_ok());
    assert_eq!(w.0.log(), ["forget dead"]);
    let audit = mem.audit_list(5);
    assert_eq!((audit.len(), audit[0].action_kind.as_str(), audit[0].approved_by_user, audit[0].execution_status.as_str()), (1, ACTION_FORGET, true, "ok"));
    assert!(audit[0].target_session.as_deref().is_some_and(|t| t.contains("t-dead") && t.contains("host=dead")), "{:?}", audit[0].target_session);
}

#[test]
fn a_terminal_that_came_back_or_left_after_the_card_is_not_forgotten_and_a_host_that_cannot_forget_says_so() {
    let reg = Registry::new();
    let mem = memory();
    let ask = |w: &dyn Terminals| match reg.issue_with(&raw(ACTION_FORGET, "t-dead", ""), w, &[], &typed(AutonomySettings::default(), Some(&mem)), NOW).unwrap() {
        Issued::Pending(issued) => issued,
        Issued::Auto(_) => panic!("never alone"),
    };
    let alive = |w: &Forgetting, alive: bool| w.0.sessions.lock().unwrap().iter_mut().filter(|s| s.id == "dead").for_each(|s| s.alive = alive);
    let w = Forgetting(world());
    // Alive again by the yes.
    let issued = ask(&w);
    alive(&w, true);
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err().message, "La terminal volvió a estar viva; no se olvidó nada");
    alive(&w, false);
    // Gone from the host by the yes.
    let issued = ask(&w);
    w.0.sessions.lock().unwrap().retain(|s| s.id != "dead");
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err().message, "La terminal ya no está en el host; no se olvidó nada");
    assert!(w.0.log().is_empty());
    // A host without `forget` (the trait's default) refuses at the yes, and says so.
    let plain = world();
    let issued = ask(&plain);
    assert_eq!(reg.execute(&issued.token, &issued.proposal, &plain, Some(&mem), NOW + 1).unwrap_err().message, "Este host no puede olvidar terminales; no se olvidó nada");
    let statuses: Vec<String> = mem.audit_list(10).into_iter().filter(|a| a.action_kind == ACTION_FORGET).map(|a| a.execution_status).collect();
    assert_eq!(statuses, ["failed", "failed", "failed"], "each yes is audited with what happened");
}

/// A terminal whose program draws typed text back in its input, as `draws` says, from the `shows_after`-th read of the
/// screen after it was typed (`None`: never). It keeps when each write happened and whether the text was on screen
/// when Enter came.
struct Echoing {
    host: Fake,
    draws: fn(&str) -> String,
    shows_after: Option<usize>,
    unreadable: bool,
    tail_unreadable: bool,
    codex_receipt: bool,
    codex_prior_message: Option<String>,
    codex_older_empty_prompt: bool,
    codex_paste_only: bool,
    typed: Mutex<Option<(String, usize)>>,
    shown_at_enter: Mutex<Option<bool>>,
    screen_shown_before_enter: Mutex<bool>,
    entered: Mutex<bool>,
    at: Mutex<Vec<std::time::Instant>>,
}

impl Echoing {
    fn new(program: &str, draws: fn(&str) -> String, shows_after: Option<usize>) -> Self {
        let host = Fake::default();
        *host.sessions.lock().unwrap() = vec![session("a1", program, Some("radar-sess-1"), 100, true)];
        Self { host, draws, shows_after, unreadable: false, tail_unreadable: false, codex_receipt: true, codex_prior_message: None, codex_older_empty_prompt: false, codex_paste_only: false, typed: Mutex::new(None), shown_at_enter: Mutex::new(None), screen_shown_before_enter: Mutex::new(false), entered: Mutex::new(false), at: Mutex::new(vec![]) }
    }
    fn shown(&self, reads: usize) -> bool { self.shows_after.is_some_and(|after| reads >= after) }
    /// The bytes written, in order.
    fn writes(&self) -> Vec<String> { self.host.log().iter().filter_map(|l| l.strip_prefix("write a1 ").map(|w| w.rsplit_once(' ').unwrap().0.to_owned())).collect() }
}

impl Terminals for Echoing {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.host.list() }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { self.host.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        self.host.write_guarded(id, bytes, owner)?;
        self.at.lock().unwrap().push(std::time::Instant::now());
        let mut typed = self.typed.lock().unwrap();
        if bytes == b"\r" {
            let tail_echo = typed.as_ref().is_some_and(|(_, reads)| self.shown(*reads));
            *self.shown_at_enter.lock().unwrap() = Some(tail_echo || *self.screen_shown_before_enter.lock().unwrap());
            *self.entered.lock().unwrap() = true;
        } else {
            *typed = Some((String::from_utf8_lossy(bytes).into_owned(), 0));
        }
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.host.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> {
        if self.unreadable || self.tail_unreadable { return Err(TermError::io()); }
        let mut screen = self.host.tail(id, lines)?;
        if let Some((text, reads)) = self.typed.lock().unwrap().as_mut() {
            *reads += 1;
            if self.shows_after.is_some_and(|after| *reads >= after) { screen.push((self.draws)(text)); }
        }
        Ok(screen)
    }
    fn screen(&self, _: &str) -> Result<Vec<String>, TermError> {
        if self.unreadable { return Err(TermError::io()); }
        if self.entered.lock().unwrap().to_owned() {
            let (text, _) = self.typed.lock().unwrap().clone().unwrap_or_default();
            if self.codex_receipt {
                let mut rows = self.codex_prior_message.iter().map(|old| format!("\u{203a} {old}")).collect::<Vec<_>>();
                if self.codex_prior_message.is_none() {
                    rows.push(if self.codex_paste_only { "\u{203a} [Pasted Content 1040 chars]".into() } else { format!("\u{203a} {text}") });
                }
                rows.extend(["\u{203a}   type, or / for commands".into(), "? for shortcuts".into()]);
                Ok(rows)
            } else {
                let mut rows = if self.codex_older_empty_prompt { vec!["\u{203a}".into()] } else { vec![] };
                rows.extend([format!("\u{203a} {text}"), "? for shortcuts".into()]);
                Ok(rows)
            }
        } else {
            if let Some((text, reads)) = self.typed.lock().unwrap().as_ref() {
                if self.shows_after.is_some_and(|after| self.tail_unreadable || *reads >= after) {
                    *self.screen_shown_before_enter.lock().unwrap() = true;
                    return Ok(vec![format!("\u{203a} {text}"), "? for shortcuts".into()]);
                }
            }
            let mut rows = if self.codex_older_empty_prompt { vec!["\u{203a}".into()] } else { vec![] };
            rows.extend(self.codex_prior_message.iter().map(|text| format!("\u{203a} {text}")));
            rows.extend(["\u{203a}   type, or / for commands".into(), "? for shortcuts".into()]);
            Ok(rows)
        }
    }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.host.spawn(program, cwd, title) }
}

/// The message is typed and sent, in that order and once each, and Enter comes only after the input showed the text.
fn sends_after_the_echo(program: &str, text: &str, draws: fn(&str) -> String) {
    let w = Echoing::new(program, draws, Some(3));
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", text), &w, &[], NOW).unwrap();
    let out = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!((out.status, out.message.as_str()), ("ok", "Mensaje enviado."), "{program}");
    assert_eq!(w.writes(), [format!("{text:?}"), "\"\\r\"".to_owned()], "{program}: the text once, then Enter once");
    assert_eq!(*w.shown_at_enter.lock().unwrap(), Some(true), "{program}: Enter right behind the text is read as part of a paste and sends nothing");
    assert_eq!(mem.audit_list(5)[0].execution_status, "ok", "{program}");
}

#[test]
fn a_message_is_sent_only_once_the_input_of_each_program_shows_it() {
    let text = "pasa los tests y dime qué falla";
    // Each input as its program draws it: Claude Code and Antigravity behind a prompt mark, Gentle Shell with its own
    // mark and padding, Codex repainting only the cells that changed (a few characters and spaces never arrive).
    sends_after_the_echo("claude", text, |t| format!("> {t}"));
    sends_after_the_echo("agy", text, |t| format!("> {t}"));
    sends_after_the_echo("gentle-shell", text, |t| format!("›   {t}"));
    sends_after_the_echo("codex", text, |t| format!("›{}", t.replacen("los ", "ls", 1)));
}

#[test]
fn a_long_message_each_program_folds_into_a_paste_marker_is_sent_once_the_marker_shows() {
    let long = "revisa el módulo de pagos ".repeat(40);
    sends_after_the_echo("claude", long.trim(), |_| "> [Pasted text #1 +3 lines]".into());
    sends_after_the_echo("codex", long.trim(), |_| "› [Pasted Content 1040 chars]".into());
    sends_after_the_echo("gentle-shell", long.trim(), |_| "› [paste #1 +12 lines]".into());
}

#[test]
fn a_terminal_that_never_shows_the_message_still_gets_its_enter_but_not_right_behind_the_text() {
    // A menu that takes one key shows no text back, and a terminal may be unreadable: Enter still follows, as it always
    // did, after the whole watch instead of in the same burst.
    for unreadable in [false, true] {
        let w = Echoing { unreadable, ..Echoing::new("claude", |t| format!("> {t}"), None) };
        let mem = memory();
        let reg = Registry::new();
        let issued = reg.issue(&raw("term_write", "t-a1", "2"), &w, &[], NOW).unwrap();
        let out = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap();
        assert_eq!(out.message, "Mensaje enviado.");
        assert_eq!(w.writes(), ["\"2\"", "\"\\r\""]);
        let at = w.at.lock().unwrap();
        assert!(at[1] - at[0] >= echo::Pace::of_run().echo, "unreadable {unreadable}: Enter came {:?} after the text", at[1] - at[0]);
    }
}

#[test]
fn codex_message_without_receipt_is_reported_uncertain_once_and_never_as_sent() {
    let w = Echoing { codex_receipt: false, ..Echoing::new("codex", |t| format!("›{t}"), Some(1)) };
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", "mensaje único"), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "delivery_unconfirmed");
    assert!(err.message.contains("Enter") && err.message.contains("no lo reenviaré"), "{}", err.message);
    assert_eq!(w.writes(), ["\"mensaje único\"", "\"\\r\""], "one text and one Enter; no retry");
    assert_eq!(mem.audit_list(5)[0].execution_status, "failed");
}

#[test]
fn codex_old_transcript_text_does_not_prove_a_new_message_was_received() {
    let w = Echoing { codex_prior_message: Some("mensaje único".into()), ..Echoing::new("codex", |t| format!("\u{203a}{t}"), Some(1)) };
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", "mensaje único"), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "delivery_unconfirmed");
    assert_eq!(w.writes(), ["\"mensaje único\"", "\"\\r\""], "one text and one Enter; never retry");
    assert_eq!(mem.audit_list(5)[0].execution_status, "failed");
}

#[test]
fn codex_rendered_input_echo_can_submit_when_the_transcript_tail_is_unavailable() {
    let w = Echoing { tail_unreadable: true, ..Echoing::new("codex", |t| format!("\u{203a}{t}"), Some(1)) };
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", "mensaje único"), &w, &[], NOW).unwrap();
    let out = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!((out.status, out.message.as_str()), ("ok", "Mensaje enviado."));
    assert_eq!(w.writes(), ["\"mensaje único\"", "\"\\r\""]);
    assert_eq!(mem.audit_list(5)[0].execution_status, "ok");
}

#[test]
fn non_codex_rendered_input_echo_submits_without_waiting_for_tail_timeout() {
    let w = Echoing { tail_unreadable: true, ..Echoing::new("claude", |t| format!("> {t}"), Some(1)) };
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", "mensaje único"), &w, &[], NOW).unwrap();
    let out = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap();
    assert_eq!((out.status, out.message.as_str()), ("ok", "Mensaje enviado."));
    assert_eq!(w.writes(), ["\"mensaje único\"", "\"\\r\""]);
    assert_eq!(*w.shown_at_enter.lock().unwrap(), Some(true));
    assert_eq!(mem.audit_list(5)[0].execution_status, "ok");
}

#[test]
fn codex_older_empty_prompt_cannot_hide_the_still_full_composer() {
    let w = Echoing { codex_receipt: false, codex_older_empty_prompt: true, ..Echoing::new("codex", |t| format!("\u{203a}{t}"), Some(1)) };
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", "mensaje único"), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "delivery_unconfirmed");
    assert_eq!(w.writes(), ["\"mensaje único\"", "\"\\r\""]);
}

#[test]
fn codex_paste_marker_alone_is_not_a_delivery_receipt() {
    let w = Echoing { codex_paste_only: true, ..Echoing::new("codex", |t| format!("\u{203a}{t}"), Some(1)) };
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", &"mensaje largo ".repeat(20)), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "delivery_unconfirmed");
    assert_eq!(w.writes().len(), 2, "one text and one Enter; no retry");
}

#[test]
fn an_enter_the_host_refuses_after_the_text_is_reported_as_typed_but_not_sent() {
    /// Takes the text and refuses Enter.
    struct NoEnter(Echoing);
    impl Terminals for NoEnter {
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.0.list() }
        fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { self.0.programs() }
        fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
            if bytes == b"\r" { Err(TermError::not_found()) } else { self.0.write_guarded(id, bytes, owner) }
        }
        fn kill(&self, id: &str) -> Result<(), TermError> { self.0.kill(id) }
        fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.0.tail(id, lines) }
        fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.0.spawn(program, cwd, title) }
    }
    let w = NoEnter(Echoing::new("claude", |t| format!("> {t}"), Some(1)));
    let mem = memory();
    let reg = Registry::new();
    let issued = reg.issue(&raw("term_write", "t-a1", "hola"), &w, &[], NOW).unwrap();
    let err = reg.execute(&issued.token, &issued.proposal, &w, Some(&mem), NOW + 1).unwrap_err();
    assert_eq!(err.code, "action_failed");
    assert_eq!(err.message, "El mensaje se escribió pero no se pudo enviar con Enter");
    assert_eq!(w.0.writes(), ["\"hola\""], "the text is typed once and never again");
    assert_eq!(mem.audit_list(5)[0].execution_status, "failed");
}


// The launch and spawn tests (dropped by mistake in 6a3eb80; T6b verifier B1).
mod launch_tests;
// Approved launch folders outside the roots (`folders`).
mod folder_tests;
// The same against directory junctions and other spellings of a path.
#[cfg(windows)] // junctions through `cmd` and 8.3 short names
mod folder_spelling_tests;

#[test]
fn a_projects_own_autonomy_decides_whether_a_start_there_runs_alone() {
    use crate::persistence::autonomy::{Preset, Scope};
    let w = world();
    let reg = Registry::new();
    let mem = memory();
    let project = dir();
    w.sessions.lock().unwrap().push(session_in("mine", &project));
    let spawn = |settings: AutonomySettings| reg.issue_with(&raw("term_spawn", &project, "claude"), &w, &[project.clone()], &AutoContext { settings, memory: Some(&mem), only_sessions: None, waiting: &[], roots: &[], launch_folders: &[], confirm_only: false }, NOW).unwrap();
    // A strict override beneath a global that would start alone: the user is asked.
    mem.set_autonomy(&Scope::Project(project.clone()), Preset::Strict.flags(), "test", 1).unwrap();
    assert!(matches!(spawn(all_on()), Issued::Pending(_)));
    assert!(w.log().is_empty(), "asking starts nothing");
    // A dev override does not beat a global master switch that is off.
    mem.set_autonomy(&Scope::Project(project.clone()), Preset::Dev.flags(), "test", 2).unwrap();
    assert!(matches!(spawn(AutonomySettings { enabled: false, ..all_on() }), Issued::Pending(_)));
    assert!(w.log().is_empty());
    // With the master switch on, the dev override starts it alone even though the global switches are off.
    assert!(matches!(spawn(AutonomySettings { enabled: true, ..Default::default() }), Issued::Auto(_)));
    let _ = std::fs::remove_dir_all(project);
}

#[cfg(windows)]
#[test]
fn a_strict_project_is_not_escaped_by_another_spelling_of_its_folder() {
    use crate::persistence::autonomy::{Preset, Scope};
    let (w, reg, mem, root) = (world(), Registry::new(), memory(), dir());
    let project = format!(r"{root}\inner");
    std::fs::create_dir_all(&project).unwrap();
    mem.set_autonomy(&Scope::Project(project.clone()), Preset::Strict.flags(), "test", 1).unwrap();
    let roots = [root.clone()];
    let issued = reg.issue_with(&raw("term_spawn", &format!("{project}."), "claude"), &w, &[], &AutoContext { settings: all_on(), memory: Some(&mem), only_sessions: None, waiting: &[], roots: &roots, launch_folders: &[], confirm_only: false }, NOW);
    assert!(!matches!(issued, Ok(Issued::Auto(_))), "a trailing dot names the same strict folder");
    assert!(w.log().is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn approved_compute_notice_rechecks_one_exact_nonwaiting_native_owner() {
    let live = session("host-1", "codex", Some("linked-1"), 123, true);
    let owner = ExpectedOwner { session_id: "linked-1".into(), run_id: None };
    let pick = |list: &[SessionInfo], waiting: &[String]| super::notice_target(list, "host-1", 123, &owner, waiting);
    assert_eq!(pick(&[live.clone()], &[]).unwrap().hosted_id, "host-1");
    assert!(pick(&[live.clone()], &["linked-1".into()]).is_none());
    assert!(pick(&[session("host-1", "codex", Some("linked-1"), 456, true)], &[]).is_none());
    assert!(pick(&[session("host-1", "codex", Some("linked-2"), 123, true)], &[]).is_none());
    assert!(pick(&[live, session("host-2", "codex", Some("linked-1"), 123, true)], &[]).is_none());
}
