use super::ranking::Means;
use super::router::{self, brief, classify, describe, Kind, Ranked, Recommendation, SUMMARY_CHARS, TITLE_CHARS};
use crate::terminal::gentle_profiles::ProfileInfo;
use crate::terminal::protocol::ProgramInfo;

/// What a machine with these programs has: every quota unread and the profile whose orchestrator is Opus.
fn means(programs: &[ProgramInfo]) -> Means {
    let profile = |name: &str| ProfileInfo { name: name.into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: false };
    Means { programs: programs.to_vec(), profiles: ["opus-sonnet-deepseek", "opus-deepseek-fleet", "gemini-anthropic-mix"].map(profile).to_vec(), ..Means::default() }
}

fn recommend(task: &str, programs: &[ProgramInfo]) -> Option<Recommendation> { router::recommend(task, &means(programs)) }
fn ranked(task: &str, programs: &[ProgramInfo]) -> Vec<Ranked> { router::ranked(task, &means(programs)) }
fn choose(explicit: &str, task: &str, programs: &[ProgramInfo]) -> Result<Recommendation, String> { router::choose(explicit, task, &means(programs)) }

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
fn docs_go_to_the_best_writer_and_a_quick_search_to_the_cheapest() {
    for task in ["documenta el módulo de cuotas en el README", "prepara las slides de la presentación", "investiga y resume cómo funciona el verificador"] {
        assert_eq!(classify(task), Kind::Docs, "{task}");
        let r = recommend(task, &all()).unwrap();
        assert_eq!((r.program.as_str(), r.top[0].model.as_deref()), ("agy", Some("gemini-4-neon-medium")), "{task}");
    }
    assert_eq!(classify("busca dónde se define el host ConPTY"), Kind::Search);
    let r = recommend("busca dónde se define el host ConPTY", &all()).unwrap();
    assert_eq!((r.program.as_str(), r.top[0].model.as_deref()), ("codex", Some("gpt-6-luna")));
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
fn the_order_of_the_agents_changes_with_the_work() {
    let cases: [(&str, Kind, &[&str]); 7] = [
        ("arregla el CSS de la pantalla", Kind::Frontend, &["claude", "gentle-shell", "codex", "agy", "opencode"]),
        ("implementa el parser en Rust con TDD", Kind::Backend, &["gentle-shell", "claude", "codex", "agy", "opencode"]),
        ("refactor grande del módulo de cuotas", Kind::Refactor, &["gentle-shell", "claude", "codex", "agy", "opencode"]),
        ("documenta el README", Kind::Docs, &["agy", "claude", "gentle-shell", "codex", "opencode"]),
        ("busca dónde se define el host", Kind::Search, &["codex", "claude", "agy", "gentle-shell", "opencode"]),
        ("revisa el diff de esta rama", Kind::Review, &["gentle-shell", "claude", "codex", "agy", "opencode"]),
        ("hazlo", Kind::General, &["claude", "gentle-shell", "codex", "agy", "opencode"]),
    ];
    for (task, kind, expected) in cases {
        assert_eq!(classify(task), kind, "{task}");
        // Claude Code and Gentle Shell run the same model here: the user's order of 2026-11-23 says which goes first.
        assert_eq!(chain(task), expected, "{task}");
    }
}

#[test]
fn review_refactor_and_search_words_decide_their_kind() {
    assert_eq!(classify("revisa los tests del backend"), Kind::Review, "a review beats the backend words it names");
    assert_eq!(classify("juzga el diff de la API"), Kind::Review);
    assert_eq!(classify("refactoriza el módulo de cuotas"), Kind::Refactor);
    assert_eq!(classify("refactor del backend en Rust con TDD"), Kind::Backend, "more backend words than refactor words");
    assert_eq!(classify("investiga cómo se guarda la sesión"), Kind::Search);
    let r = recommend("revisa el diff de esta rama", &all()).unwrap();
    assert!(r.reason.contains("Gentle Shell") && r.reason.contains("revisar un diff"), "{}", r.reason);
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
    assert_eq!(r.top.iter().map(|p| p.model.as_deref().unwrap()).collect::<Vec<_>>(), ["gpt-6.2-astra", "gpt-6.1-terra", "gpt-6-luna"], "the best of the agent that was named");
    assert!(choose("shell", "x", &all()).is_err(), "a bare shell is never an agent");
    assert!(choose("nope", "x", &all()).is_err());
    assert_eq!(choose("", "arregla el CSS", &all()).unwrap().program, "claude", "empty means recommend");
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
fn the_ranked_agents_are_the_startable_ones_best_first_and_each_says_why_it_stands_there() {
    let task = "arregla el CSS de la pantalla de ajustes";
    let mut programs = all();
    programs.retain(|p| p.id != "agy");
    let got = ranked(task, &programs);
    let ids: Vec<&str> = got.iter().map(|r| r.program.as_str()).collect();
    assert_eq!(ids, ["claude", "gentle-shell", "codex", "opencode"], "the console left out");
    assert_eq!(got[0].program, recommend(task, &programs).unwrap().program, "the first is what recommend picks");
    assert_eq!(got[0].why, "el encargo es de interfaz (UI, TUI o frontend); Claude Opus 5.6, aún sin resultados públicos: se estima por Claude Opus 5.5");
    assert_eq!(got[2].why, "opción 3 para este encargo; GPT-6.2-Astra, 2.º en Arena WebDev y 2.º en Arena Agent");
    assert_eq!(got[3].why, "opción 4 para este encargo; usa el modelo que tenga configurado; no hay resultados públicos con los que compararlo");
    for r in &got {
        assert_eq!(r.description, describe(&r.program));
        assert!(!r.description.is_empty() && !r.label.is_empty());
    }
}

#[test]
fn a_missing_ideal_agent_is_said_once() {
    let programs: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "gentle-shell").collect();
    let r = recommend("revisa el diff de la rama", &programs).unwrap();
    assert_eq!((r.program.as_str(), r.fallback), ("claude", true));
    assert!(r.reason.ends_with("(el ideal, Gentle Shell, no está disponible)"), "{}", r.reason);
    assert!(ranked("revisa el diff", &[prog("shell", "Consola", true)]).is_empty(), "nothing an agent can start, no tabs");
}

#[test]
fn choose_normalizes_program_aliases_and_never_falls_back_when_explicit_program_is_unavailable() {
    let programs = all();
    for alias in ["Claude Code", "claude-code", "CLAUDE", "claude_code"] {
        let pick = choose(alias, "investigar /live", &programs).unwrap_or_else(|e| panic!("{alias}: {e}"));
        assert_eq!(pick.program, "claude", "{alias}");
        assert!(pick.chosen, "{alias}");
    }
    assert_eq!(choose("Gentle Shell", "revisa tests", &programs).unwrap().program, "gentle-shell");
    assert_eq!(choose("Antigravity CLI", "investigar", &programs).unwrap().program, "agy");
    // When Claude is explicitly requested but unavailable, refuse clearly instead of falling back to agy.
    let without_claude: Vec<ProgramInfo> = all().into_iter().filter(|p| p.id != "claude").collect();
    assert!(choose("Claude Code", "investigar /live", &without_claude).is_err());
}
