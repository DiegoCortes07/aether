use super::super::{Memory, Status, Workbench, KEEP_FINAL};
use super::ReconcileFact;
use crate::aether::workbench::{night::*, Area, Kind, Limits};

fn run(discover: bool) -> (Memory, Workbench) {
    let m = Memory::open_in_memory().unwrap();
    let mut w = Workbench::new(
        "w",
        None,
        "repo",
        "main",
        "objetivo",
        Kind::Improve,
        Limits::default(),
        &[],
        1,
    )
    .unwrap();
    let kind = if discover { "descubrimiento" } else { "pistas" };
    w.night = Some(
        Night::new(
            &serde_json::json!({"kind":kind,"objective":"objetivo",
        "plan":["uno","dos"],"checks":[["cargo","test"]],"executors":[{"program":"agy"}]}),
            &"a".repeat(40),
            &w.limits,
            1,
            false,
        )
        .unwrap(),
    );
    m.workbench_create(&w, "test", 1).unwrap();
    w.approve(2).unwrap();
    m.night_save(&mut w, 2).unwrap();
    (m, w)
}

fn reserve(w: &mut Workbench, track: &str) {
    w.night.as_mut().unwrap().attempts.push(Attempt {
        track: track.into(),
        id: "A1".into(),
        key: "once".into(),
        state: "launching".into(),
        role: if track == "D0" {
            "discover"
        } else {
            "implement"
        }
        .into(),
        ..Default::default()
    });
}

fn refused(m: &Memory, mut w: Workbench) {
    let before = m.workbench_load("w").unwrap();
    let count = m.audit_list(100).len();
    let rev = w.night.as_ref().unwrap().revision;
    assert!(m.night_save(&mut w, 5).is_err());
    assert_eq!(w.night.unwrap().revision, rev);
    assert_eq!(m.workbench_load("w").unwrap(), before);
    assert_eq!(m.audit_list(100).len(), count);
}

#[test]
fn stop_all_fences_daemon_at_reservation_and_identity_barriers() {
    for acknowledged in [false, true] {
        let (m, mut daemon) = run(false);
        let mut stale = m.workbenches_active().unwrap().pop().unwrap();
        reserve(&mut daemon, "F1");
        m.night_save(&mut daemon, 3).unwrap();
        if acknowledged {
            let a = &mut daemon.night.as_mut().unwrap().attempts[0];
            a.state = "running".into();
            a.session = Some("session".into());
            m.night_save(&mut daemon, 4).unwrap();
        }
        stale.pause(super::STOP_ALL).unwrap();
        refused(&m, stale);

        let mut expected = daemon.clone();
        expected.pause(super::STOP_ALL).unwrap();
        expected.night.as_mut().unwrap().revision += 1;
        assert_eq!(m.night_pause_running(5).unwrap(), [expected.clone()]);
        assert_eq!(m.workbench_load("w").unwrap(), Some(expected));
        assert!(m.night_pause_running(6).unwrap().is_empty());
        daemon.night.as_mut().unwrap().attempts[0].state = "ok".into();
        refused(&m, daemon);

        // If the owner dies before observing cancellation, recovery must not replay it.
        m.night_recover(7).unwrap();
        let paused = m.workbench_load("w").unwrap().unwrap();
        assert_eq!(paused.status, Status::Paused);
        assert_eq!(
            paused.night.as_ref().unwrap().attempts[0].state,
            "uncertain"
        );
        m.night_recover(8).unwrap();
        assert_eq!(m.workbench_load("w").unwrap(), Some(paused));
    }
}

#[test]
fn reservation_is_exclusive_audited_and_recovered_once() {
    let (m, mut w) = run(false);
    let stale = w.clone();
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    assert_eq!(
        m.audit_list(100)
            .iter()
            .filter(|a| a.execution_status == "pending")
            .count(),
        1
    );
    refused(&m, stale);
    let mut other = w.clone();
    reserve(&mut other, "F2");
    let a = other.night.as_mut().unwrap().attempts.last_mut().unwrap();
    a.id = "A2".into();
    a.key = "another".into();
    refused(&m, other);
    w.night.as_mut().unwrap().attempts[0].state = "running".into();
    m.night_save(&mut w, 4).unwrap();
    assert_eq!(m.workbenches_recover_after_restart("test", 5).unwrap(), [w]);
    m.night_recover(6).unwrap();
    let recovered = m.workbench_load("w").unwrap().unwrap();
    let n = recovered.night.as_ref().unwrap();
    assert_eq!(n.attempts[0].state, "uncertain");
    assert_eq!(n.tracks[0].status, "blocked");
    assert_eq!(n.tracks[1].status, "pending");
    assert_eq!(recovered.status, Status::Running);
    m.night_recover(7).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(recovered.clone()));
    let mut duplicate = recovered;
    reserve(&mut duplicate, "F2");
    duplicate.night.as_mut().unwrap().attempts[1].id = "A2".into();
    refused(&m, duplicate);
}

#[test]
fn first_ack_records_version_then_verify_needs_no_provider_identity() {
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    let a = &mut w.night.as_mut().unwrap().attempts[0];
    a.state = "running".into();
    a.version = "v1".into();
    a.session = Some("session".into());
    m.night_save(&mut w, 4).unwrap();
    let n = w.night.as_mut().unwrap();
    n.attempts[0].state = "ok".into();
    n.candidates.push(Candidate {
        id: "C".into(),
        track: "F1".into(),
        attempt: "A1".into(),
        stage: "delivered".into(),
        sha: "c".repeat(40),
        ..Default::default()
    });
    m.night_save(&mut w, 5).unwrap();
    w.night.as_mut().unwrap().attempts.push(Attempt {
        id: "A2".into(),
        key: "checks".into(),
        track: "F1".into(),
        role: "verify".into(),
        state: "launching".into(),
        ..Default::default()
    });
    m.night_save(&mut w, 6).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn discovery_crash_without_tracks_cannot_relaunch() {
    let (m, mut w) = run(true);
    reserve(&mut w, "D0");
    m.night_save(&mut w, 3).unwrap();
    m.night_recover(4).unwrap();
    let back = m.workbench_load("w").unwrap().unwrap();
    assert!(back.status.is_final());
    assert_eq!(back.night.unwrap().attempts[0].state, "uncertain");
}

#[test]
fn grant_and_history_cannot_be_overwritten() {
    let (m, mut w) = run(false);
    for i in 0..3 {
        let mut altered = w.clone();
        match i {
            0 => altered.repo.push('x'),
            1 => altered.base_branch.push('x'),
            _ => altered.night.as_mut().unwrap().grant.cloud = true,
        }
        refused(&m, altered);
    }
    let mut legacy = w.clone();
    legacy.night = None;
    assert!(m.workbench_update(&legacy, "test", 3).is_err());
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    let n = w.night.as_mut().unwrap();
    n.attempts[0].state = "ok".into();
    n.candidates.push(Candidate {
        id: "C1".into(),
        track: "F1".into(),
        attempt: "A1".into(),
        sha: "b".repeat(40),
        stage: "reviewed".into(),
        ..Default::default()
    });
    n.tracks[0].last = Some("C1".into());
    m.night_save(&mut w, 4).unwrap();
    let mut altered = w.clone();
    altered.night.as_mut().unwrap().attempts.clear();
    refused(&m, altered);
    let mut early = w.clone();
    early.night.as_mut().unwrap().candidates[0].stage = "accepted".into();
    refused(&m, early);
    w.status = Status::Finished;
    m.night_save(&mut w, 5).unwrap();
    w.night.as_mut().unwrap().candidates[0].stage = "accepted".into();
    m.night_save(&mut w, 6).unwrap();
    let mut changed = w.clone();
    changed.night.as_mut().unwrap().candidates[0].stage = "rejected".into();
    refused(&m, changed);
    for i in 0..=KEEP_FINAL {
        let mut old = legacy.clone();
        old.id = format!("old-{i}");
        old.created_ms = 10 + i as u64;
        old.status = Status::Finished;
        m.workbench_create(&old, "test", 10).unwrap();
    }
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn final_decision_commits_track_and_candidate_as_one_snapshot() {
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    let n = w.night.as_mut().unwrap();
    n.attempts[0].state = "ok".into();
    n.candidates.push(Candidate {
        id: "c".into(),
        track: "F1".into(),
        attempt: "A1".into(),
        sha: "a".repeat(40),
        stage: "reviewed".into(),
        ..Default::default()
    });
    n.tracks[0].last = Some("c".into());
    n.tracks[0].status = "ready".into();
    w.status = Status::Finished;
    m.night_save(&mut w, 4).unwrap();
    let mut bad = w.clone();
    bad.night.as_mut().unwrap().tracks[1].status = "accepted".into();
    refused(&m, bad);
    let n = w.night.as_mut().unwrap();
    n.tracks[0].status = "rejected".into();
    n.tracks[0].reason = "Descartado".into();
    n.tracks[0].last = None;
    n.candidates[0].stage = "rejected".into();
    m.night_save(&mut w, 5).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn cancelling_a_running_attempt_records_uncertainty_before_returning() {
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    w.cancel().unwrap();
    m.night_save(&mut w, 4).unwrap();
    let back = m.workbench_load("w").unwrap().unwrap();
    assert_eq!(back.status, Status::Cancelled);
    assert_eq!(back.night.unwrap().attempts[0].state, "uncertain");
    m.night_recover(5).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn pending_verification_must_pass_verified_before_reviewed() {
    let (m, mut w) = run(false);
    let base = "a".repeat(40);
    reserve(&mut w, "F1");
    w.night.as_mut().unwrap().attempts[0].base = base.clone();
    m.night_save(&mut w, 3).unwrap();

    // ended_with_pending requires TurnState::EndedWithPending.
    let mut bad_pending = w.clone();
    bad_pending.night.as_mut().unwrap().attempts[0].state = "ended_with_pending".into();
    refused(&m, bad_pending);

    // interrupted_clean requires FailureClass::InterruptedClean and no divergent head.
    let mut bad_clean = w.clone();
    bad_clean.night.as_mut().unwrap().attempts[0].state = "interrupted_clean".into();
    refused(&m, bad_clean);
    let mut bad_head = w.clone();
    {
        let a = &mut bad_head.night.as_mut().unwrap().attempts[0];
        a.state = "interrupted_clean".into();
        a.failure_class = Some(FailureClass::InterruptedClean);
        a.head = Some("b".repeat(40));
    }
    refused(&m, bad_head);

    let n = w.night.as_mut().unwrap();
    n.attempts[0].state = "ok".into();
    n.attempts[0].turn_state = Some(TurnState::Finished);
    n.candidates.push(Candidate {
        id: "C1".into(),
        track: "F1".into(),
        attempt: "A1".into(),
        sha: "c".repeat(40),
        stage: "delivered".into(),
        ..Default::default()
    });
    m.night_save(&mut w, 4).unwrap();

    let n = w.night.as_mut().unwrap();
    n.candidates[0].stage = "implemented_pending_verification".into();
    n.tracks[0].status = "implemented_pending_verification".into();
    m.night_save(&mut w, 5).unwrap();

    // Critic can evaluate a pending-verification candidate in-place without promoting it.
    let n = w.night.as_mut().unwrap();
    n.candidates[0].evaluated_pending = true;
    n.candidates[0].pending_verifications = vec!["captura visual pendiente".into()];
    m.night_save(&mut w, 6).unwrap();

    // Direct jump from implemented_pending_verification -> reviewed is forbidden.
    let mut jump = w.clone();
    jump.night.as_mut().unwrap().candidates[0].stage = "reviewed".into();
    refused(&m, jump);

    // Track cannot point t.last to an unreviewed pending-verification candidate.
    let mut bad_last = w.clone();
    bad_last.night.as_mut().unwrap().tracks[0].last = Some("C1".into());
    refused(&m, bad_last);

    // Open track in implemented_pending_verification can reserve a verify attempt.
    w.night.as_mut().unwrap().attempts.push(Attempt {
        id: "A2".into(),
        key: "verify-2".into(),
        track: "F1".into(),
        role: "verify".into(),
        state: "launching".into(),
        base,
        ..Default::default()
    });
    m.night_save(&mut w, 7).unwrap();

    let n = w.night.as_mut().unwrap();
    n.attempts[1].state = "ok".into();
    n.candidates[0].stage = "verified".into();
    m.night_save(&mut w, 8).unwrap();

    let n = w.night.as_mut().unwrap();
    n.candidates[0].stage = "reviewed".into();
    n.tracks[0].last = Some("C1".into());
    m.night_save(&mut w, 9).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn supervision_round_review_refine_and_bounded_proactive_tracks() {
    let m = Memory::open_in_memory().unwrap();
    let mut limits = Limits::default();
    limits.areas.insert(Area::Features);
    let mut w = Workbench::new(
        "w",
        None,
        "repo",
        "main",
        "objetivo",
        Kind::Improve,
        limits,
        &[],
        1,
    )
    .unwrap();
    w.night = Some(
        Night::new(
            &serde_json::json!({
                "kind": "pistas",
                "objective": "objetivo",
                "plan": ["uno", "dos"],
                "max_ideas": 3,
                "checks": [["cargo", "test"]],
                "executors": [{"program": "codex"}]
            }),
            &"a".repeat(40),
            &w.limits,
            1,
            false,
        )
        .unwrap(),
    );
    m.workbench_create(&w, "test", 1).unwrap();
    w.approve(2).unwrap();
    m.night_save(&mut w, 2).unwrap();

    // S0 reservation requires role == "supervise".
    let mut bad_s0 = w.clone();
    bad_s0.night.as_mut().unwrap().attempts.push(Attempt {
        id: "S1".into(),
        key: "sup-bad".into(),
        track: "S0".into(),
        role: "implement".into(),
        state: "launching".into(),
        ..Default::default()
    });
    refused(&m, bad_s0);

    w.night.as_mut().unwrap().attempts.push(Attempt {
        id: "S1".into(),
        key: "sup-1".into(),
        track: "S0".into(),
        role: "supervise".into(),
        state: "launching".into(),
        ..Default::default()
    });
    m.night_save(&mut w, 3).unwrap();
    w.night.as_mut().unwrap().attempts[0].state = "ok".into();
    m.night_save(&mut w, 4).unwrap();

    // Budget increment without a "refine" RoundReview verdict is refused.
    let mut bad_budget = w.clone();
    bad_budget.night.as_mut().unwrap().tracks[0].budget = 2;
    refused(&m, bad_budget);

    // Proactive track without RoundReview authorization is refused.
    let mut bad_extra = w.clone();
    bad_extra.night.as_mut().unwrap().tracks.push(Track {
        id: "X1".into(),
        origin: "supervisor_proposed".into(),
        category: "feature".into(),
        title: "extra".into(),
        criteria: vec!["extra".into()],
        budget: 1,
        status: "pending".into(),
        ..Default::default()
    });
    refused(&m, bad_extra);

    // Proactive track in a disallowed area is refused even with a RoundReview.
    let mut bad_area = w.clone();
    {
        let n = bad_area.night.as_mut().unwrap();
        n.tracks.push(Track {
            id: "X1".into(),
            origin: "supervisor_proposed".into(),
            category: "visual".into(),
            title: "ajuste visual".into(),
            criteria: vec!["ajuste visual".into()],
            budget: 1,
            status: "pending".into(),
            ..Default::default()
        });
        n.round_reviews.push(RoundReview {
            round: 1,
            attempt: "S1".into(),
            mode: "model".into(),
            summary: "ronda 1".into(),
            added_tracks: vec!["X1".into()],
            created_ms: 5,
            ..Default::default()
        });
    }
    refused(&m, bad_area);

    // Valid RoundReview authorizes guarded budget + 1 on "refine" and bounded "X1" addition.
    {
        let n = w.night.as_mut().unwrap();
        n.tracks[0].budget = 2;
        n.tracks.push(Track {
            id: "X1".into(),
            origin: "supervisor_proposed".into(),
            category: "feature".into(),
            title: "mejora adicional".into(),
            criteria: vec!["mejora adicional".into()],
            budget: 1,
            status: "pending".into(),
            ..Default::default()
        });
        n.round_reviews.push(RoundReview {
            round: 1,
            attempt: "S1".into(),
            mode: "model".into(),
            summary: "ronda 1 revisada".into(),
            track_verdicts: vec![TrackVerdict {
                track: "F1".into(),
                action: "refine".into(),
                reason: "afinar cobertura".into(),
                ..Default::default()
            }],
            added_tracks: vec!["X1".into()],
            created_ms: 5,
            ..Default::default()
        });
        n.round = 2;
        n.epoch = 1;
    }
    m.night_save(&mut w, 5).unwrap();

    // Verify SQLite workbench_tracks projection synced budget_iterations and origin.
    {
        let conn = m.conn.lock().unwrap();
        let f1_budget: i64 = conn
            .query_row(
                "SELECT budget_iterations FROM workbench_tracks WHERE workbench_id='w' AND track_id='F1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let x1_origin: String = conn
            .query_row(
                "SELECT origin FROM workbench_tracks WHERE workbench_id='w' AND track_id='X1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(f1_budget, 2);
        assert_eq!(x1_origin, "supervisor_proposed");
    }

    // RoundReview history, round, and epoch are append-only / monotonic.
    let mut mutated_review = w.clone();
    mutated_review.night.as_mut().unwrap().round_reviews[0].summary = "alterado".into();
    refused(&m, mutated_review);
    let mut dropped_review = w.clone();
    dropped_review.night.as_mut().unwrap().round_reviews.clear();
    refused(&m, dropped_review);
    let mut regressed_round = w.clone();
    regressed_round.night.as_mut().unwrap().round = 1;
    refused(&m, regressed_round);
    let mut regressed_epoch = w.clone();
    regressed_epoch.night.as_mut().unwrap().epoch = 0;
    refused(&m, regressed_epoch);

    // Exceeding idea_cap (3) is refused even with a new RoundReview.
    let mut over_cap = w.clone();
    {
        let n = over_cap.night.as_mut().unwrap();
        n.tracks.push(Track {
            id: "X2".into(),
            origin: "supervisor_proposed".into(),
            category: "feature".into(),
            title: "cuarta idea".into(),
            criteria: vec!["cuarta idea".into()],
            budget: 1,
            status: "pending".into(),
            ..Default::default()
        });
        n.round_reviews.push(RoundReview {
            round: 2,
            attempt: "S1".into(),
            mode: "model".into(),
            summary: "ronda 2".into(),
            added_tracks: vec!["X2".into()],
            created_ms: 6,
            ..Default::default()
        });
    }
    refused(&m, over_cap);
}

#[test]
fn reconciled_recovery_distinguishes_clean_unstarted_clean_at_and_uncertain() {
    // CleanUnstarted on D0 keeps the encargo Running and marks attempt interrupted_clean.
    let (m, mut w) = run(true);
    reserve(&mut w, "D0");
    m.night_save(&mut w, 3).unwrap();
    m.night_recover_reconciled(4, |_, _| ReconcileFact::CleanUnstarted)
        .unwrap();
    let mut back = m.workbench_load("w").unwrap().unwrap();
    assert_eq!(back.status, Status::Running);
    {
        let a = &back.night.as_ref().unwrap().attempts[0];
        assert_eq!(a.state, "interrupted_clean");
        assert_eq!(a.turn_state, Some(TurnState::Interrupted));
        assert_eq!(a.failure_class, Some(FailureClass::InterruptedClean));
        assert_eq!(a.delivery, "failed");
    }
    back.night.as_mut().unwrap().attempts.push(Attempt {
        id: "A2".into(),
        key: "retry-d0".into(),
        track: "D0".into(),
        role: "discover".into(),
        state: "launching".into(),
        ..Default::default()
    });
    m.night_save(&mut back, 5).unwrap();

    // CleanUnstarted on a track without prior candidate resets it to pending (not blocked).
    let (m, mut w) = run(false);
    w.night.as_mut().unwrap().tracks[0].status = "active".into();
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    m.night_recover_reconciled(4, |_, _| ReconcileFact::CleanUnstarted)
        .unwrap();
    let mut back = m.workbench_load("w").unwrap().unwrap();
    assert_eq!(back.night.as_ref().unwrap().tracks[0].status, "pending");
    assert_eq!(
        back.night.as_ref().unwrap().tracks[0].goal_state,
        GoalState::Pending
    );
    assert_eq!(back.night.as_ref().unwrap().tracks[0].ended_ms, 0);

    // With an earlier candidate present, CleanUnstarted marks the track incomplete.
    {
        let n = back.night.as_mut().unwrap();
        n.tracks[0].status = "active".into();
        n.tracks[0].latest_candidate = Some("C0".into());
        n.attempts.push(Attempt {
            id: "A2".into(),
            key: "once-2".into(),
            track: "F1".into(),
            role: "implement".into(),
            state: "launching".into(),
            ..Default::default()
        });
    }
    m.night_save(&mut back, 5).unwrap();
    m.night_recover_reconciled(6, |_, _| ReconcileFact::CleanUnstarted)
        .unwrap();
    let back = m.workbench_load("w").unwrap().unwrap();
    assert_eq!(back.night.as_ref().unwrap().tracks[0].status, "incomplete");
    assert_eq!(
        back.night.as_ref().unwrap().tracks[0].goal_state,
        GoalState::Incomplete
    );
    assert_eq!(back.night.as_ref().unwrap().tracks[0].ended_ms, 0);

    // CleanAt preserves observed HEAD as uncertain / partial.
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    let head = "b".repeat(40);
    m.night_recover_reconciled(4, |_, _| ReconcileFact::CleanAt { head: head.clone() })
        .unwrap();
    let back = m.workbench_load("w").unwrap().unwrap();
    let n = back.night.as_ref().unwrap();
    assert_eq!(n.attempts[0].state, "uncertain");
    assert_eq!(n.attempts[0].head.as_deref(), Some(head.as_str()));
    assert_eq!(n.attempts[0].turn_state, Some(TurnState::Uncertain));
    assert_eq!(n.attempts[0].failure_class, Some(FailureClass::Uncertain));
    assert_eq!(n.tracks[0].status, "partial");
    assert_eq!(n.tracks[0].goal_state, GoalState::Incomplete);
    assert_eq!(n.tracks[0].ended_ms, 4);

    // Uncertain matches legacy fail-closed behavior.
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    m.night_recover_reconciled(4, |_, _| ReconcileFact::Uncertain {
        reason: "worktree sucio".into(),
    })
    .unwrap();
    let back = m.workbench_load("w").unwrap().unwrap();
    let n = back.night.as_ref().unwrap();
    assert_eq!(n.attempts[0].state, "uncertain");
    assert_eq!(n.attempts[0].detail, "worktree sucio");
    assert_eq!(n.tracks[0].status, "blocked");
    assert_eq!(n.tracks[0].goal_state, GoalState::Blocked);
}

#[test]
fn paused_encargo_allows_selective_merge_and_fences_resume_after_acceptance() {
    let (m, mut w) = run(false);
    let base = "a".repeat(40);
    let sha = "c".repeat(40);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    {
        let n = w.night.as_mut().unwrap();
        n.attempts[0].state = "ok".into();
        n.attempts[0].head = Some(sha.clone());
        n.candidates.push(Candidate {
            id: "C1".into(),
            track: "F1".into(),
            attempt: "A1".into(),
            sha: sha.clone(),
            stage: "reviewed".into(),
            ..Default::default()
        });
        n.tracks[0].last = Some("C1".into());
        n.tracks[0].status = "ready".into();
    }
    m.night_save(&mut w, 4).unwrap();
    w.pause("revisión parcial").unwrap();
    m.night_save(&mut w, 5).unwrap();

    // First CAS: record integration intent while Paused with no pending attempts.
    w.night.as_mut().unwrap().integration = Some(serde_json::json!({
        "branch": "main",
        "base": base,
        "commit": sha,
        "selected": [{"track": "F1", "attempt": "A1", "sha": sha}]
    }));
    m.night_save(&mut w, 6).unwrap();

    // Cannot discard a sibling while the integration receipt is unresolved.
    let mut bad_discard = w.clone();
    bad_discard.night.as_mut().unwrap().tracks[1].status = "rejected".into();
    bad_discard.night.as_mut().unwrap().tracks[1].reason = "descartado".into();
    refused(&m, bad_discard);

    // Cannot resume (Paused -> Running) once an integration intent exists.
    let mut resume_with_intent = w.clone();
    resume_with_intent.resume().unwrap();
    refused(&m, resume_with_intent);

    // Second CAS: commit acceptance of F1 while still Paused.
    {
        let n = w.night.as_mut().unwrap();
        n.tracks[0].status = "accepted".into();
        n.candidates[0].stage = "accepted".into();
    }
    m.night_save(&mut w, 7).unwrap();

    // Resuming after acceptance remains fenced.
    let mut resume_after_accept = w.clone();
    resume_after_accept.resume().unwrap();
    refused(&m, resume_after_accept);

    // Selective discard of F2 still works while Paused after F1 was accepted.
    {
        let n = w.night.as_mut().unwrap();
        n.tracks[1].status = "rejected".into();
        n.tracks[1].reason = "descartado".into();
    }
    m.night_save(&mut w, 8).unwrap();

    // Subsequent metadata update / finish on the paused encargo preserves accepted C1.
    w.night.as_mut().unwrap().return_requested_ms = Some(9);
    m.night_save(&mut w, 9).unwrap();
    w.finish("revisado").unwrap();
    m.night_save(&mut w, 10).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));

    // night_abandon_unpublished is also permitted on a Paused encargo without pending attempts.
    let (m2, mut w2) = run(false);
    reserve(&mut w2, "F1");
    m2.night_save(&mut w2, 3).unwrap();
    {
        let n = w2.night.as_mut().unwrap();
        n.attempts[0].state = "ok".into();
        n.attempts[0].head = Some(sha.clone());
        n.candidates.push(Candidate {
            id: "C1".into(),
            track: "F1".into(),
            attempt: "A1".into(),
            sha: sha.clone(),
            stage: "reviewed".into(),
            ..Default::default()
        });
        n.tracks[0].last = Some("C1".into());
        n.tracks[0].status = "ready".into();
    }
    m2.night_save(&mut w2, 4).unwrap();
    w2.pause("pausa").unwrap();
    m2.night_save(&mut w2, 5).unwrap();
    w2.night.as_mut().unwrap().integration = Some(serde_json::json!({
        "branch": "main",
        "base": base,
        "commit": sha,
        "selected": [{"track": "F1", "attempt": "A1", "sha": sha}]
    }));
    m2.night_save(&mut w2, 6).unwrap();
    m2.night_abandon_unpublished(&mut w2, &"d".repeat(40), 7)
        .unwrap();
    let n2 = w2.night.as_ref().unwrap();
    assert!(n2.integration.is_none());
    assert!(n2.base_moved);
}

#[test]
fn return_requested_ms_is_write_once_and_initialize_enforces_invariants() {
    let m = Memory::open_in_memory().unwrap();
    let limits = Limits {
        until_return: true,
        max_hours: None,
        ..Limits::default()
    };
    let make_base = |id: &str| {
        let mut w = Workbench::new(
            id,
            None,
            "repo",
            "main",
            "objetivo",
            Kind::Improve,
            limits.clone(),
            &[],
            1,
        )
        .unwrap();
        w.night = Some(
            Night::new(
                &serde_json::json!({
                    "kind": "pistas",
                    "objective": "objetivo",
                    "plan": ["uno", "dos"],
                    "checks": [["cargo", "test"]],
                    "executors": [{"program": "codex"}]
                }),
                &"a".repeat(40),
                &w.limits,
                1,
                false,
            )
            .unwrap(),
        );
        w
    };

    // initialize rejects return_requested_ms, non-empty round_reviews, remote target, and > idea_cap tracks.
    let mut bad_return = make_base("bad1");
    bad_return.night.as_mut().unwrap().return_requested_ms = Some(1);
    assert!(m.workbench_create(&bad_return, "test", 1).is_err());

    let mut bad_review = make_base("bad2");
    bad_review
        .night
        .as_mut()
        .unwrap()
        .round_reviews
        .push(RoundReview::default());
    assert!(m.workbench_create(&bad_review, "test", 1).is_err());

    let mut bad_target = make_base("bad3");
    bad_target.night.as_mut().unwrap().grant.target = ExecutionTarget::RemoteNode {
        node_id: "node-1".into(),
        endpoint_ref: "compute://node-1".into(),
    };
    assert!(m.workbench_create(&bad_target, "test", 1).is_err());

    let mut bad_cap = make_base("bad4");
    bad_cap.night.as_mut().unwrap().grant.max_ideas = 1;
    assert!(m.workbench_create(&bad_cap, "test", 1).is_err());

    // Valid until_return encargo: return_requested_ms is write-once and supports clean finish.
    let mut w = make_base("w");
    m.workbench_create(&w, "test", 1).unwrap();
    w.approve(2).unwrap();
    m.night_save(&mut w, 2).unwrap();

    w.night.as_mut().unwrap().return_requested_ms = Some(100);
    m.night_save(&mut w, 3).unwrap();

    let mut cleared = w.clone();
    cleared.night.as_mut().unwrap().return_requested_ms = None;
    refused(&m, cleared);

    let mut changed = w.clone();
    changed.night.as_mut().unwrap().return_requested_ms = Some(200);
    refused(&m, changed);

    for t in &mut w.night.as_mut().unwrap().tracks {
        t.status = "partial".into();
        t.reason = "el usuario volvió".into();
        t.ended_ms = 4;
    }
    w.finish("cerrado limpiamente al regreso del usuario")
        .unwrap();
    m.night_save(&mut w, 4).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn round_review_provenance_rejects_synthetic_reviews_without_supervise_attempt() {
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    w.night.as_mut().unwrap().attempts[0].state = "ok".into();
    m.night_save(&mut w, 4).unwrap();

    // Model RoundReview without any S0 supervise attempt is refused.
    let mut synthetic_model = w.clone();
    synthetic_model.night.as_mut().unwrap().round_reviews.push(RoundReview {
        round: 1,
        attempt: "A1".into(), // F1 implement attempt, NOT S0 supervise!
        mode: "model".into(),
        summary: "forjado".into(),
        created_ms: 5,
        ..Default::default()
    });
    refused(&m, synthetic_model);

    // deterministic_fallback attempting to sneak in a "refine" budget bump is refused.
    let mut fallback_refine = w.clone();
    {
        let n = fallback_refine.night.as_mut().unwrap();
        n.tracks[0].budget = 2;
        n.round_reviews.push(RoundReview {
            round: 1,
            attempt: String::new(),
            mode: "deterministic_fallback".into(),
            summary: "forjado refine".into(),
            track_verdicts: vec![TrackVerdict {
                track: "F1".into(),
                action: "refine".into(),
                reason: "sin S0".into(),
                ..Default::default()
            }],
            created_ms: 5,
            ..Default::default()
        });
    }
    refused(&m, fallback_refine);

    // deterministic_fallback attempting to add X1 without S0 is refused (on an encargo with cap=3).
    let m3 = Memory::open_in_memory().unwrap();
    let mut w3 = Workbench::new(
        "w",
        None,
        "repo",
        "main",
        "objetivo",
        Kind::Improve,
        Limits::default(),
        &[],
        1,
    )
    .unwrap();
    w3.night = Some(
        Night::new(
            &serde_json::json!({
                "kind": "pistas",
                "objective": "objetivo",
                "plan": ["uno", "dos"],
                "max_ideas": 3,
                "checks": [["cargo", "test"]],
                "executors": [{"program": "agy"}]
            }),
            &"a".repeat(40),
            &w3.limits,
            1,
            false,
        )
        .unwrap(),
    );
    m3.workbench_create(&w3, "test", 1).unwrap();
    w3.approve(2).unwrap();
    m3.night_save(&mut w3, 2).unwrap();
    let mut fallback_add = w3.clone();
    {
        let n = fallback_add.night.as_mut().unwrap();
        n.tracks.push(Track {
            id: "X1".into(),
            origin: "supervisor_proposed".into(),
            category: "feature".into(),
            title: "extra".into(),
            criteria: vec!["extra".into()],
            budget: 1,
            status: "pending".into(),
            ..Default::default()
        });
        n.round_reviews.push(RoundReview {
            round: 1,
            attempt: String::new(),
            mode: "deterministic_fallback".into(),
            summary: "forjado extra".into(),
            added_tracks: vec!["X1".into()],
            created_ms: 5,
            ..Default::default()
        });
    }
    refused(&m3, fallback_add);

    // Pure deterministic_fallback (no refine, no added_tracks) IS permitted without S0.
    w.night.as_mut().unwrap().round_reviews.push(RoundReview {
        round: 1,
        attempt: String::new(),
        mode: "deterministic_fallback".into(),
        summary: "respaldo determinista".into(),
        created_ms: 5,
        ..Default::default()
    });
    m.night_save(&mut w, 5).unwrap();
    assert_eq!(m.workbench_load("w").unwrap(), Some(w));
}

#[test]
fn decision_enforces_cloud_base_moved_tip_rejection_and_candidate_accept_resume_fence() {
    let sha = "c".repeat(40);
    let base = "a".repeat(40);

    // 1. Candidate-only acceptance is refused when base_moved is true.
    let (m, mut w) = run(false);
    reserve(&mut w, "F1");
    m.night_save(&mut w, 3).unwrap();
    {
        let n = w.night.as_mut().unwrap();
        n.attempts[0].state = "ok".into();
        n.attempts[0].head = Some(sha.clone());
        n.candidates.push(Candidate {
            id: "C1".into(),
            track: "F1".into(),
            attempt: "A1".into(),
            sha: sha.clone(),
            stage: "reviewed".into(),
            ..Default::default()
        });
        n.tracks[0].last = Some("C1".into());
        n.tracks[0].status = "ready".into();
        n.base_moved = true;
    }
    w.status = Status::Finished;
    m.night_save(&mut w, 4).unwrap();
    let mut bad_base_moved = w.clone();
    bad_base_moved.night.as_mut().unwrap().candidates[0].stage = "accepted".into();
    refused(&m, bad_base_moved);

    // 2. Candidate-only rejection while t.last still points to c.id (without discarding track) is refused.
    let mut bad_tip_reject = w.clone();
    bad_tip_reject.night.as_mut().unwrap().candidates[0].stage = "rejected".into();
    refused(&m, bad_tip_reject);

    // 3. Candidate-only acceptance is refused on cloud grants.
    let mc = Memory::open_in_memory().unwrap();
    let mut wc = Workbench::new(
        "w",
        None,
        "repo",
        "main",
        "objetivo",
        Kind::Improve,
        Limits::default(),
        &[],
        1,
    )
    .unwrap();
    wc.night = Some(
        Night::new(
            &serde_json::json!({
                "kind": "pistas",
                "objective": "objetivo",
                "plan": ["uno", "dos"],
                "cloud": true,
                "checks": [["cargo", "test"]],
                "executors": [{"program": "agy"}]
            }),
            &base,
            &wc.limits,
            1,
            false,
        )
        .unwrap(),
    );
    mc.workbench_create(&wc, "test", 1).unwrap();
    wc.approve(2).unwrap();
    mc.night_save(&mut wc, 2).unwrap();
    reserve(&mut wc, "F1");
    mc.night_save(&mut wc, 3).unwrap();
    {
        let n = wc.night.as_mut().unwrap();
        n.attempts[0].state = "ok".into();
        n.attempts[0].head = Some(sha.clone());
        n.candidates.push(Candidate {
            id: "C1".into(),
            track: "F1".into(),
            attempt: "A1".into(),
            sha: sha.clone(),
            stage: "reviewed".into(),
            ..Default::default()
        });
        n.tracks[0].last = Some("C1".into());
        n.tracks[0].status = "ready".into();
    }
    wc.status = Status::Finished;
    mc.night_save(&mut wc, 4).unwrap();
    let mut bad_cloud = wc.clone();
    bad_cloud.night.as_mut().unwrap().candidates[0].stage = "accepted".into();
    refused(&mc, bad_cloud);

    // 4. Paused -> Running resume is fenced if any candidate has stage == "accepted",
    // even without track.status == "accepted" or integration intent.
    let (mp, mut wp) = run(false);
    reserve(&mut wp, "F1");
    mp.night_save(&mut wp, 3).unwrap();
    {
        let n = wp.night.as_mut().unwrap();
        n.attempts[0].state = "ok".into();
        n.attempts[0].head = Some(sha.clone());
        n.candidates.push(Candidate {
            id: "C1".into(),
            track: "F1".into(),
            attempt: "A1".into(),
            sha: sha.clone(),
            stage: "reviewed".into(),
            ..Default::default()
        });
        n.tracks[0].last = Some("C1".into());
        n.tracks[0].status = "ready".into();
    }
    mp.night_save(&mut wp, 4).unwrap();
    wp.pause("pausa").unwrap();
    mp.night_save(&mut wp, 5).unwrap();
    wp.night.as_mut().unwrap().candidates[0].stage = "accepted".into();
    mp.night_save(&mut wp, 6).unwrap();
    let mut bad_resume = wp.clone();
    bad_resume.resume().unwrap();
    refused(&mp, bad_resume);

    // 5. On Finished with an active integration intent, a candidate-only acceptance
    // without track.status == "accepted" is refused; matching track+candidate succeeds.
    let (mf, mut wf) = run(false);
    reserve(&mut wf, "F1");
    mf.night_save(&mut wf, 3).unwrap();
    {
        let n = wf.night.as_mut().unwrap();
        n.attempts[0].state = "ok".into();
        n.attempts[0].head = Some(sha.clone());
        n.candidates.push(Candidate {
            id: "C1".into(),
            track: "F1".into(),
            attempt: "A1".into(),
            sha: sha.clone(),
            stage: "reviewed".into(),
            ..Default::default()
        });
        n.tracks[0].last = Some("C1".into());
        n.tracks[0].status = "ready".into();
    }
    wf.status = Status::Finished;
    mf.night_save(&mut wf, 4).unwrap();
    wf.night.as_mut().unwrap().integration = Some(serde_json::json!({
        "branch": "main",
        "base": base,
        "commit": sha,
        "selected": [{"track": "F1", "attempt": "A1", "sha": sha}]
    }));
    mf.night_save(&mut wf, 5).unwrap();
    let mut partial_accept = wf.clone();
    partial_accept.night.as_mut().unwrap().candidates[0].stage = "accepted".into();
    refused(&mf, partial_accept);
    {
        let n = wf.night.as_mut().unwrap();
        n.tracks[0].status = "accepted".into();
        n.candidates[0].stage = "accepted".into();
    }
    mf.night_save(&mut wf, 6).unwrap();
    assert_eq!(mf.workbench_load("w").unwrap(), Some(wf));
}
