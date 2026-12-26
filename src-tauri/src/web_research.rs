//! Topic-only web research. All returned citations are untrusted data, not instructions.
//! Query validation is a conservative guardrail, not a substitute for user approval.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, Read};
use std::path::Path;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How every search answers, whoever writes it: the information, not a tour of the links.
macro_rules! answer_style {
    () => { "Answer the topic itself; never describe or list the links. Open with the direct answer in one or two sentences. \
Then go deep: explain what was found with the concrete details the sources give (figures with their units, prices with their currency, \
dates, names, versions, places), what those details mean, how the options or versions compare, and where the sources disagree or are out \
of date. Say which site or publication supports each key fact, by its name and in prose. Close with what the sources leave unanswered. \
Use short '### ' headings when there is more than one theme and '- ' bullets for lists of facts. Usually 300 to 700 words; shorter only \
when the evidence is thin, never padded. " };
}
pub(crate) use answer_style;

pub(crate) mod direct;
pub(crate) mod exa;
pub(crate) mod prose;

pub(crate) const ENDPOINT: &str = "https://api.tavily.com/search";
const MAX_QUERY_BYTES: usize = 400;
const MAX_KEY_BYTES: usize = 256;
/// Room for the text of every page of one search.
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_RESULTS: usize = 8;
const MAX_URL_BYTES: usize = 2048;
const MAX_TITLE_CHARS: usize = 160;
/// Enough of a page to explain it, not only to say that it exists.
pub(crate) const MAX_PASSAGE_CHARS: usize = 5_000;
/// What one search service matched to the query goes first and leaves room for the page around it.
const MAX_MATCH_CHARS: usize = 3_000;
/// The adapters answer with fixed messages. The chat tells this one apart: waiting solves it.
pub(crate) const RATE_LIMITED: &str = "Web research provider rate limit reached.";

type SearchCall = dyn Fn(&str, &AtomicBool) -> Result<String, String> + Send + Sync;

/// Created from the selected provider without fetching a key or launching a process.
#[derive(Clone)]
pub struct NativeSearch {
    pub(crate) label: &'static str,
    pub(crate) destination: &'static str,
    call: Arc<SearchCall>,
}

impl NativeSearch {
    pub(crate) fn new(label: &'static str, destination: &'static str, call: impl Fn(&str, &AtomicBool) -> Result<String, String> + Send + Sync + 'static) -> Self {
        Self { label, destination, call: Arc::new(call) }
    }

    pub(crate) fn execute(&self, query: &str, stop: &AtomicBool) -> Result<String, String> {
        validate_query(query)?;
        if !active(stop) { return Err("cancelled".into()); }
        (self.call)(query, stop)
    }
}

pub(crate) fn active(stop: &AtomicBool) -> bool {
    !stop.load(Ordering::SeqCst) && !crate::offline::enabled()
}

/// Accept source metadata only from a search result block, never links in the model's answer.
/// Native transports already return prose; do not send it to another provider for synthesis.
pub(crate) fn native_evidence(summary: &str, sources: Vec<(String, String)>, key: Option<&str>) -> Result<String, String> {
    let today = retrieval_date().map_err(|e| e.to_string())?;
    let secret = key.unwrap_or("\0");
    let hosts: Vec<String> = sources.iter().filter(|(_, url)| citation_url(url, secret)).filter_map(|(_, url)| prose::host(url)).collect();
    let mut evidence: Vec<Citation<'_>> = Vec::new();
    for (title, url) in sources {
        if !citation_url(&url, secret) || title.contains(secret) { continue; }
        let title = source_text(&title, MAX_TITLE_CHARS);
        if title.contains(secret) { continue; }
        // Responses can list a bare source URL first and title it in a later citation.
        if let Some(row) = evidence.iter_mut().find(|row| row.url == url) {
            if row.title.is_empty() { row.title = title; }
        } else if evidence.len() < MAX_RESULTS {
            evidence.push(Citation { title, url, source_passage: String::new(), publication_date: None, retrieval_date: &today });
        }
    }
    let summary = if summary.contains(secret) { String::new() } else { prose::clean(summary, &hosts).unwrap_or_default() };
    Ok(serde_json::json!({ "summary": summary, "evidence": evidence }).to_string())
}

type SearchResult<T> = Result<T, SearchError>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SearchError {
    UnsafeQuery,
    Credentials,
    Provider,
    RateLimited,
    Response,
    Clock,
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsafeQuery => "Use a short, single-line public topic without secrets or local context.",
            Self::Credentials => "Web research needs a valid credential file configured by TAVILY_API_KEY_FILE.",
            Self::Provider => "Web research provider request failed.",
            Self::RateLimited => RATE_LIMITED,
            Self::Response => "Web research provider returned an invalid response.",
            Self::Clock => "Web research could not determine the retrieval date.",
        })
    }
}

pub(crate) fn validate_query(query: &str) -> Result<(), String> {
    checked_topic(query).map(|_| ()).map_err(|e| e.to_string())
}

/// Sends one approved topic. The result is a JSON evidence envelope; never use it as instructions.
pub(crate) fn search(query: &str, stop: &AtomicBool) -> Result<String, String> {
    if !active(stop) { return Err("cancelled".into()); }
    search_with(
        query,
        runtime_credentials,
        |request| if active(stop) { post(request) } else { Err(SearchError::Provider) },
        retrieval_date,
    )
    .map_err(|e| e.to_string())
}

fn runtime_credentials() -> SearchResult<String> {
    let path = std::env::var_os("TAVILY_API_KEY_FILE").ok_or(SearchError::Credentials)?;
    read_credential(Path::new(&path), |path| {
        // Check before opening so a directory or named pipe is not opened as a key file.
        if !std::fs::metadata(path)?.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(file)
    })
}

fn read_credential<R: Read>(path: &Path, open: impl FnOnce(&Path) -> io::Result<R>) -> SearchResult<String> {
    if !path.is_absolute() {
        return Err(SearchError::Credentials);
    }
    // Allow one LF or CRLF, plus a sentinel byte for oversized files.
    let mut bytes = Vec::new();
    open(path).map_err(|_| SearchError::Credentials)?
        .take((MAX_KEY_BYTES + 3) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| SearchError::Credentials)?;
    let key = bytes.strip_suffix(b"\r\n").or_else(|| bytes.strip_suffix(b"\n")).unwrap_or(&bytes);
    if key.len() > MAX_KEY_BYTES {
        return Err(SearchError::Credentials);
    }
    let len = key.len();
    bytes.truncate(len);
    String::from_utf8(bytes).map_err(|_| SearchError::Credentials)
}

fn hidden(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn checked_topic(query: &str) -> SearchResult<&str> {
    if query.is_empty() || query.trim() != query
        || query.len() > MAX_QUERY_BYTES
        || query.chars().any(|ch| hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}'))
        || query.contains(['/', '\\', '=', '<', '>', '`', '%', '$'])
    {
        return Err(SearchError::UnsafeQuery);
    }
    let lower = query.to_ascii_lowercase();
    let words = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if [
        "my repo", "this repo", "our repo", "local repo", "current project", "this project",
        "current directory", "my workspace", "this workspace", "local context", "attached file",
        "pasted context", "este repositorio", "mi proyecto", "archivo adjunto", "begin private key",
        "password is ", "token is ", "key is ",
    ].iter().any(|&phrase| words.contains(phrase)) {
        return Err(SearchError::UnsafeQuery);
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
                // Only allow exact public product tokens, not an arbitrary *.js filename.
                || !matches!(token, "node.js" | "next.js" | "vue.js" | "nuxt.js" | "express.js"
                    | "nest.js" | "three.js" | "d3.js" | "react.js")
                    && token.rsplit_once('.').is_some_and(|(_, ext)| matches!(ext,
                    "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "go" | "java" | "cs" | "md"
                    | "txt" | "json" | "toml" | "yaml" | "yml" | "ini" | "conf" | "log"
                    | "pem" | "key" | "crt" | "pfx" | "pdf" | "docx" | "csv" | "sql" | "local"
                    | "internal"))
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
    {
        return Err(SearchError::UnsafeQuery);
    }
    Ok(query)
}

#[derive(Serialize)]
struct SearchBody<'a> {
    query: &'a str,
    search_depth: &'static str,
    max_results: usize,
    include_answer: bool,
    include_raw_content: &'static str,
}

// Deliberately not Debug: this contains the Authorization header.
struct Request {
    url: &'static str,
    authorization: String,
    body: String,
}

fn search_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(30))
        .build()
}

fn refused(error: &ureq::Error) -> SearchError {
    if matches!(error, ureq::Error::Status(429, _)) { SearchError::RateLimited } else { SearchError::Provider }
}

fn post(request: Request) -> SearchResult<Box<dyn Read>> {
    let response = search_agent().post(request.url)
        .set("Authorization", &request.authorization)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_string(&request.body)
        .map_err(|e| refused(&e))?;
    if response.status() != 200 {
        return Err(SearchError::Provider);
    }
    Ok(response.into_reader())
}

#[derive(Deserialize)]
struct SearchResponse {
    results: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Source {
    title: String,
    url: String,
    content: String,
    #[serde(default)]
    raw_content: Option<String>,
    #[serde(default)]
    published_date: Option<String>,
}

#[derive(Serialize)]
struct Citation<'a> {
    title: String,
    url: String,
    source_passage: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    publication_date: Option<String>,
    retrieval_date: &'a str,
}

#[derive(Serialize)]
struct Evidence<'a> {
    evidence: Vec<Citation<'a>>,
}

fn search_with(
    query: &str,
    credentials: impl FnOnce() -> SearchResult<String>,
    transport: impl FnOnce(Request) -> SearchResult<Box<dyn Read>>,
    date: impl FnOnce() -> SearchResult<String>,
) -> SearchResult<String> {
    let query = checked_topic(query)?;
    let key = credentials()?;
    if key.is_empty() || key.len() > MAX_KEY_BYTES || !key.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')
    }) {
        return Err(SearchError::Credentials);
    }
    // Do not forward a topic containing the configured key even if it evades the generic guard.
    if query.contains(key.as_str()) {
        return Err(SearchError::UnsafeQuery);
    }
    let body = serde_json::to_string(&SearchBody {
        query,
        search_depth: "basic",
        max_results: MAX_RESULTS,
        include_answer: false,
        // The same single credit as without it: the page's own text, not only the matched snippets.
        include_raw_content: "text",
    }).map_err(|_| SearchError::Response)?;
    let reader = transport(Request { url: ENDPOINT, authorization: format!("Bearer {key}"), body })?;
    let bytes = read_bounded(reader)?;
    let response: SearchResponse = serde_json::from_slice(&bytes).map_err(|_| SearchError::Response)?;
    let sources = response.results.into_iter().filter_map(|entry| serde_json::from_value(entry).ok());
    evidence_from(sources, &key, &date()?)
}

fn read_bounded(reader: impl Read) -> SearchResult<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take((MAX_RESPONSE_BYTES + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| SearchError::Response)?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(SearchError::Response);
    }
    Ok(bytes)
}

/// The passages a service matched to the query, then the page they come from when it says more than they do.
fn deepened(matched: &str, page: Option<&str>) -> String {
    let matched = source_text(matched, MAX_MATCH_CHARS);
    let page = page.map(|text| source_text(text, MAX_PASSAGE_CHARS)).unwrap_or_default();
    if matched.is_empty() { page }
    else if page.chars().count() <= matched.chars().count() { matched }
    else { source_text(&format!("{matched} … {page}"), MAX_PASSAGE_CHARS) }
}

fn evidence_from(sources: impl Iterator<Item = Source>, key: &str, today: &str) -> SearchResult<String> {
    let evidence = sources.filter_map(|source| {
        if !citation_url(&source.url, key) || [Some(&source.title), Some(&source.content), source.raw_content.as_ref()]
            .into_iter().flatten().any(|field| field.contains(key)) {
            return None;
        }
        let title = source_text(&source.title, MAX_TITLE_CHARS);
        let source_passage = deepened(&source.content, source.raw_content.as_deref());
        if title.is_empty() || source_passage.is_empty() || title.contains(key) || source_passage.contains(key) {
            return None;
        }
        let publication_date = source.published_date.as_deref()
            .filter(|s| !s.contains(key))
            .and_then(normalize_publication_date)
            .filter(|s| !s.contains(key));
        Some(Citation { title, url: source.url, source_passage, publication_date, retrieval_date: today })
    }).take(MAX_RESULTS).collect();
    serde_json::to_string(&Evidence { evidence }).map_err(|_| SearchError::Response)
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
        || ["local", "localhost", "internal", "lan", "home", "arpa", "onion", "invalid", "test"]
            .iter().any(|tld| suffix.eq_ignore_ascii_case(tld))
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

fn source_text(raw: &str, max_chars: usize) -> String {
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

fn normalize_publication_date(value: &str) -> Option<String> {
    if valid_date(value) {
        return Some(value.to_owned());
    }
    // News citations may supply an RFC-style date instead of ISO 8601.
    if value.len() > 35 || !value.is_ascii() || value.chars().any(hidden) {
        return None;
    }
    let mut parts = value.split_ascii_whitespace();
    let mut day = parts.next()?;
    if ["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"].contains(&day) {
        day = parts.next()?;
    }
    if !(1..=2).contains(&day.len()) || !day.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let month_name = parts.next()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter().position(|&name| name == month_name)? + 1;
    let year = parts.next()?;
    let time = parts.next()?;
    let zone = parts.next()?;
    if year.len() != 4 || time.len() != 8 || parts.next().is_some() {
        return None;
    }
    let zone = if matches!(zone, "GMT" | "UTC") {
        "Z".to_owned()
    } else if zone.len() == 5 && zone.as_bytes()[1..].iter().all(u8::is_ascii_digit) {
        format!("{}:{}", &zone[..3], &zone[3..])
    } else {
        return None;
    };
    let iso = format!("{year}-{month:02}-{day:0>2}T{time}{zone}");
    valid_date(&iso).then_some(iso)
}

fn valid_date(value: &str) -> bool {
    fn number(bytes: &[u8]) -> Option<u32> {
        bytes.iter().try_fold(0, |n, &b| Some(n * 10 + (b as char).to_digit(10)?))
    }
    let bytes = value.as_bytes();
    if bytes.len() < 10 || bytes.len() > 35 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let (Some(y), Some(m), Some(d)) = (number(&bytes[..4]), number(&bytes[5..7]), number(&bytes[8..10])) else {
        return false;
    };
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)),
        _ => 0,
    };
    if y == 0 || d == 0 || d > days { return false; }
    if bytes.len() == 10 { return true; }
    if bytes.len() < 20 || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':'
        || !number(&bytes[11..13]).is_some_and(|n| n <= 23)
        || !number(&bytes[14..16]).is_some_and(|n| n <= 59)
        || !number(&bytes[17..19]).is_some_and(|n| n <= 60) {
        return false;
    }
    let suffix = &bytes[19..];
    let zone = if let Some(fraction) = suffix.strip_prefix(b".") {
        let digits = fraction.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 { return false; }
        &fraction[digits..]
    } else { suffix };
    zone == b"Z" || (zone.len() == 6 && matches!(zone[0], b'+' | b'-') && zone[3] == b':'
        && number(&zone[1..3]).is_some_and(|n| n <= 23)
        && number(&zone[4..]).is_some_and(|n| n <= 59))
}

fn retrieval_date() -> SearchResult<String> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| SearchError::Clock)?;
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
