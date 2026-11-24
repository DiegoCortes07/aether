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

#[test]
fn gentle_shell_derives_across_gemini_profiles_when_provider_quota_is_low() {
    use super::models::advise_with_quota;
    use crate::aether::quota::QuotaRemaining;
    let presets = crate::terminal::gentle_profiles::preset_profiles();

    // 1. All providers healthy -> claude-gemini for code/design
    let healthy = QuotaRemaining { claude: Some(80.0), codex: Some(80.0), agy: Some(90.0), deepseek: Some(90.0) };
    let pick = advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &presets, &healthy);
    assert_eq!(pick.profile.as_deref(), Some("claude-gemini"));

    // 2. Claude exhausted (5% left) -> derives to openai-gemini
    let no_claude = QuotaRemaining { claude: Some(5.0), codex: Some(75.0), agy: Some(90.0), deepseek: Some(90.0) };
    let pick = advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &presets, &no_claude);
    assert_eq!(pick.profile.as_deref(), Some("openai-gemini"));
    assert!(pick.reason.contains("cuota"), "{}", pick.reason);

    // 3. Claude (5%) and OpenAI (8%) both exhausted -> derives to deepseek-gemini
    let no_claude_or_openai = QuotaRemaining { claude: Some(5.0), codex: Some(8.0), agy: Some(85.0), deepseek: Some(80.0) };
    let pick = advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &presets, &no_claude_or_openai);
    assert_eq!(pick.profile.as_deref(), Some("deepseek-gemini"));

    // 4. Claude, OpenAI, and DeepSeek exhausted -> derives to solo-gemini
    let only_gemini = QuotaRemaining { claude: Some(4.0), codex: Some(6.0), agy: Some(88.0), deepseek: Some(3.0) };
    let pick = advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &presets, &only_gemini);
    assert_eq!(pick.profile.as_deref(), Some("solo-gemini"));
}

#[test]
fn every_suggestion_carries_a_short_reason_of_its_own() {
    use super::models::advise_with_quota;
    use crate::aether::quota::QuotaRemaining;
    assert_eq!(advise("claude", Role::Design, &[]).why, "diseño y orquestación");
    let pick = advise("gentle-shell", Role::Code(Kind::Backend), &[profile("opus-sonnet-deepseek")]);
    assert_eq!(pick.why, "backend riguroso: Opus o Astra al mando con subagentes multi-proveedor");
    assert!(pick.reason.contains(&pick.why), "the long reason still says it: {}", pick.reason);
    // A profile reached because another one ran out of quota says so, briefly.
    let presets = crate::terminal::gentle_profiles::preset_profiles();
    let no_claude = QuotaRemaining { claude: Some(5.0), codex: Some(75.0), agy: Some(90.0), deepseek: Some(90.0) };
    let derived = advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &presets, &no_claude);
    assert_eq!(derived.profile.as_deref(), Some("openai-gemini"));
    assert!(derived.why.ends_with("; evita Claude por cuota baja"), "{}", derived.why);
    assert!(derived.why.chars().count() <= 120, "short enough for one line: {}", derived.why);
    // Nothing recommended, nothing to explain.
    assert!(advise("gentle-shell", Role::Design, &[]).why.is_empty());
    assert!(advise("opencode", Role::Design, &[]).why.is_empty());
}

#[test]
fn every_offered_model_and_effort_is_one_the_launch_accepts() {
    use super::models::choices;
    use crate::assistant::actions::launch::validate;
    for program in ["claude", "codex", "agy", "gentle-shell"] {
        let offered = choices(program);
        assert!(!offered.is_empty(), "{program}");
        for (model, efforts) in &offered {
            assert!(validate(program, model, "", "").is_ok(), "{program} {model}");
            for effort in efforts {
                assert!(validate(program, model, effort, "").is_ok(), "{program} {model} {effort}: an offered choice must be startable");
            }
        }
    }
    let ids = |program: &str| choices(program).into_iter().map(|(model, _)| model).collect::<Vec<_>>();
    assert_eq!(ids("claude"), models::names("claude"), "the catalog's own order, default first");
    assert_eq!(ids("gentle-shell"), crate::terminal::launch_models::gentle_shell_names());
    assert!(choices("claude").iter().any(|(model, efforts)| *model == "claude-opus-5-5" && efforts.contains(&"high")));
    assert!(choices("gentle-shell").iter().all(|(_, efforts)| efforts.contains(&"xhigh")));
    // Antigravity carries the effort in the model id, and OpenCode takes any plain model name.
    assert!(choices("agy").iter().all(|(_, efforts)| efforts.is_empty()));
    assert!(choices("opencode").is_empty() && choices("shell").is_empty());
}
