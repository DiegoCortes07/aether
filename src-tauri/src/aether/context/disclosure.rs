//! Current, trusted routing and fitting facts. Never parse instructions or cut
//! markers out of user data, or store these notices in the reusable history.

use crate::aether::{backlog::OwnedToolGate, turn_progress::TOOL_TIMEOUT};

// Reserve the longest route before fitting, including when a retry hops to
// another engine. Engine IDs come from the registry; model IDs are bounded.
pub(in crate::aether) const HEADER_BYTES: usize = 224;

pub(in crate::aether) fn turn_header(engine: &str, model: &str, limit: usize, idle: std::time::Duration, steps: usize, step: usize) -> String {
    let model = if crate::assistant::valid_model(model) { model } else { "default" };
    let idle = idle.as_secs();
    let tool = TOOL_TIMEOUT.as_secs();
    let header = format!("\n[AETHER turn: engine={engine}; model={model}; input_bytes={limit}; idle={idle}s; tool={tool}s; steps={steps}; step={step}]\n");
    debug_assert!(header.len() <= HEADER_BYTES);
    header
}

pub(in crate::aether) fn active_tools<'a>(names: impl Iterator<Item = &'a str>, gate: &OwnedToolGate) -> String {
    let names: Vec<_> = names.filter(|name| gate.advertises(name) && !name.is_empty()
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))).collect();
    if names.is_empty() { return "\nActive tools: none (answer only)\n".into(); }
    format!("\nActive tools: {}\nPermissions and confirmations still apply. chat_history reads saved messages, not raw tool logs.\n", names.join(","))
}

pub(in crate::aether) const RECOVERY: &str =
    "\n[AETHER cuts: history reduced after context overflow; use chat_history for saved messages.]\n";

#[derive(Default)]
pub(in crate::aether) struct Cuts {
    pub older: bool,
    pub tails: bool,
    pub memory: bool,
    pub recall: bool,
    pub world: bool,
    pub results: bool,
    pub shortened: bool,
    pub middle: bool,
}

impl Cuts {
    pub fn note(&self) -> String {
        let mut parts = Vec::new();
        if self.older { parts.push("history: older messages omitted"); }
        if self.tails { parts.push("history: message tails shortened or middles omitted"); }
        if self.memory { parts.push("conversation_memory: tail omitted"); }
        if self.recall { parts.push("recall: originals not included"); }
        if self.world { parts.push("world: part or all omitted"); }
        if self.results { parts.push("tool_results: older results omitted"); }
        if self.shortened { parts.push("tool_results: older results shortened"); }
        if self.middle { parts.push("tool_results: middle omitted"); }
        if parts.is_empty() { return String::new(); }
        parts.push("use chat_history for saved messages only");
        if self.results || self.shortened || self.middle {
            parts.push("use retained evidence first; read only a specific missing range if needed and permitted");
        }
        format!("\n[AETHER cuts: {}.]\n", parts.join("; "))
    }
}
