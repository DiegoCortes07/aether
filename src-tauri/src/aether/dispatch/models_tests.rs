//! The model and profile recommendation table (odd/tasks/aether-agent-control.md, T3; S2).
use super::models::{advise, role, Role};
use super::router::Kind;
use crate::assistant::actions::launch::engine_for;
use crate::assistant::models;
use crate::terminal::gentle_profiles::ProfileInfo;

fn profile(name: &str) -> ProfileInfo {
    ProfileInfo { name: name.into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: None, worker_model: None, active: false }
}

const KINDS: [Kind; 4] = [Kind::Frontend, Kind::Backend, Kind::Docs, Kind::General];

fn roles() -> Vec<Role> {
    let mut all = vec![Role::Design, Role::Explore, Role::Docs];
    all.extend(KINDS.iter().map(|k| Role::Code(*k)));
    all
}

#[test]
fn only_models_the_catalog_lists_are_ever_recommended() {
    for program in ["claude", "codex", "agy"] {
        let engine = engine_for(program).unwrap();
        for r in roles() {
            let name = advise(program, r, &[]).model.unwrap_or_else(|| panic!("{program} {r:?} has no model"));
            assert_eq!(models::find(engine, &name), Some(name.as_str()), "{program} {r:?}: {name} is not listed");
            assert!(models::is_valid(engine, &name));
        }
    }
}

#[test]
fn each_program_gets_the_model_the_recommendations_settled_for_that_work() {
    let name = |p: &str, r: Role| advise(p, r, &[]).model.unwrap();
    assert_eq!(name("claude", Role::Design), "claude-opus-5-5");
    assert_eq!(name("claude", Role::Code(Kind::Frontend)), "claude-sonnet-5-5");
    assert_eq!(name("claude", Role::Code(Kind::Backend)), "claude-sonnet-5-5");
    assert_eq!(name("claude", Role::Explore), "claude-haiku-5-5");
    assert_eq!(name("codex", Role::Code(Kind::Backend)), "gpt-6-astra");
    assert_eq!(name("codex", Role::Code(Kind::Frontend)), "gpt-6.1-terra");
    assert_eq!(name("codex", Role::Explore), "gpt-6-luna");
    assert_eq!(name("agy", Role::Docs), "gemini-4-hydrogen-medium");
    assert_eq!(name("agy", Role::Explore), "gemini-4-hydrogen-low");
    let a = advise("claude", Role::Design, &[]);
    assert!(a.reason.contains("Claude Opus 5.5") && a.reason.contains("diseño"), "{}", a.reason);
}

#[test]
fn opencode_has_no_catalog_so_nothing_is_invented() {
    let a = advise("opencode", Role::Design, &[profile("opus-sonnet-deepseek")]);
    assert_eq!((a.model, a.profile), (None, None));
    assert!(a.reason.contains("configurado"));
}

#[test]
fn gentle_shell_gets_the_profile_of_the_heuristics_table_when_it_is_saved() {
    let all: Vec<ProfileInfo> = ["opus-sonnet-deepseek", "opus-terra-deepseek", "opus-deepseek-fleet", "deepseek-only", "astra-deepseek-hybrid"].iter().map(|n| profile(n)).collect();
    let pick = |r: Role, list: &[ProfileInfo]| advise("gentle-shell", r, list).profile;
    assert_eq!(pick(Role::Design, &all).as_deref(), Some("opus-sonnet-deepseek"));
    assert_eq!(pick(Role::Code(Kind::Backend), &all).as_deref(), Some("opus-sonnet-deepseek"));
    assert_eq!(pick(Role::Docs, &all).as_deref(), Some("opus-deepseek-fleet"));
    assert_eq!(pick(Role::Explore, &all[3..]).as_deref(), Some("deepseek-only"), "the next preferred one when the first is not saved");
    assert_eq!(pick(Role::Code(Kind::Backend), &all[4..]).as_deref(), Some("astra-deepseek-hybrid"));
    assert!(advise("gentle-shell", Role::Docs, &all).reason.contains("opus-deepseek-fleet"));
}

#[test]
fn gentle_shell_never_gets_a_profile_that_is_not_saved() {
    let none = advise("gentle-shell", Role::Design, &[]);
    assert_eq!((none.model, none.profile), (None, None));
    assert!(none.reason.contains("no hay perfiles"));
    let other = advise("gentle-shell", Role::Design, &[profile("mine")]);
    assert_eq!(other.profile, None);
    assert!(other.reason.contains("mine") && other.reason.contains("opus-sonnet-deepseek"), "{}", other.reason);
}

#[test]
fn design_and_exploration_words_change_the_role_otherwise_the_kind_decides() {
    assert_eq!(role("define la arquitectura del módulo de pagos", Kind::Backend), Role::Design);
    assert_eq!(role("orquesta la migración", Kind::General), Role::Design);
    assert_eq!(role("explora el repositorio y dime qué hay", Kind::General), Role::Explore);
    assert_eq!(role("documenta el README", Kind::Docs), Role::Docs);
    assert_eq!(role("arregla el CSS", Kind::Frontend), Role::Code(Kind::Frontend));
}
