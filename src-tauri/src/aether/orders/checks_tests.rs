//! The child that checks an order on this PC, over real repositories, and what is understood of what the cloud says.
use super::*;
use crate::aether::dispatch::worktree_tests::{git as in_repo, temp_repo, TempRepo};
use std::time::{Duration, Instant};

/// The child of these tests is this same program, in this very test.
#[test]
fn the_child_that_checks() {
    if std::env::var_os("AETHER_TEST_ORDER_CHECK").is_some() { std::process::exit(entry()); }
    assert_eq!(dispatch(&["--other".into()]), None);
    assert_eq!(dispatch(&[FLAG.into(), "unexpected".into()]), Some(2));
}

/// A step that is a line of shell on every system: Git brings its own.
fn shell(script: &str) -> serde_json::Value { serde_json::json!({ "run": ["git", "-c", format!("alias.w=!{script}"), "w"] }) }

fn ask(repo: &TempRepo, recipe: serde_json::Value, build: bool) -> Ask {
    Ask { owner: std::process::id(), tree: repo.repo.clone(), commit: in_repo(&repo.repo, &["rev-parse", "HEAD"]), recipe: recipe.to_string(), build }
}

fn ends(seen: &Mutex<Seen>) -> Verdict {
    let started = Instant::now();
    loop {
        if let Some(Answer::Here(verdict)) = locked(seen).ended.take() { return verdict; }
        assert!(started.elapsed() < Duration::from_secs(60), "it never ends: {}", locked(seen).note);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn checked(ask: &Ask) -> Verdict {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let _inside = Inside::start(ask, seen.clone()).unwrap();
    ends(&seen)
}

fn names(verdict: &Verdict) -> Vec<&str> {
    let Verdict::Passed(checks) = verdict else { panic!("{verdict:?}") };
    checks.iter().map(|check| check.name.as_str()).collect()
}

#[test]
fn what_the_project_says_runs_in_the_child_and_the_build_only_when_asked() {
    let repo = temp_repo();
    let recipe = serde_json::json!({
        "verify": { "quick": [shell("echo quick >> .git/ran")], "full": [shell("echo full >> .git/ran"), { "run": "git --version" }] },
        "build": { "steps": [shell("echo build >> .git/ran")] },
    });
    let ran = || std::fs::read_to_string(repo.repo.join(".git/ran")).unwrap().split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(names(&checked(&ask(&repo, recipe.clone(), false))).len(), 2);
    assert_eq!(ran(), ["full"]);
    let all = checked(&ask(&repo, recipe, true));
    assert_eq!((names(&all).len(), names(&all)[1]), (3, "`git --version`"));
    assert_eq!(ran(), ["full", "full", "build"]);
    // Without a full list, the quick one is what has to pass.
    let quick = serde_json::json!({ "verify": { "quick": [{ "run": "git --version" }], "full": [] } });
    assert_eq!(names(&checked(&ask(&repo, quick, false))), ["`git --version`"]);
}

#[test]
fn what_fails_says_which_check_and_what_it_wrote() {
    let repo = temp_repo();
    let recipe = serde_json::json!({ "verify": { "full": [{ "run": "git --version" }, shell("echo 'test login::entra ... FAILED'; exit 7"), shell("echo never > .git/ran")] } });
    let Verdict::Failed { check, output } = checked(&ask(&repo, recipe, false)) else { panic!("it fails") };
    assert!(check.contains("login::entra"), "{check}");
    assert!(output.starts_with("Salió con el código 7.") && output.contains("test login::entra ... FAILED"), "{output}");
    assert!(!repo.repo.join(".git/ran").exists(), "nothing runs after it");
}

#[test]
fn what_is_not_the_fault_of_the_code_is_told_apart() {
    let repo = temp_repo();
    let full = |steps: Vec<serde_json::Value>| serde_json::json!({ "verify": { "full": steps } });
    let missing = checked(&ask(&repo, full(vec![serde_json::json!({ "run": "aether-no-such-program --all" })]), false));
    assert!(matches!(&missing, Verdict::Broken(why) if why.contains("aether-no-such-program")), "{missing:?}");
    let badly_written = checked(&ask(&repo, serde_json::json!({ "verfy": {} }), false));
    assert!(matches!(&badly_written, Verdict::Broken(why) if why.starts_with(CONFIG_FILE) && why.contains("verfy")), "{badly_written:?}");
    assert_eq!(checked(&Ask { recipe: String::new(), ..ask(&repo, serde_json::Value::Null, true) }), Verdict::Nothing, "nothing says how this project is checked");
    let moved = checked(&ask(&repo, full(vec![shell("git commit -q --allow-empty -m other")]), false));
    assert_eq!(moved, Verdict::Moved, "what passed is not what is there now");
    assert_eq!(checked(&Ask { commit: in_repo(&repo.repo, &["rev-parse", "HEAD~1"]), ..ask(&repo, full(vec![shell("echo never > .git/ran")]), false) }), Verdict::Moved);
    // Somebody else's question is not answered.
    assert_eq!(checked(&Ask { owner: 1, ..ask(&repo, full(vec![shell("echo never > .git/ran")]), false) }), Verdict::Gone);
    assert!(!repo.repo.join(".git/ran").exists());
}

#[test]
fn what_it_started_ends_with_whoever_wanted_it() {
    let repo = temp_repo();
    let recipe = serde_json::json!({ "verify": { "full": [shell("echo on > .git/started; sleep 2; echo late > .git/late")] } });
    let seen = Arc::new(Mutex::new(Seen::default()));
    let inside = Inside::start(&ask(&repo, recipe, false), seen.clone()).unwrap();
    let waiting = Instant::now();
    while !repo.repo.join(".git/started").exists() {
        assert!(waiting.elapsed() < Duration::from_secs(60), "{}", locked(&seen).note);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(locked(&seen).note.starts_with("git -c"), "it says what runs: {}", locked(&seen).note);
    drop(inside);
    assert_eq!(ends(&seen), Verdict::Gone);
    std::thread::sleep(Duration::from_millis(2_500));
    assert!(!repo.repo.join(".git/late").exists());
}

#[test]
fn a_folder_that_was_just_made_gets_its_packages_before_its_checks() {
    let repo = temp_repo();
    let (npm, cargo) = (Step::new(&["npm", "test"], ""), Step::new(&["cargo", "test"], ""));
    let config = |steps: &[Step]| ProjectConfig { verify: config::VerifyConfig { full: Some(steps.to_vec()), ..Default::default() }, ..Default::default() };
    let steps = |steps: &[Step]| plans(&repo.repo, &config(steps), false).iter().flat_map(|plan| plan.steps.iter().map(Step::command_line)).collect::<Vec<_>>();
    assert_eq!(steps(&[npm.clone()]), ["npm test"], "nothing says what to bring");
    for (lock, brings) in [("package-lock.json", "npm ci"), ("bun.lock", "bun install --frozen-lockfile"), ("yarn.lock", "yarn install --frozen-lockfile"), ("pnpm-lock.yaml", "pnpm install --frozen-lockfile")] {
        std::fs::write(repo.repo.join(lock), "").unwrap();
        assert_eq!(steps(&[cargo.clone(), npm.clone(), npm.clone()]), [brings, "cargo test", "npm test", "npm test"]);
        assert_eq!(steps(&[cargo.clone()]), ["cargo test"]);
        // A package of a workspace uses what its root brings.
        assert_eq!(steps(&[Step::new(&["npm", "test"], "web")]), [brings, "npm test"]);
        std::fs::remove_file(repo.repo.join(lock)).unwrap();
    }
    std::fs::write(repo.repo.join("package-lock.json"), "").unwrap();
    std::fs::create_dir(repo.repo.join("node_modules")).unwrap();
    assert_eq!(steps(&[npm]), ["npm test"]);
    assert!(brings(&Step::new(&["npm", "ci"], "web")) && !brings(&cargo), "bringing them is not one of its checks");
}

fn followed() -> Going { Going { seen: Arc::default(), _line: Line::Cloud(Arc::default()), rests: 0, until_ms: 0, last: None } }

#[test]
fn what_the_cloud_says_is_for_the_agents_for_the_user_or_for_another_try() {
    let says = |ended: Ended, only_cloud: bool| followed().cloud(ended, 0, only_cloud);
    let passed = Ended::Passed { commit: "abc".into(), checks: vec!["pruebas del proyecto"], files: vec![(PathBuf::from("app.exe"), "f00".into())] };
    let Ok(Checking::Passed(report)) = says(passed, false) else { panic!("it passed") };
    assert_eq!((report.commit.as_str(), report.checks[0].name.as_str(), report.files[0].path.as_str()), ("abc", "pruebas del proyecto", "app.exe"));
    assert!(matches!(says(Ended::Failed { check: "x".into(), output: "y".into() }, false), Ok(Checking::Failed { .. })));
    assert!(matches!(says(Ended::Cancelled, false), Ok(Checking::Stopped)));
    assert!(matches!(says(Ended::Moved, false), Ok(Checking::Lost { fault: false })));
    assert!(matches!(says(Ended::Broken("sin disco".into()), false), Err(Snag::Trouble { problem: Problem::Cloud, .. })));
    // Where only the cloud may run it, this PC is not offered.
    assert!(matches!(says(Ended::Nowhere("no tiene scripts/verify.mjs".into()), false), Ok(Checking::Elsewhere { other: true, .. })));
    assert!(matches!(says(Ended::Nowhere("no tiene scripts/verify.mjs".into()), true), Ok(Checking::Elsewhere { other: false, .. })));
}

#[test]
fn the_cloud_is_left_alone_a_little_longer_each_time_and_then_the_user_hears_of_it() {
    let mut going = followed();
    let mut now = 1_000;
    for (at, rest) in [30_000, 60_000, 120_000, 300_000, 300_000].into_iter().enumerate() {
        let snag = going.cloud(Ended::Silent("no responde".into()), now, false).unwrap_err();
        assert!(if at < QUIET_RESTS { matches!(snag, Snag::Busy(_)) } else { matches!(snag, Snag::Yours(_)) }, "{at}: {snag:?}");
        assert_eq!((going.until_ms, going.last.as_ref()), (now + rest, Some(&snag)), "{at}");
        now = going.until_ms;
    }
    assert!(matches!(followed().cloud(Ended::Busy("otra entrega".into()), 0, false), Err(Snag::Busy(_))));
    assert!(matches!(followed().cloud(Ended::Yours("inicia sesión en Google".into()), 0, false), Err(Snag::Yours(_))), "only they can do it: it is told at once");
}


#[test]
fn a_check_cut_by_its_time_limit_does_not_say_that_the_code_is_wrong() {
    let repo = temp_repo();
    let recipe = serde_json::json!({ "verify": { "full": [shell("sleep 5")], "timeoutSecs": 1 } });
    let cut = checked(&ask(&repo, recipe, false));
    assert!(matches!(cut, Verdict::Slow { .. }), "{cut:?}");
}
