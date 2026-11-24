//! `.aether/project.json`: optional, every key optional, and never silently ignored when wrong.
mod common;

use common::{path_arg, Sandbox};

#[test]
fn a_missing_file_an_empty_object_and_a_full_file_are_all_accepted() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    let status = || sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir)]);

    assert_eq!(status().code, 0);

    repo.config("{}");
    assert_eq!(status().code, 0);

    // A UTF-8 byte order mark (what Windows PowerShell 5.1 writes) is not a syntax error.
    repo.config("\u{feff}{ \"integrate\": { \"strategy\": \"rebase\" } }");
    let with_bom = status();
    assert_eq!(with_bom.code, 0, "{}", with_bom.stderr);

    repo.config(
        r#"{
          "base": "trunk",
          "integrate": { "strategy": "merge" },
          "verify": {
            "quick": [ { "run": "git --version", "cwd": "." } ],
            "full":  [ { "run": "git --version" }, { "run": ["git", "--version"] } ],
            "env": { "NAME": "value" },
            "timeoutSecs": 1800,
            "cache": true
          },
          "build": {
            "steps": [ { "run": "git --version", "cwd": "." }, { "run": ["git", "--version"] } ],
            "env": { "BUILD_FLAG": "1" },
            "timeoutSecs": 900,
            "cache": false
          }
        }"#,
    );
    let full = status();
    assert_eq!(full.code, 0, "{}", full.stderr);
    assert_eq!(full.json()["base"]["source"], "config");
}

#[test]
fn a_malformed_file_is_an_error_that_names_the_file_and_the_problem() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");

    // (file content, text the message must contain)
    let cases: &[(&str, &str)] = &[
        ("{ not json", "JSON"),
        ("[]", "objeto"),
        (r#"{ "base": 7 }"#, "base"),
        (r#"{ "base": "" }"#, "base"),
        (r#"{ "bsae": "trunk" }"#, "bsae"),
        (r#"{ "integrate": { "strategy": "squash" } }"#, "squash"),
        (r#"{ "integrate": { "strategy": "merge", "push": true } }"#, "push"),
        (r#"{ "verify": { "quick": {} } }"#, "verify.quick"),
        (r#"{ "verify": { "full": [ {} ] } }"#, "verify.full[0]"),
        (r#"{ "verify": { "full": [ { "run": "" } ] } }"#, "verify.full[0].run"),
        (r#"{ "verify": { "full": [ { "run": [] } ] } }"#, "verify.full[0].run"),
        (r#"{ "verify": { "full": [ { "run": ["git", 3] } ] } }"#, "verify.full[0].run"),
        (r#"{ "verify": { "full": [ { "run": "git \"unterminated" } ] } }"#, "comilla"),
        (r#"{ "verify": { "full": [ { "run": "git --version" }, { "run": "git --version", "cwd": "../outside" } ] } }"#, "verify.full[1].cwd"),
        (r#"{ "verify": { "quick": [ { "run": "git --version", "cwd": "sub/../../outside" } ] } }"#, "verify.quick[0].cwd"),
        (r#"{ "verify": { "quick": [ { "run": "git --version", "cwd": "/abs" } ] } }"#, "verify.quick[0].cwd"),
        (r#"{ "verify": { "quick": [ { "run": "git --version", "cwd": "C:\\abs" } ] } }"#, "verify.quick[0].cwd"),
        (r#"{ "verify": { "quick": [ { "run": "git --version", "shell": true } ] } }"#, "shell"),
        (r#"{ "verify": { "env": { "NAME": 1 } } }"#, "verify.env.NAME"),
        (r#"{ "verify": { "timeoutSecs": 0 } }"#, "verify.timeoutSecs"),
        (r#"{ "verify": { "timeoutSecs": "10" } }"#, "verify.timeoutSecs"),
        (r#"{ "verify": { "cache": "yes" } }"#, "verify.cache"),
        (r#"{ "verify": { "timeout": 5 } }"#, "timeout"),
        (r#"{ "integrate": { "regenerable": "out" } }"#, "integrate.regenerable"),
        (r#"{ "integrate": { "regenerable": ["out", 3] } }"#, "integrate.regenerable[1]"),
        (r#"{ "integrate": { "regenerable": [""] } }"#, "integrate.regenerable[0]"),
        (r#"{ "integrate": { "regenerable": ["../outside"] } }"#, "integrate.regenerable[0]"),
        (r#"{ "integrate": { "regenerable": ["/abs"] } }"#, "integrate.regenerable[0]"),
        (r#"{ "build": [] }"#, "build"),
        (r#"{ "build": { "steps": {} } }"#, "build.steps"),
        (r#"{ "build": { "steps": [ {} ] } }"#, "build.steps[0]"),
        (r#"{ "build": { "steps": [ { "run": "" } ] } }"#, "build.steps[0].run"),
        (r#"{ "build": { "steps": [ { "run": "git --version", "cwd": "../outside" } ] } }"#, "build.steps[0].cwd"),
        (r#"{ "build": { "env": { "NAME": 1 } } }"#, "build.env.NAME"),
        (r#"{ "build": { "env": { "A=B": "1" } } }"#, "build.env.A=B"),
        (r#"{ "build": { "timeoutSecs": 0 } }"#, "build.timeoutSecs"),
        (r#"{ "build": { "timeoutSecs": "10" } }"#, "build.timeoutSecs"),
        (r#"{ "build": { "cache": "yes" } }"#, "build.cache"),
        (r#"{ "build": { "quick": [] } }"#, "build.quick"),
    ];
    for (content, expected) in cases {
        repo.config(content);
        // Every command reads the file, so every command reports it.
        for args in [["status", "--json"], ["verify", "--json"], ["build", "--json"]] {
            let run = sandbox.run(&[args[0], args[1], "--repo", path_arg(&repo.dir)]);
            assert_eq!(run.code, 1, "{content} with {args:?} must fail\nstdout: {}", run.stdout);
            assert_eq!(run.stdout, "", "{content}");
            assert!(run.stderr.contains("project.json"), "{content}: the message must name the file: {}", run.stderr);
            assert!(run.stderr.contains(expected), "{content}: expected {expected:?} in: {}", run.stderr);
        }
    }
}

#[test]
fn the_file_is_read_from_the_top_level_of_the_checkout_the_tool_is_pointed_at() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("sub/a.txt", "1\n", "first");
    repo.git(&["branch", "other"]);
    let linked = sandbox.path("wt-linked");
    repo.git(&["worktree", "add", "-q", "-b", "linked", path_arg(&linked), "trunk"]);
    // Only the main checkout has a config (uncommitted): the linked worktree does not see it.
    repo.config(r#"{ "base": "other" }"#);

    let from_subdirectory = sandbox.run(&["status", "--json", "--repo", path_arg(&repo.dir.join("sub"))]).json();
    assert_eq!(from_subdirectory["base"]["branch"], "other");
    assert_eq!(from_subdirectory["base"]["source"], "config");

    let from_linked = sandbox.run(&["status", "--json", "--repo", path_arg(&linked)]).json();
    assert_eq!(from_linked["base"]["branch"], "trunk");
    assert_eq!(from_linked["base"]["source"], "main-worktree");
}
