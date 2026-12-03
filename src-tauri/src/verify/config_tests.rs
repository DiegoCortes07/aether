//! The in-memory opt-in cache. Synthetic projects only; the real store is an in-memory `Memory`.
use super::config::Config;
use crate::assistant::norm;
use crate::persistence::verify_config::VerifyConfig;
use crate::persistence::Memory;
use std::sync::Arc;

const NOW: u64 = 4_000_000_000;
const APP: &str = "C:/work/app";

fn cfg(project: &str, command: &str, enabled: bool) -> VerifyConfig {
    VerifyConfig { project: norm(project), command: command.into(), enabled, confirmed_ms: NOW, updated_ms: NOW }
}

#[test]
fn config_unknown_project_is_not_enabled() {
    let c = Config::new();
    assert!(!c.enabled(APP));
    assert_eq!(c.command_for(APP), None);
}

#[test]
fn config_applied_enabled_project_is_enabled_immediately() {
    let c = Config::new();
    c.apply(&cfg(APP, "cargo test", true));
    assert!(c.enabled(APP));
    assert!(!c.enabled("C:/work/other"), "only the configured project");
}

#[test]
fn config_applying_a_disabled_row_turns_the_project_off() {
    let c = Config::new();
    c.apply(&cfg(APP, "cargo test", true));
    c.apply(&cfg(APP, "cargo test", false));
    assert!(!c.enabled(APP));
    assert_eq!(c.command_for(APP), None);
}

#[test]
fn config_applying_again_replaces_the_command() {
    let c = Config::new();
    c.apply(&cfg(APP, "cargo test", true));
    c.apply(&cfg(APP, "npm test", true));
    assert_eq!(c.command_for(APP), Some("npm test".to_string()));
}

#[test]
fn config_command_for_returns_the_canonical_command_only_when_enabled() {
    let c = Config::new();
    assert_eq!(c.command_for(APP), None);
    c.apply(&cfg(APP, "cargo test", true));
    assert_eq!(c.command_for(APP), Some("cargo test".to_string()));
    c.apply(&cfg(APP, "cargo test", false));
    assert_eq!(c.command_for(APP), None);
}

#[test]
fn config_lookup_is_spelling_insensitive_through_norm() {
    let c = Config::new();
    c.apply(&cfg("C:\\w\\app\\", "cargo test", true));
    assert!(c.enabled("C:/w/app"));
    assert!(c.enabled("C:\\w\\app\\"));
    assert_eq!(c.command_for("C:/w/app/"), Some("cargo test".to_string()));
    if cfg!(windows) {
        assert!(c.enabled("c:/W/APP"), "case-insensitive on Windows");
    }
}

#[test]
fn config_load_picks_up_only_enabled_rows_of_the_store() {
    let m = Memory::open_in_memory().unwrap();
    m.verify_config_set("C:/a", "cargo test", true, NOW).unwrap();
    m.verify_config_set("C:/b", "npm test", true, NOW + 1).unwrap();
    m.verify_config_set("C:/b", "", false, NOW + 2).unwrap();
    m.verify_config_set("C:/c", "node --test", true, NOW + 3).unwrap();
    let c = Config::new();
    c.load(&m);
    assert!(c.enabled("C:/a"));
    assert!(!c.enabled("C:/b"), "a disabled row stays off");
    assert!(c.enabled("C:/c"));
    assert_eq!(c.command_for("C:/c"), Some("node --test".to_string()));
}

#[test]
fn config_load_replaces_everything_it_had() {
    let m = Memory::open_in_memory().unwrap();
    m.verify_config_set("C:/a", "cargo test", true, NOW).unwrap();
    let c = Config::new();
    c.apply(&cfg("C:/stale", "npm test", true));
    c.load(&m);
    assert!(c.enabled("C:/a"));
    assert!(!c.enabled("C:/stale"), "load is a replacement, not a merge");
}

#[test]
fn config_load_failure_keeps_the_previous_content() {
    // Memory's connection is private to persistence, so the table is dropped through a second connection to the file.
    let dir = std::env::temp_dir().join(format!("agent-radar-memory-test-verify-config-load-{}", uuid::Uuid::new_v4()));
    let path = dir.join(crate::persistence::DB_FILE);
    let m = Memory::open(&path).unwrap();
    rusqlite::Connection::open(&path).unwrap().execute_batch("DROP TABLE IF EXISTS verify_projects").unwrap();
    assert!(m.verify_config_list().is_err(), "precondition: the store cannot be read");
    let c = Config::new();
    c.apply(&cfg(APP, "cargo test", true));
    c.load(&m);
    assert!(c.enabled(APP));
    assert_eq!(c.command_for(APP), Some("cargo test".to_string()));
    drop(m);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn config_predicate_follows_later_changes_and_works_from_several_threads() {
    let c = Arc::new(Config::new());
    let pred = c.predicate();
    assert!(!pred(APP));
    c.apply(&cfg(APP, "cargo test", true));
    let handles: Vec<_> = (0..8).map(|_| {
        let p = pred.clone();
        std::thread::spawn(move || (0..100).all(|_| p(APP) && !p("C:/work/other")))
    }).collect();
    for h in handles { assert!(h.join().unwrap()); }
    c.apply(&cfg(APP, "cargo test", false));
    assert!(!pred(APP));
}

#[test]
fn config_survives_a_panic_inside_another_lock_holder() {
    let c = Arc::new(Config::new());
    c.apply(&cfg(APP, "cargo test", true));
    let pred = c.predicate();
    let poisoner = Arc::clone(&c);
    let joined = std::thread::spawn(move || {
        let _guard = poisoner.inner.write().unwrap();
        panic!("synthetic panic while holding the lock");
    }).join();
    assert!(joined.is_err());
    assert!(pred(APP), "reads keep working after the lock was poisoned");
    assert_eq!(c.command_for(APP), Some("cargo test".to_string()));
    c.apply(&cfg("C:/work/other", "npm test", true));
    assert!(pred("C:/work/other"), "writes keep working too");
    c.apply(&cfg(APP, "cargo test", false));
    assert!(!pred(APP));
}

// ---- Gaps found by mutation ------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn config_apply_on_unix_files_the_row_under_the_trimmed_path_and_keeps_its_case() {
    let c = Config::new();
    c.apply(&VerifyConfig { project: "/Work/App/".into(), command: "cargo test".into(), enabled: true, confirmed_ms: NOW, updated_ms: NOW });
    assert!(c.enabled("/Work/App"), "found without the trailing slash");
    assert!(!c.enabled("/work/app"), "another spelling in case is another folder on Unix");
    c.apply(&VerifyConfig { project: "/Work/App".into(), command: "cargo test".into(), enabled: false, confirmed_ms: NOW, updated_ms: NOW });
    assert!(!c.enabled("/Work/App/"), "switched off through another spelling of the same folder");
}

#[cfg(windows)]
#[test]
fn config_apply_files_the_row_under_its_normalized_key_whatever_spelling_it_came_with() {
    let c = Config::new();
    c.apply(&VerifyConfig { project: "C:/Work/App/".into(), command: "cargo test".into(), enabled: true, confirmed_ms: NOW, updated_ms: NOW });
    assert!(c.enabled(APP), "found by the plain spelling");
    c.apply(&VerifyConfig { project: "C:/Work/App/".into(), command: "cargo test".into(), enabled: false, confirmed_ms: NOW, updated_ms: NOW });
    assert!(!c.enabled(APP), "and switched off through another spelling of the same project");
}

#[test]
fn config_load_still_works_after_a_panic_inside_another_lock_holder() {
    let c = Arc::new(Config::new());
    let poisoner = c.clone();
    let _ = std::thread::spawn(move || {
        let _guard = poisoner.inner.write().unwrap();
        panic!("a holder of the lock panics");
    }).join();
    let m = Memory::open_in_memory().unwrap();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    c.load(&m);
    assert!(c.enabled(APP), "load recovered the lock and replaced the content");
}
