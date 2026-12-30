//! Whether a model sees images (docs/aether-images.md, «Which models see»), asked before a message with images is sent.
//!
//! The answer comes from the engine's own catalogue (`discovery::Snapshot::vision`), so a model the provider adds, or one it
//! teaches to see, needs no change here. The few rules below cover only the catalogues that say nothing about images. A model
//! nobody vouches for is `Unknown`: it is sent the image, and when its provider refuses it (`refused`) the turn goes on with
//! a reading and the model counts as blind until AETHER restarts.
use super::{discovery, models, registry, AssistantError};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sight { Yes, No, Unknown }

fn blind() -> &'static Mutex<HashSet<(String, String)>> {
    static BLIND: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    BLIND.get_or_init(Default::default)
}

/// The provider of `model` refused a message because of its images.
pub(crate) fn refused(engine: &str, model: &str) {
    blind().lock().unwrap_or_else(|e| e.into_inner()).insert((engine.to_owned(), model.to_owned()));
}

/// Whether `error` may be a provider turning a request down because of its images, for a model nobody vouches for. The
/// providers say it in their own ways, so the request is tried once more without them instead of reading their words. A
/// provider that is down is not one of those ways, except for the local servers, which fail with a 500 on an image, and for
/// OpenCode, which gives one code to everything: only what it could not explain counts.
pub(crate) fn may_be_about_images(engine: &str, model: &str, error: &AssistantError) -> bool {
    let (refused, detail_ok) = match error.code {
        "rejected" | "invalid" | "no_model" => (true, error.detail.is_none()),
        "server" => (engine == "local", error.detail.is_none()),
        "provider" => (
            engine == "opencode" && error.message == OPENCODE_UNEXPLAINED,
            matches!(error.detail.as_deref(), None | Some("provider.invalid-request" | "provider.error")),
        ),
        _ => (false, false),
    };
    refused && detail_ok && sight(engine, model) == Sight::Unknown
}

/// What AETHER says of an OpenCode failure that is none of those it knows (access, quota, connection).
pub(crate) const OPENCODE_UNEXPLAINED: &str = "OpenCode informó un error";

pub(crate) fn sight(engine: &str, model: &str) -> Sight {
    let Some(row) = registry::get(engine).filter(|row| row.vision) else { return Sight::No };
    if blind().lock().unwrap_or_else(|e| e.into_inner()).contains(&(engine.to_owned(), model.to_owned())) { return Sight::No; }
    let model = models::canonical(engine, model);
    let declared = row.model_source.and_then(|source| discovery::snapshot(source).vision.get(model).copied());
    match declared {
        Some(true) => Sight::Yes,
        Some(false) => Sight::No,
        None => undeclared(engine, model),
    }
}

/// What the providers document for the catalogues that do not say it.
fn undeclared(engine: &str, model: &str) -> Sight {
    match engine {
        // Every model these three serve takes images (and AGY says so again when it starts, `promptCapabilities.image`).
        "claude" | "anthropic-api" | "agy" => Sight::Yes,
        // Codex's own default and the models both lists share.
        "openai" => Sight::Yes,
        "openai-api" if models::is_seeded(engine, model) => Sight::Yes,
        "deepseek" => if crate::aether::mcp_rpc::supports_screenshot(engine, model) { Sight::Yes } else { Sight::No },
        "gemini" if model.starts_with("gemini-") => Sight::Yes,
        _ => Sight::Unknown,
    }
}

/// How a person knows `model` of `engine`: its name in the picker, or its id.
pub(crate) fn name(engine: &str, model: &str) -> String {
    let id = models::canonical(engine, model);
    if engine == "openai" && id == "default" { return "Codex".to_owned(); }
    models::display_name(engine, id).unwrap_or(id).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use discovery::{inject_snapshot, Snapshot, Source};

    fn says(source: Source, facts: &[(&str, bool)]) -> impl Drop {
        let vision = facts.iter().map(|(id, sees)| ((*id).to_owned(), *sees)).collect::<discovery::Sights>();
        inject_snapshot(source, Snapshot { vision: vision.into(), ..Default::default() })
    }

    #[test]
    fn what_the_catalogue_declares_decides_for_every_engine_whatever_the_name_suggests() {
        for (engine, source) in [("claude", Source::Claude), ("openai", Source::Codex), ("opencode", Source::OpenCode), ("deepseek", Source::Api("deepseek")),
            ("openrouter", Source::Api("openrouter")), ("kimi", Source::Api("kimi")), ("local", Source::Api("local"))] {
            let _catalogue = says(source, &[("vendor/sees-nothing", false), ("vendor/plain", true)]);
            assert_eq!(sight(engine, "vendor/sees-nothing"), Sight::No, "{engine}");
            assert_eq!(sight(engine, "vendor/plain"), Sight::Yes, "{engine}");
        }
    }

    #[test]
    fn a_silent_catalogue_leaves_the_documented_rule_or_an_honest_doubt() {
        for (engine, model, expected) in [
            ("claude", "claude-sonnet-5-5", Sight::Yes), ("claude", "sonnet", Sight::Yes), ("anthropic-api", "claude-opus-5-5", Sight::Yes),
            ("agy", "gemini-4-neon-low", Sight::Yes), ("openai", "default", Sight::Yes), ("openai-api", "gpt-6.1-sol", Sight::Yes),
            ("openai-api", "gpt-3.5-turbo", Sight::Unknown), ("gemini", "gemini-4-neon", Sight::Yes), ("gemini", "gemma-4", Sight::Unknown),
            ("deepseek", "deepseek-flash", Sight::Yes), ("deepseek", "deepseek-v4-pro", Sight::No),
            ("opencode", "opencode/beam-free", Sight::Unknown), ("groq", "llama-9", Sight::Unknown), ("local", "llama3.2", Sight::Unknown),
            ("auto", "", Sight::No), ("nope", "x", Sight::No),
        ] {
            assert_eq!(sight(engine, model), expected, "{engine} {model}");
        }
    }

    #[test]
    fn only_a_refused_request_of_a_doubtful_model_is_tried_again_without_its_images() {
        let about = |engine: &str, model: &str, code: &'static str| may_be_about_images(engine, model, &AssistantError::new(code, "x"));
        for code in ["rejected", "invalid", "no_model"] { assert!(about("groq", "doubtful", code), "{code}"); }
        for code in ["server", "provider", "timeout", "network", "quota", "cancelled"] { assert!(!about("groq", "doubtful", code), "{code}"); }
        assert!(about("local", "doubtful", "server"), "a local server answers 500 to an image its model cannot take");
        let opencode = |message: &str| may_be_about_images("opencode", "prov/doubtful", &AssistantError::new("provider", message));
        assert!(opencode(OPENCODE_UNEXPLAINED) && !opencode("OpenCode informó un límite de uso"), "a quota says nothing of images");
        let opencode_detail = |detail: Option<&str>| may_be_about_images("opencode", "prov/doubtful", &AssistantError {
            detail: detail.map(str::to_owned),
            ..AssistantError::new("provider", OPENCODE_UNEXPLAINED)
        });
        for allowed in [None, Some("provider.invalid-request"), Some("provider.error")] {
            assert!(opencode_detail(allowed), "opencode image fallback must allow detail={allowed:?}");
        }
        for blocked in [
            Some("provider.auth"),
            Some("provider.quota"),
            Some("provider.transport"),
            Some("refusal"),
            Some(crate::assistant_opencode_native::DISCONNECTED),
            Some("bridge_status=unlisted"),
        ] {
            assert!(!opencode_detail(blocked), "opencode image fallback must reject detail={blocked:?}");
        }
        assert!(!may_be_about_images("groq", "doubtful", &AssistantError {
            detail: Some("provider.invalid-request".into()),
            ..AssistantError::new("rejected", "x")
        }), "non-opencode engines still require detail == None");
        assert!(!about("claude", "claude-sonnet-5-5", "rejected") && !about("deepseek", "deepseek-v4-pro", "rejected"), "what is known is not in doubt");
    }

    #[test]
    fn a_model_that_refused_an_image_is_blind_from_then_on_and_only_that_one() {
        assert_eq!(sight("groq", "refuses-in-this-test"), Sight::Unknown);
        refused("groq", "refuses-in-this-test");
        assert_eq!(sight("groq", "refuses-in-this-test"), Sight::No);
        assert_eq!(sight("zai", "refuses-in-this-test"), Sight::Unknown);
    }
}
