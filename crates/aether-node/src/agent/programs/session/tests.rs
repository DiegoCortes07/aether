use super::*;
use super::super::tests::{log, scratch};
use serde_json::json;
use std::{fs, os::unix::fs::{symlink, PermissionsExt}};

const ID: &str = "01940baa-b63a-724a-81a1-3ea5267d0ff0";

#[test]
fn reads_only_the_first_valid_profile_event() {
    let dir = scratch("session");
    for (profile, event) in [
        ("codex", json!({"type":"thread.started", "thread_id":ID})),
        ("claude", json!({"type":"system", "session_id":ID})),
        ("agy", json!({"event":"init", "conversation_id":ID})),
        ("gentle-shell", json!({"type":"session", "id":ID})),
    ] {
        let later = "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
        let path = log(&dir, &[
            json!({"type":"tool", "thread_id":later, "id":later, "message":{"session_id":later, "conversation_id":later}}),
            event.clone(), serde_json::from_str(&event.to_string().replace(ID, later)).unwrap(),
        ]);
        assert_eq!(session(profile, &path).unwrap(), ID);
        for other in aether_run::agent::profiles().filter(|p| *p != profile) {
            assert!(session(other, &path).is_err());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rejects_paths_flags_and_unsafe_or_oversized_logs() {
    let dir = scratch("unsafe-session");
    for id in ["", "--help", "../other", "x y", "a\nb", "01940baa-b63a-724a-81a1-3ea5267d0ff/"] {
        assert!(session("claude", &log(&dir, &[json!({"session_id":id})])).is_err());
    }
    let path = log(&dir, &[json!({"session_id":ID})]);
    let other = dir.join("other");
    fs::hard_link(&path, &other).unwrap();
    assert!(session("claude", &path).is_err());
    fs::remove_file(&other).unwrap();
    fs::rename(&path, &other).unwrap();
    symlink(&other, &path).unwrap();
    assert!(session("claude", &path).is_err());
    assert!(session("claude", &other).is_err());
    fs::remove_file(&path).unwrap();
    fs::rename(&other, &path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(session("claude", &path).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(crate::agent::MAX_LOG_BYTES + 1).unwrap();
    assert!(session("claude", &path).is_err());
    fs::remove_dir_all(dir).unwrap();
}
