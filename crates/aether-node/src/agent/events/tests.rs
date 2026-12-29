use super::*;
use crate::agent::state::StatusRecord;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

fn dir(label: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("aether-agent-events-{label}-{}-{nonce}", std::process::id()));
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

fn status(state: &str, reason: Option<&str>, exit_code: Option<i32>) -> StatusRecord {
    StatusRecord {
        version: 1,
        run: "0123456789abcdef0123456789abcdef".into(),
        attempt: 1,
        epoch: 1,
        spec_sha: "a".repeat(64),
        visit: 0, state: state.into(),
        reason: reason.map(str::to_owned),
        quota_until_ms: None,
        exit_code,
    }
}

#[test]
fn initial_and_transition_events_have_monotone_sequence_and_exact_identity() {
    let dir = dir("sequence");
    let accepted = status("accepted", None, None);
    assert!(record_initial(&dir, &accepted).is_ok());
    let running = status("running", None, None);
    assert!(record_transition(&dir, Some(&accepted), &running).is_ok());
    let ended = status("ended", Some("completed"), Some(0));
    assert!(record_transition(&dir, Some(&running), &ended).is_ok());
    let result = page(&dir, &ended, 1).unwrap();
    assert_eq!(result["events"].as_array().unwrap().len(), 2);
    assert_eq!(result["events"][0]["seq"], 2);
    assert_eq!(result["events"][1]["state"], "ended");
    assert_eq!(result["events"][1]["reason"], "completed");
    assert_eq!(result["events"][1]["exit_code"], 0);
    assert_eq!(result["complete"], true);
    assert!(page(&dir, &ended, 4).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_history_is_reported_incomplete_and_never_backfilled() {
    let dir = dir("missing");
    let running = status("running", None, None);
    let ended = status("ended", Some("agent_failed"), Some(9));
    assert!(record_transition(&dir, Some(&running), &ended).is_ok());
    let result = page(&dir, &ended, 0).unwrap();
    assert_eq!(result["complete"], false);
    assert_eq!(result["events"][0]["state"], "ended");
    assert_eq!(result["events"][0]["at_ms"].as_u64().unwrap() > 0, true);
    assert_eq!(result["events"].as_array().unwrap().len(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn corrupt_log_is_not_replaced_or_exposed() {
    let dir = dir("corrupt");
    let accepted = status("accepted", None, None);
    fs::write(dir.join(EVENTS_FILE), b"not json").unwrap();
    fs::set_permissions(dir.join(EVENTS_FILE), fs::Permissions::from_mode(0o600)).unwrap();
    assert!(record_initial(&dir, &accepted).is_err());
    let result = page(&dir, &accepted, 0).unwrap();
    assert_eq!(result["complete"], false);
    assert_eq!(result["events"].as_array().unwrap().len(), 0);
    fs::remove_dir_all(dir).unwrap();
}
