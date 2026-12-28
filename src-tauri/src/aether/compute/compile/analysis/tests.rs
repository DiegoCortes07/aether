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
        step_times_ms:json!({}), destination:None,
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
    let compared = failure_guidance(&sha, Some(&base), Some(&difference));
    assert!(compared.contains("comprobando si ya fallaba") && compared.contains("old::case") && compared.contains("new::case"));
    assert!(compared.contains("nunca automática") && compared.contains("/compilar full "));

    let missing = failure_guidance(&sha, Some(&base), None);
    assert!(!missing.contains("comprobando si ya fallaba"));
    assert!(missing.contains("Vista previa manual") && missing.contains("/compilar full "));
}
