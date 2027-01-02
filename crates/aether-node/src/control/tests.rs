use super::{append_bounded, parse_unit_state, timed_out};
use crate::UnitState;
use std::time::{Duration, Instant};

#[test]
fn bounded_capture_rejects_overflow_without_growing_the_retained_buffer() {
    let mut captured = Vec::new();
    assert!(append_bounded(&mut captured, b"active", 8));
    assert_eq!(captured, b"active");
    assert!(!append_bounded(&mut captured, b"xy", 7));
    assert_eq!(captured, b"active");
}

#[test]
fn malformed_or_unknown_manager_state_never_proves_inactive() {
    assert_eq!(parse_unit_state(true, b"active\n").unwrap(), UnitState::Active);
    assert_eq!(parse_unit_state(true, b"inactive\n").unwrap(), UnitState::Inactive);
    assert!(parse_unit_state(false, b"inactive\n").is_err());
    assert!(parse_unit_state(true, b"unknown\n").is_err());
    assert!(parse_unit_state(true, b"inactive\nactive\n").is_err());
    assert!(parse_unit_state(true, &[0xff]).is_err());
}

#[test]
fn deadline_boundary_is_explicit_and_saturating() {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(2);
    assert!(!timed_out(start, deadline));
    assert!(timed_out(deadline, deadline));
}

#[test]
fn fast_exit_never_uses_an_empty_or_truncated_status_as_the_response() {
    use std::path::Path;
    for _ in 0..16 {
        let reply = super::run(Path::new("/usr/bin/printf"), &["active\\n"], &[], Duration::from_secs(3), 7).unwrap();
        assert!(reply.status.success());
        assert_eq!(reply.stdout, b"active\n");
    }
    let oversize = super::run(Path::new("/usr/bin/printf"), &["inactive plus more"], &[], Duration::from_secs(3), 8);
    assert!(matches!(oversize, Err(super::Failure::OutputTooLarge)));
}

#[test]
fn command_deadline_applies_even_to_a_pipe_inherited_by_a_descendant() {
    use std::path::Path;
    // Fixed test fixture, never the product's command language.
    let reply = super::run(Path::new("/bin/sh"), &["-c", "/usr/bin/sleep 15 & exit 0"],
        &[], Duration::from_millis(150), 10);
    assert!(matches!(reply, Err(super::Failure::TimedOut)));
}

#[test]
fn run_capturing_reads_both_streams_handles_truncation_and_enforces_deadline() {
    use std::path::Path;
    let out = super::run_capturing(
        Path::new("/bin/sh"),
        &["-c", "printf 'out-line\\n'; printf 'err-line-longer\\n' >&2; exit 7"],
        &[],
        Duration::from_secs(3),
        64,
        8,
    )
    .unwrap();
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(out.stdout, b"out-line\n");
    assert!(!out.stdout_truncated);
    assert_eq!(out.stderr, b"err-line");
    assert!(out.stderr_truncated);

    let timed = super::run_capturing(
        Path::new("/bin/sh"),
        &["-c", "/usr/bin/sleep 15 & exit 0"],
        &[],
        Duration::from_millis(150),
        64,
        64,
    );
    assert!(matches!(timed, Err(super::Failure::TimedOut)));
}
