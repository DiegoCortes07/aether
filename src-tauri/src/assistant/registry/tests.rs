//! Pins the per-engine answers every migrated site gave before the registry existed: hard-coded from the code of that day,
//! never read back from the registry, so a row that drifts from the old literal lists fails here.
use crate::assistant::api::Engine;
use crate::assistant::usage::Usage;
use crate::assistant::{models, pricing};
use crate::persistence::EngineSettings;

const IDS: [&str; 14] = ["auto", "claude", "openai", "deepseek", "agy", "opencode", "anthropic-api", "openai-api", "local", "openrouter", "groq", "kimi", "zai", "gemini"];
const UNKNOWN: [&str; 7] = ["", "codex", "OpenCode", "AUTO", "Claude", "anthropic", "x"];

fn names(engine: &str) -> Vec<&'static str> {
    models::models_for(engine).iter().map(|m| m.name).collect()
}

#[test]
fn the_catalogue_of_every_engine_is_what_it_was() {
    let claude = names("claude");
    assert_eq!(claude.len(), 14);
    assert_eq!((claude[0], claude[1], claude[2], claude[13]), ("claude-sonnet-5-5", "claude-opus-5-6", "claude-opus-5-5", "claude-opus-4-5-20251101"));
    assert_eq!(names("anthropic-api"), claude);
    let openai = names("openai");
    assert_eq!(openai.len(), 11);
    assert_eq!((openai[0], openai[1], openai[10]), ("default", "gpt-6.2-sol", "gpt-5.6-luna"));
    let api = names("openai-api");
    // Adding Astra to the direct API must not reorder older choices or change the CLI above.
    assert_eq!(api, [
        "gpt-6.1-sol", "gpt-6.2-sol", "gpt-6.2-astra", "gpt-6-astra", "gpt-6.1-terra",
        "gpt-6-sol", "gpt-6-luna", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna",
        "gpt-6.3-astra",
    ]);
    assert_eq!(names("deepseek"), ["deepseek-flash", "deepseek-v4-pro"]);
    let agy = names("agy");
    assert_eq!(agy.len(), 18);
    assert_eq!((agy[0], agy[11], agy[17]), ("gemini-4-hydrogen-medium", "gemini-pro-orchestrator-neon", "claude-sonnet-5-5-high"));
    assert!(names("auto").is_empty());
    for id in UNKNOWN { assert!(models::models_for(id).is_empty(), "{id}"); }
}

#[test]
fn the_default_model_and_names_follow_the_catalogue() {
    let defaults = [("auto", None), ("claude", Some("claude-sonnet-5-5")), ("openai", Some("default")), ("deepseek", Some("deepseek-flash")), ("agy", Some("gemini-4-hydrogen-medium")), ("anthropic-api", Some("claude-sonnet-5-5")), ("openai-api", Some("gpt-6.1-sol"))];
    for (id, model) in defaults { assert_eq!(models::default_model(id), model, "{id}"); }
    for id in UNKNOWN { assert_eq!(models::default_model(id), None, "{id}"); }
    assert_eq!(models::listing("deepseek"), "deepseek-flash, deepseek-v4-pro");
    assert_eq!(models::listing("auto"), "");
    assert_eq!(models::display_name("openai", "default"), Some("Predeterminado de Codex"));
    assert_eq!(models::display_name("auto", "default"), None);
}

#[test]
fn a_model_joins_its_family_by_the_engine_it_is_listed_on() {
    assert_eq!(models::family("claude", "claude-opus-5-5"), Some("opus"));
    assert_eq!(models::family("anthropic-api", "claude-fable-5-2"), Some("fable"));
    assert_eq!(models::family("claude", "claude-opus-4-5-20251101"), Some("opus"));
    assert_eq!(models::family("openai", "gpt-6.2-astra"), Some("astra"));
    assert_eq!(models::family("openai-api", "gpt-5.6-luna"), Some("luna"));
    assert_eq!(models::family("openai", "default"), None);
    assert_eq!(models::family("agy", "gemini-4-neon-low"), Some("Gemini 4 Neon"));
    assert_eq!(models::family("agy", "claude-opus-5-5-low"), Some("Claude Opus 5.5"));
    assert_eq!(models::family("deepseek", "deepseek-flash"), None);
    assert_eq!(models::family("auto", "claude-opus-5-5"), None);
    assert_eq!(models::family("openai", "claude-opus-5-5"), None);
    for id in UNKNOWN { assert_eq!(models::family(id, "claude-opus-5-5"), None, "{id}"); }
}

#[test]
fn claude_aliases_stay_accepted_on_both_claude_engines_and_nowhere_else() {
    for engine in ["claude", "anthropic-api"] {
        assert_eq!(models::canonical(engine, "sonnet"), "claude-sonnet-5-5", "{engine}");
        assert_eq!(models::canonical(engine, "opus"), "claude-opus-5-6", "{engine}");
        assert_eq!(models::canonical(engine, "fable"), "claude-fable-5-2", "{engine}");
        assert_eq!(models::canonical(engine, "Sonnet"), "Sonnet", "{engine}");
        assert_eq!(models::find(engine, "SONNET"), Some("sonnet"), "{engine}");
        assert_eq!(models::find(engine, "Claude-Opus-5-5"), Some("claude-opus-5-5"), "{engine}");
        assert!(models::is_valid(engine, "opus") && models::is_valid(engine, "claude-haiku-5-5"), "{engine}");
        assert!(!models::is_valid(engine, "SONNET") && !models::is_valid(engine, "gpt-6.1-sol"), "{engine}");
        assert_eq!(models::with_effort(engine, "sonnet", "low"), Some("sonnet"), "{engine}");
        assert_eq!(models::efforts_for(engine, "opus"), ["low", "medium", "high", "xhigh", "max"], "{engine}");
        assert_eq!(models::default_effort(engine, "fable"), Some("high"), "{engine}");
    }
    for engine in ["openai", "openai-api", "deepseek", "agy", "auto", "Claude", "anthropic"] {
        for alias in ["sonnet", "opus", "fable"] {
            assert_eq!(models::canonical(engine, alias), alias, "{engine} {alias}");
            assert_eq!(models::find(engine, alias), None, "{engine} {alias}");
            assert!(!models::is_valid(engine, alias), "{engine} {alias}");
        }
    }
    assert!(models::is_valid("openai", "default") && !models::is_valid("auto", "default"));
    assert_eq!(models::efforts_for("deepseek", "deepseek-flash"), ["none", "low", "high", "max"]);
    assert_eq!(models::efforts_for("agy", "gemini-4-neon-low"), ["low", "medium", "high", "xhigh"]);
    assert!(models::effort_is_in_model("agy") && !models::effort_is_in_model("claude"));
}

fn usage(input: Option<u64>, read: Option<u64>, miss: Option<u64>, output: Option<u64>) -> Usage {
    Usage { input, output, cache_read: read, cache_write: None, cache_miss: miss, elapsed_ms: None }
}

#[test]
fn only_the_two_api_engines_are_priced_and_an_unknown_price_is_never_zero() {
    for id in IDS { assert_eq!(pricing::is_priced(id), id == "anthropic-api" || id == "openai-api", "{id}"); }
    for id in UNKNOWN { assert!(!pricing::is_priced(id), "{id}"); }
    let claude = usage(Some(15), Some(7), Some(8), Some(11));
    assert_eq!(pricing::cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &claude), Some(127));
    let gpt = usage(Some(1000), Some(400), Some(600), Some(200));
    assert_eq!(pricing::cost_micro_usd("openai-api", "gpt-6.1-sol", &gpt), Some(3240));
    for (id, model) in [("claude", "claude-sonnet-5-5"), ("openai", "gpt-6.1-sol"), ("deepseek", "deepseek-flash"), ("agy", "gemini-4-neon-low"), ("auto", "claude-sonnet-5-5"), ("anthropic-api", "gpt-6.1-sol"), ("openai-api", "claude-sonnet-5-5"), ("anthropic-api", "sonnet"), ("Anthropic-API", "claude-sonnet-5-5"), ("", "claude-sonnet-5-5"), ("opencode", "x")] {
        assert_eq!(pricing::cost_micro_usd(id, model, &claude), None, "{id} {model}");
    }
}

#[test]
fn the_direct_api_ids_and_key_aliases_resolve_as_before() {
    assert_eq!(Engine::from_id("anthropic-api"), Some(Engine::Anthropic));
    assert_eq!(Engine::from_id("openai-api"), Some(Engine::OpenAi));
    for id in ["auto", "claude", "openai", "deepseek", "agy"].into_iter().chain(UNKNOWN).chain(["Anthropic-API", "openai-api "]) {
        assert_eq!(Engine::from_id(id), None, "{id}");
    }
    for target in ["anthropic", "ANTHROPIC-API", "Claude", "anthropic-api", "claude"] { assert_eq!(Engine::from_key_target(target), Some(Engine::Anthropic), "{target}"); }
    for target in ["openai", "OpenAI-Api", "OPENAI", "openai-api"] { assert_eq!(Engine::from_key_target(target), Some(Engine::OpenAi), "{target}"); }
    for target in ["deepseek", "", "codex", "x", "openai-api ", "agy", "auto"] { assert_eq!(Engine::from_key_target(target), None, "{target}"); }
    assert_eq!((Engine::Anthropic.id(), Engine::OpenAi.id()), ("anthropic-api", "openai-api"));
}

#[test]
fn the_setup_list_the_key_variables_and_the_saved_choice_are_what_they_were() {
    assert_eq!(crate::setup::provider::ENGINES, IDS);
    for id in IDS { assert!(EngineSettings { engine: id.into(), fallback: true }.is_valid(), "{id}"); }
    for id in UNKNOWN { assert!(!EngineSettings { engine: id.into(), fallback: true }.is_valid(), "{id}"); }
    let vars = [("deepseek", Some("DEEPSEEK_API_KEY")), ("anthropic-api", Some("ANTHROPIC_API_KEY")), ("openai-api", Some("OPENAI_API_KEY")), ("openrouter", Some("OPENROUTER_API_KEY")), ("groq", Some("GROQ_API_KEY")), ("kimi", Some("MOONSHOT_API_KEY")), ("zai", Some("ZAI_API_KEY")), ("gemini", Some("GEMINI_API_KEY")), ("auto", None), ("claude", None), ("openai", None), ("agy", None)];
    for (id, var) in vars { assert_eq!(crate::setup::auth::env_name(id), var, "{id}"); }
    for id in UNKNOWN.into_iter().chain(["DEEPSEEK", "anthropic"]) { assert_eq!(crate::setup::auth::env_name(id), None, "{id}"); }
}

#[test]
fn the_setup_guidance_names_every_engine_and_key_variable_in_order() {
    let fixture = crate::setup::tests::Fx::new();
    let text = crate::setup::guidance(&fixture.env());
    assert!(text.contains("/provider <motor>  (auto, claude, openai, deepseek, agy, opencode, anthropic-api, openai-api, local, openrouter, groq, kimi, zai, gemini); luego /model y /effort."), "{text}");
    assert!(text.contains("o la variable DEEPSEEK_API_KEY / ANTHROPIC_API_KEY / OPENAI_API_KEY / OPENROUTER_API_KEY / GROQ_API_KEY / MOONSHOT_API_KEY / ZAI_API_KEY / GEMINI_API_KEY.\n"), "{text}");
    // The engines' states follow, in the same order, after the list.
    let mut at = text.find("luego /model y /effort.").unwrap();
    for id in IDS {
        at += text[at..].find(&format!("{id}: ")).unwrap_or_else(|| panic!("{id}\n{text}"));
    }
}

#[test]
fn the_local_row_is_keyless_unpriced_native_small_context_and_never_a_key_target() {
    use crate::assistant::registry::{self, Kind};
    let row = registry::get("local").expect("the local row");
    assert_eq!((row.kind, row.label, row.key_env, row.key_aliases.len(), row.native, row.counts_calls, row.large_context), (Kind::Api, "Local", None, 0, true, false, false));
    assert_eq!((row.transport, row.api), ("servidor local · sin clave · ", Some(Engine::Local)));
    assert_eq!(registry::IDS.iter().position(|id| *id == "local"), Some(registry::IDS.len() - 6), "after openai-api, before the compat rows that follow (openrouter, groq, kimi, zai, gemini)");
    assert_eq!(Engine::from_id("local"), Some(Engine::Local));
    assert_eq!(Engine::from_key_target("local"), None);
    assert!(Engine::Local.key_account().is_none() && Engine::Local.key_env().is_none() && Engine::Local.audit_kind().is_none() && Engine::Local.os_key_store().is_none());
    assert_eq!(crate::setup::auth::env_name("local"), None);
    assert!(!pricing::is_priced("local") && pricing::cost_micro_usd("local", "qwen3:4b", &usage(Some(10), None, None, Some(5))).is_none());
    assert_eq!(models::default_model("local"), None);
    assert!(names("local").is_empty() && models::efforts_for("local", "qwen3:4b").is_empty());
}

// ---- compat rows (odd/tasks/compat-provider.md D2-D4) ----

#[test]
fn every_fixed_endpoint_is_https_and_not_loopback_and_every_loopback_row_is_keyless() {
    use crate::assistant::registry::{self, CompatKey, Endpoint};
    let mut compat_rows = 0;
    for row in registry::ENGINES.iter() {
        let Some(compat) = row.compat else { continue };
        compat_rows += 1;
        assert_eq!(row.api, Some(Engine::Compat(row.id)), "{}: addressed by its own id", row.id);
        match compat.endpoint {
            Endpoint::Fixed(url) => {
                let rest = url.strip_prefix("https://").unwrap_or_else(|| panic!("{}: not https: {url}", row.id));
                let host = rest.split(['/', ':']).next().unwrap().to_ascii_lowercase();
                assert!(!host.is_empty() && host != "localhost" && !host.starts_with("127.") && host != "[::1]" && host != "0.0.0.0" && !host.ends_with(".local"), "{}: loopback host {host}", row.id);
                assert!(url.ends_with("/chat/completions") && !url.contains(['?', '#', '@', ' ']), "{}: {url}", row.id);
                assert!(matches!(compat.key, CompatKey::Store { .. }), "{}: a fixed endpoint is a keyed one", row.id);
            }
            Endpoint::Loopback { .. } => assert_eq!(compat.key, CompatKey::None, "{}: a loopback row never has a key", row.id),
        }
        match compat.key {
            CompatKey::Store { account, .. } => {
                assert!(row.key_env.is_some() && !row.key_aliases.is_empty() && account.ends_with("-api-key"), "{}: a keyed row names its variable, alias and account", row.id);
            }
            CompatKey::None => assert!(row.key_env.is_none() && row.key_aliases.is_empty(), "{}: a keyless row has no variable and no /key", row.id),
        }
        assert_eq!(row.kind, registry::Kind::Api, "{}", row.id);
    }
    assert!(compat_rows >= 1, "`local` is one");
    let from_table: Vec<Engine> = registry::ENGINES.iter().filter_map(|e| e.api).collect();
    assert_eq!(crate::assistant::api::ENGINES.to_vec(), from_table, "the boot list is every API row in table order");
    assert_eq!(&from_table[..2], [Engine::Anthropic, Engine::OpenAi], "anthropic-api and openai-api come first");
}

#[test]
fn a_keyed_compat_engine_is_addressed_by_its_row_for_keys_models_and_configuration() {
    use crate::assistant::registry::{self, compat_engine};
    use crate::assistant::Provider;
    static ROW: registry::EngineInfo = compat_engine!("testcompat", "TestCloud", "https://api.testcloud.example/v1/chat/completions", "testcompat-api-key", "TESTCOMPAT_API_KEY", "AETHER_TESTCOMPAT_MODEL");
    registry::register_for_test(&ROW);
    let engine = Engine::from_id("testcompat").unwrap();
    assert_eq!(engine, Engine::Compat("testcompat"));
    assert_eq!(engine.id(), "testcompat");
    assert!(engine.keyed());
    assert_eq!((engine.key_account(), engine.key_env(), engine.model_env(), engine.audit_kind()), (Some("testcompat-api-key"), Some("TESTCOMPAT_API_KEY"), "AETHER_TESTCOMPAT_MODEL", Some("testcompat_key")));
    assert_eq!(engine.key_required(), Some("Sin API key de TestCloud. Usa /key testcompat o /setup."));
    assert_eq!(engine.model_required(), "Configura el modelo de TestCloud con /model <nombre> o AETHER_TESTCOMPAT_MODEL.");
    assert_eq!((engine.default_model(), engine.refusal()), ("", None));
    assert!(engine.os_key_store().is_some());
    assert_eq!(crate::setup::auth::env_name("testcompat"), Some("TESTCOMPAT_API_KEY"));
    // Configured from a reader: the key and the model come from the row's variables, and nothing else is read.
    let read = |name: &str| match name { "TESTCOMPAT_API_KEY" => Some("k".to_owned()), "AETHER_TESTCOMPAT_MODEL" => Some(" vendor/m:free ".to_owned()), _ => None };
    let provider = engine.configure(read).unwrap();
    assert_eq!((provider.name(), provider.model(), provider.readiness()), ("testcompat", "vendor/m:free".to_owned(), Ok(())));
    let no_key = engine.configure(|name| (name == "AETHER_TESTCOMPAT_MODEL").then(|| "m".to_owned())).unwrap();
    assert_eq!(no_key.readiness(), Err("Sin API key de TestCloud. Usa /key testcompat o /setup.".to_owned()));
}

#[test]
fn each_connection_declares_its_discovery_source_independently_of_its_seed() {
    use crate::assistant::{discovery::Source, registry};
    for (id, source) in [("auto", None), ("claude", Some(Source::Claude)), ("openai", Some(Source::Codex)),
        ("agy", Some(Source::Agy)), ("opencode", Some(Source::OpenCode)),
        ("anthropic-api", Some(Source::Api("anthropic-api"))), ("openai-api", Some(Source::Api("openai-api"))),
        ("deepseek", Some(Source::Api("deepseek")))] {
        assert_eq!(registry::get(id).unwrap().model_source, source, "{id}");
    }
    for row in registry::ENGINES.iter().filter(|row| row.compat.is_some()) {
        assert_eq!(row.model_source, Some(Source::Api(row.id)), "{}", row.id);
    }
    assert_eq!(registry::get("claude").unwrap().models, registry::get("anthropic-api").unwrap().models);
    assert_ne!(registry::get("claude").unwrap().model_source, registry::get("anthropic-api").unwrap().model_source);
}
