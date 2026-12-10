//! Shared backend construction; no UI, provider detection, or worker startup.
use crate::{aether, assistant, jarvis, monitor};
use crate::agent_feed::worker::CoverageSnapshot;
use crate::assistant::{actions::Terminals, api};
use crate::assistant_deepseek::{DeepseekProvider, KeySource, SpendLog};
use crate::persistence::Memory;
use crate::store::EventStore;
use std::sync::{Arc, OnceLock};

pub(crate) struct Inputs {
    pub store: Arc<EventStore>,
    pub primary: Arc<dyn assistant::Provider>,
    pub fallback: Option<Arc<dyn assistant::Provider>>,
    pub limits: assistant::Limits,
    pub memory: Option<Arc<Memory>>,
    pub monitor: Arc<monitor::Monitor>,
    pub key_reader: KeySource,
    pub spend: Arc<SpendLog>,
    pub jarvis_slot: Arc<OnceLock<Arc<jarvis::Jarvis>>>,
    pub feed: Option<CoverageSnapshot>,
}

pub(crate) struct Callbacks {
    pub note: jarvis::NoteSink,
    pub event: aether::EventSink,
    pub quota: Arc<dyn Fn() -> String + Send + Sync>,
}

/// The terminal client receives the very instances shared by both engines.
/// This is an assembly seam, not another dispatcher or persistence owner.
pub(crate) struct Backend {
    pub assistant: Arc<assistant::Assistant>,
    /// Held so the Jarvis worker lives as long as the backend; nothing reads it since the desktop app was removed.
    #[allow(dead_code)]
    pub jarvis: Arc<jarvis::Jarvis>,
    pub aether: Arc<aether::Aether>,
}

impl Backend {
    pub fn new(input: Inputs, callbacks: Callbacks) -> Self {
        #[cfg(not(test))]
        let apis = api::ENGINES.into_iter().filter_map(|engine| {
            engine.configure_system().ok().map(|p| (engine, p))
        });
        #[cfg(test)]
        let apis = std::iter::empty();
        Self::new_with_apis(input, callbacks, apis)
    }

    fn new_with_apis(input: Inputs, callbacks: Callbacks, apis: impl IntoIterator<Item = (api::Engine, Arc<dyn assistant::Provider>)>) -> Self {
        // Every engine but DeepSeek (which records its own priced spend) is metered into the usage log that rides on the shared spend log.
        let usage_log = input.spend.usage_log();
        let meter = |p: Arc<dyn assistant::Provider>| assistant::usage::Metered::wrap(p, usage_log.clone());
        // The direct APIs are billed to the user's own key: each answered call is also priced and added to the spend
        // the database keeps by day, which is what the quota panels show. Without a database it is only metered.
        let spend: Option<assistant::usage::CallSink> = input.memory.clone().map(|memory| {
            Arc::new(move |provider: &str, model: &str, ts: u64, usage: &assistant::usage::Usage| {
                // An unpriced engine (`local`) costs nothing: no spend row at all, never a «sin precio» one. Its usage still goes to the ledger.
                if assistant::pricing::is_priced(provider) { memory.record_api_spend(provider, model, ts, assistant::pricing::cost_micro_usd(provider, model, usage)); }
                // One ledger row per call (fresh key); the call layer knows no project or mission, so both are NULL. A
                // failed write loses the row only: the call already answered.
                let _ = memory.usage_record(&crate::persistence::usage_ledger::UsageRow::from_api_call(provider, model, ts, usage));
            }) as assistant::usage::CallSink
        });
        let assistant = Arc::new(assistant::Assistant::new(
            input.store, meter(input.primary), input.fallback.map(&meter), input.limits,
        ));
        if let Some(memory) = input.memory { assistant.set_memory(memory); }
        assistant.set_deepseek(Arc::new(DeepseekProvider::new(input.key_reader, input.spend)));
        for (engine, provider) in apis {
            assistant.set_api(engine, match &spend {
                Some(sink) => assistant::usage::Metered::wrap_with(provider, usage_log.clone(), sink.clone()),
                None => meter(provider),
            });
        }
        // The Claude Code, Codex and OpenCode CLI engines (T4). Unit tests never wire them: a test must not find a real CLI.
        #[cfg(not(test))]
        {
            assistant.set_claude(meter(Arc::new(crate::assistant_claude::ClaudeProvider::detect())));
            assistant.set_openai(meter(Arc::new(crate::assistant_codex::OpenAiProvider::detect())));
            assistant.set_opencode(meter(Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine())));
        }
        let jarvis = jarvis::Jarvis::new(assistant.clone(), callbacks.note);
        let _ = input.jarvis_slot.set(jarvis.clone());
        let aether = aether::Aether::new(assistant.clone(), input.monitor, callbacks.event);
        if let Some(feed) = input.feed { aether.set_feed_coverage(feed); }
        aether.set_quota_source(callbacks.quota);
        // A mission's watch reaches the engine again to run the integrations scheduled for when it ends.
        aether.attach();
        // The real, read-only Engram reader; unit tests keep the tools unavailable.
        #[cfg(not(test))]
        {
            aether.set_memory_client(Arc::new(crate::engram::Engram::new()));
            let _ = aether.profiles();
        }
        Self { assistant, jarvis, aether }
    }

    /// Late host wiring, after the backend is built. Each dependency is
    /// independent: an absent value does not clear or gate the other one.
    pub fn wire_terminal(&self, tail: Option<assistant::TerminalTail>, actions: Option<Arc<dyn Terminals>>) {
        if let Some(tail) = tail { self.assistant.set_terminal_tail(tail); }
        if let Some(actions) = actions { self.assistant.set_terminals(actions); }
    }
}

#[cfg(test)]
mod tests;
