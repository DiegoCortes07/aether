//! The OpenCode Go subscription's usage (`GET https://opencode.ai/inference/go/v1/usage`).
//!
//! OpenCode documents this endpoint for Go subscribers (https://opencode.ai/docs/go/): with the same API key Go is
//! used with (`Authorization: Bearer oc_sk_…`), it answers three meters of the monthly allowance, each a whole
//! percent used and when it resets:
//!
//! ```json
//! {"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"},
//!           "weekly":{"status":"rate-limited","percent":100,"resetsAt":"2026-11-23T00:00:00.000Z"},
//!           "monthly":{"status":"ok","percent":50,"resetsAt":"2026-12-01T00:00:00.000Z"}}}
//! ```
//!
//! `rolling` is the five-hour window, `weekly` resets on Monday at 00:00 UTC and `monthly` with the billing cycle.
//! A missing or invalid key answers 401, a key without an active Go subscription 403 (`EntitlementError`).
//!
//! What this module returns is exactly those numbers, as `UsageWindow`s the quota panel already draws; a meter that
//! is missing or malformed makes the whole answer «unexpected», never a zero. The key is a credential, kept like
//! DeepSeek's (`deepseek_balance`): only in the operating-system credential store, sent only in the
//! `Authorization` header of one request to `opencode.ai`, never logged nor put in an error text; redirects are not
//! followed. OpenCode's own sign-in is not read: the user gives Aether a key with `/key opencode-go`.

use crate::deepseek_balance::{validate_key, KeyStore, OsKeyStore};
use crate::usage::UsageWindow;
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const BASE: &str = "https://opencode.ai/inference/go";
/// Where `/key opencode-go` keeps the key in the credential store (service `aether-radar`).
pub const ACCOUNT: &str = "opencode-go-api-key";
/// The audit row of a saved key (payload `set`, never the key).
pub const AUDIT_KIND: &str = "opencode_go_key";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: u64 = 64 * 1024;
/// An automatic refresh within this window reuses the last good answer (a saved key forces one).
const CACHE_MS: u64 = 120_000;

/// The three meters, in the order the panel draws them: its label, the window length it names and the JSON field.
const METERS: [(&str, Option<u64>, &str); 3] = [("5 hours", Some(300), "rolling"), ("Weekly", Some(10_080), "weekly"), ("Mes", None, "monthly")];

#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    /// No key stored: nothing was asked of the network.
    NoKey,
    /// The three windows as OpenCode reported them; `limited` names the meters whose status was `rate-limited`.
    Ok { windows: Vec<UsageWindow>, limited: Vec<String>, updated_ms: u64 },
    /// `reason`: unauthorized | no_subscription | rate_limited | network | unexpected | store.
    Error { reason: String },
}

fn unexpected() -> Report {
    Report::Error { reason: "unexpected".into() }
}

/// The meters of a 200 answer, all three or none.
pub fn parse(body: &str, now_ms: u64) -> Report {
    let Ok(v) = serde_json::from_str::<Value>(body) else { return unexpected() };
    let Some(usage) = v.get("usage") else { return unexpected() };
    let mut windows = Vec::new();
    let mut limited = Vec::new();
    for (label, window_mins, field) in METERS {
        let Some(meter) = usage.get(field) else { return unexpected() };
        let percent = meter.get("percent").and_then(Value::as_f64).filter(|p| p.is_finite() && (0.0..=100.0).contains(p));
        let status = meter.get("status").and_then(Value::as_str).filter(|s| matches!(*s, "ok" | "rate-limited"));
        let resets_at = meter.get("resetsAt").and_then(Value::as_str).and_then(crate::timeutil::parse_iso_ms);
        let (Some(used_percent), Some(status), Some(resets_at)) = (percent, status, resets_at) else { return unexpected() };
        if status == "rate-limited" {
            limited.push(field.to_owned());
        }
        windows.push(UsageWindow { label: label.to_owned(), used_percent, window_mins, resets_at: Some(resets_at) });
    }
    Report::Ok { windows, limited, updated_ms: now_ms }
}

pub(crate) fn allowed(base: &str) -> bool {
    base.trim_end_matches('/') == BASE || (cfg!(test) && base.starts_with("http://127.0.0.1:"))
}

/// One request. Redirects are never followed and the body is capped.
pub fn fetch(base: &str, key: &str, now_ms: u64) -> Report {
    if !allowed(base) {
        return unexpected();
    }
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(TIMEOUT).user_agent("aether-radar").build();
    let url = format!("{}/v1/usage", base.trim_end_matches('/'));
    match agent.get(&url).set("Authorization", &format!("Bearer {key}")).set("Accept", "application/json").call() {
        Ok(resp) if resp.status() == 200 => {
            let mut body = String::new();
            if resp.into_reader().take(MAX_BODY).read_to_string(&mut body).is_err() {
                return unexpected();
            }
            parse(&body, now_ms)
        }
        Ok(_) => unexpected(),
        Err(ureq::Error::Status(401, _)) => Report::Error { reason: "unauthorized".into() },
        Err(ureq::Error::Status(403, _)) => Report::Error { reason: "no_subscription".into() },
        Err(ureq::Error::Status(429, _)) => Report::Error { reason: "rate_limited".into() },
        Err(ureq::Error::Status(..)) => unexpected(),
        Err(ureq::Error::Transport(_)) => Report::Error { reason: "network".into() },
    }
}

/// The credential store of the key, for `/key opencode-go` and the reader alike.
pub fn os_store() -> OsKeyStore {
    OsKeyStore::new(ACCOUNT)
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

    /// The production service: the OS credential store and OpenCode's host.
    pub fn system() -> Self {
        Self::new(Box::new(os_store()), BASE)
    }

    pub fn set_key(&self, raw: &str) -> Result<(), String> {
        let key = validate_key(raw)?;
        self.store.set(&key)?;
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }

    /// `force` skips the short cache (a user action); an automatic poll reuses a recent good answer.
    pub fn report(&self, now_ms: u64, force: bool) -> Report {
        let key = match self.store.get() {
            Ok(Some(k)) => k,
            Ok(None) => return Report::NoKey,
            Err(_) => return Report::Error { reason: "store".into() },
        };
        let mut cache = self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !force {
            if let Some((at, r)) = cache.as_ref() {
                if now_ms.saturating_sub(*at) < CACHE_MS && matches!(r, Report::Ok { .. }) {
                    return r.clone();
                }
            }
        }
        drop(cache);
        let generation = self.generation.load(Ordering::SeqCst);
        let r = fetch(&self.base, &key, now_ms);
        cache = self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if generation == self.generation.load(Ordering::SeqCst) {
            *cache = Some((now_ms, r.clone()));
        }
        r
    }
}

/// The reading for the quota panel: offline answers `NoKey` without reading the store or the network.
pub fn guarded(offline: bool, service: &Service, now_ms: u64, force: bool) -> Report {
    if offline {
        return Report::NoKey;
    }
    service.report(now_ms, force)
}

#[cfg(test)]
mod tests;
