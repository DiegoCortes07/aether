use super::*;
use crate::aether::dispatch::diff::MissionDiff;
use crate::aether::dispatch::tools::{MissionRequest, Motive};
use crate::aether::dispatch::worktree::Plan;

#[test]
fn missing_mission_is_unobserved_and_does_not_claim_a_winner() {
    let [a, b] = [unobserved_candidate(), unobserved_candidate()];
    assert_eq!(
        verdict_for([a.1, b.1]).contains("No hay evidencia suficiente"),
        true
    );
    assert!(a.0["evidence"].as_str().unwrap().contains("no observada"));
}

#[test]
fn actual_file_diff_is_reduced_to_a_bounded_side_by_side_patch() {
    let repo = TestRepo::new();
    let plan = repo.plan();
    std::fs::write(plan.path.join("README.md"), "# project\n").unwrap();
    let diff = MissionDiff {
        uncommitted: vec![("README.md".into(), "M".into())],
        ..Default::default()
    };
    let patch = patch_for(&plan, &diff);
    assert!(
        patch.contains("-# proj") && patch.contains("+# project"),
        "{patch}"
    );
    assert!(
        patch.chars().count() <= PATCH_CHARS,
        "patch exceeded bound: {}",
        patch.chars().count()
    );
}

#[test]
fn verification_requires_a_fresh_clean_receipt_for_the_current_head() {
    let repo = TestRepo::new();
    let plan = repo.plan();
    let mission = mission(plan.clone());
    let changes = MissionDiff {
        head: Some(plan.commit_base.clone()),
        committed: vec![change("README.md")],
        ..Default::default()
    };
    repo.receipt(&plan.commit_base, "full", true, false, true);
    assert_eq!(
        mission_facts_with_changes(&mission, Some(&changes), None).verification,
        "full_passed"
    );
    repo.receipt(&plan.commit_base, "full", true, true, true);
    assert_eq!(
        mission_facts_with_changes(&mission, Some(&changes), None).verification,
        "unobserved",
        "dirty receipts cannot support a pass"
    );
    repo.receipt(
        "0123456789abcdef0123456789abcdef01234567",
        "full",
        true,
        false,
        true,
    );
    assert_eq!(
        mission_facts_with_changes(&mission, Some(&changes), None).verification,
        "unobserved",
        "stale receipts cannot support a pass"
    );
    repo.receipt(&plan.commit_base, "quick", true, false, true);
    assert_eq!(
        mission_facts_with_changes(&mission, Some(&changes), None).verification,
        "quick_only",
        "quick verification is not a full pass"
    );
    repo.receipt(&plan.commit_base, "full", false, false, true);
    let failed = mission_facts_with_changes(&mission, Some(&changes), None);
    assert_eq!(failed.verification, "failed");
    assert!(
        failed.full_failure,
        "only a current complete full failure can inform a relative preference"
    );
}

fn change(path: &str) -> crate::verify::integrity::Change {
    crate::verify::integrity::Change {
        path: path.into(),
        kind: crate::verify::integrity::Kind::Modified,
    }
}

fn mission(plan: Plan) -> Mission {
    Mission {
        request: MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No,
            id: "abc123".into(),
            plan,
            program: "codex".into(),
            label: "Codex".into(),
            reason: "test".into(),
            task: "test".into(),
            note: None,
            launch: Default::default(),
            recommended: None,
            in_words: false,
            motive: Some(Motive {
                objective: "test".into(),
                why: "fixture".into(),
            }),
            shared_images: Vec::new(),
        },
        hosted: String::new(),
        started_ms: 1,
        settled: Some("done".into()),
        failed: None,
        merged: None,
        discarded: false,
        settled_ms: Some(2),
        ready: None,
    }
}

// Use the dispatch fixtures so Git context and cleanup are identical to ordinary mission tests.
struct TestRepo(crate::aether::dispatch::worktree_tests::TempRepo);
impl TestRepo {
    fn new() -> Self {
        Self(crate::aether::dispatch::worktree_tests::temp_repo())
    }
    fn plan(&self) -> Plan {
        let root = &self.0.repo;
        Plan {
            repo: root.clone(),
            path: root.clone(),
            branch: "fixture".into(),
            slug: "fixture".into(),
            commit_base: crate::aether::dispatch::worktree_tests::git(root, &["rev-parse", "HEAD"]),
            source_branch: Some("main".into()),
            folder_reason: None,
        }
    }
    fn receipt(&self, commit: &str, level: &str, passed: bool, dirty: bool, complete: bool) {
        let json = serde_json::json!({ "commit": commit, "dirty": dirty, "level": level, "passed": passed, "completeRun": complete, "failedTests": [] });
        std::fs::write(
            self.0.repo.join(".git/aether-last-verify.json"),
            json.to_string(),
        )
        .unwrap();
    }
}
