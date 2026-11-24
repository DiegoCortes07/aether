//! Base branch resolution order: `--base`, config, `origin/HEAD`, `init.defaultBranch`,
//! `main`, `master`, and finally the branch of the main worktree.
mod common;

use common::{path_arg, Repo, Sandbox};

/// The `(branch, source)` pair `status --json` reports.
fn base_of(sandbox: &Sandbox, repo: &Repo, extra: &[&str]) -> (String, String) {
    let mut args = vec!["status", "--json", "--repo", path_arg(&repo.dir)];
    args.extend(extra);
    let run = sandbox.run(&args);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    (document["base"]["branch"].as_str().unwrap().to_owned(), document["base"]["source"].as_str().unwrap().to_owned())
}

fn pair(branch: &str, source: &str) -> (String, String) {
    (branch.to_owned(), source.to_owned())
}

/// A repository on `trunk` that also has every branch a lower-priority rule would pick.
fn repo_with_every_candidate(sandbox: &Sandbox) -> Repo {
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    for branch in ["main", "master", "develop", "release", "chosen", "configured"] {
        repo.git(&["branch", branch]);
    }
    repo
}

#[test]
fn each_rule_wins_over_the_ones_below_it() {
    let sandbox = Sandbox::new();
    let repo = repo_with_every_candidate(&sandbox);
    let tip = repo.git(&["rev-parse", "trunk"]);

    // 5. `main` exists.
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("main", "main"));

    // 4. `init.defaultBranch` names an existing branch.
    repo.git(&["config", "init.defaultBranch", "release"]);
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("release", "init-default-branch"));

    // 3. The remote's default branch.
    repo.git(&["update-ref", "refs/remotes/origin/develop", &tip]);
    repo.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/develop"]);
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("develop", "origin-head"));

    // 2. The repository's config file.
    repo.config(r#"{ "base": "configured" }"#);
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("configured", "config"));

    // 1. The flag.
    assert_eq!(base_of(&sandbox, &repo, &["--base", "chosen"]), pair("chosen", "flag"));
    assert_eq!(base_of(&sandbox, &repo, &["--base=chosen"]), pair("chosen", "flag"));
}

#[test]
fn the_fallbacks_end_at_the_branch_of_the_main_worktree() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");

    // Nothing else applies: no remote, no setting, no `main`, no `master`.
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("trunk", "main-worktree"));

    // A linked worktree on another branch does not change the answer.
    let linked = sandbox.path("wt-topic");
    repo.git(&["worktree", "add", "-q", "-b", "topic", path_arg(&linked), "trunk"]);
    let from_linked = sandbox.run(&["status", "--json", "--repo", path_arg(&linked)]).json();
    assert_eq!(from_linked["base"]["branch"], "trunk");
    assert_eq!(from_linked["base"]["source"], "main-worktree");

    // 6. `master` when there is no `main`.
    repo.git(&["branch", "master"]);
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("master", "master"));

    // A setting or a remote default that names no local branch is skipped, not an error.
    repo.git(&["config", "init.defaultBranch", "no-such-branch"]);
    let tip = repo.git(&["rev-parse", "trunk"]);
    repo.git(&["update-ref", "refs/remotes/origin/elsewhere", &tip]);
    repo.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/elsewhere"]);
    assert_eq!(base_of(&sandbox, &repo, &[]), pair("master", "master"));
}

#[test]
fn the_table_says_where_the_base_came_from() {
    let sandbox = Sandbox::new();
    let repo = repo_with_every_candidate(&sandbox);
    let first_line = |extra: &[&str]| {
        let mut args = vec!["status", "--repo", path_arg(&repo.dir)];
        args.extend(extra);
        let run = sandbox.run(&args);
        assert_eq!(run.code, 0, "{}", run.stderr);
        run.stdout.lines().next().unwrap().to_owned()
    };

    assert_eq!(first_line(&[]), "Base: main (existe la rama main)");
    assert_eq!(first_line(&["--base", "chosen"]), "Base: chosen (indicada con --base)");
    repo.config(r#"{ "base": "configured" }"#);
    assert_eq!(first_line(&[]), "Base: configured (definida en .aether/project.json)");
}

#[test]
fn a_base_that_is_not_a_local_branch_is_an_error_whether_it_comes_from_the_flag_or_the_config() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");

    let by_flag = sandbox.run(&["status", "--repo", path_arg(&repo.dir), "--base", "nope"]);
    assert_eq!(by_flag.code, 1);
    assert_eq!(by_flag.stdout, "");
    assert!(by_flag.stderr.contains("nope") && by_flag.stderr.contains("--base"), "{}", by_flag.stderr);

    repo.config(r#"{ "base": "missing-branch" }"#);
    let by_config = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(by_config.code, 1);
    assert_eq!(by_config.stdout, "");
    assert!(
        by_config.stderr.contains("missing-branch") && by_config.stderr.contains("project.json"),
        "{}",
        by_config.stderr
    );
}
