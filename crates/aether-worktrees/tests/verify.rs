//! `verify`: runs the configured quick or full steps of a checkout, in order, without a shell.
//! Steps use `git` itself so the tests need no other toolchain.
mod common;

use common::{command_of, path_arg, Repo, Sandbox};
use serde_json::Value;
use std::time::{Duration, Instant};

const FAILING: &str = "git rev-parse --verify refs/heads/no-such-branch";

fn repo_with_config(sandbox: &Sandbox, config: &str) -> Repo {
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("sub/dir/a.txt", "1\n", "only commit");
    repo.config(config);
    repo
}

fn verify(sandbox: &Sandbox, repo: &Repo, extra: &[&str]) -> common::Run {
    let mut args = vec!["verify", "--repo", path_arg(&repo.dir)];
    args.extend(extra);
    sandbox.run(&args)
}

#[test]
fn passing_steps_exit_0_and_report_command_cwd_exit_code_duration_and_output() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": { "full": [
            { "run": "git --version" },
            { "run": "git rev-parse --show-prefix", "cwd": "sub/dir" }
        ] } }"#,
    );

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    assert!(common::same_path(document["repo"].as_str().unwrap(), &repo.dir), "{document}");
    assert_eq!(document["level"], "full");
    assert_eq!(document["source"], "config");
    assert_eq!(document["result"], "passed");
    assert_eq!(document["notRun"], Value::Array(vec![]));

    let steps = document["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{document}");
    assert_eq!(steps[0]["command"], serde_json::json!(["git", "--version"]));
    assert_eq!(steps[0]["cwd"], ".");
    assert_eq!(steps[0]["status"], "passed");
    assert_eq!(steps[0]["exitCode"], 0);
    assert!(steps[0]["durationMs"].is_u64(), "{document}");
    assert_eq!(steps[0]["accelerator"], Value::Null);
    assert!(steps[0]["outputTail"].as_str().unwrap().starts_with("git version "), "{document}");
    // The step really ran in its `cwd`.
    assert_eq!(steps[1]["cwd"], "sub/dir");
    assert_eq!(steps[1]["outputTail"], "sub/dir/");
    // With --json the live output goes to stderr, so stdout stays one JSON document.
    assert!(run.stderr.contains("git version "), "{}", run.stderr);
}

#[test]
fn text_output_streams_each_step_and_ends_with_one_summary_line_per_step() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": { "full": [
            { "run": "git --version" },
            { "run": "git rev-parse --show-prefix", "cwd": "sub/dir" }
        ] } }"#,
    );

    let run = verify(&sandbox, &repo, &[]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let position = |text: &str| run.stdout.find(text).unwrap_or_else(|| panic!("{text:?} not in:\n{}", run.stdout));
    // Header, then each step announced before its own output, then the summary.
    assert!(position("Verificación completa") < position("[1/2] git --version"));
    assert!(position("[1/2] git --version") < position("git version "));
    assert!(position("git version ") < position("[2/2] git rev-parse --show-prefix"));
    assert!(position("[2/2] git rev-parse --show-prefix") < position("sub/dir/"));
    assert!(position("sub/dir/") < position("Resumen:"));

    let summary: Vec<&str> = run.stdout[position("Resumen:")..].lines().skip(1).collect();
    assert_eq!(summary.len(), 2, "{}", run.stdout);
    assert!(summary[0].contains("OK") && summary[0].contains("git --version") && summary[0].contains("en ."), "{}", summary[0]);
    assert!(
        summary[1].contains("OK") && summary[1].contains("git rev-parse --show-prefix") && summary[1].contains("en sub/dir"),
        "{}",
        summary[1]
    );
}

#[test]
fn the_first_failing_step_stops_the_run_and_exits_1() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        &format!(
            r#"{{ "verify": {{ "full": [
                {{ "run": "git --version" }},
                {{ "run": "{FAILING}" }},
                {{ "run": "git status" }}
            ] }} }}"#
        ),
    );

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 1);
    let document = run.json();
    assert_eq!(document["result"], "failed");
    let steps = document["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{document}");
    assert_eq!(steps[0]["status"], "passed");
    assert_eq!(steps[1]["status"], "failed");
    assert_eq!(steps[1]["exitCode"], 128);
    assert!(steps[1]["outputTail"].as_str().unwrap().contains("fatal"), "{document}");
    let not_run = document["notRun"].as_array().unwrap();
    assert_eq!(not_run.len(), 1, "{document}");
    assert_eq!(command_of(&not_run[0]), "git status");
    assert_eq!(not_run[0]["cwd"], ".");

    let text = verify(&sandbox, &repo, &[]);
    assert_eq!(text.code, 1);
    let summary: Vec<&str> = text.stdout[text.stdout.find("Resumen:").unwrap()..].lines().skip(1).collect();
    assert_eq!(summary.len(), 3, "{}", text.stdout);
    assert!(summary[0].contains("OK"), "{}", summary[0]);
    assert!(summary[1].contains("FALLÓ (código 128)") && summary[1].contains(FAILING), "{}", summary[1]);
    assert!(summary[2].contains("NO EJECUTADO") && summary[2].contains("git status"), "{}", summary[2]);
    // The step that never ran printed nothing.
    assert!(!text.stdout.contains("[3/3]"), "{}", text.stdout);
    // A failing step's own stderr is passed through.
    assert!(text.stderr.contains("fatal"), "{}", text.stderr);
}

#[test]
fn quick_and_full_are_separate_lists_and_full_is_the_default() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": {
            "quick": [ { "run": "git --version" } ],
            "full":  [ { "run": "git rev-parse --is-inside-work-tree" }, { "run": "git rev-parse --show-toplevel" } ]
        } }"#,
    );
    let commands = |extra: &[&str]| {
        let mut args = vec!["--json"];
        args.extend(extra);
        let run = verify(&sandbox, &repo, &args);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let document = run.json();
        let commands: Vec<String> = document["steps"].as_array().unwrap().iter().map(command_of).collect();
        (document["level"].as_str().unwrap().to_owned(), commands)
    };

    let full = ["git rev-parse --is-inside-work-tree".to_owned(), "git rev-parse --show-toplevel".to_owned()];
    assert_eq!(commands(&["--quick"]), ("quick".to_owned(), vec!["git --version".to_owned()]));
    assert_eq!(commands(&["--full"]), ("full".to_owned(), full.to_vec()));
    assert_eq!(commands(&[]), ("full".to_owned(), full.to_vec()));

    let quick_text = verify(&sandbox, &repo, &["--quick"]);
    assert!(quick_text.stdout.contains("Verificación rápida"), "{}", quick_text.stdout);
}

#[test]
fn run_is_a_string_split_on_whitespace_with_quoted_segments_or_an_array_and_never_a_shell() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": { "full": [
            { "run": "git   log -1 \"--format=two words: %s\"" },
            { "run": ["git", "log", "-1", "--format=from array: %s && echo $HOME"] }
        ] } }"#,
    );

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    let steps = document["steps"].as_array().unwrap();
    assert_eq!(steps[0]["command"], serde_json::json!(["git", "log", "-1", "--format=two words: %s"]));
    assert_eq!(steps[0]["outputTail"], "two words: only commit");
    // No expansion, no `&&`: the text reaches the program exactly as written.
    assert_eq!(steps[1]["outputTail"], "from array: only commit && echo $HOME");
}

#[test]
fn steps_inherit_the_environment_plus_the_configured_variables() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": {
            "full": [ { "run": "git var GIT_AUTHOR_IDENT" }, { "run": "git var GIT_COMMITTER_IDENT" } ],
            "env": { "GIT_AUTHOR_NAME": "From Config" }
        } }"#,
    );

    let mut tool = sandbox.tool();
    tool.env("GIT_COMMITTER_NAME", "From Parent").args(["verify", "--json", "--repo", path_arg(&repo.dir)]);
    let run = common::run(&mut tool);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    let steps = document["steps"].as_array().unwrap();
    assert!(steps[0]["outputTail"].as_str().unwrap().starts_with("From Config <"), "{document}");
    assert!(steps[1]["outputTail"].as_str().unwrap().starts_with("From Parent <"), "{document}");
}

#[test]
fn a_step_over_its_timeout_is_killed_and_reported_as_timed_out() {
    let sandbox = Sandbox::new();
    // A git alias that runs `sleep` through git's own shell: a child with a grandchild.
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": {
            "full": [ { "run": ["git", "-c", "alias.wait=!sleep 60", "wait"] }, { "run": "git --version" } ],
            "timeoutSecs": 1
        } }"#,
    );

    let started = Instant::now();
    let run = verify(&sandbox, &repo, &["--json"]);
    let elapsed = started.elapsed();

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(elapsed < Duration::from_secs(30), "the step was not killed: took {elapsed:?}");
    let document = run.json();
    assert_eq!(document["result"], "failed");
    let steps = document["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1, "{document}");
    assert_eq!(steps[0]["status"], "timed-out");
    assert_eq!(steps[0]["exitCode"], Value::Null);
    assert!(steps[0]["durationMs"].as_u64().unwrap() >= 1000, "{document}");
    assert_eq!(document["notRun"].as_array().unwrap().len(), 1, "{document}");

    let text = verify(&sandbox, &repo, &[]);
    assert_eq!(text.code, 1);
    assert!(text.stdout.contains("TIEMPO AGOTADO (1 s)"), "{}", text.stdout);
}

#[test]
fn a_program_that_cannot_be_started_or_a_missing_cwd_fails_the_step() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": {
            "quick": [ { "run": "no-such-program-aether-worktrees --flag" } ],
            "full":  [ { "run": "git --version", "cwd": "missing/dir" } ]
        } }"#,
    );

    let quick = verify(&sandbox, &repo, &["--quick", "--json"]);
    assert_eq!(quick.code, 1);
    let step = &quick.json()["steps"][0];
    assert_eq!(step["status"], "failed");
    assert_eq!(step["exitCode"], Value::Null);
    assert!(step["outputTail"].as_str().unwrap().contains("no-such-program-aether-worktrees"), "{step}");

    let full = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(full.code, 1);
    let step = &full.json()["steps"][0];
    assert_eq!(step["status"], "failed");
    assert!(step["outputTail"].as_str().unwrap().contains("missing/dir"), "{step}");
}

#[test]
fn nothing_to_run_is_its_own_result_and_never_a_pass() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("notes.txt", "no project markers here\n", "first");

    for level in ["--quick", "--full"] {
        let json = verify(&sandbox, &repo, &["--json", level]);
        assert_eq!(json.code, 1, "{level}");
        let document = json.json();
        assert_eq!(document["result"], "not-configured");
        assert_eq!(document["source"], "none");
        assert_eq!(document["steps"], Value::Array(vec![]));

        let text = verify(&sandbox, &repo, &[level]);
        assert_eq!(text.code, 1, "{level}");
        assert!(text.stdout.contains("No hay verificación configurada"), "{}", text.stdout);
        assert!(text.stdout.contains(".aether/project.json"), "{}", text.stdout);
        assert!(!text.stdout.contains("OK"), "{}", text.stdout);
    }

    // An explicitly empty list is the same result, not a silent pass.
    repo.config(r#"{ "verify": { "full": [] } }"#);
    let empty = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(empty.code, 1);
    assert_eq!(empty.json()["result"], "not-configured");
}

#[test]
fn verify_leaves_refs_and_the_working_tree_as_they_were() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(&sandbox, &format!(r#"{{ "verify": {{ "full": [ {{ "run": "{FAILING}" }} ], "quick": [ {{ "run": "git --version" }} ] }} }}"#));
    let before = repo.snapshot(&[repo.dir.as_path()]);

    assert_eq!(verify(&sandbox, &repo, &["--quick"]).code, 0);
    assert_eq!(verify(&sandbox, &repo, &["--full"]).code, 1);

    assert_eq!(before, repo.snapshot(&[repo.dir.as_path()]));
}

#[test]
fn a_program_with_a_directory_part_is_taken_from_the_step_directory() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": { "full": [
            { "run": "scripts/check one two" },
            { "run": "./check three", "cwd": "scripts" }
        ] } }"#,
    );
    std::fs::create_dir_all(repo.dir.join("scripts")).unwrap();
    common::fake_tool(&repo.dir.join("scripts"), "check", common::Fake::Echo);

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 0, "{}\n{}", run.stdout, run.stderr);
    let document = run.json();
    assert_eq!(document["steps"][0]["outputTail"], "FAKE check one two");
    assert_eq!(document["steps"][1]["outputTail"], "FAKE check three");
    assert_eq!(document["steps"][1]["cwd"], "scripts");
}

/// Makes `link` a directory link to `target`: a symlink, or a junction where Windows refuses
/// symlinks to unprivileged users.
fn link_directory(target: &std::path::Path, link: &std::path::Path) {
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_err() {
            let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
            assert!(made.status.success(), "mklink failed: {}", String::from_utf8_lossy(&made.stderr));
        }
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn a_cwd_that_leaves_the_checkout_through_a_link_is_refused() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(&sandbox, r#"{ "verify": { "full": [ { "run": "git --version", "cwd": "escape" } ] } }"#);
    let outside = sandbox.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    link_directory(&outside, &repo.dir.join("escape"));

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 1, "{}", run.stdout);
    let step = &run.json()["steps"][0];
    assert_eq!(step["status"], "failed");
    assert_eq!(step["exitCode"], Value::Null);
    let tail = step["outputTail"].as_str().unwrap();
    assert!(tail.contains("fuera del checkout"), "{step}");
    // The command never ran.
    assert!(!tail.contains("git version"), "{step}");
}

#[test]
fn the_result_keeps_only_the_tail_of_a_long_output() {
    let sandbox = Sandbox::new();
    // `git help -a` lists every command: far more than the tail keeps.
    let repo = repo_with_config(&sandbox, r#"{ "verify": { "full": [ { "run": "git help -a" } ] } }"#);

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let document = run.json();
    let tail = document["steps"][0]["outputTail"].as_str().unwrap();
    let printed: Vec<&str> = run.stderr.lines().collect();
    assert!(printed.len() > 60, "expected a long output, got {} lines", printed.len());
    assert_eq!(tail.lines().count(), 30, "{tail}");
    // It is the end of what was printed, in order.
    let last_printed: Vec<&str> = printed.iter().rev().skip_while(|line| line.trim().is_empty()).take(3).copied().collect();
    let last_kept: Vec<&str> = tail.lines().rev().take(3).collect();
    assert_eq!(last_kept, last_printed);
}

#[test]
fn list_prints_the_steps_and_where_they_come_from_without_running_anything() {
    let sandbox = Sandbox::new();
    // A step that would leave a trace if it ever ran: it creates a branch.
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": {
            "quick": [ { "run": "git --version" } ],
            "full":  [ { "run": "git update-ref refs/heads/created-by-a-step HEAD" }, { "run": "git status", "cwd": "sub/dir" } ]
        } }"#,
    );
    let before = repo.snapshot(&[repo.dir.as_path()]);

    let text = verify(&sandbox, &repo, &["--list"]);
    assert_eq!(text.code, 0, "{}", text.stderr);
    assert_eq!(text.stderr, "");
    let lines: Vec<&str> = text.stdout.lines().collect();
    assert!(lines[0].starts_with("Verificación completa") && lines[0].contains("pasos de .aether/project.json"), "{}", text.stdout);
    assert_eq!(lines[1..], ["  1. git update-ref refs/heads/created-by-a-step HEAD (en .)", "  2. git status (en sub/dir)", "No se ha ejecutado nada."]);

    let json = verify(&sandbox, &repo, &["--list", "--quick", "--json"]);
    assert_eq!(json.code, 0, "{}", json.stderr);
    let document = json.json();
    assert_eq!(document["level"], "quick");
    assert_eq!(document["source"], "config");
    assert_eq!(document["listed"], true);
    assert_eq!(document["steps"], serde_json::json!([{ "command": ["git", "--version"], "cwd": "." }]));

    assert_eq!(before, repo.snapshot(&[repo.dir.as_path()]));
    assert!(!repo.has_branch("created-by-a-step"));
}

#[test]
fn list_says_when_steps_are_detected_and_fails_when_there_are_none() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("notes.txt", "nothing to verify\n", "first");

    let none = verify(&sandbox, &repo, &["--list"]);
    assert_eq!(none.code, 1);
    assert!(none.stdout.contains("No hay verificación configurada"), "{}", none.stdout);
    let none_json = verify(&sandbox, &repo, &["--list", "--json"]);
    assert_eq!(none_json.code, 1);
    assert_eq!(none_json.json()["source"], "none");

    // A marker file is enough for a default; nothing needs to be installed to list it.
    repo.write("go.mod", "module example.invalid/x\n");
    let detected = verify(&sandbox, &repo, &["--list"]);
    assert_eq!(detected.code, 0, "{}", detected.stderr);
    assert!(detected.stdout.contains("pasos detectados por el tipo de proyecto"), "{}", detected.stdout);
    assert!(detected.stdout.contains("  1. go test ./... (en .)"), "{}", detected.stdout);
    assert_eq!(verify(&sandbox, &repo, &["--list", "--list"]).code, 2);
}

#[test]
fn verify_waits_visibly_when_build_semaphore_slot_is_held_and_propagates_held_env() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(&sandbox, r#"{ "verify": { "full": [ { "run": "git --version" } ] } }"#);
    let sem_dir = sandbox.path("sem-verify");

    // Release only after the child has actually seen contention. Git startup on
    // a loaded host can exceed a fixed delay before verify even tries the slot.
    let holder_opts = aether_worktrees::semaphore::Options {
        dir: sem_dir.clone(),
        slots: 1,
        label: "busy-agent".to_owned(),
        poll_interval: Duration::from_millis(40),
        reminder_interval: Duration::from_secs(10),
        corrupt_grace: Duration::from_secs(5),
        already_held: None,
    };
    let guard = aether_worktrees::semaphore::acquire(&holder_opts, &mut |_| {}).unwrap();

    let mut command = sandbox.tool();
    command
        .env("AETHER_BUILD_SEMAPHORE_DIR", &sem_dir)
        .env("AETHER_BUILD_SLOTS", "1")
        .env_remove("AETHER_BUILD_SEMAPHORE_HELD")
        .args(["verify", "--repo", path_arg(&repo.dir)]);

    let mut child = command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut reader = std::io::BufReader::new(child.stderr.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let capture = std::thread::spawn(move || {
        use std::io::BufRead;
        let mut text = String::new();
        loop {
            let start = text.len();
            if reader.read_line(&mut text).unwrap() == 0 { break; }
            if text[start..].contains("Esperando turno") { let _ = tx.send(()); }
        }
        text
    });
    let observed = rx.recv_timeout(Duration::from_secs(30));
    drop(guard);

    let output = child.wait_with_output().unwrap();
    let stderr = capture.join().unwrap();
    assert!(observed.is_ok(), "no contention observed: {stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stderr.contains(&format!("Esperando turno de compilación (ranura ocupada por PID {}, busy-agent)...", std::process::id())),
        "expected visible waiting message in stderr:\n{stderr}"
    );
    assert!(stderr.contains("Turno de compilación obtenido (ranura 0, espera "), "expected acquired message in stderr:\n{stderr}");
}

#[test]
fn verify_sets_aether_build_semaphore_held_for_child_steps() {
    let sandbox = Sandbox::new();
    let sem_dir = sandbox.path("sem-nested");
    // Run a nested `aether-worktrees verify` inside a step; without AETHER_BUILD_SEMAPHORE_HELD this would deadlock on 1 slot.
    let inner_repo = sandbox.init_repo("inner", "trunk");
    inner_repo.commit_file("a.txt", "1\n", "only commit");
    let check_lease = r#"
        const fs = require('node:fs');
        const path = require('node:path');
        const marker = JSON.parse(process.env.AETHER_BUILD_SEMAPHORE_HELD);
        const owner = JSON.parse(fs.readFileSync(path.join(process.env.AETHER_BUILD_SEMAPHORE_DIR, `slot-${marker.slot}.lock`)));
        if (marker.slot !== 0 || !marker.lease || marker.lease !== owner.lease) process.exit(1);
    "#;
    inner_repo.config(&serde_json::json!({"verify": {"full": [
        {"run": "git --version"}, {"run": ["node", "-e", check_lease]}
    ]}}).to_string());

    let bin = env!("CARGO_BIN_EXE_aether-worktrees").replace('\\', "/");
    let inner_path = path_arg(&inner_repo.dir).replace('\\', "/");
    let outer_repo = sandbox.init_repo("outer", "trunk");
    outer_repo.commit_file("b.txt", "1\n", "only commit");
    outer_repo.config(&format!(
        r#"{{ "verify": {{ "full": [ {{ "run": ["{bin}", "verify", "--repo", "{inner_path}"] }} ] }} }}"#
    ));

    let mut command = sandbox.tool();
    command
        .env("AETHER_BUILD_SEMAPHORE_DIR", &sem_dir)
        .env("AETHER_BUILD_SLOTS", "1")
        .env_remove("AETHER_BUILD_SEMAPHORE_HELD")
        .args(["verify", "--repo", path_arg(&outer_repo.dir)]);

    let run = common::run(&mut command);
    assert_eq!(run.code, 0, "nested verify should not deadlock:\nstdout:\n{}\nstderr:\n{}", run.stdout, run.stderr);
    assert!(!run.stderr.contains("Esperando turno"), "nested verify should reuse held slot:\n{}", run.stderr);
    assert!(!sem_dir.join("slot-0.lock").exists());
}

#[test]
fn build_command_runs_configured_steps_supports_list_and_treats_empty_steps_as_not_configured() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "build": {
            "steps": [
                { "run": "git --version" },
                { "run": "git rev-parse --show-prefix", "cwd": "sub/dir" }
            ],
            "env": { "CUSTOM_BUILD": "yes" }
        } }"#,
    );

    let list_text = sandbox.run(&["build", "--list", "--repo", path_arg(&repo.dir)]);
    assert_eq!(list_text.code, 0, "{}", list_text.stderr);
    assert!(list_text.stdout.contains("Compilación de "), "{}", list_text.stdout);
    assert!(list_text.stdout.contains("  1. git --version (en .)"), "{}", list_text.stdout);
    assert!(list_text.stdout.contains("No se ha ejecutado nada."), "{}", list_text.stdout);

    let list_json = sandbox.run(&["build", "--list", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(list_json.code, 0, "{}", list_json.stderr);
    let doc = list_json.json();
    assert_eq!(doc["level"], "build");
    assert_eq!(doc["source"], "config");
    assert_eq!(doc["listed"], true);
    assert_eq!(doc["steps"].as_array().unwrap().len(), 2);

    let run_text = sandbox.run(&["build", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run_text.code, 0, "{}", run_text.stderr);
    assert!(run_text.stdout.contains("Compilación de "), "{}", run_text.stdout);
    assert!(run_text.stdout.contains("Resumen:"), "{}", run_text.stdout);

    let run_json = sandbox.run(&["build", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(run_json.code, 0, "{}", run_json.stderr);
    let doc = run_json.json();
    assert_eq!(doc["level"], "build");
    assert_eq!(doc["source"], "config");
    assert_eq!(doc["result"], "passed");
    assert_eq!(doc["steps"][1]["outputTail"], "sub/dir/");

    // Empty "steps": [] means no build steps, never treated as a pass.
    repo.config(r#"{ "build": { "steps": [] } }"#);
    let empty_text = sandbox.run(&["build", "--repo", path_arg(&repo.dir)]);
    assert_eq!(empty_text.code, 1);
    assert!(empty_text.stdout.contains("no hay pasos de compilación configurados") || empty_text.stdout.contains("No hay pasos de compilación configurados"), "{}", empty_text.stdout);
    let empty_json = sandbox.run(&["build", "--json", "--repo", path_arg(&repo.dir)]);
    assert_eq!(empty_json.code, 1);
    assert_eq!(empty_json.json()["level"], "build");
    assert_eq!(empty_json.json()["source"], "none");
    assert_eq!(empty_json.json()["result"], "not-configured");
}

#[test]
fn failed_tests_are_extracted_into_json_summary_and_receipt() {
    let sandbox = Sandbox::new();
    let repo = repo_with_config(
        &sandbox,
        r#"{ "verify": { "full": [
            { "run": ["node", "-e", "console.log('test aether::tests::alpha ... FAILED\\n\\nfailures:\\n    aether::tests::alpha\\n    aether::tests::beta\\n\\ntest result: FAILED.'); process.exit(1);"] }
        ] } }"#,
    );

    let run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(run.code, 1);
    let doc = run.json();
    assert_eq!(doc["result"], "failed");
    assert_eq!(
        doc["steps"][0]["failedTests"],
        serde_json::json!(["aether::tests::alpha", "aether::tests::beta"]),
        "{doc}"
    );

    let text = verify(&sandbox, &repo, &[]);
    assert_eq!(text.code, 1);
    assert!(
        text.stdout.contains("Tests fallidos: aether::tests::alpha, aether::tests::beta"),
        "{}",
        text.stdout
    );

    let receipt = aether_worktrees::verify::read_receipt(&repo.dir).expect("verify receipt should be written");
    assert_eq!(receipt.level, "full");
    assert!(!receipt.passed);
    assert!(receipt.dirty, "uncommitted .aether/project.json makes the test repo dirty");
    assert_eq!(receipt.failed_tests, vec!["aether::tests::alpha", "aether::tests::beta"]);
    assert_eq!(receipt.commit.len(), 40);

    // Once committed, a clean run records dirty = false.
    repo.git(&["add", ".aether/project.json"]);
    repo.git(&["commit", "-m", "add verify config"]);
    let clean_run = verify(&sandbox, &repo, &["--json"]);
    assert_eq!(clean_run.code, 1);
    let clean_receipt = aether_worktrees::verify::read_receipt(&repo.dir).expect("clean receipt");
    assert!(!receipt.complete_run);
    assert!(clean_receipt.complete_run);
    assert!(!clean_receipt.dirty);
    assert!(!clean_receipt.passed);
    assert_eq!(clean_receipt.failed_tests, vec!["aether::tests::alpha", "aether::tests::beta"]);
}
