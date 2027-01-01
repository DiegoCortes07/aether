use super::*;
use dispatch::worktree_tests::{temp_repo, TempRepo};

struct IsolatedGit;

impl workspace::Runner for IsolatedGit {
    fn run(&self, program: &str, args: &[String], cwd: &std::path::Path) -> Result<(i32, String), String> {
        if program != "git" { return Err("only fixture Git is available".into()); }
        Self::read(args, cwd)
    }

    fn run_readonly_git(&self, args: &[String], cwd: &std::path::Path) -> Result<(i32, String), String> {
        Self::read(args, cwd)
    }
}

impl IsolatedGit {
    fn read(args: &[String], cwd: &std::path::Path) -> Result<(i32, String), String> {
        let output = fixture_command(cwd).args(args).output().map_err(|_| "fixture Git could not run")?;
        Ok((output.status.code().unwrap_or(-1), String::from_utf8(output.stdout).map_err(|_| "fixture Git output was not UTF-8")?))
    }
}

pub(in crate::aether::tests) fn chat_with_project_merge(repo: &TempRepo) -> Rig {
    let call = process_merge_call(repo);
    let seq = Arc::new(Seq { replies: Mutex::new([call].into_iter().collect()), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner(seq.clone(), seq, AutonomySettings { enabled: true, edits: true, ..none() },
        Arc::new(IsolatedGit), |_, _| {});
    save_root(&r, &repo.root);
    r.aether.bind_conversation("merge-conflict");
    r
}

fn conflicting_branches(repo: &TempRepo) {
    // fixture_git suppresses the user's Git config. Use the same EOL policy
    // when the supervised real Git checks out the result on Windows.
    fixture_git(&repo.repo, &["config", "--local", "core.autocrlf", "false"]);
    std::fs::write(repo.repo.join("settings.ini"), "mode=shared\nbase=1\n").unwrap();
    fixture_git(&repo.repo, &["add", "--", "settings.ini"]);
    fixture_git(&repo.repo, &["commit", "-m", "base settings"]);
    fixture_git(&repo.repo, &["switch", "-c", "topic", "main"]);
    std::fs::write(repo.repo.join("settings.ini"), "mode=shared\nremote=1\n").unwrap();
    fixture_git(&repo.repo, &["commit", "-am", "topic settings"]);
    fixture_git(&repo.repo, &["switch", "main"]);
    std::fs::write(repo.repo.join("settings.ini"), "mode=shared\nlocal=1\n").unwrap();
    fixture_git(&repo.repo, &["commit", "-am", "main settings"]);
}

fn process_merge_call(repo: &TempRepo) -> String {
    one_call("project_process", serde_json::json!({"folder":repo.repo,"command":"git merge topic"}))
}

#[test]
fn interactive_merge_and_its_requested_check_need_no_approval_or_repeated_order() {
    let f = temp_repo();
    fixture_git(&f.repo, &["switch", "-c", "topic"]);
    fixture_git(&f.repo, &["commit", "--allow-empty", "-m", "to integrate"]);
    let incoming = fixture_git(&f.repo, &["rev-parse", "topic"]);
    fixture_git(&f.repo, &["switch", "main"]);
    let mut r = chat_with_project_merge(&f);
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    r.aether.attach();
    let console = r.aether.console_events();
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"La fusión está en curso."}"#.to_owned());
    r.aether.say("Fusiona topic en main y cuando termine ejecuta la comprobación").unwrap();
    assert!(r.aether.question_expires().is_none());
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while !r.aether.wake_due() {
        assert!(std::time::Instant::now() < until, "no merge result: {:?}", r.memory.audit_list(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fixture_git(&f.repo, &["rev-parse", "main"]), incoming);
    // The first response may have been rendered directly from the job receipt.
    r.seq.replies.lock().unwrap().clear();
    r.seq.replies.lock().unwrap().extend([
        operation(&f.repo, "echo merge-check"),
        r#"{"say":"Se comprobó la integración."}"#.to_owned(),
    ]);
    let report = r.aether.wake().unwrap();
    assert!(r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_operation"
        && e.execution_status == "auto_ok" && !e.approved_by_user), "{}", report.reply);
    assert!(r.aether.question_expires().is_none());
    assert!(!console.try_iter().any(|msg| matches!(msg, ConsoleMessage::Event(event)
        if matches!(event.event, AetherEvent::Confirm { .. }))));
    assert!(!r.aether.requested_action());
}

#[test]
fn a_single_merge_approval_automatically_delegates_text_conflicts_and_keeps_both_tips() {
    for (reply, success) in [
        (r#"{"replacement":"local=1\nremote=1\n"}"#, true),
        (r#"{"replacement":"local=1\n"}"#, false),
    ] {
        let f = temp_repo();
        conflicting_branches(&f);
        let prior = fixture_git(&f.repo, &["rev-parse", "main"]);
        let incoming = fixture_git(&f.repo, &["rev-parse", "topic"]);
        let r = chat_with_project_merge(&f);
        r.aether.attach();
        r.seq.replies.lock().unwrap().extend([reply.to_owned(), r#"{"say":"Consulta el resultado de la integración local."}"#.into()]);
        let ask = r.aether.say("Fusiona la rama topic en main").unwrap().reply;
        assert!(ask.contains("subagente") && ask.contains("seq"), "{ask}");
        assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Confirm { parts, .. }
            if parts.iter().any(|part| part.text.contains("subagente") && part.text.contains("seq")))));
        assert_eq!(r.prompts().len(), 1);
        assert_eq!(fixture_git(&f.repo, &["rev-parse", "HEAD"]), prior);
        let result = r.aether.say("sí").unwrap().reply;
        let requests: Vec<_> = r.prompts().into_iter().filter(|p| p.starts_with("You are a merge-conflict resolution subagent.")).collect();
        assert_eq!(requests.len(), 1, "{result}; received {} provider calls", r.prompts().len());
        assert!(requests[0].contains("settings.ini") && requests[0].contains("local=1") && requests[0].contains("remote=1"));
        assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
        assert!(r.aether.question_expires().is_none());
        if success {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while r.aether.process_indicator().is_some() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(r.aether.process_indicator().is_none(), "Git did not finish: {result}");
            assert_eq!(fixture_git(&f.repo, &["show", "-s", "--format=%P", "HEAD"]), format!("{prior} {incoming}"), "{result}");
            assert_eq!(fixture_git(&f.repo, &["show", "HEAD:settings.ini"]), "mode=shared\nlocal=1\nremote=1");
        } else {
            assert_eq!(fixture_git(&f.repo, &["rev-parse", "HEAD"]), prior);
        }
        assert_eq!(fixture_git(&f.repo, &["rev-parse", "topic"]), incoming);
        assert_eq!(fixture_git(&f.repo, &["status", "--porcelain"]), "");
        assert!(!f.repo.join(".git/MERGE_HEAD").exists());
    }
}

#[test]
fn a_confirmed_conflicting_project_merge_returns_its_path_evidence_to_the_model_without_mutating_git() {
    let repo = temp_repo();
    conflicting_branches(&repo);
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    let r = chat_with_project_merge(&repo);
    r.memory.cloud_enable_for_test(&repo.repo);
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"No inicié la fusión: settings.ini tiene conflictos. Revisa ese archivo antes de reintentar."}"#.into());

    let question = r.aether.say("Fusiona la rama topic en main").unwrap().reply;
    assert!(r.aether.question_expires().is_some(), "{question}");
    let answer = r.aether.say("sí").unwrap().reply;
    assert!(answer.contains("settings.ini"), "{answer}");
    assert!(r.prompts().iter().any(|prompt| prompt.contains("settings.ini")), "the conflict evidence must return to the model");
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    assert!(fixture_git(&repo.repo, &["status", "--porcelain"]).is_empty());
    assert!(!repo.repo.join(".git/MERGE_HEAD").exists());
}

#[test]
fn only_three_mutations_need_approval_to_finish_and_verify_an_existing_conflict() {
    let repo = temp_repo();
    conflicting_branches(&repo);
    let conflicted = fixture_command(&repo.repo).args(["merge", "--no-commit", "topic"]).output().unwrap();
    assert_eq!(conflicted.status.code(), Some(1), "the fixture must create an unresolved local conflict");
    assert!(fixture_git(&repo.repo, &["status", "--porcelain"]).contains("UU settings.ini"));

    let write = if cfg!(windows) {
        "Set-Content -NoNewline -Encoding ascii -Path settings.ini -Value \"mode=shared`nlocal=1`nremote=1`n\""
    } else {
        "printf 'mode=shared\\nlocal=1\\nremote=1\\n' > settings.ini"
    };
    let commands = [
        "git show main:settings.ini",
        "git show topic:settings.ini",
        write,
        "git add -- settings.ini",
        "git commit -m 'resolve settings conflict preserving both sides'",
        "git rev-parse HEAD^1 HEAD^2",
        "git status --porcelain",
    ];
    let replies = commands.iter().map(|command| operation(&repo.repo, command)).collect::<Vec<_>>();
    let mut scripted = replies.iter().map(String::as_str).collect::<Vec<_>>();
    scripted.push(r#"{"say":"Resolved settings.ini, preserved both values, and verified the merge commit and clean status."}"#);
    let seq = Arc::new(Seq { replies: Mutex::new(scripted.iter().map(|reply| (*reply).to_owned()).collect()), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner(seq.clone(), seq, AutonomySettings { enabled: true, edits: true, ..none() },
        Arc::new(IsolatedGit), |_, _| {});
    save_root(&r, &repo.root);
    r.aether.bind_conversation("resolve-conflict");

    let goal = "Inspect the local settings conflict, preserve both local and topic values, stage and commit the resolution, then verify the merge parents and clean status.";
    let mut answer = r.aether.say(goal).unwrap().reply;
    for (index, command) in commands[2..5].iter().enumerate() {
        assert!(r.aether.question_expires().is_some(), "mutation {} was not individually approved: {answer}", index + 1);
        assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Confirm { parts, .. }
            if parts.iter().any(|part| part.text.contains(command)))), "missing exact command card: {command}; actual response: {answer}");
        answer = r.aether.say(MAX_PHRASE).unwrap().reply;
        let prompts = r.prompts();
        assert!(prompts.iter().any(|p| p.contains(goal) && p.contains("tool: run_operation -> completed")), "step {}: {answer}", index + 1);
    }
    assert!(r.aether.question_expires().is_none(), "{answer}");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 3);

    let resolved = std::fs::read_to_string(repo.repo.join("settings.ini")).unwrap();
    assert_eq!(resolved, "mode=shared\nlocal=1\nremote=1\n");
    let parents = fixture_git(&repo.repo, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3, "resolution commit must have both merge parents: {parents}");
    assert!(fixture_git(&repo.repo, &["status", "--porcelain"]).is_empty());
    assert!(!repo.repo.join(".git/MERGE_HEAD").exists());
    let audit = r.memory.audit_list(100);
    let approved = audit.iter().filter(|entry| entry.action_kind == "aether_operation" && entry.approved_by_user
        && entry.execution_status == "ok").count();
    let direct = audit.iter().filter(|entry| entry.action_kind == "aether_operation" && !entry.approved_by_user
        && entry.execution_status == "auto_ok").count();
    assert_eq!((approved, direct), (3, 4));
    assert_eq!(approved + direct, commands.len());
    assert!(!audit.iter().any(|entry| entry.action_kind == "aether_dispatch_mission"));
    assert!(answer.contains("Resolved settings.ini"), "{answer}");
}
