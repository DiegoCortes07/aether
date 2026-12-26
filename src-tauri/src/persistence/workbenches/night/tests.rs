use super::super::{Memory, Status, Workbench, KEEP_FINAL};
use crate::aether::workbench::{night::*, Kind, Limits};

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
