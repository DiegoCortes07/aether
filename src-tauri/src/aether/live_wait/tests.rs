use super::*;

fn host(id: &str, program: &str, idle_ms: Option<u64>) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: program.into(), title: String::new(), cwd: "C:/project".into(),
        linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms, agents: vec![],
    }
}

#[test]
fn only_live_unique_idle_hosts_produce_current_signals_and_legacy_hosts_need_two_readings() {
    let mut reader = Reader::default();
    let now = Instant::now();
    let ask = |_: &str| Some(screen("Allow this action? (y/n)"));
    let mut hosts = vec![
        host("one", "codex", Some(6_000)), host("two", "agy", None),
        host("busy", "opencode", Some(1)), host("closed", "codex", Some(9_000)),
        host("other", "shell", Some(9_000)), host("dup", "agy", Some(9_000)), host("dup", "agy", Some(9_000)),
    ];
    hosts[3].alive = false;
    let candidates = eligible(&hosts, 5_000);
    let first = reader.scan(&candidates, now, 5_000, ask);
    assert_eq!(first.len(), 1);
    assert!(first[0].matches(&hosts[0]));
    assert_eq!(first[0].source.linked, None);
    let later = now + Duration::from_secs(6);
    assert_eq!(reader.scan(&candidates, later, 5_000, ask).len(), 2);
    hosts[0].started_ms += 1;
    assert!(!first[0].matches(&hosts[0]), "never transfer a wait to a reused host id");
    assert!(reader.scan(&candidates, later, 5_000, |_| None).is_empty());
    assert!(reader.scan(&candidates, later, 5_000, |_| Some(screen("working…"))).is_empty());
    assert!(reader.scan(&[], later, 5_000, ask).is_empty());
}

#[test]
fn a_busy_roster_does_not_starve_the_last_host_or_reuse_a_shells_previous_agent() {
    let mut hosts: Vec<_> = (0..PROBES + 1).map(|i| host(&format!("h{i}"), "opencode", Some(8_000))).collect();
    let last = hosts.last_mut().unwrap();
    last.program = "shell".into();
    last.agents.push(crate::terminal::console::AgentRun {
        run_id: Some("a".into()), agent: "agy".into(), cwd: last.cwd.clone(), started_ms: 10,
        ended_ms: None, session_id: Some("linked".into()),
    });
    let mut reader = Reader::default();
    let now = Instant::now();
    let candidates = eligible(&hosts, 5_000);
    let ask = |_: &str| Some(screen("Choose an option:\n1. A\n2. B\nEnter to select"));
    let first = reader.scan(&candidates, now, 5_000, ask);
    assert!(first.len() <= PROBES);
    let all = reader.scan(&candidates, now, 5_000, ask);
    let last = hosts.last_mut().unwrap();
    let active = all.iter().find(|w| w.matches(last)).expect("the last agent is sampled too");
    assert_eq!(active.source.linked.as_deref(), Some("linked"));
    assert_eq!(active.prompt.need, Need::Answer);
    last.agents[0].ended_ms = Some(20);
    assert!(!active.matches(last));
    assert!(!reader.scan(&eligible(&hosts, 5_000), now, 5_000, ask).contains(active));
}

fn screen(text: &str) -> Vec<String> { text.lines().map(str::to_owned).collect() }

#[test]
fn a_live_modal_is_not_a_question_in_the_scrollback_or_an_ordinary_sentence() {
    for (program, example) in [
        ("codex", include_str!("../../../tests/fixtures/pty_wait/codex-approval.txt")),
        ("opencode", include_str!("../../../tests/fixtures/pty_wait/opencode-permission.txt")),
        ("agy", include_str!("../../../tests/fixtures/pty_wait/agy-approval.txt")),
    ] {
        let mut rows = screen(example);
        rows.resize(32, String::new());
        assert_eq!(detect(program, &rows).unwrap().need, Need::Permission, "{program}");
        assert_eq!(detect("claude", &rows), None);
        assert_eq!(detect("shell", &rows), None);
        rows.push("› Ask Codex to do something".into());
        assert_eq!(detect(program, &rows), None, "answered: {program}");
    }
    for example in [
        include_str!("../../../tests/fixtures/pty_wait/codex-chat-question.txt"),
        include_str!("../../../tests/fixtures/pty_wait/mid-output.txt"),
        "Would you like a summary?",
        "Choose a theme for the app?\nWriting the design…",
        "Which path?\n1. Blue\n2. Green",
        "Allow once    Reject\n> New prompt",
        "Working…\nPress enter to send",
    ] {
        assert_eq!(detect("codex", &screen(example)), None, "{example}");
    }
}

#[test]
fn a_choice_or_text_dialog_asks_for_an_answer_not_permission_to_run_a_command() {
    for (program, example) in [
        ("codex", "Which folder?\n› 1. Alpha\n  2. Beta\nPress enter to confirm or esc to cancel"),
        ("opencode", "┃ Which folder?\n┃ Alpha   Beta\n⇆ select   enter confirm"),
        ("agy", "Choose an option:\n  1. Alpha\n  2. Beta\nEnter to select"),
        ("codex", "Your preference?\nType your answer\nEnter to submit"),
    ] {
        let rows = screen(example);
        let prompt = detect(program, &rows).unwrap();
        assert_eq!(prompt.need, Need::Answer, "{program}");
        assert_eq!(detect(program, &screen(&example.replace(' ', ""))).unwrap().need, Need::Answer);
        assert_eq!(detect(program, &rows), Some(prompt));
        assert_ne!(detect(program, &screen(&example.replace('?', " now?").replace("Alpha", "Gamma"))), Some(prompt));
        assert!(!format!("{prompt:?}").contains("Alpha"));
        assert!(super::super::first_task::asks_now(program, &rows));
    }
}
