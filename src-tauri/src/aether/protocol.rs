//! What the model sends back each step, and what the user can answer to a pending confirmation.
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Reply {
    /// Shown to the user (and spoken, later).
    pub say: String,
    pub calls: Vec<Call>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Call {
    pub tool: String,
    pub args: serde_json::Value,
}

impl Call {
    /// A string argument, trimmed ("" when absent or not a string).
    pub fn text(&self, key: &str) -> String {
        self.args.get(key).and_then(|v| v.as_str()).map(|s| s.trim().to_owned()).unwrap_or_default()
    }
}

/// A reply that is not the JSON we asked for is still something the model wanted to say.
pub fn parse_reply(response: &str) -> Reply {
    let payload = crate::assistant::json_payload(response);
    match serde_json::from_str::<Reply>(payload) {
        Ok(r) if !r.say.trim().is_empty() || !r.calls.is_empty() => r,
        _ => Reply { say: response.trim().to_owned(), calls: vec![] },
    }
}

/// How the user answered a question AETHER asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// The max-permission phrase, typed exactly.
    Phrase,
    /// Anything else: the user moved on.
    Other,
}

/// Decided by Rust from the user's own words, never by the model: the model must not be able to
/// "hear a yes" that the user did not say.
pub fn parse_answer(text: &str) -> Answer {
    if text.trim() == crate::assistant::policy::MAX_PHRASE { return Answer::Phrase; }
    let cleaned: String = text.trim().to_lowercase().chars().filter(|c| !matches!(c, '¡' | '!' | '¿' | '?' | '.' | ',' | ';' | ':')).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    const YES: &[&str] = &["si", "sí", "dale", "ok", "okay", "vale", "hazlo", "hazlo ya", "confirmo", "adelante", "yes", "claro", "procede", "sí hazlo", "si hazlo", "sí por favor", "si por favor", "sí, hazlo"];
    const NO: &[&str] = &["no", "cancela", "cancelar", "olvídalo", "olvidalo", "no lo hagas", "mejor no", "para", "detente", "nada", "cancelalo", "cancélalo"];
    if YES.contains(&cleaned.as_str()) { Answer::Yes } else if NO.contains(&cleaned.as_str()) { Answer::No } else { Answer::Other }
}
