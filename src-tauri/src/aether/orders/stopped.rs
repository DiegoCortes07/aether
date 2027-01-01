//! What an agent that stopped leaves behind: a branch that can be joined, something missing, or a question. What is in its
//! folder counts more than what it says of it, because its words are only words. Pure, so that each case is one line of a
//! test.
use super::driver::Look;
use super::model::{cut, Errand};
use crate::aether::investigation_intent::fold;

/// Characters of its question that reach the user, and of what it says that is missing.
const QUESTION_CHARS: usize = 900;
const REASON_CHARS: usize = 240;
/// The notice of an account with nothing left is the whole message. A long one only talks about it.
const NOTICE_CHARS: usize = 400;
/// Its closing line is the last one, or one of the last.
const LAST_LINES: usize = 4;

/// What is in its folder, read from Git.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// Where its branch starts, and where it ends.
    pub base: String,
    pub head: String,
    /// The paths of what no commit holds.
    pub loose: Vec<String>,
    /// A merge, or another operation of Git, that was not finished.
    pub halfway: bool,
}

/// How it closed, by the line it is asked to close with.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Close { Yes, No(String), Nothing(String), Unsaid }

/// What to make of an agent that closed its turn with `text`. `asks`: it ends with a question.
pub fn closed(errand: &Errand, left: &Left, text: &str, asks: bool) -> Look {
    let close = close(text);
    if close == Close::Unsaid {
        if out_of_quota(text) { return Look::NoQuota(cut(text, REASON_CHARS)); }
        // One that did its work and offers to do more has asked nothing about it.
        let whole = left.head != left.base && left.loose.is_empty() && !left.halfway;
        if asks && !(whole && offers(text)) { return Look::Asks { what: question(text), here: true }; }
    }
    let why = match &close { Close::No(why) | Close::Nothing(why) => why.as_str(), _ => "" };
    if needs_the_user(why) { return Look::Asks { what: question(text), here: true }; }
    if left.halfway { return Look::Unfinished("quedó una operación de Git a medias en su carpeta".to_owned()); }
    if !left.loose.is_empty() { return Look::Unfinished(loose(&left.loose)); }
    match &close {
        Close::No(why) if !only_checks(why) => return Look::Unfinished(match why.as_str() {
            "" => "cerró diciendo que su rama no está lista, sin decir por qué".to_owned(),
            why => format!("al cerrar dijo que no está lista: {}", cut(why, REASON_CHARS)),
        }),
        Close::Nothing(why) if why.is_empty() => return Look::Unfinished("dijo que no cambió nada, sin decir por qué".to_owned()),
        Close::Nothing(why) if gave_up(why) => return Look::Unfinished(format!("no cambió nada: {}", cut(why, REASON_CHARS))),
        // Nothing to change is a result too. One that was sent to repair something has to change something.
        Close::Nothing(_) if matches!(errand, Errand::Task | Errand::Fix { slow: true, .. }) => {}
        _ if left.head == left.base => return Look::Unfinished("no dejó ningún commit en su rama".to_owned()),
        _ => {}
    }
    Look::Ready(left.head.clone())
}

fn loose(paths: &[String]) -> String {
    let shown: Vec<&str> = paths.iter().take(3).map(String::as_str).collect();
    let more = if paths.len() > shown.len() { format!(" y {} más", paths.len() - shown.len()) } else { String::new() };
    format!("quedó trabajo sin commit: {}{more}", shown.join(", "))
}

/// The line it was asked to close with, as agents write it: in bold, with a dot at the end, or followed by something else.
fn close(text: &str) -> Close {
    const ASKED: &str = "RAMA LISTA PARA INTEGRAR";
    const NOTHING: &str = "SIN CAMBIOS";
    let edge = |c: char| c.is_whitespace() || matches!(c, '*' | '_' | '`' | '#' | '>' | '-' | '•');
    let reason = |said: &str| said.trim_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '_' | '`' | ',' | ':' | ';' | '.' | '-' | '–' | '—' | '(' | ')')).to_owned();
    let after = |line: &str, start: &str| line.get(..start.len()).filter(|head| head.eq_ignore_ascii_case(start)).map(|_| line[start.len()..].to_owned());
    // A word that only begins like the answer is another word.
    let word = |said: &str, word: &str| said.strip_prefix(word).filter(|rest| !rest.starts_with(char::is_alphanumeric)).map(str::to_owned);
    for line in text.lines().rev().map(|line| line.trim_matches(edge)).filter(|line| !line.is_empty()).take(LAST_LINES) {
        if line == "AETHER:TASK_DONE" { return Close::Yes; }
        if let Some(said) = after(line, ASKED) {
            let said = said.trim_start_matches(|c: char| edge(c) || c == ':');
            let lower = said.to_lowercase();
            if word(&lower, "sí").or_else(|| word(&lower, "si")).is_some() { return Close::Yes; }
            if word(&lower, "no").is_some() { return Close::No(reason(&said[2..])); }
        }
        if let Some(why) = after(line, NOTHING).filter(|rest| !rest.starts_with(char::is_alphanumeric)) { return Close::Nothing(reason(&why)); }
    }
    Close::Unsaid
}

/// Whether it closed with the line it is asked to close with, whatever it says.
pub fn says_it_closed(text: &str) -> bool { close(text) != Close::Unsaid }

fn has(text: &str, words: &[&str]) -> bool { words.iter().any(|word| text.contains(word)) }

/// What it waits for can only come from the user: a decision, or a way in.
fn needs_the_user(why: &str) -> bool {
    has(&fold(why), &["decision", "decidas", "decidir", "tu respuesta", "respondas", "confirmes", "tu confirmacion", "autoriz", "permiso",
        "sin acceso", "falta acceso", "credencial", "contrasena", "iniciar sesion", "aprob"])
}

/// Only the checks, the joining or the publishing are missing, which is what comes after an agent and is not its work. What
/// failed on the base before it is seen by the checks too.
fn only_checks(why: &str) -> bool {
    let why = fold(why);
    if has(&why, &["preexist", "ya fallaba", "ya fallaban", "fallan en main", "fallaban antes", "ajen"]) { return true; }
    has(&why, &["valid", "verific", "comprob", "prueba", "test", "compil", "build", "suite", "integr", "merge", "push", "publica", "nube", "revision"])
        && !has(&why, &["fall", "error", "implement", "escrib", "rompe", "roto", "bloque", "no pude", "no pudo", "no se pudo", "conflict", "arregl", "corregir", "broken", "fail"])
}

fn gave_up(why: &str) -> bool {
    has(&fold(why), &["bloque", "interrump", "abort", "fallo", "fallaron", "error", "no pude", "no pudo", "no se pudo", "pendiente"])
}

/// The account its program works with has nothing left for now.
pub fn out_of_quota(text: &str) -> bool {
    if text.chars().count() > NOTICE_CHARS { return false; }
    has(&fold(text), &["usage limit", "limit reached", "hit your limit", "hit your usage", "limite de uso", "rate limit", "rate_limit", "ratelimit", "quota",
        "cuota", "resource_exhausted", "resource exhausted", "credit balance", "out of credits", "sin creditos", "too many requests", "status 429", "error 429", "http 429"])
}

/// Its program works with no account now, and only the user can open one.
pub fn signed_out(text: &str) -> bool {
    text.chars().count() <= NOTICE_CHARS && has(&fold(text), &["/login", "please log in", "please sign in", "not logged in", "invalid api key", "authentication_error",
        "oauth token", "token has expired", "session expired", "inicia sesion", "iniciar sesion", "401 unauthorized"])
}

/// Its last question offers to do something more, and is not about which of two things to do.
fn offers(text: &str) -> bool {
    let plain = fold(text);
    let start = plain.rfind('¿').map(|at| at + '¿'.len_utf8());
    let asked = match start {
        Some(at) => &plain[at..],
        None => plain.rsplit(['.', '!', '\n', ':']).find(|part| part.contains('?')).unwrap_or_default(),
    }.trim();
    let offer = ["quieres que", "te gustaria que", "deseas que", "necesitas que", "hago tambien", "would you like me to", "do you want me to", "want me to", "should i also", "shall i also"];
    offer.iter().any(|start| asked.starts_with(start)) && !has(asked, &[" o ", " or ", ","])
}

/// The end of what it said, whole paragraphs while they fit: what it asks is there, with what it needs to be understood.
fn question(text: &str) -> String {
    let parts: Vec<&str> = text.split("\n\n").map(str::trim).filter(|part| !part.is_empty()).collect();
    let (mut from, mut size) = (parts.len(), 0);
    while from > 0 {
        let more = parts[from - 1].chars().count();
        if size + more > QUESTION_CHARS { break; }
        (from, size) = (from - 1, size + more);
    }
    if from < parts.len() { return parts[from..].join("\n\n"); }
    let count = text.chars().count();
    format!("…{}", text.chars().skip(count.saturating_sub(QUESTION_CHARS - 1)).collect::<String>().trim_start())
}
