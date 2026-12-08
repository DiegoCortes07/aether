//! The "finished" notice for projects with verification on: held until the verdict arrives, then shown once with it.
use super::*;
use crate::model::{Agent, Kind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const T0: u64 = 1_000_000;
const PROJECT: &str = "C:\\Users\\dev\\secret\\proj";
const PLAIN: &str = "C:\\Users\\dev\\secret\\plain";
const PASSED_3: &str = "Terminó · la verificación pasó (3 tests).";
const UNVERIFIED: &str = "Terminó · sin verificar.";

struct Fake {
    in_view: AtomicBool,
    muted_until: AtomicU64,
    shown: Mutex<Vec<Toast>>,
    recorded: Mutex<Vec<(Toast, bool)>>,
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake { in_view: AtomicBool::new(false), muted_until: AtomicU64::new(0), shown: Mutex::new(vec![]), recorded: Mutex::new(vec![]) })
    }
    fn shown(&self) -> Vec<Toast> { self.shown.lock().unwrap().clone() }
    fn bodies(&self) -> Vec<String> { self.shown().into_iter().map(|t| t.body).collect() }
    fn recorded(&self) -> Vec<(Toast, bool)> { self.recorded.lock().unwrap().clone() }
}

impl Surface for Fake {
    fn in_view(&self) -> bool { self.in_view.load(Ordering::SeqCst) }
    fn muted_until_ms(&self) -> u64 { self.muted_until.load(Ordering::SeqCst) }
    fn show(&self, toast: &Toast) -> Result<(), String> { self.shown.lock().unwrap().push(toast.clone()); Ok(()) }
    fn record(&self, toast: &Toast, shown: bool) { self.recorded.lock().unwrap().push((toast.clone(), shown)); }
}

fn settings(per_hour: u32) -> NotifySettings { NotifySettings { enabled: true, per_hour } }

/// A notifier with a roomy budget where verification is on for `PROJECT` only.
fn verifying(fake: &Arc<Fake>) -> Notifier {
    let n = Notifier::new(settings(60), fake.clone() as Arc<dyn Surface>);
    n.set_verifier(Arc::new(|project: &str| project == PROJECT));
    n
}

fn event(session: &str, project: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.project = Some(project.into());
    e
}

/// A root turn that edits a file and ends at `end`, all seen at `now = end`.
fn finish_turn_at(n: &Notifier, session: &str, project: &str, end: u64) {
    n.on_event(&event(session, project, end - 5_000, Kind::Prompt), end);
    let mut edit = event(session, project, end - 3_000, Kind::ToolStart);
    edit.tool = Some("Edit".into());
    n.on_event(&edit, end);
    n.on_event(&declaration(session, project, end), end);
    n.on_event(&event(session, project, end, Kind::TurnEnd), end);
}

fn finish_turn(n: &Notifier, session: &str) { finish_turn_at(n, session, PROJECT, T0); }

fn declaration(session: &str, project: &str, ts: u64) -> AgentEvent {
    let mut e = event(session, project, ts, Kind::Message);
    e.text = Some("AETHER:TASK_DONE".into());
    e
}

#[test]
fn waits_and_undeclared_turns_never_queue_or_audit_a_completion() {
    for wait in [None, Some(Kind::SubagentStart), Some(Kind::ToolStart), Some(Kind::Message), Some(Kind::PermissionRequest)] {
        let fake = Fake::new();
        let n = verifying(&fake);
        let start = T0 - RELEVANT_MS;
        n.on_event(&event("s", PROJECT, start, Kind::Prompt), start);
        let mut edit = event("s", PROJECT, start + 1, Kind::ToolStart);
        edit.tool = Some("Edit".into());
        n.on_event(&edit, edit.ts);
        let done = declaration("s", PROJECT, T0 - 1);
        if let Some(kind) = wait {
            let mut waiting = event("s", PROJECT, T0 - 2, kind);
            waiting.call_id = Some("wait".into());
            waiting.asks = kind == Kind::Message;
            if kind == Kind::ToolStart {
                waiting.tool = Some("Bash".into());
                waiting.text = Some(r#"{"command":"npm test","run_in_background":true,"description":"Run the test suite"}"#.into());
            }
            n.on_event(&waiting, waiting.ts);
            n.on_event(&done, T0 - 1);
        }
        for ts in [T0, T0 + 1] {
            n.on_event(&event("s", PROJECT, ts, Kind::TurnEnd), ts);
        }
        if let Some(kind) = match wait {
            Some(Kind::SubagentStart) => Some(Kind::SubagentEnd),
            Some(Kind::PermissionRequest) => Some(Kind::PermissionResolved),
            _ => None,
        } {
            let mut cleared = event("s", PROJECT, T0 + 2, kind);
            cleared.call_id = Some("wait".into());
            n.on_event(&cleared, cleared.ts);
            n.on_event(&done, T0 + 3);
        }
        verdict(&n, "s", passed(), T0 + 4);
        if wait == Some(Kind::Message) {
            let expected = Toast { title: "Claude Code - proj".into(), body: PHRASE_BLOCKED.into(), grouped: 0 };
            assert_eq!(n.tick(T0 + GRACE_MS - 1), 0);
            assert_eq!(n.tick(T0 + GRACE_MS), 1, "a relevant question uses grace, not the verdict hold");
            assert_eq!(fake.shown(), vec![expected.clone()]);
            assert_eq!(fake.recorded(), vec![(expected, true)]);
        }
        assert_eq!(n.tick(T0 + HOLD_MAX_MS + GRACE_MS), 0, "{wait:?}");
        let expected = if wait == Some(Kind::Message) { 1 } else { 0 };
        assert_eq!(fake.shown().len(), expected, "{wait:?}");
        assert_eq!(fake.recorded().len(), expected, "{wait:?}");
    }
}

#[test]
fn an_explicit_short_declaration_notifies_once_then_fresh_work_can_declare_again() {
    let fake = Fake::new();
    let n = Notifier::new(settings(60), fake.clone() as Arc<dyn Surface>);
    for (index, at) in [T0, T0 + 10 * GRACE_MS].into_iter().enumerate() {
        n.on_event(&event("s", PLAIN, at - 1, Kind::Prompt), at - 1);
        let done = declaration("s", PLAIN, at);
        n.on_event(&done, at);
        n.on_event(&done, at + 1);
        n.on_event(&event("s", PLAIN, at + 2, Kind::TurnEnd), at + 2);
        assert_eq!(n.tick(at + GRACE_MS), 1);
        n.on_event(&declaration("s", PLAIN, at + GRACE_MS + 1), at + GRACE_MS + 1);
        assert_eq!(n.tick(at + 2 * GRACE_MS + 1), 0);
        let toast = Toast { title: "Claude Code - plain".into(), body: PHRASE_FINISHED.into(), grouped: 0 };
        assert_eq!(fake.shown(), vec![toast.clone(); index + 1]);
        assert_eq!(fake.recorded(), vec![(toast, true); index + 1]);
    }
}

fn verdict(n: &Notifier, session: &str, v: Verdict, now: u64) { n.on_verification(session, "claude", Some(PROJECT), v, now); }

fn passed() -> Verdict { Verdict::Passed { tests: Some(3) } }

#[test]
fn clearing_a_child_wait_never_promotes_the_blocked_declaration() {
    let fake = Fake::new();
    let n = Notifier::new(settings(60), fake.clone() as Arc<dyn Surface>);
    let mut child = event("child", PLAIN, T0 - 4, Kind::Prompt);
    child.parent_session_id = Some("root".into());
    n.on_event(&child, child.ts);
    for (ts, asks, detail) in [(T0 - 3, true, None), (T0 - 2, false, Some(crate::model::TURN_ABORTED)), (T0 - 1, false, None)] {
        let mut end = event("child", PLAIN, ts, Kind::TurnEnd);
        end.parent_session_id = Some("root".into());
        end.asks = asks;
        end.detail = detail.map(str::to_owned);
        n.on_event(&end, ts);
        n.on_event(&declaration("root", PLAIN, ts), ts);
    }
    let done = declaration("root", PLAIN, T0);
    n.on_event(&done, T0);
    let mut end = event("child", PLAIN, T0 + 1, Kind::SessionEnd);
    end.parent_session_id = child.parent_session_id;
    n.on_event(&end, end.ts);
    n.on_event(&done, T0 + 1);
    n.on_event(&event("root", PLAIN, T0 + 2, Kind::TurnEnd), T0 + 2);
    assert_eq!(n.tick(T0 + 2 * GRACE_MS), 0);
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());
    let at = T0 + 2 * GRACE_MS + 1;
    n.on_event(&declaration("root", PLAIN, at), at);
    assert_eq!(n.tick(at + GRACE_MS), 1);
    let toast = Toast { title: "Claude Code - plain".into(), body: PHRASE_FINISHED.into(), grouped: 0 };
    assert_eq!(fake.shown(), vec![toast.clone()]);
    assert_eq!(fake.recorded(), vec![(toast, true)]);
}

#[test]
fn resume_cancels_a_pending_completion_even_when_it_is_not_held() {
    for project in [PLAIN, PROJECT] {
        let fake = Fake::new();
        let n = verifying(&fake);
        finish_turn_at(&n, "s", project, T0);
        verdict(&n, "s", passed(), T0 + 1);
        n.on_event(&event("s", project, T0 + 2, Kind::Prompt), T0 + 2);
        assert_eq!(n.tick(T0 + HOLD_MAX_MS + GRACE_MS), 0, "{project}");
        assert!(fake.shown().is_empty() && fake.recorded().is_empty(), "{project}");
    }
}

#[test]
fn a_duplicate_failed_verdict_cannot_create_a_second_notice_after_settling() {
    for v in [Verdict::Failed { exit: Some(1) }, Verdict::TimedOut] {
        let fake = Fake::new();
        let n = verifying(&fake);
        finish_turn(&n, "s");
        verdict(&n, "s", v, T0 + 1);
        verdict(&n, "s", v, T0 + 2);
        assert_eq!(n.tick(T0 + 2), 1);
        assert_eq!(n.tick(T0 + HOLD_MAX_MS + GRACE_MS), 0);
        let toast = Toast { title: "Claude Code - proj".into(), body: v.phrase(true), grouped: 0 };
        assert_eq!(fake.shown(), vec![toast.clone()]);
        assert_eq!(fake.recorded(), vec![(toast, true)]);
    }
}

// ---- the verdict and its words --------------------------------------------------------------------------------

#[test]
fn a_receipt_maps_to_a_verdict_and_only_a_complete_pass_is_passed() {
    let from = Verdict::from_receipt;
    assert_eq!(from("passed", Some(0), Some(12), "partial=false"), Verdict::Passed { tests: Some(12) });
    assert_eq!(from("passed", Some(0), None, "x=1;partial=false;y=2"), Verdict::Passed { tests: None });
    assert_eq!(from("passed", Some(0), Some(12), "partial=true"), Verdict::Unverified, "a partial pass proves nothing");
    assert_eq!(from("passed", Some(0), Some(12), "garbage"), Verdict::Unverified);
    assert_eq!(from("passed", Some(0), Some(12), ""), Verdict::Unverified);
    assert_eq!(from("failed", Some(2), Some(5), "partial=false"), Verdict::Failed { exit: Some(2) });
    assert_eq!(from("failed", None, None, ""), Verdict::Failed { exit: None });
    assert_eq!(from("timeout", None, None, "partial=false"), Verdict::TimedOut);
    for other in ["not_run", "unavailable", "skipped", "", "PASSED", "whatever"] {
        assert_eq!(from(other, Some(0), Some(1), "partial=false"), Verdict::Unverified, "{other:?}");
    }
}

/// The single toast a notice carrying `verdict` produces.
fn toast_for(kind: NoticeKind, agent: &str, project: Option<&str>, verdict: Option<Verdict>) -> Toast {
    let mut notice = Notice::new("finished:s:1", kind, agent, project);
    notice.verdict = verdict;
    let mut p = Policy::new(settings(60));
    assert!(p.offer(T0, notice));
    let mut toasts = p.poll(T0 + GRACE_MS, View { in_view: false, muted_until_ms: 0 });
    assert_eq!(toasts.len(), 1, "{toasts:?}");
    toasts.remove(0)
}

#[test]
fn every_verdict_has_its_exact_phrase_and_never_the_forbidden_words() {
    let cases = [
        (Verdict::Passed { tests: Some(1) }, "Terminó · la verificación pasó (1 test)."),
        (Verdict::Passed { tests: Some(0) }, "Terminó · la verificación pasó (0 tests)."),
        (Verdict::Passed { tests: Some(42) }, "Terminó · la verificación pasó (42 tests)."),
        (Verdict::Passed { tests: None }, "Terminó · la verificación pasó."),
        (Verdict::Failed { exit: Some(101) }, "Terminó · la verificación falló (exit 101)."),
        (Verdict::Failed { exit: Some(-1) }, "Terminó · la verificación falló (exit -1)."),
        (Verdict::Failed { exit: None }, "Terminó · la verificación falló (exit ?)."),
        (Verdict::TimedOut, "Terminó · la verificación superó el tiempo límite."),
        (Verdict::Unverified, UNVERIFIED),
    ];
    for (v, phrase) in cases {
        for kind in [NoticeKind::Finished, NoticeKind::Red] {
            let toast = toast_for(kind, "claude", Some(PROJECT), Some(v));
            assert_eq!((toast.title.as_str(), toast.body.as_str()), ("Claude Code - proj", phrase), "{v:?} {kind:?}");
            for text in [&toast.title, &toast.body] {
                assert!(!text.contains("Tests OK") && !text.contains("Completado"), "{text}");
            }
        }
    }
}

#[test]
fn the_verdict_toast_keeps_the_title_rules_and_the_folded_suffix() {
    let long = "x".repeat(100);
    let long_path = format!("/work/{long}");
    let toast = toast_for(NoticeKind::Finished, "codex", Some(&long_path), Some(Verdict::Unverified));
    assert_eq!(toast.title, format!("Codex - {}", &long[..40]));
    let toast = toast_for(NoticeKind::Finished, "gemini", None, Some(passed()));
    assert_eq!((toast.title.as_str(), toast.body.as_str()), ("Agente", PASSED_3));
    let toast = toast_for(NoticeKind::Finished, "claude", Some("C:\\Users\\dev\\secret\\proj\\"), Some(Verdict::TimedOut));
    assert_eq!(toast.title, "Claude Code - proj");

    // "(+N más)" still follows the verdict phrase
    let mut p = Policy::new(settings(1));
    for id in ["a", "b"] {
        let mut notice = Notice::new(id, NoticeKind::Red, "claude", Some(PROJECT));
        notice.verdict = Some(Verdict::Failed { exit: Some(1) });
        assert!(p.offer(T0, notice));
    }
    assert_eq!(p.poll(T0 + GRACE_MS, View { in_view: false, muted_until_ms: 0 }).len(), 1);
    let mut next = Notice::new("c", NoticeKind::Red, "claude", Some(PROJECT));
    next.verdict = Some(Verdict::Failed { exit: Some(1) });
    assert!(p.offer(T0 + HOUR_MS, next));
    let later = p.poll(T0 + HOUR_MS + GRACE_MS, View { in_view: false, muted_until_ms: 0 });
    assert_eq!(later[0].body, "Terminó · la verificación falló (exit 1). (+1 más)");
}

// ---- which projects hold ---------------------------------------------------------------------------------------

#[test]
fn a_project_without_verification_keeps_the_old_finished_toast() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn_at(&n, "s1", PLAIN, T0);
    assert_eq!(n.tick(T0 + GRACE_MS - 1), 0);
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    let shown = fake.shown();
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code - plain", PHRASE_FINISHED));
    assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)]);
    assert_eq!(n.tick(T0 + 2 * GRACE_MS), 0);

    let fake = Fake::new();
    let n = Notifier::new(settings(60), fake.clone() as Arc<dyn Surface>);
    finish_turn(&n, "s1");
    assert_eq!(n.tick(T0 + GRACE_MS), 1, "no verifier set: as before");
    assert_eq!(fake.bodies(), vec![PHRASE_FINISHED.to_string()]);
    verdict(&n, "s1", passed(), T0 + GRACE_MS + 1);
    assert_eq!(n.tick(T0 + 10 * GRACE_MS), 0, "a verdict changes nothing without verification");
}

#[test]
fn a_verifying_project_shows_nothing_until_the_verdict_and_then_one_audited_toast() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn(&n, "s1");
    assert_eq!(n.tick(T0 + GRACE_MS), 0, "held past the grace");
    assert_eq!(n.tick(T0 + 19 * 60_000), 0, "held for minutes");
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());

    let at = T0 + 19 * 60_000;
    verdict(&n, "s1", passed(), at);
    assert_eq!(n.tick(at), 1, "due in the next tick");
    let shown = fake.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code - proj", PASSED_3));
    assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)]);
    assert_eq!(n.tick(at + 2 * GRACE_MS), 0);
    assert_eq!(n.tick(T0 + HOLD_MAX_MS + 1), 0, "the hold limit does not fire a second toast");
}

#[test]
fn a_failed_or_timed_out_verdict_is_red_and_gets_through_an_exhausted_routine_budget() {
    let exhausted = |fake: &Arc<Fake>| {
        let n = Notifier::new(settings(3), fake.clone() as Arc<dyn Surface>);
        n.set_verifier(Arc::new(|project: &str| project == PROJECT));
        finish_turn_at(&n, "f1", PLAIN, T0);
        finish_turn_at(&n, "f2", PLAIN, T0);
        finish_turn(&n, "v1");
        assert_eq!(n.tick(T0 + GRACE_MS), 2, "the routine cap of a budget of 3 is spent");
        n
    };

    let fake = Fake::new();
    let n = exhausted(&fake);
    verdict(&n, "v1", passed(), T0 + GRACE_MS + 1);
    assert_eq!(n.tick(T0 + GRACE_MS + 1), 0, "a pass is routine and held back");
    assert_eq!(fake.shown().len(), 2);

    for (v, phrase) in [
        (Verdict::Failed { exit: Some(1) }, "Terminó · la verificación falló (exit 1)."),
        (Verdict::TimedOut, "Terminó · la verificación superó el tiempo límite."),
    ] {
        let fake = Fake::new();
        let n = exhausted(&fake);
        verdict(&n, "v1", v, T0 + GRACE_MS + 1);
        assert_eq!(n.tick(T0 + GRACE_MS + 1), 1, "{v:?} is red");
        let shown = fake.shown();
        assert_eq!(shown.len(), 3);
        assert_eq!((shown[2].title.as_str(), shown[2].body.as_str()), ("Claude Code - proj", phrase));
        assert_eq!(fake.recorded().len(), 3);
    }
}

// ---- verdicts without a held notice -----------------------------------------------------------------------------

#[test]
fn a_pass_for_a_session_with_nothing_held_shows_nothing() {
    let fake = Fake::new();
    let n = verifying(&fake);
    verdict(&n, "ghost", passed(), T0);
    verdict(&n, "ghost", Verdict::Unverified, T0);
    assert_eq!(n.tick(T0 + HOLD_MAX_MS + 10 * GRACE_MS), 0);
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());
}

#[test]
fn a_failure_for_a_session_with_nothing_held_offers_one_fresh_red_toast() {
    for (v, phrase) in [
        (Verdict::Failed { exit: Some(1) }, "La verificación falló (exit 1)."),
        (Verdict::Failed { exit: None }, "La verificación falló (exit ?)."),
        (Verdict::TimedOut, "La verificación superó el tiempo límite."),
    ] {
        let fake = Fake::new();
        let n = verifying(&fake);
        n.on_verification("ghost", "codex", Some(PROJECT), v, T0);
        assert_eq!(n.tick(T0 + GRACE_MS - 1), 0, "{v:?}: the usual grace");
        assert_eq!(n.tick(T0 + GRACE_MS), 1);
        let shown = fake.shown();
        assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Codex - proj", phrase));
        assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)]);

        n.on_verification("ghost", "codex", Some(PROJECT), v, T0 + 10_000);
        assert_eq!(n.tick(T0 + 20_000), 0, "{v:?}: the same verdict twice is one toast");
        assert_eq!(fake.shown().len(), 1);
    }
}

// ---- one toast per turn ---------------------------------------------------------------------------------------

#[test]
fn an_unverified_verdict_says_so_once_however_many_callbacks_report_it() {
    for source in ["not_run", "unavailable", "skipped", "failed-before-saving"] {
        let fake = Fake::new();
        let n = verifying(&fake);
        finish_turn(&n, "s1");
        let v = Verdict::from_receipt(source, None, None, "");
        verdict(&n, "s1", v, T0 + 5_000);
        verdict(&n, "s1", v, T0 + 5_000); // the job-finished callback right after the receipt one
        assert_eq!(n.tick(T0 + 5_000), 1, "{source}");
        assert_eq!(fake.bodies(), vec![UNVERIFIED.to_string()], "{source}");
        assert_eq!(fake.shown()[0].title, "Claude Code - proj");
        verdict(&n, "s1", v, T0 + 6_000);
        verdict(&n, "s1", passed(), T0 + 6_000);
        assert_eq!(n.tick(T0 + 6_000 + 2 * GRACE_MS), 0, "{source}: never a second toast for the turn");
        assert_eq!(fake.recorded().len(), 1);
    }
}

#[test]
fn without_any_verdict_the_toast_comes_exactly_at_the_hold_limit() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn(&n, "s1");
    assert_eq!(n.tick(T0 + HOLD_MAX_MS - 1), 0, "not a millisecond before");
    assert!(fake.shown().is_empty());
    assert_eq!(n.tick(T0 + HOLD_MAX_MS), 1);
    let shown = fake.shown();
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code - proj", UNVERIFIED));
    assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)]);
    assert_eq!(n.tick(T0 + HOLD_MAX_MS + 1), 0);
    verdict(&n, "s1", passed(), T0 + HOLD_MAX_MS + 2);
    assert_eq!(n.tick(T0 + HOLD_MAX_MS + 3), 0, "a late verdict adds nothing");
}

// ---- the session resumes before the verdict -------------------------------------------------------------------

#[test]
fn a_root_event_after_the_declaration_cancels_the_held_notice() {
    for kind in [Kind::Prompt, Kind::ModelCall, Kind::Reasoning, Kind::Message, Kind::ToolStart, Kind::SubagentStart, Kind::PermissionRequest] {
        let fake = Fake::new();
        let n = verifying(&fake);
        finish_turn(&n, "s1");
        assert_eq!(n.tick(T0 + 500), 0);
        n.on_event(&event("s1", PROJECT, T0 + 1_000, kind), T0 + 1_000);
        assert_eq!(n.tick(T0 + 1_000), 0, "{kind:?}");
        verdict(&n, "s1", passed(), T0 + 2_000);
        assert_eq!(n.tick(T0 + HOLD_MAX_MS + 1), 0, "{kind:?}: no delayed completion");
        assert!(fake.shown().is_empty() && fake.recorded().is_empty(), "{kind:?}");
    }
}

#[test]
fn events_that_are_not_a_root_resume_of_the_same_session_keep_the_notice_held() {
    let mut sub_session = event("s1", PROJECT, T0 + 1_000, Kind::Prompt);
    sub_session.parent_session_id = Some("parent".into());
    let mut with_actor = event("s1", PROJECT, T0 + 1_000, Kind::ToolStart);
    with_actor.actor = Some("sdd-apply".into());
    let mut with_actor_id = event("s1", PROJECT, T0 + 1_000, Kind::SubagentStart);
    with_actor_id.actor_id = Some("a1".into());
    let mut sub_permission = event("s1", PROJECT, T0 + 1_000, Kind::PermissionRequest);
    sub_permission.parent_session_id = Some("parent".into());
    let ignored = [
        ("sub-agent session", sub_session),
        ("actor", with_actor),
        ("actor id", with_actor_id),
        ("sub-agent permission", sub_permission),
        ("other session", event("s2", PROJECT, T0 + 1_000, Kind::Prompt)),
        ("same instant", event("s1", PROJECT, T0, Kind::Prompt)),
        ("before the turn end", event("s1", PROJECT, T0 - 1, Kind::ToolStart)),
        ("turn end", event("s1", PROJECT, T0 + 1_000, Kind::TurnEnd)),
        ("tool end", event("s1", PROJECT, T0 + 1_000, Kind::ToolEnd)),
    ];
    for (what, e) in ignored {
        let fake = Fake::new();
        let n = verifying(&fake);
        finish_turn(&n, "s1");
        n.on_event(&e, T0 + 1_000);
        assert_eq!(n.tick(T0 + 10 * 60_000), 0, "{what} must not release the notice");
        assert!(fake.shown().is_empty(), "{what}");
        verdict(&n, "s1", passed(), T0 + 10 * 60_000);
        assert_eq!(n.tick(T0 + 10 * 60_000), 1, "{what}: still held, so the verdict settles it");
        assert_eq!(fake.bodies(), vec![PASSED_3.to_string()], "{what}");
    }
}

#[test]
fn two_turns_before_any_verdict_give_each_turn_at_most_one_toast() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn(&n, "s1");
    // Turn 2's prompt invalidates turn 1's pending completion.
    finish_turn_at(&n, "s1", PROJECT, T0 + 120_000);
    assert_eq!(n.tick(T0 + 130_000), 0, "turn 1 was canceled");
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());

    verdict(&n, "s1", passed(), T0 + 130_000);
    assert_eq!(n.tick(T0 + 130_000), 1, "the verdict settles the newest turn only");
    assert_eq!(fake.bodies(), vec![PASSED_3.to_string()]);
    verdict(&n, "s1", passed(), T0 + 140_000);
    assert_eq!(n.tick(T0 + HOLD_MAX_MS * 2), 0, "nothing else is held");
    assert_eq!(fake.recorded().len(), 1);
}

// ---- dropped notices and unrelated verdicts ---------------------------------------------------------------------

#[test]
fn a_held_notice_is_dropped_like_any_other_when_notifications_are_off_in_view_or_muted() {
    let late = T0 + 10 * 60_000;
    let steps: [(&str, Box<dyn Fn(&Notifier, &Fake)>, Box<dyn Fn(&Notifier, &Fake)>); 3] = [
        ("disabled", Box::new(|n, _| n.set_settings(NotifySettings { enabled: false, per_hour: 60 })), Box::new(|n, _| n.set_settings(settings(60)))),
        ("in view", Box::new(|_, f| f.in_view.store(true, Ordering::SeqCst)), Box::new(|_, f| f.in_view.store(false, Ordering::SeqCst))),
        ("muted", Box::new(move |_, f| f.muted_until.store(late + HOUR_MS, Ordering::SeqCst)), Box::new(|_, f| f.muted_until.store(0, Ordering::SeqCst))),
    ];
    for (what, block, unblock) in steps {
        let fake = Fake::new();
        let n = verifying(&fake);
        finish_turn(&n, "s1");
        block(&n, &fake);
        verdict(&n, "s1", passed(), late);
        assert_eq!(n.tick(late), 0, "{what}");
        assert!(fake.shown().is_empty() && fake.recorded().is_empty(), "{what}");

        unblock(&n, &fake);
        assert_eq!(n.tick(late + HOLD_MAX_MS), 0, "{what}: the dropped notice does not come back");

        // nothing is stuck: the next turn of the same session is held and settled normally
        let next = late + 2 * HOLD_MAX_MS;
        finish_turn_at(&n, "s1", PROJECT, next);
        assert_eq!(n.tick(next + GRACE_MS), 0, "{what}: held again");
        verdict(&n, "s1", Verdict::Failed { exit: Some(2) }, next + GRACE_MS);
        assert_eq!(n.tick(next + GRACE_MS), 1, "{what}");
        assert_eq!(fake.bodies(), vec!["Terminó · la verificación falló (exit 2).".to_string()], "{what}");
    }
}

#[test]
fn a_verdict_only_settles_its_own_session_and_only_while_the_notice_is_held() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn(&n, "s1");
    verdict(&n, "s2", passed(), T0 + 1_000);
    verdict(&n, "", passed(), T0 + 1_000);
    assert_eq!(n.tick(T0 + 1_000), 0, "another session's verdict does not settle s1");
    verdict(&n, "s1", passed(), T0 + 2_000);
    assert_eq!(n.tick(T0 + 2_000), 1);
    assert_eq!(fake.bodies(), vec![PASSED_3.to_string()]);

    verdict(&n, "s1", Verdict::Passed { tests: Some(9) }, T0 + 3_000);
    verdict(&n, "s1", Verdict::Unverified, T0 + 3_000);
    assert_eq!(n.tick(T0 + 3_000 + 2 * GRACE_MS), 0, "the toast was already shown");
    assert_eq!(fake.shown().len(), 1);
    assert_eq!(fake.recorded().len(), 1);
}

#[test]
fn a_verdict_with_empty_strings_never_panics() {
    let fake = Fake::new();
    let n = verifying(&fake);
    for v in [passed(), Verdict::Failed { exit: None }, Verdict::TimedOut, Verdict::Unverified] {
        n.on_verification("", "", None, v, T0);
        n.on_verification("", "", Some(""), v, T0);
    }
    n.tick(T0 + HOLD_MAX_MS);
    for toast in fake.shown() {
        assert!(!toast.title.is_empty() && !toast.body.is_empty(), "{toast:?}");
    }
}

#[test]
fn the_same_failure_in_a_later_turn_of_the_same_session_toasts_again() {
    let fake = Fake::new();
    let n = verifying(&fake);
    let v = Verdict::Failed { exit: Some(1) };
    n.on_verification("ghost", "codex", Some(PROJECT), v, T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    // two minutes later it is another turn that failed the same way: the user must hear about it too
    n.on_verification("ghost", "codex", Some(PROJECT), v, T0 + 120_000);
    assert_eq!(n.tick(T0 + 120_000 + GRACE_MS), 1, "a repeat inside the same minute is one toast, a failure of a later turn is another");
    assert_eq!(fake.shown().len(), 2);
    n.on_verification("ghost", "codex", Some(PROJECT), v, T0 + 120_000 + 5_000);
    assert_eq!(n.tick(T0 + 120_000 + 5_000 + GRACE_MS), 0, "and the double report of that second one is still ignored");
}

// ---- gaps found by mutation ----------------------------------------------------------------------------------

#[test]
fn two_held_notices_of_one_session_are_settled_by_the_newest_and_the_older_one_never_shows() {
    let mut p = Policy::new(settings(60));
    let view = View { in_view: false, muted_until_ms: 0 };
    assert!(p.offer_held(T0, Notice::new("finished:s1:100", NoticeKind::Finished, "claude", Some(PROJECT))));
    assert!(!p.offer_held(T0, Notice::new("finished:s1:100", NoticeKind::Finished, "claude", Some(PROJECT))), "the same turn end twice is one notice");
    assert!(p.offer_held(T0, Notice::new("finished:s1:200", NoticeKind::Finished, "claude", Some(PROJECT))));
    assert!(p.settle("s1", passed(), T0 + 10));
    let toasts = p.poll(T0 + 10, view);
    assert_eq!(toasts.len(), 1, "one toast for the newest turn");
    assert_eq!(toasts[0].body, PASSED_3);
    assert!(p.poll(T0 + HOLD_MAX_MS + 1, view).is_empty(), "the older turn was dropped, not released later");
    assert!(!p.settle("s1", Verdict::Unverified, T0 + 20), "and nothing is held any more for the session");
}

#[test]
fn a_verdict_after_the_held_notice_was_settled_is_a_new_report_not_a_second_settlement() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn(&n, "s1");
    verdict(&n, "s1", passed(), T0 + 1);
    assert_eq!(n.tick(T0 + 1), 1);
    verdict(&n, "s1", Verdict::Failed { exit: Some(7) }, T0 + 5_000);
    assert_eq!(n.tick(T0 + 5_000 + GRACE_MS), 1, "a failure that comes later is heard");
    assert_eq!(fake.bodies(), vec![PASSED_3.to_string(), "La verificación falló (exit 7).".to_string()]);
}

#[test]
fn a_failed_verdict_after_resume_cancels_completion_is_still_heard() {
    let fake = Fake::new();
    let n = verifying(&fake);
    finish_turn(&n, "s1");
    n.on_event(&event("s1", PROJECT, T0 + 10_000, Kind::Prompt), T0 + 10_000);
    assert_eq!(n.tick(T0 + 10_000), 0);
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());
    verdict(&n, "s1", Verdict::Failed { exit: Some(2) }, T0 + 20_000);
    assert_eq!(n.tick(T0 + 20_000 + GRACE_MS), 1, "nothing is held, so this failure is its own report");
    assert_eq!(fake.bodies(), vec!["La verificación falló (exit 2).".to_string()]);
    assert_eq!(fake.recorded(), vec![(fake.shown()[0].clone(), true)]);
}

#[test]
fn the_same_failure_exactly_one_window_later_is_another_turn() {
    let fake = Fake::new();
    let n = verifying(&fake);
    let v = Verdict::Failed { exit: Some(1) };
    n.on_verification("ghost", "codex", Some(PROJECT), v, T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    n.on_verification("ghost", "codex", Some(PROJECT), v, T0 + SAME_VERDICT_MS - 1);
    assert_eq!(n.tick(T0 + SAME_VERDICT_MS - 1 + GRACE_MS), 0, "one millisecond short of the window is the same report");
    n.on_verification("ghost", "codex", Some(PROJECT), v, T0 + SAME_VERDICT_MS);
    assert_eq!(n.tick(T0 + SAME_VERDICT_MS + GRACE_MS), 1, "at the window it is another turn");
}

#[test]
fn failures_of_two_sessions_at_the_same_time_are_two_reports() {
    let fake = Fake::new();
    let n = verifying(&fake);
    let v = Verdict::Failed { exit: Some(1) };
    n.on_verification("ghost-a", "codex", Some(PROJECT), v, T0);
    n.on_verification("ghost-b", "claude", Some(PROJECT), v, T0 + 1);
    assert_eq!(n.tick(T0 + 1 + GRACE_MS), 2);
}

#[test]
fn a_fresh_failure_is_red_even_when_the_routine_budget_is_spent() {
    let fake = Fake::new();
    let n = Notifier::new(settings(3), fake.clone() as Arc<dyn Surface>);
    n.set_verifier(Arc::new(|project: &str| project == PROJECT));
    finish_turn_at(&n, "f1", PLAIN, T0);
    finish_turn_at(&n, "f2", PLAIN, T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 2, "the routine cap of a budget of 3 is spent");
    n.on_verification("ghost", "codex", Some(PROJECT), Verdict::Failed { exit: Some(1) }, T0 + GRACE_MS);
    assert_eq!(n.tick(T0 + 2 * GRACE_MS), 1, "a red toast always finds a slot");
}

#[test]
fn a_turn_that_ends_without_a_known_project_is_not_held() {
    let fake = Fake::new();
    let n = verifying(&fake);
    let bare = |ts: u64, kind: Kind| AgentEvent::new(Agent::Claude, "s1", ts, kind);
    let mut edit = bare(T0 - 3_000, Kind::ToolStart);
    edit.tool = Some("Edit".into());
    n.on_event(&bare(T0 - 5_000, Kind::Prompt), T0);
    n.on_event(&edit, T0);
    let mut done = bare(T0, Kind::Message);
    done.text = Some("AETHER:TASK_DONE".into());
    n.on_event(&done, T0);
    n.on_event(&bare(T0, Kind::TurnEnd), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 1, "nobody knows whether this project is verified: the usual toast, on time");
    assert_eq!(fake.bodies(), vec![PHRASE_FINISHED.to_string()]);
}
