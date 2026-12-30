//! Claude Code plan usage from Anthropic's OAuth usage endpoint.
//!
//! The user chose this source explicitly (it supersedes the earlier "never read Claude
//! credentials" rule for this read-only purpose only). The endpoint is undocumented by
//! Anthropic and may change. Security properties, all enforced here:
//! - the file is only opened for reading, capped in size, and only `claudeAiOauth.accessToken`,
//!   `expiresAt` and `subscriptionType` are taken from it; the token is never refreshed or written;
//! - the token lives in [`Token`], whose `Debug` is redacted; it is only ever copied into the
//!   `Authorization` header of the one request to [`URL`], and no status, error or event holds it;
//! - an expired token is never sent.
use crate::model::Agent;
use crate::timeutil::parse_iso_ms;
use crate::usage::{window_label, OauthState, OauthStatus, PlanUsage, UsageSink, UsageWindow};
use serde_json::Value;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The only address the token is ever sent to.
pub const URL: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA: &str = "oauth-2025-04-20";
const USER_AGENT: &str = "claude-code/2.1.0";
const MAX_CREDENTIALS_BYTES: u64 = 64 * 1024;
const MAX_BODY_BYTES: u64 = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
pub const BASE_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const MAX_INTERVAL: Duration = Duration::from_secs(30 * 60);

/// An OAuth access token. Debug never prints it.
pub struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Debug)]
pub struct Credentials {
    token: Token,
    /// Epoch milliseconds, when the file says so.
    pub expires_at_ms: Option<u64>,
    pub subscription: Option<String>,
}

/// One GET. Built only by [`build_request`], so the URL is always [`URL`].
pub struct Request {
    pub url: &'static str,
    headers: Vec<(&'static str, String)>,
}

impl Request {
    pub fn headers(&self) -> &[(&'static str, String)] {
        &self.headers
    }
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(k, _)| *k).collect();
        write!(f, "Request {{ url: {:?}, headers: {:?} (values redacted) }}", self.url, names)
    }
}

#[derive(Debug)]
pub struct HttpReply {
    pub status: u16,
    pub body: String,
}

/// No answer at all (DNS, TLS, timeout, unreadable body).
#[derive(Debug)]
pub struct HttpFailure;

pub type HttpFn<'a> = &'a dyn Fn(&Request) -> Result<HttpReply, HttpFailure>;

pub struct Outcome {
    pub status: OauthStatus,
    pub usage: Option<PlanUsage>,
}

/// `$CLAUDE_CONFIG_DIR/.credentials.json` when set and non-empty, else `<home>/.claude/.credentials.json`.
pub fn credentials_path(config_dir: Option<&OsStr>, home: &Path) -> PathBuf {
    match config_dir.filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir).join(".credentials.json"),
        None => home.join(".claude").join(".credentials.json"),
    }
}

pub fn default_credentials_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    credentials_path(std::env::var_os("CLAUDE_CONFIG_DIR").as_deref(), &home)
}

/// Reads the credentials file read-only. Errors are named states, never file content.
pub fn load_credentials(path: &Path) -> Result<Credentials, OauthState> {
    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => OauthState::NoCredentials,
        _ => OauthState::CredentialsInvalid,
    })?;
    let mut raw = Vec::new();
    file.take(MAX_CREDENTIALS_BYTES + 1).read_to_end(&mut raw).map_err(|_| OauthState::CredentialsInvalid)?;
    if raw.len() as u64 > MAX_CREDENTIALS_BYTES {
        return Err(OauthState::CredentialsInvalid);
    }
    let file: CredentialsFile = serde_json::from_slice(&raw).map_err(|_| OauthState::CredentialsInvalid)?;
    let oauth = file.oauth.ok_or(OauthState::NoOauthToken)?;
    let token = oauth.access_token.as_ref().and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or(OauthState::NoOauthToken)?;
    // Present but not a non-negative integer: the expiry cannot be trusted, so the token is not sent.
    let expires_at_ms = match &oauth.expires_at {
        None => None,
        Some(v) => Some(v.as_u64().ok_or(OauthState::CredentialsInvalid)?),
    };
    Ok(Credentials {
        token: Token(token.to_owned()),
        expires_at_ms,
        subscription: oauth.subscription_type.as_ref().and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| s.chars().take(40).collect()),
    })
}

/// The credentials file as far as this module cares: serde skips every other field, so the refresh
/// token is never materialized.
#[derive(serde::Deserialize)]
struct CredentialsFile {
    #[serde(default, rename = "claudeAiOauth", deserialize_with = "object_only")]
    oauth: Option<OauthFields>,
}

#[derive(serde::Deserialize)]
struct OauthFields {
    #[serde(default, rename = "accessToken")]
    access_token: Option<Value>,
    /// Kept as a value (null included) so a present-but-wrong expiry is told apart from an absent one.
    #[serde(default, rename = "expiresAt", deserialize_with = "keep")]
    expires_at: Option<Value>,
    #[serde(default, rename = "subscriptionType")]
    subscription_type: Option<Value>,
}

fn keep<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    <Value as serde::Deserialize>::deserialize(d).map(Some)
}

/// `claudeAiOauth` as the typed fields when it is an object; any other shape is skipped unread.
fn object_only<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<OauthFields>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Option<OauthFields>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("any value") }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            <OauthFields as serde::Deserialize>::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Some)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> { Ok(None) }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> { Ok(None) }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> { Ok(None) }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok(None) }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> { Ok(None) }
        fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok(None) }
        fn visit_none<E>(self) -> Result<Self::Value, E> { Ok(None) }
    }
    d.deserialize_any(V)
}

pub fn build_request(token: &Token) -> Request {
    Request {
        url: URL,
        headers: vec![
            ("Authorization", format!("Bearer {}", token.0)),
            ("anthropic-beta", BETA.to_owned()),
            ("User-Agent", USER_AGENT.to_owned()),
            ("Accept", "application/json".to_owned()),
        ],
    }
}

/// `2026-04-11T07:00:00+00:00` (any fraction, `Z` or `±HH:MM`) as epoch milliseconds.
fn reset_ms(s: &str) -> Option<u64> {
    if let Some(utc) = s.strip_suffix('Z') {
        return parse_iso_ms(&format!("{utc}Z"));
    }
    let split = s.len().checked_sub(6)?;
    let (base, offset) = (s.get(..split)?, s.get(split..)?);
    let sign: i64 = match offset.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (h, m) = offset[1..].split_once(':')?;
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
        return None;
    }
    let shift = sign * (h * 3_600 + m * 60) * 1_000;
    let utc = parse_iso_ms(&format!("{base}Z"))? as i64 - shift;
    u64::try_from(utc).ok()
}

/// Maps the endpoint body into the Claude plan snapshot the status line also produces.
pub fn parse_usage(body: &str, plan: Option<String>, now_ms: u64) -> Option<PlanUsage> {
    let v: Value = serde_json::from_str(body).ok()?;
    let mut windows = Vec::new();
    for (key, mins) in [("five_hour", 300_u64), ("seven_day", 10_080_u64)] {
        let Some(w) = v.get(key).filter(|w| w.is_object()) else { continue };
        let Some(used) = w.get("utilization").and_then(Value::as_f64).filter(|u| u.is_finite()) else { continue };
        windows.push(UsageWindow {
            label: window_label(Some(mins)),
            used_percent: used,
            window_mins: Some(mins),
            resets_at: w.get("resets_at").and_then(Value::as_str).and_then(reset_ms),
        });
    }
    if windows.is_empty() {
        return None;
    }
    Some(PlanUsage { agent: Agent::Claude, plan, windows, updated_ms: now_ms, source: "Claude OAuth".to_owned() })
}

fn failed(state: OauthState) -> Outcome {
    Outcome { status: OauthStatus { state, retry_in_mins: None }, usage: None }
}

/// One poll: credentials, expiry check, request, mapping. Never sends an expired token.
pub fn poll_once(path: &Path, now_ms: u64, http: HttpFn) -> Outcome {
    let creds = match load_credentials(path) {
        Ok(c) => c,
        Err(state) => return failed(state),
    };
    if creds.expires_at_ms.is_some_and(|t| t <= now_ms) {
        return failed(OauthState::TokenExpired);
    }
    let reply = match http(&build_request(&creds.token)) {
        Ok(r) => r,
        Err(HttpFailure) => return failed(OauthState::Network),
    };
    match reply.status {
        200 => match parse_usage(&reply.body, creds.subscription, now_ms) {
            Some(usage) => Outcome { status: OauthStatus { state: OauthState::Ok, retry_in_mins: None }, usage: Some(usage) },
            None => failed(OauthState::ParseError),
        },
        401 | 403 => failed(OauthState::Unauthorized),
        429 => failed(OauthState::RateLimited),
        _ => failed(OauthState::Network),
    }
}

/// Delay before the next poll: 5 minutes, doubled after each rate limit up to 30 minutes.
pub fn next_delay(current: Duration, last: OauthState) -> Duration {
    if last == OauthState::RateLimited {
        (current * 2).clamp(BASE_INTERVAL, MAX_INTERVAL)
    } else {
        BASE_INTERVAL
    }
}

/// The real transport. Refuses any address but [`URL`], follows no redirect and caps the body.
fn http_get(req: &Request) -> Result<HttpReply, HttpFailure> {
    if req.url != URL {
        return Err(HttpFailure);
    }
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(TIMEOUT).build();
    let mut call = agent.get(req.url);
    for (name, value) in req.headers() {
        call = call.set(name, value);
    }
    match call.call() {
        Ok(resp) => {
            let status = resp.status();
            let mut body = String::new();
            resp.into_reader().take(MAX_BODY_BYTES).read_to_string(&mut body).map_err(|_| HttpFailure)?;
            Ok(HttpReply { status, body })
        }
        Err(ureq::Error::Status(status, _)) => Ok(HttpReply { status, body: String::new() }),
        Err(ureq::Error::Transport(_)) => Err(HttpFailure),
    }
}

/// Polls at start and every 5 minutes. A failed poll emits no snapshot, so the last good one stays.
pub fn spawn(usage: UsageSink, status: Arc<dyn Fn(OauthStatus) + Send + Sync>) {
    spawn_owned(usage, status).detach();
}

/// Stop wakes idle waits; an active request/sink finishes before join.
/// Drop signals stop without waiting for requests or callbacks.
pub struct Worker {
    stop: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    detached: bool,
}

impl Worker {
    pub fn stop(&self) {
        let (lock, wake) = &*self.stop;
        *lock.lock().unwrap() = true;
        wake.notify_all();
    }

    pub fn join(mut self) -> std::thread::Result<()> {
        self.stop();
        self.thread.take().unwrap().join()
    }

    fn detach(mut self) { self.detached = true; }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if !self.detached { self.stop(); }
    }
}

pub fn spawn_owned(usage: UsageSink, status: Arc<dyn Fn(OauthStatus) + Send + Sync>) -> Worker {
    spawn_with(usage, status, || poll_once(&default_credentials_path(), crate::collector::now_ms(), &http_get))
}

fn spawn_with(usage: UsageSink, status: Arc<dyn Fn(OauthStatus) + Send + Sync>, poll: impl Fn() -> Outcome + Send + 'static) -> Worker {
    let stop = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let signal = stop.clone();
    let thread = std::thread::spawn(move || {
        let (lock, wake) = &*signal;
        let mut delay = BASE_INTERVAL;
        while !*lock.lock().unwrap() {
            let out = poll();
            delay = next_delay(delay, out.status.state);
            let mut reported = out.status;
            if reported.state == OauthState::RateLimited {
                reported.retry_in_mins = Some(delay.as_secs().div_ceil(60));
            }
            if let Some(u) = out.usage {
                usage(u);
            }
            status(reported);
            let stopped = wake.wait_timeout_while(lock.lock().unwrap(), delay, |stop| !*stop).unwrap().0;
            if *stopped { break; }
        }
    });
    Worker { stop, thread: Some(thread), detached: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn owned_poller_finishes_current_callback_then_stops_without_another_poll() {
        let (entered, seen) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel();
        let (reported, status) = std::sync::mpsc::channel();
        let worker = spawn_with(Arc::new(|_| panic!("no usage for failed poll")), Arc::new(move |s| {
            reported.send(s).unwrap();
        }), move || {
            entered.send(()).unwrap();
            resume.recv().unwrap();
            failed(OauthState::RateLimited)
        });
        seen.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.stop();
        worker.stop();
        release.send(()).unwrap();
        worker.join().unwrap();
        let s = status.recv().unwrap();
        assert_eq!(s.state, OauthState::RateLimited);
        assert_eq!(s.retry_in_mins, Some(10));
        assert!(status.try_recv().is_err());
        assert!(seen.try_recv().is_err());
    }

    #[test]
    fn idle_stop_wakes_and_drop_does_not_join_a_callback() {
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = spawn_with(Arc::new(|_| {}), Arc::new(move |_| { tx.send(()).unwrap(); }), || failed(OauthState::Network));
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.stop();
        worker.stop();
        worker.join().unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel();
        let mut worker = spawn_with(Arc::new(|_| {}), Arc::new(|_| {}), move || {
            tx.send(()).unwrap();
            resume.recv().unwrap();
            failed(OauthState::Network)
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // Preserve a test-only cleanup handle while exercising nonblocking Drop.
        let thread = worker.thread.take().unwrap();
        drop(worker);
        release.send(()).unwrap();
        thread.join().unwrap();
    }

    #[test]
    fn legacy_detach_keeps_polling_and_success_still_emits_usage_before_status() {
        let (release, resume) = std::sync::mpsc::channel();
        let (tx, rx) = std::sync::mpsc::channel();
        let usage_tx = tx.clone();
        let mut worker = spawn_with(Arc::new(move |u| {
            assert_eq!(u.source, "Claude OAuth");
            usage_tx.send("usage").unwrap();
        }), Arc::new(move |s| {
            assert_eq!(s.state, OauthState::Ok);
            assert_eq!(s.retry_in_mins, None);
            tx.send("status").unwrap();
        }), move || {
            resume.recv().unwrap();
            Outcome { status: OauthStatus { state: OauthState::Ok, retry_in_mins: None }, usage: parse_usage(BODY, None, NOW) }
        });
        let stop = worker.stop.clone();
        let thread = worker.thread.take().unwrap();
        worker.detach();
        assert!(!*stop.0.lock().unwrap());
        release.send(()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "usage");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "status");
        *stop.0.lock().unwrap() = true;
        stop.1.notify_all();
        thread.join().unwrap();
    }

    #[test]
    fn legacy_spawn_signature_and_poll_schedule_are_preserved() {
        let _: fn(UsageSink, Arc<dyn Fn(OauthStatus) + Send + Sync>) = spawn;
        let _: fn(UsageSink, Arc<dyn Fn(OauthStatus) + Send + Sync>) -> Worker = spawn_owned;
        assert_eq!(BASE_INTERVAL, Duration::from_secs(300));
        assert_eq!(MAX_INTERVAL, Duration::from_secs(1800));
        let mut delay = BASE_INTERVAL;
        for secs in [600, 1200, 1800, 1800] {
            delay = next_delay(delay, OauthState::RateLimited);
            assert_eq!(delay, Duration::from_secs(secs));
        }
        assert_eq!(next_delay(delay, OauthState::Ok), BASE_INTERVAL);
    }

    const SECRET: &str = concat!("sk-ant-", "oat01-SECRET-TOKEN-VALUE");
    const NOW: u64 = 1_800_000_000_000;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("radar-oauth-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
        fn file(&self, content: &str) -> PathBuf {
            let p = self.0.join(".credentials.json");
            std::fs::write(&p, content).unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn creds(expires_at: u64) -> String {
        format!(r#"{{"claudeAiOauth":{{"accessToken":"{SECRET}","refreshToken":"r-NEVER-READ","expiresAt":{expires_at},"subscriptionType":"max"}}}}"#)
    }

    const BODY: &str = r#"{"five_hour":{"utilization":33.0,"resets_at":"2026-04-11T07:00:00+00:00"},"seven_day":{"utilization":80.5,"resets_at":"2026-04-14T07:00:00.123456+00:00"},"seven_day_opus":null,"seven_day_sonnet":{"utilization":5.0,"resets_at":"2026-04-14T07:00:00+00:00"}}"#;

    fn reply(status: u16, body: &str) -> Result<HttpReply, HttpFailure> {
        Ok(HttpReply { status, body: body.to_owned() })
    }

    /// Runs a poll with a recording fake transport.
    fn poll(path: &Path, answer: Result<HttpReply, HttpFailure>) -> (Outcome, Vec<String>) {
        let seen = RefCell::new(Vec::new());
        let answer = RefCell::new(Some(answer));
        let http = |req: &Request| {
            let mut line = format!("{}", req.url);
            for (k, v) in req.headers() {
                line.push_str(&format!("|{k}: {v}"));
            }
            seen.borrow_mut().push(line);
            answer.borrow_mut().take().unwrap()
        };
        let out = poll_once(path, NOW, &http);
        (out, seen.into_inner())
    }

    #[test]
    fn credentials_live_in_the_config_dir_when_set_else_in_the_home() {
        let home = Path::new("/home/u");
        assert_eq!(credentials_path(None, home), home.join(".claude").join(".credentials.json"));
        assert_eq!(credentials_path(Some(OsStr::new("")), home), home.join(".claude").join(".credentials.json"));
        assert_eq!(credentials_path(Some(OsStr::new("/cfg")), home), Path::new("/cfg").join(".credentials.json"));
    }

    #[test]
    fn reads_only_the_three_fields_from_a_valid_file() {
        let dir = Dir::new();
        let c = load_credentials(&dir.file(&creds(NOW + 1000))).unwrap();
        assert_eq!(c.token.0, SECRET);
        assert_eq!(c.expires_at_ms, Some(NOW + 1000));
        assert_eq!(c.subscription.as_deref(), Some("max"));
    }

    #[test]
    fn a_missing_file_is_no_credentials() {
        let dir = Dir::new();
        assert_eq!(load_credentials(&dir.0.join("nope.json")).unwrap_err(), OauthState::NoCredentials);
    }

    #[test]
    fn an_account_without_oauth_is_no_oauth_token() {
        let dir = Dir::new();
        assert_eq!(load_credentials(&dir.file(r#"{"mcpOAuth":{}}"#)).unwrap_err(), OauthState::NoOauthToken);
        assert_eq!(load_credentials(&dir.file(r#"{"claudeAiOauth":{"expiresAt":1}}"#)).unwrap_err(), OauthState::NoOauthToken);
        assert_eq!(load_credentials(&dir.file(r#"{"claudeAiOauth":{"accessToken":""}}"#)).unwrap_err(), OauthState::NoOauthToken);
    }

    #[test]
    fn malformed_or_oversized_files_are_invalid_and_never_echoed() {
        let dir = Dir::new();
        assert_eq!(load_credentials(&dir.file("{not json")).unwrap_err(), OauthState::CredentialsInvalid);
        let big = format!(r#"{{"claudeAiOauth":{{"accessToken":"{SECRET}","pad":"{}"}}}}"#, "x".repeat(70 * 1024));
        assert_eq!(load_credentials(&dir.file(&big)).unwrap_err(), OauthState::CredentialsInvalid);
    }

    #[test]
    fn an_expiry_that_is_not_a_non_negative_integer_is_invalid_credentials_and_makes_no_request() {
        let dir = Dir::new();
        for bad in ["1800000000000.0", "1.8e12", "\"1800000000000\"", "-5", "null", "true", "[]", "{}"] {
            let text = format!(r#"{{"claudeAiOauth":{{"accessToken":"{SECRET}","expiresAt":{bad}}}}}"#);
            let (out, seen) = poll(&dir.file(&text), reply(200, BODY));
            assert!(seen.is_empty(), "{bad}: no request with unreadable expiry");
            assert_eq!(out.status.state, OauthState::CredentialsInvalid, "{bad}");
            assert!(out.usage.is_none());
        }
        // An absent expiry still works (the endpoint decides).
        let absent = format!(r#"{{"claudeAiOauth":{{"accessToken":"{SECRET}"}}}}"#);
        assert_eq!(poll(&dir.file(&absent), reply(200, BODY)).0.status.state, OauthState::Ok);
    }

    #[test]
    fn the_refresh_token_is_ignored_whatever_its_shape_and_other_shapes_are_still_named() {
        let dir = Dir::new();
        let odd = format!(r#"{{"claudeAiOauth":{{"refreshToken":{{"deep":[1,2,{{"x":null}}]}},"accessToken":"{SECRET}","expiresAt":{}}}}}"#, NOW + 1000);
        assert_eq!(load_credentials(&dir.file(&odd)).unwrap().expires_at_ms, Some(NOW + 1000));
        for not_an_object in ["\"x\"", "[1]", "5", "null", "true"] {
            let text = format!(r#"{{"claudeAiOauth":{not_an_object}}}"#);
            assert_eq!(load_credentials(&dir.file(&text)).unwrap_err(), OauthState::NoOauthToken, "{not_an_object}");
        }
        let wrong_token = r#"{"claudeAiOauth":{"accessToken":5}}"#;
        assert_eq!(load_credentials(&dir.file(wrong_token)).unwrap_err(), OauthState::NoOauthToken);
    }

    #[test]
    fn odd_reset_timestamps_never_panic_or_become_zero() {
        for s in ["", "Z", "é", "+é:00", "+99:99", "2026-13-11T07:00:00+00:00", "+00:00", "2026-04-11T07:00:00+99:99", "garbage-garbage"] {
            assert_eq!(reset_ms(s), None, "{s:?}");
            let body = format!(r#"{{"five_hour":{{"utilization":1,"resets_at":{}}}}}"#, serde_json::to_string(s).unwrap());
            let u = parse_usage(&body, None, NOW).unwrap();
            assert_eq!(u.windows[0].resets_at, None, "{s:?}");
        }
    }

    #[test]
    fn an_expired_token_makes_no_request() {
        let dir = Dir::new();
        let (out, seen) = poll(&dir.file(&creds(NOW - 1)), reply(200, BODY));
        assert!(seen.is_empty(), "an expired token must not be sent anywhere");
        assert_eq!(out.status.state, OauthState::TokenExpired);
        assert!(out.usage.is_none());
    }

    #[test]
    fn the_request_goes_to_the_one_url_with_exactly_the_documented_headers() {
        let dir = Dir::new();
        let (_, seen) = poll(&dir.file(&creds(NOW + 60_000)), reply(200, BODY));
        assert_eq!(seen.len(), 1);
        assert_eq!(
            seen[0],
            format!("https://api.anthropic.com/api/oauth/usage|Authorization: Bearer {SECRET}|anthropic-beta: oauth-2025-04-20|User-Agent: claude-code/2.1.0|Accept: application/json")
        );
    }

    #[test]
    fn the_token_never_appears_in_debug_output_or_statuses() {
        let dir = Dir::new();
        let c = load_credentials(&dir.file(&creds(NOW + 60_000))).unwrap();
        let req = build_request(&c.token);
        for text in [format!("{c:?}"), format!("{:?}", c.token), format!("{req:?}")] {
            assert!(!text.contains(SECRET) && !text.contains("NEVER-READ"), "{text}");
        }
        for answer in [reply(200, BODY), reply(200, "garbage"), reply(401, SECRET), reply(429, ""), reply(500, SECRET), Err(HttpFailure)] {
            let (out, _) = poll(&dir.file(&creds(NOW + 60_000)), answer);
            let text = format!("{:?}{}", out.status, serde_json::to_string(&out.status).unwrap());
            assert!(!text.contains(SECRET), "{text}");
        }
    }

    #[test]
    fn maps_both_windows_skipping_null_optional_ones() {
        let u = parse_usage(BODY, Some("max".into()), NOW).unwrap();
        assert_eq!(u.agent, Agent::Claude);
        assert_eq!(u.plan.as_deref(), Some("max"));
        assert_eq!(u.updated_ms, NOW);
        assert_eq!(u.windows.len(), 2, "opus is null and sonnet is not a displayed window");
        assert_eq!((u.windows[0].label.as_str(), u.windows[0].used_percent, u.windows[0].window_mins), ("5 hours", 33.0, Some(300)));
        assert_eq!((u.windows[1].label.as_str(), u.windows[1].used_percent, u.windows[1].window_mins), ("Weekly", 80.5, Some(10_080)));
        assert_eq!(u.windows[0].resets_at, Some(1_775_890_800_000));
        assert_eq!(u.windows[1].resets_at, Some(1_776_150_000_123));

        let only_week = parse_usage(r#"{"five_hour":null,"seven_day":{"utilization":3,"resets_at":null}}"#, None, NOW).unwrap();
        assert_eq!(only_week.windows.len(), 1);
        assert_eq!(only_week.windows[0].label, window_label(Some(10_080)));
        assert_eq!(only_week.windows[0].resets_at, None);
    }

    #[test]
    fn offsets_other_than_utc_are_converted() {
        let u = parse_usage(r#"{"five_hour":{"utilization":1,"resets_at":"2026-04-11T09:00:00+02:00"}}"#, None, NOW).unwrap();
        assert_eq!(u.windows[0].resets_at, Some(1_775_890_800_000));
    }

    #[test]
    fn nothing_usable_is_none_never_zero() {
        for body in ["", "garbage", "[]", "{}", r#"{"five_hour":null,"seven_day":null}"#, r#"{"five_hour":{"resets_at":"2026-04-11T07:00:00Z"}}"#] {
            assert!(parse_usage(body, None, NOW).is_none(), "{body}");
        }
    }

    #[test]
    fn a_good_poll_reports_ok_with_the_snapshot() {
        let dir = Dir::new();
        let (out, _) = poll(&dir.file(&creds(NOW + 60_000)), reply(200, BODY));
        assert_eq!(out.status, OauthStatus { state: OauthState::Ok, retry_in_mins: None });
        let u = out.usage.unwrap();
        assert_eq!(u.source, "Claude OAuth");
        assert_eq!(u.plan.as_deref(), Some("max"));
    }

    #[test]
    fn a_malformed_body_is_a_parse_error_without_a_snapshot() {
        let dir = Dir::new();
        let (out, _) = poll(&dir.file(&creds(NOW + 60_000)), reply(200, r#"{"five_hour":"x"}"#));
        assert_eq!(out.status.state, OauthState::ParseError);
        assert!(out.usage.is_none(), "a failure emits no snapshot, so the previous one is kept");
    }

    #[test]
    fn http_failures_have_their_named_statuses() {
        let dir = Dir::new();
        let path = dir.file(&creds(NOW + 60_000));
        let state = |answer| poll(&path, answer).0.status.state;
        assert_eq!(state(reply(401, "")), OauthState::Unauthorized);
        assert_eq!(state(reply(403, "")), OauthState::Unauthorized);
        assert_eq!(state(reply(429, "")), OauthState::RateLimited);
        assert_eq!(state(reply(500, "")), OauthState::Network);
        assert_eq!(state(Err(HttpFailure)), OauthState::Network);
        assert!(poll(&path, reply(401, "")).0.usage.is_none());
    }

    #[test]
    fn credential_problems_pass_through_as_statuses_without_a_request() {
        let dir = Dir::new();
        let (out, seen) = poll(&dir.0.join("missing.json"), reply(200, BODY));
        assert_eq!(out.status.state, OauthState::NoCredentials);
        assert!(seen.is_empty());
    }

    #[test]
    fn backoff_doubles_after_a_rate_limit_up_to_thirty_minutes_and_resets_otherwise() {
        let mut d = BASE_INTERVAL;
        let mut seen = Vec::new();
        for _ in 0..5 {
            d = next_delay(d, OauthState::RateLimited);
            seen.push(d.as_secs() / 60);
        }
        assert_eq!(seen, vec![10, 20, 30, 30, 30]);
        assert_eq!(next_delay(d, OauthState::Ok), BASE_INTERVAL);
        assert_eq!(next_delay(d, OauthState::Network), BASE_INTERVAL);
        assert_eq!(next_delay(BASE_INTERVAL, OauthState::TokenExpired), BASE_INTERVAL);
    }
}
