//! The library surface another crate builds on: the same rules, without the command line.
mod common;

use aether_worktrees::{
    base::{Base, BaseSource},
    config,
    detect,
    integrate::{self, Action, Outcome, Progress, Request, VerifyChoice},
    status::{self, State},
    verify,
};
use common::Sandbox;

fn trunk() -> Base {
    Base { branch: "trunk".to_owned(), source: BaseSource::Flag }
}

#[test]
fn of_branch_returns_the_facts_of_one_branch() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    let feature = repo.add_worktree("feature", "trunk");
    repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    common::write_file(&feature.join("scratch.txt"), "not committed\n");
    repo.git(&["branch", "loose", "trunk"]);
    let before = repo.snapshot(&[repo.dir.as_path(), feature.as_path()]);

    // The answer is the same from any checkout of the repository.
    for checkout in [&repo.dir, &feature] {
        let facts = status::of_branch(checkout, &trunk(), "feature").unwrap().expect("facts for feature");
        assert_eq!(facts.branch.as_deref(), Some("feature"));
        assert_eq!((facts.state, facts.ahead, facts.behind), (State::Ahead, 1, 0));
        assert_eq!(facts.uncommitted, Some(1));
        assert!(facts.dirty() && !facts.main_worktree && facts.operation.is_none());
        assert!(common::same_path(facts.worktree.as_ref().unwrap().to_str().unwrap(), &feature));
        assert_eq!(facts.head.as_deref(), Some(repo.git(&["rev-parse", "feature"]).as_str()));
    }

    let base = status::of_branch(&repo.dir, &trunk(), "trunk").unwrap().expect("facts for the base");
    assert_eq!(base.state, State::Base);
    assert!(base.main_worktree);

    let loose = status::of_branch(&repo.dir, &trunk(), "loose").unwrap().expect("facts for loose");
    assert_eq!((loose.state, loose.worktree, loose.uncommitted), (State::Merged, None, None));

    assert_eq!(status::of_branch(&repo.dir, &trunk(), "no-such-branch").unwrap(), None);
    // A name that is only the beginning of another branch's name is not that branch.
    assert_eq!(status::of_branch(&repo.dir, &trunk(), "feat").unwrap(), None);
    assert_eq!(before, repo.snapshot(&[repo.dir.as_path(), feature.as_path()]));
}

#[test]
fn plan_and_apply_can_be_driven_without_the_command_line() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    let feature = repo.add_worktree("feature", "trunk");
    repo.commit_file_in(&feature, "f.txt", "f\n", "feature");
    let before = repo.snapshot(&[repo.dir.as_path(), feature.as_path()]);

    let request = Request { base: Some("trunk".to_owned()), verify: VerifyChoice::None, ..Request::default() };
    let plan = integrate::plan(&repo.dir, &request).unwrap();
    assert_eq!(plan.base.branch, "trunk");
    assert!(plan.blockers.is_empty());
    let actions: Vec<(Option<&str>, Action)> = plan.entries.iter().map(|entry| (entry.branch.as_deref(), entry.action)).collect();
    assert_eq!(actions, [(Some("feature"), Action::Integrate), (Some("trunk"), Action::Skip)]);
    // A caller can show the plan and ask for confirmation: nothing has happened yet.
    assert_eq!(before, repo.snapshot(&[repo.dir.as_path(), feature.as_path()]));

    let mut finished = Vec::new();
    let report = integrate::apply(&plan, &mut |progress| {
        if let Progress::EntryFinished(result) = progress {
            finished.push((result.entry.branch.clone(), result.outcome));
        }
    });
    assert!(report.completed());
    assert_eq!(finished, [(Some("feature".to_owned()), Outcome::Integrated), (Some("trunk".to_owned()), Outcome::Skipped)]);
    assert!(repo.dir.join("f.txt").is_file());
    assert!(!repo.has_branch("feature") && !feature.exists());
}

/// A plan is a snapshot: whatever changed between showing it and applying it is read again.
#[test]
fn apply_reads_the_facts_again_instead_of_trusting_an_old_plan() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    let done = repo.add_worktree("done", "trunk");
    let feature = repo.add_worktree("feature", "trunk");
    repo.commit_dated(&feature, "f.txt", "f\n", "feature", "2024-01-01T12:00:00Z");
    let later = repo.add_worktree("later", "trunk");
    repo.commit_dated(&later, "l.txt", "l\n", "later", "2024-06-01T12:00:00Z");

    let request = Request { base: Some("trunk".to_owned()), verify: VerifyChoice::None, ..Request::default() };
    let plan = integrate::plan(&repo.dir, &request).unwrap();
    let actions: Vec<(Option<&str>, Action)> = plan.entries.iter().map(|entry| (entry.branch.as_deref(), entry.action)).collect();
    assert_eq!(actions[..3], [(Some("done"), Action::Cleanup), (Some("feature"), Action::Integrate), (Some("later"), Action::Integrate)]);

    // After the plan: the merged branch gains a commit, and the first branch gets an edit.
    repo.commit_file_in(&done, "new.txt", "n\n", "work after the plan");
    common::write_file(&feature.join("f.txt"), "edited after the plan\n");
    let (base_before, done_tip, feature_tip, later_tip) =
        (repo.git(&["rev-parse", "trunk"]), repo.git(&["rev-parse", "done"]), repo.git(&["rev-parse", "feature"]), repo.git(&["rev-parse", "later"]));

    let report = integrate::apply(&plan, &mut |_| {});
    assert!(!report.completed());
    let outcomes: Vec<Outcome> = report.results.iter().map(|result| result.outcome).collect();
    // No longer merged: not removed. No longer clean: not integrated, and the run stops there.
    assert_eq!(outcomes[..3], [Outcome::Skipped, Outcome::Failed, Outcome::NotAttempted]);
    assert!(report.results[0].detail.contains("ya no está mergeada"), "{}", report.results[0].detail);
    assert!(report.results[1].detail.contains("cambios sin commitear"), "{}", report.results[1].detail);

    assert_eq!(repo.git(&["rev-parse", "trunk"]), base_before);
    assert_eq!(repo.git(&["rev-parse", "done"]), done_tip);
    assert_eq!(repo.git(&["rev-parse", "feature"]), feature_tip);
    assert_eq!(repo.git(&["rev-parse", "later"]), later_tip);
    assert!(done.is_dir() && feature.is_dir() && later.is_dir());
    assert_eq!(std::fs::read_to_string(feature.join("f.txt")).unwrap(), "edited after the plan\n");
}

#[test]
fn apply_refuses_a_plan_whose_base_worktree_changed_since() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("a.txt", "1\n", "first");
    let feature = repo.add_worktree("feature", "trunk");
    repo.commit_file_in(&feature, "f.txt", "f\n", "feature");

    let request = Request { base: Some("trunk".to_owned()), verify: VerifyChoice::None, ..Request::default() };
    let plan = integrate::plan(&repo.dir, &request).unwrap();
    assert!(plan.blockers.is_empty());
    common::write_file(&repo.dir.join("a.txt"), "edited after the plan\n");
    let before = repo.snapshot(&[repo.dir.as_path(), feature.as_path()]);

    let report = integrate::apply(&plan, &mut |_| {});
    assert!(!report.completed());
    assert_eq!(report.refused.len(), 1);
    assert_eq!(report.results[0].outcome, Outcome::NotAttempted);
    assert_eq!(before, repo.snapshot(&[repo.dir.as_path(), feature.as_path()]));
}

#[test]
fn build_plan_and_run_work_through_the_library_api() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init_repo("repo", "trunk");
    repo.commit_file("Cargo.toml", "[package]\nname = \"demo\"\n", "first");

    let detected = detect::detect(&repo.dir);
    assert_eq!(detected.build.len(), 1);
    assert_eq!(detected.build[0].argv, vec!["cargo", "build"]);

    let cfg = config::load(&repo.dir).unwrap();
    let detected_plan = verify::plan(&repo.dir, &cfg, verify::Level::Build);
    assert_eq!(detected_plan.level, verify::Level::Build);
    assert_eq!(detected_plan.source, verify::PlanSource::Detected);
    assert_eq!(detected_plan.steps, detected.build);

    repo.config(r#"{ "build": { "steps": [ { "run": "git --version" } ], "timeoutSecs": 60, "cache": false } }"#);
    let cfg = config::load(&repo.dir).unwrap();
    assert_eq!(cfg.build.timeout_secs, Some(60));
    assert_eq!(cfg.build.cache, Some(false));
    let plan = verify::plan(&repo.dir, &cfg, verify::Level::Build);
    assert_eq!(plan.source, verify::PlanSource::Config);
    assert_eq!(plan.timeout.as_secs(), 60);
    assert!(!plan.cache);

    let report = verify::run(&repo.dir, &plan, &mut |_| {});
    assert_eq!(report.level, verify::Level::Build);
    assert_eq!(report.outcome(), verify::Outcome::Passed);
}
