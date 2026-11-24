use super::router::{brief, choose, classify, recommend, Kind, SUMMARY_CHARS, TITLE_CHARS};
use crate::terminal::protocol::ProgramInfo;

fn prog(id: &str, label: &str, available: bool) -> ProgramInfo {
    ProgramInfo { id: id.into(), label: label.into(), available, can_resume: false }
}

fn all() -> Vec<ProgramInfo> {
    vec![
        prog("shell", "Consola", true),
        prog("claude", "Claude Code", true),
        prog("codex", "Codex", true),
        prog("opencode", "OpenCode", true),
        prog("agy", "Antigravity CLI", true),
        prog("gentle-shell", "Gentle Shell", true),
    ]
}

#[test]
fn ui_tui_and_frontend_work_goes_to_claude_code() {
    for task in ["arregla el CSS de la pantalla de ajustes", "haz la TUI de la constelación", "nuevo componente React para el frontend", "mejora el diseño del botón"] {
        assert_eq!(classify(task), Kind::Frontend, "{task}");
        let r = recommend(task, &all()).unwrap();
        assert_eq!(r.program, "claude", "{task}");
        assert!(!r.fallback && !r.chosen);
        assert!(r.reason.contains("Claude Code") && r.reason.contains("interfaz"), "{}", r.reason);
    }
}

#[test]
fn tdd_and_rust_backend_work_goes_to_gentle_shell_then_codex() {
    for task in ["implementa con TDD el parser en Rust", "añade pruebas al backend de la API", "corrige el test de cargo del servidor"] {
        assert_eq!(classify(task), Kind::Backend, "{task}");
        assert_eq!(recommend(task, &all()).unwrap().program, "gentle-shell", "{task}");
    }
    let no_gentle: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "gentle-shell").collect();
    let r = recommend("refactor del backend en Rust con TDD", &no_gentle).unwrap();
    assert_eq!(r.program, "codex");
    assert!(r.fallback && r.reason.contains("Gentle Shell") && r.reason.contains("no está disponible"), "{}", r.reason);
}

#[test]
fn docs_and_quick_search_go_to_agy() {
    for task in ["documenta el módulo de cuotas en el README", "busca dónde se define el host ConPTY", "investiga y resume cómo funciona el verificador"] {
        assert_eq!(classify(task), Kind::Docs, "{task}");
        assert_eq!(recommend(task, &all()).unwrap().program, "agy", "{task}");
    }
}

#[test]
fn a_task_with_no_signal_defaults_to_claude_code_and_says_why() {
    assert_eq!(classify("hazlo"), Kind::General);
    let r = recommend("hazlo", &all()).unwrap();
    assert_eq!(r.program, "claude");
    assert!(r.reason.contains("general"), "{}", r.reason);
}

#[test]
fn a_tie_between_interface_and_backend_words_picks_the_interface() {
    // "TUI en Rust con tests": the spec routes TUI work to Claude Code even when it is written in Rust.
    assert_eq!(classify("una TUI en Rust con tests"), Kind::Frontend);
}

#[test]
fn only_spawnable_programs_are_suggested() {
    let programs = vec![prog("shell", "Consola", true), prog("test-shell", "Test", true), prog("claude", "Claude Code", false), prog("agy", "Antigravity CLI", true)];
    let r = recommend("arregla el CSS", &programs).unwrap();
    assert_eq!(r.program, "agy", "unavailable claude and bare shells are never suggested");
    assert!(r.fallback);
    assert!(recommend("arregla el CSS", &[prog("shell", "Consola", true)]).is_none(), "nothing to start is nothing to suggest");
}

#[test]
fn the_users_explicit_program_always_wins_and_must_be_startable() {
    let r = choose("codex", "arregla el CSS de la pantalla", &all()).unwrap();
    assert_eq!(r.program, "codex");
    assert!(r.chosen && !r.fallback && r.reason.contains("lo elegiste tú"), "{}", r.reason);
    assert!(choose("shell", "x", &all()).is_err(), "a bare shell is never an agent");
    assert!(choose("nope", "x", &all()).is_err());
    assert_eq!(choose("", "documenta el README", &all()).unwrap().program, "agy", "empty means recommend");
    assert!(choose("", "x", &[]).is_err());
}

#[test]
fn accents_and_case_do_not_change_the_kind() {
    assert_eq!(classify("DOCUMENTACIÓN del módulo"), Kind::Docs);
    assert_eq!(classify("documentacion del modulo"), Kind::Docs);
    assert_eq!(classify("Diseño de la Interfaz"), Kind::Frontend);
}

#[test]
fn a_task_is_named_on_one_line_and_cut_at_a_word() {
    assert_eq!(brief("arregla  el\nlogin ", TITLE_CHARS), "arregla el login", "a short task is shown whole, on one line");
    let long = "revisa por qué se duplican los subagentes de antigravity en el radar y propón un arreglo";
    assert_eq!(brief(long, 40), "revisa por qué se duplican los…", "never cut inside a word");
    assert_eq!(brief("arregla el login del panel", 17), "arregla el login…", "a cut that lands on a word's end keeps the word");
    assert_eq!(brief(&"x".repeat(50), 10), format!("{}…", "x".repeat(9)), "one endless word is cut where it must");
    assert_eq!(brief(" \n ", TITLE_CHARS), "");
    assert!(brief(&long.repeat(4), SUMMARY_CHARS).chars().count() <= SUMMARY_CHARS);
}

#[test]
fn two_simultaneous_tasks_keep_names_that_tell_them_apart() {
    let (ui, api) = ("arregla el CSS del menú lateral de ajustes", "implementa el endpoint de facturas con TDD");
    assert_ne!(brief(ui, TITLE_CHARS), brief(api, TITLE_CHARS));
    assert_eq!(brief(ui, TITLE_CHARS), ui);
    assert!(SUMMARY_CHARS > TITLE_CHARS, "the prompt summary says more than the name of the task");
}
