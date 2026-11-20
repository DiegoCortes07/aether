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

/// The desktop and future owner receive the very instances shared by both engines.
/// This is an assembly seam, not another dispatcher or persistence owner.
pub(crate) struct Backend {
    pub assistant: Arc<assistant::Assistant>,
    pub jarvis: Arc<jarvis::Jarvis>,
    pub aether: Arc<aether::Aether>,
}

impl Backend {
    pub fn new(input: Inputs, callbacks: Callbacks) -> Self {
        #[cfg(not(test))]
        let apis = api::ENGINES.into_iter().filter_map(|engine| {
            engine.configure(|name| std::env::var(name).ok()).ok().map(|p| (engine, p))
        });
        #[cfg(test)]
        let apis = std::iter::empty();
        Self::new_with_apis(input, callbacks, apis)
    }

    fn new_with_apis(input: Inputs, callbacks: Callbacks, apis: impl IntoIterator<Item = (api::Engine, Arc<dyn assistant::Provider>)>) -> Self {
        // Every engine but DeepSeek (which records its own priced spend) is metered into the usage log that rides on the shared spend log.
        let usage_log = input.spend.usage_log();
        let meter = |p: Arc<dyn assistant::Provider>| assistant::usage::Metered::wrap(p, usage_log.clone());
        let assistant = Arc::new(assistant::Assistant::new(
            input.store, meter(input.primary), input.fallback.map(&meter), input.limits,
        ));
        if let Some(memory) = input.memory { assistant.set_memory(memory); }
        assistant.set_deepseek(Arc::new(DeepseekProvider::new(input.key_reader, input.spend)));
        for (engine, provider) in apis { assistant.set_api(engine, meter(provider)); }
        // The Claude Code and Codex CLI engines (T4), for the desktop and the TUI alike. Unit tests never wire them: a test must not find a real CLI.
        #[cfg(not(test))]
        {
            assistant.set_claude(meter(Arc::new(crate::assistant_claude::ClaudeProvider::detect())));
            assistant.set_openai(meter(Arc::new(crate::assistant_codex::OpenAiProvider::detect())));
        }
        let jarvis = jarvis::Jarvis::new(assistant.clone(), callbacks.note);
        let _ = input.jarvis_slot.set(jarvis.clone());
        let aether = aether::Aether::new(assistant.clone(), input.monitor, callbacks.event);
        if let Some(feed) = input.feed { aether.set_feed_coverage(feed); }
        aether.set_quota_source(callbacks.quota);
        // The real, read-only Engram reader for the desktop and the TUI alike; unit tests keep the tools unavailable.
        #[cfg(not(test))]
        {
            aether.set_memory_client(Arc::new(crate::engram::Engram::new()));
            let _ = aether.profiles();
        }
        Self { assistant, jarvis, aether }
    }

    /// Late host wiring preserves desktop startup order. Each dependency is
    /// independent: an absent value does not clear or gate the other one.
    pub fn wire_terminal(&self, tail: Option<assistant::TerminalTail>, actions: Option<Arc<dyn Terminals>>) {
        if let Some(tail) = tail { self.assistant.set_terminal_tail(tail); }
        if let Some(actions) = actions { self.assistant.set_terminals(actions); }
    }
}

#[cfg(test)]
mod tests;
