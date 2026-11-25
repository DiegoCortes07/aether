//! Command line contract: help, usage errors (exit code 2) and runtime errors (exit code 1).
mod common;

use common::{path_arg, Sandbox};

#[test]
fn help_documents_every_command_flag_the_config_file_and_the_detection_table() {
    let sandbox = Sandbox::new();
    let help = sandbox.run(&["--help"]);

    assert_eq!(help.code, 0);
    assert_eq!(help.stderr, "");
    for expected in [
        "aether-worktrees status",
        "aether-worktrees verify",
        "aether-worktrees build",
        "--repo",
        "--base",
        "--json",
        "--quick",
        "--full",
        ".aether/project.json",
        "timeoutSecs",
        "strategy",
        "Cargo.toml",
        "package.json",
        "pnpm-lock.yaml",
        "go.mod",
        "pyproject.toml",
        "*.csproj",
        "origin/HEAD",
        "init.defaultBranch",
        "sccache",
        "mergeada",
        "adelantada",
        "desfasada",
        "con cambios sin commitear",
        "aether-worktrees integrate",
        "--apply",
        "--only",
        "--all-branches",
        "--keep",
        "--strategy",
        "--list",
        "checkout de la rama base",
    ] {
        assert!(help.stdout.contains(expected), "--help does not mention {expected:?}:\n{}", help.stdout);
    }
}

#[test]
fn help_is_also_a_subcommand_and_every_subcommand_accepts_it() {
    let sandbox = Sandbox::new();
    let general = sandbox.run(&["--help"]).stdout;

    let word = sandbox.run(&["help"]);
    assert_eq!((word.code, word.stdout.as_str(), word.stderr.as_str()), (0, general.as_str(), ""));

    for subcommand in ["status", "verify", "build", "integrate"] {
        let help = sandbox.run(&[subcommand, "--help"]);
        assert_eq!(help.code, 0, "{subcommand} --help");
        assert_eq!(help.stderr, "");
        assert!(help.stdout.contains(&format!("aether-worktrees {subcommand}")), "{}", help.stdout);
        assert!(help.stdout.contains("--repo"), "{}", help.stdout);
        assert_eq!(sandbox.run(&["help", subcommand]).stdout, help.stdout, "help {subcommand}");
    }
    // `--help` wins even next to other flags, and never runs the command.
    let mixed = sandbox.run(&["verify", "--quick", "--help"]);
    assert_eq!(mixed.code, 0);
    assert!(mixed.stdout.contains("--quick"), "{}", mixed.stdout);
}

#[test]
fn usage_errors_exit_2_with_nothing_on_stdout_and_a_pointer_to_help() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1", "first");
    let dir = path_arg(&repo.dir);

    let cases: &[&[&str]] = &[
        &[],
        &["frobnicate"],
        &["status", "--repo", dir, "--nope"],
        &["status", "--repo", dir, "extra"],
        &["status", "--repo"],
        &["status", "--base"],
        &["status", "--repo", dir, "--repo", dir],
        &["status", "--repo", dir, "--json", "--json"],
        &["status", "--repo", dir, "--quick"],
        &["verify", "--repo", dir, "--quick", "--full"],
        &["verify", "--repo", dir, "--base", "trunk"],
        &["verify", "--repo", dir, "--quick", "--quick"],
        &["build", "--repo", dir, "--quick"],
        &["build", "--repo", dir, "--full"],
        &["build", "--repo", dir, "--list", "--list"],
    ];
    for args in cases {
        let run = sandbox.run(args);
        assert_eq!(run.code, 2, "{args:?} must be a usage error\nstderr: {}", run.stderr);
        assert_eq!(run.stdout, "", "{args:?} must print nothing on stdout");
        assert!(run.stderr.contains("--help"), "{args:?} must point to --help: {}", run.stderr);
    }
}

#[test]
fn a_directory_outside_any_repository_is_a_runtime_error_not_a_usage_error() {
    let sandbox = Sandbox::new();
    let plain = sandbox.path("plain");
    std::fs::create_dir_all(&plain).unwrap();
    // Keep git from walking up into a repository that may contain the temp directory.
    let ceiling = path_arg(&sandbox.root).to_owned();

    for subcommand in ["status", "verify", "build", "integrate"] {
        let mut tool = sandbox.tool();
        tool.env("GIT_CEILING_DIRECTORIES", &ceiling).args([subcommand, "--repo", path_arg(&plain)]);
        let run = common::run(&mut tool);
        assert_eq!(run.code, 1, "{subcommand}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(run.stderr.contains("repositorio git"), "{}", run.stderr);
    }

    let missing = sandbox.run(&["status", "--repo", path_arg(&sandbox.path("does-not-exist"))]);
    assert_eq!(missing.code, 1);
    assert_eq!(missing.stdout, "");
    assert!(missing.stderr.contains("does-not-exist"), "{}", missing.stderr);
}

#[test]
fn repo_defaults_to_the_current_directory_and_accepts_any_directory_inside_a_checkout() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("nested/deep/a.txt", "1", "first");
    let nested = repo.dir.join("nested").join("deep");

    let mut from_cwd = sandbox.tool();
    from_cwd.current_dir(&nested).args(["status", "--json"]);
    let from_cwd = common::run(&mut from_cwd);
    let by_flag = sandbox.run(&["status", "--json", "--repo", path_arg(&nested)]);
    let by_equals = sandbox.run(&["status", "--json", &format!("--repo={}", path_arg(&nested))]);

    assert_eq!(from_cwd.code, 0, "{}", from_cwd.stderr);
    assert_eq!(by_flag.code, 0, "{}", by_flag.stderr);
    let document = from_cwd.json();
    assert!(common::same_path(document["repo"].as_str().unwrap(), &repo.dir), "{document}");
    assert_eq!(document["base"]["branch"], "trunk");
    assert_eq!(document, by_flag.json());
    assert_eq!(document, by_equals.json());
}
