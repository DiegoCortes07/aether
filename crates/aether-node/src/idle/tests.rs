use super::*;

#[test]
fn cpu_progress_resets_inactivity_even_when_output_is_silent_past_three_idle_windows() {
    let mut idle = IdleTracker::new(900);
    assert_eq!(idle.sample(0, Some(0), Some(10)), Decision::Observe);
    assert_eq!(idle.sample(900, Some(0), Some(11)), Decision::Observe);
    assert_eq!(idle.sample(1800, Some(0), Some(12)), Decision::Observe);
    assert_eq!(idle.sample(2701, Some(0), Some(13)), Decision::Observe);
}

#[test]
fn only_two_positive_unchanged_samples_reaching_threshold_are_idle() {
    let mut idle = IdleTracker::new(900);
    assert_eq!(idle.sample(10, Some(2), Some(40)), Decision::Observe);
    assert_eq!(idle.sample(909, Some(2), Some(40)), Decision::Observe);
    assert_eq!(idle.sample(910, Some(2), Some(40)), Decision::TimedOut);
}

#[test]
fn unknown_cpu_or_output_restarts_the_full_observation_window() {
    let mut idle = IdleTracker::new(900);
    assert_eq!(idle.sample(0, Some(0), Some(0)), Decision::Observe);
    assert_eq!(idle.sample(1_000, Some(0), None), Decision::Observe);
    assert_eq!(idle.sample(1_001, Some(0), Some(0)), Decision::Observe);
    assert_eq!(idle.sample(1_900, Some(0), Some(0)), Decision::Observe);
    assert_eq!(idle.sample(1_901, Some(0), Some(0)), Decision::TimedOut);
    let mut output_unknown = IdleTracker::new(900);
    assert_eq!(output_unknown.sample(0, Some(0), Some(0)), Decision::Observe);
    assert_eq!(output_unknown.sample(950, None, Some(0)), Decision::Observe);
    assert_eq!(output_unknown.sample(951, Some(0), Some(0)), Decision::Observe);
}

#[test]
fn total_output_activity_continues_after_saved_log_budget_is_exhausted() {
    let (mut total, mut remaining) = (0, 4);
    assert_eq!(account_output(&mut total, &mut remaining, 8), 4);
    assert_eq!((total, remaining), (8, 0));
    let mut idle = IdleTracker::new(900);
    assert_eq!(idle.sample(0, Some(total), Some(12)), Decision::Observe);
    assert_eq!(account_output(&mut total, &mut remaining, 16), 0);
    assert_eq!(idle.sample(900, Some(total), Some(12)), Decision::Observe);
}

#[test]
fn cpu_probe_requires_three_unique_positive_properties_and_an_active_unit() {
    assert_eq!(parse_cpu_sample(b"CPUAccounting=yes\nCPUUsageNSec=42\nActiveState=active\n"), Some(42));
    for invalid in [
        &b"CPUAccounting=no\nCPUUsageNSec=42\nActiveState=active\n"[..],
        &b"CPUAccounting=yes\nCPUUsageNSec=42\nActiveState=inactive\n"[..],
        &b"CPUAccounting=yes\nCPUUsageNSec=42\n"[..],
        &b"CPUAccounting=yes\nCPUAccounting=yes\nCPUUsageNSec=42\nActiveState=active\n"[..],
        &b"CPUAccounting=yes\nCPUUsageNSec=unknown\nActiveState=active\n"[..],
        &b"CPUAccounting=yes\nCPUUsageNSec=+42\nActiveState=active\n"[..],
        &b"CPUAccounting=yes\nCPUUsageNSec=18446744073709551615\nActiveState=active\n"[..],
    ] {
        assert_eq!(parse_cpu_sample(invalid), None);
    }
}

#[test]
fn clean_systemd_exit_cannot_turn_a_stop_into_a_success() {
    use std::os::unix::process::ExitStatusExt;
    let clean = std::process::ExitStatus::from_raw(0);
    assert_eq!(Stop::NotSent.conclude(clean).unwrap(), crate::RecipeOutcome::Exited(clean));
    assert_eq!(Stop::Confirmed.conclude(clean).unwrap(), crate::RecipeOutcome::IdleTimedOut);
    assert!(Stop::Unknown.conclude(clean).is_err());
}
