use crate::aether::edit::checkpoint::CheckpointStore;
use crate::aether::stages::Stage;
use crate::aether::workspace::SystemRunner;
use crate::aether::{Aether, AetherEvent, ConsoleMessage, PartKind};
use crate::assistant::actions::Terminals;
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Seq {
    replies: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
}

impl Provider for Seq {
    fn name(&self) -> &'static str {
        "agy"
    }
    fn model(&self) -> String {
        "seq".into()
    }
    fn readiness(&self) -> Result<(), String> {
        Ok(())
    }
    fn run(
        &self,
        prompt: &str,
        _: &AtomicBool,
        _: &Limits,
    ) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 {
            q.pop_front().unwrap()
        } else {
            q.front().cloned().unwrap_or_default()
        };
        Ok(ProviderReply {
            response: r,
            model: "seq".into(),
            usage: None,
        })
    }
}

#[derive(Default)]
struct FakeHost {
    sessions: Mutex<Vec<SessionInfo>>,
    task_log: Mutex<Vec<Vec<u8>>>,
    record_mission: AtomicBool,
}

impl Terminals for FakeHost {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(self.sessions.lock().unwrap().clone())
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok([("claude", "Claude Code"), ("opencode", "OpenCode")].into_iter().map(|(id, label)| ProgramInfo {
            id: id.into(), label: label.into(), available: true, can_resume: true,
        }).collect())
    }
    fn write_guarded(&self, _: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        self.task_log.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), TermError> {
        Ok(())
    }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> {
        let log = self.task_log.lock().unwrap();
        Ok(match log.last() {
            Some(last) if last == b"\r" => vec!["Working on the mission".into()],
            Some(last) => vec![format!("> {}", String::from_utf8_lossy(last))],
            None => vec!["ready".into()],
        })
    }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        if self.record_mission.load(std::sync::atomic::Ordering::SeqCst) {
            self.sessions.lock().unwrap().push(SessionInfo { id: "n".into(), program: program.into(), title: "mission".into(),
                cwd: cwd.into(), linked_session_id: Some("mission-agent".into()), started_ms: 1, alive: true, exit_code: None,
                idle_ms: Some(5000), agents: vec![] });
        }
        Ok("n".into())
    }
}

struct EditRig {
    aether: Arc<Aether>,
    seq: Arc<Seq>,
    host: Arc<FakeHost>,
    memory: Arc<Memory>,
    events: Arc<Mutex<Vec<AetherEvent>>>,
    /// The events Radar observed, as the agents' hooks report them.
    store: Arc<EventStore>,
    root: PathBuf,
    repo: PathBuf,
}

impl EditRig {
    fn prompts(&self) -> Vec<String> {
        self.seq.prompts.lock().unwrap().clone()
    }

    fn clear_events(&self) {
        self.events.lock().unwrap().clear();
    }

    fn confirms(&self) -> Vec<AetherEvent> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, AetherEvent::Confirm { .. }))
            .cloned()
            .collect()
    }
}

impl Drop for EditRig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git command");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn setup_rig(replies: &[&str], edits_on: bool) -> EditRig {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("aether-edit-it-{}", uuid::Uuid::new_v4()));
    let repo = root.join("repo");
    let ckpt_dir = root.join("checkpoints");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&ckpt_dir).unwrap();

    run_git(&repo, &["init"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);
    std::fs::write(repo.join("src_a.rs"), "fn alpha() {\n    let x = 1;\n    let y = 2;\n}\n").unwrap();
    std::fs::write(repo.join("src_b.rs"), "fn beta() {\n    let z = 3;\n}\n").unwrap();
    std::fs::write(repo.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    std::fs::write(repo.join("build.rs"), "fn main() {}\n").unwrap();
    std::fs::write(repo.join("CLAUDE.md"), "# rules\n").unwrap();
    std::fs::write(repo.join(".env"), "SECRET=123\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    rig_for_repo(root, repo, ckpt_dir, replies, edits_on)
}

fn rig_for_repo(root: PathBuf, repo: PathBuf, ckpt_dir: PathBuf, replies: &[&str], edits_on: bool) -> EditRig {
    rig_with_runner(root, repo, ckpt_dir, replies, edits_on, Arc::new(SystemRunner))
}

fn rig_with_runner(root: PathBuf, repo: PathBuf, ckpt_dir: PathBuf, replies: &[&str], edits_on: bool, runner: Arc<dyn crate::aether::workspace::Runner>) -> EditRig {
    let repo_str = repo.to_string_lossy().into_owned();
    let store = Arc::new(EventStore::new(100));
    let mut ev = AgentEvent::new(Agent::Claude, "radar-1", crate::collector::now_ms(), Kind::Prompt);
    ev.project = Some(repo_str.clone());
    store.push(ev);

    let seq = Arc::new(Seq {
        replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()),
        prompts: Mutex::new(Vec::new()),
    });
    let assistant = Arc::new(Assistant::new(store.clone(), seq.clone(), None, Limits::default()));
    let host = Arc::new(FakeHost::default());
    assistant.set_terminals(host.clone());

    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let mut settings = AutonomySettings::default();
    settings.enabled = edits_on;
    settings.edits = edits_on;
    memory.set_settings(&settings, 1).unwrap();
    assistant.set_memory(memory.clone());

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(
        assistant,
        monitor,
        Arc::new(move |e: &AetherEvent| sink.lock().unwrap().push(e.clone())),
        runner,
        Duration::from_secs(60),
    )
    .with_checkpoints(CheckpointStore::new(ckpt_dir));
    aether.bind_conversation("tui");
    aether.snapshot.refresh();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while aether.snapshot.get().host_observed.is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }

    EditRig {
        aether,
        seq,
        host,
        memory,
        events,
        store,
        root,
        repo,
    }
}

#[test]
fn autonomy_uses_the_resolved_turn_target_only_when_no_session_is_selected() {
    let rig = setup_rig(&[r#"{"say":"ok"}"#], true);
    rig.aether.say(&format!("revisa el código de {}", rig.repo.display())).unwrap();
    let first = &rig.prompts()[0];
    assert!(first.contains("\"state\":\"resolved\"") && first.contains("Autonomy: in-place allowed"));
    let status = rig.aether.autonomy_status_line(None, &[]).unwrap();
    assert!(status.contains("T1 · micro in-place") && status.contains("repo"), "{status}");

    // A selection that disappeared must not silently use the other project's permissions.
    rig.aether.say_scoped("¿y ahora?", false, Some("missing-session")).unwrap();
    let selected = rig.prompts().pop().unwrap();
    assert!(selected.contains("Autonomy: read-only") && selected.contains("select a project"));
    rig.aether.new_conversation().unwrap();
    let fresh = rig.aether.autonomy_status_line(None, &[]).unwrap();
    assert!(fresh.contains("proyecto: ninguno") && fresh.contains("vincula un proyecto"), "{fresh}");
}

#[test]
fn autonomy_checks_an_implicit_target_and_does_not_reuse_it_for_an_ambiguous_turn() {
    let rig = setup_rig(&[r#"{"say":"ok"}"#], true);
    rig.aether.say("revisa el código").unwrap();
    assert!(rig.prompts()[0].contains("Autonomy: in-place allowed"));
    let other = rig.root.join("other");
    std::fs::create_dir(&other).unwrap();
    let mut event = AgentEvent::new(Agent::Claude, "radar-2", crate::collector::now_ms(), Kind::Prompt);
    event.project = Some(other.to_string_lossy().into_owned());
    rig.store.push(event);
    rig.aether.say("revisa el código").unwrap();
    let next = rig.prompts().pop().unwrap();
    assert!(next.contains("\"state\":\"ambiguous\"") && next.contains("Autonomy: read-only"));
    assert!(next.contains("select a project") && !next.contains("Autonomy: in-place allowed"));
}

#[test]
fn s4_status_reports_latest_checkpoint_for_the_selected_project() {
    let rig = setup_rig(&[], true);
    let rx = rig.aether.console_events();
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 9;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"listo"}"#.to_owned()]);
    rig.aether.say("edita").unwrap();
    rig.aether.say("sí").unwrap();
    assert!(rx.try_iter().any(|message| matches!(message, crate::aether::ConsoleMessage::Event(event)
        if matches!(&event.event, AetherEvent::Tool { tool, ok: true, .. } if tool == "aether_edit")
        && event.duration_ms.is_some() && event.argument.as_deref() == Some("src_a.rs"))));
    let id = rig.memory.conversation_last_user_turn_id("tui").unwrap().unwrap();
    let line = rig.aether.autonomy_status_line(Some("radar-1"), &[]).unwrap();
    assert!(line.contains("src_a.rs (2)"), "{line}");
    assert!(line.contains(&format!("último checkpoint: turno {id}")), "{line}");
    let terminal = SessionInfo { id: "shell-a".into(), program: "shell".into(), title: "shell".into(),
        cwd: rig.root.to_string_lossy().into(), linked_session_id: Some("radar-1".into()), started_ms: 1,
        alive: true, exit_code: None, idle_ms: None, agents: vec![] };
    assert_eq!(rig.aether.autonomy_status_line(Some("radar-1"), &[terminal]).as_deref(), Some(line.as_str()));
    // With nothing selected it speaks of the project the question was bound to, and of none in another conversation.
    assert_eq!(rig.aether.autonomy_status_line(None, &[]).as_deref(), Some(line.as_str()));
    rig.aether.new_conversation().unwrap();
    assert!(!rig.aether.autonomy_status_line(None, &[]).unwrap().contains(&format!("turno {id}")));
    rig.aether.set_edits_enabled(false).unwrap();
    assert_eq!(rig.aether.autonomy_status_line(Some("radar-1"), &[]), None);
}

#[test]
fn s4_pending_diff_reads_real_checkpoint_and_refuses_external_change() {
    let rig = setup_rig(&[], true);
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 9;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"listo"}"#.to_owned()]);
    rig.aether.say("edita").unwrap();
    rig.aether.say("sí").unwrap();
    let diff = rig.aether.pending_console_diff("radar-1", &[]).unwrap().unwrap();
    assert!(diff.contains("-    let x = 1;") && diff.contains("+    let x = 9;"), "{diff}");
    run_git(&rig.repo, &["add", "src_a.rs"]);
    assert!(rig.aether.autonomy_status_line(Some("radar-1"), &[]).unwrap().contains("src_a.rs (2)"));
    assert_eq!(rig.aether.pending_console_diff("radar-1", &[]).unwrap().as_deref(), Some(diff.as_str()));
    let store = rig.aether.checkpoint_store().unwrap();
    assert!(store.delegation_checkpoint(&SystemRunner, "tui", &rig.repo.canonicalize().unwrap(), false).is_err());
    let path = rig.repo.join("src_a.rs");
    std::fs::write(&path, "externally modified\n").unwrap();
    assert!(rig.aether.pending_console_diff("radar-1", &[]).unwrap_err().contains("changed_since_proposal"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "externally modified\n");
}

#[test]
fn s4_diff_ignores_manual_changes_to_previously_committed_aether_file() {
    let rig = setup_rig(&[], true);
    let edit = |path, old, new| {
        let call = edit_call_json(&rig.repo, path, old, new);
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"listo"}"#.to_owned()]);
        rig.aether.say("edita").unwrap();
        rig.aether.say("sí").unwrap();
    };
    edit("src_a.rs", "let x = 1;", "let x = 9;");
    run_git(&rig.repo, &["add", "src_a.rs"]);
    run_git(&rig.repo, &["commit", "-m", "keep first edit"]);
    let manual = b"// manual change after commit\n";
    let path_a = rig.repo.join("src_a.rs");
    std::fs::write(&path_a, manual).unwrap();
    edit("src_b.rs", "let z = 3;", "let z = 8;");
    let status = rig.aether.autonomy_status_line(Some("radar-1"), &[]).unwrap();
    assert!(status.contains("pendientes: src_b.rs (2)") && !status.contains("src_a.rs"), "{status}");
    let result = rig.aether.pending_console_diff("radar-1", &[]);
    assert_eq!(std::fs::read(path_a).unwrap(), manual);
    let diff = result.unwrap().unwrap();
    assert!(diff.contains("--- a/src_b.rs") && diff.contains("-    let z = 3;") && diff.contains("+    let z = 8;"), "{diff}");
    assert!(!diff.contains("src_a.rs") && !diff.contains("manual change"), "{diff}");
}

#[test]
fn s4_tools_records_predispatch_refusals_without_calling_the_host_action() {
    for edits in [false, true] {
        for plan in [false, true] {
            let rig = setup_rig(&[r#"{"calls":[{"tool":"message_agent","args":{"target":"t-demo","instruction":{}}}]}"#, r#"{"say":"listo"}"#], edits);
            rig.aether.restrict_fixture(plan);
            rig.aether.say("envía una instrucción").unwrap();
            let expected = if plan { crate::aether::READ_ONLY_REFUSAL } else { "Falta el objetivo concreto de instruction." };
            assert!(rig.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Tool {tool, ok: false, summary} if tool == "message_agent" && summary == expected)));
            assert!(rig.host.task_log.lock().unwrap().is_empty());
            let rows = rig.aether.current_turn_tools().unwrap();
            if edits {
                assert_eq!(rows.iter().map(|row| (row.tool.as_str(), row.ok, row.detail.as_str())).collect::<Vec<_>>(), [("message_agent", false, "")]);
            } else { assert!(rows.is_empty()); }
        }
    }
}

/// 2026-12-19: refused `start_agent` rows only said «falló», so a refusal could not be told from an error.
#[test]
fn a_refused_start_agent_is_recorded_with_the_kind_of_refusal() {
    let rig = setup_rig(&[r#"{"calls":[{"tool":"start_agent","args":{"program":"claude","folder":"demo","task":"revisa el README"}}]}"#, r#"{"say":"listo"}"#], true);
    rig.aether.restrict_fixture(true);
    rig.aether.say("inicia un agente de Claude en demo para revisar el README").unwrap();
    assert!(rig.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Tool {tool, ok: false, summary} if tool == "start_agent" && summary == crate::aether::READ_ONLY_REFUSAL)));
    assert!(rig.host.task_log.lock().unwrap().is_empty(), "nothing was started");
    let rows = rig.aether.current_turn_tools().unwrap();
    assert_eq!(rows.iter().map(|row| (row.tool.as_str(), row.ok, row.summary.as_str(), row.detail.as_str())).collect::<Vec<_>>(),
        [("start_agent", false, "falló", "Servicio de solo lectura")]);
}

#[test]
fn s4_tools_records_ordinary_calls_once_and_only_for_the_current_turn() {
    for edits in [true, false] {
        let rig = setup_rig(&[r#"{"calls":[{"tool":"list_workspaces","args":{}},{"tool":"list_projects","args":{"invalid":true}}]}"#, r#"{"say":"listo"}"#], edits);
        rig.aether.say("consulta").unwrap();
        let tools = rig.aether.current_turn_tools().unwrap();
        let shown: Vec<_> = tools.iter().map(|row| (row.tool.as_str(), row.ok, row.detail.as_str())).collect();
        if edits { assert_eq!(shown, [("list_workspaces", true, ""), ("list_projects", false, "")]); }
        else { assert!(shown.is_empty()); }
        rig.aether.say("sigue").unwrap();
        assert!(rig.aether.current_turn_tools().unwrap().is_empty());
    }
}

#[cfg(windows)]
#[test]
fn s4_real_verification_reports_console_facts_without_saving_output() {
    use crate::aether::ConsoleMessage;
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    std::fs::write(rig.repo.join("probe.test.mjs"), "console.log('SYNTHETIC CONSOLE BODY');\n").unwrap();
    let rx = rig.aether.console_events();
    let call = run_call_json(&rig.repo, "node --test probe.test.mjs");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("corre el check").unwrap();
    rig.aether.say("sí").unwrap();
    let messages: Vec<_> = rx.try_iter().collect();
    let (header, body, truncated) = messages.iter().find_map(|message| match message {
        ConsoleMessage::Check { header, body, truncated } => Some((header, body, *truncated)),
        _ => None,
    }).expect("runtime verification block");
    assert!(header.starts_with("node --test probe.test.mjs · cwd: "), "{header}");
    assert!(header.contains(&rig.repo.to_string_lossy().to_string()), "{header}");
    let duration = header.split_once(" · salida: 0 · ").unwrap().1.strip_suffix(" ms").unwrap().parse::<u128>().unwrap();
    assert!(body.contains("SYNTHETIC CONSOLE BODY") && !truncated, "{body}");
    assert!(messages.iter().any(|message| matches!(message, ConsoleMessage::Event(event)
        if matches!(&event.event, AetherEvent::Tool { tool, ok: true, .. } if tool == "aether_run")
        && event.duration_ms == Some(duration) && event.argument.as_deref() == Some("node --test"))));
    let history = rig.aether.history();
    assert!(history.iter().any(|turn| turn.text.contains("verificado: node --test probe.test.mjs")));
    assert!(history.iter().all(|turn| !turn.text.contains("SYNTHETIC CONSOLE BODY")));
}

#[test]
fn autonomy_live_digest_records_only_bounded_metadata_for_later_turns() {
    for edits in [true, false] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests")
            .join(uuid::Uuid::new_v4().to_string());
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join("sample.rs"), "SYNTHETIC_READ_BODY").unwrap();
        let call = serde_json::json!({"calls":[
            {"tool":"read_file","args":{"folder":repo,"path":"sample.rs"}},
            {"tool":"read_file","args":{"folder":repo,"path":".env"}}
        ]}).to_string();
        let rig = rig_for_repo(root.clone(), repo, root.join("checkpoints"), &[&call, r#"{"say":"listo"}"#], edits);
        assert_eq!(rig.aether.say("revisa los archivos").unwrap().reply.lines().next(), Some("listo"));
        let first = rig.prompts();
        assert_eq!(first.len(), 2);
        assert!(first[1].contains("SYNTHETIC_READ_BODY"));
        assert!(first.iter().all(|p| !p.contains("<turn_tool_digest>")));
        assert_eq!(rig.aether.say("continúa con el contexto anterior").unwrap().reply.lines().next(), Some("listo"));
        let prompts = rig.prompts();
        let next = &prompts[2];
        let rows = rig.memory.recent_turn_tools("tui", 64).unwrap();
        if edits {
            assert_eq!(rows.len(), 2);
            assert_eq!((rows[0].ok, rows[0].detail.as_str()), (true, "sample.rs"));
            // A protected name keeps the cause only: never the name it asked for.
            assert_eq!((rows[1].ok, rows[1].detail.as_str()), (false, "Ruta protegida o no válida"));
            let digest = next.split_once("<turn_tool_digest>").unwrap().1.split_once("</turn_tool_digest>").unwrap().0;
            assert!(digest.contains("untrusted"));
            assert!(digest.contains("sample.rs") && digest.contains("falló"));
            assert!(!digest.contains("SYNTHETIC_READ_BODY") && !digest.contains(".env"));
            assert!(digest.len() <= crate::aether::context::TOOL_RESULT_BYTES);
        } else {
            assert!(rows.is_empty());
            assert!(!next.contains("<turn_tool_digest>"));
        }
    }
}

/// QA 2026-12-21, finding 2: failed `list_dir`, `search` and `read_file` calls left only «falló», with no argument and no
/// cause. The row now keeps a fixed cause and a plain relative path; the model's own result keeps its public reason.
#[test]
fn a_failed_local_lookup_is_recorded_with_its_cause_and_relative_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("sample.rs"), "SYNTHETIC_READ_BODY").unwrap();
    let call = serde_json::json!({"calls":[
        {"tool":"list_dir","args":{"folder":repo,"path":"docs/missing"}},
        {"tool":"list_dir","args":{"folder":repo,"path":"sample.rs"}},
        {"tool":"search","args":{"folder":repo,"pattern":"ab"}},
        {"tool":"read_file","args":{"folder":repo,"path":"../outside.md"}}
    ]}).to_string();
    let rig = rig_for_repo(root.clone(), repo, root.join("checkpoints"), &[&call, r#"{"say":"listo"}"#], true);
    assert_eq!(rig.aether.say("revisa la carpeta").unwrap().reply.lines().next(), Some("listo"));
    let rows: Vec<_> = rig.aether.current_turn_tools().unwrap().into_iter().map(|r| (r.tool, r.ok, r.detail)).collect();
    let row = |tool: &str, detail: &str| (tool.to_owned(), false, detail.to_owned());
    assert_eq!(rows, [
        row("list_dir", "La ruta no existe o no está permitida: docs/missing"),
        row("list_dir", "No es una carpeta: sample.rs"),
        row("search", "El texto a buscar debe tener entre 3 y 100 caracteres"),
        row("read_file", "Ruta protegida o no válida"),
    ]);
    // What the model read this turn is unchanged: the same public reason, without the diagnosed cause.
    let results = &rig.prompts()[1];
    assert_eq!(results.matches("refused: lectura local no disponible o ruta no permitida").count(), 3, "{results}");
    assert!(!results.contains("no está permitida") && !results.contains("No es una carpeta"), "{results}");
}

struct DelegationGit { root: PathBuf, mission: Mutex<Option<(String, String)>> }
impl crate::aether::workspace::Runner for DelegationGit {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        assert_eq!(program, "git");
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let ok = |s: &str| Ok((0, s.to_owned()));
        match args.as_slice() {
            ["rev-parse", "--show-toplevel"] => ok(&cwd.to_string_lossy()),
            ["rev-parse", "--verify", "HEAD"] | ["rev-parse", "HEAD"] => ok(&"a".repeat(40)),
            ["status", "--porcelain=v1", "-z", "--untracked-files=no"] => ok(" M local.rs\0"),
            ["rev-parse", "--verify", ":local.rs"] => ok(&"e".repeat(40)),
            ["cat-file", "blob", _] => ok("\u{feff}original\n"),
            ["diff", "--cached", "--quiet", "--", "local.rs"] => ok(""),
            ["hash-object", "--no-filters", "--", path] => {
                let content = std::fs::read_to_string(cwd.join(path)).unwrap();
                ok(&if content == "\u{feff}original\r\n" { "b" } else if content == "SYNTHETIC_BODY" { "c" } else { "d" }.repeat(40))
            }
            ["rev-parse", "--path-format=absolute", "--git-common-dir"] => ok(&self.root.join("repo/.git").to_string_lossy()),
            ["symbolic-ref", "--quiet", "--short", "HEAD"] => ok("main"),
            ["symbolic-ref", "--short", "HEAD"] => ok(&self.mission.lock().unwrap().as_ref().unwrap().0),
            ["worktree", "add", "-b", branch, path, _] => {
                let path = Path::new(path);
                assert_eq!(path.parent().unwrap().canonicalize().unwrap(), self.root.canonicalize().unwrap().join("repo-worktrees"));
                std::fs::create_dir(path).unwrap();
                *self.mission.lock().unwrap() = Some((branch.to_string(), path.to_string_lossy().into_owned()));
                ok("")
            }
            ["worktree", "list", "--porcelain", "-z"] => ok(&format!("worktree {}\0", self.mission.lock().unwrap().as_ref().unwrap().1)),
            _ => Ok((1, String::new())),
        }
    }
}

#[test]
fn autonomy_delegate_handoff_is_project_scoped_and_requires_approval() {
    for (program, answer, toggle) in [("claude", "no", ""), ("opencode", "sí", ""), ("claude", "sí", "switch"), ("claude", "sí", "plan"), ("claude", "sí", "checkpoint"), ("claude", "sí, conserva", "keep"), ("claude", "sí", "external"), ("claude", "sí", "picker")] {
        let approve = answer != "no" && matches!(toggle, "" | "checkpoint" | "keep" | "picker");
        let checkpoint = matches!(toggle, "checkpoint" | "keep" | "external" | "picker");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
        let repo = root.join("repo");
        let other = root.join("other");
        for project in [&repo, &other] {
            std::fs::create_dir_all(project.join(".git")).unwrap();
            for name in ["local.rs", "foreign.rs"] { std::fs::write(project.join(name), "SYNTHETIC_BODY").unwrap(); }
        }
        let reads = serde_json::json!({"calls":[
            {"tool":"read_file","args":{"folder":repo,"path":"local.rs"}},
            {"tool":"read_file","args":{"folder":other,"path":"foreign.rs"}}
        ]}).to_string();
        let proposal = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{
            "repo":repo,"program":program,"slug":"four-files","task":"Improve four files",
            "handoff":{"objective":"Improve four files","context":"SYNTHETIC_CONTEXT","constraints":"Preserve API","format":"Report","plan":"Update four files","acceptance":"Tests pass"}
        }}]}).to_string();
        let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
        let rig = rig_with_runner(root.clone(), repo.clone(), root.join("checkpoints"), &[&reads, &proposal], true, runner.clone());
        rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
        let mut settings = rig.memory.settings();
        settings.auto_spawn = true;
        settings.auto_message = true;
        rig.memory.set_settings(&settings, 2).unwrap();
        rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
        rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
        let base = root.join("agent-radar");
        *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(base.clone()));
        if checkpoint {
            let dir = root.join("checkpoints/tui/1");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("backup"), "\u{feff}original\r\n").unwrap();
            let manifest = super::checkpoint::Manifest { turn_id: 1, project: repo.to_string_lossy().into_owned(), files: vec![
                super::checkpoint::ManifestEntry { path: "local.rs".into(), backup: "backup".into(), hash_before: "b".repeat(40), hash_after: "c".repeat(40), ..Default::default() }
            ], ..Default::default() };
            std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
        }
        if toggle == "picker" { rig.aether.enable_launch_selection(); }
        let proposed = rig.aether.say("Mejora cuatro archivos").unwrap().reply;
        if toggle == "picker" {
            let view = rig.aether.launch_selection().expect("T3 must use the normal model picker");
            assert!(!base.exists());
            // What happens to the pending edit is a decision of its own: the screen says it will be asked, and the choice of
            // agent neither answers it nor starts anything.
            assert!(view.facts.asks && view.facts.also.iter().any(|fact| fact.starts_with("antes te pregunto en el chat si conservo mi cambio en ")), "{:?}", view.facts);
            rig.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
            assert!(!rig.aether.launch_approval().unwrap().settled_by(&view.id, &view.facts.danger));
            assert_eq!(rig.aether.launch_chosen(&view.id, &view.facts.danger, None).unwrap_err().code, "stale");
            assert!(matches!(rig.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if what.contains("handoff")));
        } else {
            assert!(matches!(rig.confirms().as_slice(), [AetherEvent::Confirm { what, .. }] if what.contains("handoff") && (program != "opencode" || what.contains("OpenCode"))), "{proposed}");
        }
        assert!(!base.exists() && runner.mission.lock().unwrap().is_none());
        assert!(rig.memory.recent_turn_tools("tui", 8).unwrap().iter().any(|r| r.detail == "foreign.rs"));
        match toggle {
            "external" => std::fs::write(repo.join("local.rs"), "User edit").unwrap(),
            "switch" => { rig.aether.set_edits_enabled(false).unwrap(); }
            "plan" => {
                rig.aether.restrict_fixture(true);
                assert!(rig.aether.question_expires().is_none());
                *rig.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"En plan"}"#.into()]);
            }
            _ => (),
        }
        let console = rig.aether.console_events();
        let reply = rig.aether.say(answer).unwrap().reply;
        let told: Vec<Stage> = console.try_iter().filter_map(|message| match message { ConsoleMessage::Stage { stage, .. } => Some(stage), _ => None }).collect();
        assert_eq!(told.contains(&Stage::Brief), approve, "an assignment that is not written is not told: {told:?}");
        let audit = rig.memory.audit_list(20).into_iter().find(|row| row.action_kind == "aether_dispatch_mission");
        if approve {
            assert!(reply.starts_with("Hecho."), "{reply}");
            assert!(matches!(told.as_slice(), [Stage::Action { .. }, Stage::Brief, Stage::Worktree(_), Stage::Terminal(_)]), "{told:?}");
            assert_eq!(rig.host.sessions.lock().unwrap()[0].program, program);
            let entry = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
            let md = std::fs::read_to_string(entry.path()).unwrap();
            assert!(md.contains("Tests pass") && md.contains("Update four files") && md.contains("- local.rs"));
            assert!(!md.contains("foreign.rs"));
            assert_eq!(md.contains("+SYNTHETIC_BODY"), checkpoint);
            let audit = audit.unwrap();
            assert!(audit.approved_by_user && audit.payload.contains("handoff_path"));
            assert_eq!(audit.execution_status, "ok");
            let payload: serde_json::Value = serde_json::from_str(&audit.payload).unwrap();
            assert_eq!(payload["diff_hash"].as_str().is_some(), checkpoint);
            let task = format!("Lee primero el handoff: {}", entry.path().display());
            let deadline = std::time::Instant::now() + Duration::from_secs(6);
            while rig.host.task_log.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(*rig.host.task_log.lock().unwrap(), [task.into_bytes(), b"\r".to_vec()]);
            assert!(!audit.payload.contains("SYNTHETIC_CONTEXT"));
            assert!(runner.mission.lock().unwrap().is_some());
        } else {
            assert!(audit.is_none() && !base.exists() && runner.mission.lock().unwrap().is_none());
        }
        assert_eq!(std::fs::read_to_string(repo.join("local.rs")).unwrap(), match toggle { "checkpoint" | "picker" => "\u{feff}original\r\n", "external" => "User edit", _ => "SYNTHETIC_BODY" });
    }
}

#[test]
fn a_delegation_launch_choice_ranks_its_agent_tabs_by_the_delegated_task_not_by_the_handoff_pointer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("local.rs"), "SYNTHETIC_BODY").unwrap();
    let reads = serde_json::json!({"calls":[{"tool":"read_file","args":{"folder":repo,"path":"local.rs"}}]}).to_string();
    // The fake host starts only Claude Code and OpenCode.
    let proposal = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{
        "repo":repo,"program":"claude","slug":"review","task":"revisa el diff de la rama",
        "handoff":{"objective":"revisa el diff de la rama","context":"SYNTHETIC_CONTEXT","constraints":"No edites","format":"Lista","plan":"Leer el diff","acceptance":"Hallazgos con evidencia"}
    }}]}).to_string();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let rig = rig_with_runner(root.clone(), repo.clone(), root.join("checkpoints"), &[&reads, &proposal], true, runner);
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(root.join("agent-radar")));
    rig.aether.enable_launch_selection();
    rig.aether.say("Que alguien revise el diff de la rama").unwrap();
    let view = rig.aether.launch_selection().expect("a delegation opens the launch choice");
    let tabs: Vec<&str> = view.tabs.iter().map(|t| t.program.as_str()).collect();
    assert_eq!(tabs, ["claude", "opencode"]);
    // Ranked by the review, not by «Lee primero el handoff: …» (which reads as general work).
    assert!(view.tabs[0].reason.contains(": el encargo es revisar un diff; Claude Opus 5.6, "), "{}", view.tabs[0].reason);
    assert!(view.tabs[1].reason.contains(": opción 2 para este encargo; usa el modelo que tenga configurado"), "{}", view.tabs[1].reason);
    assert!(view.star && view.program == "claude");
    // What the agent is for is the delegated objective, not the pointer the agent is typed (2026-12-01, «PARA QUÉ»).
    assert_eq!(view.task, "revisa el diff de la rama");
    // With no pending edit there is nothing else to ask: choosing is enough.
    assert!(view.facts.place.starts_with("rama y carpeta propias (aether/review") && !view.facts.asks, "{:?}", view.facts);
    let chosen = rig.aether.choose_launch_model(&view.id, "claude-opus-5-6").unwrap();
    assert!(rig.aether.launch_approval().unwrap().settled_by(&view.id, &[]));
    assert_eq!(chosen.purpose, "revisa el diff de la rama");
    assert!(chosen.task.starts_with("Lee primero el handoff"), "{chosen:?}");
    assert!(chosen.text().contains("para «revisa el diff de la rama»"), "{}", chosen.text());
    let AetherEvent::Confirm { what, parts, .. } = rig.aether.launch_approval().unwrap().card else { panic!("a card") };
    assert!(what.contains("para «revisa el diff de la rama»"), "{what}");
    let purpose = parts.iter().position(|p| p.label == "Para qué (Claude Code)" && p.text == "revisa el diff de la rama").expect("the card says what the agent is for");
    let pointer = parts.iter().position(|p| p.label.starts_with("Tarea para ") && p.text.starts_with("Lee primero el handoff: ")).expect("and what it is typed");
    assert!(purpose < pointer, "{parts:?}");
    let instructions = parts.iter().find(|p| p.label == "Instrucciones de la misión").expect("the full brief is visible before approval");
    for field in ["SYNTHETIC_CONTEXT", "No edites", "Lista", "Leer el diff", "Hallazgos con evidencia"] {
        assert!(instructions.text.contains(field), "missing {field}");
    }
    assert_eq!(instructions.kind, crate::aether::PartKind::Document, "the one kind of block the card may fold");
    assert!(!instructions.text.contains("## partial_diff") && !instructions.text.contains("## files_read"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn autonomy_t3_third_failed_check_continues_to_confirmation_when_delegation_was_requested() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let run = serde_json::json!({"calls":[{"tool":"run_command","args":{"folder":repo,"command":"cargo check"}}]}).to_string();
    let delegation = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{
        "repo":repo,"program":"claude","slug":"fix-check","task":"Fix check",
        "handoff":{"objective":"Fix check","context":"Check failed","constraints":"Preserve API","format":"Report","plan":"Diagnose","acceptance":"Check passes"}
    }}]}).to_string();
    let rig = rig_with_runner(root.clone(), repo, root.join("checkpoints"), &[&run, &run, &run, &delegation], true, runner.clone());
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(root.join("agent-radar")));
    rig.aether.mock_check_failure.store(true, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..2 {
        rig.aether.say("Verifica").unwrap();
        assert!(rig.aether.say("sí").unwrap().reply.contains("verificación fallida:"));
    }
    rig.aether.say("Verifica otra vez y si falla crea un agente").unwrap();
    rig.clear_events();
    rig.aether.say("sí").unwrap();
    assert!(matches!(rig.confirms().as_slice(), [AetherEvent::Confirm { what, .. }] if what.contains("handoff") && what.contains("verification_failed")));
    assert!(!root.join("agent-radar").exists() && runner.mission.lock().unwrap().is_none());
    assert!(rig.memory.audit_list(20).iter().all(|row| row.action_kind != "aether_dispatch_mission"));
    assert_eq!(rig.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
}

/// A T3 turn whose model answers with `steps`: the arguments of a `dispatch_mission` call (the repository and the
/// program are added here) or, with a `say`, a whole reply. Also returns where the approved handoff is written.
fn t3_rig(steps: &[serde_json::Value]) -> (EditRig, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let replies: Vec<String> = steps.iter().map(|step| {
        if step.get("say").is_some() { return step.to_string(); }
        let mut args = step.clone();
        args["repo"] = repo.to_string_lossy().into_owned().into();
        args["program"] = "claude".into();
        serde_json::json!({"calls":[{"tool":"dispatch_mission","args":args}]}).to_string()
    }).collect();
    let replies: Vec<&str> = replies.iter().map(String::as_str).collect();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let rig = rig_with_runner(root.clone(), repo, root.join("checkpoints"), &replies, true, runner);
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    let mut settings = rig.memory.settings();
    settings.auto_spawn = true;
    settings.auto_message = true;
    rig.memory.set_settings(&settings, 2).unwrap();
    rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
    let base = root.join("agent-radar");
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(base.clone()));
    (rig, base)
}

// 2026-11-23: five `dispatch_mission` calls in a row were refused with one same sentence, whatever shape the model tried.
#[test]
fn autonomy_t3_handoff_is_read_from_the_shapes_models_send() {
    let six = |plan: serde_json::Value| serde_json::json!({
        "objective":"Fix the retry","context":"Dispatch is refused","constraints":["Keep the API","No new deps"],
        "format":"Report","plan":plan,"acceptance":"Tests pass"
    });
    let nested = six("Diagnose".into());
    let mut asked = nested.clone();
    asked["constraints"] = "Keep the API\nNo new deps".into();
    let mut spoofed = six(serde_json::json!(["Diagnose", "Then fix"]));
    spoofed["files_read"] = "SPOOFED_EVIDENCE".into();
    spoofed["partial_diff"] = "SPOOFED_EVIDENCE".into();
    let mut flat = nested.clone();
    flat["task"] = "Fix it".into();
    for (shape, args) in [
        ("the object asked for", serde_json::json!({"task":"Fix it","handoff":asked})),
        ("a list in a field", serde_json::json!({"task":"Fix it","handoff":nested})),
        ("lists, and evidence only Rust may write", serde_json::json!({"task":"Fix it","handoff":spoofed})),
        ("the object as a JSON string", serde_json::json!({"task":"Fix it","handoff":nested.to_string()})),
        ("the six fields next to the task", flat),
        ("no task", serde_json::json!({"handoff":nested})),
        ("an instruction and the rest in handoff", serde_json::json!({
            "instruction":{"objective":"Fix the retry","context":"Dispatch is refused","constraints":"Keep the API\nNo new deps","format":"Report"},
            "handoff":{"plan":"Diagnose","acceptance":"Tests pass"}
        })),
        ("a task longer than a first instruction", serde_json::json!({"task":"Fix it ".repeat(400),"handoff":nested})),
    ] {
        let (rig, base) = t3_rig(&[args]);
        let proposed = rig.aether.say("Arregla el reintento").unwrap().reply;
        let told = rig.prompts().last().and_then(|prompt| prompt.split_once("dispatch_mission -> ").map(|(_, result)| result.chars().take(300).collect::<String>())).unwrap_or_default();
        assert!(matches!(rig.confirms().as_slice(), [AetherEvent::Confirm { what, .. }] if what.contains("handoff")), "{shape}: {proposed} ({told})");
        assert!(!base.exists(), "{shape}: nothing is written before the user's yes");
        let reply = rig.aether.say("sí").unwrap().reply;
        assert!(reply.starts_with("Hecho."), "{shape}: {reply}");
        let entry = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
        let md = std::fs::read_to_string(entry.path()).unwrap();
        for text in ["Fix the retry", "Dispatch is refused", "Keep the API\nNo new deps", "Report", "Diagnose", "Tests pass"] {
            assert!(md.contains(text), "{shape}: «{text}» is missing in {md}");
        }
        assert!(!md.contains("SPOOFED_EVIDENCE"), "{shape}: {md}");
    }
}

// handoffs-con-contexto S1, S3: a delegation with edits on opens with the frame and says where the mission works, and
// carries no section the model did not write.
#[test]
fn autonomy_t3_delegation_handoff_opens_with_the_frame_and_says_where_the_mission_works() {
    let (rig, base) = t3_rig(&[serde_json::json!({"task":"Fix it","handoff":{"objective":"Fix the retry"}})]);
    rig.aether.say("Arregla el reintento").unwrap();
    assert!(rig.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let entry = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
    let md = std::fs::read_to_string(entry.path()).unwrap();
    assert!(md.starts_with(&format!("# AETHER handoff\n\n{}", super::handoff::FRAME)), "{md}");
    assert!(md.contains("\n\n## project\n\n- Repositorio: ") && md.contains(&format!("\n\n## constraints\n\n{}\n\n", super::handoff::PROTECTIONS)), "{md}");
    assert!(!md.contains("## context\n") && !md.contains("## plan\n") && !md.contains("## acceptance\n"), "nothing the model did not write: {md}");
}

#[test]
fn autonomy_t3_refused_handoff_names_what_is_missing_and_the_turn_does_not_end_on_it() {
    // Only the objective is required (the task stands in for it): a call with neither is the one still refused.
    let partial = serde_json::json!({"handoff":{"context":"Dispatch is refused","constraints":"Keep the API","format":"Report"}});
    let mut whole = partial.clone();
    whole["task"] = "Fix it".into();
    whole["handoff"]["objective"] = "Fix the retry".into();
    let (rig, base) = t3_rig(&[partial, serde_json::json!({"say":"No se pudo lanzar la misión."}), whole]);
    let proposed = rig.aether.say("Arregla el reintento").unwrap().reply;
    let prompts = rig.prompts();
    assert_eq!(prompts.len(), 3, "the refused call, the answer that gives up, and the call again");
    assert!(prompts[1].contains("refused: al handoff le falta objective: "), "the refusal names the field: {}", prompts[1]);
    assert!(prompts[1].contains(r#""handoff":{"objective":"…""#), "and shows the call to send: {}", prompts[1]);
    assert!(!prompts[1].contains("stands refused") && prompts[2].contains("dispatch_mission stands refused"), "{}", prompts[2]);
    let tools = rig.aether.current_turn_tools().unwrap();
    let attempts: Vec<_> = tools.iter().filter(|tool| tool.tool == "dispatch_mission")
        .map(|tool| (tool.ok, tool.detail.as_str())).collect();
    assert_eq!(attempts, [(false, "Falta el objetivo del handoff"), (true, "")]);
    assert!(matches!(rig.confirms().as_slice(), [AetherEvent::Confirm { what, .. }] if what.contains("handoff")), "{proposed}");
    assert!(!proposed.contains("No se pudo") && !proposed.contains("No se ejecutó") && !base.exists());
}

/// The same scripted direct API can run with or without a saved chat.
struct DirectApi(Arc<Seq>);
impl Provider for DirectApi {
    fn name(&self) -> &'static str { "anthropic-api" }
    fn model(&self) -> String { "seq".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> { self.0.run(prompt, stop, limits) }
}

// 2026-11-23: with a direct-API engine and edits on, four `dispatch_mission` calls of one turn were refused with
// «no_conversation». The handoff required a stored turn. Named API turns now have one,
// but unbound turns must still be able to delegate with the same confirmation.
#[test]
fn autonomy_t3_delegates_when_the_turn_has_no_stored_row() {
    let call = serde_json::json!({"task":"Fix it","handoff":{
        "objective":"Fix the retry","context":"Dispatch is refused","constraints":"Keep the API","format":"Report","plan":"Diagnose","acceptance":"Tests pass"
    }});
    for case in ["named Anthropic API", "unbound Anthropic API", "no conversation bound"] {
        let (rig, base) = t3_rig(&[call.clone()]);
        if case != "no conversation bound" {
            rig.aether.assistant.set_api(crate::assistant::api::Engine::Anthropic, Arc::new(DirectApi(rig.seq.clone())));
            rig.aether.assistant.set_engine("anthropic-api", true, 1).unwrap();
        }
        if case != "named Anthropic API" {
            *rig.aether.conversation.lock().unwrap() = None;
        }
        let proposed = rig.aether.say("Arregla el reintento").unwrap().reply;
        assert_eq!(rig.aether.current_turn_id.lock().unwrap().is_some(), case == "named Anthropic API", "{case}");
        let told = rig.prompts().last().and_then(|prompt| prompt.split_once("dispatch_mission -> ").map(|(_, result)| result.chars().take(300).collect::<String>())).unwrap_or_default();
        assert!(matches!(rig.confirms().as_slice(), [AetherEvent::Confirm { what, .. }] if what.contains("handoff")), "{case}: {proposed} ({told})");
        assert!(!base.exists(), "{case}: nothing is written before the user's yes");
        let reply = rig.aether.say("sí").unwrap().reply;
        assert!(reply.starts_with("Hecho."), "{case}: {reply}");
        let entry = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
        let md = std::fs::read_to_string(entry.path()).unwrap();
        for text in ["Fix the retry", "Dispatch is refused", "Keep the API", "Report", "Diagnose", "Tests pass"] {
            assert!(md.contains(text), "{case}: «{text}» is missing in {md}");
        }
        assert!(rig.host.sessions.lock().unwrap().iter().any(|s| s.title == "mission"), "{case}: the agent was started");
    }
    // As before: a yes given in another conversation than the one that proposed it starts nothing.
    let (rig, base) = t3_rig(&[call]);
    rig.aether.say("Arregla el reintento").unwrap();
    rig.aether.conversation.lock().unwrap().as_mut().unwrap().current = "other".into();
    let reply = rig.aether.say("sí").unwrap().reply;
    assert!(reply.contains("changed_since_proposal") && !reply.starts_with("Hecho."), "{reply}");
    assert!(!base.exists() && rig.host.sessions.lock().unwrap().is_empty());
}

// The rules ask a handoff to quote the chat, and a handoff is saved. AETHER never attaches private messages to one
// (`for_handoff`), so where the chat is private the turn also asks the model not to quote them.
#[test]
fn only_a_private_chat_is_told_to_an_agent_without_quotes() {
    for edits in [false, true] {
        for (chat, private) in [("saved", false), ("saved API", false), ("unsaved API", true), ("excluded", true)] {
            let rig = setup_rig(&[r#"{"say":"Es rojo."}"#], edits);
            if chat.ends_with("API") {
                rig.aether.assistant.set_api(crate::assistant::api::Engine::Anthropic, Arc::new(DirectApi(rig.seq.clone())));
                rig.aether.assistant.set_engine("anthropic-api", true, 1).unwrap();
            }
            if chat == "unsaved API" { *rig.aether.conversation.lock().unwrap() = None; }
            if chat == "excluded" { rig.aether.say("No utilices esta conversación como contexto futuro").unwrap(); }
            rig.aether.say("Explícame el color cereza").unwrap();
            let prompt = rig.prompts().pop().expect(chat);
            assert_eq!(prompt.contains(crate::aether::PRIVATE_CHAT_NOTE), private, "{chat}, edits {edits}: {prompt}");
        }
    }
}

/// One read-only tool call, answered with its JSON.
fn tool_json(rig: &EditRig, tool: &str, args: serde_json::Value) -> serde_json::Value {
    match rig.aether.run_tool(&crate::aether::protocol::Call { tool: tool.into(), args }, 12_000) {
        crate::aether::ToolOutcome::Result(text) => serde_json::from_str(&text).unwrap_or_else(|_| panic!("{tool}: {text}")),
        crate::aether::ToolOutcome::Ask(_) => panic!("{tool} is read-only"),
    }
}

/// An event of `session` in `project`, as an agent's hooks report it.
fn hooked(session: &str, ts: u64, kind: Kind, project: &Path) -> AgentEvent {
    let mut event = AgentEvent::new(Agent::Claude, session, ts, kind);
    event.project = Some(project.to_string_lossy().into_owned());
    event
}

// Handoff dc46ac (2026-11-24): a mission launched with a handoff is typed only «Lee primero el handoff: <ruta>». Its
// objective lived only in that file, outside the working roots AETHER may read, so asked what the agent was told, why,
// or how far it got, AETHER answered «sin datos» or made something up; World showed the pointer, or no objective at all.
#[test]
fn a_mission_launched_with_a_handoff_says_what_it_was_asked_why_what_it_does_now_and_its_phase() {
    let call = serde_json::json!({"task":"Fix it","handoff":{
        "objective":"Fix the retry","context":"Dispatch is refused","constraints":"Keep the API","format":"Report","plan":"Diagnose","acceptance":"Tests pass"
    }});
    let (rig, base) = t3_rig(&[call]);
    rig.aether.say("Arregla el reintento").unwrap();
    assert!(rig.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let handoff = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap().path();
    let id = handoff.file_stem().unwrap().to_string_lossy().into_owned();
    let worktree = rig.aether.missions.lock().unwrap()[0].request.plan.path.clone();
    // The agent's own session: the short task it was typed, then the command it is running in the mission's worktree.
    let now = crate::collector::now_ms();
    let mut prompt = hooked("mission-agent", now, Kind::Prompt, &worktree);
    prompt.text = Some(format!("Lee primero el handoff: {}", handoff.display()));
    rig.store.push(prompt);
    let mut run = hooked("mission-agent", now + 1, Kind::ToolStart, &worktree);
    (run.tool, run.detail, run.call_id) = (Some("Bash".into()), Some("cargo test".into()), Some("c1".into()));
    rig.store.push(run);

    let tree = tool_json(&rig, "agent_tree", serde_json::json!({"sessionId":"mission-agent"}));
    let agent = &tree["orchestrators"][0];
    assert_eq!(agent["objective"], "Fix the retry", "what it was asked, as AETHER recorded it at the launch: {tree}");
    assert_eq!(agent["why"], "Dispatch is refused", "{tree}");
    assert_eq!(agent["mission"]["id"], id.as_str(), "{tree}");
    assert_eq!(agent["mission"]["slug"], "fix-it", "{tree}");
    assert_eq!(agent["now"], "ejecutando Bash cargo test", "{tree}");
    assert!(!tree.to_string().contains("Lee primero el handoff"), "the pointer and its path are not an objective: {tree}");

    let status = tool_json(&rig, "mission_status", serde_json::json!({}));
    let row = &status["rows"][0];
    assert_eq!(row["objective"], "Fix the retry", "{status}");
    assert_eq!(row["why"], "Dispatch is refused", "{status}");
    assert_eq!(row["now"], "ejecutando Bash cargo test", "{status}");
    assert_eq!(row["phase"], "trabajando; Git: sin datos", "this worktree is no real repository, so Git is said unknown: {status}");
    assert_eq!(row["session"], "mission-agent", "{status}");

    // World, as the first turn sees it: the same objective and reason, and the pointer is gone.
    let missions = rig.memory.mission_briefs();
    let world = crate::aether::context::evidence(&rig.store.snapshot(), &rig.aether.snapshot.get(), Some("mission-agent"), "", now + 2, &missions);
    let live = serde_json::from_str::<serde_json::Value>(world.split_once('{').map(|(_, rest)| format!("{{{rest}")).unwrap().trim()).unwrap();
    let seen = live["live"].as_array().unwrap().iter().find(|s| s["sessionId"] == "mission-agent").expect("live row");
    assert_eq!((&seen["objective"], &seen["why"], &seen["mission"]), (&"Fix the retry".into(), &"Dispatch is refused".into(), &id.as_str().into()), "{world}");
    assert_eq!(seen["objectiveStatus"], "registrado por AETHER al lanzar la misión", "{world}");
    assert!(!world.contains("Lee primero el handoff") && !world.contains("handoffs"), "{world}");

    // AETHER restarted: this run's missions are forgotten, what it recorded at the launch is not.
    rig.aether.missions.lock().unwrap().clear();
    let tree = tool_json(&rig, "agent_tree", serde_json::json!({"sessionId":"mission-agent"}));
    assert_eq!((&tree["orchestrators"][0]["objective"], &tree["orchestrators"][0]["why"]), (&"Fix the retry".into(), &"Dispatch is refused".into()), "{tree}");

    // A task pointing to a handoff AETHER has no record of is «sin datos», never a guess, and its path is not shown.
    let mut stranger = hooked("stranger", now + 3, Kind::Prompt, &rig.repo);
    stranger.text = Some(format!("Lee primero el handoff: {}", base.join("aether/handoffs/abcdef.md").display()));
    rig.store.push(stranger);
    let tree = tool_json(&rig, "agent_tree", serde_json::json!({"sessionId":"stranger"}));
    let agent = &tree["orchestrators"][0];
    assert!(agent["objective"].is_null() && agent["why"].is_null(), "{tree}");
    assert_eq!(agent["objectiveStatus"], "su tarea apunta a un handoff que AETHER no tiene registrado: sin datos", "{tree}");
    assert_eq!(agent["mission"]["id"], "abcdef", "{tree}");
    assert!(!tree.to_string().contains("handoffs"), "{tree}");
}

fn edit_call_json(folder: &Path, path: &str, old: &str, new: &str) -> String {
    serde_json::json!({
        "say": "propongo editar",
        "calls": [{
            "tool": "edit_file",
            "args": {
                "folder": folder.to_string_lossy(),
                "path": path,
                "edits": [{ "old": old, "new": new }]
            }
        }]
    })
    .to_string()
}

#[test]
fn write_file_creates_a_new_file_and_undo_never_overwrites_an_external_change() {
    for circumstance in ["undo", "initial-race", "modified"] {
        let rig = setup_rig(&[], true);
        let path = rig.repo.join("report.txt");
        let call = serde_json::json!({
            "calls": [{"tool":"write_file","args":{
                "folder":rig.repo, "path":"report.txt", "content":"first line\nsecond line\n"
            }}]
        }).to_string();
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"ok"}"#.to_owned()]);
        let offer = rig.aether.say("Escribe el nuevo archivo report.txt con las dos líneas").unwrap();
        assert!(rig.aether.question_expires().is_some() && offer.reply.contains("report.txt"), "{}", offer.reply);
        assert!(!path.exists());
        if circumstance == "initial-race" { std::fs::write(&path, b"other writer").unwrap(); }
        rig.aether.say("sí").unwrap();
        if circumstance == "initial-race" {
            assert_eq!(std::fs::read(&path).unwrap(), b"other writer");
            continue;
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"first line\nsecond line\n");
        if circumstance == "modified" {
            std::fs::write(&path, b"my manual change").unwrap();
            assert!(rig.aether.undo_exchange_with_files().is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"my manual change");
        } else {
            let undone = rig.aether.undo_exchange_with_files().unwrap();
            assert_eq!(undone.restored_files, vec![PathBuf::from("report.txt")]);
            assert!(!path.exists());
        }
    }
}

#[test]
fn write_file_rechecks_git_ownership_when_accepted() {
    let rig = setup_rig(&[], true);
    let path = rig.repo.join("report.txt");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![serde_json::json!({"calls":[{"tool":"write_file","args":{
        "folder":rig.repo, "path":"report.txt", "content":"generated\n"
    }}]}).to_string(), r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("Crea report.txt").unwrap();
    assert_eq!(rig.confirms().len(), 1);
    std::fs::write(&path, b"user version\n").unwrap();
    run_git(&rig.repo, &["add", "--", "report.txt"]);
    std::fs::rename(&path, rig.root.join("user.txt")).unwrap();
    rig.aether.say("sí").unwrap();
    assert!(!path.exists(), "a staged file missing from disk is not a new file");
    assert_eq!(std::fs::read(rig.root.join("user.txt")).unwrap(), b"user version\n");
}

#[test]
fn write_file_counts_only_its_own_pending_creation_in_the_project() {
    let rig = setup_rig(&[], true);
    std::fs::write(rig.repo.join("personal.txt"), b"unrelated\n").unwrap();
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![serde_json::json!({"calls":[{"tool":"write_file","args":{
        "folder":rig.repo, "path":"report.txt", "content":"first\nsecond\n"
    }}]}).to_string(), r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("Crea report.txt").unwrap();
    rig.aether.say("sí").unwrap();
    let store = rig.aether.checkpoint_store().unwrap();
    let ledger = store.reconstruct_ledger(&SystemRunner, &rig.repo, "tui");
    assert_eq!(ledger.files.len(), 1);
    assert_eq!(ledger.files.get(Path::new("report.txt")), Some(&2));
    let diff = store.pending_diff(&SystemRunner, "tui", &rig.repo).unwrap().unwrap();
    assert!(diff.contains("report.txt") && diff.contains("+first") && !diff.contains("unrelated"), "{diff}");
    run_git(&rig.repo, &["add", "--", "report.txt"]);
    assert!(store.reconstruct_ledger(&SystemRunner, &rig.repo, "tui").files.is_empty());
    assert!(rig.aether.undo_exchange_with_files().is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn write_file_undo_cannot_remove_a_different_file_through_a_replaced_parent() {
    let rig = setup_rig(&[], true);
    let sub = rig.repo.join("reports");
    let other = rig.root.join("other");
    std::fs::create_dir(&sub).unwrap();
    std::fs::create_dir(&other).unwrap();
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![serde_json::json!({"calls":[{"tool":"write_file","args":{
        "folder":rig.repo, "path":"reports/report.txt", "content":"same text\n"
    }}]}).to_string(), r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("Crea reports/report.txt").unwrap();
    rig.aether.say("sí").unwrap();
    assert_eq!(std::fs::read(sub.join("report.txt")).unwrap(), b"same text\n");
    std::fs::rename(&sub, rig.root.join("original")).unwrap();
    std::fs::write(other.join("report.txt"), b"same text\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, &sub).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd").args(["/D", "/C", "mklink", "/J"]).arg(&sub).arg(&other).status().unwrap().success());
    let result = rig.aether.undo_exchange_with_files();
    assert!(other.join("report.txt").is_file() && result.is_err());
}

#[test]
fn write_file_undo_preserves_a_new_file_once_git_tracks_it() {
    let rig = setup_rig(&[], true);
    let path = rig.repo.join("kept.txt");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![serde_json::json!({"calls":[{"tool":"write_file","args":{
        "folder":rig.repo, "path":"kept.txt", "content":"keep this file\n"
    }}]}).to_string(), r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("Crea kept.txt").unwrap();
    rig.aether.say("sí").unwrap();
    run_git(&rig.repo, &["add", "--", "kept.txt"]);
    assert!(rig.aether.undo_exchange_with_files().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep this file\n");
}

#[test]
fn single_file_typo_shows_diff_card_writes_once_audits_and_ends_unverified() {
    let rig = setup_rig(&[], true);
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 42;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);

    let turn1 = rig.aether.say("cambia x a 42 en src_a.rs").unwrap();
    assert!(turn1.reply.contains("editar src_a.rs"), "{}", turn1.reply);

    let confirms = rig.confirms();
    assert_eq!(confirms.len(), 1);
    let AetherEvent::Confirm { title, parts, .. } = &confirms[0] else {
        panic!("expected Confirm");
    };
    assert_eq!(title, "aether_edit");
    assert!(parts.iter().any(|p| p.kind == PartKind::Data && p.text.contains("-    let x = 1;") && p.text.contains("+    let x = 42;")));

    // Before "sí", disk is untouched.
    let before_disk = std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap();
    assert!(before_disk.contains("let x = 1;"));

    // User approves.
    let turn2 = rig.aether.say("sí").unwrap();
    assert!(turn2.reply.contains("Estado: sin verificar"), "{}", turn2.reply);
    let after_disk = std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap();
    assert!(after_disk.contains("let x = 42;"));

    let audit = rig.memory.audit_list(5);
    let edit_row = audit.iter().find(|a| a.action_kind == "aether_edit").expect("aether_edit audit");
    assert_eq!(edit_row.execution_status, "ok");
    assert!(edit_row.approved_by_user);
    assert!(edit_row.payload.contains("\"tier\":\"in_place\""));
    assert!(edit_row.payload.contains("src_a.rs"));
}

#[test]
fn undo_restores_file_and_audits_and_refuses_if_externally_modified() {
    let rig = setup_rig(&[], true);
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 99;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);

    rig.aether.say("cambia x").unwrap();
    rig.aether.say("sí").unwrap();
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 99;"));

    let undone = rig.aether.undo_exchange_with_files().unwrap();
    assert_eq!(undone.restored_files, vec![PathBuf::from("src_a.rs")]);
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));
    let audit = rig.memory.audit_list(5);
    assert!(audit.iter().any(|a| a.action_kind == "aether_undo" && a.execution_status == "ok"));

    // Now test external modification blocking /undo.
    let call2 = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 77;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call2, r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("cambia x otra vez").unwrap();
    rig.aether.say("sí").unwrap();
    let turns_before = rig.aether.history().len();

    std::fs::write(rig.repo.join("src_a.rs"), "fn alpha() {\n    let x = 888;\n}\n").unwrap();
    let err = rig.aether.undo_exchange_with_files().unwrap_err();
    assert!(err.contains("src_a.rs"), "{err}");
    assert_eq!(rig.aether.history().len(), turns_before);
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 888;"));
}

#[test]
fn second_file_without_commit_refuses_with_budget_and_names_pending_file() {
    let rig = setup_rig(&[], true);
    let call1 = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call1]);
    rig.aether.say("edita a").unwrap();
    rig.aether.say("sí").unwrap();

    let call2 = edit_call_json(&rig.repo, "src_b.rs", "let z = 3;", "let z = 4;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call2, r#"{"say":"no pude"}"#.to_owned()]);
    rig.clear_events();
    rig.aether.say("edita b").unwrap();

    assert!(rig.confirms().is_empty());
    assert!(std::fs::read_to_string(rig.repo.join("src_b.rs")).unwrap().contains("let z = 3;"));
    let second_prompt = rig.prompts().last().unwrap().clone();
    assert!(second_prompt.contains("budget"), "{second_prompt}");
    assert!(second_prompt.contains("src_a.rs"), "{second_prompt}");

    let audit = rig.memory.audit_list(10);
    assert!(audit
        .iter()
        .any(|a| a.action_kind == "aether_autonomy_decision" && a.payload.contains("\"reason\":\"budget\"")));
}

#[test]
fn refused_and_escalated_paths_touch_no_disk_and_hide_secret_paths_from_audit() {
    let rig = setup_rig(&[], true);
    let external = rig.root.join("outside.txt");
    std::fs::write(&external, "hello\n").unwrap();
    std::fs::write(rig.repo.join("untracked.rs"), "fn u() {}\n").unwrap();

    let external_str = external.to_string_lossy().into_owned();
    let cases = vec![
        (".git/config", "core", "x", "secret"),
        (".GIT/config", "core", "x", "secret"),
        (".git.", "a", "b", "path"),
        (".env", "SECRET=123", "SECRET=0", "secret"),
        ("../outside.txt", "hello", "bye", "path"),
        (external_str.as_str(), "hello", "bye", "path"),
        ("Cargo.toml", "demo", "other", "category"),
        ("build.rs", "main", "other", "category"),
        ("CLAUDE.md", "rules", "other", "category"),
        ("src_a.rs:ads", "a", "b", "path"),
        ("FOOBAR~1.RS", "a", "b", "path"),
        ("untracked.rs", "fn u()", "fn v()", "path"),
    ];

    for (path, old, new, expected_reason) in cases {
        let call = edit_call_json(&rig.repo, path, old, new);
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"rechazado"}"#.to_owned()]);
        rig.clear_events();
        rig.aether.say(&format!("edita {path}")).unwrap();
        assert!(rig.confirms().is_empty(), "unexpected confirm for {path}");
        let last_prompt = rig.prompts().last().unwrap().clone();
        assert!(last_prompt.contains(expected_reason), "path {path} expected {expected_reason}, got {last_prompt}");
    }

    let audit = rig.memory.audit_list(20);
    assert!(!audit.iter().any(|a| a.payload.contains(".env") || a.payload.contains(".git")));

    // Dirty user file -> dirty_tree
    std::fs::write(rig.repo.join("src_a.rs"), "fn alpha() {\n    let x = 100;\n    let y = 2;\n}\n").unwrap();
    let dirty_call = edit_call_json(&rig.repo, "src_a.rs", "let x = 100;", "let x = 101;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![dirty_call, r#"{"say":"sucio"}"#.to_owned()]);
    rig.aether.say("edita sucio").unwrap();
    assert!(rig.prompts().last().unwrap().contains("dirty_tree"));
    run_git(&rig.repo, &["checkout", "--", "src_a.rs"]);

    // Live agent in project -> live_agent
    *rig.host.sessions.lock().unwrap() = vec![SessionInfo {
        id: "gs1".into(),
        program: "gentle-shell".into(),
        title: "t".into(),
        cwd: rig.repo.to_string_lossy().into_owned(),
        linked_session_id: Some("radar-1".into()),
        started_ms: 1,
        alive: true,
        exit_code: None,
        idle_ms: None,
        agents: vec![],
    }];
    rig.aether.snapshot.refresh();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while rig.aether.snapshot.get().terminals.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let live_call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![live_call, r#"{"say":"agente vivo"}"#.to_owned()]);
    rig.aether.say("edita con agente").unwrap();
    assert!(rig.prompts().last().unwrap().contains("live_agent"));
}

#[test]
fn file_changed_between_proposal_and_yes_is_refused_without_writing() {
    let rig = setup_rig(&[], true);
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 5;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("cambia x").unwrap();

    // External modification after proposal, before "sí".
    std::fs::write(rig.repo.join("src_a.rs"), "fn alpha() {\n    let x = 1;\n    let y = 999;\n}\n").unwrap();
    let turn2 = rig.aether.say("sí").unwrap();
    assert!(turn2.reply.contains("changed_since_proposal"), "{}", turn2.reply);
    let disk = std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap();
    assert!(disk.contains("let x = 1;") && disk.contains("let y = 999;"));
}

#[test]
fn crlf_and_utf8_bom_are_preserved_end_to_end() {
    let rig = setup_rig(&[], true);
    let crlf_path = rig.repo.join("win.txt");
    let mut initial = vec![0xEF, 0xBB, 0xBF];
    initial.extend_from_slice(b"uno\r\ndos\r\ntres\r\n");
    std::fs::write(&crlf_path, &initial).unwrap();
    run_git(&rig.repo, &["add", "win.txt"]);
    run_git(&rig.repo, &["commit", "-m", "win"]);

    let call = edit_call_json(&rig.repo, "win.txt", "dos", "DOS");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("cambia dos").unwrap();
    rig.aether.say("sí").unwrap();

    let after = std::fs::read(&crlf_path).unwrap();
    let mut expected = vec![0xEF, 0xBB, 0xBF];
    expected.extend_from_slice(b"uno\r\nDOS\r\ntres\r\n");
    assert_eq!(after, expected);
}

#[test]
fn switch_off_forbids_writes_and_asks_to_turn_it_on_and_read_only_host_refuses_edit_file() {
    let rig_off = setup_rig(&[], false);
    let audit_before = rig_off.memory.audit_list(50).len();
    let call = edit_call_json(&rig_off.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig_off.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"apagado"}"#.to_owned()]);
    rig_off.aether.say("edita").unwrap();

    let prompt = &rig_off.prompts()[0];
    assert!(!prompt.contains("AUTONOMY CONTRACT"));
    assert!(prompt.contains("\"tool\":\"edit_file\"") && prompt.contains("switch_off"), "the model can call it, and knows the user is asked");
    assert_eq!(rig_off.prompts().len(), 1, "the turn stops at the question");
    assert_eq!(rig_off.confirms().len(), 1);
    assert!(std::fs::read_to_string(rig_off.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));
    assert_eq!(rig_off.memory.audit_list(50).len(), audit_before);
    rig_off.aether.say("no").unwrap();
    assert!(!rig_off.aether.edits_enabled() && std::fs::read_to_string(rig_off.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));

    // Read-only access with edits == true refuses edit_file.
    let rig_plan = setup_rig(&[], true);
    rig_plan.aether.restrict_fixture(true);
    let call_plan = edit_call_json(&rig_plan.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig_plan.seq.replies.lock().unwrap() = VecDeque::from(vec![call_plan, r#"{"say":"plan"}"#.to_owned()]);
    rig_plan.aether.say("edita en plan").unwrap();
    assert!(rig_plan.prompts()[0].contains("read_only_host") && rig_plan.prompts()[0].contains("this service is read-only"));
    assert!(rig_plan.confirms().is_empty());
    assert!(std::fs::read_to_string(rig_plan.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));
}

// Live test of 2026-12-25: «arregla tú mismo los tests», «sí», «sí» and «sí» were each answered with «activa la edición en
// los ajustes». One «sí» turns it on, the request goes on by itself, and the edit still asks for its own.
#[test]
fn a_yes_to_turning_edits_on_goes_on_with_the_request_and_the_edit_still_asks() {
    let rig = setup_rig(&[], false);
    let edit = || edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    let written = || std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit(), edit(), r#"{"say":"Listo: x vale 2."}"#.to_owned()]);
    rig.aether.say("arregla x tú mismo").unwrap();
    assert!(!rig.aether.edits_enabled() && !written(), "nothing is on nor written before the yes");
    rig.aether.say("sí").unwrap();
    assert!(rig.aether.edits_enabled());
    assert!(!written(), "turning it on writes nothing");
    assert_eq!(rig.confirms().len(), 2, "the edit asks for its own yes");
    assert!(rig.prompts()[1].contains("arregla x tú mismo") && rig.prompts()[1].contains("AUTONOMY CONTRACT"), "the same request goes on, with the edits' rules");
    rig.aether.say("sí").unwrap();
    assert!(written());
}

// With an answer asked next to the fix, the turn after the yes could only read: edits stayed on and nothing was fixed.
#[test]
fn turning_edits_on_for_a_fix_with_an_answer_behind_it_still_makes_the_fix() {
    let rig = setup_rig(&[], false);
    let edit = || edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit(), edit(), r#"{"say":"Cambié x a 2."}"#.to_owned()]);
    rig.aether.say("arregla x tú mismo y dime qué cambiaste").unwrap();
    rig.aether.say("sí").unwrap();
    assert!(rig.aether.edits_enabled());
    assert_eq!(rig.confirms().len(), 2, "the edit asks for its own yes");
    let reply = rig.aether.say("sí").unwrap().reply;
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 2;") && reply.contains("Cambié x a 2."), "{reply}");
}

// A «sí» to a list of launches is not a yes to take back an edit the list said nothing about.
#[test]
fn a_listed_launch_that_would_take_back_an_edit_waits_for_its_own_answer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("local.rs"), "SYNTHETIC_BODY").unwrap();
    let launch = |slug: &str| serde_json::json!({"tool":"dispatch_mission","args":{"repo":repo,"program":"claude","slug":slug,"task":format!("Improve {slug}"),
        "handoff":{"objective":format!("Improve {slug}"),"context":"CONTEXT","constraints":"Preserve API","format":"Report","plan":"Update","acceptance":"Tests pass"}}});
    let proposal = serde_json::json!({"calls":[launch("one"), launch("two")]}).to_string();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let rig = rig_with_runner(root.clone(), repo.clone(), root.join("checkpoints"), &[&proposal], true, runner);
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(root.join("agent-radar")));
    let dir = root.join("checkpoints/tui/1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backup"), "\u{feff}original\r\n").unwrap();
    let manifest = super::checkpoint::Manifest { turn_id: 1, project: repo.to_string_lossy().into_owned(), files: vec![
        super::checkpoint::ManifestEntry { path: "local.rs".into(), backup: "backup".into(), hash_before: "b".repeat(40), hash_after: "c".repeat(40), ..Default::default() }
    ], ..Default::default() };
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    rig.aether.enable_launch_selection();
    let proposed = rig.aether.say("lanza las dos mejoras").unwrap().reply;
    let view = rig.aether.launch_selection().unwrap_or_else(|| panic!("the picker is open: {proposed}"));
    rig.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    assert!(matches!(rig.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if what.contains("«two»")), "both are on the card");
    let reply = rig.aether.say("sí, conserva").unwrap().reply;
    assert!(reply.starts_with("Hecho."), "{reply}");
    assert_eq!(std::fs::read_to_string(repo.join("local.rs")).unwrap(), "SYNTHETIC_BODY", "{reply}");
    assert!(rig.aether.launch_approval().is_some(), "the second asks for its own answer: {reply}");
}

// The same live test: the check that failed on the way to «arregla los tests» ended the request there.
#[test]
fn a_check_that_fails_on_the_way_to_a_fix_goes_on_with_it_and_one_that_was_the_request_ends() {
    for (asked, turns) in [("arregla los tests tú mismo", 2), ("corre los tests", 1)] {
        let rig = setup_rig(&[], true);
        rig.aether.mock_check_failure.store(true, std::sync::atomic::Ordering::SeqCst);
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "node --test"), r#"{"say":"Falla el envío: lo corrijo ahora."}"#.to_owned()]);
        rig.aether.say(asked).unwrap();
        let reply = rig.aether.say("sí").unwrap().reply;
        assert_eq!(rig.prompts().len(), turns, "{asked}: {reply}");
        if turns == 2 { assert!(rig.prompts()[1].contains(asked) && rig.prompts()[1].contains("tool: run_command -> done") && reply.contains("lo corrijo ahora"), "{reply}"); }
    }
}

#[test]
fn a_third_failed_check_can_inform_the_next_step_without_forcing_a_mission() {
    let rig = setup_rig(&[], true);
    rig.aether.mock_check_failure.store(true, std::sync::atomic::Ordering::SeqCst);
    let check = run_call_json(&rig.repo, "node --test");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![
        check.clone(), check.clone(), check, r#"{"say":"Falló tres veces. Voy a revisar la configuración."}"#.into(),
    ]);
    let goal = "Arregla los tests tú mismo";
    rig.aether.say(goal).unwrap();
    for _ in 0..2 {
        rig.aether.say("sí").unwrap();
        assert!(rig.aether.question_expires().is_some());
    }
    let answer = rig.aether.say("sí").unwrap().reply;
    let prompts = rig.prompts();
    let last = prompts.last().unwrap();
    assert!(last.contains(goal) && last.contains("verification_failed"), "{answer}");
    assert!(!last.contains("The second verification failed. Propose dispatch_mission"));
    assert!(answer.contains("revisar la configuración") && rig.aether.question_expires().is_none(), "{answer}");
    assert!(!rig.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_dispatch_mission"));
}

// A spoken yes never turns them on, and neither does one given after read-only access came on.
#[test]
fn turning_edits_on_needs_a_typed_yes_outside_read_only_host() {
    let rig = setup_rig(&[], false);
    let ask = || {
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;"), r#"{"say":"ok"}"#.to_owned()]);
        rig.aether.say("arregla x tú mismo").unwrap();
    };
    ask();
    rig.aether.say_with("sí", true).unwrap();
    assert!(!rig.aether.edits_enabled());
    rig.aether.say("no").unwrap();
    ask();
    rig.aether.restrict_fixture(true);
    let _ = rig.aether.say("sí");
    assert!(!rig.aether.edits_enabled());
}

#[test]
fn post_commit_or_manual_user_edit_is_protected_as_dirty_tree_and_never_resurrected_in_ledger() {
    // Part A: AETHER edits src_a.rs, user commits, then user makes a manual uncommitted edit -> dirty_tree
    let rig = setup_rig(&[], true);
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("edita").unwrap();
    rig.aether.say("sí").unwrap();

    run_git(&rig.repo, &["add", "src_a.rs"]);
    run_git(&rig.repo, &["commit", "-m", "commit aether edit"]);

    std::fs::write(
        rig.repo.join("src_a.rs"),
        "fn alpha() {\n    let x = 99;\n    let y = 2;\n}\n",
    )
    .unwrap();

    let call_after_commit = edit_call_json(&rig.repo, "src_a.rs", "let x = 99;", "let x = 100;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call_after_commit, r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("edita tras commit").unwrap();
    assert!(
        rig.prompts().last().unwrap().contains("dirty_tree"),
        "post-commit manual edit must be protected as dirty_tree: {}",
        rig.prompts().last().unwrap()
    );
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 99;"));

    // Part B: AETHER edits src_b.rs, user edits src_b.rs on top without committing -> dirty_tree
    let call_b = edit_call_json(&rig.repo, "src_b.rs", "fn beta() -> i32 {\n    1\n}", "fn beta() -> i32 {\n    2\n}");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call_b]);
    rig.aether.say("edita b").unwrap();
    rig.aether.say("sí").unwrap();

    std::fs::write(
        rig.repo.join("src_b.rs"),
        "fn beta() -> i32 {\n    77\n}\n",
    )
    .unwrap();
    let call_b2 = edit_call_json(&rig.repo, "src_b.rs", "77", "88");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call_b2, r#"{"say":"ok"}"#.to_owned()]);
    rig.aether.say("edita b otra vez").unwrap();
    assert!(
        rig.prompts().last().unwrap().contains("dirty_tree"),
        "manual edit on top of AETHER edit must be protected as dirty_tree: {}",
        rig.prompts().last().unwrap()
    );
    assert!(std::fs::read_to_string(rig.repo.join("src_b.rs")).unwrap().contains("77"));
}

#[test]
fn turning_edits_off_cancels_pending_edit_and_prevalidation_refusal_hides_secret_paths() {
    let rig = setup_rig(&[], true);
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 9;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("propón cambio").unwrap();
    assert_eq!(rig.confirms().len(), 1);

    // Turning /edits off must cancel the pending Op::Edit so "sí" cannot apply it.
    rig.aether.set_edits_enabled(false).unwrap();
    let audit_before = rig.memory.audit_list(50).len();
    let turn2 = rig.aether.say("sí").unwrap();
    assert!(
        std::fs::read_to_string(rig.repo.join("src_a.rs"))
            .unwrap()
            .contains("let x = 1;"),
        "disk file must remain untouched after /edits off; reply={}",
        turn2.reply
    );
    assert!(
        !rig.memory
            .audit_list(50)
            .into_iter()
            .take(rig.memory.audit_list(50).len().saturating_sub(audit_before))
            .any(|a| a.action_kind == "aether_edit"),
        "no aether_edit audit row may be written after /edits off"
    );

    // Re-enable edits and test pre-validation refusal (ProjectNotAllowed) with a secret path.
    rig.aether.set_edits_enabled(true).unwrap();
    let outside = rig.root.join("outside_repo");
    std::fs::create_dir_all(&outside).unwrap();
    let secret_call = edit_call_json(&outside, "../../.ssh/id_rsa", "a", "b");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![secret_call, r#"{"say":"rechazado"}"#.to_owned()]);
    rig.aether.say("edita fuera").unwrap();

    let audit = rig.memory.audit_list(50);
    assert!(
        audit.iter().any(|a| a.action_kind == "aether_autonomy_decision" && a.payload.contains("project_not_allowed")),
        "expected project_not_allowed audit decision: {audit:?}"
    );
    assert!(
        !audit.iter().any(|a| {
            a.payload.contains(".ssh")
                || a.payload.contains("id_rsa")
                || a.target_session.as_deref().unwrap_or("").contains(".ssh")
        }),
        "secret path must never appear in audit: {audit:?}"
    );
}

#[test]
fn run_edit_checks_checkpoint_limit_before_writing_and_undo_audits_before_restoring() {
    let rig = setup_rig(&[], true);

    // Part A: Create a tracked file > 20 MiB with short leading lines so the diff fits in the card,
    // ensuring run_edit hits the 20 MiB checkpoint limit BEFORE touching disk.
    let big_path = rig.repo.join("big.txt");
    let big_content = format!("head\nctx1\nctx2\nctx3\nctx4\n{}\ntail\n", "a".repeat(20 * 1024 * 1024 + 64));
    std::fs::write(&big_path, &big_content).unwrap();
    run_git(&rig.repo, &["add", "big.txt"]);
    run_git(&rig.repo, &["commit", "-m", "big"]);

    let big_call = edit_call_json(&rig.repo, "big.txt", "head", "HEAD");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![big_call]);
    rig.aether.say("edita big").unwrap();
    let turn2 = rig.aether.say("sí").unwrap();
    assert!(
        turn2.reply.contains("20 MiB") && turn2.reply.contains("límite"),
        "expected checkpoint limit error, got: {}",
        turn2.reply
    );
    assert!(
        std::fs::read_to_string(&big_path).unwrap().starts_with("head\n"),
        "big.txt must remain untouched when checkpoint limit fails"
    );

    // Part B: Normal edit + /undo verifies aether_undo audit row with execution_status == "ok".
    let ok_call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 42;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![ok_call]);
    rig.aether.say("edita normal").unwrap();
    rig.aether.say("sí").unwrap();
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 42;"));

    let undone = rig.aether.undo_exchange_with_files().unwrap();
    assert_eq!(undone.restored_files, vec![PathBuf::from("src_a.rs")]);
    assert!(std::fs::read_to_string(rig.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));

    let undo_row = rig
        .memory
        .audit_list(20)
        .into_iter()
        .find(|a| a.action_kind == "aether_undo")
        .expect("aether_undo audit row must exist");
    assert_eq!(undo_row.execution_status, "ok");
}

/// The project's own verification, committed: one node step that leaves `ran.txt` behind and exits with `code`.
fn declare_check(rig: &EditRig, code: u8) {
    std::fs::create_dir_all(rig.repo.join(".aether")).unwrap();
    std::fs::write(rig.repo.join("check.mjs"), format!("import fs from 'node:fs';\nfs.writeFileSync('ran.txt', 'ran');\nconsole.log('checked');\nprocess.exit({code});\n")).unwrap();
    std::fs::write(rig.repo.join(".aether/project.json"), r#"{"verify":{"quick":[{"run":"node check.mjs --all"}],"timeoutSecs":120}}"#).unwrap();
    run_git(&rig.repo, &["add", "."]);
    run_git(&rig.repo, &["commit", "-m", "declare the check"]);
}

#[test]
fn git_only_build_runs_on_the_pc_only_after_the_current_explicit_request_and_written_yes() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    declare_check(&rig, 0);
    let recipe = rig.repo.join(".aether/project.json");
    std::fs::write(&recipe, r#"{"build":{"steps":[{"run":"node check.mjs --build"}],"timeoutSecs":120}}"#).unwrap();
    rig.memory.cloud_enable_for_test(&rig.repo);
    let call = run_call_json(&rig.repo, "build");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call.clone()]);
    rig.aether.say("quiero recompilar en local").unwrap();
    let cards = rig.confirms();
    let [AetherEvent::Confirm { title, what, parts, .. }] = cards.as_slice() else { panic!("{cards:?}") };
    assert_eq!(title, "aether_run");
    assert!(what.contains("este PC") && what.contains("node check.mjs --build"), "{what}");
    assert!(parts.iter().any(|p| p.text.contains("git-only") && p.text.contains("una sola vez")));
    assert!(!rig.repo.join("ran.txt").exists());
    rig.aether.say_with("sí", true).unwrap();
    assert!(!rig.repo.join("ran.txt").exists(), "voice is not written confirmation");
    let result = rig.aether.say("sí").unwrap();
    assert!(result.reply.contains("compilación local completada"), "{}", result.reply);
    assert_eq!(std::fs::read_to_string(rig.repo.join("ran.txt")).unwrap(), "ran");
    assert!(rig.memory.cloud_git_only(&rig.repo));
    assert!(rig.memory.audit_list(20).iter().any(|e| e.approved_by_user && e.action_kind == "aether_run"
        && e.execution_status == "ok" && e.payload.contains("node check.mjs --build")));
    assert!(rig.aether.current_turn_tools().unwrap().iter()
        .any(|tool| tool.tool == "run_command" && tool.ok && tool.detail == "build"));
    assert!(rig.memory.cloud_projects().unwrap()[0].batch.is_none());
    rig.clear_events();
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"sin permiso","calls":[]}"#.into()]);
    rig.aether.say("compila").unwrap();
    assert!(rig.confirms().is_empty());
}

#[test]
fn git_only_check_needs_explicit_local_intent_and_refuses_a_changed_recipe() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    declare_check(&rig, 0);
    rig.memory.cloud_enable_for_test(&rig.repo);
    let call = run_call_json(&rig.repo, "verify.quick");
    for request in ["verifica", "falló la nube", "no verifiques en local", "recompila en local"] {
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call.clone(), r#"{"say":"sin permiso","calls":[]}"#.into()]);
        rig.aether.say(request).unwrap();
        assert!(rig.confirms().is_empty(), "{request}");
        assert!(!rig.repo.join("ran.txt").exists());
    }
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call.clone()]);
    rig.aether.say("verifica en local").unwrap();
    assert_eq!(rig.confirms().len(), 1);
    rig.aether.say("no").unwrap();
    assert!(!rig.repo.join("ran.txt").exists());
    rig.clear_events();
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("verifica en mi PC").unwrap();
    assert_eq!(rig.confirms().len(), 1);
    std::fs::write(rig.repo.join(".aether/project.json"), r#"{"verify":{"quick":[{"run":"node check.mjs changed"}]}}"#).unwrap();
    rig.aether.say("sí").unwrap();
    assert!(!rig.repo.join("ran.txt").exists());
    assert!(rig.memory.cloud_git_only(&rig.repo));
}

#[test]
fn changing_the_project_record_after_a_local_confirmation_card_requires_a_new_request() {
    let rig = setup_rig(&[], true);
    declare_check(&rig, 0);
    rig.memory.cloud_enable_for_test(&rig.repo);
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "verify.quick")]);
    rig.aether.say("verifica localmente").unwrap();
    assert_eq!(rig.confirms().len(), 1);
    let mut changed = rig.memory.cloud_projects().unwrap().remove(0);
    changed.enabled = false;
    rig.memory.cloud_store(&mut changed).unwrap();
    rig.aether.say("sí").unwrap();
    assert!(!rig.repo.join("ran.txt").exists());
}

#[test]
fn a_fresh_local_verification_does_not_approve_a_cloud_run_or_relax_branch_protection() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    declare_check(&rig, 0);
    rig.memory.cloud_enable_for_test(&rig.repo);
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "verify.quick")]);
    rig.aether.say("ejecuta las pruebas en local").unwrap();
    assert_eq!(rig.confirms().len(), 1);
    assert!(!rig.repo.join("ran.txt").exists());
    let result = rig.aether.say("sí").unwrap();
    assert!(result.reply.contains("verificado en este PC"), "{}", result.reply);
    assert!(rig.repo.join("ran.txt").exists());
    assert!(rig.memory.cloud_projects().unwrap()[0].batch.is_none());
    assert!(crate::aether::cloud_policy::local_execution_refusal(&rig.aether, &rig.repo, "integrar ramas").is_some());
}

#[test]
fn a_micro_edit_closes_verified_with_the_check_the_project_declares() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    declare_check(&rig, 0);
    let edit = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit, run_call_json(&rig.repo, "verify.quick")]);
    rig.aether.say("corrige x en src_a.rs").unwrap();
    assert!(rig.prompts()[0].contains("Project checks for run_command: verify.quick.\n"), "{}", rig.prompts()[0]);
    rig.clear_events();
    let edited = rig.aether.say("sí").unwrap();
    assert!(!edited.reply.contains("verificado:"), "{}", edited.reply);
    let confirms = rig.confirms();
    let [AetherEvent::Confirm { title, what, danger, parts, .. }] = confirms.as_slice() else { panic!("one card for the check: {confirms:?}") };
    assert_eq!((title.as_str(), danger.len()), ("aether_run", 0));
    assert!(what.contains("verify.quick") && what.contains("1. node check.mjs --all") && what.contains("límite 2 min"), "{what}");
    assert!(parts.iter().any(|p| p.label.contains(".aether/project.json") && p.text == "1. node check.mjs --all"), "{parts:?}");
    assert!(!rig.repo.join("ran.txt").exists(), "nothing runs before the yes");

    let checked = rig.aether.say("sí").unwrap();
    assert!(checked.reply.contains("verificado: verify.quick (node check.mjs --all)"), "{}", checked.reply);
    assert!(rig.repo.join("ran.txt").exists());
    let audit = rig.memory.audit_list(20);
    assert!(audit.iter().any(|a| a.action_kind == "aether_run" && a.approved_by_user && a.execution_status == "ok" && a.payload.contains("verify.quick: node check.mjs --all")), "{audit:?}");
    let tools = rig.aether.current_turn_tools().unwrap();
    assert!(tools.iter().any(|t| t.tool == "run_command" && t.ok && t.detail == "verify.quick"), "{tools:?}");
}

#[test]
fn a_declared_check_that_fails_is_never_called_verified_and_counts_like_any_other() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    declare_check(&rig, 1);
    for round in 1..=3 {
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "node check.mjs --all")]);
        rig.aether.say("verifica").unwrap();
        let reply = rig.aether.say("sí").unwrap().reply;
        assert!(reply.contains("verificación fallida:") && !reply.contains("verificado:"), "{reply}");
        assert_eq!(reply.contains("verification_failed"), round == 3, "{reply}");
    }
}

#[test]
fn only_the_confirmed_steps_run_and_the_model_cannot_rewrite_them() {
    let rig = setup_rig(&[], true);
    declare_check(&rig, 0);
    // The file changes while the question waits: the yes was for other steps.
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "verify.quick")]);
    rig.aether.say("verifica").unwrap();
    std::fs::write(rig.repo.join(".aether/project.json"), r#"{"verify":{"quick":[{"run":"node check.mjs --other"}]}}"#).unwrap();
    let reply = rig.aether.say("sí").unwrap().reply;
    assert!(reply.contains("changed_since_proposal") && !reply.contains("verificado:"), "{reply}");
    assert!(!rig.repo.join("ran.txt").exists());
    run_git(&rig.repo, &["checkout", "--", ".aether/project.json"]);

    // A micro edit of the declaration is delegated, never proposed.
    rig.clear_events();
    let edit = edit_call_json(&rig.repo, ".aether/project.json", "--all", "--none");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit, r#"{"say":"no puedo"}"#.to_owned()]);
    rig.aether.say("cambia la verificación").unwrap();
    assert!(rig.confirms().is_empty() && rig.prompts().last().unwrap().contains("category"), "{}", rig.prompts().last().unwrap());

    // Anything else is refused as before, and the refusal names what the project does declare.
    for (command, said) in [("node check.mjs --other", "usa verify.quick"), ("verify.full", "no declara verify.full")] {
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, command), r#"{"say":"no"}"#.to_owned()]);
        rig.aether.say("ejecuta").unwrap();
        assert!(rig.confirms().is_empty(), "{command}");
        assert!(rig.prompts().last().unwrap().contains(said), "{command}: {}", rig.prompts().last().unwrap());
    }
}

fn run_call_json(folder: &Path, command: &str) -> String {
    serde_json::json!({
        "say": "propongo verificar",
        "calls": [{
            "tool": "run_command",
            "args": {
                "folder": folder.to_string_lossy(),
                "command": command,
            }
        }]
    })
    .to_string()
}

#[cfg(windows)]
#[test]
fn one_chat_confirmation_covers_a_named_small_change_and_its_exact_check() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    for mode in ["edit", "create", "decline", "stale", "invalid", "fails"] {
        let r = setup_rig(&[], true);
        let path = if mode == "create" { "new.txt" } else { "src_a.rs" };
        let test = "node --test check.test.mjs";
        let code = if mode == "fails" { 1 } else { 0 };
        std::fs::write(r.repo.join("check.test.mjs"), format!(
            "import fs from 'node:fs'; if (!fs.readFileSync('{path}', 'utf8').includes('42')) process.exit(2); fs.writeFileSync('checked.txt','ran'); process.exit({code});"
        )).unwrap();
        run_git(&r.repo, &["add", "check.test.mjs"]);
        run_git(&r.repo, &["commit", "-m", "fixture check"]);
        let mut call = if mode == "create" {
            serde_json::json!({"calls":[{"tool":"write_file","args":{"folder":r.repo, "path":path, "content":"42\n"}}]})
        } else {
            serde_json::from_str::<serde_json::Value>(&edit_call_json(&r.repo, path, "let x = 1;", "let x = 42;")).unwrap()
        };
        call["calls"][0]["args"]["check"] = serde_json::json!(if mode == "invalid" { "node --test check.test.mjs; type .env" } else { test });
        *r.seq.replies.lock().unwrap() = VecDeque::from(vec![call.to_string(), r#"{"say":"Revisa el resultado de la prueba."}"#.into()]);
        let question = r.aether.say("Cambia el valor a 42 y compruébalo con el test de Node").unwrap().reply;
        assert!(!r.repo.join("checked.txt").exists());
        let changed = || std::fs::read_to_string(r.repo.join(path)).unwrap_or_default().contains("42");
        assert!(!changed());
        if mode == "invalid" {
            assert!(r.confirms().is_empty() && r.aether.question_expires().is_none());
            continue;
        }
        assert!(matches!(&r.confirms()[..], [AetherEvent::Confirm { parts, question, .. }]
            if question.contains(test) && parts.iter().any(|p| p.text.contains(test)) && parts.iter().any(|p| p.text.contains("42"))),
            "{mode}: {question}; cards: {}; {:?}", r.confirms().len(), r.prompts().last().map(|p| p.lines().rev().take(3).collect::<Vec<_>>()));
        if mode == "stale" { std::fs::write(r.repo.join(path), "user changes\n").unwrap(); }
        let answer = r.aether.say(if mode == "decline" { "no" } else { "sí" }).unwrap().reply;
        let executed = !matches!(mode, "decline" | "stale");
        assert_eq!(changed(), executed, "{mode}: {answer}");
        assert_eq!(r.repo.join("checked.txt").is_file(), executed, "{mode}: {answer}");
        assert!(r.aether.question_expires().is_none() && r.confirms().len() == 1, "{mode}: {answer}");
        let log = r.memory.audit_list(40);
        let runs = log.iter().filter(|row| row.action_kind == "aether_run").collect::<Vec<_>>();
        assert_eq!(runs.len(), usize::from(executed));
        if executed {
            assert!(runs[0].approved_by_user && runs[0].payload.contains(test));
            assert_eq!(runs[0].execution_status, if code == 0 { "ok" } else { "failed" });
            assert_eq!(answer.contains("verificado: node --test check.test.mjs"), code == 0, "{answer}");
        }
    }
}

#[cfg(windows)]
#[test]
fn typo_edit_plus_node_test_takes_two_cards_and_ends_verified() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    std::fs::write(
        rig.repo.join("pass.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('ok', () => { assert.equal(1 + 1, 2); });\n",
    )
    .unwrap();
    run_git(&rig.repo, &["add", "pass.test.mjs"]);
    run_git(&rig.repo, &["commit", "-m", "add pass test"]);

    let edit_call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 42;");
    let run_call = run_call_json(&rig.repo, "node --test pass.test.mjs");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit_call, run_call]);

    // Card 1: Op::Edit
    rig.aether.say("cambia x a 42 y verifica").unwrap();
    let confirms1 = rig.confirms();
    assert_eq!(confirms1.len(), 1);
    assert!(matches!(&confirms1[0], AetherEvent::Confirm { title, .. } if title == "aether_edit"));

    // User approves edit -> post-"sí" continuation enters think() and produces Card 2: Op::Run
    rig.clear_events();
    let turn2 = rig.aether.say("sí").unwrap();
    assert!(turn2.reply.contains("node --test pass.test.mjs"), "{}", turn2.reply);
    let confirms2 = rig.confirms();
    assert_eq!(confirms2.len(), 1);
    let AetherEvent::Confirm { title, parts, .. } = &confirms2[0] else {
        panic!("expected Op::Run Confirm");
    };
    assert_eq!(title, "aether_run");
    assert!(parts.iter().any(|p| p.text.contains("node --test pass.test.mjs")));

    // User approves run_command -> runs real node --test and ends with verificado: ...
    let turn3 = rig.aether.say("sí").unwrap();
    assert!(
        turn3.reply.ends_with("verificado: node --test pass.test.mjs"),
        "expected verified footer, got: {}",
        turn3.reply
    );

    let audit = rig.memory.audit_list(10);
    let run_row = audit
        .iter()
        .find(|a| a.action_kind == "aether_run")
        .expect("aether_run audit row must exist");
    assert_eq!(run_row.execution_status, "ok");
    assert!(run_row.approved_by_user);
    assert!(run_row.payload.contains("node --test pass.test.mjs"), "{}", run_row.payload);
}

#[cfg(windows)]
#[test]
fn three_consecutive_failed_checks_trigger_verification_failed_and_escalate_subsequent_edit() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    std::fs::write(
        rig.repo.join("fail.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('bad', () => { assert.equal(1, 2); });\n",
    )
    .unwrap();
    run_git(&rig.repo, &["add", "fail.test.mjs"]);
    run_git(&rig.repo, &["commit", "-m", "add fail test"]);

    // The first two: report verificación fallida without verification_failed escalation
    for asked in ["corre el test", "corre el test otra vez"] {
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "node --test fail.test.mjs")]);
        rig.aether.say(asked).unwrap();
        let early = rig.aether.say("sí").unwrap();
        assert!(early.reply.contains("verificación fallida:"), "{}", early.reply);
        assert!(!early.reply.contains("verification_failed"), "{}", early.reply);
    }

    // 3rd consecutive failing check: triggers verification_failed + /undo or /mission suggestion
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call_json(&rig.repo, "node --test fail.test.mjs")]);
    rig.aether.say("corre el test una vez más").unwrap();
    let third = rig.aether.say("sí").unwrap();
    assert!(third.reply.contains("verificación fallida:"), "{}", third.reply);
    assert!(third.reply.contains("verification_failed"), "{}", third.reply);
    assert!(third.reply.contains("/undo") && third.reply.contains("/mission"), "{}", third.reply);

    let audit = rig.memory.audit_list(15);
    assert!(
        audit.iter().any(|a| {
            a.action_kind == "aether_autonomy_decision"
                && a.payload.contains("\"reason\":\"verification_failed\"")
                && a.payload.contains("\"tier\":\"delegate\"")
        }),
        "expected verification_failed audit decision: {audit:?}"
    );

    // Subsequent edit_file must also be escalated with verification_failed
    let edit_call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![edit_call, r#"{"say":"escalado"}"#.to_owned()]);
    rig.clear_events();
    rig.aether.say("intenta editar").unwrap();
    assert!(rig.confirms().is_empty());
    assert!(
        rig.prompts().last().unwrap().contains("verification_failed"),
        "expected verification_failed in prompt: {}",
        rig.prompts().last().unwrap()
    );
}

#[test]
fn run_command_refuses_disallowed_commands_and_read_only_host_and_asks_first_with_the_switch_off() {
    let rig = setup_rig(&[], true);
    for bad_cmd in ["echo hi", "cargo clippy --fix", "powershell -c whoami"] {
        let call = run_call_json(&rig.repo, bad_cmd);
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"rechazado"}"#.to_owned()]);
        rig.clear_events();
        rig.aether.say(&format!("ejecuta {bad_cmd}")).unwrap();
        assert!(rig.confirms().is_empty(), "unexpected confirm for {bad_cmd}");
        let last_prompt = rig.prompts().pop().unwrap();
        assert!(
            last_prompt.contains("solo comandos de verificación permitidos"),
            "expected allowlist refusal for {bad_cmd}, got: {last_prompt}"
        );
    }
    let audit = rig.memory.audit_list(20);
    assert!(
        audit.iter().any(|a| a.action_kind == "aether_autonomy_decision" && a.payload.contains("cargo clippy --fix")),
        "expected disallowed command in autonomy decision audit: {audit:?}"
    );

    // Read-only access with edits == true refuses run_command
    rig.aether.restrict_fixture(true);
    let plan_call = run_call_json(&rig.repo, "node --test");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![plan_call, r#"{"say":"plan"}"#.to_owned()]);
    rig.clear_events();
    rig.aether.say("corre test en plan").unwrap();
    assert!(rig.confirms().is_empty());
    assert!(
        rig.prompts().last().unwrap().contains("servicio de solo lectura"),
        "{}",
        rig.prompts().last().unwrap()
    );

    // Switch edits == false: run_command asks to turn it on, runs nothing and writes zero audit rows
    let rig_off = setup_rig(&[], false);
    let audit_before = rig_off.memory.audit_list(50).len();
    let off_call = run_call_json(&rig_off.repo, "node --test");
    *rig_off.seq.replies.lock().unwrap() = VecDeque::from(vec![off_call, r#"{"say":"apagado"}"#.to_owned()]);
    rig_off.aether.say("corre test apagado").unwrap();
    assert!(!rig_off.prompts()[0].contains("AUTONOMY CONTRACT"));
    assert!(rig_off.prompts()[0].contains("\"tool\":\"run_command\""));
    assert_eq!((rig_off.prompts().len(), rig_off.confirms().len()), (1, 1));
    assert_eq!(rig_off.memory.audit_list(50).len(), audit_before);
}

#[test]
fn advisory_a1_subdirectory_cwd_sees_parent_repo_ledger_and_live_agents_in_autonomy_status_line() {
    let rig = setup_rig(&[], true);
    let sub = rig.repo.join("src");
    std::fs::create_dir_all(&sub).unwrap();

    // Perform one approved edit at repo root so ledger has src_a.rs pending
    let call = edit_call_json(&rig.repo, "src_a.rs", "let x = 1;", "let x = 10;");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"listo"}"#.to_owned()]);
    rig.aether.say("edita src_a").unwrap();
    rig.aether.say("sí").unwrap();

    // Session opened in subdirectory repo/src with idle/non-alive terminal still sees parent repo ledger
    let idle_sub = SessionInfo {
        id: "gs-sub".into(),
        program: "claude".into(),
        title: "sub".into(),
        cwd: sub.to_string_lossy().into_owned(),
        linked_session_id: None,
        started_ms: 1,
        alive: false,
        exit_code: Some(0),
        idle_ms: None,
        agents: vec![],
    };
    // The radar names a hosted terminal's row `t-<id>` (ebf4bcf); a bare id is a session id.
    let line_ledger = rig
        .aether
        .autonomy_status_line(Some("t-gs-sub"), &[idle_sub])
        .expect("status line");
    assert!(
        line_ledger.contains("src_a.rs"),
        "expected parent repo ledger in status line from subdir cwd: {line_ledger}"
    );

    // Live agent in subdirectory repo/src is also detected for parent repo
    let live_sub = SessionInfo {
        id: "gs-live".into(),
        program: "claude".into(),
        title: "live".into(),
        cwd: sub.to_string_lossy().into_owned(),
        linked_session_id: None,
        started_ms: 1,
        alive: true,
        exit_code: None,
        idle_ms: None,
        agents: vec![],
    };
    let line_live = rig
        .aether
        .autonomy_status_line(Some("t-gs-live"), &[live_sub])
        .expect("status line");
    assert!(line_live.contains("T3 · delegar"), "{line_live}");
    assert!(line_live.contains("agentes vivos: 1"), "{line_live}");
    assert!(line_live.contains("motivo: live_agent"), "{line_live}");
}

#[test]
fn run_command_refuses_non_git_folder_redacts_secret_paths_and_cancels_on_edits_off_and_voice() {
    let rig = setup_rig(&[], true);

    // B2: non-git allowed folder must be refused with not_git
    let non_git = rig.root.join("plain_dir");
    std::fs::create_dir_all(&non_git).unwrap();
    rig.memory
        .aether_add_root(&rig.root.to_string_lossy(), 1)
        .unwrap();
    let call_non_git = run_call_json(&non_git, "node --test");
    *rig.seq.replies.lock().unwrap() =
        VecDeque::from(vec![call_non_git, r#"{"say":"no git"}"#.to_owned()]);
    rig.clear_events();
    rig.aether.say("corre test sin git").unwrap();
    assert!(rig.confirms().is_empty(), "non-git folder must not confirm Op::Run");
    assert!(
        rig.prompts().last().unwrap().contains("not_git"),
        "expected not_git refusal: {}",
        rig.prompts().last().unwrap()
    );

    // B4: secret path in rejected command must not leak into audit payload
    let secret_cmd = run_call_json(&rig.repo, "cat ../../.ssh/id_rsa");
    *rig.seq.replies.lock().unwrap() =
        VecDeque::from(vec![secret_cmd, r#"{"say":"bloqueado"}"#.to_owned()]);
    rig.aether.say("lee clave").unwrap();
    let audit = rig.memory.audit_list(20);
    assert!(
        !audit
            .iter()
            .any(|a| a.payload.contains(".ssh") || a.payload.contains("id_rsa")),
        "secret path leaked into audit: {audit:?}"
    );

    // Pending Op::Run rejects voice "sí" with accurate copy and is cancelled by /edits off
    let ok_call = run_call_json(&rig.repo, "node --test");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![ok_call]);
    rig.clear_events();
    rig.aether.say("corre test").unwrap();
    assert_eq!(rig.confirms().len(), 1);

    let voice_turn = rig.aether.say_with("sí", true).unwrap();
    assert!(
        voice_turn.reply.contains("teclado") && voice_turn.reply.contains("comprobaciones"),
        "{}",
        voice_turn.reply
    );

    rig.aether.set_edits_enabled(false).unwrap();
    let audit_before = rig.memory.audit_list(50).len();
    rig.aether.say("sí").unwrap();
    assert!(
        !rig.memory
            .audit_list(50)
            .into_iter()
            .take(rig.memory.audit_list(50).len().saturating_sub(audit_before))
            .any(|a| a.action_kind == "aether_run"),
        "pending Op::Run must not execute after /edits off"
    );
}

#[cfg(windows)]
#[test]
fn run_command_large_output_preserves_verified_footer_and_duration_in_say_event_and_history() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    std::fs::write(
        rig.repo.join("big.test.mjs"),
        "import test from 'node:test';\ntest('big', () => { for (let i = 0; i < 200; i++) console.log('line-' + i + '-' + 'x'.repeat(30)); });\n",
    )
    .unwrap();
    run_git(&rig.repo, &["add", "big.test.mjs"]);
    run_git(&rig.repo, &["commit", "-m", "add big test"]);

    let call = run_call_json(&rig.repo, "node --test big.test.mjs");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![call]);
    rig.aether.say("corre big").unwrap();
    rig.clear_events();
    let turn = rig.aether.say("sí").unwrap();

    let say_final = rig
        .events
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("final Say event");
    assert!(
        say_final.contains("verificado: node --test big.test.mjs"),
        "Say truncated footer: {say_final}"
    );
    assert!(say_final.contains("ms"), "expected duration_ms in output: {say_final}");
    assert!(
        turn.reply.contains("verificado: node --test big.test.mjs"),
        "{}",
        turn.reply
    );
    let last_hist = rig.aether.history().pop().expect("saved history turn");
    assert!(
        last_hist.text.contains("verificado: node --test big.test.mjs"),
        "history truncated footer: {}",
        last_hist.text
    );
}

#[test]
fn advisory_a3_edit_file_refuses_when_no_turn_id_persisted() {
    let rig = setup_rig(&[], true);
    // Call edit_file directly without going through say_scoped_with_origin so current_turn_id is None
    let call = crate::aether::protocol::Call {
        tool: "edit_file".into(),
        args: serde_json::json!({
            "folder": rig.repo.to_string_lossy(),
            "path": "src_a.rs",
            "edits": [{"old": "let x = 1;", "new": "let x = 2;"}]
        }),
    };
    rig.aether.turn_edits.store(true, std::sync::atomic::Ordering::SeqCst);
    let out = rig.aether.run_tool(&call, 4_000);
    match out {
        crate::aether::ToolOutcome::Result(text) => {
            assert!(text.contains("no_conversation"), "expected no_conversation refusal: {text}");
        }
        crate::aether::ToolOutcome::Ask(q) => panic!("expected refusal, got Ask({q:?})"),
    }
}

#[cfg(windows)]
#[test]
fn run_command_long_summary_preserves_footers_on_pass_and_third_fail() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    std::fs::write(
        rig.repo.join("long_summary_pass.test.mjs"),
        "import test from 'node:test';\ntest('s', () => { for (let i = 0; i < 30; i++) console.log('test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; #' + i); });\n",
    )
    .unwrap();
    std::fs::write(
        rig.repo.join("long_summary_fail.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('f', () => { for (let i = 0; i < 15; i++) console.log('test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; #' + i); assert.fail('boom'); });\n",
    )
    .unwrap();
    run_git(&rig.repo, &["add", "long_summary_pass.test.mjs", "long_summary_fail.test.mjs"]);
    run_git(&rig.repo, &["commit", "-m", "add long summary tests"]);

    let pass_call = run_call_json(&rig.repo, "node --test long_summary_pass.test.mjs");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![pass_call]);
    rig.aether.say("corre pass largo").unwrap();
    rig.clear_events();
    rig.aether.say("sí").unwrap();
    let say_pass = rig
        .events
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("final Say on pass");
    assert!(
        say_pass.contains("verificado: node --test long_summary_pass.test.mjs"),
        "{say_pass}"
    );
    assert!(rig
        .aether
        .history()
        .pop()
        .unwrap()
        .text
        .contains("verificado: node --test long_summary_pass.test.mjs"));

    for _ in 0..3 {
        let fail_call = run_call_json(&rig.repo, "node --test long_summary_fail.test.mjs");
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![fail_call]);
        rig.aether.say("corre fail largo").unwrap();
        rig.clear_events();
        rig.aether.say("sí").unwrap();
    }
    let say_fail = rig
        .events
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("final Say on 3rd fail");
    assert!(say_fail.contains("verificación fallida:"), "{say_fail}");
    assert!(say_fail.contains("verification_failed"), "{say_fail}");
    let last_hist = rig.aether.history().pop().unwrap().text;
    assert!(last_hist.contains("verification_failed"), "{last_hist}");
}

#[test]
fn run_command_audit_redacts_secret_filenames_glued_to_shell_metacharacters() {
    let rig = setup_rig(&[], true);
    for bad_cmd in [
        "sh -c \"cat .env;echo ok\"",
        r#"sh -c "cat .env;OUT=../demo""#,
        "echo $(cat .env)",
        "cat server.key|head",
        "powershell -c \"type auth.json)\"",
    ] {
        let call = run_call_json(&rig.repo, bad_cmd);
        *rig.seq.replies.lock().unwrap() =
            VecDeque::from(vec![call, r#"{"say":"no"}"#.to_owned()]);
        rig.aether.say("intenta").unwrap();
    }
    let audit = rig.memory.audit_list(30);
    for forbidden in [".env", "server.key", "auth.json"] {
        assert!(
            !audit.iter().any(|a| a.payload.contains(forbidden)),
            "secret token `{forbidden}` leaked into audit: {audit:?}"
        );
    }
}

#[test]
fn a_folder_mission_with_a_handoff_is_not_told_to_commit_on_a_branch() {
    let root = std::env::temp_dir().join(format!("c7-folder-handoff-{}", uuid::Uuid::new_v4()));
    let folder = root.join("notas");
    std::fs::create_dir_all(&folder).unwrap();
    let args = serde_json::json!({"repo": folder.to_string_lossy(), "program": "claude", "slug": "notas", "isolation": "folder", "task": "Ordena las notas",
        "handoff": {"objective":"Ordena las notas","context":"Carpeta sin Git","constraints":"No borres nada","format":"Lista","plan":"Leer y ordenar","acceptance":"Notas ordenadas"}});
    let reply = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":args}]}).to_string();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let rig = rig_with_runner(root.clone(), folder.clone(), root.join("checkpoints"), &[&reply], true, runner);
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
    let base = root.join("agent-radar");
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(base.clone()));
    rig.aether.say("Ordena mis notas").unwrap();
    assert!(matches!(rig.confirms().as_slice(), [AetherEvent::Confirm { what, .. }] if what.contains("Sin worktree Git")), "{:?}", rig.confirms());
    assert!(rig.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let entry = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
    let md = std::fs::read_to_string(entry.path()).unwrap();
    assert!(!md.contains("en esta rama") && !md.contains("RAMA LISTA PARA INTEGRAR"), "{md}");
    assert!(md.contains("no ejecutes git init") && md.contains("resume qué archivos cambiaste"), "{md}");
    assert!(md.contains(super::handoff::TASK_DONE_INSTRUCTION), "{md}");
    assert!(!folder.join(".git").exists());
    let _ = std::fs::remove_dir_all(root);
}

/// The supervised chat still changes one file at a time, and leaves the rest to another agent.
#[test]
fn the_supervised_chat_neither_deletes_nor_renames_nor_creates_folders() {
    let rig = setup_rig(&[], true);
    for (tool, args, why) in [
        ("edit_file", serde_json::json!({"folder": rig.repo, "path": "src_a.rs", "delete": true}), "category"),
        ("edit_file", serde_json::json!({"folder": rig.repo, "path": "src_a.rs", "rename_to": "src_c.rs"}), "category"),
        ("write_file", serde_json::json!({"folder": rig.repo, "path": "nueva/a.txt", "content": "a\n"}), "path"),
    ] {
        *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![serde_json::json!({"calls":[{"tool": tool, "args": args}]}).to_string(), r#"{"say":"ok"}"#.to_owned()]);
        rig.aether.say("cambia src_a.rs").unwrap();
        assert!(rig.confirms().is_empty() && rig.prompts().last().unwrap().contains(&format!("] {why} (")), "{why}");
        assert!(rig.repo.join("src_a.rs").exists() && !rig.repo.join("src_c.rs").exists() && !rig.repo.join("nueva").exists());
    }
}

/// Without the picker the interactive chat asks nothing: a launch leaves its pending change where it is.
#[test]
fn an_interactive_launch_never_takes_a_pending_edit_back_by_itself() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("local.rs"), "SYNTHETIC_BODY").unwrap();
    let proposal = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{"repo":repo,"program":"claude","slug":"one","task":"Improve one",
        "handoff":{"objective":"Improve one","context":"CONTEXT"}}}]}).to_string();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let mut rig = rig_with_runner(root.clone(), repo.clone(), root.join("checkpoints"), &[&proposal, r#"{"say":"Lancé el agente."}"#], true, runner.clone());
    Arc::get_mut(&mut rig.aether).unwrap().host_access = crate::aether::HostAccess::Interactive;
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(root.join("agent-radar")));
    let dir = root.join("checkpoints/tui/1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backup"), "\u{feff}original\r\n").unwrap();
    let manifest = super::checkpoint::Manifest { turn_id: 1, project: repo.to_string_lossy().into_owned(), files: vec![
        super::checkpoint::ManifestEntry { path: "local.rs".into(), backup: "backup".into(), hash_before: "b".repeat(40), hash_after: "c".repeat(40), ..Default::default() }
    ], ..Default::default() };
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    let reply = rig.aether.say("lanza un agente que mejore el proyecto").unwrap().reply;
    assert!(runner.mission.lock().unwrap().is_some(), "{reply}");
    assert!(rig.confirms().is_empty());
    assert_eq!(std::fs::read_to_string(repo.join("local.rs")).unwrap(), "SYNTHETIC_BODY");
}

#[test]
fn interactive_picker_launch_preserves_uncommitted_prototype_and_skips_partial_diff_leak() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let proto = repo.join("design/jobs/proto.html");
    std::fs::create_dir_all(proto.parent().unwrap()).unwrap();
    std::fs::write(&proto, "<h1>Prototipo</h1>\n").unwrap();
    let proposal = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{"repo":repo,"program":"claude","slug":"unrelated","task":"Improve something else",
        "handoff":{"objective":"Improve something else","context":"CONTEXT"}}}]}).to_string();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let mut rig = rig_with_runner(root.clone(), repo.clone(), root.join("checkpoints"), &[&proposal], true, runner.clone());
    Arc::get_mut(&mut rig.aether).unwrap().host_access = crate::aether::HostAccess::Interactive;
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
    let base = root.join("agent-radar");
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(base.clone()));
    // Simulate a created file checkpoint recorded by an earlier interactive turn (`write_file`).
    let dir = root.join("checkpoints/tui/1");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = super::checkpoint::Manifest { turn_id: 1, project: repo.to_string_lossy().into_owned(), files: vec![
        super::checkpoint::ManifestEntry { path: "design/jobs/proto.html".into(), created: true, hash_after: "c".repeat(40), ..Default::default() }
    ], ..Default::default() };
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();

    rig.aether.enable_launch_selection();
    let proposed = rig.aether.say("lanza un agente para otra tarea").unwrap().reply;
    let view = rig.aether.launch_selection().unwrap_or_else(|| panic!("picker must open: {proposed}"));
    assert!(!view.facts.asks, "interactive launch must not force a revert prompt: {:?}", view.facts);
    assert!(!view.facts.also.iter().any(|f| f.contains("conservo mi cambio")), "{:?}", view.facts.also);
    rig.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    let approval = rig.aether.launch_approval().expect("staged launch approval");
    assert!(approval.settled_by(&view.id, &view.facts.danger), "picker choice must settle directly without extra revert card");
    let reply = rig.aether.launch_chosen(&view.id, &view.facts.danger, None).unwrap().reply;
    assert!(reply.starts_with("Hecho."), "{reply}");
    assert!(runner.mission.lock().unwrap().is_some());
    assert_eq!(std::fs::read_to_string(&proto).unwrap(), "<h1>Prototipo</h1>\n", "uncommitted prototype must remain intact");
    let entry = std::fs::read_dir(base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
    let md = std::fs::read_to_string(entry.path()).unwrap();
    assert!(!md.contains("design/jobs/proto.html") && !md.contains("## partial_diff"), "earlier prototype must not leak into unrelated handoff: {md}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn delegate_confirmation_yes_never_clobbers_already_kept_checkpoint() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests").join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("local.rs"), "SYNTHETIC_BODY").unwrap();
    let proposal = serde_json::json!({"calls":[{"tool":"dispatch_mission","args":{"repo":repo,"program":"claude","slug":"keep-flag","task":"Keep pre-set flag",
        "handoff":{"objective":"Keep pre-set flag","context":"CONTEXT"}}}]}).to_string();
    let runner = Arc::new(DelegationGit { root: root.clone(), mission: Mutex::new(None) });
    let rig = rig_with_runner(root.clone(), repo.clone(), root.join("checkpoints"), &[&proposal], true, runner.clone());
    rig.memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();
    rig.host.record_mission.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.aether.mock_mission_spawn.store(true, std::sync::atomic::Ordering::SeqCst);
    *rig.aether.handoff_store.lock().unwrap() = Some(super::handoff::HandoffStore::new(root.join("agent-radar")));
    let dir = root.join("checkpoints/tui/1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backup"), "\u{feff}original\r\n").unwrap();
    let manifest = super::checkpoint::Manifest { turn_id: 1, project: repo.to_string_lossy().into_owned(), files: vec![
        super::checkpoint::ManifestEntry { path: "local.rs".into(), backup: "backup".into(), hash_before: "b".repeat(40), hash_after: "c".repeat(40), ..Default::default() }
    ], ..Default::default() };
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();

    rig.aether.say("delega conservando").unwrap();
    {
        let mut slot = rig.aether.pending.lock().unwrap();
        let Some(crate::aether::Pending::Op { op: crate::aether::Op::Delegate(m), .. }) = slot.as_mut() else {
            panic!("expected pending Op::Delegate");
        };
        assert!(m.checkpoint.is_some());
        m.keep = true;
    }
    let reply = rig.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Hecho."), "{reply}");
    assert!(runner.mission.lock().unwrap().is_some());
    assert_eq!(std::fs::read_to_string(repo.join("local.rs")).unwrap(), "SYNTHETIC_BODY", "plain yes must never clobber an already-kept delegation");
    let _ = std::fs::remove_dir_all(root);
}
