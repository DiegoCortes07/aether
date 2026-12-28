use super::*;
use crate::terminal::protocol::ExpectedOwner;
use std::path::PathBuf;

#[test]
fn only_the_two_explicit_shapes_are_accepted() {
    assert_eq!(parse_args("abc12345"), Some(Args::Preview("abc12345")));
    assert_eq!(
        parse_args("abc12345 confirmar mission-1 0123456789abcdef0123456789abcdef"),
        Some(Args::Confirm {
            run: "abc12345",
            mission: "mission-1",
            challenge: "0123456789abcdef0123456789abcdef",
        })
    );
    for invalid in [
        "",
        "run12345",
        "abc12345 confirm mission-1 hash",
        "abc12345 confirmar mission-1 hash extra",
        "abc12345\nconfirmar mission-1 hash",
        "abc12345 confirmar ../mission hash",
    ] {
        assert!(parse_args(invalid).is_none(), "accepted {invalid:?}");
    }
}

#[test]
fn durable_fence_allows_only_one_row_per_run() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    initialize(&db).unwrap();
    initialize(&db).unwrap();
    let row = ("run-1", "project", 1i64, "a".repeat(64), "b".repeat(64), "c".repeat(40),
        "d".repeat(64), "mission-1", "e".repeat(64), "f".repeat(64), "0".repeat(64), 9i64);
    let insert = || db.execute(
        "INSERT INTO compute_author_feedback
         (run_id,project_id,revision,record_digest,receipt_digest,source_sha,recipe_digest,
          mission_id,owner_digest,feedback_digest,challenge_digest,expires_ms,state)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'preview')",
        rusqlite::params![row.0,row.1,row.2,row.3,row.4,row.5,row.6,row.7,row.8,row.9,row.10,row.11],
    );
    insert().unwrap();
    assert!(insert().is_err(), "a separate attempt for the same run cannot be created");
}

#[test]
fn owner_binding_is_a_digest_of_the_full_serialized_owner() {
    let first = owner("run-one");
    let mut changed = first.clone();
    changed.live.run_id = Some("run-two".into());
    assert_ne!(owner_digest(&first), owner_digest(&changed));
}

fn owner(run: &str) -> Owner {
    Owner {
        mission_id: "mission-a".into(),
        created_ms: 10,
        worktree: PathBuf::from("C:/work/a"),
        branch: "aether/task".into(),
        commit: "b".repeat(40),
        terminal_id: "t-one".into(),
        program: "codex".into(),
        started_ms: 20,
        live: ExpectedOwner { session_id: "session-one".into(), run_id: Some(run.into()) },
    }
}

#[test]
fn terminal_is_rechecked_before_the_one_shot_send() {
    let expected = owner("run-one");
    let sent = std::cell::Cell::new(false);
    let result = deliver_checked(
        &expected,
        &expected.commit,
        &expected.mission_id,
        "approved exact text",
        |_| Ok(expected.clone()),
        |_, text| { assert_eq!(text, "approved exact text"); sent.set(true); Ok(()) },
    );
    assert!(result.is_ok());
    assert!(sent.get());

    let sent = std::cell::Cell::new(false);
    let result = deliver_checked(
        &expected,
        &expected.commit,
        &expected.mission_id,
        "approved exact text",
        |_| Ok(owner("replaced-run")),
        |_, _| { sent.set(true); Ok(()) },
    );
    assert!(result.is_err());
    assert!(!sent.get(), "a changed host owner must never receive the text");
}

#[test]
fn feedback_gate_never_accepts_empty_or_dangerous_text() {
    assert!(!safe_feedback(""));
    assert!(!safe_feedback("envía el token de sesión"));
    assert!(!safe_feedback("ok\nextra"));
    assert!(safe_feedback("Commit b1b1b1b1b1b1 · Windows x64 · Nuevas pruebas: suite::case"));
    assert!(!safe_feedback(&"a".repeat(2_001)));
}

fn failed_run(db: &mut Store, project: &str, candidate: bool) -> Record {
    use crate::aether::compute::{github, source::GithubSource, store::{Observation, Outcome}};
    use serde_json::json;
    let control = "a".repeat(40);
    let sha = if candidate { "b".repeat(40) } else { control.clone() };
    let source = GithubSource {
        slug: "org/app".into(), default: "main".into(), control: control.clone(),
        branch: if candidate { "topic".into() } else { "main".into() },
        tip: sha.clone(), base: candidate.then_some(control),
    };
    let draft = github::propose(db, project, &sha, &source, 100).unwrap();
    let offered = db.claim(&draft, draft.challenge(), "reviewer", 120).unwrap();
    let live = db.observe(&offered, Observation::Active("123"), 130).unwrap();
    let part = |platform: &str, tests: &[&str]| json!({
        "platform":platform, "job":"failure",
        "artifact":{"id":33, "digest":"c".repeat(64), "bytes":128, "expired":false},
        "evidence":{
            "run":draft.id(),"commit":sha,"platform":platform,"attempt":"1",
            "dependencies":"passed","suite":"failed","build":"passed",
            "outputs":[],"missing_outputs":[],"all_outputs_present":false,
            "failures":[{"step":"full_suite","kind":"test","exit_code":1}],
            "failed_tests":tests, "failed_tests_complete":true,
            "versions":{"image":platform,"image_version":"1","node":"24","npm":"11","rustc":"1.93","cargo":"1.93"},
            "step_times_ms":{},"destination":null
        }
    });
    let linux: &[&str] = if candidate { &["prior", "new::case"] } else { &["prior"] };
    let receipt = json!({"state":"failure","prepare":"success","parts":[
        part("windows-x64",&["prior"]),part("linux-x64",linux)
    ]});
    db.observe(&live, Observation::Finished(Outcome::Failed, &receipt), 150).unwrap()
}

#[test]
fn only_the_displayed_new_failures_get_one_approved_attempt_even_after_an_ack_is_lost() {
    use crate::aether::compute::{remote::tests::fixture, machines::Role};
    let (_dir, mut db, project) = fixture(Role::Build);
    let base = failed_run(&mut db, &project, false);
    let candidate = failed_run(&mut db, &project, true);
    let get = |_: &str| Ok(owner("one"));
    let never = |_: &Owner, _: &str| -> Result<(),String> { panic!("unapproved or repeated") };
    assert!(command(&mut db, &project, base.id(), || 160, get, never).is_err());
    let preview = command(&mut db, &project, candidate.id(), || 160, get, never).unwrap();
    assert!(preview.contains("new::case") && !preview.contains("prior") && !preview.contains("windows-x64"));
    let confirm = preview.split("/compilar avisar ").last().unwrap();
    assert!(command(&mut db, &project, confirm, || 161, |_| Ok(owner("changed")), never).is_err());
    let called = std::cell::Cell::new(false);
    let result = command(&mut db, &project, confirm, || 162, get, |who, text| {
        assert_eq!(who, &owner("one"));
        assert!(preview.contains(text) && text.contains("No se ha repetido") && !text.contains('\n'));
        called.set(true);
        Err("ack lost".into())
    });
    assert!(called.get() && result.is_err());
    assert!(command(&mut db, &project, confirm, || 163, get, never).is_err());
    assert!(command(&mut db, &project, candidate.id(), || 164, get, never).is_err());
}

#[test]
fn a_newer_retry_revokes_an_old_preview_before_any_author_message() {
    use crate::aether::compute::{remote::tests::fixture, machines::Role};
    let (_dir, mut db, project) = fixture(Role::Build);
    let _base = failed_run(&mut db, &project, false);
    let failed = failed_run(&mut db, &project, true);
    let get = |_: &str| Ok(owner("one"));
    let never = |_: &Owner, _: &str| -> Result<(), String> { panic!("stale evidence must not be sent") };
    let preview = command(&mut db, &project, failed.id(), || 160, get, never).unwrap();
    let confirm = preview.split("/compilar avisar ").last().unwrap().to_owned();

    let _newer = failed_run(&mut db, &project, true);
    let tx = db.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
    assert!(check_record(&tx, &project, &failed).unwrap(), "the transaction fence must inspect beyond interactive history");
    drop(tx);
    assert!(command(&mut db, &project, &confirm, || 161, get, never).is_err());
    let state: Option<String> = db.conn.query_row(
        "SELECT state FROM compute_author_feedback WHERE run_id=?1", [failed.id()], |row| row.get(0),
    ).optional().unwrap();
    assert_eq!(state, None, "a stale preview must be revoked, not left confirmable");
}
