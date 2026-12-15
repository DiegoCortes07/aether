//! Messages SSE framing and per-turn state. Require a clean message_stop and HTTP body EOF.
use super::{fail, io_error, AssistantError, Usage};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};

type Result<T> = std::result::Result<T, AssistantError>;
fn invalid() -> AssistantError { fail("invalid") }

#[derive(Default)]
struct Message {
    started: bool,
    closing: bool,
    ended: bool,
    terminal: bool,
    open: bool,
    /// The open block is not text (thinking, which Claude 5.x does by default): read past, never part of the reply.
    silent: bool,
    blocks: u64,
    text: String,
    uncached: Option<u64>,
    usage: Usage,
}

impl Message {
    fn update_usage(&mut self, usage: &Value) -> Result<()> {
        if usage.is_null() { return Ok(()); }
        let fields = usage.as_object().ok_or_else(invalid)?;
        for (name, target) in [
            ("input_tokens", &mut self.uncached), ("output_tokens", &mut self.usage.output),
            ("cache_read_input_tokens", &mut self.usage.cache_read),
            ("cache_creation_input_tokens", &mut self.usage.cache_write),
        ] {
            if let Some(value) = fields.get(name).filter(|v| !v.is_null()) {
                *target = Some(value.as_u64().ok_or_else(invalid)?);
            }
        }
        Ok(())
    }

    fn append(&mut self, text: &Value, cap: usize, emit: &mut impl FnMut(&str) -> Result<()>) -> Result<()> {
        let text = text.as_str().ok_or_else(invalid)?;
        if text.len() > cap.saturating_sub(self.text.len()) { return Err(fail("oversize")); }
        if !text.is_empty() { self.text.push_str(text); emit(text)?; }
        Ok(())
    }

    fn accept(&mut self, v: &Value, kind: &str, cap: usize, emit: &mut impl FnMut(&str) -> Result<()>) -> Result<()> {
        let block = &v["content_block"];
        let delta = &v["delta"];
        let reason = &delta["stop_reason"];
        let native = |b: &Value| matches!(b["type"].as_str(), Some("tool_use" | "server_tool_use" | "tool_result"));
        if native(block) || v["message"]["content"].as_array().is_some_and(|a| a.iter().any(native))
            || delta["type"].as_str() == Some("input_json_delta") || reason.as_str() == Some("tool_use")
        { return Err(fail("tool_use")); }
        if self.terminal { return Err(invalid()); }
        let index = v["index"].as_u64() == Some(self.blocks);
        match kind {
            "error" if self.text.is_empty() && crate::assistant::overflow::is_error(&v["error"]) => return Err(crate::assistant::overflow::error()),
            "error" => return Err(fail(match v["error"]["type"].as_str() {
                Some("authentication_error" | "permission_error") => "unauthorized",
                Some("rate_limit_error") => "rate_limited",
                Some("api_error" | "overloaded_error") => "server",
                _ => "invalid",
            })),
            "ping" => {},
            "message_start" if !self.started => {
                let msg = &v["message"];
                if msg["type"].as_str() != Some("message") || msg["role"].as_str() != Some("assistant")
                    || !msg["content"].as_array().is_some_and(Vec::is_empty) || !msg["stop_reason"].is_null()
                { return Err(invalid()); }
                self.update_usage(&msg["usage"])?;
                self.started = true;
            }
            "content_block_start" if self.started && !self.closing && !self.open && index && block["type"].is_string() => {
                self.open = true;
                // Native tool blocks were refused above; what is left that is not text is the model's reasoning.
                self.silent = block["type"].as_str() != Some("text");
                if !self.silent { self.append(&block["text"], cap, emit)?; }
            }
            "content_block_delta" if self.open && index && self.silent && delta["type"].is_string() => {},
            "content_block_delta" if self.open && index && delta["type"].as_str() == Some("text_delta") => {
                self.append(&delta["text"], cap, emit)?;
            }
            "content_block_stop" if self.open && index => {
                self.open = false;
                self.blocks += 1;
            }
            "message_delta" if self.started && !self.open && self.blocks > 0 && delta.is_object() => {
                self.closing = true;
                match reason.as_str() {
                    Some("end_turn") => self.ended = true,
                    Some("max_tokens" | "model_context_window_exceeded") => return Err(fail("truncated")),
                    None if reason.is_null() => {},
                    _ => return Err(invalid()),
                }
                self.update_usage(&v["usage"])?;
            }
            "message_stop" if self.ended && !self.text.trim().is_empty() => self.terminal = true,
            _ => return Err(invalid()),
        }
        Ok(())
    }
}

pub(super) fn consume(reader: impl Read, cap: usize, check: impl Fn() -> Result<()>, mut emit: impl FnMut(&str) -> Result<()>) -> Result<(String, Usage)> {
    // Separate wire budget: tiny decoded chunks can carry comparatively large JSON envelopes.
    let frame_cap = cap.saturating_mul(6).saturating_add(1024).max(4096);
    let mut remaining = cap.saturating_mul(128).max(65536);
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let mut data = String::new();
    let mut event = String::new();
    let mut message = Message::default();
    loop {
        check()?;
        line.clear();
        let allowance = remaining.min(frame_cap);
        let n = (&mut reader).take((allowance as u64).saturating_add(1)).read_until(b'\n', &mut line).map_err(io_error)?;
        if n > allowance { return Err(fail("oversize")); }
        if n == 0 {
            check()?;
            if !message.terminal || !data.is_empty() || !event.is_empty() { return Err(fail("truncated")); }
            let mut usage = message.usage;
            usage.cache_miss = message.uncached.zip(usage.cache_write).and_then(|(a, b)| a.checked_add(b));
            usage.input = usage.cache_miss.zip(usage.cache_read).and_then(|(a, b)| a.checked_add(b));
            return Ok((message.text, usage));
        }
        if !line.ends_with(b"\n") { return Err(fail("truncated")); }
        remaining -= n;
        let line = &line[..n - 1];
        let line = std::str::from_utf8(line.strip_suffix(b"\r").unwrap_or(line)).map_err(|_| invalid())?;
        if line.is_empty() {
            if !data.is_empty() {
                let value: Value = serde_json::from_str(&data).map_err(|_| invalid())?;
                let kind = value["type"].as_str().ok_or_else(invalid)?;
                if !event.is_empty() && event != kind { return Err(invalid()); }
                message.accept(&value, kind, cap, &mut emit)?;
                data.clear();
            } else if !event.is_empty() { return Err(invalid()); }
            event.clear();
        } else if !line.starts_with(':') {
            let (name, field) = line.split_once(':').unwrap_or((line, ""));
            let field = field.strip_prefix(' ').unwrap_or(field);
            match name {
                "data" => {
                    if data.len().saturating_add(field.len()).saturating_add(1) > frame_cap { return Err(fail("oversize")); }
                    data.push_str(field);
                    data.push('\n');
                }
                "event" => { event.clear(); event.push_str(field); }
                _ => {},
            }
        }
    }
}
