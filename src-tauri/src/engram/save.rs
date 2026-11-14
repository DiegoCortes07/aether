//! Explicit-save transport only; confirmation belongs to the caller, never this module.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFailure { Invalid, Unsupported, Offline, Uncertain }
impl SaveFailure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Invalid => "El resumen de memoria no es válido.",
            Self::Unsupported => "Este cliente no permite guardar memoria.",
            Self::Offline => "Engram no guarda en modo sin conexión.",
            Self::Uncertain => "No se pudo confirmar el guardado; el resultado es incierto. No reintentes automáticamente.",
        }
    }
}

/// Immutable sanitized confirmation snapshot. No sessions, prompts or turn history accepted.
#[derive(Clone, PartialEq, Eq)]
pub struct SaveRequest { project: String, kind: String, title: String, content: String, topic_key: Option<String> }
impl SaveRequest {
    pub fn new(project: &str, kind: &str, title: &str, content: &str, topic_key: Option<&str>) -> Result<Self, SaveFailure> {
        // Reject raw input before allocating sanitized/redacted copies; never truncate a save.
        if project.len() > 400 || !safe_key(project) || !matches!(kind, "decision" | "pattern" | "discovery")
            || title.len() + content.len() + topic_key.map_or(0, str::len) > 40_000 {
            return Err(SaveFailure::Invalid);
        }
        fn field(raw: &str, max: usize, multiline: bool) -> Result<String, SaveFailure> {
            if raw.chars().count() > max { return Err(SaveFailure::Invalid); }
            let mut clean = crate::assistant::redact(&sanitize(raw, max, multiline));
            // Shared redact treats brackets as delimiters and re-wraps its own marker.
            // Normalize only that marker so boundary redaction preserves the approved snapshot.
            while clean.contains("[[redacted]]") { clean = clean.replace("[[redacted]]", "[redacted]"); }
            if clean.trim().is_empty() || clean.chars().count() > max || transcript(&clean) { return Err(SaveFailure::Invalid); }
            Ok(clean)
        }
        let request = Self { project: project.into(), kind: kind.into(), title: field(title, 200, false)?,
            content: field(content, 8000, true)?, topic_key: topic_key.map(|t| field(t, 200, false)).transpose()? };
        if serde_json::to_vec(&request.snapshot()).map_err(|_| SaveFailure::Invalid)?.len() > 40_000 { return Err(SaveFailure::Invalid); }
        Ok(request)
    }
    /// Redacted values to render verbatim for approval; this is not a tool argument parser.
    pub fn snapshot(&self) -> Value {
        let mut value = serde_json::json!({"project":self.project,"type":self.kind,"title":self.title,"content":self.content});
        if let Some(topic) = &self.topic_key { value["topic_key"] = topic.clone().into(); }
        value
    }
}
fn transcript(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("<|im_start|>") || lower.contains("<|start_header_id|>") || lower.contains("[inst]")
        || lower.contains("\"role\"") || lower.contains("'role'")
        || lower.lines().any(|line| {
            // Common Markdown headings, quotes, bullets, emphasis and code labels, not arbitrary prose.
            let line = line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '#' | '>' | '-' | '+' | '*' | '_' | '`'));
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            let line = if digits > 0 && line[digits..].starts_with(['.', ')']) {
                line[digits + 1..].trim_start()
            } else { line };
            let line = line.trim_start_matches(['*', '_', '`']);
            ["user", "assistant", "system", "developer", "human", "tool", "usuario", "asistente", "sistema", "desarrollador", "humano", "herramienta"].iter().any(|role| {
                line.strip_prefix(role).is_some_and(|rest| {
                    let rest = rest.trim_start_matches(['*', '_', '`']).trim_start();
                    rest.is_empty() || rest.starts_with([':', '=', '：'])
                })
            })
        })
}
impl Engram {
    /// Called by the audited Pending user-answer path after approval of this exact snapshot.
    pub fn save_confirmed(&self, request: &SaveRequest) -> Result<u64, SaveFailure> {
        let request = SaveRequest::new(&request.project, &request.kind, &request.title, &request.content, request.topic_key.as_deref())?;
        if self.offline { return Err(SaveFailure::Offline); }
        let session = format!("aether-{}", uuid::Uuid::new_v4());
        let registered = self.post_save("/sessions", &serde_json::json!({"id":session,"project":request.project,
            "ownership_mode":"project_owned","isolated":true}))?;
        if registered.get("id").and_then(Value::as_str) != Some(&session)
            || registered.get("status").and_then(Value::as_str) != Some("created") { return Err(SaveFailure::Uncertain); }
        let mut body = request.snapshot();
        body["session_id"] = session.into();
        body["scope"] = "project".into();
        body["capture_prompt"] = false.into();
        let saved = self.post_save("/observations", &body)?;
        if saved.get("status").and_then(Value::as_str) != Some("saved") { return Err(SaveFailure::Uncertain); }
        saved.get("id").and_then(Value::as_u64).filter(|id| *id > 0).ok_or(SaveFailure::Uncertain)
    }

    // Separate allowlist: does not expand the read primitive. Never retry or expose remote text.
    fn post_save(&self, path: &str, value: &Value) -> Result<Value, SaveFailure> {
        if self.offline { return Err(SaveFailure::Offline); }
        if !loopback(&self.base) || !matches!(path, "/sessions" | "/observations") { return Err(SaveFailure::Invalid); }
        let body = serde_json::to_vec(value).map_err(|_| SaveFailure::Invalid)?;
        if body.len() > 40_000 { return Err(SaveFailure::Invalid); }
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(self.timeout).user_agent("aether-radar").build();
        let response = agent.post(&format!("{}{path}", self.base)).set("Accept", "application/json")
            .set("Content-Type", "application/json").send_bytes(&body).map_err(|_| SaveFailure::Uncertain)?;
        if response.status() != 201 { return Err(SaveFailure::Uncertain); }
        let mut bytes = Vec::new();
        response.into_reader().take(4097).read_to_end(&mut bytes).map_err(|_| SaveFailure::Uncertain)?;
        if bytes.len() > 4096 { return Err(SaveFailure::Uncertain); }
        serde_json::from_slice(&bytes).map_err(|_| SaveFailure::Uncertain)
    }
}
#[cfg(test)]
#[path = "save_tests.rs"]
mod tests;
