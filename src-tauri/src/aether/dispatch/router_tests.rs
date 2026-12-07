use super::router::{brief, choose, classify, describe, ranked, recommend, Kind, SUMMARY_CHARS, TITLE_CHARS};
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
fn tdd_and_rust_backend_work_goes_to_gentle_shell_then_claude() {
    for task in ["implementa con TDD el parser en Rust", "añade pruebas al backend de la API", "corrige el test de cargo del servidor"] {
        assert_eq!(classify(task), Kind::Backend, "{task}");
        assert_eq!(recommend(task, &all()).unwrap().program, "gentle-shell", "{task}");
    }
    let no_gentle: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "gentle-shell").collect();
    let r = recommend("implementa el backend en Rust con TDD", &no_gentle).unwrap();
    assert_eq!(r.program, "claude");
    assert!(r.fallback && r.reason.contains("Gentle Shell") && r.reason.contains("no está disponible"), "{}", r.reason);
}

#[test]
fn docs_and_presentations_go_to_claude_and_quick_search_too() {
    for task in ["documenta el módulo de cuotas en el README", "prepara las slides de la presentación", "investiga y resume cómo funciona el verificador"] {
        assert_eq!(classify(task), Kind::Docs, "{task}");
        assert_eq!(recommend(task, &all()).unwrap().program, "claude", "{task}");
    }
    assert_eq!(classify("busca dónde se define el host ConPTY"), Kind::Search);
    assert_eq!(recommend("busca dónde se define el host ConPTY", &all()).unwrap().program, "claude");
}

/// The programs in the order the router would offer them: pick one, take it away, ask again.
fn chain(task: &str) -> Vec<String> {
    let mut left = all();
    let mut out = Vec::new();
    while let Some(r) = recommend(task, &left) {
        left.retain(|p| p.id != r.program);
        out.push(r.program);
    }
    out
}

#[test]
fn every_chain_is_the_one_decided_on_2026_11_23() {
    // docs/aether-agent-routing-decisions.md, "Agent chains per task": Gentle Shell and Claude first, Codex fourth
    // (except where the chain stops sooner), OpenCode last.
    let cases: [(&str, Kind, &[&str]); 7] = [
        ("arregla el CSS de la pantalla", Kind::Frontend, &["claude", "gentle-shell", "agy", "codex", "opencode"]),
        ("implementa el parser en Rust con TDD", Kind::Backend, &["gentle-shell", "claude", "agy", "codex", "opencode"]),
        ("refactor grande del módulo de cuotas", Kind::Refactor, &["gentle-shell", "claude", "agy", "codex", "opencode"]),
        ("documenta el README", Kind::Docs, &["claude", "gentle-shell", "agy", "codex"]),
        ("busca dónde se define el host", Kind::Search, &["claude", "agy"]),
        ("revisa el diff de esta rama", Kind::Review, &["gentle-shell", "claude", "agy", "codex"]),
        ("hazlo", Kind::General, &["claude", "gentle-shell", "agy", "codex", "opencode"]),
    ];
    for (task, kind, expected) in cases {
        assert_eq!(classify(task), kind, "{task}");
        let got = chain(task);
        assert_eq!(&got[..expected.len()], expected, "{task}");
        if expected.contains(&"codex") {
            assert_eq!(got.iter().position(|p| p == "codex"), expected.iter().position(|p| *p == "codex"), "{task}: Codex is fourth");
        }
        // Whatever the chain leaves out is only used once nothing in it can start.
        assert_eq!(got.len(), 5, "{task}: every startable program is eventually offered");
    }
}

#[test]
fn review_refactor_and_search_words_decide_their_kind() {
    assert_eq!(classify("revisa los tests del backend"), Kind::Review, "a review beats the backend words it names");
    assert_eq!(classify("juzga el diff de la API"), Kind::Review);
    assert_eq!(classify("refactoriza el módulo de cuotas"), Kind::Refactor);
    assert_eq!(classify("refactor del backend en Rust con TDD"), Kind::Refactor, "the requested refactor takes precedence over the technologies it names");
    assert_eq!(classify("investiga cómo se guarda la sesión"), Kind::Search);
    let r = recommend("revisa el diff de esta rama", &all()).unwrap();
    assert!(r.reason.contains("Gentle Shell") && r.reason.contains("revisar un diff"), "{}", r.reason);
}

#[test]
fn explicit_deliverable_routes_before_incidental_launch_vocabulary() {
    let cases = [
        ("Implementa la validación del brief de UI: documentacion, README, interfaz y pantallas", Kind::Backend, "gentle-shell"),
        ("Por favor, implementa con TDD el parser del README de la TUI", Kind::Backend, "gentle-shell"),
        ("Implementa una nueva interfaz para el parser de Rust con tests", Kind::Frontend, "claude"),
        ("Refactoriza el backend en Rust con TDD para la UI de React", Kind::Refactor, "gentle-shell"),
        ("Documenta la API, el parser y los tests del backend en Rust", Kind::Docs, "claude"),
        ("Review the React UI, frontend and CSS", Kind::Review, "gentle-shell"),
    ];
    for (task, kind, program) in cases {
        let chosen = recommend(task, &all()).unwrap();
        assert_eq!((chosen.kind, chosen.program.as_str()), (kind, program), "{task}");
        assert_eq!(ranked(task, &all())[0].program, program, "{task}");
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
    assert_eq!(choose("", "documenta el README", &all()).unwrap().program, "claude", "empty means recommend");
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

#[test]
fn the_ranked_agents_follow_the_chain_keep_only_startable_ones_and_say_why_each_stands_there() {
    let task = "arregla el CSS de la pantalla de ajustes";
    let mut programs = all();
    programs.retain(|p| p.id != "agy");
    let got = ranked(task, &programs);
    let ids: Vec<&str> = got.iter().map(|r| r.program.as_str()).collect();
    assert_eq!(ids, ["claude", "gentle-shell", "codex", "opencode"], "the chain of interface work, the console left out");
    assert_eq!(got[0].program, recommend(task, &programs).unwrap().program, "the first is what recommend picks");
    assert_eq!(got[0].why, "el encargo es de interfaz (UI, TUI o frontend)");
    assert_eq!(got[1].why, "opción 2 para este encargo: Claude Code va antes porque el encargo es de interfaz (UI, TUI o frontend)");
    for r in &got {
        assert_eq!(r.description, describe(&r.program));
        assert!(!r.description.is_empty() && !r.label.is_empty());
    }
}

#[test]
fn a_missing_ideal_agent_is_said_on_the_first_and_agents_outside_the_chain_come_last() {
    // Review work: Gentle Shell is the ideal one; without it Claude Code is first and says so. OpenCode is not in the
    // review chain and is still offered, last.
    let programs: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "gentle-shell").collect();
    let got = ranked("revisa el diff de la rama", &programs);
    let ids: Vec<&str> = got.iter().map(|r| r.program.as_str()).collect();
    assert_eq!(ids, ["claude", "agy", "codex", "opencode"]);
    assert_eq!(got[0].why, "el encargo es revisar un diff (el ideal, Gentle Shell, no está disponible)");
    assert_eq!(got[3].why, "no está en la cadena de este tipo de encargo; se ofrece por si prefieres usarlo");
    assert!(ranked("revisa el diff", &[prog("shell", "Consola", true)]).is_empty(), "nothing an agent can start, no tabs");
}
