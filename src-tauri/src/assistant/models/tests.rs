use super::*;

#[test]
fn each_engine_lists_its_default_first() {
    let first = |engine| names(engine).first().copied();
    assert_eq!(first("deepseek"), Some("deepseek-flash"));
    assert_eq!(first("agy"), Some("gemini-3.8-flash-low"));
    assert_eq!(first("claude"), Some("claude-sonnet-5-5"));
    assert_eq!(first("openai"), Some("default"));
    for engine in ["deepseek", "agy", "claude", "openai"] {
        assert_eq!(default_model(engine), first(engine), "{engine}");
    }
    assert_eq!(names("deepseek"), ["deepseek-flash", "deepseek-v4-pro"]);
    assert_eq!(names("claude"), ["claude-sonnet-5-5", "claude-opus-5-5", "claude-fable-5-1", "claude-haiku-5-5"]);
}

#[test]
fn the_tables_hold_the_whole_catalogue_of_each_provider_in_order() {
    assert_eq!(names("agy"), [
        "gemini-3.8-flash-low", "gemini-3.8-flash-medium", "gemini-3.8-flash-high",
        "gemini-4-argon-low", "gemini-4-argon-medium", "gemini-4-argon-high",
        "gemini-4-hydrogen-low", "gemini-4-hydrogen-medium", "gemini-4-hydrogen-high", "gemini-4-hydrogen-xhigh",
        "gemini-pro-orchestrator-g1-pro",
        "claude-opus-5-5-low", "claude-opus-5-5-medium", "claude-opus-5-5-high",
        "claude-sonnet-5-5-low", "claude-sonnet-5-5-medium", "claude-sonnet-5-5-high",
        "gpt-oss-120b-medium",
    ]);
    assert_eq!(names("openai"), ["default", "gpt-6.1-sol", "gpt-6-astra", "gpt-6.1-terra", "gpt-6-sol", "gpt-6-luna", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"]);
}

#[test]
fn every_entry_has_a_display_name_and_a_dated_source() {
    for engine in ["deepseek", "agy", "claude", "openai"] {
        for model in models_for(engine) {
            assert!(!model.display.trim().is_empty(), "{engine}/{}", model.name);
            assert!(model.verified, "{engine}/{} is listed from a real catalogue", model.name);
            assert!(model.source.contains("2026-11-13"), "{engine}/{}: {}", model.name, model.source);
        }
    }
    assert_eq!(display_name("deepseek", "deepseek-flash"), Some("DeepSeek V4.1 Flash"));
    assert_eq!(display_name("deepseek", "deepseek-v4-pro"), Some("DeepSeek V4 Pro"));
    assert_eq!(display_name("agy", "gemini-4-argon-high"), Some("Gemini 4 Argon (High)"));
    assert_eq!(display_name("claude", "claude-sonnet-5-5"), Some("Claude Sonnet 5.5"));
    assert_eq!(display_name("agy", "gemini-pro-orchestrator-g1-pro"), Some("Orchestrator (Argon)"));
    let codex = [("gpt-6.1-sol", "GPT-6.1-Sol"), ("gpt-6-astra", "GPT-6-Astra"), ("gpt-6.1-terra", "GPT-6.1 Terra"), ("gpt-6-sol", "GPT-6-Sol"), ("gpt-6-luna", "GPT-6-Luna"), ("gpt-5.6-sol", "GPT-5.6-Sol"), ("gpt-5.6-terra", "GPT-5.6-Terra"), ("gpt-5.6-luna", "GPT-5.6-Luna")];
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
    assert_eq!(listing("claude"), "claude-sonnet-5-5, claude-opus-5-5, claude-fable-5-1, claude-haiku-5-5");
}

#[test]
fn an_alias_maps_to_its_full_name_for_display_and_a_full_name_maps_to_itself() {
    for (alias, full) in [("sonnet", "claude-sonnet-5-5"), ("opus", "claude-opus-5-5"), ("fable", "claude-fable-5-1")] {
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
