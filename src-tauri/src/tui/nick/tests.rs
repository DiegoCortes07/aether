use super::*;

#[test]
fn a_prompt_gives_its_first_two_significant_words() {
    assert_eq!(from_text("Arregla los tests del login").as_deref(), Some("arregla tests"));
    assert_eq!(from_text("please fix the flaky Tests in CI").as_deref(), Some("fix flaky"));
    assert_eq!(from_text("Hola, ¿puedes por favor revisar la caché?").as_deref(), Some("revisar caché"));
}

#[test]
fn task_titles_keep_the_readable_assignment_instead_of_only_a_two_word_nickname() {
    assert_eq!(task_from_text("Revisar confirmaciones de permisos").as_deref(), Some("Revisar confirmaciones de permisos"));
    assert_eq!(task_from_text("Revisar confirmaciones. C:/private/customer").as_deref(), Some("Revisar confirmaciones"));
    assert_eq!(task_from_text("por favor, arregla los tests del login").as_deref(), Some("por favor, arregla los tests del login"));
    assert_eq!(task_from_text(""), None);
}

#[test]
fn mission_task_titles_use_the_recorded_objective_and_never_show_worktree_paths() {
    use crate::persistence::MissionBrief;
    let brief = MissionBrief {
        id: "abc123".into(), created_ms: 1, slug: "confirmaciones-agentes".into(), branch: String::new(),
        worktree: r"C:\private\worktrees\task".into(), objective: "Mejorar confirmaciones y encargos".into(), why: None,
    };
    let title = task_from_brief(&brief).unwrap();
    assert_eq!(title, "Mejorar confirmaciones y encargos");
    assert!(!title.contains("private") && !title.contains("worktrees"));
}

#[test]
fn a_prompt_with_one_significant_word_gives_that_word() {
    assert_eq!(from_text("por favor, tests").as_deref(), Some("tests"));
}

#[test]
fn nothing_significant_gives_no_nickname() {
    assert_eq!(from_text(""), None);
    assert_eq!(from_text("   \n\t "), None);
    assert_eq!(from_text("hola, por favor, a el de ?! x y"), None);
    assert_eq!(from_text("--- ... ---"), None);
}

#[test]
fn control_and_escape_characters_never_reach_the_nickname() {
    assert_eq!(from_text("\u{1b}[31mfix\u{1b}[0m\u{7} parser").as_deref(), Some("fix parser"));
    let nick = from_text("fix\u{0}bug\r\nnow").unwrap();
    assert!(!nick.chars().any(char::is_control), "{nick:?}");
}

#[test]
fn accents_stay_and_case_is_folded() {
    assert_eq!(from_text("ÁRBOL Ñandú").as_deref(), Some("árbol ñandú"));
}

#[test]
fn the_nickname_is_cut_at_fourteen_characters_on_a_word_boundary() {
    // «refactorizacion» (15) alone is cut to 14 characters.
    assert_eq!(from_text("refactorizacion grande").as_deref(), Some("refactorizacio"));
    // Two words that do not fit together keep only the first.
    assert_eq!(from_text("migrar database").as_deref(), Some("migrar"));
    // Exactly 14 fits: «abcdefg hijklm».
    assert_eq!(from_text("abcdefg hijklm").as_deref(), Some("abcdefg hijklm"));
    for text in ["ñandúñandúñandúñandú", "日本語日本語日本語日本語日本語日本語 テスト", "aaaaaaaaaaaaaaaaaaaaaaaa"] {
        assert!(from_text(text).unwrap().chars().count() <= MAX_CHARS, "{text}");
    }
}

#[test]
fn a_mission_slug_gives_its_first_two_parts() {
    assert_eq!(from_slug("fix-login-redirect").as_deref(), Some("fix login"));
    assert_eq!(from_slug("el-arreglo-de-tests").as_deref(), Some("arreglo tests"));
    assert_eq!(from_slug("panel"), Some("panel".into()));
    assert_eq!(from_slug("a-de-1"), None);
    assert_eq!(from_slug(""), None);
    assert_eq!(from_slug("migrar-database").as_deref(), Some("migrar"));
}

#[test]
fn mission_labels_do_not_turn_paths_or_secrets_into_words() {
    assert_eq!(mission_prose(r"Pulir C:\private customer\config").as_deref(), Some("pulir"));
    assert_eq!(mission_prose("/private/customer/tests"), None);
    assert_eq!(mission_prose(&format!("sk-{}", "x".repeat(20))), None);
}

#[test]
fn a_repeated_nickname_gets_a_numeric_suffix() {
    assert_eq!(disambiguate("tests", &[]), "tests");
    assert_eq!(disambiguate("tests", &["docs"]), "tests");
    assert_eq!(disambiguate("tests", &["tests"]), "tests·2");
    assert_eq!(disambiguate("tests", &["tests", "tests·2"]), "tests·3");
    assert_eq!(disambiguate("tests", &["tests·2"]), "tests", "a free base name is kept");
}

#[test]
fn the_chip_follows_the_state_and_the_tool() {
    assert_eq!(chip("waiting-permission", Some("Bash")), Some(PAUSE));
    assert_eq!(chip("waiting-answer", None), Some(ASK));
    assert_eq!(chip("error", None), Some(ERROR));
    for tool in ["Edit", "Write", "MultiEdit", "NotebookEdit", "apply_patch", "edit", "write", "WRITE_FILE"] {
        assert_eq!(chip("running-tool", Some(tool)), Some(EDIT), "{tool}");
    }
    for tool in ["Read", "Grep", "Glob", "LS", "WebFetch", "WebSearch", "read_file", "find_files", "list_dir"] {
        assert_eq!(chip("running-tool", Some(tool)), Some(SEARCH), "{tool}");
    }
    for tool in ["Bash", "shell", "exec", "command", "run_shell_command", "terminal_run"] {
        assert_eq!(chip("working", Some(tool)), Some(COMMAND), "{tool}");
    }
    assert_eq!(chip("running-tool", Some("Task")), Some(TOOL));
    assert_eq!(chip("running-tool", None), Some(TOOL));
    assert_eq!(chip("working", None), None);
    for state in ["idle", "interrupted", "ended"] {
        assert_eq!(chip(state, Some("Bash")), Some(REST), "{state}");
    }
}

#[test]
fn no_current_observation_has_no_chip() {
    assert_eq!(chip("host-stale", Some("Edit")), None);
    assert_eq!(chip("host-stale", None), None);
    assert_eq!(chip("host-exited", None), None);
    assert_eq!(chip("host-alive", None), None);
    assert_eq!(chip("unknown-state", None), None);
}

#[test]
fn every_chip_glyph_is_one_cell_wide() {
    for glyph in GLYPHS {
        assert_eq!(ratatui::text::Span::raw(glyph).width(), 1, "{glyph}");
        assert_eq!(glyph.chars().count(), 1, "{glyph} must be one scalar, no variation selector");
    }
}
