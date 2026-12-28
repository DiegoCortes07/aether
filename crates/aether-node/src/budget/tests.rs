use super::*;

fn origin() -> Origin {
    Origin::from_reading(8_000, 90_000, Some(100_000)).unwrap()
}

#[test]
fn a_slow_server_or_a_clock_rollback_never_renews_a_permit() {
    let start = origin();
    assert_eq!(start.wall_ms, 100_000);
    assert_eq!(start.current(10_000, 91_000).unwrap(), 102_000);
    assert_eq!(start.current(15_000, 10_000).unwrap(), 107_000);
    assert_eq!(start.current(15_000, 109_000).unwrap(), 109_000);
    assert_eq!(Origin::from_reading(8_000, 110_000, Some(100_000)).unwrap().wall_ms, 110_000);
    assert!(Origin::from_reading(10, 0, Some(123)).is_err());
    assert!(Origin::from_reading(10, 123, Some(0)).is_err());
    assert!(start.current(1, 100_000).is_err());
    assert!(start.current(9_000, 0).is_err());
    assert!(start.current(u64::MAX, 100_000).is_err());
}

#[test]
fn both_absolute_expiry_and_active_ceiling_count_time_asleep() {
    // No wall-clock progress. CLOCK_BOOTTIME advances across suspension.
    let absolute = Window::new(origin(), 160_000, 300).unwrap();
    let active = Window::new(origin(), 400_000, 60).unwrap();
    for window in [absolute, active] {
        assert_eq!(window.at(8_000, 100_000).unwrap(), 100_000);
        assert_eq!(window.at(67_999, 100_000).unwrap(), 159_999);
        assert!(window.at(68_000, 100_000).is_err());
        assert_eq!(window.live(68_000, 100_000), Ok(false));
        assert!(window.live(1, 100_000).is_err());
        assert_eq!(window.live(9_000, 100_000), Ok(true));
        assert!(window.at(9_000, 160_000).is_err());
    }
    assert!(Window::new(origin(), 100_000, 300).is_err());
    assert!(Window::new(origin(), 160_000, 0).is_err());
    assert!(Window::new(origin(), u64::MAX, u64::MAX).is_err());
}

#[test]
fn a_durable_clock_belongs_to_one_kernel_boot_and_one_frozen_attempt() {
    let run = "1".repeat(32);
    let boot = "2".repeat(32);
    let digest = "3".repeat(64);
    let saved = Seal::bind(origin(), &run, 1, &digest, &boot).unwrap();
    let wire = serde_json::to_string(&saved).unwrap();
    assert!(!wire.contains(&boot));
    let decoded: Seal = serde_json::from_str(&wire).unwrap();
    assert!(decoded.matches(&run, 1, &digest, &boot));
    assert!(!decoded.matches(&run, 1, &digest, &"4".repeat(32)));
    assert!(!decoded.matches(&run, 2, &digest, &boot));
    assert!(!decoded.matches(&"5".repeat(32), 1, &digest, &boot));
    assert!(!decoded.matches(&run, 1, &"6".repeat(64), &boot));
    let mut changed = decoded;
    changed.origin.boot_ms += 1;
    assert!(!changed.matches(&run, 1, &digest, &boot));
    assert!(Seal::bind(origin(), &run, 1, &digest, "").is_err());
}
