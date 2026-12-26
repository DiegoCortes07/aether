use super::*;

/// Every Claude model the docs list as effort-capable and not limited-availability: the current family first (the default
/// first), then the previous generations.
const CLAUDE_ALL: [&str; 14] = [
    "claude-sonnet-5-5", "claude-opus-5-6", "claude-opus-5-5", "claude-fable-5-2", "claude-haiku-5-5",
    "claude-fable-5-1", "claude-fable-5", "claude-opus-5", "claude-sonnet-5",
    "claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-sonnet-4-6", "claude-opus-4-5-20251101",
];
const FIVE: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const SIX: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "ultra"];

#[test]
fn each_engine_lists_its_default_first() {
    let first = |engine| names(engine).first().copied();
    assert_eq!(first("deepseek"), Some("deepseek-flash"));
    assert_eq!(first("agy"), Some(crate::assistant_agy::DEFAULT_MODEL));
    assert_eq!(first("agy"), Some("gemini-4-hydrogen-medium"));
    assert_eq!(first("claude"), Some("claude-sonnet-5-5"));
    assert_eq!(first("openai"), Some("default"));
    for engine in ["deepseek", "agy", "claude", "openai"] {
        assert_eq!(default_model(engine), first(engine), "{engine}");
    }
    assert_eq!(names("deepseek"), ["deepseek-flash", "deepseek-v4-pro"]);
    assert_eq!(names("claude"), CLAUDE_ALL);
}

#[test]
fn the_tables_hold_the_whole_catalogue_of_each_provider_in_order() {
    assert_eq!(names("agy"), [
        "gemini-4-hydrogen-medium", "gemini-4-hydrogen-low", "gemini-4-hydrogen-high", "gemini-4-hydrogen-xhigh",
        "gemini-4-neon-low", "gemini-4-neon-medium", "gemini-4-neon-high", "gemini-4-neon-xhigh",
        "gemini-4-carbon-low", "gemini-4-carbon-medium", "gemini-4-carbon-high",
        "gemini-pro-orchestrator-neon",
        "claude-opus-5-5-low", "claude-opus-5-5-medium", "claude-opus-5-5-high",
        "claude-sonnet-5-5-low", "claude-sonnet-5-5-medium", "claude-sonnet-5-5-high",
    ]);
    assert_eq!(names("openai"), ["default", "gpt-6.2-sol", "gpt-6.2-astra", "gpt-6.1-sol", "gpt-6-astra", "gpt-6.1-terra", "gpt-6-sol", "gpt-6-luna", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"]);
}

#[test]
fn every_entry_has_a_display_name_and_a_dated_source() {
    for engine in ["deepseek", "agy", "claude", "openai"] {
        for model in models_for(engine) {
            assert!(!model.display.trim().is_empty(), "{engine}/{}", model.name);
            assert!(model.verified, "{engine}/{} is listed from a real catalogue", model.name);
            assert!(model.source.contains("2026-1"), "{engine}/{}: {}", model.name, model.source);
        }
    }
    assert_eq!(display_name("deepseek", "deepseek-flash"), Some("DeepSeek V4.1 Flash"));
    assert_eq!(display_name("deepseek", "deepseek-v4-pro"), Some("DeepSeek V4 Pro"));
    assert_eq!(display_name("agy", "gemini-4-carbon-high"), Some("Gemini 4 Carbon (High)"));
    assert_eq!(display_name("claude", "claude-sonnet-5-5"), Some("Claude Sonnet 5.5"));
    assert_eq!(display_name("agy", "gemini-4-hydrogen-xhigh"), Some("Gemini 4 Hydrogen (XHigh)"));
    assert_eq!(display_name("agy", "gemini-pro-orchestrator-neon"), Some("Orchestrator (Neon)"));
    let codex = [("gpt-6.2-sol", "GPT-6.2-Sol"), ("gpt-6.2-astra", "GPT-6.2-Astra"), ("gpt-6.1-sol", "GPT-6.1-Sol"), ("gpt-6-astra", "GPT-6-Astra"), ("gpt-6.1-terra", "GPT-6.1 Terra"), ("gpt-6-sol", "GPT-6-Sol"), ("gpt-6-luna", "GPT-6-Luna"), ("gpt-5.6-sol", "GPT-5.6-Sol"), ("gpt-5.6-terra", "GPT-5.6-Terra"), ("gpt-5.6-luna", "GPT-5.6-Luna")];
    for (id, name) in codex {
        assert_eq!(display_name("openai", id), Some(name), "{id}");
    }
    assert_eq!(display_name("claude", "sonnet"), None, "an alias is not a listed model");
    assert_eq!(display_name("auto", "x"), None);
}

#[test]
fn the_old_claude_aliases_stay_accepted_but_are_not_listed() {
    for alias in ["sonnet", "opus", "fable"] {
        assert!(is_valid("claude", alias), "{alias} stored by T3 must keep loading");
        assert_eq!(find("claude", &alias.to_uppercase()), Some(alias));
        assert!(!names("claude").contains(&alias), "{alias} is not offered in the picker");
        assert!(!is_valid("deepseek", alias) && !is_valid("openai", alias));
    }
    assert_eq!(listing("claude"), CLAUDE_ALL.join(", "));
}

#[test]
fn an_alias_maps_to_its_full_name_for_display_and_a_full_name_maps_to_itself() {
    for (alias, full) in [("sonnet", "claude-sonnet-5-5"), ("opus", "claude-opus-5-6"), ("fable", "claude-fable-5-2")] {
        assert_eq!(canonical("claude", alias), full);
        assert_eq!(canonical("claude", full), full);
    }
    assert_eq!(canonical("agy", "opus"), "opus", "only Claude has aliases");
    assert_eq!(canonical("deepseek", "deepseek-flash"), "deepseek-flash");
}

#[test]
fn the_unverified_o3_left_the_openai_table_and_is_no_longer_accepted() {
    assert!(!is_valid("openai", "o3"));
    assert_eq!(find("openai", "o3"), None);
}

#[test]
fn auto_and_unknown_engines_have_no_models() {
    for engine in ["auto", "", "gpt", "Claude"] {
        assert!(names(engine).is_empty(), "{engine:?}");
        assert_eq!(default_model(engine), None);
        assert!(!is_valid(engine, "deepseek-flash"));
    }
}

#[test]
fn a_model_belongs_only_to_its_own_engine_and_is_found_ignoring_case() {
    assert!(is_valid("deepseek", "deepseek-v4-pro"));
    assert!(!is_valid("agy", "deepseek-v4-pro"));
    assert!(!is_valid("deepseek", "sonnet"));
    assert_eq!(find("claude", "OPUS"), Some("opus"));
    assert_eq!(find("claude", "CLAUDE-OPUS-5-5"), Some("claude-opus-5-5"));
    assert_eq!(find("deepseek", "deepseek-flash "), None, "no trimming here: the caller owns the text");
    assert_eq!(find("deepseek", ""), None);
    assert_eq!(find("deepseek", "--model"), None);
}

#[test]
fn every_listed_name_is_safe_to_pass_as_a_cli_or_api_argument_and_has_a_source() {
    for engine in ["deepseek", "agy", "claude", "openai"] {
        for model in models_for(engine) {
            assert!(crate::assistant::valid_model(model.name), "{}", model.name);
            assert!(!model.source.is_empty(), "{} must say where its name comes from", model.name);
        }
    }
    for alias in ["sonnet", "opus", "fable"] {
        assert!(crate::assistant::valid_model(alias), "{alias}");
    }
}

#[test]
fn nothing_listed_is_unverified_any_more() {
    let unverified: Vec<_> = ["deepseek", "agy", "claude", "openai"].into_iter().flat_map(models_for).filter(|m| !m.verified).map(|m| m.name).collect();
    assert!(unverified.is_empty(), "{unverified:?}");
}

#[test]
fn the_listing_note_names_every_valid_model_of_the_engine() {
    assert_eq!(listing("deepseek"), "deepseek-flash, deepseek-v4-pro");
    assert_eq!(listing("auto"), "");
}

// ---- efforts (T1; S2, S3, S4) ------------------------------------------------------------------------------------------

#[test]
fn claude_lists_the_current_family_and_the_previous_generations_with_fable_5_2_as_the_latest_fable() {
    assert!(names("claude").contains(&"claude-fable-5-2"), "the current Fable");
    assert!(is_valid("claude", "claude-fable-5-1"), "a stored 5.1 keeps loading");
    assert_eq!(canonical("claude", "fable"), "claude-fable-5-2");
}

#[test]
fn every_listed_model_that_has_efforts_names_them_with_a_default_among_them() {
    for engine in ["deepseek", "agy", "claude", "openai"] {
        for model in models_for(engine) {
            let efforts = efforts_for(engine, model.name);
            match default_effort(engine, model.name) {
                Some(d) => assert!(efforts.contains(&d), "{engine}/{}: default {d} not in {efforts:?}", model.name),
                None => assert!(engine == "openai" && model.name == "default" || engine == "agy" && efforts.is_empty(), "{engine}/{} has no default effort", model.name),
            }
            let mut seen = efforts.clone();
            seen.dedup();
            assert_eq!(seen, efforts, "{engine}/{}: no repeated levels", model.name);
        }
    }
}

#[test]
fn openai_efforts_follow_codex_debug_models_per_model() {
    for (id, default) in [("gpt-6.2-sol", "low"), ("gpt-6.2-astra", "low"), ("gpt-6.1-sol", "low"), ("gpt-6-astra", "medium"), ("gpt-6.1-terra", "low"), ("gpt-6-sol", "medium"), ("gpt-5.6-sol", "low"), ("gpt-5.6-terra", "medium")] {
        assert_eq!(efforts_for("openai", id), SIX, "{id}");
        assert_eq!(default_effort("openai", id), Some(default), "{id}");
    }
    for id in ["gpt-6-luna", "gpt-5.6-luna"] {
        assert_eq!(efforts_for("openai", id), FIVE, "{id}: no ultra");
        assert_eq!(default_effort("openai", id), Some("medium"), "{id}");
    }
    assert_eq!(efforts_for("openai", "default"), FIVE, "the model Codex picks: only the levels every listed model has");
    assert_eq!(default_effort("openai", "default"), None, "no effort is passed for it unless one is chosen");
}

#[test]
fn claude_efforts_follow_the_anthropic_effort_page() {
    for id in ["claude-fable-5-2", "claude-fable-5-1", "claude-fable-5", "claude-opus-5-6", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5", "claude-sonnet-5", "claude-haiku-5-5", "claude-opus-4-8", "claude-opus-4-7"] {
        assert_eq!(efforts_for("claude", id), FIVE, "{id}");
    }
    for id in ["claude-opus-4-6", "claude-sonnet-4-6"] {
        assert_eq!(efforts_for("claude", id), ["low", "medium", "high", "max"], "{id}: no xhigh");
    }
    assert_eq!(efforts_for("claude", "claude-opus-4-5-20251101"), ["low", "medium", "high"]);
    for id in ["claude-opus-5-6", "claude-opus-5-5", "claude-haiku-5-5"] {
        assert_eq!(default_effort("claude", id), Some("medium"), "{id}");
    }
    for id in ["claude-fable-5-2", "claude-sonnet-5-5", "claude-opus-4-6"] {
        assert_eq!(default_effort("claude", id), Some("high"), "{id}");
    }
    assert_eq!(efforts_for("claude", "opus"), efforts_for("claude", "claude-opus-5-6"), "an alias has its model's efforts");
}

#[test]
fn deepseek_efforts_are_none_for_no_thinking_then_low_high_max_and_the_default_keeps_thinking_off() {
    for id in ["deepseek-flash", "deepseek-v4-pro"] {
        assert_eq!(efforts_for("deepseek", id), ["none", "low", "high", "max"], "{id}");
        assert_eq!(default_effort("deepseek", id), Some("none"), "{id}: AETHER has always asked for no thinking");
    }
}

#[test]
fn agy_efforts_are_the_suffixes_its_ids_carry_and_the_effort_is_part_of_the_model() {
    assert_eq!(efforts_for("agy", "gemini-4-hydrogen-medium"), ["low", "medium", "high", "xhigh"]);
    assert_eq!(efforts_for("agy", "gemini-4-neon-high"), ["low", "medium", "high", "xhigh"]);
    assert_eq!(default_effort("agy", "gemini-4-neon-high"), Some("high"));
    assert_eq!(default_effort("agy", "gemini-4-hydrogen-medium"), Some("medium"), "the effort the id already carries");
    assert_eq!(default_effort("agy", "gemini-4-hydrogen-xhigh"), Some("xhigh"));
    assert_eq!(efforts_for("agy", "gemini-4-hydrogen-low"), ["low", "medium", "high", "xhigh"], "the old default still reaches xhigh");
    assert_eq!(efforts_for("agy", "gemini-4-carbon-medium"), ["low", "medium", "high"], "the CLI lists no Carbon xhigh");
    assert_eq!(efforts_for("agy", "claude-opus-5-5-high"), ["low", "medium", "high"]);
    assert_eq!(default_effort("agy", "gemini-4-hydrogen-low"), Some("low"));
    assert!(efforts_for("agy", "gemini-3.8-flash-low").is_empty(), "a model the CLI no longer lists has no efforts");
    assert!(efforts_for("agy", "gemini-pro-orchestrator-neon").is_empty(), "the orchestrator has no levels");
    assert!(efforts_for("agy", "gemini-pro-orchestrator-g1-pro").is_empty(), "no longer listed");
    assert!(efforts_for("agy", "gpt-oss-120b-medium").is_empty(), "no longer listed");
    assert_eq!(default_effort("agy", "gemini-pro-orchestrator-neon"), None);
    assert_eq!(with_effort("agy", "gemini-4-hydrogen-low", "xhigh"), Some("gemini-4-hydrogen-xhigh"));
    assert_eq!(with_effort("agy", "gemini-4-neon-low", "xhigh"), Some("gemini-4-neon-xhigh"));
    assert_eq!(with_effort("agy", "gemini-4-carbon-medium", "high"), Some("gemini-4-carbon-high"));
    assert_eq!(with_effort("agy", "gemini-4-carbon-high", "low"), Some("gemini-4-carbon-low"));
    assert_eq!(with_effort("agy", "gemini-4-carbon-high", "xhigh"), None, "Carbon has no xhigh");
    assert_eq!(with_effort("agy", "claude-sonnet-5-5-medium", "high"), Some("claude-sonnet-5-5-high"));
    assert_eq!(with_effort("agy", "gemini-pro-orchestrator-neon", "high"), None);
    assert_eq!(with_effort("agy", "gemini-3.8-flash-low", "xhigh"), None, "not listed any more");
    assert_eq!(with_effort("agy", "gemini-4-hydrogen-low", "max"), None, "AGY efforts stop at xhigh");
}

#[test]
fn with_effort_keeps_the_model_for_every_engine_whose_effort_is_a_separate_setting() {
    assert_eq!(with_effort("openai", "gpt-6.1-sol", "ultra"), Some("gpt-6.1-sol"));
    assert_eq!(with_effort("openai", "gpt-6-luna", "ultra"), None);
    assert_eq!(with_effort("claude", "claude-opus-4-6", "xhigh"), None);
    assert_eq!(with_effort("claude", "opus", "max"), Some("opus"));
    assert_eq!(with_effort("deepseek", "deepseek-flash", "none"), Some("deepseek-flash"));
    assert!(!effort_is_in_model("openai") && !effort_is_in_model("claude") && !effort_is_in_model("deepseek") && effort_is_in_model("agy"));
}

#[test]
fn find_effort_returns_the_tables_spelling_ignoring_case_and_never_crosses_models_or_engines() {
    assert_eq!(find_effort("openai", "gpt-6.1-sol", "ULTRA"), Some("ultra"));
    assert_eq!(find_effort("openai", "gpt-6-luna", "ultra"), None);
    assert_eq!(find_effort("claude", "claude-opus-5-5", "XHigh"), Some("xhigh"));
    assert_eq!(find_effort("deepseek", "deepseek-flash", "none"), Some("none"));
    assert_eq!(find_effort("deepseek", "deepseek-flash", "xhigh"), None, "DeepSeek maps it down itself; the picker offers only its own levels");
    assert_eq!(find_effort("agy", "gemini-4-hydrogen-low", "high"), Some("high"));
    assert_eq!(find_effort("openai", "gpt-6.1-sol", " low"), None, "no trimming here: the caller owns the text");
    assert_eq!(find_effort("openai", "gpt-6.1-sol", ""), None);
    assert_eq!(find_effort("openai", "no-such-model", "low"), None);
    assert_eq!(find_effort("auto", "x", "low"), None);
}

#[test]
fn auto_and_unknown_engines_have_no_efforts() {
    for engine in ["auto", "", "gpt", "Claude"] {
        assert!(efforts_for(engine, "deepseek-flash").is_empty(), "{engine:?}");
        assert_eq!(default_effort(engine, "deepseek-flash"), None);
        assert_eq!(with_effort(engine, "deepseek-flash", "low"), None);
    }
}

/// The families of a catalogue, in the order their first model is listed.
fn families(engine: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    for name in names(engine) {
        if let Some(f) = family(engine, name).filter(|f| !out.contains(f)) { out.push(f); }
    }
    out
}

#[test]
fn each_catalogue_names_the_families_of_its_models() {
    assert_eq!(families("claude"), ["sonnet", "opus", "fable", "haiku"]);
    assert_eq!(families("anthropic-api"), families("claude"));
    assert_eq!(families("openai"), ["sol", "astra", "terra", "luna"]);
    assert_eq!(families("openai-api"), ["sol", "astra", "terra", "luna"]);
    assert_eq!(families("agy"), [
        "Gemini 4 Hydrogen", "Gemini 4 Neon", "Gemini 4 Carbon", "Orchestrator", "Claude Opus 5.5", "Claude Sonnet 5.5",
    ]);
    // A dated id and a dotted version keep their line; AGY groups the levels of one model.
    assert_eq!(family("claude", "claude-opus-4-5-20251101"), Some("opus"));
    assert_eq!(family("openai", "gpt-6.1-terra"), Some("terra"));
    assert_eq!(family("agy", "gemini-4-neon-xhigh"), Some("Gemini 4 Neon"));
    assert_eq!(family("agy", "gemini-4-carbon-low"), family("agy", "gemini-4-carbon-high"));
    // Every model a launch can name belongs to one; Codex's `default` is no exact model and names none.
    for engine in ["claude", "openai", "agy"] {
        for name in names(engine) {
            assert_eq!(family(engine, name).is_some(), name != "default", "{engine} {name}");
        }
    }
}

#[test]
fn a_model_that_is_not_listed_and_an_engine_without_families_name_none() {
    assert_eq!(family("claude", "claude-opus-9"), None, "only the table's own models: nothing is guessed from a name");
    assert_eq!(family("claude", "opus"), None, "an alias is not listed");
    assert_eq!(family("openai", "claude-opus-5-5"), None);
    for name in names("deepseek") {
        assert_eq!(family("deepseek", name), None, "{name}");
    }
    assert_eq!(family("auto", "claude-opus-5-5"), None);
    assert_eq!(family("", ""), None);
}

#[test]
fn local_accepts_any_valid_model_name_and_no_other_engine_loosens() {
    for name in ["qwen3:4b", "llama3.2:3b-instruct-q4_K_M", "Gemma3:1B", "library/phi4:latest", "a"] {
        assert!(is_valid("local", name), "{name}");
        assert!(has_models("local") && is_free("local"));
    }
    for name in ["", "-x", "two words", "a\nb", "ñandú", &"x".repeat(65)] { assert!(!is_valid("local", name), "{name:?}"); }
    assert!(models_for("local").is_empty() && names("local").is_empty() && default_model("local").is_none());
    assert!(!is_valid("deepseek", "qwen3:4b") && !is_valid("openai-api", "qwen3:4b") && !is_valid("auto", "qwen3:4b") && !is_valid("llama", "qwen3:4b"));
    assert!(!has_models("auto") && !has_models("x") && has_models("deepseek"));
    assert_eq!(efforts_for("local", "qwen3:4b"), Vec::<&str>::new());
}

mod discovered {
    use super::*;
    use crate::assistant::discovery::{self, Found, Source};

    fn found(id: &str, display: Option<&str>) -> Found {
        Found { id: id.to_owned(), display: display.map(str::to_owned), efforts: None, default_effort: None }
    }

    fn codex_source() -> Vec<Found> {
        vec![
            Found { efforts: Some(SIX.iter().map(|e| e.to_string()).collect()), default_effort: Some("medium".into()), ..found("gpt-7-nova", Some("GPT-7 Nova")) },
            found("gpt-6.2-sol", Some("GPT-6.2-Sol")),
        ]
    }

    #[test]
    fn successful_empty_catalogues_hide_seed_rows_without_changing_defaults_or_saved_names() {
        for (engine, source, default) in [
            ("claude", Source::Claude, "claude-sonnet-5-5"),
            ("openai", Source::Codex, "default"),
            ("deepseek", Source::Api("deepseek"), "deepseek-flash"),
        ] {
            let _guard = discovery::inject(source, vec![]);
            assert!(names(engine).is_empty(), "{engine}: a successful empty list is authoritative");
            assert!(has_models(engine), "an empty observation does not remove the model picker");
            assert_eq!(default_model(engine), Some(default));
            assert!(is_valid(engine, default));
        }
    }

    #[test]
    fn successful_catalogue_never_adds_an_absent_seed_default() {
        let _guard = discovery::inject(Source::Api("deepseek"), vec![found("deepseek-unseeded", None)]);
        assert_eq!(names("deepseek"), ["deepseek-unseeded"]);
        assert_eq!(default_model("deepseek"), Some("deepseek-flash"));
        assert!(is_valid("deepseek", "deepseek-flash"));
    }

    #[test]
    fn unstated_capabilities_of_new_models_remain_unknown() {
        for (engine, source, id) in [
            ("claude", Source::Claude, "claude-future"),
            ("openai", Source::Codex, "gpt-future"),
            ("openai-api", Source::Api("openai-api"), "gpt-future"),
            ("deepseek", Source::Api("deepseek"), "deepseek-future"),
        ] {
            let _guard = discovery::inject(source, vec![found(id, None)]);
            assert!(efforts_for(engine, id).is_empty(), "{engine}: names do not imply reasoning support");
            assert_eq!(default_effort(engine, id), None);
        }
    }

    #[test]
    fn anthropic_api_and_claude_code_have_independent_catalogues() {
        let _cli = discovery::inject(Source::Claude, vec![found("claude-cli-only", None)]);
        let _api = discovery::inject(Source::Api("anthropic-api"), vec![found("claude-api-only", None)]);
        assert_eq!(names("claude"), ["claude-cli-only"]);
        assert_eq!(names("anthropic-api"), ["claude-api-only"]);
    }

    #[test]
    fn a_new_codex_model_is_listed_where_its_source_puts_it_with_the_efforts_it_gives() {
        let _guard = discovery::inject(Source::Codex, codex_source());
        let listed = names("openai");
        assert_eq!(listed, ["default", "gpt-7-nova", "gpt-6.2-sol"], "the source lists its newest first; AETHER's own rows never go before it");
        assert_eq!(default_model("openai"), Some("default"));
        assert!(is_valid("openai", "gpt-7-nova"));
        assert_eq!(efforts_for("openai", "gpt-7-nova"), SIX);
        assert_eq!(default_effort("openai", "gpt-7-nova"), Some("medium"));
        assert_eq!(display_name("openai", "gpt-7-nova"), Some("GPT-7 Nova"));
        assert_eq!(family("openai", "gpt-7-nova"), Some("nova"));
        assert!(models_for("openai").iter().all(|m| m.source == Source::Codex.label()));
        // A seed model keeps its own efforts when the source says none.
        assert_eq!(efforts_for("openai", "gpt-6.2-sol"), SIX);
        assert_eq!(default_effort("openai", "gpt-6.2-sol"), Some("low"));
    }

    /// What the owner saw: `gpt-6.3-astra` came out in Codex, which lists it first, and AETHER showed it last.
    #[test]
    fn the_newest_model_of_every_provider_is_on_top_as_its_source_lists_it() {
        let ids = |list: &[&str]| list.iter().map(|id| found(id, None)).collect::<Vec<_>>();
        let codex = ["gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6.1-sol", "gpt-6-astra", "gpt-6-luna"];
        let claude = ["claude-opus-6", "claude-opus-5-5", "claude-fable-5-2", "claude-sonnet-5-5", "claude-haiku-5-5"];
        let agy = ["gemini-5-xenon-high", "gemini-4-neon-high", "gemini-4-neon-low", "gemini-4-hydrogen-medium"];
        let _codex = discovery::inject(Source::Codex, ids(&codex));
        let _claude = discovery::inject(Source::Claude, ids(&claude));
        let _agy = discovery::inject(Source::Agy, ids(&agy));
        let _api = discovery::inject(Source::Api("anthropic-api"), ids(&claude));
        assert_eq!(names("openai")[0], "default", "«let Codex pick» is no model: it stays above them");
        assert_eq!(names("openai")[1..], codex);
        assert_eq!(names("claude"), claude);
        assert_eq!(names("agy"), agy);
        assert_eq!(names("anthropic-api"), claude);
        // The model used when none was chosen does not follow the list.
        assert_eq!((default_model("openai"), default_model("claude")), (Some("default"), Some("claude-sonnet-5-5")));
    }

    #[test]
    fn a_seed_model_the_source_dropped_is_not_listed_but_stays_accepted() {
        let _guard = discovery::inject(Source::Codex, codex_source());
        assert!(!names("openai").contains(&"gpt-5.6-sol"));
        assert!(is_valid("openai", "gpt-5.6-sol"));
        assert_eq!(find("openai", "GPT-5.6-SOL"), Some("gpt-5.6-sol"));
        assert_eq!(efforts_for("openai", "gpt-5.6-sol"), SIX);
        assert_eq!(default_effort("openai", "gpt-5.6-sol"), Some("low"));
        assert_eq!(with_effort("openai", "gpt-5.6-sol", "max"), Some("gpt-5.6-sol"));
    }

    #[test]
    fn a_new_codex_level_like_persistent_is_listed_found_and_selectable() {
        let _guard = discovery::inject(Source::Codex, vec![Found {
            id: "gpt-6.3-astra".into(), display: Some("GPT-6.3-Astra".into()),
            efforts: Some(["low", "medium", "high", "xhigh", "max", "ultra", "persistent"].into_iter().map(str::to_owned).collect()),
            default_effort: Some("medium".into()),
        }]);
        assert_eq!(names("openai"), ["default", "gpt-6.3-astra"]);
        assert_eq!(efforts_for("openai", "gpt-6.3-astra"), ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
        assert_eq!(find_effort("openai", "gpt-6.3-astra", "PERSISTENT"), Some("persistent"));
        assert_eq!(with_effort("openai", "gpt-6.3-astra", "persistent"), Some("gpt-6.3-astra"));
        assert_eq!(default_effort("openai", "gpt-6.3-astra"), Some("medium"));
    }

    #[test]
    fn a_discovered_claude_model_uses_the_efforts_and_default_its_catalog_states() {
        let _guard = discovery::inject(Source::Claude, vec![
            Found { efforts: Some(vec!["low".into(), "medium".into(), "high".into(), "persistent".into()]), default_effort: Some("medium".into()), ..found("claude-opus-5-6", None) },
            Found { efforts: Some(vec![]), default_effort: None, ..found("claude-haiku-5-5", None) },
        ]);
        assert_eq!(efforts_for("claude", "claude-opus-5-6"), ["low", "medium", "high", "persistent"]);
        assert_eq!(default_effort("claude", "claude-opus-5-6"), Some("medium"));
        assert_eq!(with_effort("claude", "opus", "persistent"), Some("opus"));
        assert!(efforts_for("claude", "claude-haiku-5-5").is_empty(), "thinking none overrides the seed efforts");
        assert_eq!(default_effort("claude", "claude-haiku-5-5"), None);
    }

    #[test]
    fn stated_efforts_without_a_default_keep_the_seed_default_while_it_is_still_valid() {
        let _guard = discovery::inject(Source::Claude, vec![
            Found { efforts: Some(vec!["low".into(), "high".into()]), default_effort: None, ..found("claude-sonnet-5-5", None) },
        ]);
        assert_eq!(efforts_for("claude", "claude-sonnet-5-5"), ["low", "high"]);
        assert_eq!(default_effort("claude", "claude-sonnet-5-5"), Some("high"));
        let _guard = discovery::inject(Source::Claude, vec![
            Found { efforts: Some(vec!["low".into()]), default_effort: None, ..found("claude-sonnet-5-5", None) },
        ]);
        assert_eq!(default_effort("claude", "claude-sonnet-5-5"), None, "a seed default the source no longer lists is not invented");
    }

    #[test]
    fn a_new_agy_level_is_read_from_the_provider_display_and_ids() {
        let _guard = discovery::inject(Source::Agy, vec![
            found("gemini-5-xenon-low", Some("Gemini 5 Xenon (Low)")),
            found("gemini-5-xenon-high", Some("Gemini 5 Xenon (High)")),
            found("gemini-5-xenon-persistent", Some("Gemini 5 Xenon (Persistent)")),
            found("gemini-pro-orchestrator", Some("Orchestrator (Carbon)")),
            found("gemini-pro-orchestrator-neon", Some("Orchestrator (Neon)")),
        ]);
        assert_eq!(efforts_for("agy", "gemini-5-xenon-low"), ["low", "high", "persistent"]);
        assert_eq!(default_effort("agy", "gemini-5-xenon-persistent"), Some("persistent"));
        assert_eq!(with_effort("agy", "gemini-5-xenon-low", "persistent"), Some("gemini-5-xenon-persistent"));
        assert_eq!(with_effort("agy", "gemini-5-xenon-high", "low"), Some("gemini-5-xenon-low"));
        assert!(efforts_for("agy", "gemini-pro-orchestrator-neon").is_empty(), "Orchestrator variants are not effort levels");
        assert!(efforts_for("agy", "gemini-pro-orchestrator").is_empty());
    }

    #[test]
    fn a_new_claude_model_keeps_unstated_efforts_unknown() {
        let _guard = discovery::inject(Source::Claude, vec![found("claude-opus-6", None), found("claude-sonnet-5-5", None)]);
        let listed = names("claude");
        assert_eq!(listed, ["claude-opus-6", "claude-sonnet-5-5"], "the source's order, the new model on top");
        assert_eq!(default_model("claude"), Some("claude-sonnet-5-5"));
        assert!(efforts_for("claude", "claude-opus-6").is_empty());
        assert_eq!(default_effort("claude", "claude-opus-6"), None);
        assert_eq!(display_name("claude", "claude-opus-6"), Some("Claude Opus 6"));
        assert_eq!(family("claude", "claude-opus-6"), Some("opus"));
        // Seed models keep their seed efforts; aliases and unlisted seed names still work.
        assert_eq!(efforts_for("claude", "claude-sonnet-5-5"), FIVE);
        assert_eq!(canonical("claude", "sonnet"), "claude-sonnet-5-5");
        assert!(is_valid("claude", "sonnet"));
        assert!(is_valid("claude", "claude-opus-4-8"));
        assert_eq!(efforts_for("claude", "claude-opus-4-8"), FIVE);
    }

    #[test]
    fn a_new_agy_family_gets_its_levels_from_the_ids() {
        let _guard = discovery::inject(Source::Agy, vec![
            found("gemini-4-hydrogen-medium", Some("Gemini 4 Hydrogen (Medium)")),
            found("gemini-5-xenon-low", Some("Gemini 5 Xenon (Low)")),
            found("gemini-5-xenon-high", Some("Gemini 5 Xenon (High)")),
            found("gemini-pro-orchestrator", Some("Orchestrator")),
        ]);
        assert_eq!(names("agy"), ["gemini-4-hydrogen-medium", "gemini-5-xenon-low", "gemini-5-xenon-high", "gemini-pro-orchestrator"]);
        assert_eq!(efforts_for("agy", "gemini-5-xenon-low"), ["low", "high"]);
        assert_eq!(with_effort("agy", "gemini-5-xenon-low", "high"), Some("gemini-5-xenon-high"));
        assert_eq!(default_effort("agy", "gemini-5-xenon-high"), Some("high"));
        assert_eq!(family("agy", "gemini-5-xenon-low"), Some("Gemini 5 Xenon"));
        assert!(efforts_for("agy", "gemini-pro-orchestrator").is_empty());
        // A seed family the source dropped still answers for a stored row.
        assert!(is_valid("agy", "gemini-4-neon-high"));
        assert_eq!(efforts_for("agy", "gemini-4-neon-high"), ["low", "medium", "high", "xhigh"]);
    }

    #[test]
    fn other_sources_do_not_leak_into_deepseek_or_the_openai_api() {
        let deepseek = names("deepseek");
        let api = names("openai-api");
        let _codex = discovery::inject(Source::Codex, codex_source());
        let _claude = discovery::inject(Source::Claude, vec![found("claude-opus-6", None)]);
        let _agy = discovery::inject(Source::Agy, vec![found("gemini-5-xenon-low", None)]);
        assert_eq!(names("deepseek"), deepseek);
        assert_eq!(names("openai-api"), api);
    }

    #[test]
    fn a_new_deepseek_model_is_listed_without_invented_efforts_or_an_absent_seed_default() {
        let _guard = discovery::inject(Source::Api("deepseek"), vec![
            found("deepseek-v4-pro", None),
            found("deepseek-reasoner", Some("DeepSeek Reasoner")),
        ]);
        assert_eq!(names("deepseek"), ["deepseek-v4-pro", "deepseek-reasoner"]);
        assert_eq!(default_model("deepseek"), Some("deepseek-flash"));
        assert!(efforts_for("deepseek", "deepseek-reasoner").is_empty());
        assert_eq!(default_effort("deepseek", "deepseek-reasoner"), None);
        assert_eq!(display_name("deepseek", "deepseek-reasoner"), Some("DeepSeek Reasoner"));
        assert_eq!(models_for("deepseek")[1].source, Source::Api("deepseek").label());
    }

    #[test]
    fn a_new_openai_api_model_is_listed_without_invented_efforts() {
        let _guard = discovery::inject(Source::Api("openai-api"), vec![
            found("gpt-6.1-sol", None),
            found("gpt-7-nova", Some("GPT-7 Nova")),
        ]);
        let listed = names("openai-api");
        assert_eq!(listed.first(), Some(&"gpt-6.1-sol"));
        assert!(listed.contains(&"gpt-7-nova"));
        assert_eq!(default_model("openai-api"), Some("gpt-6.1-sol"));
        assert!(efforts_for("openai-api", "gpt-7-nova").is_empty());
        assert_eq!(default_effort("openai-api", "gpt-7-nova"), None);
        assert_eq!(family("openai-api", "gpt-7-nova"), Some("nova"));
    }

    #[test]
    fn two_free_engines_never_share_a_merged_table() {
        let _openrouter = discovery::inject(Source::Api("openrouter"), vec![found("nous-hermes-405b", None)]);
        let _groq = discovery::inject(Source::Api("groq"), vec![found("llama-3.3-70b-versatile", None)]);
        assert_eq!(names("openrouter"), ["nous-hermes-405b"]);
        assert_eq!(names("groq"), ["llama-3.3-70b-versatile"]);
        assert!(!names("openrouter").contains(&"llama-3.3-70b-versatile"));
        assert!(!names("groq").contains(&"nous-hermes-405b"));
    }

    #[test]
    fn a_free_engine_has_no_default_and_still_accepts_any_valid_name() {
        let _guard = discovery::inject(Source::Api("openrouter"), vec![found("nous-hermes-405b", None)]);
        assert_eq!(names("openrouter"), ["nous-hermes-405b"]);
        assert_eq!(default_model("openrouter"), None, "AETHER never picks a model for a free engine");
        assert!(is_valid("openrouter", "some-unlisted-name"), "a free engine still accepts any valid name");
        assert_eq!(models_for("openrouter")[0].source, Source::Api("openrouter").label());
    }

    #[test]
    fn the_merged_slice_is_reused_while_the_discovered_list_is_the_same() {
        let _guard = discovery::inject(Source::Codex, codex_source());
        let (a, b) = (models_for("openai"), models_for("openai"));
        assert!(std::ptr::eq(a, b));
    }

    #[test]
    fn a_compat_registration_uses_the_common_projection_without_seed_or_selector_changes() {
        use crate::assistant::registry::{self, compat_engine};
        static ROW: registry::EngineInfo = compat_engine!("discovery-fixture", "Fixture API", "https://fixture.example/v1/chat/completions", "fixture-api-key", "FIXTURE_API_KEY", "FIXTURE_MODEL");
        registry::register_for_test(&ROW);
        let source = Source::Api("discovery-fixture");
        let _guard = discovery::inject(source, vec![Found {
            efforts: Some(vec!["low".into(), "high".into()]), default_effort: Some("high".into()),
            ..found("vendor/unseeded-model", Some("New model"))
        }]);
        let (rows, note) = selection(ROW.id);
        assert_eq!(rows.iter().map(|m| m.name).collect::<Vec<_>>(), ["vendor/unseeded-model"]);
        assert_eq!((rows[0].display, rows[0].source), ("New model", source.label()));
        assert_eq!(efforts_for(ROW.id, rows[0].name), ["low", "high"]);
        assert_eq!(default_effort(ROW.id, rows[0].name), Some("high"));
        assert!(note.contains("Fixture API · API de modelos · Lista de la fuente"), "{note}");
        assert!(!note.contains("Semilla"));
        assert_eq!(default_model(ROW.id), None);
    }

    #[test]
    fn selector_distinguishes_stale_empty_and_a_new_connection_without_a_list() {
        use discovery::{Issue, Snapshot};
        let source = Source::Api("local");
        {
            let _guard = discovery::inject_snapshot(source, Snapshot {
                list: Some(vec![found("old-server-model", None)].into()), issue: Some(Issue::Failed), ..Default::default()
            });
            let (rows, note) = selection("local");
            assert_eq!(rows[0].name, "old-server-model");
            assert!(note.contains("Última lista conocida · no se pudo actualizar"), "{note}");
            assert!(!note.contains("Semilla"));
        }
        {
            let _guard = discovery::inject(source, vec![]);
            let (rows, note) = selection("local");
            assert!(rows.is_empty());
            assert!(note.contains("La fuente no informa de modelos disponibles"), "{note}");
            assert!(!note.contains("Última lista conocida") && !note.contains("Semilla"));
        }
        {
            let _guard = discovery::inject_snapshot(source, Snapshot { refreshing: true, ..Default::default() });
            let (rows, note) = selection("local");
            assert!(rows.is_empty());
            assert!(note.contains("Consulta pendiente") && !note.contains("Actualización pendiente"), "avoid duplicate pending notices: {note}");
            assert!(!note.contains("Última lista conocida"));
        }
    }

    #[test]
    fn selector_labels_seed_fallback_format_failure_and_non_enumerability_explicitly() {
        use discovery::{Issue, Snapshot};
        let source = Source::Claude;
        for (issue, text) in [(None, "Consulta pendiente"), (Some(Issue::Failed), "No se pudo actualizar"),
            (Some(Issue::Unrecognized), "Formato no reconocido"), (Some(Issue::NotEnumerable), "La fuente no permite enumerar modelos")] {
            let _guard = discovery::inject_snapshot(source, Snapshot { issue, ..Default::default() });
            let (rows, note) = selection("claude");
            assert_eq!(rows, seed(Catalogue::Claude));
            assert!(note.contains("Claude Code") && note.contains(text) && note.contains("Semilla de respaldo"), "{note}");
        }
        let _guard = discovery::inject_snapshot(source, Snapshot {
            list: Some(vec![found("claude-observed", None)].into()), issue: Some(Issue::Unrecognized), refreshing: true, ..Default::default()
        });
        let (rows, note) = selection("claude");
        assert_eq!(rows[0].name, "claude-observed");
        assert!(note.contains("Última lista conocida · no se pudo actualizar · formato no reconocido"), "{note}");
        assert!(note.contains("Actualización pendiente") && !note.contains("Semilla"));
    }

    #[test]
    fn an_explicit_non_enumerable_row_uses_its_seed_and_auto_stays_empty() {
        use crate::assistant::registry::{self, compat_engine};
        static ROW: registry::EngineInfo = registry::EngineInfo {
            models: Catalogue::Claude, model_source: None,
            ..compat_engine!("not-enumerable-fixture", "Offline fixture", "https://fixture.example/v1/chat/completions", "offline-api-key", "OFFLINE_KEY", "OFFLINE_MODEL")
        };
        registry::register_for_test(&ROW);
        let (rows, note) = selection(ROW.id);
        assert_eq!(rows, seed(Catalogue::Claude));
        assert!(note.contains("La fuente no permite enumerar modelos") && note.contains("Semilla de respaldo"), "{note}");
        assert!(selection("auto").0.is_empty());
        assert!(selection("unknown-fixture").0.is_empty());
    }

    #[test]
    fn opencode_lists_what_opencode_models_lists_and_takes_any_provider_model_but_picks_none() {
        assert!(names("opencode").is_empty(), "nothing read yet: no seed, nothing listed");
        assert!(has_models("opencode") && is_free("opencode"));
        let _opencode = discovery::inject(Source::OpenCode, vec![found("opencode/big-pickle", None), found("opencode-go/kimi-k2", None)]);
        // The API source of a free-text row must never stand in for `opencode models`.
        let _api = discovery::inject(Source::Api("opencode"), vec![found("wrong/source", None)]);
        assert_eq!(names("opencode"), ["opencode/big-pickle", "opencode-go/kimi-k2"]);
        assert_eq!(models_for("opencode")[1].source, Source::OpenCode.label());
        assert_eq!(default_model("opencode"), None, "AETHER never picks an OpenCode model");
        assert!(is_valid("opencode", "anthropic/claude-sonnet-5-5"), "an unlisted provider/model is accepted");
        assert!(!is_valid("opencode", "kimi-k2"), "OpenCode needs provider/model");
        assert!(!is_valid("opencode", "--model"));
        assert!(names("openrouter").is_empty(), "another free-text engine never sees OpenCode's list");
        assert!(is_valid("local", "qwen3:4b"), "the slash rule is OpenCode's alone");
    }
}
