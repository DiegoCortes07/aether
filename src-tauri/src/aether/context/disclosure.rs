//! Current, trusted routing and fitting facts. Never parse instructions or cut
//! markers out of user data, or store these notices in the reusable history.

use crate::aether::{backlog::OwnedToolGate, chat_history, image_reading, purpose, turn_progress::TOOL_TIMEOUT, visible_context, waits, Aether};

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
    /// True only when an explicit original/selection recall page is actually active on this turn,
    /// so `Sources:` only nudges `conversation_recall` when there is a page to read while the
    /// 300-byte tool schema stays session-stable across Turn 1 -> Turn 2.
    recall_route: bool,
}

impl Aether {
    pub(in crate::aether) fn active_tools<'a>(&self, catalog: &'a [String], gate: &OwnedToolGate, image_guide: bool) -> ActiveTools<'a> {
        let recall_route = self.thread.portable.has_recall_page();
        if catalog.is_empty() { return ActiveTools { names: Vec::new(), hidden: Vec::new(), recall_route }; }
        let allow = self.active_tool_filter(gate, image_guide);
        let (names, hidden) = catalog.iter().map(String::as_str)
            .filter(|name| !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')))
            .partition(|&name| allow(name));
        ActiveTools { names, hidden, recall_route }
    }

    /// Single source of truth for whether a tool name is active for this turn (shared by `active_tools` disclosure
    /// and MCP `TurnTools::tools()` filtering). Purely in-memory configuration/state; never performs I/O.
    pub(in crate::aether) fn active_tool_filter<'a>(&self, gate: &'a OwnedToolGate, image_guide: bool) -> impl Fn(&str) -> bool + 'a {
        let web = self.web_tool_filter();
        let purposes = self.thread.portable.has_purpose_access();
        let ui = self.ui_bridge.is_active();
        let history = self.assistant.memory().is_some() && !self.is_chat_excluded();
        // Configuration only. A health check would introduce I/O and a live
        // client can still report unavailable; memory_status is diagnostic.
        let engram = self.memory_client.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let requested_wait = self.goes_on_alone() && self.waits.can_wait(self.conversation_key().as_ref());
        let (_, worktrees_cap, missions_ext, hidden_cap) = self.domain_capabilities();
        let worktrees = worktrees_cap || self.turn_worktrees_intent.load(std::sync::atomic::Ordering::Acquire);
        let hidden_mgmt = hidden_cap || self.turn_hidden_intent.load(std::sync::atomic::Ordering::Acquire);
        move |name| gate.advertises(name) && web(name) && match name {
            waits::wait_for::TOOL => requested_wait,
            chat_history::TOOL | "conversation_recall" => history,
            purpose::TOOL | purpose::RECORD_TOOL => purposes,
            "memory_projects" | "memory_context" | "memory_search" | "memory_observation" | "memory_save" => engram,
            visible_context::TOOL => ui,
            image_reading::TOOL => image_guide,
            "worktrees_integrate_plan"
            | "worktrees_integrate_apply"
            | "resolve_worktree_conflicts"
            | "integrate_agent_projects"
            | "agent_integration_status"
            | "schedule_worktree_integration"
            | "list_scheduled_integrations"
            | "cancel_scheduled_integration" => worktrees,
            "ask_mission_agent" | "mission_followups" | "mission_handoff" => missions_ext,
            "unhide_agent" | "hidden_agents" => hidden_mgmt,
            _ => true,
        }
    }
}

impl ActiveTools<'_> {
    pub(in crate::aether) fn names(&self) -> &[&str] { &self.names }
    pub(in crate::aether) fn contains(&self, name: &str) -> bool { self.names.contains(&name) }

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
        let mut routes: Vec<String> = Vec::new();
        let all_active = |tools: &[&str]| tools.iter().all(|name| self.contains(name));
        if all_active(&[chat_history::TOOL]) {
            routes.push("this chat (not logs): chat_history (query; repeat before=nextBefore even if empty; id without query, offset=matchOffset|nextOffset)".into());
        }
        if self.recall_route && all_active(&["conversation_recall"]) {
            routes.push("requested originals: conversation_recall (offset=nextOffset)".into());
        }
        if all_active(&[purpose::TOOL]) {
            routes.push("decisions across chats: purpose_read(query; before=nextBefore|cursor=nextCursor)".into());
        }
        if self.contains("memory_search") && self.contains("memory_observation") {
            let mut engram = String::from("Engram: ");
            if self.contains("memory_projects") {
                engram.push_str("memory_projects if unknown; ");
            }
            engram.push_str("exact project for ");
            if self.contains("memory_context") {
                engram.push_str("memory_context → ");
            }
            engram.push_str("memory_search → memory_observation(id)");
            routes.push(engram);
        }
        if all_active(&["source_coverage"]) {
            routes.push("capture limits: source_coverage".into());
        }
        if all_active(&["session_list", "session_read"]) {
            routes.push("agent logs: session_list → session_read(sessionId, view=index)".into());
        }
        let agents: Vec<&str> = ["agent_tree", "agent_status", "terminal_agents"]
            .into_iter().filter(|name| self.contains(name)).collect();
        if !agents.is_empty() {
            routes.push(format!("agents: {}", agents.join(", ")));
        }
        if all_active(&["verification_status"]) {
            routes.push("receipts: verification_status".into());
        }
        if all_active(&["list_projects", "project_card"]) {
            routes.push("disk repos: list_projects → project_card(path)".into());
        }
        let git_tools: Vec<&str> = ["git_status", "git"]
            .into_iter().filter(|name| self.contains(name)).collect();
        if !git_tools.is_empty() {
            routes.push(format!("repo: {}", git_tools.join(", ")));
        }
        if all_active(&["search"]) {
            routes.push("files: search".into());
        }
        if all_active(&["read_file"]) {
            routes.push("read_file".into());
        }
        if all_active(&["pc_status"]) {
            routes.push("this PC (CPU, RAM, disks, processes): pc_status".into());
        }
        if all_active(&[visible_context::TOOL]) {
            routes.push("current UI: ui_read".into());
        }
        if all_active(&[image_reading::TOOL]) {
            routes.push("image: look_at_image".into());
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sources_line(names: &[&str]) -> String {
        let active = ActiveTools { names: names.to_vec(), hidden: Vec::new(), recall_route: true };
        let prompt = active.prompt(ToolList::Names);
        prompt.lines().find(|l| l.starts_with("Sources: ")).unwrap_or("").to_owned()
    }

    #[test]
    fn recall_route_stays_silent_until_a_recall_page_is_active() {
        let silent = ActiveTools { names: vec!["conversation_recall"], hidden: Vec::new(), recall_route: false };
        assert!(!silent.prompt(ToolList::Names).contains("requested originals: conversation_recall"));
        let active = ActiveTools { names: vec!["conversation_recall"], hidden: Vec::new(), recall_route: true };
        assert!(active.prompt(ToolList::Names).contains("requested originals: conversation_recall"));
    }

    #[test]
    fn purpose_read_route_mentions_both_before_and_cursor() {
        let line = sources_line(&[purpose::TOOL]);
        assert_eq!(
            line,
            "Sources: decisions across chats: purpose_read(query; before=nextBefore|cursor=nextCursor)."
        );
    }

    #[test]
    fn engram_route_activates_on_search_and_observation_and_lists_only_active_helpers() {
        let full = sources_line(&["memory_projects", "memory_context", "memory_search", "memory_observation"]);
        assert_eq!(
            full,
            "Sources: Engram: memory_projects if unknown; exact project for memory_context → memory_search → memory_observation(id)."
        );

        let no_projects = sources_line(&["memory_context", "memory_search", "memory_observation"]);
        assert!(no_projects.contains("Engram:") && no_projects.contains("memory_context → memory_search → memory_observation(id)"), "{no_projects}");
        assert!(!no_projects.contains("memory_projects"), "{no_projects}");

        let no_context = sources_line(&["memory_projects", "memory_search", "memory_observation"]);
        assert!(no_context.contains("Engram: memory_projects if unknown") && no_context.contains("memory_search → memory_observation(id)"), "{no_context}");
        assert!(!no_context.contains("memory_context"), "{no_context}");

        let minimal = sources_line(&["memory_search", "memory_observation"]);
        assert!(minimal.contains("Engram: exact project for memory_search → memory_observation(id)"), "{minimal}");
        assert!(!minimal.contains("memory_projects") && !minimal.contains("memory_context"), "{minimal}");

        let incomplete = sources_line(&["memory_projects", "memory_context", "memory_search"]);
        assert!(incomplete.is_empty(), "without memory_observation, Engram route must stay off: {incomplete}");
    }

    #[test]
    fn git_and_agent_routes_only_advertise_active_tools_without_altering_single_source_reads() {
        assert_eq!(sources_line(&["read_file"]), "Sources: read_file.");
        assert_eq!(sources_line(&["git_status", "git"]), "Sources: repo: git_status, git.");
        assert_eq!(sources_line(&["git_status"]), "Sources: repo: git_status.");
        assert_eq!(sources_line(&["git"]), "Sources: repo: git.");
        assert_eq!(
            sources_line(&["list_projects", "project_card"]),
            "Sources: disk repos: list_projects → project_card(path)."
        );
        assert_eq!(
            sources_line(&[chat_history::TOOL]),
            "Sources: this chat (not logs): chat_history (query; repeat before=nextBefore even if empty; id without query, offset=matchOffset|nextOffset)."
        );
        assert_eq!(
            sources_line(&["agent_tree", "agent_status", "terminal_agents"]),
            "Sources: agents: agent_tree, agent_status, terminal_agents."
        );
        assert_eq!(
            sources_line(&["agent_tree", "terminal_agents"]),
            "Sources: agents: agent_tree, terminal_agents."
        );
        assert_eq!(
            sources_line(&["pc_status"]),
            "Sources: this PC (CPU, RAM, disks, processes): pc_status."
        );
    }

    #[test]
    fn turn_header_stays_within_header_bytes_for_long_engine_and_model_names() {
        let model = "claude-sonnet-5-5-20260514-extended-thinking";
        let header = turn_header("anthropic-api", model, 262_144, std::time::Duration::from_secs(120), 64, 64);
        assert!(header.len() <= HEADER_BYTES, "header {} > {HEADER_BYTES}: {header}", header.len());
    }
}
