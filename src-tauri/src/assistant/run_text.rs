//! Credentials in a command line and in what it printed. It knows a commit id, a long name, a flag and a count, which the
//! reader of messages and files (`redact`) masks to be safe. A known key format, a header, a login in an address and a
//! value under a secret's name are masked here too.
use super::{compares_a_key, each_token, has_secret_prefix, is_delim, looks_secret, past_quotes, sensitive_key, strip_pem, REDACTED, SCHEMES};
use std::borrow::Cow;

#[cfg(test)]
mod tests;

pub(crate) fn redact_command(text: &str) -> String { read(text, true) }
pub(crate) fn redact_output(text: &str) -> String { read(text, false) }

/// What holds a credential by its name, and what after such a word says that the value is something else.
const NOUNS: &[&str] = &["password", "passwd", "passphrase", "secret", "secrets", "token", "tokens", "apikey", "credential", "credentials", "authorization"];
const ABOUT: &[&str] = &[
    "file", "path", "stdin", "name", "names", "env", "dir", "folder", "url", "uri", "type", "count", "counts", "limit", "length", "len", "size", "usage", "used", "total",
    "expiry", "expires", "expiration", "ttl", "format", "helper", "manager", "store", "provider", "prompt", "policy", "scope", "scopes",
];
/// Keys that open nothing, and the ones that do when they are written in one word (`apiKey`).
const OPEN_KEYS: &[&str] = &["primary", "foreign", "public", "cache", "sort", "partition", "unique", "row", "object", "map", "hot", "registry", "event", "index", "idempotency"];
const SHUT_KEYS: &[&str] = &["api", "private", "secret", "access", "auth", "signing", "encryption", "service", "master", "account"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Named { No, Mentions, Yes }

/// The next word is the value of a name, the credential of a scheme (`Bearer x`) or a login (`-u x`). `set`: it is written
/// as a value (`NAME="x"`, `--name x`), which prose and code do not do (`unexpected token: name`, `token = next()`).
#[derive(Clone, Copy)]
enum Next<'a> { Nothing, Value { name: &'a str, set: bool }, Scheme, Login { always: bool } }

/// `apiKey-prod` as `api`, `key`, `prod`.
fn parts(name: &str) -> Vec<String> {
    let (mut parts, mut last) = (vec![String::new()], ' ');
    for c in name.trim_matches(|c: char| !c.is_alphanumeric()).chars() {
        if !c.is_alphanumeric() || c.is_uppercase() && last.is_lowercase() { parts.push(String::new()); }
        if c.is_alphanumeric() { parts.last_mut().expect("one at least").extend(c.to_lowercase()); }
        last = c;
    }
    parts.retain(|part| !part.is_empty());
    parts
}

/// Whether `name` is the name of a credential. One that only mentions it (`fix-token-refresh`) is judged by its value.
fn named(name: &str) -> Named {
    let parts = parts(name);
    let Some((last, before)) = parts.split_last() else { return Named::No };
    if ABOUT.contains(&last.as_str()) { return Named::No; }
    let noun = |part: &String| NOUNS.contains(&part.as_str()) || ["password", "passwd", "secret", "token", "apikey", "pwd"].iter().any(|noun| part.ends_with(noun));
    let apart = name.trim_end_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase().strip_suffix("key").is_some_and(|kind| kind.ends_with(['_', '-', '.']));
    let key = last == "key" && before.last().is_some_and(|kind| if apart { !OPEN_KEYS.contains(&kind.as_str()) } else { SHUT_KEYS.contains(&kind.as_str()) });
    if noun(last) || key { Named::Yes } else if before.iter().any(noun) { Named::Mentions } else { Named::No }
}

/// A name of the shell for a value that is not written here.
fn is_reference(value: &str) -> bool { value.starts_with('$') || value.starts_with('%') && value.len() > 2 && value[1..].contains('%') }

/// The value written for a name is a credential.
fn holds(name: &str, value: &str, set: bool, command: bool) -> bool {
    let named = named(name);
    if value.is_empty() || named == Named::No || command && is_reference(value) { return false; }
    if has_secret_prefix(value) { return true; }
    let lower = value.to_ascii_lowercase();
    if ["true", "false", "null", "none", "undefined", "nil"].contains(&lower.as_str()) || value.bytes().all(|b| b == b'*') { return false; }
    let of_tokens = parts(name).last().is_some_and(|last| last.ends_with("token") || last == "tokens");
    let counts = named == Named::Mentions || parts(name).last().is_some_and(|last| last == "tokens");
    if counts && value.trim_end_matches(['k', 'K', 'M', '%']).bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b',' | b'_')) { return false; }
    let b = value.as_bytes();
    let path = value.starts_with(['/', '~', '\\']) || value.starts_with("./") || value.starts_with("../") || b.len() > 2 && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    if path && !is_key(value) { return false; }
    // No token is a short word.
    if of_tokens && !set && value.len() < 16 && value.chars().all(|c| !c.is_ascii_digit()) { return false; }
    named == Named::Yes || !(made_of_words(value, 1) || is_plain(value))
}

fn is_hex(text: &str) -> bool { text.bytes().all(|b| b.is_ascii_hexdigit()) }

/// A long run that is no key: the id of a commit or of a file, a UUID or a name.
pub(crate) fn is_plain(text: &str) -> bool {
    let uuid = || text.len() == 36 && text.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && text.split('-').all(is_hex);
    matches!(text.len(), 40 | 64) && is_hex(text) || uuid() || made_of_words(text, 2)
}

/// It has the format of a key or looks like one, up to its first `=` or `:` (what follows is read by itself).
fn is_key(text: &str) -> bool {
    let text = if text.trim_end_matches('=').contains(['=', ':']) { text.split(['=', ':']).next().unwrap_or(text) } else { text };
    has_secret_prefix(text) || looks_secret(text) && !is_plain(text)
}

/// `least` words at least, and between its signs nothing but words, numbers and one short id.
fn made_of_words(text: &str, least: usize) -> bool {
    let (mut words, mut ids) = (0, 0);
    for part in text.split(['-', '_', '/', '.', '+', '=', '\\']).filter(|part| !part.is_empty()) {
        let letters = part.trim_end_matches(|c: char| c.is_ascii_digit());
        if letters.is_empty() { if part.len() > 14 { return false; } }
        else if part.len() - letters.len() <= 4 && in_word_case(letters) { words += usize::from(letters.len() > 2); }
        else if part.len() <= 4 {}
        else if part.len() <= 16 && is_hex(part) && ids == 0 { ids += 1; }
        else { return false; }
    }
    words >= least
}

/// `word`, `WORD`, `Word` or `SomeWords`: random letters change case at every step.
fn in_word_case(text: &str) -> bool {
    if !text.chars().all(char::is_alphabetic) || text.chars().count() > 40 { return false; }
    let humps = text.chars().zip(text.chars().skip(1)).filter(|(a, b)| a.is_lowercase() && b.is_uppercase()).count() + 1;
    let first_lower = text.chars().next().is_some_and(char::is_lowercase);
    let caps = text.chars().filter(|c| c.is_uppercase()).count();
    // A run of capitals inside is an acronym only in front of a word or at the end.
    caps == 0 || caps == text.chars().count() || text.chars().count() >= 3 * humps && caps <= 2 * humps + usize::from(!first_lower)
}

/// `scheme://user:password@host` loses what is before the host; a name alone (`ssh://git@host`) is none.
fn mask_logins(text: &str, command: bool) -> Cow<'_, str> {
    if !text.contains("://") { return Cow::Borrowed(text); }
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail.find(|c: char| matches!(c, '/' | '?' | '#' | '"' | '\'' | '`' | ')' | '<' | '>') || c.is_whitespace()).unwrap_or(tail.len());
        let (host, after) = tail.split_at(end);
        match host.rfind('@').filter(|at| {
            let login = &host[..*at];
            login.split_once(':').map_or(is_key(login), |(_, password)| !(command && is_reference(password)))
        }) {
            Some(at) => { out.push_str(REDACTED); out.push_str(&host[at..]); }
            None => out.push_str(host),
        }
        rest = after;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn read(input: &str, command: bool) -> String {
    let stripped = strip_pem(input);
    let text = mask_logins(&stripped, command);
    let mut out = String::with_capacity(text.len());
    let (mut next, mut sends, mut git) = (Next::Nothing, false, false);
    each_token(&text, &mut out, |token, after, out| {
        let follows = past_quotes(after);
        let program = token.rsplit(['/', '\\']).next().unwrap_or(token).to_ascii_lowercase();
        match program.trim_end_matches(".exe") { "curl" | "wget" => sends = true, "git" => git = true, _ => {} }
        next = word(token, follows, next, (command, sends, git), out);
        // A name has its value in its own sentence.
        if token.ends_with(['|', '&']) || after.trim_start_matches([' ', '\t', '\r', '"', '\'', ')']).starts_with(['\n', ';', '|', '&']) {
            (next, sends, git) = (Next::Nothing, false, false);
        }
    });
    out
}

/// Writes one word, masked when it is a credential, and says what the next one is.
fn word<'a>(token: &'a str, follows: &str, next: Next<'a>, (command, sends, git): (bool, bool, bool), out: &mut String) -> Next<'a> {
    let sign = token.bytes().all(|b| matches!(b, b':' | b'=' | b'!')) && token.bytes().any(|b| b != b'!');
    // `"count":12`: the sign came with the value.
    let token = if sign { token } else { let value = token.trim_start_matches([':', '=']); out.push_str(&token[..token.len() - value.len()]); value };
    let scheme = SCHEMES.iter().any(|s| token.eq_ignore_ascii_case(s));
    let mask = match next {
        Next::Value { .. } | Next::Scheme if sign || scheme => { out.push_str(token); return next; }
        Next::Value { name, set } => holds(name, token, set, command),
        Next::Scheme => !(token.starts_with('-') || command && is_reference(token) || token.len() < 20 && token.chars().all(char::is_alphabetic)),
        Next::Login { always } => !(command && is_reference(token)) && (always
            || token.split_once(':').is_some_and(|(user, password)| !password.is_empty() && !(user.bytes().chain(password.bytes()).all(|b| b.is_ascii_digit())))),
        Next::Nothing => false,
    };
    if mask { out.push_str(REDACTED); return Next::Nothing; }
    if sign { out.push_str(token); return Next::Nothing; }
    if token.eq_ignore_ascii_case("bearer") || token.eq_ignore_ascii_case("basic") { out.push_str(token); return Next::Scheme; }
    if token.eq_ignore_ascii_case("-u") || token.eq_ignore_ascii_case("--user") { out.push_str(token); return Next::Login { always: sends }; }
    // `--set=auth.token=x`: each name in turn.
    let mut from = 0;
    // The `:` of an address and the `::` of a path set nothing.
    let colon = |rest: &str| rest.match_indices(':').map(|(i, _)| i).find(|i| !(rest[*i..].starts_with("://") || rest[*i..].starts_with("::") || rest[..*i].ends_with(':')));
    while let Some(at) = token[from..].find('=').or_else(|| colon(&token[from..])).map(|i| from + i) {
        let (name, value) = (&token[from..at], &token[at + 1..]);
        let compares = (value.starts_with('=') || name.ends_with('!')) && value.trim_start_matches('=').is_empty() && compares_a_key(name.trim_end_matches('!'));
        // `fix-token:main` of Git is a branch and where it goes.
        let setting = at > from && !compares && !(git && token.as_bytes()[at] == b':');
        let set = token.as_bytes()[at] == b'=';
        if setting && value.is_empty() && named(name) != Named::No { out.push_str(token); return waits_for(name, follows, set, command); }
        if setting && holds(name, value, set, command) || is_key(value) {
            out.push_str(&token[..=at]);
            out.push_str(REDACTED);
            return Next::Nothing;
        }
        from = at + 1;
    }
    let compares = follows.starts_with("==") || follows.starts_with("!=");
    let set = follows.starts_with([':', '=']) || compares;
    if (set && !(compares && compares_a_key(token)) || token.starts_with('-')) && named(token) != Named::No {
        out.push_str(token);
        return waits_for(token, follows, token.starts_with('-'), command);
    }
    out.push_str(if is_key(token) { REDACTED } else { token });
    Next::Nothing
}

/// `$password = Read-Host` is given what a command answers; only a text in quotes is written there.
fn waits_for<'a>(name: &'a str, follows: &str, set: bool, command: bool) -> Next<'a> {
    let value = follows.trim_start_matches(['=', ':']).trim_start_matches([' ', '\t']);
    if command && name.starts_with('$') && !value.starts_with(['"', '\'']) { Next::Nothing } else { Next::Value { name, set } }
}

/// A variable of the user's that a command does not get: it opens an account of a provider. One that says where a file is
/// passes (`GOOGLE_APPLICATION_CREDENTIALS`).
pub(crate) fn opens_an_account(name: &str, value: &str) -> bool {
    let place = || std::path::Path::new(value).is_absolute() && std::path::Path::new(value).exists();
    crate::assistant_claude::SCRUBBED_ENV.iter().any(|scrubbed| name.eq_ignore_ascii_case(scrubbed))
        || sensitive_key(name) && !place() || value.split(is_delim).any(has_secret_prefix)
}

/// The names of `text` that stand for a credential of the environment or of a variable (`$env:GITHUB_TOKEN`, `%API_KEY%`).
pub(crate) fn secret_references(text: &str) -> Option<&str> {
    let dollar = text.match_indices('$').map(|(at, _)| text[at + 1..].trim_start_matches('{'));
    let percent = text.match_indices('%').map(|(at, _)| &text[at + 1..]).filter(|rest| rest.contains('%'));
    dollar.chain(percent).map(|rest| rest.get(..4).filter(|env| env.eq_ignore_ascii_case("env:")).map_or(rest, |_| &rest[4..]))
        .map(|rest| rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or_default())
        .find(|name| named(name) == Named::Yes && !name.to_ascii_lowercase().ends_with("pwd"))
}
