use super::*;

#[test]
fn each_engine_lists_its_default_first() {
    let first = |engine| names(engine).first().copied();
    assert_eq!(first("deepseek"), Some("deepseek-flash"));
    assert_eq!(first("agy"), Some("gemini-3.8-flash-low"));
    assert_eq!(first("claude"), Some("sonnet"));
    assert_eq!(first("openai"), Some("default"));
    for engine in ["deepseek", "agy", "claude", "openai"] {
        assert_eq!(default_model(engine), first(engine), "{engine}");
    }
    assert_eq!(names("deepseek"), ["deepseek-flash", "deepseek-v4-pro"]);
    assert_eq!(names("claude"), ["sonnet", "opus", "fable"]);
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
}

#[test]
fn the_unverified_names_are_exactly_the_ones_nothing_in_the_repo_or_the_cli_help_confirms() {
    let unverified: Vec<_> = ["deepseek", "agy", "claude", "openai"].into_iter().flat_map(models_for).filter(|m| !m.verified).map(|m| m.name).collect();
    assert_eq!(unverified, ["o3"]);
}

#[test]
fn the_listing_note_names_every_valid_model_of_the_engine() {
    assert_eq!(listing("deepseek"), "deepseek-flash, deepseek-v4-pro");
    assert_eq!(listing("auto"), "");
}
