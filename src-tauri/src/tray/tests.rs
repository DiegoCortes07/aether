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

#[test]
fn only_a_real_argument_after_the_program_path_asks_to_quit() {
    assert!(is_quit_request(&["aether.exe", "--quit"]));
    assert!(is_quit_request(&["aether.exe", "x", "--quit"]));
    assert!(is_quit_request(&[String::from("aether.exe"), String::from("--quit")]));
    assert!(!is_quit_request(&["aether.exe"]));
    assert!(!is_quit_request::<&str>(&[]));
    assert!(!is_quit_request(&["--quit"]), "the first slot is the program path, never a flag");
    assert!(!is_quit_request(&["aether.exe", "--quit-now"]));
    assert!(!is_quit_request(&["aether.exe", "--QUIT"]));
    assert!(!is_quit_request(&["aether.exe", "quit"]));
    assert_eq!(QUIT_FLAG, "--quit");
}

#[test]
fn the_tray_state_starts_not_ready_and_not_muted_so_it_fails_open() {
    let state = TrayState::default();
    assert!(!state.is_ready(), "a tray that never came up must not keep the window from closing");
    assert!(!state.muted(0) && !state.muted(u64::MAX));
    state.set_ready(true);
    assert!(state.is_ready());
    state.set_ready(false);
    assert!(!state.is_ready(), "the tray can be lost again");
}

#[test]
fn muting_from_the_menu_lasts_one_hour_and_a_later_mute_replaces_it() {
    let state = TrayState::default();
    let until = state.mute(10_000);
    assert_eq!(until, 10_000 + MUTE_MS);
    assert!(state.muted(10_000) && state.muted(10_000 + MUTE_MS - 1));
    assert!(!state.muted(10_000 + MUTE_MS), "over at its end instant");
    let later = state.mute(50_000);
    assert_eq!(later, 50_000 + MUTE_MS);
    assert!(state.muted(10_000 + MUTE_MS), "the new mute covers what the old one no longer did");
}

#[test]
fn only_the_first_exit_request_runs_the_shutdown_and_repeats_wait_until_it_is_over() {
    let gate = ShutdownGate::new();
    assert_eq!(gate.request(), ShutdownStep::Begin);
    assert_eq!(gate.request(), ShutdownStep::Wait, "a second Salir or --quit during the join");
    assert_eq!(gate.request(), ShutdownStep::Wait);
    gate.finished();
    assert_eq!(gate.request(), ShutdownStep::Exit, "the app's own final exit must go through");
    assert_eq!(gate.request(), ShutdownStep::Exit);
}

#[test]
fn finishing_twice_or_before_anything_began_changes_nothing() {
    let gate = ShutdownGate::new();
    gate.finished();
    assert_eq!(gate.request(), ShutdownStep::Begin, "nothing was running, so nothing finished");
    gate.finished();
    gate.finished();
    assert_eq!(gate.request(), ShutdownStep::Exit);
}

#[test]
fn each_gate_has_its_own_state() {
    let (a, b) = (ShutdownGate::new(), ShutdownGate::new());
    assert_eq!(a.request(), ShutdownStep::Begin);
    assert_eq!(b.request(), ShutdownStep::Begin);
    assert_eq!(a.request(), ShutdownStep::Wait);
}

#[test]
fn the_tray_state_exposes_the_instant_the_mute_ends_for_the_notifier() {
    let state = TrayState::default();
    assert_eq!(state.muted_until(), 0, "never muted");
    state.mute(20_000);
    assert_eq!(state.muted_until(), 20_000 + MUTE_MS);
    state.mute(90_000);
    assert_eq!(state.muted_until(), 90_000 + MUTE_MS, "the latest mute wins");
}
