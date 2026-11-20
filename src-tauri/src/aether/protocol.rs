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

    /// A flag argument: true only for a literal JSON `true` (a string, a number or null is not a yes).
    pub fn flag(&self, key: &str) -> bool {
        self.args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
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

/// Completed model answers are retained up to the default provider budget, not the short chat excerpt.
/// Preserve ordinary multiline text without interpreting terminal cursor or editing commands.
pub(super) fn final_answer(text: &str) -> String {
    const NOTICE: &str = "\n[Respuesta recortada: supera el límite del historial de AETHER.]";
    let limit = crate::assistant::Limits::default().output_bytes;
    let mut out = String::with_capacity(text.len().min(limit));
    let mut chars = text.trim().chars();
    while let Some(c) = chars.next() {
        let escape = match c {
            '\x1b' => chars.next(),
            '\u{009b}' => Some('['),
            '\u{009d}' | '\u{0090}' | '\u{0098}' | '\u{009e}' | '\u{009f}' => Some(']'),
            _ => {
                let c = if c == '\t' { ' ' } else { c };
                if c == '\n' || !c.is_control() {
                    if out.len() + c.len_utf8() > limit {
                        let mut end = limit - NOTICE.len();
                        while !out.is_char_boundary(end) { end -= 1; }
                        out.truncate(end);
                        out.truncate(out.trim_end().len());
                        out.push_str(NOTICE);
                        return out;
                    }
                    out.push(c);
                }
                continue;
            }
        };
        match escape {
            Some('[') => { chars.by_ref().find(|c| matches!(c, '\x40'..='\x7e')); }
            Some(']' | 'P' | 'X' | '^' | '_') => {
                let mut esc = false;
                for c in chars.by_ref() {
                    if matches!(c, '\x07' | '\u{009c}') || (esc && c == '\\') { break; }
                    esc = c == '\x1b';
                }
            }
            Some('\x20'..='\x2f') => { chars.by_ref().find(|c| !matches!(c, '\x20'..='\x2f')); }
            _ => {}
        }
    }
    out.trim().to_owned()
}

#[cfg(test)]
#[test]
fn final_answer_keeps_multiline_text_bounded_and_terminal_safe() {
    assert_eq!(final_answer("  \x1b[31mSTART\x1b[0m\r\n  a\tb\x08\u{009d}hidden\u{009c}\x1b]also hidden\x1b\\!\nEND  "),
        "START\n  a b!\nEND");
    let limit = crate::assistant::Limits::default().output_bytes;
    let exact = "é".repeat(limit / 2);
    assert!(final_answer(&exact) == exact);
    let clipped = final_answer(&(exact + "ß"));
    assert!(clipped.len() <= limit);
    assert!(clipped.ends_with("[Respuesta recortada: supera el límite del historial de AETHER.]"));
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SayState {
    /// Leading whitespace or optional ```json fence before the first real token.
    Start,
    /// Scanning `{ ... "say" : "` before the string value begins.
    SeekKey,
    /// Inside the `"say"` JSON string value; emits unescaped text until closing `"`.
    InSay,
    /// Model replied in plain text instead of JSON; passes chunks straight through.
    PlainText,
    /// Finished extracting `"say"` (or saw a non-`"say"` key first); ignores remaining bytes.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Esc {
    Slash,
    Unicode(String),
}

/// Incrementally extracts the user-facing `"say"` text from streamed model chunks, hiding
/// the `{"say":"…","calls":[…]}` JSON envelope while falling back cleanly to plain text.
pub struct SayStreamExtractor {
    state: SayState,
    buf: String,
    esc: Option<Esc>,
}

impl Default for SayStreamExtractor {
    fn default() -> Self { Self::new() }
}

impl SayStreamExtractor {
    pub fn new() -> Self {
        Self { state: SayState::Start, buf: String::new(), esc: None }
    }

    pub fn push(&mut self, chunk: &str, emit: &mut dyn FnMut(&str)) {
        if chunk.is_empty() || self.state == SayState::Done { return; }
        if self.state == SayState::PlainText { emit(chunk); return; }
        self.buf.push_str(chunk);
        loop {
            match self.state {
                SayState::Start => {
                    let trimmed = self.buf.trim_start();
                    if trimmed.is_empty() { return; }
                    if trimmed.starts_with("```") {
                        if let Some(nl) = trimmed.find('\n') {
                            self.buf = trimmed[nl + 1..].to_owned();
                            continue;
                        }
                        if trimmed.len() < 12 { return; } // wait for end of ```json\n fence
                    }
                    if trimmed.starts_with('{') {
                        self.buf = trimmed[1..].to_owned();
                        self.state = SayState::SeekKey;
                    } else {
                        let out = std::mem::take(&mut self.buf);
                        self.state = SayState::PlainText;
                        if !out.trim_start().is_empty() { emit(&out); }
                        return;
                    }
                }
                SayState::SeekKey => {
                    let rest = self.buf.trim_start();
                    if rest.is_empty() { return; }
                    if !rest.starts_with('"') { self.state = SayState::Done; self.buf.clear(); return; }
                    let after_key = &rest[1..];
                    if after_key.len() < 4 { return; } // need at least `say"`
                    if !after_key.starts_with("say\"") {
                        self.state = SayState::Done;
                        self.buf.clear();
                        return;
                    }
                    let after_quote = after_key[4..].trim_start();
                    if after_quote.is_empty() { return; }
                    if !after_quote.starts_with(':') { self.state = SayState::Done; self.buf.clear(); return; }
                    let after_colon = after_quote[1..].trim_start();
                    if after_colon.is_empty() { return; }
                    if !after_colon.starts_with('"') { self.state = SayState::Done; self.buf.clear(); return; }
                    self.buf = after_colon[1..].to_owned();
                    self.state = SayState::InSay;
                }
                SayState::InSay => {
                    let src = std::mem::take(&mut self.buf);
                    let mut out = String::with_capacity(src.len());
                    let mut chars = src.char_indices();
                    while let Some((i, ch)) = chars.next() {
                        if let Some(esc) = self.esc.take() {
                            match esc {
                                Esc::Slash => match ch {
                                    '"' => out.push('"'),
                                    '\\' => out.push('\\'),
                                    '/' => out.push('/'),
                                    'n' => out.push('\n'),
                                    'r' => out.push('\r'),
                                    't' => out.push('\t'),
                                    'b' => out.push('\u{0008}'),
                                    'f' => out.push('\u{000C}'),
                                    'u' => { self.esc = Some(Esc::Unicode(String::with_capacity(4))); }
                                    other => out.push(other),
                                },
                                Esc::Unicode(mut hex) => {
                                    hex.push(ch);
                                    if hex.len() == 4 {
                                        if let Ok(code) = u16::from_str_radix(&hex, 16) {
                                            if let Some(decoded) = char::from_u32(code as u32) {
                                                out.push(decoded);
                                            }
                                        }
                                    } else {
                                        self.esc = Some(Esc::Unicode(hex));
                                    }
                                }
                            }
                            continue;
                        }
                        match ch {
                            '\\' => self.esc = Some(Esc::Slash),
                            '"' => {
                                self.state = SayState::Done;
                                let _ = i;
                                break;
                            }
                            other => out.push(other),
                        }
                    }
                    if !out.is_empty() { emit(&out); }
                    return;
                }
                SayState::PlainText | SayState::Done => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(chunks: &[&str]) -> String {
        let mut ex = SayStreamExtractor::new();
        let mut out = String::new();
        for c in chunks { ex.push(c, &mut |d| out.push_str(d)); }
        out
    }

    #[test]
    fn streams_json_say_across_chunk_and_escape_boundaries_without_leaking_calls() {
        let chunks = ["```json\n", "{\"sa", "y\": \"Ho", "la\\nmundo\\u0021 \\\"ok\\\"\"", ", \"calls\":[{\"tool\":\"x\"}]}"];
        assert_eq!(collect(&chunks), "Hola\nmundo! \"ok\"");
    }

    #[test]
    fn streams_plain_text_when_model_skips_json_envelope() {
        assert_eq!(collect(&["  Hola ", "mundo"]), "  Hola mundo");
    }

    #[test]
    fn ignores_stream_when_calls_comes_before_say() {
        assert_eq!(collect(&["{\"calls\":[],\"say\":\"hola\"}"]), "");
    }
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
