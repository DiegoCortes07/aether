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

/// DeepSeek's native tool-call markup (odd/tasks/aether-staff-dsml-tui-selection.md S6). It is never something to show,
/// wherever it appears.
const DSML_MARKERS: &[&str] = &["<｜DSML｜", "<｜｜DSML｜｜", "<|DSML|"];
/// Generic tool-call tags: a leak outside a clean envelope; a valid answer may still talk about them.
const TOOL_TAGS: &[&str] = &["<tool_call>", "<function_calls>"];

/// The model answered with a native tool call printed as text instead of the `{"say","calls"}` envelope: DSML markup
/// anywhere, a tool tag outside a clean envelope, or a broken JSON object that starts with tool arguments. Prose without
/// any of these is still an answer (`parse_reply` keeps it).
pub fn leaked_native_tools(response: &str) -> bool {
    if DSML_MARKERS.iter().any(|m| response.contains(m)) { return true; }
    let payload = crate::assistant::json_payload(response);
    let envelope = serde_json::from_str::<Reply>(payload).is_ok_and(|r| !r.say.trim().is_empty() || !r.calls.is_empty());
    if envelope {
        let outside = response.replacen(payload, "", 1);
        return TOOL_TAGS.iter().any(|m| outside.contains(m));
    }
    if TOOL_TAGS.iter().any(|m| response.contains(m)) { return true; }
    first_key(response).is_some_and(|key| key != "say" && key != "calls")
}

/// The first key of a reply that is a JSON object (after an optional ```json fence), if it is one.
fn first_key(response: &str) -> Option<&str> {
    let t = response.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let rest = t.trim_start().strip_prefix('{')?.trim_start().strip_prefix('"')?;
    rest.find('"').map(|end| &rest[..end])
}

/// Where the first marker starts in `text`, if one does.
fn marker_at(text: &str, markers: &[&str]) -> Option<usize> {
    markers.iter().filter_map(|m| text.find(m)).min()
}

/// Where a tail of `text` that could still grow into a marker starts (`text.len()` when none could).
fn open_marker(text: &str, markers: &[&str]) -> usize {
    text.match_indices('<')
        .map(|(i, _)| i)
        .find(|&i| markers.iter().any(|m| m.len() > text.len() - i && m.starts_with(&text[i..])))
        .unwrap_or(text.len())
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
    /// Text held back because it could still become native tool-call markup in the next chunk.
    tail: String,
}

/// The markers a stream must never show: DSML always, the generic tool tags too when the model skipped the envelope.
fn stream_markers(plain: bool) -> Vec<&'static str> {
    let tags: &[&str] = if plain { TOOL_TAGS } else { &[] };
    DSML_MARKERS.iter().chain(tags).copied().collect()
}

impl Default for SayStreamExtractor {
    fn default() -> Self { Self::new() }
}

impl SayStreamExtractor {
    pub fn new() -> Self {
        Self { state: SayState::Start, buf: String::new(), esc: None, tail: String::new() }
    }

    /// Emits `text` unless it carries native tool-call markup (odd/tasks/aether-staff-dsml-tui-selection.md S7). A tail
    /// that could still grow into a marker waits for the next chunk; once a marker shows, only the text before it is
    /// emitted and the rest of the stream is dropped.
    fn guard(&mut self, text: &str, plain: bool, emit: &mut dyn FnMut(&str)) {
        let markers = stream_markers(plain);
        let mut pending = std::mem::take(&mut self.tail);
        pending.push_str(text);
        if let Some(at) = marker_at(&pending, &markers) {
            if at > 0 { emit(&pending[..at]); }
            self.state = SayState::Done;
            return;
        }
        let open = open_marker(&pending, &markers);
        if open > 0 { emit(&pending[..open]); }
        self.tail = pending[open..].to_owned();
    }

    pub fn push(&mut self, chunk: &str, emit: &mut dyn FnMut(&str)) {
        if chunk.is_empty() || self.state == SayState::Done { return; }
        if self.state == SayState::PlainText { self.guard(chunk, true, emit); return; }
        self.buf.push_str(chunk);
        loop {
            match self.state {
                SayState::Start => {
                    let trimmed = self.buf.trim_start();
                    if trimmed.is_empty() { return; }
                    // A chunk boundary can split the opening fence. Don't commit to plain text yet.
                    if matches!(trimmed, "`" | "``") { return; }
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
                        self.guard(&out, true, emit);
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
                    self.guard(&out, false, emit);
                    // The say string closed: what was held back can no longer become markup.
                    if self.state == SayState::Done && !self.tail.is_empty() { emit(&std::mem::take(&mut self.tail)); }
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
    fn split_opening_json_fence_keeps_calls_out_of_the_draft() {
        let envelope = r#"{"say":"Hola","calls":[{"tool":"example","args":{"note":"not for draft"}}]}"#;
        for (first, rest) in [("`", "``"), ("``", "`")] {
            let tail = format!("{rest}json\n{envelope}\n```");
            assert_eq!(parse_reply(&format!("{first}{tail}")).say, "Hola");
            assert_eq!(collect(&[first, &tail]), "Hola");
        }
        assert_eq!(collect(&["`", "literal`"]), "`literal`");
    }

    #[test]
    fn streams_plain_text_when_model_skips_json_envelope() {
        assert_eq!(collect(&["  Hola ", "mundo"]), "  Hola mundo");
    }

    #[test]
    fn ignores_stream_when_calls_comes_before_say() {
        assert_eq!(collect(&["{\"calls\":[],\"say\":\"hola\"}"]), "");
    }

    // odd/tasks/aether-staff-dsml-tui-selection.md S6, S7: DeepSeek's native tool calls printed as text.
    #[test]
    fn native_tool_markup_is_a_leak() {
        for leak in [
            "<｜DSML｜function_calls>\n<｜DSML｜invoke name=\"git\">",
            r#"{"folder":"C:/repo","fetch":false}} <｜｜DSML｜｜ invoke name="git","args":{"args":["log"]}}"#,
            "<|DSML|invoke name=\"git_status\">",
            r#"{"say":"Reviso el repositorio.","calls":[]} <｜DSML｜invoke name="git_status">"#,
            "<tool_call>{\"name\":\"git\"}</tool_call>",
            "Voy a mirar.<function_calls><invoke name=\"git\"></invoke></function_calls>",
            r#"{"folder":"C:/repo","fetch":false}"#,
            "```json\n{\"args\":[\"log\",\"-n\",\"5\"]}\n```",
        ] {
            assert!(leaked_native_tools(leak), "not caught: {leak}");
        }
    }

    #[test]
    fn ordinary_answers_are_not_leaks() {
        for fine in [
            r#"{"say":"Hola","calls":[]}"#,
            r#"{"calls":[{"tool":"git_status","args":{"folder":"C:/r"}}]}"#,
            r#"{"say":"El modelo imprimió <tool_call> en vez de usar \"calls\"."}"#,
            r#"{"thought":"breve","say":"hola"}"#,
            "Hola, todo en orden.",
            "Un ejemplo de JSON: {\"a\":1}",
            "{}",
        ] {
            assert!(!leaked_native_tools(fine), "flagged by mistake: {fine}");
        }
    }

    #[test]
    fn stream_drops_dsml_markup_even_split_across_chunks() {
        assert_eq!(collect(&["<｜DS", "ML｜invoke name=\"git\">", "{}"]), "");
        assert_eq!(collect(&["Reviso. <", "｜｜DSML｜｜ invoke name=\"git\""]), "Reviso. ");
        assert_eq!(collect(&["<|DSML|invoke"]), "");
        assert_eq!(collect(&["<tool_call>{\"name\":\"git\"}"]), "");
        assert_eq!(collect(&["{\"say\":\"Hola <｜DSML｜", "invoke\"}"]), "Hola ");
    }

    #[test]
    fn stream_drops_json_whose_root_key_is_not_say() {
        assert_eq!(collect(&["{\"folder\":\"C:/r\",\"fetch\":false}} <｜｜DSML｜｜ invoke"]), "");
        assert_eq!(collect(&["```json\n{\"args\":[\"log\"]}"]), "");
    }

    #[test]
    fn stream_keeps_angle_brackets_that_are_not_markup() {
        assert_eq!(collect(&["a < b", " y c > d"]), "a < b y c > d");
        assert_eq!(collect(&["{\"say\":\"1 <", " 2\"}"]), "1 < 2");
        assert_eq!(collect(&["{\"say\":\"menor <\"}"]), "menor <");
        assert_eq!(collect(&["{\"say\":\"usa <tool_call> así\"}"]), "usa <tool_call> así", "a clean envelope may name the tag");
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
