//! What a model reply left behind a question to the user.
//!
//! One question is open at a time, so a turn ends on the first call that asks. The action calls that came after it in
//! the same reply, and the actions the turn had left refused, wait here until that question is answered in time. A «no» or a
//! yes that went through lets the queue go on: each call is dispatched through the turn's own gates
//! (`Aether::dispatch_call`), so it is refused, asked and audited exactly as it would have been inside its turn. Being
//! queued authorizes nothing.
//!
//! The backlog belongs to the question it was kept behind (`Aether::question_identity`): the answer to any other
//! question never runs it. An answer after the question ran out, a message that is neither yes nor no, a new model turn, «parar todo», `forget` and a new or
//! compacted conversation drop it.
use super::several::{self, Added, Asked, Errand, Family, Several};
use super::*;
use std::collections::VecDeque;

/// Action calls queued from one reply. The ones past it are not dispatched from here: the model is told about them
/// when it goes on with the request, so it can call them again.
pub(super) const MAX_QUEUED: usize = 8;

/// Characters the ledger note of what was left gives to all its calls together.
const LEFT_CHARS: usize = 700;
const MAX_STEPS_QUEUED: usize = 8;
const TASK_CHARS: usize = 160;
/// Full clause budget kept for continuation prompts so long questions are not cut before the model reads them.
const STEP_FULL_CHARS: usize = 600;

#[derive(Clone, Copy, PartialEq, Eq)]
enum QuoteDelimiter {
    Char(char),
    Fence,
}

fn has_closing_single_quote(rest: &str) -> bool {
    let mut chars = rest.chars().peekable();
    let mut prev: Option<char> = None;
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if c == '\'' && !(prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)) {
            return true;
        }
        prev = Some(c);
    }
    false
}

/// Walks `text` tracking quoted spans (`«»`, `“”`, `‘’`, `"..."`, `'...'` excluding contractions/possessives,
/// inline `` `...` ``, and fenced ```` ```...``` ```` blocks). Calls `visit(byte_idx, ch, outside)`.
pub(super) fn scan_quotes(text: &str, mut visit: impl FnMut(usize, char, bool)) {
    let mut state: Option<QuoteDelimiter> = None;
    let mut prev: Option<char> = None;
    let mut iter = text.char_indices().peekable();
    while let Some((idx, c)) = iter.next() {
        let rest = &text[idx + c.len_utf8()..];
        if c == '`' && rest.starts_with("``") {
            visit(idx, c, false);
            if let Some((i2, c2)) = iter.next() { visit(i2, c2, false); }
            if let Some((i3, c3)) = iter.next() { visit(i3, c3, false); }
            while iter.peek().is_some_and(|&(_, ch)| ch == '`') {
                if let Some((inext, cnext)) = iter.next() { visit(inext, cnext, false); }
            }
            state = match state {
                Some(QuoteDelimiter::Fence) => None,
                None => Some(QuoteDelimiter::Fence),
                other => other,
            };
            prev = Some('`');
            continue;
        }
        let next = iter.peek().map(|&(_, ch)| ch);
        match state {
            Some(QuoteDelimiter::Fence) => visit(idx, c, false),
            Some(QuoteDelimiter::Char('\'')) => {
                visit(idx, c, false);
                if c == '\'' && !(prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)) {
                    state = None;
                }
            }
            Some(QuoteDelimiter::Char(close)) => {
                visit(idx, c, false);
                if c == close { state = None; }
            }
            None => {
                let opening = match c {
                    '«' => Some('»'),
                    '“' => Some('”'),
                    '‘' => Some('’'),
                    '"' | '`' => Some(c),
                    '\'' if !prev.is_some_and(char::is_alphanumeric)
                        && next.is_some_and(|n| !n.is_whitespace())
                        && has_closing_single_quote(rest) => Some('\''),
                    _ => None,
                };
                if let Some(close) = opening {
                    visit(idx, c, false);
                    state = Some(QuoteDelimiter::Char(close));
                } else {
                    visit(idx, c, true);
                }
            }
        }
        prev = Some(c);
    }
}

/// Sequence words inside quoted instructions or code are content of the enclosing step.
pub(super) fn request_words(request: &str) -> Vec<(usize, &str, bool)> {
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let mut any_outside = false;
    let mut started_outside = false;
    scan_quotes(request, |idx, c, outside| {
        if c.is_whitespace() {
            if let Some(from) = start.take() {
                words.push((from, &request[from..idx], started_outside && any_outside));
                any_outside = false;
                started_outside = false;
            }
        } else {
            if start.is_none() {
                start = Some(idx);
                started_outside = outside;
            }
            if outside { any_outside = true; }
        }
    });
    if let Some(from) = start {
        words.push((from, &request[from..], started_outside && any_outside));
    }
    words
}

enum RequestShape<'a> {
    Plain(&'a str),
    WithMaterial { instruction: &'a str },
    PastedDocument,
}

fn starts_with_numbered_item(text: &str) -> bool {
    let Some(first) = text.split_whitespace().next() else { return false };
    first.strip_suffix('.').or_else(|| first.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn starts_with_sequence_marker(text: &str) -> bool {
    let lower = text.trim_start().to_lowercase();
    let mut words = lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    let second = words.next().unwrap_or("");
    let third = words.next().unwrap_or("");
    if matches!(first, "y" | "and") {
        return matches!(second, "luego" | "después" | "despues" | "finalmente" | "then" | "finally")
            || matches!((second, third), ("a", "continuación" | "continuacion") | ("por", "último" | "ultimo") | ("after", "that"));
    }
    matches!(first, "luego" | "después" | "despues" | "finalmente" | "then" | "finally")
        || matches!((first, second), ("a", "continuación" | "continuacion") | ("por", "último" | "ultimo") | ("after", "that"))
}

fn starts_with_sequence_or_list_marker(text: &str) -> bool {
    if starts_with_numbered_item(text) || starts_with_sequence_marker(text) { return true; }
    let lower = text.trim_start().to_lowercase();
    let mut words = lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    let second = words.next().unwrap_or("");
    matches!(first,
        "y" | "and" | "pero" | "but" | "however" | "aunque"
        | "también" | "tambien" | "además" | "ademas" | "aparte" | "also" | "besides" | "btw"
    ) || matches!((first, second), ("sin", "embargo") | ("por", "cierto") | ("otra", "cosa") | ("by", "the"))
}

fn has_material_cue(text: &str) -> bool {
    let lower = text.to_lowercase();
    for phrase in [
        "aquí tienes", "aqui tienes", "acá tienes", "aca tienes", "aquí está", "aqui esta", "aquí va", "aqui va",
        "te paso", "te dejo", "te pego", "te comparto", "te mando", "te envío", "te envio", "te copio",
        "toda la data", "la data", "esta data", "estos datos", "los datos", "esta info",
        "esta información", "esta informacion", "este texto", "el texto", "este documento", "el documento",
        "este doc", "este correo", "este email", "este mail", "este mensaje", "este log", "estos logs",
        "este error", "este stack", "este código", "este codigo", "estos requisitos", "estas reglas",
        "las bases", "este artículo", "este articulo", "este post", "esta página", "esta pagina",
        "este json", "este yaml", "este html", "este diff", "esta conversación", "esta conversacion",
        "este transcript", "con la siguiente misión", "con la siguiente mision", "con esta misión",
        "con esta mision", "con esta tarea", "con este brief", "con estos requisitos", "con estas instrucciones",
        "la siguiente misión", "la siguiente mision",
        "lee esto", "revisa esto", "mira esto", "checa esto", "chequea esto",
        "qué opinas de esto", "que opinas de esto", "opina sobre esto", "de qué trata", "de que trata",
        "todo esto", "lo de arriba",
        "here is", "here's", "here are", "attached is", "below is", "pasted below",
        "the following text", "the following document", "the following data", "the following log",
        "the following error", "the following code", "the following requirements",
        "this text", "this document", "this doc", "this email", "this message", "this log",
        "this error", "this code", "these requirements", "these rules", "this article",
        "read this", "review this", "check this", "look at this", "what do you think of this",
        "with this brief", "with these requirements", "with the following requirements",
        "above text", "the above", "tl;dr",
    ] {
        if lower.contains(phrase) { return true; }
    }
    lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).any(|w| {
        matches!(w,
            "resume" | "resúmeme" | "resumeme" | "resúmelo" | "resumelo" | "resúmemelo" | "resumemelo"
            | "resumir" | "resumen" | "síntesis" | "sintesis"
            | "explica" | "explícame" | "explicame" | "explícamelo" | "explicamelo" | "explicar"
            | "analiza" | "analízame" | "analizame" | "analízalo" | "analizalo" | "analizar"
            | "traduce" | "tradúceme" | "traduceme" | "tradúcelo" | "traducelo" | "traducir"
            | "reescribe" | "reescribir" | "parafrasea" | "formatea" | "extrae" | "extraer"
            | "summarize" | "summarise" | "summary" | "tldr" | "explain" | "analyze" | "analyse"
            | "translate" | "rewrite" | "paraphrase" | "proofread" | "reformat" | "extract" | "condense" | "digest"
        )
    })
}

fn is_bullet_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    ["- ", "* ", "• ", "◦ ", "▪ "].iter().any(|p| trimmed.starts_with(p))
}

fn is_doc_label_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    let lower = trimmed.to_lowercase();
    trimmed.starts_with("# ") || trimmed.starts_with("## ") || trimmed.starts_with("### ")
        || ["note:", "nota:", "important:", "warning:", "tip:", "category ", "example:", "title:",
            "subject:", "from:", "date:", "error:", "info ", "warn ", "traceback", "what to "]
            .iter().any(|p| lower.starts_with(p))
}

fn count_unquoted_sentences(text: &str) -> usize {
    let words = request_words(text);
    words.iter().filter(|&&(_, w, outside)| outside && w.ends_with(['.', '?', '!'])).count()
}

fn has_strong_document_structure(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if text.contains("```") { return true; }
    if lines.iter().any(|l| is_doc_label_line(l)) { return true; }
    if lines.iter().filter(|l| is_bullet_line(l)).count() >= 2 { return true; }
    if lines.iter().filter(|l| l.starts_with("> ")).count() >= 2 { return true; }
    if (text.contains("\n\n") || text.contains("\r\n\r\n")) && text.chars().count() >= 200 { return true; }
    false
}

fn looks_like_pasted_material(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() { return false; }
    let lines: Vec<&str> = trimmed.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() >= 2 && lines.iter().skip(1).any(|l| starts_with_sequence_marker(l) || starts_with_numbered_item(l)) {
        if !has_strong_document_structure(trimmed) { return false; }
    }
    if has_strong_document_structure(trimmed) { return true; }
    let chars = trimmed.chars().count();
    let sentences = count_unquoted_sentences(trimmed);
    (chars >= 180 && (sentences >= 2 || lines.len() >= 2)) || (lines.len() >= 3 && chars >= 100)
}

fn find_material_colon(request: &str) -> Option<usize> {
    let mut found = None;
    scan_quotes(request, |idx, c, outside| {
        if found.is_none() && outside && c == ':' {
            let after = &request[idx + 1..];
            if after.chars().next().is_some_and(char::is_whitespace) {
                found = Some(idx);
            }
        }
    });
    let idx = found?;
    let head = request[..idx].trim();
    if head.is_empty() || head.contains('\n') || head.chars().count() > 240 {
        return None;
    }
    Some(idx)
}

fn classify_request_shape(request: &str) -> RequestShape<'_> {
    let trimmed = request.trim();
    if trimmed.is_empty() { return RequestShape::Plain(trimmed); }

    // 1. Single-line instruction lead-in followed by `:` + attached material.
    if let Some(colon) = find_material_colon(trimmed) {
        let head = trimmed[..colon].trim();
        let tail = trimmed[colon + 1..].trim();
        if !head.is_empty() && !tail.is_empty() {
            let sequenced_tail = !has_strong_document_structure(tail) && starts_with_sequence_or_list_marker(tail);
            let short_inline_launch = !tail.contains('\n')
                && tail.chars().count() < 120
                && explicit_chain_launches_raw(tail) > 0;
            if !sequenced_tail && !short_inline_launch && (has_material_cue(head) || looks_like_pasted_material(tail)) {
                return RequestShape::WithMaterial { instruction: head };
            }
        }
    }

    // 2. Instruction line followed by newline(s) + pasted block (without colon).
    if let Some((first_line, rest)) = trimmed.split_once('\n') {
        let head = first_line.trim();
        let tail = rest.trim();
        if !head.is_empty() && !tail.is_empty()
            && head.chars().count() <= 240
            && !starts_with_numbered_item(head)
            && !starts_with_sequence_or_list_marker(tail)
            && (has_material_cue(head) || looks_like_pasted_material(tail))
        {
            return RequestShape::WithMaterial { instruction: head };
        }
    }

    // 3. Pasted block followed by a short trailing instruction paragraph/line.
    if let Some(split_pos) = trimmed.rfind("\n\n").or_else(|| trimmed.rfind('\n')) {
        let head_block = trimmed[..split_pos].trim();
        let tail_line = trimmed[split_pos..].trim();
        if !head_block.is_empty() && !tail_line.is_empty()
            && !tail_line.contains('\n')
            && tail_line.chars().count() <= 220
            && !starts_with_sequence_or_list_marker(tail_line)
            && has_material_cue(tail_line)
            && looks_like_pasted_material(head_block)
        {
            return RequestShape::WithMaterial { instruction: tail_line };
        }
    }

    // 4. Bare pasted multi-line document with structural markers and no explicit sequence lines.
    let lines: Vec<&str> = trimmed.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() >= 3
        && !starts_with_numbered_item(lines[0])
        && !lines.iter().skip(1).any(|l| starts_with_sequence_marker(l))
        && has_strong_document_structure(trimmed)
    {
        return RequestShape::PastedDocument;
    }

    RequestShape::Plain(trimmed)
}

/// What the user tells AETHER to do, without the material pasted with it. `None`: all of it is a document.
pub(super) fn instruction(request: &str) -> Option<&str> {
    match classify_request_shape(request) {
        RequestShape::Plain(text) | RequestShape::WithMaterial { instruction: text } => Some(text),
        RequestShape::PastedDocument => None,
    }
}

/// Only explicit sequence markers divide a request; numbers elsewhere (such as «crea 2 agentes») do not.
pub(super) fn split_chained_request(request: &str) -> Vec<String> {
    match classify_request_shape(request) {
        RequestShape::Plain(text) => split_chained_request_raw(text),
        RequestShape::WithMaterial { instruction } => {
            let parts = split_chained_request_raw(instruction);
            if parts.len() > 1 {
                parts
            } else {
                let whole = clean_clause(request);
                if whole.is_empty() { Vec::new() } else { vec![whole.to_owned()] }
            }
        }
        RequestShape::PastedDocument => {
            let whole = clean_clause(request);
            if whole.is_empty() { Vec::new() } else { vec![whole.to_owned()] }
        }
    }
}

fn split_chained_request_raw(request: &str) -> Vec<String> {
    fn clause(text: &str) -> &str {
        text.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '.'))
    }
    let words = request_words(request);
    let mut numbered = Vec::new();
    let mut expected = 1;
    for &(start, word, outside) in &words {
        if !outside { continue; }
        let marker = word.strip_suffix(')').or_else(|| word.strip_suffix('.'));
        if marker.and_then(|n| n.parse::<usize>().ok()) == Some(expected)
            && (expected != 1 || start == 0 || request[..start].trim().is_empty() || request[..start].trim_end().ends_with(':'))
        {
            numbered.push((start, start + word.len()));
            expected += 1;
        }
    }
    if numbered.len() > 1 {
        let parts: Vec<_> = numbered.iter().enumerate().map(|(i, &(_, from))| {
            clause(&request[from..numbered.get(i + 1).map_or(request.len(), |&(to, _)| to)])
        }).collect();
        if parts.iter().all(|p| !p.is_empty()) { return parts.into_iter().map(str::to_owned).collect(); }
    }

    let token = |i: usize| words.get(i).filter(|&&(_, _, outside)| outside)
        .map_or_else(String::new, |&(_, w, _)| clause(w).to_lowercase());
    let mut parts = Vec::new();
    let mut from = 0;
    let mut i = 0;
    while i < words.len() {
        let first = token(i);
        // A conjunction belongs to the marker only when adjacent: «haz Y, luego…» keeps Y in its clause.
        let spanish_conjunction = first == "y" && words[i].1.eq_ignore_ascii_case("y");
        let conjunction = spanish_conjunction || (first == "and" && words[i].1.eq_ignore_ascii_case("and"));
        let marker = if conjunction { i + 1 } else { i };
        let head = if conjunction { token(marker) } else { first };
        let next = token(marker + 1);
        let width = match (head.as_str(), next.as_str()) {
            ("después" | "despues" | "luego", "de") => 0,
            ("a", "continuación" | "continuacion") | ("por", "último" | "ultimo") | ("after", "that") => 2,
            ("luego" | "después" | "despues" | "finalmente" | "then" | "finally", _) => 1,
            _ => 0,
        };
        if width != 0 && marker + width < words.len() {
            let (end, word, _) = words[marker + width - 1];
            let prefix = request[from..words[i].0].trim_end();
            let after = token(marker + width);
            // In “añade después el hash”, the adverb separates a verb from its
            // object. A dangling “el hash” would nudge a second model run after
            // a successful read. Keep explicit “y después” and comma boundaries.
            let field = !conjunction && i > 0
                && matches!(head.as_str(), "después" | "despues" | "luego" | "finalmente")
                && matches!(after.as_str(), "el" | "la" | "los" | "las" | "un" | "una" | "su" | "sus")
                && matches!(words[i - 1].1.to_lowercase().as_str(),
                    "añade" | "agrega" | "incluye" | "adjunta" | "muestra" | "indica" | "pon" | "devuelve");
            // An adverb in a feature description is not a new instruction. In particular, «al darle»,
            // «se muestren» and «que estén» introduce dependent clauses, and «poder seleccionar X y luego
            // seleccionar Y» coordinates two infinitives. Leave punctuated infinitive requests alone.
            // Nor is one inside its clause: «no quiero que luego en el chat me pregunte» says a single thing.
            let inside = !conjunction && i > 0 && words[i - 1].1.eq_ignore_ascii_case("que");
            let descriptive = matches!(head.as_str(), "luego" | "después" | "despues" | "finalmente" | "a" | "por")
                && (inside || matches!(after.as_str(), "al" | "se" | "que")
                    || (spanish_conjunction && !prefix.ends_with([',', ';', ':', '.', '!', '?'])
                        && ["ar", "er", "ir"].iter().any(|ending| after.ends_with(ending))));
            let before = clause(prefix);
            if field || descriptive {
                i = marker + width;
                continue;
            }
            // «Y por último, lanza un agente»: nothing comes before it, and that «y» is no step.
            if !before.is_empty() || conjunction {
                if !before.is_empty() { parts.push(before.to_owned()); }
                from = end + word.len();
                i = marker + width;
                continue;
            }
        }
        i += 1;
    }
    let tail = clause(&request[from..]);
    if !tail.is_empty() { parts.push(tail.to_owned()); }
    parts
}

fn count_explicit_launches(steps: &[String]) -> usize {
    steps.iter().filter(|step| {
        let lower = step.to_lowercase();
        let mut words = lower.split(|c: char| !c.is_alphabetic() && c != '-').filter(|word| !word.is_empty());
        if !matches!(words.next(), Some("lanza" | "inicia" | "crea" | "abre" | "arranca" | "start" | "launch" | "create" | "spawn" | "dispatch")) {
            return false;
        }
        let object = words.find(|word| !matches!(*word, "un" | "una" | "el" | "la" | "otro" | "otra" | "a" | "an" | "the" | "another"));
        matches!(object, Some("agente" | "misión" | "mision" | "agent" | "mission" | "claude" | "codex" | "agy" | "opencode" | "gentle-shell"))
    }).count()
}

fn explicit_chain_launches_raw(request: &str) -> usize {
    count_explicit_launches(&split_chained_request_raw(request))
}

/// Only the user's own explicit launch clauses can justify extra launches after a chain nudge.
pub(super) fn explicit_chain_launches(request: &str) -> usize {
    count_explicit_launches(&split_chained_request(request))
}

/// The steps a model lists as left, one for each order and without the ones that are nobody's work (`plan_steps`).
pub(super) fn clean_steps(items: impl IntoIterator<Item = String>) -> Vec<String> {
    items.into_iter().flat_map(|item| plan_steps::orders_of(&item)).map(|order| step_label(&order))
        .filter(|label| !label.is_empty() && !plan_steps::is_no_work(label)).take(MAX_STEPS_QUEUED).collect()
}

fn step_label(item: &str) -> String { clean(item, TASK_CHARS).trim().to_owned() }

fn step_full(item: &str) -> String { clean(item, STEP_FULL_CHARS).trim().to_owned() }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepKind {
    Action,
    Read,
    Reply,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanStep {
    pub(super) text: String,
    pub(super) kind: StepKind,
    /// What its words ask of agents: one call does not attend a step for several.
    agents: Option<Asked>,
    /// All the request asks, in a single clause: no plan until a call attends it, so a turn that makes none is as before.
    latent: bool,
    /// The call it already was, when its question was closed by another message: only the same errand attends it.
    was: Option<Errand>,
    /// Left by an earlier message: no part of the plan until one of these is asked for again.
    waits: Option<Arc<Waits>>,
    /// The model wrote it in its own list of what is left, and it was not read in the user's words.
    listed: Option<Listed>,
    /// The user typed something more after asking for it, which may take it back (`PlanTracker::amend`).
    amended: bool,
}

/// When the model listed a step. Its list leaves out what it is calling, so coming next does not make a step the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listed {
    /// In the message still under way.
    Now,
    /// Just before, in an engine that does not say where a message ends: its next action may be the one left out.
    Fresh,
    /// Earlier in this turn.
    ThisTurn,
    /// In an earlier turn, so it is about what is called now.
    Before,
}

/// What wakes the steps of a closed question, and whether it already did.
#[derive(Debug)]
struct Waits {
    errands: Vec<Errand>,
    woken: AtomicBool,
    /// The last message orders something of agents itself, so a call for one of them is not the old one for everybody.
    ordered: AtomicBool,
}

impl Waits {
    fn wakes(&self, call: &Call) -> bool {
        self.errands.iter().any(|errand| errand.is(call) || (!self.ordered.load(Ordering::SeqCst) && errand.covers(call)))
    }
}

impl PartialEq for Waits { fn eq(&self, other: &Self) -> bool { std::ptr::eq(self, other) } }
impl Eq for Waits {}

impl PlanStep {
    fn of(text: String, kind: StepKind, agents: Option<Asked>) -> Self { Self { text, kind, agents, latent: false, was: None, waits: None, listed: None, amended: false } }

    /// A call that was never answered, for the model to make again.
    fn again(call: &Call) -> Self {
        Self { was: Some(Errand::of(call, call_text(call, STEP_FULL_CHARS))), ..Self::of(call_label(call), StepKind::Action, None) }
    }

    /// Whether an order of agents takes it with it: who does the work, or what comes after them.
    fn is_of_an_order(&self) -> bool { self.agents.is_some() || super::orders::chat::is_part(&self.text) }

    /// Whether it is part of the plan now.
    pub(super) fn shown(&self) -> bool { !self.latent && self.waits.is_none() }

    pub(super) fn new(item: &str) -> Option<Self> {
        let text = step_full(item);
        if text.is_empty() { return None; }
        let kind = classify_step(&text);
        let agents = if kind == StepKind::Action { several::asks(&text).into_iter().next().map(|(_, asked)| asked) } else { None };
        // «Actualiza las dependencias en los 3 proyectos» is done by any action.
        let agents = agents.filter(|asked| !matches!(asked, Asked::Several(several) if several.is_loose()));
        Some(Self::of(text, kind, agents))
    }

    /// A clause that asks agents for two things («lanza uno en A y mata el de B») is two steps.
    fn split(self) -> Vec<Self> {
        if self.kind != StepKind::Action { return vec![self]; }
        let asks = several::asks(&self.text);
        if asks.len() < 2 { return vec![self]; }
        asks.into_iter().map(|(text, asked)| Self::of(text, StepKind::Action, Some(asked))).collect()
    }

    /// What the only clause of a request asks of agents, when one call cannot attend it all.
    fn latent(request: &str) -> Vec<Self> {
        let asks = agent_orders(request);
        if asks.len() < 2 && !matches!(asks.first(), Some((_, Asked::Several(_)))) { return Vec::new(); }
        asks.into_iter().take(MAX_STEPS_QUEUED).map(|(text, asked)| Self { latent: true, ..Self::of(step_full(&text), StepKind::Action, Some(asked)) }).collect()
    }

    /// The kind of order for agents it is, when it is one.
    fn order(&self) -> Option<Option<Family>> {
        match &self.was { Some(was) => was.family().map(Some), None => self.agents.as_ref().map(Asked::family) }
    }

    fn several(&self) -> Option<&Several> {
        match &self.agents { Some(Asked::Several(several)) => Some(several), _ => None }
    }

    fn several_mut(&mut self) -> Option<&mut Several> {
        match &mut self.agents { Some(Asked::Several(several)) => Some(several), _ => None }
    }

    /// Whether `call` can be what this action step asks for.
    fn may(&self, call: &Call) -> bool {
        if let Some(was) = &self.was { return was.is(call); }
        let family = Family::of(&call.tool);
        match (&self.agents, self.listed) {
            // «Lanzar los otros 2 agentes»: none of the ones called in the turn of the list is one of these.
            (Some(Asked::Several(several)), listed) => several.takes(call) && (matches!(listed, None | Some(Listed::Before)) || !plan_steps::asks_more(&self.text)),
            (_, Some(listed)) => plan_steps::may_be(&self.text, call, matches!(listed, Listed::Now | Listed::Fresh)),
            (Some(asked), None) => family.map_or(!self.latent, |family| asked.fits(family)),
            (None, None) => true,
        }
    }

    /// Whether `call` can be this step and not a second one for a target that already had its own: «diles que hagan commit, y
    /// luego dile al de A que pare».
    fn is_free_for(&self, call: &Call) -> bool {
        self.kind == StepKind::Action && self.may(call) && !self.several().is_some_and(|several| several.had(call))
    }

    /// How many calls it still needs.
    fn left(&self) -> usize { self.several().map_or(1, Several::missing) }

    /// How many of its agents had no call yet, after others of them did.
    fn owed(&self) -> usize { self.several().map_or(0, Several::owed) }

    pub(super) fn label(&self) -> String {
        let progress = clean(&self.several().map(Several::progress).unwrap_or_default(), TASK_CHARS / 2);
        if progress.is_empty() { return step_label(&self.text); }
        format!("{} ({progress})", clean(&self.text, TASK_CHARS - progress.chars().count() - 3).trim())
    }

    /// The whole step for the model, with what is done of it.
    fn full(&self) -> String {
        if let Some(was) = &self.was { return was.call.clone(); }
        let progress = self.several().map(Several::progress).unwrap_or_default();
        if progress.is_empty() { self.text.clone() } else { format!("{} ({progress})", self.text) }
    }
}

/// What the user's own words, not the material pasted with them, ask of agents.
fn agent_orders(request: &str) -> Vec<(String, Asked)> {
    let words: String = match classify_request_shape(request) {
        RequestShape::Plain(text) | RequestShape::WithMaterial { instruction: text } => text.chars().take(STEP_FULL_CHARS).collect(),
        RequestShape::PastedDocument => return Vec::new(),
    };
    several::asks(&words)
}

fn clean_clause(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '.'))
}

fn first_word_lower(text: &str) -> String {
    text.trim_start_matches(|c: char| !c.is_alphabetic())
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("")
        .to_lowercase()
}

fn has_unquoted_question_mark(text: &str) -> bool {
    let mut found = false;
    scan_quotes(text, |_, c, outside| {
        if outside && c == '?' { found = true; }
    });
    found
}

/// Strip leading discourse and conversational openers («hola», «por favor», «solo», «aparte», «también», …) when classifying intent.
fn strip_discourse_openers(text: &str) -> &str {
    let mut cur = clean_clause(text);
    loop {
        let lower = cur.to_lowercase();
        let mut stripped = None;
        for prefix in [
            "antes de nada", "antes que nada", "antes de eso", "first of all", "by the way", "before that",
            "por cierto", "otra cosa", "por favor", "me gusta", "qué bien", "que bien",
            "solo", "sólo", "antes", "aparte", "también", "tambien", "además", "ademas",
            "primero", "hola", "buenas", "oye", "hey", "hi", "hello", "please",
            "genial", "perfecto", "bueno", "vale", "dale", "okay", "ok", "claro", "bien", "listo",
            "just", "also", "besides", "btw", "first",
        ] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                if rest.is_empty() || rest.starts_with(|c: char| !c.is_alphabetic()) {
                    let next = clean_clause(&cur[prefix.len()..]);
                    if !next.is_empty() {
                        stripped = Some(next);
                        break;
                    }
                }
            }
        }
        match stripped {
            Some(next) => cur = next,
            None => return cur,
        }
    }
}

fn is_action_verb_word(word: &str) -> bool {
    matches!(word,
        "crea" | "crear" | "creas" | "lanza" | "lanzar" | "lanzas"
        | "inicia" | "iniciar" | "inicias" | "despacha" | "despachar"
        | "arranca" | "arrancar" | "abre" | "abrir" | "genera" | "generar" | "generas"
        | "borra" | "borrar" | "elimina" | "eliminar" | "oculta" | "ocultar"
        | "edita" | "editar" | "modifica" | "modificar" | "corrige" | "corregir"
        | "cambia" | "cambiar" | "arregla" | "arreglar" | "actualiza" | "actualizar"
        | "quita" | "quitar" | "haz" | "hacer" | "escribe" | "escribir" | "aplica" | "aplicar"
        | "reinicia" | "reiniciar" | "manda" | "mandar"
        | "ejecuta" | "ejecutar" | "corre" | "correr" | "detén" | "deten" | "detener"
        | "para" | "parar" | "envía" | "envia" | "enviar" | "dile" | "pon" | "deja"
        | "encarga" | "encárgale" | "encargale" | "mergea" | "integra" | "publica"
        | "start" | "launch" | "create" | "spawn" | "dispatch" | "open"
        | "delete" | "hide" | "edit" | "fix" | "run" | "stop" | "send" | "merge" | "push"
        | "change" | "update" | "remove" | "write" | "apply" | "restart"
    )
}

/// Strictly imperative action opener (never infinitive or subjunctive inside a single task brief,
/// and never the Spanish preposition «para qué / para hacer»).
fn is_action_imperative(text: &str) -> bool {
    let trimmed = strip_discourse_openers(text);
    let lower = trimmed.to_lowercase();
    let mut words = lower.split(|c: char| !c.is_alphabetic() && c != '\'').filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    if first == "para" {
        return matches!(words.next(), Some("el" | "la" | "los" | "las" | "todo" | "al" | "ese" | "esa" | "este" | "esta"));
    }
    matches!(first,
        "crea" | "lanza" | "inicia" | "despacha" | "arranca" | "abre" | "genera"
        | "borra" | "elimina" | "oculta" | "edita" | "modifica" | "corrige"
        | "cambia" | "arregla" | "actualiza" | "quita"
        | "haz" | "escribe" | "aplica" | "reinicia" | "manda"
        | "ejecuta" | "corre" | "detén" | "deten" | "envía" | "envia" | "dile"
        | "pon" | "deja" | "encarga" | "encárgale" | "encargale" | "mergea" | "integra" | "publica"
        | "start" | "launch" | "create" | "spawn" | "dispatch" | "open"
        | "delete" | "hide" | "edit" | "fix" | "run" | "stop" | "send" | "merge" | "push"
        | "change" | "update" | "remove" | "write" | "apply" | "restart"
    )
}

fn is_explicit_action_clause(clause: &str) -> bool {
    is_action_imperative(clause) || is_polite_action_question(clause)
}

/// Strictly imperative read verb (excludes infinitives «revisar» and subjunctives «revise» that belong to an agent brief).
fn is_imperative_read(text: &str) -> bool {
    let trimmed = strip_discourse_openers(text);
    let first = first_word_lower(trimmed);
    matches!(first.as_str(),
        "revisa" | "lee" | "mira" | "comprueba" | "verifica" | "busca"
        | "lista" | "muestra" | "inspecciona" | "checa" | "chequea"
        | "check" | "read" | "inspect" | "list" | "show" | "search" | "find" | "review" | "view"
    )
}

/// A polite or chained question asking to perform one action («¿puedes crear un agente para X?»,
/// «creas un agente para arreglarlo?») is an Action step, not a separate consultation.
fn is_polite_action_question(clause: &str) -> bool {
    let lower = strip_discourse_openers(clause).trim_start_matches('¿').trim().to_lowercase();
    let mut words = lower.split(|c: char| !c.is_alphabetic() && c != '\'').filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    if is_action_verb_word(first) {
        // Spanish preposition «para» («¿para qué sirve X?») is not imperative «para» (stop).
        return first != "para"
            || matches!(words.next(), Some("el" | "la" | "los" | "las" | "todo" | "al" | "ese" | "esa" | "este" | "esta"));
    }
    match first {
        "puedes" | "podrías" | "podrias" | "pueden" | "me" => {
            words.next().is_some_and(is_action_verb_word)
        }
        "can" | "could" | "would" => {
            matches!(words.next(), Some("you")) && words.next().is_some_and(is_action_verb_word)
        }
        _ => false,
    }
}

/// A request for prose/consultation is not an action slot. In particular a queued tool cannot
/// satisfy it, and answering it must not let the model repeat the approved call.
fn reply_step(step: &str) -> bool {
    if is_polite_action_question(step) { return false; }
    if has_unquoted_question_mark(step) { return true; }
    let trimmed = strip_discourse_openers(step);
    let lower = trimmed.to_lowercase();
    if lower.starts_with('¿') { return true; }
    for phrase in [
        "una consulta", "una pregunta", "una duda", "mi duda", "tengo una duda", "tengo una pregunta",
        "otra consulta", "otra pregunta", "one question", "quick question", "a question",
        "quiero saber", "necesito saber", "me gustaría saber", "me gustaria saber",
        "necesito alternativas", "necesito ideas", "want to know", "need to know", "let me know",
        "puedes decirme", "puedes explicarme", "podrías decirme", "podrías explicarme",
        "podrias decirme", "podrias explicarme", "can you tell", "could you tell",
        "can you explain", "could you explain", "do you know",
    ] {
        if let Some(rest) = lower.strip_prefix(phrase) {
            if rest.is_empty() || rest.starts_with(|c: char| !c.is_alphabetic()) { return true; }
        }
    }
    let mut words = lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    let second = words.next().unwrap_or("");
    matches!(first,
        "dame" | "dime" | "dar" | "decir" | "decirme" | "cuéntame" | "cuentame"
        | "explícame" | "explicame" | "explícamelo" | "explicamelo" | "explica" | "explicar"
        | "propón" | "propon" | "proponer" | "sugiere" | "sugerir" | "recomiéndame" | "recomiendame"
        | "responde" | "responder" | "contesta" | "contestar"
        | "resume" | "resumir" | "resúmeme" | "resumeme" | "resúmelo" | "resumelo" | "resúmemelo" | "resumemelo"
        | "traduce" | "traducir" | "tradúceme" | "traduceme" | "tradúcelo" | "traducelo"
        | "describe" | "describir" | "compara" | "comparar" | "analiza" | "analizar"
        | "evalúa" | "evalua" | "evaluar" | "opina" | "opinar" | "piensa" | "pensar"
        | "comenta" | "comentar" | "coméntame" | "comentame" | "detalla" | "detallar" | "detállame" | "detallame"
        | "indica" | "indicar" | "indícame" | "indicame"
        | "contéstame" | "contestame" | "aclárame" | "aclarame" | "aclara" | "confírmame" | "confirmame"
        | "explain" | "suggest" | "recommend" | "summarize" | "summarise" | "translate"
        | "answer" | "reply" | "tell" | "give" | "share" | "brainstorm" | "compare" | "analyze" | "analyse" | "clarify"
        | "qué" | "cuál" | "cual" | "cuáles" | "cuales" | "cómo" | "cuánto" | "cuanto" | "cuánta" | "cuanta" | "cuántos" | "cuantos"
        | "dónde" | "donde" | "what" | "which" | "how" | "why" | "where" | "when" | "who"
    ) || matches!((first, second),
        ("por", "qué" | "que")
        | ("que", "tanto" | "tanta" | "opinas" | "pasa" | "riesgos" | "alternativas" | "opciones" | "significa" | "limite" | "límite" | "diferencia")
        | ("como", "funciona" | "hace" | "va" | "ves")
    )
}

pub(super) fn classify_step(clause: &str) -> StepKind {
    // The first half of «¿puedes matar todos los agentes y decirme X?», whose mark went with the second, and «tell the one in
    // A to stop», which is not «tell me».
    let order = (clause.starts_with('¿') || first_word_lower(clause) == "tell") && !has_unquoted_question_mark(clause) && !several::asks(clause).is_empty();
    if reply_step(clause) && !order { StepKind::Reply }
    else if is_read_clause(clause) { StepKind::Read }
    else { StepKind::Action }
}

/// Whether `word` opens a request of its own: an action, a read or an answer.
pub(super) fn asks_something(word: &str) -> bool { is_action_imperative(word) || is_imperative_read(word) || reply_step(word) }

/// Returns only the immediate clause starting at `words[start_idx]`, stopping at the first unquoted
/// sentence boundary or newline so a distant `?` later in the text never poisons earlier sentences.
fn immediate_clause<'a>(chunk: &'a str, words: &[(usize, &'a str, bool)], start_idx: usize) -> &'a str {
    let from = words[start_idx].0;
    let mut end = chunk.len();
    for j in start_idx..words.len() {
        let (w_start, word, outside) = words[j];
        let w_end = w_start + word.len();
        if outside && word.ends_with(['.', ';', '!', '?']) {
            end = w_end;
            break;
        }
        if let Some(&(next_start, _, _)) = words.get(j + 1) {
            if chunk[w_end..next_start].contains('\n') {
                end = w_end;
                break;
            }
        }
    }
    clean_clause(&chunk[from..end])
}

/// What `rest` adds to the clause before the «y»: the mark at the end closes the polite question that was already open.
/// `over`: that clause is an order for agents, whatever its verb (`several::is_over`).
fn added(before: &str, rest: &str, over: bool) -> Added {
    let before = [" y", " and"].iter().find_map(|and| before.strip_suffix(and)).unwrap_or(before);
    let open = !is_action_imperative(before) && (is_polite_action_question(before) || asks_politely(before));
    if (open || over) && !has_unquoted_question_mark(before) { several::added(before, rest.trim_end_matches('?')) } else { Added::Question }
}

/// «¿Me dejas un agente en A», «¿puedes poner uno en A»: an order for agents in the first half of a question, whatever its verb.
fn asks_politely(before: &str) -> bool { before.starts_with('¿') && !has_unquoted_question_mark(before) && !several::asks(before).is_empty() }

/// Split a single non-sequenced chunk only at genuine unquoted multi-intent boundaries
/// (never inside quotes, never noun coordinations like «el menú y la barra», never feature descriptions like T9).
fn split_compound_chunk(chunk: &str) -> Vec<String> {
    let words = request_words(chunk);
    if words.len() < 3 {
        let trimmed = clean_clause(chunk);
        return if trimmed.is_empty() { Vec::new() } else { vec![trimmed.to_owned()] };
    }
    let word_lower = |i: usize| words.get(i).filter(|&&(_, _, outside)| outside)
        .map_or_else(String::new, |&(_, w, _)| clean_clause(w).to_lowercase());
    let mut parts = Vec::new();
    let mut from = 0usize;
    // An order does not turn into a question for sharing the mark of the first one: «¿puedes lanzar uno en A y cerrar el de B?».
    let mut order = false;
    let unmarked = |part: &str, order: bool| if order { part.trim_end_matches('?').to_owned() } else { part.to_owned() };
    let mut i = 1usize;
    while i < words.len() {
        let (start, _, outside) = words[i];
        if !outside {
            i += 1;
            continue;
        }
        let prev = words[i - 1];
        let prev_ended_q = prev.2 && prev.1.ends_with('?');
        let prev_ended_sent = prev.2 && prev.1.ends_with(['.', ';', '!', '?']);
        let w = word_lower(i);
        let next = word_lower(i + 1);

        // Case 1: Question followed by an independent action or read imperative.
        // Trailing explanation after '?' (e.g. "por que siento que es poquisimo") stays attached to the question.
        if prev_ended_q {
            let skip_conj = matches!(w.as_str(), "y" | "and" | "pero" | "but") && i + 1 < words.len() && words[i + 1].2;
            let tail_idx = if skip_conj { i + 1 } else { i };
            let next_clause = immediate_clause(chunk, &words, tail_idx);
            let before = clean_clause(&chunk[from..start]);
            if !before.is_empty() && !next_clause.is_empty() && (is_action_imperative(next_clause) || is_imperative_read(next_clause)) {
                parts.push(unmarked(before, std::mem::take(&mut order)));
                from = words[tail_idx].0;
                i = tail_idx + 1;
                continue;
            }
        }

        // Case 2: Unquoted discourse/conjunction pivot or sentence boundary.
        let (pivot_width, drop_pivot) = match (w.as_str(), next.as_str()) {
            ("sin", "embargo") => (2, true),
            ("por", "cierto") | ("otra", "cosa") | ("by", "the") => (2, false),
            ("y" | "and" | "pero" | "but" | "however" | "aunque", _) => (1, true),
            ("también" | "tambien" | "además" | "ademas" | "aparte" | "also" | "besides" | "btw", _) => (1, false),
            _ => (0, false),
        };
        if pivot_width > 0 || prev_ended_sent {
            let suffix_idx = if pivot_width > 0 && drop_pivot { i + pivot_width } else { i };
            if suffix_idx < words.len() && words[suffix_idx].2 {
                let before = clean_clause(&chunk[from..start]);
                let next_clause = immediate_clause(chunk, &words, suffix_idx);
                if !before.is_empty() && !next_clause.is_empty() {
                    let before_kind = classify_step(before);
                    let over = several::is_over(before, next_clause) || (is_action_imperative(before) && several::begins_order(before, next_clause));
                    let before_is_action = order || over || is_explicit_action_clause(before) || asks_politely(before);
                    let more = matches!(w.as_str(), "y" | "and" | "también" | "tambien" | "además" | "ademas" | "also");
                    let added = if more { added(before, next_clause, over) } else { Added::Question };
                    let split_reply_after = before_is_action && match added {
                        Added::More => false,
                        Added::Order => true,
                        Added::Question => reply_step(next_clause) || (over && is_action_imperative(next_clause)),
                    };
                    let split_action_after = matches!(before_kind, StepKind::Reply | StepKind::Read) && is_action_imperative(next_clause);
                    let split_read_after = before_is_action
                        && (pivot_width > 0 || prev_ended_sent)
                        && is_imperative_read(next_clause);
                    if split_reply_after || split_action_after || split_read_after {
                        parts.push(unmarked(before, order));
                        order = split_reply_after && (added == Added::Order || !reply_step(next_clause));
                        from = words[suffix_idx].0;
                        i = suffix_idx + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    let tail = clean_clause(&chunk[from..]);
    if !tail.is_empty() { parts.push(unmarked(tail, order)); }
    parts
}

fn decompose_raw(text: &str) -> Vec<PlanStep> {
    let mut steps = Vec::new();
    for chunk in split_chained_request_raw(text) {
        for part in split_compound_chunk(&chunk) {
            if let Some(step) = PlanStep::new(&part) {
                steps.push(step);
            }
        }
    }
    steps.truncate(MAX_STEPS_QUEUED);
    steps
}

/// «Cuéntale esto mismo ... y luego dile que ...» describes the contents of one
/// handoff. A fresh request, another addressee or an explicit separate delivery
/// must still use the ordinary queue. This is not a cross-turn message cache.
fn handoff_addenda(request: &str) -> bool {
    if request.len() > 1200 || request.contains(['\r', '\n', ';', '?', '«', '"', '`']) { return false; }
    let text = super::investigation_intent::fold(strip_discourse_openers(request));
    if !matches!(first_word_lower(&text).as_str(), "cuentale" | "explicale" | "dile" | "enviale" | "mandale")
        || !["esto mismo", "el mismo mensaje", "exactamente el mensaje", "este mismo mensaje"]
            .iter().any(|s| text.contains(s))
        || ["por separado", "otro mensaje", "segundo mensaje", "dos mensajes", "otro agente", "por segunda vez"]
            .iter().any(|s| text.contains(s)) { return false; }
    let parts = decompose_raw(&text);
    parts.len() > 1 && parts[1..].iter().all(|step| {
        let clause = strip_discourse_openers(&step.text);
        ["dile que ", "cuentale que ", "explicale que ", "mandale exactamente el mensaje ",
            "enviale exactamente el mensaje "].iter().any(|prefix| clause.starts_with(prefix))
    })
}

/// Decompose a user request into ordered steps, honoring quotes, explicit sequence markers,
/// consultations/questions with or without «¿», attached/pasted material, and preserving simple single-action requests intact.
pub(super) fn decompose_request(request: &str) -> Vec<PlanStep> {
    if paired_agent_scopes(request).is_some() || handoff_addenda(request) {
        return PlanStep::new(request).into_iter().collect();
    }
    match classify_request_shape(request) {
        RequestShape::Plain(text) => decompose_raw(text),
        RequestShape::WithMaterial { instruction } => {
            let steps = decompose_raw(instruction);
            if steps.len() > 1 {
                steps
            } else {
                PlanStep::new(request).into_iter().collect()
            }
        }
        RequestShape::PastedDocument => PlanStep::new(request).into_iter().collect(),
    }
}

/// Whether an order of agents is all that a message asks for, when one begins with it. In doubt it is not: the model goes on
/// then with what it finds left, and nothing the user asked is lost.
pub(super) fn is_only_an_order(request: &str) -> bool {
    /// Where the work is, before saying what it is: «En proj, ponte con los pagos».
    const PLACES: [&str; 6] = ["en", "para", "con", "in", "for", "with"];
    /// What is asked of AETHER itself, never of an agent in other words.
    const TO_KNOW: [&str; 21] = ["di", "dime", "muestra", "muestrame", "cuenta", "cuentame", "explica", "explicame", "lista", "listame", "revisa", "averigua", "consulta", "consultame", "resume", "resumeme",
        "tell", "show", "list", "explain", "check"];
    let pieces = pieces(request);
    let said: Vec<Vec<String>> = pieces.iter().map(|piece| said_in(piece)).collect();
    let opens = |said: &Vec<String>, words: &[&str]| said.first().is_some_and(|first| words.contains(&first.as_str()));
    // Nothing in it hires anybody in words that are known: then the words it opens with do it in others, «ponte con los pagos».
    let other = if said.iter().any(|said| hires(said)) { None } else { said.iter().position(|said| !opens(said, &PLACES)) };
    // What each agent does is listed from there until the message says what comes after them.
    let mut lists = false;
    pieces.iter().enumerate().all(|(at, piece)| {
        if super::orders::chat::is_part(strip_discourse_openers(piece)) { lists = false; return true; }
        if piece.contains(['¿', '?']) { return false; }
        if hires(&said[at]) || (other == Some(at) && !opens(&said[at], &TO_KNOW)) { lists = true; return true; }
        belongs_to_an_order(&said[at], lists)
    })
}

/// The words of a part of a message, folded, without what only opens it.
pub(super) fn said_in(piece: &str) -> Vec<String> {
    super::investigation_intent::fold(strip_discourse_openers(piece)).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

/// Whoever does it, and what is said of them: «lanza dos agentes», «quiero que un agente».
fn hires(words: &[String]) -> bool {
    const AGENTS: [&str; 4] = ["agente", "agentes", "agent", "agents"];
    const HIRES: [&str; 17] = ["lanz", "encarg", "pon", "crea", "manda", "usa", "abre", "arranca", "inicia", "despacha", "quiero", "necesito", "launch", "start", "spawn", "dispatch", "have"];
    words.iter().position(|word| AGENTS.contains(&word.as_str())).is_some_and(|at| words[..at].iter().any(|word| HIRES.iter().any(|verb| word.starts_with(verb))))
}

/// What a message may ask in each of its parts: it is cut at every mark and before every «y», «luego» or «mientras».
pub(super) fn pieces(request: &str) -> Vec<&str> {
    const JOINS: [&str; 17] = ["y", "e", "luego", "despues", "tambien", "ademas", "mientras", "entonces", "pero", "aparte", "and", "then", "also", "but", "while", "meanwhile", "plus"];
    let (mut found, mut from, mut end) = (Vec::new(), 0, 0);
    for (at, word, outside) in request_words(request) {
        let joins = outside && JOINS.contains(&super::investigation_intent::fold(word).trim_end_matches(','));
        if joins || request[end..at].contains('\n') { found.push(&request[from..at]); from = at; }
        end = at + word.len();
        if outside && word.ends_with([',', '.', ';', ':', '!', '?']) { found.push(&request[from..end]); from = end; }
    }
    found.push(&request[from..]);
    found
}

/// Whether a part of a message goes on with the agents of an order. `lists`: it is where the message says what each one does.
fn belongs_to_an_order(said: &[String], lists: bool) -> bool {
    /// What links a part to the one before it, and what an order already waits for.
    const LINKS: [&str; 51] = ["y", "e", "luego", "despues", "tambien", "ademas", "mientras", "entonces", "pero", "tanto", "finalmente", "al", "final", "por", "ultimo", "ultima", "cuando",
        "apenas", "una", "vez", "que", "lo", "la", "los", "las", "ellos", "todos", "todas", "ambos", "dos", "tres", "agentes", "haya", "hayan", "esten", "este", "terminado", "listos", "listo",
        "terminen", "termine", "terminan", "terminar", "acaben", "acabe", "acabar", "and", "then", "when", "they", "finish"];
    /// How a part goes on with what each agent does: «que arregle el login», «sin tocar main».
    const GOES_ON: [&str; 55] = ["yo", "hasta", "previa", "tras", "uno", "unos", "unas", "otro", "otra", "otros", "otras", "este", "esta", "ese", "esa", "cada", "ambos", "ambas", "todo", "toda",
        "todos", "todas", "al", "del", "de", "a", "en", "con", "sin", "para", "que", "no", "ni", "solo", "si", "primero", "segundo", "tercero", "usa", "usen", "use", "usando",
        "one", "another", "each", "both", "all", "to", "for", "with", "without", "in", "not", "only", "using"];
    /// Before a name, in the list of what each one does: «y los pagos», «su panel de ventas».
    const BEFORE_NAMES: [&str; 13] = ["el", "la", "los", "las", "un", "una", "su", "sus", "mi", "mis", "the", "an", "my"];
    /// They end like a name, and say what the user does or wants.
    const OF_THE_USER: [&str; 10] = ["tengo", "creo", "pienso", "veo", "espero", "puedo", "debo", "prefiero", "estoy", "pido"];
    const WANTS: [&str; 12] = ["quiero", "necesito", "quisiera", "gustaria", "puedes", "podrias", "debes", "want", "need", "please", "can", "could"];
    /// «Uno arregla el login»: what is said of one of them.
    const ONE_OF_THEM: [&str; 10] = ["uno", "otro", "primero", "segundo", "tercero", "cuarto", "one", "another", "other", "first"];
    let words: Vec<&str> = said.iter().map(String::as_str).collect();
    let own: Vec<&str> = words.iter().copied().skip_while(|word| LINKS.contains(word)).collect();
    let Some(first) = own.first() else { return true };
    // «Avísame», «arréglalo»: a verb that says to whom or what. The first word may be one that nobody listed.
    let ends = |word: &str, ends: &[&str]| word.len() > 4 && ends.iter().any(|end| word.ends_with(end));
    let told = |word: &str| ends(word, &["me", "melo", "mela", "nos"]) || ["los", "las", "les", "lo", "la", "le"].iter().any(|end| word.strip_suffix(end).is_some_and(asks_something));
    if words.iter().any(|word| WANTS.contains(word) || told(word)) || ends(first, &["lo", "la", "le", "los", "las", "les"]) { return false; }
    if own.iter().find(|word| !["el", "la", "los"].contains(word)).is_some_and(|word| ONE_OF_THEM.contains(word)) { return true; }
    if words.iter().any(|word| asks_something(word)) { return false; }
    // No request ends like these names: «pagos con stripe», «catálogo de la tienda», «notificaciones por correo».
    let names = !ends(first, &["mos"]) && ends(first, &["o", "os", "ion", "iones", "dad", "dades", "dor", "dores"]) && !OF_THE_USER.contains(first);
    let before = words.len().checked_sub(own.len() + 1).map(|at| words[at]);
    if lists && (names || BEFORE_NAMES.contains(first) || before.is_some_and(|word| BEFORE_NAMES.contains(&word))) { return true; }
    GOES_ON.contains(first) || words.first().is_some_and(|word| GOES_ON.contains(word)) || first.chars().all(char::is_numeric) || own.len() <= 2
}

/// The calls that only make room for agents: what the user asked is still to do after them.
const PREPARES: [&str; 2] = ["add_root", "create_project"];

/// Ordered plan tracker shared by native and envelope turns. A proposal replaces the plan;
/// calling an action attends the first Action step without deleting an earlier Reply step.
/// A step for several agents stays until each one had its own call (`several.rs`).
#[derive(Clone, Default)]
pub(super) struct PlanTracker {
    steps: Vec<PlanStep>,
    /// What a closed question left, until the same is asked again (`wake`).
    asleep: Vec<PlanStep>,
    /// The message of this turn that holds the model's list, when its engine says which one it is.
    message: Option<usize>,
}

fn check_step(step: &PlanStep) -> bool {
    step.kind == StepKind::Read && step.shown() && plan_steps::runs_something(&step.text)
}

impl PlanTracker {
    pub(super) fn from_request(request: &str) -> Self {
        let steps = decompose_request(request);
        // The pair form has its own recovery (`MissingAgent`).
        let steps = if paired_agent_scopes(request).is_some() {
            if steps.len() > 1 { steps.into_iter().map(|s| PlanStep { agents: None, ..s }).collect() } else { Vec::new() }
        } else if steps.len() < 2 {
            PlanStep::latent(request)
        } else {
            steps.into_iter().flat_map(PlanStep::split).take(MAX_STEPS_QUEUED).collect()
        };
        Self { steps, ..Self::default() }
    }

    /// The plan of a new turn: what its calls attend is counted apart from what earlier turns did.
    pub(super) fn from_steps(steps: Vec<PlanStep>) -> Self {
        let (mut steps, mut asleep): (Vec<PlanStep>, Vec<PlanStep>) = steps.into_iter().partition(|s| s.waits.is_none());
        for list in [&mut steps, &mut asleep] {
            list.truncate(MAX_STEPS_QUEUED);
            list.iter_mut().for_each(|s| s.listed = s.listed.map(|_| Listed::Before));
            list.iter_mut().filter_map(PlanStep::several_mut).for_each(Several::new_turn);
        }
        Self { steps, asleep, message: None }
    }

    /// `call` asks again for what a closed question was about: what was left behind it goes on with this turn's plan.
    fn wake(&mut self, call: &Call) {
        if !self.asleep.iter().any(|s| s.waits.as_ref().is_some_and(|w| w.wakes(call))) { return; }
        let own = std::mem::take(&mut self.steps);
        for mut step in self.asleep.drain(..) {
            if let Some(waits) = step.waits.take() { waits.woken.store(true, Ordering::SeqCst); }
            // It was one question for everybody, and now each of the calls counts for it.
            if let Some(was) = step.was.take_if(|was| !was.is(call) && was.covers(call)) {
                step.agents = Some(Asked::Several(Several::of(was.family())));
            }
            if !own.iter().any(|new| new.text == step.text) { self.steps.push(step); }
        }
        self.steps.extend(own);
    }

    pub(super) fn from_strings(items: impl IntoIterator<Item = String>) -> Self {
        let steps = items.into_iter().filter_map(|s| PlanStep::new(&s)).take(MAX_STEPS_QUEUED).collect();
        Self { steps, ..Self::default() }
    }

    pub(super) fn replace(&mut self, steps: &[String]) {
        let declared: Vec<PlanStep> = steps.iter().filter_map(|s| PlanStep::new(s)).take(MAX_STEPS_QUEUED).map(|s| PlanStep { listed: Some(Listed::ThisTurn), ..s }).collect();
        // The user's own count stands when the model lists less than what is left of it.
        let left: usize = self.steps.iter().map(PlanStep::left).sum();
        let short = declared.len() < left && !declared.iter().any(|s| s.several().is_some());
        if short && self.steps.iter().any(|s| s.several().is_some() && !s.amended) { return; }
        self.steps = declared;
    }

    /// What the user typed during the turn («solo ese, los otros ya no») may take back what was left. Only the model can
    /// tell: it is asked instead of pushed on (`steps_seed`), and what it says then is the last word.
    pub(super) fn amend(&mut self) { self.steps.iter_mut().chain(&mut self.asleep).for_each(|s| s.amended = true); }

    /// The list came in `message` of the turn, or nobody knows in which one when the engine does not say.
    pub(super) fn written_in(&mut self, message: Option<usize>) {
        self.message = message;
        self.relist(Listed::ThisTurn, if message.is_some() { Listed::Now } else { Listed::Fresh });
    }

    /// The model calls something in `message`: the list of an earlier one was about what comes after it.
    pub(super) fn reached(&mut self, message: Option<usize>) {
        if self.message != message { self.relist(Listed::Now, Listed::ThisTurn); }
    }

    fn relist(&mut self, from: Listed, to: Listed) {
        self.steps.iter_mut().filter(|s| s.listed == Some(from)).for_each(|s| s.listed = Some(to));
    }

    fn shown(&self) -> impl Iterator<Item = &PlanStep> { self.steps.iter().filter(|s| s.shown()) }

    pub(super) fn is_empty(&self) -> bool { self.shown().next().is_none() }

    pub(super) fn steps(&self) -> &[PlanStep] { &self.steps }

    pub(super) fn labels(&self) -> Vec<String> { self.shown().map(PlanStep::label).collect() }

    /// Whether the remaining user request includes a check that a continuation must be allowed to run.
    pub(super) fn has_check(steps: &[PlanStep]) -> bool { steps.iter().any(check_step) }

    /// What the answer that ends the turn has to name as left. Of what the user may have taken back, only when the answer
    /// itself tells nothing (`unsaid`, see `says_nothing`).
    pub(super) fn pending_labels(&self, unsaid: bool) -> Vec<String> { self.left_by(unsaid).map(PlanStep::label).collect() }

    fn left_by(&self, unsaid: bool) -> impl Iterator<Item = &PlanStep> { self.shown().filter(move |s| unsaid || !s.amended) }

    /// A prose/answer step explicitly requested BEFORE a subsequent action step («dime X, y luego crea un agente»).
    pub(super) fn preceding_reply(&self) -> Option<&PlanStep> {
        let first = self.steps.first()?;
        (first.kind == StepKind::Reply && self.steps.iter().skip(1).any(|s| s.kind == StepKind::Action)).then_some(first)
    }

    /// Marks leading Reply steps as answered once substantive prose has been delivered before an action.
    pub(super) fn mark_leading_replies_answered(&mut self) -> Vec<String> {
        let mut attended = Vec::new();
        while self.steps.first().is_some_and(|s| s.kind == StepKind::Reply) {
            attended.push(self.steps.remove(0).label());
        }
        attended
    }

    /// Attends the step of `call`. What a launched agent takes with it is no step any more either: in the model's list, what
    /// the launch prepares by itself and the work it gives; in the user's own words, a whole passage that its brief already
    /// repeats, unless it is an order of its own («y luego actualiza la guía…»).
    pub(super) fn attend_call(&mut self, call: &Call) -> Option<String> {
        if call.tool == super::batch::TOOL {
            let mut first = None;
            for item in super::batch::calls(call).ok()? {
                let attended = self.attend_call(&item);
                if first.is_none() { first = attended; }
            }
            return first;
        }
        if call.tool == super::orders::chat::START {
            // An order takes its agents and everything that comes after them.
            let (taken, left): (Vec<PlanStep>, Vec<PlanStep>) = std::mem::take(&mut self.steps).into_iter().partition(PlanStep::is_of_an_order);
            self.steps = left;
            return taken.iter().find(|s| s.shown()).map(PlanStep::label);
        }
        let attended = self.attend_step(call);
        let taken = |s: &PlanStep| if s.listed.is_some() { plan_steps::is_part_of(&s.text, call) } else {
            s.kind == StepKind::Action && s.agents.is_none() && s.was.is_none() && !is_explicit_action_clause(&s.text) && plan_steps::is_given_to(&s.text, call)
        };
        self.steps.retain(|s| !taken(s));
        if !READ_ONLY_TOOLS.contains(&call.tool.as_str()) && !super::is_local_memory_write(&call.tool) { self.relist(Listed::Fresh, Listed::ThisTurn); }
        attended
    }

    /// Attends the call normally, then also attends a remaining check when the host observed that this exact call ran it.
    /// The caller supplies that fact from the operation result; text in an unrelated read or command is not evidence.
    pub(super) fn attend_checked_call(&mut self, call: &Call) -> Option<String> {
        // A later action (e.g. "run lint") also accepts a command, but it cannot
        // take the receipt for the check that comes first.
        if matches!(call.tool.as_str(), "run_operation" | "project_process") && self.steps.first().is_some_and(check_step) {
            return Some(self.steps.remove(0).label());
        }
        let acted = self.attend_call(call);
        // Only an edit with a check receipt can discharge two tasks. A command
        // that performed the requested change is not the subsequent test.
        if acted.is_some() && !matches!(call.tool.as_str(), "edit_file" | "write_file") { return acted; }
        let checked = self.steps.iter().position(check_step).map(|i| self.steps.remove(i).label());
        match (acted, checked) {
            (Some(a), Some(c)) if a != c => Some(format!("{a}; {c}")),
            (Some(a), _) => Some(a),
            (_, Some(c)) => Some(c),
            _ => None,
        }
    }

    /// The matching step for `call`: read-only calls attend a leading Read step;
    /// verification commands may also attend a leading or remaining Read step («verifica»);
    /// action calls attend the first Action step that they can be (never silently deleting an unanswered Reply step). What
    /// the model calls beside its own list is not in it (`Listed`).
    fn attend_step(&mut self, call: &Call) -> Option<String> {
        if super::is_local_memory_write(&call.tool) { return None; }
        let first = self.steps.first().filter(|s| s.listed != Some(Listed::Now));
        if READ_ONLY_TOOLS.contains(&call.tool.as_str()) {
            if first.is_some_and(|s| s.kind == StepKind::Read && !check_step(s)) {
                return Some(self.steps.remove(0).label());
            }
            return None;
        }
        let checks = |s: &PlanStep| if s.listed.is_some() { plan_steps::runs_something(&s.text) } else { s.kind == StepKind::Read };
        if call.tool == "run_command" && first.is_some_and(checks) {
            return Some(self.steps.remove(0).label());
        }
        self.wake(call);
        let action = |s: &PlanStep| s.kind == StepKind::Action;
        let Some(pos) = self.steps.iter().position(|s| s.was.as_ref().is_some_and(|was| was.exactly(call)))
            .or_else(|| self.steps.iter().position(|s| s.was.is_some() && s.may(call)))
            .or_else(|| self.place_of(call))
            .or_else(|| self.steps.iter().position(|s| action(s) && s.may(call)))
            .or_else(|| self.same_act(call))
            .or_else(|| self.steps.iter().position(|s| action(s) && !s.latent && s.several().is_none() && s.was.is_none() && s.listed.is_none()))
        else {
            let read = |s: &PlanStep| s.kind == StepKind::Read && (s.listed.is_none() || s.may(call));
            let read = (call.tool == "run_command").then(|| self.steps.iter().position(read)).flatten()?;
            return Some(self.steps.remove(read).label());
        };
        let shown = !self.steps[pos].latent;
        self.steps.iter_mut().for_each(|s| s.latent = false);
        if let Some(several) = self.steps[pos].several_mut() {
            let again = several.started();
            several.attend(call);
            let (told, complete) = (again && several.tells_each(), several.complete());
            // «2 agentes, el primero…; luego un agente que…»: the later step is one of the ones already counted.
            let one = told.then(|| self.steps.iter().skip(pos + 1).position(|s| matches!(s.agents, Some(Asked::One(_))) && s.may(call))).flatten();
            let later = one.map(|i| self.steps.remove(pos + 1 + i).label());
            if !complete { return later; }
        }
        let label = self.steps.remove(pos).label();
        shown.then_some(label)
    }

    /// The action step `call` is for: in the model's list, the one that names its file before the one that comes first. One
    /// that names no agent can be done by an agent too («arregla el login y lanza un agente para los tests»): the words they
    /// share tell, and in doubt it is the step that asks for agents.
    fn place_of(&self, call: &Call) -> Option<usize> {
        let free: Vec<usize> = (0..self.steps.len()).filter(|&i| self.steps[i].is_free_for(call)).collect();
        let named = |i: usize| self.steps[i].listed.is_some() && plan_steps::names_its_file(&self.steps[i].text, call);
        let first = *free.iter().find(|&&i| named(i)).or(free.first())?;
        let agents = free.into_iter().find(|&i| self.steps[i].agents.is_some());
        let Some(agents) = agents.filter(|&i| i != first && Family::of(&call.tool).is_some()) else { return Some(first) };
        let said = super::context::work_state::fold(&call.args.to_string());
        let shared = |i: usize| {
            let step = super::context::work_state::fold(&self.steps[i].text);
            step.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3 && said.contains(w)).count()
        };
        Some(if shared(first) > shared(agents) { first } else { agents })
    }

    /// The step of an earlier turn's list that says the act of `call` in other words, when it is the only one that says it.
    fn same_act(&self, call: &Call) -> Option<usize> {
        let mut same = (0..self.steps.len()).filter(|&i| self.steps[i].listed == Some(Listed::Before) && plan_steps::is_same_act(&self.steps[i].text, call));
        same.next().filter(|_| same.next().is_none())
    }

    /// What is left once `asking` put its question and `later`, the calls of the same reply, wait behind it.
    pub(super) fn after_ask_steps(mut self, asking: &Call, later: &[Call]) -> Vec<PlanStep> {
        // The ones that wait behind it were called together with it.
        self.relist(Listed::Fresh, Listed::Now);
        self.wake(asking);
        let prepares = PREPARES.contains(&asking.tool.as_str());
        if prepares { self.steps.iter_mut().for_each(|s| s.latent = false); }
        if !prepares || self.steps.iter().any(|s| s.agents.is_none()) { self.attend_call(asking); }
        for (i, call) in later.iter().filter(|c| !READ_ONLY_TOOLS.contains(&c.tool.as_str()) && !super::is_local_memory_write(&c.tool)).enumerate() {
            // One past the queue is not going to be asked: the model has to call it again.
            let queued = i < MAX_QUEUED;
            if queued || !self.steps.iter().any(|s| s.several().is_some_and(|several| several.takes(call))) { self.attend_call(call); }
        }
        self.steps.retain(|s| !s.latent && !s.several().is_some_and(Several::settled));
        self.steps
    }

    /// The same, with what the model itself lists as left: its list stands when it leaves out nothing of the user's.
    pub(super) fn after_ask_declared(self, asking: &Call, later: &[Call], declared: &[String]) -> Vec<PlanStep> {
        let mut left = Self { steps: self.after_ask_steps(asking, later), ..Self::default() };
        if !declared.is_empty() { left.replace(declared); }
        left.steps
    }

    /// The step that the question of `asking` takes out of the plan, `left` being what stays in it. A launch has a screen of its
    /// own, and is no step while it waits there.
    pub(super) fn asked_step(mut self, asking: &Call, left: &[PlanStep]) -> Option<String> {
        if LAUNCH_TOOLS.contains(&asking.tool.as_str()) { return None; }
        self.attend_call(asking).filter(|label| !left.iter().any(|s| s.label() == *label))
    }

    /// The calls that came with `asking` and wait behind it, without the ones for a target that already had its own.
    pub(super) fn without_repeats(&self, asking: &Call, later: &[Call]) -> Vec<Call> {
        let mut plan = self.clone();
        plan.attend_call(asking);
        later.iter().filter(|call| {
            let repeated = plan.repeats(call);
            if !repeated { plan.attend_call(call); }
            !repeated
        }).cloned().collect()
    }

    /// A call for an agent of the plan was refused: that one is still to do.
    pub(super) fn refuse(&mut self, call: &Call) {
        if let Some(several) = self.steps.iter_mut().filter_map(PlanStep::several_mut).find(|several| several.takes(call)) { several.refuse(call); }
    }

    /// Its target already had a call of its own in this request, and no other step of it asks for one more.
    pub(super) fn repeats(&self, call: &Call) -> bool {
        let another = self.steps.iter().any(|s| s.agents.is_some() && s.is_free_for(call));
        self.steps.iter().filter_map(PlanStep::several).any(|several| several.takes(call) && if another { several.said(call) } else { several.repeats(call) })
    }

    /// How many agents of the request had no call of their own yet, after others of it did.
    pub(super) fn agents_left(&self) -> usize { self.shown().map(PlanStep::owed).sum() }

    /// The steps they belong to, for the user.
    pub(super) fn owed_labels(&self, unsaid: bool) -> Vec<String> { self.left_by(unsaid).filter(|s| s.owed() > 0).map(PlanStep::label).collect() }

    /// The same, with every other order that had no call.
    pub(super) fn undone_labels(&self, unsaid: bool) -> Vec<String> {
        let ordered = |s: &PlanStep| s.kind == StepKind::Action && s.several().is_none() && (s.agents.is_some() || is_action_imperative(&s.text));
        self.left_by(unsaid).filter(|s| s.owed() > 0 || ordered(s)).map(PlanStep::label).collect()
    }

    /// How many more launches the user's own words justify.
    pub(super) fn launches_left(&self) -> usize { self.steps.iter().filter_map(PlanStep::several).map(Several::launches_left).sum() }

    /// The model ended its turn with `said`: without a number of agents, it is the one to say that there are no more. The
    /// first time one alone is not enough for «los agentes», and neither is an offer to go on; `last` takes its word.
    pub(super) fn close(&mut self, last: bool, said: &str) {
        if !last && offers_more(said) { self.steps.iter_mut().filter_map(PlanStep::several_mut).for_each(Several::one_more); }
        let before = self.steps.len();
        self.steps.retain(|s| !s.several().is_some_and(|several| several.closed() || (last && several.is_up_to_the_model())));
        // The words that end it are also the answer to what was only to be told: «…, y luego dime cuánto cupo queda».
        if self.steps.len() < before && !self.has_unattended_action_or_read() && is_substantive_pre_ask_answer(said) { self.steps.clear(); }
    }

    /// What the model listed is over, by its own count. What the user's words ask of agents is not for it to count.
    pub(super) fn finish_listed(&mut self) { self.steps.retain(|s| s.listed.is_none() || s.agents.is_some()); }

    pub(super) fn has_unattended_action_or_read(&self) -> bool {
        self.shown().any(|s| matches!(s.kind, StepKind::Action | StepKind::Read))
    }

    pub(super) fn into_steps(mut self) -> Vec<PlanStep> { self.steps.append(&mut self.asleep); self.steps }
}

/// The model asks whether to go on with what the user already asked for: «Van dos. ¿Sigo con el de datos?». Any other offer
/// is for the user to answer: «¿Quieres que siga su avance?», «¿Sigo con otra cosa?».
fn offers_more(said: &str) -> bool {
    const GOES_ON: [&str; 12] = ["sigo", "continuo", "procedo", "que siga", "que continue", "que proceda", "i continue", "i go on", "i proceed", "me to continue", "me to go on", "me to proceed"];
    const SENDS: [&str; 14] = ["lanzo", "despacho", "abro", "dejo", "que lance", "que despache", "que abra", "que deje", "i launch", "i start", "i open", "me to launch", "me to start", "me to open"];
    const SOMETHING_ELSE: [&str; 6] = ["otra cosa", "otras cosas", "otro tema", "algo", "something", "anything"];
    const WHAT_IS_LEFT: [&str; 18] = ["el de", "la de", "el otro", "los otros", "el resto", "los demas", "el siguiente", "el que falta", "los que faltan", "el agente", "un agente", "otro agente", "otro en", "uno en", "the one", "the other", "the rest", "another agent"];
    let starts = |rest: &str, with: &[&str]| with.iter().any(|words| rest.strip_prefix(words).is_some_and(|after| after.is_empty() || after.starts_with(' ')));
    super::context::work_state::fold(said).split_inclusive(['.', '?', '!', '\n']).filter(|sentence| sentence.ends_with('?')).any(|question| {
        let words = format!(" {} ", question.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
        let after = |signs: &[&str]| signs.iter().find_map(|sign| words.split_once(&format!(" {sign} ")).map(|(_, rest)| rest.trim()));
        let goes_on = |rest: &str| rest.is_empty() || rest.strip_prefix("con ").or(rest.strip_prefix("with ")).is_some_and(|what| !starts(what, &SOMETHING_ELSE));
        after(&GOES_ON).is_some_and(goes_on) || after(&SENDS).is_some_and(|rest| starts(rest.strip_prefix("tambien ").unwrap_or(rest), &WHAT_IS_LEFT))
    })
}

/// How many messages what a closed question left waits for, the one that closed it included.
const ASIDE_MESSAGES: u8 = 3;
/// A reply past this length is an answer that ends in a question, not a question.
const QUESTION_CHARS: usize = 280;
/// An answer to a question of the model is at most this long; a longer message is a request of its own.
const ANSWER_WORDS: usize = 25;

/// What an earlier message left undone, for the ones after it.
pub(super) struct Aside { steps: Vec<PlanStep>, messages: u8 }

impl Aside {
    /// What is left of it once the user wrote `message`, or nothing.
    fn after(mut self, message: &str) -> Option<Self> {
        let woken = self.steps.iter().any(|s| s.waits.as_ref().is_some_and(|w| w.woken.load(Ordering::SeqCst)));
        if woken || self.messages == 0 { return None; }
        self.messages -= 1;
        let request = asks_something(message) || message.contains('?') || message.split_whitespace().count() > ANSWER_WORDS;
        if request && self.steps.iter().any(|s| s.latent) { return None; }
        // A new order for agents takes the place of the old one, and «solo ese» or «olvida los otros» ends the actions.
        let (orders, narrows) = (agent_orders(message), narrows(message));
        for waits in self.steps.iter().filter_map(|s| s.waits.as_ref()) { waits.ordered.store(!orders.is_empty(), Ordering::SeqCst); }
        self.steps.retain(|s| s.kind != StepKind::Action || !(narrows || s.order().is_some_and(|old| orders.iter().any(|(_, new)| new.replaces(old)))));
        (!self.steps.is_empty()).then_some(self)
    }
}

/// The user takes back part of what they had asked for.
pub(super) fn narrows(message: &str) -> bool {
    const ENDS: &str = "solo solamente unicamente nomas olvida olvidalo olvidalos olvidate cancela cancelalo cancelalos descarta dejalo dejalos only forget cancel";
    const NOT: &str = "quiero hace hagas lances inicies crees abras envies mandes los las el la mas otros more others";
    let folded = super::context::work_state::fold(message);
    let words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let is = |list: &str, word: &str| list.split(' ').any(|w| w == word);
    words.iter().any(|word| is(ENDS, word))
        || words.windows(2).any(|pair| matches!(pair, ["ya", "no"] | ["nada", "mas"] | ["never", "mind"]) || (matches!(pair[0], "no" | "sin") && is(NOT, pair[1])))
}

/// Backward-compatible alias for native turns while migrating callers.
pub(super) type NativePlan = PlanTracker;

/// Leading inspection verbs identify read-only clauses so helper reads do not consume action steps.
pub(super) fn is_read_clause(clause: &str) -> bool {
    let first = clause.trim_start_matches(|c: char| !c.is_alphabetic())
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("")
        .to_lowercase();
    matches!(first.as_str(),
        "revisa" | "revisar" | "lee" | "leer" | "mira" | "mirar" | "comprueba" | "comprobar" | "verifica" | "verificar"
        | "busca" | "buscar" | "lista" | "listar" | "muestra" | "mostrar" | "inspecciona" | "inspeccionar"
        | "consulta" | "consultar" | "checa" | "chequea" | "ve" | "ver" | "dime" | "explica"
        | "check" | "read" | "inspect" | "list" | "show" | "search" | "find" | "review" | "view" | "see" | "status"
    )
}

fn bounded_labels(items: impl IntoIterator<Item = String>, limit: usize) -> Vec<String> {
    let mut labels = Vec::new();
    for item in items {
        let label = step_label(&item);
        if !label.is_empty() && !labels.contains(&label) { labels.push(label); }
        if labels.len() == limit { break; }
    }
    labels
}

/// Whether the user may have taken back some of what is left (`PlanTracker::amend`).
pub(super) fn amended(steps: &[PlanStep]) -> bool { steps.iter().any(|s| s.shown() && s.amended) }

pub(super) fn steps_seed(steps: &[PlanStep]) -> String {
    let texts: Vec<String> = steps.iter().filter(|s| s.shown()).map(PlanStep::full).collect();
    if amended(steps) {
        return format!("[AETHER] De la petición del usuario queda sin hacer: {}. Después de pedirlo escribió algo más. Si con eso ya no lo quiere, o pidió parar, no lo hagas y di en tu respuesta, en una frase, qué queda sin hacer. Si lo sigue queriendo, hazlo ahora, en orden y sin repetir lo hecho; si faltan varios agentes, con todas sus llamadas en esta misma respuesta.\n", texts.join("; "));
    }
    let each = if steps.iter().any(|s| s.several().is_some()) { SEVERAL_SEED } else { "" };
    // In doubt a step stays in the model's list, so what just ended may be one of them.
    let done = if steps.iter().any(|s| s.listed.is_some()) { " Si alguna ya quedó hecha con lo anterior, sáltala." } else { "" };
    format!("[AETHER] Quedan tareas pendientes de la petición del usuario: {}. Continúa ahora con la siguiente en orden.{done}\n{each}", texts.join("; "))
}

/// The model's own list of what is left, without what `calls` already are: the step of each one, what goes with a launch, and
/// «lanzar los 3 agentes» once there are three.
pub(super) fn not_called<'a>(mut declared: Vec<String>, calls: impl IntoIterator<Item = &'a Call>) -> Vec<String> {
    let mut grouped = Vec::new();
    let mut calls: Vec<&Call> = calls.into_iter().filter(|call| {
        if call.tool != super::batch::TOOL { return true; }
        if let Ok(items) = super::batch::calls(call) { grouped.extend(items); }
        false
    }).collect();
    calls.extend(grouped.iter());
    declared.retain(|step| !calls.iter().any(|call| plan_steps::is_part_of(step, call)) && !is_all_of(step, &calls));
    for call in calls {
        if let Some(i) = declared.iter().position(|step| plan_steps::is_the_call(step, call)) { declared.remove(i); }
    }
    declared
}

/// Whether a step asks for several agents, and for nothing else, and each of them had its call.
fn is_all_of(step: &str, calls: &[&Call]) -> bool {
    if plan_steps::asks_more(step) { return false; }
    let Some(mut step) = PlanStep::new(step) else { return false };
    let Some(several) = step.several_mut() else { return false };
    for call in calls { if several.takes(call) { several.attend(call); } }
    several.settled()
}

/// What the user reads when the turn ends with something of the request undone.
pub(super) fn left_undone(said: &str, labels: &[String]) -> String {
    if labels.is_empty() { said.to_owned() } else { format!("{said}\n\nQuedó pendiente: {}.", labels.join("; ")) }
}

/// Said with a step for several agents.
const SEVERAL_SEED: &str = "[AETHER] El usuario pidió varios agentes y cada llamada atiende a uno. Haz ahora todas las llamadas que faltan, una por agente y todas en esta misma respuesta. No repitas las que ya van ni preguntes si sigues: cada una ya pide su confirmación. Si no falta ninguno, dilo en una frase; pregunta solo por un dato que de verdad te falte.\n";

/// What a second call for the same target gets instead of another question to the user.
pub(super) const REPEATED_TARGET: &str = "ese destino ya tuvo su llamada en este pedido. No la repitas: haz las que faltan o responde.";

/// Recover only a directly requested pair with two distinct, identifiable scopes. A bare count,
/// a quoted command, and prose about an earlier launch are not enough to open another card.
fn paired_agent_scopes(request: &str) -> Option<(String, String)> {
    let request = questionnaire::asked_for(request);
    if request.contains(['«', '»', '“', '”', '"', '`']) { return None; }
    let (head, scopes) = request.trim().split_once(':')?;
    let head = head.to_lowercase();
    let mut words = head.split_whitespace();
    if !matches!(words.next(), Some("lanza" | "inicia" | "despacha" | "crea" | "arranca"))
        || !matches!(words.next(), Some("2" | "dos")) || words.next() != Some("agentes") || words.next().is_some()
    { return None; }
    let scopes = scope_identity(scopes);
    if scopes.contains(['?', '!', ';', ':']) || scopes.contains(". ") { return None; }
    let scopes = scopes.strip_prefix("uno para ")?;
    let (first, second) = scopes.split_once(" y otro para ")?;
    let (first, second) = (scope_identity(first), scope_identity(second));
    let valid = |scope: &str| !scope.is_empty() && scope.chars().count() <= FIRST_TASK_CHARS;
    (valid(&first) && valid(&second) && first != second && !second.contains(" y otro para ")).then_some((first, second))
}

fn scope_identity(text: &str) -> String {
    text.trim().trim_end_matches('.').split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn paired_start_requires_confirmation(request: &str) -> bool { paired_agent_scopes(request).is_some() }

#[derive(Clone, PartialEq, Eq)]
enum PairRoute { Start, Worktree(String) }

impl PairRoute {
    fn of(call: &Call) -> Option<Self> {
        if call.flag("no_task") || call.args.get("live_run_id").is_some() || call.args.get("handoff").is_some() { return None; }
        match call.tool.as_str() {
            "start_agent" => Some(Self::Start),
            "dispatch_mission" if matches!(call.text("isolation").trim(), "" | "worktree") => {
                let repo = call.args.get("repo")?.as_str()?;
                crate::assistant::actions::is_literal_absolute_path(repo).then(|| Self::Worktree(repo.trim().to_owned()))
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct MissingAgent { route: PairRoute, scope: String }

impl MissingAgent {
    pub(super) fn after_ask(request: &str, call: &Call) -> Option<Self> {
        let request = questionnaire::asked_for(request);
        let (first, second) = paired_agent_scopes(request)?;
        let route = PairRoute::of(call)?;
        // Exact-request handoffs retain their independent scope/policy; never replay a full pair as one agent's brief.
        if matches!(&route, PairRoute::Worktree(_)) && dispatch::tools::request_needs_handoff(request, &call.text("task")) { return None; }
        let task = Self::task(call)?;
        let scope = if task == first { second } else if task == second { first } else { return None };
        Some(Self { route, scope })
    }

    fn task(call: &Call) -> Option<String> {
        let task = match call.args.get("instruction") {
            None => call.args.get("task"),
            Some(instruction) if call.args.get("task").is_none() && instruction.as_object().is_some_and(|fields| fields.len() == 1) => instruction.get("objective"),
            _ => None,
        };
        task?.as_str().map(scope_identity)
    }

    /// Match the other scope, the same launch tool, and (for a mission) the original literal repo.
    pub(super) fn matches(&self, call: &Call) -> bool {
        PairRoute::of(call).as_ref() == Some(&self.route) && Self::task(call).is_some_and(|task| task == self.scope)
    }

    /// The call of the other agent, as the first one was made.
    fn call(&self, first: &Call) -> Call {
        let mut call = first.clone();
        if let Some(args) = call.args.as_object_mut() {
            args.remove("instruction");
            args.insert("task".into(), self.scope.clone().into());
        }
        call
    }

    pub(super) fn note(&self) -> String {
        format!("Quedó pendiente iniciar el otro agente para {}.", crate::assistant::redact(&self.scope))
    }

    pub(super) fn seed(&self) -> String {
        let route = match &self.route {
            PairRoute::Start => "start_agent".to_owned(),
            PairRoute::Worktree(repo) => format!("dispatch_mission in an isolated Git worktree for repo {}", crate::assistant::redact(repo)),
        };
        format!("[AETHER] One agent from the user's pair was already started. Do not repeat it. The only pending launch is {route} with this exact task: {}. It has not been started and requires its own approval. Do not propose other actions.\n", crate::assistant::redact(&self.scope))
    }
}

#[derive(Clone, Copy)]
pub(super) enum PairContinuation<'a> { Recover(&'a MissingAgent), NoMoreLaunches }

impl<'a> PairContinuation<'a> {
    pub(super) fn missing(&self) -> Option<&'a MissingAgent> {
        match self { Self::Recover(agent) => Some(*agent), Self::NoMoreLaunches => None }
    }

    pub(super) fn blocks(&self, call: &Call) -> bool {
        match self {
            Self::Recover(agent) => !READ_ONLY_TOOLS.contains(&call.tool.as_str()) && !agent.matches(call),
            Self::NoMoreLaunches => call.tool == super::batch::TOOL || LAUNCH_TOOLS.contains(&call.tool.as_str()),
        }
    }
}

/// Turn restrictions shared by both native MCP and envelope transports.
#[derive(Clone, Copy, Default)]
pub(super) enum ToolGate<'a> {
    #[default]
    Normal,
    /// Only read-only and presentation tools may run; mutating/launch tools are blocked so resolved actions never repeat.
    ReadOnly,
    /// A focused status question: same read tools, but no unrelated history or automatic reads.
    Observations(&'a str),
    /// Additional pages of user-selected local sources, not the rest of the project.
    LocalSources(&'a super::direct_investigation::Scope),
    /// The message is the only action. The separate, validated public query is
    /// held by the engine, never by a model-proposed step or queued tool call.
    MessageThenSearch(&'a super::research::Request),
    Pair(PairContinuation<'a>),
}

fn handoff_tool(name: &str) -> bool {
    matches!(name, "message_agent" | "terminal_agents" | "terminal_tail" | "agent_status" | "mission_status"
        | "chat_history" | "conversation_recall" | "purpose_read" | "ui_read" | "session_list" | "session_read")
}

fn handoff_block(call: &Call) -> Option<&'static str> {
    let message = call.tool == "message_agent";
    let target = call.text("target");
    (!handoff_tool(&call.tool) || (message && (call.args.get("instruction").is_none()
        || call.args.get("targets").is_some() || matches!(target.trim().to_ascii_lowercase().as_str(), "" | "*" | "todos" | "all"))))
        .then_some("Solo se puede proponer un mensaje con instruction a un agente concreto. La consulta web es independiente del mensaje.")
}

impl<'a> ToolGate<'a> {
    pub(super) fn missing(&self) -> Option<&'a MissingAgent> {
        match self {
            Self::Pair(pair) => pair.missing(),
            _ => None,
        }
    }

    pub(super) fn requires_read_only(&self) -> bool { matches!(self, Self::ReadOnly | Self::Observations(_) | Self::LocalSources(_)) }

    pub(super) fn is_pair(&self) -> bool { matches!(self, Self::Pair(_)) }

    pub(super) fn block_reason(&self, call: &Call) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::MessageThenSearch(_) => handoff_block(call),
            Self::LocalSources(scope) => scope.block_reason(call),
            Self::Observations(_) => (!READ_ONLY_TOOLS.contains(&call.tool.as_str()))
                .then_some("Esta consulta de estado solo permite lecturas."),
            Self::ReadOnly => (!READ_ONLY_TOOLS.contains(&call.tool.as_str()))
                .then_some("La acción anterior ya se resolvió; esta continuación solo responde o consulta lo pendiente sin repetir ni iniciar acciones."),
            Self::Pair(pair) => pair.blocks(call)
                .then_some("Esta continuación solo permite proponer el agente del encargo pendiente; no repitas el ya iniciado ni cambies su alcance."),
        }
    }

    pub(super) fn to_owned(&self) -> OwnedToolGate {
        match self {
            Self::Normal => OwnedToolGate::Normal,
            Self::MessageThenSearch(query) => OwnedToolGate::MessageThenSearch((*query).clone()),
            Self::LocalSources(scope) => OwnedToolGate::LocalSources((*scope).clone()),
            Self::ReadOnly => OwnedToolGate::ReadOnly,
            Self::Observations(_) => OwnedToolGate::Observations,
            Self::Pair(PairContinuation::Recover(agent)) => OwnedToolGate::PairRecover((*agent).clone()),
            Self::Pair(PairContinuation::NoMoreLaunches) => OwnedToolGate::PairNoMoreLaunches,
        }
    }
}

/// Owned mirror of `ToolGate` for bridge threads inside native turns.
#[derive(Clone, Default)]
pub(super) enum OwnedToolGate {
    #[default]
    Normal,
    ReadOnly,
    /// Grounded status/observation turn: advertises only the 13 compact observation tools and blocks mutations.
    Observations,
    LocalSources(super::direct_investigation::Scope),
    MessageThenSearch(super::research::Request),
    PairRecover(MissingAgent),
    PairNoMoreLaunches,
}

impl OwnedToolGate {
    pub(super) fn requires_read_only(&self) -> bool {
        matches!(self, Self::ReadOnly | Self::Observations | Self::LocalSources(_))
    }

    /// Prompt discovery only. The actual call still needs its arguments,
    /// authorization and the exact pending scope checked by `block_reason`.
    pub(super) fn advertises(&self, name: &str) -> bool {
        match self {
            Self::Normal => true,
            Self::LocalSources(_) => name == "read_file",
            Self::Observations => super::native_tools::OBSERVATION_TOOLS.contains(&name),
            Self::MessageThenSearch(_) => handoff_tool(name),
            // What a turn waits for, left running or does not show changes nothing either (`native_turn::TURN_TOOLS`).
            Self::ReadOnly => READ_ONLY_TOOLS.contains(&name) || matches!(name, native_turn::WAIT_FOR | native_turn::BACKGROUND_STATUS | native_turn::MORE_TOOLS),
            Self::PairRecover(agent) => READ_ONLY_TOOLS.contains(&name) || matches!((&agent.route, name),
                (PairRoute::Start, "start_agent") | (PairRoute::Worktree(_), "dispatch_mission")),
            Self::PairNoMoreLaunches => name != super::batch::TOOL && !LAUNCH_TOOLS.contains(&name),
        }
    }

    pub(super) fn block_reason(&self, call: &Call) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::LocalSources(scope) => scope.block_reason(call),
            Self::MessageThenSearch(_) => handoff_block(call),
            Self::Observations => (!READ_ONLY_TOOLS.contains(&call.tool.as_str()))
                .then_some("Esta consulta de estado solo permite lecturas."),
            Self::ReadOnly => (!READ_ONLY_TOOLS.contains(&call.tool.as_str()))
                .then_some("La acción anterior ya se resolvió; esta continuación solo responde o consulta lo pendiente sin repetir ni iniciar acciones."),
            Self::PairRecover(agent) => (!READ_ONLY_TOOLS.contains(&call.tool.as_str()) && !agent.matches(call))
                .then_some("Esta continuación solo permite proponer el agente del encargo pendiente; no repitas el ya iniciado ni cambies su alcance."),
            Self::PairNoMoreLaunches => (call.tool == super::batch::TOOL || LAUNCH_TOOLS.contains(&call.tool.as_str()))
                .then_some("Esta continuación solo permite proponer el agente del encargo pendiente; no repitas el ya iniciado ni cambies su alcance."),
        }
    }
}

/// True when text written before an action call is a substantive answer to a preceding question/request,
/// rather than a short filler or progress announcement («Voy a crear el agente...»).
pub(super) fn is_substantive_pre_ask_answer(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() { return false; }
    let short_single_line = !trimmed.contains('\n') && trimmed.chars().count() <= 140;
    if short_single_line && (super::announces_launch(trimmed) || super::announces_work(trimmed)) {
        return false;
    }
    if short_single_line {
        let lower = trimmed.to_lowercase();
        let filler_prefixes = [
            "un momento", "enseguida", "voy a ", "ahora voy", "creando ", "lanzando ",
            "iniciando ", "proponiendo ", "déjame ", "dejame ", "claro, voy", "dale, voy",
            "ok, voy", "perfecto, voy", "listo, voy", "perfecto.", "claro.", "dale.", "listo.", "ok.",
        ];
        if filler_prefixes.iter().any(|p| lower.starts_with(p)) && !trimmed.contains(':') {
            return false;
        }
    }
    true
}

/// «Listo.», «Ya quedó todo.», «Voy a lanzar los que faltan.»: an answer that does not tell what was left undone.
pub(super) fn says_nothing(answer: &str) -> bool {
    const NODS: &str = "listo lista ya quedo quedaron esta estan hecho hecha hechos ok okay vale dale perfecto claro genial bien si todo todos de acuerdo entendido terminado terminada termine gracias done ready all good sure got it is finished everything";
    answer.split(['.', '!', ';', '\n']).all(|sentence| super::announces_launch(sentence) || super::announces_work(sentence)
        || super::context::work_state::fold(sentence).split(|c: char| !c.is_alphanumeric()).all(|word| word.is_empty() || NODS.split(' ').any(|nod| nod == word)))
}

#[derive(Clone)]
pub(super) struct Backlog {
    /// A typed public topic paired with exactly one pending message token.
    public_query: Option<super::research::Request>,
    /// The question it waits behind, and the call that asked it.
    question: String,
    asking: Option<Call>,
    /// The user's words of the turn that asked: what a queued call is mediated against, and what a continuation goes on with.
    pub(super) request: String,
    /// Original chat text, kept apart from mediation input and the later confirmation reply.
    pub(super) original: Option<String>,
    /// The profile that turn was bound to.
    pub(super) profile: Option<String>,
    calls: VecDeque<Call>,
    /// The action calls of the reply past `MAX_QUEUED`.
    overflow: Vec<Call>,
    steps: VecDeque<PlanStep>,
    missing_agent: Option<MissingAgent>,
    /// The first approval is still open (`Some(true)`), or this paired backlog is already past it (`Some(false)`).
    pair_waiting: Option<bool>,
    /// Action tools the turn left refused, with the reason (the loop's `unrun`), never a security block.
    pub(super) refused: Vec<(String, String)>,
    /// How many tasks of the reply were already put to the user or run, the call that asked included.
    attended: usize,
    /// The call that asked and the ones queued behind it.
    total: usize,
    /// How the queued calls reached the engine: they are dispatched under this transport when the question is answered.
    transport: &'static str,
    /// Validated images attached in the turn that opened this backlog, so queued or continued calls can still share them.
    images: Vec<(usize, super::images::ImageInput)>,
    /// The question was only a means for the request, which goes on once it ran (`carry_on.rs`).
    means: bool,
    /// The queued launches the card of the open question lists: its «sí» is theirs too.
    pub(super) listed: Vec<super::carry_on::Listed>,
}

impl Backlog {
    pub(super) fn after_message(asking: &Call, query: &super::research::Request) -> Option<Self> {
        if asking.tool != "message_agent" { return None; }
        let mut backlog = Self::behind("", None, asking, &[], &[], &[], true)?;
        backlog.public_query = Some(query.clone());
        Some(backlog)
    }

    /// What the turn of `request` leaves when its call `asking` asks: `later` are the calls of the same reply after that
    /// one, `unrun` the actions the turn had left refused. `None` when it leaves nothing.
    #[cfg(test)]
    pub(super) fn after_ask(request: &str, profile: Option<&str>, asking: &Call, later: &[Call], unrun: &[(String, String)], remaining_steps: &[String]) -> Option<Self> {
        let steps: Vec<PlanStep> = remaining_steps.iter().filter_map(|s| PlanStep::new(s)).take(MAX_STEPS_QUEUED).collect();
        Self::after_ask_steps(request, profile, asking, later, unrun, &steps, !remaining_steps.is_empty())
    }

    pub(super) fn after_ask_steps(
        request: &str, profile: Option<&str>, asking: &Call, later: &[Call], unrun: &[(String, String)],
        remaining_steps: &[PlanStep], explicit_plan: bool,
    ) -> Option<Self> {
        Self::behind(request, profile, asking, later, unrun, remaining_steps, explicit_plan).filter(|b| b.has_calls() || b.unfinished())
    }

    /// `after_ask_steps`, also when nothing is left: whether the request itself was answered depends on what was asked
    /// (`keep_backlog`).
    pub(super) fn behind(
        request: &str, profile: Option<&str>, asking: &Call, later: &[Call], unrun: &[(String, String)],
        remaining_steps: &[PlanStep], explicit_plan: bool,
    ) -> Option<Self> {
        // A live test is a single independently approved plan, not a backlog of model actions.
        if asking.tool == super::live_test_tools::PLAN_TOOL { return None; }
        // Even an explicit model plan can repeat the handoff in different words.
        // The card already showed the whole outgoing message; do not re-draft it on approval.
        if asking.tool == "message_agent" && handoff_addenda(request) && later.iter().all(|c|
            READ_ONLY_TOOLS.contains(&c.tool.as_str()) || super::is_local_memory_write(&c.tool) || (c.tool == asking.tool && c.text("target") == asking.text("target")))
        { return None; }
        let mut actions = later.iter().filter(|call| !READ_ONLY_TOOLS.contains(&call.tool.as_str())
            && !super::is_local_memory_write(&call.tool)
            && !matches!(call.tool.as_str(), super::research::TOOL | super::research::FETCH | super::research::INTENT)).cloned();
        let calls: VecDeque<Call> = actions.by_ref().take(MAX_QUEUED).collect();
        let overflow: Vec<Call> = actions.collect();
        let refused = unrun.iter().filter(|(_, why)| !why.starts_with("Bloqueado por seguridad")).cloned().collect();
        let total = calls.len() + 1;
        let mut steps: VecDeque<PlanStep> = remaining_steps.iter().take(MAX_STEPS_QUEUED).cloned().collect();
        let missing_agent = MissingAgent::after_ask(request, asking);
        // The steps before a form were taken in its own turn: its answers bring no plan of their own.
        if missing_agent.is_none() && steps.is_empty() && !explicit_plan && !questionnaire::is_brief(request) {
            let inferred = PlanTracker::from_request(request).after_ask_steps(asking, later);
            steps.extend(inferred);
        }
        let pair_waiting = missing_agent.as_ref().map(|_| true);
        let mut backlog = Self { public_query: None, question: String::new(), asking: Some(asking.clone()), request: request.to_owned(), original: None, profile: profile.map(str::to_owned), calls, overflow, steps, missing_agent, pair_waiting, refused, attended: 1, total, transport: "envelope", images: Vec::new(), means: false, listed: Vec::new() };
        backlog.asked(&asking.tool);
        Some(backlog)
    }

    pub(super) fn is_behind(&self, question: &str) -> bool { self.question == question }
    pub(super) fn is_means(&self) -> bool { self.means }
    pub(super) fn has_images(&self) -> bool { !self.images.is_empty() }
    pub(super) fn queued(&self) -> &VecDeque<Call> { &self.calls }

    /// The listed launches go first: a question of another call must not leave them behind a second answer.
    pub(super) fn listed_first(&mut self) {
        let (first, rest): (Vec<Call>, Vec<Call>) = self.calls.drain(..).partition(|call| self.listed.iter().any(|l| l.is(call)));
        self.calls = first.into_iter().chain(rest).collect();
    }

    /// When a confirmation expires, queued or dependent actions must never auto-run; preserve only
    /// independent prose/consultation/read steps while noting any dropped actions for the ledger.
    pub(super) fn independent_after_expiry(mut self) -> (Option<Self>, Option<String>) {
        let mut independent = VecDeque::new();
        let mut dropped_steps = VecDeque::new();
        for step in self.steps.drain(..) {
            if matches!(step.kind, StepKind::Reply | StepKind::Read) {
                independent.push_back(step);
            } else {
                dropped_steps.push_back(step);
            }
        }
        self.steps = dropped_steps;
        let dropped_note = self.left_note();
        if independent.is_empty() {
            return (None, dropped_note);
        }
        self.calls.clear();
        self.overflow.clear();
        self.refused.clear();
        self.missing_agent = None;
        self.pair_waiting = None;
        self.steps = independent;
        self.attended = 1;
        self.total = 1;
        (Some(self), dropped_note)
    }

    /// What it holds, for when the same is asked again. Its calls were never answered, so the model makes them again, with
    /// what the user changed.
    fn asleep(mut self) -> Vec<PlanStep> {
        let pair = self.missing_agent.take().zip(self.asking.as_ref()).map(|(agent, asking)| PlanStep { text: agent.note(), ..PlanStep::again(&agent.call(asking)) });
        let calls: Vec<Call> = self.asking.take().into_iter().chain(self.calls.drain(..)).chain(self.overflow.drain(..)).collect();
        let waits = Arc::new(Waits { errands: calls.iter().map(|call| Errand::of(call, String::new())).collect(), woken: AtomicBool::new(false), ordered: AtomicBool::new(false) });
        let mut steps = Vec::new();
        for call in &calls {
            // The call of one of several agents goes back to the step that counts them.
            if !self.steps.iter_mut().filter_map(PlanStep::several_mut).any(|several| several.detach(call)) { steps.push(PlanStep::again(call)); }
        }
        steps.into_iter().chain(pair).chain(self.steps).map(|step| PlanStep { waits: Some(waits.clone()), ..step }).collect()
    }

    pub(super) fn with_original(mut self, original: Option<&str>) -> Self {
        if self.missing_agent.is_some() && original.is_some_and(|text| paired_agent_scopes(text) != paired_agent_scopes(&self.request)) {
            self.missing_agent = None;
            self.pair_waiting = None;
        }
        if self.pair_waiting.is_some() { self.filter_pair_launches(); }
        self.original = original.map(str::to_owned);
        self
    }

    fn filter_pair_launches(&mut self) {
        // Filter in place after applying the usual queue cap. Keep independent actions in their original order.
        let mut retained = false;
        let missing = self.missing_agent.as_ref();
        self.calls.retain(|call| {
            if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return true; }
            let keep = !retained && missing.is_some_and(|agent| agent.matches(call));
            retained |= keep;
            keep
        });
        self.overflow.retain(|call| !LAUNCH_TOOLS.contains(&call.tool.as_str()));
        self.refused.retain(|(tool, _)| !LAUNCH_TOOLS.contains(&tool.as_str()));
        self.total = self.attended + self.calls.len();
    }

    pub(super) fn without_more_launches(mut self) -> Self {
        self.missing_agent = None;
        self.pair_waiting = Some(false);
        self.filter_pair_launches();
        self
    }

    fn track_queued_pair(&mut self, call: &Call) {
        if self.pair_waiting.is_some() || !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return; }
        if let Some(agent) = MissingAgent::after_ask(self.original.as_deref().unwrap_or(&self.request), call) {
            self.missing_agent = Some(agent);
            self.pair_waiting = Some(true);
            self.filter_pair_launches();
        }
    }

    /// The backlog of a native turn: its queued calls came over the MCP bridge, so they read `mcp` when they run.
    pub(super) fn from_native_turn(mut self) -> Self { self.transport = "mcp"; self }

    /// The call that asked was confirmed and failed: a launch is not lost while the rest of its batch goes on.
    pub(super) fn asking_failed(&self, aether: &Aether, reply: &str) {
        if let Some(call) = &self.asking { aether.launch_failed(call, reply); }
    }

    /// It was confirmed and ran.
    pub(super) fn asking_ran(&self, aether: &Aether) {
        if let Some(call) = &self.asking { aether.handed_over(call); }
    }

    pub(super) fn has_calls(&self) -> bool { !self.calls.is_empty() }

    /// Whether a continuation is needed for a refused action, an overflow call, or a remaining step.
    pub(super) fn unfinished(&self) -> bool { self.public_query.is_some() || self.has_steps() || self.missing_agent.is_some() || !self.refused.is_empty() || !self.overflow.is_empty() }

    pub(super) fn has_steps(&self) -> bool { !self.steps.is_empty() }

    pub(super) fn tracks_pair(&self) -> bool { self.pair_waiting.is_some() }

    pub(super) fn pending_labels(&self) -> Vec<String> {
        if self.public_query.is_some() { return vec!["Consultar la web después del mensaje".into()]; }
        bounded_labels(self.calls.iter().chain(&self.overflow).map(call_label)
            .chain(self.refused.iter().map(|(tool, why)| format!("{tool} ({why})")))
            .chain(self.steps.iter().map(PlanStep::label)).chain(self.missing_agent.iter()
                .filter(|agent| !self.calls.iter().any(|call| agent.matches(call))).map(MissingAgent::note)), 3 * MAX_QUEUED)
    }

    /// Edits hand concrete calls back to the model too. Count those ahead of the textual steps so reissuing
    /// one of them does not consume a later clause that has yet to get a call of its own.
    pub(super) fn edit_remaining_steps(&self) -> Vec<PlanStep> {
        if !self.has_steps() { return Vec::new(); }
        self.calls.iter().chain(&self.overflow).take(MAX_QUEUED).filter_map(|call| PlanStep::new(&call_label(call))).chain(self.steps.iter().cloned()).collect()
    }

    fn should_continue(&self, ran: bool) -> bool {
        self.has_steps() || !self.overflow.is_empty() || (ran && (self.means || !self.refused.is_empty())) || self.missing_agent.is_some()
    }

    /// The next queued call, with its place among the tasks of its reply («N de M»).
    pub(super) fn next(&mut self) -> Option<(Call, usize, usize)> {
        let call = self.calls.pop_front()?;
        self.attended += 1;
        Some((call, self.attended, self.total))
    }

    /// A call of `tool` got as far as its question: whatever the turn refused that tool for is behind it. Left in the
    /// list, the continuation would tell the model to call again something the user is already deciding.
    pub(super) fn asked(&mut self, tool: &str) {
        let tool = clean(tool, 40);
        self.refused.retain(|(t, _)| *t != tool);
    }

    /// Keeps the refused list as the turn loop keeps `unrun`: a tool that ran is no longer refused, one refused now is.
    pub(super) fn record(&mut self, tool: &str, result: &str) {
        self.asked(tool);
        if let Some(why) = super::refusal::why(result) {
            if !why.starts_with("Bloqueado por seguridad") { self.refused.push((clean(tool, 40), clean(why, 160))); }
        }
    }

    /// What the model is told, when it goes on with the request, about what is still not done: the refused actions and
    /// the calls that were not queued.
    pub(super) fn unfinished_seed(&self) -> Vec<String> {
        let mut seeds: Vec<String> = self.refused.iter().take(3).map(|(tool, why)| format!(
            "[AETHER] refused earlier in this same request and still not done: {tool} ({}). The request is not finished: if what was just confirmed removes that reason, call {tool} again now, in this reply.\n",
            why.trim().trim_end_matches('.'),
        )).collect();
        seeds.extend(self.overflow.iter().map(|call| not_run_seed("asked in the same reply and never run (only its first calls are queued)", call)));
        seeds
    }

    /// Everything that waits, as results for a model step that takes the request over (the step after a confirmed
    /// edit): the model calls again what is still needed, and its turn keeps a backlog of its own if it asks.
    pub(super) fn handover(&self) -> Vec<String> {
        let mut seeds: Vec<String> = self.calls.iter().map(|call| not_run_seed("queued from the reply that proposed the edit, not run yet", call)).collect();
        seeds.extend(self.unfinished_seed());
        seeds
    }

    /// The ledger note of what a closed question left undone, so the model can offer it again. `None`: nothing was left.
    pub(super) fn left_note(&self) -> Option<String> {
        if !self.has_calls() && !self.unfinished() { return None; }
        let each = (LEFT_CHARS / (self.calls.len() + self.overflow.len()).max(1)).max(80);
        let mut items: Vec<String> = self.calls.iter().chain(&self.overflow).map(|call| call_text(call, each)).collect();
        items.extend(self.refused.iter().take(3).map(|(tool, why)| format!("{tool} (se rechazó: {})", clean(why, 120))));
        items.extend(self.steps.iter().map(PlanStep::label));
        items.extend(self.missing_agent.iter().map(MissingAgent::note));
        Some(format!("quedaron sin hacer estos encargos de la petición «{}», en cola tras una pregunta que se cerró: {}", clean(&self.request, 200), items.join("; ")))
    }
}

fn call_label(call: &Call) -> String {
    let hint = call_hint(call);
    if hint.is_empty() { call.tool.clone() } else { format!("{}: {hint}", call.tool) }
}

/// A queued call in a line: its tool and its arguments.
pub(super) fn call_text(call: &Call, max: usize) -> String {
    // A queued UI proposal is not authorization, and may include private input.
    if call.tool.starts_with("computer_") { return clean(&call.tool, max); }
    // Unvalidated web proposals can be queued behind another question. Do not echo their arguments.
    if matches!(call.tool.as_str(), super::research::TOOL | super::research::FETCH | super::research::INTENT) { return clean(&call.tool, max); }
    clean(&format!("{} {}", clean(&call.tool, 40), call.args), max)
}

/// One call the model never got a result for, as a line of the results it reads next.
fn not_run_seed(what: &str, call: &Call) -> String {
    format!("[AETHER] {what}: {}. Call it again now, in this reply, if it is still needed.\n", call_text(call, 400))
}

/// What the user is told about a queued call that ran without asking, in one line.
fn queued_line(call: &Call, result: &str) -> String {
    let tool = clean(&call.tool, 40);
    if let Some(why) = super::refusal::why(result) {
        return format!("No se ejecutó: {} — {}.", super::unlaunched::label(call), clean(why, 160).trim().trim_end_matches('.'));
    }
    match result.strip_prefix("done: ") {
        Some(done) => format!("Hecho ({tool}): {}", clean(done, 200)),
        None => format!("{tool}: {}", clean(result, 200)),
    }
}

/// What goes on after an answered question, for the turn that answered it.
pub(super) struct Resume<'a> {
    /// What the answer itself got as a reply, and whether the screen already has it.
    pub head: String,
    pub head_spoken: bool,
    /// The answer was a yes and what it confirmed ran.
    pub ran: bool,
    /// The confirmation had already expired before the user answered it.
    pub expired: bool,
    /// The answer was a typed yes in time, whatever became of the action: a spoken one covers nothing but its question.
    pub yes: bool,
    /// The whole result of a question that was only a means, when the chat was told something shorter.
    pub evidence: Option<String>,
    /// What was confirmed (`Pending::summary`).
    pub confirmed: String,
    pub user_limit: usize,
    pub history: &'a [(String, String)],
    pub session_id: Option<&'a str>,
    pub engine: &'a crate::assistant::engine::EngineSnapshot,
    pub save_transcript: bool,
}

/// Model step budget for a continuation after an answer: what is left of a request can be most of it.
pub(super) const CONTINUE_STEPS: usize = 24;

impl Aether {
    /// What stays the same while a question is the same one: a launch keeps its id from the picker (even after
    /// expiry, so `take_backlog_on_expiry` still recognizes it) to its approval card, an action its single-use token,
    /// an operation what it would do.
    pub(super) fn question_identity(&self) -> Option<String> {
        // Also read while a turn that panicked unwinds (`waits::Unasked`).
        let slot = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(match slot.as_ref()? {
            Pending::LaunchApproval(approval, _) => format!("launch:{}", approval.id),
            Pending::Selection(s) => format!("launch:{}", s.id()),
            Pending::Action { token, .. } => format!("action:{token}"),
            Pending::Batch(batch) => format!("batch:{}", batch.id),
            Pending::Op { op, .. } => format!("{}:{}", op.kind(), clean(&op_summary(op), 300)),
        })
    }

    /// Keeps `backlog` behind the question open now. With no question open nothing would ever take it up, so what it
    /// held is noted for the model instead. The card of a command typed beside the turn is none of it: its yes starts
    /// nothing else.
    pub(super) fn keep_backlog(&self, backlog: Option<Backlog>) {
        let question = self.question_identity().filter(|_| !self.question_is_beside());
        // The user's own words say what they are after; around them a turn may carry some of AETHER's (`Answered::brief`).
        let backlog = backlog.map(|mut b| { b.means = self.open_question_is_means(&questionnaire::chosen(&b.request)); b.listed.clear(); b });
        let Some(mut backlog) = backlog.filter(|b| b.has_calls() || b.unfinished() || b.means) else {
            // A launch of the batch that did not start stays in sight while one of its questions is open.
            self.publish_tasks(if question.is_some() { self.with_unlaunched(Vec::new()) } else { Vec::new() });
            return;
        };
        match question {
            Some(question) => {
                backlog.question = question;
                if backlog.images.is_empty() {
                    backlog.images = self.turn_images.lock().unwrap().clone();
                }
                let labels = self.with_unlaunched(backlog.pending_labels());
                let mut slot = self.backlog.lock().unwrap();
                if self.stop.load(Ordering::SeqCst) { return; }
                *slot = Some(backlog);
                drop(slot);
                self.publish_tasks(labels);
            }
            None => { self.note_left(&backlog); self.publish_tasks(Vec::new()); }
        }
    }

    /// The backlog that waits behind `question`, taken out. One kept behind another question is dropped, with a note of
    /// what it held: that question closed without an answer.
    pub(super) fn take_backlog(&self, question: Option<&str>) -> Option<Backlog> {
        let backlog = self.backlog.lock().unwrap().take()?;
        // A matching take transfers ownership to the running turn, not out of the visible queue.
        if question == Some(backlog.question.as_str()) { return Some(backlog); }
        self.publish_tasks(Vec::new());
        self.note_left(&backlog);
        None
    }

    /// The backlog that waits behind `question`, taken out when the question expired: queued/dependent actions
    /// are dropped and noted for the ledger, while independent prose/consultation/read steps are preserved.
    /// With `wanted` the late answer was a yes: asked for again, what is dropped goes on from there (`set_backlog_aside`).
    pub(super) fn take_backlog_on_expiry(&self, question: Option<&str>, wanted: bool) -> Option<Backlog> {
        let backlog = self.backlog.lock().unwrap().take()?;
        if question != Some(backlog.question.as_str()) {
            self.publish_tasks(Vec::new());
            self.note_left(&backlog);
            return None;
        }
        if wanted {
            let steps: Vec<PlanStep> = backlog.clone().asleep().into_iter().filter(|s| s.kind == StepKind::Action).collect();
            *self.aside.lock().unwrap() = Some(Aside { steps, messages: ASIDE_MESSAGES });
        }
        let (independent, dropped_note) = backlog.independent_after_expiry();
        if let Some(note) = dropped_note { self.ledger.note(&note); }
        if independent.is_none() { self.publish_tasks(Vec::new()); }
        independent
    }

    /// Drops what waits, in silence: «parar todo», `forget`, a new conversation.
    pub(super) fn drop_backlog(&self) {
        *self.aside.lock().unwrap() = None;
        *self.backlog.lock().unwrap() = None;
        self.drop_unlaunched();
        self.publish_tasks(Vec::new());
    }

    /// A turn nobody wrote begins (`waits.rs`), so no question is open: what still waits behind one that expired is set
    /// aside, as the next message would. What was already aside stays for the user.
    pub(super) fn close_expired_backlog(&self) {
        let closed = self.backlog.lock().unwrap().as_ref().map(|backlog| backlog.question.clone());
        if closed.is_some() { self.set_backlog_aside(closed.as_deref()); }
    }

    /// The plan of a new message: what it asks for, after what the ones before it left for when the same is asked again.
    pub(super) fn plan_for(&self, user: &str) -> Vec<PlanStep> {
        // Its question went without an answer (the minute of the model picker ran out): closed like any other.
        let closed = self.backlog.lock().unwrap().as_ref().map(|backlog| backlog.question.clone());
        self.set_backlog_aside(closed.as_deref());
        let mut steps = {
            let mut slot = self.aside.lock().unwrap();
            *slot = slot.take().and_then(|aside| aside.after(user));
            slot.as_ref().map(|aside| aside.steps.clone()).unwrap_or_default()
        };
        steps.extend(PlanTracker::from_request(user).into_steps());
        steps
    }

    /// Another message closed the question. Nothing that waited behind it runs, and the model reads what was left. If the
    /// same is asked again it goes on from there, every action with a question of its own.
    pub(super) fn set_backlog_aside(&self, question: Option<&str>) {
        let taken = self.backlog.lock().unwrap().take();
        self.set_unlaunched_aside();
        self.publish_tasks(Vec::new());
        let Some(backlog) = taken else { return };
        self.note_left(&backlog);
        // Nothing waited but the answer to the request itself: the new message takes its place.
        if !backlog.has_calls() && !backlog.unfinished() { return; }
        if question == Some(backlog.question.as_str()) { *self.aside.lock().unwrap() = Some(Aside { steps: backlog.asleep(), messages: ASIDE_MESSAGES }); }
    }

    /// The model ends its turn asking the user something. What the request still needs waits for the answer, which says
    /// nothing of it («con opus»).
    pub(super) fn keep_for_the_answer(&self, plan: Vec<PlanStep>, said: &str) {
        let Some(first) = plan.iter().position(|s| s.waits.is_none() && s.kind == StepKind::Action) else { return };
        // A long answer already told what there was to tell.
        let told = said.chars().count() > QUESTION_CHARS;
        let steps = plan.into_iter().skip(first).filter(|s| s.waits.is_none() && (s.kind == StepKind::Action || !told)).map(|s| PlanStep { latent: true, ..s }).collect();
        *self.aside.lock().unwrap() = Some(Aside { steps, messages: 1 });
    }

    /// Pending work excludes the call currently running or waiting for confirmation.
    /// An expired question hides stale waiting tasks from the UI; if the expired confirmation is still in `pending`
    /// awaiting a late answer, independent prose/read steps stay ready to answer on that reply while queued actions close.
    pub fn pending_tasks(&self) -> Vec<String> {
        if self.backlog.lock().unwrap().is_some() && self.question_expires().is_none() {
            let still_pending = self.pending.lock().unwrap().is_some();
            if still_pending {
                let mut slot = self.backlog.lock().unwrap();
                if let Some(backlog) = slot.take() {
                    let (independent, dropped_note) = backlog.independent_after_expiry();
                    *slot = independent;
                    drop(slot);
                    if let Some(note) = dropped_note { self.ledger.note(&note); }
                }
                self.publish_tasks(Vec::new());
            } else {
                self.close_backlog();
            }
        }
        self.live_tasks.lock().unwrap().clone()
    }

    pub(super) fn publish_tasks(&self, tasks: Vec<String>) {
        let mut current = self.live_tasks.lock().unwrap();
        if *current == tasks || (!tasks.is_empty() && self.stop.load(Ordering::SeqCst)) { return; }
        current.clone_from(&tasks);
        drop(current);
        self.emit(AetherEvent::Tasks { tasks });
    }

    /// Drops what waits and notes it for the model's next prompt: the question closed on something that was not an answer.
    pub(super) fn close_backlog(&self) {
        *self.aside.lock().unwrap() = None;
        let taken = self.backlog.lock().unwrap().take();
        self.set_unlaunched_aside();
        self.publish_tasks(Vec::new());
        if let Some(backlog) = taken { self.note_left(&backlog); }
    }

    fn note_left(&self, backlog: &Backlog) {
        if let Some(note) = backlog.left_note() { self.ledger.note(&note); }
    }

    /// Goes on with what waited behind the question just answered, and returns the whole reply of the turn. The reply to
    /// the answer comes first; then a line for each queued call that ran; then the question of the first one that asks
    /// («Siguiente encargo (N de M)»), with the rest kept behind it. Explicit remaining work continues even after a
    /// cancellation or failure; refused-only work still requires an action that ran.
    /// Nothing runs after a stop, and with nothing to go on with the reply is the answer's own, said once.
    pub(super) fn resume_backlog(&self, mut backlog: Backlog, resume: Resume) -> String {
        let Resume { head, head_spoken, ran, expired, yes, evidence, confirmed, user_limit, history, session_id, engine, save_transcript } = resume;
        let say_head = || if !head_spoken { self.speak_turn(&head, true, save_transcript); };
        // A question the answered task opened itself (the delegation after a failed check) is the one open now. The card of
        // a command typed beside the turn is not: nothing waits behind it.
        if self.pending.lock().unwrap().is_some() && !self.question_is_beside() {
            self.keep_backlog(Some(backlog));
            say_head();
            return head;
        }
        let stopped = || self.stop.load(Ordering::SeqCst);
        // The answer's own reply reaches the screen before the next card does.
        say_head();
        if let Some(query) = backlog.public_query.take() {
            self.publish_tasks(Vec::new());
            if stopped() || !ran || !yes || expired || self.read_only_host() { return head; }
            // Only the original, independent user request can run here.
            let answer = self.native_web_answer(query, engine);
            return format!("{head}\n\n{}", self.publish_web_answer(answer, save_transcript));
        }
        if backlog.pair_waiting == Some(true) {
            backlog.pair_waiting = Some(false);
            if !ran {
                backlog.missing_agent = None;
                backlog.filter_pair_launches();
            }
        }
        if stopped() || !(backlog.has_calls() || backlog.should_continue(ran)) {
            self.publish_tasks(Vec::new());
            return head;
        }
        // Restore the original turn's images while dispatching queued/continued calls from this backlog.
        let restored_images = if !backlog.images.is_empty() && self.turn_images.lock().unwrap().is_empty() {
            *self.turn_images.lock().unwrap() = backlog.images.clone();
            Some(TurnImages(&self.turn_images))
        } else {
            None
        };
        let _ = &restored_images;
        let mut said: Vec<String> = Vec::new();
        let mut results: Vec<String> = Vec::new();
        let mut asked = false;
        let mut asked_live_plan = false;
        while !stopped() {
            let Some((call, place, total)) = backlog.next() else { break };
            if backlog.missing_agent.as_ref().is_some_and(|agent| agent.matches(&call)) {
                // The concrete second call is being attended; do not send it back to the model as inferred work.
                backlog.missing_agent = None;
            }
            self.publish_tasks(self.with_unlaunched(backlog.pending_labels()));
            // The rows and questions of a call read the transport it came over, not the thread of the user's answer.
            let _transport = crate::persistence::transport_scope(backlog.transport);
            let listed = backlog.listed.iter().find(|l| yes && l.is(&call)).cloned();
            let accepting = listed.is_some().then(|| super::carry_on::Accepting::new(&self.accepting_batch));
            let outcome = self.dispatch_call_with_origin(&call, &backlog.request, backlog.profile.as_deref(), None, context::TOOL_RESULT_BYTES.saturating_sub(128), None, backlog.original.as_deref());
            self.track_launch(&call, &outcome, super::unlaunched::Origin::Queue);
            match outcome {
                ToolOutcome::Result(text) => {
                    backlog.record(&call.tool, &text);
                    if text.starts_with("refused: ") { backlog.steps.iter_mut().filter_map(PlanStep::several_mut).any(|several| several.detach(&call)); }
                    self.publish_tasks(self.with_unlaunched(backlog.pending_labels()));
                    said.push(queued_line(&call, &text));
                    results.push(format!("tool: {} -> {}\n", clean(&call.tool, 30), clean(&text, 400)));
                }
                ToolOutcome::Ask(question) => {
                    let accepted = listed.and_then(|l| self.accept_listed(&l));
                    drop(accepting);
                    if let Some((done, started)) = accepted {
                        backlog.asked(&call.tool);
                        results.push(format!("tool: {} -> {}\n", clean(&call.tool, 30), clean(&done, 400)));
                        if started {
                            self.handed_over(&call);
                            // The card already said where each one works.
                            said.push(done.lines().filter(|l| !l.trim().is_empty() && !["- **Carpeta:**", "- **Rama:**", "- **Por comprobar:**", "- Web:"].iter().any(|b| l.starts_with(b))).collect::<Vec<_>>().join("\n"));
                        } else {
                            said.push(format!("{}: {done}", super::unlaunched::label(&call)));
                            self.launch_failed(&call, &done);
                        }
                        continue;
                    }
                    said.push(format!("Siguiente encargo ({place} de {total}){}: {question}", super::unlaunched::of_mission(&call)));
                    backlog.asked(&call.tool);
                    backlog.track_queued_pair(&call);
                    backlog.asking = Some(call.clone());
                    asked = true;
                    asked_live_plan = call.tool == super::live_test_tools::PLAN_TOOL;
                    break;
                }
            }
        }
        let answered = match &evidence {
            Some(result) => context::tool_text_flagged(result, context::TOOL_RESULT_BYTES).0,
            None => clean(&head, 300),
        };
        let mut reply = head;
        if !said.is_empty() {
            let more = said.join("\n\n");
            self.speak_turn(&more, true, save_transcript);
            reply = format!("{reply}\n\n{more}");
        }
        if asked {
            if !stopped() && !asked_live_plan {
                self.keep_backlog(Some(backlog));
            } else if asked_live_plan {
                self.publish_tasks(Vec::new());
            }
            return reply;
        }
        if stopped() || !backlog.should_continue(ran) {
            self.publish_tasks(Vec::new());
            return reply;
        }
        let status = if ran {
            "the user confirmed, and it was done"
        } else if expired {
            "the preceding confirmation expired and was NOT executed; do not retry or launch it"
        } else {
            "the preceding action failed or was cancelled; do not retry it"
        };
        let mut seeds = vec![format!("[AETHER] {status}: {} -> {}\n", clean(&confirmed, 300), answered)];
        if ran && backlog.means {
            seeds.push("[AETHER] That was only a step towards the user's request, which is still not answered. Go on with it now, from this result, until it is done or answered; do not end by announcing what you will do next.\n".into());
        }
        seeds.extend(results);
        seeds.extend(backlog.unfinished_seed());
        let independent = backlog.has_steps() || !backlog.overflow.is_empty() || !backlog.refused.is_empty();
        let missing = backlog.missing_agent.as_ref().filter(|_| !independent);
        if independent {
            if let Some(agent) = backlog.missing_agent.as_ref() {
                // Let the existing continuation handle independent unfinished work in order, without more launches.
                let note = self.finish_turn(&agent.note(), save_transcript);
                reply = format!("{reply}\n\n{note}");
            }
        }
        if let Some(agent) = missing { seeds.push(agent.seed()); }
        let mut remaining_steps: Vec<PlanStep> = backlog.overflow.iter().take(MAX_QUEUED)
            .filter_map(|call| PlanStep::new(&call_label(call)))
            .chain(backlog.steps.iter().cloned())
            .collect();
        // A means is not the action: what it was for is still to be done, whatever else was asked with it.
        let read_or_reply_only = !(ran && backlog.means) && !backlog.steps.is_empty()
            && backlog.steps.iter().all(|s| matches!(s.kind, StepKind::Reply | StepKind::Read))
            && backlog.overflow.is_empty() && (!ran || backlog.refused.is_empty()) && missing.is_none();
        let check_remains = PlanTracker::has_check(&remaining_steps);
        let gate = if read_or_reply_only && check_remains {
            let texts: Vec<&str> = remaining_steps.iter().map(|s| s.text.as_str()).collect();
            seeds.push(format!(
                "[AETHER] The preceding action is resolved. Continue only the remaining part(s) of the user's request: {}. You may run their requested checks and repair the requested work if a check finds a problem, but do not repeat the resolved action or launch/propose an agent.\n",
                texts.join("; "),
            ));
            ToolGate::Pair(PairContinuation::NoMoreLaunches)
        } else if read_or_reply_only {
            let texts: Vec<&str> = remaining_steps.iter().map(|s| s.text.as_str()).collect();
            seeds.push(format!(
                "[AETHER] The preceding action is already resolved. Complete ONLY the remaining independent part(s) of the user's request: {}. You may use read-only tools if you need to inspect code, docs, or state to answer accurately, but DO NOT repeat the previous action or start/propose any mutating action or agent launch.\n",
                texts.join("; "),
            ));
            remaining_steps.clear();
            ToolGate::ReadOnly
        } else {
            missing.map(PairContinuation::Recover)
                .or_else(|| backlog.pair_waiting.map(|_| PairContinuation::NoMoreLaunches))
                .map_or(ToolGate::Normal, ToolGate::Pair)
        };
        let limit = CONTINUE_STEPS;
        let left: Vec<String> = remaining_steps.iter().map(PlanStep::label).collect();
        match self.think_with_origin(&backlog.request, user_limit, history, session_id, engine, backlog.profile.as_deref(), seeds, remaining_steps, limit, false, None, backlog.original.as_deref(), gate) {
            Ok(continued) if !continued.is_empty() => {
                let shown = evidence.filter(|_| super::carry_on::stopped_short(&continued) && !stopped())
                    .map(|result| format!("\n\n{}", self.finish_turn(&result, save_transcript))).unwrap_or_default();
                format!("{reply}\n\n{continued}{shown}")
            }
            Err(e) if !left.is_empty() && missing.is_none() && !stopped() => {
                self.publish_tasks(Vec::new());
                let note = self.finish_turn(&left_undone(&format!("No pude seguir con el resto del pedido: {}", clean(&e.message, 200)), &left), save_transcript);
                format!("{reply}\n\n{note}")
            }
            _ => {
                self.publish_tasks(Vec::new());
                if let Some(agent) = missing.filter(|_| !stopped()) {
                    let note = self.finish_turn(&agent.note(), save_transcript);
                    format!("{reply}\n\n{note}")
                } else if let Some(result) = evidence.filter(|_| !stopped()) {
                    // The model could not go on: the user gets at least what was read.
                    let shown = self.finish_turn(&result, save_transcript);
                    format!("{reply}\n\n{shown}")
                } else { reply }
            }
        }
    }
}
