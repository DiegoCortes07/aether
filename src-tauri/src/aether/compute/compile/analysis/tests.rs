use super::*;
use crate::aether::compute::evidence::{FailureEvidence, FailureKind};
use serde_json::json;

fn failures(names: &[&str]) -> ValidatedEvidence {
    ValidatedEvidence {
        platform: Platform::WindowsX64, run: "abc".into(), attempt:"1".into(),commit:"a".repeat(40),
        suite:CheckStatus::Failed, build:CheckStatus::Passed, dependencies:CheckStatus::Passed,
        outputs:vec![],missing_outputs:vec![], all_outputs_present:false,
        failed_tests:Some(names.iter().map(|s| s.to_string()).collect()), failed_tests_complete:true,
        failures:vec![FailureEvidence{step:"full_suite".into(),kind:FailureKind::Test,exit_code:Some(1)}],
        versions:json!({"image":"win25","image_version":"20261227.1","node":"v24","npm":"11","rustc":"1.93","cargo":"1.93"}),
        step_times_ms:json!({}), resource_samples:Default::default(), destination:None,
    }
}

fn passed() -> ValidatedEvidence {
    let mut evidence = failures(&[]);
    evidence.suite = CheckStatus::Passed;
    evidence.failures.clear();
    evidence.build = CheckStatus::Passed;
    evidence.all_outputs_present = true;
    evidence
}

#[test]
fn only_new_failures_in_the_same_observed_environment_can_be_sent_to_the_author() {
    let candidate = failures(&["old", "new::case", "new::case"]);
    let base = failures(&["old"]);
    let result = difference(&candidate,&base).unwrap();
    assert_eq!(result.new, ["new::case"]);
    assert_eq!(result.previous, ["old"]);
    let handoff = result.message();
    assert!(handoff.contains("new::case") && !handoff.contains("old") && handoff.contains("No se ha repetido"));
    let mut missing = base.clone();
    missing.versions["image_version"] = json!(null);
    assert!(difference(&candidate,&missing).is_none());
    assert!(difference(&missing,&missing).is_none());
    missing = base.clone();
    missing.platform = Platform::LinuxX64;
    assert!(difference(&candidate,&missing).is_none());
    missing = base.clone();
    missing.failed_tests_complete = false;
    assert!(difference(&candidate,&missing).is_none());
    let mut full_disk = candidate.clone();
    full_disk.failures[0].kind = FailureKind::Infrastructure;
    assert!(difference(&full_disk,&base).is_none());
    assert!(difference(&candidate,&full_disk).is_none());
    let mut unknown = candidate.clone();
    unknown.failures[0].exit_code = None;
    assert!(difference(&unknown, &base).is_none());
    unknown.failures.clear();
    assert!(difference(&unknown, &base).is_none());
    assert!(difference(&base,&base).unwrap().message().is_empty());
}

#[test]
fn passed_flaky_requires_a_complete_test_failure_then_a_clean_pass_in_the_same_environment() {
    let previous = failures(&["crate::intermittent", "crate::intermittent"]);
    let current = passed();
    assert_eq!(repeated_failure(&previous, &current), Some(vec!["crate::intermittent".into()]));

    let mut uncertain = previous.clone();
    uncertain.failed_tests_complete = false;
    assert_eq!(repeated_failure(&uncertain, &current), None);
    let mut infrastructure = previous.clone();
    infrastructure.failures[0].kind = FailureKind::Infrastructure;
    assert_eq!(repeated_failure(&infrastructure, &current), None);
    let mut different_runner = current.clone();
    different_runner.versions["image_version"] = json!("different");
    assert_eq!(repeated_failure(&previous, &different_runner), None);
    let mut different_platform = current.clone();
    different_platform.platform = Platform::LinuxX64;
    assert_eq!(repeated_failure(&previous, &different_platform), None);
    assert_eq!(repeated_failure(&previous, &previous), None);
    assert_eq!(repeated_failure(&failures(&[]), &current), None);
}

#[test]
fn author_feedback_is_bounded_and_contains_only_safe_new_test_names() {
    let sha = "a1".repeat(20);
    let rendered = feedback_line(&sha, "project-123", Platform::WindowsX64, &["crate::new_case".into()]).unwrap();
    assert!(rendered.contains(&sha[..12]) && !rendered.contains(&sha) && rendered.contains("project-123") && rendered.contains("windows-x64"));
    assert!(rendered.contains("crate::new_case") && !rendered.contains("crate::old_case"));
    assert_eq!(feedback_line(&sha, "project-123", Platform::WindowsX64, &[]), None);
    assert_eq!(feedback_line(&sha, "project-123", Platform::WindowsX64, &["test; rm -rf".into()]), None);
    assert_eq!(feedback_line(&sha, "project-123", Platform::WindowsX64, &["x".repeat(161)]), None);
}

#[test]
fn failure_guidance_marks_comparison_only_when_a_base_was_compared() {
    let difference = Difference { previous: vec!["old::case".into()], new: vec!["new::case".into()] };
    let sha = "a".repeat(40);
    let base = "b".repeat(40);
    let compared = failure_guidance(&failures(&["new::case"]), &sha, Some(&base), Some(&difference));
    assert!(compared.contains("comprobando si ya fallaba") && compared.contains("old::case") && compared.contains("new::case"));
    assert!(compared.contains("nunca automática") && compared.contains("/compilar full "));

    let missing = failure_guidance(&failures(&["new::case"]), &sha, Some(&base), None);
    assert!(!missing.contains("comprobando si ya fallaba"));
    assert!(missing.contains("Vista previa manual") && missing.contains("/compilar full "));

    let mut incomplete = failures(&["redacted"]);
    incomplete.failed_tests_complete = false;
    let unknown = failure_guidance(&incomplete, &sha, Some(&base), None);
    assert!(unknown.contains("sin diagnóstico completo"));
    assert!(!unknown.contains("/compilar full") && !unknown.contains("base"));
    assert!(!unknown.contains("redacted"));
}

#[test]
fn a_newer_retry_supersedes_old_feedback_even_when_its_result_is_unknown() {
    let failed = sample_retry("old", 100, "failed");
    for result in ["passed", "failed", "incomplete", "running", "unknown"] {
        let newer = RetryIdentity { result, ..sample_retry("new", 101, result) };
        assert!(retry_supersedes(&failed, &newer), "newer {result} must stop stale author feedback");
    }
    assert!(!retry_supersedes(&failed, &sample_retry("older", 99, "passed")));
}

#[test]
fn supersession_is_project_destination_commit_recipe_and_workflow_scoped() {
    let old = sample_retry("old", 100, "failed");
    let mut other = sample_retry("new", 101, "passed");
    other.project = "another-project".into();
    assert!(!retry_supersedes(&old, &other));
    other = sample_retry("new", 101, "passed");
    other.destination = "other".into();
    assert!(!retry_supersedes(&old, &other));
    other = sample_retry("new", 101, "passed");
    other.sha = "b".repeat(40);
    assert!(!retry_supersedes(&old, &other));
    other = sample_retry("new", 101, "passed");
    other.recipe = "release".into();
    assert!(!retry_supersedes(&old, &other));
    other = sample_retry("new", 101, "passed");
    other.route = Some("org/app:topic:main:control".into());
    assert!(!retry_supersedes(&old, &other));
    other = sample_retry("new", 101, "passed");
    other.workflow = Some("different-workflow".into());
    assert!(!retry_supersedes(&old, &other));
}

#[test]
fn missing_route_or_equal_timestamps_are_ambiguous_and_suppress_feedback() {
    let old = sample_retry("old", 100, "failed");
    let mut maybe = sample_retry("new", 101, "passed");
    maybe.workflow = None;
    assert!(retry_supersedes(&old, &maybe));
    maybe = sample_retry("new", 100, "running");
    assert!(retry_supersedes(&old, &maybe));
}

fn sample_retry(id: &str, created_ms: u64, result: &'static str) -> RetryIdentity {
    RetryIdentity {
        id: id.into(),
        project: "project-a".into(),
        destination: "github".into(),
        sha: "a".repeat(40),
        recipe: "full".into(),
        workflow: Some("workflow-v1".into()),
        route: Some("org/app:main:control".into()),
        created_ms,
        result,
    }
}

#[test]
fn linux_maximum_is_an_output_property_not_part_of_the_build_environment() {
    let mut earlier = failures(&["lib::flaky"]);
    let mut next = passed();
    earlier.platform = Platform::LinuxX64;
    next.platform = Platform::LinuxX64;
    next.versions["glibc_max"] = json!("2.35");
    assert_eq!(repeated_failure(&earlier, &next), Some(vec!["lib::flaky".into()]));
    assert_eq!(difference(&earlier, &next).unwrap().new, ["lib::flaky"]);
    earlier.versions["rustc"] = json!("1.92");
    assert!(repeated_failure(&earlier, &next).is_none());
    assert!(difference(&earlier, &next).is_none());
}

#[test]
fn comparison_and_clean_reruns_do_not_mix_unscoped_and_crate_scoped_evidence() {
    let legacy = failures(&["same"]);
    let mut case = failures(&["src_tauri::same", "aether_run::same"]);
    case.versions["test_scope"] = json!("crate-v1");
    assert!(difference(&case, &legacy).is_none());
    assert!(repeated_failure(&case, &passed()).is_none());
    let mut base = failures(&["aether_run::same"]);
    base.versions["test_scope"] = json!("crate-v1");
    let delta = difference(&case, &base).unwrap();
    assert_eq!(delta.previous, ["aether_run::same"]);
    assert_eq!(delta.new, ["src_tauri::same"]);
}
