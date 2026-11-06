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
    assert_eq!(later[0].body, format!("{PHRASE_BLOCKED} (+1 mas)"));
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
    let toast = one_toast(Notice::new("blocked:s1", NoticeKind::Blocked, "claude", Some("C:\\Users\\diego\\secret\\proj")));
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
        (Some("C:\\Users\\diego\\secret\\proj"), "proj"),
        (Some("/home/diego/secret/proj"), "proj"),
        (Some("/home/diego/secret/proj/"), "proj"),
        (Some("C:\\Users\\diego\\secret\\proj\\"), "proj"),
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
    assert_eq!(PHRASE_BLOCKED, "Esta esperando tu respuesta.");
    assert_eq!(PHRASE_FINISHED, "Termino. Revisa el resultado antes de darlo por bueno.");
    assert_eq!(PHRASE_RED, "Necesita atencion: bucle o cuota casi agotada.");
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
