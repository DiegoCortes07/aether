//! DeepSeek SSE: frame at blank lines, not at socket reads or individual tokens.
use super::{fail, invalid, parse_usage, Answer, AssistantError, EmptyContent};
use serde_json::Value;
use std::io::{BufRead, BufReader, ErrorKind, Read};

pub(super) fn consume(reader: impl Read, cap: u64, mut emit: impl FnMut(String) -> Result<(), AssistantError>) -> Result<Answer, EmptyContent> {
    // A per-token envelope is much larger than its content (~250 bytes per token). Budget framing separately
    // (64x `cap`), while bounding each line, each assembled event, and the entire completion content to `cap`.
    let mut reader = BufReader::new(reader.take(cap.saturating_mul(64)));
    let mut line = String::new();
    let mut data = String::new();
    let mut response = String::new();
    let mut usage = parse_usage(&Value::Null);
    let mut stopped = false;
    loop {
        line.clear();
        let n = (&mut reader).take(cap.saturating_add(1)).read_line(&mut line).map_err(|err| EmptyContent::Err(match err.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => fail("timeout", "DeepSeek no respondió dentro del límite de tiempo"),
            _ => invalid(),
        }))?;
        if n == 0 {
            if data.trim() == "[DONE]" {
                if !stopped { return Err(EmptyContent::Err(invalid())); }
                if response.trim().is_empty() { return Err(EmptyContent::Empty); }
                return Ok((response.trim().to_owned(), usage.0, usage.1));
            }
            return Err(EmptyContent::Err(invalid()));
        }
        if n as u64 > cap || !line.ends_with('\n') { return Err(EmptyContent::Err(invalid())); }
        let line = line.trim_end_matches(['\n','\r']);
        if !line.is_empty() {
            if let Some(field) = line.strip_prefix("data:") {
                let value = field.strip_prefix(' ').unwrap_or(field);
                if data.len().saturating_add(value.len()).saturating_add(1) as u64 > cap { return Err(EmptyContent::Err(invalid())); }
                data.push_str(value);
                data.push('\n');
            }
            continue; // keep-alive comment or other SSE field
        }
        if data.is_empty() { continue; }
        if data.trim() == "[DONE]" {
            if !stopped { return Err(EmptyContent::Err(invalid())); }
            if response.trim().is_empty() { return Err(EmptyContent::Empty); }
            return Ok((response.trim().to_owned(), usage.0, usage.1));
        }
        let event: Value = serde_json::from_str(&data).map_err(|_| EmptyContent::Err(invalid()))?;
        data.clear();
        if !event["error"].is_null() { return Err(EmptyContent::Err(invalid())); }
        if let Some(u) = event.get("usage").filter(|u| u.is_object()) { usage = parse_usage(u); }
        let choices = event["choices"].as_array().ok_or_else(|| EmptyContent::Err(invalid()))?;
        if choices.is_empty() && event["usage"].is_object() { continue; }
        let [choice] = choices.as_slice() else { return Err(EmptyContent::Err(invalid())); };
        if stopped || choice["index"].as_u64() != Some(0) { return Err(EmptyContent::Err(invalid())); }
        let delta = &choice["delta"];
        let finish = &choice["finish_reason"];
        if matches!(finish.as_str(), Some("tool_calls" | "function_call")) || !delta["function_call"].is_null()
            || (!delta["tool_calls"].is_null() && !delta["tool_calls"].as_array().is_some_and(Vec::is_empty)) {
            return Err(EmptyContent::Err(fail("tool_use", "DeepSeek intentó usar una herramienta nativa; se descartó la respuesta")));
        }
        if !finish.is_null() {
            match finish.as_str() {
                Some("stop") => stopped = true,
                Some("length") => return Err(EmptyContent::Err(fail("truncated", "DeepSeek alcanzó su límite de generación antes de completar la respuesta"))),
                _ => return Err(EmptyContent::Err(invalid())),
            }
        }
        if !delta.is_object() { return Err(EmptyContent::Err(invalid())); }
        if !delta["content"].is_null() {
            let chunk = delta["content"].as_str().ok_or_else(|| EmptyContent::Err(invalid()))?;
            if response.len().saturating_add(chunk.len()) as u64 > cap { return Err(EmptyContent::Err(invalid())); }
            if !chunk.is_empty() { response.push_str(chunk); emit(chunk.to_owned()).map_err(EmptyContent::Err)?; }
        }
    }
}
