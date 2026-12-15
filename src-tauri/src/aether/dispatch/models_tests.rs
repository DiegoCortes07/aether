//! The model and profile recommendation table (odd/tasks/aether-agent-control.md, T3; S2).
use super::models::{advise, advise_with_quota, role, Role};
use super::router::Kind;
use crate::aether::quota::QuotaRemaining;
use crate::assistant::actions::launch::engine_for;
use crate::assistant::models;
use crate::terminal::gentle_profiles::ProfileInfo;

fn profile(name: &str) -> ProfileInfo {
    ProfileInfo { name: name.into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: None, worker_model: None, active: false }
}

const KINDS: [Kind; 7] = [Kind::Frontend, Kind::Backend, Kind::Refactor, Kind::Docs, Kind::Search, Kind::Review, Kind::General];

fn roles() -> Vec<Role> {
    let mut all = vec![Role::Design, Role::Explore, Role::Docs, Role::Review, Role::HighRisk, Role::LongSession];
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
    assert_eq!(name("claude", Role::Code(Kind::Frontend)), "claude-opus-5-5");
    assert_eq!(name("claude", Role::Code(Kind::Backend)), "claude-opus-5-5");
    assert_eq!(name("claude", Role::Docs), "claude-opus-5-5");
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
    let presets = crate::terminal::gentle_profiles::preset_profiles();

    // 1. All providers healthy -> gemini-anthropic-mix for high-risk work
    let healthy = QuotaRemaining { claude: Some(80.0), codex: Some(80.0), agy: Some(90.0), deepseek: Some(90.0) };
    let pick = advise_with_quota("gentle-shell", Role::HighRisk, &presets, &healthy);
    assert_eq!(pick.profile.as_deref(), Some("gemini-anthropic-mix"));

    // 2. Claude exhausted (5% left) -> derives to gemini-openai-mix
    let no_claude = QuotaRemaining { claude: Some(5.0), codex: Some(75.0), agy: Some(90.0), deepseek: Some(90.0) };
    let pick = advise_with_quota("gentle-shell", Role::HighRisk, &presets, &no_claude);
    assert_eq!(pick.profile.as_deref(), Some("gemini-openai-mix"));
    assert!(pick.reason.contains("cuota"), "{}", pick.reason);

    // 3. Claude (5%) and OpenAI (8%) both exhausted -> derives to gemini-deepseek-mix
    let no_claude_or_openai = QuotaRemaining { claude: Some(5.0), codex: Some(8.0), agy: Some(85.0), deepseek: Some(80.0) };
    let pick = advise_with_quota("gentle-shell", Role::HighRisk, &presets, &no_claude_or_openai);
    assert_eq!(pick.profile.as_deref(), Some("gemini-deepseek-mix"));

    // 4. Claude, OpenAI, and DeepSeek exhausted -> derives to gemini-only
    let only_gemini = QuotaRemaining { claude: Some(4.0), codex: Some(6.0), agy: Some(88.0), deepseek: Some(3.0) };
    let pick = advise_with_quota("gentle-shell", Role::HighRisk, &presets, &only_gemini);
    assert_eq!(pick.profile.as_deref(), Some("gemini-only"));
}

fn bare(name: &str) -> ProfileInfo {
    ProfileInfo { name: name.into(), orchestrator_model: None, orchestrator_thinking: None, worker_model: None, active: false }
}

/// Every profile the routing decisions name, so each quota row can be checked against the whole list.
fn saved() -> Vec<ProfileInfo> {
    [
        "opus-sonnet-deepseek", "opus-terra-deepseek", "astra-deepseek-hybrid", "sol-deepseek-economy", "opus-sonnet-balanced",
        "opus-terra-economy", "astra-terra-balanced", "deepseek-only", "gemini-only", "opus-deepseek-fleet", "gemini-anthropic-mix",
        "openai-anthropic-latest", "opus-sol-cross", "gemini-openai-mix", "gemini-deepseek-mix",
    ].iter().map(|n| bare(n)).collect()
}

/// Remaining quota per provider in the order Anthropic, OpenAI, Gemini, DeepSeek; `None` is "no reading".
fn quota(a: Option<f64>, o: Option<f64>, g: Option<f64>, d: Option<f64>) -> QuotaRemaining {
    QuotaRemaining { claude: a, codex: o, agy: g, deepseek: d }
}

fn pick(role: Role, q: QuotaRemaining) -> String {
    advise_with_quota("gentle-shell", role, &saved(), &q).profile.expect("a saved profile fits")
}

#[test]
fn normal_work_follows_the_quota_table_of_the_routing_decisions() {
    let w = Role::Code(Kind::Backend);
    let (hi, low, out) = (Some(80.0), Some(10.0), Some(0.0));
    assert_eq!(pick(w, quota(hi, hi, hi, hi)), "opus-sonnet-deepseek", "A + D");
    assert_eq!(pick(w, quota(low, hi, hi, hi)), "opus-terra-deepseek", "A low + D");
    assert_eq!(pick(w, quota(out, hi, hi, hi)), "astra-deepseek-hybrid", "A out + O + D");
    assert_eq!(pick(w, quota(out, low, hi, hi)), "sol-deepseek-economy", "A out + O low + D");
    assert_eq!(pick(w, quota(hi, None, None, out)), "opus-sonnet-balanced", "A, no D");
    assert_eq!(pick(w, quota(low, hi, None, out)), "opus-terra-economy", "A low + O, no D");
    assert_eq!(pick(w, quota(out, hi, None, out)), "astra-terra-balanced", "O only");
    assert_eq!(pick(w, quota(out, out, None, hi)), "deepseek-only", "D only");
    assert_eq!(pick(w, quota(out, out, hi, out)), "gemini-only", "G only");
    assert_eq!(pick(Role::Code(Kind::Frontend), quota(hi, hi, hi, hi)), "opus-sonnet-deepseek", "frontend uses the default profile");
    assert_eq!(pick(w, QuotaRemaining::default()), "opus-sonnet-deepseek", "no readings never block a profile");
}

#[test]
fn high_risk_work_and_diff_review_get_claude_gemini_and_derive_by_quota() {
    let (hi, low, out) = (Some(80.0), Some(10.0), Some(0.0));
    for role in [Role::HighRisk, Role::Review] {
        assert_eq!(pick(role, quota(hi, hi, hi, hi)), "gemini-anthropic-mix", "{role:?}: A + G");
        assert_eq!(pick(role, quota(hi, hi, low, hi)), "openai-anthropic-latest", "{role:?}: A + O, G low");
        assert_eq!(pick(role, quota(low, hi, hi, hi)), "gemini-openai-mix", "{role:?}: A low + O + G");
        assert_eq!(pick(role, quota(low, low, hi, hi)), "gemini-deepseek-mix", "{role:?}: A and O low + G + D");
        assert_eq!(pick(role, quota(out, out, hi, out)), "gemini-only", "{role:?}: G only");
    }
    let a = advise_with_quota("gentle-shell", Role::Review, &saved(), &QuotaRemaining::default());
    assert!(a.reason.contains("gemini-anthropic-mix") && a.reason.contains("revisión"), "{}", a.reason);
}

#[test]
fn long_sessions_and_docs_get_the_deepseek_fleet_while_anthropic_has_quota() {
    let (hi, out) = (Some(80.0), Some(0.0));
    for role in [Role::LongSession, Role::Docs] {
        assert_eq!(pick(role, quota(hi, hi, hi, hi)), "opus-deepseek-fleet", "{role:?}");
        assert_eq!(pick(role, quota(out, hi, hi, hi)), "astra-deepseek-hybrid", "{role:?}: Anthropic out derives like normal work");
    }
}

#[test]
fn roles_follow_review_risk_and_refactor_words() {
    assert_eq!(role("revisa el diff de esta rama", Kind::Review), Role::Review);
    assert_eq!(role("corrige la concurrencia del servidor", Kind::Backend), Role::HighRisk);
    assert_eq!(role("migración de la base de datos", Kind::Backend), Role::HighRisk);
    assert_eq!(role("refactoriza el módulo de seguridad", Kind::Refactor), Role::HighRisk, "many areas needing strong verification");
    assert_eq!(role("refactoriza el módulo de cuotas", Kind::Refactor), Role::LongSession);
    assert_eq!(role("busca dónde se define el host", Kind::Search), Role::Explore);
    assert_eq!(role("arregla la seguridad del CSS", Kind::Frontend), Role::Code(Kind::Frontend), "only backend work and refactors are high risk");
}

#[test]
fn agy_suggests_neon_not_argon() {
    let name = |r: Role| advise("agy", r, &[]).model.unwrap();
    assert_eq!(name(Role::Review), "gemini-4-neon-xhigh");
    for r in [Role::Design, Role::HighRisk, Role::LongSession, Role::Code(Kind::Backend), Role::Code(Kind::Frontend)] {
        assert_eq!(name(r), "gemini-4-neon-high", "{r:?}");
    }
    assert_eq!(name(Role::Explore), "gemini-4-hydrogen-low");
    assert_eq!(name(Role::Docs), "gemini-4-hydrogen-medium");
}

#[test]
fn every_suggestion_carries_a_short_reason_of_its_own() {
    use super::models::advise_with_quota;
    use crate::aether::quota::QuotaRemaining;
    assert_eq!(advise("claude", Role::Design, &[]).why, "diseño, código, revisión y documentación: Opus 5.5 siempre (decisión del usuario, 2026-11-23)");
    let pick = advise("gentle-shell", Role::Code(Kind::Backend), &[profile("opus-sonnet-deepseek")]);
    assert_eq!(pick.why, "trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan");
    assert!(pick.reason.contains(&pick.why), "the long reason still says it: {}", pick.reason);
    // A profile reached because another one ran out of quota says so, briefly.
    let presets = crate::terminal::gentle_profiles::preset_profiles();
    let no_claude = QuotaRemaining { claude: Some(5.0), codex: Some(75.0), agy: Some(90.0), deepseek: Some(90.0) };
    let derived = advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &presets, &no_claude);
    assert_eq!(derived.profile.as_deref(), Some("gemini-only"));
    assert!(derived.reason.contains("cuota"), "{}", derived.reason);
    assert!(derived.why.chars().count() <= 120, "short enough for one line: {}", derived.why);
    // Nothing recommended, nothing to explain.
    assert!(advise("gentle-shell", Role::Design, &[]).why.is_empty());
    assert!(advise("opencode", Role::Design, &[]).why.is_empty());
}

#[test]
fn every_suggestion_says_in_a_few_words_what_it_is_for_and_names_no_model() {
    use super::models::advise_with_quota;
    use crate::aether::quota::QuotaRemaining;
    let saved = [profile("deepseek-only"), profile("opus-sonnet-deepseek")];
    for program in ["claude", "codex", "agy", "gentle-shell"] {
        for role in roles() {
            let advice = advise(program, role, &saved);
            if advice.model.is_none() && advice.profile.is_none() {
                assert!(advice.brief.is_empty(), "{program} {role:?}: nothing recommended, nothing said: {}", advice.brief);
                continue;
            }
            assert!(advice.brief.starts_with("para ") && advice.brief.chars().count() <= 30, "{program} {role:?}: {}", advice.brief);
            // The kind of work, never a model: it stays true whichever model or profile the pick derives to.
            for named in ["opus", "sonnet", "haiku", "fable", "gemini", "neon", "gpt", "astra", "terra", "luna", "deepseek"] {
                assert!(!advice.brief.to_lowercase().contains(named), "{program} {role:?}: {}", advice.brief);
            }
        }
    }
    assert_eq!(advise("claude", Role::Code(Kind::Frontend), &[]).brief, "para interfaz");
    assert_eq!(advise("claude", Role::Design, &[]).brief, "para diseño y arquitectura");
    assert_eq!(advise("codex", Role::Review, &[]).brief, "para revisión de un diff");
    assert_eq!(advise("agy", Role::Explore, &[]).brief, "para exploración");
    assert_eq!(advise("gentle-shell", Role::LongSession, &saved).brief, "para sesión larga");
    assert_eq!(advise("gentle-shell", Role::Code(Kind::General), &saved).brief, "para código");
    // A pick the quota changed says whose quota, without the percentages the long reason gives.
    let no_claude = QuotaRemaining { claude: Some(5.0), codex: Some(75.0), agy: Some(90.0), deepseek: Some(90.0) };
    assert_eq!(advise_with_quota("gentle-shell", Role::Code(Kind::Backend), &saved, &no_claude).brief, "para backend · cuota baja en Claude");
    assert_eq!(advise_with_quota("claude", Role::Code(Kind::Backend), &saved, &no_claude).brief, "para backend", "a model is not derived by quota");
    // Nothing recommended, nothing to say.
    assert!(advise("gentle-shell", Role::Design, &[]).brief.is_empty());
    assert!(advise("opencode", Role::Design, &[]).brief.is_empty());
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

#[test]
fn the_providers_of_a_profile_are_read_from_the_models_of_its_roles_and_never_from_its_name() {
    use super::models::observed_providers;
    let models = |list: &[&str]| list.iter().map(|m| (*m).to_owned()).collect::<Vec<_>>();
    let saved = |name: &str, orchestrator: Option<&str>, worker: Option<&str>| ProfileInfo {
        name: name.into(), orchestrator_model: orchestrator.map(str::to_owned), orchestrator_thinking: None, worker_model: worker.map(str::to_owned), active: false,
    };
    // The orchestrator first, then the worker, then every other role; each provider once.
    let mixed = saved("opus-sonnet-deepseek", Some("claude-bridge/claude-opus-5-5"), Some("claude-bridge/claude-sonnet-5-5"));
    let roles = models(&["claude-bridge/claude-opus-5-5", "deepseek/deepseek-flash", "openai-codex/gpt-6.1-terra", "antigravity-bridge/gemini-4-neon"]);
    assert_eq!(observed_providers(&mixed, &roles), ["claude", "deepseek", "codex", "agy"]);
    assert_eq!(observed_providers(&mixed, &[]), ["claude"], "without its file only the orchestrator and the worker say");
    // A name that looks like a provider says nothing: only the models do.
    assert!(observed_providers(&saved("claude-codex-mix", None, None), &[]).is_empty());
    assert_eq!(observed_providers(&saved("claude-only", Some("deepseek/deepseek-v4-pro"), None), &[]), ["deepseek"]);
    // A provider AETHER has no agent for keeps its own prefix; a bare model id is read as what it is; anything else says none.
    assert_eq!(observed_providers(&saved("cheap", Some("OpenRouter/beam-free"), Some("opencode/beam-free")), &[]), ["openrouter", "opencode"]);
    assert_eq!(observed_providers(&saved("bare", Some("gpt-6.2-sol"), Some("claude-opus-5-5")), &models(&["gemini-4-neon", "mystery", "/x", " "])), ["codex", "claude", "agy"]);
}

#[test]
fn choices_follow_the_discovered_launch_catalogs() {
    use super::models::choices;
    use crate::assistant::discovery::{inject, Found, Source};
    let found = |id: &str, efforts: Option<&[&str]>| Found { id: id.into(), display: None, efforts: efforts.map(|e| e.iter().map(|s| (*s).to_owned()).collect()), default_effort: None };
    let _gentle = inject(Source::GentleShell, vec![found("antigravity/gemini-5-xenon", None), found("antigravity/gemini-pro-orchestrator", Some(&["off"]))]);
    let _opencode = inject(Source::OpenCode, vec![found("anthropic/claude-x", None)]);
    let _codex = inject(Source::Codex, vec![
        found("gpt-6.3-astra", Some(&["low", "medium", "high", "xhigh", "max", "ultra", "persistent"])),
        found("gpt-9-nova", Some(&["low", "high"])),
    ]);
    let _claude = inject(Source::Claude, vec![found("claude-opus-9-1", None)]);
    let _agy = inject(Source::Agy, vec![
        Found { display: Some("Gemini 6 Nova (Low)".into()), ..found("gemini-6-nova-low", None) },
        Found { display: Some("Gemini 6 Nova (Persistent)".into()), ..found("gemini-6-nova-persistent", None) },
    ]);
    let gentle = choices("gentle-shell");
    let xenon = gentle.iter().find(|(m, _)| *m == "antigravity/gemini-5-xenon").expect("new Gentle Shell model");
    assert_eq!(xenon.1, ["off", "minimal", "low", "medium", "high", "xhigh", "max"], "a new thinking model takes Pi's levels without a seed edit");
    let orchestrator = gentle.iter().find(|(m, _)| *m == "antigravity/gemini-pro-orchestrator").unwrap();
    // A model the source says has no thinking offers `off`, now a launchable safe effort like any other.
    assert_eq!(orchestrator.1, ["off"], "{orchestrator:?}");
    assert!(gentle.iter().all(|(m, _)| *m != "deepseek/deepseek-flash"), "a model the source no longer lists is not offered");
    assert!(choices("opencode").is_empty(), "OpenCode keeps taking any safe name: no validModels");
    assert!(choices("codex").iter().any(|(m, e)| *m == "gpt-9-nova" && e == &["low", "high"]));
    assert!(choices("codex").iter().any(|(m, e)| *m == "gpt-6.3-astra" && e.contains(&"persistent")));
    assert!(choices("claude").iter().any(|(m, _)| *m == "claude-opus-9-1"));
    // AGY's display levels are derived from the ids, and the launch offers no separate effort for it.
    assert!(choices("agy").iter().all(|(_, efforts)| efforts.is_empty()));
    assert_eq!(crate::assistant::models::efforts_for("agy", "gemini-6-nova-low"), ["low", "persistent"]);
}

/// A discovered model with no display or stated efforts.
fn discovered(id: &str) -> crate::assistant::discovery::Found {
    crate::assistant::discovery::Found { id: id.into(), display: None, efforts: None, default_effort: None }
}

#[test]
fn a_listed_preference_is_advice_unchanged_byte_for_byte() {
    use super::models::Advice;
    assert_eq!(
        advise("claude", Role::Design, &[]),
        Advice {
            model: Some("claude-opus-5-5".into()),
            profile: None,
            reason: "modelo Claude Opus 5.5 (claude-opus-5-5): diseño, código, revisión y documentación: Opus 5.5 siempre (decisión del usuario, 2026-11-23)".into(),
            why: "diseño, código, revisión y documentación: Opus 5.5 siempre (decisión del usuario, 2026-11-23)".into(),
            brief: "para diseño y arquitectura".into(),
        }
    );
    assert_eq!(
        advise("codex", Role::Code(Kind::Backend), &[]),
        Advice {
            model: Some("gpt-6-astra".into()),
            profile: None,
            reason: "modelo GPT-6-Astra (gpt-6-astra): backend riguroso, revisión y diseño".into(),
            why: "backend riguroso, revisión y diseño".into(),
            brief: "para backend".into(),
        }
    );
    assert_eq!(
        advise("agy", Role::Docs, &[]),
        Advice {
            model: Some("gemini-4-hydrogen-medium".into()),
            profile: None,
            reason: "modelo Gemini 4 Hydrogen (Medium) (gemini-4-hydrogen-medium): documentación y búsquedas rápidas".into(),
            why: "documentación y búsquedas rápidas".into(),
            brief: "para documentación".into(),
        }
    );
}

#[test]
fn a_retired_preference_falls_back_to_a_listed_model_of_the_same_family_and_says_so() {
    use crate::assistant::discovery::{inject, Source};
    let _claude = inject(Source::Claude, vec![discovered("claude-opus-5-6")]);
    let a = advise("claude", Role::Design, &[]);
    assert_eq!(a.model.as_deref(), Some("claude-opus-5-6"), "{a:?}");
    assert!(a.reason.contains("claude-opus-5-5 ya no aparece en el catálogo") && a.reason.contains("claude-opus-5-6") && a.reason.contains("de la misma familia"), "{}", a.reason);
    assert!(a.why.contains("claude-opus-5-5 ya no aparece en el catálogo") && a.why.contains("claude-opus-5-6"), "{}", a.why);
}

#[test]
fn a_retired_preference_without_a_family_falls_back_to_the_catalog_default_and_says_so() {
    use crate::assistant::discovery::{inject, Source};
    let _claude = inject(Source::Claude, vec![discovered("claude-haiku-5-5")]);
    let a = advise("claude", Role::Design, &[]);
    assert_eq!(a.model.as_deref(), Some("claude-haiku-5-5"), "do not recommend an unlisted seed: {a:?}");
    assert!(a.reason.contains("claude-opus-5-5 ya no aparece en el catálogo") && a.reason.contains("se recomienda el modelo por defecto del catálogo"), "{}", a.reason);
    assert!(a.why.contains("se recomienda el modelo por defecto del catálogo"), "{}", a.why);
}

#[test]
fn a_brand_new_codex_model_of_the_family_is_recommended() {
    use crate::assistant::discovery::{inject, Source};
    let _codex = inject(Source::Codex, vec![discovered("gpt-6.2-terra")]);
    let a = advise("codex", Role::Code(Kind::Frontend), &[]);
    assert_eq!(a.model.as_deref(), Some("gpt-6.2-terra"), "{a:?}");
    assert!(a.reason.contains("gpt-6.1-terra ya no aparece en el catálogo") && a.reason.contains("gpt-6.2-terra") && a.reason.contains("de la misma familia"), "{}", a.reason);
}

#[test]
fn agy_falls_back_to_the_same_family_at_a_different_level() {
    use crate::assistant::discovery::{inject, Source};
    let _agy = inject(Source::Agy, vec![discovered("gemini-4-neon-medium")]);
    let a = advise("agy", Role::Design, &[]);
    assert_eq!(a.model.as_deref(), Some("gemini-4-neon-medium"), "{a:?}");
    assert!(a.reason.contains("gemini-4-neon-high ya no aparece en el catálogo") && a.reason.contains("gemini-4-neon-medium") && a.reason.contains("de la misma familia"), "{}", a.reason);
}

#[test]
fn agy_replacement_prefers_the_same_level_then_any_level_of_the_family_then_the_default() {
    use super::models::replacement;
    // The same level of the family wins even when another level of that family is listed first.
    let same_level = ["gemini-4-neon-medium", "gemini-4-neon-high"];
    assert_eq!(replacement("agy", "gemini-4-neon-high", &same_level), Some("gemini-4-neon-high"));
    // No same-level model: any level of the family, in catalog order.
    let other_level = ["gemini-4-hydrogen-low", "gemini-4-neon-medium"];
    assert_eq!(replacement("agy", "gemini-4-neon-high", &other_level), Some("gemini-4-neon-medium"));
    // No family at all: the catalog default.
    let none = ["gemini-4-hydrogen-low"];
    assert_eq!(replacement("agy", "gemini-4-neon-high", &none), Some("gemini-4-hydrogen-low"));
}

#[test]
fn every_recommended_model_is_listed_across_roles_and_programs_with_an_injected_catalog() {
    use crate::assistant::discovery::{inject, Source};
    // Each source lists same-family replacements, retiring every curated preference.
    let _claude = inject(Source::Claude, vec![discovered("claude-opus-5-6"), discovered("claude-haiku-5-6")]);
    let _codex = inject(Source::Codex, vec![discovered("gpt-6.2-astra"), discovered("gpt-6.2-terra"), discovered("gpt-6.2-luna")]);
    let _agy = inject(Source::Agy, vec![discovered("gemini-4-neon-medium"), discovered("gemini-4-hydrogen-medium")]);
    for program in ["claude", "codex", "agy"] {
        let engine = engine_for(program).unwrap();
        for r in roles() {
            let a = advise(program, r, &[]);
            if let Some(name) = &a.model {
                assert!(models::names(engine).contains(&name.as_str()), "{program} {r:?} recommends unlisted {name}");
            }
        }
    }
}
