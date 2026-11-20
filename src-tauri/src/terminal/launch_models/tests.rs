use super::*;

#[test]
fn cli_catalogs_are_program_scoped_and_exclude_implicit_defaults() {
    for (program, engine) in [("claude", "claude"), ("codex", "openai"), ("agy", "agy")] {
        let actual = for_program(program).unwrap();
        let expected: Vec<_> = models::names(engine).into_iter().filter(|m| *m != "default").collect();
        assert_eq!(actual.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), expected);
        for c in actual { assert_eq!(c.efforts.unwrap(), models::efforts_for(engine, &c.id)); }
    }
}

#[test]
fn gentle_shell_catalog_includes_antigravity_bridge_gemini_and_hybrid_provider_models() {
    let actual = for_program("gentle-shell").expect("gentle-shell launch catalog");
    let ids: Vec<&str> = actual.iter().map(|c| c.id.as_str()).collect();
    for expected in [
        "antigravity/gemini-4-neon",
        "antigravity/gemini-4-neon-xhigh",
        "antigravity/gemini-4-argon",
        "antigravity/gemini-4-hydrogen",
        "antigravity/gemini-3-8-flash",
        "claude-bridge/claude-opus-5-5",
        "claude-bridge/claude-sonnet-5-5",
        "openai-codex/gpt-6-astra",
        "openai-codex/gpt-6.2-sol",
        "deepseek/deepseek-flash",
    ] {
        assert!(ids.contains(&expected), "missing {expected} in {ids:?}");
    }
}

#[test]
fn unsupported_catalogs_are_unavailable_not_an_empty_verified_list() {
    for program in ["opencode", "deepseek"] { assert!(for_program(program).is_none()); }
}
