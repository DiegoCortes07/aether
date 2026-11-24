//! `status`: every worktree and local branch, classified against the base branch, read-only.
mod common;

use common::{path_arg, same_path, Repo, Sandbox};
use serde_json::Value;
use std::path::PathBuf;

/// A repository whose base is `trunk` (not `main`/`master`) with unprefixed branch names:
///
/// - `trunk`      base, checked out in the main worktree
/// - `zeta-done`  merged (0 ahead, 1 behind), in a clean linked worktree
/// - `feature`    2 ahead / 0 behind, in a linked worktree with 2 uncommitted changes
/// - `alpha`      merged at the tip of the base, no worktree
/// - `stale`      1 ahead / 1 behind, no worktree
struct Scenario {
    sandbox: Sandbox,
    repo: Repo,
    done_worktree: PathBuf,
    feature_worktree: PathBuf,
}

fn scenario() -> Scenario {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    repo.git(&["branch", "zeta-done"]);
    repo.git(&["checkout", "-q", "-b", "stale"]);
    repo.commit_file("stale.txt", "s\n", "stale work");
    repo.git(&["checkout", "-q", "trunk"]);
    repo.commit_file("b.txt", "2\n", "second");
    repo.git(&["branch", "alpha"]);

    let done_worktree = sandbox.path("wt-done");
    repo.git(&["worktree", "add", "-q", path_arg(&done_worktree), "zeta-done"]);
    let feature_worktree = sandbox.path("wt-feature");
    repo.git(&["worktree", "add", "-q", "-b", "feature", path_arg(&feature_worktree), "trunk"]);
    repo.commit_file_in(&feature_worktree, "f1.txt", "f\n", "feature one");
    repo.commit_file_in(&feature_worktree, "f2.txt", "f\n", "feature two");
    common::write_file(&feature_worktree.join("untracked.txt"), "new\n");
    common::write_file(&feature_worktree.join("a.txt"), "changed\n");

    Scenario { sandbox, repo, done_worktree, feature_worktree }
}

fn entry<'a>(document: &'a Value, branch: &str) -> &'a Value {
    document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["branch"] == branch)
        .unwrap_or_else(|| panic!("no entry for {branch} in {document}"))
}

#[test]
fn json_lists_every_worktree_and_branch_with_its_state_against_a_non_main_base() {
    let s = scenario();
    let run = s.sandbox.run(&["status", "--json", "--repo", path_arg(&s.repo.dir)]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let document = run.json();
    assert!(same_path(document["repo"].as_str().unwrap(), &s.repo.dir), "{document}");
    assert_eq!(document["base"]["branch"], "trunk");

    // Base first, then worktrees, then branches without a worktree; inside a group by state
    // (merged, ahead, diverged) and then by name.
    let order: Vec<(&str, &str)> = document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["branch"].as_str().unwrap(), entry["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        order,
        [("trunk", "base"), ("zeta-done", "merged"), ("feature", "ahead"), ("alpha", "merged"), ("stale", "diverged")]
    );

    let counts = |branch: &str| {
        let entry = entry(&document, branch);
        (entry["ahead"].as_u64().unwrap(), entry["behind"].as_u64().unwrap())
    };
    assert_eq!(counts("trunk"), (0, 0));
    assert_eq!(counts("zeta-done"), (0, 1));
    assert_eq!(counts("feature"), (2, 0));
    assert_eq!(counts("alpha"), (0, 0));
    assert_eq!(counts("stale"), (1, 1));

    let trunk = entry(&document, "trunk");
    assert!(same_path(trunk["worktree"].as_str().unwrap(), &s.repo.dir), "{trunk}");
    assert_eq!(trunk["uncommittedChanges"], 0);
    assert_eq!(trunk["dirty"], false);
    assert_eq!(trunk["head"], s.repo.git(&["rev-parse", "trunk"]));
    assert_eq!(trunk["committedAt"], s.repo.git(&["log", "-1", "--format=%cI", "trunk"]));

    let done = entry(&document, "zeta-done");
    assert!(same_path(done["worktree"].as_str().unwrap(), &s.done_worktree), "{done}");
    assert_eq!((&done["uncommittedChanges"], &done["dirty"]), (&Value::from(0), &Value::from(false)));

    let feature = entry(&document, "feature");
    assert!(same_path(feature["worktree"].as_str().unwrap(), &s.feature_worktree), "{feature}");
    assert_eq!(feature["uncommittedChanges"], 2);
    assert_eq!(feature["dirty"], true);
    assert_eq!(feature["head"], s.repo.git(&["rev-parse", "feature"]));

    // A branch with no worktree has no working tree to be dirty.
    let stale = entry(&document, "stale");
    assert_eq!(stale["worktree"], Value::Null);
    assert_eq!(stale["uncommittedChanges"], Value::Null);
    assert_eq!(stale["dirty"], false);

    for entry in document["entries"].as_array().unwrap() {
        assert_eq!(entry["detached"], false, "{entry}");
        assert_eq!(entry["operation"], Value::Null, "{entry}");
        assert_eq!(entry["locked"], false, "{entry}");
        assert_eq!(entry["prunable"], false, "{entry}");
    }
}

/// Splits a table row on runs of two or more spaces (cells never contain a double space).
fn cells(line: &str) -> Vec<String> {
    line.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).map(str::to_owned).collect()
}

#[test]
fn table_names_the_base_and_uses_the_spanish_state_words() {
    let s = scenario();
    let run = s.sandbox.run(&["status", "--repo", path_arg(&s.repo.dir)]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(lines[0], "Base: trunk (rama del worktree principal)");
    assert_eq!(
        cells(lines[1]),
        ["RAMA", "ESTADO", "ADELANTADA", "DETRÁS", "CAMBIOS SIN COMMITEAR", "NOTAS", "WORKTREE"]
    );

    let rows: Vec<Vec<String>> = lines[2..].iter().map(|line| cells(line)).collect();
    assert_eq!(rows.len(), 5, "{}", run.stdout);
    let summary: Vec<Vec<&str>> = rows.iter().map(|row| row[..6].iter().map(String::as_str).collect()).collect();
    assert_eq!(
        summary,
        [
            ["trunk", "base", "0", "0", "no", "-"],
            ["zeta-done", "mergeada", "0", "1", "no", "-"],
            ["feature", "adelantada", "2", "0", "sí (2)", "-"],
            ["alpha", "mergeada", "0", "0", "-", "-"],
            ["stale", "desfasada", "1", "1", "-", "-"],
        ]
    );
    assert!(same_path(&rows[0][6], &s.repo.dir), "{}", run.stdout);
    assert!(same_path(&rows[2][6], &s.feature_worktree), "{}", run.stdout);
    assert_eq!(rows[4][6], "-");

    // Aligned: every row starts each column where the header does.
    let column = |line: &str, text: &str| line[..line.find(text).unwrap()].chars().count();
    assert_eq!(column(lines[1], "ESTADO"), column(lines[3], "mergeada"));
    assert_eq!(column(lines[1], "ESTADO"), column(lines[6], "desfasada"));
    assert_eq!(column(lines[1], "WORKTREE"), column(lines[2], &rows[0][6]));
    assert_eq!(column(lines[1], "WORKTREE"), column(lines[4], &rows[2][6]));
}

#[test]
fn status_changes_nothing_in_the_repository_not_even_the_index() {
    let s = scenario();
    let checkouts = [s.repo.dir.as_path(), s.done_worktree.as_path(), s.feature_worktree.as_path()];
    let before = s.repo.snapshot(&checkouts);
    // A tracked file rewritten with the same content: a plain `git status` would refresh the
    // index here, a read-only tool must not.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    common::write_file(&s.repo.dir.join("b.txt"), "2\n");
    let index_before: Vec<Vec<u8>> = checkouts.iter().map(|checkout| s.repo.index_bytes(checkout)).collect();

    for args in [vec!["status"], vec!["status", "--json"], vec!["status", "--base", "feature"]] {
        let mut full = args.clone();
        full.extend(["--repo", path_arg(&s.feature_worktree)]);
        let run = s.sandbox.run(&full);
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
    }

    let index_after: Vec<Vec<u8>> = checkouts.iter().map(|checkout| s.repo.index_bytes(checkout)).collect();
    assert!(index_before == index_after, "status rewrote an index file");
    assert_eq!(before, s.repo.snapshot(&checkouts));
}

#[test]
fn a_detached_locked_worktree_and_a_missing_one_are_reported_as_such() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    repo.commit_file("b.txt", "2\n", "second");
    let detached = sandbox.path("wt-detached");
    repo.git(&["worktree", "add", "-q", "--detach", path_arg(&detached), "trunk~1"]);
    repo.git(&["worktree", "lock", "--reason", "in use", path_arg(&detached)]);
    let gone = sandbox.path("wt-gone");
    repo.git(&["worktree", "add", "-q", "-b", "gone", path_arg(&gone), "trunk"]);
    std::fs::remove_dir_all(&gone).unwrap();

    let run = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    let entries = document["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "{document}");

    let detached_entry = entries.iter().find(|entry| entry["detached"] == true).expect("a detached entry");
    assert_eq!(detached_entry["branch"], Value::Null);
    assert_eq!(detached_entry["head"], repo.git(&["rev-parse", "trunk~1"]));
    assert_eq!(detached_entry["state"], "merged");
    assert_eq!((detached_entry["ahead"].as_u64(), detached_entry["behind"].as_u64()), (Some(0), Some(1)));
    assert_eq!(detached_entry["locked"], true);
    assert_eq!(detached_entry["lockReason"], "in use");
    assert_eq!(detached_entry["uncommittedChanges"], 0);
    assert_eq!(detached_entry["committedAt"], repo.git(&["log", "-1", "--format=%cI", "trunk~1"]));

    let gone_entry = entry(&document, "gone");
    assert_eq!(gone_entry["prunable"], true);
    assert_eq!(gone_entry["state"], "merged");
    assert_eq!(gone_entry["uncommittedChanges"], Value::Null);
    assert!(gone_entry["worktree"].as_str().unwrap().contains("wt-gone"), "{gone_entry}");

    let table = sandbox.run(&["status", "--repo", path_arg(&repo.dir)]);
    assert_eq!(table.code, 0, "{}", table.stderr);
    let short = &repo.git(&["rev-parse", "trunk~1"])[..7];
    let detached_row = table.stdout.lines().find(|line| line.contains("detached")).expect("a detached row");
    assert!(detached_row.contains(&format!("(detached {short})")), "{}", table.stdout);
    assert!(detached_row.contains("bloqueado"), "{}", table.stdout);
    let gone_row = table.stdout.lines().find(|line| line.starts_with("gone")).expect("a row for gone");
    assert!(gone_row.contains("directorio ausente"), "{}", table.stdout);
}

/// Two branches that change the same line, so combining them stops on a conflict.
fn conflicting(sandbox: &Sandbox) -> (Repo, PathBuf) {
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "base\n", "first");
    let worktree = sandbox.path("wt-topic");
    repo.git(&["worktree", "add", "-q", "-b", "topic", path_arg(&worktree), "trunk"]);
    repo.commit_file_in(&worktree, "a.txt", "topic\n", "topic change");
    repo.commit_file("a.txt", "trunk\n", "trunk change");
    (repo, worktree)
}

#[test]
fn a_merge_stopped_on_a_conflict_is_reported_as_an_operation_in_progress() {
    let sandbox = Sandbox::new();
    let (repo, worktree) = conflicting(&sandbox);
    let merge = repo.try_git_in(&worktree, &["merge", "trunk"]);
    assert!(!merge.status.success(), "the merge was expected to stop on a conflict");

    let run = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    let topic = entry(&document, "topic");
    assert_eq!(topic["operation"], "merge");
    assert_eq!(topic["state"], "diverged");
    assert_eq!(topic["dirty"], true);
    assert_eq!(entry(&document, "trunk")["operation"], Value::Null);

    let table = sandbox.run(&["status", "--repo", path_arg(&repo.dir)]);
    let row = table.stdout.lines().find(|line| line.starts_with("topic")).expect("a row for topic");
    assert!(row.contains("desfasada") && row.contains("merge en curso"), "{}", table.stdout);
}

#[test]
fn a_rebase_stopped_on_a_conflict_keeps_its_branch_attached_to_the_worktree() {
    let sandbox = Sandbox::new();
    let (repo, worktree) = conflicting(&sandbox);
    let rebase = repo.try_git_in(&worktree, &["rebase", "trunk"]);
    assert!(!rebase.status.success(), "the rebase was expected to stop on a conflict");

    let run = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    // Git detaches HEAD while it rebases; the branch must not show up as "without a worktree".
    assert_eq!(document["entries"].as_array().unwrap().len(), 2, "{document}");
    let topic = entry(&document, "topic");
    assert_eq!(topic["operation"], "rebase");
    assert!(same_path(topic["worktree"].as_str().unwrap(), &worktree), "{topic}");
    assert_eq!(topic["state"], "diverged");
    assert_eq!(topic["head"], repo.git(&["rev-parse", "topic"]));
}

#[test]
fn other_operations_in_progress_are_named() {
    let sandbox = Sandbox::new();
    let (repo, worktree) = conflicting(&sandbox);
    let pick = repo.try_git_in(&worktree, &["cherry-pick", "trunk"]);
    assert!(!pick.status.success(), "the cherry-pick was expected to stop on a conflict");
    let document = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]).json();
    assert_eq!(entry(&document, "topic")["operation"], "cherry-pick");

    repo.git_in(&worktree, &["cherry-pick", "--abort"]);
    repo.commit_file_in(&worktree, "a.txt", "topic again\n", "second topic change");
    let revert = repo.try_git_in(&worktree, &["revert", "--no-edit", "HEAD~1"]);
    assert!(!revert.status.success(), "the revert was expected to stop on a conflict");
    let document = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]).json();
    assert_eq!(entry(&document, "topic")["operation"], "revert");
}

#[test]
fn a_repository_without_commits_is_a_clear_error() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");

    let run = sandbox.run(&["status", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("trunk") && run.stderr.contains("no tiene commits"), "{}", run.stderr);
}

#[test]
fn worktrees_of_a_bare_repository_are_listed_without_the_bare_entry() {
    let sandbox = Sandbox::new();
    let origin = sandbox.init_repo("origin", "trunk");
    origin.commit_file("a.txt", "1\n", "first");
    let bare = sandbox.path("central.git");
    origin.git(&["clone", "-q", "--bare", ".", path_arg(&bare)]);
    let worktree = sandbox.path("wt-topic");
    origin.git_in(&bare, &["worktree", "add", "-q", "-b", "topic", path_arg(&worktree), "trunk"]);
    origin.git_in(&worktree, &["config", "user.name", "Test Author"]);
    origin.git_in(&worktree, &["config", "user.email", "test@example.invalid"]);
    origin.commit_file_in(&worktree, "t.txt", "t\n", "topic work");

    let run = sandbox.run(&["status", "--json", "--repo", path_arg(&worktree)]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    // The bare repository has no checkout; its HEAD still names the base.
    assert_eq!(document["base"]["branch"], "trunk");
    assert_eq!(document["base"]["source"], "main-worktree");
    let rows: Vec<(&str, &str, bool)> = document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["branch"].as_str().unwrap(), entry["state"].as_str().unwrap(), entry["worktree"].is_null()))
        .collect();
    assert_eq!(rows, [("trunk", "base", true), ("topic", "ahead", false)]);
}

/// Verifier blocker B2: what counts as "uncommitted" must not depend on the user's git
/// configuration, and index flags that hide local edits from `git status` are changes too.
#[test]
fn b2_uncommitted_changes_are_seen_whatever_the_git_config_or_the_index_flags_say() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("settings.json", "cfg\n", "base");
    repo.commit_file("gone.txt", "kept only in git\n", "second file");
    repo.git(&["config", "status.showUntrackedFiles", "no"]);
    let wip = repo.add_worktree("wip", "trunk");
    common::write_file(&wip.join("new-module.rs"), "work\n");
    common::write_file(&wip.join("docs").join("a.md"), "a\n");
    common::write_file(&wip.join("docs").join("b.md"), "b\n");
    let tweak = repo.add_worktree("tweak", "trunk");
    repo.git_in(&tweak, &["update-index", "--skip-worktree", "settings.json"]);
    common::write_file(&tweak.join("settings.json"), "edit\n");
    let assumed = repo.add_worktree("assumed", "trunk");
    repo.git_in(&assumed, &["update-index", "--assume-unchanged", "settings.json"]);
    common::write_file(&assumed.join("settings.json"), "other edit\n");
    // What a sparse checkout looks like: flagged skip-worktree and absent from the directory.
    // There is nothing local to lose, so this one is clean.
    let sparse = repo.add_worktree("sparse", "trunk");
    repo.git_in(&sparse, &["update-index", "--skip-worktree", "gone.txt"]);
    std::fs::remove_file(sparse.join("gone.txt")).unwrap();

    let run = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    // Every untracked file counts, one by one, not one line per directory.
    assert_eq!(entry(&document, "wip")["uncommittedChanges"], 3);
    assert_eq!(entry(&document, "wip")["dirty"], true);
    assert_eq!(entry(&document, "wip")["hiddenChanges"], serde_json::json!([]));
    for branch in ["tweak", "assumed"] {
        let flagged = entry(&document, branch);
        assert_eq!(flagged["dirty"], true, "{flagged}");
        assert_eq!(flagged["uncommittedChanges"], 1, "{flagged}");
        assert_eq!(flagged["hiddenChanges"], serde_json::json!(["settings.json"]), "{flagged}");
    }
    assert_eq!(entry(&document, "sparse")["dirty"], false);
    assert_eq!(entry(&document, "sparse")["hiddenChanges"], serde_json::json!([]));

    let table = sandbox.run(&["status", "--repo", path_arg(&repo.dir)]);
    let row = |branch: &str| cells(table.stdout.lines().find(|line| line.starts_with(branch)).unwrap_or_else(|| panic!("no row for {branch}:\n{}", table.stdout)));
    assert_eq!(row("wip")[4], "sí (3)");
    assert_eq!(row("tweak")[4], "sí (1)");
    assert!(row("tweak")[5].contains("cambios ocultos (skip-worktree/assume-unchanged)"), "{}", table.stdout);
    assert!(row("assumed")[5].contains("cambios ocultos"), "{}", table.stdout);
    assert_eq!(row("sparse")[4], "no");
}
