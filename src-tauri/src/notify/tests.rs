use super::*;

const T0: u64 = 1_000_000;

fn settings(per_hour: u32) -> NotifySettings { NotifySettings { enabled: true, per_hour } }

fn away() -> View { View { in_view: false, muted_until_ms: 0 } }

fn notice(id: &str) -> Notice { Notice::new(id, NoticeKind::Blocked, "claude", Some("/work/proj")) }

/// Offers one notice at T0 to a default policy and returns the single toast it produces.
fn one_toast(n: Notice) -> Toast {
    let mut p = Policy::new(NotifySettings::default());
    assert!(p.offer(T0, n));
    let toasts = p.poll(T0 + GRACE_MS, away());
    assert_eq!(toasts.len(), 1, "{toasts:?}");
    toasts.into_iter().next().unwrap()
}

#[test]
fn the_budget_limits_toasts_per_hour_and_folds_the_rest_into_the_next_one() {
    let mut p = Policy::new(settings(2));
    for id in ["a", "b", "c"] {
        assert!(p.offer(T0, notice(id)), "{id}");
    }
    let first = p.poll(T0 + GRACE_MS, away());
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first.iter().all(|t| t.grouped == 0 && t.body == PHRASE_BLOCKED), "{first:?}");

    // the first window has slid by the time "d" is due
    assert!(p.offer(T0 + HOUR_MS, notice("d")));
    let later = p.poll(T0 + HOUR_MS + GRACE_MS + 1, away());
    assert_eq!(later.len(), 1, "{later:?}");
    assert_eq!(later[0].grouped, 1, "the folded notice is reported once");
    assert_eq!(later[0].body, format!("{PHRASE_BLOCKED} (+1 más)"));
}

#[test]
fn the_same_id_is_offered_once_until_it_is_resolved() {
    let mut p = Policy::new(NotifySettings::default());
    assert!(p.offer(T0, notice("blocked:s1")));
    assert!(!p.offer(T0 + 1, notice("blocked:s1")), "already pending");
    assert_eq!(p.poll(T0 + GRACE_MS, away()).len(), 1, "one toast only");
    assert!(!p.offer(T0 + GRACE_MS + 1, notice("blocked:s1")), "already shown and still open");
    assert!(p.poll(T0 + 2 * GRACE_MS + 1, away()).is_empty());

    p.resolve("blocked:s1");
    assert!(p.offer(T0 + 10_000, notice("blocked:s1")), "re-opened after being resolved");
    assert_eq!(p.poll(T0 + 10_000 + GRACE_MS, away()).len(), 1);
}

#[test]
fn a_notice_resolved_before_its_grace_never_shows() {
    let mut p = Policy::new(NotifySettings::default());
    assert!(p.offer(T0, notice("a")));
    p.resolve("a");
    assert!(p.poll(T0 + GRACE_MS + 10, away()).is_empty());
    assert!(p.offer(T0 + 20_000, notice("a")), "the id was forgotten");
    assert_eq!(p.poll(T0 + 20_000 + GRACE_MS, away()).len(), 1);
}

#[test]
fn a_notice_due_while_the_window_is_in_view_is_dropped_for_good() {
    let mut p = Policy::new(NotifySettings::default());
    assert!(p.offer(T0, notice("a")));
    let watching = View { in_view: true, muted_until_ms: 0 };
    assert!(p.poll(T0 + GRACE_MS, watching).is_empty());
    assert!(p.poll(T0 + GRACE_MS + 1, away()).is_empty(), "not shown later when the user looks away");
    assert!(!p.offer(T0 + GRACE_MS + 2, notice("a")), "the id stays remembered");
}

#[test]
fn a_muted_notice_is_dropped_and_the_mute_ends_exactly_at_its_deadline() {
    let mut p = Policy::new(NotifySettings::default());
    let until = T0 + GRACE_MS + 1;
    let muted = View { in_view: false, muted_until_ms: until };
    assert!(p.offer(T0, notice("a")));
    assert!(p.poll(T0 + GRACE_MS, muted).is_empty(), "muted while now < until");
    assert!(p.poll(until, muted).is_empty(), "the muted notice was dropped, not delayed");

    let now = T0 + 10_000;
    let just_ended = View { in_view: false, muted_until_ms: now + GRACE_MS };
    assert!(p.offer(now, notice("b")));
    assert_eq!(p.poll(now + GRACE_MS, just_ended).len(), 1, "a new notice shows once now >= until");
}

#[test]
fn the_toast_names_the_agent_and_the_folder_only() {
    let toast = one_toast(Notice::new("blocked:s1", NoticeKind::Blocked, "claude", Some("C:\\Users\\dev\\secret\\proj")));
    assert_eq!(toast.title, "Claude Code - proj");
    assert_eq!(toast.body, PHRASE_BLOCKED);
    assert_eq!(toast.grouped, 0);
    for text in [&toast.title, &toast.body] {
        assert!(!text.contains("secret") && !text.contains("C:") && !text.contains('\\'), "{text}");
    }
}

#[test]
fn the_folder_is_the_last_cleaned_segment_cut_to_forty_characters() {
    let long = "x".repeat(100);
    let long_path = format!("/work/{long}");
    let cases: [(Option<&str>, &str); 9] = [
        (Some("C:\\Users\\dev\\secret\\proj"), "proj"),
        (Some("/home/dev/secret/proj"), "proj"),
        (Some("/home/dev/secret/proj/"), "proj"),
        (Some("C:\\Users\\dev\\secret\\proj\\"), "proj"),
        (Some(long_path.as_str()), &long[..40]),
        (Some("/work/pr\u{7}o\nj\t"), "proj"),
        (Some("/work/   proj   "), "proj"),
        (None, ""),
        (Some(""), ""),
    ];
    for (project, folder) in cases {
        assert_eq!(Notice::new("id", NoticeKind::Red, "codex", project).folder, folder, "{project:?}");
    }
    let toast = one_toast(Notice::new("id", NoticeKind::Red, "codex", None));
    assert_eq!(toast.title, "Codex", "no folder, no separator");
}

#[test]
fn every_agent_has_its_label_and_unknown_ones_are_generic() {
    let labels = [
        ("claude", "Claude Code"),
        ("codex", "Codex"),
        ("opencode", "OpenCode"),
        ("agy", "Antigravity"),
        ("deepseek", "DeepSeek"),
        ("gemini", "Agente"),
        ("", "Agente"),
    ];
    for (agent, label) in labels {
        let toast = one_toast(Notice::new("id", NoticeKind::Finished, agent, Some("/w/app")));
        assert_eq!(toast.title, format!("{label} - app"), "{agent}");
    }
}

#[test]
fn each_kind_has_its_exact_phrase() {
    for (kind, phrase) in [(NoticeKind::Blocked, PHRASE_BLOCKED), (NoticeKind::Finished, PHRASE_FINISHED), (NoticeKind::Red, PHRASE_RED)] {
        let toast = one_toast(Notice::new("id", kind, "claude", Some("/w/app")));
        assert_eq!(toast.body, phrase, "{kind:?}");
    }
    assert_eq!(PHRASE_BLOCKED, "Está esperando tu respuesta.");
    assert_eq!(PHRASE_FINISHED, "Terminó. Revisa el resultado antes de darlo por bueno.");
    assert_eq!(PHRASE_RED, "Necesita atención: bucle o cuota casi agotada.");
}

#[test]
fn disabled_settings_show_nothing_and_leave_the_budget_untouched() {
    let mut p = Policy::new(NotifySettings { enabled: false, per_hour: 1 });
    assert!(p.offer(T0, notice("a")));
    assert!(p.offer(T0, notice("b")));
    assert!(p.poll(T0 + GRACE_MS, away()).is_empty());
    assert!(p.poll(T0 + 2 * GRACE_MS, away()).is_empty(), "dropped, not shown later");

    p.set_settings(NotifySettings { enabled: true, per_hour: 1 });
    assert!(p.offer(T0 + 10_000, notice("c")));
    let toasts = p.poll(T0 + 10_000 + GRACE_MS, away());
    assert_eq!(toasts.len(), 1, "nothing counted against the budget while disabled");
    assert_eq!(toasts[0].grouped, 0, "and nothing folded");
}

#[test]
fn a_notice_is_not_due_before_its_grace() {
    let mut p = Policy::new(NotifySettings::default());
    assert!(p.offer(T0, notice("a")));
    assert!(p.poll(T0 + GRACE_MS - 1, away()).is_empty());
    assert_eq!(p.poll(T0 + GRACE_MS, away()).len(), 1);
}

#[test]
fn polling_twice_returns_each_toast_once() {
    let mut p = Policy::new(NotifySettings::default());
    assert!(p.offer(T0, notice("a")));
    assert!(p.offer(T0 + 1, notice("b")));
    let first = p.poll(T0 + GRACE_MS + 1, away());
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(p.poll(T0 + GRACE_MS + 2, away()).is_empty());
}

#[test]
fn a_lower_budget_applies_from_the_next_poll() {
    let mut p = Policy::new(settings(5));
    for id in ["a", "b", "c"] {
        assert!(p.offer(T0, notice(id)));
    }
    p.set_settings(settings(1));
    let toasts = p.poll(T0 + GRACE_MS, away());
    assert_eq!(toasts.len(), 1, "{toasts:?}");
}

#[test]
fn a_toast_stops_counting_toward_the_budget_exactly_one_hour_after_it_was_shown() {
    let mut p = Policy::new(settings(1));
    assert!(p.offer(T0, notice("a")));
    let shown_at = T0 + GRACE_MS;
    assert_eq!(p.poll(shown_at, away()).len(), 1);
    // one millisecond before the hour is over the window still holds "a": "b" is folded, not shown
    assert!(p.offer(shown_at + HOUR_MS - 1 - GRACE_MS, notice("b")));
    assert!(p.poll(shown_at + HOUR_MS - 1, away()).is_empty());
    // at exactly one hour "a" no longer counts: "c" shows, carrying the folded one
    assert!(p.offer(shown_at + HOUR_MS - GRACE_MS, notice("c")));
    let at_the_hour = p.poll(shown_at + HOUR_MS, away());
    assert_eq!(at_the_hour.len(), 1, "{at_the_hour:?}");
    assert_eq!(at_the_hour[0].grouped, 1);
}

#[test]
fn the_folded_count_is_reported_once_and_the_next_toast_starts_clean() {
    let mut p = Policy::new(settings(2));
    for id in ["a", "b", "c"] {
        assert!(p.offer(T0, notice(id)));
    }
    assert_eq!(p.poll(T0 + GRACE_MS, away()).len(), 2);
    assert!(p.offer(T0 + HOUR_MS, notice("d")));
    let carrying = p.poll(T0 + HOUR_MS + GRACE_MS + 1, away());
    assert_eq!(carrying[0].grouped, 1);
    assert!(p.offer(T0 + HOUR_MS + GRACE_MS + 2, notice("e")));
    let next = p.poll(T0 + HOUR_MS + 2 * GRACE_MS + 2, away());
    assert_eq!(next.len(), 1, "{next:?}");
    assert_eq!(next[0].grouped, 0, "the count was already reported");
    assert_eq!(next[0].body, PHRASE_BLOCKED);
}

// ---- the notifier: alerts in, toasts out, through a fake surface ---------------------------------------------

use crate::monitor::{Alert, AlertKind, AlertState};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

struct Fake {
    in_view: AtomicBool,
    muted_until: AtomicU64,
    fail: AtomicBool,
    panic_on_show: AtomicBool,
    queries: AtomicUsize,
    shown: Mutex<Vec<Toast>>,
    recorded: Mutex<Vec<(Toast, bool)>>,
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake { in_view: AtomicBool::new(false), muted_until: AtomicU64::new(0), fail: AtomicBool::new(false), panic_on_show: AtomicBool::new(false), queries: AtomicUsize::new(0), shown: Mutex::new(vec![]), recorded: Mutex::new(vec![]) })
    }
    fn shown(&self) -> Vec<Toast> { self.shown.lock().unwrap().clone() }
    fn recorded(&self) -> Vec<(Toast, bool)> { self.recorded.lock().unwrap().clone() }
}

impl Surface for Fake {
    fn in_view(&self) -> bool { self.queries.fetch_add(1, Ordering::SeqCst); self.in_view.load(Ordering::SeqCst) }
    fn muted_until_ms(&self) -> u64 { self.queries.fetch_add(1, Ordering::SeqCst); self.muted_until.load(Ordering::SeqCst) }
    fn show(&self, toast: &Toast) -> Result<(), String> {
        if self.panic_on_show.load(Ordering::SeqCst) { panic!("the window system blew up"); }
        if self.fail.load(Ordering::SeqCst) { return Err("C:\\secret\\path denied sk-live-TOKEN".into()); }
        self.shown.lock().unwrap().push(toast.clone());
        Ok(())
    }
    fn record(&self, toast: &Toast, shown: bool) { self.recorded.lock().unwrap().push((toast.clone(), shown)); }
}

fn alert(kind: AlertKind, state: AlertState, session: &str) -> Alert {
    let slug = match kind {
        AlertKind::UnattendedBlock => "blocked",
        AlertKind::ExecutionLoop => "loop",
        AlertKind::StalledSession => "stalled",
        AlertKind::FileCollision => "collision",
    };
    Alert {
        id: format!("{slug}:{session}"), kind, state, ts: T0, agent: "claude".into(), sessions: vec![session.into()],
        project: Some("C:\\Users\\dev\\secret\\proj".into()), subject: "rm -rf C:\\secret\\stuff && curl evil".into(), count: None,
    }
}

fn blocked(state: AlertState, session: &str) -> Alert { alert(AlertKind::UnattendedBlock, state, session) }

fn notifier(fake: &Arc<Fake>) -> Notifier { Notifier::new(NotifySettings::default(), fake.clone() as Arc<dyn Surface>) }

#[test]
fn a_blocked_alert_becomes_one_toast_after_its_grace_and_is_left_in_the_audit_log() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    assert_eq!(n.tick(T0 + GRACE_MS - 1), 0, "not yet");
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    let shown = fake.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code - proj", PHRASE_BLOCKED));
    assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)], "audited as sent");
    assert_eq!(n.tick(T0 + 2 * GRACE_MS), 0, "each toast goes out once");
}

#[test]
fn the_toast_never_carries_the_alert_subject_a_command_or_a_path() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    n.tick(T0 + GRACE_MS);
    let all = format!("{:?}", fake.shown()) + &format!("{:?}", fake.recorded());
    assert!(all.contains("proj"), "the folder name is there: {all}");
    for forbidden in ["rm -rf", "curl", "evil", "secret", "C:", "stuff"] {
        assert!(!all.contains(forbidden), "{forbidden} leaked into {all}");
    }
    assert!(!all.contains("\\\\"), "no path separator survives: {all}");
}

#[test]
fn an_alert_resolved_before_its_grace_never_shows_and_a_reopened_one_notifies_again() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    n.on_alert(&blocked(AlertState::Resolved, "s1"), T0 + 1_000);
    assert_eq!(n.tick(T0 + GRACE_MS + 1_000), 0);
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());
    n.on_alert(&blocked(AlertState::Open, "s1"), T0 + 10_000);
    assert_eq!(n.tick(T0 + 10_000 + GRACE_MS), 1, "a new occurrence of the same condition");
}

#[test]
fn the_same_open_alert_announced_twice_gives_one_toast() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0 + 500);
    assert_eq!(n.tick(T0 + GRACE_MS + 500), 1);
    assert_eq!(n.tick(T0 + 10 * GRACE_MS), 0);
}

#[test]
fn file_collision_and_stalled_session_never_notify() {
    let fake = Fake::new();
    let n = notifier(&fake);
    for kind in [AlertKind::StalledSession, AlertKind::FileCollision] {
        n.on_alert(&alert(kind, AlertState::Open, "s1"), T0);
    }
    assert_eq!(n.tick(T0 + GRACE_MS), 0);
    assert!(fake.shown().is_empty());
}

// ---- the three critical events through the notifier ------------------------------------------------------------

use crate::model::{Agent, Kind};
use crate::usage::UsageWindow;

const PROJECT: &str = "C:\\Users\\dev\\secret\\proj";

fn event(session: &str, ts: u64, kind: Kind, tool: Option<&str>) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.project = Some(PROJECT.into());
    e.tool = tool.map(str::to_string);
    e
}

/// A root turn that edits a file and ends at `T0`, all seen at `now = T0`.
fn finish_a_turn(n: &Notifier, session: &str) {
    n.on_event(&event(session, T0 - 5_000, Kind::Prompt, None), T0);
    n.on_event(&event(session, T0 - 3_000, Kind::ToolStart, Some("Edit")), T0);
    let mut done = event(session, T0, Kind::Message, None);
    done.text = Some("AETHER:TASK_DONE".into());
    n.on_event(&done, T0);
    n.on_event(&event(session, T0, Kind::TurnEnd, None), T0);
}

fn quota(percent: f64, updated_ms: u64) -> PlanUsage {
    PlanUsage {
        agent: Agent::Claude,
        plan: None,
        windows: vec![UsageWindow { label: "5 hours".into(), used_percent: percent, window_mins: Some(300), resets_at: Some(T0 + HOUR_MS) }],
        updated_ms,
        source: "test".into(),
    }
}

#[test]
fn a_finished_turn_becomes_one_toast_after_its_grace_and_is_audited() {
    let fake = Fake::new();
    let n = notifier(&fake);
    finish_a_turn(&n, "s1");
    assert_eq!(n.tick(T0 + GRACE_MS - 1), 0, "not yet");
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    let shown = fake.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code - proj", PHRASE_FINISHED));
    assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)]);
    assert_eq!(n.tick(T0 + 2 * GRACE_MS), 0, "each toast goes out once");
}

#[test]
fn a_sub_agent_turn_end_or_a_silent_short_turn_gives_no_toast() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_event(&event("s1", T0 - 5_000, Kind::Prompt, None), T0);
    n.on_event(&event("s1", T0 - 3_000, Kind::ToolStart, Some("Edit")), T0);
    let mut sub = event("s1", T0, Kind::TurnEnd, None);
    sub.actor = Some("Explore".into());
    n.on_event(&sub, T0);
    n.on_event(&event("s2", T0 - 5_000, Kind::Prompt, None), T0);
    n.on_event(&event("s2", T0 - 3_000, Kind::ToolStart, Some("Read")), T0);
    n.on_event(&event("s2", T0, Kind::TurnEnd, None), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 0);
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());
}

#[test]
fn a_replayed_turn_gives_no_toast() {
    let fake = Fake::new();
    let n = notifier(&fake);
    let now = T0 + FRESH_MS + 1;
    n.on_event(&event("s1", T0 - 5_000, Kind::Prompt, None), now);
    n.on_event(&event("s1", T0 - 3_000, Kind::ToolStart, Some("Edit")), now);
    let mut done = event("s1", T0, Kind::Message, None);
    done.text = Some("AETHER:TASK_DONE".into());
    n.on_event(&done, now);
    n.on_event(&event("s1", T0, Kind::TurnEnd, None), now);
    assert_eq!(n.tick(now + GRACE_MS), 0);
}

#[test]
fn a_loop_alert_becomes_a_red_toast_and_resolving_it_before_the_grace_cancels_it() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_alert(&alert(AlertKind::ExecutionLoop, AlertState::Open, "s1"), T0);
    assert_eq!(n.tick(T0 + GRACE_MS - 1), 0, "not yet");
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    let shown = fake.shown();
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code - proj", PHRASE_RED));

    n.on_alert(&alert(AlertKind::ExecutionLoop, AlertState::Open, "s2"), T0 + 10_000);
    n.on_alert(&alert(AlertKind::ExecutionLoop, AlertState::Resolved, "s2"), T0 + 11_000);
    assert_eq!(n.tick(T0 + 10_000 + GRACE_MS), 0, "resolved before its grace");
    assert_eq!(fake.shown().len(), 1);
}

#[test]
fn a_nearly_spent_quota_becomes_one_red_toast_without_a_folder() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_usage(&quota(95.0, T0), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    let shown = fake.shown();
    assert_eq!((shown[0].title.as_str(), shown[0].body.as_str()), ("Claude Code", PHRASE_RED));
    assert_eq!(fake.recorded(), vec![(shown[0].clone(), true)]);

    n.on_usage(&quota(95.0, T0 + 1_000), T0 + 1_000);
    n.on_usage(&quota(96.0, T0 + 2_000), T0 + 2_000);
    assert_eq!(n.tick(T0 + 2 * GRACE_MS), 0, "the same period announces once");
    assert_eq!(fake.shown().len(), 1);
}

#[test]
fn a_quota_below_the_threshold_or_stale_gives_no_toast() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.on_usage(&quota(85.0, T0), T0);
    n.on_usage(&quota(f64::NAN, T0), T0);
    n.on_usage(&quota(99.0, T0 - QUOTA_FRESH_MS - 1), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 0);
    assert!(fake.shown().is_empty() && fake.recorded().is_empty());
}

#[test]
fn blocked_finished_and_quota_share_one_hourly_budget() {
    let fake = Fake::new();
    let n = Notifier::new(settings(2), fake.clone() as Arc<dyn Surface>);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    finish_a_turn(&n, "s2");
    n.on_usage(&quota(95.0, T0), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 2, "two of the three");
    assert!(fake.shown().iter().all(|t| t.grouped == 0), "{:?}", fake.shown());

    n.on_alert(&blocked(AlertState::Open, "s3"), T0 + HOUR_MS);
    assert_eq!(n.tick(T0 + HOUR_MS + GRACE_MS + 1), 1);
    let last = fake.shown().pop().unwrap();
    assert_eq!(last.grouped, 1, "the third notice is folded into the next toast");
    assert_eq!(last.body, format!("{PHRASE_BLOCKED} (+1 más)"));
}

#[test]
fn no_toast_carries_a_subject_a_command_a_path_or_the_quota_percentage() {
    let fake = Fake::new();
    let n = Notifier::new(settings(10), fake.clone() as Arc<dyn Surface>);
    n.on_alert(&alert(AlertKind::ExecutionLoop, AlertState::Open, "s1"), T0);
    finish_a_turn(&n, "s2");
    n.on_usage(&quota(95.0, T0), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 3);
    let all = format!("{:?}", fake.shown()) + &format!("{:?}", fake.recorded());
    assert!(all.contains("proj"), "{all}");
    for forbidden in ["rm -rf", "curl", "evil", "secret", "C:", "stuff", "95", "%"] {
        assert!(!all.contains(forbidden), "{forbidden} leaked into {all}");
    }
    assert!(!all.contains("\\\\"), "no path separator survives: {all}");
}

#[test]
fn nothing_shows_while_the_window_is_in_view_or_the_user_muted_the_tray() {
    let fake = Fake::new();
    let n = notifier(&fake);
    fake.in_view.store(true, Ordering::SeqCst);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 0, "the user is looking at it");
    fake.in_view.store(false, Ordering::SeqCst);
    fake.muted_until.store(T0 + HOUR_MS, Ordering::SeqCst);
    n.on_alert(&blocked(AlertState::Open, "s2"), T0 + 5_000);
    assert_eq!(n.tick(T0 + 5_000 + GRACE_MS), 0, "muted");
    n.on_alert(&blocked(AlertState::Open, "s3"), T0 + HOUR_MS);
    assert_eq!(n.tick(T0 + HOUR_MS + GRACE_MS), 1, "the mute is over");
    assert_eq!(fake.shown().len(), 1);
}

#[test]
fn a_toast_that_could_not_be_shown_is_audited_as_failed_without_its_error_text() {
    let fake = Fake::new();
    let n = notifier(&fake);
    fake.fail.store(true, Ordering::SeqCst);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 0, "nothing reached the screen");
    let rec = fake.recorded();
    assert_eq!(rec.len(), 1);
    assert!(!rec[0].1, "marked as failed");
    assert!(!format!("{rec:?}").contains("secret"), "the OS error never reaches the log");
    fake.fail.store(false, Ordering::SeqCst);
    n.on_alert(&blocked(AlertState::Open, "s2"), T0 + 10_000);
    assert_eq!(n.tick(T0 + 10_000 + GRACE_MS), 1, "the next one still works");
}

#[test]
fn settings_can_switch_the_notifier_off_and_on_while_it_runs() {
    let fake = Fake::new();
    let n = notifier(&fake);
    n.set_settings(NotifySettings { enabled: false, per_hour: 6 });
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    assert_eq!(n.tick(T0 + GRACE_MS), 0);
    n.set_settings(NotifySettings { enabled: true, per_hour: 6 });
    n.on_alert(&blocked(AlertState::Open, "s2"), T0 + 10_000);
    assert_eq!(n.tick(T0 + 10_000 + GRACE_MS), 1);
}

#[test]
fn the_fixed_phrases_are_spelled_with_their_accents() {
    assert_eq!(PHRASE_BLOCKED, "Está esperando tu respuesta.");
    assert_eq!(PHRASE_FINISHED, "Terminó. Revisa el resultado antes de darlo por bueno.");
    assert_eq!(PHRASE_RED, "Necesita atención: bucle o cuota casi agotada.");
}

#[test]
fn an_idle_tick_does_not_ask_the_screen_anything() {
    let fake = Fake::new();
    let n = notifier(&fake);
    assert_eq!(n.tick(T0), 0);
    assert_eq!(fake.queries.load(Ordering::SeqCst), 0, "nothing is pending, so nothing is asked");
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    assert_eq!(n.tick(T0 + GRACE_MS - 1), 0);
    assert_eq!(fake.queries.load(Ordering::SeqCst), 0, "pending but not due yet: still nothing is asked");
    assert_eq!(n.tick(T0 + GRACE_MS), 1);
    assert!(fake.queries.load(Ordering::SeqCst) > 0, "once something is due the window and the mute are read");
}

#[test]
fn a_panic_inside_the_surface_is_contained_and_later_alerts_still_notify() {
    let fake = Fake::new();
    let n = notifier(&fake);
    fake.panic_on_show.store(true, Ordering::SeqCst);
    n.on_alert(&blocked(AlertState::Open, "s1"), T0);
    assert_eq!(n.tick_safely(T0 + GRACE_MS), 0, "the panic does not escape");
    fake.panic_on_show.store(false, Ordering::SeqCst);
    n.on_alert(&blocked(AlertState::Open, "s2"), T0 + 10_000);
    assert_eq!(n.tick_safely(T0 + 10_000 + GRACE_MS), 1, "the notifier is still alive");
}

#[test]
fn routine_finished_toasts_cannot_starve_a_blocked_or_red_one() {
    let fake = Fake::new();
    let n = Notifier::new(settings(2), fake.clone() as Arc<dyn Surface>);
    for session in ["s1", "s2", "s3"] { finish_a_turn(&n, session); }
    n.on_alert(&blocked(AlertState::Open, "s9"), T0);
    n.on_usage(&quota(95.0, T0), T0);
    n.tick(T0 + GRACE_MS);
    let shown = fake.shown();
    assert_eq!(shown.len(), 2, "the budget is 2: {shown:?}");
    assert!(shown.iter().any(|t| t.body.starts_with(PHRASE_BLOCKED)), "the block got through: {shown:?}");
    assert_eq!(shown.iter().filter(|t| t.body.starts_with(PHRASE_FINISHED)).count(), 1, "only one routine toast: {shown:?}");
}

#[test]
fn finished_toasts_keep_slots_free_for_urgent_ones_at_every_budget() {
    for (per_hour, finished_allowed) in [(1u32, 0usize), (2, 1), (3, 2), (6, 4), (60, 40)] {
        let fake = Fake::new();
        let n = Notifier::new(settings(per_hour), fake.clone() as Arc<dyn Surface>);
        for i in 0..70 { finish_a_turn(&n, &format!("f{i}")); }
        n.tick(T0 + GRACE_MS);
        let shown = fake.shown();
        assert_eq!(shown.len(), finished_allowed, "per_hour {per_hour}: {shown:?}");
    }
}

#[test]
fn the_notifier_does_not_depend_on_the_autonomy_switches() {
    use crate::persistence::{AutonomySettings, Memory};
    let everything_on = AutonomySettings { enabled: true, auto_message: true, auto_spawn: true, auto_kill: true, auto_create: true, ..Default::default() };
    let run = |autonomy: AutonomySettings| {
        let memory = Memory::open_in_memory().unwrap();
        memory.set_settings(&autonomy, 1).unwrap();
        let fake = Fake::new();
        let n = Notifier::new(memory.notify_settings(), fake.clone() as Arc<dyn Surface>);
        n.on_alert(&blocked(AlertState::Open, "s1"), T0);
        finish_a_turn(&n, "s2");
        n.on_usage(&quota(95.0, T0), T0);
        n.tick(T0 + GRACE_MS);
        fake.shown().into_iter().map(|t| (t.title, t.body)).collect::<Vec<_>>()
    };
    let off = run(AutonomySettings::default());
    let on = run(everything_on);
    assert_eq!(off.len(), 3, "{off:?}");
    assert_eq!(off, on, "the same toasts whatever the autonomy switches say");
}
