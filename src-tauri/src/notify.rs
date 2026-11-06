//! Native notification policy, pure decisions only: which offered notices become a toast, when, and with what
//! text. Nothing here touches a window or the OS; the clock is passed in as `now_ms`.
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use crate::monitor::{Alert, AlertKind, AlertState};
use crate::model::AgentEvent;
use crate::persistence::NotifySettings;
use crate::usage::PlanUsage;

/// An offered notice waits this long before it may show.
pub const GRACE_MS: u64 = 3_000;
pub const HOUR_MS: u64 = 3_600_000;
pub const PHRASE_BLOCKED: &str = "Está esperando tu respuesta.";
pub const PHRASE_FINISHED: &str = "Terminó. Revisa el resultado antes de darlo por bueno.";
pub const PHRASE_RED: &str = "Necesita atención: bucle o cuota casi agotada.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind { Blocked, Finished, Red }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub kind: NoticeKind,
    pub agent: String,
    pub folder: String,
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
        Notice { id: id.to_string(), kind, agent: agent.to_string(), folder: folder_name(project) }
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
        let phrase = match self.kind {
            NoticeKind::Blocked => PHRASE_BLOCKED,
            NoticeKind::Finished => PHRASE_FINISHED,
            NoticeKind::Red => PHRASE_RED,
        };
        let body = if grouped > 0 { format!("{phrase} (+{grouped} más)") } else { phrase.to_string() };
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
}

impl Policy {
    pub fn new(settings: NotifySettings) -> Policy {
        Policy { settings, pending: Vec::new(), remembered: HashSet::new(), shown: VecDeque::new(), folded: 0 }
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


/// Where a toast is shown and what is known about the screen. The real one talks to Tauri; the tests use a fake.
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
}

impl Notifier {
    pub fn new(settings: NotifySettings, surface: Arc<dyn Surface>) -> Notifier {
        Notifier { policy: Mutex::new(Policy::new(settings)), tracker: Mutex::new(TurnTracker::default()), surface }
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
        let notice = self.tracker.lock().unwrap().observe(e, now_ms);
        if let Some(notice) = notice {
            self.policy.lock().unwrap().offer(now_ms, notice);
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
mod surface;
pub use surface::TauriSurface;

#[cfg(test)]
mod tests;
