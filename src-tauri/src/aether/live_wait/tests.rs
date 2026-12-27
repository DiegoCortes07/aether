use super::*;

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
