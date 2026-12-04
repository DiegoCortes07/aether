use super::*;
use crate::model::{Agent, Confidence, Kind};

const IDLE: u64 = DEFAULT_IDLE_MS;

fn screen(text: &str) -> Vec<String> { text.lines().map(str::to_owned).collect() }

fn detect_at(program: &str, text: &str, unchanged: u64, since_event: u64) -> Option<String> {
    detect(&Observation { program, screen: &screen(text), unchanged_ms: unchanged, since_event_ms: since_event }, IDLE)
}

const CODEX: &str = include_str!("../../tests/fixtures/pty_wait/codex-approval.txt");
const OPENCODE: &str = include_str!("../../tests/fixtures/pty_wait/opencode-permission.txt");
const AGY: &str = include_str!("../../tests/fixtures/pty_wait/agy-approval.txt");
const CHAT_QUESTION: &str = include_str!("../../tests/fixtures/pty_wait/codex-chat-question.txt");
const MID_OUTPUT: &str = include_str!("../../tests/fixtures/pty_wait/mid-output.txt");
const CARGO_BUILD: &str = include_str!("../../tests/fixtures/agent_digest/cargo-build.stderr");
const NPM_INSTALL: &str = include_str!("../../tests/fixtures/agent_digest/npm-install.stderr");
const NPM_RETRY: &str = include_str!("../../tests/fixtures/agent_digest/npm-retry.stderr");

#[test]
fn real_approval_screens_are_detected_only_after_the_idle_threshold() {
    for (program, text, needle) in [("codex", CODEX, "Would you like to run"), ("opencode", OPENCODE, "Permission required"), ("agy", AGY, "(y/n)")] {
        assert_eq!(detect_at(program, text, IDLE - 1, IDLE), None, "{program}: screen still moving");
        assert_eq!(detect_at(program, text, IDLE, IDLE - 1), None, "{program}: an agent event is recent");
        let detail = detect_at(program, text, IDLE, IDLE).unwrap_or_else(|| panic!("{program}: not detected"));
        assert!(detail.contains(needle), "{program}: {detail}");
        assert!(detail.chars().count() <= MAX_DETAIL_CHARS);
    }
}

#[test]
fn ordinary_build_and_install_output_is_never_a_waiting_prompt_however_quiet() {
    for (name, text) in [("cargo", CARGO_BUILD), ("npm-install", NPM_INSTALL), ("npm-retry", NPM_RETRY), ("mid-output", MID_OUTPUT)] {
        for program in ["codex", "opencode", "agy"] {
            assert_eq!(detect_at(program, text, 10 * 60_000, 10 * 60_000), None, "{name} on {program}");
        }
    }
}

#[test]
fn a_question_the_agent_asked_in_chat_above_its_composer_is_not_a_permission() {
    assert_eq!(detect_at("codex", CHAT_QUESTION, 10 * 60_000, 10 * 60_000), None);
}

#[test]
fn only_the_bottom_lines_count() {
    let buried = format!("{AGY}{}", "building crate foo\n".repeat(BOTTOM_LINES + 2));
    assert_eq!(detect_at("agy", &buried, IDLE, IDLE), None);
    let padded = format!("{AGY}\n\n   \n");
    assert!(detect_at("agy", &padded, IDLE, IDLE).is_some(), "trailing blank lines are not lines");
}

#[test]
fn programs_without_a_native_hook_only() {
    for program in ["claude", "gentle-shell", "shell", ""] {
        assert_eq!(detect_at(program, AGY, IDLE, IDLE), None, "{program}");
    }
}

#[test]
fn the_threshold_override_is_clamped_and_garbage_falls_back_to_the_default() {
    assert_eq!(idle_ms_from(None), DEFAULT_IDLE_MS);
    assert_eq!(idle_ms_from(Some("45")), 45_000);
    assert_eq!(idle_ms_from(Some(" 30 ")), 30_000);
    assert_eq!(idle_ms_from(Some("0")), MIN_IDLE_MS);
    assert_eq!(idle_ms_from(Some("1")), MIN_IDLE_MS);
    assert_eq!(idle_ms_from(Some("999999")), MAX_IDLE_MS);
    assert_eq!(idle_ms_from(Some("soon")), DEFAULT_IDLE_MS);
    assert_eq!(idle_ms_from(Some("-5")), DEFAULT_IDLE_MS);
}

fn sample<'a>(screen: &'a [String], unchanged: u64, now: u64) -> Sample<'a> {
    Sample { program: "codex", terminal: "t1", session_id: Some("codex-1"), project: "/w/p", screen, unchanged_ms: unchanged, since_event_ms: unchanged, now }
}

#[test]
fn a_waiting_span_emits_one_inferred_request_then_one_resolution() {
    let waiting = screen(CODEX);
    let moved = screen("Working on it...\n");
    let mut t = Tracker::new(IDLE);
    assert!(t.poll(&sample(&waiting, IDLE - 1, 1_000)).is_none());
    let ask = t.poll(&sample(&waiting, IDLE, 2_000)).expect("request");
    assert_eq!((ask.kind, ask.agent, ask.session_id.as_str(), ask.confidence), (Kind::PermissionRequest, Agent::Codex, "codex-1", Some(Confidence::InferredPty)));
    assert_eq!((ask.project.as_deref(), ask.source.as_deref(), ask.ts), (Some("/w/p"), Some("pty"), 2_000));
    assert!(ask.detail.as_deref().unwrap().contains("Would you like"));
    assert!(t.poll(&sample(&waiting, IDLE + 5_000, 7_000)).is_none(), "once per span");
    let done = t.poll(&sample(&moved, 0, 8_000)).expect("resolution");
    assert_eq!((done.kind, done.confidence, done.session_id.as_str()), (Kind::PermissionResolved, Some(Confidence::InferredPty), "codex-1"));
    assert!(t.poll(&sample(&moved, 0, 9_000)).is_none());
    let again = t.poll(&sample(&waiting, IDLE, 90_000)).expect("a new span asks again");
    assert_ne!(again.id, ask.id);
}

#[test]
fn a_session_that_is_not_linked_to_an_agent_session_emits_nothing() {
    let waiting = screen(CODEX);
    let mut t = Tracker::new(IDLE);
    let mut s = sample(&waiting, IDLE, 1_000);
    s.session_id = None;
    assert!(t.poll(&s).is_none());
}

#[test]
fn the_tracker_is_bounded_and_forgets_closed_terminals() {
    let waiting = screen(CODEX);
    let mut t = Tracker::new(IDLE);
    for i in 0..(MAX_TRACKED + 10) {
        let id = format!("t{i}");
        let mut s = sample(&waiting, IDLE, 1_000);
        s.terminal = &id;
        t.poll(&s);
    }
    assert!(t.tracked() <= MAX_TRACKED);
    t.retain(|_| false);
    assert_eq!(t.tracked(), 0);
}
