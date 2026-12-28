use super::*;
use serde_json::json;

#[test]
fn state_evidence_requires_lower_hex_ids_and_positive_clock() {
    let good = json!({"state_id":"a".repeat(64),"boot_id":"b".repeat(64),"now_ms":1000});
    assert_eq!(parse(&good).unwrap().now_ms, 1000);

    for (field, invalid) in [
        ("state_id", json!("A".repeat(64))),
        ("state_id", json!("a".repeat(63))),
        ("boot_id", json!("g".repeat(64))),
        ("now_ms", json!(0)),
        ("now_ms", json!(null)),
    ] {
        let mut reply = good.clone();
        reply[field] = invalid;
        assert!(parse(&reply).is_err(), "{field}");
    }
}

#[test]
fn clock_skew_boundary_is_inclusive_and_overflow_safe() {
    assert!(clock_ok(1_120_000, 1_000_000));
    assert!(clock_ok(1_000_000, 1_120_000));
    assert!(!clock_ok(1_120_001, 1_000_000));
    assert!(!clock_ok(u64::MAX, 1));
}

#[test]
fn probe_latency_is_bounded_and_inclusive() {
    assert!(latency_ok(MAX_PROBE_LATENCY_MS));
    assert!(!latency_ok(MAX_PROBE_LATENCY_MS + 1));
}
