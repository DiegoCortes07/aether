use super::mission_review::{failure_report, prompt_for, render_report, same_repo, ReviewInput};
use std::path::Path;

#[test]
fn reviewer_prefers_a_concrete_alternative_to_the_author_or_an_unknown_default() {
    let chosen = ["default", "Author-Model", "other-model"].into_iter()
        .find(|model| super::mission_review::distinct_model(model, "author-model"));
    assert_eq!(chosen, Some("other-model"));
}

#[test]
fn review_prompt_masks_secrets_and_carries_recorded_acceptance_and_exact_revision() {
    let input = ReviewInput {
        mission: "mission-1".into(),
        author: "Claude Code (author-model)".into(),
        base: "1234567".into(),
        tip: "7654321".into(),
        acceptance: "Acceptance: do not print token=supersecretvalue".into(),
        diff: "+++ b/src/lib.rs\n+let token = supersecretvalue;".into(),
        truncated: false,
    };

    let prompt = prompt_for(&input);

    assert!(prompt.contains("Acceptance:"), "the reviewer needs the recorded criterion");
    assert!(prompt.contains("1234567") && prompt.contains("7654321"), "the review is bound to the exact source range");
    assert!(prompt.contains("[REDACTED]") || prompt.contains("[redacted]"), "masked evidence should remain visibly masked");
    assert!(!prompt.contains("supersecretvalue"), "raw secrets must never reach a reviewer prompt");
}

#[test]
fn truncated_review_input_discloses_omitted_patch_and_is_not_presented_as_complete() {
    let input = ReviewInput {
        mission: "mission-1".into(),
        author: "Claude Code (author-model)".into(),
        base: "1234567".into(),
        tip: "7654321".into(),
        acceptance: "Acceptance: preserve behavior".into(),
        diff: "partial diff".into(),
        truncated: true,
    };

    assert!(prompt_for(&input).contains("truncated"));
}

#[test]
fn unavailable_review_is_explicit_and_does_not_claim_success() {
    let report = failure_report("review provider unavailable");

    assert!(report.contains("review provider unavailable"));
    assert!(!report.to_ascii_lowercase().contains("passed"));
    assert!(!report.to_ascii_lowercase().contains("approved"));
}

#[test]
fn report_masks_output_and_names_truncation_without_implying_approval() {
    let input = ReviewInput {
        mission: "mission-1".into(),
        author: "author-model".into(),
        base: "1234567".into(),
        tip: "7654321".into(),
        acceptance: "preserve behavior".into(),
        diff: "small patch".into(),
        truncated: false,
    };
    let report = render_report("agy", "counting", &input, &format!("token=supersecretvalue {}", "x".repeat(2_500)));

    assert!(!report.contains("supersecretvalue"));
    assert!(report.contains("resultado informativo, no es aprobación"));
    assert!(report.contains("respuesta del revisor truncada"));
}

#[test]
fn canonical_repository_matching_uses_the_same_existing_worktree_root() {
    let root = std::env::current_dir().unwrap();
    assert!(same_repo(&root, &root));
    #[cfg(windows)]
    assert!(same_repo(&root, Path::new(&root.to_string_lossy().to_ascii_lowercase())));
}
