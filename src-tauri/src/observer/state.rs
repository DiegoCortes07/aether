//! Shared synchronous observation fanout. Host effects and verifier startup are injected;
//! ticker ownership and filesystem/root selection remain with the host.
use crate::{away, claude_origin, collector, jarvis, monitor, notify, persistence, verify};
use crate::model::AgentEvent;
use crate::store::EventStore;
use crate::usage::{UsageSink, UsageStore};
use std::sync::{Arc, OnceLock};

type Events = Arc<dyn Fn(&str) -> Vec<AgentEvent> + Send + Sync>;

pub(crate) struct Inputs {
    pub store: Arc<EventStore>,
    pub memory: Option<Arc<persistence::Memory>>,
    pub notifier: Arc<notify::Notifier>,
    pub away: Arc<away::AwayLog>,
}

pub(crate) struct Callbacks {
    pub event: collector::Sink,
    pub alert: Arc<dyn Fn(&monitor::Alert) + Send + Sync>,
    pub receipt: Arc<dyn Fn(persistence::verify_receipts::ReceiptRow) + Send + Sync>,
    pub verification: Arc<dyn Fn(&verify::scheduler::StateEvent) + Send + Sync>,
}

pub(crate) struct State {
    pub verification: verify::runtime::Started,
    pub monitor: Arc<monitor::Monitor>,
    pub gentle_sessions: Arc<claude_origin::GentleSessions>,
    pub jarvis_slot: Arc<OnceLock<Arc<jarvis::Jarvis>>>,
    /// Owner delivery: every stage, including `Memory::observe`.
    pub sink: collector::Sink,
    /// Client delivery of events mirrored from the observer, which already persisted them:
    /// the same stages in the same order as `sink`, without `Memory::observe` (no double rows).
    /// Memory still serves receipts to verification.
    pub mirrored: collector::Sink,
}

impl State {
    /// Start verification at the old setup boundary, before monitor construction.
    /// The injected start owns its existing lifecycle; this constructor adds no ticker.
    pub fn new(
        input: Inputs,
        callbacks: Callbacks,
        start_verifier: impl FnOnce(Events, verify::scheduler::OnReceipt) -> verify::runtime::Started,
    ) -> Self {
        let events_of = input.store.clone();
        let events: Events = Arc::new(move |session| events_of.snapshot().into_iter()
            .filter(|e| e.session_id == session || e.parent_session_id.as_deref() == Some(session)).collect());
        let receipts_memory = input.memory.clone();
        let verdict_notifier = input.notifier.clone();
        let on_receipt: verify::scheduler::OnReceipt = Arc::new(move |_id, receipt| {
            let verdict = notify::Verdict::from_receipt(&receipt.verdict, receipt.exit_code, receipt.test_count, &receipt.integrity);
            verdict_notifier.on_verification(&receipt.session_id, &receipt.agent, Some(&receipt.project), verdict, collector::now_ms());
            let filter = persistence::verify_receipts::ReceiptFilter { session_id: Some(&receipt.session_id), project: None };
            if let Some(row) = receipts_memory.as_ref().and_then(|m| m.verify_receipts(filter, 1).ok()).and_then(|rows| rows.into_iter().next()) {
                (callbacks.receipt)(row);
            }
        });
        let verification = start_verifier(events, on_receipt);
        if let Some(scheduler) = &verification.scheduler {
            let state_notifier = input.notifier.clone();
            scheduler.set_on_state(Arc::new(move |event| {
                (callbacks.verification)(event);
                if let verify::scheduler::Phase::Finished(verify::scheduler::Finish::Skipped | verify::scheduler::Finish::Failed) = &event.phase {
                    state_notifier.on_verification(&event.session_id, "", Some(&event.project), notify::Verdict::Unverified, collector::now_ms());
                }
            }));
            let enabled_config = verification.config.clone();
            input.notifier.set_verifier(Arc::new(move |project| enabled_config.enabled(project)));
        }
        let jarvis_slot: Arc<OnceLock<Arc<jarvis::Jarvis>>> = Arc::new(OnceLock::new());
        let alert_jarvis = jarvis_slot.clone();
        let alert_notifier = input.notifier.clone();
        let alert_away = input.away.clone();
        let monitor = Arc::new(monitor::Monitor::new(Arc::new(move |alert| {
            (callbacks.alert)(alert);
            alert_notifier.on_alert(alert, collector::now_ms());
            alert_away.on_alert(alert);
            if let Some(j) = alert_jarvis.get() { j.on_alert(alert); }
        })));
        let gentle_sessions = Arc::new(claude_origin::GentleSessions::new());
        let gentle_noted = gentle_sessions.clone();
        let watched = monitor.clone();
        let event_verify = verification.verify.clone();
        let event_scheduler = verification.scheduler.clone();
        let memory = input.memory.clone();
        let deliver = Arc::new(move |event: AgentEvent, persist: bool| {
            // Mirrored backlog: the stages ignore old events anyway (and the monitor's inference marker
            // would silence a session first), so only the UI sees it. The store push already happened.
            if !persist && collector::now_ms().saturating_sub(event.ts) > notify::FRESH_MS {
                (callbacks.event)(event);
                return;
            }
            gentle_noted.note(&event);
            watched.observe(&event);
            input.notifier.on_event(&event, collector::now_ms());
            input.away.on_event(&event, collector::now_ms());
            event_verify.on_event(&event, collector::now_ms());
            // A resume cancels the running check only after Verify has seen it.
            if let Some(scheduler) = &event_scheduler { scheduler.on_event(&event); }
            if persist { if let Some(m) = &memory { m.observe(&event); } }
            (callbacks.event)(event);
        });
        let owned = deliver.clone();
        let sink = super::event_sink(input.store.clone(), Arc::new(move |event| owned(event, true)));
        let mirrored = super::event_sink(input.store, Arc::new(move |event| deliver(event, false)));
        Self { verification, monitor, gentle_sessions, jarvis_slot, sink, mirrored }
    }

    /// Kept separate so the host starts the monitor ticker before assembling usage.
    pub fn usage_sink(usage: Arc<UsageStore>, notifier: Arc<notify::Notifier>, away: Arc<away::AwayLog>, emit: UsageSink) -> UsageSink {
        super::usage_sink(usage, Arc::new(move |u| {
            notifier.on_usage(&u, collector::now_ms());
            away.on_usage(&u, collector::now_ms());
            emit(u);
        }))
    }
}

#[cfg(test)]
mod tests;
