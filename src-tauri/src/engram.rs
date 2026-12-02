//! Project-bound adapter over Engram's LOCAL HTTP API (transport C, decision L163).
//!
//! Safety by construction:
//! - Reads use GET against `127.0.0.1` on the allow-listed paths below.
//! - Explicit-save transport is isolated in `save`; it has no automatic caller or exposed tool.
//! - Every memory query needs an explicit, validated `project`, always sent as the `project` query parameter.
//!   `/projects` is a metadata-only exception for exact key discovery; it never returns memory content.
//!   There is no way to ask for another scope (no `all_projects`, no `scope`, no `--all`).
//! - Whatever the server answers is UNTRUSTED text: control, bidi, tag and other invisible characters are stripped, lengths
//!   are bounded, a row whose own `project` is not a string equal to the requested one (missing and null included) is
//!   dropped and counted, and nothing is ever interpreted.
//! - The adapter never starts, spawns or installs anything: no server on the port simply means unavailable.
//!   With `AETHER_OFFLINE=1` it never opens a socket.
//!
//! `Context::echoed` records whether the server repeated the requested project; a contradicting or non-string echo drops the context.
//! A context without an echo is attributed to the requested project by the request (live Engram 3.7.1: `/context` selects by the explicit `project` and 404s an unknown one). `/observations/{id}` is different: the server IGNORES `project` there (an id of another project is returned whatever is asked), so only the row's own `project` field binds it.
//!
//! AETHER reaches it only through `MemoryClient` (`aether/memory.rs`); the rest of the adapter is not used yet, hence the module-wide `dead_code` allowance.
#![allow(dead_code)]

mod save;
pub use save::{SaveFailure, SaveRequest};
mod projects;
pub use projects::{ProjectIdentity, Projects, MAX_PROJECTS};
pub(crate) use projects::safe_key;

use serde_json::Value;
use std::io::Read;
use std::time::Duration;

pub const DEFAULT_BASE: &str = "http://127.0.0.1:7437";
const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BODY: u64 = 64 * 1024;
pub const MAX_PROJECT: usize = 100;
pub const MAX_QUERY: usize = 200;
pub const MAX_LIMIT: usize = 20;
const MAX_FIELD: usize = 200;
const MAX_CONTENT: usize = 2000;
const MAX_CONTEXT: usize = 8000;

/// Why a read produced nothing. Each variant has one fixed Spanish sentence; server or OS text never gets here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Offline,
    InvalidProject,
    InvalidQuery,
    InvalidId,
    Unavailable,
    Ambiguous,
    NotFound,
    Server,
    Malformed,
    TooLarge,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Offline => "Engram no se consulta en modo sin conexión.",
            Self::InvalidProject => "El proyecto indicado no es válido.",
            Self::InvalidQuery => "La consulta no es válida.",
            Self::InvalidId => "El identificador de observación no es válido.",
            Self::Unavailable => "Engram no está disponible: no hay un servidor local respondiendo.",
            Self::Ambiguous => "Engram no pudo determinar el proyecto; la consulta se descartó.",
            Self::NotFound => "Engram no encontró lo pedido.",
            Self::Server => "Engram respondió con un error.",
            Self::Malformed => "Engram respondió algo que no se pudo entender.",
            Self::TooLarge => "La respuesta de Engram superó el tamaño permitido.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Available,
    Unavailable(&'static str),
}

/// One memory observation, every field sanitized and bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub id: u64,
    pub title: String,
    pub kind: String,
    pub project: String,
    pub topic_key: String,
    pub content: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub items: Vec<Observation>,
    /// Rows dropped because their own `project` was not the requested one.
    pub omitted: usize,
    /// Rows dropped because they had no usable id.
    pub malformed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub text: String,
    pub omitted: usize,
    /// True when the server repeated the requested project in its answer (informational: Engram 3.7.1 does not). The context is
    /// attributed to the requested project by the request itself, because the server selects by the explicit `project`.
    pub echoed: bool,
}

pub struct Engram {
    base: String,
    offline: bool,
    timeout: Duration,
}

impl Engram {
    /// Loopback base (`AETHER_ENGRAM_URL` if it is `http://127.0.0.1:<port>`, else the default port); offline mode read from `AETHER_OFFLINE`.
    pub fn new() -> Self {
        Self { base: base_from_env(std::env::var("AETHER_ENGRAM_URL").ok()), offline: crate::offline::enabled(), timeout: TIMEOUT }
    }

    /// An explicit base, accepted only if it is `http://127.0.0.1:<port>`.
    pub fn with_base(base: &str, offline: bool) -> Result<Self, Failure> {
        if !loopback(base) {
            return Err(Failure::Unavailable);
        }
        Ok(Self { base: base.trim_end_matches('/').to_owned(), offline, timeout: TIMEOUT })
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Is a local Engram answering? Never starts anything.
    pub fn capabilities(&self) -> Capability {
        match self.get("/health", &[]) {
            Ok(Value::Object(_)) => Capability::Available,
            Ok(_) => Capability::Unavailable(Failure::Malformed.message()),
            Err(e) => Capability::Unavailable(e.message()),
        }
    }

    pub fn search(&self, project: &str, query: &str, limit: usize) -> Result<Page, Failure> {
        let project = validate_project(project)?;
        let q = clean_query(query)?;
        let limit = limit.clamp(1, MAX_LIMIT);
        let v = self.get("/search", &[("q", &q), ("project", &project), ("limit", &limit.to_string())])?;
        let rows = match &v {
            Value::Array(a) => a.as_slice(),
            Value::Object(o) => ["results", "observations"].iter().find_map(|k| o.get(*k)?.as_array()).map(Vec::as_slice).ok_or(Failure::Malformed)?,
            _ => return Err(Failure::Malformed),
        };
        Ok(bind(rows, &project, limit))
    }

    pub fn context(&self, project: &str) -> Result<Context, Failure> {
        let project = validate_project(project)?;
        let v = self.get("/context", &[("project", &project)])?;
        let mut echoed = false;
        let text = match &v {
            Value::String(s) => s.as_str(),
            Value::Object(o) => {
                match o.get("project") {
                    None => {}
                    Some(Value::String(p)) if *p == project => echoed = true,
                    Some(_) => return Ok(Context { text: String::new(), omitted: 1, echoed: false }),
                }
                ["context", "content"].iter().find_map(|k| o.get(*k)?.as_str()).ok_or(Failure::Malformed)?
            }
            _ => return Err(Failure::Malformed),
        };
        Ok(Context { text: sanitize(text, MAX_CONTEXT, true), omitted: 0, echoed })
    }

    /// One observation by numeric id, still bound to `project`.
    pub fn observation(&self, project: &str, id: &str) -> Result<Page, Failure> {
        let project = validate_project(project)?;
        let numeric_id = id.parse::<u64>().ok().filter(|n| *n > 0);
        if numeric_id.is_none() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Failure::InvalidId);
        }
        let v = self.get(&format!("/observations/{id}"), &[("project", &project)])?;
        if !v.is_object() {
            return Err(Failure::Malformed);
        }
        // The HTTP body is already bounded by MAX_BODY. Do not apply search's snippet cap to a full read.
        let mut page = bind_with_content(std::slice::from_ref(&v), &project, 1, usize::MAX);
        if page.items.first().is_some_and(|o| Some(o.id) != numeric_id) {
            page.items.clear();
            page.malformed += 1;
        }
        Ok(page)
    }

    /// Read primitive: GET, no redirects, capped body, allow-listed path.
    fn get(&self, path: &str, params: &[(&str, &str)]) -> Result<Value, Failure> {
        if self.offline {
            return Err(Failure::Offline);
        }
        if !path_allowed(path) {
            return Err(Failure::Unavailable);
        }
        let mut url = format!("{}{}", self.base, path);
        for (i, (k, v)) in params.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(k);
            url.push('=');
            url.push_str(&encode(v));
        }
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(self.timeout).user_agent("aether-radar").build();
        let resp = match agent.get(&url).set("Accept", "application/json").call() {
            Ok(r) if r.status() == 200 => r,
            Ok(_) => return Err(Failure::Server),
            Err(ureq::Error::Status(409, _)) => return Err(Failure::Ambiguous),
            Err(ureq::Error::Status(404, _)) => return Err(Failure::NotFound),
            Err(ureq::Error::Status(..)) => return Err(Failure::Server),
            Err(ureq::Error::Transport(_)) => return Err(Failure::Unavailable),
        };
        let mut body = Vec::new();
        if resp.into_reader().take(MAX_BODY + 1).read_to_end(&mut body).is_err() {
            return Err(Failure::Unavailable);
        }
        if body.len() as u64 > MAX_BODY {
            return Err(Failure::TooLarge);
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| Failure::Malformed)?;
        if v.get("error").and_then(Value::as_str) == Some("ambiguous_project") {
            return Err(Failure::Ambiguous);
        }
        Ok(v)
    }
}

/// Project-bound memory for AETHER. Fakes inject data without opening a socket.
pub trait MemoryClient: Send + Sync {
    /// Diagnostic only. Unsupported clients never fall back to network or memory reads.
    fn health(&self) -> Result<(), Failure> { Err(Failure::Unavailable) }
    /// Writes are opt-in for implementations; callers must obtain confirmation first.
    fn save(&self, _request: &SaveRequest) -> Result<u64, SaveFailure> { Err(SaveFailure::Unsupported) }
    /// Discovery never falls back to a memory read on clients without support.
    fn projects(&self) -> Result<Projects, Failure> { Err(Failure::Unavailable) }
    fn search(&self, project: &str, query: &str, limit: usize) -> Result<Page, Failure>;
    fn context(&self, project: &str) -> Result<Context, Failure>;
    /// Unsupported clients fail closed; no fallback search or implicit network access.
    fn observation(&self, _project: &str, _id: &str) -> Result<Page, Failure> { Err(Failure::Unavailable) }
}

impl MemoryClient for Engram {
    fn health(&self) -> Result<(), Failure> {
        match self.get("/health", &[])? {
            Value::Object(_) => Ok(()),
            _ => Err(Failure::Malformed),
        }
    }
    fn save(&self, request: &SaveRequest) -> Result<u64, SaveFailure> { self.save_confirmed(request) }
    fn projects(&self) -> Result<Projects, Failure> { Engram::projects(self) }
    fn search(&self, project: &str, query: &str, limit: usize) -> Result<Page, Failure> { Engram::search(self, project, query, limit) }
    fn context(&self, project: &str) -> Result<Context, Failure> { Engram::context(self, project) }
    fn observation(&self, project: &str, id: &str) -> Result<Page, Failure> { Engram::observation(self, project, id) }
}

impl Default for Engram {
    fn default() -> Self {
        Self::new()
    }
}

/// Only literal `http://127.0.0.1:<port>`: no hostnames, no userinfo, no path.
fn loopback(base: &str) -> bool {
    let Some(port) = base.trim_end_matches('/').strip_prefix("http://127.0.0.1:") else { return false };
    !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
}

/// The base URL from `AETHER_ENGRAM_URL` when it is literal `http://127.0.0.1:<port>`; anything else is ignored.
fn base_from_env(url: Option<String>) -> String {
    match url {
        Some(u) if loopback(&u) => u.trim_end_matches('/').to_owned(),
        _ => DEFAULT_BASE.to_owned(),
    }
}

fn path_allowed(path: &str) -> bool {
    match path {
        // `/health` carries no memory content; it only tells whether a server is there.
        "/health" | "/search" | "/context" | "/projects" => true,
        _ => path.strip_prefix("/observations/").is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())),
    }
}

pub fn validate_project(project: &str) -> Result<String, Failure> {
    let ok = !project.trim().is_empty()
        && project.chars().count() <= MAX_PROJECT
        && !project.chars().any(|c| c.is_control() || c == '/' || c == '\\')
        && !project.contains("..");
    if ok { Ok(project.to_owned()) } else { Err(Failure::InvalidProject) }
}

fn clean_query(q: &str) -> Result<String, Failure> {
    let q = sanitize(q, MAX_QUERY, false);
    let q = q.trim();
    if q.is_empty() { Err(Failure::InvalidQuery) } else { Ok(q.to_owned()) }
}

/// Percent-encodes everything except RFC 3986 unreserved characters.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{2060}'..='\u{2064}' | '\u{061C}' | '\u{00AD}' | '\u{2028}' | '\u{2029}' | '\u{E0000}'..='\u{E007F}')
}

/// Drops control/format characters (keeping `\n` when `multiline`) and truncates to `max` characters.
pub(crate) fn sanitize(s: &str, max: usize, multiline: bool) -> String {
    s.chars().filter(|&c| (multiline && c == '\n') || !invisible(c)).take(max).collect()
}

fn text(row: &Value, key: &str, max: usize) -> String {
    row.get(key).and_then(Value::as_str).map(|s| sanitize(s, max, false)).unwrap_or_default()
}

fn row_id(row: &Value) -> Option<u64> {
    match row.get("id")? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) if !s.is_empty() && s.len() <= 18 && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    }
}

/// Project binding: a row whose own `project` is not a string equal to the requested one (including a missing or null one) is dropped and counted.
fn bind(rows: &[Value], project: &str, limit: usize) -> Page {
    bind_with_content(rows, project, limit, MAX_CONTENT)
}

fn bind_with_content(rows: &[Value], project: &str, limit: usize, content_chars: usize) -> Page {
    let mut page = Page::default();
    for row in rows {
        if row.get("project").and_then(Value::as_str) != Some(project) {
            page.omitted += 1;
            continue;
        }
        let Some(id) = row_id(row) else {
            page.malformed += 1;
            continue;
        };
        if page.items.len() >= limit {
            continue;
        }
        let field_limit = |max| if content_chars == usize::MAX { usize::MAX } else { max };
        page.items.push(Observation {
            id,
            title: text(row, "title", field_limit(MAX_FIELD)),
            kind: text(row, "type", field_limit(40)),
            project: project.to_owned(),
            topic_key: text(row, "topic_key", field_limit(MAX_FIELD)),
            content: row.get("content").and_then(Value::as_str).map(|s| sanitize(s, content_chars, true)).unwrap_or_default(),
            created_at: text(row, "created_at", field_limit(40)),
        });
    }
    page
}

#[cfg(test)]
mod tests;
