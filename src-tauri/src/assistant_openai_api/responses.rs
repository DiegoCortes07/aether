//! Stateless, native-tool turns over OpenAI's Responses API.
use serde_json::{json, Value};

#[cfg(test)]
#[path = "responses/tests.rs"]
mod tests;

pub(crate) fn endpoint(chat_url: &str) -> String {
    chat_url.strip_suffix("/chat/completions")
        .map_or_else(|| chat_url.to_owned(), |base| format!("{base}/responses"))
}

pub(crate) fn body(model: &str, effort: Option<&str>, system: &str, tools: &[Value], messages: &[Value]) -> Value {
    let mut input = Vec::new();
    for message in messages {
        match message["role"].as_str() {
            Some("tool") => {
                let call_id = message["tool_call_id"].as_str().unwrap_or_default();
                input.push(json!({"type":"function_call_output","call_id":call_id,"output":message["content"]}));
            }
            Some("assistant") if message["output"].is_array() => {
                input.extend(message["output"].as_array().into_iter().flatten().cloned());
            }
            Some(role @ ("user" | "assistant")) => {
                if role == "assistant" && (message["content"].is_null() || message["content"].as_str().is_some_and(str::is_empty)) { continue; }
                let content = responses_content(role, &message["content"]);
                if role == "assistant" && content.as_array().is_some_and(Vec::is_empty) { continue; }
                input.push(json!({"role":role,"content":content}));
            }
            _ => {}
        }
    }
    let tools: Vec<Value> = tools.iter().map(|tool| json!({
        "type":"function",
        "name":tool["function"]["name"],
        "description":tool["function"]["description"],
        "parameters":tool["function"]["parameters"],
        // Aether schemas intentionally keep some fields optional; strict mode would reject these.
        "strict":false,
    })).collect();
    let mut request = json!({
        "model":model,
        "instructions":system,
        "input":input,
        "stream":true,
        "store":false,
        "include":["reasoning.encrypted_content"],
        "max_output_tokens":super::MAX_COMPLETION_TOKENS,
    });
    if !tools.is_empty() {
        request["tools"] = Value::Array(tools);
        request["tool_choice"] = json!("auto");
    }
    if let Some(effort) = effort { request["reasoning"] = json!({"effort":effort}); }
    request
}

fn responses_content(role: &str, content: &Value) -> Value {
    let Some(parts) = content.as_array() else { return content.clone() };
    if role == "assistant" {
        return Value::Array(parts.iter().filter_map(|part| match part["type"].as_str() {
            Some("text" | "output_text") => {
                let text = part.get("text").and_then(Value::as_str)?;
                Some(json!({"type": "output_text", "text": text}))
            }
            _ => None,
        }).collect());
    }
    Value::Array(parts.iter().filter_map(|part| match part["type"].as_str() {
        Some("text") => Some(json!({"type":"input_text","text":part["text"]})),
        Some("image_url") => part["image_url"]["url"].as_str().map(|url| json!({"type":"input_image","image_url":url})),
        _ => None,
    }).collect())
}
