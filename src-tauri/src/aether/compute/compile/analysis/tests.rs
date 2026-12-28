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
    assert!(difference(&base,&base).unwrap().message().is_empty());
}
