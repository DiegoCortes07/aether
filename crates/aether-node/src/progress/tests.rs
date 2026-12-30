use super::{begin, parse_record};
use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

fn record(step: &str) -> Vec<u8> {
    format!(r#"{{"version":1,"run":"{}","attempt":1,"epoch":7,"spec_sha":"{}","step":"{step}"}}"#, "a".repeat(32), "b".repeat(64)).into_bytes()
}

#[test]
fn progress_record_requires_exact_attempt_identity_and_fixed_recipe_step() {
    let bytes = record("npm_install");
    assert_eq!(parse_record(&bytes, &"a".repeat(32), 1, 7, &"b".repeat(64), "full").as_deref(), Some("npm_install"));
    assert!(parse_record(&bytes, &"c".repeat(32), 1, 7, &"b".repeat(64), "full").is_none());
    assert!(parse_record(&bytes, &"a".repeat(32), 1, 8, &"b".repeat(64), "full").is_none());
    assert!(parse_record(&bytes, &"a".repeat(32), 1, 7, &"b".repeat(64), "release").is_none());
}

#[test]
fn malformed_oversized_and_unknown_progress_is_ignored() {
    assert!(parse_record(b"{bad", &"a".repeat(32), 1, 7, &"b".repeat(64), "full").is_none());
    let mut oversized = record("npm_install");
    oversized.resize(2049, b' ');
    assert!(parse_record(&oversized, &"a".repeat(32), 1, 7, &"b".repeat(64), "full").is_none());
    let unknown = record("/tmp/private");
    assert!(parse_record(&unknown, &"a".repeat(32), 1, 7, &"b".repeat(64), "full").is_none());
}

#[test]
fn same_attempt_sidecar_advances_only_between_fixed_steps() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = PathBuf::from(std::env::temp_dir()).join(format!("aether-node-progress-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = "a".repeat(32);
    let digest = "b".repeat(64);
    begin(&dir,&run,1,7,&digest,"full","npm_install").unwrap();
    begin(&dir,&run,1,7,&digest,"full","cargo_fetch_0").unwrap();
    let bytes = fs::read(dir.join("progress.json")).unwrap();
    assert_eq!(parse_record(&bytes,&run,1,7,&digest,"full").as_deref(),Some("cargo_fetch_0"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn clock_rollback_never_invents_recent_output_and_linked_logs_are_ignored() {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt, io::Write};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("aether-progress-time-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = "a".repeat(32);
    let digest = "b".repeat(64);
    begin(&dir, &run, 1, 7, &digest, "full", "npm_install").unwrap();
    let path = dir.join("output.log");
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).unwrap().write_all(b"abc").unwrap();
    let read = || super::read(&dir, &run, 1, 7, &digest, "full", 4, 0);
    assert_eq!(read().unwrap().silence_secs, None);
    fs::hard_link(&path, dir.join("linked")).unwrap();
    assert!(read().is_none());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn loopback_preflight_is_a_full_only_step() {
    let bytes = record("full_loopback_probe");
    let read = |recipe| parse_record(&bytes, &"a".repeat(32), 1, 7, &"b".repeat(64), recipe);
    assert_eq!(read("full").as_deref(), Some("full_loopback_probe"));
    assert_eq!(read("release"), None);
}

#[test]
fn windows_release_progress_accepts_only_its_fixed_terminal_step() {
    let bytes = record("verify_release_windows");
    let read = |recipe| parse_record(&bytes, &"a".repeat(32), 1, 7, &"b".repeat(64), recipe);
    assert_eq!(read(aether_run::windows_release::RECIPE).as_deref(), Some("verify_release_windows"));
    assert!(read("release").is_none());
    assert!(parse_record(&record("verify_release"), &"a".repeat(32), 1, 7, &"b".repeat(64), aether_run::windows_release::RECIPE).is_none());
}

#[test]
fn deliver_progress_accepts_all_fixed_dual_platform_steps_and_rejects_unknown() {
    let run = "a".repeat(32);
    let digest = "b".repeat(64);
    for step in [
        "full_loopback_probe", "npm_install",
        "cargo_fetch_0", "cargo_fetch_1", "cargo_fetch_2", "cargo_fetch_3", "cargo_fetch_4",
        "verify_full", "verify_release", "verify_release_windows",
    ] {
        assert_eq!(parse_record(&record(step), &run, 1, 7, &digest, aether_run::deliver::RECIPE).as_deref(), Some(step), "{step}");
    }
    assert!(parse_record(&record("unknown_step"), &run, 1, 7, &digest, aether_run::deliver::RECIPE).is_none());
}
