use crate::aether::edit::checkpoint::CheckpointStore;
use crate::aether::workspace::SystemRunner;
use crate::aether::{Aether, AetherEvent, PartKind};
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

struct FakeHost {
    sessions: Mutex<Vec<SessionInfo>>,
}

impl Terminals for FakeHost {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(self.sessions.lock().unwrap().clone())
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(vec![ProgramInfo {
            id: "claude".into(),
            label: "Claude Code".into(),
            available: true,
            can_resume: true,
        }])
    }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), TermError> {
        Ok(())
    }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> {
        Ok(vec![])
    }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> {
        Ok("n".into())
    }
}

struct EditRig {
    aether: Arc<Aether>,
    seq: Arc<Seq>,
    host: Arc<FakeHost>,
    memory: Arc<Memory>,
    events: Arc<Mutex<Vec<AetherEvent>>>,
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

    let repo_str = repo.to_string_lossy().into_owned();
    let store = Arc::new(EventStore::new(100));
    let mut ev = AgentEvent::new(Agent::Claude, "radar-1", crate::collector::now_ms(), Kind::Prompt);
    ev.project = Some(repo_str.clone());
    store.push(ev);

    let seq = Arc::new(Seq {
        replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()),
        prompts: Mutex::new(Vec::new()),
    });
    let assistant = Arc::new(Assistant::new(store, seq.clone(), None, Limits::default()));
    let host = Arc::new(FakeHost {
        sessions: Mutex::new(Vec::new()),
    });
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
        Arc::new(SystemRunner),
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
        root,
        repo,
    }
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
fn switch_off_forbids_writes_keeps_prompt_identical_and_plan_mode_refuses_edit_file() {
    let rig_off = setup_rig(&[], false);
    let audit_before = rig_off.memory.audit_list(50).len();
    let call = edit_call_json(&rig_off.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig_off.seq.replies.lock().unwrap() = VecDeque::from(vec![call, r#"{"say":"apagado"}"#.to_owned()]);
    rig_off.aether.say("edita").unwrap();

    let prompt = &rig_off.prompts()[0];
    assert!(!prompt.contains("AUTONOMY CONTRACT"));
    assert!(!prompt.contains("\"tool\":\"edit_file\""));
    assert!(rig_off.prompts()[1].contains("switch_off"));
    assert!(std::fs::read_to_string(rig_off.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));
    assert_eq!(rig_off.memory.audit_list(50).len(), audit_before);

    // Plan mode with edits == true refuses edit_file.
    let rig_plan = setup_rig(&[], true);
    rig_plan.aether.set_plan_mode(true);
    let call_plan = edit_call_json(&rig_plan.repo, "src_a.rs", "let x = 1;", "let x = 2;");
    *rig_plan.seq.replies.lock().unwrap() = VecDeque::from(vec![call_plan, r#"{"say":"plan"}"#.to_owned()]);
    rig_plan.aether.say("edita en plan").unwrap();
    assert!(rig_plan.confirms().is_empty());
    assert!(std::fs::read_to_string(rig_plan.repo.join("src_a.rs")).unwrap().contains("let x = 1;"));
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

    // Part A: Create a tracked file > 5 MiB with short leading lines so the diff fits in the card,
    // ensuring run_edit hits the 5 MiB checkpoint limit BEFORE touching disk.
    let big_path = rig.repo.join("big.txt");
    let big_content = format!("head\nctx1\nctx2\nctx3\nctx4\n{}\ntail\n", "a".repeat(5 * 1024 * 1024 + 64));
    std::fs::write(&big_path, &big_content).unwrap();
    run_git(&rig.repo, &["add", "big.txt"]);
    run_git(&rig.repo, &["commit", "-m", "big"]);

    let big_call = edit_call_json(&rig.repo, "big.txt", "head", "HEAD");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![big_call]);
    rig.aether.say("edita big").unwrap();
    let turn2 = rig.aether.say("sí").unwrap();
    assert!(
        turn2.reply.contains("5 MiB") || turn2.reply.contains("límite"),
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
fn two_consecutive_failed_checks_trigger_verification_failed_and_escalate_subsequent_edit() {
    let _serial = super::TEST_RUN_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let rig = setup_rig(&[], true);
    std::fs::write(
        rig.repo.join("fail.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('bad', () => { assert.equal(1, 2); });\n",
    )
    .unwrap();
    run_git(&rig.repo, &["add", "fail.test.mjs"]);
    run_git(&rig.repo, &["commit", "-m", "add fail test"]);

    // 1st failing check: reports verificación fallida without verification_failed escalation
    let run_call1 = run_call_json(&rig.repo, "node --test fail.test.mjs");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call1]);
    rig.aether.say("corre el test").unwrap();
    let fail1 = rig.aether.say("sí").unwrap();
    assert!(fail1.reply.contains("verificación fallida:"), "{}", fail1.reply);
    assert!(!fail1.reply.contains("verification_failed"), "{}", fail1.reply);

    // 2nd consecutive failing check: triggers verification_failed + /undo or /mission suggestion
    let run_call2 = run_call_json(&rig.repo, "node --test fail.test.mjs");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![run_call2]);
    rig.aether.say("corre el test otra vez").unwrap();
    let fail2 = rig.aether.say("sí").unwrap();
    assert!(fail2.reply.contains("verificación fallida:"), "{}", fail2.reply);
    assert!(fail2.reply.contains("verification_failed"), "{}", fail2.reply);
    assert!(fail2.reply.contains("/undo") && fail2.reply.contains("/mission"), "{}", fail2.reply);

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
fn run_command_refuses_disallowed_commands_plan_mode_and_switch_off_with_identical_prompt() {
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

    // Plan mode with edits == true refuses run_command
    rig.aether.set_plan_mode(true);
    let plan_call = run_call_json(&rig.repo, "node --test");
    *rig.seq.replies.lock().unwrap() = VecDeque::from(vec![plan_call, r#"{"say":"plan"}"#.to_owned()]);
    rig.clear_events();
    rig.aether.say("corre test en plan").unwrap();
    assert!(rig.confirms().is_empty());
    assert!(
        rig.prompts().last().unwrap().contains("modo plan activo"),
        "{}",
        rig.prompts().last().unwrap()
    );

    // Switch edits == false refuses run_command, writes zero audit rows, and keeps prompt identical
    let rig_off = setup_rig(&[], false);
    let audit_before = rig_off.memory.audit_list(50).len();
    let off_call = run_call_json(&rig_off.repo, "node --test");
    *rig_off.seq.replies.lock().unwrap() = VecDeque::from(vec![off_call, r#"{"say":"apagado"}"#.to_owned()]);
    rig_off.aether.say("corre test apagado").unwrap();
    assert!(!rig_off.prompts()[0].contains("AUTONOMY CONTRACT"));
    assert!(!rig_off.prompts()[0].contains("\"tool\":\"run_command\""));
    assert!(rig_off.prompts()[1].contains("switch_off"));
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
    let line_ledger = rig
        .aether
        .autonomy_status_line(Some("gs-sub"), &[idle_sub])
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
        .autonomy_status_line(Some("gs-live"), &[live_sub])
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
fn run_command_long_summary_preserves_footers_on_pass_and_double_fail() {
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

    for _ in 0..2 {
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
        .expect("final Say on 2nd fail");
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
