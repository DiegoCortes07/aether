//! Remaining DeepSeek balance (`GET /user/balance`).
//!
//! The API key is a credential: it lives only in the operating-system credential store (Windows
//! Credential Manager; the Secret Service on Linux, with the environment as a read-only fallback), is never returned to the
//! UI, never logged and never put in an error text. The only place it is sent is the `Authorization` header of one request to `https://api.deepseek.com`; redirects are
//! not followed, so a server cannot bounce the key somewhere else.

use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const BASE: &str = "https://api.deepseek.com";
const SERVICE: &str = "aether-radar";
const ACCOUNT: &str = "deepseek-api-key";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: u64 = 64 * 1024;
const MAX_KEY: usize = 200;
const MIN_KEY: usize = 8;
/// An automatic refresh within this window reuses the last answer (the user can force one).
const CACHE_MS: u64 = 120_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Report {
    /// No key stored: nothing was asked of the network.
    NoKey,
    Ok { available: bool, currency: String, total: f64, granted: f64, topped_up: f64, updated_ms: u64 },
    /// `reason`: unauthorized | rate_limited | network | unexpected | store.
    Error { reason: String },
}

/// Where the key is kept. The real one is the OS store; tests use memory.
pub trait KeyStore: Send + Sync {
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, key: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

/// Start of the fixed sentence a Linux save answers when there is no Secret Service; the panel shows that one as it is.
pub(crate) const NO_SERVICE_PREFIX: &str = "No hay un servicio de secretos";

#[cfg(target_os = "linux")]
mod secret_service;

#[cfg(windows)]
pub struct OsKeyStore {
    account: &'static str,
}
#[cfg(windows)]
impl OsKeyStore {
    pub const fn new(account: &'static str) -> Self { Self { account } }
    pub const fn deepseek() -> Self { Self::new(ACCOUNT) }
    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, self.account).map_err(|_| "credential store unavailable".to_owned())
    }
}
#[cfg(windows)]
impl Default for OsKeyStore {
    fn default() -> Self { Self::deepseek() }
}
#[cfg(windows)]
impl KeyStore for OsKeyStore {
    fn get(&self) -> Result<Option<String>, String> {
        match self.entry()?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("credential store unavailable".into()),
        }
    }
    fn set(&self, key: &str) -> Result<(), String> {
        self.entry()?.set_password(key).map_err(|_| "could not save the key".to_owned())
    }
    fn clear(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("could not remove the key".into()),
        }
    }
}

/// Linux: the Secret Service when a session bus is there; otherwise nothing is read and a save says why (`secret_service`).
#[cfg(target_os = "linux")]
pub struct OsKeyStore(secret_service::Store<secret_service::Keyring>);
#[cfg(target_os = "linux")]
impl OsKeyStore {
    pub fn new(account: &'static str) -> Self { Self(secret_service::Store::system(account)) }
    pub fn deepseek() -> Self { Self::new(ACCOUNT) }
}
#[cfg(target_os = "linux")]
impl Default for OsKeyStore {
    fn default() -> Self { Self::deepseek() }
}
#[cfg(target_os = "linux")]
impl KeyStore for OsKeyStore {
    fn get(&self) -> Result<Option<String>, String> { self.0.get() }
    fn set(&self, key: &str) -> Result<(), String> { self.0.set(key) }
    fn clear(&self) -> Result<(), String> { self.0.clear() }
}

/// Other platforms have no credential store wired in: refuse rather than keep a secret in plain text.
#[cfg(not(any(windows, target_os = "linux")))]
pub struct OsKeyStore {
    _account: &'static str,
}
#[cfg(not(any(windows, target_os = "linux")))]
impl OsKeyStore {
    pub const fn new(account: &'static str) -> Self { Self { _account: account } }
    pub const fn deepseek() -> Self { Self::new(ACCOUNT) }
}
#[cfg(not(any(windows, target_os = "linux")))]
impl Default for OsKeyStore {
    fn default() -> Self { Self::deepseek() }
}
#[cfg(not(any(windows, target_os = "linux")))]
impl KeyStore for OsKeyStore {
    fn get(&self) -> Result<Option<String>, String> { Ok(None) }
    fn set(&self, _: &str) -> Result<(), String> { Err("no credential store on this platform".into()) }
    fn clear(&self) -> Result<(), String> { Ok(()) }
}

/// Name of the process-environment variable accepted when the credential store has no DeepSeek key.
const ENV_KEY: &str = "DEEPSEEK_API_KEY";

/// Reads the inner store first and, only when it has no entry, a valid key from the environment (read-only:
/// never written to disk, never part of an error). `set`/`clear` only ever touch the inner store.
pub struct EnvFallback<S> {
    inner: S,
    env: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
}
impl<S> EnvFallback<S> {
    pub fn new(inner: S, env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Self { inner, env: Box::new(env) }
    }
}
impl<S: KeyStore> KeyStore for EnvFallback<S> {
    fn get(&self) -> Result<Option<String>, String> {
        match self.inner.get()? {
            Some(k) => Ok(Some(k)),
            None => Ok((self.env)(ENV_KEY).and_then(|raw| validate_key(&raw).ok())),
        }
    }
    fn set(&self, key: &str) -> Result<(), String> { self.inner.set(key) }
    fn clear(&self) -> Result<(), String> { self.inner.clear() }
}

/// The production DeepSeek store: the OS credential store first (Credential Manager, the Secret Service), then `DEEPSEEK_API_KEY` from the process environment.
pub fn deepseek_with_env() -> EnvFallback<OsKeyStore> {
    EnvFallback::new(OsKeyStore::deepseek(), |name: &str| std::env::var(name).ok())
}

/// A key is one visible token. The text is never echoed back in the error.
pub fn validate_key(raw: &str) -> Result<String, String> {
    let k = raw.trim();
    if k.len() < MIN_KEY || k.len() > MAX_KEY || !k.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("La clave no tiene un formato válido.".into());
    }
    Ok(k.to_owned())
}

fn amount(v: &Value, k: &str) -> Option<f64> {
    let n = match v.get(k)? {
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

fn parse(body: &str, now_ms: u64) -> Report {
    let unexpected = || Report::Error { reason: "unexpected".into() };
    let Ok(v) = serde_json::from_str::<Value>(body) else { return unexpected() };
    let Some(available) = v.get("is_available").and_then(Value::as_bool) else { return unexpected() };
    let Some(infos) = v.get("balance_infos").and_then(Value::as_array) else { return unexpected() };
    let pick = infos.iter().find(|i| i.get("currency").and_then(Value::as_str) == Some("USD")).or_else(|| infos.first());
    let Some(info) = pick else { return unexpected() };
    let (Some(total), Some(granted), Some(topped_up)) = (amount(info, "total_balance"), amount(info, "granted_balance"), amount(info, "topped_up_balance")) else {
        return unexpected();
    };
    let currency = info.get("currency").and_then(Value::as_str).filter(|c| c.len() <= 8 && c.bytes().all(|b| b.is_ascii_uppercase())).unwrap_or("USD");
    Report::Ok { available, currency: currency.to_owned(), total, granted, topped_up, updated_ms: now_ms }
}

pub(crate) fn allowed(base: &str) -> bool {
    base.trim_end_matches('/') == BASE || (cfg!(test) && base.starts_with("http://127.0.0.1:"))
}

/// One request. Redirects are never followed and the body is capped.
pub fn fetch(base: &str, key: &str, now_ms: u64) -> Report {
    if !allowed(base) {
        return Report::Error { reason: "unexpected".into() };
    }
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(TIMEOUT).user_agent("aether-radar").build();
    let url = format!("{}/user/balance", base.trim_end_matches('/'));
    match agent.get(&url).set("Authorization", &format!("Bearer {key}")).set("Accept", "application/json").call() {
        Ok(resp) if resp.status() == 200 => {
            let mut body = String::new();
            if resp.into_reader().take(MAX_BODY).read_to_string(&mut body).is_err() {
                return Report::Error { reason: "unexpected".into() };
            }
            parse(&body, now_ms)
        }
        Ok(_) => Report::Error { reason: "unexpected".into() },
        Err(ureq::Error::Status(401 | 403, _)) => Report::Error { reason: "unauthorized".into() },
        Err(ureq::Error::Status(429, _)) => Report::Error { reason: "rate_limited".into() },
        Err(ureq::Error::Status(..)) => Report::Error { reason: "unexpected".into() },
        Err(ureq::Error::Transport(_)) => Report::Error { reason: "network".into() },
    }
}

pub struct Service {
    store: Box<dyn KeyStore>,
    base: String,
    cache: Mutex<Option<(u64, Report)>>,
    /// Bumped whenever the key changes, so an answer fetched with an old key is never cached.
    generation: AtomicU64,
}

impl Service {
    pub fn new(store: Box<dyn KeyStore>, base: &str) -> Self {
        Self { store, base: base.to_owned(), cache: Mutex::new(None), generation: AtomicU64::new(0) }
    }

    /// The production service: Credential Manager first, then `DEEPSEEK_API_KEY` (S2), for AETHER's turns, the balance
    /// and `/key` alike.
    pub fn system() -> Self {
        Self::system_with(OsKeyStore::deepseek(), |name| std::env::var(name).ok())
    }

    /// `system` over any store and environment reader, so the env fallback of the real service is testable.
    pub(crate) fn system_with<S: KeyStore + 'static>(store: S, env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Self::new(Box::new(EnvFallback::new(store, env)), BASE)
    }

    /// The saved key, for the one other place that sends it to DeepSeek (AETHER's own model turns). It never leaves Rust.
    pub(crate) fn stored_key(&self) -> Option<String> { self.store.get().ok().flatten() }

    pub fn configured(&self) -> bool {
        matches!(self.store.get(), Ok(Some(_)))
    }

    pub fn set_key(&self, raw: &str) -> Result<(), String> {
        let key = validate_key(raw)?;
        self.store.set(&key)?;
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.cache.lock().unwrap() = None;
        Ok(())
    }

    pub fn clear_key(&self) -> Result<(), String> {
        self.store.clear()?;
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.cache.lock().unwrap() = None;
        Ok(())
    }

    /// `force` skips the short cache (a user action); an automatic poll reuses a recent answer.
    pub fn report(&self, now_ms: u64, force: bool) -> Report {
        let key = match self.store.get() {
            Ok(Some(k)) => k,
            Ok(None) => return Report::NoKey,
            Err(_) => return Report::Error { reason: "store".into() },
        };
        if !force {
            if let Some((at, r)) = self.cache.lock().unwrap().as_ref() {
                if now_ms.saturating_sub(*at) < CACHE_MS && matches!(r, Report::Ok { .. }) {
                    return r.clone();
                }
            }
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let r = fetch(&self.base, &key, now_ms);
        if generation == self.generation.load(Ordering::SeqCst) {
            *self.cache.lock().unwrap() = Some((now_ms, r.clone()));
        }
        r
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const KEY: &str = "sk-test-0123456789abcdef";

    #[derive(Default)]
    struct Mem(Mutex<Option<String>>);
    impl KeyStore for Arc<Mem> {
        fn get(&self) -> Result<Option<String>, String> { Ok(self.0.lock().unwrap().clone()) }
        fn set(&self, k: &str) -> Result<(), String> { *self.0.lock().unwrap() = Some(k.to_owned()); Ok(()) }
        fn clear(&self) -> Result<(), String> { *self.0.lock().unwrap() = None; Ok(()) }
    }

    fn fallback(store: Arc<Mem>, env: Option<&'static str>) -> (EnvFallback<Arc<Mem>>, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let reader = move |name: &str| { log.lock().unwrap().push(name.to_owned()); env.map(str::to_owned) };
        (EnvFallback::new(store, reader), asked)
    }

    /// The service AETHER's turns, the balance and `/key` read (`Service::system`) takes the env key when the store has
    /// none, so `DEEPSEEK_API_KEY` alone makes DeepSeek ready; a stored key still wins.
    #[test]
    fn the_system_service_reads_deepseek_api_key_when_the_store_has_none() {
        let empty = Arc::new(Mem::default());
        let service = Service::system_with(empty.clone(), |name: &str| (name == "DEEPSEEK_API_KEY").then(|| KEY.to_owned()));
        assert_eq!(service.stored_key().as_deref(), Some(KEY));
        assert!(service.configured());
        assert_eq!(*empty.0.lock().unwrap(), None, "the env key is never saved");
        let saved = Arc::new(Mem(Mutex::new(Some("sk-saved-0123456789".into()))));
        let service = Service::system_with(saved, |_: &str| Some(KEY.to_owned()));
        assert_eq!(service.stored_key().as_deref(), Some("sk-saved-0123456789"));
    }

    #[test]
    fn the_store_wins_over_the_environment() {
        let mem = Arc::new(Mem::default());
        mem.set(KEY).unwrap();
        let (f, asked) = fallback(mem, Some("sk-from-env-0123456789"));
        assert_eq!(f.get(), Ok(Some(KEY.to_owned())));
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn the_environment_is_used_only_when_the_store_is_empty_and_is_never_persisted() {
        let mem = Arc::new(Mem::default());
        let (f, asked) = fallback(mem.clone(), Some("  sk-from-env-0123456789 "));
        assert_eq!(f.get(), Ok(Some("sk-from-env-0123456789".to_owned())));
        assert_eq!(*asked.lock().unwrap(), vec!["DEEPSEEK_API_KEY".to_owned()]);
        assert_eq!(mem.get(), Ok(None));
    }

    #[test]
    fn an_invalid_or_missing_environment_value_is_no_key() {
        for env in [None, Some(""), Some("   "), Some("short"), Some("has space inside-0123456789")] {
            let (f, _) = fallback(Arc::new(Mem::default()), env);
            assert_eq!(f.get(), Ok(None), "{env:?}");
        }
    }

    #[test]
    fn a_store_error_is_passed_through_without_reading_the_environment() {
        struct Broken;
        impl KeyStore for Broken {
            fn get(&self) -> Result<Option<String>, String> { Err("credential store unavailable".into()) }
            fn set(&self, _: &str) -> Result<(), String> { Err("x".into()) }
            fn clear(&self) -> Result<(), String> { Err("x".into()) }
        }
        let f = EnvFallback::new(Broken, |_: &str| Some("sk-from-env-0123456789".to_owned()));
        assert_eq!(f.get(), Err("credential store unavailable".to_owned()));
    }

    #[test]
    fn set_and_clear_only_touch_the_inner_store() {
        let mem = Arc::new(Mem::default());
        let (f, asked) = fallback(mem.clone(), Some("sk-from-env-0123456789"));
        f.set(KEY).unwrap();
        assert_eq!(mem.get(), Ok(Some(KEY.to_owned())));
        f.clear().unwrap();
        assert_eq!(mem.get(), Ok(None));
        assert!(asked.lock().unwrap().is_empty());
    }

    /// A one-route local server. Records (url, authorization) of every request.
    struct Server {
        base: String,
        seen: Arc<Mutex<Vec<(String, Option<String>)>>>,
    }
    fn serve(status: u16, headers: Vec<(&'static str, String)>, body: &'static str) -> Server {
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", http.server_addr().to_ip().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for rq in http.incoming_requests() {
                let auth = rq.headers().iter().find(|h| h.field.equiv("Authorization")).map(|h| h.value.to_string());
                log.lock().unwrap().push((rq.url().to_owned(), auth));
                let mut resp = tiny_http::Response::from_string(body).with_status_code(status);
                for (k, v) in &headers {
                    resp.add_header(tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap());
                }
                let _ = rq.respond(resp);
            }
        });
        Server { base, seen }
    }
    const OK_BODY: &str = r#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"99.00","granted_balance":"0.00","topped_up_balance":"99.00"},{"currency":"USD","total_balance":"12.34","granted_balance":"2.00","topped_up_balance":"10.34"}]}"#;

    #[test]
    fn asks_user_balance_with_a_bearer_key_and_prefers_usd() {
        let s = serve(200, vec![], OK_BODY);
        let r = fetch(&s.base, KEY, 42);
        assert_eq!(r, Report::Ok { available: true, currency: "USD".into(), total: 12.34, granted: 2.0, topped_up: 10.34, updated_ms: 42 });
        let seen = s.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, "/user/balance");
        assert_eq!(seen[0].1.as_deref(), Some(format!("Bearer {KEY}").as_str()));
    }

    #[test]
    fn falls_back_to_the_first_currency_and_reports_an_empty_account() {
        let s = serve(200, vec![], r#"{"is_available":false,"balance_infos":[{"currency":"CNY","total_balance":"0.00","granted_balance":"0.00","topped_up_balance":"0.00"}]}"#);
        match fetch(&s.base, KEY, 1) {
            Report::Ok { available, currency, total, .. } => assert_eq!((available, currency.as_str(), total), (false, "CNY", 0.0)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rejected_and_limited_keys_are_named_without_the_key() {
        for (code, want) in [(401, "unauthorized"), (403, "unauthorized"), (429, "rate_limited"), (500, "unexpected"), (402, "unexpected")] {
            let s = serve(code, vec![], r#"{"error":"nope"}"#);
            let r = fetch(&s.base, KEY, 1);
            assert_eq!(r, Report::Error { reason: want.into() }, "status {code}");
            assert!(!format!("{r:?} {}", serde_json::to_string(&r).unwrap()).contains(KEY));
        }
    }

    #[test]
    fn a_redirect_is_not_followed_so_the_key_never_reaches_another_host() {
        let other = serve(200, vec![], OK_BODY);
        let first = serve(302, vec![("Location", format!("{}/user/balance", other.base))], "");
        assert_eq!(fetch(&first.base, KEY, 1), Report::Error { reason: "unexpected".into() });
        assert!(other.seen.lock().unwrap().is_empty(), "the second server saw a request");
    }

    #[test]
    fn odd_bodies_never_become_a_balance() {
        for body in [
            "", "{nope", "[]", r#"{"is_available":true}"#, r#"{"is_available":true,"balance_infos":[]}"#,
            r#"{"is_available":"yes","balance_infos":[]}"#,
            r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"-1","granted_balance":"0","topped_up_balance":"0"}]}"#,
            r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"NaN","granted_balance":"0","topped_up_balance":"0"}]}"#,
            r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"1"}]}"#,
        ] {
            assert_eq!(parse(body, 1), Report::Error { reason: "unexpected".into() }, "{body}");
        }
    }

    #[test]
    fn a_closed_port_is_a_network_error_and_plain_http_to_the_internet_is_refused() {
        let dead = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
        assert_eq!(fetch(&dead, KEY, 1), Report::Error { reason: "network".into() });
        // Decided before any I/O: these must never be contacted, so the check is on `allowed` itself.
        for refused in ["https://api.deepseek.com.evil.example", "https://api.deepseek.com@evil.example", "https://api.deepseek.com:444", "https://evil.example", "http://api.deepseek.com", "http://127.0.0.1.evil.example", "ftp://api.deepseek.com", "api.deepseek.com", ""] {
            assert!(!allowed(refused), "{refused}");
        }
        assert!(allowed(BASE) && allowed("http://127.0.0.1:8080"));
    }

    #[test]
    fn keys_must_be_one_visible_token_and_are_never_echoed() {
        for bad in ["", "short", "has space inside-the-key", "line\nbreak-in-the-key", &"x".repeat(MAX_KEY + 1), "clave-con-ñ-acentuada"] {
            let e = validate_key(bad).unwrap_err();
            assert!(bad.len() < 6 || !e.contains(bad), "{e}");
        }
        assert_eq!(validate_key(&format!("  {KEY}\n")).unwrap(), KEY);
    }

    #[test]
    fn no_key_means_no_request_and_a_stored_key_is_used_then_cached() {
        let s = serve(200, vec![], OK_BODY);
        let svc = Service::new(Box::new(Arc::new(Mem::default())), &s.base);
        assert!(!svc.configured());
        assert_eq!(svc.report(1, true), Report::NoKey);
        assert!(s.seen.lock().unwrap().is_empty());

        svc.set_key(KEY).unwrap();
        assert!(svc.configured());
        assert!(matches!(svc.report(1_000, false), Report::Ok { .. }));
        let again = svc.report(1_000 + CACHE_MS - 1, false);
        assert!(matches!(again, Report::Ok { updated_ms: 1_000, .. }), "served from cache");
        assert_eq!(s.seen.lock().unwrap().len(), 1);
        assert!(matches!(svc.report(1_000 + CACHE_MS, false), Report::Ok { .. }));
        assert_eq!(s.seen.lock().unwrap().len(), 2, "cache expired");
        assert!(matches!(svc.report(1_000 + CACHE_MS + 1, true), Report::Ok { .. }));
        assert_eq!(s.seen.lock().unwrap().len(), 3, "force skips the cache");
    }

    #[test]
    fn changing_or_removing_the_key_drops_the_cached_answer() {
        let s = serve(200, vec![], OK_BODY);
        let mem = Arc::new(Mem::default());
        let svc = Service::new(Box::new(mem.clone()), &s.base);
        svc.set_key(KEY).unwrap();
        svc.report(1, false);
        svc.set_key("sk-another-key-9876543210").unwrap();
        svc.report(2, false);
        assert_eq!(s.seen.lock().unwrap().len(), 2, "a new key asks again");
        assert_eq!(s.seen.lock().unwrap()[1].1.as_deref(), Some("Bearer sk-another-key-9876543210"));
        svc.clear_key().unwrap();
        assert!(!svc.configured());
        assert_eq!(svc.report(3, false), Report::NoKey);
        assert!(svc.set_key("no good").is_err());
        assert!(!svc.configured(), "an invalid key is not stored");
    }

    #[test]
    fn an_answer_fetched_with_a_replaced_key_is_not_cached() {
        // A server that answers slowly, so the key can change while the request is in flight.
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", http.server_addr().to_ip().unwrap());
        let hits = Arc::new(Mutex::new(0usize));
        let h = hits.clone();
        std::thread::spawn(move || {
            for rq in http.incoming_requests() {
                *h.lock().unwrap() += 1;
                std::thread::sleep(Duration::from_millis(400));
                let _ = rq.respond(tiny_http::Response::from_string(OK_BODY));
            }
        });
        let svc = Arc::new(Service::new(Box::new(Arc::new(Mem::default())), &base));
        svc.set_key(KEY).unwrap();
        let inflight = { let s = svc.clone(); std::thread::spawn(move || s.report(1, false)) };
        std::thread::sleep(Duration::from_millis(100));
        svc.set_key("sk-another-key-9876543210").unwrap();
        inflight.join().unwrap();
        assert!(matches!(svc.report(2, false), Report::Ok { .. }));
        assert_eq!(*hits.lock().unwrap(), 2, "the old key's answer must not satisfy the new key");
    }

    #[test]
    fn failures_are_not_cached_as_answers() {
        let s = serve(401, vec![], "{}");
        let svc = Service::new(Box::new(Arc::new(Mem::default())), &s.base);
        svc.set_key(KEY).unwrap();
        svc.report(1, false);
        svc.report(2, false);
        assert_eq!(s.seen.lock().unwrap().len(), 2, "a rejected key is retried, not remembered");
    }

    #[test]
    fn the_stored_key_is_what_the_other_sender_reads_and_follows_changes() {
        let svc = Service::new(Box::new(Arc::new(Mem::default())), "http://127.0.0.1:1");
        assert_eq!(svc.stored_key(), None);
        svc.set_key(KEY).unwrap();
        assert_eq!(svc.stored_key().as_deref(), Some(KEY));
        svc.clear_key().unwrap();
        assert_eq!(svc.stored_key(), None);
    }

    #[test]
    fn the_wire_shape_is_camel_case_and_tagged() {
        let ok = serde_json::to_value(Report::Ok { available: true, currency: "USD".into(), total: 1.5, granted: 0.5, topped_up: 1.0, updated_ms: 7 }).unwrap();
        assert_eq!(ok, serde_json::json!({"state":"ok","available":true,"currency":"USD","total":1.5,"granted":0.5,"toppedUp":1.0,"updatedMs":7}));
        assert_eq!(serde_json::to_value(Report::NoKey).unwrap(), serde_json::json!({"state":"noKey"}));
        assert_eq!(serde_json::to_value(Report::Error { reason: "network".into() }).unwrap(), serde_json::json!({"state":"error","reason":"network"}));
    }
}
