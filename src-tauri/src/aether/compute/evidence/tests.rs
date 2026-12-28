use super::*;
use std::fs::File;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TestFolder(std::path::PathBuf);

impl TestFolder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "aether-compute-evidence-{}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn expected() -> ExpectedIdentity {
    ExpectedIdentity {
        run: "0123456789abcdef0123456789abcdef".into(),
        attempt: "1".into(),
        spec_sha: "a".repeat(64),
        commit: "b".repeat(40),
        control_sha: "c".repeat(40),
        platform: Platform::LinuxX64,
        provider_run_id: "123456789".into(),
        provider_run_attempt: "1".into(),
    }
}

fn make_archive(folder: &TestFolder, receipt: Value, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
    let path = folder.0.join("artifact.zip");
    let file = File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(RECEIPT_NAME, options).unwrap();
    zip.write_all(receipt.to_string().as_bytes()).unwrap();
    for (name, bytes) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn receipt(expected: &ExpectedIdentity, outputs: &[(&str, &[u8])]) -> Value {
    let output_rows: Vec<Value> = outputs.iter().map(|(name, bytes)| serde_json::json!({
        "name": name,
        "bytes": bytes.len(),
        "sha256": aether_run::sha256(bytes),
    })).collect();
    let smoke_rows: Vec<Value> = outputs.iter().map(|(name, bytes)| serde_json::json!({
        "name": name,
        "command": "--compute-smoke",
        "status": "passed",
        "sha256": aether_run::sha256(bytes),
    })).collect();
    serde_json::json!({
        "schema": "aether.compute-evidence/v1",
        "run": expected.run,
        "attempt": expected.attempt,
        "spec_sha": expected.spec_sha,
        "commit": expected.commit,
        "checked_commit": expected.commit,
        "control_sha": expected.control_sha,
        "platform": expected.platform.id(),
        "provider_run_id": expected.provider_run_id,
        "provider_run_attempt": expected.provider_run_attempt,
        "dependencies": "passed",
        "suite": { "status": "passed", "command": "node scripts/verify.mjs full", "failed_tests": [] },
        "build": { "status": "passed", "command": "node scripts/verify.mjs release" },
        "smoke_tests": smoke_rows,
        "outputs": output_rows,
        "failures": [],
        "future_field": { "kept": true }
    })
}

fn github_digest(path: &Path) -> String {
    let mut file = File::open(path).unwrap();
    format!("sha256:{}", digest_reader(&mut file).unwrap())
}

fn validate(path: &Path, expected: &ExpectedIdentity, destination: Option<&Path>) -> Result<ValidatedEvidence, EvidenceError> {
    validate_artifact(path, &github_digest(path), expected, destination)
}

#[test]
fn validates_exact_identity_hashes_and_new_per_file_smoke() {
    let folder = TestFolder::new();
    let expected = expected();
    let output = b"safe bytes, never executed";
    let receipt = receipt(&expected, &[("aether-tui", output)]);
    let path = make_archive(&folder, receipt, &[("aether-tui", output)]);
    let destination = folder.0.join("accepted");

    let checked = validate(&path, &expected, Some(&destination)).unwrap();
    assert_eq!(checked.platform, Platform::LinuxX64);
    assert_eq!(checked.outputs[0].smoke, CheckStatus::Passed);
    assert_eq!(checked.outputs[0].tested_on, Some(Platform::LinuxX64));
    assert_eq!(checked.missing_outputs.len(), 4);
    assert!(!checked.all_outputs_present);
    assert_eq!(fs::read(destination.join("aether-tui")).unwrap(), output);
}

#[test]
fn rejects_outer_digest_mismatch_before_acceptance() {
    let folder = TestFolder::new();
    let expected = expected();
    let path = make_archive(&folder, receipt(&expected, &[]), &[]);
    assert!(matches!(validate_artifact(&path, "sha256:0000", &expected, None), Err(EvidenceError::DigestMismatch)));
}

#[test]
fn rejects_an_archive_with_an_untrusted_hard_link() {
    let folder = TestFolder::new();
    let expected = expected();
    let source = make_archive(&folder, receipt(&expected, &[]), &[]);
    let alias = folder.0.join("artifact-alias.zip");
    fs::hard_link(&source, &alias).unwrap();
    assert!(matches!(validate(&alias, &expected, None), Err(EvidenceError::InvalidArchive)));
}

#[test]
fn rejects_receipt_bound_to_another_commit() {
    let folder = TestFolder::new();
    let expected = expected();
    let mut value = receipt(&expected, &[]);
    value["checked_commit"] = serde_json::json!("d".repeat(40));
    let path = make_archive(&folder, value, &[]);
    assert!(matches!(validate(&path, &expected, None), Err(EvidenceError::IdentityMismatch)));
}

#[test]
fn rejects_zip_traversal_and_unexpected_names() {
    let folder = TestFolder::new();
    let expected = expected();
    let output = b"x";
    let receipt = receipt(&expected, &[("aether-tui", output)]);
    let path = make_archive(&folder, receipt, &[("../aether-tui", output)]);
    assert!(matches!(validate(&path, &expected, None), Err(EvidenceError::InvalidZip)));
}

#[test]
fn rejects_duplicate_central_directory_names_before_receipt_use() {
    let folder = TestFolder::new();
    let path = folder.0.join("duplicate.zip");
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(RECEIPT_NAME, options).unwrap();
    zip.write_all(receipt(&expected(), &[]).to_string().as_bytes()).unwrap();
    for name in ["aether-tui", "aether-dup"] {
        zip.start_file(name, options).unwrap();
        zip.write_all(b"bytes").unwrap();
    }
    zip.finish().unwrap();
    // The safe ZIP writer refuses duplicate filenames. Simulate an external
    // sender by changing both matching, equal-length local and central names.
    let mut bytes = fs::read(&path).unwrap();
    for i in 0..=bytes.len() - 10 {
        if &bytes[i..i + 10] == b"aether-dup" { bytes[i..i + 10].copy_from_slice(b"aether-tui"); }
    }
    fs::write(&path, bytes).unwrap();
    assert!(matches!(validate(&path, &expected(), None), Err(EvidenceError::InvalidZip)));
}

#[test]
fn keeps_partial_failure_partial_and_never_calls_format_only_a_smoke_pass() {
    let folder = TestFolder::new();
    let expected = expected();
    let output = b"header only";
    let mut value = receipt(&expected, &[("aether-tui", output)]);
    value["suite"]["status"] = serde_json::json!("failed");
    value["suite"]["failed_tests"] = serde_json::json!(["tests::one", "tests::two"]);
    value["build"]["status"] = serde_json::json!("not_run");
    value["smoke_tests"][0]["command"] = serde_json::json!("inspect-executable-header");
    let path = make_archive(&folder, value, &[("aether-tui", output)]);

    let checked = validate(&path, &expected, None).unwrap();
    assert_eq!(checked.suite, CheckStatus::Failed);
    assert_eq!(checked.build, CheckStatus::NotRun);
    assert_eq!(checked.outputs[0].smoke, CheckStatus::FormatOnly);
    assert_eq!(checked.outputs[0].tested_on, None);
    assert_eq!(checked.failed_tests, Some(vec!["tests::one".into(), "tests::two".into()]));
    assert_eq!(checked.missing_outputs.len(), 4);
    assert!(!checked.all_outputs_present);
}

#[test]
fn preserves_null_failed_tests_and_accepts_large_provider_ids() {
    let folder = TestFolder::new();
    let mut identity = expected();
    identity.provider_run_id = "4294967296".into();
    let mut value = receipt(&identity, &[]);
    value["suite"]["failed_tests"] = Value::Null;
    value["future_field"] = serde_json::json!({ "unsafe_log": "not retained" });
    let path = make_archive(&folder, value, &[]);
    let checked = validate(&path, &identity, None).unwrap();
    assert_eq!(checked.failed_tests, None);
    assert!(checked.versions.is_null());
    assert!(checked.step_times_ms.is_null());
    assert!(serde_json::to_value(&checked).unwrap().get("resource_samples").is_none());
}

#[test]
fn strips_control_characters_from_reported_test_names() {
    let folder = TestFolder::new();
    let expected = expected();
    let mut value = receipt(&expected, &[]);
    value["suite"]["failed_tests"] = serde_json::json!(["tests::bad\nname"]);
    value["failures"] = serde_json::json!([{"step":"full_suite", "exit_code":1, "log_tail":"ENOSPC: no space left on device"}]);
    let path = make_archive(&folder, value, &[]);
    let checked = validate(&path, &expected, None).unwrap();
    assert_eq!(checked.failed_tests, Some(vec!["tests::badname".into()]));
    assert!(!checked.failed_tests_complete);
    assert_eq!(checked.failures[0].kind, FailureKind::Infrastructure);
}

#[test]
fn a_suite_exit_is_not_test_evidence_without_intact_failed_names() {
    let expected = expected();
    for (tests, kind) in [
        (Value::Null, FailureKind::Other),
        (serde_json::json!([]), FailureKind::Other),
        (serde_json::json!(["   "]), FailureKind::Other),
        (serde_json::json!(["tests::bad\nname"]), FailureKind::Other),
        (serde_json::json!(["tests::real_failure"]), FailureKind::Test),
    ] {
        let folder = TestFolder::new();
        let mut value = receipt(&expected, &[]);
        value["suite"]["status"] = serde_json::json!("failed");
        value["suite"]["failed_tests"] = tests;
        value["failures"] = serde_json::json!([{
            "step":"full_suite", "error":"command_failed", "exit_code":101
        }]);
        let path = make_archive(&folder, value, &[]);
        let checked = validate(&path, &expected, None).unwrap();
        assert_eq!(checked.failures[0].kind, kind);
    }
}

#[test]
fn resource_failure_classification_is_conservative_and_unknown_is_not_a_test_failure() {
    let timeout_named_test = FailureRecord {
        step: "full_suite".into(),
        log_tail: Some("test suite::timeout_case ... ok".into()),
        error: Some("command_failed".into()),
        exit_code: Some(1),
    };
    assert_eq!(classify_failure(&timeout_named_test, true), FailureKind::Test);

    let unavailable = FailureRecord {
        step: "full_suite".into(),
        log_tail: None,
        error: Some("classification_unavailable".into()),
        exit_code: Some(1),
    };
    assert_eq!(classify_failure(&unavailable, true), FailureKind::Other);
    for reason in ["runner_error", "missing or inconsistent full verification report", "unrecognized_failure"] {
        let internal = FailureRecord {
            step: "full_suite".into(),
            log_tail: None,
            error: Some(reason.into()),
            exit_code: Some(101),
        };
        assert_eq!(classify_failure(&internal, true), FailureKind::Other);
    }

    let windows_disk = FailureRecord {
        step: "full_suite".into(),
        log_tail: Some("error: OS error 112: There is not enough space on the disk".into()),
        error: Some("command_failed".into()),
        exit_code: Some(1),
    };
    assert_eq!(classify_failure(&windows_disk, false), FailureKind::Infrastructure);
}

#[test]
fn does_not_overwrite_a_destination_that_already_exists() {
    let folder = TestFolder::new();
    let expected = expected();
    let path = make_archive(&folder, receipt(&expected, &[]), &[]);
    let destination = folder.0.join("already-here");
    fs::create_dir(&destination).unwrap();
    assert!(matches!(validate(&path, &expected, Some(&destination)), Err(EvidenceError::Destination)));
}

#[test]
fn windows_runtime_proof_is_tied_to_the_exact_exe() {
    let folder = TestFolder::new();
    let mut expected = expected();
    expected.platform = Platform::WindowsX64;
    let files = [("aether-tui.exe", b"windows".as_slice())];
    let path = make_archive(&folder, receipt(&expected, &files), &files);
    let row = validate(&path, &expected, None).unwrap();
    assert_eq!(row.outputs[0].tested_on, Some(Platform::WindowsX64));
    assert_eq!(serde_json::to_value(&row.outputs[0]).unwrap()["tested_on"], "windows-x64");
    expected.platform = Platform::LinuxX64;
    assert_eq!(validate(&path, &expected, None).unwrap_err(), EvidenceError::IdentityMismatch);
}

#[test]
fn only_a_canonical_compatible_linux_abi_survives_version_filtering() {
    for raw in ["2.2.5", "2.9", "2.34", "2.35", "2.35.0"] {
        let versions = serde_json::json!({"glibc_max": raw, "node": "v24"});
        let safe = safe_versions(Some(&versions));
        assert_eq!(compatible_glibc(&safe), Some(raw));
        assert_eq!(safe["node"], "v24");
        assert!(safe_metrics(Some(&versions)).get("glibc_max").is_none());
    }
    for raw in ["", "2", "3.0", "2.035", "2.35.1", "2.100", "2.36", "2.34.0.1",
        "2.3\n5", " 2.35", "2.+35", "2.65536", "2.3\u{1b}[31m5", "GLIBC_PRIVATE"] {
        let versions = serde_json::json!({"glibc_max": raw});
        assert!(compatible_glibc(&versions).is_none());
        assert!(safe_versions(Some(&versions)).get("glibc_max").is_none());
    }
    assert!(safe_versions(None).is_null());
    assert!(compatible_glibc(&serde_json::json!({"glibc_max": 2.35})).is_none());
}

#[test]
fn runner_samples_only_preserve_bounded_numbers_from_known_steps() {
    let folder = TestFolder::new();
    let identity = expected();
    let mut value = receipt(&identity, &[]);
    let sample = serde_json::json!({
        "scope":"runner-v1","period_ms":2000,"count":3,
        "memory":{"total_mib":8000,"start_free_mib":5100,"low_free_mib":1300},
        "volume":{"total_mib":65000,"start_free_mib":22000,"low_free_mib":22001}
    });
    value["resource_samples"] = serde_json::json!({
        "dependencies":sample, "full_suite":sample, "release_build":sample, "unknown":sample
    });
    value["resource_samples"]["full_suite"]["count"] = serde_json::json!(10001);
    value["resource_samples"]["release_build"]["memory"]["label"] = serde_json::json!("untrusted");
    value["resource_samples"]["release_build"]["volume"]["total_mib"] = serde_json::json!(1099511627776_u64);
    let checked = validate(&make_archive(&folder, value, &[]), &identity, None).unwrap();
    let saved = serde_json::to_value(&checked).unwrap();
    assert_eq!(saved["resource_samples"], serde_json::json!({
        "dependencies":{"scope":"runner-v1","period_ms":2000,"count":3,
            "memory":sample["memory"],"volume":null},
        "release_build":{"scope":"runner-v1","period_ms":2000,"count":3,
            "memory":null,"volume":null}
    }));
    assert_eq!(serde_json::from_value::<ValidatedEvidence>(saved).unwrap(), checked);
}

#[test]
fn crate_scoped_names_are_complete_only_with_a_known_namespace_and_distinct_valid_ids() {
    let identity = expected();
    let folder = TestFolder::new();
    for (scope, names, complete) in [
        ("crate-v1", vec!["aether_run::same", "src_tauri::same"], true),
        ("crate-v1", vec!["npm::an assertion failed"], true),
        ("crate-v1", vec!["aether_run::same", "aether_run::same"], false),
        ("crate-v1", vec!["another::same"], false),
        ("crate-v1", vec!["src_tauri::   "], false),
        ("crate-v2", vec!["src_tauri::same"], false),
    ] {
        let mut value = receipt(&identity, &[]);
        value["versions"] = serde_json::json!({ "test_scope": scope });
        value["suite"]["status"] = serde_json::json!("failed");
        value["suite"]["failed_tests"] = serde_json::json!(names);
        value["failures"] = serde_json::json!([{ "step": "full_suite", "exit_code": 1 }]);
        let path = make_archive(&folder, value, &[]);
        let checked = validate(&path, &identity, None).unwrap();
        assert_eq!(checked.failed_tests_complete, complete, "{names:?}");
        if complete {
            assert_eq!(checked.versions["test_scope"], "crate-v1");
            assert_eq!(checked.failures[0].kind, FailureKind::Test);
        } else {
            assert_ne!(checked.failures[0].kind, FailureKind::Test);
        }
    }
}
