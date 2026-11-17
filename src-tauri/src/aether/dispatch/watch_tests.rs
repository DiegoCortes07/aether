use super::watch::{Settle, Settled, Watch};
use crate::terminal::protocol::SessionInfo;

fn term(alive: bool, idle_ms: Option<u64>, exit_code: Option<i64>) -> SessionInfo {
    SessionInfo { id: "n1".into(), program: "claude".into(), title: "t".into(), cwd: "C:\\w".into(), linked_session_id: None, started_ms: 1, alive, exit_code, idle_ms, agents: vec![] }
}

#[test]
fn silence_never_claims_work_or_completion() {
    assert_eq!(Settled::Idle.describe(), "la terminal está en silencio tras emitir salida; no confirma trabajo ni tarea completada");
}

const S: Settle = Settle { active_ms: 1_000, idle_ms: 10_000, max_ms: 100_000 };

#[test]
fn an_exited_or_vanished_terminal_settles_at_once() {
    let mut w = Watch::new(0, S);
    assert_eq!(w.observe(Some(&term(false, Some(0), Some(0))), 5), Some(Settled::Exited(Some(0))));
    let mut w = Watch::new(0, S);
    assert_eq!(w.observe(None, 5), Some(Settled::Gone));
}

#[test]
fn quiet_counts_only_after_the_agent_was_seen_working() {
    let mut w = Watch::new(0, S);
    // Idle from the start (a trust prompt, a slow boot): never "done" just for being quiet.
    assert_eq!(w.observe(Some(&term(true, Some(50_000), None)), 50_000), None);
    assert_eq!(w.observe(Some(&term(true, None, None)), 51_000), None, "no news is not quiet");
    // Working…
    assert_eq!(w.observe(Some(&term(true, Some(200), None)), 52_000), None);
    assert_eq!(w.observe(Some(&term(true, Some(9_999), None)), 62_000), None, "not quiet long enough yet");
    assert_eq!(w.observe(Some(&term(true, Some(10_000), None)), 63_000), Some(Settled::Idle));
}

#[test]
fn the_lifetime_cap_ends_the_watch_whatever_the_agent_does() {
    let mut w = Watch::new(1_000, S);
    assert_eq!(w.observe(Some(&term(true, Some(0), None)), 100_999), None);
    assert_eq!(w.observe(Some(&term(true, Some(0), None)), 101_001), Some(Settled::TimedOut));
}

#[test]
fn every_verdict_reads_as_a_sentence() {
    assert!(Settled::Exited(Some(2)).describe().contains("código 2"));
    assert!(Settled::Idle.describe().contains("silencio"));
    assert!(Settled::TimedOut.describe().contains("tiempo máximo"));
    assert!(Settled::Gone.describe().contains("se cerró"));
}

#[test]
fn rearming_needs_new_work_before_quiet_counts_again() {
    let mut w = Watch::new(0, S);
    assert_eq!(w.observe(Some(&term(true, Some(0), None)), 1_000), None);
    w.rearm();
    assert_eq!(w.observe(Some(&term(true, Some(20_000), None)), 21_000), None, "quiet after a rearm is not done yet");
    assert_eq!(w.observe(Some(&term(true, Some(0), None)), 22_000), None);
    assert_eq!(w.observe(Some(&term(true, Some(10_000), None)), 32_000), Some(Settled::Idle));
}
