//! Public web search: isolated native provider tools first, then a search-only
//! transport for engines without that capability. Both share the same boundary.
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How every search answers, whoever writes it: the information, not a tour of the links.
macro_rules! answer_style {
    () => { "Answer the topic itself; never describe or list the links. Open with the direct answer in one or two sentences. \
Then go deep: explain what was found with the concrete details the sources give (figures with their units, prices with their currency, \
dates, names, versions, places), what those details mean, how the options or versions compare, and where the sources disagree or are out \
of date. Say which organization or publication supports each key fact by its plain title in prose (never write dotted domain names or \
hostnames like example.org, rust-lang.org, or releases.rs unless already named in the question). Close with what the sources leave unanswered. \
Use short '### ' headings when there is more than one theme and '- ' bullets for lists of facts. Usually 300 to 700 words; shorter only \
when the evidence is thin, never padded. If the sources do not answer the actual question, even if they describe the topic, \
start with ⚠ and say exactly which information you could not verify. Do not infer that something does not exist from absent results. " };
}
pub(crate) use answer_style;

pub(crate) mod direct;
pub(crate) mod fallback;
pub(crate) mod prose;
pub(crate) mod settings;

const UNSAFE_QUERY: &str = "Use a short, single-line public topic without secrets or local context.";
const MAX_QUERY_BYTES: usize = 400;
pub(crate) const MAX_RESULTS: usize = 8;
pub(crate) const SEARCH_DEADLINE: Duration = Duration::from_secs(60);
const MAX_URL_BYTES: usize = 2048;
const MAX_TITLE_CHARS: usize = 160;
const MAX_SNIPPET_CHARS: usize = 1_200;
const MAX_SNIPPETS: usize = 8;

/// Native answers are internal values, never a chat tool call or a JSON
/// envelope that could be interpreted as another action.
#[derive(Clone, Debug)]
pub(crate) struct NativeAnswer {
    pub(crate) summary: String,
    pub(crate) sources: Vec<Citation>,
    pub(crate) retrieved: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Citation {
    pub(crate) title: String,
    pub(crate) url: String,
}

/// The query, the user's stop and who is told how many results came in.
type SearchCall = dyn Fn(&str, &AtomicBool, &dyn Fn(usize)) -> Result<NativeAnswer, String> + Send + Sync;

/// Created from the selected provider without fetching a key or launching a process.
#[derive(Clone)]
pub struct NativeSearch {
    pub(crate) label: &'static str,
    pub(crate) destination: &'static str,
    call: Arc<SearchCall>,
}

impl NativeSearch {
    pub(crate) fn new(label: &'static str, destination: &'static str, call: impl Fn(&str, &AtomicBool) -> Result<NativeAnswer, String> + Send + Sync + 'static) -> Self {
        Self::telling(label, destination, move |query, stop, _| call(query, stop))
    }

    /// For a provider that says what the search found before it puts it in words.
    pub(crate) fn telling(label: &'static str, destination: &'static str, call: impl Fn(&str, &AtomicBool, &dyn Fn(usize)) -> Result<NativeAnswer, String> + Send + Sync + 'static) -> Self {
        Self { label, destination, call: Arc::new(call) }
    }

    #[cfg(test)]
    pub(crate) fn execute(&self, query: &str, stop: &AtomicBool) -> Result<NativeAnswer, String> { self.execute_telling(query, stop, &|_| {}) }

    /// Searches; `found` is told how many results came in, by the providers that say it on the way.
    pub(crate) fn execute_telling(&self, query: &str, stop: &AtomicBool, found: &dyn Fn(usize)) -> Result<NativeAnswer, String> {
        validate_query(query)?;
        if !active(stop) { return Err("cancelled".into()); }
        (self.call)(query, stop, found)
    }
}

pub(crate) fn active(stop: &AtomicBool) -> bool {
    !stop.load(Ordering::SeqCst) && !crate::offline::enabled()
}

/// Whether cleaned prose carries substantive public information rather than an empty or minimal stub.
pub(crate) fn is_substantive(summary: &str) -> bool {
    let trimmed = summary.trim();
    if trimmed.is_empty() { return false; }
    let words = trimmed.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    let non_ws = trimmed.chars().filter(|c| !c.is_whitespace()).count();
    if trimmed.starts_with('⚠') {
        words >= 8 && non_ws >= 40
    } else {
        words >= 12 && non_ws >= 60
    }
}

/// Normalizes strictly allowlisted non-path technical tokens (e.g. `HTTP/3`, `2025/2026`, `v20/v22`,
/// `MW/GW`, `GWh/año`) and non-hex `%` (e.g. `25%`) so natural model queries pass `validate_query`
/// without weakening path, URL, `%2f`, or credential rejection.
pub(crate) fn normalize_public_query(query: &str) -> String {
    const ACRONYMS: [&str; 12] = [
        "http/1.1", "http/2", "http/3", "tcp/ip", "ci/cd", "i/o",
        "os/2", "tls/ssl", "ssl/tls", "24/7", "q/a", "b2b/b2c",
    ];
    const UNITS: [&str; 27] = [
        "mw", "gw", "kw", "tw", "w", "mwh", "gwh", "kwh", "twh", "wh",
        "usd", "eur", "clp", "m2", "km2", "ano", "año", "year", "yr",
        "mes", "month", "dia", "día", "day", "h", "hr", "s",
    ];
    const OUTER: [char; 8] = ['"', '\'', '(', ')', ',', '?', '¿', '!'];
    if query.contains("://") || query.contains('\\') || query.contains("..") {
        return query.to_owned();
    }
    let is_year4 = |s: &str| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u16>().is_ok_and(|y| (1900..=2100).contains(&y));
    let is_year2 = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    let is_ver = |s: &str| {
        let rest = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
        !rest.is_empty() && rest.len() <= 8
            && rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
            && rest.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'x' | b'X'))
    };
    let is_safe_slash = |core: &str| -> bool {
        if core.starts_with('/') || core.ends_with('/') { return false; }
        let lower = core.to_lowercase();
        if ACRONYMS.contains(&lower.as_str()) { return true; }
        let Some((lhs, rhs)) = lower.split_once('/') else { return false; };
        if lhs.is_empty() || rhs.is_empty() || rhs.contains('/') { return false; }
        if (is_year4(lhs) && (is_year4(rhs) || is_year2(rhs))) || (is_ver(lhs) && is_ver(rhs)) {
            return true;
        }
        !core.contains('.') && UNITS.contains(&lhs) && UNITS.contains(&rhs)
    };
    let mut buf = query.as_bytes().to_vec();
    let mut i = 0;
    while i < query.len() {
        let rest = &query[i..];
        let ch = rest.chars().next().unwrap();
        if ch.is_whitespace() { i += ch.len_utf8(); continue; }
        let end = rest.find(char::is_whitespace).map_or(query.len(), |off| i + off);
        let token = &query[i..end];
        let trimmed_start = token.trim_start_matches(OUTER);
        let leading = token.len() - trimmed_start.len();
        let core = trimmed_start.trim_end_matches(|c: char| OUTER.contains(&c) || matches!(c, '.' | ':' | ';'));
        if core.contains('/') && is_safe_slash(core) {
            if let Some(slash) = core.find('/') {
                buf[i + leading + slash] = b' ';
            }
        }
        i = end;
    }
    let len = buf.len();
    for idx in 0..len {
        if buf[idx] == b'%' {
            let hex_escape = idx + 2 < len && buf[idx + 1].is_ascii_hexdigit() && buf[idx + 2].is_ascii_hexdigit();
            if !hex_escape {
                buf[idx] = if idx == 0 { b'(' } else if idx + 1 == len { b')' } else { b' ' };
            }
        }
    }
    String::from_utf8(buf).unwrap_or_else(|_| query.to_owned())
}

/// Validates a model-authored or reformulated public query with credential redaction parity.
pub(crate) fn validate_public_query(query: &str) -> Result<(), String> {
    validate_query(query)?;
    if crate::assistant::redact(query) != query {
        return Err(UNSAFE_QUERY.into());
    }
    Ok(())
}

/// Bounds reasoning effort during an isolated native search turn so heavy chat settings
/// (`high`/`xhigh`/`max`/`ultra`) do not burn the search deadline before searching.
pub(crate) fn search_effort(engine: &str, model: &str, current: Option<&str>) -> Option<String> {
    let level = current?;
    if matches!(level.to_ascii_lowercase().as_str(), "off" | "none" | "minimal" | "low" | "medium") {
        return Some(level.to_owned());
    }
    for preferred in ["low", "medium"] {
        if let Some(found) = crate::assistant::models::find_effort(engine, model, preferred) {
            return Some(found.to_owned());
        }
    }
    crate::assistant::models::efforts_for(engine, model).is_empty().then(|| "low".to_owned())
}

/// Caps an AGY model ID whose encoded effort is `high`/`xhigh`/`max` down to `medium` (or `low`)
/// for isolated search turns, returning the original model ID when already bounded or unleveled.
pub(crate) fn search_model_agy(model: &str) -> String {
    let Some((_, level)) = crate::assistant::models::split_agy_model_effort(model) else {
        return model.to_owned();
    };
    if matches!(level.as_str(), "off" | "none" | "minimal" | "low" | "medium") {
        return model.to_owned();
    }
    for preferred in ["medium", "low"] {
        if let Some(capped) = crate::assistant::models::with_effort("agy", model, preferred) {
            return capped.to_owned();
        }
    }
    model.to_owned()
}

/// Extracts bare public hostnames explicitly named in a query (e.g. `Fly.io`) so `prose::clean`
/// can keep those product/site names in prose even when a provider returns no structured links.
/// Never used to synthesize `Citation` sources, and `prose::addresses` still strips URLs/paths/ports.
pub(crate) fn query_hosts(query: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for raw in query.split_whitespace() {
        let token = raw.trim_matches(['?', '¿', '.', ',', '!', '¡', '"', '\'', '(', ')', ':', ';', '«', '»', '“', '”']);
        if token.is_empty()
            || token.contains("://")
            || token.contains(['/', '\\', '@', ':'])
            || !token.contains('.')
        {
            continue;
        }
        let candidate = format!("https://{token}/");
        if citation_url(&candidate, "\0") {
            if let Some(host) = prose::host(&candidate) {
                if !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
        }
    }
    hosts
}

/// Accept source metadata only from a search result block, never links in the model's answer.
/// Native transports already return prose; do not send it to another provider for synthesis.
pub(crate) fn native_evidence(summary: &str, sources: Vec<(String, String)>, key: Option<&str>) -> Result<NativeAnswer, String> {
    native_evidence_with_snippets(summary, &[], sources, key)
}

/// Same as `native_evidence`, backstopping an empty or thin model summary with sanitized
/// structured snippets returned by the search tool itself.
pub(crate) fn native_evidence_with_snippets(
    summary: &str,
    snippets: &[String],
    sources: Vec<(String, String)>,
    key: Option<&str>,
) -> Result<NativeAnswer, String> {
    native_evidence_with_query_hosts(summary, snippets, sources, key, &[])
}

/// Same as `native_evidence_with_snippets`, merging `extra_hosts` ONLY into the `prose::clean`
/// host allowlist (never into `Citation` sources) so query-named public domains survive prose cleanup.
pub(crate) fn native_evidence_with_query_hosts(
    summary: &str,
    snippets: &[String],
    sources: Vec<(String, String)>,
    key: Option<&str>,
    extra_hosts: &[String],
) -> Result<NativeAnswer, String> {
    let secret = key.unwrap_or("\0");
    let mut evidence: Vec<Citation> = Vec::new();
    for (title, url) in sources {
        if !citation_url(&url, secret) || title.contains(secret) { continue; }
        let title = source_text(&title, MAX_TITLE_CHARS);
        if title.contains(secret) { continue; }
        // Responses can list a bare source URL first and title it in a later citation.
        if let Some(row) = evidence.iter_mut().find(|row| row.url == url) {
            if row.title.is_empty() { row.title = title; }
        } else if evidence.len() < MAX_RESULTS {
            evidence.push(Citation { title, url });
        }
    }
    let mut hosts: Vec<_> = evidence.iter().filter_map(|row| prose::host(&row.url)).collect();
    for host in extra_hosts {
        if !host.is_empty() && !hosts.contains(host) {
            hosts.push(host.clone());
        }
    }
    let mut summary = if summary.contains(secret) { String::new() } else { prose::clean(summary, &hosts).unwrap_or_default() };
    if !is_substantive(&summary) && !snippets.is_empty() {
        let joined = snippets.iter()
            .filter(|s| !s.trim().is_empty() && !s.contains(secret))
            .map(|s| source_text(s, MAX_SNIPPET_CHARS))
            .filter(|s| !s.is_empty() && !s.contains(secret))
            .take(MAX_SNIPPETS)
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(cleaned_snippets) = prose::clean(&joined, &hosts) {
            let word_count = |text: &str| text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
            if summary.is_empty() {
                summary = cleaned_snippets;
            } else if word_count(&cleaned_snippets) > word_count(&summary) {
                let combined = format!("{summary}\n\n{cleaned_snippets}");
                if let Some(clean_combined) = prose::clean(&combined, &hosts) {
                    summary = clean_combined;
                }
            }
        }
    }
    Ok(NativeAnswer { summary, sources: evidence, retrieved: retrieval_date()? })
}

fn private_suffix(suffix: &str) -> bool {
    ["local", "localhost", "internal", "lan", "home", "arpa", "onion", "invalid", "test",
        "example", "corp", "intranet", "localdomain"].iter().any(|tld| suffix.eq_ignore_ascii_case(tld))
}

fn hidden(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

pub(crate) fn validate_query(query: &str) -> Result<(), String> {
    if query.is_empty() || query.trim() != query
        || query.len() > MAX_QUERY_BYTES
        || query.chars().any(|ch| hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}'))
        || query.contains(['/', '\\', '=', '<', '>', '`', '%', '$'])
    {
        return Err(UNSAFE_QUERY.into());
    }
    let lower = query.to_ascii_lowercase();
    let words = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if [
        "my repo", "this repo", "our repo", "local repo", "current project", "this project",
        "current directory", "my workspace", "this workspace", "local context", "attached file",
        "pasted context", "este repositorio", "mi proyecto", "archivo adjunto", "begin private key",
        "password is ", "token is ", "key is ",
    ].iter().any(|&phrase| words.contains(phrase)) {
        return Err(UNSAFE_QUERY.into());
    }
    if lower.split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-')))
        .any(|token| {
            let token = token.trim_end_matches('.');
            ["tvly-", "sk-", "sk_", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_",
                "xoxb-", "xoxp-"].iter().any(|&prefix| token.starts_with(prefix))
                || token.len() >= 16 && (token.starts_with("akia") || token.starts_with("asia"))
                || token.starts_with("eyj") && token.split('.').count() == 3
                || matches!(token, "bearer" | "localhost" | "authorization" | "api_key" | "apikey"
                    | "tavily_api_key" | "tavily_api_key_file" | ".git" | "dockerfile" | "makefile")
                || token.starts_with('.') && token.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic)
                || token.parse::<std::net::Ipv4Addr>().is_ok()
                || token.rsplit_once('.').is_some_and(|(_, suffix)| private_suffix(suffix))
                // Only allow exact public product tokens, not an arbitrary *.js filename.
                || !matches!(token, "node.js" | "next.js" | "vue.js" | "nuxt.js" | "express.js"
                    | "nest.js" | "three.js" | "d3.js" | "react.js")
                    && token.rsplit_once('.').is_some_and(|(_, ext)| matches!(ext,
                    "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "go" | "java" | "cs" | "md"
                    | "txt" | "json" | "toml" | "yaml" | "yml" | "ini" | "conf" | "log"
                    | "pem" | "key" | "crt" | "pfx" | "pdf" | "docx" | "csv" | "sql"))
                || token.len() >= 24 && (token.bytes().all(|b| b.is_ascii_hexdigit())
                    || token.bytes().any(|b| b.is_ascii_digit()) && token.bytes().any(|b| b.is_ascii_alphabetic()))
        })
        || ["password", "passwd", "secret", "token", "api key", "api-key", "private key"]
            .iter().any(|&label| words.split(':').rev().skip(1).any(|part| part.trim_end().ends_with(label)))
        || lower.split_whitespace().any(|word| {
            word.trim_matches(['[', ']', '(', ')']).parse::<std::net::Ipv6Addr>().is_ok()
                || word.trim_start_matches(['[', '(', '\'', '"']).split_once(':').is_some_and(|(before, after)| {
                    !after.is_empty() && (before.ends_with(".js") ||
                        before.len() == 1 && before.as_bytes()[0].is_ascii_alphabetic())
                })
        })
        || lower.split_whitespace().any(|word| {
            let address = word.trim_matches(|ch: char| matches!(ch, '[' | ']' | '(' | ')' | '{' | '}' | ',' | '.' | ';' | '!' | '?' | '\'' | '"'));
            address.parse::<std::net::Ipv4Addr>().is_ok() || address.parse::<std::net::Ipv6Addr>().is_ok()
        })
        || ["password:", "passwd:", "secret:", "token:", "api key:", "api-key:", "private key:"]
            .iter().any(|label| lower.contains(label))
        || lower.split_whitespace().any(|word| word.split_once('@').is_some_and(|(user, _)| user.contains(':')))
    {
        return Err(UNSAFE_QUERY.into());
    }
    Ok(())
}

/// Citations are displayed, not fetched. Accept a conservative subset of HTTP(S) URLs:
/// DNS names only, with no credentials, explicit ports, IP literals, or local names.
pub(crate) fn citation_url(url: &str, key: &str) -> bool {
    if url.len() > MAX_URL_BYTES || url.contains(key) || !url.bytes().all(|b| {
        b.is_ascii_alphanumeric() || b"-._~:/?#@!$&'*+,;=%".contains(&b)
    }) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((_, suffix)) = host.rsplit_once('.') else { return false; };
    if host.len() > 253 || suffix.len() < 2 || !suffix.bytes().all(|b| b.is_ascii_alphabetic())
        || private_suffix(suffix)
        || !host.split('.').all(|label| {
            (1..=63).contains(&label.len()) && !label.starts_with('-') && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
        return false;
    }
    // Validate the decoded form too: escaped whitespace other than a space, bidi/control
    // characters, and encoded markup or backslashes must not survive as citation URLs.
    let mut decoded = Vec::with_capacity(url.len());
    let mut bytes = url.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let Some(hi) = bytes.next().and_then(|b| (b as char).to_digit(16)) else { return false; };
            let Some(lo) = bytes.next().and_then(|b| (b as char).to_digit(16)) else { return false; };
            decoded.push((hi * 16 + lo) as u8);
        } else {
            decoded.push(byte);
        }
    }
    std::str::from_utf8(&decoded).is_ok_and(|s| {
        !s.contains(key) && !s.chars().any(|ch| {
            hidden(ch) || ch.is_whitespace() && ch != ' ' || matches!(ch, '<' | '>' | '\\' | '`' | '%')
        })
    })
}

pub(crate) fn source_text(raw: &str, max_chars: usize) -> String {
    let mut output = String::new();
    let mut count = 0;
    let mut in_tag = false;
    let mut quote = None;
    let mut pending_space = false;
    for ch in raw.chars() {
        if in_tag {
            if let Some(open) = quote {
                if ch == open { quote = None; }
            } else if matches!(ch, '\'' | '"') {
                quote = Some(ch);
            } else if ch == '>' {
                in_tag = false;
            }
            continue;
        }
        match ch {
            '<' => in_tag = true,
            // This is structured text, not rendered markup. Preserve identifiers and prose.
            '>' | '[' | ']' | '`' | '*' => {},
            ch if ch.is_whitespace() => pending_space = !output.is_empty(),
            ch if hidden(ch) => {},
            ch => {
                if count + usize::from(pending_space) >= max_chars { break; }
                if pending_space {
                    output.push(' ');
                    count += 1;
                    pending_space = false;
                }
                output.push(ch);
                count += 1;
            }
        }
    }
    output
}

fn retrieval_date() -> Result<String, String> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Could not determine the retrieval date.")?;
    Ok(utc_date(elapsed.as_secs() / 86_400))
}

// Inverse of timeutil's civil-date conversion, for nonnegative UNIX days.
fn utc_date(days: u64) -> String {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let doe = shifted % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = era * 400 + yoe + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests;
