//! Native notification policy, pure decisions only: which offered notices become a toast, when, and with what
//! text. Nothing here touches a window or the OS; the clock is passed in as `now_ms`.
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use crate::monitor::{Alert, AlertKind, AlertState};
use crate::model::{AgentEvent, Kind};
use crate::persistence::NotifySettings;
use crate::usage::PlanUsage;

/// An offered notice waits this long before it may show.
pub const GRACE_MS: u64 = 3_000;
pub const HOUR_MS: u64 = 3_600_000;
pub const PHRASE_BLOCKED: &str = "Está esperando tu respuesta.";
pub const PHRASE_FINISHED: &str = "Terminó. Revisa el resultado antes de darlo por bueno.";
/// A finished turn held for its verification verdict is released as "unverified" after this long without one.
pub const HOLD_MAX_MS: u64 = 20 * 60_000;
/// The same red verdict of a session reported again within this long is one report, not a second turn.
pub const SAME_VERDICT_MS: u64 = 60_000;
pub const PHRASE_RED: &str = "Necesita atención: bucle o cuota casi agotada.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind { Blocked, Finished, Red }

/// What the verification of a finished turn said, reduced to what the toast may claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Passed { tests: Option<u64> },
    Failed { exit: Option<i64> },
    TimedOut,
    Unverified,
}

impl Verdict {
    /// Maps a stored receipt. Only a pass whose integrity says `partial=false` counts as passed.
    pub fn from_receipt(verdict: &str, exit_code: Option<i64>, test_count: Option<u64>, integrity: &str) -> Verdict {
        match verdict {
            "passed" if integrity.split(';').any(|part| part.trim() == "partial=false") => Verdict::Passed { tests: test_count },
            "failed" => Verdict::Failed { exit: exit_code },
            "timeout" => Verdict::TimedOut,
            _ => Verdict::Unverified,
        }
    }

    fn phrase(self) -> String {
        match self {
            Verdict::Passed { tests: None } => "Terminó · la verificación pasó.".to_string(),
            Verdict::Passed { tests: Some(1) } => "Terminó · la verificación pasó (1 test).".to_string(),
            Verdict::Passed { tests: Some(n) } => format!("Terminó · la verificación pasó ({n} tests)."),
            Verdict::Failed { exit: Some(code) } => format!("Terminó · la verificación falló (exit {code})."),
            Verdict::Failed { exit: None } => "Terminó · la verificación falló (exit ?).".to_string(),
            Verdict::TimedOut => "Terminó · la verificación superó el tiempo límite.".to_string(),
            Verdict::Unverified => "Terminó · sin verificar.".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub kind: NoticeKind,
    pub agent: String,
    pub folder: String,
    /// Set only on a finished notice that went through verification.
    pub verdict: Option<Verdict>,
}

/// ONLY the last path segment of `project` (split on '/' and '\'), control characters removed, trimmed, at most
/// 40 chars; empty when there is no project. Shared by the toast and the "while you were away" rows.
pub fn folder_name(project: Option<&str>) -> String {
    let segment = project.unwrap_or("").split(['/', '\\']).filter(|s| !s.is_empty()).next_back().unwrap_or("");
    let cleaned: String = segment.chars().filter(|c| !c.is_control()).collect();
    cleaned.trim().chars().take(40).collect()
}

impl Notice {
    pub fn new(id: &str, kind: NoticeKind, agent: &str, project: Option<&str>) -> Notice {
        Notice { id: id.to_string(), kind, agent: agent.to_string(), folder: folder_name(project), verdict: None }
    }

    fn toast(&self, grouped: u32) -> Toast {
        let label = match self.agent.as_str() {
            "claude" => "Claude Code",
            "codex" => "Codex",
            "opencode" => "OpenCode",
            "agy" => "Antigravity",
            "deepseek" => "DeepSeek",
            _ => "Agente",
        };
        let title = if self.folder.is_empty() { label.to_string() } else { format!("{label} - {}", self.folder) };
        let phrase = match (self.verdict, self.kind) {
            (Some(verdict), _) => verdict.phrase(),
            (None, NoticeKind::Blocked) => PHRASE_BLOCKED.to_string(),
            (None, NoticeKind::Finished) => PHRASE_FINISHED.to_string(),
            (None, NoticeKind::Red) => PHRASE_RED.to_string(),
        };
        let body = if grouped > 0 { format!("{phrase} (+{grouped} más)") } else { phrase };
        Toast { title, body, grouped }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub title: String,
    pub body: String,
    pub grouped: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// The window is visible, focused and not minimised.
    pub in_view: bool,
    pub muted_until_ms: u64,
}

pub struct Policy {
    settings: NotifySettings,
    /// Offered notices with the instant they become due, oldest first.
    pending: Vec<(Notice, u64)>,
    /// Ids offered and not resolved yet, whether pending, shown or dropped.
    remembered: HashSet<String>,
    /// When the toasts of the last hour were shown.
    shown: VecDeque<(u64, NoticeKind)>,
    /// Notices held back by the budget since the last toast.
    folded: u32,
    /// Ids of finished notices still waiting for a verdict.
    held: HashSet<String>,
}

/// The turn-end instant of a held notice id `finished:{session}:{ts}` of `session`; session ids may contain ':'.
fn held_ts(id: &str, session: &str) -> Option<u64> {
    let rest = id.strip_prefix("finished:")?;
    let (owner, ts) = rest.rsplit_once(':')?;
    if owner != session { return None; }
    ts.parse().ok()
}

impl Policy {
    pub fn new(settings: NotifySettings) -> Policy {
        Policy { settings, pending: Vec::new(), remembered: HashSet::new(), shown: VecDeque::new(), folded: 0, held: HashSet::new() }
    }

    pub fn set_settings(&mut self, settings: NotifySettings) { self.settings = settings; }

    /// Whether any offered notice has passed its grace. Lets the caller skip asking the screen when nothing is due.
    pub fn has_due(&self, now_ms: u64) -> bool { self.pending.iter().any(|(_, at)| *at <= now_ms) }

    /// Registers a condition. False (and nothing queued) when the id is already pending or was already
    /// shown/dropped and has not been resolved.
    pub fn offer(&mut self, now_ms: u64, notice: Notice) -> bool {
        if !self.remembered.insert(notice.id.clone()) {
            return false;
        }
        self.pending.push((notice, now_ms + GRACE_MS));
        true
    }

    /// Like `offer`, but the notice waits for a verdict: due only after `HOLD_MAX_MS`, as unverified until settled.
    pub fn offer_held(&mut self, now_ms: u64, mut notice: Notice) -> bool {
        if !self.remembered.insert(notice.id.clone()) {
            return false;
        }
        notice.verdict = Some(Verdict::Unverified);
        self.held.insert(notice.id.clone());
        self.pending.push((notice, now_ms + HOLD_MAX_MS));
        true
    }

    /// A verdict arrived for `session`: settles its newest held finished notice (older held ones are dropped) and
    /// makes it due now. False when the session holds nothing.
    pub fn settle(&mut self, session: &str, verdict: Verdict, now_ms: u64) -> bool {
        let held_of: Vec<(String, u64)> = self.held.iter().filter_map(|id| held_ts(id, session).map(|ts| (id.clone(), ts))).collect();
        let Some((newest, _)) = held_of.iter().max_by_key(|(_, ts)| *ts).cloned() else { return false };
        for (id, _) in held_of.iter().filter(|(id, _)| *id != newest) {
            self.held.remove(id);
            self.pending.retain(|(n, _)| n.id != *id);
        }
        self.held.remove(&newest);
        if let Some((notice, at)) = self.pending.iter_mut().find(|(n, _)| n.id == newest) {
            notice.verdict = Some(verdict);
            notice.kind = if matches!(verdict, Verdict::Failed { .. } | Verdict::TimedOut) { NoticeKind::Red } else { NoticeKind::Finished };
            *at = now_ms;
        }
        true
    }

    /// The session moved on after `after_ts`: its held notices from earlier turns become due now as unverified.
    pub fn release_held(&mut self, session: &str, after_ts: u64, now_ms: u64) {
        let released: Vec<String> = self.held.iter().filter(|id| held_ts(id, session).is_some_and(|ts| ts < after_ts)).cloned().collect();
        for id in released {
            self.held.remove(&id);
            if let Some((_, at)) = self.pending.iter_mut().find(|(n, _)| n.id == id) {
                *at = now_ms;
            }
        }
    }

    /// The condition cleared: cancels a pending notice and forgets the id.
    pub fn resolve(&mut self, id: &str) {
        self.pending.retain(|(n, _)| n.id != id);
        self.remembered.remove(id);
    }

    /// Notices whose grace has passed, oldest first, each returned at most once.
    pub fn poll(&mut self, now_ms: u64, view: View) -> Vec<Toast> {
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|(_, at)| *at <= now_ms);
        self.pending = waiting;
        let mut toasts = Vec::new();
        for (notice, _) in due {
            if !self.settings.enabled || view.in_view || now_ms < view.muted_until_ms {
                continue;
            }
            while self.shown.front().is_some_and(|(t, _)| now_ms.saturating_sub(*t) >= HOUR_MS) {
                self.shown.pop_front();
            }
            // Routine "finished" toasts never take the last slots: a block or a red alert must always be able to get through.
            let per_hour = self.settings.per_hour as usize;
            let routine_cap = per_hour.saturating_sub((per_hour / 3).max(1));
            let routine_shown = self.shown.iter().filter(|(_, kind)| *kind == NoticeKind::Finished).count();
            let room = self.shown.len() < per_hour && (notice.kind != NoticeKind::Finished || routine_shown < routine_cap);
            if room {
                self.shown.push_back((now_ms, notice.kind));
                toasts.push(notice.toast(self.folded));
                self.folded = 0;
            } else {
                self.folded += 1;
            }
        }
        toasts
    }
}


/// Where a toast is shown and what is known about the screen. No real one is wired since the desktop app
/// was removed; the tests use a fake.
pub trait Surface: Send + Sync {
    /// The main window is visible, focused and not minimised.
    fn in_view(&self) -> bool;
    /// The instant until which the user muted notifications from the tray (0 when never).
    fn muted_until_ms(&self) -> u64;
    fn show(&self, toast: &Toast) -> Result<(), String>;
    /// Leaves the toast in the audit log, with only whether the system accepted it (an OS error text never goes in). On Windows the
    /// plugin answers before the toast is drawn, so "accepted" is not "seen".
    fn record(&self, toast: &Toast, shown: bool);
}

/// Turns the critical events (blocked on permission, finished turn, loop or quota nearly spent) into native toasts
/// through the policy.
pub struct Notifier {
    policy: Mutex<Policy>,
    tracker: Mutex<TurnTracker>,
    surface: Arc<dyn Surface>,
    /// Whether verification is on for a project path; a finished turn there is held for its verdict.
    verifier: Mutex<Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>>,
    /// When a red verdict toast was last offered for a (session, verdict): the same verdict reported again within
    /// `SAME_VERDICT_MS` is the same report, a later one is another turn's.
    recent_red: Mutex<HashMap<String, u64>>,
}

impl Notifier {
    pub fn new(settings: NotifySettings, surface: Arc<dyn Surface>) -> Notifier {
        Notifier { policy: Mutex::new(Policy::new(settings)), tracker: Mutex::new(TurnTracker::default()), surface, verifier: Mutex::new(None), recent_red: Mutex::new(HashMap::new()) }
    }

    pub fn set_verifier(&self, f: Arc<dyn Fn(&str) -> bool + Send + Sync>) { *self.verifier.lock().unwrap() = Some(f); }

    /// A verification verdict arrived for the turn of `session`.
    pub fn on_verification(&self, session: &str, agent: &str, project: Option<&str>, verdict: Verdict, now_ms: u64) {
        let mut policy = self.policy.lock().unwrap();
        if policy.settle(session, verdict, now_ms) {
            return;
        }
        let tag = match verdict {
            Verdict::Failed { exit: Some(code) } => format!("failed:{code}"),
            Verdict::Failed { exit: None } => "failed:?".to_string(),
            Verdict::TimedOut => "timeout".to_string(),
            Verdict::Passed { .. } | Verdict::Unverified => return,
        };
        {
            let mut recent = self.recent_red.lock().unwrap();
            recent.retain(|_, at| now_ms.saturating_sub(*at) < HOLD_MAX_MS);
            let key = format!("{session}:{tag}");
            if recent.get(&key).is_some_and(|at| now_ms.saturating_sub(*at) < SAME_VERDICT_MS) {
                return;
            }
            recent.insert(key, now_ms);
        }
        let mut notice = Notice::new(&format!("verdict:{session}:{tag}:{now_ms}"), NoticeKind::Red, agent, project);
        notice.verdict = Some(verdict);
        policy.offer(now_ms, notice);
    }

    pub fn set_settings(&self, settings: NotifySettings) { self.policy.lock().unwrap().set_settings(settings); }

    pub fn on_alert(&self, alert: &Alert, now_ms: u64) {
        let kind = match alert.kind {
            AlertKind::UnattendedBlock => NoticeKind::Blocked,
            AlertKind::ExecutionLoop => NoticeKind::Red,
            _ => return,
        };
        let mut policy = self.policy.lock().unwrap();
        match alert.state {
            AlertState::Open => { policy.offer(now_ms, Notice::new(&alert.id, kind, &alert.agent, alert.project.as_deref())); }
            AlertState::Resolved => policy.resolve(&alert.id),
        }
    }

    /// Feeds one event to the turn tracker; a finished turn worth looking at becomes a notice.
    pub fn on_event(&self, e: &AgentEvent, now_ms: u64) {
        let resumes = matches!(e.kind, Kind::Prompt | Kind::ToolStart | Kind::SubagentStart | Kind::PermissionRequest)
            && e.parent_session_id.is_none() && e.actor.is_none() && e.actor_id.is_none();
        if resumes {
            self.policy.lock().unwrap().release_held(&e.session_id, e.ts, now_ms);
        }
        let notice = self.tracker.lock().unwrap().observe(e, now_ms);
        if let Some(notice) = notice {
            let hold = e.kind == Kind::TurnEnd && notice.kind == NoticeKind::Finished && {
                let verifier = self.verifier.lock().unwrap().clone();
                match (verifier, e.project.as_deref()) {
                    (Some(f), Some(project)) => f(project),
                    _ => false,
                }
            };
            let mut policy = self.policy.lock().unwrap();
            if hold { policy.offer_held(now_ms, notice); } else { policy.offer(now_ms, notice); }
        }
    }

    /// Offers a red notice for every quota window nearly spent in a fresh snapshot.
    pub fn on_usage(&self, u: &PlanUsage, now_ms: u64) {
        let notices = events::quota_notices(u, now_ms);
        let mut policy = self.policy.lock().unwrap();
        for notice in notices {
            policy.offer(now_ms, notice);
        }
    }

    /// Shows what is due and returns how many toasts went out.
    pub fn tick(&self, now_ms: u64) -> usize {
        if !self.policy.lock().unwrap().has_due(now_ms) { return 0; }
        let view = View { in_view: self.surface.in_view(), muted_until_ms: self.surface.muted_until_ms() };
        let toasts = self.policy.lock().unwrap().poll(now_ms, view);
        let mut shown = 0;
        for toast in toasts {
            let reached = self.surface.show(&toast).is_ok();
            if reached { shown += 1; }
            self.surface.record(&toast, reached);
        }
        shown
    }

    /// `tick` that never lets a panic out, so one bad toast cannot end the notifications of the whole session.
    pub fn tick_safely(&self, now_ms: u64) -> usize {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.tick(now_ms))).unwrap_or(0)
    }
}

mod events;
pub use events::{agent_key, coverage, quota_notices, Coverage, Support, TurnTracker, FRESH_MS, QUOTA_FRESH_MS, QUOTA_RED_PERCENT, RELEVANT_MS};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod finished_with_verdict;
