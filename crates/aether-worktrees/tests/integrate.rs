//! `integrate`: dry-run by default, safe order, stop on conflicts, verification from the base
//! checkout, cleanup after success, and never a push, a forced removal or a discarded change.
//!
//! Every run of the binary in this file is traced with git's own `GIT_TRACE2_EVENT`, and the
//! git commands the tool issued are checked against an allowlist (see
//! [`assert_only_safe_git_commands`]): a push, a fetch, a `--force`, a `branch -D`, a
//! `reset --hard`, a `clean` or a `stash` anywhere would fail the test that triggered it.
mod common;

use common::{path_arg, Repo, Run, Sandbox};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// A verification that passes in any checkout, and proves where it ran.
const PASSING: &str = r#"{ "verify": {
    "quick": [ { "run": "git rev-parse --is-inside-work-tree" } ],
    "full":  [ { "run": "git rev-parse --show-toplevel" } ]
} }"#;
/// A verification that fails in any checkout.
const FAILING: &str = r#"{ "verify": { "full": [ { "run": "git rev-parse --verify refs/heads/no-such-branch" } ] } }"#;
const FAILING_COMMAND: &str = "git rev-parse --verify refs/heads/no-such-branch";

fn batch_world(config: &str) -> World {
    let w = world(Some(config));
    for name in ["first", "second"] {
        let tree = w.repo.add_worktree(name, "trunk");
        w.repo.commit_file_in(&tree, &format!("{name}.txt"), name, name);
    }
    w
}

#[test]
fn batch_checks_the_exact_combined_commit_once() {
    use aether_worktrees::{integrate, verify};
    for batch in [false, true] {
        let w = batch_world(r#"{"verify":{"full":[{"run":"git rev-parse HEAD"}]}}"#);
        let plan = integrate::plan(&w.repo.dir, &integrate::Request { keep: true, ..Default::default() }).unwrap();
        let mut starts = 0;
        let mut observer = |event: integrate::Progress<'_>| if matches!(event, integrate::Progress::EntryStarted(_)) { starts += 1 };
        let report = if batch { integrate::apply_batch(&plan, &mut observer) } else { integrate::apply(&plan, &mut observer) };
        assert!(report.results.iter().filter(|r| r.entry.action == integrate::Action::Integrate).all(|r| r.outcome == integrate::Outcome::Integrated), "{report:?}");
        let evidence: Vec<_> = report.results.iter().filter_map(|result| result.verification.as_ref()).collect();
        assert_eq!(starts, 2);
        assert_eq!(evidence.len(), if batch { 1 } else { 2 });
        assert!(evidence.iter().all(|report| report.outcome() == verify::Outcome::Passed));
        if batch {
            assert_eq!(evidence[0].steps[0].output_tail.trim(), w.tip("trunk"));
            for name in ["first", "second"] {
                assert_eq!(fs::read_to_string(w.repo.dir.join(format!("{name}.txt"))).unwrap(), name);
            }
            assert_eq!(w.parents("trunk").len(), 3, "merge ancestry is preserved");
        }
    }
}

#[test]
fn batch_keeps_the_candidate_next_to_the_checkout_for_project_test_roots() {
    use aether_worktrees::integrate;
    let w = batch_world(r#"{"verify":{"full":[{"run":"git rev-parse --show-toplevel"}]}}"#);
    let plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
    let report = integrate::apply_batch(&plan, &mut |_| {});
    assert!(report.completed(), "{report:?}");
    let check = report.results.iter().find_map(|r| r.verification.as_ref()).unwrap();
    let location = Path::new(check.steps[0].output_tail.trim());
    assert_eq!(location.parent().unwrap().canonicalize().unwrap(), w.repo.dir.parent().unwrap().canonicalize().unwrap());
    assert!(!location.exists());
}

#[test]
#[cfg(windows)]
fn batch_checks_ancestry_in_deep_windows_worktrees() {
    use aether_worktrees::integrate;
    // Leave room both for the detached checkout and for Git's internal files
    // below .git/worktrees/<checkout>. Neither may depend on a short TEMP.
    let sandbox = Sandbox::new();
    let padding = 154usize.saturating_sub(sandbox.root.as_os_str().len()).max(1);
    let repo = sandbox.init_repo(&format!("{}/repo", "p".repeat(padding)), "trunk");
    repo.config(PASSING);
    repo.git(&["add", ".aether/project.json"]);
    repo.commit_file("base.txt", "base", "initial");
    for name in ["web", "voice"] {
        let wt = repo.add_worktree(name, "trunk");
        repo.commit_file_in(&wt, name, name, name);
    }
    let plan = integrate::plan(&repo.dir, &Default::default()).unwrap();
    let report = integrate::apply_batch(&plan, &mut |_| {});
    assert!(report.completed(), "{report:?}");
    assert_eq!(report.results.iter().filter(|r| r.verification.is_some()).count(), 1);
    assert!(repo.dir.join("web").exists() && repo.dir.join("voice").exists());
}

#[test]
fn batch_keeps_full_and_quick_steps_from_the_base_plan() {
    use aether_worktrees::{integrate, verify};
    for choice in [integrate::VerifyChoice::Full, integrate::VerifyChoice::Quick] {
        let w = batch_world(r#"{"verify":{"quick":[{"run":"git show HEAD:first.txt"}],"full":[{"run":"git show HEAD:first.txt"},{"run":"git show HEAD:second.txt"}]}}"#);
        let plan = integrate::plan(&w.repo.dir, &integrate::Request { verify: choice, ..Default::default() }).unwrap();
        let original_steps = plan.verification.as_ref().unwrap().clone();
        let mut sequence = Vec::new();
        let report = integrate::apply_batch(&plan, &mut |event| match event {
            integrate::Progress::EntryStarted(_) => sequence.push("prepare"),
            integrate::Progress::Verification(verify::Event::StepStarted { .. }) => sequence.push("gate"),
            integrate::Progress::EntryFinished(_) => sequence.push("finish"),
            _ => {}
        });
        assert!(report.completed(), "{report:?}");
        assert_eq!(plan.verification.as_ref().unwrap(), &original_steps);
        let evidence: Vec<_> = report.results.iter().filter_map(|r| r.verification.as_ref()).collect();
        assert_eq!(evidence.len(), 1);
        let expected = if choice == integrate::VerifyChoice::Full { 2 } else { 1 };
        assert_eq!(evidence[0].steps.len(), expected);
        assert_eq!(evidence[0].steps[0].output_tail.trim(), "first");
        if expected == 2 { assert_eq!(evidence[0].steps[1].output_tail.trim(), "second"); }
        assert_eq!(&sequence[..2], &["prepare", "prepare"]);
        assert!(sequence[2..2 + expected].iter().all(|stage| *stage == "gate"));
        assert!(sequence[2 + expected..].iter().all(|stage| *stage == "finish"));
        for branch in ["first", "second"] {
            assert!(!w.repo.try_git_in(&w.repo.dir, &["show-ref", "--verify", &format!("refs/heads/{branch}")]).status.success());
        }
        assert_eq!(w.worktree_paths().len(), 1);
    }
}

#[test]
fn batch_failure_preserves_every_source_and_defers_all_cleanup() {
    use aether_worktrees::integrate;
    let w = batch_world(FAILING);
    let done = w.repo.add_worktree("done", "trunk");
    let plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
    let before = w.repo.snapshot(&[&w.repo.dir, &done]);
    let report = integrate::apply_batch(&plan, &mut |_| {});
    assert!(!report.completed());
    let failures: Vec<_> = report.results.iter().filter(|r| r.outcome == integrate::Outcome::VerificationFailed).collect();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entry.branch.as_deref(), Some("first"));
    assert_eq!(failures[0].verification.as_ref().unwrap().steps[0].step.command_line(), FAILING_COMMAND);
    assert!(failures[0].detail.contains("(código 128)"), "{:?}", failures[0]);
    assert_eq!(report.results.iter().filter(|r| r.verification.is_some()).count(), 1);
    assert!(report.results.iter().filter(|r| r.entry.action != integrate::Action::Skip && r.entry.branch.as_deref() != Some("first")).all(|r| r.outcome == integrate::Outcome::NotAttempted));
    assert_eq!(before, w.repo.snapshot(&[&w.repo.dir, &done]));
}

#[test]
fn batch_conflict_aborts_the_detached_merge_without_partial_target_update() {
    use aether_worktrees::integrate;
    let w = batch_world(PASSING);
    for branch in ["first", "second"] {
        let tree = w.sandbox.path(&format!("wt-{branch}"));
        w.repo.commit_file_in(&tree, "a.txt", branch, "conflict");
    }
    let plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
    let before = w.repo.snapshot(&[&w.repo.dir]);
    let report = integrate::apply_batch(&plan, &mut |_| {});
    assert!(!report.completed());
    let conflict = report.results.iter().find(|r| r.outcome == integrate::Outcome::Conflict).unwrap();
    assert_eq!(conflict.conflicted_files, ["a.txt"]);
    assert!(report.results.iter().all(|r| r.verification.is_none()));
    assert_eq!(before, w.repo.snapshot(&[&w.repo.dir]));
}

#[test]
fn verified_merge_resolver_continues_text_conflicts_on_one_candidate() {
    use aether_worktrees::integrate;
    let w = batch_world(r#"{"verify":{"full":[{"run":"git --version"}]}}"#);
    w.repo.write("shared file.txt", "base\n");
    w.repo.git(&["add", "shared file.txt"]);
    w.repo.git(&["commit", "-m", "shared base"]);
    for branch in ["first", "second"] {
        let tree = w.sandbox.path(&format!("wt-{branch}"));
        common::write_file(&tree.join("shared file.txt"), branch);
        w.repo.git_in(&tree, &["add", "shared file.txt"]);
        w.repo.git_in(&tree, &["commit", "-m", "edit shared"]);
    }
    let mut plan = integrate::plan(&w.repo.dir, &integrate::Request { keep: true, verify: integrate::VerifyChoice::Full, only: vec!["first".into(), "second".into()], ..Default::default() }).unwrap();
    plan.entries.retain(|entry| entry.action == integrate::Action::Integrate);
    let approved = w.repo.git(&["rev-parse", "HEAD"]);
    let mut seen = 0;
    let report = integrate::apply_verified_merge_resolving(&plan, &approved, &mut |_| {}, &mut |branch, file, conflict, before, after| {
        seen += 1;
        assert!(branch == "first" || branch == "second");
        assert_eq!(file, "shared file.txt");
        assert!(conflict.contains("<<<<<<<") && before.len() <= 3 && after.len() <= 3);
        Ok("resolved\n".into())
    });
    assert!(report.completed(), "{report:?}");
    assert_eq!(seen, 2);
    assert_eq!(w.repo.git(&["show", "trunk:shared file.txt"]), "resolved");
}

#[test]
fn verified_merge_resolver_preserves_context_and_rejects_late_changes() {
    use aether_worktrees::integrate;
    for mode in ["success", "markers", "refusal", "late-source"] {
        let w = world(Some(PASSING));
        w.repo.git(&["config", "core.autocrlf", "false"]);
        w.repo.commit_file("shared.txt", "prefix\nbase\nsuffix\n", "shared ancestor");
        let left = w.repo.add_worktree("left", "trunk");
        let right = w.repo.add_worktree("right", "trunk");
        w.repo.commit_file_in(&left, "shared.txt", "prefix\nleft intent\nsuffix\n", "left");
        w.repo.commit_file_in(&right, "shared.txt", "prefix\nright intent\nsuffix\n", "right");
        let request = integrate::Request {
            keep: true, verify: integrate::VerifyChoice::Full,
            only: vec!["left".into(), "right".into()], ..Default::default()
        };
        let mut plan = integrate::plan(&w.repo.dir, &request).unwrap();
        plan.entries.retain(|e| e.action == integrate::Action::Integrate);
        let base = w.tip("trunk");
        let heads = [w.tip("left"), w.tip("right")];
        let bytes = [fs::read(left.join("shared.txt")).unwrap(), fs::read(right.join("shared.txt")).unwrap()];
        let mut calls = 0;
        let mut verified = false;
        let result = integrate::apply_verified_merge_resolving(&plan, &base,
            &mut |p| if matches!(p, integrate::Progress::Verification(_)) { verified = true; },
            &mut |_, file, hunk, before, after| {
                calls += 1;
                assert_eq!(file, "shared.txt");
                assert!(hunk.contains("left intent") && hunk.contains("right intent"));
                assert_eq!(before.replace("\r\n", "\n"), "prefix\n");
                assert_eq!(after.replace("\r\n", "\n"), "suffix\n");
                match mode {
                    "refusal" => return Err("callback unavailable".into()),
                    "markers" => return Ok("<<<<<<< still unresolved\n".into()),
                    "late-source" => w.repo.commit_file_in(&right, "late.txt", "changed plan", "unapproved"),
                    _ => {}
                }
                Ok("left intent\nright intent\n".into())
            });
        assert_eq!(calls, 1);
        assert_eq!(fs::read(left.join("shared.txt")).unwrap(), bytes[0]);
        assert_eq!(fs::read(right.join("shared.txt")).unwrap(), bytes[1]);
        assert_eq!(w.tip("left"), heads[0]);
        assert!(w.repo.git(&["status", "--porcelain"]).is_empty());
        if mode == "success" {
            assert!(result.completed() && verified, "{result:?}");
            assert_eq!(w.repo.git(&["show", "trunk:shared.txt"]), "prefix\nleft intent\nright intent\nsuffix");
            for head in &heads { w.repo.git(&["merge-base", "--is-ancestor", head, "trunk"]); }
        } else {
            assert!(!result.completed() && !verified, "{mode}: {result:?}");
            assert_eq!(w.tip("trunk"), base);
            if mode == "refusal" {
                assert!(result.results.iter().any(|entry| entry.outcome == integrate::Outcome::Conflict
                    && entry.detail.contains("callback unavailable")), "{result:?}");
            }
        }
    }
}

#[test]
fn batch_refuses_changed_sources_and_ignored_target_collisions() {
    use aether_worktrees::integrate;
    for changed in ["tip", "dirty", "ignored", "untracked"] {
        let w = batch_world(PASSING);
        let plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
        let tree = w.sandbox.path("wt-first");
        match changed {
            "tip" => w.repo.commit_file_in(&tree, "new.txt", "new", "new tip"),
            "dirty" => common::write_file(&tree.join("a.txt"), "uncommitted"),
            "ignored" => {
                common::write_file(&w.repo.dir.join(".git/info/exclude"), "first.txt\n");
                common::write_file(&w.repo.dir.join("first.txt"), "user data");
            }
            _ => common::write_file(&w.repo.dir.join("first.txt"), "user data"),
        }
        let before = w.repo.snapshot(&[&w.repo.dir, &tree]);
        let report = integrate::apply_batch(&plan, &mut |_| {});
        assert!(!report.completed(), "{changed}: {report:?}");
        assert!(report.results.iter().all(|r| r.verification.is_none()));
        assert_eq!(before, w.repo.snapshot(&[&w.repo.dir, &tree]), "{changed}");
        if changed == "ignored" { assert_eq!(fs::read_to_string(w.repo.dir.join("first.txt")).unwrap(), "user data"); }
    }
}

#[test]
fn batch_rechecks_tips_base_and_checked_checkout_after_the_gate() {
    use aether_worktrees::{integrate, verify};
    for changed in ["source", "base", "base-head", "base-dirty", "collision", "candidate", "candidate-index", "candidate-head"] {
        let w = batch_world(r#"{"verify":{"full":[{"run":"git rev-parse --show-toplevel"}]}}"#);
        let plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
        let base_before = w.tip("trunk");
        let first_before = w.tip("first");
        let report = integrate::apply_batch(&plan, &mut |event| {
            if let integrate::Progress::Verification(verify::Event::StepFinished { result }) = event {
                match changed {
                    "source" => w.repo.commit_file_in(&w.sandbox.path("wt-first"), "new.txt", "new", "new tip"),
                    "base" => w.repo.commit_file("new.txt", "new", "base moved"),
                    "base-head" => { w.repo.git(&["checkout", "--detach", &base_before]); }
                    "base-dirty" => common::write_file(&w.repo.dir.join("a.txt"), "base dirty"),
                    "collision" => common::write_file(&w.repo.dir.join("first.txt"), "user data"),
                    "candidate" => common::write_file(&PathBuf::from(result.output_tail.trim()).join("a.txt"), "gate mutation"),
                    "candidate-index" => {
                        let path = Path::new(result.output_tail.trim());
                        common::write_file(&path.join("a.txt"), "gate mutation");
                        w.repo.git_in(path, &["add", "a.txt"]);
                    }
                    _ => { w.repo.git_in(Path::new(result.output_tail.trim()), &["checkout", "--detach", &first_before]); }
                }
            }
        });
        assert!(!report.completed(), "{changed}: {report:?}");
        assert_eq!(report.results.iter().filter(|r| r.verification.is_some()).count(), 1);
        let dirty_candidate = matches!(changed, "candidate" | "candidate-index");
        assert_eq!(w.worktree_paths().len(), if dirty_candidate { 4 } else { 3 });
        if changed != "base" { assert_eq!(w.tip("trunk"), base_before); }
        assert!(w.sandbox.path("wt-first").exists() && w.sandbox.path("wt-second").exists());
        // The refused dirty temporary checkout must survive with the gate's data. It is
        // inside the fixture's TEMP root; remove only this fixture-owned change safely.
        if dirty_candidate {
            let leftover = w.worktree_paths().into_iter().map(PathBuf::from).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("aeb-")).unwrap();
            assert_eq!(fs::read_to_string(leftover.join("a.txt")).unwrap(), "gate mutation");
            w.repo.git_in(&leftover, &["restore", "--staged", "a.txt"]);
            w.repo.git_in(&leftover, &["restore", "a.txt"]);
            w.repo.git(&["worktree", "remove", path_arg(&leftover)]);
        }
    }
}

#[test]
fn batch_eligibility_keeps_existing_none_rebase_and_single_paths() {
    use aether_worktrees::{config::Strategy, integrate};
    let w = batch_world(PASSING);
    let mut plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
    assert!(plan.verifies_batch());
    plan.strategy = Strategy::Rebase;
    assert!(!plan.verifies_batch());
    plan.strategy = Strategy::Merge;
    plan.verify = integrate::VerifyChoice::None;
    assert!(!plan.verifies_batch());
    plan.verify = integrate::VerifyChoice::Full;
    plan.verification = None;
    assert!(!plan.verifies_batch());
    let single = integrate::plan(&w.repo.dir, &integrate::Request { only: vec!["first".into()], ..Default::default() }).unwrap();
    assert!(!single.verifies_batch());
    assert!(integrate::apply_batch(&single, &mut |_| {}).completed());
}

#[test]
fn batch_honors_checkout_hooks_and_preserves_ignored_temporary_files() {
    use aether_worktrees::integrate;
    for hook in ["failing-checkout", "ignored-merge", "moving-merge"] {
        let w = batch_world(PASSING);
        let plan = integrate::plan(&w.repo.dir, &Default::default()).unwrap();
        let before = w.tip("trunk");
        let (name, content) = match hook {
            "failing-checkout" => ("post-checkout", "#!/bin/sh\nexit 1\n".to_owned()),
            "ignored-merge" => {
                common::write_file(&w.repo.dir.join(".git/info/exclude"), "precious.local\n");
                ("post-merge", "#!/bin/sh\nprintf 'precious' > precious.local\n".to_owned())
            }
            _ => ("post-merge", format!("#!/bin/sh\ngit checkout --detach {before}\n")),
        };
        let path = w.repo.dir.join(".git/hooks").join(name);
        common::write_file(&path, &content);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let report = integrate::apply_batch(&plan, &mut |_| {});
        if hook == "ignored-merge" {
            assert!(report.completed(), "{report:?}");
            let leftover = w.worktree_paths().into_iter().map(PathBuf::from).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("aeb-")).unwrap();
            assert_eq!(fs::read_to_string(leftover.join("precious.local")).unwrap(), "precious");
            // Explicit fixture-owned cleanup only, never production forced removal.
            fs::remove_file(leftover.join("precious.local")).unwrap();
            w.repo.git(&["worktree", "remove", path_arg(&leftover)]);
        } else {
            assert!(!report.completed(), "{hook}: {report:?}");
            assert!(report.results.iter().all(|r| r.verification.is_none()));
            assert_eq!(w.tip("trunk"), before);
            assert_eq!(w.worktree_paths().len(), 3);
        }
    }
}

static RUNS: AtomicU32 = AtomicU32::new(0);

/// A repository whose base is `trunk`, with an optional committed `.aether/project.json`.
struct World {
    sandbox: Sandbox,
    repo: Repo,
}

fn world(config: Option<&str>) -> World {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    if let Some(config) = config {
        repo.config(config);
        repo.git(&["add", ".aether/project.json"]);
    }
    repo.commit_file("a.txt", "base\n", "first");
    World { sandbox, repo }
}

impl World {
    /// `integrate --repo <main checkout> <args>`, run from outside every worktree.
    fn integrate(&self, args: &[&str]) -> Run {
        self.integrate_from(&self.sandbox.root, &self.repo.dir, args)
    }

    fn integrate_from(&self, cwd: &Path, repo: &Path, args: &[&str]) -> Run {
        let trace = self.sandbox.path(&format!("trace-{}.jsonl", RUNS.fetch_add(1, Ordering::Relaxed)));
        let mut tool = self.sandbox.tool();
        // The tool's own temporary files stay inside the sandbox, where the test can see them.
        let tmp = self.tool_tmp();
        tool.current_dir(cwd)
            .env("GIT_TRACE2_EVENT", &trace)
            .env("TMP", &tmp)
            .env("TEMP", &tmp)
            .env("TMPDIR", &tmp)
            .args(["integrate", "--repo", path_arg(repo)])
            .args(args);
        let run = common::run(&mut tool);
        assert_only_safe_git_commands(&trace);
        run
    }

    fn tool_tmp(&self) -> PathBuf {
        let tmp = self.sandbox.path("tool-tmp");
        fs::create_dir_all(&tmp).unwrap();
        tmp
    }

    fn tip(&self, reference: &str) -> String {
        self.repo.git(&["rev-parse", reference])
    }

    /// Commit hashes on the line of `reference`: itself followed by its parents.
    fn parents(&self, reference: &str) -> Vec<String> {
        self.repo.git(&["rev-list", "--parents", "-1", reference]).split_whitespace().map(str::to_owned).collect()
    }

    fn worktree_paths(&self) -> Vec<String> {
        self.repo
            .git(&["worktree", "list", "--porcelain"])
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(str::to_owned)
            .collect()
    }
}

/// Reads git's trace of one run and checks every command the tool itself issued. Commands git
/// runs internally (their session id is nested: `parent/child`) are git's own business.
fn assert_only_safe_git_commands(trace: &Path) {
    let Ok(text) = fs::read_to_string(trace) else { return };
    const ALLOWED: [&str; 15] =
        ["rev-parse", "show-ref", "symbolic-ref", "config", "worktree", "for-each-ref", "status", "ls-files", "rev-list", "log", "merge", "rebase", "branch", "diff", "fmt-merge-msg"];
    const FORBIDDEN_ARGUMENTS: [&str; 8] = ["--force", "-f", "-D", "--hard", "--no-verify", "--delete", "-M", "-C"];
    for line in text.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else { continue };
        if event["event"] != "start" || event["sid"].as_str().is_none_or(|sid| sid.contains('/')) {
            continue;
        }
        let argv: Vec<&str> = event["argv"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let command = argv.get(1).copied().unwrap_or("");
        assert!(ALLOWED.contains(&command), "the tool ran a git command it must never run: {argv:?}");
        assert!(!argv.iter().any(|argument| FORBIDDEN_ARGUMENTS.contains(argument)), "forbidden argument in {argv:?}");
        match command {
            "worktree" => assert!(matches!(argv[2], "list" | "add" | "remove"), "{argv:?}"),
            "branch" => assert!(argv.len() == 4 && argv[2] == "-d", "branches are only ever deleted with -d: {argv:?}"),
            "config" => assert_eq!(argv[2], "--get", "{argv:?}"),
            _ => {}
        }
    }
}

fn entries(document: &Value) -> &Vec<Value> {
    document["entries"].as_array().expect("an entries array")
}

fn entry<'a>(document: &'a Value, branch: &str) -> &'a Value {
    entries(document).iter().find(|entry| entry["branch"] == branch).unwrap_or_else(|| panic!("no entry for {branch} in {document}"))
}

/// `(branch, field)` of every entry, in order; a detached worktree is `(detached)`.
fn column(document: &Value, field: &str) -> Vec<(String, String)> {
    entries(document)
        .iter()
        .map(|entry| (entry["branch"].as_str().unwrap_or("(detached)").to_owned(), entry[field].as_str().unwrap().to_owned()))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|(left, right)| ((*left).to_owned(), (*right).to_owned())).collect()
}

fn line_of<'a>(run: &'a Run, branch: &str) -> &'a str {
    let prefix = format!("{branch}: ");
    run.stdout.lines().find(|line| line.starts_with(&prefix)).unwrap_or_else(|| panic!("no line for {branch} in:\n{}\nstderr:\n{}", run.stdout, run.stderr))
}

#[test]
fn dry_run_prints_the_plan_in_safe_order_and_changes_nothing() {
    let w = world(Some(PASSING));
    let r = &w.repo;
    let done = r.add_worktree("done", "trunk");
    let stale = r.add_worktree("stale", "trunk");
    r.commit_dated(&stale, "stale.txt", "s\n", "stale work", "2024-01-05T12:00:00Z");
    r.git(&["branch", "loose-merged"]);
    r.commit_file("b.txt", "2\n", "second");
    // The older tip goes first even though its name sorts last.
    let old = r.add_worktree("zz/old-feature", "trunk");
    r.commit_dated(&old, "old.txt", "o\n", "old feature", "2024-02-01T12:00:00Z");
    let new = r.add_worktree("aa-new-feature", "trunk");
    r.commit_dated(&new, "new.txt", "n\n", "new feature", "2024-03-01T12:00:00Z");
    let wip = r.add_worktree("wip", "trunk");
    r.commit_file_in(&wip, "wip.txt", "w\n", "work in progress");
    common::write_file(&wip.join("scratch.txt"), "not committed\n");
    let detached = w.sandbox.path("wt-detached");
    r.git(&["worktree", "add", "-q", "--detach", path_arg(&detached), "trunk~1"]);
    r.git(&["branch", "loose-ahead", "stale"]);

    let checkouts = [r.dir.as_path(), &done, &stale, &old, &new, &wip, &detached];
    let before = r.snapshot(&checkouts);
    let index_before: Vec<Vec<u8>> = checkouts.iter().map(|checkout| r.index_bytes(checkout)).collect();

    let text = w.integrate(&[]);
    assert_eq!(text.code, 0, "{}", text.stderr);
    assert_eq!(text.stderr, "");
    let position = |needle: &str| text.stdout.find(needle).unwrap_or_else(|| panic!("{needle:?} not in:\n{}", text.stdout));
    assert!(text.stdout.contains("Base: trunk (rama del worktree principal)"), "{}", text.stdout);
    assert!(text.stdout.contains("Estrategia: merge"), "{}", text.stdout);
    assert!(text.stdout.contains("Verificación: completa"), "{}", text.stdout);
    assert!(text.stdout.contains("git rev-parse --show-toplevel (en .)"), "{}", text.stdout);
    assert!(position(" done ") < position(" zz/old-feature "), "{}", text.stdout);
    assert!(position(" zz/old-feature ") < position(" aa-new-feature "), "{}", text.stdout);
    assert!(position(" aa-new-feature ") < position(" stale "), "{}", text.stdout);
    assert!(text.stdout.contains("con cambios sin commitear: haz commit o guarda los cambios antes"), "{}", text.stdout);
    assert!(text.stdout.contains("2 ramas sin worktree"), "{}", text.stdout);
    assert_eq!(text.stdout.lines().last().unwrap(), "No se ha cambiado nada. Usa --apply para ejecutar este plan.");

    let json = w.integrate(&["--json"]);
    assert_eq!(json.code, 0, "{}", json.stderr);
    let document = json.json();
    assert_eq!(document["applied"], false);
    assert_eq!(document["base"]["branch"], "trunk");
    assert_eq!(document["base"]["source"], "main-worktree");
    assert!(common::same_path(document["base"]["worktree"].as_str().unwrap(), &r.dir), "{document}");
    assert_eq!(document["strategy"], "merge");
    assert_eq!(document["verify"]["level"], "full");
    assert_eq!(document["verify"]["source"], "config");
    assert_eq!(common::command_of(&document["verify"]["steps"][0]), "git rev-parse --show-toplevel");
    assert_eq!(document["blockers"], Value::Array(vec![]));
    assert_eq!(document["outOfScope"], 2);
    // Cleanups first, then branches that are only ahead (oldest tip first), then the ones the
    // base has moved under, then everything that is left alone.
    assert_eq!(
        column(&document, "action"),
        pairs(&[
            ("done", "cleanup"),
            ("zz/old-feature", "integrate"),
            ("aa-new-feature", "integrate"),
            ("stale", "integrate"),
            ("trunk", "skip"),
            ("wip", "skip"),
            ("(detached)", "skip"),
        ])
    );
    assert_eq!(entry(&document, "done")["result"], "planned");
    assert_eq!(entry(&document, "wip")["result"], "skipped");
    assert!(entry(&document, "wip")["reason"].as_str().unwrap().contains("con cambios sin commitear"), "{document}");
    assert!(entry(&document, "trunk")["reason"].as_str().unwrap().contains("rama base"), "{document}");
    assert!(common::same_path(entry(&document, "stale")["worktree"].as_str().unwrap(), &stale), "{document}");

    // Every other way of asking for a plan is just as harmless.
    for args in [vec!["--verify", "none"], vec!["--all-branches"], vec!["--strategy", "rebase"], vec!["--keep"], vec!["--only", "stale"]] {
        let run = w.integrate(&args);
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
        assert!(run.stdout.ends_with("No se ha cambiado nada. Usa --apply para ejecutar este plan.\n"), "{args:?}:\n{}", run.stdout);
    }
    let pointed_elsewhere = w.integrate_from(&w.sandbox.root, &wip, &[]);
    assert_eq!(pointed_elsewhere.code, 0, "{}", pointed_elsewhere.stderr);

    let index_after: Vec<Vec<u8>> = checkouts.iter().map(|checkout| r.index_bytes(checkout)).collect();
    assert!(index_before == index_after, "the dry-run rewrote an index file");
    assert_eq!(before, r.snapshot(&checkouts));
    assert_eq!(fs::read_to_string(wip.join("scratch.txt")).unwrap(), "not committed\n");
}

#[test]
fn apply_with_the_merge_strategy_adds_a_merge_commit_and_removes_worktree_and_branch() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature/login", "trunk");
    w.repo.commit_file_in(&feature, "login.txt", "login\n", "login form");
    let (base_before, feature_tip) = (w.tip("trunk"), w.tip("feature/login"));

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "feature/login").contains("integrada en trunk"), "{}", run.stdout);
    assert!(run.stdout.lines().last().unwrap().starts_with("Resumen: integradas 1, limpiadas 0,"), "{}", run.stdout);
    // The verification ran in the branch's worktree before the base was touched.
    assert!(run.stdout.contains("[1/1] git rev-parse --show-toplevel (en .)"), "{}", run.stdout);

    // A merge commit on the base: first parent the old base, second the branch.
    assert_eq!(w.parents("trunk")[1..], [base_before, feature_tip]);
    assert_eq!(w.repo.git(&["log", "-1", "--format=%s", "trunk"]), "Merge branch 'feature/login' into trunk");
    assert_eq!(fs::read_to_string(w.repo.dir.join("login.txt")).unwrap(), "login\n");
    assert_eq!(w.repo.git(&["status", "--porcelain"]), "");
    assert!(!feature.exists(), "the worktree directory is still there");
    assert_eq!(w.worktree_paths().len(), 1);
    assert!(!w.repo.has_branch("feature/login"));
}

#[test]
fn apply_reports_each_entry_in_json() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let done = w.repo.add_worktree("done", "trunk");
    let wip = w.repo.add_worktree("wip", "trunk");
    common::write_file(&wip.join("scratch.txt"), "x\n");

    let run = w.integrate(&["--apply", "--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(document["applied"], true);
    assert_eq!(document["completed"], true);
    assert_eq!(column(&document, "result"), pairs(&[("done", "cleaned"), ("feature", "integrated"), ("trunk", "skipped"), ("wip", "skipped")]));
    let integrated = entry(&document, "feature");
    assert_eq!(integrated["action"], "integrate");
    assert_eq!(integrated["cleanup"], "done");
    assert_eq!(integrated["conflictedFiles"], Value::Array(vec![]));
    // The verification report of that branch, run in its own worktree.
    assert_eq!(integrated["verification"]["result"], "passed");
    let ran_in = integrated["verification"]["steps"][0]["outputTail"].as_str().unwrap();
    assert!(ran_in.ends_with("wt-feature"), "{integrated}");
    assert_eq!(entry(&document, "done")["verification"], Value::Null);
    assert_eq!(entry(&document, "done")["cleanup"], "done");
    assert_eq!(document["summary"]["integrated"], 1);
    assert_eq!(document["summary"]["cleaned"], 1);
    assert_eq!(document["summary"]["skipped"], 2);
    // With --json the live output of the steps goes to stderr.
    assert!(run.stderr.contains("git rev-parse --show-toplevel"), "{}", run.stderr);
    assert!(!done.exists() && !feature.exists() && wip.exists());
}

#[test]
fn the_rebase_strategy_fast_forwards_the_base_to_the_rebased_commits() {
    for by_config in [false, true] {
        let config = if by_config { r#"{ "integrate": { "strategy": "rebase" }, "verify": { "full": [ { "run": "git rev-parse --verify HEAD" } ] } }"# } else { PASSING };
        let w = world(Some(config));
        let topic = w.repo.add_worktree("topic", "trunk");
        w.repo.commit_file_in(&topic, "topic.txt", "t\n", "topic work");
        w.repo.commit_file("b.txt", "2\n", "second");
        let base_before = w.tip("trunk");

        let args: &[&str] = if by_config { &["--apply"] } else { &["--apply", "--strategy", "rebase"] };
        let run = w.integrate(args);
        assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
        assert!(line_of(&run, "topic").contains("integrada en trunk"), "{}", run.stdout);

        // Linear history: the rebased commit sits directly on the old base tip.
        assert_eq!(w.parents("trunk")[1..], [base_before]);
        assert_eq!(w.repo.git(&["rev-list", "--merges", "trunk"]), "");
        assert_eq!(w.repo.git(&["log", "-1", "--format=%s", "trunk"]), "topic work");
        assert!(w.repo.dir.join("topic.txt").is_file() && w.repo.dir.join("b.txt").is_file());
        assert!(!topic.exists() && !w.repo.has_branch("topic"));
    }
}

#[test]
fn the_strategy_flag_wins_over_the_base_checkout_config() {
    let w = world(Some(r#"{ "integrate": { "strategy": "rebase" }, "verify": { "full": [ { "run": "git rev-parse --verify HEAD" } ] } }"#));
    let topic = w.repo.add_worktree("topic", "trunk");
    w.repo.commit_file_in(&topic, "topic.txt", "t\n", "topic work");

    assert!(w.integrate(&[]).stdout.contains("Estrategia: rebase"));
    let run = w.integrate(&["--apply", "--strategy", "merge"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.parents("trunk").len(), 3, "expected a merge commit");
}

#[test]
fn a_diverged_branch_is_updated_with_the_base_before_it_is_merged() {
    let w = world(Some(PASSING));
    let topic = w.repo.add_worktree("topic", "trunk");
    w.repo.commit_file_in(&topic, "topic.txt", "t\n", "topic work");
    w.repo.commit_file("b.txt", "2\n", "second");
    let (base_before, topic_before) = (w.tip("trunk"), w.tip("topic"));

    let run = w.integrate(&["--apply", "--keep"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);

    // The branch first took the base in (so the verification saw the combined tree) ...
    assert_eq!(w.parents("topic")[1..], [topic_before, base_before.clone()]);
    // ... and the base then got a merge commit of its own.
    assert_eq!(w.parents("trunk")[1..], [base_before, w.tip("topic")]);
    // Both merge commits read as if the user had typed the merges.
    assert_eq!(w.repo.git(&["log", "-1", "--format=%s", "topic"]), "Merge branch 'trunk' into topic");
    assert_eq!(w.repo.git(&["log", "-1", "--format=%s", "trunk"]), "Merge branch 'topic' into trunk");
    assert!(w.repo.dir.join("topic.txt").is_file());
}

#[test]
fn keep_integrates_but_leaves_worktree_and_branch() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let done = w.repo.add_worktree("done", "trunk");
    let feature_tip = w.tip("feature");

    let run = w.integrate(&["--apply", "--keep"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "feature").contains("integrada en trunk") && line_of(&run, "feature").contains("--keep"), "{}", run.stdout);
    // An already-merged branch has nothing to integrate and nothing is removed.
    assert!(line_of(&run, "done").starts_with("done: omitida:"), "{}", run.stdout);

    assert_eq!(w.parents("trunk")[2], feature_tip);
    assert!(feature.is_dir() && done.is_dir());
    assert!(w.repo.has_branch("feature") && w.repo.has_branch("done"));
    assert_eq!(w.worktree_paths().len(), 3);
}

#[test]
fn a_merged_branch_is_cleaned_without_touching_the_base() {
    let w = world(None);
    let done = w.repo.add_worktree("done", "trunk");
    w.repo.commit_file("b.txt", "2\n", "second");
    let base_before = w.tip("trunk");

    // Nothing is integrated, so no verification is needed for this to run.
    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "done").starts_with("done: limpiada"), "{}", run.stdout);
    assert!(run.stdout.contains("limpiadas 1"), "{}", run.stdout);

    assert_eq!(w.tip("trunk"), base_before);
    assert!(!done.exists() && !w.repo.has_branch("done"));
    assert_eq!(w.worktree_paths().len(), 1);
}

/// `clash` and the base change the same line; `later` is a harmless diverged branch that
/// comes after it; `done` is already merged.
fn conflicting_world() -> (World, PathBuf, PathBuf) {
    let w = world(Some(PASSING));
    let clash = w.repo.add_worktree("clash", "trunk");
    w.repo.commit_dated(&clash, "a.txt", "clash\n", "clash change", "2024-01-01T12:00:00Z");
    let later = w.repo.add_worktree("later", "trunk");
    w.repo.commit_dated(&later, "later.txt", "l\n", "later change", "2024-06-01T12:00:00Z");
    w.repo.add_worktree("done", "trunk");
    w.repo.commit_file("a.txt", "trunk\n", "trunk change");
    (w, clash, later)
}

#[test]
fn a_conflict_is_aborted_never_resolved_and_stops_the_whole_run() {
    for strategy in ["merge", "rebase"] {
        let (w, clash, later) = conflicting_world();
        let (base_before, clash_before, later_before) = (w.tip("trunk"), w.tip("clash"), w.tip("later"));

        let run = w.integrate(&["--apply", "--strategy", strategy]);
        assert_eq!(run.code, 1, "{strategy}:\n{}\n{}", run.stdout, run.stderr);
        assert!(line_of(&run, "done").starts_with("done: limpiada"), "{}", run.stdout);
        assert!(line_of(&run, "clash").starts_with("clash: conflicto: a.txt"), "{}", run.stdout);
        assert_eq!(line_of(&run, "later"), "later: no intentada");
        assert!(run.stdout.contains("conflictos 1") && run.stdout.contains("no intentadas 1"), "{}", run.stdout);

        // The branch is exactly where it was: same tip, same file, nothing in progress.
        assert_eq!(w.tip("clash"), clash_before, "{strategy}");
        assert_eq!(w.repo.git_in(&clash, &["symbolic-ref", "--short", "HEAD"]), "clash");
        assert_eq!(w.repo.git_in(&clash, &["status", "--porcelain"]), "");
        assert_eq!(fs::read_to_string(clash.join("a.txt")).unwrap(), "clash\n");
        let status = w.sandbox.run(&["status", "--json", "--repo", path_arg(&w.repo.dir)]).json();
        assert_eq!(entry(&status, "clash")["operation"], Value::Null);
        // The base and the branch that was never reached are untouched; nothing unmerged was deleted.
        assert_eq!(w.tip("trunk"), base_before);
        assert_eq!(w.tip("later"), later_before);
        assert!(later.is_dir() && clash.is_dir());
        assert!(w.repo.has_branch("clash") && w.repo.has_branch("later"));

        let json = w.integrate(&["--apply", "--json", "--strategy", strategy]).json();
        assert_eq!(json["completed"], false);
        assert_eq!(entry(&json, "clash")["result"], "conflict");
        assert_eq!(entry(&json, "clash")["conflictedFiles"], serde_json::json!(["a.txt"]));
        assert_eq!(entry(&json, "later")["result"], "not-attempted");
        assert_eq!(w.tip("clash"), clash_before);
    }
}

#[test]
fn a_failed_verification_stops_the_run_and_leaves_the_base_untouched() {
    let w = world(Some(FAILING));
    let first = w.repo.add_worktree("first", "trunk");
    w.repo.commit_dated(&first, "first.txt", "1\n", "first branch", "2024-01-01T12:00:00Z");
    let second = w.repo.add_worktree("second", "trunk");
    w.repo.commit_dated(&second, "second.txt", "2\n", "second branch", "2024-06-01T12:00:00Z");
    w.repo.commit_file("b.txt", "2\n", "trunk moves");
    let (base_before, first_before, second_before) = (w.tip("trunk"), w.tip("first"), w.tip("second"));

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "first").starts_with(&format!("first: verificación fallida: {FAILING_COMMAND}")), "{}", run.stdout);
    // The report says truthfully where the branch was left.
    assert!(line_of(&run, "first").contains("conserva la actualización"), "{}", run.stdout);
    assert_eq!(line_of(&run, "second"), "second: no intentada");

    assert_eq!(w.tip("trunk"), base_before);
    assert_eq!(w.parents("first")[1..], [first_before, base_before.clone()], "the branch keeps the update with the base");
    assert_eq!(w.tip("second"), second_before);
    assert!(first.is_dir() && second.is_dir() && w.repo.has_branch("first") && w.repo.has_branch("second"));
    assert_eq!(w.repo.git_in(&first, &["status", "--porcelain"]), "");

    // Asking for no verification is explicit, and then nothing is run.
    let unverified = w.integrate(&["--apply", "--verify", "none", "--json"]);
    assert_eq!(unverified.code, 0, "{}\n{}", unverified.stdout, unverified.stderr);
    let document = unverified.json();
    assert_eq!(document["verify"]["level"], "none");
    assert_eq!(column(&document, "result")[..2], pairs(&[("first", "integrated"), ("second", "integrated")]));
    assert_eq!(entry(&document, "first")["verification"], Value::Null);
    assert!(!unverified.stderr.contains(FAILING_COMMAND), "{}", unverified.stderr);
    assert!(w.repo.dir.join("first.txt").is_file() && w.repo.dir.join("second.txt").is_file());
    assert!(!first.exists() && !second.exists());
}

#[test]
fn quick_verification_uses_the_quick_steps() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");

    let run = w.integrate(&["--apply", "--verify", "quick", "--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(document["verify"]["level"], "quick");
    assert_eq!(common::command_of(&entry(&document, "feature")["verification"]["steps"][0]), "git rev-parse --is-inside-work-tree");
}

#[test]
fn without_a_configured_verification_nothing_is_integrated_unless_none_is_asked_for() {
    let w = world(None);
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let done = w.repo.add_worktree("done", "trunk");
    let (base_before, feature_before) = (w.tip("trunk"), w.tip("feature"));

    let plan = w.integrate(&[]);
    assert_eq!(plan.code, 0);
    assert!(plan.stdout.contains("no hay verificación configurada"), "{}", plan.stdout);
    assert!(plan.stdout.contains("--verify none"), "{}", plan.stdout);

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "feature").starts_with("feature: no intentada"), "{}", run.stdout);
    assert!(line_of(&run, "feature").contains("no hay verificación configurada"), "{}", run.stdout);
    // The cleanup of a merged branch integrates nothing, so it still runs.
    assert!(line_of(&run, "done").starts_with("done: limpiada"), "{}", run.stdout);
    assert_eq!((w.tip("trunk"), w.tip("feature")), (base_before, feature_before));
    assert!(feature.is_dir() && !done.exists());

    let explicit = w.integrate(&["--apply", "--verify", "none"]);
    assert_eq!(explicit.code, 0, "{}\n{}", explicit.stdout, explicit.stderr);
    assert!(w.repo.dir.join("f.txt").is_file());
}

#[test]
fn a_worktree_with_uncommitted_changes_is_never_integrated_nor_removed() {
    let w = world(Some(PASSING));
    // Ahead, with a modified tracked file and an untracked one.
    let wip = w.repo.add_worktree("wip", "trunk");
    w.repo.commit_file_in(&wip, "wip.txt", "committed\n", "wip");
    common::write_file(&wip.join("wip.txt"), "edited, not committed\n");
    common::write_file(&wip.join("notes.txt"), "untracked\n");
    // Already merged, with only an untracked file.
    let done = w.repo.add_worktree("done", "trunk");
    common::write_file(&done.join("keep-me.txt"), "untracked in a merged worktree\n");
    // Something that does get integrated in the same run.
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let (wip_before, done_before) = (w.tip("wip"), w.tip("done"));

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    for branch in ["wip", "done"] {
        assert!(line_of(&run, branch).contains("omitida: con cambios sin commitear"), "{}", run.stdout);
    }
    assert!(line_of(&run, "feature").contains("integrada en trunk"), "{}", run.stdout);

    assert_eq!(fs::read_to_string(wip.join("wip.txt")).unwrap(), "edited, not committed\n");
    assert_eq!(fs::read_to_string(wip.join("notes.txt")).unwrap(), "untracked\n");
    assert_eq!(fs::read_to_string(done.join("keep-me.txt")).unwrap(), "untracked in a merged worktree\n");
    assert_eq!((w.tip("wip"), w.tip("done")), (wip_before, done_before));
    assert!(w.repo.has_branch("wip") && w.repo.has_branch("done"));
    assert!(!w.repo.dir.join("wip.txt").exists(), "the dirty branch reached the base");
}

#[test]
fn only_restricts_the_run_to_the_named_branches() {
    let w = world(Some(PASSING));
    let one = w.repo.add_worktree("one", "trunk");
    w.repo.commit_file_in(&one, "one.txt", "1\n", "one");
    let two = w.repo.add_worktree("two", "trunk");
    w.repo.commit_file_in(&two, "two.txt", "2\n", "two");
    let three = w.repo.add_worktree("three", "trunk");
    w.repo.commit_file_in(&three, "three.txt", "3\n", "three");
    w.repo.git(&["branch", "loose", "one"]);
    let one_before = w.tip("one");

    let plan = w.integrate(&["--only", "two", "--only=three", "--json"]).json();
    let mut planned: Vec<&str> = entries(&plan).iter().map(|entry| entry["branch"].as_str().unwrap()).collect();
    planned.sort_unstable();
    assert_eq!(planned, ["three", "two"]);

    let run = w.integrate(&["--apply", "--only", "two"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(w.repo.dir.join("two.txt").is_file());
    assert!(!w.repo.dir.join("one.txt").exists() && !w.repo.dir.join("three.txt").exists());
    assert_eq!(w.tip("one"), one_before);
    assert!(one.is_dir() && three.is_dir() && !two.exists());

    // A branch without a worktree is only acted on with --all-branches, even when named.
    let named = w.integrate(&["--only", "loose", "--json"]).json();
    assert_eq!(column(&named, "action"), pairs(&[("loose", "skip")]));
    assert!(entry(&named, "loose")["reason"].as_str().unwrap().contains("--all-branches"), "{named}");

    // A name that is not a local branch is a usage error.
    let before = w.repo.snapshot(&[w.repo.dir.as_path()]);
    for args in [vec!["--only", "no-such-branch"], vec!["--apply", "--only", "three", "--only", "no-such-branch"]] {
        let unknown = w.integrate(&args);
        assert_eq!(unknown.code, 2, "{args:?}: {}", unknown.stdout);
        assert_eq!(unknown.stdout, "");
        assert!(unknown.stderr.contains("no-such-branch") && unknown.stderr.contains("--help"), "{}", unknown.stderr);
    }
    assert_eq!(before, w.repo.snapshot(&[w.repo.dir.as_path()]));
}

#[test]
fn all_branches_integrates_a_branch_without_a_worktree_through_a_temporary_one() {
    let w = world(Some(PASSING));
    let scratch = w.repo.add_worktree("scratch", "trunk");
    w.repo.commit_file_in(&scratch, "loose.txt", "loose\n", "loose work");
    w.repo.git(&["branch", "loose-ahead", "scratch"]);
    w.repo.git(&["branch", "loose-merged", "trunk"]);
    // Leave `scratch` itself out of the picture: remove its worktree and move it back.
    w.repo.git(&["worktree", "remove", path_arg(&scratch)]);
    w.repo.git(&["branch", "-f", "scratch", "trunk"]);
    w.repo.git(&["branch", "-d", "scratch"]);
    let loose_tip = w.tip("loose-ahead");

    // Without the flag both are out of scope.
    let default_plan = w.integrate(&["--json"]).json();
    assert_eq!(default_plan["outOfScope"], 2);
    assert_eq!(column(&default_plan, "action"), pairs(&[("trunk", "skip")]));

    let run = w.integrate(&["--apply", "--all-branches", "--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(column(&document, "result"), pairs(&[("loose-merged", "cleaned"), ("loose-ahead", "integrated"), ("trunk", "skipped")]));
    assert_eq!(entry(&document, "loose-ahead")["worktree"], Value::Null);
    // The verification ran in the temporary worktree, inside the tool's temp directory.
    let ran_in = entry(&document, "loose-ahead")["verification"]["steps"][0]["outputTail"].as_str().unwrap();
    assert!(ran_in.contains("tool-tmp"), "{document}");

    assert_eq!(w.parents("trunk")[2], loose_tip);
    assert!(w.repo.dir.join("loose.txt").is_file());
    assert!(!w.repo.has_branch("loose-ahead") && !w.repo.has_branch("loose-merged"));
    // The temporary worktree is gone, from git's list and from disk.
    assert_eq!(w.worktree_paths().len(), 1);
    assert!(!w.repo.git(&["worktree", "list", "--porcelain"]).contains("prunable"));
    assert_eq!(fs::read_dir(w.tool_tmp()).unwrap().count(), 0, "the temporary worktree was left behind");
}

#[test]
fn ordinary_gate_keeps_ignored_evidence_in_a_temporary_checkout_after_success() {
    let w = world(Some(r#"{"verify":{"full":[{"run":"node -e \"require('fs').writeFileSync('proof.local','preserve')\""}]}}"#));
    let source = w.repo.add_worktree("source", "trunk");
    w.repo.commit_file_in(&source, ".gitignore", "proof.local\n", "ignore local proof");
    let candidate = w.tip("source");
    w.repo.git(&["worktree", "remove", path_arg(&source)]);

    let run = w.integrate(&["--apply", "--only", "source", "--all-branches"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.parents("trunk")[2], candidate);
    assert!(w.repo.has_branch("source"), "{}", run.stdout);
    assert!(line_of(&run, "source").contains("proof.local"), "{}", run.stdout);
    let leftover = fs::read_dir(w.tool_tmp()).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read_to_string(leftover.join("proof.local")).unwrap(), "preserve");
    assert_eq!(w.repo.git_in(&leftover, &["rev-parse", "HEAD"]), candidate);
}

#[test]
fn ordinary_gate_preserves_a_temporary_checkout_that_switched_branches() {
    let w = world(Some(r#"{"verify":{"full":[{"run":"git symbolic-ref HEAD refs/heads/spare"}]}}"#));
    let source = w.repo.add_worktree("source", "trunk");
    w.repo.commit_file_in(&source, "candidate.txt", "candidate\n", "candidate");
    w.repo.git(&["branch", "spare", "source"]);
    w.repo.git(&["worktree", "remove", path_arg(&source)]);
    let (base, candidate) = (w.tip("trunk"), w.tip("source"));

    let run = w.integrate(&["--apply", "--only", "source", "--all-branches"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.tip("trunk"), base);
    assert_eq!(w.tip("source"), candidate);
    assert!(run.stdout.contains("worktree temporal"), "{}", run.stdout);
    let leftover = fs::read_dir(w.tool_tmp()).unwrap().next().unwrap().unwrap().path();
    assert_eq!(w.repo.git_in(&leftover, &["symbolic-ref", "HEAD"]), "refs/heads/spare");
}

#[test]
fn ordinary_gate_reports_candidate_changes_even_when_the_step_fails() {
    let w = world(Some(r#"{"verify":{"full":[{"run":"node -e \"require('fs').writeFileSync('a.txt','edited'); process.exit(1)\""}]}}"#));
    let source = w.repo.add_worktree("source", "trunk");
    w.repo.commit_file_in(&source, "candidate.txt", "candidate\n", "candidate");
    let (base, candidate) = (w.tip("trunk"), w.tip("source"));

    let run = w.integrate(&["--apply", "--only", "source"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.tip("trunk"), base);
    assert_eq!(w.tip("source"), candidate);
    assert_eq!(fs::read_to_string(source.join("a.txt")).unwrap(), "edited");
    let detail = line_of(&run, "source");
    assert!(detail.starts_with("source: verificación fallida:"), "{detail}");
    assert!(detail.contains("cambió la rama candidata"), "{detail}");
    assert!(!detail.contains("ni la rama ni trunk cambiaron"), "{detail}");
}

#[test]
fn ordinary_gate_preserves_dirty_temporary_candidate_output() {
    let w = world(Some(r#"{"verify":{"full":[{"run":"node -e \"require('fs').writeFileSync('gate-draft.txt','preserve')\""}]}}"#));
    let source = w.repo.add_worktree("source", "trunk");
    w.repo.commit_file_in(&source, "candidate.txt", "candidate\n", "candidate");
    let candidate = w.tip("source");
    w.repo.git(&["worktree", "remove", path_arg(&source)]);
    let base_before = w.tip("trunk");

    let run = w.integrate(&["--apply", "--only", "source", "--all-branches", "--verify", "full"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.tip("trunk"), base_before);
    assert!(w.repo.has_branch("source"));
    let orphan = w.worktree_paths().into_iter().map(PathBuf::from).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("aether-worktrees-integrate-")).unwrap();
    assert_eq!(w.repo.git_in(&orphan, &["rev-parse", "HEAD"]), candidate);
    assert_eq!(fs::read_to_string(orphan.join("gate-draft.txt")).unwrap(), "preserve");
}

#[test]
fn ordinary_gate_refuses_a_verification_that_edits_the_candidate() {
    let w = world(Some(r#"{ "verify": { "full": [ { "run": "node -e \"require('fs').writeFileSync('a.txt','gate edit')\"" } ] } }"#));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "feature.txt", "candidate\n", "candidate");
    let (base_before, candidate_before) = (w.tip("trunk"), w.tip("feature"));

    let run = w.integrate(&["--apply", "--only", "feature", "--verify", "full", "--keep"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.tip("trunk"), base_before);
    assert_eq!(w.tip("feature"), candidate_before);
    assert!(feature.is_dir() && w.repo.has_branch("feature"));
    assert!(fs::read_to_string(feature.join("a.txt")).unwrap().contains("gate edit"), "preserve gate evidence");
    assert!(run.stdout.contains("cambió la rama candidata"), "{}", run.stdout);
}

#[test]
fn ordinary_gate_refuses_and_preserves_verification_untracked_output() {
    let w = world(Some(r#"{ "verify": { "full": [ { "run": "node -e \"require('fs').writeFileSync('draft.txt','keep me')\"" } ] } }"#));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "feature.txt", "candidate\n", "candidate");
    let (base_before, candidate_before) = (w.tip("trunk"), w.tip("feature"));

    let run = w.integrate(&["--apply", "--only", "feature", "--verify", "full", "--keep"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.tip("trunk"), base_before);
    assert_eq!(w.tip("feature"), candidate_before);
    assert!(feature.is_dir() && w.repo.has_branch("feature"));
    assert_eq!(fs::read_to_string(feature.join("draft.txt")).unwrap(), "keep me");
}

#[test]
fn ordinary_gate_rechecks_the_exact_candidate_and_base_after_verification() {
    use aether_worktrees::{integrate, verify};
    for mutation in ["candidate-tip", "base-tip", "base-dirty", "candidate-index"] {
        let w = world(Some(r#"{"verify":{"full":[{"run":"git rev-parse --show-toplevel"}]}}"#));
        let feature = w.repo.add_worktree("feature", "trunk");
        w.repo.commit_file_in(&feature, "feature.txt", "candidate\n", "candidate");
        let plan = integrate::plan(&w.repo.dir, &integrate::Request {
            only: vec!["feature".into()], keep: true, ..Default::default()
        }).unwrap();
        let (base_before, candidate_before) = (w.tip("trunk"), w.tip("feature"));
        let report = integrate::apply(&plan, &mut |event| {
            if let integrate::Progress::Verification(verify::Event::StepFinished { result }) = event {
                let candidate = PathBuf::from(result.output_tail.trim());
                match mutation {
                    "candidate-tip" => { w.repo.git_in(&candidate, &["-c", "user.name=Gate", "-c", "user.email=gate@example.invalid", "commit", "--allow-empty", "-m", "gate candidate"]); },
                    "base-tip" => { w.repo.commit_file("base-drift.txt", "base", "gate base commit"); },
                    "base-dirty" => { common::write_file(&w.repo.dir.join("a.txt"), "base gate edit"); },
                    _ => { common::write_file(&candidate.join("a.txt"), "indexed gate edit"); w.repo.git_in(&candidate, &["add", "a.txt"]); }
                }
            }
        });
        assert!(!report.completed(), "{mutation}: {report:?}");
        assert_eq!(report.results.iter().filter(|r| r.verification.is_some()).count(), 1);
        match mutation {
            "base-tip" => { assert_ne!(w.tip("trunk"), base_before); assert!(w.repo.dir.join("base-drift.txt").is_file()); }
            "candidate-tip" => { assert_eq!(w.tip("trunk"), base_before); assert_ne!(w.tip("feature"), candidate_before); }
            _ => { assert_eq!(w.tip("trunk"), base_before, "{mutation}"); assert_eq!(w.tip("feature"), candidate_before, "{mutation}"); }
        }
        assert!(feature.is_dir() && w.repo.has_branch("feature"), "{mutation}");
        if mutation == "candidate-index" { assert_eq!(fs::read_to_string(feature.join("a.txt")).unwrap(), "indexed gate edit"); }
    }
}

#[test]
fn ordinary_gate_preserves_the_configured_shortlog_and_unambiguous_merge_name() {
    for (log, tag) in [("true", false), ("1", false), ("false", true)] {
        let w = world(Some(PASSING));
        let source = w.repo.add_worktree("source", "trunk");
        w.repo.commit_file_in(&source, "one", "1\n", "first");
        w.repo.commit_file_in(&source, "two", "2\n", "second");
        let tip = w.tip("source");
        w.repo.git(&["config", "merge.log", log]);
        if tag { w.repo.git(&["tag", "source", "trunk"]); }

        let run = w.integrate(&["--apply", "--only", "source", "--verify", "none", "--keep"]);
        assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
        assert_eq!(w.parents("trunk")[2], tip);
        let expected = match log {
            "true" => "Merge branch 'source' into trunk\n\n* source:\n  second\n  first",
            "1" => "Merge branch 'source' into trunk\n\n* source: (2 commits)\n  second\n  ...",
            _ => "Merge branch 'refs/heads/source' into trunk",
        };
        assert_eq!(w.repo.git(&["log", "-1", "--format=%B", "trunk"]), expected);
    }
}

#[test]
fn ordinary_gate_integrates_the_exact_candidate_that_passed() {
    use aether_worktrees::{integrate, verify};
    let w = world(Some(r#"{"verify":{"full":[{"run":"git rev-parse HEAD"}]}}"#));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "feature.txt", "candidate\n", "candidate");
    let plan = integrate::plan(&w.repo.dir, &integrate::Request {
        only: vec!["feature".into()], keep: true, ..Default::default()
    }).unwrap();
    let base_before = w.tip("trunk");
    let mut verified_tip = None;
    let report = integrate::apply(&plan, &mut |event| {
        if let integrate::Progress::Verification(verify::Event::StepFinished { result }) = event {
            verified_tip = Some(result.output_tail.trim().to_owned());
        }
    });
    assert!(report.completed(), "{report:?}");
    let parents = w.parents("trunk");
    assert_eq!(parents[1], base_before);
    assert_eq!(parents[2], verified_tip.expect("verification ran"));
}

#[test]
fn the_temporary_worktree_is_removed_after_a_conflict_too() {
    let w = world(Some(PASSING));
    let scratch = w.repo.add_worktree("scratch", "trunk");
    w.repo.commit_file_in(&scratch, "a.txt", "loose\n", "loose change");
    w.repo.git(&["branch", "loose-clash", "scratch"]);
    w.repo.git(&["worktree", "remove", path_arg(&scratch)]);
    w.repo.git(&["branch", "-f", "scratch", "trunk"]);
    w.repo.git(&["branch", "-d", "scratch"]);
    w.repo.commit_file("a.txt", "trunk\n", "trunk change");
    let (base_before, loose_before) = (w.tip("trunk"), w.tip("loose-clash"));

    let run = w.integrate(&["--apply", "--all-branches"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "loose-clash").starts_with("loose-clash: conflicto: a.txt"), "{}", run.stdout);
    assert_eq!((w.tip("trunk"), w.tip("loose-clash")), (base_before, loose_before));
    assert_eq!(w.worktree_paths().len(), 1);
    assert_eq!(fs::read_dir(w.tool_tmp()).unwrap().count(), 0);
}

#[test]
fn a_base_worktree_with_modified_files_refuses_the_run_before_anything_happens() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let done = w.repo.add_worktree("done", "trunk");
    common::write_file(&w.repo.dir.join("a.txt"), "edited in the base worktree\n");
    let checkouts = [w.repo.dir.as_path(), feature.as_path(), done.as_path()];
    let before = w.repo.snapshot(&checkouts);

    let plan = w.integrate(&[]);
    assert_eq!(plan.code, 0);
    assert!(plan.stdout.contains("--apply se negará"), "{}", plan.stdout);

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("trunk") && run.stderr.contains("cambios sin commitear"), "{}", run.stderr);
    // Not even the cleanup of the merged branch ran.
    assert_eq!(before, w.repo.snapshot(&checkouts));
    assert_eq!(fs::read_to_string(w.repo.dir.join("a.txt")).unwrap(), "edited in the base worktree\n");
    assert!(done.is_dir());

    let json = w.integrate(&["--apply", "--json"]);
    assert_eq!(json.code, 1);
    let document = json.json();
    assert_eq!(document["completed"], false);
    assert_eq!(document["blockers"].as_array().unwrap().len(), 1);
    assert_eq!(column(&document, "result"), pairs(&[("done", "not-attempted"), ("feature", "not-attempted"), ("trunk", "skipped")]));
}

#[test]
fn untracked_files_in_the_base_worktree_do_not_block_and_are_left_alone() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    common::write_file(&w.repo.dir.join("reports/notes.txt"), "kept out of git on purpose\n");

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(w.repo.dir.join("f.txt").is_file());
    assert_eq!(fs::read_to_string(w.repo.dir.join("reports/notes.txt")).unwrap(), "kept out of git on purpose\n");
    assert_eq!(w.repo.git(&["status", "--porcelain"]), "?? reports/");
}

#[test]
fn an_untracked_file_the_branch_would_overwrite_stops_the_run_with_the_base_untouched() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "from the branch\n", "feature");
    common::write_file(&w.repo.dir.join("f.txt"), "untracked in the base worktree\n");
    let (base_before, feature_before) = (w.tip("trunk"), w.tip("feature"));

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "feature").starts_with("feature: falló:"), "{}", run.stdout);
    assert_eq!((w.tip("trunk"), w.tip("feature")), (base_before, feature_before));
    assert_eq!(fs::read_to_string(w.repo.dir.join("f.txt")).unwrap(), "untracked in the base worktree\n");
    assert!(feature.is_dir() && w.repo.has_branch("feature"));
    let status = w.sandbox.run(&["status", "--json", "--repo", path_arg(&w.repo.dir)]).json();
    assert_eq!(entry(&status, "trunk")["operation"], Value::Null);
}

#[test]
fn the_base_may_live_in_a_linked_worktree_and_the_main_worktree_is_never_removed() {
    // The main worktree is on `other`; the base `trunk` is checked out in a linked worktree.
    let w = world(Some(PASSING));
    w.repo.git(&["checkout", "-q", "-b", "other"]);
    w.repo.commit_file("other.txt", "o\n", "other work");
    let base_checkout = w.sandbox.path("wt-trunk");
    w.repo.git(&["worktree", "add", "-q", path_arg(&base_checkout), "trunk"]);
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let other_before = w.tip("other");

    let run = w.integrate(&["--apply", "--base", "trunk", "--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert!(common::same_path(document["base"]["worktree"].as_str().unwrap(), &base_checkout), "{document}");
    assert_eq!(entry(&document, "feature")["result"], "integrated");
    assert_eq!(entry(&document, "other")["result"], "skipped");
    assert!(entry(&document, "other")["reason"].as_str().unwrap().contains("worktree principal"), "{document}");

    assert!(base_checkout.join("f.txt").is_file());
    assert_eq!(w.tip("other"), other_before);
    assert!(w.repo.dir.is_dir() && w.repo.has_branch("other"));
}

#[test]
fn a_base_that_is_not_checked_out_anywhere_refuses_the_run() {
    let w = world(Some(PASSING));
    w.repo.git(&["checkout", "-q", "-b", "other"]);
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let before = w.repo.snapshot(&[w.repo.dir.as_path(), feature.as_path()]);

    let plan = w.integrate(&["--base", "trunk"]);
    assert_eq!(plan.code, 0, "{}", plan.stderr);
    assert!(plan.stdout.contains("--apply se negará") && plan.stdout.contains("no está en ningún worktree"), "{}", plan.stdout);

    let run = w.integrate(&["--apply", "--base", "trunk"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("no está en ningún worktree"), "{}", run.stderr);
    assert_eq!(before, w.repo.snapshot(&[w.repo.dir.as_path(), feature.as_path()]));
}

#[test]
fn the_base_checkout_config_governs_even_when_the_branch_carries_another_one() {
    let w = world(Some(FAILING));
    // The branch replaces the gate with one that passes and asks for another strategy.
    let feature = w.repo.add_worktree("feature", "trunk");
    common::write_file(
        &feature.join(".aether/project.json"),
        r#"{ "integrate": { "strategy": "rebase" }, "verify": { "full": [ { "run": "git rev-parse --verify HEAD" } ] } }"#,
    );
    w.repo.git_in(&feature, &["add", ".aether/project.json"]);
    w.repo.git_in(&feature, &["commit", "-q", "-m", "weaken the gate"]);
    let base_before = w.tip("trunk");

    // Pointed at the branch's own worktree, which is where a mission would run it from.
    for repo in [feature.as_path(), w.repo.dir.as_path()] {
        let plan = w.integrate_from(&w.sandbox.root, repo, &[]);
        assert!(plan.stdout.contains("Estrategia: merge"), "{}", plan.stdout);
        assert!(plan.stdout.contains(FAILING_COMMAND), "{}", plan.stdout);

        let run = w.integrate_from(&w.sandbox.root, repo, &["--apply"]);
        assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
        assert!(line_of(&run, "feature").starts_with(&format!("feature: verificación fallida: {FAILING_COMMAND}")), "{}", run.stdout);
        assert_eq!(w.tip("trunk"), base_before);
    }
}

#[test]
fn a_base_named_differently_by_the_base_checkout_config_is_an_error() {
    let w = world(Some(r#"{ "base": "trunk" }"#));
    w.repo.git(&["branch", "release"]);
    let feature = w.repo.add_worktree("feature", "trunk");
    // The branch's config points the integration somewhere else.
    common::write_file(&feature.join(".aether/project.json"), r#"{ "base": "release" }"#);
    w.repo.git_in(&feature, &["commit", "-q", "-am", "retarget"]);
    let release_checkout = w.sandbox.path("wt-release");
    w.repo.git(&["worktree", "add", "-q", path_arg(&release_checkout), "release"]);

    let run = w.integrate_from(&w.sandbox.root, &feature, &["--apply", "--verify", "none"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("release") && run.stderr.contains("trunk") && run.stderr.contains("--base"), "{}", run.stderr);
    assert!(w.repo.has_branch("feature") && feature.is_dir());
}

#[test]
fn no_remote_is_ever_contacted_and_remote_refs_do_not_move() {
    let w = world(Some(PASSING));
    // An `origin` that cannot be reached, with remote-tracking refs and an upstream.
    w.repo.git(&["remote", "add", "origin", path_arg(&w.sandbox.path("no-such-remote.git"))]);
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    w.repo.git(&["update-ref", "refs/remotes/origin/trunk", &w.tip("trunk")]);
    w.repo.git(&["update-ref", "refs/remotes/origin/feature", &w.tip("feature")]);
    w.repo.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
    w.repo.git(&["config", "branch.feature.remote", "origin"]);
    w.repo.git(&["config", "branch.feature.merge", "refs/heads/feature"]);
    let remote_refs = w.repo.git(&["for-each-ref", "--format=%(refname) %(objectname)", "refs/remotes"]);

    let run = w.integrate(&["--apply", "--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(document["base"]["source"], "origin-head");
    assert_eq!(entry(&document, "feature")["result"], "integrated");
    assert!(w.repo.dir.join("f.txt").is_file());
    assert!(!w.repo.has_branch("feature"));
    // The traced commands (checked on every run) contain no push, fetch or pull; the refs agree.
    assert_eq!(remote_refs, w.repo.git(&["for-each-ref", "--format=%(refname) %(objectname)", "refs/remotes"]));
}

#[test]
fn the_worktree_the_tool_runs_from_is_never_removed() {
    let w = world(Some(PASSING));
    let done = w.repo.add_worktree("done", "trunk");
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");

    // From inside a merged worktree: its cleanup is skipped.
    let inside_done = done.join(".");
    let run = w.integrate_from(&inside_done, &w.repo.dir, &["--apply", "--only", "done"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "done").contains("omitida") && line_of(&run, "done").contains("desde el que se ejecuta"), "{}", run.stdout);
    assert!(done.is_dir() && w.repo.has_branch("done"));

    // From inside the worktree being integrated: integrated, but left in place.
    let run = w.integrate_from(&feature, &w.repo.dir, &["--apply", "--only", "feature"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "feature").contains("integrada en trunk") && line_of(&run, "feature").contains("desde el que se ejecuta"), "{}", run.stdout);
    assert!(w.repo.dir.join("f.txt").is_file());
    assert!(feature.is_dir() && w.repo.has_branch("feature"));
}

#[test]
fn locked_worktrees_and_unfinished_operations_are_skipped() {
    let w = world(Some(PASSING));
    let locked = w.repo.add_worktree("locked", "trunk");
    w.repo.commit_file_in(&locked, "l.txt", "l\n", "locked work");
    w.repo.git(&["worktree", "lock", path_arg(&locked)]);
    let merging = w.repo.add_worktree("merging", "trunk");
    w.repo.commit_file_in(&merging, "a.txt", "merging\n", "merging change");
    w.repo.commit_file("a.txt", "trunk\n", "trunk change");
    assert!(!w.repo.try_git_in(&merging, &["merge", "trunk"]).status.success(), "expected a conflict");
    let before = w.repo.snapshot(&[w.repo.dir.as_path(), locked.as_path()]);

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "locked").contains("omitida") && line_of(&run, "locked").contains("bloqueado"), "{}", run.stdout);
    assert!(line_of(&run, "merging").contains("omitida") && line_of(&run, "merging").contains("merge en curso"), "{}", run.stdout);
    assert_eq!(before, w.repo.snapshot(&[w.repo.dir.as_path(), locked.as_path()]));
    // The user's unfinished merge is still there to be finished.
    assert!(w.repo.git_in(&merging, &["status", "--porcelain"]).contains("a.txt"));
    let status = w.sandbox.run(&["status", "--json", "--repo", path_arg(&w.repo.dir)]).json();
    assert_eq!(entry(&status, "merging")["operation"], "merge");
}

#[test]
fn a_branch_that_an_earlier_integration_already_covered_is_only_cleaned() {
    let w = world(Some(PASSING));
    // `part` is an ancestor of `whole`, but its tip is dated later, so `whole` goes first.
    let part = w.repo.add_worktree("part", "trunk");
    w.repo.commit_dated(&part, "part.txt", "p\n", "part", "2024-06-01T12:00:00Z");
    let whole = w.repo.add_worktree("whole", "part");
    w.repo.commit_dated(&whole, "whole.txt", "w\n", "whole", "2024-01-01T12:00:00Z");

    let run = w.integrate(&["--apply", "--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    // The facts are read again before each branch: by then `part` has nothing left to integrate.
    assert_eq!(column(&document, "result")[..2], pairs(&[("whole", "integrated"), ("part", "cleaned")]));
    assert_eq!(w.repo.git(&["rev-list", "--merges", "--count", "trunk"]), "1");
    assert!(!part.exists() && !whole.exists() && !w.repo.has_branch("part") && !w.repo.has_branch("whole"));
}

#[test]
fn the_users_hooks_run_as_usual() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let hook = w.repo.dir.join(".git").join("hooks").join("post-merge");
    common::write_file(&hook, "#!/bin/sh\necho ran > post-merge-ran.txt\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let run = w.integrate(&["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(w.repo.dir.join("post-merge-ran.txt").is_file(), "the post-merge hook did not run");
}

#[test]
fn usage_errors_exit_2_and_change_nothing() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let before = w.repo.snapshot(&[w.repo.dir.as_path(), feature.as_path()]);

    let cases: &[&[&str]] = &[
        &["--strategy", "squash"],
        &["--strategy"],
        &["--verify", "maybe"],
        &["--verify"],
        &["--only"],
        &["--apply", "--apply"],
        &["--apply", "--force"],
        &["--apply", "--push"],
        &["--apply", "feature"],
        &["--keep", "--keep"],
        &["--strategy", "merge", "--strategy", "rebase", "--apply"],
    ];
    for args in cases {
        let run = w.integrate(args);
        assert_eq!(run.code, 2, "{args:?} must be a usage error\n{}\n{}", run.stdout, run.stderr);
        assert_eq!(run.stdout, "", "{args:?}");
        assert!(run.stderr.contains("--help"), "{args:?}: {}", run.stderr);
    }
    assert_eq!(before, w.repo.snapshot(&[w.repo.dir.as_path(), feature.as_path()]));

    let help = w.sandbox.run(&["integrate", "--help"]);
    assert_eq!(help.code, 0);
    for expected in ["--apply", "--only", "--all-branches", "--keep", "--strategy", "--verify", "--base", "--json", "--repo", "--dry-run", "--discard-ignored"] {
        assert!(help.stdout.contains(expected), "integrate --help does not mention {expected}:\n{}", help.stdout);
    }
}

#[test]
fn a_branch_git_refuses_to_delete_is_kept_and_reported_as_a_warning() {
    let w = world(Some(PASSING));
    // `done` is merged into the base but not into its own upstream, so `git branch -d` says no.
    let old_tip = w.tip("trunk");
    w.repo.commit_file("b.txt", "2\n", "second");
    let done = w.repo.add_worktree("done", "trunk");
    w.repo.git(&["update-ref", "refs/remotes/origin/done", &old_tip]);
    w.repo.git(&["remote", "add", "origin", path_arg(&w.sandbox.path("no-such-remote.git"))]);
    w.repo.git(&["config", "branch.done.remote", "origin"]);
    w.repo.git(&["config", "branch.done.merge", "refs/heads/done"]);
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let done_tip = w.tip("done");

    let run = w.integrate(&["--apply"]);
    // A cleanup that fails is a warning: the run goes on and completes.
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let line = line_of(&run, "done");
    assert!(line.starts_with("done: no limpiada (aviso):"), "{}", run.stdout);
    assert!(line.contains("se eliminó su worktree") && line.contains("la rama se conserva"), "{}", run.stdout);
    assert!(run.stdout.contains("avisos 1"), "{}", run.stdout);
    assert!(line_of(&run, "feature").contains("integrada en trunk"), "{}", run.stdout);

    // Never forced: the branch git would not delete is still there, at the same commit.
    assert!(w.repo.has_branch("done"));
    assert_eq!(w.tip("done"), done_tip);
    assert!(!done.exists());
    assert!(w.repo.dir.join("f.txt").is_file());
}

#[test]
fn the_tool_may_be_pointed_at_the_worktree_it_then_removes() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let second = w.repo.add_worktree("second", "trunk");
    w.repo.commit_file_in(&second, "s.txt", "s\n", "second");

    // `--repo` names the feature worktree; the process itself runs from somewhere else.
    let run = w.integrate_from(&w.sandbox.root, &feature, &["--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("integradas 2"), "{}", run.stdout);
    assert!(!feature.exists() && !second.exists());
    assert!(w.repo.dir.join("f.txt").is_file() && w.repo.dir.join("s.txt").is_file());
}

#[test]
fn a_tag_named_like_the_branch_never_gets_merged_in_its_place() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    // A tag with the branch's name, pointing somewhere else entirely.
    w.repo.git(&["checkout", "-q", "--detach"]);
    w.repo.commit_file("stray.txt", "stray\n", "a commit only the tag reaches");
    w.repo.git(&["tag", "feature"]);
    w.repo.git(&["checkout", "-q", "trunk"]);
    let feature_tip = w.tip("refs/heads/feature");

    let run = w.integrate(&["--apply", "--keep"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert_eq!(w.parents("refs/heads/trunk")[2], feature_tip);
    assert!(w.repo.dir.join("f.txt").is_file());
    assert!(!w.repo.dir.join("stray.txt").exists(), "the tag was merged instead of the branch");
}

// ---------------------------------------------------------------------------------------------
// Regressions found by the independent verification of `integrate`.
// ---------------------------------------------------------------------------------------------

/// Commits a `.gitignore` to the base before any worktree exists.
fn world_ignoring(config: Option<&str>, patterns: &str) -> World {
    let w = world(config);
    w.repo.commit_file(".gitignore", patterns, "ignore rules");
    w
}

/// A git repository with one commit of its own, inside `dir`.
fn nested_repository(w: &World, dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    w.repo.git_in(dir, &["init", "-q"]);
    common::write_file(&dir.join("x"), "unpushed work\n");
    w.repo.git_in(dir, &["add", "."]);
    w.repo.git_in(dir, &["-c", "user.name=Nested", "-c", "user.email=nested@example.invalid", "commit", "-q", "-m", "unpushed"]);
}

#[test]
fn b1_cleanup_never_deletes_ignored_files_or_nested_repositories() {
    let w = world_ignoring(None, ".env\nvendor/\ntarget/\n");
    // The verifier's reproduction: an ignored secret and an ignored nested repository.
    let done = w.repo.add_worktree("done", "trunk");
    common::write_file(&done.join(".env"), "SECRET=1\n");
    nested_repository(&w, &done.join("vendor").join("lib"));
    // The same through `.git/info/exclude` instead of a committed `.gitignore`.
    let excluded = w.repo.add_worktree("excluded", "trunk");
    common::write_file(&w.repo.dir.join(".git").join("info").join("exclude"), "*.local\n");
    common::write_file(&excluded.join("notes.local"), "only here\n");
    // Build output is regenerable: it never blocks.
    let built = w.repo.add_worktree("built", "trunk");
    common::write_file(&built.join("target").join("debug").join("app.o"), "object code\n");

    let plan = w.integrate(&["--verify", "none", "--json"]);
    assert_eq!(plan.code, 0, "{}", plan.stderr);
    let document = plan.json();
    assert_eq!(column(&document, "action"), pairs(&[("built", "cleanup"), ("done", "skip"), ("excluded", "skip"), ("trunk", "skip")]));
    let reason = entry(&document, "done")["reason"].as_str().unwrap();
    assert!(reason.contains("archivos ignorados que se perderían"), "{reason}");
    assert!(reason.contains(".env") && reason.contains("vendor/lib (repositorio anidado)"), "{reason}");
    assert_eq!(entry(&document, "done")["ignoredFiles"], serde_json::json!([".env"]));
    assert_eq!(entry(&document, "done")["nestedRepositories"], serde_json::json!(["vendor/lib"]));
    assert!(entry(&document, "excluded")["reason"].as_str().unwrap().contains("notes.local"), "{document}");
    let text = w.integrate(&["--verify", "none"]);
    assert!(text.stdout.contains("archivos ignorados que se perderían: .env"), "{}", text.stdout);

    let run = w.integrate(&["--verify", "none", "--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "done").starts_with("done: omitida: tiene archivos ignorados que se perderían"), "{}", run.stdout);
    assert!(line_of(&run, "excluded").starts_with("excluded: omitida: tiene archivos ignorados"), "{}", run.stdout);
    assert!(line_of(&run, "built").starts_with("built: limpiada"), "{}", run.stdout);

    assert_eq!(fs::read_to_string(done.join(".env")).unwrap(), "SECRET=1\n");
    assert_eq!(w.repo.git_in(&done.join("vendor").join("lib"), &["log", "-1", "--format=%s"]), "unpushed");
    assert_eq!(fs::read_to_string(excluded.join("notes.local")).unwrap(), "only here\n");
    assert!(w.repo.has_branch("done") && w.repo.has_branch("excluded"));
    assert!(!built.exists() && !w.repo.has_branch("built"));
}

#[test]
fn b1_after_an_integration_ignored_files_keep_the_worktree_as_a_warning() {
    let w = world_ignoring(Some(PASSING), ".env\n");
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    common::write_file(&feature.join(".env"), "SECRET=1\n");
    let other = w.repo.add_worktree("other", "trunk");
    w.repo.commit_file_in(&other, "o.txt", "o\n", "other");

    let plan = w.integrate(&[]);
    assert!(plan.stdout.contains("no se limpiará: tiene archivos ignorados que se perderían: .env"), "{}", plan.stdout);

    let run = w.integrate(&["--apply", "--json"]);
    // Integrated; the cleanup is a warning and the run goes on to the next branch.
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(entry(&document, "feature")["result"], "integrated");
    assert_eq!(entry(&document, "feature")["cleanup"], "blocked");
    assert!(entry(&document, "feature")["cleanupDetail"].as_str().unwrap().contains(".env"), "{document}");
    assert_eq!(entry(&document, "other")["cleanup"], "done");
    assert_eq!(document["summary"]["warnings"], 1);

    assert!(w.repo.dir.join("f.txt").is_file() && w.repo.dir.join("o.txt").is_file());
    assert_eq!(fs::read_to_string(feature.join(".env")).unwrap(), "SECRET=1\n");
    assert!(feature.is_dir() && w.repo.has_branch("feature"));
    assert!(!other.exists());
}

#[test]
fn b1_discard_ignored_is_explicit_lists_what_goes_and_never_deletes_a_nested_repository() {
    let w = world_ignoring(None, ".env\n*.local\nvendor/\nbuild/\n");
    let done = w.repo.add_worktree("done", "trunk");
    common::write_file(&done.join(".env"), "SECRET=1\n");
    common::write_file(&done.join("notes.local"), "notes\n");
    let nested = w.repo.add_worktree("nested", "trunk");
    nested_repository(&w, &nested.join("vendor").join("lib"));
    // A repository is never regenerable, even in a directory with a regenerable name.
    let disguised = w.repo.add_worktree("disguised", "trunk");
    nested_repository(&w, &disguised.join("build"));

    let plan = w.integrate(&["--verify", "none", "--discard-ignored", "--json"]);
    let document = plan.json();
    assert_eq!(column(&document, "action"), pairs(&[("done", "cleanup"), ("disguised", "skip"), ("nested", "skip"), ("trunk", "skip")]));
    // Exactly what will be discarded, by name.
    let reason = entry(&document, "done")["reason"].as_str().unwrap();
    assert!(reason.contains("se descartan") && reason.contains(".env") && reason.contains("notes.local"), "{reason}");
    assert!(entry(&document, "nested")["reason"].as_str().unwrap().contains("vendor/lib (repositorio anidado)"), "{document}");
    assert!(entry(&document, "disguised")["reason"].as_str().unwrap().contains("build (repositorio anidado)"), "{document}");
    // Without the flag even the plain ignored files block.
    assert_eq!(entry(&w.integrate(&["--verify", "none", "--json"]).json(), "done")["action"], "skip");

    let run = w.integrate(&["--verify", "none", "--discard-ignored", "--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "done").starts_with("done: limpiada"), "{}", run.stdout);
    assert!(!done.exists() && !w.repo.has_branch("done"));
    for (worktree, repository) in [(&nested, nested.join("vendor").join("lib")), (&disguised, disguised.join("build"))] {
        assert!(worktree.is_dir());
        assert_eq!(w.repo.git_in(&repository, &["log", "-1", "--format=%s"]), "unpushed");
    }
    assert!(w.repo.has_branch("nested") && w.repo.has_branch("disguised"));
}

#[test]
fn b1_the_base_checkout_config_can_name_more_regenerable_directories() {
    let w = world_ignoring(Some(r#"{ "integrate": { "regenerable": ["out", "tools/cache"] } }"#), "out/\ntools/cache/\ncache/\n");
    let done = w.repo.add_worktree("done", "trunk");
    common::write_file(&done.join("out").join("a.bin"), "generated\n");
    common::write_file(&done.join("tools").join("cache").join("x"), "generated\n");
    // `cache` alone is not in the list: only the path `tools/cache` is.
    let other = w.repo.add_worktree("other", "trunk");
    common::write_file(&other.join("cache").join("kept"), "not declared regenerable\n");

    let run = w.integrate(&["--verify", "none", "--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "done").starts_with("done: limpiada"), "{}", run.stdout);
    assert!(line_of(&run, "other").contains("omitida: tiene archivos ignorados que se perderían: cache/"), "{}", run.stdout);
    assert!(!done.exists());
    assert_eq!(fs::read_to_string(other.join("cache").join("kept")).unwrap(), "not declared regenerable\n");
}

#[test]
fn b2_the_dirty_check_ignores_the_users_git_config_and_sees_hidden_index_flags() {
    // The verifier's reproduction.
    let w = world(None);
    w.repo.commit_file("settings.json", "cfg\n", "settings");
    w.repo.git(&["config", "status.showUntrackedFiles", "no"]);
    let wip = w.repo.add_worktree("wip", "trunk");
    common::write_file(&wip.join("new-module.rs"), "work\n");
    let tweak = w.repo.add_worktree("tweak", "trunk");
    w.repo.git_in(&tweak, &["update-index", "--skip-worktree", "settings.json"]);
    common::write_file(&tweak.join("settings.json"), "edit\n");
    let assumed = w.repo.add_worktree("assumed", "trunk");
    w.repo.git_in(&assumed, &["update-index", "--assume-unchanged", "settings.json"]);
    common::write_file(&assumed.join("settings.json"), "other edit\n");
    // The integrate path: a branch with commits and an untracked draft.
    let draft = w.repo.add_worktree("draft", "trunk");
    w.repo.commit_file_in(&draft, "d.txt", "d\n", "draft work");
    common::write_file(&draft.join("draft.md"), "not committed\n");
    let tips = [w.tip("wip"), w.tip("tweak"), w.tip("assumed"), w.tip("draft"), w.tip("trunk")];

    let run = w.integrate(&["--verify", "none", "--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "wip").starts_with("wip: omitida: con cambios sin commitear"), "{}", run.stdout);
    assert!(line_of(&run, "draft").starts_with("draft: omitida: con cambios sin commitear"), "{}", run.stdout);
    for branch in ["tweak", "assumed"] {
        let line = line_of(&run, branch);
        assert!(line.contains("omitida: con cambios ocultos por skip-worktree/assume-unchanged: settings.json"), "{}", run.stdout);
    }

    assert_eq!(fs::read_to_string(wip.join("new-module.rs")).unwrap(), "work\n");
    assert_eq!(fs::read_to_string(tweak.join("settings.json")).unwrap(), "edit\n");
    assert_eq!(fs::read_to_string(assumed.join("settings.json")).unwrap(), "other edit\n");
    assert_eq!(fs::read_to_string(draft.join("draft.md")).unwrap(), "not committed\n");
    assert_eq!(tips, [w.tip("wip"), w.tip("tweak"), w.tip("assumed"), w.tip("draft"), w.tip("trunk")]);
    for branch in ["wip", "tweak", "assumed", "draft"] {
        assert!(w.repo.has_branch(branch), "{branch} was deleted");
    }
}

#[test]
fn b2_hidden_changes_in_the_base_worktree_refuse_the_run() {
    let w = world(None);
    w.repo.commit_file("settings.json", "cfg\n", "settings");
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "settings.json", "from the branch\n", "feature changes settings");
    w.repo.git(&["update-index", "--skip-worktree", "settings.json"]);
    common::write_file(&w.repo.dir.join("settings.json"), "local edit hidden from git status\n");
    let base_before = w.tip("trunk");

    let plan = w.integrate(&["--verify", "none"]);
    assert!(plan.stdout.contains("--apply se negará a empezar") && plan.stdout.contains("skip-worktree"), "{}", plan.stdout);

    let run = w.integrate(&["--verify", "none", "--apply"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("settings.json") && run.stderr.contains("skip-worktree"), "{}", run.stderr);
    assert_eq!(w.tip("trunk"), base_before);
    assert_eq!(fs::read_to_string(w.repo.dir.join("settings.json")).unwrap(), "local edit hidden from git status\n");
    assert!(feature.is_dir() && w.repo.has_branch("feature"));
}

#[test]
fn b3_a_temporary_worktree_that_git_registered_before_failing_is_removed() {
    let w = world(Some(PASSING));
    let scratch = w.repo.add_worktree("scratch", "trunk");
    w.repo.commit_file_in(&scratch, "loose.txt", "loose\n", "loose work");
    w.repo.git(&["branch", "loose", "scratch"]);
    w.repo.git(&["worktree", "remove", path_arg(&scratch)]);
    w.repo.git(&["branch", "-f", "scratch", "trunk"]);
    w.repo.git(&["branch", "-d", "scratch"]);
    // From here on every checkout "fails": git creates and registers the worktree, then
    // reports the hook's failure.
    let hook = w.repo.dir.join(".git").join("hooks").join("post-checkout");
    common::write_file(&hook, "#!/bin/sh\nexit 1\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (base_before, loose_before) = (w.tip("trunk"), w.tip("loose"));

    let run = w.integrate(&["--apply", "--all-branches"]);
    assert_eq!(run.code, 1, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "loose").starts_with("loose: falló: no se pudo crear el worktree temporal"), "{}", run.stdout);
    // Nothing of the tool's is left: not in git's list, not on disk, and the branch is free.
    assert_eq!(w.worktree_paths().len(), 1, "{}", w.repo.git(&["worktree", "list"]));
    assert_eq!(fs::read_dir(w.tool_tmp()).unwrap().count(), 0, "the temporary worktree was left behind");
    assert_eq!((w.tip("trunk"), w.tip("loose")), (base_before, loose_before));
    let status = w.sandbox.run(&["status", "--json", "--repo", path_arg(&w.repo.dir)]).json();
    assert_eq!(entry(&status, "loose")["worktree"], Value::Null);
}

/// On Windows a directory that is some process's current directory cannot be deleted: git
/// removes the files and its own registration and then fails on the directory itself.
#[cfg(windows)]
#[test]
fn b3_a_removal_that_only_left_an_empty_directory_is_reported_as_what_it_is() {
    let w = world(Some(PASSING));
    let done = w.repo.add_worktree("done", "trunk");
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let hold = |dir: &Path| std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).current_dir(dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let mut holders = [hold(&done), hold(&feature)];

    let run = w.integrate(&["--apply"]);
    for holder in &mut holders {
        let _ = holder.kill();
        let _ = holder.wait();
    }
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    for (branch, verb) in [("done", "limpiada"), ("feature", "integrada en trunk")] {
        let line = line_of(&run, branch);
        assert!(line.contains(verb) && line.contains("quedó el directorio") && line.contains("bórralo a mano"), "{}", run.stdout);
        assert!(!line.contains("la rama se conserva"), "{}", run.stdout);
        assert!(!w.repo.has_branch(branch), "{branch} should have been deleted");
    }
    // What the report says is what is there: no registration, an empty directory.
    assert_eq!(w.worktree_paths().len(), 1);
    assert_eq!(fs::read_dir(&done).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&feature).unwrap().count(), 0);
}

#[test]
fn dry_run_is_accepted_as_the_explicit_form_of_the_default() {
    let w = world(Some(PASSING));
    let feature = w.repo.add_worktree("feature", "trunk");
    w.repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let before = w.repo.snapshot(&[w.repo.dir.as_path(), feature.as_path()]);

    let implicit = w.integrate(&[]);
    let explicit = w.integrate(&["--dry-run"]);
    assert_eq!(explicit.code, 0, "{}", explicit.stderr);
    assert_eq!(explicit.stdout, implicit.stdout);
    assert_eq!(w.integrate(&["--dry-run", "--json"]).json()["applied"], false);

    for args in [["--dry-run", "--apply"], ["--apply", "--dry-run"]] {
        let both = w.integrate(&args);
        assert_eq!(both.code, 2, "{args:?}");
        assert_eq!(both.stdout, "");
        assert!(both.stderr.contains("--dry-run") && both.stderr.contains("--apply"), "{}", both.stderr);
    }
    assert_eq!(before, w.repo.snapshot(&[w.repo.dir.as_path(), feature.as_path()]));
}

#[test]
fn an_ignored_file_in_the_base_worktree_is_never_overwritten_by_a_branch_that_tracks_it() {
    for strategy in ["merge", "rebase"] {
        let w = world_ignoring(Some(PASSING), "local.cfg\n");
        // The base worktree holds an ignored file; the branch commits a file of the same name.
        common::write_file(&w.repo.dir.join("local.cfg"), "only in the base worktree\n");
        let feature = w.repo.add_worktree("feature", "trunk");
        common::write_file(&feature.join("local.cfg"), "from the branch\n");
        w.repo.git_in(&feature, &["add", "-f", "local.cfg"]);
        w.repo.git_in(&feature, &["commit", "-q", "-m", "track local.cfg"]);
        let later = w.repo.add_worktree("later", "trunk");
        w.repo.commit_dated(&later, "l.txt", "l\n", "later", "2030-01-01T12:00:00Z");
        let (base_before, feature_before) = (w.tip("trunk"), w.tip("feature"));

        let run = w.integrate(&["--apply", "--strategy", strategy]);
        assert_eq!(run.code, 1, "{strategy}:\n{}\n{}", run.stdout, run.stderr);
        let line = line_of(&run, "feature");
        assert!(line.starts_with("feature: falló:") && line.contains("local.cfg") && line.contains("sobrescribiría"), "{}", run.stdout);
        assert_eq!(line_of(&run, "later"), "later: no intentada");
        assert_eq!(fs::read_to_string(w.repo.dir.join("local.cfg")).unwrap(), "only in the base worktree\n");
        assert_eq!((w.tip("trunk"), w.tip("feature")), (base_before, feature_before));
        assert!(feature.is_dir() && w.repo.has_branch("feature"));
    }
}

#[test]
fn a_tag_named_like_the_base_does_not_break_the_run() {
    for strategy in ["merge", "rebase"] {
        let w = world(Some(PASSING));
        let topic = w.repo.add_worktree("topic", "trunk");
        w.repo.commit_file_in(&topic, "topic.txt", "t\n", "topic work");
        // A tag called `trunk` on a commit that belongs to no branch.
        w.repo.git(&["checkout", "-q", "--detach"]);
        w.repo.commit_file("stray.txt", "stray\n", "only the tag reaches this");
        w.repo.git(&["tag", "trunk"]);
        w.repo.git(&["checkout", "-q", "refs/heads/trunk"]);
        w.repo.git(&["symbolic-ref", "HEAD", "refs/heads/trunk"]);
        w.repo.commit_file("b.txt", "2\n", "the base moves");

        let run = w.integrate(&["--apply", "--strategy", strategy, "--base", "trunk"]);
        assert_eq!(run.code, 0, "{strategy}:\n{}\n{}", run.stdout, run.stderr);
        assert!(line_of(&run, "topic").contains("integrada en trunk"), "{}", run.stdout);
        assert!(w.repo.dir.join("topic.txt").is_file() && w.repo.dir.join("b.txt").is_file());
        assert!(!w.repo.dir.join("stray.txt").exists(), "the tag was used instead of the branch");
        assert!(!topic.exists());
    }
}

/// Rule change: a repository inside a regenerable directory is build output or a test fixture
/// (this project's own tests leave them under `target`; `node_modules` holds git dependencies)
/// and blocks nothing. Anywhere else a nested repository still keeps its worktree.
#[test]
fn a_nested_repository_inside_a_regenerable_directory_does_not_block_a_cleanup() {
    let w = world_ignoring(Some(r#"{ "integrate": { "regenerable": ["scratch/.tmp"] } }"#), "target/\nnode_modules/\nscratch/.tmp/\nvendor/\n");
    // Only ignored content: a fixture repository under `target`.
    let fixtures = w.repo.add_worktree("fixtures", "trunk");
    nested_repository(&w, &fixtures.join("target").join("fixtures").join("repo"));
    // A git dependency, and a fixture under a directory the base config declares regenerable.
    let dependencies = w.repo.add_worktree("dependencies", "trunk");
    nested_repository(&w, &dependencies.join("node_modules").join("some-package"));
    nested_repository(&w, &dependencies.join("scratch").join(".tmp").join("test-run").join("repo"));
    // The same repository under an ignored directory that is not regenerable.
    let vendored = w.repo.add_worktree("vendored", "trunk");
    nested_repository(&w, &vendored.join("vendor").join("lib"));

    let plan = w.integrate(&["--verify", "none", "--json"]);
    assert_eq!(plan.code, 0, "{}", plan.stderr);
    let document = plan.json();
    assert_eq!(column(&document, "action"), pairs(&[("dependencies", "cleanup"), ("fixtures", "cleanup"), ("trunk", "skip"), ("vendored", "skip")]));
    assert_eq!(entry(&document, "fixtures")["nestedRepositories"], serde_json::json!([]));
    assert_eq!(entry(&document, "vendored")["nestedRepositories"], serde_json::json!(["vendor/lib"]));

    // Elsewhere it still blocks, and `--discard-ignored` never deletes it.
    let run = w.integrate(&["--verify", "none", "--discard-ignored", "--apply"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    assert!(line_of(&run, "fixtures").starts_with("fixtures: limpiada"), "{}", run.stdout);
    assert!(line_of(&run, "dependencies").starts_with("dependencies: limpiada"), "{}", run.stdout);
    assert!(line_of(&run, "vendored").contains("omitida") && line_of(&run, "vendored").contains("vendor/lib (repositorio anidado)"), "{}", run.stdout);

    assert!(!fixtures.exists() && !dependencies.exists());
    assert!(!w.repo.has_branch("fixtures") && !w.repo.has_branch("dependencies"));
    assert_eq!(w.repo.git_in(&vendored.join("vendor").join("lib"), &["log", "-1", "--format=%s"]), "unpushed");
    assert!(w.repo.has_branch("vendored"));
}
