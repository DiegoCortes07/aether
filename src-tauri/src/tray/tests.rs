use super::*;

#[test]
fn only_a_user_window_close_with_the_setting_on_and_a_working_tray_hides() {
    for close_to_tray in [true, false] {
        for tray_ready in [true, false] {
            for origin in [CloseOrigin::WindowClose, CloseOrigin::Quit] {
                let settings = ResidencySettings { close_to_tray, ..Default::default() };
                let expected = if close_to_tray && tray_ready && origin == CloseOrigin::WindowClose { CloseAction::Hide } else { CloseAction::Exit };
                assert_eq!(close_policy(&settings, tray_ready, origin), expected, "close_to_tray={close_to_tray} tray_ready={tray_ready} origin={origin:?}");
            }
        }
    }
}

#[test]
fn the_default_settings_without_a_working_tray_never_hide() {
    let settings = ResidencySettings::default();
    assert!(settings.close_to_tray, "the default keeps AETHER resident");
    for origin in [CloseOrigin::WindowClose, CloseOrigin::Quit] {
        assert_eq!(close_policy(&settings, false, origin), CloseAction::Exit, "{origin:?}");
    }
}

#[test]
fn the_login_entry_changes_only_when_it_differs_from_the_wanted_setting() {
    assert_eq!(autostart_change(false, true), Some(AutostartChange::Enable));
    assert_eq!(autostart_change(true, false), Some(AutostartChange::Disable));
    assert_eq!(autostart_change(true, true), None);
    assert_eq!(autostart_change(false, false), None);
}

#[test]
fn a_mute_lasts_exactly_one_hour_saturates_and_ends_strictly_at_its_instant() {
    assert_eq!(MUTE_MS, 3_600_000);
    assert_eq!(muted_until(0), MUTE_MS);
    assert_eq!(muted_until(1_000), 1_000 + MUTE_MS);
    assert_eq!(muted_until(u64::MAX - 10), u64::MAX, "saturates instead of overflowing");
    assert_eq!(muted_until(u64::MAX), u64::MAX);
    assert!(is_muted(999, 1_000));
    assert!(!is_muted(1_000, 1_000), "a mute is over at its end instant");
    assert!(!is_muted(1_001, 1_000));
    assert!(!is_muted(5, 0), "no mute set");
    assert!(!is_muted(0, 0));
    let now = 50_000;
    assert!(is_muted(now, muted_until(now)) && is_muted(now + MUTE_MS - 1, muted_until(now)) && !is_muted(now + MUTE_MS, muted_until(now)));
}
