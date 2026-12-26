//! Read-only view of Gentle Shell's saved model profiles
//! (`%LOCALAPPDATA%\gentle-shell\config\gentle-ai\profiles.json`; `$XDG_CONFIG_HOME/gentle-shell/gentle-ai/profiles.json` on
//! Linux). AETHER never writes that file: a launch only borrows the
//! orchestrator flags and a normalized whole-profile snapshot for the per-launch session binding.

use super::protocol::TermError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// A bigger file is not a profiles file; it is ignored instead of read.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const NAME_MAX: usize = 64;
/// The profile entry that holds the model Gentle Shell gives its workers.
const WORKER_KEY: &str = "gentle-ai-worker";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub name: String,
    pub orchestrator_model: Option<String>,
    pub orchestrator_thinking: Option<String>,
    pub worker_model: Option<String>,
    pub active: bool,
}

/// The same profile-name grammar as the per-launch extension (reserved object keys excluded).
pub fn validate_name(name: &str) -> Result<&str, TermError> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let ok = (1..=NAME_MAX).contains(&name.len()) && name.chars().all(ok_char)
        && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && !matches!(name, "constructor" | "prototype" | "__proto__");
    if ok { Ok(name) } else { Err(TermError::bad_launch()) }
}

/// Maps user-facing multi-provider profile aliases (`claude+gemini`, `openai+gemini`, `deepseek+gemini`, `solo gemini`)
/// to their Gentle Shell `profiles.json` canonical identifiers (`gemini-anthropic-mix`, `gemini-openai-mix`, `gemini-deepseek-mix`, `gemini-only`).
pub fn canonical_name(name: &str) -> &str {
    let trimmed = name.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "claude+gemini" | "claude-gemini" | "gemini+claude" | "gemini-claude" | "gemini-anthropic-mix" => "gemini-anthropic-mix",
        "openai+gemini" | "openai-gemini" | "codex+gemini" | "codex-gemini" | "gemini+openai" | "gemini-openai" | "gemini-openai-mix" => "gemini-openai-mix",
        "deepseek+gemini" | "deepseek-gemini" | "gemini+deepseek" | "gemini-deepseek" | "gemini-deepseek-mix" => "gemini-deepseek-mix",
        "solo gemini" | "solo-gemini" | "gemini-only" | "solo_gemini" => "gemini-only",
        "opencode-go" | "opencode-go-deepseek" | "opencode-go-deepseek-flash" | "deepseek-flash-opencode" => "opencode-go-deepseek-flash",
        _ => trimmed,
    }
}

/// Normalizes `antigravity-bridge/*` and `antigravity/*` Gemini model references to the canonical Pi model id
/// registered by `@estebanforge/pi-antigravity-bridge` (`antigravity/<slug>`), extracting a `-low|-medium|-high`
/// suffix as the thinking level when no explicit effort was supplied.
pub fn normalize_bridge_model(raw: &str, effort: Option<&str>) -> (String, Option<String>) {
    let trimmed = raw.trim();
    let effort = effort.map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned);
    let Some(slug) = trimmed.strip_prefix("antigravity-bridge/").or_else(|| trimmed.strip_prefix("antigravity/")) else {
        return (trimmed.to_owned(), effort);
    };
    let slug = slug.trim();
    if slug.is_empty() {
        return (trimmed.to_owned(), effort);
    }
    let (base, tier) = match slug.rsplit_once('-') {
        Some((b, t @ ("low" | "medium" | "high"))) if b.starts_with("gemini-") || b.starts_with("claude-") => (b, Some(t)),
        _ => (slug, None),
    };
    let pi_id = if base == "gemini-3.8-flash" { "gemini-3-8-flash" } else { base };
    let next_effort = effort.or_else(|| tier.map(str::to_owned));
    (format!("antigravity/{pi_id}"), next_effort)
}

/// Canonical model identifier for Gentle Shell comparisons (`antigravity-bridge/*` -> `antigravity/*`).
pub fn canonical_model(raw: &str) -> String {
    normalize_bridge_model(raw, None).0
}

fn preset_profile_table() -> [(&'static str, &'static str, &'static str, &'static str, Value); 5] {
    use serde_json::json;
    [
        (
            "gemini-anthropic-mix",
            "antigravity/gemini-4-neon",
            "high",
            "claude-bridge/claude-sonnet-5-5",
            json!({
                "orchestrator": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "gentle-ai-explore": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "gentle-ai-worker": { "model": "claude-bridge/claude-sonnet-5-5", "thinking": "medium" },
                "gentle-ai-verify": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-risk": { "model": "claude-bridge/claude-opus-5-6", "thinking": "medium" },
                "review-resilience": { "model": "antigravity/gemini-4-argon", "thinking": "medium" },
                "review-readability": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "review-reliability": { "model": "claude-bridge/claude-sonnet-5-5", "thinking": "medium" },
                "review-refuter": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-validator": { "model": "claude-bridge/claude-sonnet-5-5", "thinking": "medium" },
                "jd-judge-a": { "model": "antigravity/gemini-4-argon", "thinking": "medium" },
                "jd-fix-agent": { "model": "claude-bridge/claude-sonnet-5-5", "thinking": "medium" },
                "jd-judge-b": { "model": "claude-bridge/claude-opus-5-6", "thinking": "high" }
            }),
        ),
        (
            "gemini-deepseek-mix",
            "antigravity/gemini-4-neon",
            "high",
            "antigravity/gemini-4-hydrogen",
            json!({
                "orchestrator": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "gentle-ai-explore": { "model": "deepseek/deepseek-flash", "thinking": "low" },
                "gentle-ai-worker": { "model": "antigravity/gemini-4-hydrogen", "thinking": "medium" },
                "gentle-ai-verify": { "model": "deepseek/deepseek-flash", "thinking": "max" },
                "review-risk": { "model": "deepseek/deepseek-flash", "thinking": "max" },
                "review-resilience": { "model": "deepseek/deepseek-flash", "thinking": "high" },
                "review-readability": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "review-reliability": { "model": "deepseek/deepseek-flash", "thinking": "high" },
                "review-refuter": { "model": "deepseek/deepseek-flash", "thinking": "max" },
                "review-validator": { "model": "deepseek/deepseek-flash", "thinking": "high" },
                "jd-judge-a": { "model": "deepseek/deepseek-flash", "thinking": "high" },
                "jd-fix-agent": { "model": "antigravity/gemini-4-hydrogen", "thinking": "medium" },
                "jd-judge-b": { "model": "antigravity/gemini-4-neon", "thinking": "high" }
            }),
        ),
        (
            "gemini-openai-mix",
            "antigravity/gemini-4-neon",
            "high",
            "openai-codex/gpt-6.2-sol",
            json!({
                "orchestrator": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "gentle-ai-explore": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "gentle-ai-worker": { "model": "openai-codex/gpt-6.2-sol", "thinking": "medium" },
                "gentle-ai-verify": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-risk": { "model": "openai-codex/gpt-6.2-astra", "thinking": "medium" },
                "review-resilience": { "model": "antigravity/gemini-4-argon", "thinking": "medium" },
                "review-readability": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "review-reliability": { "model": "openai-codex/gpt-6.2-sol", "thinking": "medium" },
                "review-refuter": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-validator": { "model": "openai-codex/gpt-6.2-sol", "thinking": "medium" },
                "jd-judge-a": { "model": "openai-codex/gpt-6.2-sol", "thinking": "medium" },
                "jd-fix-agent": { "model": "openai-codex/gpt-6.2-sol", "thinking": "medium" },
                "jd-judge-b": { "model": "antigravity/gemini-4-neon", "thinking": "high" }
            }),
        ),
        (
            "gemini-only",
            "antigravity/gemini-4-neon",
            "high",
            "antigravity/gemini-4-hydrogen",
            json!({
                "orchestrator": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "gentle-ai-explore": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "gentle-ai-worker": { "model": "antigravity/gemini-4-hydrogen", "thinking": "medium" },
                "gentle-ai-verify": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-risk": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-resilience": { "model": "antigravity/gemini-4-argon", "thinking": "medium" },
                "review-readability": { "model": "antigravity/gemini-3-8-flash", "thinking": "low" },
                "review-reliability": { "model": "antigravity/gemini-4-hydrogen", "thinking": "high" },
                "review-refuter": { "model": "antigravity/gemini-4-neon", "thinking": "high" },
                "review-validator": { "model": "antigravity/gemini-4-argon", "thinking": "medium" },
                "jd-judge-a": { "model": "antigravity/gemini-4-argon", "thinking": "medium" },
                "jd-fix-agent": { "model": "antigravity/gemini-4-hydrogen", "thinking": "medium" },
                "jd-judge-b": { "model": "antigravity/gemini-4-neon", "thinking": "high" }
            }),
        ),
        (
            "opencode-go-deepseek-flash",
            "opencode-go/deepseek-v4.1-flash",
            "high",
            "opencode-go/deepseek-v4.1-flash",
            json!({
                "orchestrator": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "gentle-ai-explore": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "low" },
                "gentle-ai-worker": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "gentle-ai-verify": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "max" },
                "review-risk": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "max" },
                "review-resilience": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "review-readability": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "low" },
                "review-reliability": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "review-refuter": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "max" },
                "review-validator": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "jd-judge-a": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "jd-fix-agent": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "high" },
                "jd-judge-b": { "model": "opencode-go/deepseek-v4.1-flash", "thinking": "max" }
            }),
        ),
    ]
}

/// Built-in profiles aligned with Gentle Shell (`gemini-anthropic-mix`, `gemini-openai-mix`,
/// `gemini-deepseek-mix`, `gemini-only`, `opencode-go-deepseek-flash`).
pub fn preset_profiles() -> Vec<ProfileInfo> {
    preset_profile_table()
        .into_iter()
        .map(|(name, orch, thinking, worker, _)| ProfileInfo {
            name: name.into(),
            orchestrator_model: Some(orch.into()),
            orchestrator_thinking: Some(thinking.into()),
            worker_model: Some(worker.into()),
            active: false,
        })
        .collect()
}

fn preset_entry(name: &str) -> Option<Value> {
    preset_profile_table().into_iter().find(|(n, ..)| *n == name).map(|(.., v)| v)
}

/// Saved Gentle Shell profiles merged with AETHER's built-in Gemini profiles (`profiles.json` wins on same name).
pub fn list_with_presets(env: &dyn Fn(&str) -> Option<String>) -> Vec<ProfileInfo> {
    let mut out = list(env);
    for preset in preset_profiles() {
        if !out.iter().any(|p| p.name == preset.name) {
            out.push(preset);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Every model the profile entry `entry` gives a role (orchestrator, worker, explorer, verifier, reviewers, judges), the
/// orchestrator's first and each once. A role without a model adds nothing.
fn entry_models(entry: &Value) -> Vec<String> {
    let Some(roles) = entry.as_object() else { return Vec::new() };
    let model = |role: &Value| role.get("model").and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned);
    let orchestrator = roles.get("orchestrator").and_then(model);
    let others = roles.iter().filter(|(role, _)| role.as_str() != "orchestrator").filter_map(|(_, role)| model(role));
    let mut out: Vec<String> = Vec::new();
    for m in orchestrator.into_iter().chain(others) {
        if !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

/// The models each saved or built-in profile gives its roles, by profile name and sorted by it: what says which providers
/// a profile really uses, beyond the orchestrator and the worker `ProfileInfo` carries. `profiles.json` wins on the same
/// name, as in `list_with_presets`; a missing or malformed file leaves the built-in profiles alone.
pub fn role_models(env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, Vec<String>)> {
    let doc = read_document(env);
    let saved = doc.as_ref().and_then(|d| d.get("profiles")).and_then(Value::as_object);
    let mut out: Vec<(String, Vec<String>)> = saved.into_iter().flatten().map(|(name, entry)| (name.clone(), entry_models(entry))).collect();
    for (name, .., entry) in preset_profile_table() {
        if !out.iter().any(|(saved, _)| saved == name) {
            out.push((name.to_owned(), entry_models(&entry)));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// `%LOCALAPPDATA%\gentle-shell\config\gentle-ai\profiles.json`. Where `LOCALAPPDATA` is not set (Linux) the same file under
/// the XDG config folder: `$XDG_CONFIG_HOME/gentle-shell/gentle-ai/profiles.json`, else `~/.config/gentle-shell/gentle-ai/`.
/// Gentle Shell documents no Linux folder in this repository, so that location is an assumption; `aether-profile.ts` reads the
/// same one. A variable that is empty or not an absolute path counts as unset.
fn profiles_path(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match env("LOCALAPPDATA").filter(|s| !s.is_empty()) {
        Some(local) => Some(PathBuf::from(local).join("gentle-shell").join("config").join("gentle-ai").join("profiles.json")),
        None => xdg_profiles_path(env),
    }
}

#[cfg(unix)]
fn xdg_profiles_path(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let rooted = |name: &str| env(name).map(PathBuf::from).filter(|p| p.has_root());
    let config = rooted("XDG_CONFIG_HOME").or_else(|| rooted("HOME").map(|home| home.join(".config")))?;
    Some(config.join("gentle-shell").join("gentle-ai").join("profiles.json"))
}

/// Windows has no fallback: without `LOCALAPPDATA` there is no Gentle Shell folder to read.
#[cfg(windows)]
fn xdg_profiles_path(_env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    None
}

/// The parsed file, or `None` when it is missing, too big or not JSON.
fn read_document(env: &dyn Fn(&str) -> Option<String>) -> Option<Value> {
    let path = profiles_path(env)?;
    std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() <= MAX_FILE_BYTES)?;
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn text(entry: &Value, key: &str, field: &str) -> Option<String> {
    entry.get(key)?.get(field)?.as_str().map(str::to_string)
}

/// Every saved profile, sorted by name. A missing or malformed file is an empty list; an entry without an orchestrator is kept
/// with no model so it can still be shown.
pub fn list(env: &dyn Fn(&str) -> Option<String>) -> Vec<ProfileInfo> {
    let Some(doc) = read_document(env) else { return Vec::new() };
    let active = doc.get("active").and_then(Value::as_str);
    let Some(profiles) = doc.get("profiles").and_then(Value::as_object) else { return Vec::new() };
    let mut out: Vec<ProfileInfo> = profiles
        .iter()
        .map(|(name, entry)| ProfileInfo {
            name: name.clone(),
            orchestrator_model: text(entry, "orchestrator", "model"),
            orchestrator_thinking: text(entry, "orchestrator", "thinking"),
            worker_model: text(entry, WORKER_KEY, "model"),
            active: active == Some(name.as_str()),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The orchestrator model and thinking level of profile `name`. An unsafe name is `bad_launch`; a name that is not saved, or a
/// profile with no orchestrator model, is `unknown_profile`.
pub fn orchestrator(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Result<(String, Option<String>), TermError> {
    let name = validate_name(canonical_name(name))?;
    let routed = routing(env, name)?;
    let orch = routed.get("orchestrator").and_then(Value::as_object).ok_or_else(TermError::unknown_profile)?;
    let model = orch.get("model").and_then(Value::as_str).map(str::to_owned).ok_or_else(TermError::unknown_profile)?;
    let thinking = orch.get("thinking").or_else(|| orch.get("effort")).and_then(Value::as_str).map(str::to_owned);
    Ok((model, thinking))
}

/// Validated, normalized whole-session routing; keep in sync with aether-profile.ts.
/// Unknown fields are dropped, never interpreted as instructions.
pub fn routing(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Result<Value, TermError> {
    let name = validate_name(canonical_name(name))?;
    let profile = read_document(env)
        .and_then(|doc| doc.get("profiles").and_then(|p| p.get(name)).cloned())
        .or_else(|| preset_entry(name))
        .ok_or_else(TermError::unknown_profile)?;
    let bad = TermError::bad_launch;
    let routes = profile.as_object().filter(|p| !p.is_empty()).ok_or_else(bad)?;
    let identifier = |s: &str, model: bool| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()
        || "._:@/+%-".contains(c) || (model && c == '~'));
    let mut out = serde_json::Map::new();
    for (role, value) in routes {
        if !identifier(role, false) { return Err(bad()); }
        let mut route = serde_json::Map::new();
        if let Some(model) = value.as_str() {
            if !identifier(model.trim(), true) { return Err(bad()); }
            let (norm_model, norm_thinking) = normalize_bridge_model(model.trim(), None);
            route.insert("model".into(), Value::String(norm_model));
            if let Some(thinking) = norm_thinking {
                route.insert("thinking".into(), Value::String(thinking));
            }
        } else {
            let fields = value.as_object().ok_or_else(bad)?;
            for key in ["model", "thinking", "effort", "tier"] {
                if let Some(value) = fields.get(key) {
                    let text = value.as_str().ok_or_else(bad)?;
                    let valid = match key {
                        "model" => identifier(text.trim(), true),
                        "tier" => matches!(text, "standard" | "fast"),
                        _ => matches!(text, "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"),
                    };
                    if !valid { return Err(bad()); }
                    route.insert(key.into(), Value::String(if key == "model" { text.trim() } else { text }.into()));
                }
            }
            if let Some(raw_model) = route.get("model").and_then(Value::as_str).map(str::to_owned) {
                let explicit_thinking = route.get("thinking").or_else(|| route.get("effort")).and_then(Value::as_str).map(str::to_owned);
                let (norm_model, norm_thinking) = normalize_bridge_model(&raw_model, explicit_thinking.as_deref());
                route.insert("model".into(), Value::String(norm_model));
                if !route.contains_key("thinking") && !route.contains_key("effort") {
                    if let Some(thinking) = norm_thinking {
                        route.insert("thinking".into(), Value::String(thinking));
                    }
                }
            }
            if route.is_empty() { return Err(bad()); }
        }
        out.insert(role.clone(), Value::Object(route));
    }
    Ok(Value::Object(out))
}

/// One short Spanish line per profile, for the chat.
pub fn profile_listing(env: &dyn Fn(&str) -> Option<String>) -> String {
    let profiles = list(env);
    if profiles.is_empty() {
        return "No hay perfiles de Gentle Shell guardados".to_string();
    }
    let lines: Vec<String> = profiles
        .iter()
        .map(|p| {
            let mut line = format!("{}: orquestador {}", p.name, p.orchestrator_model.as_deref().unwrap_or("sin modelo"));
            if let Some(thinking) = &p.orchestrator_thinking {
                line.push_str(&format!(" ({thinking})"));
            }
            if let Some(worker) = &p.worker_model {
                line.push_str(&format!(", workers {worker}"));
            }
            if p.active {
                line.push_str(" (activo)");
            }
            line
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::path::Path;

    fn with_profiles(contents: Option<&str>) -> (PathBuf, impl Fn(&str) -> Option<String>) {
        let dir = std::env::temp_dir().join(format!("radar-term-profiles-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(contents) = contents {
            let cfg = dir.join("gentle-shell").join("config").join("gentle-ai");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("profiles.json"), contents).unwrap();
        }
        let local = dir.to_string_lossy().to_string();
        (dir, move |k: &str| (k == "LOCALAPPDATA").then(|| local.clone()))
    }

    #[test]
    fn invalid_worker_routing_and_reserved_names_are_refused_before_launch() {
        let (dir, env) = with_profiles(Some(r#"{"profiles":{"codex-only":{"orchestrator":{"model":"openai-codex/sol"},"gentle-ai-worker":{"model":"wrong model"}}}}"#));
        assert_eq!(orchestrator(&env, "codex-only").unwrap_err().code, "bad_launch");
        for name in ["__proto__", "constructor", "prototype", &"a".repeat(65)] {
            assert_eq!(validate_name(name).unwrap_err().code, "bad_launch");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    const SAMPLE: &str = r#"{"kind":"gentle-pi.agent_model_profiles","version":1,"active":"work","profiles":{
        "work":{"orchestrator":{"model":"claude-bridge/claude-opus-5-5","thinking":"medium"},"gentle-ai-worker":{"model":"openai/gpt-6-astra","thinking":"low"}},
        "cheap":{"orchestrator":{"model":"opencode/beam-free"}},
        "empty":{"gentle-ai-worker":{"model":"x/y"}}}}"#;

    #[test]
    fn every_role_of_a_profile_says_its_model_the_orchestrator_first_and_the_saved_file_wins_over_a_built_in_one() {
        let (dir, env) = with_profiles(Some(r#"{"profiles":{
            "mixed":{"gentle-ai-explore":{"model":"deepseek/deepseek-flash","thinking":"low"},"review-risk":{"model":"deepseek/deepseek-flash"},
                "orchestrator":{"model":"claude-bridge/claude-opus-5-5"},"gentle-ai-worker":{"model":" openai-codex/gpt-6.1-terra "},"notes":"text","jd-judge-a":{"thinking":"high"}},
            "bare":{},
            "gemini-only":{"orchestrator":{"model":"deepseek/deepseek-v4-pro"}}}}"#));
        let got = role_models(&env);
        let of = |name: &str| got.iter().find(|(n, _)| n == name).map(|(_, models)| models.clone()).unwrap_or_else(|| panic!("{name} missing"));
        assert_eq!(of("mixed"), ["claude-bridge/claude-opus-5-5", "deepseek/deepseek-flash", "openai-codex/gpt-6.1-terra"], "each model once, the orchestrator's first");
        assert!(of("bare").is_empty(), "a profile whose roles name no model says none");
        assert_eq!(of("gemini-only"), ["deepseek/deepseek-v4-pro"], "the saved profile, not the built-in one of the same name");
        // A built-in profile that is not saved says the models of every one of its roles.
        assert!(of("gemini-deepseek-mix").contains(&"deepseek/deepseek-flash".to_owned()) && of("gemini-deepseek-mix")[0] == "antigravity/gemini-4-neon");
        let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["bare", "gemini-anthropic-mix", "gemini-deepseek-mix", "gemini-only", "gemini-openai-mix", "mixed", "opencode-go-deepseek-flash"]);
        std::fs::remove_dir_all(&dir).unwrap();
        // Without a file (or with a broken one) only the built-in profiles are known.
        for contents in [None, Some("not json")] {
            let (dir, env) = with_profiles(contents);
            let names: Vec<String> = role_models(&env).into_iter().map(|(n, _)| n).collect();
            assert_eq!(names, ["gemini-anthropic-mix", "gemini-deepseek-mix", "gemini-only", "gemini-openai-mix", "opencode-go-deepseek-flash"]);
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn profiles_are_listed_sorted_with_their_models_and_the_active_one() {
        let (dir, env) = with_profiles(Some(SAMPLE));
        let got = list(&env);
        let names: Vec<&str> = got.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["cheap", "empty", "work"]);
        assert_eq!(got[0], ProfileInfo { name: "cheap".into(), orchestrator_model: Some("opencode/beam-free".into()), orchestrator_thinking: None, worker_model: None, active: false });
        // An entry without an orchestrator is kept, with no model.
        assert_eq!(got[1].orchestrator_model, None);
        assert_eq!(got[1].worker_model.as_deref(), Some("x/y"));
        assert_eq!(got[2], ProfileInfo {
            name: "work".into(),
            orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()),
            orchestrator_thinking: Some("medium".into()),
            worker_model: Some("openai/gpt-6-astra".into()),
            active: true,
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_malformed_or_oversized_file_is_an_empty_list() {
        let (dir, env) = with_profiles(None);
        assert!(list(&env).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        for bad in ["not json", "[]", r#"{"profiles": 3}"#, r#"{"profiles":{"a":7}}"#] {
            let (dir, env) = with_profiles(Some(bad));
            assert!(list(&env).iter().all(|p| p.orchestrator_model.is_none()), "{bad}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
        let big = format!(r#"{{"profiles":{{"a":{{"orchestrator":{{"model":"m","pad":"{}"}}}}}}}}"#, "x".repeat(1024 * 1024));
        let (dir, env) = with_profiles(Some(&big));
        assert!(list(&env).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(list(&|_: &str| None).is_empty());
    }

    #[test]
    fn the_orchestrator_of_a_profile_is_found_by_a_safe_name_only() {
        let (dir, env) = with_profiles(Some(SAMPLE));
        assert_eq!(orchestrator(&env, "work").unwrap(), ("claude-bridge/claude-opus-5-5".to_string(), Some("medium".to_string())));
        assert_eq!(orchestrator(&env, "cheap").unwrap(), ("opencode/beam-free".to_string(), None));
        assert_eq!(orchestrator(&env, "nope").unwrap_err().code, "unknown_profile");
        assert_eq!(orchestrator(&env, "empty").unwrap_err().code, "unknown_profile");
        for bad in ["", "-x", ".x", "a b", "a/b", "a\\b", &"a".repeat(129)] {
            assert_eq!(orchestrator(&env, bad).unwrap_err().code, "bad_launch", "{bad:?}");
        }
        assert!(validate_name(&"a".repeat(64)).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_listing_is_one_spanish_line_per_profile() {
        let (dir, env) = with_profiles(Some(SAMPLE));
        assert_eq!(
            profile_listing(&env),
            "cheap: orquestador opencode/beam-free\nempty: orquestador sin modelo, workers x/y\nwork: orquestador claude-bridge/claude-opus-5-5 (medium), workers openai/gpt-6-astra (activo)"
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(profile_listing(&|_: &str| None), "No hay perfiles de Gentle Shell guardados");
    }

    #[cfg(unix)]
    fn unix_env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| vars.iter().find(|(name, _)| name == k).map(|(_, v)| v.clone())
    }

    #[cfg(unix)]
    #[test]
    fn without_localappdata_the_profiles_are_read_from_the_xdg_config_folder_of_gentle_shell() {
        // The folder is an assumption (Gentle Shell documents none on Linux): `$XDG_CONFIG_HOME/gentle-shell`, else `~/.config/gentle-shell`.
        assert_eq!(profiles_path(&unix_env(&[("HOME", "/home/ana")])).unwrap(), Path::new("/home/ana/.config/gentle-shell/gentle-ai/profiles.json"));
        assert_eq!(profiles_path(&unix_env(&[("HOME", "/home/ana"), ("XDG_CONFIG_HOME", "/etc-ana")])).unwrap(), Path::new("/etc-ana/gentle-shell/gentle-ai/profiles.json"));
        for bad in ["", "relative/config"] {
            assert_eq!(profiles_path(&unix_env(&[("HOME", "/home/ana"), ("XDG_CONFIG_HOME", bad), ("LOCALAPPDATA", "")])).unwrap(), Path::new("/home/ana/.config/gentle-shell/gentle-ai/profiles.json"), "{bad:?}");
        }
        for env in [unix_env(&[]), unix_env(&[("HOME", "relative")]), unix_env(&[("HOME", "")])] {
            assert_eq!(profiles_path(&env), None);
        }
        // A set LOCALAPPDATA keeps its Windows layout.
        assert_eq!(profiles_path(&unix_env(&[("HOME", "/home/ana"), ("LOCALAPPDATA", "/l")])).unwrap(), Path::new("/l/gentle-shell/config/gentle-ai/profiles.json"));
    }

    #[cfg(unix)]
    #[test]
    fn a_profile_saved_in_the_xdg_config_folder_is_listed_and_routed() {
        let dir = std::env::temp_dir().join(format!("radar-term-profiles-xdg-{}", uuid::Uuid::new_v4()));
        let cfg = dir.join("gentle-shell").join("gentle-ai");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("profiles.json"), r#"{"active":"mine","profiles":{"mine":{"orchestrator":{"model":"openai-codex/sol","thinking":"high"},"gentle-ai-worker":{"model":"openai-codex/terra"}}}}"#).unwrap();
        let config = dir.to_string_lossy().to_string();
        let env = unix_env(&[("HOME", "/nonexistent-home"), ("XDG_CONFIG_HOME", &config)]);
        assert_eq!(orchestrator(&env, "mine").unwrap(), ("openai-codex/sol".to_string(), Some("high".to_string())));
        assert!(list(&env).iter().any(|p| p.name == "mine" && p.active && p.worker_model.as_deref() == Some("openai-codex/terra")));
        assert_eq!(orchestrator(&unix_env(&[("HOME", "/nonexistent-home")]), "mine").unwrap_err().code, "unknown_profile", "another config folder has no such profile");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_never_falls_back_to_a_home_folder() {
        let env = |k: &str| match k { "HOME" => Some("C:\\Users\\ana".to_string()), "XDG_CONFIG_HOME" => Some("C:\\config".to_string()), _ => None };
        assert_eq!(profiles_path(&env), None);
    }

    #[test]
    fn preset_gemini_profiles_and_antigravity_bridge_models_resolve_and_canonicalize() {
        for (alias, canonical, expected_orch, expected_worker) in [
            ("claude+gemini", "gemini-anthropic-mix", "antigravity/gemini-4-neon", "claude-bridge/claude-sonnet-5-5"),
            ("openai+gemini", "gemini-openai-mix", "antigravity/gemini-4-neon", "openai-codex/gpt-6.2-sol"),
            ("deepseek+gemini", "gemini-deepseek-mix", "antigravity/gemini-4-neon", "antigravity/gemini-4-hydrogen"),
            ("solo gemini", "gemini-only", "antigravity/gemini-4-neon", "antigravity/gemini-4-hydrogen"),
            ("solo-gemini", "gemini-only", "antigravity/gemini-4-neon", "antigravity/gemini-4-hydrogen"),
            ("opencode-go", "opencode-go-deepseek-flash", "opencode-go/deepseek-v4.1-flash", "opencode-go/deepseek-v4.1-flash"),
        ] {
            assert_eq!(canonical_name(alias), canonical);
            let (orch, thinking) = orchestrator(&|_: &str| None, alias).unwrap();
            assert_eq!(orch, expected_orch, "{alias}");
            assert!(thinking.is_some(), "{alias}");
            let r = routing(&|_: &str| None, alias).unwrap();
            assert_eq!(r["orchestrator"]["model"].as_str(), Some(expected_orch));
            assert_eq!(r["gentle-ai-worker"]["model"].as_str(), Some(expected_worker));
        }
        let presets = list_with_presets(&|_: &str| None);
        let names: Vec<&str> = presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["gemini-anthropic-mix", "gemini-deepseek-mix", "gemini-only", "gemini-openai-mix", "opencode-go-deepseek-flash"]);
        assert_eq!(
            normalize_bridge_model("antigravity-bridge/gemini-4-neon-high", None),
            ("antigravity/gemini-4-neon".to_string(), Some("high".to_string()))
        );
        assert_eq!(
            normalize_bridge_model("antigravity-bridge/gemini-3.8-flash-low", None),
            ("antigravity/gemini-3-8-flash".to_string(), Some("low".to_string()))
        );
    }
}
