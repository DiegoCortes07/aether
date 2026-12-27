use super::*;

#[test]
fn cli_catalogs_are_program_scoped_and_exclude_implicit_defaults() {
    for (program, engine) in [("claude", "claude"), ("codex", "openai"), ("agy", "agy")] {
        let actual = for_program(program).unwrap();
        let expected: Vec<_> = models::names(engine).into_iter().filter(|m| *m != "default").collect();
        assert_eq!(actual.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), expected);
        for c in actual { assert_eq!(c.efforts.unwrap(), launch::efforts_for(engine, &c.id)); }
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
        "claude-bridge/claude-opus-5-6",
        "claude-bridge/claude-sonnet-5-5",
        "openai-codex/gpt-6-astra",
        "openai-codex/gpt-6.2-sol",
        "deepseek/deepseek-flash",
        "opencode-go/deepseek-v4.1-flash",
    ] {
        assert!(ids.contains(&expected), "missing {expected} in {ids:?}");
    }
}

/// Boards where these are the best models, in this order.
fn best(order: &[&str]) -> impl Drop {
    use crate::assistant::benchmarks::{inject, Board};
    inject(&[(Board::Agent, order), (Board::Epoch, order), (Board::Web, order)])
}

#[test]
fn unsupported_catalogs_are_unavailable_not_an_empty_verified_list() {
    for program in ["opencode", "deepseek"] { assert!(for_program(program).is_none()); }
}

fn found(id: &str, efforts: Option<&[&str]>) -> crate::assistant::discovery::Found {
    crate::assistant::discovery::Found {
        id: id.into(),
        display: None,
        efforts: efforts.map(|e| e.iter().map(|s| (*s).to_owned()).collect()),
        default_effort: None,
    }
}

#[test]
fn gentle_shell_lists_what_the_source_lists_best_first_and_drops_what_it_no_longer_has() {
    use crate::assistant::discovery::{inject, Source};
    let _boards = best(&["Gemini 4 Neon", "Claude Opus 5.5"]);
    let _guard = inject(Source::GentleShell, vec![
        found("antigravity/gemini-4-neon", None),
        found("antigravity/gemini-5-xenon", None),
        found("antigravity/gemini-pro-orchestrator", Some(&["off"])),
    ]);
    let actual = for_program("gentle-shell").unwrap();
    let ids: Vec<&str> = actual.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["antigravity/gemini-5-xenon", "antigravity/gemini-4-neon", "antigravity/gemini-pro-orchestrator"], "the new generation is on top");
    assert_eq!(actual[0].efforts.as_deref(), Some(GENTLE_THINKING));
    assert_eq!(actual[1].efforts.as_deref(), Some(GENTLE_THINKING), "a model the source says has thinking accepts Pi's levels without a seed edit");
    assert_eq!(actual[2].efforts.as_deref(), Some(&["off"][..]));
    assert_eq!(gentle_shell_names(), ids);
    assert_eq!(gentle_shell_efforts_for("antigravity/gemini-pro-orchestrator"), ["off"]);
    assert_eq!(gentle_shell_efforts_for("antigravity/gemini-5-xenon"), GENTLE_THINKING);
}

#[test]
fn a_model_gentle_shell_serves_twice_comes_first_from_a_known_provider() {
    use crate::assistant::discovery::{inject, Source};
    let _boards = best(&["GPT-6.3 Astra", "Claude Opus 5.5", "GPT-6.2 Astra"]);
    let _guard = inject(Source::GentleShell, ["anthropic/claude-opus-5.5", "claude-bridge/claude-opus-5-5", "github-copilot/gpt-6.3-astra", "openai-codex/gpt-6.2-astra",
        "openai-codex/gpt-6.3-astra", "zeta/unknown"].map(|id| found(id, None)).to_vec());
    assert_eq!(gentle_shell_names(), ["openai-codex/gpt-6.3-astra", "github-copilot/gpt-6.3-astra", "claude-bridge/claude-opus-5-5", "anthropic/claude-opus-5.5",
        "openai-codex/gpt-6.2-astra", "zeta/unknown"]);
}

#[test]
fn gentle_shell_without_a_source_list_is_the_seed() {
    let actual = for_program("gentle-shell").unwrap();
    assert_eq!(actual.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), GENTLE_SHELL_MODELS);
    assert_eq!(gentle_shell_names(), GENTLE_SHELL_MODELS);
    assert!(actual.iter().all(|c| c.efforts.as_deref() == Some(GENTLE_THINKING)));
}

#[test]
fn opencode_lists_the_source_models_best_first_with_unknown_efforts() {
    use crate::assistant::discovery::{inject, Source};
    let _boards = best(&["GPT-6.3 Astra"]);
    let _guard = inject(Source::OpenCode, vec![found("anthropic/claude-x", None), found("openai/gpt-6.3-astra", None)]);
    let actual = for_program("opencode").expect("opencode catalog from its source");
    assert_eq!(actual.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["openai/gpt-6.3-astra", "anthropic/claude-x"]);
    assert!(actual.iter().all(|c| c.efforts.is_none()));
}

#[test]
fn a_new_codex_or_claude_model_reaches_the_launch_selector() {
    use crate::assistant::discovery::{inject, Source};
    let _codex = inject(Source::Codex, vec![found("gpt-9-nova", Some(&["low", "high"]))]);
    let _claude = inject(Source::Claude, vec![found("claude-opus-9-1", None)]);
    let codex = for_program("codex").unwrap();
    let nova = codex.iter().find(|c| c.id == "gpt-9-nova").expect("new codex model");
    assert_eq!(nova.efforts.as_deref(), Some(&["low", "high"][..]));
    assert!(for_program("claude").unwrap().iter().any(|c| c.id == "claude-opus-9-1"));
}
