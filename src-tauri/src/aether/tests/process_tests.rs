use super::*;
use crate::aether::processes::Kind as ProcessKind;
use dispatch::worktree_tests::{temp_repo, TempRepo};

#[test]
fn process_controls_remain_available_while_chat_is_busy_and_do_not_consult_a_model() {
    let r = rig(&[], none());
    let process = r.aether.processes.register(ProcessKind::Server, "npm run dev".into(), None).unwrap();
    let _busy = r.aether.turn.lock().unwrap();
    assert!(r.aether.say("/processes").unwrap().reply.contains("npm run dev"));
    assert!(r.aether.say_with("mata el servidor", true).is_err());
    assert!(!process.stopping());
    assert!(r.aether.say("mata el servidor").unwrap().reply.contains("p1"));
    assert!(process.stopping());
    assert!(r.prompts().is_empty());
}

/// The chat as the terminal runs it: it reads the events of the engine, and lets the model go on by itself.
fn in_terminal(r: &Rig) -> console_queue::Receiver {
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    r.aether.console_events()
}

/// The line a process leaves in the chat when it answers or ends.
fn line_says(console: &console_queue::Receiver, end: &str) -> bool {
    console.try_iter().any(|message| matches!(message, ConsoleMessage::BackgroundSay(text) if text.starts_with("p1 · ") && text.ends_with(end)))
}

/// The card the terminal shows for the question that waits.
fn shown_card(console: &console_queue::Receiver) -> Vec<ConfirmPart> {
    console.try_iter().find_map(|message| match message {
        ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Confirm { parts, .. }, .. }) => Some(parts),
        _ => None,
    }).unwrap()
}

fn project_chat(command: &str) -> (Rig, TempRepo) {
    project_chat_with(command, |_| Arc::new(workspace::SystemRunner))
}

fn project_chat_with(command: &str, runner: impl FnOnce(&TempRepo) -> Arc<dyn workspace::Runner>) -> (Rig, TempRepo) {
    let repo = temp_repo();
    let call = serde_json::json!({"calls":[{"tool":"project_process","args":{
        "folder": repo.repo, "command":command
    }}]}).to_string();
    let seq = Arc::new(Seq { replies: Mutex::new([call].into_iter().collect()), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner(seq.clone(), seq, AutonomySettings { enabled: true, edits: true, ..none() },
        runner(&repo), |_, _| {});
    save_root(&r, &repo.root);
    r.aether.bind_conversation("tui");
    (r, repo)
}

// Real local Git with a private HOME and a synthetic global config. Keep the same distinction
// as SystemRunner between local-only reads and the effective config of a confirmed Git command.
struct FilterFixture(std::path::PathBuf);

impl FilterFixture {
    fn read(&self, args: &[String], cwd: &std::path::Path, global: bool) -> Result<(i32, String), String> {
        let lfs_preview = args.iter().map(String::as_str).take(9).eq([
            "-c", "filter.lfs.clean=", "-c", "filter.lfs.smudge=", "-c", "filter.lfs.process=",
            "-c", "filter.lfs.required=true", "merge-tree",
        ]);
        if !lfs_preview && !matches!(args.first().map(String::as_str),
            Some("config" | "rev-parse" | "symbolic-ref" | "check-ref-format" | "status" | "remote" | "show-ref"
                | "merge-tree" | "merge-base" | "diff-tree" | "check-attr")) {
            return Err("not a local fixture read".into());
        }
        let mut cmd = fixture_command(cwd);
        if global {
            cmd.env("GIT_CONFIG_GLOBAL", &self.0);
            let system = self.0.with_extension("system");
            if system.is_file() {
                cmd.env_remove("GIT_CONFIG_NOSYSTEM").env("GIT_CONFIG_SYSTEM", system);
            }
        }
        let result = cmd.env("GIT_ALLOW_PROTOCOL", "").args(args).output().unwrap();
        Ok((result.status.code().unwrap_or(-1), String::from_utf8(result.stdout).unwrap()))
    }
}

impl workspace::Runner for FilterFixture {
    fn run(&self, program: &str, args: &[String], cwd: &std::path::Path) -> Result<(i32, String), String> {
        if program != "git" { return Err("only local Git is available".into()); }
        self.read(args, cwd, true)
    }
    fn run_readonly_git(&self, args: &[String], cwd: &std::path::Path) -> Result<(i32, String), String> {
        self.read(args, cwd, false)
    }
}

fn isolated_git_chat(command: &str) -> (Rig, TempRepo) {
    project_chat_with(command, |repo| {
        let config = repo.root.join("fixture.gitconfig");
        std::fs::write(&config, "").unwrap();
        Arc::new(FilterFixture(config))
    })
}

fn until(what: &str, done: impl Fn() -> bool) {
    let limit = std::time::Instant::now() + Duration::from_secs(8);
    while !done() {
        assert!(std::time::Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for_git(r: &Rig) { until("Git did not finish", || r.aether.process_indicator().is_none()); }

fn selected_files_chat(command: &str, message: Option<&str>) -> (Rig, TempRepo) {
    let (r, repo) = isolated_git_chat(command);
    for file in ["one file.txt", "two.txt", "outside.txt"] {
        std::fs::write(repo.repo.join(file), "new").unwrap();
    }
    std::fs::write(repo.repo.join("README.md"), "changed").unwrap();
    fixture_git(&repo.repo, &["add", "--", "outside.txt"]);
    let mut args = serde_json::json!({
        "folder": repo.repo, "command": command, "paths": ["README.md", "one file.txt", "two.txt"]
    });
    if let Some(message) = message { args["message"] = message.into(); }
    *r.seq.replies.lock().unwrap() = [one_call("project_process", args)].into_iter().collect();
    (r, repo)
}

#[test]
fn git_only_stages_only_the_three_selected_paths_after_written_confirmation() {
    let (r, repo) = selected_files_chat("git add", None);
    r.memory.cloud_enable_for_test(&repo.repo);
    let ask = r.aether.say("Prepara README.md, one file.txt y two.txt para el commit").unwrap().reply;
    assert!(ask.contains("git add") && r.aether.question_expires().is_some(), "{ask}");
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Confirm { parts, .. }
        if ["one file.txt", "two.txt", "README.md"].iter().all(|path| parts.iter().any(|p| p.text.contains(*path))))));
    r.aether.say_with("sí", true).unwrap();
    let staged = || fixture_git(&repo.repo, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged(), "outside.txt");
    let start = r.aether.say("sí").unwrap().reply;
    assert!(start.contains("PID"), "{start}");
    wait_for_git(&r);
    assert_eq!(staged().lines().collect::<Vec<_>>(), ["README.md", "one file.txt", "outside.txt", "two.txt"]);
}

#[test]
fn git_only_commit_excludes_an_unrelated_staged_file_and_preserves_its_index_entry() {
    let message = "fix: keep the selection";
    let (r, repo) = selected_files_chat("git commit", Some(message));
    r.memory.cloud_enable_for_test(&repo.repo);
    fixture_git(&repo.repo, &["add", "--", "one file.txt", "two.txt"]);
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    let ask = r.aether.say("Haz un commit de README.md, one file.txt y two.txt").unwrap().reply;
    assert!(ask.contains("git commit") && r.aether.question_expires().is_some(), "{ask}");
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Confirm { parts, .. }
        if parts.iter().any(|p| p.text.contains(message)))));
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    let start = r.aether.say("sí").unwrap().reply;
    assert!(start.contains("PID"), "{start}");
    wait_for_git(&r);
    assert_eq!(fixture_git(&repo.repo, &["log", "-1", "--format=%s"]), message);
    let committed = fixture_git(&repo.repo, &["diff", "--name-only", "HEAD^", "HEAD"]);
    assert_eq!(committed.lines().collect::<Vec<_>>(), ["README.md", "one file.txt", "two.txt"]);
    assert_eq!(fixture_git(&repo.repo, &["diff", "--cached", "--name-only"]), "outside.txt");
    assert!(r.memory.cloud_git_only(&repo.repo));
}

#[test]
fn installed_but_unused_lfs_allows_exact_local_staging_and_commit() {
    let (r, repo) = selected_files_chat("git add", None);
    std::fs::write(repo.root.join("fixture.system"),
        "[filter \"lfs\"]\nclean = false\nsmudge = false\nprocess = false\nrequired = true\n").unwrap();
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    let ask = r.aether.say("Prepara README.md, one file.txt y two.txt").unwrap().reply;
    assert!(ask.contains("git add"), "{ask}");
    assert_eq!(fixture_git(&repo.repo, &["diff", "--cached", "--name-only"]), "outside.txt");
    assert!(r.aether.say("sí").unwrap().reply.contains("PID"));
    wait_for_git(&r);
    let selected = ["README.md", "one file.txt", "two.txt"];
    assert_eq!(fixture_git(&repo.repo, &["diff", "--cached", "--name-only"]).lines().collect::<Vec<_>>(),
        ["README.md", "one file.txt", "outside.txt", "two.txt"]);

    let command = one_call("project_process", serde_json::json!({
        "folder":repo.repo, "command":"git commit", "paths":selected, "message":"fix: selected files"
    }));
    *r.seq.replies.lock().unwrap() = [command].into_iter().collect();
    let ask = r.aether.say("Haz un commit de README.md, one file.txt y two.txt").unwrap().reply;
    assert!(ask.contains("git commit"), "{ask}");
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    assert!(r.aether.say("sí").unwrap().reply.contains("PID"));
    wait_for_git(&r);
    assert_eq!(fixture_git(&repo.repo, &["diff", "--name-only", "HEAD^", "HEAD"]).lines().collect::<Vec<_>>(), selected);
    assert_eq!(fixture_git(&repo.repo, &["diff", "--cached", "--name-only"]), "outside.txt");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 2);
}

#[test]
fn installed_but_unused_lfs_allows_a_local_branch_switch_unless_the_target_needs_a_filter() {
    for needs_filter in [false, true] {
        let (r, repo) = isolated_git_chat("git switch target");
        fixture_git(&repo.repo, &["switch", "-c", "target"]);
        std::fs::write(repo.repo.join("target.txt"), "next\n").unwrap();
        if needs_filter { std::fs::write(repo.repo.join(".gitattributes"), "target.txt filter=lfs\n").unwrap(); }
        fixture_git(&repo.repo, &["add", "-A"]);
        fixture_git(&repo.repo, &["commit", "-m", "target files"]);
        fixture_git(&repo.repo, &["switch", "main"]);
        std::fs::write(repo.root.join("fixture.gitconfig"), "[filter \"lfs\"]\nprocess = false\nrequired = true\n").unwrap();
        r.seq.replies.lock().unwrap().push_back(r#"{"say":"No cambié de rama."}"#.into());
        let ask = r.aether.say("Cambia a la rama target").unwrap().reply;
        if needs_filter {
            assert!(r.aether.question_expires().is_none());
            assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, summary }
                if tool == "project_process" && summary.contains("filtros"))));
        } else {
            assert!(ask.contains("git switch target"), "{ask}");
            assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "main");
            assert!(r.aether.say("sí").unwrap().reply.contains("PID"));
            wait_for_git(&r);
        }
        assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), if needs_filter { "main" } else { "target" });
        assert_eq!(repo.repo.join("target.txt").exists(), !needs_filter);
    }
}

#[test]
fn a_filter_in_the_index_or_worktree_prevents_staging_after_confirmation() {
    for staged in [true, false] {
        let (r, repo) = selected_files_chat("git add", None);
        std::fs::write(repo.root.join("fixture.gitconfig"), "[filter \"lfs\"]\nclean = false\nrequired = true\n").unwrap();
        let ask = r.aether.say("Prepara README.md, one file.txt y two.txt").unwrap().reply;
        assert!(ask.contains("git add"), "{ask}");
        let attributes = repo.repo.join(".gitattributes");
        std::fs::write(&attributes, "two.txt filter=lfs\n").unwrap();
        if staged {
            fixture_git(&repo.repo, &["add", "--", ".gitattributes"]);
            std::fs::write(&attributes, "").unwrap();
        }
        let before = fixture_git(&repo.repo, &["write-tree"]);
        let refusal = r.aether.say("sí").unwrap().reply;
        assert!(refusal.contains("filtros") && !refusal.contains("PID"), "{refusal}");
        assert_eq!(fixture_git(&repo.repo, &["write-tree"]), before);
        assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "aether_project_process"));
    }
}

#[test]
fn commit_rejects_changed_contents_even_when_the_status_letters_stay_the_same() {
    let (r, repo) = selected_files_chat("git commit", Some("fix: only reviewed files"));
    fixture_git(&repo.repo, &["add", "--", "one file.txt", "two.txt"]);
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    r.aether.say("Haz un commit de README.md, one file.txt y two.txt").unwrap();
    assert!(r.aether.question_expires().is_some());
    std::fs::write(repo.repo.join("README.md"), "another change").unwrap();
    let refused = r.aether.say("sí").unwrap().reply;
    assert!(!refused.contains("PID"), "{refused}");
    assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
}

fn topic(repo: &TempRepo, branch: &str, file: &str) -> String {
    fixture_git(&repo.repo, &["switch", "-c", branch, "main"]);
    std::fs::write(repo.repo.join(file), branch).unwrap();
    fixture_git(&repo.repo, &["add", "--", file]);
    fixture_git(&repo.repo, &["commit", "-m", branch]);
    let tip = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    fixture_git(&repo.repo, &["switch", "main"]);
    tip
}

#[test]
fn git_only_merges_two_local_branches_into_main_with_fresh_written_approvals() {
    let (r, repo) = isolated_git_chat("git merge first");
    r.memory.cloud_enable_for_test(&repo.repo);
    let first = topic(&repo, "first", "one.txt");
    let second = topic(&repo, "second", "two.txt");
    let head = || fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    let before = head();
    let ask = r.aether.say("Fusiona la rama first en main").unwrap().reply;
    assert!(ask.contains("git merge first") && ask.contains("main"), "{ask}");
    assert!(r.aether.question_expires().is_some());
    r.aether.say_with("sí", true).unwrap();
    assert_eq!(head(), before);
    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("PID"), "{started}");
    wait_for_git(&r);
    assert_eq!(head(), first);

    *r.seq.replies.lock().unwrap() = [one_call("project_process", serde_json::json!({
        "folder":repo.repo, "command":"git merge second"
    }))].into_iter().collect();
    let ask = r.aether.say("Fusiona la rama second en main").unwrap().reply;
    assert!(ask.contains("git merge second") && ask.contains("main"), "{ask}");
    assert!(r.aether.question_expires().is_some());
    assert_eq!(head(), first);
    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("PID"), "{started}");
    wait_for_git(&r);
    assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "main");
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD^1"]), first);
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD^2"]), second);
    assert!(fixture_git(&repo.repo, &["status", "--porcelain"]).is_empty());
    assert!(r.memory.cloud_git_only(&repo.repo));
}

#[test]
fn manual_fast_forward_with_unused_external_lfs_still_requires_written_approval() {
    let (r, repo) = isolated_git_chat("git merge aether/topic");
    r.memory.cloud_enable_for_test(&repo.repo);
    std::fs::write(repo.repo.join(".gitattributes"), "* -text\n").unwrap();
    fixture_git(&repo.repo, &["add", "--", ".gitattributes"]);
    fixture_git(&repo.repo, &["commit", "-m", "stable attributes"]);
    let tip = topic(&repo, "aether/topic", "two words.txt");
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.root.join("fixture.system"),
        "[filter \"lfs\"]\nclean = false\nsmudge = false\nprocess = false\nrequired = true\n").unwrap();
    let ask = r.aether.say("Fusiona la rama aether/topic en main").unwrap().reply;
    assert!(ask.contains("git merge aether/topic") && ask.contains("main"), "{ask}");
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { parts, .. }
        if parts.iter().any(|part| part.text.contains("Solo avance rápido")))));
    r.aether.say_with("sí", true).unwrap();
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("PID"), "{started}");
    wait_for_git(&r);
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "refs/heads/aether/topic"]), tip);
    assert!(r.memory.cloud_git_only(&repo.repo));
}

#[test]
fn divergent_manual_merge_with_unused_external_lfs_preserves_two_parents_and_delegates_only_conflicts() {
    for conflict in [true, false] {
        let (r, repo) = isolated_git_chat("git merge reports");
        let path = &repo.repo;
        fixture_git(path, &["config", "core.autocrlf", "false"]);
        std::fs::write(path.join("extensions.txt"), "plugins\n").unwrap();
        fixture_git(path, &["add", "--", "extensions.txt"]);
        fixture_git(path, &["commit", "-m", "base text"]);
        fixture_git(path, &["switch", "-c", "reports"]);
        let source = if conflict { "extensions.txt" } else { "extra.txt" };
        std::fs::write(path.join(source), "plugins\nreports\n").unwrap();
        fixture_git(path, &["add", "--", source]);
        fixture_git(path, &["commit", "-m", "add reports"]);
        let incoming = fixture_git(path, &["rev-parse", "HEAD"]);
        fixture_git(path, &["switch", "main"]);
        std::fs::write(path.join("extensions.txt"), "plugins\nanalytics\n").unwrap();
        fixture_git(path, &["commit", "-am", "local text"]);
        let before = fixture_git(path, &["rev-parse", "HEAD"]);
        std::fs::write(repo.root.join("fixture.system"),
            "[filter \"lfs\"]\nclean = false\nsmudge = false\nprocess = false\nrequired = true\n").unwrap();
        r.aether.attach();
        if conflict {
            r.seq.replies.lock().unwrap().push_back(r#"{"replacement":"analytics\nreports\n"}"#.into());
        }
        r.seq.replies.lock().unwrap().push_back(r#"{"say":"Revisa el resultado de Git."}"#.into());
        let ask = r.aether.say("Fusiona la rama reports en main").unwrap().reply;
        assert!(ask.contains("git merge reports") && ask.contains("subagente"), "{ask} {:?}", r.events());
        assert_eq!(fixture_git(path, &["rev-parse", "HEAD"]), before);
        let started = r.aether.say("sí").unwrap().reply;
        assert!(started.contains("PID"), "{started}");
        wait_for_git(&r);
        assert_eq!(r.prompts().iter().filter(|p| p.starts_with("You are a merge-conflict resolution subagent.")).count(), usize::from(conflict));
        assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
        assert_eq!(fixture_git(path, &["show", "-s", "--format=%P", "HEAD"]), format!("{before} {incoming}"));
        assert_eq!(fixture_git(path, &["rev-parse", "reports"]), incoming);
        let merged = fixture_git(path, &["show", "HEAD:extensions.txt"]);
        assert_eq!(merged, if conflict { "plugins\nanalytics\nreports" } else { "plugins\nanalytics" });
        if !conflict { assert_eq!(fixture_git(path, &["show", "HEAD:extra.txt"]), "plugins\nreports"); }
        assert_eq!(fixture_git(path, &["status", "--porcelain"]), "");
    }
}

#[test]
fn a_newly_required_lfs_filter_stops_a_divergent_merge_before_any_write() {
    let (r, repo) = isolated_git_chat("git merge topic");
    let incoming = topic(&repo, "topic", "file.txt");
    fixture_git(&repo.repo, &["commit", "--allow-empty", "-m", "local"]);
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.root.join("fixture.gitconfig"), "[filter \"lfs\"]\nsmudge = false\nrequired = true\n").unwrap();
    let ask = r.aether.say("Fusiona la rama topic en main").unwrap().reply;
    assert!(ask.contains("git merge topic"), "{ask}");
    std::fs::write(repo.repo.join(".git/info/attributes"), "file.txt filter=lfs\n").unwrap();
    let answer = r.aether.say("sí").unwrap().reply;
    assert!(!answer.contains("PID"));
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "topic"]), incoming);
    assert!(!repo.repo.join("file.txt").exists());
}

#[test]
fn manual_merge_rejects_an_lfs_path_on_the_incoming_branch_and_repository_filters() {
    for local in [false, true] {
        let (r, repo) = isolated_git_chat("git merge topic");
        if local {
            topic(&repo, "topic", "plain.txt");
            fixture_git(&repo.repo, &["config", "filter.lfs.smudge", "false"]);
        } else {
            // Only the incoming tree uses LFS. Configure the filter after making the fixture.
            fixture_git(&repo.repo, &["switch", "-c", "topic"]);
            std::fs::write(repo.repo.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
            std::fs::write(repo.repo.join("data.bin"), "content").unwrap();
            fixture_git(&repo.repo, &["add", "--", ".gitattributes", "data.bin"]);
            fixture_git(&repo.repo, &["commit", "-m", "incoming"]);
            fixture_git(&repo.repo, &["switch", "main"]);
            std::fs::write(repo.root.join("fixture.gitconfig"), "[filter \"lfs\"]\nsmudge = false\nrequired = true\n").unwrap();
        }
        let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
        r.seq.replies.lock().unwrap().push_back(r#"{"say":"No se inició la fusión."}"#.into());
        r.aether.say("Fusiona la rama topic en main").unwrap();
        assert!(r.aether.question_expires().is_none());
        assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, summary }
            if tool == "project_process" && summary.contains("filtros"))));
        assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    }
}

#[test]
fn a_changed_local_merge_source_invalidates_the_proposal() {
    let (r, repo) = isolated_git_chat("git merge topic");
    topic(&repo, "topic", "new.txt");
    r.aether.say("Fusiona la rama topic en main").unwrap();
    assert!(r.aether.question_expires().is_some());
    fixture_git(&repo.repo, &["branch", "-f", "topic", "main"]);
    let refused = r.aether.say("sí").unwrap().reply;
    assert!(refused.contains("cambió"), "{refused}");
    assert!(!repo.repo.join("new.txt").exists());
    assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));
}

#[test]
fn conflicting_merge_does_not_leave_a_half_merged_checkout() {
    let (r, repo) = isolated_git_chat("git merge topic");
    r.memory.cloud_enable_for_test(&repo.repo);
    topic(&repo, "topic", "README.md");
    std::fs::write(repo.repo.join("README.md"), "main").unwrap();
    fixture_git(&repo.repo, &["commit", "-am", "changed on main"]);
    let before = fixture_git(&repo.repo, &["rev-parse", "HEAD"]);
    r.aether.say("Fusiona la rama topic en main").unwrap();
    assert!(r.aether.question_expires().is_some());
    let refused = r.aether.say("sí").unwrap().reply;
    assert!(refused.contains("conflictos"), "{refused}");
    assert!(r.aether.process_indicator().is_none());
    assert_eq!(fixture_git(&repo.repo, &["rev-parse", "HEAD"]), before);
    assert!(fixture_git(&repo.repo, &["status", "--porcelain"]).is_empty());
    assert!(!repo.repo.join(".git/MERGE_HEAD").exists());
}

#[test]
fn new_git_writes_cannot_skip_the_repository_signing_requirement() {
    let (r, repo) = selected_files_chat("git commit", Some("fix: selected"));
    fixture_git(&repo.repo, &["add", "--", "one file.txt", "two.txt"]);
    fixture_git(&repo.repo, &["config", "commit.gpgsign", "true"]);
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"No se creó el commit."}"#.into());
    r.aether.say("Haz un commit de los tres archivos").unwrap();
    assert!(r.events().iter().any(|event| matches!(event,
        AetherEvent::Tool { tool, ok: false, summary } if tool == "project_process" && summary.contains("sin firma"))));
    assert!(r.aether.question_expires().is_none());
    assert!(r.aether.process_indicator().is_none());
}

#[test]
fn git_only_switch_requires_written_confirmation_and_changes_the_local_branch() {
    let (r, repo) = isolated_git_chat("git switch target");
    fixture_git(&repo.repo, &["branch", "target"]);
    r.memory.cloud_enable_for_test(&repo.repo);

    let question = r.aether.say("Cambia a la rama target").unwrap().reply;
    assert!(r.aether.question_expires().is_some() && question.contains("git switch target"), "{question}");
    r.aether.say_with("sí", true).unwrap();
    assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "main");
    assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));

    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("PID"), "{started}");
    wait_for_git(&r);
    assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "target");
    assert!(r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"
        && a.approved_by_user && a.execution_status == "ok"));
    assert!(r.memory.cloud_git_only(&repo.repo));
}

#[test]
fn git_only_switch_rechecks_the_worktree_on_confirmation() {
    let (r, repo) = isolated_git_chat("git switch target");
    fixture_git(&repo.repo, &["branch", "target"]);
    r.memory.cloud_enable_for_test(&repo.repo);
    r.aether.say("Cambia a la rama target").unwrap();
    assert!(r.aether.question_expires().is_some());

    std::fs::write(repo.repo.join("README.md"), "uncommitted").unwrap();
    let refused = r.aether.say("sí").unwrap().reply;
    assert!(refused.contains("no está limpia"), "{refused}");
    assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "main");
    assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));
}

#[test]
fn git_only_pull_proposes_the_verified_origin_and_does_not_run_on_decline() {
    let (r, repo) = isolated_git_chat("git pull");
    let origin = "https://github.com/example/project.git";
    fixture_git(&repo.repo, &["remote", "add", "origin", origin]);
    r.memory.cloud_enable_for_test(&repo.repo);

    let question = r.aether.say("Haz git pull").unwrap().reply;
    assert!(r.aether.question_expires().is_some() && question.contains("git pull --ff-only"), "{question}");
    assert!(r.events().iter().any(|event| matches!(event,
        AetherEvent::Confirm { parts, .. } if parts.iter().any(|p| p.text == origin))));
    r.aether.say("no").unwrap();
    assert!(r.aether.question_expires().is_none());
    assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));
}

#[test]
fn git_only_still_refuses_builds_and_servers_through_project_process() {
    for command in ["cargo build", "node server.js"] {
        let (r, repo) = project_chat(command);
        r.memory.cloud_enable_for_test(&repo.repo);
        r.seq.replies.lock().unwrap().push_back(r#"{"say":"No se inició el proceso."}"#.into());
        let reply = r.aether.say(command).unwrap();
        if command == "cargo build" {
            use crate::aether::build_location::{QUESTION, CHOICE_OPTIONS};
            assert_eq!(reply.reply, QUESTION);
            assert!(r.prompts().is_empty() && r.aether.process_indicator().is_none());
            // Choosing this PC must not let project_process bypass the Git-only build recipe.
            r.aether.say(CHOICE_OPTIONS[0]).unwrap();
        }
        assert!(r.events().iter().any(|event| matches!(event,
            AetherEvent::Tool { tool, ok: false, summary }
                if tool == "project_process" && summary.contains("Git-only"))), "{command}");
        assert!(r.aether.question_expires().is_none());
        assert!(r.aether.process_indicator().is_none());
    }
}

fn filter_project() -> (Rig, TempRepo) {
    let (r, repo) = isolated_git_chat("git switch target");
    fixture_git(&repo.repo, &["switch", "-c", "target"]);
    std::fs::write(repo.repo.join(".gitattributes"), "protected.txt filter=probe\n").unwrap();
    std::fs::write(repo.repo.join("protected.txt"), "fixture\n").unwrap();
    fixture_git(&repo.repo, &["add", ".gitattributes", "protected.txt"]);
    fixture_git(&repo.repo, &["commit", "-m", "add filtered target"]);
    fixture_git(&repo.repo, &["switch", "main"]);
    (r, repo)
}

#[test]
fn a_smudge_filter_on_the_target_prevents_even_the_switch_proposal() {
    let (r, repo) = filter_project();
    fixture_git(&repo.repo, &["config", "filter.probe.smudge", "echo probe > FILTER_EXECUTED"]);
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"No se inició el cambio."}"#.into());
    r.aether.say("Cambia a la rama target").unwrap();
    assert!(r.events().iter().any(|event| matches!(event,
        AetherEvent::Tool { tool, ok: false, summary } if tool == "project_process" && summary.contains("filtros"))));
    assert!(r.aether.question_expires().is_none());
    assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "main");
    assert!(!repo.repo.join("FILTER_EXECUTED").exists());
}

#[test]
fn newly_configured_effective_filters_invalidate_a_pending_switch_before_spawn() {
    for name in ["clean", "process", "smudge"] {
        let (r, repo) = filter_project();
        let question = r.aether.say("Cambia a la rama target").unwrap().reply;
        assert!(r.aether.question_expires().is_some() && question.contains("git switch target"), "{question}");
        std::fs::write(repo.root.join("fixture.gitconfig"),
            format!("[filter \"probe\"]\n\t{name} = echo probe > FILTER_EXECUTED\n")).unwrap();
        let reply = r.aether.say("sí").unwrap().reply;
        assert!(reply.contains("filtros"), "{name}: {reply}");
        assert!(r.aether.process_indicator().is_none());
        assert_eq!(fixture_git(&repo.repo, &["branch", "--show-current"]), "main");
        assert!(!repo.repo.join("FILTER_EXECUTED").exists());
        assert!(!r.memory.audit_list(100).iter().any(|row| row.action_kind == "aether_project_process"));
    }
}

#[test]
fn a_misdirected_launch_is_corrected_to_a_proposal_in_the_same_chat() {
    let (r, repo) = project_chat("node server.js");
    std::fs::write(repo.repo.join("server.js"), "console.log('not yet')").unwrap();
    let launch = one_call("start_agent", serde_json::json!({
        "program":"claude", "folder":repo.repo, "task":"Run the server"
    }));
    r.seq.replies.lock().unwrap().push_front(launch);
    r.seq.replies.lock().unwrap().push_front(r#"{"say":"¿Quieres que inicie un agente para esto?"}"#.into());
    let reply = r.aether.say("Levanta el servidor de mi proyecto").unwrap().reply;
    assert!(reply.contains("node server.js"), "{reply}");
    assert!(r.prompts().iter().any(|p| p.contains(processes::NUDGE.trim())));
    assert!(r.prompts().iter().skip(1).any(|p| p.contains("sin iniciar otro agente") && p.contains("project_process")));
    assert!(r.aether.question_expires().is_some());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.process_indicator().is_none());
}

#[test]
fn routine_tools_remain_direct_even_when_the_model_asks_for_a_new_agent() {
    let r = rig(&[], every_switch());
    for (message, expected) in [
        ("¿Puedes compilar el proyecto?", "project_process"),
        ("Haz git pull", "project_process"),
        ("Haz un commit de estos tres archivos", "project_process"),
        ("Prepara estos archivos para el commit", "project_process"),
        ("Fusiona la rama feature/ui en main", "project_process"),
        ("Cambia a la rama develop", "project_process"),
        ("Sube la rama a Git sin PR", "publish_branches"),
        ("Lee el archivo notes.md", "read_file"),
    ] {
        for name in ["recommend_agent", "start_agent", "dispatch_mission"] {
            let call = Call { tool: name.into(), args: serde_json::json!({"task":"do this"}) };
            let outcome = r.aether.dispatch_call(&call, message, None, None, 4000, None);
            assert!(matches!(outcome, ToolOutcome::Result(text)
                if text.starts_with("refused: ") && text.contains(expected)), "{name}: {message}");
        }
    }
    let call = Call { tool: "read_file".into(), args: serde_json::json!({"folder":r.folder,"path":"notes.md"}) };
    let result = r.aether.dispatch_call(&call, "Lee el archivo notes.md", None, None, 4000, None);
    assert!(matches!(result, ToolOutcome::Result(text) if text.contains("FOUND_ME")));
    // Local-only git_status (default includePrs:false, fetch:false) is allowed under routine hints;
    // explicit remote/GitHub options (fetch:true or includePrs:true) remain refused.
    let local_status = Call { tool: "git_status".into(), args: serde_json::json!({"folder":r.folder,"fetch":false}) };
    let result = r.aether.dispatch_call(&local_status, "Trae los cambios de Git", None, None, 4000, None);
    assert!(matches!(result, ToolOutcome::Result(ref text) if !text.contains("project_process") && !text.contains("GitHub")), "{result:?}");
    for remote_args in [
        serde_json::json!({"folder":r.folder,"fetch":true}),
        serde_json::json!({"folder":r.folder,"includePrs":true}),
    ] {
        let status = Call { tool: "git_status".into(), args: remote_args };
        let result = r.aether.dispatch_call(&status, "Trae los cambios de Git", None, None, 4000, None);
        assert!(matches!(result, ToolOutcome::Result(ref text) if text.contains("project_process") && text.contains("GitHub")), "{result:?}");
    }
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn explicit_delegation_and_development_requests_keep_the_mission_path() {
    for request in [
        "Inicia un agente que compile la app",
        "Pídele a Codex que levante el servidor",
        "Implementa un servidor y crea una rama",
        "Cambia de rama y corrige el error de la API",
        "Compila el proyecto con un agente nuevo",
    ] {
        assert!(processes::direct_tool(request).is_none(), "{request}");
    }
}

#[test]
fn a_confirmed_server_runs_without_an_agent_and_can_be_stopped_by_the_user() {
    let (r, repo) = project_chat("node server.js");
    let console = in_terminal(&r);
    std::fs::write(repo.repo.join("server.js"), "console.log('READY'); setTimeout(() => {}, 60000);").unwrap();
    let ask = r.aether.say("Levanta el servidor de este proyecto con node server.js").unwrap().reply;
    assert!(ask.contains("node server.js") && r.aether.question_expires().is_some(), "{ask}");
    assert!(r.aether.process_indicator().is_none());
    r.aether.say_with("sí", true).unwrap();
    assert!(r.aether.process_indicator().is_none());
    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("PID") && started.contains("/kill p1"), "{started}");
    let updates: Vec<_> = console.try_iter().filter_map(|event| match event {
        ConsoleMessage::Activity { update, .. } if update.tool == "project_process" => Some(update),
        _ => None,
    }).collect();
    assert!(updates.len() >= 2);
    assert_eq!(updates[0].phase, activity::Phase::Preparing);
    assert_eq!(updates[1].phase, activity::Phase::Running);
    assert!(updates[1].detail.contains("p1 · PID ") && updates[1].label.starts_with("node server.js"));
    assert!(r.aether.say("/processes").unwrap().reply.contains("node server.js"));
    assert!(r.aether.say("mata el servidor").unwrap().reply.contains("p1"));
    until("the process did not stop", || r.aether.process_indicator().is_none());
    // The user stopped it: its line is all that comes of it.
    assert!(console.try_iter().any(|event| matches!(event, ConsoleMessage::Activity { update, .. }
        if update.id == updates[1].id && update.phase == activity::Phase::Ended(activity::Outcome::Cancelled))));
    until("its line did not arrive", || line_says(&console, ": cancelado por el usuario."));
    assert!(!r.aether.wake_due());
    let audit = r.memory.audit_list(100);
    assert!(audit.iter().any(|a| a.action_kind == "aether_project_process" && a.approved_by_user));
    assert!(!audit.iter().any(|a| a.action_kind.contains("spawn") || a.action_kind.contains("dispatch")));
    assert_eq!(r.prompts().len(), 1);
}

const READS: &str = "el modelo de este chat lee las últimas líneas de su salida";

/// The desktop's window shows the line and nothing else, so its card promises no more.
#[test]
fn without_a_terminal_the_card_promises_no_turn_of_its_own_and_none_opens() {
    let (r, repo) = project_chat("node server.js");
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    std::fs::write(repo.repo.join("server.js"), "process.exitCode = 3;").unwrap();
    r.aether.say("Levanta el servidor de este proyecto con node server.js").unwrap();
    let shown = |text: &str| r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { parts, .. } if parts.iter().any(|part| part.text.contains(text))));
    assert!(!shown(READS) && shown("Si preguntas por él, el modelo puede leer las últimas líneas de su salida"));
    r.aether.say("sí").unwrap();
    until("its line did not arrive", || r.says().iter().any(|text| text.ends_with(": terminó con código 3.")));
    assert!(!r.aether.wake_due());
}

/// What the card says happens: the process outlives the answer, and its end brings the model back with no message of the
/// user's.
#[test]
fn a_process_that_falls_by_itself_brings_the_model_back_with_the_request_and_its_last_lines() {
    const ASK: &str = "Levanta el servidor de este proyecto con node server.js y dime si falla";
    let (r, repo) = project_chat("node server.js");
    let console = in_terminal(&r);
    std::fs::write(repo.repo.join("server.js"), "console.log('PORT 3000'); console.error('Error: listen EADDRINUSE'); process.exitCode = 3;").unwrap();
    r.aether.say(ASK).unwrap();
    let card = shown_card(&console);
    assert!(card.iter().any(|part| part.text.contains(READS)), "{card:?}");
    assert!(!r.aether.wake_due());
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Falló: el puerto 3000 ya está en uso."}"#.to_owned()]);
    r.aether.say("sí").unwrap();
    until("the end of the process woke nobody", || r.aether.wake_due());
    let written = |r: &Rig| r.aether.history().into_iter().filter(|turn| turn.role == "user").count();
    let (asked, before) = (r.prompts().len(), written(&r));
    assert_eq!(r.aether.wake().unwrap().reply, "Falló: el puerto 3000 ya está en uso.");
    let prompts = r.prompts();
    assert_eq!((prompts.len(), written(&r)), (asked + 1, before));
    for part in [ASK, "\n- p1 · node server.js", ": terminó con código 3.\n", "  | PORT 3000\n", "  | Error: listen EADDRINUSE\n", waits::WAKE] {
        assert!(prompts[asked].contains(part), "{part}: {}", prompts[asked]);
    }
    assert!(!r.aether.wake_due());
}

/// It names its address again and again, and falls when somebody leaves a file next to it.
const SERVER: &str = "const fs = require('fs'); console.log('Local: http://localhost:5173/');
setInterval(() => { if (fs.existsSync('fall')) process.exit(3); console.log('GET http://localhost:5173/'); }, 100);";
const ANSWERS: &str = ": ya responde en http://localhost:5173.";

#[test]
fn a_server_that_answers_brings_the_model_back_once_and_again_if_it_falls() {
    const ASK: &str = "Levanta el servidor de este proyecto con node server.js y dime en qué puerto quedó";
    let (r, repo) = project_chat("node server.js");
    let console = in_terminal(&r);
    std::fs::write(repo.repo.join("server.js"), SERVER).unwrap();
    r.aether.say(ASK).unwrap();
    let card = shown_card(&console);
    assert!(card.iter().any(|part| part.text.contains("Cuando empiece a responder, o si se cae, el modelo de este chat lee")), "{card:?}");
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Quedó en el puerto 5173."}"#.to_owned()]);
    r.aether.say("sí").unwrap();
    assert!(r.aether.comes_back(), "the model may say that it will be back");
    until("the server answered and nobody came back", || r.aether.wake_due());
    assert!(line_says(&console, ANSWERS));
    let asked = r.prompts().len();
    assert_eq!(r.aether.wake().unwrap().reply, "Quedó en el puerto 5173.");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), asked + 1);
    for part in [ASK, "\n- p1 · node server.js", ": ya responde en http://localhost:5173.\n", "  | Local: http://localhost:5173/\n", waits::WAKE] {
        assert!(prompts[asked].contains(part), "{part}: {}", prompts[asked]);
    }
    // It goes on naming its address, and once was enough.
    std::thread::sleep(Duration::from_millis(500));
    assert!(!r.aether.wake_due() && !line_says(&console, ANSWERS));
    assert_eq!(r.aether.process_indicator().as_deref(), Some("p1 servidor · /processes"));
    // It may stay up all day: all it can bring the model back for is its fall.
    assert!(!r.aether.keeps_word("Te aviso cuando el agente conteste.") && r.aether.keeps_word("Te aviso si se cae."));
    assert!(r.aether.keeps_word("Si falla algo, te aviso."), "its fall is what may fail");
    for about_it in ["La rama carrito ya responde en localhost:5173. Te aviso si se detiene.", "The cart branch is up on localhost:5173. I'll let you know if it stops."] {
        assert!(r.aether.keeps_word(about_it), "{about_it}");
    }
    assert!(!r.aether.keeps_word("El agente sigue trabajando. Te aviso si falla."), "that is the agent's failure");
    std::fs::write(repo.repo.join("fall"), "").unwrap();
    until("the server fell and nobody came back", || r.aether.wake_due());
    assert!(line_says(&console, ": terminó con código 3."));
}

#[test]
fn a_server_stopped_before_the_turn_it_opened_opens_none() {
    let (r, repo) = project_chat("node server.js");
    let console = in_terminal(&r);
    std::fs::write(repo.repo.join("server.js"), SERVER).unwrap();
    r.aether.say("Levanta el servidor de este proyecto con node server.js").unwrap();
    r.aether.say("sí").unwrap();
    until("the server did not answer", || r.aether.wake_due());
    r.aether.say("/kill p1").unwrap();
    until("the server did not stop", || r.aether.process_indicator().is_none());
    until("its last line did not arrive", || line_says(&console, ": cancelado por el usuario."));
    assert!(!r.aether.wake_due() && !r.aether.comes_back());
}

#[test]
fn a_server_left_alone_shows_its_lines_and_opens_no_turn() {
    let (r, repo) = project_chat("node server.js");
    let console = in_terminal(&r);
    std::fs::write(repo.repo.join("server.js"), SERVER).unwrap();
    *r.seq.replies.lock().unwrap() = VecDeque::from([one_call("project_process", serde_json::json!({
        "folder":repo.repo, "command":"node server.js", "after":"leave"
    }))]);
    r.aether.say("Levanta el servidor de este proyecto con node server.js y déjalo ahí").unwrap();
    let card = shown_card(&console);
    let says = |text: &str| card.iter().any(|part| part.text.contains(text));
    assert!(says("Se queda en marcha y el chat solo muestra su estado.") && !says(READS), "{card:?}");
    r.aether.say("sí").unwrap();
    until("its first line did not arrive", || line_says(&console, ANSWERS));
    // The model may still look at it when the user asks.
    let report = r.aether.background_status(&serde_json::json!({ "id": "p1" })).unwrap();
    assert!(report.starts_with("p1 · servidor · node server.js · ") && !report.contains("PID"), "{report}");
    assert!(report.contains("\n  | Local: http://localhost:5173/"), "{report}");
    assert!(!r.aether.wake_due() && r.aether.process_indicator().is_some());
    assert!(!r.aether.keeps_word("Te aviso si se cae el servidor."), "nothing the model says about coming back is true because of it");
    std::fs::write(repo.repo.join("fall"), "").unwrap();
    until("its last line did not arrive", || line_says(&console, ": terminó con código 3."));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!r.aether.wake_due());
}

/// It may run all day, so a build or an integration goes on beside it.
#[test]
fn a_server_takes_no_turn_of_its_folder_and_a_git_step_waits_for_it() {
    for (command, order, server) in [
        ("node server.js", "Levanta el servidor de este proyecto con node server.js", true), ("git switch target", "Cambia a la rama target", false),
    ] {
        let (r, repo) = if server { project_chat(command) } else { isolated_git_chat(command) };
        if server { std::fs::write(repo.repo.join("server.js"), SERVER).unwrap(); } else { fixture_git(&repo.repo, &["branch", "target"]); }
        let folder = repo.repo.to_string_lossy();
        r.aether.say(order).unwrap();
        let turn = r.aether.background.start("aether_worktrees_integrate", &folder, "integrar", 0, 1).unwrap();
        let told = r.aether.say("sí").unwrap().reply;
        drop(turn);
        assert_eq!(told.contains("ya hay una operación en segundo plano"), !server, "{told}");
        assert_eq!(r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"), server);
        assert_eq!(r.aether.background.running().len(), usize::from(server));
        assert!(r.aether.background.available(&folder, 0).is_ok(), "{command}");
        r.aether.say("/kill p1").unwrap();
        until("the server did not stop", || r.aether.process_indicator().is_none());
    }
}

/// The plan that waits for the user's yes.
fn planned(r: &Rig) -> processes::Plan {
    match &*r.aether.pending.lock().unwrap() {
        Some(Pending::Op { op: Op::Process(plan), .. }) => processes::Plan::clone(plan),
        _ => panic!("no process waits for a yes"),
    }
}

#[test]
fn a_process_left_alone_is_another_plan_than_one_the_model_goes_on_with() {
    let (r, repo) = project_chat("node server.js");
    let _console = in_terminal(&r);
    std::fs::write(repo.repo.join("server.js"), SERVER).unwrap();
    let plan = |after: Option<&str>| {
        let mut args = serde_json::json!({"folder":repo.repo, "command":"node server.js"});
        if let Some(after) = after { args["after"] = after.into(); }
        *r.seq.replies.lock().unwrap() = VecDeque::from([one_call("project_process", args)]);
        r.aether.say("Levanta el servidor de este proyecto con node server.js").unwrap();
        let plan = planned(&r);
        r.aether.say("no").unwrap();
        plan
    };
    let (plain, goes_on, left) = (plan(None), plan(Some("continue")), plan(Some("leave")));
    assert!(plain == goes_on, "it goes on when nobody says");
    assert!(left != goes_on);
}

#[test]
fn changing_the_entry_point_or_revoking_permission_cancels_the_plan() {
    for revoke in [false, true] {
        let (r, repo) = project_chat("node server.js");
        let path = repo.repo.join("server.js");
        std::fs::write(&path, "console.log('original')").unwrap();
        r.aether.say("Inicia el servidor con node server.js").unwrap();
        assert!(r.aether.question_expires().is_some());
        if revoke {
            r.aether.set_edits_enabled(false).unwrap();
            assert!(r.aether.question_expires().is_none());
        } else {
            std::fs::write(path, "console.log('changed')").unwrap();
            let reply = r.aether.say("sí").unwrap().reply;
            assert!(reply.contains("cambió"), "{reply}");
        }
        assert!(r.aether.process_indicator().is_none());
        assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));
    }
}

#[test]
fn git_only_divergent_merge_with_external_lfs_succeeds_for_clean_and_conflicting_merges() {
    for conflict in [false, true] {
        let (r, repo) = isolated_git_chat("git merge reports");
        let path = &repo.repo;
        r.memory.cloud_enable_for_test(path);
        fixture_git(path, &["config", "core.autocrlf", "false"]);
        std::fs::write(path.join("extensions.txt"), "plugins\n").unwrap();
        fixture_git(path, &["add", "--", "extensions.txt"]);
        fixture_git(path, &["commit", "-m", "base text"]);
        fixture_git(path, &["switch", "-c", "reports"]);
        let source = if conflict { "extensions.txt" } else { "extra.txt" };
        std::fs::write(path.join(source), "plugins\nreports\n").unwrap();
        fixture_git(path, &["add", "--", source]);
        fixture_git(path, &["commit", "-m", "add reports"]);
        let incoming = fixture_git(path, &["rev-parse", "HEAD"]);
        fixture_git(path, &["switch", "main"]);
        std::fs::write(path.join("extensions.txt"), "plugins\nanalytics\n").unwrap();
        fixture_git(path, &["commit", "-am", "local text"]);
        let before = fixture_git(path, &["rev-parse", "HEAD"]);
        std::fs::write(repo.root.join("fixture.system"),
            "[filter \"lfs\"]\nclean = false\nsmudge = false\nprocess = false\nrequired = true\n").unwrap();
        r.aether.attach();
        if conflict {
            r.seq.replies.lock().unwrap().push_back(r#"{"replacement":"analytics\nreports\n"}"#.into());
        }
        r.seq.replies.lock().unwrap().push_back(r#"{"say":"Fusión completada."}"#.into());
        let ask = r.aether.say("Fusiona la rama reports en main").unwrap().reply;
        assert!(ask.contains("git merge reports"), "{ask}");
        let started = r.aether.say("sí").unwrap().reply;
        assert!(started.contains("PID"), "git-only + external LFS must not block local merge (conflict={conflict}): {started}");
        wait_for_git(&r);
        assert_eq!(fixture_git(path, &["show", "-s", "--format=%P", "HEAD"]), format!("{before} {incoming}"));
        assert_eq!(fixture_git(path, &["show", "HEAD:extensions.txt"]),
            if conflict { "plugins\nanalytics\nreports" } else { "plugins\nanalytics" });
        if !conflict { assert_eq!(fixture_git(path, &["show", "HEAD:extra.txt"]), "plugins\nreports"); }
        assert!(fixture_git(path, &["status", "--porcelain"]).is_empty());
        assert!(r.memory.cloud_git_only(path), "git-only policy must remain active after local merge");
    }
}

#[test]
fn git_only_merge_conflict_resolution_still_blocks_when_an_agent_is_active_in_project() {
    let (r, repo) = isolated_git_chat("git merge topic");
    let path = &repo.repo;
    r.memory.cloud_enable_for_test(path);
    fixture_git(path, &["config", "core.autocrlf", "false"]);
    topic(&repo, "topic", "README.md");
    std::fs::write(path.join("README.md"), "main change\n").unwrap();
    fixture_git(path, &["commit", "-am", "main change"]);
    let before = fixture_git(path, &["rev-parse", "HEAD"]);
    std::fs::write(repo.root.join("fixture.system"),
        "[filter \"lfs\"]\nclean = false\nsmudge = false\nprocess = false\nrequired = true\n").unwrap();
    r.aether.attach();
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"Detenido por agente activo."}"#.into());
    r.aether.say("Fusiona la rama topic en main").unwrap();
    assert!(r.aether.question_expires().is_some());
    // Simulate a live non-idle agent in the repository before approval executes conflict resolution.
    r.host.extra.lock().unwrap().push(SessionInfo {
        id: "active-1".into(), program: "codex".into(), title: "busy".into(),
        cwd: path.to_string_lossy().into_owned(), linked_session_id: None,
        started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    });
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("agente activo") && !reply.contains("PID"), "{reply}");
    assert_eq!(fixture_git(path, &["rev-parse", "HEAD"]), before);
    assert!(fixture_git(path, &["status", "--porcelain"]).is_empty());
}

#[test]
fn blocked_merge_after_approval_surfaces_non_retry_manual_merge_receipt() {
    let (r, repo) = isolated_git_chat("git merge topic");
    r.memory.cloud_enable_for_test(&repo.repo);
    topic(&repo, "topic", "README.md");
    std::fs::write(repo.repo.join("README.md"), "main").unwrap();
    fixture_git(&repo.repo, &["commit", "-am", "changed on main"]);
    r.seq.replies.lock().unwrap().push_back(r#"{"blocked":true}"#.into());
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"La fusión quedó bloqueada por conflictos en README.md."}"#.into());
    r.aether.say("Fusiona la rama topic en main").unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("conflictos"), "{reply}");
    let prompts = r.prompts();
    let followup = prompts.last().expect("follow-up prompt after merge refusal");
    assert!(followup.contains("local merge blocked/failed")
        && followup.contains("do not force, blindly repeat, or instruct the user to repeat a blocked manual `git merge`"),
        "{followup}");
}

#[test]
fn approved_local_merge_in_terminal_runs_asynchronously_without_blocking_chat_and_wakes_on_completion() {
    let (r, repo) = isolated_git_chat("git merge reports");
    let _console = in_terminal(&r);
    let path = &repo.repo;
    r.memory.cloud_enable_for_test(path);
    fixture_git(path, &["config", "core.autocrlf", "false"]);
    std::fs::write(path.join("extensions.txt"), "plugins\n").unwrap();
    fixture_git(path, &["add", "--", "extensions.txt"]);
    fixture_git(path, &["commit", "-m", "base text"]);
    fixture_git(path, &["switch", "-c", "reports"]);
    std::fs::write(path.join("extensions.txt"), "plugins\nreports\n").unwrap();
    fixture_git(path, &["add", "--", "extensions.txt"]);
    fixture_git(path, &["commit", "-m", "add reports"]);
    let incoming = fixture_git(path, &["rev-parse", "HEAD"]);
    fixture_git(path, &["switch", "main"]);
    std::fs::write(path.join("extensions.txt"), "plugins\nanalytics\n").unwrap();
    fixture_git(path, &["commit", "-am", "local text"]);
    let before = fixture_git(path, &["rev-parse", "HEAD"]);
    std::fs::write(repo.root.join("fixture.system"),
        "[filter \"lfs\"]\nclean = false\nsmudge = false\nprocess = false\nrequired = true\n").unwrap();

    r.seq.replies.lock().unwrap().push_back(r#"{"replacement":"analytics\nreports\n"}"#.into());
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"Fusión en segundo plano completada."}"#.into());

    let ask = r.aether.say("Fusiona la rama reports en main").unwrap().reply;
    assert!(ask.contains("git merge reports"), "{ask}");
    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("en segundo plano") && started.contains("/kill p1"), "{started}");
    // Main turn is free immediately; wait for the background merge worker to complete and wake Aether.
    until("async merge did not finish and wake", || r.aether.process_indicator().is_none() && r.aether.wake_due());
    assert_eq!(fixture_git(path, &["show", "-s", "--format=%P", "HEAD"]), format!("{before} {incoming}"));
    assert_eq!(fixture_git(path, &["show", "HEAD:extensions.txt"]), "plugins\nanalytics\nreports");
    assert!(fixture_git(path, &["status", "--porcelain"]).is_empty());
}
