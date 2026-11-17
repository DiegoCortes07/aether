//! Read-only view of Gentle Shell's saved model profiles
//! (`%LOCALAPPDATA%\gentle-shell\config\gentle-ai\profiles.json`). AETHER never writes that file: a launch only borrows the
//! orchestrator flags and a normalized whole-profile snapshot for the per-launch session binding.

use super::protocol::TermError;
use serde_json::Value;
use std::path::PathBuf;

/// A bigger file is not a profiles file; it is ignored instead of read.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const NAME_MAX: usize = 64;
/// The profile entry that holds the model Gentle Shell gives its workers.
const WORKER_KEY: &str = "gentle-ai-worker";

#[derive(Debug, Clone, PartialEq, Eq)]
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

fn profiles_path(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let local = env("LOCALAPPDATA").filter(|s| !s.is_empty())?;
    Some(PathBuf::from(local).join("gentle-shell").join("config").join("gentle-ai").join("profiles.json"))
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
    let name = validate_name(name)?;
    routing(env, name)?;
    let profile = list(env).into_iter().find(|p| p.name == name).ok_or_else(TermError::unknown_profile)?;
    let model = profile.orchestrator_model.ok_or_else(TermError::unknown_profile)?;
    Ok((model, profile.orchestrator_thinking))
}

/// Validated, normalized whole-session routing; keep in sync with aether-profile.ts.
/// Unknown fields are dropped, never interpreted as instructions.
pub fn routing(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Result<Value, TermError> {
    validate_name(name)?;
    let doc = read_document(env).ok_or_else(TermError::unknown_profile)?;
    let profile = doc.get("profiles").and_then(|p| p.get(name)).ok_or_else(TermError::unknown_profile)?;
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
            route.insert("model".into(), Value::String(model.trim().into()));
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
}
