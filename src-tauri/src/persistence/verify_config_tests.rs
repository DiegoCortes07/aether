//! Synthetic projects only. Every assertion goes through Memory's public interface, never SQL, except the
//! deliberate sabotage of the audit table that proves "no log, no change".
use super::verify_config::*;
use super::{AuditEntry, Memory, DB_FILE};
use crate::assistant::norm;

const NOW: u64 = 4_000_000_000;
const APP: &str = "C:/work/app";
const PROJ_KEY: &str = "sk-proj-SyntheticProjectKey0123456789";

fn mem() -> Memory { Memory::open_in_memory().unwrap() }
fn list(m: &Memory) -> Vec<VerifyConfig> { m.verify_config_list().unwrap() }
fn audits(m: &Memory) -> Vec<AuditEntry> {
    m.audit_list(1_000).into_iter().filter(|a| a.action_kind == "verify_config").collect()
}
fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-memory-test-verify-config-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
/// Asserts a rejection is the fixed error and that stored rows and audit rows are untouched.
fn assert_rejected(m: &Memory, project: &str, command: &str, enabled: bool, why: &str) {
    let before = list(m);
    let before_audit = audits(m);
    let got = m.verify_config_set(project, command, enabled, NOW);
    assert_eq!(got, Err(INVALID_INPUT.to_string()), "{why}: must be rejected with the fixed error");
    assert_eq!(list(m), before, "{why}: stored rows changed");
    assert_eq!(audits(m), before_audit, "{why}: an audit row was written");
}

// ---- Rule 1: enabling requires the complete, allowlisted command -------------------------------

#[test]
fn config_enabling_rejects_missing_or_disallowed_commands_without_row_or_audit() {
    let m = mem();
    let long = format!("cargo test {}", "a".repeat(290));
    assert_eq!(long.chars().count(), 301);
    for (bad, why) in [
        ("", "empty"), ("   \t ", "whitespace"), ("rm -rf x", "not allowlisted"), ("cargo build", "not a check subcommand"),
        ("cargo test && echo x", "shell chaining"), (long.as_str(), "301 characters"),
    ] {
        assert_rejected(&m, APP, bad, true, why);
    }
    assert_eq!(m.verify_config_get(APP), Ok(None));
    assert!(list(&m).is_empty());
    assert!(audits(&m).is_empty());
}

#[test]
fn config_enabling_stores_the_canonical_command_and_confirmation_time() {
    let m = mem();
    for (n, (typed, canonical)) in [("cargo test", "cargo test"), ("node --test", "node --test"), ("npm test", "npm test")].into_iter().enumerate() {
        let project = format!("C:/work/p{n}");
        let now = NOW + n as u64;
        let got = m.verify_config_set(&project, typed, true, now).unwrap();
        let want = VerifyConfig { project: norm(&project), command: canonical.into(), enabled: true, confirmed_ms: now, updated_ms: now };
        assert_eq!(got, want);
        assert_eq!(m.verify_config_get(&project), Ok(Some(want)));
    }
    assert_eq!(list(&m).len(), 3);
}

#[test]
fn config_enabling_stores_checked_display_not_the_spelling_the_user_typed() {
    let m = mem();
    let typed = "  cargo   test  ";
    let canonical = crate::verify::allowlist::check(typed).unwrap().display();
    let got = m.verify_config_set(APP, typed, true, NOW).unwrap();
    assert_eq!(got.command, canonical);
    assert_eq!(audits(&m).len(), 1);
    assert!(audits(&m)[0].payload.contains(&canonical));
}

// ---- Rule 2: the project key -------------------------------------------------------------------

#[test]
fn config_project_must_be_an_absolute_bounded_path_without_control_characters() {
    let m = mem();
    let too_long = format!("C:/{}", "a".repeat(510));
    assert_eq!(too_long.chars().count(), 513);
    for (bad, why) in [
        ("", "empty"), ("   ", "blank"), ("src", "relative"), (".", "dot"), ("..\\x", "parent relative"),
        ("\\\\server\\share", "UNC"), ("\\\\?\\C:\\x", "device path"), ("//server/x", "slash UNC"),
        ("C:/x\n", "newline"), ("C:/x\u{0}y", "NUL"), ("C:/x\ty", "tab"), (too_long.as_str(), "513 characters"),
    ] {
        assert_rejected(&m, bad, "cargo test", true, why);
        assert_rejected(&m, bad, "", false, why);
    }
}

#[test]
fn config_project_accepts_drive_and_rooted_paths_up_to_the_limit() {
    let m = mem();
    let longest = format!("C:/{}", "a".repeat(509));
    assert_eq!(longest.chars().count(), MAX_PROJECT_CHARS);
    for (n, ok) in ["C:\\x", "C:/x", "/x", longest.as_str()].into_iter().enumerate() {
        let got = m.verify_config_set(ok, "cargo test", true, NOW + n as u64).unwrap();
        assert_eq!(got.project, norm(ok), "{ok}");
    }
}

#[test]
fn config_project_spellings_are_one_key_through_norm() {
    let m = mem();
    let first = m.verify_config_set("C:\\w\\app\\", "cargo test", true, NOW).unwrap();
    assert_eq!(first.project, norm("C:\\w\\app\\"));
    assert_eq!(first.project, norm("C:/w/app"), "slash style and trailing separator are not part of the key");
    assert_eq!(m.verify_config_get("C:/w/app"), Ok(Some(first.clone())));
    assert_eq!(m.verify_config_get("C:\\w\\app\\"), Ok(Some(first)));
    if cfg!(windows) {
        assert_eq!(m.verify_config_get("c:/W/APP").unwrap().map(|c| c.project), Some(norm("C:/w/app")), "case-insensitive on Windows");
        // Same key: a different spelling is not a second project and not a second change.
        assert_eq!(m.verify_config_set("C:\\W\\App\\", "cargo test", true, NOW + 1).unwrap().updated_ms, NOW);
    }
    assert_eq!(list(&m).len(), 1);
    assert_eq!(audits(&m).len(), 1);
}

#[test]
fn config_list_is_sorted_by_project() {
    let m = mem();
    for (n, p) in ["C:/b", "C:/c", "C:/a"].into_iter().enumerate() {
        m.verify_config_set(p, "cargo test", true, NOW + n as u64).unwrap();
    }
    let projects: Vec<String> = list(&m).into_iter().map(|c| c.project).collect();
    assert_eq!(projects, vec![norm("C:/a"), norm("C:/b"), norm("C:/c")]);
}

// ---- Rule 3: audit -----------------------------------------------------------------------------

#[test]
fn config_every_effective_change_writes_exactly_one_audit_row() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    let rows = audits(&m);
    assert_eq!(rows.len(), 1);
    let a = &rows[0];
    assert_eq!(a.action_kind, "verify_config");
    assert!(a.approved_by_user);
    assert_eq!(a.execution_status, "ok");
    assert_eq!(a.target_session, None);
    assert_eq!(a.timestamp, NOW);
    let payload: serde_json::Value = serde_json::from_str(&a.payload).unwrap();
    assert_eq!(payload["project"], norm(APP));
    assert_eq!(payload["command"], "cargo test");
    assert_eq!(payload["enabled"], true);

    m.verify_config_set(APP, "npm test", true, NOW + 1).unwrap();
    assert_eq!(audits(&m).len(), 2, "a different command is an effective change");
    m.verify_config_set(APP, "", false, NOW + 2).unwrap();
    assert_eq!(audits(&m).len(), 3, "disabling is an effective change");
    let newest = &audits(&m)[0];
    let payload: serde_json::Value = serde_json::from_str(&newest.payload).unwrap();
    assert_eq!((payload["command"].as_str(), payload["enabled"].as_bool()), (Some("npm test"), Some(false)));
}

#[test]
fn config_audit_payload_runs_through_redaction() {
    let m = mem();
    let project = format!("C:/work/{PROJ_KEY}");
    m.verify_config_set(&project, "cargo test", true, NOW).unwrap();
    let rows = audits(&m);
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].payload.to_lowercase().contains(&PROJ_KEY.to_lowercase()), "a credential-shaped path segment must be masked in the audit payload (the key is stored lower-cased on Windows)");
}

#[test]
fn config_repeating_an_identical_set_writes_no_row_and_keeps_timestamps() {
    let m = mem();
    let first = m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    let before = audits(&m);
    let again = m.verify_config_set(APP, "cargo test", true, NOW + 500).unwrap();
    assert_eq!(again, first, "nothing is touched, updated_ms and confirmed_ms included");
    assert_eq!(m.verify_config_get(APP), Ok(Some(first)));
    assert_eq!(audits(&m), before);
    assert_eq!(audits(&m).len(), 1);
}

// ---- Rule 4: no log, no change -----------------------------------------------------------------

fn break_audit(m: &Memory) {
    m.conn.lock().unwrap().execute_batch("DROP TABLE action_audit_log").unwrap();
}

#[test]
fn config_enabling_fails_closed_when_the_audit_insert_fails() {
    let m = mem();
    break_audit(&m);
    assert_eq!(m.verify_config_set(APP, "cargo test", true, NOW), Err(UNAVAILABLE.to_string()));
    assert_eq!(m.verify_config_get(APP), Ok(None), "a change that could not be logged must not exist");
    assert!(list(&m).is_empty());
}

#[test]
fn config_changing_an_existing_row_fails_closed_when_the_audit_insert_fails() {
    let m = mem();
    let before = m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    break_audit(&m);
    assert_eq!(m.verify_config_set(APP, "npm test", true, NOW + 1), Err(UNAVAILABLE.to_string()));
    assert_eq!(m.verify_config_get(APP), Ok(Some(before.clone())), "the new command must not be stored");
    assert_eq!(m.verify_config_set(APP, "", false, NOW + 2), Err(UNAVAILABLE.to_string()));
    assert_eq!(m.verify_config_get(APP), Ok(Some(before)), "disabling must not be stored either");
}

// ---- Rule 5: disabling and re-enabling ---------------------------------------------------------

#[test]
fn config_disabling_keeps_the_command_and_confirmation_and_moves_updated_ms() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    let got = m.verify_config_set(APP, "", false, NOW + 7).unwrap();
    let want = VerifyConfig { project: norm(APP), command: "cargo test".into(), enabled: false, confirmed_ms: NOW, updated_ms: NOW + 7 };
    assert_eq!(got, want);
    assert_eq!(m.verify_config_get(APP), Ok(Some(want)));
    assert_eq!(audits(&m).len(), 2);
}

#[test]
fn config_disabling_ignores_whatever_command_argument_is_passed() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    let got = m.verify_config_set(APP, "rm -rf x", false, NOW + 1).unwrap();
    assert_eq!(got.command, "cargo test");
    assert!(!got.enabled);
}

#[test]
fn config_disabling_an_unknown_project_is_ok_and_creates_nothing() {
    let m = mem();
    assert!(m.verify_config_set(APP, "", false, NOW).is_ok());
    assert_eq!(m.verify_config_get(APP), Ok(None));
    assert!(list(&m).is_empty());
    assert!(audits(&m).is_empty());
}

#[test]
fn config_disabling_an_already_disabled_project_is_not_an_effective_change() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    let disabled = m.verify_config_set(APP, "", false, NOW + 1).unwrap();
    let again = m.verify_config_set(APP, "", false, NOW + 9).unwrap();
    assert_eq!(again, disabled);
    assert_eq!(m.verify_config_get(APP), Ok(Some(disabled)));
    assert_eq!(audits(&m).len(), 2);
}

#[test]
fn config_re_enabling_requires_the_command_again_and_reconfirms_it() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    m.verify_config_set(APP, "", false, NOW + 1).unwrap();
    let stored = m.verify_config_get(APP).unwrap();
    assert_rejected(&m, APP, "", true, "empty command while re-enabling");
    assert_rejected(&m, APP, "  ", true, "blank command while re-enabling");
    assert_eq!(m.verify_config_get(APP).unwrap(), stored);
    let got = m.verify_config_set(APP, "cargo test", true, NOW + 20).unwrap();
    assert_eq!(got, VerifyConfig { project: norm(APP), command: "cargo test".into(), enabled: true, confirmed_ms: NOW + 20, updated_ms: NOW + 20 });
    assert_eq!(audits(&m).len(), 3);
}

#[test]
fn config_enabling_with_a_different_command_replaces_it_and_reconfirms() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    let got = m.verify_config_set(APP, "npm test", true, NOW + 3).unwrap();
    assert_eq!(got, VerifyConfig { project: norm(APP), command: "npm test".into(), enabled: true, confirmed_ms: NOW + 3, updated_ms: NOW + 3 });
    assert_eq!(list(&m), vec![got]);
}

// ---- Rule 6: bounded number of projects --------------------------------------------------------

#[test]
fn config_at_most_max_projects_are_configured_but_existing_ones_still_change() {
    let m = mem();
    for i in 0..MAX_PROJECTS {
        m.verify_config_set(&format!("C:/p/{i}"), "cargo test", true, NOW + i as u64).unwrap();
    }
    assert_eq!(list(&m).len(), MAX_PROJECTS);
    assert_rejected(&m, "C:/p/extra", "cargo test", true, "the 201st project");
    assert_eq!(m.verify_config_get("C:/p/extra"), Ok(None));
    let changed = m.verify_config_set("C:/p/0", "npm test", true, NOW + 1_000).unwrap();
    assert_eq!(changed.command, "npm test");
    let disabled = m.verify_config_set("C:/p/1", "", false, NOW + 1_001).unwrap();
    assert!(!disabled.enabled);
    assert_eq!(list(&m).len(), MAX_PROJECTS);
    assert_eq!(audits(&m).len(), MAX_PROJECTS + 2);
}

// ---- Rule 7: clearing local memory keeps the configuration -------------------------------------

#[test]
fn config_clearing_local_memory_keeps_configuration_and_audit_log() {
    let m = mem();
    let kept = m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    m.clear().unwrap();
    assert_eq!(list(&m), vec![kept.clone()]);
    assert_eq!(m.verify_config_get(APP), Ok(Some(kept)));
    assert_eq!(audits(&m).len(), 1);
}

// ---- Rule 8: idempotent schema -----------------------------------------------------------------

#[test]
fn config_reopening_an_existing_database_keeps_rows() {
    let dir = scratch("reopen");
    let path = dir.join(DB_FILE);
    let stored = {
        let m = Memory::open(&path).unwrap();
        m.verify_config_set(APP, "cargo test", true, NOW).unwrap()
    };
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(list(&m), vec![stored.clone()]);
        m.verify_config_set("C:/work/other", "npm test", true, NOW + 1).unwrap();
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(list(&m).len(), 2);
    assert_eq!(m.verify_config_get(APP), Ok(Some(stored)));
    assert_eq!(audits(&m).len(), 2);
    drop(m);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- Gaps found by mutation ------------------------------------------------------------------------------

#[test]
fn config_paths_that_only_look_absolute_are_rejected() {
    let m = mem();
    for bad in ["C:", "C:x", "C:\\", "C:/", "/", "\\", "1:/x", "ab/x", ":/x", "C:/a/../b", "C:/./a", "/a/..", "C:\\a\\..\\..\\b"] {
        assert_rejected(&m, bad, "cargo test", true, bad);
        assert_rejected(&m, bad, "", false, bad);
    }
    assert!(m.verify_config_set("C:/a.b/c..d/e", "cargo test", true, NOW).is_ok(), "dots inside a name are fine");
}

#[test]
fn config_a_clock_that_does_not_fit_the_database_is_rejected() {
    let m = mem();
    let too_big = i64::MAX as u64 + 1;
    assert_eq!(m.verify_config_set(APP, "cargo test", true, too_big), Err(INVALID_INPUT.to_string()));
    assert_eq!(m.verify_config_set(APP, "", false, too_big), Err(INVALID_INPUT.to_string()));
    assert!(list(&m).is_empty() && audits(&m).is_empty());
}

#[test]
fn config_disabling_an_unknown_project_returns_a_disabled_value() {
    let m = mem();
    let got = m.verify_config_set(APP, "", false, NOW).unwrap();
    assert!(!got.enabled, "the caller must never read this as enabled");
    assert_eq!(got.project, norm(APP));
}

#[test]
fn config_a_row_with_corrupt_numbers_fails_closed_instead_of_being_reinterpreted() {
    let m = mem();
    m.verify_config_set(APP, "cargo test", true, NOW).unwrap();
    m.conn.lock().unwrap().execute("UPDATE verify_projects SET enabled = 2", []).unwrap();
    assert!(m.verify_config_get(APP).is_err(), "enabled = 2");
    assert!(m.verify_config_list().is_err());
    m.conn.lock().unwrap().execute("UPDATE verify_projects SET enabled = 1, confirmed_ms = -5", []).unwrap();
    assert!(m.verify_config_get(APP).is_err(), "confirmed_ms < 0");
    m.conn.lock().unwrap().execute("UPDATE verify_projects SET confirmed_ms = 5, updated_ms = -7", []).unwrap();
    assert!(m.verify_config_get(APP).is_err(), "updated_ms < 0");
}
