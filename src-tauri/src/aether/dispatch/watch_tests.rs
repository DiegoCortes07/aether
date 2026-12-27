use super::watch::{Quiet, Settle, Settled, Watch};
use crate::terminal::protocol::SessionInfo;

fn term(alive: bool, idle_ms: Option<u64>, exit_code: Option<i64>) -> SessionInfo {
    SessionInfo { id: "n1".into(), program: "claude".into(), title: "t".into(), cwd: "C:\\w".into(), linked_session_id: None, started_ms: 1, alive, exit_code, idle_ms, agents: vec![] }
}

#[test]
fn silence_never_claims_work_or_completion() {
    assert_eq!(Settled::Idle.describe(), "el agente lleva un buen rato en silencio; aún no puedo confirmar el resultado");
    assert_eq!(Settled::TurnOver.describe(), "el agente cerró su turno");
}

#[test]
fn a_first_silence_ends_the_watch_only_when_the_session_closed_its_turn() {
    let never = || -> bool { panic!("the tree is read only when it decides") };
    // Closed turn: the usual silence is enough.
    assert_eq!(Quiet::TurnOver.settles(10_000, S, never), Some(Settled::TurnOver));
    assert_eq!(Quiet::TurnOver.settles(9_999, S, never), None);
    // Nothing known, or its turn is open: a pause.
    assert_eq!(Quiet::Unknown.settles(10_000, S, never), None);
    assert_eq!(Quiet::Unknown.settles(50_000, S, || false), None, "long, but with work not committed yet");
    assert_eq!(Quiet::Unknown.settles(50_000, S, || true), Some(Settled::Idle), "committed work, clean tree and a long calm");
    assert_eq!(Quiet::Unknown.settles(150_000, S, never), Some(Settled::Idle), "it is never left unsaid for ever");
    // Its sub-agents or processes still work: clean commits do not end it.
    assert_eq!(Quiet::LeftRunning.settles(599_999, S, never), None);
    assert_eq!(Quiet::LeftRunning.settles(600_000, S, never), Some(Settled::Idle));
}

#[test]
fn what_a_session_says_of_its_quiet_terminal() {
    use crate::model::{Agent, AgentEvent, Kind};
    let quiet = |events: &[AgentEvent]| {
        let rows = crate::assistant::session_rows(events);
        Quiet::of(rows.iter().find(|r| r.id == "s"), events, 2, 1_000)
    };
    let event = |ts, kind| AgentEvent::new(Agent::Claude, "s", ts, kind);
    assert_eq!(quiet(&[]), Quiet::Unknown, "no session");
    assert_eq!(quiet(&[event(1, Kind::TurnEnd)]), Quiet::Unknown, "a closed turn from before this launch");
    assert_eq!(quiet(&[event(2, Kind::SessionEnd)]), Quiet::Unknown, "session loss alone is not a successful turn");
    assert_eq!(quiet(&[event(1, Kind::Prompt)]), Quiet::Unknown, "an open turn");
    let mut tool = event(2, Kind::ToolStart);
    tool.tool = Some("Bash".into());
    tool.call_id = Some("c1".into());
    assert_eq!(quiet(&[event(1, Kind::Prompt), tool]), Quiet::Unknown, "a command still runs");
    assert_eq!(quiet(&[event(1, Kind::Prompt), event(3, Kind::TurnEnd)]), Quiet::TurnOver);
    let mut child = event(2, Kind::SubagentStart);
    child.call_id = Some("child".into());
    assert_eq!(quiet(&[event(1, Kind::Prompt), child, event(3, Kind::TurnEnd)]), Quiet::LeftRunning, "it waits for its sub-agent");
}

const S: Settle = Settle { active_ms: 1_000, idle_ms: 10_000, max_ms: 100_000 };

#[test]
fn a_gap_in_the_host_list_is_not_an_exit_and_does_not_lose_the_real_exit() {
    let mut w = Watch::new(0, S);
    assert_eq!(w.observe(None, 5), None, "not visible yet");
    assert_eq!(w.observe(Some(&term(true, Some(0), None)), 10), None);
    for at in [15, 20, 25, 50_000] { assert_eq!(w.observe(None, at), None); }
    assert_eq!(w.observe(Some(&term(true, Some(0), None)), 51_000), None);
    assert_eq!(w.observe(Some(&term(false, Some(0), Some(0))), 52_000), Some(Settled::Exited(Some(0))));
}

#[test]
fn losing_contact_is_bounded_but_never_evidence_of_success() {
    let mut w = Watch::new(0, S);
    assert_eq!(w.observe(None, S.max_ms), None);
    assert_eq!(w.observe(None, S.max_ms + 1), Some(Settled::TimedOut));
    assert_eq!(w.observe(Some(&term(false, None, Some(1))), S.max_ms + 1), Some(Settled::Exited(Some(1))));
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
