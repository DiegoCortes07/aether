//! Parser for Gentle Shell (Pi) session files: `~/.gentle-shell/agent/sessions/**/*.jsonl`.
//!
//! Observed structure (names only): one JSON object per line with `type` in
//! `session`, `model_change`, `message` (role `user` / `assistant` / `toolResult`) and `custom*`.
//! An assistant message is written once, when the response is complete, with `provider`, `model`,
//! `durationMs`, `usage` and content blocks (`thinking`, `text`, `toolCall`). A `toolResult` carries
//! `toolCallId`, `toolName`, `isError`, `durationMs`.
//!
//! Consequence for live view: a user message or a tool result means "the model is generating now";
//! the assistant message arrives when that generation has finished.

use crate::model::{reasoning_pulse, Agent, AgentEvent, Kind, Status, Tokens};
use crate::timeutil::parse_iso_ms;
use serde_json::Value;
use std::collections::HashMap;

pub const SOURCE: &str = "gentle-shell";
const MAX_TEXT_CHARS: usize = 4000;
const MAX_PROMPT_CHARS: usize = 4000;
const MAX_DETAIL_CHARS: usize = 160;
const MAX_PENDING: usize = 1000;

/// Which agent card a provider belongs to (the subscription family).
pub fn agent_for_provider(provider: &str) -> Option<Agent> {
    match provider {
        "openai-codex" | "openai" => Some(Agent::Codex),
        "claude-bridge" | "anthropic" => Some(Agent::Claude),
        "antigravity" | "antigravity-bridge" | "google" | "google-antigravity" | "gemini" => Some(Agent::Agy),
        "deepseek" => Some(Agent::Deepseek),
        _ => None,
    }
}

/// Infers the agent family from a `provider/model` or well-known model identifier when the
/// session transcript has not yet emitted a `model_change` or `assistant` line.
pub fn agent_for_model(model: &str) -> Option<Agent> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((prov, _)) = trimmed.split_once('/') {
        if let Some(a) = agent_for_provider(prov) {
            return Some(a);
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("gpt-")
        || lower.starts_with("o1-")
        || lower.starts_with("o3-")
        || lower.starts_with("o4-")
        || lower.contains("codex")
    {
        Some(Agent::Codex)
    } else if lower.starts_with("claude-") || lower.starts_with("anthropic") {
        Some(Agent::Claude)
    } else if lower.starts_with("gemini-") || lower.starts_with("google") {
        Some(Agent::Agy)
    } else if lower.starts_with("deepseek") {
        Some(Agent::Deepseek)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpawnHint {
    pub call_id: Option<String>,
    pub agent: Option<String>,
    pub cwd: Option<String>,
    pub ts: u64,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProvisionalLineage {
    pub parent_session_id: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub agent: Option<String>,
}

pub struct PiParser {
    fallback_session: String,
    session_id: Option<String>,
    cwd: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    starts: HashMap<String, u64>,
    actor: Option<String>,
    lineage: Option<Lineage>,
    provisional: Option<ProvisionalLineage>,
    spawns: Vec<SpawnHint>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Lineage {
    pub id: String,
    pub agent: String,
    pub parent_session_id: String,
    pub session_path: String,
    pub model: String,
}

impl PiParser {
    /// The id from the session header, once that line was read.
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    pub fn provider(&self) -> Option<&str> {
        self.provider.as_deref()
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    pub fn is_subagent(&self) -> bool {
        self.actor.is_some()
    }

    pub(crate) fn spawns(&self) -> &[SpawnHint] {
        &self.spawns
    }

    pub(crate) fn has_lineage(&self) -> bool {
        self.lineage.is_some()
    }

    pub(crate) fn parent_session_id(&self) -> Option<&str> {
        self.lineage
            .as_ref()
            .map(|l| l.parent_session_id.as_str())
            .or_else(|| self.provisional.as_ref().map(|p| p.parent_session_id.as_str()))
    }

    pub(crate) fn effective_provider(&self) -> Option<&str> {
        self.provider
            .as_deref()
            .or_else(|| self.provisional.as_ref().and_then(|p| p.provider.as_deref()))
    }

    pub(crate) fn set_provisional(&mut self, prov: ProvisionalLineage) {
        if self.lineage.is_some() {
            return;
        }
        let Some(session) = self.session_id.as_deref() else {
            return;
        };
        if session.is_empty() || session == prov.parent_session_id {
            return;
        }
        self.provisional = Some(prov);
    }

    pub fn new(fallback_session: &str) -> Self {
        Self {
            fallback_session: fallback_session.to_owned(),
            session_id: None,
            cwd: None,
            provider: None,
            model: None,
            effort: None,
            starts: HashMap::new(),
            actor: None,
            lineage: None,
            provisional: None,
            spawns: Vec::new(),
        }
    }

    /// Marks every event of this file as coming from a sub-agent (Gentle Shell keeps sub-agent runs
    /// as separate sessions under `gentle-agents/sessions`).
    pub fn with_actor(mut self, label: &str) -> Self {
        self.actor = Some(label.to_owned());
        self
    }

    fn resolved_agent_with(&self, candidate_lineage: Option<&Lineage>) -> Option<Agent> {
        self.provider
            .as_deref()
            .and_then(agent_for_provider)
            .or_else(|| {
                candidate_lineage
                    .or(self.lineage.as_ref())
                    .and_then(|l| agent_for_model(&l.model))
            })
            .or_else(|| {
                self.provisional.as_ref().and_then(|p| {
                    p.provider
                        .as_deref()
                        .and_then(agent_for_provider)
                        .or_else(|| p.model.as_deref().and_then(agent_for_model))
                })
            })
    }

    pub(crate) fn enrich_lineage(&self, ev: &mut AgentEvent) {
        if let Some(task) = &self.lineage {
            ev.parent_session_id = Some(task.parent_session_id.clone());
            ev.actor = Some(task.agent.clone());
            ev.actor_id = Some(task.id.clone());
            if ev.model.is_none() {
                ev.model = self.reported_model();
            }
        } else if let Some(prov) = &self.provisional {
            ev.parent_session_id = Some(prov.parent_session_id.clone());
            if let Some(agent) = &prov.agent {
                ev.actor = Some(agent.clone());
            }
            if ev.model.is_none() {
                ev.model = self.reported_model();
            }
        }
    }

    /// Attaches after a real header; publishes no conversation text.
    pub(crate) fn attach_lineage(&mut self, lineage: &Lineage, now: u64) -> Option<AgentEvent> {
        let session = self.session_id.as_deref()?;
        if session.is_empty() || session.len() > 160 || session.chars().any(char::is_control)
            || session == lineage.parent_session_id || self.lineage.is_some()
            || self.resolved_agent_with(Some(lineage)).is_none()
        {
            return None;
        }
        self.lineage = Some(lineage.clone());
        self.event(now, Kind::SessionStart)
    }

    pub fn parse_line(&mut self, line: &str, now_ms: u64, capture_text: bool) -> Vec<AgentEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let ts = v
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
            .unwrap_or(now_ms);

        match v.get("type").and_then(Value::as_str) {
            Some("session") => {
                self.session_id = str_at(&v, "/id");
                self.cwd = str_at(&v, "/cwd");
                Vec::new()
            }
            Some("model_change") => {
                self.provider = str_at(&v, "/provider").or(self.provider.take());
                self.model = str_at(&v, "/modelId").or(self.model.take());
                Vec::new()
            }
            Some("thinking_level_change") => {
                self.effort = str_at(&v, "/thinkingLevel").or(self.effort.take());
                Vec::new()
            }
            Some("message") => match v.pointer("/message/role").and_then(Value::as_str) {
                Some("user") => self.on_user(&v, ts, capture_text),
                Some("assistant") => self.on_assistant(&v, ts, capture_text),
                Some("toolResult") => self.on_tool_result(&v, ts),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// A new event for the current provider, or None when the provider is unknown.
    fn event(&self, ts: u64, kind: Kind) -> Option<AgentEvent> {
        let agent = self.resolved_agent_with(None)?;
        let session = self.session_id.as_deref().unwrap_or(&self.fallback_session);
        let mut ev = AgentEvent::new(agent, session, ts, kind);
        ev.project = self.cwd.clone();
        ev.source = Some(SOURCE.to_owned());
        ev.actor = self.actor.clone();
        self.enrich_lineage(&mut ev);
        Some(ev)
    }

    fn reported_model(&self) -> Option<String> {
        self.model
            .clone()
            .or_else(|| self.lineage.as_ref().map(|t| t.model.clone()).filter(|s| !s.is_empty()))
            .or_else(|| self.provisional.as_ref().and_then(|p| p.model.clone()).filter(|s| !s.is_empty()))
    }

    fn model_call_started(&self, ts: u64) -> Option<AgentEvent> {
        let mut ev = self.event(ts, Kind::ModelCall)?;
        ev.status = Some(Status::Pending);
        ev.model = self.reported_model();
        ev.effort = self.effort.clone();
        Some(ev)
    }

    fn on_user(&mut self, v: &Value, ts: u64, capture_text: bool) -> Vec<AgentEvent> {
        let mut prompt = self.event(ts, Kind::Prompt);
        if let (Some(ev), true) = (prompt.as_mut(), capture_text) {
            // The typed text, capped (the app always captures it).
            let text = user_text(v);
            if !text.is_empty() {
                ev.text = Some(truncate(&text, MAX_PROMPT_CHARS));
            }
        }
        // The model starts generating right after the prompt.
        [prompt, self.model_call_started(ts)].into_iter().flatten().collect()
    }

    fn on_assistant(&mut self, v: &Value, ts: u64, capture_text: bool) -> Vec<AgentEvent> {
        self.provider = str_at(v, "/message/provider").or(self.provider.take());
        self.model = str_at(v, "/message/model").or(self.model.take());
        let mut out = Vec::new();

        if let Some(mut done) = self.event(ts, Kind::ModelCall) {
            done.status = Some(Status::Ok);
            done.model = self.reported_model();
            done.effort = self.effort.clone();
            done.duration_ms = v.pointer("/message/durationMs").and_then(Value::as_u64);
            done.tokens = v.pointer("/message/usage").map(|u| Tokens {
                input: u.get("input").and_then(Value::as_u64),
                output: u.get("output").and_then(Value::as_u64),
                cached: u.get("cacheRead").and_then(Value::as_u64),
            });
            out.push(done);
        }

        let blocks = v
            .pointer("/message/content")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // The live pulse: the LAST non-empty plain-text thinking block, only with capture on. Blocks flagged
        // `redacted` and every signature field are opaque and never read.
        if capture_text {
            let pulse = blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("thinking"))
                .filter(|b| b.get("redacted").and_then(Value::as_bool) != Some(true))
                .filter_map(|b| b.get("thinking").and_then(Value::as_str))
                .filter_map(reasoning_pulse)
                .last();
            if let (Some(text), Some(mut ev)) = (pulse, self.event(ts, Kind::Reasoning)) {
                ev.text = Some(text);
                out.push(ev);
            }
        }
        for b in &blocks {
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = b.get("text").and_then(Value::as_str).unwrap_or("");
                    if let Some(mut ev) = self.event(ts, Kind::Message) {
                        ev.model = self.reported_model();
                        ev.effort = self.effort.clone();
                        ev.asks = crate::model::asks_user(text);
                        if capture_text {
                            ev.text = Some(truncate(text, MAX_TEXT_CHARS));
                        } else {
                            ev.detail = Some(format!("{} characters", text.chars().count()));
                        }
                        out.push(ev);
                    }
                }
                Some("toolCall") => {
                    let name = str_at(b, "/name");
                    let id = str_at(b, "/id");
                    if name.as_deref() == Some("subagent_run") {
                        let agent = b
                            .pointer("/arguments/agent")
                            .and_then(Value::as_str)
                            .filter(|a| !a.is_empty() && a.len() <= 80 && !a.chars().any(char::is_control))
                            .map(str::to_owned);
                        let spawn_cwd = b
                            .pointer("/arguments/workspace_root")
                            .or_else(|| b.pointer("/arguments/repository_root"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        if self.spawns.len() >= 64 {
                            self.spawns.remove(0);
                        }
                        self.spawns.push(SpawnHint {
                            call_id: id.clone(),
                            agent,
                            cwd: spawn_cwd,
                            ts,
                            active: true,
                        });
                    }
                    if let Some(mut ev) = self.event(ts, Kind::ToolStart) {
                        ev.tool = name.map(|n| capitalize(&n));
                        ev.detail = b.get("arguments").and_then(describe_args);
                        ev.status = Some(Status::Pending);
                        ev.call_id = id.clone();
                        if let Some(id) = id {
                            if self.starts.len() >= MAX_PENDING {
                                self.starts.clear();
                            }
                            self.starts.insert(id, ts);
                        }
                        out.push(ev);
                    }
                }
                _ => {}
            }
        }

        let stop = v.pointer("/message/stopReason").and_then(Value::as_str);
        let closing = match stop {
            Some("stop") | Some("aborted") => Some(Kind::TurnEnd),
            Some("error") => Some(Kind::Error),
            _ => None,
        };
        if let Some(kind) = closing {
            if let Some(mut ev) = self.event(ts, kind) {
                if kind == Kind::Error {
                    ev.status = Some(Status::Error);
                }
                if stop == Some("aborted") {
                    ev.detail = Some(crate::model::TURN_ABORTED.into());
                }
                out.push(ev);
            }
        }
        out
    }

    fn on_tool_result(&mut self, v: &Value, ts: u64) -> Vec<AgentEvent> {
        let mut out = Vec::new();
        let id = str_at(v, "/message/toolCallId");
        if let Some(ref call_id) = id {
            for s in &mut self.spawns {
                if s.call_id.as_deref() == Some(call_id.as_str()) {
                    s.active = false;
                }
            }
        }
        if let Some(mut ev) = self.event(ts, Kind::ToolEnd) {
            ev.tool = str_at(v, "/message/toolName").map(|n| capitalize(&n));
            let failed = v.pointer("/message/isError").and_then(Value::as_bool) == Some(true);
            ev.status = Some(if failed { Status::Error } else { Status::Ok });
            let started = id.as_ref().and_then(|i| self.starts.remove(i));
            ev.duration_ms = v
                .pointer("/message/durationMs")
                .and_then(Value::as_u64)
                .or_else(|| started.map(|s| ts.saturating_sub(s)));
            ev.call_id = id;
            out.push(ev);
        }
        // The tool output goes back to the model, which starts generating again.
        out.extend(self.model_call_started(ts));
        out
    }
}

/// The text blocks of a user message, joined.
fn user_text(v: &Value) -> String {
    match v.pointer("/message/content") {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned(),
        _ => String::new(),
    }
}

fn str_at(v: &Value, pointer: &str) -> Option<String> {
    v.pointer(pointer)?.as_str().map(str::to_owned)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// One-line description of a tool call. Never reads file contents or prompt text.
fn describe_args(args: &Value) -> Option<String> {
    let raw = ["command", "path", "file_path", "filePath", "pattern", "query", "url"]
        .iter()
        .find_map(|k| args.get(*k)?.as_str())?;
    let base = truncate(raw.lines().next().unwrap_or(""), MAX_DETAIL_CHARS);
    if args.get("command").is_none() {
        if let Some(delta) = diff_stat_args(args) {
            return Some(truncate(&format!("{base} ({delta})"), MAX_DETAIL_CHARS));
        }
    }
    Some(base)
}

fn line_count(s: &str) -> usize {
    if s.is_empty() { 0 } else { s.lines().count().max(1) }
}

fn diff_stat_args(args: &Value) -> Option<String> {
    let old = args.get("oldText").or_else(|| args.get("old_string")).and_then(Value::as_str);
    let new = args.get("newText").or_else(|| args.get("new_string")).and_then(Value::as_str);
    if let (Some(o), Some(n)) = (old, new) {
        return Some(format!("+{}/-{}", line_count(n), line_count(o)));
    }
    if let Some(edits) = args.get("edits").and_then(Value::as_array) {
        let mut added = 0usize;
        let mut removed = 0usize;
        for e in edits.iter().take(50) {
            if let Some(n) = e.get("newText").or_else(|| e.get("new_string")).and_then(Value::as_str) {
                added += line_count(n);
            }
            if let Some(o) = e.get("oldText").or_else(|| e.get("old_string")).and_then(Value::as_str) {
                removed += line_count(o);
            }
        }
        if added > 0 || removed > 0 {
            return Some(format!("+{added}/-{removed}"));
        }
    }
    if let Some(content) = args.get("content").and_then(Value::as_str) {
        return Some(format!("+{}", line_count(content)));
    }
    None
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max - 1).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: &str = "2026-11-02T03:00:00.000Z";
    const T0_MS: u64 = 1_793_588_400_000;

    fn parser_with_codex() -> PiParser {
        let mut p = PiParser::new("file-id");
        p.parse_line(&json!({"type":"session","id":"sess-1","timestamp":T0,"cwd":"C:/work/proj"}).to_string(), 0, false);
        p.parse_line(&json!({"type":"model_change","timestamp":T0,"provider":"openai-codex","modelId":"gpt-6.1-sol"}).to_string(), 0, false);
        p
    }

    fn user_line(ts: &str) -> String {
        json!({"type":"message","timestamp":ts,"message":{"role":"user","content":[{"type":"text","text":"do the thing"}]}}).to_string()
    }

    fn assistant_line(ts: &str, stop: &str, blocks: Value) -> String {
        json!({"type":"message","timestamp":ts,"message":{
            "role":"assistant","provider":"openai-codex","model":"gpt-6.1-sol","stopReason":stop,
            "durationMs":4200,"usage":{"input":1000,"output":250,"cacheRead":800,"cacheWrite":0,"totalTokens":2050},
            "content":blocks}}).to_string()
    }

    fn kinds(evs: &[AgentEvent]) -> Vec<Kind> {
        evs.iter().map(|e| e.kind).collect()
    }

    #[test]
    fn provider_decides_the_agent_card() {
        assert_eq!(agent_for_provider("openai-codex"), Some(Agent::Codex));
        assert_eq!(agent_for_provider("claude-bridge"), Some(Agent::Claude));
        assert_eq!(agent_for_provider("google"), Some(Agent::Agy));
        assert_eq!(agent_for_provider("antigravity"), Some(Agent::Agy));
        assert_eq!(agent_for_provider("antigravity-bridge"), Some(Agent::Agy));
        assert_eq!(agent_for_model("antigravity/gemini-4-neon"), Some(Agent::Agy));
        assert_eq!(agent_for_model("antigravity-bridge/gemini-4-neon"), Some(Agent::Agy));
        assert_eq!(agent_for_provider("something-new"), None);
    }

    #[test]
    fn deepseek_is_recognised_by_provider_and_by_model_prefix() {
        assert_eq!(agent_for_provider("deepseek"), Some(Agent::Deepseek));
        assert_eq!(agent_for_model("deepseek/deepseek-flash"), Some(Agent::Deepseek));
        assert_eq!(agent_for_model("deepseek-flash"), Some(Agent::Deepseek));
        assert_eq!(agent_for_model("DeepSeek-Reasoner"), Some(Agent::Deepseek));
        // Neighbours keep their cards.
        assert_eq!(agent_for_model("gpt-6.1-sol"), Some(Agent::Codex));
        assert_eq!(agent_for_model("claude-opus-5-5"), Some(Agent::Claude));
        assert_eq!(agent_for_model("gemini-3.8-flash"), Some(Agent::Agy));
        assert_eq!(agent_for_model("something-new"), None);
    }

    #[test]
    fn a_deepseek_session_emits_events_for_the_deepseek_card() {
        let mut p = PiParser::new("file-id");
        p.parse_line(&json!({"type":"session","id":"ds-1","timestamp":T0,"cwd":"C:/work/proj"}).to_string(), 0, false);
        p.parse_line(&json!({"type":"model_change","timestamp":T0,"provider":"deepseek","modelId":"deepseek-flash"}).to_string(), 0, false);
        let evs = p.parse_line(&user_line("2026-11-02T03:00:05.000Z"), 0, false);
        assert_eq!(kinds(&evs), vec![Kind::Prompt, Kind::ModelCall]);
        assert!(evs.iter().all(|e| e.agent == Agent::Deepseek));
        assert!(evs.iter().all(|e| e.session_id == "ds-1"));
        assert_eq!(evs[1].model.as_deref(), Some("deepseek-flash"));
        let reply = json!({"type":"message","timestamp":"2026-11-02T03:00:09.000Z","message":{
            "role":"assistant","provider":"deepseek","model":"deepseek-flash","stopReason":"stop",
            "usage":{"input":635,"output":272,"cacheRead":7040,"cacheWrite":0,"totalTokens":7947},
            "content":[{"type":"text","text":"hola"}]}}).to_string();
        let evs = p.parse_line(&reply, 0, false);
        assert!(!evs.is_empty() && evs.iter().all(|e| e.agent == Agent::Deepseek));
    }

    #[test]
    fn user_message_is_a_prompt_and_starts_a_model_call() {
        let mut p = parser_with_codex();
        let evs = p.parse_line(&user_line("2026-11-02T03:00:05.000Z"), 0, false);
        assert_eq!(kinds(&evs), vec![Kind::Prompt, Kind::ModelCall]);
        assert!(evs.iter().all(|e| e.agent == Agent::Codex));
        assert!(evs.iter().all(|e| e.session_id == "sess-1"));
        assert!(evs.iter().all(|e| e.source.as_deref() == Some("gentle-shell")));
        assert_eq!(evs[0].project.as_deref(), Some("C:/work/proj"));
        assert_eq!(evs[0].ts, T0_MS + 5_000);
        assert_eq!(evs[1].status, Some(Status::Pending));
        assert_eq!(evs[1].model.as_deref(), Some("gpt-6.1-sol"));
    }

    #[test]
    fn prompt_text_is_only_kept_with_the_text_switch_on() {
        let mut p = parser_with_codex();
        let off = p.parse_line(&user_line(T0), 0, false);
        assert_eq!(off[0].text, None);
        assert!(!serde_json::to_string(&off).unwrap().contains("do the thing"));
        let on = p.parse_line(&user_line(T0), 0, true);
        assert_eq!(on[0].text.as_deref(), Some("do the thing"));
        assert_eq!(on[1].kind, Kind::ModelCall); // the model call never carries the text
        assert_eq!(on[1].text, None);
    }

    #[test]
    fn long_prompts_are_capped_and_string_content_is_understood() {
        let mut p = parser_with_codex();
        let long = json!({"type":"message","timestamp":T0,"message":{"role":"user","content":[{"type":"text","text":"q".repeat(9000)}]}}).to_string();
        assert!(p.parse_line(&long, 0, true)[0].text.clone().unwrap().chars().count() <= 4000);
        let plain = json!({"type":"message","timestamp":T0,"message":{"role":"user","content":"as a plain string"}}).to_string();
        assert_eq!(p.parse_line(&plain, 0, true)[0].text.as_deref(), Some("as a plain string"));
    }

    #[test]
    fn assistant_tool_call_finishes_the_model_call_and_starts_a_tool() {
        let mut p = parser_with_codex();
        let l = assistant_line(
            "2026-11-02T03:00:09.000Z",
            "toolUse",
            json!([{"type":"thinking","thinking":"hmm"},
                   {"type":"toolCall","id":"call-1","name":"bash","arguments":{"command":"cargo test","timeout":120}}]),
        );
        let evs = p.parse_line(&l, 0, false);
        assert_eq!(kinds(&evs), vec![Kind::ModelCall, Kind::ToolStart]);
        let call = &evs[0];
        assert_eq!(call.status, Some(Status::Ok));
        assert_eq!(call.duration_ms, Some(4200));
        assert_eq!(call.model.as_deref(), Some("gpt-6.1-sol"));
        let tk = call.tokens.clone().unwrap();
        assert_eq!((tk.input, tk.output, tk.cached), (Some(1000), Some(250), Some(800)));
        let tool = &evs[1];
        assert_eq!(tool.tool.as_deref(), Some("Bash"));
        assert_eq!(tool.detail.as_deref(), Some("cargo test"));
        assert_eq!(tool.call_id.as_deref(), Some("call-1"));
        assert_eq!(tool.status, Some(Status::Pending));
    }

    #[test]
    fn reasoning_pulse_needs_capture_is_masked_bounded_and_skips_opaque_blocks() {
        let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
        let blocks = json!([
            {"type":"thinking","thinking":"first idea","thinkingSignature":"SIGNATURE-OPAQUE-1"},
            {"type":"thinking","thinking":"REDACTED-OPAQUE-2","redacted":true},
            {"type":"thinking","thinking":format!("**Plan** use {secret} {}", "largo ".repeat(100)),"thinkingSignature":"SIGNATURE-OPAQUE-3"},
            {"type":"thinking","thinking":"REDACTED-OPAQUE-4","redacted":true},
            {"type":"text","text":"done"}]);
        let l = assistant_line("2026-11-02T03:00:09.000Z", "stop", blocks);
        assert_eq!(kinds(&parser_with_codex().parse_line(&l, 0, false)), vec![Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
        let on = parser_with_codex().parse_line(&l, 0, true);
        let pulses: Vec<&AgentEvent> = on.iter().filter(|e| e.kind == Kind::Reasoning).collect();
        assert_eq!(pulses.len(), 1, "one pulse per record");
        let text = pulses[0].text.clone().unwrap();
        assert!(text.starts_with("Plan use ") && !text.contains("**") && text.chars().count() <= 240, "{text}");
        assert_eq!(pulses[0].source.as_deref(), Some(SOURCE));
        let wire = serde_json::to_string(&on).unwrap();
        for forbidden in ["AbCdEf0123456789", "SIGNATURE-OPAQUE", "REDACTED-OPAQUE", "first idea"] {
            assert!(!wire.contains(forbidden), "{forbidden} leaked: {wire}");
        }
    }

    #[test]
    fn tool_result_ends_the_tool_then_the_model_works_again() {
        let mut p = parser_with_codex();
        p.parse_line(
            &assistant_line("2026-11-02T03:00:09.000Z", "toolUse",
                json!([{"type":"toolCall","id":"call-1","name":"read","arguments":{"path":"src/lib.rs"}}])),
            0, false,
        );
        let r = json!({"type":"message","timestamp":"2026-11-02T03:00:11.000Z","message":{
            "role":"toolResult","toolCallId":"call-1","toolName":"read","isError":false,"durationMs":1800,
            "content":[{"type":"text","text":"file body"}]}}).to_string();
        let evs = p.parse_line(&r, 0, true);
        assert_eq!(kinds(&evs), vec![Kind::ToolEnd, Kind::ModelCall]);
        assert_eq!(evs[0].call_id.as_deref(), Some("call-1"));
        assert_eq!(evs[0].status, Some(Status::Ok));
        assert_eq!(evs[0].duration_ms, Some(1800));
        assert_eq!(evs[0].tool.as_deref(), Some("Read"));
        assert!(!serde_json::to_string(&evs).unwrap().contains("file body"));
        assert_eq!(evs[1].status, Some(Status::Pending));
    }

    #[test]
    fn failed_tool_result_is_an_error() {
        let mut p = parser_with_codex();
        let r = json!({"type":"message","timestamp":T0,"message":{
            "role":"toolResult","toolCallId":"c9","toolName":"bash","isError":true,"content":[]}}).to_string();
        let evs = p.parse_line(&r, 0, false);
        assert_eq!(evs[0].status, Some(Status::Error));
    }

    #[test]
    fn final_answer_is_a_message_and_ends_the_turn() {
        let mut p = parser_with_codex();
        let l = assistant_line(T0, "stop", json!([{"type":"text","text":"All green."}]));
        let hidden = p.parse_line(&l, 0, false);
        assert_eq!(kinds(&hidden), vec![Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
        assert_eq!(hidden[1].text, None);
        assert_eq!(hidden[1].detail.as_deref(), Some("10 characters"));
        let shown = p.parse_line(&l, 0, true);
        assert_eq!(shown[1].text.as_deref(), Some("All green."));
    }

    #[test]
    fn error_and_aborted_responses_close_the_turn() {
        let mut p = parser_with_codex();
        let err = p.parse_line(&assistant_line(T0, "error", json!([])), 0, false);
        assert_eq!(kinds(&err), vec![Kind::ModelCall, Kind::Error]);
        let ab = p.parse_line(&assistant_line(T0, "aborted", json!([])), 0, false);
        assert_eq!(kinds(&ab), vec![Kind::ModelCall, Kind::TurnEnd]);
    }

    #[test]
    fn thinking_level_is_reported_on_calls_and_absent_when_never_set() {
        let mut p = parser_with_codex();
        let none = p.parse_line(&user_line(T0), 0, false);
        assert!(none.iter().all(|e| e.effort.is_none()));
        p.parse_line(&json!({"type":"thinking_level_change","timestamp":T0,"thinkingLevel":"high"}).to_string(), 0, false);
        let evs = p.parse_line(&user_line(T0), 0, false);
        assert_eq!(evs[1].kind, Kind::ModelCall);
        assert_eq!(evs[1].effort.as_deref(), Some("high"));
        let done = p.parse_line(&assistant_line(T0, "stop", json!([{"type":"text","text":"ok"}])), 0, false);
        assert!(done.iter().filter(|e| e.model.is_some()).all(|e| e.effort.as_deref() == Some("high")));
        assert!(done.iter().any(|e| e.kind == Kind::ModelCall && e.effort.as_deref() == Some("high")));
    }

    #[test]
    fn model_change_switches_the_agent() {
        let mut p = parser_with_codex();
        p.parse_line(&json!({"type":"model_change","timestamp":T0,"provider":"claude-bridge","modelId":"claude-opus-5-5"}).to_string(), 0, false);
        let evs = p.parse_line(&user_line(T0), 0, false);
        assert!(evs.iter().all(|e| e.agent == Agent::Claude));
        assert_eq!(evs[1].model.as_deref(), Some("claude-opus-5-5"));
    }

    #[test]
    fn a_subagent_file_marks_every_event_as_subagent() {
        let mut p = PiParser::new("f").with_actor("subagent");
        p.parse_line(&json!({"type":"model_change","provider":"claude-bridge","modelId":"claude-sonnet-5-5"}).to_string(), 0, false);
        let evs = p.parse_line(&user_line(T0), 0, false);
        assert!(evs.iter().all(|e| e.actor.as_deref() == Some("subagent")));
        assert_eq!(evs[1].model.as_deref(), Some("claude-sonnet-5-5"));
        // the orchestrator's own parser leaves it empty
        let mut main = parser_with_codex();
        assert!(main.parse_line(&user_line(T0), 0, false).iter().all(|e| e.actor.is_none()));
    }

    #[test]
    fn unknown_provider_and_unknown_lines_are_ignored() {
        let mut p = PiParser::new("f");
        p.parse_line(&json!({"type":"model_change","provider":"mystery","modelId":"x"}).to_string(), 0, false);
        assert!(p.parse_line(&user_line(T0), 0, false).is_empty());
        let mut q = parser_with_codex();
        for l in [json!({"type":"custom","customType":"x","data":{}}).to_string(), "not json".to_string(), String::new()] {
            assert!(q.parse_line(&l, 0, true).is_empty(), "{l}");
        }
    }

    #[test]
    fn falls_back_to_the_file_name_when_there_is_no_session_line() {
        let mut p = PiParser::new("from-file");
        p.parse_line(&json!({"type":"model_change","provider":"openai-codex","modelId":"m"}).to_string(), 0, false);
        let evs = p.parse_line(&user_line(T0), 0, false);
        assert_eq!(evs[0].session_id, "from-file");
    }

    #[test]
    fn long_commands_are_truncated() {
        let mut p = parser_with_codex();
        let l = assistant_line(T0, "toolUse", json!([{"type":"toolCall","id":"c","name":"bash","arguments":{"command":"z".repeat(500)}}]));
        let evs = p.parse_line(&l, 0, false);
        assert!(evs[1].detail.clone().unwrap().chars().count() <= 160);
    }

    #[test]
    fn subagent_without_model_change_emits_initial_prompt_via_provisional_lineage() {
        let mut p = PiParser::new("child-file").with_actor("subagent");
        p.parse_line(&json!({"type":"session","id":"child-1","timestamp":T0,"cwd":"C:/work/proj"}).to_string(), 0, false);
        p.set_provisional(ProvisionalLineage {
            parent_session_id: "parent-1".to_owned(),
            provider: Some("openai-codex".to_owned()),
            model: Some("gpt-5.3-codex".to_owned()),
            agent: Some("explore".to_owned()),
        });
        let evs = p.parse_line(&user_line(T0), 0, true);
        assert_eq!(kinds(&evs), vec![Kind::Prompt, Kind::ModelCall]);
        assert!(evs.iter().all(|e| {
            e.agent == Agent::Codex
                && e.session_id == "child-1"
                && e.parent_session_id.as_deref() == Some("parent-1")
                && e.actor.as_deref() == Some("explore")
        }));
        assert_eq!(evs[1].status, Some(Status::Pending));
        assert_eq!(evs[1].model.as_deref(), Some("gpt-5.3-codex"));
    }
}

#[cfg(test)]
mod attention_tests {
    use super::*;
    use serde_json::json;

    fn answer(stop: &str, text: &str) -> String {
        json!({"type":"message","timestamp":"2026-12-05T10:00:00Z","message":{"role":"assistant","provider":"openai-codex","model":"gpt-6.1-sol","stopReason":stop,
            "content":[{"type":"text","text":text}]}}).to_string()
    }

    #[test]
    fn an_aborted_turn_is_marked_interrupted_and_an_answer_that_asks_is_marked() {
        let mut p = PiParser::new("file-id");
        let aborted = p.parse_line(&answer("aborted", "Voy a"), 0, false);
        let end = aborted.iter().find(|e| e.kind == Kind::TurnEnd).expect("aborted closes the turn");
        assert_eq!(end.detail.as_deref(), Some(crate::model::TURN_ABORTED));
        let asks = p.parse_line(&answer("stop", "¿Uso la rama nueva o la vieja?"), 0, false);
        assert!(asks.iter().any(|e| e.kind == Kind::Message && e.asks));
        let stop = asks.iter().find(|e| e.kind == Kind::TurnEnd).unwrap();
        assert_eq!(stop.detail, None, "a normal stop is not an interruption");
    }
}
