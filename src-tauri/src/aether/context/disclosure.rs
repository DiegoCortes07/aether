//! Current, trusted routing and fitting facts. Never parse instructions or cut
//! markers out of user data, or store these notices in the reusable history.

use crate::aether::{backlog::OwnedToolGate, chat_history, image_reading, purpose, turn_progress::TOOL_TIMEOUT, visible_context, Aether};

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

pub(in crate::aether) enum ToolList { Names, InlineSchemas, Envelope }

/// The stable vocabulary includes optional tools. Name only routes this
/// particular request can use. This is a hint, never a grant or a probe.
pub(in crate::aether) struct ActiveTools<'a> {
    names: Vec<&'a str>,
    hidden: Vec<&'a str>,
}

impl Aether {
    pub(in crate::aether) fn active_tools<'a>(&self, catalog: &'a [String], gate: &OwnedToolGate, image_guide: bool) -> ActiveTools<'a> {
        if catalog.is_empty() { return ActiveTools { names: Vec::new(), hidden: Vec::new() }; }
        let web = self.web_tool_filter();
        let purposes = self.thread.portable.has_purpose_access();
        let recall = self.thread.portable.has_recall_page();
        let ui = self.ui_bridge.is_active();
        let history = self.assistant.memory().is_some() && !self.is_chat_excluded();
        // Configuration only. A health check would introduce I/O and a live
        // client can still report unavailable; memory_status is diagnostic.
        let engram = self.memory_client.lock().unwrap().is_some();
        let (names, hidden) = catalog.iter().map(String::as_str)
            .filter(|name| !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')))
            .partition(|&name| gate.advertises(name) && web(name) && match name {
                chat_history::TOOL => history,
                "conversation_recall" => recall,
                purpose::TOOL | purpose::RECORD_TOOL => purposes,
                "memory_projects" | "memory_context" | "memory_search" | "memory_observation" | "memory_save" => engram,
                visible_context::TOOL => ui,
                image_reading::TOOL => image_guide,
                _ => true,
            });
        ActiveTools { names, hidden }
    }
}

impl ActiveTools<'_> {
    fn contains(&self, name: &str) -> bool { self.names.contains(&name) }

    /// Native turns and the comparison fixture use one reference. Only a
    /// client with lazy schema loading pays to build the entire JSON catalog.
    pub(in crate::aether) fn native_prompt(&self, inline: bool, catalog: impl FnOnce() -> Vec<serde_json::Value>) -> String {
        if !inline || self.names.is_empty() { return self.prompt(ToolList::Names); }
        let mut text = self.prompt(ToolList::InlineSchemas);
        let mut tools = catalog();
        tools.retain(|tool| tool["name"].as_str().is_some_and(|name| self.contains(name)));
        text.push_str(&crate::aether::native_tools::compact_tool_reference(&tools));
        text
    }

    pub(in crate::aether) fn prompt(&self, list: ToolList) -> String {
        if self.names.is_empty() { return "\nActive tools: none (answer only)\n".into(); }
        let mut out = String::from("\nActive tools: ");
        match list {
            ToolList::InlineSchemas => out.push_str("only the schemas below"),
            // Don't repeat an entire catalog, especially at a page boundary.
            ToolList::Envelope if self.hidden.len() < self.names.len() => {
                out.push_str("catalog above");
                if !self.hidden.is_empty() {
                    out.push_str("\nInactive this turn: ");
                    out.push_str(&self.hidden.join(","));
                }
            }
            _ => out.push_str(&self.names.join(",")),
        }
        out.push_str("\nPermissions and confirmations still apply.\n");
        // Use fixed labels, never project names, user text or tool responses.
        // Independent entries also work for a single-source continuation.
        let routes: &[(&[&str], &str)] = &[
            (&[chat_history::TOOL], "this chat, not logs: chat_history (optional query; repeat with before=nextBefore even if empty; open by id without query, offset=matchOffset or nextOffset)"),
            (&["conversation_recall"], "requested originals: conversation_recall (offset=nextOffset)"),
            (&[purpose::TOOL], "decisions across saved chats: purpose_read(query; cursor=nextCursor)"),
            (&["memory_projects", "memory_context", "memory_search", "memory_observation"],
                "Engram: memory_projects if key unknown; exact project for memory_context → memory_search → memory_observation(id)"),
            (&["source_coverage"], "capture limits: source_coverage"),
            (&["session_list", "session_read"], "agent logs: session_list → session_read(sessionId, view=index)"),
            (&["verification_status"], "receipts: verification_status"),
            (&["list_projects", "project_card"], "project: list_projects → project_card(path)"),
            (&["search"], "files: search"),
            (&["read_file"], "read_file"),
            (&[visible_context::TOOL], "current UI: ui_read"),
            (&[image_reading::TOOL], "image: look_at_image"),
        ];
        let routes: Vec<_> = routes.iter().filter_map(|(tools, hint)| tools.iter().all(|name| self.contains(name)).then_some(*hint)).collect();
        if !routes.is_empty() {
            out.push_str("Sources: ");
            out.push_str(&routes.join("; "));
            out.push_str(".\nFill only gaps. Follow relevant cursors before asking; partial or unavailable is not absent.\n");
        }
        out
    }
}

/// Shorter than three brief exchanges: the second try is only made when the prompt gets smaller, this note included.
pub(in crate::aether) const RECOVERY: &str =
    "\n[AETHER cuts: history reduced after overflow; use chat_history if active for saved messages.]\n";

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
        parts.push("if active, use chat_history for saved messages only");
        if self.results || self.shortened || self.middle {
            parts.push("use retained evidence first; read only a specific missing range if needed and permitted");
        }
        format!("\n[AETHER cuts: {}.]\n", parts.join("; "))
    }
}
