use super::*;
use crate::aether::workbench::{Kind, Limits, Status, Workbench};
use std::path::PathBuf;

#[cfg(unix)]
#[test]
fn a_finished_decision_releases_the_lock_even_if_a_child_inherited_it() {
    use std::fs::File;

    let path = std::env::temp_dir().join(format!("{}.decision.lock", uuid::Uuid::new_v4()));
    let first = File::create_new(&path).unwrap();
    let inherited = first.try_clone().unwrap();
    let another = || File::options().read(true).write(true).open(&path).unwrap();
    let decision = DecisionLock::acquire(first).unwrap();
    assert!(matches!(another().try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    drop(decision);
    let next = DecisionLock::acquire(another()).unwrap();
    drop(inherited);
    assert!(matches!(another().try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    drop(next);
    std::fs::remove_file(path).unwrap();
}

fn sha(ch: char) -> String {
    ch.to_string().repeat(40)
}

fn sample_workbench(status: Status, tracks: Vec<Track>, attempts: Vec<Attempt>, candidates: Vec<Candidate>) -> Workbench {
    let mut w = Workbench::new(
        "enc1",
        None,
        "C:/repo",
        "main",
        "objetivo nocturno",
        Kind::Goal,
        Limits::default(),
        &[],
        1_000,
    )
    .unwrap();
    w.status = status;
    w.night = Some(Night {
        revision: 3,
        round: 2,
        grant: Grant {
            base_sha: sha('0'),
            ..Grant::default()
        },
        tracks,
        attempts,
        candidates,
        ..Night::default()
    });
    w
}

fn track(id: &str, status: &str) -> Track {
    Track {
        id: id.into(),
        category: "feature".into(),
        title: format!("Pista {id}"),
        status: status.into(),
        origin: "user".into(),
        ..Track::default()
    }
}

fn attempt(id: &str, track_id: &str, state: &str, head: Option<String>, path: PathBuf) -> Attempt {
    Attempt {
        id: id.into(),
        track: track_id.into(),
        round: 2,
        branch: format!("aether/night-{id}"),
        base: sha('0'),
        head,
        state: state.into(),
        path,
        ..Attempt::default()
    }
}

fn candidate(id: &str, track_id: &str, attempt_id: &str, stage: &str, commit: String) -> Candidate {
    Candidate {
        id: id.into(),
        track: track_id.into(),
        attempt: attempt_id.into(),
        sha: commit,
        stage: stage.into(),
        diff_stat: "1 file changed".into(),
        ..Candidate::default()
    }
}

#[test]
fn retry_binds_exact_ordered_candidates_and_destination() {
    let mut a = Attempt {
        id: "a".into(),
        track: "F1".into(),
        head: Some("1".repeat(40)),
        ..Default::default()
    };
    let commit = "2".repeat(40);
    let receipt = intent("main", "base", &[a.clone()], &commit);
    let retry = |branch: &str, attempts: &[Attempt]| resume(&receipt, branch, "base", attempts);
    assert_eq!(retry("main", &[a.clone()]).unwrap(), commit);
    assert!(retry("main", &[]).is_err());
    assert!(retry("other", &[a.clone()]).is_err());
    a.track = "F2".into();
    assert!(retry("main", &[a.clone()]).is_err());
    a.track = "F1".into();
    a.head = Some("3".repeat(40));
    assert!(retry("main", &[a]).is_err());
}

#[test]
fn diff_requires_one_explicit_track() {
    assert!(diff_choice("F1,F2").is_err());
    assert!(diff_choice("F1@abc").is_ok());
}

#[test]
fn discard_supports_multiple_tracks_and_rejects_mixed_encargos() {
    let existing = std::env::temp_dir();
    let absent = existing.join("aether-nonexistent-worktree-discard-test-98f739");
    let w = sample_workbench(
        Status::Finished,
        vec![track("F1", "reviewed"), track("F2", "partial")],
        vec![
            attempt("a1", "F1", "ok", Some(sha('1')), existing.clone()),
            attempt("a2", "F2", "interrupted_clean", Some(sha('0')), existing),
            attempt("a3", "F2", "interrupted_clean", None, absent),
        ],
        vec![],
    );
    let sel = selection(&w, "F1,F2", false, false).unwrap();
    assert_eq!(sel.tracks, vec!["F1", "F2"]);
    assert_eq!(sel.attempts.len(), 2);

    let err = selection(&w, "F1,enc2:F2", false, false).err().unwrap();
    assert_eq!(err, "resuelve cada encargo nocturno por separado");
}

#[test]
fn discard_refuses_uncertain_or_unreconciled_interrupted_clean_with_existing_worktree() {
    let existing = std::env::temp_dir();
    let w_uncertain = sample_workbench(
        Status::Finished,
        vec![track("F1", "blocked")],
        vec![attempt("a1", "F1", "uncertain", Some(sha('a')), existing.clone())],
        vec![],
    );
    assert!(selection(&w_uncertain, "F1", false, false).is_err());

    let w_dirty_clean = sample_workbench(
        Status::Finished,
        vec![track("F1", "blocked")],
        vec![attempt("a2", "F1", "interrupted_clean", Some(sha('b')), existing)],
        vec![],
    );
    assert!(selection(&w_dirty_clean, "F1", false, false).is_err());
}

#[test]
fn diff_inspects_non_reviewed_candidates_and_uncertain_attempts_while_merge_stays_strict() {
    let existing = std::env::temp_dir();
    for (stage, cid, aid, ch) in [
        ("implemented_pending_verification", "c1", "a1", '1'),
        ("partial", "c2", "a2", '2'),
        ("no_gain", "c3", "a3", '3'),
    ] {
        let mut t = track("F1", "partial");
        t.latest_candidate = Some(cid.into());
        let commit = sha(ch);
        let a = attempt(aid, "F1", "ok", Some(commit.clone()), existing.clone());
        let c = candidate(cid, "F1", aid, stage, commit.clone());
        let w = sample_workbench(Status::Finished, vec![t], vec![a], vec![c]);

        let inspect_sel = selection(&w, "F1", true, true).unwrap();
        assert_eq!(inspect_sel.attempts.len(), 1);
        assert_eq!(inspect_sel.attempts[0].head.as_deref(), Some(commit.as_str()));
        assert_eq!(inspect_sel.inspect_candidate.as_deref(), Some(cid));

        assert!(
            selection(&w, "F1", true, false).is_err(),
            "/merge must reject non-reviewed stage {stage}"
        );
    }

    // Track with no candidate yet, but an uncertain attempt with a valid commit head.
    let commit = sha('9');
    let w_uncertain = sample_workbench(
        Status::Finished,
        vec![track("F2", "blocked")],
        vec![attempt("a9", "F2", "uncertain", Some(commit.clone()), existing)],
        vec![],
    );
    let sel = selection(&w_uncertain, "F2", true, true).unwrap();
    assert_eq!(sel.attempts[0].id, "a9");
    assert_eq!(sel.inspect_candidate, None);
    let n = w_uncertain.night.as_ref().unwrap();
    let row = night_diff_row("enc1:F2", &w_uncertain, n, &sel.attempts[0], "+diff", None, None);
    assert_eq!(row["state"], "uncertain");
    assert_eq!(row["turnState"], "uncertain");
}

#[test]
fn paused_encargo_allows_selective_merge_and_discard_only_without_live_attempts() {
    let existing = std::env::temp_dir();
    let commit = sha('4');
    let mut t1 = track("F1", "reviewed");
    t1.last = Some("c1".into());
    let t2 = track("F2", "partial");
    let a1 = attempt("a1", "F1", "ok", Some(commit.clone()), existing.clone());
    let c1 = candidate("c1", "F1", "a1", "reviewed", commit);

    let paused_clean = sample_workbench(
        Status::Paused,
        vec![t1.clone(), t2.clone()],
        vec![a1.clone()],
        vec![c1.clone()],
    );
    assert!(selection(&paused_clean, "F1", true, false).is_ok());
    assert!(selection(&paused_clean, "F2", false, false).is_ok());

    for live_state in ["running", "launching"] {
        let paused_live = sample_workbench(
            Status::Paused,
            vec![t1.clone(), t2.clone()],
            vec![
                a1.clone(),
                attempt("a2", "F2", live_state, None, existing.clone()),
            ],
            vec![c1.clone()],
        );
        assert!(selection(&paused_live, "F1", true, false).is_err(), "{live_state}");
        assert!(selection(&paused_live, "F2", false, false).is_err(), "{live_state}");
    }
}

#[test]
fn merge_card_warns_when_pending_verifications_are_declared() {
    let existing = std::env::temp_dir();
    let commit = sha('5');
    let mut t = track("F1", "reviewed");
    t.last = Some("c1".into());
    t.goal_state = GoalState::ImplementedPendingVerification;
    t.verification_state = VerificationState::Partial;
    t.pending_verifications = vec!["validar flujo OAuth en staging".into()];
    t.verified_items = vec!["cargo test".into()];
    t.pending_items = vec!["revisar copia de error".into()];
    t.design_improvements = vec!["extraer tabla de rutas".into()];

    let mut c = candidate("c1", "F1", "a1", "reviewed", commit.clone());
    c.turn_state = Some(TurnState::Finished);
    c.goal_state = GoalState::ImplementedPendingVerification;
    c.verification_state = VerificationState::Partial;
    c.verified_items = vec!["cargo test".into()];
    c.pending_verifications = vec!["comprobar captura móvil".into()];

    let a = attempt("a1", "F1", "ok", Some(commit), existing);
    let w = sample_workbench(Status::Finished, vec![t], vec![a], vec![c]);

    let merge_sel = selection(&w, "F1", true, false).unwrap();
    assert!(
        merge_sel.card.contains(
            "\nAviso (F1): quedan verificaciones finales pendientes declaradas: comprobar captura móvil; validar flujo OAuth en staging"
        ),
        "{}",
        merge_sel.card
    );

    let n = w.night.as_ref().unwrap();
    let row = night_diff_row(
        "enc1:F1",
        &w,
        n,
        &n.attempts[0],
        "+cambio",
        Some(&n.candidates[0]),
        None,
    );
    assert_eq!(row["state"], "reviewed");
    assert_eq!(row["turnState"], "finished");
    assert_eq!(row["goalState"], "implemented_pending_verification");
    assert_eq!(row["verificationState"], "partial");
    assert_eq!(row["verifiedItems"], json!(["cargo test"]));
    assert_eq!(
        row["pendingVerifications"],
        json!(["comprobar captura móvil", "validar flujo OAuth en staging"])
    );
    assert_eq!(row["pendingItems"], json!(["revisar copia de error"]));
    assert_eq!(row["designImprovements"], json!(["extraer tabla de rutas"]));
    assert_eq!(row["round"], 2);
    assert_eq!(row["origin"], "user");
}
