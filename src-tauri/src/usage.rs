//! Subscription usage ("how much of my 5-hour and weekly limit is used").
//!
//! Sources:
//! - Codex: the user's own `codex app-server`, method `account/rateLimits/read` (see `codex_usage`);
//!   no credentials are read.
//! - Claude Code, status line: the `rate_limits` object that Claude Code passes to a status line
//!   command (documented; Pro/Max/Ultra only, present after the first API response of a session).
//! - Claude Code, OAuth: the undocumented usage endpoint polled with the user's own read-only
//!   token (see `claude_oauth_usage`). The most recent snapshot of either source wins.

use crate::model::Agent;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    /// "5 hours", "Weekly", ...
    pub label: String,
    pub used_percent: f64,
    pub window_mins: Option<u64>,
    /// Epoch milliseconds.
    pub resets_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanUsage {
    pub agent: Agent,
    pub plan: Option<String>,
    pub windows: Vec<UsageWindow>,
    /// Epoch milliseconds when this snapshot was read.
    pub updated_ms: u64,
    pub source: String,
}

pub type UsageSink = std::sync::Arc<dyn Fn(PlanUsage) + Send + Sync>;
pub type ClaudeStatusSink = std::sync::Arc<dyn Fn(ClaudeUsageStatus) + Send + Sync>;
pub type AgyStatusSink = std::sync::Arc<dyn Fn(AgyUsageStatus) + Send + Sync>;

/// Where the passive Antigravity reading stands (`agy_statusline`): why there is no quota, or that there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgyUsageState {
    /// `agy`'s settings do not run Aether's status line hook.
    NotInstalled,
    /// The hook is installed and no reading was written yet: no interactive `agy` session ran since.
    Waiting,
    /// The reading file is there and cannot be understood.
    Unreadable,
    /// `agy` reported, and no bucket of the account is in use (all disabled or without a share).
    NoQuota,
    Available,
    /// A state a newer observer knows and this build does not.
    #[serde(other)]
    Unknown,
}

/// Separate from the quota snapshot, like `ClaudeUsageStatus`: a missing reading is never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyUsageStatus {
    pub state: AgyUsageState,
}

/// Connection observations, separate from quota snapshots (missing is never zero).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeUsageStatus {
    pub state: ClaudeUsageState,
    pub last_received_ms: Option<u64>,
    /// Outcome of the latest OAuth poll; absent until one ran (or after a status line report).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OauthStatus>,
}

/// Named result of one OAuth usage poll. Never carries the token or any server text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OauthState {
    Ok,
    NoCredentials,
    CredentialsInvalid,
    NoOauthToken,
    TokenExpired,
    Unauthorized,
    RateLimited,
    Network,
    ParseError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OauthStatus {
    pub state: OauthState,
    /// Minutes until the next poll, set while rate limited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_in_mins: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeUsageState {
    #[default]
    WaitingForStatusline,
    ConnectedWithoutLimits,
    Available,
}

impl ClaudeUsageStatus {
    pub fn received(has_limits: bool, now_ms: u64) -> Self {
        Self {
            state: if has_limits { ClaudeUsageState::Available } else { ClaudeUsageState::ConnectedWithoutLimits },
            last_received_ms: Some(now_ms),
            oauth: None,
        }
    }

    /// Folds an OAuth poll outcome in. Success counts as a quota report; a failure keeps the
    /// connection state and last report time (it never erases what was already known).
    pub fn with_oauth(&self, oauth: OauthStatus, now_ms: u64) -> Self {
        if oauth.state == OauthState::Ok {
            return Self { state: ClaudeUsageState::Available, last_received_ms: Some(now_ms), oauth: Some(oauth) };
        }
        Self { oauth: Some(oauth), ..self.clone() }
    }
}

/// Human label for a window length: 300 min is "5 hours", 10080 min is "Weekly".
pub fn window_label(mins: Option<u64>) -> String {
    match mins {
        Some(300) => "5 hours".to_owned(),
        Some(10_080) => "Weekly".to_owned(),
        Some(m) if m % 1440 == 0 => format!("{} days", m / 1440),
        Some(m) if m % 60 == 0 => format!("{} hours", m / 60),
        Some(m) => format!("{m} min"),
        None => "Limit".to_owned(),
    }
}

fn seconds_to_ms(v: &Value) -> Option<u64> {
    let n = v.as_f64()?;
    if n <= 0.0 {
        return None;
    }
    Some((n * 1000.0) as u64)
}

/// Codex: a `RateLimitSnapshot`, either a response `result` or a notification `params`
/// (both hold it under `rateLimits`).
pub fn parse_codex_snapshot(v: &Value, now_ms: u64) -> Option<PlanUsage> {
    let snap = v.get("rateLimits")?;
    let mut windows = Vec::new();
    for key in ["primary", "secondary"] {
        let Some(w) = snap.get(key).filter(|w| w.is_object()) else {
            continue;
        };
        let mins = w.get("windowDurationMins").and_then(Value::as_u64);
        windows.push(UsageWindow {
            label: window_label(mins),
            used_percent: w.get("usedPercent").and_then(Value::as_f64)?,
            window_mins: mins,
            resets_at: w.get("resetsAt").and_then(seconds_to_ms),
        });
    }
    if windows.is_empty() {
        return None;
    }
    windows.sort_by_key(|w| w.window_mins.unwrap_or(u64::MAX));
    Some(PlanUsage {
        agent: Agent::Codex,
        plan: snap.get("planType").and_then(Value::as_str).map(str::to_owned),
        windows,
        updated_ms: now_ms,
        source: "Codex app-server".to_owned(),
    })
}

/// Claude Code status line input: `rate_limits.five_hour` / `seven_day`
/// (`used_percentage` 0-100, `resets_at` epoch seconds). Either window may be absent.
pub fn parse_claude_statusline(v: &Value, now_ms: u64) -> Option<PlanUsage> {
    let limits = v.get("rate_limits")?;
    let mut windows = Vec::new();
    for (key, mins) in [("five_hour", 300_u64), ("seven_day", 10_080_u64)] {
        let Some(w) = limits.get(key).filter(|w| w.is_object()) else {
            continue;
        };
        let Some(used) = w.get("used_percentage").and_then(Value::as_f64) else {
            continue;
        };
        windows.push(UsageWindow {
            label: window_label(Some(mins)),
            used_percent: used,
            window_mins: Some(mins),
            resets_at: w.get("resets_at").and_then(seconds_to_ms),
        });
    }
    if windows.is_empty() {
        return None;
    }
    Some(PlanUsage {
        agent: Agent::Claude,
        plan: None,
        windows,
        updated_ms: now_ms,
        source: "Claude Code status line".to_owned(),
    })
}

/// Latest snapshot per agent.
#[derive(Default)]
pub struct UsageStore {
    items: Mutex<Vec<PlanUsage>>,
}

impl UsageStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, usage: PlanUsage) {
        let mut items = self.items.lock().unwrap();
        match items.iter_mut().find(|u| u.agent == usage.agent) {
            Some(slot) => *slot = usage,
            None => items.push(usage),
        }
    }

    pub fn all(&self) -> Vec<PlanUsage> {
        self.items.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_startup_is_waiting_not_an_invented_quota() {
        let status = serde_json::to_value(ClaudeUsageStatus::default()).unwrap();
        assert_eq!(status, json!({"state": "waitingForStatusline", "lastReceivedMs": null}));
        assert!(UsageStore::new().all().is_empty());
    }

    #[test]
    fn an_oauth_success_is_a_quota_report_and_a_failure_keeps_what_was_known() {
        let ok = OauthStatus { state: OauthState::Ok, retry_in_mins: None };
        let got = ClaudeUsageStatus::default().with_oauth(ok, 7);
        assert_eq!(got.state, ClaudeUsageState::Available);
        assert_eq!(got.last_received_ms, Some(7));

        let failed = OauthStatus { state: OauthState::RateLimited, retry_in_mins: Some(10) };
        let kept = got.with_oauth(failed, 99);
        assert_eq!(kept.state, ClaudeUsageState::Available);
        assert_eq!(kept.last_received_ms, Some(7));
        assert_eq!(serde_json::to_value(&kept).unwrap()["oauth"], json!({"state": "rateLimited", "retryInMins": 10}));

        let waiting = ClaudeUsageStatus::default().with_oauth(OauthStatus { state: OauthState::TokenExpired, retry_in_mins: None }, 5);
        assert_eq!(waiting.state, ClaudeUsageState::WaitingForStatusline);
        assert_eq!(waiting.last_received_ms, None);
        // A status line report replaces the poll outcome.
        assert_eq!(ClaudeUsageStatus::received(true, 8).oauth, None);
    }

    #[test]
    fn labels_the_known_windows() {
        assert_eq!(window_label(Some(300)), "5 hours");
        assert_eq!(window_label(Some(10_080)), "Weekly");
        assert_eq!(window_label(Some(1440)), "1 days");
        assert_eq!(window_label(Some(120)), "2 hours");
        assert_eq!(window_label(Some(45)), "45 min");
        assert_eq!(window_label(None), "Limit");
    }

    #[test]
    fn parses_a_codex_snapshot_into_two_ordered_windows() {
        let v = json!({"rateLimits": {
            "planType": "plus",
            "secondary": {"usedPercent": 61, "windowDurationMins": 10080, "resetsAt": 1793800000},
            "primary": {"usedPercent": 19, "windowDurationMins": 300, "resetsAt": 1793600000},
            "credits": {"hasCredits": false, "unlimited": false}}});
        let u = parse_codex_snapshot(&v, 5).unwrap();
        assert_eq!(u.agent, Agent::Codex);
        assert_eq!(u.plan.as_deref(), Some("plus"));
        assert_eq!(u.updated_ms, 5);
        let labels: Vec<_> = u.windows.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, vec!["5 hours", "Weekly"]);
        assert_eq!(u.windows[0].used_percent, 19.0);
        assert_eq!(u.windows[0].resets_at, Some(1_793_600_000_000));
    }

    #[test]
    fn codex_snapshot_without_windows_or_with_null_ones_is_ignored() {
        assert!(parse_codex_snapshot(&json!({}), 0).is_none());
        assert!(parse_codex_snapshot(&json!({"rateLimits": {"primary": null, "secondary": null}}), 0).is_none());
        assert!(parse_codex_snapshot(&json!({"rateLimits": {"primary": {"windowDurationMins": 300}}}), 0).is_none());
    }

    #[test]
    fn parses_the_claude_status_line_input() {
        let v = json!({"session_id": "s", "rate_limits": {
            "five_hour": {"used_percentage": 37.5, "resets_at": 1793600000},
            "seven_day": {"used_percentage": 12, "resets_at": 1793900000}}});
        let u = parse_claude_statusline(&v, 9).unwrap();
        assert_eq!(u.agent, Agent::Claude);
        assert_eq!(u.windows.len(), 2);
        assert_eq!(u.windows[0].label, "5 hours");
        assert_eq!(u.windows[0].used_percent, 37.5);
        assert_eq!(u.windows[1].label, "Weekly");
        assert_eq!(u.windows[1].resets_at, Some(1_793_900_000_000));
    }

    #[test]
    fn claude_windows_are_independent_and_may_be_absent() {
        let only_week = json!({"rate_limits": {"seven_day": {"used_percentage": 3, "resets_at": 1}}});
        let u = parse_claude_statusline(&only_week, 0).unwrap();
        assert_eq!(u.windows.len(), 1);
        assert_eq!(u.windows[0].label, "Weekly");
        // API accounts and early sessions have no rate_limits at all.
        assert!(parse_claude_statusline(&json!({"session_id": "s"}), 0).is_none());
        assert!(parse_claude_statusline(&json!({"rate_limits": {}}), 0).is_none());
    }

    #[test]
    fn the_store_keeps_the_latest_snapshot_per_agent() {
        let store = UsageStore::new();
        let mk = |agent, pct, t| PlanUsage {
            agent,
            plan: None,
            windows: vec![UsageWindow { label: "5 hours".into(), used_percent: pct, window_mins: Some(300), resets_at: None }],
            updated_ms: t,
            source: "test".into(),
        };
        store.set(mk(Agent::Codex, 10.0, 1));
        store.set(mk(Agent::Claude, 20.0, 2));
        store.set(mk(Agent::Codex, 30.0, 3));
        let all = store.all();
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().find(|u| u.agent == Agent::Codex).unwrap().windows[0].used_percent, 30.0);
    }
}
