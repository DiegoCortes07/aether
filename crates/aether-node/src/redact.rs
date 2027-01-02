//! Outbound secret redactor for node diagnostics, auth status details, and guided login logs.
//!
//! Always strip terminal escapes and bidi controls (`crate::plain::plain`) before calling `redact`,
//! or call `redact_plain` directly so embedded escapes cannot split a secret prefix.

#[cfg(test)]
mod tests;

use std::borrow::Cow;

const REDACTED: &str = "[redacted]";
const REDACTED_PEM: &str = "[redacted private key]";

const SECRET_PREFIXES: [(&str, usize); 17] = [
    ("sk-", 16),
    ("sk_", 16),
    ("pk_live", 12),
    ("AIza", 20),
    ("ya29.", 20),
    ("1//", 20),
    ("oc_sk_", 16),
    ("ghp_", 16),
    ("gho_", 16),
    ("ghs_", 16),
    ("ghu_", 16),
    ("github_pat_", 16),
    ("xox", 12),
    ("AKIA", 16),
    ("ASIA", 16),
    ("glpat-", 16),
    ("eyJ", 20),
];

const SENSITIVE_KEYS: [&str; 12] = [
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "authorization",
    "credential",
    "private_key",
    "cookie",
    "set_cookie",
];

const SENSITIVE_QUERY_KEYS: [&str; 14] = [
    "code",
    "access_token",
    "refresh_token",
    "id_token",
    "client_secret",
    "token",
    "api_key",
    "apikey",
    "secret",
    "password",
    "passwd",
    "auth",
    "session_token",
    "oauth_token",
];

const SCHEMES: [&str; 5] = ["bearer", "basic", "token", "digest", "negotiate"];

const CODE_EXTENSIONS: [&str; 12] = [
    ".rs", ".ts", ".tsx", ".js", ".mjs", ".json", ".md", ".toml", ".sh", ".exe", ".lock", ".sock",
];

/// Strip ANSI/control/bidi characters first, then redact secrets.
pub(crate) fn redact_plain(input: &str) -> String {
    redact(&crate::plain::plain(input))
}

/// Mask credentials, private keys, sensitive headers, query/fragment secrets, and high-entropy
/// mixed-case+digit tokens while preserving lowercase hex git commit SHAs and run digests.
pub(crate) fn redact(input: &str) -> String {
    let pem = strip_pem(input);
    let userinfo = mask_userinfo(&pem);
    let headers = mask_cookie_headers(&userinfo);
    let queries = mask_query_secrets(&headers);
    let mut out = String::with_capacity(queries.len());
    let mut mask_next = false;
    each_token(&queries, &mut out, |tok, after, out| {
        let rest = past_quotes(after);
        let sets = !rest.is_empty() && (rest.starts_with(':') || rest.starts_with('='));
        redact_token_into(tok, sets, after, &mut mask_next, out);
    });
    out
}

fn is_delim(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            ',' | ';' | '"' | '\'' | '`' | '(' | ')' | '<' | '>' | '{' | '}' | '[' | ']'
        )
}

fn is_ascii_delim(b: u8) -> bool {
    (b as char).is_whitespace()
        || matches!(
            b,
            b',' | b';' | b'"' | b'\'' | b'`' | b'(' | b')' | b'<' | b'>' | b'{' | b'}' | b'[' | b']'
        )
}

fn sensitive_key(key: &str) -> bool {
    let trimmed = key.trim_matches(|c: char| !c.is_alphanumeric());
    if trimmed.len() < 3 {
        return false;
    }
    let k = trimmed.to_ascii_lowercase().replace(['-', '.'], "_");
    SENSITIVE_KEYS.iter().any(|w| k.contains(w)) || k.ends_with("_key")
}

fn has_secret_prefix(token: &str) -> bool {
    token.len() >= 12
        && SECRET_PREFIXES
            .iter()
            .any(|(prefix, min)| token.len() >= *min && token.starts_with(prefix))
}

fn looks_secret(token: &str) -> bool {
    if has_secret_prefix(token) {
        return true;
    }
    if token.len() < 32 || token.contains("://") || token.starts_with('/') {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    if CODE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return false;
    }
    let (mut has_digit, mut has_upper, mut has_lower, mut has_dot) = (false, false, false, false);
    for &b in token.as_bytes() {
        if b.is_ascii_digit() {
            has_digit = true;
        } else if b.is_ascii_uppercase() {
            has_upper = true;
        } else if b.is_ascii_lowercase() {
            has_lower = true;
        } else if b == b'.' {
            has_dot = true;
        } else if !matches!(b, b'_' | b'-' | b'+' | b'=' | b'/') {
            return false;
        }
    }
    if !(has_upper && has_lower && has_digit) {
        // Preserves lowercase hex commit SHAs (40 chars), run IDs (32 chars), and spec SHAs (64 chars).
        return false;
    }
    if has_dot && !token.split('.').any(|seg| seg.len() >= 16) {
        return false;
    }
    true
}

fn strip_pem(input: &str) -> Cow<'_, str> {
    if !input.contains("-----BEGIN") {
        return Cow::Borrowed(input);
    }
    let mut text = input.to_owned();
    let mut from = 0;
    while let Some(found) = text[from..].find("-----BEGIN") {
        let start = from + found;
        let tail = &text[start..];
        if !tail.lines().next().is_some_and(|l| l.contains("PRIVATE KEY")) {
            from = start + "-----BEGIN".len();
            continue;
        }
        let end = tail
            .find("-----END")
            .and_then(|e| tail[e + 8..].find("-----").map(|c| start + e + 8 + c + 5))
            .unwrap_or(text.len());
        text.replace_range(start..end, REDACTED_PEM);
        from = start + REDACTED_PEM.len();
    }
    Cow::Owned(text)
}

fn mask_userinfo(text: &str) -> Cow<'_, str> {
    if !text.contains("://") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| matches!(c, '/' | '?' | '#' | '"' | '\'' | '`' | ')' | '<' | '>') || c.is_whitespace())
            .unwrap_or(tail.len());
        let (authority, after) = tail.split_at(end);
        match authority.rfind('@') {
            Some(at) => {
                out.push_str(REDACTED);
                out.push_str(&authority[at..]);
            }
            None => out.push_str(authority),
        }
        rest = after;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Mask full `Cookie:` and `Set-Cookie:` header values through the end of the line so semicolons
/// cannot expose subsequent cookies.
fn mask_cookie_headers(text: &str) -> Cow<'_, str> {
    let lower = text.to_ascii_lowercase();
    if !lower.contains("cookie:") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        let prefix_len = line.len() - trimmed.len();
        let trimmed_lower = trimmed.to_ascii_lowercase();
        let header_len = if trimmed_lower.starts_with("set-cookie:") {
            Some("set-cookie:".len())
        } else if trimmed_lower.starts_with("cookie:") {
            Some("cookie:".len())
        } else {
            None
        };
        if let Some(hlen) = header_len {
            out.push_str(&line[..prefix_len + hlen]);
            out.push(' ');
            out.push_str(REDACTED);
        } else {
            out.push_str(line);
        }
    }
    Cow::Owned(out)
}

/// Mask sensitive URL query and fragment parameters (`?code=...`, `&access_token=...`, `#id_token=...`).
fn mask_query_secrets(text: &str) -> Cow<'_, str> {
    if !text.contains('=') || (!text.contains('?') && !text.contains('&') && !text.contains('#')) {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if matches!(b, b'?' | b'&' | b'#') {
            out.push(b as char);
            i += 1;
            let key_start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-')) {
                i += 1;
            }
            if i > key_start && i < len && bytes[i] == b'=' {
                let key = &text[key_start..i];
                let key_lower = key.to_ascii_lowercase().replace('-', "_");
                out.push_str(key);
                out.push('=');
                i += 1;
                let val_start = i;
                let after_redacted = val_start + REDACTED.len();
                if text[val_start..].starts_with(REDACTED)
                    && (after_redacted == len
                        || matches!(
                            bytes[after_redacted],
                            b'&' | b'#' | b'"' | b'\'' | b'`' | b')' | b'>' | b']' | b'}' | b',' | b';'
                        )
                        || bytes[after_redacted].is_ascii_whitespace())
                {
                    out.push_str(REDACTED);
                    i = after_redacted;
                    continue;
                }
                while i < len
                    && !matches!(
                        bytes[i],
                        b'&' | b'#' | b'"' | b'\'' | b'`' | b')' | b'>' | b']' | b'}' | b',' | b';'
                    )
                    && !bytes[i].is_ascii_whitespace()
                {
                    i += 1;
                }
                let val = &text[val_start..i];
                if !val.is_empty()
                    && (SENSITIVE_QUERY_KEYS.contains(&key_lower.as_str())
                        || has_secret_prefix(val))
                {
                    out.push_str(REDACTED);
                } else {
                    out.push_str(val);
                }
                continue;
            }
            out.push_str(&text[key_start..i]);
            continue;
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Cow::Owned(out)
}

fn looks_like_token_scheme_value(next_after: &str) -> bool {
    let trimmed = next_after.trim_start();
    let end = trimmed.find(is_delim).unwrap_or(trimmed.len());
    let next = &trimmed[..end];
    if next.is_empty() {
        return false;
    }
    has_secret_prefix(next)
        || looks_secret(next)
        || (next.len() >= 12
            && next.bytes().any(|b| b.is_ascii_digit())
            && next
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+' | b'=' | b'/')))
}

fn upcoming_is_redacted(after: &str) -> bool {
    let mut s = after.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | ':' | '=')
    });
    if s.starts_with(REDACTED) || s.starts_with(REDACTED_PEM) {
        return true;
    }
    let end = s.find(is_delim).unwrap_or(s.len());
    let word = &s[..end];
    if SCHEMES.iter().any(|scheme| word.eq_ignore_ascii_case(scheme)) {
        s = s[end..].trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | ':' | '=')
        });
        return s.starts_with(REDACTED) || s.starts_with(REDACTED_PEM);
    }
    false
}

fn redact_token_into(
    tok: &str,
    sep_follows: bool,
    after: &str,
    mask_next: &mut bool,
    out: &mut String,
) {
    let only_sep =
        tok.bytes().all(|b| matches!(b, b':' | b'=' | b'!')) && tok.bytes().any(|b| b != b'!');
    if *mask_next {
        if only_sep || SCHEMES.iter().any(|s| tok.eq_ignore_ascii_case(s)) {
            out.push_str(tok);
            return;
        }
        *mask_next = false;
        out.push_str(REDACTED);
        return;
    }
    if only_sep {
        out.push_str(tok);
        return;
    }
    if tok.eq_ignore_ascii_case("bearer")
        || tok.eq_ignore_ascii_case("basic")
        || tok.eq_ignore_ascii_case("-u")
        || tok.eq_ignore_ascii_case("--user")
    {
        if !upcoming_is_redacted(after) {
            *mask_next = true;
        }
        out.push_str(tok);
        return;
    }
    if tok.eq_ignore_ascii_case("token")
        && !sep_follows
        && looks_like_token_scheme_value(after)
        && !upcoming_is_redacted(after)
    {
        *mask_next = true;
        out.push_str(tok);
        return;
    }
    if tok.as_bytes().iter().any(|&b| b == b'=' || b == b':') {
        let sep = tok.find('=').or_else(|| {
            tok.match_indices(':')
                .map(|(i, _)| i)
                .find(|i| !tok[*i..].starts_with("://"))
        });
        if let Some(i) = sep.filter(|i| *i > 0 && !tok[..*i].contains("://")) {
            let (key, value) = (&tok[..i], &tok[i + 1..]);
            if sensitive_key(key) {
                if value.is_empty() {
                    if !upcoming_is_redacted(after) {
                        *mask_next = true;
                    }
                    out.push_str(tok);
                    return;
                }
                out.push_str(&tok[..=i]);
                out.push_str(REDACTED);
                return;
            }
            if looks_secret(value) {
                out.push_str(&tok[..=i]);
                out.push_str(REDACTED);
                return;
            }
        }
    }
    if (sep_follows || tok.starts_with('-')) && sensitive_key(tok) {
        if !upcoming_is_redacted(after) {
            *mask_next = true;
        }
        out.push_str(tok);
        return;
    }
    if looks_secret(tok) {
        out.push_str(REDACTED);
    } else {
        out.push_str(tok);
    }
}

fn each_token<'a>(
    text: &'a str,
    out: &mut String,
    mut token: impl FnMut(&'a str, &'a str, &mut String),
) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if b < 128 {
            if is_ascii_delim(b) {
                out.push(b as char);
                i += 1;
                continue;
            }
        } else {
            let c = text[i..].chars().next().unwrap();
            if is_delim(c) {
                out.push(c);
                i += c.len_utf8();
                continue;
            }
        }
        let start = i;
        while i < len {
            let b = bytes[i];
            if b < 128 {
                if is_ascii_delim(b) {
                    break;
                }
                i += 1;
            } else {
                let c = text[i..].chars().next().unwrap();
                if is_delim(c) {
                    break;
                }
                i += c.len_utf8();
            }
        }
        token(&text[start..i], &text[i..], out);
    }
}

fn past_quotes(after: &str) -> &str {
    after.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\''))
}
