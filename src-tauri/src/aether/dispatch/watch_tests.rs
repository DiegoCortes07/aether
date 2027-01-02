use super::watch::{Quiet, Settle, Settled, Watch};
use crate::terminal::protocol::SessionInfo;

fn term(alive: bool, idle_ms: Option<u64>, exit_code: Option<i64>) -> SessionInfo {
    SessionInfo { id: "n1".into(), program: "claude".into(), title: "t".into(), cwd: "C:\\w".into(), linked_session_id: None, started_ms: 1, alive, exit_code, idle_ms, agents: vec![] }
}

#[test]
fn only_the_latest_post_start_root_turn_abort_marks_an_exit_interrupted() {
    use crate::model::{Agent, AgentEvent, Kind};
    let aborted = |session: &str, ts| {
        let mut event = AgentEvent::new(Agent::Codex, session, ts, Kind::TurnEnd);
        event.detail = Some(crate::model::TURN_ABORTED.into());
        event
    };
    let progress = |session: &str, ts| AgentEvent::new(Agent::Codex, session, ts, Kind::Prompt);
    let child = AgentEvent { parent_session_id: Some("root".into()), ..aborted("child", 30) };

    let abort = aborted("root", 20);
    assert!(super::watch::interrupted_root_turn(&[abort.clone()], "root", 10));
    for code in [Some(0), Some(1)] {
        assert_eq!(super::watch::exit_verdict(&[abort.clone()], Some("root"), 10, code), Settled::Interrupted(code));
    }
    assert!(crate::aether::deferred_integrate::failure_of(&Settled::Interrupted(Some(0))).is_some(), "an aborted root cannot release a scheduled integration");
    assert!(!super::watch::inconclusive(&Settled::Interrupted(Some(0)).describe()), "an observed abort is a failure, not lost watch data");
    assert!(Settled::Interrupted(Some(1)).describe().contains("código de salida 1"));
    assert_eq!(super::watch::describe_user_stop(Some(&Settled::Interrupted(Some(1)))), super::watch::STOPPED_BY_USER,
        "an explicit user stop must not be relabeled as recoverable interruption");
    assert_eq!(super::watch::exit_verdict(&[abort.clone()], Some("root"), 20, Some(0)), Settled::Exited(Some(0)));
    assert!(!super::watch::interrupted_root_turn(&[aborted("root", 20)], "root", 20), "pre-start boundary is stale");
    assert!(!super::watch::interrupted_root_turn(&[aborted("other", 20)], "root", 10), "unlinked root is unrelated");
    assert!(!super::watch::interrupted_root_turn(&[child], "root", 10), "child abort is not root evidence");
    assert!(!super::watch::interrupted_root_turn(&[aborted("root", 20), progress("root", 21)], "root", 10), "later root progress wins");
    let mut metadata = aborted("root", 30);
    metadata.id = "root:meta".into();
    assert!(super::watch::interrupted_root_turn(&[abort.clone(), metadata], "root", 10), "ignored later metadata preserves the real abort");
    let mut observation = AgentEvent::new(Agent::Codex, "root", 32, Kind::Observation);
    observation.detail = Some("not a root turn".into());
    let mut start = AgentEvent::new(Agent::Codex, "root", 33, Kind::SessionStart);
    start.detail = Some("new metadata".into());
    assert!(super::watch::interrupted_root_turn(&[abort.clone(), observation, start], "root", 10),
        "observation and session-start records do not erase an abort");
    assert!(super::watch::interrupted_root_turn(&[progress("root", 21), aborted("root", 22)], "root", 10));
    let mut session_end = AgentEvent::new(Agent::Codex, "root", 30, Kind::SessionEnd);
    session_end.detail = Some(crate::model::TURN_ABORTED.into());
    assert!(!super::watch::interrupted_root_turn(&[session_end], "root", 10), "session close is not a turn abort");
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

#[test]
fn quiet_with_screen_promotes_unlinked_final_report_without_overriding_open_tools_subagents_or_errors() {
    use crate::model::{Agent, AgentEvent, Kind};
    let eval = |events: &[AgentEvent], screen_done: bool| {
        let rows = crate::assistant::session_rows(events);
        Quiet::of_with_screen(rows.iter().find(|r| r.id == "s"), events, 2, 1_000, screen_done)
    };
    let event = |ts, kind| AgentEvent::new(Agent::Agy, "s", ts, kind);

    assert_eq!(eval(&[], false), Quiet::Unknown);
    assert_eq!(eval(&[], true), Quiet::TurnOver, "unlinked agent showing explicit final report settles as TurnOver");
    assert_eq!(eval(&[event(3, Kind::Prompt)], true), Quiet::TurnOver, "missing TurnEnd with explicit final report settles as TurnOver");

    let mut tool = event(4, Kind::ToolStart);
    tool.tool = Some("run_command".into());
    tool.call_id = Some("c1".into());
    assert_eq!(eval(&[event(3, Kind::Prompt), tool], true), Quiet::Unknown, "open tool must never be overridden");

    let mut child = event(4, Kind::SubagentStart);
    child.call_id = Some("child".into());
    assert_eq!(eval(&[event(3, Kind::Prompt), child, event(5, Kind::TurnEnd)], true), Quiet::LeftRunning, "running subagent must never be overridden");

    assert_eq!(eval(&[event(3, Kind::Prompt), event(4, Kind::Error)], true), Quiet::Unknown, "error state must never be overridden");
}
