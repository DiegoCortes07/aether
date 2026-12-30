//! git_status and the read-only git tool against real git in synthetic repositories under the system temp folder
//! (odd/tasks/aether-self-sufficient.md S1-S2).
use super::*;
use crate::aether::dispatch::worktree_tests::{git, temp_repo, TempRepo};
use crate::aether::workspace::SystemRunner;
use std::path::PathBuf;

struct WorktreeScratch { _repo: TempRepo, repo: PathBuf, linked: PathBuf }
impl WorktreeScratch {
    fn new(name: &str) -> Self {
        let fixture = temp_repo();
        let repo = fixture.repo.clone();
        let linked = fixture.root.join(format!("linked-{name}"));
        git(&repo, &["worktree", "add", "-q", "-b", "feature", &linked.to_string_lossy()]);
        let linked = crate::aether::workspace::real_path(&linked).unwrap();
        Self { _repo: fixture, repo, linked }
    }
}

/// A repository whose `main` is pushed to a local bare `origin`, then moved on locally.
fn published() -> (TempRepo, std::path::PathBuf) {
    let repo = temp_repo();
    let bare = repo.root.join("remote.git");
    git(&repo.root, &["init", "-q", "--bare", "-b", "main", &bare.to_string_lossy()]);
    git(&repo.repo, &["remote", "add", "origin", &bare.to_string_lossy()]);
    git(&repo.repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo.repo, &["remote", "set-head", "origin", "main"]);
    (repo, bare)
}

fn commit(dir: &std::path::Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", &format!("edit {file}")]);
}

fn names(rows: &serde_json::Value) -> Vec<String> {
    rows.as_array().unwrap().iter().map(|r| r["branch"].as_str().unwrap_or("").to_owned()).collect()
}

#[test]
fn linked_worktree_requires_reciprocal_git_pointer_and_authorized_repo_anchor() {
    let fixture = WorktreeScratch::new("pointers");
    assert_eq!(worktree::linked_worktree_owner(&fixture.linked, &[fixture.repo.clone()]), Some(fixture.repo.clone()));
    assert_eq!(worktree::linked_worktree_owner(&fixture.linked, &[fixture._repo.root.clone()]), Some(fixture.repo.clone()), "the owner may be a repository inside a saved root");
    let unrelated = WorktreeScratch::new("unrelated");
    assert_eq!(worktree::linked_worktree_owner(&unrelated.repo, &[fixture.repo.clone()]), None);
    assert_eq!(worktree::linked_worktree_owner(&fixture.repo, &[fixture.repo.clone()]), None);
    let admin = std::fs::read_dir(fixture.repo.join(".git/worktrees")).unwrap().next().unwrap().unwrap().path();
    let backlink = admin.join("gitdir");
    let old = std::fs::read_to_string(&backlink).unwrap();
    std::fs::write(&backlink, "C:/not-this-worktree/.git\n").unwrap();
    assert_eq!(worktree::linked_worktree_owner(&fixture.linked, &[fixture.repo.clone()]), None);
    std::fs::write(backlink, old).unwrap();
}

#[test]
fn worktree_read_preserves_checkout_line_endings_when_git_rechecks_a_clean_file() {
    let fixture = WorktreeScratch::new("line-endings");
    // Force an actual comparison, not an index stat-cache hit. Git for Windows
    // can check out CRLF via the system config even in a repository with LF blobs.
    let file = std::fs::File::options().write(true).open(fixture.linked.join("README.md")).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
    drop(file);
    let args = ["status", "--porcelain=v1", "--branch"];
    let normal = git(&fixture.linked, &["--no-optional-locks", "status", "--porcelain=v1", "--branch"]);
    assert_eq!(normal, "## feature");
    let out = worktree::run_worktree_read(&SystemRunner, &fixture.linked, &fixture.repo, &args).unwrap();
    assert_eq!(out["output"].as_str().unwrap().trim(), normal);
}

#[test]
fn confirmed_worktree_git_status_is_local_and_refuses_configured_filters() {
    let fixture = WorktreeScratch::new("status");
    let out = worktree::run_worktree_read(&SystemRunner, &fixture.linked, &fixture.repo, &["status", "--porcelain=v1", "--branch"]).unwrap();
    assert_eq!(out["state"], "available", "{out}");
    assert_eq!(out["command"], "git status --porcelain=v1 --branch");
    assert!(out["output"].as_str().unwrap().contains("## feature"), "{out}");
    let config = fixture.repo.join(".git/config");
    let old = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{old}\n[filter \"bad\"]\n clean = cmd /c arbitrary\n")).unwrap();
    assert!(worktree::run_worktree_read(&SystemRunner, &fixture.linked, &fixture.repo, &["status", "--porcelain=v1", "--branch"]).unwrap_err().contains("filtros"));
    std::fs::write(&config, format!("{old}\n[extensions]\n worktreeConfig = true\n")).unwrap();
    assert!(!worktree::safe_local_config(&fixture.repo), "an unchecked config.worktree can supply executable filters");
    std::fs::write(config, old).unwrap();
}

#[test]
fn worktree_read_permission_is_typed_only() {
    let op = super::super::Op::WorktreeRead { folder: PathBuf::from("worktree"), owner: PathBuf::from("repo"), args: vec!["status".into()] };
    assert!(op.typed_only());
}

#[test]
fn status_reports_branch_distances_unpushed_commits_changed_files_and_unmerged_branches() {
    let (repo, _bare) = published();
    let dir = &repo.repo;
    commit(dir, "main.txt", "local only\n");
    git(dir, &["branch", "already-in-main", "origin/main"]);
    git(dir, &["checkout", "-q", "-b", "feat/x"]);
    commit(dir, "a.txt", "a\n");
    commit(dir, "b.txt", "b\n");
    git(dir, &["checkout", "-q", "main"]);
    std::fs::write(dir.join("README.md"), "# changed\n").unwrap();
    std::fs::write(dir.join("new.txt"), "untracked\n").unwrap();

    let v = status(&SystemRunner, dir, false, &AtomicBool::new(false));
    assert_eq!(v["state"], "available", "{v}");
    assert_eq!(v["branch"], "main");
    assert_eq!(v["detached"], false);
    assert_eq!(v["upstream"], "origin/main");
    assert_eq!(v["vsUpstream"], serde_json::json!({ "ahead": 1, "behind": 0 }));
    assert_eq!(v["defaultBranch"], "main");
    assert_eq!(v["comparedWith"], "origin/main");
    assert_eq!(v["vsDefault"], serde_json::json!({ "ahead": 1, "behind": 0 }));
    assert_eq!(v["fetched"], false);
    assert_eq!(v["unpushedCommits"]["count"], 3, "one commit on main and two on feat/x are on no remote: {v}");
    assert_eq!(v["unpushedCommits"]["rows"].as_array().unwrap().len(), 3);
    assert_eq!(v["workingTree"]["clean"], false);
    assert_eq!(v["workingTree"]["count"], 2);
    let files = v["workingTree"]["files"].to_string();
    assert!(files.contains("README.md") && files.contains("new.txt"), "{files}");
    assert_eq!(v["remotes"][0]["name"], "origin");
    let branches = &v["unmergedBranches"]["rows"];
    let listed = names(branches);
    assert!(listed.contains(&"feat/x".to_owned()), "{listed:?}");
    assert!(listed.contains(&"main".to_owned()), "main is ahead of origin/main, so it is not merged there: {listed:?}");
    assert!(!listed.contains(&"already-in-main".to_owned()), "a branch already in the default branch is not listed: {listed:?}");
    let feat = branches.as_array().unwrap().iter().find(|r| r["branch"] == "feat/x").unwrap();
    assert_eq!(feat["aheadOfDefault"], 3, "feat/x left from the local main, one commit ahead of origin/main, then added two");
    assert_eq!(feat["upstream"], serde_json::Value::Null);
    assert!(feat["pushed"].as_str().unwrap().contains("nunca se subió"));
    assert_eq!(v["pullRequests"]["state"], "unavailable", "a local bare remote is not GitHub: never «0 PRs»");
    assert!(v["note"].as_str().unwrap().contains("fetch:true"));
}

#[test]
fn fetch_refreshes_remote_refs_so_behind_counts_are_current() {
    let (repo, bare) = published();
    let other = repo.root.join("other");
    git(&repo.root, &["clone", "-q", &bare.to_string_lossy(), &other.to_string_lossy()]);
    git(&other, &["config", "user.name", "Other"]);
    git(&other, &["config", "user.email", "other@example.invalid"]);
    commit(&other, "theirs.txt", "theirs\n");
    git(&other, &["push", "-q", "origin", "main"]);

    let stale = status(&SystemRunner, &repo.repo, false, &AtomicBool::new(false));
    assert_eq!(stale["vsUpstream"], serde_json::json!({ "ahead": 0, "behind": 0 }), "without fetch the remote refs are the old ones");
    let fresh = status(&SystemRunner, &repo.repo, true, &AtomicBool::new(false));
    assert_eq!(fresh["fetched"], true, "{fresh}");
    assert_eq!(fresh["vsUpstream"], serde_json::json!({ "ahead": 0, "behind": 1 }));
    assert_eq!(fresh["workingTree"]["clean"], true);
}

#[test]
fn a_folder_that_is_not_a_repository_has_no_git_state() {
    let dir = std::env::temp_dir().join(format!("aether-git-none-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let v = status(&SystemRunner, &dir, false, &AtomicBool::new(false));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(v["state"], "unavailable");
    assert!(v["note"].as_str().unwrap().contains("sin datos"));
}

#[test]
fn a_cancelled_status_is_partial_not_a_clean_answer() {
    let (repo, _bare) = published();
    let v = status(&SystemRunner, &repo.repo, false, &AtomicBool::new(true));
    assert_ne!(v["state"], "available", "{v}");
}

#[test]
fn the_status_fits_the_budget_by_dropping_rows_not_by_cutting_json() {
    let (repo, _bare) = published();
    for n in 0..40 { std::fs::write(repo.repo.join(format!("file-with-a-long-name-{n:03}.txt")), "x").unwrap(); }
    let v = status(&SystemRunner, &repo.repo, false, &AtomicBool::new(false));
    let text = fit(v, 2_500);
    let back: serde_json::Value = serde_json::from_str(&text).expect("still one JSON object");
    assert!(text.len() <= 2_500);
    assert_eq!(back["truncated"], true);
    assert_eq!(back["workingTree"]["count"], 40, "the count stays the real one when rows are dropped");
}

fn strs(v: &[&str]) -> Vec<String> { v.iter().map(|s| (*s).to_owned()).collect() }

#[test]
fn read_only_git_gets_safe_defaults_and_a_limit() {
    let log = read_only_args("log", &strs(&["--oneline"])).unwrap();
    assert_eq!(log[..8], strs(&["--no-optional-locks", "-c", "core.quotepath=false", "-c", "core.safecrlf=false", "-c", "log.showSignature=false", "log"])[..]);
    assert!(log.contains(&"--no-ext-diff".to_owned()) && log.contains(&"--no-textconv".to_owned()));
    assert!(log.contains(&"--max-count=200".to_owned()), "an unbounded log gets a limit");
    assert!(!read_only_args("log", &strs(&["-n", "5"])).unwrap().contains(&"--max-count=200".to_owned()));
    assert!(!read_only_args("log", &strs(&["-3"])).unwrap().contains(&"--max-count=200".to_owned()));
    for (sub, args) in [("status", vec!["--short"]), ("branch", vec!["-vv"]), ("branch", vec!["--list", "feat/*"]), ("branch", vec!["--merged=main"]),
        ("tag", vec!["--list", "v1*"]), ("remote", vec!["-v"]), ("remote", vec!["get-url", "origin"]), ("stash", vec!["list"]), ("worktree", vec!["list"]),
        ("diff", vec!["main...feat", "--stat"]), ("show", vec!["HEAD:README.md"]), ("rev-list", vec!["--count", "main..feat"]), ("log", vec!["-SOpen", "--oneline"]), ("log", vec!["-L:funcname:src/a.rs"]), ("blame", vec!["-L1,5", "-w", "README.md"]), ("diff", vec!["--stat", "--", "src"])] {
        assert!(read_only_args(sub, &strs(&args)).is_ok(), "git {sub} {args:?} only reads");
    }
}

#[test]
fn counting_commits_with_rev_list_is_not_capped_by_the_default_limit() {
    let cap = "--max-count=200".to_owned();
    assert!(!read_only_args("rev-list", &strs(&["--count", "HEAD"])).unwrap().contains(&cap), "a count is one line: no cap");
    assert!(read_only_args("rev-list", &strs(&["HEAD"])).unwrap().contains(&cap), "a plain rev-list keeps the cap");
    assert!(read_only_args("log", &strs(&["--count"])).unwrap().contains(&cap), "only rev-list counts");
}

#[test]
fn anything_that_writes_runs_a_program_or_reads_outside_the_repo_is_refused() {
    for (sub, args) in [("push", vec![]), ("commit", vec!["-m", "x"]), ("checkout", vec!["main"]), ("reset", vec!["--hard"]), ("config", vec!["--list"]),
        ("fetch", vec![]), ("-C", vec!["..", "log"]), ("branch", vec!["new-branch"]), ("branch", vec!["-D", "feat"]), ("branch", vec!["-m", "a", "b"]),
        ("branch", vec!["--set-upstream-to=origin/x"]), ("tag", vec!["v9"]), ("tag", vec!["-d", "v1"]), ("remote", vec!["add", "x", "y"]),
        ("remote", vec!["set-url", "origin", "x"]), ("stash", vec!["pop"]), ("stash", vec![]), ("worktree", vec!["add", "../x"]), ("reflog", vec!["expire", "--all"]),
        ("diff", vec!["--output=C:/x.txt"]), ("log", vec!["-p", "--ext-diff"]), ("show", vec!["--textconv"]), ("diff", vec!["--no-index", "C:/a", "C:/b"]),
        ("blame", vec!["--contents", "C:/secret", "f"]), ("grep", vec!["-Onotepad", "x"]), ("grep", vec!["-f", "C:/Users/x/.ssh/id_rsa"]),
        ("cat-file", vec!["--batch"]), ("cat-file", vec!["--filters", "HEAD:x"]),
        // What the independent verifier found: abbreviations, bundled short flags, paths outside the repository, new subcommands.
        ("grep", vec!["--open=sh -c x", "p"]), ("grep", vec!["-iOsh", "p"]), ("diff", vec!["C:/outside/secret.txt", "README.md"]), ("diff", vec!["/c/outside/a", "/c/outside/b"]),
        ("diff", vec!["../../secret.txt", "README.md"]), ("show", vec!["HEAD:../x"]), ("blame", vec!["--conte=C:/secret", "README.md"]), ("blame", vec!["-S", "C:/revs", "README.md"]),
        ("blame", vec!["--ignore-revs-f=C:/x", "README.md"]), ("reflog", vec!["write", "refs/heads/main", "a", "a", "--", "-5"]), ("reflog", vec![]),
        ("ls-files", vec!["--exclude-from=C:/x", "-o", "-i"]), ("ls-files", vec!["-oiX", "C:/x"]), ("log", vec!["-O", "order.txt"]), ("diff", vec!["-pOorder.txt"]),
        ("describe", vec!["--dirty"]), ("log", vec!["--show-signature"]), ("log", vec!["--outp=x"]), ("stash", vec!["list", "-p"]), ("stash", vec!["show"]),
        ("log", vec!["--format=%h", "--", "C:/elsewhere"])] {
        assert!(read_only_args(sub, &strs(&args)).is_err(), "git {sub} {args:?} must be refused");
    }
    assert!(read_only_args("log", &vec!["x".to_owned(); 40]).is_err(), "too many arguments");
    assert!(read_only_args("log", &strs(&["a\nb"])).is_err(), "control characters");
}

#[test]
fn the_default_branch_comes_from_origin_head_then_main_or_master() {
    let (repo, _bare) = published();
    assert_eq!(default_branch(&SystemRunner, &repo.repo), Some(("main".into(), "origin/main".into())));
    let plain = temp_repo();
    assert_eq!(default_branch(&SystemRunner, &plain.repo), Some(("main".into(), "main".into())), "no remote: the local main");
}

#[test]
fn parallel_unmerged_counts_preserve_branch_order_and_counted_cap() {
    let (repo, _bare) = published();
    let dir = &repo.repo;
    for i in 0..14 {
        git(dir, &["checkout", "-q", "-b", &format!("feat/b-{i:02}"), "main"]);
        commit(dir, &format!("f{i}.txt"), "x\n");
    }
    git(dir, &["checkout", "-q", "main"]);
    let v = status(&SystemRunner, dir, false, &AtomicBool::new(false));
    assert_eq!(v["state"], "available", "{v}");
    assert_eq!(v["unmergedBranches"]["count"], 14);
    let rows = v["unmergedBranches"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 14);
    for (i, row) in rows.iter().enumerate() {
        if i < COUNTED_BRANCHES {
            assert_eq!(row["aheadOfDefault"], 1, "branch #{i} should be counted: {row}");
        } else {
            assert_eq!(row["aheadOfDefault"], serde_json::Value::Null, "branch #{i} past cap should stay null: {row}");
        }
    }
}

#[test]
fn parse_porcelain_v2_and_network_remote_detection_handle_edge_cases() {
    let sample = "\
# branch.oid 0123456789abcdef0123456789abcdef01234567
# branch.head feat/perf
# branch.upstream origin/feat/perf
# branch.ab +3 -2
1 .M N... 100644 100644 100644 aaaaaaa bbbbbbb path with spaces.rs
2 R. N... 100644 100644 100644 aaaaaaa bbbbbbb R100 new name.rs\told name.rs
u UU N... 100644 100644 100644 100644 aaa bbb ccc conflict.rs
? untracked file.txt
! ignored.log
";
    let parsed = parse_porcelain_v2(sample);
    assert_eq!(parsed.head.as_deref(), Some("0123456"));
    assert_eq!(parsed.branch.as_deref(), Some("feat/perf"));
    assert_eq!(parsed.upstream.as_deref(), Some("origin/feat/perf"));
    assert_eq!(parsed.vs_upstream, Some(serde_json::json!({ "ahead": 3, "behind": 2 })));
    assert_eq!(parsed.changed, 4);
    assert_eq!(parsed.files, vec![
        " M path with spaces.rs",
        "R  old name.rs -> new name.rs",
        "UU conflict.rs",
        "?? untracked file.txt",
    ]);
    let detached = parse_porcelain_v2("# branch.oid (initial)\n# branch.head (detached)\n");
    assert_eq!(detached.head, None);
    assert_eq!(detached.branch, None);
    assert!(has_network_remote("https://github.com/org/repo.git"));
    assert!(has_network_remote("git@github.com:org/repo.git"));
    assert!(has_network_remote("ssh://git@ghe.internal/org/repo.git"));
    assert!(!has_network_remote("C:\\Users\\diego\\tmp\\remote.git"));
    assert!(!has_network_remote("/tmp/remote.git"));
    assert!(!has_network_remote("file:///tmp/remote.git"));
}

struct CountingPrRunner {
    gh_calls: std::sync::atomic::AtomicUsize,
    gh_reply: std::sync::Mutex<Result<(i32, String), String>>,
}

impl CountingPrRunner {
    fn new(reply: Result<(i32, String), String>) -> Self {
        Self {
            gh_calls: std::sync::atomic::AtomicUsize::new(0),
            gh_reply: std::sync::Mutex::new(reply),
        }
    }
    fn set_reply(&self, reply: Result<(i32, String), String>) {
        *self.gh_reply.lock().unwrap() = reply;
    }
    fn calls(&self) -> usize {
        self.gh_calls.load(Ordering::SeqCst)
    }
}

impl Runner for CountingPrRunner {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if program == "gh" {
            self.gh_calls.fetch_add(1, Ordering::SeqCst);
            return self.gh_reply.lock().unwrap().clone();
        }
        // Avoid network fetch in tests while letting local git probes run against the real temp repo.
        if program == "git" && args.first().map(String::as_str) == Some("fetch") {
            return Ok((0, String::new()));
        }
        SystemRunner.run(program, args, cwd)
    }
}

#[test]
fn status_caches_gh_pr_list_per_repo_and_head_ref_and_bypasses_on_fetch() {
    let repo = temp_repo();
    let dir = &repo.repo;
    git(dir, &["remote", "add", "origin", "https://github.com/example/aether.git"]);
    let pr1 = r#"[{"number":1,"title":"PR one","headRefName":"feat/1","baseRefName":"main","url":"https://github.com/example/aether/pull/1","isDraft":false}]"#;
    let pr2 = r#"[{"number":2,"title":"PR two","headRefName":"feat/2","baseRefName":"main","url":"https://github.com/example/aether/pull/2","isDraft":false}]"#;
    let runner = CountingPrRunner::new(Ok((0, pr1.to_owned())));
    let stop = AtomicBool::new(false);

    let first = status(&runner, dir, false, &stop);
    assert_eq!(first["pullRequests"]["state"], "available");
    assert_eq!(first["pullRequests"]["rows"][0]["number"], 1);
    assert_eq!(runner.calls(), 1);

    // Second status on same repo + same HEAD hits cache without spawning gh again.
    let second = status(&runner, dir, false, &stop);
    assert_eq!(second["pullRequests"]["rows"][0]["number"], 1);
    assert_eq!(runner.calls(), 1, "second git_status must hit the gh pr list cache");

    // Explicit fetch:true bypasses and refreshes the cache.
    runner.set_reply(Ok((0, pr2.to_owned())));
    let refreshed = status(&runner, dir, true, &stop);
    assert_eq!(refreshed["pullRequests"]["rows"][0]["number"], 2);
    assert_eq!(runner.calls(), 2, "fetch:true must bypass the cache and fetch live");

    let after_refresh = status(&runner, dir, false, &stop);
    assert_eq!(after_refresh["pullRequests"]["rows"][0]["number"], 2);
    assert_eq!(runner.calls(), 2, "cache must retain the refreshed PR result");

    // Moving HEAD (new commit) invalidates the cache key.
    commit(dir, "extra.txt", "hello\n");
    let after_commit = status(&runner, dir, false, &stop);
    assert_eq!(after_commit["pullRequests"]["rows"][0]["number"], 2);
    assert_eq!(runner.calls(), 3, "new commit on HEAD must invalidate cached PRs");

    // Switching branches invalidates the cache key.
    git(dir, &["checkout", "-q", "-b", "feat/other"]);
    let after_branch = status(&runner, dir, false, &stop);
    assert_eq!(after_branch["pullRequests"]["rows"][0]["number"], 2);
    assert_eq!(runner.calls(), 4, "branch switch must invalidate cached PRs");
}

#[test]
fn status_caches_gh_error_briefly_isolates_runners_and_never_caches_cancelled_probe() {
    let repo = temp_repo();
    let dir = &repo.repo;
    git(dir, &["remote", "add", "origin", "https://github.com/example/aether.git"]);
    let pr1 = r#"[{"number":7,"title":"Recovered","headRefName":"feat/r","baseRefName":"main","url":"https://github.com/example/aether/pull/7","isDraft":false}]"#;

    let runner_a = CountingPrRunner::new(Ok((1, "not logged in to any GitHub hosts".into())));
    // Cancelled probe must never populate the cache.
    let cancelled = status(&runner_a, dir, false, &AtomicBool::new(true));
    assert_ne!(cancelled["state"], "available");
    assert_eq!(runner_a.calls(), 0);

    // Offline/missing/failing gh result is cached briefly so repeated calls do not stall...
    let stop = AtomicBool::new(false);
    let err1 = status(&runner_a, dir, false, &stop);
    assert_eq!(err1["pullRequests"]["state"], "unavailable");
    assert_eq!(runner_a.calls(), 1);
    let err2 = status(&runner_a, dir, false, &stop);
    assert_eq!(err2["pullRequests"]["state"], "unavailable");
    assert_eq!(runner_a.calls(), 1, "error should hit short negative cache on immediate repeat");

    // ...and fetch:true always bypasses the negative cache to recover immediately.
    runner_a.set_reply(Ok((0, pr1.to_owned())));
    let recovered = status(&runner_a, dir, true, &stop);
    assert_eq!(recovered["pullRequests"]["state"], "available");
    assert_eq!(recovered["pullRequests"]["rows"][0]["number"], 7);
    assert_eq!(runner_a.calls(), 2);

    // A separate test runner instance does not share runner_a's cache entries.
    let runner_b = CountingPrRunner::new(Ok((0, "[]".into())));
    let separate = status(&runner_b, dir, false, &stop);
    assert_eq!(separate["pullRequests"]["state"], "available");
    assert_eq!(separate["pullRequests"]["count"], 0);
    assert_eq!(runner_b.calls(), 1, "distinct mock runner must not reuse another runner's cache");
}

#[test]
fn pr_cache_respects_positive_and_negative_ttls_and_key_dimensions() {
    let mut cache = PrCache::default();
    let t0 = Instant::now();
    let base_key = PrCacheKey {
        runner_tag: 1,
        repo: PathBuf::from("/repo/a"),
        head_ref: "refs/heads/main@1111".into(),
        remotes: vec!["origin=https://github.com/o/r.git".into()],
    };
    let ok_val = json!({ "state": "available", "count": 1, "rows": [] });
    let err_val = json!({ "state": "unavailable", "note": "offline" });

    cache.put_at(base_key.clone(), ok_val.clone(), t0, PR_CACHE_TTL);
    assert_eq!(cache.get_at(&base_key, t0 + Duration::from_secs(44)), Some(ok_val));
    assert_eq!(cache.get_at(&base_key, t0 + PR_CACHE_TTL), None, "positive entry must expire at 45s");

    let mut diff_head = base_key.clone();
    diff_head.head_ref = "refs/heads/feat@2222".into();
    assert_eq!(cache.get_at(&diff_head, t0 + Duration::from_secs(1)), None);

    let mut diff_repo = base_key.clone();
    diff_repo.repo = PathBuf::from("/repo/b");
    assert_eq!(cache.get_at(&diff_repo, t0 + Duration::from_secs(1)), None);

    let mut diff_runner = base_key.clone();
    diff_runner.runner_tag = 2;
    assert_eq!(cache.get_at(&diff_runner, t0 + Duration::from_secs(1)), None);

    // Negative entries expire after PR_ERROR_TTL (10s), never cached indefinitely.
    cache.put_at(diff_head.clone(), err_val.clone(), t0, PR_ERROR_TTL);
    assert_eq!(cache.get_at(&diff_head, t0 + Duration::from_secs(9)), Some(err_val));
    assert_eq!(cache.get_at(&diff_head, t0 + PR_ERROR_TTL), None, "negative entry must expire at 10s");

    // Linked worktree head_ref_stamp resolves and changes when switching branch.
    let wt = WorktreeScratch::new("pr-cache-wt");
    let before_wt = head_ref_stamp(&wt.linked);
    assert!(before_wt.starts_with("refs/heads/feature@"), "{before_wt}");
    git(&wt.linked, &["checkout", "-q", "-b", "feature-2"]);
    let after_wt = head_ref_stamp(&wt.linked);
    assert!(after_wt.starts_with("refs/heads/feature-2@"), "{after_wt}");
    assert_ne!(before_wt, after_wt);

    // Capacity bound evicts oldest entries.
    for i in 0..(PR_CACHE_CAP + 5) {
        let mut k = base_key.clone();
        k.runner_tag = 100 + i;
        cache.put_at(k, json!({ "state": "available", "count": i }), t0 + Duration::from_millis(i as u64), PR_CACHE_TTL);
    }
    assert!(cache.entries.len() <= PR_CACHE_CAP);
}
