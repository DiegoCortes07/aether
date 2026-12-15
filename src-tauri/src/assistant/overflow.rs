//! Recognize input rejection, not output truncation or quota. Never echo a diagnostic:
//! provider messages can contain request bytes. Only error frames enter this module.
use super::AssistantError;
use serde_json::Value;

pub(crate) fn error() -> AssistantError {
    AssistantError::new("context_overflow", "El contexto supera la ventana del modelo; reduce el mensaje o elige un modelo con más contexto")
}

pub(crate) fn is_message(raw: &str) -> bool {
    let s = raw.trim().chars().take(512).collect::<String>().to_ascii_lowercase();
    let s = s.strip_prefix("api error: ").unwrap_or(&s);
    s == "prompt is too long" || s.starts_with("prompt is too long:")
        || s.starts_with("your input exceeds the context window of this model")
        || s.starts_with("this model's maximum context length is ") && s.contains(" tokens")
        || s.starts_with("the input token count ") && s.contains("exceeds the maximum number of tokens allowed")
}

pub(crate) fn is_error(value: &Value) -> bool {
    ["type", "code", "name"].iter().any(|k| matches!(value[*k].as_str(),
        Some("context_length_exceeded" | "context_window_exceeded" | "ContextOverflowError")))
        || value["message"].as_str().is_some_and(is_message)
        || value["data"]["message"].as_str().is_some_and(is_message)
}

/// Read a bounded error object only from an HTTP 400, never retain the body.
pub(crate) fn bad_request(response: ureq::Response) -> Value {
    use std::io::Read;
    let mut body = String::new();
    let _ = response.into_reader().take(16 * 1024).read_to_string(&mut body);
    serde_json::from_str::<Value>(&body).map(|v| v["error"].clone()).unwrap_or(Value::Null)
}
