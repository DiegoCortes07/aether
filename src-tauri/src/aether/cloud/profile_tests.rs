use super::*;
use serde_json::{json, Value};

// Synthetic, explicitly git-only profile: changing the checkout policy must not change security tests.
fn pilot() -> Value {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap()
}

#[test]
fn pilot_is_data_not_permission() {
    let mut standard = pilot();
    standard["localPolicy"] = json!("standard");
    let config = Profile::parse(&standard.to_string()).unwrap();
    assert_eq!(Profile::parse(&pilot().to_string()).unwrap().local_policy, LocalPolicy::GitOnly);
    assert_eq!(config.repository, "DiegoCortes07/aether");
    assert_eq!(config.target, "develop");
    assert_eq!(config.local_policy, LocalPolicy::Standard);
    assert_eq!(config.retries, 3);
    assert_eq!(config.platforms.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["windows", "linux"]);
    for p in config.platforms {
        assert_eq!(p.test[0].last().unwrap(), "full");
        assert_eq!(p.build[0].last().unwrap(), "release");
        assert_eq!(p.artifacts.len(), 5);
    }
}

#[test]
fn checked_in_profile_stays_valid_independent_of_local_policy() {
    let config = Profile::parse(include_str!("../../../../.aether/cloud.json")).unwrap();
    assert_eq!(config.repository, "DiegoCortes07/aether");
    assert_eq!(config.target, "develop");
    assert_eq!(config.platforms.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["windows", "linux"]);
}

#[test]
fn preserve_case_and_allow_another_stack_without_artifacts() {
    let mut v = pilot();
    v["target"] = json!("DEVELOP");
    v["localPolicy"] = json!("standard");
    v["platforms"] = json!([{
        "id": "jvm", "runner": "ubuntu-latest",
        "test": [["./gradlew", "test"]], "build": [["./gradlew", "assemble"]]
    }]);
    let p = Profile::parse(&v.to_string()).unwrap();
    assert_eq!(p.target, "DEVELOP");
    assert_eq!(p.local_policy, LocalPolicy::Standard);
    assert!(p.platforms[0].artifacts.is_empty());
}

#[test]
fn refuse_secrets_dubious_targets_and_empty_or_duplicated_checks() {
    for (key, value) in [
        ("token", json!("do-not-log-this-value")), ("target", json!("MAIN")),
        ("target", json!("topic..other")), ("target", json!("aether-cloud/test")),
        ("repository", json!("user:password@github.com/team/repo")), ("main", json!("automatic")),
        ("reviewer", json!("dots")), ("retries", json!(99)), ("platforms", json!([])),
    ] {
        let mut v = pilot();
        v[key] = value;
        let error = Profile::parse(&v.to_string()).unwrap_err();
        assert!(!error.contains("do-not-log-this-value"));
    }
    for (key, value) in [
        ("id", json!("linux")), ("test", json!([])), ("build", json!([[]])),
        ("runner", json!("self-hosted")), ("artifacts", json!(["../secrets"])),
        ("setup", json!([["env", "API_KEY=abcde"]])),
    ] {
        let mut v = pilot();
        v["platforms"][0][key] = value;
        assert!(Profile::parse(&v.to_string()).is_err(), "{key}");
    }
}
