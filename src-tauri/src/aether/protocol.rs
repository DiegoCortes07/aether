//! What the model sends back each step, and what the user can answer to a pending confirmation.
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Reply {
    /// Shown to the user (and spoken, later).
    pub say: String,
    pub calls: Vec<Call>,
    /// The alternatives a final answer offers the user to choose from, as the model wrote them
    /// (chat-decision-selector S1b). Never shown as they are: `choices` is what a screen may offer.
    #[serde(deserialize_with = "labels")]
    pub options: Vec<String>,
    /// Ordered work left over after the calls in this reply.
    #[serde(deserialize_with = "tasks_list")]
    pub tasks: Vec<String>,
}

fn tasks_list<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    labels(deserializer)
}

/// Most options a final answer may offer: a screen draws one button each, numbered from 1.
pub const MAX_OPTIONS: usize = 3;
/// Characters a button shows of an option: it is a label, not a paragraph.
pub const OPTION_CHARS: usize = 60;
/// Characters an option keeps: choosing it sends all of them, also what its button does not show.
pub const OPTION_SENT_CHARS: usize = 300;
/// Most replies a final answer may suggest the user could write next (`suggested`).
pub const MAX_SUGGESTIONS: usize = 3;
/// Characters one suggested reply keeps: a short message the user may still edit, not a paragraph.
pub const SUGGESTION_CHARS: usize = 100;

/// `options` read leniently: the strings of an array. Anything else (not an array, an element that is not a string) is
/// no option, never a reply that fails to parse and is then shown raw.
fn labels<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_array().map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()).unwrap_or_default())
}

impl Reply {
    /// What a final answer offers the user to choose from (chat-decision-selector S1b): at most `MAX_OPTIONS` labels in
    /// the model's order (its recommendation first), as `offered` keeps them. None when the reply carries calls: only
    /// a final answer asks.
    pub fn choices(&self) -> Vec<String> {
        if !self.calls.is_empty() { return Vec::new(); }
        offered(&self.options)
    }
}

/// The labels of `options` a screen may offer as buttons: the one rule for the engine that sends them (`Reply::choices`)
/// and for a chat that receives them (`AetherEvent::Options`).
///
/// Only the first `MAX_OPTIONS` of the list count, whatever is dropped among them: a later label never takes the place
/// of a dropped one. A label is the model's text, so it is cleaned like any other (no terminal escapes or control
/// characters, one line, `OPTION_SENT_CHARS` at most) and loses its invisible characters (`invisible`); an empty one is
/// dropped. A label the user's words would say yes to a confirmation with («sí», «dale», the max-permission phrase:
/// `parse_answer`) is dropped too: choosing an option sends its label as the user's message, and the model must never
/// be able to write the user's yes. One that says no («Cancelar») is offered: a no authorizes nothing.
pub fn offered(options: &[String]) -> Vec<String> {
    kept(options, MAX_OPTIONS, OPTION_SENT_CHARS)
}

/// The replies of `suggestions` a screen may offer as what the user could write next: the one rule for the engine that
/// sends them (`AetherEvent::Suggestions`) and for a chat that receives them. The rule of `offered` with its own count
/// and length: choosing one only fills the user's input and sends nothing, but the model still never writes the user's
/// yes to a confirmation («sí», «dale», the max-permission phrase), not even as a draft.
pub fn suggested(suggestions: &[String]) -> Vec<String> {
    kept(suggestions, MAX_SUGGESTIONS, SUGGESTION_CHARS)
}

fn kept(labels: &[String], most: usize, chars: usize) -> Vec<String> {
    labels.iter()
        .take(most)
        .map(|label| plain(label, chars))
        .filter(|label| !label.is_empty() && !matches!(parse_answer(label), Answer::Yes | Answer::Phrase))
        .collect()
}

/// A short text of the model's as a screen may draw it: one line, no control or invisible characters, `chars` at most.
pub(super) fn plain(text: &str, chars: usize) -> String {
    let visible: String = final_answer(text).chars().filter(|c| !invisible(*c)).collect();
    crate::assistant::clean(&visible, chars)
}

/// A character that shows nothing by itself and changes how its neighbours are drawn or ordered: the zero-width
/// joiners and spaces, the direction marks and overrides, the variation selectors and the tag characters. With them a
/// terminal may draw several characters as one glyph of a width nobody can count on (an emoji sequence), so a button's
/// label never keeps them. A combining accent is not one of them: it is part of its letter.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E0FFF}')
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
    // The MCP spike's benchmark (odd/tasks/aether-mcp-spike.md T2) counts the replies that were not the strict envelope.
    #[cfg(test)]
    {
        let strict = serde_json::from_str::<Reply>(crate::assistant::json_payload(response)).ok().filter(filled).is_some();
        let counter = match (strict, read_envelope(response).is_some()) { (true, _) => None, (false, true) => Some(&ENVELOPE_REPAIRED), (false, false) => Some(&ENVELOPE_UNREADABLE) };
        if let Some(counter) = counter { counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }
    }
    match read_envelope(response) {
        Some(r) => r,
        // A broken envelope whose say reads cleanly gives that say, never the JSON around it; any other reply is still
        // what the model wanted to say, whole.
        None => Reply { say: broken_envelope(response).then(|| lenient_say(response)).flatten().unwrap_or_else(|| response.trim().to_owned()), ..Reply::default() },
    }
}

/// Replies read as an envelope only after a repair (or after text around it), and replies with no envelope at all
/// (taken as plain text). Test builds only: the live benchmark reads them.
#[cfg(test)]
pub(crate) static ENVELOPE_REPAIRED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
pub(crate) static ENVELOPE_UNREADABLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

const ENVELOPE_KEYS: [&str; 4] = ["say", "calls", "options", "tasks"];

fn filled(r: &Reply) -> bool { !r.say.trim().is_empty() || !r.calls.is_empty() || !r.tasks.is_empty() }

/// The envelope a reply holds (odd/tasks/fix-fallback-progress-final.md S5-S6): strict JSON first; then each object in
/// it that opens with a key of the envelope, as written or repaired (`repair_json`: single quotes, unescaped quotes or
/// raw line breaks in a string), so prose with braces of its own before it does not hide it. An envelope the model
/// wrote inside the say of another is the one that counts: its calls are what it meant to run.
fn read_envelope(response: &str) -> Option<Reply> {
    let strict = serde_json::from_str::<Reply>(crate::assistant::json_payload(response)).ok().filter(filled);
    // A repaired candidate, or one after other text, is an envelope only with calls in it or as the opening of the reply:
    // prose holding a dict of its own (`d = {'tasks': [...]}`) stays prose.
    let reply = strict.or_else(|| envelope_starts(response).find_map(|at| {
        let inner = envelope_at(&response[at..])?;
        (!inner.calls.is_empty() || opens(&response[..at])).then_some(inner)
    })).or_else(|| plain_text_wrapper(response))?;
    Some(nested(reply))
}

const TEXT_WRAPPER_KEYS: [&str; 3] = ["response", "answer", "reply"];
const TOOL_LEAK_KEYS: [&str; 7] = ["tool", "args", "arguments", "name", "folder", "command", "path"];

/// A JSON object that wrapped a plain answer under `response`/`answer`/`reply` instead of `say` (without any tool-like keys).
fn plain_text_wrapper(response: &str) -> Option<Reply> {
    let payload = crate::assistant::json_payload(response);
    let value: serde_json::Value = serde_json::from_str(payload)
        .or_else(|_| serde_json::from_str(&repair_json(payload)))
        .ok()?;
    let map = value.as_object()?;
    if TOOL_LEAK_KEYS.iter().any(|k| map.contains_key(*k)) { return None; }
    let text = TEXT_WRAPPER_KEYS.iter().find_map(|k| map.get(*k).and_then(|v| v.as_str()))?.trim();
    if text.is_empty() { return None; }
    Some(Reply { say: text.to_owned(), ..Reply::default() })
}

/// Whether `before` is nothing but whitespace and an opening code fence.
fn opens(before: &str) -> bool {
    let before = before.trim();
    before.is_empty() || before.strip_prefix("```").is_some_and(|tag| tag.chars().all(char::is_alphanumeric))
}

/// Where each object of `text` that opens with a quoted key of the envelope starts.
fn envelope_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices('{').map(|(at, _)| at).filter(|&at| {
        let rest = text[at + 1..].trim_start();
        ENVELOPE_KEYS.iter().any(|key| [format!("\"{key}\""), format!("'{key}'")].iter().any(|quoted| rest.starts_with(quoted.as_str())))
    })
}

/// The envelope `text` starts with, read as written or repaired; whatever follows it is left out.
fn envelope_at(text: &str) -> Option<Reply> {
    let read = |t: &str| crate::assistant::first_json_value(t).and_then(|v| serde_json::from_str::<Reply>(v).ok()).filter(filled);
    read(text).or_else(|| read(&repair_json(text)))
}

/// A reply whose say is itself an envelope with calls (`{"say":"{\"say\":…,\"calls\":[…]}"}`): that envelope, with the
/// words before it as its say when it has none. One level only: a say is never read as an envelope twice.
fn nested(reply: Reply) -> Reply {
    if !reply.calls.is_empty() || !reply.tasks.is_empty() { return reply; }
    let say = reply.say.as_str();
    let inner = envelope_starts(say).find_map(|at| {
        let inner = envelope_at(&say[at..])?;
        // Only an envelope that is the whole say: one quoted among prose is text (a quoted example never runs), with
        // words before it or after it.
        let blank = |rest: &str| rest.trim().trim_start_matches("```").trim().is_empty();
        let closes = match crate::assistant::first_json_value(&say[at..]) {
            Some(value) => blank(&say[at + value.len()..]),
            // Repaired: the same check on the repaired text, which keeps blanks, fences and words outside strings as written.
            None => {
                let repaired = repair_json(&say[at..]);
                crate::assistant::first_json_value(&repaired).is_some_and(|value| blank(&repaired[value.len()..]))
            }
        };
        (opens(&say[..at]) && closes).then(|| (say[..at].trim().to_owned(), inner))
    });
    match inner {
        Some((before, mut inner)) => {
            if inner.say.trim().is_empty() { inner.say = before; }
            inner
        }
        None => reply,
    }
}

/// Rewrites a JSON-like object into JSON a parser reads: single-quoted strings become double-quoted, a quote that
/// does not end its string (the next non-blank character is not `,` `:` `}` `]`) is escaped, raw line breaks and tabs
/// inside a string are escaped, and Python's `True`/`False`/`None` become `true`/`false`/`null`. Only for an object
/// that already failed strict parsing.
fn repair_json(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                    out.push('"');
                } else if let Some((python, json)) = [("True", "true"), ("False", "false"), ("None", "null")].iter().find(|(p, _)| {
                    chars[i..].iter().take(p.len()).copied().eq(p.chars())
                        && !chars.get(i + p.len()).is_some_and(|n| n.is_alphanumeric())
                        && !(i > 0 && chars[i - 1].is_alphanumeric())
                }) {
                    out.push_str(json);
                    i += python.len();
                    continue;
                } else {
                    out.push(c);
                }
            }
            Some(q) => match c {
                '\\' => {
                    match chars.get(i + 1) {
                        // JSON has no `\'`: the apostrophe itself.
                        Some('\'') => out.push('\''),
                        Some(next) => { out.push('\\'); out.push(*next); }
                        None => out.push_str("\\\\"),
                    }
                    i += 2;
                    continue;
                }
                c if c == q => {
                    let next = chars[i + 1..].iter().find(|n| !n.is_whitespace());
                    if next.is_none_or(|n| matches!(n, ',' | ':' | '}' | ']')) {
                        quote = None;
                        out.push('"');
                    } else if q == '"' {
                        out.push_str("\\\"");
                    } else {
                        out.push('\'');
                    }
                }
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => {}
                c => out.push(c),
            },
        }
        i += 1;
    }
    out
}

/// A reply that cannot be the answer as it stands (odd/tasks/aether-haiku-latency-live-detection.md S6): the envelope
/// started but is not valid JSON (DeepSeek, 2026-11-28: a call object missing its `}`), or the same bare token on every
/// line (Haiku through `anthropic-api`: six lines of `_call_placeholder`). The step is asked once more.
pub fn unusable_reply(response: &str) -> bool {
    if broken_envelope(response) { return true; }
    // Calls written out as text are never an answer (S5): the step is asked again.
    // A real call next to an example quoted in its say is not this: its calls run.
    let parsed = parse_reply(response);
    if parsed.calls.is_empty() && parsed.tasks.is_empty() && prints_calls(&parsed.say) { return true; }
    // An envelope with nothing in it (DeepSeek, 2026-11-28: `{"say":""}`).
    if let Ok(r) = serde_json::from_str::<Reply>(crate::assistant::json_payload(response)) {
        if first_key(response).is_some_and(|k| ENVELOPE_KEYS.contains(&k)) && r.say.trim().is_empty() && r.calls.is_empty() && r.tasks.is_empty() { return true; }
    }
    let lines: Vec<&str> = response.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.len() >= 2 && lines.iter().all(|l| *l == lines[0] && !l.contains(char::is_whitespace) && l.chars().count() <= 60)
}

/// A broken envelope whose say still reads cleanly: on the step that takes no calls it is the answer as it stands
/// (asking again would only cost a whole model call for the same words).
pub fn readable_broken_say(response: &str) -> bool { broken_envelope(response) && lenient_say(response).is_some() }

/// Text that writes out a list of calls (`"calls": [`, in either quote style or escaped, with a `tool` in it): what a
/// reply must never show as its answer, since nothing in it ran (odd/tasks/fix-fallback-progress-final.md S5).
pub fn prints_calls(text: &str) -> bool {
    text.contains("tool") && ["\"calls\"", "'calls'", "\\\"calls\\\""].iter().any(|key| {
        text.match_indices(key).any(|(at, _)| {
            let rest = text[at + key.len()..].trim_start().trim_start_matches('\\').trim_start_matches('"').trim_start();
            rest.strip_prefix(':').is_some_and(|r| r.trim_start().starts_with('['))
        })
    })
}

/// An object that opens with a key of the envelope (`say`, `calls`, `options`, `tasks`) and does not parse, not even
/// repaired (`read_envelope`): a repaired envelope is already a valid reply.
fn broken_envelope(response: &str) -> bool {
    first_key(response).is_some_and(|key| ENVELOPE_KEYS.contains(&key))
        && serde_json::from_str::<Reply>(crate::assistant::json_payload(response)).is_err()
        && read_envelope(response).is_none()
}

/// The text of the `"say"` string of a broken envelope, tolerating unescaped inner quotes and raw newlines while still
/// requiring the string's closing quote (so a reply cut mid-sentence is retried instead of shown truncated).
pub(super) fn lenient_say(response: &str) -> Option<String> {
    let at = response.find("\"say\"")? + "\"say\"".len();
    let rest = response[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let chars: Vec<char> = rest.chars().collect();
    let mut body = String::with_capacity(rest.len());
    let mut closed = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                match chars.get(i + 1) {
                    Some('\'') => body.push('\''),
                    Some(next) => { body.push('\\'); body.push(*next); }
                    None => break,
                }
                i += 2;
                continue;
            }
            '"' => {
                let next = chars[i + 1..].iter().find(|n| !n.is_whitespace());
                if next.is_none_or(|n| matches!(n, ',' | '}')) {
                    closed = true;
                    break;
                }
                body.push_str("\\\"");
            }
            '\n' => body.push_str("\\n"),
            '\r' => {}
            '\t' => body.push_str("\\t"),
            c if c.is_control() => {}
            c => body.push(c),
        }
        i += 1;
    }
    if !closed { return None; }
    serde_json::from_str::<String>(&format!("\"{body}\"")).ok().filter(|s| !s.trim().is_empty())
}

/// DeepSeek's native tool-call markup (odd/tasks/aether-staff-dsml-tui-selection.md S6). It is never something to show,
/// wherever it appears.
const DSML_MARKERS: &[&str] = &["<｜DSML｜", "<｜｜DSML｜｜", "<|DSML|"];
/// Generic tool-call tags: a leak outside a clean envelope; a valid answer may still talk about them.
const TOOL_TAGS: &[&str] = &["<tool_call>", "<function_calls>"];
/// Anthropic-style call markup with no `<function_calls>` around it (2026-12-01: a retried `dispatch_mission` was
/// printed as the answer and never ran). A call names its tool and its arguments, so both tags together are the leak,
/// inside the envelope's words too; either one alone is prose that talks about them.
const INVOKE_TAG: &str = "<invoke name=";
const PARAMETER_TAG: &str = "<parameter name=";

fn prints_a_call(text: &str) -> bool { text.contains(INVOKE_TAG) && text.contains(PARAMETER_TAG) }

/// Native chat is prose, not an envelope: an arbitrary JSON object or HTML
/// example is allowed. Only reject an actual printed tool-call marker.
pub(crate) fn printed_native_call(text: &str) -> bool {
    DSML_MARKERS.iter().any(|m| text.contains(m)) || prints_a_call(text)
        || TOOL_TAGS.iter().any(|tag| text.split(tag).skip(1).any(|tail| tail.trim_start().starts_with(['{', '[', '<'])))
}

/// The model answered with a native tool call printed as text instead of the `{"say","calls"}` envelope: DSML markup
/// or an `<invoke>` with its `<parameter>`s anywhere, a tool tag outside a clean envelope, or a broken JSON object that starts with tool arguments. Prose without
/// any of these is still an answer (`parse_reply` keeps it), and so is a broken object that starts with a key of the
/// envelope itself (`say`, `calls`, `options`, or `tasks`).
///
/// A reply with no envelope that opens with a tag of the model's own is markup in place of the answer as well
/// (`opens_with_own_tag`): it is asked again like the rest, never shown.
pub fn leaked_native_tools(response: &str) -> bool {
    if DSML_MARKERS.iter().any(|m| response.contains(m)) || prints_a_call(response) { return true; }
    let payload = crate::assistant::json_payload(response);
    let envelope = serde_json::from_str::<Reply>(payload).is_ok_and(|r| !r.say.trim().is_empty() || !r.calls.is_empty() || !r.tasks.is_empty())
        || plain_text_wrapper(response).is_some();
    if envelope {
        let outside = response.replacen(payload, "", 1);
        return TOOL_TAGS.iter().any(|m| outside.contains(m));
    }
    if TOOL_TAGS.iter().any(|m| response.contains(m)) || opens_with_own_tag(response) { return true; }
    first_key(response).is_some_and(|key| !["say", "calls", "options", "tasks"].contains(&key))
}

/// The reply starts with an opening tag (`<notice>`, `<response>`, `<answer lang="es">`): the model wrapped its output
/// in markup of its own instead of writing the envelope (2026-11-25, Haiku 5.5 through `anthropic-api`: «<notice>»
/// and then «<<<Invalid JSON.>>>»). A `<` that opens no tag («< 3 agentes», «<<<») is prose.
fn opens_with_own_tag(response: &str) -> bool {
    let Some(rest) = response.trim_start().strip_prefix('<') else { return false };
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) { return false; }
    let name = rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'))).unwrap_or(rest.len());
    // The name ends the tag, or its attributes do on the same line.
    rest[name..].lines().next().is_some_and(|after| after.starts_with('>') || (after.starts_with(char::is_whitespace) && after.contains('>')))
}

/// The first key of a reply that is a JSON object (after an optional ```json fence), if it is one; single-quoted as a
/// Python dict too.
fn first_key(response: &str) -> Option<&str> {
    let t = response.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let rest = t.trim_start().strip_prefix('{')?.trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let rest = &rest[1..];
    rest.find(quote).map(|end| &rest[..end])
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
    let invoke: &[&str] = if plain { &[INVOKE_TAG] } else { &[] };
    DSML_MARKERS.iter().chain(tags).chain(invoke).copied().collect()
}

impl Default for SayStreamExtractor {
    fn default() -> Self { Self::new() }
}

impl SayStreamExtractor {
    pub fn new() -> Self {
        Self { state: SayState::Start, buf: String::new(), esc: None, tail: String::new() }
    }

    /// ACP already yields assistant text; apply only the split-marker guard.
    pub(crate) fn plain() -> Self {
        Self { state: SayState::PlainText, ..Self::new() }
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

    // odd/tasks/chat-envelope-direct-apis-spend-prompt.md S1: the model wrote the same step twice, back to back.
    #[test]
    fn a_reply_that_holds_two_envelopes_is_read_as_its_first_one() {
        let twice = concat!(
            r#"{"calls":[{"args":{"fetch":false,"folder":"C:\\Users\\dev\\Aether"},"tool":"git_status"},{"args":{"folder":"C:\\Users\\dev\\Aether","pattern":"deepseek"},"tool":"search"}],"say":"Voy a revisar el estado del repositorio."}"#,
            "\n\n",
            r#"{"say":"Voy a revisar el estado del repositorio y localizar el código.","calls":[{"tool":"git_status","args":{"fetch":false}}]}"#,
        );
        let reply = parse_reply(twice);
        assert_eq!(reply.say, "Voy a revisar el estado del repositorio.", "the words of the first envelope, never the raw text");
        assert_eq!(reply.calls.iter().map(|c| c.tool.as_str()).collect::<Vec<_>>(), ["git_status", "search"], "its calls run once");
        assert!(!leaked_native_tools(twice), "two envelopes are a repeated step, not native tool markup");
        // Inside a fence too, and with prose that has a brace after the envelope.
        assert_eq!(parse_reply(&format!("```json\n{twice}\n```")).calls.len(), 2);
        assert_eq!(parse_reply("{\"say\":\"Hola\"}\nfin {x}").say, "Hola");
    }

    #[test]
    fn a_single_envelope_and_a_reply_that_is_not_one_are_read_as_before() {
        assert_eq!(parse_reply("antes {\"say\":\"Hola\",\"calls\":[]} después").say, "Hola");
        // Not the JSON we asked for: still what the model wanted to say, whole.
        for raw in ["{\"say\":\"cortado", "usa {x} y {y} tal cual"] {
            assert_eq!(parse_reply(raw).say, raw, "{raw}");
        }
        // A say with raw line breaks (invalid JSON only because of them) is its text, never the JSON around it (S6).
        assert_eq!(parse_reply("{\"say\":\"Línea.\n\nOtra.\"}").say, "Línea.\n\nOtra.");
    }

    fn tools(reply: &Reply) -> Vec<&str> { reply.calls.iter().map(|c| c.tool.as_str()).collect() }

    // odd/tasks/fix-fallback-progress-final.md S5-S6: an envelope with calls that is not strict JSON was shown as the
    // answer and its calls never ran. It is read and its calls run, whatever the quoting or where it sits.
    #[test]
    fn an_envelope_with_calls_that_is_not_strict_json_still_runs_its_calls() {
        let single = "{'say': 'Detengo el agente.', 'calls': [{'tool': 'stop_agent', 'args': {'id': 'a1', 'why': \"it's done\"}}]}";
        let reply = parse_reply(single);
        assert_eq!((reply.say.as_str(), tools(&reply)), ("Detengo el agente.", vec!["stop_agent"]), "single quotes");
        assert_eq!(reply.calls[0].text("why"), "it's done");
        assert!(!unusable_reply(single) && !leaked_native_tools(single), "read as it is, never asked again or dropped");

        let inner_quotes = r#"{"say":"Ejecuto "stop_agent" ya.","calls":[{"tool":"stop_agent","args":{"id":"a1"}}]}"#;
        let reply = parse_reply(inner_quotes);
        assert_eq!((reply.say.as_str(), tools(&reply)), ("Ejecuto \"stop_agent\" ya.", vec!["stop_agent"]), "unescaped quotes in the say");
        assert!(!unusable_reply(inner_quotes));

        let in_say = r#"{"say":"{\"say\":\"Lanzo la misión.\",\"calls\":[{\"tool\":\"dispatch_mission\",\"args\":{}}]}"}"#;
        let reply = parse_reply(in_say);
        assert_eq!((reply.say.as_str(), tools(&reply)), ("Lanzo la misión.", vec!["dispatch_mission"]), "the envelope written inside a say");
        let single_in_say = r#"{"say":"{'say': 'Lanzo la misión.', 'calls': [{'tool': 'dispatch_mission', 'args': {}}]}"}"#;
        assert_eq!(tools(&parse_reply(single_in_say)), ["dispatch_mission"], "single quotes inside a say");

        let after_prose = "Reviso {ok}.\n{\"say\":\"Detengo.\",\"calls\":[{\"tool\":\"stop_agent\",\"args\":{}}]}";
        assert_eq!(tools(&parse_reply(after_prose)), ["stop_agent"], "prose with braces before the envelope");
        assert_eq!(tools(&parse_reply(&format!("```python\n{single}\n```"))), ["stop_agent"], "in a fence");
    }

    #[test]
    fn an_envelope_quoted_inside_prose_is_not_run() {
        // A quoted example inside a say with prose around it is text, not an order (S5).
        let quoted = r#"{"say":"El formato es {\"say\":\"Detengo.\",\"calls\":[{\"tool\":\"stop_agent\",\"args\":{}}]} y Radar pide confirmación."}"#;
        assert!(parse_reply(quoted).calls.is_empty());
        let then_prose = r#"{"say":"{\"say\":\"Detengo.\",\"calls\":[{\"tool\":\"stop_agent\",\"args\":{}}]} es el formato que uso."}"#;
        assert!(parse_reply(then_prose).calls.is_empty(), "words after it make it a quote too");
    }

    // odd/tasks/fix-fallback-progress-final.md S5-S6: Python literals and an envelope fenced inside a say still run.
    #[test]
    fn python_literals_and_a_fenced_envelope_in_a_say_run_their_calls() {
        let python = "{'say': 'Lanzo.', 'calls': [{'tool': 'dispatch_mission', 'args': {'yolo': True, 'model': None}}]}";
        let reply = parse_reply(python);
        assert_eq!(tools(&reply), ["dispatch_mission"]);
        assert!(reply.calls[0].flag("yolo") && !unusable_reply(python));
        let fenced = "{\"say\":\"```json\\n{\\\"say\\\":\\\"Lanzo.\\\",\\\"calls\\\":[{\\\"tool\\\":\\\"dispatch_mission\\\",\\\"args\\\":{}}]}\\n```\"}";
        assert_eq!(tools(&parse_reply(fenced)), ["dispatch_mission"]);
    }

    fn in_say(say: &str) -> String { serde_json::json!({ "say": say }).to_string() }
    const STRICT_STOP: &str = r#"{"say":"Paro el agente ñ 🚀.","calls":[{"tool":"stop_agent","args":{"id":"á"}}]}"#;
    const SINGLE_STOP: &str = "{'say': 'Paro el agente ñ 🚀.', 'calls': [{'tool': 'stop_agent', 'args': {'id': 'á', 'yolo': True}}]}";

    // S5-S6: an envelope that is the whole say runs, written strictly or single-quoted, bare or fenced.
    #[test]
    fn a_nested_envelope_that_is_the_whole_say_runs_in_every_form() {
        for say in [STRICT_STOP.to_owned(), SINGLE_STOP.to_owned(), format!("```json\n{STRICT_STOP}\n```\n"),
                    format!("```\n{STRICT_STOP}\n```"), format!("```json\n{SINGLE_STOP}\n```"), format!("  {STRICT_STOP}  \n\t")] {
            assert_eq!(tools(&parse_reply(&in_say(&say))), ["stop_agent"], "{say}");
        }
    }

    // S5 (A1/A6): words after a strict nested envelope, multibyte or after its fence, or a second one, make it a quote.
    #[test]
    fn words_after_a_strict_nested_envelope_never_run_it() {
        for say in [format!("{STRICT_STOP}é🚀}}"), format!("```json\n{STRICT_STOP}\n```\nListo {{x}}"),
                    format!("{STRICT_STOP}{STRICT_STOP}"), format!("{STRICT_STOP} y listo ñ")] {
            let reply = in_say(&say);
            assert!(parse_reply(&reply).calls.is_empty(), "{say}");
        }
        assert!(unusable_reply(&in_say(&format!("{STRICT_STOP} y luego uso {{id}}"))));
    }

    // S5 (A1, A8): the same holds for a single-quoted (repaired) nested envelope whose trailing words end in a brace.
    #[test]
    fn words_after_a_repaired_nested_envelope_that_end_in_a_brace_are_a_quote() {
        assert!(parse_reply(&in_say(&format!("{SINGLE_STOP} y luego uso {{id}}"))).calls.is_empty());
        assert!(parse_reply(&in_say(&format!("{SINGLE_STOP} y listo"))).calls.is_empty());
    }

    // S6: a single-quoted envelope that is the whole say runs with blanks or a bare closing fence after it.
    #[test]
    fn a_single_quoted_whole_say_envelope_runs_with_trailing_blanks_or_fence() {
        for say in [format!("  {SINGLE_STOP}  \n\t"), format!("{SINGLE_STOP}\n```\n")] {
            assert_eq!(tools(&parse_reply(&in_say(&say))), ["stop_agent"], "{say}");
        }
    }

    // S5 (A8): quotes or apostrophes in the words after a single-quoted nested envelope never make it run.
    #[test]
    fn quotes_after_a_single_quoted_nested_envelope_keep_it_a_quote() {
        for say in [format!("{SINGLE_STOP} y listo, it's"), format!("{SINGLE_STOP}'"),
                    format!("{SINGLE_STOP} dijo \"ok\" {{x}}"), format!("{SINGLE_STOP}{SINGLE_STOP}")] {
            assert!(parse_reply(&in_say(&say)).calls.is_empty(), "{say}");
        }
    }

    // A1 (S5): words after a nested envelope make it a quote even when they end in a brace.
    #[test]
    fn words_after_a_nested_envelope_that_end_in_a_brace_are_still_a_quote() {
        let tail = r#"{"say":"{\"say\":\"x\",\"calls\":[{\"tool\":\"stop_agent\",\"args\":{}}]} y luego uso {id}"}"#;
        assert!(parse_reply(tail).calls.is_empty());
    }

    #[test]
    fn a_real_call_next_to_a_quoted_example_of_calls_keeps_its_call() {
        let real = r#"{"say":"Uso \"calls\": [{\"tool\": \"x\"}] así.","calls":[{"tool":"list_workspaces","args":{}}]}"#;
        assert!(!unusable_reply(real), "a real call runs");
        assert_eq!(tools(&parse_reply(real)), ["list_workspaces"]);
    }

    #[test]
    fn a_dict_in_prose_is_not_an_envelope() {
        let word = "Hola {'tasks': ['build']}";
        assert_eq!((parse_reply(word).say.as_str(), parse_reply(word).tasks.is_empty()), (word, true));
        // A Python dict in prose is prose, not an envelope (S6).
        let dict = "Configura así: d = {'tasks': ['build','test']}";
        let reply = parse_reply(dict);
        assert_eq!((reply.say.as_str(), reply.tasks.is_empty()), (dict, true));
    }

    #[test]
    fn reading_any_prefix_of_a_broken_envelope_never_panics() {
        for t in ["{'say': 'ñandú «x» 😀', 'calls': [{'tool': 'stop_agent', 'args': {'id': 'a\\",
                  "{\"say\":\"¿Qué? ñ {\\\"say\\\":\\\"x\\\",\\\"calls\\\":[{\\\"tool\\\":\\\"y\\\"}]}\"}",
                  "{'say': 'a\\'", "{\"say\":\"\\", "{'say': True False None}", "{\u{0}'say'\u{1}: '\r\n\t'}"] {
            for (i, _) in t.char_indices().chain(std::iter::once((t.len(), ' '))) {
                let _ = (parse_reply(&t[..i]), unusable_reply(&t[..i]), readable_broken_say(&t[..i]), prints_calls(&t[..i]));
            }
        }
    }

    #[test]
    fn calls_that_cannot_be_read_are_never_the_answer_as_they_came() {
        let cut = "{'say': 'Detengo el agente.', 'calls': [{'tool': 'stop_agent', 'args': {'id': 'a1'";
        assert!(unusable_reply(cut), "asked again");
        assert!(!readable_broken_say(cut), "never answered with its say: the calls it names would not run");
        assert!(prints_calls(&parse_reply(cut).say), "what a second such reply would show");
        for prose in ["Detengo el agente.", "usa {x} y {y} tal cual", "La clave `calls` es una lista.", "{\"say\":\"It's done\"}"] {
            assert!(!prints_calls(&parse_reply(prose).say), "{prose}");
        }
        // Prose before the envelope and an apostrophe in a say are read as before.
        assert_eq!(parse_reply("{\"say\":\"It's done\"}").say, "It's done");
        assert_eq!(parse_reply("{'say': 'Hola'}").say, "Hola");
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

    /// 2026-12-01: asked to retry a refused launch, the model wrote prose and then its call as Anthropic-style markup
    /// («<invoke name="dispatch_mission"><parameter name="repo">…»), with no `<function_calls>` around it. The chat showed
    /// it as the answer and nothing ran. Inside the envelope's own words it is the same mistake.
    #[test]
    fn a_bare_invoke_with_its_parameters_is_a_leak_wherever_it_is() {
        let call = "<invoke name=\"dispatch_mission\">\n<parameter name=\"repo\">C:\\Users\\x\\Aether</parameter>\n</invoke>";
        for leak in [
            format!("Reintento el lanzamiento con el encargo reescrito.\n\n{call}"),
            format!("{call}\n\nNo se ejecutó todavía."),
            serde_json::json!({"say": format!("Reintento el lanzamiento.\n{call}"), "calls": []}).to_string(),
            format!("{{\"say\":\"Reintento.\",\"calls\":[]}} {call}"),
        ] {
            assert!(leaked_native_tools(&leak), "not caught: {leak}");
        }
        for fine in [
            r#"{"say":"Claude escribe sus llamadas como <invoke name=…> dentro de <function_calls>; aquí no hace falta."}"#,
            "La etiqueta <parameter> aparece en la documentación de la API.",
        ] {
            assert!(!leaked_native_tools(fine), "flagged by mistake: {fine}");
        }
        assert_eq!(collect(&["Reintento. ", "<invoke name=\"git\">", "<parameter name=\"a\">b</parameter></invoke>"]), "Reintento. ");
    }

    /// 2026-11-25, `anthropic-api` with Haiku 5.5: asked to launch an agent, the model answered
    /// «<notice>», a blank line, «<<<Invalid JSON.>>>», and the chat showed that as its answer.
    #[test]
    fn a_reply_that_opens_with_a_tag_of_the_models_own_instead_of_the_envelope_is_a_leak() {
        for leak in [
            "<notice>\n\n<<<Invalid JSON.>>>",
            "  <notice>\n<<<Invalid JSON.>>>\n</notice>",
            "<response>Hola</response>",
            "<thinking>El usuario pide un agente.</thinking>\nVoy a lanzarlo.",
            "<answer lang=\"es\">Hola</answer>",
        ] {
            assert!(leaked_native_tools(leak), "not caught: {leak}");
        }
        for fine in [
            r#"{"say":"<notice> es una etiqueta que no existe en HTML."}"#,
            "<notice>\n{\"say\":\"Hola\",\"calls\":[]}",
            "La etiqueta <notice> no existe en HTML.",
            "< 3 agentes trabajan ahora.",
            "<3",
            "<<<Invalid JSON.>>>",
            "<",
        ] {
            assert!(!leaked_native_tools(fine), "flagged by mistake: {fine}");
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

    // chat-decision-selector S1b: the optional `options` of a final answer.
    #[test]
    fn a_final_answer_may_offer_up_to_three_options_and_a_reply_without_them_is_as_before() {
        let reply = parse_reply(r#"{"say":"¿Publico ya o espero a las pruebas?","options":["Publicar ahora","Esperar a las pruebas"]}"#);
        assert_eq!(reply.say, "¿Publico ya o espero a las pruebas?", "the question itself stays in say");
        assert_eq!(reply.choices(), ["Publicar ahora", "Esperar a las pruebas"], "in the model's order: its recommendation first");
        // Beyond the third they are ignored, and so is an empty one.
        let many = parse_reply(r#"{"say":"elige","options":["uno","dos","tres","cuatro"]}"#);
        assert_eq!(many.choices(), ["uno", "dos", "tres"]);
        assert_eq!(parse_reply(r#"{"say":"elige","options":["uno","  ","tres"]}"#).choices(), ["uno", "tres"]);
        // A reply without `options`, with an empty list or with calls offers nothing.
        for none in [
            r#"{"say":"Hola"}"#,
            r#"{"say":"Hola","calls":[]}"#,
            r#"{"say":"Hola","options":[]}"#,
            r#"{"say":"miro","calls":[{"tool":"git_status","args":{}}],"options":["uno","dos"]}"#,
            "Hola, sin sobre JSON.",
        ] {
            assert!(parse_reply(none).choices().is_empty(), "{none}");
        }
        assert_eq!(parse_reply(r#"{"say":"Hola","calls":[]}"#).say, "Hola");
    }

    #[test]
    fn an_option_is_the_models_text_so_it_is_cleaned_bounded_and_never_an_answer_to_a_confirmation() {
        let reply = parse_reply("{\"say\":\"elige\",\"options\":[\"\\u001b[31mrojo\\u001b[0m\\n y\\tverde\\u0007\",\"sí\",\"otra cosa\"]}");
        assert_eq!(reply.choices(), ["rojo y verde", "otra cosa"], "no escapes, one line; a label that would say yes to a card is dropped");
        let long = format!(r#"{{"say":"elige","options":["{}"]}}"#, "palabra ".repeat(60));
        let label = &parse_reply(&long).choices()[0];
        assert!(label.chars().count() <= OPTION_SENT_CHARS && label.ends_with('…'), "{label}");
        let whole = "Agregar Aether a las raíces autorizadas y leer después el código de sus misiones";
        assert_eq!(parse_reply(&format!(r#"{{"say":"elige","options":["{whole}"]}}"#)).choices(), [whole], "a choice longer than its button is sent whole");
    }

    #[test]
    fn only_the_first_three_labels_of_the_list_count_whatever_is_dropped_among_them() {
        // S1b: «ignored … beyond the third». A fourth label never takes the place of one that was dropped.
        let labels = |options: &[&str]| offered(&options.iter().map(|option| option.to_string()).collect::<Vec<_>>());
        assert_eq!(labels(&["sí", "uno", "dos", "tres"]), ["uno", "dos"]);
        assert_eq!(labels(&["", "uno", "  ", "dos"]), ["uno"]);
        assert_eq!(labels(&["uno", "AUTORIZO PELIGRO", "dos", "tres", "cuatro"]), ["uno", "dos"]);
        assert!(labels(&["ok", "dale", "", "esta sí cuenta"]).is_empty(), "none of the first three can be offered");
    }

    #[test]
    fn suggested_replies_keep_the_first_three_cut_long_ones_and_never_a_yes() {
        // chat-suggested-replies: a suggestion only fills the input, but the model still never drafts the user's yes.
        let replies = |texts: &[&str]| suggested(&texts.iter().map(|text| text.to_string()).collect::<Vec<_>>());
        assert_eq!(replies(&["Agrega pruebas", "sí", "¿Qué falta?", "cuatro"]), ["Agrega pruebas", "¿Qué falta?"]);
        for yes in ["dale", "OK", "AUTORIZO PELIGRO"] {
            assert!(replies(&[yes]).is_empty(), "{yes} is the user's to say");
        }
        let long = "palabra ".repeat(30);
        let kept = replies(&[&long, "\u{1b}[31mrojo\u{1b}[0m\u{200B}"]);
        assert!(kept[0].chars().count() <= SUGGESTION_CHARS && kept[0].chars().count() > OPTION_CHARS && kept[0].ends_with('…'), "{:?}", kept[0]);
        assert_eq!(kept[1], "rojo", "cleaned like an option");
    }

    #[test]
    fn a_label_that_says_no_is_offered_and_one_that_says_yes_or_the_phrase_never_is() {
        // A «no» authorizes nothing, and «Cancelar» is the natural last option; only a yes must be the user's own.
        let labels = |options: &[&str]| offered(&options.iter().map(|option| option.to_string()).collect::<Vec<_>>());
        assert_eq!(labels(&["Publicar ahora", "Esperar", "Cancelar"]), ["Publicar ahora", "Esperar", "Cancelar"]);
        assert_eq!(labels(&["No", "Nada", "Para"]), ["No", "Nada", "Para"]);
        for yes in ["sí", "Sí.", "dale", "OK", "confirmo", "sí, hazlo", "AUTORIZO PELIGRO"] {
            assert!(labels(&[yes]).is_empty(), "{yes} is the user's to say");
            assert_ne!(parse_answer(yes), Answer::Other, "{yes}");
        }
        assert_eq!(labels(&["Sí, publícalo ya", "No, espera"]), ["Sí, publícalo ya", "No, espera"], "a label that says what it chooses is no bare yes");
    }

    #[test]
    fn a_label_loses_its_invisible_characters_so_it_is_drawn_as_wide_as_it_reads() {
        // Joiners and variation selectors make a terminal draw several characters as one glyph of a width nobody can
        // count on; direction marks and zero-width spaces show nothing at all. A combining accent is a letter's own.
        let labels = |options: &[&str]| offered(&options.iter().map(|option| option.to_string()).collect::<Vec<_>>());
        assert_eq!(labels(&["👨\u{200d}👩\u{200d}👧 Borrar", "⚠\u{fe0f} Revisar", "Si\u{301}, publi\u{301}calo"]), ["👨👩👧 Borrar", "⚠ Revisar", "Si\u{301}, publi\u{301}calo"]);
        assert_eq!(labels(&["a\u{200b}b\u{202e}c\u{2060}d\u{feff}", "\u{200d}\u{fe0f}"]), ["abcd"], "and a label of nothing else is an empty one");
        assert!(labels(&["s\u{200b}í", "d\u{200d}ale"]).is_empty(), "an invisible character never hides a yes");
    }

    #[test]
    fn options_that_are_not_a_list_of_strings_are_ignored_and_the_answer_is_still_read() {
        for odd in [r#"{"say":"Hola","options":"uno"}"#, r#"{"say":"Hola","options":{"a":1}}"#, r#"{"say":"Hola","options":null}"#] {
            let reply = parse_reply(odd);
            assert_eq!((reply.say.as_str(), reply.choices().len()), ("Hola", 0), "{odd}");
        }
        assert_eq!(parse_reply(r#"{"say":"Hola","options":["uno",2,null,"dos"]}"#).choices(), ["uno", "dos"]);
        // The stream shows only the words, wherever `options` stands, and a cut envelope that starts with it is no leak.
        assert_eq!(collect(&["{\"say\":\"¿A o B?\",", "\"options\":[\"A\",\"B\"]}"]), "¿A o B?");
        assert_eq!(collect(&["{\"options\":[\"A\"],\"say\":\"¿A o B?\"}"]), "");
        assert!(!leaked_native_tools(r#"{"options":["A","B"],"say":"¿A o B?"}"#));
        assert!(!leaked_native_tools("{\"options\":[\"A\",\"B\"],\"say\":\"cortado"), "a cut envelope is not native tool markup");
    }

    #[test]
    fn stream_keeps_angle_brackets_that_are_not_markup() {
        assert_eq!(collect(&["a < b", " y c > d"]), "a < b y c > d");
        assert_eq!(collect(&["{\"say\":\"1 <", " 2\"}"]), "1 < 2");
        assert_eq!(collect(&["{\"say\":\"menor <\"}"]), "menor <");
        assert_eq!(collect(&["{\"say\":\"usa <tool_call> así\"}"]), "usa <tool_call> así", "a clean envelope may name the tag");
    }

    #[test]
    fn repaired_say_only_envelopes_are_usable_and_not_broken() {
        for raw in [
            "{\"say\":\"Hola\nmundo\",\"calls\":[]}",
            "{\"say\":\"El error dijo \"foo\" al correr\",\"calls\":[]}",
            "{'say': 'Todo listo en main', 'calls': []}",
            "{\"say\":\"Resumen breve\"} Gracias.",
        ] {
            assert!(!unusable_reply(raw), "already repaired by read_envelope: {raw}");
            assert!(!parse_reply(raw).say.trim().is_empty(), "parsed say: {raw}");
        }
    }

    #[test]
    fn common_text_wrapper_keys_are_accepted_as_plain_answers_not_native_tool_leaks() {
        for (raw, expected) in [
            (r#"{"response":"Hola, todo en orden."}"#, "Hola, todo en orden."),
            (r#"{"answer":"El agente ya terminó T1."}"#, "El agente ya terminó T1."),
            (r#"{"reply":"Listo, revisado."}"#, "Listo, revisado."),
        ] {
            assert!(!leaked_native_tools(raw), "should not be flagged as native tool leak: {raw}");
            assert!(!unusable_reply(raw), "should be usable: {raw}");
            assert_eq!(parse_reply(raw).say, expected, "{raw}");
        }
        // Objects with tool-like fields stay leaks even if they also carry another key.
        assert!(leaked_native_tools(r#"{"response":"ok","tool":"git_status","args":{}}"#));
        assert!(leaked_native_tools(r#"{"folder":"C:/repo","fetch":false}"#));
    }

    #[test]
    fn lenient_say_recovers_full_text_with_unescaped_inner_quotes_while_rejecting_truncation() {
        let with_quotes = "{\"say\":\"El agente dijo \"listo\" en T2\", \"calls\": [{\"tool\":";
        assert_eq!(lenient_say(with_quotes).as_deref(), Some("El agente dijo \"listo\" en T2"));
        let truncated = "{\"say\":\"Resumen corto: T0 y T1 ya están hechos";
        assert_eq!(lenient_say(truncated), None);
    }
}

/// Decided by Rust from the user's own words, never by the model: the model must not be able to
/// "hear a yes" that the user did not say.
pub fn parse_answer(text: &str) -> Answer {
    if text.trim() == crate::assistant::policy::MAX_PHRASE { return Answer::Phrase; }
    let cleaned: String = text.trim().to_lowercase().chars().filter(|c| !matches!(c, '¡' | '!' | '¿' | '?' | '.' | ',' | ';' | ':')).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    const YES: &[&str] = &["si", "sí", "dale", "ok", "okay", "okey", "ok dale", "okey dale", "dale ok", "vale", "hazlo", "hazlo ya", "confirmo", "adelante", "yes", "claro", "procede", "sí hazlo", "si hazlo", "sí por favor", "si por favor", "sí, hazlo"];
    const NO: &[&str] = &["no", "cancela", "cancelar", "olvídalo", "olvidalo", "no lo hagas", "mejor no", "para", "detente", "nada", "cancelalo", "cancélalo"];
    if YES.contains(&cleaned.as_str()) { Answer::Yes } else if NO.contains(&cleaned.as_str()) { Answer::No } else { Answer::Other }
}

/// Resolves which offered option (0-based index) `text` selects: either an exact label match or a short,
/// unambiguous ordinal reply in Spanish/English (e.g. «1», «la primera opción», «la segunda», «perdón, la primera opción»).
pub fn resolve_option_choice(text: &str, labels: &[String]) -> Option<usize> {
    if labels.is_empty() { return None; }
    let trimmed = text.trim();
    if let Some(pos) = labels.iter().position(|label| label == trimmed) {
        return Some(pos);
    }
    if trimmed.chars().count() > 48 { return None; }
    let folded: String = trimmed.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        c if matches!(c, '¡' | '!' | '¿' | '?' | '.' | ',' | ';' | ':' | '"' | '\'' | '«' | '»' | '(' | ')') => ' ',
        c => c,
    }).collect();
    let mut norm = folded.split_whitespace().collect::<Vec<_>>().join(" ");
    // Strip at most two leading conversational fillers («perdón, mejor la primera opción»).
    const PREFIXES: &[&str] = &[
        "perdon ", "disculpa ", "mejor ", "prefiero ", "elige ", "elijo ", "quiero ", "dame ",
        "vamos con ", "hagamos ", "usemos ", "usa ", "ir con ", "voy con ", "me quedo con ",
    ];
    for _ in 0..2 {
        let Some(rest) = PREFIXES.iter().find_map(|p| norm.strip_prefix(p)) else { break };
        norm = rest.to_owned();
    }
    let idx = match norm.as_str() {
        "1" | "la 1" | "el 1" | "opcion 1" | "la opcion 1" | "primera" | "la primera" | "primero" | "el primero"
        | "primera opcion" | "la primera opcion" | "opcion primera" | "first" | "first option" => 0,
        "2" | "la 2" | "el 2" | "opcion 2" | "la opcion 2" | "segunda" | "la segunda" | "segundo" | "el segundo"
        | "segunda opcion" | "la segunda opcion" | "opcion segunda" | "second" | "second option" => 1,
        "3" | "la 3" | "el 3" | "opcion 3" | "la opcion 3" | "tercera" | "la tercera" | "tercero" | "el tercero"
        | "tercera opcion" | "la tercera opcion" | "opcion tercera" | "third" | "third option" => 2,
        _ => return None,
    };
    (idx < labels.len()).then_some(idx)
}

/// A reply that printed a native call (DSML markup, an `<invoke>` with its `<parameter>`s, a tool tag) AND holds a valid
/// envelope that carries calls (T22: Claude wrote the markup again on the reminder retry, then «Perdón, corrijo el
/// formato» and a fenced envelope): the same reply cut down to that envelope's calls, with no say, options or tasks.
/// The calls are what the model meant to run and they take the usual gate (`dispatch_call`, confirmations, read-only access);
/// the reply's words are never kept, since a model that printed a call may believe it ran and describe results that never
/// existed (see `leaked_native_tools`). A reply whose envelope has only a say, or none, is not salvaged.
pub fn salvage_calls_after_markup(response: &str) -> Option<String> {
    let printed_call = DSML_MARKERS.iter().chain(TOOL_TAGS).any(|m| response.contains(m)) || prints_a_call(response);
    if !printed_call || !leaked_native_tools(response) { return None; }
    // The markup's own spans go first: an envelope inside a `<parameter>` is an argument of the printed call, never the
    // model's reply. Of the envelopes left, the LAST is the one that counts (the correction; an earlier one may be quoted).
    let rest = without_markup_spans(response);
    let mut last: Option<Reply> = None;
    let mut inside = 0;
    for at in envelope_starts(&rest) {
        if at < inside { continue; }
        if let Some(value) = crate::assistant::first_json_value(&rest[at..]) { inside = at + value.len(); }
        if let Some(found) = envelope_at(&rest[at..]) { last = Some(found); }
    }
    let calls: Vec<serde_json::Value> = last?.calls.into_iter()
        .map(|c| serde_json::json!({"tool": c.tool, "args": c.args})).collect();
    (!calls.is_empty()).then(|| serde_json::json!({"say": "", "calls": calls}).to_string())
}

/// `text` without its printed-call spans: `<invoke …</invoke>`, `<function_calls>…</function_calls>`,
/// `<tool_call>…</tool_call>` and DSML blocks, each from its opening to its closing tag, or to the end when never closed.
fn without_markup_spans(text: &str) -> String {
    const SPANS: [(&str, &str); 3] = [("<invoke", "</invoke>"), ("<function_calls>", "</function_calls>"), ("<tool_call>", "</tool_call>")];
    let mut out = text.to_owned();
    loop {
        let mut opens: Vec<(usize, &str)> = SPANS.iter().filter_map(|(o, c)| out.find(o).map(|at| (at, *c))).collect();
        opens.extend(DSML_MARKERS.iter().filter_map(|m| out.find(m).map(|at| (at, "</\u{FF5C}DSML\u{FF5C}"))));
        let Some(&(at, close)) = opens.iter().min_by_key(|(at, _)| *at) else { return out };
        let end = out[at..].find(close).map(|c| at + c + close.len())
            // A DSML closing tag ends at its `>`.
            .map(|e| if close.starts_with("</\u{FF5C}") { out[e..].find('>').map_or(out.len(), |g| e + g + 1) } else { e })
            .unwrap_or(out.len());
        out.replace_range(at..end, " ");
    }
}

#[cfg(test)]
mod option_choice_tests {
    use super::resolve_option_choice;

    #[test]
    fn resolves_exact_labels_and_spanish_ordinal_replies() {
        let labels = vec![
            "Lánzalo con Claude Code en lugar de Gentle Shell".to_owned(),
            "Esperaré a cerrar terminales y te aviso".to_owned(),
            "Muéstrame qué terminales tengo abiertas".to_owned(),
        ];
        assert_eq!(resolve_option_choice("Lánzalo con Claude Code en lugar de Gentle Shell", &labels), Some(0));
        assert_eq!(resolve_option_choice("la segunda opción", &labels), Some(1));
        assert_eq!(resolve_option_choice("perdón, la primera opción", &labels), Some(0));
        assert_eq!(resolve_option_choice("opción 3", &labels), Some(2));
        assert_eq!(resolve_option_choice("2", &labels), Some(1));
        assert_eq!(resolve_option_choice("mejor la primera", &labels), Some(0));
        assert_eq!(resolve_option_choice("iniciarlo en claude", &labels), None);
        assert_eq!(resolve_option_choice("quiero que me resumas las 3 ramas y me digas que hizo la primera opcion", &labels), None);
        // Out-of-range ordinal returns None.
        assert_eq!(resolve_option_choice("la tercera opción", &labels[..2]), None);
    }
}
